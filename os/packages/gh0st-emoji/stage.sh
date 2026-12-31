#!/bin/bash
set -euo pipefail
dest=$1
install -D -m 644 "$SRC/assets/emoji/twemoji.pack" "$dest/usr/share/gh0st/emoji/twemoji.pack"
# The image keeps only copyright files under /usr/share/doc.
doc=$dest/usr/share/doc/gh0st-emoji
install -d "$doc"
{
    cat <<'END'
/usr/share/gh0st/emoji/twemoji.pack holds the pictures of Twemoji, unchanged:
https://github.com/jdecked/twemoji
Copyright Twitter, Inc and other contributors. Licensed under CC BY 4.0:

END
    cat "$SRC/assets/emoji/Twemoji-LICENSE-GRAPHICS.txt"
} > "$doc/copyright"
