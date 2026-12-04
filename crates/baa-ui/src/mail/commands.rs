//! The command row of the list's tab and the preview's: the ribbon's Home set in ASCII, pills
//! in Arc, from one table (mocks A2/B2; WP-I). The ribbon's other tabs are stage 3.

use baa_mail::{AccountId, Action, Category, Role, Tab, ThreadId};
use baa_web::WebHost;
use gpui::{div, prelude::*, px, AnyElement, Context, Window};

use crate::{
    actions,
    browser::{menus::MenuEntry, Browser, MenuKind},
    controls::lean,
    icons::icon,
    motion::Key,
    theme::{ascii, fade, r, surface, Theme},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Command {
    Delete,
    Archive,
    Move,
    Reply,
    ReplyAll,
    Forward,
    Flag,
    Read,
}

/// (command, icon, Arc label, ASCII label). Flag and Read name what a click does.
const COMMANDS: [(Command, &str, &str, &str); 8] = [
    (Command::Delete, "trash-2", "Delete", "⌫ Delete"),
    (Command::Archive, "archive", "Archive", "▤ Archive"),
    (Command::Move, "folder", "Move to", "→ Move"),
    (Command::Reply, "arrow-left", "Reply", "↩ Reply"),
    (Command::ReplyAll, "arrow-left", "Reply all", "⇇ All"),
    (Command::Forward, "arrow-right", "Forward", "↪ Forward"),
    (Command::Flag, "flag", "Flag", "⚑ Flag"),
    (Command::Read, "mail-open", "Mark read", "✉ Read"),
];

impl<H: WebHost> Browser<H> {
    pub(crate) fn run_mail_command(&mut self, command: Command, at: gpui::Point<gpui::Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(thread) = self.mail.as_ref().and_then(|m| m.reader.as_ref()).map(|r| r.thread) else { return };
        match command {
            Command::Delete => self.act_on_thread(thread, Action::Delete, window, cx),
            Command::Archive => self.act_on_thread(thread, Action::Archive, window, cx),
            Command::Move => self.open_menu_for(("mail-command", Command::Move as u64), MenuKind::MailMove, at, window, cx),
            Command::Reply => self.reply_to_selected(false, window, cx),
            Command::ReplyAll => self.reply_to_selected(true, window, cx),
            Command::Forward => self.forward_selected(window, cx),
            Command::Flag => self.toggle_flag(thread, window, cx),
            Command::Read => self.toggle_read(thread, window, cx),
        }
    }

    pub(crate) fn mail_move_menu(&self) -> Vec<MenuEntry<H>> {
        let Some(message) = self.mail.as_ref().and_then(|m| m.reader.as_ref()).and_then(|r| r.message().cloned()) else { return Vec::new() };
        let Some(thread) = self.mail.as_ref().and_then(|m| m.reader.as_ref()).map(|r| r.thread) else { return Vec::new() };
        self.move_entries(thread, message.account)
    }

    /// Move: the account's other folders, but not the one the list shows; then the categories.
    pub(crate) fn move_entries(&self, thread: ThreadId, account: AccountId) -> Vec<MenuEntry<H>> {
        let Some((mail, space)) = self.mail_space() else { return Vec::new() };
        let shown = self.mail.as_ref().and_then(|m| m.state.folder);
        let mut entries: Vec<MenuEntry<H>> = mail
            .folders(space)
            .into_iter()
            .filter(|f| f.account == account && f.role != Role::Drafts && Some(f.id) != shown)
            .map(|f| {
                let id = f.id;
                MenuEntry::Item {
                    label: f.name,
                    checked: false,
                    enabled: true,
                    run: Box::new(move |this: &mut Browser<H>, window: &mut Window, cx: &mut Context<Browser<H>>| this.act_on_thread(thread, Action::Move(id), window, cx)),
                }
            })
            .collect();
        if self.settings.mail.categories {
            entries.push(MenuEntry::Separator);
            for (category, label) in [(Category::Primary, "Primary"), (Category::Social, "Social"), (Category::Promotions, "Promotions")] {
                let run = Box::new(move |this: &mut Browser<H>, _: &mut Window, cx: &mut Context<Browser<H>>| this.move_to_category(thread, category, cx));
                entries.push(MenuEntry::Item { label: label.into(), checked: false, enabled: true, run });
            }
        }
        entries
    }

    /// The commands for the conversation `tab` shows, `None` with none shown (a draft has its
    /// own toolbar). The list's tab
    /// beside no reading pane leaves the message's own commands to the preview, which also
    /// has the way back to the list. A narrow row wraps.
    pub(crate) fn render_commands(&self, tab: Tab, _theme: &Theme, _window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ui = self.mail.as_ref().filter(|_| !matches!(tab, Tab::Draft(_)))?;
        let message = ui.reader.as_ref().and_then(|r| r.message())?;
        let preview = tab == Tab::Preview;
        let list_only = !preview && !ui.wide();
        let (flagged, unread) = (message.flagged, message.unread);
        let can_archive = self.archive_of(message.account).is_some();
        let items = COMMANDS.iter().filter(|(command, ..)| !list_only || !matches!(command, Command::Reply | Command::ReplyAll | Command::Forward)).map(|&(command, glyph, label, ascii_label)| {
            let label = match command {
                Command::Flag if flagged => if ascii() { "⚑ Unflag" } else { "Unflag" },
                Command::Read if !unread => if ascii() { "✉ Unread" } else { "Mark unread" },
                _ if ascii() => ascii_label,
                _ => label,
            };
            let enabled = command != Command::Archive || can_archive;
            let el = self
                .command_button(("mail-command", command as u64), Some(glyph), enabled, cx)
                .on_click(cx.listener(move |this, e: &gpui::ClickEvent, window, cx| this.run_mail_command(command, e.position(), window, cx)))
                .child(label);
            let action: Option<Box<dyn gpui::Action>> = match command {
                Command::Delete => Some(Box::new(actions::DeleteMessage)),
                Command::Archive => Some(Box::new(actions::ArchiveMessage)),
                Command::Move => None,
                Command::Reply => Some(Box::new(actions::Reply)),
                Command::ReplyAll => Some(Box::new(actions::ReplyAll)),
                Command::Forward => Some(Box::new(actions::ForwardMessage)),
                Command::Flag => Some(Box::new(actions::ToggleFlag)),
                Command::Read => Some(Box::new(actions::ToggleRead)),
            };
            let tip = if enabled { label } else { "This account has no Archive folder" };
            self.tip(el, tip, action.filter(|_| enabled))
        }).collect::<Vec<_>>();
        let back = preview.then(|| {
            let title = self.list_title().0;
            self.command_button(("mail-back", 0), None, true, cx)
                .debug_selector(|| "mail-back".into())
                .mr(px(6.))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.back_to_list(window, cx);
                }))
                .child(format!("← {title}"))
        });
        let row = div().flex().flex_wrap().items_center().gap(px(2.)).px(px(10.)).py(px(6.)).min_h(px(38.)).border_b_1().border_color(surface::line());
        let row = row.children(back).when(ascii(), |row| row.child(div().px(px(6.)).mr(px(6.)).text_size(px(11.)).text_color(surface::muted()).child("HOME")));
        Some(row.debug_selector(|| "mail-commands".into()).children(items).into_any_element())
    }

    fn command_button(&self, key: Key, glyph: Option<&'static str>, enabled: bool, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let (h, p) = self.touch(key, enabled);
        let el = div()
            .id(key)
            .occlude()
            .h(px(26.))
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(5.))
            .text_size(px(12.))
            .bg(lean(fade(surface::key().into(), h), surface::muted().into(), 0., p))
            .when(!ascii(), |d| d.rounded(r(7.)).children(glyph.map(|g| icon(g, 13., surface::ink().into()))));
        self.wire(el, key, enabled, cx)
    }
}
