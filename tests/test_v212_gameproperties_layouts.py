"""Invented game-property and settings layouts: v1.0 keeps a mode's rules on the mode, 2.12 copies
them into each of the mode's levels. No original resources are used."""
import hashlib
import json
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

TOOLS = Path(__file__).resolve().parents[1] / 'tools'
RULES = {'StartingPointsTeam0': 900, 'StartingPointsTeam1': 800, 'SpawnIntervalTeam0': 18000,
         'SpawnIntervalTeam1': 19000, 'SpawnInitialDelayTeam0': 32000, 'SpawnInitialDelayTeam1': 21000}


def lua(rules):
    return '{' + ','.join(f'{key}={value}' for key, value in rules.items()) + '}'


def per_level(second=None):
    levels = ''.join('GameLevelData%d={GameLevelData={m_levelName="invented_%d",m_gameRules=%s}},' % (i, i, lua(rules))
                     for i, rules in enumerate([RULES, second or RULES]))
    return ('GameCreationPropertiesTable={m_gameCreationTypes={Invented={GameCreationType={'
            'm_gameType="GameType128",m_minPlayers=90,m_maxPlayers=128,m_gameLevels={' + levels + '}}}}}').encode()


class GamePropertiesLayouts(unittest.TestCase):
    def test_spawn_rules_read_the_identical_per_level_copies(self):
        api = runpy.run_path(str(TOOLS / 'extraction/build-retail-spawn-catalog.py'))
        original = api['original_rules']
        v1 = ('GameCreationPropertiesTable={m_gameCreationTypes={Invented={GameCreationType={'
              'm_gameType="GameType128",m_minPlayers=90,m_maxPlayers=128,m_gameRules=' + lua(RULES) + '}}}}').encode()
        results = {}
        for name, raw in (('v1', v1), ('v212', per_level())):
            with patch.dict(original.__globals__, SETTINGS_SHA256=hashlib.sha256(raw).hexdigest()):
                results[name] = original(raw, 'GameType128')
        self.assertEqual(results['v1'][0], results['v212'][0])
        self.assertEqual(results['v1'][1]['rules_json_pointer'],
                         '/GameCreationPropertiesTable/m_gameCreationTypes/Invented/GameCreationType/m_gameRules')
        self.assertEqual(results['v212'][1]['rules_json_pointer'], '/GameCreationPropertiesTable/m_gameCreationTypes/'
                         'Invented/GameCreationType/m_gameLevels/GameLevelData0/GameLevelData/m_gameRules')
        differing = per_level(dict(RULES, StartingPointsTeam0=901))
        with patch.dict(original.__globals__, SETTINGS_SHA256=hashlib.sha256(differing).hexdigest()):
            with self.assertRaisesRegex(SystemExit, 'differ'):
                original(differing, 'GameType128')

    def test_a_named_level_reads_its_own_table_not_the_first_copy(self):
        original = runpy.run_path(str(TOOLS / 'extraction/build-retail-spawn-catalog.py'))['original_rules']
        raw = per_level(dict(RULES, StartingPointsTeam0=901))
        digest = hashlib.sha256(raw).hexdigest()
        profile, source = original(raw, 'GameType128', 'invented_1', digest)
        self.assertEqual(profile['maximum_points'], [901, 800])
        self.assertEqual(source['rules_json_pointer'], '/GameCreationPropertiesTable/m_gameCreationTypes/'
                         'Invented/GameCreationType/m_gameLevels/GameLevelData1/GameLevelData/m_gameRules')
        self.assertEqual(original(raw, 'GameType128', 'invented_0', digest)[0]['maximum_points'], [900, 800])
        with self.assertRaisesRegex(SystemExit, 'selected level'):
            original(raw, 'GameType128', 'invented_9', digest)
        with self.assertRaisesRegex(SystemExit, 'gameproperties'):
            original(raw, 'GameType128', 'invented_1', 'f' * 64)

    def test_sabotage_runtime_rules_read_either_layout(self):
        match = runpy.run_path(str(TOOLS / 'extraction/project-retail-objective-runtime.py'))['match_rules']
        authored = {'EndGameDelay': 15000, 'MajorVictoryPercent': 70}
        def rules(creation):
            return {'resources': {'settings/gameproperties.zpr': {'sha256': 'a' * 64, 'parameters': {
                'GameCreationPropertiesTable': {'m_gameCreationTypes': {'Invented': {'GameCreationType': creation}}}}}}}
        v1, pointer1 = match(rules({'m_gameType': 'GameType64', 'm_gameRules': authored}))
        levels = {f'GameLevelData{i}': {'GameLevelData': {'m_gameRules': dict(authored)}} for i in range(3)}
        v212, pointer2 = match(rules({'m_gameType': 'GameType64', 'm_gameLevels': levels}))
        self.assertEqual(v1, v212)
        self.assertTrue(pointer2['game_rules_json_pointer'].endswith('/m_gameLevels/GameLevelData0/GameLevelData/m_gameRules'))
        levels['GameLevelData2']['GameLevelData']['m_gameRules']['EndGameDelay'] = 1
        with self.assertRaises(ValueError):
            match(rules({'m_gameType': 'GameType64', 'm_gameLevels': levels}))

    def test_level_settings_allow_a_nested_rule_table(self):
        settings = runpy.run_path(str(TOOLS / 'extraction/extract-retail-spawns.py'))['catalog_settings']
        text = ('m_gameType="GameType64"\nGameLevelData={m_levelName="invented_map",m_displayName="Invented",'
                'm_owningFaction="FactionTypeGreen",m_gameRules={EndGameDelay=1}}')
        rows = settings(text)
        self.assertEqual([(row['map'], row['display_name'], row['owner_faction_enum']) for row in rows],
                         [('invented_map', 'Invented', 'FactionTypeGreen')])

    def test_domination_control_knows_the_new_abilities(self):
        abilities = runpy.run_path(str(TOOLS / 'extraction/project-retail-domination-control.py'))['ABILITIES']
        self.assertEqual(abilities['MortarBarrage'], 'mortar_barrage')
        self.assertEqual(abilities['ReconUAV'], 'recon_uav')

    def test_firearm_assist_reads_the_renamed_timeout_once(self):
        script = TOOLS / 'project-retail-firearm-assist-rules.py'
        member = 'settings/magrootsettings.lua'
        def run(value):
            pointers = {f'/$lua_table/0/value/{key}': str(number) for key, number in value.items()}
            source = {'schema_version': 1, 'application_id': 20231, 'resources': {member: {
                'member': member, 'bytes': 9, 'sha256': 'b' * 64, 'source_literals': pointers,
                'parameters': {'$lua_table': [{'key': 'MAGCharacterStats', 'value': value}]}}}}
            with tempfile.TemporaryDirectory() as directory:
                raw, out = Path(directory) / 'in.json', Path(directory) / 'out.json'
                raw.write_text(json.dumps(source))
                result = subprocess.run([sys.executable, str(script), '--retail-rules', str(raw), '--out', str(out)],
                                        capture_output=True, text=True)
                return result.returncode, json.loads(out.read_text()) if out.exists() else None
        self.assertEqual(run({'CharacterAssistTimeoutMs': 700, 'VehicleAssistTimeoutMs': 900}),
                         (0, {'schema_version': 1, 'application_id': 20231, 'assist_timeout_ms': 700}))
        self.assertEqual(run({'AssistTimeoutMs': 700})[0], 0)
        self.assertNotEqual(run({'AssistTimeoutMs': 700, 'CharacterAssistTimeoutMs': 700})[0], 0)


if __name__ == '__main__':
    unittest.main()
