#!/usr/bin/env bash
# Fail unless the release manifest keeps v1 on its own version lines.
#
#   check-v1-versions.sh [MANIFEST]
#
# v1 releases only patches of gameplay 0.21 and Medius 0.16; main releases 1.0.0
# and later. Release Please bumps only the patch number here, but a Release-As
# footer in a commit still sets any version, 1.0.0 included.
set -euo pipefail

manifest="${1:-.release-please-manifest.json}"
status=0
for line in gameplay:0.21 horizon:0.16; do
  path="${line%%:*}"
  minor="${line#*:}"
  version="$(sed -n "s/^ *\"$path\": *\"\([^\"]*\)\",\{0,1\} *\$/\1/p" "$manifest")"
  if [[ "$version" =~ ^${minor//./\\.}\.[0-9]+$ ]]; then
    printf '%s %s is on the %s line\n' "$path" "$version" "$minor"
  else
    printf '::error::%s version "%s" is not a patch of %s, the only line v1 releases\n' "$path" "$version" "$minor"
    status=1
  fi
done
exit "$status"
