//! Radio switches through `/dev/rfkill`. Stock boots with every radio
//! blocked; the user's session ACL usually allows the write, and the root
//! helper covers the rest.

use std::io::Write;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Radio {
    Wlan = 1,
    Bluetooth = 2,
}

/// `struct rfkill_event`: idx, type, op, soft, hard. Op 3 changes every
/// switch of the type.
fn event(radio: Radio, blocked: bool) -> [u8; 8] {
    [0, 0, 0, 0, radio as u8, 3, blocked as u8, 0]
}

/// Blocks or unblocks every switch of `radio`.
pub fn set(radio: Radio, blocked: bool) -> std::io::Result<()> {
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .open("/dev/rfkill")?;
    f.write_all(&event(radio, blocked))
}

/// Whether any Wi-Fi radio is free to run: neither switch blocks it.
/// `root` is `/sys/class/rfkill`.
pub fn wlan_on(root: &std::path::Path) -> bool {
    let read = |p: std::path::PathBuf| std::fs::read_to_string(p).unwrap_or_default();
    std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .any(|d| {
            read(d.join("type")).trim() == "wlan"
                && read(d.join("soft")).trim() == "0"
                && read(d.join("hard")).trim() == "0"
        })
}

/// Whether a switch of `radio` is blocked in software. `root` is
/// `/sys/class/rfkill`.
pub fn blocked(root: &std::path::Path, radio: Radio) -> bool {
    let kind = match radio {
        Radio::Wlan => "wlan",
        Radio::Bluetooth => "bluetooth",
    };
    let read = |p: std::path::PathBuf| std::fs::read_to_string(p).unwrap_or_default();
    std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .any(|d| read(d.join("type")).trim() == kind && read(d.join("soft")).trim() == "1")
}

/// `~/.local/state/gh0st/bluetooth-borrowed`: an app turned Bluetooth on
/// for itself and has not turned it off yet. A power off can't save that
/// off (systemd-rfkill conflicts with shutdown.target, and a flat battery
/// saves nothing), so the session undoes a mark left from an earlier boot.
/// The mark holds the boot's id, not a time: the clock can jump, or start
/// from an old time after a flat battery.
pub fn borrowed_path() -> Option<std::path::PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(std::path::PathBuf::from(home).join(".local/state/gh0st/bluetooth-borrowed"))
}

/// The kernel's id for this boot.
pub fn boot_id() -> Option<String> {
    let id = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?;
    Some(id.trim().to_string()).filter(|id| !id.is_empty())
}

/// Sets the mark at `path` for this boot, or clears it. Best effort:
/// without it, only a power off with the radio borrowed goes wrong.
pub fn mark_borrowed(path: &std::path::Path, on: bool) {
    if on {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, boot_id().unwrap_or_default());
    } else {
        let _ = std::fs::remove_file(path);
    }
}

/// Runs `block` if the mark at `path` comes from a boot other than `boot`,
/// and clears the mark once it worked. A mark from this boot stays: a
/// session restarted while an app holds the radio leaves it be.
pub fn undo_borrowed(path: &std::path::Path, boot: &str, block: impl FnOnce() -> bool) {
    let Ok(id) = std::fs::read_to_string(path) else {
        return;
    };
    if id.trim() != boot && block() {
        mark_borrowed(path, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mark_is_undone_only_from_an_earlier_boot() {
        let path = std::env::temp_dir()
            .join(format!("gh0st-borrowed-{}", std::process::id()))
            .join("bluetooth-borrowed");
        let undo = |block: bool| {
            let mut ran = false;
            undo_borrowed(&path, "this-boot", || {
                ran = true;
                block
            });
            (ran, path.exists())
        };
        assert_eq!(undo(true), (false, false), "no mark");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "this-boot\n").unwrap();
        assert_eq!(undo(true), (false, true), "set during this boot");
        std::fs::write(&path, "an-earlier-boot\n").unwrap();
        assert_eq!(undo(false), (true, true), "the block failed: try again");
        assert_eq!(undo(true), (true, false), "blocked, and the mark goes");
        mark_borrowed(&path, true);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            boot_id().unwrap_or_default(),
            "a mark holds the boot's id"
        );
        mark_borrowed(&path, false);
        assert!(!path.exists());
        std::fs::remove_dir(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn wlan_on_needs_both_switches_open_and_blocked_reads_soft() {
        let root = std::env::temp_dir().join(format!("gh0st-rfkill-{}", std::process::id()));
        let sw = |n: &str, kind: &str, soft: &str| {
            let d = root.join(n);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("type"), format!("{kind}\n")).unwrap();
            std::fs::write(d.join("soft"), format!("{soft}\n")).unwrap();
            std::fs::write(d.join("hard"), "0\n").unwrap();
        };
        sw("rfkill0", "bluetooth", "0");
        sw("rfkill1", "wlan", "1");
        assert!(!wlan_on(&root), "blocked");
        assert!(blocked(&root, Radio::Wlan));
        assert!(!blocked(&root, Radio::Bluetooth));
        sw("rfkill1", "wlan", "0");
        assert!(wlan_on(&root));
        assert!(!blocked(&root, Radio::Wlan));
        sw("rfkill0", "bluetooth", "1");
        assert!(blocked(&root, Radio::Bluetooth));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn the_event_changes_all_switches_of_one_type() {
        assert_eq!(event(Radio::Bluetooth, false), [0, 0, 0, 0, 2, 3, 0, 0]);
        assert_eq!(event(Radio::Wlan, true), [0, 0, 0, 0, 1, 3, 1, 0]);
    }
}
