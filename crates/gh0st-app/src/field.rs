//! A one-line text input.

use crate::key::Key;
use gh0st_core::keys::{Key as RawKey, code};
use gh0st_core::line::{LineEdit, Outcome};

/// What a key did to a [`TextField`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Edit {
    Changed,
    /// Enter.
    Submit,
    /// A caret key: Left, Right, End, or Backspace or Delete at the start.
    /// The text is the same.
    Moved,
}

/// A line of text the user types, with a caret. While a page has one
/// focused, its [`Page::typing`](crate::Page::typing) should return true,
/// so letters and digits type instead of moving or pressing soft keys.
/// Left and Right (Fn+Z, Fn+C) move the caret and End (Fn+N) takes it to
/// the end. Delete (Fn+Bksp) deletes before it, as Backspace does, so a
/// Fn still held from moving changes nothing.
#[derive(Clone, Debug, Default)]
pub struct TextField {
    line: LineEdit,
    masked: bool,
}

impl TextField {
    pub fn new() -> TextField {
        TextField::default()
    }

    /// Shows dots instead of the text, for passwords.
    pub fn masked() -> TextField {
        TextField {
            line: LineEdit::new(),
            masked: true,
        }
    }

    pub fn text(&self) -> &str {
        self.line.text()
    }

    /// Where the caret is, in bytes from the start.
    pub fn caret(&self) -> usize {
        self.line.caret()
    }

    /// Sets the text, with the caret at its end.
    pub fn set(&mut self, text: &str) {
        self.line.set(text);
    }

    /// Takes the text out, leaving the field empty.
    pub fn take(&mut self) -> String {
        self.line.take()
    }

    pub fn is_masked(&self) -> bool {
        self.masked
    }

    /// Shows or hides a masked field's text.
    pub fn reveal(&mut self, show: bool) {
        self.masked = !show;
    }

    /// Types, moves the caret (Home and End too), deletes and submits.
    /// Other keys return `None`, as does Backspace on an empty field.
    pub fn key(&mut self, key: Key) -> Option<Edit> {
        let l = &mut self.line;
        let changed = |did: bool| Some(if did { Edit::Changed } else { Edit::Moved });
        match key {
            Key::Char(c) => changed(l.insert(c)),
            Key::Backspace if l.is_empty() => None,
            Key::Backspace => changed(l.backspace()),
            Key::Delete => changed(l.backspace()),
            Key::Left => {
                l.left();
                Some(Edit::Moved)
            }
            Key::Right => {
                l.right();
                Some(Edit::Moved)
            }
            Key::Other(code::HOME) => {
                l.start();
                Some(Edit::Moved)
            }
            Key::Other(code::END) => {
                l.end();
                Some(Edit::Moved)
            }
            Key::Enter => Some(Edit::Submit),
            _ => None,
        }
    }

    /// A raw key, for a page that takes them: as [`key`](TextField::key),
    /// with Fn and a letter read as the key the driver sends for it.
    pub(crate) fn raw(&mut self, k: &RawKey) -> Option<Edit> {
        match self.line.key(k) {
            Outcome::Ignored => None,
            Outcome::Moved => Some(Edit::Moved),
            Outcome::Changed => Some(Edit::Changed),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_deletes_and_submits() {
        let mut f = TextField::new();
        assert_eq!(f.key(Key::Char('h')), Some(Edit::Changed));
        f.key(Key::Char('i'));
        f.key(Key::Backspace);
        assert_eq!(f.text(), "h");
        assert_eq!(f.key(Key::Enter), Some(Edit::Submit));
        assert_eq!(f.key(Key::Up), None);
        f.key(Key::Backspace);
        assert_eq!(f.key(Key::Backspace), None, "nothing left to take");
    }

    #[test]
    fn the_caret_moves_and_typing_goes_there() {
        let mut f = TextField::new();
        f.set("abc");
        assert_eq!(f.key(Key::Left), Some(Edit::Moved));
        f.key(Key::Char('x'));
        assert_eq!((f.text(), f.caret()), ("abxc", 3));
        assert_eq!(f.key(Key::Delete), Some(Edit::Changed));
        assert_eq!((f.text(), f.caret()), ("abc", 2), "as Backspace");
        for _ in 0..5 {
            assert_eq!(f.key(Key::Left), Some(Edit::Moved), "kept at the start");
        }
        assert_eq!(f.key(Key::Backspace), Some(Edit::Moved));
        assert_eq!(f.key(Key::Other(code::END)), Some(Edit::Moved));
        assert_eq!(f.caret(), 3);
        assert_eq!(f.key(Key::Other(code::HOME)), Some(Edit::Moved));
        assert_eq!(f.caret(), 0);
        f.key(Key::Other(code::END));
        assert_eq!(f.key(Key::Right), Some(Edit::Moved));
    }
}
