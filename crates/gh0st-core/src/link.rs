//! The shell link: one socket pair per app, one message per packet, UTF-8
//! fields split by tabs (`docs/apps.md`, Shell link). A path in a field is
//! escaped with [`path_field`], so tabs, newlines and any byte survive.

use std::ffi::OsStr;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

/// Where an app finds its end: the fd number, in its env.
pub const ENV: &str = "GH0ST_SHELL_FD";
/// The link's version, sent in `hello`. Version 1 peers read at most
/// [`LEGACY_MAX`] bytes a message; version 3 hears `lock`; version 4 has
/// the shell draw an app's top bar ([`Bar`]); version 5 hears the shell's
/// mouse ([`pointer_message`]).
pub const VERSION: u32 = 5;

/// What the shell's `hello` adds when it draws apps' top bars: only where
/// the panel driver holds overlays, so the bar costs no repaints.
pub const OFFERS_BAR: &str = "bar";

/// What the shell's `hello` adds when it reads mice and touchscreens: an
/// app of version 5 hears what lands on its page as `pointer`.
pub const OFFERS_POINTER: &str = "pointer";

/// What the shell's `hello` adds when it takes `home` from the app in
/// front: the app's menu then has a Home row, for a finger or a mouse.
pub const OFFERS_HOME: &str = "home";

/// What the shell's `hello` adds when it can type into the app: the app's
/// `hello` answers with the same word when it reads no keyboard of its own
/// and takes `key` messages instead. The shell then holds the keyboard
/// while the app is in front, so no other program reads what is typed.
pub const OFFERS_KEYS: &str = "keys";
/// An app with a Unicode editor can ask the shell to compose for a field.
pub const OFFERS_TEXT_INPUT: &str = "text-input-v1";

/// The newest SDK major this shell knows. An app whose `.desktop` file
/// says a newer one (`X-Gh0st-SDK`) needs a newer Gh0st OS, and doesn't
/// open.
pub const SDK: u32 = 1;

/// The word an SDK app adds to its `hello`: `sdk=1` for SDK v1. A shell
/// from before it ignores it, as every peer ignores words it doesn't know.
pub fn sdk_word(major: u32) -> String {
    format!("sdk={major}")
}

/// The SDK major an app's `hello` names, digits only.
pub fn sdk_of(hello: &[String]) -> Option<u32> {
    hello.iter().skip(2).find_map(|w| {
        let v = w.strip_prefix("sdk=")?;
        if v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        v.parse().ok()
    })
}

/// What the shell speaks to one app: the newest link version it uses with
/// it, and what its `hello` offers. Each word goes out only where the
/// shell can do it too: the bar where the driver holds overlays, the
/// pointer where there is a mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Speak {
    pub link: u32,
    pub bar: bool,
    pub pointer: bool,
    pub home: bool,
    pub keys: bool,
}

/// What the shell speaks to an app built on SDK `major`, the one place
/// that maps the two, so an OS after SDK v2 can keep talking to a v1 app
/// as v1 expects. None for a major this shell doesn't know yet: the app
/// needs a newer Gh0st OS. No major is an app on the raw contract, which
/// gets all of the newest link and picks from it by its own `hello`.
pub fn for_sdk(major: Option<u32>) -> Option<Speak> {
    match major {
        None | Some(0 | 1) => Some(NEWEST),
        Some(_) => None,
    }
}

/// All of the newest link: what SDK v1 and the raw contract get.
pub const NEWEST: Speak = Speak {
    link: VERSION,
    bar: true,
    pointer: true,
    home: true,
    keys: true,
};

/// `key <code> <value>`: a key of the device's keyboard, as evdev gives it:
/// 1 down, 0 up, 2 a repeat.
pub fn key_message(code: u16, value: i32) -> [String; 3] {
    ["key".into(), code.to_string(), value.to_string()]
}

/// A `key` message's code and value.
pub fn key_of(m: &[String]) -> Option<(u16, i32)> {
    match m {
        [verb, code, value] if verb == "key" => {
            let value: i32 = value.parse().ok()?;
            (0..=2)
                .contains(&value)
                .then_some((code.parse().ok()?, value))
        }
        _ => None,
    }
}

/// The focused Unicode editor, or no focus. Zero also covers secret and
/// ASCII-only fields, which must never receive an input-method commit.
pub fn text_focus_of(m: &[String]) -> Option<Option<std::num::NonZeroU32>> {
    match m {
        [verb, field] if verb == "text-focus" => {
            let id = field.parse().ok()?;
            Some(std::num::NonZeroU32::new(id))
        }
        _ => None,
    }
}

/// A commit belongs to the exact focus generation that requested it.
pub fn text_commit_of(m: &[String]) -> Option<(std::num::NonZeroU32, &str)> {
    match m {
        [verb, id, text]
            if verb == "text-commit" && !text.is_empty() && !text.chars().any(char::is_control) =>
        {
            Some((id.parse().ok()?, text))
        }
        _ => None,
    }
}

/// `pointer <verb> <x> <y> [more]`: a pointer event on the app's page, in
/// its screen pixels. The verbs are `press`, `release`, `move`, `wheel`
/// (with its notches), `cancel`, `menu` (the right button) and `back` (the
/// middle or a side button). A move comes only while the button is down.
/// A press from a touchscreen ends in `touch`. A version 5 app from before
/// `menu`, `back` and `touch` drops the first two and reads past the third.
pub fn pointer_message(e: &crate::pointer::Event) -> Vec<String> {
    use crate::pointer::Kind;
    let word = match e.kind {
        Kind::Press => "press",
        Kind::Release => "release",
        Kind::Move => "move",
        Kind::Wheel(_) => "wheel",
        Kind::Cancel => "cancel",
        Kind::Menu => "menu",
        Kind::Back => "back",
        // The shell keeps them: no app is sent one.
        Kind::BackUp => "back-up",
        Kind::MenuUp => "menu-up",
    };
    let mut m = vec![
        "pointer".to_string(),
        word.to_string(),
        e.x.to_string(),
        e.y.to_string(),
    ];
    match e.kind {
        Kind::Wheel(n) => m.push(n.to_string()),
        Kind::Press if !e.cursor => m.push("touch".into()),
        _ => {}
    }
    m
}

/// What a `pointer` message says, or None if it isn't a whole one, or
/// names a verb this build doesn't know. Only a press says whether it was
/// a touch: `cursor` is true for the rest.
pub fn pointer_of(m: &[String]) -> Option<crate::pointer::Event> {
    use crate::pointer::Kind;
    if m.first().map(String::as_str) != Some("pointer") {
        return None;
    }
    let n = |i: usize| m.get(i).and_then(|v| v.parse::<i32>().ok());
    let kind = match m.get(1).map(String::as_str)? {
        "press" => Kind::Press,
        "release" => Kind::Release,
        "move" => Kind::Move,
        "wheel" => Kind::Wheel(n(4)?),
        "cancel" => Kind::Cancel,
        "menu" => Kind::Menu,
        "back" => Kind::Back,
        _ => return None,
    };
    let touch = kind == Kind::Press && m.get(4).is_some_and(|w| w == "touch");
    Some(crate::pointer::Event {
        kind,
        x: n(2)?,
        y: n(3)?,
        cursor: !touch,
    })
}

/// An app's top bar as the `bar` message carries it: `bar 1 icon title
/// context status tone tabs front`, or `bar 0` while the page shows none.
/// The shell draws it over the app with the clock, battery and network.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bar {
    pub icon: String,
    pub title: String,
    pub context: String,
    /// One word of the app's own, and its tone: `info`, `ok`, `warning`
    /// or `critical`.
    pub status: String,
    pub tone: String,
    /// Sessions numbered in the bar, and the one in front.
    pub tabs: u8,
    pub front_tab: u8,
    /// The page has a step to go back: the bar leads with a back arrow,
    /// and a press on it is `pointer back`. A peer from before it reads
    /// none.
    pub back: bool,
}

impl Bar {
    /// The message for `bar`, or for none shown.
    pub fn message(bar: Option<&Bar>) -> Vec<String> {
        let Some(b) = bar else {
            return vec!["bar".into(), "0".into()];
        };
        let clean = |s: &str| s.replace(['\t', '\n'], " ");
        vec![
            "bar".into(),
            "1".into(),
            clean(&b.icon),
            clean(&b.title),
            clean(&b.context),
            clean(&b.status),
            clean(&b.tone),
            b.tabs.to_string(),
            b.front_tab.to_string(),
            (b.back as u8).to_string(),
        ]
    }

    /// The bar a `bar` message gives: `Some(None)` for none shown, `None`
    /// if it isn't one.
    pub fn parse(m: &[String]) -> Option<Option<Bar>> {
        if m.first().map(String::as_str) != Some("bar") {
            return None;
        }
        if m.get(1).map(String::as_str) != Some("1") {
            return Some(None);
        }
        let f = |i: usize| m.get(i).cloned().unwrap_or_default();
        let n = |i: usize| m.get(i).and_then(|v| v.parse().ok()).unwrap_or(0);
        Some(Some(Bar {
            icon: f(2),
            title: f(3),
            context: f(4),
            status: f(5),
            tone: f(6),
            tabs: n(7),
            front_tab: n(8),
            back: n(9) != 0,
        }))
    }
}
/// The longest message a version 1 peer reads.
pub const LEGACY_MAX: usize = 512;
/// The longest message either side sends: a path and its verb fit. macOS
/// caps a datagram at 2048 bytes, so host runs carry less.
#[cfg(target_os = "linux")]
pub const MAX: usize = 8192;
#[cfg(not(target_os = "linux"))]
pub const MAX: usize = 2048;

/// A path as one field: `%XX` for `%`, control bytes and bytes that are not
/// UTF-8. [`path_of`] reverses it.
pub fn path_field(p: &Path) -> String {
    let bytes = p.as_os_str().as_bytes();
    let mut out = String::with_capacity(bytes.len());
    for chunk in bytes.utf8_chunks() {
        for c in chunk.valid().chars() {
            if c == '%' || (c as u32) < 0x20 || c == '\u{7f}' {
                out.push_str(&format!("%{:02X}", c as u32));
            } else {
                out.push(c);
            }
        }
        for b in chunk.invalid() {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// A secret as one field: hex, so tabs, newlines and any byte survive.
/// Wipe both ends once used.
pub fn secret_field(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// The bytes a [`secret_field`] holds; None if it isn't one.
pub fn secret_of(field: &str) -> Option<Vec<u8>> {
    let b = field.as_bytes();
    if !b.len().is_multiple_of(2) {
        return None;
    }
    b.chunks(2)
        .map(|p| {
            let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
            Some(hex(p[0])? << 4 | hex(p[1])?)
        })
        .collect()
}

/// The path a [`path_field`] names. A broken escape is kept as it is.
pub fn path_of(field: &str) -> PathBuf {
    let b = field.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
        if b[i] == b'%'
            && i + 2 < b.len()
            && let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2]))
        {
            out.push(h << 4 | l);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    PathBuf::from(OsStr::from_bytes(&out))
}

/// Messages `wait_for` keeps at most; an app says a few as it pauses.
const KEPT_MAX: usize = 32;

pub struct Link {
    fd: OwnedFd,
    /// The other end hung up. Its fd then polls readable for good, so the
    /// owner drops the link rather than spin.
    closed: std::cell::Cell<bool>,
    /// Messages `wait_for` passed over, for `recv` to give out first.
    kept: std::cell::RefCell<std::collections::VecDeque<Vec<String>>>,
}

/// A socket pair that keeps message bounds: SEQPACKET where the system has
/// it (Linux), datagrams elsewhere. Both ends close on exec.
pub fn raw_pair() -> io::Result<(OwnedFd, OwnedFd)> {
    let mut fds = [0; 2];
    for ty in [libc::SOCK_SEQPACKET, libc::SOCK_DGRAM] {
        // SAFETY: socketpair fills a two-int array.
        if unsafe { libc::socketpair(libc::AF_UNIX, ty, 0, fds.as_mut_ptr()) } == 0 {
            // SAFETY: both fds are fresh and owned from here.
            let (a, b) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
            for fd in [&a, &b] {
                // SAFETY: fcntl on an fd we own.
                unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) };
            }
            return Ok((a, b));
        }
    }
    Err(io::Error::last_os_error())
}

fn nonblock_cloexec(fd: RawFd) -> io::Result<()> {
    crate::rt::set_nonblock_cloexec(fd)
}

impl Link {
    /// A new pair: the shell's end, and the app's end for the child to
    /// inherit. Both close on exec until the spawn clears the app's.
    pub fn pair() -> io::Result<(Link, OwnedFd)> {
        let (a, b) = raw_pair()?;
        nonblock_cloexec(a.as_raw_fd())?;
        Ok((Link::new(a), b))
    }

    /// The app's end, from the env the shell set. Takes the variable out,
    /// so the app's own children don't see it.
    pub fn from_env() -> Option<Link> {
        let n: RawFd = std::env::var(ENV).ok()?.parse().ok()?;
        // SAFETY: the app has one thread, and nothing has read the env yet.
        unsafe { std::env::remove_var(ENV) };
        // SAFETY: fcntl tells whether the fd is open before we own it.
        if n < 3 || unsafe { libc::fcntl(n, libc::F_GETFD) } < 0 {
            return None;
        }
        nonblock_cloexec(n).ok()?;
        // SAFETY: the shell gave us this fd and nothing else owns it.
        Some(Link::new(unsafe { OwnedFd::from_raw_fd(n) }))
    }

    /// A link over an end from [`pair`](Link::pair) that an app keeps for a
    /// helper of its own, or a helper inherited.
    pub fn from_fd(fd: OwnedFd) -> io::Result<Link> {
        nonblock_cloexec(fd.as_raw_fd())?;
        Ok(Link::new(fd))
    }

    fn new(fd: OwnedFd) -> Link {
        Link {
            fd,
            closed: std::cell::Cell::new(false),
            kept: Default::default(),
        }
    }

    /// True once `recv` has seen the other end hang up.
    pub fn closed(&self) -> bool {
        self.closed.get()
    }

    pub fn fd(&self) -> RawFd {
        self.fd.as_raw_fd()
    }

    /// Sends one message, never blocking and never raising SIGPIPE. False
    /// if it didn't go: the other side is gone or not reading, or the
    /// message is longer than [`MAX`]. A long message is never cut.
    pub fn send(&self, fields: &[&str]) -> bool {
        let msg = fields.join("\t");
        if msg.len() > MAX {
            return false;
        }
        let bytes = msg.as_bytes();
        #[cfg(target_os = "linux")]
        let flags = libc::MSG_NOSIGNAL | libc::MSG_DONTWAIT;
        #[cfg(not(target_os = "linux"))]
        let flags = libc::MSG_DONTWAIT;
        // SAFETY: sends from a live buffer.
        unsafe { libc::send(self.fd(), bytes.as_ptr().cast(), bytes.len(), flags) >= 0 }
    }

    /// The next message, split into fields. None when nothing waits, or
    /// when the other end is gone: [`closed`](Link::closed) tells which.
    pub fn recv(&self) -> Option<Vec<String>> {
        if let Some(m) = self.kept.borrow_mut().pop_front() {
            return Some(m);
        }
        let mut buf = [0u8; MAX];
        let mut iov = libc::iovec {
            iov_base: buf.as_mut_ptr().cast(),
            iov_len: buf.len(),
        };
        // SAFETY: an all-zero msghdr is valid; it points at one iovec.
        let mut hdr: libc::msghdr = unsafe { std::mem::zeroed() };
        hdr.msg_iov = &mut iov;
        hdr.msg_iovlen = 1;
        // SAFETY: receives into a stack buffer of its own length.
        let n = unsafe { libc::recvmsg(self.fd(), &mut hdr, libc::MSG_DONTWAIT) };
        if n > 0 && hdr.msg_flags & libc::MSG_TRUNC != 0 {
            // Longer than any peer may send: drop it whole, never half.
            return self.recv();
        }
        if n < 0 {
            let e = io::Error::last_os_error().raw_os_error();
            if !matches!(e, Some(libc::EAGAIN | libc::EINTR)) {
                self.closed.set(true);
            }
            return None;
        }
        // We never send an empty message, so none is the end of the stream.
        if n == 0 {
            self.closed.set(true);
            return None;
        }
        let s = String::from_utf8_lossy(&buf[..n as usize]);
        Some(s.split('\t').map(String::from).collect())
    }

    /// Waits up to `ms` for the message `verb`. Others on the way are kept
    /// for `recv`: an app says `awake 0` as it pauses, only once.
    pub fn wait_for(&self, verb: &str, ms: u64) -> bool {
        self.wait_msg(verb, ms).is_some()
    }

    /// As [`wait_for`](Link::wait_for), giving the message.
    pub fn wait_msg(&self, verb: &str, ms: u64) -> Option<Vec<String>> {
        let end = crate::rt::now_ms() + ms;
        let mut passed = Vec::new();
        let found = loop {
            match self.recv() {
                Some(m) if m.first().is_some_and(|v| v == verb) => break Some(m),
                Some(m) => {
                    if passed.len() < KEPT_MAX {
                        passed.push(m);
                    }
                    continue;
                }
                None => {}
            }
            let now = crate::rt::now_ms();
            if now >= end || self.closed() {
                break None;
            }
            let mut fds = [crate::rt::pollfd(self.fd())];
            let _ = crate::rt::wait(&mut fds, Some(end));
        };
        self.kept.borrow_mut().extend(passed);
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(w: &[&str]) -> Vec<String> {
        w.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_hello_names_its_sdk_after_the_version() {
        assert_eq!(
            sdk_of(&words(&["hello", "5", "keys", &sdk_word(1)])),
            Some(1)
        );
        assert_eq!(sdk_of(&words(&["hello", "5", "sdk=2", "keys"])), Some(2));
        assert_eq!(sdk_of(&words(&["hello", "5", "keys"])), None);
        // The version is never the major, and a word that isn't digits is
        // none.
        assert_eq!(sdk_of(&words(&["hello", "sdk=1"])), None);
        for bad in ["sdk=", "sdk=v1", "sdk=1.0", "sdk=-1", "sdk"] {
            assert_eq!(sdk_of(&words(&["hello", "5", bad])), None, "{bad}");
        }
    }

    #[test]
    fn sdk_v1_and_the_raw_contract_get_link_5_and_a_newer_major_none() {
        let full = Speak {
            link: 5,
            bar: true,
            pointer: true,
            home: true,
            keys: true,
        };
        assert_eq!(for_sdk(None), Some(full));
        assert_eq!(for_sdk(Some(1)), Some(full));
        assert_eq!(for_sdk(Some(SDK)), Some(full));
        assert_eq!(for_sdk(Some(SDK + 1)), None);
        assert_eq!(for_sdk(Some(u32::MAX)), None);
    }

    #[test]
    fn a_key_survives_the_trip_and_nothing_else_reads_as_one() {
        let m = key_message(30, 2);
        assert_eq!(key_of(&m), Some((30, 2)));
        let bad = |w: &[&str]| key_of(&w.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(bad(&["key", "30", "3"]), None);
        assert_eq!(bad(&["key", "70000", "1"]), None);
        assert_eq!(bad(&["key", "30"]), None);
        assert_eq!(bad(&["pointer", "30", "1"]), None);
    }

    #[test]
    fn text_input_packets_require_a_field_and_plain_utf8() {
        let id = std::num::NonZeroU32::new(7).unwrap();
        assert_eq!(text_focus_of(&words(&["text-focus", "7"])), Some(Some(id)));
        assert_eq!(text_focus_of(&words(&["text-focus", "0"])), Some(None));
        assert_eq!(text_focus_of(&words(&["text-focus", "private"])), None);
        assert_eq!(
            text_commit_of(&words(&["text-commit", "7", "你好"])),
            Some((id, "你好"))
        );
        assert_eq!(text_commit_of(&words(&["text-commit", "0", "你好"])), None);
        assert_eq!(text_commit_of(&words(&["text-commit", "7", "a\nb"])), None);
    }

    #[test]
    fn a_bar_survives_the_trip_and_tabs_in_a_title_do_not_split_it() {
        let b = Bar {
            icon: "folder".into(),
            title: "My\tfiles".into(),
            context: "~".into(),
            status: "REC".into(),
            tone: "critical".into(),
            tabs: 2,
            front_tab: 1,
            back: true,
        };
        let m = Bar::message(Some(&b));
        let back = Bar::parse(&m).flatten().unwrap();
        assert_eq!(back.title, "My files");
        assert_eq!((back.icon, back.tabs, back.front_tab), (b.icon, 2, 1));
        assert!(back.back);
        // A peer from before `back` sends one field fewer.
        let old = Bar::parse(&m[..m.len() - 1]).flatten().unwrap();
        assert!(!old.back && old.front_tab == 1);
        assert_eq!(Bar::parse(&Bar::message(None)), Some(None));
        assert_eq!(Bar::parse(&["toast".into()]), None);
    }

    #[test]
    fn a_pointer_event_survives_the_trip() {
        use crate::pointer::{Event, Kind};
        let ev = |kind, cursor| Event {
            kind,
            x: 12,
            y: 150,
            cursor,
        };
        for kind in [
            Kind::Press,
            Kind::Release,
            Kind::Move,
            Kind::Wheel(-3),
            Kind::Cancel,
            Kind::Menu,
            Kind::Back,
        ] {
            let m = pointer_message(&ev(kind, true));
            assert_eq!(pointer_of(&m), Some(ev(kind, true)), "{m:?}");
        }
        let touch = pointer_message(&ev(Kind::Press, false));
        assert_eq!(touch, ["pointer", "press", "12", "150", "touch"]);
        assert_eq!(pointer_of(&touch), Some(ev(Kind::Press, false)));
        let mut m = Event {
            kind: Kind::Wheel(2),
            x: 1,
            y: 2,
            cursor: false,
        };
        assert_eq!(pointer_message(&m), ["pointer", "wheel", "1", "2", "2"]);
        m.kind = Kind::Release;
        assert_eq!(pointer_message(&m).len(), 4, "only a press says touch");
        let bad = |f: &[&str]| pointer_of(&f.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(bad(&["pointer", "wheel", "1", "2"]), None, "no notches");
        assert_eq!(bad(&["pointer", "hover", "1", "2"]), None);
        assert_eq!(bad(&["pointer", "press", "x", "2"]), None);
        assert_eq!(bad(&["bar", "press", "1", "2"]), None);
        // What a later shell may add is read past.
        assert_eq!(
            bad(&["pointer", "press", "1", "2", "pen"]).map(|e| e.cursor),
            Some(true)
        );
    }

    #[test]
    fn messages_keep_their_bounds_and_fields() {
        let (shell, app) = Link::pair().unwrap();
        nonblock_cloexec(app.as_raw_fd()).unwrap();
        let app = Link::new(app);
        assert!(shell.send(&["pause"]));
        assert!(shell.send(&["toast", "Copied 3 lines"]));
        assert_eq!(app.recv().unwrap(), ["pause"]);
        assert_eq!(app.recv().unwrap(), ["toast", "Copied 3 lines"]);
        assert!(app.recv().is_none());
        assert!(app.send(&["paused"]));
        assert!(shell.wait_for("paused", 100));
        assert!(!shell.wait_for("paused", 10));
    }

    #[test]
    fn what_comes_before_the_awaited_message_is_kept() {
        let (shell, app) = Link::pair().unwrap();
        nonblock_cloexec(app.as_raw_fd()).unwrap();
        let app = Link::new(app);
        assert!(app.send(&["awake", "0"]));
        assert!(app.send(&["toast", "Saved"]));
        assert!(app.send(&["paused"]));
        assert!(shell.wait_for("paused", 100));
        assert_eq!(shell.recv().unwrap(), ["awake", "0"]);
        assert_eq!(shell.recv().unwrap(), ["toast", "Saved"]);
        assert!(shell.recv().is_none());
    }

    #[test]
    fn any_path_survives_a_field() {
        let odd = PathBuf::from(OsStr::from_bytes(b"/home/u/a\tb\nc%d \xff\xc3\xa9.txt"));
        let f = path_field(&odd);
        assert!(!f.contains(['\t', '\n']));
        assert_eq!(f, "/home/u/a%09b%0Ac%25d %FF\u{e9}.txt");
        assert_eq!(path_of(&f), odd);
        assert_eq!(path_of("/plain/path"), PathBuf::from("/plain/path"));
        assert_eq!(path_of("/bad%2"), PathBuf::from("/bad%2"));
        assert_eq!(path_of("/end%"), PathBuf::from("/end%"));
    }

    #[test]
    fn a_long_message_goes_whole_or_not_at_all() {
        let (shell, app) = Link::pair().unwrap();
        nonblock_cloexec(app.as_raw_fd()).unwrap();
        let app = Link::new(app);
        let long = "x".repeat(MAX - 5);
        assert!(shell.send(&["open", &long]));
        assert_eq!(app.recv().unwrap(), ["open", long.as_str()]);
        assert!(!shell.send(&["open", &"y".repeat(MAX)]), "never cut");
        assert!(app.recv().is_none());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_hang_up_is_seen() {
        let (shell, app) = Link::pair().unwrap();
        assert!(shell.recv().is_none() && !shell.closed(), "nothing yet");
        drop(app);
        assert!(shell.recv().is_none());
        assert!(shell.closed());
    }

    #[test]
    fn a_secret_crosses_as_hex_whatever_its_bytes() {
        let pw = b"a\tb\n\xff c";
        let f = secret_field(pw);
        assert!(f.bytes().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(secret_of(&f).as_deref(), Some(&pw[..]));
        assert_eq!(secret_of("abc"), None);
        assert_eq!(secret_of("zz"), None);
        assert_eq!(secret_of(""), Some(vec![]));
    }
}
