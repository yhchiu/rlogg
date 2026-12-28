#!/bin/bash
# End-to-end test: drives the real program with a keyboard and mouse on a
# virtual screen, then checks the settings file and the clipboard.
#
# usage: scripts/e2e.sh COMMAND...     for example: scripts/e2e.sh target/debug/rlogg
#
# Needs Xvfb, a window manager (openbox), xdotool and xclip. COMMAND can also
# start the Windows build with Wine. Set E2E_SCREENSHOTS to a directory to keep
# pictures (needs ImageMagick).
set -euo pipefail
export LC_ALL=C.UTF-8

[ $# -gt 0 ] || { sed -n '2,10p' "$0"; exit 2; }
command=("$@")
work=$(mktemp -d)
pids=()
cleanup() {
    for pid in "${pids[@]}"; do kill "$pid" 2>/dev/null || true; done
    rm -rf "$work"
}
trap cleanup EXIT

shot() { [ -z "${E2E_SCREENSHOTS:-}" ] || import -window root "$E2E_SCREENSHOTS/$1.png"; }
fail() { echo "FAILED: $*" >&2; shot failure || true; exit 1; }

# Runs a command until it succeeds. NAME is a program that was started with the
# process number PID and writes to $work/NAME.
wait_for() { # NAME PID COMMAND...
    local name=$1 pid=$2
    shift 2
    for _ in $(seq 600); do
        "$@" >/dev/null 2>&1 && return
        kill -0 "$pid" 2>/dev/null || fail "$name ended: $(cat "$work/$name")"
        sleep 0.1
    done
    fail "$name is not ready after a minute: $(cat "$work/$name")"
}

# Let the X server choose a free display. It can take seconds to start.
exec 9>"$work/display"
Xvfb -displayfd 9 -screen 0 1200x800x24 >"$work/Xvfb" 2>&1 &
pids+=($!)
wait_for Xvfb $! test -s "$work/display"
DISPLAY=:$(cat "$work/display")
export DISPLAY
# A window that is opened before the window manager is ready can stay hidden.
openbox >"$work/openbox" 2>&1 &
pids+=($!)
wait_for openbox $! xdotool get_num_desktops

log=$work/app.log
settings=$work/settings.toml
for i in $(seq 1 5000); do
    level=INFO
    [ $((i % 100)) -eq 0 ] && level=ERROR
    echo "2026-01-01 00:00:00 $level request $i 完成"
done >"$log"
echo "${E2E_SETTINGS:-}" >"$settings"

start() {
    "${command[@]}" --settings "$settings" "$@" >"$work/output" 2>&1 &
    app=$!
    pids+=("$app")
    window=$(timeout 60 xdotool search --sync --onlyvisible --name 'app.log - rlogg' | head -1)
    [ -n "$window" ] || fail "no window: $(cat "$work/output")"
    xdotool windowactivate --sync "$window"
    sleep "${E2E_DELAY:-0.5}"
}
keys() { xdotool key --delay 30 "$@"; sleep "${E2E_DELAY:-0.5}"; }
text() { xdotool type --delay 20 "$1"; sleep "${E2E_DELAY:-0.5}"; }
quit() {
    keys ctrl+q
    timeout 20 tail --pid="$app" -f /dev/null || fail "the program does not end"
    wait "$app" || fail "the program ended with code $?: $(cat "$work/output")"
}
saved() { grep -qF -- "$1" "$settings" || fail "not in the settings: $1"$'\n'"$(cat "$settings")"; }
clipboard() {
    local text
    text=$(timeout 5 xclip -o -selection clipboard | tr -d '\r') || true
    [ "$text" = "$1" ] || fail "clipboard has '$text' instead of '$1'"
}

echo "search, copy, mark and follow"
start "$log"
keys ctrl+shift+f
text 'ERROR.*4200'
keys Return
# Go to the filtered view and pick its only line.
eval "$(xdotool getwindowgeometry --shell "$window")"
xdotool mousemove $((X + 400)) $((Y + HEIGHT * 3 / 4)) click 1
sleep 0.3
keys Home ctrl+c
clipboard "2026-01-01 00:00:00 ERROR request 4200 完成"
keys m
shot search
quit
saved 'search = "ERROR.*4200"'
saved 'search_history = ["ERROR.*4200"]'
saved 'marks = [4199]'
saved 'follow = false'

echo "restore the session and go to a line"
start
shot restored
keys ctrl+g
text '1,234'
keys Return
keys ctrl+c
clipboard "2026-01-01 00:00:00 INFO request 1234 完成"

echo "quick find"
keys ctrl+f
text 'request 77'
keys Return
# The found text itself is selected.
keys Escape
keys ctrl+c
clipboard "request 77"

echo "follow a growing file, then rotate it"
keys f
for i in $(seq 1 50); do echo "new line $i"; done >>"$log"
sleep 1.5
shot follow
keys End ctrl+End ctrl+c
clipboard "new line 50"
mv "$log" "$log.1"
echo "first line of the next file" >"$log"
sleep 1.5
shot rotated
keys ctrl+a ctrl+c
clipboard "first line of the next file"

echo "change the preferences and the highlighters"
keys alt+t p
keys ctrl+a
text 'DejaVu Sans Mono'
keys Tab Tab ctrl+a
text 20
shot preferences
# A field with a number keeps the return key for itself.
keys Tab Return
# The new font is in use, and the window opens again with the new values.
shot font
keys alt+t p
keys Escape
keys alt+t h
keys Tab space
text 'next file'
shot highlighters
keys Return
shot highlighted
quit
saved 'marks = []'
saved 'font = "DejaVu Sans Mono"'
saved 'font_size = 20'
saved 'pattern = "next file"'
echo "passed"
