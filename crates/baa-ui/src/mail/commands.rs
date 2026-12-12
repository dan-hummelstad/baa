//! The command row of the list's tab and the preview's: the ribbon's Home set in ASCII, pills
//! in Arc, from one table (mocks A2/B2; WP-I). The ribbon's other tabs are stage 3.

use baa_mail::{AccountId, Action, Category, Role, Tab, ThreadId};
use baa_web::WebHost;
use gpui::{div, prelude::*, px, AnyElement, Context, Hsla, Window};

use crate::{
    actions,
    browser::{menus::MenuEntry, Browser, MenuKind},
    controls::Look,
    icons::icon,
    theme::{ascii, mix, r, surface, Theme},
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

/// (command, icon, label, ASCII label), in the row's order: answering, filing, marking. Flag
/// and Read name what a click does.
const COMMANDS: [(Command, &str, &str, &str); 8] = [
    (Command::Reply, "reply", "Reply", "↩ Reply"),
    (Command::ReplyAll, "reply-all", "Reply All", "⇇ All"),
    (Command::Forward, "forward", "Forward", "↪ Forward"),
    (Command::Archive, "archive", "Archive", "▤ Archive"),
    (Command::Delete, "trash-2", "Delete", "⌫ Delete"),
    (Command::Move, "folder", "Move to…", "→ Move"),
    (Command::Flag, "flag", "Flag", "⚑ Flag"),
    (Command::Read, "mail-open", "Mark as Read", "✉ Read"),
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

    pub(crate) fn move_entries(&self, thread: ThreadId, account: AccountId) -> Vec<MenuEntry<H>> {
        let Some((mail, space)) = self.mail_space() else { return Vec::new() };
        let shown = self.mail.as_ref().and_then(|m| m.state.folder);
        let mut entries: Vec<MenuEntry<H>> = mail
            .folders(space)
            .into_iter()
            .filter(|f| f.account == account && f.role != Role::Drafts && Some(f.id) != shown)
            .map(|f| {
                let id = f.id;
                MenuEntry::item(super::nav::folder_label(&f), move |this, window, cx| this.act_on_thread(thread, Action::Move(id), window, cx))
            })
            .collect();
        if self.settings.mail.categories {
            entries.push(MenuEntry::Separator);
            for (category, label) in [(Category::Primary, "Primary"), (Category::Social, "Social"), (Category::Promotions, "Promotions")] {
                entries.push(MenuEntry::item(label, move |this, _, cx| this.move_to_category(thread, category, cx)));
            }
        }
        entries
    }

    /// The commands for the conversation `tab` shows, `None` with none shown (a draft has its
    /// own toolbar). The list's tab
    /// beside no reading pane leaves the message's own commands to the preview, which also
    /// has the way back to the list. A narrow row wraps.
    pub(crate) fn render_commands(&self, tab: Tab, paper: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ui = self.mail.as_ref().filter(|_| !matches!(tab, Tab::Draft(_)))?;
        let message = ui.reader.as_ref().and_then(|r| r.message())?;
        let preview = tab == Tab::Preview;
        let list_only = !preview && !ui.wide();
        let (flagged, unread) = (message.flagged, message.unread);
        let can_archive = self.archive_of(message.account).is_some();
        let answers = |command: Command| matches!(command, Command::Reply | Command::ReplyAll | Command::Forward);
        let mut items: Vec<AnyElement> = Vec::new();
        let mut last = None;
        for &(command, glyph, label, ascii_label) in COMMANDS.iter().filter(|(command, ..)| !list_only || !answers(*command)) {
            // A hairline where one kind of command ends and the next begins.
            let group = (answers(command), matches!(command, Command::Flag | Command::Read));
            if last.is_some_and(|l| l != group) && !ascii() {
                items.push(div().flex_none().w(px(1.)).h(px(16.)).mx(px(6.)).bg(surface::line()).into_any_element());
            }
            last = Some(group);
            let (glyph, label) = match command {
                Command::Flag if flagged => (glyph, if ascii() { "⚑ Unflag" } else { "Unflag" }),
                Command::Read if !unread => ("mail", if ascii() { "✉ Unread" } else { "Mark as Unread" }),
                _ if ascii() => (glyph, ascii_label),
                _ => (glyph, label),
            };
            let enabled = command != Command::Archive || can_archive;
            let key = ("mail-command", command as u64);
            let tone: Hsla = if command == Command::Flag && flagged { surface::warn().into() } else { mix(surface::icon().into(), surface::ink().into(), self.lit(key)) };
            let el = self
                .pressable(key, Look::Bare(None), enabled, paper, cx)
                .occlude()
                .on_click(cx.listener(move |this, e: &gpui::ClickEvent, window, cx| this.run_mail_command(command, e.position(), window, cx)));
            // The icons say it in the Arc look, with the name a pointer's rest away.
            let el = if ascii() { el.child(label) } else { el.w(px(32.)).h(px(30.)).px(px(0.)).justify_center().rounded(r(8.)).child(icon(glyph, 16., tone)) };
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
            items.push(self.tip(el, tip, action.filter(|_| enabled)).into_any_element());
        }
        let back = preview.then(|| {
            let title = self.list_title().0;
            self.pressable(("mail-back", 0), Look::Bare(Some("chevron-left")), true, paper, cx)
                .occlude()
                .debug_selector(|| "mail-back".into())
                .mr(px(8.))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.back_to_list(window, cx);
                }))
                .child(if ascii() { format!("← {title}") } else { title })
        });
        let row = div().flex().flex_wrap().items_center().gap(px(2.)).px(px(12.)).py(px(6.)).min_h(px(44.)).border_b_1().border_color(surface::line());
        let row = row.children(back).when(ascii(), |row| row.child(div().px(px(6.)).mr(px(6.)).text_size(px(11.)).text_color(surface::muted()).child("HOME")));
        Some(row.debug_selector(|| "mail-commands".into()).children(items).into_any_element())
    }

}
