//! The TV while the device is locked: the time, and a password field a
//! keyboard on the TV types into. Enter sends the password to the shell,
//! which checks it as its own lock screen does; the device's keys stay
//! with the device's lock screen. Pure: `real.rs` shows the card on the
//! session's lock surfaces and sends what is typed.

use gh0st_ui::canvas::Canvas;
use gh0st_ui::geom::Rect;
use gh0st_ui::icon::{self, IconSize};
use gh0st_ui::theme::{TV, Theme};
use gh0st_ui::widgets;

/// The card's size, in TV pixels: drawn on black in the TV's middle.
pub const CARD: (i32, i32) = (480, 250);
/// The longest password kept: past it, keys type nothing.
const MAX_PW: usize = 256;
/// Dots shown at most; more still count.
const MAX_DOTS: usize = 24;

const KEY_ESC: u16 = 1;
const KEY_BACKSPACE: u16 = 14;
const KEY_ENTER: u16 = 28;
const KEY_KPENTER: u16 = 96;
const KEY_LEFTSHIFT: u16 = 42;
const KEY_RIGHTSHIFT: u16 = 54;
const KEY_CAPSLOCK: u16 = 58;

#[derive(Debug, Clone, PartialEq)]
pub enum State {
    Typing,
    /// Sent; the shell is checking.
    Checking,
    /// Wrong, and the next try counts after this many seconds.
    Refused(u64),
}

/// What a key asks for.
#[derive(Debug, PartialEq)]
pub enum Act {
    None,
    Redraw,
    /// Send this password; wipe it after.
    Submit(Vec<u8>),
}

pub struct LockScreen {
    pw: Vec<u8>,
    shift: bool,
    caps: bool,
    pub state: State,
    /// The device asks a password; without one, Enter unlocks.
    password: bool,
    pub clock: String,
    pub date: String,
}

/// The character a key types on a US keymap, as the session's keyboards
/// have: `(plain, shifted)` by Linux code.
fn us(code: u16, shift: bool) -> Option<u8> {
    const ROWS: [(u16, &[u8], &[u8]); 4] = [
        (2, b"1234567890-=", b"!@#$%^&*()_+"),
        (16, b"qwertyuiop[]", b"QWERTYUIOP{}"),
        (30, b"asdfghjkl;'`", b"ASDFGHJKL:\"~"),
        (43, b"\\zxcvbnm,./", b"|ZXCVBNM<>?"),
    ];
    if code == 57 {
        return Some(b' ');
    }
    ROWS.iter().find_map(|&(first, plain, shifted)| {
        let i = code.checked_sub(first)? as usize;
        if shift {
            shifted.get(i).copied()
        } else {
            plain.get(i).copied()
        }
    })
}

impl LockScreen {
    pub fn new(password: bool, clock: String, date: String) -> LockScreen {
        LockScreen {
            pw: Vec::new(),
            shift: false,
            caps: false,
            state: State::Typing,
            password,
            clock,
            date,
        }
    }

    fn wipe(&mut self) {
        self.pw.fill(0);
        self.pw.clear();
    }

    pub fn key(&mut self, code: u16, down: bool) -> Act {
        match code {
            KEY_LEFTSHIFT | KEY_RIGHTSHIFT => {
                self.shift = down;
                return Act::None;
            }
            KEY_CAPSLOCK if down => {
                self.caps = !self.caps;
                return Act::None;
            }
            _ => {}
        }
        if !down || self.state == State::Checking {
            return Act::None;
        }
        // A key after a refusal starts again, whatever the wait: the shell
        // refuses too early a try itself.
        if matches!(self.state, State::Refused(_)) {
            self.state = State::Typing;
        }
        match code {
            KEY_ENTER | KEY_KPENTER => {
                if self.password && self.pw.is_empty() {
                    return Act::Redraw;
                }
                self.state = State::Checking;
                let pw = std::mem::take(&mut self.pw);
                Act::Submit(pw)
            }
            KEY_BACKSPACE => {
                if let Some(b) = self.pw.last_mut() {
                    *b = 0;
                }
                self.pw.pop();
                Act::Redraw
            }
            KEY_ESC => {
                self.wipe();
                Act::Redraw
            }
            _ => {
                let letter = (16..=25).contains(&code)
                    || (30..=38).contains(&code)
                    || (44..=50).contains(&code);
                let shift = self.shift ^ (self.caps && letter);
                match us(code, shift) {
                    Some(b) if self.password && self.pw.len() < MAX_PW => {
                        self.pw.push(b);
                        Act::Redraw
                    }
                    _ => Act::None,
                }
            }
        }
    }

    /// The shell said no: a wrong password, or wait `wait_ms`.
    pub fn refused(&mut self, wait_ms: u64) {
        self.wipe();
        self.state = State::Refused(wait_ms.div_ceil(1000));
    }

    pub fn draw(&self, c: &mut Canvas, t: &Theme) {
        let (w, h) = CARD;
        let full = Rect::new(0, 0, w, h);
        let pad = TV.section;
        c.clear(full, t.c.bg);
        c.stroke_round_rect(full, TV.radius, t.c.border);
        // The time, the date under it. The big face, as a 12-hour clock
        // has letters the clock face lacks.
        let time = Rect::new(pad, pad, w - 2 * pad, 48);
        widgets::text_centre(c, t.f.big, time, &self.clock, t.c.fg);
        let date = Rect::new(pad, time.bottom(), w - 2 * pad, TV.menu_row);
        widgets::text_centre(c, TV.text, date, &self.date, t.c.soft());
        // The field: a dot a character, the caret after.
        let fw = w - 4 * pad;
        let field = Rect::new(2 * pad, date.bottom() + TV.section, fw, TV.menu_row + 6);
        c.round_rect(field, TV.radius, t.c.surface);
        let (_, iy) = field.centre(TV.icon, TV.icon);
        icon::draw(c, "lock", IconSize::Bar, field.x + TV.pad, iy, t.c.muted);
        let x0 = field.x + TV.pad * 2 + TV.icon;
        let cy = (field.y + field.h / 2) as f32;
        if self.password {
            let n = self.pw.len().min(MAX_DOTS);
            for i in 0..n {
                c.circle((x0 + 5 + i as i32 * 13) as f32, cy, 4.0, t.c.fg);
            }
            if self.state == State::Typing {
                let cx = x0 + n as i32 * 13 + 2;
                c.fill(
                    Rect::new(cx, field.y + field.h / 4, 2, field.h / 2),
                    t.c.accent,
                );
            }
        } else {
            let r = Rect::new(x0, field.y, field.right() - x0 - TV.pad, field.h);
            widgets::text_in(
                c,
                TV.text,
                r,
                gh0st_core::i18n::tr("No password set"),
                t.c.muted,
            );
        }
        // What to do, or what came of the last try.
        let (line, ink) = match (&self.state, self.password) {
            (State::Checking, _) => (gh0st_core::i18n::tr("Checking").to_string(), t.c.soft()),
            (State::Refused(0), _) => (
                gh0st_core::i18n::tr("Wrong password").to_string(),
                t.c.critical,
            ),
            (State::Refused(s), _) => (
                gh0st_core::i18n::tr_arg("Too many tries: wait {secs} s", "{secs}", s),
                t.c.critical,
            ),
            (State::Typing, true) => (
                gh0st_core::i18n::tr("Type the password on a keyboard here, then Enter")
                    .to_string(),
                t.c.muted,
            ),
            (State::Typing, false) => {
                (gh0st_core::i18n::tr("Enter unlocks").to_string(), t.c.muted)
            }
        };
        let msg = Rect::new(pad, field.bottom() + TV.gap * 2, w - 2 * pad, TV.menu_row);
        widgets::text_centre(c, TV.text, msg, &line, ink);
    }
}

impl Drop for LockScreen {
    fn drop(&mut self) {
        self.wipe();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(l: &mut LockScreen, codes: &[u16]) {
        for &c in codes {
            l.key(c, true);
            l.key(c, false);
        }
    }

    #[test]
    fn keys_type_us_characters_shift_and_caps_included() {
        let mut l = LockScreen::new(true, "18:42".into(), "Saturday".into());
        typed(&mut l, &[30, 2]); // a1
        l.key(KEY_LEFTSHIFT, true);
        typed(&mut l, &[30, 2, 53]); // A!?
        l.key(KEY_LEFTSHIFT, false);
        typed(&mut l, &[KEY_CAPSLOCK, 30, 2, 57]); // A1 and a space
        assert_eq!(l.pw, b"a1A!?A1 ");
        typed(&mut l, &[KEY_BACKSPACE]);
        assert_eq!(l.pw, b"a1A!?A1");
        l.key(KEY_ENTER, true);
        assert_eq!(l.state, State::Checking);
        assert!(l.pw.is_empty(), "sent, not kept");
    }

    #[test]
    fn enter_sends_once_and_a_refusal_starts_again() {
        let mut l = LockScreen::new(true, String::new(), String::new());
        assert_eq!(
            l.key(KEY_ENTER, true),
            Act::Redraw,
            "nothing typed: nothing sent"
        );
        typed(&mut l, &[25]);
        assert_eq!(l.key(KEY_ENTER, true), Act::Submit(b"p".to_vec()));
        assert_eq!(l.key(30, true), Act::None, "checking: keys wait");
        l.refused(30_000);
        assert_eq!(l.state, State::Refused(30));
        typed(&mut l, &[30]);
        assert_eq!(l.state, State::Typing);
        assert_eq!(l.pw, b"a");
    }

    #[test]
    fn without_a_password_enter_alone_unlocks() {
        let mut l = LockScreen::new(false, String::new(), String::new());
        typed(&mut l, &[30]);
        assert!(l.pw.is_empty());
        assert_eq!(l.key(KEY_ENTER, true), Act::Submit(Vec::new()));
    }

    #[test]
    fn the_card_keeps_the_design_rules() {
        gh0st_ui::lint::start();
        for p in gh0st_ui::theme::PALETTES {
            let t = Theme::new(*p);
            let mut c = Canvas::new(CARD.0, CARD.1);
            let mut l = LockScreen::new(true, "18:42".into(), "Saturday 28 November".into());
            typed(&mut l, &[30, 31, 32]);
            l.draw(&mut c, &t);
            l.refused(60_000);
            l.draw(&mut c, &t);
            LockScreen::new(false, "18:42".into(), String::new()).draw(&mut c, &t);
        }
        let found = gh0st_ui::lint::take();
        gh0st_ui::lint::stop();
        assert!(found.is_empty(), "{found:#?}");
    }
}
