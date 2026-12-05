use super::*;
use crate::store::tests::{account, header, inbox, new, space, temp_dir};

/// Its accounts stay offline: these tests put mail straight into mail.db, and a sync
/// against a server that has none of it would take it out again.
fn memory() -> Mail {
    let connect: Connect = Box::new(|_, _| Err(Error::Offline));
    Mail::open_with(None, Box::new(MemorySecrets::default()), Box::new(|_| {}), connect).unwrap()
}

fn now() -> String {
    mail_parser::DateTime::from_timestamp(SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64).to_rfc822()
}

/// Delivers `raw` to account 1's inbox and keeps its body, as sync will.
fn deliver(mail: &Mail, uid: &str, raw: &[u8]) -> MessageId {
    let store = mail.store().unwrap();
    let folder = store.folder_by_role(AccountId(1), Role::Inbox).unwrap().unwrap().id;
    let end = raw.windows(4).position(|w| w == b"\r\n\r\n").map_or(raw.len(), |at| at + 4);
    let id = store.apply_changes(folder, &Changes { new: vec![new(uid, raw[..end].to_vec(), Flags::default())], ..Changes::default() }).unwrap()[0];
    store.put_body(id, raw).unwrap();
    id
}

fn with_account(space: MailSpace) -> Mail {
    let mail = memory();
    let store = mail.store().unwrap();
    store.put_account(&account(1, Some(space))).unwrap();
    inbox(store, AccountId(1));
    mail
}

#[test]
fn an_ephemeral_space_is_never_a_mail_space() {
    let mut session = baa_model::Session::first_run();
    let own = session.active_space().unwrap();
    assert_eq!(MailSpace::of(session.space(own).unwrap()).map(MailSpace::id), Some(own));
    let incognito = session.add_ephemeral_space("Incognito", baa_model::ProfileId(u64::MAX));
    assert_eq!(MailSpace::of(session.space(incognito).unwrap()), None);
}

#[test]
fn open_writes_nothing_until_something_is_kept_and_reads_are_empty_before() {
    fn shared<T: Send + Sync>() {}
    shared::<Mail>();

    let dir = temp_dir("open");
    let mail = Mail::open(&dir, Box::new(MemorySecrets::default()), Box::new(|_| panic!("nothing has happened"))).unwrap();
    assert!(!dir.exists(), "nothing on disk before anything is kept");
    let space = space(1);
    let view = mail.search(space, "invoice");
    assert_eq!(view, View { space, folder: None, account: None, filter: Filter::All, search: "invoice".into() });
    assert!(mail.accounts(space).is_empty() && mail.folders(space).is_empty() && mail.other_spaces(space).is_empty());
    assert!(mail.rows(&view, 0..50).is_empty() && mail.count(&view) == 0);
    assert!(mail.conversation(ThreadId(1)).is_empty() && matches!(mail.body(MessageId(1)), BodyState::Failed(_)));
    assert!(mail.codes(space, SystemTime::now()).is_empty() && mail.draft(DraftId(1)).is_none());
    assert!(mail.save_attachment(MessageId(1), 0, &dir).is_err() && mail.reply(MessageId(1), false).is_none());
    assert!(!dir.exists());

    let state = ViewState { scroll: 3, drafts: vec![DraftId(2)], ..ViewState::default() };
    mail.set_view_state(space, &state);
    assert!(dir.join("mail.db").exists());
    drop(mail);
    let again = Mail::open(&dir, Box::new(MemorySecrets::default()), Box::new(|_| {})).unwrap();
    assert_eq!(again.view_state(space), state, "kept across a restart");
    drop(again);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_view_state_written_before_the_preview_tab_loads_with_its_draft_in_front() {
    let old = r#"{"folder":9,"account":3,"selected":7,"drafts":[2,5],"front":5,"scroll":4}"#;
    let state: ViewState = serde_json::from_str(old).unwrap();
    assert_eq!(state.tab(), Tab::Draft(DraftId(5)));
    assert_eq!((state.selected, state.drafts.as_slice(), state.scroll), (Some(ThreadId(7)), &[DraftId(2), DraftId(5)][..], 4));
    assert_eq!(state.preview, Preview::Closed);
}

#[test]
fn the_preview_tab_stays_open_behind_another_and_folds_away_when_wide() {
    let mut state = ViewState { selected: Some(ThreadId(1)), ..ViewState::default() };
    state.set_tab(Tab::Preview);
    state.set_tab(Tab::Draft(DraftId(2)));
    assert_eq!((state.tab(), state.preview), (Tab::Draft(DraftId(2)), Preview::Open));
    state.set_tab(Tab::List);
    state.fit(false);
    assert_eq!((state.tab(), state.preview), (Tab::List, Preview::Open), "narrow keeps it");
    state.set_tab(Tab::Preview);
    state.fit(true);
    assert_eq!((state.tab(), state.preview, state.selected), (Tab::List, Preview::Closed, Some(ThreadId(1))));
}

#[test]
fn a_sender_trusted_for_images_stays_trusted_by_address_alone() {
    let mail = memory();
    assert!(!mail.trusts_images("news@shop.example"));
    mail.trust_images("News@Shop.example");
    assert!(mail.trusts_images("news@shop.example") && mail.trusts_images(" NEWS@shop.example"));
    assert!(!mail.trusts_images("other@shop.example") && !mail.trusts_images("shop.example"));

    let dir = temp_dir("images");
    let mail = Mail::open(&dir, Box::new(MemorySecrets::default()), Box::new(|_| {})).unwrap();
    assert!(!mail.trusts_images("news@shop.example"));
    assert!(!dir.exists(), "asking writes nothing");
    mail.trust_images("news@shop.example");
    drop(mail);
    let again = Mail::open(&dir, Box::new(MemorySecrets::default()), Box::new(|_| {})).unwrap();
    assert!(again.trusts_images("news@shop.example"), "kept across a restart");
    drop(again);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_account_s_codes_switch_turns_its_codes_off_and_on() {
    let home = space(1);
    // No server: a Fake one would list no folders, and a sync of that empties the inbox.
    let connect: Connect = Box::new(|_, _| Err(Error::Offline));
    let mail = Mail::open_with(None, Box::new(MemorySecrets::default()), Box::new(|_| {}), connect).unwrap();
    mail.store().unwrap().put_account(&account(1, Some(home))).unwrap();
    inbox(mail.store().unwrap(), AccountId(1));
    let raw = format!("From: no-reply@bank.example\r\nTo: dan1@example.com\r\nSubject: Sign in\r\nDate: {}\r\nMessage-ID: <c@x>\r\n\r\nYour verification code is 482913.\r\n", now());
    deliver(&mail, "1", raw.as_bytes());
    let earlier = SystemTime::now() - std::time::Duration::from_secs(60);
    assert_eq!(mail.codes(home, earlier).len(), 1);
    mail.set_codes(AccountId(1), false);
    assert!(!mail.accounts(home)[0].codes);
    assert!(mail.codes(home, earlier).is_empty());
    mail.set_codes(AccountId(1), true);
    assert_eq!(mail.codes(home, earlier).len(), 1);
    mail.set_codes(AccountId(9), false);
    assert_eq!(mail.accounts(home).len(), 1, "an unknown id is left alone");
}

#[test]
fn a_draft_is_kept_found_and_discarded() {
    let mail = with_account(space(1));
    let mut draft = Draft {
        id: None,
        from: AccountId(1),
        to: parse_addresses("Ola <ola@example.com>"),
        cc: Vec::new(),
        bcc: Vec::new(),
        subject: "Hei".into(),
        html: "<p>Hei</p>".into(),
        text: "Hei".into(),
        attachments: vec!["/tmp/a.pdf".into()],
        in_reply_to: None,
    };
    let id = mail.save_draft(&draft).unwrap();
    draft.id = Some(id);
    assert_eq!(mail.draft(id), Some(draft.clone()));
    draft.subject = "Hei igjen".into();
    assert_eq!(mail.save_draft(&draft).unwrap(), id, "saving again keeps its id");
    assert_eq!(mail.draft(id).unwrap().subject, "Hei igjen");
    mail.discard_draft(id);
    assert_eq!(mail.draft(id), None);
}

#[test]
fn a_reply_answers_the_message_and_its_bytes_thread() {
    let mail = with_account(space(1));
    let raw = [header("root@x", "Plans", "Sun, 1 Nov 2026 10:00:00 +0000", "References: <older@x>\r\nCc: dan1@example.com, kari@example.org\r\n"), b"See you.\r\n".to_vec()].concat();
    let id = deliver(&mail, "1", &raw);
    let reply = mail.reply(id, true).unwrap();
    assert_eq!((reply.subject.as_str(), reply.in_reply_to, reply.from), ("Re: Plans", Some(id), AccountId(1)));
    let emails = |list: &[Address]| list.iter().map(|a| a.email.clone()).collect::<Vec<_>>();
    assert_eq!((emails(&reply.to), emails(&reply.cc)), (vec!["ola@example.com".to_owned(), "dan@example.com".into()], vec!["kari@example.org".to_owned()]));
    assert!(reply.text.contains("> See you."));

    let (bytes, from, to) = compose::outgoing(mail.store().unwrap(), &reply, SystemTime::now()).unwrap();
    let sent = mail_parser::MessageParser::new().parse(&bytes).unwrap();
    assert_eq!(sent.in_reply_to().and_then(|l| l.first()), Some("root@x"));
    assert_eq!(sent.references().map(|l| l.iter().collect::<Vec<_>>()), Some(vec!["older@x", "root@x"]));
    assert_eq!((from.as_str(), to.len()), ("dan1@example.com", 3));
    assert_eq!(mail.forward(id).unwrap().subject, "Fwd: Plans");
}

#[test]
fn a_message_with_no_text_or_no_bytes_at_all_is_here_and_its_attachments_save() {
    let mail = with_account(space(1));
    let raw = mime::corpus().into_iter().find(|(n, _)| *n == "attachments-only.eml").unwrap().1;
    let id = deliver(&mail, "1", &raw);
    let BodyState::Here(body) = mail.body(id) else { panic!("{:?}", mail.body(id)) };
    assert_eq!((body.html.as_str(), body.attachments.len()), ("", 2));
    let dir = temp_dir("attachments-only");
    std::fs::create_dir_all(&dir).unwrap();
    assert_eq!(mail.save_attachment(id, body.attachments[0].part, &dir).unwrap(), dir.join("scan.pdf"));
    assert!(mail.reply(id, false).is_some() && mail.forward(id).is_some());

    let empty = deliver(&mail, "2", b"");
    assert_eq!(mail.store().unwrap().raw(empty).unwrap().as_deref(), Some(&b""[..]), "an empty message is kept as one");
    assert!(matches!(mail.body(empty), BodyState::Here(b) if b.html.is_empty() && b.attachments.is_empty()));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_saved_attachment_is_its_last_name_component_never_overwrites_and_is_quarantined() {
    let mail = with_account(space(1));
    let raw = b"From: a@example.com\r\nMessage-ID: <att@x>\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\nhi\r\n\
        --b\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=\"../../.ssh/authorized_keys\"\r\n\r\nkey\r\n--b--\r\n";
    let id = deliver(&mail, "1", raw);
    let body = mail.body(id).here().unwrap();
    assert_eq!(body.attachments.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["../../.ssh/authorized_keys"]);

    let dir = temp_dir("attachment");
    std::fs::create_dir_all(&dir).unwrap();
    let first = mail.save_attachment(id, 0, &dir).unwrap();
    assert_eq!(first, dir.join("authorized_keys"));
    let second = mail.save_attachment(id, 0, &dir).unwrap();
    assert_eq!(second, dir.join("authorized_keys (2)"));
    assert_eq!(std::fs::read(&first).unwrap(), b"key");
    let names: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(names.len(), 2, "nothing written outside, nothing replaced");
    #[cfg(target_os = "macos")]
    {
        let out = std::process::Command::new("/usr/bin/xattr").arg("-p").arg("com.apple.quarantine").arg(&first).output().unwrap();
        assert!(String::from_utf8_lossy(&out.stdout).contains(";baa;"), "quarantined");
    }
    assert!(mail.save_attachment(id, 5, &dir).is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_nameless_part_is_named_by_its_type_and_save_as_keeps_what_is_there() {
    let mail = with_account(space(1));
    let raw = b"From: a@example.com\r\nMessage-ID: <nameless@x>\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\nhi\r\n\
        --b\r\nContent-Type: text/calendar; method=REQUEST\r\nContent-Disposition: attachment\r\n\r\nBEGIN:VCALENDAR\r\n\
        --b\r\nContent-Type: application/x-unknown\r\nContent-Disposition: attachment\r\n\r\n??\r\n--b--\r\n";
    let id = deliver(&mail, "1", raw);
    let body = mail.body(id).here().unwrap();
    assert_eq!(body.attachments.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["attachment.ics", "attachment"]);

    let dir = temp_dir("save-as");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("Standup.ics"), b"mine").unwrap();
    let saved = mail.save_attachment_as(id, 0, &dir.join("Standup.ics")).unwrap();
    assert_eq!(saved, dir.join("Standup (2).ics"));
    assert_eq!(std::fs::read(dir.join("Standup.ics")).unwrap(), b"mine", "never replaced");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_forward_carries_the_attachments_as_private_copies_until_no_draft_holds_them() {
    use std::os::unix::fs::PermissionsExt;
    let raw = b"From: a@example.com\r\nMessage-ID: <fwd@x>\r\nSubject: Files\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\nhi\r\n\
        --b\r\nContent-Type: application/pdf\r\nContent-Disposition: attachment; filename=\"../../.ssh/report.pdf\"\r\n\r\npdf\r\n\
        --b\r\nContent-Type: application/pdf\r\nContent-Disposition: attachment; filename=\"report.pdf\"\r\n\r\nmore\r\n--b--\r\n";
    let in_memory = with_account(space(1));
    let id = deliver(&in_memory, "1", raw);
    assert!(in_memory.forward(id).unwrap().attachments.is_empty(), "nowhere to write in memory");

    let dir = temp_dir("forward");
    let offline: Connect = Box::new(|_, _| Err(Error::Offline));
    let mail = Mail::open_with(Some(&dir), Box::new(MemorySecrets::default()), Box::new(|_| {}), offline).unwrap();
    mail.store().unwrap().put_account(&account(1, Some(space(1)))).unwrap();
    inbox(mail.store().unwrap(), AccountId(1));
    let id = deliver(&mail, "1", raw);

    let draft = mail.forward(id).unwrap();
    let forwards = dir.join("forwards");
    let folder = draft.attachments[0].parent().unwrap().to_owned();
    assert_eq!(folder.parent(), Some(forwards.as_path()));
    assert_eq!(draft.attachments, [folder.join("report.pdf"), folder.join("report (2).pdf")]);
    assert_eq!(std::fs::read(&draft.attachments[1]).unwrap(), b"more");
    assert_eq!(std::fs::metadata(&folder).unwrap().permissions().mode() & 0o777, 0o700);

    let (bytes, _, _) = compose::outgoing(mail.store().unwrap(), &Draft { to: parse_addresses("o@example.com"), ..draft.clone() }, SystemTime::now()).unwrap();
    let sent = mail_parser::MessageParser::new().parse(&bytes).unwrap();
    let names: Vec<_> = sent.attachments().map(|a| a.attachment_name().unwrap().to_owned()).collect();
    assert_eq!(names, ["report.pdf", "report (2).pdf"]);

    mail.save_draft(&draft).unwrap();
    let unsaved = mail.forward(id).unwrap().attachments[0].parent().unwrap().to_owned();
    assert_ne!(unsaved, folder);
    drop(mail);
    let again = Mail::open_with(Some(&dir), Box::new(MemorySecrets::default()), Box::new(|_| {}), Box::new(|_, _| Err(Error::Offline))).unwrap();
    assert!(folder.exists(), "a saved draft attaches it");
    assert!(!unsaved.exists(), "no draft attaches it");
    drop(again);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn hostile_attachment_names_come_out_as_their_last_component() {
    for (sender, saved) in [
        ("../../.ssh/authorized_keys", "authorized_keys"),
        ("..\\..\\evil.bat", "evil.bat"),
        ("nul\0.txt", "nul.txt"),
        (".hidden", "hidden"),
        ("..", "attachment"),
        ("a/b/", "attachment"),
        ("report:2026.pdf", "report_2026.pdf"),
        ("", "attachment"),
    ] {
        assert_eq!(mime::file_name(sender), saved, "{sender:?}");
    }
    assert!(mime::file_name(&"é".repeat(300)).len() <= 200);
}

#[test]
fn codes_come_from_new_mail_of_the_spaces_accounts_and_the_origin_bound_line_wins() {
    let home = space(1);
    let mail = with_account(home);
    let date = now();
    let bound = format!("From: Bank <no-reply@bank.example>\r\nSubject: Sign in\r\nDate: {date}\r\nMessage-ID: <b@x>\r\n\r\nYour verification code is 111111.\r\n\r\n@login.bank.example #222222\r\n");
    let header_code = format!("From: shop@shop.example\r\nSubject: Hi\r\nDate: {date}\r\nOTP-Token: 333333\r\nMessage-ID: <s@x>\r\n\r\nYour verification code is 444444.\r\n");
    let old = "From: old@old.example\r\nSubject: Your verification code is 555555\r\nDate: Sun, 1 Nov 2026 10:00:00 +0000\r\nMessage-ID: <o@x>\r\n\r\n.\r\n";
    let no_code = format!("From: ola@example.com\r\nSubject: Lunch\r\nDate: {date}\r\nMessage-ID: <l@x>\r\n\r\nSee you in 2026.\r\n");
    deliver(&mail, "1", bound.as_bytes());
    deliver(&mail, "2", header_code.as_bytes());
    deliver(&mail, "3", old.as_bytes());
    deliver(&mail, "4", no_code.as_bytes());

    let earlier = SystemTime::now() - std::time::Duration::from_secs(60);
    let codes = mail.codes(home, earlier);
    let got: Vec<(&str, &str, Option<&str>)> = codes.iter().map(|c| (c.code.as_str(), c.sender.as_str(), c.bound_host.as_deref())).collect();
    assert_eq!(got.len(), 2);
    assert!(got.contains(&("222222", "no-reply@bank.example", Some("login.bank.example"))));
    assert!(got.contains(&("333333", "shop@shop.example", None)));
    assert!(codes.iter().all(|c| c.account == AccountId(1) && !c.dmarc_failed));
    assert!(mail.codes(home, SystemTime::now() + std::time::Duration::from_secs(60)).is_empty(), "nothing before `since`");
    assert!(mail.codes(space(2), earlier).is_empty(), "another Space's account");

    let store = mail.store().unwrap();
    store.put_account(&Account { codes: false, ..account(1, Some(home)) }).unwrap();
    assert!(mail.codes(home, earlier).is_empty(), "the account's switch is off");
}

#[test]
fn a_code_is_offered_only_where_its_sender_or_bound_host_matches_and_never_after_a_dmarc_failure() {
    // The engine's registrable domain, for these hosts.
    let site_of = |host: &str| host.rsplitn(3, '.').take(2).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join(".");
    let code = |sender: &str, bound: Option<&str>, dmarc_failed| Code {
        code: "123456".into(),
        sender: sender.into(),
        account: AccountId(1),
        bound_host: bound.map(str::to_owned),
        dmarc_failed,
    };
    assert!(code("no-reply@accounts.bank.example", None, false).offered_on("bank.example", &site_of));
    assert!(!code("no-reply@bank-example.evil", None, false).offered_on("bank.example", &site_of), "another site");
    assert!(!code("no-reply@bank.example.evil.example", None, false).offered_on("bank.example", &site_of));
    assert!(code("account-security-noreply@accountprotection.microsoft.com", None, false).offered_on("live.com", &site_of), "an alias");
    assert!(!code("x@live.com", None, false).offered_on("microsoft.com", &site_of), "an alias goes one way");
    assert!(!code("no-reply@bank.example", None, true).offered_on("bank.example", &site_of), "DMARC failed");
    assert!(code("x@mailer.example", Some("login.bank.example"), false).offered_on("bank.example", &site_of), "the bound host decides");
    assert!(!code("x@bank.example", Some("other.example"), false).offered_on("bank.example", &site_of));
    assert!(!code("not an address", None, false).offered_on("bank.example", &site_of));
    assert!(!code("x@", None, false).offered_on("", &site_of));
}

#[test]
fn the_corpus_under_mutation_never_panics_the_code_path() {
    for (_, raw) in mime::corpus() {
        for seed in 0..200 {
            let raw = mime::mutate(&raw, seed);
            let text = mime::plain_text(&raw);
            let token = mime::header_text(&raw, "OTP-Token");
            let e = mime::envelope(&raw);
            let _ = codes::extract(&e.subject, &text, token.as_deref());
        }
    }
}

fn two_in_the_inbox() -> (Mail, View) {
    let mail = with_account(space(1));
    deliver(&mail, "1", &[header("a@x", "One", "Sun, 1 Nov 2026 10:00:00 +0000", ""), b"Hi\r\n".to_vec()].concat());
    deliver(&mail, "2", &[header("b@x", "Two", "Sun, 1 Nov 2026 11:00:00 +0000", ""), b"Hi\r\n".to_vec()].concat());
    (mail, View { space: space(1), folder: None, account: None, filter: Filter::All, search: String::new() })
}

#[test]
fn a_held_conversation_leaves_every_list_until_released_and_only_the_first_release_counts() {
    let (mail, view) = two_in_the_inbox();
    let rows = mail.rows(&view, 0..2);
    let hold = mail.hold(&[rows[0].thread]);
    assert_eq!((mail.count(&view), mail.unread(&view)), (1, 1));
    assert_eq!((mail.position(&view, rows[0].thread), mail.position(&view, rows[1].thread)), (None, Some(0)));
    assert_eq!(mail.rows(&view, 0..2), vec![rows[1].clone()]);
    assert!(mail.release(&[rows[0].thread], hold), "an Undo puts it back");
    assert!(!mail.release(&[rows[0].thread], hold), "the action it cancelled finds it gone");
    assert_eq!(mail.rows(&view, 0..2), rows);
}

#[test]
fn a_held_list_is_filtered_once_until_the_list_or_the_hold_changes() {
    let (mail, view) = two_in_the_inbox();
    let rows = mail.rows(&view, 0..2);
    let hold = mail.hold(&[rows[0].thread]);
    let first = mail.listed(&view);
    assert!(Arc::ptr_eq(&first, &mail.listed(&view)), "a second read copies nothing");

    deliver(&mail, "3", &[header("c@x", "Three", "Sun, 1 Nov 2026 12:00:00 +0000", ""), b"Hi\r\n".to_vec()].concat());
    assert_eq!(mail.count(&view), 2, "new mail shows, the held one still does not");
    mail.release(&[rows[0].thread], hold);
    assert_eq!(mail.count(&view), 3);
}

#[test]
fn a_release_is_only_for_its_own_hold() {
    let (mail, view) = two_in_the_inbox();
    let thread = mail.rows(&view, 0..1)[0].thread;
    let first = mail.hold(&[thread]);
    assert!(mail.release(&[thread], first), "Undo");
    let second = mail.hold(&[thread]);
    assert!(!mail.release(&[thread], first), "the first action's timer finds its hold gone");
    assert_eq!(mail.count(&view), 1, "and leaves the second hold alone");
    assert!(mail.release(&[thread], second));
    assert_eq!(mail.count(&view), 2);
}

#[test]
fn read_all_reads_every_unread_conversation_of_the_view() {
    let (mail, view) = two_in_the_inbox();
    assert_eq!(mail.unread(&view), 2);
    mail.read_all(&view);
    assert_eq!(mail.unread(&view), 0);
}

const DOT: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

#[test]
fn a_draft_with_pictures_reopens_as_it_was_and_sends_them_as_inline_parts() {
    let mail = with_account(space(1));
    let html = format!("<h2>Hi</h2><p><img src=\"data:image/png;base64,{DOT}\" alt=\"dot\" width=\"1\" height=\"1\"></p>");
    let draft = Draft { to: parse_addresses("ola@example.com"), html: html.clone(), ..Draft::new(AccountId(1)) };
    let size = mail.outgoing_size(&draft).unwrap();
    let id = mail.save_draft(&draft).unwrap();
    assert_eq!(mail.draft(id).unwrap().html, html, "the editor gets its data: pictures back");
    mail.send(id);
    let queued = mail.store().unwrap().outbox(AccountId(1)).unwrap();
    let raw = &queued[0].raw;
    assert!(size >= raw.len() as u64);
    let sent = mail_parser::MessageParser::new().parse(raw).unwrap();
    let picture = sent.parts().find(|p| p.content_id().is_some()).unwrap();
    assert_eq!(picture.decoded().as_ref(), base64::Engine::decode(&base64::engine::general_purpose::STANDARD, DOT).unwrap().as_slice());
    assert!(sent.body_html(0).unwrap().contains(&format!("src=\"cid:{}\"", picture.content_id().unwrap())));
    assert!(mime::body(raw).html.contains(&format!("data:image/png;base64,{DOT}")), "and the sent copy reads back with it");
}

#[test]
fn a_reply_to_mail_with_a_cid_picture_quotes_it_and_sends_it_again() {
    let mail = with_account(space(1));
    let raw = [
        header("pic@x", "Logo", "Sun, 1 Nov 2026 10:00:00 +0000", "MIME-Version: 1.0\r\nContent-Type: multipart/related; boundary=r\r\n"),
        format!(
            "--r\r\nContent-Type: text/html\r\n\r\n<p>Our logo: <img src=\"cid:logo@x\" alt=\"logo\"></p>\r\n\
             --r\r\nContent-Type: image/png\r\nContent-ID: <logo@x>\r\nContent-Transfer-Encoding: base64\r\n\r\n{DOT}\r\n--r--\r\n"
        )
        .into_bytes(),
    ]
    .concat();
    let id = deliver(&mail, "1", &raw);
    for draft in [mail.reply(id, false).unwrap(), mail.forward(id).unwrap()] {
        assert!(draft.html.contains(&format!("data:image/png;base64,{DOT}")), "{}", draft.html);
        let (bytes, _, _) = compose::outgoing(mail.store().unwrap(), &Draft { to: parse_addresses("o@example.com"), ..draft }, SystemTime::now()).unwrap();
        let sent = mail_parser::MessageParser::new().parse(&bytes).unwrap();
        let cid = sent.parts().find_map(|p| p.content_id().map(str::to_owned)).expect("the picture is a part again");
        assert!(sent.body_html(0).unwrap().contains(&format!("cid:{cid}")));
        assert!(sent.body_text(0).unwrap().contains("Our logo: [logo]"));
    }
}

#[test]
fn the_outgoing_size_writes_nothing() {
    let dir = temp_dir("outgoing-size");
    let mail = Mail::open(&dir, Box::new(MemorySecrets::default()), Box::new(|_| {})).unwrap();
    let draft = Draft { html: format!("<img src=\"data:image/png;base64,{DOT}\">"), ..Draft::new(AccountId(1)) };
    assert!(mail.outgoing_size(&draft).unwrap() > 0);
    assert!(!dir.exists());
}
