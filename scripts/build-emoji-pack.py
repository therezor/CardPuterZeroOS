#!/usr/bin/env python3
"""Packs Twemoji's 72x72 PNGs into assets/emoji/twemoji.pack, as published.

    build-emoji-pack.py path/to/twemoji/assets/72x72 assets/emoji/twemoji.pack

The format is in assets/emoji/README.md."""
import os
import struct
import sys

PRESENTATION = 0xFE0F
# Twemoji's one picture outside Unicode's list, in the private use area.
SKIP = {"e50a"}


def main():
    src, out = sys.argv[1], sys.argv[2]
    pictures = {}
    for name in os.listdir(src):
        stem, ext = os.path.splitext(name)
        if ext != ".png" or stem in SKIP:
            continue
        cps = [int(cp, 16) for cp in stem.split("-")]
        key = "".join(chr(cp) for cp in cps if cp != PRESENTATION).encode()
        with open(os.path.join(src, name), "rb") as f:
            png = f.read()
        if struct.unpack(">II", png[16:24]) != (72, 72):
            sys.exit(f"{name} is not 72x72")
        if key in pictures:
            sys.exit(f"{name}: two pictures for one emoji")
        pictures[key] = png
    keys = sorted(pictures)
    at = 12 + 16 * len(keys)
    pngs_at = at + sum(map(len, keys))
    table = bytearray()
    for key in keys:
        table += struct.pack("<IIII", at, len(key), pngs_at, len(pictures[key]))
        at += len(key)
        pngs_at += len(pictures[key])
    with open(out, "wb") as f:
        f.write(b"GH0STEMJ" + struct.pack("<I", len(keys)))
        f.write(table)
        f.write(b"".join(keys))
        f.write(b"".join(pictures[key] for key in keys))
    print(f"{out}: {len(keys)} emoji, {os.path.getsize(out)} bytes")


if __name__ == "__main__":
    main()
