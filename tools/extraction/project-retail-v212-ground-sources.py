#!/usr/bin/env python3
"""Project 2.12 ground vehicle sources: authored source points, variant facts, index binding.

Two steps, 2.12 only (`--source-set retail-v2.12`; a v1.0 input fails and names its build).

`authored` (no census needed). Behaviour, in our own words:
- For each map, every authored spawn point whose spawn type creates a ground vehicle (3 APC
  insertion, 7 motor pool, 9 Escort) is listed from the 2.12 authored spawn extraction
  (`extract-retail-spawns.py --source-set retail-v2.12`, whose CLV must be the set's pinned CLV):
  token, spawn type, user class, category, team, authored active flag, vehicle type token, squad
  links, position and the rotation quaternion of the authored Euler angles (canonical sign, w >= 0).
- For each wheeled registry type those points name and each faction, the modifier-0 variant's facts
  are read from the 2.12 game archive overlay: properties member and hash, placement offset, health
  (quarter points), physical seats, passenger seats, authored and worker maximum occupancy, wheel
  phantom box, dismount offsets, destruction blast and hulk names, and the 2.12 render model member
  (main archive overlay) that holds the variant's model.
- The 2.12 engine replaces one old vehicle type token by the Truck's before it looks the type up. Both
  tokens are read from the engine (`bodies_vehicle_alias` witnesses, `native-targets/
  v212-wave3-ground-bodies.json`). A point that names the old one is a Truck point: it keeps its authored
  `vehicle_type_token` and gets `resolved_vehicle_type_token`, the type its vehicle is created with.
- A point naming any other type the registry does not define is listed with `registered_type: null` and
  reported.

`bind` (after the census). For each Domination map, joins the authored points to the map's server
numbering (`mag_v212_server_vehicle_slots`, `v212_vehicle_slots.py`: the vehicle index) and to the
`mag_v212_spawn_pool_bindings` layer of each captured row (the spawn index, the client's family-39
slot, which the vehicle sends as its `spawnpoint`) into a `mag_domination_ground_sources_v1` document
with 2.12 identities. The vehicle count is the authored count: every authored APC and motor-pool point
has one number. A point without a number, a row whose spawn slots are not the ones the numbering
used, or two rows with different defenders are refused. Rows keep the worker's internal spawn source
family (35, renumbered at the 2.12 boundary); the document names the 2.12 client families.
"""
import argparse
import hashlib
import json
import math
from pathlib import Path
import re
import runpy
import struct
import sys

TOOLS = Path(__file__).resolve().parent
sys.path.insert(0, str(TOOLS))
import source_sets  # noqa: E402
import v212_census  # noqa: E402
import v212_vehicle_slots  # noqa: E402

V212 = source_sets.V212
GROUND_TYPES = (3, 7, 9)
FACTIONS = ('Valor', 'Raven', 'SVER')
GROUPS = {'Valor': 'Faction_Green', 'Raven': 'Faction_Black', 'SVER': 'Faction_Red'}
AUTHORED_FORMAT = 'mag_v212_ground_vehicle_sources'
BOUND_FORMAT = 'mag_domination_ground_sources_v1'
ALLOCATION_SCOPE = 'v212_server_rule_ground_family'
ALIAS_SECTION = 'bodies_vehicle_alias'
ALIAS_KINDS = {'truck_token_high': 'uimm', 'truck_token_low': 'uimm', 'alias_token_high': 'uimm',
               'alias_token_low': 'uimm', 'resolve_code': 'function'}
GROUND_FAMILY, SPAWN_FAMILY = 1, 39  # 2.12 client families
WORKER_SPAWN_FAMILY = 35  # the worker's internal spawn family (2.12: 39, renumbered at the wire boundary)
VEHICLE_MEMBER = re.compile(r'/run/mag/ps3/global_resources/vehicles_(shared_[0-9]+|vehicle_[a-z0-9_]+)\.zrb')


def require(condition, message):
    if not condition:
        raise ValueError(message)


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def encode(value):
    return (json.dumps(value, indent=2, sort_keys=True, allow_nan=False) + '\n').encode()


def f32(value):
    result = struct.unpack('>f', struct.pack('>f', value))[0]
    require(math.isfinite(result), 'nonfinite f32')
    return result


def hex_token(value):
    if isinstance(value, str):
        require(re.fullmatch('0x[0-9a-f]{8}', value) is not None, 'invalid token')
        value = int(value, 16)
    require(type(value) is int and 0 < value <= 0xffffffff, 'invalid token')
    return f'0x{value:08x}'


def vector(text, label):
    values = [float(v) for v in str(text).split()] if isinstance(text, str) else list(text)
    require(len(values) == 3 and all(math.isfinite(v) for v in values), f'invalid {label}')
    return values


def canonical_quaternion(value):
    """The unit quaternion of an orientation with a non-negative w (q and -q are the same rotation)."""
    return [-v for v in value] if value[3] < 0 else list(value)


def literal(raw, name):
    parser = runpy.run_path(str(TOOLS / 'extract-item-catalog.py'))
    return parser['normalize'](parser['Parser'](raw.decode('utf-8-sig'), name).parse())


def ordered(table, prefix):
    if isinstance(table, dict):
        require(list(table) == [f'{prefix}{i}' for i in range(len(table))], f'invalid {prefix} order')
        table = list(table.values())
    require(isinstance(table, list), f'invalid {prefix} table')
    return table


def variant_facts(props, member, raw):
    """The authored facts of one wheeled variant's properties (`GroundVehicleProperties`)."""
    seats = []
    for wrapper in ordered(props['Seats']['SeatPropertiesList'], 'SeatProperties'):
        row = wrapper['SeatProperties']
        count = row.get('SeatCount', 1)
        require(type(count) is int and 1 <= count and len(seats) + count <= 16, f'invalid seats in {member}')
        seats.extend([{'name': row.get('Name', ''), 'type': row['SeatType'],
                       'occupant_visible': row.get('occupantIsVisible'),
                       'turret_index': row.get('TurretIndex')}] * count)
    passengers = [i for i, seat in enumerate(seats) if seat['type'] == 'PassengerSeat']
    authored = props['Seats']['MaxOccupancy']
    require(type(authored) is int and authored >= 1, f'invalid MaxOccupancy in {member}')
    damage = props['DamageProperties']
    health = damage['MaxHitpoints'] * 4
    require(float(health).is_integer() and 1 <= health < 4096, f'health exceeds quarter-point bounds in {member}')
    exits = ordered(props.get('DisMountPoints', {}).get('DisMountPointPropertiesList', []), 'DisMountPointProperties')
    return {
        'properties_member': member, 'properties_sha256': sha(raw),
        'placement_y_offset': f32(float(props['Placement_Y_Offset'])),
        'health_quarter_points': int(health), 'physical_seats': seats, 'passenger_seats': passengers,
        'authored_max_occupancy': authored,
        # Worker passenger cap: 2.12 APCs author MaxOccupancy as the physical seat total (16).
        'maximum_occupancy': min(authored, len(passengers)) if passengers else None,
        'wheel_phantom': {'dimensions': vector(props['WheelPhantomRadiusDimensions'], 'wheel phantom'),
                          'offset': vector(props['WheelPhantomOffset'], 'wheel phantom offset')},
        'dismount_offsets': [vector(row['DisMountPointProperties']['PositionOffset'], 'dismount') for row in exits],
        'destruction': {key: damage.get(key) for key in (
            'DestroyDamageValue', 'DestroyDamageFullRadius', 'DestroyDamageHalfRadius', 'DestroyedHulk',
            'DestroyedHulkPhysicsModel', 'ArmorType')},
    }


def model_members(archive, tokens):
    """{model token: (member, member sha256)} over the 2.12 vehicle members (test members excluded)."""
    sys.path.insert(0, str(TOOLS.parent / 'collision'))
    from zrb_records import parse as parse_zrb

    wanted = {f'{value:08x}': value for value in tokens}
    found = {}
    for index, member in enumerate(archive.names, 1):
        if not VEHICLE_MEMBER.fullmatch(member):
            continue
        raw = archive.extract(index)
        if not any(bytes.fromhex(key) in raw for key in wanted):
            continue
        for record in parse_zrb(raw, retail13_compat=True)['records']:
            if record['class_token'] == 'a4f4d23c' and record['name_token'] in wanted:
                value = wanted[record['name_token']]
                require(value not in found, f'ambiguous 2.12 render model {value:08x}')
                found[value] = (member, sha(raw))
    return found


def type_alias(engine_raw, witnesses_raw):
    """{old type token: Truck type token} the 2.12 engine applies before its registry lookup."""
    kinds = {field: 'code' if kind == 'function' else kind for field, kind in ALIAS_KINDS.items()}
    values = runpy.run_path(str(TOOLS / 'project-retail-hospital-turrets.py'))['native_values'](
        witnesses_raw, engine_raw, ALIAS_SECTION, kinds)['values']
    old, truck = (hex_token(values[name + '_high'] << 16 | values[name + '_low'])
                  for name in ('alias_token', 'truck_token'))
    return {old: truck}


def resolve_type(vehicle_type, registry, alias):
    """(type the engine looks up, its registry row or None) of an authored vehicle type token."""
    require(not set(alias) & set(registry), 'the old vehicle type is a registry type')
    require(all(registry.get(value, {}).get('Type') == 'Truck' for value in alias.values()),
            'the engine replacement type is not the registry Truck')
    resolved = alias.get(vehicle_type, vehicle_type)
    return resolved, registry.get(resolved)


def authored(game_raw, main_raw, extractions, alias, witnesses_sha256=None):
    """The census-independent document from the 2.12 archives and authored spawn extractions."""
    game_sha = source_sets.check(V212, 'game_archive', game_raw)
    main_sha = source_sets.check(V212, 'main_archive', main_raw)
    helpers = runpy.run_path(str(TOOLS / 'retail_map_helpers.py'))
    psarc = runpy.run_path(str(TOOLS / 'extract-retail-spawns.py'))['Psarc']
    game, main_archive = psarc(game_raw), psarc(main_raw)

    def member(name):
        require(game.names.count(name) == 1, f'missing or ambiguous 2.12 member {name}')
        return game.extract(game.names.index(name) + 1)

    registry_raw = member(helpers['VEHICLES_MEMBER'])
    registry = {}
    for wrapper in literal(registry_raw, 'vehicles.zpr')['VehicleTable']['Vehicle_Types'].values():
        data = wrapper['VehicleTypeData']
        registry[hex_token(runpy.run_path(str(TOOLS / 'project-retail-ground-damage.py'))['type_token'](
            data['Type']))] = data
    maps, used, unknown = [], {}, []
    for raw in extractions:
        document = json.loads(raw)
        name = document['map']['map']
        source = document['source']
        require(source['clv_sha256'] == source_sets.level_clv(V212, name)
                and source['archive_sha256'] == source_sets.identity(V212, source_sets.level_role(name)),
                f'authored spawns for {name} are not the 2.12 level')
        points = []
        for point in document['points']:
            if point['spawn_type'] not in GROUND_TYPES:
                continue
            vehicle_type = hex_token(point['vehicle_type_token'])
            resolved, data = resolve_type(vehicle_type, registry, alias)
            if data is None:
                unknown.append({'map': name, 'token': point['name_token'], 'vehicle_type_token': vehicle_type})
            else:
                used.setdefault((point['spawn_type'], resolved), data)
            require(point['scale_xyz'] == [1.0, 1.0, 1.0], f'non-unit vehicle source scale in {name}')
            points.append({
                'token': hex_token(point['name_token']), 'spawn_type': point['spawn_type'],
                'user_class': point['user_class'], 'category': point['category'], 'team': point['team'],
                'authored_active': point['active'], 'vehicle_type_token': vehicle_type,
                'resolved_vehicle_type_token': resolved if data is not None else None,
                'registered_type': None if data is None else data['Type'],
                'snap_to_terrain': point['snap_to_terrain'],
                'squad_links': [{key: link[key] for key in ('team', 'platoon_id', 'squad', 'slot')}
                                for link in point['squad_links']],
                'source_transform': {'position_xyz': point['position_xyz'],
                                     'rotation_euler_degrees': point['rotation_xyz'],
                                     'rotation_xyzw': canonical_quaternion(
                                         helpers['euler_quaternion'](point['rotation_xyz']))}})
        points.sort(key=lambda row: row['token'])
        maps.append({'map': name, 'level_archive_sha256': source['archive_sha256'],
                     'level_clv_sha256': source['clv_sha256'], 'authored_spawns_sha256': sha(raw),
                     'points': points})
    variants, model_tokens = {}, {}
    for (kind, vehicle_type), data in sorted(used.items()):
        for label in FACTIONS:
            listed = [row['VehicleData'] for row in data.get(GROUPS[label], {}).get('Vehicle_Data', {}).values()
                      if str(row['VehicleData']['ModifierLevel']) == '0']
            require(len(listed) == 1 and listed[0]['Class'] == 'VehicleClass_Wheeled',
                    f'expected a unique wheeled {data["Type"]} variant for {label}')
            filename = listed[0]['PropertiesFileName']
            require(Path(filename).name == filename and filename.endswith('.zpr'), 'invalid property member')
            name = '/run/mag/ps3/scripts/vehicle/' + filename
            raw = member(name)
            tree = literal(raw, filename)
            require(list(tree) == ['GroundVehicleProperties'], f'{filename} is not a ground vehicle')
            facts = variant_facts(tree['GroundVehicleProperties'], name, raw)
            model = listed[0]['ModelFileName']
            model_tokens[f'{kind}:{label}'] = runpy.run_path(str(TOOLS / 'project-retail-ground-damage.py'))[
                'type_token'](model.replace('\\', '/'))
            variants[f'{kind}:{label}'] = dict(facts, type=kind, faction=FACTIONS.index(label),
                                               vehicle_type_token=vehicle_type, registered_type=data['Type'],
                                               model_file=model, physics_file=listed[0].get('PhysicsFileName'))
    found = model_members(main_archive, set(model_tokens.values()))
    for key, value in model_tokens.items():
        require(value in found, f'missing 2.12 render model for {key}')
        variants[key]['body'] = {'member': found[value][0], 'member_sha256': found[value][1],
                                 'model_token': f'0x{value:08x}'}
    return {'format': AUTHORED_FORMAT, 'schema_version': 1, 'source_set': V212,
            'game_archive_sha256': game_sha, 'main_archive_sha256': main_sha,
            'registry_sha256': sha(registry_raw), 'maps': sorted(maps, key=lambda row: row['map']),
            'vehicle_type_alias': {'native_witnesses_sha256': witnesses_sha256, 'types': alias},
            'variants': dict(sorted(variants.items())), 'unregistered_vehicle_types': unknown}


def bind(authored_raw, layers):
    """Domination ground source document from the authored document and, per map, the server numbering
    and the census spawn layer of each captured row: {map: (numbering, [spawn layer, ...])}."""
    document = json.loads(authored_raw)
    require(document.get('format') == AUTHORED_FORMAT and document.get('source_set') == V212,
            'expected the 2.12 authored ground sources')
    by_map = {row['map']: row for row in document['maps']}
    maps, census, spawn_hashes, numbering = [], set(), set(), {}
    for map_name, (slots_raw, spawn_raws) in sorted(layers.items()):
        require(map_name in by_map, f'no authored ground sources for {map_name}')
        slots = v212_vehicle_slots.vehicle_slots(slots_raw, map_name)
        authored = [p for p in by_map[map_name]['points'] if p['spawn_type'] in (3, 7)]
        owners = set()
        for spawn_raw in spawn_raws:
            spawns = v212_census.spawn_pool(spawn_raw, map_name)
            row = spawns['layer']['row']
            require(row['mode'] == 'domination', f'{map_name}: spawn layer row is not Domination')
            index = {hex_token(value): point['index'] for value, point in spawns['points'].items()}
            require(all(p['token'] in index for p in authored),
                    f'{map_name}: the census spawn layer lacks an authored APC/motor-pool point')
            ground = v212_vehicle_slots.match(slots, 'ground', {int(p['token'], 16): index[p['token']]
                                                                for p in authored}, map_name)
            owners.add(row['defending_faction'])
            census.update(spawns['source']['census_sha256'])
            spawn_hashes.add(sha(spawn_raw))
        require(len(owners) == 1, f'{map_name}: spawn layers name different defenders')
        rows = []
        for point in authored:
            number = ground[int(point['token'], 16)]
            require(number['spawn_type'] == point['spawn_type']
                    and number['vehicle_type_token'] == point['vehicle_type_token'],
                    f'{map_name}: the numbering of {point["token"]} is for another authored vehicle')
            rows.append({'object_index': number['index'], 'spawn_point_index': number['spawn_slot'],
                         'spawn_point_token': point['token'],
                         'vehicle_type_token': point.get('resolved_vehicle_type_token') or point['vehicle_type_token'],
                         'spawn_type': point['spawn_type'], 'user_class': point['user_class'],
                         'team': point['team'], 'source_family': WORKER_SPAWN_FAMILY,
                         'authored_active': point['authored_active'], 'squad_links': point['squad_links'],
                         'source_transform': {key: point['source_transform'][key]
                                              for key in ('position_xyz', 'rotation_xyzw')}})
        rows.sort(key=lambda row: row['object_index'])
        numbering[map_name] = v212_vehicle_slots.provenance(slots)
        maps.append({'map': map_name, 'owner_faction': FACTIONS[owners.pop()],
                     'source': {'archive_sha256': by_map[map_name]['level_archive_sha256'],
                                'clv_sha256': by_map[map_name]['level_clv_sha256']},
                     'rows': rows})
    require(len(spawn_hashes) == sum(len(raws) for _, raws in layers.values()), 'duplicate spawn layers')
    variants = {key: {'faction': row['faction'], 'type': row['type'], 'source_member': row['properties_member'],
                      'source_sha256': row['properties_sha256'], 'placement_y_offset': row['placement_y_offset'],
                      'passenger_seats': row['passenger_seats'], 'maximum_occupancy': row['maximum_occupancy'],
                      'health_quarter_points': row['health_quarter_points'], 'body': row['body']}
                for key, row in document['variants'].items() if row['type'] in (3, 7)}
    # One spawn binding identity for the whole document: the hash of the per-map layer hashes.
    spawn_bindings = sha(json.dumps(sorted(spawn_hashes)).encode())
    return {'format': BOUND_FORMAT, 'source_set': V212, 'allocation_scope': ALLOCATION_SCOPE,
            'native_elf_sha256': source_sets.identity(V212, 'engine'),
            'original_game_sha256': document['game_archive_sha256'],
            'original_main_sha256': document['main_archive_sha256'],
            'original_registry_sha256': document['registry_sha256'],
            'authored_sources_sha256': sha(authored_raw), 'spawn_bindings_sha256': spawn_bindings,
            'spawn_layer_sha256': sorted(spawn_hashes), 'census_sha256': sorted(census),
            'index_basis': v212_vehicle_slots.BASIS, 'vehicle_slots': numbering,
            'client_entity_families': {'ground': GROUND_FAMILY, 'spawn': SPAWN_FAMILY},
            'worker_spawn_source_family': WORKER_SPAWN_FAMILY,
            'maps': maps, 'variants': variants}


def by_map(values, label):
    """{map: [path, ...]} of repeated MAP=PATH arguments."""
    result = {}
    for value in values or []:
        name, _, path = value.partition('=')
        require(name and path, f'expected MAP=PATH for {label}')
        result.setdefault(name, []).append(Path(path))
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    source_sets.add_argument(parser)
    parser.add_argument('step', choices=('authored', 'bind'))
    parser.add_argument('--game-archive', type=Path)
    parser.add_argument('--main-archive', type=Path)
    parser.add_argument('--elf', type=Path, help='authored: the 2.12 engine')
    parser.add_argument('--native-witnesses', type=Path,
                        help='authored: 2.12 native witnesses with the bodies_vehicle_alias section')
    parser.add_argument('--authored-spawns', type=Path, action='append', help='authored: one per map')
    parser.add_argument('--authored', type=Path, help='bind: the authored document')
    parser.add_argument('--vehicle-slots', action='append', help='bind: MAP=mag_v212_server_vehicle_slots, one per map')
    parser.add_argument('--spawn-bindings', action='append',
                        help='bind: MAP=mag_v212_spawn_pool_bindings, one per captured row of the map')
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    try:
        require(args.source_set == V212, 'ground sources are projected for the retail-v2.12 source set only')
        output = args.output.resolve()
        require(not output.is_relative_to(TOOLS.parents[1]), 'Output must be outside the source checkout')
        if args.step == 'authored':
            require(args.game_archive and args.main_archive and args.authored_spawns and args.elf
                    and args.native_witnesses,
                    'authored needs --game-archive, --main-archive, --elf, --native-witnesses and --authored-spawns')
            witnesses = args.native_witnesses.read_bytes()
            result = authored(args.game_archive.read_bytes(), args.main_archive.read_bytes(),
                              [path.read_bytes() for path in args.authored_spawns],
                              type_alias(args.elf.read_bytes(), witnesses), sha(witnesses))
        else:
            slots, spawn = by_map(args.vehicle_slots, 'numbering'), by_map(args.spawn_bindings, 'spawn')
            require(args.authored and slots and slots.keys() == spawn.keys()
                    and all(len(paths) == 1 for paths in slots.values()),
                    'bind needs --authored and, per map, one --vehicle-slots and its rows\' --spawn-bindings')
            result = bind(args.authored.read_bytes(),
                          {name: (slots[name][0].read_bytes(), [path.read_bytes() for path in spawn[name]])
                           for name in slots})
        data = encode(result)
        if args.check:
            require(output.read_bytes() == data, 'Ground sources differ')
        else:
            with output.open('xb') as stream:
                stream.write(data)
        print(json.dumps({'output_sha256': sha(data), 'maps': len(result['maps'])}))
    except (KeyError, TypeError, ValueError, OSError) as error:
        parser.exit(1, f'{parser.prog}: {error}\n')


if __name__ == '__main__':
    main()
