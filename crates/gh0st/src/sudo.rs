//! `sudo` for an app granted Root access (`gh0st_core::root`). The sandbox
//! binds this binary over the real sudo, which raises nothing there. It
//! sends the command and its stdin, stdout and stderr to root's helper,
//! then exits as the command did. The password is the shell's to ask.

use std::ffi::OsString;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::net::UnixStream;

use gh0st_core::root::{self, Action, Reply, Request};

pub fn main(args: impl Iterator<Item = OsString>) -> i32 {
    let args: Vec<Vec<u8>> = args.map(OsString::into_vec).collect();
    let s = match root::parse(&args) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("sudo: {e}");
            return 1;
        }
    };
    let argv = match s.action {
        Action::Version => {
            println!("Sudo version 1.9 (Gh0st OS Root access)");
            return 0;
        }
        Action::Help => {
            println!("usage: sudo [-nEkKv] [-u root] [-D dir] [VAR=value] command [arg ...]");
            return 0;
        }
        Action::Forget => return 0,
        Action::Validate | Action::List => vec![b"true".to_vec()],
        Action::Run(ref argv) => argv.clone(),
    };
    // SAFETY: geteuid has no failure mode.
    if unsafe { libc::geteuid() } == 0 {
        // Root already: a command run as root that calls sudo itself.
        return as_root(&argv, &set_env(&s), s.cwd.as_deref());
    }
    let cwd = s
        .cwd
        .clone()
        .or_else(|| {
            std::env::current_dir()
                .ok()
                .map(|d| d.into_os_string().into_vec())
        })
        .unwrap_or_else(|| b"/".to_vec());
    let req = Request {
        keep_env: s.keep_env,
        cwd,
        argv,
        env: std::env::vars_os()
            .take(500)
            .map(|(k, v)| {
                let mut kv = k.into_vec();
                kv.push(b'=');
                kv.extend(v.into_vec());
                kv
            })
            .filter(|kv| !kv.contains(&0) && kv.len() < 32 << 10)
            .collect(),
        set: s.env.clone(),
    };
    if let Err(e) = req.check() {
        eprintln!("sudo: {e}");
        return 1;
    }
    let code = match ask(&req) {
        Ok(c) => {
            // Asked and allowed: its notice is old news.
            let _ =
                gh0st_core::notify::remove(&gh0st_core::notify::user_dir(), "sudo", "root-asked");
            c
        }
        Err(Refused::NoGrant) => {
            eprintln!("sudo: Root access is off for this app: Settings > Apps");
            tell_user();
            return 1;
        }
        Err(Refused::Said(e)) => {
            eprintln!("sudo: {e}");
            return 1;
        }
    };
    if s.action == Action::List && code == 0 {
        println!("User may run the following commands as root, after the password:");
        println!("    (root) ALL");
    }
    code
}

/// `NAME=VALUE` from the command line, split.
fn set_env(s: &root::Sudo) -> Vec<(Vec<u8>, Vec<u8>)> {
    s.env
        .iter()
        .filter_map(|v| {
            let eq = v.iter().position(|&b| b == b'=')?;
            Some((v[..eq].to_vec(), v[eq + 1..].to_vec()))
        })
        .collect()
}

/// Runs the command here: we are root, so sudo has nothing to ask.
fn as_root(argv: &[Vec<u8>], set: &[(Vec<u8>, Vec<u8>)], cwd: Option<&[u8]>) -> i32 {
    use std::os::unix::process::CommandExt;
    let mut c = std::process::Command::new(std::ffi::OsStr::from_bytes(&argv[0]));
    c.args(argv[1..].iter().map(|a| std::ffi::OsStr::from_bytes(a)));
    for (k, v) in set {
        c.env(
            std::ffi::OsStr::from_bytes(k),
            std::ffi::OsStr::from_bytes(v),
        );
    }
    if let Some(d) = cwd {
        c.current_dir(std::ffi::OsStr::from_bytes(d));
    }
    let e = c.exec();
    eprintln!("sudo: {}: {e}", String::from_utf8_lossy(&argv[0]));
    if e.kind() == std::io::ErrorKind::NotFound {
        127
    } else {
        126
    }
}

/// An fd we hold open, or /dev/null in its place: the helper wants three.
fn std_fd(fd: RawFd) -> Option<OwnedFd> {
    // SAFETY: F_GETFD only reads the fd's flags.
    if unsafe { libc::fcntl(fd, libc::F_GETFD) } >= 0 {
        return None;
    }
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/null")
        .ok()
        .map(OwnedFd::from)
}

enum Refused {
    /// The socket is hidden: the user hasn't granted it.
    NoGrant,
    Said(String),
}

impl From<String> for Refused {
    fn from(s: String) -> Refused {
        Refused::Said(s)
    }
}

/// A notice from the app, which its sandbox files as its own (the shell
/// names it by its folder): it asked for root, and where the switch is.
/// Once a run: a mark in the runtime folder, the sandbox's own tmpfs,
/// keeps an app that tries in a loop from posting it again.
fn tell_user() {
    let Some(run) = std::env::var_os("XDG_RUNTIME_DIR") else {
        return;
    };
    let first = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(std::path::Path::new(&run).join(".gh0st-root-asked"))
        .is_ok();
    if !first {
        return;
    }
    let n = gh0st_core::notify::Notice {
        app: "sudo".into(),
        tag: "root-asked".into(),
        title: "Asked to run as root".into(),
        body: "Root access in Settings > Apps lets it, after your password. Only if you trust it."
            .into(),
        tone: gh0st_core::notify::Tone::Warning,
        time: gh0st_core::notify::now_secs(),
        ..Default::default()
    };
    let _ = gh0st_core::notify::post(&gh0st_core::notify::user_dir(), &n);
}

fn ask(req: &Request) -> Result<i32, Refused> {
    let mut sock = UnixStream::connect(root::SOCKET).map_err(|e| match e.kind() {
        // /dev/null over the path refuses; no path at all is not found.
        std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused => Refused::NoGrant,
        _ => Refused::Said(format!("root's helper: {e}")),
    })?;
    let stand_ins: Vec<Option<OwnedFd>> = (0..3).map(std_fd).collect();
    let fds: Vec<RawFd> = stand_ins
        .iter()
        .enumerate()
        .map(|(i, s)| s.as_ref().map_or(i as RawFd, |f| f.as_raw_fd()))
        .collect();
    let body = req.encode();
    let sent = gh0st_core::fdpass::send_fds(sock.as_raw_fd(), &body, &fds)
        .map_err(|e| format!("root's helper: {e}"))?;
    sock.write_all(&body[sent..])
        .map_err(|e| format!("root's helper: {e}"))?;
    drop(stand_ins);
    // One line back, when the command ends. A signal that ends us closes
    // the socket, and the helper stops the command.
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        match sock.read(&mut byte) {
            Ok(0) => break,
            Ok(_) if byte[0] == b'\n' => break,
            Ok(_) if line.len() < 1024 => line.push(byte[0]),
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(format!("root's helper: {e}").into()),
        }
    }
    match Reply::parse(&String::from_utf8_lossy(&line)) {
        Some(Reply::Exit(c)) => Ok(c),
        Some(Reply::Refused(why)) => Err(Refused::Said(why)),
        None => Err(Refused::Said("root's helper went away".into())),
    }
}
