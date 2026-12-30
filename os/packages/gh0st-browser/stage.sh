#!/bin/bash
set -euo pipefail
dest=$1
app=$SRC/crates/gh0st-browser lib=$dest/usr/lib/gh0st-browser
install -D -m 755 "$CARGO_TARGET_DIR/aarch64-unknown-linux-musl/release/gh0st-browser" "$dest/usr/bin/gh0st-browser"
install -D -m 755 "$WORK/webd/gh0st-webd" "$dest/usr/libexec/gh0st-webd"
install -D -m 644 "$WORK/webd/libEGL.so.1" "$lib/libEGL.so.1"
install -D -m 644 "$WORK/webd/ext/libgh0st-block.so" "$lib/ext/libgh0st-block.so"
install -m 644 "$app/reader/Readability.js" "$app/reader/reader.js" "$lib/"
lists=()
while read -r url; do lists+=("$CACHE/sources/$(basename "$url")"); done < <(
    jq -r '.sources[] | select(.name == "easylist") | .files[].url' "$LOCK")
python3 "$app/filters/build.py" "${lists[@]}" -o "$lib/ext/hosts.bin"
chmod 644 "$lib/ext/hosts.bin"
install -D -m 644 "$SRC/packaging/applications/browser.desktop" \
    "$dest/usr/share/gh0st/applications/browser.desktop"
install -d "$dest/usr/share/applications"
ln -s ../gh0st/applications/browser.desktop "$dest/usr/share/applications/gh0st-browser.desktop"
doc=$dest/usr/share/doc/gh0st-browser
install -d "$doc"
{
    echo "ext/hosts.bin is made from the server lists of EasyList and EasyPrivacy"
    echo "(https://easylist.to), by the EasyList authors, commit"
    echo "$(jq -r '.sources[] | select(.name == "easylist") | .version' "$LOCK"), with filters/build.py in our source. It is"
    echo "under Creative Commons Attribution-ShareAlike 3.0 or later"
    echo "(https://creativecommons.org/licenses/by-sa/3.0/)."
    echo
    echo "Readability.js is Mozilla's (https://github.com/mozilla/readability):"
    echo
    cat "$app/reader/LICENSE.md"
} > "$doc/copyright"
