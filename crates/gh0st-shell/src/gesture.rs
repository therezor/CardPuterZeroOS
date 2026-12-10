//! A headset with one button. Some send separate next, previous and stop
//! keys; others send only play or pause, so the shell counts taps: one is
//! play or pause, two are next, three are previous. A hold does nothing,
//! so no timer runs while the button is down.

use gh0st_core::player::Verb;

/// Another tap within this joins the count.
pub const TAP_GAP_MS: u64 = 350;
/// A press held this long is no tap.
pub const HOLD_MS: u64 = 700;

#[derive(Default)]
pub struct MediaGesture {
    /// The device the taps come from: another's press starts again.
    device: Option<u32>,
    /// When the button went down.
    down: Option<u64>,
    taps: u8,
    /// When the taps so far count, if no press comes first.
    due: Option<u64>,
}

impl MediaGesture {
    /// A press or release on `device`. Taps count when [`tick`] says.
    ///
    /// [`tick`]: MediaGesture::tick
    pub fn key(&mut self, device: u32, value: i32, now: u64) {
        if self.device != Some(device) {
            *self = MediaGesture {
                device: Some(device),
                ..MediaGesture::default()
            };
        }
        match value {
            1 if self.down.is_none() => {
                self.down = Some(now);
                self.due = None;
            }
            0 => {
                let Some(t) = self.down.take() else {
                    return;
                };
                if now.saturating_sub(t) >= HOLD_MS {
                    self.taps = 0;
                    return;
                }
                self.taps = self.taps.saturating_add(1);
                self.due = Some(now + TAP_GAP_MS);
            }
            _ => {}
        }
    }

    /// The taps, once no other came in time.
    pub fn tick(&mut self, now: u64) -> Option<Verb> {
        if !self.due.is_some_and(|at| now >= at) {
            return None;
        }
        self.due = None;
        let v = match std::mem::take(&mut self.taps) {
            0 => return None,
            1 => Verb::Toggle,
            2 => Verb::Next,
            _ => Verb::Previous,
        };
        Some(v)
    }

    /// When [`tick`](MediaGesture::tick) is due, while taps wait.
    pub fn next_at(&self) -> Option<u64> {
        self.due
    }

    pub fn reset(&mut self) {
        *self = MediaGesture::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `n` taps of 50 ms, 150 ms apart, from `at`; the verb when they count.
    fn taps(g: &mut MediaGesture, n: u64, at: u64) -> Option<Verb> {
        for i in 0..n {
            let t = at + i * 150;
            g.key(1, 1, t);
            g.key(1, 0, t + 50);
        }
        let due = g.next_at()?;
        assert_eq!(g.tick(due - 1), None, "not before the gap");
        g.tick(due)
    }

    #[test]
    fn one_tap_toggles_two_skip_three_go_back() {
        let mut g = MediaGesture::default();
        assert_eq!(taps(&mut g, 1, 1000), Some(Verb::Toggle));
        assert_eq!(taps(&mut g, 2, 3000), Some(Verb::Next));
        assert_eq!(taps(&mut g, 3, 5000), Some(Verb::Previous));
        assert_eq!(taps(&mut g, 4, 7000), Some(Verb::Previous));
        assert_eq!(g.next_at(), None, "nothing waits");
    }

    #[test]
    fn a_hold_does_nothing_and_wakes_nothing() {
        let mut g = MediaGesture::default();
        g.key(1, 1, 1000);
        assert_eq!(g.next_at(), None, "no timer while held");
        g.key(1, 0, 1000 + HOLD_MS);
        assert_eq!(g.next_at(), None);
        // A tap, then a hold: the hold drops it.
        g.key(1, 1, 3000);
        g.key(1, 0, 3050);
        g.key(1, 1, 3100);
        g.key(1, 0, 3100 + HOLD_MS);
        assert_eq!(g.tick(5000), None);
        // A hold, then a tap: the tap counts alone.
        assert_eq!(taps(&mut g, 1, 6000), Some(Verb::Toggle));
    }

    #[test]
    fn another_device_or_one_gone_starts_again() {
        let mut g = MediaGesture::default();
        g.key(1, 1, 1000);
        g.key(1, 0, 1050);
        g.key(2, 1, 1100);
        g.key(2, 0, 1150);
        assert_eq!(g.tick(2000), Some(Verb::Toggle), "one tap, not two");
        g.key(2, 1, 3000);
        g.reset();
        g.key(2, 0, 3050);
        assert_eq!(g.next_at(), None, "a release with no press");
    }
}
