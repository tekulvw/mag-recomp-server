"""SYNTHETIC 2.12 Helo paths, models, damage, aircraft links and fleet contracts.

Every level, archive, property file, census layer and document here is invented in the test;
real source-set identities are compared as strings only. No game files are needed.
"""
import hashlib
import json
from pathlib import Path
import runpy
import struct
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
TOOLS = ROOT / 'tools/extraction'
sys.path.insert(0, str(TOOLS))
import source_sets  # noqa: E402
from test_v212_vehicle_slots import numbering  # noqa: E402

V1, V212 = source_sets.V1, source_sets.V212
PATHS = runpy.run_path(str(TOOLS / 'project-retail-domination-helo-paths.py'))
MODELS = runpy.run_path(str(TOOLS / 'project-retail-domination-helo-models.py'))
DAMAGE = runpy.run_path(str(TOOLS / 'project-retail-domination-helo-damage.py'))
FLEET = runpy.run_path(str(TOOLS / 'project-retail-domination-helo.py'))
ENGINE = source_sets.identity(V212, 'engine')
CANAL = 'mag_canal_final'


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def text(value):
    raw = value.encode() + b'\0'
    return struct.pack('>I', len(raw)) + raw


def field(name, kind, raw):
    return b'\x01' + text(name) + text(kind) + struct.pack('>I', len(raw) + 4) + raw


def enum(value):
    return bytes.fromhex('deadbeef0000000100000000') + struct.pack('>b', value)


class Level:
    """An invented CLV: property records in the retail layout, then a path table."""

    def __init__(self):
        self.raw = bytearray(b'\0' * 16)
        self.tokens = {'SpawnPointProperties': 0x51000001, 'InstanceProperties': 0x51000002}

    def record(self, cls, name_token, preceding, fields):
        start = len(self.raw) + 8
        body = b''.join(fields) + b'\0'
        head = struct.pack('>II', preceding, 7)
        rest = struct.pack('>I', name_token) + bytes.fromhex('deadbeef00000003') + text(cls)
        end = start + 8 + len(rest) + len(body)
        self.raw += head + struct.pack('>II', self.tokens[cls], end) + rest + body + b'\0' * 7

    def helo(self, point, path, drop=1, team=0, kind=4, times=(15.0, 20.0)):
        definition = 0x52000000 | (point >> 12) & 0xff00 | point & 0xff
        self.record('SpawnPointProperties', definition, 0x5f000000, [
            field('SPType', 'enum', enum(kind)), field('Team', 'int32', struct.pack('>i', team)),
            field('VehicleType', 'util::Token', struct.pack('>I', 0x5e000001)),
            field('AircraftPath', 'util::Token', struct.pack('>I', path)),
            field('DropPointIndex', 'uint32', struct.pack('>I', drop)),
            field('InboundFlightTime', 'float', struct.pack('>f', times[0])),
            field('OutboundFlightTime', 'float', struct.pack('>f', times[1]))])
        self.record('InstanceProperties', 0x53000000 | definition & 0xffff, definition,
                    [field('Name', 'util::Token', struct.pack('>I', point))])

    def table(self, paths, skew=None):
        self.raw += struct.pack('>I', len(paths))
        for token, count in paths:
            parameters = [index / (count - 1) for index in range(count)]
            self.raw += struct.pack('>IIf', token, count, 1.0) + struct.pack(f'>{count}f', *parameters)
            for index, parameter in enumerate(parameters):
                if skew == token and index == 1:
                    parameter += 0.125
                self.raw += struct.pack('>8f', 10.0 * index, 50.0, float(token & 0xff), parameter,
                                        1.0, 0.0, 2.0, -9999.9)
            self.raw += struct.pack('>I', 0)
        self.raw += b'\0' * 8
        return bytes(self.raw)


def level(skew=None, extra_table=False, missing=False):
    clv = Level()
    for index in range(4):
        clv.helo(0x60000000 + index, 0x70000000 + index)
    clv.helo(0x61000000, 0x71000000, kind=0)  # a basic spawn point naming a path is no Helo point
    paths = [(0x70000000 + index, 4) for index in range(3 if missing else 4)] + [(0x71000000, 3)]
    raw = clv.table(paths, skew)
    if extra_table:
        clv.raw = bytearray(raw)
        raw = clv.table([(0x72000000, 3)])
    return raw


class HeloPathTests(unittest.TestCase):
    def test_projects_each_helo_point_to_its_authored_path(self):
        row = PATHS['project_level'](CANAL, level())
        self.assertEqual(row['path_table_records'], 5)
        self.assertEqual([path['point_token'] for path in row['paths']], [0x60000000 + i for i in range(4)])
        path = row['paths'][2]
        self.assertEqual((path['path_token'], path['authored_drop_point_index'], path['inbound_flight_seconds'],
                          path['outbound_flight_seconds'], path['vehicle_type_token']),
                         (0x70000002, 1, 15.0, 20.0, 0x5e000001))
        self.assertEqual([knot['normalized_parameter'] for knot in path['knots']],
                         [struct.unpack('>f', struct.pack('>f', i / 3))[0] for i in range(4)])
        self.assertEqual(path['knots'][2]['position_xyz'], [20.0, 50.0, 2.0])
        self.assertEqual(path['knots'][0]['tangent_xyz'], [1.0, 0.0, 2.0])
        self.assertEqual(path['source_record_bytes'], 12 + 4 * 4 + 32 * 4)

    def test_refuses_missing_paths_ambiguous_tables_and_skewed_knots(self):
        for kwargs, message in (({'missing': True}, 'missing path'), ({'extra_table': True}, 'one Helo path table'),
                                ({'skew': 0x70000001}, 'parameter list|one Helo path table')):
            with self.subTest(kwargs=kwargs), self.assertRaisesRegex(ValueError, message):
                PATHS['project_level'](CANAL, level(**kwargs))

    def test_requires_the_2_12_source_set_and_its_pinned_levels(self):
        with self.assertRaisesRegex(ValueError, 'no public producer'):
            PATHS['project'](V1, {})
        with self.assertRaisesRegex(ValueError, 'Baku, Canal and Unalaska'):
            PATHS['project'](V212, {CANAL: b''})
        with self.assertRaisesRegex(ValueError, 'level:mag_canal_final'):
            PATHS['level_clv'](V212, CANAL, b'invented level')


HELO_PROPERTIES = '''HeloVehicleProperties = {
  AccelerationSpeedUpPathTime = "1.5", DestinationSlowDownPathTime = "0.5",
  FlightStartDelayMax = "4.0", HoverPosDelayTime = "0.25", Placement_Y_Offset = "1.0",
  Seats = {
    MaxOccupancy = "16",
    SeatPropertiesList = {
      { SeatProperties = { Name = "gun", SeatType = "TurretOperatorSeat", TurretIndex = "0", } },
      { SeatProperties = { Name = "", SeatType = "PassengerSeat", occupantIsVisible = "false", SeatCount = "15", } },
    },
  },
  DamageProperties = { ArmorType = "2", MaxHitpoints = "250", DestroyedHulk = "", },
}
'''
REGISTRY = '''VehicleTable = {
  Vehicle_Types = {
    VehicleTypeData0 = { VehicleTypeData = { Type = "APC", Faction_Green = { Vehicle_Data = {} } } },
    VehicleTypeData1 = { VehicleTypeData = { Type = "Helo",
      Faction_Green = { Vehicle_Data = { VehicleData0 = { VehicleData = {
        ZRBFileName = "vehicle_green", PropertiesFileName = "green.zpr" } } } },
      Faction_Black = { Vehicle_Data = { VehicleData0 = { VehicleData = {
        ZRBFileName = "vehicle_black", PropertiesFileName = "black.zpr" } } } },
      Faction_Red = { Vehicle_Data = { VehicleData0 = { VehicleData = {
        ZRBFileName = "vehicle_red", PropertiesFileName = "red.zpr" } } } },
    } },
  },
}
'''


def facts(**changes):
    result = {'helo_body': {'collision_filter_layer': 21, 'motion_type': 5},
              'helo_flight': {'initial_delay_random_scale': 2.0 ** -24},
              'helo_properties': dict(MODELS['KEYS']),
              'helo_damage': {'inherited_max_health': 90.0, 'destruction_material_penetration': 1.25}}
    for section, values in changes.items():
        result[section] = dict(result[section], **values)
    return result


class HeloModelTests(unittest.TestCase):
    def test_reads_authored_strings_from_keyless_list_tables(self):
        props = MODELS['parse_zpr'](HELO_PROPERTIES.encode(), 'invented.zpr')['HeloVehicleProperties']
        self.assertEqual(props['Seats']['SeatPropertiesList'][1]['SeatProperties'],
                         {'Name': '', 'SeatType': 'PassengerSeat', 'occupantIsVisible': 'false', 'SeatCount': '15'})
        rows = MODELS['registry_rows'](MODELS['parse_zpr'](REGISTRY.encode(), 'vehicles.zpr'))
        self.assertEqual({name: row['ZRBFileName'] for name, row in rows.items()},
                         {'Valor': 'vehicle_green', 'Raven': 'vehicle_black', 'SVER': 'vehicle_red'})

    def test_a_mesh_loses_its_zero_area_triangles_and_nothing_else(self):
        """The worker refuses a triangle without a surface; the 2.12 SVER Helo stores four."""
        run, pack = MODELS['body'], b'invented pack'
        row = {'class_token': MODELS['PHYSICS_CLASS'], 'physics_resource_type': 0, 'name_token': '00000001',
               'packfiles': [{'offset': 0, 'bytes': len(pack), 'sha256': MODELS['sha'](pack), 'collision_tag': 9,
                              'material_indices': [8]}]}
        mesh = {'unsupported': [], 'primitives': [], 'meshes': [{
            'coordinate_space': 'collision_shape_local', 'shape_id': 's',
            'vertices_xyz': [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [2., 0., 0.]],
            'triangles': [[0, 1, 2], [0, 1, 3], [1, 1, 2]]}]}
        with patch.dict(run.__globals__, member=lambda main, path: pack, parse_zrb=lambda raw, **_: {'records': [row]},
                        parse_packfile=lambda raw: mesh):
            shape, = run(None, 'invented')['body_local']
            self.assertEqual((shape['triangles'], len(shape['vertices_xyz'])), ([[0, 1, 2]], 4))
            mesh['meshes'][0]['triangles'] = [[0, 1, 3]]
            with self.assertRaisesRegex(ValueError, 'without a surface'):
                run(None, 'invented')

    def test_variant_prefers_authored_hit_points_over_the_inherited_default(self):
        class Archive:
            names = ['/run/mag/ps3/scripts/vehicle/green.zpr']

            @staticmethod
            def extract(index):
                return HELO_PROPERTIES.encode()

        run = MODELS['variant']
        old = run.__globals__['body']
        run.__globals__['body'] = lambda main, name: {'physics_member': name}
        try:
            row = run(Archive(), None, {'PropertiesFileName': 'green.zpr', 'ZRBFileName': 'vehicle_green'}, 90.0)
            self.assertEqual((row['max_hitpoints'], row['max_hitpoints_source']), (250.0, 'authored_damage_properties'))
            self.assertEqual((row['acceleration_seconds'], row['braking_seconds'], row['hover_delay_seconds'],
                              row['flight_start_delay_max_seconds'], row['initial_placement_y_offset'],
                              row['max_occupancy']), (1.5, 0.5, 0.25, 4.0, 1.0, 16))
            Archive.extract = staticmethod(lambda index: HELO_PROPERTIES.replace('MaxHitpoints = "250",', '').encode())
            row = run(Archive(), None, {'PropertiesFileName': 'green.zpr', 'ZRBFileName': 'vehicle_green'}, 90.0)
            self.assertEqual((row['max_hitpoints'], row['max_hitpoints_source']), (90.0, 'inherited_engine_default'))
        finally:
            run.__globals__['body'] = old

    def test_engine_facts_derive_random_bits_and_refuse_other_keys(self):
        self.assertEqual(MODELS['derive'](facts()), 24)
        for changed, message in (({'helo_properties': {'max_hitpoints_key': 'Other'}}, 'other property keys'),
                                 ({'helo_flight': {'initial_delay_random_scale': 0.3}}, 'power of two'),
                                 ({'helo_body': {'collision_filter_layer': 40}}, 'collision layer')):
            with self.subTest(changed=changed), self.assertRaisesRegex(ValueError, message):
                MODELS['derive'](facts(**changed))

    def test_requires_the_2_12_source_set(self):
        with self.assertRaisesRegex(ValueError, 'no public producer'):
            MODELS['project'](V1, b'', b'', b'', b'')


def damage_resources(**damage):
    base = {'ArmorType': '3', 'DamageCriticalHealthLossRate': '3', 'DestroyedHulk': '', 'DestroyDamageValue': '300',
            'DestroyDamageHalfRadius': '7', 'DestroyDamageFullRadius': '8', 'DestroyFXTime': '1'}
    return {name: {'HeloVehicleProperties': {'DamageProperties': dict(base, **damage),
                                             'InBoundMinDamageFraction': '0.0', 'OutBoundMinDamageFraction': '0.0',
                                             'RetreatDamageFraction': '0.40'}} for name in ('Valor', 'Raven', 'SVER')}


class HeloDamageTests(unittest.TestCase):
    def test_authored_health_only_where_the_engine_reads_the_key(self):
        profiles = DAMAGE['project_profiles'](damage_resources(MaxHitpoints='275'), 90.0, 1.25, authored_health=True)
        self.assertEqual({row['max_health'] for row in profiles.values()}, {275.0})
        profiles = DAMAGE['project_profiles'](damage_resources(), 90.0, 1.25, authored_health=True)
        self.assertEqual({row['max_health'] for row in profiles.values()}, {90.0})
        with self.assertRaisesRegex(ValueError, 'Unqualified'):
            DAMAGE['project_profiles'](damage_resources(MaxHitpoints='275'), 90.0, 1.25)

    def test_grenade_penetration_skips_rows_without_damage_only_when_asked(self):
        def row(penetration, vehicle):
            return {'ProjectileAmmoData': {'MaterialPenetration': penetration,
                                           'damage': {'character': '0', 'vehicle': vehicle}}}
        resource = {'ProjectileAmmoDataTable': {'ProjectileAmmoDataList': {
            'ProjectileAmmoData0': row('1.5', '40'), 'ProjectileAmmoData1': row('0.0', '0'),
            'ProjectileAmmoData2': row('3.0', '0'), 'ProjectileAmmoData3': row('1.5', '12')}}}
        self.assertEqual(DAMAGE['project_grenade_penetration'](resource, damaging_only=True), 1.5)
        with self.assertRaisesRegex(ValueError, 'Nonuniform'):
            DAMAGE['project_grenade_penetration'](resource)

    def test_crossed_models_name_their_build(self):
        v1_models = json.dumps({'schema': DAMAGE['MODELS_SCHEMA'],
                                'retail_elf_sha256': source_sets.identity(V1, 'engine')}).encode()
        with self.assertRaisesRegex(ValueError, 'retail-v1.0 receipt'):
            DAMAGE['project_v212'](Path('/nonexistent'), Path('/nonexistent'), v1_models, b'{}')


def h(value):
    return f'0x{value:08x}'


def packed(family, slot):
    return h(family << 24 | 0x800000 | slot)


CENSUS = ['c' * 64]
SPAWN_LAYER = 'd' * 64
HELO_POINTS = {12: 0x60000000, 18: 0x60000001, 30: 0x60000002, 40: 0x60000003}


def census_catalog():
    locations = [{'index': index, 'token': HELO_POINTS.get(index, 0x50000000 + index), 'active': index not in HELO_POINTS,
                  'kind': 'unsupported' if index in HELO_POINTS else 'insertion'} for index in range(48)]
    provenance = {'game_archive_sha256': source_sets.identity(V212, 'game_archive'),
                  'level_clv_sha256': source_sets.level_clv(V212, CANAL), 'source_set': V212,
                  'unsupported_spawn_links': [
                      {'index': index, 'spawn_type': 4, 'category': 2, 'user_class': 0, 'active': False,
                       'squad_links': [[0, n, 0, 2], [0, n, 1, 2]]} for n, index in enumerate(sorted(HELO_POINTS))],
                  'pool_census': {'layer_sha256': SPAWN_LAYER, 'format': 'mag_v212_spawn_pool_bindings',
                                  'engine_sha256': ENGINE, 'census_sha256': CENSUS,
                                  'qualification': 'v212_pool_census',
                                  'joiner': 'tools/extraction/join-v212-pool-census.py'}}
    return {'format': 'mag_spawn_catalog', 'schema_version': 1,
            'match_profile': {'game_type': 2, 'auto_assign_teams': True, 'attacking_faction': 2},
            'active': {'map_name': CANAL},
            'maps': [{'name': CANAL, 'runtime_indices_verified': True, 'runtime_indices_basis': 'v212_pool_census_slots',
                      'locations': locations}],
            'source': json.dumps(provenance)}


def helo_slots(points=None, vehicle_type=0x5e000001, **first_index):
    """The map's server numbering of the Helo points, by family-39 slot (= catalog index)."""
    return numbering(CANAL, [(token, 4, index, vehicle_type) for index, token in (points or HELO_POINTS).items()],
                     **first_index)


def encode(value):
    return json.dumps(value, sort_keys=True).encode()


def v212_paths():
    return {'schema': 'mag_private_retail_domination_helo_paths_v1', 'source_set': V212, 'maps': [{
        'map': CANAL, 'level_clv_sha256': source_sets.level_clv(V212, CANAL),
        'paths': [{'point_token': token, 'vehicle_type_token': 0x5e000001, 'authored_drop_point_index': 1,
                   'inbound_flight_seconds': 15.0, 'outbound_flight_seconds': 15.0,
                   'knots': [{'position_xyz': [n, 100., k], 'normalized_parameter': k / 2, 'tangent_xyz': [0., 0., 1.],
                              'tangent_time_wire': -1.} for k in range(3)]}
                  for n, token in enumerate(HELO_POINTS.values())]}]}


def v212_models():
    variant = {'max_occupancy': 16, 'max_hitpoints': 250.0, 'acceleration_seconds': 1.5, 'braking_seconds': 0.5,
               'flight_start_delay_max_seconds': 4.0, 'hover_delay_seconds': 0.25,
               'seat_groups': [{'SeatType': 'TurretOperatorSeat'},
                               {'SeatType': 'PassengerSeat', 'Name': '', 'occupantIsVisible': 'false',
                                'SeatCount': '15'}]}
    return {'schema': 'mag_private_retail_domination_helo_models_v1', 'source_set': V212,
            'retail_elf_sha256': ENGINE, 'game_archive_sha256': source_sets.identity(V212, 'game_archive'),
            'variants': {name: variant for name in ('Valor', 'Raven', 'SVER')}}


class HeloCensusTests(unittest.TestCase):
    def test_aircraft_links_keep_2_12_families_and_server_numbers(self):
        slots = encode(helo_slots())
        links = json.loads(FLEET['aircraft_links_v212'](encode(census_catalog()), slots))
        self.assertEqual((links['spawn_client_entity_family'], links['helo']['client_entity_family']), (39, 2))
        self.assertEqual([(row['slot'], row['spawn_point_index'], row['object_id'], row['spawn_packed_id'])
                          for row in links['helo']['points']],
                         [(n, index, h(2 << 24 | n), packed(39, index)) for n, index in enumerate((12, 18, 30, 40))])
        self.assertEqual((links['index_basis'], links['vehicle_slots_sha256']), ('server_rule', sha(slots)))
        self.assertEqual(links['spawn_pool_bindings_sha256'], SPAWN_LAYER)
        self.assertNotIn('packed_family35_id', json.dumps(links))

    def test_aircraft_links_refuse_a_numbering_that_does_not_fit(self):
        partial = dict(list(HELO_POINTS.items())[1:])
        moved = {13: HELO_POINTS[12], **partial}
        v1 = helo_slots()
        v1['source']['engine_sha256'] = source_sets.identity(V1, 'engine')
        for value, message in ((helo_slots(partial), 'no helo number for spawn'), (helo_slots(moved), 'family-39 slot 13'),
                               (v1, 'v1.0 input')):
            with self.subTest(message=message), self.assertRaisesRegex(ValueError, message):
                FLEET['aircraft_links_v212'](encode(census_catalog()), encode(value))
        catalog = census_catalog()
        catalog['maps'][0]['runtime_indices_verified'] = False
        with self.assertRaisesRegex(ValueError, 'pool census'):
            FLEET['aircraft_links_v212'](encode(catalog), encode(helo_slots()))

    def test_fleet_orders_carriers_by_helo_index(self):
        spawns = encode(census_catalog())
        links = FLEET['aircraft_links_v212'](spawns, encode(helo_slots()))
        paths, models = encode(v212_paths()), encode(v212_models())
        fleet = json.loads(FLEET['project_v212'](spawns, links, paths, models))
        self.assertEqual(fleet['source_receipt_sha256'], [sha(links), sha(paths), sha(models)])
        self.assertEqual([(row['object_index'], row['spawn_index']) for row in fleet['carriers']],
                         [(0, 12), (1, 18), (2, 30), (3, 40)])
        carrier = fleet['carriers'][0]
        self.assertEqual((carrier['health_quarter_points'], carrier['passenger_start'], carrier['faction'],
                          carrier['squads'], carrier['braking_seconds']), (1000, 1, 2, [0, 1], 0.5))
        # The worker's fleet runs at 0..3: another numbering stops here, not at the client.
        shifted = FLEET['aircraft_links_v212'](spawns, encode(helo_slots(helo=4)))
        with self.assertRaisesRegex(ValueError, 'family-2 indices 0..3'):
            FLEET['project_v212'](spawns, shifted, paths, models)
        self.assertEqual(set(fleet), {'schema', 'map', 'spawn_catalog_sha256', 'source_receipt_sha256', 'carriers'})

    def test_crossed_receipts_name_their_build(self):
        spawns = encode(census_catalog())
        links = FLEET['aircraft_links_v212'](spawns, encode(helo_slots()))
        v1_links = encode({'schema': 'mag_private_retail_domination_aircraft_links_v1',
                           'retail_elf_sha256': source_sets.identity(V1, 'engine'), 'maps': []})
        with self.assertRaisesRegex(ValueError, 'retail-v1.0 receipt'):
            FLEET['project_v212'](spawns, v1_links, encode(v212_paths()), encode(v212_models()))
        with self.assertRaisesRegex(ValueError, 'retail-v2.12 input'):
            FLEET['project_v1'](spawns, links, encode(v212_paths()), encode(v212_models()))

    def test_fleet_cli_requires_a_source_set_and_mode_inputs(self):
        with tempfile.TemporaryDirectory() as directory:
            base = Path(directory)
            spawns, core = base / 'spawns.json', base / 'slots.json'
            spawns.write_bytes(encode(census_catalog()))
            core.write_bytes(encode(helo_slots()))
            def run(*args):
                return subprocess.run([sys.executable, str(TOOLS / 'project-retail-domination-helo.py'), *args],
                                      capture_output=True, text=True)
            self.assertIn('--source-set', run('--spawn-catalog', str(spawns)).stderr)
            self.assertIn('numbering step', run('--source-set', V1, '--mode', 'aircraft-links', '--spawn-catalog',
                                             str(spawns), '--vehicle-slots', str(core),
                                             '--output', str(base / 'x.json')).stderr)
            done = run('--source-set', V212, '--mode', 'aircraft-links', '--spawn-catalog', str(spawns),
                       '--vehicle-slots', str(core), '--output', str(base / 'links.json'))
            self.assertEqual(done.returncode, 0, done.stderr)
            again = run('--source-set', V212, '--mode', 'aircraft-links', '--spawn-catalog', str(spawns),
                        '--vehicle-slots', str(core), '--output', str(base / 'links.json'), '--check')
            self.assertEqual(again.returncode, 0, again.stderr)


if __name__ == '__main__':
    unittest.main()


TYPE_TOKEN = runpy.run_path(str(TOOLS / 'project-retail-ground-damage.py'))['type_token']
LALO_POINTS = {20: 0x70000000, 21: 0x70000001, 22: 0x70000002}


def lalo_catalog():
    catalog = census_catalog()
    provenance = json.loads(catalog['source'])
    for index, token in LALO_POINTS.items():
        catalog['maps'][0]['locations'][index].update(token=token, active=False, kind='unsupported')
        provenance['unsupported_spawn_links'].append(
            {'index': index, 'spawn_type': 5, 'category': 2, 'user_class': 0, 'active': False,
             'squad_links': [[0, 0, 0, 2]]})
    catalog['source'] = json.dumps(provenance)
    return catalog


def lalo_witnesses(**factory):
    values = {'class_gate': 4, 'class_field': 36, 'null_data_gate': 0, 'fixed_wing_class': 4, **factory}
    section = lambda values: {'status': 'complete', 'values': values, 'unmapped': [], 'places': {}}
    return encode({'format': 'mag_retail_native_witnesses', 'schema_version': 1, 'retail_elf_sha256': ENGINE,
                   'sections': {'w4wdom_lalo_factory': section(values),
                                'w4wdom_lalo_create_link': section({'token_offset': 100, 'lookup_null_gate': 0,
                                                                    'vehicle_slot': 84}),
                                'w4wdom_lalo_registry_lookup': section({'types_vector': 48, 'type_token_field': 4,
                                                                        'type_stride': 104})}})


def lalo_registry(classes=('VehicleClass_FixedWing',) * 3):
    groups = ', '.join(f'Faction_{name} = {{ Vehicle_Data = {{ VehicleData0 = {{ VehicleData = {{ '
                       f'Class = "{cls}", ModifierLevel = 0 }} }} }} }}'
                       for name, cls in zip(('Green', 'Black', 'Red'), classes))
    return ('VehicleTable = { Vehicle_Types = { VehicleTypeData0 = { VehicleTypeData = { Type = "Glider", '
            + groups + ' } }, VehicleTypeData1 = { VehicleTypeData = { Type = "Truck" } } } }').encode()


def lalo_authored(vehicle=None):
    points = [{'name_token': h(token), 'spawn_type': 5,
               'vehicle_type_token': h(vehicle or (TYPE_TOKEN('Glider') if index == 20 else 0x5b000000))}
              for index, token in LALO_POINTS.items()]
    return encode({'map': {'map': CANAL}, 'points': points + [{'name_token': h(0x60000000), 'spawn_type': 4}],
                   'source': {'clv_sha256': source_sets.level_clv(V212, CANAL),
                              'archive_sha256': source_sets.identity(V212, 'level:' + CANAL)}})


class LaloVerdictTests(unittest.TestCase):
    def links(self, witnesses=None, registry=None, authored=None):
        lalo = (witnesses or lalo_witnesses(), registry or lalo_registry(), authored or lalo_authored())
        return json.loads(FLEET['aircraft_links_v212'](encode(lalo_catalog()), encode(helo_slots()), lalo))['lalo']

    def test_each_lalo_drop_zone_gets_its_2_12_engine_verdict(self):
        lalo = self.links()
        self.assertEqual([(row['spawn_point_index'], row['server_link'], row['engine_verified'])
                          for row in lalo['points']],
                         [(20, 'v212_factory_class_returns_null', True),
                          (21, 'v212_absent_registry_returns_null', True),
                          (22, 'v212_absent_registry_returns_null', True)])
        self.assertEqual(lalo['points'][0]['registered_classes'], ['VehicleClass_FixedWing'])
        self.assertIsNone(lalo['points'][1]['registered_classes'])
        self.assertEqual(lalo['native_witnesses_sha256'], sha(lalo_witnesses()))
        self.assertNotIn('class3_factory_returns_null', json.dumps(lalo))

    def test_no_verdict_without_the_engine_facts_or_a_gated_class(self):
        # The gate no longer names the FixedWing value (v1.0 had the gate at 3).
        unproven = self.links(witnesses=lalo_witnesses(class_gate=3))['points'][0]
        self.assertEqual((unproven['server_link'], unproven['engine_verified']), (None, False))
        # A registered LALO type with a creatable class has no null verdict.
        mixed = self.links(registry=lalo_registry(('VehicleClass_FixedWing', 'VehicleClass_Wheeled',
                                                    'VehicleClass_FixedWing')))['points'][0]
        self.assertEqual(mixed['server_link'], None)
        incomplete = json.loads(lalo_witnesses())
        incomplete['sections']['w4wdom_lalo_create_link'].update(status='incomplete', unmapped=['lookup_null_gate'])
        with self.assertRaisesRegex(ValueError, 'No confident 2.12 counterpart'):
            self.links(witnesses=encode(incomplete))
        other = json.loads(lalo_witnesses())
        other['retail_elf_sha256'] = source_sets.identity(V1, 'engine')
        with self.assertRaisesRegex(ValueError, 'different engine'):
            self.links(witnesses=encode(other))

    def test_authored_spawns_must_be_the_2_12_level(self):
        wrong = json.loads(lalo_authored())
        wrong['source']['clv_sha256'] = 'f' * 64
        with self.assertRaisesRegex(ValueError, 'not the 2.12'):
            self.links(authored=encode(wrong))
        missing = json.loads(lalo_authored())
        missing['points'] = missing['points'][1:]
        with self.assertRaisesRegex(ValueError, 'not an authored 2.12 LALO'):
            self.links(authored=encode(missing))

