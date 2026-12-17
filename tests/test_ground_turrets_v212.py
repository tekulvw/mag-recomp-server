"""Synthetic checks of the 2.12 paths of the APC and Escort turret projectors (no game files)."""
import importlib.util
import json
from pathlib import Path
import unittest

from test_apc_turret_projector import Fixture as V1Fixture
from test_hospital_turret_projector import FACTIONS, encode, identity, node, sha, token

TOOLS = Path(__file__).resolve().parents[1] / 'tools/extraction'


def load(name):
    spec = importlib.util.spec_from_file_location('synthetic_' + name.replace('-', '_'), TOOLS / name)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


APC = load('project-retail-apc-turrets.py')
ESCORT = load('project-retail-escort-turrets.py')


def zpr(value):
    """Literal ZPR text; lists become keyless tables as 2.12 authors them."""
    if isinstance(value, str):
        return json.dumps(value)
    if isinstance(value, list):
        return '{' + ','.join(zpr(child) for child in value) + '}'
    return '{' + ','.join(f'{key}={zpr(child)}' for key, child in value.items()) + '}'


def seat(kind, name='', visible='false', turret=None, count=None):
    row = {'SeatType': kind, 'Name': name, 'occupantIsVisible': visible}
    if turret is not None:
        row['TurretIndex'] = str(turret)
    if count is not None:
        row['SeatCount'] = str(count)
    return {'SeatProperties': row}


class Sources:
    """A synthetic 2.12 registry, property members and render models for one vehicle type."""

    def __init__(self, type_name, gunports, list_seats=True):
        self.game, self.models = {}, {}
        registry = {'Type': type_name}
        for faction, (name, group) in enumerate(zip(FACTIONS, ('Green', 'Black', 'Red'), strict=True)):
            filename = f'invented_{type_name.lower()}_{faction}.zpr'
            model_path = f'ART/Invented{type_name}{faction}.dae'
            registry[f'Faction_{group}'] = {'Vehicle_Data': {'Vehicle_Data0': {'VehicleData': {
                'Class': 'VehicleClass_Wheeled', 'ModifierLevel': '0', 'PropertiesFileName': filename,
                'ModelFileName': model_path}}}}
            seats = [seat('VehicleOperatorSeat', 'driver_seat'), seat('TurretOperatorSeat', 'turret_01', turret=0)]
            seats += [seat('TurretOperatorSeat', f'gunport_0{i + 1}', turret=1) for i in range(gunports)]
            passengers = 16 - len(seats) if gunports else 8
            seats.append(seat('PassengerSeat', count=passengers))
            listed = seats if list_seats else {f'SeatProperties{i}': row for i, row in enumerate(seats)}
            turrets = [{'TurretProperties': {'Weapon1': f'invented_primary_{faction}', 'Weapon2': ''}}]
            if gunports:
                turrets.append({'TurretProperties': {'Weapon1': f'invented_gunport_{faction}', 'Weapon2': ''}})
            props = {'Seats': {'MaxOccupancy': '16' if gunports else '8', 'SeatPropertiesList': listed},
                     'Turrets': {'TurretProps': turrets}}
            self.game[f'/run/mag/ps3/scripts/vehicle/{filename}'] = ('GroundVehicleProperties = ' + zpr(props)).encode()
            transform = identity()
            transform.translation_xyz = (0.25 * faction, 1.5, -0.5)
            self.models[token(model_path)] = (f'/invented_{faction}.zrb', sha(model_path.encode()), {
                'name_token': token(model_path), 'source_sha256': sha(filename.encode()),
                'nodes': [node(0, 65535, 'root'), node(1, 0, 'chassis'), node(2, 1, 'turret_01'),
                          node(3, 2, 'turret_yaw'), node(4, 3, 'turret_pitch')],
                'reference_transforms': [identity(), identity(), transform, identity(), identity()]})
        self.game['/run/mag/ps3/scripts/vehicles.zpr'] = ('VehicleTable = ' + zpr(
            {'Vehicle_Types': {'Vehicle_Type0': {'VehicleTypeData': registry}}})).encode()

    def variants(self, tool, type_name, pose):
        def bind(_catalog, _ids, faction, weapon, vehicle):
            return {'faction': faction, 'name': weapon, 'wire_id': 1000 + faction, 'vehicle': vehicle}

        return tool.v212_variants(type_name, self.game.__getitem__,
                                  lambda tokens: {t: self.models[t] for t in tokens}, {}, {}, pose, bind)


def apc_pose(model, model_token):
    return APC.named_pose(None, model_token, lambda _raw, _token: model)


class V212TurretVariantTests(unittest.TestCase):
    def test_apc_gunner_with_gunports_and_eleven_passengers(self):
        variants, poses, equipment, facts, _ = Sources('APC', 3).variants(APC, 'APC', apc_pose)
        self.assertEqual([v['primary_item_id'] for v in variants], [1000, 1001, 1002])
        self.assertEqual(variants[1]['local_position_xyz'], [0.25, 1.5, -0.5])
        self.assertEqual(facts[0]['passenger_seats'], list(range(5, 16)))
        self.assertEqual((facts[0]['authored_max_occupancy'], facts[0]['maximum_occupancy']), (16, 11))
        self.assertEqual([(g['seat'], g['weapon']) for g in facts[2]['unsupported_gunports']],
                         [(2, 'invented_gunport_2'), (3, 'invented_gunport_2'), (4, 'invented_gunport_2')])
        self.assertEqual(len(poses), 3)

    def test_escort_keyed_seat_rows_keep_eight_passengers(self):
        variants, _, _, facts, _ = Sources('Escort', 0, list_seats=False).variants(APC, 'Escort', ESCORT.named_pose)
        self.assertEqual(facts[1]['passenger_seats'], list(range(2, 10)))
        self.assertEqual(facts[1]['maximum_occupancy'], 8)
        self.assertEqual(facts[1]['unsupported_gunports'], [])
        self.assertEqual(len(variants), 3)

    def test_refuses_a_visible_gunner_or_a_secondary(self):
        sources = Sources('APC', 3)
        member = next(name for name in sources.game if name.endswith('_0.zpr'))
        sources.game[member] = sources.game[member].replace(
            b'Name="turret_01",occupantIsVisible="false"', b'Name="turret_01",occupantIsVisible="true"')
        with self.assertRaises(ValueError):
            sources.variants(APC, 'APC', apc_pose)
        sources = Sources('APC', 3)
        member = next(name for name in sources.game if name.endswith('_1.zpr'))
        sources.game[member] = sources.game[member].replace(b'Weapon2=""', b'Weapon2="extra"', 1)
        with self.assertRaises(ValueError):
            sources.variants(APC, 'APC', apc_pose)

    def test_ground_source_must_be_a_census_bound_2_12_document(self):
        good = {'format': 'mag_domination_ground_sources_v1', 'source_set': 'retail-v2.12',
                'allocation_scope': APC.V212_ALLOCATION_SCOPE, 'native_elf_sha256': APC.V212_ENGINE,
                'original_game_sha256': APC.V212_GAME, 'original_main_sha256': APC.V212_MAIN,
                'spawn_bindings_sha256': '7' * 64}
        self.assertEqual(APC.check_v212_ground_source(encode(good))['source_set'], 'retail-v2.12')
        for change in ({'allocation_scope': 'successful_production_fresh_level_load_type1'},
                       {'native_elf_sha256': APC.RETAIL_ELF_SHA256}, {'source_set': 'retail-v1.0'},
                       {'spawn_bindings_sha256': '7ef4dd3e' + '0' * 56}):
            with self.assertRaises(ValueError):
                APC.check_v212_ground_source(encode(dict(good, **change)))

    def test_profiles_take_2_12_identities_and_authored_passenger_seats(self):
        fixture = V1Fixture()
        seats = list(range(5, 16))
        for spawns, ground, _ in fixture.profile_pairs:
            ground['seat_visibility']['archive_sha256'] = APC.V212_GAME
            for vehicle in ground['vehicles']:
                if vehicle.get('passenger_seats'):
                    vehicle.update(passenger_seats=seats, maximum_occupancy=11)
            for row in ground['seat_visibility']['vehicles']:
                row['seats'] = [{'seat': s, 'occupant_visible': False} for s in [0, *seats]]
        fixture.sources['spawn_layer_sha256'] = ['8' * 64]
        source_hash = sha(encode(fixture.sources))
        pairs = []
        for spawns, ground, level in fixture.profile_pairs:
            spawns['source'] = encode({
                'map': spawns['active']['map_name'], 'game_archive_sha256': APC.V212_GAME,
                'pool_census': {'layer_sha256': '8' * 64},
                'domination_ground_sources_sha256': source_hash,
                'level_archive_sha256': level['archive_sha256'], 'level_clv_sha256': level['clv_sha256']}).decode()
            spawn_raw = encode(spawns)
            ground['source'] = {'creation_scope': APC.GROUND['SCHEMA'], 'spawn_catalog_sha256': sha(spawn_raw),
                                'native_elf_sha256': APC.V212_ENGINE, 'native_binding_sha256': source_hash}
            pairs.append((spawn_raw, encode(ground)))
        facts = {f: {'passenger_seats': seats, 'maximum_occupancy': 11} for f in range(3)}
        profiles = fixture.tool.project_profiles(fixture.sources, source_hash, pairs, token('APC'),
                                                 APC.v212_context(facts))
        self.assertEqual(sum(len(p['vehicles']) for p in profiles), 48)
        with self.assertRaises(ValueError):  # a v1.0 context refuses the same 2.12 pairs
            fixture.tool.project_profiles(fixture.sources, source_hash, pairs, token('APC'))

    def v212_profiles(self, slot, drop=()):
        """The v1.0 fixture moved to 2.12: census slot `slot(old)`, rows whose old index is in `drop` removed."""
        fixture = V1Fixture()
        seats = list(range(5, 16))
        for level in fixture.sources['maps']:
            level['rows'] = sorted(({**row, 'object_index': slot(row['object_index'])}
                                    for row in level['rows'] if row['object_index'] not in drop),
                                   key=lambda row: row['object_index'])
        for spawns, ground, _ in fixture.profile_pairs:
            ground['seat_visibility']['archive_sha256'] = APC.V212_GAME
            for key, field in (('vehicles', 'index'), ('vehicle_sources', 'vehicle_index'),
                               ('passenger_spawns', 'vehicle_index'), ('driver_seats', 'vehicle_index')):
                ground[key] = [{**row, field: slot(row[field])} for row in ground[key] if row[field] not in drop]
            visibility = ground['seat_visibility']
            visibility['vehicles'] = [{**row, 'vehicle_index': slot(row['vehicle_index']),
                                       'seats': [{'seat': s, 'occupant_visible': False} for s in [0, *seats]]}
                                      for row in visibility['vehicles'] if row['vehicle_index'] not in drop]
            for vehicle in ground['vehicles']:
                if vehicle.get('passenger_seats'):
                    vehicle.update(passenger_seats=seats, maximum_occupancy=11)
        fixture.sources['spawn_layer_sha256'] = ['8' * 64]
        source_hash = sha(encode(fixture.sources))
        pairs = []
        for spawns, ground, level in fixture.profile_pairs:
            spawns['source'] = encode({
                'map': spawns['active']['map_name'], 'game_archive_sha256': APC.V212_GAME,
                'pool_census': {'layer_sha256': '8' * 64}, 'domination_ground_sources_sha256': source_hash,
                'level_archive_sha256': level['archive_sha256'], 'level_clv_sha256': level['clv_sha256']}).decode()
            spawn_raw = encode(spawns)
            ground['source'] = {'creation_scope': APC.GROUND['SCHEMA'], 'spawn_catalog_sha256': sha(spawn_raw),
                                'native_elf_sha256': APC.V212_ENGINE, 'native_binding_sha256': source_hash}
            pairs.append((spawn_raw, encode(ground)))
        facts = {f: {'passenger_seats': seats, 'maximum_occupancy': 11} for f in range(3)}
        return fixture, source_hash, pairs, APC.v212_context(facts)

    def test_profiles_take_census_slots_and_the_source_counts(self):
        # Census slots in another allocation order than spawn order, spread over the 32 ground indices.
        slot = lambda old: 31 - 2 * old if old < 8 else 2 * (old - 8)  # noqa: E731
        fixture, source_hash, pairs, context = self.v212_profiles(slot)
        profiles = fixture.tool.project_profiles(fixture.sources, source_hash, pairs, token('APC'), context)
        self.assertEqual(sum(len(p['vehicles']) for p in profiles), 48)
        owner_valor = [p for p in profiles if p['map_name'] == 'invented_apc_map_0']
        self.assertEqual(sorted(row['vehicle_index'] for row in owner_valor[0]['vehicles']), list(range(17, 32, 2)))
        with self.assertRaises(ValueError):  # the v1.0 roster (sixteen at 0..16) refuses census slots
            fixture.tool.project_profiles(fixture.sources, source_hash, pairs, token('APC'))
        # Fewer APCs in the source: the profile covers the source's own count.
        fixture, source_hash, pairs, context = self.v212_profiles(slot, drop={1, 9})
        profiles = fixture.tool.project_profiles(fixture.sources, source_hash, pairs, token('APC'), context)
        self.assertEqual(sum(len(p['vehicles']) for p in profiles), 42)

    def test_profiles_refuse_a_slot_past_the_worker_ground_range(self):
        fixture, source_hash, pairs, context = self.v212_profiles(lambda old: old + 17)  # old 15 -> slot 32
        with self.assertRaisesRegex(ValueError, 'ground roster'):
            fixture.tool.project_profiles(fixture.sources, source_hash, pairs, token('APC'), context)


if __name__ == '__main__':
    unittest.main()
