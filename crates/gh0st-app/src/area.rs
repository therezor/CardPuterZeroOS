//! A text of many lines.

use crate::field::Edit;
use crate::key::Key;
use gh0st_core::keys::code;
use gh0st_core::line;
use gh0st_ui::font::Font;
use gh0st_ui::widgets;
use gh0st_ui::{Canvas, Rect, Theme};
use std::cell::{Cell, RefCell};
use std::ops::Range;

/// A text the user types over many lines, with a caret: a comment, a
/// letter. Draw it with [`Ui::text_area`](crate::Ui::text_area). While it
/// has focus the page's [`Page::typing`](crate::Page::typing) should
/// return true. Enter starts a new line, so the page needs another way to
/// say it is done: Esc, or a command on Ctrl and Enter.
#[derive(Default)]
pub struct TextArea {
    text: String,
    /// A byte offset into `text`, on a char boundary.
    caret: usize,
    /// The first line on screen.
    top: Cell<usize>,
    /// The lines as last drawn, and the face they were measured in.
    lines: RefCell<Vec<Range<usize>>>,
    face: Cell<Option<Font>>,
    width: Cell<i32>,
    /// Where Up and Down keep to, in pixels, until another key.
    goal: Cell<Option<i32>>,
}

impl TextArea {
    pub fn new() -> TextArea {
        TextArea::default()
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Where the caret is, in bytes from the start.
    pub fn caret(&self) -> usize {
        self.caret
    }

    /// Sets the text, with the caret at its end.
    pub fn set(&mut self, text: &str) {
        self.text = text.replace("\r\n", "\n").replace('\r', "\n");
        self.caret = self.text.len();
        self.changed();
    }

    /// Takes the text out, leaving it empty.
    pub fn take(&mut self) -> String {
        self.caret = 0;
        self.changed();
        std::mem::take(&mut self.text)
    }

    fn changed(&mut self) {
        self.goal.set(None);
        self.lines.borrow_mut().clear();
    }

    /// Types, starts lines, moves the caret and deletes. Other keys return
    /// `None`. It never returns [`Edit::Submit`].
    pub fn key(&mut self, key: Key) -> Option<Edit> {
        let up_down = matches!(key, Key::Up | Key::Down);
        let e = match key {
            Key::Char(c) => self.insert(c),
            Key::Enter => self.insert('\n'),
            Key::Backspace | Key::Delete => self.backspace(),
            Key::Left => self.go(self.before()),
            Key::Right => self.go(self.after()),
            Key::Up => self.line_step(-1),
            Key::Down => self.line_step(1),
            Key::Other(code::HOME) => self.go(self.text[..self.caret].rfind('\n').map(|i| i + 1)),
            Key::Other(code::END) => {
                let end = self.text[self.caret..].find('\n');
                self.go(Some(end.map_or(self.text.len(), |i| self.caret + i)))
            }
            _ => return None,
        };
        if !up_down {
            self.goal.set(None);
        }
        Some(e)
    }

    fn insert(&mut self, c: char) -> Edit {
        self.text.insert(self.caret, c);
        self.caret += c.len_utf8();
        self.changed();
        Edit::Changed
    }

    fn backspace(&mut self) -> Edit {
        let Some(i) = self.before() else {
            return Edit::Moved;
        };
        self.text.replace_range(i..self.caret, "");
        self.caret = i;
        self.changed();
        Edit::Changed
    }

    fn before(&self) -> Option<usize> {
        line::before(&self.text, self.caret)
    }

    fn after(&self) -> Option<usize> {
        line::after(&self.text, self.caret)
    }

    /// To `at`, or with none to the start.
    fn go(&mut self, at: Option<usize>) -> Edit {
        if let Some(at) = at {
            self.caret = at;
        } else if self.text[..self.caret].find('\n').is_none() {
            // Home on the first line, or Left at the start.
            self.caret = 0;
        }
        Edit::Moved
    }

    fn line_step(&mut self, d: i32) -> Edit {
        self.lay();
        let Some(f) = self.face.get() else {
            return Edit::Moved;
        };
        let lines = self.lines.borrow();
        let at = line_of(&lines, self.caret);
        let to = at as i32 + d;
        let Some(line) = usize::try_from(to).ok().and_then(|i| lines.get(i)) else {
            // Past the first or last line: to its end.
            self.caret = if d < 0 { 0 } else { self.text.len() };
            return Edit::Moved;
        };
        let here = lines.get(at).map_or(0, |l| l.start);
        let x = self
            .goal
            .get()
            .unwrap_or_else(|| f.measure(&self.text[here..self.caret]));
        self.goal.set(Some(x));
        let s = &self.text[line.clone()];
        let near = std::iter::successors(Some(0), |&i| line::after(s, i))
            .min_by_key(|&i| (f.measure(&s[..i]) - x).abs())
            .unwrap_or(0);
        self.caret = line.start + near;
        Edit::Moved
    }

    /// Breaks the text into lines, if it changed since the last time.
    fn lay(&self) {
        let (Some(f), w) = (self.face.get(), self.width.get()) else {
            return;
        };
        let mut lines = self.lines.borrow_mut();
        if lines.is_empty() {
            *lines = break_lines(f, &self.text, w);
        }
    }

    pub(crate) fn draw(&self, c: &mut Canvas, t: &Theme, r: Rect, placeholder: &str) {
        let f = t.f.body;
        let r = Rect::new(r.x, r.y, r.w - t.m.scrollbar_w, r.h);
        // The caret stands after the last letter, inside the line.
        let w = r.w - t.m.caret_gap - t.m.caret_w;
        self.face.set(Some(f));
        if self.width.replace(w) != w {
            self.lines.borrow_mut().clear();
        }
        self.lay();
        let lines = self.lines.borrow();
        let show = (r.h / t.m.text_h).max(1) as usize;
        let at = line_of(&lines, self.caret);
        let last = lines.len().saturating_sub(show);
        let top = self
            .top
            .get()
            .min(last)
            .clamp((at + 1).saturating_sub(show), at);
        self.top.set(top);
        if self.text.is_empty() {
            let x = r.x + 2 * t.m.caret_gap + t.m.caret_w + 1;
            let hint = Rect::new(x, r.y, r.right() - x, t.m.text_h);
            widgets::text_in(c, f, hint, placeholder, t.c.muted);
        }
        for (i, l) in lines.iter().enumerate().skip(top).take(show) {
            let y = r.y + (i - top) as i32 * t.m.text_h;
            let s = &self.text[l.clone()];
            f.draw(c, r.x, y + (t.m.text_h + f.cap()) / 2, s, t.c.fg);
            if i == at {
                let x = r.x + f.measure(&self.text[l.start..self.caret]) + t.m.caret_gap;
                widgets::caret(c, t, x, y + 1, t.m.text_h - 2, true);
            }
        }
        widgets::scrollbar(c, t, r, top, show, lines.len());
    }
}

/// The line the caret is on. At a wrap it is the start of the next one.
fn line_of(lines: &[Range<usize>], caret: usize) -> usize {
    lines
        .iter()
        .rposition(|l| l.start <= caret)
        .unwrap_or_default()
}

/// The text's lines as byte ranges, wrapped at spaces to `w` pixels, and
/// inside a word wider than a line. A line's range leaves its new line
/// out; a wrapped one keeps its last space, so each byte has a place.
fn break_lines(f: Font, s: &str, w: i32) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut start = 0;
    for para in s.split('\n') {
        let end = start + para.len();
        let mut at = start;
        while f.measure(&s[at..end]) > w {
            // How much fits, then back to the last space in it.
            let mut fit = at;
            while let Some(next) = line::after(&s[..end], fit) {
                if &s[fit..next] != " " && f.measure(&s[at..next]) > w {
                    break;
                }
                fit = next;
            }
            if fit >= end {
                break;
            }
            let cut = match s[at..fit].rfind(' ') {
                Some(i) => at + i + 1,
                None if fit > at => fit,
                // Not one letter fits: take it anyway.
                None => line::after(s, at).unwrap_or(end),
            };
            out.push(at..cut);
            at = cut;
        }
        out.push(at..end);
        start = end + 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawn(a: &TextArea) -> Vec<String> {
        let t = Theme::default();
        let mut c = Canvas::new(320, 170);
        a.draw(&mut c, &t, Rect::new(10, 20, 200, 100), "");
        let l = a.lines.borrow();
        l.iter().map(|r| a.text[r.clone()].to_string()).collect()
    }

    fn typed(s: &str) -> TextArea {
        let mut a = TextArea::new();
        for c in s.chars() {
            a.key(if c == '\n' { Key::Enter } else { Key::Char(c) });
        }
        a
    }

    #[test]
    fn enter_starts_a_line_and_backspace_joins_it() {
        let mut a = typed("one\ntwo");
        assert_eq!(a.text(), "one\ntwo");
        assert_eq!(drawn(&a), ["one", "two"]);
        for _ in 0..4 {
            assert_eq!(a.key(Key::Backspace), Some(Edit::Changed));
        }
        assert_eq!(a.text(), "one");
        assert_eq!(a.key(Key::Tab), None);
    }

    #[test]
    fn a_long_line_wraps_at_spaces_and_loses_nothing() {
        let s = "the quick brown fox jumps over the lazy dog and naps in the sun";
        let a = typed(s);
        let l = drawn(&a);
        assert!(l.len() > 1, "{l:?}");
        assert_eq!(l.concat(), s);
        assert!(l[0].ends_with(' '));
        let one = "x".repeat(90);
        assert_eq!(drawn(&typed(&one)).concat(), one);
    }

    #[test]
    fn an_emoji_is_one_letter_and_never_wraps_apart() {
        let family = "👨\u{200d}👩\u{200d}👧\u{200d}👦";
        let mut a = typed(&family.repeat(30));
        let l = drawn(&a);
        assert!(l.len() > 1, "{l:?}");
        assert!(l.iter().all(|l| l.starts_with('👨') && l.ends_with('👦')));
        a.key(Key::Left);
        a.key(Key::Backspace);
        assert_eq!(a.text(), family.repeat(29));
        a.key(Key::Up);
        assert_eq!(a.caret() % family.len(), 0);
    }

    #[test]
    fn up_and_down_keep_their_column() {
        let mut a = typed("abcdefgh\nab\nabcdefgh");
        drawn(&a);
        a.key(Key::Up);
        assert_eq!(a.caret(), "abcdefgh\nab".len());
        a.key(Key::Up);
        assert_eq!(a.caret(), "abcdefgh".len(), "back out to the column");
        a.key(Key::Up);
        assert_eq!(a.caret(), 0);
        a.key(Key::Down);
        a.key(Key::Down);
        a.key(Key::Down);
        assert_eq!(a.caret(), a.text().len());
    }

    #[test]
    fn home_and_end_stay_on_the_line() {
        let mut a = typed("one\ntwo");
        a.key(Key::Other(code::HOME));
        assert_eq!(a.caret(), 4);
        a.key(Key::Left);
        a.key(Key::Other(code::HOME));
        assert_eq!(a.caret(), 0);
        a.key(Key::Other(code::END));
        assert_eq!(a.caret(), 3);
    }

    #[test]
    fn the_caret_stays_in_view() {
        let a = typed(&"line\n".repeat(40));
        drawn(&a);
        assert!(a.top.get() > 30);
        let mut a = a;
        for _ in 0..45 {
            a.key(Key::Up);
        }
        drawn(&a);
        assert_eq!(a.top.get(), 0);
    }
}
