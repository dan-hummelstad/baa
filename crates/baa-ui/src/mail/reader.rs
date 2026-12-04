//! The selected conversation: the reading pane beside the list in a wide mail view, the
//! preview tab in a narrow one (mocks A2/B2, right; WP-I). A message's HTML reaches Chromium only as a
//! message document (PLAN-mail.md §6), made afresh for each message and again when the user
//! allows its remote images: a document's policy is fixed when it is made.

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use baa_mail::{AccountId, Action, Address, Attachment, BodyState, Draft, Message, MessageId, SyncState, Tab, ThreadId};
use baa_model::{now, DownloadRecord, RemoteImages};
use baa_web::{DocumentKind, PageEvent, PageHandle, WebHost};
use gpui::{div, prelude::*, px, Animation, AnimationExt, AnyElement, ClipboardItem, Context, Div, Entity, Hsla, SharedString, Subscription, Transformation, Window};

use super::Field;
use crate::{
    browser::{feel, menus::MenuEntry, plain_text, Browser, MenuKind},
    controls::{view_state, Look, State},
    icons::icon,
    input::TextField,
    prompts::ACTIVATION_DELAY,
    theme::{ascii, fade, mix, r, surface, Theme},
};

/// How long a dangerous attachment's "Save anyway" waits for its second press.
pub(crate) const ARMED_FOR: Duration = Duration::from_secs(6);
const EARLIER_ROW: f32 = 28.;

/// The conversation on screen and its newest message's page.
pub(crate) struct Reader<H: WebHost> {
    pub(crate) thread: ThreadId,
    /// Oldest first.
    pub(crate) messages: Vec<Message>,
    /// The message the page shows: the newest, or an earlier one picked from the list under it.
    pub(crate) shown: MessageId,
    pub(crate) body: BodyState,
    pub(crate) page: Option<Entity<H::Page>>,
    /// The page was made with remote images allowed.
    pub(crate) remote_images: bool,
    /// Where the link under the pointer goes, as the page says: shown, never loaded.
    pub(crate) target: String,
    pub(crate) earlier_open: bool,
    pub(crate) recipients_open: bool,
    /// A dangerous attachment's Save was pressed once, then: the next press saves it, once
    /// [`ACTIVATION_DELAY`] has passed (a double-click is not two decisions) and before
    /// [`ARMED_FOR`] has.
    pub(crate) save_anyway: Option<(usize, Instant)>,
    /// Attachments saved while this conversation showed, and where.
    pub(crate) saved: Vec<(MessageId, usize, PathBuf)>,
    pub(crate) reply: TextField,
    _page: Option<Subscription>,
}

impl<H: WebHost> Reader<H> {
    pub(crate) fn message(&self) -> Option<&Message> {
        self.messages.iter().find(|m| m.id == self.shown)
    }

    fn saved_at(&self, part: usize) -> Option<&PathBuf> {
        self.saved.iter().find(|(m, p, _)| *m == self.shown && *p == part).map(|(.., path)| path)
    }

    fn attachment(&self, part: usize) -> Option<&Attachment> {
        match &self.body {
            BodyState::Here(body) => body.attachments.iter().find(|a| a.part == part),
            _ => None,
        }
    }
}

/// What a right-click in the reading pane is on.
#[derive(Clone)]
pub(crate) enum ReaderMenu {
    Person(Address),
    Subject,
    Attachment(usize),
    Message(MessageId),
}

fn sender(a: &Address) -> String {
    if a.name.is_empty() { a.email.clone() } else { a.name.clone() }
}

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('\n', "<br>")
}

fn people(list: &[Address]) -> String {
    list.iter().map(|a| a.email.as_str()).collect::<Vec<_>>().join(", ")
}

/// "Tuesday 3 December 2026 at 14:05" on the local clock.
fn full_date(secs: u64) -> String {
    const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    let t = secs as libc::time_t;
    // SAFETY: `localtime_r` only writes the `tm` it is given, which is zeroed and ours.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&t, &mut tm) }.is_null() {
        return String::new();
    }
    let (day, month) = (DAYS[tm.tm_wday.rem_euclid(7) as usize], MONTHS[tm.tm_mon.rem_euclid(12) as usize]);
    format!("{day} {} {month} {} at {:02}:{:02}", tm.tm_mday, 1900 + tm.tm_year, tm.tm_hour, tm.tm_min)
}

/// The sender's name made safe to show, split so the extension is never what gets cut:
/// "a-very-long-na… .exe".
pub(crate) fn shown_name(name: &str) -> (String, String) {
    let name = plain_text(name);
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.is_empty() && ext.len() <= 10 => (stem.to_owned(), format!(".{ext}")),
        _ => (name, String::new()),
    }
}

fn attachment_icon(a: &Attachment) -> &'static str {
    let ext = a.name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    let (kind, sub) = a.mime.split_once('/').unwrap_or((&a.mime, ""));
    match (kind, sub, ext.as_str()) {
        _ if a.dangerous => "triangle-alert",
        ("image", ..) => "file-image",
        ("audio", ..) => "file-music",
        ("video", ..) => "file-video-camera",
        (_, "calendar", _) | (.., "ics") => "calendar",
        (_, "vcard", _) | (.., "vcf") => "user",
        ("message", ..) | (.., "eml") => "mail",
        (_, "zip" | "gzip" | "x-tar" | "x-7z-compressed", _) | (.., "zip" | "gz" | "tar" | "7z") => "file-archive",
        (_, "csv", _) | (.., "csv" | "xls" | "xlsx" | "numbers") => "file-spreadsheet",
        (_, "pdf", _) | ("text", ..) | (.., "doc" | "docx" | "pages" | "rtf" | "txt") => "file-text",
        _ => "file",
    }
}

fn entry<H: WebHost>(label: impl Into<String>, run: impl Fn(&mut Browser<H>, &mut Window, &mut Context<Browser<H>>) + 'static) -> MenuEntry<H> {
    MenuEntry::Item { label: label.into(), checked: false, enabled: true, run: Box::new(run) }
}

fn copy<H: WebHost>(label: &str, text: String) -> MenuEntry<H> {
    entry(label, move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.clone())))
}

/// Plays a short fade once per `id`, or nothing under reduce motion.
fn fade_in(el: Div, id: (&'static str, u64), ms: u64, cx: &gpui::App) -> AnyElement {
    if cx.reduce_motion() {
        return el.into_any_element();
    }
    el.with_animation(id, Animation::new(Duration::from_millis(ms)).with_easing(gpui::ease_out_quint()), |d, t| d.opacity(t)).into_any_element()
}

impl<H: WebHost> Browser<H> {
    fn reader_mut(&mut self) -> Option<&mut Reader<H>> {
        self.mail.as_mut()?.reader.as_mut()
    }

    /// A row of the list was picked: it shows beside the list when the mail view is wide, else
    /// in the preview tab, which it opens or takes over, in front.
    pub(crate) fn select_thread(&mut self, thread: ThreadId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mail) = &mut self.mail else { return };
        let tab = if mail.wide() { Tab::List } else { Tab::Preview };
        mail.state.set_tab(tab);
        self.show_thread(thread, window, cx);
    }

    /// The conversation, its newest message in a new page, and what was unread in it read now.
    pub(crate) fn show_thread(&mut self, thread: ThreadId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mail) = &mut self.mail else { return };
        let messages = mail.mail.conversation(thread);
        let Some(newest) = messages.last().map(|m| m.id) else {
            mail.drop_reader();
            mail.save_view();
            self.show_mail_documents(cx);
            return cx.notify();
        };
        let unread: Vec<MessageId> = messages.iter().filter(|m| m.unread).map(|m| m.id).collect();
        if !unread.is_empty() {
            mail.mail.act(&unread, Action::Read(true));
        }
        mail.state.selected = Some(thread);
        mail.save_view();
        mail.reader = Some(Reader {
            thread,
            messages: mail.mail.conversation(thread),
            shown: newest,
            body: BodyState::Loading,
            page: None,
            remote_images: false,
            target: String::new(),
            earlier_open: false,
            recipients_open: false,
            save_anyway: None,
            saved: Vec::new(),
            reply: TextField::default(),
            _page: None,
        });
        self.show_message(newest, false, None, window, cx);
    }

    /// Message `id` of the conversation in the page; `remote_images` once the user allowed them.
    /// `body` when the caller has just read it, so the message is not parsed twice.
    fn show_message(&mut self, id: MessageId, remote_images: bool, body: Option<BodyState>, window: &mut Window, cx: &mut Context<Self>) {
        let profile = self.active_space().map(|s| s.profile);
        let setting = self.settings.mail.remote_images;
        let Some(mail) = &mut self.mail else { return };
        let Some(reader) = &mut mail.reader else { return };
        reader.shown = id;
        reader.target.clear();
        reader.save_anyway = None;
        reader.recipients_open = false;
        reader.body = body.unwrap_or_else(|| mail.mail.body(id));
        let from = reader.message().map(|m| m.from.email.clone()).unwrap_or_default();
        let remote_images = match setting {
            RemoteImages::Never => false,
            RemoteImages::Always => true,
            RemoteImages::Ask => remote_images || mail.mail.trusts_images(&from),
        };
        reader.remote_images = remote_images;
        reader.page = None;
        reader._page = None;
        // A message with no text gets no page: the pane says so, and its attachments stay.
        let html = match &reader.body {
            BodyState::Here(body) if !body.html.is_empty() => Some(&body.html),
            _ => None,
        };
        if let (Some(html), Some(profile)) = (html, profile) {
            let page = self.host.create_document(profile, DocumentKind::Message { remote_images }, window, cx);
            page.read(cx).set_document(html);
            let sub = cx.subscribe_in(&page, window, |this, _, event, window, cx| this.on_message_page_event(event, window, cx));
            if let Some(reader) = self.reader_mut() {
                reader.page = Some(page);
                reader._page = Some(sub);
            }
        }
        self.show_mail_documents(cx);
        cx.notify();
    }

    /// Mail changed, or an account went on- or offline: the conversation may have grown, and
    /// a body asked for may be here, have failed, or wait for the connection.
    pub(crate) fn refresh_reader(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mail) = &mut self.mail else { return };
        let Some(reader) = &mut mail.reader else { return };
        let messages = mail.mail.conversation(reader.thread);
        if messages.is_empty() {
            mail.drop_reader();
            mail.save_view();
            return self.show_mail_documents(cx);
        }
        reader.messages = messages;
        if matches!(reader.body, BodyState::Here(_)) {
            return;
        }
        match mail.mail.body(reader.shown) {
            state @ BodyState::Here(_) => {
                let (shown, remote) = (reader.shown, reader.remote_images);
                self.show_message(shown, remote, Some(state), window, cx);
            }
            state => {
                reader.body = state;
                cx.notify();
            }
        }
    }

    pub(crate) fn retry_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mail) = &self.mail else { return };
        let Some(reader) = &mail.reader else { return };
        let (shown, remote) = (reader.shown, reader.remote_images);
        mail.mail.retry_body(shown);
        self.show_message(shown, remote, None, window, cx);
    }

    /// From the message's page. A link opens only through the engine's own new tab, adopted
    /// as any page's open request is: baa never loads a URL that came from mail.
    fn on_message_page_event(&mut self, event: &PageEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(space) = self.session.active_space() else { return };
        match event {
            PageEvent::OpenRequested { url, background: true, .. } => {
                self.open_background_tab(space, url);
                self.cue_new_tab(cx);
                self.sync(window, cx);
            }
            PageEvent::OpenRequested { url, .. } => self.open_supplied_in(space, url, window, cx),
            PageEvent::TargetUrl(url) => self.set_link_target(url.clone(), cx),
            _ => {}
        }
    }

    fn set_link_target(&mut self, url: String, cx: &mut Context<Self>) {
        if let Some(reader) = self.reader_mut().filter(|r| r.target != url) {
            reader.target = url;
            cx.notify();
        }
    }

    /// "Load images": this message only, in a new document.
    pub(crate) fn load_images(&mut self, always: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(reader) = self.mail.as_ref().and_then(|m| m.reader.as_ref()) else { return };
        let (shown, body) = (reader.shown, reader.body.clone());
        if always {
            if let (Some(mail), Some(from)) = (&self.mail, reader.message().map(|m| m.from.email.clone())) {
                mail.mail.trust_images(&from);
            }
        }
        self.show_message(shown, true, Some(body), window, cx);
    }

    fn download_dir(&self) -> Option<PathBuf> {
        self.settings.web.download_dir.clone().or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Downloads")))
    }

    /// The attachment goes to the download folder and into the Library as a download does. A
    /// dangerous one takes a second press, as the download tray asks.
    pub(crate) fn save_attachment(&mut self, part: usize, window: &mut Window, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let Some(reader) = self.reader_mut() else { return };
        let Some(att) = reader.attachment(part).cloned() else { return };
        if att.dangerous {
            match reader.save_anyway {
                Some((armed, at)) if armed == part && now.duration_since(at) >= ACTIVATION_DELAY => {}
                Some((armed, _)) if armed == part => return,
                _ => {
                    reader.save_anyway = Some((part, now));
                    self.disarm_later(part, now, cx);
                    return cx.notify();
                }
            }
        }
        reader.save_anyway = None;
        let of = reader.shown;
        let (Some(dir), Some(mail)) = (self.download_dir(), self.mail.as_ref().map(|m| m.mail.clone())) else { return };
        let saved = mail.save_attachment(of, part, &dir);
        if let Some(path) = self.saved_attachment(of, part, att.size, saved, Some(window), cx) {
            self.toast_saved(format!("Saved {}", path.file_name().unwrap_or_default().to_string_lossy()), path, cx);
        }
    }

    fn disarm_later(&self, part: usize, at: Instant, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(ARMED_FOR).await;
            let _ = this.update(cx, |b, cx| {
                if let Some(reader) = b.reader_mut().filter(|r| r.save_anyway == Some((part, at))) {
                    reader.save_anyway = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Every attachment of the message not saved yet, except the dangerous ones: each of
    /// those takes its own two presses.
    pub(crate) fn save_all_attachments(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(reader) = self.mail.as_ref().and_then(|m| m.reader.as_ref()) else { return };
        let BodyState::Here(body) = &reader.body else { return };
        let of = reader.shown;
        let todo: Vec<(usize, u64)> = body.attachments.iter().filter(|a| !a.dangerous && reader.saved_at(a.part).is_none()).map(|a| (a.part, a.size)).collect();
        let risky = body.attachments.iter().filter(|a| a.dangerous && reader.saved_at(a.part).is_none()).count();
        let (Some(dir), Some(mail)) = (self.download_dir(), self.mail.as_ref().map(|m| m.mail.clone())) else { return };
        let mut first = None;
        let mut n = 0;
        for (part, size) in todo {
            let saved = mail.save_attachment(of, part, &dir);
            if let Some(path) = self.saved_attachment(of, part, size, saved, None, cx) {
                first.get_or_insert(path);
                n += 1;
            }
        }
        let Some(first) = first else { return };
        self.toss_download(window, cx);
        let mut text = format!("Saved {n} attachment{}", if n == 1 { "" } else { "s" });
        if risky > 0 {
            text.push_str(if risky == 1 { ". The one that may harm your computer was not saved" } else { ". The ones that may harm your computer were not saved" });
        }
        self.toast_saved(text, first, cx);
    }

    /// Save As…: a save panel opening on the download folder, with the sender's name made safe.
    /// Not offered for a dangerous attachment, which saves only through its two presses.
    pub(crate) fn save_attachment_as(&mut self, part: usize, cx: &mut Context<Self>) {
        let Some(reader) = self.mail.as_ref().and_then(|m| m.reader.as_ref()) else { return };
        let Some(att) = reader.attachment(part).filter(|a| !a.dangerous).cloned() else { return };
        let (of, Some(dir)) = (reader.shown, self.download_dir()) else { return };
        let picked = cx.prompt_for_new_path(&dir, Some(&baa_mail::file_name(&att.name)));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = picked.await else { return };
            let _ = this.update(cx, |b, cx| {
                let Some(mail) = b.mail.as_ref().map(|m| m.mail.clone()) else { return };
                let saved = mail.save_attachment_as(of, part, &path);
                if let Some(path) = b.saved_attachment(of, part, att.size, saved, None, cx) {
                    b.toast_saved(format!("Saved {}", path.file_name().unwrap_or_default().to_string_lossy()), path, cx);
                }
            });
        })
        .detach();
    }

    /// Records a save as a download (the Library lists it) and on the attachment's card;
    /// `window` throws it to the Library as a download is.
    fn saved_attachment(&mut self, of: MessageId, part: usize, size: u64, saved: baa_mail::Result<PathBuf>, window: Option<&mut Window>, cx: &mut Context<Self>) -> Option<PathBuf> {
        let path = match saved {
            Ok(path) => path,
            Err(e) => {
                self.show_toast(e.to_string(), cx);
                return None;
            }
        };
        let record = DownloadRecord { path: path.display().to_string(), url: String::new(), bytes: size as i64, finished_at: now() as i64 };
        if let Some(Err(e)) = self.store().map(|s| s.record_download(&record)) {
            log::error!("saving download: {e}");
        }
        self.saved_downloads.retain(|s| s.path != record.path);
        self.saved_downloads.insert(0, record);
        if let Some(reader) = self.reader_mut() {
            reader.saved.retain(|(m, p, _)| !(*m == of && *p == part));
            reader.saved.push((of, part, path.clone()));
        }
        if let Some(window) = window {
            self.toss_download(window, cx);
        }
        cx.notify();
        Some(path)
    }

    fn toast_saved(&mut self, text: String, path: PathBuf, cx: &mut Context<Self>) {
        self.show_toast_action(text, "Show in Finder", move |_, _, cx| cx.reveal_path(&path), cx);
    }

    pub(crate) fn reply_to_selected(&mut self, all: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.quick_reply_draft(all) else { return };
        // The hidden strip would keep the keyboard otherwise.
        if self.quick_reply_has_keyboard(window) {
            self.leave_mail_field(window, cx);
        }
        self.open_draft(draft, window, cx);
        self.clear_quick_reply();
    }

    pub(crate) fn quick_reply_has_keyboard(&self, window: &Window) -> bool {
        self.mail.as_ref().is_some_and(|m| m.field == Field::Reply && m.field_focus.is_focused(window))
    }

    fn quick_reply_draft(&self, all: bool) -> Option<Draft> {
        let mail = self.mail.as_ref()?;
        let reader = mail.reader.as_ref()?;
        let mut draft = mail.mail.reply(reader.shown, all)?;
        let typed = &reader.reply.text;
        if !typed.trim().is_empty() {
            draft.html = format!("<div>{}</div>{}", escape_html(typed), draft.html);
            draft.text = format!("{typed}{}", draft.text);
        }
        Some(draft)
    }

    fn clear_quick_reply(&mut self) {
        if let Some(reader) = self.reader_mut() {
            reader.reply = TextField::default();
        }
    }

    pub(crate) fn send_quick_reply(&mut self, cx: &mut Context<Self>) {
        if self.mail.as_ref().and_then(|m| m.reader.as_ref()).is_none_or(|r| r.reply.text.trim().is_empty()) {
            return;
        }
        let (Some(draft), Some(mail)) = (self.quick_reply_draft(false), self.mail.as_ref().map(|m| m.mail.clone())) else { return };
        match mail.save_draft(&draft) {
            Ok(id) => {
                mail.send(id);
                self.clear_quick_reply();
                self.show_toast("Sending…", cx);
            }
            Err(_) => self.show_toast("Could not save the reply.", cx),
        }
        cx.notify();
    }

    pub(crate) fn forward_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mail) = &self.mail else { return };
        let Some(draft) = mail.reader.as_ref().and_then(|r| mail.mail.forward(r.shown)) else { return };
        self.open_draft(draft, window, cx);
    }

    /// A new message to `to`, from the account the message came to: the address is typed into
    /// the draft, nothing is looked up.
    fn new_message_to(&mut self, to: Address, from: AccountId, window: &mut Window, cx: &mut Context<Self>) {
        let draft = Draft {
            id: None,
            from,
            to: vec![to],
            cc: Vec::new(),
            bcc: Vec::new(),
            subject: String::new(),
            html: String::new(),
            text: String::new(),
            attachments: Vec::new(),
            in_reply_to: None,
        };
        self.open_draft(draft, window, cx);
        self.focus_mail_field(Field::Subject, window, cx);
    }

    /// ⌫ and the command row's Delete, Archive, Move, Flag and Read act on the whole conversation.
    /// One that takes it out of the list closes its preview tab, which shows the list again.
    pub(crate) fn act_on_selected(&mut self, action: Action, cx: &mut Context<Self>) {
        let Some(mail) = &mut self.mail else { return };
        let Some(reader) = &mail.reader else { return };
        let ids: Vec<MessageId> = reader.messages.iter().map(|m| m.id).collect();
        mail.mail.act(&ids, action);
        if matches!(action, Action::Read(_) | Action::Flag(_)) {
            let thread = reader.thread;
            if let Some(reader) = &mut mail.reader {
                reader.messages = mail.mail.conversation(thread);
            }
        } else {
            mail.drop_reader();
            mail.save_view();
            self.show_mail_documents(cx);
        }
        cx.notify();
    }

    pub(crate) fn delete_selected(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.act_on_selected(Action::Delete, cx);
    }

    pub(crate) fn reader_menu(&self, menu: &ReaderMenu) -> Vec<MenuEntry<H>> {
        let Some(reader) = self.mail.as_ref().and_then(|m| m.reader.as_ref()) else { return Vec::new() };
        let Some(message) = reader.message() else { return Vec::new() };
        match menu {
            ReaderMenu::Person(a) => {
                let mut items = vec![copy("Copy Address", a.email.clone())];
                if !a.name.is_empty() {
                    items.push(copy("Copy Name and Address", format!("{} <{}>", a.name, a.email)));
                }
                let (to, from) = (a.clone(), message.account);
                items.push(MenuEntry::Separator);
                items.push(entry(format!("New Message to {}", a.email), move |this, window, cx| this.new_message_to(to.clone(), from, window, cx)));
                items
            }
            ReaderMenu::Subject => vec![copy("Copy Subject", message.subject.clone())],
            &ReaderMenu::Attachment(part) => {
                let Some(att) = reader.attachment(part) else { return Vec::new() };
                let mut items = Vec::new();
                match reader.saved_at(part).cloned() {
                    Some(path) => items.push(entry("Show in Finder", move |_, _, cx| cx.reveal_path(&path))),
                    None => {
                        let armed = reader.save_anyway.is_some_and(|(p, _)| p == part);
                        items.push(entry(if armed { "Save Anyway" } else { "Save" }, move |this, window, cx| this.save_attachment(part, window, cx)));
                        if !att.dangerous {
                            items.push(entry("Save As…", move |this, _, cx| this.save_attachment_as(part, cx)));
                        }
                    }
                }
                items.push(MenuEntry::Separator);
                items.push(copy("Copy Name", plain_text(&att.name)));
                items
            }
            &ReaderMenu::Message(id) => {
                let Some(m) = reader.messages.iter().find(|m| m.id == id) else { return Vec::new() };
                let show = entry("Show Message", move |this, window, cx| this.show_message(id, false, None, window, cx));
                let show = match show {
                    MenuEntry::Item { label, run, .. } => MenuEntry::Item { label, checked: false, enabled: id != reader.shown, run },
                    other => other,
                };
                vec![show, copy("Copy Sender Address", m.from.email.clone())]
            }
        }
    }

    pub(crate) fn render_reader(&self, _theme: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let paper = self.theme().paper();
        let Some(mail) = &self.mail else { return div().into_any_element() };
        let Some(reader) = &mail.reader else {
            return view_state(State::Empty("mail"), "No message selected", None, &paper)
                .debug_selector(|| "mail-no-selection".into())
                .size_full()
                .into_any_element();
        };
        let Some(message) = reader.message() else { return div().into_any_element() };
        let body = match &reader.body {
            BodyState::Here(body) => Some(body),
            _ => None,
        };
        let banner = body.filter(|b| b.has_remote_images && !reader.remote_images && self.settings.mail.remote_images == RemoteImages::Ask).map(|_| self.render_images_banner(message, reader.shown, cx));
        let attachments = body.filter(|b| !b.attachments.is_empty()).map(|b| self.render_attachments(reader, &b.attachments, cx));
        let earlier = (reader.messages.len() > 1).then(|| self.render_earlier(reader, &paper, cx));
        div()
            .size_full()
            .flex()
            .flex_col()
            .text_color(surface::ink())
            .child(fade_in(self.render_message_header(reader, message, cx), ("mail-header", reader.shown.0), 180, cx))
            .children(banner)
            .child(self.render_message_content(reader, message, &paper, window, cx))
            .children(attachments)
            .children(earlier)
            .child(self.render_quick_reply(&paper, window, cx))
            .child(div().h(px(12.)))
            .into_any_element()
    }

    fn render_message_header(&self, reader: &Reader<H>, message: &Message, cx: &mut Context<Self>) -> Div {
        let accounts = self.mail_space().map(|(m, s)| m.accounts(s)).unwrap_or_default();
        let account = accounts.iter().position(|a| a.id == message.account);
        let subject = if message.subject.is_empty() { "(no subject)".to_string() } else { message.subject.clone() };
        let count = reader.messages.len();
        let person = |key: (&'static str, u64), a: &Address| (key, MenuKind::MailReader(ReaderMenu::Person(a.clone())));

        let subject_el = div()
            .id("mail-subject")
            .flex_1()
            .min_w_0()
            .truncate()
            .text_size(px(if ascii() { 15. } else { 19. }))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .child(subject.clone());
        let subject_el = if subject.chars().count() > 50 { self.tip(subject_el, subject, None) } else { subject_el };
        let subject_el = self.with_menu(subject_el, ("mail-subject", 0), MenuKind::MailReader(ReaderMenu::Subject), cx);

        let dot = account.map(|i| {
            let dot = div().id("mail-account-dot").size(px(8.)).flex_none().rounded_full().bg(crate::mail::list::account_colour(i));
            self.tip(dot, accounts[i].address.clone(), None)
        });
        let (key, kind) = person(("mail-sender", 0), &message.from);
        let name = self.with_menu(div().id("mail-sender-name").min_w_0().truncate().font_weight(gpui::FontWeight::SEMIBOLD).child(sender(&message.from)), key, kind.clone(), cx);
        // The real address always, never cut: a display name proves nothing.
        let address = self.with_menu(
            div().id("mail-sender-address").debug_selector(|| "mail-sender-address".into()).flex_none().text_color(surface::muted()).child(message.from.email.clone()),
            key,
            kind,
            cx,
        );
        let date = self.tip(
            div().id("mail-date").flex_none().text_size(px(11.5)).text_color(surface::muted()).child(crate::mail::list::when(message.date)),
            full_date(message.date),
            None,
        );
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .px(px(20.))
            .pt(px(16.))
            .pb(px(12.))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(8.))
                    .child(subject_el)
                    .when(count > 1, |d| d.child(div().flex_none().text_size(px(11.)).text_color(surface::muted()).child(format!("{count} messages")))),
            )
            .child(div().flex().items_center().gap(px(8.)).children(dot).child(name).child(address).child(div().flex_1()).child(date))
            .children(self.render_recipients(reader, message, cx))
    }

    /// "to a, b · cc c" on one line; a click shows every address, each with its own menu.
    fn render_recipients(&self, reader: &Reader<H>, message: &Message, cx: &mut Context<Self>) -> Option<gpui::Stateful<Div>> {
        let all: Vec<(&str, &Address)> = message.to.iter().map(|a| ("to", a)).chain(message.cc.iter().map(|a| ("cc", a))).collect();
        let line = div().id("mail-recipients").debug_selector(|| "mail-recipients".into()).text_size(px(11.5)).text_color(surface::muted());
        let toggle = cx.listener(|this, _, _, cx| {
            if let Some(reader) = this.reader_mut() {
                reader.recipients_open = !reader.recipients_open;
                cx.notify();
            }
        });
        match all.as_slice() {
            [] => None,
            [(label, a)] => {
                let (key, kind) = (("mail-recipient", 0), MenuKind::MailReader(ReaderMenu::Person((*a).clone())));
                Some(self.with_menu(line.truncate().child(format!("{label} {}", a.email)), key, kind, cx))
            }
            _ if !reader.recipients_open => {
                let text = format!("{label_to}{}{}", people(&message.to), if message.cc.is_empty() { String::new() } else { format!(" · cc {}", people(&message.cc)) }, label_to = if message.to.is_empty() { "" } else { "to " });
                Some(self.tip(line.truncate().cursor_pointer().child(text), "Show all recipients", None).on_click(toggle))
            }
            _ => {
                let mut row = line.flex().flex_wrap().gap_x(px(6.)).gap_y(px(2.)).cursor_pointer();
                let mut last = "";
                for (i, (label, a)) in all.iter().enumerate() {
                    if *label != last {
                        row = row.child(div().text_color(surface::ink()).child(*label));
                        last = label;
                    }
                    let key = ("mail-recipient", i as u64);
                    let el = div().id(key).debug_selector(move || format!("mail-recipient-{i}")).child(a.email.clone());
                    row = row.child(self.with_menu(el, key, MenuKind::MailReader(ReaderMenu::Person((*a).clone())), cx));
                }
                Some(row.on_click(toggle))
            }
        }
    }

    fn render_images_banner(&self, message: &Message, shown: MessageId, cx: &mut Context<Self>) -> AnyElement {
        let banner = div()
            .debug_selector(|| "mail-images-banner".into())
            .mx(px(20.))
            .mb(px(8.))
            .px(px(10.))
            .py(px(6.))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(10.))
            .text_size(px(12.))
            .bg(surface::key())
            .when(ascii(), |d| d.border_1().border_color(surface::border()))
            .when(!ascii(), |d| d.rounded(r(8.)))
            .child(div().flex_1().min_w(px(200.)).text_color(surface::muted()).child("Remote images are off, so the sender cannot see that you opened this."))
            .child(self.mail_button("mail-load-images", 0, false, cx).child("Load images").on_click(cx.listener(|this, _, window, cx| this.load_images(false, window, cx))))
            .child(self.mail_button("mail-trust-images", 0, false, cx).child("Always for this sender").on_click(cx.listener(|this, _, window, cx| this.load_images(true, window, cx))))
            // Cut on the left: the end of an address names who it is.
            .child(crate::browser::cut_left(div()).text_size(px(11.)).text_color(surface::muted()).max_w(px(180.)).child(message.from.email.clone()));
        fade_in(banner, ("mail-images-banner", shown.0), 220, cx)
    }

    fn render_message_content(&self, reader: &Reader<H>, message: &Message, paper: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let state = |selector: &'static str, view: Div| div().flex_1().min_h_0().debug_selector(move || selector.into()).child(view.size_full());
        match (&reader.page, &reader.body) {
            // The link pill floats over the page, so nothing under the pointer moves.
            (Some(page), _) => div()
                .id("mail-page")
                .debug_selector(|| "mail-page".into())
                .relative()
                .flex_1()
                .min_h_0()
                .mx(px(20.))
                .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                    if !*hovered {
                        this.set_link_target(String::new(), cx);
                    }
                }))
                .child(page.update(cx, |p, cx| p.render(window, cx)))
                .children(self.link_pill(&reader.target))
                .into_any_element(),
            (None, BodyState::Here(body)) if body.html.is_empty() => {
                let glyph = if body.attachments.is_empty() { "file" } else { "paperclip" };
                state("mail-no-text", view_state(State::Empty(glyph), "This message has no text.", None, paper)).into_any_element()
            }
            (None, BodyState::Offline) => {
                state("mail-offline", view_state(State::Empty("globe"), "You are offline. This message loads when the connection is back.", None, paper)).into_any_element()
            }
            (None, BodyState::Failed(why)) => {
                let sign_in = self.mail.as_ref().is_some_and(|m| m.status.get(&message.account) == Some(&SyncState::SignInAgain));
                let action = if sign_in {
                    self.mail_button("mail-sign-in", 0, false, cx).debug_selector(|| "mail-sign-in".into()).child("Sign in again…").on_click(cx.listener(|this, _, _, cx| this.open_mail_settings(cx)))
                } else {
                    self.mail_button("mail-retry", 0, false, cx).debug_selector(|| "mail-retry".into()).child("Try again").on_click(cx.listener(|this, _, window, cx| this.retry_message(window, cx)))
                };
                let text = format!("This message could not be loaded. {why}.");
                state("mail-load-failed", view_state(State::Error, text, Some(action.into_any_element()), paper)).into_any_element()
            }
            (None, _) => {
                // The spinner waits a moment, so a body that arrives at once never flashes it.
                let view = state("mail-loading", view_state(State::Loading, "Loading message…", None, paper));
                if cx.reduce_motion() {
                    return view.into_any_element();
                }
                view.with_animation(("mail-loading", reader.shown.0), Animation::new(Duration::from_millis(500)), |d, t| d.opacity(((t - 0.4) / 0.6).max(0.))).into_any_element()
            }
        }
    }

    fn render_quick_reply(&self, paper: &Theme, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (ink, dim): (Hsla, Hsla) = (surface::ink().into(), surface::muted().into());
        let focused = self.quick_reply_has_keyboard(window);
        let empty = self.mail.as_ref().and_then(|m| m.reader.as_ref()).is_none_or(|r| r.reply.text.trim().is_empty());
        let expand = self.pressable(("mail-quick-expand", 0), Look::Icon("maximize-2"), true, paper, cx).debug_selector(|| "mail-quick-expand".into());
        let expand = self.tip(expand, "Reply in a new tab", Some(Box::new(crate::actions::Reply))).on_click(cx.listener(|this, _, window, cx| this.reply_to_selected(false, window, cx)));
        let send = if empty { self.pressable(("mail-quick-send", 0), Look::Quiet, false, paper, cx) } else { self.mail_button("mail-quick-send", 0, true, cx) };
        let send = send
            .debug_selector(|| "mail-quick-send".into())
            .child("Send")
            .child(div().opacity(0.6).child("⌘↩"))
            .on_click(cx.listener(|this, _, _, cx| this.send_quick_reply(cx)));
        let border: Hsla = surface::border().into();
        div()
            .debug_selector(|| "mail-quick-reply".into())
            .mx(px(20.))
            .mt(px(10.))
            .pl(px(12.))
            .pr(px(4.))
            .py(px(4.))
            .flex()
            .items_end()
            .gap(px(6.))
            .text_size(px(13.))
            .border_1()
            .border_color(if focused { mix(border, paper.accent, 0.6) } else { border })
            .when(!ascii(), |d| d.rounded(r(10.)))
            // ponytail: past the cap the field scrolls by hand; the caret is not followed. A
            // longer reply belongs in the composer (⌘R).
            .child(
                div()
                    .id("mail-quick-field")
                    .flex_1()
                    .min_w_0()
                    .max_h(px(132.))
                    .overflow_y_scroll()
                    .py(px(5.))
                    .child(self.render_mail_field(Field::Reply, if ascii() { "reply…" } else { "Reply…" }, ink, dim, window, cx)),
            )
            .child(expand)
            .child(send)
    }

    fn render_attachments(&self, reader: &Reader<H>, attachments: &[Attachment], cx: &mut Context<Self>) -> Div {
        let unsaved = attachments.iter().any(|a| !a.dangerous && reader.saved_at(a.part).is_none());
        let head = (attachments.len() > 1).then(|| {
            let total: u64 = attachments.iter().map(|a| a.size).sum();
            let save_all = self
                .pressable(("mail-save-all", 0), Look::Text, unsaved, &self.theme().paper(), cx)
                .child("Save all")
                .on_click(cx.listener(|this, _, window, cx| this.save_all_attachments(window, cx)));
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .text_size(px(11.5))
                .text_color(surface::muted())
                .child(format!("{} attachments, {}", attachments.len(), crate::prompts::bytes(total as i64)))
                .child(save_all)
        });
        div()
            .px(px(20.))
            .pt(px(10.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .children(head)
            .child(div().flex().flex_wrap().gap(px(8.)).children(attachments.iter().map(|a| {
                let armed = reader.save_anyway.is_some_and(|(p, _)| p == a.part);
                self.render_attachment(a, armed, reader.saved_at(a.part), cx)
            })))
    }

    fn render_attachment(&self, a: &Attachment, armed: bool, saved: Option<&PathBuf>, cx: &mut Context<Self>) -> impl IntoElement {
        let part = a.part;
        let key = ("mail-attachment", part as u64);
        let warn = Hsla::from(surface::warn());
        let muted = Hsla::from(surface::muted());
        let (stem, ext) = shown_name(&a.name);
        let detail = match saved {
            Some(_) => div().flex().items_center().gap(px(3.)).child(icon("check", 10., muted)).child("Saved"),
            None if armed => div().text_color(warn).child("Press again to save it anyway"),
            None if a.dangerous => div().text_color(warn).child("This file may harm your computer"),
            None => div().child(crate::prompts::bytes(a.size as i64)),
        };
        let button = match saved {
            Some(path) => {
                let path = path.clone();
                self.mail_button("mail-attachment-reveal", part as u64, false, cx).child("Show in Finder").on_click(move |_, _, cx| cx.reveal_path(Path::new(&path)))
            }
            None => self
                .mail_button("mail-attachment-save", part as u64, false, cx)
                .when(armed, |d| d.text_color(warn))
                .child(if armed { "Save anyway" } else { "Save" })
                .on_click(cx.listener(move |this, _, window, cx| this.save_attachment(part, window, cx))),
        };
        let paper = self.theme().paper();
        let card = div()
            .id(key)
            .debug_selector(move || format!("mail-attachment-{part}"))
            .px(px(10.))
            .py(px(6.))
            .flex()
            .items_center()
            .gap(px(8.))
            .border_1()
            .border_color(if a.dangerous { warn } else { surface::border().into() })
            .when(!ascii(), |d| d.rounded(r(8.)))
            .bg(fade(paper.hover, self.lit(key)))
            .child(icon(attachment_icon(a), 16., if a.dangerous { warn } else { surface::icon().into() }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(div().flex().max_w(px(220.)).child(div().min_w_0().truncate().child(stem)).child(div().flex_none().child(ext)))
                    .child(detail.text_size(px(10.5)).text_color(if a.dangerous && saved.is_none() { warn } else { muted })),
            )
            .child(button);
        let card = self.tip(feel(card, key, cx), plain_text(&a.name), None);
        self.with_menu(card, key, MenuKind::MailReader(ReaderMenu::Attachment(part)), cx)
    }

    fn render_earlier(&self, reader: &Reader<H>, paper: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let count = reader.messages.len();
        let open = self.follow(("mail-earlier-open", 0), reader.earlier_open, cx);
        let chevron: AnyElement = if ascii() {
            div().w(px(10.)).child(if reader.earlier_open { "▾" } else { "▸" }).into_any_element()
        } else {
            icon("chevron-right", 12., paper.accent).with_transformation(Transformation::rotate(gpui::radians(open * std::f32::consts::FRAC_PI_2))).into_any_element()
        };
        let toggle = self
            .pressable(("mail-earlier-toggle", 0), Look::Text, true, paper, cx)
            .debug_selector(|| "mail-earlier-toggle".into())
            .flex()
            .items_center()
            .gap(px(4.))
            .child(chevron)
            .child(format!("{count} messages in this conversation"))
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(reader) = this.reader_mut() {
                    reader.earlier_open = !reader.earlier_open;
                }
                cx.notify();
            }));
        let rows = (open > 0.01).then(|| {
            div().h(px(EARLIER_ROW * count as f32 * open)).overflow_hidden().opacity(open).children(reader.messages.iter().map(|m| {
                let id = m.id;
                let key = ("mail-earlier", id.0);
                let sel = self.follow(key, id == reader.shown, cx);
                let row = self
                    .pressable(key, Look::Row(sel), true, paper, cx)
                    .h(px(EARLIER_ROW))
                    .px(px(8.))
                    .gap(px(8.))
                    .text_size(px(12.))
                    .on_click(cx.listener(move |this, _, window, cx| this.show_message(id, false, None, window, cx)))
                    .child(div().w(px(160.)).flex_none().truncate().when(id == reader.shown, |d| d.font_weight(gpui::FontWeight::SEMIBOLD)).child(sender(&m.from)))
                    .child(div().flex_1().min_w_0().truncate().text_color(surface::muted()).child(SharedString::from(m.subject.clone())))
                    .child(div().flex_none().text_color(surface::muted()).child(crate::mail::list::when(m.date)));
                self.with_menu(row, key, MenuKind::MailReader(ReaderMenu::Message(id)), cx)
            }))
        });
        div().mx(px(20.)).mt(px(10.)).flex().flex_col().gap(px(4.)).child(div().flex().child(toggle)).children(rows)
    }
}
