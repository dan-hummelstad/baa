use std::{
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    process::{Command, Stdio},
    time::SystemTime,
};

use baa_model::{data_dir, hidden};
use baa_web::WebHost;
use futures::{channel::mpsc, StreamExt};
use gpui::{prelude::*, Context};
use serde_json::{json, Value};

use crate::{
    browser::{host_of, Browser},
    input::TextField,
};

use super::{
    view::{at_bottom, quip},
    *,
};

enum Msg {
    Line(String),
    Stderr(String),
    Closed,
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
                "text" => Some(b["text"].as_str()?.trim()).filter(|t| !t.is_empty()).map(|t| Entry::Assistant(t.into())),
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

fn user_line(text: &str) -> String {
    json!({"type": "user", "message": {"role": "user", "content": [{"type": "text", "text": text}]}}).to_string() + "\n"
}

/// Off the main thread: a login shell is slow. The absolute, existing path `command -v claude`
/// prints; on Windows, where there is no login shell to ask, the first one on PATH.
fn resolve_claude(configured: Option<String>, found: Option<String>) -> Option<String> {
    let exists = |p: &String| Path::new(p).is_absolute() && Path::new(p).exists();
    if let Some(p) = configured.filter(|p| !p.is_empty()) {
        return Some(p);
    }
    if let Some(p) = found.filter(exists) {
        return Some(p);
    }
    if cfg!(windows) {
        // The installer's own folder last: a baa started before it still has the old PATH.
        let installed = std::env::home_dir().map(|h| h.join(r".local\bin"));
        let dirs = std::env::split_paths(&std::env::var_os("PATH")?).chain(installed).collect::<Vec<_>>();
        // npm leaves a shell script called just "claude" too, which Windows cannot run.
        return dirs.iter().flat_map(|d| ["claude.exe", "claude.cmd"].map(|name| d.join(name).display().to_string())).find(exists);
    }
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
    let out = Command::new(shell).args(["-lc", "command -v claude"]).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    String::from_utf8_lossy(&out.stdout).lines().map(|l| l.trim().to_string()).find(exists)
}

impl<H: WebHost> Browser<H> {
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

    pub(super) fn send_agent_message(&mut self, cx: &mut Context<Self>) {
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
        let dir = data_dir().join("agent");
        std::fs::create_dir_all(&dir)?;
        // The hello of the `baa mcp` this child starts: lets it in without the connect sheet, once.
        let auto = self.settings.claude.auto_mode;
        let mut nonce = crate::agent::issue_nonce(auto, cx.background_executor().now());
        let mut child = hidden(claude)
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
                let follow = at_bottom(&p.scroll);
                if let Some(id) = session_of(&line) {
                    p.chat.session = Some(id);
                }
                for e in parse_line(&line) {
                    match e {
                        Entry::Done => p.busy = false,
                        Entry::Notice(t) if needs_login(&t) => p.not_logged_in = true,
                        e => p.chat.transcript.push(e),
                    }
                }
                // Read back up, the user stays there; the jump to latest takes them down.
                if follow {
                    p.scroll.scroll_to_bottom();
                }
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
            Msg::Closed => self.kill_agent_child(),
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{super::view::tool_label, *};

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
    fn user_line_is_one_json_line() {
        let l = user_line("a\nb");
        assert_eq!(l.matches('\n').count(), 1);
        assert_eq!(serde_json::from_str::<Value>(&l).unwrap()["message"]["content"][0]["text"], "a\nb");
    }
}
