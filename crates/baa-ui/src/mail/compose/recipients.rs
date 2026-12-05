//! A draft's recipients: addresses parsed into chips, and the chips' keys, menu, drag and drawing.

use baa_mail::{parse_addresses, Address, DraftId};
use baa_web::WebHost;
use gpui::{div, prelude::*, px, ClickEvent, ClipboardItem, Context, Div, Keystroke, SharedString, Stateful, Window};

use crate::{
    browser::{menus::MenuEntry, shadow, Browser, MenuKind},
    controls::{on_accent, Look},
    input::TextField,
    mail::{address_text, display_name, Field},
    theme::{ascii, r, surface, Theme},
};

/// The addresses in `text`, and what is left of it. Entries are cut at `,` and `;`; text
/// with a quoted name is parsed whole, since a comma may be inside the quotes.
pub(super) fn split_addresses(text: &str) -> (Vec<Address>, String) {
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

/// A recipient chip on its way to another of To, Cc and Bcc.
#[derive(Clone)]
pub(crate) struct DraggedChip {
    pub(super) draft: DraftId,
    pub(super) field: Field,
    pub(super) index: usize,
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

impl<H: WebHost> Browser<H> {
    /// Moves what parses in `field`'s text to its chips; true when something moved.
    pub(super) fn commit_field(&mut self, id: DraftId, field: Field) -> bool {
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

    /// `commit_field` for each of `fields`; true when anything moved.
    pub(super) fn commit_fields(&mut self, id: DraftId, fields: impl IntoIterator<Item = Field>) -> bool {
        fields.into_iter().fold(false, |any, f| self.commit_field(id, f) | any)
    }

    pub(super) fn remove_chip(&mut self, id: DraftId, field: Field, i: usize, cx: &mut Context<Self>) {
        let Some(c) = self.composer_mut(id) else { return };
        let Some(chips) = c.chips_mut(field) else { return };
        if i < chips.len() {
            chips.remove(i);
            c.picked = None;
            self.mark_unsaved(id, cx);
        }
    }

    pub(super) fn chip(&self, id: DraftId, field: Field, i: usize) -> Option<Address> {
        self.composer(id)?.chips(field).get(i).cloned()
    }

    pub(super) fn copy_chip(&self, id: DraftId, field: Field, i: usize, cx: &mut Context<Self>) {
        if let Some(a) = self.chip(id, field, i) {
            cx.write_to_clipboard(ClipboardItem::new_string(address_text(&a)));
        }
    }

    /// A chip back into text to edit: what was typed in the field becomes chips first.
    pub(super) fn edit_chip(&mut self, id: DraftId, field: Field, i: usize, window: &mut Window, cx: &mut Context<Self>) {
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
    pub(super) fn move_chip(&mut self, id: DraftId, from: Field, i: usize, to: Field, cx: &mut Context<Self>) {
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
    pub(super) fn chip_key(&mut self, id: DraftId, field: Field, ks: &Keystroke, before: &str, cx: &mut Context<Self>) -> bool {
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

    /// A recipient chip's right-click.
    pub(crate) fn mail_chip_menu(&self, id: DraftId, field: Field, i: usize) -> Vec<MenuEntry<H>> {
        let Some(chip) = self.chip(id, field, i) else { return Vec::new() };
        let mut items = vec![
            MenuEntry::copy("Copy Address", address_text(&chip)),
            MenuEntry::item("Edit Address", move |this, window, cx| this.edit_chip(id, field, i, window, cx)),
            MenuEntry::Separator,
        ];
        for (to, label) in [(Field::To, "Move to To"), (Field::Cc, "Move to Cc"), (Field::Bcc, "Move to Bcc")] {
            if to != field {
                items.push(MenuEntry::item(label, move |this, _, cx| this.move_chip(id, field, i, to, cx)));
            }
        }
        items.push(MenuEntry::Separator);
        items.push(MenuEntry::item("Remove", move |this, _, cx| this.remove_chip(id, field, i, cx)));
        items
    }

    /// A chip's small ×: its click removes and goes no further.
    pub(super) fn chip_x(&self, key: crate::motion::Key, theme: &Theme, on_remove: impl Fn(&mut Self, &mut Context<Self>) + 'static, cx: &mut Context<Self>) -> Stateful<Div> {
        self.pressable(key, Look::Close(true), true, theme, cx).mr(px(-3.)).on_click(cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            on_remove(this, cx)
        }))
    }

    /// A recipient: its name (or address), hover and press, picked by a click, back to text on
    /// a double-click, a right-click menu, and a drag to another of To, Cc and Bcc.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn recipient_chip(&self, id: DraftId, field: Field, i: usize, a: &Address, picked: bool, paper: &Theme, cx: &mut Context<Self>) -> Stateful<Div> {
        let n = ((field as u64) << 8) | i as u64;
        let key = ("mail-chip", n);
        let accent = paper.accent;
        let x_theme = if picked { Theme { ink: on_accent(), ink_muted: on_accent(), ..*paper } } else { *paper };
        let label: SharedString = display_name(a).to_owned().into();
        let el = self
            .pressable(key, Look::Tag, true, paper, cx)
            .max_w(px(280.))
            .when(picked && ascii(), |d| d.border_color(accent).text_color(accent))
            .when(picked && !ascii(), |d| d.bg(accent).text_color(on_accent()))
            .child(div().min_w_0().truncate().child(label.clone()))
            .child(self.chip_x(("mail-chip-x", n), &x_theme, move |this, cx| this.remove_chip(id, field, i, cx), cx))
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
        let el = self.with_menu(el, key, MenuKind::MailChip(id, field, i), cx);
        self.tip(el, address_text(a), None)
    }
}
