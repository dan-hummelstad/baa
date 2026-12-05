//! Tests of compose, on MockHost and an in-memory Mail.

use std::time::Duration;

use baa_mail::{testing, DraftId, Filter, Flags, Mail, MessageId, View};
use baa_model::SpaceId;
use baa_web::MenuItem;
use gpui::VisualTestContext;
use serde_json::json;

use super::Field;
use crate::{actions::NewSpace, mock::MockPage, tests_mail::*};

fn seed_from_ola(mail: &Mail, inbox: baa_mail::FolderId) -> MessageId {
    let raw = testing::message("Ola <ola@example.com>", "dan@example.com", "Lunch on Friday", 1_700_000_000, "", "Shall we eat at noon?\r\n");
    mail.seed_message(inbox, "1", &raw, Flags::default(), true)
}

fn count(mail: &Mail, space: baa_mail::MailSpace) -> usize {
    mail.count(&View { space, folder: None, account: None, filter: Filter::All, search: String::new() })
}

fn front(b: &B, cx: &mut VisualTestContext) -> Option<DraftId> {
    b.read_with(cx, |b, _| b.mail.as_ref().unwrap().state.front)
}

fn editor(b: &B, cx: &mut VisualTestContext) -> gpui::Entity<MockPage> {
    b.read_with(cx, |b, _| b.mail.as_ref().unwrap().front_draft().unwrap().editor.page.clone())
}

/// Answers the body read the composer sent to the editor.
fn answer_body(b: &B, cx: &mut VisualTestContext, html: &str, text: &str) {
    let page = editor(b, cx);
    let (script, done) = page.read_with(cx, |p, _| p.evals.borrow_mut().pop().expect("the body was read"));
    assert!(script.contains("innerHTML") && script.contains("innerText"));
    let body = json!({ "html": html, "text": text });
    cx.update(|_, cx| done(Ok(body), cx));
    cx.run_until_parked();
}

fn new_message(b: &B, cx: &mut VisualTestContext) -> DraftId {
    b.update_in(cx, |b, window, cx| b.new_message(window, cx));
    cx.run_until_parked();
    front(b, cx).expect("a draft is in front")
}

#[gpui::test]
fn a_reply_is_a_new_tab_with_the_quoted_text_and_the_right_recipients(cx: &mut gpui::TestAppContext) {
    cx.executor().allow_parking();
    let (b, cx, mail, folders) = with_account(cx);
    let id = seed_from_ola(&mail, folders[0]);
    b.update_in(cx, |b, window, cx| b.open_draft(mail.reply(id, false).unwrap(), window, cx));
    cx.run_until_parked();

    assert!(drawn(cx, "mail-composer"));
    b.read_with(cx, |b, cx| {
        let ui = b.mail.as_ref().unwrap();
        let c = ui.front_draft().expect("the reply is in front");
        assert_eq!(ui.state.drafts, [c.id]);
        let to: Vec<_> = c.chips(Field::To).iter().map(|a| a.email.as_str()).collect();
        assert_eq!(to, ["ola@example.com"]);
        assert_eq!(c.subject.text, "Re: Lunch on Friday");
        let set = c.editor.page.read(cx).set_documents.borrow();
        assert_eq!(set.len(), 1);
        assert!(set[0].contains("Shall we eat at noon?"), "the quote is in the editor: {}", set[0]);
        assert_eq!(*b.host.documents.borrow().last().map(|(_, k)| k).unwrap(), baa_web::DocumentKind::Editor);
    });
}

#[gpui::test]
fn autosave_writes_the_draft(cx: &mut gpui::TestAppContext) {
    cx.executor().allow_parking();
    let (b, cx, mail, _) = with_account(cx);
    let id = new_message(&b, cx);
    b.update_in(cx, |b, window, cx| b.focus_mail_field(Field::To, window, cx));
    cx.simulate_input("ola@example.com");
    b.read_with(cx, |b, _| assert!(b.mail.as_ref().unwrap().front_draft().unwrap().dirty));

    cx.executor().advance_clock(Duration::from_secs(3));
    cx.run_until_parked();
    answer_body(&b, cx, "<p>Hi</p>", "Hi");

    let saved = mail.draft(id).expect("the draft is kept");
    assert_eq!(saved.to.iter().map(|a| a.email.as_str()).collect::<Vec<_>>(), ["ola@example.com"]);
    assert_eq!((saved.html.as_str(), saved.text.as_str()), ("<p>Hi</p>", "Hi"));
    b.read_with(cx, |b, _| assert!(!b.mail.as_ref().unwrap().front_draft().unwrap().dirty, "saved: the dot goes"));
}

#[gpui::test]
fn send_calls_mail_send_and_closes_the_tab(cx: &mut gpui::TestAppContext) {
    cx.executor().allow_parking();
    let (b, cx, _mail, _) = with_account(cx);
    new_message(&b, cx);
    b.update_in(cx, |b, window, cx| b.send_front_draft(window, cx));
    b.read_with(cx, |b, _| {
        assert_eq!(b.mail.as_ref().unwrap().drafts.len(), 1, "no recipient: it stays");
        assert!(b.mail.as_ref().unwrap().front_draft().unwrap().error.is_some());
    });

    b.update_in(cx, |b, window, cx| b.focus_mail_field(Field::To, window, cx));
    cx.simulate_input("ola@example.com,");
    b.update_in(cx, |b, window, cx| b.send_front_draft(window, cx));
    answer_body(&b, cx, "<p>Hello</p>", "Hello");

    b.read_with(cx, |b, _| {
        let ui = b.mail.as_ref().unwrap();
        assert!(ui.drafts.is_empty() && ui.state.drafts.is_empty());
        assert_eq!(ui.state.front, None);
        assert!(b.toast.as_ref().is_some_and(|t| !t.contains("recipient")));
    });
    assert!(!drawn(cx, "mail-composer"));
}

#[gpui::test]
fn closing_a_changed_draft_asks_first(cx: &mut gpui::TestAppContext) {
    cx.executor().allow_parking();
    let (b, cx, _mail, _) = with_account(cx);
    let id = new_message(&b, cx);
    b.update(cx, |b, cx| {
        b.request_close_draft(id, cx);
        assert!(b.mail.as_ref().unwrap().drafts.is_empty(), "nothing changed: it closes at once");
    });

    let id = new_message(&b, cx);
    b.update_in(cx, |b, window, cx| b.focus_mail_field(Field::Subject, window, cx));
    cx.simulate_input("Plans");
    assert!(!drawn(cx, "mail-close-ask"));
    b.update(cx, |b, cx| b.request_close_draft(id, cx));
    assert!(drawn(cx, "mail-close-ask"));
    assert_eq!(front(&b, cx), Some(id), "the tab stays until answered");
    b.read_with(cx, |b, _| assert_eq!(b.mail.as_ref().unwrap().drafts.len(), 1));
}

#[gpui::test]
fn a_chip_is_as_wide_as_what_it_holds_and_a_long_name_is_cut_inside_it(cx: &mut gpui::TestAppContext) {
    cx.executor().allow_parking();
    let (b, cx, _mail, _) = with_account(cx);
    let id = new_message(&b, cx);
    cx.simulate_input("Ola Nordmann of the Accounts Office <ola@example.com>,");
    let long = format!("{}.pdf", "Quarterly report ".repeat(8).trim_end());
    b.update(cx, |b, cx| b.add_attachments(id, vec![file("Quarterly report.pdf", &[0; 60_000]), file(&long, &[0; 60_000])], cx));
    cx.run_until_parked();
    let at = |cx: &mut VisualTestContext, s: &'static str| cx.debug_bounds(s).unwrap_or_else(|| panic!("{s} is drawn"));

    let (chip, stem, ext, size, x) = (at(cx, "mail-file-0"), at(cx, "mail-file-stem-0"), at(cx, "mail-file-ext-0"), at(cx, "mail-file-size-0"), at(cx, "mail-file-x-0"));
    assert!(stem.size.width > gpui::px(60.), "the name is shown whole: {stem:?}");
    assert!(stem.right() <= ext.left() + gpui::px(0.5) && ext.right() <= size.left() && size.right() <= x.left(), "{stem:?} {ext:?} {size:?} {x:?}");
    assert!(x.right() <= chip.right(), "all of it inside the chip: {x:?} {chip:?}");

    let (chip, stem, ext, x) = (at(cx, "mail-file-1"), at(cx, "mail-file-stem-1"), at(cx, "mail-file-ext-1"), at(cx, "mail-file-x-1"));
    assert!(chip.size.width <= gpui::px(300.) && stem.size.width > gpui::px(60.), "a long name is cut, not dropped: {chip:?} {stem:?}");
    assert!(stem.right() <= ext.left() + gpui::px(0.5) && x.right() <= chip.right(), "{stem:?} {ext:?} {x:?} {chip:?}");

    let (chip, x) = (at(cx, "mail-chip-256"), at(cx, "mail-chip-x-256"));
    assert!(chip.size.width > gpui::px(150.) && x.right() <= chip.right(), "a recipient's name is not squeezed either: {chip:?} {x:?}");
}

#[gpui::test]
fn the_format_buttons_are_under_the_subject_not_above_from(cx: &mut gpui::TestAppContext) {
    cx.executor().allow_parking();
    let (b, cx, _mail, _) = with_account(cx);
    new_message(&b, cx);
    let top = |cx: &mut VisualTestContext, at: &'static str| cx.debug_bounds(at).unwrap_or_else(|| panic!("{at} is drawn")).top();
    let (from, subject, bold) = (top(cx, "mail-from-0"), top(cx, "mail-field-4"), top(cx, "editor-toolbar"));
    assert!(from < subject && subject < bold, "From {from:?}, Subject {subject:?}, Bold {bold:?}");
}

#[gpui::test]
fn the_from_field_offers_only_the_spaces_accounts(cx: &mut gpui::TestAppContext) {
    cx.executor().allow_parking();
    let (b, cx, mail, _) = with_account(cx);
    let first = b.read_with(cx, |b, _| b.session.active_space().unwrap());
    cx.dispatch_action(NewSpace);
    cx.simulate_keystrokes("escape");
    let other = b.read_with(cx, |b, _| {
        let id: SpaceId = b.session.spaces().iter().map(|s| s.id).find(|s| *s != first).unwrap();
        b.mail_of(id).unwrap().1
    });
    mail.seed_account(&testing::account(2, None, "everywhere@example.com"));
    mail.seed_account(&testing::account(3, Some(other), "elsewhere@example.com"));
    b.update_in(cx, |b, window, cx| {
        b.activate_space(first, window, cx);
        b.show_mail(true, window, cx);
    });
    new_message(&b, cx);

    let from = cx.debug_bounds("mail-from-0").expect("the From button");
    cx.simulate_click(from.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    b.read_with(cx, |b, _| {
        let menus = b.host.menus.borrow();
        let labels: Vec<String> = menus
            .last()
            .unwrap()
            .iter()
            .filter_map(|i| match i {
                MenuItem::Action { label, .. } => Some(label.clone()),
                _ => None,
            })
            .collect();
        assert!(labels.iter().any(|l| l.contains("dan@example.com")), "{labels:?}");
        assert!(labels.iter().any(|l| l.contains("everywhere@example.com")), "{labels:?}");
        assert!(!labels.iter().any(|l| l.contains("elsewhere@example.com")), "{labels:?}");
    });
}

#[gpui::test]
fn typing_backspace_in_to_deletes_a_character_not_a_message(cx: &mut gpui::TestAppContext) {
    cx.executor().allow_parking();
    let (b, cx, mail, folders) = with_account(cx);
    let space = mail_space(&b, cx);
    seed_from_ola(&mail, folders[0]);
    let view = View { space, folder: None, account: None, filter: Filter::All, search: String::new() };
    let thread = mail.rows(&view, 0..10)[0].thread;
    b.update(cx, |b, _| b.mail.as_mut().unwrap().state.selected = Some(thread));
    new_message(&b, cx);
    b.update_in(cx, |b, window, cx| b.focus_mail_field(Field::To, window, cx));

    cx.simulate_keystrokes("a b backspace");
    b.read_with(cx, |b, _| {
        let c = b.mail.as_ref().unwrap().front_draft().unwrap();
        assert_eq!(c.to.text, "a");
        assert!(c.chips(Field::To).is_empty());
    });
    assert_eq!(count(&mail, space), 1, "the message is still there");
}

fn chips(b: &B, cx: &mut VisualTestContext, field: Field) -> Vec<String> {
    b.read_with(cx, |b, _| b.mail.as_ref().unwrap().front_draft().unwrap().chips(field).iter().map(|a| a.email.clone()).collect())
}

fn text(b: &B, cx: &mut VisualTestContext, field: Field) -> String {
    b.read_with(cx, |b, _| b.mail.as_ref().unwrap().front_draft().unwrap().field(field).unwrap().text.clone())
}

fn keyboard_in(b: &B, cx: &mut VisualTestContext) -> Option<Field> {
    b.update_in(cx, |b, window, _| {
        let ui = b.mail.as_ref().unwrap();
        ui.field_focus.is_focused(window).then_some(ui.field)
    })
}

fn picked(b: &B, cx: &mut VisualTestContext) -> Option<(Field, usize)> {
    b.read_with(cx, |b, _| b.mail.as_ref().unwrap().front_draft().unwrap().picked)
}

fn error(b: &B, cx: &mut VisualTestContext) -> Option<String> {
    b.read_with(cx, |b, _| b.mail.as_ref().unwrap().front_draft().unwrap().error.clone())
}

fn menu_labels(b: &B, cx: &mut VisualTestContext) -> Vec<String> {
    b.read_with(cx, |b, _| {
        let menus = b.host.menus.borrow();
        menus
            .last()
            .unwrap()
            .iter()
            .filter_map(|i| match i {
                MenuItem::Action { label, .. } => Some(label.clone()),
                _ => None,
            })
            .collect()
    })
}

fn right_click(cx: &mut VisualTestContext, selector: &'static str) {
    let at = cx.debug_bounds(selector).unwrap_or_else(|| panic!("nothing is drawn as {selector}")).center();
    cx.simulate_event(gpui::MouseDownEvent { button: gpui::MouseButton::Right, position: at, modifiers: gpui::Modifiers::none(), click_count: 1, first_mouse: false });
    cx.simulate_event(gpui::MouseUpEvent { button: gpui::MouseButton::Right, position: at, modifiers: gpui::Modifiers::none(), click_count: 1 });
    cx.run_until_parked();
}

fn file(name: &str, bytes: &[u8]) -> std::path::PathBuf {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!("baa-compose-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

#[gpui::test]
fn backspace_in_an_empty_field_picks_the_last_chip_then_removes_it_and_arrows_walk_the_chips(cx: &mut gpui::TestAppContext) {
    let (b, cx, _mail, _) = with_account(cx);
    new_message(&b, cx);
    b.update_in(cx, |b, window, cx| b.focus_mail_field(Field::To, window, cx));
    cx.simulate_input("a@x.com, b@x.com, c@x.com,");
    assert_eq!(chips(&b, cx, Field::To), ["a@x.com", "b@x.com", "c@x.com"]);

    cx.simulate_keystrokes("backspace");
    assert_eq!(picked(&b, cx), Some((Field::To, 2)), "the first ⌫ picks the last chip");
    assert_eq!(chips(&b, cx, Field::To).len(), 3);
    cx.simulate_keystrokes("left left");
    assert_eq!(picked(&b, cx), Some((Field::To, 0)));
    cx.simulate_keystrokes("right");
    assert_eq!(picked(&b, cx), Some((Field::To, 1)));
    cx.simulate_keystrokes("backspace");
    assert_eq!(chips(&b, cx, Field::To), ["a@x.com", "c@x.com"], "the second ⌫ removes the picked chip");
    assert_eq!(picked(&b, cx), None);

    cx.simulate_keystrokes("left escape");
    assert_eq!((picked(&b, cx), keyboard_in(&b, cx)), (None, Some(Field::To)), "Esc lets the chip go and keeps the keyboard");
    cx.simulate_keystrokes("left cmd-c");
    assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()).as_deref(), Some("c@x.com"), "⌘C copies the picked chip");
}

#[gpui::test]
fn tab_and_shift_tab_walk_the_fields_to_the_body_and_right_arrow_stays(cx: &mut gpui::TestAppContext) {
    let (b, cx, _mail, _) = with_account(cx);
    new_message(&b, cx);
    assert_eq!(keyboard_in(&b, cx), Some(Field::To));
    cx.simulate_keystrokes("right");
    assert_eq!(keyboard_in(&b, cx), Some(Field::To), "→ at the end of an empty field is only an arrow");
    cx.simulate_input("ola@example.com");
    cx.simulate_keystrokes("tab");
    assert_eq!(keyboard_in(&b, cx), Some(Field::Subject), "Cc and Bcc are hidden");
    assert_eq!(chips(&b, cx, Field::To), ["ola@example.com"], "Tab made the address a chip");
    cx.simulate_keystrokes("shift-tab");
    assert_eq!(keyboard_in(&b, cx), Some(Field::To));
    cx.simulate_keystrokes("shift-tab");
    assert_eq!(keyboard_in(&b, cx), Some(Field::To), "nothing before To");

    cx.simulate_keystrokes("tab tab");
    let page = editor(&b, cx);
    let in_body = cx.update(|window, cx| page.read(cx).focus.is_focused(window));
    assert!(in_body, "Tab from Subject goes to the body");
}

#[gpui::test]
fn tab_and_the_format_buttons_leave_the_keyboard_on_a_claude_approval_sheet(cx: &mut gpui::TestAppContext) {
    let (b, cx, _mail, _) = with_account(cx);
    open(&b, cx, "https://github.com/");
    b.update_in(cx, |b, window, cx| b.show_mail(true, window, cx));
    let id = new_message(&b, cx);
    cx.simulate_input("ola");
    b.update(cx, |b, cx| b.set_claude_enabled(true, cx));
    let (tx, _rx) = std::sync::mpsc::channel();
    let click = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "click", "arguments": {"x": 1, "y": 2}}});
    b.update_in(cx, |b, window, cx| b.agent_message(1, &click.to_string(), tx, window, cx));
    cx.run_until_parked();
    assert_eq!(b.read_with(cx, |b, _| b.agent.asks.len()), 1, "the sheet is up");

    let page = editor(&b, cx);
    let sheet_has_keyboard = |cx: &mut VisualTestContext| {
        let (body, sheet) = (page.read_with(cx, |p, _| p.focus.clone()), b.read_with(cx, |b, _| b.input_focus.clone()));
        cx.update(|window, _| !body.is_focused(window) && sheet.is_focused(window))
    };
    b.update_in(cx, |b, window, cx| b.focus_mail_field(Field::Subject, window, cx));
    cx.simulate_keystrokes("tab");
    assert!(sheet_has_keyboard(cx), "Tab from Subject");
    let editor = b.read_with(cx, |b, _| b.composer(id).unwrap().editor.id);
    b.update_in(cx, |b, window, cx| b.editor_command(editor, crate::editor::Cmd::Bold, None, window, cx));
    assert!(sheet_has_keyboard(cx), "a format button");
    b.update(cx, |b, cx| b.request_close_draft(id, cx));
    cx.run_until_parked();
    assert!(drawn(cx, "mail-close-ask") && sheet_has_keyboard(cx), "the close sheet");
}

#[gpui::test]
fn return_in_the_subject_goes_to_the_body(cx: &mut gpui::TestAppContext) {
    let (b, cx, _mail, _) = with_account(cx);
    new_message(&b, cx);
    b.update_in(cx, |b, window, cx| b.focus_mail_field(Field::Subject, window, cx));
    cx.simulate_input("Plans");
    cx.simulate_keystrokes("enter");
    let page = editor(&b, cx);
    assert!(cx.update(|window, cx| page.read(cx).focus.is_focused(window)));
}

#[gpui::test]
fn pasting_several_addresses_makes_a_chip_of_each(cx: &mut gpui::TestAppContext) {
    let (b, cx, _mail, _) = with_account(cx);
    new_message(&b, cx);
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("a@x.com, B <b@y.com>; c@z.com".into()));
    cx.simulate_keystrokes("cmd-v");
    assert_eq!(chips(&b, cx, Field::To), ["a@x.com", "b@y.com", "c@z.com"]);
    assert_eq!(text(&b, cx, Field::To), "");
}

#[gpui::test]
fn text_that_is_not_an_address_keeps_send_back_and_says_why(cx: &mut gpui::TestAppContext) {
    let (b, cx, _mail, _) = with_account(cx);
    new_message(&b, cx);
    cx.simulate_input("ola@example.com, bob");
    b.update_in(cx, |b, window, cx| b.send_front_draft(window, cx));
    cx.run_until_parked();
    assert_eq!(error(&b, cx).as_deref(), Some("“bob” is not an email address."));
    assert!(drawn(cx, "mail-compose-error"));
    b.read_with(cx, |b, _| assert_eq!(b.mail.as_ref().unwrap().drafts.len(), 1, "nothing was sent to ola alone"));
    assert_eq!(keyboard_in(&b, cx), Some(Field::To), "the keyboard is put where the fix is");

    cx.simulate_keystrokes("backspace backspace backspace");
    assert_eq!(error(&b, cx), None, "an edit takes the message away");
}

#[gpui::test]
fn a_chips_menu_moves_it_to_cc_and_a_double_click_makes_it_text_again(cx: &mut gpui::TestAppContext) {
    let (b, cx, _mail, _) = with_account(cx);
    new_message(&b, cx);
    cx.simulate_input("a@x.com, Ola <ola@example.com>,");
    right_click(cx, "mail-chip-256");
    assert_eq!(menu_labels(&b, cx), ["Copy Address", "Edit Address", "Move to Cc", "Move to Bcc", "Remove"]);

    b.read_with(cx, |b, _| b.host.menu_pick.set(Some(2)));
    right_click(cx, "mail-chip-256");
    assert_eq!(chips(&b, cx, Field::To), ["ola@example.com"]);
    assert_eq!(chips(&b, cx, Field::Cc), ["a@x.com"], "Move to Cc opens Cc with it");
    b.read_with(cx, |b, _| assert!(b.mail.as_ref().unwrap().front_draft().unwrap().dirty));

    let at = cx.debug_bounds("mail-chip-256").unwrap().center();
    cx.simulate_event(gpui::MouseDownEvent { button: gpui::MouseButton::Left, position: at, modifiers: gpui::Modifiers::none(), click_count: 2, first_mouse: false });
    cx.simulate_event(gpui::MouseUpEvent { button: gpui::MouseButton::Left, position: at, modifiers: gpui::Modifiers::none(), click_count: 2 });
    cx.run_until_parked();
    assert!(chips(&b, cx, Field::To).is_empty());
    assert_eq!(text(&b, cx, Field::To), "Ola <ola@example.com>");
    assert_eq!(keyboard_in(&b, cx), Some(Field::To));
    cx.simulate_keystrokes("tab");
    assert_eq!(chips(&b, cx, Field::To), ["ola@example.com"], "Tab commits it again");
}

#[gpui::test]
fn a_chip_dragged_to_cc_lands_there(cx: &mut gpui::TestAppContext) {
    let (b, cx, _mail, _) = with_account(cx);
    new_message(&b, cx);
    cx.simulate_input("a@x.com, ola@example.com,");
    b.read_with(cx, |b, _| b.host.menu_pick.set(Some(2)));
    right_click(cx, "mail-chip-257");
    assert_eq!(chips(&b, cx, Field::Cc), ["ola@example.com"]);
    let (from, to) = (cx.debug_bounds("mail-chip-256").unwrap().center(), cx.debug_bounds("mail-chip-512").unwrap().center());
    cx.simulate_mouse_down(from, gpui::MouseButton::Left, gpui::Modifiers::none());
    for at in [from + gpui::point(gpui::px(0.), gpui::px(8.)), to, to] {
        cx.simulate_mouse_move(at, gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.run_until_parked();
    }
    assert!(cx.update(|_, cx| cx.has_active_drag()), "a drag starts");
    assert!(!drawn(cx, "split-drop"), "a chip is not a tab: the page area offers no split");
    cx.simulate_mouse_up(to, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.run_until_parked();
    assert!(chips(&b, cx, Field::To).is_empty());
    assert_eq!(chips(&b, cx, Field::Cc), ["ola@example.com", "a@x.com"]);
}

#[gpui::test]
fn files_dragged_over_show_a_target_and_files_are_attached_once_while_a_folder_says_why_not(cx: &mut gpui::TestAppContext) {
    let (b, cx, _mail, _) = with_account(cx);
    new_message(&b, cx);
    let (pdf, folder) = (file("Plan.pdf", b"%PDF"), std::env::temp_dir());
    let at = cx.debug_bounds("mail-send").unwrap().center();
    cx.simulate_event(gpui::FileDropEvent::Entered { position: at, paths: gpui::ExternalPaths(vec![pdf.clone()].into()) });
    cx.simulate_event(gpui::FileDropEvent::Pending { position: at });
    assert!(drawn(cx, "mail-drop-target"), "a target shows while files are over the composer");
    cx.simulate_event(gpui::FileDropEvent::Exited);
    assert!(!drawn(cx, "mail-drop-target"), "and goes with the drag");

    cx.simulate_event(gpui::FileDropEvent::Entered { position: at, paths: gpui::ExternalPaths(vec![pdf.clone(), folder, pdf.clone()].into()) });
    cx.simulate_event(gpui::FileDropEvent::Pending { position: at });
    assert!(!drawn(cx, "split-drop"), "a file is not a tab: the page area offers no split");
    cx.simulate_event(gpui::FileDropEvent::Submit { position: at });
    cx.run_until_parked();
    b.read_with(cx, |b, _| {
        let c = b.mail.as_ref().unwrap().front_draft().unwrap();
        assert_eq!(c.attachments, [(pdf.clone(), Some(4))], "once, and no folder");
        assert!(b.toast.as_ref().is_some_and(|t| t.contains("folder")));
    });
    assert!(drawn(cx, "mail-file-0"));
}

#[gpui::test]
fn an_attachment_that_can_no_longer_be_read_keeps_send_back_until_removed(cx: &mut gpui::TestAppContext) {
    let (b, cx, _mail, _) = with_account(cx);
    let id = new_message(&b, cx);
    cx.simulate_input("ola@example.com,");
    let gone = file("Gone.txt", b"hi");
    b.update(cx, |b, cx| b.add_attachments(id, vec![gone.clone()], cx));
    std::fs::remove_file(&gone).unwrap();
    b.update_in(cx, |b, window, cx| b.send_front_draft(window, cx));
    cx.run_until_parked();
    assert_eq!(error(&b, cx).as_deref(), Some("“Gone.txt” can no longer be read: remove it to send."));

    right_click(cx, "mail-file-0");
    assert_eq!(menu_labels(&b, cx), ["Show in Finder", "Remove"]);
    let enabled = b.read_with(cx, |b, _| b.host.menus.borrow().last().unwrap().iter().any(|i| matches!(i, MenuItem::Action { label, enabled: true, .. } if label == "Show in Finder")));
    assert!(!enabled, "a file that is gone cannot be shown");
    b.read_with(cx, |b, _| b.host.menu_pick.set(Some(1)));
    right_click(cx, "mail-file-0");
    b.update_in(cx, |b, window, cx| b.send_front_draft(window, cx));
    answer_body(&b, cx, "<p>Hi</p>", "Hi");
    b.read_with(cx, |b, _| assert!(b.mail.as_ref().unwrap().drafts.is_empty(), "removed, it sends"));
}

#[gpui::test]
fn the_close_sheet_takes_escape_return_and_cmd_backspace(cx: &mut gpui::TestAppContext) {
    let (b, cx, mail, _) = with_account(cx);
    let id = new_message(&b, cx);
    cx.simulate_input("ola@example.com");
    b.update(cx, |b, cx| b.request_close_draft(id, cx));
    assert!(drawn(cx, "mail-close-ask"));
    cx.simulate_keystrokes("escape");
    assert!(!drawn(cx, "mail-close-ask"), "Esc cancels");
    assert_eq!(front(&b, cx), Some(id), "and the draft stays in front");

    b.update(cx, |b, cx| b.request_close_draft(id, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    answer_body(&b, cx, "<p>Hi</p>", "Hi");
    b.read_with(cx, |b, _| assert!(b.mail.as_ref().unwrap().drafts.is_empty(), "↩ saves and closes"));
    assert_eq!(mail.draft(id).unwrap().to.len(), 1);

    let space = mail_space(&b, cx);
    seed_from_ola(&mail, mail.folders(space)[0].id);
    let thread = mail.rows(&View { space, folder: None, account: None, filter: Filter::All, search: String::new() }, 0..1)[0].thread;
    b.update(cx, |b, _| b.mail.as_mut().unwrap().state.selected = Some(thread));
    let id = new_message(&b, cx);
    cx.simulate_input("ola@example.com");
    b.update(cx, |b, cx| b.request_close_draft(id, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("backspace e");
    assert_eq!(count(&mail, mail_space(&b, cx)), 1, "the list's own keys do nothing while the sheet asks");
    cx.simulate_keystrokes("cmd-backspace");
    b.read_with(cx, |b, _| assert!(b.mail.as_ref().unwrap().drafts.is_empty()));
    assert!(mail.draft(id).is_none(), "⌘⌫ does not save: a draft started here goes");
}

#[gpui::test]
fn dont_save_puts_a_draft_opened_from_drafts_back_as_it_was(cx: &mut gpui::TestAppContext) {
    let (b, cx, mail, _) = with_account(cx);
    let id = new_message(&b, cx);
    b.update_in(cx, |b, window, cx| b.focus_mail_field(Field::Subject, window, cx));
    cx.simulate_input("First");
    cx.executor().advance_clock(Duration::from_secs(3));
    cx.run_until_parked();
    answer_body(&b, cx, "<p>One</p>", "One");
    b.update(cx, |b, cx| b.close_composer(id, cx));

    let saved = mail.draft(id).unwrap();
    b.update_in(cx, |b, window, cx| b.open_draft(saved, window, cx));
    b.update_in(cx, |b, window, cx| b.focus_mail_field(Field::Subject, window, cx));
    cx.simulate_input(" and more");
    b.update(cx, |b, cx| b.request_close_draft(id, cx));
    cx.executor().advance_clock(Duration::from_secs(3));
    cx.run_until_parked();
    if let Some((_, done)) = editor(&b, cx).read_with(cx, |p, _| p.evals.borrow_mut().pop()) {
        cx.update(|_, cx| done(Ok(json!({ "html": "<p>One</p>", "text": "One" })), cx));
        cx.run_until_parked();
    }
    cx.simulate_keystrokes("cmd-backspace");
    assert_eq!(mail.draft(id).expect("the draft is kept").subject, "First", "the subject as it was opened");
}

#[gpui::test]
fn discard_deletes_the_draft_with_an_undo_that_brings_it_back(cx: &mut gpui::TestAppContext) {
    let (b, cx, mail, _) = with_account(cx);
    let id = new_message(&b, cx);
    cx.simulate_input("ola@example.com,");
    b.update(cx, |b, cx| b.discard(id, cx));
    answer_body(&b, cx, "<p>Hi</p>", "Hi");
    assert!(mail.draft(id).is_none());
    b.read_with(cx, |b, _| assert!(b.toast_action.is_some(), "the toast has Undo"));

    b.update_in(cx, |b, window, cx| b.run_toast_action(window, cx));
    cx.run_until_parked();
    b.read_with(cx, |b, _| {
        let c = b.mail.as_ref().unwrap().front_draft().expect("it is open again");
        assert_eq!(c.chips(Field::To).iter().map(|a| a.email.as_str()).collect::<Vec<_>>(), ["ola@example.com"]);
    });
}

/// Discard's Undo pressed after a Space switch opens no composer and writes no draft.
fn discard_undone_in_another_space(cx: &mut gpui::TestAppContext, incognito: bool) {
    let (b, cx, mail, _) = with_account(cx);
    let id = new_message(&b, cx);
    cx.simulate_input("ola@example.com,");
    let draft = mail.draft(id).unwrap();
    b.update(cx, |b, cx| b.discard(id, cx));
    answer_body(&b, cx, "<p>Hi</p>", "Hi");
    super::tests_list::leave_for(&b, cx, incognito);
    let documents = b.read_with(cx, |b, _| b.host.documents.borrow().len());
    b.update_in(cx, |b, window, cx| b.run_toast_action(window, cx));
    if incognito {
        b.update_in(cx, |b, window, cx| b.open_draft(baa_mail::Draft { id: None, ..draft }, window, cx));
    }
    cx.run_until_parked();
    assert!(mail.draft(id).is_none() && mail.draft(DraftId(id.0 + 1)).is_none(), "no draft written");
    b.read_with(cx, |b, _| {
        assert_eq!(b.host.documents.borrow().len(), documents, "no editor page");
        assert!(b.mail.as_ref().unwrap().drafts.is_empty(), "no composer");
    });
}

#[gpui::test]
fn discard_undone_in_an_incognito_space_opens_and_writes_nothing(cx: &mut gpui::TestAppContext) {
    discard_undone_in_another_space(cx, true);
}

#[gpui::test]
fn discard_undone_in_another_normal_space_opens_nothing_there(cx: &mut gpui::TestAppContext) {
    discard_undone_in_another_space(cx, false);
}

#[gpui::test]
fn closing_keeps_a_typed_body_and_drops_an_untouched_new_draft(cx: &mut gpui::TestAppContext) {
    let (b, cx, mail, _) = with_account(cx);
    let id = new_message(&b, cx);
    let page = editor(&b, cx);
    b.update(cx, |b, cx| b.request_close_draft(id, cx));
    let (_, done) = page.read_with(cx, |p, _| p.evals.borrow_mut().pop().expect("the body is read on the way out"));
    cx.update(|_, cx| done(Ok(json!({ "html": "", "text": "" })), cx));
    assert!(mail.draft(id).is_none(), "a new draft nobody touched is not left in Drafts");

    let id = new_message(&b, cx);
    let page = editor(&b, cx);
    b.update(cx, |b, cx| b.request_close_draft(id, cx));
    let (_, done) = page.read_with(cx, |p, _| p.evals.borrow_mut().pop().unwrap());
    cx.update(|_, cx| done(Ok(json!({ "html": "<p>Typed</p>", "text": "Typed" })), cx));
    assert_eq!(mail.draft(id).expect("kept").text, "Typed", "the body typed since the last save is kept");
}

#[gpui::test]
fn save_draft_says_it_saved(cx: &mut gpui::TestAppContext) {
    let (b, cx, _mail, _) = with_account(cx);
    new_message(&b, cx);
    let at = cx.debug_bounds("mail-save-0").expect("Save draft is drawn").center();
    cx.simulate_click(at, gpui::Modifiers::none());
    answer_body(&b, cx, "", "");
    b.read_with(cx, |b, _| assert_eq!(b.toast.as_deref(), Some("Draft saved")));
}

/// What the editor writes for a few of its commands, as the headless-Blink run of `editor.js`
/// printed it: a heading, an alignment, a colour, a font and size, a quote, a table with a
/// header row and a cell colour, a picture.
const EDITOR_FIXTURE: &str = concat!(
    "<h1>Plan</h1>",
    "<div style=\"text-align: center;\">centred</div>",
    "<div><span style=\"color: #ff0000;\">red</span> and <span style=\"font-family: Georgia, serif; font-size: 18pt;\">big</span></div>",
    "<blockquote style=\"margin: 0px 0px 0px 0.8ex; border-left: 2px solid #cccccc; padding-left: 1ex; color: #555555;\">quoted</blockquote>",
    "<table border=\"1\" cellpadding=\"6\" cellspacing=\"0\" style=\"border-collapse: collapse; border: 1px solid #999999;\"><tbody>",
    "<tr><th style=\"padding: 6px; border: 1px solid #999999;\">A</th></tr>",
    "<tr><td style=\"padding: 6px; border: 1px solid #999999; background-color: #ffff00;\" bgcolor=\"#ffff00\">1</td></tr></tbody></table>",
    "<div><img src=\"data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==\" alt=\"dot\" width=\"1\" height=\"1\"></div>",
);

#[gpui::test]
fn what_the_editor_writes_survives_sending(cx: &mut gpui::TestAppContext) {
    let server = baa_mail::Fake::default();
    let connected = server.clone();
    let (_b, cx, mail, _) = account_in(window_on(cx, store_with_mail(true), Box::new(move |_, _| Ok(Box::new(connected.clone())))));
    let draft = baa_mail::Draft {
        to: baa_mail::parse_addresses("ola@example.com"),
        subject: "Formatting".into(),
        html: EDITOR_FIXTURE.into(),
        ..baa_mail::Draft::new(baa_mail::AccountId(1))
    };
    let id = mail.save_draft(&draft).unwrap();
    mail.send(id);
    for _ in 0..200 {
        if !server.sent().is_empty() {
            break;
        }
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(25));
    }
    let sent = server.sent();
    let message = mail_parser::MessageParser::new().parse(&sent.first().expect("the message went out").raw).unwrap();
    let html = message.body_html(0).expect("an HTML part");
    for kept in [
        "<h1>Plan</h1>",
        "text-align: center",
        "color: #ff0000",
        "font-family: Georgia, serif",
        "font-size: 18pt",
        "border-left: 2px solid #cccccc",
        "border=\"1\"",
        "cellpadding=\"6\"",
        "cellspacing=\"0\"",
        "bgcolor=\"#ffff00\"",
        "<th",
        "alt=\"dot\"",
        "src=\"cid:",
    ] {
        assert!(html.contains(kept), "{kept} was lost on the way out: {html}");
    }
    assert!(!html.contains("data:image"), "the picture is a part, not inline data: {html}");
    let picture = message.parts().find(|p| p.content_type().is_some_and(|t| t.subtype() == Some("png"))).expect("the picture's part");
    assert!(picture.content_id().is_some_and(|id| html.contains(&format!("cid:{id}"))), "the HTML names the picture's part");
}
