//! USB drives, from the shell's side: a drive plugged in mounts while the
//! device is unlocked, and a notice says so. One pulled without Eject is
//! tidied away with a warning. `gh0st-helper drive` does the root work;
//! this decides when to ask it, from a scan of `/sys/block` and mountinfo
//! on each kernel uevent.

use gh0st_core::drives::{Drive, Part};
use gh0st_core::notify::{self, Notice, Tone};
use std::path::{Path, PathBuf};

/// What to ask the helper for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    Mount(String),
    Tidy,
}

/// What a scan saw.
pub struct Seen<'a> {
    pub parts: &'a [Part],
    /// Everything mounted: a part mounted anywhere is not ours to mount.
    pub mounted_devs: &'a [(u32, u32)],
    /// Drives under our base.
    pub drives: &'a [Drive],
    /// Whether `sys/class/block/NAME` exists.
    pub present: &'a dyn Fn(&str) -> bool,
}

#[derive(Default)]
pub struct Drives {
    /// Parts already asked for, by name and insertion number: a part that
    /// was skipped or failed isn't asked again until it is plugged again.
    tried: Vec<(String, u64)>,
    /// A mount job is out. One at a time, so two drives with one label
    /// don't race for a folder name.
    mounting: bool,
    tidying: bool,
    /// Drives seen mounted, so one that goes can be told apart.
    known: Vec<Drive>,
    /// Mount points already tidied: a tidy that fails isn't asked again.
    tidied: Vec<PathBuf>,
    /// The first scan has run: notices from before it were swept.
    started: bool,
    /// Notices to post or take down.
    pub out: Vec<Note>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Note {
    Post(Box<Notice>),
    Remove(String),
    /// Every drive notice but these tags goes: the first scan, after a
    /// restart that left notices for drives no longer mounted.
    Keep(Vec<String>),
}

pub const APP: &str = "gh0st";

fn tag(device: &str) -> String {
    format!("drive-{device}")
}

impl Drives {
    /// After a scan: what to run now. `can_mount` is false while locked,
    /// dark or in setup; what waits mounts on the next scan that may.
    pub fn plan(&mut self, seen: &Seen, can_mount: bool) -> Vec<Act> {
        let mut acts = Vec::new();
        let plugged: Vec<(String, u64)> =
            seen.parts.iter().map(|p| (p.name.clone(), p.seq)).collect();
        // Forget tries for parts that are gone, so a replug is new.
        self.tried.retain(|t| plugged.contains(t));
        if !self.started {
            self.started = true;
            let keep = seen
                .drives
                .iter()
                .filter_map(|d| d.device())
                .map(tag)
                .collect();
            self.out.push(Note::Keep(keep));
        }
        self.tidied
            .retain(|p| seen.drives.iter().any(|d| d.point == *p));
        // Mounts whose device is gone: pulled out without Eject.
        let dead: Vec<&Drive> = seen
            .drives
            .iter()
            .filter(|d| d.device().is_some_and(|n| !(seen.present)(n)))
            .collect();
        let pulled: Vec<&Drive> = dead
            .iter()
            .copied()
            .filter(|d| !self.tidied.contains(&d.point))
            .collect();
        if !pulled.is_empty() && !self.tidying {
            self.tidying = true;
            self.tidied.extend(pulled.iter().map(|d| d.point.clone()));
            acts.push(Act::Tidy);
            for d in &pulled {
                self.out.push(Note::Post(Box::new(Notice {
                    app: APP.into(),
                    tag: tag(d.device().unwrap_or_default()),
                    title: gh0st_core::i18n::tr_arg(
                        "{name} was removed without Eject",
                        "{name}",
                        &d.name,
                    ),
                    body: gh0st_core::i18n::tr("Recent changes on it may be lost.").into(),
                    tone: Tone::Warning,
                    time: notify::now_secs(),
                    ..Notice::default()
                })));
            }
        }
        // A drive ejected, or unmounted some other way: its notice goes.
        for d in &self.known {
            let still = seen.drives.iter().any(|n| n.point == d.point);
            let warned = dead.iter().any(|p| p.point == d.point);
            if !still
                && !warned
                && let Some(dev) = d.device()
            {
                self.out.push(Note::Remove(tag(dev)));
                // Unmounted on purpose: it stays so while plugged.
                if let Some(p) = seen.parts.iter().find(|p| p.name == dev) {
                    self.tried.push((p.name.clone(), p.seq));
                }
            }
        }
        self.known = seen
            .drives
            .iter()
            .filter(|d| !dead.iter().any(|p| p.point == d.point))
            .cloned()
            .collect();
        if can_mount && !self.mounting {
            let next = seen.parts.iter().find(|p| {
                !seen.mounted_devs.contains(&p.dev)
                    && !self.tried.contains(&(p.name.clone(), p.seq))
            });
            if let Some(p) = next {
                self.tried.push((p.name.clone(), p.seq));
                self.mounting = true;
                acts.push(Act::Mount(p.name.clone()));
            }
        }
        acts
    }

    /// The helper's answer to `drive mount NAME`: its stdout, or None when
    /// it failed. The shell scans again after this.
    pub fn mounted(&mut self, name: &str, part: Option<&Part>, out: Option<&str>) {
        self.mounting = false;
        let Some(out) = out else { return };
        let line = out.lines().next().unwrap_or_default();
        let what = match part {
            Some(p) => gh0st_core::i18n::tr_arg(
                "USB drive, {size}",
                "{size}",
                gh0st_core::update::size_text(p.bytes),
            ),
            None => gh0st_core::i18n::tr("USB drive").into(),
        };
        if let Some(path) = line.strip_prefix("mounted ") {
            let point = PathBuf::from(path);
            let label = point
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            self.out.push(Note::Post(Box::new(Notice {
                app: APP.into(),
                tag: tag(name),
                title: gh0st_core::i18n::tr_arg("{label} is ready", "{label}", &label),
                body: gh0st_core::i18n::tr_arg(
                    "{what}. Eject it in Files before you pull it out.",
                    "{what}",
                    &what,
                ),
                tone: Tone::Info,
                time: notify::now_secs(),
                file: Some(point),
                ..Notice::default()
            })));
        } else if let Some(t) = line.strip_prefix("unsupported ") {
            self.out.push(Note::Post(Box::new(Notice {
                app: APP.into(),
                tag: tag(name),
                title: gh0st_core::i18n::tr("Can't read this drive").into(),
                body: gh0st_core::i18n::tr_arg(
                    "Its format, {type}, isn't one Gh0st OS reads.",
                    "{type}",
                    t,
                ),
                tone: Tone::Warning,
                time: notify::now_secs(),
                ..Notice::default()
            })));
        }
    }

    pub fn tidied(&mut self) {
        self.tidying = false;
    }
}

/// What the shell reads for a scan: sysfs and mountinfo, from the system
/// or, under `--sim`, a test's tree.
pub struct Source {
    pub sys: PathBuf,
    pub mountinfo: PathBuf,
    pub helper: Vec<String>,
}

impl Source {
    pub fn system() -> Source {
        Source {
            sys: "/sys".into(),
            mountinfo: "/proc/self/mountinfo".into(),
            helper: vec!["pkexec".into(), "/usr/libexec/gh0st-helper".into()],
        }
    }

    /// Under `--sim`: `GH0ST_SYS` names a tree with `block/`, `class/block/`
    /// and a `mountinfo` file, and `GH0ST_DRIVE_HELPER` the stand-in for
    /// the helper. Without both, a sim leaves drives alone.
    pub fn sim() -> Option<Source> {
        let sys = PathBuf::from(std::env::var_os("GH0ST_SYS")?);
        let helper = std::env::var("GH0ST_DRIVE_HELPER").ok()?;
        Some(Source {
            mountinfo: sys.join("mountinfo"),
            sys,
            helper: vec![helper],
        })
    }

    pub fn present(&self, name: &str) -> bool {
        Path::new(&self.sys).join("class/block").join(name).exists()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(name: &str, dev: (u32, u32), seq: u64) -> Part {
        Part {
            name: name.into(),
            disk: name.trim_end_matches(char::is_numeric).into(),
            dev,
            bytes: 16_000_000_000,
            seq,
            model: "Kingston".into(),
        }
    }

    fn drive(name: &str, device: &str) -> Drive {
        Drive {
            name: name.into(),
            point: Path::new("/run/media/lol").join(name),
            source: format!("/dev/{device}"),
            fs: "vfat".into(),
            read_only: false,
        }
    }

    fn plan(
        d: &mut Drives,
        parts: &[Part],
        mounted: &[Drive],
        gone: &[&str],
        can: bool,
    ) -> Vec<Act> {
        let devs: Vec<(u32, u32)> = mounted
            .iter()
            .filter_map(|m| parts.iter().find(|p| Some(p.name.as_str()) == m.device()))
            .map(|p| p.dev)
            .collect();
        let present = |n: &str| !gone.contains(&n);
        d.plan(
            &Seen {
                parts,
                mounted_devs: &devs,
                drives: mounted,
                present: &present,
            },
            can,
        )
    }

    fn titles(d: &mut Drives) -> Vec<String> {
        std::mem::take(&mut d.out)
            .into_iter()
            .filter_map(|n| match n {
                Note::Post(n) => Some(n.title),
                Note::Remove(t) => Some(format!("-{t}")),
                Note::Keep(_) => None,
            })
            .collect()
    }

    #[test]
    fn the_first_scan_keeps_notices_of_mounted_drives_only() {
        let mut d = Drives::default();
        let parts = [part("sda1", (8, 1), 3)];
        let m = [drive("KINGSTON", "sda1")];
        plan(&mut d, &parts, &m, &[], true);
        assert_eq!(d.out[0], Note::Keep(vec!["drive-sda1".into()]));
        d.out.clear();
        plan(&mut d, &parts, &m, &[], true);
        assert!(d.out.is_empty());
    }

    #[test]
    fn a_tidy_that_leaves_the_mount_is_not_asked_again() {
        let mut d = Drives::default();
        let m = [drive("KINGSTON", "sda1")];
        plan(&mut d, &[part("sda1", (8, 1), 3)], &m, &[], true);
        assert_eq!(plan(&mut d, &[], &m, &["sda1"], true), [Act::Tidy]);
        d.tidied();
        titles(&mut d);
        assert!(plan(&mut d, &[], &m, &["sda1"], true).is_empty());
        assert!(titles(&mut d).is_empty(), "one warning");
    }

    #[test]
    fn a_plug_mounts_once_and_says_so() {
        let mut d = Drives::default();
        let parts = [part("sda1", (8, 1), 3)];
        assert_eq!(
            plan(&mut d, &parts, &[], &[], true),
            [Act::Mount("sda1".into())]
        );
        // Another uevent while the job runs asks nothing.
        assert!(plan(&mut d, &parts, &[], &[], true).is_empty());
        d.mounted(
            "sda1",
            Some(&parts[0]),
            Some("mounted /run/media/lol/KINGSTON\n"),
        );
        assert_eq!(titles(&mut d), ["KINGSTON is ready"]);
        let m = [drive("KINGSTON", "sda1")];
        assert!(plan(&mut d, &parts, &m, &[], true).is_empty());
    }

    #[test]
    fn a_locked_device_waits_for_the_unlock() {
        let mut d = Drives::default();
        let parts = [part("sda1", (8, 1), 3)];
        assert!(plan(&mut d, &parts, &[], &[], false).is_empty());
        assert_eq!(
            plan(&mut d, &parts, &[], &[], true),
            [Act::Mount("sda1".into())]
        );
    }

    #[test]
    fn a_skip_or_a_failure_is_not_asked_again_until_a_replug() {
        let mut d = Drives::default();
        let parts = [part("sda1", (8, 1), 3)];
        plan(&mut d, &parts, &[], &[], true);
        d.mounted("sda1", Some(&parts[0]), Some("skip\n"));
        assert!(titles(&mut d).is_empty());
        assert!(plan(&mut d, &parts, &[], &[], true).is_empty());
        plan(&mut d, &[], &[], &[], true);
        let again = [part("sda1", (8, 1), 4)];
        assert_eq!(
            plan(&mut d, &again, &[], &[], true),
            [Act::Mount("sda1".into())]
        );
        d.mounted("sda1", None, None);
        assert!(plan(&mut d, &again, &[], &[], true).is_empty());
    }

    #[test]
    fn parts_mount_one_at_a_time() {
        let mut d = Drives::default();
        let parts = [part("sda1", (8, 1), 3), part("sda2", (8, 2), 3)];
        assert_eq!(
            plan(&mut d, &parts, &[], &[], true),
            [Act::Mount("sda1".into())]
        );
        d.mounted("sda1", Some(&parts[0]), Some("mounted /run/media/lol/A"));
        let m = [drive("A", "sda1")];
        assert_eq!(
            plan(&mut d, &parts, &m, &[], true),
            [Act::Mount("sda2".into())]
        );
    }

    #[test]
    fn an_unsupported_drive_is_told_once() {
        let mut d = Drives::default();
        let parts = [part("sda1", (8, 1), 3)];
        plan(&mut d, &parts, &[], &[], true);
        d.mounted("sda1", Some(&parts[0]), Some("unsupported btrfs\n"));
        assert_eq!(titles(&mut d), ["Can't read this drive"]);
        assert!(plan(&mut d, &parts, &[], &[], true).is_empty());
        assert!(titles(&mut d).is_empty());
    }

    #[test]
    fn a_pull_without_eject_is_tidied_with_a_warning() {
        let mut d = Drives::default();
        let parts = [part("sda1", (8, 1), 3)];
        let m = [drive("KINGSTON", "sda1")];
        plan(&mut d, &parts, &m, &[], true);
        let acts = plan(&mut d, &[], &m, &["sda1"], true);
        assert_eq!(acts, [Act::Tidy]);
        assert_eq!(titles(&mut d), ["KINGSTON was removed without Eject"]);
        // Until tidy answers, no second one.
        assert!(plan(&mut d, &[], &m, &["sda1"], true).is_empty());
        d.tidied();
        assert!(plan(&mut d, &[], &[], &["sda1"], true).is_empty());
        assert!(titles(&mut d).is_empty(), "the warning stays");
    }

    #[test]
    fn an_eject_takes_the_notice_down() {
        let mut d = Drives::default();
        let parts = [part("sda1", (8, 1), 3)];
        let m = [drive("KINGSTON", "sda1")];
        plan(&mut d, &parts, &m, &[], true);
        assert!(plan(&mut d, &parts, &[], &[], false).is_empty());
        assert_eq!(titles(&mut d), ["-drive-sda1"]);
        // Still on the bus after the eject: it isn't mounted again.
        assert!(plan(&mut d, &parts, &[], &[], true).is_empty());
    }
}
