//! The app list: our entries and the stock `.desktop` folder, filtered and
//! in one stable order, so an app stays where the hand remembers it. Home
//! puts pins first.

use crate::config::Config;
use crate::desktop::{self, DesktopEntry};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

pub struct Dirs {
    /// Ours, scanned first: Settings, the Store entry.
    pub ours: PathBuf,
    /// Stock and third-party apps, installed by the Store.
    pub stock: PathBuf,
    /// Relative `Icon=` paths resolve here, as in stock.
    pub icon_root: PathBuf,
}

impl Default for Dirs {
    fn default() -> Dirs {
        Dirs {
            ours: PathBuf::from("/usr/share/gh0st/applications"),
            stock: PathBuf::from("/usr/share/APPLaunch/applications"),
            icon_root: PathBuf::from("/usr/share/APPLaunch"),
        }
    }
}

impl Dirs {
    /// The defaults, each overridable for tests and host runs:
    /// `GH0ST_APPS_OURS`, `GH0ST_APPS_STOCK`, `GH0ST_ICON_ROOT`.
    pub fn from_env() -> Dirs {
        let d = Dirs::default();
        let get = |k: &str, v: PathBuf| std::env::var_os(k).map(PathBuf::from).unwrap_or(v);
        Dirs {
            ours: get("GH0ST_APPS_OURS", d.ours),
            stock: get("GH0ST_APPS_STOCK", d.stock),
            icon_root: get("GH0ST_ICON_ROOT", d.icon_root),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IconRef {
    /// A PNG on disk.
    Path(PathBuf),
    /// A symbol baked into gh0st-ui: `Icon=gh0st:settings`.
    Symbol(String),
    /// Nothing usable. The shell draws the first letter.
    None,
}

/// How home shows the apps: `gh0st.home_layout` in config.json.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layout {
    #[default]
    Grid,
    List,
    /// One row, as stock's slider: the selected app large in the middle.
    Row,
}

impl Layout {
    /// `gh0st.home_layout`, or the default.
    pub fn of(c: &crate::config::Config) -> Layout {
        c.get_str(crate::config::key::HOME_LAYOUT)
            .and_then(Layout::from_config)
            .unwrap_or_default()
    }

    pub fn from_config(s: &str) -> Option<Layout> {
        match s {
            "grid" => Some(Layout::Grid),
            "list" => Some(Layout::List),
            "row" => Some(Layout::Row),
            _ => None,
        }
    }

    pub fn config_name(self) -> &'static str {
        match self {
            Layout::Grid => "grid",
            Layout::List => "list",
            Layout::Row => "row",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Layout::Grid => "Grid",
            Layout::List => "List",
            Layout::Row => "Row",
        }
    }

    /// The next layout (`d` 1) or the one before (-1): Grid, List, Row.
    pub fn step(self, d: i32) -> Layout {
        const ALL: [Layout; 3] = [Layout::Grid, Layout::List, Layout::Row];
        let i = ALL.iter().position(|&l| l == self).unwrap_or(0) as i32;
        ALL[(i + d).rem_euclid(ALL.len() as i32) as usize]
    }
}

/// How home orders what isn't pinned: `gh0st.home_sort` in config.json.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    /// Stock's order, then the rest as [`scan`] lists them.
    #[default]
    Default,
    Name,
    /// Newest install first, by when home first saw each app.
    Installed,
}

impl Sort {
    /// `gh0st.home_sort`, or the default.
    pub fn of(c: &crate::config::Config) -> Sort {
        c.get_str(crate::config::key::HOME_SORT)
            .and_then(Sort::from_config)
            .unwrap_or_default()
    }

    pub fn from_config(s: &str) -> Option<Sort> {
        match s {
            "default" => Some(Sort::Default),
            "name" => Some(Sort::Name),
            "installed" => Some(Sort::Installed),
            _ => None,
        }
    }

    pub fn config_name(self) -> &'static str {
        match self {
            Sort::Default => "default",
            Sort::Name => "name",
            Sort::Installed => "installed",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Sort::Default => "Default",
            Sort::Name => "Name",
            Sort::Installed => "Installed",
        }
    }

    /// The next sort (`d` 1) or the one before (-1): Default, Name, Installed.
    pub fn step(self, d: i32) -> Sort {
        const ALL: [Sort; 3] = [Sort::Default, Sort::Name, Sort::Installed];
        let i = ALL.iter().position(|&s| s == self).unwrap_or(0) as i32;
        ALL[(i + d).rem_euclid(ALL.len() as i32) as usize]
    }
}

/// Where the pins live, one per line: an app's `.desktop` file name, or
/// `folder:<name>` for a home folder.
pub fn pins_path() -> std::path::PathBuf {
    std::env::var_os("HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| "/".into())
        .join(".local/state/gh0st/pinned")
}

pub fn load_pins() -> Vec<String> {
    std::fs::read_to_string(pins_path())
        .map(|s| {
            s.lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(String::from)
                .collect()
        })
        .unwrap_or_default()
}

pub fn save_pins(pins: &[String]) -> std::io::Result<()> {
    let path = pins_path();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    crate::config::write_atomic(&path, (pins.join("\n") + "\n").as_bytes())
}

/// Where home keeps the scan that first saw each installed app, for its
/// Installed sort: `<scan>\t<file>` lines.
pub fn seen_path() -> PathBuf {
    pins_path().with_file_name("home-seen")
}

/// Each app in `files` with the scan that first saw it. An app the file
/// doesn't know yet gets a scan newer than any before; the apps there when
/// the file starts share scan 0, as their install order is unknown. Apps
/// no longer in `files` are dropped, so the file names only what is
/// installed and a reinstall counts as new. Written only when it changes.
pub fn record_seen<'a>(
    path: &Path,
    files: impl IntoIterator<Item = &'a str>,
) -> std::io::Result<HashMap<String, u64>> {
    let old = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    let known: HashMap<&str, u64> = old
        .lines()
        .filter_map(|l| {
            let (scan, file) = l.split_once('\t')?;
            Some((file, scan.parse().ok()?))
        })
        .collect();
    let next = known.values().max().map_or(0, |m| m.saturating_add(1));
    let seen: HashMap<String, u64> = files
        .into_iter()
        .map(|f| (f.to_owned(), known.get(f).copied().unwrap_or(next)))
        .collect();
    let mut lines: Vec<(u64, &str)> = seen.iter().map(|(f, &n)| (n, f.as_str())).collect();
    lines.sort_unstable();
    let new: String = lines.iter().map(|(n, f)| format!("{n}\t{f}\n")).collect();
    if new != old {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        crate::config::write_atomic(path, new.as_bytes())?;
    }
    Ok(seen)
}

/// Pins `file`, or unpins it if pinned, in the file as it is now. Returns the
/// new pins and whether `file` is pinned.
pub fn toggle_pin(file: &str) -> std::io::Result<(Vec<String>, bool)> {
    let mut pins = load_pins();
    let on = match pins.iter().position(|p| p == file) {
        Some(i) => {
            pins.remove(i);
            false
        }
        None => {
            pins.push(file.to_string());
            true
        }
    };
    save_pins(&pins)?;
    Ok((pins, on))
}

/// Swaps `file` with the next pin in direction `d` that `visible` holds.
/// Pins nobody sees (an uninstalled app, Settings itself) keep their places.
pub fn move_pin(pins: &[String], visible: &[String], file: &str, d: i32) -> Option<Vec<String>> {
    let shown: Vec<&String> = pins.iter().filter(|p| visible.contains(p)).collect();
    let i = shown.iter().position(|p| *p == file)?;
    let other = shown.get(i.checked_add_signed(d as isize)?)?;
    let a = pins.iter().position(|p| p == file)?;
    let b = pins.iter().position(|p| p == *other)?;
    let mut out = pins.to_vec();
    out.swap(a, b);
    Some(out)
}

#[derive(Clone, Debug)]
pub struct App {
    /// File name of the `.desktop`, unique across both folders.
    pub file: String,
    pub entry: DesktopEntry,
    pub icon: IconRef,
    /// Ours run their argv directly; third-party ones go through `sh -c`.
    pub ours: bool,
    /// On home. Settings > Apps lists the hidden ones too.
    pub shown: bool,
    mtime: u64,
    seq: usize,
}

impl App {
    /// True when `name` means this app: its desktop file stem (`update`)
    /// or the program its `Exec` runs (`gh0st-update`). Notices and the
    /// shell link name apps either way.
    pub fn answers_to(&self, name: &str) -> bool {
        if name.is_empty() {
            return false;
        }
        let stem = self.file.strip_suffix(".desktop").unwrap_or(&self.file);
        if stem == name {
            return true;
        }
        let program = self.entry.exec.split_whitespace().next().unwrap_or("");
        program.rsplit('/').next() == Some(name)
    }

    /// The desktop file stem: `text` for `text.desktop`.
    pub fn id(&self) -> &str {
        self.file.strip_suffix(".desktop").unwrap_or(&self.file)
    }

    /// On home: shown in Settings > Apps, and not `NoDisplay`.
    pub fn listed(&self) -> bool {
        self.shown && !self.entry.no_display
    }

    /// Takes files: a field code in `Exec` and at least one `MimeType`.
    pub fn opens_files(&self) -> bool {
        !self.entry.mime_types.is_empty() && desktop::field_code(&self.entry.exec).is_some()
    }

    #[cfg(test)]
    pub(crate) fn for_test(entry: DesktopEntry, ours: bool) -> App {
        App {
            file: "test.desktop".into(),
            entry,
            icon: IconRef::None,
            ours,
            shown: true,
            mtime: 0,
            seq: 0,
        }
    }

    /// Stock's per-app switch in config.json, so Settings > Apps and stock
    /// agree on what is shown: `app_desktop_<name>_<fnv1a hex>`.
    pub fn stock_key(&self) -> String {
        stock_key(&self.file)
    }
}

pub fn stock_key(file: &str) -> String {
    let mut key = String::from("app_desktop_");
    key.extend(file.bytes().map(|b| {
        if b.is_ascii_alphanumeric() {
            b as char
        } else {
            '_'
        }
    }));
    let mut h: u32 = 2_166_136_261;
    for b in file.bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(16_777_619);
    }
    format!("{key}_{h:08x}")
}

/// Our per-app setting `leaf` for `file`: `gh0st.app.<file>.<leaf>`, with
/// the file name's dots and odd bytes made `_` so the key does not nest.
/// Whether the app runs on behind other screens: the user's choice in
/// Settings > Apps, else what the app declares (`X-Gh0st-Background`).
pub fn runs_behind(c: &crate::config::Config, file: &str, declared: bool) -> bool {
    c.get_bool(&background_key(file)).unwrap_or(declared)
}

pub fn background_key(file: &str) -> String {
    app_key(file, "background")
}

/// Whether the shell starts the app behind home at boot and when installed:
/// only an app allowed to run behind can. The user's choice in Settings >
/// Apps, else what the app declares (`X-Gh0st-Autostart`).
pub fn autostart(
    c: &crate::config::Config,
    file: &str,
    declared_background: bool,
    declared: bool,
) -> bool {
    runs_behind(c, file, declared_background)
        && c.get_bool(&autostart_key(file)).unwrap_or(declared)
}

pub fn autostart_key(file: &str) -> String {
    app_key(file, "autostart")
}

/// The home folder the user put the app in (Settings > Apps). Empty: none.
pub fn folder(c: &crate::config::Config, file: &str) -> String {
    c.get_str(&folder_key(file))
        .unwrap_or("")
        .trim()
        .to_string()
}

pub fn folder_key(file: &str) -> String {
    app_key(file, "folder")
}

/// How an app runs: in the sandbox or not, and what it may reach there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Isolation {
    pub sandbox: bool,
    pub grants: crate::sandbox::Grants,
}

impl Default for Isolation {
    /// Sandboxed, with everything granted: an app nobody has set yet.
    fn default() -> Isolation {
        Isolation {
            sandbox: true,
            grants: crate::sandbox::Grants::default(),
        }
    }
}

/// Why an app runs outside the sandbox.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exempt {
    /// Ours, and it needs the whole home or pkexec (`X-Gh0st-Sandbox`).
    BuiltIn,
    /// The user took it out, with the password (`unsandboxed::LIST`).
    User,
}

/// `out`: the user took the app out (`unsandboxed::listed`).
pub fn exempt(app: &App, out: bool) -> Option<Exempt> {
    if app.ours && app.entry.no_sandbox {
        Some(Exempt::BuiltIn)
    } else if out {
        Some(Exempt::User)
    } else {
        None
    }
}

/// Whether the user took `app` out of the sandbox: root's list, which a
/// program of the user can't write.
pub fn taken_out(app: &App) -> bool {
    crate::unsandboxed::listed(app.id())
}

/// The user's choices in Settings > Apps, else everything on. `out`: the
/// user took the app out of the sandbox (`taken_out`).
pub fn isolation(c: &crate::config::Config, app: &App, out: bool) -> Isolation {
    let get = |leaf: &str| c.get_bool(&app_key(&app.file, leaf)).unwrap_or(true);
    Isolation {
        sandbox: exempt(app, out).is_none(),
        grants: crate::sandbox::Grants {
            network: get("network"),
            camera: get("camera"),
            mic: get("mic"),
            // Off until asked: a bridge reads every key the app gets. Ours
            // are static, so a preload does nothing in them.
            input: !app.ours && c.get_bool(&app_key(&app.file, "input")).unwrap_or(false),
            // Off until the user says, whatever the app declares: ours take
            // keys from the shell and never need it.
            keyboard: !app.ours && c.get_bool(&app_key(&app.file, "keyboard")).unwrap_or(false),
            // Asked for in its desktop file, and granted in root's list.
            nettools: app.entry.permissions.contains(&"nettools")
                && crate::nettools::granted(app.id()),
            // Every app's sudo asks for the password, unless the user
            // blocked it in root's list. Ours never ask.
            root: !app.ours && !crate::root::blocked(app.id()),
        },
    }
}

/// What `app` declares that is off until the user says, and the user has
/// not said yet: the shell asks before it opens. Ours ask nothing.
pub fn to_ask(c: &crate::config::Config, app: &App) -> Vec<&'static str> {
    if app.ours {
        return Vec::new();
    }
    app.entry
        .permissions
        .iter()
        .copied()
        .filter(|&p| p == "keyboard" && c.get_bool(&app_key(&app.file, p)).is_none())
        .collect()
}

pub fn app_key(file: &str, leaf: &str) -> String {
    let id: String = file
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() {
                b as char
            } else {
                '_'
            }
        })
        .collect();
    format!("gh0st.app.{id}.{leaf}")
}

/// Shown unless switched on in Settings > Apps.
const HIDDEN_BY_DEFAULT: &[&str] = &["zclaw.desktop"];

/// Stock's built-in order, by lower-case alphanumeric label, with the
/// terminal app where stock had its CLI page, and our Keyboard before
/// Keyboard Guide.
const ORDER: &[&str] = &[
    "settings",
    "store",
    "terminal",
    "files",
    "camera",
    "rec",
    "recorder",
    "music",
    "piano",
    "compass",
    "irremote",
    "irchat",
    "keyboard",
    "keyboardguide",
    "factorytest",
    "gps",
    "nfc",
];

fn order_of(label: &str) -> Option<usize> {
    let norm: String = label
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    ORDER.iter().position(|&o| o == norm)
}

/// Reads both folders and returns the apps to show, in order, with Settings
/// built in.
pub fn scan(dirs: &Dirs, config: &Config) -> Vec<App> {
    let mut apps = scan_all(dirs, config, desktop::is_executable);
    apps.retain(App::listed);
    apps
}

pub fn scan_with(
    dirs: &Dirs,
    config: &Config,
    executable: impl Fn(&Path) -> bool + Copy,
) -> Vec<App> {
    let mut apps = scan_all(dirs, config, executable);
    apps.retain(App::listed);
    apps
}

/// The apps that open files, hidden ones and `NoDisplay` ones included.
pub fn openers(dirs: &Dirs, config: &Config) -> Vec<App> {
    let mut apps = scan_all(dirs, config, desktop::is_executable);
    apps.retain(App::opens_files);
    apps
}

/// Every app, hidden ones included (`shown` false), for Settings > Apps.
/// `NoDisplay` entries are in it too: Settings leaves them out.
pub fn scan_all(
    dirs: &Dirs,
    config: &Config,
    executable: impl Fn(&Path) -> bool + Copy,
) -> Vec<App> {
    let mut apps: Vec<App> = Vec::new();
    // Sets, not a pass over the list for each of hundreds of files.
    let mut files_seen: HashSet<String> = HashSet::new();
    let mut execs: HashSet<String> = HashSet::new();
    let mut seq = 0;
    for (dir, ours) in [(&dirs.ours, true), (&dirs.stock, false)] {
        let Ok(rd) = std::fs::read_dir(dir) else {
            continue;
        };
        let mut files: Vec<(String, PathBuf)> = rd
            .filter_map(|e| {
                let e = e.ok()?;
                let name = e.file_name().into_string().ok()?;
                desktop::filename_valid(&name).then(|| (name, e.path()))
            })
            .collect();
        files.sort();
        for (file, path) in files {
            seq += 1;
            if files_seen.contains(&file) {
                continue;
            }
            let Some(entry) = std::fs::read_to_string(&path)
                .ok()
                .and_then(|s| desktop::parse(&s))
            else {
                continue;
            };
            if desktop::exec_allowed(&entry.exec, executable).is_err() {
                continue;
            }
            if !entry.try_exec.is_empty() && !executable(Path::new(&entry.try_exec)) {
                continue;
            }
            if !execs.insert(entry.exec.clone()) {
                continue;
            }
            let shown = match config.get_int(&stock_key(&file)) {
                Some(v) => v != 0,
                None => !HIDDEN_BY_DEFAULT.contains(&file.as_str()),
            };
            let icon = resolve_icon(&entry.icon, &dirs.icon_root);
            let mtime = std::fs::metadata(&path)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(u64::MAX);
            files_seen.insert(file.clone());
            apps.push(App {
                file,
                entry,
                icon,
                ours,
                shown,
                mtime,
                seq,
            });
        }
    }
    sort(&mut apps);
    apps
}

fn resolve_icon(icon: &str, root: &Path) -> IconRef {
    if let Some(sym) = icon.strip_prefix("gh0st:") {
        return IconRef::Symbol(sym.to_string());
    }
    if icon.is_empty() {
        return IconRef::None;
    }
    let p = Path::new(icon);
    let p = if p.is_absolute() {
        p.to_path_buf()
    } else {
        root.join(p)
    };
    if p.is_file() {
        IconRef::Path(p)
    } else {
        IconRef::None
    }
}

/// The stock order, then the rest oldest install first (the Store rewrites
/// a `.desktop` on install, so mtime is install time).
fn sort(apps: &mut [App]) {
    apps.sort_by_cached_key(|a| {
        let known = order_of(&a.entry.name).unwrap_or(usize::MAX);
        (known, a.mtime, a.seq)
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_step_through_all_three_and_round_trip() {
        assert_eq!(Layout::Grid.step(1), Layout::List);
        assert_eq!(Layout::Row.step(1), Layout::Grid);
        assert_eq!(Layout::Grid.step(-1), Layout::Row);
        for l in [Layout::Grid, Layout::List, Layout::Row] {
            assert_eq!(Layout::from_config(l.config_name()), Some(l));
        }
    }

    fn seen_file(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("gh0st-seen-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("home-seen")
    }

    #[test]
    fn the_seen_file_makes_new_apps_newer_and_forgets_removed_ones() {
        let path = seen_file("new");
        let first = record_seen(&path, ["b.desktop", "a.desktop"]).unwrap();
        assert_eq!((first["a.desktop"], first["b.desktop"]), (0, 0));
        let read = || std::fs::read_to_string(&path).unwrap();
        assert_eq!(read(), "0\ta.desktop\n0\tb.desktop\n");
        let added = record_seen(&path, ["a.desktop", "b.desktop", "c.desktop"]).unwrap();
        assert_eq!((added["b.desktop"], added["c.desktop"]), (0, 1));
        // Removed, then installed again: as new as any.
        record_seen(&path, ["a.desktop", "c.desktop"]).unwrap();
        assert_eq!(read(), "0\ta.desktop\n1\tc.desktop\n");
        let back = record_seen(&path, ["c.desktop", "b.desktop", "a.desktop"]).unwrap();
        assert_eq!((back["a.desktop"], back["b.desktop"]), (0, 2));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn the_seen_file_is_written_only_when_it_changes() {
        let path = seen_file("same");
        // No apps yet: no file, so the first apps found still share scan 0.
        record_seen(&path, []).unwrap();
        assert!(!path.exists());
        record_seen(&path, ["a.desktop", "b.desktop"]).unwrap();
        let old = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1000);
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(old)
            .unwrap();
        record_seen(&path, ["b.desktop", "a.desktop"]).unwrap();
        let mtime = std::fs::metadata(&path).unwrap().modified().unwrap();
        assert_eq!(mtime, old);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn sorts_step_through_all_three_and_round_trip() {
        assert_eq!(Sort::Default.step(1), Sort::Name);
        assert_eq!(Sort::Installed.step(1), Sort::Default);
        assert_eq!(Sort::Default.step(-1), Sort::Installed);
        for s in [Sort::Default, Sort::Name, Sort::Installed] {
            assert_eq!(Sort::from_config(s.config_name()), Some(s));
        }
        assert_eq!(Sort::from_config("recent"), None);
    }

    struct Tree(PathBuf);

    impl Tree {
        fn new(tag: &str) -> Tree {
            let root =
                std::env::temp_dir().join(format!("gh0st-apps-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            for d in ["ours", "stock", "share/images"] {
                std::fs::create_dir_all(root.join(d)).unwrap();
            }
            Tree(root)
        }

        fn dirs(&self) -> Dirs {
            Dirs {
                ours: self.0.join("ours"),
                stock: self.0.join("stock"),
                icon_root: self.0.clone(),
            }
        }

        fn add(&self, dir: &str, file: &str, name: &str, exec: &str, extra: &str) {
            let s = format!("[Desktop Entry]\nType=Application\nName={name}\nExec={exec}\n{extra}");
            std::fs::write(self.0.join(dir).join(file), s).unwrap();
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn names(apps: &[App]) -> Vec<&str> {
        apps.iter().map(|a| a.entry.name.as_str()).collect()
    }

    #[test]
    fn isolation_is_on_with_everything_until_the_user_says_otherwise() {
        let path = std::env::temp_dir()
            .join(format!("gh0st-apps-iso-{}", std::process::id()))
            .join("config.json");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
        let mut entry = DesktopEntry {
            name: "Synth".into(),
            exec: "/opt/zsynth/zsynth.py".into(),
            ..Default::default()
        };
        let mut app = App::for_test(entry.clone(), false);
        let c = crate::config::Config::load(&path);
        let i = isolation(&c, &app, false);
        assert!(i.sandbox);
        assert_eq!(
            i.grants,
            crate::sandbox::Grants {
                root: true,
                ..Default::default()
            },
            "only its sudo may ask, for the password"
        );
        assert!(!i.grants.input, "no app gets input methods unasked");
        assert!(!isolation(&c, &app, true).sandbox, "the user took it out");
        assert_eq!(exempt(&app, true), Some(Exempt::User));

        // Sudo in Exec takes nothing out.
        let sudo = App::for_test(
            DesktopEntry {
                exec: "sudo /opt/x/run".into(),
                ..Default::default()
            },
            false,
        );
        assert!(isolation(&c, &sudo, false).sandbox);
        // Ours never get root.
        let ours = App::for_test(entry.clone(), true);
        assert!(!isolation(&c, &ours, false).grants.root);

        // The old key in settings.json, which any program of the user could
        // write, takes nothing out either.
        crate::config::Config::update(&path, |c| {
            c.set_bool(&app_key("test.desktop", "isolate"), false)
        })
        .unwrap();
        assert!(isolation(&crate::config::Config::load(&path), &app, false).sandbox);

        crate::config::Config::update(&path, |c| {
            c.set_bool(&app_key("test.desktop", "mic"), false)
        })
        .unwrap();
        let i = isolation(&crate::config::Config::load(&path), &app, false);
        assert!(i.sandbox && !i.grants.mic && i.grants.network);

        // A Store app can't opt out with our key; ours can.
        entry.no_sandbox = true;
        app.entry = entry;
        assert!(isolation(&c, &app, false).sandbox);
        app.ours = true;
        assert_eq!(exempt(&app, false), Some(Exempt::BuiltIn));
        assert!(!isolation(&c, &app, false).sandbox);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_declared_keyboard_is_asked_once_and_never_granted_by_the_app() {
        let path = std::env::temp_dir()
            .join(format!("gh0st-apps-kb-{}", std::process::id()))
            .join("cardputerzero")
            .join("config.json");
        let _ = std::fs::remove_dir_all(path.parent().unwrap().parent().unwrap());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "{}").unwrap();
        crate::config::Config::migrate(&path).unwrap();
        let entry = DesktopEntry {
            name: "Pad".into(),
            exec: "/opt/pad/pad".into(),
            permissions: vec!["network", "keyboard"],
            ..Default::default()
        };
        let mut app = App::for_test(entry, false);
        let load = || crate::config::Config::load(&path);
        assert_eq!(to_ask(&load(), &app), ["keyboard"]);
        assert!(
            !isolation(&load(), &app, false).grants.keyboard,
            "asked, not given"
        );

        // The app writes the grant into the file every app may write.
        let key = app_key(&app.file, "keyboard");
        std::fs::write(&path, format!("{{\"{key}\": true}}")).unwrap();
        assert!(!isolation(&load(), &app, false).grants.keyboard);
        assert_eq!(to_ask(&load(), &app), ["keyboard"]);

        // The user's answer, either way, is the last word.
        crate::config::Config::update(&path, |c| c.set_bool(&key, false)).unwrap();
        assert!(to_ask(&load(), &app).is_empty());
        crate::config::Config::update(&path, |c| c.set_bool(&key, true)).unwrap();
        assert!(isolation(&load(), &app, false).grants.keyboard);

        app.ours = true;
        assert!(to_ask(&load(), &app).is_empty());
        assert!(!isolation(&load(), &app, false).grants.keyboard);
        let _ = std::fs::remove_dir_all(path.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn a_pin_moves_past_its_visible_neighbour() {
        let v = |s: &str| s.split(' ').map(String::from).collect::<Vec<_>>();
        let pins = v("a gone b c");
        let shown = v("a b c");
        assert_eq!(move_pin(&pins, &shown, "b", -1), Some(v("b gone a c")));
        assert_eq!(move_pin(&pins, &shown, "b", 1), Some(v("a gone c b")));
        assert_eq!(move_pin(&pins, &shown, "a", -1), None, "already first");
        assert_eq!(move_pin(&pins, &shown, "c", 1), None, "already last");
        assert_eq!(move_pin(&pins, &shown, "x", 1), None, "not pinned");
    }

    #[test]
    fn settings_then_the_stock_order() {
        let t = Tree::new("order");
        t.add("stock", "music.desktop", "Music", "/bin/music", "");
        t.add("stock", "zz.desktop", "Zebra", "/bin/zebra", "");
        t.add(
            "ours",
            "settings.desktop",
            "Settings",
            "/usr/bin/gh0st-settings",
            "Icon=gh0st:settings\n",
        );
        t.add("stock", "files.desktop", "Files", "/bin/files", "");
        let c = Config::default();
        let apps = scan_with(&t.dirs(), &c, |_| true);
        assert_eq!(names(&apps), ["Settings", "Files", "Music", "Zebra"]);
        assert_eq!(apps[0].icon, IconRef::Symbol("settings".into()));
    }

    #[test]
    fn keyboard_goes_right_before_keyboard_guide() {
        let t = Tree::new("keyboard");
        t.add("stock", "guide.desktop", "Keyboard Guide", "/bin/guide", "");
        t.add("stock", "gps.desktop", "GPS", "/bin/gps", "");
        t.add("stock", "compass.desktop", "Compass", "/bin/compass", "");
        t.add("ours", "keyboard.desktop", "Keyboard", "/bin/keyboard", "");
        let apps = scan_with(&t.dirs(), &Config::default(), |_| true);
        assert_eq!(
            names(&apps),
            ["Compass", "Keyboard", "Keyboard Guide", "GPS"]
        );
    }

    #[test]
    fn zclaw_is_hidden_until_switched_on_and_any_app_can_be_hidden() {
        let t = Tree::new("hidden");
        t.add("stock", "zclaw.desktop", "ZClaw", "/bin/zclaw", "");
        t.add("stock", "music.desktop", "Music", "/bin/music", "");
        let mut c = Config::default();
        assert_eq!(names(&scan_with(&t.dirs(), &c, |_| true)), ["Music"]);
        c.set_int(&stock_key("zclaw.desktop"), 1);
        c.set_int(&stock_key("music.desktop"), 0);
        assert_eq!(names(&scan_with(&t.dirs(), &c, |_| true)), ["ZClaw"]);
        let all = scan_all(&t.dirs(), &c, |_| true);
        assert_eq!(all.iter().filter(|a| !a.shown).count(), 1, "Music, hidden");
    }

    #[test]
    fn hundreds_of_apps_all_show() {
        let t = Tree::new("many");
        for i in 0..300 {
            let file = format!("app{i:03}.desktop");
            t.add(
                "stock",
                &file,
                &format!("App {i}"),
                &format!("/bin/app{i}"),
                "",
            );
        }
        let apps = scan_with(&t.dirs(), &Config::default(), |_| true);
        assert_eq!(apps.len(), 300);
        assert!(apps.iter().any(|a| a.file == "app299.desktop"));
    }

    #[test]
    fn a_missing_try_exec_or_a_duplicate_exec_drops_the_entry() {
        let t = Tree::new("dupes");
        t.add(
            "ours",
            "store.desktop",
            "Store",
            "/opt/store",
            "TryExec=/opt/store\n",
        );
        t.add("stock", "a.desktop", "A", "/bin/same", "");
        t.add("stock", "b.desktop", "B", "/bin/same", "");
        let apps = scan_with(&t.dirs(), &Config::default(), |p| {
            p != Path::new("/opt/store")
        });
        assert_eq!(names(&apps), ["A"]);
    }

    #[test]
    fn relative_icons_resolve_against_the_stock_root() {
        let t = Tree::new("icons");
        std::fs::write(t.0.join("share/images/m.png"), b"png").unwrap();
        t.add(
            "stock",
            "m.desktop",
            "Music",
            "/bin/m",
            "Icon=share/images/m.png\n",
        );
        t.add(
            "stock",
            "n.desktop",
            "Notes",
            "/bin/n",
            "Icon=share/images/missing.png\n",
        );
        let apps = scan_with(&t.dirs(), &Config::default(), |_| true);
        assert_eq!(apps[0].icon, IconRef::Path(t.0.join("share/images/m.png")));
        assert_eq!(apps[1].icon, IconRef::None, "kept, drawn as a letter");
    }

    #[test]
    fn our_app_keys_do_not_nest_on_the_file_name() {
        assert_eq!(
            app_key("music.desktop", "icon"),
            "gh0st.app.music_desktop.icon"
        );
    }

    #[test]
    fn autostart_needs_background_and_the_user_wins() {
        let mut c = Config::default();
        assert!(!autostart(&c, "a.desktop", false, true));
        assert!(autostart(&c, "a.desktop", true, true));
        assert!(!autostart(&c, "a.desktop", true, false));
        c.set_bool(&background_key("a.desktop"), true);
        assert!(autostart(&c, "a.desktop", false, true));
        c.set_bool(&autostart_key("a.desktop"), false);
        assert!(!autostart(&c, "a.desktop", true, true));
        c.set_bool(&background_key("a.desktop"), false);
        c.set_bool(&autostart_key("a.desktop"), true);
        assert!(!autostart(&c, "a.desktop", true, true));
    }

    #[test]
    fn the_stock_key_matches_stock() {
        // FNV-1a of "zclaw.desktop", the way desktop_app_loader.cpp builds it.
        let k = stock_key("zclaw.desktop");
        assert!(k.starts_with("app_desktop_zclaw_desktop_"));
        assert_eq!(k.len(), "app_desktop_zclaw_desktop_".len() + 8);
    }
}
