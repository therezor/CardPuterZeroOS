//! Runs a page without a panel or keyboard, for unit tests: keys in, frames
//! out.
//!
//! ```
//! use gh0st_app::prelude::*;
//! use gh0st_app::testing::Driver;
//!
//! struct Count(u32);
//!
//! impl Page for Count {
//!     fn title(&self) -> &str { "Count" }
//!     fn key(&mut self, key: Key, _: &mut Cx) {
//!         if key == Key::Enter { self.0 += 1 }
//!     }
//!     fn draw(&self, ui: &mut Ui) { ui.big(&self.0.to_string()) }
//! }
//!
//! let mut d = Driver::new(Count(0));
//! d.keys("enter\nenter");
//! d.frame();
//! // Esc never closes the app: held 3 s, the shell sends SIGTERM.
//! d.keys("esc");
//! assert!(!d.quit());
//! d.terminate();
//! assert!(d.quit());
//! ```

use crate::page::Page;
use crate::run::Options;
use crate::runtime::Runtime;
use crate::ui::Ui;
use gh0st_core::script::{Script, Step};
use gh0st_ui::{Canvas, Rect, Theme};
use std::path::Path;

/// Draws `f` as a page in `area` of `c`, for a mockup that lays out its
/// own bars around a page's body. What it marks for a pointer is dropped.
pub fn draw<R>(c: &mut Canvas, t: &Theme, area: Rect, f: impl FnOnce(&mut Ui) -> R) -> R {
    let mut hits = crate::hit::HitMap::default();
    let out = f(&mut Ui::new(c, t, &mut hits, area, None));
    c.set_clip(c.bounds());
    out
}

/// A notice the app has up, from [`Driver::notices`]: what
/// [`Cx::post_with`](crate::Cx::post_with) wrote.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Notice {
    pub tag: String,
    pub title: String,
    pub body: String,
    pub tone: crate::Tone,
    pub count: u32,
    /// The app Enter opens; empty for this one.
    pub open: String,
    pub file: Option<std::path::PathBuf>,
    /// `(id, label)`, in order.
    pub actions: Vec<(String, String)>,
    /// The action Enter runs; empty for none.
    pub default: String,
}

pub struct Driver {
    rt: Runtime,
    now: u64,
    /// The shell's end of the app's link, once [`listen`](Driver::listen)ed.
    shell: Option<gh0st_core::link::Link>,
    /// Frames the loop drew in [`wait`](Driver::wait) and
    /// [`idle_wakes`](Driver::idle_wakes).
    drawn: u64,
}

impl Driver {
    /// Starts `page`. Settings go to a fresh file in the temp directory, so a
    /// test never touches the real config.
    pub fn new(page: impl Page + 'static) -> Driver {
        Driver::with(page, Options::default())
    }

    /// As [`new`](Driver::new), with the recent list kept in `home`: two
    /// Drivers given the same one see it as two runs of an app would.
    pub fn in_home(page: impl Page + 'static, home: &std::path::Path) -> Driver {
        Driver::start(page, Options::default(), Some(home.to_path_buf()), None)
    }

    /// As [`new`](Driver::new), on a screen of `w` by `h`.
    pub fn sized(page: impl Page + 'static, w: i32, h: i32) -> Driver {
        Driver::start(page, Options::default(), None, Some((w, h)))
    }

    /// As [`new`](Driver::new), run as [`run_with`](crate::run_with) runs it.
    pub fn with(page: impl Page + 'static, opts: Options) -> Driver {
        Driver::start(page, opts, None, None)
    }

    fn start(
        page: impl Page + 'static,
        opts: Options,
        home: Option<std::path::PathBuf>,
        size: Option<(i32, i32)>,
    ) -> Driver {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let config = std::env::temp_dir().join(format!(
            "gh0st-app-test-{}-{n}/config.json",
            std::process::id()
        ));
        let notices = config.with_file_name("notify");
        let home = home.unwrap_or_else(|| config.with_file_name("home"));
        let mut rt = Runtime::new(
            Box::new(page),
            Some(config),
            size.unwrap_or_else(gh0st_ui::display::sim_size),
        );
        rt.s.notices = notices;
        rt.s.home = home;
        rt.s.closable = opts.closable;
        rt.off_device();
        rt.own_time();
        rt.portal_offline = true;
        rt.s.clip.offline = true;
        rt.start(0);
        Driver {
            rt,
            now: 0,
            shell: None,
            drawn: 0,
        }
    }

    /// Presses keys, one script line each: `down`, `enter`, `esc`, `6`,
    /// `fn+z`, `type hello`, and points as the shell would: `move 10 20`,
    /// `click 10 20`. The format is the one `--sim` reads (`docs/sdk.md`,
    /// Tests).
    pub fn keys(&mut self, script: &str) -> &mut Driver {
        for step in Script::from_text(script).drain_all() {
            match step {
                Step::Key(code, value) => {
                    self.now += 30;
                    self.rt.raw_key(code, value, self.now);
                    self.rt.tick(self.now);
                }
                Step::Pointer(e) => self.mouse(e),
            }
        }
        self
    }

    /// The pointer moved to `(x, y)`, as the shell tells it: with the
    /// button down (from [`press`](Driver::press) or a `press` line) the
    /// page hears a drag; otherwise nothing.
    pub fn move_to(&mut self, x: i32, y: i32) -> &mut Driver {
        self.mouse(gh0st_core::pointer::Event {
            kind: gh0st_core::pointer::Kind::Move,
            x,
            y,
            cursor: true,
        });
        self
    }

    fn mouse(&mut self, e: gh0st_core::pointer::Event) {
        // A press lands on what is on screen: the latest frame. A move
        // finds no spot, so it draws nothing the loop wouldn't.
        if e.kind != gh0st_core::pointer::Kind::Move {
            self.rt.render();
        }
        self.now += 30;
        self.rt.shell_pointer(e, self.now);
        self.rt.tick(self.now);
    }

    /// A pointer pressed and let go at `(x, y)`, on the frame drawn last.
    pub fn click(&mut self, x: i32, y: i32) -> &mut Driver {
        self.press(x, y).release(x, y)
    }

    /// A pointer pressed at `(x, y)`; [`release`](Driver::release) lets it
    /// go, so a hold chip can be held.
    pub fn press(&mut self, x: i32, y: i32) -> &mut Driver {
        self.pointer(crate::PointerKind::Press, x, y)
    }

    pub fn release(&mut self, x: i32, y: i32) -> &mut Driver {
        self.pointer(crate::PointerKind::Release, x, y)
    }

    /// The wheel turned `notches` over `(x, y)`: positive is down.
    pub fn wheel(&mut self, x: i32, y: i32, notches: i32) -> &mut Driver {
        self.pointer(crate::PointerKind::Wheel(notches), x, y)
    }

    fn pointer(&mut self, kind: crate::PointerKind, x: i32, y: i32) -> &mut Driver {
        // The pointer lands on what is on screen: the latest frame.
        self.rt.render();
        self.now += 30;
        self.rt.pointer(kind, x, y, false, self.now);
        self.rt.tick(self.now);
        self
    }

    /// What the last frame marked for a pointer, last drawn on top.
    pub fn hits(&mut self) -> Vec<(gh0st_ui::Rect, crate::Target)> {
        self.rt.render();
        self.rt.hits().to_vec()
    }

    /// Lets `ms` pass, firing timers on the way.
    pub fn wait(&mut self, ms: u64) -> &mut Driver {
        let end = self.now + ms;
        while let Some(at) = self.rt.next_at().filter(|&at| at <= end) {
            self.now = self.now.max(at);
            self.rt.tick(self.now);
            // As the real loop does: a due frame clears its deadline.
            if self.rt.frame_due(self.now) {
                self.rt.render();
                self.rt.last_frame = self.now;
                self.drawn += 1;
            }
        }
        self.now = end;
        self
    }

    /// Lets `ms` pass with no key and counts the times the loop would wake.
    /// An idle page wakes for the clock's minute and for nothing else
    /// (`docs/sdk.md`, Rules).
    pub fn idle_wakes(&mut self, ms: u64) -> u32 {
        let end = self.now + ms;
        let mut wakes = 0;
        while let Some(at) = self.rt.next_at().filter(|&at| at <= end) {
            self.now = self.now.max(at);
            self.rt.tick(self.now);
            if self.rt.frame_due(self.now) {
                self.rt.render();
                self.rt.last_frame = self.now;
                self.drawn += 1;
            }
            wakes += 1;
            if wakes > 10_000 {
                break;
            }
        }
        self.now = end;
        wakes
    }

    /// Runs the real loop over watched fds for `ms` of wall time: reads,
    /// queued writes and child exits reach the page as on the device.
    pub fn pump(&mut self, ms: u64) -> &mut Driver {
        let end = gh0st_core::rt::now_ms() + ms;
        loop {
            let left = end.saturating_sub(gh0st_core::rt::now_ms());
            let watches = self.rt.watch_fds();
            let mut fds: Vec<_> = watches.iter().map(|&(_, f)| f).collect();
            let _ = gh0st_core::rt::wait(&mut fds, Some(gh0st_core::rt::now_ms() + left.min(10)));
            self.now += 1;
            for (f, &(id, _)) in fds.iter().zip(&watches) {
                if gh0st_core::rt::writable(f) {
                    self.rt.writable(id);
                }
                if gh0st_core::rt::readable(f) {
                    self.rt.ready(id, self.now);
                }
            }
            self.rt.reap(self.now);
            self.rt.tick(self.now);
            if left == 0 {
                return self;
            }
        }
    }

    /// Runs the real loop over jobs from [`Cx::spawn`](crate::Cx::spawn)
    /// and [`Cx::net_tool`](crate::Cx::net_tool) until none is left, the
    /// rest wait on a dialog, or `ms` of wall time: their lines and exit
    /// codes reach the page as on the device.
    pub fn jobs(&mut self, ms: u64) -> &mut Driver {
        let end = gh0st_core::rt::now_ms() + ms;
        while self.rt.has_jobs() {
            let now = gh0st_core::rt::now_ms();
            if now >= end {
                break;
            }
            let jobs = self.rt.job_fds();
            if jobs.is_empty() && self.rt.s.asking && !self.rt.has_news() {
                break;
            }
            let mut fds: Vec<_> = jobs
                .iter()
                .map(|&(_, fd)| gh0st_core::rt::pollfd(fd))
                .collect();
            let _ = gh0st_core::rt::wait(&mut fds, Some(now + (end - now).min(10)));
            self.now += 1;
            for (f, &(id, _)) in fds.iter().zip(&jobs) {
                if gh0st_core::rt::readable(f) {
                    self.rt.read_job(id, self.now);
                }
            }
            self.rt.reap(self.now);
            self.rt.tick(self.now);
        }
        self
    }

    /// Network tools from [`Cx::net_tool`](crate::Cx::net_tool) go to
    /// `fake` instead of root's helper.
    pub fn net_tools(&mut self, fake: &FakeNetTools) -> &mut Driver {
        self.rt.s.net_tools = fake.path.clone();
        self
    }

    /// Another app comes in front, as Fn+Tab does: no keys, no frames.
    pub fn pause(&mut self) -> &mut Driver {
        self.rt.pause_input(self.now);
        self
    }

    /// Back in front.
    pub fn resume(&mut self) -> &mut Driver {
        self.rt.resume_input(self.now);
        self
    }

    /// The shell hands the app `files`, as when another app opens them
    /// here, or as the app's argv at start.
    pub fn open(&mut self, files: &[&Path]) -> &mut Driver {
        let files = files.iter().map(|f| f.to_path_buf()).collect();
        self.rt.opened(files, self.now);
        self
    }

    /// The test's own home folder: where its recent list is kept.
    pub fn home(&self) -> &std::path::Path {
        &self.rt.s.home
    }

    /// The recent list, newest first, as the app left it.
    pub fn recent(&self) -> Vec<std::path::PathBuf> {
        gh0st_core::recent::list(&self.rt.s.home, gh0st_core::recent::KEEP)
    }

    /// What the app has copied, as the clipboard holds it.
    pub fn clipboard(&self) -> Option<&[u8]> {
        self.rt.s.clip.local.as_deref()
    }

    /// Something copied, as if by another app.
    pub fn set_clipboard(&mut self, data: &[u8]) -> &mut Driver {
        self.rt.s.clip.keep(Some(data));
        self
    }

    /// The clipboard emptied, as the lock does.
    pub fn clear_clipboard(&mut self) -> &mut Driver {
        self.rt.s.clip.keep(None);
        self
    }

    /// A link or an address changed (see
    /// [`Page::network_changed`]).
    pub fn network_changed(&mut self) -> &mut Driver {
        self.rt.network_changed(self.now);
        self
    }

    /// The shell's `lock 1` or `lock 0`.
    pub fn locked(&mut self, locked: bool) -> &mut Driver {
        self.rt.locked(locked, self.now);
        self
    }

    /// Memory is short (see [`Page::low_memory`]).
    pub fn low_memory(&mut self, level: u8) -> &mut Driver {
        self.rt.low_memory(level, self.now);
        self
    }

    /// The notices the app has up now, as the shell would read them.
    pub fn notices(&self) -> Vec<Notice> {
        gh0st_core::notify::read_dir(&self.rt.s.notices, false)
            .into_iter()
            .map(|n| Notice {
                tone: match n.tone {
                    gh0st_core::notify::Tone::Info => crate::Tone::Info,
                    gh0st_core::notify::Tone::Ok => crate::Tone::Ok,
                    gh0st_core::notify::Tone::Warning => crate::Tone::Warning,
                    gh0st_core::notify::Tone::Critical => crate::Tone::Critical,
                },
                tag: n.tag,
                title: n.title,
                body: n.body,
                count: n.count,
                open: n.open,
                file: n.file,
                actions: n.actions,
                default: n.default,
            })
            .collect()
    }

    /// The notifications panel ran action `id` of notice `tag`.
    pub fn notice_action(&mut self, tag: &str, id: &str) -> &mut Driver {
        self.rt.notice_action(tag, id, self.now);
        self
    }

    /// A page asked to step back to the app that opened this one
    /// ([`Cx::leave`](crate::Cx::leave)).
    pub fn left(&self) -> bool {
        self.rt.left
    }

    /// What the pages asked the file chooser, oldest first, not yet
    /// answered.
    pub fn picks(&self) -> Vec<&crate::portal::PickSpec> {
        self.rt.pick_log.iter().map(|(_, _, s)| s).collect()
    }

    /// Answers the oldest pick: the paths, or None for a user who gave up.
    pub fn answer_pick(&mut self, paths: Option<Vec<std::path::PathBuf>>) -> &mut Driver {
        if !self.rt.pick_log.is_empty() {
            let (token, owner, _) = self.rt.pick_log.remove(0);
            self.rt.picked(token, owner, paths, self.now);
        }
        self
    }

    /// Every file a page asked to open, and the app it named, oldest
    /// first: [`Cx::open_file`](crate::Cx::open_file) and
    /// [`Cx::open_with`](crate::Cx::open_with).
    pub fn opened_requests(&self) -> &[(Option<String>, std::path::PathBuf)] {
        &self.rt.open_log
    }

    /// Every address a page asked to open, oldest first:
    /// [`Cx::open_uri`](crate::Cx::open_uri).
    pub fn opened_uris(&self) -> &[String] {
        &self.rt.uri_log
    }

    /// Shows the app in another palette, as when `gh0st.palette` changes.
    pub fn palette(&mut self, name: &str) -> &mut Driver {
        self.rt
            .s
            .settings
            .set_str(gh0st_core::config::key::PALETTE, name);
        self.rt.retheme();
        self
    }

    // Gh0st's own apps only, outside SDK v1's promise (docs/sdk.md, Versions).
    #[doc(hidden)]
    /// How many times the page asked the device to lock.
    pub fn lock_asks(&self) -> u32 {
        self.rt.lock_asks
    }

    // Gh0st's own apps only, outside SDK v1's promise (docs/sdk.md, Versions).
    #[doc(hidden)]
    /// How many times the page asked the device to unlock.
    pub fn unlock_asks(&self) -> u32 {
        self.rt.unlock_asks
    }

    // Gh0st's own apps only, outside SDK v1's promise (docs/sdk.md, Versions).
    #[doc(hidden)]
    /// The shell refusing an unlock, `wait_ms` before the next try counts.
    pub fn unlock_refused(&mut self, wait_ms: u64) -> &mut Driver {
        self.rt.unlock_refused(wait_ms, self.now);
        self
    }

    // Gh0st's own apps only, outside SDK v1's promise (docs/sdk.md, Versions).
    #[doc(hidden)]
    /// What the app's `inuse` says now.
    pub fn in_use(&self) -> bool {
        self.rt.in_use
    }

    /// The app asked the shell to keep the screen on.
    pub fn awake(&self) -> bool {
        self.rt.awake
    }

    /// The busy card showing now, if any.
    pub fn busy(&self) -> Option<&str> {
        self.rt.busy_text()
    }

    /// The toast showing now, if any.
    pub fn toast(&self) -> Option<&str> {
        self.rt.toast_text()
    }

    /// The top page's title, as the top bar shows it.
    pub fn title(&self) -> String {
        self.rt.top_title()
    }

    /// The word the top page puts in the top bar's status, as "Playing".
    pub fn status(&self) -> Option<String> {
        self.rt.top_status()
    }

    /// The open dialog's title, and what is wrong under its field.
    pub fn dialog(&self) -> Option<(&str, Option<&str>)> {
        self.rt.dialog_text()
    }

    /// Draws the screen under the design lint (`gh0st_ui::lint`): text that
    /// doesn't fit its box or the screen, faces under 15 px, chips off their
    /// keys. Empty when the frame keeps the rules.
    pub fn lint(&mut self) -> Vec<String> {
        gh0st_ui::lint::start();
        self.rt.render();
        let found = gh0st_ui::lint::take();
        gh0st_ui::lint::stop();
        found
    }

    /// The screen as the panel would show it now.
    pub fn frame(&mut self) -> &Canvas {
        self.rt.render();
        &self.rt.canvas
    }

    /// Saves the frame as a PNG at 2x, for a look by eye.
    pub fn save(&mut self, path: &Path) -> std::io::Result<()> {
        self.rt.render();
        gh0st_ui::snapshot::write_png(&self.rt.canvas, path, 2)
    }

    /// How many pages are open.
    pub fn depth(&self) -> usize {
        self.rt.depth()
    }

    /// The app menu is open.
    pub fn menu_open(&self) -> bool {
        self.rt.menu_open()
    }

    /// How many frames the loop has drawn.
    pub fn frames(&self) -> u64 {
        self.drawn
    }

    /// A frame is wanted and would be drawn now.
    pub fn frame_due(&self) -> bool {
        self.rt.frame_due(self.now)
    }

    /// True once the last page has closed.
    pub fn quit(&self) -> bool {
        self.rt.quit
    }

    /// SIGTERM, as the shell sends when Esc is held 3 s: every page stops,
    /// top first, and the app quits.
    pub fn terminate(&mut self) -> &mut Driver {
        self.rt.quit_all();
        self
    }

    /// Puts a shell on the other end of the app's link, so a test can read
    /// what the app tells it: [`heard`](Driver::heard).
    pub fn listen(&mut self) -> &mut Driver {
        let pair = gh0st_core::link::Link::pair()
            .and_then(|(shell, app)| Ok((shell, gh0st_core::link::Link::from_fd(app)?)));
        if let Ok((shell, app)) = pair {
            self.rt.link = Some(app);
            self.shell = Some(shell);
        }
        self
    }

    /// The shell says `hello` with these words after the verb: `["5",
    /// "bar"]` offers to draw the top bar.
    pub fn shell_hello(&mut self, words: &[&str]) -> &mut Driver {
        let mut m = vec!["hello".to_string()];
        m.extend(words.iter().map(|w| w.to_string()));
        self.rt.hello(&m);
        self
    }

    /// The shell says `pointer`, with these words after the verb:
    /// `["press", "40", "60"]`. It lands on the frame drawn last.
    pub fn shell_pointer(&mut self, words: &[&str]) -> &mut Driver {
        let mut m = vec!["pointer".to_string()];
        m.extend(words.iter().map(|w| w.to_string()));
        self.rt.render();
        self.now += 30;
        self.rt.link_pointer(&m, self.now);
        self.rt.tick(self.now);
        self
    }

    /// The shell types a key: `key <code> <value>`.
    pub fn shell_key(&mut self, code: u16, value: i32) -> &mut Driver {
        let m = gh0st_core::link::key_message(code, value);
        self.now += 30;
        self.rt.link_key(&m, self.now);
        self.rt.tick(self.now);
        self
    }

    /// Several `pointer` messages read in one wake, as after a slow frame:
    /// no frame is drawn between them.
    pub fn shell_burst(&mut self, messages: &[&[&str]]) -> &mut Driver {
        self.rt.render();
        self.now += 30;
        for words in messages {
            let mut m = vec!["pointer".to_string()];
            m.extend(words.iter().map(|w| w.to_string()));
            self.rt.link_pointer(&m, self.now);
        }
        self.rt.tick(self.now);
        self
    }

    /// The shell went away.
    pub fn shell_gone(&mut self) -> &mut Driver {
        self.shell = None;
        self.rt.shell_gone(self.now);
        self
    }

    /// What the app said to the shell since the last call, a line each:
    /// `sound move`, `awake 1`.
    pub fn heard(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        while let Some(m) = self.shell.as_ref().and_then(|l| l.recv()) {
            out.push(m.join(" "));
        }
        out
    }
}

/// A stand-in for root's Network tools helper, for tests on a host: it
/// asks for a password, keeps it for later runs as the helper's grace
/// does, and answers each listed tool with fixed output and an exit code.
/// Hand it to [`Driver::net_tools`].
///
/// ```
/// use gh0st_app::testing::FakeNetTools;
///
/// let fake = FakeNetTools::new("1234")
///     .tool("nmap", "Host is up\n", 0)
///     .start()
///     .expect("a socket in the temp folder");
/// assert!(fake.calls().is_empty());
/// ```
pub struct FakeNetTools {
    path: std::path::PathBuf,
    password: String,
    granted: bool,
    grace: bool,
    tools: Vec<(String, String, i32)>,
    calls: std::sync::Arc<std::sync::Mutex<Vec<NetToolCall>>>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

/// One request [`FakeNetTools`] heard.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct NetToolCall {
    /// The tool, then its arguments.
    pub argv: Vec<String>,
    pub iface: Option<String>,
    pub monitor: bool,
    /// It carried a password.
    pub password: bool,
}

impl FakeNetTools {
    pub fn new(password: &str) -> FakeNetTools {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        FakeNetTools {
            path: std::env::temp_dir().join(format!("gh0st-nettools-{}-{n}", std::process::id())),
            password: password.into(),
            granted: true,
            grace: false,
            tools: Vec::new(),
            calls: Default::default(),
            stop: Default::default(),
        }
    }

    /// `name` prints `output` and exits with `code`.
    pub fn tool(mut self, name: &str, output: &str, code: i32) -> FakeNetTools {
        self.tools.push((name.into(), output.into(), code));
        self
    }

    /// The user hasn't granted the app Network tools.
    pub fn without_grant(mut self) -> FakeNetTools {
        self.granted = false;
        self
    }

    /// It holds a password given before: no run asks for one.
    pub fn grace(mut self) -> FakeNetTools {
        self.grace = true;
        self
    }

    /// Its socket: `GH0ST_NETTOOLS` points an app under `--sim` at it.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Listens, on a thread of its own, until dropped.
    pub fn start(self) -> std::io::Result<FakeNetTools> {
        use gh0st_core::nettools::{Frame, Refusal, Request};
        use std::io::{Read, Write};
        let _ = std::fs::remove_file(&self.path);
        let l = std::os::unix::net::UnixListener::bind(&self.path)?;
        let (password, granted, grace) = (self.password.clone(), self.granted, self.grace);
        let tools = self.tools.clone();
        let (calls, stop) = (self.calls.clone(), self.stop.clone());
        std::thread::spawn(move || {
            let mut grace = grace;
            for c in l.incoming() {
                if stop.load(std::sync::atomic::Ordering::Relaxed) {
                    break;
                }
                let Ok(mut c) = c else { continue };
                let mut got = Vec::new();
                let mut buf = [0u8; 4096];
                let req = loop {
                    match c.read(&mut buf) {
                        Ok(0) | Err(_) => break None,
                        Ok(n) => got.extend_from_slice(&buf[..n]),
                    }
                    match Request::decode(&got) {
                        Ok(Some(r)) => break Some(r),
                        Ok(None) => {}
                        Err(_) => break None,
                    }
                };
                let Some(req) = req else { continue };
                if let Ok(mut v) = calls.lock() {
                    v.push(NetToolCall {
                        argv: req.argv.clone(),
                        iface: req.iface.clone(),
                        monitor: req.monitor,
                        password: !req.password.is_empty(),
                    });
                }
                let tool = req
                    .argv
                    .first()
                    .and_then(|n| tools.iter().find(|t| &t.0 == n));
                let frames = if !granted {
                    vec![Frame::Refused(Refusal::NoGrant)]
                } else if req.password.is_empty() && !grace {
                    vec![Frame::Refused(Refusal::Password)]
                } else if !req.password.is_empty() && req.password != password.as_bytes() {
                    vec![Frame::Refused(Refusal::Wrong)]
                } else if let Some((_, out, code)) = tool {
                    grace = true;
                    vec![
                        Frame::Started,
                        Frame::Output(out.as_bytes().to_vec()),
                        Frame::Exit(*code),
                    ]
                } else {
                    grace = true;
                    vec![Frame::Refused(Refusal::NotListed)]
                };
                for f in frames {
                    let _ = c.write_all(&f.encode());
                }
            }
        });
        Ok(self)
    }

    /// What it heard so far, in order.
    pub fn calls(&self) -> Vec<NetToolCall> {
        self.calls.lock().map(|v| v.clone()).unwrap_or_default()
    }
}

impl Drop for FakeNetTools {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        // Wakes the thread's accept.
        let _ = std::os::unix::net::UnixStream::connect(&self.path);
        let _ = std::fs::remove_file(&self.path);
    }
}
