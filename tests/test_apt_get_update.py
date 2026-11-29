"""Exercise the apt mirror fallback offline, with invented sources and fake apt tools."""
from pathlib import Path
import os
import stat
import subprocess
import tempfile
import unittest
import yaml

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / '.github/scripts/apt-get-update.sh'
HORIZON_COPY = ROOT / 'horizon/ci/apt-get-update.sh'
AZURE = 'http://azure.archive.ubuntu.com/ubuntu'
KERNEL = 'http://mirrors.edge.kernel.org/ubuntu'

UBUNTU_SOURCES = """Types: deb
URIs: http://archive.ubuntu.com/ubuntu/
Suites: noble noble-updates noble-backports
Components: main universe restricted multiverse
Signed-By: /usr/share/keyrings/ubuntu-archive-keyring.gpg

Types: deb
URIs: http://security.ubuntu.com/ubuntu/
Suites: noble-security
Components: main universe restricted multiverse
Signed-By: /usr/share/keyrings/ubuntu-archive-keyring.gpg
"""
ONE_LINE = """# deb http://archive.ubuntu.com/ubuntu noble-proposed main
deb http://us.archive.ubuntu.com/ubuntu noble main
deb [signed-by=/etc/apt/keyrings/example.gpg] https://packages.example.invalid/apt stable main
"""
DEBIAN_SOURCES = """Types: deb
URIs: http://deb.debian.org/debian
Suites: bookworm bookworm-updates
Components: main
Signed-By: /usr/share/keyrings/debian-archive-keyring.gpg
"""

# The fake helper fails any URL whose host is listed in FAKE_DOWN and logs every probe.
FAKE_HELPER = """#!/bin/sh
for arg; do url=$arg; case $arg in http*) break ;; esac; done
printf '%s\\n' "$url" >> "$FAKE_LOG/probes"
host=${url#*://}; host=${host%%/*}
for down in $FAKE_DOWN; do [ "$host" = "$down" ] && exit 100; done
exit 0
"""
# The fake apt-get records its arguments and the sources it would have read.
FAKE_APT_GET = """#!/bin/sh
printf '%s\\n' "$*" > "$FAKE_LOG/apt-get"
cat "$APT_GET_UPDATE_ETC"/sources.list "$APT_GET_UPDATE_ETC"/sources.list.d/* > "$FAKE_LOG/seen" 2>/dev/null
exit 0
"""


def executable(path, text):
    path.write_text(text)
    path.chmod(path.stat().st_mode | stat.S_IXUSR)


class AptGetUpdateTests(unittest.TestCase):
    def run_update(self, sources, down=(), codename='noble'):
        with tempfile.TemporaryDirectory() as tmp:
            tmp = Path(tmp)
            etc = tmp / 'etc'
            (etc / 'sources.list.d').mkdir(parents=True)
            (etc / 'sources.list').write_text('')
            for name, text in sources.items():
                (etc / 'sources.list.d' / name).write_text(text)
            bin_dir = tmp / 'bin'
            bin_dir.mkdir()
            executable(bin_dir / 'apt-get', FAKE_APT_GET)
            executable(tmp / 'apt-helper', FAKE_HELPER)
            os_release = tmp / 'os-release'
            os_release.write_text(f'NAME="Ubuntu"\nVERSION_CODENAME={codename}\nUBUNTU_CODENAME={codename}\n')
            env = {k: v for k, v in os.environ.items() if not k.startswith('APT_')}
            env.update(PATH=f'{bin_dir}{os.pathsep}{env["PATH"]}', FAKE_LOG=str(tmp), FAKE_DOWN=' '.join(down),
                       APT_GET_UPDATE_ETC=str(etc), APT_GET_UPDATE_HELPER=str(tmp / 'apt-helper'),
                       APT_GET_UPDATE_OS_RELEASE=str(os_release))
            result = subprocess.run(['sh', str(SCRIPT), '-q'], env=env, capture_output=True, text=True, timeout=30)
            self.assertEqual(result.returncode, 0, result.stderr)
            probes = (tmp / 'probes').read_text().split() if (tmp / 'probes').exists() else []
            after = {name: (etc / 'sources.list.d' / name).read_text() for name in sources}
            return {'args': (tmp / 'apt-get').read_text().strip(), 'probes': probes, 'after': after,
                    'stderr': result.stderr}

    def test_reachable_archive_keeps_the_sources(self):
        out = self.run_update({'ubuntu.sources': UBUNTU_SOURCES, 'extra.list': ONE_LINE})
        self.assertEqual(out['args'], 'update -q')
        self.assertEqual(out['after'], {'ubuntu.sources': UBUNTU_SOURCES, 'extra.list': ONE_LINE})
        # Commented-out sources are not probed; the security host is probed for its own suite.
        self.assertEqual(sorted(out['probes']), [
            'http://archive.ubuntu.com/ubuntu/dists/noble/InRelease',
            'http://security.ubuntu.com/ubuntu/dists/noble-security/InRelease',
            'http://us.archive.ubuntu.com/ubuntu/dists/noble/InRelease'])
        self.assertEqual(out['stderr'], '')

    def test_unreachable_archive_moves_archive_and_security_to_the_first_mirror(self):
        out = self.run_update({'ubuntu.sources': UBUNTU_SOURCES, 'extra.list': ONE_LINE},
                              down=('archive.ubuntu.com', 'security.ubuntu.com', 'us.archive.ubuntu.com'))
        self.assertEqual(out['args'], 'update -q')
        sources = out['after']['ubuntu.sources']
        self.assertEqual(sources, UBUNTU_SOURCES.replace('http://archive.ubuntu.com/ubuntu', AZURE)
                         .replace('http://security.ubuntu.com/ubuntu', AZURE))
        # Signatures stay checked against the same keyring.
        self.assertEqual(sources.count('Signed-By: /usr/share/keyrings/ubuntu-archive-keyring.gpg'), 2)
        extra = out['after']['extra.list']
        self.assertIn(f'deb {AZURE} noble main', extra)
        self.assertIn('https://packages.example.invalid/apt stable main', extra)
        self.assertIn(f'using {AZURE}', out['stderr'])

    def test_one_failing_host_is_enough_to_switch(self):
        out = self.run_update({'ubuntu.sources': UBUNTU_SOURCES}, down=('security.ubuntu.com',))
        self.assertEqual(out['after']['ubuntu.sources'], UBUNTU_SOURCES
                         .replace('http://archive.ubuntu.com/ubuntu', AZURE)
                         .replace('http://security.ubuntu.com/ubuntu', AZURE))

    def test_second_mirror_when_the_first_does_not_answer(self):
        out = self.run_update({'ubuntu.sources': UBUNTU_SOURCES},
                              down=('archive.ubuntu.com', 'security.ubuntu.com', 'azure.archive.ubuntu.com'))
        self.assertEqual(out['after']['ubuntu.sources'].count(KERNEL), 2)
        self.assertIn(f'{KERNEL}/dists/noble-security/InRelease', out['probes'])
        self.assertIn('no answer from http://azure.archive.ubuntu.com/ubuntu either', out['stderr'])

    def test_no_mirror_answering_leaves_the_sources_unchanged(self):
        out = self.run_update({'ubuntu.sources': UBUNTU_SOURCES}, down=(
            'archive.ubuntu.com', 'security.ubuntu.com', 'azure.archive.ubuntu.com', 'mirrors.edge.kernel.org'))
        self.assertEqual(out['after'], {'ubuntu.sources': UBUNTU_SOURCES})
        self.assertEqual(out['args'], 'update -q')
        self.assertIn('trying the configured sources unchanged', out['stderr'])

    def test_non_ubuntu_sources_are_plain_apt_get_update(self):
        out = self.run_update({'debian.sources': DEBIAN_SOURCES}, down=('deb.debian.org',), codename='bookworm')
        self.assertEqual(out['probes'], [])
        self.assertEqual(out['after'], {'debian.sources': DEBIAN_SOURCES})
        self.assertEqual(out['args'], 'update -q')


class AptGetUpdateUseTests(unittest.TestCase):
    def test_the_medius_build_context_copy_is_identical(self):
        self.assertEqual(HORIZON_COPY.read_bytes(), SCRIPT.read_bytes())
        self.assertIn('!ci/apt-get-update.sh', (ROOT / 'horizon/.dockerignore').read_text().splitlines())

    def test_every_ubuntu_apt_get_update_goes_through_the_script(self):
        self.assertIn('RUN sh ci/apt-get-update.sh -q', (ROOT / 'horizon/Dockerfile').read_text())
        action = yaml.safe_load((ROOT / '.github/actions/self-hosted-linux/action.yml').read_text())
        run = action['runs']['steps'][0]['run']
        self.assertIn('sudo sh "$GITHUB_ACTION_PATH/../../scripts/apt-get-update.sh" -q', run)
        self.assertNotIn('apt-get update', run)
        steps = yaml.safe_load((ROOT / '.github/workflows/main-images.yml').read_text())['jobs']['promote-main']['steps']
        checkout = next(i for i, s in enumerate(steps) if s.get('uses', '').startswith('actions/checkout@'))
        install = next(i for i, s in enumerate(steps) if s.get('name') == 'Install the GitHub CLI on a self-hosted runner')
        self.assertLess(checkout, install)
        self.assertEqual(steps[checkout]['with']['sparse-checkout'], '.github/scripts')
        self.assertIn('sudo sh .github/scripts/apt-get-update.sh -q', steps[install]['run'])
        self.assertNotIn('apt-get update', steps[install]['run'])


if __name__ == '__main__':
    unittest.main()
