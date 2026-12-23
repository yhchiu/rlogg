#!/bin/bash
# Checks the app in the disk image and in the archive, and opens a log file
# with each of them in the same way as the Finder does.
#
# usage: scripts/test-macos-packages.sh [SCREENSHOT_DIRECTORY]
#
# Needs a Mac with the Xcode command line tools and the files from
# scripts/package-macos.sh. Does not touch /Applications.
set -euo pipefail
cd "$(dirname "$0")/.."

version=$(scripts/version.py)
name=dist/rlogg-$version-macos-universal2
screenshots=${1:-}
work=$(mktemp -d)
pid=
cleanup() {
    [ -z "$pid" ] || kill "$pid" 2>/dev/null || true
    [ ! -d "$work/volume/rlogg.app" ] || hdiutil detach -force "$work/volume"
    rm -rf "$work"
}
trap cleanup EXIT
fail() { echo "FAILED: $*" >&2; exit 1; }

mkdir "$work/archive" "$work/image"
ditto -x -k "$name.app.zip" "$work/archive"
hdiutil attach -readonly -nobrowse -mountpoint "$work/volume" "$name.dmg"
[ "$(readlink "$work/volume/Applications")" = /Applications ] || fail "no link to Applications"
ditto "$work/volume/rlogg.app" "$work/image/rlogg.app"
hdiutil detach "$work/volume"

value() { plutil -extract "$1" raw "$app/Contents/Info.plist"; }
running() { pgrep -f "$app/Contents/MacOS/rlogg" || true; }

for package in archive image; do
    echo "== $package"
    app=$work/$package/rlogg.app
    program=$app/Contents/MacOS/rlogg
    codesign --verify --strict --all-architectures "$app"
    lipo "$program" -verify_arch arm64 x86_64
    [ "$(value CFBundleShortVersionString)" = "$version" ] || fail "wrong version in Info.plist"
    [ "$(value LSMinimumSystemVersion)" = 11.0 ] || fail "wrong system version in Info.plist"
    icon=$work/$package/icon.png
    sips -s format png "$app/Contents/Resources/rlogg.icns" --out "$icon" >/dev/null
    [ -s "$icon" ] || fail "cannot read the icon"
    for arch in arm64 x86_64; do
        oldest=$(xcrun vtool -arch $arch -show-build "$program" | awk '$1 == "minos" { print $2 }')
        [ "$oldest" = 11.0 ] || fail "the program for $arch needs macOS $oldest"
        # A Mac may lack Rosetta, which runs the program for Intel.
        if arch -$arch /usr/bin/true 2>/dev/null; then
            [ "$(arch -$arch "$program" --version)" = "rlogg $version" ] || fail "$arch does not run"
            echo "runs on $arch"
        fi
    done

    log="$work/$package/opened from Finder.log"
    settings=$work/$package/settings.toml
    printf '2026-01-01 00:00:00 INFO request %s\n' {1..100} >"$log"
    touch "$settings"
    open -n -a "$app" "$log" --args --settings "$settings"
    for _ in $(seq 60); do
        pid=$(running)
        [ -z "$pid" ] || break
        sleep 0.5
    done
    [ -n "$pid" ] || fail "the app did not start"
    sleep 5
    [ -z "$screenshots" ] || { mkdir -p "$screenshots"; screencapture -x "$screenshots/$package.png" || true; }
    # Quits like "Quit" in the Dock, which needs no permission for scripts.
    RLOGG_PID=$pid xcrun swift -e '
        import AppKit
        let pid = Int32(ProcessInfo.processInfo.environment["RLOGG_PID"]!)!
        exit(NSRunningApplication(processIdentifier: pid)?.terminate() == true ? 0 : 1)
    ' || fail "the app cannot be asked to quit"
    for _ in $(seq 40); do
        [ -n "$(running)" ] || break
        sleep 0.5
    done
    [ -z "$(running)" ] || fail "the app does not quit"
    pid=
    grep -qF 'opened from Finder.log' "$settings" || fail "the file was not opened: $(cat "$settings")"
done
echo "passed"
