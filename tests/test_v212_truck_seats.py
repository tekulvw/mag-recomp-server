"""SYNTHETIC checks of the 2.12 truck crew projector.

Every map, token, pose, seat list and instruction run is invented. Real identities appear only as the
pinned source-set strings the tool compares against.
"""
import copy
import json
from unittest import mock
import unittest

from test_ground_turrets_v212 import APC, FACTIONS, Sources, load, seat, sha, zpr

TOOL = load('project-retail-v212-truck-seats.py')
ENGINE = TOOL.source_sets.identity(TOOL.V212, 'engine')
GAME = TOOL.source_sets.identity(TOOL.V212, 'game_archive')
OWNER, ATTACKER = 2, 0
# index, spawn type, faction
VEHICLES = [(0, 3, ATTACKER), (4, 7, OWNER), (6, 7, OWNER)]


def raw(value):
    return json.dumps(value).encode()


def literal(value):
    """`zpr` with bare numbers."""
    if isinstance(value, list):
        return '{' + ','.join(map(literal, value)) + '}'
    if isinstance(value, dict):
        return '{' + ','.join(f'{key}={literal(child)}' for key, child in value.items()) + '}'
    return zpr(value) if isinstance(value, str) else repr(value)


def members(visible=True):
    """The registry and properties of an invented APC and Truck per faction."""
    names = {0: ('Valor', 'Green'), 1: ('Raven', 'Black'), 2: ('SVER', 'Red')}
    types, files = {}, {}
    for number, (kind, passengers, occupancy) in enumerate((('APC', 3, 3), ('Truck', 5, 4))):
        row = {'Type': kind}
        for faction, (_, group) in names.items():
            name = f'invented_{kind.lower()}_{faction}.zpr'
            row[f'Faction_{group}'] = {'Vehicle_Data': {'Vehicle_Data0': {'VehicleData': {
                'Class': 'VehicleClass_Wheeled', 'ModifierLevel': '0', 'PropertiesFileName': name}}}}
            driver = seat('VehicleOperatorSeat', 'driver_seat')
            if not visible and kind == 'Truck':
                del driver['SeatProperties']['occupantIsVisible']
            props = {'Seats': {'MaxOccupancy': str(occupancy), 'SeatPropertiesList': [
                driver, seat('TurretOperatorSeat', 'turret_01', turret=0), seat('PassengerSeat', count=passengers)]},
                'DamageProperties': {'MaxHitpoints': '200'}, 'Placement_Y_Offset': '1',
                'DynamicsProperties': {'Transmission_TopSpeed': 33. + faction},
                'WheelPhantomRadiusDimensions': [1., 1., 1.],
                'WheelPhantomOffset': [0., 0., 0.]}
            files['/run/mag/ps3/scripts/vehicle/' + name] = ('GroundVehicleProperties = ' + literal(props)).encode()
        types[f'Vehicle_Type{number}'] = {'VehicleTypeData': row}
    files[TOOL.VISIBILITY['REGISTRY']] = ('VehicleTable = ' + zpr({'Vehicle_Types': types})).encode()
    return files


def row(map_name='invented_map', game_type=2, seed=0):
    """One finished row: spawn catalog, ground catalog with an APC crew, exits."""
    spawns = {'format': 'mag_spawn_catalog', 'source': json.dumps({'seed': seed}),
              'match_profile': {'game_type': game_type, 'attacking_faction': ATTACKER},
              'maps': [{'name': map_name, 'owner_faction': OWNER}]}
    _, scope, schema = TOOL.MODES[game_type]
    half = 0.5 ** 0.5
    vehicles, bindings, rows = [], [], []
    for index, kind, faction in VEHICLES:
        point = 0x100 + index
        vehicle = {'index': index, 'spawn_point_index': index, 'spawn_point_token': point,
                   'vehicle_type_token': TOOL.TRUCK_TYPE if kind == 7 else APC.APC_TYPE, 'faction': faction,
                   'team': int(kind == 7), 'modifier': 0, 'position': {'x': 10. * index, 'y': 5., 'z': 7.},
                   'rotation': [0., APC.f32(half), 0., APC.f32(half)], 'health_quarter_points': 800, 'initial_state': 2}
        if kind == 3:
            vehicle.update(passenger_seats=[2, 3, 4], maximum_occupancy=3, passenger_exit_candidates=[{}], **TOOL.MOUNT)
        vehicles.append(vehicle)
        bindings.append({'vehicle_index': index, 'spawn_type': kind, 'spawn_point_token': point})
        rows.append({'map': map_name, 'spawn_token': f'0x{point:08x}', 'faction': faction,
                     'qualification': 'neutral_static_ground_and_clearance', 'provenance': {'rule': 'invented'},
                     'vehicle_world_position': [10. * index, 5., 7.], 'rotation_xyzw': [0., half, 0., half],
                     'candidates': [{'position_world': [10. * index + 2., 5., 7.], 'ranking_offset_model': [2., 0., 0.]}]})
    files = members()
    ground = {'format': 'mag_ground_vehicles', 'schema_version': schema,
              'source': {'native_elf_sha256': ENGINE, 'creation_scope': scope, 'spawn_catalog_sha256': sha(raw(spawns))},
              'vehicles': vehicles, 'vehicle_sources': bindings, 'passenger_spawns': [],
              'driver_seats': [{'vehicle_index': 0, 'seat': 0, 'maximum_speed_mps': 25.}],
              'seat_visibility': {
                  'archive_sha256': GAME, 'registry_member_sha256': sha(files[TOOL.VISIBILITY['REGISTRY']]),
                  'vehicles': [{'vehicle_index': 0, 'properties_member_sha256': sha(
                      files[f'/run/mag/ps3/scripts/vehicle/invented_apc_{ATTACKER}.zpr']),
                      'seats': [{'seat': s, 'occupant_visible': False} for s in (0, 2, 3, 4)]}]}}
    exits = {'format': 'mag_v212_ground_exits', 'source_set': TOOL.V212, 'retail_elf_sha256': ENGINE, 'rows': rows}
    return spawns, ground, exits


def crew(spawns, ground, exits, files=None, default=False):
    files = files or members()
    return TOOL.add_trucks(raw(spawns), raw(ground), raw(exits), TOOL.truck_facts(files.__getitem__), default, GAME,
                           files.__getitem__)


class TruckCrewTests(unittest.TestCase):
    def test_every_truck_gets_the_authored_crew_and_nothing_else_changes(self):
        for game_type in (1, 2):
            spawns, ground, exits = row(game_type=game_type)
            result = crew(spawns, ground, exits)
            # The number authored as the truck's top speed is the server's limit on a driver's movement.
            self.assertEqual([(d['vehicle_index'], d['maximum_speed_mps']) for d in result['driver_seats']],
                             [(0, 25.), (4, 35.), (6, 35.)])
            for vehicle in result['vehicles'][1:]:
                self.assertEqual((vehicle['passenger_seats'], vehicle['maximum_occupancy']), ([2, 3, 4, 5, 6], 4))
                offset = vehicle['passenger_exit_candidates'][0]['position_offset']
                self.assertAlmostEqual(abs(offset[2]), 2., places=5)  # turned a quarter with the truck
            seen = {r['vehicle_index']: [s['seat'] for s in r['seats']] for r in result['seat_visibility']['vehicles']}
            self.assertEqual(seen, {0: [0, 2, 3, 4], 4: [0, 2, 3, 4, 5, 6], 6: [0, 2, 3, 4, 5, 6]})
            self.assertEqual(TOOL.without_trucks(result), ground)

    def test_a_seat_without_authored_visibility_takes_the_engine_default(self):
        files = members(visible=False)
        for default in (False, True):
            result = crew(*row_with(files), files=files, default=default)
            seats = result['seat_visibility']['vehicles'][1]['seats']
            self.assertEqual([s['occupant_visible'] for s in seats], [default] + [False] * 5)
        with self.assertRaisesRegex(ValueError, 'Missing or invalid authored occupant visibility'):
            crew(*row_with(files), files=files, default=None)

    def test_refusals(self):
        spawns, ground, exits = row()

        def refused(message, change):
            parts = copy.deepcopy([spawns, ground, exits])
            change(*parts)
            with self.assertRaisesRegex(ValueError, message):
                crew(*parts)

        unfinished = 'Require the finished 2.12 domination ground catalog of this spawn catalog, with its crews'
        other_truck = "Vehicle 4 is not the defenders' uncrewed 2.12 truck"
        refused(unfinished, lambda s, g, e: s.update(source='another'))  # names another spawn catalog
        refused(unfinished, lambda s, g, e: g['driver_seats'].clear())
        refused(other_truck, lambda s, g, e: g['vehicles'][1].update(health_quarter_points=4))
        refused(other_truck, lambda s, g, e: g['vehicles'][1].update(team=0))
        refused('Truck 0x00000106 has no qualified exits', lambda s, g, e: e['rows'].pop())
        refused('The exits of truck 0x00000104 were qualified at another rotation',
                lambda s, g, e: e['rows'][1].update(rotation_xyzw=[0., 0., 0., 1.]))
        refused('2.12 ground catalog names v1.0 evidence',
                lambda s, g, e: g['source'].update(native_elf_sha256=APC.RETAIL_ELF_SHA256))
        with self.assertRaisesRegex(ValueError, 'or they already have crews'):
            crew(spawns, crew(spawns, ground, exits), exits)


def row_with(files):
    spawns, ground, exits = row()
    ground['seat_visibility']['registry_member_sha256'] = sha(files[TOOL.VISIBILITY['REGISTRY']])
    return spawns, ground, exits


class RuleTests(unittest.TestCase):
    def rows(self, game_type=2):
        rows = []
        for n in range(6):
            spawns, ground, exits = row(f'invented_{n // 2}', game_type, seed=n)
            rows.append((raw(spawns), raw(ground), raw(crew(spawns, ground, exits))))
        return rows

    def test_the_rules_name_every_truck_of_six_rows_of_one_mode(self):
        for game_type, name in ((1, 'acquisition'), (2, 'domination')):
            rows = self.rows(game_type)
            mode, profiles = TOOL.placements([(spawn, crewed) for spawn, _, crewed in rows])
            self.assertEqual((mode, len(profiles)), (name, 6))
            self.assertEqual([v['vehicle_index'] for v in profiles[0]['vehicles']], [4, 6])
            self.assertEqual({v['faction'] for p in profiles for v in p['vehicles']}, {OWNER})
        with self.assertRaisesRegex(ValueError, 'Require a row with crewed trucks'):
            TOOL.placements([(spawn, bare) for spawn, bare, _ in rows])
        with self.assertRaisesRegex(ValueError, 'Require six distinct rows of one mode'):
            TOOL.placements([(spawn, crewed) for spawn, _, crewed in rows[:5]])
        with self.assertRaisesRegex(ValueError, 'Require six rows of one mode'):
            TOOL.placements([(s, c) for s, _, c in self.rows(1)[:3] + self.rows(2)[3:]])

    def test_rebind_renews_the_digests_of_the_same_rows_only(self):
        rows = self.rows()
        for key in ('ground_catalog_sha256', 'ground_sha256'):
            rules = {'schema': 'invented', 'kept': [1.5], 'profiles': [{key: sha(old), 'n': n}
                                                                       for n, (_, old, _) in enumerate(rows)]}
            renewed = TOOL.rebind(raw(rules), [(old, new) for _, old, new in rows])
            self.assertEqual([p[key] for p in renewed['profiles']], [sha(new) for _, _, new in rows])
            self.assertEqual(renewed['kept'], [1.5])
            with self.assertRaisesRegex(ValueError, 'The rules name other ground catalogs'):
                TOOL.rebind(raw(rules), [(old, new) for _, old, new in rows[:5]])
            changed = json.loads(rows[0][2])
            changed['vehicles'][0]['health_quarter_points'] = 1
            with self.assertRaisesRegex(ValueError, 'The new catalog differs in more than its trucks'):
                TOOL.rebind(raw(rules), [(rows[0][1], raw(changed))] + [(old, new) for _, old, new in rows[1:]])

    def test_the_gunner_seat_accepts_a_defaulted_driver_visibility(self):
        sources = Sources('Truck', 0)
        for name in [n for n in sources.game if n.endswith('_1.zpr')]:
            sources.game[name] = sources.game[name].replace(b'Name="driver_seat",occupantIsVisible="false"',
                                                            b'Name="driver_seat"')

        def bind(_catalog, _ids, faction, weapon, vehicle):
            return {'faction': faction, 'name': weapon, 'wire_id': 1000 + faction, 'vehicle': vehicle}

        def variants(**default):
            return APC.v212_variants('Truck', sources.game.__getitem__, lambda tokens: {
                t: sources.models[t] for t in tokens}, {}, {}, TOOL.ESCORT['named_pose'], bind, **default)

        self.assertEqual(len(variants(default_visible=False)[0]), len(FACTIONS))
        with self.assertRaisesRegex(ValueError, 'invalid authored seat'):
            variants()


class Image:
    """Invented instruction words at the places the tool reads."""

    def __init__(self, start, words):
        self.words = {start + 4 * i: word for i, word in enumerate(words)}

    def word(self, address):
        return self.words.get(address, 0x60000000)


def d_form(operation, target, base, value):
    return operation << 26 | target << 21 | base << 16 | value & 0xffff


def li(register, value):
    return d_form(14, register, 0, value)


CALL = 18 << 26 | 0x100 | 1


class SeatDefaultTests(unittest.TestCase):
    def record(self, *words):
        return TOOL.record_byte(Image(TOOL.DEFAULTS[0], words), 0x44)

    def test_the_default_record_is_followed_to_the_call(self):
        base = d_form(14, 29, 1, 0x80)          # r29 = the record on the stack
        move = 31 << 26 | 29 << 21 | 5 << 16 | 29 << 11 | 444 << 1  # r5 = r29
        store = d_form(38, 0, 1, 0xc4)          # byte 0x44 of the record = r0
        self.assertEqual(self.record(li(0, 1), base, li(0, 0), store, li(0, 1), move, CALL)[0], False)
        self.assertEqual(self.record(base, li(0, 1), store, li(0, 0), move, CALL)[0], True)
        self.assertEqual(self.record(base, move, li(9, 1), d_form(38, 9, 29, 0x44), CALL)[0], True)

    def test_an_unknown_or_missing_default_is_refused(self):
        base, store = d_form(14, 5, 1, 0x80), d_form(38, 0, 1, 0xc4)
        load_word = d_form(32, 0, 3, 0)
        for words in ((base, li(0, 7), store, CALL), (base, li(0, 1), load_word, store, CALL), (base, CALL),
                      (li(0, 0), store, CALL), (base, li(0, 0), store)):
            with self.assertRaisesRegex(ValueError, 'passes no stack record|sets no constant default'):
                self.record(*words)

    def test_the_offset_is_the_one_registered_for_the_name(self):
        start = TOOL.REGISTRATION[0]
        image = Image(start, [0, 0, li(6, 0x45), CALL, 0, li(6, 0x44), CALL])
        names = {start: 'mountableIsVisible', start + 16: 'occupantIsVisible'}
        with mock.patch.object(TOOL.native_matcher, 'string_at', lambda _image, site, _depth: names.get(site)):
            self.assertEqual(TOOL.property_offset(image, 'occupantIsVisible'), 0x44)
            with self.assertRaisesRegex(ValueError, 'registers no single seat property anotherProperty'):
                TOOL.property_offset(image, 'anotherProperty')


if __name__ == '__main__':
    unittest.main()
