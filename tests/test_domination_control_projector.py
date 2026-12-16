import copy
import hashlib
import json
from pathlib import Path
import runpy
import sys
import tempfile
import unittest


TOOLS = Path(__file__).resolve().parents[1] / 'tools' / 'extraction'
PROJECT = runpy.run_path(str(TOOLS / 'project-retail-domination-control.py'))
sys.path.insert(0, str(TOOLS))
import source_sets  # noqa: E402


class DominationControlProjectorTests(unittest.TestCase):
    def test_else_and_callback_parameter_binding(self):
        script = b'''
function Synthetic(input, output)
  if (ZScript.Mission_GetObjectiveState(input) == ZScript.ObjectiveState.kObjectiveStateCompleted) then
    ZScript.Mission_SetObjectiveState(output, ZScript.Caller, ZScript.ObjectiveState.kObjectiveStateLocked)
  else
    ZScript.Mission_SetObjectiveState(output, nil, ZScript.ObjectiveState.kObjectiveStateDeactivated)
  end
end
'''
        scripts = {'synthetic.lua': PROJECT['parse_script'](script)}
        entry = PROJECT['project_entry']({
            'member': 'synthetic.lua',
            'function': 'Synthetic',
            'delay_ms': 287,
            'parameters': [
                {'Object': '0x00000007', 'Number': 0},
                {'Object': '0x00000009', 'Number': 0},
            ],
        }, scripts, {7, 9})
        self.assertEqual(entry['delay_ms'], 287)
        self.assertEqual([rule['conditions'][0] for rule in entry['rules']], [
            {'objective_token': 7, 'state': 'completed', 'equal': True},
            {'objective_token': 7, 'state': 'completed', 'equal': False},
        ])
        self.assertEqual([rule['commands'][0] for rule in entry['rules']], [
            {'kind': 'set_state', 'objective_token': 9, 'state': 'locked', 'caller': 'original'},
            {'kind': 'set_state', 'objective_token': 9, 'state': 'deactivated', 'caller': 'none'},
        ])

    def test_rejects_unrecognized_statement_and_out_of_bounds_source(self):
        with self.assertRaisesRegex(ValueError, 'Unsupported callback statement'):
            PROJECT['parse_script'](b'function Synthetic(a)\nUnexpected(a)\nend')
        with self.assertRaisesRegex(ValueError, 'exceeds parser bound'):
            PROJECT['parse_script'](b' ' * 65_537)

    def test_rejects_forged_callback_fingerprint(self):
        class Archive:
            names = ['synthetic.lua']

            def extract(self, member):
                self.last_member = member
                return b'changed contents'

        archive = Archive()
        digest = hashlib.sha256(b'original contents').hexdigest()
        with self.assertRaisesRegex(ValueError, 'fingerprint mismatch'):
            PROJECT['parse_members'](archive, {'synthetic.lua': digest})
        self.assertEqual(archive.last_member, 1)


class DominationControlSourceSetTests(unittest.TestCase):
    """SYNTHETIC: invented archive bytes and metadata; the 2.12 game archive role is repinned."""

    def setUp(self):
        self.saved = copy.deepcopy(source_sets.SOURCE_SETS)
        self.game = b'invented 2.12 script archive'
        source_sets.SOURCE_SETS[source_sets.V212]['roles']['game_archive']['sha256'] = \
            hashlib.sha256(self.game).hexdigest()

    def tearDown(self):
        source_sets.SOURCE_SETS.clear()
        source_sets.SOURCE_SETS.update(self.saved)

    def metadata(self, **changes):
        maps = [{'map': {'map': name}, 'source': {'archive_sha256': source_sets.identity(
            source_sets.V212, 'level:' + name)}} for name in ('mag_baku_final', 'mag_canal_final', 'mag_unalaska_final')]
        value = {'format': 'mag_retail_domination_map_metadata', 'schema_version': 1, 'mode_enum': 'GameType256',
                 'source_archive_sha256': hashlib.sha256(self.game).hexdigest(), 'script_sources_sha256': {},
                 'maps': maps}
        value.update(changes)
        return value

    def render(self, metadata, game=None):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / 'metadata.json').write_text(json.dumps(metadata))
            (root / 'game.psarc').write_bytes(self.game if game is None else game)
            return PROJECT['render'](root / 'metadata.json', root / 'game.psarc', source_sets.V212)

    def test_2_12_refuses_v1_inputs_and_other_levels(self):
        with self.assertRaisesRegex(ValueError, 'game_archive: input is not the retail-v2.12 source'):
            self.render(self.metadata(), game=b'other bytes')
        v1_archive = source_sets.identity(source_sets.V1, 'game_archive')
        with self.assertRaisesRegex(ValueError, 'not projected over the retail-v2.12 game archive'):
            self.render(self.metadata(source_archive_sha256=v1_archive))
        named = self.metadata(rules_source={'rules': source_sets.identity(source_sets.V1, 'rules')})
        with self.assertRaisesRegex(ValueError, 'names a v1.0 identity'):
            self.render(named)
        moved = self.metadata()
        moved['maps'][1]['source']['archive_sha256'] = 'a' * 64
        with self.assertRaisesRegex(ValueError, 'mag_canal_final level archive is not the retail-v2.12 clean overlay'):
            self.render(moved)

    def test_2_12_ability_setters_parse(self):
        script = b'''
function Synthetic(input, platoon)
  if (ZScript.Mission_GetObjectiveState(input) == ZScript.ObjectiveState.kObjectiveStateCompleted) then
    ZScript.CommandAbility_Enable_MortarBarrage(platoon)
    ZScript.CommandAbility_Disable_ReconUAV(platoon)
  end
end
'''
        rules = PROJECT['parse_script'](script)['Synthetic'][1]
        self.assertEqual([(c['ability'], c['enabled']) for c in rules[0]['commands']],
                         [('mortar_barrage', True), ('recon_uav', False)])


if __name__ == '__main__':
    unittest.main()
