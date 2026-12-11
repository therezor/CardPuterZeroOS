//! What the Store says, in one place.

use gh0st_app::Tone;
use gh0st_core::i18n::{tr, tr_arg};
use gh0st_core::store::{Flags, Outcome};
use gh0st_core::update::size_text;

/// Help's About section.
pub const ABOUT: &str = "The Store lists every app in M5Stack's catalog, \
read straight from M5. Each download must match the SHA-256 M5 gives for \
it. Gh0st doesn't review the apps. Each runs in its own sandbox, apart from \
your secrets and other apps. No account, no device ID.";

/// Asked before installing apps named like a system package: what the
/// install does to it. `names`: the Store apps' titles.
pub fn shared(names: &[String]) -> (String, String) {
    let line = tr("A system package has the same name. Installing replaces it.");
    match names {
        [one] => (tr_arg("Replace {name}?", "{name}", one), line.to_string()),
        _ => (
            tr_arg("Replace {name}?", "{name}", names.join(tr(", "))),
            tr("System packages have the same names. Installing replaces them.").to_string(),
        ),
    }
}

/// For a description the device can't draw.
pub const NO_ENGLISH: &str = "M5's description of this app isn't in English yet.";

/// What the app uses, in M5's permission words, as pills for its page.
pub fn pills(f: Flags) -> Vec<(&'static str, Tone)> {
    [
        (Flags::SERVICE, "Service"),
        (Flags::NETWORK, "Network"),
        (Flags::CAMERA, "Camera"),
        (Flags::MICROPHONE, "Mic"),
        (Flags::HARDWARE, "Pins"),
        (Flags::DISPLAY, "Display"),
        (Flags::IMU, "Motion"),
    ]
    .into_iter()
    .filter(|(b, _)| f.has(*b))
    .map(|(_, w)| (tr(w), Tone::Info))
    .collect()
}

/// The most letters a tile's name shows whole, in its 73 px.
pub const TILE_LETTERS: usize = 8;

/// What the list of installed apps is called, on its tile, its row and
/// in the top bar: "Installed" would lose its end on a tile.
pub const MY_APPS: &str = "My apps";

/// A category's Lucide icon and its short name for a tile, of at most
/// [`TILE_LETTERS`].
pub fn category(name: &str, compact: bool) -> (&'static str, &str) {
    let (icon, short) = match name {
        "Games" => ("gamepad-2", "Games"),
        "Radio & Comms" => ("radio-tower", "Radio"),
        "Hardware & IoT" => ("cpu", "Hardware"),
        "System Tools" => ("wrench", "Tools"),
        "Media" => ("music", "Media"),
        "Creative & Office" => ("palette", "Creative"),
        "Security" => ("shield", "Security"),
        "Lifestyle" => ("heart", "Life"),
        "AI" => ("sparkles", "AI"),
        "Development" => ("code-xml", "Dev"),
        "Education" => ("graduation-cap", "Learn"),
        "Emulators" => ("joystick", "Retro"),
        other => return ("package", other),
    };
    (icon, tr(if compact { short } else { name }))
}

/// A failed run, for a toast: what went wrong, in a few words.
pub fn outcome(o: Outcome, op: &str, title: &str) -> String {
    match o {
        Outcome::Offline => tr("No network: join Wi-Fi in Settings").into(),
        Outcome::BadSignature => tr("The app list failed its signature check").into(),
        Outcome::Stale => tr("The app list is out of date. Try again later").into(),
        Outcome::Clock => tr("The clock is behind: set it in Settings").into(),
        Outcome::Checksum => tr_arg(
            "{title} didn't match the list. Nothing changed",
            "{title}",
            title,
        ),
        Outcome::Changed => tr_arg("{title} changed. Try again", "{title}", title),
        Outcome::Depends => tr_arg("{title} needs a package Gh0st OS lacks", "{title}", title),
        Outcome::Locked => tr("Another install is running. Try again soon").into(),
        Outcome::Space => tr("Not enough space").into(),
        Outcome::Battery => tr("Battery low: charge to install").into(),
        _ if op == "refresh" => tr("Couldn't get the app list").into(),
        _ if op == "remove" => tr_arg("Couldn't remove {title}", "{title}", title),
        _ => tr_arg("Couldn't install {title}", "{title}", title),
    }
}

/// "AcidZero · 0.2.0 · 58 KB".
pub fn line(author: &str, version: &str, size: u64) -> String {
    let mut parts = Vec::new();
    if !author.is_empty() {
        parts.push(author.to_string());
    }
    parts.push(version.to_string());
    parts.push(size_text(size));
    parts.join(" \u{b7} ")
}

pub fn apps(n: usize) -> String {
    match n {
        1 => tr("1 app").into(),
        n => tr_arg("{count} apps", "{count}", n),
    }
}

pub fn updates(n: usize) -> String {
    match n {
        1 => tr("1 app update").into(),
        n => tr_arg("{count} app updates", "{count}", n),
    }
}

/// How long ago the list was fetched: "today", "3 days ago".
pub fn age(secs: u64) -> String {
    match secs / 86_400 {
        0 => tr("today").into(),
        1 => tr("yesterday").into(),
        n => tr_arg("{count} days ago", "{count}", n),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shared_name_is_asked_about_by_title() {
        use gh0st_core::i18n::{Language, set_language};

        let (title, line) = shared(&["Loki".into()]);
        assert_eq!(title, "Replace Loki?");
        assert!(line.starts_with("A system package"));
        let (title, line) = shared(&["Loki".into(), "Htop".into()]);
        assert_eq!(title, "Replace Loki, Htop?");
        assert!(line.starts_with("System packages"));
        set_language(Language::SimplifiedChinese);
        let (title, line) = shared(&["Loki".into(), "Htop".into()]);
        assert_eq!(title, "替换 Loki、Htop？");
        assert!(line.starts_with("系统已有同名软件包"));
    }

    #[test]
    fn a_tile_s_name_fits_its_tile() {
        let names = [
            "Games",
            "Radio & Comms",
            "Hardware & IoT",
            "System Tools",
            "Media",
            "Creative & Office",
            "Security",
            "Lifestyle",
            "AI",
            "Development",
            "Education",
            "Emulators",
        ];
        for n in names {
            let short = category(n, true).1;
            assert!(short.len() <= TILE_LETTERS, "{short}");
        }
        assert!(MY_APPS.len() <= TILE_LETTERS);
    }

    #[test]
    fn pills_are_m5s_words_and_all_info() {
        use gh0st_core::i18n::{Language, set_language};

        let flags = Flags::parse("service,scripts,network,camera");
        for (language, words) in [
            (Language::English, ["Service", "Network", "Camera"]),
            (Language::SimplifiedChinese, ["服务", "网络", "相机"]),
        ] {
            set_language(language);
            let p = pills(flags);
            assert_eq!(p.iter().map(|(w, _)| *w).collect::<Vec<_>>(), words);
            assert!(p.iter().all(|(_, t)| *t == Tone::Info));
        }
        set_language(Language::English);
    }

    #[test]
    fn a_changed_app_s_toast_fits() {
        let t = gh0st_ui::theme::Theme::default();
        let icon = gh0st_ui::icon::IconSize::Tiny as i32;
        let room = t.m.width - 2 * t.m.margin - (8 + icon + 5 + 8);
        let text = outcome(Outcome::Changed, "install", "AcidZero");
        assert!(t.f.small_bold.measure(&text) <= room, "{text}");
    }

    #[test]
    fn a_line_skips_a_missing_author() {
        assert_eq!(line("", "1.0", 2048), "1.0 \u{b7} 2 kB");
    }
}
