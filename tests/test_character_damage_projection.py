"""Incoming damage policy must carry the selected original mode and exact profile."""
import json
from pathlib import Path
import runpy
import unittest


class CharacterDamageProjectionTests(unittest.TestCase):
    def setUp(self):
        path = Path(__file__).resolve().parents[1] / 'tools/extraction/project-retail-character-damage-rules.py'
        self.assertTrue(path.is_file())
        self.project = runpy.run_path(str(path))['project_rules']
        self.spawn = {'maps': [{'name': 'invented'}], 'match_profile': {'game_type': 2},
                      'source': json.dumps({'game_rules_source': {'sha256': 'b'*64,
                          'rules_json_pointer': '/synthetic/rules'}})}
        self.source = {'sha256': 'b'*64, 'rules_json_pointer': '/synthetic/rules'}

    def test_preserves_fraction_and_exact_selected_source(self):
        output = self.project({'FriendlyFireDamageMultiplier': 0.375}, self.source,
                              self.spawn, 'a'*64, 'c'*64)
        self.assertEqual(output['friendly_fire_multiplier'], 0.375)
        self.assertEqual(output['game_type'], 2)
        self.assertEqual(output['provenance']['spawn_catalog_sha256'], 'a'*64)
        self.assertEqual(output['provenance']['json_pointer'],
                         '/synthetic/rules/FriendlyFireDamageMultiplier')

    def test_a_level_table_binds_the_spawn_by_map_and_score_not_its_recorded_pointer(self):
        rules = {'FriendlyFireDamageMultiplier': 0.5, 'StartingPointsTeam0': 700, 'StartingPointsTeam1': 600}
        self.spawn['match_profile']['maximum_points'] = [700, 600]
        source = {'sha256': 'e'*64, 'rules_json_pointer': '/synthetic/levels/GameLevelData2/rules'}
        output = self.project(rules, source, self.spawn, 'a'*64, 'c'*64, 'invented')
        self.assertEqual(output['provenance']['json_pointer'],
                         '/synthetic/levels/GameLevelData2/rules/FriendlyFireDamageMultiplier')
        self.assertEqual(output['provenance']['level_name'], 'invented')
        with self.assertRaisesRegex(ValueError, 'level'):
            self.project(rules, source, self.spawn, 'a'*64, 'c'*64, 'foreign')
        rules['StartingPointsTeam0'] = 701
        with self.assertRaisesRegex(ValueError, 'score'):
            self.project(rules, source, self.spawn, 'a'*64, 'c'*64, 'invented')

    def test_interdiction_reads_its_level_table(self):
        rules = {'FriendlyFireDamageMultiplier': 0.25, 'StartingPointsTeam0': 700, 'StartingPointsTeam1': 700}
        self.spawn['match_profile'] = {'game_type': 5, 'maximum_points': [700, 700]}
        output = self.project(rules, self.source, self.spawn, 'a'*64, 'c'*64, 'invented')
        self.assertEqual((output['game_type'], output['friendly_fire_multiplier']), (5, 0.25))
        self.spawn['match_profile']['game_type'] = 6
        with self.assertRaisesRegex(ValueError, 'mode'):
            self.project(rules, self.source, self.spawn, 'a'*64, 'c'*64, 'invented')

    def test_escalation_checks_all_three_starting_scores(self):
        rules = {'FriendlyFireDamageMultiplier': 0.25, **{f'StartingPointsTeam{team}': 80 for team in range(3)}}
        self.spawn['match_profile'] = {'game_type': 4, 'maximum_points': [80, 80, 80]}
        output = self.project(rules, self.source, self.spawn, 'a'*64, 'c'*64, 'invented')
        self.assertEqual((output['game_type'], output['friendly_fire_multiplier']), (4, 0.25))
        rules['StartingPointsTeam2'] = 81
        with self.assertRaisesRegex(ValueError, 'score'):
            self.project(rules, self.source, self.spawn, 'a'*64, 'c'*64, 'invented')

    def test_rejects_foreign_rules_and_nonfinite_or_boolean_values(self):
        self.source['sha256'] = 'd'*64
        with self.assertRaisesRegex(ValueError, 'source'):
            self.project({'FriendlyFireDamageMultiplier': 0.375}, self.source, self.spawn, 'a'*64, 'c'*64)
        self.source['sha256'] = 'b'*64
        for value in (True, float('nan'), float('inf'), -1):
            with self.assertRaises(ValueError):
                self.project({'FriendlyFireDamageMultiplier': value}, self.source, self.spawn, 'a'*64, 'c'*64)

    def test_the_settings_pin_comes_from_the_spawn_builder_for_each_set(self):
        tools = Path(__file__).resolve().parents[1] / 'tools/extraction'
        damage = runpy.run_path(str(tools / 'project-retail-character-damage-rules.py'))
        builder = runpy.run_path(str(tools / 'build-retail-spawn-catalog.py'))
        sets = damage['source_sets']
        self.assertEqual(damage['settings_sha256'](builder, sets.V212), builder['V212_SETTINGS_SHA256'])
        self.assertEqual(damage['settings_sha256'](builder, sets.V1), builder['SETTINGS_SHA256'])
        self.assertNotEqual(builder['V212_SETTINGS_SHA256'], builder['SETTINGS_SHA256'])
