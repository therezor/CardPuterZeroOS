//! `gh0st-helper net-tool`: one Network tool for one app (docs/kali.md).
//! systemd starts it as root for each connection to
//! `gh0st_core::nettools::SOCKET`, the connection on stdin and stdout.
//!
//! The caller is named by its cgroup, through a pidfd so a reused pid
//! can't stand in. It must be the device user, in an app the user
//! granted, asking for a listed tool, with the password (or within the
//! grace of an earlier one). The tool then runs in the Kali rootfs, sealed
//! read-only and nosuid, as the device user holding `CAP_NET_RAW` and
//! `CAP_NET_ADMIN` and nothing else. It sees `/data`, the app's folder
//! under `~/.local/share/net-tools`, and no other part of home.
#![cfg_attr(not(target_os = "linux"), allow(dead_code, unused_imports))]

use super::{Paths, caps, ns, radio};
use gh0st_core::nettools::{self, Frame, Refusal, Request};
use std::io::Write;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::path::{Path, PathBuf};

const USER_UID: u32 = 1000;
const SO_PEERPIDFD: libc::c_int = 77;
/// The whole request must arrive within this.
const REQUEST_MS: u64 = 10_000;
/// A tool asked to stop gets this long to save what it holds, then dies.
const STOP_MS: u64 = 2_000;
/// Host nodes a tool gets, and whether it may write them.
const DEVICES: [(&str, bool); 6] = [
    ("/dev/null", true),
    ("/dev/zero", true),
    ("/dev/urandom", true),
    ("/dev/random", true),
    ("/dev/net/tun", true),
    ("/dev/rfkill", false),
];

fn send(f: &Frame) -> bool {
    let mut out = std::io::stdout().lock();
    out.write_all(&f.encode()).and_then(|_| out.flush()).is_ok()
}

fn refuse(r: Refusal) -> i32 {
    send(&Frame::Refused(r));
    0
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn peer(_: RawFd) -> Option<(i32, u32, Option<OwnedFd>)> {
    None
}

/// The peer's pid and uid, and a pidfd for it.
#[cfg(target_os = "linux")]
pub(crate) fn peer(fd: RawFd) -> Option<(i32, u32, Option<OwnedFd>)> {
    let mut cred = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: getsockopt fills a ucred of the size given.
    let r = unsafe {
        libc::getsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut cred as *mut libc::ucred).cast(),
            &mut len,
        )
    };
    if r != 0 || cred.pid <= 0 {
        return None;
    }
    let mut pidfd: libc::c_int = -1;
    let mut len = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
    // SAFETY: getsockopt fills an int of the size given.
    let r = unsafe {
        libc::getsockopt(
            fd,
            libc::SOL_SOCKET,
            SO_PEERPIDFD,
            (&mut pidfd as *mut libc::c_int).cast(),
            &mut len,
        )
    };
    let pidfd = if r == 0 && pidfd >= 0 {
        // SAFETY: the kernel just gave us this fd.
        Some(unsafe { OwnedFd::from_raw_fd(pidfd) })
    } else {
        gh0st_core::ident::pidfd_open(cred.pid as u32)
    };
    Some((cred.pid, cred.uid, pidfd))
}

fn read_request(fd: RawFd) -> Option<Request> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let end = std::time::Instant::now() + std::time::Duration::from_millis(REQUEST_MS);
    loop {
        let left = end.saturating_duration_since(std::time::Instant::now());
        let mut p = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one pollfd.
        if left.is_zero() || unsafe { libc::poll(&mut p, 1, left.as_millis() as i32) } != 1 {
            gh0st_core::password::wipe(&mut buf);
            return None;
        }
        // SAFETY: reads into a live buffer.
        let n = unsafe { libc::read(fd, chunk.as_mut_ptr().cast(), chunk.len()) };
        if n <= 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n as usize]);
        match Request::decode(&buf) {
            Ok(Some(r)) => {
                gh0st_core::password::wipe(&mut buf);
                return Some(r);
            }
            Ok(None) => {}
            Err(_) => return None,
        }
    }
}

/// Undoes what helpers that died left behind.
pub fn tidy() {
    let alive = |pid: u32| Path::new(&format!("/proc/{pid}")).exists();
    for f in radio::stale(Path::new(nettools::JOBS), &alive) {
        if let Some(u) = std::fs::read_to_string(&f)
            .ok()
            .and_then(|t| radio::Undo::parse(&t))
        {
            radio::undo(&radio::run_real, &u);
        }
        let _ = std::fs::remove_file(f);
    }
}

pub fn serve() -> i32 {
    // systemd passes the connection as fd 3 too: the tool must not get it.
    cloexec_from(3);
    tidy();
    let Some((pid, uid, Some(pidfd))) = peer(0) else {
        return refuse(Refusal::Failed("No caller".into()));
    };
    if uid != USER_UID {
        return refuse(Refusal::Failed("Not the device user".into()));
    }
    let alive = || gh0st_core::ident::alive(&pidfd);
    let Some(who) = gh0st_core::ident::of_pid(pid as u32, Some(&pidfd)) else {
        return refuse(Refusal::Failed("The caller is gone".into()));
    };
    // Before the request: an app without the grant can't hold a helper.
    let stem = who.app;
    if stem.starts_with("exe:") || !nettools::granted(&stem) {
        return refuse(Refusal::NoGrant);
    }
    let Some(mut req) = read_request(0) else {
        return 1;
    };
    let p = Paths::new();
    // Taken before the rootfs is checked: a remove holds it exclusive.
    let Ok(Some(_held)) = super::lock(&p, super::Hold::Shared) else {
        gh0st_core::password::wipe(&mut req.password);
        return refuse(Refusal::Failed("Kali is busy".into()));
    };
    if !p.installed() {
        gh0st_core::password::wipe(&mut req.password);
        return refuse(Refusal::NoKali);
    }
    let list = std::fs::read_to_string(nettools::TOOLS).unwrap_or_default();
    let Some(path) = nettools::tool_path(&list, &req.argv[0]) else {
        gh0st_core::password::wipe(&mut req.password);
        return refuse(Refusal::NotListed);
    };
    if !p.root.join(path.trim_start_matches('/')).is_file() {
        gh0st_core::password::wipe(&mut req.password);
        return refuse(Refusal::Failed(format!(
            "{} isn't installed in Kali. Install it in the Terminal, in Kali, with apt",
            req.argv[0]
        )));
    }
    match crate::auth::check_peer(USER_UID, pid, std::mem::take(&mut req.password), &alive) {
        crate::auth::Auth::Ok => {}
        crate::auth::Auth::Required => return refuse(Refusal::Password),
        crate::auth::Auth::Wrong => return refuse(Refusal::Wrong),
        crate::auth::Auth::Locked(s) => return refuse(Refusal::Locked(s)),
        crate::auth::Auth::Failed(e) => return refuse(Refusal::Failed(e)),
    }
    match run_job(&p, &stem, &req, &path, pidfd.as_raw_fd()) {
        Ok(code) => {
            send(&Frame::Exit(code));
            0
        }
        Err(r) => refuse(r),
    }
}

/// Marks every fd from `low` up close-on-exec.
pub(crate) fn cloexec_from(low: u32) {
    #[cfg(target_os = "linux")]
    // SAFETY: close_range with CLOSE_RANGE_CLOEXEC only sets flags.
    unsafe {
        libc::syscall(
            libc::SYS_close_range,
            low,
            u32::MAX,
            libc::CLOSE_RANGE_CLOEXEC,
        )
    };
    #[cfg(not(target_os = "linux"))]
    let _ = low;
}

fn run_job(
    p: &Paths,
    stem: &str,
    req: &Request,
    path: &str,
    caller: RawFd,
) -> Result<i32, Refusal> {
    let fail = |e: std::io::Error| Refusal::Failed(e.to_string());
    std::fs::DirBuilder::new()
        .recursive(true)
        .create(nettools::JOBS)
        .map_err(fail)?;
    // SAFETY: getpid has no failure mode.
    let job = Path::new(nettools::JOBS).join(unsafe { libc::getpid() }.to_string());
    let mark = format!("app {stem}\ntool {}\n", req.argv[0]);
    gh0st_core::config::write_atomic(&job, mark.as_bytes()).map_err(fail)?;
    let mut undo = None;
    let r = (|| {
        if let Some(iface) = &req.iface {
            let (u, r) = radio::prepare(
                &radio::run_real,
                Path::new("/sys"),
                iface,
                req.monitor,
                &job,
            );
            undo = Some(u);
            r?;
        }
        if !send(&Frame::Started) {
            return Ok(1);
        }
        spawn_and_relay(p, stem, req, path, caller).map_err(fail)
    })();
    if let Some(u) = &undo {
        radio::undo(&radio::run_real, u);
    }
    let _ = std::fs::remove_file(&job);
    r
}

/// The app's folder for what its tools write, opened without following a
/// link at any step: the user owns home, root binds this into the tool.
/// Opened in the tool's own mount namespace: a bind can't take a mount
/// from another one.
fn user_dir(stem: &str) -> std::io::Result<OwnedFd> {
    use std::ffi::CString;
    let home = super::home().ok_or_else(|| std::io::Error::other("no home"))?;
    let open = |at: RawFd, name: &str| -> std::io::Result<OwnedFd> {
        let c = CString::new(name)?;
        let flags = libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_RDONLY;
        // SAFETY: openat with a NUL-terminated name.
        let fd = unsafe { libc::openat(at, c.as_ptr(), flags) };
        if fd < 0 {
            Err(std::io::Error::last_os_error())
        } else {
            // SAFETY: a fresh fd we own.
            Ok(unsafe { OwnedFd::from_raw_fd(fd) })
        }
    };
    let mut dir = open(libc::AT_FDCWD, &home.to_string_lossy())?;
    for part in nettools::DATA.split('/').chain(std::iter::once(stem)) {
        let c = CString::new(part)?;
        // SAFETY: mkdirat with a NUL-terminated name; EEXIST is fine.
        let made = unsafe { libc::mkdirat(dir.as_raw_fd(), c.as_ptr(), 0o700) } == 0;
        dir = open(dir.as_raw_fd(), part)?;
        if made {
            // SAFETY: fchown on the folder opened, never on a name.
            unsafe { libc::fchown(dir.as_raw_fd(), USER_UID, USER_UID) };
        }
    }
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    // SAFETY: fstat on our fd into a zeroed stat.
    if unsafe { libc::fstat(dir.as_raw_fd(), &mut st) } != 0 || st.st_uid != USER_UID {
        return Err(std::io::Error::other("the tool folder isn't the user's"));
    }
    Ok(dir)
}

fn host_devices() -> Vec<(PathBuf, bool)> {
    DEVICES
        .iter()
        .filter(|(n, _)| Path::new(n).exists())
        .map(|(n, w)| (PathBuf::from(n), *w))
        .collect()
}

#[cfg(target_os = "linux")]
fn spawn_and_relay(
    p: &Paths,
    stem: &str,
    req: &Request,
    path: &str,
    caller: RawFd,
) -> std::io::Result<i32> {
    let mut fds = [0; 2];
    // SAFETY: a two-int array for pipe2.
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: both ends are fresh and ours.
    let (rd, wr) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
    let resolv = std::fs::canonicalize("/etc/resolv.conf").ok();
    let view = View {
        root: p.root.clone(),
        stem: stem.to_string(),
        resolv,
        devices: host_devices(),
    };
    let last = caps::last_cap();
    let path = path.to_string();
    let argv = req.argv.clone();
    // SAFETY: fork in a single-threaded process.
    let child = unsafe { libc::fork() };
    if child < 0 {
        return Err(std::io::Error::last_os_error());
    }
    if child == 0 {
        drop(rd);
        // SAFETY: dup2 onto stdout and stderr, both ours after fork; a
        // group of our own, so a stop reaches the tool and what it forks.
        unsafe {
            libc::dup2(wr.as_raw_fd(), 1);
            libc::dup2(wr.as_raw_fd(), 2);
            libc::setpgid(0, 0);
        }
        ns::die_with_parent();
        std::process::exit(tool_session(&view, &path, &argv, last));
    }
    // SAFETY: as in the child; whichever runs first makes the group.
    unsafe { libc::setpgid(child, child) };
    drop(wr);
    relay(rd, child, caller)
}

/// What the tool's PID 1 builds its view from.
struct View {
    root: PathBuf,
    stem: String,
    resolv: Option<PathBuf>,
    devices: Vec<(PathBuf, bool)>,
}

/// In the child: new namespaces, then PID 1, which seals the view and runs
/// the tool as the device user with the two caps.
#[cfg(target_os = "linux")]
fn tool_session(view: &View, path: &str, argv: &[String], last: u32) -> i32 {
    // A stop is for the tool: this process and PID 1 outlive it to reap
    // it. A handler, unlike SIG_IGN, ends at the tool's exec.
    extern "C" fn ignore(_: libc::c_int) {}
    // SAFETY: a zeroed sigaction with a handler that does nothing.
    unsafe {
        let mut sa: libc::sigaction = std::mem::zeroed();
        sa.sa_sigaction = ignore as extern "C" fn(libc::c_int) as libc::sighandler_t;
        sa.sa_flags = libc::SA_RESTART;
        libc::sigaction(libc::SIGTERM, &sa, std::ptr::null_mut());
    }
    if let Err(e) = ns::unshare() {
        eprintln!("net-tool: namespaces: {e}");
        return 1;
    }
    // SAFETY: fork in a single-threaded process.
    match unsafe { libc::fork() } {
        -1 => 1,
        0 => {
            ns::die_with_parent();
            let data = match user_dir(&view.stem) {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("net-tool: the tool folder: {e}");
                    std::process::exit(1);
                }
            };
            let src = PathBuf::from(format!("/proc/self/fd/{}", data.as_raw_fd()));
            let plan = ns::tool_plan(&view.root, &src, view.resolv.as_deref(), &view.devices);
            if let Err(e) = ns::enter(&plan, Path::new("/data")) {
                eprintln!("net-tool: {e}");
                std::process::exit(1);
            }
            std::process::exit(exec_tool(path, argv, last));
        }
        pid1 => super::wait(pid1),
    }
}

#[cfg(target_os = "linux")]
fn exec_tool(path: &str, argv: &[String], last: u32) -> i32 {
    use std::os::unix::process::CommandExt;
    let mut c = std::process::Command::new(path);
    c.arg0(&argv[0])
        .args(&argv[1..])
        .env_clear()
        // Not /data: what a tool loads from HOME stays out of reach.
        .env("HOME", "/tmp")
        // A live tshark spools its capture here: on the card, not in the
        // capped /tmp, which is RAM.
        .env("TMPDIR", "/data")
        .env("USER", "kali")
        .env("LANG", "C.UTF-8")
        .env("TERM", "dumb")
        .env("PATH", "/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin")
        // nmap checks getuid() unless told it holds the caps.
        .env("NMAP_PRIVILEGED", "1")
        .current_dir("/data")
        .stdin(std::process::Stdio::null());
    // SAFETY: drop_to makes syscalls only, without allocating.
    unsafe {
        c.pre_exec(move || caps::drop_to(USER_UID, USER_UID, last));
    }
    let mut child = match c.spawn() {
        Ok(ch) => ch,
        Err(e) => {
            eprintln!("net-tool: {}: {e}", argv[0]);
            return 127;
        }
    };
    // PID 1 reaps what the tool leaves; the tool's end is the job's.
    let id = child.id() as libc::pid_t;
    loop {
        let mut st = 0;
        // SAFETY: waitpid on any child with a valid status pointer.
        let r = unsafe { libc::waitpid(-1, &mut st, 0) };
        if r == id {
            let _ = child.try_wait();
            return super::decode(st);
        }
        if r == -1 && std::io::Error::last_os_error().raw_os_error() != Some(libc::EINTR) {
            return 1;
        }
    }
}

/// Output to the app, a frame at a time, until the tool ends or the app
/// hangs up. A gone app ends the tool: its pidfd turns readable.
#[cfg(target_os = "linux")]
fn relay(rd: OwnedFd, child: libc::pid_t, caller: RawFd) -> std::io::Result<i32> {
    let mut buf = vec![0u8; nettools::MAX_CHUNK];
    let mut open = true;
    while open {
        let mut p = [
            libc::pollfd {
                fd: rd.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: 0,
                events: libc::POLLRDHUP,
                revents: 0,
            },
            libc::pollfd {
                fd: caller,
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        // SAFETY: three pollfds.
        let n = unsafe { libc::poll(p.as_mut_ptr(), 3, -1) };
        if n < 0 {
            if std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            break;
        }
        let gone = p[1].revents & (libc::POLLRDHUP | libc::POLLHUP | libc::POLLERR) != 0
            || p[2].revents != 0;
        if gone {
            stop(&rd, child, &mut buf);
            open = false;
            continue;
        }
        if p[0].revents != 0 {
            // SAFETY: reads into a live buffer.
            let r = unsafe { libc::read(rd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
            if r <= 0 {
                open = false;
            } else if !send(&Frame::Output(buf[..r as usize].to_vec())) {
                stop(&rd, child, &mut buf);
                open = false;
            }
        }
    }
    Ok(super::wait(child))
}

/// Asks the tool to stop, so it saves its capture, and kills its whole
/// group if it is still there after [`STOP_MS`].
/// Its output is read and dropped meanwhile: a full pipe would hold it.
#[cfg(target_os = "linux")]
fn stop(rd: &OwnedFd, child: libc::pid_t, buf: &mut [u8]) {
    // SAFETY: signals to our own child's group.
    unsafe { libc::kill(-child, libc::SIGTERM) };
    let end = std::time::Instant::now() + std::time::Duration::from_millis(STOP_MS);
    loop {
        let left = end.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            break;
        }
        let mut p = libc::pollfd {
            fd: rd.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one pollfd.
        let n = unsafe { libc::poll(&mut p, 1, left.as_millis() as libc::c_int) };
        if n < 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
            continue;
        }
        if n <= 0 {
            break;
        }
        // SAFETY: reads into a live buffer.
        let r = unsafe { libc::read(rd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
        if r <= 0 {
            // Every end of the pipe is shut: the tool is gone.
            return;
        }
    }
    // SAFETY: as above. PID 1 among them takes its namespace down too.
    unsafe { libc::kill(-child, libc::SIGKILL) };
}

#[cfg(not(target_os = "linux"))]
fn spawn_and_relay(_: &Paths, _: &str, _: &Request, _: &str, _: RawFd) -> std::io::Result<i32> {
    Err(std::io::ErrorKind::Unsupported.into())
}
