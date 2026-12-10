//! Entering the Kali rootfs: new mount, PID, IPC and UTS namespaces, the
//! mounts below, then chroot. Every mount lives in the new namespace only,
//! so the host never holds a bind into the rootfs, and removing it can't
//! walk into `/dev` or a home.
//!
//! Not bwrap: the Network tools grant (docs/kali.md) needs the UID,
//! ambient caps and securebits set exactly, which bwrap doesn't do for a
//! user other than root, and one launcher serves both.
#![cfg_attr(not(target_os = "linux"), allow(dead_code, unused_imports))]

use std::ffi::{CString, OsStr};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

/// One step of the mount plan, in order. Paths in `dst` are inside the
/// rootfs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mount {
    /// The host tree at `src`, with everything mounted under it.
    Rbind { src: PathBuf, dst: PathBuf },
    /// One host path, file or folder.
    Bind {
        src: PathBuf,
        dst: PathBuf,
        read_only: bool,
    },
    /// A fresh `/proc` for the new PID namespace.
    Proc { dst: PathBuf },
    Tmpfs {
        dst: PathBuf,
        mode: u32,
        /// A cap in MiB. tmpfs is RAM the OOM killer can't take back, and
        /// a tool's sits outside its app's cgroup.
        size_mb: Option<u32>,
    },
}

/// A Network tool's `/tmp`, in MiB.
pub const TOOL_TMP_MB: u32 = 64;

/// What a session sees of the host.
pub struct Plan {
    pub root: PathBuf,
    pub mounts: Vec<Mount>,
    /// The rootfs itself read-only, nosuid and nodev: a Network tool can't
    /// change Kali, and nosuid makes exec ignore file capabilities, so a
    /// tool holds only what the helper gave it.
    pub seal: bool,
}

/// The mounts for a root session. `home` is the device user's home, bound
/// at the same path so files land where Files shows them. `resolv` is
/// the file `/etc/resolv.conf` resolves to on the host (NetworkManager's).
pub fn plan(root: &Path, home: Option<&Path>, resolv: Option<&Path>) -> Plan {
    let at = |p: &str| root.join(p.trim_start_matches('/'));
    let mut m = vec![
        Mount::Rbind {
            src: "/dev".into(),
            dst: at("/dev"),
        },
        Mount::Proc { dst: at("/proc") },
        Mount::Rbind {
            src: "/sys".into(),
            dst: at("/sys"),
        },
        // The host's kernel: modprobe inside finds its modules.
        Mount::Bind {
            src: "/lib/modules".into(),
            dst: at("/lib/modules"),
            read_only: true,
        },
        Mount::Tmpfs {
            dst: at("/tmp"),
            mode: 0o1777,
            size_mb: None,
        },
        Mount::Tmpfs {
            dst: at("/run"),
            mode: 0o755,
            size_mb: None,
        },
    ];
    if let Some(r) = resolv {
        m.push(Mount::Bind {
            src: r.to_path_buf(),
            dst: at("/etc/resolv.conf"),
            read_only: true,
        });
    }
    if let Some(h) = home {
        m.push(Mount::Bind {
            src: h.to_path_buf(),
            dst: root.join(h.strip_prefix("/").unwrap_or(h)),
            read_only: false,
        });
    }
    Plan {
        root: root.to_path_buf(),
        mounts: m,
        seal: false,
    }
}

/// The mounts for a Network tool: nothing of the host but a few device
/// nodes, `/sys` and the resolver, all read-only, and `data`, the app's
/// own folder, at `/data`. `devices` are host nodes and whether the tool
/// may write them.
pub fn tool_plan(
    root: &Path,
    data: &Path,
    resolv: Option<&Path>,
    devices: &[(PathBuf, bool)],
) -> Plan {
    let at = |p: &str| root.join(p.trim_start_matches('/'));
    let mut m = vec![
        Mount::Proc { dst: at("/proc") },
        // Net sysctls are the namespace's: CAP_NET_ADMIN would write them.
        Mount::Bind {
            src: at("/proc/sys"),
            dst: at("/proc/sys"),
            read_only: true,
        },
        Mount::Bind {
            src: "/sys".into(),
            dst: at("/sys"),
            read_only: true,
        },
        Mount::Tmpfs {
            dst: at("/dev"),
            mode: 0o755,
            size_mb: Some(1),
        },
    ];
    for (node, writable) in devices {
        m.push(Mount::Bind {
            src: node.clone(),
            dst: root.join(node.strip_prefix("/").unwrap_or(node)),
            read_only: !writable,
        });
    }
    // Captures go to /data, on the card.
    m.push(Mount::Tmpfs {
        dst: at("/tmp"),
        mode: 0o1777,
        size_mb: Some(TOOL_TMP_MB),
    });
    m.push(Mount::Tmpfs {
        dst: at("/run"),
        mode: 0o755,
        size_mb: Some(4),
    });
    if let Some(r) = resolv {
        m.push(Mount::Bind {
            src: r.to_path_buf(),
            dst: at("/etc/resolv.conf"),
            read_only: true,
        });
    }
    m.push(Mount::Bind {
        src: data.to_path_buf(),
        dst: at("/data"),
        read_only: false,
    });
    Plan {
        root: root.to_path_buf(),
        mounts: m,
        seal: true,
    }
}

fn cstr(p: &OsStr) -> io::Result<CString> {
    CString::new(p.as_bytes()).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))
}

fn check(r: libc::c_int) -> io::Result<()> {
    if r == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(target_os = "linux")]
fn mount_raw(
    src: Option<&Path>,
    dst: &Path,
    fs: Option<&str>,
    flags: libc::c_ulong,
    data: Option<&str>,
) -> io::Result<()> {
    let src = src.map(|s| cstr(s.as_os_str())).transpose()?;
    let dst_c = cstr(dst.as_os_str())?;
    let fs = fs.map(|f| cstr(OsStr::new(f))).transpose()?;
    let data = data.map(|d| cstr(OsStr::new(d))).transpose()?;
    let ptr = |c: &Option<CString>| c.as_ref().map_or(std::ptr::null(), |c| c.as_ptr());
    // SAFETY: every pointer is NULL or a NUL-terminated string that lives
    // through the call.
    let r = unsafe {
        libc::mount(
            ptr(&src),
            dst_c.as_ptr(),
            ptr(&fs),
            flags,
            ptr(&data).cast(),
        )
    };
    check(r).map_err(|e| io::Error::new(e.kind(), format!("mount {}: {e}", dst.display())))
}

/// A mount point for `src`: a folder, or an empty file for a file. A link
/// there (resolvconf makes one of resolv.conf) would aim the mount at a
/// host path, so a plain mount point replaces it.
fn target(src: Option<&Path>, dst: &Path) -> io::Result<()> {
    if dst
        .symlink_metadata()
        .is_ok_and(|m| m.file_type().is_symlink())
    {
        std::fs::remove_file(dst)?;
    }
    if src.is_some_and(|s| !s.is_dir()) {
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if !dst.exists() {
            std::fs::File::create(dst)?;
        }
        Ok(())
    } else {
        std::fs::create_dir_all(dst)
    }
}

#[cfg(target_os = "linux")]
fn apply(m: &Mount) -> io::Result<()> {
    match m {
        Mount::Rbind { src, dst } => {
            target(Some(src), dst)?;
            mount_raw(Some(src), dst, None, libc::MS_BIND | libc::MS_REC, None)
        }
        Mount::Bind {
            src,
            dst,
            read_only,
        } => {
            target(Some(src), dst)?;
            mount_raw(Some(src), dst, None, libc::MS_BIND, None)?;
            if *read_only {
                let ro = libc::MS_BIND | libc::MS_REMOUNT | libc::MS_RDONLY | libc::MS_NOSUID;
                mount_raw(None, dst, None, ro, None)?;
            }
            Ok(())
        }
        Mount::Proc { dst } => {
            target(None, dst)?;
            let f = libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC;
            mount_raw(Some(Path::new("proc")), dst, Some("proc"), f, None)
        }
        Mount::Tmpfs { dst, mode, size_mb } => {
            target(None, dst)?;
            let mut data = format!("mode={mode:o}");
            if let Some(mb) = size_mb {
                data += &format!(",size={mb}m");
            }
            let f = libc::MS_NOSUID | libc::MS_NODEV;
            mount_raw(Some(Path::new("tmpfs")), dst, Some("tmpfs"), f, Some(&data))
        }
    }
}

#[cfg(target_os = "linux")]
/// Run in the session's PID 1, before the shell: slave propagation, so
/// nothing leaks back to the host while the host's unmounts still reach
/// in (a drive ejected in Files is let go), the mounts, the name, then
/// chroot.
pub fn enter(plan: &Plan, cwd: &Path) -> io::Result<()> {
    mount_raw(
        None,
        Path::new("/"),
        None,
        libc::MS_REC | libc::MS_SLAVE,
        None,
    )?;
    if plan.seal {
        mount_raw(Some(&plan.root), &plan.root, None, libc::MS_BIND, None)?;
    }
    for m in &plan.mounts {
        apply(m)?;
    }
    if plan.seal {
        let f =
            libc::MS_BIND | libc::MS_REMOUNT | libc::MS_RDONLY | libc::MS_NOSUID | libc::MS_NODEV;
        mount_raw(None, &plan.root, None, f, None)?;
    }
    let name = b"kali";
    // SAFETY: a valid buffer and its length, in our own UTS namespace.
    check(unsafe { libc::sethostname(name.as_ptr().cast(), name.len()) })?;
    let root = cstr(plan.root.as_os_str())?;
    // SAFETY: a NUL-terminated path.
    check(unsafe { libc::chroot(root.as_ptr()) })?;
    if std::env::set_current_dir(cwd).is_err() {
        std::env::set_current_dir("/root")?;
    }
    Ok(())
}

#[cfg(target_os = "linux")]
/// New namespaces for the caller's next child. The caller keeps its own
/// PID; the child it forks next is PID 1.
pub fn unshare() -> io::Result<()> {
    let f = libc::CLONE_NEWNS | libc::CLONE_NEWPID | libc::CLONE_NEWIPC | libc::CLONE_NEWUTS;
    // SAFETY: unshare takes flags only.
    check(unsafe { libc::unshare(f) })
}

/// The session's end kills it when the process that started it dies.
#[cfg(target_os = "linux")]
pub fn die_with_parent() {
    // SAFETY: prctl with integer arguments.
    unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) };
}

#[cfg(not(target_os = "linux"))]
pub fn die_with_parent() {}

#[cfg(not(target_os = "linux"))]
pub fn enter(_: &Plan, _: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(not(target_os = "linux"))]
pub fn unshare() -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// Mount points of the host under `dir`: there must be none before the
/// rootfs is removed.
pub fn mounted_under(mountinfo: &str, dir: &Path) -> Vec<PathBuf> {
    gh0st_core::drives::parse_mountinfo(mountinfo)
        .into_iter()
        .map(|m| m.point)
        .filter(|p| p.starts_with(dir))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dsts(p: &Plan) -> Vec<String> {
        p.mounts
            .iter()
            .map(|m| match m {
                Mount::Rbind { dst, .. }
                | Mount::Bind { dst, .. }
                | Mount::Proc { dst }
                | Mount::Tmpfs { dst, .. } => dst.display().to_string(),
            })
            .collect()
    }

    #[test]
    fn a_link_at_a_mount_point_is_replaced_not_followed() {
        let d = std::env::temp_dir().join(format!("gh0st-ns-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("root/etc")).unwrap();
        let outside = d.join("host-file");
        let dst = d.join("root/etc/resolv.conf");
        std::os::unix::fs::symlink(&outside, &dst).unwrap();
        let src = d.join("src");
        std::fs::write(&src, "nameserver 1.1.1.1\n").unwrap();
        target(Some(&src), &dst).unwrap();
        assert!(dst.symlink_metadata().unwrap().is_file());
        assert!(!outside.exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn plan_keeps_every_mount_inside_the_root() {
        let p = plan(
            Path::new("/var/lib/gh0st/kali"),
            Some(Path::new("/home/lol")),
            Some(Path::new("/run/NetworkManager/resolv.conf")),
        );
        let d = dsts(&p);
        assert!(d.iter().all(|d| d.starts_with("/var/lib/gh0st/kali/")));
        assert_eq!(
            d,
            [
                "/var/lib/gh0st/kali/dev",
                "/var/lib/gh0st/kali/proc",
                "/var/lib/gh0st/kali/sys",
                "/var/lib/gh0st/kali/lib/modules",
                "/var/lib/gh0st/kali/tmp",
                "/var/lib/gh0st/kali/run",
                "/var/lib/gh0st/kali/etc/resolv.conf",
                "/var/lib/gh0st/kali/home/lol",
            ]
        );
    }

    #[test]
    fn host_files_are_read_only_and_the_home_is_not() {
        let p = plan(
            Path::new("/k"),
            Some(Path::new("/home/lol")),
            Some(Path::new("/run/r")),
        );
        for m in &p.mounts {
            if let Mount::Bind { src, read_only, .. } = m {
                assert_eq!(*read_only, !src.starts_with("/home"), "{}", src.display());
            }
        }
    }

    #[test]
    fn plan_without_home_or_resolver() {
        let p = plan(Path::new("/k"), None, None);
        assert_eq!(p.mounts.len(), 6);
    }

    #[test]
    fn a_tool_sees_only_its_folder_writable() {
        let devs = [
            (PathBuf::from("/dev/null"), true),
            (PathBuf::from("/dev/net/tun"), true),
            (PathBuf::from("/dev/rfkill"), false),
        ];
        let p = tool_plan(
            Path::new("/k"),
            Path::new("/proc/self/fd/7"),
            Some(Path::new("/run/r")),
            &devs,
        );
        assert!(p.seal);
        assert!(dsts(&p).iter().all(|d| d.starts_with("/k/")));
        let writable: Vec<String> = p
            .mounts
            .iter()
            .filter_map(|m| match m {
                Mount::Bind {
                    dst,
                    read_only: false,
                    ..
                } => Some(dst.display().to_string()),
                _ => None,
            })
            .collect();
        assert_eq!(writable, ["/k/dev/null", "/k/dev/net/tun", "/k/data"]);
        // Every tmpfs has a cap: the tool sits outside its app's cgroup.
        let tmpfs = p.mounts.iter().filter_map(|m| match m {
            Mount::Tmpfs { size_mb, .. } => Some(*size_mb),
            _ => None,
        });
        assert!(tmpfs.clone().count() == 3 && tmpfs.clone().all(|s| s.is_some()));
        assert!(p.mounts.iter().any(|m| matches!(m,
            Mount::Tmpfs { dst, size_mb: Some(TOOL_TMP_MB), .. } if dst == Path::new("/k/tmp"))));
        // No host /dev, home or /lib/modules.
        assert!(!p.mounts.iter().any(|m| matches!(m, Mount::Rbind { .. })));
        // The device nodes go on the fresh /dev, after it.
        let d = dsts(&p);
        let dev = d.iter().position(|x| x == "/k/dev").unwrap();
        let null = d.iter().position(|x| x == "/k/dev/null").unwrap();
        assert!(dev < null);
    }

    #[test]
    fn mounts_under_the_rootfs_are_found() {
        let info = "\
22 1 179:2 / / rw,noatime shared:1 - ext4 /dev/root rw
30 22 0:5 / /var/lib/gh0st/kali/dev rw shared:2 - devtmpfs udev rw
31 22 0:6 / /var/lib/gh0st/kalix rw shared:3 - tmpfs t rw
";
        assert_eq!(
            mounted_under(info, Path::new("/var/lib/gh0st/kali")),
            [PathBuf::from("/var/lib/gh0st/kali/dev")]
        );
    }
}
