#!/bin/bash
# Tests scripts/collect-release.sh with small files.
#
# usage: scripts/test-collect-release.sh
set -euo pipefail
cd "$(dirname "$0")/.."

version=$(scripts/version.py)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
fail() { echo "FAILED: $*" >&2; exit 1; }
rejects() { # REASON ARGUMENT...
    if scripts/collect-release.sh "$work" "${@:2}" >/dev/null 2>&1; then fail "accepted $1"; fi
    [ ! -e "$work/SHA256SUMS.txt" ] || fail "wrote checksums in spite of $1"
}

for suffix in linux-amd64.deb linux-x86_64.rpm linux-x86_64.tar.gz macos-universal2.app.zip \
    macos-universal2.dmg windows-x86_64-setup.exe; do
    echo "$suffix" >"$work/rlogg-$version-$suffix"
done
rejects "a missing file"
touch "$work/rlogg-$version-windows-x86_64.exe"
rejects "an empty file"
echo program >"$work/rlogg-$version-windows-x86_64.exe"
rejects "another version" "v$version-other"
touch "$work/other"
rejects "a file too many"
rm "$work/other"

scripts/collect-release.sh "$work" "v$version" >/dev/null
[ "$(wc -l <"$work/SHA256SUMS.txt")" -eq 7 ] || fail "wrong number of checksums"
(cd "$work" && sha256sum --check --strict --quiet SHA256SUMS.txt)
echo changed >>"$work/rlogg-$version-linux-amd64.deb"
if (cd "$work" && sha256sum --check --strict SHA256SUMS.txt >/dev/null 2>&1); then
    fail "accepted a changed file"
fi
echo "passed"
