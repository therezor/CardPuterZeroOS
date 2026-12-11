#!/usr/bin/env python3
"""Export bilingual catalogs, source text candidates and launcher metadata."""

import argparse
from collections import defaultdict
import csv
import importlib.util
from pathlib import Path
import re
import xml.etree.ElementTree as ET


SPEC = importlib.util.spec_from_file_location("check_i18n", Path(__file__).with_name("check-i18n.py"))
CHECK = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(CHECK)
ROOT = CHECK.ROOT
PLACEHOLDER = re.compile(r"(?<!\{)\{[^{}]*\}(?!\})")
TEXT = re.compile(r"[A-Za-z].*[A-Za-z]|[\u3400-\u9fff]", re.DOTALL)


def one_line(text):
    return text.replace("\n", r"\n").replace("\r", r"\r").replace("\t", r"\t")


def write_table(path, headings, rows):
    with path.open("w", encoding="utf-8-sig", newline="") as stream:
        writer = csv.writer(stream, delimiter="\t")
        writer.writerow(headings)
        writer.writerows(rows)


def source_index():
    index = defaultdict(set)
    paths = list((ROOT / "crates").glob("*/src/**/*.rs"))
    for native in ("native", "crates/gh0st-camera/camd", "crates/gh0st-media/mediad"):
        paths.extend(p for p in (ROOT / native).rglob("*") if p.suffix in {".cpp", ".h", ".hpp"})
    for path in sorted(paths):
        if (
            "tests" in path.parts
            or path.name in {"tests.rs", "testing.rs", "fake.rs", "playcheck.cpp", "bench.cpp"}
            or path.stem.endswith("_check")
        ):
            continue
        source = path.read_text(encoding="utf-8")
        source = re.split(r"#\[cfg\(test\)\]\s*mod\s+tests\s*\{", source, maxsplit=1)[0]
        for token in CHECK.tokens(source):
            word = CHECK.string(token)
            if word and TEXT.search(word):
                index[word].add(CHECK.location(path, source, token))
    return index


def fallback_english(section, key, territories):
    if section == "territory":
        return territories.get(key, "")
    if section == "city":
        return key.rsplit("/", 1)[-1].replace("_", " ")
    return key


def metadata_rows():
    desktop = list((ROOT / "packaging/applications").glob("*.desktop"))
    desktop.extend((ROOT / "os/packages").glob("**/applications/*.desktop"))
    for path in sorted(desktop):
        fields = dict(line.split("=", 1) for line in path.read_text().splitlines() if "=" in line)
        for key in ("Name", "Comment"):
            if key in fields:
                yield (path.relative_to(ROOT), key, fields[key], fields.get(f"{key}[zh_CN]", ""))
    xml_lang = "{http://www.w3.org/XML/1998/namespace}lang"
    for path in sorted((ROOT / "packaging/polkit").glob("*.policy")):
        for action in ET.parse(path).getroot().findall("action"):
            for key in ("description", "message"):
                values = {node.get(xml_lang, "en"): node.text for node in action.findall(key)}
                yield (path.relative_to(ROOT), f"{action.get('id')} / {key}",
                       values.get("en", ""), values.get("zh_CN", ""))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--iso3166", type=Path, default=Path("/usr/share/zoneinfo/iso3166.tab"))
    parser.add_argument("--recorder-source", type=Path)
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)

    issues = set()
    en, zh = [CHECK.read_pack(language, issues) for language in ("en", "zh-CN")]
    if issues:
        raise SystemExit("\n".join(sorted(issues)))
    places = {}
    if args.iso3166.is_file():
        places = dict(line.split("\t", 1) for line in args.iso3166.read_text().splitlines()
                      if line and not line.startswith("#") and "\t" in line)
        places["GB"] = "United Kingdom"
    index = source_index()
    forms = defaultdict(set)
    for literal, refs in index.items():
        if PLACEHOLDER.search(literal):
            forms[PLACEHOLDER.sub("{}", literal)].update(refs)

    rows = []
    for section in CHECK.SECTIONS:
        for key in sorted(en[section].keys() | zh[section].keys(), key=str.casefold):
            english = en[section].get(key, fallback_english(section, key, places))
            chinese = zh[section].get(key, "")
            refs = set(index.get(key, ()))
            if section == "ui" and PLACEHOLDER.search(key):
                refs.update(forms.get(PLACEHOLDER.sub("{}", key), ()))
            state = "共用名称" if english == chinese else "有中文译文" if chinese else "缺中文"
            rows.append((section, key, english, chinese, state, " ".join(sorted(refs))))
    write_table(args.output / "全部双语条目.tsv", ("类别", "索引", "英文", "简体中文", "语言包状态", "源码候选位置"),
                (tuple(one_line(value) for value in row) for row in rows))
    write_table(args.output / "源码文本索引.tsv", ("源码原文", "已有中文键", "全部位置"),
                ((one_line(word), one_line(zh["ui"].get(word, "")), " ".join(sorted(refs)))
                 for word, refs in sorted(index.items(), key=lambda item: item[0].casefold())))

    extra = list(metadata_rows())
    if args.recorder_source:
        pair = re.compile(r'localized\(\s*((?:"(?:[^"\\]|\\.)*"\s*)+)\s*,\s*("(?:[^"\\]|\\.)*")\)')
        for path in sorted((args.recorder_source / "src").rglob("*.cpp")):
            text = path.read_text(encoding="utf-8")
            for match in pair.finditer(text):
                english = "".join(CHECK.string(token) for token in CHECK.tokens(match[1]))
                chinese = CHECK.string(CHECK.tokens(match[2])[0])
                extra.append((f"Recorder/{path.relative_to(args.recorder_source)}",
                              text.count("\n", 0, match.start()) + 1,
                              one_line(english), one_line(chinese)))
    write_table(args.output / "启动项权限及录音机.tsv", ("文件", "字段或行号", "英文", "简体中文"), extra)
    print(f"Wrote {len(rows)} catalog entries, {len(index)} source literals and {len(extra)} metadata strings")


if __name__ == "__main__":
    main()
