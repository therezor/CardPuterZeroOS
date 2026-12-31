//! The shell draws an app's top bar: the real shell under `--sim`, whose
//! frames compose overlays as gh0st's panel driver does, and a fake app
//! that speaks link version 4.

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// A linked app of version 4. It logs every message, answers `pause`, and
/// follows `$SIM_DIR/<name>.plan`: `wait <ms>`, `on <verb>`, `send <fields>`
/// (tab-separated), `trap` (log SIGTERM with the ms since start, and live
/// on) and `exit`.
const APP: &str = r#"#!/usr/bin/env python3
import os, select, signal, socket, sys, time
t0 = time.monotonic()
d = os.environ["SIM_DIR"]
me = os.path.basename(sys.argv[0])
def log(*a):
    with open(d + "/log", "a") as f:
        f.write(" ".join((me,) + a) + "\n")
log("argv", *sys.argv[1:])
s = socket.socket(fileno=int(os.environ["GH0ST_SHELL_FD"]))
def send(*f):
    s.send("\t".join(f).encode())
if os.environ.get("LINK_V", "4") != "none":
    send("hello", os.environ.get("LINK_V", "4"))
got = []
def pump(t):
    r, _, _ = select.select([s], [], [], t)
    if not r:
        return
    m = s.recv(8192)
    if not m:
        sys.exit(0)
    f = m.decode("utf-8", "replace").split("\t")
    if f[0] == "pause":
        send("paused")
    log("got", *f)
    got.append(f[0])
for line in open(d + "/" + me + ".plan").read().splitlines():
    verb, _, rest = line.partition(" ")
    if verb == "wait":
        end = time.monotonic() + int(rest) / 1000
        while time.monotonic() < end:
            pump(end - time.monotonic())
    elif verb == "on":
        while rest not in got:
            pump(None)
        got.remove(rest)
    elif verb == "send":
        send(*rest.split("\t"))
    elif verb == "trap":
        signal.signal(signal.SIGTERM, lambda *_: log("term", str(int((time.monotonic() - t0) * 1000))))
    elif verb == "exit":
        sys.exit(0)
while True:
    pump(None)
"#;

struct Sim {
    dir: PathBuf,
}

impl Sim {
    fn new(name: &str) -> Sim {
        Sim::with(name, "")
    }

    /// With more keys in `gh0st` in config.json: `"dark_time": 1, `.
    fn with(name: &str, extra: &str) -> Sim {
        let dir = std::env::temp_dir().join(format!("gh0st-bar-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let config = dir.join("home/.config/cardputerzero");
        std::fs::create_dir_all(&config).unwrap();
        std::fs::write(
            config.join("config.json"),
            format!("{{\"gh0st\": {{{extra}\"lock\": {{\"password\": false}}}}}}"),
        )
        .unwrap();
        for d in ["frames", "ours", "stock", "icons", "files"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        Sim { dir }
    }

    /// An app `name` with an `Exec` tail and extra `.desktop` lines.
    fn app(&self, name: &str, label: &str, args: &str, extra: &str, plan: &[String]) {
        let exe = self.dir.join(name);
        std::fs::write(&exe, APP).unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(
            self.dir.join("ours").join(format!("{name}.desktop")),
            format!(
                "[Desktop Entry]\nType=Application\nName={label}\nExec={} {args}\n{extra}",
                exe.display()
            ),
        )
        .unwrap();
        std::fs::write(self.dir.join(format!("{name}.plan")), plan.join("\n")).unwrap();
    }

    /// As `app`, a stock one: installed beside M5's, not ours.
    fn stock_app(&self, name: &str, extra: &str) {
        self.app(name, name, "", extra, &["wait 20000".into()]);
        std::fs::rename(
            self.dir.join("ours").join(format!("{name}.desktop")),
            self.dir.join("stock").join(format!("{name}.desktop")),
        )
        .unwrap();
    }

    fn secure(&self) -> String {
        std::fs::read_to_string(self.dir.join("home/.config/gh0st/settings.json"))
            .unwrap_or_default()
    }

    /// Runs the shell over `keys`; returns the apps' log and the shell's.
    fn run(&self, keys: &str) -> (String, String) {
        self.run_v(keys, "4")
    }

    /// As `run`, with the apps on link version `v`.
    fn run_v(&self, keys: &str, v: &str) -> (String, String) {
        let mut child = Command::new(env!("CARGO_BIN_EXE_gh0st"))
            .args(["shell", "--sim"])
            .arg(self.dir.join("frames"))
            .env("HOME", self.dir.join("home"))
            .env("XDG_CONFIG_HOME", self.dir.join("home/.config"))
            .env("GH0ST_APPS_OURS", self.dir.join("ours"))
            .env("GH0ST_APPS_STOCK", self.dir.join("stock"))
            .env("GH0ST_ICON_ROOT", self.dir.join("icons"))
            .env("GH0ST_LOG", "debug")
            .env("SIM_DIR", &self.dir)
            .env("LINK_V", v)
            .env("GH0ST_CLOCK", "9:41")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        {
            use std::io::Write;
            let mut stdin = child.stdin.take().unwrap();
            stdin.write_all(keys.as_bytes()).unwrap();
        }
        let out = child.wait_with_output().unwrap();
        let log = std::fs::read_to_string(self.dir.join("log")).unwrap_or_default();
        (log, String::from_utf8_lossy(&out.stderr).into_owned())
    }
}

impl Drop for Sim {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn the_shell_offers_the_bar_and_lays_it_over_the_app() {
    let s = Sim::new("rec");
    s.app(
        "rec",
        "Voice",
        "",
        "",
        &[
            "wait 300".into(),
            "send bar\t1\tmic\tVoice\t\tREC\tcritical\t0\t0".into(),
            "wait 500".into(),
            "send bar\t0".into(),
            "wait 500".into(),
            "exit".into(),
        ],
    );
    let (log, shell) = s.run("wait 600\nenter\nwait 2500\n");
    assert!(log.contains("rec got hello 5 bar"), "{log}");
    assert!(shell.contains("app bar held by the driver"), "{shell}");
}

/// The shell's theme: its sim takes the size `GH0ST_SIZE` gives.
fn theme() -> gh0st_ui::theme::Theme {
    let (w, h) = gh0st_ui::display::sim_size();
    gh0st_ui::theme::Theme::sized(gh0st_ui::theme::named(None), w, h)
}

/// The middle of home's tile `i` in the grid, as the shell lays it out.
fn tile(i: i32) -> (i32, i32) {
    let t = theme();
    let area = gh0st_ui::widgets::grid(&t);
    let w = (area.w - (t.m.cols - 1) * t.m.gap) / t.m.cols;
    let h = (area.h - (t.m.rows - 1) * t.m.gap) / t.m.rows;
    let (col, row) = (i % t.m.cols, i / t.m.cols);
    (
        area.x + col * (w + t.m.gap) + w / 2,
        area.y + row * (h + t.m.gap) + h / 2,
    )
}

/// The middle of the bar's slot `n`: 0 the mark or the app's icon, then
/// the dock's apps.
fn bar_slot(n: usize, dock: usize) -> (i32, i32) {
    use gh0st_ui::widgets::{self, BarSpot, Net, Status, Visual};
    let t = theme();
    let visuals: Vec<Visual> = (0..dock)
        .map(|_| Visual::System { icon: "settings" })
        .collect();
    let s = Status {
        dock: &visuals,
        front: Some(0),
        icon: "",
        title: "",
        context: "",
        tabs: &[],
        front_tab: 0,
        item: None,
        clock: "00:00",
        battery: None,
        net: Net::None,
        bluetooth: false,
        tools: false,
        root: false,
        notices: 0,
    };
    let (r, _) = widgets::status_spots(&t, &s)
        .into_iter()
        .find(|s| s.1 == BarSpot::Slot(n))
        .unwrap();
    (r.x + r.w / 2, r.y + r.h / 2)
}

/// The app lines of the log that `name` got: `pointer press 10 20`.
fn got<'a>(log: &'a str, name: &str) -> Vec<&'a str> {
    let head = format!("{name} got ");
    log.lines().filter_map(|l| l.strip_prefix(&head)).collect()
}

#[test]
fn a_click_on_a_tile_opens_it_and_the_wheel_moves_down_a_row() {
    let s = Sim::new("tile");
    let cols = theme().m.cols;
    for i in 0..cols + 2 {
        let n = format!("a{i}");
        s.app(&n, &format!("A{i}"), "", "", &["exit".into()]);
    }
    let (x, y) = tile(1);
    let (log, _) = s.run(&format!("wait 600\nclick {x} {y}\nwait 800\n"));
    assert!(log.contains("a1 argv"), "{log}");
    assert!(!log.contains("a0 argv"), "{log}");
    let s = Sim::new("wheel");
    for i in 0..cols + 2 {
        let n = format!("a{i}");
        s.app(&n, &format!("A{i}"), "", "", &["exit".into()]);
    }
    let (log, _) = s.run(&format!("wait 600\nwheel {x} {y} 1\nenter\nwait 800\n"));
    assert!(log.contains(&format!("a{} argv", cols)), "{log}");
}

#[test]
fn a_click_on_a_side_card_of_the_row_opens_it_though_the_row_centres_it() {
    let s = Sim::with("rowclick", "\"home_layout\": \"row\", ");
    for i in 0..4 {
        s.app(&format!("a{i}"), &format!("A{i}"), "", "", &["exit".into()]);
    }
    let w = theme().m.width;
    let (log, _) = s.run(&format!("wait 600\nclick {} 85\nwait 800\n", w - 50));
    assert!(log.contains("a1 argv"), "{log}");
    assert!(
        !log.contains("a0 argv") && !log.contains("a2 argv"),
        "{log}"
    );
}

#[test]
fn choosing_home_sort_saves_the_preference() {
    let s = Sim::new("homesort");
    s.app("a", "Alpha", "", "", &["exit".into()]);
    // Down to Sort; Enter lists all three, and 2 picks Name.
    s.run("wait 600\n8\nwait 100\ndown down\nup down\ndown down\nup down\ndown down\nup down\nenter\nwait 100\n2\nwait 200\n");
    let config =
        std::fs::read_to_string(s.dir.join("home/.config/cardputerzero/config.json")).unwrap();
    assert!(config.contains("\"home_sort\": \"name\""), "{config}");
}

#[test]
fn recently_installed_puts_newly_seen_apps_first() {
    let s = Sim::with("recentinstall", "\"home_sort\": \"installed\", ");
    for i in 0..3 {
        s.app(&format!("a{i}"), &format!("A{i}"), "", "", &["exit".into()]);
    }
    let state = s.dir.join("home/.local/state/gh0st");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(
        state.join("home-seen"),
        "0\ta0.desktop\n0\ta2.desktop\n1\ta1.desktop\n",
    )
    .unwrap();
    let (log, _) = s.run("wait 600\nenter\nwait 800\n");
    assert!(log.contains("a1 argv"), "{log}");
}

#[test]
fn an_app_hidden_at_the_first_scan_is_not_new_once_shown() {
    let s = Sim::new("seenhidden");
    for i in 0..3 {
        s.app(&format!("a{i}"), &format!("A{i}"), "", "", &["exit".into()]);
    }
    let config = s.dir.join("home/.config/cardputerzero/config.json");
    let shown = |on: u8| {
        let key = gh0st_core::apps::stock_key("a2.desktop");
        let gh0st = "\"gh0st\": {\"home_sort\": \"installed\", \"lock\": {\"password\": false}}";
        std::fs::write(&config, format!("{{\"{key}\": {on}, {gh0st}}}")).unwrap();
    };
    shown(0);
    s.run("wait 600\n");
    shown(1);
    // All three came in the first scan, so home keeps its own order.
    let (log, _) = s.run("wait 600\nenter\nwait 800\n");
    assert!(log.contains("a0 argv"), "{log}");
}

#[test]
fn the_wheel_runs_down_home_s_menu_in_the_row_and_stops_at_its_end() {
    let s = Sim::with("rowmenu", "\"home_layout\": \"row\", ");
    for i in 0..4 {
        s.app(&format!("a{i}"), &format!("A{i}"), "", "", &["exit".into()]);
    }
    let w = theme().m.width;
    // Down past the end stays on Power, the last row, so one up is Lock:
    // Enter locks. A wheel taken as Right would have stepped the Layout row.
    let keys = format!(
        "wait 600\nrclick {x} 85\nwait 200\nwheel {x} 85 9\nwait 200\nwheel {x} 85 -1\nwait 200\nenter\nwait 300\n",
        x = w / 2
    );
    let (_, shell) = s.run(&keys);
    let config = std::fs::read_to_string(s.dir.join("home/.config/cardputerzero/config.json"))
        .unwrap_or_default();
    assert!(config.contains("\"row\""), "the layout stayed: {config}");
    assert!(shell.contains("gh0st shell: locked"), "{shell}");
}

#[test]
fn a_linked_app_hears_what_lands_on_its_page_and_its_icon_goes_home() {
    let s = Sim::new("fwd");
    s.app(
        "rec",
        "Voice",
        "",
        "",
        &[
            "wait 300".into(),
            "send bar\t1\tmic\tVoice\t\t\tinfo\t0\t0".into(),
            "wait 20000".into(),
        ],
    );
    let bar_h = theme().m.bar_h;
    let (ix, iy) = bar_slot(0, 0);
    let (dx, dy) = bar_slot(1, 1);
    let keys = format!(
        "wait 600\nenter\nwait 1000\n\
         click 100 100\nwait 100\n\
         press 100 100\nmove 120 100\nmove 140 100\nrelease 140 100\nwait 100\n\
         wheel 90 110 -2\nwait 100\n\
         press 50 80\ncancel\nwait 100\n\
         click 100 {}\nwait 100\n\
         rclick 100 100\nwait 100\nmclick 100 100\nwait 100\nback 110 100\nwait 100\n\
         touch press 60 60\ntouch release 60 60\nwait 100\n\
         rclick 100 {}\nwait 100\n\
         click {ix} {iy}\nwait 800\n\
         click {dx} {dy}\nwait 800\n",
        bar_h / 2,
        bar_h / 2
    );
    let (log, shell) = s.run_v(&keys, "5");
    assert!(log.contains("rec got hello 5 bar pointer"), "{log}");
    let pointer: Vec<&str> = got(&log, "rec")
        .into_iter()
        .filter(|l| l.starts_with("pointer"))
        .collect();
    assert_eq!(
        pointer,
        [
            "pointer press 100 100",
            "pointer release 100 100",
            "pointer press 100 100",
            "pointer move 120 100",
            "pointer move 140 100",
            "pointer release 140 100",
            "pointer wheel 90 110 -2",
            "pointer press 50 80",
            "pointer cancel 50 80",
            "pointer menu 100 100",
            "pointer back 100 100",
            "pointer back 110 100",
            "pointer press 60 60 touch",
            "pointer release 60 60",
            format!("pointer menu 100 {}", bar_h / 2).as_str(),
        ],
        "the bar's rows are the shell's, but the menu over them is the app's: {shell}"
    );
    // The icon went home, and the dock's slot brought it back.
    let after: Vec<&str> = got(&log, "rec")
        .into_iter()
        .filter(|l| !l.starts_with("pointer"))
        .collect();
    let pause = after.iter().position(|l| *l == "pause");
    let resume = after.iter().position(|l| *l == "resume");
    assert!(pause.is_some() && resume > pause, "{after:?}\n{shell}");
}

#[test]
fn an_app_off_link_5_hears_no_pointer_and_hides_the_cursor() {
    let s = Sim::new("stock");
    s.app("old", "Old", "", "", &["wait 20000".into()]);
    let (log, shell) = s.run("wait 600\nenter\nwait 800\nmove 100 100\nclick 100 100\nwait 300\n");
    assert!(log.contains("old got hello 5 bar pointer"), "{log}");
    assert!(!log.contains("old got pointer"), "{log}");
    assert!(shell.contains("started Old"), "{shell}");
    assert!(!shell.contains("cursor at"), "over a stock app: {shell}");
    // One that never says hello at all.
    let s = Sim::new("silent");
    s.app("mute", "Mute", "", "", &["wait 20000".into()]);
    let keys = "wait 600\nenter\nwait 800\nmove 100 100\nclick 100 100\nwait 300\n";
    let (log, shell) = s.run_v(keys, "none");
    assert!(log.contains("mute argv"), "{log}");
    assert!(!log.contains("mute got pointer"), "{log}");
    assert!(!shell.contains("pointer press"), "{shell}");
    assert!(!shell.contains("cursor at"), "{shell}");
}

#[test]
fn a_key_hides_the_cursor_and_a_still_mouse_wakes_nothing() {
    let s = Sim::new("still");
    s.app("a", "A", "", "", &["exit".into()]);
    let (_, shell) = s.run("wait 600\nmove 100 100\nwait 3000\nright\nwait 300\n");
    let shown = shell.find("cursor at 100 100").expect(&shell);
    let hidden = shell[shown..].find("cursor hidden").expect(&shell) + shown;
    // Between them: the wake for the key, and maybe the clock's minute.
    let wakes = shell[shown..hidden].matches("wake at").count();
    assert!(wakes <= 2, "{wakes} wakes for a still mouse:\n{shell}");
}

#[test]
fn a_mouse_wakes_a_dark_screen() {
    let s = Sim::with("dark", "\"dark_time\": 1, ");
    s.app("a", "A", "", "", &["exit".into()]);
    let (_, shell) = s.run("wait 2500\nmove 100 100\nwait 400\n");
    // The cursor shows only on a lit screen.
    assert!(shell.contains("cursor at 100 100"), "{shell}");
}

#[test]
fn while_sway_has_the_mouse_the_shell_reads_none() {
    let s = Sim::new("sway");
    s.app(
        "desk",
        "Desk",
        "",
        "",
        &[
            "on pointer".into(),
            "send mouse\t1".into(),
            "wait 20000".into(),
        ],
    );
    // A press held as sway takes the mouse is cancelled; then nothing.
    let keys = "wait 600\nenter\nwait 1000\npress 100 100\nwait 500\nrelease 100 100\n\
                wait 100\nclick 100 100\nwait 300\n";
    let (log, shell) = s.run_v(keys, "5");
    let pointer: Vec<&str> = got(&log, "desk")
        .into_iter()
        .filter(|l| l.starts_with("pointer"))
        .collect();
    assert_eq!(
        pointer,
        ["pointer press 100 100", "pointer cancel 100 100"],
        "{shell}"
    );
    let last = shell.rfind("cursor").expect(&shell);
    assert!(shell[last..].starts_with("cursor hidden"), "{shell}");
}

#[test]
fn an_app_whose_keys_hold_the_cursor_shares_it_with_the_mouse() {
    let s = Sim::new("aim");
    s.app(
        "aim",
        "Aim",
        "",
        "",
        &[
            "send cursor\t40\t50".into(),
            "wait 2200".into(),
            "send cursor".into(),
            "wait 20000".into(),
        ],
    );
    // Its keys leave the cursor up, and bare motion reaches it.
    let keys = "wait 600\nenter\nwait 1000\ntype a\nwait 300\nmove 90 60\nwait 300\n\
                type a\nwait 2000\nmove 95 60\nwait 300\n";
    let (log, shell) = s.run_v(keys, "5");
    let moves: Vec<&str> = got(&log, "aim")
        .into_iter()
        .filter(|l| l.starts_with("pointer"))
        .collect();
    assert_eq!(moves, ["pointer move 90 60"], "{shell}");
    let said: Vec<&str> = shell
        .lines()
        .filter_map(|l| l.split_once("shell: cursor "))
        .map(|(_, w)| w)
        .collect();
    let from = said.iter().position(|w| *w == "at 40 50").expect(&shell);
    // Let go of, it is the mouse's alone.
    assert_eq!(
        said[from..],
        ["at 40 50", "at 90 60", "hidden", "at 95 60"],
        "{shell}"
    );
}

/// The middle of the switcher's card `i`, 0 for Home.
fn card(i: i32) -> (i32, i32) {
    let t = theme();
    let area = gh0st_ui::widgets::grid(&t);
    let gap = 2 * t.m.gap;
    let per = t.m.cards;
    let w = (area.w - (per - 1) * gap) / per;
    let x = area.x + (area.w - (per * w + (per - 1) * gap)) / 2;
    let h = area.h - 20;
    (x + i * (w + gap) + w / 2, area.y + 1 + h / 2)
}

/// The middle of the chip over key `k`, 4 to 8.
fn chip(k: usize) -> (i32, i32) {
    let t = theme();
    (t.m.softkey_x[k - 4], t.m.height - t.m.hint_h / 2)
}

#[test]
fn a_chip_is_its_key_and_a_card_click_brings_its_app_back() {
    let s = Sim::new("cards");
    s.app("a", "A", "", "", &["wait 20000".into()]);
    let (cx, cy) = chip(4);
    let (x, y) = card(1);
    // Home pauses the app; 4 on home opens the switcher; card 1 is it.
    let keys = format!(
        "wait 600\nenter\nwait 800\nfn+tab\nwait 800\nclick {cx} {cy}\nwait 300\n\
         click {x} {y}\nwait 800\n"
    );
    let (log, shell) = s.run(&keys);
    let said = got(&log, "a");
    let pause = said.iter().position(|l| *l == "pause");
    let resume = said.iter().position(|l| *l == "resume");
    assert!(pause.is_some() && resume > pause, "{said:?}\n{shell}");
}

/// The middle of the top bar's bell on home, with notices waiting.
fn bell(t: &gh0st_ui::theme::Theme) -> (i32, i32) {
    use gh0st_ui::widgets::{self, BarSpot, Net, Status};
    let status = Status {
        dock: &[],
        front: Some(0),
        icon: "",
        title: "",
        context: "",
        tabs: &[],
        front_tab: 0,
        item: None,
        clock: "9:41",
        battery: None,
        net: Net::None,
        bluetooth: false,
        tools: false,
        root: false,
        notices: 1,
    };
    let (r, _) = widgets::status_spots(t, &status)
        .into_iter()
        .find(|s| s.1 == BarSpot::Notices)
        .unwrap();
    (r.x + r.w / 2, r.h / 2)
}

#[test]
fn the_bell_opens_the_notifications() {
    use gh0st_ui::widgets;
    let s = Sim::new("bell");
    s.app("a", "A", "", "", &["exit".into()]);
    s.app("b", "B", "", "", &["exit".into()]);
    let dir = s.dir.join("home/.local/state/gh0st/notify");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("b.hello"), "title=Hi\ntime=1\n").unwrap();
    let t = theme();
    let (x, y) = bell(&t);
    // Enter on the notice opens B; on home it would open A.
    let (log, shell) = s.run(&format!(
        "wait 600\nclick {x} {y}\nwait 300\nenter\nwait 800\n"
    ));
    assert!(log.contains("b argv"), "{log}\n{shell}");
    assert!(!log.contains("a argv"), "{log}");
    // A click on the notice opens it too, with no key.
    std::fs::write(dir.join("b.hello"), "title=Hi\ntime=1\n").unwrap();
    let _ = std::fs::remove_file(s.dir.join("log"));
    let body = widgets::body(&t);
    let per = body.h / t.m.app_row_h;
    let ny = body.y + (body.h - per * t.m.app_row_h) / 2 + t.m.app_row_h / 2;
    let (log, shell) = s.run(&format!(
        "wait 600\nclick {x} {y}\nwait 300\nclick 100 {ny}\nwait 800\n"
    ));
    assert!(log.contains("b argv"), "a click opens it: {log}\n{shell}");
    // A finger leaves the panel by the bar's back arrow, or its title:
    // Enter then opens A, home's first tile.
    for bx in [3, t.m.pad + t.m.slot_icon + 2 * t.m.slot_gap + 10] {
        std::fs::write(dir.join("b.hello"), "title=Hi\ntime=1\n").unwrap();
        let _ = std::fs::remove_file(s.dir.join("log"));
        let (log, shell) = s.run(&format!(
            "wait 600\nclick {x} {y}\nwait 300\ntouch click {bx} {y}\nwait 300\nenter\nwait 800\n"
        ));
        assert!(log.contains("a argv"), "back at {bx}: {log}\n{shell}");
        assert!(!log.contains("b argv"), "{log}");
    }
}

#[test]
fn a_notice_ends_with_the_restart_it_waits_for_and_news_still_true_survives_enter() {
    let s = Sim::new("until");
    s.app("a", "A", "", "", &["exit".into()]);
    s.app("b", "B", "", "", &["exit".into()]);
    s.app("c", "C", "", "", &["exit".into()]);
    let dir = s.dir.join("home/.local/state/gh0st/notify");
    std::fs::create_dir_all(&dir).unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    // Newest, but from before this shell started: over.
    let restart = format!("title=Restart\ntime={}\nuntil=shell\n", now - 10);
    std::fs::write(dir.join("c.restart"), &restart).unwrap();
    let ready = format!("title=3 ready\ntime={}\nuntil=poster\n", now - 100);
    std::fs::write(dir.join("b.ready"), &ready).unwrap();
    let (x, y) = bell(&theme());
    let (log, shell) = s.run(&format!(
        "wait 600\nclick {x} {y}\nwait 300\nenter\nwait 800\n"
    ));
    assert!(
        log.contains("b argv"),
        "the restart is not listed: {log}\n{shell}"
    );
    assert!(!log.contains("c argv"), "{log}");
    assert_eq!(
        std::fs::read_to_string(dir.join("b.ready")).unwrap(),
        ready,
        "Enter leaves news still true"
    );
}

/// Home with `n` apps, a00 up, each exiting at once.
fn many(name: &str, n: i32) -> Sim {
    let s = Sim::new(name);
    for i in 0..n {
        s.app(
            &format!("a{i:02}"),
            &format!("A{i:02}"),
            "",
            "",
            &["exit".into()],
        );
    }
    s
}

/// The config file's text, where the layout is kept.
fn config(s: &Sim) -> String {
    std::fs::read_to_string(s.dir.join("home/.config/cardputerzero/config.json")).unwrap()
}

#[test]
fn the_right_button_opens_home_s_menu_as_8_does_and_a_row_click_runs_it() {
    let s = many("rmenu", 3);
    let t = theme();
    let (x, y) = tile(1);
    // The menu fills the body, as key 8 opens it. The third row is Layout:
    // a click lists the layouts, under a heading, and one on List picks it.
    let body = gh0st_ui::widgets::body(&t);
    let ly = body.y + 2 * t.m.menu_row_h + t.m.menu_row_h / 2;
    let list = body.y + 2 + t.m.menu_head_h + t.m.menu_row_h + t.m.menu_row_h / 2;
    let keys = format!(
        "wait 600\nrclick {x} {y}\nwait 200\nclick 40 {ly}\nwait 300\nclick 40 {list}\nwait 300\n"
    );
    let (_, shell) = s.run(&keys);
    assert!(shell.contains(&format!("home menu at {x} {y}")), "{shell}");
    assert!(
        config(&s).contains("\"list\""),
        "Layout stepped: {}",
        config(&s)
    );
    // A second right click closes it, as 8 does: Enter then opens the app
    // the first one picked.
    let s = many("rmenu-off", 3);
    let (log, _) = s.run(&format!(
        "wait 600\nrclick {x} {y}\nwait 200\nrclick {x} {y}\nwait 200\nenter\nwait 800\n"
    ));
    assert!(log.contains("a01 argv"), "the right click picked it: {log}");
}

/// Three apps: A00 on home, A01 in Media, A02 in Tools.
fn foldered(name: &str) -> Sim {
    let s = Sim::with(
        name,
        "\"app\": {\"a01_desktop\": {\"folder\": \"Media\"}, \
         \"a02_desktop\": {\"folder\": \"Tools\"}}, ",
    );
    for i in 0..3 {
        s.app(
            &format!("a{i:02}"),
            &format!("A{i:02}"),
            "",
            "",
            &["exit".into()],
        );
    }
    s
}

/// Each app's folder, from the config file.
fn folders(s: &Sim) -> Vec<String> {
    let c = gh0st_core::config::Config::load(&s.dir.join("home/.config/cardputerzero/config.json"));
    (0..3)
        .map(|i| gh0st_core::apps::folder(&c, &format!("a{i:02}.desktop")))
        .collect()
}

/// The menu holds the app it opened on: the first step moves A00 into
/// Media, where home's selection follows to the folder's tile, and the
/// second still moves A00, on to Tools.
#[test]
fn the_menu_s_folder_row_steps_the_same_app_through_the_folders() {
    let s = foldered("folderstep");
    let (_, shell) =
        s.run("wait 600\n8\nwait 100\ndown\nright\nwait 200\nright\nwait 200\nesc\nwait 200\n");
    assert_eq!(folders(&s), ["Tools", "Media", "Tools"], "{shell}");
    assert!(shell.contains("toast In Media on home"), "{shell}");
    assert!(shell.contains("toast In Tools on home"), "{shell}");
    // Left from no folder wraps to the last, Tools, then Media.
    let s = foldered("folderleft");
    s.run("wait 600\n8\nwait 100\ndown\nleft\nwait 200\nleft\nwait 200\n");
    assert_eq!(folders(&s), ["Media", "Media", "Tools"]);
}

/// A02 alone in Tools: a step out empties Tools, and its tile goes, but
/// the menu still steps back into it.
#[test]
fn a_folder_emptied_by_a_step_is_still_there_to_step_back_to() {
    let s = foldered("folderlone");
    let (_, shell) = s.run(
        "wait 600\nright\nright\nenter\nwait 300\n8\nwait 100\ndown\n\
         right\nwait 200\nleft\nwait 200\nesc\nwait 200\n",
    );
    assert!(shell.contains("toast On home, in no folder"), "{shell}");
    assert_eq!(folders(&s), ["", "Media", "Tools"], "{shell}");
}

/// O held opens the card and types nothing: the repeats are the key that
/// opened it.
#[test]
fn o_held_opens_the_card_without_typing_o() {
    let s = foldered("folderheld");
    let (_, shell) =
        s.run("wait 600\nright\nenter\nwait 300\ndown o\nwait 900\nup o\nenter\nwait 300\n");
    assert_eq!(folders(&s), ["", "Media", "Tools"], "{shell}");
}

/// O names a new folder on a card; Esc steps back to the menu, and an
/// empty name takes the app out of its folder.
#[test]
fn the_folder_card_names_a_new_folder_and_esc_changes_nothing() {
    let s = foldered("foldercard");
    let (_, shell) = s.run("wait 600\no\nwait 100\ntype Games\nenter\nwait 300\n");
    assert_eq!(folders(&s), ["Games", "Media", "Tools"], "{shell}");
    let s = foldered("foldercancel");
    s.run("wait 600\n8\nwait 100\no\ntype Games\nesc\nwait 100\nesc\nwait 100\nenter\nwait 800\n");
    assert_eq!(folders(&s), ["", "Media", "Tools"], "Esc saved nothing");
    // A01 in Media: open the folder, then clear the name.
    let s = foldered("folderclear");
    let (_, shell) = s.run(
        "wait 600\nright\nenter\nwait 300\n8\nwait 100\no\n\
         backspace\nbackspace\nbackspace\nbackspace\nbackspace\nenter\nwait 300\n",
    );
    assert_eq!(folders(&s), ["", "", "Tools"], "{shell}");
    assert!(shell.contains("toast On home, in no folder"), "{shell}");
}

#[test]
fn a_click_on_the_search_bar_s_esc_leaves_search() {
    let s = many("searchesc", 4);
    let t = theme();
    let (fx, fy) = chip(6);
    let (x, y) = tile(1);
    let esc = gh0st_ui::widgets::search_bar_esc(&t);
    let (ex, ey) = (esc.x + esc.w / 2, esc.y + esc.h / 2);
    // In search the right button opens no menu; back on home it does.
    let keys = format!(
        "wait 600\nclick {fx} {fy}\nwait 200\nrclick {x} {y}\nwait 200\n\
         click {ex} {ey}\nwait 200\nrclick {x} {} \nwait 200\n",
        y + 1
    );
    let (_, shell) = s.run(&keys);
    assert!(!shell.contains(&format!("home menu at {x} {y}")), "{shell}");
    assert!(
        shell.contains(&format!("home menu at {x} {}", y + 1)),
        "{shell}"
    );
}

#[test]
fn the_middle_and_back_buttons_are_esc_on_home() {
    let (x, y) = tile(2);
    for b in ["mclick", "back"] {
        let s = many(&format!("esc-{b}"), 3);
        let keys =
            format!("wait 600\nrclick {x} {y}\nwait 200\n{b} {x} {y}\nwait 200\nenter\nwait 800\n");
        let (log, shell) = s.run(&keys);
        // With the menu still open, Enter would pin instead.
        assert!(
            log.contains("a02 argv"),
            "{b} closed the menu: {log}\n{shell}"
        );
    }
}

#[test]
fn a_drag_scrolls_home_a_page_and_opens_nothing_and_a_short_one_still_clicks() {
    let t = theme();
    let per = t.m.cols * t.m.rows;
    let s = many("swipe", per + 3);
    let (x, y) = tile(1);
    let (_, y2) = tile(t.m.cols + 1);
    let up = y - (y2 - y) - 2;
    let keys = format!(
        "wait 600\npress {x} {y}\nmove {x} {}\nmove {x} {up}\nrelease {x} {up}\nwait 300\n\
         enter\nwait 800\n",
        y - 3
    );
    let (log, shell) = s.run(&keys);
    let want = format!("a{:02} argv", per + 1);
    assert!(
        log.contains(&want),
        "the next page, its second tile: {log}\n{shell}"
    );
    assert_eq!(
        log.matches("argv").count(),
        1,
        "the drag opened nothing: {log}"
    );
    // A press that moves less than the slop is a click.
    let s = many("swipe-short", 3);
    let keys = format!(
        "wait 600\npress {x} {y}\nmove {} {}\nrelease {} {}\nwait 800\n",
        x + 3,
        y + 4,
        x + 3,
        y + 4
    );
    let (log, _) = s.run(&keys);
    assert!(log.contains("a01 argv"), "{log}");
    // A finger scrolls as the mouse does.
    let s = many("swipe-touch", per + 3);
    let keys = format!(
        "wait 600\ntouch press {x} {y}\ntouch move {x} {up}\ntouch release {x} {up}\n\
         wait 300\nenter\nwait 800\n"
    );
    let (log, _) = s.run(&keys);
    assert!(log.contains(&want), "{log}");
}

#[test]
fn a_back_arrow_in_the_bar_is_the_apps_esc_and_its_icon_still_goes_home() {
    let s = Sim::new("barback");
    // Past its first page the app says so: the last field of `bar`.
    s.app(
        "rec",
        "Voice",
        "",
        "",
        &[
            "wait 300".into(),
            "send bar\t1\tmic\tTakes\tVoice\t\tinfo\t0\t0\t1".into(),
            "on pointer".into(),
            "on pointer".into(),
            "send bar\t1\tmic\tVoice\t\t\tinfo\t0\t0\t0".into(),
            "wait 20000".into(),
        ],
    );
    let t = theme();
    let y = t.m.bar_h / 2;
    // A finger on the arrow, then on the title after it: both go back.
    // Then the first page's icon: home.
    let title = t.m.pad + t.m.slot_icon + 2 * t.m.slot_gap + 10;
    let keys = format!(
        "wait 600\nenter\nwait 1000\ntouch click 3 {y}\nwait 200\n\
         touch click {title} {y}\nwait 600\ntouch click 3 {y}\nwait 800\n"
    );
    let (log, shell) = s.run_v(&keys, "5");
    let said = got(&log, "rec");
    let backs = said
        .iter()
        .filter(|l| l.starts_with("pointer back"))
        .count();
    assert_eq!(backs, 2, "{said:?}\n{shell}");
    assert!(
        said.contains(&format!("pointer back {title} {y}").as_str()),
        "{said:?}"
    );
    assert!(
        shell.contains("paused Voice"),
        "the icon went home: {shell}"
    );
}

#[test]
fn an_app_that_asks_for_home_is_paused_as_by_the_home_key() {
    let s = Sim::new("askhome");
    s.app(
        "rec",
        "Voice",
        "",
        "",
        &["wait 600".into(), "send home".into(), "wait 20000".into()],
    );
    let (log, shell) = s.run_v("wait 600\nenter\nwait 1800\n", "5");
    assert!(log.contains("rec got hello 5 bar pointer home"), "{log}");
    assert!(shell.contains("paused Voice"), "{log}\n{shell}");
    // One that asks nothing stays in front.
    let s = Sim::new("nohome");
    s.app("rec", "Voice", "", "", &["wait 20000".into()]);
    let (log, shell) = s.run_v("wait 600\nenter\nwait 1800\n", "5");
    assert!(!shell.contains("paused Voice"), "{log}\n{shell}");
}

/// What the strip said, in order, and "hidden" where it went.
fn strips(shell: &str) -> Vec<&str> {
    shell
        .lines()
        .filter_map(|l| match l {
            "gh0st shell: strip hidden" => Some("hidden"),
            _ => l.strip_prefix("gh0st shell: strip says "),
        })
        .collect()
}

#[test]
fn esc_held_over_a_linked_app_fills_the_strip_then_closes_it() {
    let s = Sim::new("esc");
    s.app(
        "rec",
        "Voice",
        "",
        "",
        &["trap".into(), "wait 20000".into()],
    );
    // A tap first: no strip. Then a hold through both signals.
    let keys = "wait 600\nenter\nwait 800\nesc\nwait 300\ndown esc\nwait 3400\nup esc\nwait 3300\n";
    let (log, shell) = s.run_v(keys, "5");
    assert_eq!(
        strips(&shell),
        [
            "Hold Esc to close Voice",
            "Closing Voice\u{2026}",
            "Force closing Voice\u{2026}",
        ],
        "the strip goes with the app: {shell}"
    );
    // SIGTERM came at 3 s held, not at the SDK's old 0.7 s.
    let term = log
        .lines()
        .find_map(|l| l.strip_prefix("rec term "))
        .expect(&log);
    let ms: u64 = term.parse().unwrap();
    assert!(ms >= 3000, "SIGTERM after {ms} ms of the app's life: {log}");
    assert!(shell.contains("strip held by the driver"), "{shell}");
}

#[test]
fn the_middle_button_held_closes_any_app_as_esc_held_does() {
    // A linked app hears each press as back, and the hold closes it.
    let s = Sim::new("mid");
    s.app(
        "rec",
        "Voice",
        "",
        "",
        &["trap".into(), "wait 20000".into()],
    );
    let keys = "wait 600\nenter\nwait 800\nmclick 100 80\nwait 300\n\
                mdown 100 80\nwait 3400\nmup 100 80\nwait 3300\n";
    let (log, shell) = s.run_v(keys, "5");
    assert_eq!(
        strips(&shell),
        [
            "Hold to close Voice",
            "Closing Voice\u{2026}",
            "Force closing Voice\u{2026}",
        ],
        "a tap shows nothing, a hold names the button: {shell}"
    );
    assert_eq!(log.matches("rec got pointer back").count(), 2, "{log}");
    let term = log
        .lines()
        .find_map(|l| l.strip_prefix("rec term "))
        .expect(&log);
    assert!(term.parse::<u64>().unwrap() >= 3000, "{log}");

    // A stock app hears nothing, and closes the same way. Let go early,
    // the strip goes and nothing more wakes.
    let s = Sim::new("mid-stock");
    s.app(
        "rec",
        "Voice",
        "",
        "",
        &["trap".into(), "wait 20000".into()],
    );
    let keys = "wait 600\nenter\nwait 800\nmdown 100 80\nwait 1500\nmup 100 80\nwait 2000\n\
                mdown 100 80\nwait 3400\nmup 100 80\nwait 300\n";
    let (log, shell) = s.run_v(keys, "none");
    assert_eq!(
        strips(&shell)[..3],
        ["Hold to close Voice", "hidden", "Hold to close Voice",],
        "{shell}"
    );
    assert!(
        !log.contains("got pointer"),
        "a stock app hears none: {log}"
    );
    assert!(log.contains("rec term "), "{log}");
    let gone = shell.find("strip hidden").unwrap();
    let again = shell.rfind("strip says Hold").unwrap();
    let idle = shell[gone..again].matches("wake at").count();
    assert!(idle <= 2, "{idle} wakes between the holds:\n{shell}");
}

#[test]
fn any_mouse_button_held_closes_a_stock_app_and_a_finger_never_does() {
    // A stock app hears no click, so a two-button mouse holds either.
    let stock = |name: &str, keys: &str| {
        let s = Sim::new(name);
        s.app(
            "rec",
            "Voice",
            "",
            "",
            &["trap".into(), "wait 20000".into()],
        );
        s.run_v(keys, "none")
    };
    // The left button: let go early, then held to the end.
    let keys = "wait 600\nenter\nwait 800\nclick 100 80\nwait 300\n\
                press 100 80\nwait 1500\nrelease 100 80\nwait 2000\n\
                press 100 80\nwait 3400\nrelease 100 80\nwait 300\n";
    let (log, shell) = stock("left-stock", keys);
    assert_eq!(
        strips(&shell)[..3],
        ["Hold to close Voice", "hidden", "Hold to close Voice"],
        "a click shows nothing: {shell}"
    );
    assert!(!log.contains("got pointer"), "{log}");
    assert!(strips(&shell).contains(&"Closing Voice\u{2026}"), "{shell}");
    let gone = shell.find("strip hidden").unwrap();
    let again = shell.rfind("strip says Hold").unwrap();
    let idle = shell[gone..again].matches("wake at").count();
    assert!(idle <= 2, "{idle} wakes between the holds:\n{shell}");

    // The right button, and a mouse pulled out mid-hold.
    let keys = "wait 600\nenter\nwait 800\nrclick 100 80\nwait 300\n\
                press 100 80\nwait 1500\ncancel\nwait 2500\n\
                rdown 100 80\nwait 3400\nrup 100 80\nwait 300\n";
    let (_, shell) = stock("right-stock", keys);
    assert_eq!(
        strips(&shell)[..3],
        ["Hold to close Voice", "hidden", "Hold to close Voice"],
        "{shell}"
    );
    assert!(strips(&shell).contains(&"Closing Voice\u{2026}"), "{shell}");

    // A finger held is the app's own business.
    let keys = "wait 600\nenter\nwait 800\ntouch press 100 80\nwait 3600\n\
                touch release 100 80\nwait 300\n";
    let (_, shell) = stock("touch-stock", keys);
    assert!(strips(&shell).is_empty(), "{shell}");

    // A linked app keeps its left and right buttons: a long press there
    // is a drag or the menu, never the close.
    let s = Sim::new("left-linked");
    s.app(
        "rec",
        "Voice",
        "",
        "",
        &["trap".into(), "wait 20000".into()],
    );
    let keys = "wait 600\nenter\nwait 800\npress 100 80\nwait 3600\nrelease 100 80\n\
                rdown 100 80\nwait 3600\nrup 100 80\nwait 300\n";
    let (_, shell) = s.run_v(keys, "5");
    assert!(strips(&shell).is_empty(), "{shell}");
}

#[test]
fn a_linked_apps_first_page_esc_shows_the_strip_and_a_let_go_wakes_nothing() {
    let s = Sim::new("esc-hint");
    // The app says Esc reached its first page: the strip shows at once,
    // with an empty line, and goes 2 s later.
    s.app(
        "rec",
        "Voice",
        "",
        "",
        &[
            "wait 900".into(),
            "send close-hint".into(),
            "wait 20000".into(),
        ],
    );
    let keys = "wait 600\nenter\nwait 4000\ndown esc\nwait 1500\nup esc\nwait 3000\n";
    let (_, shell) = s.run_v(keys, "5");
    assert_eq!(
        strips(&shell),
        [
            "Hold Esc to close Voice",
            "hidden",
            "Hold Esc to close Voice",
            "hidden"
        ],
        "the hint, then the hold: {shell}"
    );
    // Held: a frame each step of the line, and nothing once let go.
    let held = shell.rfind("strip says Hold").unwrap();
    let gone = shell.rfind("strip hidden").unwrap();
    let frames = shell[held..gone].matches("wake at").count();
    assert!(
        frames <= 1500 / 50 + 2,
        "{frames} wakes while held:\n{shell}"
    );
    let after = shell[gone..].matches("wake at").count();
    assert!(after <= 1, "{after} wakes after the let go:\n{shell}");
}

#[test]
fn the_shell_types_into_an_app_that_takes_keys_and_into_no_other() {
    let s = Sim::new("keys");
    s.app(
        "rec",
        "Voice",
        "",
        "",
        &["send hello\t5\tkeys".into(), "wait 20000".into()],
    );
    let (log, _) = s.run_v("wait 600\nenter\nwait 800\ntype a\nwait 600\n", "5");
    assert!(
        log.contains("rec got hello 5 bar pointer home keys"),
        "{log}"
    );
    assert!(log.contains("rec got key 30 1"), "{log}");
    assert!(log.contains("rec got key 30 0"), "{log}");
    // One that never answers `keys` reads the keyboard itself: no key
    // comes over the link.
    let s = Sim::new("nokeys");
    s.app("rec", "Voice", "", "", &["wait 20000".into()]);
    let (log, _) = s.run_v("wait 600\nenter\nwait 800\ntype a\nwait 600\n", "5");
    assert!(log.contains("rec got hello"), "{log}");
    assert!(!log.contains("got key"), "{log}");
}

/// Fn+K is Home, the app's: it arrives and the app stays in front. Fn+Tab
/// is the shell's: it pauses the app, and its Tab never arrives.
#[test]
fn fn_k_is_the_app_s_home_and_fn_tab_switches() {
    let rec = || vec!["send hello\t5\tkeys".to_string(), "wait 20000".to_string()];
    let s = Sim::new("home-key");
    s.app("rec", "Voice", "", "", &rec());
    // Bare, as a script names it, then as the device sends it: Fn down.
    let keys = "wait 600\nenter\nwait 800\nhome\nwait 300\ndown fn\nhome\nup fn\nwait 800\n";
    let (log, shell) = s.run_v(keys, "5");
    assert_eq!(log.matches("rec got key 102 1").count(), 2, "{log}");
    assert_eq!(log.matches("rec got key 102 0").count(), 2, "{log}");
    assert!(!shell.contains("gh0st shell: paused"), "{shell}");
    // Fn+Tab, and Fn let go before the Tab: both the shell's alone.
    for (name, tab) in [
        ("switch-key", "fn+tab"),
        ("switch-fn-first", "down fn\ndown tab\nup fn\nup tab"),
    ] {
        let s = Sim::new(name);
        s.app("rec", "Voice", "", "", &rec());
        let (log, shell) = s.run_v(
            &format!("wait 600\nenter\nwait 800\n{tab}\nwait 800\n"),
            "5",
        );
        assert!(
            shell.contains("gh0st shell: paused Voice"),
            "{name}: {shell}"
        );
        assert!(!log.contains("rec got key 15 "), "{name}: {log}");
    }
}

#[test]
fn a_declared_keyboard_is_asked_before_the_first_open_and_the_answer_kept() {
    const OPEN: &str = "wait 600\nenter\nwait 1200\n";
    let declares = "X-Gh0st-Permissions=keyboard;network\n";
    // Unanswered: the app waits on the question.
    let s = Sim::new("perm-wait");
    s.stock_app("pad", declares);
    let (log, shell) = s.run(OPEN);
    assert!(!log.contains("pad argv"), "{log}\n{shell}");
    // Once: it opens, and nothing is kept.
    let s = Sim::new("perm-once");
    s.stock_app("pad", declares);
    let (log, _) = s.run(&format!("{OPEN}5\nwait 1200\n"));
    assert!(log.contains("pad argv"), "{log}");
    assert!(!s.secure().contains("keyboard"), "{}", s.secure());
    // Always, and no: kept, so the next open asks nothing.
    for (key, kept) in [("7", "true"), ("esc", "false")] {
        let s = Sim::new(&format!("perm-{key}"));
        s.stock_app("pad", declares);
        let (log, _) = s.run(&format!("{OPEN}{key}\nwait 1200\n"));
        assert!(log.contains("pad argv"), "{key}: {log}");
        let secure = s.secure();
        assert!(
            secure.contains(&format!("\"keyboard\": {kept}")),
            "{key}: {secure}"
        );
        assert!(!config(&s).contains("keyboard"), "never in the shared file");
    }
    // One that declares nothing opens at once.
    let s = Sim::new("perm-none");
    s.stock_app("pad", "");
    let (log, _) = s.run(OPEN);
    assert!(log.contains("pad argv"), "{log}");
}
