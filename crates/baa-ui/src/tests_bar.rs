//! The command bar's completion, its arrow keys and its Return variants (PLAN-dia.md Phase 3),
//! driven through real keystrokes against `MockHost`.

use baa_model::{Store, Zone};
use baa_web::Suggestion;
use gpui::{Entity, InputHandler, Modifiers, TestAppContext, VisualTestContext};

use crate::{browser::host_of, command_bar::Item, mock::MockHost, Browser};

fn browser(cx: &mut TestAppContext) -> (Entity<Browser<MockHost>>, &mut VisualTestContext) {
    cx.update(crate::init);
    cx.add_window_view(|window, cx| Browser::new(MockHost::new(cx), Store::open(":memory:").unwrap(), window, cx))
}

fn page(url: &str, title: &str) -> Suggestion {
    Suggestion { url: url.into(), text: url.into(), description: title.into(), search: false }
}

fn search(text: &str) -> Suggestion {
    Suggestion { url: String::new(), text: text.into(), description: String::new(), search: true }
}

/// Types into a ⌘T bar and lets Chrome answer with `matches`.
fn typed(b: &Entity<Browser<MockHost>>, text: &str, matches: Vec<Suggestion>, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("secondary-t");
    cx.simulate_input(text);
    answer(b, matches, cx);
}

fn answer(b: &Entity<Browser<MockHost>>, matches: Vec<Suggestion>, cx: &mut VisualTestContext) {
    cx.executor().advance_clock(std::time::Duration::from_millis(200));
    cx.run_until_parked();
    b.update(cx, |b, cx| b.host.suggest(matches, cx));
    cx.run_until_parked();
}

/// The field's text, and its selection in UTF-16 (the text is ASCII here).
fn field(b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext) -> (String, std::ops::Range<usize>) {
    b.read_with(cx, |b, _| {
        let f = &b.bar.as_ref().expect("the bar is open").field;
        (f.text.clone(), f.selected_text_range().range)
    })
}

fn selected(b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext) -> Item {
    b.read_with(cx, |b, _| {
        let bar = b.bar.as_ref().unwrap();
        bar.rows(&b.session, &b.settings, false)[bar.selected].item.clone()
    })
}

fn urls(b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext) -> Vec<String> {
    b.read_with(cx, |b, _| {
        let s = b.session();
        s.tabs(s.active_space().unwrap(), Zone::Today).map(|t| t.url.clone()).collect()
    })
}

fn open(host: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("secondary-t");
    cx.simulate_input(host);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
}

#[gpui::test]
fn typing_completes_to_a_page_from_history_with_the_rest_selected(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    typed(&b, "git", vec![search("git commands"), page("https://github.com/", "GitHub")], cx);
    assert_eq!(field(&b, cx), ("github.com".into(), 3..10));
    assert_eq!(selected(&b, cx), Item::Open("https://github.com/".into()));
    // The next letter of it keeps the completion, from the answer already there.
    cx.simulate_input("h");
    assert_eq!(field(&b, cx), ("github.com".into(), 4..10));
    cx.simulate_keystrokes("enter");
    assert_eq!(urls(&b, cx), ["https://github.com/"]);
}

#[gpui::test]
fn arrows_rewrite_the_field_and_keep_what_was_typed(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    typed(&b, "git", vec![search("git commands"), page("https://github.com/", "GitHub")], cx);
    cx.simulate_keystrokes("down");
    assert_eq!(field(&b, cx), ("git commands".into(), 3..12));
    cx.simulate_keystrokes("up");
    assert_eq!(field(&b, cx), ("github.com".into(), 3..10));
    cx.simulate_keystrokes("up");
    assert_eq!(field(&b, cx), ("git".into(), 3..3), "the typed row: what was typed, as typed");
    cx.simulate_keystrokes("enter");
    assert_eq!(urls(&b, cx), ["https://www.google.com/search?q=git"]);
}

#[gpui::test]
fn tab_and_right_arrow_accept_the_completion(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    typed(&b, "git", vec![page("https://github.com/rust", "Rust")], cx);
    cx.simulate_keystrokes("tab");
    assert_eq!(field(&b, cx), ("github.com/rust".into(), 15..15));
    cx.simulate_keystrokes("enter");
    assert_eq!(urls(&b, cx), ["https://github.com/rust"]);

    typed(&b, "git", vec![page("https://github.com/rust", "Rust")], cx);
    cx.simulate_keystrokes("right");
    assert_eq!(field(&b, cx), ("github.com/rust".into(), 15..15));
    // Accepted, it is what was typed: arrows no longer take it back.
    cx.simulate_keystrokes("down up");
    assert_eq!(field(&b, cx).0, "github.com/rust");
}

#[gpui::test]
fn backspace_takes_the_completion_and_none_comes_back_until_a_letter(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let matches = || vec![page("https://github.com/", "GitHub")];
    typed(&b, "git", matches(), cx);
    cx.simulate_keystrokes("backspace");
    assert_eq!(field(&b, cx), ("git".into(), 3..3));
    answer(&b, matches(), cx);
    assert_eq!(field(&b, cx), ("git".into(), 3..3), "a late answer does not bring it back");
    cx.simulate_keystrokes("backspace");
    answer(&b, matches(), cx);
    assert_eq!(field(&b, cx), ("gi".into(), 2..2));
    cx.simulate_input("t");
    assert_eq!(field(&b, cx), ("github.com".into(), 3..10));
}

#[gpui::test]
fn the_input_method_composes_over_a_completion_without_one_coming_back(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    typed(&b, "git", vec![page("https://github.com/", "GitHub")], cx);
    let mut ime = crate::input::handler(&b, Browser::input_field, Browser::on_input_key);
    cx.update(|window, cx| ime.replace_and_mark_text_in_range(None, "h", Some(1..1), window, cx));
    answer(&b, vec![page("https://github.com/", "GitHub")], cx);
    b.read_with(cx, |b, _| {
        let f = &b.bar.as_ref().unwrap().field;
        assert_eq!((f.text.as_str(), f.marked_text_range()), ("gith", Some(3..4)), "the composition is left alone");
    });
    cx.update(|window, cx| ime.replace_text_in_range(None, "h", window, cx));
    assert_eq!(field(&b, cx), ("gith".into(), 4..4));
}

#[gpui::test]
fn shift_cmd_return_searches_what_was_typed(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    typed(&b, "git", vec![page("https://github.com/", "GitHub")], cx);
    cx.simulate_keystrokes("shift-secondary-enter");
    assert_eq!(urls(&b, cx), ["https://www.google.com/search?q=git"]);
    typed(&b, "example.com", vec![], cx);
    cx.simulate_keystrokes("shift-secondary-enter");
    assert_eq!(urls(&b, cx)[0], "https://www.google.com/search?q=example.com", "even an address");
}

#[gpui::test]
fn return_goes_to_an_open_tabs_page_and_cmd_return_switches_to_it(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    open("github.com", cx);
    open("a.example", cx);
    let gh = b.read_with(cx, |b, _| b.session().tabs(b.session().active_space().unwrap(), Zone::Today).last().unwrap().id);
    typed(&b, "git", vec![page("https://github.com/", "GitHub")], cx);
    assert_eq!(selected(&b, cx), Item::Open("https://github.com/".into()));
    cx.simulate_keystrokes("secondary-enter");
    assert_eq!(b.read_with(cx, |b, _| b.active_tab()), Some(gh));
    assert_eq!(urls(&b, cx).len(), 2, "no tab opened");

    // A tab found by its title: Return opens its page, ⌘ would switch.
    b.update(cx, |b, _| b.session.tab_mut(gh).unwrap().title = "Octocat home".into());
    typed(&b, "octocat", vec![], cx);
    cx.simulate_keystrokes("down");
    assert_eq!(selected(&b, cx), Item::Tab(gh));
    assert_eq!(field(&b, cx).0, "github.com", "its address fills the field in");
    cx.simulate_keystrokes("enter");
    assert_eq!(urls(&b, cx), ["https://github.com/", "https://a.example/", "https://github.com/"]);
}

#[gpui::test]
fn the_button_runs_the_selected_row_and_follows_it(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    typed(&b, "git", vec![page("https://github.com/", "GitHub")], cx);
    let bounds = cx.debug_bounds("bar-go").expect("the button is drawn");
    assert!(bounds.size.height == gpui::px(34.) && bounds.size.width >= gpui::px(102.));
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
    assert_eq!(urls(&b, cx), ["https://github.com/"]);
}

/// Frames only draw when asked under test: half a second of them, so springs settle.
fn settle(cx: &mut VisualTestContext) {
    for _ in 0..15 {
        cx.executor().advance_clock(std::time::Duration::from_millis(33));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
}

fn bounds(cx: &mut VisualTestContext, selector: &'static str) -> gpui::Bounds<gpui::Pixels> {
    cx.debug_bounds(selector).unwrap_or_else(|| panic!("{selector} is drawn"))
}

#[gpui::test]
fn address_mode_grows_out_of_the_field_with_its_text_in_place(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    open("a.example", cx);
    settle(cx);
    let rect = bounds(cx, "address");
    let host = bounds(cx, "address-host");
    cx.simulate_keystrokes("secondary-l");
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    assert_eq!(bounds(cx, "command-bar"), rect, "it starts as the field");
    settle(cx);
    let card = bounds(cx, "command-bar");
    assert!(card.left() < rect.left() && card.right() >= rect.right() && card.top() <= rect.top() && card.bottom() > rect.bottom());
    let input = bounds(cx, "bar-input");
    assert_eq!(input.left(), host.left(), "the text starts where the host did");
    assert_eq!(input.center().y, rect.center().y, "on the same line");
    assert_eq!(field(&b, cx), ("https://a.example/".into(), 0..18), "the full URL, selected");
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(cx.debug_bounds("command-bar").is_none(), "back into the field");
    assert_eq!(bounds(cx, "address-host"), host);
}

#[gpui::test]
fn with_no_address_drawn_the_address_bar_floats(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    open("a.example", cx);
    b.update_in(cx, |b, window, cx| {
        b.address_geometry.set(None);
        b.open_bar(crate::command_bar::Mode::Address, window, cx);
    });
    settle(cx);
    assert!(cx.debug_bounds("bar-input").is_none());
    assert!(bounds(cx, "command-bar").top() > bounds(cx, "address").bottom() + gpui::px(40.), "the floating place");
    cx.simulate_keystrokes("secondary-a");
    cx.simulate_input("b.example");
    cx.simulate_keystrokes("enter");
    assert_eq!(urls(&b, cx), ["https://b.example/"], "in place");
}

// Security: the completion is URL handling (CLAUDE.md, security invariants).

#[gpui::test]
fn return_goes_to_exactly_the_row_the_field_shows(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let matches = vec![page("https://github.com/", "GitHub"), search("git commands"), page("http://gitea.example/a", "Gitea")];
    typed(&b, "git", matches, cx);
    let count = b.read_with(cx, |b, _| b.bar.as_ref().unwrap().rows(&b.session, &b.settings, false).len());
    cx.simulate_keystrokes("up");
    for _ in 0..count {
        let (text, _) = field(&b, cx);
        let (item, label, search) = b.read_with(cx, |b, _| {
            let bar = b.bar.as_ref().unwrap();
            let row = bar.rows(&b.session, &b.settings, false)[bar.selected].clone();
            (row.item, row.label, row.suggestion || row.detail.starts_with("— Search"))
        });
        match item {
            Item::Open(_) if search => assert_eq!(text, label, "a search shows its words"),
            Item::Open(url) => {
                let shown = b.read_with(cx, |b, _| b.settings.resolve_input(&text));
                assert_eq!(host_of(&shown), host_of(&url), "{text} goes to {url}");
            }
            Item::Page(p) => assert_eq!(text, p.url),
            _ => assert_eq!(text, "git", "a row with no address leaves what was typed"),
        }
        cx.simulate_keystrokes("down");
    }
    let (text, _) = field(&b, cx);
    assert_eq!(text, "gitea.example/a", "the last row");
    cx.simulate_keystrokes("enter");
    assert_eq!(urls(&b, cx), ["http://gitea.example/a"]);
}

#[gpui::test]
fn only_web_addresses_with_no_user_name_complete(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    for (text, url) in [
        ("javascript", "javascript:alert(document.cookie)"),
        ("file", "file:///etc/passwd"),
        ("github.com", "https://github.com@evil.example/"),
        ("user", "https://user:pw@evil.example/"),
    ] {
        typed(&b, text, vec![page(url, "Looks fine")], cx);
        assert_eq!(field(&b, cx).0, text, "{url} is not completed");
        cx.simulate_keystrokes("escape");
    }
}

#[gpui::test]
fn a_completed_address_shows_the_host_it_goes_to(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    typed(&b, "github.com", vec![page("https://github.com.evil.example/login", "GitHub")], cx);
    assert_eq!(field(&b, cx).0, "github.com.evil.example/login", "the whole host, never cut");
    cx.simulate_keystrokes("enter");
    assert_eq!(urls(&b, cx), ["https://github.com.evil.example/login"]);

    typed(&b, "you", vec![page("https://www.youtube.com/", "YouTube")], cx);
    let (text, _) = field(&b, cx);
    assert_eq!(text, "youtube.com");
    cx.simulate_keystrokes("enter");
    let went = urls(&b, cx)[0].clone();
    assert_eq!(went, "https://www.youtube.com/", "the page from history, exactly");
    assert_eq!(host_of(&went), host_of(&format!("https://{text}")), "the shared helper reads both as one host");
}

#[gpui::test]
fn nothing_a_page_supplied_is_completed(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    open("a.example", cx);
    // A page chose this title and redirected to this address; neither is the user's history.
    b.update(cx, |b, _| {
        let id = b.active_tab().unwrap();
        let tab = b.session.tab_mut(id).unwrap();
        tab.title = "github.com".into();
        tab.url = "https://github.com.evil.example/".into();
    });
    typed(&b, "git", vec![], cx);
    assert_eq!(field(&b, cx), ("git".into(), 3..3));
    assert_eq!(selected(&b, cx), Item::Open("https://www.google.com/search?q=git".into()));
}
