//! A label too long for the selected row slides once to show its end, then
//! rests on its ellipsis again. Only the selected row slides, so one slot
//! holds the one label sliding. The program that draws keeps the slot and
//! wakes for it: no wake once the slide is over.

use crate::geom::Rect;
use crate::theme::Theme;
use std::cell::Cell;

/// Still, as cut, after the row is selected: a quick pass over a list
/// starts nothing.
pub const PAUSE_MS: u64 = 1000;
/// Still at the end, to read it.
pub const HOLD_MS: u64 = 1200;
/// The longest slide: a very long label steps more than a pixel a frame.
pub const MAX_SLIDE_MS: u64 = 6000;
/// The least time between two frames of a slide.
pub const FRAME_MS: u64 = 33;

/// How far a label `over` px too long has slid `ms` after it was selected,
/// at `px_s`, and in how many ms that changes. `None`: back at rest, for
/// good.
pub fn slide(px_s: i32, over: i32, ms: u64) -> (i32, Option<u64>) {
    if over <= 0 {
        return (0, None);
    }
    let over = over as u64;
    let travel = (over * 1000 / px_s.max(1) as u64).clamp(1, MAX_SLIDE_MS);
    let Some(t) = ms.checked_sub(PAUSE_MS) else {
        return (0, Some(PAUSE_MS - ms));
    };
    if t < travel {
        let dx = over * t / travel;
        // When the next pixel is reached.
        let next = ((dx + 1) * travel).div_ceil(over);
        return (dx as i32, Some((next - t).max(FRAME_MS)));
    }
    if t < travel + HOLD_MS {
        return (over as i32, Some(travel + HOLD_MS - t));
    }
    (0, None)
}

/// The one label sliding. A frame asks it how far a label has slid, by
/// its text and box: a new one starts from rest.
#[derive(Debug, Default)]
pub struct Marquee {
    now: Cell<u64>,
    /// The label, by a hash of its text and box, and when it was first
    /// drawn.
    label: Cell<Option<(u64, u64)>>,
    asked: Cell<bool>,
    next: Cell<Option<u64>>,
}

impl Marquee {
    /// A frame starts, at `now` ms.
    pub fn begin(&self, now: u64) {
        self.now.set(now);
        self.asked.set(false);
        self.next.set(None);
    }

    /// How far `s`, `over` px too long for its box at `r`, has slid. The
    /// first label a frame asks for is the one that slides: another, as
    /// in a second list beside the first, stays at rest.
    pub fn offset(&self, t: &Theme, s: &str, r: Rect, over: i32) -> i32 {
        let key = hash(s, r);
        let now = self.now.get();
        if self.asked.get() && self.label.get().is_none_or(|(k, _)| k != key) {
            return 0;
        }
        let since = match self.label.get() {
            Some((k, since)) if k == key => since,
            _ => {
                self.label.set(Some((key, now)));
                now
            }
        };
        self.asked.set(true);
        let (dx, next) = slide(t.m.marquee_px_s, over, now.saturating_sub(since));
        self.next.set(next.map(|ms| now + ms));
        dx
    }

    /// The frame is drawn. A label it didn't draw is forgotten, so it
    /// starts from rest when it comes back.
    pub fn end(&self) {
        if !self.asked.get() {
            self.label.set(None);
            self.next.set(None);
        }
    }

    /// When the label next moves, for the event loop's deadline.
    pub fn next_at(&self) -> Option<u64> {
        self.next.get()
    }

    /// True once the label is due to move, and then not until the next
    /// frame asks again.
    pub fn take_due(&self, now: u64) -> bool {
        match self.next.get() {
            Some(at) if now >= at => {
                self.next.set(None);
                true
            }
            _ => false,
        }
    }

    /// Forgets the label: it starts from rest the next time it is drawn.
    /// True when there was one: draw again now, or it stops part way, or
    /// starts over at some later frame.
    pub fn reset(&self) -> bool {
        self.next.set(None);
        self.label.take().is_some()
    }
}

/// FNV-1a over the text and where it stands.
fn hash(s: &str, r: Rect) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let at = [r.x, r.y, r.w].map(|v| v.to_le_bytes());
    for b in s.bytes().chain(at.iter().flatten().copied()) {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slide_pauses_moves_holds_then_rests() {
        assert_eq!(slide(30, 0, 0), (0, None), "a label that fits");
        assert_eq!(slide(30, 60, 0), (0, Some(PAUSE_MS)));
        assert_eq!(slide(30, 60, 999), (0, Some(1)));
        assert_eq!(slide(30, 60, PAUSE_MS).0, 0);
        assert_eq!(slide(30, 60, PAUSE_MS + 1000).0, 30, "30 px a second");
        assert_eq!(slide(30, 60, PAUSE_MS + 2000), (60, Some(HOLD_MS)));
        assert_eq!(slide(30, 60, PAUSE_MS + 2000 + HOLD_MS), (0, None));
    }

    /// The wakes one slide costs: every one is later than the last.
    fn wakes(over: i32) -> u32 {
        let (mut ms, mut n) = (0, 0);
        while let (_, Some(d)) = slide(30, over, ms) {
            assert!(d > 0);
            ms += d;
            n += 1;
        }
        n
    }

    #[test]
    fn a_slide_wakes_about_once_a_pixel_and_a_long_one_is_capped() {
        assert_eq!(wakes(60), 62, "the pause, 60 pixels, the hold");
        let long = wakes(2000);
        assert!(long <= (MAX_SLIDE_MS / FRAME_MS) as u32 + 3, "{long}");
    }

    #[test]
    fn the_slot_follows_one_label_and_forgets_it_once_gone() {
        let t = Theme::default();
        let m = Marquee::default();
        let r = Rect::new(10, 20, 100, 0);
        m.begin(5000);
        assert_eq!(m.offset(&t, "a long name", r, 60), 0);
        m.end();
        assert_eq!(m.next_at(), Some(5000 + PAUSE_MS));
        assert!(!m.take_due(5999));
        assert!(m.take_due(6000));
        assert_eq!(m.next_at(), None, "taken");
        m.begin(7000);
        assert_eq!(m.offset(&t, "a long name", r, 60), t.m.marquee_px_s);
        m.end();
        m.begin(7100);
        assert_eq!(m.offset(&t, "another", r, 60), 0, "a new label rests");
        m.end();
        m.begin(7200);
        m.end();
        assert_eq!(m.next_at(), None, "nothing drawn, nothing to wake for");
        m.begin(7300);
        assert_eq!(m.offset(&t, "another", r, 60), 0, "back from rest");
        m.end();
        m.begin(8300);
        let beside = Rect::new(200, 20, 100, 0);
        assert_eq!(m.offset(&t, "another", r, 60), 0);
        assert_eq!(m.offset(&t, "a second list's", beside, 60), 0);
        m.end();
        // A pixel comes sooner than a frame may.
        assert_eq!(
            m.next_at(),
            Some(8300 + FRAME_MS),
            "the first label's next step"
        );
    }
}
