//! The Settings model: pages built from a snapshot of the system
//! (`pages::State`) each time it changes, and drawn with the shared rows.
//! The SDK draws the OS bars; this draws the body and dialogs.

pub mod bt;
pub mod net;
pub mod output;
pub mod pages;

use gh0st_app::{Chip, Key, List, Scroll, Tone, Ui};
use gh0st_ui::geom::Rect;
use gh0st_ui::theme::Theme;
use gh0st_ui::widgets;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PageId {
    Root,
    Wifi,
    SavedWifi,
    Network,
    Bluetooth,
    Display,
    Sound,
    /// USB drives and the built-in Ethernet chip's power.
    Usb,
    /// 5 V on the EXT header and the Grove port.
    ExtPort,
    Appearance,
    Apps,
    /// One app's settings, by `.desktop` file name.
    App(String),
    /// The home folder for one app: none, a folder home has, or a new one.
    AppFolder(String),
    System,
    /// Regions, then the cities of one region.
    TimeZone(Option<String>),
    /// A saved connection's settings, by profile name.
    Conn(String),
    /// Share one saved Wi-Fi profile.
    WifiQr(String),
    /// Boot, memory, CPU and identity settings that need the password.
    Advanced,
    /// The zram swap: size, compression and swappiness.
    Swap,
    /// Every country, narrowed by what is typed.
    Country,
    Choose(Choice),
    Privacy,
    /// System > Updates: the last check, daily checks and the channel.
    Updates,
    About,
    /// Setup's device name and look: name, layout, palette, clock.
    Look,
    /// The time zones of the Wi-Fi country, then Other for every region.
    CountryZones,
    /// An access point in place of the Wi-Fi connection.
    Hotspot,
    /// The hotspot's QR code, name and password, for joining it.
    HotspotQr,
    /// Pictures in ~/Pictures, to make one the wallpaper.
    Pictures,
    /// Which app opens each kind of file.
    DefaultApps,
    /// The apps for one kind, by its index in `handlers::CATEGORIES`.
    DefaultFor(usize),
    /// Every interface's addresses, MAC and link, to read.
    NetInfo,
}

/// A value a row changes in place: Enter flips a toggle, Z and C step the rest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Setting {
    Brightness,
    DarkTime,
    Volume,
    Mute,
    /// Where sound plays.
    Output,
    Layout,
    /// Home's order for what isn't pinned.
    Sort,
    Palette,
    /// The picture behind home and the lock.
    Wallpaper,
    Animations,
    /// System sounds on or off.
    Sounds,
    Clock,
    /// Shown on home, by `.desktop` file name.
    AppShown(String),
    AppIcon(String),
    AppBackground(String),
    AppPinned(String),
    /// The app's sandbox, and what it may reach there.
    AppIsolate(String),
    AppNetwork(String),
    AppCamera(String),
    AppMic(String),
    /// Input methods' bridges load into it.
    AppInput(String),
    /// It sees the device's keyboard, not one of its own.
    AppKeyboard(String),
    /// It may run Kali's network tools with two caps (docs/kali.md).
    AppNetTools(String),
    /// What its sudo does: never, ask once per run, always
    /// (`gh0st_core::root::Mode`, docs/isolation.md).
    AppRoot(String),
    WifiRadio,
    Bluetooth,
    NetworkTime,
    ConnAuto,
    ConnMethod,
    ConnMac,
    Ssh,
    SendHostname,
    Ip6Privacy,
    /// What was copied stays through the lock.
    ClipboardKeep,
    /// The lock screen says what plays.
    LockMedia,
    /// Apps add the files they open to the shared recent list.
    RecentRemember,
    /// The lock screen asks for the password.
    LockPassword,
    /// How long dark before the lock asks for it.
    LockAfter,
    /// Charging keeps the screen awake and holds the automatic lock off.
    LockSkipCharging,
    /// How long dark before Wi-Fi goes off.
    DarkWifi,
    /// The built-in Ethernet chip may suspend.
    UsbPower,
    /// The shell mounts a USB drive when it is plugged in.
    DriveAutomount,
    /// 5 V on the EXT header, until a restart.
    Ext5v,
    /// 5 V on the Grove port, until a restart.
    Grove5v,
    /// The Grove port carries the UART or I2C.
    GroveMode,
    /// The daily update check's timer.
    UpdateDaily,
    /// Stable or Edge.
    UpdateChannel,
    /// Wi-Fi power saving, on the Wi-Fi page.
    WifiPowersave,
    Hotspot,
    HotspotSecurity,
    /// DNS for every connection: Automatic, or the servers typed below.
    Dns,
}

/// A value picked on its own page, each option with a note. The gated
/// settings work this way, so the password comes after the pick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    GpuMem,
    CpuMode,
    Logs,
    Compression,
    Swappiness,
    Palette,
}

/// Something Enter starts that is not a value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Empties the shared recent list, on a second press.
    ClearRecent,
    Join(String),
    JoinHidden,
    Device(String),
    BtScan,
    SetZone(String),
    /// Type a new value for a connection field.
    ConnEdit(ConnField),
    ConnUp,
    ConnForget,
    Password,
    Restart,
    /// Wi-Fi country, by ISO code.
    SetCountry(String),
    /// Setup's Country step left as it is: the world setting.
    SkipCountry,
    /// An option of a choice, in the helper's word: "64", "power-saver".
    Choose(Choice, String),
    /// Kind `0` opens with app `1` (a `.desktop` file name) from now on.
    SetDefault(usize, String),
    /// Kind `0` opens with the built-in pick again.
    ResetDefault(usize),
    DeviceName,
    /// Type the zram swap size in MB.
    SwapSize,
    /// Type the date and time, for a clock network time can't set.
    SetTime,
    /// Brings up the Updates app over Settings.
    OpenUpdates,
    HotspotName,
    HotspotPassword,
    /// Type the DNS servers for every connection.
    DnsServers,
    /// Crop a picture in ~/Pictures, by file name, to the wallpaper.
    SetPicture(String),
    /// Type a new home folder for app `.0`.
    AppFolder(String),
    /// Put app `.0` in home folder `.1`, or in none when empty.
    SetAppFolder(String, String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnField {
    Address,
    Gateway,
    Dns,
    /// A fixed MAC address.
    Mac,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    None,
    Open(PageId),
    Set(Setting),
    Run(Command),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    None,
    Chevron,
    Text(String),
    TextChevron(String),
    Toggle(bool),
    Choice(String),
    Level(u8),
    Signal {
        level: u8,
        secure: bool,
    },
    /// A row that can't be used now, drawn faint with why.
    Off(&'static str),
}

pub struct Item {
    /// `Some("")` keeps the icon column empty, so marked and unmarked rows
    /// line up.
    pub icon: Option<&'static str>,
    pub label: String,
    pub value: Value,
    pub act: Act,
    /// Drawn in the critical colour: power off.
    pub danger: bool,
}

impl Item {
    pub fn new(icon: &'static str, label: impl Into<String>, value: Value, act: Act) -> Item {
        Item {
            icon: Some(icon),
            label: label.into(),
            value,
            act,
            danger: false,
        }
    }
}

pub enum Line {
    Readout(String, String),
    /// A heading over the readouts under it.
    Head(String),
    /// A value too long to share its line with a label, as an IPv6
    /// address: mono, the whole width.
    Wide(String),
}

pub enum Body {
    List(Vec<Item>),
    /// Readouts with no cursor: Up and Down scroll.
    Info(Vec<Line>),
    /// A QR code and labelled values beside it.
    Qr {
        text: String,
        lines: Vec<(String, String)>,
    },
}

pub struct Page {
    pub title: String,
    pub body: Body,
    /// Extra keys this page takes, shown before Esc.
    pub keys: Vec<(&'static str, &'static str)>,
}

impl Page {
    pub fn len(&self) -> usize {
        match &self.body {
            Body::List(items) => items.len(),
            Body::Info(lines) => lines.len(),
            Body::Qr { .. } => 0,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn item(&self, i: usize) -> Option<&Item> {
        match &self.body {
            Body::List(items) => items.get(i),
            Body::Info(_) | Body::Qr { .. } => None,
        }
    }
}

/// Where one page of the stack is: its rows' selection, or how far its
/// readouts are scrolled.
#[derive(Debug)]
pub struct Place {
    pub list: List,
    pub scroll: Scroll,
}

impl Place {
    /// Up and Down stop at the ends, as a long list of settings wants.
    pub fn new() -> Place {
        Place {
            list: List::stopping(),
            scroll: Scroll::new(),
        }
    }

    /// The selected row.
    pub fn selected(&self) -> usize {
        self.list.selected()
    }
}

impl Default for Place {
    fn default() -> Place {
        Place::new()
    }
}

/// A dialog Settings wants, before the SDK draws it.
pub enum Dialog {
    /// One line of text: a password, a network name.
    Text {
        title: String,
        placeholder: &'static str,
        text: String,
        masked: bool,
        /// A password: Alt shows or hides it.
        secret: bool,
    },
    /// The user's own password, as every app asks it.
    Password { wrong: bool },
    Confirm {
        title: String,
        line: String,
        yes: &'static str,
        /// What Esc says: "cancel", or "later" for a restart.
        no: &'static str,
    },
}

/// `row_h` slots of `area` inside the side margins, as many as fit,
/// centred: where a list's rows go.
fn slots(t: &Theme, area: Rect, row_h: i32) -> (Rect, usize) {
    let n = (area.h / row_h).max(1);
    let used = n * row_h;
    let r = Rect::new(
        area.x + t.m.margin,
        area.y + (area.h - used) / 2,
        area.w - 2 * t.m.margin,
        used,
    );
    (r, n as usize)
}

/// `area` inside the margins.
fn inset(t: &Theme, a: Rect) -> Rect {
    Rect::new(
        a.x + t.m.margin,
        a.y + t.m.margin_v,
        a.w - 2 * t.m.margin,
        a.h - 2 * t.m.margin_v,
    )
}

/// The page body. The SDK draws the bars and any dialog.
/// `armed`: the row waiting for a second press says so.
pub fn draw(ui: &mut Ui, page: &Page, place: &Place, armed: Option<&Act>) {
    let t = *ui.theme();
    let page_r = ui.area();
    match &page.body {
        Body::List(items) if items.is_empty() => {
            ui.notice("list", None, "Nothing here", "", &[]);
        }
        Body::List(items) => {
            let rows: Vec<gh0st_app::Row> = items
                .iter()
                .map(|it| row(it).armed(armed == Some(&it.act)))
                .collect();
            ui.list(&place.list, &rows);
        }
        // Readouts and a QR code fill the page from its top edge, which
        // the flow's margin would push down: drawn here.
        Body::Info(lines_) => {
            let (area, n) = slots(&t, page_r, t.m.line_h);
            let first = place.scroll.layout(lines_.len(), n);
            let w = area.w - t.m.scrollbar_w;
            let c = ui.canvas();
            for (slot, line) in lines_.iter().skip(first).take(n).enumerate() {
                let r = Rect::new(area.x, area.y + slot as i32 * t.m.line_h, w, t.m.line_h);
                match line {
                    Line::Readout(k, v) => widgets::readout(c, &t, r, k, v),
                    Line::Head(h) => widgets::section(c, &t, r, h),
                    Line::Wide(v) => {
                        let r = Rect::new(r.x + t.m.pad, r.y, r.w - 2 * t.m.pad, r.h);
                        widgets::text_in(c, t.f.mono, r, v, t.c.fg);
                    }
                }
            }
            let track = Rect::new(area.x, area.y, w, area.h);
            widgets::scrollbar(c, &t, track, first, n, lines_.len());
        }
        Body::Qr { text, lines } => {
            let lines: Vec<(&str, &str)> = lines
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str()))
                .collect();
            if !widgets::qr_card(ui.canvas(), &t, page_r, text, &lines) {
                let m = widgets::Message {
                    icon: "qr-code",
                    tone: Some(Tone::Warning),
                    text: "Too long for a QR code",
                    note: "",
                    keys: &[],
                };
                widgets::message(ui.canvas(), &t, inset(&t, page_r), &m);
            }
        }
    }
}

/// An item as the SDK's list draws it.
fn row(it: &Item) -> gh0st_app::Row<'_> {
    use gh0st_app::Row;
    let label = it.label.as_str();
    let r = match &it.value {
        Value::None | Value::Off(_) => Row::text(label),
        Value::Chevron => Row::link(label),
        Value::Text(s) => Row::info(label, s),
        Value::TextChevron(s) => Row::link(label).value(s),
        Value::Toggle(on) => Row::toggle(label, *on),
        Value::Choice(s) => Row::choice(label, s),
        Value::Level(p) => Row::level(label, *p),
        Value::Signal { level, secure } => Row::signal(label, *level, *secure),
    };
    let r = match it.icon {
        Some("") => r.blank(),
        Some(icon) => r.icon(icon),
        None => r,
    };
    let r = if it.danger { r.danger() } else { r };
    match it.value {
        Value::Off(why) => r.disabled(why),
        _ => r,
    }
}

/// The chips over keys 5 to 7, and the key each stands for: the page's own,
/// then the selected row's. Enter and Esc get none. One chip sits in the
/// middle on 6; two go apart on 5 and 7, a pair's back one on the left.
pub fn chips(
    id: &PageId,
    page: &Page,
    selected: usize,
    moving: bool,
    armed: bool,
) -> Vec<(u8, Chip, Key)> {
    let mut v = Vec::new();
    // While the hotspot runs, the Wi-Fi page has nothing to scan or forget.
    let hotspot = page
        .item(1)
        .is_some_and(|i| i.act == Act::Open(PageId::Hotspot));
    match id {
        PageId::Wifi if hotspot => {}
        PageId::Wifi => {
            v.push((5, Chip::new("refresh-cw", "Scan"), Key::Char('u')));
            let forget = Chip::new("trash-2", "Forget").danger().armed(armed);
            v.push((7, forget, Key::Backspace));
        }
        // Forgetting a device unpairs it on both ends: held, not pressed twice.
        PageId::Bluetooth => {
            // The switch is the only row while Bluetooth is off.
            let off = page.len() <= 1;
            v.push((
                5,
                Chip::new("refresh-cw", "Scan").disabled(off),
                Key::Char('u'),
            ));
            v.push((7, Chip::new("trash-2", "Forget").hold(), Key::Backspace));
        }
        PageId::Hotspot => {
            v.push((6, Chip::new("refresh-cw", "Reload"), Key::Char('u')));
        }
        PageId::Apps if !moving => {
            v.push((6, Chip::new("arrow-up-down", "Move"), Key::Char('m')));
        }
        _ => {}
    }
    let pair = match page.item(selected).map(|i| &i.value) {
        Some(Value::Choice(_)) => Some((("chevron-left", "Prev"), ("chevron-right", "Next"))),
        Some(Value::Level(_)) => Some((("minus", "Less"), ("plus", "More"))),
        _ => None,
    };
    if let Some(((i1, w1), (i2, w2))) = pair {
        v.clear();
        v.push((5, Chip::new(i1, w1), Key::Left));
        v.push((7, Chip::new(i2, w2), Key::Right));
    }
    v
}

/// Each page's icon in the top bar.
pub fn icon(id: &PageId) -> &'static str {
    match id {
        PageId::Wifi | PageId::SavedWifi | PageId::Conn(_) | PageId::WifiQr(_) => "wifi",
        PageId::Network => "network",
        PageId::Bluetooth => "bluetooth",
        PageId::Display => "sun",
        PageId::Sound => "volume-2",
        PageId::ExtPort => "plug-zap",
        PageId::Appearance => "palette",
        PageId::Pictures => "images",
        PageId::Apps
        | PageId::App(_)
        | PageId::AppFolder(_)
        | PageId::DefaultApps
        | PageId::DefaultFor(_) => "layout-grid",
        PageId::System | PageId::Advanced | PageId::Swap => "cpu",
        PageId::TimeZone(_) | PageId::CountryZones => "clock",
        PageId::Country => "globe",
        PageId::Privacy => "shield",
        PageId::Updates => "download",
        PageId::Hotspot | PageId::HotspotQr => "radio-tower",
        PageId::Look => "palette",
        PageId::About => "info",
        _ => "settings",
    }
}

/// Settings' dialog as the SDK draws it.
pub fn sdk_dialog(d: &Dialog) -> gh0st_app::Dialog {
    match d {
        Dialog::Text {
            title,
            placeholder,
            text,
            secret: true,
            ..
        } => {
            let d = gh0st_app::Dialog::password(title)
                .placeholder(placeholder)
                .value(text);
            // A network asks to be joined; the rest just take a password.
            if title.starts_with("Join") {
                d.yes("join")
            } else {
                d
            }
        }
        Dialog::Text {
            title,
            placeholder,
            text,
            ..
        } => gh0st_app::Dialog::text(title, placeholder).value(text),
        Dialog::Password { wrong } => gh0st_app::helper::password_dialog(*wrong),
        Dialog::Confirm {
            title,
            line,
            yes,
            no,
        } => {
            let d = gh0st_app::Dialog::confirm(title, line).yes(yes).no(no);
            if matches!(*yes, "forget" | "give root") {
                d.danger()
            } else {
                d
            }
        }
    }
}
