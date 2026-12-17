#!/usr/bin/env python3
"""Project the 2.12 hospital hulk document (`mag_private_retail_hospital_hulks_v1`).

The worker's `core.hospital_hulks` input: per faction the destroyed-hospital hulk body, its
destruction blast, and the operational hospital body (the Domination projectile contact and blast
area rows name it). `--source-set` is required; only retail-v2.12 is projected (the v1.0 document
was made outside this repository and is not reproduced here).

Behaviour, in our own words:
- Hospitals are the three `DefensiveEmplacement` modifier-0 faction variants of the 2.12 vehicle
  registry (`game_archive`).
- Destruction: the variant's own properties (`DestroyDamageValue` raw damage,
  `DestroyDamageHalfRadius`, `DestroyDamageFullRadius` outer radius, `DestroyedHulkFadeOutTime`),
  with the material penetration the 2.12 emplacement property factories load
  (`w4areas_hospital_hulk.destruction_material_penetration`).
- Hulk body: the `DestroyedHulkPhysicsModel` resource in the `DestroyedHulk` model's member of the
  2.12 `main_archive`: its one collision tag 9 pack, one mesh. The body's initial rigid body filter
  and motion type are the 2.12 hulk construction info (`hulk_initial_filter`, `hulk_motion_type`).
- Operational body: the variant's `PhysicsFileName` resource in its render model's member, one
  tag 9 pack; layer and motion type from the 2.12 hospital body builder (`operational_layer`,
  `operational_motion_type`).
- The initial turret yaw is zero because every 2.12 hospital turret authors `YawLimits = "0 0"`
  (the turret cannot yaw). This is a rule we chose from 2.12 data, not an engine fact: the 2.12
  turret yaw seed (v1.0 0x00fcd274) has no confident 2.12 counterpart (`engine_verified: false`).
- `structures_sha256` names the 2.12 structure catalog the hospitals are placed with.
"""
import argparse
import json
from pathlib import Path
import runpy
import sys
import zlib

HERE = Path(__file__).resolve().parent
HOSPITAL = runpy.run_path(str(HERE / 'project-retail-hospital-turrets.py'))
sha, encode, require = (HOSPITAL[name] for name in ('sha', 'encode', 'require'))
V212 = HOSPITAL['V212']
SCHEMA = 'mag_private_retail_hospital_hulks_v1'
SECTION = 'w4areas_hospital_hulk'
KINDS = {'destruction_material_penetration': 'toc_f32', 'hulk_initial_filter': 'simm', 'hulk_motion_type': 'simm',
         'operational_layer': 'uimm', 'operational_motion_type': 'simm'}
YAW_RULE = {'rule': 'authored YawLimits "0 0" on every 2.12 hospital turret fixes its yaw at zero',
            'engine_verified': False,
            'reason': 'the turret yaw seed (v1.0 0x00fcd274 in 0x00fcd0d4) has no confident 2.12 counterpart'}
PHYSICS_CLASS = '2a8bdf5a'
HULK_TAG = 9


def physics_token(path):
    return f'{zlib.crc32(path.lower().replace(chr(92), "/").encode("ascii")):08x}'


def tagged_body(read_main, locate, model, physics, body_id):
    """The one collision tag 9 pack of `physics` in `model`'s member, as a collision body."""
    sys.path.insert(0, str(HERE.parents[1] / 'tools/collision'))
    from packfile import parse_packfile
    from zrb_records import parse

    member, raw = locate(HOSPITAL['name_token'](model))
    require(raw == read_main(member), f'2.12 model member changed: {member}')
    token = physics_token(physics)
    rows = [row for row in parse(raw, retail13_compat=True)['records']
            if row['class_token'] == PHYSICS_CLASS and row['name_token'] == token]
    require(len(rows) == 1, f'expected one 2.12 physics resource {physics} in {member}')
    packs = [entry for entry in rows[0]['packfiles'] if entry['collision_tag'] == HULK_TAG]
    require(len(packs) == 1 and len(packs[0]['material_indices']) == 1,
            f'expected one tag {HULK_TAG} pack with one material for {physics}')
    pack = raw[packs[0]['offset']:packs[0]['offset'] + packs[0]['bytes']]
    require(sha(pack) == packs[0]['sha256'], f'2.12 pack hash differs for {physics}')
    parsed = parse_packfile(pack)
    require(not parsed['unsupported'] and not parsed['primitives'] and len(parsed['meshes']) == 1,
            f'unqualified 2.12 body shape for {physics}')
    mesh = parsed['meshes'][0]
    require(mesh['subpart_index'] == 0 and mesh['triangles'] and mesh['vertices_xyz'],
            f'empty 2.12 body mesh for {physics}')
    return {'member': member, 'member_sha256': sha(raw), 'physics_token': token,
            'packfile_sha256': packs[0]['sha256'], 'material_indices': packs[0]['material_indices'],
            'collision_tag': packs[0]['collision_tag'], 'collision_margin': mesh['collision_margin'],
            'extrusion_xyz': mesh['extrusion_xyz'],
            'body_local': {'id': body_id, 'vertices_xyz': mesh['vertices_xyz'], 'triangles': mesh['triangles']}}


def number(value, label, positive=True):
    result = float(value)
    require(result == result and abs(result) < 1e6 and (result > 0 if positive else result >= 0),
            f'invalid authored {label}')
    return result


def project(engine_raw, game_raw, main_raw, witnesses_raw, structures_raw):
    """The 2.12 hospital hulk document from 2.12 inputs only."""
    HOSPITAL['refuse_v1'](structures_raw, '2.12 structure catalog')
    structures = json.loads(structures_raw)
    require(isinstance(structures, dict) and structures.get('source_set') == V212 and structures.get('profiles')
            and structures.get('source_archive_sha256') == HOSPITAL['V212_GAME_ARCHIVE_SHA256'],
            'expected the 2.12 structure catalog')
    read_game, read_main, main_archive = HOSPITAL['open_v212_archives'](game_raw, main_raw)
    native = HOSPITAL['native_values'](witnesses_raw, engine_raw, SECTION, KINDS)
    values = native['values']
    MAP = HOSPITAL['MAP']
    registry_raw = read_game(MAP['VEHICLES_MEMBER'])
    registry = MAP['vehicle_registry'](MAP['parse_zpr'](registry_raw.decode()))
    definitions = registry[f"0x{HOSPITAL['name_token']('DefensiveEmplacement'):08x}"]['variants']
    locate = HOSPITAL['body_locator'](main_archive)
    factions = {}
    for faction, name in enumerate(HOSPITAL['FACTIONS']):
        matching = [row for row in definitions if row['faction'] == name and row['ModifierLevel'] == '0']
        require(len(matching) == 1 and matching[0]['Class'] == 'VehicleClass_DefensiveEmplacement',
                f'expected one 2.12 hospital registry variant for {name}')
        variant = matching[0]
        member = HOSPITAL['SCRIPT_ROOT'] + 'vehicle/' + variant['PropertiesFileName']
        properties_raw = read_game(member)
        properties = MAP['parse_zpr'](properties_raw.decode())['DefensiveEmplacementProperties']
        damage = properties['DamageProperties']
        turret = properties['Turrets']['TurretProps']['TurretProperties0']['TurretProperties']
        require([float(v) for v in turret['YawLimits'].split()] == [0.0, 0.0],
                f'2.12 {name} hospital turret can yaw; the zero initial yaw rule does not hold')
        hulk = tagged_body(read_main, locate, damage['DestroyedHulk'], damage['DestroyedHulkPhysicsModel'],
                           f'hospital-hulk-{faction}')
        operational = tagged_body(read_main, locate, variant['ModelFileName'], variant['PhysicsFileName'],
                                  f'hospital-operational-{faction}')
        fade = number(damage['DestroyedHulkFadeOutTime'], 'hulk fade', positive=False)
        require(fade == 0.0, f'2.12 {name} hospital hulk fades out (the worker keeps hulks)')
        destruction = {'raw_hp': number(damage['DestroyDamageValue'], 'destroy damage'),
                       'half_radius': number(damage['DestroyDamageHalfRadius'], 'destroy half radius'),
                       'outer_radius': number(damage['DestroyDamageFullRadius'], 'destroy full radius'),
                       'material_penetration': values['destruction_material_penetration'],
                       'hulk_fade_seconds': fade}
        require(destruction['outer_radius'] >= destruction['half_radius'], f'2.12 {name} destroy radii out of order')
        require(hulk['collision_margin'] == 0 and hulk['extrusion_xyz'] == [0, 0, 0]
                and operational['collision_margin'] == 0 and operational['extrusion_xyz'] == [0, 0, 0],
                f'unqualified 2.12 {name} hospital body margins')
        factions[str(faction)] = {
            'body_local': hulk['body_local'], 'destruction_damage': destruction,
            'collision_tag': hulk['collision_tag'], 'material_indices': hulk['material_indices'],
            'initial_rigid_body_filter': values['hulk_initial_filter'], 'motion_type': values['hulk_motion_type'],
            'collision_margin': hulk['collision_margin'], 'extrusion_xyz': hulk['extrusion_xyz'],
            'packfile_sha256': hulk['packfile_sha256'], 'source_member': hulk['member'],
            'source_member_sha256': hulk['member_sha256'], 'physics_token': '0x' + hulk['physics_token'],
            'hulk_model': damage['DestroyedHulk'], 'initial_turret_yaw_rad': 0.0,
            'properties_member': member, 'properties_sha256': sha(properties_raw),
            'operational': {'body_local': operational['body_local'],
                            'material_index': operational['material_indices'][0],
                            'collision_tag': operational['collision_tag'], 'layer': values['operational_layer'],
                            'motion_type': values['operational_motion_type'],
                            'packfile_sha256': operational['packfile_sha256'],
                            'source_member_sha256': operational['member_sha256']}}
    document = {'schema': SCHEMA, 'source_set': V212, 'retail_elf_sha256': native['retail_elf_sha256'],
                'main_archive_sha256': HOSPITAL['V212_MAIN_ARCHIVE_SHA256'],
                'game_archive_sha256': HOSPITAL['V212_GAME_ARCHIVE_SHA256'],
                'structures_sha256': sha(structures_raw), 'vehicle_registry_sha256': sha(registry_raw),
                'native_witnesses_sha256': native['native_witnesses_sha256'],
                'native': {'section': SECTION, 'values': values, 'places': native['places']},
                'initial_turret_yaw': YAW_RULE,
                'factions': factions}
    raw = encode(document)
    HOSPITAL['refuse_v1'](raw, '2.12 hospital hulks')
    return raw


INPUTS = ('elf', 'game-archive', 'main-archive', 'native-witnesses', 'structures')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    HOSPITAL['source_sets'].add_argument(parser)
    for name in (*INPUTS, 'output'):
        parser.add_argument('--' + name, type=Path, required=True)
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    if args.source_set != V212:
        parser.exit(1, f'{parser.prog}: only retail-v2.12 is projected; no v1.0 hospital hulk projector exists here\n')
    inputs = [getattr(args, name.replace('-', '_')) for name in INPUTS]
    try:
        raw = project(*(path.read_bytes() for path in inputs))
        HOSPITAL['write_outputs'](inputs, [(args.output, raw)], check=args.check)
    except (KeyError, TypeError, ValueError, OSError) as error:
        parser.exit(1, f'{parser.prog}: {error}\n')
    print('Verified the retail 2.12 hospital hulk document')


if __name__ == '__main__':
    main()
