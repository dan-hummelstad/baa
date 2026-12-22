//! App shell: wires baa-web's browser engine (BaaCore), baa-model's store and
//! baa-ui's root view into one window, and keeps one running instance per
//! profile (PLAN.md §6). On macOS the `baa` program runs it; on Windows the engine's own exe
//! loads it as `baa_shell.dll` (PLAN.md §7).

use std::{
    cell::RefCell,
    fs::File,
    io,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{atomic::{AtomicBool, Ordering}, Arc},
};

use baa_model::{data_dir, Settings, Store, WindowFrame};
use baa_ui::{
    uds::{UnixListener, UnixStream},
    AgentPeer, Browser,
};
use baa_web::{Download, DownloadState, Downloads, WebHost};
use futures::{channel::mpsc, StreamExt as _};
use gpui::{
    actions, point, px, size, AnyWindowHandle, App, AppContext as _, Bounds, DisplayId, Entity, KeyBinding, Pixels, TitlebarOptions, WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowOptions,
};

#[cfg(target_os = "macos")]
mod dock;
mod fatal;
#[cfg(target_os = "macos")]
mod menus;
#[cfg_attr(windows, path = "peer_win.rs")]
mod peer;
#[cfg(target_os = "macos")]
mod updater;

use fatal::fail;

actions!(baa_app, [Quit]);

/// What the engine's exe calls on the main thread instead of Chrome's own main, with
/// `chrome.dll` loaded and no other thread started. The result is the process's exit code.
#[cfg(windows)]
#[unsafe(no_mangle)]
pub extern "C" fn baa_shell_main() -> std::ffi::c_int {
    contained(run)
}

/// A panic must not unwind into the C++ that called. The hook has logged and shown it by then.
#[cfg_attr(not(windows), allow(dead_code, reason = "only the Windows entry is called from C"))]
fn contained(run: fn() -> i32) -> i32 {
    std::panic::catch_unwind(run).unwrap_or(1)
}

/// BaaCore: Chromium's own main runs inside gpui's `[NSApp run]` (on Windows gpui runs inside
/// Chromium's loop), so the order here is load-bearing (PLAN-chromium-phase2.md "Results").
/// Returns the process's exit code.
pub fn run() -> i32 {
    // `baa mcp` (Claude Code's stdio server) bridges to the running app: no engine, no gpui, no lock.
    if std::env::args().nth(1).as_deref() == Some("mcp") {
        mcp_bridge(&data_dir());
        return 0;
    }
    // So that a framework that will not load is an alert and a log line.
    fatal::install_panic_hook();
    let dir = data_dir();
    if let Err(e) = std::fs::create_dir_all(&dir) {
        fail("creating the data directory", e);
    }
    let args: Vec<String> = std::env::args().collect();
    let urls: Vec<String> = args.iter().skip(1).filter(|a| !a.starts_with('-')).cloned().collect();

    // Before Chrome starts, so Chrome's own process singleton never meets a second instance;
    // before the log, so a second launch does not rotate away the running one's log.
    let Some(lock) = single_instance(&dir, &urls) else { return 0 };
    // Held until the process is gone: the engine is not done with its files when this returns.
    std::mem::forget(lock);
    fatal::init_log(&dir);
    // Nothing above starts a thread. Loading the framework installs PartitionAlloc's
    // malloc zone, which is only safe while the process has one thread.
    let core = baa_web::CoreRuntime::load();

    let chromium = dir.join("chromium");
    if let Err(e) = std::fs::create_dir_all(&chromium) {
        fail("creating the Chromium directory", e);
    }
    // Chromium puts the disk cache of a user data dir under Application Support
    // at the same path under Caches, and its sandbox setup fails (logged) when
    // that folder does not exist yet.
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        if let Ok(rest) = chromium.strip_prefix(home.join("Library/Application Support")) {
            let _ = std::fs::create_dir_all(home.join("Library/Caches").join(rest));
        }
    }
    baa_web::migrate_cef_profiles(&dir);
    baa_web::purge_deleted_profiles(&chromium);
    baa_web::share_native_messaging_hosts(&chromium);
    core.install(baa_web::chrome_argv(&args, &chromium));

    let store = Store::open(dir.join("baa.db")).unwrap_or_else(|e| fail("opening baa.db", e));
    let settings = store.load_settings().unwrap_or_default();
    let (tx, rx) = mpsc::unbounded::<String>();
    for url in urls {
        tx.unbounded_send(url).ok();
    }
    listen(&dir, tx.clone());
    let (agent_tx, agent_rx) = mpsc::unbounded::<AgentPeer>();
    let mut agent = AgentSocket { path: dir.join("agent.sock"), tx: agent_tx, stop: None };
    agent.set(settings.claude.enabled);

    // After install: NSApp must be BaaApplication before gpui asks for it.
    let app = gpui_platform::application().with_assets(baa_ui::Assets);
    app.on_open_urls(move |urls| {
        for url in urls {
            tx.unbounded_send(url).ok();
        }
    });
    // A Dock click, or baa opened again, while no window shows.
    app.on_reopen(show);
    app.run(move |cx| {
        let host = core.start(cx);
        let agent = Rc::new(RefCell::new(agent));
        cx.set_global(baa_ui::AgentSwitch(Box::new(move |on| agent.borrow_mut().set(on))));
        launch(host, store, settings, dir, rx, agent_rx, cx);
    });
    core.exit_code()
}

/// A running instance holds the lock; a second launch hands its URLs to it
/// and gets `None`.
fn single_instance(dir: &std::path::Path, urls: &[String]) -> Option<File> {
    // Not truncated: Windows may refuse that for a file another process has locked.
    let lock = File::options().write(true).create(true).truncate(false).open(dir.join("instance.lock")).unwrap_or_else(|e| fail("lock file", e));
    if lock.try_lock().is_err() {
        forward(dir, urls);
        return None;
    }
    Some(lock)
}

/// The rest of start-up, once the engine is up: key bindings, the window,
/// and links from other apps.
fn launch<H: WebHost>(
    host: H,
    store: Store,
    settings: Settings,
    dir: PathBuf,
    mut rx: mpsc::UnboundedReceiver<String>,
    mut agent_rx: mpsc::UnboundedReceiver<AgentPeer>,
    cx: &mut App,
) {
    baa_ui::init(cx);
    // Also tells the settings window where "Edit keymap.json…" goes.
    baa_ui::load_user_keymap(dir.join("keymap.json"), cx);
    cx.on_action(|_: &Quit, cx| quit::<H>(cx));
    cx.bind_keys([KeyBinding::new(if cfg!(target_os = "macos") { "cmd-q" } else { "ctrl-shift-q" }, Quit, None)]);
    #[cfg(target_os = "macos")]
    menus::set(cx);
    // ponytail: gpui does not read the OS reduce-motion flag and we do not
    // either yet; Settings.reduce_motion is the only switch.

    let (display_id, bounds) = window_place(store.window_frame().ok().flatten(), cx);
    let downloads = host.downloads();
    let welcome = store.onboarding_pending().unwrap_or_else(|e| {
        log::error!("reading whether the onboarding is done: {e}");
        false
    });
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        display_id,
        // The sidebar draws the toolbar; the traffic lights sit in it.
        titlebar: Some(TitlebarOptions {
            title: Some("baa".into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(16.), px(19.5))),
        }),
        // Pages are native views under gpui's layer, seen through the hole
        // each page element punches; that needs a transparent layer.
        window_background: WindowBackgroundAppearance::Transparent,
        // AppKit's own titlebar drag moved the window out from under a held back/forward
        // button; baa's toolbar strips drag it themselves (`drag_or_zoom`).
        app_owns_titlebar_drag: true,
        ..Default::default()
    };
    let window: WindowHandle<Browser<H>> = cx
        .open_window(options, |window, cx| cx.new(|cx| Browser::new(host, store, window, cx)))
        .unwrap_or_else(|e| fail("opening the window", e));
    fatal::window_up();
    cx.activate(true);
    cx.set_global(Background { window: window.into(), downloads: downloads.clone(), quitting: false });
    window.update(cx, |_, window, cx| hide_when_last::<H>(window, cx)).ok();
    // Deferred: the new window is not in `cx.windows()` while its view is built.
    cx.observe_new::<Browser<H>>(|_, window, cx| {
        if let Some(window) = window {
            hide_when_last::<H>(window, cx);
        }
        cx.global_mut::<Background>().quitting = false;
    })
    .detach();
    cx.observe(&downloads, |_, cx| {
        if cx.global::<Background>().quitting && !downloading(cx) && nothing_shows(cx) {
            cx.quit();
        }
    })
    .detach();
    // The settings window cannot outlive the browser windows it belongs to.
    cx.on_window_closed(move |cx, _| {
        if !cx.windows().iter().any(|w| w.downcast::<Browser<H>>().is_some()) {
            cx.quit();
        }
    })
    .detach();
    #[cfg(target_os = "macos")]
    dock::menu::<H>(cx);

    if welcome {
        window.update(cx, |browser, window, cx| browser.welcome(window, cx)).ok();
    }

    // To look at the sidebar's update card: otherwise it shows only once an update is downloaded.
    if std::env::var_os("BAA_SHOW_UPDATE_CARD").is_some() {
        window.update(cx, |browser, _, cx| browser.update_ready(cx)).ok();
    }
    #[cfg(target_os = "macos")]
    updates::<H>(cx);

    cx.spawn(async move |cx| {
        while let Some(peer) = agent_rx.next().await {
            let Some(window) = cx.update(|cx| baa_ui::agent_window::<H>(&peer.ancestors, cx)) else { break };
            window.update(cx, |browser, window, cx| browser.serve_agent(peer, window, cx)).ok();
        }
    })
    .detach();

    // Links from other apps open in lil-baa, not the browser (Arc's Little Arc).
    cx.spawn(async move |cx| {
        while let Some(input) = rx.next().await {
            // baa was started again with nothing to open.
            if input.trim().is_empty() {
                cx.update(show);
                continue;
            }
            // ponytail: search engine as of launch; a later settings change
            // applies to forwarded URLs from the next launch.
            let url = settings.resolve_input(&input);
            let Some(window) = cx.update(|cx| baa_ui::front_window::<H>(cx)) else { break };
            window.update(cx, |browser, _, cx| browser.open_external(&url, cx)).ok();
        }
    })
    .detach();
}

/// Sparkle's answers and its downloaded update, to the windows.
#[cfg(target_os = "macos")]
fn updates<H: WebHost>(cx: &mut App) {
    if let Some(updater::Started { ui, mut ready, mut install, mut checked }) = updater::start() {
        cx.set_global(ui);
        cx.spawn(async move |cx| {
            while let Some(outcome) = checked.next().await {
                cx.update(|cx| cx.set_global(outcome));
            }
        })
        .detach();
        cx.spawn(async move |cx| {
            while ready.next().await.is_some() {
                cx.update(|cx| {
                    for w in baa_ui::browser_windows::<H>(cx) {
                        w.update(cx, |browser, _, cx| browser.update_ready(cx)).ok();
                    }
                });
            }
        })
        .detach();
        // Here, between gpui's updates: installing quits the app.
        cx.spawn(async move |_| {
            while install.next().await.is_some() {
                updater::install();
            }
        })
        .detach();
    }
}

/// Closing the last regular window is not quitting: it hides, baa stays in the Dock with
/// its pages and downloads, and a click there brings it back. With other windows open it
/// closes. A fullscreen window has its own desktop, which hiding the whole app leaves cleanly.
/// Windows has no Dock to come back from: there it is quitting, once the downloads are in.
fn hide_when_last<H: WebHost>(window: &mut gpui::Window, cx: &mut App) {
    window.on_window_should_close(cx, |window, cx| {
        let this = window.window_handle().window_id();
        let incognito = !baa_ui::browser_windows::<H>(cx).iter().any(|w| w.window_id() == this);
        let others = baa_ui::browser_windows::<H>(cx).iter().any(|w| {
            w.window_id() != this && w.update(cx, |_, w, _| baa_web::window_shown(w)).unwrap_or(false)
        });
        if incognito || others || (cfg!(windows) && !downloading(cx)) {
            return true;
        }
        if cfg!(windows) {
            cx.global_mut::<Background>().quitting = true;
        }
        cx.global_mut::<Background>().window = window.window_handle();
        if cfg!(target_os = "macos") && window.is_fullscreen() {
            cx.hide();
        } else {
            baa_web::hide_window(window);
        }
        false
    });
}

/// What goes on while no window shows. Closing the browser window only hides it, and a
/// quit waits for the downloads under way: only a force quit cuts them off.
struct Background {
    window: AnyWindowHandle,
    downloads: Entity<Downloads>,
    /// ⌘Q came while files were coming in: baa quits when they are done, unless it is
    /// opened again first.
    quitting: bool,
}

impl gpui::Global for Background {}

/// A file is coming in. One that Chrome holds back for Keep or Discard is not: it waits
/// for the user, who has just left.
fn downloading(cx: &App) -> bool {
    coming_in(&cx.global::<Background>().downloads.read(cx).items)
}

fn coming_in(items: &[Download]) -> bool {
    items.iter().any(|d| d.state == DownloadState::InProgress && d.danger.is_none())
}

fn nothing_shows(cx: &mut App) -> bool {
    let main = cx.global::<Background>().window;
    cx.windows().len() == 1 && !main.update(cx, |_, window, _| baa_web::window_shown(window)).unwrap_or(false)
}

/// ⌘Q and the menu's Quit. Downloads under way finish first: the windows go, baa stays in
/// the Dock and quits when they are done.
// ponytail: the Dock's own Quit, a logout and "Restart and Update" end baa at once; they
// do not come through here. A download that stalls keeps baa running until it is opened
// again and the download cancelled; give the wait a limit if that bites.
fn quit<H: WebHost>(cx: &mut App) {
    if !cx.has_global::<Background>() || !downloading(cx) {
        return cx.quit();
    }
    cx.global_mut::<Background>().quitting = true;
    // The window that stays (hidden) is a regular one still open; the others close.
    if let Some(front) = baa_ui::front_window::<H>(cx) {
        cx.global_mut::<Background>().window = front.into();
    }
    let main = cx.global::<Background>().window;
    for handle in cx.windows() {
        handle
            .update(cx, |_, window, _| {
                if handle == main {
                    baa_web::hide_window(window);
                } else {
                    window.remove_window();
                }
            })
            .ok();
    }
}

/// Brings the browser window back, and calls off a quit that was waiting.
fn show(cx: &mut App) {
    if !cx.has_global::<Background>() {
        return;
    }
    cx.global_mut::<Background>().quitting = false;
    let main = cx.global::<Background>().window;
    cx.activate(true);
    main.update(cx, |_, window, _| window.activate_window()).ok();
}

/// Where the window opens: as it was last left, on the display it was on (the main one
/// if that is gone), or the usual size in the middle when nothing usable is saved.
fn window_place(saved: Option<WindowFrame>, cx: &App) -> (Option<DisplayId>, Bounds<Pixels>) {
    let usual = || (None, Bounds::centered(None, size(px(1280.), px(860.)), cx));
    let Some(saved) = saved else { return usual() };
    let named = |d: &Rc<dyn gpui::PlatformDisplay>| d.uuid().ok().map(|id| id.to_string()) == saved.display;
    let display = cx.displays().into_iter().find(|d| saved.display.is_some() && named(d)).or_else(|| cx.primary_display());
    let Some(display) = display else { return usual() };
    let area = display.bounds().size;
    if !frame_fits(saved.frame, (f32::from(area.width), f32::from(area.height))) {
        return usual();
    }
    let [x, y, w, h] = saved.frame;
    (Some(display.id()), Bounds::new(point(px(x), px(y)), size(px(w), px(h))))
}

/// The saved frame is a file's word: it is used only when it is a window that can be
/// seen and taken hold of on a display of this size (its top edge on it, 100 points of
/// its width).
fn frame_fits([x, y, w, h]: [f32; 4], (display_w, display_h): (f32, f32)) -> bool {
    [x, y, w, h].iter().all(|v| v.is_finite())
        && (400. ..=20_000.).contains(&w)
        && (300. ..=20_000.).contains(&h)
        && x + w >= 100.
        && x <= display_w - 100.
        && (0. ..=display_h - 100.).contains(&y)
}

// Open-URL IPC: one URL per line over a socket next to the lock, a blank line for "come to the
// front". On macOS, LaunchServices (`open`, default-browser clicks) goes through on_open_urls
// instead; this covers launching the binary directly. On Windows it is the only way in.
fn forward(dir: &Path, urls: &[String]) {
    match connect(&dir.join("ipc.sock")).and_then(|stream| {
        #[cfg(windows)]
        if let Some(pid) = peer::pid(&stream) {
            // SAFETY: no preconditions. The user started this process, so Windows lets it, and
            // not the baa that runs, say who may come to the front.
            unsafe { windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(pid as u32) }.ok();
        }
        hand_over(&stream, urls)
    }) {
        Ok(()) => eprintln!("baa is already running on {}; handed over {} URL(s). Quit it to start this copy.", dir.display(), urls.len()),
        Err(e) => eprintln!("baa is already running but did not answer: {e}"),
    }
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

fn listen(dir: &Path, tx: mpsc::UnboundedSender<String>) {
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
fn mcp_bridge(dir: &Path) {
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
struct AgentSocket {
    path: PathBuf,
    tx: mpsc::UnboundedSender<AgentPeer>,
    /// Set while bound: tells the accept thread to stop.
    stop: Option<Arc<AtomicBool>>,
}

impl AgentSocket {
    fn set(&mut self, on: bool) {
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
    use super::*;
    use baa_web::DangerKind;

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
            forward(&dir, urls);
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
        let mut socket = AgentSocket { path: path.clone(), tx, stop: None };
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

    #[test]
    fn a_panic_ends_as_an_exit_code() {
        assert_eq!(contained(|| 7), 7);
        assert_eq!(contained(|| panic!("a test's own")), 1);
    }

    #[test]
    fn a_quit_waits_only_for_files_that_are_coming_in() {
        let download = |state, danger| Download {
            id: 1,
            url: "https://a.example/f.zip".into(),
            path: "/tmp/f.zip".into(),
            received_bytes: 5,
            total_bytes: 10,
            state,
            ephemeral: false,
            danger,
        };
        assert!(!coming_in(&[]));
        assert!(coming_in(&[download(DownloadState::Complete, None), download(DownloadState::InProgress, None)]));
        assert!(!coming_in(&[download(DownloadState::Complete, None), download(DownloadState::Canceled, None)]));
        // Held back for Keep or Discard: nobody is there to answer, so it does not hold baa open.
        assert!(!coming_in(&[download(DownloadState::InProgress, Some(DangerKind::Dangerous))]));
    }

    #[test]
    fn a_saved_frame_is_used_only_where_it_can_be_seen() {
        let display = (1512., 982.);
        assert!(frame_fits([40., 60., 1400., 900.], display));
        assert!(frame_fits([-300., 25., 800., 600.], display), "partly off the left edge is still in reach");
        for bad in [
            [f32::NAN, 0., 800., 600.],
            [0., 0., 50., 600.],
            [0., 0., 800., 1e9],
            [3000., 60., 800., 600.],
            [-900., 60., 800., 600.],
            [40., -200., 800., 600.],
            [40., 950., 800., 600.],
        ] {
            assert!(!frame_fits(bad, display), "{bad:?}");
        }
    }
}
