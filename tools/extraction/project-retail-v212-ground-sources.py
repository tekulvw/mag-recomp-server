#!/usr/bin/env python3
"""Project 2.12 ground vehicle sources: authored source points, variant facts, census binding.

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
- A point naming a vehicle type the registry does not define is listed with `variant: null` and
  reported; nothing is aliased.

`bind` (after the census). For each Domination map, joins the authored points to a
`mag_v212_domination_core_bindings` layer (ground family 1 entries linked to spawn points: the 2.12
ground slot) and the map's `mag_v212_spawn_pool_bindings` layer (the 2.12 spawn index of each token)
into a `mag_domination_ground_sources_v1` document with 2.12 identities. The vehicle count is the
authored count (every authored APC and motor-pool point has exactly one census ground vehicle) and
each vehicle index is its census ground slot, whatever order the client allocated them in; a slot
past the worker's 32 ground indices, a slot or point named twice, a census vehicle type other than
the authored one, or layers from two different censuses are refused. Rows keep the worker's
internal spawn source family (35, renumbered at the 2.12 boundary); the document names the 2.12
client families it was observed in. A missing or extra census entry is refused, never filled.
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

V212 = source_sets.V212
GROUND_TYPES = (3, 7, 9)
FACTIONS = ('Valor', 'Raven', 'SVER')
GROUPS = {'Valor': 'Faction_Green', 'Raven': 'Faction_Black', 'SVER': 'Faction_Red'}
AUTHORED_FORMAT = 'mag_v212_ground_vehicle_sources'
BOUND_FORMAT = 'mag_domination_ground_sources_v1'
ALLOCATION_SCOPE = 'v212_pool_census_level_load_ground_family'
CORE_LAYER = 'mag_v212_domination_core_bindings'
GROUND_FAMILY, HELO_FAMILY, SPAWN_FAMILY = 1, 2, 39  # 2.12 client families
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


def authored(game_raw, main_raw, extractions):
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
            data = registry.get(vehicle_type)
            if data is None:
                unknown.append({'map': name, 'token': point['name_token'], 'vehicle_type_token': vehicle_type})
            else:
                used.setdefault((point['spawn_type'], vehicle_type), data)
            require(point['scale_xyz'] == [1.0, 1.0, 1.0], f'non-unit vehicle source scale in {name}')
            points.append({
                'token': hex_token(point['name_token']), 'spawn_type': point['spawn_type'],
                'user_class': point['user_class'], 'category': point['category'], 'team': point['team'],
                'authored_active': point['active'], 'vehicle_type_token': vehicle_type,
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
            'variants': dict(sorted(variants.items())), 'unregistered_vehicle_types': unknown}


def core_aircraft(raw, map_name):
    """Ground-family entries of a census core layer: {spawn token: (slot, spawn index, packed id, type)}.

    The slot is the census ground slot, the vehicle's index in the worker (below 32); a duplicate slot
    or spawn point is refused by `v212_census.ground_links`.
    """
    links = v212_census.vehicle_links(raw, map_name, CORE_LAYER)
    result = {f'0x{point:08x}': (row['slot'], row['spawn_point_index'], row['packed_id'], row['vehicle_type_token'])
              for point, row in links['ground'].items()}
    return links['layer'], result


def bind(authored_raw, layers):
    """Domination ground source document from the authored document and per-map census layers."""
    document = json.loads(authored_raw)
    require(document.get('format') == AUTHORED_FORMAT and document.get('source_set') == V212,
            'expected the 2.12 authored ground sources')
    by_map = {row['map']: row for row in document['maps']}
    maps, census, spawn_hashes = [], set(), set()
    for map_name, (core_raw, spawn_raw) in sorted(layers.items()):
        require(map_name in by_map, f'no authored ground sources for {map_name}')
        core, ground = core_aircraft(core_raw, map_name)
        spawns = v212_census.spawn_pool(spawn_raw, map_name)
        v212_census.same_census({'layer': core, 'source': core['source']}, spawns)
        index = {hex_token(value): point['index'] for value, point in spawns['points'].items()}
        authored = [p for p in by_map[map_name]['points'] if p['spawn_type'] in (3, 7)]
        require({p['token'] for p in authored} == set(ground),
                f'{map_name}: census ground entries differ from the authored APC/motor-pool points')
        rows = []
        for point in authored:
            slot, census_index, _, census_type = ground[point['token']]
            require(census_index == index[point['token']], f'{map_name}: census spawn index disagrees')
            require(census_type is None or f'0x{census_type:08x}' == point['vehicle_type_token'],
                    f'{map_name}: census ground vehicle at {point["token"]} differs from its authored type')
            rows.append({'object_index': slot, 'spawn_point_index': index[point['token']],
                         'spawn_point_token': point['token'], 'vehicle_type_token': point['vehicle_type_token'],
                         'spawn_type': point['spawn_type'], 'user_class': point['user_class'],
                         'team': point['team'], 'source_family': WORKER_SPAWN_FAMILY,
                         'authored_active': point['authored_active'], 'squad_links': point['squad_links'],
                         'source_transform': {key: point['source_transform'][key]
                                              for key in ('position_xyz', 'rotation_xyzw')}})
        rows.sort(key=lambda row: row['object_index'])
        owner = core['row']['defending_faction']
        maps.append({'map': map_name, 'owner_faction': FACTIONS[owner],
                     'source': {'archive_sha256': by_map[map_name]['level_archive_sha256'],
                                'clv_sha256': by_map[map_name]['level_clv_sha256']},
                     'rows': rows})
        census.update(core['source']['census_sha256'])
        spawn_hashes.add(sha(spawn_raw))
    require(len(spawn_hashes) == len(layers), 'duplicate spawn layers')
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
            'client_entity_families': {'ground': GROUND_FAMILY, 'spawn': SPAWN_FAMILY},
            'worker_spawn_source_family': WORKER_SPAWN_FAMILY,
            'maps': maps, 'variants': variants}


def pairs(values, label):
    result = {}
    for value in values or []:
        name, _, path = value.partition('=')
        require(name and path and name not in result, f'expected unique MAP=PATH for {label}')
        result[name] = Path(path)
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    source_sets.add_argument(parser)
    parser.add_argument('step', choices=('authored', 'bind'))
    parser.add_argument('--game-archive', type=Path)
    parser.add_argument('--main-archive', type=Path)
    parser.add_argument('--authored-spawns', type=Path, action='append', help='authored: one per map')
    parser.add_argument('--authored', type=Path, help='bind: the authored document')
    parser.add_argument('--core-bindings', action='append', help='bind: MAP=mag_v212_domination_core_bindings')
    parser.add_argument('--spawn-bindings', action='append', help='bind: MAP=mag_v212_spawn_pool_bindings')
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    try:
        require(args.source_set == V212, 'ground sources are projected for the retail-v2.12 source set only')
        output = args.output.resolve()
        require(not output.is_relative_to(TOOLS.parents[1]), 'Output must be outside the source checkout')
        if args.step == 'authored':
            require(args.game_archive and args.main_archive and args.authored_spawns,
                    'authored needs --game-archive, --main-archive and --authored-spawns')
            result = authored(args.game_archive.read_bytes(), args.main_archive.read_bytes(),
                              [path.read_bytes() for path in args.authored_spawns])
        else:
            core, spawn = pairs(args.core_bindings, 'core'), pairs(args.spawn_bindings, 'spawn')
            require(args.authored and core and core.keys() == spawn.keys(),
                    'bind needs --authored and matching --core-bindings/--spawn-bindings per map')
            result = bind(args.authored.read_bytes(),
                          {name: (core[name].read_bytes(), spawn[name].read_bytes()) for name in core})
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
