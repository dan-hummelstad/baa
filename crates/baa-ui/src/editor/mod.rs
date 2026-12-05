//! A rich-text editor: one editor page (`DocumentKind::Editor`, a sandboxed `contenteditable`
//! frame under the document policy, PLAN-mail.md §6) and everything about formatting it.
//!
//! An owner keeps an [`Editor`] (from [`Browser::new_editor`]) and lists it in
//! `Browser::editors`; it draws [`Browser::render_editor_toolbar`] and
//! [`Browser::render_editor_page`], reads the content with [`Editor::read`], and hears of
//! every change through the callback it passed in. Nothing here knows who the owner is.

pub(crate) mod commands;
mod bars;
mod menus;
mod pictures;
pub(crate) mod script;
mod toolbar;
#[cfg(test)]
mod tests;

use std::{
    cell::Cell,
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

use baa_model::ProfileId;
use baa_web::{DocumentKind, PageHandle, WebHost};
use gpui::{canvas, div, prelude::*, AnyElement, App, Bounds, Context, Entity, FocusHandle, Pixels, Point, Window};
use serde::Deserialize;
use serde_json::{json, Value};

pub(crate) use bars::Bar;
pub(crate) use commands::Cmd;
use commands::{command, Arg, Run};
pub(crate) use menus::EditorMenu;

use crate::{
    actions::Format,
    browser::{Browser, MenuKind},
};

// ponytail: the page cannot tell the shell anything (no page-to-host channel), so its state is
// read on this tick while it has the keyboard and after every command; the ceiling is a channel
// in the engine, which would make the toolbar follow the caret at once and cost no polling.
const TICK: Duration = Duration::from_millis(400);

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub(crate) struct EditorId(u64);

#[derive(Clone, Default, Deserialize, Debug, PartialEq)]
#[serde(default)]
pub(crate) struct LinkAt {
    pub(crate) href: String,
    pub(crate) text: String,
}

#[derive(Clone, Default, Deserialize, Debug, PartialEq)]
#[serde(default)]
pub(crate) struct ImageAt {
    pub(crate) alt: String,
    pub(crate) width: Option<f64>,
    pub(crate) natural: (f64, f64),
    pub(crate) align: String,
}

#[derive(Clone, Default, Deserialize, Debug, PartialEq)]
#[serde(default)]
pub(crate) struct TableAt {
    pub(crate) rows: u32,
    pub(crate) cols: u32,
    pub(crate) header: bool,
    pub(crate) borders: bool,
}

/// What the page last said about its selection (`state()` in `editor.js`).
#[derive(Clone, Default, Deserialize, Debug, PartialEq)]
#[serde(default)]
pub(crate) struct Selection {
    pub(crate) ready: bool,
    /// The document's serial and its count of changes.
    pub(crate) stamp: (u64, u64),
    pub(crate) on: Vec<String>,
    pub(crate) font: String,
    pub(crate) size: Option<f64>,
    pub(crate) color: String,
    pub(crate) highlight: String,
    pub(crate) text: String,
    pub(crate) link: Option<LinkAt>,
    pub(crate) image: Option<ImageAt>,
    pub(crate) table: Option<TableAt>,
    pub(crate) undo: bool,
    pub(crate) redo: bool,
    pub(crate) note: String,
}

impl Selection {
    pub(crate) fn has(&self, key: &str) -> bool {
        !key.is_empty() && self.on.iter().any(|k| k == key)
    }
}

pub(crate) type OnChange<H> = Rc<dyn Fn(&mut Browser<H>, &mut Context<Browser<H>>)>;

pub(crate) struct Editor<H: WebHost> {
    pub(crate) id: EditorId,
    pub(crate) page: Entity<H::Page>,
    pub(crate) state: Selection,
    /// The stamp the owner last heard of; `None` until the document is ready.
    seen: Option<(u64, u64)>,
    /// Ticks a state read has been out for.
    reading: u8,
    had_keyboard: bool,
    pub(crate) bar: Option<Bar>,
    pub(crate) bar_focus: FocusHandle,
    pub(crate) ribbon: usize,
    pub(crate) toolbar_width: Rc<Cell<Pixels>>,
    pub(crate) page_bounds: Rc<Cell<Bounds<Pixels>>>,
    /// The owner's default look for unformatted text, as CSS for the page's body.
    body_style: &'static str,
    on_change: OnChange<H>,
}

impl<H: WebHost> Editor<H> {
    /// The content as HTML and as plain text, or `None` when the page could not say.
    pub(crate) fn read(&self, cx: &App, done: impl FnOnce(Option<(String, String)>, &mut App) + 'static) {
        let keep = self.page.clone();
        self.page.read(cx).eval_value(
            script::READ,
            Box::new(move |body, cx| {
                let _keep = keep;
                let body = body.ok().and_then(|b| Some((b["html"].as_str()?.to_owned(), b["text"].as_str()?.to_owned())));
                done(body, cx)
            }),
        );
    }

    pub(crate) fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.page.read(cx).focus_handle(cx)
    }

    fn eval(&self, script: &str, cx: &App) {
        self.page.read(cx).eval(script);
    }

    fn install(&self, cx: &App) {
        self.eval(script::EDITOR_JS, cx);
        self.eval(&script::call("look", &[json!(self.body_style)]), cx);
    }
}

impl Arg {
    fn json(self) -> Option<Value> {
        match self {
            Arg::None => None,
            Arg::Str(s) => Some(json!(s)),
            Arg::Num(n) => Some(json!(n)),
        }
    }
}

impl<H: WebHost> Browser<H> {
    pub(crate) fn editor(&self, id: EditorId) -> Option<&Editor<H>> {
        self.editors().find(|e| e.id == id)
    }

    pub(crate) fn editor_mut(&mut self, id: EditorId) -> Option<&mut Editor<H>> {
        self.editors_mut().find(|e| e.id == id)
    }

    /// An editor holding `html`, in `profile`'s storage, showing unformatted text in
    /// `body_style`. `on_change` runs after each change the page reports, typing included.
    pub(crate) fn new_editor(&self, profile: ProfileId, html: &str, body_style: &'static str, on_change: OnChange<H>, window: &mut Window, cx: &mut Context<Self>) -> Editor<H> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = EditorId(NEXT.fetch_add(1, Ordering::Relaxed));
        let page = self.host.create_document(profile, DocumentKind::Editor, window, cx);
        page.read(cx).set_document(html);
        self.tick_editor(id, cx);
        let editor = Editor {
            id,
            page,
            state: Selection::default(),
            seen: None,
            reading: 0,
            had_keyboard: false,
            bar: None,
            bar_focus: cx.focus_handle(),
            ribbon: 0,
            toolbar_width: Rc::default(),
            page_bounds: Rc::default(),
            body_style,
            on_change,
        };
        editor.install(cx);
        editor
    }

    /// Gives the page the keyboard, unless a prompt holds it.
    pub(crate) fn focus_editor(&self, id: EditorId, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(e) = self.editor(id) {
            self.focus_unless_prompt(&e.focus_handle(cx), window, cx);
        }
    }

    pub(crate) fn editor_command(&mut self, id: EditorId, cmd: Cmd, at: Option<Point<Pixels>>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.editor(id) else { return };
        match command(cmd).run {
            Run::Js(name, arg) => self.editor_call(id, name, &arg.json().into_iter().collect::<Vec<_>>(), window, cx),
            Run::Menu(pick) => {
                let at = at.unwrap_or_else(|| e.page_bounds.get().origin);
                self.open_menu_for(toolbar::key(cmd), MenuKind::Editor(id, EditorMenu::Pick(pick)), at, window, cx);
            }
            Run::Link => self.open_editor_bar(id, bars::BarKind::Link, window, cx),
            Run::Picture => self.pick_pictures(id, cx),
            Run::PastePlain => match cx.read_from_clipboard().and_then(|c| c.text()) {
                Some(text) => self.editor_call(id, "insertText", &[json!(text)], window, cx),
                None => self.focus_editor(id, window, cx),
            },
            Run::Emoji if self.prompt_shown() => {}
            Run::Emoji => {
                self.focus_editor(id, window, cx);
                window.show_character_palette();
            }
        }
    }

    /// Runs `baaEd.<name>(args)` in the page, gives it the keyboard back, and reads its state.
    pub(crate) fn editor_call(&mut self, id: EditorId, name: &str, args: &[Value], window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.editor(id) else { return };
        e.eval(&script::call(name, args), cx);
        self.focus_editor(id, window, cx);
        self.refresh_editor(id, cx);
    }

    fn tick_editor(&self, id: EditorId, cx: &mut Context<Self>) {
        let (window, this) = (self.window_handle(), cx.entity().downgrade());
        cx.spawn(async move |_, cx| loop {
            cx.background_executor().timer(TICK).await;
            let alive = window.update(cx, |_, window, cx| this.update(cx, |b, cx| b.editor_tick(id, window, cx)));
            if !matches!(alive, Ok(Ok(true))) {
                break;
            }
        })
        .detach();
    }

    fn editor_tick(&mut self, id: EditorId, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(e) = self.editor_mut(id) else { return false };
        let keyboard = e.page.read(cx).focus_handle(cx).is_focused(window);
        // One more read after the keyboard leaves, for the last keys typed.
        let read = keyboard || e.had_keyboard || e.seen.is_none();
        e.had_keyboard = keyboard;
        if read {
            self.refresh_editor(id, cx);
        }
        true
    }

    pub(crate) fn refresh_editor(&mut self, id: EditorId, cx: &mut Context<Self>) {
        let Some(e) = self.editor_mut(id) else { return };
        // A read the page never answered is given up after a few ticks.
        if e.reading > 0 && e.reading < 8 {
            e.reading += 1;
            return;
        }
        e.reading = 1;
        let this = cx.entity().downgrade();
        e.page.read(cx).eval_value(
            script::STATE,
            Box::new(move |state, cx| {
                let _ = this.update(cx, |b, cx| b.editor_state(id, state.unwrap_or(Value::Null), cx));
            }),
        );
    }

    fn editor_state(&mut self, id: EditorId, state: Value, cx: &mut Context<Self>) {
        let Some(e) = self.editor_mut(id) else { return };
        e.reading = 0;
        if state.is_null() {
            e.install(cx);
            // Forgotten, so the page's first stamp after starting over is not taken for an edit:
            // the owner would save whatever the page then holds over its draft.
            e.seen = None;
            return;
        }
        let Ok(mut state) = serde_json::from_value::<Selection>(state) else { return };
        if !state.ready {
            return;
        }
        let changed = e.seen.is_some_and(|seen| seen != state.stamp);
        e.seen = Some(state.stamp);
        let note = std::mem::take(&mut state.note);
        if e.state != state {
            e.state = state;
            cx.notify();
        }
        if changed {
            let on_change = e.on_change.clone();
            on_change(self, cx);
        }
        if !note.is_empty() {
            self.show_toast(note, cx);
        }
    }

    /// The editor page, filling its parent. Its shortcuts (`RichText` in the keymap) work
    /// while it has the keyboard.
    pub(crate) fn render_editor_page(&self, e: &Editor<H>, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (id, bounds) = (e.id, e.page_bounds.clone());
        div()
            .id(("editor-page", e.id.0))
            .debug_selector(|| "editor-page".into())
            .key_context("RichText")
            .relative()
            .size_full()
            .on_action(cx.listener(move |this, a: &Format, window, cx| this.editor_command(id, a.0, None, window, cx)))
            .child(e.page.update(cx, |p, cx| p.render(window, cx)))
            .child(canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {}).absolute().size_full())
            .into_any_element()
    }
}
