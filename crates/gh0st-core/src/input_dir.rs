//! `/dev/input` and the event nodes in it: those there now, then each made,
//! given to the input group or removed, by inotify. Each reader of one kind
//! of device (pointers, media keys) owns its own, so they open and close
//! apart.

use std::os::fd::{AsRawFd, RawFd};
use std::path::{Path, PathBuf};

pub const INPUT_DIR: &str = "/dev/input";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// Made, or given to the input group: try to open it.
    Added(PathBuf),
    Removed(PathBuf),
}

pub struct InputDir {
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    dir: PathBuf,
    watch: Option<std::fs::File>,
}

impl InputDir {
    /// Watches `dir` and lists its event nodes now, sorted. The watch comes
    /// first: a node made during the scan is still seen.
    pub fn open(dir: &Path) -> (InputDir, Vec<PathBuf>) {
        let watch = watch_dir(dir);
        let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| is_event(p))
            .collect();
        paths.sort();
        let d = InputDir {
            dir: dir.to_path_buf(),
            watch,
        };
        (d, paths)
    }

    /// The watch's fd, to poll. None where inotify is missing.
    pub fn fd(&self) -> Option<RawFd> {
        self.watch.as_ref().map(|w| w.as_raw_fd())
    }

    /// Reads all the watch has, so poll doesn't wake for it again.
    #[cfg(target_os = "linux")]
    pub fn read(&mut self, out: &mut Vec<Change>) {
        use std::io::Read;
        use std::os::unix::ffi::OsStrExt;
        let mut buf = [0u8; 4096];
        let head = std::mem::size_of::<libc::inotify_event>();
        loop {
            let Some(w) = self.watch.as_mut() else {
                return;
            };
            let n = match w.read(&mut buf) {
                Ok(n) if n > 0 => n,
                _ => return,
            };
            let mut at = 0;
            while at + head <= n {
                // SAFETY: the kernel writes whole inotify_event headers; read
                // unaligned from the byte buffer.
                let ev: libc::inotify_event =
                    unsafe { std::ptr::read_unaligned(buf[at..].as_ptr().cast()) };
                let name_end = (at + head + ev.len as usize).min(n);
                let raw = &buf[at + head..name_end];
                let name = &raw[..raw.iter().position(|&b| b == 0).unwrap_or(raw.len())];
                at = name_end;
                let path = self.dir.join(std::ffi::OsStr::from_bytes(name));
                if !is_event(&path) {
                    continue;
                }
                out.push(if ev.mask & libc::IN_DELETE != 0 {
                    Change::Removed(path)
                } else {
                    Change::Added(path)
                });
            }
        }
    }

    #[cfg(not(target_os = "linux"))]
    pub fn read(&mut self, _: &mut Vec<Change>) {}
}

fn is_event(p: &Path) -> bool {
    p.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with("event"))
}

/// inotify on `dir`: nodes made, removed, or given to the input group.
#[cfg(target_os = "linux")]
fn watch_dir(dir: &Path) -> Option<std::fs::File> {
    use std::os::fd::FromRawFd;
    use std::os::unix::ffi::OsStrExt;
    let mut c = dir.as_os_str().as_bytes().to_vec();
    c.push(0);
    // SAFETY: inotify calls with a NUL-terminated path built here; the fd
    // is ours once made.
    unsafe {
        let fd = libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC);
        if fd < 0 {
            return None;
        }
        let file = std::fs::File::from_raw_fd(fd);
        let mask = libc::IN_CREATE | libc::IN_DELETE | libc::IN_ATTRIB;
        (libc::inotify_add_watch(fd, c.as_ptr() as *const libc::c_char, mask) >= 0).then_some(file)
    }
}

#[cfg(not(target_os = "linux"))]
fn watch_dir(_: &Path) -> Option<std::fs::File> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("gh0st-input-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn the_scan_lists_event_nodes_only_in_order() {
        let d = scratch("scan");
        for n in ["event3", "mice", "event1", "js0"] {
            std::fs::write(d.join(n), b"").unwrap();
        }
        let (_, paths) = InputDir::open(&d);
        assert_eq!(paths, vec![d.join("event1"), d.join("event3")]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_watch_sees_nodes_come_change_and_go() {
        let d = scratch("watch");
        let (mut w, paths) = InputDir::open(&d);
        assert!(paths.is_empty());
        std::fs::write(d.join("event5"), b"").unwrap();
        std::fs::write(d.join("mouse0"), b"").unwrap();
        let mut out = Vec::new();
        w.read(&mut out);
        // Made, then written: the write is no attribute change, but a
        // second Added would be harmless.
        assert_eq!(out.first(), Some(&Change::Added(d.join("event5"))));
        assert!(out.iter().all(|c| *c == Change::Added(d.join("event5"))));
        out.clear();
        let f = std::fs::File::open(d.join("event5")).unwrap();
        let mut p = f.metadata().unwrap().permissions();
        use std::os::unix::fs::PermissionsExt;
        p.set_mode(0o660);
        std::fs::set_permissions(d.join("event5"), p).unwrap();
        w.read(&mut out);
        assert_eq!(out, vec![Change::Added(d.join("event5"))], "IN_ATTRIB");
        out.clear();
        std::fs::remove_file(d.join("event5")).unwrap();
        w.read(&mut out);
        assert!(out.contains(&Change::Removed(d.join("event5"))));
        let _ = std::fs::remove_dir_all(&d);
    }
}
