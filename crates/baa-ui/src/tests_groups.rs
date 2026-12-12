//! Folders and groups in the sidebar (PLAN-dia.md Phase 5): the card, its header, the menu,
//! the shimmer while baa names one, and closing and reopening one whole.

use baa_model::{FolderId, Store, TabId};
use gpui::{Bounds, Entity, Modifiers, Pixels, TestAppContext, VisualTestContext};

use crate::{
    actions::*,
    browser::menus::MenuEntry,
    mock::MockHost,
    Browser,
};

type B = Entity<Browser<MockHost>>;

fn browser(cx: &mut TestAppContext) -> (B, &mut VisualTestContext) {
    cx.update(crate::init);
    cx.add_window_view(|window, cx| Browser::new(MockHost::new(cx), Store::open(":memory:").unwrap(), window, cx))
}

/// Three tabs opened from the bar; Today reads c, b, a.
fn three(b: &B, cx: &mut VisualTestContext) -> [TabId; 3] {
    for url in ["a.example", "b.example", "c.example"] {
        cx.simulate_keystrokes("secondary-t");
        cx.simulate_input(url);
        cx.simulate_keystrokes("enter");
    }
    b.read_with(cx, |b, _| {
        let s = b.session();
        let today: Vec<TabId> = s.tabs(s.active_space().unwrap(), baa_model::Zone::Today).map(|t| t.id).collect();
        [today[2], today[1], today[0]]
    })
}

fn group(b: &B, tabs: &[TabId], cx: &mut VisualTestContext) -> FolderId {
    let id = b.update_in(cx, |b, window, cx| {
        let id = b.session.add_group(tabs, "Reading", false).unwrap();
        b.sync(window, cx);
        id
    });
    settle(cx);
    id
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..40 {
        cx.executor().advance_clock(std::time::Duration::from_millis(33));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
}

fn bounds(cx: &mut VisualTestContext, selector: String) -> Option<Bounds<Pixels>> {
    cx.debug_bounds(Box::leak(selector.into_boxed_str()))
}

fn row(cx: &mut VisualTestContext, tab: TabId) -> Option<Bounds<Pixels>> {
    bounds(cx, format!("tab-row:{}", tab.0))
}

fn labels(entries: &[MenuEntry<MockHost>]) -> Vec<String> {
    entries
        .iter()
        .map(|e| match e {
            MenuEntry::Item { label, checked: true, .. } => format!("{label} ✓"),
            MenuEntry::Item { label, .. } => label.clone(),
            MenuEntry::Separator => "---".into(),
            MenuEntry::Submenu(label, _) => format!("{label} ▸"),
        })
        .collect()
}

fn folder_menu(b: &B, id: FolderId, cx: &mut VisualTestContext) -> Vec<String> {
    b.read_with(cx, |b, _| labels(&b.folder_menu(id)))
}

#[gpui::test]
fn a_group_is_a_card_among_todays_tabs_with_its_rows_indented(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let [a, bb, c] = three(&b, cx);
    let g = group(&b, &[bb], cx);
    let card = bounds(cx, format!("folder-card:{}", g.0)).expect("a group draws as a card");
    let (above, inside, below) = (row(cx, c).unwrap(), row(cx, bb).unwrap(), row(cx, a).unwrap());
    assert!(above.bottom() <= card.top() && card.bottom() <= below.top(), "the card stands where its tab stood");
    assert!(card.contains(&inside.center()));
    assert!(inside.left() - above.left() >= gpui::px(16.), "its rows are indented");
    let header = cx.debug_bounds("folder-row").unwrap();
    assert_eq!(f32::from(header.size.height), 42., "a card's header is Dia's 42");
}

#[gpui::test]
fn a_pinned_folder_is_a_row_while_closed_and_a_card_while_open(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let [a, ..] = three(&b, cx);
    let f = b.update_in(cx, |b, window, cx| {
        let f = b.session.add_folder(b.session.active_space().unwrap(), "Pinned");
        b.session.move_to_folder(a, f, 0);
        b.set_folder_open(f, false);
        b.sync(window, cx);
        f
    });
    settle(cx);
    assert_eq!(f32::from(cx.debug_bounds("folder-row").unwrap().size.height), 36., "closed, a row like a tab's");
    b.update(cx, |b, _| b.set_folder_open(f, true));
    settle(cx);
    assert_eq!(f32::from(cx.debug_bounds("folder-row").unwrap().size.height), 42., "open, a card's header");
}

#[gpui::test]
fn the_header_toggles_and_a_closed_group_keeps_its_shown_tab(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let [a, bb, c] = three(&b, cx);
    let g = group(&b, &[bb, a], cx);
    b.update_in(cx, |b, window, cx| b.activate_tab(c, window, cx));
    let header = cx.debug_bounds("folder-row").unwrap().center();
    cx.simulate_click(header, Modifiers::none());
    settle(cx);
    assert!(b.read_with(cx, |b, _| b.session().folder(g).unwrap().collapsed));
    assert!(row(cx, a).is_none() && row(cx, bb).is_none(), "closed, its rows go");
    b.update_in(cx, |b, window, cx| b.activate_tab(a, window, cx));
    settle(cx);
    assert!(row(cx, a).is_some() && row(cx, bb).is_none(), "the shown tab stays under the header");
    // Past the double-click window, so this is a second toggle and not a rename.
    cx.executor().advance_clock(std::time::Duration::from_secs(1));
    cx.simulate_click(header, Modifiers::none());
    settle(cx);
    assert!(row(cx, bb).is_some(), "open again");
}

#[gpui::test]
fn the_close_button_comes_with_the_pointer_and_closes_the_group_with_undo(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let [a, bb, c] = three(&b, cx);
    let g = group(&b, &[bb, a], cx);
    let close = format!("folder-x:{}", g.0);
    assert!(bounds(cx, close.clone()).is_none_or(|x| x.size.width < gpui::px(1.)), "no ✕ at rest");
    let header = cx.debug_bounds("folder-row").unwrap();
    cx.simulate_mouse_move(header.center(), None, Modifiers::none());
    settle(cx);
    let x = bounds(cx, close).expect("the ✕ comes with the pointer");
    assert!(x.right() <= header.right() && x.size.width > gpui::px(19.));
    cx.simulate_click(x.center(), Modifiers::none());
    cx.run_until_parked();
    b.read_with(cx, |b, _| {
        let s = b.session();
        assert!(s.folder(g).is_none() && s.tab(a).is_none() && s.tab(bb).is_none(), "the group goes with its tabs");
        assert_eq!(s.today_entries(s.active_space().unwrap()), [baa_model::Entry::Tab(c)]);
        assert_eq!(b.toast.as_deref(), Some("Group closed"));
    });
    b.update_in(cx, |b, window, cx| b.run_toast_action(window, cx));
    b.read_with(cx, |b, _| {
        let s = b.session();
        assert_eq!(s.folder_tabs(g).map(|t| t.id).collect::<Vec<_>>(), [bb, a], "Undo brings it back whole");
        assert_eq!(s.today_entries(s.active_space().unwrap()), [baa_model::Entry::Tab(c), baa_model::Entry::Folder(g)]);
        assert_eq!(b.active_tab(), Some(c), "and leaves the shown tab shown");
    });
    b.update_in(cx, |b, window, cx| b.close_group(g, window, cx));
    cx.dispatch_action(ReopenClosedTab);
    assert!(b.read_with(cx, |b, _| b.session().folder_tabs(g).count() == 2), "⇧⌘T reopens it whole too");
}

#[gpui::test]
fn a_pinned_folder_has_no_close_button(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let [a, ..] = three(&b, cx);
    let g = group(&b, &[a], cx);
    b.update_in(cx, |b, window, cx| {
        b.session.pin_folder(g);
        b.sync(window, cx);
    });
    settle(cx);
    let header = cx.debug_bounds("folder-row").unwrap().center();
    cx.simulate_mouse_move(header, None, Modifiers::none());
    settle(cx);
    assert!(bounds(cx, format!("folder-x:{}", g.0)).is_none(), "a folder is kept; it goes from its menu");
}

#[gpui::test]
fn a_group_being_named_shimmers_where_the_name_goes(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let [a, bb, _] = three(&b, cx);
    let g = group(&b, &[bb, a], cx);
    let naming = format!("group-naming:{}", g.0);
    assert!(bounds(cx, naming.clone()).is_none());
    b.update(cx, |b, cx| {
        b.naming.insert(g);
        cx.notify();
    });
    settle(cx);
    assert!(bounds(cx, naming.clone()).is_some(), "a bar where the name goes");
    cx.update(|_, cx| cx.set_reduce_motion(true));
    settle(cx);
    assert!(bounds(cx, naming.clone()).is_some(), "still there, still, under Reduce Motion");
    b.update(cx, |b, cx| {
        b.naming.remove(&g);
        b.session.name_auto_folder(g, "Sheep", None);
        cx.notify();
    });
    settle(cx);
    assert!(bounds(cx, naming).is_none(), "the name takes its place");
}

#[gpui::test]
fn one_menu_for_folder_and_group(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let [a, ..] = three(&b, cx);
    let g = group(&b, &[a], cx);
    assert_eq!(
        folder_menu(&b, g, cx),
        [
            "Colour ▸", "---", "Rename Group", "Change Icon…", "Pin", "---", "New Tab in Group", "Separate Tabs",
            "Copy All Links", "---", "Close Group",
        ]
    );
    let colours = b.read_with(cx, |b, _| match b.folder_menu(g).into_iter().next() {
        Some(MenuEntry::Submenu(_, items)) => labels(&items),
        _ => panic!("the colours come first"),
    });
    assert_eq!(colours, ["⚪ None ✓", "🟢 Green", "🔵 Blue", "🟣 Purple", "🟡 Amber", "🩷 Pink", "🔴 Red", "🟠 Orange"]);
    b.update_in(cx, |b, window, cx| {
        let Some(MenuEntry::Submenu(_, items)) = b.folder_menu(g).into_iter().next() else { panic!() };
        let Some(MenuEntry::Item { run, .. }) = items.into_iter().nth(6) else { panic!() };
        run(b, window, cx);
    });
    assert_eq!(b.read_with(cx, |b, _| b.session().folder(g).unwrap().color), Some(6), "Red");

    b.update(cx, |b, _| b.session.pin_folder(g));
    let pinned = folder_menu(&b, g, cx);
    assert!(pinned.contains(&"Unpin".into()) && pinned.contains(&"New Subfolder".into()));
    assert_eq!(pinned.last().map(String::as_str), Some("Delete Folder"));
    assert!(pinned.contains(&"Rename Folder".into()) && pinned.contains(&"New Tab in Folder".into()));
}

#[gpui::test]
fn a_new_tab_in_a_group_lands_at_its_end_and_only_from_its_own_bar(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let [a, bb, _] = three(&b, cx);
    let g = group(&b, &[bb, a], cx);
    b.update_in(cx, |b, window, cx| b.activate_tab(a, window, cx));
    cx.dispatch_action(NewTabInGroup);
    cx.simulate_input("d.example");
    cx.simulate_keystrokes("enter");
    let d = b.read_with(cx, |b, _| b.active_tab().unwrap());
    assert_eq!(b.read_with(cx, |b, _| b.session().folder_tabs(g).map(|t| t.id).collect::<Vec<_>>()), [bb, a, d]);
    cx.simulate_keystrokes("secondary-t");
    cx.simulate_input("e.example");
    cx.simulate_keystrokes("enter");
    b.read_with(cx, |b, _| {
        let s = b.session();
        let e = b.active_tab().unwrap();
        assert_eq!(s.tab(e).unwrap().folder, None, "⌘T's bar opens a loose tab");
        assert_eq!(s.today_entries(s.active_space().unwrap())[0], baa_model::Entry::Tab(e));
    });
}

#[gpui::test]
fn change_icon_gives_the_group_an_emoji_and_makes_it_the_users(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let [a, bb, _] = three(&b, cx);
    let g = b.update(cx, |b, _| b.session.add_group(&[bb, a], "Auto", true).unwrap());
    b.update_in(cx, |b, window, cx| b.open_folder_icon_picker(g, gpui::point(gpui::px(40.), gpui::px(200.)), window, cx));
    cx.run_until_parked();
    cx.simulate_input("sheep");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    b.read_with(cx, |b, _| {
        let f = b.session().folder(g).unwrap();
        assert_eq!(f.icon.as_deref(), Some("🐑"));
        assert!(!f.auto, "an icon the user picked is theirs");
    });
}

#[gpui::test]
fn ascii_chrome_draws_a_group_as_a_framed_box(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let [a, bb, _] = three(&b, cx);
    b.update(cx, |b, _| b.settings.chrome = baa_model::ChromeStyle::Ascii);
    let g = group(&b, &[bb, a], cx);
    assert!(bounds(cx, format!("folder-card:{}", g.0)).is_none(), "no glass card");
    let (header, rows) = (cx.debug_bounds("folder-row").unwrap(), cx.debug_bounds("folder-rows").unwrap());
    assert!(header.bottom() <= rows.top(), "the name in the top rule, the rows in the box under it");
    assert_eq!(f32::from(header.size.height), 24., "one line");
}
