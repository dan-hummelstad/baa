//! Data model + persistence (PLAN.md §4). No gpui.
//!
//! [`Session`] is the in-memory truth the UI mutates; [`Store`] loads/saves it and
//! [`Settings`] to SQLite. Times are unix seconds passed in by the caller so the
//! archive policy is testable.

pub mod dark;
mod group;
pub mod group_name;
pub mod import;
pub mod live;
mod permission;
mod settings;
mod store;
mod tolerant;

pub use dark::{DarkAuto, DarkEngine, DarkMode, DarkReader, DarkTheme};
pub use group::Entry;
pub use permission::{Permission, PermissionState};
pub use settings::{
    Account, ChromeStyle, Claude, Cookies, DevToolsDock, ExternalLinks, GroupSettings, Https, MailSettings, PageScheme, Preload,
    RemoteImages, SearchEngine, SecureDns, Settings, SidebarSide, WebPrefs, SEARCH_ENGINES,
    WEBKIT_DRM_SITES,
};
pub use live::{LiveItem, LiveSource};
pub use settings::{Env, Project};
pub use store::{ChatRecord, DownloadRecord, HistoryItem, Store, WindowFrame};

use serde::{Deserialize, Serialize};
use tolerant::{known, known_or_none};

/// Identifies a storage profile = one Chrome profile directory (PLAN.md §6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ProfileId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SpaceId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TabId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FolderId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub enum Zone {
    Pinned,
    Today,
    /// Shown at the top of every Space. The tab keeps the Space (and so the
    /// profile) it was favourited from.
    Favorite,
}

/// A collapsible container of tabs (and subfolders) in one Space: a folder in the pinned
/// section, or a group among the Today tabs (PLAN-dia.md §2.6).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Folder {
    pub id: FolderId,
    pub space: SpaceId,
    pub name: String,
    pub collapsed: bool,
    /// `None`: at the top of its section.
    #[serde(default)]
    pub parent: Option<FolderId>,
    /// Set: its tabs mirror this source (see [`Session::set_live_items`]); it holds no subfolders.
    #[serde(default, deserialize_with = "known_or_none")]
    pub live: Option<LiveSource>,
    /// Unpinned, it is a group of Today tabs and sits where its first tab sits. Saved
    /// sessions from before groups hold only pinned folders.
    #[serde(default = "pinned_by_default")]
    pub pinned: bool,
    /// A swatch index; `None` is neutral.
    #[serde(default)]
    pub color: Option<u8>,
    /// An emoji drawn in place of the folder glyph.
    #[serde(default)]
    pub icon: Option<String>,
    /// Made and named by baa: it dissolves at one tab, and baa may name it again. Any
    /// change the user makes to it clears this.
    #[serde(default)]
    pub auto: bool,
}

fn pinned_by_default() -> bool {
    true
}

impl Folder {
    /// The zone of the tabs it holds.
    pub fn zone(&self) -> Zone {
        if self.pinned {
            Zone::Pinned
        } else {
            Zone::Today
        }
    }
}

/// User-visible storage profile ("Personal", "Work"). Several Spaces may share one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub id: ProfileId,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Space {
    pub id: SpaceId,
    pub name: String,
    /// Emoji or short glyph shown in the switcher.
    pub icon: String,
    /// 0xRRGGBB theme tint; `accent_to` makes it a gradient, `accent_mid` a three-stop one.
    pub accent: u32,
    pub accent_to: Option<u32>,
    #[serde(default)]
    pub accent_mid: Option<u32>,
    #[serde(default)]
    pub mode: ThemeMode,
    pub profile: ProfileId,
    /// Incognito: never written to disk, profile comes from `WebHost::ephemeral_profile`.
    #[serde(skip)]
    pub ephemeral: bool,
    /// Overrides [`Settings::sidebar_side`] for this Space.
    pub sidebar_side: Option<SidebarSide>,
    pub active_tab: Option<TabId>,
    /// Shown while `active_tab` is one of its panes; another tab leaves it standing, as in Arc.
    /// One with a pane this build does not know (a newer baa's) loads as no split.
    #[serde(default, deserialize_with = "known_or_none")]
    pub split: Option<Split>,
    /// Left out of the JSON while it is the browser, so a session without mail is saved as
    /// it was before mail existed.
    #[serde(default, skip_serializing_if = "Showing::is_browser")]
    pub showing: Showing,
}

/// What a Space has on screen (PLAN-mail.md §5). `Mail`: the Archive is open on Mail and the
/// page area shows the mail view; closing the Archive is `Browser` again.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub enum Showing {
    #[default]
    Browser,
    Mail,
}

impl Showing {
    fn is_browser(&self) -> bool {
        *self == Showing::Browser
    }
}

impl Space {
    /// The pane the user is on: mail while the Space shows it, else the active tab. A split
    /// is on screen while this is one of its panes.
    pub fn front(&self) -> Option<Pane> {
        match self.showing {
            Showing::Mail => Some(Pane::Mail),
            Showing::Browser => self.active_tab.map(Pane::Tab),
        }
    }
}

/// How a Space's colours are shown: as picked, with light or dark ink chosen from
/// them (`Auto`), or moved into a pale (`Light`) or deep (`Dark`) band.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub enum ThemeMode {
    #[default]
    Auto,
    Light,
    Dark,
}

/// What one pane of a split holds: a live tab of the Space, saved as its bare id so a session
/// from before mail loads, or the Space's mail, saved as `"mail"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Pane {
    Mail,
    #[serde(untagged)]
    Tab(TabId),
}

impl Pane {
    pub fn tab(self) -> Option<TabId> {
        match self {
            Pane::Tab(id) => Some(id),
            Pane::Mail => None,
        }
    }
}

/// Split view: 2 to [`SPLIT_MAX`] panes of one Space side by side, left to right.
/// Never a favourite (one is copied in) and never another Space's tab.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Split {
    /// Saved as `tabs`, its name before mail: a split of tabs is then what an older baa
    /// wrote, and reads.
    #[serde(rename = "tabs")]
    pub panes: Vec<Pane>,
    /// One per pane, summing to 1.
    pub widths: Vec<f32>,
}

pub const SPLIT_MAX: usize = 4;

impl Split {
    fn even(panes: Vec<Pane>) -> Self {
        let widths = vec![1. / panes.len() as f32; panes.len()];
        Split { panes, widths }
    }

    /// Its tab panes, left to right.
    pub fn tabs(&self) -> impl Iterator<Item = TabId> + '_ {
        self.panes.iter().filter_map(|p| p.tab())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tab {
    pub id: TabId,
    pub space: SpaceId,
    pub zone: Zone,
    /// A pinned tab in a folder, or a Today tab in a group: the zone is the folder's.
    #[serde(default)]
    pub folder: Option<FolderId>,
    pub url: String,
    /// Where a pinned tab or favourite goes back to: its URL when it was pinned. None in Today.
    #[serde(default)]
    pub pinned_url: Option<String>,
    pub title: String,
    /// Favicon URL as reported by the page.
    pub favicon: Option<String>,
    /// Last time the tab was shown or left; drives auto-archive.
    pub last_active: u64,
    pub archived_at: Option<u64>,
}

impl Tab {
    /// Pinning (or favouriting) remembers where the tab is; going back to Today forgets it.
    fn set_zone(&mut self, zone: Zone) {
        self.zone = zone;
        self.pinned_url = match zone {
            Zone::Today => None,
            Zone::Pinned | Zone::Favorite => self.pinned_url.take().or_else(|| Some(self.url.clone())),
        };
    }

    /// The pinned URL of a pinned tab or favourite that has left it.
    pub fn away_from_pin(&self) -> Option<&str> {
        self.pinned_url.as_deref().filter(|home| *home != self.url)
    }
}

// ponytail: closed-tab stack is in memory only (lost at quit; the archive still has them); 25 deep.
const CLOSED_CAP: usize = 25;

/// One entry of the reopen stack (⇧⌘T).
#[derive(Debug, Clone)]
enum Closed {
    /// A tab and its index within its list when closed.
    Tab(Tab, usize),
    /// A whole folder or group: it and its subfolders (it first), its tabs in order, and its
    /// index among its siblings (pinned) or the Today entries (a group).
    Folder { folders: Vec<Folder>, tabs: Vec<Tab>, index: usize },
}
// ponytail: archive is trimmed to the newest 500; past that, old entries are gone for good.
const ARCHIVE_CAP: usize = 500;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    profiles: Vec<Profile>,
    spaces: Vec<Space>,
    /// Live tabs. Order within each list (see `same_list`) is the sidebar order.
    tabs: Vec<Tab>,
    /// In sidebar order; per Space they sit above the loose pinned tabs.
    folders: Vec<Folder>,
    /// Newest first.
    archive: Vec<Tab>,
    #[serde(skip)]
    closed: Vec<Closed>,
    active_space: Option<SpaceId>,
    /// The sidebar is collapsed (it comes out on hover) rather than docked. The window's
    /// own state, not browsing: it is saved whichever Space it was changed in.
    pub sidebar_collapsed: bool,
    last_id: u64,
}

pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl Session {
    /// First-launch session: one Space with its own profile.
    pub fn first_run() -> Self {
        let mut s = Session::default();
        let space = s.add_space("Personal", "🐑", None);
        s.active_space = Some(space);
        s
    }

    fn alloc(&mut self) -> u64 {
        // Shared counter, starting at 1, so ids never repeat across kinds or deletes:
        // a reused ProfileId could reopen a cache dir whose delete is still queued.
        self.last_id += 1;
        self.last_id
    }

    pub fn profiles(&self) -> &[Profile] {
        &self.profiles
    }

    pub fn add_profile(&mut self, name: &str) -> ProfileId {
        let id = ProfileId(self.alloc());
        self.profiles.push(Profile { id, name: name.into() });
        id
    }

    pub fn spaces(&self) -> &[Space] {
        &self.spaces
    }

    pub fn space(&self, id: SpaceId) -> Option<&Space> {
        self.spaces.iter().find(|s| s.id == id)
    }

    pub fn space_mut(&mut self, id: SpaceId) -> Option<&mut Space> {
        self.spaces.iter_mut().find(|s| s.id == id)
    }

    /// `profile: None` gives the Space a fresh profile named after it (PLAN.md §6 default).
    pub fn add_space(&mut self, name: &str, icon: &str, profile: Option<ProfileId>) -> SpaceId {
        let profile = profile.unwrap_or_else(|| self.add_profile(name));
        self.push_space(name, icon, profile, false)
    }

    /// Incognito Space on the host's in-memory profile; not persisted, its tabs never archived.
    pub fn add_ephemeral_space(&mut self, name: &str, profile: ProfileId) -> SpaceId {
        self.push_space(name, "🕶", profile, true)
    }

    fn push_space(&mut self, name: &str, icon: &str, profile: ProfileId, ephemeral: bool) -> SpaceId {
        let id = SpaceId(self.alloc());
        self.spaces.push(Space {
            id,
            name: name.into(),
            icon: icon.into(),
            accent: 0x6c9cff,
            accent_to: None,
            accent_mid: None,
            mode: ThemeMode::Auto,
            profile,
            ephemeral,
            sidebar_side: None,
            active_tab: None,
            split: None,
            showing: Showing::Browser,
        });
        id
    }

    /// Drops the Space and its live tabs. Returns the profile if no other Space uses it;
    /// the caller passes that to `WebHost::delete_profile` after closing the pages.
    pub fn remove_space(&mut self, id: SpaceId) -> Option<ProfileId> {
        let i = self.spaces.iter().position(|s| s.id == id)?;
        let space = self.spaces.remove(i);
        self.tabs.retain(|t| t.space != id);
        self.folders.retain(|f| f.space != id);
        if self.active_space == Some(id) {
            self.active_space = self.spaces.get(i.saturating_sub(1)).map(|s| s.id);
        }
        if space.ephemeral || self.spaces.iter().any(|s| s.profile == space.profile) {
            return None;
        }
        self.profiles.retain(|p| p.id != space.profile);
        Some(space.profile)
    }

    pub fn move_space(&mut self, id: SpaceId, index: usize) {
        if let Some(i) = self.spaces.iter().position(|s| s.id == id) {
            let s = self.spaces.remove(i);
            self.spaces.insert(index.min(self.spaces.len()), s);
        }
    }

    pub fn active_space(&self) -> Option<SpaceId> {
        self.active_space
    }

    pub fn set_active_space(&mut self, id: SpaceId) {
        if self.space(id).is_some() {
            self.active_space = Some(id);
        }
    }

    /// Browser or mail in `space`. An incognito Space never shows mail (PLAN-mail.md §9).
    pub fn set_showing(&mut self, space: SpaceId, showing: Showing) {
        if let Some(s) = self.space_mut(space).filter(|s| showing == Showing::Browser || !s.ephemeral) {
            s.showing = showing;
        }
    }

    /// With mail off every Space shows the browser and no split holds mail, so the shell is
    /// what it was before mail.
    pub fn forget_mail(&mut self) {
        let ids: Vec<SpaceId> = self.spaces.iter().map(|s| s.id).collect();
        for id in ids {
            self.set_showing(id, Showing::Browser);
            self.leave_split(id, Pane::Mail);
        }
    }

    pub fn tab(&self, id: TabId) -> Option<&Tab> {
        self.tabs.iter().find(|t| t.id == id)
    }

    /// For page-driven updates (url, title, favicon).
    pub fn tab_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    /// One sidebar zone of a Space, in display order, without the tabs in
    /// folders. `Zone::Favorite` lists every Space's favourites.
    pub fn tabs(&self, space: SpaceId, zone: Zone) -> impl Iterator<Item = &Tab> {
        self.tabs
            .iter()
            .filter(move |t| t.zone == zone && t.folder.is_none() && (zone == Zone::Favorite || t.space == space))
    }

    /// Every live tab of a Space, in sidebar order: folders, loose pinned, Today with its
    /// groups. Favourites are not part of any one Space.
    pub fn space_tabs(&self, space: SpaceId) -> impl Iterator<Item = &Tab> {
        let mut pinned = Vec::new();
        for f in self.subfolders(space, None).filter(|f| f.pinned) {
            self.folder_order(f.id, &mut pinned);
        }
        let pinned = pinned.into_iter().flat_map(move |f| self.folder_tabs(f)).chain(self.tabs(space, Zone::Pinned));
        let today = self.today_entries(space).into_iter().flat_map(move |e| match e {
            Entry::Tab(id) => self.tab(id).into_iter().collect::<Vec<_>>(),
            Entry::Folder(f) => {
                let mut order = Vec::new();
                self.folder_order(f, &mut order);
                order.into_iter().flat_map(|f| self.folder_tabs(f)).collect()
            }
        });
        pinned.chain(today)
    }

    /// `folder` and every folder in it, in sidebar order: a folder's subfolders sit above
    /// its own tabs.
    fn folder_order(&self, folder: FolderId, out: &mut Vec<FolderId>) {
        let Some(space) = self.folder(folder).map(|f| f.space) else { return };
        for f in self.subfolders(space, Some(folder)) {
            self.folder_order(f.id, out);
        }
        out.push(folder);
    }

    /// Every folder of a Space, subfolders included.
    pub fn folders(&self, space: SpaceId) -> impl Iterator<Item = &Folder> {
        self.folders.iter().filter(move |f| f.space == space)
    }

    /// The folders directly in `parent`, or at the top of the Space for `None`.
    pub fn subfolders(&self, space: SpaceId, parent: Option<FolderId>) -> impl Iterator<Item = &Folder> {
        self.folders.iter().filter(move |f| f.space == space && f.parent == parent)
    }

    pub fn folder(&self, id: FolderId) -> Option<&Folder> {
        self.folders.iter().find(|f| f.id == id)
    }

    pub fn folder_mut(&mut self, id: FolderId) -> Option<&mut Folder> {
        self.folders.iter_mut().find(|f| f.id == id)
    }

    pub fn folder_tabs(&self, folder: FolderId) -> impl Iterator<Item = &Tab> {
        self.tabs.iter().filter(move |t| t.folder == Some(folder))
    }

    pub fn add_folder(&mut self, space: SpaceId, name: &str) -> FolderId {
        self.push_folder(space, None, name, None)
    }

    /// `None` if `parent` is gone or live.
    pub fn add_subfolder(&mut self, parent: FolderId, name: &str) -> Option<FolderId> {
        let space = self.folder(parent).filter(|f| f.live.is_none())?.space;
        Some(self.push_folder(space, Some(parent), name, None))
    }

    /// Empty until the caller fetches the source and hands the result to [`Self::set_live_items`].
    pub fn add_live_folder(&mut self, space: SpaceId, name: &str, source: LiveSource) -> FolderId {
        self.push_folder(space, None, name, Some(source))
    }

    /// A subfolder is in its parent's section.
    fn push_folder(&mut self, space: SpaceId, parent: Option<FolderId>, name: &str, live: Option<LiveSource>) -> FolderId {
        let id = FolderId(self.alloc());
        let pinned = parent.and_then(|p| self.folder(p)).is_none_or(|p| p.pinned);
        self.folders.push(Folder {
            id,
            space,
            name: name.into(),
            collapsed: false,
            parent,
            live,
            pinned,
            color: None,
            icon: None,
            auto: false,
        });
        id
    }

    /// Its subfolders and tabs move up into its parent folder, or its section: the end of
    /// the pinned tabs, or, for a group, the place in Today where it stood.
    /// A live folder's tabs go with it.
    pub fn remove_folder(&mut self, id: FolderId) {
        let Some(i) = self.folders.iter().position(|f| f.id == id) else { return };
        let folder = self.folders.remove(i);
        if folder.live.is_some() {
            return self.drop_tabs(|t| t.folder == Some(id));
        }
        for f in self.folders.iter_mut().filter(|f| f.parent == Some(id)) {
            f.parent = folder.parent;
        }
        let tabs: Vec<TabId> = self.folder_tabs(id).map(|t| t.id).collect();
        for tab in tabs {
            if !folder.pinned {
                self.tab_mut(tab).expect("listed above").folder = folder.parent;
            } else if let Some((mut tab, _)) = self.take(tab) {
                tab.folder = folder.parent;
                self.insert(tab, usize::MAX);
            }
        }
        self.tidy_groups();
    }

    /// Makes a live folder's tabs match `items`, in order. A tab no longer listed goes,
    /// unless a Space is showing it.
    pub fn set_live_items(&mut self, folder: FolderId, items: &[LiveItem]) {
        let Some(space) = self.folder(folder).filter(|f| f.live.is_some()).map(|f| f.space) else { return };
        let shown = self.shown_tabs();
        let (mut old, rest): (Vec<Tab>, Vec<Tab>) =
            std::mem::take(&mut self.tabs).into_iter().partition(|t| t.folder == Some(folder));
        self.tabs = rest;
        for item in items {
            let tab = match old.iter().position(|t| t.url == item.url) {
                Some(i) => Tab { title: item.title.clone(), ..old.remove(i) },
                None => Tab {
                    id: TabId(self.alloc()),
                    space,
                    zone: Zone::Pinned,
                    folder: Some(folder),
                    url: item.url.clone(),
                    pinned_url: Some(item.url.clone()),
                    title: item.title.clone(),
                    favicon: None,
                    last_active: now(),
                    archived_at: None,
                },
            };
            self.tabs.push(tab);
        }
        self.tabs.extend(old.into_iter().filter(|t| shown.contains(&t.id)));
    }

    /// Drag into a folder: the tab takes the folder's Space and zone, pinned in a folder,
    /// a Today tab in a group. A live folder takes no tabs; its source decides them.
    pub fn move_to_folder(&mut self, id: TabId, folder: FolderId, index: usize) {
        let Some(f) = self.folder(folder).filter(|f| f.live.is_none()) else { return };
        let (space, zone) = (f.space, f.zone());
        let Some(tab) = self.tab(id) else { return };
        // The first tab of a new group stays where it is: the group stands there.
        let in_place = zone == Zone::Today
            && tab.space == space
            && tab.zone == Zone::Today
            && tab.folder.is_none()
            && self.folder_tabs(folder).next().is_none();
        if in_place {
            self.tab_mut(id).expect("found above").folder = Some(folder);
            return;
        }
        let Some((mut tab, _)) = self.take(id) else { return };
        let from = tab.space;
        tab.space = space;
        tab.set_zone(zone);
        tab.folder = Some(folder);
        self.insert(tab, index);
        if from != space {
            self.pick_neighbour(from, id);
        }
        self.tidy_groups();
    }

    /// Opens at the top of Today (Arc puts new tabs under the New Tab row) and activates it.
    pub fn open_tab(&mut self, space: SpaceId, url: &str, now: u64) -> TabId {
        let id = TabId(self.alloc());
        let tab = Tab {
            id,
            space,
            zone: Zone::Today,
            folder: None,
            url: url.into(),
            pinned_url: None,
            title: String::new(),
            favicon: None,
            last_active: now,
            archived_at: None,
        };
        self.insert(tab, 0);
        self.activate_tab(id, now);
        id
    }

    /// Each Arc Space becomes a new Space with its own profile, holding Arc's pinned tabs
    /// and folders (nested ones as subfolders); Arc favourites not already here become
    /// favourites of the first one. Returns how many tabs were added.
    pub fn import_arc(&mut self, arc: &import::ArcSidebar) -> usize {
        let before = self.tabs.len();
        let mut first = None;
        for sp in &arc.spaces {
            let space = self.add_space(&sp.name, sp.emoji.as_deref().unwrap_or("🐑"), None);
            first.get_or_insert(space);
            self.import_arc_items(space, None, &sp.pinned);
        }
        if let Some(space) = first.or(self.active_space) {
            for t in &arc.favorites {
                if !self.tabs(space, Zone::Favorite).any(|f| f.url == t.url) {
                    self.push_tab(space, Zone::Favorite, None, t);
                }
            }
        }
        self.tabs.len() - before
    }

    fn import_arc_items(&mut self, space: SpaceId, folder: Option<FolderId>, items: &[import::ArcItem]) {
        for item in items {
            match item {
                import::ArcItem::Tab(t) => self.push_tab(space, Zone::Pinned, folder, t),
                import::ArcItem::Folder { name, items } => {
                    let sub = self.push_folder(space, folder, name, None);
                    self.import_arc_items(space, Some(sub), items);
                }
            }
        }
    }

    /// Appends an inactive tab to the end of its list.
    fn push_tab(&mut self, space: SpaceId, zone: Zone, folder: Option<FolderId>, t: &import::ArcTab) {
        let id = TabId(self.alloc());
        let tab = Tab {
            id,
            space,
            zone,
            folder,
            url: t.url.clone(),
            pinned_url: (zone != Zone::Today).then(|| t.url.clone()),
            title: t.title.clone(),
            favicon: None,
            last_active: now(),
            archived_at: None,
        };
        self.insert(tab, usize::MAX);
    }

    /// Inserts at `index` within the tab's list, clamped to its end. A loose Today tab's
    /// index counts the Today entries, groups included.
    fn insert(&mut self, tab: Tab, index: usize) {
        let today = tab.zone == Zone::Today;
        let slots = if today && tab.folder.is_none() {
            self.today_heads(tab.space)
        } else {
            (0..self.tabs.len()).filter(|&i| same_list(&self.tabs[i], &tab)).collect()
        };
        let after_last = slots.last().map(|i| i + 1);
        let end = match (today, tab.folder) {
            (false, _) => after_last,
            // An empty group has no place yet: the top of Today.
            (true, Some(_)) => after_last.or_else(|| self.today_heads(tab.space).first().copied()),
            (true, None) => self.tabs.iter().rposition(|t| t.space == tab.space && t.zone == Zone::Today).map(|i| i + 1),
        };
        let at = slots.get(index).copied().or(end).unwrap_or(self.tabs.len());
        self.tabs.insert(at, tab);
    }

    /// Removes a live tab; returns it and its index within its list (as `insert` counts it).
    fn take(&mut self, id: TabId) -> Option<(Tab, usize)> {
        let i = self.tabs.iter().position(|t| t.id == id)?;
        let tab = &self.tabs[i];
        let index = if tab.zone == Zone::Today && tab.folder.is_none() {
            self.today_heads(tab.space).into_iter().filter(|&h| h < i).count()
        } else {
            self.tabs[..i].iter().filter(|t| same_list(t, tab)).count()
        };
        Some((self.tabs.remove(i), index))
    }

    /// Drag: reorder, change zone (pin/unpin/favourite), move to another Space,
    /// or out of a folder. A favourite keeps its own Space.
    pub fn move_tab(&mut self, id: TabId, space: SpaceId, zone: Zone, index: usize) {
        let Some((mut tab, _)) = self.take(id) else { return };
        let from = tab.space;
        let space = if zone == Zone::Favorite { from } else { space };
        tab.space = space;
        tab.set_zone(zone);
        tab.folder = None;
        self.insert(tab, index);
        if from != space {
            self.pick_neighbour(from, id);
        } else if zone == Zone::Favorite {
            self.leave_split(from, Pane::Tab(id));
        }
        self.tidy_groups();
    }

    /// Points a pinned tab or favourite back at its pinned URL and returns it to load;
    /// None when it is already there.
    pub fn return_to_pin(&mut self, id: TabId) -> Option<String> {
        let tab = self.tab_mut(id)?;
        let home = tab.away_from_pin()?.to_owned();
        tab.url = home.clone();
        Some(home)
    }

    /// ⌘D: Today → bottom of Pinned, Pinned → top of Today.
    pub fn toggle_pin(&mut self, id: TabId) {
        let Some(tab) = self.tab(id) else { return };
        let (space, zone) = (tab.space, tab.zone);
        match zone {
            Zone::Today => self.move_tab(id, space, Zone::Pinned, usize::MAX),
            Zone::Pinned => self.move_tab(id, space, Zone::Today, 0),
            Zone::Favorite => {}
        }
    }

    /// Shows a tab: makes it and its Space active, and stamps both it and the tab it
    /// replaces so a tab is never archived right after you leave it.
    /// A favourite shows in the active Space instead of switching to its own.
    pub fn activate_tab(&mut self, id: TabId, now: u64) {
        let Some(tab) = self.tab(id) else { return };
        let space = match tab.zone {
            Zone::Favorite => self.active_space.unwrap_or(tab.space),
            _ => tab.space,
        };
        let prev = self.space(space).and_then(|s| s.active_tab);
        // Stamps only grow, so two switches in the same second still order: closing goes back by them.
        let now = now.max(self.tabs.iter().map(|t| t.last_active).max().unwrap_or(0) + 1);
        for t in self.tabs.iter_mut().filter(|t| t.id == id || Some(t.id) == prev) {
            t.last_active = now;
        }
        if let Some(s) = self.space_mut(space) {
            s.active_tab = Some(id);
            s.showing = Showing::Browser;
        }
        self.active_space = Some(space);
    }

    /// If `id` (already gone from `space`) was its active tab, hand that to the tab shown
    /// before it, favourites included. A split pane hands it to the pane beside it, and
    /// when that is mail, mail comes to the front.
    fn pick_neighbour(&mut self, space: SpaceId, id: TabId) {
        let pane = self.leave_split(space, Pane::Tab(id));
        if self.space(space).and_then(|s| s.active_tab) != Some(id) {
            return;
        }
        let next = pane.and_then(Pane::tab).or_else(|| self.recent(space, id));
        if let Some(s) = self.space_mut(space) {
            s.active_tab = next;
        }
        if pane == Some(Pane::Mail) {
            self.set_showing(space, Showing::Mail);
        }
    }

    /// The tab of `space` (or favourite) shown most recently, other than `except`.
    fn recent(&self, space: SpaceId, except: TabId) -> Option<TabId> {
        self.space_tabs(space)
            .chain(self.tabs(space, Zone::Favorite))
            .filter(|t| t.id != except)
            .max_by_key(|t| t.last_active)
            .map(|t| t.id)
    }

    /// Every Space's active tab and split panes: what auto-archive and live folders leave alone.
    fn shown_tabs(&self) -> Vec<TabId> {
        let panes = self.spaces.iter().flat_map(|s| s.split.iter().flat_map(Split::tabs));
        self.spaces.iter().filter_map(|s| s.active_tab).chain(panes).collect()
    }

    /// Takes `pane` out of `space`'s split, which dissolves at one pane. Returns the pane
    /// left of it (or the new first one) to take over focus.
    fn leave_split(&mut self, space: SpaceId, pane: Pane) -> Option<Pane> {
        let s = self.space_mut(space)?;
        let split = s.split.as_mut()?;
        let i = split.panes.iter().position(|&p| p == pane)?;
        split.panes.remove(i);
        let next = split.panes.get(i.saturating_sub(1)).copied();
        *split = Split::even(std::mem::take(&mut split.panes));
        if split.panes.len() < 2 {
            s.split = None;
        }
        next
    }

    /// Puts `tab` in `space`'s split at `index` (clamped), making one with the Space's front
    /// pane (mail, or the active tab) if none is on screen, and focuses it. A favourite or
    /// pinned tab goes in as a copy opened in `space` (also when it is the active tab): a pane
    /// never belongs to another Space, and the pinned tab stays where it is in the sidebar.
    /// Returns the pane's tab; `None` for another Space's tab or a full split.
    pub fn add_to_split(&mut self, space: SpaceId, tab: TabId, index: usize, now: u64) -> Option<TabId> {
        let mut panes = match self.shown_split(space) {
            Some(split) => split.panes.clone(),
            // The old split is not on screen: the new one replaces it. A mail pane in it goes
            // as its tabs do; mail itself stays the Space's, one ⌘⇧M away.
            None => vec![match self.space(space)?.front()? {
                Pane::Tab(active) => Pane::Tab(self.pane_of(space, active, now)?),
                Pane::Mail => Pane::Mail,
            }],
        };
        let tab = self.pane_of(space, tab, now)?;
        if panes.contains(&Pane::Tab(tab)) {
            return None;
        }
        if panes.len() >= SPLIT_MAX {
            return None;
        }
        panes.insert(index.min(panes.len()), Pane::Tab(tab));
        self.space_mut(space)?.split = Some(Split::even(panes));
        self.activate_tab(tab, now);
        Some(tab)
    }

    /// The tab itself if it is a Today tab of `space`, a copy at the top of Today for a
    /// favourite or pinned tab.
    fn pane_of(&mut self, space: SpaceId, id: TabId, now: u64) -> Option<TabId> {
        let tab = self.tab(id)?.clone();
        if tab.zone == Zone::Pinned && tab.space != space {
            return None;
        }
        if tab.zone == Zone::Today {
            return (tab.space == space).then_some(id);
        }
        let copy = Tab {
            id: TabId(self.alloc()),
            space,
            zone: Zone::Today,
            folder: None,
            pinned_url: None,
            last_active: now,
            archived_at: None,
            ..tab
        };
        let copy_id = copy.id;
        self.insert(copy, 0);
        if self.space(space).is_some_and(|s| s.active_tab == Some(id)) {
            self.space_mut(space)?.active_tab = Some(copy_id);
        }
        Some(copy_id)
    }

    /// ⌃⇧=: splits the front pane with the Space's most recently shown other tab; in mail,
    /// that may be the active tab.
    pub fn split_with_recent(&mut self, space: SpaceId, now: u64) -> Option<TabId> {
        let s = self.space(space)?;
        let panes = s.split.as_ref().map_or(&[][..], |p| &p.panes[..]);
        let recent = self
            .space_tabs(space)
            .filter(|t| s.front() != Some(Pane::Tab(t.id)) && !panes.contains(&Pane::Tab(t.id)))
            .max_by_key(|t| t.last_active)?
            .id;
        self.add_to_split(space, recent, usize::MAX, now)
    }

    /// A tab pane's tab stays open, out of the split, and mail stays the Space's. Focus on the
    /// pane goes to the one beside it.
    pub fn remove_from_split(&mut self, space: SpaceId, pane: Pane) {
        let Some(front) = self.space(space).map(Space::front) else { return };
        let Some(next) = self.leave_split(space, pane).filter(|_| front == Some(pane)) else { return };
        match next {
            Pane::Mail => self.set_showing(space, Showing::Mail),
            Pane::Tab(tab) => {
                if let Some(s) = self.space_mut(space) {
                    s.active_tab = Some(tab);
                    s.showing = Showing::Browser;
                }
            }
        }
    }

    /// Seam drags; ignored unless there is one width per pane.
    pub fn set_split_widths(&mut self, space: SpaceId, widths: Vec<f32>) {
        if let Some(split) = self.space_mut(space).and_then(|s| s.split.as_mut()) {
            if split.widths.len() == widths.len() {
                split.widths = widths;
            }
        }
    }

    /// The split on screen in `space`: there is one and the front pane is one of its panes.
    pub fn shown_split(&self, space: SpaceId) -> Option<&Split> {
        let s = self.space(space)?;
        let front = s.front()?;
        s.split.as_ref().filter(|p| p.panes.contains(&front))
    }

    /// ⌘W. Pushes onto the reopen stack and, unless incognito, the archive.
    /// A favourite stays; it is only put away, like Arc's.
    pub fn close_tab(&mut self, id: TabId, now: u64) {
        if self.tab(id).is_some_and(|t| t.zone == Zone::Favorite) {
            for i in 0..self.spaces.len() {
                if self.spaces[i].active_tab == Some(id) {
                    let next = self.recent(self.spaces[i].id, id);
                    self.spaces[i].active_tab = next;
                }
            }
            return;
        }
        let Some((tab, index)) = self.take(id) else { return };
        self.pick_neighbour(tab.space, id);
        self.archive_closed(&tab, now);
        self.push_closed(Closed::Tab(tab, index));
        self.tidy_groups();
    }

    /// Into the archive, unless incognito.
    fn archive_closed(&mut self, tab: &Tab, now: u64) {
        if !self.space(tab.space).is_some_and(|s| s.ephemeral) {
            self.push_archive(Tab { archived_at: Some(now), ..tab.clone() });
        }
    }

    fn push_closed(&mut self, closed: Closed) {
        self.closed.push(closed);
        if self.closed.len() > CLOSED_CAP {
            self.closed.remove(0);
        }
    }

    /// ⌘⇧T. Back to its old Space and position; a whole folder or group comes back whole.
    /// Returns the tab it shows.
    pub fn reopen_closed(&mut self, now: u64) -> Option<TabId> {
        match self.closed.pop()? {
            Closed::Tab(tab, index) => {
                self.archive.retain(|t| t.id != tab.id);
                self.revive(tab, index, now)
            }
            Closed::Folder { folders, tabs, index } => self.revive_folder(folders, tabs, index, now),
        }
    }

    /// Puts a closed/archived tab back live and shows it; its Space, or the active one if that is gone.
    fn revive(&mut self, mut tab: Tab, index: usize, now: u64) -> Option<TabId> {
        if self.space(tab.space).is_none() {
            tab.space = self.active_space?;
        }
        match tab.folder.and_then(|f| self.folder(f)).filter(|f| f.space == tab.space) {
            Some(f) => {
                let zone = f.zone();
                tab.set_zone(zone);
            }
            None => tab.folder = None,
        }
        tab.archived_at = None;
        let id = tab.id;
        self.insert(tab, index);
        self.activate_tab(id, now);
        Some(id)
    }

    /// Newest first.
    pub fn archived(&self) -> &[Tab] {
        &self.archive
    }

    fn push_archive(&mut self, tab: Tab) {
        self.archive.insert(0, tab);
        self.archive.truncate(ARCHIVE_CAP);
    }

    /// Auto-archive (PLAN.md §3): Today tabs idle for `after_hours` move to the archive.
    /// Never touches pinned tabs, a Space's active tab, or incognito Spaces. `after_hours == 0`
    /// disables it. Returns the archived ids so the UI can drop their pages.
    pub fn archive_expired(&mut self, now: u64, after_hours: u32) -> Vec<TabId> {
        if after_hours == 0 {
            return Vec::new();
        }
        let cutoff = now.saturating_sub(u64::from(after_hours) * 3600);
        self.archive_today_where(now, |t| t.last_active < cutoff)
    }

    /// "On launch: pinned only": every Today tab but each Space's active one is archived.
    pub fn archive_today(&mut self, now: u64) -> Vec<TabId> {
        self.archive_today_where(now, |_| true)
    }

    fn archive_today_where(&mut self, now: u64, old: impl Fn(&Tab) -> bool) -> Vec<TabId> {
        let keep = self.shown_tabs();
        let ephemeral: Vec<SpaceId> = self.spaces.iter().filter(|s| s.ephemeral).map(|s| s.id).collect();
        let (expired, live): (Vec<Tab>, Vec<Tab>) = std::mem::take(&mut self.tabs).into_iter().partition(|t| {
            t.zone == Zone::Today && old(t) && !keep.contains(&t.id) && !ephemeral.contains(&t.space)
        });
        self.tabs = live;
        let ids = expired.iter().map(|t| t.id).collect();
        for t in expired {
            self.push_archive(Tab { archived_at: Some(now), ..t });
        }
        self.tidy_groups();
        ids
    }

    /// Clear Today (⇧⌘K): archives `space`'s loose Today tabs, the shown one too, except
    /// those `keep` holds (split panes, tabs Claude drives). Groups stay: Undo brings back
    /// tabs, not groups, and a group is closed whole by its own ✕. Incognito tabs are never
    /// archived, so there it does nothing. Returns the ids in sidebar order, for Undo.
    pub fn clear_today(&mut self, space: SpaceId, now: u64, keep: impl Fn(TabId) -> bool) -> Vec<TabId> {
        let Some(sp) = self.space(space).filter(|s| !s.ephemeral) else { return Vec::new() };
        // Split panes stay, whatever `keep` says: a split is put away by closing it.
        let panes: Vec<TabId> = sp.split.iter().flat_map(Split::tabs).collect();
        let (cleared, live): (Vec<Tab>, Vec<Tab>) = std::mem::take(&mut self.tabs).into_iter().partition(|t| {
            t.zone == Zone::Today && t.space == space && t.folder.is_none() && !keep(t.id) && !panes.contains(&t.id)
        });
        self.tabs = live;
        let ids: Vec<TabId> = cleared.iter().map(|t| t.id).collect();
        for t in cleared {
            self.push_archive(Tab { archived_at: Some(now), ..t });
        }
        if self.space(space).and_then(|s| s.active_tab).is_some_and(|a| ids.contains(&a)) {
            let next = self.space_tabs(space).next().map(|t| t.id);
            if let Some(s) = self.space_mut(space) {
                s.active_tab = next;
            }
        }
        ids
    }

    /// Start-up housekeeping: tabs whose page no longer exists go (`gone`), idle Today tabs
    /// are archived, and with "Pinned only" every Today tab but each Space's open one is.
    pub fn on_launch(&mut self, settings: &Settings, now: u64, gone: impl Fn(&Tab) -> bool) {
        self.drop_tabs(gone);
        self.archive_expired(now, settings.archive_after_hours);
        if !settings.restore_today {
            self.archive_today(now);
        }
    }

    /// Forgets live tabs (not archived, not reopenable) for which `gone` is true: pages that no longer exist.
    pub fn drop_tabs(&mut self, gone: impl Fn(&Tab) -> bool) {
        let ids: Vec<TabId> = self.tabs.iter().filter(|t| gone(t)).map(|t| t.id).collect();
        for id in ids {
            if let Some((tab, _)) = self.take(id) {
                self.pick_neighbour(tab.space, id);
            }
        }
        self.tidy_groups();
    }

    /// Back to the top of Today.
    pub fn restore_archived(&mut self, id: TabId, now: u64) -> Option<TabId> {
        let i = self.archive.iter().position(|t| t.id == id)?;
        let mut tab = self.archive.remove(i);
        for c in &mut self.closed {
            if let Closed::Folder { tabs, .. } = c {
                tabs.retain(|t| t.id != id);
            }
        }
        self.closed.retain(|c| match c {
            Closed::Tab(t, _) => t.id != id,
            Closed::Folder { tabs, .. } => !tabs.is_empty(),
        });
        tab.zone = Zone::Today;
        tab.folder = None;
        self.revive(tab, 0, now)
    }
}

/// Tabs share an ordered list: all favourites, or one Space's folder, loose pinned or Today tabs.
fn same_list(a: &Tab, b: &Tab) -> bool {
    a.zone == b.zone && (a.zone == Zone::Favorite || (a.space == b.space && a.folder == b.folder))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn urls(s: &Session, space: SpaceId, zone: Zone) -> Vec<String> {
        s.tabs(space, zone).map(|t| t.url.clone()).collect()
    }

    fn shown_panes(s: &Session, space: SpaceId) -> Vec<TabId> {
        s.shown_split(space).unwrap().tabs().collect()
    }

    #[test]
    fn a_pinned_tab_remembers_where_it_was_pinned_and_goes_back_there() {
        let mut s = Session::first_run();
        let sp = s.active_space().unwrap();
        let a = s.open_tab(sp, "https://a/", 0);
        assert_eq!(s.tab(a).unwrap().pinned_url, None, "Today remembers nothing");
        s.toggle_pin(a);
        s.tab_mut(a).unwrap().url = "https://a/page".into(); // the page navigates
        assert_eq!(s.tab(a).unwrap().away_from_pin(), Some("https://a/"));
        assert_eq!(s.return_to_pin(a).as_deref(), Some("https://a/"));
        assert_eq!(s.tab(a).unwrap().url, "https://a/");
        assert_eq!(s.return_to_pin(a), None, "already home: nothing to load");

        s.tab_mut(a).unwrap().url = "https://a/elsewhere".into();
        s.move_tab(a, sp, Zone::Favorite, 0);
        assert_eq!(s.tab(a).unwrap().pinned_url.as_deref(), Some("https://a/"), "pinned to favourite keeps it");
        s.toggle_pin(a); // a favourite: no-op
        s.move_tab(a, sp, Zone::Today, 0);
        assert_eq!(s.tab(a).unwrap().pinned_url, None, "unpinned forgets it");
        s.toggle_pin(a);
        assert_eq!(s.tab(a).unwrap().pinned_url.as_deref(), Some("https://a/elsewhere"), "pinned again where it is now");

        let b = s.open_tab(sp, "https://b/", 1);
        let f = s.add_folder(sp, "F");
        s.move_to_folder(b, f, 0);
        assert_eq!(s.tab(b).unwrap().pinned_url.as_deref(), Some("https://b/"), "a folder pins");
        let copy = s.pane_of(sp, b, 2).unwrap();
        assert_eq!(s.tab(copy).unwrap().pinned_url, None, "a split's Today copy is not pinned");
    }

    #[test]
    fn folders_hold_pinned_tabs_and_give_them_back() {
        let mut s = Session::first_run();
        let sp = s.active_space().unwrap();
        let a = s.open_tab(sp, "a", 0);
        let b = s.open_tab(sp, "b", 0);
        let f = s.add_folder(sp, "Reading");
        s.move_to_folder(a, f, usize::MAX);
        s.move_to_folder(b, f, 0);
        assert_eq!(s.folder_tabs(f).map(|t| t.url.as_str()).collect::<Vec<_>>(), ["b", "a"]);
        assert_eq!(s.tab(a).unwrap().zone, Zone::Pinned, "a folder pins what goes in");
        assert!(urls(&s, sp, Zone::Pinned).is_empty() && urls(&s, sp, Zone::Today).is_empty());
        assert_eq!(s.space_tabs(sp).count(), 2);
        s.move_tab(b, sp, Zone::Today, 0);
        assert_eq!(s.tab(b).unwrap().folder, None);
        s.remove_folder(f);
        assert_eq!(urls(&s, sp, Zone::Pinned), ["a"]);
    }

    #[test]
    fn favorites_show_in_every_space_and_only_put_away() {
        let mut s = Session::first_run();
        let sp = s.active_space().unwrap();
        let work = s.add_space("Work", "💼", None);
        let fav = s.open_tab(sp, "fav", 0);
        let other = s.open_tab(sp, "other", 0);
        s.move_tab(fav, work, Zone::Favorite, 0);
        assert_eq!(s.tab(fav).unwrap().space, sp, "keeps its profile's Space");
        assert_eq!(urls(&s, work, Zone::Favorite), ["fav"]);
        s.set_active_space(work);
        s.activate_tab(fav, 1);
        assert_eq!(s.active_space(), Some(work), "opens in the Space you are in");
        assert_eq!(s.space(work).unwrap().active_tab, Some(fav));
        s.close_tab(fav, 2);
        assert!(s.tab(fav).is_some());
        assert_eq!(s.space(work).unwrap().active_tab, None);
        s.activate_tab(other, 3);
        assert_eq!(s.active_space(), Some(sp));
    }

    #[test]
    fn open_order_pin_and_move() {
        let mut s = Session::first_run();
        let sp = s.active_space().unwrap();
        let a = s.open_tab(sp, "a", 0);
        let b = s.open_tab(sp, "b", 0);
        let c = s.open_tab(sp, "c", 0);
        assert_eq!(urls(&s, sp, Zone::Today), ["c", "b", "a"]);
        s.toggle_pin(a);
        s.toggle_pin(b);
        assert_eq!(urls(&s, sp, Zone::Pinned), ["a", "b"]);
        s.move_tab(b, sp, Zone::Pinned, 0);
        assert_eq!(urls(&s, sp, Zone::Pinned), ["b", "a"]);
        let work = s.add_space("Work", "💼", None);
        s.move_tab(a, work, Zone::Today, 3);
        assert_eq!(urls(&s, work, Zone::Today), ["a"]);
        assert_eq!(s.profiles().len(), 2);
        s.move_tab(c, work, Zone::Today, 0);
        assert_eq!(s.space(sp).unwrap().active_tab, Some(b), "active tab moved away; falls back to what is left");
    }

    #[test]
    fn close_and_reopen_restores_position_and_active() {
        let mut s = Session::first_run();
        let sp = s.active_space().unwrap();
        s.open_tab(sp, "a", 0);
        let b = s.open_tab(sp, "b", 0);
        s.open_tab(sp, "c", 0);
        s.activate_tab(b, 1);
        s.close_tab(b, 2);
        assert_eq!(urls(&s, sp, Zone::Today), ["c", "a"]);
        assert_eq!(s.tab(s.space(sp).unwrap().active_tab.unwrap()).unwrap().url, "c", "back to the tab shown before");
        assert_eq!(s.archived()[0].id, b);
        assert_eq!(s.reopen_closed(3), Some(b));
        assert_eq!(urls(&s, sp, Zone::Today), ["c", "b", "a"]);
        assert!(s.archived().is_empty());
        assert_eq!(s.space(sp).unwrap().active_tab, Some(b));
    }

    #[test]
    fn close_goes_back_to_previous_tab_across_zones() {
        let mut s = Session::first_run();
        let sp = s.active_space().unwrap();
        let fav = s.open_tab(sp, "fav", 0);
        s.move_tab(fav, sp, Zone::Favorite, 0);
        let pin = s.open_tab(sp, "pin", 0);
        s.toggle_pin(pin);
        let a = s.open_tab(sp, "a", 0);
        let b = s.open_tab(sp, "b", 0);
        // Same second throughout: order still comes from the switches.
        s.activate_tab(fav, 0);
        s.activate_tab(b, 0);
        s.close_tab(b, 0);
        assert_eq!(s.space(sp).unwrap().active_tab, Some(fav));
        s.activate_tab(pin, 0);
        s.activate_tab(a, 0);
        s.close_tab(a, 0);
        assert_eq!(s.space(sp).unwrap().active_tab, Some(pin));
        s.activate_tab(fav, 0);
        s.close_tab(fav, 0);
        assert_eq!(s.space(sp).unwrap().active_tab, Some(pin), "a favourite put away goes back too");
    }

    #[test]
    fn auto_archive_skips_pinned_active_and_fresh() {
        let mut s = Session::first_run();
        let sp = s.active_space().unwrap();
        let old = s.open_tab(sp, "old", 0);
        let pinned = s.open_tab(sp, "pinned", 0);
        s.toggle_pin(pinned);
        let fresh = s.open_tab(sp, "fresh", 0);
        s.activate_tab(fresh, 13 * 3600);
        let active = s.open_tab(sp, "active", 13 * 3600);
        let archived = s.archive_expired(13 * 3600, 12);
        assert_eq!(archived, [old]);
        assert!(s.tab(active).is_some() && s.tab(pinned).is_some() && s.tab(fresh).is_some());
        assert_eq!(s.restore_archived(old, 20 * 3600), Some(old));
        assert_eq!(s.tabs(sp, Zone::Today).next().unwrap().id, old);
    }

    #[test]
    fn archive_today_and_drop_tabs() {
        let mut s = Session::first_run();
        let sp = s.active_space().unwrap();
        let a = s.open_tab(sp, "https://a", 1);
        let b = s.open_tab(sp, "baa://extensions", 2);
        let c = s.open_tab(sp, "https://c", 3);
        s.drop_tabs(|t| t.url.starts_with("baa://extensions"));
        assert!(s.tab(b).is_none() && s.archived().is_empty());
        assert_eq!(s.archive_today(10), [a]);
        assert!(s.tab(c).is_some(), "the active tab stays");
    }

    #[test]
    fn clear_today_archives_the_space_and_undo_puts_it_back() {
        let mut s = Session::first_run();
        let sp = s.active_space().unwrap();
        let pinned = s.open_tab(sp, "p", 1);
        s.toggle_pin(pinned);
        let a = s.open_tab(sp, "a", 2);
        let b = s.open_tab(sp, "b", 3);
        let kept = s.open_tab(sp, "kept", 4);
        let other = s.add_space("Work", "w", None);
        let elsewhere = s.open_tab(other, "elsewhere", 5);
        s.activate_tab(b, 6);
        let ids = s.clear_today(sp, 7, |id| id == kept);
        assert_eq!(ids, [b, a], "sidebar order, the shown tab too");
        assert_eq!(urls(&s, sp, Zone::Today), ["kept"]);
        assert!(s.tab(pinned).is_some() && s.tab(elsewhere).is_some());
        assert_eq!(s.space(sp).unwrap().active_tab, Some(pinned), "falls back to what is left");
        assert!(s.archived().iter().all(|t| t.archived_at == Some(7)));
        for id in ids.iter().rev() {
            s.restore_archived(*id, 8);
        }
        assert_eq!(urls(&s, sp, Zone::Today), ["b", "a", "kept"], "back on top, in their order");
        assert!(s.archived().is_empty());
        s.activate_tab(b, 9);
        s.add_to_split(sp, a, usize::MAX, 9);
        assert_eq!(s.clear_today(sp, 10, |_| false), [kept], "split panes stay");
        assert_eq!(shown_panes(&s, sp), [b, a]);
    }

    #[test]
    fn clear_today_never_archives_incognito() {
        let mut s = Session::first_run();
        let incog = s.add_ephemeral_space("Incognito", ProfileId(u64::MAX));
        let t = s.open_tab(incog, "https://secret", 1);
        assert!(s.clear_today(incog, 2, |_| false).is_empty());
        assert!(s.tab(t).is_some() && s.archived().is_empty());
    }

    #[test]
    fn import_arc_adds_spaces_folders_and_new_favorites() {
        use import::{ArcItem, ArcSidebar, ArcSpace, ArcTab};
        let t = |u: &str| ArcTab { url: u.into(), title: u.to_uppercase() };
        let mut s = Session::first_run();
        let home = s.active_space().unwrap();
        let fav = s.open_tab(home, "https://fav", 0);
        s.move_tab(fav, home, Zone::Favorite, 0);
        let arc = ArcSidebar {
            spaces: vec![
                ArcSpace {
                    name: "Work".into(),
                    emoji: Some("🐦".into()),
                    pinned: vec![
                        ArcItem::Tab(t("https://a")),
                        ArcItem::Folder {
                            name: "Docs".into(),
                            items: vec![
                                ArcItem::Tab(t("https://b")),
                                ArcItem::Folder { name: "Specs".into(), items: vec![ArcItem::Tab(t("https://d"))] },
                                ArcItem::Tab(t("https://c")),
                            ],
                        },
                    ],
                },
                ArcSpace { name: "Dev".into(), emoji: None, pinned: vec![] },
            ],
            favorites: vec![t("https://fav"), t("https://new")],
        };
        assert_eq!(s.import_arc(&arc), 5);
        let work = s.spaces()[1].clone();
        assert_eq!((work.name.as_str(), work.icon.as_str()), ("Work", "🐦"));
        assert_eq!(s.spaces().len(), 3);
        assert_eq!(s.profiles().len(), 3, "each imported Space gets its own profile");
        assert_eq!(urls(&s, work.id, Zone::Pinned), ["https://a"]);
        assert_eq!(s.tabs(work.id, Zone::Pinned).next().unwrap().title, "HTTPS://A");
        let folder = s.folders(work.id).next().unwrap();
        assert_eq!(folder.name, "Docs");
        assert_eq!(s.folder_tabs(folder.id).map(|t| t.url.as_str()).collect::<Vec<_>>(), ["https://b", "https://c"]);
        let specs = s.subfolders(work.id, Some(folder.id)).next().unwrap();
        assert_eq!(specs.name, "Specs");
        assert_eq!(s.folder_tabs(specs.id).map(|t| t.url.as_str()).collect::<Vec<_>>(), ["https://d"]);
        assert_eq!(s.subfolders(work.id, None).count(), 1, "Specs is not top level");
        assert_eq!(urls(&s, home, Zone::Favorite), ["https://fav", "https://new"]);
        assert_eq!(s.active_space(), Some(home), "importing does not switch Space");
    }

    #[test]
    fn subfolders_nest_and_hand_back_to_their_parent() {
        let mut s = Session::first_run();
        let sp = s.active_space().unwrap();
        let (a, b) = (s.open_tab(sp, "a", 0), s.open_tab(sp, "b", 0));
        let top = s.add_folder(sp, "Top");
        let sub = s.add_subfolder(top, "Sub").unwrap();
        let deep = s.add_subfolder(sub, "Deep").unwrap();
        s.move_to_folder(a, top, 0);
        s.move_to_folder(b, sub, 0);
        let order: Vec<_> = s.space_tabs(sp).map(|t| t.url.as_str()).collect();
        assert_eq!(order, ["b", "a"], "a folder's subfolders sit above its own tabs");
        s.remove_folder(sub);
        assert_eq!(s.tab(b).unwrap().folder, Some(top));
        assert_eq!(s.folder(deep).unwrap().parent, Some(top));
    }

    #[test]
    fn live_folders_follow_their_source() {
        let mut s = Session::first_run();
        let sp = s.active_space().unwrap();
        let src = LiveSource::Feed { url: "https://f".into() };
        let f = s.add_live_folder(sp, "Feed", src);
        let item = |u: &str| LiveItem { url: u.into(), title: u.to_uppercase() };
        s.set_live_items(f, &[item("1"), item("2")]);
        let ids: Vec<TabId> = s.folder_tabs(f).map(|t| t.id).collect();
        s.activate_tab(ids[0], 0);
        s.set_live_items(f, &[item("3"), item("2")]);
        let got: Vec<_> = s.folder_tabs(f).map(|t| (t.url.as_str(), t.id)).collect();
        assert_eq!(got[..2], [("3", got[0].1), ("2", ids[1])], "kept items keep their tab");
        assert_eq!(got[2], ("1", ids[0]), "the open tab stays until you leave it");
        let other = s.open_tab(sp, "x", 0);
        s.move_to_folder(other, f, 0);
        assert_eq!(s.tab(other).unwrap().folder, None, "a live folder takes no tabs");
        assert_eq!(s.add_subfolder(f, "no"), None);
        s.remove_folder(f);
        assert_eq!(s.space_tabs(sp).count(), 1, "its tabs go with it");
    }

    #[test]
    fn split_keeps_focus_on_a_pane_and_dissolves_at_one() {
        let mut s = Session::first_run();
        let sp = s.active_space().unwrap();
        let a = s.open_tab(sp, "a", 1);
        let b = s.open_tab(sp, "b", 2);
        let c = s.open_tab(sp, "c", 3);
        assert_eq!(s.split_with_recent(sp, 4), Some(b), "the most recent other tab");
        assert_eq!((shown_panes(&s, sp), s.shown_split(sp).unwrap().widths.clone()), (vec![c, b], vec![0.5, 0.5]));
        assert_eq!(s.space(sp).unwrap().active_tab, Some(b));
        assert_eq!(s.add_to_split(sp, a, 0, 5), Some(a));
        assert_eq!(shown_panes(&s, sp), [a, c, b]);
        assert_eq!(s.add_to_split(sp, a, 0, 5), None, "already a pane");
        s.close_tab(a, 6);
        assert_eq!(s.space(sp).unwrap().active_tab, Some(c), "the pane beside it takes focus, not a sidebar neighbour");
        assert_eq!(shown_panes(&s, sp), [c, b]);
        let d = s.open_tab(sp, "d", 7);
        assert!(s.shown_split(sp).is_none(), "another tab leaves the split standing, off screen");
        assert!(s.space(sp).unwrap().split.is_some());
        assert_eq!(s.archive_today(8), Vec::<TabId>::new(), "panes and the active tab are kept");
        s.activate_tab(b, 9);
        assert!(s.shown_split(sp).is_some());
        let work = s.add_space("Work", "💼", None);
        s.move_tab(b, work, Zone::Today, 0);
        assert!(s.space(sp).unwrap().split.is_none(), "a split of one dissolves");
        assert_eq!(s.space(sp).unwrap().active_tab, Some(c));
        assert_eq!(s.add_to_split(sp, b, 0, 10), None, "no panes from another Space");
        assert!(s.tab(d).is_some());
    }

    #[test]
    fn split_takes_a_favourite_as_a_copy_and_drops_gone_panes() {
        let mut s = Session::first_run();
        let sp = s.active_space().unwrap();
        let fav = s.open_tab(sp, "fav", 0);
        s.move_tab(fav, sp, Zone::Favorite, 0);
        let a = s.open_tab(sp, "a", 1);
        let copy = s.add_to_split(sp, fav, usize::MAX, 2).unwrap();
        assert_ne!(copy, fav);
        assert_eq!((s.tab(copy).unwrap().url.as_str(), s.tab(copy).unwrap().zone), ("fav", Zone::Today));
        assert_eq!(shown_panes(&s, sp), [a, copy]);
        s.set_split_widths(sp, vec![0.3, 0.7]);
        s.set_split_widths(sp, vec![1.]);
        assert_eq!(s.shown_split(sp).unwrap().widths, [0.3, 0.7]);
        s.remove_from_split(sp, Pane::Tab(copy));
        assert!(s.space(sp).unwrap().split.is_none());
        assert_eq!(s.space(sp).unwrap().active_tab, Some(a));
        assert!(s.tab(copy).is_some(), "out of the split, still open");
        s.add_to_split(sp, copy, 0, 3);
        s.drop_tabs(|t| t.id == a);
        assert!(s.space(sp).unwrap().split.is_none());
        assert_eq!(s.space(sp).unwrap().active_tab, Some(copy));
        s.add_to_split(sp, fav, 0, 4);
        let pane = shown_panes(&s, sp)[1];
        s.move_tab(pane, sp, Zone::Favorite, 0);
        assert!(s.space(sp).unwrap().split.is_none(), "a pane made a favourite leaves the split");
    }

    #[test]
    fn split_takes_a_pinned_tab_as_a_copy() {
        let mut s = Session::first_run();
        let sp = s.active_space().unwrap();
        let pin = s.open_tab(sp, "pin", 0);
        s.move_tab(pin, sp, Zone::Pinned, 0);
        let a = s.open_tab(sp, "a", 1);
        let copy = s.add_to_split(sp, pin, usize::MAX, 2).unwrap();
        assert_ne!(copy, pin);
        assert_eq!((s.tab(copy).unwrap().url.as_str(), s.tab(copy).unwrap().zone), ("pin", Zone::Today));
        assert_eq!(s.tab(pin).unwrap().zone, Zone::Pinned, "the pinned tab stays pinned");
        assert_eq!(shown_panes(&s, sp), [a, copy]);
        // The active pinned tab as the split's first pane is copied too.
        s.remove_from_split(sp, Pane::Tab(copy));
        s.activate_tab(pin, 3);
        assert_eq!(s.add_to_split(sp, a, usize::MAX, 4), Some(a));
        let first = shown_panes(&s, sp)[0];
        assert_ne!(first, pin);
        assert_eq!(shown_panes(&s, sp), [first, a]);
        assert_eq!(s.tab(pin).unwrap().zone, Zone::Pinned);
    }

    fn panes(s: &Session, space: SpaceId) -> Vec<Pane> {
        s.shown_split(space).map(|p| p.panes.clone()).unwrap_or_default()
    }

    #[test]
    fn a_split_with_mail_shows_while_mail_or_one_of_its_tabs_is_in_front() {
        let mut s = Session::first_run();
        let sp = s.active_space().unwrap();
        let a = s.open_tab(sp, "a", 1);
        let b = s.open_tab(sp, "b", 2);
        // Opening b stamped a too; shown again, b is the most recent alone.
        s.activate_tab(b, 3);
        s.set_showing(sp, Showing::Mail);
        assert_eq!(s.space(sp).unwrap().front(), Some(Pane::Mail));
        assert_eq!(s.split_with_recent(sp, 3), Some(b), "in mail, the active tab is the most recent other one");
        assert_eq!(panes(&s, sp), [Pane::Mail, Pane::Tab(b)]);
        assert_eq!(s.space(sp).unwrap().front(), Some(Pane::Tab(b)), "the new pane has focus");
        s.set_showing(sp, Showing::Mail);
        assert_eq!(panes(&s, sp), [Pane::Mail, Pane::Tab(b)], "mail in front shows its split");
        s.activate_tab(a, 4);
        assert_eq!(s.space(sp).unwrap().showing, Showing::Browser, "showing a tab leaves mail");
        assert!(s.shown_split(sp).is_none(), "a tab outside the split leaves it standing, off screen");
        s.set_showing(sp, Showing::Mail);
        assert_eq!(panes(&s, sp), [Pane::Mail, Pane::Tab(b)]);
        assert_eq!(s.space(sp).unwrap().active_tab, Some(a), "mail keeps the tab to come back to");
    }

    #[test]
    fn a_tab_leaving_a_split_beside_mail_hands_focus_to_mail() {
        let mut s = Session::first_run();
        let sp = s.active_space().unwrap();
        let a = s.open_tab(sp, "a", 1);
        let b = s.open_tab(sp, "b", 2);
        s.set_showing(sp, Showing::Mail);
        s.add_to_split(sp, b, usize::MAX, 3);
        s.close_tab(b, 4);
        assert!(s.space(sp).unwrap().split.is_none(), "mail alone is no split");
        assert_eq!(s.space(sp).unwrap().front(), Some(Pane::Mail), "the pane beside it was mail");
        assert_eq!(s.space(sp).unwrap().active_tab, Some(a), "a tab to come back to");

        // Out of the split by its ×, with mail beside it: the tab stays open, mail has focus.
        s.add_to_split(sp, a, usize::MAX, 5);
        s.remove_from_split(sp, Pane::Tab(a));
        assert_eq!((s.space(sp).unwrap().front(), s.tab(a).is_some()), (Some(Pane::Mail), true));
        assert!(s.space(sp).unwrap().split.is_none());
    }

    #[test]
    fn mail_counts_as_a_pane_and_is_one_at_most() {
        let mut s = Session::first_run();
        let sp = s.active_space().unwrap();
        let tabs: Vec<TabId> = (1..=4).map(|i| s.open_tab(sp, "t", i)).collect();
        s.set_showing(sp, Showing::Mail);
        for &t in &tabs[..SPLIT_MAX - 1] {
            assert_eq!(s.add_to_split(sp, t, usize::MAX, 5), Some(t));
            s.set_showing(sp, Showing::Mail);
        }
        assert_eq!(panes(&s, sp).len(), SPLIT_MAX);
        assert_eq!(s.add_to_split(sp, tabs[3], usize::MAX, 6), None, "mail and three tabs fill it");
        assert_eq!(panes(&s, sp).iter().filter(|p| **p == Pane::Mail).count(), 1);
        for &t in &tabs[..SPLIT_MAX - 2] {
            s.remove_from_split(sp, Pane::Tab(t));
        }
        assert_eq!(panes(&s, sp), [Pane::Mail, Pane::Tab(tabs[2])]);
        s.remove_from_split(sp, Pane::Tab(tabs[2]));
        assert!(s.space(sp).unwrap().split.is_none(), "dissolves at one pane, mail too");
    }

    #[test]
    fn a_split_off_screen_with_mail_is_replaced_and_mail_stays_the_spaces() {
        let mut s = Session::first_run();
        let sp = s.active_space().unwrap();
        let a = s.open_tab(sp, "a", 1);
        let b = s.open_tab(sp, "b", 2);
        let c = s.open_tab(sp, "c", 3);
        s.set_showing(sp, Showing::Mail);
        s.add_to_split(sp, b, usize::MAX, 4);
        s.activate_tab(a, 5);
        assert_eq!(s.add_to_split(sp, c, usize::MAX, 6), Some(c));
        assert_eq!(panes(&s, sp), [Pane::Tab(a), Pane::Tab(c)], "made from the tab in front");
        s.set_showing(sp, Showing::Mail);
        assert_eq!(s.space(sp).unwrap().front(), Some(Pane::Mail), "mail is still there, on its own");
        assert!(s.shown_split(sp).is_none());
    }

    #[test]
    fn taking_mail_out_of_a_split_focuses_the_pane_beside_it() {
        let mut s = Session::first_run();
        let sp = s.active_space().unwrap();
        let a = s.open_tab(sp, "a", 1);
        let b = s.open_tab(sp, "b", 2);
        s.set_showing(sp, Showing::Mail);
        s.add_to_split(sp, b, 0, 3);
        s.add_to_split(sp, a, 0, 4);
        s.set_showing(sp, Showing::Mail);
        assert_eq!(panes(&s, sp), [Pane::Tab(a), Pane::Tab(b), Pane::Mail]);
        s.remove_from_split(sp, Pane::Mail);
        assert_eq!(s.space(sp).unwrap().front(), Some(Pane::Tab(b)));
        assert_eq!(panes(&s, sp), [Pane::Tab(a), Pane::Tab(b)]);
    }

    #[test]
    fn an_incognito_space_never_shows_mail_and_mail_off_forgets_it() {
        let mut s = Session::first_run();
        let sp = s.active_space().unwrap();
        let private = s.add_ephemeral_space("Incognito", ProfileId(99));
        s.open_tab(private, "a", 1);
        s.set_showing(private, Showing::Mail);
        assert_eq!(s.space(private).unwrap().showing, Showing::Browser);

        s.open_tab(sp, "a", 1);
        let b = s.open_tab(sp, "b", 2);
        s.set_showing(sp, Showing::Mail);
        s.add_to_split(sp, b, usize::MAX, 3);
        s.set_showing(sp, Showing::Mail);
        s.forget_mail();
        assert_eq!(s.space(sp).unwrap().showing, Showing::Browser);
        assert!(s.space(sp).unwrap().split.is_none());
        assert_eq!(s.space(sp).unwrap().active_tab, Some(b));
    }

    #[test]
    fn mail_in_front_and_in_a_split_survive_a_save_and_load() {
        let mut s = Session::first_run();
        let sp = s.active_space().unwrap();
        let b = s.open_tab(sp, "b", 1);
        s.set_showing(sp, Showing::Mail);
        s.add_to_split(sp, b, usize::MAX, 2);
        s.set_showing(sp, Showing::Mail);
        let json = serde_json::to_string(&s).unwrap();
        let back: Session = serde_json::from_str(&json).unwrap();
        assert_eq!(back.space(sp), s.space(sp));
        assert_eq!(panes(&back, sp), [Pane::Mail, Pane::Tab(b)]);
    }

    #[test]
    fn remove_space_returns_orphaned_profile_only() {
        let mut s = Session::first_run();
        let personal = s.active_space().unwrap();
        let profile = s.space(personal).unwrap().profile;
        let shared = s.add_space("Side", "x", Some(profile));
        let incog = s.add_ephemeral_space("Incognito", ProfileId(u64::MAX));
        assert_eq!(s.remove_space(incog), None);
        assert_eq!(s.remove_space(shared), None);
        assert_eq!(s.remove_space(personal), Some(profile));
        assert!(s.profiles().is_empty());
    }
}
