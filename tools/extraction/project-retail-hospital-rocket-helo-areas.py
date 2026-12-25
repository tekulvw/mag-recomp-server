#!/usr/bin/env python3
"""Project original operational Helo chassis bounds for hospital rocket damage."""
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
FACTIONS = ('Valor', 'Raven', 'SVER')


def source_variants(models_raw, damage_raw):
    models, damage = map(json.loads, (models_raw, damage_raw))
    elf = HOSPITAL['RETAIL_ELF_SHA256']
    require(models['schema'] == 'mag_private_retail_domination_helo_models_v1'
            and damage['schema'] == 'mag_domination_helo_damage_v1'
            and models['retail_elf_sha256'] == damage['retail_elf_sha256'] == elf
            and models['main_archive_sha256'] == HOSPITAL['MAIN_ARCHIVE_SHA256']
            and damage['models_sha256'] == sha(models_raw)
            and models['collision_layer'] == 22 and models['motion_type'] == 6
            and set(models['variants']) == set(FACTIONS)
            and set(damage['profiles']) == {'0', '1', '2'}, 'invalid Helo model/damage source pair')
    return [models['variants'][name] for name in FACTIONS]


def project(args):
    elf = NATIVE['Elf'](args.elf, 'retail')
    main_raw = args.main_archive.read_bytes()
    models_raw = args.helo_models.read_bytes()
    damage_raw = args.helo_damage.read_bytes()
    models = source_variants(models_raw, damage_raw)
    require(sha(main_raw) == HOSPITAL['MAIN_ARCHIVE_SHA256'], 'changed original Helo main archive')
    archive = NATIVE['Psarc'](main_raw)
    origin = {'retail_elf_sha256': HOSPITAL['RETAIL_ELF_SHA256'],
              'retail_main_sha256': sha(main_raw), 'helo_models_sha256': sha(models_raw),
              'helo_damage_sha256': sha(damage_raw)}
    spans = GROUND['native_witness'](elf)
    spans['helo_physics_uses_vehicle_bounds'] = {
        'start': '0x7f6030', 'end_exclusive': '0x7f6074',
        'sha256': sha(elf.read(0x7f6030, 0x44)[0]),
    }
    require(elf.read(0x7f6068, 4)[0] == bytes.fromhex('48084801'),
            'original Helo physics bounds call changed')
    projected, provenance = [], []
    for faction, model in enumerate(models):
        chassis = GROUND['read_chassis'](archive, {
            'archive_member': model['physics_member'],
            'member_sha256': model['physics_member_sha256'],
            'resource_token': f'{model["physics_token"]:08x}',
            'packfile_sha256': model['packfile_sha256'],
        })
        rear, front = GROUND['thresholds'](chassis['cached_shape_center_xyz'][2],
                                           chassis['cached_shape_half_extents_xyz'][2])
        row = {'faction': faction, 'packfile_sha256': chassis['packfile_sha256'],
               'rear_threshold_z': rear, 'front_threshold_z': front}
        projected.append(row)
        provenance.append({'binding': row, 'chassis': chassis})
    proof = encode({'schema': 'mag_domination_hospital_rocket_helo_area_proof_v1',
                    'source': origin, 'original_spans': spans, 'variants': provenance})
    rules = encode({'schema': 'mag_domination_hospital_rocket_helo_areas_v1',
                    'source': {**origin, 'area_proof_sha256': sha(proof)}, 'variants': projected})
    return rules, proof


# --- retail 2.12 --------------------------------------------------------------------------------
# The Helo rows of the 2.12 chassis bounds document (each faction's registry Helo physics in its
# own main-archive member) must be the bodies of the 2.12 Helo models document, and the damage
# document must name those models. Each row carries the 2.12 Helo hit areas (`v212_hit_areas`).
V212_SCHEMA = 'mag_domination_hospital_rocket_helo_areas_v2'
V212_INPUTS = ('elf', 'game-archive', 'native-witnesses', 'chassis-bounds', 'helo-models', 'helo-damage')


def project_v212(engine_raw, game_raw, witnesses_raw, bounds_raw, models_raw, damage_raw):
    """The 2.12 hospital rocket Helo areas and their proof, from 2.12 inputs only."""
    for raw, what in ((models_raw, 'Helo models'), (damage_raw, 'Helo damage')):
        HOSPITAL['refuse_v1'](raw, '2.12 ' + what)
    bounds, rows, hit_rule = GROUND['v212_bounds_rows'](bounds_raw, engine_raw, game_raw, witnesses_raw, 'helo')
    models, damage = map(json.loads, (models_raw, damage_raw))
    require(models.get('schema') == 'mag_private_retail_domination_helo_models_v1'
            and models.get('source_set') == HOSPITAL['V212']
            and damage.get('schema') == 'mag_domination_helo_damage_v1'
            and models['retail_elf_sha256'] == damage['retail_elf_sha256'] == bounds['sources']['retail_elf_sha256']
            and models['main_archive_sha256'] == bounds['sources']['retail_main_sha256']
            and models['game_archive_sha256'] == bounds['sources']['retail_game_sha256']
            and damage['models_sha256'] == sha(models_raw)
            and set(models['variants']) == set(FACTIONS) and set(damage['profiles']) == {'0', '1', '2'},
            'invalid 2.12 Helo model/damage source pair')
    by_faction = {row['faction']: row for row in rows}
    variants, proof_rows = [], []
    for faction, name in enumerate(FACTIONS):
        model, row = models['variants'][name], by_faction[faction]
        require(model['packfile_sha256'] == row['packfile_sha256']
                and model['physics_member'] == row['member'] and model['physics_member_sha256'] == row['member_sha256']
                and model['physics_token'] == int(row['resource_token'], 16),
                f'2.12 Helo model is not the classified chassis ({name})')
        variants.append({'faction': faction, 'packfile_sha256': row['packfile_sha256'], **row['hit_areas']})
        proof_rows.append({key: row[key] for key in (
            'faction', 'template', 'physics_file', 'resource_token', 'member', 'member_sha256',
            'packfile_offset', 'packfile_sha256', 'cached_shape_center_xyz', 'cached_shape_half_extents_xyz')})
    source = {'retail_elf_sha256': bounds['sources']['retail_elf_sha256'],
              'retail_main_sha256': bounds['sources']['retail_main_sha256'],
              'retail_game_sha256': bounds['sources']['retail_game_sha256'],
              'helo_models_sha256': sha(models_raw), 'helo_damage_sha256': sha(damage_raw),
              'chassis_bounds_sha256': sha(bounds_raw), 'native_witnesses_sha256': sha(witnesses_raw)}
    proof = encode({'schema': 'mag_domination_hospital_rocket_helo_area_proof_v2', 'source_set': HOSPITAL['V212'],
                    'source': source, 'bounds_inflation': bounds['bounds_inflation'],
                    'classifier': bounds['classifier'], 'hit_area_rule': hit_rule, 'variants': proof_rows})
    rules = encode({'schema': V212_SCHEMA, 'source_set': HOSPITAL['V212'],
                    'source': {**source, 'area_proof_sha256': sha(proof)},
                    'hit_area_rule': hit_rule, 'variants': variants})
    HOSPITAL['refuse_v1'](rules, '2.12 Helo areas')
    return rules, proof


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    HOSPITAL['source_sets'].add_argument(parser)
    for name in ('elf', 'main-archive', 'helo-models', 'helo-damage', 'output', 'proof-output',
                 'game-archive', 'native-witnesses', 'chassis-bounds'):
        parser.add_argument('--' + name, type=Path)
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    if args.source_set == HOSPITAL['V212']:
        inputs = [getattr(args, name.replace('-', '_')) for name in V212_INPUTS]
        if None in inputs or args.output is None or args.proof_output is None or args.main_archive:
            parser.error('retail-v2.12 takes --' + ', --'.join(V212_INPUTS) + ', --output and --proof-output')
        try:
            rules, proof = project_v212(*(path.read_bytes() for path in inputs))
            HOSPITAL['write_outputs'](inputs, [(args.output, rules), (args.proof_output, proof)], check=args.check)
        except (KeyError, TypeError, ValueError, OSError) as error:
            parser.exit(1, f'{parser.prog}: {error}\n')
        print('Verified 3 retail 2.12 Helo hit-area variants')
        return
    if None in (args.elf, args.main_archive, args.helo_models, args.helo_damage, args.output, args.proof_output) \
            or args.game_archive or args.native_witnesses or args.chassis_bounds:
        parser.error('retail-v1.0 takes --elf, --main-archive, --helo-models, --helo-damage, --output and '
                     '--proof-output')
    try:
        HOSPITAL['output_paths']([args.elf, args.main_archive, args.helo_models, args.helo_damage],
                                 [args.output, args.proof_output])
        for path, raw in zip((args.output, args.proof_output), project(args), strict=True):
            if args.check:
                require(path.read_bytes() == raw, f'Helo area projection differs: {path}')
            else:
                with path.open('xb') as output:
                    output.write(raw)
    except (KeyError, TypeError, ValueError, OSError) as error:
        parser.error(str(error))


if __name__ == '__main__':
    main()
