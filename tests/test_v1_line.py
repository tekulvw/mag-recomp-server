"""Keep the v1 maintenance branch from writing anything that belongs to main."""
import json
from pathlib import Path
import re
import subprocess
import tempfile
import unittest
import yaml

ROOT = Path(__file__).resolve().parents[1]
WORKFLOWS = ROOT / '.github/workflows'
GUARD = ROOT / '.github/scripts/check-v1-versions.sh'


def spec(name):
    return yaml.load((WORKFLOWS / name).read_text(), Loader=yaml.BaseLoader)


class V1LineTests(unittest.TestCase):
    def test_publishing_workflows_run_only_on_v1_in_their_own_groups(self):
        for name, first in (('main-images.yml', 'plan'), ('release-please.yml', 'release-please')):
            workflow = spec(name)
            self.assertEqual(set(workflow['on']), {'push', 'workflow_dispatch'}, name)
            self.assertEqual(workflow['on']['push'], {'branches': ['v1']}, name)
            self.assertIn('v1', workflow['concurrency']['group'], name)
            self.assertEqual(workflow['jobs'][first]['if'], "github.ref == 'refs/heads/v1'", name)
            for job, body in workflow['jobs'].items():
                self.assertTrue(job == first or 'needs' in body, f'{name} {job} runs without the branch check')

    def test_every_written_image_tag_and_cache_is_v1s_own(self):
        source = ''.join((WORKFLOWS / name).read_text() for name in
                         ('main-images.yml', 'check.yml', 'publish-image.yml', 'release-please.yml'))
        self.assertEqual(set(re.findall(r':(buildcache[\w-]*)', source)),
                         {'buildcache-v1', 'buildcache-world-registry-v1'})
        images = (WORKFLOWS / 'main-images.yml').read_text()
        written = re.findall(r'--tag "\$image:([^"]+)"', images)
        build = next(s for s in spec('main-images.yml')['jobs']['build-images']['steps']
                     if s.get('uses', '').startswith('docker/build-push-action@'))
        written += [tag.split('}}:', 1)[1] for tag in build['with']['tags'].splitlines()]
        self.assertEqual(sorted(written), sorted(['sha-$GITHUB_SHA', 'v1', 'sha-${{ github.sha }}',
                                                  'v1-tree-${{ matrix.tree }}']))

    def test_releases_leave_latest_the_portal_and_the_chart_to_main(self):
        meta = next(s for s in spec('publish-image.yml')['jobs']['publish']['steps'] if s.get('id') == 'meta')
        self.assertEqual(meta['with']['flavor'], 'latest=false')
        self.assertEqual(set(spec('release-please.yml')['jobs']),
                         {'release-please', 'application-release-checks', 'publish-medius', 'publish-gameplay'})
        # GitHub never marks a prerelease as the repository's latest release.
        self.assertIs(json.loads((ROOT / 'release-please-config.json').read_text())['prerelease'], True)

    def test_the_version_check_reads_current_v1_before_anything_is_tagged(self):
        steps = spec('release-please.yml')['jobs']['release-please']['steps']
        self.assertEqual(steps[0]['with']['ref'], 'v1')
        self.assertEqual(steps[1]['run'], '.github/scripts/check-v1-versions.sh')
        self.assertEqual(steps[2]['id'], 'release')
        self.assertEqual(steps[2]['with']['target-branch'], 'v1')

    def guard(self, **versions):
        with tempfile.TemporaryDirectory() as directory:
            manifest = Path(directory) / 'manifest.json'
            manifest.write_text(json.dumps(versions, indent=2) + '\n')
            return subprocess.run([str(GUARD), str(manifest)], capture_output=True, text=True, timeout=10)

    def test_only_patches_of_the_v1_lines_pass(self):
        for gameplay, horizon in (('0.21.0', '0.16.1'), ('0.21.12', '0.16.30')):
            for extra in ({}, {'portal': '0.13.0'}):
                result = self.guard(gameplay=gameplay, horizon=horizon, **extra)
                self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        for gameplay, horizon in (('1.0.0', '0.16.1'), ('0.22.0', '0.16.1'), ('0.21.1', '0.17.0'),
                                  ('0.210.0', '0.16.1'), ('0.21.1-rc.1', '0.16.1'), ('', '0.16.1')):
            result = self.guard(gameplay=gameplay, horizon=horizon)
            self.assertEqual(result.returncode, 1, (gameplay, horizon))
            self.assertIn('::error::', result.stdout)
        self.assertEqual(self.guard(gameplay='0.21.1').returncode, 1)

    def test_the_committed_manifest_is_on_the_v1_lines(self):
        result = subprocess.run([str(GUARD)], cwd=ROOT, capture_output=True, text=True, timeout=10)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)


if __name__ == '__main__':
    unittest.main()
