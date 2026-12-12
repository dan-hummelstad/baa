//! The selected conversation: the reading pane beside the list in a wide mail view, the
//! preview tab in a narrow one (mocks A2/B2, right; WP-I). A message's HTML reaches Chromium only as a
//! message document (PLAN-mail.md §6), made afresh for each message and again when the user
//! allows its remote images: a document's policy is fixed when it is made.

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use baa_mail::{Action, Address, Attachment, BodyState, Message, MessageId, SyncState, Tab, ThreadId};
use baa_model::RemoteImages;
use baa_web::{DocumentKind, PageEvent, PageHandle, WebHost};
use gpui::{div, prelude::*, px, Animation, AnimationExt, AnyElement, Context, Div, Entity, SharedString, Subscription, Transformation, Window};

use super::{address_text, display_name};
use crate::{
    actions::{NewMessage, NextMessage, PreviousMessage},
    browser::{appear, menus::MenuEntry, plain_text, Browser, MenuKind},
    controls::{keys_for, view_state, Look, State},
    icons::icon,
    input::TextField,
    theme::{ascii, r, surface, Theme},
};

const EARLIER_ROW: f32 = 28.;

pub(super) mod attachments;
mod reply;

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

#[derive(Clone)]
pub(crate) enum ReaderMenu {
    Person(Address),
    Subject,
    Attachment(usize),
    Message(MessageId),
}

fn people(list: &[Address]) -> String {
    list.iter().map(|a| a.email.as_str()).collect::<Vec<_>>().join(", ")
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
        if self.mail_space().is_none() {
            return;
        }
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
        let Some(profile) = self.mail_space().and(self.active_space()).map(|s| s.profile) else { return };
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
        let html = match &reader.body {
            BodyState::Here(body) if !body.html.is_empty() => Some(&body.html),
            _ => None,
        };
        if let Some(html) = html {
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

    pub(crate) fn reader_menu(&self, menu: &ReaderMenu) -> Vec<MenuEntry<H>> {
        let Some(reader) = self.mail.as_ref().and_then(|m| m.reader.as_ref()) else { return Vec::new() };
        let Some(message) = reader.message() else { return Vec::new() };
        match menu {
            ReaderMenu::Person(a) => {
                let mut items = vec![MenuEntry::copy("Copy Address", a.email.clone())];
                if !a.name.is_empty() {
                    items.push(MenuEntry::copy("Copy Name and Address", address_text(a)));
                }
                let (to, from) = (a.clone(), message.account);
                items.push(MenuEntry::Separator);
                items.push(MenuEntry::item(format!("New Message to {}", a.email), move |this, window, cx| this.new_message_to(to.clone(), from, window, cx)));
                items
            }
            ReaderMenu::Subject => vec![MenuEntry::copy("Copy Subject", message.subject.clone())],
            &ReaderMenu::Attachment(part) => {
                let Some(att) = reader.attachment(part) else { return Vec::new() };
                let mut items = Vec::new();
                match reader.saved_at(part).cloned() {
                    Some(path) => items.push(MenuEntry::item("Show in Finder", move |_, _, cx| cx.reveal_path(&path))),
                    None => {
                        let armed = reader.save_anyway.is_some_and(|(p, _)| p == part);
                        items.push(MenuEntry::item(if armed { "Save Anyway" } else { "Save" }, move |this, window, cx| this.save_attachment(part, window, cx)));
                        if !att.dangerous {
                            items.push(MenuEntry::item("Save As…", move |this, _, cx| this.save_attachment_as(part, cx)));
                        }
                    }
                }
                items.push(MenuEntry::Separator);
                items.push(MenuEntry::copy("Copy Name", plain_text(&att.name)));
                items
            }
            &ReaderMenu::Message(id) => {
                let Some(m) = reader.messages.iter().find(|m| m.id == id) else { return Vec::new() };
                let show = MenuEntry::item("Show Message", move |this, window, cx| this.show_message(id, false, None, window, cx)).enabled(id != reader.shown);
                vec![show, MenuEntry::copy("Copy Sender's Address", m.from.email.clone())]
            }
        }
    }

    pub(crate) fn render_reader(&self, paper: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(mail) = &self.mail else { return div().into_any_element() };
        let Some(reader) = &mail.reader else { return self.render_no_selection(cx) };
        let Some(message) = reader.message() else { return div().into_any_element() };
        let body = match &reader.body {
            BodyState::Here(body) => Some(body),
            _ => None,
        };
        let banner = body.filter(|b| b.has_remote_images && !reader.remote_images && self.settings.mail.remote_images == RemoteImages::Ask).map(|_| self.render_images_banner(message, reader.shown, paper, cx));
        let attachments = body.filter(|b| !b.attachments.is_empty()).map(|b| self.render_attachments(reader, &b.attachments, paper, cx));
        let earlier = (reader.messages.len() > 1).then(|| self.render_earlier(reader, paper, cx));
        div()
            .size_full()
            .flex()
            .flex_col()
            .text_color(surface::ink())
            .child(appear(self.render_message_header(reader, message, cx), ("mail-header", reader.shown.0), 180, 0.))
            .children(banner)
            .child(self.render_message_content(reader, message, paper, window, cx))
            .children(attachments)
            .children(earlier)
            .child(self.render_quick_reply(paper, window, cx))
            .child(div().h(px(12.)))
            .into_any_element()
    }

    /// The reading pane with nothing in it: what waits in the list, and the keys that move
    /// through it.
    fn render_no_selection(&self, cx: &mut Context<Self>) -> AnyElement {
        let (title, n, of_unread) = self.list_title();
        let waiting = of_unread.then(|| if n == 0 { format!("Nothing unread in {title}") } else { format!("{n} unread in {title}") });
        let hints: [(&str, Box<dyn gpui::Action>); 3] = [("Next", Box::new(NextMessage)), ("Previous", Box::new(PreviousMessage)), ("New message", Box::new(NewMessage))];
        let hints = hints.into_iter().filter_map(|(label, action)| {
            let keys = keys_for(&*action, cx)?;
            let cap = div().h(px(18.)).px(px(5.)).flex().items_center().text_size(px(10.5)).when(!ascii(), |d| d.rounded(r(5.)).bg(surface::key())).child(keys);
            Some(div().flex().items_center().gap(px(5.)).child(cap).child(label))
        });
        let mark = div().size(px(64.)).mb(px(10.)).flex().items_center().justify_center().when(!ascii(), |d| d.rounded(r(20.)).bg(surface::key())).child(icon("mail-open", 26., surface::icon().into()));
        let el = div()
            .debug_selector(|| "mail-no-selection".into())
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(4.))
            .child(mark)
            .child(div().text_size(px(15.)).font_weight(gpui::FontWeight::SEMIBOLD).child("No message selected"))
            .children(waiting.map(|line| div().text_size(px(12.5)).text_color(surface::muted()).child(line)))
            .child(div().mt(px(14.)).flex().flex_wrap().justify_center().gap_x(px(14.)).gap_y(px(6.)).text_size(px(11.5)).text_color(surface::muted()).children(hints));
        appear(el, "mail-no-selection", 220, 0.).into_any_element()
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
            .line_clamp(2)
            .text_size(px(if ascii() { 15. } else { 20. }))
            .line_height(px(if ascii() { 20. } else { 26. }))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .child(subject.clone());
        let subject_el = if subject.chars().count() > 90 { self.tip(subject_el, subject, None) } else { subject_el };
        let subject_el = self.with_menu(subject_el, ("mail-subject", 0), MenuKind::MailReader(ReaderMenu::Subject), cx);
        let thread = (count > 1).then(|| div().flex_none().h(px(18.)).mt(px(4.)).px(px(7.)).flex().items_center().rounded_full().bg(surface::key()).text_size(px(11.)).text_color(surface::muted()).child(format!("{count} messages")));

        let dot = account.filter(|_| accounts.len() > 1).map(|i| {
            let dot = div().id("mail-account-dot").size(px(7.)).flex_none().rounded_full().bg(crate::mail::list::account_colour(i));
            self.tip(dot, accounts[i].address.clone(), None)
        });
        let (key, kind) = person(("mail-sender", 0), &message.from);
        let name = self.with_menu(
            div().id("mail-sender-name").min_w_0().truncate().text_size(px(13.5)).font_weight(gpui::FontWeight::SEMIBOLD).child(display_name(&message.from).to_owned()),
            key,
            kind.clone(),
            cx,
        );
        // The real address always, never cut: a display name proves nothing.
        let address = self.with_menu(
            div().id("mail-sender-address").debug_selector(|| "mail-sender-address".into()).flex_none().text_size(px(12.)).text_color(surface::muted()).child(message.from.email.clone()),
            key,
            kind,
            cx,
        );
        let date = self.tip(
            div().id("mail-date").flex_none().text_size(px(11.5)).text_color(surface::muted()).child(crate::mail::list::when(message.date)),
            crate::mail::list::full_date(message.date),
            None,
        );
        let who = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .children((!ascii()).then(|| crate::mail::list::avatar(display_name(&message.from), 36.)))
            .child(div().flex_1().min_w_0().flex().flex_col().items_start().gap(px(1.)).child(name).child(address))
            .children(dot)
            .child(date);
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .px(px(20.))
            .pt(px(18.))
            .pb(px(10.))
            .child(div().flex().items_start().gap(px(8.)).child(subject_el).children(thread))
            .child(who)
            .children(self.render_recipients(reader, message, cx))
            .child(div().h(px(1.)).bg(surface::line()))
    }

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

    fn render_images_banner(&self, message: &Message, shown: MessageId, paper: &Theme, cx: &mut Context<Self>) -> AnyElement {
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
            .child(self.mail_button("mail-load-images", 0, false, paper, cx).child("Load images").on_click(cx.listener(|this, _, window, cx| this.load_images(false, window, cx))))
            .child(self.mail_button("mail-trust-images", 0, false, paper, cx).child("Always for this sender").on_click(cx.listener(|this, _, window, cx| this.load_images(true, window, cx))))
            // Cut on the left: the end of an address names who it is.
            .child(crate::browser::cut_left(div()).text_size(px(11.)).text_color(surface::muted()).max_w(px(180.)).child(message.from.email.clone()));
        appear(banner, ("mail-images-banner", shown.0), 220, 0.).into_any_element()
    }

    fn render_message_content(&self, reader: &Reader<H>, message: &Message, paper: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let state = |selector: &'static str, view: Div| div().flex_1().min_h_0().debug_selector(move || selector.into()).child(view.size_full());
        let status = self.mail.as_ref().and_then(|m| m.status.get(&message.account).copied());
        let sign_in = status == Some(SyncState::SignInAgain);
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
            (None, BodyState::Loading) if status == Some(SyncState::Offline) => {
                state("mail-offline", view_state(State::Empty("globe"), "You are offline. This message loads when the connection is back.", None, paper)).into_any_element()
            }
            (None, body @ (BodyState::Failed(_) | BodyState::Loading)) if sign_in || matches!(body, BodyState::Failed(_)) => {
                let why = match body {
                    BodyState::Failed(why) => why.clone(),
                    _ => baa_mail::Error::SignInAgain.to_string(),
                };
                let account = message.account;
                let action = if sign_in {
                    self.mail_button("mail-sign-in", 0, false, paper, cx).debug_selector(|| "mail-sign-in".into()).child("Sign in again…").on_click(cx.listener(move |this, _, _, cx| this.open_mail_sign_in(account, cx)))
                } else {
                    self.mail_button("mail-retry", 0, false, paper, cx).debug_selector(|| "mail-retry".into()).child("Try again").on_click(cx.listener(|this, _, window, cx| this.retry_message(window, cx)))
                };
                let text = format!("This message could not be loaded. {why}.");
                state("mail-load-failed", view_state(State::Error, text, Some(action.into_any_element()), paper)).into_any_element()
            }
            (None, _) => {
                // The spinner waits a moment, so a body that arrives at once never flashes it.
                state("mail-loading", view_state(State::Loading, "Loading message…", None, paper)).with_animation(("mail-loading", reader.shown.0), Animation::new(Duration::from_millis(500)), |d, t| d.opacity(((t - 0.4) / 0.6).max(0.))).into_any_element()
            }
        }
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
                    .child(div().w(px(160.)).flex_none().truncate().when(id == reader.shown, |d| d.font_weight(gpui::FontWeight::SEMIBOLD)).child(display_name(&m.from).to_owned()))
                    .child(div().flex_1().min_w_0().truncate().text_color(surface::muted()).child(SharedString::from(m.subject.clone())))
                    .child(div().flex_none().text_color(surface::muted()).child(crate::mail::list::when(m.date)));
                self.with_menu(row, key, MenuKind::MailReader(ReaderMenu::Message(id)), cx)
            }))
        });
        div().mx(px(20.)).mt(px(10.)).flex().flex_col().gap(px(4.)).child(div().flex().child(toggle)).children(rows)
    }
}
