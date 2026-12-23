#!/bin/bash
# Makes the archive, the deb and the rpm from dist/rlogg.
#
# usage: scripts/package-linux.sh
#
# Needs dpkg, rpm, desktop-file-utils and Python 3.11.
set -euo pipefail
cd "$(dirname "$0")/.."

version=$(scripts/version.py)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

name=rlogg-$version-linux-x86_64
mkdir "$work/$name"
install -m755 dist/rlogg "$work/$name/"
install -m644 LICENSE NOTICES.txt "$work/$name/"
tar -C "$work" --owner=0 --group=0 --sort=name -czf "dist/$name.tar.gz" "$name"

# Both packages install the same files.
usr=$work/payload/usr
desktop-file-validate packaging/linux/rlogg.desktop
install -Dm755 dist/rlogg "$usr/bin/rlogg"
install -Dm644 packaging/linux/rlogg.desktop "$usr/share/applications/rlogg.desktop"
install -Dm644 assets/rlogg.svg "$usr/share/icons/hicolor/scalable/apps/rlogg.svg"
mkdir -p "$usr/share/doc/rlogg"
cat LICENSE NOTICES.txt >"$usr/share/doc/rlogg/copyright"
chmod -R go=rX "$work/payload"

rpmbuild -bb --quiet --target x86_64 --define "_topdir $work/rpm" --define "_tmppath $work" \
    --define "version $version" --define "payload $work/payload" packaging/linux/rlogg.spec
cp "$work/rpm/RPMS/x86_64/rlogg-$version-1.x86_64.rpm" "dist/$name.rpm"

mkdir "$work/payload/DEBIAN"
cat >"$work/payload/DEBIAN/control" <<END
Package: rlogg
Version: $version-1
Architecture: amd64
Maintainer: rlogg contributors <maintainers@rlogg.example>
Homepage: https://github.com/yhchiu/rlogg
Section: utils
Priority: optional
Installed-Size: $(du -sk "$usr" | cut -f1)
Depends: libc6 (>= 2.27), libcairo2, libgcc-s1 | libgcc1, libglib2.0-0, libpango-1.0-0,
 libpangocairo-1.0-0, libx11-6, libxcursor1, libxfixes3, libxinerama1
Description: Fast explorer for very large log files
 rlogg opens log files of many gigabytes at once, searches them with regular
 expressions and follows them while they grow.
END
dpkg-deb --root-owner-group -Zxz --build "$work/payload" "dist/rlogg-$version-linux-amd64.deb"
ls -l dist/rlogg-"$version"-linux-*
