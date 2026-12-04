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
    doc.update(cx, |_, cx| cx.emit(PageEvent::TargetUrl("https://evil.example/x".into())));
    assert!(drawn(cx, "mail-link-target"), "where the link goes, shown under the pane");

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
    let act = |b: &B, cx: &mut VisualTestContext, action| b.update(cx, |b, cx| b.act_on_selected(action, cx));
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
