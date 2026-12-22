use super::*;

pub(super) fn key(field: &mut TextField, s: &str, cx: &App) -> Key {
    field.handle(&Keystroke::parse(&here(s)).unwrap(), cx)
}

/// Windows has Ctrl where a Mac has ⌘, and for the word keys ⌥.
fn here(s: &str) -> String {
    if MAC { s.into() } else { s.replace("cmd-", "ctrl-").replace("alt-", "ctrl-") }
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
        key(&mut f, "shift-home", cx);
        key(&mut f, "backspace", cx);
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

#[cfg(target_os = "macos")]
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
        let mut f = TextField { text: "secret".into(), masked: true, ..Default::default() };
        key(&mut f, "ctrl-a", cx);
        key(&mut f, "ctrl-k", cx);
        assert_eq!((f.text.as_str(), f.killed.as_str()), ("", ""), "⌃K keeps no password");
    });
}

#[cfg(target_os = "windows")]
#[gpui::test]
fn the_windows_keys_go_by_word_and_line(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        let mut f = TextField { text: "one two\nthree".into(), ..Default::default() };
        f.sel.set(Sel { wrap: true, ..f.sel.get() });
        key(&mut f, "home", cx);
        assert_eq!(f.ends(), (8, 8), "Home stops at the line's start");
        key(&mut f, "ctrl-home", cx);
        assert_eq!(f.ends(), (0, 0));
        key(&mut f, "end", cx);
        assert_eq!(f.ends(), (7, 7));
        key(&mut f, "ctrl-backspace", cx);
        assert_eq!(f.text, "one \nthree");
        key(&mut f, "ctrl-z", cx);
        assert_eq!(f.text, "one two\nthree");
        key(&mut f, "ctrl-y", cx);
        assert_eq!(f.text, "one \nthree", "Ctrl+Y is redo");
        for emacs in ["ctrl-b", "ctrl-d", "ctrl-e", "ctrl-f", "ctrl-h", "ctrl-k", "ctrl-n", "ctrl-p"] {
            assert_eq!(key(&mut f, emacs, cx), Key::Ignored, "{emacs} is left to the keymap");
        }
        key(&mut f, "ctrl-a", cx);
        assert_eq!(f.ends(), (f.text.len(), 0), "Ctrl+A selects all");
    });
}

#[cfg(target_os = "macos")]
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
        key(&mut f, "cmd-backspace", cx);
        assert_eq!(f.text, "", "⌘⌫ deletes to the start");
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
    let run = |s: &str, f: &mut TextField| f.vertical(s.ends_with("up"), &Keystroke::parse(&here(s)).unwrap().modifiers);
    assert_eq!(run("alt-up", &mut f), Key::Edited);
    assert_eq!(f.ends(), (3, 3));
    run("alt-up", &mut f);
    assert_eq!(f.ends(), (0, 0), "⌥↑ at a line's start goes to the one before");
    run("alt-down", &mut f);
    assert_eq!(f.ends(), (2, 2));
}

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
    cx.simulate_keystrokes("secondary-z");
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
    cx.simulate_keystrokes("secondary-a");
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
    cx.simulate_keystrokes("secondary-z");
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
