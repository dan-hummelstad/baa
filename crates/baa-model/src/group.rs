//! Folders that are groups (PLAN-dia.md Phase 4): one container, pinned or not. An unpinned
//! folder is a group of Today tabs and sits where its first tab sits in Today's order.

use crate::{Closed, Folder, FolderId, Session, SpaceId, Tab, TabId, Zone};

/// One entry of a Space's Today list, top to bottom: a loose tab or a group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Entry {
    Tab(TabId),
    Folder(FolderId),
}

impl Session {
    /// Today's list for `space`: loose tabs and groups, each group once, where its first tab is.
    pub fn today_entries(&self, space: SpaceId) -> Vec<Entry> {
        self.today_heads(space)
            .into_iter()
            .map(|i| match self.tabs[i].folder {
                Some(f) => Entry::Folder(self.root_folder(f)),
                None => Entry::Tab(self.tabs[i].id),
            })
            .collect()
    }

    /// Where each Today entry of `space` starts in `tabs`.
    pub(crate) fn today_heads(&self, space: SpaceId) -> Vec<usize> {
        let mut seen = Vec::new();
        let mut heads = Vec::new();
        for (i, t) in self.tabs.iter().enumerate().filter(|(_, t)| t.space == space && t.zone == Zone::Today) {
            match t.folder.map(|f| self.root_folder(f)) {
                Some(root) if seen.contains(&root) => {}
                Some(root) => {
                    seen.push(root);
                    heads.push(i);
                }
                None => heads.push(i),
            }
        }
        heads
    }

    fn root_folder(&self, mut id: FolderId) -> FolderId {
        while let Some(parent) = self.folder(id).and_then(|f| f.parent) {
            id = parent;
        }
        id
    }

    /// The tabs in `id` and in the folders under it.
    pub fn subtree_tabs(&self, id: FolderId) -> impl Iterator<Item = &Tab> {
        let mut order = Vec::new();
        self.folder_order(id, &mut order);
        self.tabs.iter().filter(move |t| t.folder.is_some_and(|f| order.contains(&f)))
    }

    /// `id` and the folders under it, `id` last, with their tabs taken out of `tabs`.
    fn take_subtree(&mut self, id: FolderId) -> (Vec<FolderId>, Vec<Tab>) {
        let mut order = Vec::new();
        self.folder_order(id, &mut order);
        let (taken, rest) = std::mem::take(&mut self.tabs).into_iter().partition(|t| t.folder.is_some_and(|f| order.contains(&f)));
        self.tabs = rest;
        (order, taken)
    }

    /// Where Today's entry `index` of `space` starts in `tabs`; past the last one, the end of Today.
    fn today_slot(&self, space: SpaceId, index: usize) -> usize {
        let end = || self.tabs.iter().rposition(|t| t.space == space && t.zone == Zone::Today).map(|i| i + 1);
        self.today_heads(space).get(index).copied().or_else(end).unwrap_or(self.tabs.len())
    }

    /// A group of `tabs`, in that order, where the first one is. `auto`: baa made it, so it
    /// dissolves at one tab. `None` if the first tab is gone or a favourite.
    pub fn add_group(&mut self, tabs: &[TabId], name: &str, auto: bool) -> Option<FolderId> {
        let (first, rest) = tabs.split_first()?;
        let t = self.tab(*first).filter(|t| t.zone != Zone::Favorite)?;
        let space = t.space;
        // The group stands where its first tab is; one that is not loose in Today comes to its top.
        if t.zone != Zone::Today || t.folder.is_some() {
            self.move_tab(*first, space, Zone::Today, 0);
        }
        let id = self.push_folder(space, None, name, None);
        self.folder_mut(id).expect("just made").pinned = false;
        self.tab_mut(*first)?.folder = Some(id);
        for tab in rest {
            self.move_to_folder(*tab, id, usize::MAX);
        }
        // Only now: an auto group of one tab would dissolve before the second joined.
        self.folder_mut(id)?.auto = auto;
        self.tidy_groups();
        self.folder(id).map(|f| f.id)
    }

    /// Into the pinned section, at the bottom of its folders; its tabs are pinned. A pinned
    /// folder is the user's: it never dissolves.
    pub fn pin_folder(&mut self, id: FolderId) {
        self.set_folder_pinned(id, true);
    }

    /// Out of the pinned section, as a group at the top of Today. A folder with no tabs stays
    /// pinned: a group stands where its tabs are.
    pub fn unpin_folder(&mut self, id: FolderId) {
        if self.subtree_tabs(id).next().is_some() {
            self.set_folder_pinned(id, false);
        }
    }

    /// A top-level folder or group, whole, to `index` among the pinned top-level folders
    /// (`pinned`) or among Today's entries, counted without it. Crossing sections pins or unpins
    /// it first, with their rules: an empty folder stays pinned, a pinned one is the user's. No
    /// tab leaves it on the way, so no group dissolves.
    pub fn move_folder(&mut self, id: FolderId, pinned: bool, index: usize) {
        let Some(f) = self.folder(id).filter(|f| f.parent.is_none()) else { return };
        let space = f.space;
        if f.pinned != pinned {
            match pinned {
                true => self.pin_folder(id),
                false => self.unpin_folder(id),
            }
            if self.folder(id).is_none_or(|f| f.pinned != pinned) {
                return;
            }
        }
        if pinned {
            let i = self.folders.iter().position(|f| f.id == id).expect("found above");
            let folder = self.folders.remove(i);
            let mut peers = self.folders.iter().enumerate().filter(|(_, f)| f.space == space && f.parent.is_none() && f.pinned);
            let at = match peers.nth(index) {
                Some((at, _)) => at,
                None => self.folders.iter().rposition(|f| f.space == space && f.parent.is_none() && f.pinned).map_or(self.folders.len(), |i| i + 1),
            };
            self.folders.insert(at, folder);
            return;
        }
        let (_, moving) = self.take_subtree(id);
        let at = self.today_slot(space, index);
        self.tabs.splice(at..at, moving);
    }

    fn set_folder_pinned(&mut self, id: FolderId, pinned: bool) {
        let Some(f) = self.folder(id).filter(|f| f.live.is_none() && f.pinned != pinned) else { return };
        let space = f.space;
        let mut order = Vec::new();
        self.folder_order(id, &mut order);
        for f in self.folders.iter_mut().filter(|f| order.contains(&f.id)) {
            f.pinned = pinned;
            f.auto &= !pinned;
        }
        let i = self.folders.iter().position(|f| f.id == id).expect("found above");
        let mut folder = self.folders.remove(i);
        folder.parent = None;
        let zone = folder.zone();
        self.folders.push(folder);
        let (_, mut moving) = self.take_subtree(id);
        for t in &mut moving {
            t.set_zone(zone);
        }
        let at = match pinned {
            true => self.tabs.len(),
            false => self.today_slot(space, 0),
        };
        self.tabs.splice(at..at, moving);
    }

    /// The user's name for it: baa no longer names it, and it no longer dissolves.
    pub fn rename_folder(&mut self, id: FolderId, name: &str) {
        self.edit_folder(id, |f| f.name = name.into());
    }

    /// A swatch index, or `None` for neutral. The user's choice, as a name is.
    pub fn set_folder_color(&mut self, id: FolderId, color: Option<u8>) {
        self.edit_folder(id, |f| f.color = color);
    }

    /// An emoji in place of the folder glyph, or `None` for the glyph. The user's choice.
    pub fn set_folder_icon(&mut self, id: FolderId, icon: Option<String>) {
        self.edit_folder(id, |f| f.icon = icon);
    }

    fn edit_folder(&mut self, id: FolderId, edit: impl FnOnce(&mut Folder)) {
        if let Some(f) = self.folder_mut(id) {
            edit(f);
            f.auto = false;
        }
    }

    /// baa's own name for a group it made, which keeps it `auto`. Refused (false) once the
    /// user has changed the group: a name the user gave is never replaced.
    pub fn name_auto_folder(&mut self, id: FolderId, name: &str, icon: Option<String>) -> bool {
        let Some(f) = self.folder_mut(id).filter(|f| f.auto) else { return false };
        f.name = name.into();
        f.icon = icon;
        true
    }

    /// A group with no tabs left goes, and so does a group baa made that is down to one tab
    /// and holds no other group: that tab stays where the group stood.
    pub(crate) fn tidy_groups(&mut self) {
        let goes = |s: &Session, f: &Folder| {
            !f.pinned
                && (s.subtree_tabs(f.id).next().is_none()
                    || f.auto && s.subfolders(f.space, Some(f.id)).next().is_none() && s.folder_tabs(f.id).count() == 1)
        };
        while let Some((id, parent)) = self.folders.iter().find(|f| goes(self, f)).map(|f| (f.id, f.parent)) {
            self.folders.retain(|f| f.id != id);
            for f in self.folders.iter_mut().filter(|f| f.parent == Some(id)) {
                f.parent = parent;
            }
            for t in self.tabs.iter_mut().filter(|t| t.folder == Some(id)) {
                t.folder = parent;
            }
        }
    }

    /// Closes a folder or group with every tab and folder in it, as one entry on the reopen
    /// stack (⇧⌘T brings it back whole). Its tabs go to the archive, unless incognito. A live
    /// folder is not closed this way. Returns the closed tabs, for their pages.
    pub fn close_folder(&mut self, id: FolderId, now: u64) -> Vec<TabId> {
        let Some(f) = self.folder(id).filter(|f| f.live.is_none()) else { return Vec::new() };
        let (space, parent) = (f.space, f.parent);
        let index = match parent.is_none() && !f.pinned {
            true => self.today_entries(space).iter().position(|e| *e == Entry::Folder(id)),
            false => self.subfolders(space, parent).position(|s| s.id == id),
        };
        let (order, tabs) = self.take_subtree(id);
        let folders: Vec<Folder> = order.iter().rev().filter_map(|f| self.folder(*f).cloned()).collect();
        self.folders.retain(|f| !order.contains(&f.id));
        for t in &tabs {
            self.pick_neighbour(space, t.id);
            self.archive_closed(t, now);
        }
        let ids = tabs.iter().map(|t| t.id).collect();
        self.push_closed(Closed::Folder { folders, tabs, index: index.unwrap_or(0) });
        self.tidy_groups();
        ids
    }

    /// Undo for [`Self::close_folder`]: that folder back from the reopen stack, wherever it is
    /// in it. Returns the tab it shows.
    pub fn reopen_closed_folder(&mut self, id: FolderId, now: u64) -> Option<TabId> {
        let i = self.closed.iter().rposition(|c| matches!(c, Closed::Folder { folders, .. } if folders[0].id == id))?;
        let Closed::Folder { folders, tabs, index } = self.closed.remove(i) else { unreachable!("matched above") };
        self.revive_folder(folders, tabs, index, now)
    }

    /// Back where it was closed from: its Space (or the active one), its parent if that is
    /// still there, its place. Shows the tab in it shown last.
    pub(crate) fn revive_folder(&mut self, mut folders: Vec<Folder>, mut tabs: Vec<Tab>, index: usize, now: u64) -> Option<TabId> {
        let root = folders.first()?;
        let space = Some(root.space).filter(|s| self.space(*s).is_some()).or(self.active_space)?;
        let parent = root.parent.and_then(|p| self.folder(p)).filter(|p| p.space == space);
        let (parent, pinned) = (parent.map(|p| p.id), parent.map_or(root.pinned, |p| p.pinned));
        for f in &mut folders {
            f.space = space;
            f.pinned = pinned;
        }
        folders[0].parent = parent;
        let ids: Vec<TabId> = tabs.iter().map(|t| t.id).collect();
        self.archive.retain(|t| !ids.contains(&t.id));
        let zone = folders[0].zone();
        for t in &mut tabs {
            t.space = space;
            t.archived_at = None;
            t.set_zone(zone);
        }
        let show = tabs.iter().max_by_key(|t| t.last_active).map(|t| t.id);
        let at = match parent.is_none() && !pinned {
            true => self.today_slot(space, index),
            false => self.tabs.iter().rposition(|t| t.space == space && t.zone == zone).map_or(self.tabs.len(), |i| i + 1),
        };
        self.tabs.splice(at..at, tabs);
        let sibling = self.folders.iter().enumerate().filter(|(_, f)| f.space == space && f.parent == parent).nth(index);
        let at = sibling.map_or(self.folders.len(), |(i, _)| i);
        self.folders.splice(at..at, folders);
        self.tidy_groups();
        if let Some(id) = show {
            self.activate_tab(id, now);
        }
        show
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn today(s: &Session, space: SpaceId) -> Vec<String> {
        s.today_entries(space)
            .into_iter()
            .map(|e| match e {
                Entry::Tab(id) => s.tab(id).unwrap().url.clone(),
                Entry::Folder(f) => format!("[{}]", s.folder_tabs(f).map(|t| t.url.as_str()).collect::<Vec<_>>().join(" ")),
            })
            .collect()
    }

    /// Today: c, b, a (newest first).
    fn three() -> (Session, SpaceId, [TabId; 3]) {
        let mut s = Session::first_run();
        let sp = s.active_space().unwrap();
        let a = s.open_tab(sp, "a", 0);
        let b = s.open_tab(sp, "b", 0);
        let c = s.open_tab(sp, "c", 0);
        (s, sp, [a, b, c])
    }

    #[test]
    fn a_group_is_today_tabs_where_its_first_tab_was() {
        let (mut s, sp, [a, b, c]) = three();
        let g = s.add_group(&[b, a], "G", false).unwrap();
        assert_eq!(today(&s, sp), ["c", "[b a]"]);
        assert_eq!(s.tab(a).unwrap().zone, Zone::Today, "a group's tabs are Today tabs");
        assert_eq!(s.tab(a).unwrap().pinned_url, None);
        assert!(!s.folder(g).unwrap().pinned);
        let d = s.open_tab(sp, "d", 0);
        assert_eq!(today(&s, sp), ["d", "c", "[b a]"], "new tabs open above groups too");
        s.move_tab(d, sp, Zone::Today, 2);
        assert_eq!(today(&s, sp), ["c", "[b a]", "d"], "a loose index counts the group as one entry");
        s.move_to_folder(c, g, usize::MAX);
        assert_eq!(today(&s, sp), ["[b a c]", "d"]);
        assert_eq!(s.space_tabs(sp).map(|t| t.url.as_str()).collect::<Vec<_>>(), ["b", "a", "c", "d"]);
        s.move_tab(c, sp, Zone::Today, 0);
        assert_eq!(today(&s, sp), ["c", "[b a]", "d"], "a tab dragged out of a group is loose again");
    }

    #[test]
    fn pinning_moves_the_folder_and_its_tabs_between_sections() {
        let (mut s, sp, [a, b, c]) = three();
        let g = s.add_group(&[b, a], "G", true).unwrap();
        s.pin_folder(g);
        let f = s.folder(g).unwrap();
        assert!(f.pinned && !f.auto, "pinned, it is the user's");
        assert_eq!(s.tab(a).unwrap().zone, Zone::Pinned);
        assert_eq!(s.tab(a).unwrap().pinned_url.as_deref(), Some("a"));
        assert_eq!(today(&s, sp), ["c"]);
        s.unpin_folder(g);
        assert_eq!(today(&s, sp), ["[b a]", "c"], "unpinned, it is the first entry of Today");
        assert_eq!(s.tab(b).unwrap().zone, Zone::Today);
        s.close_tab(c, 1);
        let empty = s.add_folder(sp, "Empty");
        s.unpin_folder(empty);
        assert!(s.folder(empty).unwrap().pinned, "an empty folder has nowhere to stand in Today");
    }

    #[test]
    fn a_folder_or_group_moves_whole_within_and_between_sections() {
        let (mut s, sp, [a, b, _]) = three();
        s.open_tab(sp, "d", 0);
        let g = s.add_group(&[b, a], "G", true).unwrap();
        assert_eq!(today(&s, sp), ["d", "c", "[b a]"]);
        s.move_folder(g, false, 0);
        assert_eq!(today(&s, sp), ["[b a]", "d", "c"]);
        s.move_folder(g, false, 1);
        assert_eq!(today(&s, sp), ["d", "[b a]", "c"]);
        s.move_folder(g, false, usize::MAX);
        assert_eq!(today(&s, sp), ["d", "c", "[b a]"]);
        assert!(s.folder(g).unwrap().auto, "an auto group of two survives every move");

        let p = s.add_folder(sp, "P");
        let q = s.add_folder(sp, "Q");
        let pinned = |s: &Session| s.subfolders(sp, None).filter(|f| f.pinned).map(|f| f.name.clone()).collect::<Vec<_>>();
        s.move_folder(q, true, 0);
        assert_eq!(pinned(&s), ["Q", "P"]);
        s.move_folder(g, true, 1);
        assert_eq!(pinned(&s), ["Q", "G", "P"], "dropped among the pinned folders, it is pinned");
        let f = s.folder(g).unwrap();
        assert!(f.pinned && !f.auto && s.tab(a).unwrap().zone == Zone::Pinned);
        assert_eq!(today(&s, sp), ["d", "c"]);
        s.move_folder(g, false, 1);
        assert_eq!(today(&s, sp), ["d", "[b a]", "c"], "and back in Today, a group where it was dropped");
        s.move_folder(p, false, 0);
        assert!(s.folder(p).unwrap().pinned, "an empty folder has nowhere to stand in Today");
        let sub = s.add_subfolder(q, "Sub").unwrap();
        s.move_folder(sub, true, 0);
        assert_eq!(s.folder(sub).unwrap().parent, Some(q), "a subfolder travels only with its parent");
    }

    #[test]
    fn a_tab_moved_into_a_folder_takes_its_zone() {
        let (mut s, sp, [a, b, _]) = three();
        let pinned = s.add_folder(sp, "P");
        s.move_to_folder(a, pinned, 0);
        assert_eq!(s.tab(a).unwrap().zone, Zone::Pinned);
        let g = s.add_group(&[b], "G", false).unwrap();
        s.move_to_folder(a, g, usize::MAX);
        assert_eq!((s.tab(a).unwrap().zone, s.tab(a).unwrap().pinned_url.as_deref()), (Zone::Today, None));
        let sub = s.add_subfolder(g, "Sub").unwrap();
        assert!(!s.folder(sub).unwrap().pinned, "a subfolder is in its parent's section");
    }

    #[test]
    fn a_group_baa_made_dissolves_at_one_tab_and_one_the_user_made_does_not() {
        let (mut s, sp, [a, b, c]) = three();
        let auto = s.add_group(&[b, a], "Auto", true).unwrap();
        s.close_tab(a, 1);
        assert!(s.folder(auto).is_none());
        assert_eq!(today(&s, sp), ["c", "b"], "the last tab stays where the group stood");
        let mine = s.add_group(&[c, b], "Mine", false).unwrap();
        s.close_tab(b, 2);
        assert_eq!(today(&s, sp), ["[c]"], "made by hand, it stays");
        s.close_tab(c, 3);
        assert!(s.folder(mine).is_none(), "a group of no tabs has no place, and goes");
    }

    #[test]
    fn any_edit_by_the_user_makes_a_group_theirs() {
        for edit in [
            (|s: &mut Session, g: FolderId| s.rename_folder(g, "Mine")) as fn(&mut Session, FolderId),
            |s, g| s.set_folder_color(g, Some(3)),
            |s, g| s.set_folder_icon(g, Some("🐑".into())),
        ] {
            let (mut s, _, [a, b, _]) = three();
            let g = s.add_group(&[b, a], "Auto", true).unwrap();
            assert!(s.name_auto_folder(g, "Sheep", Some("🐑".into())), "baa may name its own group");
            assert!(s.folder(g).unwrap().auto, "and naming keeps it baa's");
            edit(&mut s, g);
            assert!(!s.folder(g).unwrap().auto);
            assert!(!s.name_auto_folder(g, "Goats", None), "a group the user changed keeps their choice");
            s.close_tab(a, 1);
            assert!(s.folder(g).is_some(), "and does not dissolve");
        }
    }

    #[test]
    fn auto_archive_takes_grouped_tabs_and_the_group_with_its_last() {
        let (mut s, sp, [a, b, c]) = three();
        let g = s.add_group(&[b, a], "G", false).unwrap();
        s.activate_tab(c, 100_000);
        let gone = s.archive_expired(100_000, 1);
        assert_eq!(gone.len(), 2);
        assert!(s.folder(g).is_none(), "a group whose tabs are all archived goes with them");
        assert_eq!(today(&s, sp), ["c"]);
    }

    #[test]
    fn clear_today_leaves_groups() {
        let (mut s, sp, [a, b, _]) = three();
        s.add_group(&[b, a], "G", false).unwrap();
        s.clear_today(sp, 5, |_| false);
        assert_eq!(today(&s, sp), ["[b a]"]);
    }

    #[test]
    fn a_closed_group_reopens_whole_where_it_was() {
        let (mut s, sp, [a, b, c]) = three();
        let g = s.add_group(&[b, a], "G", true).unwrap();
        s.name_auto_folder(g, "Sheep", Some("🐑".into()));
        s.folder_mut(g).unwrap().color = Some(2);
        let d = s.open_tab(sp, "d", 0);
        s.move_tab(d, sp, Zone::Today, usize::MAX);
        s.activate_tab(a, 10);
        assert_eq!(today(&s, sp), ["c", "[b a]", "d"]);
        let closed = s.close_folder(g, 11);
        assert_eq!(closed, [b, a]);
        assert_eq!(today(&s, sp), ["c", "d"]);
        assert!(s.tab(a).is_none() && s.folder(g).is_none());
        assert_eq!(s.archived().len(), 2, "closed tabs are in the archive");
        assert_ne!(s.space(sp).unwrap().active_tab, Some(a));
        s.close_tab(c, 12);
        assert_eq!(s.reopen_closed(13), Some(c));
        assert_eq!(s.reopen_closed(14), Some(a), "the group comes back as one, showing the tab shown last");
        assert_eq!(today(&s, sp), ["c", "[b a]", "d"]);
        let f = s.folder(g).unwrap();
        assert_eq!((f.name.as_str(), f.icon.as_deref(), f.color, f.auto), ("Sheep", Some("🐑"), Some(2), true));
        assert!(s.archived().is_empty());
    }

    #[test]
    fn a_closed_pinned_folder_reopens_among_its_siblings_with_its_subfolders() {
        let (mut s, sp, [a, b, c]) = three();
        let one = s.add_folder(sp, "One");
        let two = s.add_folder(sp, "Two");
        let sub = s.add_subfolder(two, "Sub").unwrap();
        s.add_folder(sp, "Three");
        s.move_to_folder(a, two, 0);
        s.move_to_folder(b, sub, 0);
        s.move_to_folder(c, one, 0);
        assert_eq!(s.close_folder(two, 1).len(), 2);
        assert!(s.folder(sub).is_none());
        s.reopen_closed(2);
        let names: Vec<&str> = s.subfolders(sp, None).map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["One", "Two", "Three"]);
        assert_eq!(s.folder(sub).unwrap().parent, Some(two));
        assert_eq!(s.tab(b).unwrap().folder, Some(sub));
        assert_eq!(s.tab(a).unwrap().zone, Zone::Pinned);
    }

    #[test]
    fn restoring_one_tab_of_a_closed_group_leaves_the_rest_to_reopen() {
        let (mut s, sp, [a, b, _]) = three();
        let g = s.add_group(&[b, a], "G", false).unwrap();
        s.close_folder(g, 1);
        s.restore_archived(a, 2);
        assert_eq!(s.reopen_closed(3), Some(b));
        assert_eq!(s.folder_tabs(g).count(), 1, "the group comes back with what is left of it");
        assert!(s.tabs(sp, Zone::Today).any(|t| t.id == a));
    }

    #[test]
    fn a_group_baa_made_does_not_reopen_around_one_tab() {
        let (mut s, sp, [a, b, _]) = three();
        let g = s.add_group(&[b, a], "", true).unwrap();
        s.close_folder(g, 1);
        s.restore_archived(a, 2);
        assert_eq!(s.reopen_closed(3), Some(b));
        assert!(s.folder(g).is_none() && s.tab(b).unwrap().folder.is_none(), "one tab is no group");
        assert_eq!(today(&s, sp), ["a", "b", "c"], "it stands where the group stood");
    }

    #[test]
    fn restoring_a_tab_leaves_an_emptied_folder_on_the_reopen_stack() {
        let (mut s, sp, [a, ..]) = three();
        let f = s.add_folder(sp, "Empty");
        s.close_folder(f, 1);
        s.close_tab(a, 2);
        s.restore_archived(a, 3);
        s.reopen_closed(4);
        assert!(s.folder(f).is_some(), "the folder deleted with nothing in it still comes back");
    }

    #[test]
    fn undo_reopens_that_group_whatever_was_closed_after_it() {
        let (mut s, sp, [a, b, c]) = three();
        let g = s.add_group(&[b, a], "G", false).unwrap();
        s.close_folder(g, 1);
        s.close_tab(c, 2);
        s.reopen_closed_folder(g, 3);
        assert_eq!(today(&s, sp), ["[b a]"]);
        assert_eq!(s.reopen_closed(4), Some(c), "the tab closed after it is still next on the stack");
        assert_eq!(s.reopen_closed_folder(g, 5), None, "and the group is not on it twice");
    }

    #[test]
    fn separating_a_group_leaves_its_tabs_where_it_stood() {
        let (mut s, sp, [a, b, c]) = three();
        let g = s.add_group(&[b, a], "G", false).unwrap();
        s.move_tab(c, sp, Zone::Today, usize::MAX);
        s.remove_folder(g);
        assert_eq!(today(&s, sp), ["b", "a", "c"]);
    }
}
