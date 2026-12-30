//! The pointer the arrows and a mouse move. A held arrow glides, faster over
//! time, and past the edge it may reach the page scrolls instead. A tap is
//! the page's: a jump to the next link, or a step.

use crate::proto::Dir;
use gh0st_app::gfx::Rect;

/// An arrow down this long glides. A tap is let go sooner.
pub const HOLD_MS: u64 = 170;
/// A glide's frame.
pub const FRAME_MS: u64 = 20;
/// Pixels a second at the start of a glide, and at its fastest.
const SLOW: f32 = 70.0;
const FAST: f32 = 420.0;
/// How long it takes to get there.
const RAMP_MS: f32 = 900.0;
/// The page under an edge scrolls this much faster than the pointer moves.
const SCROLL: f32 = 1.4;
/// The pointer stops this far from the screen's edges.
const EDGE: f32 = 3.0;

#[derive(Clone, Debug)]
pub struct Cursor {
    x: f32,
    y: f32,
    /// As far as the arrows take it: past this the page scrolls.
    within: Rect,
    held: [bool; 4],
    /// How long the glide has run, in ms.
    since: Option<u64>,
    /// Scrolling not yet a whole pixel.
    owed: (f32, f32),
}

impl Cursor {
    /// In the middle of a screen of `w` by `h`.
    pub fn new(w: i32, h: i32) -> Cursor {
        Cursor {
            x: w as f32 / 2.0,
            y: h as f32 / 2.0,
            within: Rect::new(0, 0, w, h),
            held: [false; 4],
            since: None,
            owed: (0.0, 0.0),
        }
    }

    pub fn at(&self) -> (i32, i32) {
        (self.x.round() as i32, self.y.round() as i32)
    }

    pub fn put(&mut self, x: i32, y: i32) {
        (self.x, self.y) = (x as f32, y as f32);
    }

    /// The arrows keep it inside `r`, and bring it back if it is out.
    pub fn within(&mut self, r: Rect) {
        self.within = r;
    }

    /// The least and the most it goes to, across or down.
    fn range(&self, down: bool) -> (f32, f32) {
        let r = self.within;
        let (a, n) = if down { (r.y, r.h) } else { (r.x, r.w) };
        let a = a as f32 + EDGE;
        (a, (a + n as f32 - 1.0 - 2.0 * EDGE).max(a))
    }

    /// One step of `dx` and `dy`. Returns what is left of it past the edge.
    pub fn step_by(&mut self, dx: i32, dy: i32) -> (i32, i32) {
        let to = |at: f32, d: i32, (min, max): (f32, f32)| {
            let want = at.clamp(min, max) + d as f32;
            let kept = want.clamp(min, max);
            (kept, (want - kept).round() as i32)
        };
        let (x, left) = to(self.x, dx, self.range(false));
        let (y, down) = to(self.y, dy, self.range(true));
        (self.x, self.y) = (x, y);
        (left, down)
    }

    /// An arrow went down. False for a repeat of one already held.
    pub fn press(&mut self, d: Dir) -> bool {
        !std::mem::replace(&mut self.held[d as usize], true)
    }

    /// An arrow came up. True when it was a tap: nothing glided.
    pub fn release(&mut self, d: Dir) -> bool {
        let was = std::mem::replace(&mut self.held[d as usize], false);
        let tap = was && self.since.is_none();
        if !self.any() {
            self.since = None;
        }
        tap
    }

    pub fn any(&self) -> bool {
        self.held.iter().any(|h| *h)
    }

    pub fn gliding(&self) -> bool {
        self.since.is_some()
    }

    /// The arrow has been down for [`HOLD_MS`].
    pub fn glide(&mut self) {
        if self.any() {
            self.since = Some(0);
            self.owed = (0.0, 0.0);
        }
    }

    /// Lets go of every arrow: something covered the page.
    pub fn stop(&mut self) {
        self.held = [false; 4];
        self.since = None;
    }

    /// Moves on by `ms`. Returns how far the page scrolls.
    pub fn step(&mut self, ms: u64) -> (i32, i32) {
        let Some(since) = &mut self.since else {
            return (0, 0);
        };
        // A slow frame moves on no further than a few would.
        let ms = ms.min(4 * FRAME_MS);
        *since += ms;
        let dt = ms as f32 / 1000.0;
        let ramp = (*since as f32 / RAMP_MS).min(1.0);
        let mut v = SLOW + (FAST - SLOW) * ramp * ramp;
        let (mut dx, mut dy) = (0, 0);
        for d in Dir::ALL {
            if self.held[d as usize] {
                let (x, y) = d.unit();
                dx += x;
                dy += y;
            }
        }
        if dx != 0 && dy != 0 {
            v *= std::f32::consts::FRAC_1_SQRT_2;
        }
        let step = |at: f32, d: i32, (min, max): (f32, f32), owed: &mut f32| {
            if d == 0 {
                return at;
            }
            let to = at.clamp(min, max) + d as f32 * v * dt;
            let kept = to.clamp(min, max);
            if to != kept {
                *owed += d as f32 * v * dt * SCROLL;
            }
            kept
        };
        let (across, down) = (self.range(false), self.range(true));
        self.x = step(self.x, dx, across, &mut self.owed.0);
        self.y = step(self.y, dy, down, &mut self.owed.1);
        let whole = (self.owed.0.trunc(), self.owed.1.trunc());
        self.owed.0 -= whole.0;
        self.owed.1 -= whole.1;
        (whole.0 as i32, whole.1 as i32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tap_is_told_from_a_hold() {
        let mut c = Cursor::new(320, 170);
        assert!(c.press(Dir::Down));
        assert!(!c.press(Dir::Down), "a repeat");
        assert!(c.release(Dir::Down));
        c.press(Dir::Down);
        c.glide();
        assert!(!c.release(Dir::Down));
        assert!(!c.gliding());
        assert!(!c.release(Dir::Down), "one that never went down");
    }

    #[test]
    fn a_glide_starts_slow_and_speeds_up() {
        let mut c = Cursor::new(3200, 1700);
        c.press(Dir::Right);
        c.glide();
        let x0 = c.at().0;
        for _ in 0..5 {
            c.step(FRAME_MS);
        }
        let slow = c.at().0 - x0;
        for _ in 0..55 {
            c.step(FRAME_MS);
        }
        let x1 = c.at().0;
        for _ in 0..5 {
            c.step(FRAME_MS);
        }
        assert!((5..12).contains(&slow), "{slow}");
        assert!(c.at().0 - x1 > 4 * slow);
    }

    #[test]
    fn past_an_edge_the_page_scrolls() {
        let mut c = Cursor::new(320, 170);
        c.press(Dir::Down);
        c.glide();
        let mut sum = 0;
        for _ in 0..100 {
            let (dx, dy) = c.step(FRAME_MS);
            assert_eq!(dx, 0);
            sum += dy;
        }
        assert_eq!(c.at(), (160, 166));
        assert!(sum > 400, "{sum}");
    }

    #[test]
    fn a_step_stops_at_the_edge_and_says_what_is_left() {
        let mut c = Cursor::new(320, 170);
        c.within(Rect::new(53, 46, 214, 96));
        c.put(160, 46);
        assert_eq!(c.step_by(0, 28), (0, 0));
        assert_eq!(c.at(), (160, 77), "from inside its edge");
        assert_eq!(c.step_by(0, 200), (0, 139));
        assert_eq!(c.at(), (160, 138));
        // A mouse left it outside: an arrow brings it in first.
        c.put(2, 100);
        assert_eq!(c.step_by(53, 0), (0, 0));
        assert_eq!(c.at(), (109, 100));
    }

    #[test]
    fn two_arrows_go_aslant_no_faster() {
        let run = |dirs: &[Dir]| {
            let mut c = Cursor::new(3200, 1700);
            for d in dirs {
                c.press(*d);
            }
            c.glide();
            let a = c.at();
            for _ in 0..30 {
                c.step(FRAME_MS);
            }
            let b = c.at();
            (((b.0 - a.0).pow(2) + (b.1 - a.1).pow(2)) as f32).sqrt()
        };
        let one = run(&[Dir::Right]);
        let two = run(&[Dir::Right, Dir::Down]);
        assert!((one - two).abs() < 3.0, "{one} {two}");
    }

    #[test]
    fn a_stalled_frame_doesnt_leap() {
        let mut c = Cursor::new(3200, 1700);
        c.press(Dir::Right);
        c.glide();
        let a = c.at().0;
        c.step(2000);
        assert!(c.at().0 - a <= 40);
    }
}
