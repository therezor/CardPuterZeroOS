#!/usr/bin/env python3
"""Check language packs, common UI call sites and packaged UI metadata."""

from collections import Counter
from pathlib import Path
import re
import sys
import xml.etree.ElementTree as ET

ROOT = Path(__file__).resolve().parents[1]
LOCALES = ROOT / "assets/locale"
SECTIONS = ("ui", "directory", "territory", "city", "app-name", "app-comment")
RUST = re.compile(
    r'(?P<comment>//[^\n]*|/\*.*?\*/)'
    r'|(?P<raw>\b(?:br|r)(?P<hashes>\#{0,20})"(?P<content>.*?)"(?P=hashes))'
    r'|(?P<string>"(?:\\.|[^"\\])*")'
    r"|(?:b)?'(?:\\.|[^'\\\n])'"
    r"|[A-Za-z_][A-Za-z_0-9]*|::|=>|[^\s]",
    re.DOTALL,
)
ESCAPE = re.compile(r'\\(?:u\{([a-fA-F0-9_]+)\}|x([a-fA-F0-9]{2})|(\n\s*)|(.))')
FIELDS = re.compile(r"(?<!\{)\{[A-Za-z_0-9]+\}")
LATIN_WORD = re.compile(r"[A-Za-z]{2,}")
HAN = re.compile(r"[\u3400-\u9fff]")
SHARED_TERMS = {
    "Gh0st OS", "Wi-Fi", "Bluetooth", "USB", "USB-A", "USB-C", "HDMI",
    "SSH", "DNS", "IPv4", "IPv6", "TCP", "HTTP", "HTTPS", "WebDAV",
    "SFTP", "SMB", "FTP", "Debian", "Linux", "NTP", "WPA2", "WPA3",
    "CPU", "GPU", "RAM", "SSID", "MAC", "ID", "IP", "DPI", "RTC",
    "Esc", "Enter", "Tab", "Fn", "Ctrl", "Shift", "Alt", "Space", "Bksp",
    "OK", "RGB", "UTF-8", "PNG", "JPEG", "GIF", "MP4", "H.264", "QR",
    "KB", "MB", "GB",
}

# Parameter positions for functions that look up their strings themselves.
TRANSLATED_CALLS = {
    "tr": (0,), "tr_arg": (0,), "tr_args": (0,),
    "yes": (0,), "no": (0,), "also": (0,), "placeholder": (0,),
    "ui.message": (1,), "ui.notice": (2, 3), "ui.progress": (0,),
    "ui.section": (0,), "ui.readout": (0,), "ui.push": (1,),
    "widgets::section": (3,), "widgets::readout": (3,), "widgets::card": (3,),
    "widgets::progress": (3,), "widgets::text_field": (6,),
    "Line::Readout": (0,), "Value::Off": (0,), "form.error": (1,),
    "Dialog::text": (0, 1), "Dialog::password": (0,), "Dialog::confirm": (0, 1),
    "Command::action": (1,), "Command::toggle": (1,), "Command::choice": (1, 2),
    "Chip::new": (1,), "cx.toast": (0,), "cx.toast_tone": (1,),
    "cx.busy": (0,), "self.toast": (0,), "self.show_toast": (0,),
    "c.group": (0,), "c.arrows": (1,), "chip": (2,), "mode": (0,), "hint": (0,), "disabled": (0,),
    "KeyHint::new": (1,), "widgets::field_note": (3,), "widgets::field_error": (3,),
    "self.show_level": (1,),
}

# These drawing functions may display document text, names or paths, so
# only flag direct prose literals. Variable values need a source review.
RAW_CALLS = {
    "widgets::text_in": (3,), "widgets::text_centre": (3,),
    "widgets::text_right": (4,), "widgets::readout": (4,), "ui.readout": (1,),
    "widgets::tag": (4,), "widgets::tag_w": (1,),
    "ui.heading": (0,), "ui.text": (0,), "cx.post": (1, 2), "cx.post_with": (1, 2),
    "ui.text_max": (0,), "ui.note": (0,), "ui.big": (0,),
    "Row::link": (0,), "Row::tag": (0, 1), "Row::text": (0,),
    "Row::info": (0, 1), "Row::choice": (0, 1), "Row::toggle": (0,),
    "Item::new": (1,), "Value::Text": (0,), "Value::TextChevron": (0,), "Value::Choice": (0,),
    "Row::pick": (0,),
    "Header::new": (0,),
}

# Some labels travel through a state model before reaching a drawing function.
# These sources contain both UI labels and machine values, so check their
# designated function or constructor rather than treating all strings as UI.
INDIRECT_CALLS = {
    "crates/gh0st-alarm/src/app.rs": {"error": (0,)},
    "crates/gh0st-keyboard/src/shortcuts.rs": {"k": (0,), "media": (0,)},
    "crates/gh0st-files/src/servers.rs": {"Err": (0,), "ok_or": (0,)},
    "crates/gh0st-files/src/app.rs": {"line": (0,), "error": (0,), "self.op": (1,), "value": (0,)},
    "crates/gh0st-desktop/src/app.rs": {"value": (0,)},
    "crates/gh0st-desktop/src/bar.rs": {"row": (0,)},
    "crates/gh0st-settings/src/model/net.rs": {"Err": (0,), "ok_or": (0,)},
    "crates/gh0st-settings/src/app.rs": {"fail": (1,), "self.reject": (1,), "said": (2,)},
    "crates/gh0st-shell/src/home.rs": {"chip": (1,)},
    "crates/gh0st-shell/src/run.rs": {"self.refuse_prompts": (0,), "esc": (0, 2)},
    "crates/gh0st-settings/src/setup/tour.rs": {"self.pass": (0,), "para": (1,)},
    "crates/gh0st-app/src/menu.rs": {"Entry::Head": (0,)},
    "crates/gh0st-store/src/app.rs": {"h.tag": (0,)},
    "crates/gh0st-update/src/packages.rs": {"note": (0,)},
}
RAW_INDIRECT = {
    ("crates/gh0st-files/src/app.rs", "line"),
    ("crates/gh0st-files/src/app.rs", "value"),
    ("crates/gh0st-desktop/src/app.rs", "value"),
    ("crates/gh0st-desktop/src/bar.rs", "row"),
    ("crates/gh0st-shell/src/run.rs", "esc"),
    ("crates/gh0st-store/src/app.rs", "tag"),
    ("crates/gh0st-update/src/packages.rs", "note"),
}
STATE_LABEL_FUNCTIONS = {
    "crates/gh0st-settings/src/app.rs": {"busy_label", "bt_sync"},
    "crates/gh0st-settings/src/model/pages.rs": {"wallpaper_label"},
    "crates/gh0st-files/src/pick.rs": {"verb"},
    "crates/gh0st-media/src/files.rs": {"word"},
    "crates/gh0st-store/src/app.rs": {"busy_label"},
    "crates/gh0st-term/src/app.rs": {"name"},
    "crates/gh0st-text/src/app.rs": {"word"},
    "crates/gh0st-core/src/hotspot.rs": {"name_problem", "password_problem"},
    "crates/gh0st-core/src/i18n.rs": {"errno_message"},
}
TEXT_FIELDS = {
    "AppItem": {"label", "note"},
    "CardView": {"label", "note"},
    "Hint": {"label"},
    "Message": {"text", "note"},
    "Notice": {"title", "body"},
}
EXTRA_TEXT_FIELDS = {
    "crates/gh0st-core/src/handlers.rs": {"Category": {"label"}},
    "crates/gh0st-media/src/files.rs": {"Place": {"name"}},
    "crates/gh0st-desktop/src/menu.rs": {"Entry": {"label"}},
    "crates/gh0st-files/src/app.rs": {"Transfer": {"verb"}},
    "crates/gh0st-shell/src/run.rs": {"StripKey": {"before", "after"}},
    "crates/gh0st-ui/src/widgets.rs": {"Chip": {"word"}},
    "crates/gh0st-shell/src/power.rs": {"Chip": {"word"}},
}
RAW_STRUCTS = {"AppItem", "CardView", "Notice", "StripKey"}


def string(token):
    if token.group("raw") is not None:
        return token.group("content")
    text = token.group("string")
    if text is None:
        return None

    def replace(match):
        unicode, byte, continuation, letter = match.groups()
        if unicode or byte:
            return chr(int((unicode or byte).replace("_", ""), 16))
        if continuation:
            return ""
        return {"n": "\n", "r": "\r", "t": "\t", "0": "\0"}.get(letter, letter)

    return ESCAPE.sub(replace, text[1:-1])


def tokens(source):
    return [match for match in RUST.finditer(source) if match.group("comment") is None]


def elements(parts, start):
    """Split the call or struct contents on commas outside nested brackets."""
    depth = 0
    first = start + 1
    for index in range(first, len(parts)):
        word = parts[index].group()
        if word in ("(", "[", "{"):
            depth += 1
        elif word in (")", "]", "}"):
            if depth == 0:
                if index > first:
                    yield parts[first:index]
                return
            depth -= 1
        elif word == "," and depth == 0:
            yield parts[first:index]
            first = index + 1


def call_name(parts, index):
    word = parts[index].group()
    if index >= 2 and parts[index - 1].group() in (".", "::"):
        return "".join(part.group() for part in parts[index - 2:index + 1]), word
    return word, word


def argument_copy(parts):
    """Yield direct labels and literal results of branches in UI arguments."""
    if not parts:
        return
    if parts[0].group() == "&":
        parts = parts[1:]
    words = [part.group() for part in parts]
    if words and words[0] == "[":
        for item in elements(parts, 0):
            yield from argument_copy(item)
    elif len(parts) == 1 or words[1:] in ([".", "into", "(", ")"], [".", "to_string", "(", ")"]):
        yield parts[0], False
    elif words[:3] == ["format", "!", "("] and len(parts) > 3:
        yield parts[3], True
    elif words and words[0] in {"match", "if"}:
        for index, part in enumerate(parts[1:-1], 1):
            following = words[index + 1:index + 5]
            if words[index - 1] in {"=>", "{"} and (
                following[0] in {"}", ","}
                or following in ([".", "into", "(", ")"], [".", "to_string", "(", ")"])
            ):
                yield part, False


def location(path, source, token):
    line = source.count("\n", 0, token.start()) + 1
    return f"{path.relative_to(ROOT)}:{line}"


def copy_check(path, source, token, catalog, issues, raw=False, formatted=False):
    text = string(token)
    if text is None or text in SHARED_TERMS:
        return
    if formatted and re.fullmatch(r"\{[A-Za-z_0-9]+\}\.[A-Za-z0-9]+", text):
        return  # A filename suggested with an extension.
    prose = re.sub(r"\{[^{}]*\}", "", text) if formatted else text
    if prose.strip() in SHARED_TERMS or not LATIN_WORD.search(prose):
        return
    where = location(path, source, token)
    if raw or formatted:
        issues.add(f"{where}: translate before drawing {text!r}")
    elif text not in catalog:
        issues.add(f"{where}: missing Chinese for {text!r}")


def check_rust(path, catalog, issues):
    source = path.read_text(encoding="utf-8")
    # Most library test modules are at the end and use deliberately
    # artificial names, data and strings.
    production = re.split(r"#\[cfg\(test\)\]\s*mod\s+tests\s*\{", source, maxsplit=1)[0]
    parts = tokens(production)
    relative = path.relative_to(ROOT).as_posix()
    indirect = INDIRECT_CALLS.get(relative, {})
    state_labels = STATE_LABEL_FUNCTIONS.get(relative, ())
    text_fields = TEXT_FIELDS | EXTRA_TEXT_FIELDS.get(relative, {})
    for index, token in enumerate(parts[:-1]):
        word = token.group()
        following = parts[index + 1].group()
        if word == "fn" and following in {"about", "title", "context"}:
            block = next(
                (i for i in range(index + 2, len(parts)) if parts[i].group() in {"{", ";"}),
                None,
            )
            if block is not None and parts[block].group() == "{":
                segment = next(iter(elements(parts, block)), ())
                for label, formatted in argument_copy(segment):
                    copy_check(
                        path, source, label, catalog, issues,
                        raw=following in {"title", "context"}, formatted=formatted,
                    )
        if word == "fn" and following in {"context", "status"}:
            block = next(i for i in range(index + 2, len(parts)) if parts[i].group() in {"{", ";"})
            if parts[block].group() == "{":
                for segment in elements(parts, block):
                    for i, (a, b) in enumerate(zip(segment, segment[1:])):
                        if a.group() != "Some" or b.group() != "(":
                            continue
                        first = next(iter(elements(segment, i + 1)), ())
                        if first and first[0].group() == "(":
                            first = next(iter(elements(first, 0)), ())
                        for label, formatted in argument_copy(first):
                            copy_check(path, source, label, catalog, issues, raw=True, formatted=formatted)
        if word == "const" and (following == "ABOUT" or following.endswith("_ABOUT")):
            value = index + 2
            while value < len(parts) and parts[value].group() not in {"=", ";"}:
                value += 1
            if value + 1 < len(parts) and parts[value].group() == "=":
                copy_check(path, source, parts[value + 1], catalog, issues)
        if word == "fn" and following in state_labels:
            block = next(i for i in range(index + 2, len(parts)) if parts[i].group() == "{")
            for segment in elements(parts, block):
                for before, previous, label in zip(segment, segment[1:], segment[2:]):
                    if previous.group() == "=>" or (
                        before.group() in ("Some", "return") and previous.group() == "("
                    ):
                        copy_check(path, source, label, catalog, issues)
        if following == "(":
            full, short = call_name(parts, index)
            raw = RAW_CALLS.get(full, ())
            slots = indirect.get(full, indirect.get(short, ()))
            if (relative, short) in RAW_INDIRECT:
                raw += slots
                slots = ()
            translated = TRANSLATED_CALLS.get(full, TRANSLATED_CALLS.get(short, ())) + slots
            if raw or translated:
                for slot, section in enumerate(elements(parts, index + 1)):
                    if slot in raw or slot in translated:
                        for label, formatted in argument_copy(section):
                            copy_check(path, source, label, catalog, issues, slot in raw, formatted)
        if following == "{" and word in text_fields:
            names = text_fields[word]
            for field in elements(parts, index + 1):
                if len(field) > 2 and field[0].group() in names and field[1].group() == ":":
                    for label, formatted in argument_copy(field[2:]):
                        copy_check(path, source, label, catalog, issues, word in RAW_STRUCTS, formatted)


def pack_field(field):
    if not field or any(ord(c) < 32 or 127 <= ord(c) <= 159 for c in field):
        raise ValueError("empty field or unescaped control character")
    escapes = {"n": "\n", "r": "\r", "t": "\t", "\\": "\\"}
    if re.search(r"\\(?:[^nrt\\]|$)", re.sub(r"\\\\", "", field)):
        raise ValueError("invalid escape")
    return re.sub(r"\\(.)", lambda match: escapes[match[1]], field)


def read_pack(language, issues):
    path = LOCALES / f"{language}.tsv"
    rows = path.read_text(encoding="utf-8").split("\n")
    where = path.relative_to(ROOT)
    sections = {name: {} for name in SECTIONS}
    if rows[0] != f"# Gh0st locale 1 {language}":
        issues.add(f"{where}: wrong version or language")
    for number, row in enumerate(rows[1:], start=2):
        if not row or row.startswith("#"):
            continue
        try:
            section, key, value = row.split("\t")
            if section not in sections:
                raise ValueError(f"unknown section {section!r}")
            key, value = pack_field(key), pack_field(value)
        except ValueError as error:
            issues.add(f"{where}:{number}: {error}")
            continue
        catalog = sections[section]
        if key in catalog:
            issues.add(f"{where}:{number}: duplicate translation of {key!r}")
        if section == "ui" and Counter(FIELDS.findall(key)) != Counter(FIELDS.findall(value)):
            issues.add(f"{where}:{number}: different placeholders in {key!r}")
        catalog[key] = value
    return sections


def check_metadata(packs, issues):
    for path in sorted((ROOT / "packaging/applications").glob("*.desktop")):
        fields = dict(line.split("=", 1) for line in path.read_text(encoding="utf-8").splitlines()
                      if "=" in line and not line.startswith("#"))
        for name in ("Name", "Comment"):
            if not fields.get(name):
                continue
            if not HAN.search(fields.get(f"{name}[zh_CN]", "")):
                issues.add(f"{path.relative_to(ROOT)}: missing Simplified Chinese {name}")
            for lang, pack in packs.items():
                if path.name not in pack[f"app-{name.lower()}"]:
                    issues.add(f"{path.relative_to(ROOT)}: {lang} pack missing {name}")
    language = "{http://www.w3.org/XML/1998/namespace}lang"
    for path in sorted((ROOT / "packaging/polkit").glob("*.policy")):
        for action in ET.parse(path).getroot().findall("action"):
            for name in ("description", "message"):
                if not any(child.get(language) == "zh_CN" and HAN.search(child.text or "")
                           for child in action.findall(name)):
                    issues.add(f"{path.relative_to(ROOT)}: missing Simplified Chinese {name}")


def check_territory_pinyin(territories, issues):
    path = LOCALES / "territory-pinyin.tsv"
    expected = {code for code in territories if re.fullmatch(r"[A-Z]{2}", code)}
    actual = set()
    for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        if not line or line.startswith("#"):
            continue
        match = re.fullmatch(r"([A-Z]{2})\t[a-z]+(?: [a-z]+)*", line)
        where = f"{path.relative_to(ROOT)}:{number}"
        if not match:
            issues.add(f"{where}: expected a territory code and spaced Pinyin syllables")
            continue
        code = match[1]
        if code in actual or code not in expected:
            issues.add(f"{where}: duplicate or unknown territory {code}")
        actual.add(code)
    for code in expected - actual:
        issues.add(f"{path.relative_to(ROOT)}: missing Pinyin for {code}")


def main():
    issues = set()
    packs = {language: read_pack(language, issues) for language in ("en", "zh-CN")}
    for section in ("ui", "directory", "app-name", "app-comment"):
        en, zh = packs["en"][section], packs["zh-CN"][section]
        for language, missing in (("en", zh.keys() - en.keys()), ("zh-CN", en.keys() - zh.keys())):
            for key in missing:
                issues.add(f"{language}.tsv: {section} missing {key!r}")
    catalog = packs["zh-CN"]["ui"]
    paths = sorted(path for path in (ROOT / "crates").glob("*/src/**/*.rs")
                   if path.name != "testing.rs")
    for path in paths:
        check_rust(path, catalog, issues)
    check_metadata(packs, issues)
    check_territory_pinyin(packs["zh-CN"]["territory"], issues)
    for issue in sorted(issues):
        print(issue)
    print(f"Checked {len(catalog)} catalog entries and {len(paths)} Rust source files")
    return bool(issues)


if __name__ == "__main__":
    sys.exit(main())
