//! The Claude chat panel (⌘J): runs the user's `claude` CLI against baa's own tools (PLAN-m4-features D1).
//! The child is an ordinary MCP client of `baa mcp`; it gets no credentials from here and
//! inherits the environment as it is.

mod chats;
mod child;
mod view;

pub(crate) use chats::{title_of, Chat, ChatMenu};

use std::process::{Child, ChildStdin};

use baa_model::TabId;
use baa_web::WebHost;
use gpui::{App, Context, FocusHandle, ScrollHandle, Window};

use crate::{
    browser::Browser,
    input::{Key, TextField},
    library::Section,
    markdown,
};

#[derive(Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Entry {
    User(String),
    Assistant(markdown::Doc),
    Thinking(String),
    ToolUse { name: String, summary: String },
    Notice(String),
    /// The turn ended; not drawn.
    Done,
}

#[derive(Default)]
pub(crate) struct Panel {
    /// The field's; `view` holds it, and has the keyboard after Esc gives it back.
    focus: Option<FocusHandle>,
    view: Option<FocusHandle>,
    pub(crate) field: TextField,
    /// The open chat.
    pub(crate) chat: Chat,
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    /// A message is out and its turn has not ended.
    pub(crate) busy: bool,
    /// What the thinking row says for this turn.
    quip: &'static str,
    not_found: bool,
    not_logged_in: bool,
    /// Bumped by every kill, so a reader task of an older child stops.
    generation: u64,
    pub(crate) scroll: ScrollHandle,
    /// The other chats, newest first: saved ones from earlier launches and this run's.
    pub(crate) chats: Vec<Chat>,
    pub(crate) switcher: bool,
    /// The switcher row ↑↓ and ↩ act on.
    pub(crate) pick: usize,
    field_scroll: ScrollHandle,
    /// Tabs added with "Add context"; the active tab counts unless `hide_active`.
    context: Vec<TabId>,
    hide_active: bool,
    /// Thinking entries drawn whole rather than clamped.
    pub(crate) open_thoughts: std::collections::HashSet<usize>,
}

impl Panel {
    /// The panel or its field has the keyboard.
    pub(crate) fn focused(&self, window: &Window, cx: &App) -> bool {
        self.view.as_ref().is_some_and(|f| f.contains_focused(window, cx))
    }

    pub(crate) fn field_focused(&self, window: &Window) -> bool {
        self.focus.as_ref().is_some_and(|f| f.is_focused(window))
    }
}

impl<H: WebHost> Browser<H> {
    pub(crate) fn toggle_agent_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.library.as_ref().is_some_and(|l| l.section == Section::Chat) {
            return self.close_library(window, cx);
        }
        self.open_chat(window, cx);
    }

    /// The Library's Chat section, with the sidebar brought out if it was collapsed.
    pub(crate) fn open_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_library(Section::Chat, window, cx);
        let ready = self.chat_field_shown();
        let p = &mut self.agent.panel;
        let view = p.view.get_or_insert_with(|| cx.focus_handle()).clone();
        let field = p.focus.get_or_insert_with(|| cx.focus_handle()).clone();
        window.focus(if ready { &field } else { &view }, cx);
    }

    /// Claude is on and found, so the panel has its field.
    fn chat_field_shown(&self) -> bool {
        self.settings.claude.enabled && !self.agent.panel.not_found
    }

    fn on_panel_key(&mut self, event: &gpui::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let p = &mut self.agent.panel;
        let before = p.field.text.len();
        let key = p.field.handle(&event.keystroke, cx);
        match key {
            Key::Submit | Key::Cancel if event.is_held => {}
            Key::Submit if p.switcher => self.take_pick(cx),
            Key::Submit => self.send_agent_message(cx),
            Key::Cancel => self.panel_escape(window, cx),
            Key::Up | Key::Down if p.switcher => {
                let last = p.picks().len() - 1;
                p.pick = if key == Key::Up { p.pick.saturating_sub(1) } else { (p.pick + 1).min(last) };
            }
            // As in a shell: the last prompt comes back to be edited.
            Key::Up if p.field.text.is_empty() && !p.busy => {
                if let Some(t) = p.chat.transcript.iter().rev().find_map(|e| if let Entry::User(t) = e { Some(t.clone()) } else { None }) {
                    p.field = TextField { text: t, ..Default::default() };
                    p.field_scroll.scroll_to_bottom();
                }
            }
            // ponytail: the grown field follows typing at its end only; an edit higher up in a
            // long draft can sit out of view until scrolled to.
            Key::Edited if p.field.text.len() > before => p.field_scroll.scroll_to_bottom(),
            _ => {}
        }
        key.stop_unless_typed(cx);
        cx.notify();
    }

    /// Keys while the panel has the keyboard but its field does not (after Esc).
    fn on_view_key(&mut self, event: &gpui::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let p = &self.agent.panel;
        if p.field_focused(window) || event.is_held || event.keystroke.modifiers.modified() {
            return;
        }
        match event.keystroke.key.as_str() {
            "escape" => self.panel_escape(window, cx),
            "enter" => {
                if let Some(f) = p.focus.clone() {
                    window.focus(&f, cx);
                }
            }
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// Esc undoes one thing at a time: the switcher, then a running answer, then the field's
    /// hold on the keyboard (its text stays), then the Fold.
    fn panel_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let p = &mut self.agent.panel;
        if p.switcher {
            p.switcher = false;
        } else if p.busy {
            self.stop_agent(cx);
        } else if p.field_focused(window) {
            if let Some(v) = p.view.clone() {
                window.focus(&v, cx);
            }
        } else {
            self.close_library(window, cx);
        }
    }

    /// The tabs this chat points Claude at: the active tab unless dismissed, then any added.
    pub(crate) fn chat_context(&self) -> Vec<TabId> {
        let p = &self.agent.panel;
        let mut out: Vec<TabId> = self.active_tab().filter(|_| !p.hide_active).into_iter().collect();
        for id in &p.context {
            if !out.contains(id) && self.session.tab(*id).is_some() {
                out.push(*id);
            }
        }
        out
    }

    pub(crate) fn add_chat_context(&mut self, id: TabId, cx: &mut Context<Self>) {
        let active = self.active_tab();
        let p = &mut self.agent.panel;
        if Some(id) == active {
            p.hide_active = false;
        } else if !p.context.contains(&id) {
            p.context.push(id);
        }
        cx.notify();
    }

    fn remove_chat_context(&mut self, id: TabId, cx: &mut Context<Self>) {
        let active = self.active_tab();
        let p = &mut self.agent.panel;
        p.context.retain(|t| *t != id);
        if Some(id) == active {
            p.hide_active = true;
        }
        cx.notify();
    }
}
