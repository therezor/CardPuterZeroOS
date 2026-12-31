#!/bin/bash
# Web addresses and Wi-Fi codes end to end: the real shell under --sim with
# gh0st session on a private bus, and an app in front that opens them. Linux
# only, as keyring_sim.sh:
#
#   dbus-run-session -- crates/gh0st/tests/links_sim.sh
#
# GH0ST names a build of gh0st.
set -euo pipefail
GH0ST=${GH0ST:-gh0st}
# Absolute: apps the shell starts run in another folder.
case $GH0ST in
*/*) GH0ST=$(cd "$(dirname "$GH0ST")" && pwd)/${GH0ST##*/} ;;
*) GH0ST=$(command -v "$GH0ST") ;;
esac
work=$(mktemp -d)
shell=
fail() {
    echo "FAIL: $*" >&2
    echo "--- shell log" >&2
    tail -40 "$work/shell.log" >&2 || true
    exit 1
}
cleanup() {
    exec 3>&- 2>/dev/null || true
    [ -n "$shell" ] && kill "$shell" 2>/dev/null
    # Probe loops until told; parked, only SIGKILL ends it.
    pg=$(sed -n 's/.*started Probe (pgid \([0-9]*\)).*/\1/p' "$work/shell.log" 2>/dev/null | head -1)
    [ -n "$pg" ] && kill -KILL -- "-$pg" 2>/dev/null || true
    wait 2>/dev/null || true
    rm -rf "$work"
}
trap cleanup EXIT
mkdir -p "$work"/{home/.config/cardputerzero,frames,ours,stock,icons}
echo '{"gh0st": {"lock": {"password": true}}}' >"$work/home/.config/cardputerzero/config.json"
# Never the host's own password check.
cat >"$work/chkpwd" <<'SH'
#!/usr/bin/python3
import sys
sys.exit(0 if sys.stdin.buffer.read() == b"pw\0" else 7)
SH
cat >"$work/passwd" <<'SH'
#!/bin/sh
echo "me P 2026-11-23 0 99999 7 -1"
SH
mkfifo "$work/keys"

app() { # folder, file, name, program and its arguments, MimeType
    printf '[Desktop Entry]\nType=Application\nName=%s\nExec=%s\nMimeType=%s\n' "$3" "$4" "${5:-}" \
        >"$work/$1/$2.desktop"
}
# Runs what the test leaves in run, as the app in front.
cat >"$work/probe" <<SH
#!/bin/sh
while sleep 0.1; do
    [ -f "$work/run" ] && { sh "$work/run"; rm -f "$work/run"; }
done
SH
printf '#!/bin/sh\nprintf "%%s|" "$@" >"%s"\n' "$work/browsed" >"$work/browser"
printf '#!/bin/sh\nprintf "%%s|" "$@" >"%s"\n' "$work/joined" >"$work/settings"
chmod +x "$work/chkpwd" "$work/passwd" "$work/probe" "$work/browser" "$work/settings"
app stock probe Probe "$work/probe"

export HOME=$work/home GH0ST_SERVICES=1 GH0ST_SERVICES_EXE=$GH0ST \
    GH0ST_KEYRING_VAULT=$work/login.vault GH0ST_CHKPWD=$work/chkpwd \
    GH0ST_PASSWD=$work/passwd GH0ST_APPS_OURS=$work/ours \
    GH0ST_APPS_STOCK=$work/stock GH0ST_ICON_ROOT=$work/icons GH0ST_LOG=debug
"$GH0ST" shell --sim "$work/frames" <"$work/keys" >"$work/shell.log" 2>&1 &
shell=$!
exec 3>"$work/keys"
say() { printf '%s\n' "$@" >&3; }
until_true() { # what, then the test
    local what=$1
    shift
    for _ in $(seq 100); do "$@" && return 0; sleep 0.1; done
    fail "never: $what"
}
saw() { grep -q "$1" "$work/shell.log"; }
hand_over() { # run.tmp to Probe, once it is done with the last
    until_true "Probe is free" test ! -e "$work/run"
    mv "$work/run.tmp" "$work/run"
}
from_front() { # an address, which Probe opens; its exit code lands in rc
    rm -f "$work/rc"
    printf "'%s' open '%s' 2>/dev/null; echo \$? >'%s'\n" "$GH0ST" "$1" "$work/rc" >"$work/run.tmp"
    hand_over
}
sleep 1
say "tab" "enter" "wait 100" "type pw" "enter"
until_true "it unlocks" saw "keyring Unlocked"
say "enter"
until_true "Probe starts" saw "started Probe"

echo "no browser: a web address is refused"
from_front "https://example.com/a?b=1"
until_true "the refusal" test -s "$work/rc"
[ "$(cat "$work/rc")" != 0 ] || fail "a web address was taken"

app stock browser Browser "$work/browser %u" "x-scheme-handler/https;"
app ours settings Settings "$work/settings"
kill -HUP "$shell"
sleep 0.5

echo "a program behind the app in front opens nothing"
"$GH0ST" open "https://example.com/behind" 2>/dev/null || true
sleep 0.5
[ ! -e "$work/browsed" ] || fail "the browser ran for a program behind"

echo "a Wi-Fi code: Settings gets an id, and the shell never the password"
# A caller that leaves takes its request along, so this one stays.
cat >"$work/ask.py" <<'PY'
import time
from gi.repository import Gio, GLib
bus = Gio.bus_get_sync(Gio.BusType.SESSION)
bus.call_sync("org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop",
              "org.freedesktop.portal.OpenURI", "OpenURI",
              GLib.Variant("(ssa{sv})", ("", "WIFI:T:WPA;S:Home;P:password1;;", {})),
              None, Gio.DBusCallFlags.NONE, -1, None)
time.sleep(2)
PY
echo "python3 '$work/ask.py'" >"$work/run.tmp"
hand_over
until_true "Settings runs" test -s "$work/joined"
grep -qE '^--wifi\|[0-9]+\|$' "$work/joined" || fail "Settings got: $(cat "$work/joined")"
saw password1 && fail "the shell heard the password"
until_true "Probe is back" saw "resumed Probe"

echo "a web address: the browser gets it as one argument"
from_front 'https://example.com/a?b=1&c=$(id);d'
until_true "the browser runs" test -s "$work/browsed"
[ "$(cat "$work/browsed")" = 'https://example.com/a?b=1&c=$(id);d|' ] || fail "the browser got: $(cat "$work/browsed")"

echo "all passed"
