#!/usr/bin/env python3
"""Project the hand grenades sold in the 2.12 Supply Depot from owner-held inputs."""
import argparse
from pathlib import Path
import runpy

HERE = Path(__file__).resolve().parent


def tool(kind):
    return runpy.run_path(str(HERE / f'project-retail-{kind}-grenades.py'))


SMOKE, FLASH, GAS = map(tool, ('smoke', 'flash', 'gas'))
BASE, SOURCE, ITEMS, ROCKETS = (FLASH[k] for k in ('BASE', 'SOURCE', 'ITEMS', 'ROCKETS'))
require, sha, encode, parse = (SOURCE[k] for k in ('require', 'sha', 'encode', 'parse'))
ARMORY = '3279e9c423e7156d0f5e22f028560507e7a6f4aafb7992ea271552ca85a5344e'
DEPOT = 'ac181723cc2facd46714b2945c7f240c4aa617cfaa14b319598e98cbf3a481cf'


def select(depot, ids, items):
    """Exclude launcher rounds, mines and items absent from the store."""
    selected = {}
    for faction in depot['factions']:
        f = faction['faction']
        for row in faction['items']:
            name = row['name']
            if not name.startswith('grenade_'):
                continue
            _, kind, color = name.split('_')
            require(kind in ('frag', 'smoke', 'flash', 'gas') and 0 <= f < 3
                    and color == FLASH['COLORS'][f].lower() and (kind, f) not in selected,
                    'unknown or ambiguous Depot grenade')
            wire = row['wire_id']
            ref = ids[wire]
            require(ref.startswith(f'FactionItemList{f + 1}:') and items[ref]['name'] == name
                    and items[ref]['item_type'] == 'kWeapon' and row['skill_token'] is None,
                    'Depot grenade differs from ItemList or requires a skill')
            selected[kind, f] = (wire, name)
    require(len(selected) == 12, 'incomplete Depot grenade selection')
    return selected


def project(engine, archive, catalog_raw, armory_raw, depot_raw):
    for role, raw in [('engine', engine), ('game_archive', archive)]:
        SOURCE['source_sets'].check(SOURCE['V212'], role, raw)
    image = SOURCE['native_matcher'].Image(engine)
    # SimDmgVolume update reads the interval indirectly. The angle is the
    # scalar loaded by the flash victim test. Both addresses are 2.12 only.
    interval = image.scalar(image.word(0x16078C8), 'f32')
    angle = image.scalar(0x1607A38, 'f32')
    half = image.scalar(0x16079B0, 'f32')
    require(interval == half == .5 and 1.39626 < angle < 1.39627,
            'unexpected 2.12 volume, falloff or facing scalar')
    # NetMessagePlayerBlinded constructor, checked against the 1793 dialect.
    layout = [image.word(site) & 0xffff for site in (0x3D64B0, 0x3D64F0, 0x3D64E0)]
    require(layout == [0x210, 5, 10], 'unexpected 2.12 blinded message')
    game = SOURCE['NATIVE']['Psarc'](archive)

    def member(name):
        return SOURCE['archive_member'](game, name)

    catalog, ids, members = SOURCE['require_armory_binding'](catalog_raw, armory_raw, member)
    require(sha(armory_raw) == ARMORY, 'wrong 2.12 lobby Armory')
    require(sha(depot_raw) == DEPOT, 'wrong 2.12 Supply Depot')
    selected = select(parse(depot_raw), {wire: ref for ref, wire in ids.items()}, catalog['items'])
    tables = {
        group: BASE['indexed_definitions'](BASE['authored_table'](member, file, kind + 'Table'), kind)
        for file, (group, kind) in ITEMS['GROUPS'].items()
        if group in ('weapons', 'projectile_ammo')
    }

    def definition(group, name):
        authored = tables[group][name]
        require(authored == catalog['definitions'][group][name]['parameters'],
                f'2.12 grenade definition differs for {group}/{name}')
        return authored

    rows = []
    for kind in ('smoke', 'flash', 'gas'):
        for faction in range(3):
            wire, name = selected[kind, faction]
            rows.append((kind, faction, wire, definition('weapons', name)))
    overrides = member(ROCKETS['TOKEN_OVERRIDE'])
    members[ROCKETS['TOKEN_OVERRIDE']] = sha(overrides)
    tokens, aliases = ROCKETS['project_tokens'](overrides, [w['ammo_name'] for _, _, _, w in rows])
    rules = {'schema': 'mag_retail_v212_grenades_v1', 'engine_sha256': sha(engine),
             'archive_sha256': sha(archive), 'catalog_sha256': sha(catalog_raw),
             'depot_sha256': sha(depot_raw), 'smoke': [], 'flash': [], 'gas': []}
    for kind, f, wire, weapon in rows:
        name = weapon['ammo_name']
        ammo = definition('projectile_ammo', name)
        color = FLASH['COLORS'][f]
        require(weapon['faction'] == 'FactionType' + color
                and tokens[name] == catalog['definitions']['projectile_ammo'][name]['native_token_u32'],
                'grenade faction or ammo token mismatch')
        if kind == 'smoke':
            params = SMOKE['project_parameters'](weapon, ammo)
            radius = ammo['full_damage_radius']
            require(0 < radius == ammo['half_damage_radius'] == rules.setdefault('smoke_radius_m', radius),
                    'inconsistent smoke extent')
        elif kind == 'flash':
            params, durations = FLASH['project_parameters'](weapon, ammo, color, v212=True)
            require(rules.setdefault('flash_duration', durations) == durations, 'flash timings differ')
            rules['facing_angle_rad'] = angle
        else:
            params = GAS['project_parameters'](weapon, ammo, color, {
                'interval_s': interval, 'inner_scale': half, 'outer_scale': 0,
            }, v212=True)
        rules[kind].append(dict(faction=f, item_id=wire, ammo_token=tokens[name], **params))
    return rules, {'source_set': SOURCE['V212'], 'rules_sha256': sha(encode(rules)),
                   'members': members, 'token_override': aliases, 'armory_sha256': sha(armory_raw),
                   'interval_reference': '0x67482c', 'angle_reference': '0x6779e4',
                   'half_scale_reference': '0x678e14', 'blinded_layout': layout}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    inputs = ('engine', 'game-archive', 'item-catalog', 'armory', 'depot')
    for key in (*inputs, 'output', 'proof-output'):
        parser.add_argument('--' + key, type=Path, required=True)
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    paths = [getattr(args, key.replace('-', '_')) for key in inputs]
    try:
        SOURCE['output_paths'](paths, [args.output, args.proof_output])
        rules, proof = project(*(path.read_bytes() for path in paths))
        SOURCE['write_outputs'](paths, [(args.output, encode(rules)), (args.proof_output, encode(proof))],
                                check=args.check)
    except (ValueError, TypeError, KeyError, OSError) as exc:
        parser.error(str(exc))
    print('Verified nine 2.12 special grenade rows', proof['rules_sha256'])


if __name__ == '__main__':
    main()
