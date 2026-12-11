//! Every Settings page, built from a snapshot of the system. The snapshot is
//! filled by the shell (config, sysfs, the helpers' output); here it only
//! becomes rows.

use super::{Act, Body, Choice, Command, ConnField, Item, Line, Page, PageId, Setting, Value};
use gh0st_core::apps::{Layout, Sort};
use gh0st_core::hotspot::{self, Security};
use gh0st_core::i18n::{
    territory_chinese, territory_name, territory_pinyin, tr, tr_arg, tr_args, zone_city, zone_name,
};
use gh0st_core::input_methods::{InputMethod, InputMethodState};
use gh0st_core::sysconf::{self, CpuMode, GpuMem, NmPrivacy};

/// Screen-off choices, in seconds. 0 is never.
pub const DARK_TIMES: &[i64] = &[15, 30, 60, 120, 300, 0];
/// `gh0st.lock.after` in seconds of dark; -1 locks only by hand.
pub const LOCK_AFTERS: &[i64] = &[0, 60, 300, 900, -1];
/// `gh0st.dark.wifi_off`: seconds of dark before the radio goes off.
pub const DARK_WIFI: &[Option<i64>] = &[None, Some(60), Some(300), Some(900)];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Logs {
    #[default]
    Off,
    Ram,
    Persistent,
}

impl Logs {
    pub const ALL: [Logs; 3] = [Logs::Off, Logs::Ram, Logs::Persistent];

    pub fn label(self) -> &'static str {
        match self {
            Logs::Off => "Off",
            Logs::Ram => "RAM only",
            Logs::Persistent => "Persistent",
        }
    }

    fn note(self) -> &'static str {
        match self {
            Logs::Off => "Nothing kept",
            Logs::Ram => "Gone at restart",
            Logs::Persistent => "Kept on the card",
        }
    }

    /// The helper's word for it.
    pub fn verb(self) -> &'static str {
        match self {
            Logs::Off => "off",
            Logs::Ram => "ram",
            Logs::Persistent => "persistent",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Network {
    pub ssid: String,
    /// 0-4 bars.
    pub bars: u8,
    pub secure: bool,
    /// A saved profile exists, so Enter joins without asking.
    pub known: bool,
    pub active: bool,
    /// 802.1X: wants a user name too, so it is joined from a terminal.
    pub enterprise: bool,
}

/// A saved connection's settings.
#[derive(Clone, Debug, Default)]
pub struct Conn {
    pub name: String,
    pub wifi: bool,
    pub autoconnect: bool,
    /// Manual IPv4 rather than DHCP.
    pub manual: bool,
    pub address: String,
    pub gateway: String,
    pub dns: String,
    /// `cloned-mac-address`; empty is NetworkManager's default.
    pub mac: String,
    pub active: bool,
    /// The address in use now, whatever gave it.
    pub current: String,
}

#[derive(Clone, Debug, Default)]
pub struct Iface {
    pub name: String,
    /// nmcli's type: `wifi`, `ethernet`.
    pub kind: String,
    pub state: String,
    pub connection: String,
    pub ipv4: String,
    /// Global and unique-local addresses; link-local ones are left out.
    pub ipv6: Vec<String>,
    pub mac: String,
    pub gateway: String,
    pub dns: String,
    /// IPv6 name servers: a network may give no others.
    pub dns6: Vec<String>,
    /// The search domain the network gives: `lan`.
    pub domain: String,
    /// The link's speed in Mb/s, for a cable.
    pub speed: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Device {
    /// BlueZ's object path: what the row's command names.
    pub path: String,
    pub mac: String,
    pub name: String,
    /// BlueZ's kind: `input-gaming`, `audio-card`...
    pub icon: String,
    pub paired: bool,
    pub connected: bool,
}

impl Device {
    /// Its name, or what kind of device it is and the end of its address.
    /// A gamepad often has no name until it is connected.
    pub fn label(&self) -> String {
        super::bt::label(&self.name, &self.mac, &self.icon)
    }
}

/// One kind of file on the Default apps page.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DefaultRow {
    pub label: &'static str,
    pub icon: &'static str,
    /// The app's name, or empty when nothing opens it.
    pub app: String,
    /// The user picked it, not the built-in order.
    pub picked: bool,
    /// (`.desktop` file, name, the one now).
    pub choices: Vec<(String, String, bool)>,
}

#[derive(Clone, Debug, Default)]
pub struct AppRow {
    pub file: String,
    pub name: String,
    pub shown: bool,
    /// A built-in symbol in place of the app's own icon; empty for its own.
    pub icon: String,
    /// Keeps running when sent to the background instead of pausing.
    pub background: bool,
    pub pinned: bool,
    /// The folder it sits in on home. Empty: none.
    pub folder: String,
    /// How it runs: in its sandbox or not, and what it may reach there.
    pub isolation: gh0st_core::apps::Isolation,
    /// Why it runs outside its sandbox whatever the user picks.
    pub exempt: Option<gh0st_core::apps::Exempt>,
    /// The applicable input switch and its current value.
    pub input_methods: Option<(&'static str, bool)>,
    /// One of ours: it takes keys from the shell, so it has no switch for
    /// the device's keyboard.
    pub ours: bool,
    /// It asks for Network tools (`X-Gh0st-Permissions=nettools`), so it
    /// has their switch.
    pub nettools: bool,
}

/// An app's sandbox rows: the switch, and what it may reach inside.
fn isolation_rows(a: &AppRow) -> Vec<Item> {
    use gh0st_core::apps::Exempt;
    let f = || a.file.clone();
    if a.exempt == Some(Exempt::BuiltIn) {
        return vec![Item::new(
            "shield",
            gh0st_core::i18n::tr("Isolation"),
            Value::Text(gh0st_core::i18n::tr("Built in").into()),
            Act::None,
        )];
    }
    let iso = a.isolation;
    let mut rows = vec![Item::new(
        "shield",
        gh0st_core::i18n::tr("Isolation"),
        Value::Toggle(iso.sandbox),
        Act::Set(Setting::AppIsolate(f())),
    )];
    if iso.sandbox {
        rows.extend([
            Item::new(
                "globe",
                gh0st_core::i18n::tr("Network"),
                Value::Toggle(iso.grants.network),
                Act::Set(Setting::AppNetwork(f())),
            ),
            Item::new(
                "camera",
                gh0st_core::i18n::tr("Camera"),
                Value::Toggle(iso.grants.camera),
                Act::Set(Setting::AppCamera(f())),
            ),
            Item::new(
                "mic",
                gh0st_core::i18n::tr("Microphone"),
                Value::Toggle(iso.grants.mic),
                Act::Set(Setting::AppMic(f())),
            ),
        ]);
        if !a.ours {
            rows.push(Item::new(
                "eye",
                gh0st_core::i18n::tr("Direct keyboard"),
                Value::Toggle(iso.grants.keyboard),
                Act::Set(Setting::AppKeyboard(f())),
            ));
        }
    }
    // In a sandbox or not: the helper checks the grant either way.
    if a.nettools {
        rows.push(Item::new(
            "crosshair",
            gh0st_core::i18n::tr("Network tools"),
            Value::Toggle(iso.grants.nettools),
            Act::Set(Setting::AppNetTools(f())),
        ));
    }
    if let Some((_, enabled)) = a.input_methods {
        rows.push(Item::new(
            "keyboard",
            gh0st_core::i18n::tr("Input methods"),
            Value::Toggle(enabled),
            Act::Set(Setting::AppInput(f())),
        ));
    }
    // In a sandbox or not: the helper checks the block list either way.
    if !a.ours {
        rows.push(Item::new(
            "skull",
            tr("Root access"),
            Value::Toggle(iso.grants.root),
            Act::Set(Setting::AppRoot(f())),
        ));
    }
    rows
}

/// Symbols an app's icon can be swapped for, after its own.
pub const APP_ICONS: &[&str] = &[
    "square-terminal",
    "code-xml",
    "folder",
    "camera",
    "globe",
    "keyboard",
    "monitor",
    "shopping-bag",
    "hard-drive",
    "shield",
    "user",
    "clock",
    "volume-2",
    "network",
    "bluetooth",
    "usb",
    "lock",
    "settings",
    "gh0st-components",
];

pub fn icon_label(icon: &str) -> String {
    if icon.is_empty() {
        return tr("Own").into();
    }
    let mut s = icon.replace(['-', '_'], " ");
    if let Some(f) = s.get_mut(0..1) {
        f.make_ascii_uppercase();
    }
    tr(&s).to_string()
}

/// The hotspot as Settings knows it. `name` is `None` until the helper has
/// made the profile, which it does the first time it turns on.
#[derive(Clone, Default)]
pub struct Hotspot {
    /// wlan0 is an access point.
    pub on: bool,
    /// "Starting…" while the helper works.
    pub busy: Option<&'static str>,
    pub name: Option<String>,
    pub psk: Option<String>,
    pub security: Security,
    /// Clients joined, from iw, while on.
    pub clients: Option<usize>,
}

impl Drop for Hotspot {
    fn drop(&mut self) {
        if let Some(psk) = &mut self.psk {
            // SAFETY: zeroes keep the string valid UTF-8.
            gh0st_core::password::wipe(unsafe { psk.as_bytes_mut() });
        }
    }
}

impl std::fmt::Debug for Hotspot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hotspot")
            .field("on", &self.on)
            .field("name", &self.name)
            .field("security", &self.security)
            .finish_non_exhaustive()
    }
}

/// What the pages show. `None` means not known yet: a helper is still out.
#[derive(Clone, Debug, Default)]
pub struct State {
    pub brightness: Option<u8>,
    pub dark_secs: i64,
    pub volume: Option<u8>,
    pub muted: bool,
    /// Where sound can play, and the name of where it plays now.
    pub outputs: Vec<super::output::Output>,
    pub output: String,
    pub layout: Layout,
    pub sort: Sort,
    pub palette: &'static str,
    pub language: gh0st_core::i18n::Language,
    pub input_method_states: Vec<(InputMethod, InputMethodState)>,
    pub pinyin_scheme: gh0st_app::PinyinScheme,
    pub pinyin_learn: bool,
    /// Every palette there is, and whether each is light: filled only for
    /// the Palette page, as it reads the scheme files.
    pub palettes: Vec<(&'static str, bool)>,
    /// `gh0st.wallpaper` as set, whether an own picture is kept, and the
    /// Pictures in ~/Pictures.
    pub wallpaper: String,
    pub own_picture: bool,
    pub pictures: Vec<String>,
    pub animations: bool,
    /// `gh0st.sounds`: the shell's and apps' ticks and chimes.
    pub sounds: bool,
    pub clock_24h: bool,
    /// The clipboard stays through the lock.
    pub clipboard_keep: bool,
    pub lock_media: bool,
    /// Apps add what they open to the recent list.
    pub recent_remember: bool,
    /// Files in the recent list now.
    pub recent_count: usize,
    pub apps: Vec<AppRow>,
    /// Settings > Default apps, one row per kind of file.
    pub defaults: Vec<DefaultRow>,
    pub wifi_on: bool,
    pub wifi_busy: Option<String>,
    pub networks: Vec<Network>,
    /// Saved Wi-Fi profiles, by name.
    pub profiles: Vec<String>,
    /// Every saved Wi-Fi and wired profile, as (name, type).
    pub conns: Vec<(String, String)>,
    /// The profile open on a connection page.
    pub conn: Option<Conn>,
    /// QR payload or an explanation while sharing a saved network.
    pub wifi_qr: Option<Result<(String, String, String), String>>,
    pub ifaces: Vec<Iface>,
    pub hotspot: Hotspot,
    pub bt_on: bool,
    pub bt_scanning: bool,
    /// The device a pair, connect or disconnect is working on, and the word
    /// its row shows meanwhile.
    pub bt_busy: Option<(String, &'static str)>,
    pub devices: Vec<Device>,
    pub zone: String,
    pub zones: Vec<String>,
    pub network_time: bool,
    pub ssh: bool,
    pub logs: Logs,
    /// NetworkManager's privacy settings, read from its config files.
    pub nm: NmPrivacy,
    /// `gh0st.lock.password`: the lock screen asks for the password.
    pub lock_password: bool,
    /// `gh0st.lock.after`: seconds of dark before a wake finds it locked.
    pub lock_after: i64,
    /// `gh0st.dark.wifi_off`: Wi-Fi goes off this long into the dark.
    pub dark_wifi: Option<i64>,
    /// The built-in Ethernet chip may suspend; None without it.
    pub usb_power: Option<bool>,
    /// `gh0st.drives.automount`: the shell mounts drives as they plug in.
    pub drive_automount: bool,
    /// The local date and time, "2026-11-21 14:32", when System opened.
    pub now: String,
    /// `gpu_mem` in config.txt, and what the firmware runs with now.
    pub gpu_mem: GpuMem,
    pub gpu_running: Option<u32>,
    /// The Wi-Fi country in cmdline.txt, and the one booted with: `None`
    /// when unknown, empty when the kernel was given none.
    pub country: Option<String>,
    pub country_running: Option<String>,
    /// (code, name), sorted by name. Loaded when the picker opens.
    pub countries: Vec<(String, String)>,
    /// What is typed on the Country page.
    pub country_query: String,
    /// Setup's Country step: a row keeps the world setting, as Skip would.
    pub country_skip: bool,
    /// The Wi-Fi country's zones from `zone.tab`.
    pub country_zones: Vec<String>,
    pub governor: String,
    pub hostname: String,
    /// Swap in MB from our drop-in (`None` with none), and the zram swap
    /// running now. 0 is off.
    pub swap_mb: Option<u32>,
    pub swap_running: Option<u32>,
    /// The compression in our drop-in, and the one zram runs with.
    pub swap_comp: Option<String>,
    pub swap_comp_running: Option<String>,
    pub swappiness: Option<u32>,
    /// What the update engine last wrote (docs/updates.md).
    pub updates: gh0st_core::update::State,
    /// The daily check's timer is enabled; None before the query answers.
    pub update_daily: Option<bool>,
    /// The pinned app being moved on the Apps page.
    pub moving: Option<String>,
    pub about: Vec<(String, String)>,
}

impl State {
    pub fn input_method_state(&self, method: InputMethod) -> InputMethodState {
        self.input_method_states
            .iter()
            .find_map(|&(entry, state)| (entry == method).then_some(state))
            .unwrap_or_else(|| method.default_state())
    }

    pub fn ip(&self) -> Option<&str> {
        self.ifaces
            .iter()
            .find(|i| !i.ipv4.is_empty() && i.name != "lo")
            .map(|i| i.ipv4.split('/').next().unwrap_or(&i.ipv4))
    }

    /// A boot file says something the running system doesn't yet.
    pub fn restart_needed(&self) -> bool {
        let gpu = match (self.gpu_mem, self.gpu_running) {
            (GpuMem::Set(n), Some(r)) => n != r,
            _ => false,
        };
        let country = match (&self.country, &self.country_running) {
            (Some(file), Some(now)) => file != now,
            _ => false,
        };
        gpu || country || self.swap_restart_needed()
    }

    /// A swap size or compression waits for a restart. The compression
    /// matters only while swap runs.
    pub fn swap_restart_needed(&self) -> bool {
        let size = match (self.swap_mb, self.swap_running) {
            (Some(file), Some(now)) => file != now,
            _ => false,
        };
        let comp = match (&self.swap_comp, &self.swap_comp_running, self.swap_running) {
            (Some(file), Some(now), Some(mb)) => mb > 0 && file != now,
            _ => false,
        };
        size || comp
    }

    /// The swap size Settings shows: what boots next, else what runs.
    pub fn swap_shown(&self) -> Option<u32> {
        self.swap_mb.or(self.swap_running)
    }

    pub(crate) fn country_name(&self, cc: &str) -> String {
        let english = self
            .countries
            .iter()
            .find(|(c, _)| c == cc)
            .map_or(cc, |(_, name)| name.as_str());
        territory_name(cc, english).to_owned()
    }

    pub fn active_ssid(&self) -> Option<&str> {
        self.networks
            .iter()
            .find(|n| n.active)
            .map(|n| n.ssid.as_str())
    }
}

pub fn dark_wifi_label(secs: Option<i64>) -> String {
    match secs {
        None => tr("Never").into(),
        Some(s) => tr_arg("After {count} min", "{count}", s / 60),
    }
}

pub fn lock_after_label(secs: i64) -> String {
    match secs {
        s if s < 0 => tr("By hand").into(),
        0 => tr("At once").into(),
        s => tr_arg("{count} min", "{count}", s / 60),
    }
}

pub fn dark_label(secs: i64) -> String {
    match secs {
        0 => tr("Never").into(),
        s if s < 60 => tr_arg("{count} s", "{count}", s),
        s => tr_arg("{count} min", "{count}", s / 60),
    }
}

fn pct(p: Option<u8>) -> String {
    p.map_or_else(|| "\u{2026}".into(), |p| format!("{p}%"))
}

fn on_off(on: bool) -> String {
    tr(if on { "On" } else { "Off" }).into()
}

/// The wallpaper setting as the Appearance row shows it.
pub fn wallpaper_label(v: &str) -> &'static str {
    match v {
        "aurora" => "Aurora",
        "contour" => "Contour",
        "picture" => "Yours",
        _ => "Off",
    }
}

/// The wallpapers a step goes through: the built-ins, the user's own once
/// one is kept, then none.
pub fn wallpapers(own: bool) -> Vec<&'static str> {
    let mut v: Vec<&'static str> = gh0st_ui::wallpaper::BUILTINS.to_vec();
    if own {
        v.push(gh0st_ui::wallpaper::OWN);
    }
    v.push(gh0st_ui::wallpaper::OFF);
    v
}

pub fn build(id: &PageId, s: &State) -> Page {
    let (title, body, keys): (&str, Body, Vec<(&'static str, &'static str)>) = match id {
        PageId::Root => ("Settings", Body::List(root(s)), vec![]),
        PageId::Display => (
            "Display",
            Body::List(vec![
                Item::new(
                    "sun",
                    gh0st_core::i18n::tr("Brightness"),
                    Value::Level(s.brightness.unwrap_or(0)),
                    Act::Set(Setting::Brightness),
                ),
                Item::new(
                    "clock",
                    gh0st_core::i18n::tr("Screen off after"),
                    Value::Choice(dark_label(s.dark_secs)),
                    Act::Set(Setting::DarkTime),
                ),
                Item::new(
                    "wifi-off",
                    gh0st_core::i18n::tr("Wi-Fi off in the dark"),
                    Value::Choice(dark_wifi_label(s.dark_wifi)),
                    Act::Set(Setting::DarkWifi),
                ),
            ]),
            vec![],
        ),
        PageId::Sound => (
            "Sound",
            Body::List(vec![
                Item::new(
                    "music",
                    gh0st_core::i18n::tr("Output"),
                    Value::Choice(
                        s.outputs
                            .iter()
                            .find(|o| o.name == s.output)
                            .map_or("Speaker", |o| o.label.as_str())
                            .into(),
                    ),
                    Act::Set(Setting::Output),
                ),
                Item::new(
                    "volume-2",
                    gh0st_core::i18n::tr("Volume"),
                    Value::Level(s.volume.unwrap_or(0)),
                    Act::Set(Setting::Volume),
                ),
                Item::new(
                    "",
                    gh0st_core::i18n::tr("Mute"),
                    Value::Toggle(s.muted),
                    Act::Set(Setting::Mute),
                ),
                Item::new(
                    "bell",
                    gh0st_core::i18n::tr("System sounds"),
                    Value::Toggle(s.sounds),
                    Act::Set(Setting::Sounds),
                ),
            ]),
            vec![],
        ),
        PageId::Appearance => (
            "Appearance",
            Body::List(vec![
                Item::new(
                    "globe",
                    gh0st_core::i18n::tr("Language"),
                    Value::TextChevron(s.language.choice_name().into()),
                    Act::Open(PageId::Choose(Choice::Language)),
                ),
                Item::new(
                    "layout-grid",
                    gh0st_core::i18n::tr("Home layout"),
                    Value::Choice(tr(s.layout.label()).into()),
                    Act::Set(Setting::Layout),
                ),
                Item::new(
                    "arrow-down-wide-narrow",
                    tr("Home sort"),
                    Value::Choice(tr(s.sort.label()).into()),
                    Act::Set(Setting::Sort),
                ),
                Item::new(
                    "palette",
                    gh0st_core::i18n::tr("Palette"),
                    Value::Choice(tr(s.palette).into()),
                    Act::Set(Setting::Palette),
                ),
                Item::new(
                    "images",
                    gh0st_core::i18n::tr("Wallpaper"),
                    Value::Choice(tr(wallpaper_label(&s.wallpaper)).into()),
                    Act::Set(Setting::Wallpaper),
                ),
                Item::new(
                    "folder",
                    gh0st_core::i18n::tr("Your picture"),
                    Value::Chevron,
                    Act::Open(PageId::Pictures),
                ),
                Item::new(
                    "arrow-left-right",
                    gh0st_core::i18n::tr("Animations"),
                    Value::Toggle(s.animations),
                    Act::Set(Setting::Animations),
                ),
                Item::new(
                    "clock",
                    gh0st_core::i18n::tr("Clock"),
                    Value::Choice(tr(if s.clock_24h { "24 h" } else { "12 h" }).into()),
                    Act::Set(Setting::Clock),
                ),
            ]),
            vec![],
        ),
        PageId::Input => (
            "Input",
            Body::List(vec![Item::new(
                "keyboard",
                tr("Input methods"),
                Value::Chevron,
                Act::Open(PageId::InputMethods),
            )]),
            vec![],
        ),
        PageId::InputMethods => {
            let mut rows = vec![Item::new(
                "keyboard",
                tr("Direct input"),
                Value::Text(tr("Default").into()),
                Act::None,
            )];
            rows.extend(InputMethod::ALL.into_iter().filter_map(|method| {
                let state = s.input_method_state(method);
                (state != InputMethodState::Available).then(|| {
                    Item::new(
                        "globe",
                        tr(method.label()),
                        Value::TextChevron(input_method_status(state).into()),
                        Act::Open(PageId::InputMethod(method)),
                    )
                })
            }));
            rows.extend([
                Item::new(
                    "plus",
                    tr("Add input method"),
                    Value::Chevron,
                    Act::Open(PageId::AddInputMethod),
                ),
                Item::new(
                    "arrow-left-right",
                    tr("Switch input method"),
                    Value::Text(tr("Ctrl+Space").into()),
                    Act::None,
                ),
            ]);
            ("Input methods", Body::List(rows), vec![])
        }
        PageId::AddInputMethod => {
            let mut languages = Vec::new();
            for method in InputMethod::ALL {
                let language = method.language();
                if !languages.contains(&language) {
                    languages.push(language);
                }
            }
            languages.sort_by_key(|language| tr(language.label()));
            (
                "Add input method",
                Body::List(
                    languages
                        .into_iter()
                        .map(|language| {
                            Item::new(
                                "globe",
                                tr(language.label()),
                                Value::Chevron,
                                Act::Open(PageId::InputLanguage(language)),
                            )
                        })
                        .collect(),
                ),
                vec![],
            )
        }
        PageId::InputLanguage(language) => (
            language.label(),
            Body::List(
                InputMethod::ALL
                    .into_iter()
                    .filter(|method| method.language() == *language)
                    .map(|method| {
                        let state = s.input_method_state(method);
                        let action = if state == InputMethodState::Enabled {
                            Act::Open(PageId::InputMethod(method))
                        } else {
                            Act::Run(Command::EnableInputMethod(method))
                        };
                        Item::new(
                            "keyboard",
                            tr(method.label()),
                            Value::TextChevron(input_method_status(state).into()),
                            action,
                        )
                    })
                    .collect(),
            ),
            vec![],
        ),
        PageId::InputMethod(method @ InputMethod::ChinesePinyin) => (
            method.label(),
            Body::List(vec![
                Item::new(
                    "keyboard",
                    tr("Enable input method"),
                    Value::Toggle(s.input_method_state(*method) == InputMethodState::Enabled),
                    Act::Set(Setting::InputMethod(*method)),
                ),
                Item::new(
                    "keyboard",
                    tr("Pinyin scheme"),
                    Value::TextChevron(
                        tr(match s.pinyin_scheme {
                            gh0st_app::PinyinScheme::Full => "Full Pinyin",
                            gh0st_app::PinyinScheme::Flypy => "Flypy",
                        })
                        .into(),
                    ),
                    Act::Open(PageId::Choose(Choice::PinyinScheme)),
                ),
                Item::new(
                    "keyboard",
                    tr("Learn from selections"),
                    Value::Toggle(s.pinyin_learn),
                    Act::Set(Setting::PinyinLearn),
                ),
                Item::new(
                    "trash",
                    tr("Clear selection history"),
                    Value::None,
                    Act::Run(Command::ClearPinyin),
                ),
            ]),
            vec![],
        ),
        PageId::Pictures => (
            "Your picture",
            Body::List(if s.pictures.is_empty() {
                vec![Item {
                    icon: Some("images"),
                    label: tr("No pictures in ~/Pictures").into(),
                    value: Value::None,
                    act: Act::None,
                    danger: false,
                }]
            } else {
                s.pictures
                    .iter()
                    .map(|f| {
                        Item::new(
                            "images",
                            f.clone(),
                            Value::None,
                            Act::Run(Command::SetPicture(f.clone())),
                        )
                    })
                    .collect()
            }),
            vec![],
        ),
        PageId::Apps => (
            "Apps",
            Body::List(
                s.apps
                    .iter()
                    .map(|a| Item {
                        icon: Some(match (a.pinned, s.moving.as_deref()) {
                            (_, Some(m)) if m == a.file => "arrow-up-down",
                            (true, _) => "pin",
                            _ => "",
                        }),
                        label: a.name.clone(),
                        value: if s.moving.as_deref() == Some(a.file.as_str()) {
                            Value::None
                        } else {
                            Value::TextChevron(
                                match (a.shown, a.background) {
                                    (false, _) => gh0st_core::i18n::tr("Hidden"),
                                    (true, true) => gh0st_core::i18n::tr("Runs in background"),
                                    (true, false) => "",
                                }
                                .into(),
                            )
                        },
                        act: if s.moving.as_deref() == Some(a.file.as_str()) {
                            Act::None
                        } else {
                            Act::Open(PageId::App(a.file.clone()))
                        },
                        danger: false,
                    })
                    .collect(),
            ),
            if s.moving.is_some() {
                vec![("Up Down", "move"), ("Enter", "done")]
            } else if s.apps.iter().filter(|a| a.pinned).count() > 1 {
                vec![("M", "move pin")]
            } else {
                vec![]
            },
        ),
        PageId::App(file) => {
            let a = s
                .apps
                .iter()
                .find(|a| a.file == *file)
                .cloned()
                .unwrap_or_default();
            let f = || a.file.clone();
            (
                "App",
                Body::List(
                    vec![
                        Item::new(
                            "layout-grid",
                            gh0st_core::i18n::tr("Show on home"),
                            Value::Toggle(a.shown),
                            Act::Set(Setting::AppShown(f())),
                        ),
                        Item::new(
                            "palette",
                            gh0st_core::i18n::tr("Icon"),
                            Value::Choice(icon_label(&a.icon)),
                            Act::Set(Setting::AppIcon(f())),
                        ),
                        Item::new(
                            "arrow-left-right",
                            gh0st_core::i18n::tr("Run in background"),
                            Value::Toggle(a.background),
                            Act::Set(Setting::AppBackground(f())),
                        ),
                        Item::new(
                            "pin",
                            gh0st_core::i18n::tr("Pinned"),
                            Value::Toggle(a.pinned),
                            Act::Set(Setting::AppPinned(f())),
                        ),
                        Item::new(
                            "folder",
                            gh0st_core::i18n::tr("Folder"),
                            Value::TextChevron(if a.folder.is_empty() {
                                gh0st_core::i18n::tr("None").into()
                            } else {
                                a.folder.clone()
                            }),
                            Act::Open(PageId::AppFolder(f())),
                        ),
                    ]
                    .into_iter()
                    .chain(isolation_rows(&a))
                    .collect(),
                ),
                vec![],
            )
        }
        PageId::Wifi => (
            "Wi-Fi",
            Body::List(wifi(s)),
            vec![("U", "scan"), ("Del", "forget")],
        ),
        PageId::Network => ("Network", Body::List(network(s)), vec![]),
        PageId::SavedWifi => ("Saved Wi-Fi", Body::List(saved_wifi(s)), vec![]),
        PageId::NetInfo => ("Network details", Body::Info(net_info(s)), vec![]),
        PageId::Hotspot => ("Hotspot", Body::List(hotspot(s)), vec![("U", "reload")]),
        PageId::HotspotQr => ("Join the hotspot", hotspot_qr(s), vec![]),
        PageId::Conn(name) => ("Connection", Body::List(conn(s, name)), vec![]),
        PageId::WifiQr(_) => ("Share Wi-Fi", wifi_qr(s), vec![]),
        PageId::Bluetooth => (
            "Bluetooth",
            Body::List(bluetooth(s)),
            vec![("U", "scan"), ("Del", "forget")],
        ),
        PageId::System => ("System", Body::List(system(s)), vec![]),
        PageId::Usb => ("USB", Body::List(usb(s)), vec![]),
        PageId::TimeZone(region) => ("Time zone", Body::List(zones(s, region.as_deref())), vec![]),
        PageId::CountryZones => ("Time zone", Body::List(country_zones(s)), vec![]),
        PageId::Advanced => ("Advanced", Body::List(advanced(s)), vec![]),
        PageId::Swap => ("Swap", Body::List(swap(s)), vec![]),
        PageId::DefaultApps => (
            "Default apps",
            Body::List(
                s.defaults
                    .iter()
                    .enumerate()
                    .map(|(i, d)| {
                        let value = if d.app.is_empty() {
                            tr("None").to_string()
                        } else {
                            d.app.clone()
                        };
                        Item::new(
                            d.icon,
                            tr(d.label),
                            Value::TextChevron(value),
                            Act::Open(PageId::DefaultFor(i)),
                        )
                    })
                    .collect(),
            ),
            vec![],
        ),
        PageId::DefaultFor(i) => {
            let d = s.defaults.get(*i).cloned().unwrap_or_default();
            let mut items: Vec<Item> = d
                .choices
                .iter()
                .map(|(file, name, now)| Item {
                    icon: Some(if *now { "check" } else { "" }),
                    label: name.clone(),
                    value: Value::None,
                    act: Act::Run(Command::SetDefault(*i, file.clone())),
                    danger: false,
                })
                .collect();
            if d.picked {
                items.push(Item::new(
                    "rotate-cw",
                    gh0st_core::i18n::tr("Built-in choice"),
                    Value::None,
                    Act::Run(Command::ResetDefault(*i)),
                ));
            }
            if items.is_empty() {
                items.push(Item::new(
                    "info",
                    gh0st_core::i18n::tr("No app opens these"),
                    Value::None,
                    Act::None,
                ));
            }
            (
                if d.label.is_empty() {
                    "Default apps"
                } else {
                    d.label
                },
                Body::List(items),
                vec![],
            )
        }
        PageId::AppFolder(file) => ("Folder", Body::List(app_folders(s, file)), vec![]),
        PageId::Choose(c) => (
            match c {
                Choice::GpuMem => "GPU memory",
                Choice::CpuMode => "CPU mode",
                Choice::Logs => "Logs",
                Choice::Compression => "Compression",
                Choice::Swappiness => "Swappiness",
                Choice::Palette => "Palette",
                Choice::Language => gh0st_core::i18n::tr("Language"),
                Choice::PinyinScheme => gh0st_core::i18n::tr("Pinyin scheme"),
            },
            Body::List(options(s, *c)),
            vec![],
        ),
        PageId::Country => ("Wi-Fi country", Body::List(countries(s)), vec![]),
        PageId::Privacy => ("Privacy", Body::List(privacy(s)), vec![]),
        PageId::Updates => ("Updates", Body::List(updates(s)), vec![]),
        PageId::Look => ("Device and look", Body::List(look(s)), vec![]),
        PageId::About => (
            "About",
            Body::Info(
                s.about
                    .iter()
                    .map(|(k, v)| Line::Readout(k.clone(), v.clone()))
                    .collect(),
            ),
            vec![],
        ),
    };
    let title = match id {
        PageId::App(file) => s
            .apps
            .iter()
            .find(|a| a.file == *file)
            .map_or_else(|| tr(title).to_string(), |a| a.name.clone()),
        PageId::Conn(name) => name.clone(),
        _ => tr(title).into(),
    };
    Page { title, body, keys }
}

fn root(s: &State) -> Vec<Item> {
    let link = |icon, label: &str, value: String, page| {
        Item::new(icon, tr(label), Value::TextChevron(value), Act::Open(page))
    };
    let wifi = if s.hotspot.on {
        tr("Hotspot").into()
    } else if !s.wifi_on {
        tr("Off").into()
    } else {
        s.active_ssid()
            .unwrap_or_else(|| tr("Not connected"))
            .into()
    };
    let sound = if s.muted {
        tr("Muted").into()
    } else {
        pct(s.volume)
    };
    vec![
        link("wifi", "Wi-Fi", wifi, PageId::Wifi),
        link(
            "radio-tower",
            "Hotspot",
            on_off(s.hotspot.on),
            PageId::Hotspot,
        ),
        link(
            "network",
            "Network",
            s.ip().unwrap_or("").into(),
            PageId::Network,
        ),
        link("bluetooth", "Bluetooth", on_off(s.bt_on), PageId::Bluetooth),
        link("sun", "Display", pct(s.brightness), PageId::Display),
        link("volume-2", "Sound", sound, PageId::Sound),
        link("usb", "USB", String::new(), PageId::Usb),
        link(
            "palette",
            "Appearance",
            tr(s.palette).into(),
            PageId::Appearance,
        ),
        link("keyboard", "Input", String::new(), PageId::Input),
        link(
            "layout-grid",
            "Apps",
            s.apps.iter().filter(|a| a.shown).count().to_string(),
            PageId::Apps,
        ),
        link("file", "Default apps", String::new(), PageId::DefaultApps),
        link("settings", "System", String::new(), PageId::System),
        link(
            "shield",
            "Privacy",
            tr(s.logs.label()).into(),
            PageId::Privacy,
        ),
        link("info", "About", String::new(), PageId::About),
    ]
}

fn input_method_status(state: InputMethodState) -> &'static str {
    tr(match state {
        InputMethodState::Available => "Add",
        InputMethodState::Disabled => "Disabled",
        InputMethodState::Enabled => "Enabled",
    })
}

fn wifi(s: &State) -> Vec<Item> {
    let mut out = vec![Item::new(
        "wifi",
        "Wi-Fi",
        Value::Toggle(s.wifi_on),
        Act::Set(Setting::WifiRadio),
    )];
    if s.hotspot.on {
        out.push(Item::new(
            "radio-tower",
            gh0st_core::i18n::tr("Hotspot is on"),
            Value::Chevron,
            Act::Open(PageId::Hotspot),
        ));
        return out;
    }
    if !s.wifi_on {
        return out;
    }
    for n in &s.networks {
        let busy = s.wifi_busy.as_deref() == Some(n.ssid.as_str());
        out.push(Item {
            icon: Some(if n.active { "check" } else { "" }),
            label: n.ssid.clone(),
            value: if busy {
                Value::Text(gh0st_core::i18n::tr("Joining\u{2026}").into())
            } else {
                Value::Signal {
                    level: n.bars,
                    secure: n.secure,
                }
            },
            act: if n.active && n.known {
                Act::Open(PageId::Conn(n.ssid.clone()))
            } else {
                Act::Run(Command::Join(n.ssid.clone()))
            },
            danger: false,
        });
    }
    out.push(Item {
        icon: Some("search"),
        label: tr("Join hidden network").into(),
        value: Value::Chevron,
        act: Act::Run(Command::JoinHidden),
        danger: false,
    });
    out.push(Item::new(
        "battery-full",
        gh0st_core::i18n::tr("Power saving"),
        Value::Toggle(s.nm.wifi_powersave),
        Act::Set(Setting::WifiPowersave),
    ));
    out
}

/// The access point: on or off, what to join it with, who has.
fn hotspot(s: &State) -> Vec<Item> {
    let h = &s.hotspot;
    let toggle = match h.busy {
        Some(word) => Value::Text(tr(word).into()),
        None => Value::Toggle(h.on),
    };
    let unset = || tr("Made when first on").to_string();
    let mut out = vec![
        Item::new(
            "radio-tower",
            gh0st_core::i18n::tr("Hotspot"),
            toggle,
            Act::Set(Setting::Hotspot),
        ),
        Item::new(
            "pencil",
            gh0st_core::i18n::tr("Name"),
            Value::TextChevron(h.name.clone().unwrap_or_else(unset)),
            Act::Run(Command::HotspotName),
        ),
        Item::new(
            "lock",
            gh0st_core::i18n::tr("Password"),
            Value::TextChevron(h.psk.as_ref().map_or_else(unset, |_| "\u{2022}".repeat(8))),
            Act::Run(Command::HotspotPassword),
        ),
        Item::new(
            "shield",
            gh0st_core::i18n::tr("Security"),
            Value::Choice(tr(h.security.label()).into()),
            Act::Set(Setting::HotspotSecurity),
        ),
        if h.name.is_some() && h.psk.is_some() {
            Item::new(
                "qr-code",
                gh0st_core::i18n::tr("Show QR code"),
                Value::Chevron,
                Act::Open(PageId::HotspotQr),
            )
        } else {
            Item::new(
                "qr-code",
                gh0st_core::i18n::tr("Show QR code"),
                Value::Off("turn it on first"),
                Act::None,
            )
        },
    ];
    if h.on {
        let n = h
            .clients
            .map_or_else(|| "\u{2026}".into(), |n| n.to_string());
        out.push(Item::new(
            "user",
            gh0st_core::i18n::tr("Devices"),
            Value::Text(n),
            Act::None,
        ));
    }
    out
}

fn hotspot_qr(s: &State) -> Body {
    let h = &s.hotspot;
    let (Some(name), Some(psk)) = (&h.name, &h.psk) else {
        return Body::List(vec![]);
    };
    Body::Qr {
        text: hotspot::wifi_qr(name, psk, h.security),
        lines: vec![
            ("Name".into(), name.clone()),
            ("Password".into(), psk.clone()),
            ("This device".into(), hotspot::ADDRESS.into()),
        ],
    }
}

fn wifi_qr(s: &State) -> Body {
    match &s.wifi_qr {
        Some(Ok((name, password, text))) => Body::Qr {
            text: text.clone(),
            lines: vec![
                ("Network".into(), name.clone()),
                (
                    "Password".into(),
                    if password.is_empty() {
                        "None".into()
                    } else {
                        password.clone()
                    },
                ),
            ],
        },
        Some(Err(message)) => Body::Info(vec![Line::Wide(message.clone())]),
        None => Body::Info(vec![Line::Wide("Reading network...".into())]),
    }
}

/// The servers as the page shows them, or "Automatic".
pub fn dns_label(dns: &str) -> String {
    if dns.is_empty() {
        tr("Automatic").into()
    } else {
        dns.replace(',', ", ")
    }
}

/// DNS for every connection: Automatic or Custom, and the servers under
/// it, as a connection's IPv4 and its fields. Then one row per device. Wi-Fi opens the
/// Wi-Fi page, where its networks and their settings live. A cable opens
/// its connection: the active one, or with no cable, the saved profile.
fn network(s: &State) -> Vec<Item> {
    let custom = !s.nm.dns.is_empty();
    let dns = Item::new(
        "globe",
        "DNS",
        Value::Choice(
            if custom {
                gh0st_core::i18n::tr("Custom")
            } else {
                gh0st_core::i18n::tr("Automatic")
            }
            .into(),
        ),
        Act::Set(Setting::Dns),
    );
    let servers = if custom {
        Item::new(
            "",
            gh0st_core::i18n::tr("Servers"),
            Value::TextChevron(dns_label(&s.nm.dns)),
            Act::Run(Command::DnsServers),
        )
    } else {
        Item::new(
            "",
            gh0st_core::i18n::tr("Servers"),
            Value::Off("the network's"),
            Act::None,
        )
    };
    let devices = s.ifaces.iter().map(|i| {
        let wifi = i.name.starts_with("wl");
        if i.connection == hotspot::CONN {
            return Item::new(
                "radio-tower",
                gh0st_core::i18n::tr_arg("{name} · Hotspot", "{name}", &i.name),
                Value::TextChevron(hotspot::ADDRESS.into()),
                Act::Open(PageId::Hotspot),
            );
        }
        let open = if wifi {
            Some(PageId::Wifi)
        } else if !i.connection.is_empty() {
            Some(PageId::Conn(i.connection.clone()))
        } else {
            s.conns
                .iter()
                .find(|(_, t)| t == "802-3-ethernet")
                .map(|(n, _)| PageId::Conn(n.clone()))
        };
        let value = if i.ipv4.is_empty() {
            i.state.clone()
        } else {
            i.ipv4.split('/').next().unwrap_or(&i.ipv4).to_string()
        };
        Item {
            icon: Some(if wifi { "wifi" } else { "ethernet-port" }),
            label: if i.connection.is_empty() {
                i.name.clone()
            } else {
                format!("{} \u{00b7} {}", i.name, i.connection)
            },
            value: if open.is_some() {
                Value::TextChevron(value)
            } else {
                Value::Text(value)
            },
            act: open.map_or(Act::None, Act::Open),
            danger: false,
        }
    });
    let details = Item::new(
        "info",
        gh0st_core::i18n::tr("Network details"),
        Value::Chevron,
        Act::Open(PageId::NetInfo),
    );
    let saved = Item::new(
        "wifi",
        gh0st_core::i18n::tr("Saved Wi-Fi"),
        Value::Chevron,
        Act::Open(PageId::SavedWifi),
    );
    [dns, servers]
        .into_iter()
        .chain(devices)
        .chain([details, saved])
        .collect()
}

fn saved_wifi(s: &State) -> Vec<Item> {
    if s.profiles.is_empty() {
        return vec![Item::new(
            "",
            gh0st_core::i18n::tr("No saved networks"),
            Value::None,
            Act::None,
        )];
    }
    s.profiles
        .iter()
        .map(|name| {
            Item::new(
                "wifi",
                name,
                Value::Chevron,
                Act::Open(PageId::Conn(name.clone())),
            )
        })
        .collect()
}

/// Every interface as read-only lines: what it is joined to, its addresses,
/// its MAC and its link. For finding the device on a network, or checking
/// which MAC a router sees.
fn net_info(s: &State) -> Vec<Line> {
    let mut out = Vec::new();
    if !s.hostname.is_empty() {
        out.push(Line::Readout("Name".into(), s.hostname.clone()));
    }
    let line = |k: &str, v: &str| Line::Readout(k.into(), v.into());
    for i in &s.ifaces {
        let what = match i.kind.as_str() {
            "wifi" => "Wi-Fi",
            "ethernet" => "Ethernet",
            _ => "Link",
        };
        out.push(Line::Head(gh0st_core::i18n::tr_args(
            "{type} {device}",
            &[("{type}", tr(what)), ("{device}", &i.name)],
        )));
        out.push(line("State", tr(&i.state)));
        if !i.connection.is_empty() {
            out.push(line("Network", &i.connection));
        }
        if i.kind == "wifi"
            && let Some(n) = s.networks.iter().find(|n| n.active)
        {
            out.push(line(
                "Signal",
                &gh0st_core::i18n::tr_arg("{count} of 4 bars", "{count}", n.bars),
            ));
        }
        if !i.ipv4.is_empty() {
            out.push(line("IPv4", &i.ipv4));
        }
        if !i.gateway.is_empty() {
            out.push(line("Gateway", &i.gateway));
        }
        if !i.dns.is_empty() {
            out.push(line("DNS", &i.dns));
        }
        if !i.dns6.is_empty() {
            if i.dns.is_empty() {
                out.push(line("DNS", ""));
            }
            out.extend(i.dns6.iter().map(|d| Line::Wide(d.clone())));
        }
        if !i.domain.is_empty() {
            out.push(line("Domain", &i.domain));
        }
        if !i.ipv6.is_empty() {
            out.push(line("IPv6", ""));
            for a in &i.ipv6 {
                out.push(Line::Wide(a.split('/').next().unwrap_or(a).to_string()));
            }
        }
        if !i.mac.is_empty() {
            out.push(line("MAC", &i.mac));
        }
        if let Some(mb) = i.speed {
            out.push(line("Speed", &format!("{mb} Mb/s")));
        }
    }
    if s.ifaces.is_empty() {
        out.push(line("Network", "Reading\u{2026}"));
    }
    out
}

fn conn(s: &State, name: &str) -> Vec<Item> {
    let Some(c) = s.conn.as_ref().filter(|c| c.name == name) else {
        return vec![Item::new(
            "",
            gh0st_core::i18n::tr("Reading\u{2026}"),
            Value::None,
            Act::None,
        )];
    };
    let shown = |v: &str, fallback: &str| {
        if v.is_empty() {
            tr(fallback).to_string()
        } else {
            v.to_string()
        }
    };
    let auto_ip = !c.manual;
    let address = if auto_ip {
        shown(&c.current, "Automatic")
    } else {
        shown(&c.address, "None")
    };
    let mut items = vec![
        Item::new(
            "check",
            gh0st_core::i18n::tr("Connect on its own"),
            Value::Toggle(c.autoconnect),
            Act::Set(Setting::ConnAuto),
        ),
        Item::new(
            "network",
            "IPv4",
            Value::Choice(
                if c.manual {
                    gh0st_core::i18n::tr("Manual")
                } else {
                    gh0st_core::i18n::tr("Automatic")
                }
                .into(),
            ),
            Act::Set(Setting::ConnMethod),
        ),
        Item::new(
            "",
            gh0st_core::i18n::tr("Address"),
            Value::TextChevron(address),
            Act::Run(Command::ConnEdit(ConnField::Address)),
        ),
        Item::new(
            "",
            gh0st_core::i18n::tr("Gateway"),
            Value::TextChevron(shown(
                &c.gateway,
                if auto_ip { "Automatic" } else { "None" },
            )),
            Act::Run(Command::ConnEdit(ConnField::Gateway)),
        ),
        // DNS for every connection takes the place of this one's.
        if s.nm.dns.is_empty() {
            Item::new(
                "",
                "DNS",
                Value::TextChevron(shown(&c.dns, "Automatic")),
                Act::Run(Command::ConnEdit(ConnField::Dns)),
            )
        } else {
            Item::new("", "DNS", Value::Off("set in Network"), Act::None)
        },
        Item::new(
            "shield",
            "MAC",
            Value::Choice(super::net::mac_label(&c.mac)),
            Act::Set(Setting::ConnMac),
        ),
        Item::new(
            "arrow-left-right",
            gh0st_core::i18n::tr("Reconnect"),
            Value::None,
            Act::Run(Command::ConnUp),
        ),
    ];
    // NetworkManager makes the cable's profile itself, and once that one is
    // deleted it never makes it again: the cable would stay off for good.
    if c.wifi {
        items.push(Item::new(
            "qr-code",
            gh0st_core::i18n::tr("Share Wi-Fi"),
            Value::None,
            Act::Open(PageId::WifiQr(name.to_string())),
        ));
        items.push(Item {
            danger: true,
            ..Item::new(
                "power",
                gh0st_core::i18n::tr("Forget"),
                Value::None,
                Act::Run(Command::ConnForget),
            )
        });
    }
    items
}

fn bluetooth(s: &State) -> Vec<Item> {
    let mut out = vec![Item::new(
        "bluetooth",
        "Bluetooth",
        Value::Toggle(s.bt_on),
        Act::Set(Setting::Bluetooth),
    )];
    if !s.bt_on {
        return out;
    }
    // A scan clears what the last one found; what it finds joins as it comes.
    for d in &s.devices {
        let busy = s.bt_busy.as_ref().filter(|b| b.0 == d.path);
        let state = if let Some((_, word)) = busy {
            word
        } else if d.connected {
            "Connected"
        } else if d.paired {
            "Paired"
        } else {
            ""
        };
        out.push(Item {
            icon: Some(super::bt::icon(&d.icon, d.connected)),
            label: d.label(),
            value: Value::Text(tr(state).into()),
            act: Act::Run(Command::Device(d.path.clone())),
            danger: false,
        });
    }
    out.push(Item {
        icon: Some("search"),
        label: tr("Scan for devices").into(),
        value: if s.bt_scanning {
            Value::Text(gh0st_core::i18n::tr("Scanning\u{2026}").into())
        } else {
            Value::None
        },
        act: Act::Run(Command::BtScan),
        danger: false,
    });
    out
}

/// The private defaults, each switchable. Settings > Privacy and setup's
/// privacy step show the same rows. Each setting has one home: SSH and
/// network time are on System, Bluetooth on its page, the daily update
/// check on Updates. The private MAC addresses are the image's, set at
/// install, and a network's own choice is on its connection page.
pub fn privacy(s: &State) -> Vec<Item> {
    let set = |icon, label, on, what| Item::new(icon, tr(label), Value::Toggle(on), Act::Set(what));
    let mut v = vec![
        set(
            "tag",
            "Send device name",
            s.nm.send_hostname,
            Setting::SendHostname,
        ),
        set(
            "globe",
            "IPv6 privacy address",
            s.nm.ip6_privacy,
            Setting::Ip6Privacy,
        ),
        set(
            "copy",
            "Keep copied text on lock",
            s.clipboard_keep,
            Setting::ClipboardKeep,
        ),
        set(
            "music",
            "Music on lock screen",
            s.lock_media,
            Setting::LockMedia,
        ),
        set(
            "clock",
            "Remember recent files",
            s.recent_remember,
            Setting::RecentRemember,
        ),
        Item::new(
            "hard-drive",
            gh0st_core::i18n::tr("Keep logs"),
            Value::TextChevron(tr(s.logs.label()).into()),
            Act::Open(PageId::Choose(Choice::Logs)),
        ),
    ];
    // Only with something to clear: none at first-boot setup, which shows
    // these rows too.
    if s.recent_count > 0 {
        let clear = Item {
            danger: true,
            ..Item::new(
                "trash-2",
                gh0st_core::i18n::tr("Clear recent files"),
                Value::Text(s.recent_count.to_string()),
                Act::Run(Command::ClearRecent),
            )
        };
        v.insert(4, clear);
    }
    v
}

/// The System row's word for the updates: "3 ready", "Up to date".
pub fn updates_value(u: &gh0st_core::update::State) -> String {
    use gh0st_core::update::Outcome;
    match u.outcome {
        _ if !u.packages.is_empty() => tr_arg("{count} ready", "{count}", u.packages.len()),
        Outcome::None if u.checked == 0 => String::new(),
        Outcome::Ok | Outcome::None => tr("Up to date").into(),
        _ => tr("Not checked").into(),
    }
}

fn updates(s: &State) -> Vec<Item> {
    use gh0st_core::update::{self, Outcome};
    let u = &s.updates;
    let (label, value) = match u.outcome {
        _ if !u.packages.is_empty() => {
            let n = u.packages.len();
            let label = if n == 1 {
                tr("1 update ready").to_string()
            } else {
                tr_arg("{count} updates ready", "{count}", n)
            };
            (label, update::size_text(u.download()))
        }
        Outcome::None if u.checked == 0 => (tr("Not checked yet").into(), String::new()),
        Outcome::Ok | Outcome::None => (tr("Up to date").into(), String::new()),
        _ => (update::failure_message(u.outcome, &u.why), String::new()),
    };
    let last = if u.checked == 0 {
        tr("Never").to_string()
    } else {
        check_time(u.checked, s.clock_24h)
    };
    vec![
        Item::new(
            "download",
            label,
            Value::TextChevron(value),
            Act::Run(Command::OpenUpdates),
        ),
        Item::new(
            "refresh-cw",
            gh0st_core::i18n::tr("Check daily"),
            Value::Toggle(s.update_daily.unwrap_or(true)),
            Act::Set(Setting::UpdateDaily),
        ),
        Item::new(
            "flag",
            gh0st_core::i18n::tr("Channel"),
            Value::Choice(tr(update::channel_name(&u.channel)).into()),
            Act::Set(Setting::UpdateChannel),
        ),
        Item::new(
            "clock",
            gh0st_core::i18n::tr("Last check"),
            Value::Text(last),
            Act::None,
        ),
    ]
}

/// "Today 09:12", "21 Nov 09:12".
fn check_time(epoch: u64, h24: bool) -> String {
    use gh0st_core::rt;
    let t = rt::local_at(epoch as i64);
    let now = rt::local_at(gh0st_core::notify::now_secs() as i64);
    let clock = rt::clock_format(t.hour, t.minute, h24);
    if (t.year, t.yday) == (now.year, now.yday) {
        tr_arg("Today {time}", "{time}", clock)
    } else {
        tr_args(
            "{day} {month} {time}",
            &[
                ("{day}", &t.day.to_string()),
                ("{month}", tr(rt::month_short(t.month))),
                ("{time}", &clock),
            ],
        )
    }
}

/// Setup's device name and look.
fn look(s: &State) -> Vec<Item> {
    vec![
        Item::new(
            "tag",
            gh0st_core::i18n::tr("Device name"),
            Value::TextChevron(s.hostname.clone()),
            Act::Run(Command::DeviceName),
        ),
        Item::new(
            "layout-grid",
            gh0st_core::i18n::tr("Home layout"),
            Value::Choice(tr(s.layout.label()).into()),
            Act::Set(Setting::Layout),
        ),
        Item::new(
            "palette",
            gh0st_core::i18n::tr("Palette"),
            Value::Choice(tr(s.palette).into()),
            Act::Set(Setting::Palette),
        ),
        Item::new(
            "clock",
            gh0st_core::i18n::tr("Clock"),
            Value::Choice(tr(if s.clock_24h { "24 h" } else { "12 h" }).into()),
            Act::Set(Setting::Clock),
        ),
    ]
}

/// "2026-11-21 14:32" as year, month, day, hour and minute.
pub fn parse_date_time(s: &str) -> Option<(i32, u32, u32, u32, u32)> {
    let (date, time) = s.trim().split_once(' ')?;
    let mut d = date.split('-').map(|p| p.parse::<u32>().ok());
    let (y, mon, day) = (d.next()??, d.next()??, d.next()??);
    let (h, min) = time.trim().split_once(':')?;
    let (h, min) = (h.parse::<u32>().ok()?, min.parse::<u32>().ok()?);
    let ok = d.next().is_none()
        && (2024..2100).contains(&y)
        && (1..=12).contains(&mon)
        && (1..=31).contains(&day)
        && h < 24
        && min < 60;
    ok.then_some((y as i32, mon, day, h, min))
}

fn system(s: &State) -> Vec<Item> {
    vec![
        Item::new(
            "globe",
            gh0st_core::i18n::tr("Time zone"),
            Value::TextChevron(zone_name(&s.zone).into()),
            Act::Open(PageId::TimeZone(None)),
        ),
        Item::new(
            "clock",
            gh0st_core::i18n::tr("Network time"),
            Value::Toggle(s.network_time),
            Act::Set(Setting::NetworkTime),
        ),
        Item::new(
            "square-terminal",
            "SSH",
            Value::Toggle(s.ssh),
            Act::Set(Setting::Ssh),
        ),
        Item::new(
            "clock",
            // Not "Clock": that is Appearance's 12 or 24 h.
            gh0st_core::i18n::tr("Date"),
            Value::TextChevron(s.now.clone()),
            Act::Run(Command::SetTime),
        ),
        Item::new(
            "lock",
            gh0st_core::i18n::tr("Password"),
            Value::Chevron,
            Act::Run(Command::Password),
        ),
        Item::new(
            "lock",
            gh0st_core::i18n::tr("Unlock with password"),
            Value::Toggle(s.lock_password),
            Act::Set(Setting::LockPassword),
        ),
        Item::new(
            "timer",
            gh0st_core::i18n::tr("Lock after"),
            Value::Choice(lock_after_label(s.lock_after)),
            Act::Set(Setting::LockAfter),
        ),
        Item::new(
            "download",
            gh0st_core::i18n::tr("Updates"),
            Value::TextChevron(updates_value(&s.updates)),
            Act::Open(PageId::Updates),
        ),
        Item::new(
            "sliders-horizontal",
            gh0st_core::i18n::tr("Advanced"),
            Value::TextChevron(if s.restart_needed() {
                tr("Restart needed").into()
            } else {
                String::new()
            }),
            Act::Open(PageId::Advanced),
        ),
        // No Power off: the side switch shuts down in full, and a power off
        // from here would only halt with the power still on.
        Item::new(
            "power",
            gh0st_core::i18n::tr("Restart"),
            Value::None,
            Act::Run(Command::Restart),
        ),
    ]
}

fn usb(s: &State) -> Vec<Item> {
    let mut out = vec![Item::new(
        "hard-drive",
        gh0st_core::i18n::tr("Auto-mount drives"),
        Value::Toggle(s.drive_automount),
        Act::Set(Setting::DriveAutomount),
    )];
    if let Some(on) = s.usb_power {
        out.push(Item::new(
            "usb",
            gh0st_core::i18n::tr("USB power saving"),
            Value::Toggle(on),
            Act::Set(Setting::UsbPower),
        ));
    }
    out
}

fn advanced(s: &State) -> Vec<Item> {
    let pick = |c| Act::Open(PageId::Choose(c));
    let gpu = match s.gpu_mem {
        GpuMem::Set(n) => Item::new(
            "memory-stick",
            gh0st_core::i18n::tr("GPU memory"),
            Value::TextChevron(format!("{n} MB")),
            pick(Choice::GpuMem),
        ),
        GpuMem::Absent => Item::new(
            "memory-stick",
            gh0st_core::i18n::tr("GPU memory"),
            Value::TextChevron(gh0st_core::i18n::tr("Default").into()),
            pick(Choice::GpuMem),
        ),
        GpuMem::Unsupported => Item::new(
            "memory-stick",
            gh0st_core::i18n::tr("GPU memory"),
            Value::Text(gh0st_core::i18n::tr("Set by hand").into()),
            Act::None,
        ),
    };
    let cpu = match CpuMode::from_governor(&s.governor) {
        Some(m) => tr(m.label()).to_string(),
        None if s.governor.is_empty() => tr("Unknown").into(),
        None => s.governor.clone(),
    };
    let mut out = vec![
        gpu,
        Item::new(
            "arrow-up-down",
            gh0st_core::i18n::tr("Swap"),
            Value::TextChevron(swap_size(s)),
            Act::Open(PageId::Swap),
        ),
        Item::new(
            "flag",
            gh0st_core::i18n::tr("Wi-Fi country"),
            Value::TextChevron(
                s.country
                    .as_deref()
                    .map_or_else(String::new, |c| s.country_name(c)),
            ),
            Act::Open(PageId::Country),
        ),
        Item::new(
            "cpu",
            gh0st_core::i18n::tr("CPU mode"),
            Value::TextChevron(cpu),
            pick(Choice::CpuMode),
        ),
        Item::new(
            "tag",
            gh0st_core::i18n::tr("Device name"),
            Value::TextChevron(s.hostname.clone()),
            Act::Run(Command::DeviceName),
        ),
    ];
    // Last, so the rows above keep their places when it comes and goes.
    if s.restart_needed() {
        out.push(Item::new(
            "rotate-cw",
            gh0st_core::i18n::tr("Restart to apply"),
            Value::None,
            Act::Run(Command::Restart),
        ));
    }
    out
}

fn swap_size(s: &State) -> String {
    match s.swap_shown() {
        Some(0) => tr("Off").into(),
        Some(n) => format!("{n} MB"),
        None => "\u{2026}".into(),
    }
}

fn swap(s: &State) -> Vec<Item> {
    let known = |v: Option<String>| v.unwrap_or_else(|| "\u{2026}".into());
    let mut out = vec![
        Item::new(
            "memory-stick",
            gh0st_core::i18n::tr("Size"),
            Value::TextChevron(swap_size(s)),
            Act::Run(Command::SwapSize),
        ),
        Item::new(
            "zoom-out",
            gh0st_core::i18n::tr("Compression"),
            Value::TextChevron(known(
                s.swap_comp.clone().or_else(|| s.swap_comp_running.clone()),
            )),
            Act::Open(PageId::Choose(Choice::Compression)),
        ),
        Item::new(
            "arrow-left-right",
            gh0st_core::i18n::tr("Swappiness"),
            Value::TextChevron(known(s.swappiness.map(|n| n.to_string()))),
            Act::Open(PageId::Choose(Choice::Swappiness)),
        ),
    ];
    if s.swap_restart_needed() {
        out.push(Item::new(
            "rotate-cw",
            gh0st_core::i18n::tr("Restart to apply"),
            Value::None,
            Act::Run(Command::Restart),
        ));
    }
    out
}

fn comp_note(alg: &str) -> &'static str {
    tr(match alg {
        "zstd" => "Default, packs the most",
        "lz4" => "Fastest, packs less",
        "lzo-rle" => "Fast, packs less",
        _ => "",
    })
}

fn swappiness_note(n: u32) -> &'static str {
    tr(match n {
        10 => "Drops file cache first",
        60 => "Kernel default",
        100 => "Gh0st OS default",
        150 => "Swaps apps sooner",
        200 => "Swaps apps first",
        _ => "",
    })
}

fn gpu_note(mb: u32) -> &'static str {
    tr(match mb {
        16 => "No camera or video",
        32 => "Camera may fail",
        64 => "Default",
        128 => "Stock",
        n if n > 128 => "Less RAM for apps",
        _ => "",
    })
}

fn cpu_note(m: CpuMode) -> &'static str {
    tr(match m {
        CpuMode::Balanced => "Follows the load",
        CpuMode::PowerSaver => "Holds 600 MHz",
        CpuMode::Performance => "Holds 1 GHz",
    })
}

/// An app's folder choices: none, each folder home has, the current one
/// checked, and a new one.
fn app_folders(s: &State, file: &str) -> Vec<Item> {
    let now = s
        .apps
        .iter()
        .find(|a| a.file == file)
        .map_or("", |a| a.folder.as_str());
    let mut names: Vec<&str> = s
        .apps
        .iter()
        .map(|a| a.folder.as_str())
        .filter(|f| !f.is_empty())
        .collect();
    names.sort_by_cached_key(|n| n.to_lowercase());
    names.dedup();
    let row = |label: &str, name: &str| Item {
        icon: Some(if name == now { "check" } else { "" }),
        label: label.into(),
        value: Value::None,
        act: Act::Run(Command::SetAppFolder(file.into(), name.into())),
        danger: false,
    };
    std::iter::once(row(tr("No folder"), ""))
        .chain(names.into_iter().map(|n| row(n, n)))
        .chain(std::iter::once(Item {
            icon: Some("plus"),
            label: tr("New folder\u{2026}").into(),
            value: Value::None,
            act: Act::Run(Command::AppFolder(file.into())),
            danger: false,
        }))
        .collect()
}

/// A choice's options, the current one checked.
fn options(s: &State, c: Choice) -> Vec<Item> {
    let row = |label: String, note: &str, word: String, here: bool| Item {
        icon: Some(if here { "check" } else { "" }),
        label,
        value: Value::Text(note.into()),
        act: Act::Run(Command::Choose(c, word)),
        danger: false,
    };
    match c {
        Choice::GpuMem => sysconf::GPU_MEMS
            .iter()
            .map(|&mb| {
                row(
                    format!("{mb} MB"),
                    gpu_note(mb),
                    mb.to_string(),
                    s.gpu_mem == GpuMem::Set(mb),
                )
            })
            .collect(),
        Choice::CpuMode => {
            let now = CpuMode::from_governor(&s.governor);
            CpuMode::ALL
                .iter()
                .map(|&m| {
                    row(
                        tr(m.label()).into(),
                        cpu_note(m),
                        m.verb().into(),
                        now == Some(m),
                    )
                })
                .collect()
        }
        Choice::Logs => Logs::ALL
            .iter()
            .map(|&l| {
                row(
                    tr(l.label()).into(),
                    tr(l.note()),
                    l.verb().into(),
                    s.logs == l,
                )
            })
            .collect(),
        Choice::Compression => {
            let now = s.swap_comp.as_deref().or(s.swap_comp_running.as_deref());
            sysconf::COMPRESSIONS
                .iter()
                .map(|&a| row(a.into(), comp_note(a), a.into(), now == Some(a)))
                .collect()
        }
        Choice::Swappiness => sysconf::SWAPPINESS
            .iter()
            .map(|&n| {
                row(
                    n.to_string(),
                    swappiness_note(n),
                    n.to_string(),
                    s.swappiness == Some(n),
                )
            })
            .collect(),
        Choice::Language => gh0st_core::i18n::Language::ALL
            .iter()
            .map(|&language| {
                row(
                    language.choice_name().into(),
                    "",
                    language.code().into(),
                    s.language == language,
                )
            })
            .collect(),
        Choice::PinyinScheme => gh0st_app::PinyinScheme::ALL
            .iter()
            .map(|&scheme| {
                row(
                    scheme.name().into(),
                    "",
                    scheme.code().into(),
                    s.pinyin_scheme == scheme,
                )
            })
            .collect(),
        Choice::Palette => s
            .palettes
            .iter()
            .map(|&(name, light)| {
                let note = if light { "Light" } else { "Dark" };
                row(tr(name).into(), tr(note), name.into(), s.palette == name)
            })
            .collect(),
    }
}

/// The first letter of a country's name, which groups the picker.
pub fn initial(name: &str) -> char {
    name.chars().next().map_or(' ', |c| c.to_ascii_uppercase())
}

/// Countries entered as a name, an ISO code, full Pinyin or Pinyin initials.
fn countries(s: &State) -> Vec<Item> {
    let here = s.country.as_deref();
    let q = s.country_query.trim().to_lowercase();
    let pinyin_query = q.replace([' ', '\'', '’', '-'], "").replace('ü', "v");
    let latin = !pinyin_query.is_empty() && pinyin_query.bytes().all(|c| c.is_ascii_lowercase());
    let mark = |yes: bool| Some(if yes { "check" } else { "" });
    let rank = |cc: &str, name: &str, chinese: &str| -> Option<u8> {
        if q.is_empty() {
            return Some(0);
        }
        let others = std::iter::once(cc)
            .chain(gh0st_core::sysconf::country_aliases(cc).iter().copied())
            .map(|name| (name, 3));
        let words = [(name, 2), (chinese, 2)]
            .into_iter()
            .chain(others)
            .filter_map(|(word, weight)| {
                let word = word.to_lowercase();
                if word == q {
                    Some(0)
                } else {
                    gh0st_core::search::score(&word, &q).map(|score| score + weight)
                }
            });
        let pinyin = if latin {
            territory_pinyin(cc).and_then(|(full, initials)| {
                let plain = full.contains('v').then(|| full.replace('v', "u"));
                [Some(full), Some(initials), plain.as_deref()]
                    .into_iter()
                    .flatten()
                    .filter_map(|alias| {
                        if alias == pinyin_query {
                            Some(1)
                        } else if alias.starts_with(&pinyin_query) {
                            Some(3)
                        } else if pinyin_query.len() > 1 && alias.contains(&pinyin_query) {
                            Some(5)
                        } else {
                            None
                        }
                    })
                    .min()
            })
        } else {
            None
        };
        words.chain(pinyin).min()
    };
    let mut rows = Vec::new();
    if s.country_skip
        && let Some(r) =
            rank("", "Skip for now", tr("Skip for now")).or_else(|| rank("", "world", tr("world")))
    {
        rows.push((
            r,
            0,
            Item::new(
                "",
                tr("Skip for now"),
                Value::Text(tr("world").into()),
                Act::Run(Command::SkipCountry),
            ),
        ));
    }
    for (i, (cc, name)) in s.countries.iter().enumerate() {
        if let Some(r) = rank(cc, name, territory_chinese(cc).unwrap_or("")) {
            rows.push((
                r,
                i + 1,
                Item {
                    icon: mark(here == Some(cc.as_str())),
                    label: territory_name(cc, name).into(),
                    value: Value::Text(cc.clone()),
                    act: Act::Run(Command::SetCountry(cc.clone())),
                    danger: false,
                },
            ));
        }
    }
    if rows.is_empty() {
        let none = tr_arg("No country matches “{name}”", "{name}", &s.country_query);
        return vec![Item::new("search", &none, Value::None, Act::None)];
    }
    rows.sort_by_key(|&(r, i, _)| (r, i));
    rows.into_iter().map(|(_, _, item)| item).collect()
}

/// Regions first (the part before the slash), then a region's cities.
fn zones(s: &State, region: Option<&str>) -> Vec<Item> {
    match region {
        None => {
            let mut regions: Vec<&str> = s
                .zones
                .iter()
                .map(|z| z.split('/').next().unwrap_or(z))
                .collect();
            regions.dedup();
            regions
                .into_iter()
                .map(|r| {
                    let here = s.zone.split('/').next() == Some(r);
                    Item {
                        icon: Some(if here { "check" } else { "" }),
                        label: tr(r).into(),
                        value: Value::Chevron,
                        act: Act::Open(PageId::TimeZone(Some(r.into()))),
                        danger: false,
                    }
                })
                .collect()
        }
        Some(r) => s
            .zones
            .iter()
            .filter_map(|z| {
                let city = z.strip_prefix(r)?.strip_prefix('/')?;
                Some(Item {
                    icon: Some(if *z == s.zone { "check" } else { "" }),
                    label: zone_city(z, city),
                    value: Value::None,
                    act: Act::Run(Command::SetZone(z.clone())),
                    danger: false,
                })
            })
            .collect(),
    }
}

/// The country's zones that the system knows, by city, then Other for the
/// full list.
fn country_zones(s: &State) -> Vec<Item> {
    let known = |z: &&String| s.zones.is_empty() || s.zones.contains(z);
    let mut items: Vec<Item> = s
        .country_zones
        .iter()
        .filter(known)
        .map(|z| Item {
            icon: Some(if *z == s.zone { "check" } else { "" }),
            label: zone_city(z, z.rsplit('/').next().unwrap_or(z)),
            value: Value::None,
            act: Act::Run(Command::SetZone(z.clone())),
            danger: false,
        })
        .collect();
    items.push(Item {
        icon: Some(""),
        label: tr("Other\u{2026}").into(),
        value: Value::Chevron,
        act: Act::Open(PageId::TimeZone(None)),
        danger: false,
    });
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> State {
        State {
            wifi_on: true,
            networks: vec![Network {
                ssid: "HomeNet".into(),
                bars: 3,
                secure: true,
                known: true,
                active: true,
                enterprise: false,
            }],
            zone: "Europe/London".into(),
            zones: ["Africa/Cairo", "Europe/Kyiv", "Europe/London"]
                .map(String::from)
                .to_vec(),
            ..State::default()
        }
    }

    #[test]
    fn root_links_every_page_and_shows_the_network() {
        let s = state();
        let p = build(&PageId::Root, &s);
        assert_eq!(p.len(), 14);
        assert_eq!(
            p.item(0).unwrap().value,
            Value::TextChevron("HomeNet".into())
        );
        assert!((0..p.len()).any(|i| p.item(i).unwrap().act == Act::Open(PageId::Input)));
    }

    #[test]
    fn input_methods_list_sources_and_open_the_pinyin_controls() {
        let s = state();
        let method = InputMethod::ChinesePinyin;
        let input = build(&PageId::Input, &s);
        assert_eq!(input.len(), 1);
        assert_eq!(input.item(0).unwrap().act, Act::Open(PageId::InputMethods));

        let methods = build(&PageId::InputMethods, &s);
        assert_eq!(methods.item(0).unwrap().label, "Direct input");
        assert_eq!(
            methods.item(0).unwrap().value,
            Value::Text("Default".into())
        );
        assert_eq!(
            methods.item(1).unwrap().act,
            Act::Open(PageId::InputMethod(method))
        );
        assert_eq!(
            methods.item(2).unwrap().act,
            Act::Open(PageId::AddInputMethod)
        );
        assert_eq!(
            methods.item(3).unwrap().value,
            Value::Text("Ctrl+Space".into())
        );

        let pinyin = [
            Act::Set(Setting::InputMethod(method)),
            Act::Open(PageId::Choose(Choice::PinyinScheme)),
            Act::Set(Setting::PinyinLearn),
            Act::Run(Command::ClearPinyin),
        ];
        let controls = build(&PageId::InputMethod(method), &s);
        assert_eq!(controls.len(), pinyin.len());
        for (i, act) in pinyin.iter().enumerate() {
            assert_eq!(&controls.item(i).unwrap().act, act);
        }
        let appearance = build(&PageId::Appearance, &s);
        assert!((0..appearance.len()).all(|i| !pinyin.contains(&appearance.item(i).unwrap().act)));
    }

    #[test]
    fn the_language_picker_can_enable_available_and_disabled_methods() {
        let mut s = state();
        let method = InputMethod::ChinesePinyin;
        let language = PageId::InputLanguage(method.language());
        assert_eq!(
            build(&PageId::AddInputMethod, &s).item(0).unwrap().act,
            Act::Open(language.clone())
        );
        assert_eq!(
            build(&language, &s).item(0).unwrap().act,
            Act::Open(PageId::InputMethod(method))
        );
        let expected = Act::Run(Command::EnableInputMethod(method));
        for (state, label) in [
            (InputMethodState::Available, "Add"),
            (InputMethodState::Disabled, "Disabled"),
        ] {
            s.input_method_states = vec![(method, state)];
            let page = build(&language, &s);
            assert_eq!(
                page.item(0).unwrap().value,
                Value::TextChevron(label.into())
            );
            assert_eq!(page.item(0).unwrap().act, expected);
            assert_eq!(
                build(&PageId::InputMethod(method), &s)
                    .item(0)
                    .unwrap()
                    .value,
                Value::Toggle(false)
            );
        }
        let methods = build(&PageId::InputMethods, &s);
        assert_eq!(methods.len(), 4);
        assert_eq!(
            methods.item(1).unwrap().value,
            Value::TextChevron("Disabled".into())
        );
        s.input_method_states = vec![(method, InputMethodState::Available)];
        assert_eq!(build(&PageId::InputMethods, &s).len(), 3);
    }

    #[test]
    fn usb_has_mounting_and_the_ethernet_chips_power() {
        let mut s = state();
        s.drive_automount = true;
        let p = build(&PageId::Usb, &s);
        assert_eq!(p.len(), 1);
        let row = p.item(0).unwrap();
        assert_eq!(row.value, Value::Toggle(true));
        assert_eq!(row.act, Act::Set(Setting::DriveAutomount));
        s.usb_power = Some(false);
        let p = build(&PageId::Usb, &s);
        assert_eq!(p.item(1).unwrap().act, Act::Set(Setting::UsbPower));
    }

    #[test]
    fn wifi_off_hides_the_list() {
        let mut s = state();
        let p = build(&PageId::Wifi, &s);
        assert_eq!(p.len(), 4);
        assert_eq!(p.item(3).unwrap().act, Act::Set(Setting::WifiPowersave));
        s.wifi_on = false;
        assert_eq!(build(&PageId::Wifi, &s).len(), 1);
    }

    #[test]
    fn the_hotspot_page_follows_its_state() {
        let mut s = state();
        let p = build(&PageId::Hotspot, &s);
        let labels: Vec<&str> = (0..p.len())
            .map(|i| p.item(i).unwrap().label.as_str())
            .collect();
        assert_eq!(
            labels,
            ["Hotspot", "Name", "Password", "Security", "Show QR code"]
        );
        assert_eq!(
            p.item(1).unwrap().value,
            Value::TextChevron("Made when first on".into())
        );
        assert_eq!(p.item(4).unwrap().value, Value::Off("turn it on first"));
        assert_eq!(p.item(3).unwrap().value, Value::Choice("WPA3".into()));
        s.hotspot.on = true;
        s.hotspot.name = Some("zero-kfwm".into());
        s.hotspot.psk = Some("kfwmtqzrapdh".into());
        s.hotspot.clients = Some(2);
        let p = build(&PageId::Hotspot, &s);
        assert_eq!(p.len(), 6);
        assert_eq!(p.item(5).unwrap().value, Value::Text("2".into()));
        assert_eq!(p.item(4).unwrap().act, Act::Open(PageId::HotspotQr));
        assert!(
            !matches!(&p.item(2).unwrap().value, Value::TextChevron(v) if v.contains("kfwm")),
            "the password stays hidden on the page"
        );
        s.hotspot.busy = Some("Stopping\u{2026}");
        assert_eq!(
            build(&PageId::Hotspot, &s).item(0).unwrap().value,
            Value::Text("Stopping\u{2026}".into())
        );
    }

    #[test]
    fn while_the_hotspot_runs_wifi_points_to_it() {
        let mut s = state();
        s.hotspot.on = true;
        let p = build(&PageId::Wifi, &s);
        assert_eq!(p.len(), 2);
        assert_eq!(p.item(1).unwrap().act, Act::Open(PageId::Hotspot));
        let root = build(&PageId::Root, &s);
        assert_eq!(
            root.item(0).unwrap().value,
            Value::TextChevron("Hotspot".into())
        );
        assert_eq!(root.item(1).unwrap().value, Value::TextChevron("On".into()));
    }

    #[test]
    fn the_qr_page_carries_what_a_phone_joins_with() {
        let mut s = state();
        s.hotspot.name = Some("zero-kfwm".into());
        s.hotspot.psk = Some("kfwmtqzrapdh".into());
        let p = build(&PageId::HotspotQr, &s);
        let Body::Qr { text, lines } = &p.body else {
            panic!("a QR page");
        };
        assert_eq!(text, "WIFI:T:SAE;S:zero-kfwm;P:kfwmtqzrapdh;;");
        assert_eq!(lines[2], ("This device".into(), "10.42.0.1".into()));
    }

    #[test]
    fn the_hotspot_on_wlan0_opens_its_page_from_network() {
        let mut s = state();
        s.ifaces = vec![Iface {
            name: "wlan0".into(),
            connection: hotspot::CONN.into(),
            ipv4: "10.42.0.1/24".into(),
            ..Iface::default()
        }];
        let p = build(&PageId::Network, &s);
        assert_eq!(p.item(2).unwrap().act, Act::Open(PageId::Hotspot));
    }

    #[test]
    fn network_has_dns_and_leaves_wifi_to_its_page() {
        let mut s = state();
        s.ifaces = vec![
            Iface {
                name: "wlan0".into(),
                connection: "HomeNet".into(),
                ipv4: "192.168.1.42/24".into(),
                ..Iface::default()
            },
            Iface {
                name: "eth0".into(),
                state: "unavailable".into(),
                ..Iface::default()
            },
        ];
        s.conns = vec![("Wired connection 1".into(), "802-3-ethernet".into())];
        let p = build(&PageId::Network, &s);
        let dns = p.item(0).unwrap();
        assert_eq!(dns.act, Act::Set(Setting::Dns));
        assert_eq!(dns.value, Value::Choice("Automatic".into()));
        assert_eq!(p.item(1).unwrap().act, Act::None, "no servers to type");
        assert_eq!(p.item(2).unwrap().act, Act::Open(PageId::Wifi));
        assert_eq!(
            p.item(3).unwrap().act,
            Act::Open(PageId::Conn("Wired connection 1".into()))
        );
    }

    #[test]
    fn custom_dns_shows_its_servers_and_a_connection_s_gives_way() {
        let mut s = state();
        s.nm.dns = "1.1.1.1,2606:4700:4700::1111".into();
        let p = build(&PageId::Network, &s);
        assert_eq!(p.item(0).unwrap().value, Value::Choice("Custom".into()));
        let servers = p.item(1).unwrap();
        assert_eq!(
            servers.value,
            Value::TextChevron("1.1.1.1, 2606:4700:4700::1111".into())
        );
        assert_eq!(servers.act, Act::Run(Command::DnsServers));
        // A connection's own DNS gives way to it.
        s.conn = Some(Conn {
            name: "HomeNet".into(),
            ..Conn::default()
        });
        let p = build(&PageId::Conn("HomeNet".into()), &s);
        let row = (0..p.len())
            .map(|i| p.item(i).unwrap())
            .find(|i| i.label == "DNS");
        assert_eq!(row.unwrap().value, Value::Off("set in Network"));
    }

    #[test]
    fn a_pending_boot_change_asks_for_a_restart() {
        let mut s = state();
        s.gpu_mem = GpuMem::Set(128);
        s.gpu_running = Some(128);
        s.country = Some("AE".into());
        s.country_running = Some("AE".into());
        assert_eq!(build(&PageId::Advanced, &s).len(), 5);
        let link = |s: &State| {
            let p = build(&PageId::System, s);
            let i = (0..p.len()).find(|&i| p.item(i).unwrap().label == "Advanced");
            p.item(i.unwrap()).unwrap().value.clone()
        };
        assert_eq!(link(&s), Value::TextChevron(String::new()));
        s.gpu_mem = GpuMem::Set(64);
        assert_eq!(link(&s), Value::TextChevron("Restart needed".into()));
        let p = build(&PageId::Advanced, &s);
        assert_eq!(p.len(), 6);
        assert_eq!(p.item(5).unwrap().act, Act::Run(Command::Restart));
        s.gpu_mem = GpuMem::Set(128);
        s.country = Some("GB".into());
        assert!(s.restart_needed());

        use gh0st_core::i18n::{Language, set_language};
        set_language(Language::SimplifiedChinese);
        let system = build(&PageId::System, &s);
        let advanced = (0..system.len())
            .filter_map(|i| system.item(i))
            .find(|item| item.act == Act::Open(PageId::Advanced))
            .unwrap();
        assert_eq!(advanced.value, Value::TextChevron("需要重启".into()));
    }

    #[test]
    fn a_moving_pin_is_marked_and_holds_still() {
        let app = |file: &str, pinned| AppRow {
            file: file.into(),
            name: file.into(),
            shown: true,
            pinned,
            ..AppRow::default()
        };
        let mut s = State {
            apps: vec![app("a", true), app("b", true), app("c", false)],
            ..state()
        };
        let p = build(&PageId::Apps, &s);
        assert_eq!(p.item(0).unwrap().icon, Some("pin"));
        assert_eq!(p.item(2).unwrap().icon, Some(""));
        assert_eq!(p.keys, vec![("M", "move pin")]);
        s.moving = Some("b".into());
        let p = build(&PageId::Apps, &s);
        assert_eq!(p.item(1).unwrap().icon, Some("arrow-up-down"));
        assert_eq!(p.item(1).unwrap().act, Act::None);
        assert_eq!(p.keys[1], ("Enter", "done"));
    }

    #[test]
    fn a_pick_names_the_current_option() {
        let s = State {
            gpu_mem: GpuMem::Set(128),
            governor: "ondemand".into(),
            ..state()
        };
        let gpu = build(&PageId::Choose(Choice::GpuMem), &s);
        assert_eq!(gpu.len(), sysconf::GPU_MEMS.len());
        let checked: Vec<_> = (0..gpu.len())
            .filter(|&i| gpu.item(i).unwrap().icon == Some("check"))
            .collect();
        assert_eq!(checked, [4]);
        assert_eq!(
            gpu.item(0).unwrap().act,
            Act::Run(Command::Choose(Choice::GpuMem, "16".into()))
        );
        let cpu = build(&PageId::Choose(Choice::CpuMode), &s);
        assert!(
            (0..3).all(|i| cpu.item(i).unwrap().icon == Some("")),
            "ondemand is none of them"
        );
        let adv = build(&PageId::Advanced, &s);
        assert_eq!(
            adv.item(3).unwrap().value,
            Value::TextChevron("ondemand".into())
        );
    }

    #[test]
    fn swap_shows_what_boots_next() {
        let mut s = State {
            swap_running: Some(414),
            ..state()
        };
        let row = |s: &State| build(&PageId::Advanced, s).item(1).unwrap().value.clone();
        assert_eq!(row(&s), Value::TextChevron("414 MB".into()));
        assert_eq!(
            build(&PageId::Advanced, &s).item(1).unwrap().act,
            Act::Open(PageId::Swap)
        );
        assert!(!s.restart_needed(), "no drop-in, nothing pending");
        s.swap_mb = Some(0);
        assert_eq!(row(&s), Value::TextChevron("Off".into()));
        assert!(s.restart_needed());
        let p = build(&PageId::Swap, &s);
        assert_eq!(p.item(0).unwrap().act, Act::Run(Command::SwapSize));
        assert_eq!(p.item(3).unwrap().act, Act::Run(Command::Restart));
        s.swap_mb = Some(414);
        assert!(!s.restart_needed());
        assert_eq!(build(&PageId::Swap, &s).len(), 3);
    }

    #[test]
    fn compression_waits_for_a_restart_only_while_swap_runs() {
        let mut s = State {
            swap_running: Some(414),
            swap_comp_running: Some("zstd".into()),
            ..state()
        };
        let comp = |s: &State| build(&PageId::Swap, s).item(1).unwrap().value.clone();
        assert_eq!(comp(&s), Value::TextChevron("zstd".into()));
        s.swap_comp = Some("lz4".into());
        assert_eq!(comp(&s), Value::TextChevron("lz4".into()));
        assert!(s.restart_needed());
        s.swap_running = Some(0);
        assert!(!s.restart_needed());
        let pick = build(&PageId::Choose(Choice::Compression), &s);
        assert_eq!(pick.len(), sysconf::COMPRESSIONS.len());
        assert_eq!(pick.item(1).unwrap().icon, Some("check"));
        assert_eq!(
            pick.item(1).unwrap().act,
            Act::Run(Command::Choose(Choice::Compression, "lz4".into()))
        );
    }

    #[test]
    fn the_palette_page_checks_the_one_in_use() {
        let s = State {
            palette: "Dracula",
            palettes: vec![("Mint", false), ("Dracula", false), ("Paper", true)],
            ..state()
        };
        let p = build(&PageId::Choose(Choice::Palette), &s);
        assert_eq!(p.len(), 3);
        assert_eq!(p.item(1).unwrap().icon, Some("check"));
        assert_eq!(p.item(0).unwrap().value, Value::Text("Dark".into()));
        assert_eq!(p.item(2).unwrap().value, Value::Text("Light".into()));
        assert_eq!(
            p.item(1).unwrap().act,
            Act::Run(Command::Choose(Choice::Palette, "Dracula".into()))
        );
    }

    #[test]
    fn swappiness_checks_a_listed_value_only() {
        let mut s = State {
            swappiness: Some(60),
            ..state()
        };
        let checked = |s: &State| {
            let p = build(&PageId::Choose(Choice::Swappiness), s);
            (0..p.len())
                .filter(|&i| p.item(i).unwrap().icon == Some("check"))
                .collect::<Vec<_>>()
        };
        assert_eq!(checked(&s), [1]);
        s.swappiness = Some(80);
        assert!(checked(&s).is_empty());
        assert_eq!(
            build(&PageId::Swap, &s).item(2).unwrap().value,
            Value::TextChevron("80".into())
        );
    }

    #[test]
    fn hand_set_gpu_memory_is_read_only() {
        let s = State {
            gpu_mem: GpuMem::Unsupported,
            ..state()
        };
        assert_eq!(build(&PageId::Advanced, &s).item(0).unwrap().act, Act::None);
    }

    #[test]
    fn countries_narrow_as_you_type_and_find_other_names() {
        let mut s = State {
            countries: [
                ("AD", "Andorra"),
                ("GB", "United Kingdom"),
                ("UA", "Ukraine"),
                ("AE", "United Arab Emirates"),
            ]
            .map(|(c, n)| (c.to_string(), n.to_string()))
            .to_vec(),
            country: Some("AE".into()),
            ..state()
        };
        let labels = |s: &State| {
            let p = build(&PageId::Country, s);
            (0..p.len())
                .map(|i| p.item(i).unwrap().label.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(labels(&s).len(), 4);
        assert_eq!(
            build(&PageId::Country, &s).item(3).unwrap().icon,
            Some("check")
        );
        s.country_query = "uk".into();
        // The UK goes by it, whole; Ukraine only starts with it.
        assert_eq!(labels(&s), ["United Kingdom", "Ukraine"]);
        s.country_query = "england".into();
        assert_eq!(labels(&s), ["United Kingdom"]);
        s.country_query = "uae".into();
        let p = build(&PageId::Country, &s);
        assert_eq!(
            p.item(0).unwrap().act,
            Act::Run(Command::SetCountry("AE".into()))
        );
        s.country_query = "zz".into();
        let p = build(&PageId::Country, &s);
        assert_eq!((p.len(), p.item(0).unwrap().act.clone()), (1, Act::None));
    }

    #[test]
    fn setup_can_keep_the_world_setting_from_the_list() {
        let mut s = State {
            countries: vec![("AD".into(), "Andorra".into())],
            country_skip: true,
            ..state()
        };
        let p = build(&PageId::Country, &s);
        assert_eq!(p.item(0).unwrap().act, Act::Run(Command::SkipCountry));
        s.country_query = "andorra".into();
        assert_eq!(build(&PageId::Country, &s).len(), 1);
        s.country_query = "world".into();
        let p = build(&PageId::Country, &s);
        assert_eq!(p.item(0).unwrap().act, Act::Run(Command::SkipCountry));
    }

    #[test]
    fn country_search_matches_both_languages_and_pinyin_without_changing_the_code() {
        use gh0st_core::i18n::{Language, set_language};

        let mut s = State {
            countries: [
                ("AE", "United Arab Emirates"),
                ("CN", "China"),
                ("GB", "United Kingdom"),
                ("UA", "Ukraine"),
                ("US", "United States"),
                ("PH", "Philippines"),
            ]
            .map(|(code, name)| (code.into(), name.into()))
            .to_vec(),
            ..state()
        };
        for (language, label) in [
            (Language::English, "United Kingdom"),
            (Language::SimplifiedChinese, "英国"),
        ] {
            set_language(language);
            for query in [
                "英国",
                "yingguo",
                "Ying Guo",
                "ying'guo",
                "yg",
                "UK",
                "United Kingdom",
            ] {
                s.country_query = query.into();
                let page = build(&PageId::Country, &s);
                let first = page.item(0).unwrap();
                assert_eq!(first.label, label, "{query}");
                assert_eq!(first.act, Act::Run(Command::SetCountry("GB".into())));
                assert_eq!(s.country_name("GB"), label);
            }
        }
        s.country_query = "feilubin".into();
        assert_eq!(build(&PageId::Country, &s).item(0).unwrap().label, "菲律宾");
    }

    #[test]
    fn time_zones_go_region_then_city() {
        let s = state();
        let regions = build(&PageId::TimeZone(None), &s);
        assert_eq!(regions.len(), 2);
        assert_eq!(regions.item(1).unwrap().icon, Some("check"));
        let cities = build(&PageId::TimeZone(Some("Europe".into())), &s);
        assert_eq!(cities.len(), 2);
        assert_eq!(
            cities.item(1).unwrap().act,
            Act::Run(Command::SetZone("Europe/London".into()))
        );
    }
    #[test]
    fn privacy_shows_every_private_default_as_a_switch() {
        let mut s = state();
        s.nm = NmPrivacy {
            send_hostname: false,
            ip6_privacy: true,
            wifi_powersave: true,
            dns: String::new(),
        };
        let p = build(&PageId::Privacy, &s);
        let labels: Vec<&str> = (0..p.len())
            .map(|i| p.item(i).unwrap().label.as_str())
            .collect();
        assert_eq!(
            labels,
            [
                "Send device name",
                "IPv6 privacy address",
                "Keep copied text on lock",
                "Music on lock screen",
                "Remember recent files",
                "Keep logs"
            ]
        );
        let on: Vec<Value> = (0..2).map(|i| p.item(i).unwrap().value.clone()).collect();
        assert_eq!(on, [false, true].map(Value::Toggle).to_vec());
        assert_eq!(p.item(1).unwrap().act, Act::Set(Setting::Ip6Privacy));
    }

    #[test]
    fn network_tools_show_only_for_an_app_that_asks() {
        let mut s = state();
        s.apps = vec![AppRow {
            file: "scanner.desktop".into(),
            name: "Scanner".into(),
            ..AppRow::default()
        }];
        let id = PageId::App("scanner.desktop".into());
        let row = |s: &State| {
            let p = build(&id, s);
            (0..p.len())
                .filter_map(|i| p.item(i))
                .find(|it| it.label == "Network tools")
                .map(|it| (it.value.clone(), it.act.clone()))
        };
        assert_eq!(row(&s), None);
        s.apps[0].nettools = true;
        assert_eq!(
            row(&s),
            Some((
                Value::Toggle(false),
                Act::Set(Setting::AppNetTools("scanner.desktop".into()))
            ))
        );
        // Outside its sandbox too: the helper checks the grant either way.
        s.apps[0].isolation.sandbox = false;
        s.apps[0].isolation.grants.nettools = true;
        assert_eq!(row(&s).map(|r| r.0), Some(Value::Toggle(true)));
    }

    #[test]
    fn an_isolated_app_shows_what_it_may_reach_and_an_exempt_one_why() {
        use gh0st_core::apps::Exempt;
        let mut s = state();
        s.apps = vec![AppRow {
            file: "zsynth.desktop".into(),
            name: "zsynth".into(),
            ..AppRow::default()
        }];
        let id = PageId::App("zsynth.desktop".into());
        let p = build(&id, &s);
        let folder = (0..p.len())
            .filter_map(|i| p.item(i))
            .find(|it| it.label == "Folder")
            .unwrap();
        assert_eq!(
            folder.act,
            Act::Open(PageId::AppFolder("zsynth.desktop".into()))
        );
        let labels = |s: &State| {
            let p = build(&id, s);
            (0..p.len())
                .map(|i| p.item(i).unwrap().label.clone())
                .collect::<Vec<_>>()
        };
        let all = labels(&s);
        assert!(
            all.ends_with(
                &[
                    "Isolation",
                    "Network",
                    "Camera",
                    "Microphone",
                    "Direct keyboard",
                    "Root access"
                ]
                .map(String::from)
            )
        );
        s.apps[0].isolation.sandbox = false;
        assert!(labels(&s).ends_with(&["Isolation", "Root access"].map(String::from)));
        // With an input method installed, its row shows in a sandbox or not.
        s.apps[0].input_methods = Some(("input", true));
        assert!(labels(&s).ends_with(&["Input methods", "Root access"].map(String::from)));
        let page = build(&id, &s);
        assert_eq!(
            page.item(page.len() - 2).unwrap().value,
            Value::Toggle(true)
        );
        s.apps[0].isolation.sandbox = true;
        assert!(
            labels(&s)
                .ends_with(&["Direct keyboard", "Input methods", "Root access"].map(String::from))
        );
        // Ours take keys from the shell, and never want root: no switches.
        s.apps[0].ours = true;
        assert!(labels(&s).ends_with(&["Microphone", "Input methods"].map(String::from)));
        s.apps[0].ours = false;
        s.apps[0].input_methods = None;
        s.apps[0].isolation.sandbox = false;
        // Root access's switch, outside a sandbox too: it reads the grant,
        // which is on unless the user blocked the app.
        s.apps[0].isolation.grants.root = true;
        let p = build(&id, &s);
        let last = p.item(p.len() - 1).unwrap();
        assert_eq!(
            last.act,
            Act::Set(Setting::AppRoot("zsynth.desktop".into()))
        );
        assert_eq!(last.value, Value::Toggle(true));
        // Taken out by the user: the switch puts it back.
        s.apps[0].exempt = Some(Exempt::User);
        let p = build(&id, &s);
        let iso = (0..p.len())
            .filter_map(|i| p.item(i))
            .find(|it| it.label == "Isolation")
            .unwrap();
        assert_eq!(iso.value, Value::Toggle(false));
        assert_eq!(
            iso.act,
            Act::Set(Setting::AppIsolate("zsynth.desktop".into()))
        );
        // Built in: no switch, only why.
        s.apps[0].exempt = Some(Exempt::BuiltIn);
        let p = build(&id, &s);
        let last = p.item(p.len() - 1).unwrap();
        assert_eq!(last.value, Value::Text("Built in".into()));
        assert_eq!(last.act, Act::None);
    }

    /// Each setting has one home, so no row's action shows up on two pages.
    #[test]
    fn no_setting_is_on_two_pages() {
        let s = state();
        let pages = [
            PageId::Privacy,
            PageId::System,
            PageId::Updates,
            PageId::Display,
            PageId::Sound,
            PageId::Appearance,
            PageId::Input,
            PageId::InputMethods,
            PageId::InputMethod(InputMethod::ChinesePinyin),
            PageId::Advanced,
            PageId::Usb,
        ];
        let mut seen: Vec<(Act, &PageId)> = Vec::new();
        for id in &pages {
            let p = build(id, &s);
            for i in 0..p.len() {
                let act = p.item(i).unwrap().act.clone();
                if !matches!(act, Act::Set(_)) {
                    continue;
                }
                if let Some((_, other)) = seen.iter().find(|(a, _)| *a == act) {
                    panic!("{act:?} is on {other:?} and {id:?}");
                }
                seen.push((act, id));
            }
        }
    }

    #[test]
    fn updates_say_what_is_ready_and_open_the_app() {
        use gh0st_core::update::{Outcome, Package, State as Up};
        let mut s = state();
        assert_eq!(updates_value(&s.updates), "");
        s.updates = Up {
            checked: 1,
            outcome: Outcome::Ok,
            packages: vec![Package::default(); 3],
            ..Up::default()
        };
        assert_eq!(updates_value(&s.updates), "3 ready");
        let p = build(&PageId::Updates, &s);
        assert_eq!(p.item(0).unwrap().label, "3 updates ready");
        assert_eq!(p.item(0).unwrap().act, Act::Run(Command::OpenUpdates));
        assert_eq!(p.item(1).unwrap().act, Act::Set(Setting::UpdateDaily));
        assert_eq!(p.item(2).unwrap().value, Value::Choice("Stable".into()));
        assert_eq!(
            p.len(),
            4,
            "the Updates app owns Check now and its downloads"
        );
        s.updates.packages.clear();
        s.updates.outcome = Outcome::Offline;
        s.updates.why = "No network".into();
        assert_eq!(updates_value(&s.updates), "Not checked");
        assert_eq!(
            build(&PageId::Updates, &s).item(0).unwrap().label,
            "No network"
        );
    }

    /// Not a letter of a row is cut on the panel: drawn in the list's
    /// width it has the ink it has with room to spare. The widest values:
    /// a typed MAC, a full date, a switch.
    #[test]
    fn the_longest_rows_fit_the_panel() {
        use gh0st_ui::widgets::{self, Row, Trailing};
        use gh0st_ui::{Canvas, Rect, theme::Theme};
        let t = Theme::default();
        let ink = |w: i32, row: &Row| {
            let mut c = Canvas::new(w, t.m.row_h);
            c.fill(c.bounds(), t.c.bg);
            widgets::list_row(&mut c, &t, Rect::new(0, 0, w, t.m.row_h), row, false, None);
            let mut n = 0;
            for y in 0..t.m.row_h {
                for x in 0..w {
                    n += (c.get(x, y) != t.c.bg) as u32;
                }
            }
            n
        };
        let (area, _) = widgets::rows_area(&t, t.m.row_h);
        let w = area.w - t.m.scrollbar_w;
        for (label, trailing) in [
            ("MAC", Trailing::Choice("AA:BB:CC:DD:EE:FF")),
            ("Date", Trailing::ValueChevron("2026-11-21 14:32")),
            ("Keep copied text on lock", Trailing::Toggle(true)),
        ] {
            let row = Row {
                icon: Some("shield"),
                tint: t.c.accent,
                label,
                trailing,
            };
            assert_eq!(ink(w, &row), ink(2 * w, &row), "{label} is cut");
        }
    }

    #[test]
    fn system_has_the_clock_and_the_lock() {
        let mut s = state();
        s.now = "2026-11-21 14:32".into();
        s.lock_password = true;
        let p = build(&PageId::System, &s);
        let find = |l: &str| (0..p.len()).find_map(|i| p.item(i).filter(|it| it.label == l));
        assert_eq!(
            find("Date").unwrap().value,
            Value::TextChevron("2026-11-21 14:32".into())
        );
        assert_eq!(
            find("Unlock with password").unwrap().value,
            Value::Toggle(true)
        );
        s.lock_after = 300;
        let p = build(&PageId::System, &s);
        let find = |l: &str| (0..p.len()).find_map(|i| p.item(i).filter(|it| it.label == l));
        assert_eq!(
            find("Lock after").unwrap().value,
            Value::Choice("5 min".into())
        );
        assert_eq!(lock_after_label(0), "At once");
        assert_eq!(dark_wifi_label(None), "Never");
        assert_eq!(dark_wifi_label(Some(300)), "After 5 min");
        assert_eq!(lock_after_label(-1), "By hand");
    }

    #[test]
    fn dates_parse_only_whole_and_in_range() {
        assert_eq!(
            parse_date_time("2026-11-21 14:32"),
            Some((2026, 11, 21, 14, 32))
        );
        assert_eq!(
            parse_date_time(" 2030-01-05  09:07 "),
            Some((2030, 1, 5, 9, 7))
        );
        for bad in [
            "",
            "2026-11-21",
            "14:32",
            "2026-13-01 10:00",
            "2026-11-32 10:00",
            "2026-11-21 24:00",
            "2026-11-21 10:60",
            "2023-12-31 23:59",
            "2026-11-21-1 10:00",
            "2026/11/21 10:00",
        ] {
            assert_eq!(parse_date_time(bad), None, "{bad}");
        }
    }

    #[test]
    fn look_is_the_name_then_the_look() {
        let mut s = state();
        s.hostname = "zero".into();
        let p = build(&PageId::Look, &s);
        assert_eq!(p.item(0).unwrap().value, Value::TextChevron("zero".into()));
        assert_eq!(p.item(2).unwrap().act, Act::Set(Setting::Palette));
    }
    #[test]
    fn the_country_s_zones_come_first_then_other() {
        let mut s = state();
        s.country_zones = ["Europe/London", "Atlantic/Nowhere"]
            .map(String::from)
            .to_vec();
        let p = build(&PageId::CountryZones, &s);
        assert_eq!(p.len(), 2, "London, then Other; the unknown zone left out");
        assert_eq!(p.item(0).unwrap().label, "London");
        assert_eq!(p.item(0).unwrap().icon, Some("check"));
        assert_eq!(p.item(1).unwrap().act, Act::Open(PageId::TimeZone(None)));
    }

    #[test]
    fn the_folder_page_offers_none_home_s_folders_and_a_new_one() {
        let mut s = State::default();
        let app = |file: &str, folder: &str| AppRow {
            file: file.into(),
            name: file.into(),
            folder: folder.into(),
            ..AppRow::default()
        };
        s.apps = vec![
            app("a.desktop", "tools"),
            app("b.desktop", "Media"),
            app("c.desktop", "Media"),
            app("d.desktop", ""),
        ];
        let p = build(&PageId::AppFolder("b.desktop".into()), &s);
        let rows: Vec<(&str, Option<&str>)> = (0..p.len())
            .filter_map(|i| p.item(i))
            .map(|it| (it.label.as_str(), it.icon))
            .collect();
        assert_eq!(
            rows,
            [
                ("No folder", Some("")),
                ("Media", Some("check")),
                ("tools", Some("")),
                ("New folder\u{2026}", Some("plus")),
            ]
        );
        assert_eq!(
            p.item(2).unwrap().act,
            Act::Run(Command::SetAppFolder("b.desktop".into(), "tools".into()))
        );
        assert_eq!(
            p.item(3).unwrap().act,
            Act::Run(Command::AppFolder("b.desktop".into()))
        );
    }
}
