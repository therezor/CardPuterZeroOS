//! The page stack and everything that drives it: keys, timers, jobs, the
//! frame. The device loop, the sim and the test driver all feed this.

use crate::bars::{Bars, Chip};
use crate::command::{Commands, Step};
use crate::dialog::{self, Answer, Dialog};
use crate::hit::{HitMap, Pointer, PointerKind, Scroller, Target};
use crate::key::{self, Key};
use crate::menu::{Menu, Out, Sheet, SheetOut};
use crate::page::{Cx, Job, JobEvent, Page, Request, Shared, Timer, Watch};
use crate::ui::Ui;
use gh0st_core::keys::code as keys_code;
use gh0st_core::keys::{Keyboard, State};
use gh0st_core::sound::Sound;
use gh0st_core::{battery, child, job, rt, status};
use gh0st_ui::marquee::Marquee;
use gh0st_ui::theme::Tone;
use gh0st_ui::widgets::{self, Battery, Hint, Look, Net, Status};
use gh0st_ui::{Canvas, Rect, Theme, theme};
use std::os::fd::RawFd;
use std::path::PathBuf;

const TOAST_MS: u64 = 2000;
/// A busy card shows only for work slower than this, so quick changes
/// don't flash.
const BUSY_GRACE_MS: u64 = 300;
/// The busy bar's step while it shows.
const BUSY_FRAME_MS: u64 = 60;
/// How long a red chip, or a dialog's held yes, is held to run.
const HOLD_MS: u64 = 700;
/// A frame of the hold's fill.
const HOLD_FRAME_MS: u64 = 40;
/// The least time between frames while a drag holds: the panel refreshes
/// every 19.76 ms.
const DRAG_FRAME_MS: u64 = 20;
/// Tab numbers for the top bar.
const TABS: [&str; 9] = ["1", "2", "3", "4", "5", "6", "7", "8", "9"];

struct Toast {
    text: String,
    tone: Tone,
    until: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Held {
    /// A red chip on key 5 to 7: it runs.
    Chip(u8),
    /// A dialog's held yes on 7.
    Dialog,
}

/// A key held to confirm. It exists only while the key is down.
/// How a dialog closed: Enter, Esc, or its chip held on 7.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Answered {
    Yes,
    No,
    Held,
}

struct Hold {
    code: u16,
    what: Held,
    start: u64,
    next: u64,
    pc: u8,
}

struct TimerEntry {
    id: u64,
    owner: usize,
    at: u64,
    every: Option<u64>,
}

/// The owner of a dialog the runtime opens itself.
const TOOL_OWNER: usize = usize::MAX;

struct JobProc {
    id: u64,
    owner: usize,
    job: job::Job,
    /// Bytes of output already handed out as lines.
    sent: usize,
}

struct WatchEntry {
    id: u64,
    owner: usize,
    fd: RawFd,
    /// Bytes waiting for room in the fd.
    out: Vec<u8>,
    /// False while the page holds reads: [`Cx::hold_reads`].
    reads: bool,
    /// Wakes on POLLPRI, not POLLIN: [`Cx::watch_priority`].
    priority: bool,
}

/// What the self-drawn top bar shows. Read at start and on the minute, and
/// the battery every `battery::POLL_MS`.
struct Bar {
    clock: String,
    clock_at: u64,
    /// The test driver's time starts at 0 and owes the wall clock nothing:
    /// its minutes fall on whole minutes of its own.
    own_minutes: bool,
    battery_at: u64,
    battery_dir: Option<PathBuf>,
    battery: Option<Battery>,
    net: Net,
    bluetooth: bool,
}

impl Bar {
    fn new() -> Bar {
        Bar {
            clock: "--:--".into(),
            clock_at: 0,
            own_minutes: false,
            battery_at: 0,
            battery_dir: battery::find(std::path::Path::new("/sys/class/power_supply")),
            battery: None,
            net: Net::None,
            bluetooth: false,
        }
    }

    fn refresh(&mut self, h24: bool, now: u64) {
        let (clock, at) = rt::clock_text(h24);
        self.clock = clock;
        self.clock_at = if self.own_minutes {
            (now / 60_000 + 1) * 60_000
        } else {
            at
        };
        self.battery = self.read_battery();
        self.links();
    }

    fn read_battery(&self) -> Option<Battery> {
        self.battery_dir
            .as_deref()
            .and_then(battery::sample)
            .map(|r| Battery {
                percent: r.percent,
                charging: r.charging,
            })
    }

    /// The battery alone. True if it changed.
    fn poll_battery(&mut self, now: u64) -> bool {
        self.battery_at = now + battery::POLL_MS;
        let b = self.read_battery();
        let changed = b != self.battery;
        self.battery = b;
        changed
    }

    /// Network and Bluetooth, which a finished job (nmcli, bluetoothctl)
    /// may have changed.
    fn links(&mut self) {
        self.bluetooth = status::bluetooth();
        self.net = match status::network(
            std::path::Path::new("/sys/class/net"),
            std::path::Path::new("/proc/net/wireless"),
        ) {
            status::Net::None => Net::None,
            status::Net::Wifi(b) => Net::Wifi(b),
            status::Net::Ethernet => Net::Ethernet,
            status::Net::Hotspot => Net::Hotspot,
        };
    }
}

/// The most Ctrl+V types into a field, a character at a time.
const PASTE_MAX: usize = 1024;

/// Ctrl+V, pressed.
fn is_paste(raw: &gh0st_core::keys::Key) -> bool {
    raw.state == State::Press && raw.ctrl && raw.text.is_some_and(|c| c.eq_ignore_ascii_case(&'v'))
}

enum Overlay {
    None,
    Menu(Menu),
    Help(Sheet),
    Dialog {
        id: u32,
        owner: usize,
        d: Box<Dialog>,
    },
}

#[derive(Default)]
struct ShellTextInput {
    offered: bool,
    next: u32,
    field: Option<std::num::NonZeroU32>,
    sent: Option<std::num::NonZeroU32>,
}

/// Work keys wait for, from [`Cx::busy`].
struct Busy {
    text: String,
    since: u64,
    shown: bool,
    phase: u8,
}

/// What pointer input did to the page since the frame on screen.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Since {
    Nothing,
    /// The selection moved by this many rows: the frame's `at` is that far
    /// behind.
    Moved(isize),
    /// A row or a tile was opened, or a drag scrolled the list: the rows
    /// on screen may not be the frame's.
    Changed,
}

/// A press held: what it landed on, and what moving it does.
struct Drag {
    target: Option<Target>,
    rect: Rect,
    from: (i32, i32),
    touch: bool,
    /// The list or grid the press landed in, while a drag may scroll it.
    scroll: Option<Scroller>,
    /// The selection's row in it, as the drag's arrows left it.
    row: usize,
    /// It went past the slop.
    moved: bool,
    /// It scrolls: the page heard a cancel, and no click follows.
    scrolling: bool,
    /// Rows scrolled so far.
    went: i32,
}

pub(crate) struct Runtime {
    stack: Vec<Box<dyn Page>>,
    pub s: Shared,
    kb: Keyboard,
    pub canvas: Canvas,
    timers: Vec<TimerEntry>,
    jobs: Vec<JobProc>,
    /// Network tools running, from [`Cx::net_tool`].
    tools: Vec<crate::nettool::Tool>,
    /// The tools waiting on the password dialog, which the runtime opens
    /// itself as [`TOOL_OWNER`].
    tool_ask: Vec<u64>,
    /// The helper turned the last password down: the dialog says so.
    tool_wrong: bool,
    /// Jobs that couldn't start: id and owner, told on the next tick.
    pending: Vec<(u64, usize)>,
    watches: Vec<WatchEntry>,
    /// Children pages started themselves: pid and owner.
    adopted: Vec<(i32, usize)>,
    /// When the last frame was drawn, for [`Page::frame_ms`].
    pub last_frame: u64,
    /// The time of the latest event, for what a frame draws over time.
    now: u64,
    /// The selected row's label, sliding once when it is too long.
    marquee: Marquee,
    /// The shell has another app or itself in front: draw nothing, and
    /// keep no deadline that only the screen needs.
    pub paused: bool,
    /// The network changed while paused: the pages hear it on resume.
    net_behind: bool,
    /// The shell link, when the shell started the app.
    pub link: Option<gh0st_core::link::Link>,
    /// The link version the shell's `hello` gave; 0 before it says.
    pub shell_v: u32,
    /// The shell draws the top bar over the app: the app sends it what
    /// to show and keeps no clock or battery of its own.
    pub shell_bar: bool,
    /// The shell takes `home`: the menu has a Home row.
    shell_home: bool,
    /// The shell types into the app (`key` messages): it reads no keyboard
    /// of its own.
    pub shell_keys: bool,
    shell_text: ShellTextInput,
    /// The `bar` message sent last, so an unchanged bar sends nothing.
    bar_sent: Option<Vec<String>>,
    /// Files the app was started with, for [`Page::opened`] after start.
    pub files: Vec<PathBuf>,
    /// Every file a page asked to open, and in which app: what a test
    /// reads, since no shell is there to act on it. Kept in tests only.
    pub open_log: Vec<(Option<String>, PathBuf)>,
    /// A page asked to step back with no shell to do it: the app closed.
    pub(crate) left: bool,
    /// The file portal, once a page asked for a file.
    portal: Option<crate::portal::Client>,
    /// Tests answer picks themselves: no bus is asked.
    pub(crate) portal_offline: bool,
    /// Picks waiting for a test's answer: token, page, what was asked.
    pub(crate) pick_log: Vec<(u64, usize, crate::portal::PickSpec)>,
    /// The app menu or Help, while one is open.
    overlay: Overlay,
    ime: gh0st_ui::ime::Ime,
    /// Keys whose press the menu or a command took: their repeats and
    /// releases don't reach the page.
    taken: Vec<u16>,
    /// The menu row last picked, and the depth of the page it was on.
    menu_last: Option<(usize, u32)>,
    toast: Option<Toast>,
    busy: Option<Busy>,
    /// The app asked to keep the screen on.
    pub awake: bool,
    /// `inuse` as last sent.
    pub in_use: bool,
    /// `mouse` as last sent.
    takes_mouse: bool,
    takes_media_keys: bool,
    /// How many times the page asked the device to lock: for tests.
    pub lock_asks: u32,
    /// And to unlock.
    pub unlock_asks: u32,
    hold: Option<Hold>,
    /// Esc, or 4, pressed on the first page, and when: let go at once on
    /// a page that asks, it opens the menu. Held, the shell closes the app.
    esc_first: Option<(u16, u64)>,
    /// A key whose hold has run: its repeats and release go nowhere, so
    /// they can't type into what the hold opened.
    spent: Option<u16>,
    /// Fn+Esc reached a raw-key page as Esc. Its release goes there too,
    /// though a tapped Fn comes up first.
    fn_esc: bool,
    /// The chip whose key is down, and that key: drawn pressed.
    pressed: Option<(u16, u8)>,
    /// The top page heard `covered` for what covers it now.
    covered: bool,
    bar: Bar,
    /// What the frame on screen drew where, for a pointer.
    hits: HitMap,
    /// What `hits` was drawn for: [`Runtime::frame_key`] at that frame.
    hits_key: (usize, u8, u32),
    /// What pointer input did since `hits` was drawn, in the same wake.
    since: Since,
    /// A press was dropped as aimed at an old frame: its release is too.
    press_dropped: bool,
    /// What a pointer press landed on, and the key it holds down, if any:
    /// the release finishes it.
    pointer_down: Option<(Target, Option<u16>)>,
    /// The button is down: what it pressed, where, and what a drag does.
    drag: Option<Drag>,
    palette: String,
    pub dirty: bool,
    pub quit: bool,
}

impl Runtime {
    /// A runtime for a screen of `size`: its theme's metrics and its canvas
    /// follow it.
    pub fn new(page: Box<dyn Page>, config: Option<PathBuf>, size: (i32, i32)) -> Runtime {
        let mut s = Shared::new(Theme::default(), config);
        let palette = s.settings.config().palette_name().unwrap_or("").to_string();
        s.theme = Theme::sized(theme::named(Some(&palette)), size.0, size.1);
        let t = s.theme;
        Runtime {
            stack: vec![page],
            s,
            kb: Keyboard::load(),
            canvas: Canvas::new(t.m.width, t.m.height),
            timers: Vec::new(),
            jobs: Vec::new(),
            pending: Vec::new(),
            tools: Vec::new(),
            tool_ask: Vec::new(),
            tool_wrong: false,
            watches: Vec::new(),
            adopted: Vec::new(),
            last_frame: 0,
            now: 0,
            marquee: Marquee::default(),
            paused: false,
            net_behind: false,
            link: None,
            shell_v: 0,
            shell_bar: false,
            shell_home: false,
            shell_keys: false,
            shell_text: ShellTextInput::default(),
            bar_sent: None,
            files: Vec::new(),
            open_log: Vec::new(),
            left: false,
            portal: None,
            portal_offline: false,
            pick_log: Vec::new(),
            overlay: Overlay::None,
            ime: gh0st_ui::ime::Ime::default(),
            taken: Vec::new(),
            menu_last: None,
            toast: None,
            busy: None,
            awake: false,
            in_use: false,
            takes_mouse: false,
            takes_media_keys: false,
            lock_asks: 0,
            unlock_asks: 0,
            hold: None,
            esc_first: None,
            spent: None,
            fn_esc: false,
            pressed: None,
            covered: false,
            bar: Bar::new(),
            hits: HitMap::default(),
            hits_key: (0, 0, 0),
            since: Since::Nothing,
            press_dropped: false,
            pointer_down: None,
            drag: None,
            palette,
            dirty: true,
            quit: false,
        }
    }

    /// The test driver's virtual time: the clock ticks on its minutes.
    pub(crate) fn own_time(&mut self) {
        self.bar.own_minutes = true;
        self.s.own_minutes = true;
    }

    /// Under `--sim` and in tests: no battery, as in the shell.
    pub(crate) fn off_device(&mut self) {
        self.bar.battery_dir = None;
        self.bar.battery = None;
    }

    pub fn start(&mut self, now: u64) {
        self.now = now;
        self.bar.refresh(self.h24(), now);
        self.call(0, now, |p, cx| p.start(cx));
        let files = std::mem::take(&mut self.files);
        if !files.is_empty() {
            self.opened(files, now);
        }
    }

    /// The portal's fd while a pick waits, and whether it wants to write.
    pub fn portal_fd(&self) -> Option<(std::os::fd::RawFd, bool)> {
        self.portal
            .as_ref()
            .filter(|c| !c.idle())
            .map(|c| (c.fd(), c.wants_write()))
    }

    /// The portal's fd is ready: hand out the answers that came.
    pub fn portal_ready(&mut self, now: u64) {
        let answers = self.portal.as_mut().map(|c| c.ready()).unwrap_or_default();
        self.hand_out(answers, now);
    }

    fn hand_out(&mut self, answers: Vec<(u64, usize, Option<Vec<PathBuf>>)>, now: u64) {
        // A connection that failed is made again for the next pick.
        if self.portal.as_ref().is_some_and(|c| c.dead()) {
            self.portal = None;
        }
        for (token, owner, paths) in answers {
            self.picked(token, owner, paths, now);
        }
    }

    pub(crate) fn picked(
        &mut self,
        token: u64,
        owner: usize,
        paths: Option<Vec<PathBuf>>,
        now: u64,
    ) {
        let pick = crate::page::Pick(token);
        self.call(owner, now, |p, cx| p.picked(pick, paths, cx));
    }

    /// A notice's action, for the first page: the app's own.
    pub fn notice_action(&mut self, tag: &str, id: &str, now: u64) {
        self.call_quiet(0, now, |p, cx| p.notice_action(tag, id, cx));
    }

    /// A link or an address changed: the top bar's network, then every
    /// page. Behind another app, once when it is back.
    pub fn network_changed(&mut self, now: u64) {
        if self.paused {
            self.net_behind = true;
            return;
        }
        self.bar.links();
        self.dirty = true;
        for i in (0..self.stack.len()).rev() {
            self.call_quiet(i, now, |p, cx| p.network_changed(cx));
        }
    }

    /// Memory is short: every page hears it, top first.
    pub fn low_memory(&mut self, level: u8, now: u64) {
        for i in (0..self.stack.len()).rev() {
            self.call_quiet(i, now, |p, cx| p.low_memory(level, cx));
        }
    }

    /// The device locked or unlocked: every page hears it.
    /// The shell refused an unlock: every page hears it.
    pub fn unlock_refused(&mut self, wait_ms: u64, now: u64) {
        for i in (0..self.stack.len()).rev() {
            self.call_quiet(i, now, |p, cx| p.unlock_refused(wait_ms, cx));
        }
    }

    pub fn locked(&mut self, locked: bool, now: u64) {
        for i in (0..self.stack.len()).rev() {
            self.call_quiet(i, now, |p, cx| p.locked(locked, cx));
        }
    }

    /// Hands `files` to the page on top.
    pub fn opened(&mut self, files: Vec<PathBuf>, now: u64) {
        let top = self.stack.len().saturating_sub(1);
        self.call(top, now, |p, cx| p.opened(&files, cx));
    }

    /// The clock style the shell uses: `gh0st.clock` is `12h` or 24-hour.
    fn h24(&self) -> bool {
        self.s.settings.config().clock_24h()
    }

    /// The top page's title, for tests.
    pub(crate) fn top_title(&self) -> String {
        self.stack
            .last()
            .map(|p| p.title().to_string())
            .unwrap_or_default()
    }

    /// The top page's status word, for tests.
    pub(crate) fn top_status(&self) -> Option<String> {
        self.stack.last()?.status().map(|(s, _)| s.to_string())
    }

    pub fn depth(&self) -> usize {
        self.stack.len()
    }

    /// Runs `f` on page `i` with a fresh `Cx`, then carries out what it asked.
    fn call(&mut self, i: usize, now: u64, f: impl FnOnce(&mut dyn Page, &mut Cx)) {
        if self.stack.get(i).is_some() {
            self.dirty = true;
        }
        self.call_quiet(i, now, f);
    }

    /// As `call`, but draws only if the page asks.
    fn call_quiet(&mut self, i: usize, now: u64, f: impl FnOnce(&mut dyn Page, &mut Cx)) {
        let Some(page) = self.stack.get_mut(i) else {
            return;
        };
        self.s.now = now;
        f(page.as_mut(), &mut Cx { s: &mut self.s });
        self.apply(i, now);
    }

    fn apply(&mut self, owner: usize, now: u64) {
        let requests = std::mem::take(&mut self.s.requests);
        // Once its page has closed, what it asked for after belongs to no
        // one: Steps may have put the next step at the same index.
        let mut closed = false;
        for r in requests {
            if closed {
                match r {
                    Request::Spawn { mut input, .. } => {
                        if let Some(i) = input.as_mut() {
                            i.fill(0);
                        }
                        continue;
                    }
                    Request::Push(_)
                    | Request::Timer { .. }
                    | Request::Watch { .. }
                    | Request::HoldReads(..)
                    | Request::Write { .. }
                    | Request::Adopt(_)
                    | Request::NetTool { .. }
                    | Request::Ask(..)
                    | Request::Pick { .. }
                    | Request::ShowKeys
                    | Request::Back
                    | Request::Done => continue,
                    _ => {}
                }
            }
            match r {
                Request::Push(page) => {
                    self.ime.clear();
                    if self.quit {
                        continue;
                    }
                    self.stack.push(page);
                    let top = self.stack.len() - 1;
                    self.call(top, now, |p, cx| p.start(cx));
                }
                Request::Back => {
                    let mine = self.stack.len() == owner + 1;
                    closed = self.pop(now) && mine;
                }
                Request::Done => {
                    let mine = self.stack.len() == owner + 1;
                    self.s.done = true;
                    closed = self.pop(now) && mine;
                }
                Request::Quit => self.quit_all(),
                Request::Toast(text, tone) => self.show_toast(text, tone, now),
                Request::Busy(Some(text)) => match &mut self.busy {
                    Some(b) => {
                        b.text = text;
                        self.dirty |= b.shown;
                    }
                    None => {
                        self.busy = Some(Busy {
                            text,
                            since: now,
                            shown: false,
                            phase: 0,
                        })
                    }
                },
                Request::Busy(None) => {
                    if self.busy.take().is_some_and(|b| b.shown) {
                        self.dirty = true;
                    }
                }
                Request::Timer { id, ms, every } => self.timers.push(TimerEntry {
                    id,
                    owner,
                    at: now + ms,
                    every: every.then_some(ms),
                }),
                Request::Cancel(id) => self.timers.retain(|t| t.id != id),
                Request::Spawn {
                    id,
                    argv,
                    mut input,
                } => {
                    self.spawn(id, owner, &argv, input.as_deref());
                    // A password may be in it.
                    if let Some(i) = input.as_mut() {
                        i.fill(0);
                    }
                }
                Request::NetTool { id, req } => {
                    let path = self.s.net_tools.clone();
                    self.tools
                        .push(crate::nettool::Tool::start(id, owner, &path, req));
                }
                Request::Watch { id, fd, priority } => self.watches.push(WatchEntry {
                    id,
                    owner,
                    fd,
                    out: Vec::new(),
                    reads: true,
                    priority,
                }),
                Request::Unwatch(id) => self.watches.retain(|w| w.id != id),
                Request::HoldReads(id, hold) => {
                    if let Some(w) = self.watches.iter_mut().find(|w| w.id == id) {
                        w.reads = !hold;
                    }
                }
                Request::Write { id, bytes } => {
                    if let Some(w) = self.watches.iter_mut().find(|w| w.id == id) {
                        queue(w, &bytes);
                    }
                }
                Request::Adopt(pid) => self.adopted.push((pid, owner)),
                Request::Redraw => self.dirty = true,
                Request::Links => {
                    self.bar.links();
                    self.dirty = true;
                }
                Request::KeepAwake(on) if on != self.awake => {
                    self.awake = on;
                    if let Some(l) = &self.link {
                        l.send(&["awake", if on { "1" } else { "0" }]);
                    }
                }
                Request::KeepAwake(_) => {}
                Request::InUse(on) if on != self.in_use => {
                    self.in_use = on;
                    if let Some(l) = &self.link {
                        l.send(&["inuse", if on { "1" } else { "0" }]);
                    }
                }
                Request::InUse(_) => {}
                Request::TakesMouse(on) if on != self.takes_mouse => {
                    self.takes_mouse = on;
                    if let Some(l) = &self.link {
                        l.send(&["mouse", if on { "1" } else { "0" }]);
                    }
                }
                Request::TakesMouse(_) => {}
                Request::TakesMediaKeys(on) if on != self.takes_media_keys => {
                    self.takes_media_keys = on;
                    if let Some(l) = &self.link {
                        l.send(&["media", if on { "1" } else { "0" }]);
                    }
                }
                Request::TakesMediaKeys(_) => {}
                Request::UnlockDevice(mut pw) => {
                    self.unlock_asks += 1;
                    if let Some(l) = &self.link {
                        let field = gh0st_core::link::secret_field(&pw);
                        l.send(&["unlock", &field]);
                        field.into_bytes().fill(0);
                    }
                    pw.fill(0);
                }
                Request::LockDevice => {
                    self.lock_asks += 1;
                    if let Some(l) = &self.link {
                        l.send(&["lock"]);
                    }
                }
                Request::Open(name) => {
                    if let Some(l) = &self.link {
                        l.send(&["open", &name]);
                    }
                }
                Request::Leave => match &self.link {
                    Some(l) if self.shell_v >= 2 => {
                        l.send(&["leave"]);
                    }
                    _ => {
                        self.left = true;
                        self.quit_all();
                    }
                },
                Request::Pick { token, spec } => {
                    if self.portal_offline {
                        self.pick_log.push((token, owner, spec));
                        continue;
                    }
                    if self.portal.as_ref().is_none_or(|c| c.dead()) {
                        self.portal = crate::portal::Client::connect();
                    }
                    let asked = match &mut self.portal {
                        Some(c) => c.pick(token, owner, &spec),
                        None => Err("no session bus".into()),
                    };
                    match asked {
                        Ok(()) => {
                            // The answer may have come in with the reply,
                            // and the fd won't say so again.
                            let answers =
                                self.portal.as_mut().map(|c| c.drain()).unwrap_or_default();
                            self.hand_out(answers, now);
                        }
                        Err(why) => {
                            eprintln!("gh0st app: pick: {why}");
                            self.show_toast("No file chooser".into(), Tone::Warning, now);
                            self.picked(token, owner, None, now);
                        }
                    }
                }
                Request::OpenFile { app, path } => {
                    let field = gh0st_core::link::path_field(&path);
                    match &self.link {
                        Some(l) if self.shell_v >= 2 => {
                            let sent = match &app {
                                Some(a) => l.send(&["open-with", a, &field]),
                                None => l.send(&["open-file", &field]),
                            };
                            if !sent {
                                self.show_toast("Couldn't open that".into(), Tone::Warning, now);
                            }
                        }
                        Some(_) => {
                            self.show_toast("Update gh0st to open files".into(), Tone::Warning, now)
                        }
                        None => {}
                    }
                    // For a test to read; a real run keeps none.
                    if self.portal_offline {
                        self.open_log.push((app, path));
                    }
                }
                Request::Sound(s) => self.play(s),
                Request::Notify(text) => match &self.link {
                    Some(l) if self.paused => {
                        l.send(&["toast", &text]);
                    }
                    _ => self.show_toast(text, Tone::Info, now),
                },
                Request::Ask(id, d) => {
                    // A question the work needs answered takes over.
                    self.busy = None;
                    self.s.asking = true;
                    self.ime.clear();
                    self.shell_text.field = None;
                    self.overlay = Overlay::Dialog {
                        id,
                        owner,
                        d: Box::new(d),
                    };
                    self.dirty = true;
                }
                Request::ShowKeys => {
                    self.overlay = Overlay::Help(self.help(owner, None));
                    self.dirty = true;
                }
            }
        }
        self.retheme();
        self.check_cover(now);
    }

    /// Follows `gh0st.palette`, so a change to it shows at once.
    pub(crate) fn retheme(&mut self) {
        let name = self.s.settings.config().palette_name().unwrap_or("");
        if name != self.palette {
            self.palette = name.to_string();
            let m = self.s.theme.m;
            self.s.theme = Theme::sized(theme::named(Some(name)), m.width, m.height);
            self.dirty = true;
        }
    }

    /// The busy card's text, while it shows.
    pub(crate) fn busy_text(&self) -> Option<&str> {
        self.busy
            .as_ref()
            .filter(|b| b.shown)
            .map(|b| b.text.as_str())
    }

    /// The open dialog's title and the error under its field.
    pub(crate) fn dialog_text(&self) -> Option<(&str, Option<&str>)> {
        match &self.overlay {
            Overlay::Dialog { d, .. } => Some((d.title.as_str(), d.error.as_deref())),
            _ => None,
        }
    }

    pub(crate) fn toast_text(&self) -> Option<&str> {
        self.toast.as_ref().map(|t| t.text.as_str())
    }

    fn show_toast(&mut self, text: String, tone: Tone, now: u64) {
        let text = if matches!(tone, Tone::Warning | Tone::Critical) {
            gh0st_core::i18n::diagnostic(&text)
        } else {
            gh0st_core::i18n::tr(&text).into()
        };
        self.toast = Some(Toast {
            text,
            tone,
            until: now + TOAST_MS,
        });
        self.dirty = true;
    }

    /// Closes the top page. False when it stays: the last page of an app
    /// that can't close.
    fn pop(&mut self, now: u64) -> bool {
        if self.stack.len() == 1 && !self.s.closable {
            self.s.done = false;
            return false;
        }
        self.overlay = Overlay::None;
        self.s.asking = false;
        self.menu_last = None;
        // The work a closed page waited on is no longer anyone's to show.
        self.busy = None;
        let Some(top) = self.stack.len().checked_sub(1) else {
            return false;
        };
        self.stop_page(top);
        self.stack.pop();
        match self.stack.len() {
            0 => self.quit = true,
            n => self.call(n - 1, now, |p, cx| p.uncovered(cx)),
        }
        // Heard by the parent's uncovered, and by no page after it.
        self.s.done = false;
        self.dirty = true;
        // The password dialog went with the page; a lower page's tool
        // still waits on it.
        self.ask_for_tools();
        true
    }

    fn stop_page(&mut self, i: usize) {
        if let Some(page) = self.stack.get_mut(i) {
            page.stop(&mut Cx { s: &mut self.s });
            self.s.requests.clear();
        }
        self.timers.retain(|t| t.owner < i);
        for j in self.jobs.iter().filter(|j| j.owner >= i) {
            // SAFETY: kill(2) on a pid this runtime started.
            unsafe { libc::kill(j.job.pid, libc::SIGTERM) };
        }
        self.jobs.retain(|j| j.owner < i);
        // Hanging up stops the tool: the helper kills it and puts the
        // interface back.
        self.tools.retain(|t| t.owner < i);
        let tools = &self.tools;
        self.tool_ask.retain(|id| tools.iter().any(|t| t.id == *id));
        if self.tool_ask.is_empty()
            && matches!(
                self.overlay,
                Overlay::Dialog {
                    owner: TOOL_OWNER,
                    ..
                }
            )
        {
            self.overlay = Overlay::None;
            self.s.asking = false;
        }
        self.watches.retain(|w| w.owner < i);
        self.adopted.retain(|a| a.1 < i);
        // An answer must not reach the page pushed in its place.
        self.pick_log.retain(|p| p.1 < i);
        if let Some(c) = &mut self.portal {
            c.forget(i);
        }
    }

    /// Closes every page, top first. SIGTERM and SIGINT land here.
    pub fn quit_all(&mut self) {
        for i in (0..self.stack.len()).rev() {
            self.stop_page(i);
        }
        self.stack.clear();
        self.quit = true;
    }

    fn top_bars(&self) -> Bars {
        self.stack.last().map(|p| p.bars()).unwrap_or_default()
    }

    /// A pointer event at `(x, y)` on the screen, from a finger when
    /// `touch`. It goes where the frame on screen drew: the page hears it
    /// first, then it acts as the keys for that spot would, through the
    /// same path keys take.
    pub fn pointer(&mut self, kind: PointerKind, x: i32, y: i32, touch: bool, now: u64) {
        self.now = now;
        if kind != PointerKind::Move && self.marquee.reset() {
            self.dirty = true;
        }
        let covered =
            !matches!(self.overlay, Overlay::None) || self.busy.as_ref().is_some_and(|b| b.shown);
        if kind == PointerKind::Move {
            self.drag_to(x, y, covered, now);
            return;
        }
        if kind == PointerKind::Cancel {
            self.press_dropped = false;
            self.cancel_press(x, y, now);
            return;
        }
        // A press dropped below: its release goes nowhere either.
        if kind == PointerKind::Release && self.press_dropped {
            self.press_dropped = false;
            return;
        }
        // Read in the same wake as what opened a page, the menu or a
        // dialog, it was aimed at the frame before: a queued double click
        // must not be the Enter of a dialog nobody saw. It clicks nothing.
        if self.hits_key != self.frame_key() {
            match kind {
                PointerKind::Press => self.press_dropped = true,
                PointerKind::Release => self.cancel_press(x, y, now),
                _ => {}
            }
            return;
        }
        // The same inside one page: a press moved the selection, a click
        // opened a row (a folder) or a drag scrolled, so the frame's rows
        // are not where they were. A press aimed at them clicks nothing.
        if self.stale() {
            match (kind, self.since) {
                (PointerKind::Press, _) => {
                    self.press_dropped = true;
                    return;
                }
                (PointerKind::Wheel(_), Since::Changed) => return,
                _ => {}
            }
        }
        // A drag that scrolled has had its cancel: the release ends it.
        if kind == PointerKind::Release && self.drag.as_ref().is_some_and(|d| d.scrolling) {
            self.drag = None;
            self.pointer_down = None;
            return;
        }
        let hit = self.hits.at(x, y);
        let from = match (&self.drag, kind) {
            (Some(d), PointerKind::Release) => d.from,
            _ => (x, y),
        };
        let touch = match (&self.drag, kind) {
            (Some(d), PointerKind::Release) => d.touch,
            _ => touch,
        };
        let e = Pointer {
            kind,
            x,
            y,
            target: hit.map(|h| h.1),
            rect: hit.map(|h| h.0).unwrap_or_default(),
            from,
            touch,
        };
        match kind {
            PointerKind::Press => {
                // A row or a tile scrolls its list on a drag, unless the
                // page takes the press: then the drag is the page's.
                let scroll = e
                    .target
                    .filter(|_| !covered)
                    .and_then(|t| self.hits.scroller(t));
                let row = match e.target {
                    Some(Target::Row { i, .. } | Target::Cell { i, .. }) => i,
                    _ => 0,
                };
                self.drag = Some(Drag {
                    target: e.target,
                    rect: e.rect,
                    from: (x, y),
                    touch,
                    scroll,
                    row: row / scroll.map_or(1, |s| s.cols.max(1)),
                    moved: false,
                    scrolling: false,
                    went: 0,
                });
            }
            PointerKind::Release => self.drag = None,
            _ => {}
        }
        let down = match kind {
            PointerKind::Release => self.pointer_down.take(),
            _ => None,
        };
        // A key a press held goes up whoever takes the release.
        if let Some((_, Some(code))) = down {
            self.raw_key(code, 0, now);
        }
        if let (false, Some(top)) = (covered, self.stack.len().checked_sub(1)) {
            let mut taken = false;
            self.call(top, now, |p, cx| taken = p.pointer(&e, cx));
            self.dirty = true;
            if taken {
                if let Some(d) = self.drag.as_mut().filter(|_| kind == PointerKind::Press) {
                    d.scroll = None;
                }
                return;
            }
        }
        if kind == PointerKind::Release {
            if let Some((was, None)) = down
                && e.target.is_some_and(|t| t.same_spot(was))
            {
                self.click(was, now);
            }
            return;
        }
        match (kind, e.target) {
            (PointerKind::Wheel(n), _) => {
                let code = if n > 0 {
                    keys_code::DOWN
                } else {
                    keys_code::UP
                };
                // The arrows wrap a menu or a list; a wheel stops at its ends.
                // Notches read in one wake count from where the last left it.
                let went = match self.since {
                    Since::Moved(w) if self.stale() => w,
                    _ => 0,
                };
                let room = match (&self.overlay, e.target) {
                    (Overlay::Menu(m), _) => m.room(n > 0),
                    (_, Some(t @ Target::Row { at, .. })) if !covered => {
                        let at = at.saturating_add_signed(went);
                        match self.hits.scroller(t) {
                            Some(s) if n > 0 => s.len.saturating_sub(at + 1),
                            Some(_) => at,
                            None => usize::MAX,
                        }
                    }
                    _ => usize::MAX,
                };
                let steps = (n.unsigned_abs() as usize).min(16).min(room);
                if steps > 0 {
                    // A press held on a row clicks nothing once the wheel
                    // moved the selection off it.
                    if matches!(self.pointer_down, Some((_, None))) {
                        self.pointer_down = None;
                    }
                    for _ in 0..steps {
                        self.tap(code, now);
                    }
                    let steps = steps as isize;
                    self.moved(if n > 0 { steps } else { -steps });
                }
            }
            (_, Some(Target::Chip(n))) => {
                // Held while the button is: a hold chip runs on a hold.
                let code = key::digit_code(n);
                self.raw_key(code, 1, now);
                self.pointer_down = Some((Target::Chip(n), Some(code)));
            }
            // Under the menu, Help or a dialog the frame marked only what
            // they drew. A press off them goes back, as a press outside a
            // menu closes it: a dialog hears Esc, which never says yes.
            (_, Some(Target::Raw(_)) | None) if covered => {
                if e.target.is_none() {
                    self.tap(keys_code::ESC, now);
                }
            }
            (_, Some(t @ (Target::Row { .. } | Target::Cell { .. }))) => {
                self.select_spot(t, now);
                self.pointer_down = Some((t, None));
            }
            (_, Some(Target::Key(code))) => {
                self.raw_key(code, 1, now);
                self.pointer_down = Some((Target::Key(code), Some(code)));
            }
            (_, Some(Target::Command(id))) => {
                if let Some(top) = self.stack.len().checked_sub(1) {
                    self.call(top, now, |p, cx| p.command(id, Step::Run, cx));
                }
            }
            (_, Some(Target::Raw(_)) | None) => {}
        }
    }

    /// Moves the selection of a list or grid onto the row or tile `t`, with
    /// the arrows: the page hears it as keys.
    fn select_spot(&mut self, t: Target, now: u64) {
        let (code, n) = match t {
            Target::Row { i, at, .. } if i > at => (keys_code::DOWN, i - at),
            Target::Row { i, at, .. } => (keys_code::UP, at - i),
            Target::Cell { i, at, .. } if i > at => (keys_code::RIGHT, i - at),
            Target::Cell { i, at, .. } => (keys_code::LEFT, at - i),
            _ => return,
        };
        for _ in 0..n {
            self.tap(code, now);
        }
        if n > 0 {
            let n = n as isize;
            self.moved(if matches!(code, keys_code::DOWN | keys_code::RIGHT) {
                n
            } else {
                -n
            });
        }
    }

    /// The selection moved `by` rows since the frame on screen.
    fn moved(&mut self, by: isize) {
        self.since = match self.since {
            Since::Nothing => Since::Moved(by),
            Since::Moved(n) => Since::Moved(n + by),
            Since::Changed => Since::Changed,
        };
        // A frame is due either way: it is what lets presses in again.
        self.dirty = true;
    }

    /// The frame on screen is behind what pointer input did. While the
    /// app holds the screen no frame comes, so nothing counts as stale.
    fn stale(&self) -> bool {
        self.since != Since::Nothing && !self.s.held
    }

    /// The right button at `(x, y)`: the page's menu, as key 8 opens it,
    /// on the row or tile under it. Over a dialog or the busy card it does
    /// nothing; over the menu it closes it, as 8 does; over Help it opens
    /// the menu.
    fn context_menu(&mut self, x: i32, y: i32, now: u64) {
        let busy = self.busy.as_ref().is_some_and(|b| b.shown);
        if busy || matches!(self.overlay, Overlay::Dialog { .. }) || self.drag.is_some() {
            return;
        }
        let Some(top) = self.stack.len().checked_sub(1) else {
            return;
        };
        // A page that types every key, as the terminal does, still has a
        // menu: 8 types there, so the right button is the way to it.
        if !self.top_bars().menu {
            return;
        }
        match self.overlay {
            Overlay::Menu(_) => return self.close_overlay(),
            // Aimed at a frame behind the page, it would pick a row the
            // user never saw: Delete would act on the wrong file.
            Overlay::None if self.hits_key != self.frame_key() || self.stale() => return,
            Overlay::None => {
                // Commands act on the selection: the click picks what it is on.
                if let Some((_, t @ (Target::Row { .. } | Target::Cell { .. }))) =
                    self.hits.at(x, y)
                {
                    self.select_spot(t, now);
                }
            }
            _ => self.close_overlay(),
        }
        self.sound(Sound::Select);
        self.open_menu(top);
    }

    /// Motion with the button down goes to the page, with what was pressed
    /// and its rect. Only a page that takes it is drawn again. Past
    /// [`theme::DRAG_SLOP`] a press on a list's row or a grid's tile
    /// becomes a scroll: the page hears a cancel, nothing is clicked, and
    /// the list follows the pointer a row at a time.
    fn drag_to(&mut self, x: i32, y: i32, covered: bool, now: u64) {
        let Some(d) = self.drag.as_mut() else {
            return;
        };
        if covered {
            return self.cover_drag(x, y, now);
        }
        if d.scrolling {
            return self.scroll_drag(y, now);
        }
        let far = (x - d.from.0).abs().max((y - d.from.1).abs()) > theme::DRAG_SLOP;
        if far && !d.moved {
            d.moved = true;
            if d.scroll.is_some() {
                d.scrolling = true;
                // No click: a key the press held goes up, and the page
                // drops what the press began.
                self.cancel_click(x, y, now);
                return self.scroll_drag(y, now);
            }
        }
        let Some(top) = self.stack.len().checked_sub(1) else {
            return;
        };
        let e = self.drag_event(PointerKind::Move, x, y);
        let mut taken = false;
        self.call_quiet(top, now, |p, cx| taken = p.pointer(&e, cx));
        if taken {
            self.dirty = true;
        }
    }

    /// A drag over the menu or Help steps it as the wheel does, a line
    /// for each one the pointer passes: a finger has no wheel. Nothing is
    /// clicked after. A press on a chip or a key stays a held key.
    fn cover_drag(&mut self, x: i32, y: i32, now: u64) {
        if !matches!(self.overlay, Overlay::Menu(_) | Overlay::Help(_)) {
            return;
        }
        let pitch = self.s.theme.m.line_h.max(1);
        let Some(d) = self.drag.as_mut() else {
            return;
        };
        if matches!(d.target, Some(Target::Chip(_) | Target::Key(_))) {
            return;
        }
        let far = (x - d.from.0).abs().max((y - d.from.1).abs()) > theme::DRAG_SLOP;
        if far && !d.moved {
            d.moved = true;
            d.scrolling = true;
            self.pointer_down = None;
        }
        if !d.scrolling {
            return;
        }
        let went = (d.from.1 - y) / pitch;
        let n = went - d.went;
        d.went = went;
        let code = if n > 0 {
            keys_code::DOWN
        } else {
            keys_code::UP
        };
        for _ in 0..n.unsigned_abs().min(16) {
            self.tap(code, now);
        }
    }

    /// The pointer event of the press held, with its kind now.
    fn drag_event(&self, kind: PointerKind, x: i32, y: i32) -> Pointer {
        let d = self.drag.as_ref();
        Pointer {
            kind,
            x,
            y,
            target: d.and_then(|d| d.target),
            rect: d.map(|d| d.rect).unwrap_or_default(),
            from: d.map_or((x, y), |d| d.from),
            touch: d.is_some_and(|d| d.touch),
        }
    }

    /// A press turned scroll: what it held lets go and the page hears a
    /// cancel, as for a mouse pulled out. The drag stays.
    fn cancel_click(&mut self, x: i32, y: i32, now: u64) {
        if let Some((_, Some(code))) = self.pointer_down.take() {
            self.raw_key(code, 0, now);
        }
        let Some(top) = self.stack.len().checked_sub(1) else {
            return;
        };
        let e = self.drag_event(PointerKind::Cancel, x, y);
        self.call_quiet(top, now, |p, cx| {
            p.pointer(&e, cx);
        });
    }

    /// The scrolling drag is at `y`: its list starts as many rows on as
    /// the pointer went up from the press, the selection moved with the
    /// arrows to stay in view. A frame is drawn only when a row is passed.
    fn scroll_drag(&mut self, y: i32, now: u64) {
        let Some(d) = self.drag.as_mut() else {
            return;
        };
        let Some(s) = d.scroll else {
            return;
        };
        let went = (d.from.1 - y) / s.pitch.max(1);
        if went == d.went {
            return;
        }
        d.went = went;
        let last = s.len.saturating_sub(s.rows) as i64;
        let first = (s.first as i64 + went as i64).clamp(0, last) as usize;
        let row = d.row;
        let (code, n) = if row < first {
            (keys_code::DOWN, first - row)
        } else if row >= first + s.rows {
            (keys_code::UP, row + 1 - first - s.rows)
        } else {
            (0, 0)
        };
        d.row = if code == keys_code::DOWN {
            row + n
        } else {
            row - n
        };
        for _ in 0..n {
            self.tap(code, now);
        }
        self.hits.scroll_to(s.grid, s.id, first);
        self.since = Since::Changed;
        self.dirty = true;
    }

    /// The press ends with no click: a key it held goes up, and the page
    /// hears it, to drop a drag.
    fn cancel_press(&mut self, x: i32, y: i32, now: u64) {
        if let Some((_, Some(code))) = self.pointer_down.take() {
            self.raw_key(code, 0, now);
        }
        // A scroll's page heard its cancel when it began.
        if self.drag.as_ref().is_none_or(|d| d.scrolling) {
            self.drag = None;
            return;
        }
        let Some(top) = self.stack.len().checked_sub(1) else {
            return;
        };
        let e = self.drag_event(PointerKind::Cancel, x, y);
        self.drag = None;
        let mut taken = false;
        self.call_quiet(top, now, |p, cx| taken = p.pointer(&e, cx));
        if taken {
            self.dirty = true;
        }
    }

    /// The shell's `pointer` message: what its mouse did on the page.
    pub fn link_pointer(&mut self, m: &[String], now: u64) {
        if let Some(e) = gh0st_core::link::pointer_of(m) {
            self.shell_pointer(e, now);
        }
    }

    /// A pointer event from the shell (link `pointer`), or from a sim's
    /// script: motion reaches the page only while the button is down.
    pub fn shell_pointer(&mut self, e: gh0st_core::pointer::Event, now: u64) {
        use gh0st_core::pointer::Kind;
        if self.paused {
            return;
        }
        let (x, y) = (e.x, e.y);
        let kind = match e.kind {
            Kind::Move => PointerKind::Move,
            Kind::Press => PointerKind::Press,
            Kind::Release => PointerKind::Release,
            Kind::Wheel(n) => PointerKind::Wheel(n),
            Kind::Cancel => PointerKind::Cancel,
            Kind::Menu => return self.context_menu(x, y, now),
            // A tap: the shell times the hold that closes the app.
            Kind::Back => return self.tap(keys_code::ESC, now),
            Kind::BackUp | Kind::MenuUp => return,
        };
        if kind == PointerKind::Move && self.drag.is_none() {
            return;
        }
        self.pointer(kind, x, y, !e.cursor, now);
    }

    /// The release on what was pressed: a row or a tile opens, as Enter.
    fn click(&mut self, t: Target, now: u64) {
        if matches!(t, Target::Row { .. } | Target::Cell { .. }) {
            // A frame is due either way: it is what lets presses in again.
            self.since = Since::Changed;
            self.dirty = true;
            self.tap(keys_code::ENTER, now);
        }
    }

    /// A key pressed and let go at once.
    fn tap(&mut self, code: u16, now: u64) {
        self.raw_key(code, 1, now);
        self.raw_key(code, 0, now);
    }

    /// The shell draws the top bar, as its `hello` offered.
    fn shell_draws_bar(&self) -> bool {
        self.shell_bar && self.link.is_some()
    }

    /// The shell said hello: its version, and whether it draws the bar.
    pub fn hello(&mut self, m: &[String]) {
        self.shell_v = m.get(1).and_then(|v| v.parse().ok()).unwrap_or(1);
        self.shell_home = m.iter().skip(2).any(|w| w == gh0st_core::link::OFFERS_HOME);
        self.shell_keys = m.iter().skip(2).any(|w| w == gh0st_core::link::OFFERS_KEYS);
        let shell_text = self.shell_keys
            && m.iter()
                .skip(2)
                .any(|w| w == gh0st_core::link::OFFERS_TEXT_INPUT);
        if self.shell_text.offered != shell_text {
            self.shell_text.offered = shell_text;
            self.shell_text.field = None;
            self.shell_text.sent = None;
        }
        let offered =
            self.shell_v >= 4 && m.iter().skip(2).any(|w| w == gh0st_core::link::OFFERS_BAR);
        if offered != self.shell_bar {
            self.shell_bar = offered;
            self.bar_sent = None;
            self.dirty = true;
            if !offered {
                // The app keeps time again from here.
                let h24 = self.h24();
                self.bar.refresh(h24, rt::now_ms());
            }
        }
    }

    /// The shell's `key` message: a key it typed for the app. Heard only
    /// once its `hello` offered `keys`; the app reads no keyboard then.
    pub fn link_key(&mut self, m: &[String], now: u64) {
        if !self.shell_keys || self.paused {
            return;
        }
        if let Some((code, value)) = gh0st_core::link::key_of(m) {
            self.raw_key(code, value, now);
        }
    }

    /// The shell is gone: the app draws its own bar from now on.
    pub fn shell_gone(&mut self, now: u64) {
        self.link = None;
        self.shell_home = false;
        self.shell_keys = false;
        self.shell_text = ShellTextInput::default();
        if std::mem::take(&mut self.shell_bar) {
            let h24 = self.h24();
            self.bar.refresh(h24, now);
            self.dirty = true;
        }
    }

    /// A library-owned dialog knows whether its field is secret. Keep any
    /// page's own input implementation independent of that decision.
    fn shell_text_dialog(&self) -> bool {
        self.shell_text.offered
            && !self.paused
            && !self.busy.as_ref().is_some_and(|b| b.shown)
            && self.pinyin_available()
            && matches!(&self.overlay, Overlay::Dialog { d, .. }
                if d.field.as_ref().is_some_and(|field| !field.secret))
    }

    pub fn sync_text_focus(&mut self) {
        if self.shell_text_dialog() {
            if self.shell_text.field.is_none() {
                self.shell_text.next = self.shell_text.next.wrapping_add(1).max(1);
                self.shell_text.field = std::num::NonZeroU32::new(self.shell_text.next);
            }
        } else {
            self.shell_text.field = None;
        }
        if self.shell_text.sent != self.shell_text.field {
            let id = self.shell_text.field.map_or(0, std::num::NonZeroU32::get);
            if self
                .link
                .as_ref()
                .is_some_and(|l| l.send(&["text-focus", &id.to_string()]))
            {
                self.shell_text.sent = self.shell_text.field;
            }
        }
    }

    pub fn link_text_commit(&mut self, m: &[String]) {
        if let Some((field, text)) = gh0st_core::link::text_commit_of(m)
            && self.shell_text.field == Some(field)
            && self.shell_text_dialog()
            && let Overlay::Dialog { d, .. } = &mut self.overlay
        {
            d.paste(text);
            self.dirty = true;
        }
    }

    /// What the frame on screen marked, for tests.
    pub(crate) fn hits(&self) -> &[(Rect, Target)] {
        self.hits.spots()
    }

    /// One evdev key event.
    pub fn raw_key(&mut self, code: u16, value: i32, now: u64) {
        self.now = now;
        // A key may change what is selected: a long label starts from rest.
        if value == 1 && self.marquee.reset() {
            self.dirty = true;
        }
        let raw = self.stack.last().is_some_and(|p| p.raw_keys());
        self.kb.set_repeat_all(raw);
        if let Some(k) = self.kb.event(code, value, now) {
            self.key(&k, now);
        }
        self.check_cover(now);
    }

    /// Held keys that are due to repeat.
    pub fn repeat(&mut self, now: u64) {
        while let Some(k) = self.kb.repeat_due(now) {
            self.key(&k, now);
        }
    }

    /// Tells the top page once when Help, the menu, a dialog or the busy
    /// card comes over it: keys, releases too, go there until it closes.
    fn check_cover(&mut self, now: u64) {
        let over =
            !matches!(self.overlay, Overlay::None) || self.busy.as_ref().is_some_and(|b| b.shown);
        if !over {
            self.covered = false;
            return;
        }
        if self.covered {
            return;
        }
        self.covered = true;
        // A press held on the page ends here: its release will land on
        // the cover, and a drag's timer must not run on under it.
        if let Some(d) = &self.drag {
            let (x, y) = d.from;
            self.cancel_press(x, y, now);
        }
        if let Some(top) = self.stack.len().checked_sub(1) {
            self.call_quiet(top, now, |p, cx| p.covered(cx));
        }
    }

    fn key(&mut self, raw: &gh0st_core::keys::Key, now: u64) {
        let Some(top) = self.stack.len().checked_sub(1) else {
            return;
        };
        if raw.state == State::Release {
            if self.hold.as_ref().is_some_and(|h| h.code == raw.code) {
                self.let_go(now);
            }
            if self.esc_first.is_some_and(|(c, _)| c == raw.code) {
                self.esc_let_go(now);
            }
            if self.pressed.is_some_and(|p| p.0 == raw.code) {
                self.pressed = None;
                self.dirty = true;
            }
        }
        if self.spent == Some(raw.code) {
            if raw.state != State::Press {
                if raw.state == State::Release {
                    self.spent = None;
                }
                return;
            }
            self.spent = None;
        }
        let taken = self.taken.iter().position(|&c| c == raw.code);
        if let (State::Release, Some(i)) = (raw.state, taken) {
            self.taken.swap_remove(i);
            return;
        }
        // While the busy card shows, keys wait, so a second press can't
        // start the change again. Esc hides the card; the work goes on.
        // Before it shows, keys work as ever.
        if self.busy.as_ref().is_some_and(|b| b.shown) {
            if raw.state == State::Press {
                self.take(raw.code);
                if raw.code == keys_code::ESC {
                    self.busy = None;
                    self.dirty = true;
                }
            }
            if raw.state != State::Release {
                return;
            }
        }
        // Help (Fn+H) in every app, raw-key pages too.
        let in_dialog = matches!(self.overlay, Overlay::Dialog { .. });
        if raw.code == keys_code::HELP && !in_dialog {
            if raw.state == State::Press {
                self.take(raw.code);
                if let Overlay::Help(_) = self.overlay {
                    self.close_overlay();
                } else {
                    self.close_overlay();
                    self.overlay = Overlay::Help(self.help(top, None));
                }
                self.dirty = true;
            }
            return;
        }
        if self.handle_pinyin(top, raw, now) {
            return;
        }
        if !matches!(self.overlay, Overlay::None) {
            if raw.state == State::Press {
                self.take(raw.code);
            }
            self.overlay_key(raw, now);
            return;
        }
        if raw.state != State::Release {
            let typing = self.stack[top].typing();
            let held = self.taken.contains(&raw.code);
            match self.commands_of(top).lookup(raw, typing) {
                Some(hit) => {
                    // A key for a hold chip's command holds as the chip does,
                    // so Del can't forget or erase on a tap.
                    if raw.state == State::Press {
                        let bars = self.top_bars();
                        let held =
                            self.chips_of(top, &bars)
                                .into_iter()
                                .enumerate()
                                .find_map(|(k, c)| {
                                    c.filter(|c| c.hold && c.command == Some(hit.id))
                                        .map(|c| (k, c))
                                });
                        if let Some((k, chip)) = held {
                            self.take(raw.code);
                            self.press_chip(top, k as u8 + 4, raw.code, chip, now);
                            return;
                        }
                    }
                    if raw.state == State::Press {
                        self.take(raw.code);
                        self.sound(Sound::Select);
                    }
                    if raw.state == State::Press || hit.repeats {
                        self.call(top, now, |p, cx| p.command(hit.id, hit.step, cx));
                    }
                    return;
                }
                // Held from a command that has gone, as one that changed
                // the mode: its repeats mean nothing now.
                None if held => return,
                None => {}
            }
        }
        let raw_page = self.stack[top].raw_keys();
        // Esc goes back a step on every page, raw-key ones too; Fn+Esc is
        // the Esc key itself, for a program that wants it.
        if raw.code == keys_code::ESC {
            let fn_esc = raw.fn_ || (raw.state != State::Press && self.fn_esc);
            if fn_esc && raw_page {
                self.fn_esc = raw.state != State::Release;
                let plain = gh0st_core::keys::Key { fn_: false, ..*raw };
                self.call_quiet(top, now, |p, cx| p.raw(&plain, cx));
            } else if raw.state == State::Press {
                self.fn_esc = false;
                self.back(top, raw.code, now);
            }
            return;
        }
        if raw_page {
            self.call_quiet(top, now, |p, cx| p.raw(raw, cx));
            return;
        }
        let typing = self.stack[top].typing();
        // Ctrl+V types the first line copied into whatever has focus.
        if typing && is_paste(raw) {
            let text = self.s.clip.paste().unwrap_or_default();
            let line = crate::clipboard::first_line(&text, PASTE_MAX);
            for c in line.chars() {
                self.call(top, now, |p, cx| p.key(Key::Char(c), cx));
            }
            return;
        }
        let bars = self.top_bars();
        let plain = !raw.ctrl && !raw.alt && !raw.fn_;
        if raw.ch == Some('8') && plain && !typing && bars.menu && (bars.bottom || bars.corner) {
            if raw.state == State::Press {
                self.take(raw.code);
                self.sound(Sound::Select);
                self.open_menu(top);
            }
            return;
        }
        let chips = self.chips_of(top, &bars);
        let live = chips.each_ref().map(|c| c.is_some());
        let Some(k) = key::map(raw, typing, live) else {
            return;
        };
        match k {
            Key::Back => self.back(top, raw.code, now),
            Key::Soft(n) => {
                if let Some(chip) = chips[(n - 4) as usize].clone() {
                    self.press_chip(top, n, raw.code, chip, now);
                }
            }
            _ => {
                if let Some(s) = key_sound(k, typing) {
                    self.sound(s);
                }
                self.call(top, now, |p, cx| p.key(k, cx));
            }
        }
    }

    /// A key's sound: none on a quiet page or a raw-key one.
    fn sound(&mut self, s: Sound) {
        if !self.stack.last().is_some_and(|p| p.quiet() || p.raw_keys()) {
            self.play(s);
        }
    }

    /// A system sound through the shell: only in front, only while the
    /// user has sounds on. Without a shell, nothing plays.
    fn play(&mut self, s: Sound) {
        if self.s.paused || !self.s.settings.config().sounds() {
            return;
        }
        if let Some(l) = &self.link {
            l.send(&["sound", s.name()]);
        }
    }

    /// Esc or 4: the page goes back a step if it can. The first page stays:
    /// closing is the shell's, Esc held 3 s, and this asks it to say so.
    fn back(&mut self, top: usize, code: u16, now: u64) {
        let page = &mut self.stack[top];
        let close = page.back(&mut Cx { s: &mut self.s });
        self.apply(top, now);
        self.dirty = true;
        if !close || self.stack.len() != top + 1 {
            self.sound(Sound::Back);
            return;
        }
        if top > 0 {
            self.sound(Sound::Back);
            self.pop(now);
            return;
        }
        // A repeat of 4 asks nothing new.
        if !self.s.closable || self.esc_first.is_some_and(|(c, _)| c == code) {
            return;
        }
        self.esc_first = Some((code, now));
        if !self.stack[0].esc_menu()
            && let Some(l) = &self.link
        {
            l.send(&["close-hint"]);
        }
    }

    /// Esc let go on the first page. Let go before the shell's strip shows,
    /// it opens the menu on a page that asks for that.
    fn esc_let_go(&mut self, now: u64) {
        let Some((_, at)) = self.esc_first.take() else {
            return;
        };
        let tap = now.saturating_sub(at) < gh0st_core::esc::SHOW_MS;
        if tap
            && self.stack.len() == 1
            && matches!(self.overlay, Overlay::None)
            && self.stack[0].esc_menu()
        {
            self.open_menu(0);
        }
    }

    fn press_chip(&mut self, top: usize, n: u8, code: u16, chip: Chip, now: u64) {
        if !chip.runs_key() {
            return;
        }
        self.pressed = Some((code, n));
        self.dirty = true;
        self.sound(Sound::Select);
        if chip.hold {
            self.hold = Some(Hold {
                code,
                what: Held::Chip(n),
                start: now,
                next: now + HOLD_FRAME_MS,
                pc: 0,
            });
            return;
        }
        self.run_chip(top, n, chip.command, now);
    }

    fn run_chip(&mut self, top: usize, n: u8, command: Option<u32>, now: u64) {
        match command {
            Some(id) => self.call(top, now, |p, cx| p.command(id, Step::Run, cx)),
            None => self.call(top, now, |p, cx| p.key(Key::Soft(n), cx)),
        }
    }

    /// Closes the dialog and tells its page how.
    fn answer(&mut self, how: Answered, now: u64) {
        let Overlay::Dialog { id, owner, mut d } =
            std::mem::replace(&mut self.overlay, Overlay::None)
        else {
            return;
        };
        self.s.asking = false;
        self.shell_text.field = None;
        let answer = match how {
            Answered::Yes => Answer::Yes(d.take_text()),
            // A half-typed password goes too, zeroed in place.
            Answered::No | Answered::Held => {
                d.take_text().into_bytes().fill(0);
                if how == Answered::Held && d.also.is_some() {
                    Answer::Also
                } else if how == Answered::Held {
                    Answer::Yes(String::new())
                } else {
                    Answer::No
                }
            }
        };
        self.dirty = true;
        if owner == TOOL_OWNER {
            self.tool_answer(answer);
        } else {
            self.call(owner, now, |p, cx| p.answer(id, answer, cx));
        }
        self.ask_for_tools();
    }

    /// News from a Network tool: lines and its end go to its page, and a
    /// wish for the password joins the dialog.
    fn tool_news(&mut self, id: u64, got: Vec<crate::nettool::Got>, now: u64) {
        use crate::nettool::Got;
        for g in got {
            // Looked up each time: a line may close its page, and a page
            // pushed in its place must not hear the rest.
            let Some(owner) = self.tools.iter().find(|t| t.id == id).map(|t| t.owner) else {
                break;
            };
            match g {
                Got::Line(l) => {
                    self.call(owner, now, |p, cx| p.job(Job(id), JobEvent::Line(l), cx))
                }
                Got::Ask { wrong } => {
                    if !self.tool_ask.contains(&id) {
                        self.tool_ask.push(id);
                    }
                    if wrong {
                        self.tool_wrong = true;
                    }
                }
                Got::End(code) => {
                    self.tools.retain(|t| t.id != id);
                    self.tool_ask.retain(|t| *t != id);
                    self.call(owner, now, |p, cx| p.job(Job(id), JobEvent::Done(code), cx));
                }
            }
        }
        self.ask_for_tools();
    }

    /// Opens the password dialog for the tools that wait, once no other
    /// dialog is up.
    fn ask_for_tools(&mut self) {
        if self.tool_ask.is_empty() || matches!(self.overlay, Overlay::Dialog { .. }) {
            return;
        }
        let wrong = std::mem::take(&mut self.tool_wrong);
        self.busy = None;
        self.s.asking = true;
        self.shell_text.field = None;
        self.overlay = Overlay::Dialog {
            id: 0,
            owner: TOOL_OWNER,
            d: Box::new(crate::helper::password_dialog(wrong)),
        };
        self.dirty = true;
    }

    /// The password dialog closed: every waiting tool asks again with the
    /// password, or ends cancelled.
    fn tool_answer(&mut self, answer: Answer) {
        let path = self.s.net_tools.clone();
        let ids = std::mem::take(&mut self.tool_ask);
        match answer {
            Answer::Yes(password) if !password.is_empty() => {
                let mut password = password.into_bytes();
                for t in self.tools.iter_mut().filter(|t| ids.contains(&t.id)) {
                    t.send(&path, &password);
                }
                password.fill(0);
            }
            _ => {
                for t in self.tools.iter_mut().filter(|t| ids.contains(&t.id)) {
                    t.cancel();
                }
            }
        }
    }

    /// The held key came up before the hold was done: nothing happens. A
    /// red chip says it wants holding.
    fn let_go(&mut self, now: u64) {
        let Some(h) = self.hold.take() else {
            return;
        };
        if let (Held::Dialog, Overlay::Dialog { d, .. }) = (h.what, &self.overlay) {
            let say = gh0st_core::i18n::tr_arg(
                "Hold to {action}",
                "{action}",
                gh0st_core::i18n::tr(d.held_word().unwrap_or(&d.yes)),
            );
            self.show_toast(say, Tone::Info, now);
        }
        if let Held::Chip(n) = h.what {
            let top = self.stack.len().saturating_sub(1);
            let bars = self.top_bars();
            let word = self.chips_of(top, &bars)[(n - 4) as usize]
                .as_ref()
                .map(|c| c.word.to_lowercase())
                .unwrap_or_default();
            self.show_toast(
                gh0st_core::i18n::tr_arg(
                    "Hold to {action}",
                    "{action}",
                    gh0st_core::i18n::tr(&word),
                ),
                Tone::Info,
                now,
            );
        }
        self.dirty = true;
    }

    /// The chips over keys 4 to 7: the page's own, else its live
    /// commands' (5 to 7 only).
    fn chips_of(&self, i: usize, bars: &Bars) -> [Option<Chip>; 4] {
        let from_cmds = self.commands_of(i).chips();
        std::array::from_fn(|k| {
            bars.chips[k].clone().or_else(|| {
                k.checked_sub(1)
                    .and_then(|c| from_cmds[c])
                    .map(|(id, icon, word, on)| Chip::new(icon, word).runs(id).disabled(!on))
            })
        })
    }

    fn open_menu(&mut self, top: usize) {
        let select = self.menu_last.filter(|l| l.0 == top).map(|l| l.1);
        let cmds = self.commands_of(top);
        let home = self.shell_home && self.link.is_some();
        let m = Menu::new(top, cmds, select, self.s.closable, home);
        self.overlay = Overlay::Menu(m);
        self.dirty = true;
    }

    /// Help for page `i`: its chips and the menu, Esc and Enter, its
    /// commands, then the keys that work everywhere.
    fn help(&self, i: usize, menu: Option<Menu>) -> Sheet {
        use gh0st_core::i18n::tr;

        let bars = self.stack.get(i).map(|p| p.bars()).unwrap_or_default();
        let cmds = self.commands_of(i);
        let mut under = Vec::new();
        if bars.bottom {
            for (k, chip) in self.chips_of(i, &bars).iter().enumerate() {
                let Some(chip) = chip else {
                    continue;
                };
                let mut keys = (k + 4).to_string();
                // An icon-only chip is named by the command it runs.
                let mut word = tr(&chip.word).to_owned();
                if let Some(c) = chip.command.and_then(|id| cmds.iter().find(|c| c.id == id)) {
                    if !c.keys.is_empty() {
                        keys = format!("{keys} {}", c.keys_text());
                    }
                    if word.is_empty() {
                        word = crate::command::display_text(&c.label).into();
                    }
                }
                under.push((keys, word));
            }
            if bars.menu {
                under.push(("8".into(), tr("Menu").into()));
            }
        } else if bars.corner && bars.menu {
            under.push(("8".into(), tr("Menu").into()));
        }
        // A page that opens the menu on an Esc tap says so, not "Back".
        let esc_menu = i == 0 && self.stack.first().is_some_and(|p| p.esc_menu());
        let back = match (esc_menu, i == 0 && self.s.closable) {
            (true, true) => "Menu; hold to close",
            (true, false) => "Menu",
            (false, true) => "Back; hold to close",
            (false, false) => "Back",
        };
        let mut keys = vec![
            ("Esc".into(), tr(back).into()),
            ("Enter".into(), tr("Open, or the main thing").into()),
        ];
        if self.pinyin_available() && self.stack.get(i).is_some_and(|page| page.pinyin_input()) {
            keys.push(("Ctrl+Space".into(), tr("Switch input method").into()));
            keys.push(("Ctrl+Tab".into(), tr("Show next-word suggestions").into()));
        }
        let listed: Vec<&crate::command::Command> = cmds.iter().collect();
        let t = &self.s.theme;
        let about = self.stack.get(i).map(|p| p.about()).unwrap_or("");
        let w = t.m.width - 2 * t.m.margin - t.m.scrollbar_w - 18;
        let about = gh0st_ui::text::wrap(t.f.small, tr(about), w);
        let head = crate::menu::chips_head(t.m.keys_under);
        Sheet::new(about, head, under, keys, listed.into_iter(), menu)
    }

    fn take(&mut self, code: u16) {
        // Releases can go missing (a pause drops them): keep this small.
        if self.taken.len() >= 8 {
            self.taken.remove(0);
        }
        self.taken.push(code);
    }

    fn commands_of(&self, i: usize) -> Commands {
        let mut c = Commands::new();
        if let Some(p) = self.stack.get(i) {
            p.commands(&mut c);
        }
        c
    }

    /// The app menu shows, for tests.
    pub(crate) fn menu_open(&self) -> bool {
        matches!(self.overlay, Overlay::Menu(_))
    }

    fn pinyin_available(&self) -> bool {
        gh0st_core::input_methods::InputMethod::ChinesePinyin.enabled(self.s.settings.config())
    }

    fn accepts_pinyin(&self, top: usize) -> bool {
        match &self.overlay {
            Overlay::None => self.stack[top].pinyin_input(),
            Overlay::Dialog { d, .. } => d.field.as_ref().is_some_and(|field| !field.secret),
            _ => false,
        }
    }

    fn handle_pinyin(&mut self, top: usize, raw: &gh0st_core::keys::Key, now: u64) -> bool {
        use gh0st_core::i18n::tr;
        use gh0st_ui::ime::Input;

        if !self.pinyin_available() {
            self.ime.disable();
            return false;
        }
        if self.shell_text_dialog() {
            return false;
        }
        if !self.accepts_pinyin(top) {
            self.ime.clear();
            return false;
        }
        self.ime
            .set_scheme(crate::PinyinScheme::of(self.s.settings.config()));
        let learns = std::env::var_os("GH0ST_PINYIN_PRIVATE").is_none()
            && self
                .s
                .settings
                .get_bool(gh0st_core::config::key::PINYIN_LEARN)
                .unwrap_or(true);
        match self.ime.key(raw, learns.then_some(self.s.home.as_path())) {
            Input::Pass => return false,
            Input::Handled => (),
            Input::Toggled(label) => {
                if !self.top_bars().top {
                    self.show_toast(tr(label).into(), Tone::Info, now);
                }
            }
            Input::Unavailable => {
                self.show_toast(tr("Pinyin unavailable").into(), Tone::Info, now);
            }
            Input::LimitReached => {
                self.show_toast(
                    tr("Select a candidate before typing more").into(),
                    Tone::Info,
                    now,
                );
            }
            Input::Commit(text) => {
                if let Overlay::Dialog { d, .. } = &mut self.overlay {
                    d.paste(&text);
                } else {
                    self.call(top, now, |p, cx| p.insert_pinyin(&text, cx));
                }
            }
        }
        if raw.state == State::Press {
            self.take(raw.code);
        }
        self.dirty = true;
        true
    }

    fn close_overlay(&mut self) {
        self.ime.clear();
        let overlay = std::mem::replace(&mut self.overlay, Overlay::None);
        let menu = match overlay {
            Overlay::Menu(m) => Some(m),
            Overlay::Help(s) => s.menu,
            Overlay::None | Overlay::Dialog { .. } => None,
        };
        // Back on a setting just changed, to change it again; anywhere else
        // the menu opens at the top, on the most used row.
        self.menu_last = menu.and_then(|m| m.changed().map(|id| (m.owner, id)));
        self.dirty = true;
    }

    fn overlay_key(&mut self, raw: &gh0st_core::keys::Key, now: u64) {
        if raw.state != State::Release {
            self.dirty = true;
        }
        if let Overlay::Dialog { d, .. } = &mut self.overlay {
            if d.held_word().is_some() && raw.ch == Some('7') && raw.state == State::Press {
                self.pressed = Some((raw.code, 7));
                self.hold = Some(Hold {
                    code: raw.code,
                    what: Held::Dialog,
                    start: now,
                    next: now + HOLD_FRAME_MS,
                    pc: 0,
                });
                return;
            }
            if d.typing() && is_paste(raw) {
                if let Some(text) = self.s.clip.paste() {
                    d.paste(&crate::clipboard::first_line(&text, PASTE_MAX));
                }
                return;
            }
            match d.key(raw) {
                dialog::Out::Nothing => {}
                dialog::Out::Yes => {
                    self.sound(Sound::Select);
                    self.answer(Answered::Yes, now);
                }
                dialog::Out::No => {
                    self.sound(Sound::Back);
                    self.answer(Answered::No, now);
                }
            }
            return;
        }
        match &mut self.overlay {
            Overlay::None | Overlay::Dialog { .. } => {}
            Overlay::Help(s) => match s.key(raw) {
                SheetOut::Nothing => {}
                // One level back: to the menu it came from, else the page.
                SheetOut::Back => {
                    let menu = match std::mem::replace(&mut self.overlay, Overlay::None) {
                        Overlay::Help(s) => s.menu,
                        _ => None,
                    };
                    if let Some(m) = menu {
                        self.overlay = Overlay::Menu(m);
                    }
                }
                SheetOut::Menu => {
                    let top = self.stack.len().saturating_sub(1);
                    self.overlay = Overlay::None;
                    self.open_menu(top);
                }
            },
            Overlay::Menu(m) => {
                let owner = m.owner;
                // 8 opened it and 8 closes it.
                let eight = raw.ch == Some('8') && !raw.ctrl && !raw.alt && !raw.fn_;
                if eight {
                    if raw.state == State::Press {
                        self.close_overlay();
                    }
                    return;
                }
                let moved = raw.state != State::Release && raw.nav(true).is_some();
                match m.key(raw) {
                    Out::Nothing if moved => self.sound(Sound::Move),
                    Out::Nothing => {}
                    Out::Close => {
                        self.sound(Sound::Back);
                        self.close_overlay();
                    }
                    Out::Quit => {
                        self.close_overlay();
                        self.quit_all();
                    }
                    // The shell pauses the app, as for Fn+Tab.
                    Out::Home => {
                        self.close_overlay();
                        if let Some(l) = &self.link {
                            l.send(&["home"]);
                        }
                    }
                    Out::Help => {
                        if let Overlay::Menu(m) =
                            std::mem::replace(&mut self.overlay, Overlay::None)
                        {
                            let owner = m.owner;
                            self.overlay = Overlay::Help(self.help(owner, Some(m)));
                        }
                    }
                    Out::Run { id, step, close } => {
                        self.sound(Sound::Select);
                        if close {
                            self.close_overlay();
                        }
                        let depth = self.stack.len();
                        self.call(owner, now, |p, cx| p.command(id, step, cx));
                        if !close {
                            let fresh = self.commands_of(owner);
                            match &mut self.overlay {
                                // The command opened or closed a page: the
                                // menu belonged to the old one.
                                _ if self.stack.len() != depth => self.close_overlay(),
                                Overlay::Menu(m) => m.refresh(fresh),
                                _ => {}
                            }
                        }
                    }
                }
            }
        }
    }

    fn spawn(&mut self, id: u64, owner: usize, argv: &[String], input: Option<&[u8]>) {
        let args: Vec<&str> = argv.iter().map(String::as_str).collect();
        match job::spawn(&args, input) {
            Ok(job) => self.jobs.push(JobProc {
                id,
                owner,
                job,
                sent: 0,
            }),
            Err(e) => {
                eprintln!("gh0st app: {}: {e}", args.first().unwrap_or(&""));
                self.pending.push((id, owner));
            }
        }
    }

    /// A Network tool has news to hand out without a read.
    pub fn has_news(&self) -> bool {
        self.tools.iter().any(|t| t.has_queued())
    }

    /// A job is still running, or has yet to report that it couldn't start.
    pub fn has_jobs(&self) -> bool {
        !self.jobs.is_empty() || !self.pending.is_empty() || !self.tools.is_empty()
    }

    /// The fds of running jobs' output, for poll, with their job ids.
    pub fn job_fds(&self) -> Vec<(u64, RawFd)> {
        self.jobs
            .iter()
            .filter(|j| j.job.fd() >= 0)
            .map(|j| (j.id, j.job.fd()))
            .chain(self.tools.iter().filter_map(|t| Some((t.id, t.fd()?))))
            .collect()
    }

    /// Watched fds to poll, with their ids. One whose reads are held and
    /// with nothing to write is left out, so its hangup wakes nothing.
    pub fn watch_fds(&self) -> Vec<(u64, libc::pollfd)> {
        self.watches
            .iter()
            .filter(|w| w.reads || !w.out.is_empty())
            .map(|w| {
                let mut f =
                    gh0st_core::rt::pollfd_rw(w.fd, w.reads && !w.priority, !w.out.is_empty());
                if w.reads && w.priority {
                    f.events |= gh0st_core::rt::pollfd_priority(w.fd).events;
                }
                (w.id, f)
            })
            .collect()
    }

    /// A watched fd is readable or closed.
    pub fn ready(&mut self, id: u64, now: u64) {
        let owner = self
            .watches
            .iter()
            .find(|w| w.id == id && w.reads)
            .map(|w| w.owner);
        if let Some(owner) = owner {
            self.call_quiet(owner, now, |p, cx| p.ready(Watch(id), cx));
        }
    }

    /// A watched fd has room: send what waits.
    pub fn writable(&mut self, id: u64) {
        if let Some(w) = self.watches.iter_mut().find(|w| w.id == id) {
            drain(w);
        }
    }

    /// True when a frame is wanted and the page's least gap since the last
    /// one has passed.
    pub fn frame_due(&self, now: u64) -> bool {
        self.dirty && !self.quit && !self.paused && !self.s.held && now >= self.frame_at()
    }

    /// Another app or the shell is in front: no keys, no frames.
    pub fn pause_input(&mut self, now: u64) {
        self.ime.clear();
        // A dialog waits for its answer; the menu and Help close.
        if !matches!(self.overlay, Overlay::Dialog { .. }) {
            self.overlay = Overlay::None;
        }
        self.hold = None;
        self.esc_first = None;
        self.pressed = None;
        self.pointer_down = None;
        // The page hears a cancel, so a drag's timer ends with it.
        if let Some(d) = &self.drag {
            let (x, y) = d.from;
            self.cancel_press(x, y, now);
        }
        self.drag = None;
        self.taken.clear();
        self.kb.reset();
        self.paused = true;
        self.s.paused = true;
        self.tell_front(false, now);
    }

    fn tell_front(&mut self, front: bool, now: u64) {
        for i in 0..self.stack.len() {
            self.call_quiet(i, now, |p, cx| p.front(front, cx));
        }
    }

    /// Back in front after a pause: keys held before mean nothing now, and
    /// the whole screen is drawn again.
    pub fn resume_input(&mut self, now: u64) {
        // The shell may have dropped the bar while the app was behind.
        self.bar_sent = None;
        // Settings may have changed sounds or the palette meanwhile.
        self.s.settings.reload();
        if !self.pinyin_available() {
            self.ime.disable();
        }
        self.retheme();
        self.kb.reset();
        self.paused = false;
        self.s.paused = false;
        self.dirty = true;
        // A long label slides again, from rest.
        self.marquee.reset();
        self.tell_front(true, now);
        if std::mem::take(&mut self.net_behind) {
            self.network_changed(now);
        }
    }

    fn frame_at(&self) -> u64 {
        let gap = self.stack.last().map_or(0, |p| p.frame_ms());
        // A drag redraws as fast as the pointer reports: no faster than
        // the panel shows.
        let gap = match self.drag {
            Some(_) => gap.max(DRAG_FRAME_MS),
            None => gap,
        };
        self.last_frame + gap
    }

    /// Reads what job `id` printed and hands out whole lines.
    pub fn read_job(&mut self, id: u64, now: u64) {
        if let Some(t) = self.tools.iter_mut().find(|t| t.id == id) {
            let got = t.read();
            self.tool_news(id, got, now);
            return;
        }
        let Some(j) = self.jobs.iter_mut().find(|j| j.id == id) else {
            return;
        };
        j.job.read();
        let closed = j.job.fd() < 0;
        let out = &j.job.bytes()[j.sent..];
        let end = if closed {
            out.len()
        } else {
            out.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1)
        };
        let lines: Vec<String> = String::from_utf8_lossy(&out[..end])
            .lines()
            .map(String::from)
            .collect();
        j.sent += end;
        let owner = j.owner;
        for line in lines {
            self.call(owner, now, |p, cx| p.job(Job(id), JobEvent::Line(line), cx));
        }
        self.reap(now);
    }

    /// Collects exited children, and hands out the exit code of each job
    /// whose output has ended too. Runs on SIGCHLD and when a job's output
    /// ends.
    pub fn reap(&mut self, now: u64) {
        for (pid, status) in child::reap() {
            if let Some(j) = self.jobs.iter_mut().find(|j| j.job.pid == pid) {
                j.job.exited(status);
            } else if let Some(i) = self.adopted.iter().position(|a| a.0 == pid) {
                let (_, owner) = self.adopted.remove(i);
                let code = libc::WIFEXITED(status).then(|| libc::WEXITSTATUS(status));
                self.call_quiet(owner, now, |p, cx| p.exited(pid, code, cx));
            }
        }
        let mut done = Vec::new();
        self.jobs.retain(|j| {
            if j.job.done() {
                done.push((j.id, j.owner, j.job.code()));
                false
            } else {
                true
            }
        });
        if !done.is_empty() {
            self.bar.links();
        }
        for (id, owner, code) in done {
            self.call(owner, now, |p, cx| p.job(Job(id), JobEvent::Done(code), cx));
        }
        for (id, owner) in std::mem::take(&mut self.pending) {
            self.call(owner, now, |p, cx| p.job(Job(id), JobEvent::Done(None), cx));
        }
    }

    /// The next time something is due: a timer, a key repeat, the toast's
    /// end, or while the top bar shows, the clock's minute and the battery
    /// read.
    pub fn next_at(&self) -> Option<u64> {
        if self.quit {
            return None;
        }
        let queued = self.tools.iter().any(|t| t.has_queued());
        if self.paused {
            let pending = (!self.pending.is_empty() || queued).then_some(0);
            return rt::earliest(self.timers.iter().map(|t| Some(t.at)).chain([pending]));
        }
        // Held: what only the screen needs waits until it is taken back.
        let draws = !self.s.held;
        let top = draws && self.top_bars().top && !self.shell_draws_bar();
        let clock = top.then_some(self.bar.clock_at);
        let battery = (top && self.bar.battery_dir.is_some()).then_some(self.bar.battery_at);
        rt::earliest(self.timers.iter().map(|t| Some(t.at)).chain([
            self.kb.repeat_at(),
            self.toast.as_ref().map(|t| t.until),
            self.busy.as_ref().filter(|_| draws).map(|b| match b.shown {
                true => self.last_frame + BUSY_FRAME_MS,
                false => b.since + BUSY_GRACE_MS,
            }),
            self.hold.as_ref().map(|h| h.next.min(h.start + HOLD_MS)),
            clock,
            battery,
            (!self.pending.is_empty() || queued).then_some(0),
            (self.dirty && draws).then(|| self.frame_at()),
            self.marquee.next_at().filter(|_| draws),
        ]))
    }

    /// Fires what is due at `now`.
    pub fn tick(&mut self, now: u64) {
        self.now = now;
        if self.marquee.take_due(now) {
            self.dirty = true;
        }
        self.repeat(now);
        if !self.pending.is_empty() {
            self.reap(now);
        }
        let queued: Vec<u64> = self
            .tools
            .iter()
            .filter(|t| t.has_queued())
            .map(|t| t.id)
            .collect();
        for id in queued {
            if let Some(t) = self.tools.iter_mut().find(|t| t.id == id) {
                let got = t.take_queued();
                self.tool_news(id, got, now);
            }
        }
        while let Some(i) = self.timers.iter().position(|t| t.at <= now) {
            let (id, owner) = (self.timers[i].id, self.timers[i].owner);
            match self.timers[i].every {
                Some(ms) => self.timers[i].at = now + ms,
                None => {
                    self.timers.remove(i);
                }
            }
            self.call(owner, now, |p, cx| p.timer(Timer(id), cx));
        }
        self.hold_tick(now);
        if let Some(b) = &mut self.busy {
            let first = !b.shown && now >= b.since + BUSY_GRACE_MS;
            if first || b.shown && now >= self.last_frame + BUSY_FRAME_MS {
                b.shown = true;
                // Back and forth, once every 1.5 s.
                let t = ((now - b.since) % 1500) * 510 / 1500;
                b.phase = if t < 256 { t } else { 510 - t } as u8;
                self.dirty = true;
            }
        }
        self.check_cover(now);
        // A toast stays while its hold lasts.
        if self.toast.as_ref().is_some_and(|t| t.until <= now) && self.hold.is_none() {
            self.toast = None;
            self.dirty = true;
        }
        if !self.paused && self.top_bars().top && !self.shell_draws_bar() {
            if now >= self.bar.clock_at {
                let h24 = self.h24();
                self.bar.refresh(h24, now);
                self.dirty = true;
            }
            if self.bar.battery_dir.is_some()
                && now >= self.bar.battery_at
                && self.bar.poll_battery(now)
            {
                self.dirty = true;
            }
        }
    }

    fn hold_tick(&mut self, now: u64) {
        let Some(h) = self.hold.as_mut() else {
            return;
        };
        if now < h.next && now < h.start + HOLD_MS {
            return;
        }
        if now < h.start + HOLD_MS {
            h.pc = ((now - h.start) * 100 / HOLD_MS) as u8;
            h.next = now + HOLD_FRAME_MS;
            self.dirty = true;
            return;
        }
        let what = h.what;
        self.spent = Some(h.code);
        self.hold = None;
        self.pressed = None;
        self.dirty = true;
        match what {
            Held::Dialog => self.answer(Answered::Held, now),
            Held::Chip(n) => {
                let top = self.stack.len().saturating_sub(1);
                let bars = self.top_bars();
                let command = self.chips_of(top, &bars)[(n - 4) as usize]
                    .as_ref()
                    .and_then(|c| c.command);
                self.run_chip(top, n, command, now);
            }
        }
    }

    /// What stands in front: how many pages, and which cover over them.
    /// A pointer event aimed at a frame with another answer here landed on
    /// something the user never saw.
    fn frame_key(&self) -> (usize, u8, u32) {
        let busy = self.busy.as_ref().is_some_and(|b| b.shown);
        let (kind, id) = match &self.overlay {
            _ if busy => (4, 0),
            Overlay::None => (0, 0),
            Overlay::Menu(_) => (1, 0),
            Overlay::Help(_) => (2, 0),
            Overlay::Dialog { id, .. } => (3, *id),
        };
        (self.stack.len(), kind, id)
    }

    /// Draws the top page and, until the shell draws them, its bars.
    pub fn render(&mut self) {
        self.dirty = false;
        self.hits_key = self.frame_key();
        self.since = Since::Nothing;
        let Some(page) = self.stack.last() else {
            return;
        };
        let t = self.s.theme;
        let bars = page.bars();
        let mut area = bars.content(&t);
        let detail = page.detail();
        let detail_r = detail_rect(&t, &mut area, detail.len());
        // A long label slides on the page while nothing covers it, and in
        // the menu while it shows; never with animations off.
        let busy = self.busy.as_ref().is_some_and(|b| b.shown);
        let slides = self.s.settings.config().animations() && !busy;
        let open = matches!(self.overlay, Overlay::None);
        let slide = |on: bool| (slides && on).then_some(&self.marquee);
        self.marquee.begin(self.now);
        {
            self.hits.clear();
            let mut ui = Ui::new(&mut self.canvas, &t, &mut self.hits, area, slide(open));
            gh0st_ui::lint::area(Some(area));
            page.draw(&mut ui);
            gh0st_ui::lint::area(None);
        }
        if let Some(r) = detail_r {
            draw_detail(&mut self.canvas, &t, r, &detail);
        }
        // The menu, Help and dialogs cover the detail panel too.
        let area = bars.content(&t);
        self.canvas.set_clip(area);
        // Above the action bar the menu and Help draw.
        let panel_h = (t.m.height - t.m.hint_h - area.y).min(area.h);
        let panel = Rect::new(area.x, area.y, area.w, panel_h);
        // Under a cover the page takes no pointer: only what the cover marks.
        if busy || !open {
            self.hits.clear();
        }
        match &self.overlay {
            Overlay::None => {}
            Overlay::Menu(m) => m.draw(&mut self.canvas, &t, panel, &mut self.hits, slide(true)),
            Overlay::Help(s) => s.draw(&mut self.canvas, &t, panel),
            Overlay::Dialog { d, .. } => d.draw_marked(&mut self.canvas, &t, area, &mut self.hits),
        }
        self.marquee.end();
        if let Some(b) = self.busy.as_ref().filter(|b| b.shown) {
            widgets::busy(&mut self.canvas, &t, area, &b.text, b.phase);
        }
        let full = self.canvas.bounds();
        self.canvas.set_clip(full);
        let top = self.stack.len() - 1;
        let input_mode = if !busy
            && !self.shell_text_dialog()
            && self.pinyin_available()
            && self.accepts_pinyin(top)
        {
            self.ime
                .set_scheme(crate::PinyinScheme::of(self.s.settings.config()));
            self.ime.draw(&mut self.canvas, &t, area);
            self.ime
                .enabled()
                .then(|| (gh0st_core::i18n::tr(self.ime.indicator()), Tone::Info))
        } else {
            None
        };
        let status_item = input_mode.or_else(|| page.status());
        let root = &self.stack[0];
        let shell_bar = self.shell_bar && self.link.is_some();
        // Esc has a step to take: a page to leave, a step of the page's
        // own, or the menu, Help or a dialog to close. A pointer then
        // finds a way back on the screen.
        let under = top.checked_sub(1).and_then(|i| self.stack.get(i));
        let back = under.is_some_and(|p| p.back_over())
            || !matches!(self.overlay, Overlay::None)
            || page.can_back();
        if bars.top {
            let icon = match page.icon() {
                "" => root.icon(),
                i => i,
            };
            let context = match page.context() {
                Some(c) => c,
                None if top > 0 => root.title(),
                None => "",
            };
            let (n, front) = page.tabs();
            // The arrow leads the bar, and a press on it is Esc.
            let icon = if back { widgets::BACK_ICON } else { icon };
            if shell_bar {
                // The shell lays its bar over these rows.
                self.canvas
                    .fill(Rect::new(0, 0, t.m.width, t.m.bar_h), t.c.bg);
                let (status, tone) = status_item.unwrap_or(("", Tone::Info));
                let bar = gh0st_core::link::Bar {
                    icon: icon.to_string(),
                    title: page.title().to_string(),
                    context: context.to_string(),
                    status: status.to_string(),
                    tone: tone.name().to_string(),
                    tabs: n.min(TABS.len()) as u8,
                    front_tab: front.min(u8::MAX as usize) as u8,
                    back,
                };
                send_bar(&self.link, &mut self.bar_sent, Some(&bar));
            } else {
                let s = Status {
                    dock: &[],
                    front: None,
                    icon,
                    title: page.title(),
                    context,
                    tabs: &TABS[..n.min(TABS.len())],
                    front_tab: front,
                    item: status_item,
                    clock: &self.bar.clock,
                    battery: self.bar.battery,
                    net: self.bar.net,
                    bluetooth: self.bar.bluetooth,
                    tools: false,
                    root: false,
                    notices: 0,
                };
                widgets::status_bar(&mut self.canvas, &t, &s);
                if back {
                    for (r, _) in widgets::status_spots(&t, &s) {
                        self.hits.add(r, Target::Key(keys_code::ESC));
                    }
                }
            }
        } else if shell_bar {
            send_bar(&self.link, &mut self.bar_sent, None);
        }
        let none = widgets::Chip::default();
        let menu = |look| widgets::Chip {
            icon: "menu",
            word: "",
            look,
        };
        let bottom = bars.bottom || !matches!(self.overlay, Overlay::None);
        let describe_cancel = |hints: &mut [Hint<'_>]| {
            if self.ime.composing()
                && let Some(escape) = hints.iter_mut().find(|hint| hint.key == "Esc")
            {
                escape.label = gh0st_core::i18n::tr("Cancel Pinyin composition");
            }
        };
        match &self.overlay {
            Overlay::Menu(_) => {
                let chips = [none, none, none, none, menu(Look::On)];
                widgets::action_bar(&mut self.canvas, &t, &chips);
                mark_chips(&mut self.hits, &t, &chips);
            }
            Overlay::Help(_) => {
                let chips = [none, none, none, none, menu(Look::Normal)];
                widgets::action_bar(&mut self.canvas, &t, &chips);
                mark_chips(&mut self.hits, &t, &chips);
            }
            Overlay::Dialog { d, .. } if d.typing() => {
                let mut h: Vec<Hint> = d
                    .hints()
                    .into_iter()
                    .map(|(key, label)| Hint { key, label })
                    .collect();
                describe_cancel(&mut h);
                let hits = &mut self.hits;
                let screen = self.canvas.bounds();
                widgets::hint_bar_marked(&mut self.canvas, &t, &h, None, &mut |r, k| {
                    crate::ui::mark_key(hits, &t, r, screen, k)
                });
            }
            Overlay::Dialog { d, .. } => {
                let mut chips = [none; 5];
                // A chip's word starts with a capital; a hint's doesn't.
                let mut word = d.held_word().unwrap_or(&d.yes).to_string();
                if let Some(f) = word.get_mut(..1) {
                    f.make_ascii_uppercase();
                }
                if d.held_word().is_some() {
                    let look = match &self.hold {
                        Some(h) if h.what == Held::Dialog => Look::Hold(h.pc),
                        _ => Look::Hold(0),
                    };
                    chips[3] = widgets::Chip {
                        icon: "trash-2",
                        word: &word,
                        look,
                    };
                }
                widgets::action_bar(&mut self.canvas, &t, &chips);
                mark_chips(&mut self.hits, &t, &chips);
            }
            Overlay::None if bars.corner && bars.menu => {
                widgets::corner_chip(&mut self.canvas, &t, &menu(Look::Normal));
                let w = t.m.rail_w;
                let r = Rect::new(t.m.width - w, t.m.height - t.m.hint_h, w, t.m.hint_h);
                self.hits.add(r, Target::Chip(8));
            }
            Overlay::None if !bars.bottom => {}
            Overlay::None if page.typing() && bars.search.is_some() => {
                let (q, at) = bars
                    .search
                    .as_ref()
                    .map_or(("", 0), |(q, at)| (q.as_str(), *at));
                let mut keys: Vec<Hint> = bars
                    .hints
                    .iter()
                    .map(|(key, label)| Hint { key, label })
                    .collect();
                if keys.is_empty() {
                    keys.push(Hint {
                        key: "Esc",
                        label: "cancel",
                    });
                }
                describe_cancel(&mut keys);
                let hits = &mut self.hits;
                let screen = self.canvas.bounds();
                widgets::find_bar(&mut self.canvas, &t, q, at, &keys, &mut |r, k| {
                    crate::ui::mark_key(hits, &t, r, screen, k)
                });
            }
            // A mode with no chips, such as moving a row, explains its keys.
            Overlay::None
                if page.typing()
                    || (!bars.hints.is_empty()
                        && self.chips_of(top, &bars).iter().all(Option::is_none)) =>
            {
                let mut h: Vec<Hint> = bars
                    .hints
                    .iter()
                    .map(|(key, label)| Hint { key, label })
                    .collect();
                if h.is_empty() {
                    h = vec![
                        Hint {
                            key: "Esc",
                            label: "back",
                        },
                        Hint {
                            key: "Enter",
                            label: "ok",
                        },
                    ];
                }
                let help = Hint {
                    key: "Fn h",
                    label: "help",
                };
                let hits = &mut self.hits;
                let screen = self.canvas.bounds();
                widgets::hint_bar_marked(&mut self.canvas, &t, &h, Some(help), &mut |r, k| {
                    crate::ui::mark_key(hits, &t, r, screen, k)
                });
            }
            Overlay::None => {
                let found = self.chips_of(top, &bars);
                let mut chips = [none; 5];
                for (k, c) in found.iter().enumerate() {
                    let Some(c) = c else {
                        continue;
                    };
                    let n = k as u8 + 4;
                    let look = match &self.hold {
                        Some(h) if h.what == Held::Chip(n) => Look::Hold(h.pc),
                        // A red chip stays red while its key is down.
                        _ if self.pressed.is_some_and(|p| p.1 == n)
                            && !matches!(c.look, Look::Danger | Look::DangerMain) =>
                        {
                            if matches!(c.look, Look::Main | Look::On) {
                                Look::MainPressed
                            } else {
                                Look::Pressed
                            }
                        }
                        _ => c.look,
                    };
                    chips[k] = widgets::Chip {
                        icon: &c.icon,
                        word: &c.word,
                        look,
                    };
                }
                if bars.menu {
                    chips[4] = menu(Look::Normal);
                }
                // With no top bar to lead with a back arrow, 4 shows it:
                // 4 is Back wherever no chip of the page's has the key.
                if back && !bars.top && chips[0].is_empty() {
                    chips[0] = widgets::Chip {
                        icon: widgets::BACK_ICON,
                        word: "",
                        look: if self.pressed.is_some_and(|p| p.1 == 4) {
                            Look::Pressed
                        } else {
                            Look::Normal
                        },
                    };
                }
                // Keys wait while the busy card shows, so no chip offers one.
                if self.busy.as_ref().is_some_and(|b| b.shown) {
                    chips = [none; 5];
                }
                if bars.over {
                    widgets::action_bar_over(&mut self.canvas, &t, &chips);
                    mark_chips(&mut self.hits, &t, &chips);
                } else {
                    widgets::action_bar(&mut self.canvas, &t, &chips);
                    mark_chips(&mut self.hits, &t, &chips);
                }
            }
        }
        if let Some(toast) = &self.toast {
            let foot = if bottom {
                t.m.height - t.m.hint_h
            } else {
                t.m.height
            };
            widgets::toast(&mut self.canvas, &t, foot, toast.tone, &toast.text, None);
        }
    }
}

/// Takes the detail panel's rows off the foot of `area`, as many of
/// `lines` as fit while the page keeps the panel's own height. None when
/// not one fits, as on the CardputerZero.
fn detail_rect(t: &Theme, area: &mut Rect, lines: usize) -> Option<Rect> {
    let edge = 2 * t.m.margin_v + 1;
    let room = (area.h - theme::PAGE_MIN_H - edge) / t.m.line_h;
    let n = (lines as i32).min(room);
    if n < 1 {
        return None;
    }
    let h = n * t.m.line_h + edge;
    area.h -= h;
    Some(Rect::new(area.x, area.bottom(), area.w, h))
}

/// The detail panel: a rule, then label and value lines.
fn draw_detail(c: &mut Canvas, t: &Theme, r: Rect, lines: &[(&str, String)]) {
    c.set_clip(r);
    c.fill(r, t.c.bg);
    let rule = Rect::new(r.x + t.m.margin, r.y, r.w - 2 * t.m.margin, 1);
    c.fill(rule, t.c.border);
    let mut y = r.y + 1 + t.m.margin_v;
    for (label, value) in lines {
        if y + t.m.line_h > r.bottom() {
            break;
        }
        let line = Rect::new(
            r.x + t.m.margin - 3,
            y,
            r.w - 2 * t.m.margin + 6,
            t.m.line_h,
        );
        widgets::readout(c, t, line, label, value);
        y += t.m.line_h;
    }
}

/// Tells the shell what the top bar shows, if that changed.
fn send_bar(
    link: &Option<gh0st_core::link::Link>,
    sent: &mut Option<Vec<String>>,
    bar: Option<&gh0st_core::link::Bar>,
) {
    let m = gh0st_core::link::Bar::message(bar);
    if sent.as_ref() == Some(&m) {
        return;
    }
    let fields: Vec<&str> = m.iter().map(String::as_str).collect();
    // Unsent, it goes again with the next frame.
    if link.as_ref().is_some_and(|l| l.send(&fields)) {
        *sent = Some(m);
    }
}

/// Marks the slot of each chip in the bar, its whole key's width, as that
/// chip's key.
fn mark_chips(hits: &mut HitMap, t: &Theme, chips: &[widgets::Chip; 5]) {
    let pitch = t.m.softkey_x[1] - t.m.softkey_x[0];
    for i in (0..5).filter(|&i| !chips[i].is_empty()) {
        let r = Rect::new(
            t.m.softkey_x[i] - pitch / 2,
            t.m.height - t.m.hint_h,
            pitch,
            t.m.hint_h,
        );
        hits.add(r, Target::Chip(i as u8 + 4));
    }
}

/// Bytes a watch holds for a reader that isn't reading. A terminal answers
/// each query a program prints; a program that never reads its input would
/// otherwise grow this until the OOM killer comes.
const OUT_MAX: usize = 1024 * 1024;

/// Queues `bytes` for the watch's fd and writes what fits. Past `OUT_MAX`
/// the new bytes are dropped, as a full tty drops input.
fn queue(w: &mut WatchEntry, bytes: &[u8]) {
    let room = OUT_MAX.saturating_sub(w.out.len());
    w.out.extend_from_slice(&bytes[..bytes.len().min(room)]);
    drain(w);
}

/// Writes queued bytes until the fd would block. A broken fd drops them:
/// its reader is gone.
fn drain(w: &mut WatchEntry) {
    while !w.out.is_empty() {
        // SAFETY: writes from a live buffer to an fd the page gave us.
        let n = unsafe { libc::write(w.fd, w.out.as_ptr().cast(), w.out.len()) };
        if n > 0 {
            w.out.drain(..n as usize);
            continue;
        }
        let e = std::io::Error::last_os_error();
        match e.raw_os_error() {
            Some(libc::EINTR) => continue,
            Some(libc::EAGAIN) => return,
            _ => {
                w.out.clear();
                return;
            }
        }
    }
}

/// The sound a page key makes on its own: a move, or a choice.
/// While typing, Left and Right move the caret, which is silent, as in
/// the shell's fields.
fn key_sound(k: Key, typing: bool) -> Option<Sound> {
    match k {
        Key::Up | Key::Down => Some(Sound::Move),
        Key::Left | Key::Right if !typing => Some(Sound::Move),
        Key::Enter => Some(Sound::Select),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bars::Bars;

    struct Plain(bool);

    impl Page for Plain {
        fn title(&self) -> &str {
            "Plain"
        }
        fn draw(&self, _: &mut Ui) {}
        fn bars(&self) -> Bars {
            if self.0 { Bars::top() } else { Bars::none() }
        }
    }

    /// A fake supply. `status` flips to Discharging halfway through 10 s of
    /// virtual time. Returns the wakes and the frames.
    fn run(top: bool, paused: bool) -> (u32, u32) {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("gh0st-poll-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("capacity"), "50\n").unwrap();
        std::fs::write(dir.join("status"), "Charging\n").unwrap();
        let mut rt = Runtime::new(
            Box::new(Plain(top)),
            Some(dir.join("config.json")),
            (320, 170),
        );
        rt.off_device();
        rt.bar.battery_dir = Some(dir.clone());
        rt.start(0);
        rt.bar.clock_at = u64::MAX;
        rt.paused = paused;
        rt.tick(0);
        rt.render();
        let (mut wakes, mut frames) = (0, 0);
        while let Some(at) = rt.next_at().filter(|&at| at <= 10_000) {
            if at > 5_000 {
                std::fs::write(dir.join("status"), "Discharging\n").unwrap();
            }
            rt.tick(at);
            wakes += 1;
            if rt.dirty {
                rt.render();
                frames += 1;
            }
            assert!(wakes < 100, "the read's deadline never moves on");
        }
        std::fs::remove_dir_all(&dir).unwrap();
        (wakes, frames)
    }

    #[test]
    fn a_lit_bar_reads_the_battery_every_poll_and_draws_only_on_a_change() {
        let reads = (10_000 / battery::POLL_MS) as u32;
        assert_eq!(run(true, false), (reads, 1));
        assert_eq!(run(false, false), (0, 0));
        assert_eq!(run(true, true), (0, 0));
    }

    mod portal {
        use super::*;
        use crate::page::Pick;
        use crate::portal::{Client, PickSpec};
        use gh0st_dbus::{Conn, Message, Ty, Value};
        use std::cell::RefCell;
        use std::rc::Rc;

        type Heard = Rc<RefCell<Vec<Option<Vec<PathBuf>>>>>;

        /// Asks for a file as it starts.
        struct Asker(Heard);

        impl Page for Asker {
            fn title(&self) -> &str {
                "Asker"
            }
            fn draw(&self, _: &mut Ui) {}
            fn start(&mut self, cx: &mut Cx) {
                cx.pick(PickSpec::open());
            }
            fn picked(&mut self, _: Pick, paths: Option<Vec<PathBuf>>, _: &mut Cx) {
                self.0.borrow_mut().push(paths);
            }
        }

        /// A runtime whose portal is the returned peer's other end. In the
        /// socket already: `first`, then the reply to the first call,
        /// naming request `/r/1`.
        fn runtime(root: Box<dyn Page>, first: Option<Message>) -> (Runtime, Conn) {
            let (a, b) = gh0st_dbus::conn::pair().unwrap();
            let mut peer = Conn::raw(b).unwrap();
            if let Some(m) = first {
                peer.send(m).unwrap();
            }
            let mut call = Message::call("x", "/x", "x", "OpenFile");
            call.serial = 1;
            peer.send(Message::reply(&call).arg(Value::str("/r/1")))
                .unwrap();
            let dir = std::env::temp_dir().join(format!("gh0st-rt-portal-{}", std::process::id()));
            let mut rt = Runtime::new(root, Some(dir.join("config.json")), (320, 170));
            rt.off_device();
            rt.portal = Some(Client::over(Conn::raw(a).unwrap()));
            (rt, peer)
        }

        #[test]
        fn an_answer_in_with_the_reply_reaches_the_page_at_once() {
            let heard: Heard = Rc::default();
            let uris = Value::Array(Ty::Str, vec![Value::str("file:///tmp/a.txt")]);
            let answer = Message::signal("/r/1", "org.freedesktop.portal.Request", "Response")
                .arg(Value::U32(0))
                .arg(Value::props([("uris", Value::variant(uris))]));
            // The answer comes before the reply: the call parks it.
            let (mut rt, _peer) = runtime(Box::new(Asker(heard.clone())), Some(answer));
            rt.start(0);
            assert_eq!(*heard.borrow(), [Some(vec![PathBuf::from("/tmp/a.txt")])]);
            assert!(rt.portal_fd().is_none(), "nothing left to wait for");
        }

        #[test]
        fn a_page_that_closes_closes_its_chooser() {
            let heard: Heard = Rc::default();
            let (mut rt, mut peer) = runtime(Box::new(Plain(true)), None);
            rt.start(0);
            let h = heard.clone();
            rt.call(0, 0, |_, cx| cx.push(Asker(h)));
            assert_eq!(rt.depth(), 2);
            assert!(rt.portal_fd().is_some());
            rt.pop(0);
            assert!(rt.portal_fd().is_none());
            peer.fill().unwrap();
            let mut closed = Vec::new();
            while let Some(m) = peer.recv().unwrap() {
                if m.is("org.freedesktop.portal.Request", "Close") {
                    closed.push(m.path.clone());
                }
            }
            assert_eq!(closed, [Some("/r/1".to_string())]);
            assert!(heard.borrow().is_empty());
        }
    }

    mod keys {
        use crate::prelude::*;
        use crate::testing::Driver;
        use gh0st_core::keys::Key as RawKey;
        use std::cell::RefCell;
        use std::rc::Rc;

        type Log = Rc<RefCell<Vec<String>>>;

        /// Logs what reaches it. `chips` sets a chip on 5 and a red one on 6.
        struct Probe {
            log: Log,
            typing: bool,
            raw: bool,
        }

        const ERASE: u32 = 1;

        impl Page for Probe {
            fn title(&self) -> &str {
                "Probe"
            }
            fn draw(&self, _: &mut Ui) {}
            fn bars(&self) -> Bars {
                Bars::top()
                    .chip(5, Chip::new("search", "Find"))
                    .chip(6, Chip::new("trash-2", "Erase").hold().runs(ERASE))
            }
            fn typing(&self) -> bool {
                self.typing
            }
            fn raw_keys(&self) -> bool {
                self.raw
            }
            fn key(&mut self, key: Key, cx: &mut Cx) {
                self.log.borrow_mut().push(format!("{key:?}"));
                if key == Key::Enter {
                    let log = self.log.clone();
                    cx.push(Probe {
                        log,
                        typing: false,
                        raw: false,
                    });
                }
            }
            fn raw(&mut self, key: &RawKey, _: &mut Cx) {
                match key.state {
                    gh0st_core::keys::State::Press => self
                        .log
                        .borrow_mut()
                        .push(format!("raw {} fn {}", key.code, key.fn_)),
                    gh0st_core::keys::State::Release => {
                        self.log.borrow_mut().push(format!("raw up {}", key.code))
                    }
                    _ => {}
                }
            }
            fn command(&mut self, id: u32, _: Step, _: &mut Cx) {
                self.log.borrow_mut().push(format!("command {id}"));
            }
            fn covered(&mut self, _: &mut Cx) {
                self.log.borrow_mut().push("covered".into());
            }
        }

        fn probe(typing: bool, raw: bool) -> (Driver, Log) {
            let log = Log::default();
            let d = Driver::new(Probe {
                log: log.clone(),
                typing,
                raw,
            });
            (d, log)
        }

        /// A hold chip that starts typing, as one that opens a password
        /// dialog does.
        struct Typer {
            log: Log,
            typing: bool,
        }

        impl Page for Typer {
            fn title(&self) -> &str {
                "Typer"
            }
            fn draw(&self, _: &mut Ui) {}
            fn bars(&self) -> Bars {
                Bars::top().chip(7, Chip::new("trash-2", "Delete").hold().runs(ERASE))
            }
            fn typing(&self) -> bool {
                self.typing
            }
            fn key(&mut self, key: Key, _: &mut Cx) {
                self.log.borrow_mut().push(format!("{key:?}"));
            }
            fn command(&mut self, _: u32, _: Step, _: &mut Cx) {
                self.typing = true;
            }
        }

        #[test]
        fn a_held_key_doesnt_type_into_what_its_hold_opened() {
            let log = Log::default();
            let mut d = Driver::new(Typer {
                log: log.clone(),
                typing: false,
            });
            d.keys("down 7").wait(2500).keys("up 7").wait(100);
            assert!(log.borrow().is_empty(), "{:?}", log.borrow());
            d.keys("7").wait(50);
            assert_eq!(log.borrow().as_slice(), ["Char('7')"]);
        }

        /// A hold chip whose command also has a key, as Forget on Del.
        struct Forgetter {
            log: Log,
        }

        impl Page for Forgetter {
            fn title(&self) -> &str {
                "Forgetter"
            }
            fn draw(&self, _: &mut Ui) {}
            fn bars(&self) -> Bars {
                Bars::top().chip(7, Chip::new("trash-2", "Forget").hold().runs(ERASE))
            }
            fn commands(&self, c: &mut Commands) {
                c.add(Command::action(ERASE, "Forget").keys("bksp").keys_only());
            }
            fn command(&mut self, id: u32, _: Step, _: &mut Cx) {
                self.log.borrow_mut().push(format!("command {id}"));
            }
        }

        #[test]
        fn a_hold_chips_key_holds_too() {
            let log = Log::default();
            let mut d = Driver::new(Forgetter { log: log.clone() });
            d.keys("backspace").wait(1000);
            assert!(log.borrow().is_empty(), "a tap only asks for a hold");
            assert_eq!(d.toast(), Some("Hold to forget"));
            d.keys("down backspace")
                .wait(1000)
                .keys("up backspace")
                .wait(50);
            assert_eq!(log.borrow().as_slice(), ["command 1"]);
        }

        /// An Esc tap opens the menu, as the terminal's does while typing.
        /// `hold` holds the screen on Enter.
        struct Menuer {
            hold: bool,
        }

        impl Page for Menuer {
            fn title(&self) -> &str {
                "Menuer"
            }
            fn draw(&self, _: &mut Ui) {}
            fn raw_keys(&self) -> bool {
                true
            }
            fn esc_menu(&self) -> bool {
                true
            }
            fn raw(&mut self, key: &RawKey, cx: &mut Cx) {
                if key.state == gh0st_core::keys::State::Press
                    && key.code == gh0st_core::keys::code::ENTER
                {
                    self.hold = !self.hold;
                    cx.hold_screen(self.hold);
                    cx.redraw();
                }
            }
        }

        #[test]
        fn help_says_what_an_esc_tap_does_on_the_page() {
            let rt =
                crate::runtime::Runtime::new(Box::new(Menuer { hold: false }), None, (320, 170));
            assert_eq!(rt.help(0, None).says("Esc"), Some("Menu; hold to close"));
            let page = Forgetter {
                log: Log::default(),
            };
            let rt = crate::runtime::Runtime::new(Box::new(page), None, (320, 170));
            assert_eq!(rt.help(0, None).says("Esc"), Some("Back; hold to close"));
        }

        #[test]
        fn an_esc_tap_can_open_the_menu_and_a_hold_is_the_shells() {
            let mut d = Driver::new(Menuer { hold: false });
            d.listen().shell_hello(&["5"]);
            d.keys("esc").wait(1000);
            assert!(d.menu_open());
            assert_eq!(d.toast(), None);
            d.keys("esc").wait(100);
            assert!(!d.menu_open(), "Esc closes the menu");
            d.keys("down esc").wait(3000).keys("up esc").wait(100);
            assert!(!d.quit());
            assert!(!d.menu_open(), "let go after the strip showed: no menu");
            let heard = d.heard();
            assert!(
                !heard.iter().any(|m| m == "close-hint"),
                "the tap is the menu's: {heard:?}"
            );
        }

        #[test]
        fn a_held_screen_draws_nothing_and_wakes_for_nothing() {
            let mut d = Driver::new(Menuer { hold: false });
            d.wait(100).keys("enter").wait(10);
            assert!(!d.frame_due());
            assert_eq!(d.idle_wakes(5000), 0, "no clock, battery or frame");
            d.keys("enter");
            assert!(d.frame_due(), "taken back: drawn at once");
        }

        #[test]
        fn esc_on_the_first_page_never_closes_the_app_and_asks_the_shell_to_say_how() {
            let (mut d, _) = probe(false, false);
            d.listen().shell_hello(&["5"]);
            d.keys("esc").wait(1000);
            assert!(!d.quit());
            assert_eq!(d.toast(), None, "the shell's strip says it");
            assert_eq!(d.heard(), ["close-hint"]);
            d.keys("down esc").wait(1500);
            assert!(!d.quit(), "past the old 0.7 s: closing is the shell's");
            d.wait(2000);
            assert!(!d.quit());
            assert_eq!(d.heard(), ["close-hint"], "once a press");
            d.keys("up esc");
            assert_eq!(d.idle_wakes(5000), 0, "nothing waits on the let go");
        }

        #[test]
        fn without_a_shell_a_first_page_esc_does_nothing() {
            let (mut d, _) = probe(false, false);
            d.keys("esc\ndown esc").wait(4000).keys("up esc");
            assert!(!d.quit());
            assert_eq!(d.toast(), None);
            assert_eq!(d.depth(), 1);
        }

        #[test]
        fn a_held_esc_goes_back_one_page_and_no_further() {
            let (mut d, _) = probe(false, false);
            d.keys("enter\nenter");
            assert_eq!(d.depth(), 3);
            d.keys("down esc").wait(3000);
            assert_eq!(d.depth(), 2);
            assert!(!d.quit());
            assert_eq!(d.toast(), None);
        }

        #[test]
        fn four_is_esc_and_five_runs_its_chip() {
            let (mut d, log) = probe(false, false);
            d.keys("enter\n5\n4\n4").wait(100);
            assert_eq!(*log.borrow(), ["Enter", "Soft(5)"]);
            assert!(!d.quit(), "the second 4 was on the first page");
            assert_eq!(d.depth(), 1);
        }

        #[test]
        fn a_red_chip_runs_only_when_held() {
            let (mut d, log) = probe(false, false);
            d.keys("6").wait(100);
            assert!(log.borrow().is_empty());
            assert_eq!(d.toast(), Some("Hold to erase"));
            d.keys("down 6").wait(800);
            assert_eq!(*log.borrow(), [format!("command {ERASE}")]);
        }

        #[test]
        fn while_typing_digits_type() {
            let (mut d, log) = probe(true, false);
            d.keys("5\n4\n8");
            assert_eq!(*log.borrow(), ["Char('5')", "Char('4')", "Char('8')"]);
        }

        #[test]
        fn eight_opens_the_menu_and_fn_h_help_and_esc_steps_back() {
            let (mut d, log) = probe(false, false);
            let keys = |log: &Log| -> Vec<String> {
                log.borrow()
                    .iter()
                    .filter(|l| *l != "covered")
                    .cloned()
                    .collect()
            };
            d.keys("8\n5");
            assert!(keys(&log).is_empty(), "5 is the menu's now");
            d.keys("8\n5");
            assert_eq!(keys(&log), ["Soft(5)"], "8 closed the menu");
            d.keys("8\nesc\n5");
            assert_eq!(keys(&log).len(), 2, "Esc closed the menu");
            d.keys("help\n8\nesc\n5");
            assert_eq!(keys(&log).len(), 3, "help, then the menu, then back");
            assert!(!d.quit());
        }

        #[test]
        fn a_full_page_opens_the_menu_on_eight_and_a_bare_one_does_not() {
            struct Bare(Log, bool);
            impl Page for Bare {
                fn title(&self) -> &str {
                    "Bare"
                }
                fn draw(&self, _: &mut Ui) {}
                fn bars(&self) -> Bars {
                    if self.1 { Bars::full() } else { Bars::none() }
                }
                fn key(&mut self, key: Key, _: &mut Cx) {
                    self.0.borrow_mut().push(format!("{key:?}"));
                }
            }
            for full in [true, false] {
                let log = Log::default();
                let mut d = Driver::new(Bare(log.clone(), full));
                d.keys("8\nx");
                assert_eq!(log.borrow().is_empty(), full, "full {full}: {log:?}");
                assert!(d.lint().is_empty());
            }
        }

        #[test]
        fn a_raw_page_gets_esc_from_fn_esc_and_goes_back_on_esc() {
            let (mut d, log) = probe(false, true);
            d.keys("fn+esc\n5");
            let esc = gh0st_core::keys::code::ESC;
            // The page sees Fn itself too: it takes every key.
            let got: Vec<String> = log
                .borrow()
                .iter()
                .filter(|l| l.starts_with(&format!("raw {esc} ")) || l.starts_with("raw 6 "))
                .cloned()
                .collect();
            assert_eq!(
                got,
                [format!("raw {esc} fn false"), "raw 6 fn false".into()]
            );
            d.listen().shell_hello(&["5"]);
            d.keys("esc");
            assert_eq!(d.heard(), ["close-hint"], "Esc is still the way out");
        }

        #[test]
        fn a_raw_page_gets_the_esc_release_after_a_tapped_fn() {
            let (mut d, log) = probe(false, true);
            // A tapped Fn comes up just after the key it changed.
            d.keys("down fn\ndown esc\nup fn\nup esc");
            let esc = gh0st_core::keys::code::ESC;
            let got: Vec<String> = log
                .borrow()
                .iter()
                .filter(|l| l.starts_with(&format!("raw {esc} ")) || **l == format!("raw up {esc}"))
                .cloned()
                .collect();
            assert_eq!(
                got,
                [format!("raw {esc} fn false"), format!("raw up {esc}")]
            );
        }

        #[test]
        fn a_page_hears_once_when_help_or_the_menu_covers_it() {
            let covered = |log: &Log| log.borrow().iter().filter(|l| *l == "covered").count();
            let (mut d, log) = probe(false, true);
            d.keys("help");
            assert_eq!(covered(&log), 1);
            d.keys("x\nhelp");
            assert_eq!(covered(&log), 1, "keys over Help, then Help closes");
            d.keys("help");
            assert_eq!(covered(&log), 2, "a second time is told again");
            let (mut d, log) = probe(false, false);
            d.keys("8");
            assert_eq!(covered(&log), 1);
        }

        #[test]
        fn no_deadline_outlives_a_held_chip() {
            let (mut d, _) = probe(false, false);
            d.keys("down 6").wait(200).keys("up 6");
            d.wait(3000);
            assert_eq!(d.idle_wakes(5000), 0);
        }

        /// Asks on Enter: text on 5, a held erase on 6.
        struct Asker {
            log: Log,
        }

        impl Page for Asker {
            fn title(&self) -> &str {
                "Asker"
            }
            fn draw(&self, _: &mut Ui) {}
            fn bars(&self) -> Bars {
                Bars::top()
                    .chip(5, Chip::new("pencil", "Name"))
                    .chip(6, Chip::new("trash-2", "Erase").danger())
                    .chip(7, Chip::new("pencil", "Text"))
            }
            fn key(&mut self, key: Key, cx: &mut Cx) {
                match key {
                    Key::Soft(5) => cx.ask(1, Dialog::password("Join").yes("join")),
                    Key::Soft(6) => {
                        cx.ask(2, Dialog::confirm("Erase?", "Gone.").yes("erase").hold())
                    }
                    Key::Soft(7) => cx.ask(3, Dialog::text("Text", "name").yes("save")),
                    _ => {}
                }
            }
            fn answer(&mut self, id: u32, a: Answer, _: &mut Cx) {
                self.log.borrow_mut().push(format!("{id} {a:?}"));
            }
        }

        fn asker() -> (Driver, Log) {
            let log = Log::default();
            (Driver::new(Asker { log: log.clone() }), log)
        }

        #[test]
        fn a_dialog_takes_the_keys_until_enter_or_esc() {
            let (mut d, log) = asker();
            d.keys("5\ntype hunter2\nbackspace\n8\nenter");
            assert_eq!(*log.borrow(), ["1 Yes(\"hunter8\")"], "digits type, 8 too");
            d.keys("5\nx\nesc");
            assert_eq!(log.borrow()[1], "1 No");
            assert!(!d.quit());
        }

        #[test]
        fn a_held_dialog_ignores_enter_and_wants_seven_held() {
            let (mut d, log) = asker();
            d.keys("6\nenter\n7").wait(100);
            assert!(log.borrow().is_empty());
            assert_eq!(d.toast(), Some("Hold to erase"));
            d.keys("down 7").wait(800);
            assert_eq!(*log.borrow(), ["2 Yes(\"\")"]);
        }

        #[test]
        fn a_dialog_waits_out_a_pause() {
            let (mut d, log) = asker();
            d.keys("5\ntype abc").pause().resume().keys("enter");
            assert_eq!(*log.borrow(), ["1 Yes(\"abc\")"]);
        }

        #[test]
        fn only_the_current_public_dialog_accepts_a_shell_commit() {
            use crate::runtime::Runtime;
            use gh0st_core::keys::code as keys_code;
            use gh0st_core::link::Link;
            let log = Log::default();
            let config = std::env::temp_dir()
                .join(format!("gh0st-dialog-text-link-{}", std::process::id()))
                .join("config.json");
            let mut rt = Runtime::new(
                Box::new(Asker { log: log.clone() }),
                Some(config),
                (320, 170),
            );
            let (shell, app) = Link::pair().unwrap();
            rt.link = Some(Link::from_fd(app).unwrap());
            let fields = |w: &[&str]| w.iter().map(|s| s.to_string()).collect::<Vec<_>>();
            let read_focus = || -> Vec<String> {
                loop {
                    let packet = shell.recv().expect("focus message");
                    if packet[0] == "text-focus" {
                        return packet;
                    }
                }
            };
            let key = |rt: &mut Runtime, ch, now| {
                rt.tap(gh0st_core::keys::code_for_char(ch).unwrap(), now);
            };
            rt.off_device();
            rt.hello(&fields(&["hello", "5", "keys", "text-input-v1"]));
            rt.start(0);
            key(&mut rt, '7', 10);
            rt.sync_text_focus();
            assert_eq!(read_focus(), ["text-focus", "1"]);
            rt.link_text_commit(&fields(&["text-commit", "1", "你好"]));
            rt.tap(keys_code::ENTER, 20);
            assert_eq!(*log.borrow(), ["3 Yes(\"你好\")"]);

            key(&mut rt, '7', 30);
            rt.sync_text_focus();
            assert_eq!(read_focus(), ["text-focus", "2"]);
            rt.link_text_commit(&fields(&["text-commit", "1", "旧输入"]));
            for ch in "new".chars() {
                key(&mut rt, ch, 40);
            }
            rt.tap(keys_code::ENTER, 50);
            assert_eq!(log.borrow()[1], "3 Yes(\"new\")");

            key(&mut rt, '5', 60);
            rt.sync_text_focus();
            assert_eq!(read_focus(), ["text-focus", "0"]);
            rt.link_text_commit(&fields(&["text-commit", "2", "泄漏"]));
            for ch in "direct".chars() {
                key(&mut rt, ch, 70);
            }
            rt.tap(keys_code::ENTER, 80);
            assert_eq!(log.borrow()[2], "1 Yes(\"direct\")");
        }
    }

    #[test]
    fn a_reader_that_never_reads_holds_at_most_out_max() {
        let mut fds = [0; 2];
        // SAFETY: pipe fills a two-int array.
        assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
        // SAFETY: fcntl on a fresh fd we own.
        unsafe { libc::fcntl(fds[1], libc::F_SETFL, libc::O_NONBLOCK) };
        let mut w = WatchEntry {
            id: 1,
            owner: 0,
            fd: fds[1],
            out: Vec::new(),
            reads: true,
            priority: false,
        };
        let chunk = vec![b'x'; 64 * 1024];
        for _ in 0..64 {
            queue(&mut w, &chunk);
        }
        assert!(w.out.len() <= OUT_MAX, "{} queued", w.out.len());
        // SAFETY: both ends are ours.
        unsafe {
            libc::close(fds[0]);
            libc::close(fds[1]);
        }
    }
}
