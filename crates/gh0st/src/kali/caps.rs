//! Dropping root to the device user with `CAP_NET_RAW` and `CAP_NET_ADMIN`
//! as ambient caps, and nothing else, for good: the bounding set holds
//! only those, the securebits that would give root back are locked, and
//! `no_new_privs` is on. `SECBIT_KEEP_CAPS` stays unlocked: arp-scan's
//! prctl fails on a locked one.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

/// `CAP_NET_ADMIN` and `CAP_NET_RAW`.
pub const KEEP: [u32; 2] = [12, 13];
const SECBIT_NOROOT: libc::c_ulong = 1 << 0;
const SECBIT_NOROOT_LOCKED: libc::c_ulong = 1 << 1;
const SECBIT_NO_SETUID_FIXUP: libc::c_ulong = 1 << 2;
const SECBIT_NO_SETUID_FIXUP_LOCKED: libc::c_ulong = 1 << 3;
pub const SECUREBITS: libc::c_ulong =
    SECBIT_NOROOT | SECBIT_NOROOT_LOCKED | SECBIT_NO_SETUID_FIXUP | SECBIT_NO_SETUID_FIXUP_LOCKED;
const CAP_V3: u32 = 0x2008_0522;

/// The kept caps as the low word of a capability set.
pub fn mask() -> u32 {
    KEEP.iter().fold(0, |m, c| m | 1 << c)
}

/// The last cap the kernel knows, read before the drop: the drop runs
/// between fork and exec, where nothing may allocate.
pub fn last_cap() -> u32 {
    std::fs::read_to_string("/proc/sys/kernel/cap_last_cap")
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(40)
}

#[repr(C)]
struct Header {
    version: u32,
    pid: libc::c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Data {
    effective: u32,
    permitted: u32,
    inheritable: u32,
}

/// Becomes `uid`:`gid` holding only the kept caps. Called in the child
/// between fork and exec: syscalls only, no allocation.
#[cfg(target_os = "linux")]
pub fn drop_to(uid: u32, gid: u32, last: u32) -> std::io::Result<()> {
    use std::io::Error;
    let ok = |r: libc::c_long| {
        if r == 0 {
            Ok(())
        } else {
            Err(Error::last_os_error())
        }
    };
    // SAFETY: each call takes integers or pointers to live, sized data.
    unsafe {
        ok(libc::prctl(libc::PR_SET_SECUREBITS, SECUREBITS) as libc::c_long)?;
        ok(libc::setgroups(0, std::ptr::null()) as libc::c_long)?;
        ok(libc::setresgid(gid, gid, gid) as libc::c_long)?;
        // NO_SETUID_FIXUP keeps the caps across this; NOROOT means uid 0
        // would never get them back.
        ok(libc::setresuid(uid, uid, uid) as libc::c_long)?;
        for cap in 0..=last {
            if !KEEP.contains(&cap) {
                ok(libc::prctl(libc::PR_CAPBSET_DROP, cap as libc::c_ulong) as libc::c_long)?;
            }
        }
        let hdr = Header {
            version: CAP_V3,
            pid: 0,
        };
        let m = mask();
        let data = [
            Data {
                effective: m,
                permitted: m,
                inheritable: m,
            },
            Data {
                effective: 0,
                permitted: 0,
                inheritable: 0,
            },
        ];
        ok(libc::syscall(libc::SYS_capset, &hdr, data.as_ptr()))?;
        ok(libc::prctl(
            libc::PR_CAP_AMBIENT,
            libc::PR_CAP_AMBIENT_CLEAR_ALL,
            0,
            0,
            0,
        ) as libc::c_long)?;
        for cap in KEEP {
            ok(libc::prctl(
                libc::PR_CAP_AMBIENT,
                libc::PR_CAP_AMBIENT_RAISE,
                cap as libc::c_ulong,
                0,
                0,
            ) as libc::c_long)?;
        }
        ok(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) as libc::c_long)?;
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub fn drop_to(_: u32, _: u32, _: u32) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_net_raw_and_net_admin_only() {
        assert_eq!(mask(), 0x3000);
        assert_eq!(SECUREBITS, 0b1111);
    }
}
