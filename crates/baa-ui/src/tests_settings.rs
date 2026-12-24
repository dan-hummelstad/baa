//! The settings window, `baa://` routing and the command bar's page autofill,
//! driven through real clicks and keystrokes against `MockHost`.

use baa_model::{Permission, PermissionState, Store, Zone};
use baa_web::{ClearData, ExtensionChange, ExtensionInfo};
use gpui::{size, px, Entity, Modifiers, TestAppContext, VisualTestContext, WindowHandle};

use crate::{
    actions::*,
    mock::MockHost,
    settings::{rows, Page, SettingsView, Tab},
    Browser,
};

type Settings = WindowHandle<SettingsView<MockHost>>;

fn browser(cx: &mut TestAppContext) -> (Entity<Browser<MockHost>>, &mut VisualTestContext) {
    cx.update(crate::init);
    cx.add_window_view(|window, cx| Browser::new(MockHost::new(cx), Store::open(":memory:").unwrap(), window, cx))
}

/// ⌘, in the browser, then the new window's context.
fn open_settings(b: &Entity<Browser<MockHost>>, vcx: &mut VisualTestContext) -> Settings {
    vcx.dispatch_action(OpenSettings);
    vcx.run_until_parked();
    b.read_with(vcx, |b, _| b.settings_window).expect("the settings window opened")
}

/// A settings window tall enough to lay every row out, so any can be clicked.
fn tall(h: Settings, cx: &TestAppContext) -> VisualTestContext {
    let v = VisualTestContext::from_window(h.into(), cx);
    v.simulate_resize(size(px(900.), px(4000.)));
    v.run_until_parked();
    v
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    cx.run_until_parked();
    let bounds = cx.debug_bounds(selector).unwrap_or_else(|| panic!("nothing is drawn as {selector}"));
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
}

fn drawn(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    cx.run_until_parked();
    cx.debug_bounds(selector).is_some()
}

fn tab(h: Settings, cx: &mut VisualTestContext) -> Tab {
    h.update(cx, |v, _, _| v.tab).unwrap()
}

fn settings_windows(cx: &TestAppContext) -> usize {
    cx.windows().into_iter().filter(|w| w.downcast::<SettingsView<MockHost>>().is_some()).count()
}

#[gpui::test]
fn the_window_opens_once_focuses_and_closes_with_escape_or_cmd_w(cx: &mut TestAppContext) {
    let (b, vcx) = browser(cx);
    let h = open_settings(&b, vcx);
    assert_eq!(settings_windows(cx), 1);
    let mut s = VisualTestContext::from_window(h.into(), cx);
    assert_eq!(tab(h, &mut s), Tab::General);

    // Again from the browser: the same window, and a tab it is moved to.
    let vcx = &mut VisualTestContext::from_window(b.read_with(&s, |b, _| b.window_handle()), cx);
    vcx.dispatch_action(OpenSettings);
    vcx.run_until_parked();
    assert_eq!(settings_windows(cx), 1, "one settings window per app");

    // Esc clears the search first, then closes.
    let mut s = VisualTestContext::from_window(h.into(), cx);
    s.simulate_input("zoom");
    assert_eq!(h.update(&mut s, |v, _, _| v.results()[0].id).unwrap(), "zoom");
    s.simulate_keystrokes("escape");
    assert!(h.update(&mut s, |v, _, _| !v.searching()).unwrap());
    assert_eq!(settings_windows(cx), 1, "the first Esc only cleared the text");
    s.simulate_keystrokes("escape");
    assert_eq!(settings_windows(cx), 0);

    // ⌘W closes too, and the window can come back.
    let vcx = &mut VisualTestContext::from_window(b.read_with(cx, |b, _| b.window_handle()), cx);
    let h = open_settings(&b, vcx);
    let mut s = VisualTestContext::from_window(h.into(), cx);
    s.simulate_keystrokes("secondary-w");
    assert_eq!(settings_windows(cx), 0);
}

#[gpui::test]
fn tabs_switch_by_click_and_by_control_tab(cx: &mut TestAppContext) {
    let (b, vcx) = browser(cx);
    let h = open_settings(&b, vcx);
    let mut s = tall(h, cx);
    click(&mut s, "tab:Privacy");
    assert_eq!(tab(h, &mut s), Tab::Privacy);
    assert!(drawn(&mut s, "row:cookies") && !drawn(&mut s, "row:zoom"));
    s.simulate_keystrokes("ctrl-tab");
    assert_eq!(tab(h, &mut s), Tab::Passwords);
    s.simulate_keystrokes("ctrl-shift-tab ctrl-shift-tab");
    assert_eq!(tab(h, &mut s), Tab::Sites);
    // The pill is on its way to the new tab, and the body crossfades in.
    assert!(h.update(&mut s, |v, _, _| v.motion.target(("settings-pill", 0), crate::motion::Feel::Glide)).unwrap().is_some());
}

#[gpui::test]
fn search_finds_rows_and_jumps_to_them(cx: &mut TestAppContext) {
    let (b, vcx) = browser(cx);
    let h = open_settings(&b, vcx);
    let mut s = tall(h, cx);
    s.simulate_input("zoom");
    s.run_until_parked();
    assert!(drawn(&mut s, "result:zoom"), "Default page zoom is listed");
    assert_eq!(rows::find("zoom").map(|r| r.tab), Some(Tab::Appearance));
    s.simulate_keystrokes("enter");
    assert_eq!(tab(h, &mut s), Tab::Appearance);
    assert!(drawn(&mut s, "row:zoom"));
    assert!(h.update(&mut s, |v, _, _| !v.searching()).unwrap());

    s.simulate_input("cooki");
    s.simulate_keystrokes("down down");
    assert_eq!(h.update(&mut s, |v, _, _| v.selected).unwrap(), 2);
    click(&mut s, "result:cookies");
    assert_eq!(tab(h, &mut s), Tab::Privacy);

    // The toolbar button opens the Search page with its own field; Esc goes back to the tab.
    click(&mut s, "search");
    assert!(h.update(&mut s, |v, _, _| v.searching()).unwrap());
    assert!(drawn(&mut s, "search-field") && !drawn(&mut s, "row:cookies"));
    s.simulate_keystrokes("escape");
    assert!(h.update(&mut s, |v, _, _| !v.searching()).unwrap());
    assert_eq!(tab(h, &mut s), Tab::Privacy);
    assert!(drawn(&mut s, "row:cookies"));
}

#[gpui::test]
fn a_toggle_saves_the_setting_and_pushes_it_to_the_engine(cx: &mut TestAppContext) {
    let (b, vcx) = browser(cx);
    let h = open_settings(&b, vcx);
    let mut s = tall(h, cx);
    click(&mut s, "tab:Search");
    assert!(b.read_with(&s, |b, _| b.settings.search_suggest));
    click(&mut s, "pref-suggest");
    b.read_with(&s, |b, _| {
        assert!(!b.settings.search_suggest);
        assert!(!b.store().unwrap().load_settings().unwrap().search_suggest, "saved");
        assert!(!b.host.applied.borrow().as_ref().unwrap().search_suggest, "pushed");
    });
    // A segment of a global web preference.
    click(&mut s, "tab:Privacy");
    click(&mut s, "pref-cookies:2");
    b.read_with(&s, |b, _| {
        assert_eq!(b.host.applied.borrow().as_ref().unwrap().web.cookies, baa_model::Cookies::BlockAll);
        assert_eq!(b.store().unwrap().load_settings().unwrap().web.cookies, baa_model::Cookies::BlockAll);
    });
}

#[gpui::test]
fn settings_are_applied_at_start_up(cx: &mut TestAppContext) {
    let (b, vcx) = browser(cx);
    b.read_with(vcx, |b, _| assert_eq!(b.host.applied.borrow().as_ref(), Some(&b.settings)));
}

#[gpui::test]
fn site_rules_are_edited_in_the_chosen_space(cx: &mut TestAppContext) {
    let (b, vcx) = browser(cx);
    let work = b.update_in(vcx, |b, window, cx| {
        b.new_space(window, cx);
        b.session.active_space().unwrap()
    });
    let work_profile = b.read_with(vcx, |b, _| b.session.space(work).unwrap().profile);
    b.update(vcx, |b, _| {
        *b.host.rules.borrow_mut() = vec![
            (Permission::Popups, "*".into(), PermissionState::Block),
            (Permission::Popups, "[*.]a.com".into(), PermissionState::Allow),
        ];
    });
    let h = open_settings(&b, vcx);
    let mut s = tall(h, cx);
    click(&mut s, "tab:Sites");
    assert!(drawn(&mut s, "site-kind:site.popups") && !drawn(&mut s, "row:site.popups"), "the list links to each kind");
    click(&mut s, "site-kind:site.popups");
    assert!(drawn(&mut s, "rule:site.popups:[*.]a.com") && drawn(&mut s, "row:site.popups"), "both are drawn");

    // The Space picker: Work is the second.
    click(&mut s, "space-picker:1");
    click(&mut s, "rule:site.popups:Block");
    let sets = b.read_with(&s, |b, _| b.host.rule_sets.borrow().clone());
    assert_eq!(sets, [(work_profile, Permission::Popups, "[*.]a.com".to_string(), Some(PermissionState::Block))]);
    click(&mut s, "rule-remove:site.popups:[*.]a.com");
    let last = b.read_with(&s, |b, _| b.host.rule_sets.borrow().last().cloned()).unwrap();
    assert_eq!(last, (work_profile, Permission::Popups, "[*.]a.com".to_string(), None));
    assert!(!drawn(&mut s, "rule:site.popups:Allow"), "the exception is gone");

    // A new exception: typed bare, it covers subdomains.
    click(&mut s, "add-rule:site.popups");
    s.simulate_input("b.org");
    click(&mut s, "add-state:site.popups:Allow");
    let last = b.read_with(&s, |b, _| b.host.rule_sets.borrow().last().cloned()).unwrap();
    assert_eq!(last, (work_profile, Permission::Popups, "[*.]b.org".to_string(), Some(PermissionState::Allow)));

    // The default is global: it lands in baa-model, not in one profile.
    click(&mut s, "site.popups:0");
    b.read_with(&s, |b, _| {
        assert_eq!(b.settings.web.site_defaults, [(Permission::Popups, PermissionState::Allow)]);
    });
}

#[gpui::test]
fn clearing_data_asks_each_stored_space_and_forgets_recent_history(cx: &mut TestAppContext) {
    let (b, vcx) = browser(cx);
    b.update_in(vcx, |b, window, cx| {
        b.new_space(window, cx);
        // An incognito Space beside saved ones, as a session from before incognito windows had.
        let id = b.session.add_ephemeral_space("Incognito", baa_web::WebHost::ephemeral_profile(&*b.host));
        b.activate_space(id, window, cx);
    });
    let now = baa_model::now() as i64;
    b.update(vcx, |b, _| {
        let store = b.store().unwrap();
        store.record_visit("https://old.example", "", now - 7200).unwrap();
        store.record_visit("https://new.example", "", now - 60).unwrap();
    });
    let profiles = b.read_with(vcx, |b, _| b.session.spaces().iter().filter(|s| !s.ephemeral).map(|s| s.profile).collect::<Vec<_>>());
    assert_eq!(profiles.len(), 2);
    let h = open_settings(&b, vcx);
    let mut s = tall(h, cx);
    click(&mut s, "tab:Privacy");
    click(&mut s, "clear-open");
    assert!(drawn(&mut s, "clear-sheet"));
    click(&mut s, "clear-cache"); // history and site data stay ticked, cache off
    click(&mut s, "clear-spaces:1");
    click(&mut s, "clear-confirm");

    b.read_with(&s, |b, _| {
        let clears = b.host.clears.borrow();
        assert_eq!(clears.len(), 2, "one per stored Space, none for incognito");
        assert_eq!(clears.iter().map(|c| c.0).collect::<Vec<_>>(), profiles);
        let want = ClearData { history: true, downloads: false, site_data: true, cache: false };
        assert!(clears.iter().all(|c| c.2 == want));
        let ago = std::time::SystemTime::now().duration_since(clears[0].1.unwrap()).unwrap();
        assert!((3590..3610).contains(&ago.as_secs()), "last hour, not {ago:?}");
        let left: Vec<String> = b.store().unwrap().recent_history(10).unwrap().into_iter().map(|h| h.url).collect();
        assert_eq!(left, ["https://old.example"]);
    });
    assert!(!drawn(&mut s, "clear-sheet"), "the sheet closes");

    // Unticked, history stays.
    b.read_with(&s, |b, _| b.store().unwrap().record_visit("https://new.example", "", now - 60).unwrap());
    click(&mut s, "clear-open");
    click(&mut s, "clear-history");
    click(&mut s, "clear-confirm");
    b.read_with(&s, |b, _| {
        assert_eq!(b.host.clears.borrow().last().unwrap().2, ClearData { site_data: true, cache: true, ..Default::default() });
        assert_eq!(b.store().unwrap().recent_history(10).unwrap().len(), 2);
    });
}

#[gpui::test]
fn developer_mode_loads_unpacked_extensions_and_reloads_them(cx: &mut TestAppContext) {
    let (b, vcx) = browser(cx);
    let packed = ExtensionInfo { id: "store".into(), name: "From the store".into(), enabled: true, ..Default::default() };
    let unpacked = ExtensionInfo { id: "dev".into(), name: "Mine".into(), enabled: true, unpacked: true, ..Default::default() };
    b.update(vcx, |b, _| *b.host.extension_details.borrow_mut() = vec![packed, unpacked]);
    let h = open_settings(&b, vcx);
    let mut s = tall(h, cx);
    click(&mut s, "tab:Extensions");
    assert!(drawn(&mut s, "ext:store") && drawn(&mut s, "ext:dev"));
    assert!(!drawn(&mut s, "ext-load") && !drawn(&mut s, "ext-reload"), "developer mode is off");

    click(&mut s, "pref-dev-mode");
    assert!(b.read_with(&s, |b, _| b.settings.web.developer_mode));
    assert!(b.read_with(&s, |b, _| b.host.applied.borrow().as_ref().unwrap().web.developer_mode));
    assert!(drawn(&mut s, "ext-load"));
    click(&mut s, "ext-reload");
    b.read_with(&s, |b, _| {
        assert_eq!(*b.host.extension_changes.borrow(), [("dev".to_string(), ExtensionChange::Reload)], "only the unpacked one reloads")
    });

    // The folder picker is the platform's; what it returns goes to the chosen Space.
    let profile = b.read_with(&s, |b, _| b.session.space(b.session.active_space().unwrap()).unwrap().profile);
    h.update(&mut s, |v, _, cx| v.load_unpacked_from(std::path::Path::new("/tmp/ext"), cx)).unwrap();
    s.run_until_parked();
    b.read_with(&s, |b, _| assert_eq!(*b.host.unpacked.borrow(), [(profile, "/tmp/ext".into())]));
    b.read_with(&s, |b, _| *b.host.unpacked_result.borrow_mut() = Err("Manifest file is missing".into()));
    h.update(&mut s, |v, _, cx| v.load_unpacked_from(std::path::Path::new("/tmp/bad"), cx)).unwrap();
    s.run_until_parked();
    b.read_with(&s, |b, _| assert_eq!(b.extensions_page.error.as_deref(), Some("Manifest file is missing")));
}

#[gpui::test]
fn extensions_switch_off_and_leave_the_toolbar(cx: &mut TestAppContext) {
    let (b, vcx) = browser(cx);
    let info = ExtensionInfo { id: "ubo".into(), name: "uBO Lite".into(), enabled: true, ..Default::default() };
    b.update(vcx, |b, _| *b.host.extension_details.borrow_mut() = vec![info]);
    b.update_in(vcx, |b, window, cx| b.open_url("chrome://extensions/?id=ubo", window, cx));
    vcx.run_until_parked();
    let h = b.read_with(vcx, |b, _| b.settings_window).unwrap();
    let mut s = tall(h, cx);
    assert_eq!(tab(h, &mut s), Tab::Extensions);
    b.read_with(&s, |b, _| assert_eq!(b.extensions_page.open.as_deref(), Some("ubo")));
    click(&mut s, "ext-on");
    b.read_with(&s, |b, _| {
        assert_eq!(*b.host.extension_changes.borrow(), [("ubo".to_string(), ExtensionChange::Enable(false))]);
        assert!(!b.extension_enabled("ubo"));
    });
}

#[gpui::test]
fn baa_addresses_open_the_window_or_a_web_ui_tab(cx: &mut TestAppContext) {
    let (b, vcx) = browser(cx);
    let open = |b: &Entity<Browser<MockHost>>, url: &str, vcx: &mut VisualTestContext| {
        b.update_in(vcx, |b, window, cx| b.open_url(url, window, cx));
        vcx.run_until_parked();
    };
    open(&b, "baa://settings/privacy", vcx);
    let h = b.read_with(vcx, |b, _| b.settings_window).unwrap();
    assert!(b.read_with(vcx, |b, _| b.host.created.borrow().is_empty()), "no page for it");
    assert_eq!(tab(h, vcx), Tab::Privacy);

    open(&b, "chrome://settings/content/popups", vcx);
    assert_eq!(tab(h, vcx), Tab::Sites);
    assert_eq!(vcx.update(|_, cx| cx.windows().len()), 1 + 1, "the browser and one settings window");

    open(&b, "baa://extensions/?id=x", vcx);
    assert_eq!(tab(h, vcx), Tab::Extensions);
    b.read_with(vcx, |b, _| assert_eq!(b.extensions_page.open.as_deref(), Some("x")));

    open(&b, "baa://flags", vcx);
    open(&b, "baa://settings/fonts", vcx);
    b.read_with(vcx, |b, _| {
        let made: Vec<String> = b.host.created.borrow().iter().map(|(_, u)| u.clone()).collect();
        assert_eq!(made, ["baa://flags", "baa://settings/fonts"]);
    });
    assert_eq!(urls(&b, vcx), ["baa://settings/fonts", "baa://flags"]);
}

fn urls(b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext) -> Vec<String> {
    b.read_with(cx, |b, _| {
        let s = b.session();
        s.tabs(s.active_space().unwrap(), Zone::Today).map(|t| t.url.clone()).collect()
    })
}

#[gpui::test]
fn the_command_bar_completes_baa_addresses_and_finds_settings(cx: &mut TestAppContext) {
    let (b, vcx) = browser(cx);
    vcx.simulate_keystrokes("secondary-t");
    vcx.simulate_input("baa://se");
    let rows = b.read_with(vcx, |b, _| {
        let bar = b.bar.as_ref().unwrap();
        crate::command_bar::rows(&bar.field.text, b.session(), &b.settings, &[], &[])
    });
    match &rows[0].item {
        crate::command_bar::Item::Page(p) => assert_eq!(p.url, "baa://settings"),
        other => panic!("{other:?}"),
    }
    assert!(rows.len() <= 7 && matches!(rows.last().unwrap().item, crate::command_bar::Item::Open(_)), "pages first, then the typed Open");
    vcx.simulate_keystrokes("down tab");
    b.read_with(vcx, |b, _| assert_eq!(b.bar.as_ref().unwrap().field.text, "baa://settings/reset"));
    assert_eq!(b.read_with(vcx, |b, _| b.bar.as_ref().unwrap().selected), 0);

    // Enter on an address opens the tab of the window it names.
    vcx.simulate_keystrokes("secondary-a");
    vcx.simulate_input("baa://extensions");
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    let h = b.read_with(vcx, |b, _| b.settings_window).unwrap();
    assert_eq!(tab(h, vcx), Tab::Extensions);

    // Plain words find setting rows.
    vcx.simulate_keystrokes("secondary-t");
    vcx.simulate_input("cookies");
    let rows = b.read_with(vcx, |b, _| {
        crate::command_bar::rows("cookies", b.session(), &b.settings, &[], &[])
    });
    let at = rows.iter().position(|r| matches!(&r.item, crate::command_bar::Item::Setting(s) if s.id == "cookies")).expect("the Cookies row is listed");
    assert_eq!(rows[at].detail, "Settings › Privacy & Security");
    vcx.simulate_keystrokes(&"down ".repeat(at));
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    assert_eq!(tab(h, vcx), Tab::Privacy);
}

#[gpui::test]
fn the_default_browser_row_asks_macos_only_when_baa_is_not_it(cx: &mut TestAppContext) {
    let (b, vcx) = browser(cx);
    let h = open_settings(&b, vcx);
    let mut s = tall(h, cx);
    assert!(drawn(&mut s, "make-default"));
    click(&mut s, "make-default");
    b.read_with(&s, |b, _| assert_eq!(b.host.made_default.get(), 1));
    b.read_with(&s, |b, _| b.host.default_browser.set(true));
    // macOS answered while the window was behind; the next time it is in front the row is read again.
    h.update(&mut s, |v, _, cx| v.on_activate(cx)).unwrap();
    assert!(!drawn(&mut s, "make-default"));
}

#[gpui::test]
fn every_row_in_the_index_is_drawn_in_its_tab(cx: &mut TestAppContext) {
    let (b, vcx) = browser(cx);
    let one = ExtensionInfo { id: "e".into(), name: "E".into(), enabled: true, ..Default::default() };
    b.update(vcx, |b, _| *b.host.extension_details.borrow_mut() = vec![one]);
    let h = open_settings(&b, vcx);
    let mut s = tall(h, cx);
    for tab in Tab::ALL {
        h.update(&mut s, |v, _, cx| v.select_tab(tab, cx)).unwrap();
        for row in rows::ROWS.iter().filter(|r| rows::here(r.id) && r.tab == tab && rows::page_of(r.id).is_none()) {
            let selector: &'static str = Box::leak(format!("row:{}", row.id).into_boxed_str());
            assert!(drawn(&mut s, selector), "{} is not drawn in {tab:?}", row.id);
        }
    }
    // Auto shows the rows that only it has.
    b.update(&mut s, |b, cx| {
        b.settings.dark.mode = baa_model::DarkMode::Auto;
        b.save_settings(cx);
    });
    for row in rows::ROWS.iter() {
        let Some(page) = rows::page_of(row.id) else { continue };
        h.update(&mut s, |v, _, cx| v.open_page(page, cx)).unwrap();
        let selector: &'static str = Box::leak(format!("row:{}", row.id).into_boxed_str());
        assert!(drawn(&mut s, selector), "{} is not drawn on its sub-page", row.id);
    }
}

#[gpui::test]
fn the_dark_theme_sub_page_opens_from_appearance_and_from_search_and_goes_back(cx: &mut TestAppContext) {
    let (b, vcx) = browser(cx);
    let h = open_settings(&b, vcx);
    let mut s = tall(h, cx);
    click(&mut s, "tab:Appearance");
    assert!(drawn(&mut s, "row:dark_reader") && !drawn(&mut s, "row:dark_engine"));
    click(&mut s, "dark-open");
    assert!(h.update(&mut s, |v, _, _| v.page == Some(Page::Dark)).unwrap());
    assert!(drawn(&mut s, "row:dark_engine") && drawn(&mut s, "settings-back") && !drawn(&mut s, "row:zoom"));
    click(&mut s, "settings-back");
    assert!(h.update(&mut s, |v, _, _| v.page.is_none()).unwrap());
    assert!(drawn(&mut s, "row:zoom"));

    s.simulate_input("sepia");
    assert!(drawn(&mut s, "result:dark_adjust"));
    s.simulate_keystrokes("enter");
    assert!(h.update(&mut s, |v, _, _| v.page == Some(Page::Dark) && v.tab == Tab::Appearance).unwrap());
    assert!(drawn(&mut s, "row:dark_adjust"));
    s.simulate_keystrokes("escape");
    assert!(h.update(&mut s, |v, _, _| v.page.is_none()).unwrap());
    assert_eq!(settings_windows(cx), 1);

    click(&mut s, "dark-open");
    click(&mut s, "tab:General");
    assert!(h.update(&mut s, |v, _, _| v.page.is_none() && v.tab == Tab::General).unwrap());
}

#[gpui::test]
fn five_or_more_options_are_a_menu(cx: &mut TestAppContext) {
    let (b, vcx) = browser(cx);
    let h = open_settings(&b, vcx);
    let mut s = tall(h, cx);
    click(&mut s, "tab:Appearance");
    b.read_with(&s, |b, _| b.host.menu_pick.set(Some(4)));
    click(&mut s, "pref-zoom");
    b.read_with(&s, |b, _| {
        let menus = b.host.menus.borrow();
        let items = menus.last().expect("a menu was shown");
        let checked: Vec<bool> = items.iter().map(|i| matches!(i, baa_web::MenuItem::Action { checked: true, .. })).collect();
        assert_eq!(checked, [false, false, true, false, false, false, false], "100% is the one chosen");
        assert_eq!(b.settings.web.default_zoom, 1.25);
    });
}

#[gpui::test]
fn reset_puts_defaults_back_and_clears_site_exceptions_on_request(cx: &mut TestAppContext) {
    let (b, vcx) = browser(cx);
    b.update(vcx, |b, cx| {
        b.settings.web.site_defaults = vec![(Permission::Popups, PermissionState::Allow)];
        b.settings.reduce_motion = true;
        *b.host.rules.borrow_mut() = vec![(Permission::Camera, "[*.]c.com".into(), PermissionState::Block)];
        b.save_settings(cx);
    });
    let h = open_settings(&b, vcx);
    let mut s = tall(h, cx);
    click(&mut s, "tab:System");
    click(&mut s, "reset");
    click(&mut s, "reset-sites");
    click(&mut s, "reset-confirm");
    b.read_with(&s, |b, _| {
        assert_eq!(b.settings, baa_model::Settings::default());
        assert_eq!(b.host.applied.borrow().as_ref(), Some(&b.settings));
        let sets = b.host.rule_sets.borrow();
        assert!(sets.iter().any(|(_, k, p, st)| *k == Permission::Camera && p == "[*.]c.com" && st.is_none()));
        assert!(sets.iter().any(|(_, k, p, st)| *k == Permission::Popups && p == "*" && st.is_none()));
    });
}

#[gpui::test]
fn the_keymap_row_creates_the_file_and_the_shortcuts_are_listed(cx: &mut TestAppContext) {
    let dir = std::env::temp_dir().join(format!("baa-keymap-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    cx.update(|cx| cx.set_global(crate::KeymapPath(dir.join("keymap.json"))));
    let (b, vcx) = browser(cx);
    let h = open_settings(&b, vcx);
    let mut s = tall(h, cx);
    click(&mut s, "tab:Keyboard");
    assert!(drawn(&mut s, "shortcut:New tab or search"), "an action with its keys");
    assert!(drawn(&mut s, "edit-keymap"));
    // The button hands the file to the system's editor, which a test platform lacks.
    crate::settings::ensure_keymap(&dir.join("keymap.json")).unwrap();
    assert_eq!(std::fs::read_to_string(dir.join("keymap.json")).unwrap().trim(), "[]");
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui::test]
fn launch_settings_shape_the_session_and_links(cx: &mut TestAppContext) {
    // A restored extensions tab has no page any more.
    cx.update(crate::init);
    let store = Store::open(":memory:").unwrap();
    let mut session = baa_model::Session::first_run();
    let sp = session.active_space().unwrap();
    session.open_tab(sp, "https://a.example", 1);
    session.open_tab(sp, "baa://extensions", 2);
    session.open_tab(sp, "baa://extensions-internals", 2);
    let internals = session.tabs(sp, Zone::Today).find(|t| t.url.ends_with("internals")).unwrap().id;
    session.toggle_pin(internals);
    let kept = session.open_tab(sp, "https://b.example", 3);
    session.activate_tab(kept, 3);
    store.save_session(&session).unwrap();
    store.save_settings(&baa_model::Settings { restore_today: false, ..Default::default() }).unwrap();
    let (b, vcx) = cx.add_window_view(|window, cx| Browser::new(MockHost::new(cx), store, window, cx));
    assert_eq!(urls(&b, vcx), ["https://b.example"], "extensions page dropped, Today archived but the active tab");
    assert_eq!(urls(&b, vcx).len(), 1);
    let pinned: Vec<String> = b.read_with(vcx, |b, _| b.session().tabs(b.session().active_space().unwrap(), Zone::Pinned).map(|t| t.url.clone()).collect());
    assert_eq!(pinned, ["baa://extensions-internals"], "a Chrome page that only starts with the same letters stays");
    b.read_with(vcx, |b, _| assert_eq!(b.session().archived().len(), 1));

    // "Links that open a new tab: New tab" skips Peek.
    b.update(vcx, |b, cx| {
        b.settings.peek_links = false;
        b.save_settings(cx);
    });
    let page = b.read_with(vcx, |b, _| b.pages.values().next().unwrap().0.clone());
    page.update(vcx, |_, cx| {
        cx.emit(baa_web::PageEvent::OpenRequested { url: "https://c.example".into(), from_user_gesture: true, background: false })
    });
    vcx.run_until_parked();
    assert!(b.read_with(vcx, |b, _| b.peek.is_none()));
    assert_eq!(urls(&b, vcx)[0], "https://c.example");
}

#[gpui::test]
fn a_jump_scrolls_the_row_into_the_body_at_the_real_window_size(cx: &mut TestAppContext) {
    let (b, vcx) = browser(cx);
    let h = open_settings(&b, vcx);
    let mut s = VisualTestContext::from_window(h.into(), cx);
    h.update(&mut s, |v, _, cx| v.go_to(Some(Tab::Sites), Some("site.windows"), cx)).unwrap();
    for _ in 0..4 {
        s.run_until_parked();
        h.update(&mut s, |_, window, cx| {
            window.refresh();
            cx.notify();
        })
        .unwrap();
    }
    s.run_until_parked();
    let body = s.debug_bounds("body").expect("body");
    let row = s.debug_bounds("row:site.windows").expect("the row is drawn");
    assert!(row.top() >= body.top() && row.bottom() <= body.bottom(), "{row:?} is outside {body:?}");
}

#[gpui::test]
fn languages_and_dns_apply_on_enter_and_dns_must_be_valid(cx: &mut TestAppContext) {
    let (b, vcx) = browser(cx);
    let h = open_settings(&b, vcx);
    let mut s = tall(h, cx);
    click(&mut s, "languages-field");
    s.simulate_input("sv");
    assert_eq!(b.read_with(&s, |b, _| b.settings.web.languages.clone()), None, "not per keystroke");
    s.simulate_keystrokes("enter");
    assert_eq!(b.read_with(&s, |b, _| b.settings.web.languages.clone()).as_deref(), Some("sv"));

    click(&mut s, "tab:Privacy");
    // A select: the menu's fifth item, Custom, with nothing typed yet.
    b.read_with(&s, |b, _| b.host.menu_pick.set(Some(4)));
    click(&mut s, "pref-dns");
    assert!(b.read_with(&s, |b, _| b.host.menus.borrow().last().is_some_and(|items| items.len() == 5)));
    assert_eq!(b.read_with(&s, |b, _| b.settings.web.secure_dns.clone()), baa_model::SecureDns::Automatic, "never Custom(\"\")");
    s.simulate_input("not a url");
    s.simulate_keystrokes("enter");
    assert_eq!(b.read_with(&s, |b, _| b.settings.web.secure_dns.clone()), baa_model::SecureDns::Automatic);
    s.simulate_keystrokes("secondary-a");
    s.simulate_input("https://dns.example/q");
    s.simulate_keystrokes("enter");
    assert_eq!(b.read_with(&s, |b, _| b.settings.web.secure_dns.clone()), baa_model::SecureDns::Custom("https://dns.example/q".into()));
}

#[gpui::test]
fn a_refused_exception_keeps_the_form_open_with_a_reason(cx: &mut TestAppContext) {
    let (b, vcx) = browser(cx);
    b.read_with(vcx, |b, _| b.host.refuse_rules.set(true));
    let h = open_settings(&b, vcx);
    let mut s = tall(h, cx);
    click(&mut s, "tab:Sites");
    click(&mut s, "site-kind:site.camera");
    click(&mut s, "add-rule:site.camera");
    s.simulate_input("x.org");
    click(&mut s, "add-state:site.camera:Allow");
    assert!(drawn(&mut s, "add-error:site.camera") && drawn(&mut s, "add-form:site.camera"));
}

#[gpui::test]
fn clearing_nothing_calls_nothing(cx: &mut TestAppContext) {
    let (b, vcx) = browser(cx);
    let h = open_settings(&b, vcx);
    let mut s = tall(h, cx);
    click(&mut s, "tab:Privacy");
    click(&mut s, "clear-open");
    for id in ["clear-history", "clear-site-data", "clear-cache"] {
        click(&mut s, id);
    }
    click(&mut s, "clear-confirm");
    b.read_with(&s, |b, _| assert!(b.host.clears.borrow().is_empty()));
}

#[gpui::test]
fn the_site_details_address_opens_one_site_and_sets_its_permission(cx: &mut TestAppContext) {
    let (b, vcx) = browser(cx);
    b.update_in(vcx, |b, window, cx| b.open_url("chrome://settings/content/siteDetails?site=https://a.com", window, cx));
    vcx.run_until_parked();
    let h = b.read_with(vcx, |b, _| b.settings_window).expect("the settings window opened");
    assert_eq!(tab(h, vcx), Tab::Sites);
    let mut s = tall(h, cx);
    assert!(drawn(&mut s, "site-back") && !drawn(&mut s, "site-kind:site.popups"), "the one-site view, not the list");
    click(&mut s, "site:site.camera:Block");
    b.read_with(&s, |b, _| {
        assert_eq!(b.host.permissions.borrow().last(), Some(&("https://a.com".to_string(), Permission::Camera, PermissionState::Block)));
    });
    click(&mut s, "site-back");
    assert!(drawn(&mut s, "site-kind:site.popups"), "back to the list");
}

#[gpui::test]
fn the_claude_switch_goes_through_the_browser(cx: &mut TestAppContext) {
    let (b, vcx) = browser(cx);
    let h = open_settings(&b, vcx);
    let mut s = tall(h, cx);
    h.update(&mut s, |v, _, cx| v.select_tab(Tab::Claude, cx)).unwrap();
    assert!(!b.read_with(&s, |b, _| b.settings.claude.enabled));
    click(&mut s, "pref-claude");
    assert!(b.read_with(&s, |b, _| b.settings.claude.enabled));
}

#[gpui::test]
fn the_updates_row_switches_the_updater_and_has_no_switch_without_one(cx: &mut TestAppContext) {
    use std::{cell::Cell, rc::Rc};
    let (b, vcx) = browser(cx);
    let h = open_settings(&b, vcx);
    let mut s = tall(h, cx);
    h.update(&mut s, |v, _, cx| v.select_tab(Tab::System, cx)).unwrap();
    assert!(!drawn(&mut s, "pref-auto-update"), "a build without an updater has nothing to switch");

    let automatic = Rc::new(Cell::new(true));
    let (get, set) = (automatic.clone(), automatic.clone());
    h.update(&mut s, |_, _, cx| {
        cx.set_global(crate::Updater {
            automatic: Box::new(move || get.get()),
            set_automatic: Box::new(move |on| set.set(on)),
            install: Box::new(|| panic!("the row never installs")),
            check: Box::new(|| panic!("the switch never checks")),
        });
        cx.notify();
    })
    .unwrap();
    click(&mut s, "pref-auto-update");
    assert!(!automatic.get());
    click(&mut s, "pref-auto-update");
    assert!(automatic.get());
}

#[gpui::test]
fn check_for_updates_asks_the_updater_once_per_check_and_is_not_offered_without_one(cx: &mut TestAppContext) {
    use std::{cell::Cell, rc::Rc};
    let (b, vcx) = browser(cx);
    let h = open_settings(&b, vcx);
    let mut s = tall(h, cx);
    h.update(&mut s, |v, _, cx| v.select_tab(Tab::System, cx)).unwrap();
    let status = |s: &mut VisualTestContext| s.update(|_, cx| cx.try_global::<crate::UpdateCheck>().cloned().unwrap_or_default());
    assert!(!drawn(&mut s, "check-updates"), "a build without an updater offers no check");

    let checks = Rc::new(Cell::new(0));
    let count = checks.clone();
    h.update(&mut s, |_, _, cx| {
        cx.set_global(crate::Updater {
            automatic: Box::new(|| true),
            set_automatic: Box::new(|_| {}),
            install: Box::new(|| panic!("checking never installs")),
            check: Box::new(move || count.set(count.get() + 1)),
        });
        cx.notify();
    })
    .unwrap();
    click(&mut s, "check-updates");
    assert_eq!((checks.get(), status(&mut s)), (1, crate::UpdateCheck::Checking));
    click(&mut s, "check-updates");
    assert_eq!(checks.get(), 1, "a check under way is not started again");

    s.update(|_, cx| cx.set_global(crate::UpdateCheck::UpToDate)); // the shell's answer
    click(&mut s, "check-updates");
    assert_eq!((checks.get(), status(&mut s)), (2, crate::UpdateCheck::Checking), "an answered check can run again");
}

#[gpui::test]
fn baas_own_appearance_turns_auto_spaces_and_chrome_pages_dark_and_leaves_websites(cx: &mut TestAppContext) {
    let (b, vcx) = browser(cx);
    let h = open_settings(&b, vcx);
    let mut s = tall(h, cx);
    click(&mut s, "tab:Appearance");
    let bottom = |b: &Browser<MockHost>| crate::theme::to_oklch(b.gradient_to.2)[0];
    b.read_with(&s, |b, _| assert!(!b.dark && bottom(b) > 0.6, "System is the window's appearance, light under test"));
    click(&mut s, "pref-appearance:2");
    b.read_with(&s, |b, _| {
        assert!(b.dark && bottom(b) < 0.45, "an Auto Space goes deep");
        assert!(b.host.skins.borrow().last().unwrap().2, "Chrome's pages are told dark");
        assert_eq!(b.settings.page_scheme, baa_model::PageScheme::System, "websites keep their own setting");
        assert_eq!(b.store().unwrap().load_settings().unwrap().appearance, baa_model::PageScheme::Dark, "saved");
    });
    click(&mut s, "pref-appearance:1");
    b.read_with(&s, |b, _| {
        assert!(!b.dark && bottom(b) > 0.6);
        assert!(!b.host.skins.borrow().last().unwrap().2);
    });
}

#[gpui::test]
fn update_rows_for_extensions_and_revocations_are_on_and_save(cx: &mut TestAppContext) {
    let (b, vcx) = browser(cx);
    let h = open_settings(&b, vcx);
    let mut s = tall(h, cx);
    click(&mut s, "tab:Privacy");
    assert!(b.read_with(&s, |b, _| b.settings.extension_updates && b.settings.revocation_updates));
    click(&mut s, "pref-extension-updates");
    click(&mut s, "pref-revocation-updates");
    b.read_with(&s, |b, _| {
        let saved = b.store().unwrap().load_settings().unwrap();
        assert!(!saved.extension_updates && !saved.revocation_updates);
        let applied = b.host.applied.borrow();
        assert!(!applied.as_ref().unwrap().extension_updates && !applied.as_ref().unwrap().revocation_updates);
    });
    assert_eq!(rows::find("extension_updates").map(|r| r.tab), Some(Tab::Privacy));
    assert_eq!(rows::find("revocation_updates").map(|r| r.tab), Some(Tab::Privacy));
}

#[gpui::test]
fn an_extension_that_asks_for_more_is_reviewed_on_a_tab_never_switched_on(cx: &mut TestAppContext) {
    let (b, vcx) = browser(cx);
    let grown = ExtensionInfo { id: "grown".into(), name: "Grown".into(), needs_approval: true, ..Default::default() };
    b.update(vcx, |b, _| *b.host.extension_details.borrow_mut() = vec![grown]);
    let h = open_settings(&b, vcx);
    let mut s = tall(h, cx);
    click(&mut s, "tab:Extensions");
    assert!(drawn(&mut s, "ext-review") && !drawn(&mut s, "ext-on"));

    let space = b.read_with(&s, |b, _| b.session.active_space().unwrap());
    click(&mut s, "ext-review");
    b.read_with(&s, |b, _| {
        assert_eq!(*b.host.extension_changes.borrow(), [("grown".to_string(), ExtensionChange::Enable(true))]);
        assert!(b.session.space(space).unwrap().active_tab.is_some(), "the Space has a tab to ask on");
        assert!(b.toast.is_none());
    });
    b.read_with(&s, |b, _| b.host.change_result.set(false));
    click(&mut s, "ext-review");
    assert!(b.read_with(&s, |b, _| b.toast.as_ref().is_some_and(|t| t.contains("Couldn't turn the extension on"))));
}

#[gpui::test]
fn extensions_changed_rereads_that_spaces_list(cx: &mut TestAppContext) {
    let (b, vcx) = browser(cx);
    let h = open_settings(&b, vcx);
    let mut s = tall(h, cx);
    click(&mut s, "tab:Extensions");
    assert!(b.read_with(&s, |b, _| b.extensions_page.list.as_ref().is_some_and(|l| l.is_empty())));

    let grown = ExtensionInfo { id: "grown".into(), name: "Grown".into(), needs_approval: true, ..Default::default() };
    let (source, profile) = b.read_with(&s, |b, _| {
        *b.host.extension_details.borrow_mut() = vec![grown];
        (b.host.extensions_changed.clone(), b.active_space().unwrap().profile)
    });
    source.update(&mut s, |_, cx| cx.emit(profile));
    s.run_until_parked();
    assert!(b.read_with(&s, |b, _| b.extensions_page.list.as_ref().is_some_and(|l| l.len() == 1 && l[0].needs_approval)));
    assert!(drawn(&mut s, "ext-review"));
}

#[gpui::test]
fn dark_reader_is_set_up_in_appearance_and_reaches_the_engine(cx: &mut TestAppContext) {
    use baa_model::{DarkAuto, DarkEngine, DarkMode};
    let (b, vcx) = browser(cx);
    b.update_in(vcx, |b, window, cx| b.open_url("https://www.example.com/a", window, cx));
    let h = open_settings(&b, vcx);
    let mut s = tall(h, cx);
    click(&mut s, "tab:Appearance");
    b.read_with(&s, |b, _| assert_eq!(*b.host.dark.borrow(), None, "off until it is turned on"));

    click(&mut s, "pref-dark:1");
    click(&mut s, "dark-open");
    click(&mut s, "dark-brightness:more");
    click(&mut s, "dark-sepia:more");
    click(&mut s, "dark-sepia:less");
    click(&mut s, "dark-sepia:less");
    click(&mut s, "dark-stroke:more");
    click(&mut s, "pref-dark-engine:2");
    click(&mut s, "pref-dark-mode:1");
    b.read_with(&s, |b, _| {
        let dark = &b.settings.dark;
        assert_eq!(dark.mode, DarkMode::On);
        assert_eq!((dark.theme.brightness, dark.theme.sepia, dark.theme.text_stroke), (105, 0, 1), "sepia stops at its floor");
        assert_eq!((dark.theme.engine, dark.theme.dark), (DarkEngine::FilterPlus, false));
        assert_eq!(b.host.dark.borrow().as_ref(), Some(dark), "the engine has what the window shows");
    });

    // The open site is offered until it is listed; then its row in the list decides.
    click(&mut s, "pref-dark-here:2");
    b.read_with(&s, |b, _| assert_eq!((b.settings.dark.never.clone(), b.settings.dark.always.len()), (vec!["example.com".to_string()], 0)));
    assert!(!drawn(&mut s, "dark-here") && drawn(&mut s, "dark-site:example.com"));
    click(&mut s, "dark-site-choice:0");
    b.read_with(&s, |b, _| assert_eq!((b.settings.dark.always.clone(), b.settings.dark.never.len()), (vec!["example.com".to_string()], 0)));
    click(&mut s, "dark-site-remove:example.com");
    b.read_with(&s, |b, _| assert_eq!(b.settings.dark.choice("example.com"), None));

    // Settings of its own for that site start as the ones for all sites and change alone.
    click(&mut s, "dark-theme-here");
    click(&mut s, "dark-contrast:less");
    b.read_with(&s, |b, _| {
        let dark = &b.settings.dark;
        assert_eq!(dark.site_themes.len(), 1);
        let (site, own) = &dark.site_themes[0];
        assert_eq!((site.as_str(), own.contrast, own.brightness, dark.theme.contrast), ("example.com", 95, 105, 100));
    });
    click(&mut s, "pref-dark-theme:0");
    click(&mut s, "dark-contrast:more");
    b.read_with(&s, |b, _| assert_eq!((b.settings.dark.theme.contrast, b.settings.dark.site_themes[0].1.contrast), (105, 95)));
    click(&mut s, "pref-dark-theme:1");
    click(&mut s, "dark-theme-remove");
    b.read_with(&s, |b, _| assert!(b.settings.dark.site_themes.is_empty()));

    click(&mut s, "dark-site");
    s.simulate_input("https://News.Example.org/");
    click(&mut s, "dark-site-never");
    click(&mut s, "dark-site");
    s.simulate_input("not a site");
    click(&mut s, "dark-site-always");
    b.read_with(&s, |b, _| assert_eq!((b.settings.dark.never.clone(), b.settings.dark.always.len()), (vec!["news.example.org".to_string()], 0)));

    // A font goes in on leaving the field, without what would end its declaration.
    click(&mut s, "dark-font");
    s.simulate_input("Georgia; } body {");
    click(&mut s, "dark-site");
    b.read_with(&s, |b, _| assert_eq!(b.settings.dark.theme.font, "Georgia  body"));

    // Auto, on a schedule that covers no minute: off, whatever the hour.
    click(&mut s, "pref-dark:2");
    click(&mut s, "pref-dark-auto:1");
    for (field, time) in [("dark-from", "7:15"), ("dark-to", "7:15"), ("dark-to", "25:00")] {
        click(&mut s, field);
        s.simulate_keystrokes("secondary-a");
        s.simulate_input(time);
        s.simulate_keystrokes("enter");
    }
    b.read_with(&s, |b, _| {
        let dark = &b.settings.dark;
        assert_eq!((dark.mode, dark.auto, dark.from, dark.to), (DarkMode::Auto, DarkAuto::Time, 7 * 60 + 15, 7 * 60 + 15), "25:00 is no time");
        assert_eq!(*b.host.dark.borrow(), None);
    });
    h.read_with(&s, |v, _| assert_eq!(v.text(crate::settings::Field::DarkTo), "7:15", "the field shows what was kept")).unwrap();
}

#[gpui::test]
fn dark_reader_follows_baas_look_on_auto(cx: &mut TestAppContext) {
    let (b, vcx) = browser(cx);
    b.update_in(vcx, |b, window, cx| {
        b.settings.dark.mode = baa_model::DarkMode::Auto;
        b.settings.appearance = baa_model::PageScheme::Light;
        b.save_settings(cx);
        b.sync_dark(window);
        assert_eq!(*b.host.dark.borrow(), None, "light");
        b.settings.appearance = baa_model::PageScheme::Dark;
        b.save_settings(cx);
        b.sync_dark(window);
        assert!(b.host.dark.borrow().is_some(), "dark");
    });
}

#[gpui::test]
fn a_site_visited_in_incognito_is_not_offered_to_dark_readers_lists(cx: &mut TestAppContext) {
    let (b, vcx) = browser(cx);
    b.update_in(vcx, |b, window, cx| {
        b.open_url("https://saved.example/", window, cx);
        assert_eq!(b.dark_site(), Some("saved.example".into()));
        b.open_url("baa://flags", window, cx);
        assert_eq!(b.dark_site(), None, "a page of Chrome's own is no site");
        let id = b.session.add_ephemeral_space("Incognito", baa_web::WebHost::ephemeral_profile(&*b.host));
        b.activate_space(id, window, cx);
        b.open_url("https://secret.example/", window, cx);
        assert_eq!(b.dark_site(), None, "an incognito Space");
    });
    let h = open_settings(&b, vcx);
    let mut s = tall(h, cx);
    click(&mut s, "tab:Appearance");
    click(&mut s, "dark-open");
    assert!(drawn(&mut s, "row:dark_theme") && drawn(&mut s, "dark-theme-site"));
    assert!(!drawn(&mut s, "dark-here") && !drawn(&mut s, "dark-theme-here"), "no row and no button names the site");

    let (p, pcx) = crate::tests_windows::open(&mut s, true);
    p.update_in(pcx, |p, window, cx| {
        p.open_url("https://secret.example/", window, cx);
        assert_eq!(p.dark_site(), None, "a private window");
    });
    let stored = b.read_with(&s, |b, _| b.store().unwrap().load_settings().unwrap());
    assert_eq!(stored.dark, baa_model::DarkReader::default());
}

#[gpui::test]
fn a_space_has_its_own_page_to_rename_and_delete_it(cx: &mut TestAppContext) {
    let (b, vcx) = browser(cx);
    let work = b.update_in(vcx, |b, window, cx| {
        b.new_space(window, cx);
        b.session.active_space().unwrap()
    });
    let h = open_settings(&b, vcx);
    let mut s = tall(h, cx);
    click(&mut s, "tab:Spaces");
    let row: &'static str = Box::leak(format!("space:{}", work.0).into_boxed_str());
    click(&mut s, row);
    assert!(drawn(&mut s, "space-name") && drawn(&mut s, "settings-back") && drawn(&mut s, "tab:sub"));

    click(&mut s, "space-name");
    s.simulate_keystrokes("secondary-a");
    s.simulate_input("🧪 Lab");
    s.simulate_keystrokes("enter");
    assert_eq!(b.read_with(&s, |b, _| b.session.space(work).map(|s| (s.icon.clone(), s.name.clone()))), Some(("🧪".into(), "Lab".into())));

    click(&mut s, "space-delete");
    assert!(drawn(&mut s, "space-delete-cancel"));
    assert!(b.read_with(&s, |b, _| b.session.space(work).is_some()), "asking deletes nothing");
    click(&mut s, "space-delete");
    assert!(b.read_with(&s, |b, _| b.session.space(work).is_none()));
    assert!(h.update(&mut s, |v, _, _| v.page.is_none() && v.tab == Tab::Spaces).unwrap(), "back on the list");
}
