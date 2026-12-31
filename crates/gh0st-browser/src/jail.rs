//! The box `gh0st-webd` runs in. It sees the system, read-only, its own
//! folder and Downloads, and nothing else of the user's: no files, no bus,
//! no socket but the one that plays sound. WebKit runs its own box around
//! each page inside this one.

use crate::helper::Profile;
use gh0st_core::sandbox::{BWRAP, PULSE_NOMIC};
use std::path::{Path, PathBuf};

/// Where the user's things and the services' sockets are.
#[derive(Clone, Debug, Default)]
pub struct Host {
    pub home: PathBuf,
    pub runtime: PathBuf,
    /// The folder `/etc/resolv.conf` really is in, when that is under /run.
    pub names: Option<PathBuf>,
    /// Folders that exist for things to be mounted in.
    pub mounts: Vec<PathBuf>,
}

impl Host {
    /// None where there is no bwrap, as on a Mac, or no home.
    pub fn read() -> Option<Host> {
        let var = |n| std::env::var_os(n).map(PathBuf::from);
        if !Path::new(BWRAP).exists() {
            return None;
        }
        let names = std::fs::canonicalize("/etc/resolv.conf").ok();
        Some(Host {
            home: var("HOME").filter(|h| h.is_absolute())?,
            runtime: var("XDG_RUNTIME_DIR").unwrap_or_default(),
            names: names
                .and_then(|p| Some(p.parent()?.to_path_buf()))
                .filter(|d| d.starts_with("/run")),
            mounts: ["/media", "/mnt"]
                .iter()
                .map(PathBuf::from)
                .filter(|p| p.is_dir())
                .collect(),
        })
    }
}

/// `inner` in the box, with `also` shown read-only: a helper being worked
/// on may live in a folder that is hidden.
pub fn argv(host: &Host, open: &Profile, also: &[PathBuf], inner: &[String]) -> Vec<String> {
    let mut a: Vec<String> = [
        BWRAP,
        "--die-with-parent",
        "--unshare-user",
        "--unshare-pid",
        "--unshare-ipc",
        "--unshare-uts",
        "--ro-bind",
        "/",
        "/",
        "--proc",
        "/proc",
        "--dev",
        "/dev",
    ]
    .map(String::from)
    .to_vec();
    let mut put = |words: &[&dyn AsRef<Path>]| {
        a.extend(
            words
                .iter()
                .map(|w| w.as_ref().to_string_lossy().into_owned()),
        );
    };
    for d in ["/run", "/tmp"] {
        put(&[&"--tmpfs", &d]);
    }
    for d in host.mounts.iter().chain([&host.home]) {
        put(&[&"--tmpfs", d]);
    }
    if let Some(d) = &host.names {
        put(&[&"--ro-bind-try", d, d]);
    }
    if !host.runtime.as_os_str().is_empty() {
        // Sound goes out; what the microphone hears stays hidden.
        let pulse = host.runtime.join("pulse/native");
        put(&[&"--ro-bind-try", &host.runtime.join(PULSE_NOMIC), &pulse]);
    }
    let fonts = host.home.join(".local/share/fonts");
    put(&[&"--ro-bind-try", &fonts, &fonts]);
    for d in also {
        put(&[&"--ro-bind-try", d, d]);
    }
    for d in [&open.dir, &open.downloads] {
        put(&[&"--bind", d, d]);
    }
    a.push("--unsetenv".into());
    a.push("DBUS_SESSION_BUS_ADDRESS".into());
    a.push("--".into());
    a.extend(inner.iter().cloned());
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_sees_its_folder_and_downloads_alone() {
        let host = Host {
            home: "/home/u".into(),
            runtime: "/run/user/1000".into(),
            names: Some("/run/NetworkManager".into()),
            mounts: vec!["/media".into()],
        };
        let open = Profile {
            dir: "/home/u/.local/share/gh0st-browser/web".into(),
            downloads: "/home/u/Downloads".into(),
        };
        let a = argv(&host, &open, &[], &["/usr/libexec/gh0st-webd".into()]);
        let at = |words: &str| {
            let w: Vec<&str> = words.split(' ').collect();
            a.windows(w.len()).position(|x| x == w)
        };
        // Home and the services go first, then what is shown of them.
        let (home, run) = (at("--tmpfs /home/u"), at("--tmpfs /run"));
        assert!(home.is_some() && run.is_some());
        let web = "/home/u/.local/share/gh0st-browser/web";
        assert!(at(&format!("--bind {web} {web}")) > home);
        assert!(at("--bind /home/u/Downloads /home/u/Downloads") > home);
        assert!(at("--ro-bind-try /run/NetworkManager /run/NetworkManager") > run);
        let pulse = "/run/user/1000/pulse/native-nomic /run/user/1000/pulse/native";
        assert!(at(&format!("--ro-bind-try {pulse}")) > run);
        let writes = a.iter().filter(|w| *w == "--bind").count();
        assert_eq!(writes, 2, "nothing else can be written");
        assert!(!a.iter().any(|w| w.ends_with("/bus")));
        assert_eq!(
            a.last().map(String::as_str),
            Some("/usr/libexec/gh0st-webd")
        );
    }
}
