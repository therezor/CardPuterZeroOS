#!/bin/bash
# Tier 1 checks on the last image built for a variant. Offline: they read
# the reports, the rootfs tar and the boot partition. Exit 1 on any FAIL.
set -uo pipefail
variant=$1
build=$WORK/build/image-$variant
R=$build/reports
M=$OS/image/manifest
V=$OS/image/variants/$variant
[ -f "$build/rootfs.tar" ] || { echo "no image for $variant: run os/build.sh image $variant"; exit 1; }
fails=0
ok() { printf 'ok    %s\n' "$*"; }
bad() { printf 'FAIL  %s\n' "$*"; fails=$((fails + 1)); }
words() { grep -hv '^#' "$@" 2>/dev/null | awk 'NF {print $1}'; }

# Packages: exactly the lock. A new dependency is a reviewed diff.
lock_lines "$R/packages.tsv" > "$build/packages.now"
lock=$V/packages.lock
if [ ! -f "$lock" ]; then
    bad "no $lock: run os/build.sh relock $variant"
elif diff -u <(grep -v '^#' "$lock") "$build/packages.now" > "$build/packages.diff"; then
    ok "$(wc -l < "$build/packages.now") packages match the lock"
else
    bad "packages differ from the lock (os/build.sh relock $variant accepts):"
    grep -E '^[+-][^+-]' "$build/packages.diff" | head -30
fi

# Deny list.
hits=
while read -r pat; do
    while read -r name; do
        # shellcheck disable=SC2053
        [[ $name == $pat ]] && hits="$hits $name"
    done < <(cut -f1 "$R/packages.tsv")
done < <(words "$M/deny.list" "$V/deny.list")
if [ -z "$hits" ]; then ok "nothing from the deny list"; else bad "denied packages:$hits"; fi

# Raspberry Pi builds only where lock.json pins them.
rpt=$(awk -F'\t' '$2 ~ /rpt/ && $1 !~ /^gh0st-/ {print $1}' "$R/packages.tsv" | sort)
allowed=$(jq -r '.rpt[].name' "$LOCK" | sort)
extra=$(comm -23 <(echo "$rpt") <(echo "$allowed"))
if [ -z "$extra" ]; then ok "rpt packages all pinned in lock.json"; else bad "unpinned rpt packages: $extra"; fi

# libcamera moves as one: its libraries, the IPA, the headers and the
# Python binding the Store's camera apps load.
cams=$(jq -r '.rpt[] | select(.name | test("libcamera")) | .version' "$LOCK" | sort -u)
if [ "$(echo "$cams" | wc -l)" -eq 1 ]; then ok "libcamera pins agree ($cams)"; else bad "libcamera pins differ: $(echo $cams)"; fi

# Debian's own wpasupplicant hides WPA3 from NetworkManager.
wpa=$(awk -F'\t' '$1 == "wpasupplicant" {print $2}' "$R/packages.tsv")
if [[ $wpa == *+gh0st* ]]; then
    ok "wpasupplicant is ours ($wpa)"
else
    bad "wpasupplicant $wpa is Debian's: move the wpa pin in lock.json to it"
fi

# What lock.json publishes only for Store apps stays out of the image.
inside=$(comm -12 <(cut -f1 "$R/packages.tsv" | sort) <(jq -r '.rpt[] | select(.use == "repo") | .name' "$LOCK" | sort))
if [ -z "$inside" ]; then ok "no Store-only package in the image"; else bad "Store-only packages installed: $inside"; fi

# What apt marks manual is roots.list plus Debian's required base, which
# mmdebstrap marks manual.
want=$(words "$M/roots.list" "$V/roots.list" | sort)
base=$(awk -F'\t' '$2 == "required" || $3 == "yes" {print $1}' "$R/priority.tsv" | sort)
unasked=$(comm -23 "$R/manual.txt" <(sort -u <(echo "$want") <(echo "$base")) | tr '\n' ' ')
unmarked=$(comm -23 <(echo "$want") "$R/manual.txt" | tr '\n' ' ')
if [ -z "$unasked$unmarked" ]; then
    ok "manual packages are roots.list plus the required base"
else
    bad "manual packages differ from roots.list: extra [$unasked] missing [$unmarked]"
fi

# Enabled units.
for kind in system user; do
    exp=$V/units-$kind.expected
    if [ ! -f "$exp" ]; then
        bad "no $exp: run os/build.sh relock $variant"
    elif diff -u "$exp" "$R/units-$kind.txt" > "$build/units-$kind.diff"; then
        ok "$kind units as expected ($(wc -l < "$exp"))"
    else
        bad "$kind units differ:"
        grep -E '^[+-][^+-]' "$build/units-$kind.diff"
    fi
done
# One timer: the daily update check, which the user can turn off.
if grep '\.timer enabled' "$R/units-system.txt" | grep -qv '^gh0st-update-daily\.timer '; then
    bad "a timer other than the daily update check is enabled"
else
    ok "only the update check's timer"
fi

# Per-device identity is made on the device.
list=$build/rootfs.list
tar -tvf "$build/rootfs.tar" > "$list"
if grep -q 'etc/ssh/ssh_host_' "$list"; then bad "SSH host keys in the image"; else ok "no SSH host keys"; fi
# A missing machine-id makes the first boot preset every unit.
if awk '$6 == "./etc/machine-id" && $3 == 0 {f = 1} END {exit !f}' "$list"; then
    ok "machine-id empty"
else
    bad "machine-id is missing or not empty"
fi
# The build's `disable *` stays out of the image: on the device it would
# keep the service of every package installed later off.
presets=$(awk '$6 ~ /^\.\/(usr\/lib|etc)\/systemd\/(system|user)-preset\/[^\/]+$/ {print $6}' "$list")
if [ -z "$presets" ]; then
    bad "no unit presets in the image"
elif grep -qE '^[[:space:]]*disable[[:space:]]+\*[[:space:]]*$' < <(tar -xOf "$build/rootfs.tar" $presets); then
    bad "a preset in the image disables every unit"
else
    ok "no preset disables every unit"
fi
if grep -q 'var/lib/systemd/random-seed' "$list"; then bad "random seed in the image"; else ok "no random seed"; fi
if grep -E 'var/lib/apt/lists/[^/]+_' "$list" | grep -q .; then bad "apt lists in the image"; else ok "no apt lists"; fi
if grep -q 'system-connections/.' "$list"; then bad "Wi-Fi profiles in the image"; else ok "no Wi-Fi profiles"; fi

# First-boot setup makes the user: its marker, no UID 1000 yet, root locked.
if grep -qE ' \./var/lib/gh0st/setup$' "$list"; then ok "setup's marker present"; else bad "no setup marker"; fi
if tar -xOf "$build/rootfs.tar" ./etc/passwd | awk -F: '$3 == 1000 {f = 1} END {exit !f}'; then
    bad "a UID 1000 user in the image"
else
    ok "no user: setup makes it"
fi
if tar -xOf "$build/rootfs.tar" ./etc/shadow | awk -F: '$1 == "root" && $2 !~ /^[!*]/ {f = 1} END {exit !f}'; then
    bad "root has a password"
else
    ok "root locked"
fi

# Boot partition: every overlay config.txt names is there, and nothing for
# other boards.
mdir -b -i "$build/boot.vfat" ::/overlays > "$build/overlays.list"
missing=
for o in $(sed -n 's/^dtoverlay=\([^,]*\).*/\1/p' "$build/bootfs/config.txt"); do
    grep -qx "::/overlays/$o.dtbo" "$build/overlays.list" || missing="$missing $o"
done
if [ -z "$missing" ]; then ok "all overlays in config.txt present"; else bad "missing overlays:$missing"; fi
# A Grove unit must not reach the keyboard's bus during boot.
if grep -qx 'gpio=4=op,dl' "$build/bootfs/config.txt"; then
    ok "the Grove port starts off the I2C bus"
else
    bad "config.txt leaves the Grove port on the I2C bus"
fi
# Cap apps load this one at run time for the Cap CC1101's NFC chip.
if grep -qx "::/overlays/spi0-spidev2-gpio22-overlay.dtbo" "$build/overlays.list"; then
    ok "the Cap NFC overlay is present"
else
    bad "spi0-spidev2-gpio22-overlay missing"
fi
if mdir -b -i "$build/boot.vfat" ::/ | grep -qiE 'initramfs|2712|start4'; then
    bad "Pi 4/5 or initramfs files on the boot partition"
else
    ok "boot files are CM0 only"
fi
# The Wi-Fi node has a country map, or brcmfmac never sends the country to
# the firmware. M5's overlay gets it from os/kernel/m5-patches.
wifi=/soc/mmcnr@7e300000/wifi@1
if fdtoverlay -i "$build/bootfs/bcm2710-rpi-cm0.dtb" -o "$build/cm0-v5.dtb" \
        "$build/bootfs/overlays/cardputerzero-v5-overlay.dtbo" 2>/dev/null &&
   fdtget "$build/cm0-v5.dtb" "$wifi" brcm,ccode-map-trivial >/dev/null 2>&1; then
    ok "the Wi-Fi node has a country map"
else
    bad "the Wi-Fi node has no country map"
fi
# M5's start.elf and fixup.dat, a pair, and the splash config.txt names.
m5fw=$(jq -r '.git[] | select(.name == "cardputerzero-pi-gen") | .files | to_entries[] |
    "\(.value)  \(.key | split("/") | last)"' "$LOCK")
if (cd "$build/bootfs" && echo "$m5fw" | sha256sum -c --quiet 2>/dev/null); then
    ok "M5's start.elf and fixup.dat"
else
    bad "start.elf or fixup.dat is not M5's"
fi
splash=$(sed -n 's/^splash_screen=//p' "$build/bootfs/config.txt")
if [ -n "$splash" ] && [ -s "$build/bootfs/$splash" ]; then
    ok "the firmware splash is present"
else
    bad "splash_screen missing or its file absent"
fi

# The rest needs the tree: extract it once.
tree=$build/tree
rm -rf "$tree"
mkdir -p "$tree"
tar -xf "$build/rootfs.tar" -C "$tree"

for f in /usr/bin/pkexec /usr/bin/sudo /usr/sbin/unix_chkpwd; do
    [ -e "$tree$f" ] && stat -c '%A %U:%G %n' "$tree$f" | sed "s|$tree||"
done > "$build/modes.txt"
if grep -q '^-rwsr-xr-x root:root /usr/bin/pkexec' "$build/modes.txt" &&
   grep -q '^-rwsr-xr-x root:root /usr/bin/sudo' "$build/modes.txt" &&
   grep -q '^-rwxr-sr-x root:shadow /usr/sbin/unix_chkpwd' "$build/modes.txt"; then
    ok "setuid and setgid bits kept"
else
    bad "setuid or setgid bits wrong:"
    cat "$build/modes.txt"
fi
if [ "$(stat -c %i "$tree/usr/bin/gh0st")" = "$(stat -c %i "$tree/usr/libexec/gh0st-helper")" ]; then
    ok "gh0st-helper is a hard link to gh0st"
else
    bad "gh0st-helper is not a hard link to gh0st"
fi

# Our systemd-user-sessions is systemd's but for network.target.
u=etc/systemd/system/systemd-user-sessions.service
strip() { grep -v '^#' "$1" | sed 's/ network\.target//'; }
if diff -q <(strip "$tree/$u") <(strip "$tree/usr/lib/systemd/system/${u##*/}") > /dev/null &&
   ! grep -v '^#' "$tree/$u" | grep -q 'network\.target'; then
    ok "systemd-user-sessions matches systemd's, without network.target"
else
    bad "systemd-user-sessions drifted from systemd's copy"
fi

# Commands our binaries run.
missing=
for c in $(words "$M/exec.list"); do
    chroot "$tree" sh -c "command -v $c" > /dev/null || missing="$missing $c"
done
if [ -z "$missing" ]; then ok "every command in exec.list resolves"; else bad "missing commands:$missing"; fi

# Stock app libraries.
nf=$(chroot "$tree" sh -c 'for f in /usr/share/APPLaunch/bin/*; do ldd "$f" | sed "s|^|$f: |"; done' | grep 'not found')
if [ -z "$nf" ]; then ok "stock app libraries resolve"; else bad "unresolved libraries: $nf"; fi

# M5's app template opens these by path, with no fallback on some screens.
missing=
for f in NotoSansCJK-Regular.ttc NotoSansCJK-Medium.ttc; do
    [ -f "$tree/usr/share/fonts/opentype/noto/$f" ] || missing="$missing $f"
done
if [ -z "$missing" ]; then ok "the app template's fonts are present"; else bad "missing fonts:$missing"; fi

# Drivers match the kernel.
kver=$(jq -r .kernel.release "$LOCK")
wrong=
for k in "$tree"/usr/lib/modules/"$kver"/extra/*.ko; do
    modinfo -F vermagic "$k" | grep -q "^$kver " || wrong="$wrong ${k##*/}"
done
if [ -z "$wrong" ]; then ok "driver vermagic is $kver"; else bad "wrong vermagic:$wrong"; fi
if depmod -n -e -b "$tree" -F "$tree/boot/System.map-$kver" "$kver" 2>&1 >/dev/null | grep -qi 'unknown symbol'; then
    bad "unresolved module symbols"
else
    ok "depmod finds no unknown symbols"
fi

# USB Wi-Fi firmware: every name gh0st-wifi's drivers ask for is there.
# ath9k_htc asks for 1.4.0 and loads htc_9271.fw (1.3) when that's absent.
# mt76x0u names the PCIe chip's file too, and rtw88_8822c a wake-on-LAN one.
optional=" ath9k_htc/htc_9271-1.4.0.fw ath9k_htc/htc_7010-1.4.0.fw mediatek/mt7610e.bin rtw88/rtw8822c_wow_fw.bin "
fwdir=$tree/usr/lib/firmware
gone=
for m in $(words "$OS/packages/gh0st-wifi/drivers"); do
    ko=$(find "$tree/usr/lib/modules/$kver" -name "$m.ko*" | head -1)
    [ -n "$ko" ] || { gone="$gone $m(no module)"; continue; }
    for n in $(modinfo -F firmware "$ko"); do
        [[ $optional == *" $n "* ]] && continue
        found=
        for f in "$fwdir/updates/$n" "$fwdir/$n"; do
            for x in "" .xz .zst; do [ -e "$f$x" ] && found=1; done
        done
        [ -n "$found" ] || gone="$gone $m:$n"
    done
done
if [ -z "$gone" ]; then ok "USB Wi-Fi drivers find their firmware"; else bad "missing Wi-Fi firmware:$gone"; fi

# The built-in chip's settings, under the board's name, which the driver asks
# for first: the stock file, with Wi-Fi and Bluetooth sharing the radio.
board=$(fdtget "$build/cm0-v5.dtb" / compatible 2>/dev/null | awk '{print $1}')
ours=$fwdir/updates/brcm/brcmfmac43439-sdio.$board.txt
if [ -f "$ours" ] &&
   [ "$(grep '^btc_' "$ours" | sort | xargs)" = "btc_mode=1 btc_params1=0x7530 btc_params8=0x4e20" ] &&
   diff <(grep -v '^btc_' "$fwdir/cypress/cyfmac43439-sdio.txt") <(grep -v '^btc_' "$ours") >/dev/null; then
    ok "Wi-Fi and Bluetooth share the radio"
else
    bad "the built-in Wi-Fi chip's settings are missing or don't share the radio with Bluetooth"
fi

# Budget.
if [ -f "$V/budget.conf" ]; then
    # shellcheck source=/dev/null
    . "$V/budget.conf"
    n=$(wc -l < "$R/packages.tsv")
    mb=$(awk -F'\t' '{s += $3} END {print int(s / 1024)}' "$R/packages.tsv")
    if [ "$n" -le "$MAX_PACKAGES" ] && [ "$mb" -le "$MAX_INSTALLED_MB" ]; then
        ok "budget: $n packages (max $MAX_PACKAGES), $mb MB (max $MAX_INSTALLED_MB)"
    else
        bad "over budget: $n packages (max $MAX_PACKAGES), $mb MB (max $MAX_INSTALLED_MB)"
    fi
fi

rm -rf "$tree"
echo
if [ "$fails" -eq 0 ]; then echo "all checks passed"; else echo "$fails check(s) failed"; exit 1; fi
