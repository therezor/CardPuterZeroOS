//! The shell's mouse, as a desktop's: one cursor, in the panel driver's top
//! overlay slot, over the app, the bar, banners and toasts. Its moves keep
//! to the panel's refresh, with a deadline only while one waits, so a
//! still mouse wakes nothing. Which press a release ends is kept here too:
//! a release goes where its press went, wherever the pointer is.

use gh0st_core::keys::code;
use gh0st_ui::Rect;
use gh0st_ui::display::Display;
use gh0st_ui::fb::CURSOR_SLOT;
use gh0st_ui::theme::Theme;
use gh0st_ui::widgets::{self, BarSpot};

/// The least time between two moves of the cursor: the panel refreshes
/// every 19.76 ms.
pub const FRAME_MS: u64 = 20;

/// What a press landed on: its release, or its cancel, goes there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    /// Forwarded to the app with this group, which hears the rest.
    App(i32),
    /// The top bar the shell draws.
    Bar(BarSpot),
    /// Home's item, selected by the press: the release on it opens it.
    Item(usize),
    /// The switcher's card, as `Item`.
    Card(usize),
    /// A notification's row, as `Item`.
    Notice(usize),
    /// A row of home's menu, selected by the press: the release on it runs
    /// it, as Enter.
    MenuRow(usize),
    /// A row of a choice's full list, over the menu, as `MenuRow`.
    PickRow(usize),
    /// A chip: its key is down until the release.
    Key(u16),
    /// It woke the screen, or landed on nothing.
    Nothing,
}

/// The cursor: where it is, and what the driver shows.
pub struct Cursor {
    at: (i32, i32),
    /// A mouse moved since the last key, or an app's keys hold it.
    shown: bool,
    /// Where the front app's keys hold it.
    steered: Option<(i32, i32)>,
    /// Where slot 2 shows it now.
    drawn: Option<(i32, i32)>,
    /// When slot 2 last changed, for the pacing.
    set_at: u64,
    /// The driver has slot 2. Without it a mouse can't be aimed, so only
    /// a touch works.
    pub works: bool,
}

impl Cursor {
    pub fn new(works: bool) -> Cursor {
        Cursor {
            at: (0, 0),
            shown: false,
            steered: None,
            drawn: None,
            set_at: 0,
            works,
        }
    }

    /// The mouse is at `(x, y)`: the cursor shows there.
    pub fn to(&mut self, x: i32, y: i32) {
        self.at = (x, y);
        self.shown = true;
        if self.steered.is_some() {
            self.steered = Some(self.at);
        }
    }

    /// The front app's keys hold it at `at`, or no app's do. True when that
    /// moved it: the mouse goes on from there.
    pub fn steer(&mut self, at: Option<(i32, i32)>) -> bool {
        if at == self.steered {
            return false;
        }
        self.steered = at;
        let Some((x, y)) = at else {
            self.shown = false;
            return false;
        };
        let moved = self.at != (x, y);
        self.to(x, y);
        moved
    }

    /// A key was pressed: the cursor goes until the mouse moves, unless
    /// keys are what moves it.
    pub fn key(&mut self) {
        self.shown = self.steered.is_some();
    }

    /// Where the pointer last was.
    pub fn at(&self) -> (i32, i32) {
        self.at
    }

    /// It goes until something moves it.
    pub fn hide(&mut self) {
        self.shown = false;
    }

    /// Where it should show, if the screen in front takes it.
    pub fn wanted(&self, visible: bool) -> Option<(i32, i32)> {
        (self.works && self.shown && visible).then_some(self.at)
    }

    /// Slot 2 should change now: a move a frame after the last, a hide at
    /// once.
    pub fn due(&self, want: Option<(i32, i32)>, now: u64) -> bool {
        want != self.drawn && (want.is_none() || now >= self.set_at + FRAME_MS)
    }

    /// When a waiting move is due; None while nothing waits.
    pub fn next_at(&self, want: Option<(i32, i32)>) -> Option<u64> {
        (want.is_some() && want != self.drawn).then_some(self.set_at + FRAME_MS)
    }

    /// Sets slot 2 to `want`. A set the driver refuses means it has no
    /// cursor to give: false, and the cursor stops.
    pub fn apply(
        &mut self,
        d: &mut dyn Display,
        screen: Rect,
        want: Option<(i32, i32)>,
        now: u64,
    ) -> bool {
        self.set_at = now;
        self.drawn = want;
        let Some((x, y)) = want else {
            d.overlay_clear(CURSOR_SLOT);
            return true;
        };
        let set = widgets::cursor_image(x, y, screen)
            .is_some_and(|(r, px, mask)| d.overlay_set(CURSOR_SLOT, r, &px, Some(&mask)));
        if !set {
            self.works = false;
            self.drawn = None;
            d.overlay_clear(CURSOR_SLOT);
        }
        set
    }
}

/// The key of the chip under `(x, y)` in the bottom bar: a slot is its
/// key's whole width, as the SDK marks it.
pub fn chip_key(t: &Theme, x: i32, y: i32) -> Option<u16> {
    if y < t.m.height - t.m.hint_h || y >= t.m.height {
        return None;
    }
    let pitch = t.m.softkey_x[1] - t.m.softkey_x[0];
    let i =
        t.m.softkey_x
            .iter()
            .position(|&cx| (cx - pitch / 2..cx - pitch / 2 + pitch).contains(&x))?;
    // KEY_4 is 5: the chips sit over 4 to 8.
    Some(code_of_digit(4 + i as u16))
}

fn code_of_digit(d: u16) -> u16 {
    match d {
        0 => 11,
        d => d + 1,
    }
}

/// The arrow a wheel notch taps: `across` for a strip that runs left to
/// right.
pub fn wheel_key(notches: i32, across: bool) -> u16 {
    match (notches > 0, across) {
        (true, true) => code::RIGHT,
        (false, true) => code::LEFT,
        (true, false) => code::DOWN,
        (false, false) => code::UP,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gh0st_ui::display::Frames;

    #[test]
    fn a_move_waits_for_the_frame_and_a_still_mouse_waits_for_nothing() {
        let dir = std::env::temp_dir().join(format!("gh0st-cursor-{}", std::process::id()));
        let mut d = Frames::composited(dir.clone(), 320, 170).unwrap();
        let screen = Rect::new(0, 0, 320, 170);
        let mut c = Cursor::new(true);
        assert_eq!(c.wanted(true), None, "no mouse yet");
        assert_eq!(c.next_at(c.wanted(true)), None);
        c.to(10, 10);
        let want = c.wanted(true);
        assert!(c.due(want, 100), "the first move shows at once");
        assert!(c.apply(&mut d, screen, want, 100));
        assert_eq!(c.next_at(c.wanted(true)), None, "shown where it is");
        c.to(50, 60);
        let want = c.wanted(true);
        assert!(!c.due(want, 105), "within a frame of the last");
        assert_eq!(c.next_at(want), Some(100 + FRAME_MS));
        assert!(c.due(want, 120));
        c.apply(&mut d, screen, want, 120);
        assert_eq!(d.shown().get(51, 63), gh0st_ui::theme::CURSOR_FILL);
        // A key hides it at once, with no frame to wait for.
        c.hide();
        let want = c.wanted(true);
        assert!(c.due(want, 121));
        c.apply(&mut d, screen, want, 121);
        assert_ne!(d.shown().get(51, 63), gh0st_ui::theme::CURSOR_FILL);
        assert_eq!(c.next_at(c.wanted(true)), None);
        // Over a stock app it hides, and shows again past it.
        c.to(5, 5);
        assert_eq!(c.wanted(false), None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn keys_that_steer_it_keep_it_and_the_mouse_carries_on() {
        let mut c = Cursor::new(true);
        c.key();
        assert_eq!(c.wanted(true), None);
        assert!(c.steer(Some((40, 50))), "the mouse goes on from there");
        c.key();
        assert_eq!(c.wanted(true), Some((40, 50)), "a key leaves it");
        c.to(60, 50);
        assert!(!c.steer(Some((60, 50))), "the app has heard of the move");
        assert!(!c.steer(None));
        assert_eq!(c.wanted(true), None, "let go of");
        c.to(61, 50);
        assert_eq!(c.wanted(true), Some((61, 50)), "until a mouse moves");
    }

    #[test]
    fn a_driver_without_slot_2_stops_the_cursor() {
        let dir = std::env::temp_dir().join(format!("gh0st-cursor-m5-{}", std::process::id()));
        let mut d = Frames::new(dir.clone(), 320, 170).unwrap();
        let mut c = Cursor::new(true);
        c.to(10, 10);
        let want = c.wanted(true);
        assert!(!c.apply(&mut d, Rect::new(0, 0, 320, 170), want, 0));
        assert!(!c.works);
        assert_eq!(c.wanted(true), None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn chips_are_their_keys_and_the_wheel_its_arrows() {
        let t = Theme::new(gh0st_ui::theme::PALETTES[0]);
        let y = t.m.height - t.m.hint_h / 2;
        assert_eq!(chip_key(&t, t.m.softkey_x[0], y), Some(5), "KEY_4");
        assert_eq!(chip_key(&t, t.m.softkey_x[4], y), Some(9), "KEY_8");
        assert_eq!(chip_key(&t, t.m.softkey_x[2], 40), None, "not the body");
        assert_eq!(wheel_key(2, false), code::DOWN);
        assert_eq!(wheel_key(-1, true), code::LEFT);
    }
}
