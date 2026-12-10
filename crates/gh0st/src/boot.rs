//! `gh0st boot`: the boot splash, run by `fb_load.service` as root. It waits
//! for the panel, turns it on with the mark already in the buffer, and moves
//! a bar under the mark until setup or the shell opens the panel
//! (docs/panel-driver.md, Boot).

// Off Linux only `--sim` runs.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

use gh0st_core::rt;
use gh0st_ui::canvas::Canvas;
use gh0st_ui::geom::Rect;
use gh0st_ui::theme::Theme;
use gh0st_ui::widgets;
use std::path::Path;

#[cfg(test)]
mod firmware;

/// The panel's device-tree compatible, as M5's udev rule matches it.
const PANEL: &[u8] = b"st7789";

#[derive(Clone, Copy)]
struct Timing {
    /// One frame.
    frame: u64,
    /// The segment across and back.
    sweep: u64,
    /// The longest the bar moves; then it rests empty.
    run: u64,
}

const TIMING: Timing = Timing {
    frame: 40,
    sweep: 1400,
    run: 60_000,
};

/// With no panel by then, systemd hears ready anyway, so setup and the
/// shell's session start. The splash keeps waiting until `GIVE_UP`.
const READY_BY: u64 = 20_000;
const GIVE_UP: u64 = 120_000;

/// What the splash draws on: the panel, or a fake in tests.
trait Panel {
    fn try_exclusive(&mut self) -> bool;
    fn share(&mut self);
    fn flush_all(&mut self, c: &Canvas);
    fn flush(&mut self, c: &Canvas, area: Rect);
    fn present(&mut self);
}

impl Panel for gh0st_ui::fb::Framebuffer {
    fn try_exclusive(&mut self) -> bool {
        gh0st_ui::fb::Framebuffer::try_exclusive(self)
    }
    fn share(&mut self) {
        gh0st_ui::fb::Framebuffer::share(self)
    }
    fn flush_all(&mut self, c: &Canvas) {
        gh0st_ui::fb::Framebuffer::flush_all(self, c)
    }
    fn flush(&mut self, c: &Canvas, area: Rect) {
        gh0st_ui::fb::Framebuffer::flush(self, c, area);
    }
    fn present(&mut self) {
        gh0st_ui::fb::Framebuffer::present(self);
    }
}

/// What woke the animation.
enum Wake {
    Signal,
    /// Someone else opened the panel.
    Opened,
    Tick,
}

#[derive(Debug, PartialEq)]
enum Stop {
    Drawer,
    Signal,
    Time,
}

/// The segment's place, 0 to 255 and back, `elapsed` ms into the sweep.
fn phase(elapsed: u64, sweep: u64) -> u8 {
    let half = (sweep / 2).max(1);
    let t = elapsed % (half * 2);
    let t = if t < half { t } else { half * 2 - t };
    (t * 255 / half) as u8
}

/// Draws the first frame and lets `enable` turn the panel on under it.
/// None if a drawer already has the panel: it is on, and left alone.
fn first_frame<P: Panel>(
    p: &mut P,
    c: &mut Canvas,
    t: &Theme,
    enable: impl FnOnce(),
) -> Option<Rect> {
    if !p.try_exclusive() {
        return None;
    }
    let bar = widgets::splash(c, t, Some(0));
    p.flush_all(c);
    enable();
    p.present();
    p.share();
    Some(bar)
}

/// Moves the bar until `wait` reports a signal or an open, a drawer holds
/// the panel at a frame, or the run is over.
fn animate<P: Panel>(
    p: &mut P,
    c: &mut Canvas,
    t: &Theme,
    bar: Rect,
    start: u64,
    timing: Timing,
    mut wait: impl FnMut(u64) -> Wake,
) -> Stop {
    let end = start + timing.run;
    let mut next = start + timing.frame;
    loop {
        match wait(next.min(end)) {
            Wake::Signal => return Stop::Signal,
            Wake::Opened => return Stop::Drawer,
            Wake::Tick => {}
        }
        let now = rt::now_ms();
        if now < next.min(end) {
            continue;
        }
        if !p.try_exclusive() {
            return Stop::Drawer;
        }
        let last = now >= end;
        let ph = (!last).then(|| phase(now - start, timing.sweep));
        widgets::splash_bar(c, t, bar, ph);
        p.flush(c, bar);
        p.present();
        p.share();
        if last {
            return Stop::Time;
        }
        // A late wake skips frames rather than racing to catch up.
        next = now - (now - start) % timing.frame + timing.frame;
    }
}

pub fn main(args: &[String]) -> i32 {
    match args {
        [] => run(),
        [flag, dir] if flag == "--sim" => sim(Path::new(dir)),
        _ => {
            eprintln!("usage: gh0st boot [--sim DIR]");
            2
        }
    }
}

/// One sweep as PNGs, to look at on a host.
fn sim(dir: &Path) -> i32 {
    use gh0st_ui::display::{Display, Frames};
    let t = Theme::default();
    let (w, h) = (t.m.width, t.m.height);
    let mut frames = match Frames::new(dir.to_path_buf(), w, h) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("gh0st boot: {}: {e}", dir.display());
            return 1;
        }
    };
    let mut c = Canvas::new(w, h);
    let bar = widgets::splash(&mut c, &t, Some(0));
    frames.flush_all(&c);
    let mut ms = TIMING.frame;
    while ms <= TIMING.sweep {
        widgets::splash_bar(&mut c, &t, bar, Some(phase(ms, TIMING.sweep)));
        frames.flush(&c, bar);
        ms += TIMING.frame;
    }
    widgets::splash_bar(&mut c, &t, bar, None);
    frames.flush(&c, bar);
    0
}

#[cfg(not(target_os = "linux"))]
fn run() -> i32 {
    eprintln!("gh0st boot: the panel needs Linux; try --sim DIR");
    2
}

#[cfg(target_os = "linux")]
fn run() -> i32 {
    linux::run()
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
    use std::os::unix::ffi::OsStrExt;
    use std::path::PathBuf;

    pub fn run() -> i32 {
        let start = rt::now_ms();
        let sig = match rt::Signals::install(&[libc::SIGTERM, libc::SIGINT]) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("gh0st boot: signals: {e}");
                rt::notify("READY=1");
                return 0;
            }
        };
        let mut ready = false;
        let mut say_ready = || {
            if !ready {
                rt::notify("READY=1");
                ready = true;
            }
        };
        let found = wait_for(
            &[Path::new("/dev/fb"), Path::new("/dev/dri/card")],
            &mut || find_panel(Path::new("/sys/class"), Path::new("/dev")),
            sig.fd(),
            start + READY_BY,
            start + GIVE_UP,
            &mut say_ready,
        );
        let Some((fb_path, drm_path)) = found else {
            say_ready();
            eprintln!("gh0st boot: no panel by {} ms", rt::now_ms());
            return 0;
        };
        let panel_at = rt::now_ms();
        let mut fb = match gh0st_ui::fb::Framebuffer::open(&fb_path) {
            Ok(f) => f,
            Err(e) => {
                say_ready();
                eprintln!("gh0st boot: {}: {e}", fb_path.display());
                return 0;
            }
        };
        // Added after our own open, so it reports only a drawer's. A watch
        // is on the inode, so an open through /dev/fb_lcd counts.
        let opened = Inotify::new().and_then(|i| {
            i.watch(&fb_path, libc::IN_OPEN)?;
            Ok(i)
        });
        let t = Theme::default();
        let mut c = Canvas::new(fb.width, fb.height);
        let Some(bar) = first_frame(&mut fb, &mut c, &t, || enable(&drm_path)) else {
            say_ready();
            eprintln!("gh0st boot: the panel was taken by {panel_at} ms");
            return 0;
        };
        say_ready();
        let shown_at = rt::now_ms();
        let opened_fd = opened.as_ref().ok().map(|i| i.fd.as_raw_fd());
        let stop = animate(&mut fb, &mut c, &t, bar, shown_at, TIMING, |deadline| {
            let mut fds = vec![rt::pollfd(sig.fd())];
            fds.extend(opened_fd.map(rt::pollfd));
            if rt::wait(&mut fds, Some(deadline)).is_err() {
                return Wake::Signal;
            }
            if rt::readable(&fds[0]) {
                sig.drain();
                return Wake::Signal;
            }
            if fds.get(1).is_some_and(rt::readable) {
                return Wake::Opened;
            }
            Wake::Tick
        });
        eprintln!(
            "gh0st boot: panel at {panel_at} ms, shown at {shown_at} ms, {stop:?} at {} ms",
            rt::now_ms()
        );
        0
    }

    /// Opening and closing the DRM node once makes the kernel restore
    /// fbdev's mode (lastclose), which turns the pipe on. Its first send is
    /// what fbdev holds: the splash.
    fn enable(drm: &Path) {
        if let Err(e) = std::fs::OpenOptions::new().read(true).write(true).open(drm) {
            eprintln!("gh0st boot: {}: {e}", drm.display());
        }
    }

    /// The panel's fbdev and DRM nodes, found through sysfs: the kernel's
    /// own nodes are there at once, udev's names for them seconds later.
    pub(super) fn find_panel(sys: &Path, dev: &Path) -> Option<(PathBuf, PathBuf)> {
        let fb = node(&sys.join("graphics"), "fb", dev)?;
        let drm = node(&sys.join("drm"), "card", &dev.join("dri"))?;
        Some((fb, drm))
    }

    /// The `<prefix>N` entry of a sysfs class whose device is the panel,
    /// once its node is in `dev`.
    fn node(class: &Path, prefix: &str, dev: &Path) -> Option<PathBuf> {
        std::fs::read_dir(class).ok()?.flatten().find_map(|e| {
            let name = e.file_name();
            let n = name.to_str()?.strip_prefix(prefix)?;
            if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let compatible = std::fs::read(e.path().join("device/of_node/compatible")).ok()?;
            let node = dev.join(&name);
            (compatible.windows(PANEL.len()).any(|w| w == PANEL) && node.exists()).then_some(node)
        })
    }

    /// Blocks until `find` finds, a signal comes, or `give_up`. Calls
    /// `ready` at `ready_by`. Wakes only when a directory above one of
    /// `near` gains an entry.
    pub(super) fn wait_for<T>(
        near: &[&Path],
        find: &mut dyn FnMut() -> Option<T>,
        sig: RawFd,
        ready_by: u64,
        give_up: u64,
        ready: &mut dyn FnMut(),
    ) -> Option<T> {
        let Ok(ino) = Inotify::new() else {
            return find();
        };
        loop {
            // A watch on each nearest directory that exists. Added before
            // the check, so an entry made in between still wakes us.
            for p in near {
                if let Some(dir) = nearest_dir(p) {
                    let _ = ino.watch(&dir, libc::IN_CREATE | libc::IN_MOVED_TO);
                }
            }
            if let Some(found) = find() {
                return Some(found);
            }
            let now = rt::now_ms();
            if now >= give_up {
                return None;
            }
            if now >= ready_by {
                ready();
            }
            let deadline = if now >= ready_by { give_up } else { ready_by };
            let mut fds = [rt::pollfd(sig), rt::pollfd(ino.fd.as_raw_fd())];
            if rt::wait(&mut fds, Some(deadline)).is_err() || rt::readable(&fds[0]) {
                return None;
            }
            if rt::readable(&fds[1]) {
                ino.drain();
            }
        }
    }

    /// The deepest directory above `p` that exists.
    fn nearest_dir(p: &Path) -> Option<PathBuf> {
        p.ancestors()
            .skip(1)
            .find(|d| d.is_dir())
            .map(Path::to_path_buf)
    }

    pub(super) struct Inotify {
        pub fd: OwnedFd,
    }

    impl Inotify {
        pub fn new() -> std::io::Result<Inotify> {
            // SAFETY: inotify_init1 takes flags only.
            let fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
            if fd < 0 {
                return Err(std::io::Error::last_os_error());
            }
            // SAFETY: a new fd that only this struct owns.
            Ok(Inotify {
                fd: unsafe { OwnedFd::from_raw_fd(fd) },
            })
        }

        pub fn watch(&self, path: &Path, mask: u32) -> std::io::Result<()> {
            let mut c = path.as_os_str().as_bytes().to_vec();
            c.push(0);
            // SAFETY: a NUL-terminated path that outlives the call.
            let wd = unsafe {
                libc::inotify_add_watch(self.fd.as_raw_fd(), c.as_ptr() as *const _, mask)
            };
            if wd < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        }

        /// Reads every queued event. Callers only care that one came.
        pub fn drain(&self) {
            let mut buf = [0u8; 4096];
            loop {
                // SAFETY: reading into a local buffer of its stated size.
                let n = unsafe {
                    libc::read(
                        self.fd.as_raw_fd(),
                        buf.as_mut_ptr() as *mut libc::c_void,
                        buf.len(),
                    )
                };
                if n <= 0 {
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq)]
    enum Ev {
        All,
        Bar(Rect),
        Present,
        Enable,
    }

    type Log = std::rc::Rc<std::cell::RefCell<Vec<Ev>>>;

    /// Takes the lock until `taken_at` frames have been drawn, then a
    /// drawer holds it.
    struct Fake {
        taken_at: Option<usize>,
        log: Log,
        frames: usize,
        exclusive: bool,
    }

    impl Fake {
        fn new(taken_at: Option<usize>) -> Fake {
            Fake {
                taken_at,
                log: Log::default(),
                frames: 0,
                exclusive: false,
            }
        }
        fn events(&self) -> std::cell::Ref<'_, Vec<Ev>> {
            self.log.borrow()
        }
    }

    impl Panel for Fake {
        fn try_exclusive(&mut self) -> bool {
            self.exclusive = self.taken_at.is_none_or(|n| self.frames < n);
            self.exclusive
        }
        fn share(&mut self) {
            self.exclusive = false;
        }
        fn flush_all(&mut self, _: &Canvas) {
            assert!(self.exclusive, "drawn without the lock");
            self.frames += 1;
            self.log.borrow_mut().push(Ev::All);
        }
        fn flush(&mut self, _: &Canvas, area: Rect) {
            assert!(self.exclusive, "drawn without the lock");
            self.frames += 1;
            self.log.borrow_mut().push(Ev::Bar(area));
        }
        fn present(&mut self) {
            self.log.borrow_mut().push(Ev::Present);
        }
    }

    const FAST: Timing = Timing {
        frame: 1,
        sweep: 10,
        run: 10_000,
    };

    fn setup() -> (Theme, Canvas) {
        let t = Theme::default();
        let c = Canvas::new(t.m.width, t.m.height);
        (t, c)
    }

    #[test]
    fn a_drawer_already_there_gets_no_frame() {
        let (t, mut c) = setup();
        let mut p = Fake::new(Some(0));
        let log = p.log.clone();
        assert!(first_frame(&mut p, &mut c, &t, || log.borrow_mut().push(Ev::Enable)).is_none());
        assert!(
            p.events().is_empty(),
            "the panel is on: no frame, no modeset"
        );
    }

    #[test]
    fn the_panel_turns_on_under_the_first_frame() {
        let (t, mut c) = setup();
        let mut p = Fake::new(None);
        let log = p.log.clone();
        assert!(first_frame(&mut p, &mut c, &t, || log.borrow_mut().push(Ev::Enable)).is_some());
        assert_eq!(*p.events(), vec![Ev::All, Ev::Enable, Ev::Present]);
    }

    #[test]
    fn a_drawer_stops_it_with_no_frame_after() {
        let (t, mut c) = setup();
        let mut p = Fake::new(Some(4));
        let bar = first_frame(&mut p, &mut c, &t, || {}).unwrap();
        let stop = animate(&mut p, &mut c, &t, bar, rt::now_ms(), FAST, |d| {
            while rt::now_ms() < d {}
            Wake::Tick
        });
        assert_eq!(stop, Stop::Drawer);
        assert_eq!(p.frames, 4);
        let bars = p.events().iter().filter(|e| **e == Ev::Bar(bar)).count();
        assert_eq!(bars, 3, "after the first frame, only the bar is sent");
    }

    #[test]
    fn an_open_or_a_signal_stops_it_at_once() {
        let (t, mut c) = setup();
        for (wake, want) in [(Wake::Opened, Stop::Drawer), (Wake::Signal, Stop::Signal)] {
            let mut p = Fake::new(None);
            let bar = first_frame(&mut p, &mut c, &t, || {}).unwrap();
            let mut wake = Some(wake);
            let stop = animate(&mut p, &mut c, &t, bar, rt::now_ms(), FAST, |_| {
                wake.take().unwrap_or(Wake::Tick)
            });
            assert_eq!(stop, want);
            assert_eq!(p.frames, 1, "nothing drawn after the first frame");
        }
    }

    #[test]
    fn at_the_end_the_bar_rests_empty() {
        let (t, mut c) = setup();
        let mut p = Fake::new(None);
        let bar = first_frame(&mut p, &mut c, &t, || {}).unwrap();
        let timing = Timing {
            frame: 5,
            sweep: 50,
            run: 30,
        };
        let stop = animate(&mut p, &mut c, &t, bar, rt::now_ms(), timing, |d| {
            while rt::now_ms() < d {}
            Wake::Tick
        });
        assert_eq!(stop, Stop::Time);
        let mut rest = Canvas::new(t.m.width, t.m.height);
        widgets::splash(&mut rest, &t, None);
        assert!(
            c.pixels() == rest.pixels(),
            "the last frame is the rest frame"
        );
    }

    #[test]
    fn the_segment_sweeps_across_and_back() {
        assert_eq!(phase(0, 1400), 0);
        assert_eq!(phase(700, 1400), 255);
        assert_eq!(phase(1400, 1400), 0);
        assert!(phase(350, 1400) > 120 && phase(350, 1400) < 135);
        assert_eq!(phase(350, 1400), phase(1050, 1400));
    }

    #[test]
    fn frames_differ_only_in_the_bar() {
        let t = Theme::default();
        let mut a = Canvas::new(t.m.width, t.m.height);
        let bar = widgets::splash(&mut a, &t, Some(0));
        for ph in [Some(128), Some(255), None] {
            let mut b = Canvas::new(t.m.width, t.m.height);
            widgets::splash(&mut b, &t, ph);
            for y in 0..t.m.height {
                for x in 0..t.m.width {
                    if a.get(x, y) != b.get(x, y) {
                        assert!(bar.contains(x, y), "{x},{y} changed outside the bar");
                    }
                }
            }
        }
    }

    #[test]
    fn the_mark_sits_centred_with_the_bar_under_it() {
        let t = Theme::default();
        let mut c = Canvas::new(t.m.width, t.m.height);
        let bar = widgets::splash(&mut c, &t, None);
        let (mut x0, mut x1, mut y0, mut y1) = (i32::MAX, 0, i32::MAX, 0);
        for y in 0..bar.y {
            for x in 0..t.m.width {
                if c.get(x, y) != t.c.bg {
                    x0 = x0.min(x);
                    x1 = x1.max(x);
                    y0 = y0.min(y);
                    y1 = y1.max(y);
                }
            }
        }
        let mid = t.m.width - 1;
        assert!((x0 + x1 - mid).abs() <= 1, "mark spans {x0}..{x1}");
        assert!((bar.x * 2 + bar.w - t.m.width).abs() <= 1);
        let below = t.m.height - 1 - y1;
        assert!((y0 - below).abs() <= 1, "mark rows {y0}..{y1}");
        assert_eq!(
            bar.y,
            y1 + 1 + t.m.splash_gap,
            "the bar hangs under the mark"
        );
        let lit = (bar.x..bar.right()).filter(|&x| c.get(x, bar.y + 1) == t.c.fg);
        assert_eq!(lit.count(), 0, "the rest frame has no segment");
        widgets::splash_bar(&mut c, &t, bar, Some(128));
        let lit = (bar.x..bar.right()).filter(|&x| c.get(x, bar.y + 1) == t.c.fg);
        assert!(lit.count() > 0, "the segment is white");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn it_finds_the_panel_by_sysfs_as_its_nodes_appear() {
        use std::fs;
        let root = std::env::temp_dir().join(format!("gh0st-boot-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (sys, dev) = (root.join("sys"), root.join("dev"));
        let class = |c: &str, n: &str, compatible: &[u8]| {
            let d = sys.join(c).join(n).join("device/of_node");
            fs::create_dir_all(&d).unwrap();
            fs::write(d.join("compatible"), compatible).unwrap();
        };
        class("graphics", "fbcon", b"");
        class("drm", "card0", b"brcm,bcm2835-vc4\0");
        class("drm", "card0-HDMI-A-1", b"cardputerzero,st7789v_lcd\0");
        fs::create_dir_all(&dev).unwrap();
        assert!(linux::find_panel(&sys, &dev).is_none());
        let (sys2, dev2) = (sys.clone(), dev.clone());
        let maker = std::thread::spawn(move || {
            let class = |c: &str, n: &str| {
                let d = sys2.join(c).join(n).join("device/of_node");
                fs::create_dir_all(&d).unwrap();
                fs::write(d.join("compatible"), b"cardputerzero,st7789v_lcd\0panel\0").unwrap();
            };
            std::thread::sleep(std::time::Duration::from_millis(50));
            class("drm", "card1");
            fs::create_dir(dev2.join("dri")).unwrap();
            fs::write(dev2.join("dri/card1"), b"").unwrap();
            std::thread::sleep(std::time::Duration::from_millis(50));
            class("graphics", "fb0");
            fs::write(dev2.join("fb0.tmp"), b"").unwrap();
            fs::rename(dev2.join("fb0.tmp"), dev2.join("fb0")).unwrap();
        });
        let (r, _w) = rt::pipe().unwrap();
        use std::os::fd::AsRawFd;
        let now = rt::now_ms();
        let mut readied = 0;
        let found = linux::wait_for(
            &[&dev.join("fb"), &dev.join("dri/card")],
            &mut || linux::find_panel(&sys, &dev),
            r.as_raw_fd(),
            now + 20,
            now + 10_000,
            &mut || readied += 1,
        );
        maker.join().unwrap();
        assert_eq!(found, Some((dev.join("fb0"), dev.join("dri/card1"))));
        assert!(readied > 0, "ready went out while the panel was missing");
        assert!(
            rt::now_ms() < now + 5_000,
            "woken by the events, not the give-up"
        );
        let none = linux::wait_for(
            &[&dev.join("never")],
            &mut || None::<()>,
            r.as_raw_fd(),
            0,
            rt::now_ms() + 30,
            &mut || {},
        );
        assert!(none.is_none());
        fs::remove_dir_all(&root).unwrap();
    }
}
