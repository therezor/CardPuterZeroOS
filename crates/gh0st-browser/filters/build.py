#!/usr/bin/env python3
"""Turns EasyList's and EasyPrivacy's server lists into the one file
webd/block.c looks requests up in:

    build.py LIST... -o hosts.bin

A rule taken is a whole server (`||host^`) or a place on one
(`||host/path/`), and an `@@` exception to such a rule on named sites. What
needs a pattern, a page's own elements or a kind of request is left out.

The file: "GH0STB1\\0", how many rules and how many exceptions (u32 each),
then the sorted FNV-1a hashes of both (u64). A rule's lowest bit says it is
for other sites' pages alone. An exception's hash is of `site>rule`.
Everything is little-endian.
"""
import argparse
import re
import struct

HOST = r"[a-z0-9_-]+(?:\.[a-z0-9_-]+)+"
RULE = re.compile(rf"(@@)?\|\|({HOST})(\^|/[^*^|$]*\^?)?(?:\$(.*))?")
# Options that only narrow a rule to kinds of request: taken as all kinds.
KINDS = {"script", "image", "stylesheet", "xmlhttprequest", "subdocument", "ping", "media", "font", "other",
         "websocket", "webrtc", "object", "object-subrequest", "document"}


def fnv(s):
    h = 0xCBF29CE484222325
    for b in s.encode():
        h = (h ^ b) * 0x100000001B3 & 0xFFFFFFFFFFFFFFFF
    return h


def place(host, path):
    """The rule's key, or None for a path that stops inside a name."""
    if not path or path in ("^", "/"):
        return host
    whole = path.endswith(("/", "^"))
    path = path.rstrip("^").rstrip("/")
    if "?" in path or not (whole or "." in path.rsplit("/", 1)[1]):
        return None
    return host + path


def read(files):
    rules, allowed = {}, set()
    for name in files:
        with open(name, encoding="utf-8") as f:
            for line in f:
                m = RULE.fullmatch(line.strip().lower())
                if not m:
                    continue
                but, host, path, options = m.groups()
                key = place(host, path)
                if key is None:
                    continue
                third, sites, ok = False, [], True
                for o in (options or "").split(","):
                    if o in ("third-party", "3p"):
                        third = True
                    elif o.startswith("domain="):
                        sites = o[7:].split("|")
                    elif o and o.lstrip("~") not in KINDS:
                        ok = False
                if but:
                    if ok and sites:
                        allowed.update(f"{s}>{key}" for s in sites if not s.startswith("~"))
                    elif ok:
                        allowed.add(f">{key}")
                elif ok:
                    named = [s for s in sites if not s.startswith("~")]
                    if named:
                        continue
                    allowed.update(f"{s[1:]}>{key}" for s in sites)
                    rules[key] = rules.get(key, True) and third
    return rules, allowed


def pack(rules, allowed):
    blocks = sorted(fnv(k) & ~1 | t for k, t in rules.items())
    excepts = sorted(fnv(k) for k in allowed)
    return struct.pack("<8sII", b"GH0STB1", len(blocks), len(excepts)) + struct.pack(
        f"<{len(blocks) + len(excepts)}Q", *blocks, *excepts)


def main():
    p = argparse.ArgumentParser()
    p.add_argument("lists", nargs="+")
    p.add_argument("-o", required=True)
    a = p.parse_args()
    rules, allowed = read(a.lists)
    if len(a.lists) > 1 and len(rules) < 10000:
        raise SystemExit(f"only {len(rules)} rules: have the lists changed their form?")
    with open(a.o, "wb") as f:
        f.write(pack(rules, allowed))
    print(f"{len(rules)} rules, {len(allowed)} exceptions")


if __name__ == "__main__":
    main()
