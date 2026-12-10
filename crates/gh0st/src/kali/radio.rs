//! Getting a Wi-Fi interface ready for a Network tool, and putting it back.
//! The helper does what `airmon-ng check kill` would, for one interface
//! only: NetworkManager lets go of it (unmanaged), rfkill unblocks its
//! radio, and monitor mode when asked. Every step is written to a job file
//! first, so a crash is undone the next time a helper starts.

use std::path::{Path, PathBuf};

/// Runs a command, giving its stdout. Tests stand in for nmcli, iw, ip and
/// rfkill.
pub type Run<'a> = &'a dyn Fn(&str, &[&str]) -> Result<String, String>;

// Linux's link flags, as sysfs gives them.
const IFF_UP: u32 = 0x1;
const IFF_NOTRAILERS: u32 = 0x20;
const IFF_PROMISC: u32 = 0x100;
const IFF_ALLMULTI: u32 = 0x200;
const IFF_MULTICAST: u32 = 0x1000;

pub fn run_real(prog: &str, args: &[&str]) -> Result<String, String> {
    let out = std::process::Command::new(prog)
        .args(args)
        .env("LC_ALL", "C")
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("{prog}: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(format!(
            "{prog} {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

/// What was changed, so it can be undone. One line each in the job file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Undo {
    pub iface: String,
    /// The rfkill index unblocked for the run.
    pub unblocked: Option<u32>,
    /// NetworkManager managed it before.
    pub was_managed: bool,
    /// It was set to monitor mode.
    pub monitor: bool,
    /// Its link flags before. A tool may change them: airodump-ng
    /// leaves an adapter promiscuous.
    pub flags: Option<u32>,
}

impl Undo {
    pub fn text(&self) -> String {
        let mut s = format!("iface {}\n", self.iface);
        if let Some(i) = self.unblocked {
            s += &format!("unblocked {i}\n");
        }
        if self.was_managed {
            s += "managed\n";
        }
        if self.monitor {
            s += "monitor\n";
        }
        if let Some(f) = self.flags {
            s += &format!("flags {f:#x}\n");
        }
        s
    }

    pub fn parse(t: &str) -> Option<Undo> {
        let mut u = Undo::default();
        for l in t.lines() {
            let (k, v) = l.split_once(' ').unwrap_or((l, ""));
            match k {
                "iface" if gh0st_core::nettools::is_iface(v) => u.iface = v.into(),
                "unblocked" => u.unblocked = Some(v.parse().ok()?),
                "managed" => u.was_managed = true,
                "monitor" => u.monitor = true,
                "flags" => u.flags = Some(hex(v)?),
                // The mark's lines share the file.
                "app" | "tool" => {}
                _ => return None,
            }
        }
        (!u.iface.is_empty()).then_some(u)
    }
}

/// The rfkill index of `iface`'s radio, from sysfs.
pub fn rfkill_of(sys: &Path, iface: &str) -> Option<u32> {
    let phy = sys.join("class/net").join(iface).join("phy80211");
    std::fs::read_dir(&phy)
        .ok()?
        .flatten()
        .find_map(|e| e.file_name().to_str()?.strip_prefix("rfkill")?.parse().ok())
}

fn hex(v: &str) -> Option<u32> {
    u32::from_str_radix(v.trim().trim_start_matches("0x"), 16).ok()
}

fn link_flags(sys: &Path, iface: &str) -> Option<u32> {
    std::fs::read_to_string(sys.join("class/net").join(iface).join("flags"))
        .ok()
        .and_then(|f| hex(&f))
}

/// Another live job holds `iface`. Stale jobs are gone by now: the helper
/// tidies before it serves.
fn held_elsewhere(job: &Path, iface: &str) -> bool {
    let Some(dir) = job.parent() else {
        return false;
    };
    let line = format!("iface {iface}");
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path() != job)
        .any(|e| std::fs::read_to_string(e.path()).is_ok_and(|t| t.lines().any(|l| l == line)))
}

fn soft_blocked(sys: &Path, idx: u32) -> bool {
    std::fs::read_to_string(sys.join(format!("class/rfkill/rfkill{idx}/soft")))
        .is_ok_and(|s| s.trim() == "1")
}

/// NetworkManager's state for `iface`: whether it manages it and whether a
/// connection is up on it (Wi-Fi, or the hotspot).
fn nm_state(run: Run, iface: &str) -> Result<(bool, bool), String> {
    let out = run(
        "nmcli",
        &["-t", "-g", "GENERAL.STATE", "device", "show", iface],
    )?;
    let state: u32 = out
        .split_whitespace()
        .next()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    // 10 unmanaged; 100 activated; 40 to 90 on the way there.
    Ok((state != 10, (40..=100).contains(&state)))
}

/// Gets `iface` ready. The undo comes back even on failure, holding what
/// was done, so the caller always undoes it.
pub fn prepare(
    run: Run,
    sys: &Path,
    iface: &str,
    monitor: bool,
    job: &Path,
) -> (Undo, Result<(), gh0st_core::nettools::Refusal>) {
    use gh0st_core::nettools::Refusal;
    let mut u = Undo {
        iface: iface.into(),
        ..Undo::default()
    };
    if !sys.join("class/net").join(iface).exists() {
        return (u, Err(Refusal::Failed(format!("No interface {iface}"))));
    }
    let save = |u: &Undo| {
        let t = std::fs::read_to_string(job).unwrap_or_default();
        let mark: String = t
            .lines()
            .filter(|l| l.starts_with("app ") || l.starts_with("tool "))
            .map(|l| format!("{l}\n"))
            .collect();
        let _ = gh0st_core::config::write_atomic(job, format!("{mark}{}", u.text()).as_bytes());
    };
    // Claimed before the others are read: two at once both refuse.
    save(&u);
    if held_elsewhere(job, iface) {
        return (u, Err(Refusal::Busy(iface.into())));
    }
    // An error is no NetworkManager: nothing to take it from.
    let nm = nm_state(run, iface);
    if let Ok((_, true)) = nm {
        return (u, Err(Refusal::Busy(iface.into())));
    }
    u.flags = link_flags(sys, iface);
    if let Ok((true, _)) = nm {
        u.was_managed = true;
        save(&u);
        if let Err(e) = run("nmcli", &["device", "set", iface, "managed", "no"]) {
            return (u, Err(Refusal::Failed(e)));
        }
    }
    if let Some(idx) = rfkill_of(sys, iface)
        && soft_blocked(sys, idx)
    {
        u.unblocked = Some(idx);
        save(&u);
        if let Err(e) = run("rfkill", &["unblock", &idx.to_string()]) {
            return (u, Err(Refusal::Failed(e)));
        }
    }
    if monitor {
        u.monitor = true;
        save(&u);
        let steps: [&[&str]; 3] = [
            &["link", "set", iface, "down"],
            &["dev", iface, "set", "type", "monitor"],
            &["link", "set", iface, "up"],
        ];
        for (i, s) in steps.iter().enumerate() {
            let prog = if i == 1 { "iw" } else { "ip" };
            if let Err(e) = run(prog, s) {
                return (u, Err(Refusal::Failed(e)));
            }
        }
    }
    save(&u);
    (u, Ok(()))
}

/// Puts back what `prepare` changed, in reverse. Every step is tried.
pub fn undo(run: Run, u: &Undo) {
    let i = u.iface.as_str();
    if u.monitor {
        let _ = run("ip", &["link", "set", i, "down"]);
        let _ = run("iw", &["dev", i, "set", "type", "managed"]);
    }
    if let Some(f) = u.flags {
        let on = |bit| if f & bit != 0 { "on" } else { "off" };
        let trailers = if f & IFF_NOTRAILERS != 0 { "off" } else { "on" };
        let link = if f & IFF_UP != 0 { "up" } else { "down" };
        let _ = run(
            "ip",
            &[
                "link",
                "set",
                i,
                "promisc",
                on(IFF_PROMISC),
                "allmulticast",
                on(IFF_ALLMULTI),
                "multicast",
                on(IFF_MULTICAST),
                "trailers",
                trailers,
                link,
            ],
        );
    }
    if let Some(idx) = u.unblocked {
        let _ = run("rfkill", &["block", &idx.to_string()]);
    }
    if u.was_managed {
        let _ = run("nmcli", &["device", "set", i, "managed", "yes"]);
    }
}

/// Job files left by a helper that died: their pid is gone.
pub fn stale(dir: &Path, alive: &dyn Fn(u32) -> bool) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    rd.flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| n.parse::<u32>().ok())
                .is_some_and(|pid| !alive(pid))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("gh0st-radio-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A sysfs with `wlan1` on rfkill2, soft-blocked.
    fn sys(d: &Path) -> PathBuf {
        let s = d.join("sys");
        std::fs::create_dir_all(s.join("class/net/wlan1/phy80211/rfkill2")).unwrap();
        std::fs::create_dir_all(s.join("class/rfkill/rfkill2")).unwrap();
        std::fs::write(s.join("class/rfkill/rfkill2/soft"), "1\n").unwrap();
        std::fs::write(s.join("class/net/wlan1/flags"), "0x1003\n").unwrap();
        s
    }

    fn fake<'a>(
        state: &'static str,
        log: &'a RefCell<Vec<String>>,
    ) -> impl Fn(&str, &[&str]) -> Result<String, String> + 'a {
        move |p: &str, a: &[&str]| {
            log.borrow_mut().push(format!("{p} {}", a.join(" ")));
            Ok(if p == "nmcli" && a.contains(&"show") {
                format!("{state}\n")
            } else {
                String::new()
            })
        }
    }

    #[test]
    fn prepare_then_undo_puts_everything_back() {
        let d = scratch("prep");
        let s = sys(&d);
        let job = d.join("123");
        std::fs::write(&job, "app scanner\ntool airodump-ng\n").unwrap();
        let log = RefCell::new(Vec::new());
        let run = fake("30 (disconnected)", &log);
        let (u, r) = prepare(&run, &s, "wlan1", true, &job);
        assert_eq!(r, Ok(()));
        assert_eq!(
            u,
            Undo {
                iface: "wlan1".into(),
                unblocked: Some(2),
                was_managed: true,
                monitor: true,
                flags: Some(0x1003),
            }
        );
        let saved = std::fs::read_to_string(&job).unwrap();
        assert!(saved.starts_with("app scanner\ntool airodump-ng\n"));
        assert_eq!(Undo::parse(&saved), Some(u.clone()));
        undo(&run, &u);
        assert_eq!(
            log.borrow()
                .iter()
                .skip(1)
                .map(String::as_str)
                .collect::<Vec<_>>(),
            [
                "nmcli device set wlan1 managed no",
                "rfkill unblock 2",
                "ip link set wlan1 down",
                "iw dev wlan1 set type monitor",
                "ip link set wlan1 up",
                "ip link set wlan1 down",
                "iw dev wlan1 set type managed",
                "ip link set wlan1 promisc off allmulticast off multicast on trailers on up",
                "rfkill block 2",
                "nmcli device set wlan1 managed yes",
            ]
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_connected_interface_is_refused_untouched() {
        let d = scratch("busy");
        let s = sys(&d);
        let log = RefCell::new(Vec::new());
        let run = fake("100 (connected)", &log);
        let (u, r) = prepare(&run, &s, "wlan1", true, &d.join("1"));
        assert_eq!(r, Err(gh0st_core::nettools::Refusal::Busy("wlan1".into())));
        assert_eq!(u.text(), "iface wlan1\n");
        assert_eq!(log.borrow().len(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn an_interface_another_tool_holds_is_refused_untouched() {
        let d = scratch("held");
        let s = sys(&d);
        std::fs::write(d.join("50"), "app other\ntool tcpdump\niface wlan1\n").unwrap();
        let log = RefCell::new(Vec::new());
        let run = fake("10 (unmanaged)", &log);
        let (u, r) = prepare(&run, &s, "wlan1", true, &d.join("60"));
        assert_eq!(r, Err(gh0st_core::nettools::Refusal::Busy("wlan1".into())));
        undo(&run, &u);
        assert!(log.borrow().is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_missing_interface_is_refused() {
        let d = scratch("none");
        let s = sys(&d);
        let log = RefCell::new(Vec::new());
        let run = fake("30", &log);
        let (_, r) = prepare(&run, &s, "wlan9", false, &d.join("1"));
        assert!(matches!(r, Err(gh0st_core::nettools::Refusal::Failed(_))));
        assert!(log.borrow().is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn stale_jobs_are_the_dead_ones() {
        let d = scratch("stale");
        for n in ["10", "20", "notes"] {
            std::fs::write(d.join(n), "iface wlan1\n").unwrap();
        }
        let s = stale(&d, &|pid| pid == 20);
        assert_eq!(s, [d.join("10")]);
        let _ = std::fs::remove_dir_all(&d);
    }
}
