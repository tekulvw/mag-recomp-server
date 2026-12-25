#!/usr/bin/env python3
"""Project original operational Ground chassis bounds for hospital rocket area selection."""
import argparse
import json
import math
from pathlib import Path
import runpy
import struct
import sys
import zlib


HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import v212_hit_areas  # noqa: E402
HOSPITAL = runpy.run_path(str(HERE / 'project-retail-hospital-turrets.py'))
NATIVE = HOSPITAL['NATIVE']
sha, encode, require = (HOSPITAL[name] for name in ('sha', 'encode', 'require'))
RETAIL_MAIN_SHA256 = HOSPITAL['MAIN_ARCHIVE_SHA256']
ROLE = {'apc': 3, 'truck': 7}


def source_token(role):
    return zlib.crc32(role.encode('ascii'))


def f32(value):
    return struct.unpack('>f', struct.pack('>f', value))[0]


def thresholds(center_z, half_extent_z):
    require(math.isfinite(center_z) and abs(center_z) <= 1000
            and math.isfinite(half_extent_z) and 0 < half_extent_z <= 1000,
            'invalid original cached chassis bounds')
    inflated = f32(half_extent_z + f32(.01))
    lo, hi = f32(center_z - inflated), f32(center_z + inflated)
    model_center = f32(f32(lo + hi) * .5)
    model_radius = f32(f32(hi - lo) * .5)
    coefficient = f32(.33)
    return (f32(f32(model_center - model_radius) * coefficient),
            f32(f32(model_center + model_radius) * coefficient))


def select_variants(source_rows, bindings, *, roles=ROLE):
    tokens = {source_token(role): role for role in roles}
    source_by_template = {}
    for row in source_rows:
        if row['vehicle_type'] not in roles:
            continue
        template = Path(row['PropertiesFileName']).stem
        require(template and template not in source_by_template, 'duplicate Ground chassis source')
        source_by_template[template] = row
    result = {}
    projected = set()
    for binding in bindings:
        role = tokens.get(binding['vehicle_type_token'])
        if role is None:
            continue
        key = (roles[role], binding['faction'])
        template = binding['template']
        source = source_by_template.get(template)
        require(key not in result and template not in projected and source is not None
                and source['vehicle_type'] == role, 'duplicate or mismatched Ground chassis binding')
        projected.add(template)
        result[key] = (key[0], binding, source)
    require(set(result) == {(kind, faction) for kind in roles.values() for faction in range(3)}
            and set(source_by_template) == projected, 'incomplete Ground rocket chassis inventory')
    return [result[key] for key in sorted(result)]


def verify_source_projection(raw, dynamic):
    require(dynamic['source']['shape_data_sha256'] == sha(raw),
            'Ground catalog uses a different source projection')


def ground_chassis_entry(entries, expected_sha):
    selected = [entry for entry in entries if entry['collision_tag'] in (0, 9)]
    require(len(selected) == 1 and selected[0]['sha256'] == expected_sha,
            'unqualified original Ground chassis selection')
    return selected[0]


def read_chassis(archive, source, *, select_operational=False):
    sys.path.insert(0, str(HERE.parents[1] / 'tools/collision'))
    from packfile import parse_packfile
    from zrb_records import parse

    member = source['archive_member']
    raw = archive.read(member) if isinstance(archive, main_archive_reader) else HOSPITAL['archive_member'](archive, member)
    require(sha(raw) == source['member_sha256'], f'Ground original member mismatch: {member}')
    rows = [record for record in parse(raw, retail13_compat=True)['records']
            if record['class_token'] == '2a8bdf5a'
            and record['name_token'] == source['resource_token']]
    require(len(rows) == 1 and rows[0]['physics_resource_type'] == 0,
            'expected one original Ground chassis resource')
    entries = rows[0]['packfiles']
    if select_operational:
        entry = ground_chassis_entry(entries, source['packfile_sha256'])
    else:
        require(len(entries) == 1, 'expected one original Ground chassis pack')
        entry = entries[0]
    offset = entry['offset']
    pack = raw[offset:offset + entry['bytes']]
    require(sha(pack) == entry['sha256'] == source['packfile_sha256'],
            'Ground original pack mismatch')
    mesh = parse_packfile(pack)
    classes = mesh['shape_class_coverage']
    require(not mesh['unsupported'] and not mesh['primitives']
            and classes.get('hkpMoppBvTreeShape') == 1
            and classes.get('hkpStorageExtendedMeshShape') == 1,
            'unqualified original Ground chassis shape')
    shape, = [row for row in mesh['source_objects'] if row['class'] == 'hkpStorageExtendedMeshShape']
    section, _, fixup_start, fixup_end, *_ = struct.unpack_from('>7I', pack, 64 + 48 * 2 + 20)
    fixups = [struct.unpack_from('>III', pack, section + i)
              for i in range(fixup_start, fixup_end - 11, 12)]
    require((0x34, 2, shape['offset']) in fixups, 'Ground MOPP shape join mismatch')
    address = section + shape['offset']
    half = struct.unpack_from('>3f', pack, address + 0x90)
    center = struct.unpack_from('>3f', pack, address + 0xa0)
    points = [vertex for part in mesh['meshes'] for vertex in part['vertices_xyz']]
    for axis in range(3):
        lo, hi = min(p[axis] for p in points), max(p[axis] for p in points)
        require(abs(center[axis] - f32((lo + hi) * .5)) < 1e-6
                and abs(half[axis] - f32((hi - lo) * .5)) < 1e-6,
                'original Ground cached bounds differ from observed shape')
    return {'member': member, 'member_sha256': sha(raw),
            'packfile_offset': offset, 'packfile_sha256': sha(pack),
            'cached_shape_center_xyz': center, 'cached_shape_half_extents_xyz': half}


def native_witness(elf):
    ranges = {'classifier': (0x870a74, 0x870ce8), 'model_bounds': (0x87a9c4, 0x87aad0),
              'mopp_get_aabb': (0x1330008, 0x133004c), 'extended_mesh_get_aabb': (0x1329fe8, 0x132a0a0)}
    require(elf.read(0x16778e0, 4)[0] == struct.pack('>f', .33)
            and elf.read(0x1b525b0, 4)[0] == struct.pack('>f', .01),
            'Ground bounds/classification source constants changed')
    return {name: {'start': hex(start), 'end_exclusive': hex(end),
                   'sha256': sha(elf.read(start, end - start)[0])}
            for name, (start, end) in ranges.items()}


def project(args):
    import json

    elf = NATIVE['Elf'](args.elf, 'retail')
    main_raw = args.main_archive.read_bytes()
    source_raw = args.vehicle_sources.read_bytes()
    dynamic_raw = args.dynamic_catalog.read_bytes()
    policy_raw = args.ground_damage_policy.read_bytes()
    sources = json.loads(source_raw)
    dynamic = json.loads(dynamic_raw)
    verify_source_projection(source_raw, dynamic)
    require(sha(main_raw) == sources['sources']['main_archive']['sha256'] == RETAIL_MAIN_SHA256,
            'Ground original main archive mismatch')
    archive = NATIVE['Psarc'](main_raw)
    policy_rows = json.loads(policy_raw)['profiles']
    source = {'retail_elf_sha256': HOSPITAL['RETAIL_ELF_SHA256'],
              'retail_main_sha256': sha(main_raw), 'dynamic_catalog_sha256': sha(dynamic_raw),
              'ground_damage_policy_sha256': sha(policy_raw)}
    proof = {'schema': 'mag_domination_hospital_rocket_ground_proof_v1', 'source': dict(source),
             'vehicle_sources_sha256': sha(source_raw), 'original_spans': native_witness(elf),
             'variants': []}
    variants = []
    for spawn_type, binding, source_vehicle in select_variants(
            sources['vehicles'], dynamic['runtime_bindings']['vehicles']):
        require(sum((row['vehicle_type_token'], row['faction'])
                    == (binding['vehicle_type_token'], binding['faction']) for row in policy_rows) == 1,
                'Ground damage policy does not bind the chassis variant')
        chassis = read_chassis(archive, source_vehicle['physics']['chassis'])
        rear, front = thresholds(chassis['cached_shape_center_xyz'][2],
                                 chassis['cached_shape_half_extents_xyz'][2])
        variant = {**binding, 'spawn_type': spawn_type, 'packfile_sha256': chassis['packfile_sha256'],
                   'rear_threshold_z': rear, 'front_threshold_z': front}
        variants.append(variant)
        proof['variants'].append({'binding': variant, 'chassis': chassis})
    proof_raw = encode(proof)
    return encode({'schema': 'mag_domination_hospital_rocket_ground_v1',
                   'source': {**source, 'bounds_proof_sha256': sha(proof_raw)},
                   'variants': variants}), proof_raw


# --- retail 2.12 --------------------------------------------------------------------------------
# The 2.12 chassis of every vehicle an area rule classifies: the Ground roles of the census-free
# 2.12 ground vehicle sources (project-retail-v212-ground-sources.py authored), and the Helo and
# DefensiveEmplacement registry variants. Each chassis is the variant's PhysicsFileName resource in
# its own render model's main-archive member.
BOUNDS_KINDS = {'bounds_inflation': 'toc_f32', 'ground_classifier': 'code', 'mopp_get_aabb': 'code',
                'extended_mesh_get_aabb': 'code'}
GROUND_ROLES = {3: 'APC', 7: 'Truck', 9: 'Escort'}
REGISTRY_ROLES = ('Helo', 'DefensiveEmplacement')
THRESHOLDS_BLOCKED = (
    'The v1.0 classifier scaled the cached chassis extent by one vector constant (0.33). The matched 2.12 '
    'classifier is restructured and splats two vector constants into the same multiply-compare shape, so '
    'neither is the v1.0 coefficient by alignment; rear/front thresholds are not projected for 2.12 until '
    'the 2.12 classification is specified.')
V212_BOUNDS_FORMAT = 'mag_v212_vehicle_chassis_bounds'


def chassis_record(read_main, member, physics_file):
    """The variant's chassis in its own member: one physics record, one operational (tag 0/9) pack."""
    sys.path.insert(0, str(HERE.parents[1] / 'tools/collision'))
    from zrb_records import parse

    raw = read_main(member)
    token = f'{zlib.crc32(physics_file.lower().replace(chr(92), "/").encode("ascii")):08x}'
    rows = [row for row in parse(raw, retail13_compat=True)['records']
            if row['class_token'] == '2a8bdf5a' and row['name_token'] == token]
    require(len(rows) == 1, f'expected one 2.12 chassis {physics_file} in {member}')
    packs = [entry for entry in rows[0]['packfiles'] if entry['collision_tag'] in (0, 9)]
    require(len(packs) == 1, f'expected one operational 2.12 chassis pack for {physics_file}')
    return {'archive_member': member, 'member_sha256': sha(raw), 'resource_token': token,
            'packfile_sha256': packs[0]['sha256']}


def v212_hit_area_rule(witnesses_raw, engine_raw, read_game, image=None):
    """The 2.12 hit-area rule: the `w4areas_classifier` witnesses and the authored area table."""
    native = HOSPITAL['native_values'](witnesses_raw, engine_raw, v212_hit_areas.CLASSIFIER_SECTION,
                                       v212_hit_areas.CLASSIFIER_KINDS, image)
    raw = read_game(v212_hit_areas.COLLISION_INFO)
    hit_rule = v212_hit_areas.rule(native, raw)
    return hit_rule, {'values': native['values'], 'places': native['places'],
                      'collision_info_sha256': sha(raw)}


def project_v212_chassis(sources_raw, game_raw, main_raw, engine_raw, witnesses_raw, hit_areas=False):
    """Chassis bounds of the 2.12 Ground, Helo and hospital variants.

    With `hit_areas`, also the 2.12 hit-area rule and each variant's hit areas (box, z thresholds
    and areas; `v212_hit_areas`); without, the rear/front thresholds stay unprojected.
    """
    V212 = HOSPITAL['V212']
    sources = json.loads(sources_raw)
    HOSPITAL['refuse_v1'](sources_raw, '2.12 ground vehicle sources')
    require(sources.get('format') == 'mag_v212_ground_vehicle_sources' and sources.get('source_set') == V212
            and sources['game_archive_sha256'] == HOSPITAL['V212_GAME_ARCHIVE_SHA256']
            and sources['main_archive_sha256'] == HOSPITAL['V212_MAIN_ARCHIVE_SHA256'],
            'expected the 2.12 ground vehicle sources')
    read_game, read_main, main_archive = HOSPITAL['open_v212_archives'](game_raw, main_raw)
    image = HOSPITAL['native_matcher'].Image(engine_raw)
    native = HOSPITAL['native_values'](witnesses_raw, engine_raw, 'hosp_vehicle_bounds', BOUNDS_KINDS, image)
    MAP = HOSPITAL['MAP']
    registry_raw = read_game(MAP['VEHICLES_MEMBER'])
    require(sha(registry_raw) == sources['registry_sha256'], 'ground sources name a different 2.12 registry')
    registry = MAP['vehicle_registry'](MAP['parse_zpr'](registry_raw.decode()))
    rows = []
    for key, variant in sorted(sources['variants'].items()):
        role = variant['type']
        if role not in GROUND_ROLES:
            continue
        require(variant['registered_type'] == GROUND_ROLES[role], f'ground source {key} has a different type')
        rows.append(('ground', role, variant['registered_type'], variant['faction'], variant['vehicle_type_token'],
                     Path(variant['properties_member']).stem, variant['body']['member'], variant['physics_file']))
    locate = HOSPITAL['body_locator'](main_archive)
    for name in REGISTRY_ROLES:
        type_token = HOSPITAL['name_token'](name)
        for variant in registry[f'0x{type_token:08x}']['variants']:
            if variant['ModifierLevel'] != '0':
                continue
            member, _ = locate(HOSPITAL['name_token'](variant['ModelFileName']))
            rows.append((name.lower(), None, name, HOSPITAL['FACTIONS'].index(variant['faction']), type_token,
                         Path(variant['PropertiesFileName']).stem, member, variant['PhysicsFileName']))
    inflation = native['values']['bounds_inflation']
    variants = []
    for kind, role, registered, faction, type_token, template, member, physics in rows:
        source = chassis_record(read_main, member, physics)
        chassis = read_chassis(main_archive_reader(read_main), source, select_operational=True)
        variants.append({'kind': kind, 'spawn_type': role, 'registered_type': registered, 'faction': faction,
                         'vehicle_type_token': type_token, 'template': template, 'physics_file': physics,
                         'resource_token': source['resource_token'], **chassis})
    counts = {kind: sum(row['kind'] == kind for row in variants) for kind in ('ground', 'helo', 'defensiveemplacement')}
    require(counts == {'ground': 9, 'helo': 3, 'defensiveemplacement': 3}, f'incomplete 2.12 chassis inventory {counts}')
    document = {'format': V212_BOUNDS_FORMAT, 'schema_version': 1, 'source_set': V212,
                'sources': {'retail_elf_sha256': native['retail_elf_sha256'],
                            'retail_game_sha256': HOSPITAL['V212_GAME_ARCHIVE_SHA256'],
                            'retail_main_sha256': HOSPITAL['V212_MAIN_ARCHIVE_SHA256'],
                            'ground_sources_sha256': sha(sources_raw), 'vehicle_registry_sha256': sha(registry_raw),
                            'native_witnesses_sha256': native['native_witnesses_sha256']},
                'bounds_inflation': inflation, 'native': {key: native[key] for key in ('values', 'places')},
                'thresholds': None, 'thresholds_blocked': THRESHOLDS_BLOCKED, 'variants': variants}
    if hit_areas:
        hit_rule, classifier = v212_hit_area_rule(witnesses_raw, engine_raw, read_game, image)
        for row in variants:
            row['hit_areas'] = v212_hit_areas.variant_areas(
                row['kind'], row['cached_shape_center_xyz'], row['cached_shape_half_extents_xyz'], inflation, hit_rule)
        del document['thresholds'], document['thresholds_blocked']
        document.update(schema_version=2, hit_area_rule=hit_rule, classifier=classifier)
    HOSPITAL['refuse_v1'](encode(document), '2.12 chassis bounds')
    return document


V212_BOUNDS_KINDS = ('ground', 'helo', 'defensiveemplacement')


def v212_bounds_rows(bounds_raw, engine_raw, game_raw, witnesses_raw, kind):
    """Re-derive a 2.12 chassis bounds document's hit areas and return its rows of one kind.

    The document must carry hit areas (`--hit-areas`); the rule is rebuilt from the given witnesses
    and game archive and every row's areas recomputed from its own cached bounds, so a consumer
    depends only on 2.12 inputs it can name.
    """
    document = json.loads(bounds_raw)
    HOSPITAL['refuse_v1'](bounds_raw, '2.12 chassis bounds')
    require(document.get('format') == V212_BOUNDS_FORMAT and document.get('schema_version') == 2
            and document.get('source_set') == HOSPITAL['V212'] and 'hit_area_rule' in document,
            'expected 2.12 chassis bounds with hit areas (--hit-areas)')
    engine = HOSPITAL['source_sets'].check(HOSPITAL['V212'], 'engine', engine_raw)
    HOSPITAL['source_sets'].check(HOSPITAL['V212'], 'game_archive', game_raw)
    sources = document['sources']
    require(sources['retail_elf_sha256'] == engine and sources['retail_game_sha256'] == sha(game_raw)
            and sources['retail_main_sha256'] == HOSPITAL['V212_MAIN_ARCHIVE_SHA256']
            and sources['native_witnesses_sha256'] == sha(witnesses_raw),
            'chassis bounds name other 2.12 inputs')
    archive = NATIVE['Psarc'](game_raw)
    hit_rule, classifier = v212_hit_area_rule(witnesses_raw, engine_raw,
                                              lambda name: HOSPITAL['archive_member'](archive, name))
    require(hit_rule == document['hit_area_rule'] and classifier == document['classifier'],
            'chassis bounds hit-area rule differs from the 2.12 witnesses')
    rows = [row for row in document['variants'] if row['kind'] == kind]
    for row in rows:
        require(row['hit_areas'] == v212_hit_areas.variant_areas(
            row['kind'], row['cached_shape_center_xyz'], row['cached_shape_half_extents_xyz'],
            document['bounds_inflation'], hit_rule), f"chassis bounds hit areas differ: {row['template']}")
    require(len(rows) == {'ground': 9, 'helo': 3, 'defensiveemplacement': 3}[kind] and
            sorted(row['faction'] for row in rows) == sorted(list(range(3)) * (len(rows) // 3)),
            f'incomplete 2.12 {kind} chassis bounds')
    return document, rows, hit_rule


class main_archive_reader:
    """The archive interface read_chassis expects, over a member reader."""

    def __init__(self, read):
        self.read = read


def refuse_v212_thresholds(argv, what):
    """Refuse a 2.12 run of a projector that needs the rear/front thresholds."""
    pre = argparse.ArgumentParser(add_help=False)
    pre.add_argument('--source-set')
    known, _ = pre.parse_known_args(argv)
    if known.source_set == HOSPITAL['V212']:
        raise ValueError(f'{what}: no confident 2.12 counterpart for the area classification coefficient. '
                         + THRESHOLDS_BLOCKED)


V212_CHASSIS_INPUTS = ('ground-sources', 'game-archive', 'main-archive', 'elf', 'native-witnesses')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    HOSPITAL['source_sets'].add_argument(parser)
    for name in ('elf', 'main-archive', 'vehicle-sources', 'dynamic-catalog', 'ground-damage-policy',
                 'output', 'proof-output', 'ground-sources', 'game-archive', 'native-witnesses'):
        parser.add_argument('--' + name, type=Path)
    parser.add_argument('--check', action='store_true')
    parser.add_argument('--hit-areas', action='store_true',
                        help='retail-v2.12: also project the 2.12 hit-area rule and each variant\'s hit areas '
                             '(needs the w4areas_classifier witness section)')
    args = parser.parse_args()
    if args.source_set == HOSPITAL['V212']:
        # 2.12: write the chassis bounds of every classified variant; the rear/front thresholds
        # are refused until the 2.12 classification is specified.
        inputs = [getattr(args, name.replace('-', '_')) for name in V212_CHASSIS_INPUTS]
        if None in inputs or args.output is None or args.vehicle_sources or args.dynamic_catalog \
                or args.ground_damage_policy or args.proof_output:
            parser.error('retail-v2.12 takes --' + ', --'.join(V212_CHASSIS_INPUTS) + ' and --output (chassis bounds)')
        try:
            HOSPITAL['output_paths'](inputs, [args.output])
            document = project_v212_chassis(*(path.read_bytes() for path in inputs), hit_areas=args.hit_areas)
            HOSPITAL['write_outputs'](inputs, [(args.output, encode(document))], check=args.check)
        except (KeyError, TypeError, ValueError, OSError) as error:
            parser.exit(1, f'{parser.prog}: {error}\n')
        print(f"Verified {len(document['variants'])} retail 2.12 chassis bounds; "
              + ('hit areas projected' if args.hit_areas else 'thresholds not projected'))
        return
    if args.hit_areas:
        parser.error('--hit-areas is a retail-v2.12 option')
    if None in (args.elf, args.main_archive, args.vehicle_sources, args.dynamic_catalog, args.ground_damage_policy,
                args.output, args.proof_output) or args.ground_sources or args.game_archive or args.native_witnesses:
        parser.error('retail-v1.0 takes --elf, --main-archive, --vehicle-sources, --dynamic-catalog, '
                     '--ground-damage-policy, --output and --proof-output')
    HOSPITAL['output_paths'](
        [args.elf, args.main_archive, args.vehicle_sources, args.dynamic_catalog, args.ground_damage_policy],
        [args.output, args.proof_output],
    )
    for path, raw in zip((args.output, args.proof_output), project(args), strict=True):
        if args.check:
            require(path.read_bytes() == raw, f'Ground rocket projection differs: {path}')
        else:
            with path.open('xb') as output:
                output.write(raw)


if __name__ == '__main__':
    main()
