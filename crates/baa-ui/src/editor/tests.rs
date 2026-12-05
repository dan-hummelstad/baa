//! The editor through the mail composer that owns it, on `MockHost`: the page is the mock's
//! recorder, so each test reads the scripts the editor ran and answers the reads it made.

use std::{
    any::Any,
    sync::{Arc, PoisonError, RwLock},
    time::Duration,
};

use baa_mail::{DraftId, Mail};
use baa_model::ChromeStyle;
use baa_web::MenuItem;
use gpui::{ClipboardItem, Entity, Modifiers, TestAppContext, VisualTestContext};
use serde_json::{json, Value};

use super::{
    commands::{command, Run},
    script::{self, args_of},
    Cmd, EditorId, TICK,
};
use crate::{mail::Field, mock::MockPage, tests_mail::*};

/// The skin is one process-wide setting that every window's render writes: a test that
/// switches it to ASCII holds the write side, every other test the read side.
static SKIN: RwLock<()> = RwLock::new(());

struct Ed {
    id: EditorId,
    draft: DraftId,
    page: Entity<MockPage>,
    _skin: Box<dyn Any>,
}

fn setup(cx: &mut TestAppContext) -> (B, &mut VisualTestContext, Ed, Arc<Mail>) {
    let skin: Box<dyn Any> = Box::new(SKIN.read().unwrap_or_else(PoisonError::into_inner));
    composer(cx, skin)
}

fn composer(cx: &mut TestAppContext, skin: Box<dyn Any>) -> (B, &mut VisualTestContext, Ed, Arc<Mail>) {
    let (b, cx, mail, _) = with_account(cx);
    b.update_in(cx, |b, window, cx| b.new_message(window, cx));
    cx.run_until_parked();
    let draft = b.read_with(cx, |b, _| b.mail.as_ref().unwrap().state.front).expect("a draft is in front");
    let (id, page) = b.read_with(cx, |b, _| {
        let e = &b.composer(draft).unwrap().editor;
        (e.id, e.page.clone())
    });
    (b, cx, Ed { id, draft, page, _skin: skin }, mail)
}

fn scripts(ed: &Ed, cx: &mut VisualTestContext) -> Vec<String> {
    ed.page.read_with(cx, |p, _| p.scripts.borrow().clone())
}

fn last_script(ed: &Ed, cx: &mut VisualTestContext) -> String {
    scripts(ed, cx).pop().expect("the editor ran a script")
}

fn page_has_keyboard(ed: &Ed, cx: &mut VisualTestContext) -> bool {
    let focus = ed.page.read_with(cx, |p, _| p.focus.clone());
    cx.update(|window, _| focus.is_focused(window))
}

fn focus_page(b: &B, ed: &Ed, cx: &mut VisualTestContext) {
    b.update_in(cx, |b, window, cx| b.focus_editor(ed.id, window, cx));
    assert!(page_has_keyboard(ed, cx));
}

fn focus_subject(b: &B, cx: &mut VisualTestContext) {
    b.update_in(cx, |b, window, cx| b.focus_mail_field(Field::Subject, window, cx));
}

fn selector(cmd: Cmd) -> &'static str {
    Box::leak(format!("editor-cmd-{}", cmd as u64).into_boxed_str())
}

fn lit(cmd: Cmd) -> &'static str {
    Box::leak(format!("editor-lit-{}", cmd as u64).into_boxed_str())
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    assert!(drawn(cx, selector), "nothing is drawn as {selector}");
    let at = cx.debug_bounds(selector).unwrap().center();
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
}

fn right_click(cx: &mut VisualTestContext, selector: &'static str) {
    assert!(drawn(cx, selector), "nothing is drawn as {selector}");
    let at = cx.debug_bounds(selector).unwrap().center();
    cx.simulate_event(gpui::MouseDownEvent { button: gpui::MouseButton::Right, position: at, modifiers: Modifiers::none(), click_count: 1, first_mouse: false });
    cx.simulate_event(gpui::MouseUpEvent { button: gpui::MouseButton::Right, position: at, modifiers: Modifiers::none(), click_count: 1 });
    cx.run_until_parked();
}

fn keys(cx: &mut VisualTestContext, keystrokes: &str) {
    cx.simulate_keystrokes(keystrokes);
    cx.run_until_parked();
}

fn state(extra: Value) -> Value {
    let mut base = json!({ "ready": true, "stamp": [1, 0] });
    base.as_object_mut().unwrap().extend(extra.as_object().cloned().unwrap_or_default());
    base
}

/// Answers the state read that is out, waiting for the next tick when none is.
fn answer_state(ed: &Ed, cx: &mut VisualTestContext, answer: Value) {
    for _ in 0..3 {
        let pending = ed.page.read_with(cx, |p, _| {
            let mut evals = p.evals.borrow_mut();
            evals.iter().rposition(|(s, _)| s == script::STATE).map(|i| evals.remove(i))
        });
        if let Some((_, done)) = pending {
            cx.update(|_, cx| done(Ok(answer), cx));
            cx.run_until_parked();
            return;
        }
        cx.executor().advance_clock(TICK);
        cx.run_until_parked();
    }
    panic!("the editor never read its state");
}

fn answer_read(ed: &Ed, cx: &mut VisualTestContext, html: &str, text: &str) {
    let (_, done) = ed
        .page
        .read_with(cx, |p, _| {
            let mut evals = p.evals.borrow_mut();
            evals.iter().rposition(|(s, _)| s == script::READ).map(|i| evals.remove(i))
        })
        .expect("the body was read");
    cx.update(|_, cx| done(Ok(json!({ "html": html, "text": text })), cx));
    cx.run_until_parked();
}

fn last_menu(b: &B, cx: &mut VisualTestContext) -> Vec<MenuItem> {
    b.read_with(cx, |b, _| b.host.menus.borrow().last().expect("a menu was shown").clone())
}

fn top_labels(items: &[MenuItem]) -> Vec<String> {
    items
        .iter()
        .filter_map(|i| match i {
            MenuItem::Action { label, .. } | MenuItem::Submenu { label, .. } => Some(label.clone()),
            MenuItem::Separator => None,
        })
        .collect()
}

fn item_id(items: &[MenuItem], path: &[&str]) -> usize {
    let (first, rest) = path.split_first().unwrap();
    for item in items {
        match item {
            MenuItem::Action { label, id, .. } if rest.is_empty() && label == first => return *id,
            MenuItem::Submenu { label, items } if !rest.is_empty() && label == first => return item_id(items, rest),
            _ => {}
        }
    }
    panic!("{path:?} is not in {items:?}")
}

/// Opens a menu with `open` to read its items, opens it again with `path` picked.
fn choose(b: &B, cx: &mut VisualTestContext, open: impl Fn(&mut VisualTestContext), path: &[&str]) {
    open(cx);
    let id = item_id(&last_menu(b, cx), path);
    b.read_with(cx, |b, _| b.host.menu_pick.set(Some(id)));
    open(cx);
    cx.run_until_parked();
}

fn run_js(cmd: Cmd) -> String {
    let Run::Js(name, arg) = command(cmd).run else { panic!("{cmd:?} is not a page function") };
    script::call(name, &arg.json().into_iter().collect::<Vec<_>>())
}

#[gpui::test]
fn each_button_of_the_arc_toolbar_calls_its_page_function_and_gives_the_page_the_keyboard(cx: &mut TestAppContext) {
    let (b, cx, ed, _mail) = setup(cx);
    let buttons = [Cmd::Undo, Cmd::Redo, Cmd::Bold, Cmd::Italic, Cmd::Underline, Cmd::Strike, Cmd::Bullets, Cmd::Numbers, Cmd::Outdent, Cmd::Indent];
    for cmd in buttons {
        focus_subject(&b, cx);
        assert!(!page_has_keyboard(&ed, cx));
        let before = scripts(&ed, cx).len();
        click(cx, selector(cmd));
        let after = scripts(&ed, cx);
        assert_eq!(after.len(), before + 1, "{cmd:?} runs one script");
        assert_eq!(after.last().unwrap(), &run_js(cmd), "{cmd:?}");
        assert!(page_has_keyboard(&ed, cx), "{cmd:?} gives the page the keyboard");
    }
}

fn open_picker(cmd: Cmd) -> impl Fn(&mut VisualTestContext) {
    move |cx| click(cx, selector(cmd))
}

#[gpui::test]
fn the_font_picker_lists_the_fonts_and_calls_font_with_the_stack(cx: &mut TestAppContext) {
    let (b, cx, ed, _mail) = setup(cx);
    choose(&b, cx, open_picker(Cmd::Font), &["Georgia"]);
    assert_eq!(last_script(&ed, cx), r#"baaEd.font("Georgia, serif")"#);
    let labels = top_labels(&last_menu(&b, cx));
    assert_eq!(labels, ["Default", "Arial", "Georgia", "Times New Roman", "Verdana", "Tahoma", "Trebuchet MS", "Courier New"]);

    choose(&b, cx, open_picker(Cmd::Font), &["Times New Roman"]);
    assert_eq!(args_of(&last_script(&ed, cx), "font"), [json!("'Times New Roman', Times, serif")]);
    choose(&b, cx, open_picker(Cmd::Font), &["Default"]);
    assert_eq!(last_script(&ed, cx), "baaEd.font(null)");
}

#[gpui::test]
fn the_size_picker_calls_size_with_the_point_size(cx: &mut TestAppContext) {
    let (b, cx, ed, _mail) = setup(cx);
    choose(&b, cx, open_picker(Cmd::Size), &["14"]);
    assert_eq!(args_of(&last_script(&ed, cx), "size")[0].as_f64(), Some(14.));
    let labels = top_labels(&last_menu(&b, cx));
    assert_eq!(labels.first().map(String::as_str), Some("8"));
    assert!(labels.contains(&"10.5".to_owned()) && labels.last().map(String::as_str) == Some("72"));
    choose(&b, cx, open_picker(Cmd::Size), &["10.5"]);
    assert_eq!(args_of(&last_script(&ed, cx), "size")[0].as_f64(), Some(10.5));
}

#[gpui::test]
fn the_style_picker_calls_block_and_shows_all_styles(cx: &mut TestAppContext) {
    let (b, cx, ed, _mail) = setup(cx);
    choose(&b, cx, open_picker(Cmd::Style), &["Heading 2"]);
    assert_eq!(last_script(&ed, cx), r#"baaEd.block("h2")"#);
    assert_eq!(top_labels(&last_menu(&b, cx)), ["Normal", "Heading 1", "Heading 2", "Heading 3", "Title", "Subtitle", "Quote", "Code"]);
}

#[gpui::test]
fn the_colour_and_highlight_pickers_call_color_and_highlight_with_null_for_automatic(cx: &mut TestAppContext) {
    let (b, cx, ed, _mail) = setup(cx);
    choose(&b, cx, open_picker(Cmd::Color), &["Automatic"]);
    assert_eq!(last_script(&ed, cx), "baaEd.color(null)");
    choose(&b, cx, open_picker(Cmd::Color), &["Dark Red"]);
    assert_eq!(last_script(&ed, cx), r##"baaEd.color("#c00000")"##);
    choose(&b, cx, open_picker(Cmd::Highlight), &["Yellow"]);
    assert_eq!(last_script(&ed, cx), r##"baaEd.highlight("#ffff00")"##);
    choose(&b, cx, open_picker(Cmd::Highlight), &["No Colour"]);
    assert_eq!(last_script(&ed, cx), "baaEd.highlight(null)");
}

#[gpui::test]
fn the_table_picker_is_a_grid_of_submenus_and_calls_table_with_rows_and_columns(cx: &mut TestAppContext) {
    let (b, cx, ed, _mail) = setup(cx);
    choose(&b, cx, open_picker(Cmd::Table), &["3 Rows", "3 × 4"]);
    assert_eq!(last_script(&ed, cx), "baaEd.table(3,4)");
    let rows = last_menu(&b, cx);
    assert_eq!(top_labels(&rows).len(), 8);
    assert_eq!(top_labels(&rows)[..2], ["1 Row", "2 Rows"]);
    choose(&b, cx, open_picker(Cmd::Table), &["8 Rows", "8 × 8"]);
    assert_eq!(last_script(&ed, cx), "baaEd.table(8,8)");
}

#[gpui::test]
fn the_date_picker_inserts_the_text_of_the_item_picked(cx: &mut TestAppContext) {
    let (b, cx, ed, _mail) = setup(cx);
    let open = |cx: &mut VisualTestContext| {
        b.update_in(cx, |b, window, cx| b.editor_command(ed.id, Cmd::Date, Some(gpui::point(gpui::px(300.), gpui::px(100.))), window, cx));
        cx.run_until_parked();
    };
    open(cx);
    let items = last_menu(&b, cx);
    assert_eq!(items.len(), 5);
    let MenuItem::Action { label, .. } = items[2].clone() else { panic!("an item") };
    choose(&b, cx, open, &[&label]);
    assert_eq!(args_of(&last_script(&ed, cx), "insertText"), [json!(label)]);
    assert!(label.len() == 10 && label.as_bytes()[4] == b'-', "{label}");
}

#[gpui::test]
fn the_shortcuts_run_the_page_function_while_the_page_has_the_keyboard(cx: &mut TestAppContext) {
    let (b, cx, ed, _mail) = setup(cx);
    let table: &[(&str, &str)] = &[
        ("cmd-b", r#"baaEd.exec("bold")"#),
        ("cmd-i", r#"baaEd.exec("italic")"#),
        ("cmd-u", r#"baaEd.exec("underline")"#),
        ("cmd-shift-x", r#"baaEd.exec("strikeThrough")"#),
        ("cmd-&", r#"baaEd.exec("insertOrderedList")"#),
        ("cmd-*", r#"baaEd.exec("insertUnorderedList")"#),
        ("cmd-]", r#"baaEd.exec("indent")"#),
        ("cmd-[", r#"baaEd.exec("outdent")"#),
        ("cmd-shift-l", r#"baaEd.align("left")"#),
        ("cmd-shift-e", r#"baaEd.align("center")"#),
        ("cmd-shift-r", r#"baaEd.align("right")"#),
        ("cmd-shift-j", r#"baaEd.align("justify")"#),
        ("cmd-alt-1", r#"baaEd.block("h1")"#),
        ("cmd-alt-2", r#"baaEd.block("h2")"#),
        ("cmd-alt-3", r#"baaEd.block("h3")"#),
        ("cmd-alt-0", r#"baaEd.block("normal")"#),
        ("cmd-\\", "baaEd.clear()"),
        ("cmd->", "baaEd.grow(1)"),
        ("cmd-<", "baaEd.grow(-1)"),
    ];
    for (key, expected) in table {
        focus_page(&b, &ed, cx);
        let before = scripts(&ed, cx).len();
        keys(cx, key);
        let after = scripts(&ed, cx);
        assert_eq!(after.get(before).map(String::as_str), Some(*expected), "{key}");
        assert!(page_has_keyboard(&ed, cx), "{key} leaves the page the keyboard");
    }
    assert!(drawn(cx, "mail-composer"), "⌘[ and ⌘] went to the editor, not to the mail view or the browser");
    b.read_with(cx, |b, _| assert_eq!(b.mail.as_ref().unwrap().state.front, Some(ed.draft)));
}

#[gpui::test]
fn cmd_k_opens_the_link_bar_with_the_keyboard_in_it(cx: &mut TestAppContext) {
    let (b, cx, ed, _mail) = setup(cx);
    focus_page(&b, &ed, cx);
    keys(cx, "cmd-k");
    assert!(drawn(cx, "editor-bar"));
    assert!(!page_has_keyboard(&ed, cx));
    let bar_focus = b.read_with(cx, |b, _| b.editor(ed.id).unwrap().bar_focus.clone());
    assert!(cx.update(|window, _| bar_focus.is_focused(window)));
}

#[gpui::test]
fn cmd_alt_shift_v_pastes_the_clipboard_as_plain_text(cx: &mut TestAppContext) {
    let (b, cx, ed, _mail) = setup(cx);
    cx.write_to_clipboard(ClipboardItem::new_string("a <b>plain</b> \"line\"".into()));
    focus_page(&b, &ed, cx);
    keys(cx, "cmd-alt-shift-v");
    assert_eq!(args_of(&last_script(&ed, cx), "insertText"), [json!("a <b>plain</b> \"line\"")]);
}

#[gpui::test]
fn the_formatting_keys_do_nothing_to_the_editor_while_the_subject_has_the_keyboard(cx: &mut TestAppContext) {
    let (b, cx, ed, _mail) = setup(cx);
    focus_subject(&b, cx);
    let before = scripts(&ed, cx);
    for key in ["cmd-b", "cmd-shift-x", "cmd-&", "cmd-]", "cmd-alt-1", "cmd-shift-e", "cmd-\\", "cmd-k"] {
        keys(cx, key);
        assert_eq!(scripts(&ed, cx), before, "{key}");
    }
    assert!(!drawn(cx, "editor-bar"), "⌘K opens no link bar from the Subject");
}

#[gpui::test]
fn the_state_the_page_reports_lights_the_buttons_and_checks_the_font(cx: &mut TestAppContext) {
    let (b, cx, ed, _mail) = setup(cx);
    answer_state(&ed, cx, state(json!({ "on": ["bold", "ul", "center"], "font": "Georgia", "size": 14, "color": "#ff0000" })));
    assert!(drawn(cx, lit(Cmd::Bold)) && drawn(cx, lit(Cmd::Bullets)));
    assert!(!drawn(cx, lit(Cmd::Italic)) && !drawn(cx, lit(Cmd::Numbers)));

    open_picker(Cmd::Font)(cx);
    let checked: Vec<String> = last_menu(&b, cx)
        .into_iter()
        .filter_map(|i| match i {
            MenuItem::Action { label, checked: true, .. } => Some(label),
            _ => None,
        })
        .collect();
    assert_eq!(checked, ["Georgia"]);
    open_picker(Cmd::Size)(cx);
    let sizes: Vec<String> = last_menu(&b, cx)
        .into_iter()
        .filter_map(|i| match i {
            MenuItem::Action { label, checked: true, .. } => Some(label),
            _ => None,
        })
        .collect();
    assert_eq!(sizes, ["14"]);
}

#[gpui::test]
fn a_change_the_page_reports_marks_the_draft_unsaved_and_autosave_stores_the_body(cx: &mut TestAppContext) {
    let (b, cx, ed, mail) = setup(cx);
    focus_page(&b, &ed, cx);
    let dirty = |b: &B, cx: &mut VisualTestContext| b.read_with(cx, |b, _| b.composer(ed.draft).unwrap().dirty);

    answer_state(&ed, cx, state(json!({ "stamp": [1, 0] })));
    assert!(!dirty(&b, cx), "the first ready state is the document as loaded");
    answer_state(&ed, cx, state(json!({ "stamp": [1, 0] })));
    assert!(!dirty(&b, cx), "the same stamp is no change");
    answer_state(&ed, cx, state(json!({ "stamp": [1, 1] })));
    assert!(dirty(&b, cx));

    cx.executor().advance_clock(Duration::from_secs(3));
    cx.run_until_parked();
    answer_read(&ed, cx, "<p>Typed</p>", "Typed");
    assert_eq!(mail.draft(ed.draft).expect("the draft is kept").html, "<p>Typed</p>");
    assert!(!dirty(&b, cx));
}

fn type_in_bar(cx: &mut VisualTestContext, text: &str) {
    cx.simulate_input(text);
    cx.run_until_parked();
}

fn bar_error(b: &B, ed: &Ed, cx: &mut VisualTestContext) -> Option<String> {
    b.read_with(cx, |b, _| b.editor(ed.id).unwrap().bar.as_ref().and_then(|bar| bar.error.clone()))
}

#[gpui::test]
fn the_link_bar_refuses_a_script_address_and_makes_a_link_of_a_bare_host(cx: &mut TestAppContext) {
    let (b, cx, ed, _mail) = setup(cx);
    focus_page(&b, &ed, cx);
    keys(cx, "cmd-k");
    type_in_bar(cx, "Example");
    keys(cx, "tab");
    type_in_bar(cx, "javascript:alert(1)");
    let before = scripts(&ed, cx);
    keys(cx, "enter");
    assert!(bar_error(&b, &ed, cx).is_some(), "an error is shown");
    assert!(drawn(cx, "editor-bar"), "the bar stays");
    assert_eq!(scripts(&ed, cx), before, "no baaEd.link ran");

    keys(cx, &"backspace ".repeat("javascript:alert(1)".len()));
    assert_eq!(bar_error(&b, &ed, cx), None, "editing clears the error");
    type_in_bar(cx, "example.com");
    keys(cx, "enter");
    assert_eq!(last_script(&ed, cx), r#"baaEd.link("https://example.com/","Example")"#);
    assert!(!drawn(cx, "editor-bar"));
    assert!(page_has_keyboard(&ed, cx));
}

#[gpui::test]
fn the_link_bar_applies_with_its_button_and_cancel_gives_the_page_the_keyboard_back(cx: &mut TestAppContext) {
    let (b, cx, ed, _mail) = setup(cx);
    focus_page(&b, &ed, cx);
    keys(cx, "cmd-k");
    keys(cx, "tab");
    type_in_bar(cx, "ola@example.com");
    click(cx, "editor-bar-apply-0");
    assert_eq!(last_script(&ed, cx), r#"baaEd.link("mailto:ola@example.com","")"#);

    keys(cx, "cmd-k");
    assert!(drawn(cx, "editor-bar"));
    keys(cx, "escape");
    assert!(!drawn(cx, "editor-bar") && page_has_keyboard(&ed, cx));
}

#[gpui::test]
fn a_link_at_the_caret_shows_a_strip_whose_remove_link_calls_unlink(cx: &mut TestAppContext) {
    let (b, cx, ed, _mail) = setup(cx);
    assert!(!drawn(cx, "editor-strip"));
    answer_state(&ed, cx, state(json!({ "link": { "href": "https://www.example.com/a/b", "text": "here" } })));
    assert!(drawn(cx, "editor-strip"));
    click(cx, "editor-strip-7");
    assert_eq!(last_script(&ed, cx), "baaEd.unlink()");

    answer_state(&ed, cx, state(json!({ "link": { "href": "https://www.example.com/a/b", "text": "here" } })));
    click(cx, "editor-strip-6");
    assert!(drawn(cx, "editor-bar"), "Edit Link opens the bar");
    let fields = b.read_with(cx, |b, _| b.editor(ed.id).unwrap().bar.as_ref().map(|bar| bar.fields.iter().map(|f| f.text.clone()).collect::<Vec<_>>()));
    assert_eq!(fields, Some(vec!["here".to_owned(), "https://www.example.com/a/b".to_owned()]));
}

const HOSTILE: &str = "a\"b'c`d</script><script>alert(1)</script>\\e\nf\r\u{2028}${x})//";

fn one_line(script: &str) {
    assert!(!script.contains('\n') && !script.contains('\r'), "one line: {script}");
}

#[gpui::test]
fn a_font_name_with_quotes_script_tags_and_newlines_arrives_as_data(cx: &mut TestAppContext) {
    let (b, cx, ed, _mail) = setup(cx);
    b.update_in(cx, |b, window, cx| b.editor_call(ed.id, "font", &[json!(HOSTILE)], window, cx));
    let script = last_script(&ed, cx);
    assert_eq!(args_of(&script, "font"), [json!(HOSTILE)]);
    one_line(&script);
}

#[gpui::test]
fn link_text_and_alt_text_with_quotes_script_tags_and_backslashes_arrive_as_data(cx: &mut TestAppContext) {
    let (b, cx, ed, _mail) = setup(cx);
    let typed = "a\"b'c`d</script><script>alert(1)</script>\\e${x})//";
    focus_page(&b, &ed, cx);
    keys(cx, "cmd-k");
    type_in_bar(cx, typed);
    keys(cx, "tab");
    type_in_bar(cx, "example.com/?q=\"'`<>\\${x}");
    keys(cx, "enter");
    let script = last_script(&ed, cx);
    let args = args_of(&script, "link");
    assert_eq!(args[1], json!(typed));
    assert!(args[0].as_str().unwrap().starts_with("https://example.com/?q="), "{args:?}");
    one_line(&script);

    answer_state(&ed, cx, state(json!({ "image": { "alt": "cat", "width": 480, "natural": [800, 600], "align": "" } })));
    click(cx, "editor-strip-1");
    assert!(drawn(cx, "editor-bar"), "Alt Text… opens the alt bar");
    type_in_bar(cx, typed);
    keys(cx, "enter");
    let script = last_script(&ed, cx);
    assert_eq!(args_of(&script, "image")[0], json!("alt"));
    assert_eq!(args_of(&script, "image")[1], json!(typed));
    one_line(&script);
}

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

fn named_file(name: &str, bytes: &[u8]) -> std::path::PathBuf {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!("baa-editor-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn insert(b: &B, ed: &Ed, cx: &mut VisualTestContext, paths: Vec<std::path::PathBuf>) -> Vec<std::path::PathBuf> {
    b.update_in(cx, |b, window, cx| b.insert_pictures(ed.id, &paths, None, window, cx))
}

fn toast(b: &B, cx: &mut VisualTestContext) -> Option<String> {
    b.read_with(cx, |b, _| b.toast.as_ref().map(|t| t.to_string()))
}

#[gpui::test]
fn a_png_is_embedded_as_a_data_url_with_the_file_stem_as_alt_text(cx: &mut TestAppContext) {
    let (b, cx, ed, _mail) = setup(cx);
    let others = insert(&b, &ed, cx, vec![named_file("my cat.png", PNG)]);
    assert!(others.is_empty());
    assert_eq!(last_script(&ed, cx), r#"baaEd.insertImage("data:image/png;base64,iVBORw0KGgo=","my cat",null)"#);
}

#[gpui::test]
fn a_picture_over_10_mb_a_heic_and_a_text_file_named_png_are_refused_with_a_toast(cx: &mut TestAppContext) {
    let (b, cx, ed, _mail) = setup(cx);
    let before = scripts(&ed, cx);

    let mut big = PNG.to_vec();
    big.resize(10 * 1024 * 1024 + 1, 0);
    insert(&b, &ed, cx, vec![named_file("big.png", &big)]);
    assert!(toast(&b, cx).is_some_and(|t| t.contains("10 MB") && t.contains("big.png")), "{:?}", toast(&b, cx));

    insert(&b, &ed, cx, vec![named_file("IMG_1.heic", b"\0\0\0\x18ftypheic")]);
    assert!(toast(&b, cx).is_some_and(|t| t.contains("HEIC")), "{:?}", toast(&b, cx));

    insert(&b, &ed, cx, vec![named_file("fake.png", b"just text")]);
    assert!(toast(&b, cx).is_some_and(|t| t.contains("fake.png") && t.contains("not a PNG")), "{:?}", toast(&b, cx));

    insert(&b, &ed, cx, vec![named_file("exactly.png", &{
        let mut ok = PNG.to_vec();
        ok.resize(10 * 1024 * 1024, 0);
        ok
    })]);
    let after = scripts(&ed, cx);
    assert_eq!(after.len(), before.len() + 1, "only the picture of exactly 10 MB went in");
    assert!(after.last().unwrap().starts_with("baaEd.insertImage("));
}

#[gpui::test]
fn only_the_first_of_several_dropped_pictures_is_placed_at_the_drop_point(cx: &mut TestAppContext) {
    let (b, cx, ed, _mail) = setup(cx);
    let paths = [named_file("One.png", PNG), named_file("Two.png", PNG)];
    b.update_in(cx, |b, window, cx| b.insert_pictures(ed.id, &paths, Some(gpui::point(gpui::px(300.), gpui::px(300.))), window, cx));
    let placed: Vec<Value> = scripts(&ed, cx).iter().filter(|s| s.starts_with("baaEd.insertImage(")).map(|s| args_of(s, "insertImage")[2].clone()).collect();
    assert!(placed[0].is_array() && placed[1].is_null(), "the second follows the first: {placed:?}");
}

#[gpui::test]
fn files_dropped_on_the_body_go_in_as_pictures_or_attachments_and_on_the_fields_are_all_attachments(cx: &mut TestAppContext) {
    let (b, cx, ed, _mail) = setup(cx);
    let (png, pdf) = (named_file("Shot.png", PNG), named_file("Plan.pdf", b"%PDF"));
    let drag = |cx: &mut VisualTestContext, at: gpui::Point<gpui::Pixels>| {
        let paths = gpui::ExternalPaths(vec![png.clone(), pdf.clone()].into());
        cx.simulate_event(gpui::FileDropEvent::Entered { position: at, paths });
        cx.simulate_event(gpui::FileDropEvent::Pending { position: at });
        cx.run_until_parked();
    };
    let submit = |cx: &mut VisualTestContext, at: gpui::Point<gpui::Pixels>| {
        cx.simulate_event(gpui::FileDropEvent::Submit { position: at });
        cx.run_until_parked();
    };
    let attachments = |b: &B, cx: &mut VisualTestContext| b.read_with(cx, |b, _| b.composer(ed.draft).unwrap().attachments.clone());

    let drop_at = cx.debug_bounds("editor-page").expect("the body is drawn").center();
    drag(cx, drop_at);
    let body = cx.debug_bounds("editor-page").unwrap();
    submit(cx, drop_at);
    let script = last_script(&ed, cx);
    let args = args_of(&script, "insertImage");
    assert!(args[0].as_str().unwrap().starts_with("data:image/png;base64,"));
    assert_eq!(args[1], json!("Shot"));
    let at: Vec<f32> = args[2].as_array().expect("a drop has a position").iter().map(|v| v.as_f64().unwrap() as f32).collect();
    let expected = drop_at - body.origin;
    assert!((at[0] - f32::from(expected.x)).abs() < 1. && (at[1] - f32::from(expected.y)).abs() < 1., "{at:?} {expected:?}");
    assert_eq!(attachments(&b, cx), [(pdf.clone(), Some(4))], "the PDF is attached");

    let before = scripts(&ed, cx).len();
    let field = cx.debug_bounds("mail-send").unwrap().center();
    drag(cx, field);
    submit(cx, field);
    assert_eq!(scripts(&ed, cx).len(), before, "nothing went into the body");
    let names: Vec<_> = attachments(&b, cx).into_iter().map(|(p, _)| p).collect();
    assert_eq!(names, [pdf, png]);
}

#[gpui::test]
fn an_attachment_that_takes_the_message_over_25_mb_adds_the_warning_line_once_saved(cx: &mut TestAppContext) {
    let (b, cx, ed, _mail) = setup(cx);
    let save = |b: &B, cx: &mut VisualTestContext, ed: &Ed| {
        b.update(cx, |b, cx| b.add_attachments(ed.draft, vec![], cx));
        cx.executor().advance_clock(Duration::from_secs(3));
        cx.run_until_parked();
        answer_read(ed, cx, "<p>Hi</p>", "Hi");
    };
    let body_top = |cx: &mut VisualTestContext| cx.debug_bounds("editor-page").unwrap().origin.y;

    b.update(cx, |b, cx| b.add_attachments(ed.draft, vec![named_file("small.txt", b"hi")], cx));
    save(&b, cx, &ed);
    assert!(drawn(cx, "mail-file-0"));
    let top = body_top(cx);

    let mut big = vec![0u8; 26 * 1024 * 1024];
    big[0] = 1;
    b.update(cx, |b, cx| b.add_attachments(ed.draft, vec![named_file("big.bin", &big)], cx));
    save(&b, cx, &ed);
    assert!(body_top(cx) > top, "the 25 MB line pushes the body down: {top:?} {:?}", body_top(cx));
}

#[gpui::test]
fn the_ascii_skin_draws_the_ribbon_tabs_and_the_insert_tab_has_the_table_button(cx: &mut TestAppContext) {
    let skin: Box<dyn Any> = Box::new(SKIN.write().unwrap_or_else(PoisonError::into_inner));
    let (b, cx, _ed, _mail) = composer(cx, skin);
    let chrome = |b: &B, cx: &mut VisualTestContext, style| {
        b.update(cx, |b, cx| {
            b.settings.chrome = style;
            cx.notify();
        });
        cx.run_until_parked();
    };
    chrome(&b, cx, ChromeStyle::Ascii);
    let drawn_all = (0..3).all(|i| drawn(cx, ["editor-ribbon-0", "editor-ribbon-1", "editor-ribbon-2"][i]));
    let table_before = drawn(cx, selector(Cmd::Table));
    click(cx, "editor-ribbon-1");
    let table_on_insert = drawn(cx, selector(Cmd::Table));
    chrome(&b, cx, ChromeStyle::Arc);
    assert!(drawn_all, "the three ribbon tabs");
    assert!(!table_before, "Message has no Table");
    assert!(table_on_insert, "Insert has the Table button");
    assert!(!drawn(cx, "editor-ribbon-0"), "Arc has no ribbon");
    assert!(drawn(cx, "editor-more-0"));
}

#[gpui::test]
fn the_arc_toolbar_has_the_more_button_and_a_right_click_opens_its_menu(cx: &mut TestAppContext) {
    let (b, cx, _ed, _mail) = setup(cx);
    assert!(drawn(cx, "editor-more-0"));
    assert!(!drawn(cx, "editor-ribbon-0"));
    click(cx, "editor-more-0");
    assert_eq!(top_labels(&last_menu(&b, cx)), ["Insert", "Format Text", "Paragraph", "Edit"]);
    right_click(cx, "editor-toolbar");
    assert_eq!(top_labels(&last_menu(&b, cx)), ["Insert", "Format Text", "Paragraph", "Edit"]);
}

#[gpui::test]
fn a_picture_at_the_caret_shows_the_strip_and_its_menu_removes_the_picture(cx: &mut TestAppContext) {
    let (b, cx, ed, _mail) = setup(cx);
    answer_state(&ed, cx, state(json!({ "image": { "alt": "cat", "width": 480, "natural": [800, 600], "align": "" } })));
    assert!(drawn(cx, "editor-strip"));
    right_click(cx, "editor-strip");
    assert_eq!(top_labels(&last_menu(&b, cx)), ["Size", "Position", "Alt Text…", "Remove Picture"]);
    choose(&b, cx, |cx| right_click(cx, "editor-strip"), &["Remove Picture"]);
    assert_eq!(last_script(&ed, cx), r#"baaEd.image("remove",null)"#);

    choose(&b, cx, |cx| right_click(cx, "editor-strip"), &["Size", "Medium"]);
    assert_eq!(last_script(&ed, cx), r#"baaEd.image("width","medium")"#);
    choose(&b, cx, |cx| right_click(cx, "editor-strip"), &["Position", "Centre"]);
    assert_eq!(last_script(&ed, cx), r#"baaEd.image("align","center")"#);

    click(cx, "editor-strip-2");
    assert_eq!(last_script(&ed, cx), r#"baaEd.image("remove",null)"#);
}

#[gpui::test]
fn a_table_at_the_caret_shows_the_strip_and_header_row_toggles_the_header(cx: &mut TestAppContext) {
    let (b, cx, ed, _mail) = setup(cx);
    answer_state(&ed, cx, state(json!({ "table": { "rows": 2, "cols": 3, "header": true, "borders": true } })));
    assert!(drawn(cx, "editor-strip"));
    click(cx, "editor-strip-4");
    assert_eq!(last_script(&ed, cx), r#"baaEd.tableOp("header")"#);
    click(cx, "editor-strip-5");
    assert_eq!(last_script(&ed, cx), r#"baaEd.tableOp("borders")"#);
    choose(&b, cx, |cx| right_click(cx, "editor-strip"), &["Insert", "Row Below"]);
    assert_eq!(last_script(&ed, cx), r#"baaEd.tableOp("rowBelow")"#);
}

#[gpui::test]
fn a_null_state_means_the_functions_are_gone_and_installs_the_script_again(cx: &mut TestAppContext) {
    let (b, cx, ed, _mail) = setup(cx);
    focus_page(&b, &ed, cx);
    answer_state(&ed, cx, state(json!({})));
    let before = scripts(&ed, cx).len();
    answer_state(&ed, cx, Value::Null);
    let after = scripts(&ed, cx);
    assert_eq!(after.len(), before + 2);
    assert_eq!(after[before], script::EDITOR_JS);
    assert!(after[before + 1].starts_with("baaEd.look("), "{}", after[before + 1]);
}

#[gpui::test]
fn a_toolbar_button_and_cmd_k_leave_the_keyboard_on_a_claude_approval_sheet(cx: &mut TestAppContext) {
    let (b, cx, ed, _mail) = setup(cx);
    open(&b, cx, "https://github.com/");
    b.update_in(cx, |b, window, cx| b.show_mail(true, window, cx));
    b.update(cx, |b, cx| b.set_claude_enabled(true, cx));
    let (tx, _rx) = std::sync::mpsc::channel();
    let click_tool = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "click", "arguments": {"x": 1, "y": 2}}});
    b.update_in(cx, |b, window, cx| b.agent_message(1, &click_tool.to_string(), tx, window, cx));
    cx.run_until_parked();
    assert_eq!(b.read_with(cx, |b, _| b.agent.asks.len()), 1, "the sheet is up");

    let sheet_has_keyboard = |cx: &mut VisualTestContext| {
        let sheet = b.read_with(cx, |b, _| b.input_focus.clone());
        cx.update(|window, _| sheet.is_focused(window))
    };
    click(cx, selector(Cmd::Bold));
    assert!(sheet_has_keyboard(cx) && !page_has_keyboard(&ed, cx), "a toolbar button");

    b.update_in(cx, |b, window, cx| b.focus_editor(ed.id, window, cx));
    keys(cx, "cmd-k");
    assert!(sheet_has_keyboard(cx) && !page_has_keyboard(&ed, cx), "⌘K");
}
