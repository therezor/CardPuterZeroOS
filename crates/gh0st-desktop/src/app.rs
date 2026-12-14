//! The Desktop app on the panel: it starts and stops the session on the
//! TV, lists its windows, opens its apps, and passes the keyboard on.
//! One page with three modes, so the session it holds is one value:
//!
//! - **Windows**, the first: the TV's windows. Enter focuses one and sends
//!   the keys there.
//! - **Apps**: the apps that come with the desktop. Enter opens one.
//! - **TV**: every key goes to the focused window. Esc comes back, as it
//!   goes back everywhere; Fn+Esc is the Esc key. Fn+Space turns the
//!   arrows into a mouse.

use crate::keys::{self, Mouse, Send};
use crate::menu::{self, Entry};
use crate::session::{MODE_KEY, Mode, SCALE_KEY};
use crate::tv::{Phase, Tv, Window};
use gh0st_app::prelude::*;
use gh0st_app::{KeyState, RawKey};
use std::collections::HashMap;
use std::os::fd::RawFd;
use std::path::Path;

const TV: u32 = 1;
const APPS: u32 = 2;
const CLOSE_WINDOW: u32 = 3;
const MOUSE: u32 = 4;
const MODE: u32 = 5;
const START: u32 = 7;
const FLOAT: u32 = 8;
const FULLSCREEN: u32 = 9;
const SCALE: u32 = 10;

/// The modes `gh0st.desktop.mode` takes, as the menu names them.
const MODES: &[(&str, &str)] = &[
    ("1280x720", "720p"),
    ("1920x1080", "1080p"),
    ("auto", "The TV's own"),
];

/// The scales `gh0st.desktop.scale` takes, as the menu names them. Auto
/// keeps the panel's size; less gives an app more room.
const SCALES: &[(&str, &str)] = &[
    ("auto", "Auto"),
    ("2", "2x"),
    ("3", "3x"),
    ("4", "4x"),
    ("5", "5x"),
    ("6", "6x"),
];

/// After asking the session to end, the wait before killing what is left.
const GRACE_MS: u64 = 3000;
/// The same as the app quits. The shell kills the app 3 s after asking.
const QUIT_GRACE_MS: u64 = 2000;

#[derive(Debug, Clone, Copy, PartialEq)]
enum View {
    Windows,
    Apps,
    Tv { mouse: bool },
}

pub struct App {
    tv: Box<dyn Tv>,
    view: View,
    windows: List,
    apps: List,
    installed: Vec<Entry>,
    watches: Vec<(RawFd, Watch)>,
    /// Device keys down on the TV, and what lets each go there.
    pressed: HashMap<u16, Vec<(u16, bool)>>,
    /// Keys down in a device app's window: a release without its press
    /// (the Enter that opened it) never reaches it.
    panel_pressed: Vec<u16>,
    /// Repeats of a mouse move key so far, for its speed.
    repeats: u32,
    kill: Option<Timer>,
    /// Quit once the session has ended.
    quitting: bool,
    /// `gh0st.desktop.mode` as the config holds it.
    mode: String,
    /// `gh0st.desktop.scale` as the config holds it.
    scale: String,
    /// What we told the shell of the TV's use.
    in_use: bool,
    /// We told the shell sway reads the mice.
    takes_mouse: bool,
    /// The next minute, for the TV's clock, while a session runs.
    clock: Option<Timer>,
    /// What we told the TV of where the keys go.
    keys_told: Option<bool>,
}

impl App {
    pub fn new(tv: Box<dyn Tv>) -> App {
        App::with_apps(tv, menu::installed(Path::new("/")))
    }

    /// With a set list of apps: for tests and mockups.
    pub fn with_apps(tv: Box<dyn Tv>, installed: Vec<Entry>) -> App {
        App {
            tv,
            view: View::Windows,
            windows: List::new(),
            apps: List::new(),
            installed,
            watches: Vec::new(),
            pressed: HashMap::new(),
            panel_pressed: Vec::new(),
            repeats: 0,
            kill: None,
            quitting: false,
            mode: MODES[0].0.into(),
            scale: SCALES[0].0.into(),
            in_use: false,
            takes_mouse: false,
            clock: None,
            keys_told: None,
        }
    }

    /// Opens on another view: for mockups.
    pub fn showing_apps(mut self) -> App {
        self.view = View::Apps;
        self
    }

    pub fn showing_tv(mut self, mouse: bool) -> App {
        self.view = View::Tv { mouse };
        self
    }

    /// Watches what the TV side needs watched now, adopts sway, and does
    /// what the TV asked.
    fn sync(&mut self, cx: &mut Cx) {
        if self.tv.take_stop() {
            self.stop_desktop(cx);
        }
        if self.tv.take_lock() {
            cx.lock_device();
        }
        if let Some(pw) = self.tv.take_unlock() {
            cx.unlock_device(pw);
        }
        let on_tv = matches!(self.view, View::Tv { .. });
        if self.keys_told != Some(on_tv) {
            self.keys_told = Some(on_tv);
            self.tv.keys_on_tv(on_tv);
        }
        let want = self.tv.fds();
        self.watches.retain(|&(fd, w)| {
            let keep = want.contains(&fd);
            if !keep {
                cx.unwatch(w);
            }
            keep
        });
        for fd in want {
            if !self.watches.iter().any(|&(f, _)| f == fd) {
                let w = cx.watch(fd);
                self.watches.push((fd, w));
            }
        }
        for pid in self.tv.take_pids() {
            cx.adopt(pid);
        }
        // While the TV is used, from a plugged-in keyboard say, the device
        // must not lock under it.
        let use_now = self.tv.in_use();
        if use_now != self.in_use {
            self.in_use = use_now;
            cx.in_use(use_now);
        }
        // sway reads every mouse while it runs, behind or not: the shell
        // must not read them too and move its cursor on the panel.
        let sway = matches!(
            self.tv.phase(),
            Phase::Starting | Phase::On | Phase::Stopping
        );
        if sway != self.takes_mouse {
            self.takes_mouse = sway;
            cx.takes_mouse(sway);
        }
        // The TV's bar has a clock; behind or not, it moves each minute
        // while the session runs, and never otherwise.
        match (self.tv.phase() == Phase::On, self.clock) {
            (true, None) => self.clock = Some(cx.after(cx.to_next_minute())),
            (false, Some(t)) => {
                cx.cancel(t);
                self.clock = None;
            }
            _ => {}
        }
    }

    /// Ends the session, then the app: Stop desktop on the TV's bar.
    fn stop_desktop(&mut self, cx: &mut Cx) {
        match self.tv.phase() {
            Phase::On | Phase::Starting => {
                self.quitting = true;
                self.let_go();
                self.tv.stop();
                self.kill = Some(cx.after(GRACE_MS));
            }
            Phase::Stopping => self.quitting = true,
            _ => cx.quit(),
        }
    }

    fn scale_label(&self) -> &'static str {
        SCALES
            .iter()
            .find(|(k, _)| *k == self.scale)
            .map_or(SCALES[0].1, |(_, l)| *l)
    }

    fn mode_label(&self) -> &'static str {
        MODES
            .iter()
            .find(|(k, _)| *k == self.mode)
            .map_or(MODES[0].1, |(_, l)| *l)
    }

    fn selected_window(&self) -> Option<Window> {
        self.tv.windows().get(self.windows.selected()).cloned()
    }

    fn send_keys_to_tv(&mut self) {
        if self.tv.phase() == Phase::On {
            self.view = View::Tv { mouse: false };
        }
    }

    /// Lets go of every key the TV holds: the view changed, the app went
    /// behind, or something covered the page.
    fn let_go(&mut self) {
        if !self.pressed.is_empty() || matches!(self.view, View::Tv { .. }) {
            self.tv.release_keys();
        }
        self.pressed.clear();
        for code in std::mem::take(&mut self.panel_pressed) {
            self.tv.panel_key(code, false);
        }
        self.repeats = 0;
    }

    fn start(&mut self, cx: &mut Cx) {
        if self.tv.phase() == Phase::Off {
            self.tv.start(Mode::parse(Some(&self.mode)));
            if let Some(e) = self.tv.error() {
                cx.toast_tone(Tone::Critical, &e);
            }
        }
        self.sync(cx);
    }

    fn type_key(&mut self, key: &RawKey) {
        // A device app reads the device's own codes, Fn and Sym included.
        if self.tv.panel_focused() {
            if key.code == gh0st_core::keys::code::ESC {
                if key.state == KeyState::Press {
                    self.tv.panel_key(key.code, true);
                    self.tv.panel_key(key.code, false);
                }
                return;
            }
            match key.state {
                KeyState::Press => {
                    if !self.panel_pressed.contains(&key.code) {
                        self.panel_pressed.push(key.code);
                    }
                    self.tv.panel_key(key.code, true);
                }
                KeyState::Release => {
                    if let Some(i) = self.panel_pressed.iter().position(|&c| c == key.code) {
                        self.panel_pressed.remove(i);
                        self.tv.panel_key(key.code, false);
                    }
                }
                // Its keyboard repeats by itself.
                KeyState::Repeat => {}
            }
            return;
        }
        // Fn+Esc, the Esc key: a tap, since its release may come without
        // Fn and go to back.
        if key.code == gh0st_core::keys::code::ESC {
            if key.state == KeyState::Press {
                self.tv.key(key.code, true);
                self.tv.key(key.code, false);
            }
            return;
        }
        match key.state {
            KeyState::Press => {
                let send = keys::translate(key.code, key.text, self.tv.shift_held());
                let (downs, ups) = match send {
                    Send::None => return,
                    Send::Same(c) => (vec![(c, true)], vec![(c, false)]),
                    Send::Translated { code, shift } => keys::presses(code, shift),
                };
                for (c, down) in downs {
                    self.tv.key(c, down);
                }
                self.pressed.insert(key.code, ups);
            }
            KeyState::Release => {
                if let Some(ups) = self.pressed.remove(&key.code) {
                    for (c, down) in ups {
                        self.tv.key(c, down);
                    }
                }
            }
            // Apps repeat held keys themselves, at sway's rate.
            KeyState::Repeat => {}
        }
    }

    fn point(&mut self, key: &RawKey) {
        match (keys::mouse(key.code), key.state) {
            (Mouse::Move(x, y), KeyState::Press | KeyState::Repeat) => {
                if key.state == KeyState::Press {
                    self.repeats = 0;
                }
                let v = keys::speed(self.repeats);
                self.repeats += 1;
                self.tv.pointer_move(x as f64 * v, y as f64 * v);
            }
            (Mouse::Button(b), KeyState::Press) => self.tv.pointer_button(b, true),
            (Mouse::Button(b), KeyState::Release) => self.tv.pointer_button(b, false),
            (Mouse::Scroll(n), KeyState::Press | KeyState::Repeat) => self.tv.pointer_scroll(n),
            _ => {}
        }
    }
}

impl Page for App {
    fn title(&self) -> &str {
        match self.view {
            View::Windows => gh0st_core::i18n::tr("Desktop"),
            View::Apps => gh0st_core::i18n::tr("Apps"),
            View::Tv { mouse: false } => gh0st_core::i18n::tr("Keys on TV"),
            View::Tv { mouse: true } => gh0st_core::i18n::tr("Mouse on TV"),
        }
    }

    fn icon(&self) -> &str {
        match self.view {
            View::Tv { mouse: true } => "mouse-pointer-2",
            View::Tv { .. } => "keyboard",
            _ => "monitor",
        }
    }

    fn status(&self) -> Option<(&str, Tone)> {
        match self.tv.phase() {
            Phase::On => Some((gh0st_core::i18n::tr("TV"), Tone::Ok)),
            Phase::Starting | Phase::Stopping => Some((gh0st_core::i18n::tr("TV"), Tone::Info)),
            _ => None,
        }
    }

    fn about(&self) -> &str {
        "The desktop runs on a TV or monitor on the HDMI port. Its windows are listed here. \
         Keys on TV sends every key to the focused window; Esc comes back, and Fn+Esc \
         sends Esc. \
         Fn+Space turns the arrows into a mouse: Enter clicks, Space right-clicks, \
         PgUp and PgDn scroll."
    }

    fn bars(&self) -> Bars {
        match self.view {
            View::Tv { .. } => Bars::top_only(),
            _ => Bars::top(),
        }
    }

    fn raw_keys(&self) -> bool {
        matches!(self.view, View::Tv { .. })
    }

    fn quiet(&self) -> bool {
        matches!(self.view, View::Tv { .. })
    }

    fn commands(&self, c: &mut Commands) {
        let on = self.tv.phase() == Phase::On;
        let in_tv = matches!(self.view, View::Tv { .. });
        let mouse = matches!(self.view, View::Tv { mouse: true });
        c.group("Desktop");
        if self.tv.phase() == Phase::Off && self.view == View::Windows {
            c.add(Command::action(START, "Start").keys("Enter").keys_only());
        }
        if on {
            let tv = Command::action(
                TV,
                if in_tv {
                    "Back to the panel"
                } else {
                    "Keys on TV"
                },
            )
            .keys("Fn+Enter");
            c.add(if self.view == View::Windows {
                tv.chip(7, "keyboard", "TV")
            } else {
                tv
            });
            c.add(
                Command::toggle(MOUSE, "Mouse", mouse)
                    .keys("Fn+Space")
                    .mode("On the TV", in_tv),
            );
        }
        // Keys here would be taken from the TV: only off it.
        if on && self.view == View::Windows {
            c.add(
                Command::action(APPS, "Apps")
                    .chip(5, "layout-grid", "Apps")
                    .opens(),
            );
            let any = !self.tv.windows().is_empty();
            c.add(
                Command::action(CLOSE_WINDOW, "Close window")
                    .keys("Del")
                    .chip(6, "x", "Close")
                    .enabled(any),
            );
            c.add(
                Command::action(FLOAT, "Float or tile")
                    .keys("t")
                    .enabled(any),
            );
            c.add(
                Command::action(FULLSCREEN, "Full screen")
                    .keys("f")
                    .enabled(any),
            );
        }
        c.group("Settings");
        c.add(Command::choice(MODE, "Resolution", self.mode_label()));
        c.add(Command::choice(SCALE, "App scale", self.scale_label()));
    }

    fn command(&mut self, id: u32, step: Step, cx: &mut Cx) {
        match id {
            START => self.start(cx),
            TV => {
                if matches!(self.view, View::Tv { .. }) {
                    self.let_go();
                    self.view = View::Windows;
                } else {
                    self.send_keys_to_tv();
                }
            }
            MOUSE => {
                self.let_go();
                if let View::Tv { mouse } = self.view {
                    self.view = View::Tv { mouse: !mouse };
                }
            }
            APPS => {
                if self.tv.phase() == Phase::On {
                    self.view = View::Apps;
                }
            }
            CLOSE_WINDOW => {
                if let Some(w) = self.selected_window() {
                    self.tv.close(w.id);
                }
            }
            FLOAT => {
                if let Some(w) = self.selected_window() {
                    self.tv.float(w.id);
                }
            }
            FULLSCREEN => {
                if let Some(w) = self.selected_window() {
                    self.tv.fullscreen(w.id);
                }
            }
            MODE => {
                let i = MODES.iter().position(|(k, _)| *k == self.mode).unwrap_or(0);
                let n = MODES.len();
                let next = match step {
                    Step::Prev => (i + n - 1) % n,
                    _ => (i + 1) % n,
                };
                self.mode = MODES[next].0.into();
                cx.settings().set_str(MODE_KEY, &self.mode);
                if self.tv.phase() == Phase::On {
                    cx.toast("At the next start");
                }
            }
            SCALE => {
                let i = SCALES
                    .iter()
                    .position(|(k, _)| *k == self.scale)
                    .unwrap_or(0);
                let n = SCALES.len();
                let next = match step {
                    Step::Prev => (i + n - 1) % n,
                    _ => (i + 1) % n,
                };
                self.scale = SCALES[next].0.into();
                cx.settings().set_str(SCALE_KEY, &self.scale);
                if self.tv.phase() == Phase::On {
                    cx.toast("At the next start");
                }
            }
            _ => {}
        }
        self.sync(cx);
    }

    fn key(&mut self, key: Key, cx: &mut Cx) {
        match self.view {
            View::Windows => {
                if self.tv.phase() == Phase::Off && key == Key::Enter {
                    self.start(cx);
                    return;
                }
                if let Some(Action::Open(i)) = self.windows.key(key)
                    && let Some(w) = self.tv.windows().get(i)
                {
                    self.tv.focus(w.id);
                    self.send_keys_to_tv();
                }
            }
            View::Apps => {
                if let Some(Action::Open(i)) = self.apps.key(key) {
                    let n = self.installed.len();
                    let opened = match self.installed.get(i).cloned() {
                        Some(app) => self.tv.launch(&app),
                        None => match self.tv.device_apps().get(i - n) {
                            Some((file, _)) => self.tv.launch_device(file),
                            None => Ok(()),
                        },
                    };
                    match opened {
                        Ok(()) => self.send_keys_to_tv(),
                        Err(e) => {
                            eprintln!("gh0st-desktop: {e}");
                            cx.toast_tone(Tone::Critical, &e);
                        }
                    }
                }
            }
            View::Tv { .. } => {}
        }
        self.sync(cx);
    }

    /// Esc leaves the app list, the TV, and the pointer for typing.
    fn can_back(&self) -> bool {
        self.view != View::Windows
    }

    fn back(&mut self, _: &mut Cx) -> bool {
        match self.view {
            View::Tv { mouse: false } => {
                self.let_go();
                self.view = View::Windows;
                false
            }
            View::Tv { mouse: true } => {
                self.let_go();
                self.view = View::Tv { mouse: false };
                false
            }
            View::Apps => {
                self.view = View::Windows;
                false
            }
            View::Windows => true,
        }
    }

    fn raw(&mut self, key: &RawKey, _: &mut Cx) {
        match self.view {
            View::Tv { mouse: true } => self.point(key),
            View::Tv { mouse: false } => self.type_key(key),
            _ => {}
        }
    }

    fn start(&mut self, cx: &mut Cx) {
        // The SDK has read our link's fd number. Children must not: a stale
        // number would name some other fd in them.
        // SAFETY: before this app starts any thread or child.
        unsafe { std::env::remove_var(gh0st_core::link::ENV) };
        if let Some(m) = cx.settings().get_str(MODE_KEY) {
            self.mode = m.to_string();
        }
        if let Some(s) = cx.settings().get_str(SCALE_KEY) {
            self.scale = s.to_string();
        }
        self.sync(cx);
    }

    fn ready(&mut self, w: Watch, cx: &mut Cx) {
        let Some(&(fd, _)) = self.watches.iter().find(|&&(_, x)| x == w) else {
            return;
        };
        if self.tv.ready(fd) {
            if self.tv.phase() != Phase::On && matches!(self.view, View::Tv { .. } | View::Apps) {
                self.let_go();
                self.view = View::Windows;
            }
            cx.redraw();
        }
        self.sync(cx);
    }

    fn exited(&mut self, pid: i32, _: Option<i32>, cx: &mut Cx) {
        if self.tv.exited(pid) {
            self.pressed.clear();
            self.view = View::Windows;
            if let Some(t) = self.kill.take() {
                cx.cancel(t);
            }
            self.kill = Some(cx.after(GRACE_MS));
            if let Some(e) = self.tv.error() {
                cx.toast_tone(Tone::Warning, &e);
            }
            if self.quitting {
                cx.quit();
            }
            cx.redraw();
        }
        self.sync(cx);
    }

    fn timer(&mut self, t: Timer, cx: &mut Cx) {
        if self.kill == Some(t) {
            self.kill = None;
            self.tv.kill_rest();
        }
        if self.clock == Some(t) {
            self.clock = Some(cx.after(cx.to_next_minute()));
            self.tv.tick();
        }
        self.sync(cx);
    }

    /// The shell refused the password typed on the TV.
    fn unlock_refused(&mut self, wait_ms: u64, cx: &mut Cx) {
        self.tv.unlock_refused(wait_ms);
        self.sync(cx);
    }

    /// The device locked: so does the TV, until it unlocks.
    fn locked(&mut self, locked: bool, cx: &mut Cx) {
        if locked {
            self.let_go();
            self.view = View::Windows;
        }
        self.tv.lock(locked);
        cx.redraw();
    }

    fn covered(&mut self, _: &mut Cx) {
        self.let_go();
    }

    fn front(&mut self, front: bool, _: &mut Cx) {
        if !front {
            self.let_go();
            self.view = View::Windows;
        }
    }

    /// Close app, Esc held, or the shell's close: the session ends with
    /// the app, and nothing it started stays.
    fn stop(&mut self, _: &mut Cx) {
        self.let_go();
        self.tv.stop();
        self.tv.finish(QUIT_GRACE_MS);
    }

    fn draw(&self, ui: &mut Ui) {
        use gh0st_core::i18n::tr;

        match self.view {
            View::Tv { mouse } => {
                let (icon, line) = if mouse {
                    ("mouse-pointer-2", "The arrows move the pointer")
                } else {
                    ("keyboard", "Keys go to the TV")
                };
                let keys: &[(&str, &str)] = if mouse {
                    &[("Enter", "click"), ("Space", "right")]
                } else {
                    &[("Fn+Space", "mouse"), ("Fn+Enter", "panel")]
                };
                let note = self
                    .tv
                    .windows()
                    .iter()
                    .find(|w| w.activated)
                    .map(|w| w.title.clone())
                    .unwrap_or_default();
                ui.notice(icon, None, line, &note, keys);
            }
            View::Apps => {
                let device = self.tv.device_apps();
                let mut rows: Vec<Row> = self
                    .installed
                    .iter()
                    .map(|e| Row::link(tr(e.label)).icon(crate::menu::icon_for("", e.program)))
                    .collect();
                // The device's own apps come after, each on a panel of its own.
                rows.extend(
                    device
                        .iter()
                        .map(|(_, name)| Row::link(name).icon("monitor").value(tr("Device"))),
                );
                ui.list(&self.apps, &rows);
            }
            View::Windows => match self.tv.phase() {
                Phase::Unplugged => ui.notice(
                    "monitor",
                    None,
                    "Connect a TV or monitor",
                    "to the HDMI port",
                    &[],
                ),
                Phase::Off => {
                    let note = self
                        .tv
                        .error()
                        .unwrap_or_else(|| "Apps and windows on the TV".into());
                    ui.notice("monitor", None, "Desktop", &note, &[("Enter", "start")]);
                }
                Phase::Starting => ui.message("monitor", "Starting the desktop…"),
                Phase::Stopping => ui.message("monitor", "Closing the desktop…"),
                Phase::On => {
                    let wins = self.tv.windows();
                    if wins.is_empty() {
                        ui.notice("monitor", None, "No windows yet", "", &[("5", "apps")]);
                        return;
                    }
                    let titles: Vec<String> = wins
                        .iter()
                        .map(|w| {
                            if w.title.is_empty() {
                                w.app_id.clone()
                            } else {
                                w.title.clone()
                            }
                        })
                        .collect();
                    let rows: Vec<Row> = wins
                        .iter()
                        .zip(&titles)
                        .map(|(w, t)| {
                            let row = Row::link(t).icon(crate::menu::icon_for(&w.app_id, ""));
                            if w.activated {
                                row.value(tr("Focused"))
                            } else if w.minimized {
                                row.value(tr("Hidden"))
                            } else {
                                row
                            }
                        })
                        .collect();
                    ui.list(&self.windows, &rows);
                }
            },
        }
    }
}
