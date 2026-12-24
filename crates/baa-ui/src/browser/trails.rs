//! What goes into the trails (baa-model's `store/trails.rs`): where you are, tab by tab. A trail
//! is where *you* went, so a page in a background tab, or in a window you are not in, is no step.

use super::*;
use baa_model::{How, Step, Visit};

/// A tab you only pass on the way to another (⌃⇥) is not a step.
const SETTLE: i64 = 3;
/// Chrome's back/forward list is full at 50: from there a new page keeps the last one's place.
const LAST_ENTRY: usize = 49;

#[derive(Default)]
pub(crate) struct Walk {
    here: Option<Here>,
    /// The visit whose link opened each tab.
    openers: HashMap<TabId, i64>,
    /// Tabs baa was told to load an address in.
    typed: HashSet<TabId>,
    /// Each tab's place in its back/forward list when its address last changed.
    entries: HashMap<TabId, usize>,
    /// The page each running download came from.
    downloads: HashMap<u64, Visit>,
    /// The visit made last in this window: where the live trail ends.
    pub(crate) last: Option<i64>,
    #[cfg(test)]
    pub(crate) later: i64,
}

#[derive(Clone, Copy)]
struct Here {
    tab: TabId,
    since: i64,
    /// `None` until it counts as a step.
    visit: Option<i64>,
}

impl<H: WebHost> Browser<H> {
    fn walk_now(&self) -> i64 {
        #[cfg(test)]
        return now() as i64 + self.walk.later;
        #[cfg(not(test))]
        return now() as i64;
    }

    /// Where steps go. None in an incognito window, which has no store, and while paused.
    pub(crate) fn walk_store(&self) -> Option<std::rc::Rc<Store>> {
        self.store.clone().filter(|_| !self.private && !self.settings.trails_paused)
    }

    /// The tab in front, if a trail may name it: not one in an incognito Space.
    fn walk_tab(&self) -> Option<TabId> {
        self.walk_store()?;
        let space = self.active_space().filter(|s| !s.ephemeral)?;
        space.active_tab
    }

    /// You are on the active tab from now on, or on none (`away`: another window, or another app;
    /// a map in place of the page).
    pub(crate) fn walk_to_tab(&mut self, away: bool, cx: &mut Context<Self>) {
        let tab = self.walk_tab().filter(|_| !away && self.trails.map.is_none());
        if self.walk.here.map(|h| h.tab) == tab {
            return;
        }
        self.walk_pause();
        self.walk.here = tab.map(|tab| Here { tab, since: self.walk_now(), visit: None });
        if tab.is_some() {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(std::time::Duration::from_secs(SETTLE as u64)).await;
                this.update(cx, |this, cx| {
                    if this.walk.here.is_some_and(|h| Some(h.tab) == tab && h.visit.is_none()) {
                        this.walk_settle(false);
                        this.trails_changed(cx);
                    }
                })
                .ok();
            })
            .detach();
        }
    }

    /// Counts the time on this page so far; you may stay on it.
    pub(crate) fn walk_pause(&mut self) {
        self.walk_settle(false);
        let now = self.walk_now();
        let Some(here) = &mut self.walk.here else { return };
        let secs = now - std::mem::replace(&mut here.since, now);
        let (Some(visit), Some(store)) = (here.visit, self.store.clone()) else { return };
        if let Err(e) = store.stay(visit, secs) {
            log::error!("recording a trail: {e}");
        }
    }

    /// Makes the tab you are on a step, once you have been there a moment (`at_once`: now,
    /// because you did something on it).
    fn walk_settle(&mut self, at_once: bool) {
        let Some(here) = self.walk.here.filter(|h| h.visit.is_none() && (at_once || self.walk_now() - h.since >= SETTLE)) else { return };
        let Some(tab) = self.session.tab(here.tab) else { return };
        let title = if self.stale_titles.contains(&tab.id) { String::new() } else { tab.title.clone() };
        let (url, icon) = (tab.url.clone(), tab.favicon.clone().unwrap_or_default());
        self.walk_step(&url, &title, &icon, false, false, here.since);
    }

    fn walk_step(&mut self, url: &str, title: &str, icon: &str, in_place: bool, back: bool, at: i64) {
        let (Some(store), Some(here)) = (self.walk_store(), self.walk.here) else { return };
        let Some(space) = self.session.tab(here.tab).map(|t| t.space) else { return };
        let step = Step {
            tab: here.tab,
            space,
            url,
            title,
            icon,
            at,
            opener: self.walk.openers.remove(&here.tab),
            typed: self.walk.typed.remove(&here.tab),
            in_place,
            back,
        };
        match store.trail_step(&step) {
            Ok(visit) => {
                self.walk.here = Some(Here { visit, ..here });
                self.walk.last = visit.or(self.walk.last);
            }
            Err(e) => log::error!("recording a trail: {e}"),
        }
    }

    /// `tab`'s address changed to `url`.
    pub(super) fn walk_moved(&mut self, tab: TabId, old: &str, url: &str, cx: &mut Context<Self>) {
        let (entry, forward) = self.pages.get(&tab).map_or((None, false), |(page, _)| {
            let page = page.read(cx);
            let (entries, at) = page.history();
            ((!entries.is_empty()).then_some(at), page.can_go_forward())
        });
        let same_entry = entry.is_some() && entry == self.walk.entries.get(&tab).copied() && entry < Some(LAST_ENTRY);
        if let Some(entry) = entry {
            self.walk.entries.insert(tab, entry);
        }
        if self.walk.here.is_none_or(|h| h.tab != tab) {
            return;
        }
        // Back on a tab you had left: the page it showed is a step before this one.
        let been = self.store.as_ref().is_some_and(|s| matches!(s.last_visit(tab), Ok(Some(_))));
        if been && self.walk.here.is_some_and(|h| h.visit.is_none()) {
            let (typed, now) = (self.walk.typed.remove(&tab), self.walk_now());
            self.walk_step(old, "", "", false, false, now);
            if typed {
                self.walk.typed.insert(tab);
            }
        }
        self.walk_pause();
        let in_place = same_entry && !forward && !self.walk.typed.contains(&tab);
        let now = self.walk_now();
        self.walk_step(url, "", "", in_place, forward, now);
        self.trails_changed(cx);
    }

    /// The page's title or icon arrived.
    pub(super) fn walk_described(&mut self, tab: TabId, title: &str, icon: &str, cx: &mut Context<Self>) {
        let (Some(visit), Some(store)) = (self.walk.here.filter(|h| h.tab == tab).and_then(|h| h.visit), self.walk_store()) else { return };
        match store.describe_visit(visit, title, icon) {
            Ok(true) => self.trails_changed(cx),
            Ok(false) => {}
            Err(e) => log::error!("recording a trail: {e}"),
        }
    }

    /// The next address of `tab` is one the user typed or picked.
    pub(super) fn walk_typed(&mut self, tab: TabId) {
        self.walk.typed.insert(tab);
    }

    /// The visit `tab` is on, for what comes from its page.
    pub(crate) fn walk_visit(&mut self, tab: TabId) -> Option<Visit> {
        let store = self.walk_store()?;
        let incognito = |t: &Tab| self.session.space(t.space).is_none_or(|s| s.ephemeral);
        if self.session.tab(tab).is_some_and(incognito) {
            return None;
        }
        if self.walk.here.is_some_and(|h| h.tab == tab) {
            self.walk_settle(true);
        }
        store.last_visit(tab).ok().flatten()
    }

    pub(super) fn walk_opened(&mut self, from: Option<Visit>, tab: Option<TabId>) {
        if let (Some(from), Some(tab)) = (from, tab) {
            self.walk.openers.insert(tab, from.id);
        }
    }

    pub(super) fn walk_closed(&mut self, tabs: &[TabId], cx: &mut Context<Self>) {
        let mut told = false;
        for tab in tabs {
            self.walk.openers.remove(tab);
            self.walk.typed.remove(tab);
            self.walk.entries.remove(tab);
            let Some(from) = self.walk_visit(*tab) else { continue };
            self.walk_event(&from, How::Closed, "");
            told = true;
        }
        if told {
            self.trails_changed(cx);
        }
    }

    fn walk_event(&mut self, from: &Visit, how: How, name: &str) {
        let Some(store) = self.walk_store() else { return };
        if let Err(e) = store.trail_event(from, how, name, self.walk_now()) {
            log::error!("recording a trail: {e}");
        }
    }

    /// `tab`'s page started the newest download.
    pub(super) fn walk_download(&mut self, tab: TabId, cx: &mut Context<Self>) {
        let Some(download) = self.host.downloads().read(cx).items.last().filter(|d| !d.ephemeral).cloned() else { return };
        let Some(from) = self.walk_visit(tab) else { return };
        self.walk.downloads.insert(download.id, from);
        self.walk_downloaded(&download, cx);
    }

    /// Never called for an incognito download.
    pub(crate) fn walk_downloaded(&mut self, d: &baa_web::Download, cx: &mut Context<Self>) {
        if d.state != baa_web::DownloadState::Complete {
            return;
        }
        if let Some(from) = self.walk.downloads.remove(&d.id) {
            self.walk_event(&from, How::Download, &crate::library::file_name(&d.path));
            self.trails_changed(cx);
        }
    }
}
