//! A draft in its own tab, across the mail view (mocks A3/B3; WP-J).

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use baa_mail::{parse_addresses, Account, AccountId, Address, Draft, DraftId, MessageId, Preview, Tab};
use baa_web::{DocumentKind, PageHandle, WebHost, EDITOR_DOCUMENT};
use gpui::{
    div, prelude::*, px, AnyElement, ClickEvent, ClipboardItem, Context, Div, DragMoveEvent, Entity, ExternalPaths, FocusHandle, Hsla, KeyDownEvent, Keystroke,
    MouseButton, PathPromptOptions, SharedString, Stateful, Window,
};

use super::Field;
use crate::{
    browser::{drop_in, feel, menus::MenuEntry, shadow, Browser, MenuKind, Tip},
    controls::{lean, on_accent, spinner, Look},
    icons::icon,
    input::{Key, TextField},
    theme::{ascii, fade, r, surface, Theme},
};

/// Many servers refuse a message larger than this.
const LARGE: u64 = 25 * 1024 * 1024;

const AUTOSAVE: Duration = Duration::from_secs(2);

/// One open draft: a tab of the strip.
pub(crate) struct Composer<H: WebHost> {
    pub(crate) id: DraftId,
    /// The body's editor document.
    pub(crate) page: Option<Entity<H::Page>>,
    pub(crate) to: TextField,
    pub(crate) cc: TextField,
    pub(crate) bcc: TextField,
    pub(crate) subject: TextField,
    pub(crate) from: AccountId,
    /// The committed recipients of To, Cc and Bcc.
    chips: [Vec<Address>; 3],
    /// The chip ⌫ removes: picked by a click, by ← or by a first ⌫ in an empty field.
    pub(crate) picked: Option<(Field, usize)>,
    /// Each file with its size; `None` once it cannot be read.
    pub(crate) attachments: Vec<(PathBuf, Option<u64>)>,
    in_reply_to: Option<MessageId>,
    /// The body as last read from the editor.
    html: String,
    text: String,
    /// Changed since the last save: the tab's dot.
    pub(crate) dirty: bool,
    saved_at: Option<Instant>,
    /// Counts edits, so only the last one's timer saves.
    edits: u64,
    show_cc: bool,
    ask_close: bool,
    /// The close sheet's keys: ↩ saves, Esc cancels, ⌘⌫ does not save.
    ask_focus: FocusHandle,
    /// The draft as it was opened from Drafts, which "Don't save" puts back; `None` for one
    /// started here, which "Don't save" deletes.
    opened: Option<Draft>,
    /// The body it opened with: a new draft closed with this body and no edit is dropped.
    first_html: String,
    sending: bool,
    /// Files dragged from Finder are over the composer.
    drop_over: bool,
    pub(crate) error: Option<String>,
}

fn file_size(path: &Path) -> Option<u64> {
    std::fs::metadata(path).ok().filter(|m| m.is_file()).map(|m| m.len())
}

impl<H: WebHost> Composer<H> {
    fn new(id: DraftId, draft: &Draft, page: Entity<H::Page>, ask_focus: FocusHandle, opened: bool) -> Self {
        let field = |text: &str| TextField { text: text.to_owned(), ..Default::default() };
        Composer {
            id,
            page: Some(page),
            to: field(""),
            cc: field(""),
            bcc: field(""),
            subject: field(&draft.subject),
            from: draft.from,
            chips: [draft.to.clone(), draft.cc.clone(), draft.bcc.clone()],
            picked: None,
            attachments: draft.attachments.iter().map(|p| (p.clone(), file_size(p))).collect(),
            in_reply_to: draft.in_reply_to,
            html: draft.html.clone(),
            text: draft.text.clone(),
            dirty: false,
            saved_at: None,
            edits: 0,
            show_cc: false,
            ask_close: false,
            ask_focus,
            opened: opened.then(|| draft.clone()),
            first_html: draft.html.clone(),
            sending: false,
            drop_over: false,
            error: None,
        }
    }

    pub(crate) fn field(&self, field: Field) -> Option<&TextField> {
        match field {
            Field::To => Some(&self.to),
            Field::Cc => Some(&self.cc),
            Field::Bcc => Some(&self.bcc),
            Field::Subject => Some(&self.subject),
            Field::Search | Field::Reply => None,
        }
    }

    pub(crate) fn field_mut(&mut self, field: Field) -> Option<&mut TextField> {
        match field {
            Field::To => Some(&mut self.to),
            Field::Cc => Some(&mut self.cc),
            Field::Bcc => Some(&mut self.bcc),
            Field::Subject => Some(&mut self.subject),
            Field::Search | Field::Reply => None,
        }
    }

    pub(crate) fn chips(&self, field: Field) -> &[Address] {
        match field {
            Field::To => &self.chips[0],
            Field::Cc => &self.chips[1],
            Field::Bcc => &self.chips[2],
            _ => &[],
        }
    }

    fn chips_mut(&mut self, field: Field) -> Option<&mut Vec<Address>> {
        match field {
            Field::To => Some(&mut self.chips[0]),
            Field::Cc => Some(&mut self.chips[1]),
            Field::Bcc => Some(&mut self.chips[2]),
            _ => None,
        }
    }

    /// The recipients of `field`: the chips and what its text parses to.
    fn recipients(&self, field: Field) -> Vec<Address> {
        let mut all = self.chips(field).to_vec();
        all.extend(self.field(field).map(|f| split_addresses(&f.text).0).unwrap_or_default());
        all
    }

    fn cc_open(&self) -> bool {
        self.show_cc || !self.cc.text.is_empty() || !self.chips[1].is_empty() || !self.bcc.text.is_empty() || !self.chips[2].is_empty()
    }

    fn fields(&self) -> Vec<Field> {
        let mut fields = vec![Field::To];
        if self.cc_open() {
            fields.extend([Field::Cc, Field::Bcc]);
        }
        fields.push(Field::Subject);
        fields
    }

    /// What `field`'s text holds that is not an address.
    fn leftover(&self, field: Field) -> String {
        self.field(field).map(|f| split_addresses(&f.text).1).unwrap_or_default()
    }

    /// Why this draft cannot be sent as it is, and the field to fix it in.
    fn blocker(&self, accounts: &[Account]) -> Option<(String, Option<Field>)> {
        if !accounts.iter().any(|a| a.id == self.from) {
            return Some(("Choose an account to send from.".into(), None));
        }
        for field in RECIPIENTS {
            let rest = self.leftover(field);
            if !rest.is_empty() {
                return Some((format!("“{rest}” is not an email address."), Some(field)));
            }
        }
        if RECIPIENTS.iter().all(|f| self.recipients(*f).is_empty()) {
            return Some(("Add a recipient to send this message.".into(), Some(Field::To)));
        }
        let unreadable = self.attachments.iter().find(|(_, size)| size.is_none());
        unreadable.map(|(path, _)| (format!("“{}” can no longer be read: remove it to send.", file_name(path)), None))
    }

    /// The draft as the user left it: a new one with no edit and its first body is nothing to keep.
    fn untouched(&self) -> bool {
        self.opened.is_none() && self.edits == 0 && self.html == self.first_html
    }

    fn draft(&self) -> Draft {
        Draft {
            id: Some(self.id),
            from: self.from,
            to: self.recipients(Field::To),
            cc: self.recipients(Field::Cc),
            bcc: self.recipients(Field::Bcc),
            subject: self.subject.text.clone(),
            html: self.html.clone(),
            text: self.text.clone(),
            attachments: self.attachments.iter().map(|(p, _)| p.clone()).collect(),
            in_reply_to: self.in_reply_to,
        }
    }
}

const RECIPIENTS: [Field; 3] = [Field::To, Field::Cc, Field::Bcc];

fn file_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

// ponytail: the Library's file_kind has the same table; share it when that file's owner exports it.
fn file_icon(path: &Path) -> &'static str {
    match path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default().as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "heic" | "avif" | "bmp" | "svg" => "file-image",
        "mp4" | "mov" | "webm" | "mkv" | "avi" | "m4v" => "file-video-camera",
        "mp3" | "wav" | "m4a" | "flac" | "aac" | "ogg" => "file-music",
        "zip" | "gz" | "tgz" | "tar" | "7z" | "rar" | "xz" | "bz2" => "file-archive",
        "csv" | "xls" | "xlsx" | "numbers" => "file-spreadsheet",
        "ics" => "calendar",
        "pdf" | "txt" | "md" | "doc" | "docx" | "pages" | "rtf" => "file-text",
        _ => "file",
    }
}

/// A chip's address as it would be typed: `Name <a@b>`, or the address alone.
fn address_text(a: &Address) -> String {
    match a.name.as_str() {
        "" => a.email.clone(),
        name if name.contains([',', ';', '"']) => format!("\"{}\" <{}>", name.replace('"', "\\\""), a.email),
        name => format!("{name} <{}>", a.email),
    }
}

/// The addresses in `text`, and what is left of it. Entries are cut at `,` and `;`; text
/// with a quoted name is parsed whole, since a comma may be inside the quotes.
fn split_addresses(text: &str) -> (Vec<Address>, String) {
    if text.contains('"') {
        let found = parse_addresses(text);
        let rest = if found.is_empty() { text.to_owned() } else { String::new() };
        return (found, rest);
    }
    let (mut found, mut rest) = (Vec::new(), Vec::new());
    for piece in text.split([',', ';']) {
        let parsed = parse_addresses(piece);
        if !parsed.is_empty() {
            found.extend(parsed);
        } else if !piece.trim().is_empty() {
            rest.push(piece.trim());
        }
    }
    (found, rest.join(", "))
}

fn menu_item<H: WebHost>(label: &str, run: impl Fn(&mut Browser<H>, &mut Window, &mut Context<Browser<H>>) + 'static) -> MenuEntry<H> {
    MenuEntry::Item { label: label.into(), checked: false, enabled: true, run: Box::new(run) }
}

/// A recipient chip on its way to another of To, Cc and Bcc.
#[derive(Clone)]
pub(crate) struct DraggedChip {
    draft: DraftId,
    field: Field,
    index: usize,
    label: SharedString,
}

impl Render for DraggedChip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .h(px(22.))
            .px(px(8.))
            .flex()
            .items_center()
            .text_size(px(12.))
            .text_color(surface::ink())
            .when(ascii(), |d| d.border_1().border_color(surface::border()).bg(surface::bg()))
            .when(!ascii(), |d| d.rounded(r(11.)).bg(surface::key()).shadow(vec![shadow(gpui::rgba(0x00000033).into(), 2., 8.)]))
            .child(self.label.clone())
    }
}

fn account_label(account: &Account) -> String {
    if account.name.is_empty() { account.address.clone() } else { format!("{} <{}>", account.name, account.address) }
}

fn saved_label(at: Option<Instant>) -> String {
    match at.map(|t| t.elapsed().as_secs()) {
        None => "saved".into(),
        Some(s @ 0..60) => format!("saved {s}s ago"),
        Some(s) => format!("saved {} min ago", s / 60),
    }
}

/// The script for Link: the selection becomes a link to its own text when that is an
/// http(s) URL, else nothing happens.
fn link_script() -> String {
    format!(
        "(() => {{ const d = {EDITOR_DOCUMENT}; try {{ const u = new URL(d.getSelection().toString().trim()); \
         if (u.protocol === 'http:' || u.protocol === 'https:') d.execCommand('createLink', false, u.href); }} catch (e) {{}} }})()"
    )
}

const BODY_SCRIPT: &str = "(() => { const b = frames[0].document.body; return { html: b.innerHTML, text: b.innerText }; })()";

impl<H: WebHost> Browser<H> {
    fn composer(&self, id: DraftId) -> Option<&Composer<H>> {
        self.mail.as_ref()?.drafts.iter().find(|d| d.id == id)
    }

    fn composer_mut(&mut self, id: DraftId) -> Option<&mut Composer<H>> {
        self.mail.as_mut()?.drafts.iter_mut().find(|d| d.id == id)
    }

    fn make_composer(&self, id: DraftId, draft: &Draft, opened: bool, window: &mut Window, cx: &mut Context<Self>) -> Option<Composer<H>> {
        let profile = self.active_space()?.profile;
        let page = self.host.create_document(profile, DocumentKind::Editor, window, cx);
        page.read(cx).set_document(&draft.html);
        Some(Composer::new(id, draft, page, cx.focus_handle(), opened))
    }

    /// ⌘N: a new draft from the Space's first account.
    pub(crate) fn new_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((mail, space)) = self.mail_space() else { return };
        let Some(from) = mail.accounts(space).first().map(|a| a.id) else {
            return self.open_mail_settings(cx);
        };
        let draft = Draft {
            id: None,
            from,
            to: Vec::new(),
            cc: Vec::new(),
            bcc: Vec::new(),
            subject: String::new(),
            html: String::new(),
            text: String::new(),
            attachments: Vec::new(),
            in_reply_to: None,
        };
        self.open_draft(draft, window, cx);
        self.focus_mail_field(Field::To, window, cx);
    }

    /// Opens `draft` (a new one, a reply, a forward) as a tab in front.
    pub(crate) fn open_draft(&mut self, draft: Draft, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mail) = self.mail.as_ref().map(|m| m.mail.clone()) else { return };
        let opened = draft.id.is_some();
        let id = match draft.id {
            Some(id) => id,
            None => match mail.save_draft(&draft) {
                Ok(id) => id,
                Err(_) => return self.show_toast("Could not start the draft.", cx),
            },
        };
        if self.composer(id).is_none() {
            let draft = Draft { id: Some(id), ..draft };
            let Some(composer) = self.make_composer(id, &draft, opened, window, cx) else { return };
            let Some(ui) = self.mail.as_mut() else { return };
            ui.drafts.push(composer);
            if !ui.state.drafts.contains(&id) {
                ui.state.drafts.push(id);
            }
        }
        self.show_tab(Tab::Draft(id), cx);
    }

    /// The view state's open drafts, after a Space switch or at launch.
    pub(crate) fn restore_drafts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ui) = &self.mail else { return };
        let (mail, ids) = (ui.mail.clone(), ui.state.drafts.clone());
        let (mut open, mut gone) = (Vec::new(), Vec::new());
        for id in ids {
            match mail.draft(id).and_then(|draft| self.make_composer(id, &draft, true, window, cx)) {
                Some(composer) => open.push(composer),
                None => gone.push(id),
            }
        }
        let Some(ui) = self.mail.as_mut() else { return };
        ui.drafts = open;
        if !gone.is_empty() {
            ui.state.drafts.retain(|id| !gone.contains(id));
            if ui.state.front.is_some_and(|f| gone.contains(&f)) {
                ui.state.set_tab(Tab::List);
            }
            ui.save_view();
        }
    }

    /// Removes the tab and its page; the draft stays where it was saved. In front, the tab on
    /// its left takes its place, as in an editor.
    pub(crate) fn close_composer(&mut self, id: DraftId, cx: &mut Context<Self>) {
        let Some(ui) = self.mail.as_mut() else { return };
        let mut left = if ui.state.preview == Preview::Closed { Tab::List } else { Tab::Preview };
        if let Some(i) = ui.drafts.iter().position(|d| d.id == id) {
            if let Some(page) = &ui.drafts[i].page {
                page.read(cx).set_visible(false);
            }
            if let Some(before) = i.checked_sub(1) {
                left = Tab::Draft(ui.drafts[before].id);
            }
            ui.drafts.remove(i);
        }
        ui.state.drafts.retain(|d| *d != id);
        if ui.state.front == Some(id) {
            ui.state.set_tab(left);
        }
        ui.save_view();
        self.show_mail_documents(cx);
        cx.notify();
    }

    /// A tab's × or the composer's close: asks first when there are unsaved changes.
    pub(crate) fn request_close_draft(&mut self, id: DraftId, cx: &mut Context<Self>) {
        match self.composer_mut(id) {
            Some(c) if c.dirty => {
                c.ask_close = true;
                let focus = c.ask_focus.clone();
                self.show_tab(Tab::Draft(id), cx);
                self.focus_soon(focus, cx);
            }
            Some(_) => self.settle_and_close(id, cx),
            None => {}
        }
    }

    /// Gives `focus` the keyboard once this update is done, unless a prompt holds it.
    fn focus_soon(&self, focus: FocusHandle, cx: &mut Context<Self>) {
        if self.active_dialog().is_some() {
            return;
        }
        let window = self.window_handle();
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| window.focus(&focus, cx));
        });
    }

    /// Closes the tab at once. The body typed since the last save is read on the way out and
    /// kept (the editor does not report typing); a new draft nobody touched is deleted.
    fn settle_and_close(&mut self, id: DraftId, cx: &mut Context<Self>) {
        let (Some(mail), Some(c)) = (self.mail.as_ref().map(|m| m.mail.clone()), self.composer(id)) else { return };
        let (mut draft, untouched, saved_html, page) = (c.draft(), c.untouched(), c.html.clone(), c.page.clone());
        self.close_composer(id, cx);
        let Some(page) = page else { return };
        let keep = page.clone();
        page.read(cx).eval_value(
            BODY_SCRIPT,
            Box::new(move |body, _| {
                let _keep = keep;
                let Ok(body) = body else { return };
                let (Some(html), Some(text)) = (body["html"].as_str(), body["text"].as_str()) else { return };
                if untouched && html == saved_html {
                    return mail.discard_draft(id);
                }
                if html != saved_html {
                    (draft.html, draft.text) = (html.to_owned(), text.to_owned());
                    if mail.save_draft(&draft).is_err() {
                        log::error!("keeping a closed draft's body");
                    }
                }
            }),
        );
    }

    /// "Don't save": a draft opened from Drafts goes back to how it was opened; one started
    /// here is deleted.
    fn drop_changes(&mut self, id: DraftId, cx: &mut Context<Self>) {
        let Some(mail) = self.mail.as_ref().map(|m| m.mail.clone()) else { return };
        match self.composer(id).map(|c| c.opened.clone()) {
            Some(Some(opened)) => {
                if mail.save_draft(&opened).is_err() {
                    self.show_toast("Could not put the draft back.", cx);
                }
            }
            Some(None) => mail.discard_draft(id),
            None => return,
        }
        self.close_composer(id, cx);
    }

    /// Discard: the draft goes, with an Undo that opens it again as it was.
    pub(crate) fn discard(&mut self, id: DraftId, cx: &mut Context<Self>) {
        self.read_body(id, cx, move |this, cx| {
            let Some(draft) = this.composer(id).map(|c| c.draft()) else { return };
            if let Some(ui) = &this.mail {
                ui.mail.discard_draft(id);
            }
            this.close_composer(id, cx);
            this.show_toast_action("Draft deleted", "Undo", move |this, window, cx| this.open_draft(Draft { id: None, ..draft }, window, cx), cx);
        });
    }

    fn cancel_close(&mut self, id: DraftId, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(c) = self.composer_mut(id) {
            c.ask_close = false;
        }
        self.leave_mail_field(window, cx);
        cx.notify();
    }

    fn save_and_close(&mut self, id: DraftId, cx: &mut Context<Self>) {
        self.read_body(id, cx, move |this, cx| {
            if this.store_draft(id, cx) {
                this.close_composer(id, cx);
            }
        });
    }

    /// The close sheet's keys, as a macOS sheet's: ↩ saves, Esc cancels, ⌘⌫ does not save.
    fn on_ask_key(&mut self, id: DraftId, ks: &Keystroke, window: &mut Window, cx: &mut Context<Self>) {
        let m = &ks.modifiers;
        let plain = !m.platform && !m.control && !m.alt && !m.shift;
        match ks.key.as_str() {
            "enter" if plain => self.save_and_close(id, cx),
            "escape" if plain => self.cancel_close(id, window, cx),
            "backspace" if m.platform && !m.control && !m.alt => self.drop_changes(id, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Reads the editor's body into the composer, then runs `then`. Skipped when the
    /// composer is gone by then.
    fn read_body(&mut self, id: DraftId, cx: &mut Context<Self>, then: impl FnOnce(&mut Self, &mut Context<Self>) + 'static) {
        let Some(page) = self.composer(id).and_then(|c| c.page.clone()) else { return then(self, cx) };
        let this = cx.entity().downgrade();
        page.read(cx).eval_value(
            BODY_SCRIPT,
            Box::new(move |body, cx| {
                let _ = this.update(cx, |this, cx| {
                    let Some(c) = this.composer_mut(id) else { return };
                    if let Ok(body) = body {
                        if let (Some(html), Some(text)) = (body["html"].as_str(), body["text"].as_str()) {
                            c.html = html.to_owned();
                            c.text = text.to_owned();
                        }
                    }
                    then(this, cx);
                });
            }),
        );
    }

    fn store_draft(&mut self, id: DraftId, cx: &mut Context<Self>) -> bool {
        let Some(mail) = self.mail.as_ref().map(|m| m.mail.clone()) else { return false };
        let Some(draft) = self.composer(id).map(|c| c.draft()) else { return false };
        if mail.save_draft(&draft).is_err() {
            self.show_toast("Could not save the draft.", cx);
            return false;
        }
        if let Some(c) = self.composer_mut(id) {
            c.dirty = false;
            c.saved_at = Some(Instant::now());
        }
        cx.notify();
        true
    }

    fn save_now(&mut self, id: DraftId, cx: &mut Context<Self>) {
        self.read_body(id, cx, move |this, cx| {
            this.store_draft(id, cx);
        });
    }

    /// Save draft: as autosave, and it says so.
    fn save_draft_now(&mut self, id: DraftId, cx: &mut Context<Self>) {
        self.read_body(id, cx, move |this, cx| {
            if this.store_draft(id, cx) {
                this.show_toast("Draft saved", cx);
            }
        });
    }

    // ponytail: body edits are saved on the next field edit, on Save draft, on send and on
    // close, until a page-to-host channel exists: the editor's own typing is not reported to the shell.
    fn mark_unsaved(&mut self, id: DraftId, cx: &mut Context<Self>) {
        let Some(c) = self.composer_mut(id) else { return };
        c.dirty = true;
        c.edits += 1;
        let n = c.edits;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(AUTOSAVE).await;
            let _ = this.update(cx, |this, cx| {
                if this.composer(id).is_some_and(|c| c.edits == n && c.dirty) {
                    this.save_now(id, cx);
                }
            });
        })
        .detach();
    }

    pub(crate) fn send_front_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.quick_reply_has_keyboard(window) {
            return self.send_quick_reply(cx);
        }
        if let Some(id) = self.mail.as_ref().and_then(|m| m.state.front) {
            self.send_draft(id, window, cx);
        }
    }

    /// Why the draft cannot be sent, with its attachments read again first.
    fn send_blocker(&mut self, id: DraftId) -> Option<(String, Option<Field>)> {
        let accounts = self.mail_space().map(|(m, s)| m.accounts(s)).unwrap_or_default();
        let c = self.composer_mut(id)?;
        for (path, size) in &mut c.attachments {
            *size = file_size(path);
        }
        c.blocker(&accounts)
    }

    fn send_draft(&mut self, id: DraftId, window: &mut Window, cx: &mut Context<Self>) {
        if self.composer(id).is_none_or(|c| c.sending) {
            return;
        }
        if let Some((why, field)) = self.send_blocker(id) {
            if let Some(c) = self.composer_mut(id) {
                c.error = Some(why);
            }
            if let Some(field) = field {
                self.focus_mail_field(field, window, cx);
            }
            return cx.notify();
        }
        if let Some(c) = self.composer_mut(id) {
            c.sending = true;
        }
        cx.notify();
        self.read_body(id, cx, move |this, cx| {
            if !this.store_draft(id, cx) {
                if let Some(c) = this.composer_mut(id) {
                    c.sending = false;
                }
                return;
            }
            if let Some(ui) = &this.mail {
                ui.mail.send(id);
            }
            this.close_composer(id, cx);
            this.show_toast("Sending…", cx);
        });
    }

    pub(crate) fn on_sent(&mut self, draft: DraftId, cx: &mut Context<Self>) {
        self.close_composer(draft, cx);
        self.show_toast("Sent", cx);
    }

    /// Moves what parses in `field`'s text to its chips; true when something moved.
    fn commit_field(&mut self, id: DraftId, field: Field) -> bool {
        let Some(c) = self.composer_mut(id) else { return false };
        let Some(text) = c.field(field).map(|f| f.text.clone()) else { return false };
        let (found, rest) = split_addresses(&text);
        if found.is_empty() {
            return false;
        }
        let Some(chips) = c.chips_mut(field) else { return false };
        for a in found {
            if !chips.iter().any(|c| c.email.eq_ignore_ascii_case(&a.email)) {
                chips.push(a);
            }
        }
        if let Some(f) = c.field_mut(field) {
            f.text = rest;
        }
        true
    }

    fn commit_all(&mut self, id: DraftId) -> bool {
        [Field::To, Field::Cc, Field::Bcc].into_iter().fold(false, |any, f| self.commit_field(id, f) | any)
    }

    fn remove_chip(&mut self, id: DraftId, field: Field, i: usize, cx: &mut Context<Self>) {
        let Some(c) = self.composer_mut(id) else { return };
        let Some(chips) = c.chips_mut(field) else { return };
        if i < chips.len() {
            chips.remove(i);
            c.picked = None;
            self.mark_unsaved(id, cx);
        }
    }

    fn chip(&self, id: DraftId, field: Field, i: usize) -> Option<Address> {
        self.composer(id)?.chips(field).get(i).cloned()
    }

    fn copy_chip(&self, id: DraftId, field: Field, i: usize, cx: &mut Context<Self>) {
        if let Some(a) = self.chip(id, field, i) {
            cx.write_to_clipboard(ClipboardItem::new_string(address_text(&a)));
        }
    }

    /// A chip back into text to edit: what was typed in the field becomes chips first.
    fn edit_chip(&mut self, id: DraftId, field: Field, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(a) = self.chip(id, field, i) else { return };
        self.commit_field(id, field);
        let Some(c) = self.composer_mut(id) else { return };
        if let Some(chips) = c.chips_mut(field) {
            chips.retain(|x| *x != a);
        }
        c.picked = None;
        if let Some(f) = c.field_mut(field) {
            *f = TextField::selected(address_text(&a));
        }
        self.focus_mail_field(field, window, cx);
        self.mark_unsaved(id, cx);
    }

    /// A chip to another of To, Cc and Bcc, at its end; an address already there is not doubled.
    fn move_chip(&mut self, id: DraftId, from: Field, i: usize, to: Field, cx: &mut Context<Self>) {
        let Some(a) = self.chip(id, from, i).filter(|_| from != to) else { return };
        let Some(c) = self.composer_mut(id) else { return };
        if let Some(chips) = c.chips_mut(from) {
            chips.remove(i);
        }
        if let Some(chips) = c.chips_mut(to) {
            if !chips.iter().any(|x| x.email.eq_ignore_ascii_case(&a.email)) {
                chips.push(a);
            }
        }
        c.show_cc |= to != Field::To;
        c.picked = None;
        self.mark_unsaved(id, cx);
    }

    /// The keys a mail client gives the chips of an empty recipient field: ← and → walk them,
    /// a first ⌫ picks the last and a second removes it, ⌘C and ⌘X copy and cut the picked
    /// one, Esc lets it go. True when the key was for a chip.
    fn chip_key(&mut self, id: DraftId, field: Field, ks: &Keystroke, before: &str, cx: &mut Context<Self>) -> bool {
        let Some(c) = self.composer_mut(id) else { return false };
        let n = c.chips(field).len();
        if !before.is_empty() || n == 0 {
            return false;
        }
        let picked = c.picked.filter(|(f, i)| *f == field && *i < n).map(|(_, i)| i);
        let m = &ks.modifiers;
        let plain = !m.shift && !m.platform && !m.alt && !m.control;
        let pick = match (ks.key.as_str(), picked) {
            ("backspace" | "delete", Some(i)) if !m.alt && !m.control => {
                self.remove_chip(id, field, i, cx);
                return true;
            }
            ("c" | "x", Some(i)) if m.secondary() => {
                self.copy_chip(id, field, i, cx);
                if ks.key == "x" {
                    self.remove_chip(id, field, i, cx);
                }
                return true;
            }
            ("backspace", None) if plain => Some(n - 1),
            ("left", _) if plain => Some(picked.map_or(n - 1, |i| i.saturating_sub(1))),
            ("right", Some(i)) if plain => (i + 1 < n).then_some(i + 1),
            ("escape", Some(_)) => None,
            _ => return false,
        };
        c.picked = pick.map(|i| (field, i));
        cx.notify();
        true
    }

    /// Tab and ⇧Tab: To, Cc, Bcc (when shown), Subject, then the body.
    fn step_field(&mut self, id: DraftId, from: Field, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(fields) = self.composer(id).map(|c| c.fields()) else { return };
        let Some(i) = fields.iter().position(|f| *f == from) else { return };
        match (back, i.checked_sub(1), fields.get(i + 1)) {
            (true, Some(before), _) => self.focus_mail_field(fields[before], window, cx),
            (true, None, _) => {}
            (false, _, Some(next)) => self.focus_mail_field(*next, window, cx),
            (false, _, None) => self.focus_body(id, window, cx),
        }
    }

    fn focus_body(&mut self, id: DraftId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.composer(id).and_then(|c| c.page.clone()) else { return };
        if self.active_dialog().is_none() {
            window.focus(&page.read(cx).focus_handle(cx), cx);
        }
    }

    pub(crate) fn on_compose_key(&mut self, field: Field, key: Key, ks: &Keystroke, before: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.mail.as_ref().and_then(|m| m.state.front) else { return };
        let recipients = field != Field::Subject;
        if recipients && self.chip_key(id, field, ks, before, cx) {
            return;
        }
        let m = &ks.modifiers;
        let tab = ks.key == "tab" && !m.control && !m.platform && !m.alt;
        match key {
            _ if tab => {
                if recipients && self.commit_field(id, field) {
                    self.mark_unsaved(id, cx);
                }
                self.step_field(id, field, m.shift, window, cx);
            }
            Key::Edited | Key::Text => {
                let Some(c) = self.composer_mut(id) else { return };
                c.picked = None;
                let text = c.field(field).map(|f| f.text.clone()).unwrap_or_default();
                if text == before && ks.key != crate::input::TYPED {
                    return cx.notify();
                }
                c.error = None;
                if recipients && text.contains([',', ';']) {
                    self.commit_field(id, field);
                }
                self.mark_unsaved(id, cx);
            }
            Key::Submit if recipients => {
                if self.commit_field(id, field) {
                    self.mark_unsaved(id, cx);
                }
            }
            Key::Submit => self.focus_body(id, window, cx),
            Key::Cancel => {
                if self.commit_all(id) {
                    self.mark_unsaved(id, cx);
                }
                self.leave_mail_field(window, cx);
            }
            _ => {}
        }
    }

    pub(crate) fn open_from_menu(&mut self, id: DraftId, window: &mut Window, cx: &mut Context<Self>) {
        self.open_menu_for(("mail-from", 0), MenuKind::MailFrom(id), window.mouse_position(), window, cx);
    }

    /// From: the Space's own accounts and those of every Space, never another Space's.
    pub(crate) fn mail_from_menu(&self, id: DraftId) -> Vec<MenuEntry<H>> {
        let (Some((mail, space)), Some(current)) = (self.mail_space(), self.composer(id).map(|c| c.from)) else { return Vec::new() };
        mail.accounts(space)
            .iter()
            .map(|a| {
                let from = a.id;
                MenuEntry::Item {
                    label: account_label(a),
                    checked: from == current,
                    enabled: true,
                    run: Box::new(move |this: &mut Browser<H>, _: &mut Window, cx: &mut Context<Browser<H>>| {
                        if let Some(c) = this.composer_mut(id) {
                            c.from = from;
                        }
                        this.mark_unsaved(id, cx);
                    }),
                }
            })
            .collect()
    }

    fn attach_files(&mut self, id: DraftId, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: true, prompt: Some("Attach".into()) });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picked.await {
                let _ = this.update(cx, |this, cx| this.add_attachments(id, paths, cx));
            }
        })
        .detach();
    }

    /// Files picked or dropped by the user. A folder cannot be attached, and says so.
    pub(crate) fn add_attachments(&mut self, id: DraftId, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let Some(c) = self.composer_mut(id) else { return };
        let mut folders = false;
        for path in paths {
            match file_size(&path) {
                Some(size) if !c.attachments.iter().any(|(p, _)| *p == path) => c.attachments.push((path, Some(size))),
                Some(_) => {}
                None => folders |= path.is_dir(),
            }
        }
        c.drop_over = false;
        if folders {
            self.show_toast("A folder cannot be attached: compress it first.", cx);
        }
        self.mark_unsaved(id, cx);
    }

    fn remove_attachment(&mut self, id: DraftId, i: usize, cx: &mut Context<Self>) {
        if let Some(c) = self.composer_mut(id).filter(|c| i < c.attachments.len()) {
            c.attachments.remove(i);
            self.mark_unsaved(id, cx);
        }
    }

    /// A recipient chip's right-click.
    pub(crate) fn mail_chip_menu(&self, id: DraftId, field: Field, i: usize) -> Vec<MenuEntry<H>> {
        let mut items = vec![
            menu_item("Copy Address", Box::new(move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| this.copy_chip(id, field, i, cx))),
            menu_item("Edit Address", Box::new(move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| this.edit_chip(id, field, i, window, cx))),
            MenuEntry::Separator,
        ];
        for (to, label) in [(Field::To, "Move to To"), (Field::Cc, "Move to Cc"), (Field::Bcc, "Move to Bcc")] {
            if to != field {
                items.push(menu_item(label, Box::new(move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| this.move_chip(id, field, i, to, cx))));
            }
        }
        items.push(MenuEntry::Separator);
        items.push(menu_item("Remove", Box::new(move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| this.remove_chip(id, field, i, cx))));
        items
    }

    /// An attached file's right-click. Show in Finder only reveals it: nothing here opens a file.
    pub(crate) fn mail_attachment_menu(&self, id: DraftId, i: usize) -> Vec<MenuEntry<H>> {
        let Some((path, size)) = self.composer(id).and_then(|c| c.attachments.get(i).cloned()) else { return Vec::new() };
        vec![
            MenuEntry::Item {
                label: "Show in Finder".into(),
                checked: false,
                enabled: size.is_some(),
                run: Box::new(move |_: &mut Self, _: &mut Window, cx: &mut Context<Self>| cx.reveal_path(&path)),
            },
            MenuEntry::Separator,
            menu_item("Remove", Box::new(move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| this.remove_attachment(id, i, cx))),
        ]
    }

    fn format(&mut self, id: DraftId, script: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.composer(id).and_then(|c| c.page.clone()) else { return };
        page.read(cx).eval(&script);
        if self.active_dialog().is_none() {
            window.focus(&page.read(cx).focus_handle(cx), cx);
        }
        self.mark_unsaved(id, cx);
    }

    /// A tooltip with keys the keymap does not hold: the editor's own, as ⌘B.
    fn key_tip(&self, el: Stateful<Div>, text: &'static str, keys: &'static str) -> Stateful<Div> {
        if self.prompt_shown() {
            return el;
        }
        el.tooltip(move |_, cx| cx.new(|_| Tip { text: text.into(), keys: Some(keys.into()) }).into())
    }

    /// A chip's small ×: its click removes and goes no further.
    fn chip_x(&self, key: crate::motion::Key, dim: Hsla, on_remove: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static, cx: &mut Context<Self>) -> Stateful<Div> {
        let (h, _) = self.touch(key, true);
        let (name, n) = key;
        let x = div()
            .id(key)
            .debug_selector(move || format!("{name}-{n}"))
            .flex_none()
            .px(px(3.))
            .mr(px(-3.))
            .rounded(r(4.))
            .bg(fade(surface::line().into(), h))
            .text_color(crate::theme::mix(dim, surface::ink().into(), h))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                on_remove(this, window, cx)
            }))
            .child("×");
        self.wire(x, key, true, cx)
    }

    /// A recipient: its name (or address), hover and press, picked by a click, back to text on
    /// a double-click, a right-click menu, and a drag to another of To, Cc and Bcc.
    #[allow(clippy::too_many_arguments)]
    fn recipient_chip(&self, id: DraftId, field: Field, i: usize, a: &Address, picked: bool, dim: Hsla, cx: &mut Context<Self>) -> Stateful<Div> {
        let n = ((field as u64) << 8) | i as u64;
        let key = ("mail-chip", n);
        let (h, p) = self.touch(key, true);
        let accent = self.theme().accent;
        let label: SharedString = if a.name.is_empty() { a.email.clone().into() } else { a.name.clone().into() };
        let el = div()
            .id(key)
            .debug_selector(move || format!("mail-chip-{n}"))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(5.))
            .h(px(22.))
            .px(px(8.))
            .text_size(px(12.))
            .max_w(px(280.))
            .when(ascii(), |d| d.border_1().border_color(if picked { accent } else { surface::border().into() }).when(picked, |d| d.text_color(accent)))
            .when(!ascii(), |d| {
                d.rounded(r(11.)).bg(if picked { accent } else { lean(surface::key().into(), surface::muted().into(), h, p) }).when(picked, |d| d.text_color(on_accent()))
            })
            .child(div().min_w_0().truncate().child(label.clone()))
            .child(self.chip_x(("mail-chip-x", n), if picked { on_accent() } else { dim }, move |this, _, cx| this.remove_chip(id, field, i, cx), cx))
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                if e.click_count() > 1 {
                    return this.edit_chip(id, field, i, window, cx);
                }
                this.focus_mail_field(field, window, cx);
                if let Some(c) = this.composer_mut(id) {
                    c.picked = Some((field, i));
                }
            }))
            .on_drag(DraggedChip { draft: id, field, index: i, label }, |d, _, _, cx| cx.new(|_| d.clone()));
        let el = self.with_menu(self.wire(el, key, true, cx), key, MenuKind::MailChip(id, field, i), cx);
        self.tip(el, address_text(a), None)
    }

    /// An attached file: its kind's icon, name and size, a ×, and a right-click menu. One that
    /// can no longer be read says so.
    #[allow(clippy::too_many_arguments)]
    fn attachment_chip(&self, id: DraftId, i: usize, path: &Path, size: Option<u64>, dim: Hsla, cx: &mut Context<Self>) -> impl IntoElement {
        let key = ("mail-file", i as u64);
        let (h, p) = self.touch(key, true);
        let name = file_name(path);
        let glyph = if size.is_none() { "triangle-alert" } else { file_icon(path) };
        let warn: Hsla = surface::warn().into();
        let el = div()
            .id(key)
            .debug_selector(move || format!("mail-file-{i}"))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(5.))
            .h(px(24.))
            .px(px(7.))
            .max_w(px(300.))
            .text_size(px(12.))
            .when(ascii(), |d| d.border_1().border_color(if size.is_none() { warn } else { surface::border().into() }))
            .when(!ascii(), |d| d.rounded(r(7.)).bg(lean(surface::key().into(), surface::muted().into(), h, p)))
            .child(icon(glyph, 13., if size.is_none() { warn } else { surface::icon().into() }))
            .child(div().min_w_0().truncate().child(name.clone()))
            .child(div().flex_none().text_color(if size.is_none() { warn } else { dim }).child(match size {
                Some(size) => crate::prompts::bytes(size as i64),
                None => "can't be read".into(),
            }))
            .child(self.chip_x(("mail-file-x", i as u64), dim, move |this, _, cx| this.remove_attachment(id, i, cx), cx));
        let el = self.with_menu(feel(el, key, cx), key, MenuKind::MailAttachment(id, i), cx);
        let tip = match size {
            Some(_) => name,
            None => format!("“{name}” can no longer be read. Remove it to send."),
        };
        drop_in(self.tip(el, tip, None), ("mail-file-in", i as u64))
    }

    pub(crate) fn render_composer(&self, _theme: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(c) = self.mail.as_ref().and_then(|m| m.front_draft()) else { return div().into_any_element() };
        let id = c.id;
        let paper = self.theme().paper();
        let (ink, dim): (Hsla, Hsla) = (surface::ink().into(), surface::muted().into());
        let accounts = self.mail_space().map(|(m, s)| m.accounts(s)).unwrap_or_default();
        let from = accounts.iter().find(|a| a.id == c.from).map_or_else(|| "—".to_owned(), account_label);
        let space_name = self.active_space().map(|s| s.name.clone()).unwrap_or_default();
        let subject = if c.subject.text.trim().is_empty() { "New message".to_owned() } else { c.subject.text.trim().to_owned() };
        let label = |text: &'static str| {
            div().w(px(52.)).flex_none().text_size(px(12.)).text_color(dim).child(if ascii() { text.to_uppercase() } else { text.to_owned() })
        };
        let row = || div().flex().items_start().gap(px(8.)).px(px(16.)).py(px(5.)).border_b_1().border_color(surface::line());

        let title = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(16.))
            .py(px(10.))
            .border_b_1()
            .border_color(surface::line())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().text_size(px(15.)).font_weight(gpui::FontWeight::SEMIBOLD).truncate().child(subject))
                    .child(div().text_size(px(11.)).text_color(dim).truncate().child(format!("draft · {space_name}"))),
            )
            .child(self.tip(
                self.pressable(("mail-compose-close", 0), Look::Icon("x"), true, &paper, cx).on_click(cx.listener(move |this, _, _, cx| this.request_close_draft(id, cx))),
                "Close",
                Some(Box::new(crate::actions::CloseTab)),
            ));

        let mut format = div().flex().flex_wrap().items_center().gap(px(4.)).px(px(16.)).py(px(6.)).border_b_1().border_color(surface::line());
        let commands = [
            ("B", "bold", "Bold", "⌘B"),
            ("I", "italic", "Italic", "⌘I"),
            ("U", "underline", "Underline", "⌘U"),
            ("•", "insertUnorderedList", "Bulleted List", ""),
            ("1.", "insertOrderedList", "Numbered List", ""),
        ];
        for (n, (text, command, name, keys)) in commands.into_iter().enumerate() {
            let script = format!("{EDITOR_DOCUMENT}.execCommand('{command}')");
            let el = self
                .mail_button("mail-format", n as u64, false, cx)
                .min_w(px(28.))
                .when(n == 0, |d| d.font_weight(gpui::FontWeight::BOLD))
                .when(n == 1, |d| d.italic())
                .when(n == 2, |d| d.underline())
                .on_click(cx.listener(move |this, _, window, cx| this.format(id, script.clone(), window, cx)))
                .child(text);
            format = format.child(if keys.is_empty() { self.tip(el, name, None) } else { self.key_tip(el, name, keys) });
        }
        // ponytail: the toolbar does not show the selection's state — the ceiling is a page-to-host channel, which ABI 17 could carry
        let link = self
            .mail_button("mail-format", 5, false, cx)
            .on_click(cx.listener(move |this, _, window, cx| this.format(id, link_script(), window, cx)))
            .child(if ascii() { "↗Link".into_any_element() } else { icon("link", 12., surface::icon().into()).into_any_element() })
            .when(!ascii(), |d| d.child("Link"));
        let attach = self.pressable(("mail-attach", 0), Look::Icon("paperclip"), true, &paper, cx).on_click(cx.listener(move |this, _, _, cx| this.attach_files(id, cx)));
        format = format
            .child(self.tip(link, "Link: select a web address in the message, then click", None))
            .child(div().flex_1())
            .child(self.tip(attach, "Attach Files… (or drop them on the message)", None));
        let format = if ascii() {
            div().child(div().px(px(16.)).pt(px(6.)).child(ascii::rule_label("MESSAGE", dim))).child(format)
        } else {
            div().child(format)
        };

        let from_key = ("mail-from", 0);
        let from_button = self
            .pressable(from_key, Look::Quiet, true, &paper, cx)
            .min_w_0()
            .max_w(px(420.))
            .text_size(px(13.))
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| this.open_menu_for(from_key, MenuKind::MailFrom(id), e.position(), window, cx)))
            .child(div().min_w_0().truncate().child(from))
            .child(icon("chevron-down", 12., surface::icon().into()));
        let from_row = row().child(label("From")).child(div().flex_1().min_w_0().flex().mt(px(-4.)).mb(px(-4.)).child(self.tip(from_button, "Send from", None)));

        let accent = paper.accent;
        let recipient_row = |field: Field, name: &'static str, cx: &mut Context<Self>| {
            let chips = c.chips(field).iter().enumerate().map(|(i, a)| self.recipient_chip(id, field, i, a, c.picked == Some((field, i)), dim, cx)).collect::<Vec<_>>();
            let more = (field == Field::To && !c.cc_open()).then(|| {
                let el = self.pressable(("mail-cc-toggle", 0), Look::Text, true, &paper, cx).on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(c) = this.composer_mut(id) {
                        c.show_cc = true;
                    }
                    this.focus_mail_field(Field::Cc, window, cx);
                }));
                self.tip(el.child("Cc Bcc"), "Show Cc and Bcc", None)
            });
            let focused = self.mail.as_ref().is_some_and(|m| m.field == field && m.field_focus.is_focused(window));
            let rest = c.leftover(field);
            let invalid = !focused && !rest.is_empty();
            let placeholder = if c.chips(field).is_empty() { "Recipients" } else { "" };
            let text = div()
                .id(("mail-recipients", field as u64))
                .flex()
                .flex_1()
                .min_w(px(140.))
                .child(self.render_mail_field(field, placeholder, if invalid { surface::warn().into() } else { ink }, dim, window, cx));
            let text = if invalid { self.tip(text, format!("“{rest}” is not an email address"), None) } else { text };
            row()
                .capture_any_mouse_down(cx.listener(move |this, _, _, cx| {
                    let others = RECIPIENTS.into_iter().filter(|f| *f != field);
                    if others.fold(false, |any, f| this.commit_field(id, f) | any) {
                        this.mark_unsaved(id, cx);
                    }
                }))
                .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, window, cx| this.focus_mail_field(field, window, cx)))
                .drag_over::<DraggedChip>(move |s, d, _, _| if d.field == field { s } else { s.bg(fade(accent, 0.08)) })
                .on_drop(cx.listener(move |this, d: &DraggedChip, _, cx| this.move_chip(d.draft, d.field, d.index, field, cx)))
                .child(label(name))
                .child(div().flex_1().min_w_0().flex().flex_wrap().items_center().gap(px(4.)).children(chips).child(text))
                .children(more)
        };
        let to_row = recipient_row(Field::To, "To", cx);
        let cc_rows = c.cc_open().then(|| div().child(recipient_row(Field::Cc, "Cc", cx)).child(recipient_row(Field::Bcc, "Bcc", cx)));
        let subject_row = row().child(label("Subject")).child(self.render_mail_field(Field::Subject, "Subject", ink, dim, window, cx));

        let dropping = c.drop_over && cx.has_active_drag();
        let attachments = (!c.attachments.is_empty() || dropping).then(|| {
            let chips = c.attachments.iter().enumerate().map(|(i, (path, size))| self.attachment_chip(id, i, path, *size, dim, cx).into_any_element()).collect::<Vec<_>>();
            let total: u64 = c.attachments.iter().filter_map(|(_, s)| *s).sum();
            let large = (total > LARGE).then(|| {
                div()
                    .text_size(px(11.5))
                    .text_color(surface::warn())
                    .child(format!("{} in all: many servers refuse a message over 25 MB.", crate::prompts::bytes(total as i64)))
            });
            let target = dropping.then(|| {
                div()
                    .debug_selector(|| "mail-drop-target".into())
                    .h(px(24.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(12.))
                    .text_color(accent)
                    .border_1()
                    .border_dashed()
                    .border_color(accent)
                    .when(!ascii(), |d| d.rounded(r(7.)).bg(fade(accent, 0.06)))
                    .child(icon("paperclip", 12., accent))
                    .child("Drop to attach")
            });
            row().child(label("Attach")).child(div().flex_1().min_w_0().flex().flex_wrap().items_center().gap(px(4.)).children(chips).children(target).children(large))
        });

        let body = div().flex_1().min_h_0().children(c.page.as_ref().map(|page| page.update(cx, |p, cx| p.render(window, cx))));

        let notice = c.error.clone().map(|text| {
            let line = div()
                .debug_selector(|| "mail-compose-error".into())
                .flex()
                .items_center()
                .gap(px(6.))
                .px(px(16.))
                .py(px(6.))
                .text_size(px(12.))
                .text_color(surface::warn())
                .child(icon("triangle-alert", 13., surface::warn().into()))
                .child(text);
            drop_in(line, ("mail-compose-error", id.0))
        });
        let ask = c.ask_close.then(|| {
            let save = self.mail_button("mail-ask-save", 0, true, cx).on_click(cx.listener(move |this, _, _, cx| this.save_and_close(id, cx))).child("Save");
            let drop = self.mail_button("mail-ask-drop", 0, false, cx).on_click(cx.listener(move |this, _, _, cx| this.drop_changes(id, cx))).child("Don't save");
            let cancel = self.mail_button("mail-ask-cancel", 0, false, cx).on_click(cx.listener(move |this, _, window, cx| this.cancel_close(id, window, cx))).child("Cancel");
            let sheet = div()
                .id("mail-close-ask")
                .debug_selector(|| "mail-close-ask".into())
                .track_focus(&c.ask_focus)
                // As a field's: the list's single keys (↩ opens, ⌫ deletes, e archives) stay off.
                .key_context("MailField")
                .on_key_down(cx.listener(move |this, e: &KeyDownEvent, window, cx| this.on_ask_key(id, &e.keystroke, window, cx)))
                .occlude()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .px(px(16.))
                .py(px(8.))
                .border_t_1()
                .border_color(surface::line())
                .bg(surface::key())
                .child(div().flex_1().text_size(px(12.)).child("Save changes to this draft?"))
                .child(self.key_tip(save, "Save", "↩"))
                .child(self.key_tip(drop, "Don't Save", "⌘⌫"))
                .child(self.key_tip(cancel, "Cancel", "esc"));
            drop_in(sheet, ("mail-close-ask-in", id.0))
        });

        let blocker = c.blocker(&accounts);
        let status = if c.sending {
            "sending…".to_owned()
        } else if c.dirty {
            "unsaved".to_owned()
        } else {
            saved_label(c.saved_at)
        };
        let send = self
            .mail_button("mail-send", 0, true, cx)
            .debug_selector(|| "mail-send".into())
            .when(blocker.is_some() || c.sending, |d| d.opacity(0.55))
            .when(c.sending, |d| d.child(spinner(12., surface::bg().into())))
            .on_click(cx.listener(move |this, _, window, cx| this.send_draft(id, window, cx)))
            .child(if c.sending { "Sending…" } else { "Send" })
            .when(!c.sending, |d| d.child(div().opacity(0.6).child("⌘↩")));
        let send = match blocker {
            Some((why, _)) => self.tip(send, why, None),
            None => self.tip(send, "Send", Some(Box::new(crate::actions::SendMessage))),
        };
        let footer = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .px(px(16.))
            .py(px(10.))
            .border_t_1()
            .border_color(surface::line())
            .child(send)
            .child(self.mail_button("mail-save", 0, false, cx).on_click(cx.listener(move |this, _, _, cx| this.save_draft_now(id, cx))).child("Save draft"))
            .child(self.tip(
                self.mail_button("mail-discard", 0, false, cx).on_click(cx.listener(move |this, _, _, cx| this.discard(id, cx))).child("Discard"),
                "Delete this draft (it can be undone)",
                None,
            ))
            .child(div().flex_1())
            .child(div().text_size(px(12.)).text_color(dim).child(status));

        div()
            .id(("mail-composer", id.0))
            .debug_selector(|| "mail-composer".into())
            .size_full()
            .flex()
            .flex_col()
            .bg(surface::bg())
            .text_color(ink)
            .on_drag_move(cx.listener(move |this, e: &DragMoveEvent<ExternalPaths>, _, cx| {
                let over = e.bounds.contains(&e.event.position);
                if let Some(c) = this.composer_mut(id).filter(|c| c.drop_over != over) {
                    c.drop_over = over;
                    cx.notify();
                }
            }))
            .on_drop(cx.listener(move |this, paths: &ExternalPaths, _, cx| this.add_attachments(id, paths.paths().to_vec(), cx)))
            .child(title)
            .child(format)
            .child(from_row)
            .child(to_row)
            .children(cc_rows)
            .child(subject_row)
            .children(attachments)
            .child(body)
            .children(notice)
            .children(ask)
            .child(footer)
            .into_any_element()
    }
}
