//! One running instance per data directory, and the two sockets next to its lock: `ipc.sock`,
//! where a second launch leaves its URLs, and `agent.sock`, where Claude's clients connect.

use std::{
    fs::File,
    io,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

use baa_ui::{
    uds::{UnixListener, UnixStream},
    AgentPeer,
};
use futures::channel::mpsc;

use crate::{
    fatal::{self, fail},
    peer,
};

/// A running instance holds the lock; a second launch hands its URLs to it
/// and gets `None`.
pub fn single_instance(dir: &Path, urls: &[String]) -> Option<File> {
    // Not truncated: Windows may refuse that for a file another process has locked.
    let lock = File::options().write(true).create(true).truncate(false).open(dir.join("instance.lock"));
    let lock = lock.unwrap_or_else(|e| fail("lock file", e));
    if lock.try_lock().is_err() {
        forward(dir, urls);
        return None;
    }
    Some(lock)
}

// Open-URL IPC: one URL per line over a socket next to the lock, a blank line for "come to the
// front". On macOS, LaunchServices (`open`, default-browser clicks) goes through on_open_urls
// instead; this covers launching the binary directly. On Windows it is the only way in.
fn forward(dir: &Path, urls: &[String]) {
    match try_forward(dir, urls) {
        Ok(()) => eprintln!("baa is already running on {}; handed over {} URL(s). Quit it to start this copy.", dir.display(), urls.len()),
        Err(e) => eprintln!("baa is already running but did not answer: {e}"),
    }
}

fn try_forward(dir: &Path, urls: &[String]) -> io::Result<()> {
    let stream = connect(&dir.join("ipc.sock"))?;
    #[cfg(windows)]
    if let Some(pid) = peer::pid(&stream) {
        // SAFETY: no preconditions. The user started this process, so Windows lets it, and
        // not the baa that runs, say who may come to the front.
        unsafe { windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(pid as u32) }.ok();
    }
    hand_over(&stream, urls)
}

fn hand_over(mut to: impl io::Write, urls: &[String]) -> io::Result<()> {
    if urls.is_empty() {
        return writeln!(to);
    }
    // A line break inside an argument does not make it two.
    urls.iter().try_for_each(|url| writeln!(to, "{}", url.replace(['\r', '\n'], "")))
}

/// Connects to one of baa's sockets, and talks only to our own app, whoever else could have put
/// a socket there.
fn connect(path: &Path) -> io::Result<UnixStream> {
    let stream = UnixStream::connect(path)?;
    if !peer::is_me(&stream) {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "it belongs to another user"));
    }
    Ok(stream)
}

/// Binds one of baa's sockets, for this user only. On Windows it takes the data directory's
/// permissions, which are the user's profile's.
fn bind(path: &Path) -> io::Result<UnixListener> {
    // A crashed run leaves the socket file behind; the instance lock proves nobody owns it.
    let _ = std::fs::remove_file(path);
    let listener = UnixListener::bind(path)?;
    #[cfg(unix)]
    if let Err(e) = std::fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o600)) {
        let _ = std::fs::remove_file(path);
        return Err(e);
    }
    Ok(listener)
}

/// A connection from this user; one that is not is logged and dropped. The kernel is asked as
/// well as the file's permissions, which also covers a connection that races `bind`'s chmod.
fn mine(stream: io::Result<UnixStream>) -> Option<UnixStream> {
    let stream = stream.ok()?;
    if !peer::is_me(&stream) {
        log::warn!("refused a connection from another user");
        return None;
    }
    Some(stream)
}

pub fn listen(dir: &Path, tx: mpsc::UnboundedSender<String>) {
    let listener = match bind(&dir.join("ipc.sock")) {
        Ok(listener) => listener,
        Err(e) => return log::error!("open-URL socket: {e}"),
    };
    std::thread::spawn(move || {
        for stream in listener.incoming().filter_map(mine) {
            take_over(stream, &tx);
        }
    });
}

fn take_over(from: impl io::Read, tx: &mpsc::UnboundedSender<String>) {
    use io::BufRead as _;
    for line in io::BufReader::new(from).lines().map_while(Result::ok) {
        tx.unbounded_send(line).ok();
    }
}

/// The process the connect sheet names. A peer that is our own binary is a `baa mcp` bridge
/// whose client is its parent (Claude Code, or whatever ran it).
// ponytail: a pid can be reused between the connect and these lookups; the sheet informs, the
// token and the user's Allow are the gate.
fn agent_peer(stream: UnixStream) -> AgentPeer {
    let me = std::env::current_exe().ok().and_then(|p| p.canonicalize().ok());
    let mut pid = peer::pid(&stream);
    let ancestors = lineage(pid);
    let mut path = pid.and_then(peer::exe);
    if me.is_some() && path.as_ref().and_then(|p| p.canonicalize().ok()) == me {
        pid = pid.and_then(peer::parent);
        path = pid.and_then(peer::exe);
    }
    AgentPeer { stream, pid, path: path.map(|p| p.display().to_string()), ancestors }
}

fn lineage(pid: Option<i32>) -> Vec<i32> {
    std::iter::successors(pid, |p| peer::parent(*p)).take_while(|p| *p > 1).take(7).collect()
}

/// `baa mcp`: a hello line (BAA_AGENT_NONCE from the chat panel's `claude`, else the pairing
/// token from `claude mcp add -e BAA_AGENT_TOKEN=…`), then stdin to agent.sock and agent.sock to
/// stdout, until either side closes.
pub fn mcp_bridge(dir: &Path) {
    use io::Write as _;
    let var = |name| std::env::var(name).ok().filter(|v: &String| !v.is_empty());
    let (key, secret) = match (var("BAA_AGENT_NONCE"), var("BAA_AGENT_TOKEN")) {
        (Some(nonce), _) => ("nonce", nonce),
        (None, Some(token)) => ("token", token),
        (None, None) => fatal::fail_quietly("BAA_AGENT_TOKEN is not set", "copy the command from Settings → Claude again"),
    };
    // Both are hex, so the line below is valid JSON without an encoder.
    if !secret.bytes().all(|b| b.is_ascii_hexdigit()) {
        fatal::fail_quietly("BAA_AGENT_TOKEN", "copy the command from Settings → Claude again");
    }
    let hello = format!(r#"{{"baa":"hello","{key}":"{secret}"}}"#);
    let stream = connect(&dir.join("agent.sock"))
        .unwrap_or_else(|e| fatal::fail_quietly("baa is not running, or Claude is off in Settings → Claude", e));
    if writeln!(&stream, "{hello}").is_err() {
        fatal::fail_quietly("agent.sock", "baa closed the connection");
    }
    let mut to_app = stream.try_clone().unwrap_or_else(|e| fatal::fail_quietly("agent.sock", e));
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut to_app);
        let _ = to_app.shutdown(std::net::Shutdown::Write);
    });
    let _ = std::io::copy(&mut &stream, &mut std::io::stdout().lock());
}

/// agent.sock (PLAN-m4-features D4): Claude's MCP clients, bound only while Settings → Claude
/// is on.
pub struct AgentSocket {
    path: PathBuf,
    tx: mpsc::UnboundedSender<AgentPeer>,
    /// Set while bound: tells the accept thread to stop.
    stop: Option<Arc<AtomicBool>>,
}

impl AgentSocket {
    pub fn new(dir: &Path, tx: mpsc::UnboundedSender<AgentPeer>) -> Self {
        Self { path: dir.join("agent.sock"), tx, stop: None }
    }

    pub fn set(&mut self, on: bool) {
        match (on, self.stop.take()) {
            (true, None) => self.stop = self.bind(),
            (true, stop) => self.stop = stop,
            (false, Some(stop)) => {
                stop.store(true, Ordering::SeqCst);
                // Wakes the blocked accept so the thread sees the flag and drops the listener.
                let _ = UnixStream::connect(&self.path);
                let _ = std::fs::remove_file(&self.path);
            }
            (false, None) => {}
        }
    }

    fn bind(&self) -> Option<Arc<AtomicBool>> {
        let listener = bind(&self.path).map_err(|e| log::error!("agent socket: {e}")).ok()?;
        let stop = Arc::new(AtomicBool::new(false));
        let (flag, tx) = (stop.clone(), self.tx.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                if flag.load(Ordering::SeqCst) {
                    break;
                }
                let Some(stream) = mine(stream) else { continue };
                if tx.unbounded_send(agent_peer(stream)).is_err() {
                    break;
                }
            }
        });
        Some(stop)
    }
}

#[cfg(test)]
mod tests {
    use futures::StreamExt as _;

    use super::*;

    #[test]
    fn a_lineage_climbs_from_the_process_itself() {
        let me = std::process::id() as i32;
        let l = lineage(Some(me));
        assert_eq!(l[0], me);
        let parent = peer::parent(me).filter(|p| *p > 1);
        assert_eq!(l.get(1).copied(), parent);
        #[cfg(unix)]
        assert_eq!(parent.unwrap_or(1), std::os::unix::process::parent_id() as i32);
        assert!(l.len() <= 7 && !l.contains(&1), "{l:?}");
        assert!(lineage(None).is_empty());
    }

    /// Its own directory, short enough for a socket's path.
    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("baa-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_second_launch_hands_over_its_urls_and_nothing_else() {
        let dir = temp("ipc");
        let (tx, mut rx) = mpsc::unbounded();
        listen(&dir, tx);
        let mut next = |urls: &[String]| {
            // Not `forward`: a hand-over that failed would leave the wait below without an end.
            try_forward(&dir, urls).unwrap();
            // The accept thread has them a moment after `forward` returns.
            (0..urls.len().max(1)).map(|_| gpui::block_on(rx.next()).unwrap()).collect::<Vec<_>>()
        };
        let urls = ["https://a.example/?q=1".to_string(), "b.example".into()];
        assert_eq!(next(&urls), urls);
        assert_eq!(next(&[]), [""], "with nothing to open it asks for the window");
        assert_eq!(next(&["https://a.example/\r\nfile:///etc/passwd".into()]), ["https://a.example/file:///etc/passwd"], "one argument, one line");
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_connection_names_the_process_and_user_behind_it() {
        let dir = temp("peer");
        let path = dir.join("agent.sock");
        let (tx, mut rx) = mpsc::unbounded();
        let mut socket = AgentSocket::new(&dir, tx);
        assert!(connect(&path).is_err(), "off, there is no socket");
        socket.set(true);
        let client = connect(&path).expect("the same user is let in");
        assert_eq!(peer::pid(&client), Some(std::process::id() as i32));
        let peer = gpui::block_on(rx.next()).unwrap();
        assert_eq!(peer.ancestors.first(), Some(&(std::process::id() as i32)));
        // The client is this very program, so the sheet names what started it.
        assert_eq!(peer.pid, peer::parent(std::process::id() as i32));
        socket.set(false);
        assert!(connect(&path).is_err(), "off again");
        std::fs::remove_dir_all(dir).ok();
    }

    #[cfg(unix)]
    #[test]
    fn a_socket_is_the_users_alone() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = temp("mode");
        let path = dir.join("s");
        let _listener = bind(&path).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_connection_that_failed_is_dropped() {
        assert!(mine(Err(io::ErrorKind::ConnectionAborted.into())).is_none());
    }
}
