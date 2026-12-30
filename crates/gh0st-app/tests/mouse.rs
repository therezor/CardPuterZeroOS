//! A mouse, as the shell forwards it: a drag reaches the page only while
//! the button is down, bare motion draws nothing, and the app draws no
//! cursor (the shell's is in an overlay).

use gh0st_app::Slider;
use gh0st_app::gfx::Rect;
use gh0st_app::prelude::*;
use gh0st_app::testing::Driver;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const KNOB: u32 = 1;

#[derive(Default)]
struct Seen {
    kinds: RefCell<Vec<PointerKind>>,
    draws: Cell<u32>,
    at: Cell<usize>,
}

struct Dial {
    s: Slider,
    seen: Rc<Seen>,
}

impl Page for Dial {
    fn title(&self) -> &str {
        "Dial"
    }

    fn pointer(&mut self, e: &Pointer, _: &mut Cx) -> bool {
        if e.target != Some(Target::Raw(KNOB)) {
            return false;
        }
        self.seen.kinds.borrow_mut().push(e.kind);
        if matches!(e.kind, PointerKind::Press | PointerKind::Move) {
            self.s.point(e);
            self.seen.at.set(self.s.at());
        }
        true
    }

    fn draw(&self, ui: &mut Ui) {
        self.seen.draws.set(self.seen.draws.get() + 1);
        let a = ui.area();
        let ink = ui.theme().c.accent;
        ui.slider(Rect::new(a.x + 20, a.y + 30, 121, 20), &self.s, ink, KNOB);
    }
}

fn dial() -> (Driver, Rc<Seen>, Rect) {
    let seen = Rc::new(Seen::default());
    let mut d = Driver::new(Dial {
        s: Slider::new(13, 6),
        seen: seen.clone(),
    });
    let r = d
        .hits()
        .iter()
        .find(|(_, t)| *t == Target::Raw(KNOB))
        .map(|(r, _)| *r)
        .expect("the slider marks its track");
    (d, seen, r)
}

#[test]
fn bare_motion_draws_nothing() {
    let (mut d, seen, _) = dial();
    d.wait(100);
    let without = d.frame().clone();
    let draws = seen.draws.get();
    let frames = d.frames();
    d.move_to(200, 100).wait(100);
    d.move_to(210, 104).wait(100);
    assert_eq!(seen.draws.get(), draws, "the page is not drawn again");
    assert_eq!(d.frames(), frames, "no frame: the shell draws the cursor");
    assert!(seen.kinds.borrow().is_empty(), "bare motion is not a drag");
    assert_eq!(d.frame().pixels(), without.pixels(), "no cursor of its own");
}

#[test]
fn a_drag_moves_the_slider_while_the_button_is_down() {
    let (mut d, seen, r) = dial();
    let y = r.y + r.h / 2;
    d.press(r.x + 60, y);
    d.move_to(r.x, y);
    assert_eq!(seen.at.get(), 0);
    // Off the track it stays on it: the far end.
    d.move_to(r.right() + 40, y + 30);
    assert_eq!(seen.at.get(), 12);
    d.release(r.right() + 40, y + 30);
    d.move_to(r.x, y);
    assert_eq!(seen.at.get(), 12, "after the release motion is no drag");
    assert_eq!(
        *seen.kinds.borrow(),
        [PointerKind::Press, PointerKind::Move, PointerKind::Move,],
        "the release lands off the track, where nothing is marked"
    );
}

#[test]
fn a_script_drags_too() {
    let (mut d, seen, r) = dial();
    let y = r.y + r.h / 2;
    d.keys(&format!(
        "press {} {y}\nmove {} {y}\nrelease {} {y}",
        r.x + 60,
        r.x,
        r.x
    ));
    assert_eq!(seen.at.get(), 0);
    assert_eq!(
        *seen.kinds.borrow(),
        [PointerKind::Press, PointerKind::Move, PointerKind::Release]
    );
}

#[test]
fn a_cancel_ends_a_drag_with_no_release() {
    let (mut d, seen, r) = dial();
    let y = r.y + r.h / 2;
    d.keys(&format!("press {} {y}\nmove {} {y}\ncancel", r.x + 60, r.x));
    d.move_to(r.right(), y);
    assert_eq!(seen.at.get(), 0, "no drag once cancelled");
    assert_eq!(
        *seen.kinds.borrow(),
        [PointerKind::Press, PointerKind::Move, PointerKind::Cancel]
    );
}

#[test]
fn a_still_mouse_wakes_nothing() {
    let (mut d, _, _) = dial();
    d.wait(100);
    let idle = d.idle_wakes(120_000);
    d.move_to(200, 100);
    assert_eq!(d.idle_wakes(120_000), idle);
    assert!(!d.frame_due());
}

#[test]
fn a_click_on_a_chip_presses_its_key() {
    let (mut d, _, _) = dial();
    let hits = d.hits();
    let (r, _) = hits
        .iter()
        .find(|(_, t)| *t == Target::Chip(8))
        .expect("the menu chip");
    let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
    d.keys(&format!("click {x} {y}"));
    assert!(d.menu_open());
}

/// A page whose keys move the cursor, as the Browser's.
struct Aim {
    at: (i32, i32),
    on: bool,
}

impl Page for Aim {
    fn title(&self) -> &str {
        "Aim"
    }

    fn key(&mut self, key: Key, _: &mut Cx) {
        match key {
            Key::Right => self.at.0 += 10,
            Key::Char('q') => self.on = false,
            _ => {}
        }
    }

    fn cursor(&self) -> Option<(i32, i32)> {
        self.on.then_some(self.at)
    }

    fn pointer(&mut self, e: &Pointer, _: &mut Cx) -> bool {
        self.at = (e.x, e.y);
        false
    }

    fn draw(&self, _: &mut Ui) {}
}

fn cursors(d: &mut Driver) -> Vec<String> {
    let heard = d.heard().into_iter();
    heard.filter(|m| m.starts_with("cursor")).collect()
}

#[test]
fn keys_move_the_shells_cursor_and_a_mouse_goes_on_from_there() {
    let at = (100, 80);
    let mut d = Driver::new(Aim { at, on: true });
    d.listen();
    d.shell_hello(&["5", "pointer", "cursor"]).pump(20);
    assert_eq!(cursors(&mut d), ["cursor 100 80"]);
    let without = d.frame().clone();
    d.keys("right").pump(20);
    assert_eq!(cursors(&mut d), ["cursor 110 80"]);
    assert_eq!(d.frame().pixels(), without.pixels(), "the shell draws it");
    // The mouse's own place isn't said back to the shell.
    let frames = d.frames();
    d.shell_pointer(&["move", "140", "90"]).pump(20);
    assert!(cursors(&mut d).is_empty());
    assert_eq!(d.frames(), frames, "nor drawn");
    d.keys("right").pump(20);
    assert_eq!(
        cursors(&mut d),
        ["cursor 150 90"],
        "the keys go on from there"
    );
    d.keys("q").pump(20);
    assert_eq!(cursors(&mut d), ["cursor"], "let go of");
}

#[test]
fn a_shell_without_a_cursor_leaves_it_to_the_page() {
    let at = (100, 80);
    let mut d = Driver::new(Aim { at, on: true });
    let tip = |d: &mut Driver, x: i32, y: i32| d.frame().get(x + 1, y + 3);
    let fill = gh0st_ui::theme::CURSOR_FILL;
    assert_eq!(tip(&mut d, 100, 80), fill);
    d.keys("right").pump(20);
    assert_eq!(tip(&mut d, 110, 80), fill);
    assert_ne!(tip(&mut d, 100, 80), fill);
    // A menu is over it.
    d.keys("help").pump(20);
    assert_ne!(tip(&mut d, 110, 80), fill);
}
