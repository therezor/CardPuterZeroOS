#!/bin/bash
# mmdebstrap customize hook for the Kali rootfs: $1 root, $2 mirror, $3 suite.
set -euo pipefail
root=$1
mirror=$2
suite=$3

rm -f "$root/etc/apt/sources.list" "$root"/etc/apt/apt.conf.d/99mmdebstrap \
    "$root"/etc/dpkg/dpkg.cfg.d/99mmdebstrap
cat > "$root/etc/apt/sources.list.d/kali.sources" <<SOURCES
Types: deb
URIs: $mirror
Suites: $suite
Components: main contrib non-free non-free-firmware
Signed-By: /usr/share/keyrings/kali-archive-keyring.gpg
SOURCES

# policy-rc.d comes from the setup hook and stays: nothing in Kali runs
# systemd, so a package that started its daemon on install would start it
# on the device, outside every unit.
[ -x "$root/usr/sbin/policy-rc.d" ] || { echo "policy-rc.d missing" >&2; exit 1; }

# Docs and man pages stay out on later installs too.
install -D -m 644 ${OS:-/src/os}/packages/gh0st-base/root/etc/dpkg/dpkg.cfg.d/50gh0st-excludes \
    "$root/etc/dpkg/dpkg.cfg.d/50gh0st-excludes"

# The host's own: `gh0st kali` binds resolv.conf, the hostname is the
# device's, and identity is never shipped.
: > "$root/etc/resolv.conf"
echo kali > "$root/etc/hostname"
: > "$root/etc/machine-id"
rm -f "$root/var/lib/dbus/machine-id" "$root"/etc/ssh/ssh_host_*
rm -rf "$root"/var/lib/apt/lists/* "$root"/var/cache/apt/*.bin "$root"/var/cache/apt/archives/*.deb
rm -rf "$root"/var/log/*.log "$root"/var/log/apt/* "$root/root/.bash_history"
