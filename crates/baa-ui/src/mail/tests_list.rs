//! Tests of list, on MockHost and an in-memory Mail.

use baa_mail::{testing, AccountId, Action, Category, Filter, Flags, MailSpace, View};
use baa_model::SpaceId;
use gpui::TestAppContext;

use super::{nav::inbox_unread, Field};
use crate::{browser::menus::MenuEntry, tests_mail::*};

fn mail_in(ts: u64, from: &str, subject: &str) -> Vec<u8> {
    testing::message(from, "dan@example.com", subject, ts, "", "Hei")
}

fn view_of(b: &B, cx: &mut gpui::VisualTestContext, space: MailSpace) -> View {
    b.read_with(cx, |b, _| b.mail.as_ref().unwrap().view().unwrap_or(View { space, folder: None, account: None, filter: Filter::All, search: String::new() }))
}

#[gpui::test]
fn two_accounts_make_one_list_and_a_scope_filters_it(cx: &mut TestAppContext) {
    let (b, cx, mail, folders) = with_account(cx);
    let space = mail_space(&b, cx);
    let second = mail.seed_account(&testing::account(2, Some(space), "dan@work.example"));
    mail.seed_message(folders[0], "1", &mail_in(1_700_000_000, "a@x.example", "One"), Flags::default(), false);
    mail.seed_message(second[0], "1", &mail_in(1_700_000_100, "b@x.example", "Two"), Flags::default(), false);
    b.update(cx, |_, cx| cx.notify());
    assert!(drawn(cx, "mail-row-0") && drawn(cx, "mail-row-1"));
    assert_eq!(mail.count(&view_of(&b, cx, space)), 2);

    b.update(cx, |b, cx| b.set_scope(Some(AccountId(2)), cx));
    assert_eq!(mail.count(&view_of(&b, cx, space)), 1);
    assert!(drawn(cx, "mail-row-0") && !drawn(cx, "mail-row-1"));
    assert_eq!(mail.view_state(space).account, Some(AccountId(2)));
}

#[gpui::test]
fn the_fold_lists_each_accounts_folders_a_folder_opens_in_the_mail_view_and_an_account_folds_away(cx: &mut TestAppContext) {
    let (b, cx, mail, _) = with_account(cx);
    let space = mail_space(&b, cx);
    let second = mail.seed_account(&testing::account(2, Some(space), "dan@work.example"));
    b.update(cx, |b, cx| b.set_scope(Some(AccountId(1)), cx));
    assert!(drawn(cx, "nav-account-1") && drawn(cx, "nav-account-2"), "every account, whatever the scope");
    let sent: &'static str = format!("nav-folder-{}", second[2].0).leak();
    let click = |cx: &mut gpui::VisualTestContext, at: &'static str| {
        let at = cx.debug_bounds(at).unwrap().center();
        cx.simulate_click(at, gpui::Modifiers::none());
        cx.run_until_parked();
    };
    click(cx, sent);
    b.read_with(cx, |b, _| {
        let state = &b.mail.as_ref().unwrap().state;
        assert_eq!((state.folder, state.account), (Some(second[2]), None), "the folder, out of the other account's scope");
    });
    // Its folders are taken in under the header, then let out again: frames only draw when asked.
    let settle = |cx: &mut gpui::VisualTestContext| {
        for _ in 0..40 {
            cx.executor().advance_clock(std::time::Duration::from_millis(33));
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
        }
    };
    click(cx, "nav-account-2");
    assert!(drawn(cx, sent), "on its way in");
    settle(cx);
    assert!(!drawn(cx, sent), "folded away");
    click(cx, "nav-account-2");
    settle(cx);
    assert!(drawn(cx, sent), "and back");
    click(cx, sent);
    b.read_with(cx, |b, _| assert_eq!(b.mail.as_ref().unwrap().state.folder, Some(second[2]), "let out, its rows take clicks"));
}

#[gpui::test]
fn the_lists_title_is_the_way_to_another_account_when_there_is_one(cx: &mut TestAppContext) {
    let (b, cx, mail, _) = with_account(cx);
    let space = mail_space(&b, cx);
    let menus = |b: &B, cx: &mut gpui::VisualTestContext| b.read_with(cx, |b, _| b.host.menus.borrow().len());
    let click = |cx: &mut gpui::VisualTestContext| {
        let at = cx.debug_bounds("mail-title").expect("the list has its title").center();
        cx.simulate_click(at, gpui::Modifiers::none());
        cx.run_until_parked();
    };
    let before = menus(&b, cx);
    click(cx);
    assert_eq!(menus(&b, cx), before, "one account: the title is only a title");

    mail.seed_account(&testing::account(2, Some(space), "dan@work.example"));
    b.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    b.read_with(cx, |b, _| b.host.menu_pick.set(Some(2)));
    click(cx);
    assert_eq!(menus(&b, cx), before + 1, "two: it opens the account picker");
    assert_eq!(mail.view_state(space).account, Some(AccountId(2)), "and the pick is the scope");
}

#[test]
fn a_folder_with_a_role_is_named_for_it_and_the_users_own_keeps_its_name() {
    use baa_mail::{Folder, FolderId, Role};
    let label = |name: &str, role| super::nav::folder_label(&Folder { id: FolderId(1), account: AccountId(1), name: name.into(), role, unread: 0 });
    assert_eq!(label("INBOX", Role::Inbox), "Inbox");
    assert_eq!(label("[Gmail]/Sent Mail", Role::Sent), "Sent");
    assert_eq!(label("Receipts 2026", Role::Other), "Receipts 2026");
}

#[gpui::test]
fn an_open_folder_is_the_selected_row_and_its_account_is_the_scope(cx: &mut TestAppContext) {
    let (b, cx, mail, folders) = with_account(cx);
    let space = mail_space(&b, cx);
    let second = mail.seed_account(&testing::account(2, Some(space), "dan@work.example"));
    b.update(cx, |_, cx| cx.notify());
    let rows = [None, Some(folders[0]), Some(second[0]), Some(second[2])];
    let shown = |cx: &mut gpui::VisualTestContext| {
        b.read_with(cx, |b, _| {
            let ui = b.mail.as_ref().unwrap();
            (ui.scope(&mail.folders(space)), rows.map(|f| ui.in_folder(f)), ui.filter)
        })
    };
    let click = |cx: &mut gpui::VisualTestContext, folder: baa_mail::FolderId| {
        let at = cx.debug_bounds(format!("nav-folder-{}", folder.0).leak()).unwrap().center();
        cx.simulate_click(at, gpui::Modifiers::none());
        cx.run_until_parked();
    };
    let primary = Filter::Category(Category::Primary);
    assert_eq!(shown(cx), (None, [true, false, false, false], primary), "All inboxes, on its Primary pill");

    click(cx, second[0]);
    assert_eq!(shown(cx), (Some(AccountId(2)), [false, false, true, false], primary), "an inbox on its Primary pill is still that inbox");
    click(cx, second[2]);
    assert_eq!(shown(cx), (Some(AccountId(2)), [false, false, false, true], Filter::All));

    b.update(cx, |b, cx| b.set_scope(Some(AccountId(1)), cx));
    assert_eq!(shown(cx), (Some(AccountId(1)), [true, false, false, false], primary), "a chip is that account's inbox, so it leaves the folder");
}

#[gpui::test]
fn the_unread_count_follows_a_read(cx: &mut TestAppContext) {
    let (b, cx, mail, folders) = with_account(cx);
    let space = mail_space(&b, cx);
    let id = mail.seed_message(folders[0], "1", &mail_in(1_700_000_000, "a@x.example", "One"), Flags::default(), false);
    assert_eq!(inbox_unread(&mail.folders(space), None), 1);
    mail.act(&[id], Action::Read(true));
    assert_eq!(inbox_unread(&mail.folders(space), None), 0);
    drop((b, cx));
}

#[gpui::test]
fn ten_thousand_rows_scroll_without_being_built(cx: &mut TestAppContext) {
    let (b, cx, mail, folders) = with_account(cx);
    for i in 0..10_000u64 {
        mail.seed_message(folders[0], &(i + 1).to_string(), &mail_in(1_700_000_000 + i, "a@x.example", "Hi"), Flags::default(), false);
    }
    assert!(drawn(cx, "mail-row-0"));
    assert!(!drawn(cx, "mail-row-9999"));
    b.read_with(cx, |b, _| b.mail.as_ref().unwrap().list.scroll_to_item(9_999, gpui::ScrollStrategy::Top));
    b.update(cx, |_, cx| cx.notify());
    assert!(drawn(cx, "mail-row-9999") && !drawn(cx, "mail-row-0"));
}

#[gpui::test]
fn typing_backspace_in_the_search_field_deletes_a_character_not_a_message(cx: &mut TestAppContext) {
    let (b, cx, mail, folders) = with_account(cx);
    let space = mail_space(&b, cx);
    mail.seed_message(folders[0], "1", &mail_in(1_700_000_000, "a@x.example", "One"), Flags::default(), false);
    b.update_in(cx, |b, w, cx| b.focus_mail_field(Field::Search, w, cx));
    cx.simulate_keystrokes("a b backspace");
    b.read_with(cx, |b, _| assert_eq!(b.mail.as_ref().unwrap().search.text, "a"));
    let all = View { space, folder: None, account: None, filter: Filter::All, search: String::new() };
    assert_eq!(mail.count(&all), 1);
}

#[gpui::test]
fn a_folder_and_the_scope_come_back_after_a_space_switch(cx: &mut TestAppContext) {
    let (b, cx, _mail, folders) = with_account(cx);
    let first: SpaceId = b.read_with(cx, |b, _| b.session.active_space().unwrap());
    b.update(cx, |b, cx| b.open_list(Some(folders[3]), Filter::All, cx));
    cx.dispatch_action(crate::actions::NewSpace);
    cx.simulate_keystrokes("escape");
    b.update_in(cx, |b, w, cx| {
        assert_ne!(b.session.active_space(), Some(first));
        b.activate_space(first, w, cx);
    });
    b.read_with(cx, |b, _| assert_eq!(b.mail.as_ref().unwrap().state.folder, Some(folders[3])));
}

#[gpui::test]
fn the_mail_section_shows_the_add_an_account_card_without_an_account(cx: &mut TestAppContext) {
    let (b, cx) = with_mail(cx);
    b.update_in(cx, |b, window, cx| b.show_mail(true, window, cx));
    assert!(drawn(cx, "mail-add-account") && !drawn(cx, "mail-account-select"));
    let space = mail_space(&b, cx);
    mail(&b, cx).seed_account(&testing::account(1, Some(space), "dan@example.com"));
    b.update(cx, |_, cx| cx.notify());
    assert!(drawn(cx, "mail-account-select") && !drawn(cx, "mail-add-account"));
}

fn scope_menu(b: &B, cx: &mut gpui::VisualTestContext) -> Vec<(String, bool)> {
    b.read_with(cx, |b, _| {
        b.mail_scope_menu()
            .into_iter()
            .map(|e| match e {
                MenuEntry::Item { label, checked, .. } => (label, checked),
                _ => ("---".into(), false),
            })
            .collect()
    })
}

fn run_scope_item(b: &B, cx: &mut gpui::VisualTestContext, at: usize) {
    b.update_in(cx, |b, window, cx| {
        if let Some(MenuEntry::Item { run, .. }) = b.mail_scope_menu().into_iter().nth(at) {
            run(b, window, cx);
        }
    });
}

#[gpui::test]
fn the_account_picker_narrows_the_list_to_one_account_and_back(cx: &mut TestAppContext) {
    let (b, cx, mail, folders) = with_account(cx);
    let space = mail_space(&b, cx);
    let second = mail.seed_account(&testing::account(2, Some(space), "dan@work.example"));
    mail.seed_message(folders[0], "1", &mail_in(1_700_000_000, "a@x.example", "One"), Flags::default(), false);
    mail.seed_message(second[0], "1", &mail_in(1_700_000_100, "b@x.example", "Two"), Flags::default(), false);
    b.update(cx, |_, cx| cx.notify());
    let menu = scope_menu(&b, cx);
    assert_eq!(menu.iter().map(|(l, _)| l.as_str()).collect::<Vec<_>>(), ["All inboxes", "dan@example.com", "dan@work.example"]);
    assert_eq!(menu.iter().map(|(_, c)| *c).collect::<Vec<_>>(), [true, false, false]);

    run_scope_item(&b, cx, 2);
    b.read_with(cx, |b, _| assert_eq!(b.mail.as_ref().unwrap().state.account, Some(AccountId(2))));
    assert_eq!(mail.count(&view_of(&b, cx, space)), 1);
    assert!(drawn(cx, "mail-account-select") && drawn(cx, "mail-row-0") && !drawn(cx, "mail-row-1"));
    assert_eq!(scope_menu(&b, cx).iter().map(|(_, c)| *c).collect::<Vec<_>>(), [false, false, true]);

    run_scope_item(&b, cx, 0);
    assert_eq!(mail.count(&view_of(&b, cx, space)), 2);
    assert_eq!(scope_menu(&b, cx)[0], ("All inboxes".to_string(), true));

    b.update_in(cx, |b, window, cx| {
        b.host.menu_pick.set(Some(1));
        b.open_menu(crate::browser::MenuKind::MailScope, gpui::point(gpui::px(10.), gpui::px(10.)), window, cx)
    });
    cx.run_until_parked();
    b.read_with(cx, |b, _| {
        assert_eq!(b.host.menus.borrow().last().unwrap().len(), 3);
        assert_eq!(b.mail.as_ref().unwrap().state.account, Some(AccountId(1)));
    });
}

#[gpui::test]
fn go_to_in_the_picker_opens_another_spaces_mail(cx: &mut TestAppContext) {
    let (b, cx, _mail, _folders) = with_account(cx);
    let first: SpaceId = b.read_with(cx, |b, _| b.session.active_space().unwrap());
    cx.dispatch_action(crate::actions::NewSpace);
    cx.simulate_keystrokes("escape");
    let (other, other_space) = (b.read_with(cx, |b, _| b.session.active_space().unwrap()), mail_space(&b, cx));
    assert_ne!(other, first);
    mail(&b, cx).seed_account(&testing::account(2, Some(other_space), "dan@work.example"));
    let name = b.read_with(cx, |b, _| b.session.space(other).unwrap().name.clone());
    b.update_in(cx, |b, w, cx| b.activate_space(first, w, cx));
    b.update_in(cx, |b, w, cx| b.show_mail(true, w, cx));

    let menu = scope_menu(&b, cx);
    assert_eq!(&menu[menu.len() - 2..], [("---".to_string(), false), (format!("Go to {name}"), false)]);
    run_scope_item(&b, cx, menu.len() - 1);
    cx.run_until_parked();
    b.read_with(cx, |b, _| {
        assert_eq!(b.session.active_space(), Some(other));
        assert!(b.mail_in_front());
        assert_eq!(b.library.as_ref().map(|l| l.section), Some(crate::library::Section::Mail));
    });
}

/// `cargo test --release -p baa-ui mail_view_frame_time -- --ignored --nocapture`
#[gpui::test]
#[ignore = "timing, run by hand"]
fn mail_view_frame_time(cx: &mut TestAppContext) {
    let (b, cx, mail, folders) = with_account(cx);
    let space = mail_space(&b, cx);
    let second = mail.seed_account(&testing::account(2, Some(space), "dan@work.example"));
    let seed = |i: u64| {
        let inbox = if i.is_multiple_of(2) { folders[0] } else { second[0] };
        let flags = Flags { seen: !i.is_multiple_of(3), ..Flags::default() };
        mail.seed_message(inbox, &i.to_string(), &mail_in(1_763_800_000 - i * 1_583, &format!("p{}@x.example", i % 97), &format!("Subject number {i}")), flags, false);
    };
    (0..20_000).for_each(seed);
    let mut next = 20_000;
    let mut frames = |cx: &mut gpui::VisualTestContext, n: u64, scroll: bool, sync: bool| {
        let start = std::time::Instant::now();
        for f in 0..n {
            if sync && f.is_multiple_of(10) {
                seed(next);
                next += 1;
            }
            b.update(cx, |b, cx| {
                if scroll {
                    b.mail.as_ref().unwrap().list.scroll_to_item((f * 7) as usize, gpui::ScrollStrategy::Top);
                }
                cx.notify();
            });
            cx.run_until_parked();
        }
        start.elapsed() / n as u32
    };
    frames(cx, 5, false, false);
    let still = frames(cx, 60, false, false);
    let scrolling = frames(cx, 120, true, false);
    let syncing = frames(cx, 120, true, true);
    b.update_in(cx, |b, window, cx| b.show_mail(false, window, cx));
    frames(cx, 5, false, false);
    let without = frames(cx, 60, false, false);
    eprintln!("frame: still {still:?}, scrolling {scrolling:?}, scrolling while syncing {syncing:?}, mail closed {without:?}");
}

#[gpui::test]
fn the_inbox_opens_on_primary_and_the_pills_show_each_category(cx: &mut TestAppContext) {
    let (b, cx, mail, folders) = with_account(cx);
    let space = mail_space(&b, cx);
    mail.seed_message(folders[0], "1", &mail_in(1_700_000_000, "ana@x.example", "Dinner"), Flags::default(), false);
    let social = testing::message("n@linkedin.com", "dan@example.com", "Kudos", 1_700_000_100, "List-Unsubscribe: <x>\r\n", "");
    mail.seed_message(folders[0], "2", &social, Flags::default(), false);
    b.update(cx, |_, cx| cx.notify());
    let shown = |b: &B, cx: &mut gpui::VisualTestContext| mail.count(&view_of(b, cx, space));
    assert_eq!(view_of(&b, cx, space).filter, Filter::Category(Category::Primary));
    assert_eq!(shown(&b, cx), 1);
    let click = |cx: &mut gpui::VisualTestContext, at: &'static str| {
        let at = cx.debug_bounds(at).unwrap().center();
        cx.simulate_click(at, gpui::Modifiers::none());
        cx.run_until_parked();
    };
    click(cx, "mail-pill-1");
    assert_eq!(view_of(&b, cx, space).filter, Filter::Category(Category::Social));
    assert_eq!(shown(&b, cx), 1);
    click(cx, "mail-pill-3");
    assert_eq!(shown(&b, cx), 2, "All Mail");

    let thread = mail.rows(&view_of(&b, cx, space), 0..1)[0].thread;
    b.update(cx, |b, cx| b.move_to_category(thread, Category::Promotions, cx));
    click(cx, "mail-pill-2");
    assert_eq!(shown(&b, cx), 1, "the moved conversation");

    b.update(cx, |b, cx| {
        b.settings.mail.categories = false;
        b.sync_mail(cx);
        cx.notify();
    });
    assert_eq!(view_of(&b, cx, space).filter, Filter::All);
    assert!(!drawn(cx, "mail-pill-0"), "no pills with categories off");
}

#[gpui::test]
fn an_empty_list_on_a_first_sync_is_loading_and_after_it_is_empty(cx: &mut TestAppContext) {
    let (b, cx, _, _) = with_account(cx);
    b.update(cx, |b, cx| {
        b.mail.as_mut().unwrap().status.insert(AccountId(1), baa_mail::SyncState::Syncing);
        cx.notify();
    });
    assert!(drawn(cx, "view-loading") && !drawn(cx, "view-empty"));
    b.update(cx, |b, cx| {
        let ui = b.mail.as_mut().unwrap();
        ui.status.insert(AccountId(1), baa_mail::SyncState::Synced);
        ui.synced_at = Some(std::time::Instant::now());
        cx.notify();
    });
    assert!(drawn(cx, "view-empty") && !drawn(cx, "view-loading"));
}

fn right_click(cx: &mut gpui::VisualTestContext, at: &'static str) {
    let p = cx.debug_bounds(at).unwrap().center();
    cx.simulate_mouse_down(p, gpui::MouseButton::Right, gpui::Modifiers::none());
    cx.simulate_mouse_up(p, gpui::MouseButton::Right, gpui::Modifiers::none());
    cx.run_until_parked();
}

fn last_menu(b: &B, cx: &mut gpui::VisualTestContext) -> Vec<(String, bool)> {
    b.read_with(cx, |b, _| {
        b.host
            .menus
            .borrow()
            .last()
            .unwrap()
            .iter()
            .map(|i| match i {
                baa_web::MenuItem::Action { label, enabled, .. } => (label.clone(), *enabled),
                _ => ("---".into(), false),
            })
            .collect()
    })
}

#[gpui::test]
fn right_clicking_an_account_header_offers_mark_all_as_read_and_it_reads_the_inbox(cx: &mut TestAppContext) {
    let (b, cx, mail, folders) = with_account(cx);
    let space = mail_space(&b, cx);
    mail.seed_message(folders[0], "1", &mail_in(1_700_000_000, "a@x.example", "One"), Flags::default(), false);
    b.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert_eq!(inbox_unread(&mail.folders(space), Some(AccountId(1))), 1);
    right_click(cx, "nav-account-1");
    let menu = last_menu(&b, cx);
    assert_eq!(menu[1], ("Mark All as Read".to_string(), true));
    assert!(menu.iter().any(|(l, _)| l == "Account Settings…"));
    b.read_with(cx, |b, _| b.host.menu_pick.set(Some(1)));
    right_click(cx, "nav-account-1");
    assert_eq!(inbox_unread(&mail.folders(space), Some(AccountId(1))), 0);
}

#[gpui::test]
fn a_folder_row_without_unread_mail_has_mark_all_as_read_disabled(cx: &mut TestAppContext) {
    let (b, cx, _, folders) = with_account(cx);
    right_click(cx, format!("nav-folder-{}", folders[2].0).leak());
    let menu = last_menu(&b, cx);
    assert_eq!(menu[0].0, "Open");
    assert_eq!(menu[1], ("Mark All as Read".to_string(), false));
}

#[gpui::test]
fn an_account_that_needs_signing_in_again_shows_sign_in_on_its_header(cx: &mut TestAppContext) {
    let (b, cx, mail, _) = with_account(cx);
    assert!(!drawn(cx, "nav-sign-in-1"));
    mail.seed_status(AccountId(1), baa_mail::SyncState::SignInAgain);
    b.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert!(drawn(cx, "nav-sign-in-1"));

    settle(cx);
    click_on(cx, "nav-sign-in-1");
    let settings = b.read_with(cx, |b, _| b.settings_window).expect("Settings opened");
    let again = settings.update(cx, |v, _, _| v.mail_setup.again.as_ref().map(|(a, _)| a.id)).unwrap();
    assert_eq!(again, Some(AccountId(1)), "straight into the account's sign-in");
}

fn three(cx: &mut TestAppContext) -> (B, &mut gpui::VisualTestContext, std::sync::Arc<baa_mail::Mail>, Vec<baa_mail::FolderId>, Vec<baa_mail::ThreadId>) {
    let (b, cx, mail, folders) = with_account(cx);
    for (uid, subject) in ["One", "Two", "Three"].iter().enumerate() {
        mail.seed_message(folders[0], &uid.to_string(), &mail_in(1_700_000_000 + uid as u64, "ola@x.example", subject), Flags::default(), false);
    }
    cx.run_until_parked();
    let space = mail_space(&b, cx);
    let threads = mail.rows(&view_of(&b, cx, space), 0..3).iter().map(|r| r.thread).collect();
    (b, cx, mail, folders, threads)
}

fn subjects(b: &B, cx: &mut gpui::VisualTestContext, mail: &baa_mail::Mail) -> Vec<String> {
    let space = mail_space(b, cx);
    mail.rows(&view_of(b, cx, space), 0..10).into_iter().map(|r| r.subject).collect()
}

fn selected(b: &B, cx: &mut gpui::VisualTestContext) -> Option<baa_mail::ThreadId> {
    b.read_with(cx, |b, _| b.mail.as_ref().unwrap().state.selected)
}

#[gpui::test]
fn a_deleted_conversation_leaves_the_list_at_once_and_reaches_mail_once_its_undo_has_gone(cx: &mut TestAppContext) {
    let (b, cx, mail, _, t) = three(cx);
    b.update_in(cx, |b, w, cx| b.act_on_thread(t[0], Action::Delete, w, cx));
    assert_eq!(subjects(&b, cx, &mail), ["Two", "One"]);
    b.read_with(cx, |b, _| assert_eq!(b.toast.as_deref(), Some("Moved to Trash")));
    assert!(!mail.conversation(t[0]).is_empty(), "not yet");
    cx.executor().advance_clock(crate::tools::UNDO_FOR);
    cx.run_until_parked();
    assert!(mail.conversation(t[0]).is_empty(), "on its way to the Trash");
    assert_eq!(subjects(&b, cx, &mail), ["Two", "One"]);
}

#[gpui::test]
fn undo_puts_an_archived_conversation_back_selected_and_nothing_reaches_mail(cx: &mut TestAppContext) {
    let (b, cx, mail, folders, t) = three(cx);
    b.update_in(cx, |b, w, cx| b.select_thread(t[1], w, cx));
    b.update_in(cx, |b, w, cx| b.act_on_thread(t[1], Action::Archive, w, cx));
    assert_eq!(subjects(&b, cx, &mail), ["Three", "One"]);
    assert_eq!(selected(&b, cx), Some(t[2]), "the next one takes its place");
    b.update_in(cx, |b, w, cx| b.run_toast_action(w, cx));
    assert_eq!(subjects(&b, cx, &mail), ["Three", "Two", "One"]);
    assert_eq!(selected(&b, cx), Some(t[1]));
    cx.executor().advance_clock(crate::tools::UNDO_FOR);
    cx.run_until_parked();
    let space = mail_space(&b, cx);
    let archive = View { folder: Some(folders[3]), ..view_of(&b, cx, space) };
    assert_eq!((mail.count(&archive), subjects(&b, cx, &mail).len()), (0, 3));
}

#[gpui::test]
fn a_conversation_deleted_again_after_undo_waits_for_its_own_undo(cx: &mut TestAppContext) {
    let (b, cx, mail, _, t) = three(cx);
    b.update_in(cx, |b, w, cx| b.act_on_thread(t[0], Action::Delete, w, cx));
    b.update_in(cx, |b, w, cx| b.run_toast_action(w, cx));
    cx.executor().advance_clock(crate::tools::UNDO_FOR / 2);
    b.update_in(cx, |b, w, cx| b.act_on_thread(t[0], Action::Delete, w, cx));
    cx.executor().advance_clock(crate::tools::UNDO_FOR / 2);
    cx.run_until_parked();
    assert!(!mail.conversation(t[0]).is_empty(), "the first timer is not the second delete's");
    b.update_in(cx, |b, w, cx| b.run_toast_action(w, cx));
    assert_eq!(subjects(&b, cx, &mail), ["Three", "Two", "One"], "the second Undo still puts it back");
    cx.executor().advance_clock(crate::tools::UNDO_FOR);
    cx.run_until_parked();
    assert!(!mail.conversation(t[0]).is_empty());
}

pub(super) fn leave_for(b: &B, cx: &mut gpui::VisualTestContext, incognito: bool) {
    if incognito {
        b.update_in(cx, |b, w, cx| {
            let id = b.session.add_ephemeral_space("Incognito", baa_web::WebHost::ephemeral_profile(&*b.host));
            b.activate_space(id, w, cx);
        });
    } else {
        cx.dispatch_action(crate::actions::NewSpace);
        cx.simulate_keystrokes("escape");
    }
    cx.run_until_parked();
}

/// Undo pressed after a Space switch: the conversation is back in its list and its delete is
/// cancelled, but nothing shows it, marks it read or makes a page for it.
fn undo_in_another_space(cx: &mut TestAppContext, incognito: bool) {
    let (b, cx, mail, _, t) = three(cx);
    let home = mail_space(&b, cx);
    b.update_in(cx, |b, w, cx| b.select_thread(t[1], w, cx));
    b.update_in(cx, |b, w, cx| b.act_on_thread(t[1], Action::Read(false), w, cx));
    b.update_in(cx, |b, w, cx| b.act_on_thread(t[1], Action::Delete, w, cx));
    leave_for(&b, cx, incognito);
    let documents = b.read_with(cx, |b, _| b.host.documents.borrow().len());
    b.update_in(cx, |b, w, cx| b.run_toast_action(w, cx));
    cx.executor().advance_clock(crate::tools::UNDO_FOR);
    cx.run_until_parked();
    if incognito {
        b.update_in(cx, |b, w, cx| b.show_thread(t[1], w, cx));
    }
    let inbox = View { space: home, folder: None, account: None, filter: Filter::All, search: String::new() };
    assert!(mail.position(&inbox, t[1]).is_some(), "back in its list");
    assert!(mail.conversation(t[1]).iter().all(|m| m.unread), "not marked read");
    b.read_with(cx, |b, _| {
        assert_eq!(b.host.documents.borrow().len(), documents, "no message page");
        let ui = b.mail.as_ref().unwrap();
        assert!(ui.reader.is_none() && ui.state.selected.is_none());
    });
}

#[gpui::test]
fn undo_in_an_incognito_space_shows_nothing_and_writes_nothing(cx: &mut TestAppContext) {
    undo_in_another_space(cx, true);
}

#[gpui::test]
fn undo_in_another_normal_space_does_not_show_the_conversation_there(cx: &mut TestAppContext) {
    undo_in_another_space(cx, false);
}

#[gpui::test]
fn the_arrow_keys_and_j_and_k_walk_the_list_and_stop_at_its_ends(cx: &mut TestAppContext) {
    let (b, cx, _mail, _, t) = three(cx);
    b.update_in(cx, |b, w, cx| w.focus(&b.mail.as_ref().unwrap().focus, cx));
    cx.simulate_keystrokes("down");
    assert_eq!(selected(&b, cx), Some(t[0]), "from nothing, the first");
    cx.simulate_keystrokes("j down down");
    assert_eq!(selected(&b, cx), Some(t[2]), "and no further than the last");
    cx.simulate_keystrokes("k");
    assert_eq!(selected(&b, cx), Some(t[1]));
    b.read_with(cx, |b, _| assert!(b.mail.as_ref().unwrap().reader.as_ref().is_some_and(|r| r.thread == t[1]), "wide: it shows beside the list"));
}

#[gpui::test]
fn e_archives_u_marks_unread_and_backspace_deletes_the_selected_conversation(cx: &mut TestAppContext) {
    let (b, cx, mail, _, t) = three(cx);
    b.update_in(cx, |b, w, cx| b.select_thread(t[0], w, cx));
    b.update_in(cx, |b, w, cx| w.focus(&b.mail.as_ref().unwrap().focus, cx));
    cx.simulate_keystrokes("u");
    assert!(mail.conversation(t[0])[0].unread);
    cx.simulate_keystrokes("e");
    assert_eq!(subjects(&b, cx, &mail), ["Two", "One"]);
    cx.simulate_keystrokes("backspace");
    assert_eq!(subjects(&b, cx, &mail), ["One"]);
}

#[gpui::test]
fn a_row_s_menu_acts_on_its_own_conversation_and_copies_the_sender(cx: &mut TestAppContext) {
    let (b, cx, mail, _, t) = three(cx);
    right_click(cx, "mail-row-1");
    let menu = last_menu(&b, cx);
    let labels: Vec<&str> = menu.iter().map(|(l, _)| l.as_str()).collect();
    assert_eq!(labels[..6], ["Reply", "Reply All", "Forward", "---", "Mark as Read", "Flag"]);
    b.read_with(cx, |b, _| b.host.menu_pick.set(Some(4)));
    right_click(cx, "mail-row-1");
    assert!(mail.conversation(t[1])[0].flagged && !mail.conversation(t[0])[0].flagged);
    b.update_in(cx, |b, w, cx| {
        let Some(MenuEntry::Item { run, .. }) = b.mail_row_menu(t[1]).into_iter().last() else { panic!("copy") };
        run(b, w, cx);
    });
    assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()).as_deref(), Some("ola@x.example"));
}

#[gpui::test]
fn esc_in_the_search_field_clears_it_first_and_then_gives_the_keyboard_back(cx: &mut TestAppContext) {
    let (b, cx, _mail, _, _) = three(cx);
    b.update_in(cx, |b, w, cx| b.focus_mail_field(Field::Search, w, cx));
    cx.simulate_keystrokes("x y z");
    assert!(drawn(cx, "mail-clear-search-0"), "no match offers Clear Search");
    cx.simulate_keystrokes("escape");
    b.update_in(cx, |b, w, _| {
        let ui = b.mail.as_ref().unwrap();
        assert!(ui.search.text.is_empty() && ui.field_focus.is_focused(w), "cleared, still typing");
    });
    cx.simulate_keystrokes("escape");
    b.update_in(cx, |b, w, _| assert!(!b.mail.as_ref().unwrap().field_focus.is_focused(w)));
}

fn row_swipe(b: &B, cx: &mut gpui::VisualTestContext, thread: baa_mail::ThreadId, dx: f32, dy: f32) {
    use gpui::TouchPhase::{Ended, Moved, Started};
    b.update_in(cx, |b, window, cx| {
        for (phase, dx, dy) in [(Started, 0., 0.), (Moved, dx, dy), (Moved, dx, dy), (Ended, 0., 0.)] {
            let event = gpui::ScrollWheelEvent {
                position: gpui::point(gpui::px(300.), gpui::px(200.)),
                delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(dx), gpui::px(dy))),
                modifiers: gpui::Modifiers::none(),
                touch_phase: phase,
            };
            b.on_row_scroll(thread, &event, window, cx);
        }
    });
    cx.run_until_parked();
}

#[gpui::test]
fn a_swipe_left_on_a_row_archives_it_a_swipe_right_marks_it_unread_and_a_short_or_vertical_one_does_nothing(cx: &mut TestAppContext) {
    let (b, cx, mail, _, t) = three(cx);
    row_swipe(&b, cx, t[0], -20., 0.);
    row_swipe(&b, cx, t[0], -5., -60.);
    assert_eq!(subjects(&b, cx, &mail).len(), 3, "too short, and a vertical scroll");
    mail.act(&[mail.conversation(t[1])[0].id], Action::Read(true));
    row_swipe(&b, cx, t[1], 60., 0.);
    assert!(mail.conversation(t[1])[0].unread, "fingers right");
    row_swipe(&b, cx, t[0], -60., 0.);
    assert_eq!(subjects(&b, cx, &mail), ["Two", "One"], "fingers left");
    b.read_with(cx, |b, _| assert_eq!(b.toast.as_deref(), Some("Archived")));
}

#[gpui::test]
fn the_unread_dot_toggles_read(cx: &mut TestAppContext) {
    let (_b, cx, mail, _, t) = three(cx);
    let at = cx.debug_bounds("mail-dot-0").unwrap().center();
    cx.simulate_click(at, gpui::Modifiers::none());
    cx.run_until_parked();
    assert!(!mail.conversation(t[0])[0].unread);
    cx.simulate_click(at, gpui::Modifiers::none());
    cx.run_until_parked();
    assert!(mail.conversation(t[0])[0].unread);
}

fn three_by_hand(cx: &mut TestAppContext) -> (B, &mut gpui::VisualTestContext, std::sync::Arc<baa_mail::Mail>, Vec<baa_mail::ThreadId>) {
    let (b, cx) = with_mail(cx);
    open(&b, cx, "https://a.com/");
    cx.simulate_keystrokes("cmd-shift-m");
    let mail = mail(&b, cx);
    let space = mail_space(&b, cx);
    let folders = mail.seed_account(&testing::account(1, Some(space), "dan@example.com"));
    for (uid, subject) in ["One", "Two", "Three"].iter().enumerate() {
        mail.seed_message(folders[0], &uid.to_string(), &mail_in(1_700_000_000 + uid as u64, "ola@x.example", subject), Flags::default(), true);
    }
    b.update(cx, |_, cx| cx.notify());
    assert!(drawn(cx, "mail-view") && drawn(cx, "mail-row-2"));
    let threads = mail.rows(&view_of(&b, cx, space), 0..3).iter().map(|r| r.thread).collect();
    (b, cx, mail, threads)
}

/// Frames only draw when asked under test: a second of them, so the Fold's slides end.
fn settle(cx: &mut gpui::VisualTestContext) {
    for _ in 0..30 {
        cx.executor().advance_clock(std::time::Duration::from_millis(33));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
}

fn click_on(cx: &mut gpui::VisualTestContext, at: &'static str) {
    let at = cx.debug_bounds(at).unwrap_or_else(|| panic!("{at} drawn")).center();
    cx.simulate_click(at, gpui::Modifiers::none());
    cx.run_until_parked();
}

fn search_text(b: &B, cx: &mut gpui::VisualTestContext) -> String {
    b.read_with(cx, |b, _| b.mail.as_ref().unwrap().search.text.clone())
}

#[gpui::test]
fn a_click_on_the_search_field_lets_it_type_and_the_list_narrows(cx: &mut TestAppContext) {
    let (b, cx, mail, _) = three_by_hand(cx);
    click_on(cx, "mail-field-0");
    assert!(has_keyboard(&b, cx, Field::Search), "the click gives the field the keyboard");
    cx.simulate_input("two");
    assert_eq!(search_text(&b, cx), "two");
    assert_eq!(subjects(&b, cx, &mail), ["Two"]);
    assert!(drawn(cx, "mail-row-0") && !drawn(cx, "mail-row-1"), "the drawn list narrows");
}

#[gpui::test]
fn cmd_f_and_slash_from_the_list_give_the_search_field_the_keyboard(cx: &mut TestAppContext) {
    let (b, cx, mail, t) = three_by_hand(cx);
    click_on(cx, "mail-row-1");
    assert_eq!(selected(&b, cx), Some(t[1]));
    cx.simulate_keystrokes("cmd-f");
    assert!(has_keyboard(&b, cx, Field::Search), "⌘F");
    cx.simulate_input("one");
    assert_eq!(subjects(&b, cx, &mail), ["One"]);
    cx.simulate_keystrokes("escape");
    assert!(search_text(&b, cx).is_empty() && has_keyboard(&b, cx, Field::Search), "Esc clears, the field keeps typing");
    cx.simulate_keystrokes("escape");
    assert!(!has_keyboard(&b, cx, Field::Search), "Esc again gives the keyboard back");
    cx.simulate_keystrokes("/");
    assert!(has_keyboard(&b, cx, Field::Search), "/");
    assert_eq!(search_text(&b, cx), "", "the / that opened the field does not type");
    cx.simulate_input("thr");
    assert_eq!(subjects(&b, cx, &mail), ["Three"]);
    cx.simulate_keystrokes("down");
    assert!(!has_keyboard(&b, cx, Field::Search), "↓ moves to the list");
    assert_eq!(search_text(&b, cx), "thr", "and the search stays");
    cx.simulate_keystrokes("/");
    cx.simulate_keystrokes("enter");
    assert!(!has_keyboard(&b, cx, Field::Search), "↩ moves to the list");
}

#[gpui::test]
fn list_keys_type_in_the_search_field_and_never_act_on_a_conversation(cx: &mut TestAppContext) {
    let (b, cx, mail, t) = three_by_hand(cx);
    click_on(cx, "mail-row-0");
    click_on(cx, "mail-field-0");
    cx.simulate_input("jkeu/");
    assert_eq!(search_text(&b, cx), "jkeu/");
    assert_eq!(selected(&b, cx), Some(t[0]), "j and k walk nothing");
    assert!(mail.conversation(t[0]).iter().all(|m| !m.unread), "u marks nothing unread");
    cx.simulate_keystrokes("escape escape");
    assert_eq!(subjects(&b, cx, &mail), ["Three", "Two", "One"], "e archives nothing");
}

#[gpui::test]
fn the_clear_button_empties_the_search_and_the_field_keeps_typing(cx: &mut TestAppContext) {
    let (b, cx, mail, _) = three_by_hand(cx);
    click_on(cx, "mail-field-0");
    cx.simulate_input("two");
    click_on(cx, "field-clear");
    assert_eq!(search_text(&b, cx), "");
    assert!(has_keyboard(&b, cx, Field::Search));
    cx.simulate_input("one");
    assert_eq!(subjects(&b, cx, &mail), ["One"]);
}

fn click_search_and_type(b: &B, cx: &mut gpui::VisualTestContext, mail: &baa_mail::Mail, what: &str) {
    click_on(cx, "mail-field-0");
    assert!(has_keyboard(b, cx, Field::Search), "{what}: the click gives the search field the keyboard");
    cx.simulate_input("two");
    assert_eq!(search_text(b, cx), "two", "{what}");
    assert_eq!(subjects(b, cx, mail), ["Two"], "{what}");
    cx.simulate_keystrokes("escape escape");
}

#[gpui::test]
fn a_click_on_the_search_field_takes_the_keyboard_from_the_message_the_quick_reply_and_a_draft(cx: &mut TestAppContext) {
    let (b, cx, mail, t) = three_by_hand(cx);
    click_on(cx, "mail-row-0");
    b.update_in(cx, |b, w, cx| {
        let page = b.mail.as_ref().unwrap().reader.as_ref().unwrap().page.clone().expect("the message page");
        w.focus(&baa_web::PageHandle::focus_handle(page.read(cx), cx), cx);
    });
    click_search_and_type(&b, cx, &mail, "from the message page");
    assert_eq!(selected(&b, cx), Some(t[0]));
    click_on(cx, "mail-field-5");
    assert!(has_keyboard(&b, cx, Field::Reply));
    cx.simulate_input("hi");
    click_search_and_type(&b, cx, &mail, "from the quick reply");
    b.read_with(cx, |b, _| assert_eq!(b.mail.as_ref().unwrap().reader.as_ref().unwrap().reply.text, "hi", "the reply keeps its text"));
    cx.simulate_keystrokes("cmd-n");
    cx.run_until_parked();
    assert!(has_keyboard(&b, cx, Field::To), "a new message types its To");
    click_search_and_type(&b, cx, &mail, "from a draft's To");
}

fn has_keyboard(b: &B, cx: &mut gpui::VisualTestContext, field: Field) -> bool {
    b.update_in(cx, |b, w, _| {
        let ui = b.mail.as_ref().unwrap();
        ui.field == field && ui.field_focus.is_focused(w)
    })
}

#[gpui::test]
fn a_click_on_the_quick_reply_or_a_draft_s_field_types_there(cx: &mut TestAppContext) {
    let (b, cx, _mail, _) = three_by_hand(cx);
    click_on(cx, "mail-row-0");
    click_on(cx, "mail-field-5");
    assert!(has_keyboard(&b, cx, Field::Reply), "the quick reply");
    cx.simulate_input("hi");
    b.read_with(cx, |b, _| assert_eq!(b.mail.as_ref().unwrap().reader.as_ref().unwrap().reply.text, "hi"));
    cx.simulate_keystrokes("cmd-n");
    for (field, at) in [(Field::Subject, "mail-field-4"), (Field::To, "mail-field-1")] {
        click_on(cx, at);
        assert!(has_keyboard(&b, cx, field), "{field:?}");
    }
    click_on(cx, "mail-field-4");
    cx.simulate_input("Plans");
    b.read_with(cx, |b, _| assert_eq!(b.mail.as_ref().unwrap().front_draft().unwrap().subject.text, "Plans"));
    let label = cx.debug_bounds("mail-recipient-row-1").expect("the To row").origin + gpui::point(gpui::px(24.), gpui::px(12.));
    cx.simulate_click(label, gpui::Modifiers::none());
    cx.run_until_parked();
    assert!(has_keyboard(&b, cx, Field::To), "a click on the To row beside its field");
}

#[gpui::test]
fn the_search_field_still_types_after_a_space_switch_and_after_the_fold_closed_and_opened(cx: &mut TestAppContext) {
    let (b, cx, mail, _) = three_by_hand(cx);
    let home: SpaceId = b.read_with(cx, |b, _| b.session.active_space().unwrap());
    leave_for(&b, cx, false);
    b.update_in(cx, |b, w, cx| b.activate_space(home, w, cx));
    cx.run_until_parked();
    settle(cx);
    assert!(drawn(cx, "mail-nav"), "back on mail");
    click_search_and_type(&b, cx, &mail, "after a Space switch");
    cx.simulate_keystrokes("cmd-shift-m");
    assert!(!drawn(cx, "mail-nav"));
    cx.simulate_keystrokes("cmd-shift-m");
    settle(cx);
    click_search_and_type(&b, cx, &mail, "after the Fold closed and opened");
}
