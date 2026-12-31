//! Mice, touchscreens and tablets, read raw, as the keyboard is. The shell
//! reads them, never with a grab, and forwards what lands on an app over
//! the link: apps open none.
//!
//! [`Tracker`] turns their events into a position on the screen and
//! presses, with no I/O, so a host tests it. [`Pointers`] finds the
//! devices, follows them coming and going with inotify, and feeds it.
//! Multitouch touchpads are left out: they need gestures to be of use.

use crate::input_dir::{Change, INPUT_DIR, InputDir};
use std::io;
use std::os::fd::{AsRawFd, RawFd};
use std::path::{Path, PathBuf};

/// What a pointer did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// It moved. Motion between two presses comes as one.
    Move,
    /// The left button, or a touch, went down.
    Press,
    Release,
    /// The wheel turned: positive is down, a notch a step.
    Wheel(i32),
    /// The press ended with no release: the device went, or lost the
    /// events that said. Nothing is clicked.
    Cancel,
    /// The right button went down: the menu, on what is under it.
    /// A one-shot to an app: it is no press.
    Menu,
    /// That button came up, or its device went. The shell's alone, as
    /// `BackUp`: a button held over a stock app is its close.
    MenuUp,
    /// The middle button, or a side button for back, went down: Esc.
    Back,
    /// That button came up, or its device went. The shell's alone, to
    /// time a hold: an app hears only `Back`.
    BackUp,
}

/// A pointer event at a spot on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Event {
    pub kind: Kind,
    pub x: i32,
    pub y: i32,
    /// The device wants a cursor drawn: a mouse or a tablet. A touchscreen
    /// does not, since the finger is where it acts.
    pub cursor: bool,
}

const EV_SYN: u16 = 0;
const EV_KEY: u16 = 1;
const EV_REL: u16 = 2;
const EV_ABS: u16 = 3;
const SYN_REPORT: u16 = 0;
const SYN_DROPPED: u16 = 3;
const REL_X: u16 = 0;
const REL_Y: u16 = 1;
const REL_WHEEL: u16 = 8;
const REL_WHEEL_HI_RES: u16 = 11;
const ABS_X: u16 = 0;
const ABS_Y: u16 = 1;
const ABS_MT_POSITION_X: u16 = 0x35;
const BTN_LEFT: u16 = 0x110;
const BTN_RIGHT: u16 = 0x111;
const BTN_MIDDLE: u16 = 0x112;
/// The thumb button most mice with two side buttons use for back.
const BTN_SIDE: u16 = 0x113;
const BTN_BACK: u16 = 0x116;
const BTN_TOOL_FINGER: u16 = 0x145;
const BTN_TOUCH: u16 = 0x14a;
const INPUT_PROP_DIRECT: u16 = 1;
/// A hi-res wheel's units in one notch.
const HI_RES_NOTCH: i32 = 120;
/// Mouse counts to a pixel. The panel is 320 wide: an inch of an 800 dpi
/// mouse crosses most of it.
pub const REL_DIV: i32 = 3;

/// Bitmap sizes, in bytes, for `EV_MAX`, `KEY_MAX`, `REL_MAX`, `ABS_MAX`
/// and `INPUT_PROP_MAX`.
const EV_BYTES: usize = 4;
const KEY_BYTES: usize = 96;
const REL_BYTES: usize = 2;
const ABS_BYTES: usize = 8;
const PROP_BYTES: usize = 4;

/// What a device says it has, from `EVIOCGBIT` and `EVIOCGPROP`.
#[derive(Clone, Default)]
pub struct Bits {
    pub ev: [u8; EV_BYTES],
    pub key: Vec<u8>,
    pub rel: [u8; REL_BYTES],
    pub abs: [u8; ABS_BYTES],
    pub prop: [u8; PROP_BYTES],
}

fn has(bits: &[u8], n: u16) -> bool {
    bits.get(n as usize / 8)
        .is_some_and(|b| b & (1 << (n % 8)) != 0)
}

impl Bits {
    /// Sets bit `n` of `bits`: for tests.
    pub fn set(bits: &mut [u8], n: u16) {
        if let Some(b) = bits.get_mut(n as usize / 8) {
            *b |= 1 << (n % 8);
        }
    }

    fn key(&self, n: u16) -> bool {
        has(&self.key, n)
    }
}

/// What kind of pointer a device is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// Relative motion and a left button.
    Mouse,
    /// A position: a touchscreen (`direct`, on the screen itself) or a
    /// tablet, or a virtual machine's absolute mouse.
    Absolute { direct: bool },
}

/// The pointer a device is, or None. A keyboard has no axes. A joystick has
/// axes but no left button or touch. A touchpad reports fingers and is not
/// on the screen: it is left out.
pub fn classify(b: &Bits) -> Option<Class> {
    let button = b.key(BTN_LEFT);
    if has(&b.ev, EV_REL) && has(&b.rel, REL_X) && has(&b.rel, REL_Y) && button {
        return Some(Class::Mouse);
    }
    if !(has(&b.ev, EV_ABS) && has(&b.abs, ABS_X) && has(&b.abs, ABS_Y)) {
        return None;
    }
    if !(button || b.key(BTN_TOUCH)) {
        return None;
    }
    let direct = has(&b.prop, INPUT_PROP_DIRECT);
    let touchpad = !direct && (has(&b.abs, ABS_MT_POSITION_X) || b.key(BTN_TOOL_FINGER));
    (!touchpad).then_some(Class::Absolute { direct })
}

/// An absolute axis's range, from `EVIOCGABS`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Range {
    pub min: i32,
    pub max: i32,
}

impl Range {
    /// `v` on this axis as a pixel on a screen `size` across.
    fn scale(self, v: i32, size: i32) -> i32 {
        let span = self.max as i64 - self.min as i64;
        if span <= 0 {
            return 0;
        }
        let p = (v as i64 - self.min as i64) * (size as i64 - 1) / span;
        p.clamp(0, size as i64 - 1) as i32
    }
}

/// One device's state: what it is and what its current report holds.
#[derive(Clone, Debug)]
pub struct Device {
    class: Class,
    x: Range,
    y: Range,
    /// It has a notched wheel: a hi-res one's events are its copies.
    wheel: bool,
    down: bool,
    /// Events lost: skip to the next report.
    dropping: bool,
    dx: i32,
    dy: i32,
    ax: Option<i32>,
    ay: Option<i32>,
    button: Option<bool>,
    /// The right button went down in this report, or came up.
    menu: bool,
    menu_up: bool,
    /// It is down.
    menu_down: bool,
    /// The middle or a back button went down in this report, or came up.
    back: bool,
    back_up: bool,
    /// It is down.
    back_down: bool,
    notches: i32,
    hi_res: i32,
}

impl Device {
    pub fn new(class: Class, x: Range, y: Range, wheel: bool) -> Device {
        Device {
            class,
            x,
            y,
            wheel,
            down: false,
            dropping: false,
            dx: 0,
            dy: 0,
            ax: None,
            ay: None,
            button: None,
            menu: false,
            menu_up: false,
            menu_down: false,
            back: false,
            back_up: false,
            back_down: false,
            notches: 0,
            hi_res: 0,
        }
    }

    fn cursor(&self) -> bool {
        !matches!(self.class, Class::Absolute { direct: true })
    }

    fn clear(&mut self) {
        self.dx = 0;
        self.dy = 0;
        self.ax = None;
        self.ay = None;
        self.button = None;
        self.menu = false;
        self.menu_up = false;
        self.back = false;
        self.back_up = false;
        self.notches = 0;
    }
}

/// The buttons a device holds down, as the kernel tracks them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Buttons {
    /// The left button, or a touch.
    pub left: bool,
    /// The right button.
    pub menu: bool,
    /// The middle or a back button.
    pub back: bool,
}

impl Device {
    /// A button is down: after lost events, its release may be lost too.
    pub fn holds(&self) -> bool {
        self.down || self.menu_down || self.back_down
    }
}

/// Where the pointer is on the screen, shared by every device, and what
/// they did. Pure: [`feed`](Tracker::feed) takes event records.
pub struct Tracker {
    w: i32,
    h: i32,
    /// In mouse counts: a pixel is [`REL_DIV`] of them, so slow motion
    /// adds up.
    x: i32,
    y: i32,
    /// Devices with the button down: one press for all of them.
    held: u32,
}

impl Tracker {
    /// For a screen `w` by `h`, the pointer in its middle.
    pub fn new(w: i32, h: i32) -> Tracker {
        let (w, h) = (w.max(1), h.max(1));
        Tracker {
            w,
            h,
            x: w / 2 * REL_DIV,
            y: h / 2 * REL_DIV,
            held: 0,
        }
    }

    /// Where it is, in pixels.
    pub fn at(&self) -> (i32, i32) {
        (self.x / REL_DIV, self.y / REL_DIV)
    }

    /// Something else moved the pointer: the devices go on from here.
    pub fn put(&mut self, x: i32, y: i32) {
        self.x = x.clamp(0, self.w - 1) * REL_DIV;
        self.y = y.clamp(0, self.h - 1) * REL_DIV;
    }

    /// One event record of `dev`. A report's end (`SYN_REPORT`) adds what
    /// it did to `out`: motion first, so a touch presses where it lands.
    pub fn feed(
        &mut self,
        dev: &mut Device,
        kind: u16,
        code: u16,
        value: i32,
        out: &mut Vec<Event>,
    ) {
        if kind == EV_SYN {
            match code {
                SYN_REPORT if dev.dropping => {
                    dev.dropping = false;
                    dev.clear();
                }
                SYN_REPORT => self.commit(dev, out),
                SYN_DROPPED => dev.dropping = true,
                _ => {}
            }
            return;
        }
        if dev.dropping {
            return;
        }
        match (kind, code) {
            (EV_REL, REL_X) => dev.dx += value,
            (EV_REL, REL_Y) => dev.dy += value,
            (EV_REL, REL_WHEEL) => dev.notches += value,
            (EV_REL, REL_WHEEL_HI_RES) if !dev.wheel => {
                dev.hi_res += value;
                let n = dev.hi_res / HI_RES_NOTCH;
                dev.hi_res -= n * HI_RES_NOTCH;
                dev.notches += n;
            }
            (EV_ABS, ABS_X) => dev.ax = Some(value),
            (EV_ABS, ABS_Y) => dev.ay = Some(value),
            (EV_KEY, BTN_LEFT | BTN_TOUCH) => dev.button = Some(value != 0),
            // Down is what they do: up only ends a hold.
            (EV_KEY, BTN_RIGHT) if value == 1 => dev.menu = true,
            (EV_KEY, BTN_RIGHT) if value == 0 => dev.menu_up = true,
            (EV_KEY, BTN_MIDDLE | BTN_SIDE | BTN_BACK) if value == 1 => dev.back = true,
            (EV_KEY, BTN_MIDDLE | BTN_SIDE | BTN_BACK) if value == 0 => dev.back_up = true,
            _ => {}
        }
    }

    /// The device has gone, or lost events: a button it held lets go
    /// with a cancel, not a release, so nothing is clicked. The press holds
    /// while another device holds its button.
    pub fn lost(&mut self, dev: &mut Device, out: &mut Vec<Event>) {
        dev.clear();
        self.let_go(dev, Buttons::default(), out);
    }

    /// Events were lost, and the kernel says `now` is what the device
    /// holds: a button whose release went with them lets go, as in
    /// [`lost`](Tracker::lost). One the kernel still holds stays down.
    pub fn resync(&mut self, dev: &mut Device, now: Buttons, out: &mut Vec<Event>) {
        self.let_go(dev, now, out);
    }

    fn let_go(&mut self, dev: &mut Device, still: Buttons, out: &mut Vec<Event>) {
        let (x, y) = self.at();
        let cursor = dev.cursor();
        let ev = |kind| Event { kind, x, y, cursor };
        if !still.back && std::mem::take(&mut dev.back_down) {
            out.push(ev(Kind::BackUp));
        }
        if !still.menu && std::mem::take(&mut dev.menu_down) {
            out.push(ev(Kind::MenuUp));
        }
        if still.left || !std::mem::take(&mut dev.down) {
            return;
        }
        self.held = self.held.saturating_sub(1);
        if self.held == 0 {
            out.push(ev(Kind::Cancel));
        }
    }

    fn commit(&mut self, dev: &mut Device, out: &mut Vec<Event>) {
        let cursor = dev.cursor();
        let before = self.at();
        let max_x = self.w * REL_DIV - 1;
        let max_y = self.h * REL_DIV - 1;
        self.x = (self.x + dev.dx).clamp(0, max_x);
        self.y = (self.y + dev.dy).clamp(0, max_y);
        if let Some(v) = dev.ax {
            self.x = dev.x.scale(v, self.w) * REL_DIV;
        }
        if let Some(v) = dev.ay {
            self.y = dev.y.scale(v, self.h) * REL_DIV;
        }
        let (x, y) = self.at();
        let ev = |kind| Event { kind, x, y, cursor };
        if (x, y) != before {
            match out.last_mut() {
                Some(e) if e.kind == Kind::Move => *e = ev(Kind::Move),
                _ => out.push(ev(Kind::Move)),
            }
        }
        if let Some(b) = dev.button.filter(|&b| b != dev.down) {
            dev.down = b;
            if b {
                self.held += 1;
                if self.held == 1 {
                    out.push(ev(Kind::Press));
                }
            } else {
                self.held = self.held.saturating_sub(1);
                if self.held == 0 {
                    out.push(ev(Kind::Release));
                }
            }
        }
        if dev.menu {
            dev.menu_down = true;
            out.push(ev(Kind::Menu));
        }
        if dev.menu_up && std::mem::take(&mut dev.menu_down) {
            out.push(ev(Kind::MenuUp));
        }
        if dev.back {
            dev.back_down = true;
            out.push(ev(Kind::Back));
        }
        if dev.back_up && std::mem::take(&mut dev.back_down) {
            out.push(ev(Kind::BackUp));
        }
        // Up, away from the user, is positive on the wire.
        if dev.notches != 0 {
            let n = -dev.notches;
            match out.last_mut() {
                Some(e) if matches!(e.kind, Kind::Wheel(_)) && (e.x, e.y) == (x, y) => {
                    if let Kind::Wheel(m) = e.kind {
                        e.kind = Kind::Wheel(m + n);
                    }
                }
                _ => out.push(ev(Kind::Wheel(n))),
            }
        }
        dev.clear();
    }
}

/// `struct input_event` on 64-bit Linux.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct InputEvent {
    sec: i64,
    usec: i64,
    kind: u16,
    code: u16,
    value: i32,
}

/// `_IOC(_IOC_READ, 'E', nr, len)`.
const fn ioc_read(nr: u32, len: usize) -> libc::c_ulong {
    (0x8000_0000u32 | ((len as u32) << 16) | (0x45 << 8) | nr) as libc::c_ulong
}

/// `EVIOCGBIT(ev, len)`.
const fn eviocgbit(ev: u16, len: usize) -> libc::c_ulong {
    ioc_read(0x20 + ev as u32, len)
}

/// `EVIOCGABS(abs)`: a `struct input_absinfo`, six s32s.
const fn eviocgabs(abs: u16) -> libc::c_ulong {
    ioc_read(0x40 + abs as u32, 24)
}

const EVIOCGPROP: libc::c_ulong = ioc_read(0x09, PROP_BYTES);
/// `EVIOCGKEY(len)`: the keys and buttons down now.
const EVIOCGKEY: libc::c_ulong = ioc_read(0x18, KEY_BYTES);

/// Reads a bitmap; false if the device can't say.
fn ioctl_into(fd: RawFd, req: libc::c_ulong, buf: &mut [u8]) -> bool {
    // SAFETY: each request writes at most the length encoded in it, which
    // is `buf`'s.
    unsafe { libc::ioctl(fd, req as _, buf.as_mut_ptr()) >= 0 }
}

fn bits_of(fd: RawFd) -> Option<Bits> {
    let mut b = Bits {
        key: vec![0; KEY_BYTES],
        ..Bits::default()
    };
    if !ioctl_into(fd, eviocgbit(0, EV_BYTES), &mut b.ev) {
        return None;
    }
    ioctl_into(fd, eviocgbit(EV_KEY, KEY_BYTES), &mut b.key);
    ioctl_into(fd, eviocgbit(EV_REL, REL_BYTES), &mut b.rel);
    ioctl_into(fd, eviocgbit(EV_ABS, ABS_BYTES), &mut b.abs);
    // Older kernels have no properties: nothing is direct then.
    ioctl_into(fd, EVIOCGPROP, &mut b.prop);
    Some(b)
}

fn range_of(fd: RawFd, abs: u16) -> Range {
    let mut info = [0i32; 6];
    // SAFETY: EVIOCGABS writes one input_absinfo, 24 bytes, into `info`.
    let ok = unsafe { libc::ioctl(fd, eviocgabs(abs) as _, info.as_mut_ptr()) } >= 0;
    if ok {
        Range {
            min: info[1],
            max: info[2],
        }
    } else {
        Range::default()
    }
}

/// An open pointer device.
struct Open {
    file: std::fs::File,
    path: PathBuf,
    dev: Device,
}

impl Open {
    /// The device at `path`, if it is a pointer.
    fn at(path: &Path) -> io::Result<Option<Open>> {
        use std::os::unix::fs::OpenOptionsExt;
        let file = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
            .open(path)?;
        let fd = file.as_raw_fd();
        let Some(bits) = bits_of(fd) else {
            return Ok(None);
        };
        let Some(class) = classify(&bits) else {
            return Ok(None);
        };
        let (x, y) = match class {
            Class::Mouse => (Range::default(), Range::default()),
            Class::Absolute { .. } => (range_of(fd, ABS_X), range_of(fd, ABS_Y)),
        };
        let wheel = has(&bits.ev, EV_REL) && has(&bits.rel, REL_WHEEL);
        Ok(Some(Open {
            file,
            path: path.to_path_buf(),
            dev: Device::new(class, x, y, wheel),
        }))
    }

    fn fd(&self) -> RawFd {
        self.file.as_raw_fd()
    }

    /// The buttons down now, as the kernel tracks them.
    fn buttons_down(&self) -> Option<Buttons> {
        let mut bits = [0u8; KEY_BYTES];
        ioctl_into(self.fd(), EVIOCGKEY, &mut bits).then(|| Buttons {
            left: has(&bits, BTN_LEFT) || has(&bits, BTN_TOUCH),
            menu: has(&bits, BTN_RIGHT),
            back: has(&bits, BTN_MIDDLE) || has(&bits, BTN_SIDE) || has(&bits, BTN_BACK),
        })
    }
}

/// Every pointer in `/dev/input`, and the watch that finds new ones.
pub struct Pointers {
    /// The keyboard's node, never taken as a pointer.
    keyboard: Option<PathBuf>,
    devs: Vec<Open>,
    /// `/dev/input`'s watch, while open.
    watch: Option<InputDir>,
    pub tracker: Tracker,
}

impl Pointers {
    pub fn new(keyboard: Option<&Path>, w: i32, h: i32) -> Pointers {
        Pointers {
            keyboard: keyboard.and_then(|k| std::fs::canonicalize(k).ok()),
            devs: Vec::new(),
            watch: None,
            tracker: Tracker::new(w, h),
        }
    }

    /// Opens every pointer there is now, and the watch for more.
    pub fn open(&mut self) {
        let (watch, paths) = InputDir::open(Path::new(INPUT_DIR));
        self.watch = Some(watch);
        for p in paths {
            self.add(&p);
        }
    }

    /// The pointer was put somewhere else: a mouse moves on from there.
    pub fn put(&mut self, x: i32, y: i32) {
        self.tracker.put(x, y);
    }

    /// Closes every device and the watch. A button held comes up.
    pub fn close(&mut self, out: &mut Vec<Event>) {
        for mut o in std::mem::take(&mut self.devs) {
            self.tracker.lost(&mut o.dev, out);
        }
        self.watch = None;
    }

    fn add(&mut self, path: &Path) {
        if self.devs.iter().any(|d| d.path == path) {
            return;
        }
        let real = std::fs::canonicalize(path).ok();
        if real.is_some() && real == self.keyboard {
            return;
        }
        // Not ours to read yet (udev sets its group a moment later), or not
        // a pointer: the watch's IN_ATTRIB tries again.
        if let Ok(Some(o)) = Open::at(path) {
            self.devs.push(o);
        }
    }

    fn remove(&mut self, i: usize, out: &mut Vec<Event>) {
        let mut o = self.devs.remove(i);
        self.tracker.lost(&mut o.dev, out);
    }

    /// The fds to poll: each device, then the watch. Handled in this
    /// order, a node gone and a new one made in the same wake can't swap
    /// fds under the caller.
    pub fn fds(&self, out: &mut Vec<RawFd>) {
        out.extend(self.devs.iter().map(Open::fd));
        out.extend(self.watch.as_ref().and_then(InputDir::fd));
    }

    /// `fd` polled with `revents`: read all it has, so poll doesn't wake
    /// for it again, and add what the pointers did to `out`.
    pub fn ready(&mut self, fd: RawFd, revents: i16, out: &mut Vec<Event>) {
        if self.watch.as_ref().and_then(InputDir::fd) == Some(fd) {
            self.read_watch(out);
            return;
        }
        let Some(i) = self.devs.iter().position(|d| d.fd() == fd) else {
            return;
        };
        let mut buf = [InputEvent::default(); 64];
        let size = std::mem::size_of_val(&buf);
        let gone = loop {
            // SAFETY: reading whole input_event structs into a local array.
            let n = unsafe { libc::read(fd, buf.as_mut_ptr() as *mut libc::c_void, size) };
            if n < 0 {
                let e = io::Error::last_os_error();
                break e.raw_os_error() != Some(libc::EAGAIN);
            }
            if n == 0 {
                break true;
            }
            let count = n as usize / std::mem::size_of::<InputEvent>();
            let o = &mut self.devs[i];
            for e in &buf[..count] {
                let dropped = e.kind == EV_SYN && e.code == SYN_REPORT && o.dev.dropping;
                self.tracker.feed(&mut o.dev, e.kind, e.code, e.value, out);
                // Releases may be lost with the rest: ask the kernel.
                if dropped
                    && o.dev.holds()
                    && let Some(now) = o.buttons_down()
                {
                    self.tracker.resync(&mut o.dev, now, out);
                }
            }
            if (n as usize) < size {
                break false;
            }
        };
        let hung = revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0;
        if gone || hung {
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
                    if let Some(i) = self.devs.iter().position(|d| d.path == path) {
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

    fn bits(ev: &[u16], key: &[u16], rel: &[u16], abs: &[u16], prop: &[u16]) -> Bits {
        let mut b = Bits {
            key: vec![0; KEY_BYTES],
            ..Bits::default()
        };
        ev.iter().for_each(|&n| Bits::set(&mut b.ev, n));
        key.iter().for_each(|&n| Bits::set(&mut b.key, n));
        rel.iter().for_each(|&n| Bits::set(&mut b.rel, n));
        abs.iter().for_each(|&n| Bits::set(&mut b.abs, n));
        prop.iter().for_each(|&n| Bits::set(&mut b.prop, n));
        b
    }

    #[test]
    fn devices_are_told_apart_by_what_they_report() {
        let mouse = bits(
            &[EV_KEY, EV_REL],
            &[BTN_LEFT, 0x111],
            &[REL_X, REL_Y, REL_WHEEL],
            &[],
            &[],
        );
        assert_eq!(classify(&mouse), Some(Class::Mouse));
        let touch = bits(
            &[EV_KEY, EV_ABS],
            &[BTN_TOUCH],
            &[],
            &[ABS_X, ABS_Y, ABS_MT_POSITION_X],
            &[INPUT_PROP_DIRECT],
        );
        assert_eq!(classify(&touch), Some(Class::Absolute { direct: true }));
        // QEMU's tablet: absolute, with a mouse's buttons.
        let tablet = bits(
            &[EV_KEY, EV_REL, EV_ABS],
            &[BTN_LEFT],
            &[REL_WHEEL],
            &[ABS_X, ABS_Y],
            &[],
        );
        assert_eq!(classify(&tablet), Some(Class::Absolute { direct: false }));
        let touchpad = bits(
            &[EV_KEY, EV_ABS],
            &[BTN_LEFT, BTN_TOUCH, BTN_TOOL_FINGER],
            &[],
            &[ABS_X, ABS_Y, ABS_MT_POSITION_X],
            &[0],
        );
        assert_eq!(classify(&touchpad), None, "touchpads need gestures");
        // The TCA8418, and gh0st-vfb's keyboard: keys alone.
        let keyboard = bits(&[EV_KEY], &[1, 30, 102], &[], &[], &[]);
        assert_eq!(classify(&keyboard), None);
        let joystick = bits(&[EV_KEY, EV_ABS], &[0x120], &[], &[ABS_X, ABS_Y], &[]);
        assert_eq!(classify(&joystick), None);
        let no_button = bits(&[EV_REL], &[], &[REL_X, REL_Y], &[], &[]);
        assert_eq!(classify(&no_button), None);
    }

    fn run(t: &mut Tracker, d: &mut Device, evs: &[(u16, u16, i32)]) -> Vec<Event> {
        let mut out = Vec::new();
        for &(k, c, v) in evs {
            t.feed(d, k, c, v, &mut out);
        }
        out
    }

    const SYN: (u16, u16, i32) = (EV_SYN, SYN_REPORT, 0);

    fn mouse() -> Device {
        Device::new(Class::Mouse, Range::default(), Range::default(), true)
    }

    #[test]
    fn motion_adds_up_clamps_and_comes_once_a_wake() {
        let mut t = Tracker::new(320, 170);
        assert_eq!(t.at(), (160, 85));
        let mut d = mouse();
        let out = run(
            &mut t,
            &mut d,
            &[
                (EV_REL, REL_X, 30),
                SYN,
                (EV_REL, REL_X, 30),
                (EV_REL, REL_Y, -3),
                SYN,
            ],
        );
        assert_eq!(
            out,
            [Event {
                kind: Kind::Move,
                x: 180,
                y: 84,
                cursor: true
            }]
        );
        // A count under a pixel is kept.
        let out = run(&mut t, &mut d, &[(EV_REL, REL_X, 1), SYN]);
        assert!(out.is_empty());
        let out = run(&mut t, &mut d, &[(EV_REL, REL_X, 2), SYN]);
        assert_eq!(out[0].x, 181);
        // Put elsewhere, it goes on from there.
        t.put(40, 50);
        let out = run(&mut t, &mut d, &[(EV_REL, REL_X, 30), SYN]);
        assert_eq!((out[0].x, out[0].y), (50, 50));
        t.put(181, 84);
        run(
            &mut t,
            &mut d,
            &[(EV_REL, REL_X, -99999), (EV_REL, REL_Y, 99999), SYN],
        );
        assert_eq!(t.at(), (0, 169));
    }

    #[test]
    fn a_press_comes_where_its_report_left_the_pointer() {
        let mut t = Tracker::new(320, 170);
        let mut d = mouse();
        let out = run(
            &mut t,
            &mut d,
            &[
                (EV_REL, REL_X, 30),
                SYN,
                (EV_KEY, BTN_LEFT, 1),
                SYN,
                (EV_REL, REL_X, 3),
                SYN,
                (EV_REL, REL_X, 3),
                SYN,
                (EV_KEY, BTN_LEFT, 0),
                SYN,
            ],
        );
        let kinds: Vec<(Kind, i32)> = out.iter().map(|e| (e.kind, e.x)).collect();
        assert_eq!(
            kinds,
            [
                (Kind::Move, 170),
                (Kind::Press, 170),
                (Kind::Move, 172),
                (Kind::Release, 172)
            ]
        );
    }

    #[test]
    fn the_other_buttons_are_the_menu_and_back_on_the_way_down() {
        let mut t = Tracker::new(320, 170);
        let mut d = mouse();
        let kinds = |out: Vec<Event>| out.iter().map(|e| e.kind).collect::<Vec<_>>();
        let out = run(&mut t, &mut d, &[(EV_KEY, BTN_RIGHT, 1), SYN]);
        assert_eq!(kinds(out), [Kind::Menu]);
        let out = run(&mut t, &mut d, &[(EV_KEY, BTN_RIGHT, 0), SYN]);
        assert_eq!(kinds(out), [Kind::MenuUp], "for the shell's hold alone");
        let out = run(&mut t, &mut d, &[(EV_KEY, BTN_RIGHT, 0), SYN]);
        assert!(out.is_empty(), "it was not down");
        for b in [BTN_MIDDLE, BTN_SIDE, BTN_BACK] {
            let out = run(&mut t, &mut d, &[(EV_KEY, b, 1), SYN, (EV_KEY, b, 0), SYN]);
            assert_eq!(kinds(out), [Kind::Back, Kind::BackUp], "{b:#x}");
        }
        // Held, it says so once it comes up, or when its mouse goes.
        let out = run(&mut t, &mut d, &[(EV_KEY, BTN_MIDDLE, 1), SYN]);
        assert_eq!(kinds(out), [Kind::Back]);
        let mut out = Vec::new();
        t.lost(&mut d, &mut out);
        assert_eq!(kinds(out), [Kind::BackUp], "a hold ends with its mouse");
        let out = run(&mut t, &mut d, &[(EV_KEY, BTN_MIDDLE, 0), SYN]);
        assert!(out.is_empty(), "it was not down");
        // Forward and extra are not back.
        assert!(
            run(
                &mut t,
                &mut d,
                &[(EV_KEY, 0x115, 1), (EV_KEY, 0x114, 1), SYN]
            )
            .is_empty()
        );
        // None of them is a press: the left button's held count is untouched.
        let out = run(
            &mut t,
            &mut d,
            &[(EV_KEY, BTN_LEFT, 1), SYN, (EV_KEY, BTN_RIGHT, 1), SYN],
        );
        assert_eq!(kinds(out), [Kind::Press, Kind::Menu]);
        let out = run(&mut t, &mut d, &[(EV_KEY, BTN_LEFT, 0), SYN]);
        assert_eq!(kinds(out), [Kind::Release]);
        let mut out = Vec::new();
        t.lost(&mut d, &mut out);
        assert_eq!(kinds(out), [Kind::MenuUp], "a hold ends with its mouse");
        // A report lost with the button in it replays nothing.
        let out = run(
            &mut t,
            &mut d,
            &[(EV_KEY, BTN_RIGHT, 1), (EV_SYN, SYN_DROPPED, 0), SYN],
        );
        assert!(out.is_empty());
    }

    #[test]
    fn a_release_lost_with_dropped_events_still_lets_go() {
        let mut t = Tracker::new(320, 170);
        let mut d = mouse();
        let kinds = |out: Vec<Event>| out.iter().map(|e| e.kind).collect::<Vec<_>>();
        let down = [
            (EV_KEY, BTN_LEFT, 1),
            (EV_KEY, BTN_RIGHT, 1),
            (EV_KEY, BTN_MIDDLE, 1),
            SYN,
        ];
        run(&mut t, &mut d, &down);
        assert!(d.holds());
        // The middle's release went with the drop: the kernel says so.
        run(
            &mut t,
            &mut d,
            &[(EV_KEY, BTN_MIDDLE, 0), (EV_SYN, SYN_DROPPED, 0), SYN],
        );
        let still = Buttons {
            left: true,
            menu: true,
            back: false,
        };
        let mut out = Vec::new();
        t.resync(&mut d, still, &mut out);
        assert_eq!(kinds(out), [Kind::BackUp], "a hold never outlives it");
        // The rest are still held, and come up as they do.
        let mut out = Vec::new();
        t.resync(&mut d, Buttons::default(), &mut out);
        assert_eq!(kinds(out), [Kind::MenuUp, Kind::Cancel]);
        assert!(!d.holds());
    }

    #[test]
    fn the_wheel_turns_down_as_positive() {
        let mut t = Tracker::new(320, 170);
        let mut d = mouse();
        let out = run(
            &mut t,
            &mut d,
            &[
                (EV_REL, REL_WHEEL, -1),
                (EV_REL, REL_WHEEL_HI_RES, -120),
                SYN,
                (EV_REL, REL_WHEEL, -1),
                SYN,
            ],
        );
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].kind, Kind::Wheel(2), "hi-res copies are skipped");
        // A wheel with hi-res events alone.
        let mut fine = Device::new(Class::Mouse, Range::default(), Range::default(), false);
        let out = run(
            &mut t,
            &mut fine,
            &[
                (EV_REL, REL_WHEEL_HI_RES, 60),
                SYN,
                (EV_REL, REL_WHEEL_HI_RES, 60),
                SYN,
            ],
        );
        assert_eq!(out[0].kind, Kind::Wheel(-1));
    }

    #[test]
    fn a_touch_scales_to_the_screen_and_draws_no_cursor() {
        let mut t = Tracker::new(320, 170);
        let r = Range { min: 0, max: 4095 };
        let mut d = Device::new(Class::Absolute { direct: true }, r, r, false);
        let out = run(
            &mut t,
            &mut d,
            &[
                (EV_ABS, ABS_X, 4095),
                (EV_ABS, ABS_Y, 0),
                (EV_KEY, BTN_TOUCH, 1),
                SYN,
            ],
        );
        assert_eq!(out.len(), 2);
        assert_eq!((out[1].kind, out[1].x, out[1].y), (Kind::Press, 319, 0));
        assert!(!out[1].cursor);
        let out = run(&mut t, &mut d, &[(EV_ABS, ABS_X, 2048), SYN]);
        assert_eq!(out[0].x, 159);
        let r = Range { min: 5, max: 5 };
        assert_eq!(r.scale(9, 320), 0, "an empty range is not a divide by zero");
    }

    #[test]
    fn dropped_events_are_skipped_and_a_lost_device_lets_go() {
        let mut t = Tracker::new(320, 170);
        let mut d = mouse();
        let out = run(
            &mut t,
            &mut d,
            &[
                (EV_KEY, BTN_LEFT, 1),
                SYN,
                (EV_SYN, SYN_DROPPED, 0),
                (EV_REL, REL_X, 300),
                SYN,
            ],
        );
        assert_eq!(out.len(), 1);
        assert_eq!(t.at(), (160, 85));
        let mut out = Vec::new();
        t.lost(&mut d, &mut out);
        assert_eq!(out[0].kind, Kind::Cancel, "unplugged mid-press: no click");
        out.clear();
        t.lost(&mut d, &mut out);
        assert!(out.is_empty(), "nothing held, nothing to cancel");
        // Two mice: one press while either holds.
        let mut a = mouse();
        let mut b = mouse();
        let mut out = run(&mut t, &mut a, &[(EV_KEY, BTN_LEFT, 1), SYN]);
        out.extend(run(&mut t, &mut b, &[(EV_KEY, BTN_LEFT, 1), SYN]));
        out.extend(run(&mut t, &mut a, &[(EV_KEY, BTN_LEFT, 0), SYN]));
        assert_eq!(out.len(), 1);
        out = run(&mut t, &mut b, &[(EV_KEY, BTN_LEFT, 0), SYN]);
        assert_eq!(out[0].kind, Kind::Release);
        // One of two holding goes: the press holds on the other.
        let mut out = run(&mut t, &mut a, &[(EV_KEY, BTN_LEFT, 1), SYN]);
        out.extend(run(&mut t, &mut b, &[(EV_KEY, BTN_LEFT, 1), SYN]));
        t.lost(&mut a, &mut out);
        assert_eq!(out.len(), 1, "{out:?}");
        out = run(&mut t, &mut b, &[(EV_KEY, BTN_LEFT, 0), SYN]);
        assert_eq!(out[0].kind, Kind::Release);
    }

    #[test]
    fn ioctl_numbers_match_the_kernel() {
        // EVIOCGBIT(EV_KEY, 96) and EVIOCGABS(ABS_X), as linux/input.h makes them.
        assert_eq!(eviocgbit(EV_KEY, 96), 0x8060_4521);
        assert_eq!(eviocgabs(ABS_X), 0x8018_4540);
        assert_eq!(EVIOCGPROP, 0x8004_4509);
        assert_eq!(EVIOCGKEY, 0x8060_4518);
    }
}
