//! Starting `gh0st-webd` and talking to it, as an SDK sidecar.

use crate::jail::{self, Host};
use crate::proto::{Cmd, Event};
use gh0st_app::frames::Ring;
use gh0st_app::sidecar::{self, Env, Link, Sidecar};
use std::fs::DirBuilder;
use std::io;
use std::os::fd::RawFd;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

pub const FD_ENV: &str = "GH0ST_WEBD_FD";
pub const RING_ENV: &str = "GH0ST_WEBD_RING";
const ENV: Env = Env {
    link: FD_ENV,
    ring: RING_ENV,
};
/// Overrides the helper's path. `fake` runs this binary's test helper.
pub const PATH_ENV: &str = "GH0ST_WEBD";
pub const DEFAULT_PATH: &str = "/usr/libexec/gh0st-webd";

/// The page's pictures take the slots in turn.
pub const SLOTS: u32 = 3;

/// Which helper runs.
#[derive(Clone, Debug)]
pub enum Source {
    /// A program: the real helper, or this binary with `--fake-helper`.
    Exec(Vec<String>),
    /// The fake helper on a thread, for tests and mockups.
    Fake,
    /// None at all: the helper is missing.
    Missing,
}

impl Source {
    /// The real helper, or what `GH0ST_WEBD` names.
    pub fn from_env() -> Source {
        match std::env::var(PATH_ENV).ok().as_deref() {
            Some("fake") => {
                let me = std::env::current_exe()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default();
                Source::Exec(vec![me, "--fake-helper".into()])
            }
            Some(p) if !p.is_empty() => Source::Exec(vec![p.into()]),
            _ => Source::Exec(vec![DEFAULT_PATH.into()]),
        }
    }
}

/// The two folders the helper may write in.
#[derive(Clone, Debug)]
pub struct Profile {
    /// Where pages keep their files: cookies, storage and the tabs not in
    /// front in `data`, copies that can go in `cache`, and the user's files
    /// on their way to a page.
    pub dir: PathBuf,
    pub downloads: PathBuf,
}

pub struct Helper {
    side: Sidecar,
}

impl Helper {
    /// Starts the helper with a ring for frames of up to `screen_px`, in a
    /// box ([`jail`]) where there is one.
    pub fn start(source: &Source, screen_px: usize, profile: &Profile) -> io::Result<Helper> {
        let ring = Ring::create(c"gh0st-web", SLOTS, screen_px)?;
        let side = match source {
            Source::Exec(argv) => {
                let prog = argv.first().map(PathBuf::from).unwrap_or_default();
                // In the box, what is missing is bwrap's to say, and too late.
                if !prog.is_file() {
                    return Err(io::Error::from(io::ErrorKind::NotFound));
                }
                let mut argv = argv.clone();
                for d in ["data", "cache"].map(|d| profile.dir.join(d)) {
                    DirBuilder::new().recursive(true).mode(0o700).create(&d)?;
                    argv.push(d.to_string_lossy().into_owned());
                }
                std::fs::create_dir_all(&profile.downloads)?;
                if let Some(host) = Host::read() {
                    argv = jail::argv(&host, profile, &worked_on(&prog), &argv);
                }
                Sidecar::spawn(&argv, ENV, ring)?
            }
            Source::Fake => Sidecar::thread(ring, crate::fake::serve)?,
            Source::Missing => return Err(io::Error::from(io::ErrorKind::NotFound)),
        };
        Ok(Helper { side })
    }

    pub fn ring(&self) -> &Ring {
        &self.side.ring
    }

    pub fn pid(&self) -> Option<i32> {
        self.side.pid
    }

    pub fn fd(&self) -> RawFd {
        self.side.fd()
    }

    pub fn send(&self, cmd: &Cmd) -> bool {
        cmd.packets().iter().all(|f| {
            let refs: Vec<&str> = f.iter().map(String::as_str).collect();
            self.side.send(&refs)
        })
    }

    /// The next event, or None when nothing waits. Unknown words are
    /// skipped.
    pub fn recv(&self) -> Option<Event> {
        loop {
            let f = self.side.recv()?;
            if let Some(e) = Event::parse(&f) {
                return Some(e);
            }
        }
    }

    pub fn closed(&self) -> bool {
        self.side.closed()
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        self.send(&Cmd::Quit);
    }
}

/// Where a helper that isn't the installed one, and its libraries, are.
fn worked_on(prog: &Path) -> Vec<PathBuf> {
    if prog == Path::new(DEFAULT_PATH) {
        return Vec::new();
    }
    let libs = ["GH0ST_WEB_LIB", "LD_LIBRARY_PATH"].map(std::env::var_os);
    let libs = libs.iter().flatten().flat_map(std::env::split_paths);
    prog.parent()
        .map(Path::to_path_buf)
        .into_iter()
        .chain(libs)
        .filter(|p| p.is_absolute())
        .collect()
}

/// The helper's side: its link and ring from the env this app set.
pub fn inherited() -> io::Result<(Link, Ring)> {
    sidecar::inherited(ENV)
}
