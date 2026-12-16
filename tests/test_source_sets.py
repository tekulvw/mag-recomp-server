"""SYNTHETIC source-set contracts: named build inputs, explicit selection, no cross-build fallback.

Only invented bytes are hashed; real identities are compared as strings.
"""
import copy
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
TOOLS = ROOT / 'tools/extraction'
sys.path.insert(0, str(TOOLS))
import source_sets  # noqa: E402


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


class SourceSetTests(unittest.TestCase):
    def setUp(self):
        self.saved = copy.deepcopy(source_sets.SOURCE_SETS)

    def tearDown(self):
        source_sets.SOURCE_SETS.clear()
        source_sets.SOURCE_SETS.update(self.saved)

    def test_sets_name_distinct_engines_archives_rules_and_maps(self):
        for role in ('engine', 'game_archive', 'rules', 'retail_maps'):
            with self.subTest(role=role):
                self.assertNotEqual(source_sets.identity('retail-v1.0', role), source_sets.identity('retail-v2.12', role))
        for name, row in source_sets.SOURCE_SETS.items():
            for role, entry in row['roles'].items():
                self.assertRegex(entry['sha256'], '^[0-9a-f]{64}$', f'{name} {role}')
                self.assertIn(entry['kind'], ('original', 'derived'))
                self.assertNotIn('/Users', json.dumps(entry))

    def test_missing_role_and_unknown_set_never_fall_back(self):
        with self.assertRaisesRegex(ValueError, 'has no level:mag_cosmodrome_final role'):
            source_sets.identity('retail-v1.0', 'level:mag_cosmodrome_final')
        with self.assertRaisesRegex(ValueError, 'Unknown source set'):
            source_sets.identity('retail-v1.1', 'engine')

    def test_check_names_the_other_build_when_inputs_are_crossed(self):
        invented = b'invented engine bytes'
        source_sets.SOURCE_SETS['retail-v1.0']['roles']['engine']['sha256'] = sha(invented)
        self.assertEqual(source_sets.check('retail-v1.0', 'engine', invented), sha(invented))
        with self.assertRaisesRegex(ValueError, 'not the retail-v2.12 source \\(it is the retail-v1.0 engine\\)'):
            source_sets.check('retail-v2.12', 'engine', invented)
        self.assertEqual(source_sets.set_of('engine', sha(invented)), 'retail-v1.0')
        self.assertIsNone(source_sets.set_of('engine', '0' * 64))

    def test_manifest_cli_resolves_roles_and_refuses_foreign_files(self):
        invented = b'invented archive'
        source_sets.SOURCE_SETS['retail-v2.12']['roles']['game_archive']['sha256'] = sha(invented)
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / 'archive.bin').write_bytes(invented)
            record = source_sets.verify_manifest('retail-v2.12', {'game_archive': root / 'archive.bin'})
            self.assertEqual(record['roles']['game_archive']['sha256'], sha(invented))
            self.assertIn('engine', record['missing_roles'])
            (root / 'manifest.json').write_text(json.dumps({'engine': 'archive.bin'}))
            result = subprocess.run([sys.executable, '-B', str(TOOLS / 'source_sets.py'), '--source-set', 'retail-v2.12',
                                     '--manifest', str(root / 'manifest.json')], capture_output=True, text=True)
            self.assertEqual(result.returncode, 1)
            self.assertIn('engine: input is not the retail-v2.12 source', result.stderr)
            result = subprocess.run([sys.executable, '-B', str(TOOLS / 'source_sets.py'),
                                     '--manifest', str(root / 'manifest.json')], capture_output=True, text=True)
            self.assertEqual(result.returncode, 2)
            self.assertIn('--source-set', result.stderr)


if __name__ == '__main__':
    unittest.main()
