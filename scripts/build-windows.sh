#!/bin/bash
# Builds rlogg.exe for Windows 7, Windows Server 2012 and later, on Linux.
#
# usage: scripts/build-windows.sh             build dist/rlogg.exe and check it
#        scripts/build-windows.sh ARGUMENT... run another cargo command
#
# Needs mingw-w64, CMake, Ninja and Python 3. See docs/adr/0003. With Wine, the
# tests can run too:
#
#   CARGO_TARGET_X86_64_WIN7_WINDOWS_GNU_RUNNER=wine scripts/build-windows.sh test
set -euo pipefail
cd "$(dirname "$0")/.."

target=x86_64-win7-windows-gnu
# The standard library for this target has to be built from source, which a
# stable compiler allows only with this variable.
export RUSTC_BOOTSTRAP=1

if [ $# -gt 0 ]; then
    exec cargo "$@" --target $target -Zbuild-std
fi
cargo build --release --locked -p rlogg --target $target -Zbuild-std=std,panic_abort
mkdir -p dist
cp target/$target/release/rlogg.exe dist/
scripts/check_imports.py dist/rlogg.exe
ls -l dist/rlogg.exe
