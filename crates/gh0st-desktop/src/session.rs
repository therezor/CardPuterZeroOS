//! One desktop session: write the look into a runtime folder, start sway
//! on the HDMI card, and end it with everything it started.
//!
//! sway draws with pixman, on the CPU. GL in the compositor costs about
//! 50 MB and needs a 16 MB contiguous block of CMA for vc4's binner, which
//! the 64 MB pool can't promise while page cache sits in it
//! (`docs/desktop.md`). It runs on seat0 through libseat's noop backend:
//! the device user is in `video`, `render` and `input`, so no seat daemon
//! runs. The built-in keyboard and the panel are on their own seat, so
//! sway never takes them.

use crate::look;
use gh0st_core::config::{self, Config};
use gh0st_core::rt::Signals;
use gh0st_ui::color::Color;
use gh0st_ui::theme::{self, Palette};
use gh0st_ui::wallpaper;
use std::io;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The HDMI card. vc4 takes DRM minor 0; the panel is card1.
pub const CARD: &str = "/dev/dri/card0";
/// `gh0st.desktop.mode`: `WxH`, or `auto` for the display's own.
pub const MODE_KEY: &str = "gh0st.desktop.mode";
pub const DEFAULT_MODE: Mode = Mode::Fixed(1280, 720);
/// `gh0st.desktop.scale`: how many TV pixels an app's pixel takes, `auto`
/// or 1 to 8. An app that lays out on any screen gets its window's size
/// divided by it; auto keeps the panel's size, and less gives more room.
pub const SCALE_KEY: &str = "gh0st.desktop.scale";
/// Between asking the session to end and killing it, as the shell does.
const GRACE_MS: u64 = 3000;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mode {
    Fixed(u32, u32),
    Auto,
}

impl Mode {
    pub fn parse(s: Option<&str>) -> Mode {
        let Some(s) = s else { return DEFAULT_MODE };
        if s == "auto" {
            return Mode::Auto;
        }
        s.split_once('x')
            .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
            .filter(|&(w, h): &(u32, u32)| (320..=3840).contains(&w) && (200..=2160).contains(&h))
            .map_or(DEFAULT_MODE, |(w, h)| Mode::Fixed(w, h))
    }

    /// The size to draw the wallpaper at. A display's own mode is unknown
    /// before sway starts; swaybg scales 1080p to anything.
    fn picture_size(self) -> (u32, u32) {
        match self {
            Mode::Fixed(w, h) => (w, h),
            Mode::Auto => (1920, 1080),
        }
    }
}

/// What sits behind the windows.
#[derive(Debug, Clone, PartialEq)]
pub enum Backdrop {
    Picture(PathBuf),
    Colour(Color),
}

/// Where a session keeps things.
#[derive(Debug, Clone)]
pub struct Paths {
    /// `$XDG_RUNTIME_DIR/gh0st-desktop`: the look, rewritten at each start.
    pub run: PathBuf,
    /// `~/.cache/gh0st-desktop`: the wallpaper, kept while it still fits.
    pub cache: PathBuf,
    pub home: PathBuf,
    /// The shared config.json.
    pub config: PathBuf,
}

impl Paths {
    pub fn from_env() -> io::Result<Paths> {
        let runtime = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .ok_or_else(|| io::Error::other("XDG_RUNTIME_DIR is not set"))?;
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .ok_or_else(|| io::Error::other("HOME is not set"))?;
        Ok(Paths {
            run: runtime.join("gh0st-desktop"),
            cache: home.join(".cache/gh0st-desktop"),
            config: config::default_path(),
            home,
        })
    }
}

/// `'text'` for sh, whatever it holds.
fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// The file autostart writes into: the display's socket name, sway's IPC
/// socket, then Xwayland's display, one a line, for the Desktop app to
/// connect to and hand on.
pub const DISPLAY_FILE: &str = "display";
/// The script sway runs once it is up.
pub const AUTOSTART: &str = "autostart";

/// Says where to connect. The file appears whole, by rename.
pub fn autostart(run: &Path) -> String {
    let file = run.join(DISPLAY_FILE);
    let tmp = run.join(format!("{DISPLAY_FILE}.new"));
    format!(
        "# Written by gh0st-desktop at each start.\n\
         printf '%s\\n%s\\n%s\\n' \"$WAYLAND_DISPLAY\" \"$SWAYSOCK\" \"$DISPLAY\" > {tmp} && mv {tmp} {file}\n",
        tmp = quote(&tmp.to_string_lossy()),
        file = quote(&file.to_string_lossy()),
    )
}

/// Where the session is, as autostart wrote it.
#[derive(Debug, PartialEq)]
pub struct Where {
    /// The Wayland socket's name in the runtime folder.
    pub wayland: String,
    pub ipc: Option<PathBuf>,
    /// Xwayland's display, for X11 apps.
    pub x11: Option<String>,
}

impl Where {
    pub fn parse(text: &str) -> Where {
        let mut lines = text.lines().map(str::trim);
        Where {
            wayland: lines.next().unwrap_or_default().to_string(),
            ipc: lines.next().filter(|p| !p.is_empty()).map(PathBuf::from),
            x11: lines.next().and_then(x11_display),
        }
    }
}

/// `DISPLAY` as sway sets it for Xwayland: a local display, `:N` or
/// `:N.S`. Anything else, a display over TCP say, is left out.
pub fn x11_display(s: &str) -> Option<String> {
    let rest = s.strip_prefix(':')?;
    let (n, screen) = rest.split_once('.').unwrap_or((rest, "0"));
    let digits = |d: &str| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit());
    (digits(n) && digits(screen)).then(|| s.to_string())
}

/// The environment sway runs in, and so every app it starts.
pub fn env(
    paths: &Paths,
    base_data: Option<&str>,
    base_config: Option<&str>,
) -> Vec<(String, String)> {
    let run = paths.run.to_string_lossy();
    let data = base_data
        .filter(|s| !s.is_empty())
        .unwrap_or("/usr/local/share:/usr/share");
    let conf = base_config.filter(|s| !s.is_empty()).unwrap_or("/etc/xdg");
    let pairs: [(&str, String); 19] = [
        ("LIBSEAT_BACKEND", "noop".into()),
        ("WLR_DRM_DEVICES", CARD.into()),
        ("WLR_RENDERER", "pixman".into()),
        ("WLR_LIBINPUT_NO_DEVICES", "1".into()),
        // Our theme folder first, for GTK; foot and GTK's
        // settings.ini through the config dirs. A user's own files in
        // ~/.config still win.
        ("XDG_DATA_DIRS", format!("{run}/share:{data}")),
        ("XDG_CONFIG_DIRS", format!("{run}/etc:{conf}")),
        ("XCURSOR_THEME", look::CURSOR.into()),
        ("XCURSOR_SIZE", look::CURSOR_SIZE.to_string()),
        // No dconf daemon: GTK apps keep their settings in a keyfile.
        ("GSETTINGS_BACKEND", "keyfile".into()),
        // No accessibility bus or gvfs daemons behind GTK apps.
        ("NO_AT_BRIDGE", "1".into()),
        ("GTK_A11Y", "none".into()),
        ("GIO_USE_VFS", "local".into()),
        ("XDG_SESSION_TYPE", "wayland".into()),
        ("XDG_CURRENT_DESKTOP", "sway:wlroots".into()),
        ("GDK_BACKEND", "wayland".into()),
        ("QT_QPA_PLATFORM", "wayland".into()),
        ("SDL_VIDEODRIVER", "wayland".into()),
        ("MOZ_ENABLE_WAYLAND", "1".into()),
        ("_JAVA_AWT_WM_NONREPARENTING", "1".into()),
    ];
    pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
}

/// The palette, backdrop and mode the device's config names.
pub struct Settings {
    pub palette: Palette,
    pub wallpaper: String,
    pub mode: Mode,
    /// `gh0st.desktop.scale`; None is auto.
    pub scale: Option<u32>,
}

impl Settings {
    pub fn read(config_path: &Path) -> Settings {
        let c = Config::load(config_path);
        Settings {
            palette: theme::named(c.get_str(config::key::PALETTE)),
            wallpaper: c
                .get_str(config::key::WALLPAPER)
                .unwrap_or(config::DEFAULT_WALLPAPER)
                .to_string(),
            mode: Mode::parse(c.get_str(MODE_KEY)),
            scale: gh0st_ui::screen::parse_scale(c.get_str(SCALE_KEY)),
        }
    }
}

/// Draws a built-in wallpaper at the session's size, once per name, palette
/// and size. The user's own picture is the crop they picked for the panel.
fn backdrop(paths: &Paths, s: &Settings) -> Backdrop {
    let colour = Backdrop::Colour(s.palette.bg);
    if s.wallpaper == wallpaper::OWN {
        let dir = paths.config.parent().unwrap_or(Path::new("."));
        let p = wallpaper::picture_path(dir);
        return if p.is_file() {
            Backdrop::Picture(p)
        } else {
            colour
        };
    }
    let (w, h) = s.mode.picture_size();
    let key = format!("{} {} {w}x{h}\n", s.wallpaper, s.palette.name);
    let png = paths.cache.join("wallpaper.png");
    let key_file = paths.cache.join("wallpaper.key");
    if png.is_file() && std::fs::read_to_string(&key_file).is_ok_and(|k| k == key) {
        return Backdrop::Picture(png);
    }
    let Some(pic) = wallpaper::builtin(&s.wallpaper, &s.palette, w as usize, h as usize) else {
        return colour;
    };
    let wrote = std::fs::create_dir_all(&paths.cache)
        .and_then(|_| std::fs::write(&png, wallpaper::encode(&pic)))
        .and_then(|_| std::fs::write(&key_file, &key));
    match wrote {
        Ok(()) => Backdrop::Picture(png),
        Err(_) => colour,
    }
}

/// Writes the look, sway's config, autostart and GTK's GSettings keys.
pub fn prepare(paths: &Paths, s: &Settings) -> io::Result<()> {
    if paths.run.exists() {
        std::fs::remove_dir_all(&paths.run)?;
    }
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&paths.run)?;
    }
    for f in look::files(&s.palette) {
        let p = paths.run.join(&f.path);
        if let Some(dir) = p.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(p, f.body)?;
    }
    let bd = backdrop(paths, s);
    let config = paths.run.join(crate::sway::CONFIG);
    if let Some(dir) = config.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(
        &config,
        crate::sway::config(&s.palette, &paths.run, s.mode, &bd),
    )?;
    std::fs::write(paths.run.join(AUTOSTART), autostart(&paths.run))?;
    let keyfile = paths.home.join(".config/glib-2.0/settings/keyfile");
    let old = std::fs::read_to_string(&keyfile).unwrap_or_default();
    let new = look::merge_keyfile(
        &old,
        look::GSETTINGS_GROUP,
        &look::gsettings(&s.palette),
        true,
    );
    let new = look::merge_keyfile(
        &new,
        look::MOUSEPAD_GROUP,
        &look::mousepad_defaults(),
        false,
    );
    if new != old {
        if let Some(dir) = keyfile.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&keyfile, new)?;
    }
    Ok(())
}

/// A running sway and the lock that keeps a second one from starting.
pub struct Running {
    pub child: std::process::Child,
    pub pid: libc::pid_t,
    _lock: std::fs::File,
}

/// Takes the session lock, writes the look and starts sway in its own
/// group. Fails if a session already runs.
pub fn start(paths: &Paths, s: &Settings) -> io::Result<Running> {
    let lock = lock(paths)?;
    prepare(paths, s)?;
    // Orphans of the session (swaybg, what sway started) come back to us,
    // so none outlives the session.
    gh0st_core::child::become_subreaper();
    let base_data = std::env::var("XDG_DATA_DIRS").ok();
    let base_config = std::env::var("XDG_CONFIG_DIRS").ok();
    let mut cmd = Command::new("sway");
    cmd.arg("-c")
        .arg(paths.run.join(crate::sway::CONFIG))
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("DISPLAY")
        .envs(env(paths, base_data.as_deref(), base_config.as_deref()))
        .stdin(Stdio::null())
        .process_group(0);
    if std::env::var_os("LANG").is_none() {
        cmd.env("LANG", "C.UTF-8");
    }
    // SAFETY: prctl is async-signal-safe; sway ends if we die.
    #[cfg(target_os = "linux")]
    unsafe {
        cmd.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM, 0, 0, 0);
            Ok(())
        });
    }
    let child = cmd.spawn()?;
    let pid = child.id() as libc::pid_t;
    Ok(Running {
        child,
        pid,
        _lock: lock,
    })
}

/// `$XDG_RUNTIME_DIR/gh0st-desktop.lock`, held for the session's life.
fn lock(paths: &Paths) -> io::Result<std::fs::File> {
    let dir = paths.run.parent().unwrap_or(Path::new("/tmp"));
    let f = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("gh0st-desktop.lock"))?;
    use std::os::fd::AsRawFd;
    // SAFETY: flock on a file we just opened.
    if unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        let e = io::Error::last_os_error();
        return Err(if e.kind() == io::ErrorKind::WouldBlock {
            io::Error::other("a desktop session already runs")
        } else {
            e
        });
    }
    Ok(f)
}

/// Runs a session until sway exits or a signal asks it to end, then ends
/// everything it started. Returns sway's exit code.
pub fn run(paths: &Paths) -> io::Result<i32> {
    let s = Settings::read(&paths.config);
    let signals = Signals::install(&[libc::SIGTERM, libc::SIGINT, libc::SIGHUP, libc::SIGCHLD])?;
    let running = start(paths, &s)?;
    let mut child = running.child;
    let sway = running.pid;
    let now = gh0st_core::rt::now_ms;
    let mut code = None;
    let mut deadline: Option<u64> = None;
    let mut killed = false;
    loop {
        reap(sway);
        if code.is_none()
            && let Some(st) = child.try_wait()?
        {
            code = Some(st.code().unwrap_or(1));
            // sway is gone and its apps lost the display. sway starts
            // each in a session of its own, so they are ours now, not in
            // its group: ask each to go.
            signal_all(libc::SIGTERM);
            deadline = Some(now() + GRACE_MS);
            killed = false;
        }
        if code.is_some() && children().is_empty() {
            break;
        }
        if let Some(d) = deadline
            && now() >= d
        {
            if killed {
                // What SIGKILL can't end isn't ours to wait for.
                break;
            }
            if code.is_none() {
                signal_group(sway, libc::SIGKILL);
            } else {
                signal_all(libc::SIGKILL);
            }
            killed = true;
            deadline = Some(now() + GRACE_MS);
        }
        let timeout = deadline.map_or(-1, |d| d.saturating_sub(now()).min(i32::MAX as u64) as i32);
        let mut pfd = libc::pollfd {
            fd: signals.fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one pollfd we own.
        unsafe { libc::poll(&mut pfd, 1, timeout) };
        for sig in signals.drain() {
            if sig != libc::SIGCHLD && code.is_none() && deadline.is_none() {
                signal_group(sway, libc::SIGTERM);
                deadline = Some(now() + GRACE_MS);
            }
        }
    }
    reap(sway);
    Ok(code.unwrap_or(1))
}

pub fn signal_group(pgid: libc::pid_t, sig: libc::c_int) {
    // SAFETY: signalling the group we started.
    unsafe { libc::kill(-pgid, sig) };
}

/// Our direct children: sway, and once orphaned, what it started.
pub fn children() -> Vec<libc::pid_t> {
    let me = std::process::id();
    std::fs::read_to_string(format!("/proc/{me}/task/{me}/children"))
        .unwrap_or_default()
        .split_whitespace()
        .filter_map(|p| p.parse().ok())
        .collect()
}

pub fn signal_all(sig: libc::c_int) {
    for pid in children() {
        // SAFETY: signalling our own child; SIGCONT lets a stopped one act.
        unsafe {
            libc::kill(pid, sig);
            libc::kill(pid, libc::SIGCONT);
        }
    }
}

/// Collects every exited child except sway, whose status `try_wait` reads.
fn reap(sway: libc::pid_t) {
    for pid in children() {
        if pid == sway {
            continue;
        }
        let mut st = 0;
        // SAFETY: reaping our own child, without blocking.
        unsafe { libc::waitpid(pid, &mut st, libc::WNOHANG) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths() -> Paths {
        Paths {
            run: "/run/user/1000/gh0st-desktop".into(),
            cache: "/h/.cache/gh0st-desktop".into(),
            home: "/h".into(),
            config: "/h/.config/cardputerzero/config.json".into(),
        }
    }

    #[test]
    fn mode_parses_and_falls_back() {
        assert_eq!(Mode::parse(None), DEFAULT_MODE);
        assert_eq!(Mode::parse(Some("auto")), Mode::Auto);
        assert_eq!(Mode::parse(Some("1920x1080")), Mode::Fixed(1920, 1080));
        assert_eq!(Mode::parse(Some("99999x1")), DEFAULT_MODE);
        assert_eq!(Mode::parse(Some("big")), DEFAULT_MODE);
    }

    #[test]
    fn autostart_writes_the_sockets_and_x_display_whole() {
        let a = autostart(Path::new("/run/user/1000/gh0st-desktop"));
        assert!(a.contains("'%s\\n%s\\n%s\\n' \"$WAYLAND_DISPLAY\" \"$SWAYSOCK\" \"$DISPLAY\""));
        assert!(a.contains("> '/run/user/1000/gh0st-desktop/display.new' && mv"));
    }

    #[test]
    fn where_reads_what_autostart_wrote() {
        assert_eq!(
            Where::parse("wayland-1\n/run/user/1000/sway-ipc.sock\n:0\n"),
            Where {
                wayland: "wayland-1".into(),
                ipc: Some("/run/user/1000/sway-ipc.sock".into()),
                x11: Some(":0".into()),
            }
        );
        // Without Xwayland sway leaves DISPLAY unset; an older file has
        // two lines.
        for text in ["wayland-1\n/s.sock\n\n", "wayland-1\n/s.sock\n"] {
            let w = Where::parse(text);
            assert_eq!(w.x11, None);
            assert_eq!(w.ipc, Some("/s.sock".into()));
        }
        assert_eq!(Where::parse("wayland-1\n\n").ipc, None);
    }

    #[test]
    fn only_a_local_x_display_is_handed_on() {
        assert_eq!(x11_display(":0").as_deref(), Some(":0"));
        assert_eq!(x11_display(":12").as_deref(), Some(":12"));
        assert_eq!(x11_display(":1.0").as_deref(), Some(":1.0"));
        for bad in [
            "", ":", "0", ":x", ":1.", ":.0", "host:0", "unix:0", ":0 -ac",
        ] {
            assert_eq!(x11_display(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn env_puts_our_folders_first_and_keeps_the_rest() {
        let e = env(&paths(), Some("/opt/share:/usr/share"), None);
        let get = |k: &str| e.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        assert_eq!(
            get("XDG_DATA_DIRS"),
            Some("/run/user/1000/gh0st-desktop/share:/opt/share:/usr/share")
        );
        assert_eq!(
            get("XDG_CONFIG_DIRS"),
            Some("/run/user/1000/gh0st-desktop/etc:/etc/xdg")
        );
        assert_eq!(get("WLR_DRM_DEVICES"), Some(CARD));
        assert_eq!(get("WLR_RENDERER"), Some("pixman"));
        assert_eq!(get("GSETTINGS_BACKEND"), Some("keyfile"));
    }
}
