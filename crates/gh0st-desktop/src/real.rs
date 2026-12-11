//! The TV for real: sway through `session`, its windows, keys and pointer
//! through our Wayland client, and HDMI plugging through uevents. Nothing
//! polls: the page watches the fds `fds` names.

use crate::bar::{Group, Icon, Item, Pick, Win};
use crate::lockscreen::{Act as LockAct, LockScreen};
use crate::menu::Entry;
use crate::panel::{self, Pair};
use crate::session::{self, Mode, Paths, Running, Settings};
use crate::sway;
use crate::topbar::{self, Ask, TopBar};
use crate::tv::{Phase, Tv, Window, WindowId};
use gh0st_app::watch::DirWatch;
use gh0st_core::i18n::{tr, tr_arg, tr_args};
use gh0st_core::{apps, child, config, sandbox};
use gh0st_ui::theme::TV;
use gh0st_wayland::{Change, Client, Pointer, SurfaceId};
use std::ffi::OsString;
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::path::PathBuf;
use std::process::{Command, Stdio};

const DRM: &str = "/sys/class/drm";

pub struct Real {
    paths: Option<Paths>,
    running: Option<Running>,
    /// sway's pid and device apps', until the page adopts them.
    fresh: Vec<i32>,
    /// The run folder, until autostart says where to connect.
    dir: Option<DirWatch>,
    client: Option<Client>,
    /// sway's IPC, for floating and fullscreen.
    ipc: Option<sway::Ipc>,
    display: Option<String>,
    /// Xwayland's display, for the X11 apps it opens.
    x11: Option<String>,
    #[cfg(target_os = "linux")]
    uevents: Option<gh0st_core::status::Watch>,
    connected: bool,
    stopping: bool,
    error: Option<String>,
    /// The device is locked: the session is, as soon as we reach it.
    locked: bool,
    /// Input reached the session lately, or idle is held off.
    active: bool,
    /// The shell's cgroup, where each app gets its own.
    cgroups: Option<sandbox::Cgroups>,
    /// The device's own apps, for showing on the TV.
    apps: Vec<apps::App>,
    /// Device apps on the TV now, each in a window of ours.
    panels: Vec<Panel>,
    /// The window of ours with the keyboard: device keys go to its app.
    focused_panel: Option<SurfaceId>,
    /// How many TV pixels a panel pixel takes, from the mode.
    scale: u32,
    /// The user's scale for apps that lay out on any screen; None is auto.
    app_scale: Option<u32>,
    screen_w: i32,
    /// Device apps' cgroups made this session.
    panel_stems: Vec<String>,
    /// The bar and app menu on the TV.
    topbar: Option<TopBar>,
    /// Links and addresses, for the bar's network, while a session runs.
    #[cfg(target_os = "linux")]
    links: Option<gh0st_core::status::Watch>,
    /// The session's look and size, for the bar.
    palette: gh0st_ui::theme::Palette,
    screen_h: i32,
    h24: bool,
    /// Stop desktop, picked in the TV's menu.
    stop_asked: bool,
    /// Lock, picked under the TV's power button.
    lock_asked: bool,
    /// The device's keys go to the TV, for the bar's marker.
    keys_tv: bool,
    /// The TV's lock screen while the device is locked, and a password
    /// typed on it for the page to send.
    lockscreen: Option<LockScreen>,
    unlock_typed: Option<Vec<u8>>,
    /// Device apps' own icons, read once, by desktop file.
    icons: Vec<(String, std::rc::Rc<gh0st_ui::image::Image>)>,
}

/// A device app on the TV: its pair, its window, its process.
struct Panel {
    pair: Pair,
    window: SurfaceId,
    pid: i32,
    /// Drawn since the window last took a frame.
    dirty: bool,
    /// The link the shell would give it, for the pointer alone: no bar,
    /// keys or home are offered, so it reads its pair's keyboard.
    link: Option<gh0st_core::link::Link>,
    /// It said `hello`: it reads `pointer`.
    linked: bool,
    pointer: panel::Pointer,
}

impl Panel {
    fn tell(&self, events: Vec<gh0st_core::pointer::Event>) {
        if let (Some(l), true) = (&self.link, self.linked) {
            for e in events {
                let m = gh0st_core::link::pointer_message(&e);
                l.send(&m.iter().map(String::as_str).collect::<Vec<_>>());
            }
        }
    }
}

/// The device's apps that can show on the TV: all on home but the Desktop
/// itself.
fn device_apps() -> Vec<apps::App> {
    let c = config::Config::load(&config::default_path());
    // A stock Exec may be relative to the app folder, whatever our cwd.
    let executable =
        |p: &Path| gh0st_core::desktop::is_executable(&Path::new(child::APP_CWD).join(p));
    apps::scan_with(&apps::Dirs::from_env(), &c, executable)
        .into_iter()
        .filter(|a| a.file != "desktop.desktop")
        .collect()
}

/// The command that starts `app` on the TV at `display`, with Xwayland's
/// `x11` display for an X11 app: in its sandbox, in its own cgroup beside
/// the Desktop's, with the session's env. Fails closed: an app expected
/// in its sandbox never starts outside it.
pub fn command(
    paths: &Paths,
    display: &str,
    x11: Option<&str>,
    cgroups: Option<&sandbox::Cgroups>,
    app: &Entry,
) -> Result<Command, String> {
    let runtime = paths
        .run
        .parent()
        .unwrap_or(Path::new("/run"))
        .to_path_buf();
    let base_data = std::env::var("XDG_DATA_DIRS").ok();
    let base_config = std::env::var("XDG_CONFIG_DIRS").ok();
    let env = session::env(paths, base_data.as_deref(), base_config.as_deref());
    let inner: Vec<OsString> = std::iter::once(OsString::from(app.program))
        .chain(
            app.args
                .iter()
                .map(|a| crate::menu::expand_arg(a, &paths.home)),
        )
        .collect();
    let argv = sandboxed(paths, &runtime, display, app, &inner)
        .ok_or_else(|| tr_arg("Couldn't open {app}: no sandbox", "{app}", app.label))?;
    let mut cmd = Command::new(&argv[0]);
    cmd.args(&argv[1..])
        .envs(
            env.into_iter()
                .filter(|(k, _)| !k.starts_with("WLR_") && !k.starts_with("LIBSEAT")),
        )
        .env("WAYLAND_DISPLAY", display)
        .env("PULSE_PROP", format!("gh0st.app={}", app.id))
        // Our link to the shell is ours alone, and sway's IPC runs any
        // command: an app gets neither.
        .env_remove(gh0st_core::link::ENV)
        .env_remove(sway::SOCKET_ENV[0])
        .env_remove(sway::SOCKET_ENV[1])
        .current_dir(&paths.home)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        // A session of its own, as sway starts apps: the Desktop's group
        // signals never reach it.
        .process_group(0);
    if std::env::var_os("LANG").is_none() {
        cmd.env("LANG", "C.UTF-8");
    }
    // An X11 app, VLC say, finds Xwayland's socket in /tmp/.X11-unix.
    match x11 {
        Some(d) => cmd.env("DISPLAY", d),
        None => cmd.env_remove("DISPLAY"),
    };
    if let Some(cg) = cgroups.and_then(|c| c.make(app.id)) {
        join_cgroup(&mut cmd, &cg).map_err(|e| e.to_string())?;
    }
    Ok(cmd)
}

/// The bwrap command for `app` on the TV: the usual sandbox with the
/// user's switches for it, plus the session's socket and look, and none of
/// the device's input or displays.
fn sandboxed(
    paths: &Paths,
    runtime: &Path,
    display: &str,
    app: &Entry,
    inner: &[OsString],
) -> Option<Vec<OsString>> {
    if !Path::new(sandbox::BWRAP).exists() {
        return None;
    }
    let host = sandbox::Host::read(&paths.home, runtime);
    let config = gh0st_core::config::Config::load(&paths.config);
    let grants = grants_for(&config, app.id);
    let user = gh0st_core::notify::user_dir();
    let _ = std::fs::create_dir_all(sandbox::notice_dir(&user, app.id));
    let binds = [runtime.join(display)];
    let ro = [paths.run.clone()];
    let hide = hidden_nodes(Path::new("/dev"));
    let empty = [PathBuf::from("/dev/input")];
    let extra = sandbox::Extra {
        binds: &binds,
        ro_binds: &ro,
        hide: &hide,
        empty: &empty,
        ..sandbox::Extra::default()
    };
    sandbox::argv_with(&host, grants, app.id, &user, inner, &extra)
}

/// What a device app on the TV gets beyond the shell's env.
fn panel_env(stem: &str) -> Vec<(&'static str, String)> {
    vec![
        ("PULSE_PROP", format!("gh0st.app={stem}")),
        // No keys sit under a window: chips say which is theirs.
        ("GH0ST_KEYS", "apart".to_string()),
    ]
}

/// The user's switches for a TV app, by its desktop id, else everything on.
pub fn grants_for(c: &gh0st_core::config::Config, id: &str) -> sandbox::Grants {
    let file = format!("{id}.desktop");
    let get = |leaf: &str| {
        c.get_bool(&gh0st_core::apps::app_key(&file, leaf))
            .unwrap_or(true)
    };
    sandbox::Grants {
        network: get("network"),
        camera: get("camera"),
        mic: get("mic"),
        input: false,
        keyboard: false,
        nettools: false,
        // A TV window has no way to show the password prompt.
        root: false,
    }
}

/// The framebuffers and DRM cards: a window on the TV draws through
/// Wayland, and must not take a display. Symlinks (`fb_lcd`,
/// `cardputer-zero-internal`) are left: bwrap can't mount over one, and
/// the node each names is masked.
pub fn hidden_nodes(dev: &Path) -> Vec<PathBuf> {
    let mut v = Vec::new();
    for (dir, prefix) in [(dev.to_path_buf(), "fb"), (dev.join("dri"), "card")] {
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                let name = e.file_name();
                let name = name.to_string_lossy();
                let link = e.file_type().is_ok_and(|t| t.is_symlink());
                if name.starts_with(prefix) && !link {
                    v.push(dir.join(&*name));
                }
            }
        }
    }
    v.push(dev.join("uinput"));
    v.sort();
    v
}

/// Makes the child join `cgroup` before exec.
fn join_cgroup(cmd: &mut Command, cgroup: &Path) -> std::io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let procs = std::ffi::CString::new(cgroup.join("cgroup.procs").as_os_str().as_bytes())
        .map_err(std::io::Error::other)?;
    // SAFETY: open, write and close are async-signal-safe, and the path was
    // built before the fork. Best effort, as the shell's: an app left out of
    // its cgroup still runs.
    unsafe {
        cmd.pre_exec(move || {
            let fd = libc::open(procs.as_ptr(), libc::O_WRONLY | libc::O_CLOEXEC);
            if fd >= 0 {
                libc::write(fd, b"0".as_ptr().cast(), 1);
                libc::close(fd);
            }
            Ok(())
        });
    }
    Ok(())
}

/// How long without input before the TV counts as not in use: the panel's
/// dark time, or a minute when the panel never goes dark.
fn idle_ms() -> u32 {
    let c = gh0st_core::config::Config::load(&gh0st_core::config::default_path());
    c.dark_ms().unwrap_or(60_000).clamp(10_000, 3_600_000) as u32
}

/// Whether a display is on an HDMI connector of the HDMI card.
pub fn hdmi_connected(drm: &Path) -> bool {
    let Ok(rd) = std::fs::read_dir(drm) else {
        return false;
    };
    rd.flatten().any(|e| {
        let name = e.file_name();
        let name = name.to_string_lossy();
        name.starts_with("card0-HDMI")
            && std::fs::read_to_string(e.path().join("status"))
                .is_ok_and(|s| s.trim() == "connected")
    })
}

impl Real {
    pub fn new() -> Real {
        let paths = Paths::from_env().ok();
        Real {
            error: paths
                .is_none()
                .then(|| "No runtime folder: is the session bus up?".to_string()),
            paths,
            running: None,
            fresh: Vec::new(),
            dir: None,
            client: None,
            ipc: None,
            display: None,
            x11: None,
            #[cfg(target_os = "linux")]
            uevents: gh0st_core::status::Watch::uevents().ok(),
            connected: hdmi_connected(Path::new(DRM)),
            stopping: false,
            locked: false,
            active: false,
            cgroups: sandbox::Cgroups::of_shell(),
            apps: device_apps(),
            panels: Vec::new(),
            focused_panel: None,
            scale: 3,
            app_scale: None,
            screen_w: 1280,
            panel_stems: Vec::new(),
            topbar: None,
            #[cfg(target_os = "linux")]
            links: None,
            palette: gh0st_ui::theme::named(None),
            screen_h: 720,
            h24: true,
            stop_asked: false,
            lock_asked: false,
            keys_tv: false,
            lockscreen: None,
            unlock_typed: None,
            icons: Vec::new(),
        }
    }

    /// The bar says an app is opening until its window comes.
    fn show_opening(&mut self, label: &str) {
        if let (Some(t), Some(c)) = (self.topbar.as_mut(), self.client.as_mut()) {
            t.opening(label);
            t.draw(c);
        }
    }

    /// The bar's windows and status, now.
    fn refresh_bar(&mut self) {
        let h24 = self.h24;
        if let (Some(t), Some(c)) = (self.topbar.as_mut(), self.client.as_mut()) {
            // sway's tree when its IPC is up; Wayland's list when not.
            if self.ipc.is_none() {
                let ws = c.windows();
                t.set_windows(c, &ws);
            }
            t.set_status(topbar::status(h24));
            t.draw(c);
        }
    }

    /// A device app's picture for the menu: its own icon, read once, or
    /// its symbol.
    fn app_icon(&mut self, a: &apps::App) -> Icon {
        match &a.icon {
            apps::IconRef::Symbol(s) => Icon::Symbol(s.clone()),
            apps::IconRef::Path(p) => {
                if let Some((_, i)) = self.icons.iter().find(|(f, _)| *f == a.file) {
                    return Icon::Picture(i.clone());
                }
                match gh0st_ui::image::Image::load_png(p, TV.app_icon as u32) {
                    Ok(mut img) => {
                        img.round(TV.radius / 2);
                        let img = std::rc::Rc::new(img);
                        self.icons.push((a.file.clone(), img.clone()));
                        Icon::Picture(img)
                    }
                    Err(_) => "monitor".into(),
                }
            }
            apps::IconRef::None => "monitor".into(),
        }
    }

    /// The app menu's rows: the desktop's apps, then the device's.
    fn menu_groups(&mut self) -> Vec<Group> {
        let desktop = crate::menu::installed(Path::new("/"))
            .into_iter()
            .map(|e| Item {
                label: gh0st_core::i18n::tr(e.label).into(),
                icon: crate::menu::icon_for("", e.program).into(),
                pick: Pick::Desktop(e.id),
            })
            .collect();
        let apps = self.apps.clone();
        let device = apps
            .iter()
            .map(|a| Item {
                label: a.display_name().to_string(),
                icon: self.app_icon(a),
                pick: Pick::Device(a.file.clone()),
            })
            .collect();
        vec![
            Group {
                title: "Desktop",
                items: desktop,
                folded: false,
            },
            Group {
                title: "Device",
                items: device,
                // The desktop's apps first; the device's one row away.
                folded: true,
            },
        ]
    }

    /// Does what the bar or the menu asked.
    fn ask(&mut self, a: Ask) {
        match a {
            Ask::Menu => {
                let groups = self.menu_groups();
                if let (Some(t), Some(c)) = (self.topbar.as_mut(), self.client.as_mut()) {
                    t.toggle_menu(c, groups);
                    // Sends the requests: from an IPC key nothing else would.
                    t.draw(c);
                }
            }
            Ask::Focus(Win::Con(id)) => self.on_con(id, "focus"),
            Ask::Close(Win::Con(id)) => self.on_con(id, "kill"),
            Ask::Float(Win::Con(id)) => self.on_con(id, "floating toggle"),
            Ask::Fullscreen(Win::Con(id)) => self.on_con(id, "fullscreen toggle"),
            Ask::Focus(Win::Handle(id)) => self.with_client(|c| c.activate(id)),
            Ask::Close(Win::Handle(id)) => self.with_client(|c| c.close(id)),
            Ask::Float(Win::Handle(id)) => self.on_window(id, "floating toggle"),
            Ask::Fullscreen(Win::Handle(id)) => self.on_window(id, "fullscreen toggle"),
            Ask::MoveTo(Win::Con(id), n) => {
                self.on_con(id, &format!("move container to workspace number {n}"))
            }
            // Wayland's list knows no workspaces.
            Ask::MoveTo(Win::Handle(_), _) => {}
            Ask::Workspace(n) => self.sway(&format!("workspace number {n}")),
            Ask::LayoutNext => self.sway("layout toggle splith stacking tabbed"),
            Ask::Layout(l) => self.sway(&format!("layout {}", l.sway())),
            Ask::Lock => self.lock_asked = true,
            Ask::Open(Pick::Desktop(id)) => {
                let app = crate::menu::installed(Path::new("/"))
                    .into_iter()
                    .find(|e| e.id == id);
                if let Some(app) = app
                    && let Err(e) = self.launch(&app)
                {
                    self.error = Some(e);
                }
            }
            Ask::Open(Pick::Device(file)) => {
                if let Err(e) = self.launch_device(&file) {
                    self.error = Some(e);
                }
            }
            Ask::Open(Pick::Stop) => self.stop_asked = true,
            // The bar turns these into Focus, Float, Fullscreen and Close.
            Ask::Open(
                Pick::Window(_)
                | Pick::Float
                | Pick::Fullscreen
                | Pick::CloseWindow
                | Pick::Unfold(_),
            ) => {}
        }
    }

    /// The lock screen on each output, once the session is locked: the
    /// time, and a field a keyboard on the TV types the password into.
    fn show_lock_screen(&mut self) {
        let Some(c) = self.client.as_mut() else {
            return;
        };
        if !c.lock_surfaces().is_empty() || c.lock_screens().is_err() {
            return;
        }
        let password = self
            .paths
            .as_ref()
            .is_none_or(|p| gh0st_core::config::Config::load(&p.config).lock_password());
        self.lockscreen = Some(LockScreen::new(
            password,
            gh0st_core::rt::clock_text(self.h24).0,
            gh0st_core::rt::date_text(),
        ));
        let _ = c.send_now();
    }

    /// The lock screen into each lock surface that can take a frame: black,
    /// the card in the middle.
    fn draw_lock_screens(&mut self) {
        let (Some(c), Some(l)) = (self.client.as_mut(), self.lockscreen.as_ref()) else {
            return;
        };
        let (cw, ch) = crate::lockscreen::CARD;
        let mut card = gh0st_ui::canvas::Canvas::new(cw, ch);
        l.draw(&mut card, &gh0st_ui::theme::Theme::new(self.palette));
        for id in c.lock_surfaces() {
            let Some((w, h)) = c.surface_size(id) else {
                continue;
            };
            let Some(frame) = c.window_frame(id) else {
                continue;
            };
            frame.fill(0);
            let (w, h) = (w as i32, h as i32);
            let (x0, y0) = ((w - cw).max(0) / 2, (h - ch).max(0) / 2);
            for y in 0..ch.min(h) {
                let row = &card.pixels()[(y * cw) as usize..((y + 1) * cw) as usize];
                let at = ((y0 + y) * w + x0) as usize;
                let n = cw.min(w) as usize;
                crate::topbar::widen(&row[..n], &mut frame[at..at + n]);
            }
            let _ = c.present(id, 0..h as u32);
        }
        let _ = c.send_now();
    }

    /// Draws a device app's panel into its window, if the window can take
    /// a frame now; else it waits for `WindowFree`.
    fn draw_panel(&mut self, w: SurfaceId) {
        let (Some(c), Some(p)) = (
            self.client.as_mut(),
            self.panels.iter_mut().find(|p| p.window == w),
        ) else {
            return;
        };
        if !p.dirty {
            return;
        }
        let Some((dw, dh)) = c.surface_size(w) else {
            return;
        };
        if let Some(frame) = c.window_frame(w) {
            panel::draw(p.pair.pixels(), p.pair.w, p.pair.h, frame, dw, dh);
            if c.present(w, 0..dh).is_ok() {
                p.dirty = false;
            }
            let _ = c.send_now();
        }
    }

    /// A device app's window closed: its app goes, and the pair with it.
    fn end_panel(&mut self, w: SurfaceId) {
        let Some(i) = self.panels.iter().position(|p| p.window == w) else {
            return;
        };
        let mut p = self.panels.remove(i);
        let held = p.pointer.cancel();
        p.tell(held.into_iter().collect());
        if p.pid > 0 {
            child::terminate(p.pid);
        }
        if let Some(c) = &mut self.client {
            let _ = c.close_window(w);
            let _ = c.send_now();
        }
        if self.focused_panel == Some(w) {
            self.focused_panel = None;
        }
    }

    /// Runs a sway command on window `id`. Wayland names windows by
    /// handle and sway by its own id, so the window takes focus first, and
    /// a round trip makes sure sway has it before the command arrives.
    /// Runs a sway command.
    fn sway(&mut self, cmd: &str) {
        if let Some(i) = &mut self.ipc
            && i.command(cmd).is_err()
        {
            self.ipc = None;
        }
    }

    /// Runs a sway command on container `id`.
    fn on_con(&mut self, id: crate::tree::ConId, cmd: &str) {
        if let Some(i) = &mut self.ipc
            && i.command(&format!("[con_id={}] {cmd}", id.0)).is_err()
        {
            self.ipc = None;
        }
    }

    fn on_window(&mut self, id: WindowId, cmd: &str) {
        self.with_client(|c| {
            c.activate(id)?;
            c.roundtrip()
        });
        if let Some(i) = &mut self.ipc
            && i.command(cmd).is_err()
        {
            self.ipc = None;
        }
    }

    /// Connects once autostart has written where: the display's name,
    /// sway's IPC socket and Xwayland's display.
    fn try_connect(&mut self) {
        let (Some(paths), None) = (&self.paths, &self.client) else {
            return;
        };
        let Ok(text) = std::fs::read_to_string(paths.run.join(session::DISPLAY_FILE)) else {
            return;
        };
        let session::Where {
            wayland: name,
            ipc,
            x11,
        } = session::Where::parse(&text);
        let Some(runtime) = paths.run.parent() else {
            return;
        };
        match Client::connect(&runtime.join(&name)) {
            Ok(c) => {
                self.client = Some(c);
                self.ipc = ipc.and_then(|p| sway::Ipc::connect(&p).ok());
                if let Some(i) = &mut self.ipc
                    && i.watch().is_err()
                {
                    self.ipc = None;
                }
                let s = Settings::read(&paths.config);
                self.palette = s.palette;
                self.h24 = gh0st_core::config::Config::load(&paths.config).clock_24h();
                let theme = gh0st_ui::theme::Theme::new(self.palette);
                let screen_h = self.screen_h;
                self.topbar = self
                    .client
                    .as_mut()
                    .and_then(|c| TopBar::open(c, theme, screen_h));
                if let Some(t) = self.topbar.as_mut() {
                    t.set_keys_on_tv(Some(self.keys_tv));
                }
                #[cfg(target_os = "linux")]
                {
                    self.links = gh0st_core::status::Watch::links().ok();
                }
                self.refresh_bar();
                self.display = Some(name);
                self.x11 = x11;
                self.dir = None;
                // Just started: in use until idle for the panel's dark time.
                self.active = true;
                let ms = idle_ms();
                self.with_client(|c| c.watch_idle(ms));
                if self.locked {
                    self.with_client(|c| c.lock());
                    self.show_lock_screen();
                }
            }
            Err(e) => self.error = Some(tr_arg("Can't reach the desktop: {e}", "{e}", e)),
        }
    }

    /// Drops the TV apps' cgroups that are empty: after a session, and
    /// before the next in case one was left. The kernel refuses one that
    /// still holds a process.
    fn sweep_cgroups(&self) {
        if let Some(c) = &self.cgroups {
            for a in crate::menu::APPS {
                c.remove(a.id);
            }
            for s in &self.panel_stems {
                c.remove(s);
            }
        }
    }

    /// Sends what waits, and reads what came; a dead connection is
    /// dropped, and sway's exit follows. True if anything changed.
    fn flush(&mut self) -> bool {
        let changes = match self.client.as_mut().map(|c| c.dispatch()) {
            None => return false,
            Some(Ok(changes)) => changes,
            Some(Err(_)) => {
                self.client = None;
                self.ipc = None;
                self.topbar = None;
                self.active = false;
                self.panels.clear();
                self.focused_panel = None;
                return true;
            }
        };
        let mut shown = false;
        let mut asks = Vec::new();
        for ch in changes {
            if let (Some(t), Some(c)) = (self.topbar.as_mut(), self.client.as_mut())
                && let Some(a) = t.change(c, &ch)
            {
                asks.extend(a);
                continue;
            }
            match ch {
                Change::Idle(idle) => {
                    self.active = !idle;
                    shown = true;
                }
                Change::WindowReady(w) | Change::WindowFree(w)
                    if self
                        .client
                        .as_ref()
                        .is_some_and(|c| c.lock_surfaces().contains(&w)) =>
                {
                    self.draw_lock_screens();
                }
                // Ready again at a new size: the whole picture again.
                Change::WindowReady(w) => {
                    if let Some(p) = self.panels.iter_mut().find(|p| p.window == w) {
                        p.dirty = true;
                    }
                    self.draw_panel(w);
                }
                Change::WindowFree(w) => self.draw_panel(w),
                Change::WindowClosed(w) => {
                    self.end_panel(w);
                    shown = true;
                }
                Change::WindowFocus(w, on) => {
                    if on {
                        self.focused_panel = Some(w);
                    } else if self.focused_panel == Some(w) {
                        self.focused_panel = None;
                    }
                }
                // Keys into the menu while it is open, or into a device
                // app's window.
                // Locked: keys on the TV type into its lock screen, and
                // nothing else hears them.
                Change::WindowKey(code, down) if self.lockscreen.is_some() => {
                    let act = self.lockscreen.as_mut().map(|l| l.key(code, down));
                    match act {
                        Some(LockAct::Submit(pw)) => {
                            if let Some(mut old) = self.unlock_typed.replace(pw) {
                                old.fill(0);
                            }
                            self.draw_lock_screens();
                            shown = true;
                        }
                        Some(LockAct::Redraw) => self.draw_lock_screens(),
                        _ => {}
                    }
                }
                Change::WindowKey(code, down) => {
                    if let (Some(t), Some(c)) = (self.topbar.as_mut(), self.client.as_mut())
                        && t.key(c, code, down, &mut asks)
                    {
                        continue;
                    }
                    if let Some(p) = self
                        .focused_panel
                        .and_then(|w| self.panels.iter().find(|p| p.window == w))
                    {
                        p.pair.key(code, down as i32);
                    }
                }
                Change::Pointer(w, ev) if self.panels.iter().any(|p| p.window == w) => {
                    let size = self.client.as_ref().and_then(|c| c.surface_size(w));
                    if let (Some(p), Some(win)) =
                        (self.panels.iter_mut().find(|p| p.window == w), size)
                    {
                        let panel = (p.pair.w, p.pair.h);
                        let out = match ev {
                            Pointer::Enter { x, y } | Pointer::Motion { x, y } => {
                                p.pointer.moved(x, y, panel, win);
                                Vec::new()
                            }
                            Pointer::Leave => {
                                p.pointer.left();
                                p.pointer.flush()
                            }
                            Pointer::Button { button, down } => p.pointer.button(button, down),
                            Pointer::Scroll(v) => p.pointer.scroll(v),
                        };
                        p.tell(out);
                    }
                }
                Change::Windows => {
                    if self.ipc.is_none()
                        && let (Some(t), Some(c)) = (self.topbar.as_mut(), self.client.as_mut())
                    {
                        let ws = c.windows();
                        t.set_windows(c, &ws);
                        t.draw(c);
                    }
                    shown = true;
                }
                _ => shown = true,
            }
        }
        // Moves go once a batch, after the events that made them.
        for p in &mut self.panels {
            let moved = p.pointer.flush();
            p.tell(moved);
        }
        for a in asks {
            self.ask(a);
            shown = true;
        }
        shown
    }

    fn with_client(&mut self, f: impl FnOnce(&mut Client) -> gh0st_wayland::Result<()>) {
        if let Some(c) = &mut self.client {
            let _ = f(c);
        }
        self.flush();
    }
}

impl Default for Real {
    fn default() -> Real {
        Real::new()
    }
}

/// However the app ends without `stop` (a sim whose script ran out), the
/// session and the device apps it started end with it. sway would go by
/// its death signal; device apps have none.
impl Drop for Real {
    fn drop(&mut self) {
        if (self.running.is_some() && !self.stopping) || !self.panels.is_empty() {
            self.stop();
        }
    }
}

impl Tv for Real {
    fn phase(&self) -> Phase {
        if self.stopping {
            Phase::Stopping
        } else if self.client.is_some() {
            Phase::On
        } else if self.running.is_some() {
            Phase::Starting
        } else if self.connected {
            Phase::Off
        } else {
            Phase::Unplugged
        }
    }

    fn windows(&self) -> Vec<Window> {
        self.client
            .as_ref()
            .map(|c| c.windows())
            .unwrap_or_default()
    }

    fn error(&self) -> Option<String> {
        self.error.clone()
    }

    fn start(&mut self, mode: Mode) {
        let Some(paths) = self.paths.clone() else {
            return;
        };
        if self.running.is_some() {
            return;
        }
        self.sweep_cgroups();
        self.error = None;
        self.apps = device_apps();
        self.scale = match mode {
            Mode::Fixed(w, h) => panel::scale_for(w, h),
            Mode::Auto => 3,
        };
        self.screen_h = match mode {
            Mode::Fixed(_, h) => h as i32,
            Mode::Auto => 1080,
        };
        self.screen_w = match mode {
            Mode::Fixed(w, _) => w as i32,
            Mode::Auto => 1920,
        };
        let mut s = Settings::read(&paths.config);
        self.app_scale = s.scale;
        s.mode = mode;
        match session::start(&paths, &s) {
            Ok(r) => {
                self.fresh.push(r.pid);
                self.running = Some(r);
                self.dir = DirWatch::new(&paths.run).ok();
                self.try_connect();
            }
            Err(e) => self.error = Some(tr_arg("The desktop didn't start: {e}", "{e}", e)),
        }
    }

    fn stop(&mut self) {
        if std::env::var_os("GH0ST_LOG").is_some() {
            let pids: Vec<i32> = self.panels.iter().map(|p| p.pid).collect();
            eprintln!("gh0st-desktop: stopping, device apps {pids:?}");
        }
        // Device apps draw on their panels, not through sway: they don't
        // end with it, so they are ended here.
        for w in self.panels.iter().map(|p| p.window).collect::<Vec<_>>() {
            self.end_panel(w);
        }
        let Some(r) = &self.running else {
            return;
        };
        let pid = r.pid;
        self.release_keys();
        self.client = None;
        self.ipc = None;
        self.topbar = None;
        #[cfg(target_os = "linux")]
        {
            self.links = None;
        }
        self.active = false;
        self.dir = None;
        self.stopping = true;
        session::signal_group(pid, libc::SIGTERM);
    }

    fn take_pids(&mut self) -> Vec<i32> {
        std::mem::take(&mut self.fresh)
    }

    fn exited(&mut self, pid: i32) -> bool {
        if let Some(i) = self.panels.iter().position(|p| p.pid == pid) {
            let w = self.panels[i].window;
            // The app left its window: the window goes too.
            self.panels[i].pid = 0;
            self.end_panel(w);
            self.sweep_cgroups();
            return false;
        }
        if self.running.as_ref().is_none_or(|r| r.pid != pid) {
            // A device app that stop ended: its cgroup may be empty now.
            self.sweep_cgroups();
            return false;
        }
        for p in self.panels.drain(..) {
            child::terminate(p.pid);
        }
        self.focused_panel = None;
        if !self.stopping && self.error.is_none() && self.client.is_none() {
            self.error = Some(tr("The desktop ended as it started.").into());
        }
        self.running = None;
        self.client = None;
        self.ipc = None;
        self.topbar = None;
        #[cfg(target_os = "linux")]
        {
            self.links = None;
        }
        self.dir = None;
        self.display = None;
        self.x11 = None;
        self.stopping = false;
        // sway started each app in a session of its own; as our orphans
        // they are ours to end.
        session::signal_all(libc::SIGTERM);
        true
    }

    fn finish(&mut self, grace_ms: u64) {
        if let Some(pid) = self.running.as_ref().map(|r| r.pid) {
            let end = std::time::Instant::now() + std::time::Duration::from_millis(grace_ms);
            loop {
                let mut status = 0;
                // SAFETY: waitpid(2) on sway, our own child. The poll loop
                // has stopped, so nothing else reaps it.
                let r = unsafe { libc::waitpid(pid, &mut status, libc::WNOHANG) };
                if r != 0 {
                    self.exited(pid);
                    break;
                }
                if std::time::Instant::now() >= end {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
        self.kill_rest();
    }

    fn kill_rest(&mut self) {
        if let Some(r) = &self.running {
            session::signal_group(r.pid, libc::SIGKILL);
        }
        session::signal_all(libc::SIGKILL);
        self.sweep_cgroups();
    }

    fn launch(&mut self, app: &Entry) -> Result<(), String> {
        let (Some(paths), Some(display)) = (&self.paths, &self.display) else {
            return Err("The desktop isn't up.".into());
        };
        let mut cmd = command(
            paths,
            display,
            self.x11.as_deref(),
            self.cgroups.as_ref(),
            app,
        )?;
        cmd.spawn().map_err(|e| {
            tr_args(
                "{app} didn't start: {error}",
                &[("{app}", app.label), ("{error}", &e.to_string())],
            )
        })?;
        self.show_opening(app.label);
        Ok(())
    }

    fn device_apps(&self) -> Vec<(String, String)> {
        self.apps
            .iter()
            .map(|a| (a.file.clone(), a.display_name().to_string()))
            .collect()
    }

    fn launch_device(&mut self, file: &str) -> Result<(), String> {
        let (Some(paths), true) = (self.paths.clone(), self.client.is_some()) else {
            return Err("The desktop isn't up.".into());
        };
        let app = self
            .apps
            .iter()
            .find(|a| a.file == file)
            .cloned()
            .ok_or_else(|| tr("That app is gone.").to_string())?;
        // An app that lays out on any screen gets a panel of its window's
        // size at the user's scale; any other, the device's.
        let fit = app.entry.any_screen.then(|| {
            let (w, h) = panel::space(self.screen_w as u32, self.screen_h as u32);
            gh0st_ui::screen::fit(w, h, self.app_scale)
        });
        let pair = Pair::open_sized(fit.map(|f| (f.w, f.h))).map_err(|e| {
            tr_arg(
                "No virtual panel: {error}",
                "{error}",
                gh0st_core::i18n::diagnostic(&e.to_string()),
            )
        })?;
        let c = config::Config::load(&paths.config);
        let terminal = c
            .get_str(config::key::TERMINAL)
            .unwrap_or(child::DEFAULT_TERMINAL)
            .to_string();
        let inner = child::argv(&app, &terminal, &[]);
        let stem = app
            .file
            .strip_suffix(".desktop")
            .unwrap_or(&app.file)
            .to_string();
        let runtime = paths
            .run
            .parent()
            .unwrap_or(Path::new("/run"))
            .to_path_buf();
        let iso = apps::isolation(&c, &app, apps::taken_out(&app));
        let fb = pair.fb.to_string_lossy().into_owned();
        let event = pair.event.to_string_lossy().into_owned();
        // In its sandbox the pair stands where the device's own are; outside
        // it (ours, which read the env), the env names the pair.
        let (argv, dev_fb, dev_kb) = if iso.sandbox {
            if !Path::new(sandbox::BWRAP).exists() {
                return Err(tr_arg(
                    "Couldn't open {app}: no sandbox",
                    "{app}",
                    app.display_name(),
                ));
            }
            let l = panel::layout(
                &pair.fb,
                &pair.event,
                &panel::keyboard_node(),
                hidden_nodes(Path::new("/dev")),
            );
            let host = sandbox::Host::read(&paths.home, &runtime);
            let user = gh0st_core::notify::user_dir();
            let _ = std::fs::create_dir_all(sandbox::notice_dir(&user, &stem));
            let extra = sandbox::Extra {
                hide: &l.hide,
                empty: &l.empty,
                dirs: &l.dirs,
                devices: &l.devices,
                symlinks: &l.symlinks,
                ..sandbox::Extra::default()
            };
            let a = sandbox::argv_with(&host, iso.grants, &stem, &user, &inner, &extra)
                .ok_or_else(|| {
                    tr_arg(
                        "Couldn't open {app}: no sandbox",
                        "{app}",
                        app.display_name(),
                    )
                })?;
            (
                a,
                "/dev/fb_lcd".to_string(),
                panel::KEYBOARD_BY_PATH.to_string(),
            )
        } else {
            (inner, fb, event)
        };
        let cgroup = self.cgroups.as_ref().and_then(|g| g.make(&stem));
        if cgroup.is_some() && !self.panel_stems.contains(&stem) {
            self.panel_stems.push(stem.clone());
        }
        let dev = child::Devices {
            fb: &dev_fb,
            keyboard: &dev_kb,
            keymap: gh0st_core::keys::SYM_MAP_PATH,
        };
        let extra = child::Extra {
            cgroup: cgroup.as_deref(),
            env: panel_env(&stem),
            keep_fd: None,
            // Killed outright, the Desktop can't end its device apps: the
            // kernel does.
            parent_death: Some(libc::SIGTERM),
        };
        // Only an app this OS can speak to gets a link.
        let (link, app_end) = match gh0st_core::link::for_sdk(app.entry.sdk)
            .map(|_| gh0st_core::link::Link::pair())
        {
            Some(Ok((l, a))) => (Some(l), Some(a)),
            _ => (None, None),
        };
        let spawned = child::spawn_with(
            &argv,
            &dev,
            false,
            app_end.as_ref().map(|f| f.as_raw_fd()),
            &extra,
        );
        // The app holds its own copy now.
        drop(app_end);
        let pid = spawned.map_err(|e| {
            tr_args(
                "{app} didn't start: {error}",
                &[("{app}", app.display_name()), ("{error}", &e.to_string())],
            )
        })?;
        if let (Some(l), Some(s)) = (&link, gh0st_core::link::for_sdk(app.entry.sdk)) {
            let v = s.link.to_string();
            l.send(&["hello", &v, gh0st_core::link::OFFERS_POINTER]);
        }
        // The panel it got: a module too old to size one gives the device's.
        let (pw, ph) = (pair.w, pair.h);
        let s = match fit {
            Some(f) if (pw, ph) == (f.w, f.h) => f.scale,
            _ => self.scale,
        };
        let opened = self.client.as_mut().map(|c| {
            c.open_window(
                app.display_name(),
                &format!("gh0st-panel-{stem}"),
                (pw * s, ph * s),
                (pw, ph),
            )
        });
        let window = match opened {
            Some(Ok(w)) => w,
            _ => {
                child::terminate(pid);
                return Err(tr("The desktop can't make windows.").into());
            }
        };
        self.panels.push(Panel {
            pair,
            window,
            pid,
            dirty: true,
            link,
            linked: false,
            pointer: panel::Pointer::default(),
        });
        self.fresh.push(pid);
        self.show_opening(app.display_name());
        self.flush();
        Ok(())
    }

    fn panel_focused(&self) -> bool {
        self.focused_panel.is_some()
    }

    fn panel_key(&mut self, code: u16, down: bool) {
        if let Some(p) = self
            .focused_panel
            .and_then(|w| self.panels.iter().find(|p| p.window == w))
        {
            p.pair.key(code, down as i32);
        }
    }

    fn focus(&mut self, id: WindowId) {
        self.with_client(|c| c.activate(id));
    }

    fn close(&mut self, id: WindowId) {
        self.with_client(|c| c.close(id));
    }

    fn float(&mut self, id: WindowId) {
        self.on_window(id, "floating toggle");
    }

    fn fullscreen(&mut self, id: WindowId) {
        self.on_window(id, "fullscreen toggle");
    }

    fn key(&mut self, code: u16, down: bool) {
        self.with_client(|c| c.key(code, down));
    }

    fn release_keys(&mut self) {
        self.with_client(|c| c.release_keys());
    }

    fn shift_held(&self) -> bool {
        self.client
            .as_ref()
            .is_some_and(|c| c.held_keys().iter().any(|&k| k == 42 || k == 54))
    }

    fn pointer_move(&mut self, dx: f64, dy: f64) {
        self.with_client(|c| c.pointer_move(dx, dy));
    }

    fn pointer_button(&mut self, button: u32, down: bool) {
        self.with_client(|c| c.pointer_button(button, down));
    }

    fn pointer_scroll(&mut self, notches: i32) {
        self.with_client(|c| c.pointer_scroll(false, notches));
    }

    fn set_power(&mut self, on: bool) {
        self.with_client(|c| c.set_power(on));
    }

    fn in_use(&self) -> bool {
        self.client.is_some() && self.active
    }

    fn lock(&mut self, locked: bool) {
        self.locked = locked;
        if locked {
            self.with_client(|c| c.release_keys().and_then(|_| c.lock()));
            self.show_lock_screen();
        } else {
            self.lockscreen = None;
            if let Some(mut pw) = self.unlock_typed.take() {
                pw.fill(0);
            }
            self.with_client(|c| c.unlock());
        }
    }

    fn take_unlock(&mut self) -> Option<Vec<u8>> {
        self.unlock_typed.take()
    }

    fn unlock_refused(&mut self, wait_ms: u64) {
        if let Some(l) = self.lockscreen.as_mut() {
            l.refused(wait_ms);
        }
        self.draw_lock_screens();
    }

    fn tick(&mut self) {
        if let Some(t) = self.topbar.as_mut() {
            t.expire();
        }
        if let Some(l) = self.lockscreen.as_mut() {
            l.clock = gh0st_core::rt::clock_text(self.h24).0;
            l.date = gh0st_core::rt::date_text();
            self.draw_lock_screens();
        }
        self.refresh_bar();
    }

    fn take_stop(&mut self) -> bool {
        std::mem::take(&mut self.stop_asked)
    }

    fn keys_on_tv(&mut self, on: bool) {
        self.keys_tv = on;
        if let (Some(t), Some(c)) = (self.topbar.as_mut(), self.client.as_mut()) {
            t.set_keys_on_tv(Some(on));
            t.draw(c);
        }
    }

    fn take_lock(&mut self) -> bool {
        std::mem::take(&mut self.lock_asked)
    }

    fn fds(&self) -> Vec<RawFd> {
        let mut v = Vec::new();
        #[cfg(target_os = "linux")]
        if let Some(u) = &self.uevents {
            v.push(u.fd());
        }
        if let Some(d) = &self.dir {
            v.push(d.fd());
        }
        if let Some(c) = &self.client {
            v.push(c.fd());
        }
        if let Some(i) = &self.ipc {
            v.push(i.fd());
        }
        #[cfg(target_os = "linux")]
        if let Some(l) = &self.links {
            v.push(l.fd());
        }
        v.extend(self.panels.iter().map(|p| p.pair.fd()));
        v.extend(
            self.panels
                .iter()
                .filter_map(|p| p.link.as_ref().map(|l| l.fd())),
        );
        v
    }

    fn ready(&mut self, fd: RawFd) -> bool {
        #[cfg(target_os = "linux")]
        if let Some(u) = &self.uevents
            && u.fd() == fd
        {
            u.drain();
            let was = self.connected;
            self.connected = hdmi_connected(Path::new(DRM));
            // A charger or the battery: the bar shows it.
            self.refresh_bar();
            return was != self.connected;
        }
        #[cfg(target_os = "linux")]
        if let Some(l) = &self.links
            && l.fd() == fd
        {
            l.drain();
            self.refresh_bar();
            return false;
        }
        if let Some(d) = &self.dir
            && d.fd() == fd
        {
            d.changes();
            self.try_connect();
            return true;
        }
        if self.client.as_ref().is_some_and(|c| c.fd() == fd) {
            return self.flush();
        }
        if let Some(i) = &mut self.ipc
            && i.fd() == fd
        {
            // Replies to our commands, and our keys: `nop gh0st menu`.
            // sway gone ends with the client.
            match i.read() {
                Ok(events) => {
                    for e in events {
                        match e {
                            sway::Event::Binding(w) if w == "menu" => self.ask(Ask::Menu),
                            sway::Event::Binding(w) if w == "window" => {
                                if let (Some(t), Some(c)) =
                                    (self.topbar.as_mut(), self.client.as_mut())
                                {
                                    t.window_menu(c);
                                }
                            }
                            sway::Event::Binding(_) => {}
                            sway::Event::Tree(tree) => {
                                if let (Some(t), Some(c)) =
                                    (self.topbar.as_mut(), self.client.as_mut())
                                {
                                    t.set_tree(c, &tree);
                                    t.draw(c);
                                }
                            }
                        }
                    }
                }
                // Back to Wayland's list of windows.
                Err(_) => {
                    self.ipc = None;
                    self.refresh_bar();
                }
            }
            return false;
        }
        if let Some(p) = self
            .panels
            .iter_mut()
            .find(|p| p.link.as_ref().is_some_and(|l| l.fd() == fd))
        {
            // Only its hello matters: the rest asks a shell for what the
            // TV has no place for.
            if let Some(l) = &p.link {
                while let Some(m) = l.recv() {
                    if m.first().is_some_and(|v| v == "hello") {
                        p.linked = true;
                    }
                }
                if l.closed() {
                    p.link = None;
                }
            }
            return false;
        }
        if let Some(i) = self.panels.iter().position(|p| p.pair.fd() == fd) {
            if self.panels[i].pair.damage().is_some() {
                self.panels[i].dirty = true;
                let w = self.panels[i].window;
                self.draw_panel(w);
            }
            return false;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_app_on_the_tv_has_its_keys_apart() {
        let env = panel_env("gh0st-text");
        assert!(env.contains(&("GH0ST_KEYS", "apart".into())));
    }

    #[test]
    fn windows_on_the_tv_get_no_display_or_uinput() {
        let d = std::env::temp_dir().join(format!("gh0st-desktop-dev-{}", std::process::id()));
        std::fs::create_dir_all(d.join("dri")).unwrap();
        for f in [
            "fb0",
            "fb1",
            "null",
            "dri/card0",
            "dri/card1",
            "dri/renderD128",
        ] {
            std::fs::write(d.join(f), "").unwrap();
        }
        // As on the device: names that point at nodes already masked.
        std::os::unix::fs::symlink("fb1", d.join("fb_lcd")).unwrap();
        std::os::unix::fs::symlink("card1", d.join("dri/cardputer-zero-internal")).unwrap();
        let got: Vec<String> = hidden_nodes(&d)
            .iter()
            .map(|p| p.strip_prefix(&d).unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(got, ["dri/card0", "dri/card1", "fb0", "fb1", "uinput"]);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn grants_default_to_everything_but_input() {
        let c = gh0st_core::config::Config::load(Path::new("/nonexistent/config.json"));
        let g = grants_for(&c, "foot");
        assert!(g.network && g.camera && g.mic && !g.input);
    }

    #[test]
    fn hdmi_is_connected_when_a_card0_hdmi_connector_says_so() {
        let d = std::env::temp_dir().join(format!("gh0st-desktop-drm-{}", std::process::id()));
        std::fs::create_dir_all(d.join("card0-HDMI-A-1")).unwrap();
        std::fs::create_dir_all(d.join("card1-SPI-1")).unwrap();
        std::fs::write(d.join("card1-SPI-1/status"), "connected\n").unwrap();
        std::fs::write(d.join("card0-HDMI-A-1/status"), "disconnected\n").unwrap();
        assert!(!hdmi_connected(&d));
        std::fs::write(d.join("card0-HDMI-A-1/status"), "connected\n").unwrap();
        assert!(hdmi_connected(&d));
        std::fs::remove_dir_all(&d).unwrap();
    }
}
