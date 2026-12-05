//! A draft in its own tab, across the mail view (mocks A3/B3; WP-J).

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use baa_mail::{Account, AccountId, Address, Draft, DraftId, MessageId, Preview, Tab};
use baa_web::{DocumentKind, PageHandle, WebHost};
use gpui::{Context, Entity, FocusHandle, Keystroke, Window};

use super::Field;
use crate::{
    browser::Browser,
    input::{Key, TextField},
};

mod attachments;
mod recipients;
mod view;

use recipients::split_addresses;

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
    /// When it was last saved, on the wall clock: shown as a time of day, which nothing has
    /// to redraw as it ages.
    saved_at: Option<u64>,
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

const BODY_SCRIPT: &str = "(() => { const b = frames[0].document.body; return { html: b.innerHTML, text: b.innerText }; })()";

impl<H: WebHost> Browser<H> {
    fn composer(&self, id: DraftId) -> Option<&Composer<H>> {
        self.mail.as_ref()?.drafts.iter().find(|d| d.id == id)
    }

    fn composer_mut(&mut self, id: DraftId) -> Option<&mut Composer<H>> {
        self.mail.as_mut()?.drafts.iter_mut().find(|d| d.id == id)
    }

    fn make_composer(&self, id: DraftId, draft: &Draft, opened: bool, window: &mut Window, cx: &mut Context<Self>) -> Option<Composer<H>> {
        let profile = self.mail_space().and(self.active_space())?.profile;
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
        self.open_draft(Draft::new(from), window, cx);
        self.focus_mail_field(Field::To, window, cx);
    }

    /// Opens `draft` (a new one, a reply, a forward) as a tab in front.
    pub(crate) fn open_draft(&mut self, draft: Draft, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mail) = self.mail_space().map(|(m, _)| m.clone()) else { return };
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
        let (window, this) = (self.window_handle(), cx.entity().downgrade());
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| this.update(cx, |b, cx| b.focus_unless_prompt(&focus, window, cx)));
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

    /// Discard: the draft goes, with an Undo that opens it again as it was, in the Space it
    /// was discarded in only.
    // ponytail: an Undo pressed in another Space leaves the draft deleted; putting it back
    // there would write mail from a Space that may be incognito.
    pub(crate) fn discard(&mut self, id: DraftId, cx: &mut Context<Self>) {
        self.read_body(id, cx, move |this, cx| {
            let (Some(draft), Some((mail, space))) = (this.composer(id).map(|c| c.draft()), this.mail_space()) else { return };
            mail.discard_draft(id);
            this.close_composer(id, cx);
            this.show_toast_action(
                "Draft deleted",
                "Undo",
                move |this, window, cx| {
                    if this.mail_space().map(|(_, s)| s) == Some(space) {
                        this.open_draft(Draft { id: None, ..draft }, window, cx);
                    }
                },
                cx,
            );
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
            c.saved_at = Some(super::now_secs());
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
        self.focus_unless_prompt(&page.read(cx).focus_handle(cx), window, cx);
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
                if self.commit_fields(id, RECIPIENTS) {
                    self.mark_unsaved(id, cx);
                }
                self.leave_mail_field(window, cx);
            }
            _ => {}
        }
    }

    pub(super) fn format(&mut self, id: DraftId, script: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.composer(id).and_then(|c| c.page.clone()) else { return };
        page.read(cx).eval(&script);
        self.focus_unless_prompt(&page.read(cx).focus_handle(cx), window, cx);
        self.mark_unsaved(id, cx);
    }
}
