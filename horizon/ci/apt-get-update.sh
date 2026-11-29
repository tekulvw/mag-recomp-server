#!/bin/sh
# Run `apt-get update`, switching the Ubuntu sources to a fallback mirror only when the Ubuntu
# archive does not answer.
#
# While archive.ubuntu.com, security.ubuntu.com (or a country archive) answer, the sources stay
# exactly as the image ships them and this is plain `apt-get update`. When a short probe of one of
# them fails, every Ubuntu archive and security source is pointed at the first fallback mirror that
# serves both the release and its security suite. The mirrors carry the same signed suites, so apt
# still checks each Release signature against the image's Ubuntu keyring and installs the same
# package versions. Non-Ubuntu sources (Debian, third-party repositories) are never changed, so on
# an image without Ubuntu sources this is plain `apt-get update`. When no mirror answers either,
# the configured sources are tried unchanged and fail as they would have without this script.
#
# Usage, as root: apt-get-update.sh [apt-get update options...]
# Environment:
#   APT_FALLBACK_MIRRORS  space-separated mirror base URLs, in order of preference
#   APT_PROBE_TIMEOUT     seconds one probe may take (default 15)
#
# Two identical copies exist: .github/scripts/apt-get-update.sh for the CI runners and
# horizon/ci/apt-get-update.sh inside the Medius image build context.
# tests/test_apt_get_update.py keeps them identical.
set -eu

mirrors=${APT_FALLBACK_MIRRORS:-http://azure.archive.ubuntu.com/ubuntu http://mirrors.edge.kernel.org/ubuntu}
probe_timeout=${APT_PROBE_TIMEOUT:-15}
# Overridden only by the synthetic tests.
etc=${APT_GET_UPDATE_ETC:-/etc/apt}
helper=${APT_GET_UPDATE_HELPER:-/usr/lib/apt/apt-helper}
os_release=${APT_GET_UPDATE_OS_RELEASE:-/etc/os-release}
ubuntu_re='https?://(([a-z][a-z]\.)?archive|security)\.ubuntu\.com/ubuntu'

say() { printf 'apt-get-update: %s\n' "$*" >&2; }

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
  exec apt-get update "$@"
fi

unreachable=
for base in $bases; do
  case $base in
    *//security.*) suite=$codename-security ;;
    *) suite=$codename ;;
  esac
  probe "$base/dists/$suite/InRelease" || unreachable="$unreachable $base"
done
if [ -z "$unreachable" ]; then
  exec apt-get update "$@"
fi

say "no answer within ${probe_timeout}s from$unreachable"
for mirror in $mirrors; do
  if probe "$mirror/dists/$codename/InRelease" && probe "$mirror/dists/$codename-security/InRelease"; then
    say "using $mirror for the Ubuntu archive and security sources"
    for f in $files; do
      # Rewrite in place through cat so the file keeps its owner and mode.
      sed -E "s#$ubuntu_re#$mirror#g" "$f" > "$f.apt-get-update"
      cat "$f.apt-get-update" > "$f"
      rm -f "$f.apt-get-update"
    done
    exec apt-get update "$@"
  fi
  say "no answer from $mirror either"
done
say "no fallback mirror answered; trying the configured sources unchanged"
exec apt-get update "$@"
