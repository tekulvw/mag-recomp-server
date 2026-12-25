#!/usr/bin/env python3
"""Project the 2.12 dynamic body catalog (`--dynamic-bodies`, format `mag_dynamic_bodies`).

Offline only: nothing is executed, disassembled to text or written back. Specification (our own
words; the worker schema is `gameplay/src/dynamic_collision.rs`):

* Character: one template `character` with a vertical capsule root. Its end points (local Y, X and
  Z zero), radius, live layer and dead layer are engine constants of the 2.12 character
  construction and death handling, read from the 2.12 engine at the places the native witnesses
  name (sections `bodies_character`). The respawn path must restore the same live layer.
* Ground vehicles: every variant of the registry types APC, Escort and Truck in the 2.12
  `vehicles.zpr` (all must be wheeled). A variant gives two roots that follow the vehicle pose:
  `chassis`, a convex hull of every stored-mesh vertex of the variant's physics resource pack
  (the one pack whose collision tag is 0 or 9), and `wheel`, a rounded box whose core half
  extents are the variant property `WheelPhantomRadiusDimensions` and whose local offset is
  `WheelPhantomOffset`. Layers and convex radii are engine constants (`bodies_ground`); the
  chassis construction call must still select convex-hull generation.
* Hulks: one template per destroyed hulk, named after the stem of the variant's `DestroyedHulk`
  model (the name the 2.12 ground lifecycle projector gives its hulk templates), with one hull
  root built the same way from `DestroyedHulkPhysicsModel` (same stem), on the hulk layer
  (`bodies_hulk`). Variants sharing a hulk share its template.
* Mines: every projectile ammo entry whose persistence is a mine kind, as a sphere or rounded
  box from its authored collision shape, on the mine layer (`bodies_mine`). EMP is out of scope:
  a mine whose explosion strategy is the EMP shock (`kWepExplosionStrategyShock`) gets no body
  and is listed in the source document's `excluded_mines`.
* Runtime bindings: (registry type token, faction) -> template and destroyed-hulk template for
  each projected variant; the engine's old vehicle type alias (`bodies_vehicle_alias`), which it
  resolves to Truck before the registry lookup, binds every Truck variant a second time. The
  worker checks every gameplay configuration's hulk for a vehicle against this binding.

Physics resources are read from the `main_archive` overlay (2.12 vehicle and hulk models are
content-patch members); authored data from `game_archive`. A companion source document (its
SHA-256 is `source.shape_data_sha256`) names every member, resource and pack used;
`source.native_binding_sha256` is the native witness document's SHA-256. Factions use the
worker's numbering (0 Valor/Green, 1 Raven/Black, 2 SVER/Red). Only the retail-v2.12 source set
is supported: no retail-v1.0 projector exists and a v1.0 input is refused by name.
"""
import argparse
import hashlib
import json
import math
from pathlib import Path
import runpy
import struct
import sys
import zlib

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / 'collision'))
sys.path.insert(0, str(HERE))
from archive import Psarc  # noqa: E402
from packfile import parse_packfile  # noqa: E402
import zrb_records  # noqa: E402
import native_matcher  # noqa: E402
import source_sets  # noqa: E402

FORMAT = 'mag_dynamic_bodies'
SOURCES_FORMAT = 'mag_dynamic_body_sources'
REGISTRY = '/run/mag/ps3/scripts/vehicles.zpr'
PROPERTIES = '/run/mag/ps3/scripts/vehicle/'
AMMO = '/run/mag/ps3/scripts/projectileammo.lua'
GROUND_TYPES = ('APC', 'Escort', 'Truck')
WHEELED = 'VehicleClass_Wheeled'
FACTIONS = (('Faction_Green', 'Valor', 0), ('Faction_Red', 'SVER', 2), ('Faction_Black', 'Raven', 1))
PHYSICS_CLASS = '2a8bdf5a'
CHASSIS_TAGS = (0, 9)
MINE_PERSISTENCE = ('kWepPersistanceMines', 'kWepPersistanceMinesRemote')
# EMP is out of scope: mines that explode with the EMP shock get no body.
EMP_EXPLOSION = 'kWepExplosionStrategyShock'
MINE_SHAPES = {'kWepProjCollisionShapeSphere': 'sphere', 'kWepProjCollisionShapeBox': 'box'}
# Witness sections this projector reads, with how each value is read at its 2.12 place.
SECTIONS = {
    'bodies_character': {'capsule_top_y': 'toc_f32', 'capsule_bottom_y': 'toc_f32',
                         'capsule_radius': 'f32_const', 'layer': 'uimm', 'respawn_layer': 'uimm',
                         'dead_layer': 'uimm', 'initialize_code': 'function'},
    'bodies_ground': {'chassis_layer': 'uimm', 'wheel_layer': 'simm', 'chassis_convex_arg0': 'simm',
                      'chassis_convex_arg1': 'simm', 'chassis_convex_arg2': 'simm',
                      'wheel_radius': 'f32_const', 'hull_radius': 'f32_const', 'wheel_box_code': 'function'},
    'bodies_hulk': {'layer': 'uimm'},
    'bodies_mine': {'layer_character': 'simm', 'layer_vehicle': 'simm', 'spawn_character_code': 'function',
                    'spawn_vehicle_code': 'function'},
    'bodies_vehicle_alias': {'truck_token_high': 'uimm', 'truck_token_low': 'uimm', 'alias_token_high': 'uimm',
                             'alias_token_low': 'uimm', 'resolve_code': 'function'},
}
# The convex-hull generation selector the qualified chassis construction passes.
CONVEX_HULL_ARGS = (0, 1, 1)
LIMIT = 512 * 1024**2


def require(condition, message):
    if not condition:
        raise ValueError(message)


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def f32(value):
    require(type(value) in (int, float) and math.isfinite(value), f'non-finite authored number {value!r}')
    return struct.unpack('>f', struct.pack('>f', float(value)))[0]


def vec3(value, what):
    require(isinstance(value, list) and len(value) == 3, f'expected three numbers for {what}')
    return [f32(v) for v in value]


def token(text):
    return zlib.crc32(text.lower().encode('ascii'))


def encode(value):
    return (json.dumps(value, indent=2, sort_keys=True, allow_nan=False) + '\n').encode()


# -- engine ------------------------------------------------------------------------------------

def reread_function(image, value, field):
    start, end = int(value['start'], 16), int(value['end_exclusive'], 16)
    require(image.function(start) == (start, end), f'native witness function bounds differ: {field}')
    masked = sha(b''.join(struct.pack('>I', native_matcher.mask_relocations(w)) for w in image.words(start, end)))
    require(masked == value['masked_sha256'] and sha(image.read(start, end - start)) == value['sha256'],
            f'native witness function code differs in the 2.12 engine: {field}')
    return value


def engine_facts(engine_raw, witnesses_raw):
    """Every engine value the catalog needs, re-read from the 2.12 engine at its witness place."""
    engine = source_sets.check(source_sets.V212, 'engine', engine_raw)
    document = json.loads(witnesses_raw)
    image = native_matcher.Image(engine_raw)
    facts, places = {}, {}
    for section, kinds in SECTIONS.items():
        row = native_matcher.witness_section(document, engine, section)
        values = {}
        for field, kind in kinds.items():
            require(field in row['values'], f'native witness section {section} lacks {field}')
            if kind == 'function':
                values[field] = reread_function(image, row['values'][field], f'{section}.{field}')
                continue
            place = row['places'][field]
            value, target = native_matcher.Matcher.value(image, int(place['v212_instruction'], 16), kind, {})
            if target is not None:
                require(native_matcher.hexa(target) == place.get('v212_address'),
                        f'native witness place differs in the 2.12 engine: {section}.{field}')
            require(value == row['values'][field], f'native witness disagrees with the 2.12 engine: {section}.{field}')
            values[field] = value
        facts[section], places[section] = values, row['places']
    character, ground = facts['bodies_character'], facts['bodies_ground']
    mine, hulk, alias = facts['bodies_mine'], facts['bodies_hulk'], facts['bodies_vehicle_alias']
    layers = [character['layer'], character['dead_layer'], ground['chassis_layer'], hulk['layer'],
              mine['layer_character']]
    require(all(type(v) is int and 0 <= v <= 31 for v in layers), 'engine collision layer out of range')
    require(character['respawn_layer'] == character['layer'] != character['dead_layer'],
            'character respawn does not restore the live layer')
    require(ground['wheel_layer'] == ground['chassis_layer'], 'wheel and chassis layers differ')
    require(mine['layer_vehicle'] == mine['layer_character'], 'mine layers differ by owner')
    require(tuple(ground[f'chassis_convex_arg{i}'] for i in range(3)) == CONVEX_HULL_ARGS,
            'chassis construction no longer selects convex-hull generation')
    for value in (character['capsule_radius'], ground['wheel_radius'], ground['hull_radius']):
        require(math.isfinite(value) and 0 < value <= 100, 'invalid engine convex radius')
    require(math.isfinite(character['capsule_top_y']) and math.isfinite(character['capsule_bottom_y'])
            and character['capsule_top_y'] > character['capsule_bottom_y'], 'invalid engine capsule')
    for name in ('truck_token', 'alias_token'):
        require(all(0 <= alias[f'{name}_{half}'] <= 0xffff for half in ('high', 'low')), 'invalid engine token')
    return {'engine_sha256': engine, 'witnesses_sha256': sha(witnesses_raw), 'values': facts, 'places': places}


# -- authored data -----------------------------------------------------------------------------

def member(archive, name):
    require(name in archive.names, f'missing archive member {name}')
    raw = archive.extract(archive.names.index(name) + 1)
    return raw, {'member': name, 'sha256': sha(raw)}


def parse_script(raw, name):
    parser = runpy.run_path(str(HERE / 'extract-item-catalog.py'))
    return parser['normalize'](parser['Parser'](raw.decode('utf-8-sig'), name).parse())


def variant_classes(data):
    return {entry['VehicleData'].get('Class') for faction_key, _, _ in FACTIONS
            for entry in ((data.get(faction_key) or {}).get('Vehicle_Data') or {}).values()}


def authored(game):
    """Registry variants of the ground types, their properties and the mine ammo entries."""
    raw, registry_source = member(game, REGISTRY)
    types = parse_script(raw, REGISTRY)['VehicleTable']['Vehicle_Types']
    require(isinstance(types, dict), 'unexpected vehicle registry layout')
    registry, variants = {}, []
    for wrapper in types.values():
        data = wrapper['VehicleTypeData']
        registry_token = token(data['Type'])
        require(registry_token not in registry, 'ambiguous vehicle registry token')
        registry[registry_token] = data['Type']
    for type_name in GROUND_TYPES:
        rows = [w['VehicleTypeData'] for w in types.values() if w['VehicleTypeData']['Type'] == type_name]
        require(len(rows) == 1, f'registry lacks one {type_name} type')
        for faction_key, faction_name, faction_index in FACTIONS:
            entries = ((rows[0].get(faction_key) or {}).get('Vehicle_Data') or {})
            require(len(entries) == 1, f'expected one {type_name} variant for {faction_name}')
            data = next(iter(entries.values()))['VehicleData']
            require(data.get('Class') == WHEELED, f'{type_name} {faction_name} is not wheeled')
            properties_raw, properties_source = member(game, PROPERTIES + data['PropertiesFileName'])
            properties = parse_script(properties_raw, data['PropertiesFileName'])['GroundVehicleProperties']
            require(data.get('ModifierLevel') == 0, f'{type_name} {faction_name} is not the modifier-0 variant')
            damage = properties['DamageProperties']
            hulk, model = damage.get('DestroyedHulkPhysicsModel'), damage.get('DestroyedHulk')
            require(isinstance(hulk, str) and isinstance(model, str) and hulk and model,
                    f'{type_name} {faction_name} has no destroyed hulk')
            hulk_template = Path(model.replace('\\', '/')).stem
            require(Path(hulk.replace('\\', '/')).stem == hulk_template,
                    f'{type_name} {faction_name} hulk model and physics differ')
            variants.append({
                'type_name': type_name, 'vehicle_type': type_name.lower(), 'vehicle_type_token': token(type_name),
                'faction': faction_name, 'faction_index': faction_index, 'Class': data['Class'],
                'PropertiesFileName': data['PropertiesFileName'], 'PhysicsFileName': data['PhysicsFileName'],
                'template': Path(data['PropertiesFileName']).stem, 'properties_source': properties_source,
                'hulk_model': hulk, 'hulk_template': hulk_template,
                'wheel_half_extents': vec3(properties['WheelPhantomRadiusDimensions'], 'WheelPhantomRadiusDimensions'),
                'wheel_offset': vec3(properties['WheelPhantomOffset'], 'WheelPhantomOffset')})
    other_wheeled = sorted(data['Type'] for data in (w['VehicleTypeData'] for w in types.values())
                           if data['Type'] not in GROUND_TYPES and WHEELED in variant_classes(data))
    ammo_raw, ammo_source = member(game, AMMO)
    mines, excluded = [], []
    for key, row in parse_script(ammo_raw, AMMO)['ProjectileAmmoDataTable']['ProjectileAmmoDataList'].items():
        data = row['ProjectileAmmoData']
        if data.get('m_eAmmoPersistance') not in MINE_PERSISTENCE:
            continue
        if data.get('explosion_strategy') == EMP_EXPLOSION:
            excluded.append({'entry': key, 'id': data['id'], 'reason': 'EMP (out of scope)'})
            continue
        shape = MINE_SHAPES.get(data.get('collisionType'))
        require(shape is not None, f'unsupported mine collision shape {data.get("collisionType")}')
        body = {'kind': 'sphere', 'radius': f32(data['radius'])} if shape == 'sphere' else \
            {'kind': 'box', 'half_extents': vec3(data['boxExtents'], 'boxExtents'), 'radius': f32(data['radius'])}
        mines.append({'entry': key, 'id': data['id'], 'persistence': data['m_eAmmoPersistance'], 'shape': body})
    require(mines, 'no mine ammo entries')
    return {'registry': registry, 'registry_source': registry_source, 'variants': variants,
            'other_wheeled_types': other_wheeled, 'mines': mines, 'excluded_mines': excluded,
            'ammo_source': ammo_source}


# -- physics resources -------------------------------------------------------------------------

def physics_resources(main, wanted):
    """Every copy of each wanted physics resource in the main archive overlay."""
    found, unreadable = {name: [] for name in wanted}, []
    for index, name in enumerate(main.names):
        if not name.endswith('.zrb'):
            continue
        raw = main.extract(index + 1)
        try:
            records = zrb_records.parse(raw, retail13_compat=True)['records']
        except ValueError:
            unreadable.append(name)
            continue
        for record in records:
            if record['class_token'] == PHYSICS_CLASS and record['name_token'] in found:
                found[record['name_token']].append((name, raw, record))
    return found, unreadable


def pack_points(raw, pack, path):
    geometry = parse_packfile(raw[pack['offset']:pack['offset'] + pack['bytes']])
    require(not geometry['unsupported'] and not geometry['primitives'] and geometry['meshes'],
            f'unsupported physics pack content in {path}')
    for mesh in geometry['meshes']:
        require(mesh['source_shape_scaling_xyz'] == [1, 1, 1] and mesh['extrusion_xyz'] == [0, 0, 0]
                and mesh['collision_margin'] == 0, f'scaled, extruded or margined mesh in {path}')
    return [[f32(v) for v in point] for mesh in geometry['meshes'] for point in mesh['vertices_xyz']]


def hull(path, copies):
    """The convex input points of one physics resource and where they came from.

    A resource can be stored in several blocks of the overlay; every copy must yield the same
    points (their pack bytes may differ elsewhere). The first copy in archive order is cited.
    """
    resource_token = f'{token(path):08x}'
    require(copies, f'physics resource {path} ({resource_token}) is not in the main archive')
    selected = []
    for name, raw, record in copies:
        require(record.get('physics_resource_type') == 0, f'unsupported physics resource type for {path}')
        packs = [pack for pack in record['packfiles'] if pack['collision_tag'] in CHASSIS_TAGS]
        require(len(packs) == 1, f'expected one collision tag 0/9 pack in {path}')
        pack = packs[0]
        require(pack['parent_token'] == '00000000', f'parented physics pack in {path}')
        selected.append((name, raw, record, pack, pack_points(raw, pack, path)))
    name, raw, record, pack, points = selected[0]
    require(all(row[4] == points and row[3]['collision_tag'] == pack['collision_tag'] for row in selected),
            f'copies of {path} differ')
    require(4 <= len(points) <= 16384, f'hull point count out of range for {path}')
    source = {'resource_path': path, 'resource_token': resource_token, 'archive_member': name,
              'member_sha256': sha(raw), 'packfile_sha256': pack['sha256'], 'collision_tag': pack['collision_tag'],
              'pack_count': len(record['packfiles']), 'vertex_count': len(points),
              'copies': [{'archive_member': row[0], 'packfile_sha256': row[3]['sha256']} for row in selected]}
    return points, source


# -- projection ------------------------------------------------------------------------------

def project(engine, data, main):
    """(bodies, sources) documents from re-read engine facts, authored data and the main archive."""
    values = engine['values']
    character, ground = values['bodies_character'], values['bodies_ground']
    hulk_layer, mine_layer = values['bodies_hulk']['layer'], values['bodies_mine']['layer_character']
    alias = values['bodies_vehicle_alias']
    truck_token = alias['truck_token_high'] << 16 | alias['truck_token_low']
    alias_token = alias['alias_token_high'] << 16 | alias['alias_token_low']
    require(data['registry'].get(truck_token) == 'Truck', 'engine Truck token is not the registry Truck')
    require(alias_token not in data['registry'], 'engine old vehicle type alias is a registry token')
    paths = {}
    for variant in data['variants']:
        for path in (variant['PhysicsFileName'], variant['hulk_model']):
            paths[f'{token(path):08x}'] = path
    found, unreadable = physics_resources(main['archive'], paths)
    templates = [{'id': 'character', 'kind': 'character', 'roots': [{
        'id': 'capsule', 'layer': character['layer'], 'dead_layer': character['dead_layer'],
        'translation': [0, 0, 0], 'rotation': 'identity',
        'shape': {'kind': 'capsule', 'a': [0, character['capsule_top_y'], 0], 'b': [0, character['capsule_bottom_y'], 0],
                  'radius': character['capsule_radius']}}]}]
    hulks, bindings, rows, ids = {}, [], [], {'character'}
    for variant in data['variants']:
        template, hulk_template = variant['template'], variant['hulk_template']
        require(template not in ids, f'duplicate template {template}')
        ids.add(template)
        chassis_points, chassis_source = hull(variant['PhysicsFileName'], found[f'{token(variant["PhysicsFileName"]):08x}'])
        hulk_points, hulk_source = hull(variant['hulk_model'], found[f'{token(variant["hulk_model"]):08x}'])
        templates.append({'id': template, 'kind': 'ground_vehicle', 'roots': [
            {'id': 'chassis', 'layer': ground['chassis_layer'], 'translation': [0, 0, 0], 'rotation': 'entity',
             'shape': {'kind': 'hull', 'vertices': chassis_points, 'radius': ground['hull_radius']}},
            {'id': 'wheel', 'layer': ground['wheel_layer'], 'translation': variant['wheel_offset'], 'rotation': 'entity',
             'shape': {'kind': 'box', 'half_extents': variant['wheel_half_extents'], 'radius': ground['wheel_radius']}}]})
        hulk_body = {'id': hulk_template, 'kind': 'ground_vehicle', 'roots': [
            {'id': 'hulk', 'layer': hulk_layer, 'translation': [0, 0, 0], 'rotation': 'entity',
             'shape': {'kind': 'hull', 'vertices': hulk_points, 'radius': ground['hull_radius']}}]}
        require(hulks.setdefault(hulk_template, hulk_body) == hulk_body, f'different hulks named {hulk_template}')
        tokens = [variant['vehicle_type_token']] + ([alias_token] if variant['type_name'] == 'Truck' else [])
        for vehicle_token in tokens:
            bindings.append({'vehicle_type_token': vehicle_token, 'faction': variant['faction_index'], 'template': template,
                             'hulk_template': hulk_template})
        row = {key: variant[key] for key in ('vehicle_type', 'type_name', 'faction', 'faction_index', 'Class',
                                             'PropertiesFileName', 'PhysicsFileName', 'properties_source')}
        row.update(vehicle_type_token=f'{variant["vehicle_type_token"]:08x}', template=template,
                   hulk_template=hulk_template,
                   wheel_box={'core_half_extents_xyz': variant['wheel_half_extents'],
                              'local_translation_xyz': variant['wheel_offset']},
                   physics={'chassis': chassis_source, 'hulk': dict(hulk_source)})
        rows.append(row)
    require(not ids & set(hulks), 'a hulk template repeats an operational template')
    ids.update(hulks)
    for mine in data['mines']:
        require(mine['id'] not in ids, f'duplicate template {mine["id"]}')
        ids.add(mine['id'])
        templates.append({'id': mine['id'], 'kind': 'mine', 'roots': [{
            'id': 'body', 'layer': mine_layer, 'translation': [0, 0, 0], 'rotation': 'entity', 'shape': mine['shape']}]})
    templates += hulks.values()
    sources = {
        'format': SOURCES_FORMAT, 'schema_version': 1, 'source_set': source_sets.V212, 'application_id': 20231,
        'sources': {'engine': {'sha256': engine['engine_sha256']},
                    'native_witnesses': {'sha256': engine['witnesses_sha256']},
                    'game_archive': {'sha256': data['game_archive_sha256']},
                    'main_archive': {'sha256': main['sha256']},
                    'vehicle_registry': data['registry_source'], 'projectile_ammo': data['ammo_source']},
        'engine': {'values': values, 'places': engine['places']},
        'vehicle_type_alias': {'input': f'{alias_token:08x}', 'output': f'{truck_token:08x}'},
        'vehicles': rows,
        'mines': data['mines'],
        'excluded_mines': data['excluded_mines'],
        'unprojected_wheeled_types': data['other_wheeled_types'],
        'unreadable_main_archive_members': unreadable,
        'rules': {'factions': {name: index for _, name, index in FACTIONS},
                  'physics_pack': 'the one pack whose collision tag is 0 or 9; every copy yields the same points',
                  'hull_points': 'every stored-mesh vertex of the pack, in mesh order, as float32',
                  'mines': 'projectile ammo whose persistence is ' + ' or '.join(MINE_PERSISTENCE)
                           + ', except EMP (explosion strategy ' + EMP_EXPLOSION + ')'},
    }
    sources_raw = encode(sources)
    bodies = {'format': FORMAT, 'schema_version': 1,
              'source': {'native_binding_sha256': engine['witnesses_sha256'], 'shape_data_sha256': sha(sources_raw)},
              'runtime_bindings': {'character_template': 'character', 'vehicles': bindings},
              'templates': templates}
    return encode(bodies), sources_raw


def read(path):
    with path.open('rb') as stream:
        raw = stream.read(LIMIT + 1)
    require(len(raw) <= LIMIT, f'input exceeds bound: {path}')
    return raw


def check_main(raw):
    digest = sha(raw)
    if digest == source_sets.identity(source_sets.V212, 'disc_main_archive'):
        raise ValueError('main_archive: input is the disc main archive (byte-identical to the retail-v1.0 main '
                         'archive), not the retail-v2.12 main_archive overlay')
    return source_sets.check(source_sets.V212, 'main_archive', raw)


def produce(engine_path, witnesses_path, game_path, main_path):
    engine = engine_facts(read(engine_path), read(witnesses_path))
    game_raw = read(game_path)
    game_sha = source_sets.check(source_sets.V212, 'game_archive', game_raw)
    data = authored(Psarc(game_raw))
    data['game_archive_sha256'] = game_sha
    main_raw = read(main_path)
    main = {'sha256': check_main(main_raw), 'archive': Psarc(main_raw)}
    return project(engine, data, main)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    source_sets.add_argument(parser)
    parser.add_argument('--elf', type=Path, required=True, help='the 2.12 retail engine')
    parser.add_argument('--native-witnesses', type=Path, required=True,
                        help='project-retail-native-witnesses.py output with the bodies_* sections')
    parser.add_argument('--game-archive', type=Path, required=True, help='2.12 source-set role game_archive')
    parser.add_argument('--main-archive', type=Path, required=True, help='2.12 source-set role main_archive')
    parser.add_argument('--output', type=Path, required=True, help='the mag_dynamic_bodies catalog')
    parser.add_argument('--sources-output', type=Path, required=True,
                        help='the companion source document (source.shape_data_sha256)')
    parser.add_argument('--check', action='store_true', help='compare with the existing outputs instead')
    args = parser.parse_args()
    try:
        require(args.source_set == source_sets.V212,
                f'dynamic bodies are projected from the {source_sets.V212} source set only; '
                f'there is no {args.source_set} projector')
        inputs = {path.resolve() for path in (args.elf, args.native_witnesses, args.game_archive, args.main_archive)}
        outputs = [args.output, args.sources_output]
        require(len({path.resolve() for path in outputs}) == 2 and not inputs & {p.resolve() for p in outputs},
                'input_output_collision')
        payloads = produce(args.elf, args.native_witnesses, args.game_archive, args.main_archive)
        for path, payload in zip(outputs, payloads, strict=True):
            if args.check:
                require(path.read_bytes() == payload, f'dynamic body projection differs: {path}')
            else:
                with path.open('xb') as stream:
                    stream.write(payload)
    except (OSError, ValueError, KeyError) as error:
        parser.exit(1, f'{parser.prog}: {error}\n')
    print(json.dumps({'projected': True, 'check': args.check, 'sha256': sha(payloads[0]),
                      'sources_sha256': sha(payloads[1])}))


if __name__ == '__main__':
    main()
