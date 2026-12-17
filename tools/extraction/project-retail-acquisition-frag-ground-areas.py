#!/usr/bin/env python3
"""Project source-bound Ground frag damage areas for Acquisition and Domination."""
import argparse
import json
from pathlib import Path
import runpy
import sys


HERE = Path(__file__).resolve().parent
GROUND = runpy.run_path(str(HERE / 'project-retail-hospital-rocket-ground-bounds.py'))
HOSPITAL = GROUND['HOSPITAL']
NATIVE = GROUND['NATIVE']
encode, sha, require = (GROUND[name] for name in ('encode', 'sha', 'require'))
MODES = {
    'acquisition': {'apc': 3, 'truck': 7, 'escort': 9},
    'domination': {'apc': 3, 'truck': 7},
}
WHEEL_WITNESSES = {
    'damage_pair_walks_both_roots',
    'damage_vehicle_resolution_flag_zero',
    'debris_query_layer_and_registration',
    'operational_wheel_separate_add_to_world',
    'vehicle_shape_userdata_fallback',
    'wheel_box_userdata_and_phantom_creation',
    'wheel_packed_identity_layer_and_allocation',
}


def select_variants(sources, bindings, *, mode='acquisition'):
    return GROUND['select_variants'](sources, bindings, roles=MODES[mode])


def bind_overlap(elf, wheel, source_raw, dynamic_raw, mode):
    require(wheel['schema'] == f'retail_{mode}_frag_wheel_overlap_proof_v1'
            and wheel['retail_elf_sha256'] == HOSPITAL['RETAIL_ELF_SHA256']
            and wheel['vehicle_source_sha256'] == sha(source_raw)
            and wheel['dynamic_catalog_sha256'] == sha(dynamic_raw)
            and WHEEL_WITNESSES <= wheel['original_spans'].keys(),
            'Frag wheel overlap source mismatch')
    for name, span in wheel['original_spans'].items():
        start, end = (int(span[key], 16) for key in ('start', 'end_exclusive'))
        require(0 < end - start <= 64 * 1024
                and sha(elf.read(start, end - start)[0]) == span['sha256'],
                f'Frag wheel overlap span changed: {name}')
    rows = wheel['variants']
    result = {(row['spawn_type'], row['faction']): row for row in rows}
    expected = {(role, faction) for role in MODES[mode].values() for faction in range(3)}
    require(len(rows) == len(result) and result.keys() == expected,
            'incomplete original Ground overlap proof')
    return result


def project(args):
    elf = NATIVE['Elf'](args.elf, 'retail')
    main_raw = args.main_archive.read_bytes()
    source_raw = args.vehicle_sources.read_bytes()
    dynamic_raw = args.dynamic_catalog.read_bytes()
    wheel_raw = args.wheel_overlap_proof.read_bytes()
    sources, dynamic, wheel = map(json.loads, (source_raw, dynamic_raw, wheel_raw))
    GROUND['verify_source_projection'](source_raw, dynamic)
    overlap = bind_overlap(elf, wheel, source_raw, dynamic_raw, args.mode)
    require(sha(main_raw) == sources['sources']['main_archive']['sha256'] == HOSPITAL['MAIN_ARCHIVE_SHA256'],
            'Frag original main archive mismatch')
    archive = NATIVE['Psarc'](main_raw)
    source = {'retail_elf_sha256': HOSPITAL['RETAIL_ELF_SHA256'],
              'retail_main_sha256': sha(main_raw), 'dynamic_catalog_sha256': sha(dynamic_raw),
              'wheel_overlap_proof_sha256': sha(wheel_raw)}
    templates = HOSPITAL['indexed'](dynamic['templates'], 'id')
    variants, chassis_proof = [], []
    selected = select_variants(sources['vehicles'], dynamic['runtime_bindings']['vehicles'], mode=args.mode)
    for role, binding, original in selected:
        faction, name = binding['faction'], binding['template']
        chassis = GROUND['read_chassis'](archive, original['physics']['chassis'], select_operational=True)
        confirmed = overlap[role, faction]
        require(confirmed['vehicle_type_token'] == binding['vehicle_type_token']
                and confirmed['template'] == name
                and confirmed['chassis_packfile_sha256'] == chassis['packfile_sha256']
                and confirmed['roots'] == ['chassis', 'wheel'], 'Ground variant overlap proof mismatch')
        roots = templates[name]['roots']
        require(templates[name]['kind'] == 'ground_vehicle'
                and [(r['id'], r['layer'], r['shape']['kind']) for r in roots]
                == [('chassis', 22, 'hull'), ('wheel', 22, 'box')], 'Ground overlap topology mismatch')
        rear, front = GROUND['thresholds'](chassis['cached_shape_center_xyz'][2],
                                           chassis['cached_shape_half_extents_xyz'][2])
        variant = {**binding, 'spawn_type': role, 'packfile_sha256': chassis['packfile_sha256'],
                   'rear_threshold_z': rear, 'front_threshold_z': front,
                   'chassis_root': 'chassis', 'wheel_root': 'wheel'}
        variants.append(variant)
        chassis_proof.append({'binding': variant, 'chassis': chassis})
    proof = encode({'schema': f'mag_{args.mode}_frag_ground_area_proof_v1', 'source': source,
                    'vehicle_sources_sha256': sha(source_raw), 'original_spans': GROUND['native_witness'](elf),
                    'variants': chassis_proof})
    return encode({'schema': f'mag_{args.mode}_frag_ground_areas_v1',
                   'source': {**source, 'bounds_proof_sha256': sha(proof)}, 'variants': variants}), proof


# --- retail 2.12 --------------------------------------------------------------------------------
# Each Ground row of the 2.12 chassis bounds document (the mode's spawn roles) is bound to its 2.12
# dynamic body template: the template's runtime binding (faction, type token), its two roots
# (`chassis` hull and `wheel` box on the witnessed 2.12 vehicle layer) and the chassis pack its
# body sources name. The overlap roots document (`--proof-output`) replaces the v1.0 wheel overlap
# proof: the 2.12 root topology and layers are witnessed (`bodies_ground`); that a frag overlap
# walks both roots is the v1.0 runtime's reading and is listed as not re-derived from the 2.12 engine.
V212_INPUTS = ('elf', 'game-archive', 'native-witnesses', 'chassis-bounds', 'dynamic-catalog', 'dynamic-sources')
V212_NOT_REDERIVED = (
    'frag overlap tests both Ground roots (chassis and wheel) of a vehicle: the v1.0 overlap walk; no 2.12 '
    'counterpart of its code was matched in this lane',)


def project_v212(engine_raw, game_raw, witnesses_raw, bounds_raw, dynamic_raw, sources_raw, mode):
    """The 2.12 frag Ground areas of one mode and their overlap-roots proof, from 2.12 inputs only."""
    for raw, what in ((dynamic_raw, 'dynamic catalog'), (sources_raw, 'dynamic body sources')):
        HOSPITAL['refuse_v1'](raw, '2.12 ' + what)
    bounds, rows, hit_rule = GROUND['v212_bounds_rows'](bounds_raw, engine_raw, game_raw, witnesses_raw, 'ground')
    dynamic, body_sources = json.loads(dynamic_raw), json.loads(sources_raw)
    require(dynamic.get('format') == 'mag_dynamic_bodies' and dynamic['source']['shape_data_sha256'] == sha(sources_raw)
            and body_sources.get('source_set') == HOSPITAL['V212'],
            'expected the 2.12 dynamic body catalog and its body sources')
    roots_native = HOSPITAL['native_values'](witnesses_raw, engine_raw, 'bodies_ground', {
        'chassis_layer': 'uimm', 'wheel_layer': 'simm', 'chassis_convex_arg0': 'simm', 'chassis_convex_arg1': 'simm',
        'chassis_convex_arg2': 'simm', 'wheel_radius': 'f32_const', 'hull_radius': 'f32_const',
        'wheel_box_code': 'code'})
    layer = roots_native['values']['chassis_layer']
    require(roots_native['values']['wheel_layer'] == layer, '2.12 wheel and chassis layers differ')
    templates = HOSPITAL['indexed'](dynamic['templates'], 'id')
    sources_by_template = {Path(row['PropertiesFileName']).stem: row for row in body_sources['vehicles']}
    roles = set(MODES[mode].values())
    variants, proof_rows = [], []
    for row in sorted((r for r in rows if r['spawn_type'] in roles), key=lambda r: (r['spawn_type'], r['faction'])):
        token = int(row['vehicle_type_token'], 16) if isinstance(row['vehicle_type_token'], str) else row['vehicle_type_token']
        name = row['template']
        bindings = [b for b in dynamic['runtime_bindings']['vehicles']
                    if b['template'] == name and b['vehicle_type_token'] == token]
        require(len(bindings) == 1 and bindings[0]['faction'] == row['faction'],
                f'2.12 dynamic catalog does not bind {name}')
        template, source = templates[name], sources_by_template.get(name)
        require(template['kind'] == 'ground_vehicle'
                and [(r['id'], r['layer'], r['shape']['kind']) for r in template['roots']]
                == [('chassis', layer, 'hull'), ('wheel', layer, 'box')], f'2.12 Ground overlap topology mismatch: {name}')
        require(source is not None and source['physics']['chassis']['packfile_sha256'] == row['packfile_sha256'],
                f'2.12 dynamic body chassis is not the classified chassis: {name}')
        variants.append({'spawn_type': row['spawn_type'], 'vehicle_type_token': token, 'faction': row['faction'],
                         'template': name, 'packfile_sha256': row['packfile_sha256'],
                         'chassis_root': 'chassis', 'wheel_root': 'wheel', **row['hit_areas']})
        proof_rows.append({'spawn_type': row['spawn_type'], 'faction': row['faction'], 'template': name,
                           'vehicle_type_token': token, 'chassis_packfile_sha256': row['packfile_sha256'],
                           'roots': ['chassis', 'wheel'], 'root_layer': layer})
    require([(r['spawn_type'], r['faction']) for r in variants]
            == [(role, faction) for role in sorted(roles) for faction in range(3)], f'incomplete 2.12 {mode} Ground rows')
    source = {'retail_elf_sha256': bounds['sources']['retail_elf_sha256'],
              'retail_main_sha256': bounds['sources']['retail_main_sha256'],
              'retail_game_sha256': bounds['sources']['retail_game_sha256'],
              'dynamic_catalog_sha256': sha(dynamic_raw), 'dynamic_sources_sha256': sha(sources_raw),
              'chassis_bounds_sha256': sha(bounds_raw), 'native_witnesses_sha256': sha(witnesses_raw)}
    proof = encode({'schema': f'mag_v212_{mode}_frag_ground_roots_v1', 'source_set': HOSPITAL['V212'],
                    'source': source, 'bodies_ground': {'values': roots_native['values'],
                                                        'places': roots_native['places']},
                    'not_rederived_from_2_12_engine': list(V212_NOT_REDERIVED), 'variants': proof_rows})
    catalog = encode({'schema': f'mag_{mode}_frag_ground_areas_v2', 'source_set': HOSPITAL['V212'],
                      'source': {**source, 'overlap_roots_proof_sha256': sha(proof)},
                      'hit_area_rule': hit_rule, 'variants': variants})
    HOSPITAL['refuse_v1'](catalog, '2.12 frag Ground areas')
    return catalog, proof


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    HOSPITAL['source_sets'].add_argument(parser)
    for name in ('elf', 'main-archive', 'vehicle-sources', 'dynamic-catalog', 'wheel-overlap-proof', 'output',
                 'proof-output', 'game-archive', 'native-witnesses', 'chassis-bounds', 'dynamic-sources'):
        parser.add_argument('--' + name, type=Path)
    parser.add_argument('--mode', choices=MODES, default='acquisition')
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    if args.source_set == HOSPITAL['V212']:
        inputs = [getattr(args, name.replace('-', '_')) for name in V212_INPUTS]
        if None in inputs or args.output is None or args.proof_output is None or args.main_archive \
                or args.vehicle_sources or args.wheel_overlap_proof:
            parser.error('retail-v2.12 takes --' + ', --'.join(V212_INPUTS) + ', --mode, --output and --proof-output')
        try:
            catalog, proof = project_v212(*(path.read_bytes() for path in inputs), args.mode)
            HOSPITAL['write_outputs'](inputs, [(args.output, catalog), (args.proof_output, proof)], check=args.check)
        except (KeyError, TypeError, ValueError, OSError) as error:
            parser.exit(1, f'{parser.prog}: {error}\n')
        print(f'Verified retail 2.12 {args.mode} frag Ground areas')
        return
    if None in (args.elf, args.main_archive, args.vehicle_sources, args.dynamic_catalog, args.wheel_overlap_proof,
                args.output, args.proof_output) or args.game_archive or args.native_witnesses \
            or args.chassis_bounds or args.dynamic_sources:
        parser.error('retail-v1.0 takes --elf, --main-archive, --vehicle-sources, --dynamic-catalog, '
                     '--wheel-overlap-proof, --output and --proof-output')
    try:
        HOSPITAL['output_paths'](
            [args.elf, args.main_archive, args.vehicle_sources, args.dynamic_catalog, args.wheel_overlap_proof],
            [args.output, args.proof_output],
        )
        for path, raw in zip((args.output, args.proof_output), project(args), strict=True):
            if args.check:
                require(path.read_bytes() == raw, f'Frag Ground areas differ: {path}')
            else:
                with path.open('xb') as output:
                    output.write(raw)
    except (KeyError, TypeError, ValueError, OSError) as error:
        parser.error(str(error))


if __name__ == '__main__':
    main()
