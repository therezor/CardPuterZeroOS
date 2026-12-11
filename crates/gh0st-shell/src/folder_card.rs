//! The card that names an app's home folder, from home's menu. The shell
//! holds the keyboard on home, so no app reads what is typed. No I/O: the
//! shell writes the name.

use gh0st_core::keys::{Key, State, code};
use gh0st_core::line::{LineEdit, Outcome};
use gh0st_ui::Canvas;
use gh0st_ui::geom::Rect;
use gh0st_ui::theme::Theme;
use gh0st_ui::widgets::{self, Hint};

/// Longer names don't fit a tile's label anyway.
pub const MAX_CHARS: usize = 32;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderCard {
    /// The app's desktop file.
    pub file: String,
    /// The app's name, for the title.
    pub app: String,
    text: LineEdit,
    /// A press seen since the card opened: until then a repeat is the key
    /// that opened it, held.
    armed: bool,
}

const HINTS: [Hint<'static>; 2] = [
    Hint {
        key: "Esc",
        label: "cancel",
    },
    Hint {
        key: "Enter",
        label: "save",
    },
];

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    None,
    Redraw,
    Cancel,
    /// The folder's name, trimmed. Empty: no folder.
    Save(String),
}

impl FolderCard {
    pub fn new(file: &str, app: &str, folder: &str) -> FolderCard {
        FolderCard {
            file: file.into(),
            app: app.into(),
            text: {
                let mut l = LineEdit::new().max_chars(MAX_CHARS);
                l.set(folder);
                l
            },
            armed: false,
        }
    }

    pub fn text(&self) -> &str {
        self.text.text()
    }

    pub fn key(&mut self, k: &Key) -> Action {
        match k.state {
            State::Release => return Action::None,
            State::Repeat if !self.armed => return Action::None,
            State::Press => self.armed = true,
            State::Repeat => {}
        }
        match k.code {
            code::ESC if k.state == State::Press => Action::Cancel,
            code::ENTER if k.state == State::Press => {
                Action::Save(self.text.text().trim().to_string())
            }
            _ => match self.text.key(k) {
                Outcome::Ignored => Action::None,
                Outcome::Moved | Outcome::Changed => Action::Redraw,
            },
        }
    }

    /// Where the card sits: centred in the body.
    pub fn rect(t: &Theme) -> Rect {
        let body = widgets::body(t);
        let w = t.m.width - 2 * t.m.dialog_margin;
        let h = widgets::card_h(t, t.m.field_h);
        Rect::new(t.m.dialog_margin, body.y + (body.h - h).max(0) / 2, w, h)
    }

    /// The key whose pill in the bottom bar is under `(x, y)`, as
    /// `widgets::hint_bar_marked` lays them out.
    pub fn hint_at(t: &Theme, x: i32, y: i32) -> Option<u16> {
        let mut found = None;
        let mut c = Canvas::new(t.m.width, t.m.height);
        widgets::hint_bar_marked(&mut c, t, &HINTS, None, &mut |r, key| {
            if found.is_none() && r.contains(x, y) {
                found = Some(if key == "Enter" {
                    code::ENTER
                } else {
                    code::ESC
                });
            }
        });
        found
    }

    /// Over what is drawn: the body dims, the card, and the keys in the
    /// bottom bar.
    pub fn draw(&self, c: &mut Canvas, t: &Theme) {
        c.set_clip(c.bounds());
        widgets::scrim(c, t, widgets::body(t));
        let title = gh0st_core::i18n::tr_arg("Folder for {name}", "{name}", &self.app);
        let body = widgets::card(c, t, Self::rect(t), &title, t.c.accent);
        let field = Rect::new(body.x, body.y, body.w, t.m.field_h);
        let (text, at) = (self.text.text(), Some(self.text.caret()));
        widgets::text_field(c, t, field, text, false, at, "Name, empty for none");
        widgets::hint_bar(c, t, &HINTS, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: u16, ch: Option<char>) -> Key {
        Key {
            code,
            state: State::Press,
            ch,
            text: ch,
            shift: false,
            ctrl: false,
            alt: false,
            fn_: false,
        }
    }

    #[test]
    fn types_trims_and_saves() {
        let mut f = FolderCard::new("store.desktop", "Store", "Media");
        assert_eq!(f.key(&key(code::BACKSPACE, None)), Action::Redraw);
        assert_eq!(f.text(), "Medi");
        f.key(&key(0, Some('a')));
        f.key(&key(code::SPACE, Some(' ')));
        assert_eq!(f.key(&key(code::ENTER, None)), Action::Save("Media".into()));
        assert_eq!(f.key(&key(code::ESC, None)), Action::Cancel);
    }

    #[test]
    fn a_repeat_types_only_after_a_press() {
        let mut f = FolderCard::new("a.desktop", "A", "");
        let mut held = key(0, Some('o'));
        held.state = State::Repeat;
        assert_eq!(f.key(&held), Action::None, "the key that opened the card");
        f.key(&key(0, Some('a')));
        held.ch = Some('a');
        f.key(&held);
        assert_eq!(f.text(), "aa");
    }

    #[test]
    fn the_bar_s_pills_are_its_keys() {
        let t = Theme::default();
        let y = t.m.height - t.m.hint_h / 2;
        let hits: Vec<u16> = (0..t.m.width)
            .filter_map(|x| FolderCard::hint_at(&t, x, y))
            .collect();
        let first_enter = hits.iter().position(|&k| k == code::ENTER).unwrap();
        assert!(first_enter > 0 && hits[..first_enter].iter().all(|&k| k == code::ESC));
        assert_eq!(FolderCard::hint_at(&t, t.m.width / 2, t.m.bar_h + 4), None);
    }

    #[test]
    fn stops_at_the_longest_name() {
        let mut f = FolderCard::new("a.desktop", "A", "");
        for _ in 0..40 {
            f.key(&key(0, Some('a')));
        }
        assert_eq!(f.text().chars().count(), MAX_CHARS);
    }

    #[test]
    fn digits_type_and_a_release_does_nothing() {
        let mut f = FolderCard::new("a.desktop", "A", "");
        f.key(&key(0, Some('8')));
        assert_eq!(f.text(), "8");
        let mut up = key(0, Some('b'));
        up.state = State::Release;
        assert_eq!(f.key(&up), Action::None);
        assert_eq!(f.text(), "8");
    }

    #[test]
    fn the_caret_moves_and_fn_letters_do_not_type() {
        let mut f = FolderCard::new("a.desktop", "A", "ac");
        let mut left = key(code::Z, Some('z'));
        left.fn_ = true;
        assert_eq!(f.key(&left), Action::Redraw);
        f.key(&key(0, Some('b')));
        assert_eq!(f.text(), "abc");
        let full = "x".repeat(MAX_CHARS - 3);
        for c in full.chars().chain("yz".chars()) {
            f.key(&key(0, Some(c)));
        }
        assert_eq!(f.text().chars().count(), MAX_CHARS, "full, mid-text too");
        assert!(f.text().ends_with('c'));
    }
}
