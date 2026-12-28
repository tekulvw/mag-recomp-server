#!/usr/bin/env python3
"""Project authored retail command availability/timing. Does not enable effects.

Input is the maintained extract-retail-rules.py output. Numeric protocol identities
are independently established by original native evidence; authored balance values
are read from the input, never supplied as defaults here.

`--source-set retail-v2.12` reads the 2.12 rules catalog: eight commands and lists
keyed by game type. Its output is schema 2, which a worker never mixes with v1.0 data.
"""
import argparse
import hashlib
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(Path(__file__).resolve().parent))
import source_sets  # noqa: E402

COMMANDS = {
    'ClusterBomb': 'cluster_bomb_properties',
    'PrecisionStrike': 'ability_precision_strike_properties',
    'Sensor': 'ability_sensor_properties',
    'GasBombardment': 'ability_gas_bombardment_properties',
    'StrafingRun': 'ability_strafing_run_properties',
    'GuidedArtillery': 'ability_guided_artillery_properties',
}
# The 2.12 commands: the ability's name in the game type lists, and its table.
V212_COMMANDS = {
    'ClusterBomb': ('ClusterBomb', 'cluster_bomb_properties'),
    'MortarBarrage': ('MortarBarrage', 'ability_mortar_barrage_properties'),
    'PrecisionStrike': ('PrecisionStrike', 'ability_precision_strike_properties'),
    'Sensor': ('Sensor', 'ability_sensor_properties'),
    'ReconUav': ('ReconUAV', 'ability_recon_uav_properties'),
    'GasBombardment': ('GasBombardment', 'ability_gas_bombardment_properties'),
    'StrafingRun': ('StrafingRun', 'ability_strafing_run_properties'),
    'GuidedArtillery': ('GuidedArtillery', 'ability_guided_artillery_properties'),
}
# Sabotage, Acquisition and Domination, by the worker's mode capacity. The other
# game types 2.12 lists (Interdiction, Escalation) have no worker support.
V212_GAME_TYPES = {64: 'GameType64', 128: 'GameType128', 256: 'GameType256'}
# The mark the worker's Sensor Sweep leaves lasts this long.
SWEEP_SECONDS = 5


def check(ok, reason):
    if not ok:
        raise ValueError(reason)


def unique(pairs):
    result = {}
    for key, value in pairs:
        check(key not in result, 'duplicate_json_key:' + key)
        result[key] = value
    return result


def duration(table, key):
    value = table[key]
    check(type(value) is int and 0 < value < 2**32, 'invalid_duration:' + key)
    return value


def strategic_spawn_modifier(table, ability):
    raw = table.get('Modifier')
    # The neutral literal parser preserves signed C-style float atoms such
    # as '.5f' as strings. Accept literals only and never evaluate expressions.
    if type(raw) is str and re.fullmatch(r'[+-]?(?:[0-9]+(?:\.[0-9]*)?|\.[0-9]+)[fF]', raw):
        raw = float(raw[:-1])
    check(type(raw) in (int, float), 'invalid_strategic_spawn_modifier:' + ability)
    valid = 0 < raw <= 1 if ability == 'Blockade' else -1 < raw < 0
    check(valid, 'invalid_strategic_spawn_modifier:' + ability)
    return raw


def elements(table, prefix=''):
    check(type(table) is dict, 'invalid_list')
    result = []
    for i, (key, value) in enumerate(table.items()):
        check(key == 'Element' + str(i) and set(value) == {'element'}, 'invalid_element_order')
        item = value['element']
        check(type(item) is str and item.startswith(prefix), 'invalid_element_type')
        result.append(item[len(prefix):])
    check(len(set(result)) == len(result), 'duplicate_ability')
    return result


def load(raw):
    return json.loads(raw, object_pairs_hook=unique,
                      parse_constant=lambda value: (_ for _ in ()).throw(ValueError(value)))


def v212_modes(global_props):
    """The three supported game types' lists, for team 0 (attackers) and team 1."""
    names = {listed: name for name, (listed, _) in V212_COMMANDS.items()}
    game_types = {}
    for entry in global_props['m_gameTypeAbilities'].values():
        row = entry['GameTypeAbilities']
        check(row['m_gameType'] not in game_types, 'duplicate_game_type')
        game_types[row['m_gameType']] = row
    modes = []
    for players, game_type in V212_GAME_TYPES.items():
        row = game_types[game_type]
        check(row['m_teamOverride'] == 'kOverrideNone', 'unsupported_team_override:' + game_type)
        teams = row['m_teamAbilities']
        check(list(teams) == ['TeamAbilities0', 'TeamAbilities1'], 'invalid_team_order:' + game_type)
        for side, team in zip(('attacker', 'defender'), teams.values()):
            lists = team['TeamAbilities']
            commands = {}
            for role, key in (('squad', 'SquadCommandTypes'), ('platoon', 'PlatoonCommandTypes')):
                listed = elements(lists[key], 'kAbilityActionType')
                check(all(item in names for item in listed), 'unknown_command_ability')
                commands[role] = [names[item] for item in listed]
            modes.append({'players': players, 'side': side, **commands,
                          'strategic': elements(lists['StrategicTypes'], 'kStrategicType')})
    return modes


def project(raw, source_set=source_sets.V1):
    source = load(raw)
    v212 = source_set == source_sets.V212
    if v212:
        source_sets.check(source_set, 'rules', raw)
        check(source['source_archive_sha256'] == source_sets.identity(source_set, 'game_archive'),
              'wrong_v212_game_archive')
    check(source['schema_version'] == 1 and source['application_id'] == 20231,
          'unsupported_rules_source')
    resources = source['resources']
    member = 'scripts/abilities/global_ability_properties.zpr'
    global_props = resources[member]['parameters']['GlobalAbilityProps']
    modes = v212_modes(global_props) if v212 else []
    for players in () if v212 else (64, 128, 256):
        for side, native_side in [('attacker', 'Attacker'), ('defender', 'Defender')]:
            squad = elements(global_props[f'{native_side}SquadCommandTypes{players}'], 'kAbilityActionType')
            platoon = elements(global_props[f'{native_side}PlatoonCommandTypes{players}'], 'kAbilityActionType')
            check(all(item in COMMANDS for item in squad + platoon), 'unknown_command_ability')
            modes.append({'players': players, 'side': side, 'squad': squad, 'platoon': platoon,
                          'strategic': elements(global_props[f'{native_side}StrategicTypes{players}'],
                                                'kStrategicType')})
    commands = []
    for name, stem in ({name: stem for name, (_, stem) in V212_COMMANDS.items()} if v212 else COMMANDS).items():
        path = 'scripts/abilities/' + stem + '.zpr'
        entry = resources[path]
        check(len(entry['parameters']) == 1, 'ambiguous_ability_table:' + path)
        table = next(iter(entry['parameters'].values()))
        # The worker starts every ability ready.
        check(not v212 or table['InitCoolDown_ms'] == 0, 'unsupported_initial_cooldown:' + path)
        commands.append({'ability': name, 'source_member': path, 'source_sha256': entry['sha256'],
                         'cooldown_ms': duration(table, 'CoolDown_ms'),
                         'delay_ms': duration(table, 'Delay_ms')})
    strategic = []
    for path, entry in resources.items():
        if not path.startswith('scripts/abilities/strategic_'):
            continue
        name, table = next(iter(entry['parameters'].items()))
        check(name.startswith('Strategic') and name.endswith('PropsTable'), 'unknown_strategic_table')
        ability = name[len('Strategic'):-len('PropsTable')]
        row = {'ability': ability, 'source_member': path, 'source_sha256': entry['sha256'],
               'cooldown_ms': duration(table, 'CoolDown_ms'),
               'duration_ms': duration(table, 'Duration_ms')}
        if ability in {'Blockade', 'RapidRedeploy'}:
            row['spawn_interval_modifier'] = strategic_spawn_modifier(table, ability)
        if v212:
            check(table['InitCoolDown_ms'] == 0, 'unsupported_initial_cooldown:' + path)
            if ability == 'SensorSweep':
                check(all(item['StrategicSensorSweepProps']['DetectionDuration'] == SWEEP_SECONDS
                          for item in table['PropsVec'].values()), 'unsupported_sweep_duration')
        strategic.append(row)
    return {'schema_version': 2 if v212 else 1, 'application_id': 20231,
            'rules_sha256': hashlib.sha256(raw).hexdigest(),
            'source_archive_sha256': source['source_archive_sha256'],
            'global_source_member': member, 'global_source_sha256': resources[member]['sha256'],
            'command_global_cooldown_ms': duration(global_props, 'CommandGlobalCoolDown_ms'),
            'strategic_global_cooldown_ms': duration(global_props, 'StrategicGlobalCoolDown_ms'),
            'authority': {'effects': False, 'target_validation': False, 'ability_replication': False},
            'modes': modes, 'commands': commands, 'strategic': strategic}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    source_sets.add_argument(parser)
    parser.add_argument('--rules', type=Path, required=True)
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    inputs = [v for k, v in vars(args).items() if k != "output" and isinstance(v, Path)]
    if args.output.resolve() in {v.resolve() for v in inputs}:
        parser.error("output must not replace source inputs")
    output = (json.dumps(project(args.rules.read_bytes(), args.source_set), indent=2, allow_nan=False) + '\n').encode()
    if args.check:
        check(args.output.read_bytes() == output, 'retail_abilities_projection_changed')
    else:
        args.output.write_bytes(output)
    count = 'eight' if args.source_set == source_sets.V212 else 'six'
    print(f'retail abilities: {count} command definitions, six mode/side lists, effects disabled')


if __name__ == '__main__':
    main()
