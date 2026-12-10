//! Keys as an app reads them. The SDK turns raw evdev codes into these, with
//! the CardputerZero's layers already applied.

use gh0st_core::keys::{self, State, code};

/// The input code of digit key `n` (0 to 9), as a chip's key sends it.
pub(crate) fn digit_code(n: u8) -> u16 {
    match n {
        0 => 11,
        n => n as u16 + 1,
    }
}

/// One key press. Held keys repeat as more presses of the same key; the SDK
/// sends releases to no one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Key {
    /// Fn+F, or F when the page is not typing.
    Up,
    /// Fn+X, or X when the page is not typing.
    Down,
    /// Fn+Z, or Z when the page is not typing.
    Left,
    /// Fn+C, or C when the page is not typing.
    Right,
    Enter,
    /// Esc, or 4 when not typing, as template apps have it. The SDK goes
    /// back a page on it unless [`Page::back`] says no. It never closes the
    /// first page: Esc held 3 s, the shell closes the app.
    ///
    /// [`Page::back`]: crate::Page::back
    Back,
    Tab,
    Backspace,
    Delete,
    /// A number key 5 to 7 under a chip the page shows.
    Soft(u8),
    /// A typed character, with Shift, Caps and the Sym layer applied.
    Char(char),
    /// Ctrl and a letter or digit: `Ctrl('s')`.
    Ctrl(char),
    /// Alt and a letter or digit.
    Alt(char),
    /// Any other key, by Linux input code. The brightness and volume keys
    /// arrive here after the OS has acted on them, and Alt on its own while
    /// the page is typing: it shows or hides a password.
    Other(u16),
}

/// Input codes for [`Key::Other`].
pub use gh0st_core::keys::code as codes;

/// Maps a raw key to what the page sees. `typing` keeps letters and digits as
/// characters; `chips` says which of keys 4 to 7 have a chip. Without one,
/// 4 is Back, as in the template.
pub(crate) fn map(raw: &keys::Key, typing: bool, chips: [bool; 4]) -> Option<Key> {
    if raw.state == State::Release {
        return None;
    }
    if matches!(raw.code, code::LEFTALT | code::RIGHTALT) {
        let bare = raw.state == State::Press && !raw.ctrl && !raw.fn_;
        return (typing && bare).then_some(Key::Other(raw.code));
    }
    if is_modifier(raw.code) {
        return None;
    }
    let repeat = raw.state == State::Repeat;
    if let Some(nav) = raw.nav(!typing && !raw.ctrl && !raw.alt) {
        return Some(match nav {
            keys::Nav::Up => Key::Up,
            keys::Nav::Down => Key::Down,
            keys::Nav::Left => Key::Left,
            keys::Nav::Right => Key::Right,
        });
    }
    // A key script's Fn and a letter stand for the driver's key.
    let key = match keys::layered(raw) {
        code::ESC => Key::Back,
        code::ENTER => Key::Enter,
        code::TAB => Key::Tab,
        code::BACKSPACE => Key::Backspace,
        code::DELETE => Key::Delete,
        c if c != raw.code => Key::Other(c),
        c if raw.ctrl => Key::Ctrl(keys::base_char(c)?),
        c if raw.alt => Key::Alt(keys::base_char(c)?),
        c => match raw.ch {
            Some(d @ '4'..='7') if !typing && chips[(d as u8 - b'4') as usize] => {
                Key::Soft(d as u8 - b'0')
            }
            Some('4') if !typing => Key::Back,
            Some(ch) => Key::Char(ch),
            None => Key::Other(c),
        },
    };
    let repeats = matches!(key, Key::Backspace | Key::Delete | Key::Char(_));
    (!repeat || repeats).then_some(key)
}

fn is_modifier(c: u16) -> bool {
    matches!(
        c,
        code::LEFTSHIFT
            | code::RIGHTSHIFT
            | code::LEFTCTRL
            | code::RIGHTCTRL
            | code::LEFTALT
            | code::RIGHTALT
            | code::CAPSLOCK
            | code::FN
            | code::FN_M5
            | code::SYM_M5
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use gh0st_core::keys::Keyboard;

    fn press(kb: &mut Keyboard, c: u16) -> keys::Key {
        kb.event(c, 1, 0).unwrap()
    }

    #[test]
    fn alt_alone_reaches_a_typing_page_only() {
        let mut kb = Keyboard::new(Vec::new());
        let alt = press(&mut kb, code::LEFTALT);
        assert_eq!(map(&alt, true, [false; 4]), Some(Key::Other(code::LEFTALT)));
        assert_eq!(map(&alt, false, [false; 4]), None);
        let x = press(&mut kb, code::X);
        assert_eq!(map(&x, true, [false; 4]), Some(Key::Alt('x')));
    }

    #[test]
    fn a_scripts_fn_letter_is_the_drivers_key_on_a_typing_page() {
        let mut kb = Keyboard::new(Vec::new());
        kb.event(code::FN, 1, 0);
        let n = press(&mut kb, 49);
        assert_eq!(map(&n, true, [false; 4]), Some(Key::Other(code::END)));
        let bksp = press(&mut kb, code::BACKSPACE);
        assert_eq!(map(&bksp, true, [false; 4]), Some(Key::Delete));
        let z = press(&mut kb, code::Z);
        assert_eq!(map(&z, true, [false; 4]), Some(Key::Left));
        // The device's own Fn+K: Home, with Fn still down.
        let home = press(&mut kb, code::HOME);
        assert_eq!(map(&home, true, [false; 4]), Some(Key::Other(code::HOME)));
        assert_eq!(map(&home, false, [false; 4]), Some(Key::Other(code::HOME)));
    }

    #[test]
    fn letters_move_unless_typing() {
        let mut kb = Keyboard::new(Vec::new());
        let x = press(&mut kb, code::X);
        assert_eq!(map(&x, false, [false; 4]), Some(Key::Down));
        assert_eq!(map(&x, true, [false; 4]), Some(Key::Char('x')));
    }

    #[test]
    fn digits_run_chips_only_where_one_shows_and_four_is_esc() {
        let mut kb = Keyboard::new(Vec::new());
        let six = press(&mut kb, 7);
        let chips = [false, false, true, false];
        assert_eq!(map(&six, false, chips), Some(Key::Soft(6)));
        assert_eq!(map(&six, true, chips), Some(Key::Char('6')));
        let five = press(&mut kb, 6);
        assert_eq!(map(&five, false, chips), Some(Key::Char('5')));
        let four = press(&mut kb, 5);
        assert_eq!(map(&four, false, chips), Some(Key::Back));
        assert_eq!(map(&four, true, chips), Some(Key::Char('4')));
        // A page with a chip on 4 takes the key; Esc stays Back.
        let chips = [true, false, true, false];
        assert_eq!(map(&four, false, chips), Some(Key::Soft(4)));
    }

    #[test]
    fn ctrl_letters_and_esc() {
        let mut kb = Keyboard::new(Vec::new());
        press(&mut kb, code::LEFTCTRL);
        let s = press(&mut kb, 31);
        assert_eq!(map(&s, false, [false; 4]), Some(Key::Ctrl('s')));
        let esc = press(&mut kb, code::ESC);
        assert_eq!(map(&esc, false, [false; 4]), Some(Key::Back));
    }
}
