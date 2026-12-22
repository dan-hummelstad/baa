//! The dispatch and page logic against a fake `Core`: Rust stubs record what
//! BaaCore would have been asked, tabs are fake pointers.

use std::{cell::RefCell, ffi::CString};

use gpui::{div, IntoElement, Render, TestAppContext, WindowHandle};
#[cfg(target_os = "macos")]
use objc2::{class, msg_send};

use std::{
    cell::Cell,
    ffi::{c_char, c_int, c_void, CStr},
    sync::Arc,
    time::Duration,
};

use gpui::{Context, Entity, Window};

use super::{
    dispatch::{callbacks, Dispatch, ADOPTION_EXPIRY},
    ffi::{Callbacks, Core, Profile, TabId},
    from_c,
    host::CoreWebHost,
    menu::{menu_answer, menu_tree, Row},
    page::CorePage,
    *,
};
use crate::{
    DangerKind, Dialog, DialogAnswer, DialogKind, DownloadState, ExclusiveKind, ExtensionChange, MenuItem, PageEvent, PageHandle, Permission, PermissionState,
    ProfileId, SiteAccess, WebHost,
};

thread_local! {
    static CALLS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static NEXT: Cell<usize> = const { Cell::new(0x1000) };
    static NEXT_TAB: Cell<u64> = const { Cell::new(1) };
    /// What the fake `baa_tab_get_state` reports as the tab's view and url.
    static FIRST_VIEW: Cell<*mut native::View> = const { Cell::new(std::ptr::null_mut()) };
    static FIRST_URL: Cell<&'static CStr> = const { Cell::new(c"") };
    static QUITTING: Cell<bool> = const { Cell::new(false) };
    static SITE_STATE: Cell<c_int> = const { Cell::new(0) };
    /// What the fake `baa_profile_site_rules` visits.
    static SITE_RULES: RefCell<Vec<(String, c_int)>> = const { RefCell::new(Vec::new()) };
    static DEFAULT_BROWSER: Cell<bool> = const { Cell::new(false) };
    static POPUP_NULL: Cell<bool> = const { Cell::new(false) };
    /// What the fake `baa_profile_extensions` lists.
    static EXTENSIONS: RefCell<Vec<FakeExtension>> = const { RefCell::new(Vec::new()) };
    static ACTIONS: RefCell<Vec<ffi::Action>> = const { RefCell::new(Vec::new()) };
    static COMMANDS: RefCell<Vec<ffi::Command>> = const { RefCell::new(Vec::new()) };
    /// Set: the fake `baa_profile_extension_actions` sends `extension_action` to this ctx from inside.
    static ACTION_INSIDE: Cell<*mut c_void> = const { Cell::new(std::ptr::null_mut()) };
}

fn log(call: String) {
    CALLS.with(|c| c.borrow_mut().push(call));
}

fn calls(prefix: &str) -> Vec<String> {
    CALLS.with(|c| c.borrow().iter().filter(|c| c.starts_with(prefix)).cloned().collect())
}

fn fresh<T>() -> *mut T {
    NEXT.with(|n| n.replace(n.get() + 0x10)) as *mut T
}

fn fresh_tab() -> TabId {
    NEXT_TAB.with(|n| n.replace(n.get() + 1))
}

fn arg(ptr: *const c_char) -> String {
    unsafe { from_c(ptr) }
}

extern "C" fn install_app(_: c_int, _: *const *const c_char, _: *const Callbacks, _: *mut c_void) {}
#[cfg(target_os = "windows")]
extern "C" fn run(_: *const ffi::WinLoop, _: *mut c_void) -> c_int {
    0
}
#[cfg(target_os = "windows")]
extern "C" fn quit() {}
extern "C" fn exit_code() -> c_int {
    0
}
extern "C" fn is_quitting() -> bool {
    QUITTING.with(Cell::get)
}
extern "C" fn profile_open(name: *const c_char) -> *mut Profile {
    log(format!("profile_open {}", arg(name)));
    fresh()
}
extern "C" fn profile_open_ephemeral() -> *mut Profile {
    log("profile_open_ephemeral".into());
    fresh()
}
extern "C" fn profile_close(profile: *mut Profile) {
    log(format!("profile_close {profile:?}"));
}
extern "C" fn tab_create(profile: *mut Profile, url: *const c_char) -> TabId {
    log(format!("tab_create {profile:?} {}", arg(url)));
    fresh_tab()
}
extern "C" fn tab_close(tab: TabId) {
    log(format!("tab_close {tab:?}"));
}
extern "C" fn pref_set_bool(profile: *mut Profile, name: *const c_char, value: bool) -> bool {
    log(format!("pref_set_bool {profile:?} {} {value}", arg(name)));
    true
}
extern "C" fn pref_set_int(profile: *mut Profile, name: *const c_char, value: c_int) -> bool {
    log(format!("pref_set_int {profile:?} {} {value}", arg(name)));
    true
}
extern "C" fn pref_set_string(profile: *mut Profile, name: *const c_char, value: *const c_char) -> bool {
    log(format!("pref_set_string {profile:?} {} {}", arg(name), arg(value)));
    true
}
extern "C" fn profile_set_default_zoom(_: *mut Profile, factor: f64) {
    log(format!("profile_set_default_zoom {factor}"));
}
extern "C" fn profile_set_search_engine(_: *mut Profile, name: *const c_char, keyword: *const c_char, url: *const c_char) -> bool {
    log(format!("profile_set_search_engine {} {} {}", arg(name), arg(keyword), arg(url)));
    true
}
extern "C" fn profile_site_rules(_: *mut Profile, kind: u32, visit: ffi::SiteRuleVisitor, ctx: *mut c_void) -> c_int {
    log(format!("profile_site_rules {kind}"));
    SITE_RULES.with(|rules| {
        for (pattern, state) in rules.borrow().iter() {
            let pattern = CString::new(pattern.as_str()).unwrap();
            visit(ctx, pattern.as_ptr(), *state);
        }
        rules.borrow().len() as c_int
    })
}
extern "C" fn profile_set_site_rule(_: *mut Profile, kind: u32, pattern: *const c_char, state: c_int) -> bool {
    log(format!("profile_set_site_rule {kind} {} {state}", arg(pattern)));
    true
}
extern "C" fn profile_clear_data(_: *mut Profile, id: u64, since_ms: i64, types: u32) {
    log(format!("profile_clear_data {id} {since_ms} {types}"));
}
extern "C" fn profile_copy_extension(_: *mut Profile, id: u64, _: *mut Profile, ext: *const c_char) {
    log(format!("profile_copy_extension {id} {}", arg(ext)));
}
extern "C" fn accounts_share(accounts: u32, from: *mut Profile) {
    log(format!("accounts_share {accounts} {from:?}"));
}
extern "C" fn profile_load_unpacked(_: *mut Profile, id: u64, path: *const c_char) {
    log(format!("profile_load_unpacked {id} {}", arg(path)));
}
extern "C" fn profile_site_permission(_: *mut Profile, url: *const c_char, kind: u32) -> c_int {
    log(format!("profile_site_permission {} {kind}", arg(url)));
    SITE_STATE.with(Cell::get)
}
extern "C" fn profile_set_site_permission(_: *mut Profile, url: *const c_char, kind: u32, state: c_int) {
    log(format!("profile_set_site_permission {} {kind} {state}", arg(url)));
}
extern "C" fn profile_autocomplete(_: *mut Profile, id: u64, text: *const c_char) {
    log(format!("profile_autocomplete {id} {}", arg(text)));
}
extern "C" fn profile_extensions(_: *mut Profile, visit: ffi::ExtensionVisitor, ctx: *mut c_void) -> c_int {
    EXTENSIONS.with(|list| {
        for extension in list.borrow().iter() {
            visit(ctx, &extension.raw().0);
        }
        list.borrow().len() as c_int
    })
}
extern "C" fn profile_extension_change(_: *mut Profile, id: *const c_char, change: c_int, value: c_int) -> bool {
    log(format!("profile_extension_change {} {change} {value}", arg(id)));
    true
}
extern "C" fn profile_extension_actions(profile: *mut Profile, tab: TabId, visit: ffi::ActionVisitor, ctx: *mut c_void) -> c_int {
    log(format!("profile_extension_actions {tab}"));
    let inside = ACTION_INSIDE.with(Cell::get);
    if !inside.is_null() {
        (callbacks().extension_action)(inside, profile, c"aaa".as_ptr(), tab);
        log("profile_extension_actions returns".into());
    }
    ACTIONS.with(|list| {
        for action in list.borrow().iter() {
            visit(ctx, action);
        }
        list.borrow().len() as c_int
    })
}
extern "C" fn profile_extension_commands(_: *mut Profile, visit: ffi::CommandVisitor, ctx: *mut c_void) -> c_int {
    COMMANDS.with(|list| {
        for command in list.borrow().iter() {
            visit(ctx, command);
        }
        list.borrow().len() as c_int
    })
}
extern "C" fn extension_run_command(_: *mut Profile, id: *const c_char, command: *const c_char) -> bool {
    log(format!("extension_run_command {} {}", arg(id), arg(command)));
    true
}
extern "C" fn extension_set_shortcut(_: *mut Profile, id: *const c_char, command: *const c_char, key: *const c_char, modifiers: u32) -> bool {
    log(format!("extension_set_shortcut {} {} {:?} {modifiers}", arg(id), arg(command), arg(key)));
    true
}
extern "C" fn extension_popup(_: *mut Profile, id: *const c_char) -> TabId {
    log(format!("extension_popup {}", arg(id)));
    if POPUP_NULL.with(Cell::get) { 0 } else { fresh_tab() }
}
extern "C" fn tab_set_init_script(t: TabId, script: *const c_char) {
    log(format!("tab_set_init_script {t:?} {}", arg(script)));
}
extern "C" fn pref_clear(profile: *mut Profile, name: *const c_char) -> bool {
    log(format!("pref_clear {profile:?} {}", arg(name)));
    true
}
extern "C" fn is_default_browser() -> bool {
    DEFAULT_BROWSER.with(Cell::get)
}
extern "C" fn set_swipe_sheet(on: bool) {
    log(format!("set_swipe_sheet {on}"));
}
extern "C" fn set_default_browser() {
    log("set_default_browser".into());
}
extern "C" fn profile_set_color_schemes(profile: *mut Profile, website: c_int, webui: c_int) {
    log(format!("profile_set_color_schemes {profile:?} {website} {webui}"));
}
extern "C" fn tab_open_devtools(t: TabId, inspect: bool, x: c_int, y: c_int, side: c_int) -> TabId {
    log(format!("tab_open_devtools {t:?} {inspect} {x} {y} {side}"));
    fresh_tab()
}
extern "C" fn tab_show_devtools_window(t: TabId, inspect: bool, x: c_int, y: c_int) {
    log(format!("tab_show_devtools_window {t:?} {inspect} {x} {y}"));
}
extern "C" fn tab_exit_fullscreen(t: TabId) {
    note("tab_exit_fullscreen", t)
}
extern "C" fn tab_set_group(t: TabId, group: u64, title: *const c_char) {
    log(format!("tab_set_group {t:?} {group} {}", arg(title)));
}
extern "C" fn tab_cdp(t: TabId, id: u64, json: *const c_char) {
    log(format!("tab_cdp {t:?} {id} {}", arg(json)));
}
extern "C" fn tab_fill_code(_: TabId, _: u64, _: *const c_char) {}
/// "mail.google.com" is google.com's; "long.test" has a site too long for any buffer.
extern "C" fn site_of(host: *const c_char, out: *mut c_char, len: usize) -> usize {
    let site = match arg(host).as_str() {
        "mail.google.com" => "google.com".to_string(),
        "long.test" => "x".repeat(300),
        other => other.to_string(),
    };
    let n = site.len().min(len - 1);
    unsafe {
        std::ptr::copy_nonoverlapping(site.as_ptr().cast(), out, n);
        *out.add(n) = 0;
    }
    site.len()
}
extern "C" fn tab_media_action(t: TabId, action: u32) {
    log(format!("tab_media_action {t:?} {action}"));
}
extern "C" fn context_menu_done(id: u64, command: c_int) {
    log(format!("context_menu_done {id} {command}"));
}
extern "C" fn download_cancel(id: u64) {
    log(format!("download_cancel {id}"));
}
extern "C" fn download_validate(id: u64) {
    log(format!("download_validate {id}"));
}
extern "C" fn download_discard(id: u64) {
    log(format!("download_discard {id}"));
}
extern "C" fn tab_get_state(_: TabId, state: *mut TabState) -> bool {
    unsafe {
        (*state).url = FIRST_URL.with(Cell::get).as_ptr();
        (*state).view = FIRST_VIEW.with(Cell::get).cast();
        (*state).title = c"".as_ptr();
        (*state).favicon_url = c"".as_ptr();
    }
    true
}
extern "C" fn tab_load_url(tab: TabId, url: *const c_char) {
    log(format!("tab_load_url {tab:?} {}", arg(url)));
}
fn note(name: &str, tab: TabId) {
    log(format!("{name} {tab:?}"));
}
extern "C" fn tab_reload(t: TabId, _bypass_cache: bool) {
    note("tab_reload", t)
}
extern "C" fn tab_stop(t: TabId) {
    note("tab_stop", t)
}
extern "C" fn tab_go_to_offset(t: TabId, offset: c_int) {
    log(format!("tab_go_to_offset {t:?} {offset}"));
}
extern "C" fn tab_history(_: TabId, visit: ffi::HistoryVisitor, ctx: *mut c_void) -> c_int {
    visit(ctx, c"One".as_ptr(), c"https://one".as_ptr());
    visit(ctx, c"Two".as_ptr(), c"https://two".as_ptr());
    1
}
extern "C" fn tab_eval(t: TabId, script: *const c_char, gesture: bool) {
    log(format!("tab_eval {t:?} {} {gesture}", arg(script)));
}
extern "C" fn tab_set_zoom(t: TabId, factor: f64) {
    log(format!("tab_set_zoom {t:?} {factor}"));
}
extern "C" fn tab_find(t: TabId, text: *const c_char, forward: bool) {
    log(format!("tab_find {t:?} {} {forward}", arg(text)));
}
extern "C" fn tab_print(t: TabId) {
    note("tab_print", t)
}
extern "C" fn tab_set_muted(t: TabId, muted: bool) {
    log(format!("tab_set_muted {t:?} {muted}"));
}
extern "C" fn tab_activate(t: TabId) {
    note("tab_activate", t)
}
extern "C" fn tab_focus(t: TabId) {
    note("tab_focus", t)
}
extern "C" fn answer(id: u64, answer: *const ffi::Answer) {
    let a = unsafe { &*answer };
    log(format!("answer {id} {} {} {} {}", a.ok as u8, arg(a.text), arg(a.password), a.checked as u8));
}

fn fake_core() -> &'static Core {
    Box::leak(Box::new(Core {
        install_app,
        #[cfg(target_os = "windows")]
        run,
        #[cfg(target_os = "windows")]
        quit,
        exit_code,
        is_quitting,
        profile_open,
        profile_open_ephemeral,
        profile_close,
        pref_set_bool,
        pref_set_int,
        pref_set_string,
        pref_clear,
        is_default_browser,
        set_default_browser,
        set_swipe_sheet,
        profile_set_color_schemes,
        profile_set_default_zoom,
        profile_set_search_engine,
        profile_site_permission,
        profile_set_site_permission,
        profile_site_rules,
        profile_set_site_rule,
        profile_clear_data,
        profile_autocomplete,
        profile_extensions,
        profile_extension_change,
        profile_load_unpacked,
        profile_copy_extension,
        profile_extension_actions,
        profile_extension_commands,
        extension_run_command,
        extension_set_shortcut,
        accounts_share,
        extension_popup,
        tab_create,
        tab_close,
        tab_get_state,
        tab_load_url,
        tab_reload,
        tab_stop,
        tab_go_to_offset,
        tab_history,
        tab_eval,
        tab_set_zoom,
        tab_find,
        tab_print,
        tab_set_muted,
        tab_activate,
        tab_focus,
        tab_set_init_script,
        tab_open_devtools,
        tab_show_devtools_window,
        tab_exit_fullscreen,
        tab_set_group,
        tab_cdp,
        tab_media_action,
        tab_fill_code,
        site_of,
        answer,
        context_menu_done,
        download_cancel,
        download_validate,
        download_discard,
    }))
}

struct FakeExtension {
    id: &'static str,
    name: &'static str,
    permissions: &'static str,
    site_access: c_int,
    popup: &'static str,
    enabled: bool,
    unpacked: bool,
    needs_approval: bool,
}

impl FakeExtension {
    fn raw(&self) -> (ffi::Extension, Vec<CString>) {
        let text = |s: &str| CString::new(s).unwrap();
        let strings = vec![
            text(self.id),
            text(self.name),
            text(""),
            text("1.0"),
            text(""),
            text(self.popup),
            text(""),
            text(self.permissions),
        ];
        let p = |i: usize| strings[i].as_ptr();
        let raw = ffi::Extension {
            id: p(0),
            name: p(1),
            description: p(2),
            version: p(3),
            icon_path: p(4),
            popup_url: p(5),
            options_url: p(6),
            permissions: p(7),
            site_access: self.site_access,
            enabled: self.enabled,
            unpacked: self.unpacked,
            needs_approval: self.needs_approval,
        };
        (raw, strings)
    }
}

struct Root;

impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

struct Env {
    host: CoreWebHost,
    dispatch: &'static Dispatch,
    callbacks: Callbacks,
    window: WindowHandle<Root>,
}

impl Env {
    fn new(cx: &mut TestAppContext) -> Self {
        CALLS.with(|c| c.borrow_mut().clear());
        FIRST_VIEW.with(|v| v.set(std::ptr::null_mut()));
        FIRST_URL.with(|u| u.set(c""));
        QUITTING.with(|q| q.set(false));
        SITE_STATE.with(|s| s.set(0));
        POPUP_NULL.with(|p| p.set(false));
        DEFAULT_BROWSER.with(|d| d.set(false));
        SITE_RULES.with(|r| r.borrow_mut().clear());
        EXTENSIONS.with(|e| e.borrow_mut().clear());
        ACTIONS.with(|a| a.borrow_mut().clear());
        COMMANDS.with(|c| c.borrow_mut().clear());
        ACTION_INSIDE.with(|a| a.set(std::ptr::null_mut()));
        let core = fake_core();
        let dispatch: &'static Dispatch = Box::leak(Box::new(Dispatch::new(core)));
        let host = cx.update(|cx| CoreWebHost::new(core, dispatch, std::env::temp_dir().join("baa-core-host-test"), cx));
        let window = cx.add_window(|_, _| Root);
        Self { host, dispatch, callbacks: callbacks(), window }
    }

    fn ctx(&self) -> *mut c_void {
        self.dispatch as *const Dispatch as *mut c_void
    }

    /// A page for a URL the user asked for.
    fn page(&self, profile: u64, url: &str, cx: &mut TestAppContext) -> Entity<CorePage> {
        self.window.update(cx, |_, window, cx| self.host.create_page(ProfileId(profile), url, true, window, cx)).unwrap()
    }

    /// A page for a URL a page asked for (`OpenRequested`).
    fn opened(&self, profile: u64, url: &str, cx: &mut TestAppContext) -> Entity<CorePage> {
        self.window.update(cx, |_, window, cx| self.host.create_page(ProfileId(profile), url, false, window, cx)).unwrap()
    }

    fn tab_of(&self, page: &Entity<CorePage>, cx: &mut TestAppContext) -> TabId {
        page.read_with(cx, |page, _| page.shared.tab.get())
    }

    fn state(&self, tab: TabId, state: &State) {
        let owned = state.raw();
        (self.callbacks.tab_state)(self.ctx(), tab, &owned.0);
    }

    fn created(&self, tab: TabId, opener: TabId, profile: ProfileId, url: &str) {
        self.created_in(tab, opener, profile, url, false);
    }

    fn created_in(&self, tab: TabId, opener: TabId, profile: ProfileId, url: &str, background: bool) {
        let url = CString::new(url).unwrap();
        let handle = self.host.profile_handle(profile);
        (self.callbacks.tab_created)(self.ctx(), tab, opener, handle, url.as_ptr(), background, true);
    }

    /// A page whose tab starts with `view` in it.
    fn page_with_view(&self, view: *mut native::View, cx: &mut TestAppContext) -> Entity<CorePage> {
        FIRST_VIEW.with(|v| v.set(view));
        self.page(1, "https://a.test", cx)
    }
}

fn events(page: &Entity<CorePage>, cx: &mut TestAppContext) -> Rc<RefCell<Vec<PageEvent>>> {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let sink = seen.clone();
    cx.update(|cx| cx.subscribe(page, move |_, event: &PageEvent, _| sink.borrow_mut().push(event.clone())).detach());
    seen
}

#[derive(Clone, Default)]
struct State {
    url: &'static str,
    title: &'static str,
    favicon: &'static str,
    loading: bool,
    can_go_back: bool,
    audible: bool,
    muted: bool,
    crashed: bool,
    origin: &'static str,
    view: usize,
}

impl State {
    /// The C struct and the strings it borrows.
    fn raw(&self) -> (TabState, [CString; 4]) {
        let strings = [self.url, self.title, self.favicon, self.origin].map(|s| CString::new(s).unwrap());
        let state = TabState {
            url: strings[0].as_ptr(),
            title: strings[1].as_ptr(),
            favicon_url: strings[2].as_ptr(),
            view: self.view as *mut c_void,
            loading: self.loading,
            can_go_back: self.can_go_back,
            can_go_forward: false,
            audible: self.audible,
            muted: self.muted,
            secure: false,
            crashed: self.crashed,
            committed_origin: strings[3].as_ptr(),
        };
        (state, strings)
    }
}

/// A real NSView standing in for Chromium's tab view.
#[cfg(target_os = "macos")]
fn new_view() -> *mut native::View {
    unsafe { msg_send![class!(NSView), new] }
}

/// Or a real window.
#[cfg(target_os = "windows")]
fn new_view() -> *mut native::View {
    use windows::{core::w, Win32::UI::WindowsAndMessaging::*};
    unsafe {
        CreateWindowExW(Default::default(), w!("STATIC"), None, WS_CHILD, 0, 0, 1, 1, Some(HWND_MESSAGE), None, None, None)
            .unwrap()
            .0
    }
}

#[cfg(target_os = "macos")]
fn superview(view: *mut native::View) -> *mut native::View {
    unsafe { msg_send![view, superview] }
}

#[cfg(target_os = "macos")]
fn container_of(page: &Entity<CorePage>, cx: &mut TestAppContext) -> *mut native::View {
    page.read_with(cx, |page, _| page.shared.container.as_ptr())
}

mod account_tests;
mod adoption;
mod cdp_tests;
mod devtools_tests;
mod dialogs;
mod site_tests;
mod dark_tests;
mod extension_tests;
mod m3;
mod menus;
mod pages;
mod profile_tests;
mod settings_tests;
mod webui_tests;
#[cfg(target_os = "macos")]
mod webkit_tests;
