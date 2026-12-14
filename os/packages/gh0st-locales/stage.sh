#!/bin/bash
set -euo pipefail
install -D -m 644 -t "$1/usr/share/gh0st/locale" \
    "$SRC/assets/locale/en.tsv" "$SRC/assets/locale/zh-CN.tsv" \
    "$SRC/assets/locale/territory-pinyin.tsv" \
    "$SRC/assets/locale/CLDR-LICENSE.txt"
install -D -m 644 -t "$1/usr/share/gh0st/ime" \
    "$SRC/assets/ime/pinyin.tsv" "$SRC/assets/ime/pinyin-initials.tsv" \
    "$SRC/assets/ime/pinyin-completions.tsv" "$SRC/assets/ime/pinyin-ranking.tsv"
install -D -m 644 -t "$1/usr/share/doc/gh0st-locales/ime" \
    "$SRC/assets/ime/AUTHORS" "$SRC/assets/ime/LICENSE" "$SRC/assets/ime/README.md"
install -D -m 644 -t "$1/usr/share/fonts/truetype/gh0st" \
    "$SRC/assets/fonts/ZLabsPixel_12px_M_CN.ttf" "$SRC/assets/fonts/ZLabsRoundPix_16px_MS_CN.ttf"
install -D -m 644 -t "$1/usr/share/doc/gh0st-locales/fonts" \
    "$SRC/assets/fonts/ZLabsPixel-12-OFL.txt" "$SRC/assets/fonts/ZLabsRoundPix-16-OFL.txt" \
    "$SRC/assets/fonts/NotoSansSC-OFL.txt"
install -D -m 644 "$SRC/assets/fonts/NotoSansSC-Regular.otf" \
    "$1/usr/share/fonts/opentype/gh0st/NotoSansSC-Regular.otf"
