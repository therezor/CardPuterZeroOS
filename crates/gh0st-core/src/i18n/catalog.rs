use super::Language;
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;
use std::sync::OnceLock;

const DIRECTORY: &str = "/usr/share/gh0st/locale";
const MAX_BYTES: usize = 512 * 1024;

#[derive(Clone, Copy)]
pub(super) enum Section {
    Ui,
    Directory,
    Territory,
    City,
    AppName,
    AppComment,
}

impl Section {
    fn of(word: &str) -> Option<Self> {
        Some(match word {
            "ui" => Self::Ui,
            "directory" => Self::Directory,
            "territory" => Self::Territory,
            "city" => Self::City,
            "app-name" => Self::AppName,
            "app-comment" => Self::AppComment,
            _ => return None,
        })
    }
}

type Entries = HashMap<Box<str>, Box<str>>;

#[derive(Default)]
struct Pack {
    sections: [Entries; 6],
}

impl Pack {
    fn read(path: &Path, language: Language) -> io::Result<Self> {
        let mut bytes = Vec::new();
        File::open(path)?
            .take((MAX_BYTES + 1) as u64)
            .read_to_end(&mut bytes)?;
        if bytes.len() > MAX_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "language pack too large",
            ));
        }
        let text = std::str::from_utf8(&bytes).map_err(io::Error::other)?;
        Self::parse(text, language)
            .map_err(|reason| io::Error::new(io::ErrorKind::InvalidData, reason))
    }

    fn parse(text: &str, language: Language) -> Result<Self, &'static str> {
        let mut lines = text.lines();
        if lines
            .next()
            .and_then(|line| line.strip_prefix("# Gh0st locale 1 "))
            != Some(language.code())
        {
            return Err("wrong version or language");
        }
        let mut pack = Self::default();
        for line in lines.filter(|line| !line.is_empty() && !line.starts_with('#')) {
            let mut fields = line.split('\t');
            let (Some(section), Some(key), Some(value), None) =
                (fields.next(), fields.next(), fields.next(), fields.next())
            else {
                return Err("expected a section, key and translation");
            };
            let section = Section::of(section).ok_or("unknown section")?;
            let key = unescape(key)?;
            let value = unescape(value)?;
            if pack.sections[section as usize].insert(key, value).is_some() {
                return Err("duplicate key");
            }
        }
        if pack.sections[Section::Ui as usize].is_empty() {
            return Err("missing interface messages");
        }
        // The English keys are also the final fallback. Keep only overrides.
        let messages = &mut pack.sections[Section::Ui as usize];
        messages.retain(|key, value| key != value);
        messages.shrink_to_fit();
        Ok(pack)
    }
}

fn unescape(field: &str) -> Result<Box<str>, &'static str> {
    if field.is_empty() || field.chars().any(char::is_control) {
        return Err("empty field or unescaped control character");
    }
    if !field.contains('\\') {
        return Ok(field.into());
    }
    let mut decoded = String::with_capacity(field.len());
    let mut chars = field.chars();
    while let Some(c) = chars.next() {
        decoded.push(match c {
            '\\' => match chars.next() {
                Some('\\') => '\\',
                Some('n') => '\n',
                Some('r') => '\r',
                Some('t') => '\t',
                _ => return Err("invalid escape"),
            },
            c => c,
        });
    }
    Ok(decoded.into_boxed_str())
}

fn load(language: Language) -> Pack {
    let name = match language {
        Language::English => "en.tsv",
        Language::SimplifiedChinese => "zh-CN.tsv",
    };
    // Source builds can run in CI and in the simulator before installing a package.
    #[cfg(debug_assertions)]
    {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/locale");
        if let Ok(pack) = Pack::read(&source.join(name), language) {
            return pack;
        }
    }
    let path = Path::new(DIRECTORY).join(name);
    Pack::read(&path, language).unwrap_or_else(|error| {
        eprintln!("gh0st: {}: {error}", path.display());
        Pack::default()
    })
}

pub(super) fn lookup(language: Language, section: Section, key: &str) -> Option<&'static str> {
    static EN: OnceLock<Pack> = OnceLock::new();
    static ZH_CN: OnceLock<Pack> = OnceLock::new();
    let slot = match language {
        Language::English => &EN,
        Language::SimplifiedChinese => &ZH_CN,
    };
    slot.get_or_init(|| load(language)).sections[section as usize]
        .get(key)
        .map(Box::as_ref)
}

pub(super) fn text(language: Language, section: Section, key: &str) -> Option<&'static str> {
    lookup(language, section, key).or_else(|| {
        if language == Language::English {
            None
        } else {
            lookup(Language::English, section, key)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_decode_multiline_messages_and_require_the_expected_header() {
        let en = "# Gh0st locale 1 en\nui\tStart\\nnow\tGo\\nnow\n";
        let pack = Pack::parse(en, Language::English).unwrap();
        assert_eq!(
            pack.sections[Section::Ui as usize]["Start\nnow"].as_ref(),
            "Go\nnow"
        );
        assert!(Pack::parse(en, Language::SimplifiedChinese).is_err());
        assert!(Pack::parse(&format!("{en}ui\tStart\\nnow\tAgain\n"), Language::English).is_err());
        assert!(Pack::parse(&format!("{en}ui\tBad\tBad\\q\n"), Language::English).is_err());
        assert!(Pack::parse("# Gh0st locale 1 en\n", Language::English).is_err());
    }
}
