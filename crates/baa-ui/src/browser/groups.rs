//! Chrome tab groups <-> sidebar groups (PLAN-m3 §2.4, PLAN-dia.md Phase 4).

use super::*;
use baa_model::Entry;

type Group = Option<(u64, String)>;

#[derive(Default)]
pub(crate) struct Groups {
    /// The last group sent to (or reported by) Chrome per tab.
    applied: HashMap<TabId, Group>,
    /// Folders born from a group an extension made, by that group's key.
    chrome_keys: HashMap<u64, FolderId>,
}

impl Groups {
    fn key(&self, folder: FolderId) -> u64 {
        self.chrome_keys.iter().find(|(_, f)| **f == folder).map_or(folder.0, |(k, _)| *k)
    }
}

impl<H: WebHost> Browser<H> {
    /// Tells each live page the folder it sits in, when that changed.
    pub(super) fn sync_groups(&mut self, cx: &mut Context<Self>) {
        let session = &self.session;
        let groups = &mut self.page_state.groups;
        groups.chrome_keys.retain(|_, f| session.folder(*f).is_some());
        groups.applied.retain(|id, _| self.pages.contains_key(id));
        for (id, (page, _)) in &self.pages {
            let folder = session.tab(*id).and_then(|t| t.folder).and_then(|f| session.folder(f));
            let want: Group = folder.map(|f| (groups.key(f.id), f.name.clone()));
            let had = groups.applied.get(id).cloned().flatten();
            if want != had {
                page.read(cx).set_group(want.as_ref().map(|(k, n)| (*k, n.as_str())));
                groups.applied.insert(*id, want);
            }
        }
    }

    pub(super) fn on_group_changed(&mut self, id: TabId, group: Option<u64>, title: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.session.tab(id) else { return };
        let space = tab.space;
        let groups = &mut self.page_state.groups;
        let applied = match group {
            None => {
                if let Some(folder) = tab.folder.and_then(|f| self.session.folder(f)) {
                    let (zone, index) = match folder.pinned {
                        true => (Zone::Pinned, usize::MAX),
                        false => {
                            let at = self.session.today_entries(space).iter().position(|e| *e == Entry::Folder(folder.id));
                            (Zone::Today, at.map_or(0, |i| i + 1))
                        }
                    };
                    self.session.move_tab(id, space, zone, index);
                }
                None
            }
            Some(key) => {
                let known = groups.chrome_keys.get(&key).copied().or(Some(FolderId(key)));
                let folder = match known.filter(|f| self.session.folder(*f).is_some()) {
                    Some(f) => f,
                    // Lands unpinned, where Chrome's own group would be.
                    None => {
                        let name = if title.is_empty() { "Group" } else { title };
                        let Some(f) = self.session.add_group(&[id], name, false) else { return };
                        groups.chrome_keys.insert(key, f);
                        f
                    }
                };
                if self.session.tab(id).is_some_and(|t| t.folder != Some(folder)) {
                    self.session.move_to_folder(id, folder, usize::MAX);
                }
                let f = self.session.folder_mut(folder).expect("exists above");
                if !title.is_empty() {
                    f.name = title.into();
                }
                Some((key, f.name.clone()))
            }
        };
        // Chrome made this change: no set_group echoes back.
        groups.applied.insert(id, applied);
        self.sync(window, cx);
    }
}

/// What the user does to a folder or group (PLAN-dia.md Phase 5).
impl<H: WebHost> Browser<H> {
    /// A group of `tab` where it is, named in place.
    pub(crate) fn new_group(&mut self, tab: TabId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.session.add_group(&[tab], "New Group", false) else { return };
        self.sync(window, cx);
        self.start_folder_rename(id, window, cx);
    }

    /// The bar, for a tab that lands at the end of `folder`.
    pub(crate) fn new_tab_in_group(&mut self, folder: FolderId, window: &mut Window, cx: &mut Context<Self>) {
        if self.session.folder(folder).is_none_or(|f| f.live.is_some()) {
            return;
        }
        self.set_folder_open(folder, true);
        self.open_bar(Mode::NewTab, window, cx);
        if let Some(bar) = &mut self.bar {
            bar.group = Some(folder);
        }
    }

    /// ⌥⌘T: a new tab in the group or folder the shown tab is in; ⌘T's bar otherwise.
    pub(crate) fn new_tab_in_active_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.active_tab().and_then(|t| self.session.tab(t)).and_then(|t| t.folder) {
            Some(folder) => self.new_tab_in_group(folder, window, cx),
            None => self.open_bar(Mode::NewTab, window, cx),
        }
    }

    /// The header's ✕, Close and Delete: the folder or group goes with its tabs, and Undo (or
    /// ⇧⌘T) brings it back whole.
    pub(crate) fn close_group(&mut self, id: FolderId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.session.folder(id) else { return };
        let text = if folder.pinned { "Folder deleted" } else { "Group closed" };
        let shown = self.active_tab();
        self.session.close_folder(id, now());
        self.sync(window, cx);
        let undo = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            this.session.reopen_closed_folder(id, now());
            if let Some(tab) = shown.filter(|t| this.session.tab(*t).is_some()) {
                this.session.activate_tab(tab, now());
            }
            this.sync(window, cx);
        };
        self.show_toast_action(text, "Undo", undo, cx);
    }

    pub(crate) fn copy_group_links(&mut self, id: FolderId, cx: &mut Context<Self>) {
        let links: Vec<&str> = self.session.subtree_tabs(id).map(|t| t.url.as_str()).collect();
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(links.join("\n")));
    }

    pub(crate) fn open_folder_icon_picker(&mut self, id: FolderId, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let me = cx.entity();
        let Some(folder) = self.session.folder(id) else { return };
        let picker = crate::space_picker::Shown::folder_icon(&me, folder, at, window, cx, |this, window, cx| {
            this.close_overlays(window, cx)
        });
        self.space_picker = Some(picker);
        cx.notify();
    }
}
