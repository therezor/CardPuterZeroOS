//! `gh0st update check [--auto]` and `gh0st update install`: the update
//! engine. systemd runs it as root (`gh0st-update-*.service`), never an
//! app, so closing the Updates app or restarting the shell can't cut dpkg
//! off mid-install. It writes what it finds and how far it is into the
//! files `gh0st_core::update` reads, and posts the notice. The design is
//! in docs/updates.md.

pub(crate) mod apt;
mod migrate;
mod unused;

use gh0st_core::battery;
use gh0st_core::notify::{self, Notice, Until};
use gh0st_core::update::{
    self, Group, MIN_BATTERY, Outcome, Package, Phase, Progress, Restart, State, UNUSED_ITEM,
    Unused,
};
use std::collections::HashSet;
use std::io::Read;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

/// The Updates app's desktop stem: what the notice opens.
const APP: &str = "update";
/// The notices' poster, and their tags: updates ready, a restart owed.
const POSTER: &str = "gh0st-update";
const TAG: &str = "updates";
const RESTART_TAG: &str = "restart";
/// Lists older than this are fetched again before an install: Debian
/// removes superseded debs.
const LISTS_FRESH_SECS: u64 = 3600;
/// Room kept free past what the install needs.
const SPARE_BYTES: u64 = 100_000_000;
/// The progress file is rewritten at most this often.
const PROGRESS_MS: u64 = 250;
/// What is kept of apt's own output, for the error.
const OUT_MAX: usize = 32 * 1024;
/// apt or dpkg silent this long is stuck, most likely in a maintainer
/// script: its process group is killed so the lock comes free.
const APT_QUIET_MS: u64 = 20 * 60 * 1000;
/// Once apt has exited, how long its pipes may stay open: a daemon a
/// script started can hold them for good.
const EXIT_GRACE_MS: u64 = 1000;

pub(crate) static STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn on_term(_: libc::c_int) {
    STOP.store(true, Ordering::SeqCst);
}

/// SIGTERM sets [`STOP`]; the engines check it between steps.
pub(crate) fn on_sigterm() {
    // SAFETY: the handler only stores to an atomic.
    unsafe { libc::signal(libc::SIGTERM, on_term as *const () as libc::sighandler_t) };
}

pub fn main(args: &[String]) -> i32 {
    // What it writes is root's alone, whatever mask it was started with.
    // SAFETY: umask only sets this process's mask.
    unsafe { libc::umask(0o022) };
    // SAFETY: geteuid has no failure mode.
    let root = unsafe { libc::geteuid() } == 0;
    if !root && std::env::var_os("GH0ST_UPDATE_STATE").is_none() {
        eprintln!("gh0st update: run by systemd as root (gh0st-update-*.service)");
        return 13;
    }
    on_sigterm();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["check"] => check(false),
        ["check", "--auto"] => check(true),
        ["install"] => install(),
        ["autoremove"] => autoremove(),
        _ => {
            eprintln!("usage: gh0st update check [--auto] | install | autoremove");
            2
        }
    }
}

const BUSY_TRIES: u32 = 20;

/// The engine's lock, held for its life, and the flag apps read.
pub(crate) struct EngineLock {
    _lock: std::fs::File,
    _busy: Option<std::fs::File>,
}

/// The engine's lock, held for its life. A second run waits.
fn lock() -> std::io::Result<EngineLock> {
    lock_with(&update::run_dir(), libc::LOCK_EX)?.ok_or_else(|| std::io::Error::other("lock busy"))
}

/// The same lock without waiting: None while another engine holds it. The
/// Store's engine takes it so apt never runs twice.
pub(crate) fn try_lock() -> std::io::Result<Option<EngineLock>> {
    lock_with(&update::run_dir(), libc::LOCK_EX | libc::LOCK_NB)
}

fn lock_with(dir: &Path, op: libc::c_int) -> std::io::Result<Option<EngineLock>> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    std::fs::create_dir_all(dir)?;
    let f = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(dir.join("lock"))?;
    // One left by an older engine may be 0644.
    f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    if !flock(&f, op)? {
        return Ok(None);
    }
    let busy = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o644)
        .open(dir.join("busy"))
        .ok()
        .filter(|b| {
            // An app's look takes a moment; a held one only hides progress.
            (0..BUSY_TRIES).any(|i| {
                if i > 0 {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                flock(b, libc::LOCK_EX | libc::LOCK_NB).unwrap_or(false)
            })
        });
    Ok(Some(EngineLock {
        _lock: f,
        _busy: busy,
    }))
}

/// False when `LOCK_NB` found it taken.
fn flock(f: &std::fs::File, op: libc::c_int) -> std::io::Result<bool> {
    // SAFETY: flock on a descriptor we own.
    if unsafe { libc::flock(f.as_raw_fd(), op) } != 0 {
        let e = std::io::Error::last_os_error();
        if e.kind() == std::io::ErrorKind::WouldBlock {
            return Ok(false);
        }
        return Err(e);
    }
    Ok(true)
}

pub(crate) fn now() -> u64 {
    notify::now_secs()
}

fn save(st: &State) {
    let dir = update::state_dir();
    let _ = std::fs::create_dir_all(&dir);
    if let Err(e) = update::write_atomic(&State::path(), &st.text()) {
        eprintln!("gh0st update: state: {e}");
    }
}

fn set_pending(on: bool) {
    let p = update::pending_path();
    if on {
        let _ = std::fs::write(p, b"");
    } else {
        let _ = std::fs::remove_file(p);
    }
}

/// Rewrites the progress line, at most every `PROGRESS_MS`.
pub(crate) struct Reporter {
    pub p: Progress,
    at: u64,
    path: std::path::PathBuf,
    /// The Store's engine names the app it installs, not each package
    /// dpkg handles on the way.
    pub keep_item: bool,
    /// "Installed" lines seen in this install phase.
    installed: u32,
}

impl Reporter {
    fn new(install: bool) -> Reporter {
        Reporter::at(Progress::path(), install)
    }

    pub fn at(path: std::path::PathBuf, install: bool) -> Reporter {
        Reporter {
            p: Progress {
                install,
                ..Progress::default()
            },
            at: 0,
            path,
            keep_item: false,
            installed: 0,
        }
    }

    pub fn write(&mut self, force: bool) {
        let t = gh0st_core::rt::now_ms();
        if !force && t < self.at + PROGRESS_MS {
            return;
        }
        self.at = t;
        let _ = update::write_atomic(&self.path, &self.p.text());
    }

    pub fn phase(&mut self, phase: Phase, item: &str) {
        self.p.phase = phase;
        self.p.percent = None;
        self.p.item = item.into();
        self.write(true);
    }
}

impl Drop for Reporter {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

fn check(auto: bool) -> i32 {
    let _lock = match lock() {
        Ok(l) => l,
        Err(e) => {
            eprintln!("gh0st update: lock: {e}");
            return 1;
        }
    };
    let mut st = State::load();
    clear_done_restart(&mut st);
    let mut rep = Reporter::new(false);
    if let Err((outcome, why)) = ready_to_check(auto) {
        st.outcome = outcome;
        st.why = why;
        set_pending(matches!(outcome, Outcome::Offline | Outcome::Metered));
        save(&st);
        // A restart may have finished even with no network.
        post_notices(&notify::system_dir(), &st);
        return 0;
    }
    match refresh(&mut st, &mut rep) {
        Ok(()) => {
            st.outcome = Outcome::Ok;
            st.why.clear();
        }
        Err((outcome, why)) => {
            st.outcome = outcome;
            st.why = why;
        }
    }
    st.checked = now();
    set_pending(st.outcome == Outcome::Offline);
    save(&st);
    post_notices(&notify::system_dir(), &st);
    // The daily check refreshes the Store's list too, under this lock.
    if auto && st.outcome != Outcome::Offline {
        crate::store::daily();
    }
    0
}

/// Network, metering and the clock, before any traffic.
fn ready_to_check(auto: bool) -> Result<(), (Outcome, String)> {
    if !online() {
        return Err((Outcome::Offline, "No network".into()));
    }
    if auto && metered() {
        return Err((
            Outcome::Metered,
            "Waits for a network that isn't metered".into(),
        ));
    }
    if clock_behind() {
        return Err((Outcome::Clock, "The clock is behind".into()));
    }
    Ok(())
}

/// `apt-get update`, then what an upgrade would bring.
fn refresh(st: &mut State, rep: &mut Reporter) -> Result<(), (Outcome, String)> {
    rep.phase(Phase::Lists, "");
    let (code, out) = apt(
        "apt-get",
        &["update", "-q", "--error-on=any", "-o", "APT::Status-Fd=3"],
        rep,
        |_| true,
    );
    if STOP.load(Ordering::SeqCst) {
        return Err((Outcome::Stopped, "Stopped".into()));
    }
    // --error-on=any: a source that failed, offline or unsigned, fails the
    // run instead of leaving old lists in place. Unless every one that
    // failed is a source someone else added: apt left it out, and ours and
    // Debian's lists are new.
    st.skipped.clear();
    if code != Some(0) {
        match apt::only_foreign(&apt::failed_sources(&out), &trusted_uris()) {
            Some(hosts) => {
                eprintln!("gh0st update: went on without {}", hosts.join(" "));
                st.skipped = hosts;
            }
            None => return Err(apt::failure(&out)),
        }
    }
    list_upgrades(st)
}

/// The sources the device updates from: Debian's and ours, as gh0st-base
/// and Settings write them.
fn trusted_uris() -> Vec<String> {
    let dir = std::env::var_os("GH0ST_APT_SOURCES").map_or_else(
        || "/etc/apt/sources.list.d".into(),
        std::path::PathBuf::from,
    );
    ["debian.sources", "gh0st.sources", "gh0st-edge.sources"]
        .iter()
        .filter_map(|f| std::fs::read_to_string(dir.join(f)).ok())
        .flat_map(|t| apt::uris(&t))
        .collect()
}

/// Fills `st` from a simulated upgrade, without touching the lists.
fn list_upgrades(st: &mut State) -> Result<(), (Outcome, String)> {
    let sim = simulate_upgrade()?;
    let (mut insts, held) = apt::simulate(&sim);
    // What pending migrations would add, listed like any update so the user
    // installs it.
    let extra = settle();
    if let Some(sim) = simulate_install(&extra) {
        for i in apt::simulate(&sim).0 {
            if !insts.iter().any(|x| x.name == i.name) {
                insts.push(i);
            }
        }
    }
    let wanted: Vec<String> = insts
        .iter()
        .map(|i| format!("{}={}", i.name, i.to))
        .collect();
    let records = if wanted.is_empty() {
        Vec::new()
    } else {
        let mut argv = vec!["apt-cache", "show", "--no-all-versions"];
        argv.extend(wanted.iter().map(String::as_str));
        apt::records(&run(&argv).unwrap_or_default())
    };
    let old = installed_kb(&insts.iter().map(|i| i.name.as_str()).collect::<Vec<_>>());
    let mut grow: i64 = 0;
    st.packages = insts
        .iter()
        .map(|i| {
            let r = records
                .iter()
                .find(|r| r.name == i.name && r.version == i.to);
            let new_kb = r.map_or(0, |r| r.installed_kb) as i64;
            let old_kb = old
                .iter()
                .find(|(n, _)| *n == i.name)
                .map_or(0, |(_, k)| *k) as i64;
            grow += new_kb - old_kb;
            Package {
                name: i.name.clone(),
                from: i.from.clone(),
                to: i.to.clone(),
                size: r.map_or(0, |r| r.size),
                group: Group::of_origin(&i.origin),
                restart: Restart::of(&i.name),
                summary: r.map(|r| r.summary.clone()).unwrap_or_default(),
            }
        })
        .collect();
    st.packages
        .sort_by(|a, b| a.group.cmp(&b.group).then_with(|| a.name.cmp(&b.name)));
    st.held = held;
    st.grow = grow.max(0) as u64 * 1024;
    list_unused(st);
    Ok(())
}

/// `apt-get -s upgrade`, after it writes the pins that keep each launcher
/// app from another archive's package of its name (`apt::kept_apps`). The
/// real upgrade reads the same pins (`pins_option`).
fn simulate_upgrade() -> Result<String, (Outcome, String)> {
    let pins = pins_path();
    let _ = std::fs::remove_file(&pins);
    let opt = pins_option();
    let argv = [
        "apt-get",
        "-s",
        "-q",
        "-o",
        &opt,
        "upgrade",
        "--with-new-pkgs",
    ];
    let sim = run(&argv).map_err(|e| (Outcome::Error, e))?;
    let insts = apt::simulate(&sim).0;
    let kept = apt::kept_apps(&insts, launcher_app);
    if kept.is_empty() {
        return Ok(sim);
    }
    let names: Vec<&str> = kept.iter().map(|i| i.name.as_str()).collect();
    eprintln!("gh0st update: keeping {}", names.join(" "));
    std::fs::write(&pins, apt::pins(&kept))
        .map_err(|e| (Outcome::Error, format!("{}: {e}", pins.display())))?;
    run(&argv).map_err(|e| (Outcome::Error, e))
}

/// The engine's own apt preferences, in the run folder: apt reads a file
/// that isn't there as none.
fn pins_path() -> std::path::PathBuf {
    gh0st_core::update::run_dir().join("apps.pref")
}

fn pins_option() -> String {
    format!("Dir::Etc::Preferences={}", pins_path().display())
}

/// Whether `name` puts an app in the launcher's folder, as every Store app
/// does. `$GH0ST_DPKG_INFO` stands in for dpkg's folder in tests.
fn launcher_app(name: &str) -> bool {
    let dir = std::env::var_os("GH0ST_DPKG_INFO").map_or_else(
        || std::path::PathBuf::from("/var/lib/dpkg/info"),
        std::path::PathBuf::from,
    );
    [format!("{name}.list"), format!("{name}:arm64.list")]
        .iter()
        .filter_map(|f| std::fs::read_to_string(dir.join(f)).ok())
        .any(|t| {
            t.lines().any(|l| {
                l.starts_with("/usr/share/APPLaunch/applications/") && l.ends_with(".desktop")
            })
        })
}

/// What autoremove would take now, with what each frees. A simulation
/// that fails lists none: unused packages never fail a check.
fn list_unused(st: &mut State) {
    let found = simulate_autoremove();
    let names: Vec<&str> = found.iter().map(|(n, _)| n.as_str()).collect();
    let mut about = std::collections::HashMap::new();
    if !names.is_empty() {
        let mut argv = vec![
            "dpkg-query",
            "-W",
            "-f",
            "${Package}\t${Installed-Size}\t${binary:Summary}\n",
        ];
        argv.extend(&names);
        for l in run(&argv).unwrap_or_default().lines() {
            let mut f = l.splitn(3, '\t');
            if let (Some(n), Some(k), s) = (f.next(), f.next(), f.next()) {
                let kb: u64 = k.trim().parse().unwrap_or(0);
                about.insert(n.to_string(), (kb * 1024, s.unwrap_or("").to_string()));
            }
        }
    }
    st.unused = found
        .into_iter()
        .map(|(name, version)| {
            let (size, summary) = about.remove(&name).unwrap_or_default();
            Unused {
                name,
                version,
                size,
                summary,
            }
        })
        .collect();
}

/// `apt-get -s autoremove`, keeping Gh0st OS and the kernel set.
fn simulate_autoremove() -> Vec<(String, String)> {
    let r = autoremove_sim().and_then(|found| {
        if keep_old_extras(&found) {
            autoremove_sim()
        } else {
            Ok(found)
        }
    });
    r.unwrap_or_else(|e| {
        eprintln!("gh0st update: autoremove: {e}");
        Vec::new()
    })
}

fn autoremove_sim() -> Result<Vec<(String, String)>, String> {
    let keep = unused::keep_args();
    let mut argv = vec!["apt-get", "-s", "-q"];
    argv.extend(keep.iter().map(String::as_str));
    argv.push("autoremove");
    run(&argv).map(|out| unused::removes(&out))
}

/// Once: the Store's old extras that autoremove would take, while a Store
/// app is installed, are marked manual, so the apps that used them keep
/// them. True when it marked any.
fn keep_old_extras(found: &[(String, String)]) -> bool {
    use gh0st_core::store;
    let done = gh0st_core::update::state_dir().join("store-extras-kept");
    if done.exists() {
        return false;
    }
    let apps = store::Catalog::load().is_some_and(|c| !store::installed_apps(&c).is_empty());
    let keep = if apps {
        unused::old_extras(found)
    } else {
        Vec::new()
    };
    if !keep.is_empty() {
        let mut argv = vec!["apt-mark", "manual"];
        argv.extend(keep.iter().map(String::as_str));
        if let Err(e) = run(&argv) {
            eprintln!("gh0st update: apt-mark: {e}");
            return false;
        }
    }
    let _ = std::fs::create_dir_all(gh0st_core::update::state_dir());
    if let Err(e) = std::fs::write(&done, "") {
        eprintln!("gh0st update: {}: {e}", done.display());
    }
    !keep.is_empty()
}

/// `gh0st update autoremove`, which the user starts from the Updates
/// menu: removes the unused packages the last check showed that are still
/// unused, then lists again. One that became unused since waits for the
/// next check, so the user sees it first.
fn autoremove() -> i32 {
    let _lock = match lock() {
        Ok(l) => l,
        Err(e) => {
            eprintln!("gh0st update: lock: {e}");
            return 1;
        }
    };
    let mut st = State::load();
    clear_done_restart(&mut st);
    let mut rep = Reporter::new(true);
    let seen: Vec<String> = st.unused.iter().map(|u| u.name.clone()).collect();
    let gone: Vec<String> = simulate_autoremove()
        .into_iter()
        .map(|(n, _)| n)
        .filter(|n| seen.contains(n))
        .collect();
    rep.p.item = UNUSED_ITEM.into();
    rep.p.m = gone.len() as u32;
    let r = remove_exactly(&mut rep, &gone, UNUSED_ITEM);
    let _ = list_upgrades(&mut st);
    match r {
        Ok(()) => {
            st.outcome = Outcome::Ok;
            st.why.clear();
        }
        Err(why) => {
            st.outcome = Outcome::Error;
            st.why = why;
        }
    }
    save(&st);
    post_notices(&notify::system_dir(), &st);
    0
}

/// Marks done the migrations that hold already, and returns the packages
/// the rest still want.
fn settle() -> Vec<String> {
    let pending = migrate::pending(&migrate::dir(), &migrate::done_path());
    if pending.is_empty() {
        return Vec::new();
    }
    let names: Vec<&str> = pending
        .iter()
        .flat_map(|m| m.install.iter().chain(&m.remove).map(String::as_str))
        .collect();
    let have = installed(&names);
    if let Err(e) = migrate::mark_done(&migrate::done_path(), &migrate::complete(&pending, &have)) {
        eprintln!("gh0st update: migrations: {e}");
    }
    migrate::missing(&pending, &have)
}

/// `apt-get -s install` of `pkgs`. None when there are none, or apt can't:
/// a migration that names a package the archive lacks waits, and never
/// fails a check.
fn simulate_install(pkgs: &[String]) -> Option<String> {
    if pkgs.is_empty() {
        return None;
    }
    let mut argv = vec!["apt-get", "-s", "-q", "install"];
    argv.extend(pkgs.iter().map(String::as_str));
    run(&argv)
        .map_err(|e| eprintln!("gh0st update: migrations: {e}"))
        .ok()
}

/// Which of `names` dpkg has installed.
fn installed(names: &[&str]) -> HashSet<String> {
    let Ok(out) = Command::new("dpkg-query")
        .args(["-W", "-f", "${Package}\t${db:Status-Status}\n"])
        .args(names)
        .env("LC_ALL", "C.UTF-8")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
    else {
        return HashSet::new();
    };
    // dpkg-query fails when any name is unknown, and still lists the rest.
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| {
            let (n, st) = l.split_once('\t')?;
            (st.trim() == "installed").then(|| n.to_string())
        })
        .collect()
}

fn installed_kb(names: &[&str]) -> Vec<(String, u64)> {
    if names.is_empty() {
        return Vec::new();
    }
    let mut argv = vec!["dpkg-query", "-W", "-f", "${Package}\t${Installed-Size}\n"];
    argv.extend(names);
    run(&argv)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| {
            let (n, k) = l.split_once('\t')?;
            Some((n.to_string(), k.trim().parse().ok()?))
        })
        .collect()
}

fn install() -> i32 {
    let _lock = match lock() {
        Ok(l) => l,
        Err(e) => {
            eprintln!("gh0st update: lock: {e}");
            return 1;
        }
    };
    let mut st = State::load();
    // A restart already done is not owed again by this install.
    clear_done_restart(&mut st);
    let mut rep = Reporter::new(true);
    let result = install_steps(&mut st, &mut rep);
    match result {
        Ok(()) => {
            st.outcome = Outcome::Ok;
            st.why.clear();
        }
        Err((outcome, why)) => {
            st.outcome = outcome;
            st.why = why;
        }
    }
    save(&st);
    post_notices(&notify::system_dir(), &st);
    0
}

fn install_steps(st: &mut State, rep: &mut Reporter) -> Result<(), (Outcome, String)> {
    if now().saturating_sub(st.checked) > LISTS_FRESH_SECS || st.packages.is_empty() {
        ready_to_check(false)?;
        refresh(st, rep)?;
        st.checked = now();
    }
    if st.packages.is_empty() {
        return Ok(());
    }
    power_ok(st.kernel())?;
    space_ok(st)?;
    if dpkg_interrupted() {
        rep.phase(Phase::Install, "an earlier install");
        configure_pending(rep).map_err(|e| (Outcome::Error, e))?;
    }
    // What this install puts in: the list, and what migrations add below.
    let mut wanted: HashSet<String> = st.packages.iter().map(|p| p.name.clone()).collect();
    // The list holds migration packages and their libraries too: only
    // apt knows which of them the upgrade itself brings.
    let extra = settle();
    // Also writes the pins the upgrade reads.
    let sim = simulate_upgrade()?;
    let count = if extra.is_empty() {
        st.packages.len() as u32
    } else {
        apt::simulate(&sim).0.len() as u32
    };
    let needs = st.needs();
    let total = st.download();
    let mut retried = false;
    while count > 0 || extra.is_empty() {
        let (code, out) = apt_get(rep, count, total, &["upgrade", "--with-new-pkgs"]);
        if code == Some(0) {
            break;
        }
        if STOP.load(Ordering::SeqCst) {
            return Err((Outcome::Stopped, "Stopped".into()));
        }
        if !retried && apt::retryable(&out) {
            retried = true;
            refresh(st, rep)?;
            // The fresh lists may want more room, or a new kernel.
            power_ok(st.kernel())?;
            space_ok(st)?;
            continue;
        }
        return Err(apt::failure(&out));
    }
    // SAFETY: sync has no failure mode.
    unsafe { libc::sync() };
    st.installed = now();
    st.restart = st.restart.max(needs);
    let migrated = migrate(st, rep, &mut wanted);
    rep.phase(Phase::Clean, "");
    let _ = run(&["apt-get", "clean"]);
    // The install worked; a list that fails now is only stale until the
    // next check, not an error.
    if let Err((_, why)) = list_upgrades(st) {
        eprintln!("gh0st update: listing after the install: {why}");
        st.packages.clear();
    }
    // Whatever is still listed didn't go in.
    st.installed_count = wanted
        .iter()
        .filter(|n| !st.packages.iter().any(|p| &p.name == *n))
        .count() as u32;
    migrated
}

/// After the upgrade, which may have brought new migrations: installs
/// what they want, then marks them done. A failure leaves them pending for
/// the next install. Adds what it lists to `wanted`.
fn migrate(
    st: &mut State,
    rep: &mut Reporter,
    wanted: &mut HashSet<String>,
) -> Result<(), (Outcome, String)> {
    remove_unwanted(rep);
    let extra = settle();
    if simulate_install(&extra).is_none() {
        return Ok(());
    }
    // Sizes and the restart for what it adds, for the checks below.
    list_upgrades(st)?;
    wanted.extend(st.packages.iter().map(|p| p.name.clone()));
    power_ok(st.kernel())?;
    space_ok(st)?;
    let count = st.packages.len() as u32;
    let needs = st.needs();
    let mut args = vec!["install"];
    args.extend(extra.iter().map(String::as_str));
    let (code, out) = apt_get(rep, count, st.download(), &args);
    if code != Some(0) {
        if STOP.load(Ordering::SeqCst) {
            return Err((Outcome::Stopped, "Stopped".into()));
        }
        return Err(apt::failure(&out));
    }
    // SAFETY: sync has no failure mode.
    unsafe { libc::sync() };
    st.restart = st.restart.max(needs);
    let left = settle();
    if !left.is_empty() {
        eprintln!("gh0st update: migrations still want {}", left.join(" "));
    }
    Ok(())
}

/// Removes what pending migrations want gone, when apt would take nothing
/// else with it. Otherwise the migration stays pending and says why.
fn remove_unwanted(rep: &mut Reporter) {
    let pending = migrate::pending(&migrate::dir(), &migrate::done_path());
    let names: Vec<&str> = pending
        .iter()
        .flat_map(|m| m.remove.iter().map(String::as_str))
        .collect();
    let gone = migrate::unwanted(&pending, &installed(&names));
    if let Err(why) = remove_exactly(rep, &gone, "migrations") {
        eprintln!("gh0st update: migrations: {why}");
    }
}

/// Removes `gone` when apt's simulation takes nothing else with it.
/// Otherwise nothing goes, and the error says why.
fn remove_exactly(rep: &mut Reporter, gone: &[String], what: &str) -> Result<(), String> {
    if gone.is_empty() {
        return Ok(());
    }
    let mut sim = vec!["apt-get", "-s", "-q", "remove"];
    sim.extend(gone.iter().map(String::as_str));
    let Ok(out) = run(&sim) else {
        return Err(format!("apt can't remove {}", gone.join(" ")));
    };
    let more: Vec<&str> = out
        .lines()
        .filter_map(|l| l.strip_prefix("Remv ")?.split_whitespace().next())
        .filter(|n| !gone.iter().any(|g| g == n))
        .collect();
    if !more.is_empty() {
        return Err(format!("Removing them would take {} too", more.join(", ")));
    }
    rep.phase(Phase::Install, what);
    let mut args = vec![
        "-y",
        "-q",
        "-o",
        "APT::Status-Fd=3",
        "-o",
        "DPkg::Lock::Timeout=120",
        "remove",
    ];
    args.extend(gone.iter().map(String::as_str));
    let (code, out) = apt("apt-get", &args, rep, |_| false);
    if code != Some(0) {
        return Err(apt::failure(&out).1);
    }
    Ok(())
}

/// `apt-get` with `verb`: the upgrade, or a migration's install. Stop works
/// until dpkg starts; past that the engine finishes, whatever asks.
fn apt_get(rep: &mut Reporter, count: u32, total: u64, verb: &[&str]) -> (Option<i32>, String) {
    rep.p.phase = Phase::Download;
    rep.p.total = total;
    rep.p.m = count;
    rep.write(true);
    let mut dpkg = false;
    let pins = pins_option();
    let mut args = vec![
        "-y",
        "-q",
        "-o",
        &pins,
        "-o",
        "APT::Status-Fd=3",
        "-o",
        "Dpkg::Options::=--force-confdef",
        "-o",
        "Dpkg::Options::=--force-confold",
        "-o",
        "DPkg::Lock::Timeout=120",
    ];
    args.extend_from_slice(verb);
    apt("apt-get", &args, rep, |s| {
        dpkg |= matches!(s, apt::Status::Pm { .. });
        !dpkg
    })
}

/// Runs an apt program with Status-Fd on fd 3. Status lines update `rep`;
/// `stoppable` hears each one and says whether SIGTERM may still stop the
/// run. Returns the exit code and the tail of its output.
pub(crate) fn apt(
    program: &str,
    args: &[&str],
    rep: &mut Reporter,
    stoppable: impl FnMut(&apt::Status) -> bool,
) -> (Option<i32>, String) {
    apt_within(program, args, rep, stoppable, APT_QUIET_MS)
}

/// [`apt`] with the silence that counts as stuck. No exit code when it was
/// killed for it.
fn apt_within(
    program: &str,
    args: &[&str],
    rep: &mut Reporter,
    mut stoppable: impl FnMut(&apt::Status) -> bool,
    quiet_ms: u64,
) -> (Option<i32>, String) {
    let Ok((status_r, status_w)) = pipe() else {
        return (None, "pipe failed".into());
    };
    let w = status_w.as_raw_fd();
    let mut cmd = Command::new(program);
    cmd.args(args)
        .env("DEBIAN_FRONTEND", "noninteractive")
        .env("APT_LISTCHANGES_FRONTEND", "none")
        .env("LC_ALL", "C.UTF-8")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    // SAFETY: dup2 and close are async-signal-safe.
    unsafe {
        cmd.pre_exec(move || {
            if libc::dup2(w, 3) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return (None, format!("{program}: {e}")),
    };
    drop(status_w);
    let mut out_pipe = child.stdout.take();
    let mut err_pipe = child.stderr.take();
    let mut status_file = std::fs::File::from(status_r);
    let fds: Vec<RawFd> = [
        Some(status_file.as_raw_fd()),
        out_pipe.as_ref().map(|p| p.as_raw_fd()),
        err_pipe.as_ref().map(|p| p.as_raw_fd()),
    ]
    .into_iter()
    .flatten()
    .collect();
    for &fd in &fds {
        let _ = gh0st_core::rt::set_nonblock_cloexec(fd);
    }
    let mut out = String::new();
    let mut partial = String::new();
    let mut open = [true, out_pipe.is_some(), err_pipe.is_some()];
    let mut can_stop = true;
    let mut signalled = false;
    let pgid = child.id() as i32;
    let mut heard = gh0st_core::rt::now_ms();
    let mut exited: Option<(u64, Option<i32>)> = None;
    let mut stuck = false;
    while open.iter().any(|&o| o) {
        if STOP.load(Ordering::SeqCst) && can_stop && !signalled {
            // SAFETY: signalling our own child.
            unsafe { libc::kill(pgid, libc::SIGTERM) };
            signalled = true;
        }
        let now = gh0st_core::rt::now_ms();
        if exited.is_none()
            && let Ok(Some(s)) = child.try_wait()
        {
            exited = Some((now, s.code()));
        }
        if exited.is_some_and(|(at, _)| now >= at + EXIT_GRACE_MS) {
            break;
        }
        if exited.is_none() && now >= heard + quiet_ms {
            // SAFETY: the child leads its own group; this kills only it.
            unsafe { libc::kill(-pgid, libc::SIGKILL) };
            stuck = true;
            break;
        }
        let mut pfds: Vec<libc::pollfd> =
            fds.iter().map(|&fd| gh0st_core::rt::pollfd(fd)).collect();
        let until = (now + 500).min(heard + quiet_ms);
        let _ = gh0st_core::rt::wait(&mut pfds, Some(until));
        let mut buf = [0u8; 4096];
        for (i, pfd) in pfds.iter().enumerate() {
            if !open[i] || pfd.revents == 0 {
                continue;
            }
            heard = gh0st_core::rt::now_ms();
            let n = match i {
                0 => status_file.read(&mut buf),
                1 => out_pipe.as_mut().map_or(Ok(0), |p| p.read(&mut buf)),
                _ => err_pipe.as_mut().map_or(Ok(0), |p| p.read(&mut buf)),
            };
            match n {
                Ok(0) => open[i] = false,
                Ok(n) => {
                    let text = String::from_utf8_lossy(&buf[..n]);
                    if i == 0 {
                        partial.push_str(&text);
                        while let Some(nl) = partial.find('\n') {
                            let line: String = partial.drain(..=nl).collect();
                            let s = apt::status(line.trim_end());
                            can_stop = stoppable(&s);
                            report(rep, &s);
                        }
                    } else {
                        out.push_str(&text);
                        if out.len() > OUT_MAX {
                            let cut = out.len() - OUT_MAX;
                            let cut = (cut..out.len())
                                .find(|&c| out.is_char_boundary(c))
                                .unwrap_or(cut);
                            out.drain(..cut);
                        }
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(_) => open[i] = false,
            }
        }
    }
    let code = match exited {
        Some((_, code)) => code,
        None => child.wait().ok().and_then(|s| s.code()),
    };
    if stuck {
        // Reaped so no zombie is left; the group is dead.
        let _ = child.wait();
        out.push_str(&format!(
            "\n{program} did nothing for {} min",
            quiet_ms / 60_000
        ));
        rep.write(true);
        return (None, out);
    }
    rep.write(true);
    (code, out)
}

/// Finishes an install dpkg left half done. Unattended: a changed config
/// file keeps the user's version rather than ask a question no one sees.
pub(crate) fn configure_pending(rep: &mut Reporter) -> Result<(), String> {
    let (code, out) = apt(
        "dpkg",
        &[
            "--force-confdef",
            "--force-confold",
            "--status-fd",
            "3",
            "--configure",
            "-a",
        ],
        rep,
        |_| false,
    );
    match code {
        Some(0) => Ok(()),
        _ => Err(apt::failure(&out).1),
    }
}

/// One Status-Fd line into the progress file.
fn report(rep: &mut Reporter, s: &apt::Status) {
    let p = &mut rep.p;
    match s {
        apt::Status::Dl { percent, n, m } => {
            if p.phase == Phase::Lists {
                // The percent stays 0 for most of a list fetch: the file
                // count says more.
                p.n = *n;
                p.m = *m;
                let files = (*n * 100).checked_div(*m).unwrap_or(0);
                p.percent = Some(files.max(*percent as u32).min(100) as u8);
            } else {
                p.phase = Phase::Download;
                p.percent = Some(percent.clamp(0.0, 100.0) as u8);
                p.done = (p.total as f64 * (*percent as f64) / 100.0) as u64;
            }
        }
        apt::Status::Pm { pkg, percent, what } => {
            if p.phase != Phase::Install {
                p.phase = Phase::Install;
                p.n = 0;
                rep.installed = 0;
            }
            if what.starts_with("Installed ") {
                rep.installed += 1;
            }
            // A big upgrade unpacks every package before it configures any.
            // Its "Installed" lines alone would hold the count near 0 for
            // most of the run, and apt's percent alone can stop short of 100.
            let done = (percent.clamp(0.0, 100.0) * p.m as f32 / 100.0) as u32;
            p.n = p.n.max(rep.installed.max(done).min(p.m.max(1)));
            p.percent = Some(percent.clamp(0.0, 100.0) as u8);
            if !rep.keep_item {
                p.item = pkg.clone();
            }
        }
        _ => return,
    }
    rep.write(false);
}

/// A close-on-exec pipe. Blocking: apt's end becomes its fd 3, and a
/// non-blocking Status-Fd would lose lines.
fn pipe() -> std::io::Result<(OwnedFd, OwnedFd)> {
    let mut fds = [0; 2];
    // SAFETY: pipe fills two descriptors we then own; fcntl sets a flag on
    // each.
    unsafe {
        if libc::pipe(fds.as_mut_ptr()) != 0 {
            return Err(std::io::Error::last_os_error());
        }
        for fd in fds {
            libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
        }
        Ok((OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])))
    }
}

/// A short program's stdout, or its error.
pub(crate) fn run(argv: &[&str]) -> Result<String, String> {
    let out = Command::new(argv[0])
        .args(&argv[1..])
        .env("LC_ALL", "C.UTF-8")
        .env("DEBIAN_FRONTEND", "noninteractive")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("{}: {e}", argv[0]))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(apt::failure(&err).1);
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// A default route, IPv4 or IPv6.
pub(crate) fn online() -> bool {
    let v4 = std::fs::read_to_string("/proc/net/route").unwrap_or_default();
    let has_v4 = v4
        .lines()
        .skip(1)
        .any(|l| l.split_whitespace().nth(1) == Some("00000000"));
    let v6 = std::fs::read_to_string("/proc/net/ipv6_route").unwrap_or_default();
    let has_v6 = v6.lines().any(|l| {
        let f: Vec<&str> = l.split_whitespace().collect();
        f.len() >= 10 && f[0] == "00000000000000000000000000000000" && f[1] == "00" && f[9] != "lo"
    });
    has_v4 || has_v6
}

/// NetworkManager calls a connected device metered: a phone's hotspot.
pub(crate) fn metered() -> bool {
    run(&[
        "nmcli",
        "-t",
        "-f",
        "GENERAL.STATE,GENERAL.METERED",
        "device",
        "show",
    ])
    .unwrap_or_default()
    .lines()
    .collect::<Vec<_>>()
    .windows(2)
    .any(|w| w[0].contains("(connected)") && w[1].starts_with("GENERAL.METERED:yes"))
}

/// Earlier than the last thing dpkg did: apt would call every signature
/// "not valid yet".
pub(crate) fn clock_behind() -> bool {
    let Ok(m) = std::fs::metadata("/var/lib/dpkg/status").and_then(|m| m.modified()) else {
        return false;
    };
    let then = m
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    now() + 86_400 < then
}

pub(crate) fn dpkg_interrupted() -> bool {
    std::fs::read_dir("/var/lib/dpkg/updates").is_ok_and(|mut d| d.next().is_some())
}

/// An install needs 30% or the charger. The kernel set gets its own
/// outcome: a cut there can stop the device booting. No battery found (a
/// bench supply): fine.
pub(crate) fn power_ok(kernel: bool) -> Result<(), (Outcome, String)> {
    // `$GH0ST_POWER_SUPPLY`: a fake tree, so a test never reads the host's.
    let root = std::env::var_os("GH0ST_POWER_SUPPLY").map_or_else(
        || "/sys/class/power_supply".into(),
        std::path::PathBuf::from,
    );
    match battery::find(&root).as_deref().and_then(battery::sample) {
        Some(r) => battery_ok(kernel, r),
        None => Ok(()),
    }
}

fn battery_ok(kernel: bool, r: battery::Reading) -> Result<(), (Outcome, String)> {
    if r.charging || r.percent >= MIN_BATTERY {
        return Ok(());
    }
    let outcome = if kernel {
        Outcome::BatteryKernel
    } else {
        Outcome::Battery
    };
    Err((
        outcome,
        format!("Battery at {}%: charge it first", r.percent),
    ))
}

fn space_ok(st: &State) -> Result<(), (Outcome, String)> {
    let need = st.download() + st.grow + SPARE_BYTES;
    let free = free_bytes("/var/cache/apt/archives").min(free_bytes("/"));
    if free < need {
        return Err((
            Outcome::Space,
            format!(
                "Needs {} free, {} is",
                update::size_text(need),
                update::size_text(free)
            ),
        ));
    }
    Ok(())
}

pub(crate) fn free_bytes(path: &str) -> u64 {
    let Ok(c) = std::ffi::CString::new(path) else {
        return u64::MAX;
    };
    // SAFETY: statvfs fills a zeroed struct for a NUL-terminated path.
    unsafe {
        let mut s: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(c.as_ptr(), &mut s) != 0 {
            return u64::MAX;
        }
        s.f_bavail as u64 * s.f_frsize as u64
    }
}

/// A restart the last install needed has happened: the device booted, or
/// the shell started, after it.
fn clear_done_restart(st: &mut State) {
    if update::restart_done(st) {
        st.restart = Restart::None;
    }
}

/// The notices in `dir`: updates ready, and a restart owed. Each is
/// removed once it is no longer true.
fn post_notices(dir: &Path, st: &State) {
    let n = st.packages.len();
    // Still true after a failed run: the list is what the last good check
    // found.
    let ready = (n > 0).then(|| {
        let mut ready = Notice {
            tag: TAG.into(),
            title: if n == 1 {
                "1 update ready".into()
            } else {
                format!("{n} updates ready")
            },
            body: summary(st),
            count: n as u32,
            time: now(),
            until: Until::Poster,
            ..Notice::default()
        };
        // The same news again keeps its time, so a dismissed notice stays
        // dismissed until something changes.
        let old = notify::read_dir(dir, true)
            .into_iter()
            .find(|o| o.app == POSTER && o.tag == TAG);
        if let Some(o) = old.filter(|o| o.title == ready.title && o.body == ready.body) {
            ready.time = o.time;
        }
        ready
    });
    let restart = (st.restart != Restart::None).then(|| Notice {
        tag: RESTART_TAG.into(),
        title: "Restart to finish updating".into(),
        body: match st.restart {
            Restart::Device => "The new kernel and system start then".into(),
            _ => "Gh0st restarts. Open apps close".into(),
        },
        tone: notify::Tone::Warning,
        // The install's time, as `update::restart_done` counts: the shell
        // hides it once the device or Gh0st starts after the install, even
        // before the engine runs again.
        time: st.installed,
        until: match st.restart {
            Restart::Device => Until::Boot,
            _ => Until::Shell,
        },
        ..Notice::default()
    });
    for (tag, notice) in [(TAG, ready), (RESTART_TAG, restart)] {
        match notice {
            Some(mut n) => {
                n.app = POSTER.into();
                n.open = APP.into();
                if let Err(e) = notify::post(dir, &n) {
                    eprintln!("gh0st update: notice: {e}");
                }
            }
            None => {
                let _ = notify::remove(dir, POSTER, tag);
            }
        }
    }
}

/// "Gh0st 0.5, 3 security fixes · 34 MB"
fn summary(st: &State) -> String {
    let mut parts = Vec::new();
    if let Some(g) = st.packages.iter().find(|p| p.name == "gh0st") {
        parts.push(format!("Gh0st {}", short_version(&g.to)));
    }
    if st.kernel() {
        parts.push("new kernel".into());
    }
    match st.count(Group::Security) {
        0 => {}
        1 => parts.push("1 security fix".into()),
        n => parts.push(format!("{n} security fixes")),
    }
    let size = update::size_text(st.download());
    if parts.is_empty() {
        size
    } else {
        format!("{} · {size}", parts.join(", "))
    }
}

/// "0.5.0" from "0.5.0+202611221733.35a14dd".
pub fn short_version(v: &str) -> &str {
    v.split('+').next().unwrap_or(v)
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_install_needs_30_percent_or_the_charger() {
        let at = |percent, charging| battery::Reading { percent, charging };
        let outcome = |kernel, r| battery_ok(kernel, r).err().map(|e| e.0);
        assert_eq!(outcome(true, at(30, false)), None);
        assert_eq!(outcome(true, at(29, false)), Some(Outcome::BatteryKernel));
        assert_eq!(outcome(true, at(5, true)), None, "the charger is in");
        assert_eq!(outcome(false, at(29, false)), Some(Outcome::Battery));
        assert_eq!(outcome(false, at(5, true)), None);
    }

    use super::*;

    fn scratch_reporter(name: &str) -> Reporter {
        let dir = std::env::temp_dir().join(format!("gh0st-apt-{name}-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        Reporter::at(dir.join("progress"), true)
    }

    #[test]
    fn only_root_can_hold_the_lock_and_anyone_sees_it_held() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("gh0st-lock-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // An older engine's lock, open to all.
        std::fs::write(dir.join("lock"), "").unwrap();
        std::fs::set_permissions(dir.join("lock"), std::fs::Permissions::from_mode(0o644)).unwrap();
        let held = lock_with(&dir, libc::LOCK_EX | libc::LOCK_NB)
            .unwrap()
            .unwrap();
        let mode = std::fs::metadata(dir.join("lock"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
        assert!(update::engine_running_at(&dir.join("busy")));
        assert!(
            lock_with(&dir, libc::LOCK_EX | libc::LOCK_NB)
                .unwrap()
                .is_none()
        );
        drop(held);
        // Another test forking at this moment holds a copy until its exec.
        let idle = (0..100).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(10));
            !update::engine_running_at(&dir.join("busy"))
        });
        assert!(idle);
    }

    #[test]
    fn a_silent_run_is_killed_with_its_group() {
        let mut rep = scratch_reporter("quiet");
        let t = std::time::Instant::now();
        // The grandchild keeps the pipes open: only a group kill ends it.
        let (code, out) = apt_within(
            "sh",
            &["-c", "sleep 30 & sleep 30"],
            &mut rep,
            |_| true,
            300,
        );
        assert_eq!(code, None);
        assert!(out.contains("did nothing"), "{out}");
        assert!(t.elapsed().as_secs() < 5, "took {:?}", t.elapsed());
    }

    #[test]
    fn a_daemon_holding_the_pipes_doesnt_hold_the_engine() {
        let mut rep = scratch_reporter("daemon");
        let t = std::time::Instant::now();
        let (code, _) = apt_within(
            "sh",
            &["-c", "sleep 30 & echo done; exit 0"],
            &mut rep,
            |_| true,
            60_000,
        );
        assert_eq!(code, Some(0));
        assert!(t.elapsed().as_secs() < 5, "took {:?}", t.elapsed());
    }

    fn pkg(name: &str, group: Group, size: u64) -> Package {
        Package {
            name: name.into(),
            to: "0.5.0+202611221733.35a14dd".into(),
            size,
            group,
            restart: Restart::of(name),
            ..Package::default()
        }
    }

    #[test]
    fn the_summary_names_what_matters() {
        let st = State {
            packages: vec![
                pkg("gh0st", Group::Gh0st, 4_100_000),
                pkg("gh0st-kernel", Group::Gh0st, 21_000_000),
                pkg("openssl", Group::Security, 2_000_000),
                pkg("libssl3t64", Group::Security, 2_000_000),
                pkg("tzdata", Group::System, 300_000),
            ],
            ..State::default()
        };
        assert_eq!(
            summary(&st),
            "Gh0st 0.5.0, new kernel, 2 security fixes · 29 MB"
        );
        let small = State {
            packages: vec![pkg("tzdata", Group::System, 300_000)],
            ..State::default()
        };
        assert_eq!(summary(&small), "300 kB");
    }

    #[test]
    fn a_status_stream_moves_the_progress() {
        let mut rep = Reporter::new(true);
        rep.p.phase = Phase::Download;
        rep.p.total = 1000;
        rep.p.m = 2;
        report(
            &mut rep,
            &apt::status("dlstatus:2:50.0000:Retrieving file 2 of 4"),
        );
        assert_eq!((rep.p.percent, rep.p.done), (Some(50), 500));
        report(
            &mut rep,
            &apt::status("pmstatus:libc6:10.0:Unpacking libc6 (arm64)"),
        );
        assert_eq!(rep.p.phase, Phase::Install);
        report(
            &mut rep,
            &apt::status("pmstatus:libc6:40.0:Installed libc6 (arm64)"),
        );
        report(
            &mut rep,
            &apt::status("pmstatus:gh0st:90.0:Installed gh0st (arm64)"),
        );
        report(
            &mut rep,
            &apt::status("pmstatus:x:95.0:Installed x (arm64)"),
        );
        assert_eq!((rep.p.n, rep.p.m, rep.p.item.as_str()), (2, 2, "x"));
        std::mem::forget(rep);
    }

    #[test]
    fn unpacking_alone_moves_the_count() {
        let mut rep = Reporter::new(true);
        rep.p.m = 174;
        for (pct, pkg) in [(1.0, "a"), (20.0, "b"), (45.5, "c")] {
            report(
                &mut rep,
                &apt::status(&format!("pmstatus:{pkg}:{pct}:Unpacking {pkg} (arm64)")),
            );
        }
        assert_eq!(rep.p.n, 79);
        report(
            &mut rep,
            &apt::status("pmstatus:c:10.0:Unpacking c (arm64)"),
        );
        assert_eq!(rep.p.n, 79, "the count never goes back");
        report(
            &mut rep,
            &apt::status("pmstatus:z:100.0:Installed z (arm64)"),
        );
        assert_eq!(rep.p.n, 174);
        std::mem::forget(rep);
    }

    #[test]
    fn the_count_reaches_the_total_only_at_the_end() {
        // apt's percent for an upgrade of 174: every package unpacks in the
        // first half, then each one's "Installed" line comes in the second.
        let m = 174;
        let mut rep = Reporter::new(true);
        rep.p.m = m;
        let mut lines = Vec::new();
        for i in 0..m {
            let pct = i as f32 * 50.0 / m as f32;
            lines.push(format!("pmstatus:p{i}:{pct}:Unpacking p{i} (arm64)"));
        }
        for i in 0..m {
            let pct = 50.0 + (i + 1) as f32 * 50.0 / m as f32;
            lines.push(format!("pmstatus:p{i}:{pct}:Installed p{i} (arm64)"));
        }
        let last = lines.len() - 1;
        let mut was = 0;
        for (k, line) in lines.iter().enumerate() {
            report(&mut rep, &apt::status(line));
            assert!(rep.p.n >= was, "back from {was} at {line}");
            if k < last {
                assert!(rep.p.n < m, "{} of {m} at {line}", rep.p.n);
            }
            was = rep.p.n;
        }
        assert_eq!(rep.p.n, m);

        // apt's percent can stop short: the Installed lines still finish it.
        let mut rep = Reporter::new(true);
        rep.p.m = 3;
        for pkg in ["a", "b", "c"] {
            report(
                &mut rep,
                &apt::status(&format!("pmstatus:{pkg}:10.0:Installed {pkg} (arm64)")),
            );
        }
        assert_eq!(rep.p.n, 3);
        report(
            &mut rep,
            &apt::status("pmstatus:d:99.0:Installed d (arm64)"),
        );
        assert_eq!(rep.p.n, 3, "never past the total");
        std::mem::forget(rep);
    }

    #[test]
    fn updates_and_a_restart_are_two_notices_that_end_on_their_own() {
        let dir = std::env::temp_dir().join(format!("gh0st-update-notices-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let read = |tag: &str| {
            notify::read_dir(&dir, true)
                .into_iter()
                .find(|n| n.tag == tag)
        };
        let mut st = State {
            packages: vec![pkg("tzdata", Group::System, 300_000)],
            ..State::default()
        };
        post_notices(&dir, &st);
        let ready = read(TAG).unwrap();
        assert_eq!(ready.title, "1 update ready");
        assert_eq!(ready.until, Until::Poster);
        assert_eq!(ready.open, APP);
        assert!(read(RESTART_TAG).is_none());

        // An install of gh0st that left one held back.
        st.installed = 1_796_904_448;
        st.restart = Restart::Shell;
        post_notices(&dir, &st);
        let restart = read(RESTART_TAG).unwrap();
        assert_eq!(restart.time, st.installed, "the install's time");
        assert_eq!(restart.until, Until::Shell);
        assert!(restart.over(0, st.installed + 1), "Gh0st started after it");
        assert!(!restart.over(0, st.installed - 1));
        assert_eq!(read(TAG).unwrap().time, ready.time, "the same news");

        st.restart = Restart::Device;
        post_notices(&dir, &st);
        assert_eq!(read(RESTART_TAG).unwrap().until, Until::Boot);

        // All done: both go.
        st.packages.clear();
        st.restart = Restart::None;
        post_notices(&dir, &st);
        assert!(notify::read_dir(&dir, true).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
