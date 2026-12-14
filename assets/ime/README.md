# Simplified Chinese pinyin data

The table is derived from [Rime's pinyin_simp dictionary](https://github.com/rime/rime-pinyin-simp/tree/0c6861ef7420ee780270ca6d993d18d4101049d0), which derives from Android PinyinIME. The upstream authors and Apache-2.0 license accompany the data.

The build joins the syllables for full-pinyin lookup, takes common CJK words and characters, and keeps up to 40 entries per spelling in upstream frequency order.

`pinyin-initials.tsv` uses the first letter of each original syllable for two- to four-syllable words retained in the full table. Each abbreviation keeps up to 12 candidates, ordered by upstream frequency and then by Unicode code point. Full Pinyin can combine several of those entries for longer sequences of initials.

`pinyin-completions.tsv` suggests up to 10 words while the last syllable is still being typed, starting with three letters of input. It uses the same frequency order and skips keys already handled by exact spellings or abbreviations.

`pinyin-ranking.tsv` stores a logarithmic word frequency and, where the source
lists a phrase made of two known words, up to eight ranked continuations.
The sentence decoder and the next-word list share this offline data.

Rebuild the three generated tables with `python3 assets/ime/generate-lookups.py /path/to/pinyin_simp.dict.yaml` using the same pinned source.

The optional [Flypy](https://flypy.cc/) double-pinyin layout uses the full table and the same candidate controls.
