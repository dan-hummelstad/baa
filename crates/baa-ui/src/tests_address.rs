//! The address in the header (PLAN-dia.md §2.2, §5.6) and its loading glow (§2.15).

use std::time::Duration;

use baa_model::Store;
use baa_web::{Dialog, DialogKind, PageEvent};
use gpui::{point, px, Bounds, Entity, Modifiers, Pixels, TestAppContext, VisualTestContext};

use crate::{
    browser::{address_parts, clean_title, host_of, AddressState},
    mock::{MockHost, MockPage},
    Browser,
};

fn settled() -> AddressState {
    AddressState { settled: true, ..Default::default() }
}

#[test]
fn the_host_is_always_host_of_the_url() {
    let long = format!("{}.evil.example", "a".repeat(240));
    let long_url = format!("https://{long}/login");
    for url in ["https://bank.example@evil.test/login", "https://bücher.example/x", long_url.as_str(), "https://a.example:8443/x", "http://a.example/x"] {
        let (host, _) = address_parts(url, "Title", "", settled());
        assert_eq!(host, host_of(url), "{url}");
        let (host, _) = address_parts(url, "Title", "", AddressState { hover: true, ..settled() });
        assert_eq!(host, host_of(url), "{url} under the pointer");
    }
    assert_eq!(address_parts("https://bank.example@evil.test/login", "", "", settled()).0, "evil.test");
    assert_eq!(address_parts("https://bücher.example/x", "", "", settled()).0, "xn--bcher-kva.example");
    assert_eq!(address_parts("https://a.example:8443/x", "", "", settled()).0, "a.example:8443");
}

#[test]
fn the_title_follows_the_host_deeper_in_a_site_and_the_path_under_the_pointer() {
    let docs = "https://docs.github.com/en/get-started?x=1";
    let title = "Get started with GitHub documentation - GitHub Docs";
    let parts = |url: &str, title: &str, site: &str, state| address_parts(url, title, site, state).1;
    assert_eq!(parts(docs, title, "github.com", settled()).as_deref(), Some("Get started with GitHub documentation"));
    let hover = AddressState { hover: true, ..settled() };
    assert_eq!(parts(docs, title, "github.com", hover).as_deref(), Some("/en/get-started?x=1"));
    assert_eq!(parts("https://example.com/", "Example Domain", "example.com", settled()), None, "the host alone at a site's root");
    assert_eq!(parts("https://example.com/?q=1#f", "Example", "example.com", settled()), None);
    assert_eq!(parts("https://example.com/", "Example", "example.com", hover), None);
    assert_eq!(parts("https://example.com/a", "", "example.com", settled()), None);
    assert_eq!(parts("about:blank", "Blank", "", settled()), None);
}

#[test]
fn the_title_goes_whenever_it_could_be_taken_for_something_else() {
    let dropped = [
        ("https://evil.test/login", "paypal.com – Log in", "evil.test", settled()),
        ("https://evil.test/login", "Sign in at https://bank.example", "evil.test", settled()),
        ("https://evil.test/login", "paypal。com", "evil.test", settled()),
        ("https://evil.test/login", "you@bank.example", "evil.test", settled()),
        ("https://evil.test/login", "Log in to evil.test.bank.example", "evil.test", settled()),
        ("https://mail.google.com/mail/u/0", "Inbox - me@gmail.com - Gmail", "google.com", settled()),
        ("http://a.example/x", "Plain", "a.example", settled()),
        ("https://a.example/x", "Error page", "a.example", AddressState::default()),
        ("https://a.example/x", "Plain", "a.example", AddressState { prompt: true, ..settled() }),
    ];
    for (url, title, site, state) in dropped {
        let (host, rest) = address_parts(url, title, site, state);
        assert_eq!((host, rest), (host_of(url), None), "{title:?} on {url}");
    }
    let kept = [
        ("https://docs.github.com/a", "docs.github.com guide", "github.com", "docs.github.com guide"),
        ("https://a.example/x", "Release 2.0.1 notes", "a.example", "Release 2.0.1 notes"),
        ("https://a.example/x", "\u{202E}elaS \u{2066}Big", "a.example", "elaS Big"),
        ("https://a.example/x", "Two\nlines\u{0007}", "a.example", "Twolines"),
    ];
    for (url, title, site, shown) in kept {
        assert_eq!(address_parts(url, title, site, settled()), (host_of(url), Some(shown.into())), "{title:?}");
    }
    let long = "x".repeat(5000);
    assert_eq!(address_parts("https://a.example/x", &long, "a.example", settled()).1.map(|t| t.chars().count()), Some(200));
}

#[test]
fn a_title_loses_the_sites_own_name() {
    for (title, site, clean) in [
        ("Sheep - Wikipedia", "wikipedia.org", "Sheep"),
        ("Get started with GitHub documentation - GitHub Docs", "github.com", "Get started with GitHub documentation"),
        ("Issues · rust-lang/rust · GitHub", "github.com", "Issues · rust-lang/rust"),
        ("GitHub · Build and ship software", "github.com", "Build and ship software"),
        ("GitHub", "github.com", "GitHub"),
        ("GitHub - GitHub", "github.com", "GitHub"),
        ("A title with no separator", "example.com", "A title with no separator"),
        ("News | The Other Paper", "bbc.co.uk", "News | The Other Paper"),
        ("World news | BBC", "bbc.co.uk", "World news"),
    ] {
        assert_eq!(clean_title(title, site), clean, "{title}");
    }
}

fn open<'a>(url: &str, cx: &'a mut TestAppContext) -> (Entity<Browser<MockHost>>, Entity<MockPage>, &'a mut VisualTestContext) {
    cx.update(crate::init);
    let (b, cx) = cx.add_window_view(|window, cx| Browser::new(MockHost::new(cx), Store::open(":memory:").unwrap(), window, cx));
    cx.simulate_keystrokes("secondary-t");
    cx.simulate_input("a.example");
    cx.simulate_keystrokes("enter");
    let p = b.read_with(cx, |b, _| b.pages[&b.active_tab().unwrap()].0.clone());
    go(&p, url, "", cx);
    (b, p, cx)
}

/// The page commits `url` titled `title` (none if empty).
fn go(p: &Entity<MockPage>, url: &str, title: &str, cx: &mut VisualTestContext) {
    p.update(cx, |p, cx| {
        *p.url.borrow_mut() = url.into();
        cx.emit(PageEvent::UrlChanged(url.into()));
        if !title.is_empty() {
            cx.emit(PageEvent::TitleChanged(title.into()));
        }
    });
    settle(cx);
}

fn loading(p: &Entity<MockPage>, on: bool, cx: &mut VisualTestContext) {
    p.update(cx, |p, cx| {
        p.loading.set(on);
        cx.emit(PageEvent::LoadingChanged(on));
    });
    frame(cx);
}

fn frame(cx: &mut VisualTestContext) {
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
}

/// Frames only draw when asked under test: half a second of them, so springs settle.
fn settle(cx: &mut VisualTestContext) {
    for _ in 0..15 {
        cx.executor().advance_clock(Duration::from_millis(33));
        frame(cx);
    }
}

fn bounds(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(selector).unwrap_or_else(|| panic!("{selector} is drawn"))
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let at = bounds(cx, selector).center();
    cx.simulate_click(at, Modifiers::none());
}

fn point_at(cx: &mut VisualTestContext, at: gpui::Point<Pixels>) {
    cx.simulate_mouse_move(at, None, Modifiers::none());
    settle(cx);
}

#[gpui::test]
fn the_address_reads_host_then_title_and_only_the_host_at_the_root(cx: &mut TestAppContext) {
    let (_, p, cx) = open("https://docs.example.com/", cx);
    assert!(cx.debug_bounds("address-host").is_some());
    assert!(cx.debug_bounds("address-title").is_none(), "the host alone at the root");
    go(&p, "https://docs.example.com/guide", "Guide - Example Docs", cx);
    let host = bounds(cx, "address-host");
    let title = bounds(cx, "address-title");
    assert!(title.left() >= host.right() && title.size.width > px(0.), "the title after the host: {host:?} {title:?}");
    let field = bounds(cx, "address");
    assert!(host.left() < field.left() + px(16.), "left-aligned, not centred: {host:?} in {field:?}");
    assert_eq!(field.size.height, px(30.));
}

#[gpui::test]
fn a_new_page_shows_no_title_until_its_own_arrives(cx: &mut TestAppContext) {
    let (_, p, cx) = open("https://a.example/one", cx);
    go(&p, "https://a.example/one", "One", cx);
    assert!(cx.debug_bounds("address-title").is_some());
    loading(&p, true, cx);
    go(&p, "https://a.example/two", "", cx);
    assert!(cx.debug_bounds("address-title").is_none(), "the last page's title is not this one's");
    p.update(cx, |_, cx| cx.emit(PageEvent::TitleChanged("Two".into())));
    settle(cx);
    assert!(cx.debug_bounds("address-title").is_some());
}

#[gpui::test]
fn a_long_host_is_cut_on_the_left_and_leaves_no_room_for_the_title(cx: &mut TestAppContext) {
    let long = format!("{}.evil.example", "a".repeat(600));
    let (_, p, cx) = open(&format!("https://{long}/"), cx);
    go(&p, &format!("https://{long}/login"), "Log in", cx);
    let (host, field) = (bounds(cx, "address-host"), bounds(cx, "address"));
    assert!(host.left() >= field.left() && host.right() <= field.right(), "cut to the field: {host:?} in {field:?}");
    let title = cx.debug_bounds("address-title").map_or(px(0.), |t| t.size.width);
    assert_eq!(title, px(0.), "no room left for the title");
}

#[gpui::test]
fn an_http_page_keeps_its_mark_and_shows_the_host_alone(cx: &mut TestAppContext) {
    let (_, p, cx) = open("http://plain.example/", cx);
    go(&p, "http://plain.example/a", "Plain", cx);
    assert!(cx.debug_bounds("not-secure").is_some());
    assert!(cx.debug_bounds("address-title").is_none());
    let mark = bounds(cx, "not-secure");
    assert!(mark.right() <= bounds(cx, "address-host").left(), "left of the host");
    let middle = bounds(cx, "address").center();
    point_at(cx, middle);
    assert!(cx.debug_bounds("not-secure").is_some(), "the mark never hides");
    go(&p, "https://plain.example/a", "Plain", cx);
    assert!(cx.debug_bounds("not-secure").is_none());
}

fn alert() -> Dialog {
    Dialog {
        id: 1,
        kind: DialogKind::Alert,
        message: "hi".into(),
        default_text: String::new(),
        title: String::new(),
        ok_label: String::new(),
        cancel_label: String::new(),
        check_label: String::new(),
    }
}

#[gpui::test]
fn a_security_prompt_takes_the_title_away(cx: &mut TestAppContext) {
    let (_, p, cx) = open("https://a.example/", cx);
    go(&p, "https://a.example/x", "A page", cx);
    assert!(cx.debug_bounds("address-title").is_some());
    p.update(cx, |_, cx| cx.emit(PageEvent::Dialog(alert())));
    settle(cx);
    assert!(cx.debug_bounds("address-title").is_none());
    assert!(cx.debug_bounds("address-host").is_some());
}

#[gpui::test]
fn under_the_pointer_the_path_and_four_actions_show_and_the_host_stays_put(cx: &mut TestAppContext) {
    let (b, p, cx) = open("https://docs.example.com/", cx);
    // gpui's fades run on the real clock; settled at once, the host's own fade-in is not measured.
    b.update(cx, |_, cx| cx.set_reduce_motion(true));
    go(&p, "https://docs.example.com/guide/start?x=1", "Start - Example Docs", cx);
    let host = bounds(cx, "address-host");
    let actions = ["address-favorite", "address-split", "copy-link", "site-button"];
    assert!(actions.iter().all(|a| cx.debug_bounds(a).is_none()), "no actions at rest");
    let field = bounds(cx, "address");
    point_at(cx, point(field.left() + px(200.), field.center().y));
    assert_eq!(bounds(cx, "address-host"), host, "the host does not move");
    assert!(cx.debug_bounds("address-title").is_none() && cx.debug_bounds("address-path").is_some());
    for a in actions {
        let at = bounds(cx, a);
        assert!(at.right() <= field.right() && at.left() > host.right(), "{a} at the field's end: {at:?}");
    }

    click(cx, "copy-link");
    assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()).as_deref(), Some("https://docs.example.com/guide/start?x=1"));
    click(cx, "address-favorite");
    let zone = b.read_with(cx, |b, _| b.session.tab(b.active_tab().unwrap()).unwrap().zone);
    assert_eq!(zone, baa_model::Zone::Favorite);
    point_at(cx, point(field.left() + px(200.), field.center().y));
    click(cx, "site-button");
    assert_eq!(b.read_with(cx, |b, _| b.popover), Some(crate::prompts::Popover::Site));
    assert!(b.read_with(cx, |b, _| b.bar.is_none()), "an action does not open the bar");

    point_at(cx, point(px(2.), px(400.)));
    cx.executor().advance_clock(crate::browser::COPIED_FOR);
    settle(cx);
    assert!(actions.iter().all(|a| cx.debug_bounds(a).is_none()), "all four go with the pointer");
}

#[gpui::test]
fn the_field_publishes_where_its_text_starts(cx: &mut TestAppContext) {
    let (b, _, cx) = open("https://a.example/", cx);
    let g = b.read_with(cx, |b, _| b.address_geometry.get()).expect("painted");
    assert_eq!(g.field, bounds(cx, "address"));
    assert_eq!(g.text_origin.x, bounds(cx, "address-host").left());
    assert_eq!(g.text_size, px(13.));
}

#[gpui::test]
fn ascii_chrome_frames_the_address(cx: &mut TestAppContext) {
    let (b, p, cx) = open("https://a.example/", cx);
    b.update(cx, |b, cx| {
        b.settings.chrome = baa_model::ChromeStyle::Ascii;
        cx.notify();
    });
    go(&p, "https://a.example/x", "A page", cx);
    assert!(cx.debug_bounds("address-host").is_some() && cx.debug_bounds("address-title").is_some());
    loading(&p, true, cx);
    assert!(cx.debug_bounds("address-glow").is_some(), "the bottom rule fills");
}

#[gpui::test]
fn the_glow_shows_while_a_page_loads_and_fades_out_after(cx: &mut TestAppContext) {
    let (b, p, cx) = open("https://a.example/", cx);
    assert!(cx.debug_bounds("address-glow").is_none());
    loading(&p, true, cx);
    settle(cx);
    assert!(cx.debug_bounds("address-glow").is_some());
    loading(&p, false, cx);
    cx.executor().advance_clock(Duration::from_millis(300));
    frame(cx);
    assert!(cx.debug_bounds("address-glow").is_some(), "still fading");
    assert!(b.read_with(cx, |b, cx| b.glow_frame(cx)).unwrap().alpha < 0.2);
    cx.executor().advance_clock(Duration::from_millis(60));
    frame(cx);
    assert!(cx.debug_bounds("address-glow").is_none(), "gone 350 ms after the load ends");
}

#[gpui::test]
fn a_load_that_ends_early_still_shows_the_whole_sweep(cx: &mut TestAppContext) {
    let (b, p, cx) = open("https://a.example/", cx);
    let glow = |cx: &mut VisualTestContext| b.read_with(cx, |b, cx| b.glow_frame(cx));
    loading(&p, true, cx);
    cx.executor().advance_clock(Duration::from_millis(50));
    loading(&p, false, cx);
    let at50 = glow(cx).expect("still there");
    assert!(at50.progress > 0.5 && at50.progress < 0.9 && at50.alpha == 1., "{at50:?}");
    cx.executor().advance_clock(Duration::from_millis(100));
    frame(cx);
    let at150 = glow(cx).unwrap();
    assert!(at150.progress > at50.progress && at150.alpha == 1., "the sweep goes on: {at150:?}");
    cx.executor().advance_clock(Duration::from_millis(50));
    frame(cx);
    assert_eq!(glow(cx).unwrap().progress, 1.);
    cx.executor().advance_clock(Duration::from_millis(175));
    frame(cx);
    let fading = glow(cx).unwrap().alpha;
    assert!((fading - 0.5).abs() < 0.05, "fading from the end of the sweep: {fading}");
    cx.executor().advance_clock(Duration::from_millis(200));
    frame(cx);
    assert!(glow(cx).is_none());
}

#[gpui::test]
fn reduce_motion_draws_the_line_without_sweep_or_shine(cx: &mut TestAppContext) {
    let (b, p, cx) = open("https://a.example/", cx);
    let glow = |cx: &mut VisualTestContext| b.read_with(cx, |b, cx| b.glow_frame(cx));
    loading(&p, true, cx);
    cx.executor().advance_clock(Duration::from_millis(700));
    frame(cx);
    assert!(glow(cx).unwrap().shine.is_some(), "a shine crosses 450 ms to 1 s in");
    loading(&p, false, cx);
    settle(cx);

    b.update(cx, |_, cx| cx.set_reduce_motion(true));
    loading(&p, true, cx);
    assert_eq!(glow(cx).unwrap().progress, 1., "no sweep");
    cx.executor().advance_clock(Duration::from_millis(700));
    frame(cx);
    assert_eq!(glow(cx).unwrap().shine, None, "no shine");
    loading(&p, false, cx);
    assert!(glow(cx).is_none() && cx.debug_bounds("address-glow").is_none(), "it goes with the load");
}

/// The page answers the bar's latest question about its top colour; older ones are dropped.
fn answer(p: &Entity<MockPage>, value: serde_json::Value, cx: &mut VisualTestContext) {
    let done = p.update(cx, |p, _| std::mem::take(&mut *p.top_colors.borrow_mut()).pop().expect("the bar asked"));
    cx.update(|_, cx| done(Ok(value), cx));
    cx.run_until_parked();
}

fn asked(p: &Entity<MockPage>, cx: &mut VisualTestContext) -> bool {
    p.read_with(cx, |p, _| !p.top_colors.borrow().is_empty())
}

fn shown(b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext) -> Option<[u8; 3]> {
    b.read_with(cx, |b, _| b.top_color.shown)
}

fn fill(b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext) -> Option<gpui::Hsla> {
    b.read_with(cx, |b, cx| b.page_bar(&b.theme(), cx).map(|bar| bar.fill))
}

#[test]
fn only_three_whole_numbers_make_a_colour() {
    use serde_json::json;
    assert_eq!(crate::browser::parse_colour(&json!([0, 128, 255])), Some([0, 128, 255]));
    for bad in [json!("red"), json!([1, 2, 3, 4]), json!([1, 2]), json!([1.5, 2, 3]), json!([-1, 2, 3]), json!([256, 0, 0]), json!({"r": 1}), json!(null), json!(["1", 2, 3])] {
        assert_eq!(crate::browser::parse_colour(&bad), None, "{bad}");
    }
}

#[gpui::test]
fn the_bar_takes_the_pages_colour_and_fades_to_it(cx: &mut TestAppContext) {
    let (b, p, cx) = open("https://a.example/", cx);
    assert!(asked(&p, cx), "the front page is asked");
    assert!(cx.debug_bounds("page-bar").is_none(), "glass until it answers");
    let address = bounds(cx, "address");
    answer(&p, serde_json::json!([200, 30, 30]), cx);
    frame(cx);
    assert_eq!(shown(&b, cx), Some([200, 30, 30]));
    assert!(fill(&b, cx).unwrap().a < 1., "it fades in");
    cx.executor().advance_clock(Duration::from_millis(400));
    frame(cx);
    let colour = fill(&b, cx).unwrap().to_rgb();
    assert!(colour.a == 1. && (colour.r - 200. / 255.).abs() < 0.01 && (colour.g - 30. / 255.).abs() < 0.01, "{colour:?}");
    let bar = bounds(cx, "page-bar");
    assert_eq!(bounds(cx, "address"), address, "nothing moves");
    assert!(bar.top() == px(crate::sidebar::CAPTION_H + crate::browser::INSET) && bar.bottom() == bounds(cx, "header").bottom(), "{bar:?}");
    assert_eq!(p.read_with(cx, |p, _| p.square.get()), 1 | 2, "the page's top corners are the bar's");
    assert!(asked(&p, cx), "and asked again, to hear of the next change");

    answer(&p, serde_json::json!(null), cx);
    cx.executor().advance_clock(Duration::from_millis(400));
    frame(cx);
    assert_eq!(shown(&b, cx), None);
    assert!(cx.debug_bounds("page-bar").is_none(), "none is the Space's glass");
    assert_eq!(p.read_with(cx, |p, _| p.square.get()), 0);
}

#[gpui::test]
fn whatever_else_a_page_answers_is_no_colour(cx: &mut TestAppContext) {
    use serde_json::json;
    let (b, p, cx) = open("https://a.example/", cx);
    for bad in [json!("rgb(1, 2, 3)"), json!([1, 2, 3, 4]), json!([1.5, 2, 3]), json!([-1, 2, 3]), json!({"r": 1, "g": 2, "b": 3})] {
        answer(&p, json!([10, 20, 30]), cx);
        cx.executor().advance_clock(Duration::from_millis(100));
        frame(cx);
        assert_eq!(shown(&b, cx), Some([10, 20, 30]));
        answer(&p, bad.clone(), cx);
        cx.executor().advance_clock(Duration::from_millis(100));
        frame(cx);
        assert_eq!(shown(&b, cx), None, "{bad}");
    }
}

#[gpui::test]
fn a_page_cannot_strobe_the_bar(cx: &mut TestAppContext) {
    let (b, p, cx) = open("https://a.example/", cx);
    let (mut answers, mut changes) = (0, 0);
    let mut last = shown(&b, cx);
    for i in 0..60u8 {
        if asked(&p, cx) {
            answer(&p, serde_json::json!([i * 4, 0, 0]), cx);
            answers += 1;
        }
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
        let now = shown(&b, cx);
        changes += (now != last) as u32;
        last = now;
    }
    assert!((9..=10).contains(&answers), "asked at most ten times a second: {answers} in 0.96 s");
    assert_eq!(changes, answers, "and each answer is taken");

    // A new address is a new question at once, so answers can still come faster than that.
    cx.executor().advance_clock(Duration::from_millis(200));
    cx.run_until_parked();
    let before = shown(&b, cx);
    for (i, colour) in [[0, 10, 0], [0, 20, 0]].into_iter().enumerate() {
        p.update(cx, |p, cx| {
            *p.url.borrow_mut() = format!("https://a.example/{i}");
            cx.emit(PageEvent::UrlChanged(p.url.borrow().clone()));
        });
        frame(cx);
        answer(&p, serde_json::json!(colour), cx);
    }
    assert_eq!(shown(&b, cx), Some([0, 10, 0]), "one is taken");
    assert_ne!(before, shown(&b, cx));
    cx.executor().advance_clock(Duration::from_millis(100));
    cx.run_until_parked();
    assert_eq!(shown(&b, cx), Some([0, 20, 0]), "the last one is taken in the end");
}

#[gpui::test]
fn a_security_prompt_over_a_coloured_bar_keeps_its_own_surface(cx: &mut TestAppContext) {
    let (b, p, cx) = open("https://a.example/", cx);
    go(&p, "https://a.example/x", "A page", cx);
    answer(&p, serde_json::json!([20, 20, 120]), cx);
    settle(cx);
    p.update(cx, |_, cx| {
        cx.emit(PageEvent::PermissionRequested { id: 3, origin: "https://a.example".into(), kinds: vec![baa_web::Permission::Camera] })
    });
    settle(cx);
    let (bar, prompt) = (bounds(cx, "page-bar"), bounds(cx, "perm-allow"));
    assert!(prompt.top() >= bar.bottom(), "the prompt is on the page, not on the bar");
    assert_eq!(shown(&b, cx), Some([20, 20, 120]));
    assert!(cx.debug_bounds("address-title").is_none(), "and the title goes while it shows");
}

#[gpui::test]
fn a_private_window_shows_the_colour_and_keeps_nothing(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let (_, cx) = cx.add_window_view(|window, cx| Browser::new(MockHost::new(cx), Store::open(":memory:").unwrap(), window, cx));
    let (b, pcx) = crate::tests_windows::open(cx, true);
    pcx.simulate_input("a.example");
    pcx.simulate_keystrokes("enter");
    settle(pcx);
    let p = b.read_with(pcx, |b, _| b.pages[&b.active_tab().unwrap()].0.clone());
    answer(&p, serde_json::json!([0, 90, 60]), pcx);
    settle(pcx);
    assert_eq!(shown(&b, pcx), Some([0, 90, 60]));
    assert!(pcx.debug_bounds("page-bar").is_some());
    b.read_with(pcx, |b, _| assert!(b.private && b.store().is_none(), "there is nowhere it could be written"));
}

#[gpui::test]
fn with_the_setting_off_or_in_ascii_the_bar_is_glass(cx: &mut TestAppContext) {
    let (b, p, cx) = open("https://a.example/", cx);
    answer(&p, serde_json::json!([200, 30, 30]), cx);
    settle(cx);
    assert!(cx.debug_bounds("page-bar").is_some());
    b.update(cx, |b, cx| {
        b.settings.page_colors = false;
        cx.notify();
    });
    settle(cx);
    assert!(cx.debug_bounds("page-bar").is_none() && shown(&b, cx).is_none());
    p.update(cx, |p, _| p.top_colors.borrow_mut().clear());
    go(&p, "https://a.example/next", "", cx);
    assert!(!asked(&p, cx), "nor is the page asked");

    b.update(cx, |b, cx| {
        b.settings.page_colors = true;
        b.settings.chrome = baa_model::ChromeStyle::Ascii;
        cx.notify();
    });
    settle(cx);
    assert!(!asked(&p, cx), "ASCII Chrome takes no page colours");
}
