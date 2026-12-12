//! Browser view driven through real keystrokes against `MockHost`.

use baa_model::{Store, Zone};
use baa_web::{PageEvent, WebHost};
use gpui::{Entity, TestAppContext, VisualTestContext};

use crate::{actions::*, mock::MockHost, Browser};

fn browser(cx: &mut TestAppContext) -> (Entity<Browser<MockHost>>, &mut VisualTestContext) {
    cx.update(crate::init);
    cx.add_window_view(|window, cx| {
        Browser::new(
            MockHost::new(cx),
            Store::open(":memory:").unwrap(),
            window,
            cx,
        )
    })
}

/// A database file for the tests that open the store twice. It goes with its WAL files when
/// the test ends, pass or fail.
struct TempDb(std::path::PathBuf);

impl TempDb {
    fn new(name: &str) -> Self {
        let db = Self(std::env::temp_dir().join(format!("baa-ui-{name}-{}.db", std::process::id())));
        db.remove();
        db
    }

    fn remove(&self) {
        for ext in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{ext}", self.0.display()));
        }
    }
}

impl Drop for TempDb {
    fn drop(&mut self) {
        self.remove();
    }
}

fn urls(b: &Entity<Browser<MockHost>>, zone: Zone, cx: &mut VisualTestContext) -> Vec<String> {
    b.read_with(cx, |b, _| {
        let s = b.session();
        s.tabs(s.active_space().unwrap(), zone)
            .map(|t| t.url.clone())
            .collect()
    })
}

#[gpui::test]
fn command_bar_opens_tabs_and_creates_pages(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    cx.simulate_keystrokes("secondary-t");
    cx.simulate_input("example.com");
    cx.simulate_keystrokes("enter");
    cx.simulate_keystrokes("secondary-t");
    cx.simulate_input("rust lang");
    cx.simulate_keystrokes("enter");

    assert_eq!(
        urls(&b, Zone::Today, cx),
        [
            "https://www.google.com/search?q=rust+lang",
            "https://example.com/"
        ]
    );
    b.read_with(cx, |b, cx| {
        assert!(b.bar.is_none());
        assert_eq!(b.host.created.borrow().len(), 2);
        let visible: Vec<bool> = b
            .pages
            .values()
            .map(|(p, _)| p.read(cx).visible.get())
            .collect();
        assert_eq!(visible.iter().filter(|v| **v).count(), 1);
    });
}

#[gpui::test]
fn enter_while_composing_in_the_command_bar_commits_and_stays(cx: &mut TestAppContext) {
    use gpui::InputHandler;
    let (b, cx) = browser(cx);
    cx.simulate_keystrokes("secondary-t");
    cx.simulate_input("wiki ");
    let mut ime = crate::input::handler(&b, Browser::input_field, Browser::on_input_key);
    cx.update(|window, cx| ime.replace_and_mark_text_in_range(None, "にほん", Some(3..3), window, cx));
    cx.simulate_keystrokes("enter");
    b.read_with(cx, |b, _| assert_eq!(b.bar.as_ref().map(|b| b.field.text.as_str()), Some("wiki にほん")));
    assert!(urls(&b, Zone::Today, cx).is_empty());
    cx.simulate_keystrokes("enter");
    assert_eq!(urls(&b, Zone::Today, cx), ["https://www.google.com/search?q=wiki+%E3%81%AB%E3%81%BB%E3%82%93"]);
}

#[gpui::test]
fn the_input_method_types_into_the_rename_and_find_fields(cx: &mut TestAppContext) {
    use gpui::InputHandler;
    let (b, cx) = browser(cx);
    cx.simulate_keystrokes("secondary-t");
    cx.simulate_input("a.example");
    cx.simulate_keystrokes("enter");
    let mut ime = crate::input::handler(&b, Browser::input_field, Browser::on_input_key);
    b.update_in(cx, |b, window, cx| b.start_rename(window, cx));
    cx.update(|window, cx| ime.replace_text_in_range(None, "日本", window, cx));
    b.read_with(cx, |b, _| assert_eq!(b.renaming.as_ref().unwrap().text, "日本"));
    cx.simulate_keystrokes("escape");
    cx.dispatch_action(Find);
    cx.update(|window, cx| {
        ime.replace_and_mark_text_in_range(None, "に", None, window, cx);
        ime.replace_text_in_range(None, "日", window, cx);
    });
    b.read_with(cx, |b, _| {
        assert!(b.renaming.is_none());
        assert_eq!(b.find.as_ref().unwrap().text, "日");
    });
}

#[gpui::test]
fn edit_menu_undo_reaches_the_focused_field_and_not_the_page(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    cx.simulate_keystrokes("secondary-t");
    cx.simulate_input("abc");
    cx.dispatch_action(Undo);
    b.read_with(cx, |b, _| assert_eq!(b.bar.as_ref().unwrap().field.text, ""));
    cx.dispatch_action(Redo);
    b.read_with(cx, |b, _| assert_eq!(b.bar.as_ref().unwrap().field.text, "abc"));
    cx.simulate_keystrokes("secondary-z");
    b.read_with(cx, |b, _| assert_eq!(b.bar.as_ref().unwrap().field.text, ""));
    cx.simulate_input("a.example");
    cx.simulate_keystrokes("enter");
    cx.update(|window, cx| {
        assert!(!window.is_action_available(&Undo, cx), "the page keeps ⌘Z and its own undo");
    });
}

#[gpui::test]
fn address_mode_navigates_in_place(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    cx.simulate_keystrokes("secondary-t");
    cx.simulate_input("a.example");
    cx.simulate_keystrokes("enter");
    cx.simulate_keystrokes("secondary-l");
    // Prefilled URL is selected: typing replaces it.
    cx.simulate_input("b.example");
    cx.simulate_keystrokes("enter");
    assert_eq!(urls(&b, Zone::Today, cx), ["https://b.example/"]);
    b.read_with(cx, |b, cx| {
        let (page, _) = b.pages.values().next().unwrap();
        assert_eq!(page.read(cx).url.borrow().as_str(), "https://b.example/");
    });
}

#[gpui::test]
fn close_reopen_pin_and_tab_navigation(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    for host in ["a.example", "b.example", "c.example"] {
        cx.simulate_keystrokes("secondary-t");
        cx.simulate_input(host);
        cx.simulate_keystrokes("enter");
    }
    cx.dispatch_action(GoToTab(2));
    cx.dispatch_action(TogglePin);
    assert_eq!(urls(&b, Zone::Pinned, cx), ["https://a.example/"]);

    cx.dispatch_action(LastTab);
    cx.dispatch_action(CloseTab);
    assert_eq!(urls(&b, Zone::Today, cx), ["https://c.example/"]);
    cx.dispatch_action(ReopenClosedTab);
    assert_eq!(
        urls(&b, Zone::Today, cx),
        ["https://c.example/", "https://b.example/"]
    );
    b.read_with(cx, |b, _| assert_eq!(b.pages.len(), 3));
}

#[gpui::test]
fn spaces_isolate_profiles_and_delete_cleanly(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    cx.dispatch_action(NewSpace);
    cx.run_until_parked();
    assert!(b.read_with(cx, |b, _| b.renaming.is_some() && b.bar.is_none()), "a new Space is named in place");
    cx.simulate_input("💼 Work");
    cx.simulate_keystrokes("enter");
    assert!(b.read_with(cx, |b, _| b.renaming.is_none()));
    cx.simulate_keystrokes("secondary-t");
    cx.simulate_input("work.example");
    cx.simulate_keystrokes("enter");
    b.read_with(cx, |b, _| {
        let s = b.session();
        let work = s.space(s.active_space().unwrap()).unwrap();
        assert_eq!((work.icon.as_str(), work.name.as_str()), ("💼", "Work"));
        assert_eq!(s.spaces().len(), 2);
        assert_ne!(s.spaces()[0].profile, work.profile);
        assert_eq!(b.host.created.borrow()[0].0, work.profile);
    });

    cx.dispatch_action(GoToSpace(0));
    b.read_with(cx, |b, _| {
        assert_eq!(b.session().active_space(), Some(b.session().spaces()[0].id))
    });

    cx.dispatch_action(NextSpace);
    let work_profile = b.read_with(cx, |b, _| b.active_space().unwrap().profile);
    cx.simulate_keystrokes("secondary-t");
    cx.simulate_input("delete space");
    cx.simulate_keystrokes("down enter");
    cx.run_until_parked();
    b.read_with(cx, |b, _| {
        assert_eq!(b.session().spaces().len(), 2, "the command only asks, in Settings");
        assert!(b.settings_window.is_some());
    });
    b.update_in(cx, |b, window, cx| {
        let id = b.session.active_space().unwrap();
        b.delete_space(id, window, cx)
    });
    b.read_with(cx, |b, _| {
        assert_eq!(b.session().spaces().len(), 1);
        assert!(b.pages.is_empty(), "work page dropped");
        assert_eq!(*b.host.deleted.borrow(), [work_profile]);
    });
}

#[gpui::test]
fn zoom_steps_the_ladder_per_tab(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    for host in ["a.example", "b.example"] {
        cx.simulate_keystrokes("secondary-t");
        cx.simulate_input(host);
        cx.simulate_keystrokes("enter");
    }
    let zooms = |b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext| {
        b.read_with(cx, |b, cx| {
            let mut z: Vec<f64> = b
                .pages
                .values()
                .map(|(p, _)| p.read(cx).zoom.get())
                .collect();
            z.sort_by(f64::total_cmp);
            z
        })
    };
    cx.dispatch_action(ZoomIn);
    cx.dispatch_action(ZoomIn);
    assert_eq!(zooms(&b, cx), [1.0, 1.25]);
    for _ in 0..4 {
        cx.dispatch_action(ZoomOut);
    }
    assert_eq!(zooms(&b, cx), [0.8, 1.0]);
    cx.dispatch_action(ZoomReset);
    assert_eq!(zooms(&b, cx), [1.0, 1.0]);
}

#[gpui::test]
fn page_events_update_the_session(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    // The background tab as it is when nothing groups it: tests_autogroup has the grouping.
    b.update(cx, |b, _| b.settings.groups.link_groups = false);
    cx.simulate_keystrokes("secondary-t");
    cx.simulate_input("a.example");
    cx.simulate_keystrokes("enter");
    let page = b.read_with(cx, |b, _| b.pages.values().next().unwrap().0.clone());
    page.update(cx, |_, cx| {
        cx.emit(PageEvent::TitleChanged("A".into()));
        cx.emit(PageEvent::UrlChanged("https://a.example/next".into()));
        cx.emit(PageEvent::LoadingChanged(true));
        cx.emit(PageEvent::OpenRequested {
            url: "https://popup.example".into(),
            from_user_gesture: true,
            background: true,
        });
    });
    cx.run_until_parked();
    b.read_with(cx, |b, _| {
        let s = b.session();
        let tabs: Vec<_> = s.tabs(s.active_space().unwrap(), Zone::Today).collect();
        assert_eq!(tabs.len(), 2);
        assert_eq!(tabs[0].url, "https://popup.example");
        assert_eq!(
            (tabs[1].title.as_str(), tabs[1].url.as_str()),
            ("A", "https://a.example/next")
        );
        assert_eq!(b.new_tabs, 1, "the background tab is announced");
    });
    page.update(cx, |_, cx| cx.emit(PageEvent::Closed));
    cx.run_until_parked();
    assert_eq!(urls(&b, Zone::Today, cx), ["https://popup.example"]);
}

#[gpui::test]
fn session_survives_restart_and_restores_lazily(cx: &mut TestAppContext) {
    let db = TempDb::new("restart");
    cx.update(crate::init);
    let open = |cx: &mut TestAppContext| {
        let path = db.0.clone();
        cx.add_window_view(move |window, cx| {
            Browser::new(MockHost::new(cx), Store::open(path).unwrap(), window, cx)
        })
        .0
    };
    let first = open(cx);
    let vcx = &mut VisualTestContext::from_window(*cx.windows().last().unwrap(), cx);
    for host in ["a.example", "b.example"] {
        vcx.simulate_keystrokes("secondary-t");
        vcx.simulate_input(host);
        vcx.simulate_keystrokes("enter");
    }
    drop(first);
    vcx.update(|window, _| window.remove_window());
    vcx.run_until_parked();

    let second = open(cx);
    second.read_with(cx, |b, _| {
        let s = b.session();
        let urls: Vec<_> = s
            .tabs(s.active_space().unwrap(), Zone::Today)
            .map(|t| t.url.as_str())
            .collect();
        assert_eq!(urls, ["https://b.example/", "https://a.example/"]);
        // Only the active tab gets a page at launch.
        assert_eq!(
            *b.host.created.borrow(),
            [(
                b.active_space().unwrap().profile,
                "https://b.example/".to_string()
            )]
        );
    });
}

#[gpui::test]
fn the_sidebar_comes_back_as_it_was_left(cx: &mut TestAppContext) {
    let db = TempDb::new("sidebar");
    cx.update(crate::init);
    let open = |cx: &mut TestAppContext| {
        let path = db.0.clone();
        cx.add_window_view(move |window, cx| Browser::new(MockHost::new(cx), Store::open(path).unwrap(), window, cx)).0
    };
    let first = open(cx);
    let vcx = &mut VisualTestContext::from_window(*cx.windows().last().unwrap(), cx);
    vcx.dispatch_action(NewSpace);
    vcx.simulate_keystrokes("enter");
    vcx.dispatch_action(ToggleSidebar);
    vcx.run_until_parked();
    let left = first.read_with(vcx, |b, _| {
        assert_eq!(b.session().spaces().len(), 2);
        assert!(!b.sidebar_open);
        b.session().active_space()
    });
    assert_eq!(left, first.read_with(vcx, |b, _| b.session().spaces().last().map(|s| s.id)), "the new Space is the one shown");
    drop(first);

    let second = open(cx);
    second.read_with(cx, |b, _| {
        assert_eq!(b.session().active_space(), left, "the Space that was shown");
        use crate::motion::Feel;
        let (pill, sel) = (("space-pill", 0), ("space-sel", left.unwrap().0));
        assert_eq!(b.motion.target(pill, Feel::Glide), Some(crate::browser::SPACE_DOT), "the dots' pill sits on it, the second dot");
        assert_eq!(b.motion.target(sel, Feel::Glide), Some(1.), "and its dot is the lit one");
        assert_eq!(b.slide.value(), 0., "nothing slides in at launch");
        assert!(!b.sidebar_open && !b.docked() && b.sidebar_w.target() == 0., "and the sidebar still collapsed");
    });
}

#[gpui::test]
fn an_update_card_shows_once_one_is_ready_and_drives_the_updater(cx: &mut TestAppContext) {
    use std::{cell::Cell, rc::Rc};
    let (b, cx) = browser(cx);
    let (automatic, installs) = (Rc::new(Cell::new(true)), Rc::new(Cell::new(0)));
    cx.update(|_, cx| {
        let (get, set, count) = (automatic.clone(), automatic.clone(), installs.clone());
        cx.set_global(crate::Updater {
            automatic: Box::new(move || get.get()),
            set_automatic: Box::new(move |on| set.set(on)),
            install: Box::new(move || count.set(count.get() + 1)),
            check: Box::new(|| {}),
        });
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("update-card").is_none(), "nothing to show until an update is downloaded");

    b.update(cx, |b, cx| b.update_ready(cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("update-card").is_some());
    let click = |cx: &mut VisualTestContext, selector: &'static str| {
        let at = cx.debug_bounds(selector).unwrap_or_else(|| panic!("nothing is drawn as {selector}")).center();
        cx.simulate_click(at, gpui::Modifiers::none());
        cx.run_until_parked();
    };
    click(cx, "update-automatic");
    assert!(!automatic.get(), "the checkbox turns the updater's own checks off");
    click(cx, "update-automatic");
    assert!(automatic.get(), "and on again");
    assert_eq!(installs.get(), 0);
    click(cx, "update-install");
    assert_eq!(installs.get(), 1);
}

#[gpui::test]
fn unreadable_saved_data_is_said_in_the_window_and_nothing_is_saved(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let readable = TempDb::new("readable");
    Store::open(&readable.0).unwrap();
    for key in ["session", "settings"] {
        let db = TempDb::new(&format!("unreadable-{key}"));
        Store::open(&db.0).unwrap().save_session(&baa_model::Session::first_run()).unwrap();
        rusqlite::Connection::open(&db.0).unwrap().execute("INSERT OR REPLACE INTO kv VALUES (?1, X'00FF')", [key]).unwrap();
        let (b, cx) = cx.add_window_view(|window, cx| Browser::new(MockHost::new(cx), Store::open(&db.0).unwrap(), window, cx));
        cx.run_until_parked();
        b.read_with(cx, |b, _| assert!(b.data_notice && b.store().is_none(), "{key}: this run saves nothing"));
        assert!(cx.debug_bounds("data-notice").is_some(), "{key}");
        cx.executor().advance_clock(std::time::Duration::from_secs(60));
        cx.run_until_parked();
        let ok = cx.debug_bounds("data-notice-ok").expect("a button to dismiss it").center();
        cx.simulate_click(ok, gpui::Modifiers::none());
        cx.run_until_parked();
        assert!(cx.debug_bounds("data-notice").is_none(), "{key}");
    }
    let (b, cx) = cx.add_window_view(|window, cx| Browser::new(MockHost::new(cx), Store::open(&readable.0).unwrap(), window, cx));
    cx.run_until_parked();
    b.read_with(cx, |b, _| assert!(!b.data_notice && b.store().is_some()));
    assert!(cx.debug_bounds("data-notice").is_none());
}

#[gpui::test]
fn a_left_sidebar_runs_the_full_height_with_the_traffic_lights(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    cx.run_until_parked();
    let toolbar = cx.debug_bounds("toolbar").expect("the sidebar brings the toolbar");
    let header = cx.debug_bounds("header").expect("the URL row stays, above the page");
    assert_eq!(f32::from(toolbar.top()), 0., "the sidebar starts at the window's top");
    assert!(header.left() >= toolbar.right(), "the URL row is over the page, not the sidebar");
    assert_eq!(b.read_with(cx, |b, _| b.lights), Some((16., crate::browser::LIGHTS_TOP)), "in the sidebar's top row, where launch put them");

    cx.dispatch_action(ToggleSidebar);
    // Frames only draw when asked under test: skip the fold.
    b.update(cx, |b, cx| {
        b.sidebar_w.snap(0.);
        cx.notify();
    });
    cx.run_until_parked();
    let (x, _) = b.read_with(cx, |b, _| b.lights).unwrap();
    assert!(x < -100., "collapsed, the lights are off the window: {x}");

    // They ride the revealed card in.
    b.update(cx, |b, cx| {
        b.reveal.snap(1.);
        cx.notify();
    });
    cx.run_until_parked();
    let at = b.read_with(cx, |b, _| b.lights).unwrap();
    assert_eq!(at, (crate::browser::INSET + 17., crate::browser::INSET + 5. + crate::browser::LIGHTS_TOP), "inside the card's top-left");
}

#[gpui::test]
fn collapsed_sidebar_reveals_from_the_window_edge(cx: &mut TestAppContext) {
    use gpui::{point, px, Modifiers};
    let (b, cx) = browser(cx);
    cx.dispatch_action(ToggleSidebar);
    cx.run_until_parked();

    cx.simulate_mouse_move(point(px(2.), px(300.)), None, Modifiers::none());
    assert!(
        b.read_with(cx, |b, _| b.reveal_hovered()),
        "edge hover opens the card"
    );

    // The inset gap at the edge and a little past the card keep it out.
    for x in [0., 5., 250.] {
        cx.simulate_mouse_move(point(px(x), px(300.)), None, Modifiers::none());
        assert!(b.read_with(cx, |b, _| b.reveal_hovered()), "still out at x = {x}");
    }

    // Leaving it closes it only after the linger delay.
    cx.simulate_mouse_move(point(px(700.), px(300.)), None, Modifiers::none());
    assert!(!b.read_with(cx, |b, _| b.reveal_hovered()));

    // Further out than the edge zone does not open it.
    cx.simulate_mouse_move(point(px(40.), px(300.)), None, Modifiers::none());
    assert!(!b.read_with(cx, |b, _| b.reveal_hovered()));
}

#[gpui::test]
fn a_click_in_the_peek_card_keeps_it_open_and_one_on_the_scrim_closes_it(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    cx.simulate_keystrokes("secondary-t");
    cx.simulate_input("a.example");
    cx.simulate_keystrokes("enter");
    let page = b.read_with(cx, |b, _| b.pages.values().next().unwrap().0.clone());
    page.update(cx, |_, cx| {
        cx.emit(PageEvent::OpenRequested { url: "https://accounts.example".into(), from_user_gesture: true, background: false })
    });
    cx.run_until_parked();
    let card = cx.debug_bounds("peek-card").expect("the card renders");
    cx.simulate_click(card.center(), gpui::Modifiers::none());
    assert!(b.read_with(cx, |b, _| b.peek.is_some()), "a click on a still-blank page is the page's");
    let scrim = gpui::point(card.left() - gpui::px(10.), card.center().y);
    cx.simulate_click(scrim, gpui::Modifiers::none());
    assert!(b.read_with(cx, |b, _| b.peek.is_none()), "the scrim still dismisses");
}

#[gpui::test]
fn favorites_fill_their_row_four_at_most(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let add = |n: usize, b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext| {
        b.update(cx, |b, _| {
            let space = b.session.active_space().unwrap();
            for i in 0..n {
                let tab = b.session.open_tab(space, &format!("https://f{i}.example"), 0);
                b.session.move_tab(tab, space, Zone::Favorite, usize::MAX);
            }
        });
        b.update_in(cx, |b, window, cx| b.sync(window, cx));
        cx.run_until_parked();
    };
    const NAMES: [&str; 5] = ["favorite-0", "favorite-1", "favorite-2", "favorite-3", "favorite-4"];
    let width = |i: usize, cx: &mut VisualTestContext| f32::from(cx.debug_bounds(NAMES[i]).unwrap().size.width);
    add(2, &b, cx);
    let two = width(0, cx);
    assert_eq!(two, width(1, cx));
    add(3, &b, cx);
    let (four, last) = (width(0, cx), width(4, cx));
    assert!(four < two, "four share a row: {four} vs {two}");
    assert!(last > two, "the fifth starts a row of its own and fills it: {last}");
    let (a, e) = (cx.debug_bounds("favorite-0").unwrap(), cx.debug_bounds("favorite-4").unwrap());
    assert!(e.top() > a.top(), "the fifth wraps");
}

#[gpui::test]
fn links_that_open_a_tab_peek_and_expand_into_one(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    cx.simulate_keystrokes("secondary-t");
    cx.simulate_input("a.example");
    cx.simulate_keystrokes("enter");
    let page = b.read_with(cx, |b, _| b.pages.values().next().unwrap().0.clone());
    page.update(cx, |_, cx| {
        cx.emit(PageEvent::OpenRequested {
            url: "https://peek.example".into(),
            from_user_gesture: true,
            background: false,
        })
    });
    cx.run_until_parked();
    // A preview, not a tab.
    assert_eq!(urls(&b, Zone::Today, cx), ["https://a.example/"]);
    let peek = b.read_with(cx, |b, _| b.peek.as_ref().unwrap().page.clone());
    assert_eq!(peek.read_with(cx, |p, _| p.radius.get()), 12.0);
    assert!(peek.read_with(cx, |p, _| p.floating.get()), "over the page's native view");

    cx.dispatch_action(ExpandPeek);
    cx.run_until_parked();
    assert_eq!(urls(&b, Zone::Today, cx), ["https://peek.example", "https://a.example/"]);
    b.read_with(cx, |b, cx| {
        assert!(b.peek.is_none());
        // The same live page, now a tab, with the page card's corners.
        let tab = b.active_tab().unwrap();
        assert_eq!(b.pages[&tab].0, peek);
        assert_eq!(peek.read(cx).radius.get(), crate::browser::PAGE_RADIUS);
        assert_eq!(peek.read(cx).moved.get(), 1);
        assert!(!peek.read(cx).floating.get());
    });
}

#[gpui::test]
fn escape_closes_a_peek_and_background_links_stay_behind(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    // The background tab as it is when nothing groups it: tests_autogroup has the grouping.
    b.update(cx, |b, _| b.settings.groups.link_groups = false);
    cx.simulate_keystrokes("secondary-t");
    cx.simulate_input("a.example");
    cx.simulate_keystrokes("enter");
    let page = b.read_with(cx, |b, _| b.pages.values().next().unwrap().0.clone());
    page.update(cx, |_, cx| {
        cx.emit(PageEvent::OpenRequested {
            url: "https://later.example".into(),
            from_user_gesture: true,
            background: true,
        });
        cx.emit(PageEvent::OpenRequested {
            url: "https://peek.example".into(),
            from_user_gesture: true,
            background: false,
        });
    });
    cx.run_until_parked();
    b.read_with(cx, |b, _| {
        let s = b.session();
        assert_eq!(
            s.tab(b.active_tab().unwrap()).unwrap().url,
            "https://a.example/",
            "a background tab does not take over"
        );
        assert!(b.peek.is_some());
    });
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(b.read_with(cx, |b, _| b.peek.is_none()));
    assert_eq!(urls(&b, Zone::Today, cx), ["https://later.example", "https://a.example/"]);
}

#[gpui::test]
fn external_links_open_in_lil_baa_and_move_into_the_browser(cx: &mut TestAppContext) {
    use crate::lil_baa::LilBaa;
    let (b, vcx) = browser(cx);
    b.update(vcx, |b, cx| b.open_external("https://elsewhere.example", cx));
    vcx.run_until_parked();
    assert!(urls(&b, Zone::Today, vcx).is_empty(), "not a tab yet");
    let lil = cx
        .windows()
        .into_iter()
        .find_map(|w| w.downcast::<LilBaa<MockHost>>())
        .expect("a lil-baa window");
    lil.update(cx, |lil, window, cx| lil.open_in_browser(window, cx)).unwrap();
    cx.run_until_parked();
    assert!(lil.update(cx, |_, _, _| ()).is_err(), "the small window closed");
    let vcx = &mut VisualTestContext::from_window(b.read_with(cx, |b, _| b.window_handle()), cx);
    assert_eq!(urls(&b, Zone::Today, vcx), ["https://elsewhere.example"]);
    b.read_with(vcx, |b, cx| {
        let page = &b.pages[&b.active_tab().unwrap()].0;
        assert_eq!(page.read(cx).moved.get(), 1, "the live page moved windows");
    });
}

fn open_requested(url: &str) -> PageEvent {
    PageEvent::OpenRequested { url: url.into(), from_user_gesture: true, background: false }
}

const PAGE_SUPPLIED: [&str; 2] = ["data:text/html,x", "baa://flags"];

#[gpui::test]
fn links_a_peek_opens_adopt_chromes_tab_and_are_never_loaded(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let page = open_page(&b, "a.example", cx);
    page.update(cx, |_, cx| cx.emit(open_requested("https://peek.example")));
    cx.run_until_parked();
    for url in PAGE_SUPPLIED {
        let peek = b.read_with(cx, |b, _| b.peek.as_ref().unwrap().page.clone());
        peek.update(cx, |_, cx| cx.emit(open_requested(url)));
        cx.run_until_parked();
        assert!(peek.read_with(cx, |p, _| p.loads.borrow().is_empty()), "{url} is not loaded in the card");
    }
    b.read_with(cx, |b, cx| {
        assert_eq!(*b.host.supplied.borrow(), ["https://peek.example", PAGE_SUPPLIED[0], PAGE_SUPPLIED[1]]);
        assert!(b.pages.values().all(|(p, _)| p.read(cx).loads.borrow().is_empty()));
        assert!(b.settings_window.is_none(), "baa://flags from a page opens no settings");
    });
}

#[gpui::test]
fn links_lil_baa_opens_become_adopted_tabs_and_are_never_loaded(cx: &mut TestAppContext) {
    use crate::lil_baa::LilBaa;
    let (b, vcx) = browser(cx);
    b.update(vcx, |b, cx| b.open_external("https://elsewhere.example", cx));
    vcx.run_until_parked();
    let lil = cx.windows().into_iter().find_map(|w| w.downcast::<LilBaa<MockHost>>()).expect("a lil-baa window");
    let page = lil.update(cx, |lil, _, _| lil.page.clone().unwrap()).unwrap();
    for url in PAGE_SUPPLIED {
        page.update(cx, |_, cx| cx.emit(open_requested(url)));
        cx.run_until_parked();
    }
    assert!(page.read_with(cx, |p, _| p.loads.borrow().is_empty()));
    let vcx = &mut VisualTestContext::from_window(b.read_with(cx, |b, _| b.window_handle()), cx);
    assert_eq!(urls(&b, Zone::Today, vcx), [PAGE_SUPPLIED[1], PAGE_SUPPLIED[0]]);
    b.read_with(vcx, |b, cx| {
        assert_eq!(*b.host.supplied.borrow(), PAGE_SUPPLIED);
        assert!(b.pages.values().all(|(p, _)| p.read(cx).loads.borrow().is_empty()));
    });
}

#[gpui::test]
fn a_two_finger_swipe_switches_spaces(cx: &mut TestAppContext) {
    use gpui::{point, px, Modifiers, ScrollDelta, ScrollWheelEvent, TouchPhase};
    let (b, cx) = browser(cx);
    // One Space: the content does not follow the fingers, there being nowhere to go.
    b.update_in(cx, |b, window, cx| {
        let at = |phase, dx: f32| ScrollWheelEvent {
            position: point(px(100.), px(300.)),
            delta: ScrollDelta::Pixels(point(px(dx), px(0.))),
            modifiers: Modifiers::none(),
            touch_phase: phase,
        };
        b.on_chrome_scroll(&at(TouchPhase::Started, 0.), window, cx);
        b.on_chrome_scroll(&at(TouchPhase::Moved, -120.), window, cx);
        assert_eq!(b.slide.value(), 0.0);
        b.on_chrome_scroll(&at(TouchPhase::Ended, 0.), window, cx);
    });
    cx.dispatch_action(NewSpace);
    cx.simulate_keystrokes("escape");
    let spaces = b.read_with(cx, |b, _| {
        b.session().spaces().iter().map(|s| s.id).collect::<Vec<_>>()
    });
    let swipe = |phase, dx: f32| ScrollWheelEvent {
        position: point(px(100.), px(300.)),
        delta: ScrollDelta::Pixels(point(px(dx), px(0.))),
        modifiers: Modifiers::none(),
        touch_phase: phase,
    };
    let right = |cx: &mut VisualTestContext| {
        b.update_in(cx, |b, window, cx| {
            b.on_chrome_scroll(&swipe(TouchPhase::Started, 0.), window, cx);
            b.on_chrome_scroll(&swipe(TouchPhase::Moved, 120.), window, cx);
            b.on_chrome_scroll(&swipe(TouchPhase::Ended, 0.), window, cx);
        })
    };
    right(cx);
    assert_eq!(b.read_with(cx, |b, _| b.session().active_space()), Some(spaces[0]));
    right(cx);
    b.read_with(cx, |b, _| {
        assert_eq!(b.session().active_space(), Some(spaces[1]), "past the first Space, the last, as ⌃⌥← goes");
        assert!(b.library.is_none(), "no Library past the first Space");
    });
    cx.dispatch_action(ShowDownloads);
    right(cx);
    b.read_with(cx, |b, _| {
        assert_eq!(b.session().active_space(), Some(spaces[0]), "in the Library too");
        assert_eq!(b.library.as_ref().map(|l| l.section), Some(crate::library::Section::Downloads), "which stays open");
    });
}

#[gpui::test]
fn typing_asks_chrome_for_matches_once_it_pauses(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    cx.simulate_keystrokes("secondary-t");
    cx.simulate_input("gh");
    b.read_with(cx, |b, _| assert!(b.host.autocompletes.borrow().is_empty(), "not before the delay"));
    cx.executor().advance_clock(std::time::Duration::from_millis(200));
    cx.run_until_parked();
    // One request for the settled text, not one per keystroke.
    b.read_with(cx, |b, _| assert_eq!(*b.host.autocompletes.borrow(), ["gh"]));
    let m = |text: &str, search| baa_web::Suggestion { url: String::new(), text: text.into(), description: String::new(), search };
    b.update(cx, |b, cx| b.host.suggest(vec![m("gh cli", true), m("github.com", false), m("gh pages", true)], cx));
    cx.run_until_parked();
    b.read_with(cx, |b, _| assert_eq!(b.bar.as_ref().unwrap().matches.len(), 3));
    cx.simulate_keystrokes("down enter");
    assert_eq!(urls(&b, Zone::Today, cx), ["https://www.google.com/search?q=gh+cli"]);
}

#[gpui::test]
fn folders_are_named_in_place_and_favorites_follow_every_space(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    cx.simulate_keystrokes("secondary-t");
    cx.simulate_input("a.example");
    cx.simulate_keystrokes("enter");
    let tab = b.read_with(cx, |b, _| b.active_tab().unwrap());

    b.update_in(cx, |b, window, cx| b.new_folder(Some(tab), None, window, cx));
    cx.simulate_input("Reading");
    cx.simulate_keystrokes("enter");
    b.read_with(cx, |b, _| {
        let s = b.session();
        let folder = s.folders(s.active_space().unwrap()).next().unwrap();
        assert_eq!(folder.name, "Reading");
        assert_eq!(s.folder_tabs(folder.id).next().unwrap().id, tab);
        assert!(b.renaming.is_none());
    });

    b.update_in(cx, |b, window, cx| {
        let space = b.session.active_space().unwrap();
        b.session.move_tab(tab, space, Zone::Favorite, 0);
        b.new_space(window, cx);
        b.close_overlays(window, cx);
        b.activate_tab(tab, window, cx);
    });
    b.read_with(cx, |b, _| {
        let s = b.session();
        assert_eq!(s.active_space(), Some(s.spaces()[1].id), "a favourite opens where you are");
        assert_eq!(b.active_tab(), Some(tab));
    });
}

#[gpui::test]
fn rows_grow_in_and_collapse_out(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    cx.simulate_keystrokes("secondary-t");
    cx.simulate_input("a.example");
    cx.simulate_keystrokes("enter");
    cx.simulate_keystrokes("secondary-t");
    cx.simulate_input("b.example");
    cx.simulate_keystrokes("enter");
    let tab = b.read_with(cx, |b, _| {
        let tab = b.active_tab().unwrap();
        assert!(b.motion.get(("tab-in", tab.0), crate::motion::Feel::Glide) > 0.9, "a new row starts hidden");
        tab
    });
    cx.simulate_keystrokes("secondary-w");
    b.read_with(cx, |b, _| {
        let ghost = b.ghosts.iter().find(|g| g.id == tab).expect("the closed row lingers");
        assert_eq!((ghost.list.1, ghost.index), (Zone::Today, 0));
    });
}

#[gpui::test]
fn copying_the_url_flashes_a_check(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    cx.simulate_keystrokes("secondary-t");
    cx.simulate_input("a.example");
    cx.simulate_keystrokes("enter");
    cx.dispatch_action(CopyUrl);
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
        Some("https://a.example/")
    );
    let copied = |cx: &mut VisualTestContext| {
        b.read_with(cx, |b, _| b.motion.target(("copied", 0), crate::motion::Feel::Glide).unwrap_or(0.0))
    };
    assert_eq!(copied(cx), 1.0);
    cx.executor().advance_clock(std::time::Duration::from_millis(1300));
    cx.run_until_parked();
    assert_eq!(copied(cx), 0.0, "the check goes away on its own");
}

fn open_page(b: &Entity<Browser<MockHost>>, url: &str, cx: &mut VisualTestContext) -> Entity<crate::mock::MockPage> {
    cx.simulate_keystrokes("secondary-t");
    cx.simulate_input(url);
    cx.simulate_keystrokes("enter");
    b.read_with(cx, |b, _| b.pages.get(&b.active_tab().unwrap()).unwrap().0.clone())
}

#[gpui::test]
fn page_dialogs_take_the_keyboard_and_answer_the_page(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let page = open_page(&b, "a.example", cx);
    page.update(cx, |_, cx| {
        cx.emit(PageEvent::Dialog(baa_web::Dialog {
            id: 3,
            kind: baa_web::DialogKind::Prompt,
            message: "Name?".into(),
            default_text: "old".into(),
            title: String::new(),
            ok_label: String::new(),
            cancel_label: String::new(),
            check_label: String::new(),
        }))
    });
    cx.run_until_parked();
    // The default text is selected, so typing replaces it.
    cx.simulate_input("sam");
    cx.executor().advance_clock(crate::prompts::ACTIVATION_DELAY);
    cx.simulate_keystrokes("enter");
    page.update(cx, |_, cx| {
        cx.emit(PageEvent::Dialog(baa_web::Dialog {
            id: 4,
            kind: baa_web::DialogKind::Confirm,
            message: "Sure?".into(),
            default_text: String::new(),
            title: String::new(),
            ok_label: String::new(),
            cancel_label: String::new(),
            check_label: String::new(),
        }))
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("escape");
    page.read_with(cx, |p, _| {
        let answer = |ok, text: &str| baa_web::DialogAnswer { ok, text: text.into(), ..Default::default() };
        assert_eq!(*p.answered.borrow(), [(3, answer(true, "sam")), (4, answer(false, ""))]);
    });
    b.read_with(cx, |b, _| assert!(b.active_dialog().is_none()));
}

#[gpui::test]
fn permission_requests_wait_for_an_answer(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let page = open_page(&b, "a.example", cx);
    page.update(cx, |_, cx| {
        for id in [7, 8] {
            cx.emit(PageEvent::PermissionRequested {
                id,
                origin: "https://a.example".into(),
                kinds: vec![baa_web::Permission::Camera],
            })
        }
        cx.emit(PageEvent::AskClosed(8));
    });
    cx.run_until_parked();
    b.update(cx, |b, cx| crate::prompts::Prompter::allow(b, true, cx));
    page.read_with(cx, |p, _| assert!(p.answers.borrow().is_empty(), "Allow waits out the activation delay"));
    cx.executor().advance_clock(crate::prompts::ACTIVATION_DELAY);
    b.update(cx, |b, cx| crate::prompts::Prompter::allow(b, true, cx));
    page.read_with(cx, |p, _| assert_eq!(*p.answers.borrow(), ["permission 7 true"]));
    b.read_with(cx, |b, _| assert!(b.asks.values().all(|a| a.permissions.is_empty())));
}

#[gpui::test]
fn visits_are_remembered_and_searchable(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let page = open_page(&b, "a.example", cx);
    page.update(cx, |_, cx| {
        cx.emit(PageEvent::UrlChanged("https://a.example/".into()));
        cx.emit(PageEvent::TitleChanged("Alpha".into()));
    });
    cx.run_until_parked();
    cx.dispatch_action(ShowHistory);
    cx.run_until_parked();
    b.read_with(cx, |b, _| {
        let bar = b.bar.as_ref().unwrap();
        assert_eq!(bar.mode, crate::command_bar::Mode::History);
        assert_eq!(bar.history[0].title, "Alpha");
    });
    cx.simulate_input("zzz");
    b.read_with(cx, |b, _| assert!(b.bar.as_ref().unwrap().history.is_empty()));
}

#[gpui::test]
fn the_window_frame_is_saved_once_a_resize_is_over(cx: &mut TestAppContext) {
    use gpui::{px, size};
    let (b, cx) = browser(cx);
    let saved = |cx: &mut VisualTestContext| b.read_with(cx, |b, _| b.store().unwrap().window_frame().unwrap());
    cx.simulate_resize(size(px(900.), px(700.)));
    cx.simulate_resize(size(px(1000.), px(640.)));
    cx.run_until_parked();
    assert_eq!(saved(cx), None, "not on every step of a drag");
    cx.executor().advance_clock(crate::browser::FRAME_SETTLE);
    cx.run_until_parked();
    let frame = saved(cx).expect("saved once it stayed put");
    assert_eq!(frame.frame[2..], [1000., 640.]);
}

#[gpui::test]
fn incognito_downloads_leave_no_record(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let list = b.read_with(cx, |b, _| b.host.downloads());
    for (id, ephemeral) in [(1, true), (2, false)] {
        list.update(cx, |list, cx| {
            list.upsert(baa_web::Download {
                id,
                url: "https://a.example/f.zip".into(),
                path: format!("/tmp/f{id}.zip"),
                received_bytes: 10,
                total_bytes: 10,
                state: baa_web::DownloadState::Complete,
                ephemeral,
                danger: None,
            });
            cx.notify();
        });
        cx.run_until_parked();
    }
    b.read_with(cx, |b, _| {
        let saved: Vec<String> = b.store().unwrap().downloads().unwrap().into_iter().map(|d| d.path).collect();
        assert_eq!(saved, ["/tmp/f2.zip"]);
        assert_eq!(b.saved_downloads.len(), 1);
    });
}

#[gpui::test]
fn clear_list_forgets_finished_downloads_and_an_incognito_window_writes_nothing(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let record = |path: &str| baa_model::DownloadRecord { path: path.into(), url: "https://a.example/f.zip".into(), bytes: 1, finished_at: 1 };
    b.update(cx, |b, cx| {
        b.store().unwrap().record_download(&record("/tmp/a.zip")).unwrap();
        b.saved_downloads = vec![record("/tmp/a.zip")];
        b.clear_downloads(cx);
        assert!(b.saved_downloads.is_empty() && b.store().unwrap().downloads().unwrap().is_empty());
    });
    // An incognito window has no store to write to.
    let (p, pcx) = crate::tests_windows::open(cx, true);
    p.update(pcx, |p, cx| {
        p.saved_downloads = vec![record("/tmp/b.zip")];
        p.clear_downloads(cx);
        assert!(p.store().is_none() && p.saved_downloads.is_empty());
    });
}

#[gpui::test]
fn a_dangerous_download_waits_for_keep_or_discard(cx: &mut TestAppContext) {
    use gpui::Modifiers;
    let (b, cx) = browser(cx);
    let list = b.read_with(cx, |b, _| b.host.downloads());
    for (id, danger) in [(1, baa_web::DangerKind::Dangerous), (2, baa_web::DangerKind::Insecure)] {
        list.update(cx, |list, cx| {
            list.upsert(baa_web::Download {
                id,
                url: "https://a.example/f.exe".into(),
                path: format!("/tmp/f{id}.exe"),
                received_bytes: 10,
                total_bytes: 10,
                state: baa_web::DownloadState::InProgress,
                ephemeral: false,
                danger: Some(danger),
            });
            cx.notify();
        });
    }
    cx.run_until_parked();
    b.update_in(cx, |b, window, cx| b.toggle_popover(crate::prompts::Popover::Downloads, window, cx));
    cx.run_until_parked();
    let keep = cx.debug_bounds("download-keep-1").expect("the warning row has Keep");
    cx.simulate_click(keep.center(), Modifiers::none());
    let discard = cx.debug_bounds("download-discard-2").expect("and Discard");
    cx.simulate_click(discard.center(), Modifiers::none());
    b.read_with(cx, |b, _| {
        assert_eq!(*b.host.validated.borrow(), [1]);
        assert_eq!(*b.host.discarded.borrow(), [2]);
    });
}

#[gpui::test]
fn finished_downloads_are_kept_in_the_library(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let list = b.read_with(cx, |b, _| b.host.downloads());
    for state in [baa_web::DownloadState::InProgress, baa_web::DownloadState::Complete, baa_web::DownloadState::Complete] {
        list.update(cx, |list, cx| {
            list.upsert(baa_web::Download {
                id: 1,
                url: "https://a.example/f.zip".into(),
                path: "/tmp/f.zip".into(),
                received_bytes: 10,
                total_bytes: 10,
                state,
                ephemeral: false,
                danger: None,
            });
            cx.notify();
        });
        cx.run_until_parked();
    }
    b.read_with(cx, |b, _| {
        assert_eq!(b.saved_downloads.len(), 1, "saved once, when it finished");
        assert_eq!(b.store().unwrap().downloads().unwrap()[0].path, "/tmp/f.zip");
    });
    cx.dispatch_action(ShowDownloads);
    b.read_with(cx, |b, _| {
        assert_eq!(b.library.as_ref().map(|l| l.section), Some(crate::library::Section::Downloads));
        assert_eq!(b.sidebar_width(), crate::library::LIBRARY_WIDTH);
    });
    cx.dispatch_action(ShowDownloads);
    b.read_with(cx, |b, _| assert!(b.library.is_none()));
}

#[gpui::test]
fn typing_reaches_the_library_search(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    cx.dispatch_action(ShowDownloads);
    b.update_in(cx, |b, window, cx| window.focus(&b.library_focus, cx));
    cx.simulate_keystrokes("z i p");
    b.read_with(cx, |b, _| assert_eq!(b.library.as_ref().unwrap().search.text, "zip"));
    cx.simulate_keystrokes("escape");
    b.read_with(cx, |b, _| assert_eq!(b.library.as_ref().unwrap().search.text, ""));
}

#[gpui::test]
fn the_library_search_pastes_from_its_right_click_menu_and_clears_with_its_x(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    cx.dispatch_action(ShowDownloads);
    b.update_in(cx, |_, window, cx| window.blur(cx));
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("report\n2026.pdf\n".into()));
    b.read_with(cx, |b, _| b.host.menu_pick.set(Some(2)));
    let search = cx.debug_bounds("library-search").expect("the search is drawn").center();
    cx.simulate_mouse_down(search, gpui::MouseButton::Right, gpui::Modifiers::none());
    b.update_in(cx, |b, window, _| {
        assert_eq!(b.library.as_ref().unwrap().search.text, "report 2026.pdf", "the right-click gave the search the keyboard");
        assert!(b.library_focus.is_focused(window));
        assert!(!b.menu_open, "the field's menu is not the sidebar's");
    });
    let labels: Vec<String> = b.read_with(cx, |b, _| b.host.menus.borrow().last().unwrap().iter().filter_map(|i| match i {
        baa_web::MenuItem::Action { label, .. } => Some(label.clone()),
        _ => None,
    }).collect());
    assert_eq!(labels, ["Cut", "Copy", "Paste", "Select All"]);
    let x = cx.debug_bounds("field-clear").expect("a search with text has an ×").center();
    cx.simulate_click(x, gpui::Modifiers::none());
    b.read_with(cx, |b, _| assert_eq!(b.library.as_ref().unwrap().search.text, ""));
}

#[gpui::test]
fn an_opening_folder_pushes_today_down_with_it(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    for url in ["a.example", "b.example", "c.example"] {
        cx.simulate_keystrokes("secondary-t");
        cx.simulate_input(url);
        cx.simulate_keystrokes("enter");
    }
    let folder = b.update_in(cx, |b, window, cx| {
        let space = b.session.active_space().unwrap();
        let tabs: Vec<_> = b.session.tabs(space, Zone::Today).map(|t| t.id).collect();
        b.new_folder(Some(tabs[1]), None, window, cx);
        b.close_overlays(window, cx);
        let folder = b.session.folders(space).next().unwrap().id;
        b.session.move_to_folder(tabs[2], folder, 1);
        b.activate_tab(tabs[0], window, cx);
        for tab in &tabs {
            b.motion.from(("tab-in", tab.0), crate::motion::Feel::Glide, 0.0, 0.0);
        }
        b.set_folder_open(folder, false);
        b.folder_motion.clear();
        folder
    });
    cx.run_until_parked();
    let gap = |cx: &mut VisualTestContext| {
        let rows = cx.debug_bounds("folder-rows");
        let today = cx.debug_bounds("today-rule").unwrap();
        rows.map(|r| (f32::from(today.top() - r.bottom()), f32::from(r.size.height)))
    };
    for t in [0.25, 0.5, 0.75, 1.0] {
        b.update(cx, |b, cx| {
            b.set_folder_open(folder, true);
            b.folder_motion.insert(folder, crate::motion::Spring::new(t));
            b.folder_motion.get_mut(&folder).unwrap().set_target(1.0);
            cx.notify();
        });
        cx.run_until_parked();
        let (below, height) = gap(cx).expect("the folder's rows render");
        // Under the rows: the card's edge, then the gap above the rule.
        assert_eq!(below, 19., "TODAY stays the same distance under the rows at t={t}");
        // The rows, and the card's padding under them, which opens with the card.
        assert!((height - 86. * t).abs() < 1.5, "the rows are {height}px tall at t={t}, not grown with the spring");
    }
}

#[gpui::test]
fn a_subfolder_is_named_in_place_inside_its_parent(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    cx.simulate_keystrokes("secondary-t");
    cx.simulate_input("a.example");
    cx.simulate_keystrokes("enter");
    let tab = b.read_with(cx, |b, _| b.active_tab().unwrap());
    let parent = b.update_in(cx, |b, window, cx| {
        b.new_folder(None, None, window, cx);
        b.close_overlays(window, cx);
        let space = b.session.active_space().unwrap();
        let parent = b.session.folders(space).next().unwrap().id;
        b.set_folder_open(parent, false);
        b.new_folder(Some(tab), Some(parent), window, cx);
        parent
    });
    cx.simulate_input("Sub");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    b.read_with(cx, |b, _| {
        let s = b.session();
        let space = s.active_space().unwrap();
        let sub = s.subfolders(space, Some(parent)).next().expect("nested");
        assert_eq!(sub.name, "Sub");
        assert_eq!(s.tab(tab).unwrap().folder, Some(sub.id));
        assert!(!s.folder(parent).unwrap().collapsed, "the parent opens to show it");
    });
    assert!(cx.debug_bounds("folder-rows").is_some(), "the parent's rows render");
}

#[gpui::test]
fn a_subfolder_folds_with_its_parent(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    for url in ["a.example", "b.example", "c.example"] {
        cx.simulate_keystrokes("secondary-t");
        cx.simulate_input(url);
        cx.simulate_keystrokes("enter");
    }
    let parent = b.update_in(cx, |b, window, cx| {
        let space = b.session.active_space().unwrap();
        let tabs: Vec<_> = b.session.tabs(space, Zone::Today).map(|t| t.id).collect();
        let parent = b.session.add_folder(space, "Parent");
        let sub = b.session.add_subfolder(parent, "Sub").unwrap();
        b.session.move_to_folder(tabs[1], sub, 0);
        b.session.move_to_folder(tabs[2], sub, 1);
        // The active tab is not in either folder, so nothing stays shown for it.
        b.activate_tab(tabs[0], window, cx);
        for tab in &tabs {
            b.motion.from(("tab-in", tab.0), crate::motion::Feel::Glide, 0.0, 0.0);
        }
        parent
    });
    cx.run_until_parked();
    let height = |name: &'static str, cx: &mut VisualTestContext| cx.debug_bounds(name).map(|r| f32::from(r.size.height));
    let full = height("subfolder-rows", cx).expect("the subfolder's tabs render");
    // Closing (target 0) and opening (target 1) run through the same values of the spring.
    for (open, target) in [(false, 0.0), (true, 1.0)] {
        for t in [0.75, 0.5, 0.25] {
            b.update(cx, |b, cx| {
                b.set_folder_open(parent, open);
                b.folder_motion.insert(parent, crate::motion::Spring::new(t));
                b.folder_motion.get_mut(&parent).unwrap().set_target(target);
                cx.notify();
            });
            cx.run_until_parked();
            let row = height("subfolder-row", cx).expect("the subfolder row is there mid-fold");
            assert!((row - 36. * t).abs() < 1.5, "its row is {row}px at t={t}, open={open}");
            let rows = height("subfolder-rows", cx).unwrap();
            assert!(rows < full * t + 1.5, "its tabs fold too: {rows}px of {full} at t={t}, open={open}");
        }
    }
    b.update(cx, |b, cx| {
        b.set_folder_open(parent, false);
        b.folder_motion.clear();
        cx.notify();
    });
    cx.run_until_parked();
    assert!(height("subfolder-row", cx).is_none(), "a closed parent hides its subfolders");
}

#[gpui::test]
fn clicking_away_keeps_the_name_being_typed(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    cx.simulate_keystrokes("secondary-t");
    cx.simulate_input("a.example");
    cx.simulate_keystrokes("enter");
    let tab = b.read_with(cx, |b, _| b.active_tab().unwrap());
    b.update_in(cx, |b, window, cx| b.new_folder(Some(tab), None, window, cx));
    cx.simulate_input("Reading");
    cx.run_until_parked();
    cx.simulate_click(gpui::point(gpui::px(700.), gpui::px(400.)), gpui::Modifiers::none());
    b.read_with(cx, |b, _| {
        let s = b.session();
        assert!(b.renaming.is_none(), "the field closes");
        assert_eq!(s.folders(s.active_space().unwrap()).next().unwrap().name, "Reading");
    });
}

#[gpui::test]
fn an_extension_popup_opens_as_a_card_and_sizes_to_its_content(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let ext = baa_web::Extension {
        id: "ubo".into(),
        name: "uBO Lite".into(),
        icon: None,
        popup: Some("chrome-extension://ubo/popup.html".into()),
        options: None,
    };
    b.update(cx, |b, _| *b.host.extensions.borrow_mut() = vec![ext.clone()]);
    cx.simulate_keystrokes("secondary-t");
    cx.simulate_input("a.example");
    cx.simulate_keystrokes("enter");
    b.update_in(cx, |b, window, cx| b.open_extension(&ext, window, cx));
    b.read_with(cx, |b, _| {
        assert_eq!(*b.host.popups.borrow(), ["chrome-extension://ubo/popup.html".to_string()]);
    });
    let popup = b.read_with(cx, |b, _| b.peek.as_ref().unwrap().page.clone());

    // The card shows once the content's size holds still, already at that size;
    // later sizes apply at once, as in Chrome, never animating the page.
    let size = |w: f32, h: f32| PageEvent::PreferredSize(gpui::size(gpui::px(w), gpui::px(h)));
    let shown = |cx: &mut gpui::VisualTestContext| b.read_with(cx, |b, _| (b.peek.as_ref().unwrap().shown, b.peek.as_ref().unwrap().size));
    popup.update(cx, |_, cx| cx.emit(size(25., 25.)));
    cx.executor().advance_clock(std::time::Duration::from_millis(30));
    popup.update(cx, |_, cx| cx.emit(size(320., 410.)));
    cx.executor().advance_clock(std::time::Duration::from_millis(30));
    assert_eq!(shown(cx), (false, Some((320., 410.))), "still settling");
    cx.executor().advance_clock(std::time::Duration::from_millis(100));
    assert_eq!(shown(cx), (true, Some((320., 410.))));
    popup.update(cx, |_, cx| cx.emit(size(320., 300.)));
    cx.run_until_parked();
    assert_eq!(shown(cx), (true, Some((320., 300.))));

    // Its options page (or any page it opens) is a baa tab, and the popup closes.
    popup.update(cx, |_, cx| {
        cx.emit(PageEvent::OpenRequested {
            url: "chrome-extension://ubo/dashboard.html".into(),
            from_user_gesture: true,
            background: false,
        })
    });
    cx.run_until_parked();
    b.read_with(cx, |b, cx| {
        assert!(b.peek.is_none());
        assert_eq!(*b.active_page().unwrap().read(cx).url.borrow(), "chrome-extension://ubo/dashboard.html");
    });

    b.update(cx, |b, cx| b.toggle_extension_pin("ubo", cx));
    b.read_with(cx, |b, _| assert_eq!(b.settings.unpinned_extensions, ["ubo"]));
    b.update(cx, |b, cx| b.toggle_extension_pin("ubo", cx));
    b.read_with(cx, |b, _| assert!(b.settings.unpinned_extensions.is_empty()));
}

#[gpui::test]
fn tabs_chrome_opens_itself_open_in_baa(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let tabs = b.read_with(cx, |b, _| b.host.chrome_tabs.clone());
    tabs.update(cx, |tabs, cx| {
        tabs.0.push("chrome-extension://op/welcome.html".into());
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(urls(&b, Zone::Today, cx), ["chrome-extension://op/welcome.html"]);
    assert!(tabs.read_with(cx, |tabs, _| tabs.0.is_empty()));
}

#[gpui::test]
fn a_tab_menu_is_native_and_runs_the_picked_item(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    cx.simulate_keystrokes("secondary-t");
    cx.simulate_input("a.example");
    cx.simulate_keystrokes("enter");
    let tab = b.read_with(cx, |b, _| b.active_tab().unwrap());
    let labels = |b: &Browser<MockHost>| -> Vec<String> {
        b.host.menus.borrow().last().unwrap().iter().filter_map(|i| match i {
            baa_web::MenuItem::Action { label, .. } => Some(label.clone()),
            _ => None,
        }).collect()
    };
    // Dismissed: nothing happens.
    b.update_in(cx, |b, window, cx| b.open_menu(crate::browser::MenuKind::Tab(tab), gpui::point(gpui::px(10.), gpui::px(10.)), window, cx));
    cx.run_until_parked();
    let close = b.read_with(cx, |b, _| labels(b).iter().position(|l| l == "Close Tab").unwrap());
    assert!(b.read_with(cx, |b, _| b.session.tab(tab).is_some() && !b.menu_open));
    // Picking "Close Tab" closes it.
    b.update_in(cx, |b, window, cx| {
        b.host.menu_pick.set(Some(close));
        b.open_menu(crate::browser::MenuKind::Tab(tab), gpui::point(gpui::px(10.), gpui::px(10.)), window, cx)
    });
    cx.run_until_parked();
    assert!(b.read_with(cx, |b, _| b.session.tab(tab).is_none()));
}

#[gpui::test]
fn devtools_dock_beside_the_tab_and_go_with_it(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    cx.simulate_keystrokes("secondary-t");
    cx.simulate_input("a.example");
    cx.simulate_keystrokes("enter");
    let tab = b.read_with(cx, |b, _| b.active_tab().unwrap());
    let docked = |cx: &mut gpui::VisualTestContext| b.read_with(cx, |b, cx| b.devtools.get(&tab).map(|(p, _)| p.read(cx).url.borrow().clone()));

    // Asked once it docks; asked again it closes, as ⌥⌘I toggles in Chrome.
    b.update_in(cx, |b, window, cx| b.toggle_devtools(None, window, cx));
    assert_eq!(docked(cx).as_deref(), Some("devtools://https://a.example/"));
    b.update_in(cx, |b, window, cx| b.toggle_devtools(None, window, cx));
    assert_eq!(docked(cx), None);

    // The page menu's Inspect always opens it.
    let page = b.read_with(cx, |b, _| b.active_page().unwrap().clone());
    for _ in 0..2 {
        page.update(cx, |_, cx| cx.emit(PageEvent::DevToolsRequested { x: 5, y: 5 }));
        cx.run_until_parked();
        assert!(docked(cx).is_some());
    }

    // DevTools' own dock-side picker moves it (and remembers), without reopening it.
    let tools = b.read_with(cx, |b, _| b.devtools.get(&tab).unwrap().0.clone());
    tools.update(cx, |_, cx| cx.emit(PageEvent::DevToolsDock("bottom".into())));
    cx.run_until_parked();
    assert_eq!(b.read_with(cx, |b, _| b.settings.devtools_dock), baa_model::DevToolsDock::Bottom);
    assert_eq!(b.read_with(cx, |b, _| b.devtools.get(&tab).unwrap().0.entity_id()), tools.entity_id());
    // Where page and DevTools meet, neither rounds its corners.
    cx.run_until_parked();
    b.read_with(cx, |b, cx| {
        assert_eq!(b.active_page().unwrap().read(cx).square.get(), 4 | 8);
        assert_eq!(tools.read(cx).square.get(), 1 | 2);
    });
    // Undocking there takes it to a window.
    tools.update(cx, |_, cx| cx.emit(PageEvent::DevToolsDock("undocked".into())));
    cx.run_until_parked();
    assert_eq!(docked(cx), None);
    b.update_in(cx, |b, window, cx| {
        b.set_devtools_dock(baa_model::DevToolsDock::Right, window, cx);
        b.toggle_devtools(None, window, cx);
    });

    // Moving it to a window takes it out of the page area, and sticks.
    b.update_in(cx, |b, window, cx| b.set_devtools_dock(baa_model::DevToolsDock::Window, window, cx));
    assert_eq!(docked(cx), None);
    assert_eq!(b.read_with(cx, |b, _| b.settings.devtools_dock), baa_model::DevToolsDock::Window);
    b.update_in(cx, |b, window, cx| {
        b.set_devtools_dock(baa_model::DevToolsDock::Right, window, cx);
        b.toggle_devtools(None, window, cx);
    });
    assert!(docked(cx).is_some());

    // It goes with its tab.
    b.update_in(cx, |b, window, cx| {
        b.session.close_tab(tab, 0);
        b.sync(window, cx);
    });
    assert_eq!(b.read_with(cx, |b, _| b.devtools.len()), 0);

    // In its own window, nothing docks.
    cx.simulate_keystrokes("secondary-t");
    cx.simulate_input("b.example");
    cx.simulate_keystrokes("enter");
    b.update_in(cx, |b, window, cx| {
        b.settings.devtools_dock = baa_model::DevToolsDock::Window;
        b.toggle_devtools(None, window, cx);
    });
    assert_eq!(b.read_with(cx, |b, _| b.devtools.len()), 0);
}

#[gpui::test]
fn the_space_menu_opens_both_pickers_and_the_emoji_search_picks(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let space = b.read_with(cx, |b, _| b.session.active_space().unwrap());
    let at = gpui::point(gpui::px(10.), gpui::px(10.));
    // Items run inside the browser's update, as the native menu runs them.
    let pick = |b: &Entity<Browser<MockHost>>, label: &str, cx: &mut VisualTestContext| {
        b.update_in(cx, |b, window, cx| b.open_menu(crate::browser::MenuKind::Space(space), at, window, cx));
        cx.run_until_parked();
        let i = b.read_with(cx, |b, _| {
            b.host.menus.borrow().last().unwrap().iter().filter_map(|i| match i {
                baa_web::MenuItem::Action { label, id, .. } => Some((label.clone(), *id)),
                _ => None,
            }).find(|(l, _)| l == label).unwrap().1
        });
        b.update_in(cx, |b, window, cx| {
            b.host.menu_pick.set(Some(i));
            b.open_menu(crate::browser::MenuKind::Space(space), at, window, cx)
        });
        cx.run_until_parked();
    };
    pick(&b, "Edit Theme Colour…", cx);
    assert!(b.read_with(cx, |b, _| b.space_picker.is_some()));
    cx.simulate_keystrokes("escape");
    assert!(b.read_with(cx, |b, _| b.space_picker.is_none()));

    pick(&b, "Change Icon…", cx);
    cx.simulate_input("sheep");
    cx.simulate_keystrokes("enter");
    assert!(b.read_with(cx, |b, _| b.space_picker.is_none()));
    assert_eq!(b.read_with(cx, |b, _| b.session.space(space).unwrap().icon.clone()), "🐑");
}

#[gpui::test]
fn clear_today_archives_with_undo_until_the_toast_goes(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    for host in ["a.example", "b.example", "c.example"] {
        cx.simulate_keystrokes("secondary-t");
        cx.simulate_input(host);
        cx.simulate_keystrokes("enter");
    }
    cx.dispatch_action(GoToTab(2));
    cx.dispatch_action(TogglePin);
    cx.dispatch_action(GoToTab(2));
    let shown = b.read_with(cx, |b, _| b.active_tab());
    cx.dispatch_action(ClearToday);
    assert!(urls(&b, Zone::Today, cx).is_empty());
    b.read_with(cx, |b, _| {
        assert_eq!(b.pages.len(), 1, "archived tabs drop their pages");
        assert_eq!(b.session.archived().len(), 2);
        assert!(b.toast_action.as_ref().is_some_and(|(label, _)| label == "Undo"));
    });
    b.update_in(cx, |b, window, cx| b.run_toast_action(window, cx));
    assert_eq!(urls(&b, Zone::Today, cx), ["https://c.example/", "https://b.example/"]);
    assert_eq!(b.read_with(cx, |b, _| b.active_tab()), shown, "the tab shown before comes back");

    cx.dispatch_action(ClearToday);
    cx.executor().advance_clock(std::time::Duration::from_secs(7));
    cx.run_until_parked();
    b.update_in(cx, |b, window, cx| b.run_toast_action(window, cx));
    assert!(urls(&b, Zone::Today, cx).is_empty(), "no Undo once the toast is gone");
}

fn shown(b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext) -> Vec<baa_model::TabId> {
    b.read_with(cx, |b, cx| {
        let mut ids: Vec<_> = b.pages.iter().filter(|(_, (p, _))| p.read(cx).visible.get()).collect();
        // Shown last = Chromium's active tab.
        ids.sort_by_key(|(_, (p, _))| p.read(cx).shown_at.get());
        ids.into_iter().map(|(id, _)| *id).collect()
    })
}

#[gpui::test]
fn split_view_shows_its_panes_and_follows_the_clicked_one(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    for url in ["a.example", "b.example", "c.example"] {
        cx.simulate_keystrokes("secondary-t");
        cx.simulate_input(url);
        cx.simulate_keystrokes("enter");
    }
    let c = b.read_with(cx, |b, _| b.active_tab().unwrap());
    cx.dispatch_action(SplitView);
    cx.run_until_parked();
    let (split, focused) = b.read_with(cx, |b, _| {
        let s = b.session();
        (s.shown_split(s.active_space().unwrap()).expect("a split").tabs().collect::<Vec<_>>(), b.active_tab().unwrap())
    });
    assert_eq!(split.len(), 2);
    assert_eq!(split[0], c);
    assert_eq!(shown(&b, cx).len(), 2, "both panes are on screen");
    assert_eq!(shown(&b, cx).last(), Some(&focused), "the focused pane is Chromium's active tab");

    // A click in the other pane focuses it.
    let other = b.read_with(cx, |b, _| b.pages[&c].0.clone());
    let before = other.read_with(cx, |p, _| p.activations.get());
    other.update(cx, |_, cx| cx.emit(PageEvent::Focused));
    cx.run_until_parked();
    assert_eq!(b.read_with(cx, |b, _| b.active_tab()), Some(c));
    assert_eq!(shown(&b, cx).last(), Some(&c));
    assert!(other.read_with(cx, |p, _| p.activations.get()) > before, "the focused pane is activated");

    // A dialog in the focused pane keeps the focus there.
    let dialog = baa_web::Dialog {
        id: 1,
        kind: baa_web::DialogKind::Alert,
        message: "hi".into(),
        default_text: String::new(),
        title: String::new(),
        ok_label: String::new(),
        cancel_label: String::new(),
        check_label: String::new(),
    };
    other.update(cx, |_, cx| cx.emit(PageEvent::Dialog(dialog)));
    let next = b.read_with(cx, |b, _| b.pages[&focused].0.clone());
    next.update(cx, |_, cx| cx.emit(PageEvent::Focused));
    cx.run_until_parked();
    assert_eq!(b.read_with(cx, |b, _| b.active_tab()), Some(c), "a dialog on screen keeps the keyboard");
    assert!(b.read_with(cx, |b, _| b.active_dialog().is_some()));

    // Closing a pane leaves one page: the split dissolves.
    b.update_in(cx, |b, window, cx| b.close_tab_id(c, window, cx));
    cx.run_until_parked();
    assert_eq!(shown(&b, cx), [focused]);
    b.read_with(cx, |b, _| assert!(b.session().spaces()[0].split.is_none()));
}

#[gpui::test]
fn a_tab_dropped_on_the_page_joins_the_split(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    for url in ["a.example", "b.example"] {
        cx.simulate_keystrokes("secondary-t");
        cx.simulate_input(url);
        cx.simulate_keystrokes("enter");
    }
    let (a, second) = b.read_with(cx, |b, _| {
        let s = b.session();
        let ids: Vec<_> = s.tabs(s.active_space().unwrap(), Zone::Today).map(|t| t.id).collect();
        (ids[1], ids[0])
    });
    b.update_in(cx, |b, window, cx| b.drop_in_split(a, true, window, cx));
    cx.run_until_parked();
    b.read_with(cx, |b, _| {
        let s = b.session();
        assert_eq!(s.shown_split(s.active_space().unwrap()).unwrap().tabs().collect::<Vec<_>>(), [a, second], "dropped on the left half");
        assert_eq!(b.active_tab(), Some(a));
    });
    assert_eq!(shown(&b, cx).len(), 2);
}

#[gpui::test]
fn a_tab_dragged_onto_the_page_offers_a_split_and_dropped_on_the_left_half_joins_it(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    for url in ["a.example", "b.example"] {
        cx.simulate_keystrokes("secondary-t");
        cx.simulate_input(url);
        cx.simulate_keystrokes("enter");
    }
    let (a, second) = b.read_with(cx, |b, _| {
        let s = b.session();
        let ids: Vec<_> = s.tabs(s.active_space().unwrap(), Zone::Today).map(|t| t.id).collect();
        (ids[1], ids[0])
    });
    settle(cx);
    assert!(cx.debug_bounds("split-drop").is_none());
    let area = b.read_with(cx, |b, _| b.page_area.get());
    let left = area.origin + gpui::point(area.size.width / 4., area.size.height / 2.);
    drag_tab_to(cx, a, left);
    assert!(cx.debug_bounds("split-drop").is_some(), "a tab over the page offers a split");
    let_go(cx, left);
    assert!(cx.debug_bounds("split-drop").is_none());
    b.read_with(cx, |b, _| {
        let s = b.session();
        assert_eq!(s.shown_split(s.active_space().unwrap()).unwrap().tabs().collect::<Vec<_>>(), [a, second]);
    });
}

/// Presses on `tab`'s row and drags it to `to`, without letting go.
fn drag_tab_to(cx: &mut VisualTestContext, tab: baa_model::TabId, to: gpui::Point<gpui::Pixels>) {
    use gpui::{point, px, Modifiers, MouseButton};
    let start = row_of(cx, tab).center();
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    // Far enough to become a drag, then to the target; each move draws, as a real pointer's does.
    for at in [start + point(px(0.), px(8.)), to, to] {
        cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
    }
}

/// Lets go, then draws frames until the rows have finished moving, so their bounds are final.
fn let_go(cx: &mut VisualTestContext, at: gpui::Point<gpui::Pixels>) {
    cx.simulate_mouse_up(at, gpui::MouseButton::Left, gpui::Modifiers::none());
    settle(cx);
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..60 {
        cx.executor().advance_clock(std::time::Duration::from_millis(33));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
}

fn row_of(cx: &mut VisualTestContext, tab: baa_model::TabId) -> gpui::Bounds<gpui::Pixels> {
    let selector: &'static str = Box::leak(format!("tab-row:{}", tab.0).into_boxed_str());
    cx.debug_bounds(selector).unwrap_or_else(|| panic!("no row for {tab:?}"))
}

/// A quarter of the way into a row from its top (`false`) or its bottom (`true`).
fn half(bounds: gpui::Bounds<gpui::Pixels>, lower: bool) -> gpui::Point<gpui::Pixels> {
    let quarter = gpui::point(gpui::px(0.), bounds.size.height / 4.);
    if lower { bounds.center() + quarter } else { bounds.center() - quarter }
}

#[gpui::test]
fn a_pinned_tab_keeps_its_icon_until_its_page_reports_another(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    let page = open_page(&b, "a.example", cx);
    let id = b.read_with(cx, |b, _| b.active_tab().unwrap());
    let icon = |cx: &mut VisualTestContext| b.read_with(cx, |b, _| b.session().tab(id).unwrap().favicon.clone());
    let report = |favicon: Option<&str>, cx: &mut VisualTestContext| {
        page.update(cx, |_, cx| cx.emit(PageEvent::FaviconChanged(favicon.map(Into::into))));
        cx.run_until_parked();
    };
    report(Some("https://a.example/1.ico"), cx);
    report(None, cx);
    assert_eq!(icon(cx), None, "a Today tab shows what its page has");

    report(Some("https://a.example/1.ico"), cx);
    b.update_in(cx, |b, window, cx| {
        b.session.toggle_pin(id);
        b.sync(window, cx);
    });
    report(None, cx); // a navigation starts, or the page it lands on has no icon
    assert_eq!(icon(cx).as_deref(), Some("https://a.example/1.ico"));
    report(Some("https://a.example/2.ico"), cx);
    assert_eq!(icon(cx).as_deref(), Some("https://a.example/2.ico"), "a loaded page's icon replaces it");
}

#[gpui::test]
fn a_pinned_tabs_favicon_takes_it_back_to_where_it_was_pinned(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    for url in ["a.example", "b.example"] {
        cx.simulate_keystrokes("secondary-t");
        cx.simulate_input(url);
        cx.simulate_keystrokes("enter");
    }
    let today = |b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext| -> Vec<baa_model::TabId> {
        b.read_with(cx, |b, _| b.session().tabs(b.session().active_space().unwrap(), Zone::Today).map(|t| t.id).collect())
    };
    let (other, a) = (today(&b, cx)[0], today(&b, cx)[1]);
    b.update_in(cx, |b, window, cx| {
        b.activate_tab(a, window, cx);
        b.session.toggle_pin(a);
        b.sync(window, cx);
    });
    let home = b.read_with(cx, |b, _| b.session().tab(a).unwrap().url.clone());
    b.update(cx, |b, _| b.session.tab_mut(a).unwrap().url = format!("{home}deeper")); // the page navigated
    b.update_in(cx, |b, window, cx| b.activate_tab(other, window, cx));
    settle(cx);

    let icon: &'static str = Box::leak(format!("pin-home-{}", a.0).into_boxed_str());
    let click = |cx: &mut VisualTestContext| {
        let at = cx.debug_bounds(icon).expect("a pinned row draws its favicon").center();
        cx.simulate_click(at, gpui::Modifiers::none());
        cx.run_until_parked();
    };
    click(cx);
    b.read_with(cx, |b, cx| {
        assert_eq!(b.session().tab(a).unwrap().url, home, "back at the pinned URL");
        assert_eq!(b.pages[&a].0.read(cx).loads.borrow().last(), Some(&home), "and its page loads it");
        assert_eq!(b.active_tab(), Some(a), "and it is shown");
    });

    // At its pinned URL the favicon is just part of the row: it shows the tab, loads nothing.
    let loads = b.read_with(cx, |b, cx| b.pages[&a].0.read(cx).loads.borrow().len());
    b.update_in(cx, |b, window, cx| b.activate_tab(other, window, cx));
    settle(cx);
    click(cx);
    b.read_with(cx, |b, cx| {
        assert_eq!(b.active_tab(), Some(a));
        assert_eq!(b.pages[&a].0.read(cx).loads.borrow().len(), loads);
    });
}

#[gpui::test]
fn a_dragged_tab_lands_where_the_line_between_rows_shows(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    for url in ["a.example", "b.example", "c.example"] {
        cx.simulate_keystrokes("secondary-t");
        cx.simulate_input(url);
        cx.simulate_keystrokes("enter");
    }
    let ids = |b: &Entity<Browser<MockHost>>, zone: Zone, cx: &mut VisualTestContext| -> Vec<baa_model::TabId> {
        b.read_with(cx, |b, _| b.session().tabs(b.session().active_space().unwrap(), zone).map(|t| t.id).collect())
    };
    let today = ids(&b, Zone::Today, cx);
    let (c, bb, a) = (today[0], today[1], today[2]);
    settle(cx);

    // The lower half of the last row is the end of the list, and the line is under that row,
    // in the open, not on a row's edge.
    let last = row_of(cx, a);
    drag_tab_to(cx, c, half(last, true));
    let line = cx.debug_bounds("drop-line").expect("a line shows where it would land");
    assert!(line.top() >= last.bottom() && line.bottom() <= last.bottom() + gpui::px(6.), "under the last row: {line:?} {last:?}");
    let_go(cx, half(last, true));
    assert_eq!(ids(&b, Zone::Today, cx), [bb, a, c]);
    assert!(cx.debug_bounds("drop-line").is_none(), "the line goes with the drag");

    // The upper half of a row is the place before it: the line is in the gap above.
    let (first, second) = (row_of(cx, bb), row_of(cx, a));
    drag_tab_to(cx, c, half(second, false));
    let line = cx.debug_bounds("drop-line").unwrap();
    assert!(line.top() >= first.bottom() && line.bottom() <= second.top(), "between the two rows: {line:?}");
    let_go(cx, half(second, false));
    assert_eq!(ids(&b, Zone::Today, cx), [bb, c, a]);

    // The divider is the end of Pinned; the lower half of the last pinned row is too.
    let rule = cx.debug_bounds("today-rule").unwrap().center();
    drag_tab_to(cx, a, rule);
    let_go(cx, rule);
    assert_eq!((ids(&b, Zone::Pinned, cx), ids(&b, Zone::Today, cx)), (vec![a], vec![bb, c]));
    let at = half(row_of(cx, a), true);
    drag_tab_to(cx, c, at);
    let_go(cx, at);
    assert_eq!((ids(&b, Zone::Pinned, cx), ids(&b, Zone::Today, cx)), (vec![a, c], vec![bb]));

    // The New Tab row is the start of Today.
    let new_tab = cx.debug_bounds("new-tab").unwrap().center();
    drag_tab_to(cx, a, new_tab);
    let_go(cx, new_tab);
    assert_eq!((ids(&b, Zone::Pinned, cx), ids(&b, Zone::Today, cx)), (vec![c], vec![a, bb]));

    // The lower half of a folder's last row is the end of that folder.
    let folder = b.update_in(cx, |b, window, cx| {
        let space = b.session.active_space().unwrap();
        let folder = b.session.add_folder(space, "Work");
        b.session.move_to_folder(c, folder, 0);
        b.sync(window, cx);
        folder
    });
    settle(cx);
    let at = half(row_of(cx, c), true);
    drag_tab_to(cx, bb, at);
    let_go(cx, at);
    b.read_with(cx, |b, _| {
        assert_eq!(b.session().folder_tabs(folder).map(|t| t.id).collect::<Vec<_>>(), [c, bb]);
    });
    assert_eq!(ids(&b, Zone::Today, cx), [a]);

    // On the folder itself the tab goes into it, and no line shows elsewhere.
    let header = cx.debug_bounds("folder-row").unwrap().center();
    drag_tab_to(cx, a, header);
    assert!(cx.debug_bounds("drop-line").is_none());
    let_go(cx, header);
    let in_folder = |b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext| -> Vec<baa_model::TabId> {
        b.read_with(cx, |b, _| b.session().folder_tabs(folder).map(|t| t.id).collect())
    };
    assert_eq!((in_folder(&b, cx), ids(&b, Zone::Today, cx)), (vec![c, bb, a], vec![]));

    // An empty list still shows where the tab would land. The open folder's card moved the row.
    let new_tab = cx.debug_bounds("new-tab").unwrap().center();
    drag_tab_to(cx, a, new_tab);
    assert!(cx.debug_bounds("drop-line").is_some());
    // Let go off the lists (the toolbar; the page would take it into a split): nothing moves.
    let off = gpui::point(gpui::px(200.), gpui::px(14.));
    cx.simulate_mouse_move(off, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.run_until_parked();
    assert!(cx.debug_bounds("drop-line").is_none());
    let_go(cx, off);
    assert_eq!((in_folder(&b, cx), ids(&b, Zone::Today, cx)), (vec![c, bb, a], vec![]));
}

#[test]
fn a_slot_counts_the_dragged_tab_until_it_is_lifted_out() {
    use crate::sidebar::landing;
    assert_eq!(landing(3, None), 3, "from another list: the slot is the place");
    assert_eq!(landing(3, Some(0)), 2, "from above the slot: one place fewer once it is out");
    assert_eq!(landing(1, Some(2)), 1, "from below: unchanged");
    assert_eq!((landing(2, Some(2)), landing(3, Some(2))), (2, 2), "either side of itself: it stays");
}

#[gpui::test]
fn move_to_space_moves_the_tab_and_never_offers_incognito(cx: &mut TestAppContext) {
    let (b, cx) = browser(cx);
    cx.simulate_keystrokes("secondary-t");
    cx.simulate_input("a.example");
    cx.simulate_keystrokes("enter");
    let at = gpui::point(gpui::px(10.), gpui::px(10.));
    let (tab, home, work, incog) = b.update(cx, |b, _| {
        let tab = b.active_tab().unwrap();
        let home = b.session.active_space().unwrap();
        let profile = b.session.space(home).unwrap().profile;
        let work = b.session.add_space("Work", "💼", Some(profile));
        let incog = b.session.add_ephemeral_space("Incognito", baa_web::WebHost::ephemeral_profile(&*b.host));
        b.session.set_active_space(home);
        (tab, home, work, incog)
    });
    let targets = |b: &Browser<MockHost>| -> Vec<(String, usize)> {
        b.host.menus.borrow().last().unwrap().iter().find_map(|i| match i {
            baa_web::MenuItem::Submenu { label, items } if label == "Move to Space" => Some(items.iter().filter_map(|i| match i {
                baa_web::MenuItem::Action { label, id, .. } => Some((label.clone(), *id)),
                _ => None,
            }).collect()),
            _ => None,
        }).unwrap_or_default()
    };
    b.update_in(cx, |b, window, cx| b.open_menu(crate::browser::MenuKind::Tab(tab), at, window, cx));
    cx.run_until_parked();
    let offered = b.read_with(cx, |b, _| targets(b));
    assert_eq!(offered.iter().map(|(l, _)| l.as_str()).collect::<Vec<_>>(), ["💼 Work"], "not its own Space, not incognito");
    b.update_in(cx, |b, window, cx| {
        b.host.menu_pick.set(Some(offered[0].1));
        b.open_menu(crate::browser::MenuKind::Tab(tab), at, window, cx)
    });
    cx.run_until_parked();
    b.read_with(cx, |b, _| {
        assert_eq!(b.session.tab(tab).unwrap().space, work);
        assert_eq!(b.session.active_space(), Some(home), "you stay where you were");
    });

    // An incognito tab gets no Move to Space: it would land in baa.db.
    let private = b.update(cx, |b, _| b.session.open_tab(incog, "https://p.example/", 0));
    b.update_in(cx, |b, window, cx| b.open_menu(crate::browser::MenuKind::Tab(private), at, window, cx));
    cx.run_until_parked();
    assert!(b.read_with(cx, |b, _| targets(b).is_empty()));
}
