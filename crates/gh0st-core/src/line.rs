//! One line of text with a caret: every field's model, the SDK's, a
//! dialog's, home search and the folder card. Keys come raw, with the Fn
//! layer read before the character, so a key script's Fn and Z moves the
//! caret as the device's Left does.

use crate::keys::{self, Key, State, code};

/// What a key did to a [`LineEdit`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Not a key a line takes: the owner may act on it.
    Ignored,
    /// A caret key. The text is the same, even if the caret stayed put.
    Moved,
    /// The text changed.
    Changed,
}

/// Whether byte `at` of `s` is inside an emoji of several chars: a flag, a
/// skin tone, a joined one. No caret stops there and no line breaks there.
fn inside_emoji(s: &str, at: usize) -> bool {
    let flag = |c: &char| matches!(c, '\u{1f1e6}'..='\u{1f1ff}');
    let Some(next) = s[at..].chars().next() else {
        return false;
    };
    let mut back = s[..at].chars().rev();
    match next {
        // A joiner, a text or picture sign, a keycap, a skin tone, a tag.
        '\u{200d}' | '\u{fe0e}' | '\u{fe0f}' | '\u{20e3}' => at > 0,
        '\u{1f3fb}'..='\u{1f3ff}' | '\u{e0020}'..='\u{e007f}' => at > 0,
        // Two letters are a flag.
        c if flag(&c) => back.take_while(flag).count() % 2 == 1,
        // Some scripts join letters too, and there each is a stop.
        c => c >= '\u{2190}' && back.next() == Some('\u{200d}'),
    }
}

/// Where the character before byte `at` of `s` starts. An emoji counts as
/// one, whatever it is made of.
pub fn before(s: &str, at: usize) -> Option<usize> {
    let mut stops = s[..at].char_indices().rev().map(|(i, _)| i);
    stops.find(|&i| !inside_emoji(s, i))
}

/// Where the character at byte `at` of `s` ends, counted as in [`before`].
pub fn after(s: &str, at: usize) -> Option<usize> {
    let mut ends = s[at..].char_indices().map(|(i, c)| at + i + c.len_utf8());
    ends.find(|&i| !inside_emoji(s, i))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineEdit {
    text: String,
    /// A byte offset into `text`, always on a char boundary.
    caret: usize,
    max_bytes: usize,
    max_chars: usize,
}

impl Default for LineEdit {
    fn default() -> LineEdit {
        LineEdit {
            text: String::new(),
            caret: 0,
            max_bytes: usize::MAX,
            max_chars: usize::MAX,
        }
    }
}

impl LineEdit {
    pub fn new() -> LineEdit {
        LineEdit::default()
    }

    /// Takes no more than `n` bytes: a file name's 255.
    pub fn max_bytes(mut self, n: usize) -> LineEdit {
        self.max_bytes = n;
        self
    }

    /// Takes no more than `n` characters.
    pub fn max_chars(mut self, n: usize) -> LineEdit {
        self.max_chars = n;
        self
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// The caret, in bytes from the start.
    pub fn caret(&self) -> usize {
        self.caret
    }

    /// The caret, in characters from the start: where it goes among dots.
    pub fn caret_chars(&self) -> usize {
        self.text[..self.caret].chars().count()
    }

    /// Replaces the text, cut to the limits, with the caret at its end.
    pub fn set(&mut self, s: &str) {
        self.text.clear();
        self.caret = 0;
        for c in s.chars() {
            if !self.insert(c) {
                break;
            }
        }
    }

    pub fn clear(&mut self) {
        self.text.clear();
        self.caret = 0;
    }

    /// Takes the text out, leaving the line empty.
    pub fn take(&mut self) -> String {
        self.caret = 0;
        std::mem::take(&mut self.text)
    }

    fn fits(&self, c: char) -> bool {
        // A count only when there is a limit: `set` types a char at a time.
        self.text.len() + c.len_utf8() <= self.max_bytes
            && (self.max_chars == usize::MAX || self.text.chars().count() < self.max_chars)
    }

    /// Types `c` at the caret. False when the line is full.
    pub fn insert(&mut self, c: char) -> bool {
        if !self.fits(c) {
            return false;
        }
        self.text.insert(self.caret, c);
        self.caret += c.len_utf8();
        true
    }

    /// Types `s` at the caret, up to a control character or the limit.
    /// Returns how many characters went in.
    pub fn insert_str(&mut self, s: &str) -> usize {
        let mut n = 0;
        for c in s.chars() {
            if c.is_control() || !self.insert(c) {
                break;
            }
            n += 1;
        }
        n
    }

    fn before(&self) -> Option<usize> {
        before(&self.text, self.caret)
    }

    fn after(&self) -> Option<usize> {
        after(&self.text, self.caret)
    }

    /// Deletes the character before the caret.
    pub fn backspace(&mut self) -> bool {
        let Some(i) = self.before() else {
            return false;
        };
        self.text.replace_range(i..self.caret, "");
        self.caret = i;
        true
    }

    /// Deletes the character at the caret.
    pub fn delete(&mut self) -> bool {
        let Some(i) = self.after() else {
            return false;
        };
        self.text.replace_range(self.caret..i, "");
        true
    }

    pub fn left(&mut self) -> bool {
        self.before().map(|i| self.caret = i).is_some()
    }

    pub fn right(&mut self) -> bool {
        self.after().map(|i| self.caret = i).is_some()
    }

    pub fn start(&mut self) {
        self.caret = 0;
    }

    pub fn end(&mut self) {
        self.caret = self.text.len();
    }

    /// A key, as the device or a key script sends it. Left, Right, Home and
    /// End move, a character types. Delete deletes before the caret, as
    /// Backspace does: the caret moves with Fn held, and Fn turns the
    /// Del key into Delete. Backspace on an empty line, Enter, Esc, Tab,
    /// Up and Down are the owner's.
    pub fn key(&mut self, k: &Key) -> Outcome {
        if k.state == State::Release {
            return Outcome::Ignored;
        }
        let layered = keys::layered(k);
        match layered {
            code::LEFT => {
                self.left();
                return Outcome::Moved;
            }
            code::RIGHT => {
                self.right();
                return Outcome::Moved;
            }
            code::HOME => {
                self.start();
                return Outcome::Moved;
            }
            code::END => {
                self.end();
                return Outcome::Moved;
            }
            code::BACKSPACE | code::DELETE if self.backspace() => return Outcome::Changed,
            code::BACKSPACE if self.text.is_empty() => return Outcome::Ignored,
            code::BACKSPACE | code::DELETE => return Outcome::Moved,
            // Fn and a letter that stands for another key types nothing.
            c if c != k.code => return Outcome::Ignored,
            _ => {}
        }
        if k.nav(false).is_some() || k.ctrl || k.alt {
            return Outcome::Ignored;
        }
        match k.ch.filter(|c| !c.is_control()) {
            Some(c) if self.insert(c) => Outcome::Changed,
            _ => Outcome::Ignored,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::Keyboard;

    fn press(kb: &mut Keyboard, c: u16) -> Key {
        kb.event(c, 1, 0).unwrap()
    }

    fn typed(s: &str) -> LineEdit {
        let mut l = LineEdit::new();
        l.set(s);
        l
    }

    #[test]
    fn types_and_deletes_at_the_caret() {
        let mut l = typed("abc");
        assert_eq!(l.caret(), 3);
        l.left();
        l.insert('x');
        assert_eq!(l.text(), "abxc");
        l.backspace();
        l.delete();
        assert_eq!(l.text(), "ab");
        assert!(!l.delete(), "nothing after the caret");
        l.start();
        assert!(!l.backspace(), "nothing before it");
        assert!(!l.left());
        l.end();
        assert_eq!(l.caret(), 2);
    }

    #[test]
    fn home_and_end_go_to_the_ends() {
        let mut kb = Keyboard::new(Vec::new());
        let mut l = typed("abc");
        assert_eq!(l.key(&press(&mut kb, code::HOME)), Outcome::Moved);
        assert_eq!(l.caret(), 0);
        assert_eq!(l.key(&press(&mut kb, code::END)), Outcome::Moved);
        assert_eq!(l.caret(), 3);
        // The device sends Fn+K as Home with Fn still down.
        kb.event(code::FN_M5, 1, 0);
        assert_eq!(l.key(&press(&mut kb, code::HOME)), Outcome::Moved);
        assert_eq!(l.caret(), 0);
    }

    #[test]
    fn the_caret_steps_whole_characters() {
        let mut l = typed("aé€");
        l.left();
        assert_eq!(l.caret(), 3, "before the three-byte euro sign");
        l.left();
        assert_eq!(l.caret(), 1);
        assert_eq!(l.caret_chars(), 1);
        l.delete();
        assert_eq!(l.text(), "a€");
        l.right();
        assert_eq!(l.caret(), 4);
    }

    #[test]
    fn an_emoji_is_one_character() {
        for e in [
            "👍🏽",
            "👨\u{200d}👩\u{200d}👧",
            "🇺🇦",
            "❤\u{fe0f}",
            "1\u{fe0f}\u{20e3}",
            "😀",
        ] {
            let mut l = typed(&format!("a{e}b"));
            l.left();
            l.left();
            assert_eq!(l.caret(), 1, "{e}");
            l.right();
            assert_eq!(l.caret(), 1 + e.len(), "{e}");
            assert!(l.backspace());
            assert_eq!(l.text(), "ab", "{e}");
        }
        let mut l = typed("🇺🇦🇬🇧🇵🇱");
        l.backspace();
        l.left();
        assert_eq!((l.text(), l.caret()), ("🇺🇦🇬🇧", 8), "flags in a row");
        let mut l = typed("क्\u{200d}ष");
        l.left();
        assert_eq!(l.caret(), "क्\u{200d}".len(), "joined letters are stops");
    }

    #[test]
    fn limits_hold_in_the_middle_too() {
        let mut l = LineEdit::new().max_chars(3);
        l.set("abcd");
        assert_eq!(l.text(), "abc");
        l.start();
        assert!(!l.insert('x'));
        let mut l = LineEdit::new().max_bytes(4);
        l.set("ab€");
        assert_eq!(l.text(), "ab", "the euro sign doesn't fit whole");
        l.start();
        assert_eq!(l.insert_str("x\ny"), 1);
        assert_eq!(l.text(), "xab");
        assert_eq!(l.caret(), 1);
    }

    #[test]
    fn take_empties_the_line() {
        let mut l = typed("pw");
        assert_eq!(l.take(), "pw");
        assert_eq!((l.text(), l.caret()), ("", 0));
    }

    #[test]
    fn device_arrows_and_a_scripts_fn_letters_move_alike() {
        let mut kb = Keyboard::new(Vec::new());
        let mut l = typed("ab");
        // The device: Fn held, the driver's Left.
        kb.event(code::FN_M5, 1, 0);
        assert_eq!(l.key(&press(&mut kb, code::LEFT)), Outcome::Moved);
        kb.event(code::FN_M5, 0, 0);
        assert_eq!(l.caret(), 1);
        // A script: Fn and Z.
        kb.event(code::FN, 1, 0);
        let z = press(&mut kb, code::Z);
        assert_eq!(z.ch, Some('z'), "Fn leaves the character on the key");
        assert_eq!(l.key(&z), Outcome::Moved);
        assert_eq!(l.caret(), 0);
        let n = press(&mut kb, keys::code_for_char('n').unwrap());
        assert_eq!(l.key(&n), Outcome::Moved, "Fn and N is End");
        assert_eq!(l.caret(), 2);
        let up = press(&mut kb, code::F);
        assert_eq!(l.key(&up), Outcome::Ignored, "Fn and F is Up, the owner's");
        assert_eq!(l.key(&press(&mut kb, code::BACKSPACE)), Outcome::Changed);
        kb.event(code::FN, 0, 0);
        assert_eq!(l.text(), "a", "Fn held, Del still deletes before the caret");
        assert_eq!(l.key(&press(&mut kb, code::BACKSPACE)), Outcome::Changed);
        assert_eq!(l.key(&press(&mut kb, 30)), Outcome::Changed);
        assert_eq!(l.text(), "a");
    }

    #[test]
    fn backspace_on_nothing_is_the_owners() {
        let mut kb = Keyboard::new(Vec::new());
        let mut l = LineEdit::new();
        assert_eq!(l.key(&press(&mut kb, code::BACKSPACE)), Outcome::Ignored);
        assert_eq!(l.key(&press(&mut kb, code::ENTER)), Outcome::Ignored);
        assert_eq!(l.key(&press(&mut kb, code::UP)), Outcome::Ignored);
        assert_eq!(l.key(&press(&mut kb, code::LEFT)), Outcome::Moved);
        kb.event(code::LEFTCTRL, 1, 0);
        assert_eq!(l.key(&press(&mut kb, 30)), Outcome::Ignored, "Ctrl+A");
    }
}
