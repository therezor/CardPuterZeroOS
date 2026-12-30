//! The browser's real page over the fake engine, into mockups/browser. Run
//! from the workspace root:
//!
//!     cargo run -p gh0st-browser --example mockups
//!
//! As a test it draws every scene under the design lint.

use gh0st_app::testing::Driver;
use gh0st_browser::app::Browser;
use gh0st_browser::helper::Source;
use gh0st_browser::proto::Sites;
use gh0st_browser::store::Store;
use std::path::PathBuf;

/// A data folder with a few bookmarks and visits.
fn data(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "gh0st-browser-mockups-{}-{name}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let mut s = Store::load(d.clone());
    for (u, t) in [
        ("https://news.test/3", "More on part 3"),
        ("https://weather.test/", "Weather: rain until noon"),
        ("https://maps.test/kyiv", "Kyiv on the map"),
        ("https://wiki.test/Cardputer", "Cardputer"),
    ] {
        s.visited(u, t);
    }
    s.mark("https://news.test/", "Small screens, big web");
    s.mark("https://mail.test/", "Mail");
    d
}

fn at(name: &str, url: Option<&str>) -> Driver {
    let dir = data(name);
    // Its things are found from the top, a tap each.
    Store::load(dir.clone()).set_site(Sites::Phone, "asks.test", true);
    let mut d = Driver::new(Browser::with(Source::Fake, Some(dir), url));
    d.pump(120);
    d.frame();
    d
}

/// Runs each scene and hands the driver over at the moment to show.
fn each_scene(mut each: impl FnMut(&str, &mut Driver)) {
    let mut d = at("go", None);
    each("01-go", &mut d);
    d.keys("type wea");
    each("02-go-typed", &mut d);
    d.keys("type ther kyiv");
    each("03-go-search", &mut d);
    d.keys("enter").pump(120);
    each("04-results", &mut d);

    let mut d = at("page", Some("https://news.test/"));
    each("05-page", &mut d);
    d.keys("x").pump(60).keys("c").pump(60);
    each("06-frame-moved", &mut d);
    d.keys("8");
    each("10-menu", &mut d);
    d.keys("esc\nhelp");
    each("11-help", &mut d);
    d.keys("esc\nz").pump(60).keys("enter").pump(60);
    each("07-close", &mut d);
    d.keys("x").pump(60);
    each("08-jump", &mut d);
    d.keys("help");
    each("12-help-close", &mut d);
    d.keys("esc\ndown c").wait(700).keys("up c").pump(30);
    each("13-pointer", &mut d);
    d.keys("esc").pump(60);
    for _ in 0..5 {
        d.keys("x").pump(60);
    }
    each("09-bars-away", &mut d);
    d.keys("p").pump(120).keys("7").pump(60).wait(2500);
    each("14-phone-larger", &mut d);

    let mut d = at("form", Some("https://form.test/"));
    d.keys("enter").pump(60).keys("f").pump(60);
    each("15-field-found", &mut d);
    d.keys("enter").pump(60);
    each("16-typing-empty", &mut d);
    d.keys("type ghost@example").pump(60);
    each("17-typing", &mut d);
    d.keys("tab").pump(60).keys("type hunter2").pump(60);
    each("18-password", &mut d);
    d.keys("alt").pump(30);
    each("19-password-shown", &mut d);
    d.keys("tab").pump(60);
    each("20-long-text", &mut d);
    d.keys("esc").pump(60);
    each("21-typing-done", &mut d);

    for (name, url) in [
        ("22-offline", "https://offline.test/"),
        ("23-unsafe", "https://unsafe.test/"),
        ("24-memory", "https://heavy.test/"),
        ("25-loading", "http://slow.test/"),
    ] {
        each(name, &mut at(name, Some(url)));
    }
    for (n, name) in [
        "30-alert",
        "31-confirm",
        "32-prompt",
        "33-login",
        "34-leave",
        "35-list",
        "",
        "36-save",
    ]
    .iter()
    .enumerate()
    {
        if name.is_empty() {
            continue;
        }
        let mut d = at(name, Some("https://asks.test/"));
        for _ in 0..n + 2 {
            d.keys("x").pump(30);
        }
        d.keys("enter").pump(60);
        each(name, &mut d);
        if *name == "33-login" {
            d.keys("type me\nenter");
            each("33-login-password", &mut d);
        }
        if *name == "36-save" {
            d.keys("enter").pump(60);
            each("37-saving", &mut d);
        }
    }
    let mut d = at("date", Some("https://asks.test/"));
    d.keys("x").pump(60).keys("enter").pump(60);
    each("38-date", &mut d);

    let mut d = at("find", Some("https://news.test/"));
    d.keys("ctrl+f");
    each("40-find", &mut d);
    d.keys("type part\nenter").pump(60);
    each("41-found", &mut d);

    let mut d = at("tabs", Some("https://news.test/"));
    for u in ["form.test", "wiki.test/Cardputer"] {
        d.keys("t\nn").pump(30);
        d.keys(&format!("type {u}\nenter")).pump(120);
    }
    d.keys("t\np")
        .pump(30)
        .keys("type bank.test\nenter")
        .pump(120);
    d.keys("t");
    each("42-tabs", &mut d);
    d.keys("8");
    each("43-tabs-menu", &mut d);
    let mut d = at("menu", Some("https://news.test/"));
    d.keys("8\ndown\ndown\ndown\ndown\ndown\ndown\ndown");
    each("44-menu-more", &mut d);

    let mut d = at("reader", Some("https://wiki.test/Cardputer"));
    d.keys("v").pump(120);
    each("45-reader", &mut d);
    let mut d = at("no-article", Some("https://form.test/"));
    d.keys("v").pump(120);
    each("46-no-article", &mut d);
    let mut d = at("clip", Some("https://clip.test/"));
    d.keys("8\ndown\ndown\ndown\ndown\ndown");
    each("47-menu-clip", &mut d);
    d.keys("esc\nf").pump(60);
    each("48-full-screen", &mut d);
    d.keys("help").pump(60);
    each("49-full-screen-help", &mut d);

    let mut d = Driver::new(Browser::with(
        Source::Missing,
        Some(data("missing")),
        Some("https://news.test/"),
    ));
    each("26-missing", &mut d);
}

fn main() {
    let out = PathBuf::from("mockups/browser");
    std::fs::create_dir_all(&out).unwrap();
    each_scene(|name, d| {
        d.save(&out.join(format!("{name}.png"))).unwrap();
        println!("{name}");
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_scene_passes_the_design_lint() {
        let mut bad = Vec::new();
        each_scene(|name, d| {
            for f in d.lint() {
                bad.push(format!("{name}: {f}"));
            }
        });
        assert!(bad.is_empty(), "{}", bad.join("\n"));
    }
}
