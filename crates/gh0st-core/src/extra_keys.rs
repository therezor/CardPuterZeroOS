//! Virtual keyboards (`uinput`, e.g. `gamepad-mapper-kbd`), followed hot-plug
//! by the shell and merged with the built-in keyboard's events. The shell's own
//! per-app keyboards (`gh0st ...`) are skipped so nothing loops back.

use crate::evdev::Device;
use crate::input_dir::{Change, INPUT_DIR, InputDir};
use crate::keys::code;
use std::os::fd::RawFd;
use std::path::{Path, PathBuf};

pub struct ExtraKeys {
    keyboard: Option<PathBuf>,
    devs: Vec<Device>,
    watch: Option<InputDir>,
}

fn is_allowed_virtual_keyboard(path: &Path, dev: &Device) -> bool {
    let Some(ev) = path.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    let sys = Path::new("/sys/class/input").join(ev);
    let Ok(real_sys) = std::fs::canonicalize(&sys) else {
        return false;
    };
    if !real_sys.starts_with("/sys/devices/virtual/input/") {
        return false;
    }
    let name = std::fs::read_to_string(sys.join("device/name"))
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    if name.starts_with("gh0st ") {
        return false;
    }
    dev.has_keys(&[code::A])
}

impl ExtraKeys {
    pub fn new(keyboard: Option<&Path>) -> ExtraKeys {
        ExtraKeys {
            keyboard: keyboard.and_then(|k| std::fs::canonicalize(k).ok()),
            devs: Vec::new(),
            watch: None,
        }
    }

    pub fn open(&mut self) {
        let (watch, paths) = InputDir::open(Path::new(INPUT_DIR));
        self.watch = Some(watch);
        for p in paths {
            self.add(&p);
        }
    }

    fn add(&mut self, path: &Path) {
        if self.devs.iter().any(|d| d.path == path) {
            return;
        }
        let real = std::fs::canonicalize(path).ok();
        if real.is_some() && real == self.keyboard {
            return;
        }
        if let Ok(dev) = Device::open(path)
            && is_allowed_virtual_keyboard(path, &dev)
        {
            self.devs.push(dev);
        }
    }

    pub fn fds(&self, out: &mut Vec<RawFd>) {
        out.extend(self.devs.iter().map(Device::fd));
        out.extend(self.watch.as_ref().and_then(InputDir::fd));
    }

    pub fn ready(&mut self, fd: RawFd, revents: i16, out: &mut Vec<(u16, i32)>) {
        if self.watch.as_ref().and_then(InputDir::fd) == Some(fd) {
            let mut changes = Vec::new();
            if let Some(w) = self.watch.as_mut() {
                w.read(&mut changes);
            }
            for c in changes {
                match c {
                    Change::Removed(path) => self.devs.retain(|d| d.path != path),
                    Change::Added(path) => self.add(&path),
                }
            }
            return;
        }
        let Some(i) = self.devs.iter().position(|d| d.fd() == fd) else {
            return;
        };
        let alive = self.devs[i].read_keys_alive(out);
        let hung = revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0;
        if !alive || hung {
            self.devs.remove(i);
        }
    }
}
