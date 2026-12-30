#!/bin/bash
# The build .github/workflows/webkit.yml made and a release holds, pinned
# in lock.json under "sources", without what only a compiler or a
# developer reads.
set -euo pipefail
dest=$1
url=$(jq -r '.sources[] | select(.name == "gh0st-webkit") | .files[0].url' "$LOCK")
tar -C "$dest" -xJf "$CACHE/sources/$(basename "$url")"
w=$dest/usr/lib/gh0st-webkit
rm -r "$w/include" "$w/share" "$w/lib/pkgconfig" "$w/lib/libWPEWebKit-2.0.so"
install -D -m 644 "$OS/webkit/copyright" "$dest/usr/share/doc/gh0st-webkit/copyright"
