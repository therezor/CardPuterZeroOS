//! One message with one file descriptor over a Unix socket (`SCM_RIGHTS`):
//! root's helper hands the shell a keyboard of an app's own, and Keyboard
//! its USB nodes, so no node needs to be open to the user.

use std::io;
use std::os::fd::{FromRawFd, OwnedFd, RawFd};

/// Sends `msg` with `fd` attached.
pub fn send(sock: RawFd, msg: &[u8], fd: RawFd) -> io::Result<()> {
    send_fds(sock, msg, &[fd]).map(|_| ())
}

/// Sends `msg` with `fds` attached, in one `sendmsg`: what it took, which
/// on a stream may be less than all of `msg`. The descriptors go with the
/// first byte.
pub fn send_fds(sock: RawFd, msg: &[u8], fds: &[RawFd]) -> io::Result<usize> {
    let mut iov = libc::iovec {
        iov_base: msg.as_ptr() as *mut libc::c_void,
        iov_len: msg.len(),
    };
    let size = std::mem::size_of_val(fds) as u32;
    // SAFETY: CMSG_SPACE only computes a length.
    let space = unsafe { libc::CMSG_SPACE(size) } as usize;
    let mut control = vec![0u8; space];
    // SAFETY: an all-zero msghdr is valid; it points at one iovec and a
    // control buffer of CMSG_SPACE for the fds, filled through the CMSG
    // macros before the send.
    unsafe {
        let mut hdr: libc::msghdr = std::mem::zeroed();
        hdr.msg_iov = &mut iov;
        hdr.msg_iovlen = 1;
        hdr.msg_control = control.as_mut_ptr().cast();
        hdr.msg_controllen = space as _;
        let c = libc::CMSG_FIRSTHDR(&hdr);
        (*c).cmsg_level = libc::SOL_SOCKET;
        (*c).cmsg_type = libc::SCM_RIGHTS;
        (*c).cmsg_len = libc::CMSG_LEN(size) as _;
        let data = libc::CMSG_DATA(c) as *mut RawFd;
        for (i, fd) in fds.iter().enumerate() {
            std::ptr::write_unaligned(data.add(i), *fd);
        }
        #[cfg(target_os = "linux")]
        let flags = libc::MSG_NOSIGNAL;
        #[cfg(not(target_os = "linux"))]
        let flags = 0;
        let n = libc::sendmsg(sock, &hdr, flags);
        if n < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(n as usize)
    }
}

/// Waits up to `ms` for one message, and the descriptor that came with it.
/// An end of stream is `UnexpectedEof`; a wait that runs out, `TimedOut`.
pub fn recv(sock: RawFd, ms: u64) -> io::Result<(Vec<u8>, Option<OwnedFd>)> {
    let (buf, fds) = recv_fds(sock, ms, 512, 1)?;
    Ok((buf, fds.into_iter().next()))
}

/// As [`recv`], with up to `max_fds` descriptors and `len` bytes. Any more
/// descriptors than that are closed.
pub fn recv_fds(
    sock: RawFd,
    ms: u64,
    len: usize,
    max_fds: usize,
) -> io::Result<(Vec<u8>, Vec<OwnedFd>)> {
    let mut pfd = libc::pollfd {
        fd: sock,
        events: libc::POLLIN,
        revents: 0,
    };
    let end = crate::rt::now_ms() + ms;
    loop {
        let left = end.saturating_sub(crate::rt::now_ms());
        // SAFETY: one pollfd on the stack.
        let r = unsafe { libc::poll(&mut pfd, 1, left.min(i32::MAX as u64) as i32) };
        if r > 0 {
            break;
        }
        if r == 0 {
            return Err(io::ErrorKind::TimedOut.into());
        }
        let e = io::Error::last_os_error();
        if e.kind() != io::ErrorKind::Interrupted {
            return Err(e);
        }
    }
    let mut buf = vec![0u8; len];
    let mut iov = libc::iovec {
        iov_base: buf.as_mut_ptr().cast(),
        iov_len: buf.len(),
    };
    // Room for a few more than wanted, so extras arrive to be closed
    // rather than cut off unseen.
    let size = (std::mem::size_of::<RawFd>() * (max_fds + 4)) as u32;
    // SAFETY: CMSG_SPACE only computes a length.
    let space = unsafe { libc::CMSG_SPACE(size) } as usize;
    let mut control = vec![0u8; space];
    // SAFETY: an all-zero msghdr is valid; it points at a buffer and a
    // control buffer of their own lengths, read back through the CMSG
    // macros, which stop at what the kernel filled.
    unsafe {
        let mut hdr: libc::msghdr = std::mem::zeroed();
        hdr.msg_iov = &mut iov;
        hdr.msg_iovlen = 1;
        hdr.msg_control = control.as_mut_ptr().cast();
        hdr.msg_controllen = space as _;
        #[cfg(target_os = "linux")]
        let flags = libc::MSG_CMSG_CLOEXEC;
        #[cfg(not(target_os = "linux"))]
        let flags = 0;
        let n = libc::recvmsg(sock, &mut hdr, flags);
        if n < 0 {
            return Err(io::Error::last_os_error());
        }
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        buf.truncate(n as usize);
        let mut fds = Vec::new();
        let mut c = libc::CMSG_FIRSTHDR(&hdr);
        while !c.is_null() {
            if (*c).cmsg_level == libc::SOL_SOCKET && (*c).cmsg_type == libc::SCM_RIGHTS {
                let head = libc::CMSG_DATA(c) as usize - c as usize;
                let count = ((*c).cmsg_len as usize - head) / std::mem::size_of::<RawFd>();
                let data = libc::CMSG_DATA(c) as *const RawFd;
                for i in 0..count {
                    let got = std::ptr::read_unaligned(data.add(i));
                    // More than asked for would leak: close them.
                    if fds.len() < max_fds {
                        fds.push(OwnedFd::from_raw_fd(got));
                    } else {
                        libc::close(got);
                    }
                }
            }
            c = libc::CMSG_NXTHDR(&hdr, c);
        }
        Ok((buf, fds))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::os::fd::AsRawFd;
    use std::os::unix::net::UnixStream;

    #[test]
    fn a_descriptor_crosses_with_its_message() {
        let (a, b) = UnixStream::pair().unwrap();
        let (mut r, w) = UnixStream::pair().unwrap();
        send(a.as_raw_fd(), b"node event9", w.as_raw_fd()).unwrap();
        let (msg, fd) = recv(b.as_raw_fd(), 1000).unwrap();
        assert_eq!(msg, b"node event9");
        // What is written through the copy arrives at the other end.
        let mut got = std::fs::File::from(fd.expect("the fd came"));
        got.write_all(b"hi").unwrap();
        let mut buf = [0u8; 2];
        r.read_exact(&mut buf).unwrap();
        assert_eq!(&buf, b"hi");
    }

    #[test]
    fn several_descriptors_cross_in_order() {
        let (a, b) = UnixStream::pair().unwrap();
        let pairs: Vec<_> = (0..3).map(|_| UnixStream::pair().unwrap()).collect();
        let ends: Vec<RawFd> = pairs.iter().map(|(_, w)| w.as_raw_fd()).collect();
        assert_eq!(send_fds(a.as_raw_fd(), b"three", &ends).unwrap(), 5);
        let (msg, fds) = recv_fds(b.as_raw_fd(), 1000, 64, 3).unwrap();
        assert_eq!(msg, b"three");
        assert_eq!(fds.len(), 3);
        for (i, fd) in fds.into_iter().enumerate() {
            std::fs::File::from(fd)
                .write_all(&[b'0' + i as u8])
                .unwrap();
            let mut got = [0u8; 1];
            (&pairs[i].0).read_exact(&mut got).unwrap();
            assert_eq!(got[0], b'0' + i as u8);
        }
        // Past the limit, they are closed rather than kept.
        send_fds(a.as_raw_fd(), b"x", &ends).unwrap();
        let (_, fds) = recv_fds(b.as_raw_fd(), 1000, 64, 1).unwrap();
        assert_eq!(fds.len(), 1);
    }

    #[test]
    fn a_closed_end_and_silence_say_which() {
        let (a, b) = UnixStream::pair().unwrap();
        assert_eq!(
            recv(b.as_raw_fd(), 20).unwrap_err().kind(),
            io::ErrorKind::TimedOut
        );
        drop(a);
        assert_eq!(
            recv(b.as_raw_fd(), 20).unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
    }
}
