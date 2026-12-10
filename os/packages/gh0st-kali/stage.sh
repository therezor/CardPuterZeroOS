#!/bin/bash
# The manifest of the rootfs the last os/build.sh kali made and a release
# now holds (os/kali/rootfs).
set -euo pipefail
install -D -m 644 "${OS:?}/kali/rootfs" "$1/usr/share/gh0st/kali/rootfs"
