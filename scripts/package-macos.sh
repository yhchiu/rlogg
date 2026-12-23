#!/bin/bash
# Builds rlogg.app for Apple silicon and Intel, and puts it into a disk image
# and an archive.
#
# usage: scripts/package-macos.sh
#
# Needs a Mac with the Xcode command line tools, CMake, Ninja, Rust and
# Python 3.11. The app has only an ad-hoc signature.
set -euo pipefail
cd "$(dirname "$0")/.."

version=$(scripts/version.py)
targets=(aarch64-apple-darwin x86_64-apple-darwin)
export MACOSX_DEPLOYMENT_TARGET=11.0
rustup target add "${targets[@]}"
programs=()
for target in "${targets[@]}"; do
    cargo build --release --locked -p rlogg --target "$target"
    programs+=("target/$target/release/rlogg")
done

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
app=$work/image/rlogg.app
plist=$app/Contents/Info.plist
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" dist
lipo -create "${programs[@]}" -output "$app/Contents/MacOS/rlogg"
cp assets/rlogg.icns LICENSE NOTICES.txt "$app/Contents/Resources/"
cp packaging/macos/Info.plist "$plist"
plutil -insert CFBundleVersion -string "$version" "$plist"
plutil -insert CFBundleShortVersionString -string "$version" "$plist"
plutil -insert LSMinimumSystemVersion -string "$MACOSX_DEPLOYMENT_TARGET" "$plist"
plutil -lint "$plist"
codesign --force --sign - "$app"

name=dist/rlogg-$version-macos-universal2
rm -f "$name.app.zip" "$name.dmg"
ditto -c -k --keepParent "$app" "$name.app.zip"
ln -s /Applications "$work/image/Applications"
hdiutil create -volname rlogg -srcfolder "$work/image" -format UDZO -fs HFS+ "$name.dmg"
ls -l "$name".*
