//! The shell process. It owns the panel and the keyboard while no app is in
//! front, and steps aside while one is: it draws nothing then but the ESC
//! hint, toasts and the battery countdown, laid over the app. Apps sent to
//! the background are paused. One thread, one `poll`. While idle with the
//! screen on, the clock ticks each minute and the battery is read every 2 s.
//! Dark, neither runs. It owns the mouse too: one cursor in the driver's
//! top slot, its clicks on its own screens, and what lands on a linked
//! app's page forwarded over the link (`mouse.rs`, docs/apps.md).

use crate::folder_card::{self, FolderCard};
use crate::gesture::MediaGesture;
use crate::hold::{HeldKey, LOCK_HOLD_MS, TabHold};
use crate::home::{self, Entry, Home, Icon, Layout, Mode, Picture, Size, Sort};
use crate::lock::{self, Lock};
use crate::mouse::{self, Cursor, Press};
use crate::notices::{self, Panel};
use crate::overlay::{self, Overlay};
use crate::power::{self, Power};
use crate::prompt::{self, Ask, Kind, Origin, Prompts};
use crate::services::{Said, Services, Which};
use crate::sound::{self as sounds, Player};
use crate::switcher::{Card, HoldTick, Switcher};
use crate::tasks::{self, Task, Tasks};
use gh0st_core::apps::{self, App, Dirs, IconRef};
use gh0st_core::backlight::Backlight;
use gh0st_core::battery::{self, LowBattery, Reading, Warning};
use gh0st_core::child::{self, Devices, Stopped};
use gh0st_core::config::{self, Config};
use gh0st_core::esc::EscHold;
use gh0st_core::evdev;
use gh0st_core::handlers;
use gh0st_core::job::{self, Job};
use gh0st_core::keyring::{Answer, ToDaemon, ToShell};
use gh0st_core::keys::{self, Key, Keyboard, State, code};
use gh0st_core::line::Outcome;
use gh0st_core::link::{self, Link};
use gh0st_core::media_keys::{Event as MediaEvent, MediaKeys};
use gh0st_core::nettools;
use gh0st_core::notify::{self, Dismissed, Notice};
use gh0st_core::password::{self, Account, Tries};
use gh0st_core::player::{self as playing, Playing, Verb};
use gh0st_core::pointer::{self, Kind as PointerKind, Pointers};
use gh0st_core::rfkill;
use gh0st_core::root;
use gh0st_core::rt;
use gh0st_core::sandbox::{self, Cgroups};
use gh0st_core::script::{Script, Step};
use gh0st_core::sound::Sound;
use gh0st_core::status::{self, Net, Watch};
use gh0st_core::usage::{self, Sampler};
use gh0st_ui::display::{Display, Frames};
use gh0st_ui::drm;
use gh0st_ui::fb::{self, Framebuffer};
use gh0st_ui::theme::{self, Theme, Tone};
use gh0st_ui::wallpaper;
use gh0st_ui::widgets::{self, BarSpot, Battery, Status, Visual};
use gh0st_ui::{Canvas, Rect, snapshot};
use std::collections::HashMap;
use std::os::fd::{AsRawFd, RawFd};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Instant, SystemTime};

/// How long a paused app may take to stop before its frame is read anyway.
const STOP_WAIT_MS: u64 = 100;
/// Mouse buttons that count as Esc held: `Shell::mouse_held`.
const HELD_LEFT: u8 = 1;
const HELD_MENU: u8 = 2;
const HELD_BACK: u8 = 4;
/// How often the shell looks for rows a background app drew over it.
const GUARD_MS: u64 = 500;
/// The backlight dims this long before it goes off.
const DIM_MS: u64 = 5000;
const DIM_PERCENT: u8 = 10;
/// The lock screen at rest goes dark sooner, so a pocket keeps it lit
/// only briefly.
const LOCK_DARK_MS: u64 = 10_000;
const TOAST_MS: u64 = 1500;
/// A notice stays a little longer: it has two parts to read.
const NOTICE_TOAST_MS: u64 = 3000;
const RESCAN_DEBOUNCE_MS: u64 = 300;
/// The switcher's figures: the first CPU reading after this, then one every
/// `STATS_MS`. Read only while the switcher shows. 250 ms is 100 ticks over
/// four cores at `CLK_TCK` 100: whole percents, as shown.
const STATS_FIRST_MS: u64 = 250;
const STATS_MS: u64 = 1000;

/// `gh0st shell`, or `gh0st shell --sim DIR` on a host: keys from a script on
/// stdin (see `gh0st_core::script`), frames saved as PNGs in DIR.
pub fn main(args: &[String]) -> i32 {
    let t0 = rt::now_ms();
    let sim = match args {
        [flag, dir] if flag == "--sim" => Some(PathBuf::from(dir)),
        [] => None,
        _ => {
            eprintln!("usage: gh0st shell [--sim DIR]");
            return 2;
        }
    };
    // Two shells would both read the keyboard and both draw. The sim is
    // allowed beside a real one: it touches no device.
    let _lock = match sim {
        Some(_) => None,
        None => match single_instance() {
            Ok(f) => Some(f),
            Err(e) => {
                eprintln!("gh0st shell: {e}");
                return 1;
            }
        },
    };
    match Shell::start(t0, sim) {
        Ok(mut s) => s.run(),
        Err(e) => {
            eprintln!("gh0st shell: {e}");
            1
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Screen {
    Home,
    Switcher,
    /// The notifications, from the switcher's 5 or home's menu.
    Notices,
    Locked,
    /// Backlight off after `dark_time`. The next key wakes the lock screen
    /// once Lock after has passed, else goes straight back.
    Off,
    /// A keyring question, asked while the shell holds the keyboard.
    Prompt,
}

/// Why an app's sudo can't be asked about now: the lock, the dark, or
/// another app in front. `front` is the stem of the app in front, or of
/// the one a question parked.
fn root_guard(
    screen: Screen,
    lock_holds: bool,
    front: Option<&str>,
    stem: &str,
) -> Option<&'static str> {
    match screen {
        Screen::Locked => Some("the screen is locked"),
        Screen::Off => Some("the screen is off"),
        _ if lock_holds => Some("the screen is locked"),
        _ if front != Some(stem) => Some("the app isn't in front"),
        _ => None,
    }
}

/// Where Esc on the switcher goes back to.
#[derive(Clone, PartialEq, Eq)]
enum Back {
    Home,
    App(String),
}

/// A handover that waits until every key is up, so an app never sees half
/// a key press: pausing the app in front, or bringing one back.
#[derive(Clone, PartialEq, Eq)]
enum Pending {
    Pause,
    Resume(String),
    /// The app in front asked for another over the link: pause it, then
    /// bring this one up, opening these files.
    Open(String, Vec<PathBuf>),
    /// The app in front steps back: the app that opened it comes back, or
    /// home, and it runs on behind if it may.
    Leave,
    /// Tab was held over the app: park it and lock, once Tab is up so the
    /// app sees the whole press.
    Lock,
}

/// The lock screen sliding up off the top at the unlock, over what it
/// unlocks to.
struct LockSlide {
    anim: crate::motion::Anim<()>,
    /// The lock screen's last frame.
    lock: Canvas,
    /// The app the unlock brings back: its last frame is under the slide,
    /// and it resumes once the slide is over.
    app: Option<String>,
}

/// What leads the strip over an app: the app an Esc hold closes, or a
/// symbol for the lock or the battery.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lead {
    App,
    Lock,
    Battery,
}

/// What the strip over an app shows. The battery's countdown wins over an
/// Esc hold, and an Esc hold over a Tab hold.
#[derive(Clone, Debug, PartialEq)]
struct StripKey {
    lead: Lead,
    before: &'static str,
    key: &'static str,
    after: String,
    tone: Tone,
    /// How far its line has run, 0 to 1000.
    line: u16,
}

impl StripKey {
    /// The same on the panel: the words, and the line to the pixel. A
    /// frame goes out only when this changes.
    fn looks_like(&self, o: &StripKey, t: &Theme) -> bool {
        self.words_like(o)
            && widgets::strip_line_w(t, self.line) == widgets::strip_line_w(t, o.line)
    }

    fn words_like(&self, o: &StripKey) -> bool {
        (self.lead, self.before, self.key, &self.after, self.tone)
            == (o.lead, o.before, o.key, &o.after, o.tone)
    }
}

/// A portal request the shell acts on, once every key is up.
#[derive(Clone, Debug, PartialEq, Eq)]
enum PortalAsk {
    /// Run Files as the chooser for request `id`, asked by `pid`.
    Pick { id: String, pid: i32 },
    /// Open `path` in its app for request `id`.
    Open { id: String, pid: i32, path: PathBuf },
}

/// Task ids of the choosers: never an app's own file name.
const PICKER: &str = "gh0st-picker-";
/// Portal questions over a frozen screen or a picture at once. Each keeps
/// a frame and its backdrop, about 300 KB; past this, the ask is refused.
const FROZEN_MAX: usize = 4;

/// What a watched fd says changed. Only Linux has the watches.
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
enum Wake {
    /// The app folders: rescan.
    Apps,
    /// Battery, charger and links: re-read the status.
    Status,
    /// A notice was posted or removed.
    Notices,
    /// A Network tool started or ended.
    Tools,
    /// A command started or ended as root (Root access).
    Root,
}

/// A helper whose answer the shell is waiting for.
#[derive(Clone, PartialEq, Eq)]
enum JobKind {
    Volume,
    /// `passwd -S`: does the account have a password?
    Passwd,
    /// `unix_chkpwd`: was that the password?
    Chkpwd,
    /// `unix_chkpwd` on a keyring prompt's password.
    PromptCheck,
    /// The helper restarting (true) or powering off.
    Power(bool),
    /// `gh0st-helper drive mount NAME`.
    DriveMount(String),
    DriveTidy,
}

/// Where keys come from: the keyboard, or a script in `--sim`.
enum Input {
    Device(evdev::Device),
    Script(Script),
}

#[derive(Default)]
struct AppPinyin {
    engine: gh0st_ui::ime::Ime,
    target: Option<(i32, std::num::NonZeroU32)>,
    captured: Vec<u16>,
    popup: bool,
}

impl AppPinyin {
    /// A key consumed on press belongs to the input method until release.
    fn absorbed(&mut self, code: u16, value: i32) -> bool {
        let Some(index) = self.captured.iter().position(|key| *key == code) else {
            return false;
        };
        if value == 0 {
            self.captured.swap_remove(index);
        }
        true
    }
}

impl Input {
    fn fd(&self) -> RawFd {
        match self {
            Input::Device(d) => d.fd(),
            Input::Script(s) => s.fd(),
        }
    }

    fn next_at(&self) -> Option<u64> {
        match self {
            Input::Device(_) => None,
            Input::Script(s) => s.next_at(),
        }
    }

    /// Keys, and under `--sim` the script's pointer lines too, in order.
    fn steps(&mut self, now: u64, readable: bool, out: &mut Vec<Step>) {
        match self {
            Input::Device(d) if readable => {
                let mut keys = Vec::new();
                d.read_keys(&mut keys);
                out.extend(keys.into_iter().map(|(c, v)| Step::Key(c, v)));
            }
            Input::Device(_) => {}
            Input::Script(s) => {
                if readable {
                    s.read(now);
                }
                s.steps(now, out);
            }
        }
    }

    /// The keyboard's node, never taken for a pointer.
    fn device_path(&self) -> Option<&Path> {
        match self {
            Input::Device(d) => Some(&d.path),
            Input::Script(_) => None,
        }
    }

    /// The keys down now, or None where only events tell (a script).
    fn pressed(&self) -> Option<Vec<u16>> {
        match self {
            Input::Device(d) => d.pressed(),
            Input::Script(_) => None,
        }
    }

    fn finished(&self, now: u64) -> bool {
        matches!(self, Input::Script(s) if s.finished(now))
    }

    fn path(&self) -> String {
        match self {
            Input::Device(d) => d.path.to_string_lossy().into_owned(),
            Input::Script(_) => "/dev/null".into(),
        }
    }

    /// False when the grab failed: an app holds the keyboard.
    fn grab(&mut self, on: bool) -> bool {
        match self {
            Input::Device(d) => d.grab(on),
            Input::Script(_) => true,
        }
    }

    fn flush_readers(&self) {
        if let Input::Device(d) = self {
            d.flush_readers();
        }
    }
}

struct Shell {
    pinyin: AppPinyin,
    t: Theme,
    canvas: Canvas,
    /// Home's and the lock's picture, baked; none when it is off.
    wall: Option<wallpaper::Baked>,
    /// Wallpapers apps asked for, or frozen screens, by portal request:
    /// each shown behind its question.
    preview: Vec<(u64, wallpaper::Baked)>,
    /// The frozen screens portal questions are about, by request.
    shot: Vec<(u64, Canvas)>,
    /// Choosers of a `gh0st session` that died: the new one may reuse
    /// their ids, so their end is not told to it.
    orphans: Vec<String>,
    /// The process group `gh0st session` was last told is in front, for
    /// the clipboard; -1 before it knows.
    front_told: i32,
    /// What `wall` was baked from: the setting, the palette, the file's age.
    wall_from: Option<(String, &'static str, Option<std::time::SystemTime>)>,
    display: Box<dyn Display>,
    input: Input,
    kb: Keyboard,
    signals: rt::Signals,
    watches: Vec<(Wake, Watch)>,
    pictures: HashMap<PathBuf, (Option<SystemTime>, Rc<Picture>)>,
    lock: Lock,
    /// This lock holds however short the dark: locked by hand or at start.
    lock_secure: bool,
    /// When the screen first went dark since the last unlock.
    dark_since: Option<u64>,
    /// Where unlocking goes.
    unlock_to: Back,
    /// Home or the switcher, when the screen went dark from there: where a
    /// wake inside Lock after goes back to.
    wake_to: Option<Screen>,
    /// `gh0st.lock.password`.
    lock_password: bool,
    /// The lock says what plays (`gh0st.lock.media`).
    lock_media: bool,
    /// `gh0st.lock.after`, or None for only by hand.
    lock_after_ms: Option<u64>,
    /// Apps on link version 3 were told `lock 1`: at the lock screen, or
    /// once a dark outlasted Lock after.
    apps_locked: bool,
    /// What `passwd -S` said; None before it answered or when it failed.
    account: Option<Account>,
    probing: bool,
    /// This lock already asked `passwd -S` a second time.
    probe_retried: bool,
    /// What the running `unix_chkpwd` was given, kept for one retry and
    /// wiped when it answers, and its pid: an answer from an older check,
    /// left by Esc, is not this one's.
    check_input: Option<Vec<u8>>,
    check_pid: i32,
    /// The check under way is an app's unlock, as the Desktop's on the TV:
    /// its group, to hear a refusal.
    remote_check: Option<i32>,
    /// This check already ran a second time.
    check_retried: bool,
    tries: Tries,
    /// Where the try count is kept, so a restarted shell still waits.
    tries_path: Option<PathBuf>,
    user: String,
    /// The backlight before it dimmed.
    dimmed: Option<u32>,
    /// `gh0st.dark.wifi_off`: Wi-Fi goes off this long into the dark.
    dark_wifi_ms: Option<u64>,
    /// When the screen last went dark.
    off_at: u64,
    /// This dark has had its Wi-Fi turn.
    wifi_done: bool,
    /// The shell turned Wi-Fi off, so the wake turns it back on.
    wifi_slept: bool,
    /// Write every row next frame: the mapping may not match the glass.
    full_flush: bool,
    config: Config,
    dirs: Dirs,
    apps: Vec<App>,
    home: Home,
    switcher: Switcher,
    tasks: Tasks,
    back: Back,
    pending: Option<Pending>,
    /// Raw key codes down right now, apps' keys included.
    held: Vec<u16>,
    esc: EscHold,
    esc_down: bool,
    /// Mouse buttons held that count as Esc held over the app in front
    /// (`HELD_*`): the middle or a back button over any app, the left and
    /// the right too over a stock app, which hears no click.
    mouse_held: u8,
    /// The last back came from the mouse, so the strip names its button.
    mouse_back: bool,
    /// Over an app: the strip, for a hold of Esc or Tab or the battery's
    /// countdown.
    banner: Option<Overlay>,
    /// Over an app that asked for it: its top bar, in the strip's slot.
    /// The strip takes the slot while it shows.
    app_bar: Option<Overlay>,
    /// What `app_bar` shows, so a wake that changes nothing sends nothing.
    app_bar_key: Option<BarKey>,
    /// The driver refused the bar once: apps draw their own from then on.
    bar_refused: bool,
    /// What the strip shows, so a wake that changes nothing sends nothing.
    strip: Option<StripKey>,
    /// Tab held over an app, toward the lock.
    tab_hold: TabHold,
    lock_slide: Option<LockSlide>,
    /// Over an app: a toast.
    popup: Option<Overlay>,
    /// The volume or brightness level, shown in the top bar's place while
    /// `toast` lasts: icon, name, percent.
    level: Option<(&'static str, &'static str, u8)>,
    /// A panel-sized canvas kept for reuse.
    spare: Option<Canvas>,
    jobs: Vec<(JobKind, Job)>,
    volume: Option<u8>,
    muted: Option<bool>,
    pins: Vec<String>,
    terminal: String,
    backlight: Option<Backlight>,
    saved_raw: Option<u32>,
    battery_dir: Option<PathBuf>,
    battery: Option<Reading>,
    low: LowBattery,
    net: Net,
    bluetooth: bool,
    /// Network tools running now (`/run/gh0st-nettools`): the bar's mark,
    /// and the tool beside its app's name in the switcher.
    tools: Vec<nettools::Running>,
    /// Commands running as root now (`/run/gh0st-root`): the bar's skull,
    /// and "root" beside its app's name in the switcher.
    rooted: Vec<root::Running>,
    /// Where root's helper asks for an app's sudo password.
    root_ask: Option<crate::rootask::Server>,
    clock: String,
    clock_at: u64,
    /// The next battery read while the screen is on.
    battery_at: u64,
    screen: Screen,
    dirty: bool,
    toast: Option<(String, u64)>,
    dark_ms: Option<u64>,
    last_input: u64,
    tab_down: Option<u64>,
    enter_armed: bool,
    esc_armed: bool,
    /// Home's menu, open on 8.
    home_menu: Option<HomeMenu>,
    /// Every notice shown, newest first: posted and not dismissed.
    notices: Vec<Notice>,
    /// Ids and times already seen, so only a new post toasts.
    notices_known: Vec<(String, u64)>,
    dismissed: Dismissed,
    /// When this shell started, on the monotonic clock: a notice that
    /// waits for Gh0st to start again ends once it is older.
    started_ms: u64,
    panel: Panel,
    /// Where Esc on the notifications goes: Home or the switcher.
    panel_back: Screen,
    /// The toast is this notice, drawn with its app's picture.
    toast_notice: Option<notices::Row>,
    /// (opened, opener), innermost last: an app opened over another over
    /// the link. When it closes, the opener comes back, and so on down.
    return_to: Vec<(String, String)>,
    /// Every app that opens files, hidden ones too.
    openers: Vec<App>,
    /// Portal requests waiting for the keys to be up and the screen on.
    portal: std::collections::VecDeque<PortalAsk>,
    /// Fn+Tab went down on a shell screen: its release switches.
    switch_armed: bool,
    /// Fn+Tab went down over an app: that Tab is the shell's, up to its
    /// release, and is never typed to the app.
    tab_os: bool,
    swallow_release: Option<u16>,
    /// Fn went down in the dark with no key since: its release wakes.
    dark_fn: Option<u16>,
    /// Esc held on home: the fill toward the power dialog.
    esc_hold: HeldKey,
    /// The power dialog over home.
    power: Option<Power>,
    rescan_at: Option<u64>,
    sampler: Sampler,
    /// Next read of the switcher's figures.
    stats_at: Option<u64>,
    debug: bool,
    t0: u64,
    /// When the loop last woke, for the debug log.
    wake_at: Instant,
    /// The last frame waited for the panel, so the next one draws at once
    /// instead of on the FRAME_MS timer.
    paced: bool,
    first_frame: bool,
    /// `gh0st keyring` and `gh0st session`.
    services: Services,
    /// Under `--sim`: tests may swap the programs that check passwords.
    sim: bool,
    /// USB drives: when to mount them, and where to look.
    drives: crate::drives::Drives,
    drive_src: Option<crate::drives::Source>,
    /// Where each app's cgroup goes, when the unit delegates one.
    cgroups: Option<Cgroups>,
    /// The system is going down: restarting (true) or powering off. The
    /// last frame says so, and the panel keeps it until the power goes.
    bye: Option<bool>,
    /// The shell started a power off (a flat battery), which halts with
    /// the power on: the bye screen asks for the side switch.
    ask_switch: bool,
    /// The real device, not `--sim`: apps run sandboxed.
    on_device: bool,
    /// The binary `gh0st audio` runs from. In a sim, only a test's stub.
    audio_exe: Option<PathBuf>,
    /// System sounds.
    player: Player,
    /// A notice came in the dark: it chimes at the next wake.
    chime_at_wake: bool,
    /// The keyring's questions.
    prompts: Prompts,
    /// The keyring said its vault is open.
    keyring_open: bool,
    /// This unlock sent the keyring a password.
    unlock_sent: bool,
    /// Asked to open the keyring this boot already.
    open_asked: bool,
    /// Where the prompt goes back to: the screen, and the app it parked.
    prompt_from: Screen,
    prompt_app: Option<String>,
    /// An app waiting on its first-run question, and the files it opens:
    /// it starts once the question is gone.
    asking_launch: Option<(App, Vec<PathBuf>)>,
    /// Its answer, once it is in: the app starts after the prompt leaves.
    launch_next: Option<(App, Vec<PathBuf>)>,
    /// A yes for this one open, by desktop file.
    grant_once: Option<String>,
    /// The prompt password under `unix_chkpwd`, and that check's pid.
    prompt_input: Option<Vec<u8>>,
    prompt_pid: i32,
    /// The shell reads pointers: our panel driver holds overlays (or a
    /// sim's frames do). Linked apps of version 5 are offered `pointer`.
    mouse_ok: bool,
    /// Mice and touchscreens on the device, while the shell reads them.
    pointers: Option<Pointers>,
    /// A headset's volume and playback keys, while the shell reads them.
    media: MediaKeys,
    /// A headset's one central button, when it has no separate keys.
    media_gesture: MediaGesture,
    /// What plays, as `gh0st session` last said: for the lock screen.
    playing: Option<Playing>,
    cursor: Cursor,
    /// What the button's press landed on, until its release.
    press: Option<Press>,
    /// The last move of a drag on an app's page this wake: one goes.
    drag_to: Option<(i32, i32)>,
    /// A press on home, the switcher or the notifications, while a drag may
    /// scroll them.
    swipe: Option<Swipe>,
    /// The prompt's card and key pills as last drawn, for a pointer.
    prompt_spots: Vec<(Rect, Option<u16>)>,
}

/// A press on one of the shell's own lists: past the slop, a drag scrolls
/// it and the press clicks nothing.
struct Swipe {
    from: (i32, i32),
    /// Where the screen started: its first row or card, or the row's middle
    /// card.
    top0: usize,
    /// Steps taken so far.
    went: i32,
    scrolling: bool,
    /// The pointer's latest spot, not yet shown: a step a frame at most.
    pending: Option<(i32, i32)>,
    at: u64,
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| "/".into())
}

/// Where the baked wallpaper is kept between starts.
fn wall_cache() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))?;
    Some(base.join("gh0st").join("wallpaper.bin"))
}

impl Shell {
    fn start(t0: u64, sim: Option<PathBuf>) -> Result<Shell, String> {
        child::become_subreaper();
        // The lock screen and the keyring's prompts read passwords here.
        // With no Yama on the device, any program of ours could trace a
        // dumpable shell and read them; a non-dumpable one only root can.
        // Apps it starts are dumpable again: exec resets it.
        #[cfg(target_os = "linux")]
        // SAFETY: prctl with plain values.
        unsafe {
            libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0)
        };
        let signals = rt::Signals::install(&[
            libc::SIGCHLD,
            libc::SIGTERM,
            libc::SIGINT,
            libc::SIGHUP,
            libc::SIGUSR1,
        ])
        .map_err(|e| format!("signals: {e}"))?;
        // Before anything reads them: the keys an app must not set move out
        // of config.json, and the folders a sandbox locks are made.
        if let Err(e) = Config::migrate(&config::default_path()) {
            eprintln!("gh0st shell: settings: {e}");
        }
        if let (None, Some(home)) = (&sim, std::env::var_os("HOME")) {
            sandbox::prepare(Path::new(&home), &notify::user_dir());
        }
        let config = Config::load(&config::default_path());
        gh0st_core::i18n::set_language(gh0st_core::i18n::Language::of(&config));
        // The screen first: the theme and the canvas take its size.
        let (display, input, (w, h)): (Box<dyn Display>, Input, (i32, i32)) = match &sim {
            Some(dir) => {
                let (w, h) = gh0st_ui::display::sim_size();
                let frames = Frames::composited(dir.clone(), w, h)
                    .map_err(|e| format!("{}: {e}", dir.display()))?;
                (Box::new(frames), Input::Script(Script::stdin()), (w, h))
            }
            None => {
                let kb_path = evdev::find().ok_or("no keyboard found")?;
                let dev = evdev::Device::open(&kb_path)
                    .map_err(|e| format!("{}: {e}", kb_path.display()))?;
                let (panel, size) = open_panel()?;
                (panel, Input::Device(dev), size)
            }
        };
        let t = Theme::sized(theme::named(config.palette_name()), w, h);
        let on_device = sim.is_none();
        let mut media = MediaKeys::new(input.device_path());
        if on_device {
            media.open();
        }
        // Without overlays (M5's driver) the shell has no mouse at all. A
        // driver from before slot 2 has no cursor: a touch works, a mouse
        // can't be aimed.
        let mut display = display;
        let mouse_ok = display.holds_overlays();
        let cursor_slot = mouse_ok && display.overlay_clear(gh0st_ui::fb::CURSOR_SLOT);
        let layout = Layout::of(&config);
        let terminal = terminal_of(&config);
        let dark_ms = config.dark_ms();

        let dirs = Dirs::from_env();
        let watches = if on_device {
            watches(&dirs)
        } else {
            Vec::new()
        };

        let mut s = Shell {
            pinyin: AppPinyin::default(),
            canvas: Canvas::new(t.m.width, t.m.height),
            home: {
                let mut home = Home::new(Vec::new(), &[], layout, &t);
                home.set_sort(Sort::of(&config));
                home
            },
            switcher: Switcher::new(&t),
            tasks: Tasks::default(),
            back: Back::Home,
            pending: None,
            held: Vec::new(),
            esc: EscHold::default(),
            esc_down: false,
            mouse_held: 0,
            mouse_back: false,
            banner: None,
            app_bar: None,
            app_bar_key: None,
            bar_refused: false,
            strip: None,
            tab_hold: TabHold::default(),
            lock_slide: None,
            popup: None,
            level: None,
            spare: None,
            jobs: Vec::new(),
            volume: config
                .get_int(config::key::VOLUME)
                .map(|v| v.clamp(0, 100) as u8),
            muted: None,
            t,
            display,
            input,
            kb: Keyboard::load(),
            signals,
            watches,
            pictures: HashMap::new(),
            lock: Lock::default(),
            lock_secure: false,
            dark_since: None,
            unlock_to: Back::Home,
            wake_to: None,
            lock_password: config.lock_password(),
            lock_media: config.lock_media(),
            lock_after_ms: config.lock_after_ms(),
            apps_locked: false,
            account: None,
            probing: false,
            probe_retried: false,
            check_input: None,
            check_pid: 0,
            remote_check: None,
            check_retried: false,
            tries: Tries::default(),
            tries_path: None,
            // SAFETY: getuid has no failure mode.
            user: password::user_name(unsafe { libc::getuid() }).unwrap_or_default(),
            dimmed: None,
            dark_wifi_ms: config.dark_wifi_ms(),
            off_at: 0,
            wifi_done: false,
            wifi_slept: false,
            full_flush: true,
            dirs,
            apps: Vec::new(),
            pins: apps::load_pins(),
            terminal,
            backlight: on_device
                .then(|| Backlight::find(Path::new("/sys/class/backlight")))
                .flatten(),
            saved_raw: None,
            battery_dir: on_device
                .then(|| battery::find(Path::new("/sys/class/power_supply")))
                .flatten(),
            battery: None,
            low: LowBattery::default(),
            net: Net::None,
            bluetooth: false,
            tools: nettools::running(Path::new(nettools::JOBS)),
            rooted: root::running(Path::new(root::JOBS)),
            root_ask: None,
            clock: "--:--".into(),
            clock_at: 0,
            battery_at: 0,
            screen: Screen::Home,
            dirty: true,
            toast: None,
            dark_ms,
            last_input: rt::now_ms(),
            tab_down: None,
            enter_armed: false,
            esc_armed: false,
            home_menu: None,
            notices: Vec::new(),
            notices_known: Vec::new(),
            dismissed: Dismissed::load(&notify::dismissed_path()),
            started_ms: rt::now_ms(),
            panel: Panel::default(),
            panel_back: Screen::Home,
            toast_notice: None,
            return_to: Vec::new(),
            openers: Vec::new(),
            portal: Default::default(),
            switch_armed: false,
            tab_os: false,
            swallow_release: None,
            dark_fn: None,
            esc_hold: HeldKey::default(),
            power: None,
            rescan_at: None,
            sampler: Sampler::default(),
            stats_at: None,
            debug: std::env::var("GH0ST_LOG").is_ok_and(|v| v == "debug"),
            t0,
            wake_at: Instant::now(),
            paced: false,
            first_frame: true,
            // No bus on a host sim, unless a test brings its own.
            services: match (&sim, std::env::var_os("GH0ST_SERVICES")) {
                (Some(_), None) => Services::none(),
                // Test overrides (another binary, a scratch vault) only in a sim.
                _ => Services::start(rt::now_ms(), sim.is_some()),
            },
            prompts: Prompts::default(),
            drive_src: if sim.is_some() {
                crate::drives::Source::sim()
            } else {
                Some(crate::drives::Source::system())
            },
            drives: crate::drives::Drives::default(),
            sim: sim.is_some(),
            cgroups: if on_device { Cgroups::own() } else { None },
            bye: None,
            ask_switch: false,
            on_device,
            audio_exe: if on_device {
                Some(std::env::current_exe().unwrap_or_else(|_| PathBuf::from("/usr/bin/gh0st")))
            } else {
                // A test watches the calls through a stub.
                std::env::var_os("GH0ST_AUDIO_EXE").map(PathBuf::from)
            },
            player: Player::new(if on_device {
                Some("pacat".into())
            } else {
                std::env::var("GH0ST_PACAT").ok()
            }),
            chime_at_wake: false,
            keyring_open: false,
            unlock_sent: false,
            open_asked: false,
            prompt_from: Screen::Home,
            prompt_app: None,
            asking_launch: None,
            launch_next: None,
            grant_once: None,
            prompt_input: None,
            prompt_pid: 0,
            mouse_ok,
            pointers: None,
            media,
            media_gesture: MediaGesture::default(),
            playing: None,
            cursor: Cursor::new(cursor_slot),
            press: None,
            drag_to: None,
            swipe: None,
            prompt_spots: Vec::new(),
            config,
            wall: None,
            preview: Vec::new(),
            shot: Vec::new(),
            orphans: Vec::new(),
            front_told: -1,
            wall_from: None,
        };
        s.prompts.size = (s.t.m.width, s.t.m.height);
        s.set_animations();
        s.rebake();
        s.boot_restore();
        if on_device {
            s.start_job(
                JobKind::Volume,
                &["wpctl", "get-volume", "@DEFAULT_AUDIO_SINK@"],
            );
        }
        s.rescan();
        s.reload_notices(false);
        s.refresh_status();
        if on_device {
            let dir = std::env::var_os("XDG_RUNTIME_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(std::env::temp_dir);
            let path = dir.join("gh0st-lock");
            s.tries = Tries::load(&path, password::boottime());
            s.tries_path = Some(path);
            // Root's helper alone asks here, for an app's sudo.
            match crate::rootask::Server::open(&dir.join(root::ASK), 0) {
                Ok(r) => s.root_ask = Some(r),
                Err(e) => eprintln!("gh0st shell: {}: {e}", root::ASK),
            }
        }
        // A sim asks for its test's app; a device checks each helper.
        // A shell that stopped in the dark left Wi-Fi off.
        if on_device && std::fs::remove_file(wifi_marker()).is_ok() {
            child::fire(&["nmcli", "radio", "wifi", "on"]);
        }
        // Its paused apps went with it; their null sinks did not.
        audio(s.audio_exe.as_deref(), "clear", None);
        if on_device && sounds::first_since_boot() {
            s.sound(Sound::Boot);
        }
        // A restart or a power cycle must not skip the lock.
        if s.lock_password {
            s.lock_secure = true;
            s.enter_locked(rt::now_ms());
        } else {
            // Straight to home: no password opens the keyring, so ask
            // once `passwd -S` says the account has one.
            s.probe_account();
        }
        s.scan_drives();
        Ok(s)
    }

    fn set_animations(&mut self) {
        let on = self.config.animations();
        self.home.set_animations(on);
        self.switcher.set_animations(on);
    }

    fn start_job(&mut self, kind: JobKind, argv: &[&str]) -> bool {
        self.start_job_with(kind, argv, None)
    }

    /// As `start_job`, with `input` written to the helper's stdin. False
    /// when it could not start.
    fn start_job_with(&mut self, kind: JobKind, argv: &[&str], input: Option<&[u8]>) -> bool {
        match job::spawn(argv, input) {
            Ok(j) => {
                self.jobs.push((kind, j));
                true
            }
            Err(e) => {
                if self.debug {
                    eprintln!("gh0st shell: {}: {e}", argv[0]);
                }
                false
            }
        }
    }

    fn job_done(&mut self, kind: JobKind, j: Job) {
        match kind {
            JobKind::Volume => {
                if let Some((v, muted)) = parse_volume(&j.output()) {
                    self.volume = Some(v.min(100));
                    self.muted = Some(muted);
                }
            }
            JobKind::Passwd => {
                self.probing = false;
                self.account = j
                    .ok()
                    .then(|| password::parse_status(&j.output()))
                    .flatten();
                if self.debug {
                    eprintln!("gh0st shell: account {:?}", self.account);
                }
                // One more try before a failed probe means no password.
                if self.account.is_none() && !self.probe_retried {
                    self.probe_retried = true;
                    self.probe_account();
                }
                // The answer came after the unlock: ask then.
                if !matches!(self.screen, Screen::Locked | Screen::Off) {
                    self.maybe_ask_open();
                }
                self.dirty = true;
            }
            JobKind::Chkpwd => {
                let result = password::chkpwd_result(j.code());
                if self.debug {
                    eprintln!("gh0st shell: password {result:?}");
                }
                // A check Esc left: its try counted, its answer is old.
                if j.pid != self.check_pid {
                    return;
                }
                // Dark or Esc meanwhile rested the field: the answer is stale.
                // An app's unlock stays current until its answer.
                let current = (self.screen == Screen::Locked && self.lock.checking)
                    || self.remote_check.is_some();
                if result == password::Check::Broken
                    && current
                    && !self.check_retried
                    && let Some(input) = self.check_input.take()
                {
                    self.check_retried = true;
                    self.run_check(input);
                    return;
                }
                if let Some(mut input) = self.check_input.take() {
                    // Only a password the system agreed to opens the vault,
                    // and it goes before the app comes back.
                    if result == password::Check::Right && current {
                        let pw = input.strip_suffix(&[0]).unwrap_or(&input).to_vec();
                        let mut m = ToDaemon::Unlock { pw };
                        self.unlock_sent |= self.services.tell(&m);
                        m.wipe();
                    }
                    password::wipe(&mut input);
                }
                // A password the system refused stays out: if the vault took
                // it meanwhile, the device is still locked, so is the vault.
                if result == password::Check::Wrong && current {
                    self.services.tell(&ToDaemon::Lock);
                    self.keyring_open = false;
                }
                match result {
                    password::Check::Right => self.tries = Tries::default(),
                    // Not a try: it never checked.
                    password::Check::Broken => {
                        self.tries.fails = self.tries.fails.saturating_sub(1)
                    }
                    password::Check::Wrong => {}
                }
                self.save_tries();
                if current {
                    let ok = result != password::Check::Wrong;
                    self.sound(if ok { Sound::Unlock } else { Sound::Error });
                    let remote = self.remote_check.take();
                    if remote.is_none() || self.lock.checking {
                        self.lock.checked(ok, rt::now_ms());
                    }
                    if ok {
                        // Broken twice lets the user in this once: a
                        // lockout means a reflash. The next lock asks again.
                        self.unlock();
                    } else if let Some(pgid) = remote {
                        let wait = self.tries.wait(password::boottime());
                        self.tell_app(pgid, &["unlock-refused", &wait.to_string()]);
                    }
                }
                self.dirty = true;
            }
            JobKind::PromptCheck => self.prompt_checked(&j),
            JobKind::Power(restart) if !j.ok() => {
                self.bye = None;
                self.ask_switch = false;
                self.full_flush = true;
                self.toast(if restart {
                    "Can't restart"
                } else {
                    "Can't power off"
                });
            }
            JobKind::Power(_) => {}
            JobKind::DriveMount(name) => {
                let out = j.ok().then(|| j.output());
                if self.debug {
                    eprintln!("gh0st shell: drive {name}: {out:?}");
                }
                let part = self.drive_parts().into_iter().find(|p| p.name == name);
                self.drives.mounted(&name, part.as_ref(), out.as_deref());
                self.scan_drives();
            }
            JobKind::DriveTidy => {
                self.drives.tidied();
                self.scan_drives();
            }
        }
    }

    fn drive_parts(&self) -> Vec<gh0st_core::drives::Part> {
        let Some(src) = &self.drive_src else {
            return Vec::new();
        };
        let info = std::fs::read_to_string(&src.mountinfo).unwrap_or_default();
        gh0st_core::drives::scan(&src.sys, &info)
    }

    /// Reads what is plugged in and mounted, asks the helper for what the
    /// drives want, and posts their notices. Mounting waits while locked.
    fn scan_drives(&mut self) {
        use gh0st_core::drives;
        let Some(src) = &self.drive_src else { return };
        let Some(user) = gh0st_core::password::user_name(my_uid()) else {
            return;
        };
        let info = std::fs::read_to_string(&src.mountinfo).unwrap_or_default();
        let parts = drives::scan(&src.sys, &info);
        let devs: Vec<(u32, u32)> = drives::parse_mountinfo(&info)
            .into_iter()
            .map(|m| m.dev)
            .collect();
        let mounted = drives::mounts(&info, &drives::base(&user));
        let present = |n: &str| src.present(n);
        // Not behind a password: a drive plugged into a locked device
        // waits for whoever unlocks it.
        let can_mount = !self.lock_secure
            && !self.apps_locked
            && self.dark_since.is_none()
            && self.config.drive_automount();
        let acts = self.drives.plan(
            &crate::drives::Seen {
                parts: &parts,
                mounted_devs: &devs,
                drives: &mounted,
                present: &present,
            },
            can_mount,
        );
        let helper = src.helper.clone();
        for a in acts {
            let (kind, args) = match &a {
                crate::drives::Act::Mount(n) => (
                    JobKind::DriveMount(n.clone()),
                    vec!["drive", "mount", n.as_str()],
                ),
                crate::drives::Act::Tidy => (JobKind::DriveTidy, vec!["drive", "tidy"]),
            };
            let mut argv: Vec<&str> = helper.iter().map(String::as_str).collect();
            argv.extend(args);
            if !self.start_job(kind.clone(), &argv) {
                match kind {
                    JobKind::DriveMount(n) => self.drives.mounted(&n, None, None),
                    _ => self.drives.tidied(),
                }
            }
        }
        let dir = notify::user_dir();
        for n in std::mem::take(&mut self.drives.out) {
            let _ = match n {
                crate::drives::Note::Post(n) => notify::post(&dir, &n),
                crate::drives::Note::Remove(tag) => notify::remove(&dir, crate::drives::APP, &tag),
                crate::drives::Note::Keep(tags) => {
                    sweep_drive_notices(&dir, &tags);
                    Ok(())
                }
            };
        }
    }

    /// Restarts or powers off through the helper. logind asks first when
    /// the caller is not in an active seat's session, and the shell, a user
    /// service, is not. Run without a terminal, systemctl doesn't stop for
    /// inhibitors, which the battery's power off needs.
    fn power_now(&mut self, restart: bool) {
        let verb = if restart { "reboot" } else { "off" };
        if self.debug || self.sim {
            eprintln!("gh0st shell: power {verb}");
        }
        if self.sim {
            self.bye = Some(restart);
            // Only the battery powers off from here.
            self.ask_switch = !restart;
            self.dirty = true;
            return;
        }
        let argv = ["pkexec", "/usr/libexec/gh0st-helper", "power", verb];
        if self.start_job(JobKind::Power(restart), &argv) {
            self.bye = Some(restart);
            self.ask_switch = !restart;
            self.dirty = true;
        } else {
            self.toast(if restart {
                "Can't restart"
            } else {
                "Can't power off"
            });
        }
    }

    /// Esc held on home fills toward the power dialog; in the dialog, a
    /// held chip fills toward its action. Each runs only if its key is
    /// still down at the end.
    fn power_tick(&mut self, now: u64) {
        match self.esc_hold.tick(now) {
            HoldTick::Idle => {}
            HoldTick::Fill => self.dirty = true,
            HoldTick::Done(key) => {
                self.dirty = true;
                if self.held.contains(&key) {
                    self.power = Some(Power::default());
                    self.swallow_release = Some(key);
                }
            }
        }
        let Some((act, key)) = self.power.as_mut().map(|p| p.tick(now)) else {
            return;
        };
        match act {
            power::Action::Redraw => self.dirty = true,
            power::Action::Run => {
                self.dirty = true;
                if key.is_some_and(|k| self.held.contains(&k)) {
                    self.power = None;
                    self.power_now(true);
                }
            }
            _ => {}
        }
    }

    /// No password came with the unlock (the lock password is off), so
    /// nothing opened the keyring: ask once a boot. At the unlock, and when
    /// `passwd -S` answers after it.
    fn maybe_ask_open(&mut self) {
        if self.unlock_sent
            || self.keyring_open
            || self.open_asked
            || !self.services.running(Which::Keyring)
            || self.account != Some(Account::Password)
        {
            return;
        }
        self.open_asked = true;
        self.prompts.push(Ask {
            origin: Origin::Open,
            kind: Kind::Password {
                reason: "Your password opens it for your apps.".into(),
                retry: false,
            },
        });
    }

    /// What the daemons said.
    fn services_said(&mut self) {
        for said in self.services.read() {
            match said {
                Said::Keyring(m) => self.keyring_said(m),
                Said::Session(m) => match m.first().map(String::as_str) {
                    Some("awake") => {
                        if let [_, stem, on] = m.as_slice() {
                            self.inhibit(stem, on == "1");
                        }
                    }
                    Some("pick") => {
                        if let [_, id, pid] = m.as_slice() {
                            let pid = pid.parse().unwrap_or(0);
                            self.portal.push_back(PortalAsk::Pick {
                                id: id.clone(),
                                pid,
                            });
                        }
                    }
                    Some("open") => {
                        if let [_, id, pid, path] = m.as_slice() {
                            self.portal.push_back(PortalAsk::Open {
                                id: id.clone(),
                                pid: pid.parse().unwrap_or(0),
                                path: link::path_of(path),
                            });
                        }
                    }
                    Some("account") => {
                        if let [_, id, pid, app] = m.as_slice() {
                            self.ask_account(id, pid.parse().unwrap_or(0), app);
                        }
                    }
                    Some(playing::LINE) => {
                        self.playing = Playing::parse(&m[1..]);
                        if self.screen == Screen::Locked {
                            self.dirty = true;
                        }
                    }
                    Some("lowmem") => {
                        if let Some(level) = m.get(1) {
                            self.low_memory(level);
                        }
                    }
                    Some(v @ ("shot" | "color")) => {
                        if let [_, id, pid, app, rest @ ..] = m.as_slice() {
                            let verb = if v == "shot" { "shot" } else { "color" };
                            let quiet = rest.first().is_some_and(|q| q == "quiet");
                            self.ask_screen(verb, id, pid.parse().unwrap_or(0), app, quiet);
                        }
                    }
                    Some("wallpaper") => {
                        if let [_, id, pid, app, path] = m.as_slice() {
                            let path = link::path_of(path);
                            self.ask_wallpaper(id, pid.parse().unwrap_or(0), app, &path);
                        }
                    }
                    Some("cancel") => {
                        if let Some(id) = m.get(1) {
                            if let Ok(n) = id.parse() {
                                self.prompts.cancel_portal(n);
                                self.drop_preview(n);
                                self.take_shot(n);
                            }
                            self.portal.retain(|a| match a {
                                PortalAsk::Pick { id: i, .. } | PortalAsk::Open { id: i, .. } => {
                                    i != id
                                }
                            });
                            let task = format!("{PICKER}{id}");
                            self.tasks.close(&task, rt::now_ms());
                        }
                    }
                    _ => {}
                },
            }
        }
        self.dirty = true;
    }

    fn keyring_said(&mut self, m: ToShell) {
        if self.debug {
            eprintln!("gh0st shell: keyring {m:?}");
        }
        match m {
            ToShell::Ready => {}
            ToShell::Unlocked => {
                self.keyring_open = true;
                self.prompts.remove(&Origin::Stale);
                self.prompts.remove(&Origin::Open);
            }
            ToShell::Wrong => {
                // The old password was wrong too: ask again.
                self.prompts.push(stale_ask(true));
            }
            ToShell::Stale => self.prompts.push(stale_ask(false)),
            ToShell::Broken => {
                self.prompts.remove(&Origin::Stale);
                self.toast("The keyring can't read its file");
            }
            ToShell::AskPassword { id, reason, retry } => {
                self.prompts.push(Ask {
                    origin: Origin::Daemon(id),
                    kind: Kind::Password { reason, retry },
                });
                self.light_for_question();
            }
            ToShell::AskApprove { id, app, what } => {
                self.prompts.push(Ask {
                    origin: Origin::Daemon(id),
                    kind: Kind::Approve { app, what },
                });
                self.light_for_question();
            }
            ToShell::Cancel { id } => self.prompts.cancel(id),
        }
    }

    /// A question nobody can see waits for ever: light the screen. Past
    /// Lock after that is the lock screen; the question shows after it.
    fn light_for_question(&mut self) {
        let now = rt::now_ms();
        if self.screen == Screen::Off && !self.app_front() {
            self.wake(now);
        }
        self.last_input = now;
        self.undim();
    }

    /// An app asks for the user's name: the app in front, or a program
    /// it started, gets a yes or no. Anything else is refused.
    fn ask_account(&mut self, id: &str, pid: i32, app: &str) {
        match (id.parse(), self.front_asker(pid, app)) {
            (Ok(n), Some(app)) => {
                self.prompts.push(Ask {
                    origin: Origin::Portal(n, "account"),
                    kind: Kind::Approve {
                        app,
                        what: "see your name".into(),
                    },
                });
                self.light_for_question();
            }
            _ => {
                self.services.say_session(&["account", id, "deny"]);
            }
        }
    }

    /// Who asks, as the question names them, when `pid` belongs to the
    /// app in front; None for anything else. A program run inside the app
    /// (`/usr/bin/foo` in the terminal) reads "foo in Terminal".
    fn front_asker(&self, pid: i32, app: &str) -> Option<String> {
        let t = self.tasks.front()?;
        if pid <= 0 || !gh0st_core::procfs::belongs_to(pid, t.pgid) {
            return None;
        }
        Some(match app.rsplit_once('/') {
            Some((_, exe)) => {
                gh0st_core::i18n::tr_args("{exe} in {app}", &[("{exe}", exe), ("{app}", &t.name)])
            }
            None => app.to_string(),
        })
    }

    /// An app wants `path`, already fitted to the screen, as the
    /// wallpaper. The question shows over the picture itself.
    fn ask_wallpaper(&mut self, id: &str, pid: i32, app: &str, path: &Path) {
        let m = self.t.m;
        if self.preview.len() >= FROZEN_MAX {
            self.services.say_session(&["wallpaper", id, "deny"]);
            return;
        }
        let pic = wallpaper::load(path, m.width as usize, m.height as usize);
        match (id.parse::<u64>(), pic, self.front_asker(pid, app)) {
            (Ok(n), Some(pic), Some(app)) => {
                let baked = wallpaper::bake(&pic, &self.t.c, m.bar_h as usize, m.hint_h as usize);
                self.preview.push((n, baked));
                self.prompts.push(Ask {
                    origin: Origin::Portal(n, "wallpaper"),
                    kind: Kind::Approve {
                        app,
                        what: "make this your wallpaper".into(),
                    },
                });
                self.light_for_question();
            }
            _ => {
                self.services.say_session(&["wallpaper", id, "deny"]);
            }
        }
    }

    /// Memory is short: every app that speaks the link hears it, in front
    /// or behind.
    fn low_memory(&mut self, level: &str) {
        if self.debug {
            eprintln!("gh0st shell: low memory {level}");
        }
        for t in self.tasks.iter() {
            if let Some(l) = t.link.as_ref().filter(|_| t.link_v >= 2) {
                l.send(&["lowmem", level]);
            }
        }
    }

    /// The device locked or unlocked: every app on link version 3 hears it,
    /// in front or behind. The Desktop locks its TV with it.
    fn lock_apps(&mut self, locked: bool) {
        if self.apps_locked == locked {
            return;
        }
        self.apps_locked = locked;
        for t in self.tasks.iter() {
            if let Some(l) = t.link.as_ref().filter(|_| t.link_v >= 3) {
                l.send(&["lock", if locked { "1" } else { "0" }]);
            }
        }
    }

    fn drop_preview(&mut self, id: u64) {
        let had = self.preview.len();
        self.preview.retain(|(i, _)| *i != id);
        if self.preview.len() != had {
            self.full_flush = true;
        }
    }

    /// The frozen screen of request `id`, which no longer keeps it.
    fn take_shot(&mut self, id: u64) -> Option<Canvas> {
        let at = self.shot.iter().position(|(i, _)| *i == id)?;
        Some(self.shot.swap_remove(at).1)
    }

    /// The answer to a portal's question. A screenshot is saved now, and
    /// its path goes with the answer.
    fn answer_portal(&mut self, id: u64, verb: &str, answer: Answer) {
        let mut word = match answer {
            Answer::Once => "once",
            Answer::Always => "always",
            Answer::Deny => "deny",
        };
        self.drop_preview(id);
        let shot = self.take_shot(id);
        let mut fields = vec![verb.to_string(), id.to_string()];
        if verb == "shot" && answer != Answer::Deny {
            match shot.map(|c| save_screenshot(&c)) {
                Some(Ok(p)) => fields.push(link::path_field(&p)),
                Some(Err(e)) => {
                    self.toast(gh0st_core::i18n::tr_arg(
                        "Screenshot failed: {error}",
                        "{error}",
                        &e,
                    ));
                    word = "fail";
                }
                None => word = "fail",
            }
        }
        fields.insert(2, word.to_string());
        let fields: Vec<&str> = fields.iter().map(String::as_str).collect();
        self.services.say_session(&fields);
    }

    /// `gh0st session` relays an inhibit as the app's `awake`. `pid:N` is a
    /// program outside apps: its task is the one that started it.
    fn inhibit(&mut self, stem: &str, on: bool) {
        let file = format!("{stem}.desktop");
        let pid = stem
            .strip_prefix("pid:")
            .and_then(|p| p.parse::<i32>().ok());
        let task = self.tasks.iter_mut().find(|t| match pid {
            Some(p) => p > 0 && gh0st_core::procfs::belongs_to(p, t.pgid),
            None => t.id == file,
        });
        if let Some(t) = task {
            t.inhibited = on;
        }
        if on && self.tasks.front().is_some_and(|t| t.inhibited) {
            self.undim();
        }
    }

    /// What waited for every key to come up.
    fn run_pending(&mut self, now: u64) {
        if self.lock_holds() {
            // Queued before the lock, it dies with it. Kept, it would stop
            // the lock screen drawing and bring the app up past it.
            self.pending = None;
            return;
        }
        // The app comes back once the lock screen has slid off it.
        if !self.held.is_empty() || self.lock_slide.is_some() {
            return;
        }
        match self.pending.take() {
            Some(Pending::Pause) => self.pause_front(now),
            Some(Pending::Resume(id)) => self.resume(&id, now),
            Some(Pending::Open(id, files)) => self.open_over_front(&id, &files, now),
            Some(Pending::Leave) => self.leave_front(now),
            Some(Pending::Lock) => self.lock_over_app(now),
            None => {}
        }
    }

    /// Tells `gh0st session` which app is in front when that changes: only
    /// it may use the clipboard.
    fn tell_front(&mut self) {
        let front = self.tasks.front().map_or(0, |t| t.pgid);
        if front != self.front_told && self.services.say_session(&["front", &front.to_string()]) {
            self.front_told = front;
        }
    }

    /// A daemon died and was started again: what it held is gone, and so
    /// are its questions. The other's stay.
    fn daemon_died(&mut self, w: Which) {
        match w {
            Which::Session => {
                self.front_told = -1;
                self.drop_portal();
                // The new one says again what plays.
                self.playing = None;
                if self.screen == Screen::Locked {
                    self.dirty = true;
                }
            }
            Which::Keyring => {
                self.keyring_open = false;
                self.prompts.retain(|o| {
                    matches!(o, Origin::Portal(..) | Origin::Launch(_) | Origin::Root(_))
                });
            }
        }
        if self.screen == Screen::Prompt && self.prompts.is_empty() {
            self.prompt_leave();
        }
    }

    /// The old `gh0st session` is gone and the new one numbers requests
    /// afresh: nothing kept for the old ones may answer the new.
    fn drop_portal(&mut self) {
        self.prompts.retain(|o| !matches!(o, Origin::Portal(..)));
        self.portal.clear();
        self.shot.clear();
        if !self.preview.is_empty() {
            self.preview.clear();
            self.full_flush = true;
        }
        let now = rt::now_ms();
        let choosers: Vec<String> = self
            .tasks
            .iter()
            .filter(|t| t.id.starts_with(PICKER))
            .map(|t| t.id.clone())
            .collect();
        for id in choosers {
            self.tasks.close(&id, now);
            self.orphans.push(id);
        }
        for t in self.tasks.iter_mut() {
            t.inhibited = false;
        }
    }

    /// A daemon kept dying: say so, as a notice that stays.
    fn daemon_gave_up(&mut self, w: Which) {
        let (tag, title) = match w {
            Which::Keyring => ("keyring", "The keyring stopped"),
            Which::Session => ("session", "Notifications stopped"),
        };
        let n = Notice {
            app: "gh0st".into(),
            tag: tag.into(),
            title: title.into(),
            body: gh0st_core::i18n::tr("It kept failing to start. Restart the device.").into(),
            tone: notify::Tone::Critical,
            time: notify::now_secs(),
            ..Notice::default()
        };
        let _ = notify::post(&notify::user_dir(), &n);
    }

    /// Acts on the next portal request once nothing else is under way.
    /// Only the app in front, or a program it started, may ask.
    fn maybe_portal(&mut self, now: u64) {
        if self.portal.is_empty()
            || self.pending.is_some()
            || !self.held.is_empty()
            || self.screen == Screen::Prompt
            || self.locked()
        {
            return;
        }
        let Some(ask) = self.portal.pop_front() else {
            return;
        };
        let (id, pid) = match &ask {
            PortalAsk::Pick { id, pid } | PortalAsk::Open { id, pid, .. } => (id.clone(), *pid),
        };
        let front = self.tasks.front().map(|t| t.pgid);
        let allowed = front.is_some_and(|g| pid > 0 && gh0st_core::procfs::belongs_to(pid, g));
        if !allowed {
            if self.debug {
                eprintln!("gh0st shell: portal {id} refused: pid {pid} is not in front");
            }
            self.services.say_session(&["refuse", &id]);
            return;
        }
        match ask {
            PortalAsk::Open { path, .. } => {
                let ok = self.open_file(None, path);
                self.services
                    .say_session(&[if ok { "done" } else { "refuse" }, &id]);
            }
            // A chooser of a session that died may still be closing under
            // this id: the new request must not take its place.
            PortalAsk::Pick { .. } if self.tasks.get(&format!("{PICKER}{id}")).is_some() => {
                self.services.say_session(&["refuse", &id]);
            }
            PortalAsk::Pick { .. } => {
                let Some(files) = self
                    .openers
                    .iter()
                    .chain(&self.apps)
                    .find(|a| a.ours && a.file == "files.desktop")
                    .cloned()
                else {
                    self.services.say_session(&["refuse", &id]);
                    return;
                };
                let mut picker = files;
                let program = picker.entry.exec.split_whitespace().next().unwrap_or("");
                picker.entry.exec = format!("{program} --pick {id}");
                picker.file = format!("{PICKER}{id}");
                picker.entry.background = false;
                self.openers.push(picker);
                self.open_over_front(&format!("{PICKER}{id}"), &[], now);
                self.openers.retain(|a| !a.file.starts_with(PICKER));
                match self.tasks.get(&format!("{PICKER}{id}")) {
                    Some(t) => {
                        let pgid = t.pgid.to_string();
                        self.services.say_session(&["picker", &id, &pgid]);
                    }
                    None => {
                        self.services.say_session(&["refuse", &id]);
                    }
                }
            }
        }
    }

    /// Shows the next question when nothing else is in the way. Over an
    /// app, it parks the app first; never over the lock screen or the dark.
    fn maybe_prompt(&mut self, now: u64) {
        if self.screen == Screen::Prompt {
            if self.prompts.is_empty() && self.pending.is_none() {
                self.prompt_leave();
            }
            return;
        }
        if self.prompts.is_empty()
            || self.pending.is_some()
            || !self.held.is_empty()
            || self.locked()
        {
            return;
        }
        // Every key is up (checked above): park the app now. A pending
        // handover would wait for a key that may never come.
        if self.app_front() {
            self.prompt_over_front(now);
            return;
        }
        self.prompt_from = self.screen;
        self.prompt_app = None;
        self.open_prompt();
    }

    fn open_prompt(&mut self) {
        self.home_menu = None;
        self.switcher.cancel_hold();
        self.screen = Screen::Prompt;
        self.full_flush = true;
        self.dirty = true;
        self.sync_grab();
    }

    /// Parks the app in front, then asks. An app that can't be parked (run
    /// through sudo, or holding the keyboard) could read the answer: the
    /// question is refused instead.
    fn prompt_over_front(&mut self, now: u64) {
        if self.prompts.is_empty() {
            return;
        }
        match self.park_front(now) {
            Ok(id) => {
                self.take_screen();
                self.prompt_from = Screen::Home;
                self.prompt_app = Some(id);
                self.open_prompt();
            }
            Err(name) => {
                let why = match name {
                    Some(n) => {
                        gh0st_core::i18n::tr_arg("{app} holds the screen: can't ask", "{app}", n)
                    }
                    None => "Can't ask now".into(),
                };
                self.refuse_prompts(&why);
            }
        }
    }

    fn prompt_leave(&mut self) {
        self.prompts.checking = false;
        // Home under a resuming app is never drawn: the loop skips frames
        // while it comes back.
        self.screen = match self.prompt_from {
            Screen::Switcher | Screen::Notices => self.prompt_from,
            _ => Screen::Home,
        };
        if let Some(id) = self.prompt_app.take()
            && self.tasks.get(&id).is_some_and(|t| t.resumable())
        {
            self.pending = Some(Pending::Resume(id));
        }
        self.full_flush = true;
        self.dirty = true;
        self.sync_grab();
    }

    /// Every waiting question is answered no.
    fn refuse_prompts(&mut self, why: &str) {
        while let Some(a) = self.prompts.current().cloned() {
            match a.origin {
                Origin::Daemon(id) => {
                    self.services.tell(&ToDaemon::Answer {
                        id,
                        answer: Answer::Deny,
                    });
                }
                Origin::Portal(id, verb) => self.answer_portal(id, verb, Answer::Deny),
                Origin::Launch(file) => self.answer_launch(&file, None),
                // Not the user's no: it doesn't count against the app.
                Origin::Root(id) => {
                    if let Some(r) = self.root_ask.as_mut() {
                        r.busy(id, why);
                    }
                }
                _ => {}
            }
            self.prompts.done();
        }
        self.toast(why.to_string());
        if self.screen == Screen::Prompt {
            self.prompt_leave();
        }
    }

    /// The user's word on what an app declared: always or never is kept,
    /// once is for this open. No word (it couldn't be asked): it doesn't
    /// open.
    fn answer_launch(&mut self, file: &str, answer: Option<Answer>) {
        let Some((app, files)) = self.asking_launch.take_if(|(a, _)| a.file == file) else {
            return;
        };
        let keep = match answer {
            None => return,
            Some(Answer::Once) => {
                self.grant_once = Some(app.file.clone());
                None
            }
            Some(Answer::Always) => Some(true),
            Some(Answer::Deny) => Some(false),
        };
        if let Some(on) = keep {
            let key = apps::app_key(&app.file, "keyboard");
            if let Err(e) = Config::update(&config::default_path(), |c| c.set_bool(&key, on)) {
                eprintln!("gh0st shell: save {key}: {e}");
                self.toast("Couldn't save the answer");
                return;
            }
            if !on {
                self.toast("Change it in Settings > Apps");
            }
        }
        self.launch_next = Some((app, files));
    }

    /// Starts the app whose question was answered, once the prompt is
    /// gone and every key is up.
    fn launch_answered(&mut self) {
        if self.screen == Screen::Prompt
            || self.pending.is_some()
            || !self.held.is_empty()
            || self.locked()
        {
            return;
        }
        if let Some((app, files)) = self.launch_next.take() {
            self.launch(&app, &files);
        }
    }

    /// What root's helper said about an app's sudo.
    fn root_asked(&mut self, e: crate::rootask::Event) {
        use crate::rootask::Event;
        if self.debug {
            eprintln!("gh0st shell: root {e:?}");
        }
        match e {
            Event::Ask {
                id,
                stem,
                retry,
                command,
            } => {
                // Asked only of a user looking at the app that asks: a
                // sudo from behind, or under the lock, fails at once.
                let front = if self.screen == Screen::Prompt {
                    self.prompt_app.as_deref()
                } else {
                    self.tasks.front().map(|t| t.id.as_str())
                };
                let front = front.map(|f| f.strip_suffix(".desktop").unwrap_or(f));
                if let Some(why) = root_guard(self.screen, self.lock_holds(), front, &stem) {
                    if let Some(r) = self.root_ask.as_mut() {
                        r.busy(id, why);
                    }
                    return;
                }
                let name = self
                    .apps
                    .iter()
                    .find(|a| a.id() == stem)
                    .map_or(stem.clone(), |a| a.entry.name.clone());
                self.prompts.push(Ask {
                    origin: Origin::Root(id),
                    kind: Kind::Password {
                        reason: gh0st_core::i18n::tr_args(
                            "{name} wants to run: {command}",
                            &[("{name}", &name), ("{command}", &command)],
                        ),
                        retry,
                    },
                });
                // Lit already (the guard): this only undims.
                self.light_for_question();
            }
            Event::Done(id) | Event::Gone(id) => self.prompts.remove(&Origin::Root(id)),
            Event::Locked(id, secs) => {
                self.prompts.remove(&Origin::Root(id));
                self.toast(gh0st_core::i18n::tr_arg(
                    "Too many tries: wait {secs} s",
                    "{secs}",
                    secs,
                ));
            }
        }
        if self.screen == Screen::Prompt && self.prompts.is_empty() {
            self.prompt_leave();
        }
        self.dirty = true;
    }

    /// Root's questions go when the screen locks or goes dark: an app's
    /// sudo is asked only of a user looking at it.
    fn drop_root_asks(&mut self, why: &str) {
        let ids = self.prompts.roots();
        if ids.is_empty() {
            return;
        }
        if let Some(r) = self.root_ask.as_mut() {
            for &id in &ids {
                r.busy(id, why);
            }
        }
        self.prompts.retain(|o| !matches!(o, Origin::Root(_)));
        self.dirty = true;
    }

    /// The user's word on an app's sudo: the password, or no.
    fn answer_root(&mut self, id: u64, pw: Option<&[u8]>) {
        if let Some(r) = self.root_ask.as_mut() {
            r.answer(id, pw);
        }
    }

    fn prompt_key(&mut self, k: &Key, now: u64) {
        match self.prompts.key(k, now) {
            prompt::Action::None => {}
            prompt::Action::Redraw => self.dirty = true,
            // Root's helper checks it, with its own waits.
            prompt::Action::Check(mut pw)
                if matches!(
                    self.prompts.current(),
                    Some(Ask {
                        origin: Origin::Root(_),
                        ..
                    })
                ) =>
            {
                if let Some(Origin::Root(id)) = self.prompts.current().map(|a| a.origin.clone()) {
                    self.answer_root(id, Some(&pw));
                }
                password::wipe(&mut pw);
                self.dirty = true;
            }
            prompt::Action::Check(mut pw) => {
                if self.tries.wait(password::boottime()) > 0 {
                    password::wipe(&mut pw);
                    self.prompts.checking = false;
                    self.toast("Too many tries: wait a little");
                } else {
                    self.tries.fails += 1;
                    self.tries.last = password::boottime();
                    self.save_tries();
                    let input = password::chkpwd_input(&pw);
                    self.run_prompt_check(input);
                    self.try_vault(pw);
                }
                self.dirty = true;
            }
            prompt::Action::Old(pw) => {
                let mut m = ToDaemon::Old { pw };
                self.services.tell(&m);
                m.wipe();
                self.prompts.done();
                self.dirty = true;
            }
            prompt::Action::Answer(origin, answer) => {
                match origin {
                    Origin::Daemon(id) => {
                        self.services.tell(&ToDaemon::Answer { id, answer });
                    }
                    Origin::Portal(id, verb) => self.answer_portal(id, verb, answer),
                    Origin::Launch(file) => self.answer_launch(&file, Some(answer)),
                    _ => {}
                }
                self.prompts.done();
                self.dirty = true;
            }
            prompt::Action::Dismiss(origin) => {
                match origin {
                    Origin::Daemon(id) => {
                        self.services.tell(&ToDaemon::Answer {
                            id,
                            answer: Answer::Deny,
                        });
                    }
                    Origin::Portal(id, verb) => self.answer_portal(id, verb, Answer::Deny),
                    Origin::Launch(file) => self.answer_launch(&file, Some(Answer::Deny)),
                    Origin::Root(id) => self.answer_root(id, None),
                    _ => {}
                }
                if let Some(mut old) = self.prompt_input.take() {
                    password::wipe(&mut old);
                }
                self.prompts.done();
                self.dirty = true;
            }
            prompt::Action::Color(origin, (x, y)) => {
                if let Origin::Portal(id, _) = origin {
                    let picked = self
                        .take_shot(id)
                        .map(|c| gh0st_ui::color::to_rgb8(c.get(x, y)));
                    let id = id.to_string();
                    match picked {
                        Some([r, g, b]) => self.services.say_session(&[
                            "color",
                            &id,
                            "ok",
                            &r.to_string(),
                            &g.to_string(),
                            &b.to_string(),
                        ]),
                        None => self.services.say_session(&["color", &id, "deny"]),
                    };
                    self.drop_preview(origin_id(&origin));
                }
                self.prompts.done();
                self.dirty = true;
            }
        }
    }

    fn run_prompt_check(&mut self, mut input: Vec<u8>) {
        let prog = self.test_prog("GH0ST_CHKPWD", password::CHKPWD);
        let user = self.user.clone();
        if self.start_job_with(
            JobKind::PromptCheck,
            &[&prog, &user, "nonull"],
            Some(&input),
        ) {
            self.prompt_pid = self.jobs.last().map_or(0, |(_, j)| j.pid);
            if let Some(mut old) = self.prompt_input.replace(input) {
                password::wipe(&mut old);
            }
        } else {
            password::wipe(&mut input);
            self.prompts.checked_wrong();
            self.toast("Can't check the password");
        }
    }

    /// The prompt's password was checked: a right one goes to the keyring.
    fn prompt_checked(&mut self, j: &Job) {
        let Some(mut input) = self.prompt_input.take() else {
            return;
        };
        let stale = j.pid != self.prompt_pid || !self.prompts.checking;
        let result = password::chkpwd_result(j.code());
        if stale {
            // The vault opened on the same password meanwhile and the
            // prompt went: the check still counts for the backoff.
            if result == password::Check::Right {
                self.tries = Tries::default();
                self.save_tries();
            }
            password::wipe(&mut input);
            return;
        }
        match result {
            password::Check::Right => {
                self.tries = Tries::default();
                self.save_tries();
                let pw = input.strip_suffix(&[0]).unwrap_or(&input).to_vec();
                let origin = self.prompts.current().map(|a| a.origin.clone());
                let mut m = match origin {
                    Some(Origin::Daemon(id)) => ToDaemon::Password { id, pw },
                    _ => ToDaemon::Unlock { pw },
                };
                self.services.tell(&m);
                m.wipe();
                self.prompts.done();
            }
            password::Check::Wrong => self.prompts.checked_wrong(),
            password::Check::Broken => {
                // Not a try: nothing checked it. Unchecked, it can't open
                // the vault either.
                self.tries.fails = self.tries.fails.saturating_sub(1);
                self.save_tries();
                self.prompts.checked_wrong();
                self.toast("Can't check the password");
            }
        }
        password::wipe(&mut input);
        self.dirty = true;
    }

    /// The program for a password check: a test's stand-in under `--sim`
    /// only. On a device, nothing in the environment picks what reads the
    /// login password.
    fn test_prog(&self, var: &str, real: &str) -> String {
        match self.sim.then(|| std::env::var(var).ok()).flatten() {
            Some(p) => p,
            None => real.into(),
        }
    }

    fn save_tries(&self) {
        if let Some(p) = &self.tries_path {
            let _ = self.tries.save(p);
        }
    }

    /// Asks `passwd -S` again: Settings may have changed the password.
    fn probe_account(&mut self) {
        if self.probing {
            return;
        }
        let prog = self.test_prog("GH0ST_PASSWD", "passwd");
        self.probing = self.start_job(JobKind::Passwd, &[&prog, "-S"]);
    }

    /// What stock APPLaunch did at boot, and every stock app does at start:
    /// saved brightness and volume back on.
    fn boot_restore(&mut self) {
        // As stock: the saved level, or full when none is saved. The panel
        // may be dark from the previous launcher's idle timeout.
        if let Some(bl) = &self.backlight {
            let saved = self
                .config
                .get_int(config::key::BRIGHTNESS)
                .filter(|&r| r > 0);
            let _ = bl.set(saved.map(|r| r as u32).unwrap_or(bl.max));
        }
        if let Some(v) = self.config.get_int(config::key::VOLUME) {
            let v = format!("{}%", v.clamp(0, 100));
            child::fire(&["wpctl", "set-volume", "@DEFAULT_AUDIO_SINK@", &v]);
        }
    }

    /// Writes one change to config.json, read again first so keys others
    /// wrote meanwhile stay.
    fn save_config(&mut self, f: impl FnOnce(&mut Config)) {
        let path = config::default_path();
        match Config::update(&path, f) {
            Ok(c) => self.config = c,
            Err(e) => eprintln!("gh0st shell: saving {}: {e}", path.display()),
        }
    }

    /// Re-reads config.json. Settings and stock apps write it while the shell
    /// waits, so it is read again after every app and before every write.
    fn reload_config(&mut self) {
        let before = gh0st_core::i18n::language();
        self.config = Config::load(&config::default_path());
        gh0st_core::i18n::set_language(gh0st_core::i18n::Language::of(&self.config));
        if before != gh0st_core::i18n::language() {
            self.sync_notices();
        }
        self.t.c = theme::named(self.config.palette_name());
        self.home.set_layout(Layout::of(&self.config));
        self.home.set_sort(Sort::of(&self.config));
        self.terminal = terminal_of(&self.config);
        self.dark_ms = self.config.dark_ms();
        self.lock_password = self.config.lock_password();
        self.lock_media = self.config.lock_media();
        self.lock_after_ms = self.config.lock_after_ms();
        self.dark_wifi_ms = self.config.dark_wifi_ms();
        self.set_animations();
        self.rebake();
        self.dirty = true;
    }

    /// Bakes the wallpaper again when its setting, the palette or its file
    /// changed. `GH0ST_WALLPAPER` overrides the setting, for sims.
    fn rebake(&mut self) {
        let setting = std::env::var("GH0ST_WALLPAPER")
            .unwrap_or_else(|_| self.config.wallpaper().to_string());
        let dir = config::default_path()
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default();
        let file = wallpaper::picture_path(&dir);
        let age = (setting == wallpaper::OWN)
            .then(|| std::fs::metadata(&file).and_then(|m| m.modified()).ok())
            .flatten();
        let from = (setting.clone(), self.t.c.name, age);
        if self.wall_from.as_ref() == Some(&from) {
            return;
        }
        let m = self.t.m;
        let (w, h) = (m.width as usize, m.height as usize);
        // A bake costs about 150 ms on the device; a cached one is a read.
        let key = format!("{setting} {} {age:?}", self.t.c.name);
        let cache = wall_cache();
        let cached = cache
            .as_deref()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|b| wallpaper::from_cache(&b, &key, w * h));
        self.wall = cached.or_else(|| {
            let pic = if setting == wallpaper::OWN {
                wallpaper::load(&file, w, h)
            } else {
                wallpaper::builtin(&setting, &self.t.c, w, h)
            }?;
            let b = wallpaper::bake(&pic, &self.t.c, m.bar_h as usize, m.hint_h as usize);
            if let Some(p) = &cache {
                let _ = p.parent().map(std::fs::create_dir_all);
                let _ = config::write_atomic(p, &wallpaper::cache_bytes(&b, &key));
            }
            Some(b)
        });
        self.wall_from = Some(from);
        self.full_flush = true;
    }

    fn rescan(&mut self) {
        let terminal_ok = desktop_first_token_runs(&self.terminal);
        let runs = |a: &App| !a.entry.terminal || terminal_ok;
        // One read for home, the openers and the seen file. The seen file
        // takes hidden apps too: one shown later is not a new install.
        let all = apps::scan_all(&self.dirs, &self.config, gh0st_core::desktop::is_executable);
        let seen = apps::record_seen(&apps::seen_path(), all.iter().map(|a| a.file.as_str()))
            .unwrap_or_else(|e| {
                eprintln!("gh0st shell: recording apps: {e}");
                HashMap::new()
            });
        self.openers = all
            .iter()
            .filter(|a| a.opens_files() && runs(a))
            .cloned()
            .collect();
        let apps: Vec<App> = all.into_iter().filter(|a| a.listed() && runs(a)).collect();
        let entries = apps
            .iter()
            .map(|a| Entry {
                seen: seen.get(&a.file).copied().unwrap_or(0),
                ..self.entry_for(a)
            })
            .collect();
        self.apps = apps;
        let live: Vec<&PathBuf> = self
            .apps
            .iter()
            .filter_map(|a| match &a.icon {
                IconRef::Path(p) => Some(p),
                _ => None,
            })
            .collect();
        self.pictures.retain(|p, _| live.contains(&p));
        self.home.replace_entries(entries, &self.pins);
        self.dirty = true;
    }

    /// A decoded icon, reused until its file changes.
    fn picture(&mut self, path: &Path) -> Option<Rc<Picture>> {
        let mtime = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        if let Some((m, p)) = self.pictures.get(path)
            && *m == mtime
        {
            return Some(p.clone());
        }
        let Ok(Icon::Picture(p)) = Icon::picture(path, &self.t) else {
            return None;
        };
        self.pictures.insert(path.to_path_buf(), (mtime, p.clone()));
        Some(p)
    }

    fn entry_for(&mut self, a: &App) -> Entry {
        let tint = a
            .file
            .bytes()
            .fold(0usize, |h, b| h.wrapping_mul(31).wrapping_add(b as usize));
        let custom = self
            .config
            .get_str(&apps::app_key(&a.file, "icon"))
            .and_then(symbol);
        let icon = icon_for(&a.icon, a.ours, custom, tint, |p| self.picture(p));
        Entry {
            id: a.file.clone(),
            name: a.display_name().into(),
            note: a.display_comment().into(),
            icon,
            count: self.count_for(a),
            folder: apps::folder(&self.config, &a.file),
            is_folder: false,
            seen: 0,
        }
    }

    /// The number on app `a`'s badge: the largest `count` its notices
    /// carry, else how many it has.
    fn count_for(&self, a: &App) -> u32 {
        let mine = self.notices.iter().filter(|n| a.answers_to(&n.app));
        let (most, n) = mine.fold((0, 0), |(m, n), x| (m.max(x.count), n + 1));
        if most > 0 { most } else { n }
    }

    /// Watches the Network tools' folder once it exists.
    fn watch_tools(&mut self) {
        #[cfg(target_os = "linux")]
        if !self.sim
            && !self.watches.iter().any(|(w, _)| *w == Wake::Tools)
            && Path::new(nettools::JOBS).is_dir()
            && let Ok(w) = Watch::dirs(&[Path::new(nettools::JOBS)])
        {
            self.watches.push((Wake::Tools, w));
            self.tools = nettools::running(Path::new(nettools::JOBS));
            self.dirty = true;
        }
    }

    fn refresh_status(&mut self) {
        let (clock, at) = rt::clock_text(self.config.clock_24h());
        self.clock = clock;
        self.clock_at = at;
        self.battery = self.battery_dir.as_deref().and_then(battery::sample);
        self.net = status::network(Path::new("/sys/class/net"), Path::new("/proc/net/wireless"));
        self.bluetooth = status::bluetooth();
        let before = self.low.warning();
        let w = self.low.update(self.battery, rt::now_ms());
        if w != before {
            if w != Warning::None {
                self.sound(Sound::Warn);
            }
            self.dirty = true;
        }
        self.dirty = true;
    }

    /// The battery alone, on `POLL_MS`. A frame only if it changed.
    fn poll_battery(&mut self, now: u64) {
        self.battery_at = now + battery::POLL_MS;
        let r = self.battery_dir.as_deref().and_then(battery::sample);
        if r != self.battery {
            self.battery = r;
            let before = self.low.warning();
            let w = self.low.update(r, now);
            if w != before && w != Warning::None {
                self.sound(Sound::Warn);
            }
            self.dirty = true;
        }
    }

    fn app_front(&self) -> bool {
        self.tasks.front().is_some()
    }

    /// The clock and battery show: on the shell's own lit screens, and in
    /// the bar the shell lays over an app. The wake's deadline and its
    /// work both ask this, so a deadline never stays in the past.
    fn shows_status(&self) -> bool {
        self.app_bar.is_some() || (!self.app_front() && self.screen != Screen::Off)
    }

    fn polls_battery(&self) -> bool {
        self.shows_status() && self.screen != Screen::Off && self.battery_dir.is_some()
    }

    fn run(&mut self) -> i32 {
        let mut steps = Vec::new();
        let mut moved = Vec::new();
        let mut pointer_fds = Vec::new();
        let mut media_fds = Vec::new();
        let mut media_keys: Vec<MediaEvent> = Vec::new();
        loop {
            self.sync_app_bar();
            self.sync_pointers();
            let now = rt::now_ms();
            self.sync_cursor(now);
            self.sync_swipe(now, false);
            let app = self.app_front();
            // Not while an app is about to come back: it would flash. The
            // unlock's slide draws the app's own last frame, so it may.
            let resuming =
                matches!(self.pending, Some(Pending::Resume(_))) && self.lock_slide.is_none();
            if !app && self.dirty && self.screen != Screen::Off && !resuming {
                self.draw();
            }
            let now = rt::now_ms();
            if self.input.finished(now) {
                self.tasks.close_all(now);
                self.services.stop();
                return 0;
            }
            let shell = !app && self.screen != Screen::Off;
            let deadline = rt::earliest([
                // An app's bar of ours keeps the clock and battery too.
                self.shows_status().then_some(self.clock_at),
                self.polls_battery().then_some(self.battery_at),
                // Over an app no shell key repeats, so no repeat wakeups.
                (!app).then(|| self.kb.repeat_at()).flatten(),
                self.toast.as_ref().map(|t| t.1),
                (!app)
                    .then_some(self.tab_down.map(|t| t + LOCK_HOLD_MS))
                    .flatten(),
                self.rescan_at,
                self.player.deadline(),
                (shell && self.screen == Screen::Switcher && self.next_frame(now).is_none())
                    .then_some(self.stats_at)
                    .flatten(),
                (shell && self.screen == Screen::Switcher)
                    .then(|| self.switcher.hold_at())
                    .flatten(),
                (shell && self.screen == Screen::Notices)
                    .then(|| self.panel.hold_at())
                    .flatten(),
                (shell && self.screen == Screen::Home)
                    .then(|| self.esc_hold.at())
                    .flatten(),
                (shell && self.screen == Screen::Home)
                    .then(|| self.power.as_ref().and_then(Power::hold_at))
                    .flatten(),
                (shell && self.screen == Screen::Home && self.power.is_none())
                    .then(|| self.home.marquee_at())
                    .flatten(),
                self.dark_at(),
                self.dim_at(),
                (shell && self.screen == Screen::Locked)
                    .then(|| self.lock.next_at())
                    .flatten(),
                (shell && self.lock_waiting()).then_some(now + 1000),
                self.wifi_off_at(),
                self.keyring_lock_at(),
                self.apps_lock_at(),
                (self.low.warning() == Warning::Countdown).then_some(now + 1000),
                self.input.next_at(),
                self.media_gesture.next_at(),
                shell
                    .then(|| match self.paced {
                        true => Some(now),
                        false => self.next_frame(now),
                    })
                    .flatten(),
                app.then(|| self.esc.next_at()).flatten(),
                app.then(|| self.tab_hold.next_at()).flatten(),
                (shell
                    && self
                        .tasks
                        .iter()
                        .any(|t| t.state == tasks::State::Background && !t.quiet))
                .then_some(now + GUARD_MS),
                (app && [&self.banner, &self.popup]
                    .into_iter()
                    .flatten()
                    .any(Overlay::needs_refresh))
                .then_some(now + overlay::REFRESH_MS),
                self.tasks.next_at(now),
                self.cursor.next_at(self.cursor.wanted(self.cursor_shows())),
                self.swipe
                    .as_ref()
                    .and_then(|s| s.pending.map(|_| s.at + mouse::FRAME_MS)),
            ]);
            let mut fds = vec![rt::pollfd(self.input.fd()), rt::pollfd(self.signals.fd())];
            fds.extend(self.watches.iter().map(|(_, w)| rt::pollfd(w.fd())));
            let jobs_at = fds.len();
            fds.extend(self.jobs.iter().map(|(_, j)| rt::pollfd(j.fd())));
            let links: Vec<(i32, i32)> = self
                .tasks
                .iter()
                .filter_map(|t| t.link.as_ref().map(|l| (t.pgid, l.fd())))
                .collect();
            let links_at = fds.len();
            fds.extend(links.iter().map(|&(_, fd)| rt::pollfd(fd)));
            let services_at = fds.len();
            fds.extend(self.services.fds().into_iter().map(rt::pollfd));
            // Each device, then the watch: `Pointers::fds` keeps that order.
            pointer_fds.clear();
            if let Some(p) = &self.pointers {
                p.fds(&mut pointer_fds);
            }
            let pointers_at = fds.len();
            fds.extend(pointer_fds.iter().map(|&fd| rt::pollfd(fd)));
            // Each media device, then the watch, as `MediaKeys::fds`.
            media_fds.clear();
            self.media.fds(&mut media_fds);
            let media_at = fds.len();
            fds.extend(media_fds.iter().map(|&fd| rt::pollfd(fd)));
            let root_fds = self.root_ask.as_ref().map(|r| r.fds()).unwrap_or_default();
            let root_at = fds.len();
            fds.extend(root_fds.iter().map(|&fd| rt::pollfd(fd)));
            if let Err(e) = rt::wait(&mut fds, deadline) {
                eprintln!("gh0st shell: poll: {e}");
                return 1;
            }
            self.wake_at = Instant::now();
            let now = rt::now_ms();
            if self.debug {
                let ready: Vec<usize> = (0..fds.len()).filter(|&i| rt::readable(&fds[i])).collect();
                eprintln!(
                    "wake at {} fds {ready:?} deadline {:?}",
                    now - self.t0,
                    deadline.map(|d| d as i64 - (now as i64))
                );
            }
            if rt::readable(&fds[1]) {
                for sig in self.signals.drain() {
                    match sig {
                        libc::SIGCHLD => self.reap(),
                        libc::SIGHUP => self.rescan(),
                        // `pkill -USR1 gh0st`: a screenshot without a key,
                        // for checking the panel over SSH.
                        libc::SIGUSR1 => {
                            let _ = self.screenshot();
                        }
                        _ => {
                            self.tasks.close_all(now);
                            self.services.stop();
                            if self.bye.is_none() && !self.sim && system_stopping() {
                                self.bye = Some(false);
                            }
                            if let Some(restart) = self.bye {
                                eprintln!("gh0st shell: the system is going down");
                                self.draw_bye(restart);
                            }
                            return 0;
                        }
                    }
                }
            }
            let (mut apps_changed, mut status_changed, mut notices_changed) = (false, false, false);
            let (mut tools_changed, mut root_changed) = (false, false);
            for (i, (wake, w)) in self.watches.iter().enumerate() {
                if rt::readable(&fds[2 + i]) && w.drain() {
                    match wake {
                        Wake::Apps => apps_changed = true,
                        Wake::Status => status_changed = true,
                        Wake::Notices => notices_changed = true,
                        Wake::Tools => tools_changed = true,
                        Wake::Root => root_changed = true,
                    }
                }
            }
            if notices_changed {
                self.reload_notices(true);
            }
            if tools_changed {
                self.tools = nettools::running(Path::new(nettools::JOBS));
                self.dirty = true;
            }
            if root_changed {
                self.rooted = root::running(Path::new(root::JOBS));
                self.dirty = true;
            }
            if apps_changed {
                // A shell older than the tools' folder: the upgrade that
                // makes it brings new apps too.
                self.watch_tools();
                // Apps change in bursts while the Store installs; settle first.
                self.rescan_at = Some(now + RESCAN_DEBOUNCE_MS);
            }
            if status_changed {
                self.refresh_status();
                self.scan_drives();
            }
            for (i, (_, j)) in self.jobs.iter_mut().enumerate() {
                if rt::readable(&fds[jobs_at + i]) {
                    j.read();
                }
            }
            self.finish_jobs();
            for (i, &(pgid, _)) in links.iter().enumerate() {
                if rt::readable(&fds[links_at + i]) {
                    self.read_link(pgid);
                }
            }
            if fds[services_at..pointers_at].iter().any(rt::readable) {
                self.services_said();
            }
            media_keys.clear();
            for (i, &fd) in media_fds.iter().enumerate() {
                let revents = fds[media_at + i].revents;
                if revents != 0 {
                    self.media.ready(fd, revents, &mut media_keys);
                }
            }
            for e in media_keys.drain(..) {
                self.on_media_key(e, now);
            }
            if fds[root_at..].iter().any(rt::readable) {
                let ready: Vec<bool> = fds[root_at..].iter().map(rt::readable).collect();
                let events = self
                    .root_ask
                    .as_mut()
                    .map(|r| r.ready(&ready))
                    .unwrap_or_default();
                for e in events {
                    self.root_asked(e);
                }
            }
            steps.clear();
            self.input.steps(now, rt::readable(&fds[0]), &mut steps);
            for &step in &steps {
                let (c, v) = match step {
                    Step::Key(c, v) => (c, v),
                    Step::Pointer(e) => {
                        self.on_pointer(e, now);
                        continue;
                    }
                };
                // A key hides the cursor, as on a desktop, until the
                // mouse moves again.
                if v == 1 {
                    self.cursor.hide();
                    self.mouse_back = false;
                }
                match v {
                    1 if !self.held.contains(&c) => self.held.push(c),
                    0 => self.held.retain(|&h| h != c),
                    _ => {}
                }
                // Fn+Tab switches apps: that Tab is the shell's alone, from
                // its press to its release, even if Fn comes up first.
                if c == code::TAB && v == 1 {
                    self.tab_os = self.app_front() && self.kb.fn_held(now);
                }
                let os_tab = c == code::TAB && self.tab_os;
                let key = self.kb.event(c, v, now);
                let consumed = self.pinyin.absorbed(c, v)
                    || (!os_tab && key.as_ref().is_some_and(|k| self.app_pinyin_key(k, now)));
                if consumed {
                    if v == 1 {
                        self.last_input = now;
                        self.undim();
                    }
                    continue;
                }
                if c == code::ESC && v != 2 {
                    self.esc_down = v == 1;
                }
                // Outside composition, Tab reaches the app too.
                if self.app_front() && !os_tab {
                    self.tab_hold.key(c, v, now, self.held.len() == 1);
                    // One the shell types into gets every key, as it would
                    // from the device.
                    if let Some(t) = self.tasks.front() {
                        t.type_key(c, v);
                    }
                }
                if os_tab && v == 0 {
                    self.tab_os = false;
                }
                if let Some(k) = key {
                    self.on_key(k, now);
                }
            }
            // Every ready device is read to the end: unread events would
            // wake poll again.
            moved.clear();
            if let Some(p) = &mut self.pointers {
                for (i, &fd) in pointer_fds.iter().enumerate() {
                    let revents = fds[pointers_at + i].revents;
                    if revents != 0 {
                        p.ready(fd, revents, &mut moved);
                    }
                }
            }
            for &e in &moved {
                self.on_pointer(e, now);
            }
            self.send_drag();
            self.on_timers(now);
            self.sweep(now);
            self.run_pending(now);
            self.maybe_prompt(now);
            self.launch_answered();
            self.maybe_portal(now);
            // A portal open sets what is pending: now, not at the next key.
            self.run_pending(now);
            self.tell_front();
        }
    }

    /// Routes every exited child: an app's leader, or a job.
    fn reap(&mut self) {
        for (pid, status) in child::reap() {
            if self.player.exited(pid, rt::now_ms()) {
                continue;
            }
            if let Some((w, gave_up)) = self.services.exited(pid, rt::now_ms()) {
                self.daemon_died(w);
                if gave_up {
                    self.daemon_gave_up(w);
                }
                continue;
            }
            let now = rt::now_ms();
            let early = self
                .tasks
                .iter()
                .find(|t| t.pgid == pid && t.sandboxed && now < t.started + EARLY_EXIT_MS)
                .filter(|_| libc::WIFEXITED(status) && libc::WEXITSTATUS(status) != 0)
                .map(|t| (t.id.clone(), t.name.clone()));
            self.tasks.exited(pid);
            if let Some((id, name)) = early {
                sandbox_hint(&id, &name);
            }
            if let Some((_, j)) = self.jobs.iter_mut().find(|(_, j)| j.pid == pid) {
                j.exited(status);
            }
        }
        self.finish_jobs();
    }

    fn finish_jobs(&mut self) {
        let (done, running): (Vec<_>, Vec<_>) = std::mem::take(&mut self.jobs)
            .into_iter()
            .partition(|(_, j)| j.done());
        self.jobs = running;
        for (kind, j) in done {
            self.job_done(kind, j);
        }
    }

    /// Drops apps whose group is gone. If it was the one in front, the
    /// shell takes the panel back.
    fn sweep(&mut self, now: u64) {
        let gone = self.tasks.sweep(now);
        if gone.is_empty() {
            return;
        }
        for t in &gone {
            if self.debug {
                eprintln!("gh0st shell: {} closed at {}", t.name, now - self.t0);
            }
            if let Some(c) = &self.cgroups {
                c.remove(t.id.strip_suffix(".desktop").unwrap_or(&t.id));
            }
            if t.sound_parked {
                audio(self.audio_exe.as_deref(), "unpark", Some(t.pgid));
            }
            if self.pending == Some(Pending::Resume(t.id.clone())) {
                self.pending = None;
            }
            if self.back == Back::App(t.id.clone()) {
                self.back = Back::Home;
            }
        }
        for t in gone.iter().filter(|t| t.id.starts_with(PICKER)) {
            if let Some(i) = self.orphans.iter().position(|o| *o == t.id) {
                self.orphans.swap_remove(i);
                continue;
            }
            let id = &t.id[PICKER.len()..];
            self.services.say_session(&["gone", id]);
        }
        // A link in the chain whose opener left can't lead back.
        self.return_to
            .retain(|(_, opener)| !gone.iter().any(|t| t.id == *opener));
        if gone.iter().any(|t| t.state == tasks::State::Front) {
            self.reset_app_pinyin();
            if matches!(self.pending, Some(Pending::Pause | Pending::Lock)) {
                self.pending = None;
            }
            self.tab_hold.reset();
            // The driver would keep a held overlay over home.
            self.strip = None;
            for o in [self.banner.take(), self.popup.take()]
                .into_iter()
                .flatten()
            {
                self.spare = Some(o.hide(self.display.as_mut()));
            }
            self.screen = Screen::Home;
            self.undim();
            self.take_screen();
            self.sound(Sound::Close);
            // An app opened over another goes back to it.
            let front_gone: Vec<&str> = gone
                .iter()
                .filter(|t| t.state == tasks::State::Front)
                .map(|t| t.id.as_str())
                .collect();
            if let Some(at) = self
                .return_to
                .iter()
                .rposition(|(opened, _)| front_gone.contains(&opened.as_str()))
            {
                let (_, opener) = self.return_to.remove(at);
                if self.tasks.get(&opener).is_some_and(|t| t.resumable()) {
                    self.pending = Some(Pending::Resume(opener));
                }
            }
        } else {
            let cards = self.cards();
            self.switcher.set_apps(cards);
            self.sync_grab();
            self.dirty = true;
        }
        // Gone from behind, it leads back nowhere: opened again from home,
        // it must not bring up its old opener.
        self.return_to
            .retain(|(opened, _)| !gone.iter().any(|t| t.id == *opened));
    }

    fn next_frame(&self, now: u64) -> Option<u64> {
        if let Some(s) = &self.lock_slide {
            return Some(s.anim.next_frame(now));
        }
        match self.screen {
            Screen::Home => self.home.next_frame(now),
            Screen::Switcher => self.switcher.next_frame(now),
            _ => None,
        }
    }

    fn on_timers(&mut self, now: u64) {
        self.player.tick(now);
        if let Some(v) = self.media_gesture.tick(now) {
            self.player_verb(v);
        }
        if let Some(k) = self.kb.repeat_due(now) {
            self.on_key(k, now);
        }
        if self.dim_at().is_some_and(|t| now >= t) {
            self.dim();
        }
        if self.wifi_off_at().is_some_and(|t| now >= t) {
            self.wifi_sleep();
        }
        if self.apps_lock_at().is_some_and(|t| now >= t) {
            if self.debug {
                eprintln!("gh0st shell: apps locked in the dark");
            }
            self.lock_apps(true);
        }
        if self.keyring_lock_at().is_some_and(|t| now >= t) {
            self.services.tell(&ToDaemon::Lock);
            self.keyring_open = false;
            self.unlock_sent = false;
        }
        if self.dark_at().is_some_and(|t| now >= t) {
            if self.app_front() {
                self.dark_over_app(now);
            } else {
                self.screen_off(now);
            }
        }
        let app = self.app_front();
        if self.toast.as_ref().is_some_and(|t| now >= t.1) {
            self.toast = None;
            self.level = None;
            self.toast_notice = None;
            self.dirty = true;
            if let Some(p) = self.popup.take() {
                self.spare = Some(p.hide(self.display.as_mut()));
            }
        }
        if self.rescan_at.is_some_and(|t| now >= t) {
            self.rescan_at = None;
            self.rescan();
        }
        // Before the app's timers: the bar over an app shows them too.
        if now >= self.clock_at {
            self.refresh_status();
        }
        if self.polls_battery() && now >= self.battery_at {
            self.poll_battery(now);
        }
        if app {
            self.app_timers(now);
            return;
        }
        if self.screen == Screen::Switcher {
            self.close_all_tick(now);
        }
        if self.screen == Screen::Notices {
            self.clear_all_tick();
        }
        if self.screen == Screen::Home {
            self.power_tick(now);
            if self.home.marquee_due(now) {
                self.dirty = true;
            }
        }
        // Any wake while something moves draws the next frame.
        if self.next_frame(now).is_some() {
            self.dirty = true;
        } else if self.screen == Screen::Switcher && self.stats_at.is_some_and(|t| now >= t) {
            self.sample_usage(now);
        }
        if self.screen != Screen::Off {
            self.guard_background();
        }
        if self.tab_down.is_some_and(|t| now >= t + LOCK_HOLD_MS) {
            self.tab_down = None;
            self.lock_now(now);
        }
        if self.screen == Screen::Locked && (self.lock.tick(now) || self.lock_waiting()) {
            self.dirty = true;
        }
        if self.low.warning() == Warning::Countdown {
            if self.screen == Screen::Off {
                self.screen_on(now);
                // The warning is this wake's sound.
                self.chime_at_wake = false;
                self.sound(Sound::Warn);
            }
            self.dirty = true;
            if self.low.take_shutdown(now) {
                self.power_now(false);
            }
        }
    }

    /// Esc or Tab held over an app, and the battery's countdown, in the
    /// strip over it.
    fn app_timers(&mut self, now: u64) {
        for o in [self.banner.as_mut(), self.popup.as_mut()]
            .into_iter()
            .flatten()
        {
            o.refresh(self.display.as_mut());
        }
        if self.tab_hold.update(now).lock {
            self.pending = Some(Pending::Lock);
        }
        let d = self.esc.update(now, self.esc_down || self.mouse_held != 0);
        let pgid = self.tasks.front().map_or(0, |t| t.pgid);
        if d.terminate {
            child::terminate(pgid);
        }
        if d.kill {
            child::kill(pgid);
        }
        if self.low.warning() == Warning::Countdown {
            self.low
                .update(self.battery_dir.as_deref().and_then(battery::sample), now);
        }
        self.sync_strip(now);
        if self.low.take_shutdown(now) {
            self.power_now(false);
        }
    }

    /// A background app draws to the same framebuffer. Rows it changed are
    /// written again from the shell's frame, and its pixels are kept, so it
    /// shows them when it comes back.
    fn guard_background(&mut self) {
        if self.dirty
            || !self
                .tasks
                .iter()
                .any(|t| t.state == tasks::State::Background && !t.quiet)
        {
            return;
        }
        let mut now = self.canvas_for_overlay();
        self.display.read_into(&mut now);
        let mut changed = false;
        if let Some(t) = self.tasks.background_mut() {
            let px = t
                .pixels
                .get_or_insert_with(|| Canvas::new(now.width(), now.height()));
            for y in 0..now.height() {
                if now.row(y) == self.canvas.row(y) {
                    continue;
                }
                changed = true;
                for x in 0..now.width() {
                    let p = now.get(x, y);
                    if p != self.canvas.get(x, y) {
                        px.set(x, y, p);
                    }
                }
            }
        }
        self.spare = Some(now);
        if changed {
            self.display.flush(&self.canvas, self.canvas.bounds());
        }
    }

    fn canvas_for_overlay(&mut self) -> Canvas {
        self.spare
            .take()
            .unwrap_or_else(|| Canvas::new(self.t.m.width, self.t.m.height))
    }

    /// What the strip over the app should show now, if anything.
    fn wanted_strip(&self, now: u64) -> Option<StripKey> {
        use gh0st_core::esc::Phase;
        if self.low.warning() == Warning::Countdown {
            let left = self.low.seconds_left(now);
            let whole = battery::SHUTDOWN_DELAY_MS.div_ceil(1000);
            return Some(StripKey {
                lead: Lead::Battery,
                before: "",
                key: "",
                after: gh0st_core::i18n::tr_arg(
                    "Battery low: shutting down in {seconds} s",
                    "{seconds}",
                    left,
                ),
                tone: Tone::Critical,
                line: (left * 1000 / whole).min(1000) as u16,
            });
        }
        let name = self.tasks.front().map_or("", |t| t.name.as_str());
        let esc = |before, key, after, line| {
            Some(StripKey {
                lead: Lead::App,
                before,
                key,
                after,
                tone: Tone::Critical,
                line,
            })
        };
        match self.esc.phase(now) {
            // A mouse has no Esc to name, and its words leave the name room.
            Phase::Holding(line) if self.mouse_back => {
                return esc(
                    "",
                    "",
                    gh0st_core::i18n::tr_arg("Hold to close {name}", "{name}", name),
                    line,
                );
            }
            Phase::Holding(line) => {
                return esc(
                    gh0st_core::i18n::tr("Hold"),
                    "Esc",
                    gh0st_core::i18n::tr_arg("to close {name}", "{name}", name),
                    line,
                );
            }
            Phase::Closing => {
                return esc(
                    "",
                    "",
                    gh0st_core::i18n::tr_arg("Closing {name}…", "{name}", name),
                    1000,
                );
            }
            Phase::Killing => {
                return esc(
                    "",
                    "",
                    gh0st_core::i18n::tr_arg("Force closing {name}…", "{name}", name),
                    1000,
                );
            }
            Phase::Hidden => {}
        }
        let (go, line) = self.tab_hold.phase(now)?;
        Some(StripKey {
            lead: Lead::Lock,
            before: gh0st_core::i18n::tr(if go { "Let go of" } else { "Hold" }),
            key: "Tab",
            after: gh0st_core::i18n::tr("to lock").into(),
            tone: Tone::Info,
            line,
        })
    }

    /// The strip over the app, changed in place. A wake that changes no
    /// pixel of it sends nothing.
    fn sync_strip(&mut self, now: u64) {
        let Some(want) = self.wanted_strip(now) else {
            if self.strip.take().is_some() && self.debug {
                eprintln!("gh0st shell: strip hidden");
            }
            if let Some(b) = self.banner.take() {
                self.spare = Some(b.hide(self.display.as_mut()));
            }
            return;
        };
        let t = self.t;
        let old = self.strip.as_ref().filter(|_| self.banner.is_some());
        if old.is_some_and(|o| o.looks_like(&want, &t)) {
            return;
        }
        if self.debug && !old.is_some_and(|o| o.words_like(&want)) {
            let words = [want.before, want.key, &want.after];
            let words: Vec<&str> = words.into_iter().filter(|w| !w.is_empty()).collect();
            eprintln!("gh0st shell: strip says {}", words.join(" "));
        }
        let front = self.tasks.front();
        let lead = match (want.lead, front) {
            (Lead::App, Some(f)) => home::visual(&t, &f.icon, &f.name, Size::Tiny),
            (Lead::Lock, _) => Visual::Badge {
                icon: "lock",
                tint: t.c.info,
            },
            _ => Visual::Badge {
                icon: want.tone.icon(),
                tint: t.c.tone(want.tone),
            },
        };
        let s = widgets::Strip {
            lead: &lead,
            before: want.before,
            key: want.key,
            after: &want.after,
            tone: want.tone,
            line: Some(want.line),
        };
        let paint = |c: &mut Canvas| widgets::strip(c, &t, &s);
        let shown = match &mut self.banner {
            Some(b) => {
                b.update(self.display.as_mut(), paint);
                None
            }
            None => {
                let under = self
                    .spare
                    .take()
                    .unwrap_or_else(|| Canvas::new(t.m.width, t.m.height));
                Some(Overlay::show(
                    self.display.as_mut(),
                    overlay::BANNER,
                    under,
                    paint,
                ))
            }
        };
        if let Some(o) = shown {
            self.log_overlay("strip", &o);
            self.banner = Some(o);
        }
        self.strip = Some(want);
    }

    /// The front app's top bar, laid over it while its page shows one. The
    /// strip takes the same rows; the bar comes back when it goes.
    fn sync_app_bar(&mut self) {
        let want = self.wanted_bar();
        let Some(key) = want.filter(|_| self.banner.is_none()) else {
            if let Some(o) = self.app_bar.take() {
                // Under the strip the slot is the strip's now: leave it.
                self.spare = Some(match self.banner {
                    Some(_) => o.forget(),
                    None => o.hide(self.display.as_mut()),
                });
            }
            self.app_bar_key = None;
            return;
        };
        if self.app_bar.is_some() && self.app_bar_key.as_ref() == Some(&key) {
            return;
        }
        let t = self.t;
        let paint = |c: &mut Canvas| {
            paint_bar(c, &t, &key);
            Rect::new(0, 0, t.m.width, t.m.bar_h)
        };
        match &mut self.app_bar {
            Some(o) => o.update(self.display.as_mut(), paint),
            None => {
                let under = self.canvas_for_overlay();
                let o = Overlay::show(self.display.as_mut(), overlay::BANNER, under, paint);
                self.log_overlay("app bar", &o);
                if o.needs_refresh() {
                    // Not held: the app's next frame would wipe it, and
                    // keeping it up means repainting. The apps draw their own.
                    self.spare = Some(o.hide(self.display.as_mut()));
                    self.bar_refused = true;
                    let hellos: Vec<_> = self
                        .tasks
                        .iter()
                        .map(|t| self.hello(t.speaks(), t.text_input.is_some()))
                        .collect();
                    for (t, m) in self.tasks.iter_mut().zip(hellos) {
                        t.bar = None;
                        if let Some(l) = &t.link {
                            l.send(&m.iter().map(String::as_str).collect::<Vec<_>>());
                        }
                    }
                    return;
                }
                self.app_bar = Some(o);
            }
        }
        self.app_bar_key = Some(key);
    }

    /// The shell's `hello` to an app that speaks `s`: the bar only where
    /// the driver holds it, so elsewhere the app draws its own and nothing
    /// repaints; the pointer where the shell reads one; and that it takes
    /// `home`.
    fn hello(&self, s: link::Speak, text_input: bool) -> Vec<String> {
        let mut m = vec!["hello".to_string(), s.link.to_string()];
        if s.bar && self.display.holds_overlays() && !self.bar_refused {
            m.push(link::OFFERS_BAR.into());
        }
        if s.pointer && self.mouse_ok {
            m.push(link::OFFERS_POINTER.into());
        }
        if s.home {
            m.push(link::OFFERS_HOME.into());
        }
        if s.keys {
            m.push(link::OFFERS_KEYS.into());
        }
        if text_input {
            m.push(link::OFFERS_TEXT_INPUT.into());
        }
        m
    }

    /// What the front app's bar should show now, if the shell draws one.
    fn wanted_bar(&self) -> Option<BarKey> {
        if matches!(self.screen, Screen::Off | Screen::Locked | Screen::Prompt) {
            return None;
        }
        // While the shell animates over the app, its own frames show.
        if self.lock_slide.is_some() || matches!(self.pending, Some(Pending::Resume(_))) {
            return None;
        }
        let bar = self.tasks.front()?.bar.clone()?;
        Some(self.bar_key(bar))
    }

    /// `bar` with the device's state beside it, as the shell would draw it.
    fn bar_key(&self, bar: link::Bar) -> BarKey {
        BarKey {
            bar,
            clock: self.clock.clone(),
            battery: self.battery,
            net: self.net,
            bluetooth: self.bluetooth,
            tools: !self.tools.is_empty(),
            root: !self.rooted.is_empty(),
            notices: self.notices.len().min(u8::MAX as usize) as u8,
        }
    }

    fn log_overlay(&self, what: &str, o: &Overlay) {
        if self.debug {
            let how = if o.needs_refresh() {
                "drawn"
            } else {
                "held by the driver"
            };
            eprintln!("gh0st shell: {what} {how}");
        }
    }

    /// A toast over an app, changed in place if one is up.
    fn set_popup(&mut self, paint: impl Fn(&mut Canvas) -> Rect) {
        self.pinyin.popup = false;
        if let Some(p) = &mut self.popup {
            p.update(self.display.as_mut(), paint);
            return;
        }
        let under = self.canvas_for_overlay();
        let o = Overlay::show(self.display.as_mut(), overlay::POPUP, under, paint);
        self.log_overlay("popup", &o);
        self.popup = Some(o);
    }

    fn show_popup(&mut self, text: &str) {
        let t = self.t;
        self.set_popup(|c| {
            let bottom = t.m.height - t.m.hint_h;
            widgets::toast(c, &t, bottom, gh0st_ui::theme::Tone::Info, text, None)
        });
    }

    fn reset_app_pinyin(&mut self) {
        self.pinyin.target = None;
        self.pinyin.engine.disable();
        self.hide_pinyin_popup();
    }

    fn hide_pinyin_popup(&mut self) {
        if std::mem::take(&mut self.pinyin.popup)
            && let Some(p) = self.popup.take()
        {
            self.spare = Some(p.hide(self.display.as_mut()));
        }
    }

    fn pinyin_area(&self) -> Rect {
        let m = self.t.m;
        Rect::new(0, 0, m.width, m.height - m.hint_h)
    }

    fn show_pinyin_popup(&mut self) {
        self.toast = None;
        self.toast_notice = None;
        self.level = None;
        let theme = self.t;
        let area = self.pinyin_area();
        if let Some(popup) = &mut self.popup {
            popup.update(self.display.as_mut(), |canvas| {
                self.pinyin.engine.draw(canvas, &theme, area)
            });
        } else {
            let under = self.canvas_for_overlay();
            let popup = Overlay::show(self.display.as_mut(), overlay::POPUP, under, |canvas| {
                self.pinyin.engine.draw(canvas, &theme, area)
            });
            self.log_overlay("Pinyin candidates", &popup);
            self.popup = Some(popup);
        }
        self.pinyin.popup = true;
    }

    /// A sandboxed editor with a ready adapter accepts committed UTF-8 over
    /// its own link. All other apps keep their ordinary keyboard path.
    fn app_pinyin_key(&mut self, key: &Key, now: u64) -> bool {
        use gh0st_core::input_methods::InputMethod;
        use gh0st_ui::ime::{Input, PinyinScheme};

        let front = self
            .tasks
            .front()
            .and_then(|t| Some((t.pgid, t.text_target()?)));
        let Some(target) = front.filter(|_| {
            self.screen == Screen::Home
                && self.pending.is_none()
                && self.bye.is_none()
                && !self.lock_holds()
                && InputMethod::ChinesePinyin.enabled(&self.config)
        }) else {
            if self.pinyin.target.is_some() {
                self.reset_app_pinyin();
            }
            return false;
        };
        if self.pinyin.target != Some(target) {
            self.reset_app_pinyin();
            self.pinyin.target = Some(target);
        }
        self.pinyin
            .engine
            .set_scheme(PinyinScheme::of(&self.config));
        // A sandboxed third-party editor shares neither its text nor its
        // selection history with the shell.
        let result = self.pinyin.engine.key(key, None);
        if self.pinyin.engine.composing() {
            if !matches!(result, Input::Pass) {
                self.show_pinyin_popup();
            }
        } else {
            self.hide_pinyin_popup();
        }
        match result {
            Input::Pass => return false,
            Input::Handled => {}
            Input::Toggled(label) => self.toast(label),
            Input::Unavailable => self.toast("Pinyin unavailable"),
            Input::LimitReached => {}
            Input::Commit(text) => {
                let sent = self
                    .tasks
                    .front()
                    .and_then(|t| t.link.as_ref())
                    .is_some_and(|link| link.send(&["text-commit", &target.1.to_string(), &text]));
                if !sent {
                    self.reset_app_pinyin();
                    self.toast("Couldn't insert text");
                }
            }
        }
        if key.state == State::Press {
            self.pinyin.captured.push(key.code);
        }
        self.last_input = now;
        true
    }

    /// When the screen goes dark if no key comes first. Never while an
    /// app in front asked to stay awake; sooner on the lock screen.
    fn dark_at(&self) -> Option<u64> {
        if self.screen == Screen::Off && !self.app_front() {
            return None;
        }
        if !self.held.is_empty() || self.press.is_some() {
            return None;
        }
        let d = self.dark_ms?;
        let d = match self.tasks.front() {
            Some(t) if t.awake || t.inhibited || t.keeps_on => return None,
            Some(_) => d,
            None if self.screen == Screen::Locked => d.min(LOCK_DARK_MS),
            None => d,
        };
        Some(self.last_input + d)
    }

    /// When the backlight dims, a short while before dark.
    fn dim_at(&self) -> Option<u64> {
        if self.backlight.is_none() || self.dimmed.is_some() {
            return None;
        }
        let at = self.dark_at()?;
        let lead = DIM_MS.min(at.saturating_sub(self.last_input) / 2);
        Some(at - lead)
    }

    fn dim(&mut self) {
        let Some(bl) = &self.backlight else {
            return;
        };
        let raw = bl.level();
        let low = bl.raw(DIM_PERCENT);
        // Kept even when it is already low, so dark knows what to restore.
        self.dimmed = Some(raw);
        if raw > low {
            let _ = bl.set(low);
        }
    }

    fn undim(&mut self) {
        if let (Some(bl), Some(raw)) = (&self.backlight, self.dimmed.take()) {
            let _ = bl.set(raw);
        }
    }

    /// Dark from home, the switcher or the lock screen.
    fn screen_off(&mut self, now: u64) {
        match self.screen {
            Screen::Home => self.unlock_to = Back::Home,
            Screen::Switcher => self.unlock_to = self.back.clone(),
            // The question waits; the app it parked comes back first.
            Screen::Prompt => {
                self.unlock_to = self.prompt_app.take().map_or(Back::Home, Back::App);
            }
            _ => {}
        }
        // From the lock screen, the lock and where it goes back to stay.
        if self.screen != Screen::Locked {
            self.dark_since = Some(now);
            self.wake_to = Some(self.screen);
        }
        self.go_dark();
    }

    /// Dark over an app: the shell takes the keyboard, then parks the app
    /// as Fn+Tab does. An app that holds the keyboard itself or can't be
    /// paused keeps the screen on: the shell can't see its keys or stop
    /// its drawing.
    fn dark_over_app(&mut self, now: u64) {
        if !self.input.grab(true) {
            self.keep_front_on(now);
            return;
        }
        match self.park_front(now) {
            Ok(id) => {
                // Locked first, so take_screen keeps the keyboard.
                self.screen = Screen::Locked;
                self.take_screen();
                self.unlock_to = Back::App(id);
                self.wake_to = None;
                self.dark_since = Some(now);
                self.go_dark();
            }
            Err(_) => {
                self.sync_grab();
                self.keep_front_on(now);
            }
        }
    }

    /// Tab held over an app: the app is parked and the lock screen asks
    /// for the password, as a lock from home does. The unlock brings the
    /// app back. An app that grabbed the keyboard never lets Tab reach the
    /// shell, so it never gets here.
    fn lock_over_app(&mut self, now: u64) {
        if !self.input.grab(true) {
            self.tab_hold.reset();
            self.sync_strip(now);
            self.toast("Can't lock now");
            return;
        }
        match self.park_front(now) {
            Ok(id) => {
                // Locked first, so take_screen keeps the keyboard.
                self.screen = Screen::Locked;
                self.take_screen();
                self.unlock_to = Back::App(id);
                self.lock_secure = true;
                self.sound(Sound::Lock);
                self.enter_locked(now);
            }
            Err(name) => {
                self.sync_grab();
                self.tab_hold.reset();
                self.sync_strip(now);
                if let Some(name) = name {
                    self.toast(gh0st_core::i18n::tr_arg(
                        "{name} can't be paused",
                        "{name}",
                        &name,
                    ));
                }
            }
        }
    }

    fn keep_front_on(&mut self, now: u64) {
        if let Some(t) = self.tasks.front_mut() {
            t.keeps_on = true;
        }
        self.last_input = now;
        self.undim();
    }

    /// The bye screen, lit and over any app or overlay.
    fn draw_bye(&mut self, restart: bool) {
        let t = self.t;
        self.display.resume();
        self.display.overlay_clear(0);
        self.display.overlay_clear(1);
        self.display.overlay_clear(gh0st_ui::fb::CURSOR_SLOT);
        power::bye(&mut self.canvas, &t, restart, self.ask_switch);
        self.display.flush_all(&self.canvas);
        if let Some(bl) = &self.backlight
            && (bl.get().is_none_or(|r| r <= 1) || self.dimmed.is_some())
        {
            let raw = self.saved_raw.or(self.dimmed).unwrap_or(bl.max);
            let _ = bl.set(raw);
        }
    }

    fn go_dark(&mut self) {
        if self.debug {
            eprintln!("gh0st shell: dark");
        }
        self.drop_root_asks("the screen is off");
        // Gone before the panel goes black, and hidden at the wake.
        self.cursor.hide();
        self.sync_cursor(rt::now_ms());
        if let Some(bl) = &self.backlight {
            let raw = self.dimmed.take().or_else(|| bl.get());
            self.saved_raw = raw.filter(|&r| r > 1);
            let _ = bl.off();
        }
        // With M5's driver the backlight never goes fully out (see
        // Backlight::off), so the panel shows black, not the last frame.
        self.canvas
            .fill(self.canvas.bounds(), gh0st_ui::theme::PANEL_OFF);
        self.display.flush_all(&self.canvas);
        self.full_flush = true;
        self.lock.rest();
        self.home_menu = None;
        self.power = None;
        self.lock_slide = None;
        self.esc_hold.cancel();
        self.switcher.cancel_hold();
        self.tab_down = None;
        self.pending = None;
        self.screen = Screen::Off;
        self.off_at = rt::now_ms();
        self.player.close(self.off_at);
        self.wifi_done = false;
        self.sync_grab();
    }

    /// When Wi-Fi goes off in this dark, if the user asked for that.
    /// The dark has lasted Lock after: the keyring closes now, not at the
    /// key that wakes the lock screen.
    fn keyring_lock_at(&self) -> Option<u64> {
        if !self.keyring_open || self.screen != Screen::Off {
            return None;
        }
        Some(self.lock_from()? + self.lock_after_ms?)
    }

    /// The dark has lasted Lock after: apps hear `lock 1` now, so the
    /// Desktop's TV locks with the device, not at the wake.
    fn apps_lock_at(&self) -> Option<u64> {
        if self.apps_locked || self.screen != Screen::Off {
            return None;
        }
        Some(self.lock_from()? + self.lock_after_ms?)
    }

    /// One of our apps says the user is at it away from the panel.
    fn in_use(&self) -> bool {
        self.tasks.iter().any(|t| t.ours && t.in_use)
    }

    /// When the Lock after count starts: the dark, unless an app of ours
    /// is in use, which holds it off. Apps already locked stay so.
    fn lock_from(&self) -> Option<u64> {
        lock_start(self.dark_since, self.in_use(), self.apps_locked)
    }

    fn wifi_off_at(&self) -> Option<u64> {
        let dark = self.screen == Screen::Off && !self.app_front();
        (dark && !self.wifi_done)
            .then(|| self.dark_wifi_ms.map(|ms| self.off_at + ms))
            .flatten()
    }

    /// Wi-Fi off through NetworkManager, which our polkit rule allows. Only
    /// a radio that is on, so the wake never turns on one the user left off.
    /// Never the hotspot: it is meant to work with the device in a pocket.
    fn wifi_sleep(&mut self) {
        self.wifi_done = true;
        if self.backlight.is_none()
            || !rfkill::wlan_on(Path::new("/sys/class/rfkill"))
            || status::hotspot()
        {
            return;
        }
        if self.debug {
            eprintln!("gh0st shell: Wi-Fi off for the dark");
        }
        let _ = std::fs::write(wifi_marker(), b"");
        child::fire(&["nmcli", "radio", "wifi", "off"]);
        self.wifi_slept = true;
    }

    fn wifi_wake(&mut self) {
        if !std::mem::take(&mut self.wifi_slept) {
            return;
        }
        let _ = std::fs::remove_file(wifi_marker());
        child::fire(&["nmcli", "radio", "wifi", "on"]);
    }

    /// A key in the dark: the lock screen at rest once Lock after has
    /// passed, else straight back to where it was. True if it locked.
    fn wake(&mut self, now: u64) -> bool {
        if self.debug {
            eprintln!("gh0st shell: lit");
        }
        let locked = lock_due(
            self.lock_secure || self.apps_locked,
            self.lock_from(),
            self.lock_after_ms,
            now,
        );
        if locked {
            self.screen_on(now);
        } else {
            self.light();
            self.back_from_dark();
            self.refresh_status();
        }
        self.wake_sounds(now);
        locked
    }

    /// A notice that came in the dark chimes now. Else the stream opens
    /// ahead of the first key: after a dark the amplifier is off, and it
    /// takes longer to start than a key sound lasts.
    fn wake_sounds(&mut self, now: u64) {
        if std::mem::take(&mut self.chime_at_wake) {
            self.sound(Sound::Notice);
        } else if self.config.sounds() && !self.quiet() {
            self.player.warm(now);
        }
    }

    /// Lit on the lock screen at rest: a wake past Lock after, or the low
    /// battery countdown, which no key asked for.
    fn screen_on(&mut self, now: u64) {
        self.light();
        self.enter_locked(now);
        self.refresh_status();
    }

    /// Back from a dark shorter than Lock after, with no lock screen.
    fn back_from_dark(&mut self) {
        if self.wake_to.take() == Some(Screen::Switcher) {
            self.lock.rest();
            self.lock_secure = false;
            self.dark_since = None;
            self.screen = Screen::Switcher;
            self.full_flush = true;
            self.dirty = true;
            self.sync_grab();
            self.scan_drives();
            return;
        }
        // Until the app is back, stray keys land on the lock screen, which
        // is not drawn meanwhile.
        self.screen = Screen::Locked;
        self.unlock();
        if let Some(Pending::Resume(id)) = &self.pending
            && let Some(px) = self.tasks.get(id).and_then(|t| t.pixels.as_ref())
        {
            self.display.flush_all(px);
        }
    }

    fn light(&mut self) {
        self.wifi_wake();
        if let Some(bl) = &self.backlight {
            // The panel may have been dark already (stock's timeout), so
            // fall back to the saved level, then full.
            let raw = self
                .saved_raw
                .take()
                .or_else(|| {
                    self.config
                        .get_int(config::key::BRIGHTNESS)
                        .filter(|&r| r > 0)
                        .map(|r| r as u32)
                })
                .unwrap_or(bl.max);
            let _ = bl.set(raw);
        }
    }

    fn enter_locked(&mut self, now: u64) {
        if self.debug {
            eprintln!("gh0st shell: locked");
        }
        self.drop_root_asks("the screen is locked");
        // Nothing queued before the lock may run past it.
        self.pending = None;
        self.services.tell(&ToDaemon::Lock);
        self.lock_apps(true);
        // What was copied may be a password: it goes with the lock, unless
        // Settings keeps it.
        if self.config.get_bool(config::key::CLIPBOARD_KEEP) != Some(true) {
            self.services.say_session(&["clipboard-clear"]);
        }
        self.keyring_open = false;
        self.unlock_sent = false;
        self.screen = Screen::Locked;
        self.lock.rest();
        self.probe_retried = false;
        self.home_menu = None;
        self.power = None;
        self.lock_slide = None;
        self.esc_hold.cancel();
        self.switcher.cancel_hold();
        self.tab_down = None;
        self.last_input = now;
        self.full_flush = true;
        self.dirty = true;
        self.probe_account();
        self.sync_grab();
    }

    /// An app of ours sent the password typed past the panel. It is checked
    /// as the lock screen's: one try, the waits after wrong ones, the vault
    /// opened by a right one. A refusal goes back to the app.
    fn unlock_from(&mut self, pgid: i32, mut pw: Vec<u8>) {
        let locked = self.lock_secure || matches!(self.screen, Screen::Locked);
        if !locked || self.remote_check.is_some() || self.lock.checking {
            password::wipe(&mut pw);
            return;
        }
        if !self.lock_password {
            password::wipe(&mut pw);
            self.sound(Sound::Unlock);
            self.unlock();
            return;
        }
        let wait = self.tries.wait(password::boottime());
        if wait > 0 {
            password::wipe(&mut pw);
            let secs = wait.to_string();
            self.tell_app(pgid, &["unlock-refused", &secs]);
            return;
        }
        self.remote_check = Some(pgid);
        self.check_password(pw);
    }

    fn tell_app(&self, pgid: i32, fields: &[&str]) {
        if let Some(l) = self
            .tasks
            .iter()
            .find(|t| t.pgid == pgid)
            .and_then(|t| t.link.as_ref())
        {
            l.send(fields);
        }
    }

    /// Locked while the panel is dark, as from the Desktop's TV: the panel
    /// stays dark, the wake asks the password, and apps and the keyring
    /// lock now.
    fn lock_in_dark(&mut self) {
        self.lock_secure = true;
        self.lock_apps(true);
        self.services.tell(&ToDaemon::Lock);
        self.keyring_open = false;
        self.unlock_sent = false;
    }

    /// Locked by hand, from home or the switcher: the password is asked.
    fn lock_now(&mut self, now: u64) {
        self.unlock_to = match self.screen {
            Screen::Switcher => self.back.clone(),
            _ => Back::Home,
        };
        self.lock_secure = true;
        self.sound(Sound::Lock);
        self.enter_locked(now);
    }

    fn unlock(&mut self) {
        self.lock_apps(false);
        self.lock.rest();
        self.lock_secure = false;
        self.dark_since = None;
        self.wake_to = None;
        self.dirty = true;
        if self.debug {
            eprintln!("gh0st shell: unlocked");
        }
        self.scan_drives();
        self.maybe_ask_open();
        let mut slide = self.config.animations().then(|| LockSlide {
            anim: crate::motion::Anim {
                start: rt::now_ms(),
                ms: crate::motion::UNLOCK_MS,
                motion: (),
            },
            lock: self.canvas.clone(),
            app: None,
        });
        match std::mem::replace(&mut self.unlock_to, Back::Home) {
            // The lock screen stays until the app is back, so home never
            // flashes in between.
            Back::App(id) if self.tasks.get(&id).is_some_and(|t| t.resumable()) => {
                if let Some(s) = &mut slide {
                    s.app = Some(id.clone());
                }
                self.pending = Some(Pending::Resume(id));
            }
            _ => {
                self.screen = Screen::Home;
                self.sync_grab();
            }
        }
        self.lock_slide = slide;
    }

    /// Mid-slide: what the unlock goes to, with the lock screen's last
    /// frame moved up over it. Under an app that is the app's last frame,
    /// which `resume` puts back once the slide is over, so nothing jumps.
    fn draw_lock_slide(&mut self, now: u64) {
        let Some(s) = &self.lock_slide else {
            return;
        };
        let app = s.app.as_ref().and_then(|id| self.tasks.get(id));
        if let Some(px) = app.and_then(|t| t.pixels.as_ref()) {
            for y in 0..self.canvas.height().min(px.height()) {
                self.canvas.copy_row_from(px, y, px.width());
            }
        }
        let h = self.canvas.height().min(s.lock.height());
        let gone = (h as f32 * s.anim.progress(now)).round() as i32;
        for y in 0..h - gone {
            let w = self.canvas.width().min(s.lock.width()) as usize;
            self.canvas.row_mut(y)[..w].copy_from_slice(&s.lock.row(y + gone)[..w]);
        }
    }

    fn wants_password(&self, now: u64) -> bool {
        asks_password(
            self.lock_secure || self.apps_locked,
            self.lock_from(),
            self.lock_after_ms,
            now,
            self.lock_password,
            self.account,
            self.probing,
        )
    }

    /// The field is open and wrong tries ran out for now.
    fn lock_waiting(&self) -> bool {
        self.screen == Screen::Locked
            && self.lock.field_open()
            && self.tries.wait(password::boottime()) > 0
    }

    /// The lock screen or the dark, with no app in front.
    fn locked(&self) -> bool {
        !self.app_front() && matches!(self.screen, Screen::Locked | Screen::Off)
    }

    /// A lock or a dark that was not passed yet. Unlike [`Self::locked`],
    /// false once `unlock` ran, while the lock screen waits for the app.
    fn lock_holds(&self) -> bool {
        !self.app_front() && (self.lock_secure || self.dark_since.is_some())
    }

    /// Runs `unix_chkpwd` on what was typed. The try counts before the
    /// check, so a restart in between can't skip the wait.
    fn check_password(&mut self, typed: Vec<u8>) {
        self.tries.fails += 1;
        self.tries.last = password::boottime();
        self.save_tries();
        let input = password::chkpwd_input(&typed);
        self.check_retried = false;
        self.run_check(input);
        self.try_vault(typed);
    }

    /// The vault's Argon2 runs while `unix_chkpwd` does, not after it. The
    /// daemon opens an existing vault only, and only on its own tag.
    fn try_vault(&mut self, pw: Vec<u8>) {
        let mut m = ToDaemon::Try { pw };
        if !self.keyring_open {
            self.services.tell(&m);
        }
        m.wipe();
    }

    /// Starts `unix_chkpwd` on `input`, once more if it won't start. If it
    /// still won't, the user is let in this once: no checker means no way
    /// in, and a lockout means a reflash.
    fn run_check(&mut self, mut input: Vec<u8>) {
        let prog = self.test_prog("GH0ST_CHKPWD", password::CHKPWD);
        let user = self.user.clone();
        if self.start_job_with(JobKind::Chkpwd, &[&prog, &user, "nonull"], Some(&input)) {
            self.check_pid = self.jobs.last().map_or(0, |(_, j)| j.pid);
            if let Some(mut old) = self.check_input.replace(input) {
                password::wipe(&mut old);
            }
            return;
        }
        if !self.check_retried {
            self.check_retried = true;
            return self.run_check(input);
        }
        password::wipe(&mut input);
        self.tries = Tries::default();
        self.save_tries();
        self.unlock();
    }

    /// Messages from the app in group `pgid`.
    fn read_link(&mut self, pgid: i32) {
        let mut toasts = Vec::new();
        let mut slept = false;
        let mut open = None;
        let mut sounds = Vec::new();
        let mut open_files: Vec<(Option<String>, PathBuf)> = Vec::new();
        let mut leave = false;
        let mut home = false;
        let mut released = false;
        let mut lock = false;
        let mut unlock: Option<Vec<u8>> = None;
        let mut close_hint = false;
        let mut regrab = false;
        if let Some(t) = self.tasks.iter_mut().find(|t| t.pgid == pgid) {
            let front = t.state == tasks::State::Front;
            while let Some(mut m) = t.link.as_ref().and_then(|l| l.recv()) {
                // Ours only: a password typed past the panel, as on the
                // Desktop's TV. Its field is wiped here.
                if t.ours && m.first().map(String::as_str) == Some("unlock") {
                    if let Some(f) = m.get_mut(1) {
                        let field = std::mem::take(f);
                        if let Some(pw) = link::secret_of(&field)
                            && let Some(mut old) = unlock.replace(pw)
                        {
                            password::wipe(&mut old);
                        }
                        field.into_bytes().fill(0);
                    }
                    continue;
                }
                match m.first().map(String::as_str) {
                    Some("hello") => {
                        t.linked = true;
                        // Its word wins over its `.desktop` file's.
                        t.sdk = link::sdk_of(&m).or(t.sdk);
                        let s = t.speaks();
                        let v: u32 = m.get(1).and_then(|v| v.parse().ok()).unwrap_or(1);
                        t.link_v = v.min(s.link);
                        t.takes_keys = s.keys
                            && t.link_v >= 5
                            && m.iter().skip(2).any(|w| w == link::OFFERS_KEYS);
                        if let Some(input) = &mut t.text_input {
                            input.negotiated = t.takes_keys
                                && m.iter().skip(2).any(|w| w == link::OFFERS_TEXT_INPUT);
                            if !input.negotiated {
                                input.focus = None;
                            }
                        }
                        regrab = true;
                    }
                    Some("text-focus") => {
                        if let Some(input) = &mut t.text_input
                            && input.negotiated
                            && let Some(focus) = link::text_focus_of(&m)
                        {
                            input.focus = focus;
                        }
                    }
                    Some("toast") => toasts.extend(m.get(1).cloned()),
                    Some("bar") if t.speaks().bar => t.bar = link::Bar::parse(&m).flatten(),
                    // Only the app in front may bring another up.
                    Some("open") if front => open = m.get(1).cloned(),
                    Some("sound") if front => {
                        sounds.extend(m.get(1).and_then(|n| Sound::from_name(n)))
                    }
                    Some("open-file") if front => {
                        open_files.extend(m.get(1).map(|p| (None, link::path_of(p))));
                    }
                    Some("leave") if front => leave = true,
                    Some("home") if front => home = true,
                    Some("close-hint") if front => close_hint = true,
                    Some("open-with") if front => {
                        if let (Some(app), Some(p)) = (m.get(1), m.get(2)) {
                            open_files.push((Some(app.clone()), link::path_of(p)));
                        }
                    }
                    Some("awake") => {
                        let on = m.get(1).is_some_and(|v| v == "1");
                        slept |= t.awake && !on;
                        t.awake = on;
                    }
                    // Ours only: a hold on the lock is a hold on security.
                    // Ours only, as inuse: the Desktop's Lock on the TV.
                    Some("lock") if t.ours => lock = true,
                    // Ours only: the Desktop, while sway reads the mice.
                    Some("mouse") if t.ours => t.takes_mouse = m.get(1).is_some_and(|v| v == "1"),
                    // Ours only: the Keyboard, for the computer it types into.
                    Some("media") if t.ours => {
                        t.takes_media_keys = m.get(1).is_some_and(|v| v == "1");
                    }
                    Some("inuse") if t.ours => {
                        let on = m.get(1).is_some_and(|v| v == "1");
                        released |= t.in_use && !on;
                        t.in_use = on;
                    }
                    _ => {}
                }
            }
            // The app is gone but its group may live on: stop polling a
            // socket that will only ever say so.
            if t.link.as_ref().is_some_and(|l| l.closed()) {
                t.link = None;
                t.text_input = None;
                t.awake = false;
                t.takes_mouse = false;
                t.takes_media_keys = false;
                regrab |= std::mem::take(&mut t.takes_keys);
                released |= std::mem::take(&mut t.in_use);
            }
        }
        // It types through the shell now, or reads the keyboard again.
        if regrab {
            self.sync_grab();
        }
        if let Some((editor, target)) = self.pinyin.target
            && editor == pgid
            && !self
                .tasks
                .front()
                .is_some_and(|t| t.pgid == editor && t.text_target() == Some(target))
        {
            self.reset_app_pinyin();
        }
        // In use until now: the Lock after count starts again from here.
        if released && self.dark_since.is_some() && !self.apps_locked {
            self.dark_since = Some(rt::now_ms());
        }
        // The full timeout again from here, not at once.
        if slept {
            self.last_input = rt::now_ms();
        }
        // Asked mid-dim: back to full.
        if self.tasks.front().is_some_and(|t| t.awake) {
            self.undim();
        }
        if let Some(name) = open {
            self.open_request(&name);
        }
        for s in sounds {
            self.app_sound(s);
        }
        for (app, path) in open_files {
            self.open_file(app.as_deref(), path);
        }
        if leave && self.pending.is_none() {
            self.pending = Some(Pending::Leave);
        }
        // The menu's Home row: as Fn+Tab over the app.
        if home && self.pending.is_none() {
            self.pending = Some(Pending::Pause);
        }
        if close_hint {
            self.esc.hint(rt::now_ms());
        }
        let locked = self.lock_secure || self.screen == Screen::Locked;
        let dark = self.screen == Screen::Off;
        if let Some(pw) = unlock {
            self.unlock_from(pgid, pw);
        }
        match lock_asked(lock, locked, dark, self.app_front()) {
            LockAsk::OverApp if self.pending.is_none() => self.pending = Some(Pending::Lock),
            LockAsk::Now => self.lock_now(rt::now_ms()),
            LockAsk::InDark => self.lock_in_dark(),
            _ => {}
        }
        // What an app says stays private while the device is locked.
        if self.locked() {
            return;
        }
        for text in toasts {
            self.toast(text);
        }
    }

    /// An app in front asked, over the link, for app `name`.
    fn open_request(&mut self, name: &str) {
        let Some(app) = self.apps.iter().find(|a| a.answers_to(name)) else {
            self.toast(gh0st_core::i18n::tr_arg(
                "Can't find {name}",
                "{name}",
                name,
            ));
            return;
        };
        let front = self.tasks.front().map(|t| t.id.clone());
        if front.is_some() && front.as_deref() != Some(app.file.as_str()) && self.pending.is_none()
        {
            self.pending = Some(Pending::Open(app.file.clone(), Vec::new()));
        }
    }

    /// The app in front asked to open `path`, in `app` or in the app its
    /// type opens with. A running target that speaks link version 2 gets
    /// the file; one that doesn't is left alone, so nothing it holds is
    /// lost.
    fn open_file(&mut self, app: Option<&str>, path: PathBuf) -> bool {
        // Relative, it would resolve against the shell's folder, and one
        // that starts with `-` would reach the target as an option.
        if !path.is_absolute() {
            self.toast("Can't open that file");
            return false;
        }
        let target = match app {
            Some(name) => match self.openers.iter().find(|a| a.answers_to(name)) {
                Some(_) if !path.exists() => {
                    self.toast("That file is gone");
                    return false;
                }
                Some(a) => a.clone(),
                None => {
                    self.toast(gh0st_core::i18n::tr_arg(
                        "Can't find {name}",
                        "{name}",
                        name,
                    ));
                    return false;
                }
            },
            None => {
                let Ok(mime) = gh0st_core::mime::of_path(&path) else {
                    self.toast("That file is gone");
                    return false;
                };
                let list = handlers::MimeApps::load(&handlers::list_path());
                match handlers::default_for(&self.openers, &list, mime) {
                    Some(a) => a.clone(),
                    None => {
                        self.toast("No app opens this file");
                        return false;
                    }
                }
            }
        };
        // Started a moment ago, its hello may wait unread.
        if let Some(pgid) = self
            .tasks
            .get(&target.file)
            .filter(|t| !t.linked && t.link.is_some())
            .map(|t| t.pgid)
        {
            self.read_link(pgid);
        }
        let running = self.tasks.get(&target.file);
        if running.is_some_and(|t| t.link_v < 2) {
            self.toast(gh0st_core::i18n::tr_arg(
                "Close {name} to open this file",
                "{name}",
                target.display_name(),
            ));
            return false;
        }
        let front = self.tasks.front().map(|t| t.id.clone());
        if front.as_deref() == Some(target.file.as_str()) {
            // The app in front opens it itself.
            return self.hand_files(&target.file, &[path]);
        }
        // Another handover waits for keys: one more file for the same app
        // joins it, anything else waits for nothing.
        match &mut self.pending {
            None => self.pending = Some(Pending::Open(target.file.clone(), vec![path])),
            Some(Pending::Open(id, files)) if *id == target.file => files.push(path),
            Some(_) => return false,
        }
        true
    }

    /// Sends `open` for each file to a running app on link version 2.
    /// False, with a toast, if it didn't take them.
    fn hand_files(&mut self, id: &str, files: &[PathBuf]) -> bool {
        if files.is_empty() {
            return true;
        }
        let Some(t) = self.tasks.get(id) else {
            return false;
        };
        let name = t.name.clone();
        let sent = t.link.as_ref().filter(|_| t.link_v >= 2).is_some_and(|l| {
            files
                .iter()
                .all(|f| l.send(&["open", &link::path_field(f)]))
        });
        if !sent {
            self.toast(gh0st_core::i18n::tr_arg(
                "{name} didn't take the file",
                "{name}",
                &name,
            ));
        }
        sent
    }

    /// Pauses the app in front and brings up app `id` over it, opening
    /// `files`; when `id` closes, the first comes back.
    fn open_over_front(&mut self, id: &str, files: &[PathBuf], now: u64) {
        let app = self
            .apps
            .iter()
            .chain(&self.openers)
            .find(|a| a.file == id)
            .cloned();
        let Some(app) = app else {
            return;
        };
        // From home or the notifications, nothing is parked and nothing
        // comes back after.
        let opener = if self.tasks.front().is_some() {
            match self.park_front(now) {
                Ok(o) => Some(o),
                Err(Some(name)) => {
                    return self.toast(gh0st_core::i18n::tr_arg(
                        "{name} can't be paused",
                        "{name}",
                        &name,
                    ));
                }
                Err(None) => return,
            }
        } else {
            None
        };
        self.return_to.retain(|(opened, _)| opened != id);
        if let Some(o) = &opener {
            self.return_to.push((app.file.clone(), o.clone()));
        }
        match self.tasks.get(id).map(|t| t.state) {
            Some(tasks::State::Closing { .. }) => {
                if opener.is_some() {
                    self.return_to.pop();
                }
                self.take_screen();
                self.toast(gh0st_core::i18n::tr_arg(
                    "{name} is closing",
                    "{name}",
                    app.display_name(),
                ));
            }
            Some(_) => {
                self.resume(id, now);
                self.hand_files(id, files);
            }
            None => self.launch(&app, files),
        }
    }

    /// Watches an app's own notice folder too.
    fn watch_notices(&self, dir: &Path) {
        #[cfg(target_os = "linux")]
        for (wake, w) in &self.watches {
            if *wake == Wake::Notices {
                w.add(dir);
            }
        }
        #[cfg(not(target_os = "linux"))]
        let _ = dir;
    }

    /// Reads the notice folders again. With `announce`, a notice not seen
    /// before shows as a toast, unless the screen is dark or locked.
    fn reload_notices(&mut self, announce: bool) {
        let mut all = notify::read_dir(&notify::system_dir(), true);
        all.extend(notify::read_dir(&notify::user_dir(), false));
        all.extend(notify::read_app_dirs(&notify::user_dir()));
        // The clock may jump after the shell starts: count back from now.
        let up = rt::now_ms().saturating_sub(self.started_ms) / 1000;
        let shell = notify::now_secs().saturating_sub(up);
        let boot = gh0st_core::update::boot_time();
        all.retain(|n| !n.over(boot, shell));
        self.dismissed.keep_only(&all);
        all.retain(|n| !(n.system && self.dismissed.has(n)));
        all.sort_by_key(|n| std::cmp::Reverse(n.time));
        let fresh = all
            .iter()
            .find(|n| {
                !self
                    .notices_known
                    .iter()
                    .any(|(id, t)| *id == n.id() && *t == n.time)
            })
            .cloned();
        self.notices_known = all.iter().map(|n| (n.id(), n.time)).collect();
        self.notices = all;
        self.sync_notices();
        if let Some(n) = fresh.filter(|_| announce) {
            // The dark makes no sound: the chime waits for the wake. The
            // lock screen chimes but shows nothing.
            if self.screen == Screen::Off {
                self.chime_at_wake = true;
            } else {
                self.sound(Sound::Notice);
                if !self.locked() {
                    self.announce(&n);
                }
            }
        }
    }

    /// The app a notice belongs to, as home shows it: name and picture.
    fn notice_row(&mut self, n: &Notice) -> notices::Row {
        let app = self.apps.iter().find(|a| a.answers_to(&n.app)).cloned();
        match app {
            Some(a) => {
                let e = self.entry_for(&a);
                notices::Row {
                    notice: notices::display_notice(n),
                    name: e.name,
                    icon: e.icon,
                }
            }
            None => notices::Row {
                notice: notices::display_notice(n),
                name: n.app.clone(),
                icon: Icon::Letter { tint: n.app.len() },
            },
        }
    }

    /// The panel's rows, the tiles' numbers and the switcher's chip follow
    /// the notices.
    fn sync_notices(&mut self) {
        let list = self.notices.clone();
        let rows = list.iter().map(|n| self.notice_row(n)).collect();
        self.panel.set(rows);
        let counts: Vec<(String, u32)> = self
            .apps
            .iter()
            .map(|a| (a.file.clone(), self.count_for(a)))
            .collect();
        self.home
            .set_counts(|id| counts.iter().find(|(f, _)| f == id).map_or(0, |(_, n)| *n));
        self.switcher.set_notices(list.len());
        self.dirty = true;
    }

    /// A new notice: a toast with its app's picture, over an app too.
    fn announce(&mut self, n: &Notice) {
        let row = self.notice_row(n);
        if self.app_front() {
            let t = self.t;
            let v = home::visual(&t, &row.icon, &row.name, Size::Tiny);
            let (name, title) = (row.name.clone(), row.notice.title.clone());
            self.set_popup(|c| {
                let bottom = t.m.height - t.m.hint_h;
                widgets::notice_toast(c, &t, bottom, &v, &name, &title)
            });
        }
        self.level = None;
        self.toast = Some((String::new(), rt::now_ms() + NOTICE_TOAST_MS));
        self.toast_notice = Some(row);
        self.dirty = true;
    }

    fn open_notices(&mut self, back: Screen) {
        self.panel_back = back;
        self.panel.reset();
        self.switcher.cancel_hold();
        self.screen = Screen::Notices;
        self.dirty = true;
    }

    fn notices_back(&mut self) {
        self.panel.cancel_hold();
        self.screen = self.panel_back;
        self.dirty = true;
    }

    /// Clears notice `n`: an app's file goes; a system notice is remembered
    /// as dismissed until it is posted anew.
    fn dismiss(&mut self, n: &Notice) {
        // A poster on the bus hears that the user cleared it.
        if n.via_bus {
            self.services.say_session(&["closed", &n.id()]);
        }
        self.drop_notice(n);
    }

    /// Takes notice `n` off the list and its file away.
    fn drop_notice(&mut self, n: &Notice) {
        if n.system {
            self.dismissed.add(n);
            if let Err(e) = self.dismissed.save(&notify::dismissed_path()) {
                eprintln!("gh0st shell: notices: {e}");
            }
        } else if let Some(p) = &n.from {
            match std::fs::remove_file(p) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    eprintln!("gh0st shell: notices: {e}")
                }
                _ => {}
            }
        } else if let Err(e) = notify::remove(&notify::user_dir(), &n.app, &n.tag) {
            eprintln!("gh0st shell: notices: {e}");
        }
        self.notices
            .retain(|m| m.id() != n.id() || m.system != n.system);
        self.sync_notices();
    }

    /// Enter opened notice `n`: an event is done with, news still true
    /// stays.
    fn opened_notice(&mut self, n: &Notice) {
        if !n.stays() {
            self.drop_notice(n);
        }
    }

    /// Action `id` of notice `n`: to its poster on the bus, or to its app
    /// over the link if it runs. Nothing comes to the front for it.
    fn notice_action(&mut self, n: &Notice, id: &str) -> bool {
        if n.via_bus {
            return self.services.say_session(&["action", &n.id(), id]);
        }
        let task = self
            .apps
            .iter()
            .chain(&self.openers)
            .find(|a| a.answers_to(&n.app))
            .map(|a| a.file.clone());
        let Some(t) = task.and_then(|f| self.tasks.get(&f)) else {
            return false;
        };
        t.link_v >= 2
            && t.link
                .as_ref()
                .is_some_and(|l| l.send(&["action", &n.tag, id]))
    }

    /// Enter on a notice: its default action runs, then its file opens in
    /// its app, or its app comes up. It clears the notice, unless what the
    /// notice says is still true.
    fn open_notice(&mut self) {
        let Some(n) = self.panel.selected().map(|r| r.notice.clone()) else {
            return;
        };
        if !n.default.is_empty() {
            self.notice_action(&n, &n.default.clone());
        }
        if let Some(f) = n.file.clone() {
            self.opened_notice(&n);
            self.open_file(None, f);
            return;
        }
        let Some(app) = self.apps.iter().find(|a| a.answers_to(n.target())).cloned() else {
            if n.default.is_empty() {
                self.toast("No app opens this");
            } else {
                self.opened_notice(&n);
            }
            return;
        };
        self.opened_notice(&n);
        match self.tasks.get(&app.file).map(|t| t.state) {
            Some(tasks::State::Closing { .. }) => self.toast(gh0st_core::i18n::tr_arg(
                "{name} is closing",
                "{name}",
                app.display_name(),
            )),
            Some(_) => self.pending = Some(Pending::Resume(app.file.clone())),
            None => self.launch(&app, &[]),
        }
    }

    /// The hold on 4 fills, and at its end clears every notice, if its key
    /// is still down.
    fn clear_all_tick(&mut self) {
        match self.panel.hold_tick(rt::now_ms()) {
            HoldTick::Idle => {}
            HoldTick::Fill => self.dirty = true,
            HoldTick::Done(key) => {
                self.dirty = true;
                if !self.held.contains(&key) {
                    return;
                }
                for n in self.notices.clone() {
                    self.dismiss(&n);
                }
            }
        }
    }

    fn notices_key(&mut self, k: Key, now: u64) {
        if k.state == State::Release && self.panel.let_go(k.code) {
            self.toast("Hold to clear all");
            return;
        }
        if k.state == State::Press && self.panel.holding() {
            self.panel.cancel_hold();
            self.dirty = true;
        }
        let armed = |flag: &mut bool| match k.state {
            State::Press => {
                *flag = true;
                false
            }
            State::Release if *flag => {
                *flag = false;
                true
            }
            _ => false,
        };
        if k.is(code::ENTER) {
            if armed(&mut self.enter_armed) {
                self.open_notice();
            }
            return;
        }
        if k.is(code::ESC) {
            if armed(&mut self.esc_armed) {
                self.notices_back();
            }
            return;
        }
        if k.state == State::Release {
            return;
        }
        match k.nav(true) {
            Some(keys::Nav::Up) => self.panel.move_by(-1),
            Some(keys::Nav::Down) => self.panel.move_by(1),
            Some(_) => return,
            None if k.state != State::Press => return,
            None if k.is(code::BACKSPACE) || k.ch == Some('8') => {
                if let Some(n) = self.panel.selected().map(|r| r.notice.clone()) {
                    self.dismiss(&n);
                }
            }
            None if k.ch == Some('4') => self.panel.hold_all(k.code, now),
            None if matches!(k.ch, Some('5' | '6' | '7')) => {
                let Some(n) = self.panel.selected().map(|r| r.notice.clone()) else {
                    return;
                };
                let at = (k.ch.map_or(0, |c| c as u32) - '5' as u32) as usize;
                let id = notices::action_keys(&n)[at].map(String::from);
                if let Some(id) = id {
                    let label = n.action(&id).unwrap_or_default().to_string();
                    if self.notice_action(&n, &id) {
                        self.toast(label);
                    } else {
                        self.toast("That app isn't running");
                    }
                }
            }
            None => return,
        }
        self.dirty = true;
    }

    fn draw_menu(&mut self) {
        let t = self.t;
        let Some(m) = &self.home_menu else {
            return;
        };
        let (sel, top) = (m.sel, m.top);
        let rows = self.menu_rows();
        let view = menu_view(&rows);
        home::draw_menu(&mut self.canvas, &t, &view, sel, top);
        if let Some(card) = self.home_menu.as_ref().and_then(|m| m.card.as_ref()) {
            card.draw(&mut self.canvas, &t);
        }
    }

    /// Where home's menu lies on screen now.
    fn menu_place(&self) -> home::MenuPlace {
        let rows = self.menu_rows();
        let top = self.home_menu.as_ref().map_or(0, |m| m.top);
        home::menu_place(&self.t, &menu_view(&rows), top)
    }

    /// Opens home's menu on row `sel`, for what is selected.
    fn open_menu(&mut self, sel: usize) {
        let target = self.home.selected().map(|e| MenuTarget {
            pin: home::pin_key(e),
            name: e.name.clone(),
            app: (!e.is_folder).then(|| e.id.clone()),
        });
        let mut m = HomeMenu {
            sel: 0,
            top: 0,
            target,
            folders: self.home.folders(),
            card: None,
        };
        m.select(sel, &self.t);
        self.home_menu = Some(m);
        self.dirty = true;
    }

    fn draw_lock(&mut self, clock: &str) {
        let t = self.t;
        let mut bar = status_of("", self.battery, self.net, &[], None);
        bar.bluetooth = self.bluetooth;
        bar.tools = !self.tools.is_empty();
        bar.root = !self.rooted.is_empty();
        let date = rt::date_text();
        let wait = self.tries.wait(password::boottime());
        let pw_on = self.lock_password;
        let wait_note = gh0st_core::i18n::tr_arg("Try again in {count} s", "{count}", wait);
        // Only how many: what they say stays behind the lock.
        let waiting = match self.notices.len() {
            0 => String::new(),
            1 => "1 notification".into(),
            n => gh0st_core::i18n::tr_arg("{count} notifications", "{count}", n),
        };
        let no_password = !self.lock.field_open()
            && pw_on
            && !self.probing
            && self.account.is_some_and(|a| a != Account::Password);
        // What plays, on the pane at rest, unless the missing password
        // needs it. The count of notices then goes at its end.
        let playing = self
            .playing
            .as_ref()
            .filter(|_| self.lock_media && !self.lock.field_open() && !no_password)
            .map(lock::playing_line);
        let count = self.notices.len().to_string();
        let note = if playing.is_some() {
            (!waiting.is_empty()).then_some((Tone::Info, count.as_str()))
        } else if !self.lock.field_open() {
            if no_password {
                Some((Tone::Info, "No password set"))
            } else {
                (!waiting.is_empty()).then_some((Tone::Info, waiting.as_str()))
            }
        } else if self.lock.checking {
            Some((Tone::Info, "Checking\u{2026}"))
        } else if wait > 0 {
            Some((Tone::Warning, wait_note.as_str()))
        } else if self.lock.wrong {
            Some((Tone::Critical, "Wrong password"))
        } else {
            None
        };
        let l = widgets::Lock {
            clock,
            date: &date,
            field: self.lock.field_open().then(|| self.lock.typed()),
            ready: !self.lock.checking && wait == 0,
            note,
            bell: !self.lock.field_open() && !no_password && !waiting.is_empty(),
            line: playing.as_ref().map(|(icon, text)| (*icon, text.as_str())),
        };
        widgets::lock_screen(&mut self.canvas, &t, &bar, &l);
    }

    /// The volume or brightness level in the top bar's place, over an app
    /// too, for as long as a toast.
    fn show_level(&mut self, icon: &'static str, label: &'static str, pct: u8) {
        let label = gh0st_core::i18n::tr(label);
        if self.app_front() {
            let t = self.t;
            self.set_popup(|c| widgets::level_bar(c, &t, icon, label, pct));
        }
        self.level = Some((icon, label, pct));
        self.toast = Some((String::new(), rt::now_ms() + TOAST_MS));
        self.dirty = true;
    }

    /// A system sound of the shell's, while the user has them on and could
    /// hear one.
    fn sound(&mut self, s: Sound) {
        if self.config.sounds() {
            self.app_sound(s);
        }
    }

    /// A sound an app asked for: the app checked the setting, which the
    /// shell reads again only once the app leaves the front.
    fn app_sound(&mut self, s: Sound) {
        if !self.quiet() && self.screen != Screen::Off {
            self.player.play(s, rt::now_ms());
        }
    }

    /// Muted, or the volume at nothing.
    fn quiet(&self) -> bool {
        self.muted == Some(true) || self.volume == Some(0)
    }

    fn toast(&mut self, text: impl Into<String>) {
        let text = gh0st_core::i18n::diagnostic(&text.into());
        if self.debug {
            eprintln!("gh0st shell: toast {text}");
        }
        self.level = None;
        self.toast_notice = None;
        if self.app_front() {
            self.show_popup(&text);
        }
        self.toast = Some((text, rt::now_ms() + TOAST_MS));
        self.dirty = true;
    }

    /// Saves the app and its current text composition.
    fn screenshot(&mut self) -> std::io::Result<PathBuf> {
        let mut shot = self.grab();
        if self.pinyin.popup {
            self.pinyin
                .engine
                .draw(&mut shot, &self.t, self.pinyin_area());
        }
        save_screenshot(&shot)
    }

    /// What the panel shows. Over an app, without the shell's overlays.
    fn grab(&mut self) -> Canvas {
        if !self.app_front() {
            return self.canvas.clone();
        }
        let mut shot = Canvas::new(self.t.m.width, self.t.m.height);
        self.display.read_into(&mut shot);
        for o in [&self.banner, &self.popup].into_iter().flatten() {
            o.patch_under(&mut shot);
        }
        // The app's own bar is part of its picture, though the shell draws it.
        if let (Some(_), Some(k)) = (&self.app_bar, &self.app_bar_key) {
            paint_bar(&mut shot, &self.t, k);
        }
        shot
    }

    /// An app asks for a screenshot (`quiet`: the user said Always) or a
    /// colour from the screen. The screen is frozen now, as the app left
    /// it, and the question shows over it.
    fn ask_screen(&mut self, verb: &'static str, id: &str, pid: i32, app: &str, quiet: bool) {
        let Ok(n) = id.parse::<u64>() else {
            return;
        };
        let Some(app) = self.front_asker(pid, app) else {
            self.services.say_session(&[verb, id, "deny"]);
            return;
        };
        if self.shot.len() >= FROZEN_MAX {
            self.services.say_session(&[verb, id, "deny"]);
            return;
        }
        let shot = self.grab();
        if quiet {
            self.shot.push((n, shot));
            return self.answer_portal(n, verb, Answer::Once);
        }
        let m = self.t.m;
        let ground = if verb == "color" {
            // Colours as they are: no dimming, no frost.
            let px = shot.pixels().to_vec();
            let b = Rc::new(gh0st_ui::canvas::Backdrop {
                frost: Rc::new(px.clone()),
                back: px,
            });
            wallpaper::Baked {
                home: b.clone(),
                lock: b,
            }
        } else {
            let b = wallpaper::frozen(&shot, &self.t.c, m.bar_h as usize, m.hint_h as usize);
            wallpaper::Baked {
                home: b.clone(),
                lock: b,
            }
        };
        self.preview.push((n, ground));
        self.shot.push((n, shot));
        let kind = match verb {
            "color" => Kind::PickColor,
            _ => Kind::Approve {
                app,
                what: String::new(),
            },
        };
        self.prompts.push(Ask {
            origin: Origin::Portal(n, verb),
            kind,
        });
        self.light_for_question();
    }

    fn on_key(&mut self, k: Key, now: u64) {
        if self.bye.is_some() {
            return;
        }
        if k.state == State::Press && self.home.reset_marquee() {
            self.dirty = true;
        }
        // The key that woke the screen or closed a banner does nothing
        // more: not its repeats, not its release.
        if k.state != State::Press && self.swallow_release == Some(k.code) {
            if k.state == State::Release {
                self.swallow_release = None;
            }
            return;
        }
        // A key ends the slide at once. Under an app the app is not back
        // yet, so the key goes nowhere.
        if k.state == State::Press
            && let Some(s) = self.lock_slide.take()
        {
            self.dirty = true;
            if s.app.is_some() {
                self.swallow_release = Some(k.code);
                return;
            }
        }
        // In the dark a media key goes to the player and the screen stays
        // dark, as with a headset's. Fn waits for the key it holds, and
        // wakes on its release if none came.
        if self.screen == Screen::Off && !self.media_keys_taken() {
            let is_fn = k.is(code::FN) || k.is(code::FN_M5);
            if k.state == State::Press {
                self.dark_fn = is_fn.then_some(k.code);
            }
            if let Some(v) = Verb::of_key(k.code) {
                if k.state == State::Press {
                    self.player_verb(v);
                }
                return;
            }
            if is_fn {
                if k.state == State::Release && self.dark_fn.take() == Some(k.code) {
                    self.last_input = now;
                    self.undim();
                    if !self.app_front() {
                        self.wake(now);
                    }
                }
                return;
            }
        }
        // A held key is input too: dark waits until it comes up.
        if k.state != State::Repeat {
            self.last_input = now;
            self.undim();
        }
        if self.app_front() {
            self.app_key(&k);
            return;
        }
        if self.screen == Screen::Off {
            if k.state == State::Press {
                self.swallow_release = Some(k.code);
                // Tab may wake it to the lock screen: Enter then unlocks.
                if self.wake(now) && k.is(code::TAB) {
                    self.lock.key(&k, now, false, false);
                }
            }
            return;
        }
        if self.global_key(&k) {
            return;
        }
        if self.low.warning() != Warning::None
            && k.state == State::Press
            && self.low.warning() != Warning::Countdown
        {
            self.low.dismiss();
            self.dirty = true;
            self.swallow_release = Some(k.code);
            return;
        }
        if self.screen == Screen::Prompt {
            self.prompt_key(&k, now);
            return;
        }
        if self.screen == Screen::Locked {
            let password = self.wants_password(now);
            let waiting = self.tries.wait(password::boottime()) > 0;
            match self.lock.key(&k, now, password, waiting) {
                lock::Action::None => {}
                lock::Action::Redraw => self.dirty = true,
                lock::Action::Unlock => {
                    self.sound(Sound::Unlock);
                    self.unlock();
                }
                lock::Action::Check(typed) => {
                    self.check_password(typed);
                    self.dirty = true;
                }
            }
            return;
        }
        if k.state == State::Press && !k.is(code::ESC) && self.esc_hold.holding() {
            self.esc_hold.cancel();
            self.dirty = true;
        }
        // Fn+Tab switches apps. Its release acts, even if Fn came up
        // first, and held it never locks as Tab does.
        if k.is(code::TAB) && k.state == State::Press && !k.fn_ {
            // A lost release must not turn the next Tab into a switch.
            self.switch_armed = false;
        }
        if k.is(code::TAB) && (k.fn_ || self.switch_armed) {
            match k.state {
                State::Press => self.switch_armed = true,
                State::Release if std::mem::take(&mut self.switch_armed) => {
                    let quiet = self.home_menu.is_some() || self.power.is_some();
                    match self.screen {
                        Screen::Switcher => self.switcher_back(),
                        Screen::Notices => self.notices_back(),
                        // Opened from home, the switcher starts on Home: what is in front.
                        Screen::Home if !quiet => self.open_switcher(Back::Home, 0),
                        _ => {}
                    }
                }
                _ => {}
            }
            return;
        }
        if self.screen == Screen::Home && self.power.is_some() {
            self.power_key(&k, now);
            return;
        }
        if k.is(code::TAB) && self.home_menu.is_none() {
            match k.state {
                State::Press => self.tab_down = Some(now),
                // A tap opens the task manager from home and closes it
                // again. A hold locks the screen instead (see tick).
                State::Release if self.tab_down.take().is_some() => match self.screen {
                    Screen::Switcher => self.switcher_back(),
                    Screen::Home => {
                        // Opened from home, the switcher starts on Home: what is in front.
                        let at = 0;
                        self.open_switcher(Back::Home, at);
                    }
                    _ => {}
                },
                _ => {}
            }
            return;
        }
        if self.screen == Screen::Switcher {
            self.switcher_key(k, now);
            return;
        }
        if self.screen == Screen::Notices {
            self.notices_key(k, now);
            return;
        }
        if self.home_menu.is_some() {
            self.menu_key(k);
            return;
        }
        match self.home.mode() {
            Mode::Nav => self.nav_key(k),
            Mode::Search => self.search_key(k),
        }
    }

    /// Keys while an app is in front. The app reads them too: the shell
    /// takes only Fn+Tab, which it never types to the app, ESC held, and
    /// the global keys.
    fn app_key(&mut self, k: &Key) {
        if is_screenshot(k) && k.state == State::Press {
            let msg = screenshot_message(self.screenshot());
            self.toast(msg);
            return;
        }
        if keys::switch_key(k) && k.state == State::Press {
            self.pending = Some(Pending::Pause);
            return;
        }
        if keys::media_key(k.code) && self.media_keys_taken() {
            return;
        }
        self.global_key(k);
    }

    /// The app in front keeps Fn+Q, W and E. A headset's keys never reach
    /// it, so they still go to the player.
    fn media_keys_taken(&self) -> bool {
        self.tasks
            .front()
            .is_some_and(|t| t.ours && t.takes_media_keys)
    }

    /// A key on a headset. Its volume and mute work as the keyboard's do,
    /// but say nothing while the screen is dark. Its transport keys go to
    /// the player there too, without waking the screen.
    fn on_media_key(&mut self, e: MediaEvent, now: u64) {
        let (code, value) = match e {
            // A press on a device that went never comes up.
            MediaEvent::Gone(_) => {
                self.media_gesture.reset();
                return;
            }
            MediaEvent::Key { value: 2, .. } => return,
            MediaEvent::Key {
                device,
                code: code::PLAYPAUSE,
                value,
                one_button: true,
            } => {
                self.media_gesture.key(device, value, now);
                return;
            }
            MediaEvent::Key { code, value, .. } => (code, value),
        };
        let state = if value == 1 {
            State::Press
        } else {
            State::Release
        };
        if self.screen == Screen::Off {
            if state == State::Press {
                match code {
                    code::VOLUMEUP => {
                        self.volume_key(true, false);
                    }
                    code::VOLUMEDOWN => {
                        self.volume_key(false, false);
                    }
                    code::MUTE => {
                        self.mute_key(false);
                    }
                    _ => {
                        if let Some(v) = Verb::of_key(code) {
                            self.player_verb(v);
                        }
                    }
                }
            }
            return;
        }
        let k = Key {
            code,
            state,
            ch: None,
            text: None,
            shift: false,
            ctrl: false,
            alt: false,
            fn_: false,
        };
        self.global_key(&k);
    }

    /// Keys that work everywhere, apps included: brightness, volume, mute,
    /// screenshot, and the player's transport keys.
    fn global_key(&mut self, k: &Key) -> bool {
        if k.state == State::Release {
            return keys::media_key(k.code)
                || matches!(
                    k.code,
                    code::BRIGHTNESSUP
                        | code::BRIGHTNESSDOWN
                        | code::VOLUMEUP
                        | code::VOLUMEDOWN
                        | code::MUTE
                        | code::SYSRQ
                        | code::PRINT
                );
        }
        if is_screenshot(k) && k.state == State::Press {
            let msg = screenshot_message(self.screenshot());
            self.toast(msg);
            return true;
        }
        if let Some(v) = Verb::of_key(k.code) {
            if k.state == State::Press {
                self.player_verb(v);
            }
            return true;
        }
        match k.code {
            code::BRIGHTNESSUP | code::BRIGHTNESSDOWN => {
                if let Some(bl) = &self.backlight {
                    let raw = bl.step(bl.level(), k.code == code::BRIGHTNESSUP);
                    let _ = bl.set(raw);
                    let pct = bl.percent(raw);
                    self.save_config(|c| c.set_int(config::key::BRIGHTNESS, raw as i64));
                    self.show_level("sun", "Brightness", pct);
                }
                true
            }
            code::VOLUMEUP => self.volume_key(true, true),
            code::VOLUMEDOWN => self.volume_key(false, true),
            code::MUTE => self.mute_key(true),
            _ => false,
        }
    }

    /// A media key's meaning, to whichever player `gh0st session` shows.
    /// Nothing plays, or no session: nothing happens.
    fn player_verb(&mut self, v: Verb) {
        if self.debug || self.sim {
            eprintln!("gh0st shell: player {}", v.word());
        }
        self.services.say_session(&[playing::LINE, v.word()]);
    }

    fn volume_key(&mut self, up: bool, show: bool) -> bool {
        let step = if up {
            config::VOLUME_STEP
        } else {
            -config::VOLUME_STEP
        };
        let v = (self.volume.unwrap_or(50) as i32 + step).clamp(0, 100) as u8;
        self.apply_volume(v);
        if show {
            let label = if self.muted == Some(true) {
                "Muted"
            } else {
                "Volume"
            };
            self.show_level("volume-2", label, v);
        }
        true
    }

    fn mute_key(&mut self, show: bool) -> bool {
        let muted = !self.muted.unwrap_or(false);
        self.apply_mute(muted);
        if show {
            match (muted, self.volume) {
                (true, v) => self.show_level("volume-x", "Muted", v.unwrap_or(0)),
                (false, Some(v)) => self.show_level("volume-2", "Volume", v),
                (false, None) => self.toast("Sound on"),
            }
        }
        true
    }

    /// An app of ours reads the mice itself: the Desktop's sway.
    fn mouse_taken(&self) -> bool {
        self.tasks.iter().any(|t| t.ours && t.takes_mouse)
    }

    /// Opens the pointers on the device while the shell has the mouse,
    /// and closes them while sway has it. A press held then is cancelled.
    fn sync_pointers(&mut self) {
        let taken = self.mouse_taken();
        if taken && self.press.is_some() {
            // The press is cancelled where the app hears it.
            self.send_drag();
            if let Some(p) = self.press.take() {
                let (x, y) = self.cursor.at();
                self.end_press(p, x, y, rt::now_ms());
            }
        }
        let want = self.mouse_ok && self.on_device && !taken;
        if want == self.pointers.is_some() {
            return;
        }
        if want {
            let kb = self.input.device_path().map(Path::to_path_buf);
            let mut p = Pointers::new(kb.as_deref(), self.t.m.width, self.t.m.height);
            p.open();
            if self.debug {
                eprintln!("gh0st shell: {} pointers", p.count());
            }
            self.pointers = Some(p);
            return;
        }
        // Their held press was cancelled above.
        self.swipe = None;
        self.mouse_held = 0;
        if let Some(mut p) = self.pointers.take() {
            p.close(&mut Vec::new());
        }
        self.cursor.hide();
    }

    /// The cursor may show: the shell's own screens, and an app that
    /// hears the pointer. Over a stock app it hides, and that app gets
    /// nothing.
    fn cursor_shows(&self) -> bool {
        if !self.mouse_ok || self.bye.is_some() {
            return false;
        }
        if self.screen == Screen::Off && !self.app_front() {
            return false;
        }
        if self.mouse_taken() {
            return false;
        }
        self.tasks.front().is_none_or(|t| self.hears_pointer(t))
    }

    fn hears_pointer(&self, t: &Task) -> bool {
        self.mouse_ok && t.speaks().pointer && t.linked && t.link_v >= 5 && t.link.is_some()
    }

    /// Moves slot 2 when a move is due, or takes it off.
    fn sync_cursor(&mut self, now: u64) {
        let want = self.cursor.wanted(self.cursor_shows());
        if !self.cursor.due(want, now) {
            return;
        }
        let screen = self.canvas.bounds();
        let set = self.cursor.apply(self.display.as_mut(), screen, want, now);
        if self.debug {
            match want {
                Some((x, y)) if set => eprintln!("gh0st shell: cursor at {x} {y}"),
                Some(_) => eprintln!("gh0st shell: the driver refused the cursor"),
                None => eprintln!("gh0st shell: cursor hidden"),
            }
        }
    }

    /// Sends `pointer` to the app with group `pgid`, if it hears it.
    fn tell_pointer(&self, pgid: i32, kind: PointerKind, x: i32, y: i32) {
        self.tell_pointer_from(pgid, kind, x, y, true);
    }

    /// As `tell_pointer`, saying whether a mouse (`cursor`) or a finger
    /// made it: a press says so.
    fn tell_pointer_from(&self, pgid: i32, kind: PointerKind, x: i32, y: i32, cursor: bool) {
        let Some(t) = self.tasks.iter().find(|t| t.pgid == pgid) else {
            return;
        };
        if !self.hears_pointer(t) {
            return;
        }
        let m = link::pointer_message(&pointer::Event { kind, x, y, cursor });
        if let Some(l) = &t.link {
            l.send(&m.iter().map(String::as_str).collect::<Vec<_>>());
        }
        if self.debug {
            eprintln!("gh0st shell: {} to {}", m.join(" "), t.id);
        }
    }

    /// The drag's last move this wake, to the app that has the press.
    fn send_drag(&mut self) {
        if let (Some((x, y)), Some(Press::App(pgid))) = (self.drag_to.take(), self.press) {
            self.tell_pointer(pgid, PointerKind::Move, x, y);
        }
    }

    /// One pointer event: from a mouse or a touch, or a sim's script.
    fn on_pointer(&mut self, e: pointer::Event, now: u64) {
        // Whatever else is going on, a button that came up is up.
        match e.kind {
            PointerKind::BackUp => {
                self.mouse_held &= !HELD_BACK;
                return;
            }
            PointerKind::MenuUp => {
                self.mouse_held &= !HELD_MENU;
                return;
            }
            PointerKind::Release | PointerKind::Cancel => self.mouse_held &= !HELD_LEFT,
            _ => {}
        }
        if self.bye.is_some() || self.mouse_taken() {
            return;
        }
        self.hold_from(&e);
        // A mouse with no cursor can't be aimed: only a touch works then.
        // A press from before the driver refused the cursor still ends,
        // with no click: left held, it would swallow every press after.
        let unaimed = e.cursor && !self.cursor.works;
        if unaimed && !matches!(e.kind, PointerKind::Release | PointerKind::Cancel) {
            return;
        }
        if e.kind == PointerKind::Cancel || unaimed {
            self.send_drag();
            self.swipe = None;
            if let Some(p) = self.press.take() {
                self.end_press(p, e.x, e.y, now);
            }
            return;
        }
        // Input, as a key is: the dark waits, and a dim screen comes back.
        self.last_input = now;
        self.undim();
        if e.kind != PointerKind::Move && self.home.reset_marquee() {
            self.dirty = true;
        }
        if e.cursor {
            self.cursor.to(e.x, e.y);
        }
        if self.screen == Screen::Off && !self.app_front() {
            // It wakes the screen and does nothing more, its release
            // included.
            match e.kind {
                PointerKind::Release => {
                    if let Some(p) = self.press.take() {
                        self.end_press(p, e.x, e.y, now);
                    }
                }
                _ => {
                    if e.kind == PointerKind::Press {
                        self.press = Some(Press::Nothing);
                    }
                    self.wake(now);
                }
            }
            return;
        }
        match e.kind {
            PointerKind::Move => {
                if let Some(Press::App(_)) = self.press {
                    self.drag_to = Some((e.x, e.y));
                }
                self.swipe_to(e.x, e.y, now);
            }
            PointerKind::Press => {
                self.send_drag();
                // A press with one already held (a second device) is the
                // same press.
                if self.press.is_none() {
                    let p = self.press_at(e.x, e.y, !e.cursor, now);
                    self.press = Some(p);
                    self.swipe = self.swipe_from(e.x, e.y, now);
                }
            }
            PointerKind::Release => {
                self.send_drag();
                // The drag's last spot shows, then nothing is clicked.
                self.sync_swipe(now, true);
                self.swipe = None;
                if let Some(p) = self.press.take() {
                    self.release(p, e.x, e.y, now);
                }
            }
            PointerKind::Wheel(n) => {
                self.send_drag();
                self.wheel_at(e.x, e.y, n, now);
            }
            PointerKind::Menu => {
                self.send_drag();
                self.menu_at(e.x, e.y);
            }
            PointerKind::Back => {
                self.send_drag();
                self.back_at(e.x, e.y, now);
            }
            PointerKind::Cancel | PointerKind::BackUp | PointerKind::MenuUp => {}
        }
    }

    /// A mouse button went down over an app: held on, it is Esc held, the
    /// strip and then the close. The middle or a back button over any
    /// app. Over a stock app the left and the right too: it hears no
    /// click, and a two-button mouse has no other way out. Never a
    /// finger: a stock app may read the touchscreen itself. It needs no
    /// cursor, as none shows there.
    fn hold_from(&mut self, e: &pointer::Event) {
        let Some(t) = self.tasks.front() else {
            return;
        };
        let stock = !self.hears_pointer(t);
        let bit = match e.kind {
            PointerKind::Back => HELD_BACK,
            PointerKind::Press if stock && e.cursor => HELD_LEFT,
            PointerKind::Menu if stock => HELD_MENU,
            _ => return,
        };
        self.mouse_held |= bit;
        self.mouse_back = true;
    }

    /// The right button: over an app that hears the pointer, its menu, the
    /// bar the shell draws over it included. On home, as key 8: the home
    /// menu, on the item under it, or closed when it is open. The
    /// switcher's 8 closes an app, so there it does nothing, as on the
    /// notifications.
    fn menu_at(&mut self, x: i32, y: i32) {
        if let Some(t) = self.tasks.front() {
            if self.hears_pointer(t) {
                let pgid = t.pgid;
                self.tell_pointer(pgid, PointerKind::Menu, x, y);
            }
            return;
        }
        let home = self.screen == Screen::Home
            && self.power.is_none()
            && self.home.mode() == Mode::Nav
            && y >= self.t.m.bar_h
            && y < self.t.m.height - self.t.m.hint_h;
        if !home {
            return;
        }
        self.dirty = true;
        if self.home_menu.take().is_some() {
            return;
        }
        // The menu's Pin acts on what is selected: the click picks it.
        if let Some(i) = self.home.item_at(x, y)
            && self.home.index() != i
        {
            self.home.select(i);
            self.sound(Sound::Move);
        }
        self.open_menu(0);
        if self.debug {
            eprintln!("gh0st shell: home menu at {x} {y}");
        }
    }

    /// The middle button, or a side button for back: Esc. An app that
    /// hears the pointer taps its own; a stock app hears nothing, as the
    /// shell types into no app. Held over either, it is Esc held: the
    /// strip, then the close.
    fn back_at(&mut self, x: i32, y: i32, now: u64) {
        if let Some(t) = self.tasks.front() {
            // Held on, it closes the app: `hold_from` armed that.
            if self.hears_pointer(t) {
                let pgid = t.pgid;
                self.tell_pointer(pgid, PointerKind::Back, x, y);
            }
            return;
        }
        // A tap: holding Esc on home asks to restart, which a click never does.
        self.pointer_tap(code::ESC, now);
    }

    /// A press on home, the switcher or the notifications' body may become a
    /// drag that scrolls them.
    fn swipe_from(&self, x: i32, y: i32, now: u64) -> Option<Swipe> {
        if self.app_front() || y < self.t.m.bar_h || y >= self.t.m.height - self.t.m.hint_h {
            return None;
        }
        let top0 = match self.screen {
            Screen::Home
                if self.home.mode() == Mode::Nav
                    && self.home_menu.is_none()
                    && self.power.is_none() =>
            {
                self.home.top()
            }
            Screen::Switcher => self.switcher.top(),
            Screen::Notices if !self.panel.is_empty() => self.panel.top(),
            _ => return None,
        };
        Some(Swipe {
            from: (x, y),
            top0,
            went: 0,
            scrolling: false,
            pending: None,
            at: now.saturating_sub(mouse::FRAME_MS),
        })
    }

    /// The button is down and moved: past the slop the press is a scroll,
    /// and clicks nothing.
    fn swipe_to(&mut self, x: i32, y: i32, now: u64) {
        let Some(s) = self.swipe.as_mut() else {
            return;
        };
        if !s.scrolling {
            let far = (x - s.from.0).abs().max((y - s.from.1).abs());
            if far <= gh0st_ui::theme::DRAG_SLOP {
                return;
            }
            s.scrolling = true;
            if matches!(
                self.press,
                Some(Press::Item(_) | Press::Card(_) | Press::Notice(_))
            ) {
                self.press = Some(Press::Nothing);
            }
        }
        if let Some(s) = self.swipe.as_mut() {
            s.pending = Some((x, y));
        }
        self.sync_swipe(now, false);
    }

    /// Shows the drag's latest spot, a frame after the last unless `now`
    /// is forced: the list moves a whole row or card for each one the
    /// pointer passed, as far as its ends.
    fn sync_swipe(&mut self, now: u64, force: bool) {
        let Some(s) = self.swipe.as_mut() else {
            return;
        };
        let Some((x, y)) = s.pending else {
            return;
        };
        if !force && now < s.at + mouse::FRAME_MS {
            return;
        }
        s.pending = None;
        s.at = now;
        let (from, top0, before) = (s.from, s.top0, s.went);
        let t = self.t;
        let (pitch, across) = match self.screen {
            Screen::Home => self.home.pitch(),
            Screen::Switcher => (self.switcher.pitch(), true),
            Screen::Notices => (notices::Panel::pitch(&t), false),
            _ => return,
        };
        let d = if across { from.0 - x } else { from.1 - y };
        let went = d / pitch.max(1);
        if let Some(s) = self.swipe.as_mut() {
            s.went = went;
        }
        let moved = match self.screen {
            Screen::Home if self.home.layout() == Layout::Row => {
                // The row wraps: step it as the arrows do.
                let step = (went - before).signum();
                for _ in 0..(went - before).unsigned_abs() {
                    self.home.move_by(step, 0, now);
                }
                went != before
            }
            Screen::Home => self.home.scroll_to(top0, went),
            Screen::Switcher => self.switcher.scroll_to(top0, went),
            Screen::Notices => self.panel.scroll_to(&t, top0, went),
            _ => false,
        };
        if moved {
            self.dirty = true;
        }
    }

    /// The shell draws the top rows over the app: its bar, or the strip.
    fn bar_over_app(&self, y: i32) -> bool {
        y < self.t.m.bar_h && (self.app_bar.is_some() || self.banner.is_some())
    }

    /// What a press lands on, and what it does at once. `touch`: a finger
    /// made it, which an app hears.
    fn press_at(&mut self, x: i32, y: i32, touch: bool, now: u64) -> Press {
        if let Some(t) = self.tasks.front() {
            if !self.hears_pointer(t) {
                return Press::Nothing;
            }
            if self.bar_over_app(y) {
                return self.bar_spot(x, y).map_or(Press::Nothing, Press::Bar);
            }
            let pgid = t.pgid;
            self.tell_pointer_from(pgid, PointerKind::Press, x, y, !touch);
            return Press::App(pgid);
        }
        if y < self.t.m.bar_h {
            return self.bar_spot(x, y).map_or(Press::Nothing, Press::Bar);
        }
        if self.chips_are_keys()
            && let Some(code) = mouse::chip_key(&self.t, x, y)
        {
            self.pointer_key(code, 1, now);
            return Press::Key(code);
        }
        // The search bar's "Esc cancel" is the way out for a mouse with no
        // middle button, and for a finger.
        let searching = self.screen == Screen::Home
            && self.home.mode() == Mode::Search
            && self.home_menu.is_none()
            && self.power.is_none();
        if searching && widgets::search_bar_esc(&self.t).contains(x, y) {
            self.pointer_tap(code::ESC, now);
            return Press::Nothing;
        }
        match self.screen {
            // A row of the menu: selected now, run on the release.
            // On the folder's card a press does nothing; off it, it cancels.
            Screen::Home if self.menu_card() && self.power.is_none() => {
                if let Some(key) = FolderCard::hint_at(&self.t, x, y) {
                    self.pointer_tap(key, now);
                } else if !FolderCard::rect(&self.t).contains(x, y) {
                    self.pointer_tap(code::ESC, now);
                }
                Press::Nothing
            }
            Screen::Home if self.home_menu.is_some() && self.power.is_none() => {
                if let Some(i) = self.menu_place().row_at(x, y) {
                    let t = self.t;
                    if let Some(m) = self.home_menu.as_mut()
                        && m.sel != i
                    {
                        m.select(i, &t);
                        self.dirty = true;
                    }
                    return Press::MenuRow(i);
                }
                // Off its rows the menu closes, as a press outside a menu does.
                self.pointer_tap(code::ESC, now);
                Press::Nothing
            }
            // Off the chips, a press cancels the dialog: Esc never restarts.
            Screen::Home if self.power.is_some() => {
                self.pointer_tap(code::ESC, now);
                Press::Nothing
            }
            Screen::Prompt => self.prompt_press(x, y, now),
            Screen::Home => match self.home.item_at(x, y) {
                Some(i) => {
                    if self.home.index() != i {
                        self.home.select(i);
                        self.sound(Sound::Move);
                        self.dirty = true;
                    }
                    Press::Item(i)
                }
                None => Press::Nothing,
            },
            Screen::Switcher => match self.switcher.card_at(x, y) {
                Some(i) => {
                    if self.switcher.selected() != i {
                        self.switcher.select(i);
                        self.sound(Sound::Move);
                        self.dirty = true;
                    }
                    Press::Card(i)
                }
                None => Press::Nothing,
            },
            Screen::Notices => match self.panel.row_at(&self.t, x, y) {
                Some(i) => {
                    if self.panel.index() != i {
                        self.panel.select(i);
                        self.sound(Sound::Move);
                        self.dirty = true;
                    }
                    Press::Notice(i)
                }
                None => Press::Nothing,
            },
            _ => Press::Nothing,
        }
    }

    /// A press on the prompt: its key pills press their keys, an approval's
    /// chips theirs, the card's ground nothing. Off the card it is Esc,
    /// which says no and never yes. The colour picker takes no pointer.
    fn prompt_press(&mut self, x: i32, y: i32, now: u64) -> Press {
        let Some(ask) = self.prompts.current() else {
            return Press::Nothing;
        };
        let approve = matches!(ask.kind, prompt::Kind::Approve { .. });
        if ask.kind == prompt::Kind::PickColor {
            return Press::Nothing;
        }
        let key = self
            .prompt_spots
            .iter()
            .find_map(|&(r, k)| k.filter(|_| r.contains(x, y)));
        if let Some(code) = key {
            self.pointer_key(code, 1, now);
            return Press::Key(code);
        }
        // Only an approval's chips are keys: a password types digits.
        if let Some(code) = mouse::chip_key(&self.t, x, y).filter(|_| approve) {
            self.pointer_key(code, 1, now);
            return Press::Key(code);
        }
        let on_card = self
            .prompt_spots
            .iter()
            .any(|&(r, k)| k.is_none() && r.contains(x, y));
        if !on_card {
            self.pointer_tap(code::ESC, now);
        }
        Press::Nothing
    }

    /// The release ends what its press began.
    fn release(&mut self, p: Press, x: i32, y: i32, now: u64) {
        match p {
            Press::App(pgid) => self.tell_pointer(pgid, PointerKind::Release, x, y),
            Press::Key(code) => self.pointer_key(code, 0, now),
            Press::Bar(s) => {
                if self.bar_spot(x, y) == Some(s) {
                    self.bar_click(s, x, y);
                }
            }
            // On what was pressed, still selected: open it, as Enter.
            Press::Item(i) => {
                let home = self.screen == Screen::Home
                    && !self.app_front()
                    && self.home_menu.is_none()
                    && self.power.is_none();
                // The row centres the tile a press selects, so the release
                // lands on another: there the press alone says which.
                let row = self.home.layout() == Layout::Row;
                let on = row || self.home.item_at(x, y) == Some(i);
                if home && on && self.home.index() == i {
                    self.pointer_tap(code::ENTER, now);
                }
            }
            Press::MenuRow(i) => {
                let open = self.screen == Screen::Home && !self.app_front() && self.power.is_none();
                let on = self.menu_place().row_at(x, y) == Some(i);
                let sel = self
                    .home_menu
                    .as_ref()
                    .filter(|m| m.card.is_none())
                    .map(|m| m.sel);
                if open && on && sel == Some(i) {
                    self.pointer_tap(code::ENTER, now);
                }
            }
            Press::Card(i) => {
                let on = self.screen == Screen::Switcher && !self.app_front();
                if on && self.switcher.card_at(x, y) == Some(i) && self.switcher.selected() == i {
                    self.pointer_tap(code::ENTER, now);
                }
            }
            // Enter opens the notice's app and clears it.
            Press::Notice(i) => {
                let on = self.screen == Screen::Notices && !self.app_front();
                if on && self.panel.row_at(&self.t, x, y) == Some(i) && self.panel.index() == i {
                    self.pointer_tap(code::ENTER, now);
                }
            }
            Press::Nothing => {}
        }
    }

    /// A press that ends with no release: the app hears a cancel, and a
    /// chip's key goes up.
    fn end_press(&mut self, p: Press, x: i32, y: i32, now: u64) {
        match p {
            Press::App(pgid) => self.tell_pointer(pgid, PointerKind::Cancel, x, y),
            Press::Key(code) => self.pointer_key(code, 0, now),
            _ => {}
        }
    }

    /// The wheel: to the app's page, or the arrows on the shell's screens.
    fn wheel_at(&mut self, x: i32, y: i32, n: i32, now: u64) {
        if let Some(t) = self.tasks.front() {
            if self.hears_pointer(t) && !self.bar_over_app(y) {
                let pgid = t.pgid;
                self.tell_pointer(pgid, PointerKind::Wheel(n), x, y);
            }
            return;
        }
        let across = match self.screen {
            // Home's menu runs down the screen, whatever the layout.
            Screen::Home if self.home_menu.is_some() => false,
            Screen::Home => self.home.layout() == Layout::Row,
            Screen::Switcher => true,
            Screen::Notices => false,
            _ => return,
        };
        let code = mouse::wheel_key(n, across);
        // The arrows wrap home's menu; a wheel stops at its ends.
        let room = match self
            .home_menu
            .as_ref()
            .filter(|_| self.screen == Screen::Home)
        {
            Some(m) if m.card.is_some() => 0,
            Some(m) if n > 0 => m.actions().len().saturating_sub(m.sel + 1),
            Some(m) => m.sel,
            None => usize::MAX,
        };
        for _ in 0..(n.unsigned_abs() as usize).min(16).min(room) {
            self.pointer_tap(code, now);
        }
    }

    /// The digits are the chips' keys here, so a press on a chip is its
    /// key. Not where they type: search, the lock, a prompt.
    fn chips_are_keys(&self) -> bool {
        match self.screen {
            Screen::Home if self.menu_card() => false,
            Screen::Home => self.home.mode() == Mode::Nav || self.home_menu.is_some(),
            Screen::Switcher | Screen::Notices => true,
            _ => false,
        }
    }

    /// The bar's spot under `(x, y)`: the app's bar the shell draws, or
    /// home's and the switcher's, whose dock is the open apps.
    fn bar_spot(&self, x: i32, y: i32) -> Option<BarSpot> {
        if y >= self.t.m.bar_h {
            return None;
        }
        let find = |spots: Vec<(Rect, BarSpot)>| {
            spots
                .into_iter()
                .find(|(r, _)| r.contains(x, y))
                .map(|s| s.1)
        };
        if self.app_front() {
            let key = self
                .app_bar_key
                .as_ref()
                .filter(|_| self.app_bar.is_some())?;
            return find(widgets::status_spots(&self.t, &bar_status(key)));
        }
        let front = match self.screen {
            Screen::Home if self.power.is_none() => 0,
            Screen::Switcher => self.switcher.selected(),
            // The notifications lead with a back arrow, as an app's page.
            Screen::Notices => {
                let mut status = status_of(&self.clock, self.battery, self.net, &[], None);
                status.icon = widgets::BACK_ICON;
                status.title = gh0st_core::i18n::tr(NOTICES_TITLE);
                status.bluetooth = self.bluetooth;
                status.tools = !self.tools.is_empty();
                status.root = !self.rooted.is_empty();
                status.notices = self.notices.len().min(u8::MAX as usize) as u8;
                return find(widgets::status_spots(&self.t, &status))
                    .filter(|s| *s == BarSpot::Slot(0));
            }
            _ => return None,
        };
        let t = self.t;
        let cards = self.cards();
        let dock: Vec<Visual> = cards
            .iter()
            .map(|c| home::visual(&t, &c.icon, &c.name, Size::Tiny))
            .collect();
        let mut status = status_of(&self.clock, self.battery, self.net, &dock, Some(front));
        status.bluetooth = self.bluetooth;
        status.tools = !self.tools.is_empty();
        status.root = !self.rooted.is_empty();
        status.notices = self.notices.len().min(u8::MAX as usize) as u8;
        let folder = self
            .home
            .open_folder()
            .filter(|_| self.home.mode() == Mode::Nav);
        if let (Screen::Home, Some(name)) = (self.screen, folder) {
            status.icon = "folder-open";
            status.title = name;
        }
        find(widgets::status_spots(&t, &status))
    }

    /// A click on the bar, where a key does the same. Over an app, its
    /// icon goes home, as Fn+Tab does, and a back arrow is its Esc. On home and the switcher, the mark
    /// is home, an app's slot brings it up as its card would, and the bell
    /// opens the notifications.
    fn bar_click(&mut self, s: BarSpot, x: i32, y: i32) {
        if self.app_front() {
            if s != BarSpot::Slot(0) {
                return;
            }
            // A back arrow is the app's Esc; its icon goes home.
            let back = self.app_bar_key.as_ref().is_some_and(|k| k.bar.back);
            match self.tasks.front() {
                Some(t) if back => {
                    let pgid = t.pgid;
                    self.tell_pointer(pgid, PointerKind::Back, x, y);
                }
                _ if self.pending.is_none() => self.pending = Some(Pending::Pause),
                _ => {}
            }
            return;
        }
        match s {
            BarSpot::Slot(0) if self.screen == Screen::Notices => {
                self.pointer_tap(code::ESC, rt::now_ms());
            }
            BarSpot::Slot(0) => {
                if self.screen == Screen::Switcher {
                    self.screen = Screen::Home;
                    self.dirty = true;
                }
            }
            BarSpot::Slot(n) => {
                let Some(id) = self.cards().get(n - 1).map(|c| c.id.clone()) else {
                    return;
                };
                if self.tasks.get(&id).is_some_and(|t| t.resumable()) {
                    self.sound(Sound::Open);
                    self.pending = Some(Pending::Resume(id));
                }
            }
            BarSpot::Notices => {
                if !self.notices.is_empty() {
                    self.open_notices(self.screen);
                }
            }
        }
    }

    /// A key a click presses, through the same path the keyboard's take.
    fn pointer_key(&mut self, code: u16, value: i32, now: u64) {
        if let Some(k) = self.kb.event(code, value, now) {
            self.on_key(k, now);
        }
    }

    fn pointer_tap(&mut self, code: u16, now: u64) {
        self.pointer_key(code, 1, now);
        self.pointer_key(code, 0, now);
    }

    /// Sets the output level and keeps it in the stock `volume` key, which
    /// every stock app restores at start.
    fn apply_volume(&mut self, v: u8) {
        let arg = format!("{v}%");
        child::fire(&["wpctl", "set-volume", "@DEFAULT_AUDIO_SINK@", &arg]);
        self.volume = Some(v);
        self.save_config(|c| c.set_int(config::key::VOLUME, v as i64));
        self.sound(Sound::Move);
    }

    fn apply_mute(&mut self, muted: bool) {
        let flag = if muted { "1" } else { "0" };
        child::fire(&["wpctl", "set-mute", "@DEFAULT_AUDIO_SINK@", flag]);
        self.muted = Some(muted);
    }

    fn power_key(&mut self, k: &Key, now: u64) {
        let Some(p) = &mut self.power else {
            return;
        };
        match p.key(k, now) {
            power::Action::None | power::Action::Run => {}
            power::Action::Redraw => self.dirty = true,
            power::Action::Hint(h) => self.toast(h),
            power::Action::Close => {
                self.power = None;
                self.dirty = true;
            }
        }
    }

    fn nav_key(&mut self, k: Key) {
        // Held, Esc opens the power dialog. Esc out of search never starts
        // it: that press was search's. In a folder it is Back, at once.
        if k.is(code::ESC) {
            match k.state {
                State::Press if self.close_folder() => {}
                State::Press => {
                    self.esc_hold.start(k.code, rt::now_ms());
                    self.dirty = true;
                }
                State::Release if self.esc_hold.let_go(k.code) => {
                    self.toast("Hold Esc for power");
                }
                _ => {}
            }
            return;
        }
        if k.is(code::ENTER) {
            match k.state {
                State::Press => self.enter_armed = true,
                // Stock opens on release, so the app never sees the Enter.
                State::Release if self.enter_armed => {
                    self.enter_armed = false;
                    self.open_selected();
                }
                _ => {}
            }
            return;
        }
        if k.state == State::Release {
            return;
        }
        if let Some(n) = k.nav(true) {
            self.move_sel(n);
            return;
        }
        if k.state != State::Press {
            return;
        }
        match k.ch {
            Some('s' | '6') => {
                self.home.start_search();
                self.dirty = true;
            }
            Some('4') if self.close_folder() => {}
            Some('4') => {
                // Opened from home, the switcher starts on Home: what is in front.
                let at = 0;
                self.open_switcher(Back::Home, at);
            }
            Some('8') => self.open_menu(0),
            Some('p') => self.toggle_pin(),
            Some('o') if self.home.selected().is_some_and(|e| !e.is_folder) => {
                self.open_menu(MenuAct::Folder.row());
                self.open_folder_card();
            }
            Some('l') => self.step_layout(1),
            // The keys over the chips are theirs; the rest open tiles.
            Some(d @ '1'..='3') if self.home.select_on_screen(d as usize - '1' as usize) => {
                self.open_selected();
            }
            _ => {}
        }
    }

    /// Home's menu rows, in their selection order.
    fn menu_rows(&self) -> Vec<MenuLine> {
        use gh0st_core::i18n::{tr, tr_arg};

        let Some(menu) = &self.home_menu else {
            return Vec::new();
        };
        let target = menu.target.as_ref();
        let pin = match target {
            Some(t) if self.pins.contains(&t.pin) => tr_arg("Unpin {name}", "{name}", &t.name),
            Some(t) => tr_arg("Pin {name}", "{name}", &t.name),
            None => tr("Pin").into(),
        };
        let app = target.and_then(|t| t.app.as_deref());
        menu.actions()
            .iter()
            .map(|&act| {
                let (label, value, keys) = match act {
                    MenuAct::Pin => (pin.clone(), String::new(), "p"),
                    MenuAct::Folder => (
                        tr("Folder").into(),
                        match app.map(|f| apps::folder(&self.config, f)) {
                            Some(f) if !f.is_empty() => f,
                            _ => tr("None").into(),
                        },
                        "o",
                    ),
                    MenuAct::Layout => (
                        tr("Layout").into(),
                        tr(self.home.layout().label()).into(),
                        "l",
                    ),
                    MenuAct::Sort => (tr("Sort").into(), tr(self.home.sort().label()).into(), ""),
                    MenuAct::Find => (tr("Find").into(), String::new(), "s"),
                    MenuAct::Notices => (
                        tr("Notifications").into(),
                        match self.notices.len() {
                            0 => String::new(),
                            n => n.to_string(),
                        },
                        "",
                    ),
                    MenuAct::Lock => (tr("Lock").into(), String::new(), "Tab"),
                    MenuAct::Power => (tr("Power").into(), String::new(), "Esc"),
                };
                let dim = match act {
                    MenuAct::Pin => target.is_none(),
                    MenuAct::Folder => app.is_none(),
                    _ => false,
                };
                MenuLine {
                    act,
                    label,
                    value,
                    keys,
                    dim,
                }
            })
            .collect()
    }

    fn menu_card(&self) -> bool {
        self.home_menu.as_ref().is_some_and(|m| m.card.is_some())
    }

    fn menu_key(&mut self, k: Key) {
        if self.menu_card() {
            self.folder_card_key(&k);
            return;
        }
        if k.state != State::Press && k.state != State::Repeat {
            return;
        }
        let Some(menu) = &self.home_menu else {
            return;
        };
        let sel = menu.sel;
        let n = menu.actions().len();
        let here = menu.actions()[sel];
        let t = self.t;
        let mut go = |to: usize| {
            if let Some(m) = self.home_menu.as_mut() {
                m.select(to, &t);
            }
        };
        let act = match k.nav(true) {
            Some(keys::Nav::Up) => {
                go((sel + n - 1) % n);
                None
            }
            Some(keys::Nav::Down) => {
                go((sel + 1) % n);
                None
            }
            Some(keys::Nav::Left) if here == MenuAct::Layout => {
                self.step_layout(-1);
                None
            }
            Some(keys::Nav::Right) if here == MenuAct::Layout => Some(MenuAct::Layout),
            Some(keys::Nav::Left) if here == MenuAct::Sort => {
                self.step_sort(-1);
                None
            }
            Some(keys::Nav::Right) if here == MenuAct::Sort => Some(MenuAct::Sort),
            Some(keys::Nav::Left) if here == MenuAct::Folder => {
                self.step_folder(-1);
                None
            }
            Some(keys::Nav::Right) if here == MenuAct::Folder => {
                self.step_folder(1);
                None
            }
            Some(_) => None,
            None if k.state == State::Repeat => None,
            None if k.is(code::ESC) || k.ch == Some('8') => {
                self.home_menu = None;
                None
            }
            None if k.is(code::ENTER) => Some(here),
            None if k.is(code::TAB) => Some(MenuAct::Lock),
            None => match k.ch {
                Some('p') => Some(MenuAct::Pin),
                Some('o') => Some(MenuAct::Folder),
                Some('l') => Some(MenuAct::Layout),
                Some('s') => Some(MenuAct::Find),
                _ => None,
            },
        };
        self.dirty = true;
        let Some(act) = act else {
            return;
        };
        // A setting changes in place, the folder's name on a card over the
        // menu; an action closes the menu first.
        let target = self.home_menu.as_ref().and_then(|m| m.target.clone());
        if act != MenuAct::Layout && act != MenuAct::Folder && act != MenuAct::Sort {
            self.home_menu = None;
        }
        match act {
            MenuAct::Pin => {
                if let Some(t) = target {
                    self.toggle_pin_of(&t.pin, &t.name);
                }
            }
            MenuAct::Folder => {
                let t = self.t;
                if let Some(m) = self.home_menu.as_mut() {
                    m.select(MenuAct::Folder.row(), &t);
                }
                self.open_folder_card();
            }
            MenuAct::Layout => self.step_layout(1),
            MenuAct::Sort => self.step_sort(1),
            MenuAct::Find => self.home.start_search(),
            MenuAct::Notices => self.open_notices(Screen::Home),
            MenuAct::Lock => self.lock_now(rt::now_ms()),
            MenuAct::Power => self.power = Some(Power::default()),
        }
    }

    /// The menu's app, if it is one: its desktop file and name.
    fn menu_app(&self) -> Option<(String, String)> {
        let t = self.home_menu.as_ref()?.target.as_ref()?;
        Some((t.app.clone()?, t.name.clone()))
    }

    /// The card that names the menu's app's folder, over the menu.
    fn open_folder_card(&mut self) {
        let Some((file, name)) = self.menu_app() else {
            return;
        };
        let now = apps::folder(&self.config, &file);
        if let Some(m) = self.home_menu.as_mut() {
            m.card = Some(FolderCard::new(&file, &name, &now));
        }
        self.dirty = true;
    }

    fn folder_card_key(&mut self, k: &Key) {
        let Some(card) = self.home_menu.as_mut().and_then(|m| m.card.as_mut()) else {
            return;
        };
        match card.key(k) {
            folder_card::Action::None => {}
            folder_card::Action::Redraw => self.dirty = true,
            // Back to the menu, on the Folder row.
            folder_card::Action::Cancel => {
                if let Some(m) = self.home_menu.as_mut() {
                    m.card = None;
                }
                self.dirty = true;
            }
            folder_card::Action::Save(name) => {
                let file = card.file.clone();
                self.home_menu = None;
                self.set_folder(&file, &name);
            }
        }
    }

    /// The menu's app into the next folder on home (`d` 1) or the one
    /// before, None among them.
    fn step_folder(&mut self, d: i32) {
        let Some((file, _)) = self.menu_app() else {
            return;
        };
        let mut options = vec![String::new()];
        options.extend(
            self.home_menu
                .iter()
                .flat_map(|m| m.folders.iter().cloned()),
        );
        if options.len() == 1 && apps::folder(&self.config, &file).is_empty() {
            self.toast("No folders yet: Enter names one");
            return;
        }
        let now = apps::folder(&self.config, &file);
        let at = options.iter().position(|f| *f == now).unwrap_or(0);
        let to = (at as i32 + d).rem_euclid(options.len() as i32) as usize;
        let name = options[to].clone();
        self.set_folder(&file, &name);
    }

    /// Puts app `file` in home folder `name`, or in none when empty, as
    /// Settings > Apps > Folder does, and selects it where it went.
    fn set_folder(&mut self, file: &str, name: &str) {
        let key = apps::folder_key(file);
        let name = name.trim();
        self.save_config(|c| {
            if name.is_empty() {
                c.remove(&key);
            } else {
                c.set_str(&key, name);
            }
        });
        self.rescan();
        self.home.select_app(file);
        if name.is_empty() {
            self.toast("On home, in no folder");
        } else {
            self.toast(gh0st_core::i18n::tr_arg(
                "In {name} on home",
                "{name}",
                name,
            ));
        }
        self.dirty = true;
    }

    /// The next layout (`d` 1) or the one before: Grid, List, Row.
    fn step_layout(&mut self, d: i32) {
        let l = self.home.layout().step(d);
        self.save_config(|c| c.set_str(config::key::HOME_LAYOUT, l.config_name()));
        self.home.set_layout(l);
        self.dirty = true;
    }

    /// The next sort (`d` 1) or the one before: Default, Name, Installed.
    fn step_sort(&mut self, d: i32) {
        let sort = self.home.sort().step(d);
        self.save_config(|c| c.set_str(config::key::HOME_SORT, sort.config_name()));
        self.home.set_sort(sort);
        self.dirty = true;
    }

    fn search_key(&mut self, k: Key) {
        if k.is(code::ENTER) {
            match k.state {
                State::Press => self.enter_armed = true,
                State::Release if self.enter_armed => {
                    self.enter_armed = false;
                    self.open_selected();
                }
                _ => {}
            }
            return;
        }
        if k.state == State::Release {
            return;
        }
        // Left and Right move the caret; Up and Down walk the results.
        if let Some(d @ (keys::Nav::Up | keys::Nav::Down)) = k.nav(false) {
            let from = self.home.index();
            self.home
                .walk(if d == keys::Nav::Up { -1 } else { 1 }, rt::now_ms());
            if self.home.index() != from {
                self.sound(Sound::Move);
            }
            self.dirty = true;
            return;
        }
        if k.is(code::ESC) {
            if k.state == State::Press {
                self.home.cancel_search();
                self.dirty = true;
            }
            return;
        }
        if self.home.search_key(&k) != Outcome::Ignored {
            self.dirty = true;
        }
    }

    fn move_sel(&mut self, n: keys::Nav) {
        let (dx, dy) = match n {
            keys::Nav::Up => (0, -1),
            keys::Nav::Down => (0, 1),
            keys::Nav::Left => (-1, 0),
            keys::Nav::Right => (1, 0),
        };
        let from = self.home.index();
        self.home.move_by(dx, dy, rt::now_ms());
        if self.home.index() != from {
            self.sound(Sound::Move);
        }
        self.dirty = true;
    }

    /// Pins the selected app or folder, or unpins it.
    fn toggle_pin(&mut self) {
        if let Some((key, name)) = self
            .home
            .selected()
            .map(|e| (home::pin_key(e), e.name.clone()))
        {
            self.toggle_pin_of(&key, &name);
        }
    }

    /// Pins the app or folder with pin key `key`, or unpins it.
    fn toggle_pin_of(&mut self, key: &str, name: &str) {
        match apps::toggle_pin(key) {
            Ok((pins, on)) => {
                self.pins = pins;
                self.toast(gh0st_core::i18n::tr_arg(
                    if on {
                        "Pinned {name}"
                    } else {
                        "Unpinned {name}"
                    },
                    "{name}",
                    name,
                ));
            }
            Err(e) => self.toast(gh0st_core::i18n::tr_arg(
                "Couldn't save the pins: {e}",
                "{e}",
                gh0st_core::i18n::diagnostic(&e.to_string()),
            )),
        }
        self.rescan();
    }

    /// Back from an open folder to its tile. False on home itself.
    fn close_folder(&mut self) -> bool {
        let closed = self.home.leave_folder(rt::now_ms());
        if closed {
            self.sound(Sound::Move);
            self.dirty = true;
        }
        closed
    }

    fn open_selected(&mut self) {
        if self.home.enter_folder(rt::now_ms()) {
            self.sound(Sound::Open);
            self.dirty = true;
            return;
        }
        let Some(id) = self.home.selected().map(|e| e.id.clone()) else {
            return;
        };
        let Some(app) = self.apps.iter().find(|a| a.file == id).cloned() else {
            return;
        };
        if self.home.mode() == Mode::Search {
            self.home.cancel_search();
        }
        match self.tasks.get(&id).map(|t| t.state) {
            Some(tasks::State::Closing { .. }) => {
                self.sound(Sound::Error);
                self.toast(gh0st_core::i18n::tr_arg(
                    "{name} is closing",
                    "{name}",
                    app.display_name(),
                ))
            }
            Some(_) => {
                self.sound(Sound::Open);
                self.pending = Some(Pending::Resume(id));
            }
            None => {
                self.sound(Sound::Open);
                // Started from home, it has no opener to go back to.
                self.return_to.retain(|(opened, _)| *opened != id);
                self.launch(&app, &[]);
            }
        }
    }

    /// Starts `app` in front. The shell lets go of the panel and keyboard
    /// until the app is paused or gone.
    fn launch(&mut self, app: &App, files: &[PathBuf]) {
        // Built on an SDK newer than this shell: it would expect a link
        // this shell can't speak.
        let Some(speaks) = link::for_sdk(app.entry.sdk) else {
            eprintln!(
                "gh0st shell: {} needs SDK v{}, this shell knows up to v{}",
                app.entry.name,
                app.entry.sdk.unwrap_or_default(),
                link::SDK
            );
            self.sound(Sound::Error);
            self.toast(gh0st_core::i18n::tr_arg(
                "{name} needs a newer Gh0st OS",
                "{name}",
                app.display_name(),
            ));
            return;
        };
        self.power = None;
        self.esc_hold.cancel();
        self.tab_down = None;
        let argv = child::argv(app, &self.terminal, files);
        let stem = app.id().to_string();
        // Read now, not from the copy the shell keeps: a grant changed by
        // hand or by another program counts from this launch.
        let fresh = Config::load(&config::default_path());
        let mut iso = apps::isolation(&fresh, app, apps::taken_out(app));
        // What it declares and the user hasn't answered: ask, and open it
        // after. Outside a sandbox there is nothing to give.
        let once = self.grant_once.take_if(|f| *f == app.file).is_some();
        if iso.sandbox && !once && !apps::to_ask(&fresh, app).is_empty() {
            let origin = Origin::Launch(app.file.clone());
            if !self.prompts.has(&origin) {
                self.asking_launch = Some((app.clone(), files.to_vec()));
                self.prompts.push(Ask {
                    origin,
                    kind: Kind::Approve {
                        app: app.display_name().to_string(),
                        what: "read every key typed while it runs, in any app".into(),
                    },
                });
                self.light_for_question();
            }
            return;
        }
        iso.grants.keyboard |= once;
        let sandboxed = self.on_device && iso.sandbox;
        let mut keyboard = None;
        let mut text_input = None;
        let mut terminal_pinyin = false;
        let argv = if sandboxed {
            let user = notify::user_dir();
            let own = sandbox::notice_dir(&user, &stem);
            let _ = std::fs::create_dir_all(&own);
            self.watch_notices(&own);
            let home = std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_default();
            let runtime = std::env::var_os("XDG_RUNTIME_DIR")
                .map(PathBuf::from)
                .unwrap_or_default();
            let host = sandbox::Host::read(&home, &runtime);
            let shell_input = !iso.grants.keyboard
                && host.bridges.is_empty()
                && gh0st_core::pinyin::shell_input_enabled(&fresh, &app.file);
            let pinyin_enabled =
                gh0st_core::input_methods::InputMethod::ChinesePinyin.enabled(&fresh);
            terminal_pinyin = shell_input
                && pinyin_enabled
                && !app.ours
                && app.entry.terminal
                && self.terminal == child::DEFAULT_TERMINAL;
            let store_engine = runtime.join(gh0st_core::pinyin::STORE_ENGINE_HOST);
            let store_mount = (shell_input
                && !app.ours
                && pinyin_enabled
                && store_engine.join("engine.sock").exists())
            .then(|| {
                (
                    store_engine,
                    runtime.join(gh0st_core::pinyin::STORE_ENGINE_CLIENT),
                )
            });
            let argv = if shell_input
                && pinyin_enabled
                && let Some(command) = gh0st_core::pinyin::lvgl_stock_command(app)
            {
                command
            } else {
                argv
            };
            if shell_input && !app.ours {
                text_input = Some(tasks::TextInput::default());
            }
            // Its own keyboard, the only input device it sees: no app in a
            // sandbox reads or types into another's keys. Fail closed, as
            // for the sandbox: without one it would see the device's.
            // Granted the device's, it sees /dev/input as it is.
            let input = if iso.grants.keyboard {
                None
            } else {
                match app_keyboard() {
                    Ok((kb, node)) => {
                        keyboard = Some(kb);
                        Some(gh0st_core::uinput::sandbox_input(&node))
                    }
                    Err(e) => {
                        eprintln!("gh0st shell: app keyboard: {e}");
                        self.sound(Sound::Error);
                        self.toast(gh0st_core::i18n::tr_arg(
                            "Couldn't open {name}: no keyboard",
                            "{name}",
                            app.display_name(),
                        ));
                        return;
                    }
                }
            };
            let mut extra = match &input {
                Some(input) => sandbox::Extra {
                    empty: &input.empty,
                    dirs: &input.dirs,
                    devices: &input.devices,
                    symlinks: &input.symlinks,
                    ..sandbox::Extra::default()
                },
                None => sandbox::Extra::default(),
            };
            extra.ro_aliases = store_mount.as_slice();
            // Fail closed: an app the user expects isolated never starts
            // outside its sandbox.
            match sandbox::argv_with(&host, iso.grants, &stem, &user, &argv, &extra)
                .filter(|_| Path::new(sandbox::BWRAP).exists())
            {
                Some(a) => a,
                None => {
                    self.sound(Sound::Error);
                    self.toast(gh0st_core::i18n::tr_arg(
                        "Couldn't open {app}: no sandbox",
                        "{app}",
                        app.display_name(),
                    ));
                    return;
                }
            }
        } else {
            let mut argv = argv;
            if !app.ours {
                root::own_sudo(&mut argv);
            }
            argv
        };
        let cgroup = self.cgroups.as_ref().and_then(|c| c.make(&stem));
        // Pulse reports the pid inside a sandbox; `gh0st audio` finds the
        // app's streams by this instead.
        let mut env = vec![("PULSE_PROP", format!("gh0st.app={stem}"))];
        if terminal_pinyin {
            env.push((gh0st_core::pinyin::TERMINAL_PINYIN, "1".into()));
        }
        // Outside a sandbox an input method's bridge comes as inside one:
        // only to an app granted it.
        if !sandboxed && iso.grants.input {
            let home = std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_default();
            let b = sandbox::bridges(&home);
            if !b.is_empty() {
                env.push(("LD_PRELOAD", sandbox::preload(&b)));
            }
        }
        // Outside a sandbox, our sudo comes first on its PATH, blocked or
        // not: the helper refuses a blocked app, where the real sudo might
        // not ask at all.
        if !sandboxed && !app.ours {
            let path = std::env::var("PATH").unwrap_or_else(|_| root::SECURE_PATH.into());
            env.push(("PATH", format!("{}:{path}", root::SHIM_DIR)));
        }
        let extra = child::Extra {
            cgroup: cgroup.as_deref(),
            env,
            keep_fd: None,
            parent_death: None,
        };
        let fb_path = self.display.device();
        let kb_path = self.input.path();
        let dev = Devices {
            fb: &fb_path,
            keyboard: &kb_path,
            keymap: keys::SYM_MAP_PATH,
        };
        let pause = app.entry.terminal && app.entry.sysplause;
        // An app with a keyboard of its own never sees the device's: the
        // shell keeps it. Any other may read it until its `hello` says it
        // takes keys from the shell.
        self.input.grab(keyboard.is_some());
        self.display.suspend();
        let (link, app_end) = match Link::pair() {
            Ok((l, a)) => (Some(l), Some(a)),
            Err(_) => (None, None),
        };
        let spawned = child::spawn_with(
            &argv,
            &dev,
            pause,
            app_end.as_ref().map(|f| f.as_raw_fd()),
            &extra,
        );
        // The app holds its own copy now.
        drop(app_end);
        if let Some(l) = &link {
            let m = self.hello(speaks, text_input.is_some());
            l.send(&m.iter().map(String::as_str).collect::<Vec<_>>());
        }
        let pgid = match spawned {
            Ok(p) => p,
            Err(e) => {
                self.display.resume();
                self.full_flush = true;
                self.sync_grab();
                self.toast(gh0st_core::i18n::tr_args(
                    "Couldn't open {app}: {error}",
                    &[("{app}", app.display_name()), ("{error}", &e.to_string())],
                ));
                return;
            }
        };
        let now = rt::now_ms();
        if self.debug {
            eprintln!(
                "gh0st shell: started {} (pgid {pgid}) at {}",
                app.entry.name,
                now - self.t0
            );
        }
        let icon = self.entry_for(app).icon;
        self.tasks.add(Task {
            id: app.file.clone(),
            name: app.display_name().to_string(),
            icon,
            pgid,
            cgroup: cgroup.clone(),
            state: tasks::State::Front,
            leader_done: false,
            pixels: None,
            used: now,
            mem_kb: None,
            link,
            linked: false,
            link_v: 0,
            sdk: app.entry.sdk,
            background: app.entry.background,
            quiet: false,
            told_pause: false,
            awake: false,
            inhibited: false,
            keeps_on: false,
            sound_parked: false,
            sandboxed,
            started: now,
            ours: app.ours,
            in_use: false,
            bar: None,
            takes_mouse: false,
            takes_media_keys: false,
            takes_keys: false,
            text_input,
            keyboard,
        });
        self.esc = EscHold::default();
        self.toast = None;
    }

    /// The app in front asked to step back (`leave`): it is parked as Fn+Tab
    /// parks it, running on behind if it may, and the app that opened it
    /// comes back, or home.
    fn leave_front(&mut self, now: u64) {
        let Some(id) = self.tasks.front().map(|t| t.id.clone()) else {
            return;
        };
        let opener = self
            .return_to
            .iter()
            .rposition(|(opened, _)| *opened == id)
            .map(|i| self.return_to.remove(i).1);
        match self.park_front(now) {
            Ok(_) => {
                self.take_screen();
                match opener.filter(|o| self.tasks.get(o).is_some_and(|t| t.resumable())) {
                    Some(o) => self.resume(&o, now),
                    None => {
                        self.screen = Screen::Home;
                        self.dirty = true;
                    }
                }
            }
            Err(Some(name)) => self.toast(gh0st_core::i18n::tr_arg(
                "{name} can't be paused",
                "{name}",
                &name,
            )),
            Err(None) => {}
        }
    }

    /// Fn+Tab over an app: pause it, keep its frame, open the switcher.
    fn pause_front(&mut self, now: u64) {
        match self.park_front(now) {
            Ok(id) => {
                self.take_screen();
                let at = self.card_of(&id);
                self.open_switcher(Back::App(id), at);
            }
            Err(Some(name)) => self.toast(gh0st_core::i18n::tr_arg(
                "{name} can't be paused",
                "{name}",
                &name,
            )),
            Err(None) => {}
        }
    }

    /// Takes the app in front off the panel. A linked app is told to pause;
    /// one that may not run behind is then stopped, its last frame kept. The
    /// caller takes the screen. Err with the app's name when it can't be
    /// stopped.
    fn park_front(&mut self, now: u64) -> Result<String, Option<String>> {
        let pgid = self.tasks.front().map(|t| t.pgid);
        let parked = self.stop_front(now);
        // What it said while pausing, such as `awake 0`, waited behind
        // `paused` and no longer polls readable.
        if let Some(pgid) = pgid {
            self.read_link(pgid);
        }
        parked
    }

    fn stop_front(&mut self, now: u64) -> Result<String, Option<String>> {
        self.reset_app_pinyin();
        self.strip = None;
        if let Some(b) = self.banner.take() {
            self.spare = Some(b.hide(self.display.as_mut()));
        }
        if let Some(p) = self.popup.take() {
            self.spare = Some(p.hide(self.display.as_mut()));
        }
        if let Some(b) = self.app_bar.take() {
            self.spare = Some(b.hide(self.display.as_mut()));
        }
        self.app_bar_key = None;
        // The app's last frame keeps its bar, as it showed.
        let device = self.bar_key(link::Bar::default());
        let t_theme = self.t;
        let mut frame = self.canvas_for_overlay();
        let held = self.held.clone();
        let Some(t) = self.tasks.front_mut() else {
            self.spare = Some(frame);
            return Err(None);
        };
        // Its own keyboard lets go of what is held, as the device's would
        // for a reader that stopped: no key stays down behind.
        if t.keyboard.is_some() {
            for &c in &held {
                t.type_key(c, 0);
            }
        }
        // An app that declares it but never joined the link can't be told
        // to pause, so it runs behind only if the user said so.
        let background = apps::runs_behind(&self.config, &t.id, t.background && t.linked);
        if background {
            // An app on the link stops drawing and reading keys when told;
            // one that doesn't answer is guarded as before.
            t.ask_pause(STOP_WAIT_MS);
            if t.quiet {
                t.pixels = None;
                self.spare = Some(frame);
            } else {
                self.display.read_into(&mut frame);
                paint_task_bar(&mut frame, &t_theme, t, &device);
                t.pixels = Some(frame);
            }
            t.state = tasks::State::Background;
            t.used = now;
            return Ok(t.id.clone());
        }
        // A linked app hears the pause first, so it can let go of what a
        // stop would freeze: a camera streaming, a recording half written.
        t.ask_pause(STOP_WAIT_MS);
        let sent = child::stop(t.pgid);
        if !t.leader_done && child::wait_stopped(t.pgid, STOP_WAIT_MS) == Stopped::Exited {
            t.leader_done = true;
        }
        // A member that never stops (a setuid program it runs, one stuck in
        // the kernel) would keep drawing over the shell.
        if !sent || !child::group_stopped(t.pgid, STOP_WAIT_MS) {
            child::cont(t.pgid);
            t.tell_resume();
            let name = t.name.clone();
            self.spare = Some(frame);
            return Err(Some(name));
        }
        // What it started outside its group (`setsid`) stops too.
        if let Some(cg) = &t.cgroup
            && !(child::freeze(cg, true) && child::frozen(cg, STOP_WAIT_MS))
        {
            eprintln!("gh0st shell: {}: not frozen, stopped only", t.name);
        }
        self.display.read_into(&mut frame);
        paint_task_bar(&mut frame, &t_theme, t, &device);
        t.pixels = Some(frame);
        t.state = tasks::State::Paused;
        t.used = now;
        // A stopped app's open stream keeps the codec running.
        let stem = t.id.strip_suffix(".desktop").unwrap_or(&t.id);
        audio_of(self.audio_exe.as_deref(), "park", Some(t.pgid), Some(stem));
        t.sound_parked = true;
        if self.debug {
            eprintln!("gh0st shell: paused {} at {}", t.name, now - self.t0);
        }
        Ok(t.id.clone())
    }

    /// Brings a paused app back: its last frame on the panel, the keyboard
    /// released with nothing stale queued, then SIGCONT.
    fn resume(&mut self, id: &str, now: u64) {
        let Some(t) = self.tasks.get_mut(id) else {
            return;
        };
        if !matches!(t.state, tasks::State::Paused | tasks::State::Background) {
            return;
        }
        self.tab_hold.reset();
        if let Some(px) = t.pixels.take() {
            self.display.flush_all(&px);
            self.spare = Some(px);
        }
        self.display.suspend();
        t.state = tasks::State::Front;
        t.used = now;
        // Back from the lock or the dark: the lock is over. Left Locked, the
        // screen would hold every question the app asks.
        if self.screen == Screen::Locked {
            self.screen = Screen::Home;
        }
        t.mem_kb = None;
        t.keeps_on = false;
        let pgid = t.pgid;
        let typed = t.typed_into();
        if std::mem::take(&mut t.sound_parked) {
            audio(self.audio_exe.as_deref(), "unpark", Some(pgid));
        }
        t.thaw();
        t.tell_resume();
        if self.debug {
            eprintln!("gh0st shell: resumed {} at {}", t.name, now - self.t0);
        }
        if typed {
            self.input.grab(true);
        } else {
            self.input.grab(false);
            self.input.flush_readers();
        }
        child::cont(pgid);
        self.esc = EscHold::default();
        self.esc_down = false;
        self.mouse_held = 0;
        self.toast = None;
    }

    /// Takes the panel back from an app that paused or exited.
    fn take_screen(&mut self) {
        self.display.resume();
        self.switcher.cancel_hold();
        self.kb.reset();
        self.enter_armed = false;
        self.esc_armed = false;
        self.switch_armed = false;
        self.tab_os = false;
        self.esc = EscHold::default();
        self.mouse_held = 0;
        // A Tab let go over an app never reached home's hold: left set, it
        // would lock as soon as the shell is in front.
        self.tab_down = None;
        self.tab_hold.reset();
        // An app that grabbed the keyboard hid the releases from us; a key
        // left in `held` would keep the screen on and stall every Pending.
        if let Some(down) = self.input.pressed() {
            self.held.retain(|c| down.contains(c));
            self.esc_down = down.contains(&code::ESC);
        }
        self.last_input = rt::now_ms();
        self.full_flush = true;
        // Settings and stock apps may have changed config.json and the pins,
        // and the app may have installed or removed apps (the Store does).
        self.reload_config();
        // Settings may have turned mounting on insert back on.
        self.scan_drives();
        // And the volume and mute, which system sounds follow.
        if !self.sim {
            self.start_job(
                JobKind::Volume,
                &["wpctl", "get-volume", "@DEFAULT_AUDIO_SINK@"],
            );
        }
        self.pins = apps::load_pins();
        self.refresh_status();
        self.rescan();
        self.reload_notices(false);
        let cards = self.cards();
        self.switcher.set_apps(cards);
        self.sync_grab();
        self.dirty = true;
    }

    /// The keyboard is the shell's alone while it is in front and some app
    /// is paused, so a paused app queues none of the shell's keys, and while
    /// locked or dark, so no app behind reads the password. Over an app the
    /// shell types into, it is the shell's too: no other program reads what
    /// is typed there (`docs/isolation.md`). Only an app that reads the
    /// device's keyboard itself, a stock app outside a sandbox, has it.
    fn sync_grab(&mut self) {
        let want = if self.app_front() {
            self.tasks.front().is_some_and(|t| t.typed_into())
        } else {
            self.tasks.any_paused()
                || matches!(self.screen, Screen::Locked | Screen::Off | Screen::Prompt)
        };
        if !self.input.grab(want) && want && self.screen == Screen::Prompt {
            // Another program holds the keyboard: it would read the password.
            self.refuse_prompts("The keyboard is taken: can't ask");
        }
    }

    fn open_switcher(&mut self, back: Back, at: usize) {
        self.back = back;
        self.switcher.cancel_hold();
        let cards = self.cards();
        self.switcher.set_apps(cards);
        self.switcher.select(at);
        self.screen = Screen::Switcher;
        self.dirty = true;
        self.sampler.reset();
        self.switcher.clear_usage();
        // The first frame shows what costs nothing to know: memory of the
        // system and of apps already read. The walk waits for the frame:
        // the loop draws before it polls.
        if let Some(system) = usage::memory() {
            let usage = self.tasks.usage(|_| None);
            self.switcher.set_usage(&usage, system);
        }
        self.stats_at = Some(rt::now_ms());
    }

    /// Reads the switcher's figures. Only the trees of apps that need a
    /// read are walked: those running behind, and paused ones not yet read.
    fn sample_usage(&mut self, now: u64) {
        let read: Vec<(String, i32)> = self
            .tasks
            .iter()
            .filter(|t| match t.state {
                tasks::State::Background => true,
                tasks::State::Paused => t.mem_kb.is_none(),
                _ => false,
            })
            .map(|t| (t.id.clone(), t.pgid))
            .collect();
        let groups: Vec<i32> = read.iter().map(|r| r.1).collect();
        let Some(sample) = self.sampler.sample(now, &groups) else {
            self.stats_at = None;
            return;
        };
        for ((id, _), u) in read.iter().zip(&sample.apps) {
            if let Some(t) = self.tasks.get_mut(id) {
                t.mem_kb = Some(u.mem_kb);
            }
        }
        let usage = self.tasks.usage(|id| {
            let i = read.iter().position(|r| r.0 == id)?;
            sample.apps[i].cpu
        });
        if self.switcher.set_usage(&usage, sample.system) {
            self.dirty = true;
        }
        let wait = match sample.system.cpu {
            Some(_) => STATS_MS,
            None => STATS_FIRST_MS,
        };
        self.stats_at = Some(now + wait);
    }

    /// The dock and the switcher: open apps, in the order they opened.
    fn cards(&self) -> Vec<Card> {
        let mut cards = self.tasks.cards();
        for c in &mut cards {
            let stem = c.id.strip_suffix(".desktop").unwrap_or(&c.id);
            if let Some(r) = self.tools.iter().find(|r| r.app == stem) {
                c.name = format!("{} \u{b7} {}", c.name, r.tool);
            } else if self.rooted.iter().any(|r| r.app == stem) {
                c.name = gh0st_core::i18n::tr_arg("{name} · root", "{name}", &c.name);
            }
        }
        cards
    }

    /// The card of app `id`, so the switcher opens on the app it was opened
    /// over. 0 is Home.
    fn card_of(&self, id: &str) -> usize {
        self.cards()
            .iter()
            .position(|c| c.id == id)
            .map_or(0, |i| i + 1)
    }

    /// Esc on the switcher, or Fn+Tab again: back to where it was opened.
    fn switcher_back(&mut self) {
        self.switcher.cancel_hold();
        match self.back.clone() {
            Back::App(id) if self.tasks.get(&id).is_some_and(|t| t.resumable()) => {
                self.pending = Some(Pending::Resume(id));
            }
            _ => {
                self.screen = Screen::Home;
                self.dirty = true;
            }
        }
    }

    /// The hold on 4 fills, and at its end closes every app. Only if its
    /// key is still down: a release lost on the way must not close them.
    fn close_all_tick(&mut self, now: u64) {
        match self.switcher.hold_tick(now) {
            HoldTick::Idle => {}
            HoldTick::Fill => self.dirty = true,
            HoldTick::Done(key) => {
                self.dirty = true;
                if !self.held.contains(&key) || self.app_front() {
                    return;
                }
                self.tasks.close_all(now);
                let cards = self.cards();
                self.switcher.set_apps(cards);
            }
        }
    }

    fn switcher_key(&mut self, k: Key, now: u64) {
        // The held key up early closes nothing; so does any other key.
        if k.state == State::Release && self.switcher.let_go(k.code) {
            self.toast("Hold to close all");
            return;
        }
        if k.state == State::Press && self.switcher.holding() {
            self.switcher.cancel_hold();
            self.dirty = true;
        }
        let armed = |flag: &mut bool| match k.state {
            State::Press => {
                *flag = true;
                false
            }
            State::Release if *flag => {
                *flag = false;
                true
            }
            _ => false,
        };
        if k.is(code::ENTER) {
            if armed(&mut self.enter_armed) {
                match self.switcher.selected_app().map(|c| c.id.clone()) {
                    None => {
                        self.screen = Screen::Home;
                        self.dirty = true;
                    }
                    Some(id) => {
                        if self.tasks.get(&id).is_some_and(|t| t.resumable()) {
                            self.sound(Sound::Open);
                            self.pending = Some(Pending::Resume(id));
                        }
                    }
                }
            }
            return;
        }
        if k.is(code::ESC) {
            if armed(&mut self.esc_armed) {
                self.switcher_back();
            }
            return;
        }
        if k.state == State::Release {
            return;
        }
        let from = self.switcher.selected();
        match k.nav(true) {
            Some(keys::Nav::Left | keys::Nav::Right) => {
                let dx = if k.nav(true) == Some(keys::Nav::Left) {
                    -1
                } else {
                    1
                };
                self.switcher.move_by(dx, now);
                if self.switcher.selected() != from {
                    self.sound(Sound::Move);
                }
            }
            _ if (k.is(code::BACKSPACE) || k.ch == Some('8')) && k.state == State::Press => {
                // Del or 8 on an app closes it; on Home, Del held closes
                // every app, as 4 does.
                match self.switcher.selected_app().map(|c| c.id.clone()) {
                    Some(id) => {
                        self.sound(Sound::Close);
                        self.tasks.close(&id, now);
                        let cards = self.cards();
                        self.switcher.set_apps(cards);
                    }
                    None if k.is(code::BACKSPACE) => self.switcher.hold_all(k.code, now),
                    None => {}
                }
            }
            _ if k.ch == Some('4') && k.state == State::Press => {
                self.switcher.hold_all(k.code, now);
            }
            _ if k.ch == Some('6') && k.state == State::Press => self.lock_now(now),
            _ if k.ch == Some('5') && k.state == State::Press && !self.notices.is_empty() => {
                self.open_notices(Screen::Switcher);
            }
            _ => return,
        }
        self.dirty = true;
    }

    fn draw(&mut self) {
        if let Some(restart) = self.bye {
            self.draw_bye(restart);
            self.dirty = false;
            return;
        }
        // A menu or a question belongs to the screen it was opened on.
        if self.screen != Screen::Home {
            self.home_menu = None;
            self.power = None;
            self.esc_hold.cancel();
        }
        if self.screen != Screen::Switcher {
            self.switcher.cancel_hold();
        }
        if self.full_flush {
            // Back from an app, the dark or the lock: a long name slides
            // again.
            self.home.reset_marquee();
        }
        let start = Instant::now();
        let t = self.t;
        let now = rt::now_ms();
        // The lock's last frame is home's first still one: it may slide.
        let sliding = self.lock_slide.as_ref().is_some_and(|s| !s.anim.done(now));
        let card = self.low.warning() != Warning::None;
        self.home
            .set_covered(self.home_menu.is_some() || sliding || card);
        let clock = self.clock.clone();
        let cards = self.cards();
        let dock: Vec<Visual> = cards
            .iter()
            .map(|c| home::visual(&t, &c.icon, &c.name, Size::Tiny))
            .collect();
        let front = match self.screen {
            Screen::Switcher => Some(self.switcher.selected()),
            _ => Some(0),
        };
        let previewing = match self.prompts.current().map(|a| &a.origin) {
            Some(Origin::Portal(id, _)) => self
                .preview
                .iter()
                .find(|(i, _)| i == id)
                .map(|(_, b)| b.home.clone()),
            _ => None,
        };
        let ground = self.wall.as_ref().and_then(|w| match self.screen {
            Screen::Prompt if previewing.is_some() => previewing,
            Screen::Locked | Screen::Prompt => Some(w.lock.clone()),
            Screen::Home | Screen::Switcher | Screen::Notices => Some(w.home.clone()),
            _ => None,
        });
        self.canvas.set_backdrop(ground);
        let mut status = status_of(&clock, self.battery, self.net, &dock, front);
        status.bluetooth = self.bluetooth;
        status.tools = !self.tools.is_empty();
        status.root = !self.rooted.is_empty();
        status.notices = self.notices.len().min(u8::MAX as usize) as u8;
        match self.screen {
            Screen::Locked => self.draw_lock(&clock),
            Screen::Prompt => match self.prompts.current().cloned() {
                Some(ask) => {
                    self.prompts.seen(now);
                    let ask = &ask;
                    let (icon, title) = prompt::bar(&ask.origin);
                    let status = Status {
                        dock: &[],
                        front: None,
                        icon,
                        title,
                        ..status
                    };
                    let v = prompt::View {
                        ask,
                        typed: self.prompts.typed(),
                        checking: self.prompts.checking,
                        wrong: self.prompts.wrong,
                        at: self.prompts.at(),
                    };
                    let spots = &mut self.prompt_spots;
                    spots.clear();
                    prompt::draw_marked(&mut self.canvas, &t, &status, &v, &mut |r, k| {
                        let code = match k {
                            "Esc" => Some(code::ESC),
                            "Enter" => Some(code::ENTER),
                            _ => None,
                        };
                        spots.push((r, code));
                    });
                }
                None => self.home.draw(&mut self.canvas, &t, &status, now),
            },
            Screen::Switcher => self.switcher.draw(&mut self.canvas, &t, &status, now),
            Screen::Notices => {
                let status = Status {
                    dock: &[],
                    front: None,
                    // A page to go back from: the arrow is its Esc.
                    icon: widgets::BACK_ICON,
                    title: gh0st_core::i18n::tr(NOTICES_TITLE),
                    ..status
                };
                self.panel
                    .draw(&mut self.canvas, &t, &status, notify::now_secs());
            }
            Screen::Home if self.power.is_some() => {
                let status = Status {
                    dock: &[],
                    front: None,
                    icon: "power",
                    title: gh0st_core::i18n::tr("Power"),
                    ..status
                };
                if let Some(p) = &self.power {
                    p.draw(&mut self.canvas, &t, &status);
                }
            }
            _ => self.home.draw(&mut self.canvas, &t, &status, now),
        }
        if self.screen == Screen::Home && self.power.is_none() {
            self.draw_menu();
        }
        drop(dock);
        drop(cards);
        self.draw_lock_slide(now);
        if matches!(
            self.screen,
            Screen::Home | Screen::Switcher | Screen::Notices | Screen::Locked | Screen::Prompt
        ) {
            self.draw_low_battery();
            if let Some(pc) = self.esc_hold.fill() {
                let bottom = t.m.height - t.m.hint_h;
                let info = gh0st_ui::theme::Tone::Info;
                widgets::toast(
                    &mut self.canvas,
                    &t,
                    bottom,
                    info,
                    "Hold for power",
                    Some(pc),
                );
            } else if let Some((icon, label, pct)) = self.level {
                widgets::level_bar(&mut self.canvas, &t, icon, label, pct);
            } else if let (Some(row), Some(_)) = (&self.toast_notice, &self.toast) {
                let bottom = t.m.height - t.m.hint_h;
                let v = home::visual(&t, &row.icon, &row.name, Size::Tiny);
                widgets::notice_toast(
                    &mut self.canvas,
                    &t,
                    bottom,
                    &v,
                    &row.name,
                    &row.notice.title,
                );
            } else if let Some((text, _)) = &self.toast {
                let bottom = t.m.height - t.m.hint_h;
                let info = gh0st_ui::theme::Tone::Info;
                widgets::toast(&mut self.canvas, &t, bottom, info, text, None);
            }
        }
        let drawn = Instant::now();
        let rows = if self.full_flush {
            self.full_flush = false;
            self.display.flush_all(&self.canvas);
            self.canvas.height() as usize
        } else {
            self.display.flush(&self.canvas, self.canvas.bounds())
        };
        let flushed = Instant::now();
        self.dirty = false;
        self.home.settle(now);
        self.switcher.settle(now);
        if self.lock_slide.as_ref().is_some_and(|s| s.anim.done(now)) {
            self.lock_slide = None;
            // The app waited for the slide: it comes back now, not at the
            // next key.
            self.run_pending(now);
        }
        // While something moves, wait for this frame to reach the panel and
        // draw the next one right away: frames then lock to its refresh.
        self.paced = rows > 0 && self.next_frame(now).is_some() && self.display.present();
        if self.debug {
            let ms = |a: Instant, b: Instant| (b - a).as_secs_f64() * 1000.0;
            eprintln!(
                "gh0st shell: flushed {rows} rows: wake to draw {:.2} ms, draw {:.2} ms, flush {:.2} ms, present {:.2} ms",
                ms(self.wake_at, start),
                ms(start, drawn),
                ms(drawn, flushed),
                ms(flushed, Instant::now())
            );
            if self.first_frame {
                let now = rt::now_ms();
                eprintln!(
                    "gh0st shell: first frame {} ms after start, {now} ms after boot",
                    now - self.t0
                );
            }
        }
        if self.first_frame {
            // gh0st.service is ready at the first frame, so its start time
            // in systemd is what the boot took (scripts/measure.sh boot).
            rt::notify("READY=1");
        }
        self.first_frame = false;
    }

    fn draw_low_battery(&mut self) {
        let t = self.t;
        let now = rt::now_ms();
        let (title, big, line, color) = match self.low.warning() {
            Warning::None => return,
            Warning::Reminder(p) => (
                "Battery low",
                format!("{p}%"),
                "Charge soon".to_string(),
                t.c.warning,
            ),
            Warning::Low(p) => (
                "Battery very low",
                format!("{p}%"),
                "Plug in the charger".to_string(),
                t.c.critical,
            ),
            Warning::Countdown => (
                "Battery critically low",
                format!("{}%", self.battery.map(|b| b.percent).unwrap_or(0)),
                gh0st_core::i18n::tr_arg(
                    "Shutting down in {count} s",
                    "{count}",
                    self.low.seconds_left(now),
                ),
                t.c.critical,
            ),
        };
        let c = &mut self.canvas;
        let r = Rect::new(40, 30, 240, 110);
        widgets::scrim(c, &t, c.bounds());
        let inner = widgets::card(c, &t, r, title, color);
        gh0st_ui::icon::draw(
            c,
            "plug-zap",
            gh0st_ui::icon::IconSize::Large,
            inner.x + 2,
            inner.y + 6,
            color,
        );
        let x = inner.x + 50;
        t.f.big.draw(c, x, inner.y + 24, &big, color);
        t.f.body.draw(c, x, inner.y + 43, &line, t.c.fg);
        let foot = if self.low.warning() == Warning::Countdown {
            crate::power::LOW_FOOT
        } else {
            "Any key closes this."
        };
        t.f.small.draw(
            c,
            inner.x,
            inner.bottom() - 2,
            gh0st_core::i18n::tr(foot),
            t.c.muted,
        );
    }
}

/// A keyboard for one sandboxed app, from root's helper: the descriptor
/// the shell types into and the node the sandbox shows. About 0.1 s, once
/// per start.
fn app_keyboard() -> Result<(std::os::fd::OwnedFd, PathBuf), String> {
    use std::os::unix::net::UnixStream;
    let (ours, theirs) = UnixStream::pair().map_err(|e| e.to_string())?;
    let mut child = std::process::Command::new("pkexec")
        .args(["/usr/libexec/gh0st-helper", "app-keyboard"])
        .stdin(std::process::Stdio::from(std::os::fd::OwnedFd::from(
            theirs,
        )))
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("pkexec: {e}"))?;
    let got = gh0st_core::fdpass::recv(ours.as_raw_fd(), APP_KEYBOARD_MS);
    if got.is_err() {
        let _ = child.kill();
    }
    // It ends once it has sent, or was killed: never left to the reaper.
    let _ = child.wait();
    let (msg, fd) = got.map_err(|e| format!("helper: {e}"))?;
    let fd = fd.ok_or("helper sent no keyboard")?;
    gh0st_core::uinput::cloexec(&fd);
    let msg = String::from_utf8_lossy(&msg);
    let node = msg
        .strip_prefix("node ")
        .and_then(gh0st_core::uinput::node_of)
        .ok_or_else(|| format!("helper said {msg:?}"))?;
    if !gh0st_core::uinput::wait_node(&node, APP_KEYBOARD_NODE_MS) {
        return Err(format!("{}: never made", node.display()));
    }
    Ok((fd, node))
}

/// `gh0st audio VERB [PGID]` as a child, since pactl can take a while.
/// Says, as a notice that stays, that app `id` may have failed for want of
/// what its sandbox keeps out. Enter opens Settings.
fn sandbox_hint(id: &str, name: &str) {
    let stem = id.strip_suffix(".desktop").unwrap_or(id);
    let tag: String = stem
        .chars()
        .map(|c| match c.to_ascii_lowercase() {
            c @ ('a'..='z' | '0'..='9' | '-' | '_') => c,
            _ => '_',
        })
        .collect();
    let n = Notice {
        app: "settings".into(),
        tag: format!("sandbox-{tag}"),
        title: gh0st_core::i18n::tr_arg("{name} closed as it opened", "{name}", name),
        body: if gh0st_core::root::blocked(stem) {
            gh0st_core::i18n::tr_arg(
                "Its Root access is off, or its sandbox may be why: Settings > Apps > {name}.",
                "{name}",
                name,
            )
        } else {
            gh0st_core::i18n::tr_arg(
                "Its sandbox may be why. Settings > Apps > {name} turns Isolation off, with your password.",
                "{name}",
                name,
            )
        },
        tone: notify::Tone::Warning,
        time: notify::now_secs(),
        ..Notice::default()
    };
    let _ = notify::post(&notify::user_dir(), &n);
}

/// How long root's helper may take to make an app's keyboard: a cold
/// pkexec took 0.4 s on the device.
const APP_KEYBOARD_MS: u64 = 3000;
/// How long udev may take to make its node.
const APP_KEYBOARD_NODE_MS: u64 = 1000;

/// A sandboxed app that fails sooner than this after its start gets a
/// hint that its sandbox may be why.
const EARLY_EXIT_MS: u64 = 5000;

fn audio(exe: Option<&Path>, verb: &str, pgid: Option<i32>) {
    audio_of(exe, verb, pgid, None);
}

/// As `audio`, naming the app too: a sandboxed app's streams carry its
/// stem, not a pid the shell knows.
fn audio_of(exe: Option<&Path>, verb: &str, pgid: Option<i32>, app: Option<&str>) {
    let Some(exe) = exe.and_then(Path::to_str) else {
        return;
    };
    let pgid = pgid.map(|p| p.to_string());
    let mut argv = vec![exe, "audio", verb];
    argv.extend(pgid.as_deref());
    argv.extend(app);
    child::fire(&argv);
}

/// Wakes for app installs (true: rescan), and for battery, charger and link
/// changes (false: re-read status only).
fn stale_ask(retry: bool) -> Ask {
    Ask {
        origin: Origin::Stale,
        kind: Kind::Password {
            reason: String::new(),
            retry,
        },
    }
}

#[cfg(target_os = "linux")]
fn watches(d: &Dirs) -> Vec<(Wake, Watch)> {
    let apps = Watch::dirs(&[d.ours.as_path(), d.stock.as_path()]).map(|w| (Wake::Apps, w));
    let power = Watch::uevents().map(|w| (Wake::Status, w));
    let links = Watch::links().map(|w| (Wake::Status, w));
    // The apps' folder is made here, so it is there to watch.
    let user = notify::user_dir();
    let _ = std::fs::create_dir_all(&user);
    let system = notify::system_dir();
    let notices = Watch::dirs(&[system.as_path(), user.as_path()]).map(|w| {
        // Sandboxed apps' own folders, from earlier runs.
        for e in std::fs::read_dir(&user).into_iter().flatten().flatten() {
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                w.add(&e.path());
            }
        }
        (Wake::Notices, w)
    });
    let mut v: Vec<(Wake, Watch)> = [apps, power, links, notices]
        .into_iter()
        .filter_map(Result::ok)
        .collect();
    // A watch on a missing folder would never wake: gh0st-kali makes it.
    if Path::new(nettools::JOBS).is_dir()
        && let Ok(w) = Watch::dirs(&[Path::new(nettools::JOBS)])
    {
        v.push((Wake::Tools, w));
    }
    // tmpfiles makes it at boot.
    if Path::new(root::JOBS).is_dir()
        && let Ok(w) = Watch::dirs(&[Path::new(root::JOBS)])
    {
        v.push((Wake::Root, w));
    }
    v
}

#[cfg(not(target_os = "linux"))]
fn watches(_: &Dirs) -> Vec<(Wake, Watch)> {
    Vec::new()
}

/// Holds an exclusive lock for the life of the process. Close-on-exec, so an
/// app started from the shell never inherits it.
fn single_instance() -> Result<std::fs::File, String> {
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::OpenOptionsExt;
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    // SAFETY: getuid has no failure mode.
    let path = dir.join(format!("gh0st-shell-{}.lock", unsafe { libc::getuid() }));
    let f = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .custom_flags(libc::O_CLOEXEC)
        .open(&path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    // SAFETY: flock on a descriptor we own.
    if unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err(format!("another shell is running ({})", path.display()));
    }
    Ok(f)
}

/// fbdev, as stock apps use it. The panel driver syncs every send to the
/// panel's refresh, so fbdev no longer tears. `GH0ST_DRM=1` draws through DRM
/// instead: tighter rectangles, but the handover to and from an app shows.
/// The panel, and its size.
type SizedDisplay = (Box<dyn Display>, (i32, i32));

fn open_panel() -> Result<SizedDisplay, String> {
    let fb_path = fb::find();
    let fbdev = fb_path.to_string_lossy().into_owned();
    if std::env::var_os("GH0ST_DRM").is_some()
        && let Some(card) = drm::find()
    {
        match drm::Drm::open(&card, fbdev.clone()) {
            Ok(d) => {
                let size = d.size();
                return Ok((Box::new(d), size));
            }
            Err(e) => eprintln!("gh0st: DRM {}: {e}; using fbdev", card.display()),
        }
    }
    let mut fb = Framebuffer::open(&fb_path).map_err(|e| format!("{}: {e}", fb_path.display()))?;
    // A shell that died with an overlay up left it in the driver.
    fb.overlay_clear(overlay::BANNER);
    fb.overlay_clear(overlay::POPUP);
    fb.overlay_clear(gh0st_ui::fb::CURSOR_SLOT);
    let size = (fb.width, fb.height);
    Ok((Box::new(fb), size))
}

fn is_screenshot(k: &Key) -> bool {
    k.is(code::SYSRQ) || k.is(code::PRINT) || (k.ctrl && k.alt && k.code == 31)
}

/// A symbol baked into gh0st-ui, by name.
fn symbol(name: &str) -> Option<&'static str> {
    gh0st_ui::icon::ICON_NAMES
        .iter()
        .find(|n| **n == name)
        .copied()
}

/// An app's icon. A symbol picked in Settings > Apps (`custom`) wins over
/// the app's own. A system app (ours, with `Icon=gh0st:`) keeps the theme's
/// colours either way. Any other symbol takes the hashed `tint`: SDK apps
/// use `gh0st:` too.
fn icon_for(
    own: &IconRef,
    ours: bool,
    custom: Option<&'static str>,
    tint: usize,
    picture: impl FnOnce(&Path) -> Option<Rc<Picture>>,
) -> Icon {
    let name = match own {
        IconRef::Symbol(name) => custom.or_else(|| symbol(name)),
        _ => custom,
    };
    match (own, name) {
        (IconRef::Symbol(_), Some(name)) if ours => Icon::System { name },
        (_, Some(name)) => Icon::Symbol { name, tint },
        (IconRef::Path(p), None) => match picture(p) {
            Some(pic) => Icon::Picture(pic),
            None => Icon::Letter { tint },
        },
        _ => Icon::Letter { tint },
    }
}

fn terminal_of(c: &Config) -> String {
    c.get_str(config::key::TERMINAL)
        .unwrap_or(child::DEFAULT_TERMINAL)
        .to_string()
}

/// The system manager says "stopping" from the moment a shutdown or
/// restart starts; the user manager stopping the shell may not. Asked over
/// D-Bus from here: a child such as systemctl started now can die in the
/// SIGTERM systemd sends the whole unit.
fn system_stopping() -> bool {
    use gh0st_dbus::{Conn, Message, Value};
    let Ok(mut c) = Conn::system() else {
        return false;
    };
    let m = Message::call(
        "org.freedesktop.systemd1",
        "/org/freedesktop/systemd1",
        "org.freedesktop.DBus.Properties",
        "Get",
    )
    .arg(Value::str("org.freedesktop.systemd1.Manager"))
    .arg(Value::str("SystemState"));
    c.call(m, 1000).is_ok_and(|r| {
        r.body
            .first()
            .and_then(|v| v.inner().as_str())
            .is_some_and(|s| s == "stopping")
    })
}

/// Marks Wi-Fi as turned off by the dark, so a restarted shell turns it on.
fn wifi_marker() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("gh0st-wifi-slept")
}

/// When Lock after starts counting: at the dark, unless an app of ours is
/// in use away from the panel. Once apps are locked, use changes nothing.
/// What an app's `lock` asks of the shell.
#[derive(Debug, PartialEq)]
enum LockAsk {
    None,
    /// An app is in front: it parks first, once the keys are up, as a
    /// long Tab does.
    OverApp,
    Now,
    /// The panel is dark, as while the TV is used from a mouse: locked
    /// without lighting it.
    InDark,
}

fn lock_asked(asked: bool, locked: bool, dark: bool, app_front: bool) -> LockAsk {
    if !asked || locked {
        LockAsk::None
    } else if dark {
        LockAsk::InDark
    } else if app_front {
        LockAsk::OverApp
    } else {
        LockAsk::Now
    }
}

fn lock_start(dark_since: Option<u64>, in_use: bool, apps_locked: bool) -> Option<u64> {
    if in_use && !apps_locked {
        None
    } else {
        dark_since
    }
}

/// Whether a wake finds the device locked: by hand or at start, or dark at
/// least `after`. None for `after` locks only by hand.
fn lock_due(secure: bool, dark_since: Option<u64>, after: Option<u64>, now: u64) -> bool {
    secure || matches!((dark_since, after), (Some(d), Some(a)) if now >= d + a)
}

/// Whether the lock asks for the password: a lock that is due, with the
/// password lock on and a password to ask.
fn asks_password(
    secure: bool,
    dark_since: Option<u64>,
    after: Option<u64>,
    now: u64,
    on: bool,
    account: Option<Account>,
    probing: bool,
) -> bool {
    let real = lock_due(secure, dark_since, after, now);
    let has = match account {
        Some(Account::Password) => true,
        // Until passwd -S answers, ask: a probe that fails says no.
        None => probing,
        Some(_) => false,
    };
    real && on && has
}

/// An app's bar as the shell draws it, and the device's state beside it.
#[derive(Clone, Debug, PartialEq)]
struct BarKey {
    bar: link::Bar,
    clock: String,
    battery: Option<Reading>,
    net: Net,
    bluetooth: bool,
    tools: bool,
    root: bool,
    notices: u8,
}

const TABS: [&str; 9] = ["1", "2", "3", "4", "5", "6", "7", "8", "9"];

/// Paints task `t`'s bar into a frame read from the panel, which never
/// holds it, if the shell was drawing one.
fn paint_task_bar(c: &mut Canvas, theme: &Theme, t: &Task, device: &BarKey) {
    if let Some(bar) = &t.bar {
        let k = BarKey {
            bar: bar.clone(),
            ..device.clone()
        };
        paint_bar(c, theme, &k);
    }
}

/// Draws an app's top bar into `c`, as its SDK would.
fn paint_bar(c: &mut Canvas, t: &Theme, k: &BarKey) {
    widgets::status_bar(c, t, &bar_status(k));
}

/// The notifications' title in the bar.
const NOTICES_TITLE: &str = "Notifications";

/// An app's top bar as the shell draws it.
fn bar_status(k: &BarKey) -> Status<'_> {
    let b = &k.bar;
    let tone = gh0st_ui::theme::Tone::from_name(&b.tone);
    let mut status = status_of(&k.clock, k.battery, k.net, &[], None);
    status.icon = if b.back { widgets::BACK_ICON } else { &b.icon };
    status.title = &b.title;
    status.context = &b.context;
    status.tabs = &TABS[..(b.tabs as usize).min(TABS.len())];
    status.front_tab = b.front_tab as usize;
    status.item = (!b.status.is_empty()).then_some((b.status.as_str(), tone));
    status.bluetooth = k.bluetooth;
    status.tools = k.tools;
    status.root = k.root;
    status.notices = k.notices;
    status
}

fn status_of<'a>(
    clock: &'a str,
    battery: Option<Reading>,
    net: Net,
    dock: &'a [Visual<'a>],
    front: Option<usize>,
) -> Status<'a> {
    Status {
        dock,
        front,
        icon: "",
        title: "",
        context: "",
        tabs: &[],
        front_tab: 0,
        item: None,
        clock,
        battery: battery.map(|r| Battery {
            percent: r.percent,
            charging: r.charging,
        }),
        net: match net {
            Net::None => widgets::Net::None,
            Net::Wifi(l) => widgets::Net::Wifi(l),
            Net::Ethernet => widgets::Net::Ethernet,
            Net::Hotspot => widgets::Net::Hotspot,
        },
        bluetooth: false,
        tools: false,
        root: false,
        notices: 0,
    }
}

fn desktop_first_token_runs(cmd: &str) -> bool {
    cmd.split_whitespace()
        .next()
        .is_some_and(|p| gh0st_core::desktop::is_executable(Path::new(p)))
}

/// A portal question's id; 0 for any other.
fn origin_id(o: &Origin) -> u64 {
    match o {
        Origin::Portal(id, _) => *id,
        _ => 0,
    }
}

fn screenshot_message(r: std::io::Result<PathBuf>) -> String {
    match r {
        Ok(p) => gh0st_core::i18n::tr_arg(
            "Saved {name}",
            "{name}",
            p.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("screenshot"),
        ),
        Err(e) => gh0st_core::i18n::tr_arg(
            "Screenshot failed: {error}",
            "{error}",
            gh0st_core::i18n::diagnostic(&e.to_string()),
        ),
    }
}

fn save_screenshot(c: &Canvas) -> std::io::Result<PathBuf> {
    let dir = home_dir().join("Pictures/Screenshots");
    std::fs::create_dir_all(&dir)?;
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let path = dir.join(format!("gh0st-{secs}.png"));
    snapshot::write_png(c, &path, 1)?;
    Ok(path)
}

/// "Volume: 0.40 [MUTED]" from `wpctl get-volume`, as (percent, muted). A
/// warning may come first (rtkit, on stderr).
fn parse_volume(s: &str) -> Option<(u8, bool)> {
    let line = s.lines().find_map(|l| l.trim().strip_prefix("Volume:"))?;
    let v: f32 = line.split_whitespace().next()?.parse().ok()?;
    Some((
        (v * 100.0).round().clamp(0.0, 150.0) as u8,
        line.contains("[MUTED]"),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_asks_only_a_user_looking_at_the_app() {
        let g = |screen, lock, front| root_guard(screen, lock, front, "zero-net-mon");
        let me = Some("zero-net-mon");
        assert_eq!(g(Screen::Home, false, me), None, "the app in front");
        assert_eq!(g(Screen::Prompt, false, me), None, "parked by its own ask");
        assert_eq!(g(Screen::Locked, false, me), Some("the screen is locked"));
        assert_eq!(g(Screen::Off, false, me), Some("the screen is off"));
        assert_eq!(
            g(Screen::Home, true, me),
            Some("the screen is locked"),
            "a lock not yet passed"
        );
        assert_eq!(
            g(Screen::Home, false, Some("other")),
            Some("the app isn't in front")
        );
        assert_eq!(
            g(Screen::Switcher, false, None),
            Some("the app isn't in front")
        );
    }

    #[test]
    fn an_apps_lock_locks_once_over_the_app_or_at_once() {
        assert_eq!(lock_asked(false, false, false, true), LockAsk::None);
        assert_eq!(
            lock_asked(true, true, false, true),
            LockAsk::None,
            "already locked"
        );
        assert_eq!(lock_asked(true, false, false, true), LockAsk::OverApp);
        assert_eq!(lock_asked(true, false, false, false), LockAsk::Now);
        // Dark, the TV used from a mouse: the commonest case.
        assert_eq!(lock_asked(true, false, true, true), LockAsk::InDark);
        assert_eq!(lock_asked(true, false, true, false), LockAsk::InDark);
    }

    #[test]
    fn an_app_in_use_holds_the_lock_off_until_apps_are_locked() {
        assert_eq!(lock_start(Some(100), false, false), Some(100));
        assert_eq!(lock_start(Some(100), true, false), None);
        assert!(!lock_due(
            false,
            lock_start(Some(0), true, false),
            Some(1000),
            99_999
        ));
        // Already locked in the dark: in use again can't undo it.
        assert_eq!(lock_start(Some(100), true, true), Some(100));
    }

    #[test]
    fn a_wake_locks_past_lock_after_only() {
        let due = |secure, since, after, now| lock_due(secure, since, after, now);
        assert!(due(true, None, None, 0), "by hand or at start");
        assert!(
            !due(false, Some(1000), Some(300_000), 200_000),
            "a short dark"
        );
        assert!(due(false, Some(1000), Some(300_000), 301_000), "a long one");
        assert!(due(false, Some(1000), Some(0), 1000), "at once");
        assert!(!due(false, Some(1000), None, u64::MAX / 2), "only by hand");
    }

    #[test]
    fn the_password_comes_with_a_real_lock_only() {
        let pw = Some(Account::Password);
        let ask =
            |secure, since, after, now| asks_password(secure, since, after, now, true, pw, false);
        assert!(ask(true, None, Some(300_000), 0), "by hand or at start");
        assert!(
            !ask(false, Some(1000), Some(300_000), 200_000),
            "a short dark"
        );
        assert!(ask(false, Some(1000), Some(300_000), 301_000), "a long one");
        assert!(ask(false, Some(1000), Some(0), 1000), "at once");
        assert!(!ask(false, Some(1000), None, u64::MAX / 2), "only by hand");
        assert!(
            !asks_password(true, None, None, 0, false, pw, false),
            "the toggle off"
        );
        let none = |account, probing| asks_password(true, None, None, 0, true, account, probing);
        assert!(!none(Some(Account::NoPassword), false));
        assert!(!none(Some(Account::Locked), false), "no lockout");
        assert!(none(None, true), "asked until passwd answers");
        assert!(!none(None, false), "a failed probe asks nothing");
    }

    #[test]
    fn only_system_apps_take_theme_colours() {
        let sys = IconRef::Symbol("settings".into());
        let png = IconRef::Path("/x.png".into());
        let style = |own: &IconRef, custom| match icon_for(own, true, custom, 3, |_| None) {
            Icon::System { name } => format!("system {name}"),
            Icon::Symbol { name, tint } => format!("tint {tint} {name}"),
            Icon::Letter { tint } => format!("letter {tint}"),
            Icon::Picture(_) => "picture".into(),
        };
        assert_eq!(style(&sys, None), "system settings");
        assert_eq!(style(&sys, Some("pin")), "system pin");
        assert_eq!(style(&png, Some("pin")), "tint 3 pin");
        assert_eq!(style(&png, None), "letter 3", "PNG failed to load");
        assert_eq!(style(&IconRef::Symbol("nope".into()), None), "letter 3");
        let theirs = icon_for(&sys, false, None, 3, |_| None);
        assert!(
            matches!(
                theirs,
                Icon::Symbol {
                    name: "settings",
                    tint: 3
                }
            ),
            "an SDK app from the Store keeps a tint"
        );
    }

    #[test]
    fn wpctl_volume_reads_as_percent_and_mute() {
        assert_eq!(parse_volume("Volume: 0.40\n"), Some((40, false)));
        assert_eq!(parse_volume("Volume: 0.65 [MUTED]\n"), Some((65, true)));
        let warned = "W 10:12:23.22 mod.rt: Permission denied\nVolume: 0.60\n";
        assert_eq!(parse_volume(warned), Some((60, false)));
        assert_eq!(parse_volume("nope"), None);
    }
}

/// What a row of home's menu does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MenuAct {
    Pin,
    Folder,
    Layout,
    Sort,
    Find,
    /// Switch apps left the menu for this: it has 4 and Fn+Tab.
    Notices,
    Lock,
    Power,
}

impl MenuAct {
    /// The rows, top to bottom.
    const ALL: [MenuAct; 8] = [
        MenuAct::Pin,
        MenuAct::Folder,
        MenuAct::Layout,
        MenuAct::Sort,
        MenuAct::Find,
        MenuAct::Notices,
        MenuAct::Lock,
        MenuAct::Power,
    ];

    fn row(self) -> usize {
        MenuAct::ALL.iter().position(|&a| a == self).unwrap_or(0)
    }
}

/// Home's menu, open on 8.
struct HomeMenu {
    sel: usize,
    /// The first row shown: on the panel the last row scrolls into view.
    top: usize,
    /// What Pin and Folder act on, fixed as the menu opens: a folder move
    /// rescans, and the selection may land on the folder's tile.
    target: Option<MenuTarget>,
    /// Home's folders as the menu opened, so one emptied by a step is
    /// still there to step back to.
    folders: Vec<String>,
    /// The folder's name, typed on a card over the menu.
    card: Option<FolderCard>,
}

impl HomeMenu {
    fn actions(&self) -> &[MenuAct] {
        &MenuAct::ALL
    }

    fn select(&mut self, sel: usize, t: &Theme) {
        self.sel = sel;
        self.top = home::menu_top(home::menu_fit(t), self.actions().len(), sel, self.top);
    }
}

#[derive(Clone)]
struct MenuTarget {
    pin: String,
    name: String,
    /// The app's desktop file. None: a folder.
    app: Option<String>,
}

/// A row of home's menu, before `home` draws it.
struct MenuLine {
    act: MenuAct,
    label: String,
    value: String,
    keys: &'static str,
    dim: bool,
}

/// Home's menu rows as `home` draws them.
fn menu_view(rows: &[MenuLine]) -> Vec<home::MenuRow<'_>> {
    rows.iter()
        .map(|r| home::MenuRow {
            label: &r.label,
            choice: matches!(r.act, MenuAct::Layout | MenuAct::Folder | MenuAct::Sort)
                .then_some(r.value.as_str()),
            count: (r.act == MenuAct::Notices && !r.value.is_empty()).then_some(r.value.as_str()),
            keys: r.keys,
            dim: r.dim,
        })
        .collect()
}

fn my_uid() -> u32 {
    // SAFETY: getuid has no failure mode.
    unsafe { libc::getuid() }
}

/// Drops drive notices left from before a restart whose drive isn't
/// mounted now.
fn sweep_drive_notices(dir: &Path, keep: &[String]) {
    let app = format!("{}.", crate::drives::APP);
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if let Some(tag) = name.strip_prefix(&app)
            && tag.starts_with("drive-")
            && !keep.iter().any(|k| k == tag)
        {
            let _ = notify::remove(dir, crate::drives::APP, tag);
        }
    }
}
