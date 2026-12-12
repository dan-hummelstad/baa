//! The Fold's Mail section: every account with its folders. The mail itself stays in the
//! mail view; picking a folder here opens it there.

use baa_mail::{AccountId, Filter, Folder, FolderId, Role, SyncState, View};
use baa_model::SpaceId;
use baa_web::WebHost;
use gpui::{div, prelude::*, px, AnyElement, Context, Hsla, SharedString, Transformation, Window};

use super::{list::account_colour, Field};
use crate::{
    browser::{drop_in, menus::MenuEntry, Browser, MenuKind},
    controls::{on_accent, Look},
    icons::icon,
    library::{fold_rule, fold_search, ink_soft, plural},
    motion::{Feel, Key},
    theme::{ascii, fade, mix, r, Theme},
};

/// The unread count of the inboxes in scope: what the nav, the chips, the door and the status
/// line show.
pub(crate) fn inbox_unread(folders: &[Folder], account: Option<AccountId>) -> u32 {
    folders.iter().filter(|f| f.role == Role::Inbox && account.is_none_or(|a| f.account == a)).map(|f| f.unread).sum()
}

fn rank(role: Role) -> usize {
    [Role::Inbox, Role::Drafts, Role::Sent, Role::Archive, Role::Junk, Role::Trash, Role::Other].iter().position(|r| *r == role).unwrap_or(usize::MAX)
}

/// What a folder is called here. A server's own name for a folder it gives a role ("INBOX",
/// "[Gmail]/Sent Mail") is its, not the user's; a folder the user made keeps its name.
pub(crate) fn folder_label(folder: &Folder) -> String {
    match folder.role {
        Role::Inbox => "Inbox",
        Role::Drafts => "Drafts",
        Role::Sent => "Sent",
        Role::Archive => "Archive",
        Role::Junk => "Junk",
        Role::Trash => "Trash",
        Role::Other => return folder.name.clone(),
    }
    .into()
}

fn fold_key(account: AccountId) -> Key {
    ("nav-fold", account.0)
}

const NAV_ROW: f32 = 30.;
const NAV_GAP: f32 = 2.;

fn role_icon(role: Role) -> &'static str {
    match role {
        Role::Inbox => "inbox",
        Role::Drafts => "file-pen",
        Role::Sent => "send",
        Role::Archive => "archive",
        Role::Junk => "ban",
        Role::Trash => "trash-2",
        Role::Other => "folder",
    }
}

struct NavRow {
    key: Key,
    icon: &'static str,
    label: SharedString,
    count: usize,
    selected: bool,
    indent: bool,
    unread: bool,
    menu: Option<MenuKind>,
}

impl<H: WebHost> Browser<H> {
    pub(crate) fn mail_account_menu(&self, account: AccountId) -> Vec<MenuEntry<H>> {
        let (Some(ui), Some((mail, space))) = (&self.mail, self.mail_space()) else { return Vec::new() };
        let folders = mail.folders(space);
        let inboxes: Vec<FolderId> = folders.iter().filter(|f| f.account == account && f.role == Role::Inbox).map(|f| f.id).collect();
        let unread = inbox_unread(&folders, Some(account)) > 0;
        let view = View { space, folder: None, account: Some(account), filter: Filter::All, search: String::new() };
        let folded = ui.folded.contains(&account);
        vec![
            MenuEntry::item("Check for New Mail", move |this, _, _| this.check_folders(&inboxes)),
            MenuEntry::item("Mark All as Read", move |this, _, _| this.read_all(&view)).enabled(unread),
            MenuEntry::Separator,
            MenuEntry::item(if folded { "Expand" } else { "Collapse" }, move |this, _, cx| this.toggle_fold(account, cx)),
            MenuEntry::Separator,
            MenuEntry::item("Account Settings…", |this, _, cx| this.open_mail_settings(cx)),
        ]
    }

    pub(crate) fn mail_folder_menu(&self, folder: FolderId) -> Vec<MenuEntry<H>> {
        let Some((mail, space)) = self.mail_space() else { return Vec::new() };
        let unread = mail.folders(space).iter().any(|f| f.id == folder && f.unread > 0);
        let view = View { space, folder: Some(folder), account: None, filter: Filter::All, search: String::new() };
        vec![
            MenuEntry::item("Open", move |this, _, cx| this.open_nav_folder(folder, cx)),
            MenuEntry::item("Mark All as Read", move |this, _, _| this.read_all(&view)).enabled(unread),
            MenuEntry::item("Check for New Mail", move |this, _, _| this.check_folders(&[folder])),
        ]
    }

    fn check_folders(&self, folders: &[FolderId]) {
        if let Some(ui) = &self.mail {
            folders.iter().for_each(|f| ui.mail.check_folder(*f));
        }
    }

    fn read_all(&self, view: &View) {
        if let Some(ui) = &self.mail {
            ui.mail.read_all(view);
        }
    }

    fn toggle_fold(&mut self, account: AccountId, cx: &mut Context<Self>) {
        let at = self.fold_open(account);
        let Some(ui) = &mut self.mail else { return };
        let open = ui.folded.remove(&account);
        if !open {
            ui.folded.insert(account);
        }
        self.motion.from(fold_key(account), Feel::Glide, at, open as u8 as f32);
        cx.notify();
    }

    /// How far `account`'s folders are open, 0 to 1: its fold in motion, or where it rests.
    fn fold_open(&self, account: AccountId) -> f32 {
        match self.motion.target(fold_key(account), Feel::Glide) {
            Some(_) => self.motion.get(fold_key(account), Feel::Glide).clamp(0., 1.),
            None => self.mail.as_ref().is_some_and(|ui| !ui.folded.contains(&account)) as u8 as f32,
        }
    }

    fn open_nav_folder(&mut self, folder: FolderId, cx: &mut Context<Self>) {
        self.check_folders(&[folder]);
        self.open_folder(Some(folder), cx)
    }

    fn account_status(&self, id: AccountId, theme: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let state = *self.mail.as_ref()?.status.get(&id)?;
        let soft = ink_soft(theme);
        let glyph = |name: &'static str, tone: Hsla, text: &'static str, tip: &'static str| {
            let el = div().id(("nav-status", id.0)).flex_none().text_size(px(10.5)).text_color(tone);
            let el = if ascii() { el.child(text) } else { el.child(icon(name, 12., tone)) };
            self.tip(el, tip, None).into_any_element()
        };
        match state {
            SyncState::Synced => None,
            SyncState::Syncing if ascii() => Some(glyph("", soft, "…", "Checking for mail…")),
            SyncState::Syncing => Some(
                self.tip(
                    div().id(("nav-status", id.0)).flex_none().child(crate::controls::spinner(12., soft)),
                    "Checking for mail…",
                    None,
                )
                .into_any_element(),
            ),
            SyncState::Offline => Some(glyph("cloud-off", soft, "offline", "Offline")),
            SyncState::SignInAgain => {
                let warn = crate::theme::surface::warn().into();
                let sign_in = self
                    .pressable(("nav-sign-in", id.0), Look::Text, true, theme, cx)
                    .child(if ascii() { "! sign in" } else { "Sign In…" })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.open_mail_sign_in(id, cx);
                    }));
                let mark = (!ascii()).then(|| glyph("triangle-alert", warn, "", "Sign in again"));
                Some(div().flex_none().flex().items_center().gap(px(4.)).children(mark).child(sign_in).into_any_element())
            }
        }
    }

    pub(crate) fn render_nav(&self, theme: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let root = div().size_full().debug_selector(|| "mail-nav".into());
        let (Some(ui), Some((mail, space))) = (&self.mail, self.mail_space()) else { return root.into_any_element() };
        let accounts = mail.accounts(space);
        let folders = mail.folders(space);
        let scope = ui.state.account;
        let counted = |filter| mail.count(&View { space, folder: None, account: scope, filter, search: String::new() });
        let (ink, muted) = (theme.ink, theme.ink_muted);
        let unread = inbox_unread(&folders, None);

        let search = fold_search(theme)
            .child(self.render_mail_field(Field::Search, "Search all mail", ink, ink_soft(theme), window, cx))
            .child(div().text_size(px(10.)).text_color(theme.ink_faint).child("⌘F"));

        let new_message = self
            .pressable(("nav-new", 0), Look::Filled, true, theme, cx)
            .h(px(32.))
            .px(px(11.))
            .font_weight(gpui::FontWeight::BOLD)
            .on_click(cx.listener(|this, _, window, cx| this.new_message(window, cx)))
            .when(!ascii(), |d| d.child(icon("pencil-line", 13., on_accent())))
            .child(if ascii() { "+ NEW" } else { "New" });
        let new_message = self.tip(new_message, "New Message", Some(Box::new(crate::actions::NewMessage)));

        let mut list = div().id("mail-nav-body").flex_1().min_h_0().overflow_y_scroll().px(px(9.)).py(px(8.)).flex().flex_col().gap(px(NAV_GAP));
        if accounts.is_empty() {
            list = list.child(
                div()
                    .debug_selector(|| "mail-add-account".into())
                    .flex_none()
                    .p(px(10.))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .rounded(r(12.))
                    .text_size(px(12.5))
                    .text_color(ink)
                    .when(ascii(), |d| d.border_1().border_color(crate::theme::ascii::rule()))
                    .when(!ascii(), |d| d.bg(theme.glass_strong))
                    .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child("Add an account"))
                    .child(div().text_size(px(11.)).text_color(muted).child("Read and send mail here, next to your tabs. Accounts are kept in this Space, or in all of them."))
                    .child(
                        self.pressable(("mail-add-account-button", 0), Look::Filled, true, theme, cx)
                            .on_click(cx.listener(|this, _, _, cx| this.open_mail_settings(cx)))
                            .child("Add an account"),
                    ),
            );
        } else {
            let all = NavRow {
                key: ("nav-inbox", 0),
                icon: "inbox",
                label: "All inboxes".into(),
                count: unread as usize,
                selected: ui.in_folder(None) && scope.is_none(),
                indent: false,
                unread: true,
                menu: None,
            };
            list = list.child(self.nav_row(theme, all, cx, |this, _, cx| this.open_folder(None, cx)));
            for (n, (filter, name, glyph)) in [(Filter::Unread, "Unread", "circle-dot"), (Filter::Flagged, "Flagged", "flag")].into_iter().enumerate() {
                let row = NavRow {
                    key: ("nav-filter", n as u64),
                    icon: glyph,
                    label: name.into(),
                    count: counted(filter),
                    selected: ui.filter == filter && ui.state.folder.is_none(),
                    indent: false,
                    unread: false,
                    menu: None,
                };
                list = list.child(self.nav_row(theme, row, cx, move |this, _, cx| this.open_list(None, filter, cx)));
            }
            list = list.child(div().flex_none().px(px(6.)).py(px(4.)).child(fold_rule(theme)));

            for (i, account) in accounts.iter().enumerate() {
                let id = account.id;
                let folded = ui.folded.contains(&id);
                let key = ("nav-account", id.0);
                let (h, p) = self.touch(key, true);
                let open = self.fold_open(id);
                let own_unread = inbox_unread(&folders, Some(id));
                // A label over its folders: the mail is theirs, the address only says whose.
                let header = div()
                    .id(key)
                    .debug_selector(move || format!("nav-account-{}", id.0))
                    .flex_none()
                    .h(px(NAV_ROW))
                    .mt(px(6.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .rounded(r(8.))
                    .bg(fade(theme.hover, (h * 0.5 + p * 0.25).min(1.)))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_fold(id, cx)))
                    .child(icon("chevron-down", 12., ink_soft(theme)).with_transformation(Transformation::rotate(gpui::radians(-(1. - open) * std::f32::consts::FRAC_PI_2))))
                    .child(div().flex_none().size(px(7.)).rounded_full().bg(account_colour(i)))
                    .child(div().min_w_0().truncate().text_size(px(11.5)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(mix(muted, ink, 0.45)).child(account.address.clone()))
                    .children(self.account_status(id, theme, cx))
                    .child(div().flex_1())
                    .when(folded && own_unread > 0, |d| {
                        d.child(count_label(format!("nav-count-{}-{}-{own_unread}", key.0, key.1), own_unread as usize, theme.accent, true))
                    });
                let header = self.tip(self.with_menu(self.wire(header, key, true, cx), key, MenuKind::MailAccount(id), cx), account.address.clone(), None);
                list = list.child(header);
                if open <= 0.01 {
                    continue;
                }
                let mut own: Vec<&Folder> = folders.iter().filter(|f| f.account == id).collect();
                own.sort_by_key(|f| rank(f.role));
                let mut rows = Vec::new();
                for f in own {
                    let folder = f.id;
                    let inbox = f.role == Role::Inbox;
                    let row = NavRow {
                        key: ("nav-folder", folder.0),
                        icon: role_icon(f.role),
                        label: folder_label(f).into(),
                        count: f.unread as usize,
                        // A scope chip in the mail view on this account's mail is its inbox.
                        selected: ui.in_folder(Some(folder)) || (inbox && ui.in_folder(None) && scope == Some(id)),
                        indent: true,
                        unread: inbox,
                        menu: Some(MenuKind::MailFolder(folder)),
                    };
                    rows.push(self.nav_row(theme, row, cx, move |this, _, cx| this.open_nav_folder(folder, cx)));
                }
                let full = rows.len() as f32 * (NAV_ROW + NAV_GAP) - NAV_GAP;
                let group = div().flex_none().flex().flex_col().gap(px(NAV_GAP)).children(rows);
                // Folding, the rows are let out or taken in under the header.
                list = list.child(if open < 1. { div().flex_none().h(px(full.max(0.) * open)).overflow_hidden().opacity(open).child(group) } else { group });
            }
        }

        let summary = format!("{unread} unread · {}", plural(accounts.len(), "account"));
        let picker = (!accounts.is_empty()).then(|| {
            self.pressable(("mail-account-select", 0), Look::Text, true, theme, cx)
                .debug_selector(|| "mail-account-select".into())
                .child("Accounts…")
                .on_click(cx.listener(|this, e: &gpui::ClickEvent, window, cx| this.open_menu_for(("mail-account-select", 0), MenuKind::MailScope, e.position(), window, cx)))
                .into_any_element()
        });
        root.flex()
            .flex_col()
            .child(div().flex_none().px(px(13.)).py(px(10.)).flex().gap(px(8.)).child(search).child(new_message))
            .child(fold_rule(theme))
            .child(list)
            .child(Self::fold_footer(summary, picker, theme))
            .into_any_element()
    }

    /// A folder of the nav, or All inboxes (`None`): a folder names its account, so a scope
    /// chip set in the mail view goes.
    fn open_folder(&mut self, folder: Option<FolderId>, cx: &mut Context<Self>) {
        if let Some(ui) = &mut self.mail {
            ui.state.account = None;
        }
        self.open_list(folder, Filter::All, cx)
    }

    pub(crate) fn mail_scope_menu(&self) -> Vec<MenuEntry<H>> {
        let Some((mail, space)) = self.mail_space() else { return Vec::new() };
        let scope = self.mail.as_ref().and_then(|m| m.scope(&mail.folders(space)));
        let pick = |label: String, account: Option<AccountId>| MenuEntry::check(label, scope == account, move |this, _, cx| this.set_scope(account, cx));
        let mut items = vec![pick("All inboxes".into(), None)];
        items.extend(mail.accounts(space).into_iter().map(|a| pick(a.address, Some(a.id))));
        let others: Vec<(SpaceId, String)> = mail.other_spaces(space).into_iter().filter_map(|(id, _)| Some((id, self.session.space(id)?.name.clone()))).collect();
        if !others.is_empty() {
            items.push(MenuEntry::Separator);
        }
        items.extend(others.into_iter().map(|(id, name)| MenuEntry::item(format!("Go to {name}"), move |this, window, cx| this.show_mail_of(id, window, cx))));
        items
    }

    fn nav_row(&self, theme: &Theme, row: NavRow, cx: &mut Context<Self>, go: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static) -> AnyElement {
        let h = self.lit(row.key);
        let sel = self.follow(row.key, row.selected, cx);
        let tone: Hsla = if row.selected { theme.accent } else if ascii() { theme.ink_muted } else { theme.ink };
        let (name, n) = row.key;
        let el = div()
            .id(row.key)
            .debug_selector(move || format!("{name}-{n}"))
            .flex_none()
            .h(px(if ascii() { 22. } else { NAV_ROW }))
            .pl(px(if row.indent { 24. } else { 10. }))
            .pr(px(10.))
            .flex()
            .items_center()
            .gap(px(9.))
            .rounded(r(8.))
            .text_size(px(12.5))
            .text_color(tone)
            .when(row.selected, |d| d.font_weight(gpui::FontWeight::SEMIBOLD))
            .on_click(cx.listener(move |this, _, window, cx| go(this, window, cx)));
        let el = if ascii() {
            el.child(if row.selected { "▸" } else { " " }).when(row.selected, |d| d.bg(fade(theme.accent, 0.15)))
        } else {
            el.bg(mix(fade(theme.hover, h), fade(theme.accent, 0.12), sel))
                .child(icon(row.icon, 15., if row.selected { theme.accent } else { theme.ink_muted }))
        };
        let count_tone = if row.unread { theme.accent } else { ink_soft(theme) };
        let el = el.child(div().flex_1().min_w_0().truncate().child(row.label)).when(row.count > 0, |d| {
            d.child(count_label(format!("nav-count-{name}-{n}-{}", row.count), row.count, count_tone, row.unread))
        });
        let el = self.wire(el, row.key, true, cx);
        match row.menu {
            Some(kind) => self.with_menu(el, row.key, kind, cx),
            None => el,
        }
        .into_any_element()
    }
}

fn count_label(id: String, count: usize, tone: Hsla, bold: bool) -> AnyElement {
    let el = div().flex_none().text_size(px(11.)).text_color(tone).when(bold, |d| d.font_weight(gpui::FontWeight::BOLD)).child(count.to_string());
    if ascii() {
        el.into_any_element()
    } else {
        drop_in(el, gpui::ElementId::Name(id.into())).into_any_element()
    }
}
