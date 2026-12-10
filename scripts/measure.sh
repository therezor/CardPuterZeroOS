#!/usr/bin/env bash
# Measures a launcher on the device: memory (PSS), wakeups and CPU while idle.
# Run the same way for stock and for gh0st, so the numbers compare. Usage:
#   GH0ST_HOST=pi@cardputer.local scripts/measure.sh M5CardputerZero-APPLaunch
#   GH0ST_HOST=pi@cardputer.local scripts/measure.sh gh0st
#   GH0ST_HOST=pi@cardputer.local scripts/measure.sh system     # the whole OS
#   GH0ST_HOST=pi@cardputer.local scripts/measure.sh "gh0st keyring"
#   GH0ST_HOST=pi@cardputer.local scripts/measure.sh "gh0st session"
#   GH0ST_HOST=pi@cardputer.local scripts/measure.sh boot       # the last boot
# The keyring can't be traced or dumped, so its /proc files are root's: the
# script reads them through sudo when it must, which may ask for the password.
set -euo pipefail

host=${GH0ST_HOST:?set GH0ST_HOST}
name=${1:?process name, for example gh0st or M5CardputerZero-APPLaunch, or system}
secs=${2:-60}

# Runs the script on stdin on the device, with `sudo` or nothing before bash
# and the rest as its arguments. The script goes as an argument, not on
# ssh's stdin, so sudo can ask for a password on the terminal.
on_device() {
    local pre=$1 script
    shift
    script=$(cat)
    local tty=() input=/dev/null
    if { : </dev/tty; } 2>/dev/null; then
        tty=(-t) input=/dev/tty
    fi
    # The command is built here on purpose and runs on the device.
    # shellcheck disable=SC2029
    ssh ${tty[@]+"${tty[@]}"} "$host" "$pre bash -c $(printf '%q' "$script") bash ${*:+$(printf '%q ' "$@")}" <"$input"
}

if [ "$name" = boot ]; then
    # Read only. Seconds since the kernel started, from systemd's monotonic
    # timestamps, so it works with the journal off. The firmware's time
    # before the kernel doesn't show here.
    on_device "" <<'REMOTE'
at() {
    v=$(systemctl $3 show -p "$2" --value "$1" 2>/dev/null)
    if [ -n "$v" ] && [ "$v" != 0 ]; then awk -v u="$v" 'BEGIN {printf "%6.2f s", u / 1e6}'; else printf '     -'; fi
}
row() { printf '%-30s %s\n' "$1" "$2"; }
echo "== $(systemd-analyze 2>/dev/null | head -1)"
panel=$( { dmesg 2>/dev/null || sudo dmesg 2>/dev/null; } |
    awk -F'[][]' '/Initialized panel-mipi-dbi/ {printf "%6.2f s", $2; exit}')
row "panel DRM device"             "${panel:-     - (dmesg needs root)}"
row "splash start"                 "$(at fb_load.service ExecMainStartTimestampMonotonic)"
row "splash on the glass"          "$(at fb_load.service ActiveEnterTimestampMonotonic)"
row "splash exit"                  "$(at fb_load.service ExecMainExitTimestampMonotonic)"
row "NetworkManager start"         "$(at NetworkManager.service InactiveExitTimestampMonotonic)"
row "NetworkManager ready"         "$(at NetworkManager.service ActiveEnterTimestampMonotonic)"
row "network.target"               "$(at network.target ActiveEnterTimestampMonotonic)"
row "systemd-user-sessions"        "$(at systemd-user-sessions.service ActiveEnterTimestampMonotonic)"
row "user@1000 start"              "$(at user@1000.service InactiveExitTimestampMonotonic)"
row "user@1000 ready"              "$(at user@1000.service ActiveEnterTimestampMonotonic)"
row "setup start"                  "$(at gh0st-setup.service ExecMainStartTimestampMonotonic)"
row "shell start"                  "$(at gh0st.service ExecMainStartTimestampMonotonic --user)"
row "shell first frame"            "$(at gh0st.service ActiveEnterTimestampMonotonic --user)"
echo "== critical chain to the shell's session"
systemd-analyze critical-chain --no-pager user@1000.service 2>/dev/null | tail -n +3
echo "== slowest system units"
systemd-analyze blame --no-pager 2>/dev/null | head -15
echo "== slowest user units"
systemd-analyze --user blame --no-pager 2>/dev/null | head -8
REMOTE
    exit 0
fi

if [ "$name" = system ]; then
    # Read only: nothing here changes the system being measured. Root reads
    # every process's PSS.
    on_device sudo "$secs" <<'REMOTE'
secs=$1
irq() { awk '/dwc2|mmc|spi/ {for (i = 2; i <= 5; i++) s += $i} END {print s}' /proc/interrupts; }
ctx() { awk '/^ctxt/ {print $2}' /proc/stat; }
echo "== os";        . /etc/os-release; echo "$PRETTY_NAME, $(uname -r)"
echo "== memory";    grep -E 'MemTotal|MemAvailable|Cma(Total|Free)|SwapTotal|SwapFree' /proc/meminfo
echo "== gpu";       vcgencmd get_mem gpu 2>/dev/null || echo "vcgencmd missing"
echo "== packages";  echo "$(dpkg-query -W | wc -l) packages, /usr $(du -sh /usr 2>/dev/null | cut -f1)"
echo "== top pss";   for p in /proc/[0-9]*; do
                         k=$(awk '/^Pss:/ {print $2}' "$p/smaps_rollup" 2>/dev/null) || continue
                         [ -n "$k" ] && echo "$k $(cat "$p/comm")"
                     done | sort -rn | head -15
echo "== services";  systemctl list-units --type=service --state=running --no-legend --plain | awk '{print $1}' | tr '\n' ' '; echo
echo "== timers";    systemctl list-timers --no-legend --plain | awk '{print $(NF-1)}' | tr '\n' ' '; echo
echo "== listening"; ss -tulnH 2>/dev/null || echo "ss missing"
echo "== boot";      systemd-analyze 2>/dev/null | head -1
i0=$(irq) c0=$(ctx)
sleep "$secs"
i1=$(irq) c1=$(ctx)
echo "== idle ${secs}s"
echo "irqs (dwc2, mmc, spi): $((i1 - i0)), context switches: $((c1 - c0))"
for f in /sys/class/power_supply/*/current_now; do
    [ -r "$f" ] && echo "current: $(( $(cat "$f") / 1000 )) mA ($f)"
done
REMOTE
    exit 0
fi

on_device "" "$name" "$secs" <<'REMOTE'
set -euo pipefail
name=$1 secs=$2
pid=$(pgrep -o -f "/$name( |$)" || pgrep -o -f "$name")
ticks=$(getconf CLK_TCK)
cpu() { awk '{print $14 + $15}' "/proc/$pid/stat"; }
# Every thread's switches: /proc/PID/status counts the main thread only.
rd() { cat "$@" 2>/dev/null || sudo cat "$@"; }
switches() { rd /proc/"$pid"/task/*/status | awk '/ctxt_switches/ {s += $2} END {print s}'; }
threads() { awk '/^Threads/ {print $2}' "/proc/$pid/status"; }
echo "process   $name (pid $pid, $(threads) threads)"
rd "/proc/$pid/smaps_rollup" | grep -E '^(Rss|Pss|Private_Dirty)' | sed 's/^/memory    /'
c0=$(cpu) s0=$(switches)
sleep "$secs"
c1=$(cpu) s1=$(switches)
echo "idle      ${secs}s"
echo "wakeups   $((s1 - s0)) context switches"
echo "cpu       $(( (c1 - c0) * 1000 / ticks )) ms"
REMOTE
