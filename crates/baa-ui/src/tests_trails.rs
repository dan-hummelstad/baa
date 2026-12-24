//! Trails, their map and the Shelf: what is recorded, what never is, and what the views do.

use baa_model::{How, ShelfItem, Step, Store, TabId, Thing, Trail};
use baa_web::PageEvent;
use gpui::{ClipboardItem, Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext};

use crate::{
    actions::*,
    browser::MenuKind,
    library::{
        shelf::{Dragged, Source},
        Section,
    },
    mock::{MockHost, MockPage},
    Browser,
};

type B = Entity<Browser<MockHost>>;

fn browser(cx: &mut TestAppContext) -> (B, &mut VisualTestContext) {
    cx.update(crate::init);
    let (b, cx) = cx.add_window_view(|window, cx| Browser::new(MockHost::new(cx), Store::open(":memory:").unwrap(), window, cx));
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    (b, cx)
}

fn open(b: &B, url: &str, cx: &mut VisualTestContext) -> TabId {
    b.update_in(cx, |b, window, cx| {
        b.open_url(url, window, cx);
        b.active_tab().unwrap()
    })
}

fn page(b: &B, tab: TabId, cx: &mut VisualTestContext) -> Entity<MockPage> {
    b.read_with(cx, |b, _| b.pages[&tab].0.clone())
}

/// The page in `tab` goes to `url`, whose title is its last path segment.
fn goes(b: &B, tab: TabId, url: &str, cx: &mut VisualTestContext) {
    let title = url.rsplit('/').next().unwrap().to_string();
    page(b, tab, cx).update(cx, |_, cx| {
        cx.emit(PageEvent::UrlChanged(url.into()));
        cx.emit(PageEvent::TitleChanged(title));
    });
    cx.run_until_parked();
}

fn later(b: &B, secs: i64, cx: &mut VisualTestContext) {
    b.update(cx, |b, _| b.walk.later += secs);
}

fn trails(b: &B, cx: &mut VisualTestContext) -> Vec<Trail> {
    b.read_with(cx, |b, _| b.store().unwrap().trails().unwrap())
}

fn steps(trail: &Trail) -> Vec<(&str, How)> {
    trail.visits.iter().map(|v| (v.title.as_str(), v.how)).collect()
}

/// Two tabs: a search, a page, and a page opened from it that is still open.
fn walked(b: &B, cx: &mut VisualTestContext) -> (TabId, TabId) {
    let first = open(b, "https://find.example/search", cx);
    later(b, 5, cx);
    goes(b, first, "https://find.example/search", cx);
    later(b, 10, cx);
    goes(b, first, "https://a.example/ferries", cx);
    later(b, 120, cx);
    page(b, first, cx).update(cx, |_, cx| {
        cx.emit(PageEvent::OpenRequested { url: "https://b.example/times".into(), background: true, from_user_gesture: true });
    });
    cx.run_until_parked();
    let second = b.read_with(cx, |b, _| b.session.space_tabs(b.session.active_space().unwrap()).map(|t| t.id).find(|t| *t != first).unwrap());
    b.update_in(cx, |b, window, cx| b.activate_tab(second, window, cx));
    later(b, 5, cx);
    goes(b, second, "https://b.example/times", cx);
    later(b, 60, cx);
    (first, second)
}

#[gpui::test]
fn a_trail_is_where_you_went_from_tab_to_tab(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let (first, second) = walked(&b, cx);
    goes(&b, second, "https://b.example/prices", cx);
    later(&b, 30, cx);
    page(&b, second, cx).update(cx, |p, _| p.forward.set(true));
    goes(&b, second, "https://b.example/times", cx);
    later(&b, 30, cx);
    b.update_in(cx, |b, window, cx| b.activate_tab(first, window, cx));
    later(&b, 5, cx);
    b.update_in(cx, |b, window, cx| b.close_tab_id(second, window, cx));
    goes(&b, first, "https://a.example/cabins", cx);

    let all = trails(&b, cx);
    assert_eq!(all.len(), 1, "one trail over both tabs");
    let t = &all[0];
    assert_eq!(steps(t), [
        ("search", How::Jump),
        ("ferries", How::Link),
        ("times", How::Link),
        ("prices", How::Link),
        ("times", How::Back),
        ("", How::Closed),
        ("ferries", How::Return),
        ("cabins", How::Link),
    ].map(|(a, h)| (if a == "ferries" && h == How::Return { "" } else { a }, h)).as_slice());
    assert_eq!(t.visits[2].from, Some(t.visits[1].id), "it came from the page whose link opened it");
    assert_eq!(t.visits[1].secs, 120);
}

#[gpui::test]
fn a_tab_passed_by_is_no_step_and_a_new_tab_begins_a_trail(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let (first, second) = walked(&b, cx);
    let before = trails(&b, cx)[0].visits.len();
    b.update_in(cx, |b, window, cx| {
        b.activate_tab(first, window, cx);
        b.activate_tab(second, window, cx);
    });
    later(&b, 5, cx);
    b.update(cx, |b, _| b.walk_pause());
    assert_eq!(trails(&b, cx)[0].visits.len(), before);

    let third = open(&b, "https://c.example/desk", cx);
    later(&b, 5, cx);
    goes(&b, third, "https://c.example/desk", cx);
    let all = trails(&b, cx);
    assert_eq!(all.len(), 2);
    assert_eq!(steps(&all[0]), [("desk", How::Jump)]);
}

#[gpui::test]
fn a_download_is_noted_on_the_page_it_came_from(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let (_, second) = walked(&b, cx);
    let list = b.read_with(cx, |b, _| baa_web::WebHost::downloads(&*b.host));
    let download = |id, state, ephemeral| baa_web::Download {
        id,
        url: "https://b.example/plan.ics".into(),
        path: format!("/tmp/plan{id}.ics"),
        received_bytes: 1,
        total_bytes: 1,
        state,
        ephemeral,
        danger: None,
    };
    for (id, ephemeral) in [(1, false), (2, true)] {
        list.update(cx, |list, cx| {
            list.upsert(download(id, baa_web::DownloadState::InProgress, ephemeral));
            cx.notify();
        });
        page(&b, second, cx).update(cx, |_, cx| cx.emit(PageEvent::DownloadStarted));
        cx.run_until_parked();
        list.update(cx, |list, cx| {
            list.upsert(download(id, baa_web::DownloadState::Complete, ephemeral));
            cx.notify();
        });
        cx.run_until_parked();
    }
    let t = trails(&b, cx).remove(0);
    let files: Vec<_> = t.visits.iter().filter(|v| v.how == How::Download).map(|v| (v.title.as_str(), v.from)).collect();
    assert_eq!(files, [("plan1.ics", Some(t.visits[2].id))], "never an incognito one");
}

#[gpui::test]
fn pause_and_incognito_record_nothing(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let first = open(&b, "https://a.example/one", cx);
    later(&b, 5, cx);
    goes(&b, first, "https://a.example/one", cx);
    b.update(cx, |b, cx| b.pause_trails(true, cx));
    goes(&b, first, "https://a.example/secret", cx);
    later(&b, 60, cx);
    b.update(cx, |b, _| b.walk_pause());
    assert_eq!(steps(&trails(&b, cx)[0]), [("one", How::Jump)]);
    b.read_with(cx, |b, _| assert!(b.store().unwrap().load_settings().unwrap().trails_paused, "still paused after a restart"));
    b.update(cx, |b, cx| b.pause_trails(false, cx));

    // An incognito Space in a regular window: its tabs, and what comes out of them.
    let id = b.update_in(cx, |b, window, cx| {
        let id = b.session.add_ephemeral_space("Incognito", baa_web::WebHost::ephemeral_profile(&*b.host));
        b.activate_space(id, window, cx);
        b.open_url("https://x.example/hidden", window, cx);
        b.active_tab().unwrap()
    });
    later(&b, 5, cx);
    goes(&b, id, "https://x.example/hidden", cx);
    page(&b, id, cx).update(cx, |_, cx| cx.emit(PageEvent::OpenRequested { url: "https://x.example/more".into(), background: true, from_user_gesture: true }));
    cx.run_until_parked();
    b.update(cx, |b, cx| {
        assert!(b.walk_visit(id).is_none());
        b.put_on_shelf(vec![(Thing::Text("hidden".into()), String::new())], Source::default(), cx);
        cx.write_to_clipboard(ClipboardItem::new_string("hidden".into()));
    });
    b.update_in(cx, |b, window, cx| b.close_tab_id(id, window, cx));
    let all = trails(&b, cx);
    assert!(all.iter().flat_map(|t| &t.visits).all(|v| !v.url.contains("x.example")), "{all:?}");
    b.read_with(cx, |b, _| assert!(b.store().unwrap().shelf(0, 0).unwrap().is_empty()));
    let kept = trails(&b, cx).iter().map(|t| t.visits.len()).sum::<usize>();

    // An incognito window.
    let (p, pcx) = crate::tests_windows::open(cx, true);
    let tab = open(&p, "https://y.example/hidden", pcx);
    later(&p, 5, pcx);
    goes(&p, tab, "https://y.example/hidden", pcx);
    p.update_in(pcx, |p, window, cx| {
        p.open_library(Section::Trails, window, cx);
        p.put_on_shelf(vec![(Thing::Link("https://y.example/".into()), String::new())], Source::default(), cx);
        assert!(p.trails.list.is_empty() && p.shelf.items.is_empty() && p.store().is_none());
    });
    pcx.run_until_parked();
    assert_eq!(trails(&b, cx).iter().map(|t| t.visits.len()).sum::<usize>(), kept);
}

#[gpui::test]
fn trails_replace_the_history_list(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    b.read_with(cx, |b, _| b.store().unwrap().record_visit("https://old.example/ferry", "Old ferry", 1).unwrap());
    walked(&b, cx);
    let open = |b: &B, cx: &mut VisualTestContext| b.read_with(cx, |b, _| b.library.as_ref().map(|l| l.section));
    cx.dispatch_action(ShowHistory);
    cx.run_until_parked();
    assert_eq!(open(&b, cx), Some(Section::Trails));
    assert!(cx.debug_bounds("trails-live").is_some(), "the trail you are on");
    b.read_with(cx, |b, _| {
        assert_eq!(b.trails.list.len(), 1);
        let older: Vec<_> = b.trails.older.iter().map(|h| h.title.as_str()).collect();
        assert_eq!(older, ["Old ferry"], "pages from before trails are still here, those on one are not twice");
    });
    // Typing on the list searches pages, trails and what came before.
    cx.simulate_input("ferr");
    cx.run_until_parked();
    let groups: Vec<String> = b.read_with(cx, |b, _| b.trail_items().iter().map(|(g, _)| g.clone()).collect());
    assert_eq!(groups, ["Pages", "Trails", "Older pages"]);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    b.read_with(cx, |b, _| assert_eq!(b.session.tab(b.active_tab().unwrap()).unwrap().url, "https://a.example/ferries"));
    cx.dispatch_action(ShowHistory);
    assert_eq!(open(&b, cx), None, "again closes it");
}

#[gpui::test]
fn the_map_stands_in_for_the_page_until_you_go_somewhere_or_a_prompt_needs_it(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let (first, second) = walked(&b, cx);
    let shown = |b: &B, cx: &mut VisualTestContext| b.read_with(cx, |b, cx| (b.trails.map.is_some(), b.pages[&second].0.read(cx).visible.get()));
    let show = |b: &B, cx: &mut VisualTestContext| {
        b.update_in(cx, |b, window, cx| {
            b.open_library(Section::Trails, window, cx);
            let id = b.trails.list[0].trail.id;
            b.open_map(id, None, window, cx);
        });
        cx.run_until_parked();
    };
    show(&b, cx);
    assert_eq!(shown(&b, cx), (true, false), "the page is a native view: hidden, or it covers the map");
    assert!(cx.debug_bounds("trail-map").is_some());
    cx.simulate_keystrokes("escape");
    assert_eq!(shown(&b, cx), (false, true));

    // A page on it: its tab is still open on it, so that tab.
    show(&b, cx);
    let visit = b.read_with(cx, |b, _| b.trails.list[0].trail.visits[1].id);
    let stop: &'static str = Box::leak(format!("trail-stop-{visit}").into_boxed_str());
    let at = cx.debug_bounds(stop).expect("the stop is drawn").center();
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
    b.read_with(cx, |b, _| {
        assert_eq!(b.active_tab(), Some(first));
        assert!(b.trails.map.is_none());
        assert_eq!(b.session.space_tabs(b.session.active_space().unwrap()).count(), 2, "no new tab");
    });

    // A prompt is about the page, so the page comes back for it, and takes the keyboard.
    show(&b, cx);
    page(&b, first, cx).update(cx, |_, cx| {
        cx.emit(PageEvent::Dialog(baa_web::Dialog {
            id: 3,
            kind: baa_web::DialogKind::Confirm,
            message: "Leave?".into(),
            default_text: String::new(),
            title: String::new(),
            ok_label: String::new(),
            cancel_label: String::new(),
            check_label: String::new(),
        }))
    });
    cx.run_until_parked();
    b.update_in(cx, |b, window, cx| {
        assert!(b.active_dialog().is_some() && b.trails.map.is_none());
        assert!(b.input_focus.is_focused(window), "the prompt has the keyboard");
        let id = b.trails.list[0].trail.id;
        b.open_map(id, None, window, cx);
        assert!(b.trails.map.is_none(), "nor can a map cover it");
    });
}

#[gpui::test]
fn pages_picked_on_the_map_open_as_a_group_named_after_the_trail(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    walked(&b, cx);
    let ids = b.update_in(cx, |b, window, cx| {
        b.open_library(Section::Trails, window, cx);
        let trail = &b.trails.list[0].trail;
        let ids: Vec<i64> = trail.visits.iter().map(|v| v.id).collect();
        let id = trail.id;
        b.change_trails(|s| s.name_trail(id, "Lofoten").map_err(|e| e.to_string()), cx);
        b.open_map(id, None, window, cx);
        ids
    });
    cx.run_until_parked();
    let bounds = |id: i64, cx: &mut VisualTestContext| cx.debug_bounds(Box::leak(format!("trail-stop-{id}").into_boxed_str())).unwrap();
    let (a, z) = (bounds(ids[0], cx), bounds(ids[1], cx));
    // A drag from the empty space over the first two.
    let from = gpui::point(a.left() - gpui::px(20.), a.top() - gpui::px(4.));
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(z.center(), MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(z.center(), MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    b.read_with(cx, |b, _| assert_eq!(b.trails.map.as_ref().unwrap().picked, ids[..2]));
    let open = cx.debug_bounds("map-open-group").expect("the bar for them").center();
    cx.simulate_click(open, Modifiers::default());
    cx.run_until_parked();
    b.read_with(cx, |b, _| {
        let s = &b.session;
        let group = s.folders(s.active_space().unwrap()).find(|f| f.name == "Lofoten").expect("a group");
        let urls: Vec<&str> = s.subtree_tabs(group.id).map(|t| t.url.as_str()).collect();
        assert_eq!(urls, ["https://find.example/search", "https://a.example/ferries"]);
        assert!(b.trails.map.is_none() && b.library.is_none());
    });
}

#[gpui::test]
fn a_trail_is_renamed_on_its_map_and_a_page_forgotten_there_is_gone(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    walked(&b, cx);
    let (trail, visit) = b.update_in(cx, |b, window, cx| {
        b.open_library(Section::Trails, window, cx);
        let t = &b.trails.list[0].trail;
        let ids = (t.id, t.visits[1].id);
        b.rename_trail(ids.0, window, cx);
        ids
    });
    cx.run_until_parked();
    cx.simulate_input("Ferries north");
    cx.simulate_keystrokes("enter");
    assert_eq!(trails(&b, cx)[0].name, "Ferries north");
    b.read_with(cx, |b, _| assert!(b.trails.map.as_ref().is_some_and(|m| m.trail == trail && m.name.is_none())));

    b.update(cx, |b, cx| b.forget_visits(&[visit], cx));
    b.read_with(cx, |b, _| {
        assert!(b.visit(visit).is_none());
        let left = b.store().unwrap().search_history("ferries", 9).unwrap();
        assert!(left.is_empty(), "nor does the command bar's history have it: {left:?}");
    });

    // With its trail gone the map gives the page back.
    let tab = b.read_with(cx, |b, _| b.active_tab().unwrap());
    let shows = |cx: &mut VisualTestContext| page(&b, tab, cx).read_with(cx, |p, _| p.visible.get());
    assert!(!shows(cx));
    b.update(cx, |b, cx| {
        b.store().unwrap().clear_history().unwrap();
        b.trails_changed(cx);
    });
    cx.run_until_parked();
    assert!(b.read_with(cx, |b, _| b.trails.map.is_none()) && shows(cx));
}

fn shelf(b: &B, cx: &mut VisualTestContext) -> Vec<ShelfItem> {
    b.read_with(cx, |b, _| b.store().unwrap().shelf(0, 0).unwrap())
}

#[gpui::test]
fn the_shelf_takes_what_is_pasted_and_only_web_links_open(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    cx.dispatch_action(ShowShelf);
    cx.run_until_parked();
    assert!(cx.debug_bounds("shelf-empty").is_some());
    for text in ["https://a.example/x", "javascript:alert(1)", "From 2 450 kr"] {
        cx.write_to_clipboard(ClipboardItem::new_string(text.into()));
        cx.simulate_keystrokes("secondary-v");
        cx.run_until_parked();
    }
    let mut things: Vec<Thing> = shelf(&b, cx).into_iter().map(|i| i.thing).collect();
    things.reverse();
    assert_eq!(things, [Thing::Link("https://a.example/x".into()), Thing::Text("javascript:alert(1)".into()), Thing::Text("From 2 450 kr".into())]);

    let link = shelf(&b, cx).iter().find(|i| matches!(i.thing, Thing::Link(_))).unwrap().id;
    b.update_in(cx, |b, window, cx| b.open_shelf_item(link, false, window, cx));
    b.read_with(cx, |b, _| assert_eq!(b.session.tab(b.active_tab().unwrap()).unwrap().url, "https://a.example/x"));
    let text = shelf(&b, cx).iter().find(|i| i.thing == Thing::Text("javascript:alert(1)".into())).unwrap().id;
    b.update_in(cx, |b, window, cx| b.open_shelf_item(text, false, window, cx));
    b.read_with(cx, |b, _| assert_eq!(b.host.created.borrow().len(), 1, "text is copied, never opened"));
    assert_eq!(cx.read_from_clipboard().unwrap().text().unwrap(), "javascript:alert(1)");
    b.update(cx, |b, cx| {
        b.put_on_shelf(vec![(Thing::Link("file:///etc/passwd".into()), String::new()), (Thing::Image(b"<svg/>".to_vec()), String::new())], Source::default(), cx)
    });
    assert_eq!(shelf(&b, cx).len(), 3, "a page's claim about them counts for nothing");
}

#[gpui::test]
fn a_thing_from_a_page_knows_its_trail_and_comes_back_after_undo(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    walked(&b, cx);
    let visit = b.update_in(cx, |b, window, cx| {
        b.open_library(Section::Shelf, window, cx);
        let visit = b.trails.list[0].trail.visits[1].id;
        b.shelve_visits(&[visit], cx);
        visit
    });
    cx.run_until_parked();
    let was = shelf(&b, cx);
    assert_eq!((was[0].visit, was[0].page_title.as_str()), (Some(visit), "ferries"));
    // Its group is the trail, and its menu leads back there.
    let id = was[0].id;
    b.update_in(cx, |b, window, cx| {
        b.host.menu_pick.set(None);
        b.open_menu(MenuKind::ShelfItem(id), gpui::Point::default(), window, cx);
        let labels: Vec<String> = b.host.menus.borrow().last().unwrap().iter().filter_map(|i| match i {
            baa_web::MenuItem::Action { label, .. } => Some(label.clone()),
            _ => None,
        }).collect();
        assert!(labels.contains(&"Show on Trail".to_string()), "{labels:?}");
    });
    // The menu gave the keyboard back to the page.
    b.update_in(cx, |b, window, cx| b.open_library(Section::Shelf, window, cx));
    cx.simulate_keystrokes("down backspace");
    cx.run_until_parked();
    assert!(shelf(&b, cx).is_empty());
    b.update_in(cx, |b, window, cx| b.run_toast_action(window, cx));
    assert_eq!(shelf(&b, cx), was);
}

/// Answers the page's oldest unanswered script.
fn page_says(page: &Entity<MockPage>, found: serde_json::Value, cx: &mut VisualTestContext) {
    let (_, done) = page.read_with(cx, |p, _| p.evals.borrow_mut().remove(0));
    cx.update(|_, cx| done(Ok(found), cx));
    cx.run_until_parked();
}

fn png(w: u32, h: u32) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(w, h).write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

#[gpui::test]
fn put_on_shelf_takes_what_was_under_the_pointer(cx: &mut TestAppContext) {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use serde_json::json;
    let (b, cx) = browser(cx);
    let (_, tab) = walked(&b, cx);
    let page = page(&b, tab, cx);
    let ask = |found: serde_json::Value, cx: &mut VisualTestContext| {
        page.update(cx, |_, cx| cx.emit(PageEvent::ShelfRequested { x: 12., y: 34. }));
        cx.run_until_parked();
        page.read_with(cx, |p, _| assert!(p.evals.borrow()[0].0.contains(")(12, 34, ")));
        page_says(&page, found, cx);
    };

    ask(json!({ "text": "Two nights minimum" }), cx);
    ask(json!({ "link": "https://c.example/room", "title": "The room" }), cx);
    ask(json!({ "image": "https://b.example/a.png", "title": "A cabin", "data": STANDARD.encode(png(3, 2)) }), cx);
    ask(json!(null), cx);
    let on = shelf(&b, cx);
    let things: Vec<_> = on.iter().rev().map(|i| (i.thing.clone(), i.title.as_str())).collect();
    assert_eq!(
        things,
        [
            (Thing::Text("Two nights minimum".into()), ""),
            (Thing::Link("https://c.example/room".into()), "The room"),
            (Thing::Image(Vec::new()), "A cabin"),
            (Thing::Link("https://b.example/times".into()), "times"),
        ]
    );
    let picture = on.iter().find(|i| matches!(i.thing, Thing::Image(_))).unwrap().id;
    assert_eq!(b.read_with(cx, |b, _| b.store().unwrap().shelf_picture(picture).unwrap()), png(3, 2));
    let visit = b.update(cx, |b, _| b.walk_visit(tab).unwrap().id);
    assert!(on.iter().all(|i| i.visit == Some(visit) && i.page == "https://b.example/times"));

    // The page's word is not enough for a link, nor for a picture.
    ask(json!({ "link": "javascript:alert(1)", "title": "x" }), cx);
    ask(json!({ "link": "file:///etc/passwd", "title": "x" }), cx);
    assert_eq!(shelf(&b, cx).len(), 4);

    // Another site's picture: the part of the window that shows it.
    ask(json!({ "image": "https://cdn.example/a.jpg", "title": "Harbour", "data": "bm8=", "box": [0.5, -1, 1, 0.5] }), cx);
    let shot = page.read_with(cx, |p, _| p.screenshots.borrow_mut().remove(0));
    cx.update(|_, cx| shot(Ok(STANDARD.encode(png(20, 10))), cx));
    cx.run_until_parked();
    let newest = shelf(&b, cx)[0].id;
    let bytes = b.read_with(cx, |b, _| b.store().unwrap().shelf_picture(newest).unwrap());
    let cut = image::load_from_memory(&bytes).unwrap();
    assert_eq!((cut.width(), cut.height()), (10, 5));

    // Taken off and put back, it is the same picture.
    b.update_in(cx, |b, window, cx| b.open_library(Section::Shelf, window, cx));
    cx.simulate_keystrokes("down backspace");
    cx.run_until_parked();
    assert!(shelf(&b, cx).iter().all(|i| i.id != newest));
    b.update_in(cx, |b, window, cx| b.run_toast_action(window, cx));
    assert_eq!(b.read_with(cx, |b, _| b.store().unwrap().shelf_picture(newest).unwrap()), bytes);
}

#[gpui::test]
fn an_incognito_page_puts_nothing_on_the_shelf(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let tab = b.update_in(cx, |b, window, cx| {
        let id = b.session.add_ephemeral_space("Incognito", baa_web::WebHost::ephemeral_profile(&*b.host));
        b.activate_space(id, window, cx);
        b.open_url("https://secret.example/", window, cx);
        b.active_tab().unwrap()
    });
    let page = page(&b, tab, cx);
    page.update(cx, |_, cx| cx.emit(PageEvent::ShelfRequested { x: 1., y: 1. }));
    cx.run_until_parked();
    page.read_with(cx, |p, _| assert!(p.evals.borrow().is_empty(), "the page is not even asked"));
    b.update_in(cx, |b, _, cx| {
        let thing = Thing::Link("https://secret.example/x".into());
        b.on_dragged(Dragged::Put { thing, title: String::new(), own: true }, cx);
    });
    assert_eq!(shelf(&b, cx), []);
}

#[gpui::test]
fn a_drag_over_the_sidebar_brings_the_shelf_up(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    walked(&b, cx);
    let drag = |dragged: Dragged, cx: &mut VisualTestContext| {
        b.update_in(cx, |b, _, cx| b.on_dragged(dragged, cx));
        cx.run_until_parked();
    };
    let link = |own| Dragged::Put { thing: Thing::Link("https://c.example/room".into()), title: "The room".into(), own };

    assert!(cx.debug_bounds("shelf-well").is_none());
    drag(Dragged::Over(true), cx);
    assert!(cx.debug_bounds("shelf-well").is_some());
    drag(Dragged::Over(false), cx);
    assert!(cx.debug_bounds("shelf-well").is_none());

    drag(link(false), cx);
    assert_eq!(shelf(&b, cx)[0].page, "", "from another app");
    drag(link(true), cx);
    assert_eq!(shelf(&b, cx)[0].page, "https://b.example/times");
}

/// Lets the springs come to rest.
fn settle(cx: &mut VisualTestContext) {
    for _ in 0..30 {
        cx.executor().advance_clock(std::time::Duration::from_millis(33));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
}

#[gpui::test]
fn a_drag_at_the_edge_brings_a_hidden_sidebar_out(cx: &mut TestAppContext) {
    use gpui::{point, px, ExternalPaths, FileDropEvent};
    let (b, cx) = browser(cx);
    walked(&b, cx);
    cx.dispatch_action(ToggleSidebar);
    settle(cx);
    let out = |cx: &mut VisualTestContext| b.read_with(cx, |b, _| b.reveal_hovered());
    let reach = |cx: &mut VisualTestContext| b.read_with(cx, |b, _| b.shelf_drop_width());
    assert!(!out(cx));
    assert_eq!(reach(cx), 20.);

    let drag = |dragged: Dragged, cx: &mut VisualTestContext| {
        b.update_in(cx, |b, _, cx| b.on_dragged(dragged, cx));
        settle(cx);
    };
    drag(Dragged::Over(true), cx);
    assert!(out(cx) && cx.debug_bounds("shelf-well").is_some());
    assert!(reach(cx) > 200., "the whole card takes the drop");
    drag(Dragged::Over(false), cx);
    assert!(!out(cx));
    assert_eq!(reach(cx), 20.);

    drag(Dragged::Over(true), cx);
    drag(Dragged::Put { thing: Thing::Text("Two nights".into()), title: String::new(), own: true }, cx);
    assert!(!out(cx), "it goes again after the drop");
    assert_eq!(shelf(&b, cx).len(), 1);

    // Files are gpui's own drags.
    let at = |x: f32| point(px(x), px(300.));
    cx.simulate_event(FileDropEvent::Entered { position: at(3.), paths: ExternalPaths(vec!["/tmp/plan.pdf".into()].into()) });
    settle(cx);
    assert!(out(cx));
    cx.simulate_event(FileDropEvent::Pending { position: at(120.) });
    settle(cx);
    assert!(cx.debug_bounds("shelf-well").is_some());
    cx.simulate_event(FileDropEvent::Submit { position: at(120.) });
    cx.simulate_event(FileDropEvent::Exited);
    settle(cx);
    assert_eq!(shelf(&b, cx)[0].thing, Thing::File("/tmp/plan.pdf".into()));
    assert!(!out(cx));
}

#[gpui::test]
fn only_the_rows_in_sight_are_built(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let now = baa_model::now() as i64;
    let space = b.read_with(cx, |b, _| b.session.active_space().unwrap());
    let ids: Vec<i64> = b.read_with(cx, |b, _| {
        let step = |n: i64| Step {
            tab: TabId(9000 + n as u64),
            space,
            url: "https://a.example/",
            title: "A",
            icon: "",
            at: now - 1000 + n,
            opener: None,
            typed: true,
            in_place: false,
            back: false,
        };
        (0..50).map(|n| b.store().unwrap().trail_step(&step(n)).unwrap().unwrap()).collect()
    });
    b.update_in(cx, |b, window, cx| b.open_library(Section::Trails, window, cx));
    settle(cx);
    let row = |id: i64, cx: &mut VisualTestContext| {
        let name: &'static str = Box::leak(format!("library-trail-{id}").into_boxed_str());
        cx.debug_bounds(name)
    };
    let (oldest, newest) = (ids[0], ids[49]);
    let list = cx.debug_bounds("library-list").unwrap();
    let first = row(newest, cx).unwrap();
    assert!(list.contains(&first.center()) && first.size.width > list.size.width - gpui::px(30.), "{first:?} in {list:?}");
    assert!(row(oldest, cx).is_none());

    // ↑ from the search goes to the last one.
    cx.simulate_keystrokes("up");
    settle(cx);
    assert!(list.contains(&row(oldest, cx).unwrap().center()));
    assert!(row(newest, cx).is_none());
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert_eq!(b.read_with(cx, |b, _| b.trails.map.as_ref().unwrap().trail), oldest);
}

#[gpui::test]
fn a_page_that_repeats_its_title_changes_nothing(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let (_, tab) = walked(&b, cx);
    b.update_in(cx, |b, window, cx| b.open_library(Section::Trails, window, cx));
    settle(cx);
    let told = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = told.clone();
    cx.update(|_, cx| cx.observe(&b, move |_, _| count.set(count.get() + 1)).detach());
    let read = b.read_with(cx, |b, _| b.trail_items());
    let page = page(&b, tab, cx);
    let says = |title: &str, cx: &mut VisualTestContext| {
        page.update(cx, |_, cx| cx.emit(PageEvent::TitleChanged(title.into())));
        cx.run_until_parked();
    };
    says("times", cx);
    assert_eq!(told.get(), 0);
    // What says nothing of the trail does not read it again.
    page.update(cx, |_, cx| cx.emit(PageEvent::FaviconChanged(None)));
    cx.run_until_parked();
    assert!(b.read_with(cx, |b, _| std::rc::Rc::ptr_eq(&read, &b.trail_items())));

    says("New times", cx);
    assert!(told.get() > 0);
    let named = |b: &Browser<MockHost>| b.trails.list.iter().any(|w| w.trail.visits.iter().any(|v| v.title == "New times"));
    assert!(b.read_with(cx, |b, _| named(b) && !std::rc::Rc::ptr_eq(&read, &b.trail_items())));
}
