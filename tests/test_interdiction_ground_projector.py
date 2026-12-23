"""Synthetic checks of project-retail-interdiction-ground.py: invented points, seats and digests only.

Real identities appear only as the pinned source-set strings the tool compares against.
"""
import copy
import json
from pathlib import Path
import runpy
import sys
import unittest
import zlib

ROOT = Path(__file__).resolve().parents[1]
TOOLS = ROOT / 'tools/extraction'
sys.path[:0] = [str(TOOLS), str(ROOT / 'tests')]
import source_sets  # noqa: E402
from test_v212_ground_sources import envelope  # noqa: E402
from test_v212_vehicle_slots import numbering  # noqa: E402

TOOL = runpy.run_path(str(TOOLS / 'project-retail-interdiction-ground.py'))
sha = TOOL['sha']
V212 = source_sets.V212
ENGINE = source_sets.identity(V212, 'engine')
MAP = 'mag_interdiction_raven_final'
TOKEN = zlib.crc32(b'apc')
RAVEN, SVER = 1, 2
OFFSET = 1.5
REGISTRY = b'''VehicleTable = { Vehicle_Types = { Unit = { VehicleTypeData = { Type = "APC",
  Faction_Black = { Vehicle_Data = { V = { VehicleData = { ModifierLevel = "0", PropertiesFileName = "a.zpr" } } } },
  Faction_Red = { Vehicle_Data = { V = { VehicleData = { ModifierLevel = "0", PropertiesFileName = "a.zpr" } } } },
  Faction_Green = { Vehicle_Data = { V = { VehicleData = { ModifierLevel = "0", PropertiesFileName = "a.zpr" } } } }
} } } }'''
SEATS = b'''GroundVehicleProperties = { Seats = { SeatPropertiesList = {
  SeatProperties0 = { SeatProperties = { SeatType = "VehicleOperatorSeat", occupantIsVisible = "false" } },
  SeatProperties1 = { SeatProperties = { SeatType = "TurretOperatorSeat", occupantIsVisible = "false" } },
  SeatProperties2 = { SeatProperties = { SeatType = "PassengerSeat", SeatCount = "2", occupantIsVisible = "false" } }
} } }'''


def encode(value):
    return json.dumps(value).encode()


def read_member(name):
    return REGISTRY if name.endswith('vehicles.zpr') else SEATS


def token(i):
    return 0x900 + i


def position(i):
    return [100. + 10 * i, 5., 50.]


def inputs():
    """One squad per side: points 0 and 2 are the APC insertions, 1 and 3 their on-foot alternates."""
    locations = [dict(index=i, token=token(i), active=True, yaw=0, position=dict(zip('xyz', position(i))),
                      kind='infantry' if i % 2 else 'unsupported') for i in range(4)]
    squads = [dict(index=16 * team, team=team, platoon=0, squad=0, faction=None, available=[2 * team + 1],
                   default_spawn=2 * team + 1) for team in range(2)]
    source = dict(clv_sha256='c' * 64, level_archive_sha256='1' * 64,
                  omissions=['APC insertion, vehicles', 'Spawn heights'])
    spawns = dict(format='mag_spawn_catalog', schema_version=1, source=json.dumps(source),
                  active=dict(map_name=MAP, squad_index=0, available=[1], default_spawn=1),
                  match_profile=dict(game_type=5, attacking_faction=SVER, spawn_wave_ms=[20000, 15000]),
                  maps=[dict(name=MAP, owner_faction=RAVEN, runtime_indices_verified=True, locations=locations,
                             squads=squads)])
    layer = envelope('mag_v212_spawn_pool_bindings', client_entity_family=39, index_basis='slot',
                     pool_order_equals_index=None,
                     points=[{'token': f'0x{token(i):08x}', 'index': i, 'slot': i, 'active': True,
                              'packed_id': f'0x{39 << 24 | 0x800000 | i:08x}'} for i in range(4)])
    layer.update(map_name=MAP, row=dict(mode='interdiction', attacking_faction=SVER, defending_faction=RAVEN))
    variant = dict(properties_member='/run/mag/ps3/scripts/vehicle/a.zpr', properties_sha256='e' * 64,
                   placement_y_offset=OFFSET, health_quarter_points=800, passenger_seats=[2, 3], maximum_occupancy=2)
    sources = dict(
        format=TOOL['SOURCES']['AUTHORED_FORMAT'], source_set=V212,
        game_archive_sha256=source_sets.identity(V212, 'game_archive'),
        variants={f'3:{name}': variant for name in TOOL['FACTIONS']},
        maps=[dict(map=MAP, level_archive_sha256='1' * 64, level_clv_sha256='c' * 64, points=[
            dict(token=f'0x{token(2 * team):08x}', team=team, spawn_type=3, user_class=0, category=0,
                 authored_active=True, vehicle_type_token=f'0x{TOKEN:08x}', resolved_vehicle_type_token=f'0x{TOKEN:08x}',
                 squad_links=[dict(team=team, platoon_id=0, squad=squad_name(0), slot=0)],
                 source_transform=dict(position_xyz=position(2 * team), rotation_xyzw=[0., 0., 0., 1.]))
            for team in range(2)])])
    slots = numbering(MAP, [(token(i), 3, i, TOKEN) for i in (0, 2)], ground=4)
    exits = dict(format='mag_v212_ground_exits', source_set=V212, ground_sources_sha256=None, rows=[
        dict(map=MAP, spawn_token=f'0x{token(2 * team):08x}', faction=faction,
             qualification='neutral_static_ground_and_clearance', provenance=dict(world='f' * 64),
             placement_checks=dict(authored_floor_gap_m=0.001),
             vehicle_world_position=[position(2 * team)[0], 5. + OFFSET, 50.], rotation_xyzw=[0., 0., 0., 1.],
             candidates=[dict(position_world=[position(2 * team)[0] + 3., 5., 50.], ranking_offset_model=[3., 0., 0.])])
        for team in range(2) for faction in range(3)])
    return dict(spawns=spawns, layer=layer, sources=sources, slots=slots, exits=exits)


def squad_name(number):
    return next(name for name, value in TOOL['SQUADS'].items() if value == number)


def project(change=lambda data: None, unbind=False):
    data = inputs()
    change(data)
    data['exits']['ground_sources_sha256'] = '0' * 64 if unbind else sha(encode(data['sources']))
    return TOOL['vehicles'](*(encode(data[name]) for name in ('spawns', 'layer', 'sources', 'slots', 'exits')),
                            read_member)


class InterdictionGroundTests(unittest.TestCase):
    def test_every_squad_gets_its_apc_first_and_keeps_its_on_foot_spawn(self):
        spawn_raw, ground_raw = project()
        spawns, ground = json.loads(spawn_raw), json.loads(ground_raw)
        pool = spawns['maps'][0]
        self.assertEqual([(s['available'], s['default_spawn']) for s in pool['squads']], [([0, 1], 0), ([2, 3], 2)])
        self.assertEqual((spawns['active']['available'], spawns['active']['default_spawn']), ([0, 1], 0))
        self.assertEqual([row['kind'] for row in pool['locations']],
                         ['vehicle_passenger', 'infantry', 'vehicle_passenger', 'infantry'])
        # Our own numbering, the attackers' faction on team 0 and the home faction on team 1.
        self.assertEqual([(v['index'], v['spawn_point_index'], v['team'], v['faction'], v['initial_state'])
                          for v in ground['vehicles']], [(4, 0, 0, SVER, 2), (5, 2, 1, RAVEN, 2)])
        first = ground['vehicles'][0]
        self.assertEqual((first['position']['y'], first['passenger_seats'], first['maximum_occupancy']),
                         (5. + OFFSET, [2, 3], 2))
        self.assertEqual(first['passenger_exit_candidates'],
                         [dict(ranking_offset=[3., 0., 0.], position_offset=[3., -OFFSET, 0.])])
        self.assertEqual([(d['vehicle_index'], d['seat']) for d in ground['driver_seats']], [(4, 0), (5, 0)])
        self.assertEqual([[s['seat'] for s in row['seats']] for row in ground['seat_visibility']['vehicles']],
                         [[0, 2, 3]] * 2)
        self.assertEqual(ground['source']['creation_scope'], 'native_interdiction_vehicle_source_points')
        self.assertEqual(ground['source']['spawn_catalog_sha256'], sha(spawn_raw))
        source = json.loads(spawns['source'])
        self.assertEqual(source['pool_census']['layer_sha256'], ground['source']['native_binding_sha256'])
        self.assertEqual(source['omissions'], ['Spawn heights'])
        self.assertEqual(project(), (spawn_raw, ground_raw))

    def test_inputs_that_do_not_fit_are_refused(self):
        def edit(path, value):
            def change(data):
                *parents, last = path
                for key in parents:
                    data = data[key]
                data[last] = value
            return change

        point, squad = ('sources', 'maps', 0, 'points', 0), ('spawns', 'maps', 0, 'squads', 0)
        for message, change in (
                ('Interdiction spawn catalog', edit(('spawns', 'match_profile', 'game_type'), 2)),
                ('another level', edit(('sources', 'maps', 0, 'level_clv_sha256'), 'd' * 64)),
                ('APC insertions only', edit((*point, 'spawn_type'), 7)),
                ('one faction on both sides', edit(('spawns', 'match_profile', 'attacking_faction'), RAVEN)),
                ('differs from its source', edit(('spawns', 'maps', 0, 'locations', 0, 'position', 'x'), 7.)),
                ('static floor', edit(('exits', 'rows', 2, 'placement_checks', 'authored_floor_gap_m'), 0.2)),
                ('static floor', edit(('exits', 'rows', 2, 'placement_checks', 'authored_floor_gap_m'), None)),
                ('first spawn', edit((*point, 'squad_links', 0, 'slot'), 1)),
                ('first spawn', edit((*squad, 'available'), [0, 1])),
                ('squad has no APC', lambda data: data['spawns']['maps'][0]['squads'].append(
                    dict(index=1, team=0, platoon=0, squad=1, faction=None, available=[3], default_spawn=3))),
                ('Unqualified exits', edit(('exits', 'rows', 2, 'qualification'), 'unqualified')),
                ('v1.0', edit(('sources', 'note'), source_sets.identity(source_sets.V1, 'engine')))):
            with self.subTest(message=message), self.assertRaisesRegex(ValueError, message):
                project(change)
        with self.assertRaisesRegex(ValueError, 'Unbound'):
            project(unbind=True)

    def variants(self):
        return dict(schema=TOOL['UNBOUND_TURRETS'], profiles=[], variants=[{}, {}, {}],
                    source=dict(retail_elf_sha256=ENGINE, vehicle_type_token=TOKEN))

    def test_gunner_rules_are_bound_to_each_profile(self):
        spawn, ground = project()
        rules = json.loads(TOOL['turrets'](encode(self.variants()), [(spawn, ground)]))
        self.assertEqual(rules['schema'], 'mag_interdiction_apc_turrets_v1')
        self.assertEqual(rules['profiles'], [dict(
            map_name=MAP, spawn_catalog_sha256=sha(spawn), ground_catalog_sha256=sha(ground),
            vehicles=[dict(vehicle_index=4, spawn_point_index=0, spawn_point_token=token(0), faction=SVER),
                      dict(vehicle_index=5, spawn_point_index=2, spawn_point_token=token(2), faction=RAVEN)])])
        with self.assertRaisesRegex(ValueError, 'distinct'):
            TOOL['turrets'](encode(self.variants()), [(spawn, ground)] * 2)
        with self.assertRaisesRegex(ValueError, 'not this profile'):
            TOOL['turrets'](encode(self.variants()), [(spawn + b' ', ground)])
        with self.assertRaisesRegex(ValueError, 'unbound'):
            TOOL['turrets'](encode(dict(self.variants(), profiles=[{}])), [(spawn, ground)])

    def test_rules_name_their_documents_and_each_factions_wreck(self):
        spawn, ground = project()
        bodies = dict(vehicles=[dict(
            vehicle_type_token=TOKEN, faction=f, maximum_health_quarter_points=800,
            capabilities=dict(destruction=dict(value=f), hulk_template=0x50 + f, delivered_inert_seconds=None))
            for f in range(3)])
        rules = json.loads(TOOL['config'](spawn, ground, encode(bodies), dict(ground_damage=('d.json', b'{}'))))
        self.assertEqual((rules['schema'], rules['map_name'], rules['team_interval_ms']),
                         ('mag_interdiction_ground_v1', MAP, [20000, 15000]))
        self.assertEqual([(v['faction'], v['capabilities']['hulk_template']) for v in rules['vehicles']],
                         [(RAVEN, 0x51), (SVER, 0x52)])
        self.assertEqual(rules['ground_damage'], dict(path='d.json', sha256=sha(b'{}')))
        for field, value in (('maximum_health_quarter_points', 4), ('capabilities', dict(
                destruction={}, hulk_template=None, delivered_inert_seconds=None))):
            changed = copy.deepcopy(bodies)
            changed['vehicles'][RAVEN][field] = value
            with self.subTest(field=field), self.assertRaises(ValueError):
                TOOL['config'](spawn, ground, encode(changed), {})


if __name__ == '__main__':
    unittest.main()
