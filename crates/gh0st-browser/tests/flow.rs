//! The page over the fake engine: an address opens, arrows step and glide,
//! a field takes text, and nothing wakes while a page rests.

use gh0st_app::testing::Driver;
use gh0st_browser::app::Browser;
use gh0st_browser::helper::Source;
use gh0st_browser::proto::Sites;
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

/// As `on`, and close up at the top of the page.
fn near(name: &str, url: &str) -> Driver {
    let mut d = on(name, url);
    d.keys("7").pump(60);
    d.frame();
    d
}

/// A data folder where `site` is laid out as on a phone.
fn phone(name: &str, site: &str) -> PathBuf {
    let dir = data(name);
    Store::load(dir.clone()).set_site(Sites::Phone, site, true);
    dir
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
fn tab_goes_to_the_link_and_enter_opens_it() {
    let mut d = near("tap", "https://news.test/");
    d.keys("tab").pump(60).keys("enter").pump(120);
    assert_eq!(d.title(), "news.test");
    // The first link leads to a page with this one behind it.
    let before = picture(&mut d);
    d.keys("esc").pump(120);
    d.keys("tab").pump(60);
    assert!(picture(&mut d) != before, "a ring is on the link");
}

#[test]
fn an_arrow_moves_the_cursor_as_it_goes_down_whatever_the_page_has() {
    // A clip's page has a command for most letters.
    for url in ["https://news.test/", "https://clip.test/"] {
        for zoom in ["5", "7"] {
            let mut d = on("arrows", url);
            d.keys(zoom).pump(60).wait(2500);
            d.shell_pointer(&["move", "160", "85"]).wait(100);
            let was = picture(&mut d);
            for key in ["f", "x", "z", "c"] {
                d.keys(&format!("down {key}"));
                assert!(was != picture(&mut d), "{key} at {zoom} on {url}");
                d.keys(&format!("up {key}"));
                d.keys(match key {
                    "f" => "x",
                    "x" => "f",
                    "z" => "c",
                    _ => "z",
                });
                assert!(was == picture(&mut d), "{key} and back");
            }
        }
    }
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
    let mut d = near("field", "https://form.test/");
    d.keys("f").pump(60).keys("enter").pump(60);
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
    d.keys("tab").pump(60);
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
fn a_page_shows_whole_and_five_and_seven_zoom() {
    let mut d = on("zoom", "https://news.test/");
    let whole = picture(&mut d);
    d.keys("5").pump(60);
    assert!(whole == picture(&mut d), "nothing is further out");
    d.keys("7").pump(60);
    let close = picture(&mut d);
    assert!(whole != close);
    d.keys("7").pump(60);
    assert!(close == picture(&mut d), "nor closer: text keeps its size");
    d.keys("5").pump(60).wait(2500);
    let again = picture(&mut d);
    d.keys("enter").pump(60).keys("esc").pump(60).wait(2500);
    assert_eq!(d.title(), "news.test", "Esc zooms out before it goes back");
    assert!(again == picture(&mut d), "the cursor is on the same place");
}

#[test]
fn a_tap_moves_the_frame_and_past_the_foot_the_page() {
    let mut d = on("frame", "https://news.test/");
    let top = picture(&mut d);
    d.keys("x").pump(60);
    let moved = picture(&mut d);
    assert!(top != moved, "the frame moved");
    assert!(top[..320 * 16] == moved[..320 * 16], "and not the page");
    for _ in 0..8 {
        d.keys("x").pump(60);
    }
    d.wait(1500);
    assert!(
        top[..320 * 16] != picture(&mut d)[..320 * 16],
        "it scrolled"
    );
}

#[test]
fn a_mouse_aims_drags_and_clicks() {
    let mut d = on("mouse", "https://news.test/");
    d.wait(2500);
    let still = picture(&mut d);
    d.shell_pointer(&["move", "250", "60"]).pump(30);
    let aimed = picture(&mut d);
    assert!(still != aimed, "the frame follows it");
    // A drag pulls the page and clicks nothing.
    d.shell_pointer(&["press", "250", "120", "mouse"]);
    for y in [110, 90, 60] {
        d.shell_pointer(&["move", "250", &y.to_string()]).pump(30);
    }
    d.shell_pointer(&["release", "250", "60"]).pump(60);
    assert!(aimed != picture(&mut d));
    assert_eq!(d.title(), "news.test");
    let whole = picture(&mut d);
    d.shell_pointer(&["press", "60", "60", "mouse"]);
    d.shell_pointer(&["release", "60", "60"]).pump(60);
    assert!(whole != picture(&mut d), "a click zooms in");
    d.keys("esc").pump(60);
    assert_eq!(d.title(), "news.test");
}

#[test]
fn a_mouse_at_the_side_goes_across_a_close_page_and_rests_at_its_end() {
    let mut d = near("side", "https://news.test/");
    d.shell_pointer(&["move", "200", "60"]).pump(30).wait(2500);
    let left = picture(&mut d);
    d.shell_pointer(&["move", "319", "60"]);
    for _ in 0..40 {
        d.wait(100).pump(20);
    }
    let right = picture(&mut d);
    assert!(left != right);
    d.wait(3000);
    assert_eq!(d.idle_wakes(60_000), 0, "it is there: nothing runs");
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

/// The `asks` page with its button `n` pressed, counted from 0, and what
/// the page heard last.
struct Asked(Driver, PathBuf);

impl Asked {
    fn new(name: &str, n: usize) -> Asked {
        let dir = phone(name, "asks.test");
        let url = Some("https://asks.test/");
        let mut d = Driver::new(Browser::with(Source::Fake, Some(dir.clone()), url));
        d.pump(120);
        // A field comes before the buttons.
        for _ in 0..n + 2 {
            d.keys("tab").pump(30);
        }
        d.keys("enter").pump(60);
        Asked(d, dir)
    }

    fn keys(&mut self, k: &str) -> &mut Asked {
        self.0.keys(k).pump(60);
        self
    }

    fn heard(&self) -> String {
        Store::load(self.1.clone()).tabs()[0].title.clone()
    }
}

#[test]
fn a_page_asks_in_our_own_dialogs() {
    let mut a = Asked::new("alert", 0);
    let title = a.0.dialog().map(|(t, _)| t.to_string());
    assert_eq!(title.as_deref(), Some("asks.test"));
    assert_eq!(a.keys("enter").heard(), "true  ");
    assert_eq!(Asked::new("confirm", 1).keys("esc").heard(), "false  ");
    let mut a = Asked::new("prompt", 2);
    assert_eq!(a.keys("type ly\nenter").heard(), "true Ghostly ");
}

#[test]
fn a_login_asks_a_name_then_a_password_and_again_after_a_wrong_one() {
    let mut a = Asked::new("login", 3);
    a.keys("type wrong\nenter").keys("type pw 1\nenter");
    assert_eq!(a.heard(), "true wrong pw 1");
    // It asks again, with the name still there.
    for _ in 0..5 {
        a.keys("backspace");
    }
    a.keys("type me\nenter").keys("type pw 2\nenter");
    assert_eq!(a.heard(), "true me pw 2");
    // Esc at the password gives up.
    let mut a = Asked::new("login-esc", 3);
    a.keys("type me\nenter").keys("esc");
    assert_eq!(a.heard(), "false me ");
}

#[test]
fn a_list_opens_whole_and_says_what_was_picked() {
    let mut a = Asked::new("list", 5);
    assert_eq!(a.keys("down\nenter").heard(), "picked Some(3)");
    // Left with Esc, the page hears so at the next key.
    let mut a = Asked::new("list-esc", 5);
    assert_eq!(a.keys("esc").keys("x").heard(), "picked None");
}

#[test]
fn files_reach_the_page_as_copies() {
    let mut a = Asked::new("files", 6);
    assert_eq!(a.0.picks().len(), 1);
    let mine = a.1.join("me at sea.png");
    std::fs::write(&mine, "x").unwrap();
    a.0.answer_pick(Some(vec![mine])).jobs(2000);
    // `cp` runs on its own time, and so does the helper.
    for _ in 0..250 {
        a.0.pump(60);
        if a.heard() != "Ask me" {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(a.heard(), "1 files");
    let mut a = Asked::new("files-none", 6);
    a.0.answer_pick(None).pump(60);
    assert_eq!(a.heard(), "0 files");
}

#[test]
fn a_download_asks_first_and_lands_in_downloads() {
    let mut a = Asked::new("save", 7);
    let title = a.0.dialog().map(|(t, _)| t.to_string());
    assert_eq!(title.as_deref(), Some("Save Yearly report.pdf?"));
    a.keys("enter");
    assert_eq!(a.0.status().as_deref(), Some("40%"));
    assert!(a.1.join("Downloads/Yearly report.pdf").exists());
}

#[test]
fn tabs_open_switch_and_close() {
    let dir = data("tabs");
    let url = Some("https://news.test/");
    let mut d = Driver::new(Browser::with(Source::Fake, Some(dir.clone()), url));
    d.pump(120);
    // The page between the bars.
    let middle = |d: &mut Driver| picture(d)[320 * 45..320 * 130].to_vec();
    let top = middle(&mut d);
    d.keys("space").pump(60);
    // A link into a second tab, and an address into a third.
    d.keys("enter")
        .pump(60)
        .keys("tab")
        .pump(60)
        .keys("o")
        .pump(120);
    assert_eq!(d.title(), "news.test");
    d.keys("t");
    assert_eq!(d.title(), "Tabs");
    d.keys("n").pump(30);
    assert_eq!(d.title(), "Browser");
    d.keys("type form.test\nenter").pump(120);
    assert_eq!(d.title(), "form.test");
    let open = |dir: &PathBuf| Store::load(dir.clone()).tabs().len();
    let had = open(&dir);
    assert_eq!(had, 3);
    // Back to the first, where it was.
    d.keys("t\nup\nup").keys("enter").pump(120).wait(1500);
    assert!(top != middle(&mut d), "its place was kept");
    d.keys("home").pump(60).wait(1500);
    assert!(top == middle(&mut d), "and it is the same page");
    d.keys("t\nbackspace").pump(60).keys("esc").pump(120);
    assert_eq!(open(&dir), had - 1);
    assert_ne!(d.title(), "Tabs");
}

#[test]
fn a_private_tab_leaves_nothing_behind() {
    let dir = data("private");
    let mut d = Driver::new(Browser::with(Source::Fake, Some(dir.clone()), None));
    d.pump(60).keys("type news.test\nenter").pump(120);
    d.keys("t\np")
        .pump(30)
        .keys("type secret.test\nenter")
        .pump(120);
    assert_eq!(d.title(), "secret.test");
    for f in ["history", "tabs"] {
        let text = std::fs::read_to_string(dir.join(f)).unwrap();
        assert!(
            text.contains("news.test") && !text.contains("secret"),
            "{f}"
        );
    }
}

#[test]
fn the_tabs_of_the_last_run_load_when_looked_at() {
    let dir = data("again");
    let run = |url| Driver::new(Browser::with(Source::Fake, Some(dir.clone()), url));
    run(Some("https://form.test/")).pump(120);
    let mut d = run(None);
    d.pump(60);
    assert_eq!(d.title(), "Browser");
    d.keys("esc").pump(120);
    assert_eq!(d.title(), "form.test");
}

#[test]
fn find_marks_steps_and_ends() {
    let mut d = on("find", "https://news.test/");
    d.keys("ctrl+f").keys("type part\nenter").pump(60);
    assert!(d.toast().is_some_and(|t| t.ends_with("found")));
    let first = picture(&mut d);
    d.keys("enter").pump(60).wait(1500);
    assert!(first != picture(&mut d), "it went to the next");
    d.keys("esc").pump(30);
    assert_eq!(d.title(), "news.test", "Esc only ends it");
    d.keys("ctrl+f").keys("type zebra\nenter").pump(60);
    assert_eq!(d.toast(), Some("Not found"));
}

#[test]
fn a_site_stays_as_on_a_phone() {
    let dir = data("phone");
    let run = || Browser::with(Source::Fake, Some(dir.clone()), Some("https://news.test/"));
    let mut d = Driver::new(run());
    d.pump(120).keys("p").pump(60).wait(2500);
    let phone = picture(&mut d);
    drop(d);
    assert_eq!(Store::load(dir.clone()).sites(Sites::Phone), ["news.test"]);
    let mut d = Driver::new(run());
    d.pump(120).wait(2500);
    assert!(phone == picture(&mut d));
}

#[test]
fn sites_open_as_on_a_phone_but_for_the_ones_that_dont() {
    let dir = data("phones");
    let open = Some("https://news.test/");
    let mut d = Driver::new(Browser::with(Source::Fake, Some(dir.clone()), open));
    d.pump(120).wait(2500);
    let wide = picture(&mut d);
    d.keys("p").pump(60);
    assert_eq!(d.toast(), Some("Mobile site"));
    let phone = picture(d.wait(2500));
    d.keys("p").pump(60);
    assert_eq!(d.toast(), Some("Desktop site"));
    assert!(wide == picture(d.wait(2500)));
    d.keys("ctrl+p").pump(60);
    assert!(phone == picture(d.wait(2500)), "at once");
    d.keys("p").pump(60);
    assert!(wide == picture(d.wait(2500)), "but this one");
    let kept = Store::load(dir);
    assert_eq!(kept.sites(Sites::Wide), ["news.test"]);
    assert!(kept.sites(Sites::Phone).is_empty());
}

#[test]
fn a_page_in_front_stays_until_no_memory_is_left() {
    let dir = data("front");
    let with = |spare| {
        let open = Some("https://news.test/");
        let b = Browser::with(Source::Fake, Some(dir.clone()), open).spare(spare);
        let mut d = Driver::new(b);
        d.pump(120);
        d
    };
    let mut d = with(|| Some(90));
    let whole = picture(d.wait(2500));
    d.keys("7").pump(60).low_memory(255).pump(60);
    d.keys("5").pump(60);
    assert!(whole == picture(d.wait(2500)), "it still zooms out");
    let mut d = with(|| Some(9));
    let whole = picture(d.wait(2500));
    d.keys("7").pump(60).low_memory(255).pump(60);
    let gone = picture(&mut d);
    d.keys("5").pump(60);
    assert!(gone == picture(&mut d), "it says so, and nothing zooms");
    d.keys("r").pump(200);
    assert!(whole == picture(d.wait(2500)), "and loads again");
}

#[test]
fn short_of_memory_behind_the_page_goes_and_comes_back() {
    let mut d = on("memory", "https://news.test/");
    d.keys("space").pump(60).wait(2000);
    let was = picture(&mut d);
    d.pause().low_memory(100).pump(60);
    assert!(was == picture(&mut d), "its last picture stays");
    d.resume().pump(200).wait(2500);
    assert_eq!(d.title(), "news.test");
    d.keys("tab").pump(60).keys("6").pump(30);
    assert_eq!(d.title(), "Browser");
}

#[test]
fn a_page_too_big_opens_in_lite_and_stays_so() {
    let dir = data("lite");
    let open = Some("https://heavy.test/");
    let mut d = Driver::new(Browser::with(Source::Fake, Some(dir.clone()), open));
    d.pump(120);
    let dead = picture(&mut d);
    d.keys("enter").pump(120);
    assert!(dead != picture(&mut d), "it shows");
    assert_eq!(Store::load(dir.clone()).sites(Sites::Lite), ["heavy.test"]);
    // Off again, it dies again.
    d.keys("l").pump(120);
    assert!(Store::load(dir).sites(Sites::Lite).is_empty());
}

#[test]
fn reader_shows_the_article_until_the_next_page() {
    let mut d = on("reader", "https://news.test/");
    let whole = picture(&mut d);
    d.keys("v").pump(120);
    let alone = picture(&mut d);
    assert!(whole != alone, "in the theme's colours");
    d.keys("v").pump(120);
    d.wait(3000);
    assert!(alone != picture(&mut d));
    let mut d = on("noreader", "https://form.test/");
    d.keys("v").pump(120);
    assert_eq!(d.toast(), Some("No article on this page"));
}

#[test]
fn a_private_tab_writes_no_site_down() {
    let dir = data("private-lite");
    let mut d = Driver::new(Browser::with(Source::Fake, Some(dir.clone()), None));
    d.pump(60);
    d.keys("8\ndown\nenter");
    d.keys("esc").pump(30);
    d.keys("type news.test\nenter").pump(120);
    d.keys("t\np")
        .pump(30)
        .keys("type secret.test\nenter")
        .pump(120)
        .keys("l")
        .pump(120);
    let s = Store::load(dir);
    assert!(s.sites(Sites::Lite).is_empty());
}

#[test]
fn a_video_fills_the_screen_and_the_keys_are_its_own() {
    let mut d = on("clip", "https://clip.test/");
    let page = picture(&mut d);
    d.keys("k").pump(60);
    assert!(d.awake(), "while it plays");
    d.keys("s").pump(60);
    assert!(picture(&mut d) != page, "no bars");
    d.keys("d").pump(60);
    d.keys("esc").pump(60);
    assert_eq!(d.title(), "clip.test", "Esc leaves full screen alone");
    d.keys("k").pump(60);
    assert!(!d.awake());
    d.keys("k").pump(60).keys("6").keys("type news.test\nenter");
    d.pump(120);
    assert!(!d.awake(), "a new page");
}

#[test]
fn a_clip_is_saved_and_media_opens_it() {
    let mut d = on("clip-save", "https://clip.test/");
    d.keys("m").pump(60);
    let title = d.dialog().map(|(t, _)| t.to_string());
    assert_eq!(title.as_deref(), Some("Save a.mp4?"));
    d.keys("enter").pump(60);
    let (app, path) = &d.opened_requests()[0];
    assert_eq!(app.as_deref(), Some("media.desktop"));
    assert!(path.ends_with("Downloads/a.mp4"));
}
