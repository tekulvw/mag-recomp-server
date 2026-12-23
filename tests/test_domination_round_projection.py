"""Synthetic score rules and source joins for the Domination round setup."""
import json
from pathlib import Path
import runpy
import tempfile
import unittest
from unittest.mock import patch


class RoundProjectionTests(unittest.TestCase):
    def setUp(self):
        path = Path(__file__).resolve().parents[1] / 'tools/extraction/project-retail-domination-round.py'
        self.assertTrue(path.is_file(), 'round projector is missing')
        self.project = runpy.run_path(str(path))['project_rules']
        self.source = {'sha256': 'a' * 64, 'rules_json_pointer': '/rules/example'}
        self.spawn = {
            'source': json.dumps({'game_rules_source': self.source}),
            'match_profile': {'game_type': 2, 'maximum_points': [700, 600]},
            'maps': [{'name': 'invented'}],
        }
        self.objectives = {'game_type': 2, 'map_name': 'invented', 'source': {
            'authored_catalog_sha256': 'b' * 64,
        }}
        self.rules = {'StartingPointsTeam0': 700, 'StartingPointsTeam1': 600,
                      'MajorVictoryPercent': 43, 'EndGameDelay': 1700}

    def test_carries_rules_and_exact_source_hashes(self):
        result = self.project(self.rules, self.source, self.spawn, self.objectives, 'c' * 64)
        self.assertEqual(result['starting_points'], [700, 600])
        self.assertEqual(result['major_victory_percent'], 43)
        self.assertEqual(result['end_game_delay_ms'], 1700)
        self.assertEqual(result['spawn_catalog_sha256'], 'c' * 64)
        self.assertEqual(result['game_rules_json_pointer'], '/rules/example')

    def test_reads_the_source_sets_own_settings_through_the_spawn_builder(self):
        """The projector takes the settings pin and the rule table from the spawn builder as it is."""
        path = Path(__file__).resolve().parents[1] / 'tools/extraction/project-retail-domination-round.py'
        tool = runpy.run_path(str(path))
        builder = runpy.run_path(str(path.with_name('build-retail-spawn-catalog.py')))
        member, calls = '/run/mag/ps3/settings/gameproperties.zpr', []

        class Archive:
            names = [member]

            def __init__(self, raw):
                pass

            def extract(self, index):
                return b'rules'

        def original_rules(settings, mode, level, pin):
            calls.append((settings, mode, level, pin))
            return None, self.source

        stubs = {'build-retail-spawn-catalog.py': {
            'game_identities': builder['game_identities'], 'original_rules': original_rules,
            'extractor': lambda: type('X', (), {'Psarc': Archive})}, 'extract-item-catalog.py': {
            'normalize': lambda value: value, 'Parser': lambda text, name: type(
                'P', (), {'parse': lambda self_: {'rules': {'example': self.rules}}})()}}
        space = tool['project'].__globals__
        with tempfile.NamedTemporaryFile() as game, \
                patch.dict(space, runpy=type('R', (), {'run_path': lambda path: stubs[Path(path).name]})), \
                patch.object(space['source_sets'], 'check'):
            for source_set, level in ((space['source_sets'].V212, 'invented'), (space['source_sets'].V1, None)):
                result = tool['project'](Path(game.name), json.dumps(self.spawn).encode(),
                                         json.dumps(self.objectives).encode(), source_set)
                self.assertEqual(result['starting_points'], [700, 600])
                self.assertEqual(calls.pop(), (b'rules', 'GameType256', level, builder['game_identities'](source_set)[1]))

    def test_rejects_cross_map_rules_and_noninteger_score(self):
        self.objectives['map_name'] = 'foreign'
        with self.assertRaisesRegex(ValueError, 'map'):
            self.project(self.rules, self.source, self.spawn, self.objectives, 'c' * 64)
        self.objectives['map_name'] = 'invented'
        self.rules['StartingPointsTeam0'] = 700.5
        with self.assertRaisesRegex(ValueError, 'integer'):
            self.project(self.rules, self.source, self.spawn, self.objectives, 'c' * 64)
