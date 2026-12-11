//! The client end of Network tools (`docs/kali.md`): one connection to
//! root's helper per run. The runtime polls the socket as it polls a job's
//! pipe, and turns frames into [`JobEvent`](crate::JobEvent)s.

use gh0st_core::nettools::{Decoder, Frame, Refusal, Request};
use std::io::{ErrorKind, Read};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::path::Path;

/// A line longer than this goes out in pieces.
const MAX_LINE: usize = 64 << 10;

/// What the runtime does with a run's news.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Got {
    Line(String),
    /// The helper wants the password: `wrong` after a refused one.
    Ask {
        wrong: bool,
    },
    End(Option<i32>),
}

pub(crate) struct Tool {
    pub id: u64,
    pub owner: usize,
    req: Request,
    sock: Option<UnixStream>,
    dec: Decoder,
    line: Vec<u8>,
    queued: Vec<Got>,
}

impl Tool {
    /// Asks without a password: the helper's grace may cover it.
    pub fn start(id: u64, owner: usize, path: &Path, req: Request) -> Tool {
        let mut t = Tool {
            id,
            owner,
            req,
            sock: None,
            dec: Decoder::default(),
            line: Vec::new(),
            queued: Vec::new(),
        };
        t.send(path, &[]);
        t
    }

    /// Asks again on a new connection, with `password`.
    pub fn send(&mut self, path: &Path, password: &[u8]) {
        self.sock = None;
        self.dec = Decoder::default();
        match connect(path, &self.req, password) {
            Ok(s) => self.sock = Some(s),
            Err(r) => self.refused(r),
        }
    }

    /// The password dialog was closed without one.
    pub fn cancel(&mut self) {
        self.queued.push(Got::Line("Cancelled".into()));
        self.queued.push(Got::End(Some(Refusal::Password.code())));
    }

    pub fn fd(&self) -> Option<RawFd> {
        self.sock.as_ref().map(|s| s.as_raw_fd())
    }

    /// News that came without a read: a refused connection, a cancel.
    pub fn take_queued(&mut self) -> Vec<Got> {
        std::mem::take(&mut self.queued)
    }

    pub fn has_queued(&self) -> bool {
        !self.queued.is_empty()
    }

    /// Reads what the socket holds.
    pub fn read(&mut self) -> Vec<Got> {
        let mut buf = [0u8; 16 << 10];
        let mut frames = Vec::new();
        let mut eof = false;
        while let Some(s) = self.sock.as_mut() {
            match s.read(&mut buf) {
                Ok(0) => {
                    eof = true;
                    break;
                }
                Ok(n) => match self.dec.push(&buf[..n]) {
                    Ok(f) => frames.extend(f),
                    Err(_) => {
                        eof = true;
                        break;
                    }
                },
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        for f in frames {
            if self.sock.is_none() {
                break;
            }
            match f {
                Frame::Started => {}
                Frame::Output(b) => self.output(&b),
                Frame::Exit(c) => {
                    self.flush();
                    self.queued.push(Got::End(Some(c)));
                    self.sock = None;
                }
                Frame::Refused(r) => {
                    self.sock = None;
                    self.refused(r);
                }
            }
        }
        if eof && self.sock.take().is_some() {
            self.flush();
            self.queued.push(Got::End(None));
        }
        self.take_queued()
    }

    fn refused(&mut self, r: Refusal) {
        match r {
            Refusal::Password => self.queued.push(Got::Ask { wrong: false }),
            Refusal::Wrong => self.queued.push(Got::Ask { wrong: true }),
            r => {
                self.queued.push(Got::Line(r.say()));
                self.queued.push(Got::End(Some(r.code())));
            }
        }
    }

    fn output(&mut self, b: &[u8]) {
        for &c in b {
            if c == b'\n' {
                self.flush();
            } else {
                self.line.push(c);
                if self.line.len() >= MAX_LINE {
                    self.flush();
                }
            }
        }
    }

    fn flush(&mut self) {
        if self.line.is_empty() {
            return;
        }
        let l = String::from_utf8_lossy(&self.line).into_owned();
        self.line.clear();
        self.queued.push(Got::Line(l));
    }
}

/// Connects and sends the request. A missing socket means Kali isn't
/// there; a refused one is the sandbox's stand-in, put there while the app
/// lacks the grant.
fn connect(path: &Path, req: &Request, password: &[u8]) -> Result<UnixStream, Refusal> {
    req.check().map_err(Refusal::Failed)?;
    let s = UnixStream::connect(path).map_err(|e| match e.kind() {
        ErrorKind::NotFound => Refusal::NoKali,
        ErrorKind::ConnectionRefused => Refusal::NoGrant,
        _ => Refusal::Failed(gh0st_core::i18n::tr_arg(
            "Network tools: {error}",
            "{error}",
            e,
        )),
    })?;
    let mut r = req.clone();
    r.password = password.to_vec();
    let mut bytes = r.encode();
    r.password.fill(0);
    let sent = send_all(&s, &bytes);
    bytes.fill(0);
    sent.map_err(|e| {
        Refusal::Failed(gh0st_core::i18n::tr_arg(
            "Network tools: {error}",
            "{error}",
            e,
        ))
    })?;
    s.set_nonblocking(true).map_err(|e| {
        Refusal::Failed(gh0st_core::i18n::tr_arg(
            "Network tools: {error}",
            "{error}",
            e,
        ))
    })?;
    Ok(s)
}

/// Writes all of `b`. Without SIGPIPE: a C or C++ app keeps its default,
/// which a helper that hung up early would turn into the app's death.
fn send_all(s: &UnixStream, mut b: &[u8]) -> std::io::Result<()> {
    #[cfg(target_os = "linux")]
    let flags = libc::MSG_NOSIGNAL;
    #[cfg(not(target_os = "linux"))]
    let flags = 0;
    while !b.is_empty() {
        // SAFETY: sends from a live buffer on our own socket.
        let n = unsafe { libc::send(s.as_raw_fd(), b.as_ptr().cast(), b.len(), flags) };
        if n < 0 {
            let e = std::io::Error::last_os_error();
            if e.kind() == ErrorKind::Interrupted {
                continue;
            }
            return Err(e);
        }
        b = &b[n as usize..];
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::os::unix::net::UnixListener;

    fn req() -> Request {
        Request {
            password: Vec::new(),
            iface: None,
            monitor: false,
            argv: vec!["nmap".into(), "-sn".into(), "10.0.0.0/24".into()],
        }
    }

    fn sock(name: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("gh0st-nt-{name}-{}", std::process::id()));
        let _ = std::fs::remove_file(&p);
        p
    }

    fn pump(t: &mut Tool) -> Vec<Got> {
        let mut out = t.take_queued();
        for _ in 0..500 {
            out.extend(t.read());
            if out.iter().any(|g| !matches!(g, Got::Line(_))) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        out
    }

    #[test]
    fn a_missing_socket_is_no_kali() {
        let mut t = Tool::start(1, 0, Path::new("/nonexistent/gh0st"), req());
        assert_eq!(t.fd(), None);
        assert_eq!(
            t.take_queued(),
            [
                Got::Line(Refusal::NoKali.say()),
                Got::End(Some(Refusal::NoKali.code()))
            ]
        );
    }

    #[test]
    fn lines_come_whole_across_frames_then_the_code() {
        let p = sock("lines");
        let l = UnixListener::bind(&p).unwrap();
        let server = std::thread::spawn(move || {
            let (mut c, _) = l.accept().unwrap();
            let mut got = Vec::new();
            let mut buf = [0u8; 4096];
            let req = loop {
                let n = c.read(&mut buf).unwrap();
                got.extend_from_slice(&buf[..n]);
                if let Ok(Some(r)) = Request::decode(&got) {
                    break r;
                }
            };
            for f in [
                Frame::Started,
                Frame::Output(b"one\ntw".to_vec()),
                Frame::Output(b"o\nthree".to_vec()),
                Frame::Exit(3),
            ] {
                c.write_all(&f.encode()).unwrap();
            }
            req
        });
        let mut t = Tool::start(1, 0, &p, req());
        let got = pump(&mut t);
        assert_eq!(server.join().unwrap(), req());
        assert_eq!(
            got,
            [
                Got::Line("one".into()),
                Got::Line("two".into()),
                Got::Line("three".into()),
                Got::End(Some(3)),
            ]
        );
        assert_eq!(t.fd(), None);
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn a_password_refusal_asks_and_a_resend_carries_it() {
        let p = sock("ask");
        let l = UnixListener::bind(&p).unwrap();
        let server = std::thread::spawn(move || {
            let mut seen = Vec::new();
            for answer in [Frame::Refused(Refusal::Password), Frame::Exit(0)] {
                let (mut c, _) = l.accept().unwrap();
                let mut got = Vec::new();
                let mut buf = [0u8; 4096];
                let r = loop {
                    let n = c.read(&mut buf).unwrap();
                    got.extend_from_slice(&buf[..n]);
                    if let Ok(Some(r)) = Request::decode(&got) {
                        break r;
                    }
                };
                seen.push(r.password);
                c.write_all(&answer.encode()).unwrap();
            }
            seen
        });
        let mut t = Tool::start(1, 0, &p, req());
        assert_eq!(pump(&mut t), [Got::Ask { wrong: false }]);
        t.send(&p, b"hunter2");
        assert_eq!(pump(&mut t), [Got::End(Some(0))]);
        assert_eq!(server.join().unwrap(), [b"".to_vec(), b"hunter2".to_vec()]);
        let _ = std::fs::remove_file(&p);
    }
}
