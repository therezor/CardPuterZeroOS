#!/bin/bash
# Debian's wpasupplicant with patches/ on top, so NetworkManager sees that
# the Wi-Fi chip does WPA3 (docs/image-build.md, Our wpasupplicant).
#   build.sh OUTDIR
# The source is pinned in lock.json under "sources". WPA_VERSION is ours.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
outdir=$1
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
src=$work/wpa
mkdir "$src"

while read -r url; do
    f=$CACHE/sources/$(basename "$url")
    case $f in
        *.orig.tar.*) tar -xf "$f" -C "$src" --strip-components=1 ;;
        *.debian.tar.*) tar -xf "$f" -C "$src" ;;
    esac
done < <(jq -r '.sources[] | select(.name == "wpa") | .files[].url' "$LOCK")

cd "$src"
base=$(jq -r '.sources[] | select(.name == "wpa") | .version' "$LOCK")
[ "$(dpkg-parsechangelog -S Version)" = "$base" ] ||
    { echo "error: the wpa source is not $base, as lock.json says" >&2; exit 1; }

cp "$here"/patches/*.patch debian/patches/
{ echo; (cd "$here/patches" && printf '%s\n' *.patch); } >> debian/patches/series
maint="Gh0st OS <15324879+therezor@users.noreply.github.com>"
sed -i "s/^Maintainer: \(.*\)/Maintainer: $maint\nXSBC-Original-Maintainer: \1/" debian/control
{
    printf 'wpa (%s) trixie; urgency=medium\n\n  * Gh0st OS: report SAE over D-Bus.\n\n' "$WPA_VERSION"
    printf ' -- %s  %s\n\n' "$maint" "$(date -u -R -d "@$SOURCE_DATE_EPOCH")"
    cat debian/changelog
} > "$work/changelog"
mv "$work/changelog" debian/changelog

# Without docs, Debian's rules still edit the example programs.
sed -i '/^execute_after_dh_installexamples:/,/^$/d' debian/rules
export DEB_BUILD_PROFILES="pkg.wpa.nogui noudeb nodoc"
export DEB_BUILD_OPTIONS="nodoc noautodbgsym parallel=$(nproc)"
dpkg-buildpackage -b -uc -us > "$work/build.log" 2>&1 ||
    { tail -40 "$work/build.log" >&2; echo "error: wpasupplicant did not build" >&2; exit 1; }

cp "$work"/wpasupplicant_*.deb "$outdir/"
echo "built wpasupplicant $WPA_VERSION"
