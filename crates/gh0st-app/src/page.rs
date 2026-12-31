//! Pages and what they can ask of the system.

use crate::bars::Bars;
use crate::command::{Commands, Step};
use crate::dialog::{Answer, Dialog};
use crate::key::Key;
use crate::ui::Ui;
use gh0st_core::config::{self, Config};
use gh0st_core::keys::Key as RawKey;
use gh0st_core::notify;
use gh0st_ui::Theme;
use gh0st_ui::theme::Tone;
use std::os::fd::RawFd;
use std::path::{Path, PathBuf};

/// One screen of an app. An app is a stack of pages: the first one is the
/// app, [`Cx::push`] opens another on top, and Esc closes the top one. When
/// the last page closes, the app exits.
///
/// Only [`title`](Page::title) and [`draw`](Page::draw) are required. After
/// every event the SDK calls `draw`, and only the rows that changed go to
/// the panel, so a page never schedules its own redraws.
pub trait Page {
    /// The page's name in the top bar.
    fn title(&self) -> &str;

    /// The page's icon in the top bar, a Lucide name. Empty takes the first
    /// page's, then the gh0st mark.
    fn icon(&self) -> &str {
        ""
    }

    /// What follows the title, muted: a step, a file. `None` shows the
    /// app's name on a page above the first.
    fn context(&self) -> Option<&str> {
        None
    }

    /// A few sentences Help shows first, under "About": what the app does
    /// that the user should know, such as where its data comes from.
    fn about(&self) -> &str {
        ""
    }

    /// One word of the app's own in the top bar, in a tone: `("REC",
    /// Tone::Critical)` while recording.
    fn status(&self) -> Option<(&str, Tone)> {
        None
    }

    /// Sessions, numbered in the top bar: how many, and which is in front.
    /// None by default.
    fn tabs(&self) -> (usize, usize) {
        (0, 0)
    }

    /// Draws the page into the area its bars leave.
    fn draw(&self, ui: &mut Ui);

    /// Facts about what the page has selected, as label and value pairs: a
    /// file's size and date. The SDK shows them under the page only where
    /// the screen has room to spare (a 320x240 screen, a TV window), never
    /// on the CardputerZero's own panel, so keep anything the user needs
    /// in the page itself. Asked before each frame.
    fn detail(&self) -> Vec<(&str, String)> {
        Vec::new()
    }

    /// The OS bars this page shows: the top bar and the action bar, with the
    /// menu on 8.
    fn bars(&self) -> Bars {
        Bars::top()
    }

    /// True while keys should make no sound: a page that records sound, as
    /// a camera does in video mode. A raw-key page is always quiet. What
    /// the page asks for with [`Cx::sound`] still plays.
    fn quiet(&self) -> bool {
        false
    }

    /// A key press. Esc and 4 don't come here: see [`back`](Page::back).
    fn key(&mut self, key: Key, cx: &mut Cx) {
        let _ = (key, cx);
    }

    /// A key this page got in [`key`](Page::key) was let go, for a page
    /// that tells a tap from a hold: a pointer that glides while an arrow
    /// is down. It doesn't come when Help, the menu or a dialog took over
    /// meanwhile, or the app was paused: end a hold in
    /// [`covered`](Page::covered) and [`front`](Page::front) too. Nothing
    /// is drawn unless the page calls [`Cx::redraw`].
    fn key_up(&mut self, key: Key, cx: &mut Cx) {
        let _ = (key, cx);
    }

    /// Esc, or 4, was pressed: go back one step. Return false to stay, for
    /// example after leaving a mode. The default closes the page. The
    /// first page stays: Esc held 3 s is how the shell closes an app.
    fn back(&mut self, cx: &mut Cx) -> bool {
        let _ = cx;
        true
    }

    /// Esc has a step to take here that keeps the page: a folder to go
    /// up, a view to leave, a search to clear. The top bar then leads with
    /// a back arrow that a click or a tap presses as Esc, so a finger or
    /// a two-button mouse can go back. A page over the first one always
    /// shows it. Say what [`back`](Page::back) would do: true where it
    /// would return false.
    fn can_back(&self) -> bool {
        false
    }

    /// Esc on the page over this one has somewhere to go: the bar there
    /// leads with the back arrow. False from a page that is never seen
    /// and sends Esc nowhere, as [`Steps`](crate::Steps) under its first
    /// step.
    fn back_over(&self) -> bool {
        true
    }

    /// On the first page, an Esc tapped, let go before the shell's strip
    /// shows, opens the app menu. Held, it is the shell's. For a page with
    /// no other way to the menu, as the terminal while typing.
    fn esc_menu(&self) -> bool {
        false
    }

    /// True while the page takes text. Letters and digits then type instead
    /// of moving the selection or running chips, and the action bar shows
    /// the page's [`hints`](Bars::hints).
    fn typing(&self) -> bool {
        false
    }

    /// A dialog from [`Cx::ask`] closed: Yes with its field's text, or No.
    fn answer(&mut self, id: u32, answer: Answer, cx: &mut Cx) {
        let _ = (id, answer, cx);
    }

    /// The page has opened. Start jobs and timers here.
    fn start(&mut self, cx: &mut Cx) {
        let _ = cx;
    }

    /// The page is on top again: the page above it closed. Help, the
    /// menu, a dialog or the busy card closing is not this: those end
    /// without a call. The default calls [`resume`](Page::resume), so a
    /// page written before SDK v1 still hears it.
    fn uncovered(&mut self, cx: &mut Cx) {
        #[allow(deprecated)]
        self.resume(cx);
    }

    /// The old name of [`uncovered`](Page::uncovered). The SDK calls it
    /// only through `uncovered`'s default, so a page that overrides
    /// `uncovered` never hears it. Kept until SDK v2.
    #[deprecated(note = "override `uncovered` instead")]
    fn resume(&mut self, cx: &mut Cx) {
        let _ = cx;
    }

    /// Files to open: the ones the app was started with, right after
    /// [`start`](Page::start), and each one the shell hands over later
    /// while the app runs (another app opened it here). The page on top
    /// hears it.
    fn opened(&mut self, paths: &[PathBuf], cx: &mut Cx) {
        let _ = (paths, cx);
    }

    /// A chip of a notice this app posted ([`Cx::post_with`]) was picked
    /// in the notifications, or Enter ran its default action. The app may
    /// be behind another; it isn't brought to the front for a chip.
    fn notice_action(&mut self, tag: &str, action: &str, cx: &mut Cx) {
        let _ = (tag, action, cx);
    }

    /// A network link or address came or went: a cable out, Wi-Fi joined,
    /// an address renewed. Read again what the page shows of the network.
    /// The top bar follows by itself. Every page hears it.
    fn network_changed(&mut self, cx: &mut Cx) {
        let _ = cx;
    }

    /// Memory is short: `level` is 50 low, 100 medium, 255 critical, as
    /// the portal's MemoryMonitor says it. Drop what can be built again:
    /// caches, thumbnails, decoded pictures. Every page on the stack hears
    /// it, the one on top first, in front or not.
    fn low_memory(&mut self, level: u8, cx: &mut Cx) {
        let _ = (level, cx);
    }

    /// The device locked (true) or unlocked. Every page on the stack hears
    /// it, in front or behind: an app that shows something past the panel,
    /// as the Desktop's TV, hides it here. Needs a shell on link version 3.
    fn locked(&mut self, locked: bool, cx: &mut Cx) {
        let _ = (locked, cx);
    }

    // Gh0st's own apps only, outside SDK v1's promise (docs/sdk.md, Versions).
    #[doc(hidden)]
    /// The shell refused [`Cx::unlock_device`]: a wrong password, or too
    /// many tries. `wait_ms` is how long before another try counts.
    fn unlock_refused(&mut self, wait_ms: u64, cx: &mut Cx) {
        let _ = (wait_ms, cx);
    }

    /// The answer to [`Cx::pick`]: the paths picked, or None when the user
    /// gave up or no chooser was there.
    fn picked(&mut self, pick: Pick, paths: Option<Vec<PathBuf>>, cx: &mut Cx) {
        let _ = (pick, paths, cx);
    }

    /// A timer from [`Cx::after`] or [`Cx::every`] fired.
    fn timer(&mut self, timer: Timer, cx: &mut Cx) {
        let _ = (timer, cx);
    }

    /// A job from [`Cx::spawn`] printed a line or ended.
    fn job(&mut self, job: Job, event: JobEvent, cx: &mut Cx) {
        let _ = (job, event, cx);
    }

    /// The page is closing, or the app is quitting (Esc held, SIGTERM). Save
    /// state here. Its timers and jobs stop after this.
    fn stop(&mut self, cx: &mut Cx) {
        let _ = cx;
    }

    /// An fd from [`Cx::watch`] is readable, or its other end closed. Read
    /// it until it would block. Nothing is drawn unless the page calls
    /// [`Cx::redraw`].
    fn ready(&mut self, watch: Watch, cx: &mut Cx) {
        let _ = (watch, cx);
    }

    /// A child from [`Cx::adopt`] ended. `code` is None when a signal ended
    /// it. Nothing is drawn unless the page calls [`Cx::redraw`].
    fn exited(&mut self, pid: i32, code: Option<i32>, cx: &mut Cx) {
        let _ = (pid, code, cx);
    }

    /// True to take the keyboard raw, as a terminal does: every press,
    /// repeat and release comes to [`raw`](Page::raw) with its modifiers,
    /// Esc included, and every key but Esc repeats. [`key`](Page::key) and
    /// [`back`](Page::back) are not called.
    fn raw_keys(&self) -> bool {
        false
    }

    /// A raw key event, when [`raw_keys`](Page::raw_keys) is true. Nothing
    /// is drawn unless the page calls [`Cx::redraw`].
    fn raw(&mut self, key: &RawKey, cx: &mut Cx) {
        let _ = (key, cx);
    }

    /// What the user can do on this page. The app menu (Fn+Esc), the Keys
    /// screen, command hints and the keys themselves all come from this
    /// list, so they never disagree. Asked again on every key and every
    /// time the menu changes. See "Commands" in the guide.
    fn commands(&self, c: &mut Commands) {
        let _ = c;
    }

    /// A command ran, by its key or its menu row. An action's menu has
    /// closed by now; a toggle's or a choice's stays open and shows the new
    /// value.
    fn command(&mut self, id: u32, step: Step, cx: &mut Cx) {
        let _ = (id, step, cx);
    }

    /// Help, the menu, a dialog or the busy card has come over the page.
    /// Keys go there until it closes, releases too, so a page that passes
    /// held keys on (a terminal, a remote keyboard) lets go of them here.
    fn covered(&mut self, cx: &mut Cx) {
        let _ = cx;
    }

    /// The app came to the front (true) or went behind another (false).
    /// Every open page hears it. An app not allowed to run in the
    /// background is stopped right after, so let go of a device or finish a
    /// file here.
    fn front(&mut self, front: bool, cx: &mut Cx) {
        let _ = (front, cx);
    }

    // Gh0st's own apps only, outside SDK v1's promise (docs/sdk.md, Versions).
    #[doc(hidden)]
    /// Where the page's keys hold the system's cursor, in screen pixels, or
    /// None. It shows there, over the page, and a mouse moves the same one:
    /// each move comes to [`pointer`](Page::pointer) as a
    /// [`Move`](crate::PointerKind::Move), button down or not, so the page
    /// can say the new place here.
    fn cursor(&self) -> Option<(i32, i32)> {
        None
    }

    /// A pointer pressed, let go or scrolled over the page. Return true
    /// to take it. Otherwise the SDK acts as the keys would: a press on a
    /// list's row selects it and the release opens it (Enter), a chip
    /// runs as its key, a command runs, and the wheel moves as Up and
    /// Down. Mark what the page draws itself with
    /// [`Ui::hit`](crate::Ui::hit). A press the page holds ends in a
    /// release or in [`PointerKind::Cancel`](crate::PointerKind::Cancel):
    /// the mouse went, the app was paused, or the menu, Help or a dialog
    /// came over the page. Stop a drag's timer on either.
    fn pointer(&mut self, e: &crate::hit::Pointer, cx: &mut Cx) -> bool {
        let _ = (e, cx);
        false
    }

    /// The least time between two frames, in ms. A page that changes faster
    /// than the panel can show (a terminal under a flood of output) sets it
    /// near the panel's refresh, and the SDK draws the latest state at most
    /// that often.
    fn frame_ms(&self) -> u64 {
        0
    }
}

/// What [`Cx::post_with`] adds to a notice. Build it with
/// `..Post::default()`: SDK v1 may add fields.
#[derive(Clone, Debug, Default)]
pub struct Post {
    /// `(id, label)`: lowercase ids, short labels. At most three show.
    pub actions: Vec<(&'static str, &'static str)>,
    /// The action Enter runs.
    pub default: Option<&'static str>,
    /// A file Enter opens in its app.
    pub file: Option<PathBuf>,
    /// A number on the app's tile, such as how many updates wait. 0 shows
    /// none.
    pub count: u32,
    /// How the notice reads: Info unless it says otherwise.
    pub tone: Tone,
    /// Another app Enter opens, by its desktop file stem or its program.
    /// None opens this one.
    pub open: Option<String>,
}

/// The SDK's tone as the notice file says it.
pub(crate) fn notice_tone(t: Tone) -> notify::Tone {
    match t {
        Tone::Info => notify::Tone::Info,
        Tone::Ok => notify::Tone::Ok,
        Tone::Warning => notify::Tone::Warning,
        Tone::Critical => notify::Tone::Critical,
        _ => notify::Tone::Info,
    }
}

/// A question from [`Cx::pick`], to match its answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pick(pub(crate) u64);

/// An app that opens a file, from [`Cx::handlers`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Handler {
    /// Its desktop file stem, for [`Cx::open_with`].
    pub id: String,
    pub name: String,
    /// Its symbol, or a plain app symbol when it draws its own picture.
    pub icon: &'static str,
    /// Enter opens the file with this one.
    pub default: bool,
}

/// An fd watched by [`Cx::watch`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Watch(pub(crate) u64);

/// A timer started by [`Cx::after`] or [`Cx::every`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Timer(pub(crate) u64);

/// A child process started by [`Cx::spawn`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Job(pub(crate) u64);

/// What a job did.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum JobEvent {
    /// One line of its output, without the newline.
    Line(String),
    /// It ended with this exit code. `None`: it couldn't start, or a signal
    /// ended it.
    Done(Option<i32>),
}

pub(crate) enum Request {
    /// A choice's full list: id, title, options, the one set.
    Choose(u32, String, Vec<String>, Option<usize>),
    /// Work keys wait for, and what to call it; `None` when it ends.
    Busy(Option<String>),
    Push(Box<dyn Page>),
    Back,
    Done,
    Quit,
    Toast(String, Tone),
    Timer {
        id: u64,
        ms: u64,
        every: bool,
    },
    Cancel(u64),
    Spawn {
        id: u64,
        argv: Vec<String>,
        input: Option<Vec<u8>>,
    },
    NetTool {
        id: u64,
        req: gh0st_core::nettools::Request,
    },
    Watch {
        id: u64,
        fd: RawFd,
        priority: bool,
    },
    Unwatch(u64),
    HoldReads(u64, bool),
    Write {
        id: u64,
        bytes: Vec<u8>,
    },
    Adopt(i32),
    Redraw,
    Links,
    Notify(String),
    KeepAwake(bool),
    InUse(bool),
    TakesMouse(bool),
    TakesMediaKeys(bool),
    LockDevice,
    UnlockDevice(Vec<u8>),
    Open(String),
    /// Step back to the app that opened this one, running on behind.
    Leave,
    /// Ask the portal for a file.
    Pick {
        token: u64,
        spec: crate::portal::PickSpec,
    },
    /// Ask the portal to open an address.
    OpenUri {
        token: u64,
        uri: String,
    },
    /// Open a file in `app`, or in the app its type opens with.
    OpenFile {
        app: Option<String>,
        path: PathBuf,
    },
    Sound(gh0st_core::sound::Sound),
    ShowKeys,
    Ask(u32, Dialog),
}

/// The app's settings in the shared device config,
/// `~/.config/cardputerzero/config.json`. Stock apps read that file too, so
/// keys the SDK doesn't know stay as they are. An app's own keys should
/// start with its name and a dot.
pub struct Settings {
    config: Config,
}

impl Settings {
    /// Reads the file again, for changes other programs made meanwhile.
    pub(crate) fn reload(&mut self) {
        self.config = Config::load(self.config.path());
    }

    pub(crate) fn load(path: &std::path::Path) -> Settings {
        Settings {
            config: Config::load(path),
        }
    }

    /// The whole file, for the typed readers of the OS's own keys, as our
    /// own apps use them. Outside SDK v1's promise: it may change in any
    /// release. Read your keys with the getters below.
    #[doc(hidden)]
    pub fn config(&self) -> &Config {
        &self.config
    }

    pub fn get_str(&self, key: &str) -> Option<&str> {
        self.config.get_str(key)
    }

    pub fn get_int(&self, key: &str) -> Option<i64> {
        self.config.get_int(key)
    }

    pub fn get_bool(&self, key: &str) -> Option<bool> {
        self.config.get_bool(key)
    }

    pub fn set_str(&mut self, key: &str, v: &str) {
        self.update(|c| c.set_str(key, v));
    }

    pub fn set_int(&mut self, key: &str, v: i64) {
        self.update(|c| c.set_int(key, v));
    }

    pub fn set_bool(&mut self, key: &str, v: bool) {
        self.update(|c| c.set_bool(key, v));
    }

    pub fn remove(&mut self, key: &str) {
        self.update(|c| c.remove(key));
    }

    /// Re-reads the file before each write, so a change the shell or a
    /// stock app made meanwhile survives.
    fn update(&mut self, f: impl FnOnce(&mut Config)) {
        let path = self.config.path().to_path_buf();
        match Config::update(&path, f) {
            Ok(fresh) => self.config = fresh,
            Err(e) => eprintln!("gh0st app: saving {}: {e}", path.display()),
        }
    }
}

pub(crate) struct Shared {
    pub theme: Theme,
    pub settings: Settings,
    pub requests: Vec<Request>,
    pub next_id: u64,
    pub app_id: String,
    /// The shell has paused the app: something else is in front.
    pub paused: bool,
    /// The page gave the screen away for now: no frames until it takes it
    /// back. See [`Cx::hold_screen`].
    pub held: bool,
    /// The page that just closed called [`Cx::done`]: its parent hears it
    /// in [`Page::uncovered`], as [`Steps`](crate::Steps) does.
    pub done: bool,
    /// False for an app the user can't close (first-boot setup): no close
    /// strip asked of the shell, no Close app, and its last page stays. SIGTERM and
    /// [`Cx::quit`] still end it.
    pub closable: bool,
    /// A dialog is open, waiting for its answer.
    pub asking: bool,
    /// Where notices go: the user's folder, or a test's own.
    pub notices: PathBuf,
    /// The shared clipboard.
    pub clip: crate::clipboard::Clip,
    /// Whose recent list: the home folder, or a test's own.
    pub home: PathBuf,
    /// The loop's time at this call, and whether its minutes are the test
    /// driver's own: for [`Cx::to_next_minute`].
    pub now: u64,
    pub own_minutes: bool,
    /// Root's Network tools socket, or a fake one under a test.
    pub net_tools: PathBuf,
}

impl Shared {
    pub fn new(theme: Theme, config_path: Option<PathBuf>) -> Shared {
        let path = config_path.unwrap_or_else(config::default_path);
        Shared {
            theme,
            settings: Settings::load(&path),
            requests: Vec::new(),
            next_id: 1,
            app_id: app_id(),
            paused: false,
            held: false,
            done: false,
            closable: true,
            asking: false,
            notices: notify::user_dir(),
            clip: crate::clipboard::Clip::default(),
            home: std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/tmp")),
            now: 0,
            own_minutes: false,
            net_tools: std::env::var_os("GH0ST_NETTOOLS")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(gh0st_core::nettools::SOCKET)),
        }
    }

    fn id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }
}

/// The app's id: `$GH0ST_APP_ID` if set, else the program's file name. The
/// shell doesn't set it: the id names `data_dir`, so a new one would move
/// every app's files.
fn app_id() -> String {
    std::env::var("GH0ST_APP_ID")
        .ok()
        .unwrap_or_else(|| program().unwrap_or_else(|| "app".into()))
}

/// The program's file name, as a desktop file's `Exec` names it.
fn program() -> Option<String> {
    std::env::args().next().and_then(|a| {
        std::path::Path::new(&a)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
    })
}

/// What a page can ask of the system. Every call takes effect after the
/// callback returns.
pub struct Cx<'a> {
    pub(crate) s: &'a mut Shared,
}

impl Cx<'_> {
    /// Opens `page` on top of this one.
    pub fn push(&mut self, page: impl Page + 'static) {
        self.s.requests.push(Request::Push(Box::new(page)));
    }

    /// Closes this page, as Esc does.
    pub fn back(&mut self) {
        self.s.requests.push(Request::Back);
    }

    /// Closes this page because its job is done. In [`Steps`](crate::Steps)
    /// that goes to the next step, where Esc and [`back`](Cx::back) go to
    /// the one before; anywhere else it is the same as `back`.
    pub fn done(&mut self) {
        self.s.requests.push(Request::Done);
    }

    /// Closes every page and exits.
    pub fn quit(&mut self) {
        self.s.requests.push(Request::Quit);
    }

    /// A short message that floats above the action bar for two seconds,
    /// longer where it wraps. Past six lines it is cut.
    pub fn toast(&mut self, text: &str) {
        self.toast_tone(Tone::Info, text);
    }

    /// A toast in a tone: Ok for done, Warning for take care, Critical for
    /// an error.
    pub fn toast_tone(&mut self, tone: Tone, text: &str) {
        self.s.requests.push(Request::Toast(text.to_string(), tone));
    }

    /// Work the user waits for: a root helper, a radio. After a moment the
    /// page dims under a card with `text` and a moving bar, and keys wait.
    /// Esc hides the card; the work goes on. Call [`Cx::idle`] when it ends,
    /// then say how it went with a toast. A change that is done sooner never
    /// shows the card.
    pub fn busy(&mut self, text: &str) {
        self.s.requests.push(Request::Busy(Some(text.to_string())));
    }

    /// The work [`Cx::busy`] named has ended.
    pub fn idle(&mut self) {
        self.s.requests.push(Request::Busy(None));
    }

    /// Opens a dialog over the page. It takes every key until Enter, Esc or
    /// its held chip closes it, then [`Page::answer`] hears `id` and how.
    pub fn ask(&mut self, id: u32, dialog: Dialog) {
        self.s.requests.push(Request::Ask(id, dialog));
    }

    /// Opens the full list of a choice over the page, titled `title`, with
    /// `current` checked: what Enter on a `‹ value ›` row does. A pick comes
    /// to [`Page::command`] as `id` with [`Step::Nth`](crate::Step::Nth),
    /// counted from 0; Esc changes nothing.
    pub fn choose(&mut self, id: u32, title: &str, options: &[&str], current: Option<usize>) {
        self.s.requests.push(Request::Choose(
            id,
            title.into(),
            options.iter().map(|o| o.to_string()).collect(),
            current,
        ));
    }

    /// A dialog is open, or asked for: a second [`ask`](Cx::ask) now would
    /// replace it. Hold a question that can wait until [`Page::answer`].
    pub fn asking(&self) -> bool {
        self.s.asking
            || self
                .s
                .requests
                .iter()
                .any(|r| matches!(r, Request::Ask(..)))
    }

    /// Milliseconds until the clock's next minute: the wall clock's on a
    /// device, the test driver's own in tests. For a page that shows the
    /// time: [`after`](Cx::after) this, and again from its timer.
    pub fn to_next_minute(&self) -> u64 {
        if self.s.own_minutes {
            return 60_000 - self.s.now % 60_000;
        }
        let (_, at) = gh0st_core::rt::clock_text(true);
        at.saturating_sub(gh0st_core::rt::now_ms()).max(1)
    }

    /// Fires [`Page::timer`] once, `ms` from now.
    pub fn after(&mut self, ms: u64) -> Timer {
        let id = self.s.id();
        self.s.requests.push(Request::Timer {
            id,
            ms,
            every: false,
        });
        Timer(id)
    }

    /// Fires [`Page::timer`] every `ms` until cancelled. Every timer wakes
    /// the CPU: keep them for things on screen, and stop them when idle.
    pub fn every(&mut self, ms: u64) -> Timer {
        let id = self.s.id();
        self.s.requests.push(Request::Timer {
            id,
            ms: ms.max(1),
            every: true,
        });
        Timer(id)
    }

    pub fn cancel(&mut self, timer: Timer) {
        self.s.requests.push(Request::Cancel(timer.0));
    }

    /// Runs a program without a shell. Its output, stdout and stderr
    /// together, comes to [`Page::job`] a line at a time, then its exit code.
    /// It runs inside the app's own event loop, so the app never blocks on
    /// it. The C locale keeps tool output in a shape parsers expect.
    pub fn spawn(&mut self, argv: &[&str]) -> Job {
        self.spawn_inner(argv, None)
    }

    /// As [`spawn`](Cx::spawn), with `input` written to its stdin. Pass a
    /// password this way, never in `argv`, where any user can read it.
    /// The SDK zeroes its copy once written.
    pub fn spawn_with_input(&mut self, argv: &[&str], input: &[u8]) -> Job {
        self.spawn_inner(argv, Some(input.to_vec()))
    }

    fn spawn_inner(&mut self, argv: &[&str], input: Option<Vec<u8>>) -> Job {
        let id = self.s.id();
        self.s.requests.push(Request::Spawn {
            id,
            argv: argv.iter().map(|a| a.to_string()).collect(),
            input,
        });
        Job(id)
    }

    /// Runs a Network tool (`docs/kali.md`): a tool on Kali's list, in
    /// Kali, holding `CAP_NET_RAW` and `CAP_NET_ADMIN` and nothing else.
    /// The app must ask for it (`X-Gh0st-Permissions=nettools`) and the
    /// user grant it in Settings > Apps. Lines and the exit code come to
    /// [`Page::job`] as for [`spawn`](Cx::spawn).
    ///
    /// The SDK asks for the password when the helper wants it, and asks
    /// again after a wrong one. A refusal is one line saying why, then
    /// an exit code from 210 to 215: 210 the password (wrong, too many
    /// tries, or cancelled), 211 no grant, 212 not on the list, 213 no
    /// Kali, 214 the interface is in use, 215 anything else.
    ///
    /// The tool runs in [`net_tool_folder`](Cx::net_tool_folder): its
    /// captures land there.
    pub fn net_tool(&mut self, argv: &[&str]) -> Job {
        self.net_tool_inner(None, false, argv)
    }

    /// As [`net_tool`](Cx::net_tool), with Wi-Fi interface `iface` made
    /// ready first: NetworkManager lets go of it, its radio is unblocked,
    /// and with `monitor` it is put in monitor mode. All of that is put
    /// back when the tool ends. An interface carrying a connection, or the
    /// hotspot, is refused: use a USB adapter.
    pub fn net_tool_on(&mut self, iface: &str, monitor: bool, argv: &[&str]) -> Job {
        self.net_tool_inner(Some(iface), monitor, argv)
    }

    fn net_tool_inner(&mut self, iface: Option<&str>, monitor: bool, argv: &[&str]) -> Job {
        let id = self.s.id();
        self.s.requests.push(Request::NetTool {
            id,
            req: gh0st_core::nettools::Request {
                password: Vec::new(),
                iface: iface.map(String::from),
                monitor,
                argv: argv.iter().map(|a| a.to_string()).collect(),
            },
        });
        Job(id)
    }

    /// Where a Network tool runs and writes,
    /// `~/.local/share/net-tools/<stem>`, named by the app's desktop file
    /// as the helper names it. The helper makes it on the first run.
    pub fn net_tool_folder(&self) -> PathBuf {
        let stem = std::fs::read_to_string("/proc/self/cgroup")
            .ok()
            .and_then(|b| gh0st_core::ident::app_of_cgroup(&b))
            .unwrap_or_else(|| self.s.app_id.clone());
        self.s.home.join(gh0st_core::nettools::DATA).join(stem)
    }

    /// Joins `fd` to the app's event loop: [`Page::ready`] runs when it is
    /// readable. The page keeps owning the fd and closes it after
    /// [`unwatch`](Cx::unwatch). Make it non-blocking.
    pub fn watch(&mut self, fd: RawFd) -> Watch {
        let id = self.s.id();
        self.s.requests.push(Request::Watch {
            id,
            fd,
            priority: false,
        });
        Watch(id)
    }

    /// Like [`watch`](Cx::watch), but [`Page::ready`] runs on priority
    /// data only (POLLPRI). Watch an open `/proc/self/mountinfo` this way
    /// to hear mounts come and go: it always reads as readable, so
    /// `watch` would wake the page on every turn.
    pub fn watch_priority(&mut self, fd: RawFd) -> Watch {
        let id = self.s.id();
        self.s.requests.push(Request::Watch {
            id,
            fd,
            priority: true,
        });
        Watch(id)
    }

    pub fn unwatch(&mut self, watch: Watch) {
        self.s.requests.push(Request::Unwatch(watch.0));
    }

    /// True stops [`Page::ready`] for `watch` until false: what comes waits
    /// in the fd, and its writer blocks once that is full. Queued writes
    /// still go out.
    pub fn hold_reads(&mut self, watch: Watch, hold: bool) {
        self.s.requests.push(Request::HoldReads(watch.0, hold));
    }

    /// Writes to a watched fd without blocking. What doesn't fit now waits
    /// in a queue and goes out when the fd has room, in order. The queue
    /// holds 1 MB; past that, new bytes are dropped.
    pub fn write(&mut self, watch: Watch, bytes: &[u8]) {
        self.s.requests.push(Request::Write {
            id: watch.0,
            bytes: bytes.to_vec(),
        });
    }

    /// Takes a child the page started itself (a terminal's shell): its exit
    /// comes to [`Page::exited`]. The SDK reaps every child, so a page must
    /// never call `waitpid`.
    pub fn adopt(&mut self, pid: i32) {
        self.s.requests.push(Request::Adopt(pid));
    }

    /// Tells the user something even while the app runs behind another:
    /// the shell shows it over whatever is in front then. In front it is
    /// a [`toast`](Cx::toast).
    pub fn notify(&mut self, text: &str) {
        self.s.requests.push(Request::Notify(text.to_string()));
    }

    /// Asks the shell to bring up app `name`: its desktop file stem
    /// (`update`) or its program (`gh0st-update`). This app pauses, and
    /// comes back when that one closes. Without a shell, nothing happens.
    pub fn open(&mut self, name: &str) {
        self.s.requests.push(Request::Open(name.to_string()));
    }

    /// Opens `path` in the app its type opens with. This app pauses and
    /// comes back when that one closes, as with [`open`](Cx::open). The
    /// shell says so if no app opens it.
    pub fn open_file(&mut self, path: &Path) {
        self.s.requests.push(Request::OpenFile {
            app: None,
            path: path.to_path_buf(),
        });
    }

    /// Opens an address through the portal: `http:` and `https:` in the app
    /// that opens web links, `wifi:` (a Wi-Fi QR code's text) in Settings,
    /// which asks the user before it joins. This app pauses and comes back
    /// when that one closes. The user is told if nothing opens it.
    pub fn open_uri(&mut self, uri: &str) {
        let token = self.s.id();
        self.s.requests.push(Request::OpenUri {
            token,
            uri: uri.to_string(),
        });
    }

    /// Asks the user for a file, a name to save to, or a folder, through
    /// the file portal: Files comes up over this app as the chooser. The
    /// answer comes to [`Page::picked`].
    pub fn pick(&mut self, spec: crate::portal::PickSpec) -> Pick {
        let token = self.s.id();
        self.s.requests.push(Request::Pick { token, spec });
        Pick(token)
    }

    /// Steps back without closing: the app that opened this one comes back
    /// (or home), and this app runs on behind, as after Fn+Tab, if it may run
    /// in the background. A player leaving its page while music plays
    /// asks this. Without a shell the app closes instead.
    pub fn leave(&mut self) {
        self.s.requests.push(Request::Leave);
    }

    /// Opens `path` in app `id`, one of [`handlers`](Cx::handlers).
    pub fn open_with(&mut self, id: &str, path: &Path) {
        self.s.requests.push(Request::OpenFile {
            app: Some(id.to_string()),
            path: path.to_path_buf(),
        });
    }

    /// The apps that open `path`, the one Enter would use first. A path
    /// not on the device yet (a file on a server, in an archive) goes by
    /// its name.
    pub fn handlers(&self, path: &Path) -> Vec<Handler> {
        let mime = match gh0st_core::mime::of_path(path) {
            Ok(m) => Some(m),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => path
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(gh0st_core::mime::of_name),
            Err(_) => None,
        };
        let Some(mime) = mime else {
            return Vec::new();
        };
        let apps = gh0st_core::apps::openers(
            &gh0st_core::apps::Dirs::from_env(),
            self.s.settings.config(),
        );
        let list = gh0st_core::handlers::MimeApps::load(&gh0st_core::handlers::list_path());
        gh0st_core::handlers::all_for(&apps, &list, mime)
            .into_iter()
            .enumerate()
            .map(|(i, a)| Handler {
                id: a.id().to_string(),
                name: a.entry.name.clone(),
                icon: a
                    .entry
                    .icon
                    .strip_prefix("gh0st:")
                    .and_then(|n| gh0st_ui::icon::ICON_NAMES.iter().find(|i| **i == n))
                    .copied()
                    .unwrap_or("layout-grid"),
                default: i == 0,
            })
            .collect()
    }

    /// Opens files of `path`'s type with app `id` from now on: the user's
    /// default in `~/.config/mimeapps.list`.
    pub fn always_open_with(&self, path: &Path, id: &str) -> std::io::Result<()> {
        let mime = gh0st_core::mime::of_path(path)?;
        gh0st_core::handlers::set_default(
            &gh0st_core::handlers::list_path(),
            mime,
            &format!("{id}.desktop"),
        )
    }

    /// Posts a notice that stays until the user clears it or this app
    /// replaces it: a toast now, a row in the shell's notifications, a
    /// count on this app's tile. Posting `tag` again replaces it.
    pub fn post(&mut self, tag: &str, title: &str, body: &str) {
        self.post_with(tag, title, body, Post::default());
    }

    /// As [`post`](Cx::post), with what [`Post`] adds: chips the
    /// notifications panel shows (at most three, each `(id, label)`), the
    /// one Enter runs, a file or another app Enter opens, a count for the
    /// tile and a tone. Actions come to [`Page::notice_action`].
    pub fn post_with(&mut self, tag: &str, title: &str, body: &str, extra: Post) {
        let n = notify::Notice {
            app: self.s.app_id.clone(),
            tag: tag.into(),
            title: title.into(),
            body: body.into(),
            time: notify::now_secs(),
            actions: extra
                .actions
                .into_iter()
                .map(|(i, l)| (i.to_string(), l.to_string()))
                .collect(),
            default: extra.default.unwrap_or_default().to_string(),
            file: extra.file,
            count: extra.count,
            tone: notice_tone(extra.tone),
            open: extra.open.unwrap_or_default(),
            ..Default::default()
        };
        if let Err(e) = notify::post(&self.s.notices, &n) {
            eprintln!("gh0st app: notice {tag}: {e}");
        }
    }

    /// Copies `data` (text, as UTF-8 or the bytes as they are) to the
    /// clipboard every app shares. False when it was refused: only the app
    /// in front may copy, about 1 MB at most (a D-Bus message).
    pub fn copy(&mut self, data: &[u8]) -> bool {
        self.s.clip.copy(data)
    }

    /// The text copied last, by this app or another. None when nothing
    /// is, when the lock cleared it, or when this app isn't in front.
    /// Without the session, what this app copied last. Keep no copy of
    /// your own to fall back on: it would bring back what the lock cleared.
    pub fn paste(&mut self) -> Option<Vec<u8>> {
        self.s.clip.paste()
    }

    /// Settings > Privacy lets apps remember what was opened: the recent
    /// list, and history like where a clip stopped.
    pub fn remembers_recent(&self) -> bool {
        self.s
            .settings
            .config()
            .get_bool(config::key::RECENT_REMEMBER)
            != Some(false)
    }

    /// `path` was opened or saved here: it goes to the top of the recent
    /// list every app shares (`recently-used.xbel`), unless Settings >
    /// Privacy turned that off.
    pub fn recent(&mut self, path: &Path) {
        if !self.remembers_recent() {
            return;
        }
        let mime = gh0st_core::mime::of_path(path).unwrap_or("application/octet-stream");
        let exec = format!("{} %u", program().unwrap_or_else(|| self.s.app_id.clone()));
        let _ = gh0st_core::recent::add(&self.s.home, path, mime, &self.s.app_id, &exec);
    }

    /// Files opened lately, by any app, newest first: what is still there.
    pub fn recent_files(&self, n: usize) -> Vec<PathBuf> {
        gh0st_core::recent::list(&self.s.home, n * 2)
            .into_iter()
            .filter(|p| p.exists())
            .take(n)
            .collect()
    }

    /// Takes back notice `tag`, posted by [`post`](Cx::post).
    pub fn unpost(&mut self, tag: &str) {
        let _ = notify::remove(&self.s.notices, &self.s.app_id, tag);
    }

    /// Asks the shell for a system sound, for an event the SDK can't see:
    /// a scan that found nothing ([`Sound::Error`]), a download done
    /// ([`Sound::Notice`]). Moving, choosing and going back already sound.
    /// Only in front, and only while the user has sounds on. A quiet page's
    /// ask plays too: the page knows when a sound would spoil a recording.
    ///
    /// [`Sound::Error`]: gh0st_core::sound::Sound::Error
    /// [`Sound::Notice`]: gh0st_core::sound::Sound::Notice
    pub fn sound(&mut self, s: gh0st_core::sound::Sound) {
        self.s.requests.push(Request::Sound(s));
    }

    /// Keeps the screen on while the app is in front, for a player or a
    /// clock the user watches without typing. False lets it go dark again.
    pub fn keep_awake(&mut self, on: bool) {
        self.s.requests.push(Request::KeepAwake(on));
    }

    // Gh0st's own apps only, outside SDK v1's promise (docs/sdk.md, Versions).
    #[doc(hidden)]
    /// The user is at this app away from the panel, as on the Desktop's
    /// TV: the device doesn't lock while this holds, in front or behind.
    /// The panel may still go dark. The shell honours it for our own apps
    /// only; false lets the lock count start again.
    pub fn in_use(&mut self, on: bool) {
        self.s.requests.push(Request::InUse(on));
    }

    // Gh0st's own apps only, outside SDK v1's promise (docs/sdk.md, Versions).
    #[doc(hidden)]
    /// This app's own session reads every mouse, as the Desktop's sway
    /// does on the TV: the shell reads none and draws no cursor while it
    /// holds. Our own apps only; false gives the mouse back.
    pub fn takes_mouse(&mut self, on: bool) {
        self.s.requests.push(Request::TakesMouse(on));
    }

    // Gh0st's own apps only, outside SDK v1's promise (docs/sdk.md, Versions).
    #[doc(hidden)]
    /// Fn+Q, W and E are this app's while it is in front, as the
    /// Keyboard's for the computer it types into: the shell doesn't send
    /// them to the player. Our own apps only; false gives them back.
    pub fn takes_media_keys(&mut self, on: bool) {
        self.s.requests.push(Request::TakesMediaKeys(on));
    }

    // Gh0st's own apps only, outside SDK v1's promise (docs/sdk.md, Versions).
    #[doc(hidden)]
    /// Locks the device, as a long Tab does: the lock screen asks for the
    /// password, and every linked app hears `lock`. The shell honours it
    /// for our own apps only, as the Desktop's power menu on the TV.
    pub fn lock_device(&mut self) {
        self.s.requests.push(Request::LockDevice);
    }

    // Gh0st's own apps only, outside SDK v1's promise (docs/sdk.md, Versions).
    #[doc(hidden)]
    /// Unlocks the device with `password`, typed somewhere past the panel
    /// (the Desktop's lock screen on the TV). The shell checks it as its
    /// own lock screen does, tries and waits included: right, every app
    /// hears `locked(false)`; wrong, this one hears
    /// [`Page::unlock_refused`]. Our own apps only. The password is wiped
    /// once sent.
    pub fn unlock_device(&mut self, password: Vec<u8>) {
        self.s.requests.push(Request::UnlockDevice(password));
    }

    /// False while the shell has another app, or itself, in front.
    pub fn in_front(&self) -> bool {
        !self.s.paused
    }

    /// Draws again after this callback. Keys, timers and jobs always draw;
    /// [`Page::ready`], [`Page::exited`] and [`Page::raw`] draw only when
    /// asked.
    pub fn redraw(&mut self) {
        self.s.requests.push(Request::Redraw);
    }

    /// The top bar reads network and Bluetooth again, and draws. A finished
    /// job does this anyway; call it when the page changed one itself, as
    /// Settings does over D-Bus.
    pub fn links_changed(&mut self) {
        self.s.requests.push(Request::Links);
    }

    /// Opens Help: every key of this page, as Fn+H does.
    pub fn show_keys(&mut self) {
        self.s.requests.push(Request::ShowKeys);
    }

    /// True stops frames: something else draws on the panel, or a program
    /// is mid-repaint. False takes the screen back and draws it whole, as
    /// the flush rewrites every row that differs from the panel.
    pub fn hold_screen(&mut self, hold: bool) {
        if self.s.held != hold {
            self.s.held = hold;
            if !hold {
                self.s.requests.push(Request::Redraw);
            }
        }
    }

    /// The shared device settings.
    pub fn settings(&mut self) -> &mut Settings {
        &mut self.s.settings
    }

    /// The OS theme: palette, metrics and fonts.
    pub fn theme(&self) -> &Theme {
        &self.s.theme
    }

    /// A directory for the app's own files, `~/.local/share/<app id>`.
    /// Created on first use.
    pub fn data_dir(&self) -> PathBuf {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/tmp"));
        let dir = home.join(".local/share").join(&self.s.app_id);
        let _ = std::fs::create_dir_all(&dir);
        dir
    }
}
