#!/bin/bash
# Installs the deb or the rpm in fresh containers of Linux distributions, runs
# the end-to-end test with the installed program, and removes it again.
#
# usage: scripts/test-linux-packages.sh IMAGE...   for example: ubuntu:18.04
#
# Needs Docker and the files from scripts/package-linux.sh.
set -euo pipefail

if [ "${1:-}" != --inside ]; then
    [ $# -gt 0 ] || { sed -n '2,8p' "$0"; exit 2; }
    cd "$(dirname "$0")/.."
    version=$(scripts/version.py)
    output=$(mktemp -d)
    trap 'rm -rf "$output"' EXIT
    tests=()
    for image in "$@"; do
        docker run --rm --volume "$PWD:/src:ro" --workdir /src "$image" \
            scripts/test-linux-packages.sh --inside "$version" >"$output/${#tests[@]}" 2>&1 &
        tests+=($!)
    done
    failed=0
    for i in "${!tests[@]}"; do
        wait "${tests[$i]}" || failed=1
        cat "$output/$i"
    done
    exit $failed
fi

version=$2
export DEBIAN_FRONTEND=noninteractive
. /etc/os-release
echo "== $PRETTY_NAME"
quiet() { "$@" >/tmp/output 2>&1 || { cat /tmp/output; echo "FAILED: $*"; exit 1; }; }
if command -v apt-get >/dev/null; then
    install() { quiet apt-get install -y --no-install-recommends "$@"; }
    remove() { quiet apt-get purge -y "$@"; }
    list() { dpkg -L rlogg; }
    package=./dist/rlogg-$version-linux-amd64.deb
    tools=(xvfb openbox xdotool xclip fonts-dejavu-core)
    quiet apt-get update
else
    install() { quiet dnf install -y --setopt=install_weak_deps=False "$@"; }
    remove() { quiet dnf remove -y "$@"; }
    list() { rpm -ql rlogg; }
    package=./dist/rlogg-$version-linux-x86_64.rpm
    tools=(xorg-x11-server-Xvfb openbox xdotool xclip dejavu-sans-mono-fonts findutils procps-ng)
fi

# First without the test tools, which could hide a missing dependency.
install "$package"
[ "$(rlogg --version)" = "rlogg $version" ] || { echo "FAILED: wrong version"; exit 1; }
list | while read -r file; do [ -d "$file" ] || echo "$file"; done >/tmp/files
grep -qx /usr/share/applications/rlogg.desktop /tmp/files

[ "$ID" != almalinux ] || install epel-release
install "${tools[@]}"
scripts/e2e.sh rlogg

remove rlogg
while read -r file; do
    [ ! -e "$file" ] || { echo "FAILED: $file is still there"; exit 1; }
done </tmp/files
echo "== installed, tested and removed on $PRETTY_NAME"
