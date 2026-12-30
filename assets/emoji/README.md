# Emoji pictures

`twemoji.pack` holds the 4008 emoji of
[Twemoji](https://github.com/jdecked/twemoji), commit
`b6b55fef1e8636b540a6d016a4729ca8cdf2e60b`, as the 72x72 PNGs it publishes.
Flags, skin tones and joined emoji are in it, each a picture of its own.
`crates/gh0st-ui/src/emoji.rs` maps the file and scales a picture when it
first shows. The `gh0st-emoji` package installs it.

All numbers are little-endian `u32`:

1. `GH0STEMJ`, then how many emoji.
2. A row for each, sorted by key: the key's offset and length, then the
   PNG's. Offsets are from the start of the file.
3. The keys: the emoji in UTF-8, without U+FE0F.
4. The PNGs.

Apps carry the reader, so a new layout needs a new first word and a new
file name.

The pictures are CC BY 4.0, `Twemoji-LICENSE-GRAPHICS.txt`.

To make it again from a Twemoji checkout:

```sh
python3 scripts/build-emoji-pack.py path/to/twemoji/assets/72x72 assets/emoji/twemoji.pack
```
