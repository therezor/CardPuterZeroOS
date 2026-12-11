//! Notifications: one small file per notice, in a folder the shell watches
//! with inotify, so posting needs no daemon and works from any language.
//!
//! - `/var/lib/gh0st/notify/` for system services (root),
//! - `~/.local/state/gh0st/notify/` for apps.
//!
//! The file name is `<app>.<tag>`. `app` is the poster's desktop file stem
//! or program name, `tag` names the notice: posting the same tag again
//! replaces it. Names are lowercase letters, digits, `-` and `_`. The body
//! is `key=value` lines; unknown keys are ignored:
//!
//! ```text
//! title=12 updates ready
//! body=Gh0st 0.5, 3 security fixes
//! tone=info
//! time=1795000000
//! open=update
//! count=12
//! ```
//!
//! A notice may also name a file Enter opens in its app (`file=`, a path
//! escaped as on the shell link), up to three actions the notifications
//! panel shows as chips (`action.<id>=<label>`), and the action Enter runs
//! (`default=<id>`). `via=bus` marks one posted through D-Bus: its actions
//! go back to the poster as signals. `until=` says what ends a notice that
//! states something still true ([`Until`]).

use std::path::{Path, PathBuf};

pub const SYSTEM_DIR: &str = "/var/lib/gh0st/notify";
/// A larger file is not a notice.
const MAX_FILE: u64 = 8192;
/// Actions a notice shows, as chips over 5, 6 and 7.
pub const MAX_ACTIONS: usize = 3;
const LABEL_MAX: usize = 12;
/// The shell reads at most this many per folder, newest first.
const MAX_NOTICES: usize = 32;
const TITLE_MAX: usize = 60;
const BODY_MAX: usize = 120;
const NAME_MAX: usize = 48;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    #[default]
    Info,
    Ok,
    Warning,
    Critical,
}

impl Tone {
    fn parse(s: &str) -> Tone {
        match s {
            "ok" => Tone::Ok,
            "warning" => Tone::Warning,
            "critical" => Tone::Critical,
            _ => Tone::Info,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Tone::Info => "info",
            Tone::Ok => "ok",
            Tone::Warning => "warning",
            Tone::Critical => "critical",
        }
    }
}

/// What ends a notice, besides the user clearing it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Until {
    /// An event: the user clears it, and Enter does.
    #[default]
    User,
    /// True until its poster removes the file.
    Poster,
    /// True until Gh0st starts after its time. A boot counts.
    Shell,
    /// True until the device boots after its time.
    Boot,
}

impl Until {
    fn parse(s: &str) -> Until {
        match s {
            "poster" => Until::Poster,
            "shell" => Until::Shell,
            "boot" => Until::Boot,
            _ => Until::User,
        }
    }

    fn word(self) -> Option<&'static str> {
        match self {
            Until::User => None,
            Until::Poster => Some("poster"),
            Until::Shell => Some("shell"),
            Until::Boot => Some("boot"),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Notice {
    /// The poster: a desktop file stem or a program name.
    pub app: String,
    pub tag: String,
    pub title: String,
    pub body: String,
    pub tone: Tone,
    /// Seconds since the epoch.
    pub time: u64,
    /// What Enter opens, named as `app` is. Empty: the poster.
    pub open: String,
    /// A number for the app's tile, such as how many updates. 0: none.
    pub count: u32,
    /// Names kept separately for system Store notices, to join in the
    /// selected language. The ordinary body remains for older readers.
    pub app_titles: Vec<String>,
    /// Posted to the system folder.
    pub system: bool,
    /// A file Enter opens in the app its type opens with.
    pub file: Option<PathBuf>,
    /// (id, label): chips the panel shows, at most [`MAX_ACTIONS`].
    pub actions: Vec<(String, String)>,
    /// The action Enter runs, by id.
    pub default: String,
    /// Posted through D-Bus: actions go back to the poster on the bus.
    pub via_bus: bool,
    pub until: Until,
    /// The file it came from, when a sandboxed app posted it in its own
    /// folder: the name in it is the app's word, not the shell's.
    pub from: Option<PathBuf>,
}

impl Notice {
    /// `<app>.<tag>`: the file name, and the notice's id.
    pub fn id(&self) -> String {
        format!("{}.{}", self.app, self.tag)
    }

    /// The app Enter opens.
    pub fn target(&self) -> &str {
        if self.open.is_empty() {
            &self.app
        } else {
            &self.open
        }
    }

    /// Reads a notice from its file name and text. None if either is not
    /// one: a bad name, or no title.
    pub fn parse(file: &str, text: &str, system: bool) -> Option<Notice> {
        let (app, tag) = file.split_once('.')?;
        if !valid_name(app) || !valid_name(tag) {
            return None;
        }
        let mut n = Notice {
            app: app.into(),
            tag: tag.into(),
            system,
            ..Notice::default()
        };
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let v = v.trim();
            match k.trim() {
                "title" => n.title = clip(v, TITLE_MAX),
                "body" => n.body = clip(v, BODY_MAX),
                "tone" => n.tone = Tone::parse(v),
                "time" => n.time = v.parse().unwrap_or(0),
                "open" if valid_name(v) => n.open = v.into(),
                "count" => n.count = v.parse().unwrap_or(0),
                "app-title" if system && n.app_titles.len() < 2 && !v.is_empty() => {
                    n.app_titles.push(clip(v, TITLE_MAX));
                }
                "file" if v.starts_with('/') => n.file = Some(crate::link::path_of(v)),
                "default" if valid_name(v) => n.default = v.into(),
                "via" => n.via_bus = v == "bus",
                "until" => n.until = Until::parse(v),
                k => {
                    if let Some(id) = k.strip_prefix("action.")
                        && valid_name(id)
                        && !v.is_empty()
                        && n.actions.len() < MAX_ACTIONS
                        && !n.actions.iter().any(|(i, _)| i == id)
                    {
                        n.actions.push((id.into(), clip(v, LABEL_MAX)));
                    }
                }
            }
        }
        (!n.title.is_empty()).then_some(n)
    }

    /// The file's text.
    pub fn text(&self) -> String {
        let mut s = format!(
            "title={}\nbody={}\ntone={}\ntime={}\n",
            one_line(&self.title),
            one_line(&self.body),
            self.tone.word(),
            self.time
        );
        if !self.open.is_empty() {
            s.push_str(&format!("open={}\n", self.open));
        }
        if self.count > 0 {
            s.push_str(&format!("count={}\n", self.count));
        }
        for title in self.app_titles.iter().take(2) {
            s.push_str(&format!("app-title={}\n", one_line(title)));
        }
        if let Some(f) = &self.file {
            s.push_str(&format!("file={}\n", crate::link::path_field(f)));
        }
        for (id, label) in self.actions.iter().take(MAX_ACTIONS) {
            if valid_name(id) {
                s.push_str(&format!("action.{id}={}\n", one_line(label)));
            }
        }
        if valid_name(&self.default) {
            s.push_str(&format!("default={}\n", self.default));
        }
        if self.via_bus {
            s.push_str("via=bus\n");
        }
        if let Some(w) = self.until.word() {
            s.push_str(&format!("until={w}\n"));
        }
        s
    }

    /// It states something still true, so Enter leaves it.
    pub fn stays(&self) -> bool {
        self.until != Until::User
    }

    /// What it states ended with a boot at `boot`, or a shell started at
    /// `shell`, both in epoch seconds.
    pub fn over(&self, boot: u64, shell: u64) -> bool {
        match self.until {
            Until::User | Until::Poster => false,
            Until::Shell => boot.max(shell) > self.time,
            Until::Boot => boot > self.time,
        }
    }

    /// The label of action `id`.
    pub fn action(&self, id: &str) -> Option<&str> {
        self.actions
            .iter()
            .find(|(i, _)| i == id)
            .map(|(_, l)| l.as_str())
    }
}

/// Lowercase letters, digits, `-` and `_`, not empty, not too long.
pub fn valid_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= NAME_MAX
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

fn clip(s: &str, max: usize) -> String {
    let s = one_line(s);
    match s.char_indices().nth(max) {
        Some((i, _)) => format!("{}\u{2026}", &s[..i]),
        None => s,
    }
}

fn one_line(s: &str) -> String {
    s.replace(['\n', '\r'], " ")
}

/// The system folder, or `$GH0ST_NOTIFY_SYSTEM` for tests and the sim.
pub fn system_dir() -> PathBuf {
    std::env::var_os("GH0ST_NOTIFY_SYSTEM")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(SYSTEM_DIR))
}

fn state_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"))
        .join(".local/state/gh0st")
}

/// The apps' folder, `~/.local/state/gh0st/notify`.
pub fn user_dir() -> PathBuf {
    state_dir().join("notify")
}

/// Where the shell keeps which system notices were dismissed.
pub fn dismissed_path() -> PathBuf {
    state_dir().join("notify-dismissed")
}

/// Every notice in `dir`, newest first, at most `MAX_NOTICES`.
pub fn read_dir(dir: &Path, system: bool) -> Vec<Notice> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<Notice> = entries
        .flatten()
        .filter(|e| {
            e.metadata()
                .is_ok_and(|m| m.is_file() && m.len() <= MAX_FILE)
        })
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let text = std::fs::read_to_string(e.path()).ok()?;
            Notice::parse(&name, &text, system)
        })
        .collect();
    out.sort_by(|a, b| b.time.cmp(&a.time).then_with(|| a.id().cmp(&b.id())));
    out.truncate(MAX_NOTICES);
    out
}

/// Notices sandboxed apps posted, each in its own folder under `dir`
/// (`sandbox::notice_dir`). The folder names the app, whatever the file
/// says, and Enter opens only that app.
pub fn read_app_dirs(dir: &Path) -> Vec<Notice> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for e in entries.flatten() {
        let Ok(stem) = e.file_name().into_string() else {
            continue;
        };
        if stem.starts_with('.') || !e.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        for mut n in read_dir(&e.path(), false) {
            n.from = Some(e.path().join(n.id()));
            n.app = stem.clone();
            n.open.clear();
            out.push(n);
        }
    }
    out
}

/// Posts `n` into `dir`, replacing any notice with its id. The write is
/// atomic, through a hidden file the readers skip.
pub fn post(dir: &Path, n: &Notice) -> std::io::Result<()> {
    if !valid_name(&n.app) || !valid_name(&n.tag) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "notice names are lowercase letters, digits, - and _",
        ));
    }
    std::fs::create_dir_all(dir)?;
    let id = n.id();
    let tmp = dir.join(format!(".{id}.tmp"));
    std::fs::write(&tmp, n.text())?;
    std::fs::rename(&tmp, dir.join(id))
}

/// Removes notice `app.tag` from `dir`. Gone already is fine.
pub fn remove(dir: &Path, app: &str, tag: &str) -> std::io::Result<()> {
    if !valid_name(app) || !valid_name(tag) {
        return Ok(());
    }
    match std::fs::remove_file(dir.join(format!("{app}.{tag}"))) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// System notices the user dismissed, by id and time: a newer post of the
/// same id shows again.
#[derive(Default)]
pub struct Dismissed {
    list: Vec<(String, u64)>,
}

impl Dismissed {
    pub fn load(path: &Path) -> Dismissed {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        let list = text
            .lines()
            .filter_map(|l| {
                let (id, t) = l.split_once('\t')?;
                Some((id.to_string(), t.parse().ok()?))
            })
            .collect();
        Dismissed { list }
    }

    pub fn has(&self, n: &Notice) -> bool {
        self.list
            .iter()
            .any(|(id, t)| *id == n.id() && *t == n.time)
    }

    pub fn add(&mut self, n: &Notice) {
        let id = n.id();
        self.list.retain(|(i, _)| *i != id);
        self.list.push((id, n.time));
    }

    /// Forgets ids no longer posted, so the file never grows.
    pub fn keep_only(&mut self, live: &[Notice]) {
        self.list
            .retain(|(id, _)| live.iter().any(|n| n.system && n.id() == *id));
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let text: String = self
            .list
            .iter()
            .map(|(id, t)| format!("{id}\t{t}\n"))
            .collect();
        std::fs::write(path, text)
    }
}

/// Seconds since the epoch, now.
pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

pub fn app_updates(count: u32) -> String {
    use crate::i18n::{tr, tr_arg};
    if count == 1 {
        tr("1 app update").into()
    } else {
        tr_arg("{count} app updates", "{count}", count)
    }
}

pub fn app_names(first: &[&str], count: usize) -> String {
    use crate::i18n::tr_args;
    match first {
        [] => String::new(),
        [one] => one.to_string(),
        [a, b, ..] if count <= 2 => tr_args("{a} and {b}", &[("{a}", a), ("{b}", b)]),
        [a, b, ..] => tr_args(
            "{a}, {b} and {count} more",
            &[
                ("{a}", a),
                ("{b}", b),
                ("{count}", &(count - 2).to_string()),
            ],
        ),
    }
}

/// "now", "5 min", "3 h", "2 d": how long ago, for a row's right side.
pub fn age(then: u64, now: u64) -> String {
    use crate::i18n::{tr, tr_arg};
    let s = now.saturating_sub(then);
    match s {
        0..60 => tr("now").into(),
        60..3600 => tr_arg("{count} min", "{count}", s / 60),
        3600..86400 => tr_arg("{count} h", "{count}", s / 3600),
        _ => tr_arg("{count} d", "{count}", s / 86400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("gh0st-notify-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn a_notice_round_trips_through_its_file() {
        let n = Notice {
            app: "gh0st-update".into(),
            tag: "updates".into(),
            title: "12 updates ready".into(),
            body: "Gh0st 0.5\nand more".into(),
            tone: Tone::Info,
            time: 1_795_000_000,
            open: "update".into(),
            count: 12,
            system: true,
            ..Notice::default()
        };
        let back = Notice::parse(&n.id(), &n.text(), true).unwrap();
        assert_eq!(back.body, "Gh0st 0.5 and more");
        assert_eq!(
            back,
            Notice {
                body: back.body.clone(),
                ..n
            }
        );
    }

    #[test]
    fn bad_names_and_empty_titles_are_not_notices() {
        assert!(Notice::parse("Updates.x", "title=a", false).is_none());
        assert!(Notice::parse("app", "title=a", false).is_none());
        assert!(Notice::parse(".app.tag.tmp", "title=a", false).is_none());
        assert!(Notice::parse("app.tag", "body=no title", false).is_none());
        assert!(
            Notice::parse("app.tag", "title=a\nopen=../etc", false)
                .unwrap()
                .open
                .is_empty()
        );
    }

    #[test]
    fn long_text_is_clipped_on_a_character() {
        let n = Notice::parse("a.b", &format!("title={}", "é".repeat(80)), false).unwrap();
        assert_eq!(n.title.chars().count(), TITLE_MAX + 1);
        assert!(n.title.ends_with('\u{2026}'));
    }

    #[test]
    fn posting_a_tag_again_replaces_it_and_reads_come_newest_first() {
        let d = temp("post");
        let mut n = Notice {
            app: "rec".into(),
            tag: "saved".into(),
            title: "Saved".into(),
            time: 10,
            ..Notice::default()
        };
        post(&d, &n).unwrap();
        n.title = "Saved again".into();
        post(&d, &n).unwrap();
        let other = Notice {
            tag: "older".into(),
            title: "Older".into(),
            time: 5,
            ..n.clone()
        };
        post(&d, &other).unwrap();
        std::fs::write(d.join(".rec.x.tmp"), "title=half written").unwrap();
        let all = read_dir(&d, false);
        assert_eq!(
            all.iter().map(|n| n.title.as_str()).collect::<Vec<_>>(),
            ["Saved again", "Older"]
        );
        remove(&d, "rec", "saved").unwrap();
        remove(&d, "rec", "saved").unwrap();
        assert_eq!(read_dir(&d, false).len(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_dismissed_notice_shows_again_when_posted_anew() {
        let d = temp("dismiss");
        let path = d.join("dismissed");
        let n = Notice {
            app: "gh0st-update".into(),
            tag: "updates".into(),
            title: "3 updates".into(),
            time: 100,
            system: true,
            ..Notice::default()
        };
        let mut seen = Dismissed::default();
        seen.add(&n);
        seen.save(&path).unwrap();
        let seen = Dismissed::load(&path);
        assert!(seen.has(&n));
        assert!(!seen.has(&Notice {
            time: 200,
            ..n.clone()
        }));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn ages_read_short() {
        assert_eq!(age(1000, 1030), "now");
        assert_eq!(age(1000, 1000 + 5 * 60), "5 min");
        assert_eq!(age(0, 3 * 3600), "3 h");
        assert_eq!(age(0, 2 * 86400 + 5), "2 d");
        assert_eq!(age(10, 5), "now");
    }

    #[test]
    fn only_system_notices_read_app_titles_for_localized_summaries() {
        let text = "title=3 app updates\ncount=3\napp-title=A and B\napp-title=Tools\n";
        let n = Notice::parse("gh0st-store.apps", text, true).unwrap();
        let titles: Vec<&str> = n.app_titles.iter().map(String::as_str).collect();
        assert_eq!(
            app_names(&titles, n.count as usize),
            "A and B, Tools and 1 more"
        );
        assert!(
            Notice::parse("demo.test", text, false)
                .unwrap()
                .app_titles
                .is_empty()
        );
        use crate::i18n::{Language, set_language};
        set_language(Language::SimplifiedChinese);
        assert_eq!(
            app_names(&titles, n.count as usize),
            "A and B、Tools及其他 1 项"
        );
    }

    #[test]
    fn files_actions_and_the_default_round_trip() {
        let n = Notice {
            app: "gh0st-media".into(),
            tag: "playing".into(),
            title: "Night Drive".into(),
            file: Some(PathBuf::from("/home/u/Music/a\tb.mp3")),
            actions: vec![
                ("pause".into(), "Pause".into()),
                ("next".into(), "Next".into()),
            ],
            default: "show".into(),
            via_bus: true,
            ..Notice::default()
        };
        let back = Notice::parse(&n.id(), &n.text(), false).unwrap();
        assert_eq!(back.file, n.file);
        assert_eq!(back.actions, n.actions);
        assert_eq!(back.default, "show");
        assert!(back.via_bus);
        assert_eq!(back.action("next"), Some("Next"));
        // Bad ids, a fourth action and an empty label are dropped.
        let text =
            "title=t\naction.ok=A\naction.Bad=B\naction.e=\naction.x=X\naction.y=Y\naction.z=Z\n";
        let n = Notice::parse("a.b", text, false).unwrap();
        assert_eq!(n.actions.len(), 3);
        assert!(n.action("Bad").is_none());
    }

    #[test]
    fn until_round_trips_and_an_unknown_end_is_an_event() {
        for until in [Until::User, Until::Poster, Until::Shell, Until::Boot] {
            let n = Notice {
                app: "a".into(),
                tag: "b".into(),
                title: "t".into(),
                until,
                ..Notice::default()
            };
            assert_eq!(Notice::parse("a.b", &n.text(), false).unwrap().until, until);
        }
        assert!(!Notice::default().text().contains("until"));
        let n = Notice::parse("a.b", "title=t\nuntil=later", false).unwrap();
        assert_eq!(n.until, Until::User);
        assert!(!n.stays());
    }

    #[test]
    fn a_notice_ends_with_the_restart_it_waits_for() {
        let at = |until| Notice {
            time: 100,
            until,
            ..Notice::default()
        };
        // Booted and the shell started before it: still true.
        for u in [Until::User, Until::Poster, Until::Shell, Until::Boot] {
            assert!(!at(u).over(50, 60));
        }
        // Gh0st started again after it.
        assert!(at(Until::Shell).over(50, 150));
        assert!(!at(Until::Boot).over(50, 150));
        // The device booted after it.
        assert!(at(Until::Shell).over(150, 0));
        assert!(at(Until::Boot).over(150, 160));
        // Only its poster or the user ends the rest.
        assert!(!at(Until::Poster).over(150, 160));
        assert!(!at(Until::User).over(150, 160));
        assert!(at(Until::Poster).stays());
    }
}
