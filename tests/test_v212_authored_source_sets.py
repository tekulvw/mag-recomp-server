"""SYNTHETIC source-set selection for the authored objective and spawn extraction tools.

Invented archives and identities only; real identities are compared as strings.
"""
import copy
import hashlib
import importlib.util
import json
from pathlib import Path
import runpy
import struct
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
TOOLS = ROOT / 'tools/extraction'
sys.path.insert(0, str(TOOLS))
import source_sets  # noqa: E402

V1, V212 = source_sets.V1, source_sets.V212


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def archive(resources):
    payloads = [('\n'.join(resources) + '\n').encode(), *resources.values()]
    count = len(payloads)
    toc = 32 + 30 * count + 2 * count
    raw = bytearray(struct.pack('>4sI4sIIIII', b'PSAR', 0x10003, b'zlib', toc, 30, count, 65536, 0))
    offset = toc
    for i, value in enumerate(payloads):
        raw.extend(bytes(16) + struct.pack('>I', i) + len(value).to_bytes(5, 'big') + offset.to_bytes(5, 'big'))
        offset += len(value)
    for value in payloads:
        raw.extend(len(value).to_bytes(2, 'big'))
    raw.extend(b''.join(payloads))
    return bytes(raw)


def module(name):
    spec = importlib.util.spec_from_file_location(name.replace('-', '_'), TOOLS / name)
    loaded = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(loaded)
    return loaded


class PinnedSets(unittest.TestCase):
    """Swap invented identities into the sets for one test."""

    def setUp(self):
        self.saved = copy.deepcopy(source_sets.SOURCE_SETS), copy.deepcopy(source_sets.LEVEL_CLVS)
        self.clv = b'invented clv'
        self.level = archive({'/run/mag/ps3/levels/invented_map/invented_map.clv': self.clv})
        source_sets.SOURCE_SETS[V212]['roles']['level:invented_map'] = source_sets.role(sha(self.level), 'derived', 'x')
        source_sets.LEVEL_CLVS[V212]['invented_map'] = sha(self.clv)

    def tearDown(self):
        source_sets.SOURCE_SETS.clear()
        source_sets.SOURCE_SETS.update(self.saved[0])
        source_sets.LEVEL_CLVS.clear()
        source_sets.LEVEL_CLVS.update(self.saved[1])


class LevelIdentityTests(PinnedSets):
    def test_every_2_12_level_role_pins_its_clv_and_v1_pins_none_here(self):
        roles = {name[6:] for name in self.saved[0][V212]['roles'] if name.startswith('level:')}
        self.assertEqual(roles, set(self.saved[1][V212]))
        for digest in self.saved[1][V212].values():
            self.assertRegex(digest, '^[0-9a-f]{64}$')
        with self.assertRaisesRegex(ValueError, 'pins no CLV'):
            source_sets.level_clv(V1, 'mag_canal_final')

    def test_spawn_reader_refuses_another_level_or_clv_under_2_12(self):
        check = runpy.run_path(str(TOOLS / 'extract-retail-spawns.py'))['check_level']
        check(V212, 'invented_map', self.level, self.clv)
        with self.assertRaisesRegex(ValueError, 'level:invented_map: input is not the retail-v2.12 source'):
            check(V212, 'invented_map', self.level + b'x', self.clv)
        with self.assertRaisesRegex(ValueError, 'CLV is not the retail-v2.12 source'):
            check(V212, 'invented_map', self.level, b'other clv')
        with self.assertRaisesRegex(ValueError, 'pins no level archive'):
            check(V212, 'unlisted_map', self.level, self.clv)
        check(V1, 'unlisted_map', b'any', b'any')  # v1.0 levels stay pinned by their tools

    def test_volume_extraction_checks_levels_and_records_the_set(self):
        volumes = runpy.run_path(str(TOOLS / 'extract-retail-objective-volumes.py'))
        with tempfile.TemporaryDirectory() as directory:
            disc = Path(directory)
            levels = disc / 'PS3_GAME/USRDIR/run/mag/ps3/levels'
            levels.mkdir(parents=True)
            (levels / 'invented_map.psarc').write_bytes(self.level)
            with patch.dict(volumes['extract'].__globals__,
                            project_level=lambda *args: {'objectives': [], 'counts': {'objectives': 0, 'triggers': 0}}):
                result = volumes['extract'](disc, source_set=V212)
                self.assertEqual(result['source_set'], V212)
                self.assertNotIn('source_set', volumes['extract'](disc, source_set=V1))
                (levels / 'invented_map.psarc').write_bytes(archive({
                    '/run/mag/ps3/levels/invented_map/invented_map.clv': b'changed clv'}))
                with self.assertRaisesRegex(ValueError, 'level:invented_map'):
                    volumes['extract'](disc, source_set=V212)


class GameArchiveTests(PinnedSets):
    def settings(self):
        return ('GameCreationPropertiesTable={m_gameCreationTypes={Invented={GameCreationType={'
                'm_gameType="GameType64",m_minPlayers=2,m_maxPlayers=64,m_gameLevels={'
                'GameLevelData0={GameLevelData={m_levelName="invented_map",m_displayName="Invented",'
                'm_owningFaction="FactionTypeBlack",m_gameRules={StartingPointsTeam0=10,StartingPointsTeam1=9,'
                'SpawnIntervalTeam0=10,SpawnIntervalTeam1=10,SpawnInitialDelayTeam0=10,'
                'SpawnInitialDelayTeam1=10}}}}}}}}').encode()

    def test_spawn_builder_reads_only_the_selected_sets_game_archive(self):
        builder = module('build-retail-spawn-catalog.py')
        raw = self.settings()
        game = archive({'/run/mag/ps3/settings/gameproperties.zpr': raw})
        source_sets.SOURCE_SETS[V212]['roles']['game_archive']['sha256'] = sha(game)
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / 'game.psarc'
            path.write_bytes(game)
            with patch.object(builder, 'GAME_ARCHIVE_SHA256', sha(game)):
                # The same bytes pinned as v1.0 and read as 2.12 with a foreign settings pin.
                with self.assertRaisesRegex(SystemExit, 'gameproperties'):
                    builder.extract(Path(directory), path, 'invented_map', V212)
            with patch.object(builder, 'V212_SETTINGS_SHA256', sha(raw)):
                with self.assertRaisesRegex(SystemExit, 'retail-v1.0'):
                    builder.extract(Path(directory), path, 'invented_map', V1)
                x = builder.extractor()
                seen = []

                def extract_map(level, info, source_set):
                    seen.append(source_set)
                    raise ValueError('stop after the level check')
                with patch.object(builder, 'extractor', return_value=x), \
                        patch.object(x, 'extract_map', side_effect=extract_map):
                    with self.assertRaisesRegex(SystemExit, 'stop after the level check'):
                        builder.extract(Path(directory), path, 'invented_map', V212)
                self.assertEqual(seen, [V212])
        self.assertEqual(builder.game_identities(V1), (builder.GAME_ARCHIVE_SHA256, builder.SETTINGS_SHA256))
        self.assertEqual(builder.GAME_ARCHIVE_SHA256, self.saved[0][V1]['roles']['game_archive']['sha256'])

    def test_sabotage_profile_takes_2_12_level_identities_from_the_set(self):
        sabotage = runpy.run_path(str(TOOLS / 'project-retail-sabotage-objectives.py'))
        name = 'mag_kennicott_final'
        v1, v212 = sabotage['map_profile'](name), sabotage['map_profile'](name, V212)
        self.assertEqual(v212['level_sha256'], self.saved[0][V212]['roles']['level:' + name]['sha256'])
        self.assertEqual(v212['clv_sha256'], self.saved[1][V212][name])
        self.assertNotEqual(v1['level_sha256'], v212['level_sha256'])
        self.assertEqual({k: v for k, v in v1.items() if not k.endswith('sha256')},
                         {k: v for k, v in v212.items() if not k.endswith('sha256')})
        self.assertEqual(sabotage['build_inputs'](V212)[0], self.saved[0][V212]['roles']['game_archive']['sha256'])
        self.assertEqual(sabotage['build_inputs'](V1), (sabotage['GAME_SHA'], sabotage['MEMBERS']))


class CommandLineTests(unittest.TestCase):
    def test_every_ported_tool_requires_an_explicit_source_set(self):
        for name in ('extract-retail-spawns.py', 'build-retail-spawn-catalog.py', 'extract-retail-domination.py',
                     'extract-retail-objective-volumes.py', 'project-retail-sabotage-objectives.py'):
            with self.subTest(tool=name):
                result = subprocess.run([sys.executable, '-B', str(TOOLS / name), '--disc', '/unused',
                                         '--game-archive', '/unused', '--output', '/unused'],
                                        capture_output=True, text=True)
                self.assertEqual(result.returncode, 2)
                self.assertIn('--source-set', result.stderr)


class SquadObjectiveListTests(unittest.TestCase):
    def test_lists_are_addressed_by_team_platoon_and_squad(self):
        sabotage = runpy.run_path(str(TOOLS / 'project-retail-sabotage-objectives.py'))
        lists = sabotage['squad_objective_lists']
        clv = type('Clv', (), {})

        def fake_clv(raw):
            table = clv()
            table.tables = lambda name: {
                'InstanceProperties': [{'preceding_token': 1, 'fields': [{'name': 'Name', 'value': '0x000000aa'}]},
                                       {'preceding_token': 2, 'fields': [{'name': 'Name', 'value': '0x000000bb'}]}],
                'PlatoonProperties': [{'name_token': 1, 'fields': [{'name': 'Team', 'value': 1},
                                                                   {'name': 'ID', 'value': 2}]}],
                'SquadObjectiveListPropTable': [{'name_token': 2, 'fields': []}]}[name]
            return table
        entry = {'fields': [{'name': 'Objective', 'value': '0x00000010'}, {'name': 'Order', 'value': 3}]}
        decoded = [{'name': 'Platoon', 'value': '0x000000aa'}, {'name': 'Squad', 'value': 1},
                   {'name': 'SquadObjectives', 'value': None, 'decoded_value': [entry, entry]}]
        globals_ = lists.__globals__
        with patch.dict(globals_, register=lambda *args: None, decoded_fields=lambda *args: decoded), \
                patch.object(runpy, 'run_path', return_value={'retail_clv': fake_clv}):
            rows = lists(b'unused')
        self.assertEqual(rows, [{'team': 1, 'platoon': 2, 'squad': 1, 'squad_index': 25,
                                 'entries': [{'objective_token': '0x00000010', 'order': 3}] * 2}])


if __name__ == '__main__':
    unittest.main()
