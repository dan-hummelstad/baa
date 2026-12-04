//! The Claude chat panel (⌘J): runs the user's `claude` CLI against baa's own tools (PLAN-m4-features D1).
//! The child is an ordinary MCP client of `baa mcp`; it gets no credentials from here and
//! inherits the environment as it is.

use std::{
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    time::SystemTime,
};

use baa_model::{ChatRecord, Store, TabId};
use baa_web::WebHost;
use futures::{channel::mpsc, StreamExt};
use gpui::{div, prelude::*, px, AnyElement, App, Context, FocusHandle, Hsla, ScrollHandle, SharedString, Window};
use serde_json::{json, Value};

use crate::{
    browser::{cut_left, host_of, shadow, tab_title, Browser},
    icons::icon,
    input::{self, Key, TextField},
    library::{ink_mid, ink_soft, raised, Section},
    markdown,
    settings::Tab,
    controls::{lean, Look},
    theme::{ascii, fade, mix, r, Theme},
};

/// The field grows with its text to about seven lines, then scrolls.
const FIELD_MAX_H: f32 = 112.;
const INSTALL: &str = "curl -fsSL https://claude.ai/install.sh | bash";

#[derive(Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Entry {
    User(String),
    Assistant(String),
    Thinking(String),
    ToolUse { name: String, summary: String },
    Notice(String),
    /// The turn ended; not drawn.
    Done,
}

enum Msg {
    Line(String),
    Stderr(String),
    Closed,
}

/// A chat the switcher can go back to.
#[derive(Default)]
pub(crate) struct Chat {
    /// Its row in `baa.db`; 0 until its first message.
    id: i64,
    /// An incognito tab was in its context or Space; never stored.
    private: bool,
    pub(crate) transcript: Vec<Entry>,
    /// `claude`'s id for this chat, so a switch or a restart resumes it.
    session: Option<String>,
    /// When the chat last had a message, and the site it began on.
    at: u64,
    host: String,
}

/// What `baa.db` keeps of a chat: nothing for an empty or incognito one.
fn chat_record(c: &Chat) -> Option<ChatRecord> {
    if c.private || !c.transcript.iter().any(|e| matches!(e, Entry::User(_))) {
        return None;
    }
    Some(ChatRecord {
        id: c.id,
        at: c.at as i64,
        host: c.host.clone(),
        session: c.session.clone(),
        transcript: serde_json::to_string(&c.transcript).expect("entries serialize"),
    })
}

/// Writes the chat, or removes it when it is incognito (it may have turned so after a save).
fn persist_chat(store: &Store, c: &Chat) {
    let saved = match chat_record(c) {
        Some(r) => store.save_chat(&r),
        None => store.remove_chat(c.id),
    };
    if let Err(e) = saved {
        log::error!("saving chat: {e}");
    }
}

fn restore(r: ChatRecord) -> Option<Chat> {
    Some(Chat {
        id: r.id,
        private: false,
        transcript: serde_json::from_str(&r.transcript).ok()?,
        session: r.session,
        at: r.at as u64,
        host: r.host,
    })
}

impl Panel {
    /// The panel or its field has the keyboard.
    pub(crate) fn focused(&self, window: &Window, cx: &App) -> bool {
        self.view.as_ref().is_some_and(|f| f.contains_focused(window, cx))
    }

    pub(crate) fn field_focused(&self, window: &Window) -> bool {
        self.focus.as_ref().is_some_and(|f| f.is_focused(window))
    }

    /// The switcher's rows in order: the open chat (if it has a message), up to 8 others, New chat.
    fn picks(&self) -> Vec<Pick> {
        let current = self.chat.transcript.iter().any(|e| matches!(e, Entry::User(_)));
        current.then_some(Pick::Current).into_iter().chain((0..self.chats.len().min(8)).map(Pick::Chat)).chain([Pick::New]).collect()
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Pick {
    Current,
    Chat(usize),
    New,
}

#[derive(Default)]
pub(crate) struct Panel {
    /// The field's; `view` holds it, and has the keyboard after Esc gives it back.
    focus: Option<FocusHandle>,
    view: Option<FocusHandle>,
    pub(crate) field: TextField,
    /// The open chat.
    pub(crate) chat: Chat,
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    /// A message is out and its turn has not ended.
    pub(crate) busy: bool,
    /// What the thinking row says for this turn.
    quip: &'static str,
    not_found: bool,
    not_logged_in: bool,
    /// Bumped by every kill, so a reader task of an older child stops.
    generation: u64,
    scroll: ScrollHandle,
    /// The other chats, newest first: saved ones from earlier launches and this run's.
    pub(crate) chats: Vec<Chat>,
    pub(crate) switcher: bool,
    /// The switcher row ↑↓ and ↩ act on.
    pub(crate) pick: usize,
    field_scroll: ScrollHandle,
    /// Tabs added with "Add context"; the active tab counts unless `hide_active`.
    context: Vec<TabId>,
    hide_active: bool,
}

/// Claude Code's way of saying "working on it": one playful verb per turn.
const QUIPS: &[&str] = &[
    "Thinking", "Pondering", "Musing", "Noodling", "Percolating", "Mulling", "Ruminating", "Cogitating",
    "Brewing", "Tinkering", "Wrangling", "Untangling", "Simmering", "Conjuring", "Sleuthing", "Grazing",
];
/// A star that twinkles through these while the turn runs.
const TWINKLE: &[&str] = &["·", "✢", "✳", "✶", "✻", "✽", "✻", "✶", "✳", "✢"];

fn quip() -> &'static str {
    // ponytail: the clock's nanoseconds as the dice; nothing here needs real randomness.
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
    QUIPS[n as usize % QUIPS.len()]
}

/// "✻ Pondering…", the star twinkling and the words breathing, until the turn ends.
fn thinking(quip: &'static str, theme: &Theme) -> impl IntoElement {
    use gpui::{pulsating_between, Animation, AnimationExt};
    let star = div().w(px(12.)).flex_none().text_color(theme.accent).with_animation(
        "chat-twinkle",
        Animation::new(std::time::Duration::from_millis(1200)).repeat(),
        |d, t| d.child(TWINKLE[((t * TWINKLE.len() as f32) as usize).min(TWINKLE.len() - 1)]),
    );
    div()
        .id("chat-thinking")
        .debug_selector(|| "chat-thinking".into())
        .flex_none()
        .px(px(4.))
        .flex()
        .items_center()
        .gap(px(7.))
        .text_size(px(12.5))
        .child(star)
        .child(div().text_color(theme.ink_muted).child(format!("{quip}…")).with_animation(
            "chat-breathe",
            Animation::new(std::time::Duration::from_millis(1600)).repeat().with_easing(pulsating_between(0.45, 1.0)),
            |d, t| d.opacity(t),
        ))
}

/// One stream-json line from the child as transcript entries; anything unknown is nothing.
fn parse_line(line: &str) -> Vec<Entry> {
    let Ok(v) = serde_json::from_str::<Value>(line) else { return Vec::new() };
    match v["type"].as_str() {
        Some("assistant") => v["message"]["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|b| match b["type"].as_str()? {
                "text" => Some(Entry::Assistant(b["text"].as_str()?.trim().to_string())).filter(|e| *e != Entry::Assistant(String::new())),
                "thinking" => Some(Entry::Thinking(b["thinking"].as_str()?.trim().to_string())).filter(|e| *e != Entry::Thinking(String::new())),
                "tool_use" => Some(Entry::ToolUse {
                    name: b["name"].as_str()?.trim_start_matches("mcp__baa__").to_string(),
                    summary: summarize(&b["input"]),
                }),
                _ => None,
            })
            .collect(),
        Some("result") => {
            let mut out = Vec::new();
            if v["is_error"].as_bool() == Some(true) {
                let text = v["result"].as_str().unwrap_or("Claude stopped with an error.");
                out.push(Entry::Notice(text.to_string()));
            }
            out.push(Entry::Done);
            out
        }
        _ => Vec::new(),
    }
}

/// Why the child must stop, from its `system`/`init` line: a tool or MCP server that is not
/// baa's (a settings file or plugin got in, or a flag above stopped working). Fails closed on a
/// name that is not a string.
fn init_problem(line: &str) -> Option<String> {
    let v: Value = serde_json::from_str(line).ok()?;
    if v["type"] != "system" || v["subtype"] != "init" {
        return None;
    }
    let tools = v["tools"].as_array().into_iter().flatten().map(|t| t.as_str().unwrap_or("?"));
    let servers = v["mcp_servers"].as_array().into_iter().flatten().map(|s| s["name"].as_str().unwrap_or("?"));
    let shown: Vec<&str> =
        tools.filter(|t| !t.starts_with("mcp__baa__")).chain(servers.filter(|s| *s != "baa")).take(5).collect();
    if shown.is_empty() {
        return None;
    }
    Some(format!("Stopped claude: it started with tools that are not baa's ({}). Check its settings and plugins.", shown.join(", ")))
}

/// `key=value` pairs of a tool's input on one line.
fn summarize(input: &Value) -> String {
    let Some(map) = input.as_object() else { return String::new() };
    let s: Vec<String> = map
        .iter()
        .map(|(k, v)| format!("{k}={}", v.as_str().map_or_else(|| v.to_string(), str::to_string)))
        .collect();
    let s = s.join(" ");
    match s.char_indices().nth(80) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s,
    }
}

/// `read_page` reads as "Read page".
fn tool_label(name: &str) -> String {
    let s = name.replace('_', " ");
    let mut c = s.chars();
    c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

fn needs_login(text: &str) -> bool {
    let t = text.to_lowercase();
    ["login", "log in", "/login", "api key"].iter().any(|k| t.contains(k))
}

/// Arguments after the binary. `--mcp-config`, `--allowedTools` and `--tools` are variadic, so each is
/// followed by another flag, never by a positional; the prompt comes over stdin. `nonce` goes in the
/// MCP server's own environment, so only `baa mcp` gets it, not `claude`'s other children.
/// `auto`: Claude Code's auto mode, with only the read tools pre-allowed so its classifier
/// judges every act (baa then skips its own sheet for this child).
fn argv(exe: &Path, nonce: &str, resume: Option<&str>, auto: bool) -> Vec<String> {
    let config = json!({"mcpServers": {"baa": {"type": "stdio", "command": exe.to_string_lossy(), "args": ["mcp"], "env": {"BAA_AGENT_NONCE": nonce}}}});
    let allowed = if auto { crate::agent::read_tools() } else { "mcp__baa__*".into() };
    [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--mcp-config",
        &config.to_string(),
        "--strict-mcp-config",
        "--allowedTools",
        &allowed,
        "--tools",
        "",
        "--permission-prompt-tool",
        "mcp__baa__approve",
        // No user, project or local settings: their hooks, permissions and MCP servers would run
        // beside baa's tools. `init_problem` checks what the child started with.
        "--setting-sources",
        "",
    ]
    .into_iter()
    .chain(auto.then_some(["--permission-mode", "auto"]).into_iter().flatten())
    .chain(resume.into_iter().flat_map(|id| ["--resume", id]))
    .map(String::from)
    .collect()
}

/// The session id on a stream-json line. It becomes an argument, so only a plain id is taken.
fn session_of(line: &str) -> Option<String> {
    let v: Value = serde_json::from_str(line).ok()?;
    let id = v["session_id"].as_str()?;
    let plain = !id.is_empty() && !id.starts_with('-') && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    plain.then(|| id.to_string())
}

/// What Claude is told about the context chips: tab ids for its tools, never page text.
fn with_context(text: &str, tabs: &[u64]) -> String {
    if tabs.is_empty() {
        return text.to_string();
    }
    let ids: Vec<String> = tabs.iter().map(|t| format!("tab {t}")).collect();
    format!("{text}\n\n(Context: {} in baa.)", ids.join(", "))
}

/// The switcher's name for a chat: its first message, first line.
pub(crate) fn title_of(transcript: &[Entry]) -> String {
    transcript
        .iter()
        .find_map(|e| match e {
            Entry::User(t) => t.lines().next().map(str::to_string),
            _ => None,
        })
        .unwrap_or_else(|| "New chat".into())
}

/// "2h ago · dailyread.news".
fn meta(now: u64, then: u64, host: &str) -> String {
    let when = match now.saturating_sub(then) {
        _ if then == 0 => String::new(),
        0..60 => "Just now".into(),
        s @ 60..3600 => format!("{}m ago", s / 60),
        s @ 3600..86_400 => format!("{}h ago", s / 3600),
        _ => crate::library::ago(now as i64, then as i64),
    };
    [when.as_str(), host].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")
}

fn user_line(text: &str) -> String {
    json!({"type": "user", "message": {"role": "user", "content": [{"type": "text", "text": text}]}}).to_string() + "\n"
}

/// Mirrors `data_dir` in crates/baa/src/main.rs.
fn agent_dir() -> PathBuf {
    let var = |name| std::env::var_os(name).map(PathBuf::from);
    let base = var("BAA_DATA_DIR").unwrap_or_else(|| {
        var("HOME").map(|h| h.join("Library/Application Support")).unwrap_or_else(std::env::temp_dir).join(if cfg!(debug_assertions) { "baa Dev" } else { "baa" })
    });
    base.join("agent")
}

/// Off the main thread: a login shell is slow. The absolute, existing path `command -v claude` prints.
fn resolve_claude(configured: Option<String>, found: Option<String>) -> Option<String> {
    let exists = |p: &String| Path::new(p).is_absolute() && Path::new(p).exists();
    if let Some(p) = configured.filter(|p| !p.is_empty()) {
        return Some(p);
    }
    if let Some(p) = found.filter(exists) {
        return Some(p);
    }
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
    let out = Command::new(shell).args(["-lc", "command -v claude"]).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    String::from_utf8_lossy(&out.stdout).lines().map(|l| l.trim().to_string()).find(exists)
}

impl<H: WebHost> Browser<H> {
    pub(crate) fn toggle_agent_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.library.as_ref().is_some_and(|l| l.section == Section::Chat) {
            return self.close_library(window, cx);
        }
        self.open_chat(window, cx);
    }

    /// The Library's Chat section, with the sidebar brought out if it was collapsed.
    pub(crate) fn open_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_library(Section::Chat, window, cx);
        let ready = self.chat_field_shown();
        let p = &mut self.agent.panel;
        let view = p.view.get_or_insert_with(|| cx.focus_handle()).clone();
        let field = p.focus.get_or_insert_with(|| cx.focus_handle()).clone();
        window.focus(if ready { &field } else { &view }, cx);
    }

    /// Claude is on and found, so the panel has its field.
    fn chat_field_shown(&self) -> bool {
        self.settings.claude.enabled && !self.agent.panel.not_found
    }

    /// Kills the child and reaps it off the main thread.
    pub(crate) fn kill_agent_child(&mut self) {
        let p = &mut self.agent.panel;
        p.generation += 1;
        p.stdin = None;
        p.busy = false;
        self.agent.nonce = None;
        if let Some(mut child) = p.child.take() {
            let _ = child.kill();
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
        // A stop, a switch or quitting can cut a turn short; keep what arrived.
        self.save_chat();
    }

    fn save_chat(&self) {
        if let Some(store) = self.store() {
            persist_chat(store, &self.agent.panel.chat);
        }
    }

    /// Saved chats into the switcher, at launch.
    pub(crate) fn restore_chats(&mut self) {
        let saved = self.store().and_then(|s| s.chats(50).ok()).unwrap_or_default();
        self.agent.panel.chats = saved.into_iter().filter_map(restore).collect();
    }

    fn send_agent_message(&mut self, cx: &mut Context<Self>) {
        let p = &mut self.agent.panel;
        let text = p.field.text.trim().to_string();
        if text.is_empty() || p.busy || !self.settings.claude.enabled {
            return;
        }
        p.field = TextField::default();
        p.busy = true;
        p.quip = quip();
        p.not_logged_in = false;
        p.switcher = false;
        p.chat.transcript.push(Entry::User(text.clone()));
        p.scroll.scroll_to_bottom();
        p.chat.at = baa_model::now();
        let context = self.chat_context();
        let in_incognito = |space| self.session.space(space).is_some_and(|s| s.ephemeral);
        let private = self.session.active_space().is_some_and(in_incognito)
            || context.iter().any(|t| self.session.tab(*t).is_some_and(|t| in_incognito(t.space)));
        let p = &mut self.agent.panel;
        p.chat.private |= private;
        if p.chat.id == 0 {
            p.chat.id = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(1, |d| d.as_micros() as i64);
        }
        if p.chat.host.is_empty() {
            p.chat.host = context.first().and_then(|id| self.session.tab(*id)).map(|t| host_of(&t.url)).unwrap_or_default();
        }
        let text = with_context(&text, &context.iter().map(|t| t.0).collect::<Vec<_>>());
        self.save_chat();
        let p = &mut self.agent.panel;
        if p.stdin.is_some() {
            return self.write_agent_line(&text, cx);
        }
        let generation = p.generation;
        let claude = self.settings.claude.clone();
        let found = cx.background_spawn(async move { resolve_claude(claude.claude_path, claude.found_path) });
        cx.spawn(async move |this, cx| {
            let path = found.await;
            let _ = this.update(cx, |this, cx| {
                if this.agent.panel.generation == generation {
                    this.start_agent_child(path, &text, cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn write_agent_line(&mut self, text: &str, cx: &mut Context<Self>) {
        let p = &mut self.agent.panel;
        let ok = p.stdin.as_mut().is_some_and(|s| s.write_all(user_line(text).as_bytes()).and_then(|_| s.flush()).is_ok());
        if !ok {
            self.kill_agent_child();
            self.agent.panel.chat.transcript.push(Entry::Notice("Claude is no longer running. Send again to restart it.".into()));
        }
        cx.notify();
    }

    fn start_agent_child(&mut self, path: Option<String>, first: &str, cx: &mut Context<Self>) {
        let p = &mut self.agent.panel;
        let Some(path) = path else {
            p.not_found = true;
            p.busy = false;
            if let Some(Entry::User(t)) = p.chat.transcript.pop() {
                p.field = TextField { text: t, ..Default::default() };
            }
            return cx.notify();
        };
        p.not_found = false;
        let c = &mut self.settings.claude;
        if c.claude_path.as_deref().is_none_or(str::is_empty) && c.found_path.as_deref() != Some(&path) {
            c.found_path = Some(path.clone());
            self.save_settings(cx);
        }
        match self.spawn_agent(&path, cx) {
            Ok(()) => self.write_agent_line(first, cx),
            Err(e) => {
                let p = &mut self.agent.panel;
                p.busy = false;
                p.chat.transcript.push(Entry::Notice(format!("Could not start claude: {e}")));
                cx.notify();
            }
        }
    }

    fn spawn_agent(&mut self, claude: &str, cx: &mut Context<Self>) -> std::io::Result<()> {
        let exe = std::env::current_exe()?;
        let dir = agent_dir();
        std::fs::create_dir_all(&dir)?;
        // The hello of the `baa mcp` this child starts: lets it in without the connect sheet, once.
        let auto = self.settings.claude.auto_mode;
        let mut nonce = crate::agent::issue_nonce(auto, cx.background_executor().now());
        let mut child = Command::new(claude)
            .args(argv(&exe, &nonce.secret, self.agent.panel.chat.session.as_deref(), auto))
            .current_dir(dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
        let (tx, mut rx) = mpsc::unbounded();
        if let Some(out) = stdout {
            let tx = tx.clone();
            std::thread::spawn(move || {
                for line in BufReader::new(out).lines().map_while(Result::ok) {
                    let _ = tx.unbounded_send(Msg::Line(line));
                }
                let _ = tx.unbounded_send(Msg::Closed);
            });
        }
        if let Some(mut err) = stderr {
            std::thread::spawn(move || {
                let mut s = String::new();
                let _ = err.read_to_string(&mut s);
                let tail: Vec<&str> = s.lines().rev().take(3).collect();
                let _ = tx.unbounded_send(Msg::Stderr(tail.into_iter().rev().collect::<Vec<_>>().join("\n")));
            });
        }
        nonce.child = i32::try_from(child.id()).ok();
        self.agent.nonce = Some(nonce);
        let p = &mut self.agent.panel;
        p.stdin = child.stdin.take();
        p.child = Some(child);
        let generation = p.generation;
        cx.spawn(async move |this, cx| {
            while let Some(msg) = rx.next().await {
                let alive = this.update(cx, |this, cx| {
                    if this.agent.panel.generation != generation {
                        return false;
                    }
                    this.on_agent_msg(msg, cx);
                    true
                });
                if !matches!(alive, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
        Ok(())
    }

    fn on_agent_msg(&mut self, msg: Msg, cx: &mut Context<Self>) {
        match msg {
            Msg::Line(line) => {
                if let Some(why) = init_problem(&line) {
                    log::warn!("agent panel: {why}");
                    self.kill_agent_child();
                    self.agent.panel.chat.transcript.push(Entry::Notice(why));
                    return cx.notify();
                }
                let p = &mut self.agent.panel;
                if let Some(id) = session_of(&line) {
                    p.chat.session = Some(id);
                }
                for e in parse_line(&line) {
                    match e {
                        Entry::Done => p.busy = false,
                        Entry::Notice(ref t) if needs_login(t) => p.not_logged_in = true,
                        Entry::Notice(_) | Entry::Assistant(_) | Entry::Thinking(_) | Entry::ToolUse { .. } | Entry::User(_) => {}
                    }
                    if e != Entry::Done && !matches!(&e, Entry::Notice(t) if needs_login(t)) {
                        p.chat.transcript.push(e);
                    }
                }
                p.scroll.scroll_to_bottom();
                if !p.busy {
                    self.save_chat();
                }
            }
            Msg::Stderr(tail) => {
                // ponytail: any stderr text is shown, the exit code is not read.
                if !tail.trim().is_empty() {
                    if needs_login(&tail) {
                        self.agent.panel.not_logged_in = true;
                    }
                    self.agent.panel.chat.transcript.push(Entry::Notice(tail));
                }
            }
            Msg::Closed => {
                self.agent.nonce = None;
                let p = &mut self.agent.panel;
                p.generation += 1;
                p.stdin = None;
                p.busy = false;
                if let Some(mut child) = p.child.take() {
                    std::thread::spawn(move || {
                        let _ = child.wait();
                    });
                }
            }
        }
        cx.notify();
    }

    fn on_panel_key(&mut self, event: &gpui::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let p = &mut self.agent.panel;
        let before = p.field.text.len();
        let key = p.field.handle(&event.keystroke, cx);
        match key {
            Key::Submit | Key::Cancel if event.is_held => {}
            Key::Submit if p.switcher => self.take_pick(cx),
            Key::Submit => self.send_agent_message(cx),
            Key::Cancel => self.panel_escape(window, cx),
            Key::Up | Key::Down if p.switcher => {
                let last = p.picks().len() - 1;
                p.pick = if key == Key::Up { p.pick.saturating_sub(1) } else { (p.pick + 1).min(last) };
            }
            // As in a shell: the last prompt comes back to be edited.
            Key::Up if p.field.text.is_empty() && !p.busy => {
                if let Some(t) = p.chat.transcript.iter().rev().find_map(|e| if let Entry::User(t) = e { Some(t.clone()) } else { None }) {
                    p.field = TextField { text: t, ..Default::default() };
                    p.field_scroll.scroll_to_bottom();
                }
            }
            // ponytail: the grown field follows typing at its end only; an edit higher up in a
            // long draft can sit out of view until scrolled to.
            Key::Edited if p.field.text.len() > before => p.field_scroll.scroll_to_bottom(),
            _ => {}
        }
        key.stop_unless_typed(cx);
        cx.notify();
    }

    /// Keys while the panel has the keyboard but its field does not (after Esc).
    fn on_view_key(&mut self, event: &gpui::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let p = &self.agent.panel;
        if p.field_focused(window) || event.is_held || event.keystroke.modifiers.modified() {
            return;
        }
        match event.keystroke.key.as_str() {
            "escape" => self.panel_escape(window, cx),
            "enter" => {
                if let Some(f) = p.focus.clone() {
                    window.focus(&f, cx);
                }
            }
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// Esc undoes one thing at a time: the switcher, then a running answer, then the field's
    /// hold on the keyboard (its text stays), then the Fold.
    fn panel_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let p = &mut self.agent.panel;
        if p.switcher {
            p.switcher = false;
        } else if p.busy {
            self.stop_agent(cx);
        } else if p.field_focused(window) {
            if let Some(v) = p.view.clone() {
                window.focus(&v, cx);
            }
        } else {
            self.close_library(window, cx);
        }
    }

    fn take_pick(&mut self, cx: &mut Context<Self>) {
        let p = &mut self.agent.panel;
        match p.picks().get(p.pick).copied() {
            Some(Pick::Chat(i)) => self.switch_chat(Some(i), cx),
            Some(Pick::New) => self.switch_chat(None, cx),
            Some(Pick::Current) | None => p.switcher = false,
        }
    }

    fn toggle_switcher(&mut self, cx: &mut Context<Self>) {
        let p = &mut self.agent.panel;
        p.switcher ^= true;
        p.pick = 0;
        cx.notify();
    }

    /// The tabs this chat points Claude at: the active tab unless dismissed, then any added.
    pub(crate) fn chat_context(&self) -> Vec<TabId> {
        let p = &self.agent.panel;
        let mut out: Vec<TabId> = self.active_tab().filter(|_| !p.hide_active).into_iter().collect();
        for id in &p.context {
            if !out.contains(id) && self.session.tab(*id).is_some() {
                out.push(*id);
            }
        }
        out
    }

    pub(crate) fn add_chat_context(&mut self, id: TabId, cx: &mut Context<Self>) {
        let active = self.active_tab();
        let p = &mut self.agent.panel;
        if Some(id) == active {
            p.hide_active = false;
        } else if !p.context.contains(&id) {
            p.context.push(id);
        }
        cx.notify();
    }

    fn close_switcher(&mut self, _: &gpui::MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.agent.panel.switcher) {
            cx.notify();
        }
    }

    /// Shelves the current chat and opens chat `i` of the switcher, or a new one.
    /// ⌘N in the chat.
    pub(crate) fn new_chat(&mut self, cx: &mut Context<Self>) {
        self.switch_chat(None, cx);
    }

    fn switch_chat(&mut self, i: Option<usize>, cx: &mut Context<Self>) {
        self.kill_agent_child();
        let p = &mut self.agent.panel;
        let next = i.filter(|i| *i < p.chats.len()).map(|i| p.chats.remove(i)).unwrap_or_default();
        let cur = std::mem::replace(&mut p.chat, next);
        if cur.transcript.iter().any(|e| matches!(e, Entry::User(_))) {
            p.chats.insert(0, cur);
        }
        p.switcher = false;
        p.context.clear();
        p.hide_active = false;
        p.not_logged_in = false;
        p.scroll.scroll_to_bottom();
        cx.notify();
    }

    /// The Library's Chat section body (pen.dev "baa · Side Panel — Chat").
    pub(crate) fn render_agent_panel(&self, theme: &Theme, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = &self.agent.panel;
        let (focus, view) = (p.focus.clone()?, p.view.clone()?);
        let (mid, soft) = (ink_mid(theme), ink_soft(theme));
        // The mock's milky whites on the gradient; ASCII Chrome's navy boxes.
        let milk = |a: f32| if ascii() { theme.glass_strong } else { Hsla { a, ..gpui::white() } };
        let btn = |id: &'static str, label: &'static str, cx: &mut Context<Self>| {
            let key = (id, 0);
            let (h, p) = self.touch(key, true);
            let el = div()
                .id(key)
                .h(px(24.))
                .px(px(10.))
                .flex()
                .items_center()
                .rounded(r(6.))
                .bg(mix(theme.glass_strong, theme.hover, h.max(p)))
                .text_size(px(12.))
                .text_color(theme.ink)
                .child(label);
            self.wire(el, key, true, cx)
        };
        let shown = self.follow(("chat-switcher", 0), p.switcher, cx);
        let header = div()
            .flex_none()
            .relative()
            .mt(px(6.))
            .h(px(34.))
            .flex()
            .items_center()
            .justify_center()
            .child({
                let key = ("chat-title", 0);
                let (h, pr) = self.touch(key, true);
                let title = raised(div().id(key).debug_selector(|| "chat-title-0".into()), theme)
                    .max_w(px(170.))
                    .h(px(29.))
                    .px(px(11.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .rounded(r(9.))
                    .bg(lean(theme.glass_strong, theme.ink_muted, h.max(shown), pr))
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_switcher(cx)))
                    .child(div().min_w_0().truncate().text_size(px(14.)).font_weight(gpui::FontWeight::BOLD).child(title_of(&p.chat.transcript)))
                    .child(icon("chevron-down", 14., theme.ink_muted).with_transformation(gpui::Transformation::rotate(gpui::radians(std::f32::consts::PI * shown))));
                self.wire(title, key, true, cx)
            })
            .child(
                div()
                    .absolute()
                    .right_0()
                    .flex()
                    .gap(px(2.))
                    .child(
                        self.tip(self.pressable(("agent-close", 0), Look::Icon("x"), true, theme, cx), "Close", Some(Box::new(crate::actions::ToggleLibrary)))
                            .on_click(cx.listener(|this, _, window, cx| this.close_library(window, cx))),
                    ),
            );

        let now = baa_model::now();
        let switcher = (shown > 0.01).then(|| {
            let picks = p.picks();
            let rows = picks.iter().enumerate().map(|(n, pick)| {
                let (key, chat) = match *pick {
                    Pick::Current => (("chat-row", 0), Some(&p.chat)),
                    Pick::Chat(i) => (("chat-row", i as u64 + 1), p.chats.get(i)),
                    Pick::New => (("chat-new", 0), None),
                };
                let sel = self.follow(("chat-pick", n as u64), p.switcher && p.pick == n, cx);
                let row = self.pressable(key, Look::Row(sel), true, theme, cx).px(px(8.)).py(px(6.)).gap(px(10.));
                let pick = *pick;
                let row = row.on_click(cx.listener(move |this, _, _, cx| {
                    this.agent.panel.pick = n;
                    this.take_pick(cx);
                }));
                let Some(c) = chat else {
                    return row
                        .child(icon("plus", 15., theme.ink))
                        .child(div().flex_1().text_size(px(12.5)).font_weight(gpui::FontWeight::SEMIBOLD).child("New chat"))
                        .child(div().text_size(px(10.5)).text_color(soft).child("⌘N"));
                };
                let current = pick == Pick::Current;
                let meta = meta(now, c.at, &c.host);
                row.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(1.))
                        .child(
                            div()
                                .truncate()
                                .text_size(px(12.5))
                                .font_weight(if current { gpui::FontWeight::SEMIBOLD } else { gpui::FontWeight::MEDIUM })
                                .child(title_of(&c.transcript)),
                        )
                        .when(!meta.is_empty(), |d| d.child(div().truncate().text_size(px(10.5)).text_color(soft).child(meta))),
                )
                .when(current, |d| d.child(icon("check", 14., theme.ink)))
            });
            let mut rows: Vec<_> = rows.collect();
            let new_row = rows.pop();
            raised(div().id("chat-switcher").absolute().top(px(46. - 6. * (1. - shown))).left_0().right_0().py(px(7.)).flex().flex_col().rounded(r(14.)), theme)
                .opacity(shown)
                .shadow(vec![shadow(Hsla { a: 0.12, ..theme.ink }, 8., 28.)])
                .occlude()
                .child(
                    div()
                        .px(px(14.))
                        .pt(px(6.))
                        .pb(px(7.))
                        .text_size(px(9.5))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(soft)
                        .child("RECENT CHATS"),
                )
                .when(rows.is_empty(), |d| {
                    d.child(div().px(px(14.)).py(px(7.)).text_size(px(12.5)).text_color(theme.ink_muted).child("No other chats yet"))
                })
                .child(div().px(px(6.)).flex().flex_col().children(rows))
                .child(div().my(px(6.)).h(px(1.)).bg(theme.divider))
                .child(div().px(px(6.)).children(new_row))
        });

        let step = |name: &'static str, label: String, detail: String| {
            div()
                .flex()
                .items_center()
                .gap(px(7.))
                .text_size(px(11.5))
                .child(icon(name, 12., soft))
                .child(div().flex_none().font_weight(gpui::FontWeight::MEDIUM).text_color(mid).child(label))
                .when(!detail.is_empty(), |d| d.child(div().min_w_0().truncate().text_color(soft).child(detail)))
        };
        let transcript = div()
            .id("agent-transcript")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&p.scroll)
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(Self::close_switcher))
            .pt(px(16.))
            .pb(px(12.))
            .flex()
            .flex_col()
            .gap(px(14.))
            .text_size(px(12.5))
            .line_height(gpui::relative(1.5))
            .children(p.chat.transcript.iter().enumerate().filter_map(|(i, e)| {
                let row = div().id(("agent-entry", i)).flex_none();
                Some(match e {
                    Entry::User(t) => row.flex().justify_end().child(
                        div()
                            .debug_selector(|| "chat-user".into())
                            .max_w(gpui::relative(0.8))
                            .px(px(13.))
                            .py(px(10.))
                            .rounded_tl(r(14.))
                            .rounded_tr(r(14.))
                            .rounded_bl(r(14.))
                            .rounded_br(r(4.))
                            .bg(milk(0.56))
                            .text_color(theme.ink)
                            .child(SharedString::from(t.clone())),
                    ),
                    Entry::Assistant(t) => row.debug_selector(|| "chat-reply".into()).px(px(4.)).text_color(theme.ink).child(markdown::render(&markdown::parse(t), theme)),
                    // Claude.ai and ChatGPT show reasoning as a quiet, indented aside, not as the answer.
                    Entry::Thinking(t) => row
                        .px(px(4.))
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(step("sparkles", "Thinking".into(), String::new()))
                        .child(
                            div()
                                .ml(px(5.))
                                .pl(px(12.))
                                .border_l_1()
                                .border_color(fade(theme.ink, 0.15))
                                .text_size(px(11.5))
                                .text_color(soft)
                                // ponytail: clamped preview, no expand toggle; add one if long reasoning must be readable here.
                                .line_clamp(4)
                                .child(SharedString::from(t.clone())),
                        ),
                    Entry::ToolUse { name, summary } => row.px(px(4.)).child(step("terminal", tool_label(name), summary.clone())),
                    Entry::Notice(t) => row.px(px(4.)).text_color(theme.accent).child(SharedString::from(t.clone())),
                    Entry::Done => return None,
                })
            }))
            .when(p.busy, |d| d.child(thinking(p.quip, theme)));

        let note = |text: &'static str| div().text_size(px(12.5)).text_color(theme.ink).child(text);
        let foot = div()
            .flex_none()
            .pt(px(9.))
            .border_t_1()
            .border_color(theme.divider)
            .flex()
            .flex_col()
            .gap(px(9.))
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(Self::close_switcher));
        let foot = if !self.settings.claude.enabled {
            foot.child(note("Claude is off")).child(btn("agent-open-settings", "Open Settings", cx).on_click(cx.listener(|this, _, _, cx| {
                this.open_settings_at(Some(Tab::Claude), None, cx)
            })))
        } else if p.not_found {
            foot.child(note("Install Claude Code"))
                .child(div().text_size(px(11.5)).font_family("Menlo").text_color(theme.ink_muted).child(INSTALL))
                .child(note("or choose its path in Settings → Claude"))
                .child(btn("agent-open-settings", "Choose path in Settings", cx).on_click(cx.listener(|this, _, _, cx| {
                    this.open_settings_at(Some(Tab::Claude), None, cx)
                })))
        } else {
            let active = self.active_tab();
            let chips = self.chat_context().into_iter().filter_map(|id| {
                let tab = self.session.tab(id)?;
                let fav = tab
                    .favicon
                    .as_ref()
                    .and_then(|f| self.favicons.get(f).cloned())
                    .map(|image| gpui::img(image).size(px(11.)).rounded(r(3.)).into_any_element())
                    .unwrap_or_else(|| icon("globe", 11., theme.ink_muted).into_any_element());
                let host = host_of(&tab.url);
                Some(
                    div()
                        .id(("chat-context", id.0))
                        .flex_none()
                        .max_w(px(170.))
                        .h(px(21.))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .rounded(r(7.))
                        .bg(milk(0.54))
                        .child(fav)
                        .child(cut_left(div().min_w_0().text_size(px(11.)).font_weight(gpui::FontWeight::MEDIUM).text_color(mid)).child(
                            if host.is_empty() { SharedString::from(tab_title(tab).to_string()) } else { host.into() },
                        ))
                        .child({
                            let key = ("chat-context-x", id.0);
                            let (h, _) = self.touch(key, true);
                            self.wire(
                            div()
                                .id(key)
                                .flex_none()
                                .rounded(r(4.))
                                .bg(fade(theme.hover, h))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let p = &mut this.agent.panel;
                                    p.context.retain(|t| *t != id);
                                    if Some(id) == active {
                                        p.hide_active = true;
                                    }
                                    cx.notify();
                                }))
                                .child(icon("x", 10., soft)),
                            key,
                            true,
                            cx,
                            )
                        }),
                )
            }).collect::<Vec<_>>();
            let add_key = ("chat-add-context", 0);
            let (add_h, _) = self.touch(add_key, true);
            let add = div()
                .id(add_key)
                .flex_none()
                .h(px(21.))
                .px(px(8.))
                .flex()
                .items_center()
                .gap(px(4.))
                .rounded(r(7.))
                .bg(mix(theme.glass, theme.hover, add_h))
                .text_size(px(11.))
                .text_color(theme.ink_muted)
                .on_click(cx.listener(|this, e: &gpui::ClickEvent, window, cx| {
                    this.open_menu(crate::browser::MenuKind::ChatContext, e.position(), window, cx)
                }))
                .child(icon("plus", 10., theme.ink_muted))
                .child("Add context");
            let add = self.wire(add, add_key, true, cx);
            let ready = !p.field.text.trim().is_empty() && !p.busy;
            foot.when(p.not_logged_in, |d| d.child(note("Run `claude` once in Terminal to log in")))
                .child(div().flex().flex_wrap().gap(px(6.)).children(chips).child(add))
                .child(
                    div()
                        .min_h(px(38.))
                        .py(px(9.))
                        .px(px(11.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .rounded(r(11.))
                        .border_1()
                        .border_color(if ascii() { theme.accent } else { Hsla { a: 0.77, ..gpui::white() } })
                        .bg(milk(0.68))
                        .text_size(px(12.5))
                        .child(
                            div()
                                .id("chat-field")
                                .debug_selector(|| "chat-field".into())
                                .track_focus(&focus)
                                .on_key_down(cx.listener(Self::on_panel_key))
                                .flex_1()
                                .min_w_0()
                                .max_h(px(FIELD_MAX_H))
                                .flex()
                                .overflow_y_scroll()
                                .track_scroll(&p.field_scroll)
                                .child(p.field.render_wrapped(p.field_focused(window), "Ask baa…", theme.ink, soft, Hsla { a: 0.25, ..theme.accent })),
                        )
                        .child(if p.busy {
                            let stop_key = ("agent-stop", 0_u64);
                            let (h, pr) = self.touch(stop_key, true);
                            let el = div()
                                .id(stop_key)
                                .flex_none()
                                .size(px(22.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(r(6.))
                                .bg(mix(theme.ink, theme.ink_muted, 0.3 * h + 0.2 * pr))
                                .on_click(cx.listener(|this, _, _, cx| this.stop_agent(cx)))
                                .child(icon("square", 10., theme.glass_strong));
                            self.tip(self.wire(el, stop_key, true, cx), "Stop", None)
                        } else {
                            self.tip(self.pressable(("agent-send", 0), Look::Icon("arrow-up"), ready, theme, cx), "Send", None)
                                .on_click(cx.listener(|this, _, _, cx| this.send_agent_message(cx)))
                        }),
                )
        };

        let panel = div()
            .id("agent-panel")
            .debug_selector(|| "agent-panel-body".into())
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .track_focus(&view)
            .on_key_down(cx.listener(Self::on_view_key))
            // A press anywhere in the panel leaves the keyboard with the field, as in a chat app.
            .capture_any_mouse_down(cx.listener(|this, _, window, cx| {
                if let Some(f) = this.agent.panel.focus.clone().filter(|_| this.chat_field_shown()) {
                    window.focus(&f, cx);
                    window.prevent_default();
                }
            }))
            .child(header)
            .child(transcript)
            .child(foot)
            .children(switcher);
        Some(input::wire(panel, &focus, true, window, cx, |b| Some(&mut b.agent.panel.field), Self::on_panel_key).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assistant_text_and_tool_use_strip_the_prefix() {
        let line = r#"{"type":"assistant","message":{"content":[{"type":"text","text":" Hi "},{"type":"tool_use","name":"mcp__baa__list_tabs","input":{"space":"Work"}}]}}"#;
        assert_eq!(
            parse_line(line),
            [Entry::Assistant("Hi".into()), Entry::ToolUse { name: "list_tabs".into(), summary: "space=Work".into() }]
        );
    }

    #[test]
    fn result_errors_become_notices_and_end_the_turn() {
        let line = r#"{"type":"result","is_error":true,"result":"Invalid API key · Please run /login"}"#;
        let e = parse_line(line);
        assert_eq!(e.len(), 2);
        assert!(matches!(&e[0], Entry::Notice(t) if needs_login(t)));
        assert_eq!(e[1], Entry::Done);
        assert_eq!(parse_line(r#"{"type":"result","is_error":false,"result":"ok"}"#), [Entry::Done]);
        assert!(!needs_login("rate limited"));
    }

    #[test]
    fn thinking_is_its_own_entry_and_tools_read_as_words() {
        let line = r#"{"type":"assistant","message":{"content":[{"type":"thinking","thinking":" plan "},{"type":"thinking","thinking":""}]}}"#;
        assert_eq!(parse_line(line), vec![Entry::Thinking("plan".into())]);
        assert_eq!(tool_label("read_page"), "Read page");
        assert_eq!(tool_label(""), "");
    }

    #[test]
    fn chats_round_trip_and_incognito_ones_never_reach_the_store() {
        let store = Store::open(":memory:").unwrap();
        let chat = |id, private| Chat {
            id,
            private,
            transcript: vec![Entry::User("hi".into()), Entry::Thinking("t".into()), Entry::Assistant("**yo**".into())],
            session: Some("s1".into()),
            at: 5,
            host: "a.example".into(),
        };
        persist_chat(&store, &chat(1, false));
        persist_chat(&store, &chat(2, true));
        persist_chat(&store, &Chat { id: 3, ..Chat::default() });
        let saved = store.chats(10).unwrap();
        assert_eq!(saved.iter().map(|r| r.id).collect::<Vec<_>>(), [1], "incognito and empty chats are not written");
        let back = restore(saved.into_iter().next().unwrap()).unwrap();
        assert_eq!((back.transcript, back.session, back.host), (chat(1, false).transcript, chat(1, false).session, chat(1, false).host));
        persist_chat(&store, &chat(1, true));
        assert!(store.chats(10).unwrap().is_empty(), "a saved chat that turns incognito is removed");
    }

    #[test]
    fn garbage_and_other_types_are_ignored() {
        assert!(parse_line("not json").is_empty());
        assert!(parse_line(r#"{"type":"system","subtype":"init"}"#).is_empty());
    }

    #[test]
    fn the_child_may_start_with_baas_tools_only() {
        let init = |tools: Value, servers: Value| init_problem(&json!({"type": "system", "subtype": "init", "session_id": "s", "tools": tools, "mcp_servers": servers}).to_string());
        let baa = json!([{"name": "baa", "status": "connected"}]);
        assert_eq!(init(json!(["mcp__baa__read_page", "mcp__baa__click"]), baa.clone()), None);
        assert_eq!(init(json!([]), json!([])), None);
        assert_eq!(init_problem(r#"{"type":"system","subtype":"init"}"#), None);
        for (tools, servers) in [
            (json!(["mcp__baa__read_page", "Bash"]), baa.clone()),
            (json!(["mcp__baa_evil__x"]), baa.clone()),
            (json!(["mcp__github__create_issue"]), json!([{"name": "baa"}, {"name": "github"}])),
            (json!([]), json!([{"name": "github", "status": "failed"}])),
            (json!([7]), baa.clone()),
            (json!([]), json!([{"status": "connected"}])),
        ] {
            let why = init(tools.clone(), servers.clone()).unwrap_or_else(|| panic!("{tools} {servers}"));
            assert!(why.starts_with("Stopped claude"), "{why}");
        }
        assert!(init(json!(["Bash", "Read"]), baa).unwrap().contains("Bash, Read"), "the notice names them");
        assert_eq!(init_problem(&json!({"type": "assistant", "tools": ["Bash"]}).to_string()), None);
    }

    #[test]
    fn argv_keeps_variadic_flags_apart_and_has_no_positional_prompt() {
        let a = argv(Path::new("/Applications/baa.app/Contents/MacOS/baa"), "n0nce", Some("5f1c-aa"), false);
        assert_eq!(a[a.len() - 2..], ["--resume", "5f1c-aa"]);
        assert!(!a.iter().any(|x| x == "--permission-mode"), "Claude Code's default mode unless asked");
        let at = |f: &str| a.iter().position(|x| x == f).unwrap_or_else(|| panic!("{f} missing"));
        assert_eq!(a[at("--tools") + 1], "");
        assert_eq!(a[at("--setting-sources") + 1], "", "no user, project or local settings");
        assert_eq!(a[at("--permission-prompt-tool") + 1], "mcp__baa__approve");
        at("--strict-mcp-config");
        // Every arg is a flag or follows one, so nothing positional can be swallowed by a variadic.
        for (i, x) in a.iter().enumerate() {
            assert!(x.starts_with('-') || a[i - 1].starts_with("--"), "positional {x:?}");
        }
        let cfg: Value = serde_json::from_str(&a[at("--mcp-config") + 1]).unwrap();
        assert_eq!(cfg["mcpServers"]["baa"]["args"][0], "mcp");
        assert_eq!(cfg["mcpServers"]["baa"]["env"]["BAA_AGENT_NONCE"], "n0nce", "only the MCP server gets the nonce");
    }

    #[test]
    fn auto_mode_pre_allows_only_reading() {
        let a = argv(Path::new("/x/baa"), "n0nce", None, true);
        let at = |f: &str| a.iter().position(|x| x == f).unwrap_or_else(|| panic!("{f} missing"));
        assert_eq!(a[at("--permission-mode") + 1], "auto");
        let allowed: Vec<&str> = a[at("--allowedTools") + 1].split(',').collect();
        assert!(allowed.contains(&"mcp__baa__read_page") && allowed.contains(&"mcp__baa__list_tabs"));
        for act in ["*", "open_tab", "navigate", "click", "type", "evaluate", "approve"] {
            assert!(!allowed.contains(&format!("mcp__baa__{act}").as_str()), "{act} goes to the classifier");
        }
        assert_eq!(a[at("--permission-prompt-tool") + 1], "mcp__baa__approve", "a paused auto mode asks baa");
        for (i, x) in a.iter().enumerate() {
            assert!(x.starts_with('-') || a[i - 1].starts_with("--"), "positional {x:?}");
        }
    }

    #[test]
    fn only_plain_session_ids_become_arguments() {
        assert_eq!(session_of(r#"{"type":"system","session_id":"9a1e-77b0"}"#).as_deref(), Some("9a1e-77b0"));
        for bad in ["--mcp-config", "a b", "../x", ""] {
            assert_eq!(session_of(&json!({"session_id": bad}).to_string()), None, "{bad:?}");
        }
        assert_eq!(session_of("not json"), None);
    }

    #[test]
    fn switcher_rows_read_like_the_mock() {
        let t = vec![Entry::Assistant("x".into()), Entry::User("Lofoten trip plan\nmore".into())];
        assert_eq!(title_of(&t), "Lofoten trip plan");
        assert_eq!(title_of(&[]), "New chat");
        let now = 100 * 86_400;
        assert_eq!(meta(now, now - 2 * 3600, "dailyread.news"), "2h ago · dailyread.news");
        assert_eq!(meta(now, now - 86_400, ""), "Yesterday");
        assert_eq!(meta(now, 0, "a.com"), "a.com");
    }

    #[test]
    fn user_line_is_one_json_line() {
        let l = user_line("a\nb");
        assert_eq!(l.matches('\n').count(), 1);
        assert_eq!(serde_json::from_str::<Value>(&l).unwrap()["message"]["content"][0]["text"], "a\nb");
    }
}
