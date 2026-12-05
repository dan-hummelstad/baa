//! The Fold's Downloads and Archived Tabs: keys, menus, Undo and restoring.

use baa_model::{DownloadRecord, Store, TabId};
use gpui::{Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext};

use crate::{
    actions::{ShowArchive, ShowDownloads},
    browser::MenuKind,
    library::{Kind, Section},
    mock::MockHost,
    Browser,
};

type B = Entity<Browser<MockHost>>;

fn browser(cx: &mut TestAppContext) -> (B, &mut VisualTestContext) {
    cx.update(crate::init);
    cx.add_window_view(|window, cx| Browser::new(MockHost::new(cx), Store::open(":memory:").unwrap(), window, cx))
}

fn record(path: &str, finished_at: i64) -> DownloadRecord {
    DownloadRecord { path: path.into(), url: format!("https://a.example{path}"), bytes: 1, finished_at }
}

/// The Fold on Downloads with these finished downloads, newest first.
fn downloads<'a>(cx: &'a mut TestAppContext, paths: &[&str]) -> (B, &'a mut VisualTestContext) {
    let (b, cx) = browser(cx);
    b.update(cx, |b, _| {
        for (i, p) in paths.iter().enumerate() {
            let r = record(p, 100 - i as i64);
            b.store().unwrap().record_download(&r).unwrap();
            b.saved_downloads.push(r);
        }
    });
    cx.dispatch_action(ShowDownloads);
    cx.run_until_parked();
    (b, cx)
}

/// Tabs closed into the archive, the last closed first; the Fold open on Archived Tabs.
fn archived<'a>(cx: &'a mut TestAppContext, urls: &[&str]) -> (B, &'a mut VisualTestContext, Vec<TabId>) {
    let (b, cx) = browser(cx);
    let ids = b.update_in(cx, |b, window, cx| {
        let space = b.session.active_space().unwrap();
        let ids: Vec<TabId> = urls.iter().map(|u| b.session.open_tab(space, u, 1)).collect();
        for id in &ids {
            b.session.close_tab(*id, 2);
        }
        b.sync(window, cx);
        ids
    });
    cx.dispatch_action(ShowArchive);
    cx.run_until_parked();
    (b, cx, ids)
}

/// A finished download's row, by its path.
fn row(path: &str) -> &'static str {
    Box::leak(format!("library-download-{}", crate::library::saved_key(path)).into_boxed_str())
}

fn saved(b: &B, cx: &mut VisualTestContext) -> Vec<String> {
    b.read_with(cx, |b, _| b.saved_downloads.iter().map(|d| d.path.clone()).collect())
}

fn labels(b: &B, cx: &mut VisualTestContext) -> Vec<(String, bool, bool)> {
    b.read_with(cx, |b, _| {
        b.host.menus.borrow().last().unwrap().iter().filter_map(|i| match i {
            baa_web::MenuItem::Action { label, enabled, checked, .. } => Some((label.clone(), *enabled, *checked)),
            _ => None,
        }).collect()
    })
}

fn menu(b: &B, cx: &mut VisualTestContext, kind: MenuKind, pick: Option<usize>) {
    b.update_in(cx, |b, window, cx| {
        b.host.menu_pick.set(pick);
        b.open_menu(kind, gpui::Point::default(), window, cx);
    });
    cx.run_until_parked();
}

#[gpui::test]
fn removing_a_download_can_be_undone_and_the_store_follows(cx: &mut TestAppContext) {
    let (b, cx) = downloads(cx, &["/tmp/a.zip", "/tmp/b.zip"]);
    menu(&b, cx, MenuKind::Download { path: "/tmp/a.zip".into(), url: String::new() }, Some(3));
    assert_eq!(saved(&b, cx), ["/tmp/b.zip"]);
    b.read_with(cx, |b, _| assert_eq!(b.store().unwrap().downloads().unwrap().len(), 1));
    b.update_in(cx, |b, window, cx| b.run_toast_action(window, cx));
    assert_eq!(saved(&b, cx), ["/tmp/a.zip", "/tmp/b.zip"], "back where it was");
    b.read_with(cx, |b, _| assert_eq!(b.store().unwrap().downloads().unwrap().len(), 2));
}

#[gpui::test]
fn clear_list_can_be_undone(cx: &mut TestAppContext) {
    let (b, cx) = downloads(cx, &["/tmp/a.zip", "/tmp/b.zip"]);
    b.update(cx, |b, cx| b.clear_downloads(cx));
    assert!(saved(&b, cx).is_empty());
    b.update_in(cx, |b, window, cx| b.run_toast_action(window, cx));
    assert_eq!(saved(&b, cx), ["/tmp/a.zip", "/tmp/b.zip"]);
    b.read_with(cx, |b, _| assert_eq!(b.store().unwrap().downloads().unwrap().len(), 2));
}

#[gpui::test]
fn undoing_a_removal_in_an_incognito_window_writes_nothing(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let (p, pcx) = crate::tests_windows::open(cx, true);
    p.update(pcx, |p, cx| {
        p.saved_downloads = vec![record("/tmp/p.zip", 1)];
        p.remove_downloads(&["/tmp/p.zip".into()], cx);
        assert!(p.saved_downloads.is_empty());
    });
    p.update_in(pcx, |p, window, cx| p.run_toast_action(window, cx));
    p.read_with(pcx, |p, _| {
        assert!(p.store().is_none());
        assert_eq!(p.saved_downloads.len(), 1, "back in this window's list only");
    });
    b.read_with(cx, |b, _| assert!(b.store().unwrap().downloads().unwrap().is_empty(), "the store never heard of it"));
}

#[gpui::test]
fn a_moved_files_menu_cannot_open_or_show_it(cx: &mut TestAppContext) {
    let file = std::env::temp_dir().join(format!("baa-fold-menu-test-{}.txt", std::process::id()));
    std::fs::write(&file, "x").unwrap();
    let (b, cx) = downloads(cx, &[]);
    let here = file.display().to_string();
    menu(&b, cx, MenuKind::Download { path: here, url: String::new() }, None);
    let present = labels(&b, cx);
    assert_eq!(present[0], ("Open".into(), true, false));
    assert_eq!(present[1], ("Show in Finder".into(), true, false));
    menu(&b, cx, MenuKind::Download { path: "/tmp/baa-gone/x.zip".into(), url: String::new() }, None);
    let gone = labels(&b, cx);
    assert!(!gone[0].1 && !gone[1].1, "{gone:?}");
    assert_eq!(gone.last().unwrap().0, "Remove from List");
    std::fs::remove_file(file).ok();
}

#[gpui::test]
fn a_group_headers_menu_removes_the_group(cx: &mut TestAppContext) {
    let (b, cx) = downloads(cx, &["/tmp/a.zip", "/tmp/b.zip"]);
    let at = cx.debug_bounds("library-group-0").expect("the group header is drawn").center();
    cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    assert_eq!(labels(&b, cx)[0].0, "Remove 2 Downloads from List");
    let group = crate::library::ago(baa_model::now() as i64, 100);
    menu(&b, cx, MenuKind::DownloadGroup(group), Some(0));
    assert!(saved(&b, cx).is_empty());
}

#[gpui::test]
fn the_filter_menu_ticks_the_kind_shown(cx: &mut TestAppContext) {
    let (b, cx) = downloads(cx, &["/tmp/a.zip"]);
    menu(&b, cx, MenuKind::LibraryFilter, Some(5));
    b.read_with(cx, |b, _| assert_eq!(b.library.as_ref().unwrap().filter, Kind::Archives));
    menu(&b, cx, MenuKind::LibraryFilter, None);
    let ticked: Vec<String> = labels(&b, cx).into_iter().filter(|l| l.2).map(|l| l.0).collect();
    assert_eq!(ticked, ["Archives"]);
}

#[gpui::test]
fn arrows_in_the_search_move_through_the_rows_and_return_restores_one(cx: &mut TestAppContext) {
    let (b, cx, ids) = archived(cx, &["https://a.example/", "https://b.example/"]);
    b.update_in(cx, |b, window, cx| window.focus(&b.library_focus, cx));
    cx.simulate_keystrokes("down down up");
    b.read_with(cx, |b, _| assert_eq!(b.library.as_ref().unwrap().highlight, Some(0)));
    cx.simulate_keystrokes("down enter");
    b.read_with(cx, |b, _| {
        assert!(b.library.is_none(), "restoring in front closes the Fold");
        // Newest first: the second row is the first tab closed.
        assert_eq!(b.active_tab(), Some(ids[0]));
    });
}

#[gpui::test]
fn a_query_starts_on_its_first_match_so_return_opens_it(cx: &mut TestAppContext) {
    let (b, cx, ids) = archived(cx, &["https://apple.example/", "https://banana.example/"]);
    b.update_in(cx, |b, window, cx| window.focus(&b.library_focus, cx));
    cx.simulate_keystrokes("a p p l");
    b.read_with(cx, |b, _| assert_eq!(b.library.as_ref().unwrap().highlight, Some(0)));
    cx.simulate_keystrokes("enter");
    b.read_with(cx, |b, _| assert_eq!(b.active_tab(), Some(ids[0])));
}

#[gpui::test]
fn esc_clears_the_search_then_hands_the_keyboard_to_the_list_then_closes(cx: &mut TestAppContext) {
    let (b, cx, _) = archived(cx, &["https://a.example/"]);
    b.update_in(cx, |b, window, cx| window.focus(&b.library_focus, cx));
    cx.simulate_keystrokes("x escape");
    b.update_in(cx, |b, window, _| {
        assert_eq!(b.library.as_ref().unwrap().search.text, "");
        assert!(b.library_focus.is_focused(window), "the first Esc only clears");
    });
    cx.simulate_keystrokes("escape");
    b.update_in(cx, |b, window, _| assert!(b.library.as_ref().unwrap().list_focus.is_focused(window)));
    cx.simulate_keystrokes("escape");
    b.read_with(cx, |b, _| assert!(b.library.is_none()));
}

#[gpui::test]
fn opening_the_fold_gives_the_list_the_keyboard_and_typing_there_searches(cx: &mut TestAppContext) {
    let (b, cx) = downloads(cx, &["/tmp/report.pdf", "/tmp/b.zip"]);
    b.update_in(cx, |b, window, _| assert!(b.library.as_ref().unwrap().list_focus.is_focused(window)));
    cx.simulate_keystrokes("z");
    b.update_in(cx, |b, window, _| {
        assert_eq!(b.library.as_ref().unwrap().search.text, "z");
        assert!(b.library_focus.is_focused(window));
    });
}

#[gpui::test]
fn typing_on_the_list_starts_the_search_at_the_top(cx: &mut TestAppContext) {
    let paths: Vec<String> = (0..30).map(|i| format!("/tmp/f{i}.zip")).collect();
    let (b, cx) = downloads(cx, &paths.iter().map(String::as_str).collect::<Vec<_>>());
    let first = row("/tmp/f0.zip");
    let top = cx.debug_bounds(first).expect("the first row is drawn").top();
    cx.simulate_keystrokes("up");
    cx.run_until_parked();
    assert!(cx.debug_bounds(first).is_none_or(|r| r.top() < top), "the last row scrolled into sight");
    cx.simulate_keystrokes("t");
    cx.run_until_parked();
    // scroll_to_item(0) lines up the group header, not its margin.
    let back = cx.debug_bounds(first).expect("the first row is back in sight").top();
    assert!(top - back <= gpui::px(8.), "{back:?} {top:?}");
    b.read_with(cx, |b, _| assert_eq!(b.library.as_ref().unwrap().highlight, Some(0)));
}

#[gpui::test]
fn backspace_on_the_list_removes_the_highlighted_download(cx: &mut TestAppContext) {
    let (b, cx) = downloads(cx, &["/tmp/a.zip", "/tmp/b.zip"]);
    cx.simulate_keystrokes("down down backspace");
    assert_eq!(saved(&b, cx), ["/tmp/a.zip"]);
    b.read_with(cx, |b, _| assert_eq!(b.library.as_ref().unwrap().highlight, Some(0), "the highlight stays on the list"));
}

#[gpui::test]
fn the_row_after_a_removed_one_keeps_its_own_highlight(cx: &mut TestAppContext) {
    let (b, cx) = downloads(cx, &["/tmp/a.zip", "/tmp/b.zip"]);
    cx.simulate_keystrokes("down");
    for _ in 0..60 {
        cx.executor().advance_clock(std::time::Duration::from_millis(33));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
    let hl = |path: &str| ("library-hl-download", crate::library::saved_key(path));
    b.read_with(cx, |b, _| assert!(b.motion.get(hl("/tmp/a.zip"), crate::motion::Feel::Glide) > 0.99, "a is highlighted"));
    cx.simulate_keystrokes("backspace");
    cx.run_until_parked();
    b.read_with(cx, |b, _| {
        let glide = crate::motion::Feel::Glide;
        assert_eq!(b.motion.target(hl("/tmp/b.zip"), glide), Some(1.), "the highlight moved on to b");
        assert!(b.motion.get(hl("/tmp/b.zip"), glide) < 0.5, "and slides in rather than taking over a's");
    });
}

#[gpui::test]
fn cmd_f_goes_to_the_folds_search(cx: &mut TestAppContext) {
    let (b, cx) = downloads(cx, &["/tmp/a.zip"]);
    cx.simulate_keystrokes("cmd-f");
    b.update_in(cx, |b, window, _| assert!(b.library_focus.is_focused(window)));
}

#[gpui::test]
fn restoring_in_the_background_keeps_the_fold_and_the_page_in_front(cx: &mut TestAppContext) {
    let (b, cx, ids) = archived(cx, &["https://a.example/"]);
    let front = b.update_in(cx, |b, window, cx| {
        let space = b.session.active_space().unwrap();
        let id = b.session.open_tab(space, "https://front.example/", 3);
        b.activate_tab(id, window, cx);
        id
    });
    menu(&b, cx, MenuKind::ArchivedTab(ids[0]), Some(1));
    b.read_with(cx, |b, _| {
        assert!(b.library.is_some());
        assert_eq!(b.active_tab(), Some(front));
        assert!(b.session.tab(ids[0]).is_some(), "the tab is back");
        assert!(b.session.archived().is_empty());
    });
}

#[gpui::test]
fn a_middle_click_restores_in_the_background(cx: &mut TestAppContext) {
    let (b, cx, ids) = archived(cx, &["https://a.example/"]);
    let selector: &'static str = Box::leak(format!("library-archived-{}", ids[0].0).into_boxed_str());
    let at = cx.debug_bounds(selector).expect("the row is drawn").center();
    cx.simulate_mouse_down(at, MouseButton::Middle, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Middle, Modifiers::none());
    b.read_with(cx, |b, _| {
        assert!(b.library.is_some());
        assert!(b.session.archived().is_empty());
    });
}

#[gpui::test]
fn switching_sections_starts_with_an_empty_search(cx: &mut TestAppContext) {
    let (b, cx) = downloads(cx, &["/tmp/a.zip"]);
    cx.simulate_keystrokes("z");
    b.update_in(cx, |b, window, cx| b.open_library(Section::Archive, window, cx));
    b.read_with(cx, |b, _| assert_eq!(b.library.as_ref().unwrap().search.text, ""));
}

#[gpui::test]
fn a_finished_download_drags_out(cx: &mut TestAppContext) {
    let file = std::env::temp_dir().join(format!("baa-fold-drag-test-{}.zip", std::process::id()));
    std::fs::write(&file, "x").unwrap();
    let (b, cx) = downloads(cx, &[]);
    let path = file.display().to_string();
    b.update(cx, |b, cx| {
        b.saved_downloads.push(record(&path, 1));
        cx.notify();
    });
    cx.run_until_parked();
    let at = cx.debug_bounds(row(&path)).expect("the row is drawn").center();
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(at + gpui::point(gpui::px(30.), gpui::px(10.)), Some(MouseButton::Left), Modifiers::none());
    assert!(cx.update(|_, cx| cx.has_active_drag()), "a drag starts");
    std::fs::remove_file(file).ok();
}

#[gpui::test]
fn a_removed_row_closes_up_instead_of_vanishing(cx: &mut TestAppContext) {
    let (b, cx) = downloads(cx, &["/tmp/a.zip", "/tmp/b.zip"]);
    b.update(cx, |b, cx| b.remove_downloads(&["/tmp/a.zip".into()], cx));
    b.read_with(cx, |b, _| {
        let key = ("library-leave", 1);
        assert_eq!(b.motion.get(key, crate::motion::Feel::Glide), 1., "drawn full height at first");
        assert_eq!(b.motion.target(key, crate::motion::Feel::Glide), Some(0.), "and closing");
    });
}

#[gpui::test]
fn a_row_closing_up_stays_in_its_own_list(cx: &mut TestAppContext) {
    let (b, cx) = downloads(cx, &["/tmp/a.zip"]);
    b.update(cx, |b, cx| b.remove_downloads(&["/tmp/a.zip".into()], cx));
    b.update_in(cx, |b, window, cx| b.open_library(Section::Archive, window, cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("library-group-0").is_none(), "Archived Tabs has no rows, the removed download included");
}

#[gpui::test]
fn a_held_download_says_so_and_a_click_opens_keep_or_discard(cx: &mut TestAppContext) {
    let (b, cx) = downloads(cx, &[]);
    let list = b.read_with(cx, |b, _| baa_web::WebHost::downloads(&*b.host));
    list.update(cx, |list, cx| {
        list.upsert(baa_web::Download {
            id: 7,
            url: "https://a.example/f.exe".into(),
            path: "/tmp/f.exe".into(),
            received_bytes: 10,
            total_bytes: 10,
            state: baa_web::DownloadState::InProgress,
            ephemeral: false,
            danger: Some(baa_web::DangerKind::Dangerous),
        });
        cx.notify();
    });
    cx.run_until_parked();
    let at = cx.debug_bounds("library-running-7").expect("the running row is drawn").center();
    cx.simulate_click(at, Modifiers::none());
    b.read_with(cx, |b, _| {
        assert_eq!(b.popover, Some(crate::prompts::Popover::Downloads));
        assert!(b.host.validated.borrow().is_empty() && b.host.discarded.borrow().is_empty(), "nothing is kept or discarded for the user");
    });
}
