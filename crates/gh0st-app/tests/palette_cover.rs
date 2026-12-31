//! `Page::palette` and `Ui::covered`, the SDK's own palette and cover state.

use gh0st_app::gfx::color::hex;
use gh0st_app::gfx::theme::{Palette, parse_palette};
use gh0st_app::prelude::*;
use gh0st_app::testing::Driver;
use std::cell::RefCell;
use std::rc::Rc;

fn own_palette() -> Palette {
    parse_palette(
        "base = Nord\nbg = #102030\nsurface = #203040\nfg = #f0f0f0\naccent = #f97316\naccent_fg = #102030\n",
        "Own",
    )
    .unwrap()
}

struct Own;

impl Page for Own {
    fn title(&self) -> &str {
        "Own"
    }

    fn palette(&self) -> Option<Palette> {
        Some(own_palette())
    }

    fn draw(&self, ui: &mut Ui) {
        let a = ui.area();
        let accent = ui.theme().c.accent;
        ui.canvas()
            .fill(gh0st_app::gfx::Rect::new(a.x, a.y, 4, 4), accent);
    }
}

#[test]
fn a_page_keeps_its_palette_under_another_os_palette() {
    let mut d = Driver::new(Own);
    d.palette("Nord");
    assert_eq!(d.frame().get(1, 20), hex("#f97316"));
    let bars: Vec<String> = d
        .listen()
        .shell_hello(&["5", "bar"])
        .heard()
        .into_iter()
        .filter(|m| m.starts_with("bar"))
        .collect();
    assert!(bars.is_empty(), "the app draws its own bar in its palette");
}

struct Cover(Rc<RefCell<Vec<bool>>>);

impl Page for Cover {
    fn title(&self) -> &str {
        "Cover"
    }

    fn draw(&self, ui: &mut Ui) {
        self.0.borrow_mut().push(ui.covered());
    }
}

#[test]
fn ui_says_when_the_menu_covers_the_page() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let mut d = Driver::new(Cover(seen.clone()));
    d.wait(50);
    assert_eq!(seen.borrow().last(), Some(&false));
    d.keys("8").wait(50);
    assert_eq!(seen.borrow().last(), Some(&true), "menu open");
    d.keys("8").wait(50);
    assert_eq!(seen.borrow().last(), Some(&false), "menu closed");
}
