//! The one text field behind every text box in the UI. gpui ships no text input, so
//! command keys, the mouse and the right-click menu are handled here; typed text comes
//! in through the platform's input method (`ime`).

mod ime;
mod view;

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

use crate::{icons::icon, os::MAC};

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
    word: Option<(usize, usize)>,
    pointer: Point<Pixels>,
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
    pub(crate) killed: String,
}

impl TextField {
    /// Prefilled text starts selected, so the first keystroke replaces it, like an omnibox.
    pub fn selected(text: String) -> Self {
        let f = Self { text, ..Default::default() };
        f.set(f.text.len(), 0);
        f
    }

    /// Shows `text` with the caret at `from` and what follows it selected, as an omnibox shows
    /// an inline completion: no undo step. Refused while the input method composes.
    pub(crate) fn show(&mut self, text: String, from: usize) -> bool {
        if self.marked().is_some() || !text.is_char_boundary(from) {
            return false;
        }
        self.text = text;
        self.set(from, self.text.len());
        true
    }

    /// The last edit typed a character, rather than deleting, pasting or undoing.
    pub(crate) fn last_typed(&self) -> bool {
        matches!(self.history.run, Some((Edit::Typing, ..)))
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
            view::index_at(&layout, &self.text, false, point(p.x, y))
        })
    }

    fn vertical(&mut self, up: bool, m: &Modifiers) -> Key {
        let (caret, anchor) = self.ends();
        let (s, len) = (self.text.as_str(), self.text.len());
        let to = if MAC && m.platform {
            if up { 0 } else { len }
        } else if by_word(m) {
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
        let emacs = MAC && m.control && !m.platform && !m.alt;
        // ⌘ takes an arrow or a delete to the line's end; on Windows Home and End do.
        let line = MAC && m.platform;
        let word = by_word(m);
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
                let to = if arrow && !m.shift && !line && !word && !sel.is_empty() {
                    if left { sel.start } else { sel.end }
                } else if !arrow && (MAC || m.control) {
                    if left { 0 } else { len }
                } else if line || !arrow {
                    if left { line_start(s, caret) } else { line_end(s, caret) }
                } else if word {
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
                let one = sel.is_empty() && !line && !word;
                let r = if !sel.is_empty() {
                    sel
                } else if back {
                    (if line { line_start(s, caret) } else if word { self.word(true, caret) } else { prev(s, caret) })..caret
                } else {
                    caret..if line { line_end(s, caret) } else if word { self.word(false, caret) } else { next(s, caret) }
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
            "y" if !MAC && m.control => {
                if self.step(false) { Key::Edited } else { Key::Ignored }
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
}
/// ⌥ on a Mac, Ctrl on Windows: arrows and deletes go by word, ↑ and ↓ by line.
fn by_word(m: &Modifiers) -> bool {
    if MAC { m.alt } else { m.control }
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

#[cfg(test)]
mod tests;
