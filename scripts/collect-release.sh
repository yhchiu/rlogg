#!/bin/bash
# Checks that a directory has exactly the files of a release, and writes their
# checksums to SHA256SUMS.txt in it.
#
# usage: scripts/collect-release.sh DIRECTORY [TAG]
#
# Fails if TAG does not match the version of rlogg.
set -euo pipefail

[ $# -ge 1 ] || { sed -n '2,7p' "$0"; exit 2; }
version=$("$(dirname "$0")/version.py" "${@:2}")
cd "$1"

files=(
    "rlogg-$version-linux-amd64.deb"
    "rlogg-$version-linux-x86_64.rpm"
    "rlogg-$version-linux-x86_64.tar.gz"
    "rlogg-$version-macos-universal2.app.zip"
    "rlogg-$version-macos-universal2.dmg"
    "rlogg-$version-windows-x86_64-setup.exe"
    "rlogg-$version-windows-x86_64.exe"
)
for file in "${files[@]}"; do
    [ -f "$file" ] && [ -s "$file" ] || { echo "$file is missing or empty" >&2; exit 1; }
done
for file in *; do
    [[ " ${files[*]} " == *" $file "* ]] || { echo "$file is not part of a release" >&2; exit 1; }
done
sha256sum "${files[@]}" >SHA256SUMS.txt
cat SHA256SUMS.txt
