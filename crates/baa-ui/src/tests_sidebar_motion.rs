//! The sidebar in motion: the hover card, dragging, the flyout (PLAN-dia.md Phases 7 and 8).

use std::time::Duration;

use baa_model::{Entry, FolderId, Store, TabId, Zone};
use baa_web::{Dialog, DialogKind, PageEvent};
use gpui::{point, px, Bounds, Entity, Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext};

use crate::{mock::MockHost, sidebar::hover_card::DELAY, Browser};

fn browser(cx: &mut TestAppContext) -> (Entity<Browser<MockHost>>, &mut VisualTestContext) {
    cx.update(crate::init);
    cx.add_window_view(|window, cx| Browser::new(MockHost::new(cx), Store::open(":memory:").unwrap(), window, cx))
}

/// Opens a tab per site; the Today tabs, newest first.
fn open(b: &Entity<Browser<MockHost>>, sites: &[&str], cx: &mut VisualTestContext) -> Vec<TabId> {
    for site in sites {
        cx.simulate_keystrokes("secondary-t");
        cx.simulate_input(site);
        cx.simulate_keystrokes("enter");
    }
    settle(cx);
    b.read_with(cx, |b, _| b.session().tabs(b.session().active_space().unwrap(), Zone::Today).map(|t| t.id).collect())
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..40 {
        wait(cx, 33);
    }
}

fn wait(cx: &mut VisualTestContext, ms: u64) {
    cx.executor().advance_clock(Duration::from_millis(ms));
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
}

fn selector(prefix: &str, id: TabId) -> &'static str {
    Box::leak(format!("{prefix}{}", id.0).into_boxed_str())
}

fn row_of(cx: &mut VisualTestContext, tab: TabId) -> Bounds<Pixels> {
    cx.debug_bounds(selector("tab-row:", tab)).unwrap_or_else(|| panic!("no row for {tab:?}"))
}

fn card(cx: &mut VisualTestContext) -> Option<Bounds<Pixels>> {
    cx.debug_bounds("hover-card")
}

/// The card shows `tab`: its own actions are drawn.
fn shows(cx: &mut VisualTestContext, tab: TabId) -> bool {
    cx.debug_bounds(selector("card-copy-", tab)).is_some()
}

fn rest_on(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.run_until_parked();
}

/// Rests on `tab`'s row until its card is up and still.
fn card_for(cx: &mut VisualTestContext, tab: TabId) -> Bounds<Pixels> {
    let at = row_of(cx, tab).center();
    rest_on(cx, at);
    wait(cx, DELAY.as_millis() as u64 + 10);
    settle(cx);
    card(cx).expect("the card is up")
}

#[gpui::test]
fn the_card_waits_then_shows_beside_its_row_over_the_page(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let tabs = open(&b, &["a.example", "b.example"], cx);
    let row = row_of(cx, tabs[1]);
    rest_on(cx, row.center());
    wait(cx, DELAY.as_millis() as u64 - 100);
    assert!(card(cx).is_none(), "not before the delay");
    wait(cx, 110);
    settle(cx);
    let card = card(cx).expect("up after the delay");
    assert!(shows(cx, tabs[1]));
    let page = b.read_with(cx, |b, _| b.page_area.get());
    assert!(card.left() >= page.left() && card.left() <= page.left() + px(12.), "past the sidebar, on the page: {card:?} {page:?}");
    assert!((card.top() - row.top()).abs() < px(1.), "level with the row: {card:?} {row:?}");
}

#[gpui::test]
fn from_row_to_row_it_follows_without_a_second_wait(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let tabs = open(&b, &["a.example", "b.example", "c.example"], cx);
    let first = card_for(cx, tabs[0]);
    let next = row_of(cx, tabs[1]);
    rest_on(cx, next.center());
    assert!(shows(cx, tabs[1]), "at once, no delay");
    settle(cx);
    let moved = card(cx).unwrap();
    assert!(!shows(cx, tabs[0]), "the first tab's face has faded out");
    assert!((moved.top() - next.top()).abs() < px(1.) && moved.top() > first.top(), "it glided down to the row: {first:?} {moved:?} {next:?}");
}

#[gpui::test]
fn it_stays_while_the_pointer_heads_for_it_and_goes_when_the_pointer_leaves_both(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let tabs = open(&b, &["a.example", "b.example"], cx);
    let up = card_for(cx, tabs[1]);
    let row = row_of(cx, tabs[1]);
    rest_on(cx, point(row.right() - px(2.), row.center().y));
    // Off the row and onto the page, on the way to the card.
    rest_on(cx, point(up.left() - px(2.), up.center().y));
    assert!(shows(cx, tabs[1]), "on its way");
    rest_on(cx, up.center());
    wait(cx, 400);
    assert!(shows(cx, tabs[1]), "over the card it stays");
    rest_on(cx, point(up.right() + px(200.), up.bottom() + px(200.)));
    settle(cx);
    assert!(card(cx).is_none(), "gone with the pointer");
}

#[gpui::test]
fn the_host_is_whole_or_cut_on_the_left_inside_the_card(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let tabs = open(&b, &["a.example", "b.example"], cx);
    let long = format!("{}.evil.example", "a".repeat(400));
    b.update(cx, |b, _| b.session.tab_mut(tabs[1]).unwrap().url = format!("https://bank.example@{long}/login"));
    let card = card_for(cx, tabs[1]);
    let host = cx.debug_bounds("hover-card-host").unwrap();
    assert!(host.left() >= card.left() && host.right() <= card.right(), "cut to the card: {host:?} in {card:?}");
}

#[test]
fn the_card_text_is_the_real_host_and_the_title_without_tricks() {
    let (title, host) = crate::sidebar::hover_card::card_text("Sign in\u{202E}moc.knab\n\u{0007}", "https://bank.example:pw@www.evil.example:8443/x");
    assert_eq!(host, "evil.example:8443");
    assert_eq!(title, "Sign inmoc.knab");
}

#[test]
fn the_path_to_the_card_is_the_wedge_from_where_the_pointer_left() {
    use crate::sidebar::hover_card::toward;
    let card = Bounds::new(point(px(300.), px(100.)), gpui::size(px(260.), px(116.)));
    let from = point(px(250.), px(110.));
    assert!(toward(from, point(px(290.), px(150.)), card), "diagonally down to it");
    assert!(toward(from, point(px(270.), px(112.)), card), "straight across");
    assert!(!toward(from, point(px(250.), px(150.)), card), "straight down is to the next row");
    assert!(!toward(from, point(px(240.), px(110.)), card), "back into the sidebar");
    assert!(!toward(from, point(px(260.), px(200.)), card), "steeper than the card's corner");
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
fn a_prompt_hides_it_at_once(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let tabs = open(&b, &["a.example", "b.example"], cx);
    card_for(cx, tabs[1]);
    let page = b.read_with(cx, |b, _| b.pages[&tabs[0]].0.clone());
    page.update(cx, |_, cx| cx.emit(PageEvent::Dialog(alert())));
    cx.run_until_parked();
    assert!(card(cx).is_none(), "not beside a dialog");
    let at = row_of(cx, tabs[0]).center();
    rest_on(cx, at);
    wait(cx, DELAY.as_millis() as u64 + 10);
    assert!(card(cx).is_none(), "nor shown while one is up");
}

#[gpui::test]
fn a_drag_hides_it_at_once(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let tabs = open(&b, &["a.example", "b.example"], cx);
    card_for(cx, tabs[1]);
    let start = row_of(cx, tabs[1]).center();
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(start + point(px(0.), px(8.)), MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert!(card(cx).is_none());
}

#[gpui::test]
fn its_actions_do_what_the_menu_does(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let tabs = open(&b, &["a.example", "b.example"], cx);
    let zone = |b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext| b.read_with(cx, |b, _| b.session().tab(tabs[1]).unwrap().zone);
    card_for(cx, tabs[1]);
    let click = |cx: &mut VisualTestContext, prefix: &str| {
        let at = cx.debug_bounds(selector(prefix, tabs[1])).unwrap_or_else(|| panic!("{prefix} is drawn")).center();
        cx.simulate_click(at, Modifiers::none());
        settle(cx);
    };
    click(cx, "card-copy-");
    let url = b.read_with(cx, |b, _| b.session().tab(tabs[1]).unwrap().url.clone());
    assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()), Some(url));
    click(cx, "card-pin-");
    assert_eq!(zone(&b, cx), Zone::Pinned);
    assert!(card(cx).is_some(), "it holds still under the pointer");
    assert!(cx.debug_bounds(selector("card-home-", tabs[1])).is_some(), "a pinned tab's first action goes back to its page");
    click(cx, "card-favorite-");
    assert_eq!(zone(&b, cx), Zone::Favorite);
}

/// Presses on `tab`'s row and drags it to `to`, without letting go.
fn drag_to(cx: &mut VisualTestContext, tab: TabId, to: Point<Pixels>) {
    let start = row_of(cx, tab).center();
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    for at in [start + point(px(0.), px(8.)), to, to] {
        cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
    }
}

#[gpui::test]
fn over_the_page_two_dashed_cards_offer_a_split_and_the_one_under_the_pointer_lights(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let tabs = open(&b, &["a.example", "b.example"], cx);
    let area = b.read_with(cx, |b, _| b.page_area.get());
    let lit = |b: &Entity<Browser<MockHost>>, left: bool, cx: &mut VisualTestContext| {
        b.read_with(cx, |b, _| b.motion.target(("split-card", left as u64), crate::motion::Feel::Hover).unwrap_or(0.))
    };
    let left = area.origin + point(area.size.width / 4., area.size.height / 2.);
    drag_to(cx, tabs[1], left);
    settle(cx);
    let (l, r) = (cx.debug_bounds("split-card-left").unwrap(), cx.debug_bounds("split-card-right").unwrap());
    assert!(l.left() - area.left() < px(20.) && area.right() - r.right() < px(20.), "at the page's edges: {l:?} {r:?} {area:?}");
    assert!((l.center().y - area.center().y).abs() < px(2.), "halfway down");
    assert_eq!((lit(&b, true, cx), lit(&b, false, cx)), (1., 0.));
    let right = area.origin + point(area.size.width * 0.75, area.size.height / 2.);
    cx.simulate_mouse_move(right, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!((lit(&b, true, cx), lit(&b, false, cx)), (0., 1.));
    cx.simulate_mouse_up(right, MouseButton::Left, Modifiers::none());
    settle(cx);
    assert!(cx.debug_bounds("split-drop").is_none());
    b.read_with(cx, |b, _| {
        let s = b.session();
        assert_eq!(s.shown_split(s.active_space().unwrap()).unwrap().tabs().last(), Some(tabs[1]), "on the right");
    });
}

fn today(b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext) -> Vec<TabId> {
    b.read_with(cx, |b, _| b.session().tabs(b.session().active_space().unwrap(), Zone::Today).map(|t| t.id).collect())
}

/// A point in the lower half of `r`: the place after that row.
fn lower(r: Bounds<Pixels>) -> Point<Pixels> {
    r.center() + point(px(0.), r.size.height / 4.)
}

#[gpui::test]
fn rows_travel_to_make_room_for_the_gap_and_jump_under_reduce_motion(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let tabs = open(&b, &["a.example", "b.example", "c.example"], cx);
    let (top, mid, last) = (row_of(cx, tabs[0]), row_of(cx, tabs[1]), row_of(cx, tabs[2]));
    drag_to(cx, tabs[0], top.center());
    cx.simulate_mouse_move(lower(last), MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    wait(cx, 16);
    let between = row_of(cx, tabs[1]);
    assert!(between.top() < mid.top() && between.top() > top.top(), "on its way up: {between:?} from {mid:?}");
    settle(cx);
    assert!((row_of(cx, tabs[1]).top() - top.top()).abs() < px(1.), "in the place the dragged row left");
    cx.simulate_mouse_up(lower(last), MouseButton::Left, Modifiers::none());
    settle(cx);
    assert_eq!(today(&b, cx), [tabs[1], tabs[2], tabs[0]]);

    cx.update(|_, cx| cx.set_reduce_motion(true));
    let order = today(&b, cx);
    let first = row_of(cx, order[0]);
    drag_to(cx, order[0], first.center());
    let end = lower(row_of(cx, order[2]));
    cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    wait(cx, 16);
    assert!((row_of(cx, order[1]).top() - first.top()).abs() < px(1.), "under Reduce Motion it jumps");
}

#[gpui::test]
fn over_the_favourites_the_gap_is_a_tile_and_the_tiles_make_room(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let tabs = open(&b, &["a.example", "b.example", "c.example"], cx);
    b.update_in(cx, |b, window, cx| {
        let space = b.session.active_space().unwrap();
        for tab in &tabs[1..] {
            b.session.move_tab(*tab, space, Zone::Favorite, usize::MAX);
        }
        b.sync(window, cx);
    });
    settle(cx);
    let first = cx.debug_bounds("favorite-0").unwrap();
    drag_to(cx, tabs[0], first.center() - point(first.size.width / 4., px(0.)));
    settle(cx);
    let gap = cx.debug_bounds("drop-gap").expect("a gap among the tiles");
    assert!((gap.size.height - first.size.height).abs() < px(1.), "tile-shaped: {gap:?}");
    let now = cx.debug_bounds("favorite-0").unwrap();
    assert!(gap.left() < now.left(), "before the first tile: {gap:?} {now:?}");
    assert!(now.size.width < first.size.width, "the tiles narrowed to make room");
    cx.simulate_mouse_up(gap.center(), MouseButton::Left, Modifiers::none());
    settle(cx);
    let favorites = b.read_with(cx, |b, _| {
        b.session().tabs(b.session().active_space().unwrap(), Zone::Favorite).map(|t| t.id).collect::<Vec<_>>()
    });
    assert_eq!(favorites, [tabs[0], tabs[1], tabs[2]]);
}

#[gpui::test]
fn the_preview_leans_with_the_pointer_and_rights_itself(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let tabs = open(&b, &["a.example", "b.example"], cx);
    let start = row_of(cx, tabs[0]).center();
    drag_to(cx, tabs[0], start);
    let lean = |b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext| {
        b.read_with(cx, |b, _| b.motion.target(("drag-lean", 0), crate::motion::Feel::Springy).unwrap_or(0.))
    };
    cx.executor().advance_clock(Duration::from_millis(16));
    cx.simulate_mouse_move(start + point(px(30.), px(0.)), MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert!(lean(&b, cx) > 0.5, "leaning right with the pointer: {}", lean(&b, cx));
    settle(cx);
    assert_eq!(lean(&b, cx), 0., "upright once the pointer stops");
}

#[gpui::test]
fn in_today_the_gap_counts_groups_as_places(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let tabs = open(&b, &["a.example", "b.example", "c.example", "d.example"], cx);
    let group = b.update_in(cx, |b, window, cx| {
        let g = b.session.add_group(&[tabs[1], tabs[2]], "Group", false).unwrap();
        b.sync(window, cx);
        g
    });
    settle(cx);
    let entries = |b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext| {
        b.read_with(cx, |b, _| b.session().today_entries(b.session().active_space().unwrap()))
    };
    assert_eq!(entries(&b, cx), [Entry::Tab(tabs[0]), Entry::Folder(group), Entry::Tab(tabs[3])]);
    let at = lower(row_of(cx, tabs[0]));
    drag_to(cx, tabs[3], at);
    settle(cx);
    let gap = cx.debug_bounds("drop-gap").expect("a gap");
    assert!(gap.top() >= row_of(cx, tabs[0]).bottom(), "under the first tab, above the group");
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    settle(cx);
    assert_eq!(entries(&b, cx), [Entry::Tab(tabs[0]), Entry::Tab(tabs[3]), Entry::Folder(group)]);
}

#[gpui::test]
fn a_closed_group_flies_out_its_tabs_and_a_click_shows_one(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let tabs = open(&b, &["a.example", "b.example", "c.example"], cx);
    let group = b.update_in(cx, |b, window, cx| {
        let g = b.session.add_group(&[tabs[1], tabs[2]], "Reading", false).unwrap();
        b.activate_tab(tabs[0], window, cx);
        b.session.folder_mut(g).unwrap().collapsed = true;
        b.sync(window, cx);
        g
    });
    settle(cx);
    let header = cx.debug_bounds(selector("folder-card:", baa_model::TabId(group.0))).expect("the group's card").top();
    let at = point(px(60.), header + px(18.));
    rest_on(cx, at);
    assert!(card(cx).is_none(), "it waits");
    wait(cx, DELAY.as_millis() as u64 + 10);
    settle(cx);
    let flyout = card(cx).expect("the flyout");
    assert!(flyout.left() > row_of(cx, tabs[0]).right(), "beside the sidebar");
    for tab in &tabs[1..] {
        assert!(cx.debug_bounds(selector("flyout-row-", *tab)).is_some(), "lists {tab:?}");
    }
    assert!(cx.debug_bounds(selector("flyout-row-", tabs[0])).is_none(), "only its own tabs");
    let row = cx.debug_bounds(selector("flyout-row-", tabs[2])).unwrap().center();
    // Along the wedge to the card, then onto it: it stays.
    rest_on(cx, point(px(f32::from(flyout.left()) - 4.), row.y));
    rest_on(cx, row);
    settle(cx);
    assert!(card(cx).is_some());
    cx.simulate_click(row, Modifiers::none());
    settle(cx);
    assert_eq!(b.read_with(cx, |b, _| b.active_tab()), Some(tabs[2]));
}

#[gpui::test]
fn dragged_into_a_group_the_gap_takes_its_indent_and_the_tab_joins(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let tabs = open(&b, &["a.example", "b.example", "c.example"], cx);
    let group = b.update_in(cx, |b, window, cx| {
        let g = b.session.add_group(&[tabs[1], tabs[2]], "Reading", false).unwrap();
        b.sync(window, cx);
        g
    });
    settle(cx);
    let loose = row_of(cx, tabs[0]);
    let card_h = cx.debug_bounds(selector("folder-card:", TabId(group.0))).unwrap().size.height;
    let at = lower(row_of(cx, tabs[1]));
    drag_to(cx, tabs[0], at);
    settle(cx);
    let gap = cx.debug_bounds("drop-gap").expect("a gap");
    assert!(gap.left() > loose.left(), "indented as the group's rows are: {gap:?} {loose:?}");
    let grown = cx.debug_bounds(selector("folder-card:", TabId(group.0))).unwrap().size.height;
    assert!(grown > card_h, "the card grows to hold it: {grown} {card_h}");
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    settle(cx);
    let members = b.read_with(cx, |b, _| b.session().folder_tabs(group).map(|t| t.id).collect::<Vec<_>>());
    assert_eq!(members, [tabs[1], tabs[0], tabs[2]]);
}

fn card_of(cx: &mut VisualTestContext, folder: FolderId) -> Bounds<Pixels> {
    cx.debug_bounds(selector("folder-card:", TabId(folder.0))).unwrap_or_else(|| panic!("no card for {folder:?}"))
}

fn header_of(cx: &mut VisualTestContext, folder: FolderId) -> Point<Pixels> {
    let card = card_of(cx, folder);
    point(card.left() + px(40.), card.top() + px(18.))
}

/// Presses on `folder`'s header and drags it to `to`, without letting go.
fn drag_folder(cx: &mut VisualTestContext, folder: FolderId, to: Point<Pixels>) {
    let from = header_of(cx, folder);
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    for at in [from + point(px(0.), px(8.)), to, to] {
        cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
    }
}

/// Today d, a group of c and b, a; and the group.
fn with_group(b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext) -> (Vec<TabId>, FolderId) {
    let tabs = open(b, &["a.example", "b.example", "c.example", "d.example"], cx);
    let group = b.update_in(cx, |b, window, cx| {
        let g = b.session.add_group(&[tabs[1], tabs[2]], "Reading", true).unwrap();
        b.sync(window, cx);
        g
    });
    settle(cx);
    (tabs, group)
}

fn entries(b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext) -> Vec<Entry> {
    b.read_with(cx, |b, _| b.session().today_entries(b.session().active_space().unwrap()))
}

#[gpui::test]
fn a_group_dragged_below_a_tab_lands_there_with_its_tabs(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let (tabs, group) = with_group(&b, cx);
    assert_eq!(entries(&b, cx), [Entry::Tab(tabs[0]), Entry::Folder(group), Entry::Tab(tabs[3])]);
    let card = card_of(cx, group);
    let at = lower(row_of(cx, tabs[3]));
    drag_folder(cx, group, at);
    settle(cx);
    let gap = cx.debug_bounds("drop-gap").expect("a gap");
    assert!((gap.size.height - card.size.height).abs() < px(1.), "the card's height: {gap:?} {card:?}");
    assert!(gap.top() >= row_of(cx, tabs[3]).bottom(), "under the last tab");
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    settle(cx);
    assert_eq!(entries(&b, cx), [Entry::Tab(tabs[0]), Entry::Tab(tabs[3]), Entry::Folder(group)]);
    let members = b.read_with(cx, |b, _| b.session().folder_tabs(group).map(|t| t.id).collect::<Vec<_>>());
    assert_eq!(members, [tabs[1], tabs[2]], "with its tabs, and still a group baa made");
    assert!(b.read_with(cx, |b, _| b.session().folder(group).unwrap().auto));
    assert!(!b.read_with(cx, |b, _| b.session().folder(group).unwrap().collapsed), "a drag is not a click");
}

#[gpui::test]
fn a_group_dragged_to_the_pinned_section_is_a_pinned_folder(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let (tabs, group) = with_group(&b, cx);
    let rule = cx.debug_bounds("today-rule").unwrap().center();
    drag_folder(cx, group, rule);
    settle(cx);
    let now = cx.debug_bounds("today-rule").unwrap();
    assert!(cx.debug_bounds("drop-gap").unwrap().bottom() <= now.top(), "the gap is in the pinned section");
    cx.simulate_mouse_up(rule, MouseButton::Left, Modifiers::none());
    settle(cx);
    b.read_with(cx, |b, _| {
        let f = b.session().folder(group).unwrap();
        assert!(f.pinned && !f.auto);
        assert_eq!(b.session().tab(tabs[1]).unwrap().zone, Zone::Pinned);
    });
    assert_eq!(entries(&b, cx), [Entry::Tab(tabs[0]), Entry::Tab(tabs[3])]);
    // And back: dropped on Today's New Tab row it is a group at the top of Today.
    let new_tab = cx.debug_bounds("new-tab").unwrap().center();
    drag_folder(cx, group, new_tab);
    cx.simulate_mouse_up(new_tab, MouseButton::Left, Modifiers::none());
    settle(cx);
    assert_eq!(entries(&b, cx), [Entry::Folder(group), Entry::Tab(tabs[0]), Entry::Tab(tabs[3])]);
    assert!(!b.read_with(cx, |b, _| b.session().folder(group).unwrap().pinned));
}

#[gpui::test]
fn a_group_never_lands_inside_another(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let (tabs, first) = with_group(&b, cx);
    let second = b.update_in(cx, |b, window, cx| {
        let g = b.session.add_group(&[tabs[0], tabs[3]], "Other", false).unwrap();
        b.sync(window, cx);
        g
    });
    settle(cx);
    let order = entries(&b, cx);
    let inner = cx.debug_bounds(selector("tab-row:", tabs[1])).unwrap();
    drag_folder(cx, second, inner.center());
    settle(cx);
    let gap = cx.debug_bounds("drop-gap").expect("a gap");
    let card = card_of(cx, first);
    assert!(gap.bottom() <= card.top() || gap.top() >= card.bottom(), "outside the card: {gap:?} {card:?}");
    assert!((gap.left() - card.left()).abs() < px(1.), "at Today's indent");
    cx.simulate_mouse_up(inner.center(), MouseButton::Left, Modifiers::none());
    settle(cx);
    b.read_with(cx, |b, _| {
        assert_eq!(b.session().folder(second).unwrap().parent, None);
        assert_eq!(b.session().folder_tabs(first).map(|t| t.id).collect::<Vec<_>>(), [tabs[1], tabs[2]]);
    });
    let now = entries(&b, cx);
    assert_eq!(now.len(), order.len(), "still two groups side by side: {now:?}");
}

#[gpui::test]
fn a_click_on_the_header_still_folds_it(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let (_, group) = with_group(&b, cx);
    let collapsed = |b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext| b.read_with(cx, |b, _| b.session().folder(group).unwrap().collapsed);
    let was = collapsed(&b, cx);
    let at = header_of(cx, group);
    cx.simulate_click(at, Modifiers::none());
    settle(cx);
    assert_eq!(collapsed(&b, cx), !was);
    assert!(cx.debug_bounds("drop-gap").is_none());
}

#[gpui::test]
fn the_cards_frame_glides_to_its_new_height_with_the_rows(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let (tabs, group) = with_group(&b, cx);
    let before = card_of(cx, group).size.height;
    let at = lower(row_of(cx, tabs[1]));
    drag_to(cx, tabs[0], at);
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    wait(cx, 16);
    let frame = cx.debug_bounds(selector("folder-frame:", TabId(group.0))).expect("a frame on its way");
    let grown = card_of(cx, group).size.height;
    assert!(frame.size.height > before - px(1.) && frame.size.height < grown, "{before} < {frame:?} < {grown}");
    settle(cx);
    assert!(cx.debug_bounds(selector("folder-frame:", TabId(group.0))).is_none(), "settled, the card is its own frame");
    let _ = b;
}

/// A row that leaves the sidebar reports no leave, and the card must not stay for it.
#[gpui::test]
fn the_card_goes_with_what_it_is_about(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let tabs = open(&b, &["a.example", "b.example"], cx);
    card_for(cx, tabs[1]);
    b.update_in(cx, |b, window, cx| b.close_tab_id(tabs[1], window, cx));
    settle(cx);
    assert!(card(cx).is_none(), "its tab closed");

    let (_, group) = with_group(&b, cx);
    b.update_in(cx, |b, window, cx| {
        b.session.folder_mut(group).unwrap().collapsed = true;
        b.sync(window, cx);
    });
    settle(cx);
    let at = header_of(cx, group);
    rest_on(cx, at);
    wait(cx, DELAY.as_millis() as u64 + 10);
    settle(cx);
    assert!(card(cx).is_some(), "the flyout");
    cx.simulate_click(at, Modifiers::none());
    settle(cx);
    assert!(card(cx).is_none(), "its folder opened");
}

#[gpui::test]
fn the_flyouts_first_row_opens_a_new_tab_in_the_group(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let (tabs, group) = with_group(&b, cx);
    b.update_in(cx, |b, window, cx| {
        b.activate_tab(tabs[0], window, cx);
        b.session.folder_mut(group).unwrap().collapsed = true;
        b.sync(window, cx);
    });
    settle(cx);
    let at = header_of(cx, group);
    rest_on(cx, at);
    wait(cx, DELAY.as_millis() as u64 + 10);
    settle(cx);
    let new_tab = cx.debug_bounds("flyout-new-tab").expect("New Tab first");
    let first = cx.debug_bounds(selector("flyout-row-", tabs[1])).unwrap();
    assert!(new_tab.bottom() <= first.top());
    cx.simulate_click(new_tab.center(), Modifiers::none());
    cx.run_until_parked();
    assert_eq!(b.read_with(cx, |b, _| b.bar.as_ref().and_then(|bar| bar.group)), Some(group));
}

#[gpui::test]
fn a_splits_first_cell_moves_the_split_and_another_cell_pulls_its_tab_out(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let tabs = open(&b, &["a.example", "b.example", "c.example", "d.example"], cx);
    let (d, c, b_tab, a) = (tabs[0], tabs[1], tabs[2], tabs[3]);
    b.update_in(cx, |b, window, cx| b.drop_in_split(c, false, window, cx));
    settle(cx);
    let split = |b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext| {
        b.read_with(cx, |b, _| b.session().spaces()[0].split.as_ref().map(|s| s.tabs().collect::<Vec<_>>()))
    };
    assert_eq!(split(&b, cx), Some(vec![d, c]));
    assert_eq!(row_of(cx, d).top(), row_of(cx, c).top(), "one row, two cells");

    let to = lower(row_of(cx, b_tab));
    drag_to(cx, d, to);
    settle(cx);
    assert!(cx.debug_bounds(selector("tab-row:", c)).is_none(), "the whole row is picked up with its first cell");
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    settle(cx);
    assert_eq!(split(&b, cx), Some(vec![d, c]), "the split is whole");
    assert_eq!(today(&b, cx), [c, b_tab, d, a]);
    assert!(row_of(cx, d).top() > row_of(cx, b_tab).top() && row_of(cx, d).top() == row_of(cx, c).top(), "its row is under b now");

    let to = lower(row_of(cx, a));
    drag_to(cx, c, to);
    settle(cx);
    assert!(cx.debug_bounds(selector("tab-row:", d)).is_some(), "the first cell stays where it is");
    assert!(cx.debug_bounds(selector("tab-row:", c)).is_none(), "the other cell is picked up alone");
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    settle(cx);
    assert_eq!(split(&b, cx), None, "pulled out, it leaves the split, which is over at one pane");
    assert_eq!(today(&b, cx), [b_tab, d, a, c]);
    assert!(row_of(cx, c).top() > row_of(cx, a).top(), "a row of its own, where it was dropped");
}
