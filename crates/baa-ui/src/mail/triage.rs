//! Acting on conversations from the list: read, flag, archive, move, delete, from a row's
//! buttons, its menu, a swipe, the command row or the keys. Archive, Move and Delete wait out
//! their toast's Undo, with the conversation held out of every list meanwhile.

use baa_mail::{AccountId, Action, FolderId, Hold, MailSpace, MessageId, Role, Tab, ThreadId};
use baa_web::WebHost;
use gpui::{ClipboardItem, Context, ScrollWheelEvent, TouchPhase, Window};

use super::{mail_changed, nav::item};
use crate::{
    browser::{menus::MenuEntry, Browser},
    motion::Feel,
    tools::UNDO_FOR,
};

/// How far a row follows the fingers before letting go acts on it.
pub(crate) const SWIPE_COMMIT: f32 = 80.;
const SWIPE_MAX: f32 = 140.;

/// A two-finger swipe on a row: `horizontal` is decided by its first movement, and a vertical
/// one is left to the list's scroll.
pub(crate) struct Swipe {
    pub(crate) thread: ThreadId,
    pub(crate) dx: f32,
    pub(crate) horizontal: Option<bool>,
}

pub(crate) fn swipe_key(thread: ThreadId) -> crate::motion::Key {
    ("mail-swipe", thread.0)
}

impl<H: WebHost> Browser<H> {
    /// The conversation the keys and the command row act on: none with a draft in front.
    pub(crate) fn selected_thread(&self) -> Option<ThreadId> {
        let ui = self.mail.as_ref()?;
        if matches!(ui.state.tab(), Tab::Draft(_)) {
            return None;
        }
        ui.state.selected
    }

    /// The Archive of `account`, unless the list shows it: there is nowhere to archive to.
    pub(crate) fn archive_of(&self, account: AccountId) -> Option<FolderId> {
        let (ui, (mail, space)) = (self.mail.as_ref()?, self.mail_space()?);
        let archive = mail.folders(space).into_iter().find(|f| f.account == account && f.role == Role::Archive)?.id;
        (ui.state.folder != Some(archive)).then_some(archive)
    }

    pub(crate) fn act_on_selected_thread(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(thread) = self.selected_thread() {
            self.act_on_thread(thread, action, window, cx);
        }
    }

    pub(crate) fn toggle_read_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(thread) = self.selected_thread() {
            self.toggle_read(thread, window, cx);
        }
    }

    pub(crate) fn toggle_flag_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(thread) = self.selected_thread() {
            self.toggle_flag(thread, window, cx);
        }
    }

    pub(crate) fn toggle_read(&mut self, thread: ThreadId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ui) = &self.mail else { return };
        let unread = ui.mail.conversation(thread).iter().any(|m| m.unread);
        self.act_on_thread(thread, Action::Read(unread), window, cx);
    }

    pub(crate) fn toggle_flag(&mut self, thread: ThreadId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ui) = &self.mail else { return };
        let flagged = ui.mail.conversation(thread).iter().any(|m| m.flagged);
        self.act_on_thread(thread, Action::Flag(!flagged), window, cx);
    }

    /// `action` on every message of the conversation. Read and Flag happen at once; the others
    /// take it out of the list and wait for the toast's Undo.
    pub(crate) fn act_on_thread(&mut self, thread: ThreadId, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ui) = &mut self.mail else { return };
        let messages = ui.mail.conversation(thread);
        let Some(account) = messages.last().map(|m| m.account) else { return };
        let ids: Vec<MessageId> = messages.iter().map(|m| m.id).collect();
        if let Action::Read(_) | Action::Flag(_) = action {
            ui.mail.act(&ids, action);
            if let Some(reader) = ui.reader.as_mut().filter(|r| r.thread == thread) {
                reader.messages = ui.mail.conversation(thread);
            }
            return cx.notify();
        }
        if action == Action::Archive && self.archive_of(account).is_none() {
            return self.show_toast("This account has no Archive folder", cx);
        }
        let text = self.removed_text(account, action);
        let Some(hold) = self.remove_thread(thread, window, cx) else { return };
        mail_changed(account, cx);
        let (Some(mail), Some((_, space))) = (self.mail.as_ref().map(|m| m.mail.clone()), self.mail_space()) else { return };
        self.show_toast_action(text, "Undo", move |this, window, cx| this.undo_remove(thread, hold, account, space, window, cx), cx);
        // On the executor, not the window, so it happens even if the window closes first.
        // ponytail: quitting within the Undo time leaves the conversation where it was.
        cx.spawn(async move |_, cx| {
            cx.background_executor().timer(UNDO_FOR).await;
            if mail.release(&[thread], hold) {
                mail.act(&ids, action);
            }
            cx.update(|cx| mail_changed(account, cx));
        })
        .detach();
    }

    fn removed_text(&self, account: AccountId, action: Action) -> String {
        let folders = self.mail_space().map(|(mail, space)| mail.folders(space)).unwrap_or_default();
        let shown = self.mail.as_ref().and_then(|m| m.state.folder);
        match action {
            Action::Archive => "Archived".into(),
            Action::Move(to) => format!("Moved to {}", folders.iter().find(|f| f.id == to).map_or("another folder", |f| f.name.as_str())),
            _ if folders.iter().any(|f| f.account == account && f.role == Role::Trash && Some(f.id) != shown) => "Moved to Trash".into(),
            _ => "Deleted".into(),
        }
    }

    /// Holds the conversation out of the list, which closes up over its row; if it was the
    /// selected one, the next takes its place.
    fn remove_thread(&mut self, thread: ThreadId, window: &mut Window, cx: &mut Context<Self>) -> Option<Hold> {
        let ui = self.mail.as_mut()?;
        let view = ui.view();
        let at = view.as_ref().and_then(|v| ui.mail.position(v, thread));
        let hold = ui.mail.hold(&[thread]);
        if let Some(at) = at {
            ui.closing = at;
        }
        let next = match (&view, at) {
            (Some(view), Some(at)) if ui.state.selected == Some(thread) => {
                let count = ui.mail.count(view);
                (count > 0).then(|| ui.mail.rows(view, at.min(count - 1)..count)).and_then(|r| r.first().map(|r| r.thread))
            }
            _ => None,
        };
        let was_selected = ui.state.selected == Some(thread);
        if at.is_some() {
            self.motion.from(("mail-close", 0), Feel::Glide, 1., 0.);
        }
        self.motion.forget("mail-swipe");
        if was_selected {
            self.select_quietly(next, window, cx);
        }
        cx.notify();
        Some(hold)
    }

    /// Selects `thread` the way the list is showing: in the reading pane or the open preview,
    /// else only as the list's highlight (a narrow list, where opening it is ↩ or a click).
    fn select_quietly(&mut self, thread: Option<ThreadId>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ui) = &mut self.mail else { return };
        match thread {
            Some(thread) if ui.reader.is_some() || ui.wide() => self.show_thread(thread, window, cx),
            Some(thread) => {
                ui.state.selected = Some(thread);
                ui.save_view();
            }
            None => {
                ui.drop_reader();
                ui.save_view();
                self.show_mail_documents(cx);
            }
        }
    }

    /// The conversation is back in its list; it is selected again only in the Space it left
    /// from, since another Space may not own its account, and an incognito one has no mail.
    fn undo_remove(&mut self, thread: ThreadId, hold: Hold, account: AccountId, space: MailSpace, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ui) = &self.mail else { return };
        if !ui.mail.release(&[thread], hold) {
            return;
        }
        mail_changed(account, cx);
        if self.mail_space().map(|(_, s)| s) != Some(space) {
            return;
        }
        self.select_quietly(Some(thread), window, cx);
        self.scroll_to_selected(cx);
    }

    fn scroll_to_selected(&mut self, cx: &mut Context<Self>) {
        let Some(ui) = &mut self.mail else { return };
        let (Some(view), Some(thread)) = (ui.view(), ui.state.selected) else { return };
        if let Some(at) = ui.mail.position(&view, thread) {
            ui.list.scroll_to_item(at, gpui::ScrollStrategy::Nearest);
        }
        cx.notify();
    }

    /// ↓ and j (`by` 1), ↑ and k (-1): the next conversation, scrolled into view. With none
    /// selected, the first.
    pub(crate) fn step_selection(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        if self.mail.as_ref().is_some_and(|m| matches!(m.state.tab(), Tab::Draft(_))) {
            return;
        }
        let Some(ui) = &mut self.mail else { return };
        let Some(view) = ui.view() else { return };
        let count = ui.mail.count(&view);
        if count == 0 {
            return;
        }
        let at = ui.state.selected.and_then(|t| ui.mail.position(&view, t));
        let next = at.map_or(0, |at| at.saturating_add_signed(by).min(count - 1));
        if Some(next) == at {
            return;
        }
        let Some(thread) = ui.mail.rows(&view, next..next + 1).first().map(|r| r.thread) else { return };
        let narrow_list = ui.state.tab() == Tab::List && !ui.wide();
        if narrow_list {
            ui.drop_reader();
            self.show_mail_documents(cx);
        }
        self.select_quietly(Some(thread), window, cx);
        self.scroll_to_selected(cx);
    }

    /// ↩ in a narrow list: the highlighted conversation opens in the preview tab.
    pub(crate) fn open_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ui) = &self.mail else { return };
        if let (Tab::List, false, Some(thread)) = (ui.state.tab(), ui.wide(), ui.state.selected) {
            self.select_thread(thread, window, cx);
        }
    }

    /// A two-finger swipe over a row: fingers left archive it (or delete it where there is no
    /// Archive), fingers right mark it read or unread. A mostly vertical swipe is the list's.
    pub(crate) fn on_row_scroll(&mut self, thread: ThreadId, event: &ScrollWheelEvent, window: &mut Window, cx: &mut Context<Self>) {
        let gpui::ScrollDelta::Pixels(delta) = event.delta else { return };
        let Some(ui) = &mut self.mail else { return };
        let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
        match event.touch_phase {
            TouchPhase::Started => ui.swipe = Some(Swipe { thread, dx: 0., horizontal: None }),
            TouchPhase::Moved => {
                let Some(swipe) = &mut ui.swipe else {
                    // A swipe's momentum: the list would turn it into a vertical scroll.
                    if dx.abs() > dy.abs() {
                        cx.stop_propagation();
                    }
                    return;
                };
                if swipe.horizontal.is_none() && (dx, dy) != (0., 0.) {
                    swipe.horizontal = Some(dx.abs() > dy.abs());
                }
                if swipe.horizontal != Some(true) {
                    return;
                }
                cx.stop_propagation();
                swipe.dx = (swipe.dx + dx).clamp(-SWIPE_MAX, SWIPE_MAX);
                let (key, at) = (swipe_key(swipe.thread), swipe.dx);
                self.motion.from(key, Feel::Glide, at, at);
                cx.notify();
            }
            TouchPhase::Ended | TouchPhase::Cancelled => {
                let Some(swipe) = ui.swipe.take() else { return };
                if swipe.horizontal != Some(true) {
                    return;
                }
                cx.stop_propagation();
                self.motion.from(swipe_key(swipe.thread), Feel::Glide, swipe.dx, 0.);
                cx.notify();
                if event.touch_phase == TouchPhase::Cancelled || swipe.dx.abs() < SWIPE_COMMIT {
                    return;
                }
                if swipe.dx > 0. {
                    return self.toggle_read(swipe.thread, window, cx);
                }
                let account = ui.mail.conversation(swipe.thread).last().map(|m| m.account);
                let action = match account.and_then(|a| self.archive_of(a)) {
                    Some(_) => Action::Archive,
                    None => Action::Delete,
                };
                self.act_on_thread(swipe.thread, action, window, cx);
            }
        }
    }

    pub(crate) fn mail_row_menu(&self, thread: ThreadId) -> Vec<MenuEntry<H>> {
        let Some(ui) = &self.mail else { return Vec::new() };
        let messages = ui.mail.conversation(thread);
        let Some(newest) = messages.last() else { return Vec::new() };
        let (unread, flagged) = (messages.iter().any(|m| m.unread), messages.iter().any(|m| m.flagged));
        let email = newest.from.email.clone();
        let act = |action: Action| move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| this.act_on_thread(thread, action, window, cx);
        let answer = |all: Option<bool>| {
            move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                this.select_thread(thread, window, cx);
                match all {
                    Some(all) => this.reply_to_selected(all, window, cx),
                    None => this.forward_selected(window, cx),
                }
            }
        };
        vec![
            item("Reply", true, answer(Some(false))),
            item("Reply All", true, answer(Some(true))),
            item("Forward", true, answer(None)),
            MenuEntry::Separator,
            item(if unread { "Mark as Read" } else { "Mark as Unread" }, true, act(Action::Read(unread))),
            item(if flagged { "Unflag" } else { "Flag" }, true, act(Action::Flag(!flagged))),
            MenuEntry::Separator,
            item("Archive", self.archive_of(newest.account).is_some(), act(Action::Archive)),
            MenuEntry::Submenu("Move to".into(), self.move_entries(thread, newest.account)),
            item("Delete", true, act(Action::Delete)),
            MenuEntry::Separator,
            // An address is only text on the clipboard: nothing here opens or loads it.
            item("Copy Sender's Address", !email.is_empty(), move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(email.clone()))),
        ]
    }

    pub(crate) fn mail_list_menu(&self) -> Vec<MenuEntry<H>> {
        let (Some(ui), Some((mail, space))) = (&self.mail, self.mail_space()) else { return Vec::new() };
        let Some(view) = ui.view() else { return Vec::new() };
        let unread = mail.unread(&view) > 0;
        vec![
            item("New Message", true, |this, window, cx| this.new_message(window, cx)),
            item("Check for New Mail", true, move |this, _, _| {
                if let Some(ui) = &this.mail {
                    ui.mail.check_now(space);
                }
            }),
            item("Mark All as Read", unread, move |this, _, cx| {
                if let Some(ui) = &this.mail {
                    ui.mail.read_all(&view);
                }
                cx.notify();
            }),
        ]
    }
}
