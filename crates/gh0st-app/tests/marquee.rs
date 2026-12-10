//! A name too long for the selected row slides once to show its end, then
//! rests on its ellipsis: a bounded run of wakes, then only the clock's.

use gh0st_app::prelude::*;
use gh0st_app::testing::Driver;

const LONG: &[&str] = &[
    "sunset over the harbour from the north pier, long exposure.jpg",
    "beach.png",
];
const SHORT: &[&str] = &["beach.png", "dunes.png"];

struct Names {
    list: List,
    names: &'static [&'static str],
    animations: bool,
}

impl Page for Names {
    fn title(&self) -> &str {
        "Pictures"
    }

    fn start(&mut self, cx: &mut Cx) {
        cx.settings().set_bool("gh0st.animations", self.animations);
    }

    fn key(&mut self, key: Key, _: &mut Cx) {
        self.list.key(key);
    }

    fn draw(&self, ui: &mut Ui) {
        let rows: Vec<Row> = self.names.iter().map(|&n| Row::text(n)).collect();
        ui.list(&self.list, &rows);
    }
}

fn start(names: &'static [&'static str], animations: bool) -> Driver {
    let mut d = Driver::new(Names {
        list: List::new(),
        names,
        animations,
    });
    d.frame();
    d
}

fn pixels(d: &mut Driver) -> Vec<gh0st_app::gfx::Color> {
    d.frame().pixels().to_vec()
}

#[test]
fn a_long_name_slides_once_then_rests() {
    let mut d = start(LONG, true);
    let rest = pixels(&mut d);
    d.wait(900);
    assert_eq!(pixels(&mut d), rest, "still during the pause");
    d.wait(1100);
    assert_ne!(pixels(&mut d), rest, "sliding");
    let wakes = d.idle_wakes(20_000);
    assert!((3..=250).contains(&wakes), "{wakes} wakes to finish");
    assert_eq!(pixels(&mut d), rest, "back on its ellipsis");
    let mut plain = start(SHORT, true);
    plain.wait(22_000);
    assert_eq!(d.idle_wakes(600_000), plain.idle_wakes(600_000));
}

#[test]
fn a_key_mid_slide_puts_the_name_back_at_rest() {
    let mut d = start(LONG, true);
    let rest = pixels(&mut d);
    d.wait(2000);
    assert_ne!(pixels(&mut d), rest, "sliding");
    d.keys("shift");
    assert!(d.frame_due(), "a frame puts it back");
    assert_eq!(pixels(&mut d), rest, "not stopped part way");
    assert!(d.idle_wakes(20_000) >= 3, "and it slides again");
}

#[test]
fn a_key_after_the_pass_starts_it_now_or_not_at_all() {
    let mut d = start(LONG, true);
    d.wait(20_000);
    d.keys("shift");
    let now = d.idle_wakes(20_000);
    let mut plain = start(SHORT, true);
    plain.wait(20_000);
    plain.keys("shift");
    plain.idle_wakes(20_000);
    assert!(now >= 3, "{now}: a key starts it over, at once");
    assert_eq!(
        d.idle_wakes(600_000),
        plain.idle_wakes(600_000),
        "not at the clock's tick"
    );
}

#[test]
fn a_short_list_never_wakes_for_it() {
    let mut d = start(SHORT, true);
    let mut off = start(SHORT, false);
    assert_eq!(d.idle_wakes(600_000), off.idle_wakes(600_000));
}

#[test]
fn coming_back_to_the_row_slides_it_again() {
    let mut d = start(LONG, true);
    d.wait(20_000);
    d.keys("down\nup");
    let wakes = d.idle_wakes(20_000);
    assert!(wakes >= 3, "{wakes}");
}

#[test]
fn nothing_slides_with_animations_off() {
    let mut d = start(LONG, false);
    let rest = pixels(&mut d);
    let mut plain = start(SHORT, false);
    assert_eq!(d.idle_wakes(600_000), plain.idle_wakes(600_000));
    assert_eq!(pixels(&mut d), rest);
}

#[test]
fn nothing_slides_behind_another_app_or_under_the_menu() {
    let mut d = start(LONG, true);
    d.pause();
    assert_eq!(d.idle_wakes(5_000), 0, "behind: no frame to draw");
    d.resume();
    d.keys("8");
    let menu = pixels(&mut d);
    d.wait(3_000);
    assert_eq!(pixels(&mut d), menu, "the row under the menu stays");
}
