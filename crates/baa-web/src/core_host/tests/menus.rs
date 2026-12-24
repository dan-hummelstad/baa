use super::*;

fn row(label: &str, command: c_int, depth: u8, kind: u8) -> Row {
    Row { label: label.into(), command, depth, kind, enabled: true, checked: false }
}

fn sample_rows() -> Vec<Row> {
    vec![
        row("Open link", 100, 0, 0),
        row("", -1, 0, ffi::MENU_SEPARATOR),
        row("Share", -1, 0, ffi::MENU_SUBMENU),
        row("Mail", 200, 1, 0),
        row("More", -1, 1, ffi::MENU_SUBMENU),
        row("Deep", 201, 2, 0),
        row("Copy", 101, 0, 0),
        row("Inspect", 300, 0, ffi::MENU_INSPECT),
    ]
}

#[test]
fn menu_rows_become_a_tree_with_the_row_index_as_id() {
    let action = |label: &str, id| MenuItem::Action { label: label.into(), enabled: true, checked: false, id };
    assert_eq!(
        menu_tree(&sample_rows()),
        [
            action("Open link", 0),
            MenuItem::Separator,
            MenuItem::Submenu {
                label: "Share".into(),
                items: vec![
                    action("Mail", 3),
                    MenuItem::Submenu { label: "More".into(), items: vec![action("Deep", 5)] },
                ],
            },
            action("Copy", 6),
            action("Inspect", 7),
        ]
    );
    assert_eq!(menu_tree(&[]), []);
    assert_eq!(menu_tree(&[row("lost", 1, 1, 0)]), [], "a row below nothing ends the menu");
}

#[test]
fn a_picked_row_runs_unless_it_is_inspect_on_a_tab() {
    let rows = sample_rows();
    assert_eq!(menu_answer(&rows, Some(6), PageKind::Tab), (101, None));
    assert_eq!(menu_answer(&rows, Some(5), PageKind::Popup), (201, None));
    assert_eq!(menu_answer(&rows, Some(7), PageKind::Tab), (-1, Some(Own::Inspect)), "baa's DevTools, not Chrome's");
    assert_eq!(menu_answer(&rows, Some(7), PageKind::Popup), (300, None), "Chrome's window");
    assert_eq!(menu_answer(&rows, Some(7), PageKind::DevTools), (300, None));
    assert_eq!(menu_answer(&rows, None, PageKind::Tab), (-1, None));
    assert_eq!(menu_answer(&rows, Some(99), PageKind::Tab), (-1, None));
    assert_eq!(menu_answer(&rows, Some(8), PageKind::Tab), (-1, Some(Own::Shelf)), "Chrome is told nothing was picked");
}

#[test]
fn put_on_shelf_stands_above_inspect_and_below_the_page_s_own_rows() {
    let mut rows = sample_rows();
    rows.insert(7, row("", -1, 0, ffi::MENU_SEPARATOR));
    let items = with_shelf(menu_tree(&rows), &rows);
    let labels: Vec<&str> = items
        .iter()
        .map(|i| match i {
            MenuItem::Separator => "-",
            MenuItem::Submenu { label, .. } | MenuItem::Action { label, .. } => label,
        })
        .collect();
    assert_eq!(labels, ["Open link", "-", "Share", "Copy", "-", "Put on Shelf", "-", "Inspect"]);
    assert_eq!(with_shelf(menu_tree(&[]), &[]).len(), 2);
}

#[test]
fn an_incognito_page_s_menu_has_no_shelf() {
    assert!(offers_shelf(PageKind::Tab, ProfileId(1)));
    assert!(!offers_shelf(PageKind::Tab, ProfileId(u64::MAX)));
    assert!(!offers_shelf(PageKind::Popup, ProfileId(1)));
    assert!(!offers_shelf(PageKind::DevTools, ProfileId(1)));
}

#[gpui::test]
fn a_menu_for_a_page_that_is_gone_is_closed_at_once_and_never_by_the_callback(cx: &mut TestAppContext) {
    let env = Env::new(cx);
    let label = c"Copy";
    let items = [ffi::MenuItem {
        label: label.as_ptr(),
        command: 101,
        depth: 0,
        kind: 0,
        enabled: true,
        checked: false,
    }];
    (env.callbacks.context_menu)(env.ctx(), 0xdead0, 9, 1., 2., items.as_ptr(), 1);
    assert_eq!(calls("context_menu_done"), Vec::<String>::new(), "not inside the callback");
    cx.run_until_parked();
    assert_eq!(calls("context_menu_done"), ["context_menu_done 9 -1"]);
}

#[gpui::test]
fn a_download_is_listed_in_place_and_announced_once(cx: &mut TestAppContext) {
    let env = Env::new(cx);
    let page = env.page(1, "https://a.test", cx);
    let tab = env.tab_of(&page, cx);
    let seen = events(&page, cx);
    let send = |tab: TabId, id: u64, received: i64, state: c_int| {
        let download = ffi::Download {
            id,
            url: c"https://a.test/f.zip".as_ptr(),
            path: c"/tmp/f.zip".as_ptr(),
            received_bytes: received,
            total_bytes: 10,
            state,
            ephemeral: false,
            danger: 0,
            insecure: false,
        };
        (env.callbacks.download)(env.ctx(), tab, &download);
    };

    send(tab, 4, 0, 0);
    send(tab, 4, 5, 0);
    send(0, 5, 0, 0);
    send(tab, 4, 10, 1);
    cx.run_until_parked();

    assert_eq!(*seen.borrow(), [PageEvent::DownloadStarted], "once for id 4; id 5 has no page");
    let items = env.host.downloads().read_with(cx, |list, _| list.items.clone());
    assert_eq!(items.len(), 2);
    assert_eq!((items[0].id, items[0].received_bytes, items[0].state), (4, 10, DownloadState::Complete));
    assert_eq!(items[1].state, DownloadState::InProgress);

    env.host.cancel_download(5u64);
    assert_eq!(calls("download_cancel"), ["download_cancel 5"]);
}

#[gpui::test]
fn a_held_download_carries_incognito_and_danger_and_waits_for_the_user(cx: &mut TestAppContext) {
    let env = Env::new(cx);
    let send = |id: u64, ephemeral: bool, danger: c_int, insecure: bool| {
        let download = ffi::Download {
            id,
            url: c"http://a.test/f.command".as_ptr(),
            path: c"".as_ptr(),
            received_bytes: 0,
            total_bytes: -1,
            state: ffi::DOWNLOAD_IN_PROGRESS,
            ephemeral,
            danger,
            insecure,
        };
        (env.callbacks.download)(env.ctx(), 0, &download);
    };
    send(1, true, 1, false);
    send(2, false, 0, true);
    send(3, false, 0, false);
    cx.run_until_parked();
    let items = env.host.downloads().read_with(cx, |list, _| list.items.clone());
    let got: Vec<_> = items.iter().map(|d| (d.ephemeral, d.danger)).collect();
    assert_eq!(got, [(true, Some(DangerKind::Dangerous)), (false, Some(DangerKind::Insecure)), (false, None)]);

    env.host.download_validate(1);
    env.host.download_discard(2);
    assert_eq!(calls("download_"), ["download_validate 1", "download_discard 2"]);
}
