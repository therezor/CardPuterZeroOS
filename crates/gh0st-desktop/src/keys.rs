//! What the device's keys become on the TV. The session reads a US keymap, so a
//! key the device's own symbol layer gives another character (Sym then A
//! is `;` on code 79, keypad 1 in US) goes as the US key for that
//! character. Mouse mode turns the arrows and a few keys into the pointer.

use gh0st_core::keys::code;

/// Keys the OS keeps: Fn and Sym, help, the volume, mute, brightness,
/// SysRq and screenshot keys. They never reach the TV. Home (Fn+K) does.
pub fn kept_back(c: u16) -> bool {
    matches!(
        c,
        code::FN
            | code::FN_M5
            | code::SYM_M5
            | code::HELP
            | code::MUTE
            | code::VOLUMEDOWN
            | code::VOLUMEUP
            | code::BRIGHTNESSDOWN
            | code::BRIGHTNESSUP
            | code::SYSRQ
            | code::PRINT
    )
}

pub fn is_modifier(c: u16) -> bool {
    matches!(c, 29 | 97 | 42 | 54 | 56 | 100 | 125 | 126)
}

const SHIFT: u16 = 42;

/// The US keyboard: first code, then its keys plain and with Shift.
const US: &[(u16, &str, &str)] = &[
    (2, "1234567890-=", "!@#$%^&*()_+"),
    (16, "qwertyuiop[]", "QWERTYUIOP{}"),
    (30, "asdfghjkl;'`", "ASDFGHJKL:\"~"),
    (43, "\\zxcvbnm,./", "|ZXCVBNM<>?"),
];

/// What a US keymap types for `code`.
pub fn us_char(code: u16, shift: bool) -> Option<char> {
    if code == code::SPACE {
        return Some(' ');
    }
    US.iter().find_map(|&(first, plain, shifted)| {
        let i = code.checked_sub(first)? as usize;
        (if shift { shifted } else { plain }).chars().nth(i)
    })
}

/// The US key that types `c`, and whether it needs Shift.
pub fn us_key(c: char) -> Option<(u16, bool)> {
    if c == ' ' {
        return Some((code::SPACE, false));
    }
    US.iter().find_map(|&(first, plain, shifted)| {
        if let Some(i) = plain.chars().position(|p| p == c) {
            return Some((first + i as u16, false));
        }
        shifted
            .chars()
            .position(|p| p == c)
            .map(|i| (first + i as u16, true))
    })
}

/// A key press as the TV gets it: the codes to press in order, released in
/// reverse when the device key comes up.
#[derive(Debug, Clone, PartialEq)]
pub enum Send {
    /// Nothing: a key the OS keeps.
    None,
    /// The key as it is.
    Same(u16),
    /// Another key for the same character, with Shift pressed around it
    /// (`shift` Some(true)) or let go around it (Some(false)).
    Translated { code: u16, shift: Option<bool> },
}

/// What a device key press becomes. `text` is the character the device
/// types for it, `shift_held` whether Shift is down on the TV now.
pub fn translate(code: u16, text: Option<char>, shift_held: bool) -> Send {
    if kept_back(code) {
        return Send::None;
    }
    if is_modifier(code) {
        return Send::Same(code);
    }
    let Some(c) = text else {
        return Send::Same(code);
    };
    if us_char(code, shift_held) == Some(c) {
        return Send::Same(code);
    }
    match us_key(c) {
        Some((k, need)) => Send::Translated {
            code: k,
            shift: (need != shift_held).then_some(need),
        },
        None => Send::Same(code),
    }
}

/// Codes to press (true) or let go (false), in order.
pub type Strokes = Vec<(u16, bool)>;

/// The codes to press for a translated key, and to release after, in
/// order: Shift around the key when its state must change.
pub fn presses(code: u16, shift: Option<bool>) -> (Strokes, Strokes) {
    match shift {
        Some(true) => (
            vec![(SHIFT, true), (code, true)],
            vec![(code, false), (SHIFT, false)],
        ),
        Some(false) => (
            vec![(SHIFT, false), (code, true)],
            vec![(code, false), (SHIFT, true)],
        ),
        None => (vec![(code, true)], vec![(code, false)]),
    }
}

/// What a key does in mouse mode.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mouse {
    Move(i32, i32),
    Button(u32),
    Scroll(i32),
    Nothing,
}

/// Mouse mode: the arrows (and bare F, Z, X, C) move, Enter clicks, Space
/// right-clicks, Backspace middle-clicks, PgUp and PgDn scroll.
pub fn mouse(code: u16) -> Mouse {
    match code {
        code::UP | 33 => Mouse::Move(0, -1),
        code::DOWN | 45 => Mouse::Move(0, 1),
        code::LEFT | 44 => Mouse::Move(-1, 0),
        code::RIGHT | 46 => Mouse::Move(1, 0),
        code::ENTER => Mouse::Button(gh0st_wayland::desktop::BTN_LEFT),
        code::SPACE => Mouse::Button(gh0st_wayland::desktop::BTN_RIGHT),
        code::BACKSPACE => Mouse::Button(gh0st_wayland::desktop::BTN_MIDDLE),
        code::PAGEUP => Mouse::Scroll(-1),
        code::PAGEDOWN => Mouse::Scroll(1),
        _ => Mouse::Nothing,
    }
}

/// Pixels a move key covers on its `n`th repeat: slow for aiming, then
/// faster the longer it is held.
pub fn speed(n: u32) -> f64 {
    (6.0 + 4.0 * n as f64).min(48.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_and_digits_go_as_they_are() {
        assert_eq!(translate(30, Some('a'), false), Send::Same(30));
        assert_eq!(translate(30, Some('A'), true), Send::Same(30));
        assert_eq!(translate(2, Some('!'), true), Send::Same(2));
        assert_eq!(translate(28, None, false), Send::Same(28));
    }

    #[test]
    fn a_symbol_layer_key_goes_as_the_us_key_for_its_character() {
        // Sym then A: code 79 typing ';'.
        assert_eq!(
            translate(79, Some(';'), false),
            Send::Translated {
                code: 39,
                shift: None
            }
        );
        // A character that needs Shift while none is held.
        assert_eq!(
            translate(79, Some(':'), false),
            Send::Translated {
                code: 39,
                shift: Some(true)
            }
        );
        // One that needs none while Shift is held.
        assert_eq!(
            translate(79, Some(';'), true),
            Send::Translated {
                code: 39,
                shift: Some(false)
            }
        );
    }

    #[test]
    fn the_os_keeps_its_keys() {
        for c in [
            code::FN_M5,
            code::SYM_M5,
            code::HELP,
            code::VOLUMEUP,
            code::MUTE,
        ] {
            assert_eq!(translate(c, None, false), Send::None);
        }
        assert_eq!(translate(42, None, false), Send::Same(42));
        assert_eq!(translate(code::HOME, None, false), Send::Same(code::HOME));
    }

    #[test]
    fn us_table_round_trips() {
        for c in "abcxyz0123456789-=[];'`\\,./ ".chars() {
            let (k, s) = us_key(c).unwrap();
            assert_eq!(us_char(k, s), Some(c), "{c}");
        }
        for c in "!@#$%^&*()_+{}:\"~|<>?QZ".chars() {
            let (k, s) = us_key(c).unwrap();
            assert!(s);
            assert_eq!(us_char(k, true), Some(c), "{c}");
        }
    }

    #[test]
    fn shift_goes_around_a_translated_key() {
        let (down, up) = presses(39, Some(true));
        assert_eq!(down, vec![(42, true), (39, true)]);
        assert_eq!(up, vec![(39, false), (42, false)]);
    }

    #[test]
    fn mouse_keys_and_their_speed() {
        assert_eq!(mouse(code::UP), Mouse::Move(0, -1));
        assert_eq!(mouse(46), Mouse::Move(1, 0));
        assert_eq!(mouse(30), Mouse::Nothing);
        assert!(speed(0) < speed(5) && speed(100) == 48.0);
    }
}
