//! The browser's real page over the fake engine, into mockups/browser. Run
//! from the workspace root:
//!
//!     cargo run -p gh0st-browser --example mockups
//!
//! As a test it draws every scene under the design lint.

use gh0st_app::testing::Driver;
use gh0st_browser::app::Browser;
use gh0st_browser::helper::Source;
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
    let mut d = Driver::new(Browser::with(Source::Fake, Some(data(name)), url));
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
    d.keys("x").pump(60);
    each("06-jump", &mut d);
    d.keys("x").pump(60).keys("x").pump(60);
    each("07-jump-scrolled", &mut d);
    d.keys("space").pump(60);
    each("08-bars-away", &mut d);
    d.keys("w").pump(60).keys("7").pump(60).wait(2500);
    each("09-text-larger", &mut d);
    d.keys("8");
    each("10-menu", &mut d);
    d.keys("esc\nhelp");
    each("11-help", &mut d);

    let mut d = at("glide", Some("https://news.test/"));
    d.keys("down c").wait(700).keys("up c").pump(30);
    each("12-pointer", &mut d);
    d.keys("d").pump(60);
    each("13-desktop", &mut d);
    d.keys("enter").pump(60);
    each("14-desktop-close", &mut d);

    let mut d = at("form", Some("https://form.test/"));
    d.keys("f").pump(60);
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
