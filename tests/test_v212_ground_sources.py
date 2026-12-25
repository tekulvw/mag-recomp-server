"""Synthetic checks of tools/extraction/project-retail-v212-ground-sources.py (no game files)."""
import json
import runpy
import unittest
from pathlib import Path

from test_v212_vehicle_slots import numbering

TOOLS = Path(__file__).resolve().parents[1] / 'tools/extraction'
TOOL = runpy.run_path(str(TOOLS / 'project-retail-v212-ground-sources.py'))
SETS = runpy.run_path(str(TOOLS / 'source_sets.py'))
ENGINE = SETS['identity']('retail-v2.12', 'engine')
MAP = 'invented_domination_map'


def envelope(fmt, **body):
    return dict(format=fmt, schema_version=1, map_name=MAP,
                row={'mode': 'domination', 'attacking_faction': 0, 'defending_faction': 1},
                source={'engine_sha256': ENGINE, 'census_sha256': ['c' * 64], 'authored_sha256': {'spawns': ['d' * 64]},
                        'joiner': 'tools/extraction/join-v212-pool-census.py', 'qualification': 'v212_pool_census'},
                **body)


def authored_document(points=4):
    rows = []
    for i in range(points):
        apc = i % 2 == 0
        rows.append({'token': f'0x{0x1000 + i:08x}', 'spawn_type': 3 if apc else 7, 'user_class': 0 if apc else 1,
                     'category': 0, 'team': 0 if apc else 1, 'authored_active': True,
                     'vehicle_type_token': '0x4dd03111' if apc else '0xcdccf30a', 'registered_type': 'X',
                     'snap_to_terrain': False,
                     'squad_links': [{'team': 0, 'platoon_id': 0, 'squad': 'Alpha', 'slot': 0}] if apc else [],
                     'source_transform': {'position_xyz': [i, 0., 1.], 'rotation_euler_degrees': [0., 0., 0.],
                                          'rotation_xyzw': [0., 0., 0., 1.]}})
    variant = {'type': 3, 'faction': 0, 'properties_member': 'm', 'properties_sha256': 'e' * 64,
               'placement_y_offset': 1.0, 'passenger_seats': list(range(5, 16)), 'maximum_occupancy': 11,
               'health_quarter_points': 800, 'body': {'member': 'b', 'member_sha256': 'f' * 64}}
    return {'format': TOOL['AUTHORED_FORMAT'], 'schema_version': 1, 'source_set': 'retail-v2.12',
            'game_archive_sha256': SETS['identity']('retail-v2.12', 'game_archive'),
            'main_archive_sha256': SETS['identity']('retail-v2.12', 'main_archive'), 'registry_sha256': 'a' * 64,
            'maps': [{'map': MAP, 'level_archive_sha256': '1' * 64, 'level_clv_sha256': '2' * 64, 'points': rows}],
            'variants': {'3:Valor': variant, '9:Valor': dict(variant, type=9)}}


def spawn_layer(document, order):
    points = []
    for index, token in enumerate(order):
        points.append({'token': token, 'index': index, 'slot': index,
                       'packed_id': f'0x{39 << 24 | 0x800000 | index:08x}', 'active': True})
    return envelope('mag_v212_spawn_pool_bindings', client_entity_family=39, index_basis='slot',
                    pool_order_equals_index=None, points=points)


def raw(value):
    return json.dumps(value).encode()


class GroundSourcesTest(unittest.TestCase):
    def setUp(self):
        self.document = authored_document()
        self.tokens = [row['token'] for row in self.document['maps'][0]['points']]
        self.order = self.tokens[::-1]  # family-39 slot order

    def slots(self, points=None, **first_index):
        rows = self.document['maps'][0]['points'] if points is None else points
        order = {token: slot for slot, token in enumerate(self.order)}
        return numbering(MAP, [(int(row['token'], 16), row['spawn_type'], order[row['token']],
                                int(row['vehicle_type_token'], 16)) for row in rows], **first_index)

    def bound(self, slots=None, layers=None):
        layers = layers or [spawn_layer(self.document, self.order)]
        return TOOL['bind'](raw(self.document), {MAP: (raw(slots or self.slots()), [raw(row) for row in layers])})

    def test_bind_takes_server_numbers_and_census_spawn_slots(self):
        result = self.bound()
        rows = result['maps'][0]['rows']
        # The spawn slots run against the authored list; indices follow the slots, roles the points.
        self.assertEqual([(row['object_index'], row['spawn_point_index'], row['spawn_point_token'], row['spawn_type'])
                          for row in rows],
                         [(0, 0, self.tokens[3], 7), (1, 1, self.tokens[2], 3), (2, 2, self.tokens[1], 7),
                          (3, 3, self.tokens[0], 3)])
        self.assertTrue(all(row['source_family'] == 35 for row in rows))
        self.assertEqual(result['client_entity_families'], {'ground': 1, 'spawn': 39})
        self.assertEqual(result['maps'][0]['owner_faction'], 'Raven')
        self.assertEqual((result['allocation_scope'], result['index_basis']),
                         (TOOL['ALLOCATION_SCOPE'], 'server_rule'))
        self.assertEqual(result['vehicle_slots'][MAP]['vehicle_slots_sha256'], TOOL['sha'](raw(self.slots())))
        self.assertEqual(set(result['variants']), {'3:Valor'})
        self.assertEqual(result['native_elf_sha256'], ENGINE)
        moved = self.bound(self.slots(ground=16))['maps'][0]['rows']
        self.assertEqual([row['object_index'] for row in moved], [16, 17, 18, 19])
        self.assertEqual([row['spawn_point_index'] for row in moved], [0, 1, 2, 3])

    def test_the_engine_alias_makes_a_point_a_truck_point(self):
        registry = {'0xcdccf30a': {'Type': 'Truck'}, '0x4dd03111': {'Type': 'APC'}}
        alias = {'0x0000abcd': '0xcdccf30a'}
        self.assertEqual(TOOL['resolve_type']('0x0000abcd', registry, alias), ('0xcdccf30a', {'Type': 'Truck'}))
        self.assertEqual(TOOL['resolve_type']('0x4dd03111', registry, alias), ('0x4dd03111', {'Type': 'APC'}))
        self.assertEqual(TOOL['resolve_type']('0x00001234', registry, alias), ('0x00001234', None))
        with self.assertRaisesRegex(ValueError, 'not the registry Truck'):
            TOOL['resolve_type']('0x4dd03111', registry, {'0x0000abcd': '0x4dd03111'})
        with self.assertRaisesRegex(ValueError, 'is a registry type'):
            TOOL['resolve_type']('0x4dd03111', registry, {'0x4dd03111': '0xcdccf30a'})
        # The numbering keeps the authored token; the vehicle is created with the resolved one.
        point = self.document['maps'][0]['points'][1]
        point.update(vehicle_type_token='0x0000abcd', resolved_vehicle_type_token='0xcdccf30a')
        rows = {row['spawn_point_token']: row for row in self.bound()['maps'][0]['rows']}
        self.assertEqual(rows[point['token']]['vehicle_type_token'], '0xcdccf30a')

    def test_type_alias_reads_the_engine_witnesses(self):
        values = {'truck_token_high': 0xcdcc, 'truck_token_low': 0xf30a, 'alias_token_high': 0, 'alias_token_low': 0xabcd}
        seen = {}

        def native_values(witnesses, engine, section, kinds):
            seen.update(witnesses=witnesses, engine=engine, section=section, kinds=kinds)
            return {'values': values}
        scope = TOOL['type_alias'].__globals__
        original = scope['runpy']
        scope['runpy'] = type('R', (), {'run_path': staticmethod(lambda path: {'native_values': native_values})})
        try:
            self.assertEqual(TOOL['type_alias'](b'engine', b'witnesses'), {'0x0000abcd': '0xcdccf30a'})
        finally:
            scope['runpy'] = original
        self.assertEqual((seen['section'], seen['kinds']['resolve_code']), ('bodies_vehicle_alias', 'code'))

    def test_bind_covers_every_captured_row_of_a_map(self):
        first, second = (spawn_layer(self.document, self.order) for _ in range(2))
        second['row'] = dict(second['row'], attacking_faction=2)
        second['source'] = dict(second['source'], census_sha256=['e' * 64])
        result = self.bound(layers=[first, second])
        self.assertEqual((len(result['spawn_layer_sha256']), result['census_sha256']), (2, ['c' * 64, 'e' * 64]))
        self.assertEqual(result['maps'], self.bound(layers=[first])['maps'])
        second['row']['defending_faction'] = 0
        with self.assertRaisesRegex(ValueError, 'different defenders'):
            self.bound(layers=[first, second])
        with self.assertRaisesRegex(ValueError, 'duplicate spawn layers'):
            self.bound(layers=[first, first])

    def test_bind_refuses_a_numbering_that_does_not_fit(self):
        points = self.document['maps'][0]['points']
        with self.assertRaisesRegex(ValueError, f'no ground number for spawn {self.tokens[0]}'):
            self.bound(self.slots(points[1:]))
        moved = spawn_layer(self.document, self.order[1:] + self.order[:1])
        with self.assertRaisesRegex(ValueError, 'not the family-39 slot'):
            self.bound(layers=[moved])
        with self.assertRaisesRegex(ValueError, 'lacks an authored APC'):
            self.bound(layers=[spawn_layer(self.document, self.order[1:])])
        slots = self.slots()
        slots['families']['ground']['entries'][0]['vehicle_type_token'] = '0x4dd03111'  # the APC type at a truck point
        with self.assertRaisesRegex(ValueError, 'another authored vehicle'):
            self.bound(slots)
        v1 = spawn_layer(self.document, self.order)
        v1['source']['engine_sha256'] = SETS['identity']('retail-v1.0', 'engine')
        with self.assertRaisesRegex(ValueError, '2.12 engine'):
            self.bound(layers=[v1])

    def test_variant_facts_cap_worker_occupancy_at_the_passenger_seats(self):
        def seat(kind, count=1, name=''):
            return {'SeatProperties': {'SeatType': kind, 'Name': name, 'SeatCount': count,
                                       'occupantIsVisible': False}}
        props = {'Seats': {'MaxOccupancy': 16, 'SeatPropertiesList': [
            seat('VehicleOperatorSeat'), seat('TurretOperatorSeat', name='turret_01'),
            seat('TurretOperatorSeat', 3), seat('PassengerSeat', 11)]},
            'DamageProperties': {'MaxHitpoints': 200, 'DestroyDamageValue': 300},
            'Placement_Y_Offset': 1.075, 'WheelPhantomRadiusDimensions': '1.5 0.55 3.15',
            'WheelPhantomOffset': '0 -0.9 -0.1'}
        facts = TOOL['variant_facts'](props, 'member', b'raw')
        self.assertEqual(facts['passenger_seats'], list(range(5, 16)))
        self.assertEqual((facts['authored_max_occupancy'], facts['maximum_occupancy']), (16, 11))
        self.assertEqual(facts['health_quarter_points'], 800)
        self.assertEqual(facts['placement_y_offset'], 1.0750000476837158)
        self.assertEqual(facts['wheel_phantom']['offset'], [0.0, -0.9, -0.1])

    def test_authored_refuses_a_v1_archive(self):
        with self.assertRaisesRegex(ValueError, 'game_archive'):
            TOOL['authored'](b'v1 bytes', b'', [], {})


if __name__ == '__main__':
    unittest.main()


GROUND = runpy.run_path(str(TOOLS / 'project-retail-domination-ground.py'))
VISIBILITY = runpy.run_path(str(TOOLS / 'project-retail-ground-seat-visibility.py'))
GAME = SETS['identity']('retail-v2.12', 'game_archive')


class DominationGroundV212Test(unittest.TestCase):
    def test_profile_must_share_the_census_and_name_no_v1_evidence(self):
        source = {'source_set': 'retail-v2.12', 'allocation_scope': GROUND['V212_SCOPE'], 'native_elf_sha256': ENGINE,
                  'original_game_sha256': GAME, 'spawn_layer_sha256': ['9' * 64]}
        provenance = {'game_archive_sha256': GAME, 'pool_census': {'layer_sha256': '9' * 64, 'engine_sha256': ENGINE}}
        GROUND['check_v212_sources'](source, provenance, b'{}', b'{}')
        for broken in (dict(provenance, pool_census={'layer_sha256': '8' * 64, 'engine_sha256': ENGINE}),
                       dict(provenance, game_archive_sha256='0' * 64)):
            with self.assertRaises(ValueError):
                GROUND['check_v212_sources'](source, broken, b'{}', b'{}')
        with self.assertRaises(ValueError):
            GROUND['check_v212_sources'](dict(source, allocation_scope='successful_production_fresh_level_load_type1'),
                                         provenance, b'{}', b'{}')
        with self.assertRaises(ValueError):  # a v1.0 capture named anywhere in the exits
            GROUND['check_v212_sources'](source, provenance, b'{}', ('"7ef4dd3e' + '0' * 56 + '"').encode())


class SeatVisibilityV212Test(unittest.TestCase):
    def test_reads_keyless_2_12_seat_lists(self):
        registry = ('VehicleTable = {Vehicle_Types = {Vehicle_Type0 = {VehicleTypeData = {Type = "APC", '
                    'Faction_Green = {Vehicle_Data = {Vehicle_Data0 = {VehicleData = {ModifierLevel = "0", '
                    'PropertiesFileName = "invented.zpr"}}}}}}}}').encode()
        props = ('GroundVehicleProperties = {Seats = {MaxOccupancy = "16", SeatPropertiesList = {'
                 '{SeatProperties = {Name = "driver_seat", SeatType = "VehicleOperatorSeat", occupantIsVisible = "false"}},'
                 '{SeatProperties = {Name = "turret_01", SeatType = "TurretOperatorSeat", occupantIsVisible = "false"}},'
                 '{SeatProperties = {Name = "", SeatType = "PassengerSeat", SeatCount = "3", occupantIsVisible = "true"}}'
                 '}}}').encode()
        members = {'/run/mag/ps3/scripts/vehicles.zpr': registry, '/run/mag/ps3/scripts/vehicle/invented.zpr': props}
        ground = {'format': 'mag_ground_vehicles', 'schema_version': 1,
                  'source': {'native_elf_sha256': ENGINE, 'creation_scope': 'native_domination_vehicle_source_points'},
                  'vehicles': [{'index': 0, 'vehicle_type_token': 0x4dd03111, 'faction': 0, 'modifier': 0,
                                'passenger_seats': [2, 3, 4]}],
                  'driver_seats': [{'vehicle_index': 0, 'seat': 0}]}
        result = VISIBILITY['project_v212'](ground, GAME, members.__getitem__)
        self.assertEqual(result['seat_visibility']['vehicles'][0]['seats'],
                         [{'seat': 0, 'occupant_visible': False}] + [{'seat': s, 'occupant_visible': True} for s in (2, 3, 4)])
        with self.assertRaises(ValueError):
            VISIBILITY['project_v212'](dict(ground, source=dict(ground['source'], native_elf_sha256='0' * 64)),
                                       GAME, members.__getitem__)
        bad = dict(ground, vehicles=[dict(ground['vehicles'][0], passenger_seats=[1, 2, 3])])
        with self.assertRaises(ValueError):
            VISIBILITY['project_v212'](bad, GAME, members.__getitem__)


class CanonicalQuaternionTest(unittest.TestCase):
    def test_w_is_never_negative(self):
        self.assertEqual(TOOL['canonical_quaternion']([0.1, 0.2, 0.3, -0.9]), [-0.1, -0.2, -0.3, 0.9])
        self.assertEqual(TOOL['canonical_quaternion']([0.0, 1.0, 0.0, 0.0]), [0.0, 1.0, 0.0, 0.0])


SQUAD_NAMES = ('Alpha', 'Bravo', 'Charlie', 'Delta')


def domination_profile(apc_slots=(12, 2, 30), motor_slots=(0, 7), layer='9' * 64):
    """A census-bound 2.12 Domination spawn catalog, ground source and exits for one profile.

    Spawn index i holds ground point i; APCs first in spawn order, motor pools after. The vehicle
    indices follow neither: no consumer may read a role or an order from them. Each APC restores the
    category-0 default of squad i, whose Basic fallback point is 40 + i.
    """
    rows, locations, unsupported, squads, fallbacks, exits = [], [], [], [], [], []
    kinds = [(3, slot) for slot in apc_slots] + [(7, slot) for slot in motor_slots]
    for spawn_index, (kind, slot) in enumerate(kinds):
        apc = kind == 3
        point = f'0x{0x7000 + spawn_index:08x}'
        platoon, squad = divmod(spawn_index, 4)
        links = [{'team': 0, 'platoon_id': platoon, 'squad': SQUAD_NAMES[squad], 'slot': 0}] if apc else []
        rows.append({'object_index': slot, 'spawn_point_index': spawn_index, 'spawn_point_token': point,
                     'vehicle_type_token': '0x4dd03111' if apc else '0xcdccf30a', 'spawn_type': kind,
                     'user_class': 0 if apc else 1, 'team': 0 if apc else 1, 'source_family': 35,
                     'authored_active': True, 'squad_links': links,
                     'source_transform': {'position_xyz': [10. + spawn_index, 2., 4.], 'rotation_xyzw': [0., 0., 0., 1.]}})
        locations.append({'index': spawn_index, 'token': int(point, 16), 'kind': 'unsupported', 'active': True,
                          'position': {'x': 10. + spawn_index, 'y': 2., 'z': 4.}})
        unsupported.append({'index': spawn_index, 'spawn_type': kind, 'category': 0, 'user_class': 0 if apc else 1,
                            'active': True, 'squad_links': [[0, platoon, squad, 0]] if apc else []})
        if apc:
            fallback = 40 + spawn_index
            locations.append({'index': fallback, 'token': 0x7100 + spawn_index, 'kind': 'alternate', 'active': True,
                              'position': {'x': 1., 'y': 2., 'z': 3.}})
            squads.append({'index': spawn_index, 'team': 0, 'platoon': platoon, 'squad': squad,
                           'available': [fallback], 'default_spawn': fallback})
            fallbacks.append({'squad_index': spawn_index, 'default_spawn': fallback, 'policy': 'synthetic'})
            exits.append({'map': MAP, 'spawn_token': point, 'faction': 0,
                          'qualification': 'neutral_static_ground_and_clearance', 'provenance': {'synthetic': True},
                          'vehicle_world_position': [10. + spawn_index, 2.5, 4.], 'rotation_xyzw': [0., 0., 0., 1.],
                          'candidates': [{'position_world': [12. + spawn_index, 2., 4.],
                                          'ranking_offset_model': [1., 0., 0.]}]})
    rows.sort(key=lambda row: row['object_index'])
    variant = {'source_member': 'm', 'source_sha256': 'e' * 64, 'placement_y_offset': 0.5,
               'health_quarter_points': 800}
    source = {'format': 'mag_domination_ground_sources_v1', 'source_set': 'retail-v2.12',
              'allocation_scope': GROUND['V212_SCOPE'], 'index_basis': 'server_rule',
              'native_elf_sha256': ENGINE, 'original_game_sha256': GAME,
              'spawn_layer_sha256': [layer], 'spawn_bindings_sha256': '8' * 64,
              'maps': [{'map': MAP, 'owner_faction': 'Raven', 'source': {'archive_sha256': '1' * 64,
                                                                          'clv_sha256': '2' * 64}, 'rows': rows}],
              'variants': {'3:Valor': dict(variant, faction=0, type=3, passenger_seats=list(range(5, 16)),
                                           maximum_occupancy=11),
                           '7:Raven': dict(variant, faction=1, type=7, passenger_seats=list(range(2, 10)),
                                           maximum_occupancy=4)}}
    provenance = {'map': MAP, 'game_archive_sha256': GAME, 'level_archive_sha256': '1' * 64,
                  'level_clv_sha256': '2' * 64, 'pool_census': {'layer_sha256': layer, 'engine_sha256': ENGINE},
                  'unsupported_spawn_links': unsupported, 'default_spawn_fallbacks': fallbacks}
    spawns = {'format': 'mag_spawn_catalog', 'schema_version': 1, 'source': json.dumps(provenance),
              'match_profile': {'game_type': 2, 'auto_assign_teams': True, 'attacking_faction': 0},
              'active': {'map_name': MAP, 'squad_index': 0, 'available': [40], 'default_spawn': 40},
              'maps': [{'name': MAP, 'owner_faction': 1, 'runtime_indices_verified': True,
                        'locations': locations, 'squads': squads}]}
    ground_raw = raw(source)
    exits_doc = {'format': 'mag_domination_ground_exits_v1', 'ground_source_sha256': GROUND['sha'](ground_raw),
                 'rows': exits}
    return raw(spawns), ground_raw, raw(exits_doc)


class DominationGroundVehicleIndexTest(unittest.TestCase):
    def project(self, *args, **kwargs):
        spawn, ground = GROUND['project'](*domination_profile(*args, **kwargs), source_set='retail-v2.12')
        return json.loads(spawn), json.loads(ground)

    def test_vehicle_indices_are_the_numbered_ones_and_counts_are_authored(self):
        spawn, ground = self.project()
        self.assertEqual([(v['index'], v['spawn_point_index']) for v in ground['vehicles']],
                         [(0, 3), (2, 1), (7, 4), (12, 0), (30, 2)])
        self.assertEqual([(p['vehicle_index'], p['spawn_point_index']) for p in ground['passenger_spawns']],
                         [(2, 1), (12, 0), (30, 2)])
        self.assertEqual(sorted(s['vehicle_index'] for s in ground['vehicle_sources']), [0, 2, 7, 12, 30])
        apc = next(v for v in ground['vehicles'] if v['index'] == 12)
        self.assertEqual((apc['passenger_seats'], apc['maximum_occupancy']), (list(range(5, 16)), 11))
        self.assertEqual(spawn['maps'][0]['squads'][0]['default_spawn'], 0)
        self.assertEqual((ground['source']['native_elf_sha256'], ground['source']['index_basis']),
                         (ENGINE, 'server_rule'))
        provenance = json.loads(spawn['source'])
        self.assertEqual(provenance['domination_ground_sources_sha256'], ground['source']['native_binding_sha256'])
        # The same indices under the v1.0 premise are refused (not sixteen in first-free order).
        with self.assertRaises(ValueError):
            GROUND['project'](*domination_profile(), source_set='retail-v1.0')

    def test_eight_apcs_and_eight_trucks_at_any_indices(self):
        # The 2.12 Domination maps author 8 APC + 8 Truck points; indices interleave the two kinds.
        _, ground = self.project(apc_slots=(15, 1, 9, 3, 13, 5, 11, 7), motor_slots=(14, 0, 8, 2, 6, 10, 4, 12))
        self.assertEqual([v['index'] for v in ground['vehicles']], list(range(16)))
        self.assertEqual(sorted(p['vehicle_index'] for p in ground['passenger_spawns']), list(range(1, 16, 2)))

    def test_inconsistent_rosters_are_refused(self):
        with self.assertRaisesRegex(ValueError, 'outside the client pool'):
            self.project(apc_slots=(12, 2, 32))
        with self.assertRaisesRegex(ValueError, 'Duplicate ground vehicle index'):
            self.project(apc_slots=(12, 2, 0))
        spawn, ground, exits = domination_profile()
        source = json.loads(ground)
        source['maps'][0]['rows'].pop()  # an authored motor-pool point without its vehicle
        ground = raw(source)
        exits = raw(dict(json.loads(exits), ground_source_sha256=GROUND['sha'](ground)))
        with self.assertRaisesRegex(ValueError, 'authored APC and motor-pool points'):
            GROUND['project'](spawn, ground, exits, source_set='retail-v2.12')
