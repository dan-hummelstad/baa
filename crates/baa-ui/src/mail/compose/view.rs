use baa_mail::{Account, Address, DraftId};
use baa_web::{PageHandle, WebHost, EDITOR_DOCUMENT};
use gpui::{div, prelude::*, px, AnyElement, ClickEvent, Context, Div, DragMoveEvent, ExternalPaths, Hsla, KeyDownEvent, MouseButton, Stateful, Window};

use super::{recipients::DraggedChip, RECIPIENTS};
use crate::{
    browser::{drop_in, menus::MenuEntry, Browser, MenuKind, Tip},
    controls::{spinner, Look},
    icons::icon,
    mail::{address_text, Field},
    theme::{ascii, fade, r, surface, Theme},
};

/// Many servers refuse a message larger than this.
const LARGE: u64 = 25 * 1024 * 1024;

fn account_label(account: &Account) -> String {
    address_text(&Address { name: account.name.clone(), email: account.address.clone() })
}

/// The script for Link: the selection becomes a link to its own text when that is an
/// http(s) URL, else nothing happens.
fn link_script() -> String {
    format!(
        "(() => {{ const d = {EDITOR_DOCUMENT}; try {{ const u = new URL(d.getSelection().toString().trim()); \
         if (u.protocol === 'http:' || u.protocol === 'https:') d.execCommand('createLink', false, u.href); }} catch (e) {{}} }})()"
    )
}

impl<H: WebHost> Browser<H> {
    /// From: the Space's own accounts and those of every Space, never another Space's.
    pub(crate) fn mail_from_menu(&self, id: DraftId) -> Vec<MenuEntry<H>> {
        let (Some((mail, space)), Some(current)) = (self.mail_space(), self.composer(id).map(|c| c.from)) else { return Vec::new() };
        mail.accounts(space)
            .iter()
            .map(|a| {
                let from = a.id;
                MenuEntry::check(account_label(a), from == current, move |this, _, cx| {
                    if let Some(c) = this.composer_mut(id) {
                        c.from = from;
                    }
                    this.mark_unsaved(id, cx);
                })
            })
            .collect()
    }

    /// A tooltip with keys the keymap does not hold: the editor's own, as ⌘B.
    pub(super) fn key_tip(&self, el: Stateful<Div>, text: &'static str, keys: &'static str) -> Stateful<Div> {
        if self.prompt_shown() {
            return el;
        }
        el.tooltip(move |_, cx| cx.new(|_| Tip { text: text.into(), keys: Some(keys.into()) }).into())
    }

    pub(crate) fn render_composer(&self, paper: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(c) = self.mail.as_ref().and_then(|m| m.front_draft()) else { return div().into_any_element() };
        let id = c.id;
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
                self.pressable(("mail-compose-close", 0), Look::Icon("x"), true, paper, cx).on_click(cx.listener(move |this, _, _, cx| this.request_close_draft(id, cx))),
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
                .mail_button("mail-format", n as u64, false, paper, cx)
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
            .mail_button("mail-format", 5, false, paper, cx)
            .on_click(cx.listener(move |this, _, window, cx| this.format(id, link_script(), window, cx)))
            .child(if ascii() { "↗Link".into_any_element() } else { icon("link", 12., surface::icon().into()).into_any_element() })
            .when(!ascii(), |d| d.child("Link"));
        let attach = self.pressable(("mail-attach", 0), Look::Icon("paperclip"), true, paper, cx).on_click(cx.listener(move |this, _, _, cx| this.attach_files(id, cx)));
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
            .pressable(from_key, Look::Quiet, true, paper, cx)
            .min_w_0()
            .max_w(px(420.))
            .text_size(px(13.))
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| this.open_menu_for(from_key, MenuKind::MailFrom(id), e.position(), window, cx)))
            .child(div().min_w_0().truncate().child(from))
            .child(icon("chevron-down", 12., surface::icon().into()));
        let from_row = row().child(label("From")).child(div().flex_1().min_w_0().flex().mt(px(-4.)).mb(px(-4.)).child(self.tip(from_button, "Send from", None)));

        let accent = paper.accent;
        let recipient_row = |field: Field, name: &'static str, cx: &mut Context<Self>| {
            let chips = c.chips(field).iter().enumerate().map(|(i, a)| self.recipient_chip(id, field, i, a, c.picked == Some((field, i)), paper, cx)).collect::<Vec<_>>();
            let more = (field == Field::To && !c.cc_open()).then(|| {
                let el = self.pressable(("mail-cc-toggle", 0), Look::Text, true, paper, cx).on_click(cx.listener(move |this, _, window, cx| {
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
                    if this.commit_fields(id, RECIPIENTS.into_iter().filter(|f| *f != field)) {
                        this.mark_unsaved(id, cx);
                    }
                }))
                .debug_selector(move || format!("mail-recipient-row-{}", field as u64))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        this.focus_mail_field(field, window, cx);
                        // As in `render_mail_field`: the mail view around the row would take the press back.
                        window.prevent_default();
                    }),
                )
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
            let chips = c.attachments.iter().enumerate().map(|(i, (path, size))| self.attachment_chip(id, i, path, *size, dim, paper, cx).into_any_element()).collect::<Vec<_>>();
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
            let save = self.mail_button("mail-ask-save", 0, true, paper, cx).on_click(cx.listener(move |this, _, _, cx| this.save_and_close(id, cx))).child("Save");
            let drop = self.mail_button("mail-ask-drop", 0, false, paper, cx).on_click(cx.listener(move |this, _, _, cx| this.drop_changes(id, cx))).child("Don't save");
            let cancel = self.mail_button("mail-ask-cancel", 0, false, paper, cx).on_click(cx.listener(move |this, _, window, cx| this.cancel_close(id, window, cx))).child("Cancel");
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
            c.saved_at.map_or_else(|| "saved".to_owned(), |at| format!("saved {}", crate::mail::list::when(at)))
        };
        let send = self
            .mail_button("mail-send", 0, true, paper, cx)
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
            .child(self.mail_button("mail-save", 0, false, paper, cx).on_click(cx.listener(move |this, _, _, cx| this.save_draft_now(id, cx))).child("Save draft"))
            .child(self.tip(
                self.mail_button("mail-discard", 0, false, paper, cx).on_click(cx.listener(move |this, _, _, cx| this.discard(id, cx))).child("Discard"),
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
            .child(from_row)
            .child(to_row)
            .children(cc_rows)
            .child(subject_row)
            .child(format)
            .children(attachments)
            .child(body)
            .children(notice)
            .children(ask)
            .child(footer)
            .into_any_element()
    }
}
