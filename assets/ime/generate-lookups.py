#!/usr/bin/env python3
"""Build the Pinyin lookup and ranking tables from the pinned Rime dictionary."""

import sys
from collections import defaultdict
from pathlib import Path


def write_table(path: Path, rows: dict[str, dict[str, int]], limit: int) -> None:
    with path.open("w", encoding="utf-8", newline="\n") as table:
        for code, group in sorted(rows.items()):
            words = sorted(group, key=lambda word: (-group[word], word))[:limit]
            table.write("\t".join((code, *words)) + "\n")


def write_ranking(path: Path, weights: dict[str, int]) -> None:
    # A recorded multi-character phrase can be evidence for each pair of
    # known words that forms it. Store the most frequent continuations.
    next_words = defaultdict(dict)
    for phrase, weight in weights.items():
        for cut in range(1, len(phrase)):
            left, right = phrase[:cut], phrase[cut:]
            if left in weights and right in weights:
                next_words[left][right] = weight
    with path.open("w", encoding="utf-8", newline="\n") as table:
        for word, weight in sorted(weights.items()):
            group = next_words.get(word, {})
            best = sorted(group, key=lambda next_word: (-group[next_word], next_word))[:8]
            fields = [word, str(weight.bit_length())]
            for next_word in best:
                fields.extend((next_word, str(group[next_word].bit_length())))
            table.write("\t".join(fields) + "\n")


def main(upstream: Path) -> None:
    base = Path(__file__).parent
    full_pinyin = {}
    for line in (base / "pinyin.tsv").read_text(encoding="utf-8").splitlines():
        code, *words = line.split("\t")
        full_pinyin[code] = set(words)

    initials = defaultdict(dict)
    completions = defaultdict(dict)
    weights = {}
    for line in upstream.read_text(encoding="utf-8").splitlines():
        fields = line.split("\t")
        if len(fields) != 3:
            continue
        word, reading, weight = fields
        syllables = reading.split()
        if not syllables or not weight.isdecimal():
            continue
        code = "".join(syllables)
        if word not in full_pinyin.get(code, ()):
            continue
        score = int(weight)
        weights[word] = max(score, weights.get(word, 0))
        if 2 <= len(syllables) <= 4:
            abbreviation = "".join(syllable[0] for syllable in syllables)
            if abbreviation.isascii() and abbreviation.isalpha() and abbreviation.islower():
                group = initials[abbreviation]
                group[word] = max(score, group.get(word, 0))

        # Complete a syllable the user has started. Wait until the next
        # syllable starts before suggesting words that need another one.
        last_start = len(code) - len(syllables[-1])
        for end in range(max(3, last_start + 1), len(code)):
            prefix = code[:end]
            if prefix not in full_pinyin:
                group = completions[prefix]
                group[word] = max(score, group.get(word, 0))

    for abbreviation in initials:
        completions.pop(abbreviation, None)
    write_table(base / "pinyin-initials.tsv", initials, 12)
    write_table(base / "pinyin-completions.tsv", completions, 10)
    write_ranking(base / "pinyin-ranking.tsv", weights)


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("usage: python3 generate-lookups.py path/to/pinyin_simp.dict.yaml")
    main(Path(sys.argv[1]))
