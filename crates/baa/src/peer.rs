//! Who is on the other end of a socket, asked of the kernel (macOS). `peer_win.rs` is its twin.

use std::{
    os::unix::{ffi::OsStrExt as _, io::AsRawFd as _},
    path::PathBuf,
};

use baa_ui::uds::UnixStream;

/// Whether the other end runs as this user.
pub fn is_me(stream: &UnixStream) -> bool {
    let (mut uid, mut gid) = (0, 0);
    // SAFETY: a valid fd for the call's duration, and two out-params it writes; geteuid has no
    // preconditions.
    unsafe { libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) == 0 && uid == libc::geteuid() }
}

/// The pid on the other end, as of its connect.
pub fn pid(stream: &UnixStream) -> Option<i32> {
    let mut pid: libc::pid_t = 0;
    let mut len = std::mem::size_of::<libc::pid_t>() as libc::socklen_t;
    // SAFETY: a valid fd for the call's duration; the out-param is a pid_t and `len` says so.
    let ok = unsafe {
        libc::getsockopt(stream.as_raw_fd(), libc::SOL_LOCAL, libc::LOCAL_PEERPID, (&raw mut pid).cast(), &mut len)
    } == 0;
    (ok && pid > 0).then_some(pid)
}

pub fn exe(pid: i32) -> Option<PathBuf> {
    // PROC_PIDPATHINFO_MAXSIZE.
    let mut buf = vec![0u8; 4 * libc::PATH_MAX as usize];
    // SAFETY: the buffer is as long as the size passed; proc_pidpath writes at most that.
    let n = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
    (n > 0).then(|| PathBuf::from(std::ffi::OsStr::from_bytes(&buf[..n as usize])))
}

pub fn parent(pid: i32) -> Option<i32> {
    // SAFETY: proc_bsdinfo is plain old data; all zeroes is a valid value.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    // SAFETY: the buffer is a proc_bsdinfo and `size` is its size.
    let n = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), size) };
    (n == size).then_some(info.pbi_ppid as i32).filter(|p| *p > 0)
}
