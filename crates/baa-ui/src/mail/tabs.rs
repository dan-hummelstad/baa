//! The tab strip over the mail view: the list's tab, always first; the preview tab in a narrow
//! view; then one tab a draft (mocks A2/B2, A3/B3; WP-J). Which is in front is
//! `ViewState::tab()`, the one model every part of the mail view reads.

use baa_mail::{DraftId, Preview, Tab};
use baa_web::WebHost;
use gpui::{div, prelude::*, px, AnyElement, Context, Hsla, MouseButton, Window};

use crate::{
    browser::{drop_in, menus::MenuEntry, Browser, MenuKind},
    controls::{lean, Look},
    icons::icon,
    motion::Key,
    theme::{ascii, fade, mix, r, surface, Theme},
};

/// A title longer than this is cut, so its tab gets the whole title as a tooltip.
const LONG_TITLE: usize = 28;

impl<H: WebHost> Browser<H> {
    pub(crate) fn mail_tab_menu(&self, tab: Tab) -> Vec<MenuEntry<H>> {
        let Some(ui) = &self.mail else { return Vec::new() };
        let others = ui.drafts.iter().any(|d| tab != Tab::Draft(d.id)) || (tab != Tab::Preview && ui.state.preview != Preview::Closed);
        let close_others = MenuEntry::item("Close Other Tabs", move |this, _, cx| this.close_other_mail_tabs(tab, cx)).enabled(others);
        match tab {
            Tab::List => vec![MenuEntry::item("New Message", |this, window, cx| this.new_message(window, cx)), MenuEntry::Separator, close_others],
            _ => vec![MenuEntry::item("Close Tab", move |this, _, cx| this.close_mail_tab_of(tab, cx)), close_others],
        }
    }

    fn close_mail_tab_of(&mut self, tab: Tab, cx: &mut Context<Self>) {
        match tab {
            Tab::Preview => self.close_preview(cx),
            Tab::Draft(id) => self.request_close_draft(id, cx),
            Tab::List => {}
        }
    }

    /// Every tab but `keep` and the list's; a draft with changes still asks.
    fn close_other_mail_tabs(&mut self, keep: Tab, cx: &mut Context<Self>) {
        let Some(ui) = &self.mail else { return };
        let drafts: Vec<DraftId> = ui.drafts.iter().map(|d| d.id).filter(|id| keep != Tab::Draft(*id)).collect();
        if keep != Tab::Preview && ui.state.preview != Preview::Closed {
            self.close_preview(cx);
        }
        for id in drafts {
            self.request_close_draft(id, cx);
        }
        if keep != Tab::List {
            self.show_tab(keep, cx);
        }
    }

    pub(crate) fn show_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        let Some(ui) = self.mail.as_mut() else { return };
        ui.state.set_tab(tab);
        ui.save_view();
        self.show_mail_documents(cx);
        cx.notify();
    }

    /// The back control, ⌘[ and Esc on the preview tab: the list, scrolled back to where the
    /// conversation was picked, with it still selected and its tab kept. False elsewhere.
    pub(crate) fn back_to_list(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(ui) = self.mail.as_mut() else { return false };
        if ui.state.tab() != Tab::Preview {
            return false;
        }
        ui.list.scroll_to_item(ui.state.scroll, gpui::ScrollStrategy::Top);
        window.focus(&ui.focus, cx);
        self.show_tab(Tab::List, cx);
        true
    }

    /// ⌘W in mail: the tab in front closes, except the list's.
    pub(crate) fn close_mail_tab(&mut self, cx: &mut Context<Self>) {
        if let Some(tab) = self.mail.as_ref().map(|m| m.state.tab()) {
            self.close_mail_tab_of(tab, cx);
        }
    }

    pub(crate) fn close_preview(&mut self, cx: &mut Context<Self>) {
        let Some(ui) = self.mail.as_mut() else { return };
        ui.drop_reader();
        ui.save_view();
        self.show_mail_documents(cx);
        cx.notify();
    }

    pub(crate) fn render_mail_tabs(&self, _theme: &Theme, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(ui) = &self.mail else { return div().into_any_element() };
        let front = ui.state.tab();
        let dim: Hsla = surface::muted().into();
        let paper = self.theme().paper();
        let tab = |key: Key, of: Tab, cx: &mut Context<Self>| {
            let lit = front == of;
            let (h, p) = self.touch(key, true);
            let el = div().id(key).flex().min_w_0().items_center().h(px(28.)).px(px(10.)).gap(px(6.)).text_size(px(12.));
            let el = if ascii() {
                el.border_1().border_color(if lit { surface::ink().into() } else { mix(surface::border().into(), surface::muted().into(), h) })
            } else {
                let fill = if lit { surface::key().into() } else { fade(paper.hover, h) };
                el.rounded(r(8.)).bg(lean(fill, surface::muted().into(), 0., p)).when(lit, |d| d.font_weight(gpui::FontWeight::SEMIBOLD))
            };
            let el = el.when(of != Tab::List, |d| d.on_mouse_up(MouseButton::Middle, cx.listener(move |this, _, _, cx| this.close_mail_tab_of(of, cx))));
            self.with_menu(self.wire(el, key, true, cx), key, MenuKind::MailTab(of), cx)
        };
        let long = |text: &str| text.chars().count() > LONG_TITLE;
        let label = |text: String| div().min_w_0().truncate().child(text);
        let (title, count, _) = self.list_title();
        let list = tab(("mail-tab-list", 0), Tab::List, cx)
            .debug_selector(|| "mail-tab-list".into())
            .flex_shrink_0()
            .max_w(px(240.))
            .on_click(cx.listener(|this, _, _, cx| this.show_tab(Tab::List, cx)))
            .child(label(title))
            .when(count > 0, |d| d.child(div().flex_none().text_color(dim).child(count.to_string())));
        let preview = ui.reader.as_ref().filter(|_| ui.state.preview != Preview::Closed).map(|reader| {
            let subject = reader.message().map(|m| m.subject.trim()).filter(|s| !s.is_empty()).unwrap_or("(no subject)").to_owned();
            let key = ("mail-tab-preview", 0);
            let shown = self.lit(key) > 0.01 || front == Tab::Preview;
            let close = self.close_button(("mail-tab-preview-x", 0), dim, shown, cx, |this, cx| this.close_preview(cx));
            // Italic, as an editor marks its preview tab: the next conversation opened replaces it.
            let el = tab(key, Tab::Preview, cx)
                .debug_selector(|| "mail-tab-preview".into())
                .max_w(px(220.))
                .italic()
                .on_click(cx.listener(|this, _, _, cx| this.show_tab(Tab::Preview, cx)))
                .child(label(subject.clone()))
                .child(close);
            let el = if long(&subject) { self.tip(el, subject, None) } else { el };
            drop_in(el, ("mail-tab-preview-in", reader.thread.0)).into_any_element()
        });
        let drafts = ui.drafts.iter().map(|draft| {
            let id = draft.id;
            let name = match draft.subject.text.trim() {
                "" => "New message".to_owned(),
                subject => subject.to_owned(),
            };
            let key = ("mail-draft-tab", id.0);
            let hovered = self.lit(key) > 0.01;
            let close = self.close_button(("mail-draft-tab-x", id.0), dim, hovered || front == Tab::Draft(id), cx, move |this, cx| this.request_close_draft(id, cx));
            // A draft with changes shows its dot where the × is until the pointer is on the tab.
            let dot = draft.dirty && !hovered;
            let el = tab(key, Tab::Draft(id), cx)
                .debug_selector(move || format!("mail-draft-tab-{}", id.0))
                .max_w(px(220.))
                .min_w(px(80.))
                .flex_shrink(1.)
                .on_click(cx.listener(move |this, _, _, cx| this.show_tab(Tab::Draft(id), cx)))
                .child(div().flex_1().min_w_0().truncate().child(name.clone()))
                .child(div().relative().flex_none().size(px(16.)).child(close.when(dot, |d| d.opacity(0.))).when(dot, |d| {
                    d.child(div().absolute().inset_0().flex().items_center().justify_center().text_color(dim).child("●"))
                }));
            let el = if long(&name) { self.tip(el, name, None) } else { el };
            drop_in(el, ("mail-draft-tab-in", id.0)).into_any_element()
        }).collect::<Vec<_>>();
        let plus = self.pressable(("mail-new-message", 0), Look::Icon("plus"), true, &paper, cx).on_click(cx.listener(|this, _, window, cx| this.new_message(window, cx)));
        let plus = self.tip(plus, "New Message", Some(Box::new(crate::actions::NewMessage)));
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .px(px(10.))
            .py(px(6.))
            .overflow_hidden()
            .border_b_1()
            .border_color(surface::line())
            .child(list)
            .children(preview)
            .children(drafts)
            .child(plus)
            .into_any_element()
    }
}

impl<H: WebHost> Browser<H> {
    /// A tab's ×: a click closes it without also choosing it. Faint unless its tab is in front
    /// or under the pointer, as a browser tab's.
    fn close_button(&self, key: Key, dim: Hsla, shown: bool, cx: &mut Context<Self>, run: impl Fn(&mut Self, &mut Context<Self>) + 'static) -> gpui::Stateful<gpui::Div> {
        let (h, _) = self.touch(key, true);
        let tone = mix(dim, surface::ink().into(), h);
        let el = div()
            .id(key)
            .debug_selector(move || format!("{}-{}", key.0, key.1))
            .flex_none()
            .size(px(16.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(r(4.))
            .bg(fade(surface::key().into(), h))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                run(this, cx)
            }))
            .child(icon("x", 11., if shown { tone } else { fade(tone, 0.35) }));
        self.tip(self.wire(el, key, true, cx), "Close Tab", Some(Box::new(crate::actions::CloseTab)))
    }
}
