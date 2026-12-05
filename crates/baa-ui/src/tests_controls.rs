//! The shared controls (controls.rs) where the Fold uses them: press and hover, right-click
//! menus, tooltips, view states, the toast's button and selection that follows.

use baa_model::{DownloadRecord, Store};
use gpui::{Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext};

use crate::{actions::ShowDownloads, browser::MenuKind, mock::MockHost, motion::Feel, Browser};

fn browser(cx: &mut TestAppContext) -> (Entity<Browser<MockHost>>, &mut VisualTestContext) {
    cx.update(crate::init);
    cx.add_window_view(|window, cx| Browser::new(MockHost::new(cx), Store::open(":memory:").unwrap(), window, cx))
}

/// The Fold open on Downloads with one finished download in its list.
fn downloads(cx: &mut TestAppContext) -> (Entity<Browser<MockHost>>, &mut VisualTestContext) {
    let (b, cx) = browser(cx);
    b.update(cx, |b, _| b.saved_downloads.push(DownloadRecord { path: "/tmp/f.zip".into(), url: "https://a.example/f.zip".into(), bytes: 10, finished_at: 0 }));
    cx.dispatch_action(ShowDownloads);
    settle(cx);
    (b, cx)
}

/// Frames only draw when asked under test: half a second of them, so springs settle.
fn settle(cx: &mut VisualTestContext) {
    for _ in 0..15 {
        cx.executor().advance_clock(std::time::Duration::from_millis(33));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
}

fn centre(cx: &mut VisualTestContext, selector: &'static str) -> gpui::Point<gpui::Pixels> {
    cx.debug_bounds(selector).unwrap_or_else(|| panic!("{selector} is drawn")).center()
}

fn hover(cx: &mut VisualTestContext, selector: &'static str) {
    let at = centre(cx, selector);
    cx.simulate_mouse_move(gpui::point(gpui::px(0.), gpui::px(0.)), None, Modifiers::none());
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.run_until_parked();
}

#[gpui::test]
fn a_text_action_lights_under_the_pointer_and_does_its_job_on_a_click(cx: &mut TestAppContext) {
    let (b, cx) = downloads(cx);
    hover(cx, "library-clear-0");
    b.read_with(cx, |b, _| assert_eq!(b.motion.target(("library-clear", 0), Feel::Hover), Some(1.)));
    let at = centre(cx, "library-clear-0");
    cx.simulate_click(at, Modifiers::none());
    b.read_with(cx, |b, _| assert!(b.saved_downloads.is_empty()));
}

#[gpui::test]
fn a_right_click_opens_the_rows_menu_without_pressing_it(cx: &mut TestAppContext) {
    let (b, cx) = downloads(cx);
    let menus = b.read_with(cx, |b, _| b.host.menus.borrow().len());
    let id = crate::library::saved_key("/tmp/f.zip");
    let row: &'static str = Box::leak(format!("library-download-{id}").into_boxed_str());
    let at = centre(cx, row);
    cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    let at = centre(cx, row);
    cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
    b.read_with(cx, |b, _| {
        let shown = b.host.menus.borrow();
        assert_eq!(shown.len(), menus + 1, "one native menu");
        assert!(matches!(&shown[menus][0], baa_web::MenuItem::Action { label, .. } if label == "Open"));
        assert_eq!(b.motion.target(("library-download", id), Feel::Press).unwrap_or(0.), 0., "a right-click is not a press");
    });
}

#[gpui::test]
fn a_row_stays_lit_while_its_menu_is_open(cx: &mut TestAppContext) {
    let (b, cx) = downloads(cx);
    let key = ("library-download", 0);
    b.update_in(cx, |b, window, cx| {
        b.open_menu_for(key, MenuKind::LibraryFilter, gpui::Point::default(), window, cx);
        assert_eq!(b.lit(key), 1.);
    });
    cx.run_until_parked();
    b.read_with(cx, |b, _| assert_eq!(b.lit(key), 0., "the menu closed"));
}

#[gpui::test]
fn an_icon_buttons_tooltip_names_its_keys(cx: &mut TestAppContext) {
    let (_, cx) = downloads(cx);
    hover(cx, "library-back-0");
    cx.executor().advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    assert!(cx.debug_bounds("tip").is_some(), "the tooltip shows");
    assert!(cx.debug_bounds("tip-keys").is_some(), "with ⌘⇧A after it");
}

#[gpui::test]
fn a_disabled_button_takes_no_hover_and_no_click(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    // No page yet: back has nowhere to go.
    hover(cx, "back");
    let at = centre(cx, "back");
    cx.simulate_click(at, Modifiers::none());
    b.read_with(cx, |b, _| {
        assert_eq!(b.motion.target(("back", 0), Feel::Hover), None);
        assert_eq!(b.motion.target(("back", 0), Feel::Press), None);
    });
    hover(cx, "library-0");
    b.read_with(cx, |b, _| assert_eq!(b.motion.target(("library", 0), Feel::Hover), Some(1.), "an enabled one beside it does"));
}

#[gpui::test]
fn an_empty_list_says_so_with_the_shared_view_state(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    b.update_in(cx, |b, window, cx| b.open_library(crate::library::Section::Archive, window, cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("view-empty").is_some());
}

#[gpui::test]
fn a_toasts_button_runs_its_action_once_and_a_new_toast_drops_it(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let runs = std::rc::Rc::new(std::cell::Cell::new(0));
    let counted = runs.clone();
    b.update(cx, |b, cx| b.show_toast_action("Moved to Trash", "Undo", move |_, _, _| counted.set(counted.get() + 1), cx));
    settle(cx);
    let at = centre(cx, "toast-action");
    cx.simulate_click(at, Modifiers::none());
    assert_eq!(runs.get(), 1, "the click ran it");
    b.update_in(cx, |b, window, cx| b.run_toast_action(window, cx));
    assert_eq!(runs.get(), 1);

    let counted = runs.clone();
    b.update(cx, |b, cx| {
        b.show_toast_action("Archived", "Undo", move |_, _, _| counted.set(counted.get() + 1), cx);
        b.show_toast("Something else", cx);
    });
    b.update_in(cx, |b, window, cx| b.run_toast_action(window, cx));
    assert_eq!(runs.get(), 1, "the other toast took its place");
}

#[gpui::test]
fn a_selection_glides_to_the_row_it_follows(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let key = ("follow-test", 0);
    b.update(cx, |b, cx| assert_eq!(b.follow(key, true, cx), 0., "it starts where it was"));
    cx.run_until_parked();
    b.update(cx, |b, cx| {
        assert_eq!(b.motion.target(key, Feel::Glide), Some(1.));
        b.follow(key, false, cx);
    });
    cx.run_until_parked();
    b.read_with(cx, |b, _| assert_eq!(b.motion.target(key, Feel::Glide).unwrap_or(0.), 0.));
}
