//! `gh0st-helper root-run`: one sudo of an app (`gh0st_core::root`,
//! docs/isolation.md). systemd starts it as root for each connection to
//! `root::SOCKET`, the connection on stdin and stdout.
//!
//! The caller is named by its cgroup, through a pidfd so a reused pid can't
//! stand in. It must be the device user, in an app not ours that the user
//! hasn't blocked. The shell asks for the password on its own screen and
//! sends it here, so no app sees it; a right one holds for 5 minutes of
//! quiet for that run of that app. Three noes in a run and its sudo is
//! refused unasked until the app opens again. The command then runs as root in the app's own mount, PID,
//! network, IPC and UTS namespaces, and its cgroup: it sees what the app
//! sees, its keyboard included, and goes when the app goes.
#![cfg_attr(not(target_os = "linux"), allow(dead_code, unused_imports))]

use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use gh0st_core::root::{self, Ask, Reply, Request};

const USER_UID: u32 = 1000;
/// The whole request must arrive within this.
const REQUEST_MS: u64 = 10_000;
/// The user gets this long to answer the prompt.
const ANSWER_MS: u64 = 5 * 60_000;
/// Tries at the password per sudo, as sudo gives.
const TRIES: u32 = 3;
/// A command asked to stop gets this long, then dies.
const STOP_MS: u64 = 2_000;
/// A right password holds this long after the last command it ran.
const GRACE_SECS: u64 = 300;
/// One line per run that asked, while it lives.
const RUNS: &str = "/run/gh0st-helper/root-runs";
const MAX_RUNS: usize = 64;
/// After this many noes in one run, its sudo is refused unasked.
const MAX_NOES: u32 = 3;
/// The caller shut its end: Linux says so apart from a hang-up.
#[cfg(target_os = "linux")]
const RDHUP: libc::c_short = libc::POLLRDHUP;
#[cfg(not(target_os = "linux"))]
const RDHUP: libc::c_short = libc::POLLHUP;

fn reply(r: &Reply) -> i32 {
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(r.line().as_bytes()).and_then(|_| out.flush());
    match r {
        Reply::Exit(_) => 0,
        Reply::Refused(_) => 1,
    }
}

fn refuse(why: impl Into<String>) -> i32 {
    reply(&Reply::Refused(why.into()))
}

/// One run of one app: the PID namespace its sandbox made, that
/// namespace's first process, and the cgroup the shell made. A new run is
/// asked again. The kernel reuses a namespace's inode and the shell may
/// reuse a cgroup, but a process's pid and start time name it for the boot.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Run {
    stem: String,
    pidns: u64,
    /// The process heading the run as the host sees it: `PID:START`
    /// ([`run_head`]).
    init: String,
    cgroup: String,
}

/// What the helper keeps of one run: the last time a right password or
/// the command it allowed was seen, and how often the user said no.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Record {
    run: Run,
    /// A right password holds until this plus [`GRACE_SECS`].
    ok_at: Option<u64>,
    noes: u32,
}

fn parse_runs(text: &str) -> Vec<Record> {
    text.lines()
        .filter_map(|l| {
            let mut f = l.split(' ');
            let stem = f.next()?.to_string();
            let pidns = f.next()?.parse().ok()?;
            let init = f.next()?.to_string();
            let ok_at = match f.next()? {
                "-" => None,
                t => Some(t.parse().ok()?),
            };
            let noes = f.next()?.parse().ok()?;
            let cgroup = f.next()?.to_string();
            gh0st_core::unsandboxed::is_stem(&stem).then_some(Record {
                run: Run {
                    stem,
                    pidns,
                    init,
                    cgroup,
                },
                ok_at,
                noes,
            })
        })
        .collect()
}

fn format_runs(rs: &[Record]) -> String {
    rs.iter()
        .map(|g| {
            let r = &g.run;
            let at = g.ok_at.map_or("-".to_string(), |t| t.to_string());
            format!(
                "{} {} {} {at} {} {}\n",
                r.stem, r.pidns, r.init, g.noes, r.cgroup
            )
        })
        .collect()
}

/// Drops the runs that ended and the graces that ran out.
fn prune(rs: &mut Vec<Record>, alive: &dyn Fn(&Run) -> bool, now: u64) {
    rs.retain(|g| alive(&g.run));
    for g in rs.iter_mut() {
        if g.ok_at.is_some_and(|t| now < t || now - t >= GRACE_SECS) {
            g.ok_at = None;
        }
    }
    // A bound, should runs pile up: the oldest go first.
    let over = rs.len().saturating_sub(MAX_RUNS);
    rs.drain(..over);
}

/// Whether `run` holds a grace at `now`, which then starts again.
fn take_grace(rs: &mut [Record], run: &Run, now: u64) -> bool {
    match rs.iter_mut().find(|g| &g.run == run && g.ok_at.is_some()) {
        Some(g) => {
            g.ok_at = Some(now);
            true
        }
        None => false,
    }
}

/// The noes `run` has had so far: a sudo notes them as it arrives.
fn noes_of(rs: &[Record], run: &Run) -> u32 {
    rs.iter().find(|g| &g.run == run).map_or(0, |g| g.noes)
}

/// Before asking: Err when the user said no too often this run, or said
/// no while this sudo waited behind another (`seen` noes when it came).
fn before_ask(rs: &mut Vec<Record>, run: &Run, seen: u32) -> Result<(), String> {
    match rs.iter().find(|g| &g.run == run) {
        Some(g) if g.noes >= MAX_NOES => Err(format!(
            "you said no {MAX_NOES} times: open the app again to be asked"
        )),
        Some(g) if g.noes > seen => Err("the user said no".into()),
        Some(_) => Ok(()),
        None => {
            rs.push(Record {
                run: run.clone(),
                ok_at: None,
                noes: 0,
            });
            Ok(())
        }
    }
}

/// What came of one ask.
#[derive(Debug, PartialEq, Eq)]
enum Asked {
    Yes,
    /// The user's no, wrong passwords or silence: it counts.
    No(String),
    /// Nobody could be asked: the screen is locked, or another app is in
    /// front. It doesn't count.
    Busy(String),
}

fn after_ask(rs: &mut [Record], run: &Run, a: &Asked, now: u64) {
    let Some(g) = rs.iter_mut().find(|g| &g.run == run) else {
        return;
    };
    match a {
        Asked::Yes => g.ok_at = Some(now),
        Asked::No(_) => g.noes += 1,
        Asked::Busy(_) => {}
    }
}

/// Whether the process heading `run` still lives.
fn run_alive(run: &Run) -> bool {
    let Some((pid, start)) = run.init.split_once(':') else {
        return false;
    };
    std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .ok()
        .and_then(|s| start_time(&s))
        .is_some_and(|t| t.to_string() == start)
}

/// Reads, changes and writes the runs file under its lock.
fn with_runs<T>(f: impl FnOnce(&mut Vec<Record>) -> T) -> std::io::Result<T> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create("/run/gh0st-helper")?;
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(RUNS)?;
    // SAFETY: flock on our own fd.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    let mut text = String::new();
    file.read_to_string(&mut text)?;
    let mut rs = parse_runs(&text);
    prune(&mut rs, &run_alive, gh0st_core::password::boottime());
    let out = f(&mut rs);
    file.set_len(0)?;
    std::io::Seek::rewind(&mut file)?;
    file.write_all(format_runs(&rs).as_bytes())?;
    Ok(out)
}

/// Held while a helper checks the grace and asks: released when dropped.
/// None if the lock can't be had, and then the asks may overlap.
fn ask_lock() -> Option<std::fs::File> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create("/run/gh0st-helper")
        .ok()?;
    let f = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open("/run/gh0st-helper/root-ask.lock")
        .ok()?;
    // SAFETY: flock on our own fd; it blocks until the holder is done.
    (unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX) } == 0).then_some(f)
}

/// The run `pid` belongs to.
fn run_of(stem: &str, pid: i32) -> Option<Run> {
    use std::os::unix::fs::MetadataExt;
    let pidns = std::fs::metadata(format!("/proc/{pid}/ns/pid")).ok()?.ino();
    let init = run_head(pid, &proc_of)?;
    let body = std::fs::read_to_string(format!("/proc/{pid}/cgroup")).ok()?;
    let cgroup = body
        .lines()
        .find_map(|l| l.strip_prefix("0::"))?
        .to_string();
    (!cgroup.contains(' ')).then(|| Run {
        stem: stem.to_string(),
        pidns,
        init,
        cgroup,
    })
}

/// What [`run_head`] reads of a process.
struct Proc {
    ppid: i32,
    /// Pid 1 of a PID namespace below the host's.
    ns_init: bool,
    cgroup: String,
    start: u64,
}

fn proc_of(pid: i32) -> Option<Proc> {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    let field = |k: &str| status.lines().find_map(|l| l.strip_prefix(k));
    let ids: Vec<&str> = field("NSpid:")?.split_whitespace().collect();
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let cgroup = std::fs::read_to_string(format!("/proc/{pid}/cgroup")).ok()?;
    Some(Proc {
        ppid: field("PPid:")?.trim().parse().ok()?,
        ns_init: ids.len() > 1 && ids.last() == Some(&"1"),
        cgroup: cgroup
            .lines()
            .find_map(|l| l.strip_prefix("0::"))?
            .to_string(),
        start: start_time(&stat)?,
    })
}

/// `PID:START` of the process that heads `pid`'s run: in a sandbox, pid 1
/// of its PID namespace (an orphan's parent there too); outside one, the
/// topmost of its parents still in its cgroup, which the shell started.
fn run_head(pid: i32, read: &dyn Fn(i32) -> Option<Proc>) -> Option<String> {
    let first = read(pid)?;
    let mut top = (pid, first.start);
    let mut cur = first;
    let mut p = pid;
    for _ in 0..64 {
        if cur.ns_init {
            return Some(format!("{p}:{}", cur.start));
        }
        let up = cur.ppid;
        let parent = (up > 1).then(|| read(up)).flatten();
        match parent {
            Some(pp) if pp.cgroup == cur.cgroup || pp.ns_init => {
                if pp.cgroup == cur.cgroup {
                    top = (up, pp.start);
                }
                p = up;
                cur = pp;
            }
            _ => break,
        }
    }
    Some(format!("{}:{}", top.0, top.1))
}

/// Field 22 of `/proc/PID/stat`, after the command's closing bracket.
fn start_time(stat: &str) -> Option<u64> {
    let rest = &stat[stat.rfind(')')? + 1..];
    rest.split_whitespace().nth(19)?.parse().ok()
}

/// The request and the three descriptors that came with it.
fn read_request() -> Option<(Request, Vec<OwnedFd>)> {
    let end = gh0st_core::rt::now_ms() + REQUEST_MS;
    let (mut buf, fds) = gh0st_core::fdpass::recv_fds(0, REQUEST_MS, 64 << 10, 3).ok()?;
    if fds.len() != 3 {
        return None;
    }
    let mut chunk = vec![0u8; 64 << 10];
    loop {
        match Request::decode(&buf) {
            Ok(Some(r)) => return Some((r, fds)),
            Ok(None) => {}
            Err(_) => return None,
        }
        let left = end.saturating_sub(gh0st_core::rt::now_ms());
        let mut p = libc::pollfd {
            fd: 0,
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one pollfd.
        if left == 0 || unsafe { libc::poll(&mut p, 1, left as i32) } != 1 {
            return None;
        }
        // SAFETY: reads into a live buffer.
        let n = unsafe { libc::read(0, chunk.as_mut_ptr().cast(), chunk.len()) };
        if n <= 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n as usize]);
    }
}

/// The app hung up: its sudo ended, or the app did.
fn caller_gone(pidfd: RawFd) -> bool {
    let mut p = [
        libc::pollfd {
            fd: 0,
            events: RDHUP,
            revents: 0,
        },
        libc::pollfd {
            fd: pidfd,
            events: libc::POLLIN,
            revents: 0,
        },
    ];
    // SAFETY: two pollfds, no wait.
    unsafe { libc::poll(p.as_mut_ptr(), 2, 0) };
    p[0].revents & (RDHUP | libc::POLLHUP | libc::POLLERR) != 0 || p[1].revents != 0
}

enum Answer {
    Line(Vec<u8>),
    Gone,
    Silent,
}

/// One line from the shell, while watching the caller.
fn shell_line(shell: &mut std::os::unix::net::UnixStream, pidfd: RawFd) -> Answer {
    let end = gh0st_core::rt::now_ms() + ANSWER_MS;
    let mut line = Vec::with_capacity(600);
    loop {
        let left = end.saturating_sub(gh0st_core::rt::now_ms());
        if left == 0 {
            gh0st_core::password::wipe(&mut line);
            return Answer::Silent;
        }
        let mut p = [
            libc::pollfd {
                fd: shell.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: 0,
                events: RDHUP,
                revents: 0,
            },
            libc::pollfd {
                fd: pidfd,
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        // SAFETY: three pollfds.
        let n = unsafe { libc::poll(p.as_mut_ptr(), 3, left.min(60_000) as i32) };
        if n < 0 {
            if std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            gh0st_core::password::wipe(&mut line);
            return Answer::Gone;
        }
        if p[1].revents & (RDHUP | libc::POLLHUP | libc::POLLERR) != 0 || p[2].revents != 0 {
            gh0st_core::password::wipe(&mut line);
            return Answer::Gone;
        }
        if p[0].revents == 0 {
            continue;
        }
        let mut b = [0u8; 1];
        match shell.read(&mut b) {
            Ok(1) if b[0] == b'\n' => return Answer::Line(line),
            Ok(1) if line.len() < 600 => line.push(b[0]),
            Ok(1) => {}
            _ => {
                gh0st_core::password::wipe(&mut line);
                return Answer::Gone;
            }
        }
    }
}

/// Asks the shell for the password until a right one, a no, or the
/// tries run out.
fn ask_shell(stem: &str, command: &str, pidfd: RawFd) -> Asked {
    let path = format!("/run/user/{USER_UID}/{}", root::ASK);
    let busy = || Asked::Busy("no screen to ask the password on".into());
    let Ok(mut shell) = std::os::unix::net::UnixStream::connect(&path) else {
        return busy();
    };
    // The shell is the device user's; anyone else at that path is not.
    if crate::kali::tool::peer(shell.as_raw_fd()).is_none_or(|(_, uid, _)| uid != USER_UID) {
        return busy();
    }
    for n in 0..TRIES {
        let q = Ask::Ask {
            stem: stem.to_string(),
            retry: n > 0,
            command: command.to_string(),
        };
        if shell.write_all(q.line().as_bytes()).is_err() {
            return Asked::Busy("the shell went away".into());
        }
        let mut line = match shell_line(&mut shell, pidfd) {
            Answer::Line(l) => l,
            Answer::Gone => return Asked::Busy("the prompt closed".into()),
            Answer::Silent => return Asked::No("no answer".into()),
        };
        if let Some(why) = root::answer_busy_why(&line) {
            return Asked::Busy(why);
        }
        let Some(pw) = root::answer_password(&line) else {
            gh0st_core::password::wipe(&mut line);
            return Asked::No("the user said no".into());
        };
        let given = pw.to_vec();
        gh0st_core::password::wipe(&mut line);
        match crate::auth::verify(USER_UID, given) {
            crate::auth::Auth::Ok => {
                let _ = shell.write_all(Ask::Done.line().as_bytes());
                return Asked::Yes;
            }
            crate::auth::Auth::Wrong | crate::auth::Auth::Required => {}
            crate::auth::Auth::Locked(s) => {
                let _ = shell.write_all(Ask::Locked(s).line().as_bytes());
                return Asked::No(format!("too many wrong passwords: wait {s} s"));
            }
            crate::auth::Auth::Failed(e) => return Asked::Busy(e),
        }
    }
    let _ = shell.write_all(Ask::Done.line().as_bytes());
    Asked::No(format!("{TRIES} incorrect password attempts"))
}

pub fn serve() -> i32 {
    // systemd passes the connection as fd 3 too: the command must not get it.
    crate::kali::tool::cloexec_from(3);
    tidy();
    let Some((pid, uid, Some(pidfd))) = crate::kali::tool::peer(0) else {
        return refuse("no caller");
    };
    if uid != USER_UID {
        return refuse("not the device user");
    }
    let Some(who) = gh0st_core::ident::of_pid(pid as u32, Some(&pidfd)) else {
        return refuse("the caller is gone");
    };
    let stem = who.app;
    if stem.starts_with("exe:") {
        return refuse("only an app the shell started can ask");
    }
    if root::ours(&stem) {
        return refuse("the OS's own apps never run as root");
    }
    if root::blocked(&stem) {
        return refuse(format!(
            "root is blocked for {}: Settings > Apps > {} > Root access",
            who.label, who.label
        ));
    }
    let Some((req, fds)) = read_request() else {
        return 1;
    };
    let Some(run) = run_of(&stem, pid) else {
        return refuse("the caller is gone");
    };
    let command = root::command_text(&req.argv);
    let seen = with_runs(|rs| noes_of(rs, &run)).unwrap_or(0);
    // One ask at a time: sudos an app starts together wait here, then find
    // the grace the first one's password made, or the no.
    let lock = ask_lock();
    if caller_gone(pidfd.as_raw_fd()) {
        return refuse("the caller is gone");
    }
    let now = gh0st_core::password::boottime();
    let held = with_runs(|rs| take_grace(rs, &run, now)).unwrap_or(false);
    if !held {
        if let Ok(Err(e)) = with_runs(|rs| before_ask(rs, &run, seen)) {
            return refuse(e);
        }
        let a = ask_shell(&stem, &command, pidfd.as_raw_fd());
        let now = gh0st_core::password::boottime();
        let _ = with_runs(|rs| after_ask(rs, &run, &a, now));
        match a {
            Asked::Yes => {}
            Asked::No(e) | Asked::Busy(e) => return refuse(e),
        }
    }
    drop(lock);
    let code = run_job(&stem, &command, &req, &run, fds, pidfd.as_raw_fd());
    let now = gh0st_core::password::boottime();
    let _ = with_runs(|rs| take_grace(rs, &run, now));
    match code {
        Ok(c) => reply(&Reply::Exit(c)),
        Err(e) => refuse(e),
    }
}

/// Drops the marks of helpers that died.
pub fn tidy() {
    let Ok(rd) = std::fs::read_dir(root::JOBS) else {
        return;
    };
    for e in rd.flatten() {
        let alive = e
            .file_name()
            .to_str()
            .and_then(|n| n.parse::<u32>().ok())
            .is_some_and(|p| Path::new(&format!("/proc/{p}")).exists());
        if !alive {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

fn run_job(
    stem: &str,
    command: &str,
    req: &Request,
    run: &Run,
    fds: Vec<OwnedFd>,
    caller: RawFd,
) -> Result<i32, String> {
    let _ = std::fs::create_dir_all(root::JOBS);
    // SAFETY: getpid has no failure mode.
    let job = Path::new(root::JOBS).join(unsafe { libc::getpid() }.to_string());
    let mark = format!("app {stem}\ncommand {command}\n");
    let _ = gh0st_core::config::write_atomic(&job, mark.as_bytes());
    let r = spawn_and_wait(req, run, fds, caller);
    let _ = std::fs::remove_file(&job);
    r
}

#[cfg(not(target_os = "linux"))]
fn spawn_and_wait(_: &Request, _: &Run, _: Vec<OwnedFd>, _: RawFd) -> Result<i32, String> {
    Err("Root access needs Linux".into())
}

/// Forks a child that joins the app's cgroup and namespaces and starts
/// the command there in a session of its own. Its pid comes back over a
/// pipe, so a hang-up can stop its group.
#[cfg(target_os = "linux")]
fn spawn_and_wait(
    req: &Request,
    run: &Run,
    fds: Vec<OwnedFd>,
    caller: RawFd,
) -> Result<i32, String> {
    let mut p = [0; 2];
    // SAFETY: a two-int array for pipe2.
    if unsafe { libc::pipe2(p.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    // SAFETY: both ends are fresh and ours.
    let (rd, wr) = unsafe { (OwnedFd::from_raw_fd(p[0]), OwnedFd::from_raw_fd(p[1])) };
    let user = gh0st_core::password::user_name(USER_UID).unwrap_or_else(|| "user".into());
    // SAFETY: fork in a single-threaded process.
    let child = unsafe { libc::fork() };
    if child < 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    if child == 0 {
        drop(rd);
        std::process::exit(enter_and_spawn(req, run, fds, caller, wr, &user));
    }
    drop(wr);
    drop(fds);
    let mut b = [0u8; 4];
    let mut f = std::fs::File::from(rd);
    let leader = match f.read_exact(&mut b) {
        Ok(()) => i32::from_ne_bytes(b),
        // It couldn't start: it said why on the app's stderr.
        Err(_) => return Ok(crate::kali::wait(child)),
    };
    // The child's end wakes the poll; without a pidfd, a 1 s cap does.
    let exit = gh0st_core::ident::pidfd_open(child as u32);
    let mut gone = false;
    loop {
        let mut st = 0;
        // SAFETY: waitpid on our child, without blocking.
        let r = unsafe { libc::waitpid(child, &mut st, libc::WNOHANG) };
        if r == child {
            return Ok(crate::kali::decode(st));
        }
        if r < 0 {
            return Err(format!("the command: {}", std::io::Error::last_os_error()));
        }
        if !gone && caller_gone(caller) {
            gone = true;
            stop(leader, child);
        }
        let mut pf = [
            libc::pollfd {
                fd: exit.as_ref().map_or(-1, |f| f.as_raw_fd()),
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: 0,
                events: RDHUP,
                revents: 0,
            },
            libc::pollfd {
                fd: caller,
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        let n = if gone { 1 } else { 3 };
        let ms = if exit.is_some() { -1 } else { 1000 };
        // SAFETY: n of three pollfds; a -1 fd is skipped.
        unsafe { libc::poll(pf.as_mut_ptr(), n, ms) };
    }
}

/// Stops the command's session: TERM, then KILL after [`STOP_MS`].
#[cfg(target_os = "linux")]
fn stop(leader: i32, child: libc::pid_t) {
    // SAFETY: signals to the session the command leads.
    unsafe { libc::kill(-leader, libc::SIGTERM) };
    let end = gh0st_core::rt::now_ms() + STOP_MS;
    while gh0st_core::rt::now_ms() < end {
        // SAFETY: a zeroed siginfo is valid for waitid to fill.
        let mut si: libc::siginfo_t = unsafe { std::mem::zeroed() };
        // Peeks, and leaves the child for the caller's waitpid to reap.
        // SAFETY: waitid on our child, without blocking.
        let r = unsafe {
            libc::waitid(
                libc::P_PID,
                child as libc::id_t,
                &mut si,
                libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
            )
        };
        // SAFETY: si_pid reads the field waitid filled.
        if r != 0 || unsafe { si.si_pid() } != 0 {
            // SAFETY: as above; whatever is left of the group goes.
            unsafe { libc::kill(-leader, libc::SIGKILL) };
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    // SAFETY: as above.
    unsafe { libc::kill(-leader, libc::SIGKILL) };
}

/// In the forked child: the app's cgroup and namespaces, then the
/// command. Says on the app's stderr what went wrong.
#[cfg(target_os = "linux")]
fn enter_and_spawn(
    req: &Request,
    run: &Run,
    fds: Vec<OwnedFd>,
    caller: RawFd,
    wr: OwnedFd,
    user: &str,
) -> i32 {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::process::CommandExt;
    // SAFETY: prctl with integer arguments: this goes if the helper does.
    unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) };
    let mut err = std::fs::File::from(fds[2].try_clone().unwrap_or_else(|_| devnull()));
    // Seen from the host: the app's cgroup, so a pause freezes the command
    // and a close ends it.
    let procs = Path::new("/sys/fs/cgroup")
        .join(run.cgroup.trim_start_matches('/'))
        .join("cgroup.procs");
    if let Err(e) = std::fs::write(&procs, b"0") {
        eprintln!("root-run: {}: {e}", procs.display());
    }
    let flags = libc::CLONE_NEWNS
        | libc::CLONE_NEWPID
        | libc::CLONE_NEWNET
        | libc::CLONE_NEWIPC
        | libc::CLONE_NEWUTS;
    // SAFETY: setns on a pidfd we hold, in a single-threaded process.
    if unsafe { libc::setns(caller, flags) } != 0 {
        let e = std::io::Error::last_os_error();
        let _ = writeln!(err, "sudo: can't enter the app: {e}");
        return 1;
    }
    let argv0 = OsStr::from_bytes(&req.argv[0]);
    let mut c = std::process::Command::new(argv0);
    c.args(req.argv[1..].iter().map(|a| OsStr::from_bytes(a)));
    c.env_clear();
    let shown = req
        .argv
        .iter()
        .map(|a| a.as_slice())
        .collect::<Vec<_>>()
        .join(&b' ');
    for (k, v) in root::root_env(req, user, USER_UID, USER_UID, &shown) {
        c.env(OsStr::from_bytes(&k), OsStr::from_bytes(&v));
    }
    let cwd = OsStr::from_bytes(&req.cwd);
    c.current_dir(if Path::new(cwd).is_dir() {
        cwd
    } else {
        OsStr::new("/")
    });
    let mut fds = fds.into_iter();
    let (Some(i), Some(o), Some(e)) = (fds.next(), fds.next(), fds.next()) else {
        return 1;
    };
    c.stdin(i).stdout(o).stderr(e);
    // SAFETY: setsid and prctl make syscalls only, without allocating.
    unsafe {
        c.pre_exec(|| {
            libc::setsid();
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
            Ok(())
        });
    }
    let mut child = match c.spawn() {
        Ok(ch) => ch,
        Err(e) => {
            let _ = writeln!(err, "sudo: {}: {e}", argv0.to_string_lossy());
            return if e.kind() == std::io::ErrorKind::NotFound {
                127
            } else {
                126
            };
        }
    };
    drop(err);
    let mut w = std::fs::File::from(wr);
    let _ = w.write_all(&(child.id() as i32).to_ne_bytes());
    drop(w);
    match child.wait() {
        Ok(st) => {
            use std::os::unix::process::ExitStatusExt;
            st.code().unwrap_or_else(|| 128 + st.signal().unwrap_or(0))
        }
        Err(_) => 1,
    }
}

#[cfg(target_os = "linux")]
fn devnull() -> OwnedFd {
    std::fs::OpenOptions::new()
        .write(true)
        .open("/dev/null")
        .map(OwnedFd::from)
        .unwrap_or_else(|_| {
            // SAFETY: fd 2 is ours until exit; a dup we own.
            unsafe { OwnedFd::from_raw_fd(libc::dup(2)) }
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(stem: &str, ns: u64) -> Run {
        Run {
            stem: stem.into(),
            pidns: ns,
            init: "6297:4211".into(),
            cgroup: format!("/x/gh0st.service/app-{stem}"),
        }
    }

    fn ok(r: Run, at: u64) -> Record {
        Record {
            run: r,
            ok_at: Some(at),
            noes: 0,
        }
    }

    #[test]
    fn a_reused_namespace_inode_is_still_a_new_run() {
        let mut gs = vec![ok(run("zero-net-mon", 7), 100)];
        let mut again = run("zero-net-mon", 7);
        again.init = "6510:9930".into();
        assert!(!take_grace(&mut gs, &again, 101));
        assert_eq!(before_ask(&mut gs, &again, 0), Ok(()), "asked again");
    }

    #[test]
    fn a_run_is_headed_by_its_namespace_or_the_top_of_its_cgroup() {
        let app = "/u/gh0st.service/app-x";
        let shell = "/u/gh0st.service";
        let p = |ppid, ns_init, cgroup: &str, start| {
            Some(Proc {
                ppid,
                ns_init,
                cgroup: cgroup.into(),
                start,
            })
        };
        // In a sandbox: sudo 40 < sh 30 < pid 1 of the namespace, 20 <
        // bwrap 10, all in the app's cgroup.
        let boxed = |pid| match pid {
            40 => p(30, false, app, 400),
            30 => p(20, false, app, 300),
            20 => p(10, true, app, 200),
            10 => p(5, false, app, 100),
            5 => p(1, false, shell, 50),
            _ => None,
        };
        assert_eq!(run_head(40, &boxed).as_deref(), Some("20:200"));
        // Outside one: no namespace, so the top of the cgroup, 10.
        let open = |pid| match pid {
            40 => p(30, false, app, 400),
            30 => p(10, false, app, 300),
            10 => p(5, false, app, 100),
            5 => p(1, false, shell, 50),
            _ => None,
        };
        assert_eq!(run_head(40, &open).as_deref(), Some("10:100"));
        // A parent gone: the caller heads its own run.
        let alone = |pid| match pid {
            40 => p(30, false, app, 400),
            _ => None,
        };
        assert_eq!(run_head(40, &alone).as_deref(), Some("40:400"));
    }

    #[test]
    fn the_start_time_is_read_past_a_command_with_brackets() {
        let stat =
            "6297 (bw (x) y) S 6296 6296 5369 0 -1 4194560 120 0 0 0 1 2 0 0 20 0 1 0 4211 1 2";
        assert_eq!(start_time(stat), Some(4211));
    }

    #[test]
    fn a_grace_holds_for_one_run_of_one_app() {
        let live = |_: &Run| true;
        let mut gs = vec![ok(run("zero-net-mon", 7), 100)];
        assert!(take_grace(&mut gs, &run("zero-net-mon", 7), 200));
        assert_eq!(gs[0].ok_at, Some(200), "each command starts it again");
        assert!(
            !take_grace(&mut gs, &run("zero-net-mon", 8), 200),
            "a new run"
        );
        assert!(!take_grace(&mut gs, &run("other", 7), 200), "another app");
        let t = 200 + GRACE_SECS - 1;
        prune(&mut gs, &live, t);
        assert!(take_grace(&mut gs, &run("zero-net-mon", 7), t));
        prune(&mut gs, &live, t + GRACE_SECS);
        assert!(!take_grace(
            &mut gs,
            &run("zero-net-mon", 7),
            t + GRACE_SECS
        ));
        assert_eq!(gs.len(), 1, "the run stays, its grace gone");
        prune(&mut gs, &|_| false, t + GRACE_SECS);
        assert!(gs.is_empty(), "an ended run goes");
    }

    #[test]
    fn three_noes_end_the_asking_for_the_run() {
        let r = run("zero-net-mon", 7);
        let mut gs = Vec::new();
        assert_eq!(before_ask(&mut gs, &r, 0), Ok(()));
        after_ask(&mut gs, &r, &Asked::No("no".into()), 10);
        // The lock screen is not the user's no.
        after_ask(&mut gs, &r, &Asked::Busy("locked".into()), 11);
        assert_eq!(gs[0].noes, 1);
        after_ask(&mut gs, &r, &Asked::No("no".into()), 12);
        assert!(before_ask(&mut gs, &r, 2).is_ok());
        after_ask(&mut gs, &r, &Asked::No("no".into()), 13);
        assert!(
            before_ask(&mut gs, &r, 3).is_err(),
            "three noes: no more asks"
        );
        assert_eq!(
            before_ask(&mut gs, &run("zero-net-mon", 8), 0),
            Ok(()),
            "a new run asks again"
        );
        // A yes holds the grace.
        let y = run("other", 1);
        before_ask(&mut gs, &y, 0).unwrap();
        after_ask(&mut gs, &y, &Asked::Yes, 20);
        assert!(take_grace(&mut gs, &y, 21));
    }

    #[test]
    fn one_no_answers_the_sudos_that_waited_for_it() {
        let r = run("zero-net-mon", 7);
        let mut gs = Vec::new();
        // Three sudos arrive together, each seeing no noes.
        let seen = noes_of(&gs, &r);
        before_ask(&mut gs, &r, seen).unwrap();
        after_ask(&mut gs, &r, &Asked::No("no".into()), 10);
        // The two that waited are refused unasked, and don't count.
        assert!(before_ask(&mut gs, &r, seen).is_err());
        assert!(before_ask(&mut gs, &r, seen).is_err());
        assert_eq!(gs[0].noes, 1);
        // A sudo that comes after the no is asked.
        let later = noes_of(&gs, &r);
        assert_eq!(before_ask(&mut gs, &r, later), Ok(()));
    }

    #[test]
    fn the_runs_file_round_trips_and_drops_junk() {
        let mut gs = vec![ok(run("zero-net-mon", 4026532000), 55)];
        gs.push(Record {
            run: run("other", 3),
            ok_at: None,
            noes: 2,
        });
        assert_eq!(parse_runs(&format_runs(&gs)), gs);
        assert!(parse_runs("../x 1 1:2 2 0 /c\nbad\nx 1 1:2 z 0 /c\nx 1 1:2 2 z /c\n").is_empty());
    }

    #[test]
    fn runs_are_bounded() {
        let mut gs: Vec<Record> = (0..MAX_RUNS as u64 + 5)
            .map(|i| ok(run("x", i), 1))
            .collect();
        prune(&mut gs, &|_| true, 2);
        assert_eq!(gs.len(), MAX_RUNS);
        assert_eq!(gs[0].run.pidns, 5, "the oldest went");
    }
}
