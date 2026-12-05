//! The callback side: what BaaCore reports, queued onto gpui's executor and
//! routed to the page of the tab it is about.

use std::{
    cell::{Cell, OnceCell, RefCell},
    collections::HashMap,
    ffi::{c_char, c_int, c_void},
    path::PathBuf,
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use gpui::{AsyncApp, Context, WeakEntity};
use objc2::runtime::AnyObject;

use super::{
    ffi::{self, Callbacks, Core, Profile, TabId, TabState},
    from_c,
    host::permissions_of,
    menu::{present_menu, Row},
    native,
    page::CorePage,
    PageKind, Shared, Snapshot,
};
use crate::{
    Account, Callback, ChromeTabs, DangerKind, DialogKind, DownloadState, Downloads, ExclusiveKind, MediaAction, PageEvent, SuggestUpdate, SwipePhase,
    SignIns, Suggestion, ProfileId, ExtensionsChanged, ExtensionActionChanged, ExtensionActionsChanged, ExtensionPopupOpened,
    ExtensionPopups,
};

fn tell<T: 'static>(slot: &RefCell<Option<WeakEntity<T>>>, cx: &mut AsyncApp, f: impl FnOnce(&mut T, &mut Context<T>)) {
    let entity = slot.borrow().clone();
    if let Some(entity) = entity {
        entity
            .update(cx, |entity, cx| {
                f(entity, cx);
                cx.notify();
            })
            .ok();
    }
}

/// `BAA_ACCOUNT_*` bits.
pub(super) const ACCOUNTS: [(u32, Account); 3] = [
    (ffi::ACCOUNT_GOOGLE, Account::Google),
    (ffi::ACCOUNT_MICROSOFT, Account::Microsoft),
    (ffi::ACCOUNT_GITHUB, Account::GitHub),
];

/// `BAA_MEDIA_*` bits.
pub(super) const MEDIA_ACTIONS: [(u32, MediaAction); 6] = [
    (ffi::MEDIA_PLAY, MediaAction::Play),
    (ffi::MEDIA_PAUSE, MediaAction::Pause),
    (ffi::MEDIA_NEXT, MediaAction::Next),
    (ffi::MEDIA_PREVIOUS, MediaAction::Previous),
    (ffi::MEDIA_PICTURE_IN_PICTURE, MediaAction::PictureInPicture),
    (ffi::MEDIA_EXIT_PICTURE_IN_PICTURE, MediaAction::ExitPictureInPicture),
];

/// How long a tab Chrome opened waits for the UI to take it before it is closed.
/// Long: a background open is taken only once its tab is activated, and a
/// miss opens only http(s) URLs (`create_page`).
pub(super) const ADOPTION_EXPIRY: Duration = Duration::from_secs(10 * 60);

/// A tab Chrome opened that baa has not taken yet.
struct Pending {
    tab: TabId,
    profile: *mut Profile,
    url: String,
}

/// Calls Chrome has not answered yet, by the id it was given.
pub(super) struct Waiting<T> {
    next: Cell<u64>,
    by_id: RefCell<HashMap<u64, T>>,
}

impl<T> Waiting<T> {
    fn new() -> Self {
        Self { next: Cell::new(1), by_id: RefCell::default() }
    }

    pub(super) fn add(&self, waiting: T) -> u64 {
        let id = self.next.replace(self.next.get() + 1);
        self.by_id.borrow_mut().insert(id, waiting);
        id
    }

    /// An id nobody waits for (answered already, or never asked) gives none.
    fn take(&self, id: u64) -> Option<T> {
        self.by_id.borrow_mut().remove(&id)
    }
}

/// A tab baa shows: its shared half, and its gpui entity unless it has none
/// (the settings sheet), when only its view is followed.
pub(super) struct Live {
    pub(super) shared: Rc<Shared>,
    pub(super) page: Option<WeakEntity<CorePage>>,
}

/// The callback side. `ctx` of every callback points at it; it lives for the
/// process. Callbacks may run inside any `baa_*` call, so they only record
/// plain data here and queue the rest for the next turn of gpui's executor.
pub(super) struct Dispatch {
    pub(super) core: &'static Core,
    /// Before [`CoreRuntime::start`] there is none and callbacks do nothing;
    /// Chrome makes no tabs of its own then (`--no-startup-window`).
    pub(super) app: RefCell<Option<AsyncApp>>,
    pub(super) tabs: RefCell<HashMap<TabId, Live>>,
    pending: RefCell<Vec<Pending>>,
    /// Popups the engine opened itself, until the UI takes them; `url` is the extension id.
    popups: RefCell<Vec<Pending>>,
    pub(super) early_sizes: RefCell<HashMap<TabId, gpui::Size<gpui::Pixels>>>,
    /// A pending tab's or popup's dialog, until the UI takes it: a tab Chrome opened for an
    /// app link asks to open the app before that. One per tab, as the UI shows one.
    pub(super) early_dialogs: RefCell<HashMap<TabId, crate::Dialog>>,
    pub(super) chrome_tabs: RefCell<Option<WeakEntity<ChromeTabs>>>,
    pub(super) downloads: RefCell<Option<WeakEntity<Downloads>>>,
    pub(super) sign_ins: RefCell<Option<WeakEntity<SignIns>>>,
    pub(super) extensions_changed: RefCell<Option<WeakEntity<ExtensionsChanged>>>,
    pub(super) extension_actions_changed: RefCell<Option<WeakEntity<ExtensionActionsChanged>>>,
    pub(super) extension_popups: RefCell<Option<WeakEntity<ExtensionPopups>>>,
    /// The open profiles, for callbacks that name one by handle.
    pub(super) profile_ids: RefCell<HashMap<*mut Profile, ProfileId>>,
    pub(super) clears: Waiting<Callback<()>>,
    pub(super) unpacked: Waiting<Callback<Result<String, String>>>,
    /// The one query whose results still count: its id and whom to tell.
    autocomplete: RefCell<Option<(u64, SuggestUpdate)>>,
    next_autocomplete: Cell<u64>,
    /// `--user-data-dir`.
    pub(super) root: OnceCell<PathBuf>,
    /// `Settings::page_scheme`, kept as the user chose it until it is sent to the engine.
    pub(super) page_scheme: Cell<baa_model::PageScheme>,
    pub(super) webkit: super::webkit::Engine,
    /// Dark Reader's settings while it is on.
    pub(super) dark: RefCell<Option<baa_model::DarkReader>>,
    /// The init script of each tab baa made or took.
    pub(super) inits: RefCell<HashMap<TabId, super::dark::Init>>,
}

impl Dispatch {
    pub(super) fn new(core: &'static Core) -> Self {
        Self {
            core,
            app: RefCell::default(),
            tabs: RefCell::default(),
            pending: RefCell::default(),
            popups: RefCell::default(),
            early_sizes: RefCell::default(),
            early_dialogs: RefCell::default(),
            chrome_tabs: RefCell::default(),
            downloads: RefCell::default(),
            sign_ins: RefCell::default(),
            extensions_changed: RefCell::default(),
            extension_actions_changed: RefCell::default(),
            extension_popups: RefCell::default(),
            profile_ids: RefCell::default(),
            clears: Waiting::new(),
            unpacked: Waiting::new(),
            autocomplete: RefCell::default(),
            next_autocomplete: Cell::new(1),
            root: OnceCell::new(),
            page_scheme: Cell::default(),
            webkit: Default::default(),
            dark: RefCell::default(),
            inits: RefCell::default(),
        }
    }

    pub(super) fn queue(&self, f: impl FnOnce(&mut AsyncApp) + 'static) {
        let app = self.app.borrow().clone();
        if let Some(app) = app {
            app.spawn(async move |cx| f(cx)).detach();
        }
    }

    /// Next turn, so the answer never lands inside the call that asked. An id
    /// nobody waits for is ignored.
    pub(super) fn finish_clear(&'static self, id: u64) {
        self.queue(move |cx| {
            let done = self.clears.take(id);
            if let Some(done) = done {
                cx.update(|cx| done((), cx));
            }
        });
    }

    pub(super) fn finish_unpacked(&'static self, id: u64, result: Result<String, String>) {
        self.queue(move |cx| {
            let done = self.unpacked.take(id);
            if let Some(done) = done {
                cx.update(|cx| done(result, cx));
            }
        });
    }

    /// A new query replaces the last; returns the id to give Chrome.
    pub(super) fn autocomplete_started(&self, update: SuggestUpdate) -> u64 {
        let id = self.next_autocomplete.replace(self.next_autocomplete.get() + 1);
        *self.autocomplete.borrow_mut() = Some((id, update));
        id
    }

    /// Matches for query `id`, next turn. Late results of a replaced query are
    /// dropped, and so is the callback once Chrome is done.
    fn autocompleted(&'static self, id: u64, list: Vec<Suggestion>, done: bool) {
        self.queue(move |cx| {
            // Out of the cell while it runs: `update` may start the next query.
            let current = self.autocomplete.borrow_mut().take_if(|(current, _)| *current == id);
            let Some((_, mut update)) = current else { return };
            cx.update(|cx| update(list, cx));
            if !done {
                // A query `update` started wins.
                self.autocomplete.borrow_mut().get_or_insert((id, update));
            }
        });
    }

    /// The gpui entity of `tab`; none for an unknown tab or one without.
    pub(super) fn page_of(&self, tab: TabId) -> Option<WeakEntity<CorePage>> {
        self.tabs.borrow().get(&tab)?.page.clone()
    }

    /// Runs `f` on the page of `tab` next turn; nothing for an unknown tab.
    pub(super) fn on_page(&self, tab: TabId, f: impl FnOnce(&mut CorePage, &mut Context<CorePage>) + 'static) {
        if let Some(page) = self.page_of(tab) {
            self.queue(move |cx| {
                page.update(cx, f).ok();
            });
        }
    }

    fn chrome_tab(&self, url: String, cx: &mut AsyncApp) {
        tell(&self.chrome_tabs, cx, |tabs, _| tabs.0.push(url));
    }

    fn tab_created(
        &'static self,
        tab: TabId,
        opener: TabId,
        profile: *mut Profile,
        url: String,
        background: bool,
        from_user_gesture: bool,
    ) {
        let Some(app) = self.app.borrow().clone() else { return };
        if profile.is_null() {
            // A profile baa never opened: no page of ours can show it.
            self.queue(move |cx| {
                (self.core.tab_close)(tab);
                self.chrome_tab(url, cx);
            });
            return;
        }
        self.pending.borrow_mut().push(Pending { tab, profile, url: url.clone() });
        let opener = self.page_of(opener);
        self.queue(move |cx| {
            let requested = PageEvent::OpenRequested { url: url.clone(), from_user_gesture, background };
            let delivered = opener.and_then(|page| page.update(cx, |_, cx| cx.emit(requested)).ok());
            if delivered.is_none() {
                self.chrome_tab(url, cx);
            } else if !background {
                // The UI takes it (create_page) while handling the event, or
                // not at all: a tab nobody shows must not linger.
                cx.update(|cx| cx.defer(move |_| self.expire(tab)));
            }
        });
        app.spawn(async move |cx| {
            cx.background_executor().timer(ADOPTION_EXPIRY).await;
            self.expire(tab);
        })
        .detach();
    }

    /// Closes the pending tab or popup unless it was adopted meanwhile; ids are
    /// never reused, so a late timer cannot hit a later tab.
    fn expire(&self, tab: TabId) {
        for list in [&self.pending, &self.popups] {
            let mut list = list.borrow_mut();
            if let Some(at) = list.iter().position(|p| p.tab == tab) {
                list.remove(at);
                drop(list);
                return (self.core.tab_close)(tab);
            }
        }
    }

    /// A tab's snapshot. A changed view is swapped in now: Chrome frees the
    /// old one as soon as this callback returns.
    fn tab_state(&self, tab: TabId, snapshot: Snapshot) {
        self.navigated(tab, &snapshot.url);
        let live = self.tabs.borrow().get(&tab).map(|l| (l.shared.clone(), l.page.clone()));
        let Some((shared, page)) = live else { return };
        let view_changed = shared.container.swap_page(snapshot.view);
        if view_changed {
            shared.drag.take();
        }
        if let Some(page) = page {
            self.queue(move |cx| {
                page.update(cx, |page, cx| page.apply(snapshot, view_changed, cx)).ok();
            });
        }
    }

    /// A download started or changed. The first sight of one also tells the
    /// page it came from.
    fn download(&'static self, tab: TabId, download: crate::Download) {
        let page = self.page_of(tab);
        self.queue(move |cx| {
            let list = self.downloads.borrow().clone();
            let new = list.and_then(|list| {
                list.update(cx, |list, cx| {
                    let new = list.items.iter().all(|d| d.id != download.id);
                    list.upsert(download);
                    cx.notify();
                    new
                })
                .ok()
            });
            if let (Some(true), Some(page)) = (new, page) {
                page.update(cx, |_, cx| cx.emit(PageEvent::DownloadStarted)).ok();
            }
        });
    }

    /// A Space's profile signed in to `bit`'s account. An incognito one never counts, even
    /// if the engine sent it: nothing about it may reach the settings.
    pub(super) fn signed_in(&'static self, profile: *mut Profile, bit: u32) {
        let id = self.profile_ids.borrow().get(&profile).copied();
        let account = ACCOUNTS.iter().find(|(b, _)| *b == bit).map(|(_, a)| *a);
        let (Some(id), Some(account)) = (id, account) else { return };
        if super::profiles::is_ephemeral(id) {
            return;
        }
        self.queue(move |cx| tell(&self.sign_ins, cx, |list, _| list.0.push((id, account))));
    }

    /// Like [`Self::signed_in`]: an incognito profile has no extensions of its own to list.
    pub(super) fn extensions_changed(&'static self, profile: *mut Profile) {
        let Some(id) = self.profile_ids.borrow().get(&profile).copied() else { return };
        if super::profiles::is_ephemeral(id) {
            return;
        }
        self.queue(move |cx| tell(&self.extensions_changed, cx, |_, cx| cx.emit(id)));
    }

    /// May come inside a `baa_*` call, whose caller may hold any of these cells:
    /// nothing is looked up until the next turn.
    fn extension_action(&'static self, profile: *mut Profile, extension_id: String, tab: TabId) {
        self.queue(move |cx| {
            let Some(profile) = self.profile_ids.borrow().get(&profile).copied() else { return };
            let page = match tab {
                0 => None,
                tab => match self.page_of(tab) {
                    Some(page) => Some(page.entity_id()),
                    None => return,
                },
            };
            let changed = ExtensionActionChanged { profile, extension_id, page };
            tell(&self.extension_actions_changed, cx, |_, cx| cx.emit(changed));
        });
    }

    /// The UI takes it (`create_popup`) while handling the event, or it is closed.
    fn extension_popup_opened(&'static self, profile: *mut Profile, extension_id: String, tab: TabId) {
        let Some(id) = self.profile_ids.borrow().get(&profile).copied() else {
            return self.queue(move |_| (self.core.tab_close)(tab));
        };
        self.popups.borrow_mut().push(Pending { tab, profile, url: extension_id.clone() });
        self.queue(move |cx| {
            // It closed meanwhile: a create_popup now would open a new one.
            if !self.popups.borrow().iter().any(|p| p.tab == tab) {
                return;
            }
            let opened = ExtensionPopupOpened { profile: id, extension_id };
            tell(&self.extension_popups, cx, |_, cx| cx.emit(opened));
            cx.update(|cx| cx.defer(move |_| self.expire(tab)));
        });
    }

    /// A menu is open in the page; a page that is gone gets it closed.
    fn context_menu(&'static self, tab: TabId, id: u64, x: f32, y: f32, rows: Vec<Row>) {
        let live = self.tabs.borrow().get(&tab).map(|l| (l.shared.clone(), l.page.clone()));
        self.queue(move |cx| match live {
            Some((_, Some(page))) => {
                if page.update(cx, |page, cx| page.show_context_menu(id, x, y, rows, cx)).is_err() {
                    (self.core.context_menu_done)(id, -1);
                }
            }
            // The sheet has no entity: its menu opens over its view, and Inspect
            // goes to Chrome's own window like a popup's.
            Some((shared, None)) => present_menu(shared, id, x, y, rows, PageKind::Popup, || {}),
            None => (self.core.context_menu_done)(id, -1),
        });
    }

    pub(super) fn take_pending(&self, profile: *mut Profile, url: &str) -> Option<TabId> {
        take(&self.pending, profile, url)
    }

    fn is_pending(&self, tab: TabId) -> bool {
        self.pending.borrow().iter().chain(self.popups.borrow().iter()).any(|p| p.tab == tab)
    }

    pub(super) fn take_popup(&self, profile: *mut Profile, extension_id: &str) -> Option<TabId> {
        take(&self.popups, profile, extension_id)
    }

    fn tab_closed(&self, tab: TabId, reason: c_int) {
        self.pending.borrow_mut().retain(|p| p.tab != tab);
        self.popups.borrow_mut().retain(|p| p.tab != tab);
        self.early_sizes.borrow_mut().remove(&tab);
        self.early_dialogs.borrow_mut().remove(&tab);
        self.inits.borrow_mut().remove(&tab);
        let Some(live) = self.tabs.borrow_mut().remove(&tab) else { return };
        // Now, not next turn: its view is freed once this callback returns.
        live.shared.release();
        // The sheet has no entity to tell; it notices through `Shared::tab`.
        let Some(page) = live.page else { return };
        // The UI closed it itself, or ⌘Q closes every tab and the session must keep them.
        if matches!(reason, ffi::CLOSED_BY_APP | ffi::CLOSED_BY_QUIT) {
            return;
        }
        self.queue(move |cx| {
            page.update(cx, |_, cx| cx.emit(PageEvent::Closed)).ok();
        });
    }
}

fn take(list: &RefCell<Vec<Pending>>, profile: *mut Profile, key: &str) -> Option<TabId> {
    let mut list = list.borrow_mut();
    let at = list.iter().position(|p| p.profile == profile && p.url == key)?;
    Some(list.remove(at).tab)
}

pub(super) fn callbacks() -> Callbacks {
    unsafe fn dispatch(ctx: *mut c_void) -> &'static Dispatch {
        unsafe { &*(ctx as *const Dispatch) }
    }
    extern "C" fn key(_: *mut c_void, event: *mut c_void, after_page: bool) -> bool {
        let event = event.cast::<AnyObject>();
        if !after_page {
            return native::offer_key_equivalent(event);
        }
        // Editing shortcuts the page left alone go to the page's view as edit
        // actions: no Chrome window or menu behind it would run them.
        native::edit_action(event).is_some_and(native::send_edit_action)
    }
    extern "C" fn tab_created(
        ctx: *mut c_void,
        tab: TabId,
        opener: TabId,
        profile: *mut Profile,
        url: *const c_char,
        background: bool,
        user_gesture: bool,
    ) {
        unsafe { dispatch(ctx).tab_created(tab, opener, profile, super::skin::to_baa(from_c(url)), background, user_gesture) }
    }
    extern "C" fn tab_state(ctx: *mut c_void, tab: TabId, state: *const TabState) {
        let snapshot = Snapshot::from_c(unsafe { &*state });
        unsafe { dispatch(ctx) }.tab_state(tab, snapshot);
    }
    extern "C" fn tab_favicon(ctx: *mut c_void, tab: TabId, icon_url: *const c_char, png: *const u8, len: usize) {
        let url = unsafe { from_c(icon_url) };
        let png = Arc::new(if png.is_null() { Vec::new() } else { unsafe { std::slice::from_raw_parts(png, len) }.to_vec() });
        unsafe { dispatch(ctx) }.on_page(tab, move |_, cx| cx.emit(PageEvent::FaviconImage { url, png }));
    }
    extern "C" fn dialog(ctx: *mut c_void, tab: TabId, id: u64, dialog: *const ffi::Dialog) {
        let dialog = unsafe { &*dialog };
        let d = unsafe { dispatch(ctx) };
        let kind = dialog_kind(dialog.kind);
        let quitting = matches!(kind, DialogKind::BeforeUnload { .. }) && (d.core.is_quitting)();
        let waiting = !quitting && d.page_of(tab).is_none() && d.is_pending(tab);
        if !waiting && (quitting || d.page_of(tab).is_none()) {
            // ⌘Q waits on a leave-site question nobody would answer for a hidden
            // tab; a page with no UI (the sheet) cannot ask. Answered next turn:
            // Chrome is inside its dialog code now, and may not have recorded the id yet.
            d.queue(move |_| d.core.answer_ok(id, quitting));
            return;
        }
        let dialog = unsafe {
            crate::Dialog {
                id,
                kind,
                message: from_c(dialog.message),
                default_text: from_c(dialog.default_text),
                title: from_c(dialog.title),
                ok_label: from_c(dialog.ok_label),
                cancel_label: from_c(dialog.cancel_label),
                check_label: from_c(dialog.check_label),
            }
        };
        if waiting {
            if let Some(old) = d.early_dialogs.borrow_mut().insert(tab, dialog) {
                d.queue(move |_| d.core.answer_ok(old.id, false));
            }
            return;
        }
        d.on_page(tab, move |_, cx| cx.emit(PageEvent::Dialog(dialog)));
    }
    extern "C" fn tab_closed(ctx: *mut c_void, tab: TabId, reason: c_int) {
        unsafe { dispatch(ctx) }.tab_closed(tab, reason);
    }
    extern "C" fn permission(ctx: *mut c_void, tab: TabId, id: u64, origin: *const c_char, kinds: u32) {
        let origin = unsafe { from_c(origin) };
        let kinds = permissions_of(kinds);
        let d = unsafe { dispatch(ctx) };
        if d.page_of(tab).is_none() {
            d.queue(move |_| d.core.answer_ok(id, false));
            return;
        }
        d.on_page(tab, move |_, cx| cx.emit(PageEvent::PermissionRequested { id, origin, kinds }));
    }
    extern "C" fn request_closed(ctx: *mut c_void, tab: TabId, id: u64) {
        let d = unsafe { dispatch(ctx) };
        if d.early_dialogs.borrow().get(&tab).is_some_and(|dialog| dialog.id == id) {
            d.early_dialogs.borrow_mut().remove(&tab);
        }
        d.on_page(tab, move |_, cx| cx.emit(PageEvent::AskClosed(id)));
    }
    extern "C" fn context_menu(
        ctx: *mut c_void,
        tab: TabId,
        id: u64,
        x: f32,
        y: f32,
        items: *const ffi::MenuItem,
        count: usize,
    ) {
        unsafe { dispatch(ctx) }.context_menu(tab, id, x, y, Row::from_c(items, count));
    }
    extern "C" fn download(ctx: *mut c_void, tab: TabId, download: *const ffi::Download) {
        let download = unsafe { &*download };
        let download = crate::Download {
            id: download.id,
            url: unsafe { from_c(download.url) },
            path: unsafe { from_c(download.path) },
            received_bytes: download.received_bytes,
            total_bytes: download.total_bytes,
            state: match download.state {
                ffi::DOWNLOAD_IN_PROGRESS => DownloadState::InProgress,
                ffi::DOWNLOAD_COMPLETE => DownloadState::Complete,
                _ => DownloadState::Canceled,
            },
            ephemeral: download.ephemeral,
            danger: if download.danger != 0 {
                Some(DangerKind::Dangerous)
            } else {
                download.insecure.then_some(DangerKind::Insecure)
            },
        };
        unsafe { dispatch(ctx) }.download(tab, download);
    }
    extern "C" fn resized(ctx: *mut c_void, tab: TabId, width: c_int, height: c_int) {
        let size = gpui::size(gpui::px(width as f32), gpui::px(height as f32));
        let d = unsafe { dispatch(ctx) };
        // An engine-opened popup reports its size before the UI has taken it.
        if !d.tabs.borrow().contains_key(&tab) {
            d.early_sizes.borrow_mut().insert(tab, size);
            return;
        }
        d.on_page(tab, move |_, cx| cx.emit(PageEvent::PreferredSize(size)));
    }
    extern "C" fn devtools_dock(ctx: *mut c_void, front: TabId, side: c_int) {
        let side = match side {
            ffi::DOCK_BOTTOM => "bottom",
            ffi::DOCK_LEFT => "left",
            ffi::DOCK_UNDOCKED => "undocked",
            _ => "right",
        };
        unsafe { dispatch(ctx) }.on_page(front, move |_, cx| cx.emit(PageEvent::DevToolsDock(side.into())));
    }
    extern "C" fn fullscreen(ctx: *mut c_void, tab: TabId, on: bool) {
        unsafe { dispatch(ctx) }.on_page(tab, move |_, cx| cx.emit(PageEvent::Fullscreen(on)));
    }
    extern "C" fn exclusive_access(ctx: *mut c_void, tab: TabId, origin: *const c_char, kind: c_int) {
        let origin = unsafe { from_c(origin) };
        let kind = match kind {
            ffi::EXCLUSIVE_FULLSCREEN => Some(ExclusiveKind::Fullscreen),
            ffi::EXCLUSIVE_POINTER_LOCK => Some(ExclusiveKind::PointerLock),
            ffi::EXCLUSIVE_KEYBOARD_LOCK => Some(ExclusiveKind::KeyboardLock),
            _ => None,
        };
        unsafe { dispatch(ctx) }.on_page(tab, move |_, cx| cx.emit(PageEvent::ExclusiveAccess { origin, kind }));
    }
    extern "C" fn find_result(ctx: *mut c_void, tab: TabId, active: c_int, count: c_int) {
        let (active, total) = (active.max(0) as u32, count.max(0) as u32);
        unsafe { dispatch(ctx) }.on_page(tab, move |_, cx| cx.emit(PageEvent::FindResult { active, total }));
    }
    extern "C" fn tab_group(ctx: *mut c_void, tab: TabId, group: u64, title: *const c_char) {
        let title = unsafe { from_c(title) };
        let group = (group != 0).then_some(group);
        unsafe { dispatch(ctx) }.on_page(tab, move |_, cx| cx.emit(PageEvent::GroupChanged { group, title }));
    }
    extern "C" fn autocomplete(ctx: *mut c_void, id: u64, matches: *const ffi::Match, count: usize, done: bool) {
        // Copied now: Chrome frees the array when this returns.
        let matches = if matches.is_null() { &[] } else { unsafe { std::slice::from_raw_parts(matches, count) } };
        let list = matches
            .iter()
            .map(|m| unsafe {
                Suggestion { url: from_c(m.url), text: from_c(m.contents), description: from_c(m.description), search: m.search }
            })
            .collect();
        unsafe { dispatch(ctx) }.autocompleted(id, list, done);
    }
    extern "C" fn clear_done(ctx: *mut c_void, id: u64) {
        unsafe { dispatch(ctx) }.finish_clear(id);
    }
    extern "C" fn load_unpacked_done(ctx: *mut c_void, id: u64, ok: bool, message: *const c_char) {
        let message = unsafe { from_c(message) };
        unsafe { dispatch(ctx) }.finish_unpacked(id, if ok { Ok(message) } else { Err(message) });
    }
    extern "C" fn cdp(ctx: *mut c_void, tab: TabId, id: u64, json: *const c_char) {
        let json = unsafe { from_c(json) };
        unsafe { dispatch(ctx) }.on_page(tab, move |page, cx| page.on_cdp(id, &json, cx));
    }
    extern "C" fn media(ctx: *mut c_void, tab: TabId, media: *const ffi::Media) {
        let raw = unsafe { &*media };
        let artwork = unsafe { from_c(raw.artwork_url) };
        let media = crate::Media {
            title: unsafe { from_c(raw.title) },
            artist: unsafe { from_c(raw.artist) },
            artwork: (!artwork.is_empty()).then_some(artwork),
            playing: raw.playing,
            actions: MEDIA_ACTIONS.iter().filter(|(bit, _)| raw.actions & bit != 0).map(|(_, a)| *a).collect(),
        };
        unsafe { dispatch(ctx) }.on_page(tab, move |_, cx| cx.emit(PageEvent::Media(media)));
    }
    extern "C" fn focus_requested(ctx: *mut c_void, tab: TabId) {
        unsafe { dispatch(ctx) }.on_page(tab, |_, cx| cx.emit(PageEvent::FocusRequested));
    }
    #[allow(clippy::too_many_arguments)]
    extern "C" fn swipe(
        ctx: *mut c_void,
        tab: TabId,
        phase: c_int,
        forward: bool,
        amount: f32,
        bgra: *const u8,
        width: c_int,
        height: c_int,
    ) {
        // Built now: the picture is borrowed only for this call, and on_page runs later.
        let event = swipe_event(phase, forward, amount, bgra, width, height);
        unsafe { dispatch(ctx) }.on_page(tab, move |_, cx| cx.emit(event));
    }
    extern "C" fn signed_in(ctx: *mut c_void, profile: *mut Profile, account: u32) {
        unsafe { dispatch(ctx) }.signed_in(profile, account);
    }
    extern "C" fn extensions_changed(ctx: *mut c_void, profile: *mut Profile) {
        unsafe { dispatch(ctx) }.extensions_changed(profile);
    }
    extern "C" fn target_url(ctx: *mut c_void, tab: TabId, url: *const c_char) {
        let url = super::skin::to_baa(unsafe { from_c(url) });
        unsafe { dispatch(ctx) }.on_page(tab, move |_, cx| cx.emit(PageEvent::TargetUrl(url)));
    }
    extern "C" fn extension_action(ctx: *mut c_void, profile: *mut Profile, extension_id: *const c_char, tab: TabId) {
        let extension_id = unsafe { from_c(extension_id) };
        unsafe { dispatch(ctx) }.extension_action(profile, extension_id, tab);
    }
    extern "C" fn extension_popup_opened(ctx: *mut c_void, profile: *mut Profile, extension_id: *const c_char, popup: TabId) {
        let extension_id = unsafe { from_c(extension_id) };
        unsafe { dispatch(ctx) }.extension_popup_opened(profile, extension_id, popup);
    }
    #[allow(clippy::too_many_arguments)]
    extern "C" fn code_field(
        ctx: *mut c_void,
        tab: TabId,
        id: u64,
        origin: *const c_char,
        top: *const c_char,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        shown: bool,
    ) {
        let (origin, top) = unsafe { (from_c(origin), from_c(top)) };
        let at = shown.then(|| gpui::Bounds::new(gpui::point(gpui::px(x), gpui::px(y)), gpui::size(gpui::px(w), gpui::px(h))));
        unsafe { dispatch(ctx) }.on_page(tab, move |_, cx| cx.emit(PageEvent::CodeField { id, origin, top, at }));
    }
    Callbacks {
        key,
        tab_created,
        tab_state,
        tab_favicon,
        dialog,
        tab_closed,
        permission,
        request_closed,
        context_menu,
        download,
        resized,
        devtools_dock,
        fullscreen,
        exclusive_access,
        find_result,
        tab_group,
        autocomplete,
        clear_done,
        load_unpacked_done,
        cdp,
        media,
        focus_requested,
        swipe,
        signed_in,
        extensions_changed,
        target_url,
        extension_action,
        extension_popup_opened,
        code_field,
    }
}

/// The swipe callback as an event. The picture is copied now: Chrome frees it when the call returns.
pub(super) fn swipe_event(phase: c_int, forward: bool, amount: f32, bgra: *const u8, width: c_int, height: c_int) -> PageEvent {
    let phase = match phase {
        ffi::SWIPE_BEGAN => {
            let picture = (!bgra.is_null() && width > 0 && height > 0).then(|| {
                let len = width as usize * height as usize * 4;
                let pixels = unsafe { std::slice::from_raw_parts(bgra, len) }.to_vec();
                crate::SwipePicture { width: width as u32, height: height as u32, bgra: std::sync::Arc::new(pixels) }
            });
            SwipePhase::Began(picture)
        }
        ffi::SWIPE_DONE => SwipePhase::Done,
        ffi::SWIPE_CANCELLED => SwipePhase::Cancelled,
        _ => SwipePhase::Changed, // ffi::SWIPE_CHANGED
    };
    PageEvent::Swipe { phase, forward, amount: amount.clamp(0.0, 1.0) }
}

fn dialog_kind(raw: c_int) -> DialogKind {
    match raw {
        ffi::DIALOG_CONFIRM => DialogKind::Confirm,
        ffi::DIALOG_PROMPT => DialogKind::Prompt,
        ffi::DIALOG_BEFOREUNLOAD => DialogKind::BeforeUnload { is_reload: false },
        ffi::DIALOG_BEFOREUNLOAD_RELOAD => DialogKind::BeforeUnload { is_reload: true },
        ffi::DIALOG_AUTH => DialogKind::Auth,
        ffi::DIALOG_EXTERNAL_PROTOCOL => DialogKind::ExternalProtocol,
        ffi::DIALOG_UNRESPONSIVE => DialogKind::Unresponsive,
        ffi::DIALOG_EXTENSION_INSTALL => DialogKind::ExtensionInstall,
        _ => DialogKind::Alert,
    }
}
