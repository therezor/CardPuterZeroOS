# Color emoji pack

`twemoji.pack` holds 1427 single-codepoint emoji pictures from
[Twemoji](https://github.com/jdecked/twemoji), commit
`b6b55fef1e8636b540a6d016a4729ca8cdf2e60b`, as 72x72 PNGs packed into one
file. gh0st-ui scales each picture when drawing it.

Format: the 8 bytes `GH0STEMJ`, a little-endian `u32` count, then for each
entry sorted by codepoint a little-endian `u32` codepoint, `u32` file offset
and `u32` length, followed by the PNG bytes. Offsets are from the start of
the file.

The pictures are licensed CC-BY 4.0, see `Twemoji-LICENSE-GRAPHICS.txt`;
Twemoji's code is MIT, see `Twemoji-LICENSE.txt`.

Regenerate from a Twemoji checkout with Python 3:

```sh
python3 scripts/build-emoji-pack.py path/to/twemoji/assets/72x72 assets/emoji/twemoji.pack
```
