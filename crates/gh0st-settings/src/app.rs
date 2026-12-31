//! Settings as an app: the page stack, its keys, and what each setting
//! writes. Every config write loads config.json fresh, changes one key and
//! saves, so stock apps' keys survive. The shell reads the file again each
//! time it takes the screen back, so home follows what changed here.

use crate::bluez::{Ask as BtAsk, Bluez, Event as BtEvent, Op};
use crate::join::{Joining, Look};
use crate::model::pages::{
    self, APP_ICONS, AppRow, DARK_TIMES, DARK_WIFI, LOCK_AFTERS, Logs, State as PageState,
};
use crate::model::{
    self, Act, Body, Choice, Command, ConnField, Dialog, Page as View, PageId, Place, Setting,
    Value,
};
use crate::model::{bt, net, output};
use gh0st_app::prelude::*;
use gh0st_app::{codes, cycle, system};
use gh0st_core::apps::{self, Dirs, Layout, Sort};
use gh0st_core::backlight::Backlight;
use gh0st_core::config::{self, Config, key};
use gh0st_core::hotspot;
use gh0st_core::ports::{self, Ports};
use gh0st_core::sysconf::{self, CpuMode, GpuMem};
use gh0st_core::{desktop, rfkill, rt};
use gh0st_ui::theme;
use std::collections::HashMap;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use gh0st_app::helper::{self, Outcome};

const HELPER: &str = helper::PATH;
/// Where journald looks for config, the folder that wins a shared file name
/// first.
const JOURNALD_DIRS: [&str; 4] = ["etc", "run", "usr/local/lib", "usr/lib"];
const GOVERNOR: &str = "/sys/devices/system/cpu/cpufreq/policy0/scaling_governor";
const SINK: &str = "@DEFAULT_AUDIO_SINK@";

/// Root access's warning before an app's sudo may ask again: short, and
/// honest about who reads it.
pub const ROOT_TITLE: &str = "Give it root?";
pub const ROOT_WARNING: &str = "It could get you hacked. You wouldn't notice anyway.";
pub const ROOT_ALWAYS_TITLE: &str = "Root, no password?";
pub const ROOT_ALWAYS_WARNING: &str = "It gets root whenever it likes, and never asks you.";

/// What a dialog's answer is for.
enum Ask {
    Confirm(Command),
    WifiPassword(String),
    /// Join the network of the Wi-Fi code handed over.
    CodeJoin,
    /// It isn't in range: save it all the same.
    CodeSave,
    SharePassword(String),
    HiddenName,
    HiddenPassword(String),
    PasswordCurrent,
    PasswordNew(String),
    PasswordRepeat(String, String),
    /// A new value for a field of connection `.0`.
    ConnField(String, ConnField),
    /// The password for a helper call that asked for one.
    Auth(HelperCall),
    /// A Bluetooth device shows a code to compare.
    BtConfirm,
    /// A Bluetooth device shows a code to type here.
    BtPasskey,
    /// Switch to the edge channel, after reading what it means.
    EdgeChannel,
    /// Set app `.0`'s Root access to more, after reading what it means.
    RootAccess(String, gh0st_core::root::Mode),
    DeviceName,
    Swap,
    DateTime,
    HotspotName,
    HotspotPassword,
    /// The user's password, for the new hotspot password held in
    /// `hotspot_psk`.
    HotspotAuth,
    /// The home folder for app `.0`.
    AppFolder(String),
    /// Name servers for every connection.
    Dns,
}

/// Settings as one step of first-boot setup: one page with its label in the
/// top bar, and the chips the step needs. It calls `cx.done()` once the
/// step's work has finished: a country or a time zone set, a network joined.
#[derive(Clone, Debug)]
pub struct Embed {
    /// The page the step shows.
    pub page: PageId,
    /// "Setup 3 of 8".
    pub label: String,
    /// Skip on 7: on to the next step, changing nothing.
    pub skip: bool,
    /// Done on 6, for a page where Enter works the rows.
    pub done: bool,
}

/// What a chip does: the key it stands for, or the step is done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ChipDo {
    Key(Key),
    Finish,
}

/// A root helper run, kept so a password prompt can run it again. It never
/// holds the password.
#[derive(Clone, Debug, PartialEq, Eq)]
struct HelperCall {
    args: Vec<String>,
    /// What to say when it works.
    done: String,
    /// The change waits for a restart, so offer one.
    restart: bool,
}

impl HelperCall {
    fn new(args: &[&str], done: impl Into<String>) -> HelperCall {
        HelperCall {
            args: args.iter().map(|a| a.to_string()).collect(),
            done: done.into(),
            restart: false,
        }
    }
}

/// What the busy card says while a change the user made is applied. A join
/// has its own word in its row and can take 45 s, and setup's own unblock
/// must not hold its Skip, so neither gets one.
fn busy_label(kind: &NetJob) -> Option<&'static str> {
    match kind {
        NetJob::Helper(call) => {
            let args: Vec<&str> = call.args.iter().map(String::as_str).collect();
            Some(match args.as_slice() {
                ["hotspot", "on"] => "Starting the hotspot\u{2026}",
                ["hotspot", "off"] => "Stopping the hotspot\u{2026}",
                ["hotspot", ..] => "Saving\u{2026}",
                _ => "Applying\u{2026}",
            })
        }
        NetJob::SetRadio(_) | NetJob::TimeSet(_) | NetJob::BtUnblock | NetJob::BtBlock => {
            Some("Applying\u{2026}")
        }
        NetJob::Wallpaper => Some("Fitting the picture\u{2026}"),
        NetJob::KeyringPrepare | NetJob::Password { .. } => Some("Changing the password\u{2026}"),
        _ => None,
    }
}

/// A helper run whose answer Settings waits on.
#[derive(Clone, Debug, PartialEq, Eq)]
enum NetJob {
    Radio,
    List,
    Profiles,
    Devices,
    /// Wi-Fi on (true) or off.
    SetRadio(bool),
    Join {
        ssid: String,
        known: bool,
        gave_password: bool,
    },
    /// Wi-Fi comes on for the code's network.
    CodeRadio,
    /// Is the code's network in range, and what security it takes.
    CodeLook,
    /// The code's new profile coming up.
    CodeUp,
    Forget(String),
    /// Where sound can play.
    Outputs,
    /// The default sink set: the volume is the new one's.
    SetOutput,
    /// `timedatectl show` and whether SSH runs.
    SysQuery,
    Zones,
    /// A time zone change, or network time when `None`.
    TimeSet(Option<String>),
    Helper(HelperCall),
    /// `vcgencmd get_mem gpu`: what the firmware runs with.
    GpuMem,
    /// After the helper unblocks the radio, power it on.
    BtUnblock,
    /// The helper blocks the radio after power off. The image boots every
    /// radio blocked and systemd-rfkill restores the saved state, so only
    /// a block keeps Bluetooth off across a reboot.
    BtBlock,
    /// The image boots with Wi-Fi blocked: setup's network step unblocks it,
    /// then turns it on.
    WifiUnblock,
    /// `gh0st keyring prepare`: the vault wraps its key for the new
    /// password first, so it opens with whichever one passwd leaves.
    KeyringPrepare,
    /// `passwd`; `keyring` when the vault is waiting to commit.
    Password {
        keyring: bool,
    },
    ConnQuery,
    ShareWifi(String),
    VerifyShare(String),
    /// A profile change; reconnect after it when the profile is in use.
    ConnModify {
        name: String,
        reconnect: bool,
    },
    ConnUp(String),
    ConnDelete(String),
    Volume,
    /// The hotspot's name, password and security, from nmcli.
    HotspotQuery,
    /// `iw dev wlan0 station dump`: who has joined the hotspot.
    Stations,
    /// The crop of a picture to the wallpaper.
    Wallpaper,
    /// Its answer doesn't matter: `wpctl set-volume`, a leftover delete.
    Ignore,
}

pub struct Settings {
    stack: Vec<(PageId, Place)>,
    view: View,
    state: PageState,
    /// A dialog the page wants, and what its answer is for. `asked` is set
    /// once the SDK shows it.
    dialog: Option<(Dialog, Ask)>,
    asked: bool,
    /// Running helpers, with what each is for and its output so far.
    jobs: HashMap<Job, (NetJob, String)>,
    backlight: Option<Backlight>,
    ports: Ports,
    /// vcgencmd was asked once; the running value holds until a restart.
    gpu_asked: bool,
    /// A step of setup, when Settings runs as one.
    embed: Option<Embed>,
    /// The step is done once the helper or job now running succeeds.
    finish_pending: bool,
    /// A new hotspot password waiting for the user's: wiped once sent.
    hotspot_psk: Option<String>,
    /// Done or Skip was pressed while a change was still being made: go on
    /// once it is, as closing the step would stop it halfway.
    finish_when_idle: bool,
    /// The network changed while nmcli was being asked: ask again after.
    net_again: bool,
    /// A row waiting for its second press (design.md, Asking first). Any
    /// other key lets it go.
    armed: Option<Act>,
    /// What was armed before the key being handled.
    was_armed: Option<Act>,
    /// The dialog being answered, to open again if the answer won't do.
    answering: Option<Dialog>,
    /// Why, under the field of the dialog about to show.
    dialog_error: Option<String>,
    /// The current and new password while the keyring prepares.
    passwd_pending: Option<(String, String)>,
    /// What is typed on the Country page, which is a search.
    search: Search,
    /// Blocks or unblocks a radio; tests pass one that never touches the
    /// host's.
    radios: fn(rfkill::Radio, bool) -> std::io::Result<()>,
    /// An app's mark on Bluetooth it turned on (`rfkill::borrowed_path`).
    /// The user turning it on clears it, so the session leaves it on after
    /// a power off.
    bt_mark: Option<PathBuf>,
    /// BlueZ, once joined; None when there is none.
    bt: Option<Bluez>,
    bt_watch: Option<Watch>,
    /// Ends the scan running now.
    bt_scan: Option<Timer>,
    /// A connection to a fake BlueZ, for tests.
    bt_conn: Option<gh0st_dbus::Conn>,
    /// The setting whose full list shows, and the place of its value.
    picking: Option<(Setting, usize)>,
    /// The place picked there, while it is applied.
    pick_to: Option<usize>,
    /// The network of a Wi-Fi code, when Settings runs only to join it.
    code: Option<Handed>,
}

/// A Wi-Fi code the portal handed over, and what to call once it is used.
struct Handed {
    join: Joining,
    done: Box<dyn FnMut()>,
    /// The question is new: Enter doesn't count until this fires.
    arming: Option<Timer>,
    /// It is used: Settings closes when this fires.
    closing: Option<Timer>,
}

impl Settings {
    pub fn new() -> Settings {
        let state = PageState::default();
        Settings {
            stack: vec![(PageId::Root, Place::new())],
            view: pages::build(&PageId::Root, &state),
            state,
            dialog: None,
            picking: None,
            pick_to: None,
            armed: None,
            was_armed: None,
            answering: None,
            dialog_error: None,
            passwd_pending: None,
            search: Search::new(),
            asked: false,
            jobs: HashMap::new(),
            backlight: Backlight::find(Path::new("/sys/class/backlight")),
            ports: Ports::new(ports::LEDS),
            gpu_asked: false,
            embed: None,
            finish_pending: false,
            hotspot_psk: None,
            finish_when_idle: false,
            net_again: false,
            radios: rfkill::set,
            bt_mark: rfkill::borrowed_path(),
            bt: None,
            bt_watch: None,
            bt_scan: None,
            bt_conn: None,
            code: None,
        }
    }

    /// Settings with BlueZ at the other end of `conn`, for tests.
    pub fn with_bluez(mut self, conn: gh0st_dbus::Conn) -> Settings {
        self.bt_conn = Some(conn);
        self
    }

    /// Settings with its own radio switch, for tests.
    pub fn with_radios(mut self, f: fn(rfkill::Radio, bool) -> std::io::Result<()>) -> Settings {
        self.radios = f;
        self
    }

    /// Settings with its own port switches, for tests.
    pub fn with_ports(mut self, ports: Ports) -> Settings {
        self.ports = ports;
        self
    }

    /// Settings with its own Bluetooth mark, for tests.
    pub fn with_bt_mark(mut self, mark: Option<PathBuf>) -> Settings {
        self.bt_mark = mark;
        self
    }

    /// One page of Settings as a step of first-boot setup.
    pub fn embedded(embed: Embed) -> Settings {
        let mut s = Settings::new();
        s.stack = vec![(embed.page.clone(), Place::new())];
        if embed.page == PageId::Country {
            s.search.start();
            s.state.country_skip = embed.skip;
        }
        s.view = pages::build(&embed.page, &s.state);
        s.embed = Some(embed);
        s
    }

    /// Settings to ask about one Wi-Fi code and join its network, over the
    /// app that read it: `app` names it in the top bar. `done` is called
    /// once the network is joined or saved. It closes either way.
    pub fn for_code(join: Joining, app: String, done: Box<dyn FnMut()>) -> Settings {
        let mut s = Settings::embedded(Embed {
            page: PageId::Wifi,
            label: app,
            skip: false,
            done: false,
        });
        s.code = Some(Handed {
            join,
            done,
            arming: None,
            closing: None,
        });
        s
    }

    /// The Country page closed: its query goes with it.
    fn leave_search(&mut self) {
        self.search.cancel();
        self.state.country_query.clear();
    }

    /// The step's work is done: on to the next.
    fn finish(&mut self, cx: &mut Cx) {
        if self.embed.is_some() {
            self.finish_pending = false;
            self.finish_when_idle = false;
            cx.done();
        }
    }

    /// A change is still being made: a helper, a time zone, a radio, a join.
    /// Closing the step now would stop it halfway.
    fn changing(&self) -> bool {
        self.jobs.values().any(|(kind, _)| {
            matches!(
                kind,
                NetJob::Helper(_)
                    | NetJob::TimeSet(_)
                    | NetJob::SetRadio(_)
                    | NetJob::WifiUnblock
                    | NetJob::BtUnblock
                    | NetJob::BtBlock
                    | NetJob::Join { .. }
                    | NetJob::CodeRadio
                    | NetJob::CodeLook
                    | NetJob::CodeUp
                    | NetJob::Forget(_)
            )
        })
    }

    /// Done or Skip: on now, or once the change in hand is made.
    fn finish_soon(&mut self, cx: &mut Cx) {
        if self.changing() {
            self.finish_when_idle = true;
            cx.toast("One moment");
        } else {
            self.finish(cx);
        }
    }

    fn top(&self) -> &(PageId, Place) {
        self.stack.last().expect("the root page is never popped")
    }

    fn place_mut(&mut self) -> &mut Place {
        &mut self.stack.last_mut().expect("root").1
    }

    /// Setup's network step keeps its cursor off the Wi-Fi switch, so Enter
    /// can't turn Wi-Fi off: the radio is on already.
    fn wifi_step(&self) -> bool {
        self.embed.is_some() && self.top().0 == PageId::Wifi
    }

    fn run(&mut self, cx: &mut Cx, kind: NetJob, argv: &[&str]) {
        let job = cx.spawn(argv);
        self.track(cx, job, kind);
    }

    fn run_with(&mut self, cx: &mut Cx, kind: NetJob, argv: &[&str], input: &[u8]) {
        let job = cx.spawn_with_input(argv, input);
        self.track(cx, job, kind);
    }

    /// Keeps a job's output until it ends. A change the user waits for puts
    /// up the busy card; it goes when the last one ends (see `job`).
    fn track(&mut self, cx: &mut Cx, job: Job, kind: NetJob) {
        if let Some(text) = busy_label(&kind) {
            cx.busy(text);
        }
        self.jobs.insert(job, (kind, String::new()));
    }

    /// What Settings knows without asking a helper.
    fn fill_local(&mut self, cx: &mut Cx) {
        // The file again, as the shell or a stock app may have changed it,
        // at the SDK's path, which a test points at its own folder.
        let config = Config::load(cx.settings().config().path());
        let s = &mut self.state;
        s.brightness = self
            .backlight
            .as_ref()
            .and_then(|bl| bl.get().map(|r| bl.percent(r)));
        s.dark_secs = config.dark_secs();
        s.layout = Layout::of(&config);
        s.sort = Sort::of(&config);
        // The SDK switches the theme only after this key is handled, so the
        // file, not the theme, has the palette just picked.
        s.palette = config
            .palette_name()
            .and_then(theme::find)
            .map_or(cx.theme().c.name, |p| p.name);
        s.palettes = if self.stack.last().map(|(p, _)| p) == Some(&PageId::Choose(Choice::Palette))
        {
            palettes(cx)
                .iter()
                .map(|p| (p.name, gh0st_ui::color::luminance(p.bg) > 0.5))
                .collect()
        } else {
            Vec::new()
        };
        s.animations = config.animations();
        s.clipboard_keep = config.get_bool(key::CLIPBOARD_KEEP).unwrap_or(false);
        s.lock_media = config.lock_media();
        s.recent_remember = config.get_bool(key::RECENT_REMEMBER).unwrap_or(true);
        s.drive_automount = config.drive_automount();
        s.ports = self.ports.read();
        s.recent_count = std::env::var_os("HOME")
            .map(|h| {
                gh0st_core::recent::list(std::path::Path::new(&h), gh0st_core::recent::KEEP).len()
            })
            .unwrap_or(0);
        s.sounds = config.sounds();
        s.wallpaper = config.wallpaper().to_string();
        s.own_picture = crate::wallpaper::kept().is_file();
        s.pictures = crate::wallpaper::pictures_dir()
            .map(|d| crate::wallpaper::pictures(&d))
            .unwrap_or_default();
        s.clock_24h = config.clock_24h();
        let pins = apps::load_pins();
        let out =
            gh0st_core::unsandboxed::load(std::path::Path::new(gh0st_core::unsandboxed::LIST));
        let out = |a: &apps::App| out.iter().any(|s| s == a.id());
        let home = std::env::var_os("HOME")
            .map(std::path::PathBuf::from)
            .unwrap_or_default();
        let bridges = !gh0st_core::sandbox::bridges(&home).is_empty();
        let mut rows: Vec<AppRow> =
            apps::scan_all(&Dirs::from_env(), &config, desktop::is_executable)
                .into_iter()
                .filter(|a| a.file != "settings.desktop" && !a.entry.no_display)
                .map(|a| AppRow {
                    isolation: apps::isolation(&config, &a, out(&a)),
                    exempt: apps::exempt(&a, out(&a)),
                    input_methods: bridges
                        && !a.ours
                        && apps::exempt(&a, out(&a)) != Some(apps::Exempt::BuiltIn),
                    ours: a.ours,
                    nettools: a.entry.permissions.contains(&"nettools"),
                    root: if a.ours {
                        gh0st_core::root::Mode::Never
                    } else {
                        gh0st_core::root::mode(a.id())
                    },
                    icon: config
                        .get_str(&apps::app_key(&a.file, "icon"))
                        .unwrap_or("")
                        .to_string(),
                    background: apps::runs_behind(&config, &a.file, a.entry.background),
                    pinned: pins.contains(&a.file),
                    folder: apps::folder(&config, &a.file),
                    file: a.file,
                    name: a.entry.name,
                    shown: a.shown,
                })
                .collect();
        // Pins first in their order, as home shows them.
        rows.sort_by_key(|a| {
            let pin = pins.iter().position(|p| *p == a.file);
            (pin.unwrap_or(usize::MAX), a.name.to_lowercase())
        });
        s.apps = rows;
        s.defaults = default_rows(&config);
        s.about = about();
        s.logs = logs_level();
        s.updates = gh0st_core::update::State::load();
        s.nm = sysconf::nm_privacy(&nm_files());
        s.lock_password = config.lock_password();
        s.lock_after = config.lock_after_secs();
        s.dark_wifi = config.dark_wifi_secs();
        s.hotspot.on = gh0st_core::status::hotspot();
        let (y, mon, d, h, min) = rt::local_ymdhm();
        s.now = format!("{y}-{mon:02}-{d:02} {h:02}:{min:02}");
    }

    /// Rebuilds the page on top from fresh local state.
    fn refresh(&mut self, cx: &mut Cx) {
        self.fill_local(cx);
        let id = self.top().0.clone();
        self.view = pages::build(&id, &self.state);
        self.fit();
    }

    /// The selection on the rows the page has now, before they are drawn.
    fn fit(&mut self) {
        let len = match self.view.body {
            Body::List(_) => self.view.len(),
            Body::Info(_) | Body::Qr { .. } => 0,
        };
        let wifi_step = self.wifi_step();
        let list = &mut self.place_mut().list;
        list.set_len(len);
        if wifi_step && list.selected() == 0 && len > 1 {
            list.select(1);
        }
    }

    /// Digit `n` picks the nth row on screen and acts on it.
    fn pick(&mut self, n: usize, cx: &mut Cx) {
        let target = self.top().1.list.first() + n;
        if self.view.item(target).is_none() {
            return;
        }
        self.place_mut().list.select(target);
        self.activate(cx);
    }

    fn selected_act(&self) -> Option<(Act, Value)> {
        let item = self.view.item(self.top().1.selected())?;
        Some((item.act.clone(), item.value.clone()))
    }

    /// Opens page `id` over the one in front, asking first for what it
    /// shows.
    fn open(&mut self, id: PageId, cx: &mut Cx) {
        if matches!(id, PageId::TimeZone(_)) && self.state.zones.is_empty() {
            self.run(cx, NetJob::Zones, &["timedatectl", "list-timezones"]);
        }
        if let PageId::Conn(name) = &id {
            self.query_conn(cx, name);
        }
        if let PageId::WifiQr(name) = &id {
            self.state.wifi_qr = None;
            let argv = [
                "nmcli",
                "-s",
                "-t",
                "-f",
                "802-11-wireless.ssid,802-11-wireless.hidden,802-11-wireless-security.key-mgmt,802-11-wireless-security.psk",
                "connection",
                "show",
                "id",
                name,
            ];
            self.run(cx, NetJob::ShareWifi(name.clone()), &argv);
        }
        if matches!(id, PageId::Hotspot | PageId::HotspotQr) {
            self.query_hotspot(cx);
        }
        if matches!(id, PageId::NetInfo | PageId::SavedWifi) {
            self.query_net(cx, false);
        }
        if matches!(
            id,
            PageId::System | PageId::Advanced | PageId::Swap | PageId::Usb
        ) {
            self.query_advanced(cx);
        }
        if id == PageId::Country {
            self.search.start();
            self.state.country_query.clear();
        }
        self.stack.push((id, Place::new()));
        self.net_catch_up(cx);
        self.refresh(cx);
        // A picker opens on the option in use.
        let here = match &self.view.body {
            Body::List(items) => items.iter().position(|i| i.icon == Some("check")),
            Body::Info(_) | Body::Qr { .. } => None,
        };
        if let Some(i) = here {
            self.place_mut().list.select(i);
            self.fit();
        }
    }

    /// Enter on a row.
    fn activate(&mut self, cx: &mut Cx) {
        let Some((mut act, value)) = self.selected_act() else {
            return;
        };
        // Enter lists the palettes; Left and Right still step through them.
        // Setup keeps stepping.
        if act == Act::Set(Setting::Palette) && self.embed.is_none() {
            act = Act::Open(PageId::Choose(Choice::Palette));
        }
        // Enter lists every value; Left and Right step.
        if let (Act::Set(s), Value::Choice(_)) = (&act, &value)
            && let Some((all, now)) = self.options(s)
        {
            let title = self
                .view
                .item(self.top().1.selected())
                .map(|i| i.label.clone())
                .unwrap_or_default();
            let all: Vec<&str> = all.iter().map(String::as_str).collect();
            cx.choose(PICK, &title, &all, Some(now));
            self.picking = Some((s.clone(), now));
            return;
        }
        match act {
            Act::Open(PageId::WifiQr(name)) => self.ask_share(name, false),
            Act::Open(id) => self.open(id, cx),
            Act::Set(s) => match value {
                Value::Toggle(_) => self.apply(&s, 0, cx),
                _ => self.apply(&s, 1, cx),
            },
            Act::Run(c) => self.run_command(c, cx),
            Act::None => {}
        }
    }

    /// Z or C on a row: step a choice or a level, or flip a toggle.
    fn change(&mut self, d: i32, cx: &mut Cx) {
        if let Some((Act::Set(s), value)) = self.selected_act() {
            let d = if matches!(value, Value::Toggle(_)) {
                0
            } else {
                d
            };
            self.apply(&s, d, cx);
        }
    }

    /// Every value of choice `s` as its row names them, and the place of
    /// the one set: the same place `apply` steps from.
    fn options(&self, s: &Setting) -> Option<(Vec<String>, usize)> {
        fn at<T: PartialEq>(all: &[T], now: &T, or: usize) -> usize {
            all.iter().position(|v| v == now).unwrap_or(or)
        }
        let st = &self.state;
        let words = |v: &[&str]| v.iter().map(|w| w.to_string()).collect::<Vec<_>>();
        Some(match s {
            Setting::DarkTime => (
                DARK_TIMES.iter().map(|&t| pages::dark_label(t)).collect(),
                at(DARK_TIMES, &st.dark_secs, 1),
            ),
            Setting::DarkWifi => (
                DARK_WIFI
                    .iter()
                    .map(|&t| pages::dark_wifi_label(t))
                    .collect(),
                at(DARK_WIFI, &st.dark_wifi, 0),
            ),
            Setting::LockAfter => (
                LOCK_AFTERS
                    .iter()
                    .map(|&t| pages::lock_after_label(t))
                    .collect(),
                at(LOCK_AFTERS, &st.lock_after, 2),
            ),
            Setting::Output if st.outputs.len() > 1 => (
                st.outputs.iter().map(|o| o.label.clone()).collect(),
                st.outputs
                    .iter()
                    .position(|o| o.name == st.output)
                    .unwrap_or(0),
            ),
            Setting::Layout => {
                let all = [Layout::Grid, Layout::List, Layout::Row];
                (words(&all.map(Layout::label)), at(&all, &st.layout, 0))
            }
            Setting::Sort => {
                let all = [Sort::Default, Sort::Name, Sort::Installed];
                (words(&all.map(Sort::label)), at(&all, &st.sort, 0))
            }
            Setting::Wallpaper => {
                let all = pages::wallpapers(st.own_picture);
                let names = all.iter().map(|w| pages::wallpaper_label(w).to_string());
                (names.collect(), at(&all, &st.wallpaper.as_str(), 0))
            }
            Setting::Clock => (words(&["12 h", "24 h"]), st.clock_24h as usize),
            Setting::GroveMode => (
                words(&pages::GROVE_MODES),
                (st.ports.grove_i2c == Some(true)) as usize,
            ),
            Setting::AppIcon(file) => {
                let now = self.app(file).map(|a| a.icon.clone()).unwrap_or_default();
                let all = std::iter::once("").chain(APP_ICONS.iter().copied());
                let pos = APP_ICONS
                    .iter()
                    .position(|i| *i == now)
                    .map_or(0, |i| i + 1);
                (all.map(pages::icon_label).collect(), pos)
            }
            Setting::AppRoot(file) => {
                use gh0st_core::root::Mode;
                let all = [Mode::Never, Mode::Ask, Mode::Always];
                let now = self.app(file).map_or(Mode::Ask, |a| a.root);
                (words(&all.map(Mode::label)), at(&all, &now, 1))
            }
            Setting::HotspotSecurity => {
                let all = hotspot::Security::ALL;
                (
                    words(&all.map(|s| s.label())),
                    at(&all, &st.hotspot.security, 0),
                )
            }
            Setting::Dns => (
                words(&["Automatic", "Custom"]),
                !st.nm.dns.is_empty() as usize,
            ),
            Setting::ConnMethod => (
                words(&["Automatic", "Manual"]),
                self.open_conn()?.manual as usize,
            ),
            Setting::ConnMac => (
                net::MACS.iter().map(|m| m.1.to_string()).collect(),
                net::mac_index(&self.open_conn()?.mac),
            ),
            Setting::UpdateChannel => (
                words(&["Stable", "Edge"]),
                (st.updates.channel == "edge") as usize,
            ),
            _ => return None,
        })
    }

    /// Place `n` of the full list was picked: apply it as a step to it.
    fn picked(&mut self, n: usize, cx: &mut Cx) {
        let Some((s, now)) = self.picking.take() else {
            return;
        };
        if n == now {
            return;
        }
        self.pick_to = Some(n);
        self.apply(&s, n as i32 - now as i32, cx);
        self.pick_to = None;
    }

    /// The place after `i` among `n`: the one picked from the full list,
    /// else one step by `d`.
    fn to(&self, i: usize, d: i32, n: usize) -> usize {
        match self.pick_to {
            Some(t) if t < n => t,
            _ => cycle(i, d, n),
        }
    }

    /// Changes one setting. `d` is the step for a choice or level, 0 for a
    /// toggle.
    fn apply(&mut self, s: &Setting, d: i32, cx: &mut Cx) {
        match s {
            Setting::Brightness => {
                if let Some(bl) = &self.backlight {
                    let raw = bl.step(bl.level(), d >= 0);
                    let _ = bl.set(raw);
                    cx.settings().set_int(key::BRIGHTNESS, raw as i64);
                }
            }
            Setting::DarkTime => {
                let i = DARK_TIMES
                    .iter()
                    .position(|&t| t == self.state.dark_secs)
                    .unwrap_or(1);
                let next = DARK_TIMES[self.to(i, d, DARK_TIMES.len())];
                cx.settings().set_int(key::DARK_TIME, next);
            }
            Setting::Volume => {
                let v = (self.state.volume.unwrap_or(50) as i32 + d.signum() * config::VOLUME_STEP)
                    .clamp(0, 100) as u8;
                let arg = format!("{v}%");
                self.run(cx, NetJob::Ignore, &["wpctl", "set-volume", SINK, &arg]);
                cx.settings().set_int(key::VOLUME, v as i64);
                self.state.volume = Some(v);
            }
            Setting::Output => {
                let all = &self.state.outputs;
                if all.len() > 1 {
                    let i = all
                        .iter()
                        .position(|o| o.name == self.state.output)
                        .unwrap_or(0);
                    let next = all[self.to(i, d, all.len())].name.clone();
                    let argv = ["pactl", "set-default-sink", &next];
                    self.run(cx, NetJob::SetOutput, &argv);
                    self.state.output = next;
                } else {
                    cx.toast("Pair a Bluetooth speaker to play there");
                }
            }
            Setting::Mute => {
                let muted = !self.state.muted;
                let flag = if muted { "1" } else { "0" };
                self.run(cx, NetJob::Ignore, &["wpctl", "set-mute", SINK, flag]);
                self.state.muted = muted;
            }
            Setting::Layout => {
                let l = self.state.layout.step(if d == 0 { 1 } else { d });
                cx.settings().set_str(key::HOME_LAYOUT, l.config_name());
            }
            Setting::Sort => {
                let o = self.state.sort.step(if d == 0 { 1 } else { d });
                cx.settings().set_str(key::HOME_SORT, o.config_name());
            }
            Setting::Palette => {
                let all = palettes(cx);
                let i = all
                    .iter()
                    .position(|p| p.name == self.state.palette)
                    .unwrap_or(0);
                let p = all[self.to(i, d, all.len())];
                // The SDK follows this key, so the new palette shows at once.
                cx.settings().set_str(key::PALETTE, p.name);
            }
            Setting::Wallpaper => {
                let all = crate::model::pages::wallpapers(self.state.own_picture);
                let i = all
                    .iter()
                    .position(|w| *w == self.state.wallpaper)
                    .unwrap_or(0);
                cx.settings()
                    .set_str(key::WALLPAPER, all[self.to(i, d, all.len())]);
            }
            Setting::Animations => {
                cx.settings()
                    .set_bool(key::ANIMATIONS, !self.state.animations);
            }
            Setting::ClipboardKeep => {
                cx.settings()
                    .set_bool(key::CLIPBOARD_KEEP, !self.state.clipboard_keep);
            }
            Setting::LockMedia => {
                cx.settings()
                    .set_bool(key::LOCK_MEDIA, !self.state.lock_media);
            }
            Setting::DriveAutomount => {
                cx.settings()
                    .set_bool(key::DRIVE_AUTOMOUNT, !self.state.drive_automount);
            }
            Setting::RecentRemember => {
                cx.settings()
                    .set_bool(key::RECENT_REMEMBER, !self.state.recent_remember);
            }
            Setting::Sounds => {
                cx.settings().set_bool(key::SOUNDS, !self.state.sounds);
            }
            Setting::Clock => {
                let h24 = !self.state.clock_24h;
                cx.settings()
                    .set_str(key::CLOCK, if h24 { "24h" } else { "12h" });
            }
            Setting::AppShown(file) => {
                let shown = self.app(file).is_some_and(|a| a.shown);
                cx.settings().set_int(&apps::stock_key(file), !shown as i64);
            }
            Setting::AppIcon(file) => {
                let key = apps::app_key(file, "icon");
                let now = self.app(file).map(|a| a.icon.clone()).unwrap_or_default();
                // Its own icon first, then the symbols.
                let pos = APP_ICONS
                    .iter()
                    .position(|i| *i == now)
                    .map_or(0, |i| i + 1);
                let next = self.to(pos, d, APP_ICONS.len() + 1);
                match next.checked_sub(1) {
                    Some(i) => cx.settings().set_str(&key, APP_ICONS[i]),
                    None => cx.settings().remove(&key),
                }
            }
            Setting::AppBackground(file) => {
                let on = !self.app(file).is_some_and(|a| a.background);
                cx.settings().set_bool(&apps::background_key(file), on);
                if on {
                    cx.toast("Runs on when you leave it; it may draw over the screen");
                }
            }
            // Root's list, behind the password: no program of the user can
            // take an app out of its sandbox.
            Setting::AppIsolate(file) => {
                let on = !self.app(file).is_some_and(|a| a.isolation.sandbox);
                let stem = file.strip_suffix(".desktop").unwrap_or(file).to_string();
                let done = if on {
                    "Isolated from the next time it opens"
                } else {
                    "Off from the next time it opens: it can reach all your files"
                };
                self.helper(
                    cx,
                    &["isolation", &stem, if on { "on" } else { "off" }],
                    done,
                );
            }
            Setting::AppNetwork(file) | Setting::AppCamera(file) | Setting::AppMic(file) => {
                let (leaf, now) = match (s, self.app(file).map(|a| a.isolation.grants)) {
                    (Setting::AppNetwork(_), g) => ("network", g.is_none_or(|g| g.network)),
                    (Setting::AppCamera(_), g) => ("camera", g.is_none_or(|g| g.camera)),
                    (_, g) => ("mic", g.is_none_or(|g| g.mic)),
                };
                cx.settings().set_bool(&apps::app_key(file, leaf), !now);
                cx.toast("Counts from the next time it opens");
            }
            Setting::AppInput(file) => {
                let on = !self.app(file).is_some_and(|a| a.isolation.grants.input);
                cx.settings().set_bool(&apps::app_key(file, "input"), on);
                cx.toast(if on {
                    "Input methods from its next open"
                } else {
                    "Counts from the next time it opens"
                });
            }
            Setting::AppKeyboard(file) => {
                let on = !self.app(file).is_some_and(|a| a.isolation.grants.keyboard);
                cx.settings().set_bool(&apps::app_key(file, "keyboard"), on);
                cx.toast(if on {
                    "Reads every key from next open"
                } else {
                    "Counts from the next time it opens"
                });
            }
            // Root's list, behind the password, as Isolation.
            Setting::AppNetTools(file) => {
                let on = !self.app(file).is_some_and(|a| a.isolation.grants.nettools);
                let stem = file.strip_suffix(".desktop").unwrap_or(file).to_string();
                let done = if on {
                    "Network tools on, from its next start"
                } else {
                    "Network tools off"
                };
                self.helper(
                    cx,
                    &["nettools", &stem, if on { "on" } else { "off" }],
                    done,
                );
            }
            // Root's two lists. Ask by default: the password once per run.
            // Never blocks at once; ask from never, and always, take a
            // warning and the password. Down from always needs neither.
            Setting::AppRoot(file) => {
                use gh0st_core::root::Mode;
                const ALL: [Mode; 3] = [Mode::Never, Mode::Ask, Mode::Always];
                let now = self.app(file).map_or(Mode::Ask, |a| a.root);
                let i = ALL.iter().position(|&m| m == now).unwrap_or(1);
                let next = ALL[self.to(i, if d == 0 { 1 } else { d }, ALL.len())];
                let stem = file.strip_suffix(".desktop").unwrap_or(file).to_string();
                match (now, next) {
                    (_, Mode::Never) => self.helper(
                        cx,
                        &["root", &stem, "never"],
                        "Root access: never. Its sudo fails",
                    ),
                    (Mode::Always, Mode::Ask) => self.helper(
                        cx,
                        &["root", &stem, "ask"],
                        "Root access: asks once each run",
                    ),
                    (_, m) => {
                        let (title, line) = if m == Mode::Always {
                            (ROOT_ALWAYS_TITLE, ROOT_ALWAYS_WARNING)
                        } else {
                            (ROOT_TITLE, ROOT_WARNING)
                        };
                        self.ask(
                            Dialog::Confirm {
                                title: title.into(),
                                line: line.into(),
                                yes: "allow",
                                no: "cancel",
                            },
                            Ask::RootAccess(file.clone(), m),
                        );
                    }
                }
            }
            Setting::AppPinned(file) => {
                let name = self.app(file).map(|a| a.name.clone()).unwrap_or_default();
                match apps::toggle_pin(file) {
                    Ok((_, true)) => cx.toast(&format!("Pinned {name}")),
                    Ok((_, false)) => cx.toast(&format!("Unpinned {name}")),
                    Err(e) => {
                        cx.toast_tone(Tone::Critical, &format!("Couldn't save the pins: {e}"))
                    }
                }
            }
            Setting::LockPassword => {
                let on = self.state.lock_password;
                cx.settings().set_bool(key::LOCK_PASSWORD, !on);
            }
            Setting::DarkWifi => {
                let i = DARK_WIFI
                    .iter()
                    .position(|&t| t == self.state.dark_wifi)
                    .unwrap_or(0);
                let next = DARK_WIFI[self.to(i, d, DARK_WIFI.len())];
                cx.settings()
                    .set_int(key::DARK_WIFI_OFF, next.unwrap_or(-1));
            }
            Setting::UsbPower => {
                let on = self.state.usb_power == Some(true);
                let done = if on {
                    "USB power saving off"
                } else {
                    "USB power saving on"
                };
                self.helper(cx, &["usb-power", if on { "off" } else { "on" }], done);
            }
            Setting::Ext5v => {
                let on = self.state.ports.ext_5v == Some(true);
                if self.ports.set_ext_5v(!on).is_err() {
                    cx.toast_tone(Tone::Critical, "Couldn't switch Ext 5V");
                }
            }
            Setting::Grove5v => {
                let on = self.state.ports.grove_5v == Some(true);
                if self.ports.set_grove_5v(!on).is_err() {
                    cx.toast_tone(Tone::Critical, "Couldn't switch Grove 5V");
                }
            }
            Setting::GroveMode => {
                let i2c = self.state.ports.grove_i2c == Some(true);
                if self.ports.set_grove_i2c(!i2c).is_err() {
                    cx.toast_tone(Tone::Critical, "Couldn't switch Grove mode");
                }
            }
            Setting::LockAfter => {
                let i = LOCK_AFTERS
                    .iter()
                    .position(|&t| t == self.state.lock_after)
                    .unwrap_or(2);
                let next = LOCK_AFTERS[self.to(i, d, LOCK_AFTERS.len())];
                cx.settings().set_int(key::LOCK_AFTER, next);
            }
            _ => self.apply_system(s, d, cx),
        }
        self.refresh(cx);
    }

    /// Runs a picked option through the helper, unless it is the one set.
    fn choose(&mut self, cx: &mut Cx, c: Choice, word: &str) {
        let s = &self.state;
        let call = match c {
            Choice::GpuMem => {
                if word.parse().ok().map(GpuMem::Set) == Some(s.gpu_mem) {
                    return;
                }
                let mut call =
                    HelperCall::new(&["gpu-mem", word], format!("GPU memory: {word} MB"));
                call.restart = true;
                call
            }
            Choice::CpuMode => {
                let Some(m) = CpuMode::from_verb(word) else {
                    return;
                };
                if CpuMode::from_governor(&s.governor) == Some(m) {
                    return;
                }
                HelperCall::new(&["cpu", word], format!("CPU mode: {}", m.label()))
            }
            Choice::Logs => {
                let Some(l) = Logs::ALL.into_iter().find(|l| l.verb() == word) else {
                    return;
                };
                if l == s.logs {
                    return;
                }
                HelperCall::new(&["logs", word], format!("Logs: {}", l.label()))
            }
            Choice::Compression => {
                let now = s.swap_comp.as_deref().or(s.swap_comp_running.as_deref());
                if !sysconf::COMPRESSIONS.contains(&word) || now == Some(word) {
                    return;
                }
                let mut call =
                    HelperCall::new(&["swap-comp", word], format!("Compression: {word}"));
                call.restart = true;
                call
            }
            Choice::Swappiness => {
                if word.parse().ok() == s.swappiness {
                    return;
                }
                HelperCall::new(&["swappiness", word], format!("Swappiness: {word}"))
            }
            // Not gated: the SDK follows the key and redraws in it.
            Choice::Palette => {
                if word != s.palette {
                    cx.settings().set_str(key::PALETTE, word);
                }
                return;
            }
        };
        self.helper_call(cx, call);
    }

    /// The app under the cursor on the Apps page.
    fn selected_app(&self) -> Option<&AppRow> {
        self.state.apps.get(self.top().1.selected())
    }

    /// Moves the pin being moved one place, saves, and keeps the cursor on it.
    fn move_pin(&mut self, d: i32, cx: &mut Cx) {
        let Some(file) = self.state.moving.clone() else {
            return;
        };
        let visible: Vec<String> = self.state.apps.iter().map(|a| a.file.clone()).collect();
        if let Some(pins) = apps::move_pin(&apps::load_pins(), &visible, &file, d) {
            let _ = apps::save_pins(&pins);
            self.refresh(cx);
            if let Some(i) = self.state.apps.iter().position(|a| a.file == file) {
                self.place_mut().list.select(i);
                self.refresh(cx);
            }
        }
    }

    /// Puts app `file` in home folder `name`, none when empty, and goes
    /// back to the app's page. Home groups by this name alone: no list of
    /// folders to keep.
    fn set_folder(&mut self, cx: &mut Cx, file: &str, name: &str) {
        let key = apps::folder_key(file);
        let name = name.trim();
        if name.is_empty() {
            cx.settings().remove(&key);
            cx.toast("On home, in no folder");
        } else {
            cx.settings().set_str(&key, name);
            cx.toast(&format!("In {name} on home"));
        }
        self.stack
            .retain(|(p, _)| !matches!(p, PageId::AppFolder(_)));
        self.refresh(cx);
    }

    fn app(&self, file: &str) -> Option<&AppRow> {
        self.state.apps.iter().find(|a| a.file == file)
    }

    /// Wi-Fi, Bluetooth and system settings, which go through helpers.
    fn apply_system(&mut self, s: &Setting, d: i32, cx: &mut Cx) {
        match s {
            Setting::WifiRadio => {
                let on = self.state.wifi_on;
                self.state.wifi_on = !on;
                let arg = if on { "off" } else { "on" };
                self.run(cx, NetJob::SetRadio(!on), &["nmcli", "radio", "wifi", arg]);
            }
            Setting::Bluetooth => {
                // BlueZ may have come up since Settings looked.
                self.bt_open(cx);
                let on = self.state.bt_on;
                self.state.bt_on = !on;
                if !on && let Some(mark) = &self.bt_mark {
                    rfkill::mark_borrowed(mark, false);
                }
                // Stock boots with the radio blocked. The session ACL
                // usually allows the unblock; the helper covers the rest.
                let blocked = !on && (self.radios)(rfkill::Radio::Bluetooth, false).is_err();
                if blocked {
                    let argv = ["pkexec", HELPER, "rfkill", "bluetooth", "on"];
                    self.run(cx, NetJob::BtUnblock, &argv);
                } else if on {
                    // Off is the block, not the power: systemd-rfkill keeps
                    // it across boots.
                    if let Some(b) = self.bt.as_mut() {
                        b.power(false);
                    }
                    if (self.radios)(rfkill::Radio::Bluetooth, true).is_err() {
                        let argv = ["pkexec", HELPER, "rfkill", "bluetooth", "off"];
                        self.run(cx, NetJob::BtBlock, &argv);
                    }
                } else if let Some(b) = self.bt.as_mut() {
                    b.power(true);
                }
            }
            Setting::NetworkTime => {
                let arg = if self.state.network_time {
                    "false"
                } else {
                    "true"
                };
                self.run(cx, NetJob::TimeSet(None), &["timedatectl", "set-ntp", arg]);
            }
            Setting::ConnAuto => {
                if let Some(c) = self.open_conn() {
                    let v = if c.autoconnect { "no" } else { "yes" };
                    self.modify(cx, &c, &[("connection.autoconnect", v)], false);
                    self.update_conn(|c| c.autoconnect = !c.autoconnect);
                }
            }
            // Custom asks for the servers first, offering one to start
            // from; Automatic goes back to each network's.
            Setting::Dns if self.state.nm.dns.is_empty() => self.ask_dns("1.1.1.1"),
            Setting::Dns => self.set_dns(cx, ""),
            Setting::ConnMethod => {
                if let Some(c) = self.open_conn() {
                    if c.manual {
                        let props = [
                            ("ipv4.method", "auto"),
                            ("ipv4.addresses", ""),
                            ("ipv4.gateway", ""),
                        ];
                        self.modify(cx, &c, &props, true);
                        self.update_conn(|c| {
                            c.manual = false;
                            c.address.clear();
                            c.gateway.clear();
                        });
                    } else if c.current.is_empty() {
                        // Manual needs an address; ask for one.
                        self.ask_conn_field(&c, ConnField::Address);
                    } else {
                        // Keep what DHCP gave, now fixed.
                        let gw = self
                            .state
                            .ifaces
                            .iter()
                            .find(|i| i.connection == c.name)
                            .map(|i| i.gateway.clone())
                            .unwrap_or_default();
                        let props = [
                            ("ipv4.method", "manual"),
                            ("ipv4.addresses", c.current.as_str()),
                            ("ipv4.gateway", gw.as_str()),
                        ];
                        self.modify(cx, &c, &props, true);
                        self.update_conn(|x| {
                            x.manual = true;
                            x.address = c.current.clone();
                            x.gateway = gw.clone();
                        });
                    }
                }
            }
            Setting::ConnMac => {
                if let Some(c) = self.open_conn() {
                    let i = net::mac_index(&c.mac);
                    let (next, _) = net::MACS[self.to(i, d, net::MACS.len())];
                    // Custom: an address the user types, or the random one
                    // offered, kept as it is and never changed.
                    if next == net::CUSTOM {
                        self.ask_conn_field(&c, ConnField::Mac);
                        return;
                    }
                    let prop = if c.wifi {
                        "802-11-wireless.cloned-mac-address"
                    } else {
                        "802-3-ethernet.cloned-mac-address"
                    };
                    self.modify(cx, &c, &[(prop, next)], true);
                    self.update_conn(|c| c.mac = next.to_string());
                }
            }
            Setting::Ssh => {
                let (arg, done) = if self.state.ssh {
                    ("off", "SSH off")
                } else {
                    ("on", "SSH on")
                };
                self.helper(cx, &["ssh", arg], done);
            }
            Setting::SendHostname => {
                let (arg, done) = match self.state.nm.send_hostname {
                    true => ("off", "The device name stays private"),
                    false => ("on", "Networks see the device name"),
                };
                self.helper(cx, &["dhcp-hostname", arg], done);
            }
            Setting::Ip6Privacy => {
                let (arg, done) = match self.state.nm.ip6_privacy {
                    true => ("off", "IPv6 privacy off"),
                    false => ("on", "IPv6 privacy on"),
                };
                self.helper(cx, &["ip6-privacy", arg], done);
            }
            Setting::UpdateDaily => {
                let on = self.state.update_daily.unwrap_or(true);
                let (arg, done) = if on {
                    ("off", "Daily checks off")
                } else {
                    ("on", "Checks daily")
                };
                self.helper(cx, &["update-auto", arg], done);
            }
            Setting::UpdateChannel => {
                if self.state.updates.channel == "edge" {
                    self.helper(cx, &["update-channel", "stable"], "Stable channel");
                } else {
                    self.ask(
                        Dialog::Confirm {
                            title: "Switch to Edge?".into(),
                            line: "Edge gets every test build. Things may break.".into(),
                            yes: "switch",
                            no: "cancel",
                        },
                        Ask::EdgeChannel,
                    );
                }
            }
            Setting::WifiPowersave => {
                let (arg, done) = match self.state.nm.wifi_powersave {
                    true => ("off", "Power saving off"),
                    false => ("on", "Power saving on"),
                };
                self.helper(cx, &["wifi-powersave", arg], done);
            }
            Setting::Hotspot => {
                let h = &mut self.state.hotspot;
                if h.busy.is_some() {
                    return;
                }
                let on = !h.on;
                h.busy = Some(if on {
                    "Starting\u{2026}"
                } else {
                    "Stopping\u{2026}"
                });
                let (arg, done) = match on {
                    true => ("on", "Hotspot on. Wi-Fi is off while it runs"),
                    false => ("off", "Hotspot off"),
                };
                self.helper(cx, &["hotspot", arg], done);
            }
            Setting::HotspotSecurity => {
                let all = hotspot::Security::ALL;
                let now = all.iter().position(|s| *s == self.state.hotspot.security);
                let next = all[self.to(now.unwrap_or(0), d, all.len())];
                let done = format!("Security: {}", next.label());
                self.helper(cx, &["hotspot", "security", next.verb()], &done);
            }
            _ => cx.toast("Not available yet"),
        }
    }

    /// The hotspot's profile, and while it runs, its clients.
    fn query_hotspot(&mut self, cx: &mut Cx) {
        let argv = [
            "nmcli",
            "-s",
            "-t",
            "-f",
            "802-11-wireless.ssid,802-11-wireless-security.psk,802-11-wireless-security.key-mgmt",
            "connection",
            "show",
            hotspot::CONN,
        ];
        self.run(cx, NetJob::HotspotQuery, &argv);
        if self.state.hotspot.on {
            let argv = ["iw", "dev", hotspot::IFACE, "station", "dump"];
            self.run(cx, NetJob::Stations, &argv);
        } else {
            self.state.hotspot.clients = None;
        }
    }

    fn run_command(&mut self, c: Command, cx: &mut Cx) {
        match c {
            Command::Restart => self.ask(
                Dialog::Confirm {
                    title: "Restart?".into(),
                    line: "Open apps close first.".into(),
                    yes: "restart",
                    no: "cancel",
                },
                Ask::Confirm(c),
            ),
            Command::Join(ssid) => self.join(ssid, cx),
            // The shell brings Updates up over Settings, and Settings back
            // when it closes.
            Command::OpenUpdates => cx.open("update"),
            Command::DnsServers => {
                let now = self.state.nm.dns.replace(',', ", ");
                self.ask_dns(&now);
            }
            Command::SetDefault(i, file) => {
                if let Some(c) = gh0st_core::handlers::CATEGORIES.get(i) {
                    match c.set(&gh0st_core::handlers::list_path(), &file) {
                        Ok(()) => {
                            self.back(cx);
                        }
                        Err(e) => cx.toast_tone(Tone::Critical, &e.to_string()),
                    }
                }
            }
            Command::ResetDefault(i) => {
                if let Some(c) = gh0st_core::handlers::CATEGORIES.get(i)
                    && let Err(e) = c.reset(&gh0st_core::handlers::list_path())
                {
                    cx.toast_tone(Tone::Critical, &e.to_string());
                }
            }
            Command::SetPicture(name) => {
                let Some(src) = crate::wallpaper::pictures_dir().map(|d| d.join(&name)) else {
                    return;
                };
                let me = std::env::current_exe().unwrap_or_else(|_| "gh0st-settings".into());
                let (me, src) = (me.to_string_lossy(), src.to_string_lossy());
                self.run(cx, NetJob::Wallpaper, &[&me, "--import-wallpaper", &src]);
            }
            Command::HotspotName => self.ask(
                Dialog::Text {
                    title: "Hotspot name".into(),
                    placeholder: "1 to 32 characters",
                    text: self.state.hotspot.name.clone().unwrap_or_default(),
                    masked: false,
                    secret: false,
                },
                Ask::HotspotName,
            ),
            Command::HotspotPassword => self.ask(
                Dialog::Text {
                    title: "Hotspot password".into(),
                    placeholder: "8 or more, no spaces",
                    text: String::new(),
                    masked: true,
                    secret: true,
                },
                Ask::HotspotPassword,
            ),
            Command::JoinHidden => self.ask(
                Dialog::Text {
                    title: "Hidden network".into(),
                    placeholder: "Network name",
                    text: String::new(),
                    masked: false,
                    secret: false,
                },
                Ask::HiddenName,
            ),
            Command::BtScan => {
                let Some(b) = self.bt.as_mut().filter(|b| b.powered()) else {
                    cx.toast("Turn Bluetooth on first");
                    return;
                };
                if !b.scanning() {
                    b.scan(true);
                    self.bt_scan = Some(cx.after(SCAN_MS));
                    self.bt_sync();
                    self.refresh(cx);
                }
            }
            Command::Device(mac) => self.bt_enter(mac, cx),
            Command::ConnEdit(field) => {
                if let Some(c) = self.open_conn() {
                    self.ask_conn_field(&c, field);
                }
            }
            Command::ConnUp => {
                if let Some(c) = self.open_conn() {
                    let argv = ["nmcli", "--wait", "30", "connection", "up", &c.name];
                    self.run(cx, NetJob::ConnUp(c.name.clone()), &argv);
                    cx.toast("Reconnecting\u{2026}");
                }
            }
            Command::ClearRecent => {
                if self.pressed_again(&Act::Run(Command::ClearRecent)) {
                    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
                    match home.map(|h| gh0st_core::recent::clear(&h)) {
                        Some(Ok(())) => {
                            self.state.recent_count = 0;
                            cx.toast_tone(Tone::Ok, "Recent files cleared");
                        }
                        Some(Err(e)) => cx.toast_tone(Tone::Critical, &e.to_string()),
                        None => {}
                    }
                }
            }
            Command::ConnForget => {
                if let Some(c) = self.open_conn()
                    && self.pressed_again(&Act::Run(Command::ConnForget))
                {
                    let argv = ["nmcli", "connection", "delete", "id", &c.name];
                    self.run(cx, NetJob::ConnDelete(c.name.clone()), &argv);
                }
            }
            Command::SetZone(zone) => {
                // Before the full list arrives, timedatectl checks the name.
                if self.state.zones.is_empty() || self.state.zones.contains(&zone) {
                    let argv = ["timedatectl", "set-timezone", &zone];
                    self.run(cx, NetJob::TimeSet(Some(zone.clone())), &argv);
                    self.state.zone = zone;
                    if self.embed.is_some() {
                        self.finish_pending = true;
                    } else {
                        self.stack
                            .retain(|(p, _)| !matches!(p, PageId::TimeZone(_)));
                    }
                    self.refresh(cx);
                }
            }
            Command::Password => self.ask(
                Dialog::Text {
                    title: "Current password".into(),
                    placeholder: "Password",
                    text: String::new(),
                    masked: true,
                    secret: true,
                },
                Ask::PasswordCurrent,
            ),
            Command::SkipCountry => self.finish_soon(cx),
            Command::SetCountry(cc) => {
                let change = self.state.country.as_deref() != Some(cc.as_str());
                if change {
                    let name = self
                        .state
                        .countries
                        .iter()
                        .find(|(c, _)| *c == cc)
                        .map_or_else(|| cc.clone(), |(_, n)| n.clone());
                    let mut call =
                        HelperCall::new(&["regdom", &cc], format!("Wi-Fi country: {name}"));
                    // Setup goes on; the country applies from the next boot.
                    call.restart = self.embed.is_none();
                    self.helper_call(cx, call);
                }
                match (&self.embed, change) {
                    (Some(_), true) => self.finish_pending = true,
                    (Some(_), false) => self.finish(cx),
                    (None, _) => {
                        self.stack.retain(|(p, _)| *p != PageId::Country);
                        self.leave_search();
                    }
                }
                self.refresh(cx);
            }
            Command::Choose(c, word) => {
                self.stack.retain(|(p, _)| !matches!(p, PageId::Choose(_)));
                self.choose(cx, c, &word);
                self.refresh(cx);
            }
            Command::SetAppFolder(file, name) => self.set_folder(cx, &file, &name),
            // A new folder: the field starts empty.
            Command::AppFolder(file) => {
                let name = self.app(&file).map(|a| a.name.clone()).unwrap_or_default();
                self.ask(
                    Dialog::Text {
                        title: format!("Folder for {name}"),
                        placeholder: "Name, empty for none",
                        text: String::new(),
                        masked: false,
                        secret: false,
                    },
                    Ask::AppFolder(file),
                );
            }
            Command::DeviceName => self.ask(
                Dialog::Text {
                    title: "Device name".into(),
                    placeholder: "Letters, digits and hyphens",
                    text: self.state.hostname.clone(),
                    masked: false,
                    secret: false,
                },
                Ask::DeviceName,
            ),
            Command::SetTime => self.ask(
                Dialog::Text {
                    title: "Date and time".into(),
                    placeholder: "2026-11-21 14:32",
                    text: self.state.now.clone(),
                    masked: false,
                    secret: false,
                },
                Ask::DateTime,
            ),
            Command::SwapSize => self.ask(
                Dialog::Text {
                    title: "Swap size".into(),
                    placeholder: "MB, 0 for off",
                    text: self
                        .state
                        .swap_shown()
                        .map_or_else(String::new, |n| n.to_string()),
                    masked: false,
                    secret: false,
                },
                Ask::Swap,
            ),
        }
    }

    fn ask(&mut self, d: Dialog, a: Ask) {
        self.dialog = Some((d, a));
    }

    /// The answer won't do: the same dialog again, with what was typed
    /// (never a password) and `why` under the field (design.md, Text input).
    fn reject(&mut self, cx: &mut Cx, why: &str, ask: Ask, typed: &str) {
        let Some(mut d) = self.answering.take() else {
            return fail(cx, why);
        };
        if let Dialog::Text { text, secret, .. } = &mut d {
            *text = if *secret {
                String::new()
            } else {
                typed.to_string()
            };
        }
        self.dialog_error = Some(why.to_string());
        self.ask(d, ask);
    }

    /// Hands a dialog the page wants to the SDK, once.
    fn flush(&mut self, cx: &mut Cx) {
        let Some((d, _)) = self.dialog.as_ref().filter(|_| !self.asked) else {
            return;
        };
        self.asked = true;
        let mut sd = model::sdk_dialog(d);
        if let Some(why) = self.dialog_error.take() {
            sd = sd.error(&why);
        }
        cx.ask(ASK, sd);
    }

    fn answered(&mut self, mut text: String, ask: Ask, cx: &mut Cx) {
        match ask {
            Ask::Confirm(Command::Restart) => {
                self.helper(cx, &["power", "reboot"], "Restarting\u{2026}");
                cx.toast("Restarting\u{2026}");
            }
            Ask::BtConfirm => {
                if let Some(b) = self.bt.as_mut() {
                    b.answer(true);
                }
            }
            Ask::BtPasskey => match text.trim().parse::<u32>() {
                Ok(code) if code <= 999_999 => {
                    if let Some(b) = self.bt.as_mut() {
                        b.passkey(code);
                    }
                }
                _ => self.reject(cx, "Six digits", Ask::BtPasskey, &text),
            },
            Ask::Confirm(_) => {}
            Ask::EdgeChannel => self.helper(cx, &["update-channel", "edge"], "Edge: every build"),
            Ask::RootAccess(file, m) => {
                let stem = file.strip_suffix(".desktop").unwrap_or(&file).to_string();
                let done = if m == gh0st_core::root::Mode::Always {
                    "Root access: always, no password"
                } else {
                    "Root access: asks once each run"
                };
                self.helper(cx, &["root", &stem, m.word()], done);
            }
            Ask::SharePassword(name) => {
                let mut input = format!("{text}\n");
                self.run_with(
                    cx,
                    NetJob::VerifyShare(name),
                    &["pkexec", HELPER, "verify-password"],
                    input.as_bytes(),
                );
                wipe(&mut input);
            }
            Ask::WifiPassword(ssid) => {
                let argv = [
                    "nmcli", "--wait", "45", "--ask", "device", "wifi", "connect", &ssid,
                ];
                self.connect(cx, &ssid, &argv, false, Some(&mut text));
            }
            Ask::CodeJoin => self.code_radio(cx),
            Ask::CodeSave => {
                let Some(h) = &mut self.code else {
                    return;
                };
                let end = h.join.save().map(|()| "Saved");
                self.code_end(cx, end);
            }
            Ask::HiddenName if !text.is_empty() => self.ask(
                Dialog::Text {
                    title: format!("Join \u{201c}{text}\u{201d}"),
                    placeholder: "Password, empty if open",
                    text: String::new(),
                    masked: true,
                    secret: true,
                },
                Ask::HiddenPassword(text.clone()),
            ),
            Ask::HiddenName => {}
            Ask::PasswordCurrent => self.ask(
                Dialog::Text {
                    title: "New password".into(),
                    placeholder: "Password",
                    text: String::new(),
                    masked: true,
                    secret: true,
                },
                Ask::PasswordNew(std::mem::take(&mut text)),
            ),
            Ask::PasswordNew(cur) => self.ask(
                Dialog::Text {
                    title: "New password again".into(),
                    placeholder: "Password",
                    text: String::new(),
                    masked: true,
                    secret: true,
                },
                Ask::PasswordRepeat(cur, std::mem::take(&mut text)),
            ),
            Ask::PasswordRepeat(mut cur, mut new) => {
                let why = if new != text {
                    Some("The passwords differ")
                } else if new.is_empty() {
                    Some("The password is empty")
                } else {
                    None
                };
                if let Some(why) = why {
                    // Both again, from the first: either could be the typo.
                    self.answering = Some(Dialog::Text {
                        title: "New password".into(),
                        placeholder: "Password",
                        text: String::new(),
                        masked: true,
                        secret: true,
                    });
                    self.reject(cx, why, Ask::PasswordNew(std::mem::take(&mut cur)), "");
                } else {
                    // The keyring first, then passwd as the user: it checks
                    // the current password itself, so no root helper can
                    // be asked to set one.
                    let mut input = format!("{cur}\n{new}\n");
                    self.run_with(
                        cx,
                        NetJob::KeyringPrepare,
                        &["gh0st", "keyring", "prepare"],
                        input.as_bytes(),
                    );
                    wipe(&mut input);
                    if let Some((mut a, mut b)) = self.passwd_pending.take() {
                        wipe(&mut a);
                        wipe(&mut b);
                    }
                    self.passwd_pending = Some((cur.clone(), new.clone()));
                }
                wipe(&mut cur);
                wipe(&mut new);
            }
            Ask::Auth(call) => {
                if !text.is_empty() {
                    self.helper_with_password(cx, call, &mut text);
                }
            }
            Ask::AppFolder(file) => self.set_folder(cx, &file, &text),
            Ask::DeviceName => {
                let name = text.trim().to_string();
                if !sysconf::valid_hostname(&name) {
                    self.reject(
                        cx,
                        "Letters, digits and hyphens only",
                        Ask::DeviceName,
                        &name,
                    );
                } else if name != self.state.hostname {
                    let done = format!("Device name: {name}");
                    self.helper(cx, &["hostname", &name], &done);
                }
            }
            Ask::Swap => self.set_swap(cx, text.trim()),
            Ask::Dns => match sysconf::dns_servers(&text) {
                Some(list) if list == self.state.nm.dns => {}
                Some(list) => self.set_dns(cx, &list),
                None => {
                    let why = format!("Up to {} IP addresses", sysconf::DNS_MAX);
                    self.reject(cx, &why, Ask::Dns, &text);
                }
            },
            Ask::HotspotName => {
                let name = text.trim();
                if let Some(why) = hotspot::name_problem(name) {
                    let name = name.to_string();
                    self.reject(cx, why, Ask::HotspotName, &name);
                } else if self.state.hotspot.name.as_deref() != Some(name) {
                    let done = format!("Name: {name}");
                    self.helper(cx, &["hotspot", "name", name], &done);
                }
            }
            Ask::HotspotPassword => match hotspot::password_problem(&text) {
                Some(why) => self.reject(cx, why, Ask::HotspotPassword, ""),
                // The user's own first: the key reaches the device's SSH.
                None => {
                    if let Some(mut old) = self.hotspot_psk.replace(std::mem::take(&mut text)) {
                        wipe(&mut old);
                    }
                    self.ask(Dialog::Password { wrong: false }, Ask::HotspotAuth);
                }
            },
            // Both on stdin, the user's then the new one: never in argv.
            Ask::HotspotAuth => {
                let psk = self.hotspot_psk.take();
                if let (Some(mut psk), false) = (psk, text.is_empty()) {
                    let mut both = format!("{text}\n{psk}");
                    wipe(&mut psk);
                    wipe(&mut text);
                    let call = HelperCall::new(&["hotspot", "password"], "Password saved");
                    self.helper_with_password(cx, call, &mut both);
                }
            }
            Ask::DateTime => {
                let epoch = pages::parse_date_time(&text)
                    .and_then(|(y, mon, d, h, min)| rt::local_epoch(y, mon, d, h, min));
                match epoch {
                    Some(t) => self.helper(cx, &["set-time", &t.to_string()], "Clock set"),
                    None => self.reject(cx, "Type it as 2026-11-21 14:32", Ask::DateTime, &text),
                }
            }
            Ask::ConnField(name, field) => self.set_conn_field(cx, &name, field, &text),
            Ask::HiddenPassword(ssid) => {
                let argv = [
                    "nmcli", "--wait", "45", "--ask", "device", "wifi", "connect", &ssid, "hidden",
                    "yes",
                ];
                let pw = (!text.is_empty()).then_some(&mut text);
                self.connect(cx, &ssid, &argv, false, pw);
            }
        }
        wipe(&mut text);
    }

    /// Takes effect at the next boot, so the helper call offers a restart.
    fn set_swap(&mut self, cx: &mut Cx, text: &str) {
        let max = sysconf::swap_max(&std::fs::read_to_string("/proc/meminfo").unwrap_or_default());
        let mb = text
            .parse::<u32>()
            .ok()
            .filter(|&n| n <= max && text.bytes().all(|b| b.is_ascii_digit()));
        let Some(mb) = mb else {
            return self.reject(cx, &format!("0 to {max} MB"), Ask::Swap, text);
        };
        if Some(mb) == self.state.swap_shown() {
            return;
        }
        let done = if mb == 0 {
            "Swap: off".to_string()
        } else {
            format!("Swap: {mb} MB")
        };
        let mut call = HelperCall::new(&["swap", &mb.to_string()], done);
        call.restart = true;
        self.helper_call(cx, call);
    }

    fn ask_dns(&mut self, text: &str) {
        self.ask(
            Dialog::Text {
                title: "DNS servers".into(),
                placeholder: "1.1.1.1, 9.9.9.9",
                text: text.into(),
                masked: false,
                secret: false,
            },
            Ask::Dns,
        );
    }

    /// `servers` empty takes each network's again.
    fn set_dns(&mut self, cx: &mut Cx, servers: &str) {
        let s = pages::dns_label(servers);
        let arg = if servers.is_empty() { "auto" } else { servers };
        self.helper_call(cx, HelperCall::new(&["dns", arg], format!("DNS: {s}")));
    }

    fn set_conn_field(&mut self, cx: &mut Cx, name: &str, field: ConnField, text: &str) {
        let Some(c) = self.open_conn().filter(|c| c.name == name) else {
            return;
        };
        let v = text.trim().to_string();
        match field {
            ConnField::Address if net::valid_ipv4(&v, true) => {
                let v = if v.contains('/') {
                    v
                } else {
                    format!("{v}/24")
                };
                self.modify(
                    cx,
                    &c,
                    &[("ipv4.method", "manual"), ("ipv4.addresses", &v)],
                    true,
                );
            }
            ConnField::Gateway if v.is_empty() || net::valid_ipv4(&v, false) => {
                self.modify(cx, &c, &[("ipv4.gateway", &v)], true);
            }
            ConnField::Dns => {
                let list: Vec<&str> = v.split([',', ' ']).filter(|s| !s.is_empty()).collect();
                if list.iter().all(|s| net::valid_ipv4(s, false)) {
                    let joined = list.join(",");
                    // Typed servers replace the ones the network offers,
                    // IPv6's too, or those would still answer first.
                    let ignore = if joined.is_empty() { "no" } else { "yes" };
                    self.modify(
                        cx,
                        &c,
                        &[
                            ("ipv4.dns", &joined),
                            ("ipv4.ignore-auto-dns", ignore),
                            ("ipv6.ignore-auto-dns", ignore),
                        ],
                        true,
                    );
                } else {
                    let ask = Ask::ConnField(name.to_string(), field);
                    self.reject(cx, "Not an IPv4 address", ask, &v);
                }
            }
            ConnField::Mac => match net::valid_mac(&v) {
                Some(mac) => {
                    let prop = if c.wifi {
                        "802-11-wireless.cloned-mac-address"
                    } else {
                        "802-3-ethernet.cloned-mac-address"
                    };
                    self.modify(cx, &c, &[(prop, &mac)], true);
                    self.update_conn(|c| c.mac = mac.clone());
                }
                None => {
                    let ask = Ask::ConnField(name.to_string(), field);
                    self.reject(cx, "Six pairs, like 02:1A:2B:3C:4D:5E", ask, &v);
                }
            },
            _ => {
                let ask = Ask::ConnField(name.to_string(), field);
                self.reject(cx, "Not an IPv4 address", ask, &v);
            }
        }
    }

    /// Keys only some pages take. True if the key was used.
    fn page_key(&mut self, k: Key, cx: &mut Cx) -> bool {
        let id = self.top().0.clone();
        match id {
            PageId::Apps if self.state.moving.is_some() => match k {
                Key::Up | Key::Down => {
                    self.move_pin(if k == Key::Up { -1 } else { 1 }, cx);
                    true
                }
                Key::Enter | Key::Char('m') => {
                    self.state.moving = None;
                    self.refresh(cx);
                    true
                }
                // A digit would open another app's page mid-move.
                _ => true,
            },
            PageId::Apps if k == Key::Char('m') => {
                match self.selected_app().filter(|a| a.pinned) {
                    Some(a) => {
                        self.state.moving = Some(a.file.clone());
                        self.refresh(cx);
                        cx.toast("Up and Down move it; Enter when done");
                    }
                    None => cx.toast("Pin an app to move it"),
                }
                true
            }
            PageId::Wifi if k == Key::Right => {
                let Some((Act::Run(Command::Join(ssid)), _)) = self.selected_act() else {
                    return false;
                };
                let known = self.state.profiles.contains(&ssid);
                if known {
                    self.query_conn(cx, &ssid);
                    self.stack.push((PageId::Conn(ssid), Place::new()));
                    self.refresh(cx);
                }
                known
            }
            PageId::Hotspot if k == Key::Char('u') => {
                self.query_hotspot(cx);
                true
            }
            PageId::Wifi if k == Key::Char('u') => {
                if !self.state.wifi_on {
                    cx.toast("Wi-Fi is off");
                } else {
                    // One scan at a time: presses don't stack waits.
                    if !self.jobs.values().any(|(k, _)| *k == NetJob::List) {
                        self.query_net(cx, true);
                    }
                    cx.toast("Scanning\u{2026}");
                }
                true
            }
            PageId::Wifi if k == Key::Backspace => {
                let Some((act, _)) = self.selected_act() else {
                    return true;
                };
                let (Act::Run(Command::Join(ssid)) | Act::Open(PageId::Conn(ssid))) = &act else {
                    return true;
                };
                if !self.state.profiles.contains(ssid) {
                    cx.toast(&format!("{ssid} is not saved"));
                } else if self.pressed_again(&act) {
                    self.forget(cx, ssid);
                }
                true
            }
            PageId::Bluetooth if k == Key::Char('u') => {
                self.run_command(Command::BtScan, cx);
                true
            }
            PageId::Bluetooth if k == Key::Backspace => {
                if let Some((act @ Act::Run(Command::Device(_)), _)) = self.selected_act() {
                    let Act::Run(Command::Device(mac)) = &act else {
                        return true;
                    };
                    let Some(d) = self.bt_device(mac) else {
                        return true;
                    };
                    // The chip holds first, and is off on a device not paired.
                    if !d.paired {
                        cx.toast(&format!("{} is not paired", d.label()));
                    } else if self.bt.as_mut().is_some_and(|b| b.forget(mac)) {
                        self.bt_sync();
                        self.refresh(cx);
                    } else {
                        cx.toast("One moment");
                    }
                }
                true
            }
            _ => false,
        }
    }

    fn query_sys(&mut self, cx: &mut Cx) {
        let script = "timedatectl show -p Timezone -p NTP; echo SSH=$(systemctl is-active ssh); \
                      echo UPDATES=$(systemctl is-enabled gh0st-update-daily.timer 2>/dev/null)";
        self.run(cx, NetJob::SysQuery, &["sh", "-c", script]);
    }

    fn query_volume(&mut self, cx: &mut Cx) {
        self.run(cx, NetJob::Volume, &["wpctl", "get-volume", SINK]);
        self.run(cx, NetJob::Outputs, &["sh", "-c", output::QUERY]);
    }

    /// Runs the root helper through pkexec.
    fn helper(&mut self, cx: &mut Cx, args: &[&str], done: &str) {
        self.helper_call(cx, HelperCall::new(args, done));
    }

    /// First without a password: within 5 minutes of the last one, or for
    /// an open verb, none is needed. The helper says when it is.
    fn helper_call(&mut self, cx: &mut Cx, call: HelperCall) {
        let mut argv = vec!["pkexec", HELPER];
        argv.extend(call.args.iter().map(String::as_str));
        let job = cx.spawn(&argv);
        self.track(cx, job, NetJob::Helper(call));
    }

    /// The same call again, with the password on stdin.
    fn helper_with_password(&mut self, cx: &mut Cx, call: HelperCall, password: &mut String) {
        let mut argv = vec!["pkexec", HELPER];
        argv.extend(call.args.iter().map(String::as_str));
        let mut input = format!("{password}\n");
        let job = cx.spawn_with_input(&argv, input.as_bytes());
        self.track(cx, job, NetJob::Helper(call));
        wipe(&mut input);
        wipe(password);
    }

    fn ask_password(&mut self, cx: &mut Cx, call: HelperCall, wrong: bool) {
        if self.dialog.is_some() {
            cx.toast("A password is needed");
            return;
        }
        self.ask(Dialog::Password { wrong }, Ask::Auth(call));
    }

    /// Sharing shows a saved password, so it asks for the user's own first.
    fn ask_share(&mut self, name: String, wrong: bool) {
        self.ask(Dialog::Password { wrong }, Ask::SharePassword(name));
    }

    /// The boot files, the governor, the hostname and swap, read directly. The
    /// firmware's GPU memory needs vcgencmd, asked once: it holds until a
    /// restart.
    fn query_advanced(&mut self, cx: &mut Cx) {
        let boot = sysconf::boot_dir();
        let read = |p: &Path| std::fs::read_to_string(p).ok();
        let s = &mut self.state;
        s.gpu_mem =
            read(&boot.join(sysconf::CONFIG)).map_or(GpuMem::Unsupported, |t| sysconf::gpu_mem(&t));
        s.country = read(&boot.join(sysconf::CMDLINE)).and_then(|t| sysconf::regdom(&t));
        s.country_running =
            read(Path::new("/proc/cmdline")).map(|t| sysconf::regdom(&t).unwrap_or_default());
        if s.countries.is_empty() {
            s.countries =
                sysconf::countries(&read(Path::new(sysconf::COUNTRIES)).unwrap_or_default());
        }
        if let Some(cc) = &s.country {
            let tab = read(Path::new(sysconf::ZONE_TAB)).unwrap_or_default();
            s.country_zones = sysconf::zones_for(&tab, cc);
        }
        s.governor = read(Path::new(GOVERNOR))
            .unwrap_or_default()
            .trim()
            .to_string();
        s.usb_power = sysconf::usb_power(Path::new("/sys/bus/usb/devices"));
        s.hostname = read(Path::new("/proc/sys/kernel/hostname"))
            .unwrap_or_default()
            .trim()
            .to_string();
        s.swap_mb =
            read(Path::new(sysconf::swap_backend().dropin())).and_then(|t| sysconf::swap_conf(&t));
        // No zram0 is no swap.
        s.swap_running =
            Some(read(Path::new(sysconf::ZRAM_DISKSIZE)).map_or(0, |t| sysconf::swap_running(&t)));
        s.swap_comp =
            read(Path::new(sysconf::ZRAM_COMP_DROPIN)).and_then(|t| sysconf::comp_from_conf(&t));
        s.swap_comp_running =
            read(Path::new(sysconf::ZRAM_COMP)).and_then(|t| sysconf::comp_algorithms(&t).1);
        s.swappiness = read(Path::new(sysconf::SWAPPINESS_NOW)).and_then(|t| t.trim().parse().ok());
        if !self.gpu_asked {
            self.gpu_asked = true;
            self.run(cx, NetJob::GpuMem, &["vcgencmd", "get_mem", "gpu"]);
        }
    }

    /// After a change that waits for a restart, offer one, unless the
    /// change put things back as they run.
    fn offer_restart(&mut self, cx: &mut Cx) {
        self.query_advanced(cx);
        if self.state.restart_needed() && self.dialog.is_none() {
            self.ask(
                Dialog::Confirm {
                    title: "Restart to apply?".into(),
                    line: "Open apps close first.".into(),
                    yes: "restart",
                    no: "later",
                },
                Ask::Confirm(Command::Restart),
            );
        }
    }

    fn query_conn(&mut self, cx: &mut Cx, name: &str) {
        let argv = ["nmcli", "-t", "connection", "show", name];
        self.run(cx, NetJob::ConnQuery, &argv);
    }

    /// The connection page on top, if that is where Settings is.
    fn open_conn(&self) -> Option<pages::Conn> {
        let PageId::Conn(name) = &self.top().0 else {
            return None;
        };
        self.state.conn.clone().filter(|c| c.name == *name)
    }

    /// Changes the open connection's state at once, so a second quick step
    /// starts from the new value rather than the one nmcli last reported.
    fn update_conn(&mut self, f: impl FnOnce(&mut pages::Conn)) {
        if let Some(c) = self.state.conn.as_mut() {
            f(c);
        }
    }

    /// `nmcli connection modify` with `props` as property, value pairs.
    fn modify(&mut self, cx: &mut Cx, c: &pages::Conn, props: &[(&str, &str)], reconnect: bool) {
        let mut argv = vec!["nmcli", "connection", "modify", c.name.as_str()];
        for (k, v) in props {
            argv.push(k);
            argv.push(v);
        }
        let job = NetJob::ConnModify {
            name: c.name.clone(),
            reconnect,
        };
        self.run(cx, job, &argv);
    }

    fn forget(&mut self, cx: &mut Cx, ssid: &str) {
        let argv = ["nmcli", "connection", "delete", "id", ssid];
        self.run(cx, NetJob::Forget(ssid.to_string()), &argv);
    }

    /// Joins BlueZ, once. Its signals keep the page current from then on.
    fn bt_open(&mut self, cx: &mut Cx) {
        if self.bt.as_ref().is_some_and(|b| !b.dead()) {
            return;
        }
        let b = match self.bt_conn.take() {
            Some(conn) => Bluez::new(conn),
            None => match Bluez::system() {
                Ok(b) => b,
                Err(_) => return,
            },
        };
        if let Some(w) = self.bt_watch.take() {
            cx.unwatch(w);
        }
        self.bt_watch = Some(cx.watch(b.fd()));
        self.bt = Some(b);
    }

    /// The page's Bluetooth state from what BlueZ said: paired devices,
    /// and what the last scan found.
    fn bt_sync(&mut self) {
        let st = &mut self.state;
        let Some(b) = self.bt.as_ref() else {
            st.bt_on = false;
            st.bt_scanning = false;
            st.bt_busy = None;
            st.devices.clear();
            return;
        };
        st.bt_on = b.powered();
        st.bt_scanning = b.scanning();
        st.bt_busy = b.busy().map(|(p, op)| {
            let word = match op {
                Op::Pair => "Pairing\u{2026}",
                Op::Connect => "Connecting\u{2026}",
                Op::Disconnect => "Disconnecting\u{2026}",
                Op::Forget => "Forgetting\u{2026}",
            };
            (p.to_string(), word)
        });
        st.devices = crate::bluez::listed(b.devices())
            .into_iter()
            .map(|d| pages::Device {
                path: d.path.clone(),
                mac: d.address.clone(),
                name: d.name.clone(),
                icon: d.icon.clone(),
                paired: d.paired,
                connected: d.connected,
            })
            .collect();
    }

    /// What BlueZ sent: the page follows, an ended operation says how.
    fn bt_ready(&mut self, cx: &mut Cx) {
        let mut events = Vec::new();
        if let Some(b) = self.bt.as_mut() {
            b.ready(&mut events);
        }
        if events.is_empty() {
            return;
        }
        let (was_on, before) = (self.state.bt_on, self.bt_shown());
        for e in events {
            match e {
                BtEvent::Changed => {}
                BtEvent::Done {
                    op,
                    name,
                    err: None,
                } => {
                    cx.toast(&match op {
                        Op::Pair => format!("Paired with {name}"),
                        Op::Connect => format!("Connected to {name}"),
                        Op::Disconnect => format!("Disconnected {name}"),
                        Op::Forget => format!("Forgot {name}"),
                    });
                    // A speaker come or gone changes where sound plays.
                    self.query_volume(cx);
                }
                BtEvent::Done {
                    name, err: Some(e), ..
                } => fail(cx, &bt::explain(&e, &name)),
                BtEvent::Ask {
                    name,
                    ask: BtAsk::Confirm(code),
                } => self.ask(
                    Dialog::Confirm {
                        title: format!("Pair with {name}?"),
                        line: format!("If it shows {code:06}, pair."),
                        yes: "pair",
                        no: "cancel",
                    },
                    Ask::BtConfirm,
                ),
                BtEvent::Ask {
                    name,
                    ask: BtAsk::Enter,
                } => self.ask(
                    Dialog::Text {
                        title: format!("Code on {name}"),
                        placeholder: "Six digits",
                        text: String::new(),
                        masked: false,
                        secret: false,
                    },
                    Ask::BtPasskey,
                ),
                BtEvent::Ask {
                    name,
                    ask: BtAsk::Show(code),
                } => {
                    cx.toast(&format!("Type {code:06} on {name}, then Enter"));
                }
                BtEvent::AskEnded => cx.toast("Pairing stopped"),
                BtEvent::ScanFailed(why) => fail(cx, &bt::scan_failed(&why)),
                BtEvent::PowerFailed(_) => fail(cx, "Bluetooth didn't turn on"),
                BtEvent::Failed(why) => {
                    if self.top().0 == PageId::Bluetooth {
                        fail(cx, &why);
                    }
                    self.bt = None;
                    if let Some(w) = self.bt_watch.take() {
                        cx.unwatch(w);
                    }
                }
            }
        }
        self.bt_sync();
        // No scan runs: refused, off, or stopped for a pairing. Its timer
        // would only say "Nothing found", or cut short the next one.
        if !self.state.bt_scanning
            && let Some(t) = self.bt_scan.take()
        {
            cx.cancel(t);
        }
        // A watch draws only when asked: during a scan most signals are
        // signal strength, which the page doesn't show.
        if self.bt_shown() != before {
            cx.redraw();
        }
        if self.state.bt_on != was_on {
            cx.links_changed();
        }
        self.refresh(cx);
        self.flush(cx);
    }

    /// What the Bluetooth rows show, to tell when to draw.
    fn bt_shown(
        &self,
    ) -> (
        bool,
        bool,
        Option<(String, &'static str)>,
        Vec<pages::Device>,
    ) {
        let st = &self.state;
        (
            st.bt_on,
            st.bt_scanning,
            st.bt_busy.clone(),
            st.devices.clone(),
        )
    }

    fn bt_device(&self, path: &str) -> Option<pages::Device> {
        self.state.devices.iter().find(|d| d.path == path).cloned()
    }

    /// The device on the selected row.
    fn selected_bt(&self) -> Option<pages::Device> {
        match self.selected_act()? {
            (Act::Run(Command::Device(mac)), _) => self.bt_device(&mac),
            _ => None,
        }
    }

    /// Enter on a device: connect a paired one, pair, trust and connect a
    /// new one, disconnect a connected one.
    fn bt_enter(&mut self, path: String, cx: &mut Cx) {
        let Some(d) = self.bt_device(&path) else {
            return;
        };
        let Some(b) = self.bt.as_mut() else {
            return;
        };
        let started = if d.connected {
            b.disconnect(&path)
        } else if d.paired {
            b.connect(&path)
        } else {
            let ok = b.pair(&path);
            if ok {
                cx.toast(&format!("Keep {} in pairing mode", d.label()));
            }
            ok
        };
        if !started {
            cx.toast("One moment");
        }
        // Pairing a device BlueZ dropped looks for it first, for a scan's time.
        if self.bt.as_ref().is_some_and(Bluez::scanning) && self.bt_scan.is_none() {
            self.bt_scan = Some(cx.after(SCAN_MS));
        }
        self.bt_sync();
        self.refresh(cx);
    }

    /// The page in front shows what `query_net` reads.
    fn shows_net(&self) -> bool {
        matches!(
            self.top().0,
            PageId::Root | PageId::Wifi | PageId::Network | PageId::NetInfo
        )
    }

    /// A network change that waited is read now, if the page in front
    /// shows it and nmcli isn't being asked already.
    fn net_catch_up(&mut self, cx: &mut Cx) {
        if self.net_again && !self.asking_net() && cx.in_front() && self.shows_net() {
            self.net_again = false;
            self.query_net(cx, false);
        }
    }

    /// nmcli is being asked what `query_net` asks.
    fn asking_net(&self) -> bool {
        self.jobs.values().any(|(k, _)| {
            matches!(
                k,
                NetJob::Radio | NetJob::Profiles | NetJob::List | NetJob::Devices
            )
        })
    }

    /// Asks nmcli for the radio, the networks, the saved profiles and the
    /// devices. `rescan` makes the radio look again, which takes seconds.
    fn query_net(&mut self, cx: &mut Cx, rescan: bool) {
        self.run(cx, NetJob::Radio, &["nmcli", "-t", "-f", "WIFI", "radio"]);
        let profiles = ["nmcli", "-t", "-f", "NAME,TYPE", "connection", "show"];
        self.run(cx, NetJob::Profiles, &profiles);
        if rescan {
            self.run(cx, NetJob::List, &["sh", "-c", &rescan_script()]);
        } else {
            let argv: Vec<&str> = WIFI_LIST.split(' ').chain(["no"]).collect();
            self.run(cx, NetJob::List, &argv);
        }
        let devices = [
            "nmcli",
            "-t",
            "-f",
            "GENERAL.DEVICE,GENERAL.TYPE,GENERAL.STATE,GENERAL.CONNECTION,GENERAL.HWADDR,IP4.ADDRESS,IP4.GATEWAY,IP4.DNS,IP4.DOMAIN,IP6.ADDRESS,IP6.DNS",
            "device",
            "show",
        ];
        self.run(cx, NetJob::Devices, &devices);
    }

    fn ask_conn_field(&mut self, c: &pages::Conn, field: ConnField) {
        let (title, placeholder, now) = match field {
            ConnField::Address => ("Address", "192.168.1.50/24", &c.address),
            ConnField::Gateway => ("Gateway", "192.168.1.1", &c.gateway),
            ConnField::Dns => ("DNS", "1.1.1.1, 9.9.9.9", &c.dns),
            ConnField::Mac => {
                let now = net::valid_mac(&c.mac).unwrap_or_else(net::random_mac);
                return self.ask(
                    Dialog::Text {
                        title: "MAC address".into(),
                        placeholder: "02:1A:2B:3C:4D:5E",
                        text: now,
                        masked: false,
                        secret: false,
                    },
                    Ask::ConnField(c.name.clone(), field),
                );
            }
        };
        self.ask(
            Dialog::Text {
                title: title.into(),
                placeholder,
                text: now.clone(),
                masked: false,
                secret: false,
            },
            Ask::ConnField(c.name.clone(), field),
        );
    }

    /// Enter on a network: a saved one comes up, an open one joins, a
    /// secured one asks for its password first.
    fn join(&mut self, ssid: String, cx: &mut Cx) {
        let Some(n) = self.state.networks.iter().find(|n| n.ssid == ssid).cloned() else {
            return;
        };
        if n.active {
            cx.toast(&format!("Connected to {ssid}"));
        } else if n.known {
            let argv = ["nmcli", "--wait", "30", "connection", "up", "id", &ssid];
            self.connect(cx, &ssid, &argv, true, None);
        } else if n.enterprise {
            cx.toast("Needs a user name: join it from the terminal");
        } else if n.secure {
            self.ask(
                Dialog::Text {
                    title: format!("Join \u{201c}{ssid}\u{201d}"),
                    placeholder: "Password",
                    text: String::new(),
                    masked: true,
                    secret: true,
                },
                Ask::WifiPassword(ssid),
            );
        } else {
            let argv = ["nmcli", "--wait", "45", "device", "wifi", "connect", &ssid];
            self.connect(cx, &ssid, &argv, false, None);
        }
    }

    /// Asks about the code's network.
    fn code_ask(&mut self) {
        let Some(h) = &mut self.code else {
            return;
        };
        let (title, line) = h.join.question();
        if self.state.hotspot.on {
            // The one radio is taken, and phones may be on it.
            let title = "The hotspot is on".to_string();
            return self.code_save(title, "to join once it is off");
        }
        self.ask(
            Dialog::Confirm {
                title,
                line,
                yes: "join",
                no: "cancel",
            },
            Ask::CodeJoin,
        );
    }

    /// The network can't be joined now: offers to save it.
    fn code_save(&mut self, title: String, when: &str) {
        let Some(h) = &self.code else {
            return;
        };
        self.ask(
            Dialog::Confirm {
                title,
                line: format!("Save \u{201c}{}\u{201d} {when}?", h.join.name()),
                yes: "save",
                no: "cancel",
            },
            Ask::CodeSave,
        );
    }

    /// The user said yes to the code. The radio first: the user may not
    /// know it is off, and a network can't be looked for without it.
    fn code_radio(&mut self, cx: &mut Cx) {
        self.run(cx, NetJob::CodeRadio, &["nmcli", "radio", "wifi", "on"]);
    }

    /// Looks whether the code's network is here. A hidden one is in no list.
    fn code_look(&mut self, cx: &mut Cx) {
        let Some(h) = &self.code else {
            return;
        };
        if h.join.hidden() {
            return self.code_up(cx);
        }
        let name = h.join.name();
        cx.toast(&format!("Looking for {name}\u{2026}"));
        self.run(cx, NetJob::CodeLook, &["sh", "-c", &rescan_script()]);
        self.state.wifi_busy = Some(name);
        self.refresh(cx);
    }

    /// Saves the code's network and brings it up. A profile saved before
    /// goes only once the new one works.
    fn code_up(&mut self, cx: &mut Cx) {
        let Some(h) = &mut self.code else {
            return;
        };
        if let Err(why) = h.join.add() {
            return self.code_end(cx, Err(why));
        }
        let (name, path) = (h.join.name(), h.join.path().to_string());
        cx.toast(&format!("Joining {name}\u{2026}"));
        let argv = ["nmcli", "--wait", "45", "connection", "up", "path", &path];
        self.run(cx, NetJob::CodeUp, &argv);
        self.state.wifi_busy = Some(name);
        self.refresh(cx);
    }

    /// The code is used: says so, and soon goes back to the app that read
    /// it. Or it can't be: says why, and offers another try.
    fn code_end(&mut self, cx: &mut Cx, end: Result<&str, String>) {
        let Some(h) = &mut self.code else {
            return;
        };
        let name = h.join.name();
        match end {
            Ok(word) => {
                match h.join.done() {
                    Ok(()) => cx.toast(&format!("{word} {name}")),
                    Err(why) => cx.toast_tone(Tone::Warning, &format!("Joined, not saved: {why}")),
                }
                (h.done)();
                h.closing = Some(cx.after(CODE_CLOSE_MS));
                self.query_net(cx, false);
            }
            Err(why) => {
                h.join.undo();
                self.ask(
                    Dialog::Confirm {
                        title: format!("Couldn't join \u{201c}{name}\u{201d}"),
                        line: why,
                        yes: "try again",
                        no: "cancel",
                    },
                    Ask::CodeJoin,
                );
            }
        }
    }

    /// Runs a join. The password, if any, goes on stdin (`--ask`), never in
    /// argv, where any user could read it in /proc.
    fn connect(
        &mut self,
        cx: &mut Cx,
        ssid: &str,
        argv: &[&str],
        known: bool,
        password: Option<&mut String>,
    ) {
        let kind = NetJob::Join {
            ssid: ssid.to_string(),
            known,
            gave_password: password.is_some(),
        };
        match password {
            Some(p) => {
                let mut line = format!("{p}\n");
                wipe(p);
                self.run_with(cx, kind, argv, line.as_bytes());
                wipe(&mut line);
            }
            None => self.run(cx, kind, argv),
        }
        self.state.wifi_busy = Some(ssid.to_string());
        self.refresh(cx);
    }

    fn job_done(&mut self, kind: NetJob, mut out: String, code: Option<i32>, cx: &mut Cx) {
        let ok = code == Some(0);
        let share_wifi_job = matches!(&kind, NetJob::ShareWifi(_));
        let (mut requery, mut rescan) = (false, false);
        match &kind {
            NetJob::VerifyShare(name) => {
                if self.top().0 == PageId::Conn(name.clone()) {
                    match helper::outcome(code, &out) {
                        Outcome::Done => self.open(PageId::WifiQr(name.clone()), cx),
                        Outcome::Ask { wrong } => self.ask_share(name.clone(), wrong),
                        Outcome::Locked(secs) => {
                            cx.toast_tone(Tone::Warning, &helper::locked(secs))
                        }
                        Outcome::Failed(why) => fail(cx, &why),
                        _ => fail(cx, "Couldn't share it"),
                    }
                }
            }
            NetJob::Wallpaper => {
                if ok {
                    cx.settings()
                        .set_str(key::WALLPAPER, gh0st_ui::wallpaper::OWN);
                    cx.toast("Wallpaper set");
                } else {
                    cx.toast("Couldn't read that picture");
                }
            }
            NetJob::Join {
                ssid,
                known,
                gave_password,
            } => {
                if ok {
                    cx.toast(&format!("Connected to {ssid}"));
                    if self.embed.is_some() && self.stack.len() == 1 {
                        self.finish(cx);
                    }
                } else {
                    // A failed first join leaves a profile behind, wrong
                    // password and all; the next try would not ask again.
                    if !known {
                        let argv = ["nmcli", "connection", "delete", "id", ssid];
                        self.run(cx, NetJob::Ignore, &argv);
                    }
                    fail(cx, &net::failure(&out, *gave_password));
                }
                requery = true;
            }
            NetJob::CodeRadio => self.code_look(cx),
            NetJob::CodeLook => {
                self.state.wifi_busy = None;
                let Some(h) = &mut self.code else {
                    return;
                };
                match h.join.looked(&out) {
                    Look::Here => self.code_up(cx),
                    Look::Active => self.code_end(cx, Ok("Already on")),
                    Look::Away => {
                        let title = format!("\u{201c}{}\u{201d} isn't in range", h.join.name());
                        self.code_save(title, "to join when it is");
                    }
                }
            }
            NetJob::CodeUp => {
                self.state.wifi_busy = None;
                let end = if ok {
                    Ok("Connected to")
                } else {
                    Err(net::failure(&out, true))
                };
                self.code_end(cx, end);
            }
            NetJob::Forget(ssid) => {
                said(
                    cx,
                    ok,
                    &if ok {
                        format!("Forgot {ssid}")
                    } else {
                        net::failure(&out, false)
                    },
                );
                requery = true;
            }
            NetJob::SetRadio(on) => {
                if !ok {
                    fail(cx, &net::failure(&out, false));
                }
                // A radio switched on has scanned nothing yet: look now.
                rescan = ok && *on;
                requery = true;
            }
            NetJob::BtBlock => {
                if !ok {
                    fail(cx, &helper::failure(&out));
                }
            }
            NetJob::SetOutput => {
                if !ok {
                    fail(cx, "Couldn't play there");
                }
                self.query_volume(cx);
            }
            NetJob::WifiUnblock => {
                if !ok {
                    fail(cx, &helper::failure(&out));
                }
                self.state.wifi_on = true;
                self.run(
                    cx,
                    NetJob::SetRadio(true),
                    &["nmcli", "radio", "wifi", "on"],
                );
            }
            NetJob::BtUnblock => {
                if !ok {
                    fail(cx, &helper::failure(&out));
                } else if let Some(b) = self.bt.as_mut() {
                    b.power(true);
                }
            }
            NetJob::TimeSet(zone) => {
                match (ok, zone) {
                    // The C library reads /etc/localtime once; naming the
                    // zone makes this app's clock follow at once.
                    // SAFETY: the app is single-threaded.
                    (true, Some(z)) => unsafe { std::env::set_var("TZ", z) },
                    (true, None) => {}
                    (false, _) => fail(cx, &helper::failure(&out)),
                }
                if ok && zone.is_some() && self.finish_pending {
                    self.finish(cx);
                }
                self.finish_pending &= ok;
                self.query_sys(cx);
            }
            NetJob::Helper(call) => {
                match helper::outcome(code, &out) {
                    Outcome::Done => {
                        // The row flips now, not after the re-query.
                        let arg_on = call.args.get(1).map(String::as_str) == Some("on");
                        match call.args.first().map(String::as_str) {
                            Some("ssh") => self.state.ssh = arg_on,
                            Some("update-auto") => self.state.update_daily = Some(arg_on),
                            Some("update-channel") => {
                                self.state.updates.channel = call.args[1].clone();
                            }
                            Some("isolation") => {
                                let on = call.args.get(2).map(String::as_str) == Some("on");
                                let file = format!("{}.desktop", call.args[1]);
                                if let Some(a) = self.state.apps.iter_mut().find(|a| a.file == file)
                                {
                                    a.isolation.sandbox = on;
                                    a.exempt = (!on).then_some(apps::Exempt::User);
                                }
                            }
                            Some("nettools") => {
                                let on = call.args.get(2).map(String::as_str) == Some("on");
                                let file = format!("{}.desktop", call.args[1]);
                                if let Some(a) = self.state.apps.iter_mut().find(|a| a.file == file)
                                {
                                    a.isolation.grants.nettools = on;
                                }
                            }
                            Some("root") => {
                                let on = call.args.get(2).map(String::as_str) == Some("on");
                                let file = format!("{}.desktop", call.args[1]);
                                if let Some(a) = self.state.apps.iter_mut().find(|a| a.file == file)
                                {
                                    a.isolation.grants.root = on;
                                }
                            }
                            _ => {}
                        }
                        cx.toast(&call.done);
                        if call.restart {
                            self.offer_restart(cx);
                        }
                        if self.finish_pending {
                            self.finish(cx);
                        }
                    }
                    // The new one went with the wrong password: type both again.
                    Outcome::Ask { .. } if call.args == ["hotspot", "password"] => {
                        fail(cx, "Wrong password");
                    }
                    Outcome::Ask { wrong } => self.ask_password(cx, call.clone(), wrong),
                    Outcome::Locked(secs) => {
                        self.finish_pending = false;
                        cx.toast_tone(Tone::Warning, &helper::locked(secs));
                    }
                    Outcome::Failed(why) => {
                        self.finish_pending = false;
                        fail(cx, &why);
                    }
                    _ => {
                        self.finish_pending = false;
                        fail(cx, "Couldn't change it");
                    }
                }
                if call.args.first().map(String::as_str) == Some("hotspot") {
                    self.state.hotspot.busy = None;
                    self.state.hotspot.on = gh0st_core::status::hotspot();
                    self.query_hotspot(cx);
                    requery = true;
                }
                self.query_sys(cx);
                self.query_advanced(cx);
            }
            NetJob::ConnModify { name, reconnect } => {
                if !ok {
                    fail(cx, &net::failure(&out, false));
                } else if *reconnect {
                    // Not applied at once: on the network you work over, a
                    // new address or MAC would cut you off mid-change.
                    cx.toast("Saved. Reconnect applies it");
                }
                self.query_conn(cx, name);
            }
            NetJob::ConnUp(name) => {
                said(
                    cx,
                    ok,
                    &if ok {
                        format!("{name} is up")
                    } else {
                        net::failure(&out, false)
                    },
                );
                self.query_conn(cx, name);
                requery = true;
            }
            NetJob::ConnDelete(name) => {
                said(
                    cx,
                    ok,
                    &if ok {
                        format!("Forgot {name}")
                    } else {
                        net::failure(&out, false)
                    },
                );
                self.stack.retain(|(p, _)| !matches!(p, PageId::Conn(_)));
                requery = true;
            }
            NetJob::KeyringPrepare => {
                // Whatever the keyring said, passwd goes on: a vault left on
                // the old password asks for it at the next unlock.
                if let Some((mut cur, mut new)) = self.passwd_pending.take() {
                    let mut input = format!("{cur}\n{new}\n{new}\n");
                    self.run_with(
                        cx,
                        NetJob::Password { keyring: ok },
                        &["passwd"],
                        input.as_bytes(),
                    );
                    wipe(&mut input);
                    wipe(&mut cur);
                    wipe(&mut new);
                }
            }
            NetJob::Password { keyring } => {
                if *keyring {
                    let job = cx.spawn(&["gh0st", "keyring", "commit", if ok { "1" } else { "0" }]);
                    self.track(cx, job, NetJob::Ignore);
                }
                said(
                    cx,
                    ok,
                    &if ok {
                        "Password changed".to_string()
                    } else {
                        password_failure(&out)
                    },
                )
            }
            _ => {}
        }
        let st = &mut self.state;
        match kind {
            NetJob::Radio => {
                if let Some(on) = net::parse_radio(&out) {
                    st.wifi_on = on;
                }
            }
            NetJob::ConnQuery if ok => st.conn = Some(net::parse_conn(&out)),
            NetJob::ShareWifi(name)
                if self
                    .stack
                    .last()
                    .is_some_and(|(p, _)| matches!(p, PageId::WifiQr(open) if open == &name)) =>
            {
                st.wifi_qr = Some(if ok {
                    net::share_wifi(&out)
                } else {
                    Err("Could not read network settings".into())
                });
            }
            NetJob::Profiles if ok => {
                st.conns = net::parse_conns(&out);
                st.profiles = net::parse_profiles(&out);
                for n in &mut st.networks {
                    n.known = st.profiles.contains(&n.ssid);
                }
            }
            NetJob::List if ok => st.networks = net::parse_list(&out, &st.profiles),
            NetJob::List => fail(cx, &net::failure(&out, false)),
            NetJob::Devices if ok => {
                st.ifaces = net::parse_devices(&out);
                let sys = std::path::Path::new("/sys/class/net");
                for i in st.ifaces.iter_mut().filter(|i| i.kind == "ethernet") {
                    i.speed = net::speed(sys, &i.name);
                }
            }
            NetJob::HotspotQuery => {
                // No profile yet: the helper makes one when it first turns on.
                let (name, psk, security) = net::parse_hotspot(if ok { &out } else { "" });
                st.hotspot.name = name;
                st.hotspot.psk = psk;
                st.hotspot.security = security;
            }
            NetJob::Stations if ok => st.hotspot.clients = Some(hotspot::stations(&out)),
            NetJob::Join { .. } => st.wifi_busy = None,
            NetJob::SysQuery => {
                for line in out.lines() {
                    match line.split_once('=') {
                        Some(("Timezone", z)) => st.zone = z.to_string(),
                        Some(("NTP", v)) => st.network_time = v == "yes",
                        Some(("SSH", v)) => st.ssh = v == "active",
                        // No timer at all (a stock image): treat as off.
                        Some(("UPDATES", v)) => st.update_daily = Some(v == "enabled"),
                        _ => {}
                    }
                }
            }
            NetJob::Zones if ok => {
                st.zones = out
                    .lines()
                    .map(str::to_string)
                    .filter(|z| z.contains('/'))
                    .collect();
            }
            NetJob::GpuMem if ok => {
                st.gpu_running = out
                    .trim()
                    .strip_prefix("gpu=")
                    .and_then(|v| v.strip_suffix('M'))
                    .and_then(|v| v.parse().ok());
            }
            NetJob::Outputs if ok => (st.outputs, st.output) = output::parse(&out),
            NetJob::Volume => {
                if let Some((v, muted)) = parse_volume(&out) {
                    st.volume = Some(v);
                    st.muted = muted;
                }
            }
            _ => {}
        }
        if share_wifi_job {
            wipe(&mut out);
        }
        // Skip pressed while this ran: the step is closing, so don't start
        // jobs it would only kill.
        self.net_catch_up(cx);
        if requery && !self.finish_when_idle {
            self.query_net(cx, rescan);
        }
        self.refresh(cx);
        if self.finish_when_idle && !self.changing() {
            self.finish(cx);
        }
    }
}

impl Default for Settings {
    fn default() -> Settings {
        Settings::new()
    }
}

impl Page for Settings {
    fn title(&self) -> &str {
        &self.view.title
    }

    /// A cable out, Wi-Fi joined, an address renewed: the Network row,
    /// Wi-Fi and Network details read again. Once at a time: a change while
    /// nmcli answers asks again after. Behind another app, or under a page
    /// that shows none of it, once one that does is in front.
    fn network_changed(&mut self, cx: &mut Cx) {
        if self.embed.is_some() {
            return;
        }
        self.net_again = true;
        self.net_catch_up(cx);
    }

    fn front(&mut self, front: bool, cx: &mut Cx) {
        if !front && matches!(self.top().0, PageId::WifiQr(_)) {
            self.state.wifi_qr = None;
            self.stack.pop();
            self.refresh(cx);
        }
        if front {
            self.net_catch_up(cx);
            // Apps switch the ports too.
            if self.top().0 == PageId::ExtPort {
                self.refresh(cx);
            }
        }
    }

    /// Closed halfway through a join: its profile was never proven.
    fn stop(&mut self, _: &mut Cx) {
        if let Some(h) = &mut self.code {
            h.join.undo();
        }
    }

    fn icon(&self) -> &str {
        model::icon(&self.top().0)
    }

    fn context(&self) -> Option<&str> {
        if let Some(e) = &self.embed {
            return Some(&e.label);
        }
        // One SDK page holds Settings' own stack: name the app above the
        // first page, as the SDK would. The country list says how to jump.
        match self.top().0 {
            PageId::Country => Some("type to find"),
            _ => (self.stack.len() > 1).then_some("Settings"),
        }
    }

    /// The page's own letter keys, so Help lists them.
    fn commands(&self, c: &mut Commands) {
        for (i, &(key, label)) in self.view.keys.iter().enumerate() {
            if let Some((spec, _)) = page_key_of(key) {
                let mut name = label.to_string();
                if let Some(f) = name.get_mut(..1) {
                    f.make_ascii_uppercase();
                }
                let cmd = gh0st_app::Command::action(PAGE_KEYS + i as u32, name);
                c.add(cmd.keys(spec).keys_only());
            }
        }
        // The addresses, a key away from any page: what one most often
        // comes to Settings to read.
        if self.embed.is_none() && self.top().0 != PageId::NetInfo {
            c.add(gh0st_app::Command::action(NET_INFO, "Network details").opens());
        }
    }

    fn command(&mut self, id: u32, step: gh0st_app::Step, cx: &mut Cx) {
        if let (PICK, gh0st_app::Step::Nth(n)) = (id, step) {
            self.picked(n, cx);
            self.flush(cx);
            return;
        }
        if id == NET_INFO {
            self.open(PageId::NetInfo, cx);
            self.flush(cx);
            return;
        }
        let key = id
            .checked_sub(PAGE_KEYS)
            .and_then(|i| self.view.keys.get(i as usize))
            .and_then(|&(k, _)| page_key_of(k));
        if let Some((_, key)) = key {
            self.page_or_list_key(key, cx);
            self.flush(cx);
        }
    }

    /// What the selected row doesn't say, where the screen has room: a
    /// network's security and address, a device's address, an app's file,
    /// the system under About.
    fn detail(&self) -> Vec<(&str, String)> {
        let yes = |b: bool| if b { "Yes" } else { "No" }.to_string();
        let s = &self.state;
        let Some((act, _)) = self.selected_act() else {
            return Vec::new();
        };
        let mut v = match (&self.top().0, act) {
            (PageId::Wifi, Act::Run(Command::Join(ssid)) | Act::Open(PageId::Conn(ssid))) => {
                let Some(n) = s.networks.iter().find(|n| n.ssid == ssid) else {
                    return Vec::new();
                };
                let security = match (n.enterprise, n.secure) {
                    (true, _) => "802.1X",
                    (false, true) => "Password",
                    (false, false) => "Open",
                };
                let mut v = vec![
                    ("Security", security.to_string()),
                    ("Signal", format!("{} of 4 bars", n.bars)),
                    ("Saved", yes(n.known)),
                ];
                if n.active
                    && let Some(ip) = s.ifaces.iter().find(|i| i.kind == "wifi")
                {
                    v.insert(0, ("Address", ip.ipv4.clone()));
                }
                v
            }
            (PageId::Bluetooth, Act::Run(Command::Device(path))) => self
                .bt_device(&path)
                .map(|d| {
                    vec![
                        ("Address", d.mac.clone()),
                        ("Paired", yes(d.paired)),
                        ("Connected", yes(d.connected)),
                    ]
                })
                .unwrap_or_default(),
            (PageId::Apps, _) => self
                .selected_app()
                .map(|a| {
                    let folder = if a.folder.is_empty() {
                        "Home".to_string()
                    } else {
                        a.folder.clone()
                    };
                    vec![
                        ("File", a.file.clone()),
                        ("Sandbox", yes(a.isolation.sandbox)),
                        ("Folder", folder),
                    ]
                })
                .unwrap_or_default(),
            (PageId::Root, Act::Open(PageId::Wifi | PageId::Network)) => {
                let Some(i) = s
                    .ifaces
                    .iter()
                    .find(|i| !i.ipv4.is_empty() && i.name != "lo")
                else {
                    return Vec::new();
                };
                vec![
                    ("Address", i.ipv4.clone()),
                    ("Gateway", i.gateway.clone()),
                    ("Name", s.hostname.clone()),
                ]
            }
            (PageId::Root, Act::Open(PageId::About)) => s
                .about
                .iter()
                .map(|(k, v)| (k.as_str(), v.clone()))
                .collect(),
            _ => Vec::new(),
        };
        v.retain(|(_, value)| !value.is_empty());
        v
    }

    /// A press on a row arrives as Up and Down, then Enter. While a pin
    /// moves those would move it, and setup's network step keeps off its
    /// Wi-Fi switch: both take the press and do nothing.
    fn pointer(&mut self, e: &Pointer, _: &mut Cx) -> bool {
        if matches!(e.kind, PointerKind::Wheel(_) | PointerKind::Move) {
            return false;
        }
        match e.target {
            Some(Target::Row { i, .. }) => {
                self.state.moving.is_some() || (self.wifi_step() && i == 0)
            }
            _ => false,
        }
    }

    /// The Country page types into its search: letters and digits too.
    fn typing(&self) -> bool {
        self.top().0 == PageId::Country
    }

    fn bars(&self) -> Bars {
        if self.typing() {
            return Bars::top().search(&self.search);
        }
        if self.state.moving.is_some() {
            return Bars::top().hints([("Up Down", "move"), ("Enter", "done")]);
        }
        self.chips()
            .into_iter()
            .fold(Bars::top(), |b, (n, chip, _)| b.chip(n, chip))
    }

    fn start(&mut self, cx: &mut Cx) {
        self.refresh(cx);
        // A setup step asks only what its page shows. No volume: PipeWire
        // runs in the user's session, and setup comes before one.
        match self.embed.as_ref().map(|e| e.page.clone()) {
            None => {
                self.query_net(cx, false);
                self.bt_open(cx);
                self.query_sys(cx);
                self.query_volume(cx);
            }
            Some(PageId::Wifi) if self.code.is_some() => {
                self.query_net(cx, false);
                if let Some(h) = &mut self.code {
                    h.arming = Some(cx.after(CODE_ARM_MS));
                }
                self.code_ask();
            }
            Some(PageId::Wifi) => {
                let argv = ["pkexec", HELPER, "rfkill", "wlan", "on"];
                self.run(cx, NetJob::WifiUnblock, &argv);
            }
            Some(PageId::Privacy) => {
                self.query_sys(cx);
                self.bt_open(cx);
            }
            Some(PageId::TimeZone(_)) => {
                self.run(cx, NetJob::Zones, &["timedatectl", "list-timezones"]);
                self.query_sys(cx);
            }
            Some(PageId::CountryZones) => {
                self.run(cx, NetJob::Zones, &["timedatectl", "list-timezones"]);
                self.query_sys(cx);
                self.query_advanced(cx);
            }
            Some(_) => self.query_advanced(cx),
        }
        self.refresh(cx);
        self.flush(cx);
    }

    fn answer(&mut self, id: u32, answer: Answer, cx: &mut Cx) {
        if id != ASK {
            return;
        }
        self.asked = false;
        let Some((d, ask)) = self.dialog.take() else {
            return;
        };
        if matches!(ask, Ask::BtConfirm | Ask::BtPasskey)
            && !matches!(answer, Answer::Yes(_))
            && let Some(b) = self.bt.as_mut()
        {
            b.answer(false);
        }
        // No to the code: back to the app that read it. `stop` forgets it.
        if matches!(ask, Ask::CodeJoin | Ask::CodeSave) && !matches!(answer, Answer::Yes(_)) {
            return cx.done();
        }
        if self.code.as_ref().is_some_and(|h| h.arming.is_some()) {
            self.code_ask();
            return self.flush(cx);
        }
        if let Answer::Yes(text) = answer {
            self.answering = Some(d);
            self.answered(text, ask, cx);
            self.answering = None;
        }
        self.flush(cx);
    }

    fn key(&mut self, key: Key, cx: &mut Cx) {
        if self.typing() {
            match self.search.key(key) {
                Some(Edit::Changed) => {
                    self.state.country_query = self.search.query().to_string();
                    self.place_mut().list.select(0);
                    self.refresh(cx);
                }
                Some(Edit::Submit) => self.activate(cx),
                // A caret key: the list stays.
                Some(_) => {}
                // Fn+F and Fn+X move, as in any search.
                None => self.page_or_list_key(key, cx),
            }
            self.flush(cx);
            return;
        }
        // A chip runs what its key would.
        let key = match key {
            Key::Soft(n) => match self.chips().into_iter().find(|c| c.0 == n) {
                Some((_, _, ChipDo::Key(k))) => k,
                Some((_, _, ChipDo::Finish)) => return self.finish_soon(cx),
                None => return,
            },
            k => k,
        };
        self.page_or_list_key(key, cx);
        self.flush(cx);
    }

    /// Esc goes up a page. On the first page it leaves the app, like any
    /// other.
    fn can_back(&self) -> bool {
        self.stack.len() > 1
            || self.state.moving.is_some()
            || (self.typing() && !self.search.query().is_empty())
    }

    fn back(&mut self, cx: &mut Cx) -> bool {
        if self.embed.is_some() && self.stack.len() == 1 && self.changing() {
            cx.toast("One moment");
            return false;
        }
        // Esc clears what was typed first, then leaves.
        if self.typing() && !self.search.query().is_empty() {
            self.search.start();
            self.state.country_query.clear();
            self.refresh(cx);
            return false;
        }
        if self.state.moving.take().is_some() {
            self.refresh(cx);
            return false;
        }
        if self.stack.len() > 1 {
            if matches!(self.top().0, PageId::WifiQr(_)) {
                self.state.wifi_qr = None;
            }
            if self.stack.pop().is_some_and(|(p, _)| p == PageId::Country) {
                self.leave_search();
            }
            self.refresh(cx);
            self.net_catch_up(cx);
            return false;
        }
        true
    }

    fn ready(&mut self, watch: Watch, cx: &mut Cx) {
        if self.bt_watch == Some(watch) {
            self.bt_ready(cx);
        }
    }

    fn timer(&mut self, timer: Timer, cx: &mut Cx) {
        if let Some(h) = &mut self.code {
            if h.arming == Some(timer) {
                h.arming = None;
                return;
            }
            if h.closing == Some(timer) {
                return cx.done();
            }
        }
        if self.bt_scan == Some(timer) {
            self.bt_scan = None;
            if let Some(name) = self.bt.as_mut().and_then(Bluez::end_scan) {
                fail(cx, &bt::explain("ConnectionAttemptFailed", &name));
            }
            self.bt_sync();
            if !self.state.devices.iter().any(|d| !d.paired) {
                cx.toast("Nothing found. Is it in pairing mode?");
            }
            self.refresh(cx);
        }
    }

    fn job(&mut self, job: Job, event: JobEvent, cx: &mut Cx) {
        match event {
            JobEvent::Line(line) => {
                if let Some((_, out)) = self.jobs.get_mut(&job) {
                    out.push_str(&line);
                    out.push('\n');
                }
            }
            JobEvent::Done(code) => {
                if let Some((kind, out)) = self.jobs.remove(&job) {
                    self.job_done(kind, out, code, cx);
                }
                if !self.jobs.values().any(|(k, _)| busy_label(k).is_some()) {
                    cx.idle();
                }
            }
            _ => {}
        }
        self.flush(cx);
    }

    fn draw(&self, ui: &mut Ui) {
        model::draw(ui, &self.view, &self.top().1, self.armed.as_ref());
    }
}

impl Settings {
    /// True on the second press for `act`. The first arms the row, which
    /// then says "Press again".
    fn pressed_again(&mut self, act: &Act) -> bool {
        if self.was_armed.as_ref() == Some(act) {
            return true;
        }
        self.armed = Some(act.clone());
        false
    }

    /// Every key comes here, from `key` or as a page command, so a row
    /// armed by one press is let go by any other.
    fn page_or_list_key(&mut self, key: Key, cx: &mut Cx) {
        self.was_armed = self.armed.take();
        self.page_or_list_key_armed(key, cx);
        self.was_armed = None;
    }

    fn page_or_list_key_armed(&mut self, key: Key, cx: &mut Cx) {
        if self.page_key(key, cx) {
            return;
        }
        // An info page has no rows: the list there is empty and ignores
        // the key.
        if let Body::Info(_) = self.view.body {
            self.place_mut().scroll.key(key);
        }
        let wifi_step = self.wifi_step() && self.view.len() > 1;
        let list = &mut self.place_mut().list;
        match list.key(key) {
            Some(Action::Open(_)) => return self.activate(cx),
            Some(Action::Change(_, d)) => return self.change(d, cx),
            _ => {}
        }
        if wifi_step && list.selected() == 0 {
            list.select(1);
        }
        match key {
            // 4 is Esc and 5 to 8 are the chips and the menu: 1 to 3 pick.
            // Not in setup, where a stray digit would flip a privacy row.
            Key::Char(d @ '1'..='3') if self.embed.is_none() => {
                self.pick(d as usize - '1' as usize, cx)
            }
            // The shell acts on these keys; show the new values.
            Key::Other(codes::VOLUMEUP | codes::VOLUMEDOWN | codes::MUTE) => self.query_volume(cx),
            Key::Other(codes::BRIGHTNESSUP | codes::BRIGHTNESSDOWN) => self.refresh(cx),
            _ => {}
        }
    }

    /// The page's chips, then a setup step's Done on 6, and its Skip: on 7
    /// beside the page's chip on 5, else alone on 6.
    fn chips(&self) -> Vec<(u8, Chip, ChipDo)> {
        let (id, place) = self.top();
        let mut v: Vec<(u8, Chip, ChipDo)> = model::chips(
            id,
            &self.view,
            place.selected(),
            self.state.moving.is_some(),
            self.armed.is_some(),
        )
        .into_iter()
        .map(|(n, chip, k)| {
            // A chip for a page key runs that key's command, so a hold chip
            // holds on its key too (Del for Forget).
            let cmd = self
                .view
                .keys
                .iter()
                .position(|&(key, _)| page_key_of(key).is_some_and(|(_, pk)| pk == k));
            let mut chip = match cmd {
                Some(i) => chip.runs(PAGE_KEYS + i as u32),
                None => chip,
            };
            if *id == PageId::Bluetooth && k == Key::Backspace {
                chip = chip.disabled(!self.selected_bt().is_some_and(|d| d.paired));
            }
            (n, chip, ChipDo::Key(k))
        })
        .collect();
        if let Some(e) = self.embed.as_ref().filter(|_| self.stack.len() == 1) {
            if e.skip {
                v.retain(|c| c.0 != 7);
                let slot = if v.iter().any(|c| c.0 == 5) { 7 } else { 6 };
                v.retain(|c| c.0 != slot);
                v.push((slot, Chip::new("skip-forward", "Skip"), ChipDo::Finish));
            }
            if e.done {
                v.retain(|c| c.0 != 6);
                v.push((6, Chip::new("check", "Done").main(), ChipDo::Finish));
            }
        }
        v
    }
}

/// What a chip or a dialog answer is for: the one dialog Settings shows.
const ASK: u32 = 1;

/// How long a Bluetooth scan looks. BlueZ takes turns between LE and
/// classic inquiry, about 5 s each: two rounds of each find a slow speaker.
const SCAN_MS: u64 = 20_000;

/// Command ids for a page's own keys, by their place in its list.
const PAGE_KEYS: u32 = 100;

/// Network details, in the menu of every page.
const NET_INFO: u32 = 91;

/// A pick from a choice's full list.
const PICK: u32 = 92;

/// The question about a code comes up over another app: an Enter meant for
/// that one must not answer it. As the shell's own questions.
const CODE_ARM_MS: u64 = 600;
/// How long "Connected" stays before Settings goes back to the app that
/// read the Wi-Fi code.
const CODE_CLOSE_MS: u64 = 1500;

/// The networks in range. `yes` or `no` after it: whether to scan first.
const WIFI_LIST: &str = "nmcli -t -f IN-USE,SIGNAL,SECURITY,SSID device wifi list --rescan";

/// [`WIFI_LIST`] after a scan. The built-in radio switched on a moment ago
/// reads unavailable for a few seconds, and nmcli won't scan it then: wait,
/// 10 s at most. Only wlan0: a USB adapter left unavailable must not hold
/// every scan up.
fn rescan_script() -> String {
    format!(
        "i=0; while [ $i -lt 20 ] && nmcli -t -f DEVICE,STATE device | \
         grep -qx wlan0:unavailable; do sleep 0.5; i=$((i + 1)); done; exec {WIFI_LIST} yes"
    )
}

/// NetworkManager's config files' text, in the order it reads them.
fn nm_files() -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_to_string(sysconf::NM_MAIN_CONF)
        .into_iter()
        .collect();
    let names: Vec<Vec<String>> = sysconf::NM_CONF_DIRS
        .iter()
        .map(|dir| {
            std::fs::read_dir(dir)
                .into_iter()
                .flatten()
                .filter_map(|e| e.ok()?.file_name().into_string().ok())
                .filter(|n| n.ends_with(".conf"))
                .collect()
        })
        .collect();
    let files = sysconf::nm_conf_order(&names);
    out.extend(files.iter().filter_map(|f| std::fs::read_to_string(f).ok()));
    out
}

/// Something went wrong: a critical toast, so it reads apart from news.
fn fail(cx: &mut Cx, why: &str) {
    cx.toast_tone(Tone::Critical, why);
}

/// A job's result: the news when it worked, critical when it failed.
fn said(cx: &mut Cx, ok: bool, text: &str) {
    cx.toast_tone(if ok { Tone::Info } else { Tone::Critical }, text);
}

/// A page key as the SDK spells it, and the key it stands for.
fn page_key_of(key: &str) -> Option<(&'static str, Key)> {
    Some(match key {
        "U" => ("u", Key::Char('u')),
        "M" => ("m", Key::Char('m')),
        "Del" => ("Bksp", Key::Backspace),
        _ => return None,
    })
}

/// The logging level now, as journald runs it.
fn logs_level() -> Logs {
    match journald_storage(Path::new("/")).as_str() {
        "none" => Logs::Off,
        "volatile" => Logs::Ram,
        "persistent" => Logs::Persistent,
        _ if Path::new("/var/log/journal").is_dir() => Logs::Persistent,
        _ => Logs::Ram,
    }
}

/// The `Storage=` journald reads under `root`: the first main file found,
/// then every drop-in by file name, where a file in an earlier folder hides
/// one of the same name in a later. The last `Storage=` read wins. The
/// image sets `none` in `/usr/lib`, so `/etc` alone isn't enough.
fn journald_storage(root: &Path) -> String {
    let main = JOURNALD_DIRS
        .iter()
        .map(|d| root.join(d).join("systemd/journald.conf"))
        .find(|p| p.is_file());
    let mut drop_ins = std::collections::BTreeMap::new();
    for d in JOURNALD_DIRS.iter().rev() {
        let Ok(rd) = std::fs::read_dir(root.join(d).join("systemd/journald.conf.d")) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "conf") {
                drop_ins.insert(e.file_name(), p);
            }
        }
    }
    let mut storage = String::from("auto");
    for f in main.into_iter().chain(drop_ins.into_values()) {
        if let Ok(s) = std::fs::read_to_string(f) {
            for l in s.lines() {
                if let Some(v) = l.trim().strip_prefix("Storage=") {
                    storage = v.trim().to_string();
                }
            }
        }
    }
    storage
}

fn password_failure(out: &str) -> String {
    if out.contains("Authentication token manipulation") || out.contains("Authentication failure") {
        "Wrong current password".into()
    } else {
        out.lines()
            .rev()
            .find(|l| l.contains("BAD PASSWORD") || l.contains("passwd:"))
            .map(|l| l.trim().to_string())
            .unwrap_or_else(|| "Password not changed".into())
    }
}

/// `wpctl get-volume`: "Volume: 0.40" or "Volume: 0.65 [MUTED]". A
/// warning may come first (rtkit, on stderr, which jobs read too).
fn parse_volume(s: &str) -> Option<(u8, bool)> {
    let line = s.lines().find_map(|l| l.trim().strip_prefix("Volume:"))?;
    let v: f32 = line.split_whitespace().next()?.parse().ok()?;
    Some((
        (v * 100.0).round().clamp(0.0, 150.0) as u8,
        line.contains("[MUTED]"),
    ))
}

/// Overwrites a secret before its memory is freed.
fn wipe(s: &mut String) {
    // SAFETY: zero bytes are valid UTF-8.
    unsafe { s.as_bytes_mut().fill(0) };
    s.clear();
}

/// Readouts for About, from procfs and sysfs.
fn about() -> Vec<(String, String)> {
    let mut out = vec![(
        "Version".to_string(),
        format!("Gh0st OS {}", system::version()),
    )];
    if let Some(b) = system::build() {
        out.push(("Build".into(), b.into()));
    }
    let read = |p: &str| std::fs::read_to_string(p).ok();
    if let Some(os) = read("/etc/os-release").and_then(|s| {
        s.lines()
            .find_map(|l| l.strip_prefix("PRETTY_NAME="))
            .map(|v| v.trim_matches('"').to_string())
    }) {
        out.push(("OS".into(), os));
    }
    if let Some(k) = system::kernel() {
        out.push(("Kernel".into(), k));
    }
    if let Some((used, total)) = system::memory() {
        out.push(("Memory".into(), format!("{used} MB of {total} MB used")));
    }
    let used =
        |(used, total): (u64, u64)| format!("{} of {} used", size(used << 20), size(total << 20));
    let root = Path::new("/");
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|h| h.is_dir())
        .unwrap_or_else(|| root.into());
    if let Some(space) = system::storage(&home) {
        out.push(("Storage".into(), used(space)));
    }
    // With /home on its own partition, the system's space is apart from it.
    let dev = |p: &Path| std::fs::metadata(p).ok().map(|m| m.dev());
    if let (Some(r), Some(h)) = (dev(root), dev(&home))
        && r != h
        && let Some(space) = system::storage(root)
    {
        out.push(("System".into(), used(space)));
    }
    if let Some(b) = system::battery() {
        let charging = if b.charging { ", charging" } else { "" };
        out.push(("Battery".into(), format!("{}%{charging}", b.percent)));
    }
    if let Some(up) =
        read("/proc/uptime").and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok())
    {
        let mins = up as u64 / 60;
        let text = match mins / 60 {
            0 => format!("{mins} min"),
            h => format!("{h} h {} min", mins % 60),
        };
        out.push(("Uptime".into(), text));
    }
    if let Some(h) = read("/proc/sys/kernel/hostname") {
        out.push(("Host".into(), h.trim().into()));
    }
    out
}

fn size(b: u64) -> String {
    let gb = b as f64 / 1e9;
    if gb >= 10.0 {
        format!("{gb:.0} GB")
    } else if gb >= 1.0 {
        format!("{gb:.1} GB")
    } else {
        format!("{} MB", b / 1_000_000)
    }
}

/// Every palette to pick from: the built-ins, then the user's colour
/// schemes. Phantom joins after the built-ins once setup's training is done.
fn palettes(cx: &mut Cx) -> Vec<theme::Palette> {
    palette_list(cx.settings().get_bool("gh0st.tour_done") == Some(true))
}

fn palette_list(tour_done: bool) -> Vec<theme::Palette> {
    let mut all = theme::all();
    if tour_done {
        all.splice(
            theme::PALETTES.len()..theme::PALETTES.len(),
            theme::EARNED.iter().copied(),
        );
    }
    all
}

/// Settings > Default apps: each kind of file, the app it opens with, and
/// the apps it could.
fn default_rows(config: &gh0st_core::config::Config) -> Vec<crate::model::pages::DefaultRow> {
    use gh0st_core::handlers::{CATEGORIES, MimeApps, list_path};
    let apps = apps::openers(&Dirs::from_env(), config);
    let list = MimeApps::load(&list_path());
    CATEGORIES
        .iter()
        .map(|c| {
            let now = c.default(&apps, &list).map(|a| a.file.clone());
            crate::model::pages::DefaultRow {
                label: c.label,
                icon: c.icon,
                app: c
                    .default(&apps, &list)
                    .map(|a| a.entry.name.clone())
                    .unwrap_or_default(),
                picked: c.picked(&list),
                choices: c
                    .choices(&apps, &list)
                    .into_iter()
                    .map(|a| {
                        let here = now.as_deref() == Some(a.file.as_str());
                        (a.file.clone(), a.entry.name.clone(), here)
                    })
                    .collect(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Forget, as `key` runs it: each key takes what was armed before it.
    fn press(s: &mut Settings, act: &Act) -> bool {
        s.was_armed = s.armed.take();
        let done = s.pressed_again(act);
        s.was_armed = None;
        done
    }

    #[test]
    fn forget_asks_for_a_second_press_on_the_same_row() {
        let mut s = Settings::new();
        let home = Act::Run(Command::Join("home".into()));
        let cafe = Act::Run(Command::Join("cafe".into()));
        assert!(!press(&mut s, &home), "the first press arms");
        assert_eq!(s.armed, Some(home.clone()));
        assert!(!press(&mut s, &cafe), "another row arms anew");
        assert!(press(&mut s, &cafe));
        assert_eq!(s.armed, None, "done, nothing stays armed");
        press(&mut s, &home);
        s.was_armed = s.armed.take();
        s.was_armed = None;
        assert!(!press(&mut s, &home), "any key between lets it go");
    }

    #[test]
    fn choices_wrap_both_ways() {
        assert_eq!(cycle(0, -1, 3), 2);
        assert_eq!(cycle(2, 1, 3), 0);
    }

    #[test]
    fn phantom_is_listed_once_the_training_is_done() {
        let names = |done| -> Vec<&str> { palette_list(done).iter().map(|p| p.name).collect() };
        let before = names(false);
        assert!(theme::PALETTES.iter().all(|p| before.contains(&p.name)));
        assert!(!before.contains(&"Phantom"));
        assert_eq!(names(true)[theme::PALETTES.len()], "Phantom");
    }

    #[test]
    fn sizes_read_like_a_person_wrote_them() {
        assert_eq!(size(3_100_000_000), "3.1 GB");
        assert_eq!(size(29_000_000_000), "29 GB");
        assert_eq!(size(512_000_000), "512 MB");
    }

    #[test]
    fn wpctl_volume_reads_as_percent_and_mute() {
        assert_eq!(parse_volume("Volume: 0.40\n"), Some((40, false)));
        assert_eq!(parse_volume("Volume: 0.65 [MUTED]\n"), Some((65, true)));
        assert_eq!(parse_volume("nope"), None);
        let warned = "W 10:12:23.22 mod.rt ../src/modules/module-rt.c:975: Permission denied\nVolume: 0.60\n";
        assert_eq!(parse_volume(warned), Some((60, false)));
    }

    /// The image turns logs off in `/usr/lib`; Settings writes a later
    /// name in `/etc`.
    #[test]
    fn journald_storage_reads_every_folder_by_file_name() {
        let root = std::env::temp_dir().join(format!("gh0st-journald-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let put = |p: &str, storage: &str| {
            let p = root.join(p);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, format!("[Journal]\nStorage={storage}\n")).unwrap();
        };
        assert_eq!(journald_storage(&root), "auto");
        put("etc/systemd/journald.conf", "persistent");
        put("usr/lib/systemd/journald.conf.d/50-gh0st.conf", "none");
        assert_eq!(journald_storage(&root), "none");
        put(
            "etc/systemd/journald.conf.d/zz-gh0st-logging.conf",
            "volatile",
        );
        assert_eq!(journald_storage(&root), "volatile");
        put("etc/systemd/journald.conf.d/50-gh0st.conf", "persistent");
        put("run/systemd/journald.conf.d/zz-gh0st-logging.conf", "none");
        assert_eq!(
            journald_storage(&root),
            "volatile",
            "/etc hides /run's file of the same name"
        );
        std::fs::remove_dir_all(&root).unwrap();
    }
}
