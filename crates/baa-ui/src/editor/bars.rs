//! What sits under the toolbar, outside the page (GPUI cannot draw over it): the link and
//! alt-text bars with their fields, and the strips for a link, picture or table at the caret.

use baa_web::WebHost;
use gpui::{div, prelude::*, px, AnyElement, ClickEvent, Context, Div, Hsla, KeyDownEvent, MouseButton, Stateful, Window};
use serde_json::json;

use super::{EditorId, EditorMenu};
use crate::{
    browser::{cut_left, host_of, Browser, MenuKind},
    controls::Look,
    icons::icon,
    input::{self, Key, TextField},
    theme::{ascii, surface, Theme},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum BarKind {
    Link,
    Alt,
}

pub(crate) struct Bar {
    pub(crate) kind: BarKind,
    pub(crate) fields: Vec<TextField>,
    pub(crate) at: usize,
    pub(crate) error: Option<String>,
}

/// The address a typed link goes to: http, https or mailto, nothing else. A bare host gets
/// https, a bare address mailto.
pub(crate) fn link_target(typed: &str) -> Result<String, &'static str> {
    let typed = typed.trim();
    if typed.is_empty() {
        return Err("Type the address the link goes to.");
    }
    let guess = if typed.contains("://") || typed.to_ascii_lowercase().starts_with("mailto:") {
        typed.to_owned()
    } else if typed.contains('@') && !typed.contains('/') {
        format!("mailto:{typed}")
    } else {
        format!("https://{typed}")
    };
    let url = url::Url::parse(&guess).map_err(|_| "That is not a web or email address.")?;
    match url.scheme() {
        "http" | "https" if url.host_str().is_some() => Ok(url.into()),
        "mailto" if url.path().contains('@') => Ok(url.into()),
        _ => Err("A link can go to a web page (http, https) or an email address (mailto) only."),
    }
}

/// The link's destination as it is shown: the host, or the email address.
fn destination(href: &str) -> String {
    match href.strip_prefix("mailto:") {
        Some(address) => address.split('?').next().unwrap_or_default().to_owned(),
        None => host_of(href),
    }
}

impl<H: WebHost> Browser<H> {
    pub(crate) fn open_editor_bar(&mut self, id: EditorId, kind: BarKind, window: &mut Window, cx: &mut Context<Self>) {
        for e in self.editors_mut() {
            e.bar = None;
        }
        let Some(e) = self.editor_mut(id) else { return };
        let field = |text: &str| TextField::selected(text.to_owned());
        let fields = match kind {
            BarKind::Link => match &e.state.link {
                Some(link) => vec![field(&link.text), field(&link.href)],
                None => vec![field(&e.state.text), field("")],
            },
            BarKind::Alt => vec![field(&e.state.image.as_ref().map(|i| i.alt.clone()).unwrap_or_default())],
        };
        let at = if kind == BarKind::Link && !fields[0].text.is_empty() { 1 } else { 0 };
        e.bar = Some(Bar { kind, fields, at, error: None });
        let focus = e.bar_focus.clone();
        self.focus_unless_prompt(&focus, window, cx);
        cx.notify();
    }

    pub(crate) fn close_editor_bar(&mut self, id: EditorId, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(e) = self.editor_mut(id) {
            e.bar = None;
        }
        self.focus_editor(id, window, cx);
        cx.notify();
    }

    fn apply_bar(&mut self, id: EditorId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bar) = self.editor_mut(id).and_then(|e| e.bar.as_mut()) else { return };
        let text = |i: usize| bar.fields[i].text.trim().to_owned();
        let (name, args) = match bar.kind {
            BarKind::Link => match link_target(&bar.fields[1].text) {
                Ok(href) => ("link", vec![json!(href), json!(text(0))]),
                Err(why) => {
                    bar.error = Some(why.into());
                    bar.at = 1;
                    return cx.notify();
                }
            },
            BarKind::Alt => ("image", vec![json!("alt"), json!(text(0))]),
        };
        self.close_editor_bar(id, window, cx);
        self.editor_call(id, name, &args, window, cx);
    }

    fn bar_field(&mut self) -> Option<&mut TextField> {
        let bar = self.editors_mut().find_map(|e| e.bar.as_mut())?;
        bar.fields.get_mut(bar.at)
    }

    fn on_bar_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.editors_mut().find(|e| e.bar.is_some()) else { return };
        let id = e.id;
        let Some(bar) = e.bar.as_mut() else { return };
        let ks = &event.keystroke;
        let m = &ks.modifiers;
        if ks.key == "tab" && !m.platform && !m.control && !m.alt {
            let n = bar.fields.len();
            bar.at = if m.shift { (bar.at + n - 1) % n } else { (bar.at + 1) % n };
            cx.stop_propagation();
            return cx.notify();
        }
        let key = bar.fields[bar.at].handle(ks, cx);
        match key {
            Key::Submit => self.apply_bar(id, window, cx),
            Key::Cancel => self.close_editor_bar(id, window, cx),
            Key::Edited | Key::Text => bar.error = None,
            _ => {}
        }
        key.stop_unless_typed(cx);
        cx.notify();
    }

    fn bar_input(&self, id: EditorId, bar: &Bar, i: usize, placeholder: &'static str, focused: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let (ink, dim): (Hsla, Hsla) = (surface::ink().into(), surface::muted().into());
        let pick = crate::theme::fade(crate::theme::mix(ink, gpui::blue(), 0.5), 0.3);
        div()
            .id(("editor-bar-field", i as u64))
            .debug_selector(move || format!("editor-bar-field-{i}"))
            .flex_1()
            .min_w(px(120.))
            .h(px(26.))
            .px(px(8.))
            .flex()
            .items_center()
            .cursor_text()
            .border_1()
            .border_color(if focused && bar.at == i { surface::ink() } else { surface::line() })
            .when(!ascii(), |d| d.rounded(crate::theme::r(6.)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    if let Some(e) = this.editor_mut(id) {
                        let focus = e.bar_focus.clone();
                        if let Some(bar) = e.bar.as_mut() {
                            bar.at = i;
                        }
                        this.focus_unless_prompt(&focus, window, cx);
                    }
                    // As a mail field's: the view around would take the press back.
                    window.prevent_default();
                    cx.notify();
                }),
            )
            .child(bar.fields[i].render(focused && bar.at == i, placeholder, ink, dim, pick))
    }

    fn render_bar(&self, id: EditorId, bar: &Bar, focus: &gpui::FocusHandle, paper: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let focused = focus.is_focused(window);
        let dim: Hsla = surface::muted().into();
        let (title, apply) = match bar.kind {
            BarKind::Link => ("Link", "Apply"),
            BarKind::Alt => ("Alt text", "Apply"),
        };
        let fields = match bar.kind {
            BarKind::Link => div()
                .flex()
                .flex_1()
                .gap(px(6.))
                .child(self.bar_input(id, bar, 0, "Text to show", focused, cx))
                .child(self.bar_input(id, bar, 1, "Address: a web page or an email address", focused, cx)),
            BarKind::Alt => div().flex().flex_1().child(self.bar_input(id, bar, 0, "Describe the picture for people who cannot see it", focused, cx)),
        };
        let shown = match bar.kind {
            BarKind::Link => link_target(&bar.fields[1].text).ok().map(|href| destination(&href)),
            BarKind::Alt => None,
        };
        let note = bar.error.clone().map(|e| (e, Hsla::from(surface::warn()))).or(shown.filter(|s| !s.is_empty()).map(|s| (format!("Goes to {s}"), dim)));
        let ok = self.pressable(("editor-bar-apply", 0), Look::Quiet, true, paper, cx).on_click(cx.listener(move |this, _, window, cx| this.apply_bar(id, window, cx))).child(apply);
        let cancel = self.pressable(("editor-bar-cancel", 0), Look::Quiet, true, paper, cx).on_click(cx.listener(move |this, _, window, cx| this.close_editor_bar(id, window, cx))).child("Cancel");
        let el = div()
            .id("editor-bar")
            .debug_selector(|| "editor-bar".into())
            .key_context("EditorBar")
            .track_focus(focus)
            .on_key_down(cx.listener(Self::on_bar_key))
            .flex()
            .flex_col()
            .gap(px(4.))
            .px(px(16.))
            .py(px(6.))
            .border_b_1()
            .border_color(surface::line())
            .text_size(px(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_none().text_color(dim).child(if ascii() { title.to_uppercase() } else { title.to_owned() }))
                    .child(fields)
                    .child(self.tip(ok, apply, None))
                    .child(self.tip(cancel, "Cancel", None)),
            )
            .children(note.map(|(text, color)| cut_left(div().text_size(px(11.5)).text_color(color).child(text))));
        input::wire(el, focus, true, window, cx, Self::bar_field, Self::on_bar_key).into_any_element()
    }

    fn strip_button(&self, n: u64, label: &'static str, paper: &Theme, cx: &mut Context<Self>, run: impl Fn(&mut Self, &ClickEvent, &mut Window, &mut Context<Self>) + 'static) -> Stateful<Div> {
        self.pressable(("editor-strip", n), Look::Quiet, true, paper, cx).text_size(px(11.5)).on_click(cx.listener(run)).child(label)
    }

    fn menu_button(&self, id: EditorId, n: u64, label: &'static str, menu: EditorMenu, paper: &Theme, cx: &mut Context<Self>) -> Stateful<Div> {
        let key = ("editor-strip", n);
        self.strip_button(n, label, paper, cx, move |this, e, window, cx| this.open_menu_for(key, MenuKind::Editor(id, menu), e.position(), window, cx))
            .child(icon("chevron-down", 11., surface::icon().into()))
    }

    fn render_strip(&self, id: EditorId, paper: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let e = self.editor(id)?;
        let dim: Hsla = surface::muted().into();
        let call = |name: &'static str, args: serde_json::Value| move |this: &mut Self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>| {
            this.editor_call(id, name, args.as_array().cloned().unwrap_or_default().as_slice(), window, cx)
        };
        let (what, menu, controls): (String, EditorMenu, Vec<Stateful<Div>>) = if let Some(image) = &e.state.image {
            let size = image.width.map(|w| format!(" · {w:.0} px wide")).unwrap_or_default();
            (
                format!("Picture{size}"),
                EditorMenu::Picture,
                vec![
                    self.menu_button(id, 0, "Size & Position", EditorMenu::Picture, paper, cx),
                    self.strip_button(1, "Alt Text…", paper, cx, move |this, _, window, cx| this.open_editor_bar(id, BarKind::Alt, window, cx)),
                    self.strip_button(2, "Remove", paper, cx, call("image", json!(["remove", null]))),
                ],
            )
        } else if let Some(table) = &e.state.table {
            (
                format!("Table · {} × {}", table.rows, table.cols),
                EditorMenu::Table,
                vec![
                    self.menu_button(id, 3, "Rows & Columns", EditorMenu::Table, paper, cx),
                    self.strip_button(4, "Header Row", paper, cx, call("tableOp", json!(["header"]))).when(table.header, |d| d.bg(crate::theme::fade(paper.accent, 0.16))),
                    self.strip_button(5, "Borders", paper, cx, call("tableOp", json!(["borders"]))).when(table.borders, |d| d.bg(crate::theme::fade(paper.accent, 0.16))),
                ],
            )
        } else if let Some(link) = &e.state.link {
            (
                destination(&link.href),
                EditorMenu::Link,
                vec![
                    self.strip_button(6, "Edit Link…", paper, cx, move |this, _, window, cx| this.open_editor_bar(id, BarKind::Link, window, cx)),
                    self.strip_button(7, "Remove Link", paper, cx, call("unlink", json!([]))),
                ],
            )
        } else {
            return None;
        };
        let glyph = match menu {
            EditorMenu::Picture => "image",
            EditorMenu::Table => "table",
            _ => "link",
        };
        let row = div()
            .id("editor-strip")
            .debug_selector(|| "editor-strip".into())
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(16.))
            .py(px(4.))
            .border_b_1()
            .border_color(surface::line())
            .text_size(px(12.))
            .child(icon(glyph, 13., dim))
            .child(cut_left(div().min_w_0().max_w(px(320.)).text_color(dim).child(what)))
            .children(controls);
        Some(self.with_menu(row, ("editor-strip", 99), MenuKind::Editor(id, menu), cx).into_any_element())
    }

    pub(super) fn render_under_toolbar(&self, id: EditorId, paper: &Theme, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let e = self.editor(id)?;
        match &e.bar {
            Some(bar) => Some(self.render_bar(id, bar, &e.bar_focus, paper, window, cx)),
            None => self.render_strip(id, paper, cx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_goes_only_to_the_web_or_an_address() {
        assert_eq!(link_target("example.com/a b").unwrap(), "https://example.com/a%20b");
        assert_eq!(link_target(" http://example.com ").unwrap(), "http://example.com/");
        assert_eq!(link_target("ola@example.com").unwrap(), "mailto:ola@example.com");
        assert_eq!(link_target("MAILTO:ola@example.com").unwrap(), "mailto:ola@example.com");
        for bad in ["", "javascript:alert(1)", "JavaScript://x%0Aalert(1)", "data:text/html,<b>", "file:///etc/passwd", "ftp://example.com", "mailto:", "vbscript:x", "https://"] {
            assert!(link_target(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_link_is_shown_by_its_real_host() {
        assert_eq!(destination("https://bank.com@evil.example/x"), "evil.example");
        assert_eq!(destination("mailto:ola@example.com?subject=hi"), "ola@example.com");
    }
}
