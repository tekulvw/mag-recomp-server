"""Exercise the apt install mirror fallback offline, with invented sources and fake apt tools."""
from pathlib import Path
import os
import stat
import subprocess
import tempfile
import unittest
import yaml

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / '.github/scripts/apt-install.sh'
HORIZON_COPY = ROOT / 'horizon/ci/apt-install.sh'
AZURE = 'http://azure.archive.ubuntu.com/ubuntu'
KERNEL = 'http://mirrors.edge.kernel.org/ubuntu'
ARCHIVE_HOSTS = ('archive.ubuntu.com', 'security.ubuntu.com', 'us.archive.ubuntu.com')
ONE_ATTEMPT = [' update -q', 'noninteractive install -y -q --no-install-recommends pkg-a pkg-b']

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
ON_MIRROR = (UBUNTU_SOURCES.replace('http://archive.ubuntu.com/ubuntu', '{0}')
             .replace('http://security.ubuntu.com/ubuntu', '{0}'))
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
# The fake apt-get logs each call. An install fails while any source names a host listed in
# FAKE_INSTALL_FAILS, as one does when the archive returns errors the probe did not see.
FAKE_APT_GET = """#!/bin/sh
printf '%s %s\\n' "${DEBIAN_FRONTEND:-}" "$*" >> "$FAKE_LOG/apt-get"
if [ "$1" = install ]; then
  for host in $FAKE_INSTALL_FAILS; do
    if cat "$APT_INSTALL_ETC"/sources.list "$APT_INSTALL_ETC"/sources.list.d/* | grep -q "//$host/"; then exit 100; fi
  done
fi
exit 0
"""


def executable(path, text):
    path.write_text(text)
    path.chmod(path.stat().st_mode | stat.S_IXUSR)


class AptInstallTests(unittest.TestCase):
    def run_install(self, sources, down=(), install_fails=(), codename='noble'):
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
            env = {k: v for k, v in os.environ.items() if not k.startswith(('APT_', 'DEBIAN_'))}
            env.update(PATH=f'{bin_dir}{os.pathsep}{env["PATH"]}', FAKE_LOG=str(tmp), FAKE_DOWN=' '.join(down),
                       FAKE_INSTALL_FAILS=' '.join(install_fails), APT_INSTALL_ETC=str(etc),
                       APT_INSTALL_HELPER=str(tmp / 'apt-helper'), APT_INSTALL_OS_RELEASE=str(os_release))
            result = subprocess.run(['sh', str(SCRIPT), 'pkg-a', 'pkg-b'], env=env, capture_output=True,
                                    text=True, timeout=30)
            probes = (tmp / 'probes').read_text().split() if (tmp / 'probes').exists() else []
            calls = (tmp / 'apt-get').read_text().splitlines() if (tmp / 'apt-get').exists() else []
            after = {name: (etc / 'sources.list.d' / name).read_text() for name in sources}
            return {'status': result.returncode, 'calls': calls, 'probes': probes, 'after': after,
                    'stderr': result.stderr}

    def test_reachable_archive_keeps_the_sources(self):
        out = self.run_install({'ubuntu.sources': UBUNTU_SOURCES, 'extra.list': ONE_LINE})
        self.assertEqual(out['status'], 0, out['stderr'])
        self.assertEqual(out['calls'], ONE_ATTEMPT)
        self.assertEqual(out['after'], {'ubuntu.sources': UBUNTU_SOURCES, 'extra.list': ONE_LINE})
        # Commented-out sources are not probed; the security host is probed for its own suite.
        self.assertEqual(sorted(out['probes']), [
            'http://archive.ubuntu.com/ubuntu/dists/noble/InRelease',
            'http://security.ubuntu.com/ubuntu/dists/noble-security/InRelease',
            'http://us.archive.ubuntu.com/ubuntu/dists/noble/InRelease'])
        self.assertEqual(out['stderr'], '')

    def test_unreachable_archive_moves_archive_and_security_to_the_first_mirror(self):
        out = self.run_install({'ubuntu.sources': UBUNTU_SOURCES, 'extra.list': ONE_LINE}, down=ARCHIVE_HOSTS)
        self.assertEqual(out['status'], 0, out['stderr'])
        self.assertEqual(out['calls'], ONE_ATTEMPT)
        sources = out['after']['ubuntu.sources']
        self.assertEqual(sources, ON_MIRROR.format(AZURE))
        # Signatures stay checked against the same keyring.
        self.assertEqual(sources.count('Signed-By: /usr/share/keyrings/ubuntu-archive-keyring.gpg'), 2)
        extra = out['after']['extra.list']
        self.assertIn(f'deb {AZURE} noble main', extra)
        self.assertIn('https://packages.example.invalid/apt stable main', extra)
        self.assertIn(f'using {AZURE}', out['stderr'])

    def test_one_failing_host_is_enough_to_switch(self):
        out = self.run_install({'ubuntu.sources': UBUNTU_SOURCES}, down=('security.ubuntu.com',))
        self.assertEqual(out['after']['ubuntu.sources'], ON_MIRROR.format(AZURE))

    def test_second_mirror_when_the_first_does_not_answer(self):
        out = self.run_install({'ubuntu.sources': UBUNTU_SOURCES}, down=ARCHIVE_HOSTS + ('azure.archive.ubuntu.com',))
        self.assertEqual(out['status'], 0, out['stderr'])
        self.assertEqual(out['after']['ubuntu.sources'], ON_MIRROR.format(KERNEL))
        self.assertIn(f'{KERNEL}/dists/noble-security/InRelease', out['probes'])
        self.assertIn(f'no answer from {AZURE} either', out['stderr'])

    def test_no_mirror_answering_leaves_the_sources_unchanged(self):
        out = self.run_install({'ubuntu.sources': UBUNTU_SOURCES},
                               down=ARCHIVE_HOSTS + ('azure.archive.ubuntu.com', 'mirrors.edge.kernel.org'))
        self.assertEqual(out['after'], {'ubuntu.sources': UBUNTU_SOURCES})
        self.assertEqual(out['calls'], ONE_ATTEMPT)
        self.assertIn('using the configured sources unchanged', out['stderr'])

    def test_failed_install_from_an_answering_archive_retries_once_on_the_mirror(self):
        out = self.run_install({'ubuntu.sources': UBUNTU_SOURCES}, install_fails=('archive.ubuntu.com',))
        self.assertEqual(out['status'], 0, out['stderr'])
        self.assertEqual(out['calls'], ONE_ATTEMPT * 2)
        self.assertEqual(out['after']['ubuntu.sources'], ON_MIRROR.format(AZURE))
        self.assertIn('the update and install from the Ubuntu archive failed', out['stderr'])

    def test_failed_install_with_no_mirror_answering_fails_unchanged(self):
        out = self.run_install({'ubuntu.sources': UBUNTU_SOURCES}, install_fails=('archive.ubuntu.com',),
                               down=('azure.archive.ubuntu.com', 'mirrors.edge.kernel.org'))
        self.assertNotEqual(out['status'], 0)
        self.assertEqual(out['calls'], ONE_ATTEMPT)
        self.assertEqual(out['after'], {'ubuntu.sources': UBUNTU_SOURCES})

    def test_install_failing_on_the_mirror_too_fails(self):
        out = self.run_install({'ubuntu.sources': UBUNTU_SOURCES},
                               install_fails=('archive.ubuntu.com', 'azure.archive.ubuntu.com'))
        self.assertNotEqual(out['status'], 0)
        self.assertEqual(out['calls'], ONE_ATTEMPT * 2)

    def test_non_ubuntu_sources_are_a_plain_update_and_install(self):
        out = self.run_install({'debian.sources': DEBIAN_SOURCES}, down=('deb.debian.org',), codename='bookworm')
        self.assertEqual(out['status'], 0, out['stderr'])
        self.assertEqual(out['probes'], [])
        self.assertEqual(out['after'], {'debian.sources': DEBIAN_SOURCES})
        self.assertEqual(out['calls'], ONE_ATTEMPT)

    def test_no_packages_is_a_usage_error(self):
        result = subprocess.run(['sh', str(SCRIPT)], capture_output=True, text=True, timeout=10)
        self.assertEqual(result.returncode, 2)


class AptInstallUseTests(unittest.TestCase):
    def test_the_medius_build_context_copy_is_identical(self):
        self.assertEqual(HORIZON_COPY.read_bytes(), SCRIPT.read_bytes())
        self.assertIn('!ci/apt-install.sh', (ROOT / 'horizon/.dockerignore').read_text().splitlines())

    def test_every_ubuntu_apt_install_goes_through_the_script(self):
        dockerfile = (ROOT / 'horizon/Dockerfile').read_text()
        self.assertIn('RUN sh ci/apt-install.sh postgresql', dockerfile)
        self.assertNotIn('apt-get', dockerfile)
        action = yaml.safe_load((ROOT / '.github/actions/self-hosted-linux/action.yml').read_text())
        run = action['runs']['steps'][0]['run']
        self.assertIn('sudo sh "$GITHUB_ACTION_PATH/../../scripts/apt-install.sh" \\\n', run)
        self.assertNotIn('apt-get', run)
        steps = yaml.safe_load((ROOT / '.github/workflows/main-images.yml').read_text())['jobs']['promote-main']['steps']
        checkout = next(i for i, s in enumerate(steps) if s.get('uses', '').startswith('actions/checkout@'))
        install = next(i for i, s in enumerate(steps) if s.get('name') == 'Install the GitHub CLI on a self-hosted runner')
        self.assertLess(checkout, install)
        self.assertEqual(steps[checkout]['with']['sparse-checkout'], '.github/scripts')
        self.assertIn('sudo sh .github/scripts/apt-install.sh gh', steps[install]['run'])
        self.assertNotIn('apt-get', steps[install]['run'])


if __name__ == '__main__':
    unittest.main()
