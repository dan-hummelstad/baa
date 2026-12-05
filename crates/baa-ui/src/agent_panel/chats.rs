//! The chats: their model, storage, switcher and menu.

use baa_model::{ChatRecord, Store, TabId};
use baa_web::WebHost;
use gpui::{Context, Window};

use crate::{
    browser::{menus::MenuEntry, Browser},
    input::TextField,
    markdown,
};

use super::{
    view::{code_key, tool_label},
    *,
};

/// A chat the switcher can go back to.
#[derive(Default)]
pub(crate) struct Chat {
    /// Its row in `baa.db`; 0 until its first message.
    pub(super) id: i64,
    /// An incognito tab was in its context or Space; never stored.
    pub(crate) private: bool,
    pub(crate) transcript: Vec<Entry>,
    /// `claude`'s id for this chat, so a switch or a restart resumes it.
    pub(super) session: Option<String>,
    /// When the chat last had a message, and the site it began on.
    pub(super) at: u64,
    pub(super) host: String,
}

impl Chat {
    /// It has a message of the user's.
    fn started(&self) -> bool {
        self.transcript.iter().any(|e| matches!(e, Entry::User(_)))
    }
}

/// What `baa.db` keeps of a chat: nothing for an empty or incognito one.
fn chat_record(c: &Chat) -> Option<ChatRecord> {
    if c.private || !c.started() {
        return None;
    }
    Some(ChatRecord {
        id: c.id,
        at: c.at as i64,
        host: c.host.clone(),
        session: c.session.clone(),
        transcript: serde_json::to_string(&c.transcript).expect("entries serialize"),
    })
}

/// Writes the chat, or removes it when it is incognito (it may have turned so after a save).
fn persist_chat(store: &Store, c: &Chat) {
    let saved = match chat_record(c) {
        Some(r) => store.save_chat(&r),
        None => store.remove_chat(c.id),
    };
    if let Err(e) = saved {
        log::error!("saving chat: {e}");
    }
}

fn restore(r: ChatRecord) -> Option<Chat> {
    Some(Chat {
        id: r.id,
        private: false,
        transcript: serde_json::from_str(&r.transcript).ok()?,
        session: r.session,
        at: r.at as u64,
        host: r.host,
    })
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Pick {
    Current,
    Chat(usize),
    New,
}

/// What a right-click in the chat is on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ChatMenu {
    /// A transcript entry, by index.
    Entry(usize),
    /// Code block `n` of answer `entry`.
    Code(usize, usize),
    /// A chat in the switcher: the open one, or `chats[i]`.
    Chat(Option<usize>),
    Chip(TabId),
    /// The transcript around its entries.
    Transcript,
}

/// The chat as Markdown, for Copy Chat: the user's and Claude's words and the tools it used.
fn transcript_markdown(t: &[Entry]) -> String {
    let parts: Vec<String> = t
        .iter()
        .filter_map(|e| match e {
            Entry::User(t) => Some(format!("**You:** {t}")),
            Entry::Assistant(t) => Some(t.text.clone()),
            Entry::ToolUse { name, summary } => Some(format!("_{}_ {summary}", tool_label(name)).trim_end().to_string()),
            Entry::Notice(t) => Some(format!("_{t}_")),
            Entry::Thinking(_) | Entry::Done => None,
        })
        .collect();
    parts.join("\n\n")
}

/// The switcher's name for a chat: its first message, first line.
pub(crate) fn title_of(transcript: &[Entry]) -> String {
    transcript
        .iter()
        .find_map(|e| match e {
            Entry::User(t) => t.lines().next().map(str::to_string),
            _ => None,
        })
        .unwrap_or_else(|| "New chat".into())
}

/// "2h ago · dailyread.news".
pub(super) fn meta(now: u64, then: u64, host: &str) -> String {
    let when = match now.saturating_sub(then) {
        _ if then == 0 => String::new(),
        0..60 => "Just now".into(),
        s @ 60..3600 => format!("{}m ago", s / 60),
        s @ 3600..86_400 => format!("{}h ago", s / 3600),
        _ => crate::library::ago(now as i64, then as i64),
    };
    [when.as_str(), host].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")
}

impl Panel {
    /// The switcher's rows in order: the open chat (if it has a message), up to 8 others, New chat.
    pub(super) fn picks(&self) -> Vec<Pick> {
        let current = self.chat.started();
        current.then_some(Pick::Current).into_iter().chain((0..self.chats.len().min(8)).map(Pick::Chat)).chain([Pick::New]).collect()
    }
}

impl<H: WebHost> Browser<H> {
    pub(super) fn save_chat(&self) {
        if let Some(store) = self.store() {
            persist_chat(store, &self.agent.panel.chat);
        }
    }

    /// Saved chats into the switcher, at launch.
    pub(crate) fn restore_chats(&mut self) {
        let saved = self.store().and_then(|s| s.chats(50).ok()).unwrap_or_default();
        self.agent.panel.chats = saved.into_iter().filter_map(restore).collect();
    }

    pub(super) fn take_pick(&mut self, cx: &mut Context<Self>) {
        let p = &mut self.agent.panel;
        match p.picks().get(p.pick).copied() {
            Some(Pick::Chat(i)) => self.switch_chat(Some(i), cx),
            Some(Pick::New) => self.switch_chat(None, cx),
            Some(Pick::Current) | None => p.switcher = false,
        }
    }

    pub(super) fn toggle_switcher(&mut self, cx: &mut Context<Self>) {
        let p = &mut self.agent.panel;
        p.switcher ^= true;
        p.pick = 0;
        cx.notify();
    }

    /// Deletes the open chat (`None`) or `chats[i]`, from the switcher and `baa.db`, with Undo.
    pub(crate) fn delete_chat(&mut self, i: Option<usize>, cx: &mut Context<Self>) {
        let chat = match i {
            // switch_chat shelves the open chat first in the switcher, if it has a message.
            None if self.agent.panel.picks().contains(&Pick::Current) => {
                self.switch_chat(None, cx);
                self.agent.panel.chats.remove(0)
            }
            None => return,
            Some(i) if i < self.agent.panel.chats.len() => self.agent.panel.chats.remove(i),
            Some(_) => return,
        };
        if let Some(Err(e)) = self.store().map(|s| s.remove_chat(chat.id)) {
            log::error!("removing chat: {e}");
        }
        cx.notify();
        self.show_toast_action("Chat deleted", "Undo", move |this, _, cx| this.undelete_chat(chat, cx), cx);
    }

    /// Undo for `delete_chat`: back as the open chat if that is still empty, else first in the
    /// switcher. Stored again only as `persist_chat` would (never an incognito one).
    fn undelete_chat(&mut self, chat: Chat, cx: &mut Context<Self>) {
        if let Some(store) = self.store() {
            persist_chat(store, &chat);
        }
        let p = &mut self.agent.panel;
        if p.chat.transcript.is_empty() && !p.busy {
            p.chat = chat;
            p.scroll.scroll_to_bottom();
        } else {
            p.chats.insert(0, chat);
        }
        cx.notify();
    }

    /// The entries of a right-click in the chat ([`ChatMenu`]).
    pub(crate) fn chat_menu(&self, m: ChatMenu) -> Vec<MenuEntry<H>> {
        let p = &self.agent.panel;
        let has_chat = p.chat.started();
        let whole = |items: &mut Vec<MenuEntry<H>>| {
            items.push(MenuEntry::item("New Chat", |this, _, cx| this.new_chat(cx)));
            if has_chat {
                items.push(MenuEntry::item("Copy Chat", |this, _, cx| {
                    let text = transcript_markdown(&this.agent.panel.chat.transcript);
                    this.copy_text(("chat-copy-all", 0), text, cx)
                }));
                items.push(MenuEntry::item("Delete Chat", |this, _, cx| this.delete_chat(None, cx)));
            }
        };
        let mut items = Vec::new();
        match m {
            ChatMenu::Entry(i) => {
                let key = ("chat-copy", i as u64);
                let Some(e) = p.chat.transcript.get(i) else { return items };
                let text = match e {
                    Entry::User(t) | Entry::Thinking(t) | Entry::Notice(t) => t.clone(),
                    Entry::Assistant(t) => t.text.clone(),
                    Entry::ToolUse { name, summary } => format!("{} {summary}", tool_label(name)).trim_end().to_string(),
                    Entry::Done => return items,
                };
                if let Entry::Assistant(t) = e {
                    let plain = markdown::plain(&t.blocks);
                    let md = text.clone();
                    items.push(MenuEntry::item("Copy", move |this, _, cx| this.copy_text(key, md.clone(), cx)));
                    items.push(MenuEntry::item("Copy as Plain Text", move |this, _, cx| this.copy_text(key, plain.clone(), cx)));
                } else {
                    let copy = text.clone();
                    items.push(MenuEntry::item("Copy", move |this, _, cx| this.copy_text(key, copy.clone(), cx)));
                }
                if let Entry::User(_) = e {
                    items.push(MenuEntry::item("Edit as New Message", move |this, window, cx| {
                        let p = &mut this.agent.panel;
                        p.field = TextField { text: text.clone(), ..Default::default() };
                        if let Some(f) = p.focus.clone() {
                            window.focus(&f, cx);
                        }
                        cx.notify();
                    }));
                }
                items.push(MenuEntry::Separator);
                whole(&mut items);
            }
            ChatMenu::Code(i, n) => {
                let Some(Entry::Assistant(t)) = p.chat.transcript.get(i) else { return items };
                let Some(code) = markdown::codes(&t.blocks).get(n).map(|c| c.to_string()) else { return items };
                items.push(MenuEntry::item("Copy Code", move |this, _, cx| this.copy_text(("chat-code", code_key(i, n)), code.clone(), cx)));
            }
            ChatMenu::Chat(i) => {
                if let Some(i) = i {
                    items.push(MenuEntry::item("Open Chat", move |this, _, cx| this.switch_chat(Some(i), cx)));
                }
                let chat = i.map_or(Some(&p.chat), |i| p.chats.get(i));
                if let Some(text) = chat.map(|c| transcript_markdown(&c.transcript)) {
                    items.push(MenuEntry::item("Copy Chat", move |this, _, cx| this.copy_text(("chat-copy-all", 0), text.clone(), cx)));
                }
                items.push(MenuEntry::Separator);
                items.push(MenuEntry::item("Delete Chat", move |this, _, cx| this.delete_chat(i, cx)));
            }
            ChatMenu::Chip(id) => {
                if self.active_tab() != Some(id) {
                    items.push(MenuEntry::item("Go to Tab", move |this, window, cx| this.activate_tab(id, window, cx)));
                }
                items.push(MenuEntry::item("Remove from Context", move |this, _, cx| this.remove_chat_context(id, cx)));
            }
            ChatMenu::Transcript => whole(&mut items),
        }
        items
    }

    pub(super) fn close_switcher(&mut self, _: &gpui::MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.agent.panel.switcher) {
            cx.notify();
        }
    }

    /// Shelves the current chat and opens chat `i` of the switcher, or a new one.
    /// ⌘N in the chat.
    pub(crate) fn new_chat(&mut self, cx: &mut Context<Self>) {
        self.switch_chat(None, cx);
    }

    fn switch_chat(&mut self, i: Option<usize>, cx: &mut Context<Self>) {
        self.kill_agent_child();
        let p = &mut self.agent.panel;
        let next = i.filter(|i| *i < p.chats.len()).map(|i| p.chats.remove(i)).unwrap_or_default();
        let cur = std::mem::replace(&mut p.chat, next);
        if cur.started() {
            p.chats.insert(0, cur);
        }
        p.switcher = false;
        p.context.clear();
        p.hide_active = false;
        p.not_logged_in = false;
        p.open_thoughts.clear();
        p.scroll.scroll_to_bottom();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chats_round_trip_and_incognito_ones_never_reach_the_store() {
        let store = Store::open(":memory:").unwrap();
        let chat = |id, private| Chat {
            id,
            private,
            transcript: vec![Entry::User("hi".into()), Entry::Thinking("t".into()), Entry::Assistant("**yo**".into())],
            session: Some("s1".into()),
            at: 5,
            host: "a.example".into(),
        };
        persist_chat(&store, &chat(1, false));
        persist_chat(&store, &chat(2, true));
        persist_chat(&store, &Chat { id: 3, ..Chat::default() });
        let saved = store.chats(10).unwrap();
        assert_eq!(saved.iter().map(|r| r.id).collect::<Vec<_>>(), [1], "incognito and empty chats are not written");
        let back = restore(saved.into_iter().next().unwrap()).unwrap();
        assert_eq!((back.transcript, back.session, back.host), (chat(1, false).transcript, chat(1, false).session, chat(1, false).host));
        persist_chat(&store, &chat(1, true));
        assert!(store.chats(10).unwrap().is_empty(), "a saved chat that turns incognito is removed");
        assert_eq!(serde_json::to_string(&Entry::Assistant("**yo**".into())).unwrap(), r#"{"Assistant":"**yo**"}"#, "an answer is stored as its text");
    }

    #[test]
    fn switcher_rows_read_like_the_mock() {
        let t = vec![Entry::Assistant("x".into()), Entry::User("Lofoten trip plan\nmore".into())];
        assert_eq!(title_of(&t), "Lofoten trip plan");
        assert_eq!(title_of(&[]), "New chat");
        let now = 100 * 86_400;
        assert_eq!(meta(now, now - 2 * 3600, "dailyread.news"), "2h ago · dailyread.news");
        assert_eq!(meta(now, now - 86_400, ""), "Yesterday");
        assert_eq!(meta(now, 0, "a.com"), "a.com");
    }

    #[test]
    fn copy_chat_keeps_the_words_and_tools_but_not_the_reasoning() {
        let t = [
            Entry::User("hi".into()),
            Entry::Thinking("hmm".into()),
            Entry::ToolUse { name: "read_page".into(), summary: "tab=3".into() },
            Entry::Assistant("**yo**".into()),
            Entry::Done,
        ];
        assert_eq!(transcript_markdown(&t), "**You:** hi\n\n_Read page_ tab=3\n\n**yo**");
    }
}
