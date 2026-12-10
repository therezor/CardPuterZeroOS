//! A headset's volume and playback buttons, read raw. Its consumer-control
//! node is another evdev device, not the keyboard: the shell follows it
//! coming and going and never grabs it.

use crate::evdev::Device;
use crate::input_dir::{Change, INPUT_DIR, InputDir};
use crate::keys::code;
use std::os::fd::RawFd;
use std::path::{Path, PathBuf};

/// The keys the shell acts on: mute, volume and the transport keys.
pub const CODES: &[u16] = &[
    code::MUTE,
    code::VOLUMEDOWN,
    code::VOLUMEUP,
    code::NEXTSONG,
    code::PLAYPAUSE,
    code::PREVIOUSSONG,
    code::STOPCD,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Key {
        /// Which device, while it stays open.
        device: u32,
        code: u16,
        value: i32,
        /// The device has play or pause and no next, previous or stop: one
        /// button, which the shell times.
        one_button: bool,
    },
    /// The device went: a press on it never comes up.
    Gone(u32),
}

struct Open {
    id: u32,
    dev: Device,
    one_button: bool,
}

pub struct MediaKeys {
    /// The keyboard's node, never opened here.
    keyboard: Option<PathBuf>,
    devs: Vec<Open>,
    watch: Option<InputDir>,
    next_id: u32,
}

impl MediaKeys {
    pub fn new(keyboard: Option<&Path>) -> MediaKeys {
        MediaKeys {
            keyboard: keyboard.and_then(|k| std::fs::canonicalize(k).ok()),
            devs: Vec::new(),
            watch: None,
            next_id: 0,
        }
    }

    /// Opens every consumer device there is now, and the watch for more.
    pub fn open(&mut self) {
        let (watch, paths) = InputDir::open(Path::new(INPUT_DIR));
        self.watch = Some(watch);
        for p in paths {
            self.add(&p);
        }
    }

    fn add(&mut self, path: &Path) {
        if self.devs.iter().any(|d| d.dev.path == path) {
            return;
        }
        let real = std::fs::canonicalize(path).ok();
        if real.is_some() && real == self.keyboard {
            return;
        }
        // Not ours to read yet (udev sets its group a moment later), or not
        // a consumer device: the watch tries again on the group change.
        if let Ok(dev) = Device::open(path)
            // A keyboard has letters, and so do the shell's own app
            // keyboards: reading one would echo what the shell types.
            && !dev.has_keys(&[code::A])
            && dev.has_keys(CODES)
        {
            let one_button = dev.has_keys(&[code::PLAYPAUSE])
                && !dev.has_keys(&[code::NEXTSONG, code::PREVIOUSSONG, code::STOPCD]);
            self.next_id = self.next_id.wrapping_add(1);
            self.devs.push(Open {
                id: self.next_id,
                dev,
                one_button,
            });
        }
    }

    fn remove(&mut self, i: usize, out: &mut Vec<Event>) {
        let o = self.devs.remove(i);
        out.push(Event::Gone(o.id));
    }

    /// The fds to poll: each device, then the watch.
    pub fn fds(&self, out: &mut Vec<RawFd>) {
        out.extend(self.devs.iter().map(|d| d.dev.fd()));
        out.extend(self.watch.as_ref().and_then(InputDir::fd));
    }

    /// `fd` polled with `revents`: read all it has, so poll doesn't wake for
    /// it again. What it sends goes to `out`.
    pub fn ready(&mut self, fd: RawFd, revents: i16, out: &mut Vec<Event>) {
        if self.watch.as_ref().and_then(InputDir::fd) == Some(fd) {
            self.read_watch(out);
            return;
        }
        let Some(i) = self.devs.iter().position(|d| d.dev.fd() == fd) else {
            return;
        };
        let mut keys = Vec::new();
        let alive = self.devs[i].dev.read_keys_alive(&mut keys);
        let (device, one_button) = (self.devs[i].id, self.devs[i].one_button);
        out.extend(
            keys.into_iter()
                .filter(|(c, _)| CODES.contains(c))
                .map(|(code, value)| Event::Key {
                    device,
                    code,
                    value,
                    one_button,
                }),
        );
        let hung = revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0;
        if !alive || hung {
            self.remove(i, out);
        }
    }

    fn read_watch(&mut self, out: &mut Vec<Event>) {
        let mut changes = Vec::new();
        if let Some(w) = self.watch.as_mut() {
            w.read(&mut changes);
        }
        for c in changes {
            match c {
                Change::Removed(path) => {
                    if let Some(i) = self.devs.iter().position(|d| d.dev.path == path) {
                        self.remove(i, out);
                    }
                }
                Change::Added(path) => self.add(&path),
            }
        }
    }

    /// How many devices are open: for tests and the log.
    pub fn count(&self) -> usize {
        self.devs.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_consumer_keys_are_taken() {
        assert!(CODES.contains(&code::PLAYPAUSE));
        assert!(CODES.contains(&code::VOLUMEUP));
        assert!(!CODES.contains(&code::A));
    }
}
