//! `gh0st kali`: Kali Linux in its own root filesystem, entered from the
//! Terminal as root (docs/kali.md). The device stays Debian; Kali never
//! becomes one of its apt sources.
//!
//! - `gh0st kali [--] [CMD...]` opens a root shell in Kali, or runs CMD.
//! - `gh0st kali install` downloads the rootfs `gh0st-kali` names, checks
//!   its SHA-256 and unpacks it into `/var/lib/gh0st/kali`.
//! - `gh0st kali update` runs apt inside Kali: Kali updates from Kali.
//! - `gh0st kali remove` deletes the rootfs and `gh0st-kali`.
//! - `gh0st kali status` says what is installed.
//!
//! Run as the user it asks sudo first, at the Terminal's own tty: root is
//! the user's alone (docs/isolation.md).

mod caps;
mod ns;
mod radio;
pub mod tool;

use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const USER_UID: u32 = 1000;
/// Free space kept on top of the tarball and the unpacked tree.
const MARGIN: u64 = 256 << 20;

/// Where things live. Tests point every path into a scratch folder.
struct Paths {
    /// The rootfs. A fixed path, never an argument.
    root: PathBuf,
    /// A failed unpack's leftovers, under the same parent.
    staging: PathBuf,
    cache: PathBuf,
    manifest: PathBuf,
    lock: PathBuf,
    /// A tarball to unpack in place of the download.
    tarball: Option<PathBuf>,
}

impl Paths {
    fn new() -> Paths {
        let var = |k: &str, d: &str| PathBuf::from(std::env::var_os(k).unwrap_or_else(|| d.into()));
        let lib = var("GH0ST_KALI_LIB", "/var/lib/gh0st");
        Paths {
            root: lib.join("kali"),
            staging: lib.join("kali.new"),
            cache: var("GH0ST_KALI_CACHE", "/var/cache/gh0st/kali"),
            manifest: var("GH0ST_KALI_MANIFEST", "/usr/share/gh0st/kali/rootfs"),
            lock: var("GH0ST_KALI_RUN", "/run/gh0st-kali").join("lock"),
            tarball: std::env::var_os("GH0ST_KALI_TARBALL").map(PathBuf::from),
        }
    }

    fn installed(&self) -> bool {
        self.root.join("usr/bin/bash").exists()
    }

    /// Which rootfs the unpack came from, by its date.
    fn stamp(&self) -> PathBuf {
        self.root.join("etc/gh0st-rootfs")
    }
}

/// The rootfs `gh0st-kali` names (os/kali/rootfs).
#[derive(Debug, PartialEq, Eq)]
struct Manifest {
    date: String,
    url: String,
    sha256: String,
    size: u64,
    unpacked: u64,
}

impl Manifest {
    fn parse(text: &str) -> Result<Manifest, String> {
        let get = |k: &str| {
            text.lines()
                .filter(|l| !l.starts_with('#'))
                .find_map(|l| l.strip_prefix(k)?.strip_prefix(' '))
                .map(str::trim)
                .ok_or_else(|| format!("the manifest has no {k}"))
        };
        let num = |k: &str| {
            get(k)?
                .parse::<u64>()
                .map_err(|_| format!("the manifest's {k} isn't a number"))
        };
        let m = Manifest {
            date: get("date")?.to_string(),
            url: get("url")?.to_string(),
            sha256: get("sha256")?.to_string(),
            size: num("size")?,
            unpacked: num("unpacked")?,
        };
        if !m.url.starts_with("https://") {
            return Err("the manifest's url isn't https".into());
        }
        if !gh0st_core::store::is_sha256(&m.sha256) {
            return Err("the manifest's sha256 isn't one".into());
        }
        if m.date.len() != 8 || !m.date.bytes().all(|b| b.is_ascii_digit()) {
            return Err("the manifest's date isn't YYYYMMDD".into());
        }
        if m.size == 0 || m.unpacked < m.size {
            return Err("the manifest's sizes don't add up".into());
        }
        Ok(m)
    }
}

pub fn main(args: &[String]) -> i32 {
    let (sub, rest) = match args.first().map(String::as_str) {
        Some(s @ ("install" | "update" | "remove" | "status")) => (s, &args[1..]),
        Some("help" | "-h" | "--help") => {
            println!("{}", usage());
            return 0;
        }
        Some("--") => ("run", &args[1..]),
        _ => ("run", args),
    };
    if sub == "status" {
        return status(&Paths::new());
    }
    // SAFETY: geteuid has no failure mode.
    if unsafe { libc::geteuid() } != 0 {
        return as_root(args);
    }
    let p = Paths::new();
    let r = match sub {
        "install" => install(&p),
        "update" => update(&p),
        "remove" => remove(&p),
        _ => return session(&p, rest),
    };
    match r {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("gh0st kali: {e}");
            1
        }
    }
}

fn usage() -> &'static str {
    "usage: gh0st kali [install|update|remove|status] | gh0st kali [--] [CMD...]"
}

/// The same command again through sudo, which asks for the password at
/// this terminal.
fn as_root(args: &[String]) -> i32 {
    let exe = std::env::current_exe().unwrap_or_else(|_| "/usr/bin/gh0st".into());
    let status = Command::new("sudo")
        .arg("--")
        .arg(exe)
        .arg("kali")
        .args(args)
        .status();
    match status {
        Ok(s) => exit_code(s),
        Err(e) => {
            eprintln!("gh0st kali: sudo: {e}");
            1
        }
    }
}

fn exit_code(s: std::process::ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt;
    s.code().unwrap_or_else(|| 128 + s.signal().unwrap_or(0))
}

fn status(p: &Paths) -> i32 {
    let have = std::fs::read_to_string(p.stamp()).ok();
    let offered = std::fs::read_to_string(&p.manifest)
        .ok()
        .and_then(|t| Manifest::parse(&t).ok());
    match (p.installed(), have) {
        (true, Some(d)) => println!("Kali is installed, from the rootfs of {}.", d.trim()),
        (true, None) => println!("Kali is installed."),
        (false, _) => println!("Kali isn't installed. Install it: gh0st kali install"),
    }
    if let Some(m) = offered {
        println!(
            "The rootfs on offer is from {}: {} to download, {} unpacked.",
            m.date,
            size_text(m.size),
            size_text(m.unpacked)
        );
    }
    0
}

fn size_text(b: u64) -> String {
    gh0st_core::update::size_text(b)
}

const IN_USE: &str = "Kali is in use: open in a terminal, running a Network tool, or being \
                      installed or removed. Close it first";

/// How [`lock`] takes it.
#[derive(Clone, Copy)]
enum Hold {
    /// Install and remove: alone, or not at all.
    Alone,
    /// A session or a tool, beside others, if nothing holds it alone.
    Shared,
    /// As `Shared`, waiting out an install.
    SharedWait,
}

/// A lock held for as long as a session runs, so remove can tell. Root's
/// alone: anyone who could open it could hold it and stall every helper.
fn lock(p: &Paths, hold: Hold) -> Result<Option<std::fs::File>, String> {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
    if let Some(d) = p.lock.parent() {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(d)
            .map_err(|e| format!("{}: {e}", d.display()))?;
        // An older helper made it 0755.
        std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| format!("{}: {e}", d.display()))?;
    }
    let f = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&p.lock)
        .map_err(|e| format!("{}: {e}", p.lock.display()))?;
    f.set_permissions(std::fs::Permissions::from_mode(0o600))
        .map_err(|e| format!("{}: {e}", p.lock.display()))?;
    let op = match hold {
        Hold::Alone => libc::LOCK_EX | libc::LOCK_NB,
        Hold::Shared => libc::LOCK_SH | libc::LOCK_NB,
        Hold::SharedWait => libc::LOCK_SH,
    };
    loop {
        // SAFETY: flock on an fd we own.
        if unsafe { libc::flock(f.as_raw_fd(), op) } == 0 {
            return Ok(Some(f));
        }
        if std::io::Error::last_os_error().raw_os_error() != Some(libc::EINTR) {
            return Ok(None);
        }
    }
}

// ------------------------------------------------------------ session

fn session(p: &Paths, cmd: &[String]) -> i32 {
    match try_session(p, cmd) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("gh0st kali: {e}");
            1
        }
    }
}

/// The device user's home, from sudo's SUDO_UID or the device user.
fn home() -> Option<PathBuf> {
    let uid = std::env::var("SUDO_UID")
        .ok()
        .and_then(|u| u.parse().ok())
        .unwrap_or(USER_UID);
    // SAFETY: getpwuid returns NULL or static storage, read at once; this
    // process is single-threaded.
    unsafe {
        let pw = libc::getpwuid(uid);
        if pw.is_null() {
            return None;
        }
        let dir = std::ffi::CStr::from_ptr((*pw).pw_dir).to_string_lossy();
        let dir = PathBuf::from(dir.as_ref());
        (dir.starts_with("/home/") && dir.is_dir()).then_some(dir)
    }
}

fn try_session(p: &Paths, cmd: &[String]) -> Result<i32, String> {
    // Taken first: a remove holds it while the rootfs goes.
    let _held = match lock(p, Hold::Shared)? {
        Some(f) => f,
        None => {
            println!("Kali is being installed or removed. Waiting for it to finish...");
            lock(p, Hold::SharedWait)?.ok_or("can't take the session lock")?
        }
    };
    if !p.installed() {
        return Err("Kali isn't installed. Install it: gh0st kali install".into());
    }
    let resolv = std::fs::canonicalize("/etc/resolv.conf").ok();
    let plan = ns::plan(&p.root, home().as_deref(), resolv.as_deref());
    let cwd = std::env::current_dir().unwrap_or_else(|_| "/root".into());
    let argv: Vec<String> = if cmd.is_empty() {
        vec!["/bin/bash".into(), "-l".into()]
    } else {
        cmd.to_vec()
    };
    ns::unshare().map_err(|e| format!("namespaces: {e}"))?;
    // The terminal's Ctrl-C and Ctrl-\ go to what runs inside; this
    // process waits for it, as system() does.
    // SAFETY: setting dispositions to SIG_IGN, before any thread exists.
    unsafe {
        libc::signal(libc::SIGINT, libc::SIG_IGN);
        libc::signal(libc::SIGQUIT, libc::SIG_IGN);
    }
    // SAFETY: fork in a single-threaded process.
    match unsafe { libc::fork() } {
        -1 => Err(format!("fork: {}", std::io::Error::last_os_error())),
        0 => std::process::exit(pid1(&plan, &cwd, &argv)),
        child => Ok(wait(child)),
    }
}

/// PID 1 of the session: sets it up, starts the command, reaps until the
/// command ends. Its end ends every process in the namespace.
fn pid1(plan: &ns::Plan, cwd: &Path, argv: &[String]) -> i32 {
    // The Terminal closing kills the parent: the session goes with it.
    ns::die_with_parent();
    if let Err(e) = ns::enter(plan, cwd) {
        eprintln!("gh0st kali: {e}");
        return 1;
    }
    let mut c = Command::new(&argv[0]);
    c.args(&argv[1..]).env_clear();
    for k in ["TERM", "COLORTERM", "TERM_PROGRAM"] {
        if let Some(v) = std::env::var_os(k) {
            c.env(k, v);
        }
    }
    c.env("HOME", "/root")
        .env("USER", "root")
        .env("LOGNAME", "root")
        .env("SHELL", "/bin/bash")
        .env("LANG", "C.UTF-8")
        .env(
            "PATH",
            "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
        );
    // SAFETY: restoring default dispositions in the child before exec.
    unsafe {
        use std::os::unix::process::CommandExt;
        c.pre_exec(|| {
            libc::signal(libc::SIGINT, libc::SIG_DFL);
            libc::signal(libc::SIGQUIT, libc::SIG_DFL);
            Ok(())
        });
    }
    let child = match c.spawn() {
        Ok(ch) => ch.id() as libc::pid_t,
        Err(e) => {
            eprintln!("gh0st kali: {}: {e}", argv[0]);
            return 127;
        }
    };
    // Reap orphans too; the command's own end is the session's.
    loop {
        let mut st = 0;
        // SAFETY: waitpid on any child with a valid status pointer.
        let pid = unsafe { libc::waitpid(-1, &mut st, 0) };
        if pid == child {
            return decode(st);
        }
        if pid == -1 && std::io::Error::last_os_error().raw_os_error() != Some(libc::EINTR) {
            return 1;
        }
    }
}

pub(crate) fn wait(pid: libc::pid_t) -> i32 {
    loop {
        let mut st = 0;
        // SAFETY: waitpid on our child with a valid status pointer.
        let r = unsafe { libc::waitpid(pid, &mut st, 0) };
        if r == pid {
            return decode(st);
        }
        if r == -1 && std::io::Error::last_os_error().raw_os_error() != Some(libc::EINTR) {
            return 1;
        }
    }
}

pub(crate) fn decode(st: libc::c_int) -> i32 {
    if libc::WIFEXITED(st) {
        libc::WEXITSTATUS(st)
    } else if libc::WIFSIGNALED(st) {
        128 + libc::WTERMSIG(st)
    } else {
        1
    }
}

// ------------------------------------------------------------ install

fn run(prog: &str, args: &[&str]) -> Result<(), String> {
    let s = Command::new(prog)
        .args(args)
        .status()
        .map_err(|e| format!("{prog}: {e}"))?;
    if s.success() {
        Ok(())
    } else {
        Err(format!("{prog} {} failed ({s})", args.join(" ")))
    }
}

/// The manifest, from gh0st-kali; apt installs it first when missing.
fn manifest(p: &Paths) -> Result<Manifest, String> {
    if !p.manifest.exists() {
        println!("Getting gh0st-kali, which names the rootfs...");
        let get = || run("apt-get", &["install", "-y", "-q", "gh0st-kali"]);
        if get().is_err() {
            run("apt-get", &["update", "-q"])?;
            get()?;
        }
    }
    let text = std::fs::read_to_string(&p.manifest)
        .map_err(|e| format!("{}: {e}", p.manifest.display()))?;
    Manifest::parse(&text)
}

fn install(p: &Paths) -> Result<(), String> {
    let _held = lock(p, Hold::Alone)?.ok_or(IN_USE)?;
    if p.installed() {
        return Err("Kali is installed already. Update it: gh0st kali update".into());
    }
    let m = manifest(p)?;
    remove_tree(&p.staging)?;
    // What a half install or a session's mount points left.
    remove_tree(&p.root)?;
    std::fs::create_dir_all(&p.cache).map_err(|e| format!("{}: {e}", p.cache.display()))?;
    let tar = match &p.tarball {
        Some(t) => t.clone(),
        None => p.cache.join(format!("kali-rootfs-{}.tar.zst", m.date)),
    };
    let part = tar.with_extension("zst.part");
    let have = std::fs::metadata(&part).map_or(0, |f| f.len());
    let lib = p.root.parent().unwrap_or(Path::new("/"));
    let need = m.unpacked + m.size.saturating_sub(have) + MARGIN;
    let free = crate::update::free_bytes(&lib.to_string_lossy());
    if free < need {
        return Err(format!(
            "needs {} free, {} is",
            size_text(need),
            size_text(free)
        ));
    }
    if p.tarball.is_none() && !tar.exists() {
        println!(
            "Downloading Kali ({}, {} unpacked)...",
            size_text(m.size),
            size_text(m.unpacked)
        );
        download(&m, &part)?;
        std::fs::rename(&part, &tar).map_err(|e| format!("{}: {e}", tar.display()))?;
    }
    println!("Checking it...");
    if gh0st_core::store::file_sha256(&tar).as_deref() != Some(m.sha256.as_str()) {
        if p.tarball.is_none() {
            let _ = std::fs::remove_file(&tar);
        }
        return Err(
            "the download doesn't match gh0st-kali's SHA-256. Nothing was installed".into(),
        );
    }
    println!("Unpacking it...");
    std::fs::create_dir_all(&p.staging).map_err(|e| format!("{}: {e}", p.staging.display()))?;
    let unpacked = unpack(&tar, &p.staging);
    if let Err(e) = unpacked {
        let _ = remove_tree(&p.staging);
        return Err(e);
    }
    std::fs::write(p.staging.join("etc/gh0st-rootfs"), format!("{}\n", m.date))
        .map_err(|e| format!("stamp: {e}"))?;
    // On the card before it counts as installed: a power cut must not
    // leave a rootfs of empty files that install then calls done.
    // SAFETY: sync has no failure mode.
    unsafe { libc::sync() };
    std::fs::rename(&p.staging, &p.root).map_err(|e| format!("{}: {e}", p.root.display()))?;
    if let Some(parent) = p.root.parent()
        && let Ok(d) = std::fs::File::open(parent)
    {
        let _ = d.sync_all();
    }
    if p.tarball.is_none() {
        let _ = std::fs::remove_file(&tar);
    }
    println!("Kali is installed. Open it from home, or type: gh0st kali");
    Ok(())
}

/// curl with its own bar on this terminal; a part from a cut download
/// resumes.
fn download(m: &Manifest, part: &Path) -> Result<(), String> {
    let s = Command::new("curl")
        .arg("-fL")
        .args(crate::store::HTTPS_ONLY)
        .args(["--connect-timeout", "20", "--retry", "3", "-C", "-"])
        .args([
            "--speed-limit",
            "1000",
            "--speed-time",
            "60",
            "--progress-bar",
        ])
        .args(["--max-filesize", &m.size.to_string(), "-o"])
        .arg(part)
        .arg("--")
        .arg(&m.url)
        .stdin(Stdio::null())
        .status()
        .map_err(|e| format!("curl: {e}"))?;
    if s.success() {
        Ok(())
    } else {
        Err(format!(
            "the download stopped ({s}). Run install again to go on"
        ))
    }
}

fn unpack(tar: &Path, into: &Path) -> Result<(), String> {
    let s = Command::new("tar")
        .args(["--zstd", "-x", "-p", "--numeric-owner"])
        // File capabilities (ping's cap_net_raw) are xattrs.
        .args(["--xattrs", "--xattrs-include=*", "-f"])
        .arg(tar)
        .arg("-C")
        .arg(into)
        .status()
        .map_err(|e| format!("tar: {e}"))?;
    if s.success() {
        Ok(())
    } else {
        Err(format!("tar failed ({s})"))
    }
}

// ------------------------------------------------------------ update

fn update(p: &Paths) -> Result<(), String> {
    let cmd = ["sh", "-c", "apt-get update && apt-get full-upgrade"].map(String::from);
    match session(p, &cmd) {
        0 => Ok(()),
        c => Err(format!("apt inside Kali exited {c}")),
    }
}

// ------------------------------------------------------------ remove

/// Nothing is mounted under `dir`.
fn unmounted(dir: &Path) -> Result<(), String> {
    // Unread, it could hide a bind of home that rm would then follow.
    let info = std::fs::read_to_string("/proc/self/mountinfo")
        .map_err(|e| format!("/proc/self/mountinfo: {e}. Nothing was removed"))?;
    match ns::mounted_under(&info, dir).first() {
        Some(m) => Err(format!("{} is mounted. Nothing was removed", m.display())),
        None => Ok(()),
    }
}

/// Deletes a tree of ours, on its own filesystem only, and only when
/// nothing is mounted under it.
fn remove_tree(dir: &Path) -> Result<(), String> {
    if !dir.exists() {
        return Ok(());
    }
    unmounted(dir)?;
    run(
        "rm",
        &["-rf", "--one-file-system", "--", &dir.to_string_lossy()],
    )
}

fn remove(p: &Paths) -> Result<(), String> {
    let _held = lock(p, Hold::Alone)?.ok_or(IN_USE)?;
    println!("Removing Kali...");
    remove_tree(&p.staging)?;
    // Moved aside first: a remove cut short leaves no half rootfs that
    // still counts as installed, and the next install or remove clears it.
    if p.root.exists() {
        unmounted(&p.root)?;
        std::fs::rename(&p.root, &p.staging).map_err(|e| format!("{}: {e}", p.root.display()))?;
        remove_tree(&p.staging)?;
    }
    let _ = std::fs::remove_dir_all(&p.cache);
    if Path::new("/var/lib/dpkg/info/gh0st-kali.list").exists() {
        run("apt-get", &["purge", "-y", "-q", "gh0st-kali"])?;
    }
    println!("Kali is removed.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = "\
# a comment
date 20261205
url https://github.com/therezor/CardPuterZeroOS/releases/download/kali-20261205/kali-rootfs-20261205.tar.zst
sha256 4a8179c4da198d78575c28804e06adb95dea6175f446bb5a9d562c59806994e5
size 65689570
unpacked 231564091
";

    #[test]
    fn manifest_reads() {
        let m = Manifest::parse(GOOD).unwrap();
        assert_eq!(m.date, "20261205");
        assert_eq!(m.size, 65689570);
        assert_eq!(m.unpacked, 231564091);
    }

    #[test]
    fn manifest_refuses_what_it_cant_trust() {
        let bad = [
            GOOD.replace("https://", "http://"),
            GOOD.replace("4a8179c4", "4a8179cz"),
            GOOD.replace("date 20261205", "date 2026-12-05"),
            GOOD.replace("size 65689570", "size 0"),
            GOOD.replace("unpacked 231564091", "unpacked 10"),
            GOOD.replace("size 65689570", "size lots"),
            GOOD.replace("sha256 ", "sha512 "),
        ];
        for b in bad {
            assert!(Manifest::parse(&b).is_err(), "{b}");
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("gh0st-kali-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn paths(d: &Path) -> Paths {
        Paths {
            root: d.join("kali"),
            staging: d.join("kali.new"),
            cache: d.join("cache"),
            manifest: d.join("rootfs"),
            lock: d.join("run/lock"),
            tarball: None,
        }
    }

    #[test]
    fn remove_refuses_while_a_session_holds_the_lock() {
        let d = scratch("lock");
        let p = paths(&d);
        let session = lock(&p, Hold::Shared).unwrap();
        assert!(session.is_some());
        assert!(lock(&p, Hold::Alone).unwrap().is_none());
        // Others share it; an install held alone refuses them at once.
        assert!(lock(&p, Hold::Shared).unwrap().is_some());
        drop(session);
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&p.lock), 0o600);
            assert_eq!(mode(p.lock.parent().unwrap()), 0o700);
        }
        // Another test's child may hold the fd until it execs.
        let free = (0..50).any(|_| {
            let got = lock(&p, Hold::Alone).unwrap().is_some();
            if !got {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            got
        });
        assert!(free);
        let _ = std::fs::remove_dir_all(&d);
    }

    // GNU rm: --one-file-system.
    #[cfg(target_os = "linux")]
    #[test]
    fn remove_tree_deletes_only_its_own() {
        let d = scratch("tree");
        let keep = d.join("keep");
        std::fs::write(&keep, "x").unwrap();
        let t = d.join("kali.new");
        std::fs::create_dir_all(t.join("etc")).unwrap();
        std::fs::write(t.join("etc/f"), "x").unwrap();
        remove_tree(&t).unwrap();
        assert!(!t.exists());
        assert!(keep.exists());
        remove_tree(&d.join("absent")).unwrap();
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn installed_needs_a_shell() {
        let d = scratch("installed");
        let p = paths(&d);
        assert!(!p.installed());
        std::fs::create_dir_all(p.root.join("usr/bin")).unwrap();
        std::fs::write(p.root.join("usr/bin/bash"), "").unwrap();
        assert!(p.installed());
        let _ = std::fs::remove_dir_all(&d);
    }
}
