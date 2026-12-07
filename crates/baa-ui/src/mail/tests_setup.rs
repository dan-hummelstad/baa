//! Settings › Mail and adding an account (WP-K), on `MockHost` and an in-memory `Mail`.

use std::time::{Duration, Instant};

use baa_mail::{
    oauth::{GoogleSignIn, Tokens},
    provider::Provider,
    Account, AccountId, Connect, Error, Fake, Mail, MemorySecrets, Secret, SignIn, SyncState,
};
use baa_model::Store;
use baa_web::WebHost;
use gpui::{px, size, Modifiers, TestAppContext, VisualTestContext, WindowHandle};

use crate::{
    mail::setup::Setup,
    mock::MockHost,
    mail::setup::MailField,
    settings::{Field, SettingsView},
    tests_mail::{mail, mail_space, store_with_mail, B},
    Browser,
};

type Settings = WindowHandle<SettingsView<MockHost>>;

/// `crate::tests_mail::window`, with the connector given: it stands for the mail server.
fn window(cx: &mut TestAppContext, store: Store, connect: Connect) -> (B, &mut VisualTestContext) {
    cx.update(crate::init);
    cx.executor().allow_parking();
    cx.update(|cx| crate::start_mail(cx, |notify| Mail::open_with(None, Box::new(MemorySecrets::default()), notify, connect)))
        .unwrap();
    cx.add_window_view(|window, cx| Browser::new(MockHost::new(cx), store, window, cx))
}

fn accepting() -> Connect {
    Box::new(|_, _| Ok(Box::new(Fake::default())))
}

fn refusing() -> Connect {
    Box::new(|_, _| Err(Error::SignIn))
}

/// Settings › Mail through the door's entry point, in a window tall enough to click every row.
fn open_mail_settings(b: &B, vcx: &mut VisualTestContext) -> Settings {
    b.update(vcx, |b, cx| b.open_mail_settings(cx));
    vcx.run_until_parked();
    b.read_with(vcx, |b, _| b.settings_window).expect("the settings window opened")
}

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

fn type_into(cx: &mut VisualTestContext, selector: &'static str, text: &str) {
    click(cx, selector);
    cx.simulate_input(text);
}

fn setup<R>(h: Settings, cx: &mut VisualTestContext, read: impl FnOnce(&Setup) -> R) -> R {
    h.update(cx, |v, _, _| read(&v.mail_setup)).unwrap()
}

/// The form open, filled in for a Fastmail account, and the password typed.
fn filled_form(s: &mut VisualTestContext) {
    click(s, "mail-add");
    type_into(s, "mail-name", "Dan");
    type_into(s, "mail-address", "dan@fastmail.com");
    type_into(s, "mail-password", "hunter2");
}

#[gpui::test]
fn the_app_password_path_ends_in_add_account(cx: &mut TestAppContext) {
    let (b, vcx) = window(cx, store_with_mail(true), accepting());
    let h = open_mail_settings(&b, vcx);
    let mut s = tall(h, cx);
    filled_form(&mut s);
    assert_eq!(setup(h, &mut s, |f| f.provider), Provider::Fastmail, "the address chose its preset");

    click(&mut s, "mail-add-account");
    let (mail, space) = (mail(&b, &mut s), mail_space(&b, &mut s));
    let accounts = mail.accounts(space);
    assert_eq!(accounts.len(), 1);
    let account = &accounts[0];
    assert_eq!((account.name.as_str(), account.address.as_str(), account.provider), ("Dan", "dan@fastmail.com", Provider::Fastmail));
    assert_eq!(account.space, Some(space.id()));
    assert_eq!(account.servers, Provider::Fastmail.servers("dan@fastmail.com").unwrap());
    assert!(!setup(h, &mut s, |f| f.open), "the form closed");
    assert!(drawn(&mut s, "mail-account:1") && !drawn(&mut s, "mail-add-account"), "the list shows it");
}

#[gpui::test]
fn every_space_is_stored_as_no_space(cx: &mut TestAppContext) {
    let (b, vcx) = window(cx, store_with_mail(true), accepting());
    let h = open_mail_settings(&b, vcx);
    let mut s = tall(h, cx);
    filled_form(&mut s);
    click(&mut s, "mail-where:1");
    click(&mut s, "mail-add-account");
    let (mail, space) = (mail(&b, &mut s), mail_space(&b, &mut s));
    let accounts = mail.accounts(space);
    assert_eq!(accounts.len(), 1, "an account of every Space is the Space's too, listed once");
    assert_eq!(accounts[0].space, None);
    assert!(drawn(&mut s, "mail-account:1"));
}

#[gpui::test]
fn removing_an_account_asks_first(cx: &mut TestAppContext) {
    let (b, vcx) = window(cx, store_with_mail(true), accepting());
    let (mail, space) = (mail(&b, vcx), mail_space(&b, vcx));
    mail.seed_account(&baa_mail::testing::account(1, Some(space), "dan@example.com"));
    let h = open_mail_settings(&b, vcx);
    let mut s = tall(h, cx);
    assert!(drawn(&mut s, "mail-account:1") && !drawn(&mut s, "mail-remove"), "the list keeps to who each account is");

    click(&mut s, "mail-account:1");
    click(&mut s, "mail-remove");
    assert!(drawn(&mut s, "mail-remove-yes") && drawn(&mut s, "mail-remove-cancel"));
    assert_eq!(mail.accounts(space).len(), 1, "asking removes nothing");
    click(&mut s, "mail-remove-cancel");
    assert!(drawn(&mut s, "mail-remove") && !drawn(&mut s, "mail-remove-yes"));

    click(&mut s, "mail-remove");
    click(&mut s, "mail-remove-yes");
    assert!(mail.accounts(space).is_empty());
    assert!(drawn(&mut s, "mail-add") && !drawn(&mut s, "mail-account:1"), "back on the list, without it");
}

#[gpui::test]
fn a_failed_sign_in_shows_the_servers_reason(cx: &mut TestAppContext) {
    let (b, vcx) = window(cx, store_with_mail(true), refusing());
    let h = open_mail_settings(&b, vcx);
    let mut s = tall(h, cx);
    filled_form(&mut s);
    click(&mut s, "mail-add-account");

    assert_eq!(setup(h, &mut s, |f| f.error.clone()), Some(Error::SignIn.to_string()));
    assert!(drawn(&mut s, "mail-error"));
    assert!(setup(h, &mut s, |f| f.open && !f.busy), "the form stays, ready to try again");
    let space = mail_space(&b, &mut s);
    assert!(mail(&b, &mut s).accounts(space).is_empty());
}

#[gpui::test]
fn a_refused_smtp_sign_in_shows_in_the_form_and_adds_nothing(cx: &mut TestAppContext) {
    let smtp_refusing: Connect = Box::new(|_, _| {
        let server = Fake::default();
        server.refuse_send(Error::SignIn);
        Ok(Box::new(server))
    });
    let (b, vcx) = window(cx, store_with_mail(true), smtp_refusing);
    let h = open_mail_settings(&b, vcx);
    let mut s = tall(h, cx);
    filled_form(&mut s);
    click(&mut s, "mail-add-account");

    let error = setup(h, &mut s, |f| f.error.clone()).expect("the SMTP refusal shows");
    assert!(error.starts_with("Outgoing mail (SMTP)") && error.ends_with(&Error::SignIn.to_string()), "{error}");
    assert_eq!(setup(h, &mut s, |f| f.fault), Some(MailField::Password), "a preset's servers are right: the password is not");
    assert!(drawn(&mut s, "mail-error"));
    assert!(setup(h, &mut s, |f| f.open && !f.busy));
    let space = mail_space(&b, &mut s);
    assert!(mail(&b, &mut s).accounts(space).is_empty());
}

#[gpui::test]
fn google_without_a_client_says_it_is_not_set_up(cx: &mut TestAppContext) {
    // A checkout whose `.env` names a Google client builds it in (`baa-mail/build.rs`), and
    // then there is nothing here to test.
    if GoogleSignIn::start(None).is_ok() {
        return;
    }
    let (b, vcx) = window(cx, store_with_mail(true), accepting());
    let h = open_mail_settings(&b, vcx);
    let mut s = tall(h, cx);
    click(&mut s, "mail-add");
    let tabs = b.read_with(&s, |b, _| b.host.created.borrow().len());
    click(&mut s, "mail-provider:1");
    assert!(matches!(setup(h, &mut s, |f| f.google.as_ref().map(|g| g.as_ref().err().cloned())), Some(Some(Error::NotSetUp))));

    type_into(&mut s, "mail-name", "Dan");
    type_into(&mut s, "mail-address", "dan@gmail.com");
    click(&mut s, "mail-google");
    assert_eq!(b.read_with(&s, |b, _| b.host.created.borrow().len()), tabs, "the button opens no tab");
    assert!(setup(h, &mut s, |f| !f.busy && f.error.is_none()));
}

#[gpui::test]
fn the_password_is_masked_and_never_in_an_element_id(cx: &mut TestAppContext) {
    let (b, vcx) = window(cx, store_with_mail(true), refusing());
    let h = open_mail_settings(&b, vcx);
    let mut s = tall(h, cx);
    filled_form(&mut s);
    let password = |s: &mut VisualTestContext| h.update(s, |v, _, _| (v.fields[&Field::Mail(MailField::Password)].masked, v.text(Field::Mail(MailField::Password)).to_owned())).unwrap();
    assert_eq!(password(&mut s), (true, "hunter2".to_owned()));

    click(&mut s, "mail-add-account");
    assert_eq!(password(&mut s), (true, String::new()), "the call took it out of the field, which is still masked");
}

#[gpui::test]
fn with_mail_off_or_in_a_private_window_the_tab_offers_no_accounts(cx: &mut TestAppContext) {
    let (b, vcx) = window(cx, store_with_mail(false), accepting());
    let h = open_mail_settings(&b, vcx);
    let mut s = tall(h, cx);
    assert!(drawn(&mut s, "row:mail_enabled") && drawn(&mut s, "row:mail_accounts"));
    assert!(!drawn(&mut s, "mail-add"), "no way to add an account with mail off");

    click(&mut s, "pref-mail");
    assert!(drawn(&mut s, "mail-add"), "turning mail on shows it");
    click(&mut s, "mail-add");
    assert!(drawn(&mut s, "mail-add-account"));

    b.update_in(&mut s, |b, window, cx| {
        let id = b.session.add_ephemeral_space("Incognito", b.host.ephemeral_profile());
        b.activate_space(id, window, cx);
    });
    s.run_until_parked();
    assert!(!drawn(&mut s, "mail-add-account") && !drawn(&mut s, "mail-form:provider"), "an incognito Space is offered nothing");
}

fn offline() -> Connect {
    Box::new(|_, _| Err(Error::Offline))
}

#[gpui::test]
fn an_accounts_codes_switch_is_kept_and_greys_with_the_global_one(cx: &mut TestAppContext) {
    let (b, vcx) = window(cx, store_with_mail(true), offline());
    let (mail, space) = (mail(&b, vcx), mail_space(&b, vcx));
    mail.seed_account(&baa_mail::testing::account(1, Some(space), "dan@example.com"));
    let h = open_mail_settings(&b, vcx);
    let mut s = tall(h, cx);
    click(&mut s, "mail-account:1");
    click(&mut s, "mail-account-codes:1:on");
    assert!(!mail.accounts(space)[0].codes, "the switch calls the setter");

    h.update(&mut s, |_, window, _| window.remove_window()).unwrap();
    s.run_until_parked();
    let h = open_mail_settings(&b, &mut s);
    let mut s = tall(h, cx);
    click(&mut s, "mail-account:1");
    assert!(drawn(&mut s, "mail-account-codes:1:off"), "reopened, the page shows what is stored");

    click(&mut s, "settings-back");
    click(&mut s, "pref-mail-codes");
    click(&mut s, "mail-account:1");
    click(&mut s, "mail-account-codes:1:off");
    assert!(!mail.accounts(space)[0].codes, "greyed with codes off in settings: a click does nothing");
}

#[gpui::test]
fn removing_an_account_takes_its_message_and_drafts_off_the_mail_view(cx: &mut TestAppContext) {
    let (b, vcx) = window(cx, store_with_mail(true), offline());
    let (mail, space) = (mail(&b, vcx), mail_space(&b, vcx));
    let folders = mail.seed_account(&baa_mail::testing::account(1, Some(space), "dan@example.com"));
    let raw = baa_mail::testing::message("ola@example.com", "dan@example.com", "Plans", crate::mail::now_secs(), "", "Hei");
    mail.seed_message(folders[0], "1", &raw, baa_mail::Flags::default(), true);
    b.update_in(vcx, |b, window, cx| {
        b.show_mail(true, window, cx);
        let view = b.mail.as_ref().unwrap().view().unwrap();
        let thread = b.mail.as_ref().unwrap().mail.rows(&view, 0..1)[0].thread;
        b.select_thread(thread, window, cx);
        b.new_message(window, cx);
        b.show_tab(baa_mail::Tab::List, cx);
        let ui = b.mail.as_ref().unwrap();
        assert!(ui.reader.is_some() && ui.drafts.len() == 1);
    });
    let h = open_mail_settings(&b, vcx);
    let mut s = tall(h, cx);
    click(&mut s, "mail-account:1");
    click(&mut s, "mail-remove");
    click(&mut s, "mail-remove-yes");
    b.read_with(&s, |b, _| {
        let ui = b.mail.as_ref().unwrap();
        assert!(ui.reader.is_none() && ui.state.selected.is_none(), "its message left the reading pane");
        assert!(ui.drafts.is_empty() && ui.state.drafts.is_empty(), "its drafts' tabs closed");
    });
}

#[gpui::test]
fn the_google_sign_in_tab_leaves_no_trace(cx: &mut TestAppContext) {
    let (b, cx) = window(cx, store_with_mail(true), accepting());
    let callback = "http://127.0.0.1:5555/?state=s&code=one-time";
    b.update_in(cx, |b, window, cx| {
        let space = b.session.active_space().unwrap();
        b.session.open_tab(space, "https://example.com/", 1);
        b.session.open_tab(space, callback, 2);
        b.store().unwrap().record_visit(callback, "", 2).unwrap();
        b.drop_google_sign_in(space, "http://127.0.0.1:5555/", window, cx);
        let urls: Vec<&str> = b.session.space_tabs(space).map(|t| t.url.as_str()).collect();
        assert_eq!(urls, ["https://example.com/"]);
        assert!(b.session.archived().is_empty(), "dropped, not archived");
        assert!(b.store().unwrap().recent_history(10).unwrap().iter().all(|h| h.url != callback), "the code is not in history");
    });
}

fn field_text(h: Settings, s: &mut VisualTestContext, field: MailField) -> String {
    h.update(s, |v, _, _| v.text(Field::Mail(field)).to_owned()).unwrap()
}

fn right_click(s: &mut VisualTestContext, selector: &'static str) {
    let at = s.debug_bounds(selector).unwrap_or_else(|| panic!("nothing is drawn as {selector}")).center();
    s.simulate_event(gpui::MouseDownEvent { button: gpui::MouseButton::Right, position: at, modifiers: Modifiers::none(), click_count: 1, first_mouse: false });
    s.simulate_event(gpui::MouseUpEvent { button: gpui::MouseButton::Right, position: at, modifiers: Modifiers::none(), click_count: 1 });
    s.run_until_parked();
}

#[gpui::test]
fn tab_and_shift_tab_walk_the_forms_fields_and_wrap(cx: &mut TestAppContext) {
    let (b, vcx) = window(cx, store_with_mail(true), accepting());
    let h = open_mail_settings(&b, vcx);
    let mut s = tall(h, cx);
    click(&mut s, "mail-add");
    s.simulate_input("Dan");
    s.simulate_keystrokes("tab");
    s.simulate_input("dan@icloud.com");
    s.simulate_keystrokes("tab");
    s.simulate_input("pw");
    s.simulate_keystrokes("tab");
    s.simulate_input("!");
    assert_eq!(field_text(h, &mut s, MailField::Name), "Dan!", "opening the form puts the keyboard in Name; Tab wraps round");
    assert_eq!(field_text(h, &mut s, MailField::Address), "dan@icloud.com");
    assert_eq!(field_text(h, &mut s, MailField::Password), "pw");

    s.simulate_keystrokes("shift-tab");
    s.simulate_input("2");
    assert_eq!(field_text(h, &mut s, MailField::Password), "pw2", "⇧Tab goes back, wrapping");
    s.simulate_keystrokes("shift-tab right");
    s.simulate_input("x");
    assert_eq!(field_text(h, &mut s, MailField::Address), "dan@icloud.comx", "→ at the end stays in the field");
}

#[gpui::test]
fn a_refused_password_is_marked_and_focused_until_it_is_edited(cx: &mut TestAppContext) {
    let (b, vcx) = window(cx, store_with_mail(true), refusing());
    let h = open_mail_settings(&b, vcx);
    let mut s = tall(h, cx);
    filled_form(&mut s);
    click(&mut s, "mail-add-account");
    assert_eq!(setup(h, &mut s, |f| f.fault), Some(MailField::Password));

    s.simulate_keystrokes("left");
    assert_eq!(setup(h, &mut s, |f| f.fault), Some(MailField::Password), "moving the caret is not an edit");
    s.simulate_input("new");
    assert_eq!(field_text(h, &mut s, MailField::Password), "new", "the keyboard was put in the password");
    assert_eq!(setup(h, &mut s, |f| (f.fault, f.error.clone())), (None, None));
}

#[gpui::test]
fn esc_leaves_the_field_with_its_text_then_closes_the_form(cx: &mut TestAppContext) {
    let (b, vcx) = window(cx, store_with_mail(true), accepting());
    let h = open_mail_settings(&b, vcx);
    let mut s = tall(h, cx);
    click(&mut s, "mail-add");
    s.simulate_input("Dan");
    s.simulate_keystrokes("escape");
    assert!(setup(h, &mut s, |f| f.open));
    assert_eq!(field_text(h, &mut s, MailField::Name), "Dan");
    s.simulate_keystrokes("escape");
    assert!(!setup(h, &mut s, |f| f.open), "the second Esc closes the form, not the window");
    assert!(drawn(&mut s, "mail-add"));
}

#[gpui::test]
fn esc_while_a_sign_in_is_checked_keeps_the_form_and_settings_open(cx: &mut TestAppContext) {
    let (b, vcx) = window(cx, store_with_mail(true), accepting());
    let h = open_mail_settings(&b, vcx);
    let mut s = tall(h, cx);
    click(&mut s, "mail-add");
    h.update(&mut s, |v, _, cx| {
        v.mail_setup.busy = true;
        v.focus_field(Field::Search, cx);
    })
    .unwrap();
    s.simulate_keystrokes("escape escape");
    assert!(h.update(&mut s, |_, _, _| ()).is_ok(), "Settings is still open");
    assert!(setup(h, &mut s, |f| f.open && f.busy));
}

#[gpui::test]
fn an_account_rows_menu_copies_its_address_and_asks_to_remove(cx: &mut TestAppContext) {
    let (b, vcx) = window(cx, store_with_mail(true), offline());
    let (mail, space) = (mail(&b, vcx), mail_space(&b, vcx));
    mail.seed_account(&baa_mail::testing::account(1, Some(space), "dan@example.com"));
    let h = open_mail_settings(&b, vcx);
    let mut s = tall(h, cx);
    right_click(&mut s, "mail-account:1");
    let labels: Vec<String> = b.read_with(&s, |b, _| {
        let menus = b.host.menus.borrow();
        menus
            .last()
            .unwrap()
            .iter()
            .filter_map(|i| match i {
                baa_web::MenuItem::Action { label, .. } => Some(label.clone()),
                _ => None,
            })
            .collect()
    });
    assert_eq!(labels, ["Copy Address", "Verification Codes", "Remove Account…"]);

    b.read_with(&s, |b, _| b.host.menu_pick.set(Some(2)));
    right_click(&mut s, "mail-account:1");
    assert_eq!(setup(h, &mut s, |f| f.confirm_remove), Some(baa_mail::AccountId(1)), "Remove Account… asks first");
    assert!(drawn(&mut s, "mail-remove-yes"), "on the account's page");
    s.simulate_keystrokes("escape");
    assert_eq!(setup(h, &mut s, |f| f.confirm_remove), None, "Esc cancels the question");
    assert_eq!(mail.accounts(space).len(), 1);
    s.simulate_keystrokes("escape");

    b.read_with(&s, |b, _| b.host.menu_pick.set(Some(0)));
    right_click(&mut s, "mail-account:1");
    assert_eq!(s.read_from_clipboard().and_then(|c| c.text()).as_deref(), Some("dan@example.com"));
}

fn taking(secret: &'static str) -> Connect {
    Box::new(move |account, secrets| {
        let held = [Secret::Password, Secret::RefreshToken].map(|kind| secrets.get(account.id, kind));
        match held.iter().flatten().any(|s| s == secret) {
            true => Ok(Box::new(Fake::default())),
            false => Err(Error::SignIn),
        }
    })
}

fn wait_until(s: &mut VisualTestContext, what: &str, mut holds: impl FnMut(&mut VisualTestContext) -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        s.run_until_parked();
        if holds(s) {
            return;
        }
        assert!(Instant::now() < end, "not within 5 s: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn status(b: &B, s: &mut VisualTestContext) -> Option<SyncState> {
    b.read_with(s, |b, _| b.mail.as_ref().unwrap().status.get(&AccountId(1)).copied())
}

/// Account 1, `account`, stored with no secret, so its server refuses it.
fn refused(b: &B, s: &mut VisualTestContext, account: Account) {
    mail(b, s).seed_account(&account);
    let space = mail_space(b, s);
    mail(b, s).accounts(space);
    wait_until(s, "the server refused the sign-in", |s| status(b, s) == Some(SyncState::SignInAgain));
}

fn again(h: Settings, s: &mut VisualTestContext) -> Option<AccountId> {
    setup(h, s, |f| f.again.as_ref().map(|(a, _)| a.id))
}

#[gpui::test]
fn a_refused_password_is_signed_in_again_from_the_accounts_row(cx: &mut TestAppContext) {
    let (b, vcx) = window(cx, store_with_mail(true), taking("right"));
    let space = mail_space(&b, vcx);
    refused(&b, vcx, baa_mail::testing::account(1, Some(space), "dan@fastmail.com"));
    let h = open_mail_settings(&b, vcx);
    let mut s = tall(h, cx);

    click(&mut s, "mail-account-sign-in");
    assert_eq!(again(h, &mut s), Some(AccountId(1)));
    assert!(drawn(&mut s, "mail-form:account") && drawn(&mut s, "mail-password"));
    for gone in ["mail-form:provider", "mail-form:where", "mail-name", "mail-address", "mail-imap-host"] {
        assert!(!drawn(&mut s, gone), "{gone}: the address and provider are fixed");
    }

    s.simulate_input("wrong");
    s.simulate_keystrokes("tab");
    s.simulate_input("er");
    assert_eq!(field_text(h, &mut s, MailField::Password), "wronger", "the keyboard starts in the password and Tab stays there");
    click(&mut s, "mail-add-account");
    wait_until(&mut s, "the trial ended", |s| !setup(h, s, |f| f.busy));
    assert_eq!(setup(h, &mut s, |f| (f.error.clone(), f.fault)), (Some(Error::SignIn.to_string()), Some(MailField::Password)));
    assert_eq!(again(h, &mut s), Some(AccountId(1)), "the form stays on the account");
    assert_eq!(status(&b, &mut s), Some(SyncState::SignInAgain));

    s.simulate_input("right");
    click(&mut s, "mail-add-account");
    wait_until(&mut s, "the form closed", |s| !setup(h, s, |f| f.open));
    wait_until(&mut s, "the account syncs", |s| status(&b, s) == Some(SyncState::Synced));
    assert!(!drawn(&mut s, "mail-account-sign-in"), "the row is back to normal");
    let accounts = mail(&b, &mut s).accounts(space);
    assert_eq!(accounts.iter().map(|a| a.id).collect::<Vec<_>>(), [AccountId(1)], "the same account, not a new one");
}

#[gpui::test]
fn the_rows_menu_signs_in_again_and_esc_closes_that_form(cx: &mut TestAppContext) {
    let (b, vcx) = window(cx, store_with_mail(true), taking("right"));
    let space = mail_space(&b, vcx);
    refused(&b, vcx, baa_mail::testing::account(1, Some(space), "dan@fastmail.com"));
    let h = open_mail_settings(&b, vcx);
    let mut s = tall(h, cx);
    b.read_with(&s, |b, _| b.host.menu_pick.set(Some(3)));
    right_click(&mut s, "mail-account:1");
    let labels: Vec<String> = b.read_with(&s, |b, _| {
        b.host.menus.borrow().last().unwrap().iter().filter_map(|i| match i {
            baa_web::MenuItem::Action { label, .. } => Some(label.clone()),
            _ => None,
        }).collect()
    });
    assert_eq!(labels, ["Copy Address", "Verification Codes", "Sign In Again…", "Remove Account…"]);
    assert_eq!(again(h, &mut s), Some(AccountId(1)));

    s.simulate_keystrokes("escape escape");
    assert!(!setup(h, &mut s, |f| f.open) && again(h, &mut s).is_none(), "Esc leaves the field, then closes the form");
    assert!(drawn(&mut s, "mail-account-sign-in"), "the account still asks");
}

#[gpui::test]
fn a_google_account_signs_in_again_only_as_its_own_address(cx: &mut TestAppContext) {
    let (b, vcx) = window(cx, store_with_mail(true), taking("token"));
    let space = mail_space(&b, vcx);
    let address = "dan@gmail.com";
    let gmail = Account { provider: Provider::Gmail, servers: Provider::Gmail.servers(address).unwrap(), sign_in: SignIn::Google, ..baa_mail::testing::account(1, Some(space), address) };
    refused(&b, vcx, gmail);
    let h = open_mail_settings(&b, vcx);
    let mut s = tall(h, cx);
    click(&mut s, "mail-account-sign-in");
    assert!(drawn(&mut s, "mail-google") && !drawn(&mut s, "mail-password"), "only Sign in with Google");

    let google = |s: &mut VisualTestContext, email: &'static str| {
        h.update(s, |v, _, cx| {
            v.mail_setup.google = Some(Ok(GoogleSignIn::fake(Tokens::fake("token", email))));
            cx.notify();
        })
        .unwrap();
        click(s, "mail-google");
        wait_until(s, "the sign-in ended", |s| !setup(h, s, |f| f.busy));
    };
    google(&mut s, "ola@gmail.com");
    assert_eq!(setup(h, &mut s, |f| f.error.clone()), Some(Error::WrongAccount(Some("ola@gmail.com".into())).to_string()));
    assert_eq!(again(h, &mut s), Some(AccountId(1)));
    assert_eq!(status(&b, &mut s), Some(SyncState::SignInAgain), "another mailbox's token was not kept");

    google(&mut s, "dan@gmail.com");
    assert!(!setup(h, &mut s, |f| f.open));
    wait_until(&mut s, "the account syncs", |s| status(&b, s) == Some(SyncState::Synced));
}

#[gpui::test]
fn an_incognito_space_offers_no_sign_in_again(cx: &mut TestAppContext) {
    let (b, vcx) = window(cx, store_with_mail(true), taking("right"));
    let space = mail_space(&b, vcx);
    refused(&b, vcx, baa_mail::testing::account(1, Some(space), "dan@fastmail.com"));
    b.update_in(vcx, |b, window, cx| {
        let id = b.session.add_ephemeral_space("Incognito", b.host.ephemeral_profile());
        b.activate_space(id, window, cx);
    });
    let h = open_mail_settings(&b, vcx);
    let mut s = tall(h, cx);
    assert!(drawn(&mut s, "mail-account:1") && !drawn(&mut s, "mail-account-sign-in"));
    b.update(&mut s, |b, cx| b.open_mail_sign_in(AccountId(1), cx));
    s.run_until_parked();
    assert!(!setup(h, &mut s, |f| f.open) && again(h, &mut s).is_none(), "no form either");
}

#[gpui::test]
fn add_account_is_a_page_of_provider_tiles_and_cancel_goes_back(cx: &mut TestAppContext) {
    let (b, vcx) = window(cx, store_with_mail(true), accepting());
    let h = open_mail_settings(&b, vcx);
    let mut s = tall(h, cx);
    click(&mut s, "mail-add");
    assert!(drawn(&mut s, "settings-back") && drawn(&mut s, "mail-form:provider") && !drawn(&mut s, "row:mail_images"));
    assert!(!drawn(&mut s, "mail-imap-host"));
    click(&mut s, "mail-provider:4");
    assert!(drawn(&mut s, "mail-imap-host"), "Other asks for its servers");
    click(&mut s, "mail-cancel");
    assert!(!setup(h, &mut s, |f| f.open), "the form closed");
    assert!(drawn(&mut s, "mail-add"), "back on the list");
}
