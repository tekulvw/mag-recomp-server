#!/usr/bin/env python3
"""Read supported original Helo durability, armor and blast settings into private rules.

Native interpretation is qualified separately. No game resources are bundled.

`--source-set` is required. retail-v1.0 reads the v1.0 engine cells and the v1.0 model receipt
exactly as before. retail-v2.12 reads the 2.12 game archive, a 2.12 Helo models document
(`project-retail-domination-helo-models.py`) and the 2.12 native witnesses: the inherited maximum
health and destruction material penetration (`helo_damage`) and the damage-property key
registration (`helo_properties`, `MaxHitpoints`). 2.12 Helo properties author
`DamageProperties.MaxHitpoints`; the 2.12 registration reads that key, so the authored value is
the maximum health (the inherited default applies only where it is absent). The grenade
material penetration is the one value every damaging projectile ammo row authors (rows that deal
no damage, the 2.12 flash and EMP grenades, are left out). A crossed input stops the run and
names its build.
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
sys.path.insert(0, str(TOOLS))
import source_sets  # noqa: E402

NAMES = ('Valor', 'Raven', 'SVER')
MODELS_SCHEMA = 'mag_private_retail_domination_helo_models_v1'
AMMO = '/run/mag/ps3/scripts/projectileammo.lua'


def require(condition, message):
    if not condition:
        raise ValueError(message)


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def number(value):
    require(not isinstance(value, bool), 'Boolean vehicle damage scalar')
    value = float(value)
    require(math.isfinite(value) and value >= 0., 'Invalid vehicle damage scalar')
    return value


def project_profiles(resources, maximum_health, penetration, authored_health=False):
    """`authored_health`: the engine is known to read `DamageProperties.MaxHitpoints` (2.12)."""
    require(type(maximum_health) in (int, float) and type(penetration) in (int, float)
            and math.isfinite(maximum_health) and maximum_health > 0.
            and math.isfinite(penetration) and penetration > 0.,
            'Invalid native Helo defaults')
    profiles = {}
    for faction, name in enumerate(NAMES):
        props = resources[name]['HeloVehicleProperties']
        damage = props['DamageProperties']
        require((authored_health or 'MaxHitpoints' not in damage) and 'DestroyMaterialPenetration' not in damage
                and damage.get('DestroyedHulk') == ''
                and not damage.get('DestroyedHulkPhysicsModel'),
                'Unqualified Helo damage override or hulk')
        health = number(damage['MaxHitpoints']) if 'MaxHitpoints' in damage else maximum_health
        require(health > 0., 'Invalid Helo maximum health')
        armor = number(damage['ArmorType'])
        require(armor.is_integer() and armor <= 255, 'Invalid Helo armor type')
        inner = number(damage['DestroyDamageHalfRadius'])
        outer = number(damage['DestroyDamageFullRadius'])
        require(outer >= inner, 'Inverted Helo blast radii')
        fractions = [number(props[key]) for key in
                     ('InBoundMinDamageFraction', 'OutBoundMinDamageFraction', 'RetreatDamageFraction')]
        require(all(value <= 1. for value in fractions), 'Invalid Helo damage fraction')
        profiles[faction] = dict(max_health=health, armor_type=int(armor),
            critical_loss_percent_per_second=number(damage['DamageCriticalHealthLossRate']),
            inbound_min_fraction=fractions[0], outbound_min_fraction=fractions[1],
            retreat_fraction=fractions[2], destruction=dict(
                damage=number(damage['DestroyDamageValue']), inner_radius=inner,
                outer_radius=outer, material_penetration=penetration,
                effect_seconds=number(damage['DestroyFXTime'])))
    return profiles


def damaging(row):
    """A projectile ammo row that deals any damage."""
    damage = row['ProjectileAmmoData'].get('damage')
    require(isinstance(damage, dict) and damage, 'Projectile ammo row without damage values')
    return any(number(value) > 0. for value in damage.values())


def project_grenade_penetration(resource, damaging_only=False):
    rows = resource['ProjectileAmmoDataTable']['ProjectileAmmoDataList']
    require(isinstance(rows, dict) and 1 <= len(rows) <= 128
            and all(key.startswith('ProjectileAmmoData') and isinstance(row, dict)
                    and isinstance(row.get('ProjectileAmmoData'), dict)
                    and 'MaterialPenetration' in row['ProjectileAmmoData'] for key, row in rows.items()),
            'Incomplete original projectile ammo rows')
    if damaging_only:
        rows = {key: row for key, row in rows.items() if damaging(row)}
        require(rows, 'No damaging projectile ammo row')
    values = {number(row['ProjectileAmmoData']['MaterialPenetration']) for row in rows.values()}
    require(len(values) == 1 and 0. < next(iter(values)) <= 3.4028234663852886e38,
            'Nonuniform original grenade material penetration')
    return struct.unpack('>f', struct.pack('>f', next(iter(values))))[0]


def project(elf_path, game_path, models_raw):
    original = runpy.run_path(str(TOOLS / 'extract-retail-falling-damage.py'))
    native = original['Elf'](elf_path, 'retail')
    game_raw = game_path.read_bytes()
    require(sha(game_raw) == original['SOURCES']['archive'], 'Wrong original game archive')
    require(len(models_raw) <= 4 * 1024 * 1024, 'Helo models input exceeds bound')
    models = json.loads(models_raw)
    require(models['schema'] == 'mag_private_retail_domination_helo_models_v1'
            and models['game_archive_sha256'] == sha(game_raw)
            and models['retail_elf_sha256'] == sha(native.raw), 'Unbound Helo model sources')
    require(set(models['variants']) == set(NAMES), 'Incomplete Helo model sources')
    game = original['Psarc'](game_raw)
    parse = runpy.run_path(str(TOOLS / 'retail_map_helpers.py'))['parse_zpr']
    resources = {}
    for name in NAMES:
        source = models['variants'][name]
        member = source['properties_member']
        require(game.names.count(member) == 1, 'Missing or ambiguous original Helo properties')
        raw = game.extract(game.names.index(member) + 1)
        require(sha(raw) == source['properties_sha256'], 'Changed original Helo properties')
        resources[name] = parse(raw.decode('utf-8-sig'))
    # Supported-build scalar cells: inherited maximum HP and explosion material
    # penetration. The reader verifies the complete original ELF digest first.
    read_float = lambda address: struct.unpack('>f', native.read(address, 4)[0])[0]
    profiles = project_profiles(resources, read_float(0x1b3db34), read_float(0x1b3dc3c))
    member = '/run/mag/ps3/scripts/projectileammo.lua'
    require(game.names.count(member) == 1, 'Missing original projectile ammo resource')
    grenade_penetration = project_grenade_penetration(
        parse(game.extract(game.names.index(member) + 1).decode('utf-8-sig')))
    return dict(schema='mag_domination_helo_damage_v1', retail_elf_sha256=sha(native.raw),
                models_sha256=sha(models_raw), profiles=profiles,
                grenade_material_penetration=grenade_penetration)


def project_v212(elf_path, game_path, models_raw, witnesses_raw):
    require(len(models_raw) <= 4 * 1024 * 1024, 'Helo models input exceeds bound')
    models = json.loads(models_raw)
    if models.get('source_set') != source_sets.V212:
        build = source_sets.set_of('engine', models.get('retail_elf_sha256'))
        raise ValueError(f'Helo models are not a {source_sets.V212} document'
                         + (f' (they are the {build} receipt)' if build else ''))
    models_tool = runpy.run_path(str(TOOLS / 'project-retail-domination-helo-models.py'))
    engine, facts, _, _ = models_tool['engine_facts'](elf_path.read_bytes(), witnesses_raw)
    game_raw = game_path.read_bytes()
    game_sha = source_sets.check(source_sets.V212, 'game_archive', game_raw)
    require(models['schema'] == MODELS_SCHEMA and models['game_archive_sha256'] == game_sha
            and models['retail_elf_sha256'] == engine and models['native_witnesses_sha256'] == sha(witnesses_raw)
            and set(models['variants']) == set(NAMES), 'Unbound Helo model sources')
    game = models_tool['Psarc'](game_raw)
    resources = {}
    for name in NAMES:
        source = models['variants'][name]
        raw = models_tool['member'](game, source['properties_member'])
        require(sha(raw) == source['properties_sha256'], 'Changed original Helo properties')
        resources[name] = models_tool['parse_zpr'](raw, source['properties_member'])
    inherited = facts['helo_damage']['inherited_max_health']
    profiles = project_profiles(resources, inherited, facts['helo_damage']['destruction_material_penetration'],
                                authored_health=facts['helo_properties']['max_hitpoints_key'] == 'MaxHitpoints')
    for faction, name in enumerate(NAMES):
        require(profiles[faction]['max_health'] == models['variants'][name]['max_hitpoints'],
                'Helo models and damage disagree on maximum health')
    parse = runpy.run_path(str(TOOLS / 'retail_map_helpers.py'))['parse_zpr']
    grenade_penetration = project_grenade_penetration(
        parse(models_tool['member'](game, AMMO).decode('utf-8-sig')), damaging_only=True)
    return dict(schema='mag_domination_helo_damage_v1', retail_elf_sha256=engine,
                models_sha256=sha(models_raw), profiles=profiles,
                grenade_material_penetration=grenade_penetration)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    source_sets.add_argument(parser)
    for flag in ('elf', 'game-archive', 'models', 'output'):
        parser.add_argument('--' + flag, type=Path, required=True)
    parser.add_argument('--native-witnesses', type=Path, help='retail-v2.12: project-retail-native-witnesses.py output')
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    v212 = args.source_set == source_sets.V212
    if v212 != (args.native_witnesses is not None):
        parser.error('--native-witnesses is required for retail-v2.12 and refused for retail-v1.0')
    try:
        output = args.output.resolve()
        inputs = (args.elf, args.game_archive, args.models, *([args.native_witnesses] if v212 else []))
        require(not output.is_relative_to(TOOLS.parents[1]) and output not in
                {path.resolve() for path in inputs},
                'Output must be outside the source checkout and inputs')
        if v212:
            result = project_v212(args.elf, args.game_archive, args.models.read_bytes(),
                                  args.native_witnesses.read_bytes())
        else:
            models_raw = args.models.read_bytes()
            build = source_sets.set_of('engine', json.loads(models_raw).get('retail_elf_sha256'))
            require(build in (None, source_sets.V1), f'Helo models are the {build} receipt, not a {source_sets.V1} one')
            result = project(args.elf, args.game_archive, models_raw)
        data = (json.dumps(result, indent=2, sort_keys=True, allow_nan=False) + '\n').encode()
        if args.check:
            require(output.read_bytes() == data, 'Helo damage rules differ')
        else:
            with output.open('xb') as stream:
                stream.write(data)
        print(json.dumps({'output_sha256': sha(data)}))
    except (KeyError, TypeError, ValueError, OSError) as error:
        parser.exit(1, f'{parser.prog}: {error}\n')


if __name__ == '__main__':
    main()
