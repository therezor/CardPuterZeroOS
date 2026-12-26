#!/usr/bin/env python3
"""Packs Twemoji 72x72 PNGs into the color emoji pack for gh0st-ui.

The PNGs are kept as Twemoji published them. gh0st-ui scales each one to
the font size with an alpha-weighted box filter when it draws it."""
import os
import struct
import sys


def main():
    src, out = sys.argv[1], sys.argv[2]
    files = sorted(
        (int(f[:-4], 16), f)
        for f in os.listdir(src)
        if f.endswith(".png") and "-" not in f[:-4]
    )
    blobs = [(cp, open(os.path.join(src, f), "rb").read()) for cp, f in files]
    offset = 12 + len(blobs) * 12
    table, data = bytearray(), bytearray()
    for cp, blob in blobs:
        table += struct.pack("<III", cp, offset, len(blob))
        data += blob
        offset += len(blob)
    with open(out, "wb") as fh:
        fh.write(b"GH0STEMJ")
        fh.write(struct.pack("<I", len(blobs)))
        fh.write(table)
        fh.write(data)
    print(f"wrote {out}: {len(blobs)} emoji, {os.path.getsize(out)} bytes")


if __name__ == "__main__":
    main()
