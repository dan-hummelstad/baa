//! Native context menus for the sidebar, tabs, downloads and extensions.

use super::*;

pub(crate) enum MenuEntry<H: WebHost> {
    Item { label: String, checked: bool, enabled: bool, run: MenuAction<H> },
    Separator,
    Submenu(String, Vec<MenuEntry<H>>),
}

impl<H: WebHost> MenuEntry<H> {
    pub(crate) fn item(label: impl Into<String>, run: impl Fn(&mut Browser<H>, &mut Window, &mut Context<Browser<H>>) + 'static) -> Self {
        Self::check(label, false, run)
    }

    pub(crate) fn check(label: impl Into<String>, checked: bool, run: impl Fn(&mut Browser<H>, &mut Window, &mut Context<Browser<H>>) + 'static) -> Self {
        MenuEntry::Item { label: label.into(), checked, enabled: true, run: Box::new(run) }
    }

    pub(crate) fn copy(label: impl Into<String>, text: String) -> Self {
        Self::item(label, move |_, _, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.clone())))
    }

    pub(crate) fn enabled(mut self, on: bool) -> Self {
        if let MenuEntry::Item { enabled, .. } = &mut self {
            *enabled = on;
        }
        self
    }

    /// Greyed-out text.
    fn note(label: impl Into<String>) -> Self {
        Self::item(label, |_, _, _| {}).enabled(false)
    }
}

/// The native menu's rows; each action's id is its index in `actions`.
fn flatten<H: WebHost>(entries: Vec<MenuEntry<H>>, actions: &mut Vec<MenuAction<H>>) -> Vec<baa_web::MenuItem> {
    entries
        .into_iter()
        .map(|e| match e {
            MenuEntry::Item { label, checked, enabled, run } => {
                actions.push(run);
                baa_web::MenuItem::Action { label, enabled, checked, id: actions.len() - 1 }
            }
            MenuEntry::Separator => baa_web::MenuItem::Separator,
            MenuEntry::Submenu(label, items) => baa_web::MenuItem::Submenu { label, items: flatten(items, actions) },
        })
        .collect()
}

/// "just now", "3 min ago", "2 h ago".
fn ago(then: u64, now: u64) -> String {
    match now.saturating_sub(then) / 60 {
        0 => "just now".into(),
        m @ 1..60 => format!("{m} min ago"),
        m => format!("{} h ago", m / 60),
    }
}

impl<H: WebHost> Browser<H> {
    /// A native menu for `kind` at `at`; its item runs once it closes.
    pub(crate) fn open_menu(&mut self, kind: MenuKind, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let mut actions = Vec::new();
        let items = flatten(self.sidebar_menu(&kind), &mut actions);
        let this = cx.entity().downgrade();
        self.menu_open = true;
        self.menu_at = at;
        self.host.show_menu(at, items, window, cx, Box::new(move |picked, window, cx| {
            let _ = this.update(cx, |this, cx| {
                this.menu_open = false;
                this.menu_for = None;
                cx.notify();
                // Closed first: a rename started by the item must stay open.
                this.close_overlays(window, cx);
                if let Some(run) = picked.and_then(|i| actions.into_iter().nth(i)) {
                    run(this, window, cx);
                }
            });
        }));
    }

    pub(super) fn sidebar_menu(&self, kind: &MenuKind) -> Vec<MenuEntry<H>> {
        let mut items: Vec<MenuEntry<H>> = Vec::new();
        let space = self.session.active_space();
        match *kind {
            MenuKind::Tab(id) => {
                let Some(tab) = self.session.tab(id) else {
                    return items;
                };
                let zone = tab.zone;
                if zone == Zone::Favorite {
                    items.push(MenuEntry::item(
                        "Remove from Favorites",
                        move |this, window, cx| {
                            if let Some(space) = space {
                                this.session.move_tab(id, space, Zone::Today, 0);
                                this.sync(window, cx);
                            }
                        },
                    ));
                } else {
                    items.push(MenuEntry::item(
                        "Add to Favorites",
                        // The Space argument is ignored: a favourite keeps its own.
                        move |this, window, cx| {
                            let space = this.session.tab(id).map(|t| t.space);
                            if let Some(space) = space {
                                this.session.move_tab(id, space, Zone::Favorite, usize::MAX);
                                this.sync(window, cx);
                            }
                        },
                    ));
                    items.push(MenuEntry::item(
                        if zone == Zone::Pinned { "Unpin" } else { "Pin" },
                        move |this, window, cx| {
                            this.session.toggle_pin(id);
                            this.sync(window, cx);
                        },
                    ));
                    items.push(MenuEntry::item(
                        "Move to New Folder",
                        move |this, window, cx| this.new_folder(Some(id), None, window, cx),
                    ));
                    if zone == Zone::Today {
                        items.push(MenuEntry::item("New Group with Tab", move |this, window, cx| this.new_group(id, window, cx)));
                    }
                    // Incognito Spaces are neither source nor target: a move would write the tab to baa.db.
                    let from = tab.space;
                    let incognito = |s: SpaceId| self.session.space(s).is_none_or(|s| s.ephemeral);
                    let targets: Vec<MenuEntry<H>> = self
                        .session
                        .spaces()
                        .iter()
                        .filter(|s| s.id != from && !s.ephemeral)
                        .map(|s| {
                            let to = s.id;
                            MenuEntry::item(
                                format!("{} {}", s.icon, s.name),
                                move |this, window, cx| {
                                    this.session.move_tab(id, to, zone, 0);
                                    this.sync(window, cx);
                                },
                            )
                        })
                        .collect();
                    if !incognito(from) && !targets.is_empty() {
                        items.push(MenuEntry::Submenu("Move to Space".into(), targets));
                    }
                }
                let in_split = self.session.spaces().iter().any(|s| s.split.as_ref().is_some_and(|p| p.panes.contains(&baa_model::Pane::Tab(id))));
                if in_split {
                    items.push(MenuEntry::item(
                        "Remove from Split",
                        move |this, window, cx| {
                            if let Some(space) = this.session.tab(id).map(|t| t.space) {
                                this.session.remove_from_split(space, baa_model::Pane::Tab(id));
                            }
                            this.sync(window, cx);
                        },
                    ));
                } else if self.active_tab().is_some_and(|a| a != id) {
                    items.push(MenuEntry::item(
                        "Add to Split",
                        move |this, window, cx| {
                            if let Some(space) = this.session.active_space() {
                                this.session.add_to_split(space, id, usize::MAX, now());
                                this.sync(window, cx);
                            }
                        },
                    ));
                }
                items.push(MenuEntry::item(
                    "Close Tab",
                    move |this, window, cx| this.close_tab_id(id, window, cx),
                ));
            }
            MenuKind::Download { ref path, ref url } => return self.download_menu(path, url),
            MenuKind::RunningDownload { id, ref url, waiting } => return self.running_download_menu(id, url, waiting),
            MenuKind::DownloadGroup(ref group) => return self.download_group_menu(group),
            MenuKind::ArchivedTab(id) => return self.archived_tab_menu(id),
            MenuKind::LibraryFilter => return self.library_filter_menu(),
            MenuKind::Folder(id) => return self.folder_menu(id),
            MenuKind::Extension(ref id) => {
                let Some(ext) = self.extensions.iter().find(|e| &e.id == id).cloned() else {
                    return items;
                };
                let pinned = !self.settings.unpinned_extensions.contains(id);
                let (pin, manage, remove) = (id.clone(), id.clone(), id.clone());
                items.push(MenuEntry::item(
                    if pinned { "Unpin from Toolbar" } else { "Pin to Toolbar" },
                    move |this, _, cx| this.toggle_extension_pin(&pin, cx),
                ));
                if let Some(options) = ext.options {
                    items.push(MenuEntry::item(
                        "Options",
                        move |this, window, cx| this.open_url(&options, window, cx),
                    ));
                }
                items.push(MenuEntry::item(
                    "Manage Extension",
                    move |this, window, cx| {
                        this.open_own_page(&format!("baa://extensions/?id={manage}"), window, cx);
                    },
                ));
                // The settings tab has the Remove button, which asks first.
                items.push(MenuEntry::item(
                    "Remove…",
                    move |this, window, cx| {
                        this.open_own_page(&format!("baa://extensions/?id={remove}"), window, cx);
                    },
                ));
            }
            MenuKind::Space(id) => {
                let Some(space) = self.session.space(id) else { return items };
                if !space.ephemeral {
                    items.push(MenuEntry::item("Rename Space", |this, window, cx| this.start_rename(window, cx)));
                    items.push(MenuEntry::item(
                        "Edit Theme Colour…",
                        move |this, window, cx| this.open_space_picker(id, false, this.menu_at, window, cx),
                    ));
                    items.push(MenuEntry::item(
                        "Change Icon…",
                        move |this, window, cx| this.open_space_picker(id, true, this.menu_at, window, cx),
                    ));
                    items.push(MenuEntry::Separator);
                }
                items.push(MenuEntry::item(
                    "Space Settings…",
                    |this, _, cx| this.open_settings_at(Some(crate::settings::Tab::Spaces), Some("spaces"), cx),
                ));
                if self.session.spaces().len() > 1 {
                    items.push(MenuEntry::item("Delete Space…", move |this, _, cx| this.ask_delete_space(id, cx)));
                }
            }
            MenuKind::Sidebar => {
                items.push(MenuEntry::item(
                    "New Folder",
                    |this, window, cx| this.new_folder(None, None, window, cx),
                ));
                // GitHub pages pick their own kind of folder (see LiveSource::from_page).
                if let Some((name, source)) = self.live_source_here() {
                    items.push(MenuEntry::item(
                        "New Live Folder from This Page",
                        move |this, window, cx| this.new_live_folder(&name, source.clone(), window, cx),
                    ));
                }
                items.push(MenuEntry::item(
                    "New Tab",
                    |this, window, cx| this.open_bar(Mode::NewTab, window, cx),
                ));
            }
            MenuKind::MailMove => return self.mail_move_menu(),
            MenuKind::MailScope => return self.mail_scope_menu(),
            MenuKind::MailFrom(draft) => return self.mail_from_menu(draft),
            MenuKind::MailReader(ref menu) => return self.reader_menu(menu),
            MenuKind::Chat(m) => return self.chat_menu(m),
            MenuKind::MailRow(thread) => return self.mail_row_menu(thread),
            MenuKind::MailList => return self.mail_list_menu(),
            MenuKind::MailAccount(account) => return self.mail_account_menu(account),
            MenuKind::MailFolder(folder) => return self.mail_folder_menu(folder),
            MenuKind::MailTab(tab) => return self.mail_tab_menu(tab),
            MenuKind::MailChip(draft, field, i) => return self.mail_chip_menu(draft, field, i),
            MenuKind::MailAttachment(draft, i) => return self.mail_attachment_menu(draft, i),
            MenuKind::Editor(id, menu) => return self.editor_menu(id, menu),
            MenuKind::ChatContext => {
                let shown = self.chat_context();
                let space = self.active_space().map(|s| s.id);
                let tabs: Vec<(TabId, String)> = space
                    .into_iter()
                    .flat_map(|s| self.session.space_tabs(s))
                    .filter(|t| !shown.contains(&t.id))
                    .map(|t| (t.id, tab_title(t).to_string()))
                    .collect();
                if tabs.is_empty() {
                    items.push(MenuEntry::note("No other tabs in this Space"));
                }
                for (id, title) in tabs {
                    items.push(MenuEntry::item(title, move |this, _, cx| this.add_chat_context(id, cx)));
                }
            }
            MenuKind::Today => {
                items.push(MenuEntry::item("Round Up Tabs", |this, window, cx| this.round_up(window, cx)));
                items.push(MenuEntry::item("Clear Today", |this, window, cx| this.clear_today(window, cx)));
                items.push(MenuEntry::item(
                    "Archived Tabs",
                    |this, window, cx| this.open_library(crate::library::Section::Archive, window, cx),
                ));
            }
        }
        items
    }

    /// One menu for the one container (PLAN-dia.md §2.6, §7 D3): a "Folder" while pinned, a
    /// "Group" in Today.
    pub(crate) fn folder_menu(&self, id: FolderId) -> Vec<MenuEntry<H>> {
        let Some(folder) = self.session.folder(id) else { return Vec::new() };
        let noun = if folder.pinned { "Folder" } else { "Group" };
        let rename = MenuEntry::item(format!("Rename {noun}"), move |this, window, cx| this.start_folder_rename(id, window, cx));
        if let Some(source) = &folder.live {
            return vec![
                MenuEntry::Submenu(folder.name.clone(), self.live_menu(id, source)),
                MenuEntry::Separator,
                rename,
                MenuEntry::item("Delete Live Folder", move |this, window, cx| {
                    this.session.remove_folder(id);
                    this.sync(window, cx);
                }),
            ];
        }
        let colour = |index: Option<u8>, label: String| {
            MenuEntry::check(label, folder.color == index, move |this, window, cx| {
                this.session.set_folder_color(id, index);
                this.sync(window, cx);
            })
        };
        let mut colours = vec![colour(None, "⚪ None".into())];
        colours.extend(crate::theme::SWATCHES.iter().zip(1..).map(|(&(name, _, dot), i)| colour(Some(i), format!("{dot} {name}"))));
        let has_tabs = self.session.folder_tabs(id).next().is_some();
        let mut items = vec![
            MenuEntry::Submenu("Colour".into(), colours),
            MenuEntry::Separator,
            rename,
            MenuEntry::item("Change Icon…", move |this, window, cx| this.open_folder_icon_picker(id, this.menu_at, window, cx)),
            // A pinned folder with no tabs has nowhere to stand in Today.
            MenuEntry::item(if folder.pinned { "Unpin" } else { "Pin" }, move |this, window, cx| {
                match this.session.folder(id).is_some_and(|f| f.pinned) {
                    true => this.session.unpin_folder(id),
                    false => this.session.pin_folder(id),
                }
                this.sync(window, cx);
            })
            .enabled(!folder.pinned || has_tabs),
            MenuEntry::Separator,
            MenuEntry::item(format!("New Tab in {noun}"), move |this, window, cx| this.new_tab_in_group(id, window, cx)),
        ];
        if folder.pinned {
            items.push(MenuEntry::item("New Subfolder", move |this, window, cx| this.new_folder(None, Some(id), window, cx)));
        }
        items.extend([
            MenuEntry::item("Separate Tabs", move |this, window, cx| {
                this.session.remove_folder(id);
                this.sync(window, cx);
            }),
            MenuEntry::item("Copy All Links", move |this, _, cx| this.copy_group_links(id, cx)).enabled(has_tabs),
            MenuEntry::Separator,
            MenuEntry::item(if folder.pinned { "Delete Folder" } else { "Close Group" }, move |this, window, cx| {
                this.close_group(id, window, cx)
            }),
        ]);
        items
    }

    /// Arc's live folder submenu: last fetch, Refresh, and for GitHub the filters and repos.
    fn live_menu(&self, id: FolderId, source: &baa_model::LiveSource) -> Vec<MenuEntry<H>> {
        let mut items = vec![
            MenuEntry::note(match (self.live_errors.get(&id), self.live_fetched.get(&id)) {
                (Some(e), _) => format!("Last fetch failed: {e}"),
                (None, Some(at)) => format!("Last fetch: {}", ago(*at, now())),
                (None, None) => "Fetching…".into(),
            }),
            MenuEntry::item("Refresh", move |this, window, cx| this.refresh_live(Some(id), window, cx)),
        ];
        let baa_model::LiveSource::GitHub(gh) = source else { return items };
        items.push(MenuEntry::Separator);
        for &filter in baa_model::live::GitHubFilter::for_kind(gh.kind) {
            items.push(MenuEntry::check(
                filter.label(),
                gh.filters.contains(&filter),
                move |this, window, cx| this.toggle_live_filter(id, filter, window, cx),
            ));
        }
        items.push(MenuEntry::Separator);
        let repos: Vec<MenuEntry<H>> = match self.live_repos(id) {
            repos if repos.is_empty() => vec![MenuEntry::note("None yet")],
            repos => repos
                .into_iter()
                .map(|repo| {
                    let shown = !gh.hidden_repos.contains(&repo);
                    let label = repo.clone();
                    MenuEntry::check(
                        label,
                        shown,
                        move |this, window, cx| this.set_live_repo_hidden(id, &repo, shown, window, cx),
                    )
                })
                .collect(),
        };
        items.push(MenuEntry::Submenu("Repositories".into(), repos));
        items
    }
}
