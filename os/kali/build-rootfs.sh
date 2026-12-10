#!/bin/bash
# Builds the Kali root filesystem that `gh0st kali install` unpacks
# (docs/kali.md). Runs in the build container (os/build.sh kali).
#   build-rootfs.sh OUTDIR
# Writes kali-rootfs-YYYYMMDD.tar.zst and rootfs, the manifest to commit
# as os/kali/rootfs once the tarball is a release asset.
#
# Kali's own rootfs tarballs carry an unsigned SHA256SUMS. This one comes
# from Kali's archive, whose Release apt checks against the pinned keyring,
# and the gh0st-kali deb pins its hash, so our signed repo covers it.
set -euo pipefail

out=${1:?out dir}
OS=${OS:-/src/os}
LOCK=${LOCK:-$OS/lock.json}
WORK=${WORK:-/work}

log() { printf '\033[1m== %s\033[0m\n' "$*"; }
die() { printf 'error: %s\n' "$*" >&2; exit 1; }

mirror=$(jq -r .kali.mirror "$LOCK")
suite=$(jq -r .kali.suite "$LOCK")
include=$(jq -r '.kali.include | join(",")' "$LOCK")
key_url=$(jq -r .kali.keyring.url "$LOCK")
key_sha=$(jq -r .kali.keyring.sha256 "$LOCK")
key_fpr=$(jq -r .kali.keyring.fingerprint "$LOCK")
release_url=$(jq -r .kali.release_url "$LOCK")

work=$WORK/kali
rm -rf "$work"
mkdir -p "$work/keyring" "$out"

log "kali: keyring"
curl -fsSL --proto '=https' --retry 3 -o "$work/keyring.deb" "$key_url"
echo "$key_sha  $work/keyring.deb" | sha256sum -c --quiet || die "kali keyring: SHA-256 mismatch"
dpkg-deb -x "$work/keyring.deb" "$work/keyring"
keyring=$work/keyring/usr/share/keyrings/kali-archive-keyring.gpg
[ -f "$keyring" ] || die "kali keyring: no kali-archive-keyring.gpg in the deb"
gpg --batch --no-default-keyring --keyring "$keyring" --with-colons --fingerprint 2>/dev/null |
    awk -F: '$1 == "fpr" {print $10}' | grep -qx "$key_fpr" ||
    die "kali keyring: fingerprint $key_fpr not in it"

dpkgopts=()
while IFS= read -r line; do
    dpkgopts+=(--dpkgopt="$line")
done < <(grep -E '^path-' "$OS/packages/gh0st-base/root/etc/dpkg/dpkg.cfg.d/50gh0st-excludes")

# The day of the build, not the commit: Kali's archive moves daily.
date=$(date -u +%Y%m%d)
name=kali-rootfs-$date.tar.zst
log "kali: mmdebstrap $suite ($include)"
mmdebstrap --mode=root --variant=minbase --architectures=arm64 \
    --keyring="$keyring" \
    --aptopt='APT::Install-Recommends "false"' \
    --aptopt='Acquire::Languages "none"' \
    "${dpkgopts[@]}" \
    --include="$include" \
    --skip=chroot/policy-rc.d \
    --setup-hook='install -d "$1/usr/sbin" && printf "#!/bin/sh\nexit 101\n" > "$1/usr/sbin/policy-rc.d" && chmod 755 "$1/usr/sbin/policy-rc.d"' \
    --customize-hook="bash $OS/kali/customize.sh \"\$1\" '$mirror' '$suite'" \
    "$suite" "$work/$name" "deb $mirror $suite main contrib non-free non-free-firmware" \
    > "$work/mmdebstrap.log" 2>&1 || {
    tail -40 "$work/mmdebstrap.log"
    die "mmdebstrap failed, log in $work/mmdebstrap.log"
}
grep -E '^W:' "$work/mmdebstrap.log" || true

# The unpacked size, so the device checks its free space before it starts.
unpacked=$(zstd -dc "$work/$name" | tar -tv --numeric-owner | awk '{s += $3} END {print s}')
cp "$work/$name" "$out/$name"
{
    echo "# Written by os/kali/build-rootfs.sh. Commit it once the tarball is"
    echo "# the release asset it names (docs/kali.md, Updating the rootfs)."
    echo "date $date"
    echo "url $release_url/kali-$date/$name"
    echo "sha256 $(sha256sum "$out/$name" | cut -d' ' -f1)"
    echo "size $(stat -c %s "$out/$name")"
    echo "unpacked $unpacked"
} > "$out/rootfs"
log "kali: $out/$name"
cat "$out/rootfs"
