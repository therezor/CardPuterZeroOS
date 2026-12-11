use std::collections::HashMap;
use std::fs;
use std::sync::OnceLock;

const FILE: &str = "territory-pinyin.tsv";

/// A territory's full Pinyin without spaces, and the first letter of each
/// syllable. Read once, when the country picker first searches in Latin text.
pub fn territory_pinyin(code: &str) -> Option<(&'static str, &'static str)> {
    static INDEX: OnceLock<HashMap<String, (String, String)>> = OnceLock::new();
    INDEX
        .get_or_init(load)
        .get(code)
        .map(|(full, initials)| (full.as_str(), initials.as_str()))
}

fn load() -> HashMap<String, (String, String)> {
    #[cfg(debug_assertions)]
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/locale");
    #[cfg(debug_assertions)]
    if let Ok(text) = fs::read_to_string(source.join(FILE)) {
        return parse(&text);
    }
    let path = std::path::Path::new("/usr/share/gh0st/locale").join(FILE);
    fs::read_to_string(path).map_or_else(|_| HashMap::new(), |text| parse(&text))
}

fn parse(text: &str) -> HashMap<String, (String, String)> {
    text.lines()
        .filter_map(|line| {
            let (code, spelling) = line.split_once('\t')?;
            if code.len() != 2 || !code.bytes().all(|byte| byte.is_ascii_uppercase()) {
                return None;
            }
            let mut full = String::new();
            let mut initials = String::new();
            for syllable in spelling.split_ascii_whitespace() {
                if !syllable.bytes().all(|byte| byte.is_ascii_lowercase()) {
                    return None;
                }
                initials.push(char::from(syllable.as_bytes()[0]));
                full.push_str(syllable);
            }
            (!full.is_empty()).then(|| (code.to_owned(), (full, initials)))
        })
        .collect()
}
