//! Who is on the other end of a socket, asked of the kernel (Windows). `peer.rs` is its twin.
//! The socket file's own permissions come first: it is in the user's profile, and connecting
//! takes write access to it.

use std::{
    ffi::OsString,
    os::windows::{ffi::OsStringExt as _, io::AsRawSocket as _},
    path::PathBuf,
};

use baa_ui::uds::UnixStream;
use windows::{
    core::{Owned, PWSTR},
    Win32::{
        Foundation::{FILETIME, HANDLE},
        Networking::WinSock::{WSAIoctl, SIO_AF_UNIX_GETPEERPID, SOCKET},
        Security::{EqualSid, GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER},
        System::{
            Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS},
            Threading::{
                GetCurrentProcess, GetProcessTimes, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW,
                PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
            },
        },
    },
};

/// Whether the other end runs as this user. A peer that cannot be asked is not.
// ponytail: the pid can be reused between the connect and this lookup. Who may connect at all is
// the file's permissions; this is the second check, and the token or nonce the third.
pub fn is_me(stream: &UnixStream) -> bool {
    // SAFETY: GetCurrentProcess has no preconditions; its pseudo handle needs no closing.
    let me = User::of(unsafe { GetCurrentProcess() });
    let them = pid(stream).and_then(open).and_then(|p| User::of(*p));
    matches!((me, them), (Some(me), Some(them)) if me.same(&them))
}

/// The pid on the other end, as of its connect.
pub fn pid(stream: &UnixStream) -> Option<i32> {
    let (mut pid, mut written) = (0u32, 0u32);
    // SAFETY: a valid socket for the call's duration; the out-param is a u32 and its size says
    // so; not overlapped, so nothing is kept.
    let failed = unsafe {
        WSAIoctl(
            SOCKET(stream.as_raw_socket() as usize),
            SIO_AF_UNIX_GETPEERPID,
            None,
            0,
            Some((&raw mut pid).cast()),
            size_of::<u32>() as u32,
            &mut written,
            None,
            None,
        )
    };
    // `written` is not checked: Windows leaves it 0 for this ioctl (microsoft/WSL#4676).
    (failed == 0 && pid != 0).then_some(pid as i32)
}

pub fn exe(pid: i32) -> Option<PathBuf> {
    let process = open(pid)?;
    // The longest path Windows has.
    let mut buf = vec![0u16; 32_768];
    let mut len = buf.len() as u32;
    // SAFETY: the buffer is as long as `len` says; the call writes at most that and sets it.
    unsafe { QueryFullProcessImageNameW(*process, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len) }.ok()?;
    Some(OsString::from_wide(&buf[..len as usize]).into())
}

pub fn parent(pid: i32) -> Option<i32> {
    // SAFETY: no pointers; the handle is ours to close, which Owned does.
    let all = unsafe { Owned::new(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?) };
    let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    // SAFETY: a snapshot handle, and an entry whose dwSize is set, as both calls ask.
    let mut found = unsafe { Process32FirstW(*all, &mut entry) };
    while found.is_ok() && entry.th32ProcessID != pid as u32 {
        found = unsafe { Process32NextW(*all, &mut entry) };
    }
    found.ok()?;
    let parent = entry.th32ParentProcessID as i32;
    // Windows goes on naming a parent that has exited, whose pid may be another process by now:
    // one that started after its "child".
    (parent > 0 && started(parent)? <= started(pid)?).then_some(parent)
}

fn open(pid: i32) -> Option<Owned<HANDLE>> {
    // SAFETY: no pointers; the handle is ours to close, which Owned does.
    unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid as u32).ok().map(|h| Owned::new(h)) }
}

fn started(pid: i32) -> Option<u64> {
    let process = open(pid)?;
    let [mut created, mut exited, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: a process handle with query rights, and four out-params.
    unsafe { GetProcessTimes(*process, &mut created, &mut exited, &mut kernel, &mut user) }.ok()?;
    Some((created.dwHighDateTime as u64) << 32 | created.dwLowDateTime as u64)
}

/// A process's user, as its token gives it: a TOKEN_USER and, behind it, the SID it points to.
/// Boxed, so the pointer into it holds when this moves.
struct User(Box<[u64; 16]>);

impl User {
    fn of(process: HANDLE) -> Option<Self> {
        let mut token = HANDLE::default();
        // SAFETY: a process handle and an out-param; the token is ours to close.
        let token = unsafe {
            OpenProcessToken(process, TOKEN_QUERY, &mut token).ok()?;
            Owned::new(token)
        };
        // A TOKEN_USER is 16 bytes and the longest SID 68.
        let mut user = Box::new([0u64; 16]);
        let mut len = 0;
        // SAFETY: the buffer is as long as said, and aligned for TOKEN_USER's pointer.
        unsafe { GetTokenInformation(*token, TokenUser, Some(user.as_mut_ptr().cast()), size_of_val(&*user) as u32, &mut len) }.ok()?;
        Some(Self(user))
    }

    fn same(&self, other: &Self) -> bool {
        // SAFETY: `of` returns only buffers GetTokenInformation filled with a TOKEN_USER.
        let sid = |u: &Self| unsafe { (*u.0.as_ptr().cast::<TOKEN_USER>()).User.Sid };
        // SAFETY: two valid SIDs, alive as long as `self` and `other`.
        unsafe { EqualSid(sid(self), sid(other)) }.is_ok()
    }
}
