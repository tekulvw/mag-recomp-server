import json
from pathlib import Path
import runpy
import unittest


tool = runpy.run_path(str(Path(__file__).resolve().parents[1] / 'tools/extraction/project-retail-abilities.py'))


def project_with(modifier):
    resources = {}
    global_table = {'CommandGlobalCoolDown_ms': 200, 'StrategicGlobalCoolDown_ms': 300}
    members = (
        ('strategic_blockade_properties', 'StrategicBlockadePropsTable', modifier),
        ('strategic_rapid_redeploy_properties', 'StrategicRapidRedeployPropsTable', '-.25f'),
        ('strategic_sensor_sweep_properties', 'StrategicSensorSweepPropsTable', None),
    )
    for side in ('Attacker', 'Defender'):
        for count in (64, 128, 256):
            global_table[f'{side}SquadCommandTypes{count}'] = {}
            global_table[f'{side}PlatoonCommandTypes{count}'] = {}
            global_table[f'{side}StrategicTypes{count}'] = (
                {'Element0': {'element': 'kStrategicTypeBlockade' if side == 'Attacker'
                              else 'kStrategicTypeRapidRedeploy'}} if count == 256 else {}
            )
    def add(member, key, value):
        resources[f'scripts/abilities/{member}.zpr'] = {
            'parameters': {key: value}, 'sha256': 'a1' * 32,
        }
    add('global_ability_properties', 'GlobalAbilityProps', global_table)
    for stem in tool['COMMANDS'].values():
        add(stem, 'TestCommandTable', {'CoolDown_ms': 200, 'Delay_ms': 10})
    for stem, key, modifier_value in members:
        values = {'CoolDown_ms': 500, 'Duration_ms': 400}
        if modifier_value is not None:
            values['Modifier'] = modifier_value
        add(stem, key, values)
    return tool['project'](json.dumps({
        'schema_version': 1, 'application_id': 20231, 'source_archive_sha256': 'b2' * 32,
        'resources': resources,
    }).encode())


class StrategicProjectionTests(unittest.TestCase):
    def test_preserves_signed_wave_scalars_and_source_members(self):
        projected = project_with('.375f')
        commands = {p['ability']: p for p in projected['strategic']}
        self.assertEqual(commands['Blockade']['spawn_interval_modifier'], 0.375)
        self.assertEqual(commands['RapidRedeploy']['spawn_interval_modifier'], -0.25)
        self.assertEqual(commands['RapidRedeploy']['source_sha256'], 'a1' * 32)
        self.assertNotIn('spawn_interval_modifier', commands['SensorSweep'])

    def test_missing_invalid_or_wrong_sign_scalar_fails_closed(self):
        for value in (None, '1/2', '-.25f', True, 'nanf'):
            with self.subTest(value=value):
                with self.assertRaisesRegex(ValueError, 'strategic_spawn_modifier'):
                    project_with(value)


def listed(prefix, *names):
    return {f'Element{index}': {'element': prefix + name} for index, name in enumerate(names)}


def v212_source(**changes):
    """A synthetic 2.12 rules catalog; its lists and numbers are not the game's."""
    empty = {'SquadCommandTypes': {}, 'PlatoonCommandTypes': {}, 'StrategicTypes': {}}
    def game_type(name, attackers=empty, defenders=empty):
        return {'GameTypeAbilities': {'m_gameType': name, 'm_teamOverride': 'kOverrideNone', 'm_teamAbilities': {
            'TeamAbilities0': {'TeamAbilities': attackers}, 'TeamAbilities1': {'TeamAbilities': defenders}}}}
    command = 'kAbilityActionType'
    attackers = {'SquadCommandTypes': listed(command, 'ReconUAV'), 'PlatoonCommandTypes': listed(command, 'Sensor'),
                 'StrategicTypes': listed('kStrategicType', 'SensorSweep')}
    defenders = {**empty, 'SquadCommandTypes': listed(command, 'MortarBarrage', 'ClusterBomb')}
    table = {'CommandGlobalCoolDown_ms': 200, 'StrategicGlobalCoolDown_ms': 300, 'm_gameTypeAbilities': {
        f'GameTypeAbilities{index}': row for index, row in enumerate((
            game_type('GameType128', defenders, empty), game_type('GameTypeOther', attackers, attackers),
            game_type('GameType64'), game_type('GameType256', attackers, defenders)))}}
    resources = {}
    def add(member, key, value):
        resources[f'scripts/abilities/{member}.zpr'] = {'parameters': {key: value}, 'sha256': 'a1' * 32}
    add('global_ability_properties', 'GlobalAbilityProps', table)
    for _, stem in tool['V212_COMMANDS'].values():
        add(stem, 'TestCommandTable', {'CoolDown_ms': 200, 'InitCoolDown_ms': changes.get('initial', 0),
                                       'Delay_ms': 10})
    add('strategic_sensor_sweep_properties', 'StrategicSensorSweepPropsTable', {
        'CoolDown_ms': 500, 'InitCoolDown_ms': 0, 'Duration_ms': 400, 'PropsVec': {'StrategicSensorSweepProps0': {
            'StrategicSensorSweepProps': {'DetectionDuration': changes.get('sweep', 5)}}}})
    table['m_gameTypeAbilities']['GameTypeAbilities3']['GameTypeAbilities']['m_teamOverride'] = changes.get(
        'override', 'kOverrideNone')
    return {'schema_version': 1, 'application_id': 20231, 'resources': resources,
            'source_archive_sha256': changes.get('archive', tool['source_sets'].identity('retail-v2.12', 'game_archive'))}


class V212AbilityProjectionTests(unittest.TestCase):
    def setUp(self):
        # The synthetic catalog cannot have the pinned identity of the real one.
        sets = tool['source_sets']
        original = sets.check
        sets.check = lambda *_: None
        self.addCleanup(setattr, sets, 'check', original)

    def project(self, **changes):
        return tool['project'](json.dumps(v212_source(**changes)).encode(), 'retail-v2.12')

    def test_reads_lists_by_game_type_not_by_position(self):
        projected = self.project()
        self.assertEqual(projected['schema_version'], 2)
        self.assertEqual([row['ability'] for row in projected['commands']], list(tool['V212_COMMANDS']))
        modes = {(row['players'], row['side']): row for row in projected['modes']}
        self.assertEqual(len(modes), 6)
        self.assertEqual(modes[256, 'attacker'], {'players': 256, 'side': 'attacker', 'squad': ['ReconUav'],
                                                  'platoon': ['Sensor'], 'strategic': ['SensorSweep']})
        self.assertEqual(modes[256, 'defender']['squad'], ['MortarBarrage', 'ClusterBomb'])
        self.assertEqual(modes[64, 'attacker']['squad'], [])

    def test_refuses_rules_the_worker_does_not_apply(self):
        for changes, message in (({'initial': 5}, 'initial_cooldown'), ({'sweep': 8}, 'sweep_duration'),
                                 ({'override': 'kOverrideDefenders'}, 'team_override'),
                                 ({'archive': 'b2' * 32}, 'wrong_v212_game_archive')):
            with self.subTest(changes=changes), self.assertRaisesRegex(ValueError, message):
                self.project(**changes)

    def test_refuses_another_builds_catalog(self):
        self.doCleanups()
        with self.assertRaisesRegex(ValueError, 'not the retail-v2.12 source'):
            tool['project'](json.dumps(v212_source()).encode(), 'retail-v2.12')
