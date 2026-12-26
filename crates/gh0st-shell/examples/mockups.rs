//! Renders the review mockups at panel size and 3x. Home, the switcher and
//! Settings come from their real views; data is made up. Run from the
//! workspace root:
//!
//!     GH0ST_STOCK=<launcher>/projects/APPLaunch/APPLaunch \
//!     GH0ST_CJK_FONT=$GH0ST_STOCK/share/font/NotoSansCJK-Regular.ttc \
//!     cargo run -p gh0st-shell --example mockups
//!
//! Both env vars are optional.

use gh0st_core::keys::{Key, State, code};
use gh0st_core::notify::Notice;
use gh0st_core::player::Playing;
use gh0st_core::usage::{AppUsage, SystemUsage};
use gh0st_shell::home::{self, Entry, Home, Icon, Layout, Size};
use gh0st_shell::notices;
use gh0st_shell::power::Power;
use gh0st_shell::prompt::{self, Ask, Kind, Origin};
use gh0st_shell::switcher::{self, Card, Switcher};
use gh0st_ui::Canvas;
use gh0st_ui::color::{Color, hex};
use gh0st_ui::geom::Rect;
use gh0st_ui::icon::{self, IconSize};
use gh0st_ui::snapshot::write_png;
use gh0st_ui::theme::{self, Theme, Tone};
use gh0st_ui::toast::Toast;
use gh0st_ui::wallpaper;
use gh0st_ui::widgets::{self, Battery, Net, Status, Visual};
use std::path::{Path, PathBuf};

/// The notifications' clock.
const NOW: u64 = 1_800_000_000;

fn entries(stock: Option<&Path>) -> Vec<Entry> {
    let png = |file: &str, tint: usize| match stock
        .map(|s| Icon::picture(&s.join("share/images").join(file)))
    {
        Some(Ok(icon)) => icon,
        _ => Icon::Letter { tint },
    };
    let e = |name: &str, note: &str, icon: Icon| Entry {
        id: name.to_lowercase(),
        name: name.to_string(),
        note: note.to_string(),
        icon,
        count: 0,
        folder: String::new(),
        is_folder: false,
        seen: 0,
    };
    vec![
        e(
            "Terminal",
            "Shell on this device",
            Icon::System {
                name: "square-terminal",
            },
        ),
        e(
            "Settings",
            "Wi-Fi, display, sound",
            Icon::System { name: "settings" },
        ),
        e("Store", "Find and install apps", png("store_100.png", 2)),
        e("Camera", "Photos and video", png("camera_100.png", 3)),
        e("Files", "Browse the SD card", png("file_100.png", 2)),
        e("Music", "Play local audio", png("music_100.png", 5)),
        e("Recorder", "Record from the mic", png("rec_100.png", 3)),
        e("备忘录", "Notes", Icon::Letter { tint: 4 }),
        e(
            "Keyboard Guide",
            "Learn the Fn and Sym keys",
            png("Keyboard.png", 1),
        ),
    ]
}

fn status<'a>(dock: &'a [Visual<'a>], front: Option<usize>, title: &'a str) -> Status<'a> {
    Status {
        dock,
        front,
        icon: "",
        title,
        context: "",
        tabs: &[],
        front_tab: 0,
        item: None,
        clock: "14:32",
        battery: Some(Battery {
            percent: 87,
            charging: false,
        }),
        net: Net::Wifi(3),
        bluetooth: true,
        tools: false,
        root: false,
        notices: 0,
    }
}

/// Which picture the scenes stand on: `GH0ST_WALLPAPER` as the shell
/// reads it, aurora when unset.
fn picture() -> String {
    std::env::var("GH0ST_WALLPAPER").unwrap_or_else(|_| "aurora".into())
}

/// A canvas on home's picture, or the lock's.
fn grounded(t: &Theme, lock: bool) -> Canvas {
    let mut c = Canvas::new(t.m.width, t.m.height);
    c.fill(c.bounds(), t.c.bg);
    let (w, h) = (t.m.width as usize, t.m.height as usize);
    if let Some(p) = wallpaper::builtin(&picture(), &t.c, w, h) {
        let b = wallpaper::bake(&p, &t.c, t.m.bar_h as usize, t.m.hint_h as usize);
        c.set_backdrop(Some(if lock { b.lock } else { b.home }));
    }
    c
}

fn new_canvas(t: &Theme) -> Canvas {
    grounded(t, false)
}

/// Two apps left open: Music and the terminal.
fn open_apps(stock: Option<&Path>, n: usize) -> Vec<Card> {
    let all = entries(stock);
    let pick = ["Music", "Terminal", "Files", "Camera", "Recorder", "Store"];
    pick.iter()
        .take(n)
        .filter_map(|name| all.iter().find(|e| e.name == *name))
        .map(|e| Card {
            id: e.id.clone(),
            name: e.name.clone(),
            icon: e.icon.clone(),
            state: switcher::State::Paused,
        })
        .collect()
}

fn dock<'a>(t: &Theme, apps: &'a [Card]) -> Vec<Visual<'a>> {
    apps.iter()
        .map(|c| home::visual(t, &c.icon, &c.name, Size::Tiny))
        .collect()
}

/// Home's pins in the scenes: the terminal and Settings.
fn pins() -> Vec<String> {
    vec!["terminal".into(), "settings".into()]
}

fn home(t: &Theme, stock: Option<&Path>, layout: Layout, search: Option<&str>) -> Canvas {
    let mut h = Home::new(entries(stock), &pins(), layout, t);
    match search {
        Some(q) => {
            h.start_search();
            q.chars().for_each(|ch| h.type_char(ch));
        }
        None => h.select(1),
    }
    let apps = open_apps(stock, 2);
    let d = dock(t, &apps);
    let mut c = new_canvas(t);
    h.draw(&mut c, t, &status(&d, Some(0), ""), 0);
    c
}

/// Search with the caret moved back into the query, to fix a letter.
fn home_caret(t: &Theme, stock: Option<&Path>) -> Canvas {
    let mut h = Home::new(entries(stock), &pins(), Layout::List, t);
    h.start_search();
    "recrd".chars().for_each(|ch| h.type_char(ch));
    let left = Key {
        code: code::LEFT,
        state: State::Press,
        ch: None,
        text: None,
        shift: false,
        ctrl: false,
        alt: false,
        fn_: true,
    };
    h.search_key(&left);
    h.search_key(&left);
    let apps = open_apps(stock, 2);
    let d = dock(t, &apps);
    let mut c = new_canvas(t);
    h.draw(&mut c, t, &status(&d, Some(0), ""), 0);
    c
}

/// Home with Camera, Music and Recorder in a Media folder, the folder and
/// Music pinned: the folder's tile selected, or the folder open.
fn folders(t: &Theme, stock: Option<&Path>, layout: Layout, open: bool) -> Canvas {
    let mut all = entries(stock);
    for e in &mut all {
        if ["Camera", "Music", "Recorder"].contains(&e.name.as_str()) {
            e.folder = "Media".into();
        }
    }
    let mut pins = pins();
    pins.extend(["folder:Media".into(), "music".into()]);
    let mut h = Home::new(all, &pins, layout, t);
    h.select(2);
    if open {
        h.enter_folder(0);
        h.settle(1000);
        h.select(1);
    }
    let apps = open_apps(stock, 2);
    let d = dock(t, &apps);
    let mut c = new_canvas(t);
    h.draw(&mut c, t, &status(&d, Some(0), ""), 0);
    c
}

fn charging(t: &Theme, stock: Option<&Path>, percent: u8) -> Canvas {
    let mut h = Home::new(entries(stock), &pins(), Layout::Grid, t);
    h.select(1);
    let mut s = status(&[], Some(0), "");
    s.battery = Some(Battery {
        percent,
        charging: true,
    });
    let mut c = new_canvas(t);
    h.draw(&mut c, t, &s, 0);
    c
}

fn switcher_scene(t: &Theme, stock: Option<&Path>, n: usize, at: usize) -> Canvas {
    let mut s = Switcher::new(t);
    let mut apps = open_apps(stock, n);
    if n > 3 {
        apps[2].state = switcher::State::Closing;
    }
    // The terminal runs behind, so it has a CPU figure.
    apps[1].state = switcher::State::Running;
    let figures = [
        (38_400, None),
        (11_900, Some(2.4)),
        (0, None),
        (61_700, None),
        (6_100, None),
    ];
    let usage: Vec<(&str, AppUsage)> = apps
        .iter()
        .zip(figures)
        .map(|(a, (mem_kb, cpu))| (a.id.as_str(), AppUsage { mem_kb, cpu }))
        .collect();
    let system = SystemUsage {
        used_kb: 221_000,
        total_kb: 360_448,
        cpu: Some(if at == 0 { 100.0 } else { 6.8 }),
    };
    s.set_apps(apps.clone());
    s.set_usage(&usage, system);
    s.select(at);
    let d = s.dock(t);
    let mut c = new_canvas(t);
    s.draw(&mut c, t, &status(&d, Some(s.selected()), ""), 0);
    c
}

fn terminal(t: &Theme) -> Canvas {
    let mut c = Canvas::new(t.m.width, t.m.height);
    let bg = hex("#0b0f0d");
    c.fill(c.bounds(), bg);
    let green = hex("#3ddc97");
    let blue = hex("#6cb6ff");
    let fg = hex("#d7e3dc");
    let dim = hex("#7d8a84");
    let yellow = hex("#e8c468");
    type Span<'a> = (&'a str, Color, bool);
    let prompt = |cmd: &'static str| -> Vec<Span<'static>> {
        vec![
            ("pi@zero", green, true),
            (":", fg, false),
            ("~", blue, true),
            (cmd, fg, false),
        ]
    };
    let lines: Vec<Vec<Span>> = vec![
        prompt(" $ ls"),
        vec![
            ("Documents  Downloads  ", blue, true),
            ("notes.md  ", fg, false),
            ("projects", blue, true),
        ],
        prompt(" $ free -h | head -2"),
        vec![("       total   used   free  shared  buff/cache", fg, false)],
        vec![("Mem:   427Mi   58Mi  271Mi   1.2Mi       104Mi", fg, false)],
        prompt(" $ python3"),
        vec![("Python 3.13.5 on linux", fg, false)],
        vec![("Type \"help\" for more information.", dim, false)],
        vec![
            (">>> ", yellow, false),
            ("[n * n for n in range(8)]", fg, false),
        ],
        vec![("[0, 1, 4, 9, 16, 25, 36, 49]", fg, false)],
        vec![
            (">>> ", yellow, false),
            ("print(\"Привіт, 世界\")", fg, false),
        ],
        vec![("Привіт, 世界", fg, false)],
        vec![(">>> ", yellow, false)],
    ];
    let (cw, ch) = (6, 12);
    let ox = (t.m.width - 53 * cw) / 2;
    for (row, spans) in lines.iter().enumerate() {
        let y = row as i32 * ch + 10;
        let mut col = 0;
        for (s, color, bold) in spans {
            let f = if *bold { t.f.mono_bold } else { t.f.mono };
            for chr in s.chars() {
                let mut buf = [0u8; 4];
                f.draw(&mut c, ox + col * cw, y, chr.encode_utf8(&mut buf), *color);
                col += if (chr as u32) >= 0x2e80 { 2 } else { 1 };
            }
        }
        if row == lines.len() - 1 {
            c.fill(Rect::new(ox + col * cw, y - 9, cw, ch), fg);
        }
    }
    c
}

/// The lock screen: the field with that many dots, or None at rest.
fn lock(t: &Theme, field: Option<usize>, ready: bool, note: Option<(Tone, &str)>) -> Canvas {
    let mut s = status(&[], None, "");
    s.clock = "";
    let l = widgets::Lock {
        clock: "14:32",
        date: "Sunday 22 November",
        field,
        ready,
        note,
        bell: note.is_some_and(|(_, n)| n.ends_with("notifications")),
        line: None,
    };
    let mut c = grounded(t, true);
    widgets::lock_screen(&mut c, t, &s, &l);
    c
}

/// The lock at rest with what plays, and `waiting` notices.
fn lock_playing(t: &Theme, on: bool, title: &str, artist: &str, waiting: usize) -> Canvas {
    let mut s = status(&[], None, "");
    s.clock = "";
    let p = Playing {
        on,
        title: title.into(),
        artist: artist.into(),
    };
    let (icon, text) = gh0st_shell::lock::playing_line(&p);
    let count = waiting.to_string();
    let l = widgets::Lock {
        clock: "14:32",
        date: "Sunday 22 November",
        field: None,
        ready: true,
        note: (waiting > 0).then_some((Tone::Info, count.as_str())),
        bell: waiting > 0,
        line: Some((icon, &text)),
    };
    let mut c = grounded(t, true);
    widgets::lock_screen(&mut c, t, &s, &l);
    c
}

/// The unlock a third of the way through: the lock screen sliding up off
/// home.
fn unlocking(t: &Theme, stock: Option<&Path>) -> Canvas {
    let mut c = home(t, stock, Layout::Grid, None);
    let l = lock(t, None, true, None);
    let gone = t.m.height / 3;
    for y in 0..t.m.height - gone {
        c.row_mut(y).copy_from_slice(l.row(y + gone));
    }
    c
}

/// A keyring question, as the shell asks it.
fn ask(t: &Theme, origin: Origin, kind: Kind, typed: usize, checking: bool, wrong: bool) -> Canvas {
    let (icon, title) = prompt::bar(&origin);
    let mut s = status(&[], None, title);
    s.icon = icon;
    let a = Ask { origin, kind };
    let v = prompt::View {
        ask: &a,
        typed,
        checking,
        wrong,
        at: (236, 66),
    };
    let mut c = grounded(t, true);
    // A screenshot or a colour is asked over the frozen screen: here, the
    // terminal.
    match a.origin {
        Origin::Portal(_, "shot") => {
            let b = wallpaper::frozen(&terminal(t), &t.c, t.m.bar_h as usize, t.m.hint_h as usize);
            c.set_backdrop(Some(b));
        }
        Origin::Portal(_, "color") => {
            let px = terminal(t).pixels().to_vec();
            c.set_backdrop(Some(std::rc::Rc::new(gh0st_ui::canvas::Backdrop {
                frost: std::rc::Rc::new(px.clone()),
                back: px,
            })));
        }
        _ => {}
    }
    // The wallpaper an app asks for shows behind its question, unfrosted.
    if let Origin::Portal(_, "wallpaper") = a.origin {
        let (w, h) = (t.m.width as usize, t.m.height as usize);
        if let Some(p) = wallpaper::builtin("contour", &t.c, w, h) {
            let b = wallpaper::bake(&p, &t.c, t.m.bar_h as usize, t.m.hint_h as usize);
            c.set_backdrop(Some(b.home));
        }
    }
    prompt::draw(&mut c, t, &s, &v);
    c
}

fn approve() -> Kind {
    Kind::Approve {
        app: "Chromium".into(),
        what: "read \u{201c}GitHub token\u{201d}".into(),
    }
}

fn password(reason: &str) -> Kind {
    Kind::Password {
        reason: reason.into(),
        retry: false,
    }
}

/// Home's menu with row `sel` selected, scrolled to show it, and the
/// folder's card over it when `card` names one.
fn home_menu(t: &Theme, stock: Option<&Path>, sel: usize, card: Option<&str>) -> Canvas {
    let mut c = home(t, stock, Layout::Grid, None);
    let row = |label, choice, count, keys| home::MenuRow {
        label,
        choice,
        count,
        keys,
        dim: false,
    };
    let rows = [
        row("Pin Store", None, None, "p"),
        row("Folder", Some("None"), None, "o"),
        row("Layout", Some("Grid"), None, "l"),
        row("Sort", Some("Default"), None, ""),
        row("Find", None, None, "s"),
        row("Notifications", None, Some("2"), ""),
        row("Lock", None, None, "Tab"),
        row("Power", None, None, "Esc"),
    ];
    let top = home::menu_top(home::menu_fit(t), rows.len(), sel, 0);
    home::draw_menu(&mut c, t, &rows, sel, top);
    if let Some(name) = card {
        gh0st_shell::folder_card::FolderCard::new("store.desktop", "Store", name).draw(&mut c, t);
    }
    c
}

/// The last frame while the system goes down.
fn bye(t: &Theme, restart: bool, ask_switch: bool) -> Canvas {
    let mut c = Canvas::new(t.m.width, t.m.height);
    gh0st_shell::power::bye(&mut c, t, restart, ask_switch);
    c
}

/// The power dialog over home, or Restart held 60% of the way.
fn power(t: &Theme, held: bool) -> Canvas {
    let mut p = Power::default();
    if held {
        let six = gh0st_core::keys::Key {
            code: 7,
            state: gh0st_core::keys::State::Press,
            ch: Some('6'),
            text: Some('6'),
            shift: false,
            ctrl: false,
            alt: false,
            fn_: false,
        };
        p.key(&six, 0);
        p.tick(420);
    }
    let mut s = status(&[], None, "Power");
    s.icon = "power";
    let mut c = new_canvas(t);
    p.draw(&mut c, t, &s);
    c
}

fn low_battery(t: &Theme, stock: Option<&Path>) -> Canvas {
    let mut c = home(t, stock, Layout::Grid, None);
    let r = Rect::new(40, 30, 240, 110);
    let all = c.bounds();
    widgets::scrim(&mut c, t, all);
    let inner = widgets::card(&mut c, t, r, "Battery critically low", t.c.critical);
    icon::draw(
        &mut c,
        "plug-zap",
        IconSize::Large,
        inner.x + 2,
        inner.y + 6,
        t.c.critical,
    );
    let x = inner.x + 50;
    t.f.big.draw(&mut c, x, inner.y + 24, "3%", t.c.critical);
    t.f.body
        .draw(&mut c, x, inner.y + 43, "Shutting down in 12 s", t.c.fg);
    let foot = gh0st_shell::power::LOW_FOOT;
    assert!(
        t.f.small.measure(foot) <= inner.w,
        "the card holds its foot"
    );
    t.f.small
        .draw(&mut c, inner.x, inner.bottom() - 2, foot, t.c.muted);
    c
}

#[cfg_attr(test, allow(dead_code))]
fn main() {
    let stock = std::env::var_os("GH0ST_STOCK").map(PathBuf::from);
    let stock = stock.as_deref();
    let out = PathBuf::from("mockups");
    // Only our own PNGs go: Settings renders its pages into mockups/settings.
    std::fs::create_dir_all(&out).unwrap();
    for e in std::fs::read_dir(&out).unwrap().flatten() {
        if e.path().extension().is_some_and(|x| x == "png") {
            let _ = std::fs::remove_file(e.path());
        }
    }
    for palette in [theme::MINT, theme::NORD, theme::PAPER] {
        let tag = palette.name.to_lowercase();
        for (name, c) in &scenes(palette, stock, false) {
            write_png(c, &out.join(format!("{tag}-{name}.png")), 1).unwrap();
            write_png(c, &out.join(format!("{tag}-{name}@3x.png")), 3).unwrap();
        }
    }
    println!("wrote {}", out.display());
}

/// The notifications with the cursor on notice `at`, its text `pages` down.
fn notices_scene(t: &Theme, stock: Option<&Path>, at: usize, pages: usize) -> Canvas {
    let all = entries(stock);
    let row = |app: &str, title: &str, body: &str, ago: u64| {
        let e = all.iter().find(|e| e.name == app).unwrap_or(&all[0]);
        notices::Row {
            notice: Notice {
                app: e.id.clone(),
                tag: "t".into(),
                title: title.into(),
                body: body.into(),
                time: NOW - ago,
                ..Notice::default()
            },
            name: e.name.clone(),
            icon: e.icon.clone(),
        }
    };
    let mut p = notices::Panel::default();
    p.set(vec![
        row(
            "Terminal",
            "Scan stopped",
            "nmap is not installed in Kali yet. Run gh0st kali install in the \
             Terminal, then start the scan again.",
            240,
        ),
        row("Recorder", "Saved", "Interview 3, 12 min", 1500),
        row(
            "备忘录",
            "Shared note from the office",
            "The workshop moves to Thursday at ten. Bring the board, the \
             charger and two spare cards. We start with the radio tests, so \
             please update both units the evening before and check that they \
             pair. 午饭在二楼的食堂，下午两点继续。The notes are in \
             /home/pi/Documents/workshop/2026-12/agenda-and-notes-final.md",
            7300,
        ),
        row("Music", "Library ready", "214 songs", 90_000),
    ]);
    p.select(at);
    for _ in 0..pages {
        p.move_by(t, 1);
    }
    let mut c = new_canvas(t);
    let s = Status {
        icon: "bell",
        notices: 4,
        ..status(&[], None, "Notifications")
    };
    p.draw(&mut c, t, &s, NOW);
    c
}

/// A toast too long for its card, over the notice it is the colour of.
fn long_toast(t: &Theme, stock: Option<&Path>) -> Canvas {
    let mut c = notices_scene(t, stock, 0, 0);
    let text = "Can't open the recording: the card was taken out while it was \
                being saved. Put it back in and try again.";
    let bottom = t.m.height - t.m.hint_h;
    Toast::new(t, text, 0, 1500).draw(&mut c, t, bottom, Tone::Critical);
    c
}

/// The mockups are the fixtures: every screen, every palette, under the
/// design lint.
#[test]
fn every_screen_keeps_the_design_rules() {
    gh0st_ui::lint::start();
    for palette in theme::PALETTES {
        scenes(*palette, None, true);
    }
    let found = gh0st_ui::lint::take();
    gh0st_ui::lint::stop();
    assert!(found.is_empty(), "{found:#?}");
}

/// The shell's screens in a palette: the full set in Mint, or in each with
/// `all`.
/// The boot splash (`gh0st boot`), moving or at rest.
fn boot(t: &Theme, phase: Option<u8>) -> Canvas {
    let mut c = Canvas::new(t.m.width, t.m.height);
    widgets::splash(&mut c, t, phase);
    c
}

/// In the splash's place when the keyboard never comes.
fn no_keyboard(t: &Theme) -> Canvas {
    let mut c = Canvas::new(t.m.width, t.m.height);
    gh0st_shell::no_keyboard::draw(&mut c, t);
    c
}

fn scenes(palette: theme::Palette, stock: Option<&Path>, all: bool) -> Vec<(&'static str, Canvas)> {
    {
        // At `GH0ST_SIZE`, so another screen's layout can be seen and linted.
        let (w, h) = gh0st_ui::display::sim_size();
        let t = Theme::sized(palette, w, h);
        let mut scenes: Vec<(&str, Canvas)> = vec![
            ("home-grid", home(&t, stock, Layout::Grid, None)),
            ("home-list", home(&t, stock, Layout::List, None)),
            ("home-row", home(&t, stock, Layout::Row, None)),
            ("home-folders", folders(&t, stock, Layout::Grid, false)),
            ("home-folders-list", folders(&t, stock, Layout::List, false)),
            ("home-folder-open", folders(&t, stock, Layout::Grid, true)),
            ("switcher", switcher_scene(&t, stock, 2, 1)),
            ("notices", notices_scene(&t, stock, 1, 0)),
            ("notices-long", notices_scene(&t, stock, 0, 0)),
            ("notices-scrolled", notices_scene(&t, stock, 2, 1)),
            ("notices-toast", long_toast(&t, stock)),
            ("boot", boot(&t, Some(96))),
            ("boot-rest", boot(&t, None)),
            ("no-keyboard", no_keyboard(&t)),
            ("lock", lock(&t, None, true, None)),
            ("lock-unlocking", unlocking(&t, stock)),
            (
                "prompt-approve",
                ask(&t, Origin::Daemon(1), approve(), 0, false, false),
            ),
            (
                "prompt-account",
                ask(
                    &t,
                    Origin::Portal(1, "account"),
                    Kind::Approve {
                        app: "Chat".into(),
                        what: "see your name".into(),
                    },
                    0,
                    false,
                    false,
                ),
            ),
            (
                "prompt-wallpaper",
                ask(
                    &t,
                    Origin::Portal(2, "wallpaper"),
                    Kind::Approve {
                        app: "Media".into(),
                        what: "make this your wallpaper".into(),
                    },
                    0,
                    false,
                    false,
                ),
            ),
            (
                "prompt-screenshot",
                ask(
                    &t,
                    Origin::Portal(3, "shot"),
                    Kind::Approve {
                        app: "Chat".into(),
                        what: String::new(),
                    },
                    0,
                    false,
                    false,
                ),
            ),
            (
                "prompt-color",
                ask(
                    &t,
                    Origin::Portal(4, "color"),
                    Kind::PickColor,
                    0,
                    false,
                    false,
                ),
            ),
            (
                "prompt-password",
                ask(
                    &t,
                    Origin::Daemon(2),
                    password("git-credential-libsecret wants the keyring"),
                    6,
                    false,
                    false,
                ),
            ),
        ];
        if all || palette.name == "Mint" {
            scenes.extend([
                (
                    "home-grid-search",
                    home(&t, stock, Layout::Grid, Some("re")),
                ),
                (
                    "home-list-search",
                    home(&t, stock, Layout::List, Some("re")),
                ),
                ("home-row-search", home(&t, stock, Layout::Row, Some("re"))),
                ("home-search-caret", home_caret(&t, stock)),
                ("switcher-home", switcher_scene(&t, stock, 2, 0)),
                ("switcher-many", switcher_scene(&t, stock, 5, 4)),
                ("terminal", terminal(&t)),
                ("low-battery", low_battery(&t, stock)),
                ("charging-low", charging(&t, stock, 5)),
                ("charging-high", charging(&t, stock, 87)),
                ("lock-typing", lock(&t, Some(7), true, None)),
                (
                    "lock-checking",
                    lock(&t, Some(7), false, Some((Tone::Info, "Checking\u{2026}"))),
                ),
                (
                    "lock-wrong",
                    lock(&t, Some(0), true, Some((Tone::Critical, "Wrong password"))),
                ),
                (
                    "lock-wait",
                    lock(
                        &t,
                        Some(0),
                        false,
                        Some((Tone::Warning, "Try again in 12 s")),
                    ),
                ),
                (
                    "lock-no-password",
                    lock(&t, None, true, Some((Tone::Info, "No password set"))),
                ),
                ("lock-field", lock(&t, Some(0), true, None)),
                (
                    "lock-notices",
                    lock(&t, None, true, Some((Tone::Info, "2 notifications"))),
                ),
                (
                    "lock-playing",
                    lock_playing(&t, true, "Midnight City", "M83", 0),
                ),
                (
                    "lock-paused",
                    lock_playing(&t, false, "Bohemian Rhapsody (Remastered 2011)", "Queen", 0),
                ),
                (
                    "lock-playing-notices",
                    lock_playing(&t, true, "Midnight City", "M83", 2),
                ),
                ("home-menu-lock", home_menu(&t, stock, 6, None)),
                ("home-menu-folder", home_menu(&t, stock, 1, None)),
                ("home-folder-card", home_menu(&t, stock, 1, Some("Tools"))),
                ("home-power", power(&t, false)),
                ("home-power-hold", power(&t, true)),
                ("bye-off", bye(&t, false, false)),
                ("bye-battery", bye(&t, false, true)),
                ("bye-restart", bye(&t, true, false)),
                (
                    "prompt-wrong",
                    ask(
                        &t,
                        Origin::Daemon(2),
                        password("Chromium wants the keyring"),
                        0,
                        false,
                        true,
                    ),
                ),
                (
                    "prompt-checking",
                    ask(
                        &t,
                        Origin::Daemon(2),
                        password("Chromium wants the keyring"),
                        9,
                        true,
                        false,
                    ),
                ),
                (
                    "prompt-open",
                    ask(
                        &t,
                        Origin::Open,
                        password("Your password opens it for your apps."),
                        0,
                        false,
                        false,
                    ),
                ),
                (
                    "prompt-stale",
                    ask(&t, Origin::Stale, password(""), 3, false, false),
                ),
                // An app runs sudo.
                (
                    "prompt-root",
                    ask(
                        &t,
                        Origin::Root(1),
                        password("Zero Net Mon wants to run: zero-net-mon-wifiscan scan wlan1"),
                        4,
                        false,
                        false,
                    ),
                ),
            ]);
        }
        scenes
    }
}
