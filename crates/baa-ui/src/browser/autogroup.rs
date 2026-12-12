//! Tab groups that make themselves (PLAN-dia.md Phase 6) and Round Up (Phase 9): a ⌘-clicked
//! link's tab joins its opener's group or makes one with it, and ⌥⌘K gathers loose Today tabs
//! by site. baa names the groups it makes, by Apple's on-device model where it may ask it, and
//! by rule otherwise.

use std::{sync::Arc, time::Duration};

use baa_model::{group_name, Entry};

use super::*;
use crate::space_picker::group_emoji;

pub(crate) type NameFn = Arc<dyn Fn(&[(String, String)]) -> Option<(String, Option<String>)> + Send + Sync>;

/// Apple's on-device model, or in tests whatever a test puts in its place: no test asks the
/// real one.
pub(crate) struct Namer {
    /// Asked on the main thread before a group shows the shimmer.
    pub(crate) ready: fn() -> bool,
    /// Asked off the main thread; blocks for at most its own limit.
    pub(crate) name: NameFn,
}

impl Default for Namer {
    fn default() -> Self {
        if cfg!(test) {
            return Namer { ready: || false, name: Arc::new(|_| None) };
        }
        Namer {
            ready: || baa_ondevice::status() == baa_ondevice::ModelStatus::Available && !baa_ondevice::should_wait(),
            name: Arc::new(|tabs| baa_ondevice::name_group(tabs, Duration::from_secs(3))),
        }
    }
}

#[derive(Default)]
pub(crate) struct AutoGroups {
    pub(crate) namer: Namer,
    /// Each group's size when it was last named: it is named again once it has doubled.
    named_at: HashMap<FolderId, usize>,
    /// Each group's tabs that had no title when it was last named: the first title one of
    /// them gets names the group again, once per tab.
    untitled: HashMap<FolderId, HashSet<TabId>>,
    /// Groups to name again once the call out for them answers.
    again: HashSet<FolderId>,
}

impl<H: WebHost> Browser<H> {
    /// A ⌘-clicked link's tab `id` joins the group `opener` is in, or makes one with it where
    /// `opener` stands. A pinned tab or favourite groups nothing. Only moves tabs.
    pub(crate) fn group_with_opener(&mut self, opener: TabId, id: TabId, cx: &mut Context<Self>) -> Option<FolderId> {
        if !self.settings.groups.link_groups {
            return None;
        }
        let o = self.session.tab(opener).filter(|o| o.zone == Zone::Today)?;
        let folder = match o.folder {
            Some(folder) => {
                let before = self.session.folder_tabs(folder).count();
                self.session.move_to_folder(id, folder, usize::MAX);
                let named = *self.autogroup.named_at.entry(folder).or_insert(before);
                if self.session.folder_tabs(folder).count() >= 2 * named && !self.naming.contains(&folder) {
                    self.name_group(folder, cx);
                }
                folder
            }
            None => {
                let folder = self.session.add_group(&[opener, id], "", true)?;
                self.form(folder, Some(opener));
                self.name_group(folder, cx);
                folder
            }
        };
        (self.session.tab(id)?.folder == Some(folder)).then_some(folder)
    }

    /// ⌥⌘K: the active Space's loose Today tabs, two or more of a site, become a group per site
    /// where the first of them stands. Split panes and tabs Claude drives stay loose. Undo on
    /// the toast puts every tab back where it was. In a private Space the groups live in memory
    /// only, as all of its session does.
    pub(crate) fn round_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(space) = self.session.active_space() else { return };
        let panes: Vec<TabId> = self.session.space(space).into_iter().flat_map(|s| s.split.iter().flat_map(|sp| sp.tabs())).collect();
        let before = self.session.today_entries(space);
        let mut sites: Vec<(String, Vec<TabId>)> = Vec::new();
        for entry in &before {
            let Entry::Tab(id) = *entry else { continue };
            if panes.contains(&id) || self.agent.driven.contains(&id) {
                continue;
            }
            let site = self.session.tab(id).map(|t| self.site(&t.url)).unwrap_or_default();
            if site.is_empty() {
                continue;
            }
            match sites.iter_mut().find(|(s, _)| *s == site) {
                Some((_, tabs)) => tabs.push(id),
                None => sites.push((site, vec![id])),
            }
        }
        let mut made = Vec::new();
        let mut moved = Vec::new();
        for (_, tabs) in sites.into_iter().filter(|(_, tabs)| tabs.len() > 1) {
            let Some(folder) = self.session.add_group(&tabs, "", true) else { continue };
            self.form(folder, None);
            self.name_group(folder, cx);
            moved.extend(tabs[1..].iter().map(|id| (*id, before.iter().position(|e| *e == Entry::Tab(*id)).unwrap_or(0))));
            made.push((folder, tabs.len()));
        }
        if made.is_empty() {
            return self.show_toast("No two tabs share a site", cx);
        }
        moved.sort_by_key(|(_, at)| *at);
        self.sync(window, cx);
        let tabs: usize = made.iter().map(|(_, n)| n).sum();
        let groups = match made.len() {
            1 => "1 group".to_string(),
            n => format!("{n} groups"),
        };
        let made: Vec<FolderId> = made.into_iter().map(|(f, _)| f).collect();
        self.show_toast_action(format!("{tabs} tabs in {groups}"), "Undo", move |this, window, cx| this.undo_round_up(space, made, moved, window, cx), cx);
    }

    /// Each group goes, its first tab staying where the group stood; the others are lifted out
    /// and put back in their old order, so the list is as it was.
    fn undo_round_up(&mut self, space: SpaceId, made: Vec<FolderId>, moved: Vec<(TabId, usize)>, window: &mut Window, cx: &mut Context<Self>) {
        for folder in made {
            self.naming.remove(&folder);
            self.session.remove_folder(folder);
        }
        let loose = |s: &Session, id: TabId| s.tab(id).is_some_and(|t| t.space == space && t.zone == Zone::Today && t.folder.is_none());
        let moved: Vec<(TabId, usize)> = moved.into_iter().filter(|(id, _)| loose(&self.session, *id)).collect();
        for (id, _) in &moved {
            self.session.move_tab(*id, space, Zone::Today, usize::MAX);
        }
        for (id, at) in moved {
            self.session.move_tab(id, space, Zone::Today, at);
        }
        self.sync(window, cx);
    }

    /// The card grows in on a spring, round `stays` when given: that row keeps its place
    /// instead of leaving Today and growing in again, so only the header and the new rows
    /// arrive. Every other tab of the group collapses where it was and grows in inside it.
    fn form(&mut self, folder: FolderId, stays: Option<TabId>) {
        if let Some(p) = stays.and_then(|id| self.placements.as_mut()?.get_mut(&id)) {
            p.list.2 = Some(folder);
        }
        self.motion.from(("group-in", folder.0), Feel::Springy, 1., 0.);
    }

    /// By rule at once; then, where the model may be asked, by the model, with the shimmer
    /// showing until it answers. A private Space never asks it. A ⌘-clicked tab has no page,
    /// and so no title, until it is first shown: the model reads its host and the opener's
    /// title.
    fn name_group(&mut self, folder: FolderId, cx: &mut Context<Self>) {
        let Some(f) = self.session.folder(folder).filter(|f| f.auto) else { return };
        let private = self.session.space(f.space).is_some_and(|s| s.ephemeral);
        self.autogroup.named_at.insert(folder, self.session.folder_tabs(folder).count());
        let untitled = self.session.folder_tabs(folder).filter(|t| t.title.is_empty()).map(|t| t.id).collect();
        self.autogroup.untitled.insert(folder, untitled);
        self.name_by_rule(folder);
        if private || !self.settings.groups.name_on_mac || !(self.autogroup.namer.ready)() {
            return;
        }
        self.naming.insert(folder);
        let tabs: Vec<(String, String)> = self.session.folder_tabs(folder).map(|t| (host_of(&t.url), t.title.clone())).collect();
        let name = self.autogroup.namer.name.clone();
        let answer = cx.background_executor().spawn(async move { name(&tabs) });
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| this.named(folder, answer, cx));
        })
        .detach();
    }

    /// The model's answer, cleaned; none, or nothing left once cleaned, keeps the rule's name.
    fn named(&mut self, folder: FolderId, answer: Option<(String, Option<String>)>, cx: &mut Context<Self>) {
        self.naming.remove(&folder);
        if self.autogroup.again.remove(&folder) {
            return self.name_group(folder, cx);
        }
        match answer.map(|(n, e)| (group_name::clean(&n), e)).filter(|(n, _)| !n.is_empty()) {
            Some((name, emoji)) => {
                let emoji = group_emoji(&name, emoji.as_deref(), true).filter(|_| self.settings.groups.emoji);
                self.session.name_auto_folder(folder, &name, emoji.map(String::from));
            }
            None => self.name_by_rule(folder),
        }
        self.save();
        cx.notify();
    }

    /// A tab's page gave it a title: a ⌘-clicked tab has none until it is first shown, so its
    /// group was named from the opener alone, and is named again now from both.
    pub(crate) fn on_title_for_group(&mut self, id: TabId, cx: &mut Context<Self>) {
        let Some(folder) = self.session.tab(id).filter(|t| !t.title.is_empty()).and_then(|t| t.folder) else { return };
        if !self.autogroup.untitled.get_mut(&folder).is_some_and(|tabs| tabs.remove(&id)) {
            return;
        }
        match self.naming.contains(&folder) {
            true => {
                self.autogroup.again.insert(folder);
            }
            false => self.name_group(folder, cx),
        }
    }

    fn name_by_rule(&mut self, folder: FolderId) {
        let tabs: Vec<(String, String)> = self.session.folder_tabs(folder).map(|t| (self.site(&t.url), t.title.clone())).collect();
        let tabs: Vec<(&str, &str)> = tabs.iter().map(|(s, t)| (s.as_str(), t.as_str())).collect();
        let name = group_name::by_rule(&tabs);
        let emoji = group_emoji(&name, None, false).filter(|_| self.settings.groups.emoji);
        self.session.name_auto_folder(folder, &name, emoji.map(String::from));
    }

    /// The registrable domain of `url`'s host, as Chrome sees it; empty without a host.
    fn site(&self, url: &str) -> String {
        url::Url::parse(url).ok().and_then(|u| u.host_str().map(|h| self.host.site_of(h))).unwrap_or_default()
    }
}
