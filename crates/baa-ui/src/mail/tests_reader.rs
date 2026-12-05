//! The reading pane and the command row (WP-I), on MockHost and an in-memory Mail.

use baa_mail::{testing::message, AccountId, Action, BodyState, DraftId, Filter, Flags, FolderId, Mail, MessageId, SyncState, ThreadId, View};
use baa_web::{DocumentKind, PageEvent, WebHost};
use gpui::{Entity, VisualTestContext};

use super::Field;
use crate::{mock::MockPage, tests_mail::*};

const HTML: &str = "Content-Type: text/html; charset=utf-8\r\n";

fn deliver(mail: &Mail, inbox: FolderId, uid: &str, from: &str, body: &str, with_body: bool) -> MessageId {
    let raw = message(from, "dan@example.com", "Plans", crate::mail::now_secs(), HTML, body);
    mail.seed_message(inbox, uid, &raw, Flags::default(), with_body)
}

fn thread_of(mail: &Mail, b: &B, cx: &mut VisualTestContext) -> ThreadId {
    let view = b.read_with(cx, |b, _| b.mail.as_ref().unwrap().view().unwrap());
    mail.rows(&view, 0..1)[0].thread
}

fn select(b: &B, cx: &mut VisualTestContext, thread: ThreadId) {
    b.update_in(cx, |b, window, cx| b.select_thread(thread, window, cx));
    cx.run_until_parked();
}

fn page(b: &B, cx: &mut VisualTestContext) -> Option<Entity<MockPage>> {
    b.read_with(cx, |b, _| b.mail.as_ref().unwrap().reader.as_ref().and_then(|r| r.page.clone()))
}

fn documents(b: &B, cx: &mut VisualTestContext) -> Vec<DocumentKind> {
    b.read_with(cx, |b, _| b.host.documents.borrow().iter().map(|(_, k)| *k).collect())
}

#[gpui::test]
fn selecting_a_row_puts_its_body_in_a_message_document_and_reads_it(cx: &mut gpui::TestAppContext) {
    let (b, cx, mail, folders) = with_account(cx);
    deliver(&mail, folders[0], "1", "Ola <ola@example.com>", "<p>See you at nine</p>", true);
    let thread = thread_of(&mail, &b, cx);
    let view = b.read_with(cx, |b, _| b.mail.as_ref().unwrap().view().unwrap());
    assert_eq!(mail.count(&View { filter: Filter::Unread, ..view.clone() }), 1);

    select(&b, cx, thread);
    assert_eq!(documents(&b, cx), [DocumentKind::Message { remote_images: false }]);
    let set = page(&b, cx).unwrap().read_with(cx, |p, _| p.set_documents.borrow().clone());
    assert_eq!(set.len(), 1);
    assert!(set[0].contains("See you at nine"));
    assert!(drawn(cx, "mail-sender-address"), "the real address is always on screen");
    assert_eq!(mail.count(&View { filter: Filter::Unread, ..view }), 0, "opening it read it");
    assert_eq!(b.read_with(cx, |b, _| b.mail.as_ref().unwrap().state.selected), Some(thread));
    let space = mail_space(&b, cx);
    assert_eq!(mail.view_state(space).selected, Some(thread), "kept for the next launch");
}

#[gpui::test]
fn remote_images_stay_off_until_the_banner_makes_a_new_document(cx: &mut gpui::TestAppContext) {
    let (b, cx, mail, folders) = with_account(cx);
    deliver(&mail, folders[0], "1", "news@shop.example", "<p>Sale</p><img src=\"https://shop.example/pixel.gif\">", true);
    let thread = thread_of(&mail, &b, cx);
    select(&b, cx, thread);
    let first = page(&b, cx).unwrap();
    assert!(drawn(cx, "mail-images-banner"));

    b.update_in(cx, |b, window, cx| b.load_images(false, window, cx));
    cx.run_until_parked();
    assert_eq!(documents(&b, cx), [DocumentKind::Message { remote_images: false }, DocumentKind::Message { remote_images: true }]);
    assert_ne!(page(&b, cx).unwrap(), first, "a live document's policy is never changed");
    assert!(!drawn(cx, "mail-images-banner"));
    assert!(!mail.trusts_images("news@shop.example"), "this message only");

    b.update_in(cx, |b, window, cx| b.load_images(true, window, cx));
    assert!(mail.trusts_images("news@shop.example"));
    deliver(&mail, folders[0], "2", "news@shop.example", "<p>More</p><img src=\"https://shop.example/b.gif\">", true);
    cx.run_until_parked();
    let thread = thread_of(&mail, &b, cx);
    select(&b, cx, thread);
    assert_eq!(documents(&b, cx).last(), Some(&DocumentKind::Message { remote_images: true }), "always for this sender");
}

#[gpui::test]
fn with_remote_images_set_to_never_there_is_no_banner(cx: &mut gpui::TestAppContext) {
    let (b, cx, mail, folders) = with_account(cx);
    b.update(cx, |b, _| b.settings.mail.remote_images = baa_model::RemoteImages::Never);
    mail.trust_images("news@shop.example");
    deliver(&mail, folders[0], "1", "news@shop.example", "<img src=\"https://shop.example/pixel.gif\">", true);
    let thread = thread_of(&mail, &b, cx);
    select(&b, cx, thread);
    assert!(!drawn(cx, "mail-images-banner"));
    assert_eq!(documents(&b, cx), [DocumentKind::Message { remote_images: false }], "Never wins over a trusted sender");
}

#[gpui::test]
fn with_remote_images_set_to_always_every_message_loads_them_without_a_banner(cx: &mut gpui::TestAppContext) {
    let (b, cx, mail, folders) = with_account(cx);
    b.update(cx, |b, _| b.settings.mail.remote_images = baa_model::RemoteImages::Always);
    deliver(&mail, folders[0], "1", "news@shop.example", "<img src=\"https://shop.example/pixel.gif\">", true);
    let thread = thread_of(&mail, &b, cx);
    select(&b, cx, thread);
    assert!(!drawn(cx, "mail-images-banner"));
    assert_eq!(documents(&b, cx), [DocumentKind::Message { remote_images: true }]);
    assert!(!mail.trusts_images("news@shop.example"), "the setting remembers no sender");
}

#[gpui::test]
fn a_link_in_a_message_is_adopted_and_never_loaded(cx: &mut gpui::TestAppContext) {
    let (b, cx, mail, folders) = with_account(cx);
    deliver(&mail, folders[0], "1", "ola@example.com", "<a href=\"https://evil.example/x\">x</a>", true);
    let thread = thread_of(&mail, &b, cx);
    select(&b, cx, thread);
    let doc = page(&b, cx).unwrap();
    cx.run_until_parked();
    let page_at = cx.debug_bounds("mail-page");
    assert!(page_at.is_some());
    doc.update(cx, |_, cx| cx.emit(PageEvent::TargetUrl("https://evil.example/x".into())));
    assert!(drawn(cx, "hover-url"), "where the link goes, in the pill tabs use");
    assert_eq!(cx.debug_bounds("mail-page"), page_at, "over the page: nothing under the pointer moves");

    doc.update(cx, |_, cx| cx.emit(PageEvent::OpenRequested { url: "https://evil.example/x".into(), from_user_gesture: true, background: false }));
    cx.run_until_parked();
    b.read_with(cx, |b, cx| {
        assert_eq!(*b.host.supplied.borrow(), ["https://evil.example/x"], "Chrome's own tab is adopted");
        assert!(!b.mail_in_front(), "the tab shows, so mail leaves");
        for (page, _) in b.pages.values() {
            assert!(page.read(cx).loads.borrow().is_empty(), "no load_url with a URL from mail");
        }
    });

    doc.update(cx, |_, cx| cx.emit(PageEvent::OpenRequested { url: "https://evil.example/y".into(), from_user_gesture: true, background: true }));
    cx.run_until_parked();
    b.read_with(cx, |b, _| {
        let space = b.session.active_space().unwrap();
        assert!(b.session.space_tabs(space).any(|t| t.url == "https://evil.example/y"), "a tab for later");
        assert_eq!(b.host.supplied.borrow().len(), 1, "made, and adopted, only once it is shown");
    });
}

/// An account whose server is always on its way: its sync state is only what a test seeds.
fn with_slow_server(cx: &mut gpui::TestAppContext) -> (B, &mut VisualTestContext, std::sync::Arc<Mail>, Vec<FolderId>) {
    let never: baa_mail::Connect = Box::new(|_, _| loop {
        std::thread::park();
    });
    account_in(window_on(cx, store_with_mail(true), never))
}

fn without_body(mail: &Mail, inbox: FolderId) -> (MessageId, Vec<u8>) {
    let raw = message("ola@example.com", "dan@example.com", "Plans", crate::mail::now_secs(), HTML, "<p>Late</p>");
    (mail.seed_message(inbox, "1", &raw, Flags::default(), false), raw)
}

const STATES: [&str; 5] = ["mail-loading", "mail-offline", "mail-load-failed", "mail-no-text", "mail-retry"];

/// Which of the reader's states are on screen.
fn states(cx: &mut VisualTestContext) -> Vec<&'static str> {
    STATES.into_iter().filter(|s| drawn(cx, s)).collect()
}

#[gpui::test]
fn a_body_not_here_yet_shows_loading_and_fills_in_when_it_arrives(cx: &mut gpui::TestAppContext) {
    let (b, cx, mail, folders) = with_slow_server(cx);
    let (id, raw) = without_body(&mail, folders[0]);
    let thread = thread_of(&mail, &b, cx);
    select(&b, cx, thread);
    assert_eq!(states(cx), ["mail-loading"]);
    assert!(page(&b, cx).is_none());

    mail.seed_body(id, &raw);
    cx.run_until_parked();
    assert!(states(cx).is_empty());
    let set = page(&b, cx).expect("made when the body came").read_with(cx, |p, _| p.set_documents.borrow().clone());
    assert!(set[0].contains("Late"));
}

#[gpui::test]
fn offline_says_so_and_the_body_fills_in_once_the_account_is_back(cx: &mut gpui::TestAppContext) {
    let (b, cx, mail, folders) = with_slow_server(cx);
    let (id, raw) = without_body(&mail, folders[0]);
    mail.seed_status(AccountId(1), SyncState::Offline);
    let thread = thread_of(&mail, &b, cx);
    select(&b, cx, thread);
    assert_eq!(states(cx), ["mail-offline"]);
    assert!(drawn(cx, "mail-sender-address"), "the header still shows");

    mail.seed_status(AccountId(1), SyncState::Syncing);
    assert_eq!(states(cx), ["mail-loading"], "a change of state is drawn without a new mail event");
    mail.seed_body(id, &raw);
    assert!(states(cx).is_empty());
    assert!(page(&b, cx).is_some());
}

#[gpui::test]
fn a_failed_body_says_why_and_try_again_asks_once_more(cx: &mut gpui::TestAppContext) {
    let (b, cx, mail, folders) = with_slow_server(cx);
    let (id, raw) = without_body(&mail, folders[0]);
    let thread = thread_of(&mail, &b, cx);
    select(&b, cx, thread);
    mail.seed_body_failed(id, "The message is no longer on the server");
    assert_eq!(states(cx), ["mail-load-failed", "mail-retry"]);
    assert_eq!(mail.body(id), BodyState::Failed("The message is no longer on the server".into()), "asking again does not retry");

    let retry = cx.debug_bounds("mail-retry").unwrap().center();
    cx.simulate_click(retry, gpui::Modifiers::none());
    assert_eq!(states(cx), ["mail-loading"]);
    mail.seed_body(id, &raw);
    assert!(states(cx).is_empty());
    assert!(page(&b, cx).is_some());
}

#[gpui::test]
fn a_message_of_attachments_only_says_it_has_no_text_and_lists_them(cx: &mut gpui::TestAppContext) {
    let (b, cx, mail, folders) = with_account(cx);
    let pdf = "Content-Type: multipart/mixed; boundary=m\r\n";
    let body = "--m\r\nContent-Type: application/pdf\r\nContent-Disposition: attachment; filename=\"scan.pdf\"\r\n\r\n%PDF\r\n--m--\r\n";
    let raw = message("scanner@example.com", "dan@example.com", "Scan", crate::mail::now_secs(), pdf, body);
    mail.seed_message(folders[0], "1", &raw, Flags::default(), true);
    let thread = thread_of(&mail, &b, cx);
    select(&b, cx, thread);
    assert_eq!(states(cx), ["mail-no-text"]);
    assert!(page(&b, cx).is_none() && documents(&b, cx).is_empty(), "no document for nothing");
    assert!(drawn(cx, "mail-sender-address") && drawn(cx, "mail-quick-reply"));
    let saves = b.read_with(cx, |b, _| match &b.mail.as_ref().unwrap().reader.as_ref().unwrap().body {
        BodyState::Here(body) => body.attachments.iter().map(|a| a.name.clone()).collect::<Vec<_>>(),
        other => panic!("{other:?}"),
    });
    assert_eq!(saves, ["scan.pdf"]);
}

#[gpui::test]
fn the_commands_reach_mail(cx: &mut gpui::TestAppContext) {
    let (b, cx, mail, folders) = with_account(cx);
    deliver(&mail, folders[0], "1", "ola@example.com", "<p>one</p>", true);
    let thread = thread_of(&mail, &b, cx);
    select(&b, cx, thread);
    let act = |b: &B, cx: &mut VisualTestContext, action| {
        b.update_in(cx, |b, window, cx| b.act_on_thread(b.selected_thread().unwrap(), action, window, cx));
        cx.executor().advance_clock(crate::tools::UNDO_FOR);
        cx.run_until_parked();
    };
    act(&b, cx, Action::Flag(true));
    assert!(mail.conversation(thread)[0].flagged);
    act(&b, cx, Action::Read(false));
    assert!(mail.conversation(thread)[0].unread);
    act(&b, cx, Action::Archive);
    assert!(mail.conversation(thread).is_empty(), "it left the inbox");
    assert!(b.read_with(cx, |b, _| b.mail.as_ref().unwrap().reader.is_none()));

    deliver(&mail, folders[0], "2", "ola@example.com", "<p>two</p>", true);
    cx.run_until_parked();
    let thread = thread_of(&mail, &b, cx);
    select(&b, cx, thread);
    cx.simulate_keystrokes("backspace");
    let view = b.read_with(cx, |b, _| b.mail.as_ref().unwrap().view().unwrap());
    assert_eq!(mail.count(&view), 0, "⌫ outside a field deletes the conversation");

    deliver(&mail, folders[0], "3", "ola@example.com", "<p>three</p>", true);
    cx.run_until_parked();
    let thread = thread_of(&mail, &b, cx);
    select(&b, cx, thread);
    act(&b, cx, Action::Move(folders[3]));
    assert!(mail.conversation(thread).is_empty());
}

#[gpui::test]
fn reply_and_forward_open_a_draft_of_the_shown_message(cx: &mut gpui::TestAppContext) {
    let (b, cx, mail, folders) = with_account(cx);
    deliver(&mail, folders[0], "1", "Ola <ola@example.com>", "<p>one</p>", true);
    let thread = thread_of(&mail, &b, cx);
    select(&b, cx, thread);
    cx.simulate_keystrokes("cmd-r");
    cx.run_until_parked();
    b.read_with(cx, |b, _| {
        let ui = b.mail.as_ref().unwrap();
        assert_eq!(ui.drafts.len(), 1);
        assert!(ui.state.front.is_some(), "the reply is in front");
    });
    b.update_in(cx, |b, window, cx| b.forward_selected(window, cx));
    b.read_with(cx, |b, _| assert_eq!(b.mail.as_ref().unwrap().drafts.len(), 2));
}

fn quick_reply(b: &B, cx: &mut VisualTestContext) -> String {
    b.read_with(cx, |b, _| b.mail.as_ref().unwrap().reader.as_ref().unwrap().reply.text.clone())
}

#[gpui::test]
fn the_quick_reply_types_with_backspace_ignores_enter_and_sends_on_cmd_enter(cx: &mut gpui::TestAppContext) {
    let (b, cx, mail, folders) = with_account(cx);
    let id = deliver(&mail, folders[0], "1", "Ola <ola@example.com>", "<p>one</p>", true);
    let thread = thread_of(&mail, &b, cx);
    select(&b, cx, thread);
    assert!(drawn(cx, "mail-quick-reply"));
    b.update_in(cx, |b, window, cx| b.focus_mail_field(Field::Reply, window, cx));

    cx.simulate_input("Yes <b>x");
    cx.simulate_keystrokes("backspace enter");
    assert_eq!(quick_reply(&b, cx), "Yes <b>");
    let view = b.read_with(cx, |b, _| b.mail.as_ref().unwrap().view().unwrap());
    assert_eq!(mail.count(&view), 1, "⌫ in the field deleted no mail");
    assert!(mail.draft(DraftId(1)).is_none(), "Enter sends nothing");

    cx.simulate_keystrokes("cmd-enter");
    let sent = mail.draft(DraftId(1)).expect("saved, then sent");
    assert_eq!(sent.in_reply_to, Some(id));
    assert_eq!(sent.to.iter().map(|a| a.email.as_str()).collect::<Vec<_>>(), ["ola@example.com"]);
    assert!(sent.text.starts_with("Yes <b>"), "{}", sent.text);
    assert!(sent.html.starts_with("<div>Yes &lt;b&gt;</div>"), "{}", sent.html);
    assert_eq!(quick_reply(&b, cx), "");
    b.read_with(cx, |b, _| assert!(b.mail.as_ref().unwrap().drafts.is_empty(), "no composer"));
}

#[gpui::test]
fn expanding_the_quick_reply_opens_the_composer_with_the_text(cx: &mut gpui::TestAppContext) {
    let (b, cx, mail, folders) = with_account(cx);
    deliver(&mail, folders[0], "1", "Ola <ola@example.com>", "<p>one</p>", true);
    let thread = thread_of(&mail, &b, cx);
    select(&b, cx, thread);
    b.update_in(cx, |b, window, cx| b.focus_mail_field(Field::Reply, window, cx));
    cx.simulate_input("Sounds good");

    cx.simulate_keystrokes("cmd-r");
    cx.run_until_parked();
    b.read_with(cx, |b, cx| {
        let ui = b.mail.as_ref().unwrap();
        let c = ui.front_draft().expect("the reply is in front");
        assert_eq!(c.subject.text, "Re: Plans");
        let set = c.page.as_ref().unwrap().read(cx).set_documents.borrow();
        assert!(set[0].starts_with("<div>Sounds good</div>"), "{}", set[0]);
        assert_eq!(ui.reader.as_ref().unwrap().reply.text, "");
    });
    assert!(drawn(cx, "mail-composer"));
}

#[gpui::test]
fn an_incognito_space_shows_none_of_the_mail_views(cx: &mut gpui::TestAppContext) {
    let (b, cx, mail, folders) = with_account(cx);
    deliver(&mail, folders[0], "1", "ola@example.com", "<p>one</p>", true);
    b.update_in(cx, |b, window, cx| {
        let id = b.session.add_ephemeral_space("Incognito", b.host.ephemeral_profile());
        b.activate_space(id, window, cx);
        b.show_mail(true, window, cx);
        assert!(b.mail.as_ref().unwrap().space.is_none(), "no view state is read for it");
    });
    for view in ["mail-view", "mail-nav", "mail-commands", "mail-tab-list"] {
        assert!(!drawn(cx, view), "{view}");
    }
}

#[gpui::test]
fn with_nothing_selected_the_pane_says_so_in_the_shared_empty_state(cx: &mut gpui::TestAppContext) {
    let (_b, cx, _mail, _folders) = with_account(cx);
    assert!(drawn(cx, "mail-no-selection"));
}

#[gpui::test]
fn a_body_that_failed_because_the_account_must_sign_in_again_offers_settings_not_a_retry(cx: &mut gpui::TestAppContext) {
    let (b, cx, mail, folders) = with_slow_server(cx);
    let (id, _) = without_body(&mail, folders[0]);
    mail.seed_status(AccountId(1), SyncState::SignInAgain);
    let thread = thread_of(&mail, &b, cx);
    select(&b, cx, thread);
    assert!(drawn(cx, "mail-load-failed") && drawn(cx, "mail-sign-in"), "a body still to come says so too");
    mail.seed_body_failed(id, "Sign in to this account again");
    assert!(drawn(cx, "mail-load-failed") && drawn(cx, "mail-sign-in") && !drawn(cx, "mail-retry"));

    let at = cx.debug_bounds("mail-sign-in").unwrap().center();
    cx.simulate_click(at, gpui::Modifiers::none());
    assert!(b.read_with(cx, |b, _| b.settings_window.is_some()), "Settings › Mail opened");
}

fn right_click(cx: &mut VisualTestContext, selector: &'static str) {
    let at = cx.debug_bounds(selector).unwrap().center();
    cx.simulate_mouse_down(at, gpui::MouseButton::Right, gpui::Modifiers::none());
    cx.simulate_mouse_up(at, gpui::MouseButton::Right, gpui::Modifiers::none());
    cx.run_until_parked();
}

fn last_menu(b: &B, cx: &mut VisualTestContext) -> Vec<String> {
    b.read_with(cx, |b, _| {
        b.host
            .menus
            .borrow()
            .last()
            .expect("a menu")
            .iter()
            .filter_map(|i| match i {
                baa_web::MenuItem::Action { label, .. } => Some(label.clone()),
                _ => None,
            })
            .collect()
    })
}

#[gpui::test]
fn the_senders_menu_copies_the_address_and_starts_a_message_to_it(cx: &mut gpui::TestAppContext) {
    let (b, cx, mail, folders) = with_account(cx);
    deliver(&mail, folders[0], "1", "Ola <ola@example.com>", "<p>one</p>", true);
    let thread = thread_of(&mail, &b, cx);
    select(&b, cx, thread);

    b.read_with(cx, |b, _| b.host.menu_pick.set(Some(0)));
    right_click(cx, "mail-sender-address");
    assert_eq!(last_menu(&b, cx), ["Copy Address", "Copy Name and Address", "New Message to ola@example.com"]);
    assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()).as_deref(), Some("ola@example.com"));

    b.read_with(cx, |b, _| b.host.menu_pick.set(Some(2)));
    right_click(cx, "mail-sender-address");
    let front = b.read_with(cx, |b, _| b.mail.as_ref().unwrap().state.front).expect("a new message in front");
    let draft = mail.draft(front).unwrap();
    assert_eq!(draft.to.iter().map(|a| a.email.as_str()).collect::<Vec<_>>(), ["ola@example.com"]);
    assert!(draft.in_reply_to.is_none() && draft.subject.is_empty());
}

#[gpui::test]
fn a_name_and_address_copied_from_the_reader_pastes_into_to_as_one_recipient(cx: &mut gpui::TestAppContext) {
    let (b, cx, mail, folders) = with_account(cx);
    deliver(&mail, folders[0], "1", "\"Doe, John\" <john@example.com>", "<p>one</p>", true);
    let thread = thread_of(&mail, &b, cx);
    select(&b, cx, thread);
    b.read_with(cx, |b, _| b.host.menu_pick.set(Some(1)));
    right_click(cx, "mail-sender-address");
    assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()).as_deref(), Some("\"Doe, John\" <john@example.com>"));

    b.update_in(cx, |b, window, cx| b.new_message(window, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-v");
    b.read_with(cx, |b, _| {
        let c = b.mail.as_ref().unwrap().front_draft().unwrap();
        let to: Vec<_> = c.chips(Field::To).iter().map(|a| (a.name.as_str(), a.email.as_str())).collect();
        assert_eq!(to, [("Doe, John", "john@example.com")]);
        assert_eq!(c.to.text, "");
    });
}

const FILES: &str ="Content-Type: multipart/mixed; boundary=m\r\n";
const PARTS: &str = "--m\r\nContent-Type: text/plain\r\n\r\nSee attached\r\n\
    --m\r\nContent-Type: application/pdf\r\nContent-Disposition: attachment; filename=\"plan.pdf\"\r\n\r\n%PDF\r\n\
    --m\r\nContent-Type: image/png\r\nContent-Disposition: attachment; filename=\"map.png\"\r\n\r\nPNG\r\n\
    --m\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=\"setup.exe\"\r\n\r\nMZ\r\n--m--\r\n";

/// A message with plan.pdf (part 0), map.png (1) and setup.exe (2), selected, with downloads
/// going to a folder of the test's own.
fn with_files<'a>(cx: &'a mut gpui::TestAppContext, name: &str) -> (B, &'a mut VisualTestContext, std::path::PathBuf) {
    let (b, cx, mail, folders) = with_account(cx);
    let raw = message("ola@example.com", "dan@example.com", "Files", crate::mail::now_secs(), FILES, PARTS);
    mail.seed_message(folders[0], "1", &raw, Flags::default(), true);
    let dir = std::env::temp_dir().join(format!("baa-reader-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    b.update(cx, |b, _| b.settings.web.download_dir = Some(dir.clone()));
    let thread = thread_of(&mail, &b, cx);
    select(&b, cx, thread);
    (b, cx, dir)
}

fn files(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

#[gpui::test]
fn a_dangerous_attachment_saves_only_on_a_second_press_after_a_pause_and_the_arming_lapses(cx: &mut gpui::TestAppContext) {
    let (b, cx, dir) = with_files(cx, "armed");
    let press = |b: &B, cx: &mut VisualTestContext| {
        b.update_in(cx, |b, window, cx| b.save_attachment(2, window, cx));
        cx.run_until_parked();
    };
    press(&b, cx);
    assert!(files(&dir).is_empty(), "the first press only arms it");
    press(&b, cx);
    assert!(files(&dir).is_empty(), "a double-click is not a second decision");

    cx.executor().advance_clock(super::reader::attachments::ARMED_FOR + std::time::Duration::from_millis(100));
    cx.run_until_parked();
    assert!(b.read_with(cx, |b, _| b.mail.as_ref().unwrap().reader.as_ref().unwrap().save_anyway.is_none()), "unanswered, it goes back to Save");
    press(&b, cx);
    assert!(files(&dir).is_empty(), "armed again, not saved");

    cx.executor().advance_clock(crate::prompts::ACTIVATION_DELAY + std::time::Duration::from_millis(50));
    press(&b, cx);
    assert_eq!(files(&dir), ["setup.exe"]);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[gpui::test]
fn save_all_saves_the_safe_attachments_and_each_card_then_offers_show_in_finder(cx: &mut gpui::TestAppContext) {
    let (b, cx, dir) = with_files(cx, "all");
    assert!(drawn(cx, "mail-attachment-save-0") && !drawn(cx, "mail-attachment-reveal-0"));
    let at = cx.debug_bounds("mail-save-all-0").unwrap().center();
    cx.simulate_click(at, gpui::Modifiers::none());
    assert_eq!(files(&dir), ["map.png", "plan.pdf"], "never the dangerous one");
    assert!(drawn(cx, "mail-attachment-reveal-0") && drawn(cx, "mail-attachment-reveal-1"));
    assert!(drawn(cx, "mail-attachment-save-2"));
    b.read_with(cx, |b, _| assert_eq!(b.saved_downloads.len(), 2, "both in the Library"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[gpui::test]
fn save_as_asks_where_and_is_not_offered_for_a_dangerous_attachment(cx: &mut gpui::TestAppContext) {
    let (b, cx, dir) = with_files(cx, "as");
    right_click(cx, "mail-attachment-0");
    assert_eq!(last_menu(&b, cx), ["Save", "Save As…", "Copy Name"]);
    right_click(cx, "mail-attachment-2");
    assert_eq!(last_menu(&b, cx), ["Save", "Copy Name"], "a dangerous file saves only through its two presses");

    b.update(cx, |b, cx| b.save_attachment_as(0, cx));
    cx.run_until_parked();
    assert!(cx.did_prompt_for_new_path());
    let picked = dir.join("Q3 plan.pdf");
    cx.simulate_new_path_selection(move |_| Some(picked.clone()));
    cx.run_until_parked();
    assert_eq!(files(&dir), ["Q3 plan.pdf"]);
    right_click(cx, "mail-attachment-0");
    assert_eq!(last_menu(&b, cx), ["Show in Finder", "Copy Name"]);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[gpui::test]
fn the_quick_reply_keeps_its_lines_and_sends_them_as_line_breaks(cx: &mut gpui::TestAppContext) {
    let (b, cx, mail, folders) = with_account(cx);
    deliver(&mail, folders[0], "1", "Ola <ola@example.com>", "<p>one</p>", true);
    let thread = thread_of(&mail, &b, cx);
    select(&b, cx, thread);
    b.update_in(cx, |b, window, cx| b.focus_mail_field(Field::Reply, window, cx));
    cx.simulate_input("Yes");
    cx.simulate_keystrokes("shift-enter");
    cx.simulate_input("at nine");
    assert_eq!(quick_reply(&b, cx), "Yes\nat nine");
    cx.simulate_keystrokes("escape");
    assert_eq!(quick_reply(&b, cx), "Yes\nat nine", "Esc gives the keyboard back and keeps the text");
    assert!(!b.update_in(cx, |b, window, _| b.quick_reply_has_keyboard(window)));

    b.update_in(cx, |b, window, cx| b.focus_mail_field(Field::Reply, window, cx));
    cx.simulate_keystrokes("cmd-enter");
    let sent = mail.draft(DraftId(1)).expect("sent");
    assert!(sent.html.starts_with("<div>Yes<br>at nine</div>"), "{}", sent.html);
}

#[gpui::test]
fn send_is_disabled_until_the_quick_reply_has_text(cx: &mut gpui::TestAppContext) {
    let (b, cx, mail, folders) = with_account(cx);
    deliver(&mail, folders[0], "1", "ola@example.com", "<p>one</p>", true);
    let thread = thread_of(&mail, &b, cx);
    select(&b, cx, thread);
    let at = cx.debug_bounds("mail-quick-send").unwrap().center();
    cx.simulate_click(at, gpui::Modifiers::none());
    assert!(mail.draft(DraftId(1)).is_none());
    let _ = b;
}

fn in_thread(id: &str, parent: Option<&str>, from: &str, minute: u32) -> Vec<u8> {
    let refs = parent.map(|p| format!("In-Reply-To: <{p}>\r\nReferences: <{p}>\r\n")).unwrap_or_default();
    format!("From: {from}\r\nTo: dan@example.com\r\nSubject: Plans\r\nDate: Sun, 22 Nov 2026 10:{minute:02}:00 +0000\r\nMessage-ID: <{id}>\r\n{refs}{HTML}\r\n<p>{id}</p>").into_bytes()
}

#[gpui::test]
fn the_conversation_list_shows_every_message_marks_the_shown_one_and_opens_a_picked_one(cx: &mut gpui::TestAppContext) {
    let (b, cx, mail, folders) = with_account(cx);
    let first = mail.seed_message(folders[0], "1", &in_thread("a@x", None, "ola@example.com", 0), Flags::default(), true);
    let second = mail.seed_message(folders[0], "2", &in_thread("b@x", Some("a@x"), "kim@example.com", 5), Flags::default(), true);
    let thread = thread_of(&mail, &b, cx);
    select(&b, cx, thread);
    assert_eq!(mail.conversation(thread).len(), 2, "one conversation");
    let shown = |b: &B, cx: &mut VisualTestContext| b.read_with(cx, |b, _| b.mail.as_ref().unwrap().reader.as_ref().unwrap().shown);
    assert_eq!(shown(&b, cx), second);
    let first_row: &'static str = Box::leak(format!("mail-earlier-{}", first.0).into_boxed_str());
    let shown_row: &'static str = Box::leak(format!("mail-earlier-{}", second.0).into_boxed_str());
    assert!(!drawn(cx, first_row));

    let at = cx.debug_bounds("mail-earlier-toggle").unwrap().center();
    cx.simulate_click(at, gpui::Modifiers::none());
    for _ in 0..30 {
        cx.executor().advance_clock(std::time::Duration::from_millis(33));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
    assert!(drawn(cx, first_row));
    assert!(drawn(cx, shown_row), "the shown message is in the list too");

    let at = cx.debug_bounds(first_row).unwrap().center();
    cx.simulate_click(at, gpui::Modifiers::none());
    assert_eq!(shown(&b, cx), first);
    assert!(page(&b, cx).unwrap().read_with(cx, |p, _| p.set_documents.borrow()[0].contains("a@x")));
}

#[gpui::test]
fn a_cut_recipients_line_opens_to_every_address_each_with_its_menu(cx: &mut gpui::TestAppContext) {
    let (b, cx, mail, folders) = with_account(cx);
    let raw = message("ola@example.com", "dan@example.com, kim@example.com", "Plans", crate::mail::now_secs(), &format!("Cc: lee@example.com\r\n{HTML}"), "<p>x</p>");
    mail.seed_message(folders[0], "1", &raw, Flags::default(), true);
    let thread = thread_of(&mail, &b, cx);
    select(&b, cx, thread);
    assert!(!drawn(cx, "mail-recipient-2"));
    let at = cx.debug_bounds("mail-recipients").unwrap().center();
    cx.simulate_click(at, gpui::Modifiers::none());
    assert!(drawn(cx, "mail-recipient-2"));
    right_click(cx, "mail-recipient-2");
    let menu = last_menu(&b, cx);
    assert_eq!(menu[0], "Copy Address");
    assert_eq!(menu.last().map(String::as_str), Some("New Message to lee@example.com"));
}

#[test]
fn an_attachments_shown_name_keeps_its_real_extension_apart() {
    use super::reader::attachments::shown_name;
    assert_eq!(shown_name("invoice.pdf.exe"), ("invoice.pdf".into(), ".exe".into()));
    assert_eq!(shown_name("invoice\u{202E}fdp.exe"), ("invoicefdp".into(), ".exe".into()), "no override hides the extension");
    assert_eq!(shown_name("README"), ("README".into(), String::new()));
}
