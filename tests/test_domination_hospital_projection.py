"""Synthetic tests for hospital source projection and qualified spawn promotion."""

import copy
import importlib.util
import json
from pathlib import Path
import sys
import tempfile
from types import SimpleNamespace
import unittest

SOURCE = Path(__file__).resolve().parents[1] / 'tools/extraction/project-retail-domination-hospitals.py'
SPEC = importlib.util.spec_from_file_location('hospital_projector', SOURCE)
PROJECTOR = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(PROJECTOR)


class DominationHospitalProjectionTests(unittest.TestCase):
    def test_promotes_only_original_hospital_squad_members(self):
        points, squads, unsupported, hospitals = [], [], [], []
        for i in range(16):
            token = 100 + i
            points.append(dict(index=i, kind='unsupported', active=True, token=token))
            squads.append(dict(index=16+i, available=[20, 21]))
            unsupported.append(dict(index=i, spawn_type=8, user_class=0,
                                    squad_links=[[1, i//4, i%4, 2]]))
            hospitals.append(dict(spawn_index=i, spawn_token=hex(token), team=1,
                                  squad_link=dict(team=1, platoon_id=i//4, slot=2,
                                                  squad=('Alpha','Bravo','Charlie','Delta')[i%4])))
        spawn = dict(match_profile=dict(has_bunkers=False),
                     active=dict(map_name='test', squad_index=16, default_spawn=20),
                     source=json.dumps(dict(native_spawn_bindings_sha256='source',
                                            unsupported_spawn_links=unsupported)),
                     maps=[dict(name='test', locations=points, squads=squads)])
        authored = dict(spawn_binding_sha256='source', maps=[dict(map='test', hospitals=hospitals)])
        def promote():
            return json.loads(PROJECTOR.promote_spawns(
                PROJECTOR.encode(spawn), PROJECTOR.encode(authored), b'proof'))
        promoted = promote()
        self.assertEqual(promoted['active']['available'], [20, 21, 0])
        self.assertEqual(promoted['active']['default_spawn'], 20)
        self.assertTrue(promoted['match_profile']['has_bunkers'])
        self.assertTrue(all(point['kind'] == 'bunker_passenger'
                            for point in promoted['maps'][0]['locations']))
        hospitals[0]['squad_link']['slot'] = 1
        with self.assertRaisesRegex(ValueError, 'original spawn membership'):
            promote()

    def test_inverse_rotation_preserves_world_exit_direction(self):
        root = 2 ** -0.5
        x, y, z = PROJECTOR.inverse_rotate((0., root, 0., root), (0., 0., -2.))
        self.assertAlmostEqual(x, 2.)
        self.assertAlmostEqual(y, 0.)
        self.assertAlmostEqual(z, 0.)


def acquisition_inputs():
    """SYNTHETIC Acquisition map: two defending squads, one field hospital each."""
    points = [dict(index=0, token=100, kind='insertion', active=True),
              dict(index=1, token=101, kind='alternate', active=True),
              dict(index=2, token=102, kind='alternate', active=True)]
    squads = [dict(index=16, available=[0, 1], default_spawn=0),
              dict(index=17, available=[0, 2], default_spawn=0)]
    links = [dict(index=i, spawn_type=8, category=2, user_class=0, squad_links=[[1, 0, i - 1, 1]])
             for i in (1, 2)]
    source = dict(native_elf_sha256='e' * 64, level_archive_sha256='a' * 64, level_clv_sha256='c' * 64,
                  unsupported_spawn_links=links)
    spawn = dict(format='mag_spawn_catalog', source=json.dumps(source),
                 match_profile=dict(game_type=1, auto_assign_teams=True, has_bunkers=False),
                 active=dict(map_name='test', squad_index=16, default_spawn=0, available=[0, 1]),
                 maps=[dict(name='test', locations=points, squads=squads)])
    policy = dict(transform=dict(position=dict(x=1., y=2., z=3.), rotation_xyzw=[0., 0., 0., 1.]),
                  candidates=[dict(ranking_offset=[9., 0., 0.], position_offset=[9., -1., 0.])])
    rows = [dict(spawn_index=i, spawn_token=hex(100 + i), spawn_type=8, category=2, team=1, active=True,
                 vehicle_type_token='0x7', vehicle_mountable=True, properties_file='green.zpr',
                 emplacement_origin_xyz=[1., 2., 3.], bunker_exit_policy=policy) for i in (2, 1)]
    exits = dict(format=PROJECTOR.ACQUISITION_EXITS, map='test', field_hospitals=rows)
    model = dict(format=PROJECTOR.ALLOCATION, allocation_scope=PROJECTOR.SCOPE, fresh_family13_pool=True,
                 all_initial_class4_creations_succeed=True,
                 production_without_early_other_class4_creations=True, retail_elf_sha256='e' * 64,
                 maps=[dict(map='other', objects=[dict(object_index=0, spawn_index=5, spawn_token='0x1'),
                                                 dict(object_index=1, spawn_index=9, spawn_token='0x2')])])
    structures = dict(application_id=20231, source_sha256={'vehicle/green.zpr': 'f' * 64})
    structure_raw = PROJECTOR.encode(structures)
    seats = dict(format=PROJECTOR.PLACEMENTS, allocation_scope=PROJECTOR.SCOPE,
                 passenger_pose_scope=PROJECTOR.PASSENGER_SCOPE, passenger_pose_sha256='d' * 64,
                 structure_catalog_sha256=PROJECTOR.sha(structure_raw), vehicle_type_token=7,
                 placements=[dict(properties_source='vehicle/green.zpr', max_occupancy=12,
                                  passenger_seats=12, mounts=[dict(local_offset=[6., 0., 0.], radius=2.)])])
    return spawn, exits, model, structure_raw, seats


class AcquisitionHospitalProjectionTests(unittest.TestCase):
    def project(self, spawn, exits, model, structure_raw, seats):
        spawn_raw, exits_raw = PROJECTOR.encode(spawn), PROJECTOR.encode(exits)
        allocation = PROJECTOR.acquisition_allocation(spawn_raw, exits_raw, PROJECTOR.encode(model))
        promoted = PROJECTOR.promote_acquisition_spawns(spawn_raw, exits_raw, allocation)
        world = PROJECTOR.project_acquisition(promoted, structure_raw, exits_raw, allocation,
                                              [PROJECTOR.encode(seats)])
        return json.loads(allocation), json.loads(promoted), world

    def test_field_hospitals_become_indexed_bunker_passenger_points(self):
        allocation, promoted, world = self.project(*acquisition_inputs())
        self.assertEqual([(row['object_index'], row['spawn_index']) for row in allocation['maps'][0]['objects']],
                         [(0, 1), (1, 2)])
        self.assertTrue(promoted['match_profile']['has_bunkers'])
        kinds = {point['index']: point['kind'] for point in promoted['maps'][0]['locations']}
        self.assertEqual(kinds, {0: 'insertion', 1: 'bunker_passenger', 2: 'bunker_passenger'})
        self.assertEqual(json.loads(promoted['source'])['unsupported_spawn_links'], [])
        self.assertEqual(world['spawn_catalog_sha256'], PROJECTOR.sha(PROJECTOR.encode(promoted)))
        self.assertEqual([row['object_index'] for row in world['placements']], [0, 1])
        self.assertEqual(world['placements'][0]['passenger_seats'], 12)
        self.assertEqual(world['placements'][0]['properties_source'], 'vehicle/green.zpr')

    def test_unselectable_hospitals_join_their_squad_at_the_authored_slot(self):
        spawn, *rest = acquisition_inputs()
        spawn['maps'][0]['locations'][1]['kind'] = 'unsupported'
        spawn['maps'][0]['squads'][0]['available'] = [0]
        spawn['active']['available'] = [0]
        _, promoted, _ = self.project(spawn, *rest)
        self.assertEqual(promoted['active']['available'], [0, 1])

    def test_mismatched_sources_are_refused(self):
        spawn, exits, model, structure_raw, seats = acquisition_inputs()
        model['maps'][0]['objects'][0]['object_index'] = 1
        model['maps'][0]['objects'][1]['object_index'] = 0
        with self.assertRaisesRegex(ValueError, 'spawn order'):
            self.project(spawn, exits, model, structure_raw, seats)
        spawn, exits, model, structure_raw, seats = acquisition_inputs()
        exits['field_hospitals'].pop()
        with self.assertRaisesRegex(ValueError, 'type-8 inventory'):
            self.project(spawn, exits, model, structure_raw, seats)
        spawn, exits, model, structure_raw, seats = acquisition_inputs()
        seats['structure_catalog_sha256'] = '0' * 64
        with self.assertRaisesRegex(ValueError, 'structure catalog'):
            self.project(spawn, exits, model, structure_raw, seats)



sys.path.insert(0, str(SOURCE.parent))
import source_sets  # noqa: E402
from test_v212_vehicle_slots import numbering  # noqa: E402

MAP = 'mag_voz_final'


def numbered_inputs():
    """An invented 2.12 Acquisition spawn catalog with three field-hospital points and the server numbering."""
    level = source_sets.identity(source_sets.V212, 'level:' + MAP)
    points = [dict(index=i, token=0x500 + i, kind='alternate' if i >= 3 else 'unsupported', active=True)
              for i in range(5)]
    links = [dict(index=i, spawn_type=8, category=2, user_class=0, active=True, squad_links=[[1, 0, i, 2]])
             for i in range(3)]
    spawn = dict(format='mag_spawn_catalog', schema_version=1, active=dict(map_name=MAP),
                 match_profile=dict(game_type=1, attacking_faction=0),
                 maps=[dict(name=MAP, owner_faction=2, locations=points, squads=[])],
                 source=json.dumps(dict(map=MAP, level_archive_sha256=level, level_clv_sha256='c' * 64,
                                        game_archive_sha256=source_sets.identity(source_sets.V212, 'game_archive'),
                                        pool_census=dict(qualification='v212_pool_census', census_sha256=['f' * 64],
                                                         engine_sha256=source_sets.identity(source_sets.V212, 'engine')),
                                        unsupported_spawn_links=links)))
    return spawn, numbering(MAP, [(0x500 + i, 8, i, 0x78078fd3) for i in range(3)], emplacement=5)


class ServerAllocationTests(unittest.TestCase):
    def allocate(self, spawn, slots, source_set=source_sets.V212):
        encode = lambda value: json.dumps(value).encode()
        return json.loads(PROJECTOR.server_allocation(encode(spawn), encode(slots), source_set))

    def test_indices_come_from_the_server_numbering(self):
        spawn, slots = numbered_inputs()
        result = self.allocate(spawn, slots)
        self.assertEqual(result['format'], PROJECTOR.ALLOCATION)
        self.assertEqual(result['allocation_scope'], PROJECTOR.SCOPE)
        self.assertEqual((result['qualification'], result['client_entity_family']), ('v212_server_rule', 14))
        self.assertEqual(result['vehicle_slots_sha256'], PROJECTOR.sha(json.dumps(slots).encode()))
        self.assertEqual(result['retail_elf_sha256'], source_sets.identity(source_sets.V212, 'engine'))
        self.assertEqual([(row['object_index'], row['spawn_index'], row['spawn_token'], row['object_id'])
                          for row in result['maps'][0]['objects']],
                         [(5, 0, '0x00000500', '0x0e000005'), (6, 1, '0x00000501', '0x0e000006'),
                          (7, 2, '0x00000502', '0x0e000007')])

    def test_refuses_incomplete_moved_or_foreign_numbering(self):
        spawn, slots = numbered_inputs()
        cases = [(spawn, numbering(MAP, [(0x501, 8, 1, None), (0x502, 8, 2, None)]),
                  'no emplacement number for spawn 0x00000500'),
                 (spawn, numbering(MAP, [(0x500, 8, 4, None), (0x501, 8, 1, None), (0x502, 8, 2, None)]),
                  'index 0, not the family-39 slot 4'),
                 (spawn, numbering('mag_other', []), "not 'mag_voz_final'")]
        bad = copy.deepcopy(slots); bad['source']['engine_sha256'] = source_sets.identity(source_sets.V1, 'engine')
        cases.append((spawn, bad, 'v1.0 input'))
        foreign = copy.deepcopy(spawn)
        foreign['source'] = foreign['source'].replace(
            source_sets.identity(source_sets.V212, 'game_archive'), source_sets.identity(source_sets.V1, 'game_archive'))
        cases.append((foreign, slots, 'not the retail-v2.12 mag_voz_final level'))
        unbound = copy.deepcopy(spawn)
        unbound['source'] = unbound['source'].replace('v212_pool_census', 'native_initial_load')
        cases.append((unbound, slots, 'not bound by a 2.12 pool census'))
        for candidate, layer, error in cases:
            with self.subTest(error=error):
                with self.assertRaisesRegex(ValueError, error):
                    self.allocate(candidate, layer)
        with self.assertRaisesRegex(ValueError, '2.12 source'):
            self.allocate(spawn, slots, source_sets.V1)


class V212PlacerTests(unittest.TestCase):
    """SYNTHETIC: 2.12 placements from the server numbering and invented 2.12 placer sources."""

    def setUp(self):
        self.saved = copy.deepcopy(source_sets.SOURCE_SETS)
        self.saved_clvs = copy.deepcopy(source_sets.LEVEL_CLVS)
        source_sets.LEVEL_CLVS[source_sets.V212][MAP] = 'c' * 64

    def tearDown(self):
        source_sets.SOURCE_SETS.clear()
        source_sets.SOURCE_SETS.update(self.saved)
        source_sets.LEVEL_CLVS.clear()
        source_sets.LEVEL_CLVS.update(self.saved_clvs)

    def inputs(self, game_type=1):
        encode = lambda value: json.dumps(value).encode()  # noqa: E731
        spawn, layer = numbered_inputs()
        spawn['match_profile'].update(game_type=game_type, auto_assign_teams=True, has_bunkers=False)
        spawn['active'].update(squad_index=16, available=[])
        world = spawn['maps'][0]
        world['runtime_indices_verified'] = True
        world['squads'] = [dict(index=16 + i, available=[3, 4]) for i in range(3)]
        V212 = source_sets.V212
        props = dict(faction_id=2, properties_source='vehicle/invented.zpr', sha256='a' * 64,
                     neutral_body=dict(member='m', member_sha256='b' * 64),
                     mounts=[dict(local_offset=[1.0, 0.0, 0.0], radius=2.0)],
                     seats=dict(MaxOccupancy=12, SeatPropertiesList=dict(
                         SeatProperties0=dict(SeatProperties=dict(SeatType='TurretOperatorSeat')),
                         SeatProperties1=dict(SeatProperties=dict(SeatType='PassengerSeat', SeatCount=12)))),
                     dismount_offsets=[dict(index=0, local_xyz=[2.0, -1.0, 0.0]), dict(index=1, local_xyz=[-2.0, -1.0, 0.0])])
        hospitals = [dict(spawn_token='0x%08x' % (0x500 + i), team=1, vehicle_type_token='0x78078fd3',
                          squad_link=dict(team=1, platoon_id=0, squad=('Alpha', 'Bravo', 'Charlie')[i], slot=2))
                     for i in range(3)]
        placer = dict(format=PROJECTOR.V212_PLACER, source_set=V212,
                      retail_elf_sha256=source_sets.identity(V212, 'engine'),
                      retail_game_sha256=source_sets.identity(V212, 'game_archive'),
                      main_archive_sha256=source_sets.identity(V212, 'main_archive'),
                      faction_sources=dict(SVER=props),
                      maps=[dict(map=MAP, owner_faction='SVER', owner_faction_id=2, hospitals=hospitals,
                                 level_source=dict(archive_sha256=source_sets.identity(V212, 'level:' + MAP),
                                                   clv_sha256='c' * 64))])
        placer_raw = encode(placer)
        rotation = [0.0, 1.0, 0.0, 0.0]  # half a turn about world Y
        placements = [dict(spawn_token=row['spawn_token'], placement_xyz=[10.0 * i, 5.0, 0.0], rotation_xyzw=rotation,
                           neutral_exits=[dict(index=1, feet_xyz=[10.0 * i + 2.0, 3.5, 0.0])])
                      for i, row in enumerate(hospitals)]
        clearance = dict(format=PROJECTOR.V212_CLEARANCE, source_set=V212, placer_inputs_sha256=PROJECTOR.sha(placer_raw),
                         maps=[dict(map=MAP, placements=placements)])
        pose = dict(format=PROJECTOR.V212_POSE, source_set=V212, scope=PROJECTOR.PASSENGER_SCOPE,
                    placer_inputs_sha256=PROJECTOR.sha(placer_raw),
                    models=[dict(faction='SVER', properties_sha256='a' * 64, body_member_sha256='b' * 64,
                                 local_position_xyz=[0.0, 0.0, 0.0], seats=12, occupant_visible=None)])
        structures = dict(application_id=20231, source_set=V212,
                          source_archive_sha256=source_sets.identity(V212, 'game_archive'),
                          source_sha256={'vehicle/invented.zpr': 'a' * 64})
        return [encode(value) for value in (spawn, layer, structures, clearance, pose)] + [placer_raw]

    def project(self, spawn, layer, structures, clearance, pose, placer):
        allocation = PROJECTOR.server_allocation(spawn, layer, source_sets.V212)
        level = PROJECTOR.v212_sources(placer, clearance, pose, MAP)[1]
        promoted = PROJECTOR.promote_v212_spawns(spawn, level, allocation)
        return json.loads(promoted), PROJECTOR.project_v212(promoted, structures, placer, clearance, pose, allocation)

    def test_numbering_and_placer_sources_make_the_placements(self):
        promoted, result = self.project(*self.inputs())
        self.assertTrue(promoted['match_profile']['has_bunkers'])
        self.assertEqual([row['available'] for row in promoted['maps'][0]['squads']], [[3, 4, 0], [3, 4, 1], [3, 4, 2]])
        self.assertEqual([(row['object_index'], row['spawn_index']) for row in result['placements']],
                         [(5, 0), (6, 1), (7, 2)])
        first = result['placements'][0]
        self.assertEqual(first['exit']['candidates'][0]['ranking_offset'], [-2.0, -1.0, 0.0])
        self.assertEqual([round(v, 6) for v in first['exit']['candidates'][0]['position_offset']], [-2.0, -1.5, 0.0])
        self.assertEqual((first['max_occupancy'], first['passenger_seats'], first['properties_source']),
                         (12, 12, 'vehicle/invented.zpr'))
        self.assertEqual(result['vehicle_type_token'], 0x78078fd3)

    def test_a_promoted_catalog_only_takes_its_placements(self):
        names = ('spawn_catalog', 'vehicle_slots', 'structures', 'clearance', 'passenger_pose', 'authored_hospitals')
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            args = SimpleNamespace(mode='acquisition', source_set=source_sets.V212, check=False, allocation=None,
                                   allocation_model=None, field_hospitals=None, seat_reference=None,
                                   allocation_output=root / 'allocation', qualified_spawn_output=root / 'promoted',
                                   output=root / 'placements')
            for name, raw in zip(names, self.inputs()):
                setattr(args, name, root / name)
                (root / name).write_bytes(raw)
            PROJECTOR.main_v212_placer(args)
            # A later projector changed the promoted catalog: only the placements and allocation follow it.
            changed = json.loads((root / 'promoted').read_bytes())
            changed['note'] = 'later step'
            args.spawn_catalog = root / 'final'
            args.spawn_catalog.write_bytes(json.dumps(changed).encode())
            args.allocation_output, args.output = root / 'allocation-2', root / 'placements-2'
            with self.assertRaisesRegex(ValueError, 'a promoted one takes none'):
                PROJECTOR.main_v212_placer(args)
            args.qualified_spawn_output = None
            PROJECTOR.main_v212_placer(args)
            self.assertEqual((root / 'allocation').read_bytes(), (root / 'allocation-2').read_bytes())
            first, final = (json.loads((root / name).read_bytes()) for name in ('placements', 'placements-2'))
            self.assertEqual(final['spawn_catalog_sha256'], PROJECTOR.sha(args.spawn_catalog.read_bytes()))
            self.assertEqual(first['placements'], final['placements'])

    def test_unbound_or_v1_sources_are_refused(self):
        spawn, layer, structures, clearance, pose, placer = self.inputs()
        doc = json.loads(clearance); doc['placer_inputs_sha256'] = '0' * 64
        with self.assertRaisesRegex(ValueError, 'clearance is not bound'):
            self.project(spawn, layer, structures, json.dumps(doc).encode(), pose, placer)
        doc = json.loads(placer); doc['retail_elf_sha256'] = source_sets.identity(source_sets.V1, 'engine')
        with self.assertRaisesRegex(ValueError, 'not the 2.12 placer sources'):
            self.project(spawn, layer, structures, clearance, pose, json.dumps(doc).encode())
        doc = json.loads(pose); doc['models'][0]['local_position_xyz'] = [0.0, 1.0, 0.0]
        doc = json.dumps(doc).encode()
        bound = json.loads(clearance)
        with self.assertRaisesRegex(ValueError, 'passenger local pose'):
            self.project(spawn, layer, structures, json.dumps(bound).encode(), doc, placer)
        doc = json.loads(spawn); doc['maps'][0]['runtime_indices_verified'] = False
        with self.assertRaisesRegex(ValueError, 'not bound by the 2.12 pool census'):
            self.project(json.dumps(doc).encode(), layer, structures, clearance, pose, placer)


if __name__ == '__main__':
    unittest.main()
