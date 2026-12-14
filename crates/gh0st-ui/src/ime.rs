mod history;
mod ranking;
mod sentence;
mod typo;

use crate::{Canvas, Rect, Theme, widgets};
use gh0st_core::config::{Config, key};
use gh0st_core::i18n::tr;
use gh0st_core::keys::{Key, Nav, State, code};
use std::ops::Range;
use std::path::Path;
use std::sync::OnceLock;

const PER_PAGE: usize = 5;
const DICTIONARY: &str = "/usr/share/gh0st/ime/pinyin.tsv";
const INITIALS: &str = "pinyin-initials.tsv";
const COMPLETIONS: &str = "pinyin-completions.tsv";
const PAIR_COUNT: usize = 26 * 26;
const MAX_CODE: usize = 96;

pub fn clear_history(home: &Path) -> std::io::Result<()> {
    history::clear(home)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PinyinScheme {
    #[default]
    Full,
    Flypy,
}

impl PinyinScheme {
    pub const ALL: [Self; 2] = [Self::Full, Self::Flypy];

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|scheme| scheme.code() == code)
    }

    pub fn of(config: &Config) -> Self {
        config
            .get_str(key::PINYIN_SCHEME)
            .and_then(Self::from_code)
            .unwrap_or_default()
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Flypy => "flypy",
        }
    }

    pub fn name(self) -> &'static str {
        tr(match self {
            Self::Full => "Full Pinyin",
            Self::Flypy => "Flypy (Double Pinyin)",
        })
    }

    fn indicator(self) -> &'static str {
        match self {
            Self::Full => "Pinyin",
            Self::Flypy => "Flypy",
        }
    }
}

#[derive(Default)]
pub struct Ime {
    enabled: bool,
    scheme: PinyinScheme,
    spelling: String,
    page: usize,
    candidates: Vec<String>,
    history: history::History,
    context: String,
    predicting: bool,
    corrected: bool,
}

pub enum Input {
    Pass,
    Handled,
    Toggled(&'static str),
    Unavailable,
    LimitReached,
    Commit(String),
}

struct Dictionary {
    text: String,
    offsets: [usize; 27],
    rows: Vec<usize>,
    flypy: OnceLock<Box<[Option<Range<usize>>; PAIR_COUNT]>>,
}

impl Dictionary {
    fn new(text: String) -> Self {
        let mut offsets = [text.len(); 27];
        let mut rows = Vec::new();
        let mut previous = "";
        let mut ordered = true;
        let mut pos = 0;
        for line in text.split_inclusive('\n') {
            if let Some(c @ b'a'..=b'z') = line.as_bytes().first() {
                let start = &mut offsets[usize::from(c - b'a')];
                *start = (*start).min(pos);
            }
            if let Some((code, _)) = line.split_once('\t') {
                ordered &= previous <= code;
                previous = code;
                rows.push(pos);
            }
            pos += line.len();
        }
        for i in (0..26).rev() {
            offsets[i] = offsets[i].min(offsets[i + 1]);
        }
        Self {
            text,
            offsets,
            rows: if ordered { rows } else { Vec::new() },
            flypy: OnceLock::new(),
        }
    }

    fn lookup(&self, spelling: &str) -> &str {
        if !self.rows.is_empty() {
            let pos = self
                .rows
                .partition_point(|&start| self.row(start).0 < spelling);
            return self.rows.get(pos).map_or("", |&start| {
                let (code, words) = self.row(start);
                if code == spelling { words } else { "" }
            });
        }
        let Some(c @ b'a'..=b'z') = spelling.bytes().next() else {
            return "";
        };
        let first = usize::from(c - b'a');
        self.text[self.offsets[first]..self.offsets[first + 1]]
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .find_map(|(code, candidates)| (code == spelling).then_some(candidates))
            .unwrap_or("")
    }

    fn row(&self, start: usize) -> (&str, &str) {
        self.text[start..]
            .lines()
            .next()
            .and_then(|line| line.split_once('\t'))
            .unwrap_or_default()
    }

    fn flypy_spelling(&self, keys: &str) -> Option<String> {
        let flypy = self.flypy.get_or_init(|| flypy_syllables(&self.text));
        let mut spelling = String::with_capacity(keys.len());
        for part in keys.split('\'') {
            let (pairs, remainder) = part.as_bytes().as_chunks::<2>();
            if !remainder.is_empty() {
                return None;
            }
            for pair in pairs {
                let syllable = flypy[pair_index(pair[0], pair[1])?].as_ref()?;
                spelling.push_str(&self.text[syllable.clone()]);
            }
        }
        Some(spelling)
    }
}

fn flypy_syllables(text: &str) -> Box<[Option<Range<usize>>; PAIR_COUNT]> {
    let mut table = Box::new(std::array::from_fn(|_| None));
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        if let Some((spelling, words)) = line.trim_end_matches('\n').split_once('\t')
            && let Some(pair) = flypy_pair(spelling)
            && words
                .split('\t')
                .any(|word| word.len() <= 4 && word.chars().count() == 1)
        {
            // A single-character candidate identifies a syllable, even
            // where the same spelling can also look like a phrase.
            let syllable = start..start + spelling.len();
            table[pair] = Some(syllable.clone());
            if matches!(spelling, "ju" | "qu" | "xu" | "yu")
                && let Some(alias) = pair_index(spelling.as_bytes()[0], b'v')
            {
                table[alias] = Some(syllable);
            }
        }
        start += line.len();
    }
    table
}

fn pair_index(first: u8, second: u8) -> Option<usize> {
    (first.is_ascii_lowercase() && second.is_ascii_lowercase())
        .then(|| usize::from(first - b'a') * 26 + usize::from(second - b'a'))
}

/// Flypy keyboard layout and zero-initial rules (https://flypy.cc/).
fn flypy_pair(spelling: &str) -> Option<usize> {
    let first = *spelling.as_bytes().first()?;
    if matches!(first, b'a' | b'e' | b'o') {
        return match spelling.as_bytes() {
            [a] => pair_index(*a, *a),
            [a, b] => pair_index(*a, *b),
            _ => pair_index(first, flypy_final(spelling)?),
        };
    }
    // Keep the standard luo and neng codes for lo and ng, their rare
    // interjection homographs in the dictionary.
    if matches!(spelling, "lo" | "ng") {
        return None;
    }
    let (initial, final_) = if let Some(rest) = spelling.strip_prefix("zh") {
        (b'v', rest)
    } else if let Some(rest) = spelling.strip_prefix("ch") {
        (b'i', rest)
    } else if let Some(rest) = spelling.strip_prefix("sh") {
        (b'u', rest)
    } else {
        (first, spelling.get(1..)?)
    };
    pair_index(initial, flypy_final(final_)?)
}

fn flypy_final(final_: &str) -> Option<u8> {
    Some(match final_ {
        "ao" => b'c',
        "ai" => b'd',
        "en" => b'f',
        "eng" => b'g',
        "ang" => b'h',
        "an" => b'j',
        "ing" | "uai" => b'k',
        "iang" | "uang" => b'l',
        "ian" => b'm',
        "iao" => b'n',
        "uo" => b'o',
        "ie" => b'p',
        "iu" => b'q',
        "uan" => b'r',
        "ong" | "iong" => b's',
        "ue" | "ve" => b't',
        "ui" => b'v',
        "ei" => b'w',
        "ia" | "ua" => b'x',
        "un" => b'y',
        "ou" => b'z',
        "in" => b'b',
        _ => match final_.as_bytes() {
            [key] => *key,
            _ => return None,
        },
    })
}

fn dictionary() -> Option<&'static Dictionary> {
    static DICTIONARY_DATA: OnceLock<Option<Dictionary>> = OnceLock::new();
    DICTIONARY_DATA
        .get_or_init(|| read_dictionary(dictionary_path()))
        .as_ref()
}

fn initials() -> Option<&'static Dictionary> {
    static DATA: OnceLock<Option<Dictionary>> = OnceLock::new();
    DATA.get_or_init(|| read_dictionary(dictionary_path().with_file_name(INITIALS)))
        .as_ref()
}

fn completions() -> Option<&'static Dictionary> {
    static DATA: OnceLock<Option<Dictionary>> = OnceLock::new();
    DATA.get_or_init(|| read_dictionary(dictionary_path().with_file_name(COMPLETIONS)))
        .as_ref()
}

fn dictionary_path() -> std::path::PathBuf {
    std::env::var_os("GH0ST_PINYIN_DICT").map_or_else(|| DICTIONARY.into(), Into::into)
}

fn read_dictionary(path: std::path::PathBuf) -> Option<Dictionary> {
    std::fs::read_to_string(path)
        .ok()
        .filter(|text| !text.is_empty())
        .map(Dictionary::new)
}

impl Ime {
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn set_scheme(&mut self, scheme: PinyinScheme) {
        if self.scheme != scheme {
            self.clear();
            self.scheme = scheme;
        }
    }

    pub fn disable(&mut self) {
        self.enabled = false;
        self.clear();
    }

    pub fn indicator(&self) -> &'static str {
        if self.enabled {
            self.scheme.indicator()
        } else {
            "ABC"
        }
    }

    pub fn composing(&self) -> bool {
        !self.spelling.is_empty() || self.predicting
    }

    /// The unpaged candidates for a client that draws its own panel.
    pub fn composition(&self) -> (&str, &[String]) {
        (&self.spelling, &self.candidates)
    }

    /// Candidates and navigation state for a client that draws our current page.
    pub fn candidate_page(&self) -> (&[String], usize, bool, bool) {
        let start = self.page * PER_PAGE;
        let page = self.candidates.get(start..).unwrap_or_default();
        let more = page.len() > PER_PAGE;
        (
            &page[..page.len().min(PER_PAGE)],
            start,
            self.page != 0,
            more,
        )
    }

    /// Commit an absolute candidate index for a client with its own paging.
    pub fn select(&mut self, index: usize) -> Option<String> {
        if let Input::Commit(text) = self.commit_at(index, false, None) {
            Some(text)
        } else {
            None
        }
    }

    pub fn clear(&mut self) {
        self.clear_composition();
        self.context.clear();
    }

    fn clear_composition(&mut self) {
        self.spelling.clear();
        self.candidates.clear();
        self.page = 0;
        self.predicting = false;
        self.corrected = false;
    }

    fn update_candidates(&mut self) {
        self.candidates.clear();
        self.page = 0;
        self.corrected = false;
        let Some(base) = dictionary() else {
            return;
        };
        let spelling = match self.scheme {
            PinyinScheme::Full => self.spelling.replace('\'', ""),
            PinyinScheme::Flypy => match base.flypy_spelling(&self.spelling) {
                Some(spelling) => spelling,
                None => return,
            },
        };
        if spelling.is_empty() {
            return;
        }

        let model = (spelling.len() >= 4 || !self.context.is_empty())
            .then(ranking::model)
            .flatten();
        let exact = base.lookup(&spelling);
        let use_initials = self.scheme == PinyinScheme::Full && spelling.len() >= 2;
        let initial_table = use_initials.then(initials).flatten();
        let abbreviated = initial_table.map_or("", |table| table.lookup(&spelling));
        for word in std::iter::once(exact)
            .chain(std::iter::once(abbreviated))
            .flat_map(|words| words.split_terminator('\t'))
        {
            if !self.candidates.iter().any(|candidate| candidate == word) {
                self.candidates.push(word.into());
            }
        }
        if self.candidates.is_empty() {
            let prefix = (self.scheme == PinyinScheme::Full && spelling.len() >= 3)
                .then(completions)
                .flatten();
            if let Some(d) = prefix {
                self.candidates.extend(
                    d.lookup(&spelling)
                        .split_terminator('\t')
                        .map(str::to_string),
                );
            }
            if self.candidates.is_empty() && spelling.len() >= 4 {
                self.candidates = sentence::compose(&spelling, base, prefix, model, &self.context);
            }
            if self.candidates.is_empty() && self.scheme == PinyinScheme::Full {
                self.candidates = typo::candidates(&spelling, base, model);
                self.corrected = !self.candidates.is_empty();
            }
            if self.candidates.is_empty()
                && let Some(initials) = initial_table
            {
                self.candidates =
                    sentence::compose_initials(&spelling, initials, model, &self.context);
            }
        }
        let code = self.history_code();
        self.candidates.sort_by_cached_key(|word| {
            std::cmp::Reverse((
                self.history.score(&code, word),
                model.map_or(0, |model| model.context_bonus(&self.context, word)),
            ))
        });
    }

    fn history_code(&self) -> String {
        format!("{}/{}", self.scheme.code(), self.spelling.replace('\'', ""))
    }

    pub fn key(&mut self, key: &Key, history_home: Option<&Path>) -> Input {
        if key.state == State::Release || gh0st_core::keys::is_modifier(key.code) {
            return Input::Pass;
        }
        if key.code == code::SPACE && key.ctrl && !key.alt && !key.fn_ {
            if key.state == State::Repeat {
                return Input::Handled;
            }
            self.clear();
            if dictionary().is_none() {
                return Input::Unavailable;
            }
            self.enabled = !self.enabled;
            return Input::Toggled(if self.enabled {
                self.scheme.indicator()
            } else {
                "Direct input"
            });
        }
        if self.enabled
            && key.code == code::TAB
            && key.ctrl
            && !key.alt
            && !key.fn_
            && self.spelling.is_empty()
        {
            if key.state == State::Repeat {
                return Input::Handled;
            }
            if self.predicting {
                self.clear_composition();
                return Input::Handled;
            }
            if !self.context.is_empty() {
                self.candidates =
                    ranking::model().map_or_else(Vec::new, |model| model.following(&self.context));
                self.predicting = !self.candidates.is_empty();
                if self.predicting {
                    return Input::Handled;
                }
            }
        }
        if !self.enabled || key.ctrl || key.alt {
            self.clear();
            return Input::Pass;
        }
        if !key.fn_
            && let Some(c) = key.ch.filter(|c| c.is_ascii_lowercase() || *c == '\'')
            && (c != '\'' || !self.spelling.is_empty())
        {
            if self.spelling.len() < MAX_CODE {
                if self.spelling.is_empty() {
                    self.history = history_home.map(history::History::load).unwrap_or_default();
                    self.predicting = false;
                }
                self.spelling.push(c);
                self.update_candidates();
            } else if key.state == State::Press {
                return Input::LimitReached;
            }
            return Input::Handled;
        }
        if !self.composing() {
            self.context.clear();
            return Input::Pass;
        }
        match (key.code, key.nav(false), key.ch) {
            (code::ESC, _, _) => self.clear(),
            (code::BACKSPACE, _, _) => {
                if self.predicting {
                    self.clear();
                    return Input::Pass;
                }
                self.spelling.pop();
                self.update_candidates();
            }
            (code::PAGEUP, _, _) | (_, Some(Nav::Left), _) => {
                self.page = self.page.saturating_sub(1)
            }
            (code::PAGEDOWN, _, _) | (_, Some(Nav::Right), _) => {
                if (self.page + 1) * PER_PAGE < self.candidates.len() {
                    self.page += 1;
                }
            }
            (code::ENTER | code::SPACE, _, _) => return self.commit(0, true, history_home),
            (_, None, Some(n @ '1'..='5')) if !key.fn_ => {
                return self.commit(usize::from(n as u8 - b'1'), false, history_home);
            }
            _ => {
                if self.predicting {
                    self.clear();
                } else {
                    self.context.clear();
                }
                return Input::Pass;
            }
        }
        Input::Handled
    }

    fn commit(&mut self, index: usize, use_spelling: bool, history_home: Option<&Path>) -> Input {
        self.commit_at(self.page * PER_PAGE + index, use_spelling, history_home)
    }

    fn commit_at(
        &mut self,
        index: usize,
        use_spelling: bool,
        history_home: Option<&Path>,
    ) -> Input {
        let choice = self.candidates.get(index).cloned();
        if let Some(choice) = choice {
            if let Some(home) = history_home
                && !self.predicting
            {
                let _ = history::record(home, &self.history_code(), &choice);
            }
            self.clear_composition();
            self.context.clone_from(&choice);
            Input::Commit(choice)
        } else if use_spelling {
            let spelling = std::mem::take(&mut self.spelling);
            self.clear();
            Input::Commit(spelling)
        } else {
            Input::Handled
        }
    }

    pub fn draw(&self, c: &mut Canvas, t: &Theme, area: Rect) -> Rect {
        if !self.composing() {
            return Rect::new(0, 0, 0, 0);
        }
        let width = area.w - 16;
        let start = self.page * PER_PAGE;
        let items = &self.candidates[start..(start + PER_PAGE).min(self.candidates.len())];
        let cell = (width - 12) / PER_PAGE as i32;
        let stacked = items
            .iter()
            .enumerate()
            .any(|(i, word)| t.f.small.measure(&format!("{} {word}", i + 1)) > cell - 2);
        let height = if stacked {
            18 + 15 * items.len() as i32
        } else {
            34
        };
        let panel = Rect::new(area.x + 8, area.bottom() - height - 5, width, height);
        c.round_rect(panel, 5, t.c.surface);
        c.stroke_round_rect(panel, 5, t.c.accent);
        let reading = if self.predicting {
            tr("Next-word suggestions").into()
        } else if self.corrected {
            gh0st_core::i18n::tr_arg("Correction for {spelling}", "{spelling}", &self.spelling)
        } else {
            self.spelling.clone()
        };
        let width = panel.w - 12;
        let reading = if t.f.small.measure(&reading) > width {
            let budget = width - t.f.small.measure("…");
            let tail = reading
                .char_indices()
                .find_map(|(i, _)| {
                    (t.f.small.measure(&reading[i..]) <= budget).then_some(&reading[i..])
                })
                .unwrap_or("");
            format!("…{tail}")
        } else {
            reading
        };
        widgets::text_in(
            c,
            t.f.small,
            Rect::new(panel.x + 6, panel.y + 1, panel.w - 12, 14),
            &reading,
            t.c.accent,
        );
        if items.is_empty() {
            widgets::text_in(
                c,
                t.f.small,
                Rect::new(panel.x + 6, panel.y + 15, panel.w - 12, 16),
                tr("No candidates"),
                t.c.muted,
            );
        }
        for (i, word) in items.iter().enumerate() {
            let r = if stacked {
                Rect::new(panel.x + 6, panel.y + 15 + i as i32 * 15, panel.w - 12, 15)
            } else {
                Rect::new(panel.x + 6 + i as i32 * cell, panel.y + 15, cell - 2, 16)
            };
            widgets::text_in(c, t.f.small, r, &format!("{} {word}", i + 1), t.c.fg);
        }
        panel
    }
}
