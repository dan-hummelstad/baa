//! The drawn field: its text, caret and selection, and what the mouse does on it.

use super::*;

impl TextField {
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
pub(super) fn index_at(layout: &TextLayout, src: &str, masked: bool, pos: Point<Pixels>) -> usize {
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

/// A slow breath, so a focused field reads as focused; it starts at full strength, and
/// under reduce motion it holds steady.
fn pulse() -> Animation {
    let breathe = pulsating_between(0.15, 1.0);
    Animation::new(Duration::from_millis(1000)).repeat().with_easing(move |t| breathe(t + 0.25))
}
