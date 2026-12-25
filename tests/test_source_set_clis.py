"""SYNTHETIC: worker-wide extraction CLIs require an explicit source set and take no default."""
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
TOOLS = {
    'extraction/extract-retail-incapacitation-rules.py': ['--game-archive', 'A', '--output', 'O'],
    'extraction/project-retail-squad-orders.py': ['--archive', 'A', '--output', 'O'],
    'extraction/project-retail-leadership-role-policy.py': ['--rules', 'A', '--default-record', 'A', '--output', 'O'],
    'extraction/extract-retail-catalogs.py': ['--game-archive', 'A', '--items', 'A', '--skills-output', 'O'],
    'extraction/extract-structure-catalog.py': ['--game-archive', 'A', '--items', 'A', '--output', 'O'],
    'extraction/extract-retail-rules.py': ['--game-archive', 'A', '--items', 'A', '--output', 'O',
                                           '--coverage-output', 'P'],
    'extraction/extract-retail-maps.py': ['--disc', 'D', '--game-archive', 'A', '--output', 'O'],
    'extraction/project-retail-character-damage-rules.py': ['--game-archive', 'A', '--spawn-catalog', 'A',
                                                            '--output', 'O'],
    'extraction/project-retail-domination-round.py': ['--game-archive', 'A', '--spawn-catalog', 'A',
                                                      '--objective-catalog', 'A', '--output', 'O'],
    'extraction/project-retail-combat.py': ['--output', 'O'],
    'navmesh/project-retail-movement-profile.py': ['--elf', 'A', '--game-archive', 'A', '--output', 'O'],
}


def run(script, args):
    return subprocess.run([sys.executable, '-B', str(ROOT / 'tools' / script), *args],
                          capture_output=True, text=True)


class SourceSetCliTests(unittest.TestCase):
    def test_every_cli_requires_a_known_source_set(self):
        for script, args in TOOLS.items():
            with self.subTest(script=script):
                missing = run(script, args)
                self.assertEqual(missing.returncode, 2, missing.stderr)
                self.assertIn('--source-set', missing.stderr)
                unknown = run(script, ['--source-set', 'v1', *args])
                self.assertEqual(unknown.returncode, 2, unknown.stderr)
                self.assertIn('invalid choice', unknown.stderr)
        removed = run('extraction/project-retail-character-damage-rules.py', ['--build', 'v212'])
        self.assertEqual(removed.returncode, 2)

    def test_item_catalog_retail_mode_requires_a_source_set(self):
        with tempfile.TemporaryDirectory() as directory:
            missing = run('extraction/extract-item-catalog.py',
                          ['--game-archive', directory, '--output', str(Path(directory) / 'out.json')])
            self.assertEqual(missing.returncode, 2)
            self.assertIn('--game-archive requires --source-set', missing.stderr)

    def test_2_12_catalogs_refuse_external_native_rules(self):
        result = run('extraction/extract-retail-catalogs.py', ['--source-set', 'retail-v2.12', '--game-archive', 'A',
                     '--items', 'A', '--skills-output', 'O', '--structures-output', 'P', '--native-rules', 'R'])
        self.assertEqual(result.returncode, 2)
        self.assertIn('takes no --native-rules', result.stderr)
        v1 = run('extraction/extract-retail-catalogs.py', ['--source-set', 'retail-v1.0', '--game-archive', 'A',
                 '--items', 'A', '--skills-output', 'O'])
        self.assertEqual(v1.returncode, 2)
        self.assertIn('requires --structures-output and --native-rules', v1.stderr)


if __name__ == '__main__':
    unittest.main()
