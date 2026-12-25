#!/usr/bin/env python3
"""Project the ground-vehicle damage policy (armor, critical decay, hit areas) of one map.

Offline, from the source set's game archive only. Behaviour, in our own words:

- Profiles: every vehicle type of the registry (`vehicles.zpr`) that is a wheeled ground
  vehicle with exactly one modifier-0 variant for each of the three factions gets one profile per
  faction. A profile takes the variant's own `DamageProperties` (`MaxHitpoints`,
  `DamageCriticalHealthLossRate`, `ArmorType`) and the armor row `ArmorType` selects (1-based) in
  the authored armor table (`vehicle_damagemodel.lua`: `rating`, `prevention`, four coverages).
- Areas: the authored hit-area rows of `vehicle_collision_info.lua` (`armorArea`,
  `hitpointMult`), all of them and in authored order. The 2.12 archive authors 11 rows (directional
  areas); v1.0 authored 16. Nothing is padded or invented.
- Friendly fire: the selected map's mode rules `FriendlyFireDamageMultiplier` (2.12 keeps one rule
  table per level; v1.0 one per mode).

The output is the worker's `acquisition_ground_damage::Policy` document. It has no room for
provenance (the worker refuses unknown fields), so the tool prints the input identities instead.
"""
import argparse
import hashlib
import json
import math
from pathlib import Path
import runpy
import sys
import zlib

TOOLS = Path(__file__).resolve().parent
sys.path.insert(0, str(TOOLS))
import source_sets  # noqa: E402

SCRIPTS = '/run/mag/ps3/scripts/'
REGISTRY = SCRIPTS + 'vehicles.zpr'
ARMOR = SCRIPTS + 'vehicle_damagemodel.lua'
AREAS = SCRIPTS + 'vehicle_collision_info.lua'
SETTINGS = '/run/mag/ps3/settings/gameproperties.zpr'
FACTIONS = (('Faction_Green', 0), ('Faction_Black', 1), ('Faction_Red', 2))
MODES = {'acquisition': 'GameType128', 'domination': 'GameType256', 'interdiction': 'GameTypeInterdiction'}
BUILDER_SETS = {source_sets.V1: 'v1', source_sets.V212: 'v212'}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def type_token(name):
    return zlib.crc32(name.lower().encode('ascii')) & 0xffffffff


def rows(table, prefix):
    """The `<prefix>N` children of an authored table, in order, contiguous from zero."""
    require(isinstance(table, dict) and table, f'missing authored {prefix} table')
    result = []
    for ordinal, (key, wrapper) in enumerate(table.items()):
        require(key == f'{prefix}{ordinal}' and isinstance(wrapper, dict) and list(wrapper) == [prefix],
                f'authored {prefix} rows are not contiguous')
        result.append(wrapper[prefix])
    return result


def number(value, label, lower=0.0, upper=math.inf):
    require(type(value) in (int, float) and math.isfinite(value) and lower <= value <= upper,
            f'invalid authored {label}')
    return value


def project(read_member, parse, friendly_fire):
    """Return the policy document from authored trees (`parse(member) -> tree`)."""
    registry = parse(REGISTRY)['VehicleTable']['Vehicle_Types']
    armor = rows(parse(ARMOR)['ArmorTypeInfoList']['ArmorTypes'], 'ArmorTypeInfo')
    area_rows = rows(parse(AREAS)['VehicleCollisionData']['CollisionBodyMapping'], 'CollisionBodyInfo')
    profiles = []
    for wrapper in registry.values():
        data = wrapper['VehicleTypeData']
        variants = {}
        for key, faction in FACTIONS:
            listed = [row['VehicleData'] for row in data.get(key, {}).get('Vehicle_Data', {}).values()
                      if str(row['VehicleData'].get('ModifierLevel')) == '0']
            if len(listed) == 1:
                variants[faction] = listed[0]
        if len(variants) != 3 or any(row.get('Class') != 'VehicleClass_Wheeled' for row in variants.values()):
            continue
        token = type_token(data['Type'])
        for faction, variant in sorted(variants.items()):
            name = variant['PropertiesFileName']
            require(isinstance(name, str) and Path(name).name == name and name.endswith('.zpr'),
                    'invalid vehicle property member')
            tree = parse(SCRIPTS + 'vehicle/' + name)
            require(list(tree) == ['GroundVehicleProperties'], f'{name} is not a ground vehicle')
            damage = tree['GroundVehicleProperties']['DamageProperties']
            kind = damage['ArmorType']
            require(type(kind) is int and 1 <= kind <= len(armor), f'invalid armor type in {name}')
            info = armor[kind - 1]
            coverage = info['m_coverage']
            require(isinstance(coverage, list) and len(coverage) == 4, 'expected four armor coverages')
            profiles.append({
                'armor': {'coverage': [number(v, 'coverage', 0, 1) for v in coverage],
                          'prevention': number(info['prevention'], 'prevention', 0, 1),
                          'rating': number(info['rating'], 'rating')},
                'critical_loss_percent_per_second': number(damage['DamageCriticalHealthLossRate'],
                                                           'critical loss', 0, 100),
                'faction': faction,
                'max_health': number(damage['MaxHitpoints'], 'max hit points', 1, 1023.75),
                'vehicle_type_token': token})
    require(profiles and len(profiles) <= 32, 'expected 1..32 ground vehicle damage profiles')
    profiles.sort(key=lambda row: (row['vehicle_type_token'], row['faction']))
    areas = []
    for row in area_rows:
        area = row['armorArea']
        require(type(area) is int and 0 <= area < 4, 'invalid authored armor area')
        areas.append({'armor_area': area, 'multiplier': number(row['hitpointMult'], 'hit point multiplier')})
    return {'areas': areas, 'friendly_fire_multiplier': number(friendly_fire, 'friendly fire', 0, 1),
            'profiles': profiles}


def render(source_set, game_raw, map_name, mode):
    archive_sha = source_sets.check(source_set, 'game_archive', game_raw)
    builder = runpy.run_path(str(TOOLS / 'build-retail-spawn-catalog.py'))
    literal = runpy.run_path(str(TOOLS / 'extract-item-catalog.py'))
    archive = builder['extractor']().Psarc(game_raw)
    members = {}

    def read_member(name):
        require(archive.names.count(name) == 1, f'missing or ambiguous member {name}')
        members[name] = raw = archive.extract(archive.names.index(name) + 1)
        return raw

    def parse(name):
        return literal['normalize'](literal['Parser'](read_member(name).decode('utf-8-sig'), name).parse())

    build = BUILDER_SETS[source_set]
    settings = read_member(SETTINGS)
    level = map_name if build == 'v212' else None
    _, source = builder['original_rules'](settings, MODES[mode], level,
                                          builder['game_identities'](source_set)[1])
    rules = parse(SETTINGS)
    for key in source['rules_json_pointer'].split('/')[1:]:
        rules = rules[key]
    policy = project(read_member, parse, rules['FriendlyFireDamageMultiplier'])
    provenance = {'source_set': source_set, 'game_archive_sha256': archive_sha, 'map': map_name,
                  'mode': mode, 'rules_json_pointer': source['rules_json_pointer'] + '/FriendlyFireDamageMultiplier',
                  'members_sha256': {name: sha(raw) for name, raw in sorted(members.items())},
                  'areas': len(policy['areas']), 'profiles': len(policy['profiles'])}
    return policy, provenance


def encode(value):
    return (json.dumps(value, indent=2, sort_keys=True, allow_nan=False) + '\n').encode()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    source_sets.add_argument(parser)
    parser.add_argument('--game-archive', type=Path, required=True)
    parser.add_argument('--map', required=True, help='level whose mode rules give the friendly fire multiplier')
    parser.add_argument('--mode', required=True, choices=sorted(MODES))
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    try:
        output = args.output.resolve()
        require(not output.is_relative_to(TOOLS.parents[1]) and output != args.game_archive.resolve(),
                'Output must be outside the source checkout and inputs')
        policy, provenance = render(args.source_set, args.game_archive.read_bytes(), args.map, args.mode)
        data = encode(policy)
        if args.check:
            require(output.read_bytes() == data, 'Ground damage policy differs')
        else:
            with output.open('xb') as stream:
                stream.write(data)
        print(json.dumps(dict(provenance, output_sha256=sha(data)), sort_keys=True))
    except (KeyError, TypeError, ValueError, OSError) as error:
        parser.exit(1, f'{parser.prog}: {error}\n')


if __name__ == '__main__':
    main()
