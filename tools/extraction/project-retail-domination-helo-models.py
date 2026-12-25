#!/usr/bin/env python3
"""Project the 2.12 Helo models: properties, seats, flight timing and keyframed bodies.

`--source-set` is required. Only retail-v2.12 has a public producer: the v1.0 model receipt
came from private native proofs and is not reproduced here.

Per faction, `vehicles.zpr`'s `Helo` row names the Helo's properties file and resource file.
From the properties (2.12 game archive) the tool reads the seat groups and maximum occupancy,
the path-controller acceleration and braking times, the hover position delay, the maximum
flight start delay, the placement offset and `DamageProperties.MaxHitpoints` when authored.
From the resource file (`vehicles_<name>.zrb` in the 2.12 main archive overlay) it reads the
one physics resource: its token, collision tag, material indices and the stored meshes of its
one Havok packfile, in shape space.

Engine facts come from the 2.12 native witnesses (`project-retail-native-witnesses.py` with
`native-targets/v212-wave3-ground-helo.json` and `v212-wave3-ground.json`), re-read here from the
2.12 engine: the collision filter layer and motion type the Helo body is built with
(`helo_body`), the initial delay scale (`helo_flight`, whose power of two gives the random bit
count), the property keys the 2.12 registrations read and the field offset `MaxHitpoints` is
registered at (`helo_properties`), and the inherited maximum health (`helo_damage`), which
applies only when a Helo does not author `MaxHitpoints`. A section without a confident 2.12
counterpart stops the run.
"""
import argparse
import hashlib
import json
import math
from pathlib import Path
import runpy
import struct
import sys

TOOLS = Path(__file__).resolve().parent
sys.path.insert(0, str(TOOLS.parent / 'collision'))
sys.path.insert(0, str(TOOLS))
from archive import Psarc  # noqa: E402
from packfile import parse_packfile  # noqa: E402
from world import nondegenerate_triangles  # noqa: E402
from zrb_records import parse as parse_zrb  # noqa: E402
import native_matcher  # noqa: E402
import source_sets  # noqa: E402

SCHEMA = 'mag_private_retail_domination_helo_models_v1'
REGISTRY = '/run/mag/ps3/scripts/vehicles.zpr'
PROPERTIES = '/run/mag/ps3/scripts/vehicle/'
RESOURCES = '/run/mag/ps3/global_resources/vehicles_{}.zrb'
FACTIONS = {'Faction_Green': 'Valor', 'Faction_Black': 'Raven', 'Faction_Red': 'SVER'}
PHYSICS_CLASS = '2a8bdf5a'
KEYS = {'acceleration_key': 'AccelerationSpeedUpPathTime', 'braking_key': 'DestinationSlowDownPathTime',
        'hover_delay_key': 'HoverPosDelayTime', 'flight_start_delay_key': 'FlightStartDelayMax',
        'placement_offset_key': 'Placement_Y_Offset', 'max_hitpoints_key': 'MaxHitpoints'}
KINDS = {
    'helo_body': {'collision_filter_layer': 'uimm', 'motion_type': 'simm'},
    'helo_flight': {'initial_delay_random_scale': 'toc_f32', 'random_30bit_source': None, 'flight_update': None},
    'helo_properties': {**{name: 'tocptr2_cstring' for name in KEYS}, 'max_hitpoints_field_offset': 'simm'},
    'helo_damage': {'inherited_max_health': 'toc_f32', 'destruction_material_penetration': 'toc_f32'},
}
LIMIT = 4 * 1024 * 1024
ZPR = runpy.run_path(str(TOOLS / 'extract-item-catalog.py'))


def require(condition, message):
    if not condition:
        raise ValueError(message)


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def encode(value):
    return (json.dumps(value, indent=1, sort_keys=True, allow_nan=False) + '\n').encode()


def raw_tree(node):
    """A parsed ZPR as authored strings: named tables as dicts, keyless tables as lists."""
    scalar, table = ZPR['Scalar'], ZPR['Table']

    def walk(value):
        if isinstance(value, scalar):
            return value.value if value.kind == 'string' else value.literal
        require(isinstance(value, table), 'Unexpected ZPR value')
        keys = [key for key, _ in value.entries]
        if keys and all(key is None for key in keys):
            return [walk(child) for _, child in value.entries]
        require(all(isinstance(key, str) for key in keys) and len(set(keys)) == len(keys),
                f'Unsupported ZPR table at line {value.line}')
        return {key: walk(child) for key, child in value.entries}
    return walk(node)


def parse_zpr(raw, name):
    return raw_tree(ZPR['Parser'](raw.decode('utf-8-sig'), name).parse())


def number(text, label):
    require(isinstance(text, str), f'Expected an authored number for {label}')
    value = float(text)
    require(math.isfinite(value) and value >= 0., f'Invalid authored {label}')
    return value


def member(archive, name):
    require(archive.names.count(name) == 1, f'Missing or ambiguous archive member {name}')
    return archive.extract(archive.names.index(name) + 1)


def reread(image, section, row):
    """Re-read every field of one witness section from the 2.12 engine; return its values."""
    values = {}
    for field, kind in KINDS[section].items():
        place = row['places'][field]
        if kind is None:  # a code witness: the 2.12 function still holds the recorded code
            start, end = (int(row['values'][field][key], 16) for key in ('start', 'end_exclusive'))
            require(image.function(start) == (start, end)
                    and native_matcher.sha(image.read(start, end - start)) == row['values'][field]['sha256'],
                    f'native witness code differs in the 2.12 engine: {section}.{field}')
            values[field] = row['values'][field]
            continue
        if 'v212_instruction' in place:
            value, target = native_matcher.Matcher.value(image, int(place['v212_instruction'], 16), kind, {})
            if target is not None:
                require(native_matcher.hexa(target) == place.get('v212_address'),
                        f'native witness place differs in the 2.12 engine: {section}.{field}')
        else:  # a data place agreed by several users
            value = native_matcher.data_value(image, int(place['v212_address'], 16), kind)
        require(value == row['values'][field], f'native witness disagrees with the 2.12 engine: {section}.{field}')
        values[field] = value
    return values


def engine_facts(elf_raw, witnesses_raw):
    engine = source_sets.check(source_sets.V212, 'engine', elf_raw)
    document = json.loads(witnesses_raw)
    image = native_matcher.Image(elf_raw)
    facts, places = {}, {}
    for section in KINDS:
        row = native_matcher.witness_section(document, engine, section)
        facts[section] = reread(image, section, row)
        places[section] = {field: {key: value for key, value in place.items()
                                   if key in ('v212_instruction', 'v212_address', 'v212_function', 'confidence')}
                           for field, place in row['places'].items() if field in KINDS[section]}
    return engine, facts, places, derive(facts)


def derive(facts):
    """Check the re-read engine facts and return the initial delay's random bit count."""
    require(all(facts['helo_properties'][field] == key for field, key in KEYS.items()),
            'The 2.12 registrations read other property keys')
    body = facts['helo_body']
    require(0 <= body['collision_filter_layer'] < 32 and 0 < body['motion_type'] < 16,
            'Invalid Helo body collision layer or motion type')
    scale = facts['helo_flight']['initial_delay_random_scale']
    bits = round(-math.log2(scale)) if scale > 0. else 0
    require(0 < bits <= 32 and scale == 2.0 ** -bits, 'Initial delay scale is not a power of two')
    inherited = facts['helo_damage']['inherited_max_health']
    require(math.isfinite(inherited) and inherited > 0., 'Invalid inherited Helo health')
    return bits


def registry_rows(registry):
    """{faction name: VehicleData} of the one `Helo` vehicle type row."""
    rows = [row['VehicleTypeData'] for row in registry['VehicleTable']['Vehicle_Types'].values()
            if row['VehicleTypeData'].get('Type') == 'Helo']
    require(len(rows) == 1, 'Expected one Helo vehicle type row')
    result = {}
    for key, name in FACTIONS.items():
        entries = list(rows[0][key]['Vehicle_Data'].values())
        require(len(entries) == 1, f'Expected one {name} Helo')
        result[name] = entries[0]['VehicleData']
    return result


def body(main, name):
    """The one physics resource of a Helo resource file and its stored meshes."""
    path = RESOURCES.format(name)
    raw = member(main, path)
    rows = [row for row in parse_zrb(raw, retail13_compat=True)['records']
            if row['class_token'] == PHYSICS_CLASS and 'packfiles' in row]
    require(len(rows) == 1 and rows[0]['physics_resource_type'] == 0 and len(rows[0]['packfiles']) == 1,
            f'Expected one single-pack physics resource in {path}')
    entry = rows[0]['packfiles'][0]
    pack = raw[entry['offset']:entry['offset'] + entry['bytes']]
    require(sha(pack) == entry['sha256'], 'Helo packfile bounds differ')
    mesh = parse_packfile(pack)
    require(not mesh['unsupported'] and not mesh['primitives'] and mesh['meshes']
            and all(part['coordinate_space'] == 'collision_shape_local' for part in mesh['meshes'])
            and len(entry['material_indices']) == len(mesh['meshes']),
            f'Unqualified Helo physics shape in {path}')
    # A zero-area triangle has no surface (the 2.12 SVER Helo stores four); the static worlds drop them too.
    triangles = [nondegenerate_triangles(part['vertices_xyz'], part['triangles'])[0] for part in mesh['meshes']]
    require(all(triangles), f'Helo physics shape without a surface in {path}')
    return {'physics_member': path, 'physics_member_sha256': sha(raw),
            'physics_token': int(rows[0]['name_token'], 16), 'packfile_sha256': entry['sha256'],
            'collision_tag': entry['collision_tag'], 'material_indices': entry['material_indices'],
            'body_local': [{'shape_id': part['shape_id'], 'vertices_xyz': part['vertices_xyz'],
                            'triangles': kept} for part, kept in zip(mesh['meshes'], triangles)]}


def variant(game, main, entry, inherited):
    member_name = PROPERTIES + entry['PropertiesFileName']
    raw = member(game, member_name)
    props = parse_zpr(raw, entry['PropertiesFileName'])['HeloVehicleProperties']
    seats = props['Seats']
    groups = seats['SeatPropertiesList']
    require(isinstance(groups, list) and groups and all(set(row) == {'SeatProperties'} for row in groups),
            'Unexpected Helo seat list')
    occupancy = number(seats['MaxOccupancy'], 'MaxOccupancy')
    require(occupancy.is_integer(), 'Invalid Helo occupancy')
    damage = props['DamageProperties']
    authored = 'MaxHitpoints' in damage
    hitpoints = number(damage['MaxHitpoints'], 'MaxHitpoints') if authored else inherited
    require(hitpoints > 0., 'Invalid Helo hit points')
    return {'properties_member': member_name, 'properties_sha256': sha(raw),
            'registry_zrb_name': entry['ZRBFileName'],
            'seat_groups': [row['SeatProperties'] for row in groups], 'max_occupancy': int(occupancy),
            'acceleration_seconds': number(props['AccelerationSpeedUpPathTime'], 'acceleration'),
            'braking_seconds': number(props['DestinationSlowDownPathTime'], 'braking'),
            'hover_delay_seconds': number(props['HoverPosDelayTime'], 'hover delay'),
            'flight_start_delay_max_seconds': number(props['FlightStartDelayMax'], 'start delay'),
            'initial_placement_y_offset': number(props['Placement_Y_Offset'], 'placement offset'),
            'max_hitpoints': hitpoints,
            'max_hitpoints_source': 'authored_damage_properties' if authored else 'inherited_engine_default',
            **body(main, entry['ZRBFileName'])}


def project(source_set, elf_raw, game_raw, main_raw, witnesses_raw):
    require(source_set == source_sets.V212,
            f'{source_set} Helo models have no public producer; only {source_sets.V212} is supported')
    engine, facts, places, bits = engine_facts(elf_raw, witnesses_raw)
    game_sha = source_sets.check(source_set, 'game_archive', game_raw)
    main_sha = source_sets.check(source_set, 'main_archive', main_raw)
    game, main = Psarc(game_raw), Psarc(main_raw)
    registry_raw = member(game, REGISTRY)
    rows = registry_rows(parse_zpr(registry_raw, 'vehicles.zpr'))
    inherited = facts['helo_damage']['inherited_max_health']
    variants = {name: variant(game, main, entry, inherited) for name, entry in rows.items()}
    return {'schema': SCHEMA, 'source_set': source_set, 'retail_elf_sha256': engine,
            'game_archive_sha256': game_sha, 'main_archive_sha256': main_sha,
            'native_witnesses_sha256': sha(witnesses_raw),
            'vehicle_registry_member': REGISTRY, 'vehicle_registry_sha256': sha(registry_raw),
            'vehicle_type': 'Helo',
            'collision_layer': facts['helo_body']['collision_filter_layer'],
            'motion_type': facts['helo_body']['motion_type'], 'delay_random_bits': bits,
            'inherited_max_hitpoints': inherited,
            'max_hitpoints_field_offset': facts['helo_properties']['max_hitpoints_field_offset'],
            'witnesses': {section: {'values': {field: value for field, value in facts[section].items()},
                                    'places': places[section]} for section in KINDS},
            'variants': variants}


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    source_sets.add_argument(parser)
    for name, text in (('elf', 'the 2.12 engine'), ('game-archive', "the set's game_archive"),
                       ('main-archive', "the set's main_archive overlay"),
                       ('native-witnesses', 'project-retail-native-witnesses.py output'), ('output', 'models')):
        parser.add_argument('--' + name, type=Path, required=True, help=text)
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    try:
        inputs = [args.elf, args.game_archive, args.main_archive, args.native_witnesses]
        require(args.output.resolve() not in {path.resolve() for path in inputs}, 'Output must not replace an input')
        output = encode(project(args.source_set, native_matcher.read_bounded(args.elf),
                                args.game_archive.read_bytes(), args.main_archive.read_bytes(),
                                native_matcher.read_bounded(args.native_witnesses, 16 * 1024 * 1024)))
        require(len(output) <= LIMIT, 'Helo models exceed the worker bound')
        if args.check:
            require(args.output.read_bytes() == output, 'Projected Helo models differ')
        else:
            with args.output.open('xb') as stream:
                stream.write(output)
        print(json.dumps({'output_sha256': sha(output), 'check': args.check}))
    except (KeyError, OSError, ValueError) as error:
        parser.exit(1, f'{parser.prog}: {error}\n')


if __name__ == '__main__':
    main()
