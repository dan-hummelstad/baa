//! Claude's tool server (PLAN-m4-features D4) on the mock host: scope, approvals, secret fields.

use std::sync::mpsc::Receiver;

use baa_model::{Store, TabId};
use baa_web::WebHost as _;
use gpui::{Entity, TestAppContext, VisualTestContext};
use serde_json::{json, Value};

use crate::{agent::Answer, mock::MockHost, prompts::ACTIVATION_DELAY, Browser};

fn browser(cx: &mut TestAppContext) -> (Entity<Browser<MockHost>>, &mut VisualTestContext) {
    cx.update(crate::init);
    cx.add_window_view(|window, cx| Browser::new(MockHost::new(cx), Store::open(":memory:").unwrap(), window, cx))
}

/// Turns Claude on for the active Space and opens `url` there.
fn enabled_with(b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext, url: &str) -> TabId {
    b.update_in(cx, |b, window, cx| {
        b.set_claude_enabled(true, cx);
        b.open_url(url, window, cx);
        b.active_tab().unwrap()
    })
}

fn call(b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext, tool: &str, args: Value) -> Receiver<String> {
    let (tx, rx) = std::sync::mpsc::channel();
    let msg = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": tool, "arguments": args}});
    b.update_in(cx, |b, window, cx| b.agent_message(1, &msg.to_string(), tx, window, cx));
    cx.run_until_parked();
    rx
}

/// The tool's answer: (refused, text).
fn answer(rx: &Receiver<String>) -> Option<(bool, String)> {
    let v: Value = serde_json::from_str(&rx.try_recv().ok()?).unwrap();
    let r = &v["result"];
    Some((r["isError"].as_bool().unwrap_or(false), r["content"][0]["text"].as_str().unwrap_or_default().to_string()))
}

fn decide(b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext, a: Answer) {
    cx.executor().advance_clock(ACTIVATION_DELAY);
    b.update_in(cx, |b, window, cx| b.answer_agent_ask(a, window, cx));
    cx.run_until_parked();
}

fn cdp(b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext, tab: TabId) -> Vec<String> {
    b.read_with(cx, |b, cx| b.pages[&tab].0.read(cx).cdp.borrow().clone())
}

fn asks(b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext) -> usize {
    b.read_with(cx, |b, _| b.agent.asks.len())
}

fn answer_checks(b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext, tab: TabId, v: Value) -> Vec<String> {
    let pending = b.read_with(cx, |b, cx| std::mem::take(&mut *b.pages[&tab].0.read(cx).evals.borrow_mut()));
    let mut scripts = Vec::new();
    for (script, done) in pending {
        scripts.push(script);
        let v = v.clone();
        cx.update(|_, cx| done(Ok(v), cx));
    }
    cx.run_until_parked();
    scripts
}

fn pass_checks(b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext, tab: TabId) {
    answer_checks(b, cx, tab, json!({"secret": false, "frame": false}));
}

#[gpui::test]
fn claude_sees_only_web_pages_of_ticked_spaces(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let web = enabled_with(&b, cx, "https://github.com/");
    let (chrome, hidden, private, private_space) = b.update_in(cx, |b, window, cx| {
        let here = b.session.active_space().unwrap();
        let chrome = b.session.open_tab(here, "chrome://flags", baa_model::now());
        let other = b.session.add_space("Work", "🌿", None);
        let hidden = b.session.open_tab(other, "https://secret.example/", baa_model::now());
        let profile = b.host.ephemeral_profile();
        let private_space = b.session.add_ephemeral_space("Incognito", profile);
        let private = b.session.open_tab(private_space, "https://private.example/", baa_model::now());
        // Even ticked, an ephemeral Space stays out.
        b.settings.claude.allowed_spaces.push(private_space);
        b.session.set_active_space(here);
        b.activate_tab(web, window, cx);
        (chrome, hidden, private, private_space)
    });

    let (refused, text) = answer(&call(&b, cx, "list_tabs", json!({}))).unwrap();
    assert!(!refused);
    let tabs: Vec<Value> = serde_json::from_str(&text).unwrap();
    let ids: Vec<u64> = tabs.iter().map(|t| t["id"].as_u64().unwrap()).collect();
    assert_eq!(ids, [web.0], "chrome://, another Space's and incognito tabs are not listed");

    let (_, text) = answer(&call(&b, cx, "list_spaces", json!({}))).unwrap();
    assert!(!text.contains(&format!("\"id\": {}", private_space.0)) && !text.contains("Incognito"));

    for (tab, why) in [(chrome, "http"), (hidden, "No such tab"), (private, "No such tab")] {
        let (refused, text) = answer(&call(&b, cx, "read_page", json!({"tab": tab.0}))).unwrap();
        assert!(refused && text.contains(why), "{tab:?}: {text}");
        let (refused, _) = answer(&call(&b, cx, "click", json!({"tab": tab.0, "x": 1, "y": 1}))).unwrap();
        assert!(refused);
    }
    assert_eq!(asks(&b, cx), 0, "nothing out of scope reaches the user as a sheet");

    for url in ["baa://settings", "file:///etc/passwd", "chrome-extension://x/a.html", "devtools://devtools/x", "javascript:alert(1)"] {
        let (refused, _) = answer(&call(&b, cx, "open_tab", json!({"url": url}))).unwrap();
        assert!(refused, "{url}");
        let (refused, _) = answer(&call(&b, cx, "navigate", json!({"tab": web.0, "url": url}))).unwrap();
        assert!(refused, "{url}");
    }
    assert_eq!(asks(&b, cx), 0);
}

#[gpui::test]
fn acting_asks_per_origin_once_session_and_deny(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let gh = enabled_with(&b, cx, "https://github.com/");

    // Reading needs no sheet.
    let rx = call(&b, cx, "read_page", json!({}));
    assert_eq!(asks(&b, cx), 0);
    drop(rx);

    let rx = call(&b, cx, "click", json!({"x": 1, "y": 2}));
    assert_eq!(asks(&b, cx), 1);
    assert!(answer(&rx).is_none() && cdp(&b, cx, gh).is_empty(), "nothing happens before the user answers");
    // Too soon: a click aimed at what was there before.
    b.update_in(cx, |b, window, cx| b.answer_agent_ask(Answer::Once, window, cx));
    assert_eq!(asks(&b, cx), 1);
    decide(&b, cx, Answer::Once);
    pass_checks(&b, cx, gh);
    assert!(!answer(&rx).unwrap().0);
    assert_eq!(cdp(&b, cx, gh), ["click 1 2"]);
    assert!(b.read_with(cx, |b, _| b.agent.driven.contains(&gh)));

    // Once was once.
    let rx = call(&b, cx, "press_key", json!({"key": "Enter"}));
    assert_eq!(asks(&b, cx), 1);
    decide(&b, cx, Answer::Session);
    pass_checks(&b, cx, gh);
    assert!(!answer(&rx).unwrap().0);
    let rx = call(&b, cx, "press_key", json!({"key": "Tab"}));
    assert_eq!(asks(&b, cx), 0, "for this session: no second sheet");
    pass_checks(&b, cx, gh);
    assert!(!answer(&rx).unwrap().0);
    assert_eq!(cdp(&b, cx, gh), ["click 1 2", "press_key Enter", "press_key Tab"]);

    // Deny is remembered for the origin, so a page cannot nag until the user gives in.
    let other = b.update_in(cx, |b, window, cx| {
        b.open_url("https://example.com/", window, cx);
        b.active_tab().unwrap()
    });
    let rx = call(&b, cx, "click", json!({"tab": other.0, "x": 5, "y": 5}));
    decide(&b, cx, Answer::Deny);
    assert!(answer(&rx).unwrap().0);
    let rx = call(&b, cx, "click", json!({"tab": other.0, "x": 5, "y": 5}));
    assert_eq!(asks(&b, cx), 0);
    assert!(answer(&rx).unwrap().0);
    assert!(cdp(&b, cx, other).is_empty());

    // Turning Claude off forgets every approval; a pending sheet goes with it.
    let pending = call(&b, cx, "rename_tab", json!({"tab": other.0, "title": "x"}));
    let _ = pending;
    b.update_in(cx, |b, _, cx| {
        b.set_claude_enabled(false, cx);
        assert!(b.agent.asks.is_empty() && b.agent.driven.is_empty());
        b.set_claude_enabled(true, cx);
    });
    let rx = call(&b, cx, "press_key", json!({"tab": gh.0, "key": "a"}));
    assert_eq!(asks(&b, cx), 1, "github.com asks again after off and on");
    assert!(answer(&rx).is_none());
}

#[gpui::test]
fn nothing_answers_while_claude_is_off(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    b.update_in(cx, |b, window, cx| b.open_url("https://github.com/", window, cx));
    let rx = call(&b, cx, "list_tabs", json!({}));
    assert!(rx.try_recv().is_err());
}

#[gpui::test]
fn type_refuses_secret_fields(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let tab = enabled_with(&b, cx, "https://bank.example/login");
    let answer_eval = |b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext, v: Value| {
        let (script, done) = b.read_with(cx, |b, cx| b.pages[&tab].0.read(cx).evals.borrow_mut().pop().unwrap());
        assert!(script.contains("password") && script.contains("one-time-code"));
        cx.update(|_, cx| done(Ok(v), cx));
        cx.run_until_parked();
    };

    let rx = call(&b, cx, "type", json!({"text": "hunter2"}));
    decide(&b, cx, Answer::Session);
    answer_eval(&b, cx, json!({"secret": true}));
    let (refused, text) = answer(&rx).unwrap();
    assert!(refused && text.contains("password"), "{text}");
    assert!(cdp(&b, cx, tab).is_empty(), "nothing was typed");

    // A check that did not come back clean refuses too.
    let rx = call(&b, cx, "type", json!({"text": "x"}));
    answer_eval(&b, cx, Value::Null);
    assert!(answer(&rx).unwrap().0);

    let rx = call(&b, cx, "type", json!({"text": "hello", "selector": "#q"}));
    answer_eval(&b, cx, json!({"secret": false}));
    assert!(!answer(&rx).unwrap().0);
    assert_eq!(cdp(&b, cx, tab), ["insert_text hello"]);
}

fn moved(b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext, tab: TabId, url: &str) {
    b.read_with(cx, |b, cx| *b.pages[&tab].0.read(cx).url.borrow_mut() = url.into());
}

#[gpui::test]
fn press_key_refuses_secret_fields_and_a_page_that_moved_on(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let tab = enabled_with(&b, cx, "https://bank.example/login");
    let rx = call(&b, cx, "press_key", json!({"key": "a"}));
    decide(&b, cx, Answer::Session);
    let scripts = answer_checks(&b, cx, tab, json!({"secret": true}));
    assert!(scripts.len() == 1 && scripts[0].contains("one-time-code") && scripts[0].contains("activeElement"));
    let (refused, text) = answer(&rx).unwrap();
    assert!(refused && text.contains("password"), "{text}");

    let rx = call(&b, cx, "press_key", json!({"key": "Enter"}));
    answer_checks(&b, cx, tab, Value::Null);
    assert!(answer(&rx).unwrap().0);
    assert!(cdp(&b, cx, tab).is_empty(), "no key was pressed");

    let rx = call(&b, cx, "press_key", json!({"key": "Enter"}));
    pass_checks(&b, cx, tab);
    assert!(!answer(&rx).unwrap().0);
    assert_eq!(cdp(&b, cx, tab), ["press_key Enter"]);

    // The check ran on bank.example; the key would land on another site.
    let rx = call(&b, cx, "press_key", json!({"key": "Enter"}));
    moved(&b, cx, tab, "https://evil.example/");
    pass_checks(&b, cx, tab);
    let (refused, text) = answer(&rx).unwrap();
    assert!(refused && text.contains("changed"), "{text}");
    assert_eq!(cdp(&b, cx, tab), ["press_key Enter"]);
}

#[gpui::test]
fn a_click_by_position_refuses_frames_and_a_page_that_moved_on(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let tab = enabled_with(&b, cx, "https://shop.example/");
    let rx = call(&b, cx, "click", json!({"x": 10, "y": 20}));
    decide(&b, cx, Answer::Session);
    let scripts = answer_checks(&b, cx, tab, json!({"frame": true}));
    assert!(scripts.len() == 1 && scripts[0].contains("elementFromPoint") && scripts[0].ends_with("(10, 20)"), "{scripts:?}");
    let (refused, text) = answer(&rx).unwrap();
    assert!(refused && text.contains("frames"), "{text}");

    let rx = call(&b, cx, "click", json!({"x": 10, "y": 20}));
    answer_checks(&b, cx, tab, json!({"frame": "no"}));
    assert!(answer(&rx).unwrap().0, "only a clear answer clicks");
    assert!(cdp(&b, cx, tab).is_empty());

    let rx = call(&b, cx, "click", json!({"x": 10, "y": 20}));
    pass_checks(&b, cx, tab);
    assert!(!answer(&rx).unwrap().0);
    assert_eq!(cdp(&b, cx, tab), ["click 10 20"]);

    let rx = call(&b, cx, "click", json!({"x": 10, "y": 20}));
    moved(&b, cx, tab, "https://evil.example/");
    pass_checks(&b, cx, tab);
    assert!(answer(&rx).unwrap().0);
    assert_eq!(cdp(&b, cx, tab), ["click 10 20"]);
}

#[gpui::test]
fn a_click_by_selector_refuses_frames(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let tab = enabled_with(&b, cx, "https://shop.example/");
    let rx = call(&b, cx, "click", json!({"selector": "#pay"}));
    decide(&b, cx, Answer::Session);
    let scripts = answer_checks(&b, cx, tab, json!({"frame": true}));
    assert!(scripts.len() == 1 && scripts[0].contains("'IFRAME', 'FRAME', 'EMBED', 'OBJECT'"), "{scripts:?}");
    let (refused, text) = answer(&rx).unwrap();
    assert!(refused && text.contains("frames"), "{text}");
    assert!(cdp(&b, cx, tab).is_empty());

    let rx = call(&b, cx, "click", json!({"selector": "#buy"}));
    answer_checks(&b, cx, tab, json!({"x": 5, "y": 6}));
    assert!(!answer(&rx).unwrap().0);
    assert_eq!(cdp(&b, cx, tab), ["click 5 6"]);
}

#[gpui::test]
fn navigating_to_a_new_origin_needs_its_own_approval(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let tab = enabled_with(&b, cx, "https://github.com/");
    let rx = call(&b, cx, "press_key", json!({"key": "a"}));
    decide(&b, cx, Answer::Session);
    pass_checks(&b, cx, tab);
    answer(&rx).unwrap();

    let loads = |b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext| b.read_with(cx, |b, cx| b.pages[&tab].0.read(cx).loads.borrow().clone());
    let rx = call(&b, cx, "navigate", json!({"url": "https://evil.example/"}));
    assert_eq!(asks(&b, cx), 1, "github.com's grant does not cover evil.example");
    assert!(loads(&b, cx).is_empty(), "an agent-supplied URL loads only after the sheet");
    decide(&b, cx, Answer::Once);
    assert!(!answer(&rx).unwrap().0);
    assert_eq!(loads(&b, cx), ["https://evil.example/"]);

    // The tab is on evil.example now: the next act asks again.
    let rx = call(&b, cx, "click", json!({"x": 1, "y": 1}));
    assert_eq!(asks(&b, cx), 1);
    assert!(answer(&rx).is_none() && cdp(&b, cx, tab) == ["press_key a"]);

    // open_tab, the same: nothing opens before the sheet.
    let before = b.read_with(cx, |b, _| b.host.created.borrow().len());
    let _rx = call(&b, cx, "open_tab", json!({"url": "https://another.example/"}));
    assert_eq!(b.read_with(cx, |b, _| b.host.created.borrow().len()), before);
}

#[gpui::test]
fn evaluate_is_off_by_default_and_asks_every_call(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let tab = enabled_with(&b, cx, "https://github.com/");
    let (refused, text) = answer(&call(&b, cx, "evaluate", json!({"script": "1+1"}))).unwrap();
    assert!(refused && text.contains("off"), "{text}");
    assert_eq!(asks(&b, cx), 0);

    b.update(cx, |b, _| b.settings.claude.evaluate_allowed = true);
    let rx = call(&b, cx, "press_key", json!({"key": "a"}));
    decide(&b, cx, Answer::Session);
    pass_checks(&b, cx, tab);
    answer(&rx).unwrap();
    let evals = |cx: &mut VisualTestContext| b.read_with(cx, |b, cx| b.pages[&tab].0.read(cx).evals.borrow().len());
    let before = evals(cx);
    // Once is once.
    for _ in 0..2 {
        let _rx = call(&b, cx, "evaluate", json!({"script": "1+1"}));
        assert_eq!(asks(&b, cx), 1, "an act's session grant does not cover evaluate");
        decide(&b, cx, Answer::Once);
    }
    assert_eq!(evals(cx), before + 2);
    // For this session: evaluate on this site, until off or quit.
    let _rx = call(&b, cx, "evaluate", json!({"script": "1+1"}));
    decide(&b, cx, Answer::Session);
    let _rx = call(&b, cx, "evaluate", json!({"script": "2"}));
    assert_eq!(asks(&b, cx), 0, "allowed on this site");
    assert_eq!(evals(cx), before + 4);
    // Another site still asks.
    let other = b.update_in(cx, |b, window, cx| {
        b.open_url("https://example.com/", window, cx);
        b.active_tab().unwrap()
    });
    let _rx = call(&b, cx, "evaluate", json!({"tab": other.0, "script": "1"}));
    assert_eq!(asks(&b, cx), 1);
    decide(&b, cx, Answer::Deny);
    // Off and on forgets it.
    b.update(cx, |b, cx| {
        b.set_claude_enabled(false, cx);
        b.set_claude_enabled(true, cx);
        b.settings.claude.evaluate_allowed = true;
    });
    let _rx = call(&b, cx, "evaluate", json!({"tab": tab.0, "script": "1"}));
    assert_eq!(asks(&b, cx), 1);
}

#[gpui::test]
fn the_approve_tool_denies_and_unknown_tools_are_refused(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    enabled_with(&b, cx, "https://github.com/");
    let (_, text) = answer(&call(&b, cx, "approve", json!({"tool_name": "Bash", "input": {}}))).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap()["behavior"], "deny");
    let (refused, _) = answer(&call(&b, cx, "cookies", json!({}))).unwrap();
    assert!(refused);
}

#[gpui::test]
fn clear_today_keeps_driven_tabs(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let tab = enabled_with(&b, cx, "https://github.com/");
    b.update_in(cx, |b, window, cx| {
        b.agent.driven.insert(tab);
        b.open_url("https://example.com/", window, cx);
        b.clear_today(window, cx);
        assert!(b.session.tab(tab).is_some_and(|t| t.archived_at.is_none()));
    });
}

#[gpui::test]
fn chat_is_a_library_section_toggled_by_cmd_j(cx: &mut TestAppContext) {
    use crate::library::{Section, LIBRARY_WIDTH};
    let (b, cx) = browser(cx);
    let section = |b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext| b.read_with(cx, |b, _| b.library.as_ref().map(|l| l.section));
    // From a collapsed sidebar: it comes out docked, at the Library's width, on Chat, and the
    // collapsed setting is untouched, so closing goes back to it.
    cx.dispatch_action(crate::actions::ToggleSidebar);
    b.update_in(cx, |b, window, cx| b.toggle_agent_panel(window, cx));
    assert_eq!(section(&b, cx), Some(Section::Chat));
    b.read_with(cx, |b, _| assert!(!b.sidebar_open && b.docked() && b.sidebar_w.target() == LIBRARY_WIDTH));
    b.update_in(cx, |b, window, cx| b.toggle_agent_panel(window, cx));
    assert_eq!(section(&b, cx), None, "⌘J on Chat closes the Library");
    b.read_with(cx, |b, _| assert!(!b.sidebar_open && !b.docked() && b.sidebar_w.target() == 0.));
    // From another section, ⌘J switches to Chat rather than closing.
    b.update_in(cx, |b, window, cx| b.open_library(Section::Downloads, window, cx));
    b.update_in(cx, |b, window, cx| b.toggle_agent_panel(window, cx));
    assert_eq!(section(&b, cx), Some(Section::Chat));
    // ⌘⇧A closes it, and opens it again on the section it was last on.
    cx.dispatch_action(crate::actions::ToggleLibrary);
    assert_eq!(section(&b, cx), None);
    cx.dispatch_action(crate::actions::ToggleLibrary);
    assert_eq!(section(&b, cx), Some(Section::Chat));
    // The sidebar's Library button does the same.
    cx.dispatch_action(crate::actions::ToggleLibrary);
    b.update_in(cx, |b, window, cx| b.open_library_last(window, cx));
    assert_eq!(section(&b, cx), Some(Section::Chat));
}

// The handshake (pairing token, connect sheet, the panel's nonce).

const CLAUDE: &str = "/Users/me/.local/share/claude/versions/2.1.318";
const BAD: &str = "A process tried to connect to Claude with a bad token";
const INIT: &str = r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#;

const CHILD: i32 = 4242;

fn connect(b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext) -> u64 {
    connect_from(b, cx, vec![4243, CHILD, 300])
}

fn connect_from(b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext, ancestors: Vec<i32>) -> u64 {
    b.update(cx, |b, _| b.agent_connect(None, Some(CHILD), Some(CLAUDE.into()), ancestors))
}

fn issue_nonce(b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext) -> String {
    b.update(cx, |b, cx| {
        let nonce = crate::agent::issue_nonce(false, cx.background_executor().now());
        let secret = nonce.secret.clone();
        b.agent.nonce = Some(crate::agent::Nonce { child: Some(CHILD), ..nonce });
        secret
    })
}

fn send(b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext, conn: u64, line: &str) -> Receiver<String> {
    let (tx, rx) = std::sync::mpsc::channel();
    b.update_in(cx, |b, window, cx| b.agent_line(conn, line, tx, window, cx));
    cx.run_until_parked();
    rx
}

fn hello(key: &str, secret: &str) -> String {
    json!({"baa": "hello", key: secret}).to_string()
}

fn token(b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext) -> String {
    b.read_with(cx, |b, _| b.settings.claude.token.clone())
}

fn toast(b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext) -> Option<String> {
    b.read_with(cx, |b, _| b.toast.as_ref().map(|t| t.to_string()))
}

fn last_activity(b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext) -> (&'static str, String, bool) {
    b.read_with(cx, |b, _| b.agent.activity.last().map(|a| (a.tool, a.target.clone(), a.refused)).unwrap())
}

fn served(b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext, conn: u64) -> bool {
    b.read_with(cx, |b, _| matches!(b.agent.state.get(&conn), Some(crate::agent::Conn::Open)))
}

fn closed(b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext, conn: u64) -> bool {
    b.read_with(cx, |b, _| !b.agent.state.contains_key(&conn))
}

#[gpui::test]
fn a_paired_client_is_served_only_after_allow(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    enabled_with(&b, cx, "https://github.com/");
    let conn = connect(&b, cx);
    let t = token(&b, cx);
    let hello_rx = send(&b, cx, conn, &hello("token", &t));
    assert_eq!(asks(&b, cx), 1, "a right token raises the connect sheet");
    b.read_with(cx, |b, _| {
        let ask = b.agent.asks.front().unwrap();
        assert_eq!(ask.connect, Some((CLAUDE.to_string(), Some(4242))));
        assert!(ask.every_time, "no \"for this session\" for a connection");
    });
    // Not even initialize is answered while the sheet is up.
    let init_rx = send(&b, cx, conn, INIT);
    let tools_rx = send(&b, cx, conn, r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#);
    assert!(hello_rx.try_recv().is_err() && init_rx.try_recv().is_err() && tools_rx.try_recv().is_err());
    assert!(!b.read_with(cx, |b, _| b.agent.connected()), "no strip before Allow");

    // Within 500 ms of the sheet an answer is ignored.
    cx.executor().advance_clock(ACTIVATION_DELAY / 2);
    b.update_in(cx, |b, window, cx| b.answer_agent_ask(Answer::Once, window, cx));
    assert_eq!(asks(&b, cx), 1);
    assert!(!served(&b, cx, conn));

    decide(&b, cx, Answer::Once);
    assert!(served(&b, cx, conn));
    // What waited is answered in order, on the connection's writer.
    let first: Value = serde_json::from_str(&hello_rx.try_recv().unwrap()).unwrap();
    assert_eq!(first["id"], 0);
    assert_eq!(first["result"]["serverInfo"]["name"], "baa");
    let second: Value = serde_json::from_str(&hello_rx.try_recv().unwrap()).unwrap();
    assert_eq!(second["id"], 1);
    assert!(b.read_with(cx, |b, _| b.agent.connected() && b.agent.status.as_deref() == Some("connected (2.1.318)")));
    assert_eq!(last_activity(&b, cx), ("connect", "2.1.318".into(), false));
    assert!(toast(&b, cx).is_none());
}

#[gpui::test]
fn a_bad_hello_is_closed_with_a_toast_and_no_sheet(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    enabled_with(&b, cx, "https://github.com/");
    let t = token(&b, cx);
    let mut wrong = t.clone();
    wrong.replace_range(..1, if t.starts_with('0') { "1" } else { "0" });
    let firsts = [
        hello("token", &wrong),
        hello("token", ""),
        hello("token", &t[..32]),
        INIT.to_string(),
        json!({"baa": "hello"}).to_string(),
        json!({"baa": "hello", "token": t, "nonce": t}).to_string(),
    ];
    for first in firsts {
        b.update(cx, |b, _| b.toast = None);
        let conn = connect(&b, cx);
        let rx = send(&b, cx, conn, &first);
        assert_eq!(asks(&b, cx), 0, "{first}");
        assert!(closed(&b, cx, conn), "{first}");
        assert_eq!(toast(&b, cx).as_deref(), Some(BAD));
        let (tool, _, refused) = last_activity(&b, cx);
        assert!(tool == "connect" && refused);
        // Whatever it sends next goes nowhere.
        let after = send(&b, cx, conn, INIT);
        assert!(rx.try_recv().is_err() && after.try_recv().is_err(), "{first}");
    }
    assert!(!b.read_with(cx, |b, _| b.agent.connected()));
    let logged = b.read_with(cx, |b, _| b.agent.activity.iter().map(|a| a.target.clone()).collect::<Vec<_>>().join(" "));
    assert!(!logged.contains(&t[..16]) && !logged.contains(&wrong[..16]), "the activity log never holds a secret");
}

#[gpui::test]
fn deny_closes_the_connection(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    enabled_with(&b, cx, "https://github.com/");
    let conn = connect(&b, cx);
    let t = token(&b, cx);
    let rx = send(&b, cx, conn, &hello("token", &t));
    send(&b, cx, conn, INIT);
    decide(&b, cx, Answer::Deny);
    assert_eq!(asks(&b, cx), 0);
    assert!(closed(&b, cx, conn) && !b.read_with(cx, |b, _| b.agent.connected()));
    assert!(rx.try_recv().is_err(), "initialize was never answered");
    assert_eq!(last_activity(&b, cx), ("connect", "denied".into(), true));
    assert!(toast(&b, cx).is_none(), "the user said no; nothing to warn about");
    assert!(send(&b, cx, conn, INIT).try_recv().is_err());
}

#[gpui::test]
fn the_panel_nonce_skips_the_sheet_once(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    enabled_with(&b, cx, "https://github.com/");
    let nonce = issue_nonce(&b, cx);
    cx.executor().advance_clock(std::time::Duration::from_secs(30));

    let conn = connect(&b, cx);
    send(&b, cx, conn, &hello("nonce", &nonce));
    assert_eq!(asks(&b, cx), 0, "baa started this client itself");
    assert!(served(&b, cx, conn));
    assert!(send(&b, cx, conn, INIT).try_recv().is_ok(), "served at once");
    assert!(b.read_with(cx, |b, _| b.agent.nonce.is_none() && b.agent.status.as_deref() == Some("connected (claude)")));

    // Used up: the same nonce again is a bad hello.
    let again = connect(&b, cx);
    send(&b, cx, again, &hello("nonce", &nonce));
    assert_eq!(asks(&b, cx), 0);
    assert!(closed(&b, cx, again));
    assert_eq!(toast(&b, cx).as_deref(), Some(BAD));

    // The token is not a nonce, nor the other way round.
    let nonce = issue_nonce(&b, cx);
    let t = token(&b, cx);
    let swapped = connect(&b, cx);
    send(&b, cx, swapped, &hello("nonce", &t));
    assert!(closed(&b, cx, swapped));
    let swapped = connect(&b, cx);
    send(&b, cx, swapped, &hello("token", &nonce));
    assert!(closed(&b, cx, swapped));
    assert_eq!(asks(&b, cx), 0);

    // Stop forgets it.
    b.update(cx, |b, cx| b.stop_agent(cx));
    assert!(b.read_with(cx, |b, _| b.agent.nonce.is_none()));
}

#[gpui::test]
fn the_nonce_pairs_only_a_process_below_the_chats_child(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    enabled_with(&b, cx, "https://github.com/");
    let nonce = issue_nonce(&b, cx);
    for ancestors in [vec![], vec![9000], vec![9000, 9001, 1], vec![CHILD + 1]] {
        b.update(cx, |b, _| b.toast = None);
        let conn = connect_from(&b, cx, ancestors.clone());
        send(&b, cx, conn, &hello("nonce", &nonce));
        assert!(closed(&b, cx, conn), "{ancestors:?}");
        assert_eq!(toast(&b, cx).as_deref(), Some(BAD));
        assert_eq!(asks(&b, cx), 0);
    }
    assert!(b.read_with(cx, |b, _| b.agent.nonce.is_some()), "not used up: the real one still pairs");
    let conn = connect_from(&b, cx, vec![4244, 4243, CHILD, 300]);
    send(&b, cx, conn, &hello("nonce", &nonce));
    assert!(served(&b, cx, conn));

    let nonce = issue_nonce(&b, cx);
    b.update(cx, |b, _| b.agent.nonce.as_mut().unwrap().child = None);
    let conn = connect(&b, cx);
    send(&b, cx, conn, &hello("nonce", &nonce));
    assert!(closed(&b, cx, conn));
}

#[gpui::test]
fn an_expired_nonce_is_refused(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    enabled_with(&b, cx, "https://github.com/");
    let nonce = issue_nonce(&b, cx);
    cx.executor().advance_clock(crate::agent::NONCE_FOR);
    let conn = connect(&b, cx);
    send(&b, cx, conn, &hello("nonce", &nonce));
    assert_eq!(asks(&b, cx), 0);
    assert!(closed(&b, cx, conn) && b.read_with(cx, |b, _| b.agent.nonce.is_none()));
    assert_eq!(last_activity(&b, cx), ("connect", "expired nonce".into(), true));
    assert_eq!(toast(&b, cx).as_deref(), Some(BAD));
}

#[gpui::test]
fn turning_claude_on_makes_a_new_token_and_off_clears_it(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    assert!(token(&b, cx).is_empty());
    enabled_with(&b, cx, "https://github.com/");
    let first = token(&b, cx);
    assert!(first.len() == 64 && first.bytes().all(|c| c.is_ascii_hexdigit()), "{first}");
    b.update(cx, |b, cx| b.set_claude_enabled(true, cx));
    assert_eq!(token(&b, cx), first, "on while on keeps the token a pasted command holds");
    b.update(cx, |b, cx| b.set_claude_enabled(false, cx));
    assert!(token(&b, cx).is_empty());
    b.update(cx, |b, cx| b.set_claude_enabled(true, cx));
    let second = token(&b, cx);
    assert!(second.len() == 64 && second != first);
    // The old command no longer pairs.
    let conn = connect(&b, cx);
    send(&b, cx, conn, &hello("token", &first));
    assert_eq!(asks(&b, cx), 0);
    assert!(closed(&b, cx, conn));
}

// serve_agent's reader threads cannot run under the deterministic test scheduler, so these hand
// agent_line the lines and check what happens to the real socket.
#[gpui::test]
fn bad_hellos_and_deny_shut_the_socket(cx: &mut TestAppContext) {
    use std::{io::Read as _, os::unix::net::UnixStream};
    let (b, cx) = browser(cx);
    enabled_with(&b, cx, "https://github.com/");
    let t = token(&b, cx);
    let eof = |mut client: UnixStream| {
        let mut buf = Vec::new();
        client.read_to_end(&mut buf).is_ok() && buf.is_empty()
    };

    let (client, server) = UnixStream::pair().unwrap();
    let conn = b.update(cx, |b, _| b.agent_connect(Some(server), None, None, vec![]));
    send(&b, cx, conn, &hello("token", "00"));
    assert!(eof(client), "a bad token is closed without a word");

    let (client, server) = UnixStream::pair().unwrap();
    let conn = b.update(cx, |b, _| b.agent_connect(Some(server), Some(7), Some("/x/claude".into()), vec![8, 7]));
    send(&b, cx, conn, &hello("token", &t));
    send(&b, cx, conn, INIT);
    decide(&b, cx, Answer::Deny);
    assert!(eof(client), "deny closes the socket");

    // Stop with a sheet up: the sheet goes and the socket closes.
    let (client, server) = UnixStream::pair().unwrap();
    let conn = b.update(cx, |b, _| b.agent_connect(Some(server), None, None, vec![]));
    send(&b, cx, conn, &hello("token", &t));
    assert_eq!(asks(&b, cx), 1);
    b.update(cx, |b, cx| b.stop_agent(cx));
    assert_eq!(asks(&b, cx), 0);
    assert!(eof(client));
}

#[gpui::test]
fn typing_reaches_the_chat_field(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    b.update(cx, |b, cx| b.set_claude_enabled(true, cx));
    b.update_in(cx, |b, window, cx| b.toggle_agent_panel(window, cx));
    cx.simulate_keystrokes("h i");
    b.read_with(cx, |b, _| assert_eq!(b.agent.panel.field.text, "hi"));
}

#[gpui::test]
/// The transcript and the field being typed in both wrap; the field once cut long text off.
fn long_chat_messages_wrap_inside_the_panel(cx: &mut TestAppContext) {
    use crate::agent_panel::Entry;
    let (b, cx) = browser(cx);
    b.update(cx, |b, cx| b.set_claude_enabled(true, cx));
    b.update_in(cx, |b, window, cx| b.toggle_agent_panel(window, cx));
    let long = "word ".repeat(80);
    b.update(cx, |b, cx| {
        let t = &mut b.agent.panel.chat.transcript;
        t.push(Entry::User(long.clone()));
        t.push(Entry::Assistant(long.clone().into()));
        b.agent.panel.field.text = long.clone();
        cx.notify();
    });
    cx.run_until_parked();
    let panel = cx.debug_bounds("agent-panel-body").expect("the panel is drawn");
    for id in ["chat-user", "chat-reply", "chat-field"] {
        let r = cx.debug_bounds(id).unwrap_or_else(|| panic!("{id} is drawn"));
        assert!(r.size.height > gpui::px(40.), "{id} is one line: {r:?}");
        assert!(r.right() <= panel.right() + gpui::px(1.), "{id} runs past the panel: {r:?} in {panel:?}");
    }
}

/// Auto mode on, and conn 1 (what `call` uses) is the panel's child started in it.
fn auto(b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext, on: bool) {
    b.update(cx, |b, _| {
        b.settings.claude.auto_mode = on;
        b.agent.auto.insert(1);
    });
}

#[gpui::test]
fn auto_mode_skips_the_sheet_only_for_the_panels_auto_child(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let gh = enabled_with(&b, cx, "https://github.com/");
    auto(&b, cx, true);
    let rx = call(&b, cx, "click", json!({"x": 1, "y": 2}));
    assert_eq!(asks(&b, cx), 0, "Claude Code's classifier approved it");
    pass_checks(&b, cx, gh);
    assert!(!answer(&rx).unwrap().0);
    assert_eq!(cdp(&b, cx, gh), ["click 1 2"]);
    assert_eq!(last_activity(&b, cx).0, "click", "still in the activity log");

    // evaluate asks every call, auto mode or not.
    b.update(cx, |b, _| b.settings.claude.evaluate_allowed = true);
    let _rx = call(&b, cx, "evaluate", json!({"script": "1+1"}));
    assert_eq!(asks(&b, cx), 1);
    decide(&b, cx, Answer::Deny);

    // A site the user denied this session stays denied.
    auto(&b, cx, false);
    let other = b.update_in(cx, |b, window, cx| {
        b.open_url("https://example.com/", window, cx);
        b.active_tab().unwrap()
    });
    let rx = call(&b, cx, "click", json!({"tab": other.0, "x": 5, "y": 5}));
    assert_eq!(asks(&b, cx), 1, "auto mode off: the sheet is back for a running child at once");
    decide(&b, cx, Answer::Deny);
    assert!(answer(&rx).unwrap().0);
    auto(&b, cx, true);
    let rx = call(&b, cx, "click", json!({"tab": other.0, "x": 5, "y": 5}));
    assert_eq!(asks(&b, cx), 0);
    assert!(answer(&rx).unwrap().0, "denied stays denied");
    assert!(cdp(&b, cx, other).is_empty());

    // A client that is not the auto child (a Terminal one, or a panel started before) asks.
    b.update(cx, |b, _| {
        b.agent.auto.clear();
    });
    let _rx = call(&b, cx, "press_key", json!({"tab": gh.0, "key": "a"}));
    assert_eq!(asks(&b, cx), 1);
}

#[gpui::test]
fn only_a_nonce_child_started_in_auto_mode_is_auto(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    enabled_with(&b, cx, "https://github.com/");
    b.update(cx, |b, _| b.settings.claude.auto_mode = true);
    for started_auto in [false, true] {
        let nonce = issue_nonce(&b, cx);
        b.update(cx, |b, _| b.agent.nonce.as_mut().unwrap().auto = started_auto);
        let conn = connect(&b, cx);
        send(&b, cx, conn, &hello("nonce", &nonce));
        assert!(served(&b, cx, conn));
        assert_eq!(b.read_with(cx, |b, _| b.agent.auto.contains(&conn)), started_auto);
    }

    // A token client is never auto, even with the setting on.
    let t = token(&b, cx);
    let conn = connect(&b, cx);
    send(&b, cx, conn, &hello("token", &t));
    decide(&b, cx, Answer::Once);
    assert!(served(&b, cx, conn));
    assert!(!b.read_with(cx, |b, _| b.agent.auto.contains(&conn)));

    // Stop forgets them all.
    b.update(cx, |b, cx| b.stop_agent(cx));
    assert!(b.read_with(cx, |b, _| b.agent.auto.is_empty()));
}

#[gpui::test]
fn a_paused_auto_mode_asks_on_baas_sheet(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let gh = enabled_with(&b, cx, "https://github.com/");
    auto(&b, cx, true);
    // Claude Code asks `approve` about an act: it goes through, and baa's sheet asks for it.
    let input = json!({"x": 3, "y": 4});
    let (_, text) = answer(&call(&b, cx, "approve", json!({"tool_name": "mcp__baa__click", "input": input}))).unwrap();
    let v: Value = serde_json::from_str(&text).unwrap();
    assert_eq!((&v["behavior"], &v["updatedInput"]), (&json!("allow"), &input));
    let rx = call(&b, cx, "click", input);
    assert_eq!(asks(&b, cx), 1, "that act shows the sheet");
    assert!(answer(&rx).is_none() && cdp(&b, cx, gh).is_empty());
    decide(&b, cx, Answer::Once);
    pass_checks(&b, cx, gh);
    assert_eq!(cdp(&b, cx, gh), ["click 3 4"]);
    // Only that one.
    let _rx = call(&b, cx, "click", json!({"x": 5, "y": 6}));
    assert_eq!(asks(&b, cx), 0);

    // Anything else asking is still denied, auto mode or not.
    for name in ["Bash", "mcp__baa__read_page", "mcp__other__click"] {
        let (_, text) = answer(&call(&b, cx, "approve", json!({"tool_name": name, "input": {}}))).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&text).unwrap()["behavior"], "deny", "{name}");
    }
    // And without auto mode, an act asked about is denied as before.
    auto(&b, cx, false);
    let (_, text) = answer(&call(&b, cx, "approve", json!({"tool_name": "mcp__baa__click", "input": {}}))).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap()["behavior"], "deny");
}

/// A tools/call on `conn`, as its client would send it.
fn call_on(b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext, conn: u64, tool: &str, args: Value) -> Receiver<String> {
    let msg = json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": {"name": tool, "arguments": args}});
    send(b, cx, conn, &msg.to_string())
}

#[gpui::test]
fn terminal_auto_lets_an_allowed_terminal_client_approve_its_own_acts(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let gh = enabled_with(&b, cx, "https://github.com/");
    let t = token(&b, cx);
    let conn = connect(&b, cx);
    send(&b, cx, conn, &hello("token", &t));
    assert_eq!(asks(&b, cx), 1, "the connect sheet still asks");
    decide(&b, cx, Answer::Once);
    assert!(served(&b, cx, conn));

    // Off (the default): baa asks per site, as before.
    let _rx = call_on(&b, cx, conn, "click", json!({"x": 1, "y": 1}));
    assert_eq!(asks(&b, cx), 1);
    decide(&b, cx, Answer::Deny);

    // The chat's switch is not this one.
    b.update(cx, |b, _| b.settings.claude.auto_mode = true);
    let _rx = call_on(&b, cx, conn, "press_key", json!({"key": "a"}));
    assert_eq!(asks(&b, cx), 0, "github.com was denied this session: refused, no sheet");
    assert!(cdp(&b, cx, gh).is_empty());

    // On: its own Claude Code decided; a fresh origin runs without a sheet.
    b.update(cx, |b, _| b.settings.claude.terminal_auto = true);
    let other = b.update_in(cx, |b, window, cx| {
        b.open_url("https://example.com/", window, cx);
        b.active_tab().unwrap()
    });
    let rx = call_on(&b, cx, conn, "click", json!({"tab": other.0, "x": 2, "y": 3}));
    assert_eq!(asks(&b, cx), 0);
    pass_checks(&b, cx, other);
    assert!(rx.try_recv().is_ok(), "answered without a sheet");
    assert_eq!(cdp(&b, cx, other), ["click 2 3"]);

    // evaluate still asks every call.
    b.update(cx, |b, _| b.settings.claude.evaluate_allowed = true);
    let _rx = call_on(&b, cx, conn, "evaluate", json!({"tab": other.0, "script": "1"}));
    assert_eq!(asks(&b, cx), 1);
    decide(&b, cx, Answer::Deny);

    // Off again: the sheet is back at once.
    b.update(cx, |b, _| b.settings.claude.terminal_auto = false);
    let _rx = call_on(&b, cx, conn, "click", json!({"tab": other.0, "x": 4, "y": 4}));
    assert_eq!(asks(&b, cx), 1);

    // Stop forgets the client.
    b.update(cx, |b, cx| b.stop_agent(cx));
    assert!(b.read_with(cx, |b, _| b.agent.terminal.is_empty()));
}

fn committed(b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext, tab: TabId, origin: Option<&str>) {
    b.read_with(cx, |b, cx| *b.pages[&tab].0.read(cx).committed.borrow_mut() = Some(origin.map(str::to_string)));
}

fn loading(b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext, tab: TabId, on: bool) {
    b.read_with(cx, |b, cx| b.pages[&tab].0.read(cx).loading.set(on));
}

fn evals(b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext, tab: TabId) -> usize {
    b.read_with(cx, |b, cx| b.pages[&tab].0.read(cx).evals.borrow().len())
}

#[gpui::test]
fn acts_reach_only_the_committed_document(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    b.update(cx, |b, _| b.settings.claude.evaluate_allowed = true);
    let tab = enabled_with(&b, cx, "https://approved.example/");
    let rx = call(&b, cx, "press_key", json!({"key": "a"}));
    decide(&b, cx, Answer::Session);
    pass_checks(&b, cx, tab);
    assert!(!answer(&rx).unwrap().0);
    let acts = [
        ("type", json!({"text": "x"})),
        ("press_key", json!({"key": "Enter"})),
        ("click", json!({"x": 1, "y": 1})),
        ("click", json!({"selector": "#go"})),
        ("evaluate", json!({"script": "1"})),
    ];

    moved(&b, cx, tab, "https://approved.example/slow");
    loading(&b, cx, tab, true);
    for origin in [Some("https://bank.example"), None] {
        committed(&b, cx, tab, origin);
        for (tool, args) in &acts {
            let (refused, text) = answer(&call(&b, cx, tool, args.clone())).unwrap();
            assert!(refused && text.contains("loading"), "{tool} on {origin:?}: {text}");
        }
        let (refused, _) = answer(&call(&b, cx, "read_page", json!({}))).unwrap();
        assert!(refused, "a page mid-navigation is not read");
    }
    loading(&b, cx, tab, false);
    assert_eq!(asks(&b, cx), 0);
    assert_eq!(evals(&b, cx, tab), 0);

    for (tool, args) in &acts[..4] {
        committed(&b, cx, tab, Some("https://approved.example"));
        let rx = call(&b, cx, tool, args.clone());
        committed(&b, cx, tab, Some("https://bank.example"));
        answer_checks(&b, cx, tab, json!({"secret": false, "frame": false, "x": 1, "y": 1}));
        let (refused, text) = answer(&rx).unwrap();
        assert!(refused && text.contains("changed"), "{tool}: {text}");
    }
    assert_eq!(cdp(&b, cx, tab), ["press_key a"], "no input reached the bank");

    committed(&b, cx, tab, Some("https://approved.example"));
    let rx = call(&b, cx, "evaluate", json!({"script": "document.cookie"}));
    assert_eq!(asks(&b, cx), 1);
    committed(&b, cx, tab, Some("https://bank.example"));
    decide(&b, cx, Answer::Once);
    assert!(answer(&rx).unwrap().0);
    assert_eq!(evals(&b, cx, tab), 0, "the script never ran");
}

#[gpui::test]
fn navigating_away_needs_the_page_being_left_approved(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let target = enabled_with(&b, cx, "https://approved.example/");
    let rx = call(&b, cx, "press_key", json!({"key": "a"}));
    decide(&b, cx, Answer::Session);
    pass_checks(&b, cx, target);
    answer(&rx).unwrap();
    let open = |b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext, url: &str| {
        b.update_in(cx, |b, window, cx| {
            b.open_url(url, window, cx);
            b.active_tab().unwrap()
        })
    };
    let loads = |b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext, tab: TabId| b.read_with(cx, |b, cx| b.pages[&tab].0.read(cx).loads.borrow().clone());
    let ask_origin = |b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext| b.read_with(cx, |b, _| b.agent.asks[0].origin.clone());

    let bank = open(&b, cx, "https://bank.example/");
    let rx = call(&b, cx, "navigate", json!({"tab": bank.0, "url": "https://approved.example/x"}));
    assert_eq!(asks(&b, cx), 1);
    assert_eq!(ask_origin(&b, cx), "https://bank.example");
    decide(&b, cx, Answer::Deny);
    assert!(answer(&rx).unwrap().0);
    let rx = call(&b, cx, "navigate", json!({"tab": bank.0, "url": "https://approved.example/x"}));
    assert_eq!(asks(&b, cx), 0, "denied for the session: refused with no sheet");
    assert!(answer(&rx).unwrap().0);
    assert!(loads(&b, cx, bank).is_empty());

    let shop = open(&b, cx, "https://shop.example/");
    let rx = call(&b, cx, "navigate", json!({"tab": shop.0, "url": "https://new.example/"}));
    assert_eq!(ask_origin(&b, cx), "https://shop.example");
    decide(&b, cx, Answer::Once);
    assert_eq!(asks(&b, cx), 1);
    assert_eq!(ask_origin(&b, cx), "https://new.example");
    assert!(loads(&b, cx, shop).is_empty());
    decide(&b, cx, Answer::Once);
    assert!(!answer(&rx).unwrap().0);
    assert_eq!(loads(&b, cx, shop), ["https://new.example/"]);

    committed(&b, cx, target, Some("https://bank.example"));
    let (refused, text) = answer(&call(&b, cx, "navigate", json!({"tab": target.0, "url": "https://approved.example/"}))).unwrap();
    assert!(refused && text.contains("loading"), "{text}");
}

#[gpui::test]
fn an_unloaded_tab_is_neither_read_nor_acted_on(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    enabled_with(&b, cx, "https://github.com/");
    let idle = b.update(cx, |b, _| {
        let here = b.session.active_space().unwrap();
        b.session.open_tab(here, "https://idle.example/", baa_model::now())
    });
    let (refused, text) = answer(&call(&b, cx, "read_page", json!({"tab": idle.0}))).unwrap();
    assert!(refused && text.contains("not loaded"), "{text}");
    let rx = call(&b, cx, "type", json!({"tab": idle.0, "text": "x"}));
    decide(&b, cx, Answer::Once);
    let (refused, text) = answer(&rx).unwrap();
    assert!(refused && text.contains("not loaded"), "{text}");
}

#[gpui::test]
fn an_error_page_is_neither_read_nor_acted_on_but_can_be_left_or_closed(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let tab = enabled_with(&b, cx, "https://down.example/");
    committed(&b, cx, tab, None);
    let final_message = |text: &str| text.contains("error page") && !text.contains("try again");

    let (refused, text) = answer(&call(&b, cx, "read_page", json!({"tab": tab.0}))).unwrap();
    assert!(refused && final_message(&text), "{text}");
    let (refused, text) = answer(&call(&b, cx, "type", json!({"tab": tab.0, "text": "x"}))).unwrap();
    assert!(refused && final_message(&text), "{text}");
    assert_eq!(asks(&b, cx), 0);
    assert_eq!(evals(&b, cx, tab), 0);

    let rx = call(&b, cx, "navigate", json!({"tab": tab.0, "url": "https://down.example/retry"}));
    assert_eq!(b.read_with(cx, |b, _| b.agent.asks[0].origin.clone()), "https://down.example");
    decide(&b, cx, Answer::Session);
    assert!(!answer(&rx).unwrap().0);
    assert_eq!(b.read_with(cx, |b, cx| b.pages[&tab].0.read(cx).loads.borrow().clone()), ["https://down.example/retry"]);

    let (refused, _) = answer(&call(&b, cx, "close_tab", json!({"tab": tab.0}))).unwrap();
    assert!(!refused);
    assert!(b.read_with(cx, |b, _| b.session.tab(tab).is_none()));
}

#[gpui::test]
fn an_opaque_page_that_is_loading_is_still_loading(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let tab = enabled_with(&b, cx, "https://slow.example/");
    committed(&b, cx, tab, None);
    loading(&b, cx, tab, true);
    for tool in ["read_page", "navigate"] {
        let (refused, text) = answer(&call(&b, cx, tool, json!({"tab": tab.0, "url": "https://slow.example/"}))).unwrap();
        assert!(refused && text.contains("loading"), "{tool}: {text}");
    }
}

// The chat panel's own keys, menus and states.

/// Claude on, the chat open with the field focused.
fn chat(cx: &mut TestAppContext) -> (Entity<Browser<MockHost>>, &mut VisualTestContext) {
    let (b, cx) = browser(cx);
    b.update(cx, |b, cx| b.set_claude_enabled(true, cx));
    b.update_in(cx, |b, window, cx| b.toggle_agent_panel(window, cx));
    cx.run_until_parked();
    (b, cx)
}

fn said(text: &str) -> crate::agent_panel::Chat {
    use crate::agent_panel::{Chat, Entry};
    let mut c = Chat::default();
    c.transcript = vec![Entry::User(text.into()), Entry::Assistant(format!("re: {text}").into())];
    c
}

fn titles(b: &Browser<MockHost>) -> Vec<String> {
    b.agent.panel.chats.iter().map(|c| crate::agent_panel::title_of(&c.transcript)).collect()
}

#[gpui::test]
fn esc_stops_the_answer_then_gives_the_keyboard_back_then_closes_the_fold(cx: &mut TestAppContext) {
    let (b, cx) = chat(cx);
    cx.simulate_keystrokes("h i");
    b.update(cx, |b, _| b.agent.panel.busy = true);
    cx.simulate_keystrokes("escape");
    b.update_in(cx, |b, window, _| {
        assert!(!b.agent.panel.busy, "the first Esc stops the answer");
        assert!(b.agent.panel.field_focused(window) && b.library.is_some());
    });
    cx.simulate_keystrokes("escape");
    b.update_in(cx, |b, window, cx| {
        let p = &b.agent.panel;
        assert!(!p.field_focused(window) && p.focused(window, cx), "the panel keeps the keyboard");
        assert_eq!(p.field.text, "hi", "and the field its text");
        assert!(b.library.is_some());
    });
    cx.simulate_keystrokes("enter");
    b.update_in(cx, |b, window, _| assert!(b.agent.panel.field_focused(window), "↩ goes back to the field"));
    cx.simulate_keystrokes("escape escape");
    b.read_with(cx, |b, _| assert!(b.library.is_none(), "then the Fold closes"));
}

#[gpui::test]
fn up_in_an_empty_field_brings_back_the_last_prompt(cx: &mut TestAppContext) {
    let (b, cx) = chat(cx);
    b.update(cx, |b, _| {
        b.agent.panel.chat = said("first");
        b.agent.panel.chat.transcript.push(crate::agent_panel::Entry::User("second".into()));
    });
    cx.simulate_keystrokes("up");
    b.read_with(cx, |b, _| assert_eq!(b.agent.panel.field.text, "second"));
    cx.simulate_input("!");
    b.read_with(cx, |b, _| assert_eq!(b.agent.panel.field.text, "second!", "the caret is at its end"));
}

#[gpui::test]
fn the_switcher_takes_arrows_and_return(cx: &mut TestAppContext) {
    let (b, cx) = chat(cx);
    b.update(cx, |b, cx| {
        b.agent.panel.chat = said("now");
        b.agent.panel.chats = vec![said("older"), said("oldest")];
        cx.notify();
    });
    cx.run_until_parked();
    let at = cx.debug_bounds("chat-title-0").expect("the title is drawn").center();
    cx.simulate_click(at, gpui::Modifiers::none());
    b.read_with(cx, |b, _| assert!(b.agent.panel.switcher));
    cx.simulate_keystrokes("down down up down");
    b.read_with(cx, |b, _| assert_eq!(b.agent.panel.pick, 2, "on \"oldest\""));
    cx.simulate_keystrokes("enter");
    b.read_with(cx, |b, _| {
        assert!(!b.agent.panel.switcher);
        assert_eq!(crate::agent_panel::title_of(&b.agent.panel.chat.transcript), "oldest");
        assert_eq!(titles(b), ["now", "older"]);
    });
    // Esc closes the switcher before anything else.
    cx.simulate_click(at, gpui::Modifiers::none());
    cx.simulate_keystrokes("escape");
    b.update_in(cx, |b, window, _| assert!(!b.agent.panel.switcher && b.agent.panel.field_focused(window)));
}

fn clipboard(cx: &mut VisualTestContext) -> Option<String> {
    cx.update(|_, cx| cx.read_from_clipboard()).and_then(|c| c.text())
}

fn labels(b: &Browser<MockHost>) -> Vec<String> {
    b.host.menus.borrow().last().unwrap().iter().filter_map(|i| match i {
        baa_web::MenuItem::Action { label, .. } => Some(label.clone()),
        _ => None,
    }).collect()
}

/// Opens `m` with the item labelled `pick` chosen, as a right-click and a pick would.
fn pick_in(b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext, m: crate::agent_panel::ChatMenu, pick: &str) {
    use crate::browser::MenuKind;
    let at = gpui::point(gpui::px(10.), gpui::px(10.));
    b.update_in(cx, |b, window, cx| b.open_menu(MenuKind::Chat(m), at, window, cx));
    cx.run_until_parked();
    let n = b.read_with(cx, |b, _| labels(b).iter().position(|l| l == pick).unwrap_or_else(|| panic!("no {pick} in {:?}", labels(b))));
    b.update_in(cx, |b, window, cx| {
        b.host.menu_pick.set(Some(n));
        b.open_menu(MenuKind::Chat(m), at, window, cx)
    });
    cx.run_until_parked();
}

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..15 {
        cx.executor().advance_clock(std::time::Duration::from_millis(33));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
}

#[gpui::test]
fn an_answers_copy_button_appears_under_the_pointer_copies_it_and_shows_a_check(cx: &mut TestAppContext) {
    let (b, cx) = chat(cx);
    b.update(cx, |b, cx| {
        b.agent.panel.chat = said("q");
        cx.notify();
    });
    frames(cx);
    let reply = cx.debug_bounds("chat-reply").expect("the answer is drawn").center();
    cx.simulate_mouse_move(reply, None, gpui::Modifiers::none());
    let at = cx.debug_bounds("chat-copy-1").expect("its copy button").center();
    cx.simulate_mouse_move(at, None, gpui::Modifiers::none());
    cx.simulate_click(at, gpui::Modifiers::none());
    assert_eq!(clipboard(cx).as_deref(), Some("re: q"));
    b.read_with(cx, |b, _| assert_eq!(b.copied.map(|c| c.0), Some(("chat-copy", 1))));
    cx.executor().advance_clock(crate::browser::COPIED_FOR + std::time::Duration::from_millis(50));
    cx.run_until_parked();
    b.read_with(cx, |b, _| assert_eq!(b.copied, None, "the check goes after a moment"));
}

#[gpui::test]
fn an_answers_menu_copies_markdown_or_plain_text_and_a_code_blocks_copies_its_code(cx: &mut TestAppContext) {
    use crate::agent_panel::{ChatMenu, Entry};
    let (b, cx) = chat(cx);
    b.update(cx, |b, cx| {
        b.agent.panel.chat = said("q");
        b.agent.panel.chat.transcript[1] = Entry::Assistant("Run **this**:\n\n```\nls -la\n```".into());
        cx.notify();
    });
    pick_in(&b, cx, ChatMenu::Entry(1), "Copy");
    assert_eq!(clipboard(cx).as_deref(), Some("Run **this**:\n\n```\nls -la\n```"));
    pick_in(&b, cx, ChatMenu::Entry(1), "Copy as Plain Text");
    assert_eq!(clipboard(cx).as_deref(), Some("Run this:\nls -la"));
    pick_in(&b, cx, ChatMenu::Code(1, 0), "Copy Code");
    assert_eq!(clipboard(cx).as_deref(), Some("ls -la"));
    // A right-click on the answer opens its menu, and only that one.
    frames(cx);
    let menus = b.read_with(cx, |b, _| b.host.menus.borrow().len());
    let at = cx.debug_bounds("chat-reply").unwrap().origin + gpui::point(gpui::px(8.), gpui::px(6.));
    cx.simulate_mouse_down(at, gpui::MouseButton::Right, gpui::Modifiers::none());
    cx.simulate_mouse_up(at, gpui::MouseButton::Right, gpui::Modifiers::none());
    b.read_with(cx, |b, _| {
        assert_eq!(b.host.menus.borrow().len(), menus + 1, "one menu, not the transcript's too");
        assert!(labels(b).contains(&"Copy as Plain Text".to_string()), "{:?}", labels(b));
    });
}

#[gpui::test]
fn edit_as_new_message_puts_the_prompt_back_in_the_field(cx: &mut TestAppContext) {
    use crate::agent_panel::ChatMenu;
    let (b, cx) = chat(cx);
    b.update(cx, |b, _| b.agent.panel.chat = said("plan a trip"));
    pick_in(&b, cx, ChatMenu::Entry(0), "Edit as New Message");
    b.read_with(cx, |b, _| assert_eq!(b.agent.panel.field.text, "plan a trip"));
}

#[gpui::test]
fn deleting_a_chat_removes_it_from_the_store_and_undo_brings_it_back(cx: &mut TestAppContext) {
    use crate::agent_panel::ChatMenu;
    let (b, cx) = chat(cx);
    let stored = |b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext| b.read_with(cx, |b, _| b.store().unwrap().chats(10).unwrap().len());
    b.update(cx, |b, _| b.agent.panel.chats = vec![said("older")]);
    pick_in(&b, cx, ChatMenu::Chat(Some(0)), "Delete Chat");
    b.read_with(cx, |b, _| assert!(b.agent.panel.chats.is_empty()));
    assert_eq!(stored(&b, cx), 0);
    b.update_in(cx, |b, window, cx| b.run_toast_action(window, cx));
    b.read_with(cx, |b, _| assert_eq!(crate::agent_panel::title_of(&b.agent.panel.chat.transcript), "older", "back as the open chat, which was empty"));
    assert_eq!(stored(&b, cx), 1, "and stored again");
    // The open chat goes the same way; an incognito one is never written back.
    b.update(cx, |b, _| {
        b.agent.panel.chat.private = true;
        b.store().unwrap().remove_chat(0).unwrap();
    });
    pick_in(&b, cx, ChatMenu::Transcript, "Delete Chat");
    b.read_with(cx, |b, _| assert!(b.agent.panel.chat.transcript.is_empty() && b.agent.panel.chats.is_empty()));
    b.update_in(cx, |b, window, cx| b.run_toast_action(window, cx));
    b.read_with(cx, |b, _| assert!(b.agent.panel.chat.private && !b.agent.panel.chat.transcript.is_empty()));
    assert_eq!(stored(&b, cx), 0, "incognito: nothing reaches baa.db");
}

#[gpui::test]
fn a_context_chips_menu_goes_to_its_tab_or_removes_it(cx: &mut TestAppContext) {
    use crate::agent_panel::ChatMenu;
    let (b, cx) = chat(cx);
    let first = enabled_with(&b, cx, "https://a.example/");
    let second = enabled_with(&b, cx, "https://b.example/");
    b.update(cx, |b, cx| b.add_chat_context(first, cx));
    b.read_with(cx, |b, _| assert_eq!(b.chat_context(), [second, first]));
    pick_in(&b, cx, ChatMenu::Chip(first), "Go to Tab");
    b.read_with(cx, |b, _| assert_eq!(b.active_tab(), Some(first)));
    pick_in(&b, cx, ChatMenu::Chip(first), "Remove from Context");
    b.read_with(cx, |b, _| assert!(!b.chat_context().contains(&first)));
}

#[gpui::test]
fn an_empty_chat_offers_first_prompts(cx: &mut TestAppContext) {
    let (_, cx) = chat(cx);
    assert!(cx.debug_bounds("view-empty").is_some());
    assert!(cx.debug_bounds("chat-suggestion-1").is_some(), "a prompt that needs no page");
    assert!(cx.debug_bounds("chat-suggestion-0").is_none(), "none about a page without one");
}

#[gpui::test]
fn with_claude_off_the_chat_offers_settings_and_no_field(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    b.update_in(cx, |b, window, cx| b.toggle_agent_panel(window, cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("agent-open-settings-0").is_some());
    assert!(cx.debug_bounds("chat-field").is_none());
}

#[gpui::test]
fn the_jump_to_latest_shows_while_scrolled_up_and_takes_the_reader_down(cx: &mut TestAppContext) {
    let (b, cx) = chat(cx);
    b.update(cx, |b, cx| {
        b.agent.panel.chat = said("q");
        for i in 0..40 {
            b.agent.panel.chat.transcript.push(crate::agent_panel::Entry::Assistant(format!("line {i}").into()));
        }
        cx.notify();
    });
    frames(cx);
    let at = cx.debug_bounds("chat-latest-0").expect("scrolled to the top, the jump shows").center();
    cx.simulate_click(at, gpui::Modifiers::none());
    frames(cx);
    b.read_with(cx, |b, _| {
        let s = &b.agent.panel.scroll;
        assert!(-s.offset().y >= s.max_offset().y - gpui::px(1.), "at the end: {:?} of {:?}", s.offset(), s.max_offset());
    });
}

#[gpui::test]
fn a_click_on_thinking_shows_all_of_it(cx: &mut TestAppContext) {
    let (b, cx) = chat(cx);
    b.update(cx, |b, cx| {
        b.agent.panel.chat = said("q");
        b.agent.panel.chat.transcript.insert(1, crate::agent_panel::Entry::Thinking("step by step ".repeat(60)));
        cx.notify();
    });
    frames(cx);
    let head = cx.debug_bounds("chat-thought-1").expect("the thinking header").center();
    cx.simulate_click(head, gpui::Modifiers::none());
    frames(cx);
    b.read_with(cx, |b, _| assert!(b.agent.panel.open_thoughts.contains(&1), "drawn whole, not clamped"));
}
