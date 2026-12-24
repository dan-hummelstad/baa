//! Root window view. Owns the `Session` (baa-model is the source of truth for
//! spaces/tabs), the live pages, and every §8 action handler.

use crate::library::shelf::Source;
use crate::theme::r;
use std::{
    collections::{HashMap, HashSet},
    time::Instant,
};

use baa_model::{now, DevToolsDock, DownloadRecord, FolderId, PageScheme, Session, SidebarSide, Space, SpaceId, Store, Tab, TabId, Zone};
use baa_web::{PageEvent, PageHandle, WebHost};
use gpui::{
    anchored, deferred, div, linear_color_stop, linear_gradient, point, prelude::*, px,
    relative, rgb, AnyElement, AnyWindowHandle, WindowHandle, BoxShadow, Context, Entity,
    Animation, AnimationExt, Div, ElementId, Transformation, FocusHandle, Hsla, KeyDownEvent, MouseButton, Pixels, Point, Rgba,
    SharedString, Stateful, Subscription, Window, WindowAppearance,
};

use crate::{
    actions::*,
    command_bar::{self, Bar, Mode},
    icons::icon,
    input::{self, Key, TextField},
    lil_baa::LilBaa,
    motion::{self, Feel, Motion, Spring},
    onboarding::Onboarding,
    theme::{fade, lerp_oklch, mid_of, mix, space_gradient, surface, Stops, Theme},
};

mod peek;
pub(crate) mod autogroup;
pub(crate) mod windows;
mod nav;
mod swipe;
mod toss;
pub(crate) mod trails;
pub(crate) mod menus;
mod spaces;
mod actions;
mod page_area;
mod hover;
pub(crate) mod ext_actions;
mod header;
mod glow;
mod top_color;
mod groups;
mod live;
mod page_state;
mod shared_extensions;
mod shared_accounts;
#[cfg(test)]
mod tests_shared_accounts;
mod media;
#[cfg(test)]
mod tests_media;
mod dev;
pub(crate) use dev::PHONE_W;
pub(crate) use shared_extensions::InstallTarget;
#[cfg(test)]
mod tests_shared_extensions;
#[cfg(test)]
mod tests_live;
#[cfg(test)]
mod tests_toss;
#[cfg(test)]
mod tests_m3_page;
pub(crate) use header::{AddressGeometry, Tip, FIELD_RADIUS};
pub(crate) use header::clean_title;
#[cfg(test)]
pub(crate) use header::{address_parts, AddressState};
#[cfg(test)]
pub(crate) use top_color::{parse_colour, SCRIPT as TOP_COLOR_SCRIPT};
pub(crate) use nav::HistoryMenu;
pub(crate) use peek::{PeekPage, Shown};

/// Arc's sidebar width.
pub(crate) const SIDEBAR_WIDTH: f32 = 228.0;
/// The row above the page (URL, extensions), and the sidebar's traffic lights row.
pub(crate) const HEADER_H: f32 = INSET + BAR_H;
/// The bar at the top of the page's card (Dia's 41), under an inset as wide as the card's others.
pub(crate) const BAR_H: f32 = 41.0;
/// The traffic lights' top (they are 14 tall), centred on the bar's middle; the windows launch them there.
pub(crate) const LIGHTS_TOP: f32 = INSET + (BAR_H - 14.) / 2.;
/// Gap between the window edge and the page card (and the floating sidebar).
pub(crate) const INSET: f32 = 6.0;
/// The page card's corner radius; the native page view is rounded to match.
pub(crate) const PAGE_RADIUS: f32 = 10.0;
const PEEK_RADIUS: f32 = 12.0;
/// Collapsed sidebar (Arc): hot zone at the window edge, and how long the
/// revealed card lingers after the pointer leaves: about the moment it does,
/// with a frame or two of grace for crossing from the edge onto the card.
const REVEAL_EDGE: f32 = 8.0;
/// The same for a drag, which is asked about only a few times on its way: a quick one would
/// pass over the pointer's zone.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const REVEAL_DRAG_EDGE: f32 = 20.0;
/// How far past the revealed card the pointer may stray before it closes.
const REVEAL_SLACK: f32 = 24.0;
const REVEAL_LINGER: std::time::Duration = std::time::Duration::from_millis(40);
/// Chrome's zoom ladder, as factors (`PageHandle::set_zoom` takes 1.0 = 100%).
const ZOOM_LEVELS: [f64; 15] = [
    0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0,
];
/// Space gradients (top, bottom): the swatch row of Arc's theme editor, left to right;
/// bottom is the swatch, top is it 40% toward white.
pub(crate) const PALETTE: [(u32, u32); 9] = [
    (0xF6F0ED, 0xF0E6E1), // cream
    (0xF1C4D7, 0xE79CBC), // pink
    (0xC4A9C0, 0x9C7096), // purple
    (0xECA1A6, 0xE0636B), // red
    (0xF5B99E, 0xEF8B5E), // orange
    (0xF7E5A7, 0xF1D46C), // yellow
    (0xABEEC4, 0x73E39D), // green
    (0xAFD3E8, 0x7AB6D8), // blue
    (0x5F5F7F, 0x34344A), // slate, the dark one
];
const ICONS: [&str; 7] = ["🐑", "🌿", "🔥", "🌊", "⭐", "🍋", "🪐"];
const INCOGNITO: (u32, u32) = (0x4A4856, 0x2A2932);

type MenuAction<H> = Box<dyn Fn(&mut Browser<H>, &mut Window, &mut Context<Browser<H>>)>;
/// What a toast's button does: Undo after a destructive action. It runs once.
pub(crate) type ToastAction<H> = (SharedString, Box<dyn FnOnce(&mut Browser<H>, &mut Window, &mut Context<Browser<H>>)>);

#[derive(Clone)]
pub(crate) enum MenuKind {
    /// Right-clicks in the sidebar.
    Tab(TabId),
    /// A finished download in the Library.
    Download { path: String, url: String },
    RunningDownload { id: u64, url: String, waiting: bool },
    DownloadGroup(String),
    ArchivedTab(TabId),
    /// The Library's Downloads filter.
    LibraryFilter,
    Trail(i64),
    /// A page on a trail.
    Visit(i64),
    /// The address of one from before the trails.
    OlderPage(String),
    TrailSpaces,
    TrailsForget,
    ShelfItem(i64),
    ShelfFilter,
    Folder(FolderId),
    Sidebar,
    /// The Space's name at the top of the sidebar.
    Space(SpaceId),
    /// An extension in the extensions panel.
    Extension(String),
    /// The rule above the active Space's Today tabs.
    Today,
    /// The chat's "Add context": the Space's other tabs.
    ChatContext,
    Chat(crate::agent_panel::ChatMenu),
}

pub struct Browser<H: WebHost> {
    /// One engine for every window.
    pub(crate) host: std::rc::Rc<H>,
    /// `None` after an unreadable session (run on a fresh one without overwriting the file)
    /// and in an incognito window, which keeps nothing.
    pub(crate) store: Option<std::rc::Rc<Store>>,
    /// An incognito window: its own session of one ephemeral Space, never saved or shared.
    pub(crate) private: bool,
    /// The session changed here and the other windows have not been sent it (`windows.rs`).
    pub(crate) unshared: bool,
    /// Taking another window's session: nothing is saved or sent back, no page is taken.
    pub(crate) adopting: bool,
    /// What macOS lists this window as (dock menu, Window menu); the titlebar hides it.
    window_title: String,
    pub(crate) session: Session,
    pub(crate) settings: baa_model::Settings,
    pub(crate) pages: HashMap<TabId, (Entity<H::Page>, Subscription)>,
    /// DevTools docked beside a tab's page (see `Settings::devtools_dock`).
    pub(crate) devtools: HashMap<TabId, (Entity<H::Page>, Subscription)>,
    /// How much of the page area docked DevTools takes, and whether its seam is being dragged.
    devtools_share: f32,
    devtools_drag: bool,
    /// The page area's bounds, last frame: the seam drag measures against it.
    pub(crate) page_area: std::rc::Rc<std::cell::Cell<gpui::Bounds<Pixels>>>,
    /// The focused pane's page alone, last frame: in a split and beside docked DevTools it is
    /// only part of the page area.
    pub(crate) tab_area: std::rc::Rc<std::cell::Cell<gpui::Bounds<Pixels>>>,
    /// Split view: each shown pane's width (owned springs, in pane order), the seam
    /// being dragged, and the panes' row last frame.
    split_w: Vec<(TabId, Spring)>,
    split_drag: Option<usize>,
    /// A sidebar tab is being dragged: only then does the page area offer a split.
    tab_drag: bool,
    split_area: std::rc::Rc<std::cell::Cell<gpui::Bounds<Pixels>>>,
    zoom: HashMap<TabId, f64>,
    pub(crate) bar: Option<Bar>,
    pub(crate) find: Option<TextField>,
    /// The tab whose page is fullscreen: it fills the window.
    pub(crate) fullscreen: Option<TabId>,
    pub(crate) page_state: page_state::PageState,
    /// A native context menu is open (it runs modally).
    pub(crate) menu_open: bool,
    /// Where the last native menu opened, for what its items open next.
    pub(crate) menu_at: Point<Pixels>,
    /// The control whose native menu is open: it stays lit until the menu closes.
    pub(crate) menu_for: Option<motion::Key>,
    pub(crate) copied: Option<(motion::Key, u64)>,
    /// The Space colour or icon picker.
    pub(crate) space_picker: Option<crate::space_picker::Shown>,
    /// A link previewed over the page (Peek), or an extension's popup.
    pub(crate) peek: Option<PeekPage<H::Page>>,
    /// The Space name being edited in place.
    pub(crate) renaming: Option<TextField>,
    /// Set when `renaming` edits this folder's name instead of the Space's.
    pub(crate) renaming_folder: Option<FolderId>,
    /// Folders opening or closing: 0 closed, 1 open. Absent = at rest.
    pub(crate) folder_motion: HashMap<FolderId, Spring>,
    /// Groups the on-device model is naming: their headers shimmer where the name goes.
    pub(crate) naming: HashSet<FolderId>,
    /// Why a live folder's last refresh failed.
    pub(crate) live_errors: HashMap<FolderId, String>,
    /// When each live folder last fetched, and everything it got (hidden repos included,
    /// so un-hiding one needs no fetch).
    pub(crate) live_fetched: HashMap<FolderId, u64>,
    live_items: HashMap<FolderId, Vec<baa_model::LiveItem>>,
    /// (profile, extension) copies under way, so none starts twice.
    copying: HashSet<(baa_model::ProfileId, String)>,
    /// The profiles shared extensions were last spread over.
    shared_to: Vec<baa_model::ProfileId>,
    pending_install: Option<shared_extensions::PendingInstall>,
    /// Hover, press and selection springs of everything the pointer touches.
    pub(crate) motion: Motion,
    /// Where the dragged tab would land, its gap: a list and the place in it, counted with
    /// the dragged tab lifted out (`sidebar/drag.rs`).
    pub(crate) drop_at: Option<(List, usize)>,
    shown_tab: Option<TabId>,
    /// The panes on screen at the last sync; a playing one that leaves goes to PiP.
    on_screen: Vec<TabId>,
    /// Tabs baa sent to PiP; coming back on screen closes it.
    pub(crate) pipped: HashSet<TabId>,
    /// Moves and resizes of the window so far, so only the last of a run is saved.
    window_moves: u64,
    /// The command bar on its way out.
    pub(crate) closing_bar: Option<Bar>,
    /// Favicons by URL, fetched by the pages themselves.
    pub(crate) favicons: HashMap<String, std::sync::Arc<gpui::Image>>,
    /// The active Space's extensions, for the toolbar.
    pub(crate) extensions: Vec<baa_web::Extension>,
    /// What each tab's page is waiting on the user for.
    pub(crate) asks: HashMap<TabId, crate::prompts::Asks>,
    pub(crate) onboarding: Option<Entity<Onboarding<H>>>,
    /// Tabs a page or extension asked for, not yet given a page: theirs adopts
    /// the tab Chrome opened, so their URL is never re-issued as a browser load.
    // ponytail: not saved; a restart before such a background tab is shown
    // loads its URL as the user's. Persist it if that matters.
    supplied: HashSet<TabId>,
    pub(crate) autogroup: autogroup::AutoGroups,
    /// Tabs playing sound, and tabs Chrome says are muted (by us or by Chrome).
    pub(crate) audible: HashSet<TabId>,
    pub(crate) muted: HashSet<TabId>,
    /// Each tab's media session, and when it last played (a count, higher is later).
    pub(crate) media: HashMap<TabId, (baa_web::Media, u64)>,
    /// The tab the mini-player shows, kept while it fades out.
    pub(crate) mini_tab: Option<TabId>,
    /// The mini-player's tab, kept on screen after it pauses until what is on screen changes.
    pub(crate) mini_hold: Option<TabId>,
    /// Split panes showing their page as a phone (E2); in memory only.
    pub(crate) phone_panes: HashSet<TabId>,
    /// Console errors on each localhost tab since its last load (E4), and the pages asked to report them.
    pub(crate) console_errors: HashMap<TabId, u32>,
    console_watched: HashSet<TabId>,
    /// Header popovers: the download list, the site's settings.
    pub(crate) popover: Option<crate::prompts::Popover>,
    /// Downloads the user cleared from the list.
    pub(crate) cleared_downloads: HashSet<u64>,
    pub(crate) downloads_seen: usize,
    /// Download icons in the air, and when each was thrown.
    tosses: Vec<(toss::Toss, Instant)>,
    /// Where they land while the sidebar is hidden: 0 out of the window, 1 in.
    bin: Spring,
    /// The sidebar's Library button as last drawn: where they land otherwise.
    pub(crate) library_at: std::rc::Rc<std::cell::Cell<gpui::Bounds<Pixels>>>,
    /// The settings window, once opened (it may since have been closed).
    pub(crate) settings_window: Option<WindowHandle<crate::settings::SettingsView<H>>>,
    /// The Library, shown in the sidebar instead of the Space.
    pub(crate) library: Option<crate::library::Library>,
    /// Where ToggleLibrary reopens it.
    pub(crate) library_last: crate::library::Section,
    pub(crate) library_focus: FocusHandle,
    /// Where you are, for the trails.
    pub(crate) walk: trails::Walk,
    pub(crate) trails: crate::library::trails::Trails,
    pub(crate) shelf: crate::library::shelf::Shelf,
    /// Finished downloads, newest first, kept across launches.
    pub(crate) saved_downloads: Vec<DownloadRecord>,
    /// This session's downloads already saved.
    pub(crate) recorded_downloads: HashSet<u64>,
    /// A short confirmation at the bottom of the window, and how many so far.
    pub(crate) toast: Option<SharedString>,
    pub(crate) toasts: u64,
    pub(crate) new_tabs: u64,
    pub(crate) toast_action: Option<ToastAction<H>>,
    _downloads: Subscription,
    _chrome_tabs: Option<Subscription>,
    _sign_ins: Option<Subscription>,
    _extensions_changed: Option<Subscription>,
    /// Sign-ins waiting on "use this account in all Spaces?", oldest first; the first shows.
    pub(crate) account_asks: Vec<shared_accounts::AccountAsk>,
    pub(crate) extensions_page: crate::settings::ExtensionsPage,
    /// The skin last sent to the engine: Space profile and the colours it was made from.
    pub(crate) skin_sent: Option<(baa_model::ProfileId, u64)>,
    /// Back/forward pressed and held: which way, and when.
    pub(crate) nav_press: Option<(bool, Instant)>,
    pub(crate) history_menu: Option<HistoryMenu>,
    /// Two-finger swipe across the chrome, in sidebar widths, while one is on, and whether ⌘
    /// was down at some point in it.
    swipe: Option<(f32, bool)>,
    /// Two-finger swipe up or down over the bottom bar, in px, while one is on.
    bar_swipe: Option<f32>,
    /// A two-finger history swipe over the page (Safari's sheet).
    history_swipe: Option<swipe::HistorySwipe>,
    /// Swipe pictures to take out of gpui's atlas on the next frame.
    stale_pictures: Vec<std::sync::Arc<gpui::RenderImage>>,
    pub(crate) window: AnyWindowHandle,
    focus: FocusHandle,
    /// Shared by the command bar and find bar; only one is open at a time.
    pub(crate) input_focus: FocusHandle,
    pub(crate) sidebar_open: bool,
    pub(crate) sidebar_w: Spring,
    /// An update is downloaded and waits for a restart (`update.rs`).
    pub(crate) update_ready: bool,
    pub(crate) data_notice: bool,
    /// The hover card's width, so opening the Library in it grows rather than jumps.
    reveal_w: Spring,
    /// Where the traffic lights were last put (`lights_at`), so AppKit is told only on a change.
    pub(crate) lights: Option<(f32, f32)>,
    /// Collapsed sidebar shown over the page: 0 hidden, 1 shown.
    pub(crate) reveal: Spring,
    /// Pointer over the edge zone / over the card.
    /// The pointer is where the collapsed sidebar should stay out.
    reveal_hover: bool,
    /// Space-switch slide, in sidebar widths (−1…1).
    pub(crate) slide: Spring,
    fade: Spring,
    gradient_from: Stops,
    pub(crate) gradient_to: Stops,
    /// baa's own look as last drawn; `Auto` Spaces take their band from it.
    pub(crate) dark: bool,
    shown_space: Option<SpaceId>,
    last_frame: Instant,
    /// Claude's tool server: clients, approvals, the chat panel (PLAN-m4-features D).
    pub(crate) agent: crate::agent::Agent<H>,
    pub(crate) hover_url: Option<(TabId, String)>,
    pub(crate) hover_card: crate::sidebar::HoverCard,
    pub(crate) drag: crate::sidebar::DragState,
    /// Tabs whose title is still the last page's: the address leaves it out while they load.
    pub(crate) stale_titles: HashSet<TabId>,
    /// The address field as last painted, for the command bar to grow out of.
    pub(crate) address_geometry: std::rc::Rc<std::cell::Cell<Option<header::AddressGeometry>>>,
    pub(crate) glow: Option<glow::Glow>,
    pub(crate) top_color: top_color::TopColor,
    pub(crate) actions: HashMap<String, baa_web::ExtensionAction>,
    _actions_changed: Subscription,
    _popups: Subscription,
}

impl<H: WebHost> Browser<H> {
    pub fn new(host: H, store: Store, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // Unreadable settings are not overwritten with defaults: like an unreadable session, the
        // run goes on without saving anything, and the sidebar says so.
        let (mut settings, settings_read) = match store.load_settings() {
            Ok(s) => (s, true),
            Err(e) => {
                log::error!("settings unreadable, using defaults; this run will not be saved: {e}");
                (Default::default(), false)
            }
        };
        // Claude was turned on before pairing existed: give it a token now, as turning it on would.
        if settings.claude.enabled && settings.claude.token.is_empty() {
            settings.claude.token = crate::agent::secret();
            if let Err(e) = store.save_settings(&settings) {
                log::error!("saving settings: {e}");
            }
        }
        let (mut session, store) = match store.load_session() {
            Ok(session) => (session, settings_read.then_some(store)),
            Err(e) => {
                log::error!("session unreadable; this run will not be saved: {e}");
                (Session::first_run(), None)
            }
        };
        let data_notice = store.is_none();
        // The extensions page is the settings window's tab now; a restored tab for it has no page.
        // ponytail: auto-archive runs at launch and on Space switch only; a timer comes with milestone 4.
        session.on_launch(&settings, now(), |t| crate::pages::route(&t.url) == Some(crate::pages::Route::Extensions));
        host.apply_settings(&settings);
        // The engine keeps them alike as each Space opens; nothing wins over the newest now.
        if !settings.shared_accounts.is_empty() {
            host.share_accounts(&settings.shared_accounts, None);
        }
        // Spaces from before gradient themes get the palette, in order.
        let ids: Vec<SpaceId> = session.spaces().iter().map(|s| s.id).collect();
        for (i, id) in ids.into_iter().enumerate() {
            if let Some(space) = session.space_mut(id).filter(|s| s.accent_to.is_none()) {
                let (top, bottom) = PALETTE[i % PALETTE.len()];
                (space.accent, space.accent_to) = (top, Some(bottom));
            }
        }
        // gpui's flag also drives `with_animation`; the app shell sets it from the OS.
        if settings.reduce_motion {
            cx.set_reduce_motion(true);
        }
        let store = store.map(std::rc::Rc::new);
        let mut this = Self::build(std::rc::Rc::new(host), store, settings, session, false, window, cx);
        this.data_notice = data_notice;
        this.start_live_refresh(window, cx);
        // ponytail: a fixed wait for Chrome to load each profile's extensions before the
        // launch pass looks for copies to make; later passes run when Spaces are added.
        // Live folders and extension copies run in the launch window only.
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_secs(5)).await;
            this.update(cx, |this, cx| this.share_extensions(cx)).ok();
        })
        .detach();
        windows::init::<H>(&this, cx);
        this
    }

    /// A window on `session`: the launch window's, a copy of it for another, or an incognito one.
    pub(crate) fn build(
        host: std::rc::Rc<H>,
        store: Option<std::rc::Rc<Store>>,
        settings: baa_model::Settings,
        session: Session,
        private: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.set_global(input::Menus::of(&host));
        let favicons = store
            .as_ref()
            .and_then(|s| s.load_favicons().ok())
            .unwrap_or_default()
            .into_iter()
            .map(|(url, png)| (url, std::sync::Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Png, png))))
            .collect();
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let downloads = cx.observe(&host.downloads(), |this: &mut Self, list, cx| {
            let items = list.read(cx).items.clone();
            this.remember_downloads(&items, cx);
            this.downloads_changed(items.len(), cx)
        });
        cx.observe_window_bounds(window, Self::window_moved).detach();
        cx.observe_window_activation(window, |this, window, cx| this.walk_to_tab(!window.is_window_active(), cx)).detach();
        // Taken by whichever window sees them first; never an incognito one, as they come
        // from regular profiles.
        let chrome_tabs = (!private).then(|| cx.observe_in(&host.chrome_tabs(), window, |this: &mut Self, list, window, cx| {
            let urls = list.update(cx, |list, _| std::mem::take(&mut list.0));
            for url in urls {
                if let Some(space) = this.session.active_space() {
                    this.open_supplied_in(space, &url, window, cx);
                }
            }
        }));
        // Like Chrome's tabs: one window takes them, never an incognito one.
        let sign_ins = (!private).then(|| cx.observe(&host.sign_ins(), |this: &mut Self, list, cx| {
            let sign_ins = list.update(cx, |list, _| std::mem::take(&mut list.0));
            if !sign_ins.is_empty() {
                this.signed_in(sign_ins, cx);
            }
        }));
        let extensions_changed = (!private).then(|| {
            cx.subscribe(&host.extensions_changed(), |this: &mut Self, _, profile: &baa_model::ProfileId, cx| this.extensions_changed(*profile, cx))
        });
        let actions_changed = cx.subscribe(&host.extension_actions_changed(), |this: &mut Self, _, change, cx| this.on_action_changed(change, cx));
        let popups = cx.subscribe_in(&host.extension_popups(), window, |this: &mut Self, _, opened, window, cx| this.on_popup_opened(opened, window, cx));
        let saved_downloads = store.as_ref().and_then(|s| s.downloads().ok()).unwrap_or_default();
        let sidebar_open = !session.sidebar_collapsed;        let mut this = Self {
            host,
            store,
            private,
            unshared: false,
            adopting: false,
            window_title: String::new(),
            // None, so the first sync puts the dots' pill on the Space the session opens in.
            shown_space: None,
            session,
            settings,
            pages: HashMap::new(),
            devtools: HashMap::new(),
            devtools_share: 0.4,
            devtools_drag: false,
            page_area: Default::default(),
            tab_area: Default::default(),
            split_w: Vec::new(),
            split_drag: None,
            tab_drag: false,
            split_area: Default::default(),
            zoom: HashMap::new(),
            bar: None,
            find: None,
            fullscreen: None,
            page_state: Default::default(),
            menu_open: false,
            menu_at: Point::default(),
            menu_for: None,
            copied: None,
            space_picker: None,
            peek: None,
            renaming: None,
            renaming_folder: None,
            folder_motion: HashMap::new(),
            naming: HashSet::new(),
            live_errors: HashMap::new(),
            live_fetched: HashMap::new(),
            live_items: HashMap::new(),
            copying: HashSet::new(),
            shared_to: Vec::new(),
            pending_install: None,
            motion: Motion::default(),
            drop_at: None,
            shown_tab: None,
            on_screen: Vec::new(),
            pipped: HashSet::new(),
            closing_bar: None,
            window_moves: 0,
            favicons,
            extensions: Vec::new(),
            asks: HashMap::new(),
            onboarding: None,
            supplied: HashSet::new(),
            autogroup: Default::default(),
            audible: HashSet::new(),
            muted: HashSet::new(),
            media: HashMap::new(),
            mini_tab: None,
            mini_hold: None,
            phone_panes: HashSet::new(),
            console_errors: HashMap::new(),
            console_watched: HashSet::new(),
            popover: None,
            cleared_downloads: HashSet::new(),
            downloads_seen: 0,
            tosses: Vec::new(),
            bin: Spring::new(0.0),
            library_at: Default::default(),
            settings_window: None,
            library: None,
            library_last: crate::library::Section::Trails,
            library_focus: cx.focus_handle(),
            walk: Default::default(),
            trails: Default::default(),
            shelf: Default::default(),
            saved_downloads,
            recorded_downloads: HashSet::new(),
            toast: None,
            toasts: 0,
            new_tabs: 0,
            toast_action: None,
            _downloads: downloads,
            _chrome_tabs: chrome_tabs,
            _sign_ins: sign_ins,
            _extensions_changed: extensions_changed,
            account_asks: Vec::new(),
            extensions_page: Default::default(),
            skin_sent: None,
            nav_press: None,
            history_menu: None,
            swipe: None,
            bar_swipe: None,
            history_swipe: None,
            stale_pictures: Vec::new(),
            window: window.window_handle(),
            focus,
            input_focus: cx.focus_handle(),
            sidebar_open,
            sidebar_w: Spring::new(if sidebar_open { SIDEBAR_WIDTH } else { 0. }),
            update_ready: false,
            data_notice: false,
            reveal_w: Spring::new(SIDEBAR_WIDTH),
            lights: None,
            reveal: Spring::quick(0.0),
            reveal_hover: false,
            slide: Spring::new(0.0),
            fade: Spring::new(1.0),
            gradient_from: (rgb(PALETTE[0].0), None, rgb(PALETTE[0].1)),
            gradient_to: (rgb(PALETTE[0].0), None, rgb(PALETTE[0].1)),
            dark: false,
            last_frame: cx.background_executor().now(),
            agent: Default::default(),
            hover_url: None,
            hover_card: Default::default(),
            drag: Default::default(),
            stale_titles: HashSet::new(),
            address_geometry: Default::default(),
            glow: None,
            top_color: Default::default(),
            actions: HashMap::new(),
            _actions_changed: actions_changed,
            _popups: popups,
        };
        this.restore_chats();
        if private {
            // Closing the window ends the incognito session: its pages, then its profile.
            cx.on_release(|this, _| {
                this.pages.clear();
                this.devtools.clear();
                for space in this.session.spaces() {
                    this.host.delete_profile(space.profile);
                }
            })
            .detach();
        }
        // gpui tells a window its appearance changed and draws nothing by itself.
        cx.observe_window_appearance(window, |this, window, cx| {
            this.sync_dark(window);
            cx.notify();
        })
        .detach();
        this.sync_dark(window);
        this.start_dark_reader(cx);
        this.sync(window, cx);
        // Launch shows the Space's colour, not a crossfade from the placeholder, and its
        // sidebar in place, not sliding in.
        this.fade.snap(1.0);
        this.slide.snap(0.0);
        this
    }

    pub fn session(&self) -> &Session {
        &self.session
    }

    pub(crate) fn active_space(&self) -> Option<&Space> {
        self.session.space(self.session.active_space()?)
    }

    pub(crate) fn active_tab(&self) -> Option<TabId> {
        self.active_space()?.active_tab
    }

    pub(crate) fn active_page(&self) -> Option<&Entity<H::Page>> {
        self.pages.get(&self.active_tab()?).map(|(p, _)| p)
    }

    pub(crate) fn with_page(&self, cx: &mut Context<Self>, f: impl FnOnce(&H::Page)) {
        if let Some(page) = self.active_page() {
            f(page.read(cx));
        }
    }

    pub(crate) fn side(&self) -> SidebarSide {
        self.active_space()
            .and_then(|s| s.sidebar_side)
            .unwrap_or(self.settings.sidebar_side)
    }

    pub(crate) fn store(&self) -> Option<&Store> {
        self.store.as_deref()
    }

    pub(crate) fn save_settings(&mut self, cx: &mut Context<Self>) {
        if let Some(Err(e)) = self.store.as_ref().map(|s| s.save_settings(&self.settings)) {
            log::error!("saving settings: {e}");
        }
        self.unshared = true;
        cx.set_reduce_motion(self.settings.reduce_motion);
        self.host.apply_settings(&self.settings);
        self.sync_dark_reader();
        cx.notify();
    }

    pub(crate) fn save(&mut self) {
        if self.adopting {
            return;
        }
        self.unshared = true;
        if let Some(Err(e)) = self.store.as_ref().map(|s| s.save_session(&self.session)) {
            log::error!("saving session: {e}");
        }
    }

    /// Single place that reconciles live pages and motion with the session after any change.
    pub(crate) fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let space = self.session.active_space();
        if space != self.shown_space {
            let index = |id| self.session.spaces().iter().position(|s| Some(s.id) == id);
            let forward = index(space) > index(self.shown_space);
            let mirrored = self.side() == SidebarSide::Right;
            self.slide
                .snap(if forward != mirrored { 1.0 } else { -1.0 });
            self.slide.set_target(0.0);
            if let Some(i) = index(space) {
                let x = i as f32 * SPACE_DOT;
                match self.shown_space {
                    Some(_) => self.motion.to(("space-pill", 0), Feel::Glide, x),
                    None => self.motion.from(("space-pill", 0), Feel::Glide, x, x),
                }
            }
            for s in [self.shown_space, space].into_iter().flatten() {
                self.motion.to(("space-sel", s.0), Feel::Glide, (Some(s) == space) as u8 as f32);
            }
            self.shown_space = space;
            self.session
                .archive_expired(now(), self.settings.archive_after_hours);
        }
        self.retheme();

        let closed: Vec<TabId> = self.pages.keys().copied().filter(|id| self.session.tab(*id).is_none()).collect();
        self.walk_closed(&closed, cx);
        let session = &self.session;
        self.pages.retain(|id, _| session.tab(*id).is_some());
        self.devtools.retain(|id, _| session.tab(*id).is_some());
        let pages = &self.pages;
        self.asks.retain(|id, _| pages.contains_key(id));
        self.audible.retain(|id| pages.contains_key(id));
        self.stale_titles.retain(|id| pages.contains_key(id));
        self.muted.retain(|id| pages.contains_key(id));
        self.media.retain(|id, _| pages.contains_key(id));
        self.retain_dev(cx);
        let active = self.active_tab();
        if active != self.shown_tab {
            for (id, on) in [(self.shown_tab, 0.0), (active, 1.0)] {
                if let Some(id) = id {
                    self.motion.to(("sel", id.0), Feel::Glide, on);
                }
            }
            self.shown_tab = active;
            self.trails.map = None;
        }
        self.walk_to_tab(!window.is_window_active(), cx);
        if self.fullscreen.is_some_and(|t| Some(t) != active) {
            self.end_fullscreen(true, window, cx);
        }
        for id in self.shown_panes() {
            if self.pages.contains_key(&id) {
                continue;
            }
            match self.holder(id, cx) {
                None => self.create_page(id, window, cx),
                // Picked here: its page comes over. Already showing, or another window's
                // session arriving, it stays where it is ("open in another window").
                Some(from) if !self.adopting && !self.on_screen.contains(&id) => self.take_page(from, id, window, cx),
                Some(_) => {}
            }
        }
        let on_screen = self.shown_panes();
        let before = std::mem::replace(&mut self.on_screen, on_screen);
        if self.hover_url.as_ref().is_some_and(|(t, _)| !self.on_screen.contains(t)) {
            self.hover_url = None;
        }
        if before != self.on_screen {
            self.mini_hold = None;
        }
        self.pip_on_screen_change(&before, cx);
        self.show_pages(cx);
        self.retarget_mini_player();
        if self.bar.is_none() && self.find.is_none() && self.peek.is_none() && self.renaming.is_none() && self.space_picker.is_none() {
            self.focus_page(window, cx);
        }
        // ponytail: re-read on every session change; an install shows up at
        // the next tab or Space switch.
        self.refresh_extensions(cx);
        self.share_extensions_if_new_profiles(cx);
        self.sync_groups(cx);
        self.save();
        cx.notify();
    }

    /// baa's own light or dark: the setting, or the system's as `window` has it.
    pub(crate) fn dark_in(&self, window: &Window) -> bool {
        match self.settings.appearance {
            PageScheme::System => matches!(window.appearance(), WindowAppearance::Dark | WindowAppearance::VibrantDark),
            scheme => scheme == PageScheme::Dark,
        }
    }

    /// Takes baa's look for the surfaces and the Space's colours.
    pub(crate) fn sync_dark(&mut self, window: &Window) {
        let dark = self.dark_in(window);
        crate::theme::set_dark(dark);
        if dark != self.dark {
            self.dark = dark;
            self.retheme();
            self.sync_dark_reader();
        }
    }

    /// Fades the window toward the active Space's colours.
    pub(crate) fn retheme(&mut self) {
        let gradient = self
            .active_space()
            .map_or(self.gradient_to, |s| space_gradient(s, self.dark));
        if gradient != self.gradient_to {
            self.gradient_from = self.gradient(); // mid-flight colours, so rapid switches never jump
            self.gradient_to = gradient;
            self.fade.snap(0.0);
            self.fade.set_target(1.0);
        }
    }

    /// Keyboard goes to the active page; a hidden page's element is not in the
    /// tree, so focus left there would swallow every action. A prompt on screen
    /// keeps the keyboard, or keys typed for the page would land in it unseen.
    pub(crate) fn focus_page(&self, window: &mut Window, cx: &mut Context<Self>) {
        // No prompt is visible under the onboarding.
        if self.onboarding.is_none() && (self.active_dialog().is_some() || !self.agent.asks.is_empty()) {
            return window.focus(&self.input_focus, cx);
        }
        window.focus(&self.page_focus(cx), cx);
    }

    /// Where `focus_page` puts the keyboard: the page in front, else the window.
    pub(crate) fn page_focus(&self, cx: &gpui::App) -> FocusHandle {
        if let Some(onboarding) = &self.onboarding {
            return onboarding.read(cx).focus.clone();
        }
        if let Some(map) = &self.trails.map {
            return if map.name.is_some() { map.name_focus.clone() } else { map.focus.clone() };
        }
        self.active_page()
            .map(|p| p.read(cx).focus_handle(cx))
            .unwrap_or_else(|| self.focus.clone())
    }

    pub(crate) fn create_page(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.session.tab(id) else {
            return;
        };
        let Some(space) = self.session.space(tab.space) else {
            return;
        };
        let user_initiated = !self.supplied.remove(&id);
        let tab_url = tab.url.clone();
        let page = self.host.create_page(space.profile, &tab_url, user_initiated, window, cx);
        let sub = cx.subscribe_in(&page, window, move |this, _, event, window, cx| {
            this.on_page_event(id, event, window, cx)
        });
        self.pages.insert(id, (page, sub));
        self.watch_if_local(id, &tab_url, cx);
    }

    fn on_page_event(
        &mut self,
        id: TabId,
        event: &PageEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((space, url)) = self.session.tab(id).map(|t| (t.space, t.url.clone())) else {
            return;
        };
        self.console_event(id, event, cx);
        if matches!(event, PageEvent::UrlChanged(_)) {
            self.swipe_landed(id, cx);
            self.stale_titles.insert(id);
        }
        if let PageEvent::TitleChanged(new) = event {
            // Some pages set the title they have, over and over.
            if !self.stale_titles.remove(&id) && self.session.tab(id).is_some_and(|t| t.title == *new) {
                return;
            }
        }
        if matches!(event, PageEvent::LoadingChanged(false)) {
            self.top_color_load_ended(id, cx);
        }
        if matches!(event, PageEvent::UrlChanged(_) | PageEvent::LoadingChanged(true)) {
            self.clear_hover_url(id, cx);
        }
        let private = self.session.space(space).is_some_and(|s| s.ephemeral);
        let tab = self.session.tab_mut(id).expect("looked up above");
        match event {
            // Chromium reports a source view by the page's own address.
            PageEvent::UrlChanged(new) if url.strip_prefix("view-source:") == Some(new.as_str()) => return,
            PageEvent::UrlChanged(new) => {
                tab.url = new.clone();
                if !private {
                    // The title arrives after the address; this one is the old page's.
                    if let Some(Err(e)) = self.store.as_ref().map(|s| s.record_visit(new, "", now() as i64)) {
                        log::error!("recording history: {e}");
                    }
                    self.walk_moved(id, &url, new, cx);
                }
            }
            PageEvent::TitleChanged(new) => {
                tab.title = new.clone();
                if !private && !url.starts_with("view-source:") {
                    if let Some(Err(e)) = self.store.as_ref().map(|s| s.set_history_title(&url, new)) {
                        log::error!("recording history: {e}");
                    }
                    self.walk_described(id, new, "", cx);
                }
                self.on_title_for_group(id, cx);
            }
            // The engine reports no icon whenever a navigation starts. A pinned tab keeps the
            // one it has, also when the page never brings another (offline, an error page).
            PageEvent::FaviconChanged(None) if tab.zone != Zone::Today => return,
            PageEvent::FaviconChanged(favicon) => {
                tab.favicon = favicon.clone();
                self.walk_described(id, "", favicon.as_deref().unwrap_or_default(), cx);
            }
            PageEvent::FaviconImage { url, png } => {
                // An incognito page's icon is kept in memory only, like its history.
                if !private {
                    if let Some(Err(e)) = self.store.as_ref().map(|s| s.save_favicon(url, png)) {
                        log::error!("saving favicon: {e}");
                    }
                }
                let image = gpui::Image::from_bytes(gpui::ImageFormat::Png, png.to_vec());
                self.favicons.insert(url.clone(), std::sync::Arc::new(image));
                return cx.notify();
            }
            PageEvent::LoadingChanged(_) | PageEvent::HistoryChanged { .. } => return cx.notify(),
            PageEvent::OpenRequested {
                url, background, ..
            } => {
                let space = tab.space;
                let from = self.walk_visit(id);
                if *background {
                    // In its opener's group the new tab shows in the sidebar; elsewhere a cue says it exists.
                    let new = self.open_background_tab(space, url);
                    self.walk_opened(from, Some(new));
                    if self.group_with_opener(id, new, cx).is_none() {
                        self.cue_new_tab(cx);
                    }
                } else {
                    // Arc's Peek: a link that would open a tab (or a shift-click)
                    // previews over the page instead, unless settings say tab.
                    let url = url.clone();
                    if !self.settings.peek_links {
                        self.open_supplied_in(space, &url, window, cx);
                        return self.walk_opened(from, self.active_tab());
                    }
                    return self.open_peek(space, &url, window, cx);
                }
            }
            PageEvent::Closed => self.session.close_tab(id, now()),
            // Only extension popups send it.
            PageEvent::PreferredSize(_) => return,
            PageEvent::TargetUrl(url) => return self.on_target_url(id, url, cx),
            // Only docked DevTools sends it, to its own subscription.
            PageEvent::DevToolsDock(_) => return,
            PageEvent::Focused => return self.on_page_focused(id, window, cx),
            // E4's badge saw it above (`console_event`); Claude's `console_logs` buffers it here.
            PageEvent::Console { level, text } => return self.agent_console(id, *level, text),
            PageEvent::Media(media) => return self.on_media(id, media, cx),
            // From the PiP window's own button, never the page: show the tab and the app.
            PageEvent::FocusRequested => {
                cx.activate(true);
                window.activate_window();
                return self.activate_tab(id, window, cx);
            }
            PageEvent::Swipe { phase, forward, amount } => return self.on_swipe(id, phase, *forward, *amount, cx),
            PageEvent::Muted(on) => {
                if *on {
                    self.muted.insert(id);
                } else {
                    self.muted.remove(&id);
                }
                self.retarget_mini_player();
                return cx.notify();
            }
            PageEvent::DevToolsRequested { x, y } => {
                // Inspect always opens (or moves to) the element, never closes.
                self.devtools.remove(&id);
                return self.toggle_devtools(Some((*x, *y)), window, cx);
            }
            PageEvent::ShelfRequested { x, y } => return self.shelve_from_tab(id, (*x, *y), window.scale_factor(), cx),
            PageEvent::PermissionRequested { .. }
            | PageEvent::AskClosed(_)
            | PageEvent::Dialog(_)
            | PageEvent::AudibleChanged(_) => return self.on_ask(id, event, window, cx),
            PageEvent::GroupChanged { group, title } => return self.on_group_changed(id, *group, title, window, cx),
            PageEvent::ExclusiveAccess { .. } |
            PageEvent::Fullscreen(_) | PageEvent::FindResult { .. } | PageEvent::Crashed(_) => {
                return self.on_page_state_event(id, event, window, cx)
            }
            // A tab opened only to fetch a file has nothing to show: it goes.
            PageEvent::DownloadStarted => {
                let blank = tab.title.is_empty()
                    && self.pages.get(&id).is_some_and(|(p, _)| !p.read(cx).can_go_back());
                self.toss_download(window, cx);
                self.walk_download(id, cx);
                if !blank {
                    return;
                }
                self.session.close_tab(id, now());
            }
        }
        self.sync(window, cx);
    }

    /// A click in another split pane makes it the focused one. A dialog on screen keeps
    /// the keyboard, whichever page the click went to.
    pub(crate) fn on_page_focused(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_dialog().is_some() || !self.agent.asks.is_empty() {
            return self.focus_page(window, cx);
        }
        if self.active_tab() != Some(id) && self.shown_panes().contains(&id) {
            self.session.activate_tab(id, now());
            self.sync(window, cx);
        }
    }

    /// Makes `page` (from Peek or lil-baa) a tab in `space` of this window, with the
    /// prompts it has up.
    pub(crate) fn adopt_page(
        &mut self,
        page: Entity<H::Page>,
        space: SpaceId,
        url: &str,
        mut asks: crate::prompts::Asks,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // An open Peek would cover the tab and take the keyboard from its prompt.
        self.close_peek(window, cx);
        self.session.set_active_space(space);
        let id = self.session.open_tab(space, url, now());
        let title = page.read(cx).title();
        if let Some(tab) = self.session.tab_mut(id) {
            tab.title = title;
        }
        asks.moved(cx.background_executor().now());
        self.asks.insert(id, asks);
        self.attach_page(id, page, window, cx);
        self.watch_if_local(id, url, cx);
        self.sync(window, cx);
        self.focus_page(window, cx);
    }

    /// A live page from another window becomes `id`'s here.
    pub(crate) fn attach_page(&mut self, id: TabId, page: Entity<H::Page>, window: &mut Window, cx: &mut Context<Self>) {
        page.update(cx, |page, cx| page.move_to_window(window, cx));
        page.read(cx).set_corner_radius(PAGE_RADIUS);
        page.read(cx).set_floating(false);
        let sub = cx.subscribe_in(&page, window, move |this, _, event, window, cx| {
            this.on_page_event(id, event, window, cx)
        });
        self.pages.insert(id, (page, sub));
    }

    pub(crate) fn window_handle(&self) -> AnyWindowHandle {
        self.window
    }

    pub(crate) fn activate_tab(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        self.session.activate_tab(id, now());
        self.sync(window, cx);
    }

    /// A pinned tab's favicon: back to the URL it was pinned at (Arc), and shown.
    pub(crate) fn return_to_pin(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        // The URL the user pinned; restoring the session loads it the same way.
        if let Some(url) = self.session.return_to_pin(id) {
            self.walk_typed(id);
            if let Some((page, _)) = self.pages.get(&id) {
                page.read(cx).load_url(&url);
            }
        }
        self.activate_tab(id, window, cx);
    }

    pub(crate) fn close_tab_id(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        self.session.close_tab(id, now());
        self.sync(window, cx);
    }

    pub(crate) fn reopen_closed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.session.reopen_closed(now());
        self.sync(window, cx);
    }

    pub fn open_url(&mut self, url: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(space) = self.session.active_space() else {
            return;
        };
        self.open_url_in(space, url, window, cx);
    }

    pub(crate) fn open_url_in(
        &mut self,
        space: SpaceId,
        url: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_tab_in(space, url, None, window, cx);
    }

    pub(crate) fn open_tab_in(&mut self, space: SpaceId, url: &str, folder: Option<FolderId>, window: &mut Window, cx: &mut Context<Self>) {
        self.session.set_active_space(space);
        if self.open_own_page(url, window, cx) {
            return;
        }
        let id = self.session.open_tab(space, url, now());
        if let Some(folder) = folder {
            self.session.move_to_folder(id, folder, usize::MAX);
        }
        self.sync(window, cx);
    }

    /// A tab a page or extension asked for: never one of baa's own pages, and its
    /// page adopts Chrome's tab instead of loading `url`.
    pub(crate) fn open_supplied_in(&mut self, space: SpaceId, url: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.session.set_active_space(space);
        let id = self.session.open_tab(space, url, now());
        self.supplied.insert(id);
        self.sync(window, cx);
    }

    /// New tab or, with `in_place` (address mode), the current one.
    pub(crate) fn navigate(
        &mut self,
        url: &str,
        in_place: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.open_own_page(url, window, cx) {
            return;
        }
        match self.active_tab().filter(|_| in_place) {
            Some(id) => {
                self.close_map(window, cx);
                if let Some(tab) = self.session.tab_mut(id) {
                    tab.url = url.into();
                }
                self.walk_typed(id);
                self.with_page(cx, |p| p.load_url(url));
                self.sync(window, cx);
            }
            None => self.open_url(url, window, cx),
        }
    }

    pub(crate) fn toggle_extension_pin(&mut self, id: &str, cx: &mut Context<Self>) {
        let unpinned = &mut self.settings.unpinned_extensions;
        match unpinned.iter().position(|x| x == id) {
            Some(i) => {
                unpinned.remove(i);
            }
            None => unpinned.push(id.into()),
        }
        self.save_settings(cx);
    }

    pub(crate) fn open_bar(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        let mut field = TextField::default();
        if mode == Mode::Address {
            let url = self.active_tab().and_then(|id| self.session.tab(id)).map(|t| t.url.clone()).unwrap_or_default();
            // All of it selected with the caret at its start, so a long URL does not scroll
            // its start, which sits where the host did, out of place.
            field.show(url, 0);
        }
        let mut bar = Bar::new(mode, field);
        if mode == Mode::Address && self.address_geometry.get().is_some() {
            bar.anchor();
        }
        bar.keyed = command_bar::keyed(window, &self.page_focus(cx), cx);
        self.bar = Some(bar);
        self.closing_bar = None;
        self.find = None;
        window.focus(&self.input_focus, cx);
        cx.notify();
    }

    /// The window moved or changed size: where it is now is saved for the next launch,
    /// once, when a drag is over. Fullscreen saves the frame it will come back to.
    fn window_moved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use gpui::WindowBounds::{Fullscreen, Maximized, Windowed};
        let (Windowed(b) | Maximized(b) | Fullscreen(b)) = window.window_bounds();
        let frame = baa_model::WindowFrame {
            display: window.display(cx).and_then(|d| d.uuid().ok()).map(|id| id.to_string()),
            frame: [b.origin.x, b.origin.y, b.size.width, b.size.height].map(f32::from),
        };
        self.window_moves += 1;
        let moves = self.window_moves;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FRAME_SETTLE).await;
            let _ = this.update(cx, |this, _| {
                if this.window_moves != moves {
                    return;
                }
                if let Some(Err(e)) = this.store().map(|s| s.save_window_frame(&frame)) {
                    log::error!("saving the window's frame: {e}");
                }
            });
        })
        .detach();
    }

    /// Copies the tab's URL; the header's link icon turns into a check for a moment.
    pub(crate) fn copy_url(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab().and_then(|id| self.session.tab(id)) else {
            return;
        };
        let url = tab.url.clone();
        self.copy_text(("copy-link", 0), url, cx);
    }

    pub(crate) fn close_overlays(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.renaming = None;
        self.renaming_folder = None;
        self.history_menu = None;
        if self.space_picker.take().is_some() {
            self.save();
        }
        if self.find.take().is_some() {
            self.with_page(cx, |p| p.find("", true));
        }
        if let Some(mut bar) = self.bar.take() {
            bar.scale.set_target(0.0);
            self.closing_bar = Some(bar);
        }
        self.popover = None;
        self.motion.forget("menu");
        self.motion.forget("bar-row");
        self.motion.forget("bar-sel");
        self.motion.forget("bar-go");
        match &self.peek {
            Some(peek) if self.active_dialog().is_none() => window.focus(&peek.page.read(cx).focus_handle(cx), cx),
            _ => self.focus_page(window, cx),
        }
        cx.notify();
    }

    pub(crate) fn on_input_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = match self.input_target() {
            None => Key::Ignored,
            Some(InputTarget::Asks) => {
                self.on_agent_ask_key(event, window, cx);
                Key::Ignored
            }
            Some(InputTarget::Dialog) => crate::prompts::Prompter::dialog_key(self, event, window, cx),
            Some(target) => {
                let key = self.input_field().map_or(Key::Ignored, |f| f.handle(&event.keystroke, cx));
                match (target, key) {
                    (InputTarget::Rename, Key::Submit) => self.commit_rename(window, cx),
                    (InputTarget::Rename | InputTarget::Find, Key::Cancel) => self.close_overlays(window, cx),
                    (InputTarget::Bar, key) => command_bar::on_key(self, key, event.keystroke.modifiers, window, cx),
                    (InputTarget::Find, Key::Submit) => {
                        let text = self.find.as_ref().map(|f| f.text.clone()).unwrap_or_default();
                        let forward = !event.keystroke.modifiers.shift;
                        self.with_page(cx, |p| p.find(&text, forward));
                    }
                    _ => {}
                }
                key
            }
        };
        key.stop_unless_typed(cx);
        cx.notify();
    }

    pub(crate) fn input_field(&mut self) -> Option<&mut TextField> {
        match self.input_target()? {
            InputTarget::Asks => None,
            InputTarget::Dialog => self.dialog_field(),
            InputTarget::Rename => self.renaming.as_mut(),
            InputTarget::Bar => self.bar.as_mut().map(|b| &mut b.field),
            InputTarget::Find => self.find.as_mut(),
        }
    }

    /// Who gets the window's typing: keys and input-method text both follow it.
    fn input_target(&self) -> Option<InputTarget> {
        Some(if !self.agent.asks.is_empty() {
            InputTarget::Asks
        } else if self.renaming.is_some() {
            InputTarget::Rename
        } else if self.bar.is_some() {
            InputTarget::Bar
        } else if self.find.is_some() {
            InputTarget::Find
        } else if self.active_dialog().is_some() {
            InputTarget::Dialog
        } else {
            return None;
        })
    }

    /// `step` moves along the ladder; `0` resets to 100%.
    fn zoom_by(&mut self, step: isize, cx: &mut Context<Self>) {
        let Some(id) = self.active_tab() else { return };
        let base = self.settings.web.default_zoom;
        let current = self.zoom.get(&id).copied().unwrap_or(base);
        let i = ZOOM_LEVELS
            .iter()
            .position(|z| *z >= current)
            .unwrap_or(ZOOM_LEVELS.len() - 1);
        let level = match step {
            0 => base,
            _ => ZOOM_LEVELS[i.saturating_add_signed(step).min(ZOOM_LEVELS.len() - 1)],
        };
        self.zoom.insert(id, level);
        self.with_page(cx, |p| p.set_zoom(level));
    }

    pub(crate) fn gradient(&self) -> Stops {
        let (from, to, t) = (self.gradient_from, self.gradient_to, self.fade.value());
        // A middle stop fades in from (or out to) the halfway colour of the other side.
        let mid = (from.1.is_some() || to.1.is_some()) && !(t >= 1. && to.1.is_none());
        (
            lerp_oklch(from.0, to.0, t),
            mid.then(|| lerp_oklch(mid_of(from), mid_of(to), t)),
            lerp_oklch(from.2, to.2, t),
        )
    }

    pub(crate) fn theme(&self) -> Theme {
        let (top, mid, bottom) = self.gradient();
        Theme { bg_mid: mid, ..Theme::from_gradient(top, bottom) }
    }

}

/// A sidebar list: (Space, zone, folder). Favourites are one list for all.
pub(crate) type List = (SpaceId, Zone, Option<FolderId>);
/// Width of a Space's emoji button in the bottom bar; the pill slides by it.
pub(crate) const SPACE_DOT: f32 = 30.0;

#[derive(Clone, Copy)]
enum InputTarget {
    Asks,
    Dialog,
    Rename,
    Bar,
    Find,
}

/// Hover and press springs for `key` (see `Motion`). Press listens in the
/// capture phase so a handler that stops propagation cannot swallow it. Only the left button
/// presses: a right-click's release goes to the native menu it opens, so it would stay down.
pub(crate) fn feel<H: WebHost>(el: Stateful<Div>, key: motion::Key, cx: &mut Context<Browser<H>>) -> Stateful<Div> {
    let press = move |on: bool| {
        move |this: &mut Browser<H>, _: &dyn std::any::Any, _: &mut Window, cx: &mut Context<Browser<H>>| {
            if on || this.motion.get(key, Feel::Press) != 0.0 {
                this.motion.to(key, Feel::Press, on as u8 as f32);
                cx.notify();
            }
        }
    };
    let (down, up, out) = (press(true), press(false), press(false));
    el.on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
        this.motion.to(key, Feel::Hover, *hovered as u8 as f32);
        cx.notify();
    }))
    .capture_any_mouse_down(cx.listener(move |this, e: &gpui::MouseDownEvent, w, cx| {
        if e.button == MouseButton::Left {
            down(this, e, w, cx)
        }
    }))
    .capture_any_mouse_up(cx.listener(move |this, e: &gpui::MouseUpEvent, w, cx| up(this, e, w, cx)))
    .on_mouse_up_out(MouseButton::Left, cx.listener(move |this, e: &gpui::MouseUpEvent, w, cx| out(this, e, w, cx)))
}

/// Overlays (menus, find) and rows new to a list drop in: a short fade and settle. It plays
/// once per `id`, so only a row that was not there last frame plays it; not for a virtualised
/// list, whose rows would play it as they scroll in. Under reduce motion gpui draws it settled
/// at once.
pub(crate) fn drop_in<E: IntoElement + gpui::Styled + 'static>(el: E, id: impl Into<ElementId>) -> impl IntoElement {
    appear(el, id, 160, 6.)
}

/// [`drop_in`] over `ms`, settling from `rise` px above; a `rise` of 0 only fades, for what
/// sits over a native page view that must not move.
pub(crate) fn appear<E: IntoElement + gpui::Styled + 'static>(el: E, id: impl Into<ElementId>, ms: u64, rise: f32) -> impl IntoElement {
    el.with_animation(id, Animation::new(std::time::Duration::from_millis(ms)).with_easing(gpui::ease_out_quint()), move |el, t| el.opacity(t).mt(px(-rise * (1. - t))))
}

pub(crate) const COPIED_FOR: std::time::Duration = std::time::Duration::from_millis(1200);
/// A moved or resized window is saved once it has stayed put this long.
pub(crate) const FRAME_SETTLE: std::time::Duration = std::time::Duration::from_millis(500);

/// gpui moves the traffic lights and refreshes the tracking areas of the buttons and the
/// titlebar container, but not of the view that holds the buttons (or the theme frame), and
/// those drive the hover glyphs: after a move they stayed where the lights were at launch.
/// ponytail: rebuilds every area up the chain; a hover view of our own (as Electron has) if
/// AppKit ever stops rebuilding them from the buttons' frames.
#[cfg(target_os = "macos")]
fn move_lights(window: &mut Window, (x, y): (f32, f32)) {
    use objc2::{msg_send, runtime::AnyObject};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    window.set_traffic_light_position(gpui::point(px(x), px(y)));
    let Ok(RawWindowHandle::AppKit(handle)) = HasWindowHandle::window_handle(window).map(|h| h.as_raw()) else {
        return;
    };
    // Raw pointers only within this call (no run-loop turn), each checked before use.
    let view: *mut AnyObject = handle.ns_view.as_ptr().cast();
    unsafe {
        let ns_window: *mut AnyObject = msg_send![view, window];
        if ns_window.is_null() {
            return;
        }
        // NSWindowCloseButton.
        let close: *mut AnyObject = msg_send![ns_window, standardWindowButton: 0usize];
        if close.is_null() {
            return;
        }
        let mut at: *mut AnyObject = msg_send![close, superview];
        while !at.is_null() {
            let _: () = msg_send![at, updateTrackingAreas];
            at = msg_send![at, superview];
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn move_lights(_: &mut Window, _: (f32, f32)) {}

/// The window's Space gradient, top to bottom.
pub(crate) fn gradient_fill(theme: &Theme) -> gpui::Background {
    linear_gradient(
        180.,
        linear_color_stop(theme.bg_top, 0.),
        linear_color_stop(theme.bg_bottom, 1.),
    )
}

/// A three-stop gradient over `gradient_fill`, as the first child of a relative
/// parent: gpui gradients hold two colours, so it paints as two halves.
pub(crate) fn mid_stop(theme: &Theme, radius: f32) -> Option<Div> {
    let mid = theme.bg_mid.filter(|_| !crate::theme::ascii())?;
    let half = |a: Rgba, b: Rgba| div().flex_1().bg(linear_gradient(180., linear_color_stop(a, 0.), linear_color_stop(b, 1.)));
    Some(
        div()
            .absolute()
            .inset_0()
            .rounded(r(radius))
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(half(theme.bg_top, mid))
            .child(half(mid, theme.bg_bottom)),
    )
}

pub(crate) fn shadow(color: Hsla, y: f32, blur: f32) -> BoxShadow {
    // ponytail: ASCII Chrome keeps only the deep overlay drop; row lifts would glow on navy.
    if crate::theme::ascii() {
        let a = if blur >= 24. { 0.66 } else { 0. };
        return BoxShadow {
            color: Hsla { a, ..gpui::black() },
            offset: point(px(0.), px(18.)),
            blur_radius: px(48.),
            spread_radius: px(0.),
            inset: false,
        };
    }
    BoxShadow {
        color,
        offset: point(px(0.), px(y)),
        blur_radius: px(blur),
        spread_radius: px(0.),
        inset: false,
    }
}

/// "https://www.example.com/a" → "example.com"; a port only when it is not the
/// scheme's default; "" for URLs with no host (data:, file:, about:). Userinfo is
/// never shown: "https://bank.com@evil.com" is evil.com.
pub(crate) fn host_of(url: &str) -> String {
    let Ok(url) = url::Url::parse(url) else { return String::new() };
    let Some(host) = url.host_str() else { return String::new() };
    let host = host.strip_prefix("www.").unwrap_or(host);
    match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_string(),
    }
}

/// Text a page or an extension chose, as one line without control or bidi-override
/// characters, which could hide or reorder what is shown.
pub(crate) fn plain_text(text: &str) -> String {
    let bidi = |c: char| matches!(c, '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
    text.chars().filter(|c| !c.is_control() && !bidi(*c)).collect()
}

/// One line of origin text, cut on the left when too long, so the end of the host
/// (the part that names the site) always stays visible.
pub(crate) fn cut_left<E: Styled>(el: E) -> E {
    el.overflow_hidden().whitespace_nowrap().text_ellipsis_start()
}

#[cfg(test)]
#[test]
fn host_of_shows_the_real_host() {
    assert_eq!(host_of("https://a.com@b.com/"), "b.com");
    assert_eq!(host_of("https://user:pw@b.com:8443/x"), "b.com:8443");
    assert_eq!(host_of("https://www.b.com:443/x?y#z"), "b.com");
    assert_eq!(host_of("http://b.com:80"), "b.com");
    assert_eq!(host_of("https://bücher.example/"), "xn--bcher-kva.example");
    let long = format!("{}.evil.example", "a".repeat(240));
    assert_eq!(host_of(&format!("https://{long}/")), long);
    for none in ["data:text/html,x", "file:///tmp/a.html", "about:blank", "not a url", ""] {
        assert_eq!(host_of(none), "", "{none}");
    }
}

pub(crate) fn tab_title(tab: &Tab) -> &str {
    if tab.title.is_empty() {
        &tab.url
    } else {
        &tab.title
    }
}

impl<H: WebHost> Render for Browser<H> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Before the tick, so a changed look starts its fade in this frame.
        self.sync_dark(window);
        // A drag that ended anywhere but on the lists leaves its slot behind.
        if !cx.has_active_drag() {
            self.drop_at = None;
            self.tab_drag = false;
        }
        self.tick_motion(window, cx);
        self.share_session(cx);
        let title = self.window_title();
        if title != self.window_title {
            window.set_window_title(&title);
            self.window_title = title;
        }
        crate::theme::set_ascii(self.settings.chrome == baa_model::ChromeStyle::Ascii);
        self.push_webui_skin();
        if let Some(view) = self.fullscreen_view(window, cx) {
            self.track_shelf_drags(false, window, cx);
            return self.register_actions(view, cx);
        }
        let left = self.side() == SidebarSide::Left;
        let lights = self.lights_at();
        if self.lights != Some(lights) {
            self.lights = Some(lights);
            move_lights(window, lights);
        }
        let theme = self.theme();
        let strip = crate::sidebar::title_strip(&self.window_title, &theme, window);
        if let Some(onboarding) = &self.onboarding {
            return div().size_full().relative().child(onboarding.clone()).children(strip);
        }
        let card = !self.docked() && (self.reveal.value() > 0.001 || self.reveal_hovered());
        self.track_shelf_drags(true, window, cx);
        let sidebar = self.render_sidebar(&theme, window, cx);
        // The sidebar runs the window's full height: on the left it starts with the traffic
        // lights' row, on the right with the header's height left empty.
        let top = if left {
            self.render_sidebar_top(&theme, card, cx).into_any_element()
        } else {
            crate::sidebar::drag_strip(div().flex_none().h(px(HEADER_H))).into_any_element()
        };
        let sidebar = div()
            .size_full()
            .flex()
            .flex_col()
            .child(top)
            .child(div().flex_1().min_h_0().child(sidebar));
        let sidebar = self.shelf_drop_area(sidebar, cx).into_any_element();
        // A prompt is about the page, so it never shows over a map, nor under one. A trail that is
        // gone (forgotten, cleared) has none.
        if self.trails.map.is_some() && (self.prompt_shown() || self.open_trail().is_none()) {
            cx.defer_in(window, |this, window, cx| this.close_map(window, cx));
        }
        let map = if self.prompt_shown() { None } else { self.render_trail_map(&theme, window, cx) };
        let page = match map {
            Some(map) => map,
            None => self.render_page(&theme, window, cx).into_any_element(),
        };
        // One sidebar element: docked, or in the reveal card while that is out.
        let (docked, reveal) = if self.docked() {
            (Some(sidebar), None)
        } else if self.reveal.value() > 0.001 || self.reveal_hovered() {
            (None, Some(self.render_reveal(Some(sidebar), &theme)))
        } else {
            (Some(sidebar), Some(self.render_reveal(None, &theme)))
        };
        let peek = self.render_peek(window, cx);
        let hover_card = self.render_hover_card(window, cx);
        let bar = match (&self.bar, &self.closing_bar) {
            (Some(bar), _) => Some(self.render_command_bar(bar, true, &theme, window, cx)),
            (None, Some(bar)) => Some(self.render_command_bar(bar, false, &theme, window, cx)),
            _ => None,
        };
        let popover = self.render_popover(&theme, cx);
        let history = self.render_history_menu(cx);
        // The sidebar brings its own padding; collapsed, the page gets the inset.
        let docked_w = self.sidebar_w.value().max(0.0);
        let edge = INSET * (1.0 - docked_w / SIDEBAR_WIDTH).clamp(0.0, 1.0);
        let right = !left;
        // Above the page: the window controls only where the sidebar does not show them (room
        // for the traffic lights only on the right; on the left they are hidden while collapsed).
        let controls = match (right, self.docked()) {
            (true, _) => Some(58.),
            (false, false) => Some(0.),
            (false, true) => None,
        };
        self.tick_glow(window, cx);
        self.sync_top_color(window, cx);
        let header = self.render_header(&theme, controls, cx);
        let root = div()
            .key_context("Browser")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_extension_key))
            .child({
                // Every move in the window, even over overlays that occlude the root.
                let track = cx.listener(|this, e: &gpui::MouseMoveEvent, window, cx| {
                    this.track_reveal(e.position, window, cx);
                    this.track_card(e.position, cx);
                });
                gpui::canvas(|_, _, _| {}, move |_, _, window, _| {
                    window.on_mouse_event(move |e: &gpui::MouseMoveEvent, phase, window, cx| {
                        if phase == gpui::DispatchPhase::Bubble {
                            track(e, window, cx);
                        }
                    })
                })
                .absolute()
                .size_0()
            })
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(gradient_fill(&theme))
            .text_color(theme.ink)
            .text_size(px(13.))
            .when(crate::theme::ascii(), |d| d.font_family(crate::theme::MONO).text_size(px(12.5)))
            .children(mid_stop(&theme, 0.))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .when(right, |d| d.flex_row_reverse())
                    .pt(px(crate::sidebar::CAPTION_H))
                    .pb(px(INSET))
                    .when(right, |d| d.pl(px(INSET)).pr(px(edge)))
                    .when(!right, |d| d.pr(px(INSET)).pl(px(edge)))
                    .child(
                        div()
                            .flex_shrink_0()
                            .h_full()
                            .w(px(docked_w))
                            .overflow_hidden()
                            .children(docked),
                    )
                    .child(div().flex_1().min_w_0().h_full().flex().flex_col().child(header).child(page)),
            )
            .children(reveal.into_iter().flatten())
            .children(self.shelf_drop_edge())
            .children(peek)
            .children(hover_card)
            .children(bar)
            .children(self.render_toast(cx))
            .children(self.render_new_tab_cue())
            .children(popover)
            .children(history)
            .children(self.space_picker.as_ref().map(|p| p.render()))
            .children(self.render_agent_ask(&theme, cx))
            .children(self.render_tosses(&theme, cx))
            .children(strip);
        let has_field = self.input_field().is_some();
        let root = input::wire(root, &self.input_focus, has_field, window, cx, Self::input_field, Self::on_input_key);
        let has_field = self.library.is_some();
        let root = input::wire(root, &self.library_focus, has_field, window, cx, |b| b.library.as_mut().map(|l| &mut l.search), Self::on_library_key);
        let naming = self.trails.map.as_ref().filter(|m| m.name.is_some()).map(|m| m.name_focus.clone());
        let root = match naming {
            Some(focus) => input::wire(root, &focus, true, window, cx, |b| b.trails.map.as_mut()?.name.as_mut(), Self::on_trail_name_key),
            None => root,
        };
        let root = self.register_actions(root, cx);
        if self.peek.as_ref().is_some_and(|p| p.asks.dialog.is_none()) {
            root.on_action(cx.listener(|this, _: &ClosePeek, window, cx| {
                if this.bar.is_none() {
                    this.close_peek(window, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &ExpandPeek, window, cx| this.expand_peek(window, cx)))
        } else if self.popover.is_some() {
            // Escape; bound only while there is something to close, so pages keep it otherwise.
            root.on_action(cx.listener(|this, _: &ClosePeek, window, cx| this.close_overlays(window, cx)))
        } else {
            root
        }
    }
}

impl<H: WebHost> gpui::Focusable for Browser<H> {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}
