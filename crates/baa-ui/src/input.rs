//! The one text field behind every text box in the UI. gpui ships no text input, so
//! command keys, the mouse and the right-click menu are handled here; typed text comes
//! in through the platform's input method (`ime`).

mod ime;
/// The key an owner sees after the input method typed: its text changed before the key came.
pub(crate) use ime::EDITED as TYPED;

use std::{
    cell::{Cell, RefCell},
    ops::Range,
    rc::Rc,
    time::Duration,
};

use baa_web::{MenuDone, MenuItem, WebHost};
use gpui::{
    canvas, div, fill, point, prelude::*, pulsating_between, px, size, Animation, AnimationExt, App, Bounds,
    DispatchPhase, HighlightStyle, Hsla, Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, SharedString, StyledText, TextLayout, UnderlineStyle, Window,
};

use crate::icons::icon;

#[cfg(test)]
pub(crate) use ime::handler;
pub(crate) use ime::wire;

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Key {
    Edited,
    Submit,
    Cancel,
    /// ↑ or ⌃P (↓ or ⌃N) where the caret has no row to move to: the owner's list may take it.
    Up,
    Down,
    /// Tab, or → at the end: take the suggestion.
    Complete,
    Ignored,
    /// A key that types. Its text comes back through the input method, which may
    /// compose it with the next key, so the owner lets the key propagate.
    Text,
}

impl Key {
    /// Stops the key at its owner unless it types: macOS hands a typing key on to
    /// the input method, and an owner that stops it loses the typing without a sign.
    pub fn stop_unless_typed(self, cx: &mut App) {
        if self != Key::Text {
            cx.stop_propagation();
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Edit {
    Typing,
    Deleting,
    Other,
}

/// An edit asked for by the mouse (the right-click menu, the clear button). It reaches the
/// text through the owner's key handler (`ORDER`), so the owner hears of it as of a key.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Order {
    Cut,
    Paste,
    Clear,
}

/// The key that carries an `Order` to `TextField::handle`. As with `ime::EDITED`, no
/// keyboard makes it; fn keeps gpui from typing it as text.
const ORDER: &str = "field-order";

struct Snap {
    text: String,
    caret: usize,
    anchor: usize,
}

const UNDO_LIMIT: usize = 100;

#[derive(Default)]
pub(crate) struct History {
    undo: Vec<Snap>,
    redo: Vec<Snap>,
    /// The last edit's kind, text length and caret: the next edit merges into its
    /// step only if nothing moved in between.
    run: Option<(Edit, usize, usize)>,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Sel {
    /// The caret and the selection's other end, in bytes from the end of `len` bytes of text.
    caret: usize,
    anchor: usize,
    len: usize,
    /// How far a long single line is shifted left to keep the caret in view.
    scroll: Pixels,
    dragging: bool,
    /// A drag that began with a double-click: the word it began on, as byte indices.
    word: Option<(usize, usize)>,
    pointer: Point<Pixels>,
    /// Drawn wrapped: line breaks are text, and ↑↓ move between rows.
    wrap: bool,
    order: Option<Order>,
}

/// (caret, anchor) as byte indices. Text its owner replaced puts the caret at the end.
fn ends(text: &str, s: Sel) -> (usize, usize) {
    let len = text.len();
    let at = |back: usize| {
        let i = len.saturating_sub(back);
        if text.is_char_boundary(i) { i } else { len }
    };
    if s.len == len { (at(s.caret), at(s.anchor)) } else { (len, len) }
}

fn put(state: &Cell<Sel>, len: usize, caret: usize, anchor: usize) {
    state.set(Sel { caret: len - caret, anchor: len - anchor, len, ..state.get() });
}

/// Puts the selection on the clipboard; a masked field's never goes there.
fn copy(text: &str, s: Sel, masked: bool, cx: &App) -> Option<Range<usize>> {
    let (caret, anchor) = ends(text, s);
    let r = caret.min(anchor)..caret.max(anchor);
    if r.is_empty() || masked {
        return None;
    }
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text[r.clone()].to_string()));
    Some(r)
}

/// Hands an `Order` to the owner once the click that asked for it has given the field
/// the keyboard. If the field does not have it, the order is dropped, so it never fires later.
fn order(state: &Rc<Cell<Sel>>, o: Order, window: &mut Window, cx: &mut App) {
    let state = state.clone();
    window.defer(cx, move |window, cx| {
        state.set(Sel { order: Some(o), ..state.get() });
        let modifiers = Modifiers { function: true, ..Default::default() };
        window.dispatch_keystroke(Keystroke { key: ORDER.into(), modifiers, ..Default::default() }, cx);
        state.set(Sel { order: None, ..state.get() });
    });
}

/// The engine's native menu, for a field's right-click: the views that draw fields
/// (settings, dialogs, pickers) have no host of their own.
#[derive(Clone)]
pub(crate) struct Menus(pub(crate) Rc<ShowMenu>);

pub(crate) type ShowMenu = dyn Fn(Point<Pixels>, Vec<MenuItem>, &mut Window, &mut App, MenuDone);

impl gpui::Global for Menus {}

impl Menus {
    pub(crate) fn of<H: WebHost>(host: &Rc<H>) -> Self {
        let host = host.clone();
        Menus(Rc::new(move |at, items, window, cx, done| host.show_menu(at, items, window, cx, done)))
    }
}

#[derive(Default)]
pub struct TextField {
    pub text: String,
    /// Shared with the drawn field, so a click or drag moves it whoever owns the field.
    pub(crate) sel: Rc<Cell<Sel>>,
    /// Draws bullets for the text (passwords), and keeps it from the input method.
    pub masked: bool,
    pub(crate) drawn: Rc<RefCell<Option<TextLayout>>>,
    /// The input method's uncommitted text, as bytes of `text`.
    pub(crate) marked: Option<Range<usize>>,
    pub(crate) history: History,
    /// What ⌃K took, for ⌃Y.
    pub(crate) killed: String,
}

impl TextField {
    /// Prefilled text starts selected, so the first keystroke replaces it, like an omnibox.
    pub fn selected(text: String) -> Self {
        let f = Self { text, ..Default::default() };
        f.set(f.text.len(), 0);
        f
    }

    fn ends(&self) -> (usize, usize) {
        ends(&self.text, self.sel.get())
    }

    fn set(&self, caret: usize, anchor: usize) {
        put(&self.sel, self.text.len(), caret, anchor);
    }

    fn selection(&self) -> Range<usize> {
        let (caret, anchor) = self.ends();
        caret.min(anchor)..caret.max(anchor)
    }

    /// Valid only while the text is the one it was marked in.
    fn marked(&self) -> Option<Range<usize>> {
        let t = &self.text;
        self.marked.clone().filter(|r| {
            self.sel.get().len == t.len() && r.end <= t.len() && t.is_char_boundary(r.start) && t.is_char_boundary(r.end)
        })
    }

    /// A byte index into the text as drawn: a bullet is 3 bytes.
    fn shown(&self, i: usize) -> usize {
        if self.masked { self.text[..i].chars().count() * 3 } else { i }
    }

    fn replace(&mut self, r: Range<usize>, with: &str) {
        self.text.replace_range(r.clone(), with);
        let at = r.start + with.len();
        self.set(at, at);
    }

    fn edit(&mut self, kind: Edit, r: Range<usize>, with: &str) {
        let (caret, anchor) = self.ends();
        let merge = kind != Edit::Other && caret == anchor && self.history.run == Some((kind, self.text.len(), caret));
        if !merge {
            self.checkpoint();
        }
        self.replace(r, with);
        self.history.run = Some((kind, self.text.len(), self.ends().0));
    }

    fn checkpoint(&mut self) {
        let (caret, anchor) = self.ends();
        self.drop_empty_step();
        let h = &mut self.history;
        h.redo.clear();
        h.undo.push(Snap { text: self.text.clone(), caret, anchor });
        if h.undo.len() > UNDO_LIMIT {
            h.undo.remove(0);
        }
    }

    fn drop_empty_step(&mut self) {
        if self.history.undo.last().is_some_and(|s| s.text == self.text) {
            self.history.undo.pop();
        }
    }

    fn end_composition(&mut self, r: Range<usize>, with: &str) {
        self.replace(r, with);
        self.marked = None;
        self.history.run = None;
        self.drop_empty_step();
    }

    fn step(&mut self, back: bool) -> bool {
        if self.marked().is_some() {
            return false;
        }
        let (caret, anchor) = self.ends();
        let h = &mut self.history;
        let (from, to) = if back { (&mut h.undo, &mut h.redo) } else { (&mut h.redo, &mut h.undo) };
        let Some(s) = from.pop() else { return false };
        to.push(Snap { text: std::mem::replace(&mut self.text, s.text), caret, anchor });
        h.run = None;
        self.set(s.caret, s.anchor);
        true
    }

    fn take_order(&self) -> Option<Order> {
        let s = self.sel.get();
        self.sel.set(Sel { order: None, ..s });
        s.order
    }

    /// A word of a password would show where its spaces are: ⌥ moves past all of it.
    fn word(&self, left: bool, i: usize) -> usize {
        match (self.masked, left) {
            (true, true) => 0,
            (true, false) => self.text.len(),
            (false, true) => word_left(&self.text, i),
            (false, false) => word_right(&self.text, i),
        }
    }

    /// The clipboard's text as this field takes it: a field drawn wrapped keeps line
    /// breaks; a one-line field joins the lines with spaces, and a password keeps only its first.
    fn pasted(&self, cx: &App) -> Option<String> {
        let raw = cx.read_from_clipboard()?.text()?;
        let raw = raw.replace("\r\n", "\n").replace('\r', "\n");
        let text = if self.sel.get().wrap {
            raw
        } else if self.masked || !raw.contains('\n') {
            raw.lines().next().unwrap_or_default().to_string()
        } else {
            raw.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ")
        };
        Some(text.chars().map(|c| if c == '\t' { ' ' } else { c }).filter(|c| *c == '\n' || !c.is_control()).collect())
    }

    fn paste(&mut self, cx: &App) -> Key {
        let Some(text) = self.pasted(cx) else { return Key::Ignored };
        self.edit(Edit::Other, self.selection(), &text);
        Key::Edited
    }

    fn cut(&mut self, cx: &App) -> Key {
        match copy(&self.text, self.sel.get(), self.masked, cx) {
            Some(r) => {
                self.edit(Edit::Other, r, "");
                Key::Edited
            }
            None => Key::Ignored,
        }
    }

    fn apply(&mut self, o: Order, cx: &App) -> Key {
        match o {
            Order::Cut => self.cut(cx),
            Order::Paste => self.paste(cx),
            Order::Clear if self.text.is_empty() => Key::Ignored,
            Order::Clear => {
                self.edit(Edit::Other, 0..self.text.len(), "");
                Key::Edited
            }
        }
    }

    /// The index a row above or below `caret`, in a field drawn on more than one row.
    /// `None` in a field of one row, or one not drawn since its text changed.
    fn row(&self, caret: usize, up: bool) -> Option<usize> {
        let layout = self.drawn.borrow().clone()?;
        if self.masked || layout.len() != self.text.len() {
            return None;
        }
        let (lh, b) = (layout.line_height(), layout.bounds());
        if b.size.height < lh * 1.5 {
            return None;
        }
        let p = layout.position_for_index(caret)?;
        let y = p.y + lh / 2. + if up { -lh } else { lh };
        Some(if y < b.top() {
            0
        } else if y > b.bottom() {
            self.text.len()
        } else {
            index_at(&layout, &self.text, false, point(p.x, y))
        })
    }

    /// ↑ ↓: ⌘ to the ends, ⌥ by paragraph, plain by row where there are rows; ⇧ extends.
    fn vertical(&mut self, up: bool, m: &Modifiers) -> Key {
        let (caret, anchor) = self.ends();
        let (s, len) = (self.text.as_str(), self.text.len());
        let to = if m.platform {
            if up { 0 } else { len }
        } else if m.alt {
            if up { line_start(s, prev(s, caret)) } else { line_end(s, next(s, caret)) }
        } else if let Some(i) = self.row(caret, up) {
            i
        } else if m.shift {
            if up { 0 } else { len }
        } else {
            return if up { Key::Up } else { Key::Down };
        };
        self.set(to, if m.shift { anchor } else { to });
        Key::Edited
    }

    pub fn handle(&mut self, ks: &Keystroke, cx: &App) -> Key {
        let m = &ks.modifiers;
        let k = ks.key.as_str();
        if k == ime::EDITED {
            return Key::Edited;
        }
        let was = self.marked();
        // macOS still holds the composition: undoing under it would leave the two apart.
        if was.is_some() && k == "z" && m.secondary() {
            return Key::Ignored;
        }
        self.marked = None;
        if let Some(r) = was {
            match k {
                // Enter and Esc end the composition; they never submit or close past it.
                "enter" => return Key::Edited,
                "escape" => {
                    self.end_composition(r, "");
                    return Key::Edited;
                }
                _ => {}
            }
        }
        if k == ORDER {
            return self.take_order().map_or(Key::Ignored, |o| self.apply(o, cx));
        }
        let (caret, anchor) = self.ends();
        let sel = caret.min(anchor)..caret.max(anchor);
        let (s, len) = (self.text.as_str(), self.text.len());
        // The Emacs keys every macOS text field has.
        let emacs = m.control && !m.platform && !m.alt;
        let wrap = self.sel.get().wrap;
        match k {
            "enter" if wrap && (m.shift || m.alt) && !m.platform && !m.control => {
                self.edit(Edit::Other, sel, "\n");
                Key::Edited
            }
            "enter" => Key::Submit,
            "escape" => Key::Cancel,
            "up" | "down" => self.vertical(k == "up", m),
            "p" | "n" if emacs => self.vertical(k == "p", &Modifiers { control: false, ..*m }),
            // ⇧Tab goes back, which no owner has: it must not go forward as Tab does.
            "tab" if !m.control && !m.platform && !m.alt && !m.shift => Key::Complete,
            "tab" => Key::Ignored,
            // → at the end takes the suggestion, like an omnibox.
            "right" if !m.control && !m.platform && !m.alt && !m.shift && sel.is_empty() && caret == len => {
                Key::Complete
            }
            "left" | "right" | "home" | "end" => {
                let left = matches!(k, "left" | "home");
                let arrow = matches!(k, "left" | "right");
                // A plain arrow collapses a selection to its edge; ⌘ jumps to the line's ends, ⌥ by word.
                let to = if arrow && !m.shift && !m.platform && !m.alt && !sel.is_empty() {
                    if left { sel.start } else { sel.end }
                } else if !arrow {
                    if left { 0 } else { len }
                } else if m.platform {
                    if left { line_start(s, caret) } else { line_end(s, caret) }
                } else if m.alt {
                    self.word(left, caret)
                } else if left {
                    prev(s, caret)
                } else {
                    next(s, caret)
                };
                self.set(to, if m.shift { anchor } else { to });
                Key::Edited
            }
            "a" | "e" | "b" | "f" if emacs => {
                let to = match k {
                    "a" => line_start(s, caret),
                    "e" => line_end(s, caret),
                    "b" => prev(s, caret),
                    _ => next(s, caret),
                };
                self.set(to, if m.shift { anchor } else { to });
                Key::Edited
            }
            "backspace" | "delete" | "h" | "d" if emacs == matches!(k, "h" | "d") => {
                let back = matches!(k, "backspace" | "h");
                let (cmd, alt) = (m.secondary(), m.alt);
                let one = sel.is_empty() && !cmd && !alt;
                let r = if !sel.is_empty() {
                    sel
                } else if back {
                    (if cmd { line_start(s, caret) } else if alt { self.word(true, caret) } else { prev(s, caret) })..caret
                } else {
                    caret..if cmd { line_end(s, caret) } else if alt { self.word(false, caret) } else { next(s, caret) }
                };
                if r.is_empty() {
                    return Key::Ignored;
                }
                self.edit(if one { Edit::Deleting } else { Edit::Other }, r, "");
                Key::Edited
            }
            "k" if emacs => {
                let end = line_end(s, caret);
                let r = if !sel.is_empty() { sel } else if end == caret { caret..next(s, caret) } else { caret..end };
                if r.is_empty() {
                    return Key::Ignored;
                }
                if !self.masked {
                    self.killed = s[r.clone()].to_string();
                }
                self.edit(Edit::Other, r, "");
                Key::Edited
            }
            "y" if emacs && !self.killed.is_empty() => {
                let text = self.killed.clone();
                self.edit(Edit::Other, sel, &text);
                Key::Edited
            }
            "z" if m.secondary() => {
                if self.step(!m.shift) { Key::Edited } else { Key::Ignored }
            }
            "a" if m.secondary() => {
                self.set(len, 0);
                Key::Edited
            }
            "c" if m.secondary() => {
                copy(s, self.sel.get(), self.masked, cx);
                Key::Ignored
            }
            "x" if m.secondary() => self.cut(cx),
            "v" if m.secondary() => self.paste(cx),
            _ if m.platform || m.control => Key::Ignored,
            // A secret never reaches the input method: its keys type directly.
            // ponytail: so dead keys and press-and-hold accents do not compose in a
            // password field; a password that needs them is pasted.
            _ => match &ks.key_char {
                Some(c) if self.masked => {
                    let c = c.clone();
                    self.edit(Edit::Typing, sel, &c);
                    Key::Edited
                }
                Some(_) => Key::Text,
                None => Key::Ignored,
            },
        }
    }

    /// `focused`: only the field that gets the keys shows its (pulsing) caret and its selection.
    pub fn render(
        &self,
        focused: bool,
        placeholder: &'static str,
        text: Hsla,
        dim: Hsla,
        selection: Hsla,
    ) -> impl IntoElement {
        self.render_with(false, focused, placeholder, text, dim, selection)
    }

    /// Long text flows onto more lines instead of being cut at the edge, and the field
    /// takes line breaks (pasted, or ⇧↩ / ⌥↩).
    pub fn render_wrapped(
        &self,
        focused: bool,
        placeholder: &'static str,
        text: Hsla,
        dim: Hsla,
        selection: Hsla,
    ) -> impl IntoElement {
        self.render_with(true, focused, placeholder, text, dim, selection)
    }

    /// An × that empties the field, shown while it has text: for search fields, beside `render`.
    /// The click goes on to the owner, which gives the field the keyboard as for any click on it.
    pub fn clear_button(&self, color: Hsla) -> Option<impl IntoElement> {
        if self.text.is_empty() {
            return None;
        }
        let state = self.sel.clone();
        Some(
            div()
                .id("field-clear")
                .debug_selector(|| "field-clear".into())
                .flex_none()
                .p(px(2.))
                .cursor_pointer()
                .opacity(0.7)
                .hover(|d| d.opacity(1.))
                .on_click(move |_, window, cx| order(&state, Order::Clear, window, cx))
                .child(icon("x", 12., color)),
        )
    }

    fn render_with(
        &self,
        wrap: bool,
        focused: bool,
        placeholder: &'static str,
        text: Hsla,
        dim: Hsla,
        selection: Hsla,
    ) -> impl IntoElement {
        self.sel.set(Sel { wrap, ..self.sel.get() });
        let empty = self.text.is_empty();
        let (caret, anchor) = self.ends();
        let shown: SharedString = if empty {
            placeholder.into()
        } else if self.masked {
            "\u{2022}".repeat(self.text.chars().count()).into()
        } else {
            self.text.clone().into()
        };
        let (c, a) = (self.shown(caret), self.shown(anchor));
        let highlight = match self.marked() {
            Some(r) => {
                let line = UnderlineStyle { thickness: px(1.), color: Some(text), wavy: false };
                Some((r, HighlightStyle { underline: Some(line), ..Default::default() }))
            }
            None => {
                let pick = HighlightStyle { background_color: Some(selection), ..Default::default() };
                (focused && c != a).then(|| (c.min(a)..c.max(a), pick))
            }
        };
        let styled = StyledText::new(shown).with_highlights(highlight);
        let hit = Hit {
            layout: styled.layout().clone(),
            state: self.sel.clone(),
            drawn: self.drawn.clone(),
            src: self.text.clone().into(),
            masked: self.masked,
        };
        let (on_down, on_menu) = (hit.clone(), hit.clone());
        let layer = div().absolute().inset_0();
        let layer = if focused {
            // Keyed by the caret and the text, so the caret is at full strength each time it moves.
            let moved = ((c as u64) << 32) | self.text.len() as u64;
            layer
                .with_animation(("caret", moved), pulse(), move |d, t| d.child(hit.overlay(c, wrap, Some((text, t)))))
                .into_any_element()
        } else {
            layer.child(hit.overlay(c, wrap, None)).into_any_element()
        };
        div()
            .relative()
            .flex()
            .items_center()
            // The whole box, not just the glyphs, takes the click.
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .cursor_text()
            .line_height(gpui::relative(1.25))
            .text_color(if empty { dim } else { text })
            .on_mouse_down(MouseButton::Left, move |e: &MouseDownEvent, window, cx| {
                on_down.click(e, window);
                // Focused, the press is the field's: a row around it must not toggle or start a drag.
                // Unfocused, it goes on up so the owner can focus the field.
                if focused {
                    cx.stop_propagation();
                }
            })
            // The field's own menu, never the menu of a row around it.
            .on_mouse_down(MouseButton::Right, move |e: &MouseDownEvent, window, cx| {
                on_menu.menu(e.position, window, cx);
                cx.stop_propagation();
            })
            .child(if wrap {
                div().flex_1().min_w_0().child(styled)
            } else {
                div().flex_shrink_0().whitespace_nowrap().ml(-self.sel.get().scroll).child(styled)
            })
            .child(layer)
    }
}

/// What a click, a drag and the caret need from the drawn text.
#[derive(Clone)]
struct Hit {
    layout: TextLayout,
    state: Rc<Cell<Sel>>,
    drawn: Rc<RefCell<Option<TextLayout>>>,
    src: SharedString,
    masked: bool,
}

/// The byte index of `src` nearest a window position on its drawn `layout`.
fn index_at(layout: &TextLayout, src: &str, masked: bool, pos: Point<Pixels>) -> usize {
    let lh = layout.line_height();
    let mut p = pos - layout.bounds().origin;
    let lines = layout.line_layouts();
    let mut start = 0;
    let mut i = 0;
    for (n, line) in lines.iter().enumerate() {
        let h = line.size(lh).height;
        if p.y < h || n + 1 == lines.len() {
            p.y = p.y.max(px(0.)).min(h - px(1.));
            i = start + line.closest_index_for_position(p, lh).unwrap_or_else(|i| i);
            break;
        }
        p.y -= h;
        start += line.len() + 1;
    }
    if masked {
        src.char_indices().nth(i / 3).map_or(src.len(), |(b, _)| b)
    } else {
        i.min(src.len())
    }
}

impl Hit {
    fn index(&self, pos: Point<Pixels>) -> usize {
        index_at(&self.layout, &self.src, self.masked, pos)
    }

    /// Click places the caret, shift-click extends, double picks a word, triple all.
    /// A password has no words to show: a double-click picks all of it.
    fn click(&self, e: &MouseDownEvent, window: &mut Window) {
        let (len, i) = (self.src.len(), self.index(e.position));
        let (_, anchor) = ends(&self.src, self.state.get());
        let by_word = e.click_count == 2 && !self.masked;
        let (caret, anchor) = match e.click_count {
            0 | 1 if e.modifiers.shift => (i, anchor),
            0 | 1 => (i, i),
            _ if by_word => word_at(&self.src, i),
            _ => (len, 0),
        };
        put(&self.state, len, caret, anchor);
        let word = by_word.then_some((anchor, caret));
        self.state.set(Sel { dragging: e.click_count <= 1 || by_word, word, pointer: e.position, ..self.state.get() });
        window.refresh();
    }

    /// Picks what the menu acts on as macOS does: a click inside the selection keeps it,
    /// elsewhere it picks the word under the pointer.
    fn menu(&self, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
        let (src, len, i) = (self.src.clone(), self.src.len(), self.index(at));
        let (caret, anchor) = ends(&src, self.state.get());
        if caret == anchor || i < caret.min(anchor) || i > caret.max(anchor) {
            let (caret, anchor) = if self.masked { (i, i) } else { word_at(&src, i) };
            put(&self.state, len, caret, anchor);
        }
        self.state.set(Sel { dragging: false, word: None, ..self.state.get() });
        window.refresh();
        let Some(Menus(show)) = cx.try_global::<Menus>().cloned() else { return };
        let (caret, anchor) = ends(&src, self.state.get());
        let some = caret != anchor && !self.masked;
        let paste = cx.read_from_clipboard().and_then(|c| c.text()).is_some();
        let item = |label: &str, id, enabled| MenuItem::Action { label: label.into(), enabled, checked: false, id };
        let items = vec![
            item("Cut", 0, some),
            item("Copy", 1, some),
            item("Paste", 2, paste),
            MenuItem::Separator,
            item("Select All", 3, len > 0),
        ];
        let (state, masked) = (self.state.clone(), self.masked);
        show(at, items, window, cx, Box::new(move |picked, window, cx| match picked {
            Some(0) => order(&state, Order::Cut, window, cx),
            Some(1) => {
                copy(&src, state.get(), masked, cx);
            }
            Some(2) => order(&state, Order::Paste, window, cx),
            Some(3) => {
                put(&state, len, len, 0);
                window.refresh();
            }
            _ => {}
        }));
    }

    /// Paints the caret (`color`: base colour and pulse), keeps it in view, and tracks drags.
    fn overlay(&self, caret: usize, wrap: bool, color: Option<(Hsla, f32)>) -> impl IntoElement {
        let hit = self.clone();
        canvas(|_, _, _| {}, move |bounds: Bounds<Pixels>, _, window, cx| {
            let layout = &hit.layout;
            // Stored only once painted: an unmeasured layout panics when asked for positions.
            *hit.drawn.borrow_mut() = Some(layout.clone());
            let mut p = layout.position_for_index(caret);
            if let (false, Some(p)) = (wrap, p.as_mut()) {
                // ponytail: the text follows the caret a frame late; the caret itself is on time.
                let s = hit.state.get();
                let right = bounds.right() - px(2.);
                let shift = if p.x > right { p.x - right } else { (p.x - bounds.left()).min(px(0.)) };
                let mut scroll = s.scroll + shift;
                // Once the text fits again, give back the room at its end.
                let room = right - (layout.bounds().right() - shift);
                if room > px(0.) {
                    scroll -= room.min(scroll);
                }
                let scroll = scroll.max(px(0.));
                if scroll != s.scroll {
                    p.x -= scroll - s.scroll;
                    hit.state.set(Sel { scroll, ..s });
                    window.refresh();
                }
                // A drag held past an end goes on selecting, a character a frame, as the text scrolls by.
                let (c, a) = ends(&hit.src, s);
                let to = match s.pointer.x {
                    _ if !s.dragging => c,
                    x if x > bounds.right() => next(&hit.src, c),
                    x if x < bounds.left() => prev(&hit.src, c),
                    _ => c,
                };
                if to != c {
                    put(&hit.state, hit.src.len(), to, a);
                    window.request_animation_frame();
                }
            }
            if let (Some((base, t)), Some(p)) = (color, p) {
                let a = if cx.reduce_motion() { 1. } else { t };
                let lh = layout.line_height();
                window.paint_quad(fill(Bounds::new(p, size(px(1.5), lh)), Hsla { a: base.a * a, ..base }));
            }
            let drag = hit.clone();
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, _| {
                let s = drag.state.get();
                if phase != DispatchPhase::Bubble || !s.dragging {
                    return;
                }
                if e.pressed_button != Some(MouseButton::Left) {
                    return drag.state.set(Sel { dragging: false, ..s });
                }
                let src = &drag.src;
                let i = drag.index(e.position);
                let (caret, anchor) = match s.word {
                    Some((start, end)) => {
                        let (we, ws) = word_at(src, i);
                        if i < start { (ws, end) } else { (we.max(end), start) }
                    }
                    None => (i, ends(src, s).1),
                };
                put(&drag.state, src.len(), caret, anchor);
                drag.state.set(Sel { pointer: e.position, ..drag.state.get() });
                window.refresh();
            });
            let up = hit.state.clone();
            window.on_mouse_event(move |_: &MouseUpEvent, _, _, _| up.set(Sel { dragging: false, ..up.get() }));
        })
        .size_full()
    }
}

fn prev(s: &str, i: usize) -> usize {
    s[..i].char_indices().next_back().map_or(0, |(j, _)| j)
}

fn next(s: &str, i: usize) -> usize {
    s[i..].chars().next().map_or(i, |c| i + c.len_utf8())
}

fn line_start(s: &str, i: usize) -> usize {
    s[..i].rfind('\n').map_or(0, |j| j + 1)
}

fn line_end(s: &str, i: usize) -> usize {
    s[i..].find('\n').map_or(s.len(), |j| i + j)
}

/// Words are letters and digits, so ⌥← in a URL stops at each `/`, `.` and `-`.
fn word_left(s: &str, i: usize) -> usize {
    s[..i].trim_end_matches(|c: char| !c.is_alphanumeric()).trim_end_matches(char::is_alphanumeric).len()
}

fn word_right(s: &str, i: usize) -> usize {
    let rest = s[i..].trim_start_matches(|c: char| !c.is_alphanumeric()).trim_start_matches(char::is_alphanumeric);
    s.len() - rest.len()
}

/// The word around `i`, as (end, start): a double-click leaves the caret at its end.
fn word_at(s: &str, i: usize) -> (usize, usize) {
    let start = s[..i].trim_end_matches(char::is_alphanumeric).len();
    (s.len() - s[i..].trim_start_matches(char::is_alphanumeric).len(), start)
}

/// A slow breath, so a focused field reads as focused; it starts at full strength, and
/// under reduce motion it holds steady.
fn pulse() -> Animation {
    let breathe = pulsating_between(0.15, 1.0);
    Animation::new(Duration::from_millis(1000)).repeat().with_easing(move |t| breathe(t + 0.25))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(field: &mut TextField, s: &str, cx: &App) -> Key {
        field.handle(&Keystroke::parse(s).unwrap(), cx)
    }

    fn typed(field: &mut TextField, c: &str, _: &App) {
        field.replace_text_in_range(None, c);
    }

    #[gpui::test]
    fn typing_replaces_selection_then_appends(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let mut f = TextField::selected("https://old".into());
            typed(&mut f, "a", cx);
            typed(&mut f, "a", cx);
            assert_eq!(f.text, "aa");
            assert_eq!(key(&mut f, "backspace", cx), Key::Edited);
            assert_eq!(f.text, "a");
            assert_eq!(key(&mut f, "enter", cx), Key::Submit);
            assert_eq!(key(&mut f, "cmd-w", cx), Key::Ignored);
            assert_eq!(key(&mut f, "tab", cx), Key::Complete);
            assert_eq!(key(&mut f, "shift-tab", cx), Key::Ignored, "⇧Tab never goes forward");
            let backtab = Keystroke { key_char: Some("\t".into()), ..Keystroke::parse("shift-tab").unwrap() };
            assert_eq!(f.handle(&backtab, cx), Key::Ignored, "⇧Tab with its tab character neither types nor goes forward");
        });
    }

    #[gpui::test]
    fn arrows_collapse_the_selection_instead_of_completing(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let mut f = TextField::selected("https://old".into());
            assert_eq!(key(&mut f, "right", cx), Key::Edited);
            assert_eq!(f.ends(), (11, 11));
            assert_eq!(key(&mut f, "right", cx), Key::Complete);
            assert_eq!(key(&mut f, "cmd-a", cx), Key::Edited);
            assert_eq!(key(&mut f, "left", cx), Key::Edited);
            assert_eq!(f.ends(), (0, 0), "← collapses a selection to its start");
            assert_eq!(f.text, "https://old");
        });
    }

    #[gpui::test]
    fn the_caret_moves_and_edits_in_the_middle(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let mut f = TextField { text: "https://a.com/x".into(), ..Default::default() };
            assert_eq!(f.ends().0, f.text.len(), "set text leaves the caret at the end");
            key(&mut f, "alt-left", cx);
            key(&mut f, "alt-left", cx);
            assert_eq!(f.ends().0, "https://a.".len());
            typed(&mut f, "é", cx);
            assert_eq!(f.text, "https://a.écom/x");
            key(&mut f, "left", cx);
            key(&mut f, "delete", cx);
            assert_eq!(f.text, "https://a.com/x", "forward delete takes the multibyte char");
            key(&mut f, "backspace", cx);
            assert_eq!(f.text, "https://acom/x");
            key(&mut f, "cmd-backspace", cx);
            assert_eq!(f.text, "com/x");
            assert_eq!(key(&mut f, "right", cx), Key::Edited, "→ moves before the end");
            key(&mut f, "end", cx);
            assert_eq!(key(&mut f, "right", cx), Key::Complete, "→ at the end completes");
            key(&mut f, "home", cx);
            key(&mut f, "alt-delete", cx);
            assert_eq!(f.text, "/x");
        });
    }

    #[gpui::test]
    fn shift_extends_and_edits_replace_the_selection(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let mut f = TextField { text: "https://a.com/path".into(), ..Default::default() };
            key(&mut f, "shift-alt-left", cx);
            key(&mut f, "shift-left", cx);
            assert_eq!(f.ends(), ("https://a.com".len(), f.text.len()), "anchor stays put");
            key(&mut f, "shift-right", cx);
            typed(&mut f, "x", cx);
            assert_eq!(f.text, "https://a.com/x");
            key(&mut f, "shift-cmd-left", cx);
            assert_eq!(key(&mut f, "right", cx), Key::Edited, "→ collapses a selection, never completes");
            assert_eq!(f.ends(), (f.text.len(), f.text.len()));
            key(&mut f, "shift-home", cx);
            key(&mut f, "backspace", cx);
            assert_eq!(f.text, "");
        });
    }

    #[gpui::test]
    fn undo_takes_back_a_typed_run_a_paste_and_a_run_of_deletes(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let mut f = TextField::default();
            for c in ["a", "b", "c"] {
                typed(&mut f, c, cx);
            }
            cx.write_to_clipboard(gpui::ClipboardItem::new_string("XY".into()));
            key(&mut f, "cmd-v", cx);
            key(&mut f, "backspace", cx);
            key(&mut f, "backspace", cx);
            assert_eq!(f.text, "abc");
            key(&mut f, "cmd-z", cx);
            assert_eq!(f.text, "abcXY");
            key(&mut f, "cmd-z", cx);
            assert_eq!(f.text, "abc");
            key(&mut f, "cmd-z", cx);
            assert_eq!(f.text, "");
            assert_eq!(key(&mut f, "cmd-z", cx), Key::Ignored);
            key(&mut f, "shift-cmd-z", cx);
            assert_eq!((f.text.as_str(), f.ends()), ("abc", (3, 3)));
            key(&mut f, "left", cx);
            typed(&mut f, "!", cx);
            assert_eq!(f.text, "ab!c");
            assert_eq!(key(&mut f, "shift-cmd-z", cx), Key::Ignored, "an edit drops what was undone");
            typed(&mut f, "?", cx);
            key(&mut f, "cmd-z", cx);
            assert_eq!(f.text, "abc", "typing after moving the caret is its own step");
        });
    }

    #[gpui::test]
    fn a_cut_is_one_step(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let mut f = TextField::selected("cut me".into());
            key(&mut f, "cmd-x", cx);
            assert_eq!(f.text, "");
            key(&mut f, "cmd-z", cx);
            assert_eq!((f.text.as_str(), f.ends()), ("cut me", (6, 0)));
        });
    }

    #[gpui::test]
    fn an_owner_reset_leaves_no_undo_and_no_composition(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let mut f = TextField::default();
            typed(&mut f, "draft", cx);
            f = TextField::default();
            assert_eq!(key(&mut f, "cmd-z", cx), Key::Ignored);
            assert_eq!(f.text, "");

            f.replace_and_mark_text_in_range(None, "abc", None);
            f.text.clear();
            cx.write_to_clipboard(gpui::ClipboardItem::new_string("xyz".into()));
            key(&mut f, "cmd-v", cx);
            assert_eq!((f.text.as_str(), f.marked_text_range()), ("xyz", None));
            assert_eq!(key(&mut f, "enter", cx), Key::Submit);
        });
    }

    #[test]
    fn a_double_click_picks_the_word_around_it() {
        let s = "https://example.com/a";
        assert_eq!(word_at(s, 10), (15, 8));
        assert_eq!(word_at(s, 8), (15, 8));
        assert_eq!(word_at(s, 7), (7, 7), "between separators: nothing to pick");
    }

    #[gpui::test]
    fn the_emacs_keys_move_delete_kill_and_yank(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let mut f = TextField { text: "hello world".into(), ..Default::default() };
            key(&mut f, "ctrl-a", cx);
            assert_eq!(f.ends(), (0, 0));
            key(&mut f, "ctrl-f", cx);
            key(&mut f, "ctrl-d", cx);
            assert_eq!(f.text, "hllo world");
            key(&mut f, "ctrl-h", cx);
            assert_eq!(f.text, "llo world");
            key(&mut f, "ctrl-e", cx);
            assert_eq!(f.ends(), (9, 9));
            assert_eq!(key(&mut f, "ctrl-f", cx), Key::Edited, "⌃F at the end never takes a suggestion");
            key(&mut f, "ctrl-b", cx);
            key(&mut f, "ctrl-b", cx);
            key(&mut f, "ctrl-k", cx);
            assert_eq!(f.text, "llo wor");
            key(&mut f, "ctrl-a", cx);
            key(&mut f, "ctrl-y", cx);
            assert_eq!(f.text, "ldllo wor");
            assert_eq!(key(&mut f, "ctrl-p", cx), Key::Up, "⌃P is ↑ for the owner's list");
            assert_eq!(key(&mut f, "ctrl-n", cx), Key::Down);
            assert_eq!(f.handle(&Keystroke::parse("h").unwrap().with_simulated_ime(), cx), Key::Text, "a bare h types");
        });
    }

    #[gpui::test]
    fn command_and_option_arrows_go_to_the_ends_and_shift_extends(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let mut f = TextField { text: "one two".into(), ..Default::default() };
            assert_eq!(key(&mut f, "up", cx), Key::Up, "a one-line field leaves a plain ↑ to its owner");
            key(&mut f, "cmd-up", cx);
            assert_eq!(f.ends(), (0, 0));
            key(&mut f, "shift-down", cx);
            assert_eq!(f.ends(), (7, 0));
            key(&mut f, "alt-up", cx);
            assert_eq!(f.ends(), (0, 0));
            key(&mut f, "cmd-down", cx);
            key(&mut f, "shift-up", cx);
            assert_eq!(f.ends(), (0, 7));
            key(&mut f, "right", cx);
            key(&mut f, "alt-left", cx);
            key(&mut f, "cmd-delete", cx);
            assert_eq!(f.text, "one ", "⌘⌦ deletes to the end");
            assert_eq!(key(&mut f, "cmd-delete", cx), Key::Ignored, "nothing left to delete");
        });
    }

    #[gpui::test]
    fn a_password_moves_and_deletes_as_one_word(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let mut f = TextField { text: "two words".into(), masked: true, ..Default::default() };
            key(&mut f, "alt-left", cx);
            assert_eq!(f.ends(), (0, 0));
            key(&mut f, "alt-right", cx);
            key(&mut f, "alt-backspace", cx);
            assert_eq!(f.text, "");
            f.text = "secret".into();
            key(&mut f, "ctrl-a", cx);
            key(&mut f, "ctrl-k", cx);
            assert_eq!((f.text.as_str(), f.killed.as_str()), ("", ""), "⌃K keeps no password");
        });
    }

    #[gpui::test]
    fn a_paste_joins_lines_in_a_one_line_field_and_keeps_them_in_a_wrapped_one(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string("  1 Main St \r\n\nSpringfield\n".into()));
            let mut f = TextField::default();
            key(&mut f, "cmd-v", cx);
            assert_eq!(f.text, "1 Main St Springfield");
            let mut p = TextField { masked: true, ..Default::default() };
            key(&mut p, "cmd-v", cx);
            assert_eq!(p.text, "  1 Main St ", "a password keeps its first line as it is");
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(" a\tb".into()));
            let mut f = TextField { text: "x".into(), ..Default::default() };
            key(&mut f, "cmd-v", cx);
            assert_eq!(f.text, "x a b", "one line keeps its spaces; a tab is a space");

            cx.write_to_clipboard(gpui::ClipboardItem::new_string("one\r\ntwo".into()));
            let mut w = TextField::default();
            w.sel.set(Sel { wrap: true, ..w.sel.get() });
            key(&mut w, "cmd-v", cx);
            assert_eq!(w.text, "one\ntwo");
            assert_eq!(key(&mut w, "shift-enter", cx), Key::Edited);
            assert_eq!(key(&mut w, "enter", cx), Key::Submit);
            assert_eq!(w.text, "one\ntwo\n");
            assert_eq!(key(&mut f, "shift-enter", cx), Key::Submit, "a one-line field has no line breaks");
        });
    }

    #[test]
    fn line_keys_stop_at_line_breaks() {
        let s = "ab\ncd";
        assert_eq!((line_start(s, 4), line_end(s, 4)), (3, 5));
        assert_eq!((line_start(s, 1), line_end(s, 1)), (0, 2));
        let mut f = TextField { text: s.into(), ..Default::default() };
        f.set(4, 4);
        f.sel.set(Sel { wrap: true, ..f.sel.get() });
        let run = |s: &str, f: &mut TextField| f.vertical(s.ends_with("up"), &Keystroke::parse(s).unwrap().modifiers);
        assert_eq!(run("alt-up", &mut f), Key::Edited);
        assert_eq!(f.ends(), (3, 3));
        run("alt-up", &mut f);
        assert_eq!(f.ends(), (0, 0), "⌥↑ at a line's start goes to the one before");
        run("alt-down", &mut f);
        assert_eq!(f.ends(), (2, 2));
    }

    /// A view that owns one field the way the app's views do.
    struct Probe {
        field: TextField,
        focus: gpui::FocusHandle,
        wrap: bool,
        keys: Vec<Key>,
    }

    impl Probe {
        fn on_key(&mut self, e: &gpui::KeyDownEvent, _: &mut Window, cx: &mut gpui::Context<Self>) {
            let k = self.field.handle(&e.keystroke, cx);
            self.keys.push(k);
            k.stop_unless_typed(cx);
            cx.notify();
        }
    }

    impl gpui::Render for Probe {
        fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
            let focused = self.focus.is_focused(window);
            let (ink, sel) = (gpui::black(), gpui::blue());
            let field = if self.wrap {
                self.field.render_wrapped(focused, "", ink, ink, sel).into_any_element()
            } else {
                self.field.render(focused, "", ink, ink, sel).into_any_element()
            };
            let el = div()
                .id("probe")
                .w(px(120.))
                .flex()
                .text_size(px(10.))
                .track_focus(&self.focus)
                .on_key_down(cx.listener(Self::on_key))
                .on_click(cx.listener(|p, _, window, cx| window.focus(&p.focus, cx)))
                .child(div().debug_selector(|| "probe-field".into()).flex_1().min_w_0().flex().child(field))
                .children(self.field.clear_button(ink));
            wire(el, &self.focus.clone(), true, window, cx, |p| Some(&mut p.field), Self::on_key)
        }
    }

    type Shown = Rc<RefCell<Vec<Vec<MenuItem>>>>;

    fn probe<'a>(cx: &'a mut gpui::TestAppContext, text: &str, masked: bool, wrap: bool) -> (gpui::Entity<Probe>, &'a mut gpui::VisualTestContext, Shown, Rc<Cell<Option<usize>>>) {
        let shown: Shown = Rc::default();
        let pick: Rc<Cell<Option<usize>>> = Rc::default();
        let (s, p) = (shown.clone(), pick.clone());
        cx.update(|cx| {
            cx.set_global(Menus(Rc::new(move |_, items, window, cx, done| {
                s.borrow_mut().push(items);
                let picked = p.take();
                window.defer(cx, move |window, cx| done(picked, window, cx));
            })))
        });
        let field = TextField { text: text.into(), masked, ..Default::default() };
        let (v, cx) = cx.add_window_view(|_, cx| Probe { field, focus: cx.focus_handle(), wrap, keys: vec![] });
        cx.run_until_parked();
        (v, cx, shown, pick)
    }

    fn enabled(items: &[MenuItem]) -> Vec<(String, bool)> {
        items
            .iter()
            .filter_map(|i| match i {
                MenuItem::Action { label, enabled, .. } => Some((label.clone(), *enabled)),
                _ => None,
            })
            .collect()
    }

    fn at(cx: &mut gpui::VisualTestContext, x: f32) -> Point<Pixels> {
        let b = cx.debug_bounds("probe-field").expect("the field is drawn");
        point(b.left() + px(x), b.center().y)
    }

    #[gpui::test]
    fn a_right_click_picks_the_word_and_its_menu_cuts_and_pastes_through_the_owner(cx: &mut gpui::TestAppContext) {
        let (v, cx, shown, pick) = probe(cx, "alpha beta", false, false);
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("gamma".into()));
        let word = at(cx, 2.);
        pick.set(Some(0));
        cx.simulate_mouse_down(word, MouseButton::Right, Modifiers::none());
        let want = |cut: bool| vec![("Cut".into(), cut), ("Copy".into(), cut), ("Paste".into(), true), ("Select All".into(), true)];
        assert_eq!(enabled(&shown.borrow()[0]), want(true));
        // Unfocused, the cut waits for the owner to have the field: it never edits another one.
        v.read_with(cx, |p, _| assert_eq!(p.field.text, "alpha beta"));
        cx.update(|window, cx| window.focus(&v.read(cx).focus.clone(), cx));
        v.read_with(cx, |p, _| assert_eq!(p.field.sel.get().order, None, "an order that missed is gone"));
        pick.set(Some(0));
        cx.simulate_mouse_down(word, MouseButton::Right, Modifiers::none());
        v.read_with(cx, |p, _| {
            assert_eq!(p.field.text, " beta");
            assert_eq!(p.keys.last(), Some(&Key::Edited), "the owner hears of the cut");
        });
        assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()).as_deref(), Some("alpha"));
        pick.set(Some(2));
        let p = at(cx, 0.);
        cx.simulate_mouse_down(p, MouseButton::Right, Modifiers::none());
        v.read_with(cx, |p, _| assert_eq!(p.field.text, "alpha beta"));
        cx.simulate_keystrokes("cmd-z");
        v.read_with(cx, |p, _| assert_eq!(p.field.text, " beta", "a paste from the menu is one undo step"));
        pick.set(Some(3));
        let p = at(cx, 0.);
        cx.simulate_mouse_down(p, MouseButton::Right, Modifiers::none());
        v.read_with(cx, |p, _| assert_eq!(p.field.ends(), (5, 0), "Select All"));
    }

    #[gpui::test]
    fn a_passwords_menu_has_no_cut_or_copy(cx: &mut gpui::TestAppContext) {
        let (v, cx, shown, pick) = probe(cx, "hunter two", true, false);
        cx.update(|window, cx| window.focus(&v.read(cx).focus.clone(), cx));
        cx.simulate_keystrokes("cmd-a");
        pick.set(Some(1));
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("before".into()));
        let p = at(cx, 2.);
        cx.simulate_mouse_down(p, MouseButton::Right, Modifiers::none());
        let items = enabled(&shown.borrow()[0]);
        assert_eq!(&items[..2], &[("Cut".into(), false), ("Copy".into(), false)]);
        assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()).as_deref(), Some("before"));
    }

    #[gpui::test]
    fn a_double_click_in_a_password_picks_all_of_it(cx: &mut gpui::TestAppContext) {
        let (v, cx, _, _) = probe(cx, "two words", true, false);
        let p = at(cx, 2.);
        cx.simulate_event(MouseDownEvent { position: p, button: MouseButton::Left, modifiers: Modifiers::none(), click_count: 2, first_mouse: false });
        v.read_with(cx, |p, _| assert_eq!(p.field.ends(), (9, 0)));
    }

    #[gpui::test]
    fn a_double_click_then_drag_selects_whole_words(cx: &mut gpui::TestAppContext) {
        let (v, cx, _, _) = probe(cx, "one two three", false, false);
        let start = at(cx, 1.);
        cx.simulate_event(MouseDownEvent { position: start, button: MouseButton::Left, modifiers: Modifiers::none(), click_count: 2, first_mouse: false });
        v.read_with(cx, |p, _| assert_eq!(p.field.ends(), (3, 0)));
        let into_two = v.read_with(cx, |p, _| {
            let layout = p.field.drawn.borrow().clone().unwrap();
            layout.position_for_index(5).unwrap()
        });
        cx.simulate_mouse_move(point(into_two.x, start.y), MouseButton::Left, Modifiers::none());
        v.read_with(cx, |p, _| assert_eq!(p.field.ends(), (7, 0), "the drag ends on a whole word"));
    }

    #[gpui::test]
    fn the_clear_button_empties_the_field_through_the_owner(cx: &mut gpui::TestAppContext) {
        let (v, cx, _, _) = probe(cx, "query", false, false);
        let x = cx.debug_bounds("field-clear").expect("a field with text has the ×").center();
        cx.simulate_click(x, Modifiers::none());
        v.read_with(cx, |p, _| {
            assert_eq!(p.field.text, "");
            assert_eq!(p.keys.last(), Some(&Key::Edited));
        });
        assert!(cx.debug_bounds("field-clear").is_none(), "an empty field has none");
        cx.simulate_keystrokes("cmd-z");
        v.read_with(cx, |p, _| assert_eq!(p.field.text, "query"));
    }

    #[gpui::test]
    fn up_and_down_move_between_the_rows_of_a_wrapped_field(cx: &mut gpui::TestAppContext) {
        let text = "aaaa bbbb cccc dddd eeee ffff gggg hhhh iiii jjjj kkkk";
        let (v, cx, _, _) = probe(cx, text, false, true);
        cx.update(|window, cx| window.focus(&v.read(cx).focus.clone(), cx));
        cx.run_until_parked();
        let rows = v.read_with(cx, |p, _| {
            let l = p.field.drawn.borrow().clone().unwrap();
            (l.bounds().size.height / l.line_height()).round() as usize
        });
        assert!(rows >= 3, "the text wraps onto {rows} rows");
        cx.simulate_keystrokes("up");
        let (caret, key) = v.read_with(cx, |p, _| (p.field.ends().0, p.keys.last().copied()));
        assert_eq!(key, Some(Key::Edited));
        assert!(caret < text.len() && caret > 0, "↑ goes a row up, to {caret}");
        for _ in 0..rows {
            cx.simulate_keystrokes("up");
        }
        v.read_with(cx, |p, _| assert_eq!(p.field.ends(), (0, 0), "↑ on the first row goes to the start"));
        cx.simulate_keystrokes("shift-down");
        v.read_with(cx, |p, _| {
            let (caret, anchor) = p.field.ends();
            assert!(anchor == 0 && caret > 0 && caret < text.len());
        });
    }
}
