#!/bin/bash
# Makes the setup program and the version without installation from
# dist/rlogg.exe.
#
# usage: scripts/package-windows.sh
#
# Needs NSIS and Python 3.11.
set -euo pipefail
cd "$(dirname "$0")/.."

name=rlogg-$(scripts/version.py)-windows-x86_64
cp dist/rlogg.exe "dist/$name.exe"
makensis -V2 -WX "-DVERSION=$(scripts/version.py)" "-DPROGRAM=$PWD/dist/rlogg.exe" \
    "-DOUTPUT=$PWD/dist/$name-setup.exe" packaging/windows/rlogg.nsi
scripts/check_imports.py "dist/$name-setup.exe"
ls -l "dist/$name.exe" "dist/$name-setup.exe"
