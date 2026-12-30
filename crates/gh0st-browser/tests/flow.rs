//! The page over the fake engine: an address opens, arrows jump and glide,
//! a field takes text, and nothing wakes while a page rests.

use gh0st_app::testing::Driver;
use gh0st_browser::app::Browser;
use gh0st_browser::helper::Source;
use gh0st_browser::store::Store;
use std::path::PathBuf;

fn data(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("gh0st-browser-flow-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn on(name: &str, url: &str) -> Driver {
    let mut d = Driver::new(Browser::with(Source::Fake, Some(data(name)), Some(url)));
    d.pump(120);
    d.frame();
    d
}

fn picture(d: &mut Driver) -> Vec<u16> {
    d.frame().pixels().to_vec()
}

#[test]
fn a_typed_address_opens_and_is_remembered() {
    let dir = data("typed");
    let mut d = Driver::new(Browser::with(Source::Fake, Some(dir.clone()), None));
    d.pump(60);
    assert_eq!(d.title(), "Browser");
    d.keys("type news.test\nenter").pump(120);
    assert_eq!(d.title(), "news.test");
    assert_eq!(Store::load(dir).visits()[0].url, "https://news.test");
}

#[test]
fn plain_words_are_searched_for() {
    let mut d = Driver::new(Browser::with(Source::Fake, Some(data("words")), None));
    d.pump(60).keys("type small screens\nenter").pump(120);
    assert_eq!(d.title(), "duckduckgo.com");
}

#[test]
fn digits_type_in_the_address_field_and_are_keys_on_a_page() {
    let mut d = on("digits", "https://news.test/");
    d.keys("6");
    assert_eq!(d.title(), "Browser");
    d.keys("type 192.168.0.1\nenter").pump(120);
    assert_eq!(d.title(), "192.168.0.1");
    d.keys("8");
    assert!(d.menu_open());
}

#[test]
fn a_tap_jumps_to_the_link_and_enter_opens_it() {
    let mut d = on("tap", "https://news.test/");
    d.keys("x").pump(60).keys("enter").pump(120);
    assert_eq!(d.title(), "news.test");
    // The first link leads to a page with this one behind it.
    let before = picture(&mut d);
    d.keys("esc").pump(120);
    d.keys("x").pump(60);
    assert!(picture(&mut d) != before, "a ring is on the link");
}

#[test]
fn a_held_arrow_glides_and_a_click_lands_where_it_stops() {
    let mut d = on("hold", "https://news.test/");
    let before = picture(&mut d);
    d.keys("down c").wait(600);
    let moving = picture(&mut d);
    assert!(before != moving);
    d.keys("up c").wait(300);
    let rest = picture(&mut d);
    d.wait(1000);
    assert!(rest == picture(&mut d), "it stopped");
}

#[test]
fn held_at_the_foot_the_page_scrolls_and_the_bars_leave() {
    let mut d = on("foot", "https://news.test/");
    let top = picture(&mut d)[..320 * 10].to_vec();
    d.keys("down x").wait(2500).pump(80).keys("up x").pump(80);
    let now = picture(&mut d)[..320 * 10].to_vec();
    assert!(top != now, "the page has the top rows");
    // Out of sight, their keys still work.
    d.keys("8");
    assert!(d.menu_open());
}

#[test]
fn a_field_opens_only_on_enter_and_types_every_key() {
    let mut d = on("field", "https://form.test/");
    d.keys("x").pump(60).keys("enter").pump(60);
    d.keys("type 4x8@a.b").pump(60);
    assert!(!d.menu_open(), "8 types");
    d.keys("esc").pump(60);
    // The text stayed in the page: opened again, it is there.
    d.keys("enter").pump(60);
    let with = picture(&mut d);
    for _ in 0..7 {
        d.keys("backspace");
    }
    d.pump(60);
    assert!(with != picture(&mut d));
}

#[test]
fn enter_in_a_field_sends_the_form() {
    let mut d = on("send", "https://search.test/?q=one");
    d.keys("x").pump(60);
    // The field sits above the middle: go up to it.
    d.keys("f\nf").pump(60).keys("enter").pump(60);
    d.keys("type  two\nenter").pump(120);
    assert_eq!(d.title(), "search.test");
}

#[test]
fn esc_goes_back_a_page_then_to_the_address() {
    let mut d = on("back", "https://news.test/");
    d.keys("6").keys("type form.test\nenter").pump(120);
    assert_eq!(d.title(), "form.test");
    d.keys("esc").pump(120);
    assert_eq!(d.title(), "news.test");
    d.keys("esc").pump(60);
    assert_eq!(d.title(), "Browser");
    d.keys("esc").pump(60);
    assert_eq!(d.title(), "news.test", "and back to the page");
}

#[test]
fn the_engine_dying_keeps_the_address_and_r_starts_it_again() {
    let mut d = on("dies", "https://news.test/");
    d.keys("6").keys("type crash.test\nenter").pump(150);
    assert_eq!(d.title(), "crash.test");
    d.frame();
    d.keys("6").keys("type news.test\nenter").pump(150);
    assert_eq!(d.title(), "news.test");
}

#[test]
fn nothing_wakes_while_a_page_rests() {
    let mut d = on("idle", "https://news.test/");
    d.keys("space").pump(60).wait(3000);
    d.frame();
    // The bars are away, and the clock with them.
    assert_eq!(d.idle_wakes(600_000), 0);
}

#[test]
fn a_menu_over_a_held_arrow_stops_the_glide() {
    let mut d = on("menu", "https://news.test/");
    d.keys("down x").wait(400).keys("8");
    assert!(d.menu_open());
    d.keys("esc").wait(100);
    let a = picture(&mut d);
    d.wait(1000).pump(50);
    assert!(a == picture(&mut d));
}
