#!/bin/sh
# Install apt packages. Switch the Ubuntu sources to a fallback mirror only when the Ubuntu archive
# does not answer or the install from it fails.
#
# While archive.ubuntu.com, security.ubuntu.com (or a country archive) answer, the sources stay
# exactly as the image ships them, and this is plain `apt-get update` followed by
# `apt-get install -y --no-install-recommends`. When a short probe of one of those hosts fails, or
# the update and install from them fail, every Ubuntu archive and security source is pointed at the
# first fallback mirror that serves both the release and its security suite. Then the update and
# install run once more. The mirrors carry the same signed suites, so apt still checks each Release
# signature against the image's Ubuntu keyring and installs the same package versions. Non-Ubuntu
# sources (Debian, third-party repositories) are never changed. On an image without Ubuntu sources
# this is a plain update and install. When no mirror answers, the configured sources are used
# unchanged and fail as they would have without this script.
#
# Usage, as root: apt-install.sh PACKAGE...
# Environment:
#   APT_FALLBACK_MIRRORS  space-separated mirror base URLs, in order of preference
#   APT_PROBE_TIMEOUT     seconds one probe may take (default 15)
#
# Two identical copies exist: .github/scripts/apt-install.sh for the CI runners and
# horizon/ci/apt-install.sh inside the Medius image build context. tests/test_apt_install.py keeps
# them identical.
set -eu

if [ "$#" -eq 0 ]; then
  printf 'usage: apt-install.sh PACKAGE...\n' >&2
  exit 2
fi

mirrors=${APT_FALLBACK_MIRRORS:-http://azure.archive.ubuntu.com/ubuntu http://mirrors.edge.kernel.org/ubuntu}
probe_timeout=${APT_PROBE_TIMEOUT:-15}
# Overridden only by the synthetic tests.
etc=${APT_INSTALL_ETC:-/etc/apt}
helper=${APT_INSTALL_HELPER:-/usr/lib/apt/apt-helper}
os_release=${APT_INSTALL_OS_RELEASE:-/etc/os-release}
ubuntu_re='https?://(([a-z][a-z]\.)?archive|security)\.ubuntu\.com/ubuntu'

say() { printf 'apt-install: %s\n' "$*" >&2; }

source_files() {
  for f in "$etc/sources.list" "$etc"/sources.list.d/*.list "$etc"/sources.list.d/*.sources; do
    if [ -f "$f" ]; then printf '%s\n' "$f"; fi
  done
  return 0
}

# Fetch one URL with no retries and a hard time limit; the file itself is discarded.
probe() {
  dir=$(mktemp -d)
  set -- "$helper" -o Acquire::Retries=0 -o Acquire::http::Timeout=5 -o Acquire::https::Timeout=5 \
    download-file "$1" "$dir/probe"
  if command -v timeout >/dev/null 2>&1; then set -- timeout "$probe_timeout" "$@"; fi
  if "$@" >/dev/null 2>&1; then status=0; else status=1; fi
  rm -rf "$dir"
  return "$status"
}

update_and_install() {
  apt-get update -q && DEBIAN_FRONTEND=noninteractive apt-get install -y -q --no-install-recommends "$@"
}

# Point every Ubuntu archive and security source at the first mirror that answers. Fails, changing
# nothing, when none does.
switch_to_mirror() {
  for mirror in $mirrors; do
    if probe "$mirror/dists/$codename/InRelease" && probe "$mirror/dists/$codename-security/InRelease"; then
      say "using $mirror for the Ubuntu archive and security sources"
      for f in $files; do
        # Rewrite in place through cat so the file keeps its owner and mode.
        sed -E "s#$ubuntu_re#$mirror#g" "$f" > "$f.apt-install"
        cat "$f.apt-install" > "$f"
        rm -f "$f.apt-install"
      done
      return 0
    fi
    say "no answer from $mirror either"
  done
  say "no fallback mirror answered; using the configured sources unchanged"
  return 1
}

files=$(source_files)
bases=
if [ -n "$files" ]; then
  # shellcheck disable=SC2086 # one path per line, none with spaces
  bases=$(grep -hvE '^[[:space:]]*#' $files | grep -oE "$ubuntu_re" | sort -u) || bases=
fi
codename=
if [ -f "$os_release" ]; then
  codename=$(sed -n -E 's/^(VERSION_CODENAME|UBUNTU_CODENAME)=["]?([a-z]+)["]?$/\2/p' "$os_release" | head -n 1)
fi
if [ -z "$bases" ] || [ -z "$codename" ] || [ ! -x "$helper" ]; then
  update_and_install "$@"
  exit
fi

unreachable=
for base in $bases; do
  case $base in
    *//security.*) suite=$codename-security ;;
    *) suite=$codename ;;
  esac
  probe "$base/dists/$suite/InRelease" || unreachable="$unreachable $base"
done
if [ -n "$unreachable" ]; then
  say "no answer within ${probe_timeout}s from$unreachable"
  switch_to_mirror || true
  update_and_install "$@"
  exit
fi
if update_and_install "$@"; then
  exit 0
fi
say "the update and install from the Ubuntu archive failed"
switch_to_mirror
update_and_install "$@"
