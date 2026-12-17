"""Synthetic checks of tools/extraction/project-retail-v212-ground-sources.py (no game files)."""
import json
import runpy
import unittest
from pathlib import Path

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


def core_layer(entries):
    aircraft = [{'point_token': token, 'spawn_point_index': spawn, 'spawn_packed_id': '0x27800000',
                 'family': 1, 'slot': slot, 'packed_id': f'0x{1 << 24 | 0x800000 | slot:08x}',
                 'vehicle_type_token': None} for token, spawn, slot in entries]
    aircraft.append({'point_token': '0x00009999', 'spawn_point_index': 0, 'spawn_packed_id': '0x27800000',
                     'family': 2, 'slot': 0, 'packed_id': '0x02800000', 'vehicle_type_token': None})
    return envelope('mag_v212_domination_core_bindings', aircraft=aircraft)


def raw(value):
    return json.dumps(value).encode()


class GroundSourcesTest(unittest.TestCase):
    def setUp(self):
        self.document = authored_document()
        self.tokens = [row['token'] for row in self.document['maps'][0]['points']]

    def bound(self, entries):
        spawns = spawn_layer(self.document, self.tokens)
        return TOOL['bind'](raw(self.document), {MAP: (raw(core_layer(entries)), raw(spawns))})

    def test_bind_takes_census_ground_slots_and_spawn_indices(self):
        entries = [(token, index, 3 - index) for index, token in enumerate(self.tokens)]
        result = self.bound(entries)
        rows = result['maps'][0]['rows']
        self.assertEqual([row['object_index'] for row in rows], [0, 1, 2, 3])
        self.assertEqual([row['spawn_point_token'] for row in rows], list(reversed(self.tokens)))
        self.assertEqual(rows[0]['spawn_point_index'], 3)
        self.assertTrue(all(row['source_family'] == 35 for row in rows))
        self.assertEqual(result['client_entity_families'], {'ground': 1, 'spawn': 39})
        self.assertEqual(result['maps'][0]['owner_faction'], 'Raven')
        self.assertEqual(result['allocation_scope'], TOOL['ALLOCATION_SCOPE'])
        self.assertEqual(set(result['variants']), {'3:Valor'})
        self.assertEqual(result['native_elf_sha256'], ENGINE)

    def test_bind_refuses_missing_or_disagreeing_census_entries(self):
        entries = [(token, index, index) for index, token in enumerate(self.tokens)]
        with self.assertRaisesRegex(ValueError, 'differ'):
            self.bound(entries[:-1])
        bad = list(entries)
        bad[0] = (bad[0][0], 2, 0)
        with self.assertRaisesRegex(ValueError, 'spawn index'):
            self.bound(bad)
        dup = list(entries)
        dup[1] = (dup[1][0], 1, 0)
        with self.assertRaises(ValueError):
            self.bound(dup)

    def test_bind_refuses_a_v1_engine_layer(self):
        core = core_layer([(token, index, index) for index, token in enumerate(self.tokens)])
        core['source']['engine_sha256'] = SETS['identity']('retail-v1.0', 'engine')
        with self.assertRaises(ValueError):
            TOOL['bind'](raw(self.document), {MAP: (raw(core), raw(spawn_layer(self.document, self.tokens)))})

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
            TOOL['authored'](b'v1 bytes', b'', [])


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
