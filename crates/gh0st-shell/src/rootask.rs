//! The shell's end of Root access (`gh0st_core::root`): root's helper asks
//! here for the password an app's sudo needs, and the shell asks the user
//! on its own screen. Only root may connect, so no app can ask for a
//! password through it, and the password never passes through an app.

use std::io::{Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;

use gh0st_core::root::{self, Ask};

/// Helpers waiting at once. More are turned away.
const MAX_CONNS: usize = 8;
/// A line never needs more.
const MAX_LINE: usize = 1024;

#[derive(Debug, PartialEq, Eq)]
pub enum Event {
    /// App `stem` wants `command` run as root: ask, then [`Server::answer`].
    Ask {
        id: u64,
        stem: String,
        retry: bool,
        command: String,
    },
    /// The password was right: the question is over.
    Done(u64),
    /// Too many wrong tries: the question is over for this long.
    Locked(u64, u64),
    /// The helper went: drop the question.
    Gone(u64),
}

struct Conn {
    id: u64,
    s: UnixStream,
    buf: Vec<u8>,
}

pub struct Server {
    listener: UnixListener,
    conns: Vec<Conn>,
    next: u64,
    /// Who may ask: root on a device, the test's own user in a test.
    uid: u32,
}

impl Server {
    pub fn open(path: &Path, uid: u32) -> std::io::Result<Server> {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::remove_file(path);
        let listener = UnixListener::bind(path)?;
        // Root reaches it whatever the mode; nobody else needs to.
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;
        Ok(Server {
            listener,
            conns: Vec::new(),
            next: 1,
            uid,
        })
    }

    /// The listener, then each helper, for poll.
    pub fn fds(&self) -> Vec<RawFd> {
        std::iter::once(self.listener.as_raw_fd())
            .chain(self.conns.iter().map(|c| c.s.as_raw_fd()))
            .collect()
    }

    /// After poll: `ready[i]` says whether fd `i` of [`fds`](Server::fds)
    /// was readable then.
    pub fn ready(&mut self, ready: &[bool]) -> Vec<Event> {
        let mut out = Vec::new();
        let mut gone = Vec::new();
        for (i, c) in self.conns.iter_mut().enumerate() {
            if !ready.get(i + 1).copied().unwrap_or(false) {
                continue;
            }
            let mut chunk = [0u8; 256];
            loop {
                match c.s.read(&mut chunk) {
                    Ok(0) => {
                        gone.push(c.id);
                        break;
                    }
                    Ok(n) => c.buf.extend_from_slice(&chunk[..n]),
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(_) => {
                        gone.push(c.id);
                        break;
                    }
                }
                if c.buf.len() > MAX_LINE {
                    gone.push(c.id);
                    break;
                }
            }
            while let Some(nl) = c.buf.iter().position(|&b| b == b'\n') {
                let line: Vec<u8> = c.buf.drain(..=nl).collect();
                match Ask::parse(&String::from_utf8_lossy(&line)) {
                    Some(Ask::Ask {
                        stem,
                        retry,
                        command,
                    }) => out.push(Event::Ask {
                        id: c.id,
                        stem,
                        retry,
                        command,
                    }),
                    Some(Ask::Done) => out.push(Event::Done(c.id)),
                    Some(Ask::Locked(s)) => out.push(Event::Locked(c.id, s)),
                    None => {}
                }
            }
        }
        for id in gone {
            self.conns.retain(|c| c.id != id);
            out.push(Event::Gone(id));
        }
        if ready.first().copied().unwrap_or(false) {
            self.accept();
        }
        out
    }

    /// Takes every waiting connection: root's alone.
    fn accept(&mut self) {
        while let Ok((s, _)) = self.listener.accept() {
            if peer_uid(&s) != Some(self.uid) || self.conns.len() >= MAX_CONNS {
                continue;
            }
            if s.set_nonblocking(true).is_err() {
                continue;
            }
            self.conns.push(Conn {
                id: self.next,
                s,
                buf: Vec::new(),
            });
            self.next += 1;
        }
    }

    /// The user's answer to question `id`: the password, or no.
    pub fn answer(&mut self, id: u64, pw: Option<&[u8]>) {
        match pw {
            Some(pw) => {
                let mut m = root::answer_ok(pw);
                self.send(id, &m);
                gh0st_core::password::wipe(&mut m);
            }
            None => self.send(id, root::ANSWER_NO),
        }
    }

    /// Question `id` can't be asked now, for this reason.
    pub fn busy(&mut self, id: u64, why: &str) {
        self.send(id, &root::answer_busy(why));
    }

    fn send(&mut self, id: u64, m: &[u8]) {
        let Some(c) = self.conns.iter_mut().find(|c| c.id == id) else {
            return;
        };
        // Short lines to a peer that reads: a blocking write is brief.
        let _ = c.s.set_nonblocking(false);
        let _ = c.s.write_all(m);
        let _ = c.s.set_nonblocking(true);
    }
}

#[cfg(target_os = "linux")]
fn peer_uid(s: &UnixStream) -> Option<u32> {
    // SAFETY: a zeroed ucred is valid.
    let mut c: libc::ucred = unsafe { std::mem::zeroed() };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: getsockopt fills a ucred of the length we pass.
    let r = unsafe {
        libc::getsockopt(
            s.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut c as *mut libc::ucred).cast(),
            &mut len,
        )
    };
    (r == 0).then_some(c.uid)
}

#[cfg(not(target_os = "linux"))]
fn peer_uid(s: &UnixStream) -> Option<u32> {
    let (mut uid, mut gid) = (0, 0);
    // SAFETY: getpeereid fills two ids of the socket's peer.
    (unsafe { libc::getpeereid(s.as_raw_fd(), &mut uid, &mut gid) } == 0).then_some(uid)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn me() -> u32 {
        // SAFETY: getuid has no failure mode.
        unsafe { libc::getuid() }
    }

    fn poll(s: &mut Server) -> Vec<Event> {
        let mut out = Vec::new();
        for _ in 0..50 {
            let n = s.fds().len();
            out.extend(s.ready(&vec![true; n]));
            if !out.is_empty() {
                return out;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        out
    }

    fn line(c: &mut UnixStream) -> String {
        let mut out = Vec::new();
        let mut b = [0u8; 1];
        while c.read(&mut b).unwrap() == 1 && b[0] != b'\n' {
            out.push(b[0]);
        }
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn a_question_its_answer_and_its_end() {
        let dir = std::env::temp_dir().join(format!("gh0st-rootask-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(root::ASK);
        let mut s = Server::open(&path, me()).unwrap();
        let mut c = UnixStream::connect(&path).unwrap();
        let q = Ask::Ask {
            stem: "zero-net-mon".into(),
            retry: false,
            command: "zero-net-mon-wifiscan list".into(),
        };
        // Accepted first, then read.
        poll(&mut s);
        c.write_all(q.line().as_bytes()).unwrap();
        let ev = poll(&mut s);
        let Some(Event::Ask {
            id, stem, retry, ..
        }) = ev.into_iter().next()
        else {
            panic!("no question");
        };
        assert_eq!((stem.as_str(), retry), ("zero-net-mon", false));
        s.answer(id, Some(b"hunter2"));
        assert_eq!(line(&mut c), "ok\thunter2");
        c.write_all(Ask::Done.line().as_bytes()).unwrap();
        assert_eq!(poll(&mut s), [Event::Done(id)]);
        drop(c);
        assert_eq!(poll(&mut s), [Event::Gone(id)]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn no_says_no_and_anyone_but_root_is_turned_away() {
        let dir = std::env::temp_dir().join(format!("gh0st-rootask-no-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(root::ASK);
        // Root alone may ask; the test is not root.
        let mut s = Server::open(&path, me() + 1).unwrap();
        let mut c = UnixStream::connect(&path).unwrap();
        poll(&mut s);
        assert!(s.fds().len() == 1, "not taken");
        let _ = c.write_all(b"ask\tx\t0\tls\n");
        drop(s);
        let mut s = Server::open(&path, me()).unwrap();
        let mut c = UnixStream::connect(&path).unwrap();
        poll(&mut s);
        c.write_all(b"ask\tx\t0\tls\n").unwrap();
        let Some(Event::Ask { id, .. }) = poll(&mut s).into_iter().next() else {
            panic!("no question");
        };
        s.answer(id, None);
        assert_eq!(line(&mut c), "no");
        c.write_all(b"ask\tx\t0\tls\n").unwrap();
        let Some(Event::Ask { id, .. }) = poll(&mut s).into_iter().next() else {
            panic!("no question");
        };
        s.busy(id, "the screen is locked");
        assert_eq!(line(&mut c), "busy\tthe screen is locked");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
