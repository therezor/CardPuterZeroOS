//! Search on a list page: 6 or `s` starts it, digits then type, Fn+Z and
//! Fn+C move the caret, Fn+X moves the selection, Enter picks the match,
//! and Esc leaves search before it leaves the page.

use gh0st_app::prelude::*;
use gh0st_app::testing::Driver;
use std::cell::RefCell;
use std::rc::Rc;

const FRUIT: &[(&str, &str)] = &[
    ("Apple", "red or green"),
    ("Banana", "yellow, curved"),
    ("Mango", "orange inside"),
    ("Plum 4", "small, dark"),
];

struct Fruit {
    list: List,
    search: Search,
    picked: Rc<RefCell<Vec<&'static str>>>,
}

impl Fruit {
    fn shown(&self) -> Vec<usize> {
        self.search.rank(FRUIT.len(), |i| {
            self.search.score(&[FRUIT[i].0, FRUIT[i].1])
        })
    }
}

impl Page for Fruit {
    fn title(&self) -> &str {
        "Fruit"
    }

    fn bars(&self) -> Bars {
        Bars::top()
            .chip(6, Chip::new("search", "Find"))
            .search(&self.search)
    }

    fn typing(&self) -> bool {
        self.search.active()
    }

    fn back(&mut self, _: &mut Cx) -> bool {
        !self.search.cancel()
    }

    fn key(&mut self, key: Key, _: &mut Cx) {
        if !self.search.active() && matches!(key, Key::Soft(6) | Key::Char('s')) {
            self.search.start();
            return;
        }
        match self.search.key(key) {
            Some(Edit::Changed) => return self.list.select(0),
            // A caret key: the selection stays.
            Some(Edit::Moved) => return,
            _ => {}
        }
        let shown = self.shown();
        if let Some(Action::Open(i)) = self.list.key(key) {
            self.picked.borrow_mut().push(FRUIT[shown[i]].0);
            self.search.cancel();
        }
    }

    fn draw(&self, ui: &mut Ui) {
        let rows: Vec<Row> = self
            .shown()
            .into_iter()
            .map(|i| Row::text(FRUIT[i].0).note(FRUIT[i].1))
            .collect();
        ui.list(&self.list, &rows);
    }
}

fn start() -> (Driver, Rc<RefCell<Vec<&'static str>>>) {
    let picked = Rc::new(RefCell::new(Vec::new()));
    let page = Fruit {
        list: List::new(),
        search: Search::new(),
        picked: picked.clone(),
    };
    let mut d = Driver::new(page);
    d.frame();
    (d, picked)
}

#[test]
fn enter_picks_the_best_match_and_leaves_search() {
    let (mut d, picked) = start();
    d.keys("6\ntype an\nenter");
    // "an" starts no name; Banana and Mango have it inside, in list order.
    assert_eq!(*picked.borrow(), ["Banana"]);
    d.keys("enter");
    assert_eq!(*picked.borrow(), ["Banana", "Apple"], "search was left");
}

#[test]
fn digits_type_while_searching_and_fn_x_moves() {
    let (mut d, picked) = start();
    d.keys("s\n4\nenter");
    assert_eq!(*picked.borrow(), ["Plum 4"], "4 typed, not Esc");
    d.keys("s\ntype a\nfn+x\nenter");
    assert_eq!(*picked.borrow(), ["Plum 4", "Banana"]);
}

#[test]
fn typing_goes_in_at_the_caret() {
    let (mut d, picked) = start();
    // "mgo" finds Mango; the caret goes back between M and G.
    d.keys("6\ntype mgo\nfn+z\nfn+z\ntype an\nenter");
    assert_eq!(*picked.borrow(), ["Mango"], "mango, not mgoan");
}

#[test]
fn a_caret_key_keeps_the_selection() {
    let (mut d, picked) = start();
    d.keys("6\ntype a\nfn+x\nfn+z\nfn+c\nfn+c\nenter");
    assert_eq!(*picked.borrow(), ["Banana"]);
}

#[test]
fn esc_leaves_search_first_then_the_page() {
    let (mut d, picked) = start();
    d.keys("6\ntype zz");
    assert!(d.lint().is_empty(), "{:?}", d.lint());
    // A frame between keys, as a person's pace gives: the list learns its
    // new length when drawn.
    d.keys("esc").wait(100);
    d.keys("enter");
    assert_eq!(*picked.borrow(), ["Apple"], "every fruit shows again");
    d.listen().keys("esc");
    let heard = d.heard();
    assert!(
        heard.iter().any(|m| m == "close-hint"),
        "then the page: {heard:?}"
    );
}

#[test]
fn an_idle_search_wakes_no_more_than_the_page() {
    let (mut plain, _) = start();
    let (mut d, _) = start();
    d.keys("6\ntype m").wait(100);
    plain.wait(100);
    assert_eq!(d.idle_wakes(600_000), plain.idle_wakes(600_000));
}

#[test]
fn a_press_on_the_search_bars_esc_leaves_search() {
    let (mut d, picked) = start();
    d.keys("6\ntype zz").wait(100);
    let esc = d
        .hits()
        .into_iter()
        .find(|(_, t)| *t == Target::Key(gh0st_core::keys::code::ESC))
        .map(|(r, _)| r)
        .expect("the search bar marks its Esc");
    d.click(esc.x + esc.w / 2, esc.y + esc.h / 2).wait(100);
    d.keys("enter");
    assert_eq!(*picked.borrow(), ["Apple"], "search was left");
}

#[test]
fn a_raw_key_types_deletes_and_submits() {
    use gh0st_core::keys::{Key as Raw, State, code};
    let k = |code, ch| Raw {
        code,
        state: State::Press,
        ch,
        text: ch,
        shift: false,
        ctrl: false,
        alt: false,
        fn_: false,
    };
    let mut s = Search::new();
    assert_eq!(s.raw(&k(30, Some('a'))), None, "not active");
    s.start();
    s.raw(&k(30, Some('a')));
    s.raw(&k(48, Some('b')));
    s.raw(&k(code::BACKSPACE, None));
    assert_eq!(s.query(), "a");
    assert_eq!(s.raw(&k(code::ENTER, None)), Some(Edit::Submit));
    assert_eq!(s.raw(&k(code::UP, None)), None);
    let mut up = k(code::C, Some('c'));
    up.state = State::Release;
    assert_eq!(s.raw(&up), None);
    assert_eq!(s.query(), "a");
    // A script's Fn and Z is Left, as the device's code is.
    let mut left = k(code::Z, Some('z'));
    left.fn_ = true;
    assert_eq!(s.raw(&left), Some(Edit::Moved));
    assert_eq!(s.raw(&k(code::LEFT, None)), Some(Edit::Moved));
    s.raw(&k(48, Some('b')));
    assert_eq!(s.query(), "ba", "typed before the a");
    // Fn held from moving makes Del a Delete: it still takes the b.
    assert_eq!(s.raw(&k(code::DELETE, None)), Some(Edit::Changed));
    assert_eq!(s.query(), "a");
}
