//! The onboarding, driven through real clicks and keys against `MockHost`.

use baa_model::{
    import::{ArcSidebar, ArcSpace, Bookmarks, Item, Link, Source, SourceKind},
    Cookies, PageScheme, ProfileId, SidebarSide, Store,
};
use baa_web::{Cookie, ExtensionChange, PageEvent};
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext};

use crate::{
    browser::PALETTE,
    mock::MockHost,
    onboarding::{Onboarding, Read, Step, ALL, IMPORT},
    Browser,
};

type B = Entity<Browser<MockHost>>;

fn opened<'a>(steps: &'static [Step], cx: &'a mut TestAppContext) -> (B, Entity<Onboarding<MockHost>>, &'a mut VisualTestContext) {
    cx.update(crate::init);
    let (b, cx) = cx.add_window_view(|window, cx| {
        let store = Store::open(":memory:").unwrap();
        assert!(store.onboarding_pending().unwrap());
        Browser::new(MockHost::new(cx), store, window, cx)
    });
    b.update_in(cx, |b, window, cx| b.open_onboarding(steps, window, cx));
    cx.run_until_parked();
    let o = b.read_with(cx, |b, _| b.onboarding.clone()).unwrap();
    (b, o, cx)
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    cx.run_until_parked();
    let bounds = cx.debug_bounds(selector).unwrap_or_else(|| panic!("nothing is drawn as {selector}"));
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
}

fn step(o: &Entity<Onboarding<MockHost>>, cx: &mut VisualTestContext) -> Step {
    o.read_with(cx, |o, _| o.step())
}

fn source(name: &'static str, dir: &std::path::Path) -> Source {
    let kind = SourceKind::Chromium { keychain: "baa test: no such item" };
    Source { name, bundle: "", profile: None, root: dir.into(), dir: dir.into(), kind }
}

fn cookie() -> Cookie {
    Cookie {
        host: "a.test".into(),
        name: "n".into(),
        value: "v".into(),
        path: "/".into(),
        expires: None,
        secure: true,
        http_only: true,
        same_site: None,
        https: true,
    }
}

fn tab(url: &str) -> Item {
    Item::Tab(Link { url: url.into(), title: String::new() })
}

fn pending(b: &B, cx: &mut VisualTestContext) -> bool {
    b.read_with(cx, |b, _| b.store().unwrap().onboarding_pending().unwrap())
}

#[gpui::test]
fn the_steps_go_forward_and_back_and_end_in_the_browser(cx: &mut TestAppContext) {
    let (b, o, cx) = opened(ALL, cx);
    let page = b.update_in(cx, |b, window, cx| {
        b.open_url("https://a.test/", window, cx);
        b.active_page().unwrap().clone()
    });
    cx.run_until_parked();
    page.read_with(cx, |p, _| assert!(!p.visible.get(), "a native page would cover the steps"));

    click(cx, "onboarding-next");
    assert_eq!(step(&o, cx), Step::Import);
    cx.simulate_keystrokes("enter");
    assert_eq!(step(&o, cx), Step::AdBlocker, "no browser to import from: on");
    cx.simulate_keystrokes("escape");
    assert_eq!(step(&o, cx), Step::Import);
    click(cx, "onboarding-back");
    assert_eq!(step(&o, cx), Step::Welcome);
    cx.simulate_keystrokes("enter enter enter enter");
    assert_eq!(step(&o, cx), Step::DefaultBrowser);
    click(cx, "onboarding-default");
    b.read_with(cx, |b, _| assert_eq!(b.host.made_default.get(), 1));
    assert!(pending(&b, cx), "quitting here shows it again");
    click(cx, "onboarding-next");
    b.read_with(cx, |b, _| assert!(b.onboarding.is_none()));
    assert!(!pending(&b, cx));
    page.read_with(cx, |p, _| assert!(p.visible.get()));
}

#[gpui::test]
fn skipping_the_setup_does_not_bring_it_back(cx: &mut TestAppContext) {
    let (b, _, cx) = opened(ALL, cx);
    click(cx, "onboarding-skip");
    b.read_with(cx, |b, _| assert!(b.onboarding.is_none()));
    assert!(!pending(&b, cx));
}

#[gpui::test]
fn a_prompt_that_came_up_meanwhile_is_not_answered_by_the_last_enter(cx: &mut TestAppContext) {
    let (b, _, cx) = opened(IMPORT, cx);
    let page = b.update_in(cx, |b, window, cx| {
        b.open_url("https://a.test/", window, cx);
        b.active_page().unwrap().clone()
    });
    page.update(cx, |_, cx| cx.emit(PageEvent::Dialog(crate::tests_dialogs::dialog(7, baa_web::DialogKind::Confirm))));
    cx.run_until_parked();
    cx.executor().advance_clock(std::time::Duration::from_secs(5));
    cx.simulate_keystrokes("enter enter");
    cx.run_until_parked();
    b.read_with(cx, |b, _| assert!(b.onboarding.is_none() && b.active_dialog().is_some()));
    page.read_with(cx, |p, _| assert!(p.answered.borrow().is_empty()));
}

#[gpui::test]
fn the_ad_blocker_and_the_look_are_set_as_they_are_clicked(cx: &mut TestAppContext) {
    let (b, _, cx) = opened(ALL, cx);
    cx.simulate_keystrokes("enter enter");
    click(cx, "onboarding-adblock");
    click(cx, "onboarding-cookies");
    click(cx, "onboarding-gpc");
    b.read_with(cx, |b, _| {
        let ublock = ("blockjmkbacgjkknlgpkjjiijinjdanf".to_string(), ExtensionChange::Enable(false));
        assert_eq!(*b.host.extension_changes.borrow(), [ublock]);
        let web = b.store().unwrap().load_settings().unwrap().web;
        assert_eq!((web.cookies, web.global_privacy_control), (Cookies::AllowAll, true));
    });
    cx.simulate_keystrokes("enter");
    click(cx, "onboarding-colour:6");
    click(cx, "onboarding-dark");
    click(cx, "onboarding-right");
    b.read_with(cx, |b, _| {
        let space = b.active_space().unwrap();
        assert_eq!((space.accent, space.accent_to), (PALETTE[6].0, Some(PALETTE[6].1)));
        assert_eq!(b.side(), SidebarSide::Right);
        assert_eq!(b.store().unwrap().load_settings().unwrap().appearance, PageScheme::Dark);
    });
    click(cx, "onboarding-ascii");
    b.read_with(cx, |b, _| assert_eq!(b.settings.chrome, baa_model::ChromeStyle::Ascii));
    click(cx, "onboarding-arc");
    b.read_with(cx, |b, _| assert_eq!(b.settings.chrome, baa_model::ChromeStyle::Arc));
}

#[gpui::test]
fn an_import_says_what_came_over_and_what_did_not(cx: &mut TestAppContext) {
    let (b, o, cx) = opened(IMPORT, cx);
    let dir = std::env::temp_dir().join(format!("baa-ui-import-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let bookmarks = r#"{"roots":{"bookmark_bar":{"children":[{"type":"url","name":"A","url":"https://a.test/"}]}}}"#;
    std::fs::write(dir.join("Bookmarks"), bookmarks).unwrap();
    std::fs::write(dir.join("Cookies"), "").unwrap();
    o.update(cx, |o, cx| o.set_found(vec![(true, source("Edge", &dir)), (false, source("Chrome", &dir))], cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("onboarding-denied").is_some(), "macOS keeps it private: how to allow it");
    assert!(cx.debug_bounds("onboarding-items").is_none());
    cx.simulate_keystrokes("down");
    click(cx, "onboarding-next");
    std::fs::remove_dir_all(&dir).ok();
    let results = o.read_with(cx, |o, _| o.results.clone());
    assert_eq!(results.iter().map(|(ok, _)| *ok).collect::<Vec<_>>(), [true, false, false], "{results:?}");
    assert_eq!(results[0].1, "1 bookmark");
    b.read_with(cx, |b, _| {
        let s = b.session();
        let folder = s.folders(s.active_space().unwrap()).next().unwrap();
        assert_eq!(folder.name, "Imported from Chrome");
    });
    click(cx, "onboarding-next");
    b.read_with(cx, |b, _| assert!(b.onboarding.is_none()));
}

#[gpui::test]
fn each_arc_space_gets_its_own_cookies(cx: &mut TestAppContext) {
    let (b, o, cx) = opened(IMPORT, cx);
    let space = |name: &str| ArcSpace { name: name.into(), emoji: None, profile: "Default".into(), pinned: vec![tab("https://a.test/")] };
    let read = Read {
        arc: Some(Ok(ArcSidebar { spaces: vec![space("Work"), space("Home")], favorites: vec![] })),
        cookies: Some(Ok(vec![vec![cookie()], vec![cookie(), cookie()]])),
        ..Read::default()
    };
    o.update_in(cx, |o, window, cx| o.apply("Arc", read, window, cx));
    cx.run_until_parked();
    b.read_with(cx, |b, _| {
        assert_eq!(b.active_space().unwrap().name, "Work", "the first that came over is in front");
        let profile = |name: &str| b.session().spaces().iter().find(|s| s.name == name).unwrap().profile;
        assert_eq!(*b.host.cookies.borrow(), [(profile("Work"), 1), (profile("Home"), 2)]);
    });
    let results = o.read_with(cx, |o, _| o.results.clone());
    assert_eq!(results, [(true, "2 Spaces and 2 pinned tabs".into()), (true, "Signed-in accounts (3 of 3 cookies)".into())]);
}

#[gpui::test]
fn bookmarks_that_were_left_behind_are_told(cx: &mut TestAppContext) {
    let (b, o, cx) = opened(IMPORT, cx);
    let bookmarks = Bookmarks { items: vec![tab("https://a.test/")], kept: 1, total: 900 };
    let read = Read { bookmarks: Some(Ok(bookmarks)), cookies: Some(Ok(vec![vec![cookie()]])), ..Read::default() };
    o.update_in(cx, |o, window, cx| o.apply("Chrome", read, window, cx));
    cx.run_until_parked();
    assert_eq!(o.read_with(cx, |o, _| o.results[0].1.clone()), "The first 1 of 900 bookmarks");
    let profile: ProfileId = b.read_with(cx, |b, _| b.active_space().unwrap().profile);
    b.read_with(cx, |b, _| assert_eq!(*b.host.cookies.borrow(), [(profile, 1)]));
}

#[gpui::test]
fn the_import_opens_alone_and_escape_leaves_it(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let (b, cx) = cx.add_window_view(|window, cx| Browser::new(MockHost::new(cx), Store::open(":memory:").unwrap(), window, cx));
    b.read_with(cx, |b, _| assert!(b.onboarding.is_none(), "only main.rs opens it by itself"));
    b.update_in(cx, |b, window, cx| b.run_command(crate::command_bar::Command::Import, window, cx));
    cx.run_until_parked();
    let o = b.read_with(cx, |b, _| b.onboarding.clone()).expect("the import opened");
    assert_eq!(step(&o, cx), Step::Import);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    b.read_with(cx, |b, _| assert!(b.onboarding.is_none()));
}
