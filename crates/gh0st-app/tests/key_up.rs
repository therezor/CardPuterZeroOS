//! `Page::key_up`: a page can tell a tap from a hold.

use gh0st_app::testing::Driver;
use gh0st_app::{Cx, Dialog, Key, Page, Ui};
use std::cell::RefCell;
use std::rc::Rc;

type Log = Rc<RefCell<Vec<String>>>;

struct Glide(Log);

impl Page for Glide {
    fn title(&self) -> &str {
        "Glide"
    }
    fn draw(&self, _: &mut Ui) {}
    fn key(&mut self, key: Key, cx: &mut Cx) {
        self.0.borrow_mut().push(format!("{key:?}"));
        match key {
            Key::Char('d') => cx.ask(1, Dialog::confirm("Sure?", "")),
            Key::Char('p') => cx.push(Glide(self.0.clone())),
            _ => {}
        }
    }
    fn key_up(&mut self, key: Key, _: &mut Cx) {
        self.0.borrow_mut().push(format!("{key:?} up"));
    }
}

fn ran(script: &str) -> Vec<String> {
    let log = Log::default();
    let mut d = Driver::new(Glide(log.clone()));
    d.keys(script);
    log.borrow().clone()
}

#[test]
fn a_tap_goes_down_and_up() {
    assert_eq!(ran("x"), ["Down", "Down up"]);
    assert_eq!(ran("enter"), ["Enter", "Enter up"]);
}

#[test]
fn a_held_key_repeats_and_comes_up_once() {
    let log = Log::default();
    let mut d = Driver::new(Glide(log.clone()));
    d.keys("down x").wait(700).keys("up x");
    let l = log.borrow().clone();
    assert!(l.len() > 3, "{l:?}");
    assert_eq!(l.iter().filter(|s| s.ends_with("up")).count(), 1);
    assert_eq!(l.last().map(String::as_str), Some("Down up"));
}

#[test]
fn a_dialog_or_a_new_page_keeps_the_release() {
    assert_eq!(ran("d"), ["Char('d')"]);
    assert_eq!(ran("p"), ["Char('p')"]);
}
