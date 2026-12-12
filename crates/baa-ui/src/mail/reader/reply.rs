use baa_mail::{AccountId, Address, Draft};
use baa_web::WebHost;
use gpui::{div, prelude::*, px, Context, Hsla, Window};

use crate::{
    browser::Browser,
    controls::Look,
    input::TextField,
    mail::Field,
    theme::{ascii, mix, r, surface, Theme},
};

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('\n', "<br>")
}

impl<H: WebHost> Browser<H> {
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

    pub(super) fn quick_reply_draft(&self, all: bool) -> Option<Draft> {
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

    pub(super) fn clear_quick_reply(&mut self) {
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
    pub(super) fn new_message_to(&mut self, to: Address, from: AccountId, window: &mut Window, cx: &mut Context<Self>) {
        self.open_draft(Draft { to: vec![to], ..Draft::new(from) }, window, cx);
        self.focus_mail_field(Field::Subject, window, cx);
    }

    pub(super) fn render_quick_reply(&self, paper: &Theme, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (ink, dim): (Hsla, Hsla) = (surface::ink().into(), surface::muted().into());
        let focused = self.quick_reply_has_keyboard(window);
        let empty = self.mail.as_ref().and_then(|m| m.reader.as_ref()).is_none_or(|r| r.reply.text.trim().is_empty());
        let expand = self.pressable(("mail-quick-expand", 0), Look::Icon("maximize-2"), true, paper, cx).debug_selector(|| "mail-quick-expand".into());
        let expand = self.tip(expand, "Reply in a new tab", Some(Box::new(crate::actions::Reply))).on_click(cx.listener(|this, _, window, cx| this.reply_to_selected(false, window, cx)));
        let send = if empty { self.pressable(("mail-quick-send", 0), Look::Quiet, false, paper, cx) } else { self.mail_button("mail-quick-send", 0, true, paper, cx) };
        let send = send
            .debug_selector(|| "mail-quick-send".into())
            .child("Send")
            .child(div().opacity(0.6).child("⌘↩"))
            .on_click(cx.listener(|this, _, _, cx| this.send_quick_reply(cx)));
        // At rest it is a quiet well; with the keyboard it comes forward as a field.
        let lit = self.follow(("mail-quick-focus", 0), focused, cx);
        let (well, line): (Hsla, Hsla) = (surface::key().into(), surface::line().into());
        div()
            .debug_selector(|| "mail-quick-reply".into())
            .mx(px(20.))
            .mt(px(10.))
            .pl(px(14.))
            .pr(px(5.))
            .py(px(5.))
            .flex()
            .items_end()
            .gap(px(6.))
            .text_size(px(13.))
            .border_1()
            .border_color(mix(line, mix(surface::border().into(), paper.accent, 0.6), lit))
            .when(!ascii(), |d| d.rounded(r(12.)).bg(mix(well, surface::bg().into(), lit)))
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
}
