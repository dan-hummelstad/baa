//! The page's HWND under gpui's layer, and gpui inside Chromium's message loop.
//!
//! gpui's window has a clipping child window for each page, with Chromium's window for the tab in
//! it. gpui composes above its child windows, so the page shows only where gpui paints a hole.
//!
//! **Mouse.** The page's windows get the mouse natively, unless gpui has something over the page
//! at that point. Those windows are subclassed: `WM_NCHITTEST` moves gpui's own pointer there
//! first, and when the page's element is then not what is hovered, the answer is `HTTRANSPARENT`
//! and Windows goes on to gpui's window. Button presses on the page are copied to gpui (focus,
//! popovers that close on an outside click). Keys and IME go to the focused window as usual.
//!
//! The other way round, as on macOS (gpui keeps the mouse and hands messages on), does not work
//! here: `TrackMouseEvent` reports a leave at once for a window the pointer is not over, so hover
//! dies in the page; Chromium looks up `WindowFromPoint` for the wheel and would find gpui; and
//! touchpad scrolling (Direct Manipulation), touch, cursors and file drops all belong to the
//! window Windows hit-tested. Its costs: gpui sees no moves while the page has the mouse captured,
//! and a window Chromium adds later is only covered from its first mouse message on
//! ([`watch_mouse`]).

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    ffi::c_void,
    rc::Rc,
    time::{Duration, Instant},
};

use gpui::{
    point, px, AnyWindowHandle, App, AppContext, AsyncApp, Bounds, Corners, DispatchPhase, FocusHandle, Hitbox,
    Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, Point, Window,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::{
    core::{w, BOOL, PCWSTR},
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::ScreenToClient,
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::*,
            Shell::{DefSubclassProc, GetWindowSubclass, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
};

use super::ffi::{Core, WinLoop};

/// What an `*mut View` points at: the window an HWND names.
pub type View = c_void;

const CONTAINER_CLASS: PCWSTR = w!("BaaPageContainer");
const SUBCLASS_ID: usize = 1;
/// Each new size costs the page a full layout; sent faster they queue up and
/// the page crawls through stale sizes after a resize ends.
const RESIZE_INTERVAL: Duration = Duration::from_millis(40);

/// Chrome runs the message loop, with gpui's start-up and key bindings in it. Before
/// `Application::run`, which then returns when Chrome has shut down. gpui quits with `WM_QUIT`,
/// which the engine turns into Chrome's own quit.
pub fn give_loop_to_chrome(core: &'static Core) {
    let run = Box::new(move |launch| run_chrome(core, launch));
    gpui_windows::set_main_loop(gpui_windows::MainLoop { run, pre_translate });
}

pub fn run_chrome(core: &Core, launch: Box<dyn FnOnce()>) {
    extern "C" fn before_dispatch(_: *mut c_void, msg: *mut c_void) -> bool {
        // SAFETY: the pump's MSG, for the length of the call.
        pre_translate(unsafe { &*msg.cast::<MSG>() })
    }
    extern "C" fn started(launch: *mut c_void) {
        // SAFETY: the `launch` below, which outlives `run`.
        if let Some(launch) = unsafe { &mut *launch.cast::<Option<Box<dyn FnOnce()>>>() }.take() {
            launch();
        }
    }
    let mut launch = Some(launch);
    let code = (core.run)(&WinLoop { pre_translate: before_dispatch, started }, (&raw mut launch).cast());
    assert!(launch.is_none(), "the engine did not start (Chrome's exit code is {code})");
}

fn pre_translate(msg: &MSG) -> bool {
    watch_mouse(msg) || gpui_windows::translate_accelerator(msg)
}

/// `view` as a window that still exists: Windows, not baa, decides when a child window dies.
fn live(view: *mut View) -> Option<HWND> {
    let hwnd = HWND(view);
    unsafe { IsWindow(Some(hwnd)) }.as_bool().then_some(hwnd)
}

pub fn gpui_view(window: &Window) -> *mut View {
    match HasWindowHandle::window_handle(window).map(|handle| handle.as_raw()) {
        Ok(RawWindowHandle::Win32(handle)) => handle.hwnd.get() as *mut View,
        _ => std::ptr::null_mut(),
    }
}

/// Takes the window off the screen without closing it: its pages and downloads go on.
/// gpui's `activate_window` brings it back.
pub fn hide_window(window: &Window) {
    if let Some(hwnd) = live(gpui_view(window)) {
        let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
    }
}

/// False once [`hide_window`] took it off the screen.
pub fn window_shown(window: &Window) -> bool {
    live(gpui_view(window)).is_some_and(|hwnd| unsafe { IsWindowVisible(hwnd) }.as_bool())
}

/// What a container's window procedure and its page's subclass know of it.
struct Inside {
    page: Cell<*mut View>,
    /// gpui has something over the page where the pointer is.
    covered: Cell<bool>,
    /// The page's place in gpui's focus.
    focus: RefCell<Option<FocusHandle>>,
}

/// A child window that clips the page to the element's visible rect.
pub struct Container {
    /// Made with the first gpui window; dies with that window.
    window: Cell<*mut View>,
    inside: Rc<Inside>,
    placed: Cell<Option<RECT>>,
    page_placed: Cell<Option<RECT>>,
    /// What the app asked for; layout never shows a page the app hid.
    visible: Cell<bool>,
    /// Kept above the other pages' windows (an overlay like Peek), which
    /// stack in insertion order, not in gpui's paint order.
    floating: Cell<bool>,
    resized_at: Cell<Option<Instant>>,
}

impl Container {
    /// In `gpui_view` (not attached when null, as in tests), holding
    /// `page` (may be null until the tab has a view). Hidden until the first
    /// [`Container::place`]. gpui's hole rounds the corners, not this window.
    pub fn new(gpui_view: *mut View, page: *mut View, _corner_radius: f32) -> Self {
        let this = Self {
            window: Cell::new(std::ptr::null_mut()),
            inside: Rc::new(Inside {
                page: Cell::new(std::ptr::null_mut()),
                // Until the page's element says otherwise, the mouse is gpui's.
                covered: Cell::new(true),
                focus: RefCell::new(None),
            }),
            placed: Cell::new(None),
            page_placed: Cell::new(None),
            visible: Cell::new(true),
            floating: Cell::new(false),
            resized_at: Cell::new(None),
        };
        this.move_below(gpui_view);
        this.swap_page(page);
        this
    }

    pub fn set_corner_radius(&self, _radius: f32) {}

    pub fn set_square_corners(&self, _square: u8) {}

    /// Re-parents the container (and the page in it) into another gpui window.
    pub fn move_below(&self, gpui_view: *mut View) {
        let Some(parent) = live(gpui_view) else { return };
        match live(self.window.get()) {
            Some(window) => {
                let _ = unsafe { SetParent(window, Some(parent)) };
            }
            None => {
                self.window.set(create_container(parent, &self.inside));
                self.attach();
            }
        }
        self.placed.set(None);
        self.page_placed.set(None);
    }

    // ponytail: nothing of a window without a redirection bitmap shows behind the hole, so the
    // desktop may flash there before a page first paints. Upgrade: no hole until it has.
    pub fn set_window_dark(&self, _dark: bool) {}

    pub fn set_floating(&self, floating: bool) {
        self.floating.set(floating);
    }

    pub fn page(&self) -> *mut View {
        self.inside.page.get()
    }

    /// Chrome swapped the tab's view (discard, reload): the new one takes the
    /// old one's place. May be null (the tab is gone). True when it changed.
    pub fn swap_page(&self, new: *mut View) -> bool {
        let old = self.inside.page.replace(new);
        if old == new {
            return false;
        }
        if has_first_responder(old) {
            // A hidden window would keep the keyboard's focus to itself.
            if let Some(window) = live(self.window.get()) {
                let _ = unsafe { SetFocus(Some(GetAncestor(window, GA_ROOT))) };
            }
        }
        detach(old);
        self.attach();
        true
    }

    fn attach(&self) {
        if let (Some(window), Some(page)) = (live(self.window.get()), live(self.page())) {
            let _ = unsafe { SetParent(page, Some(window)) };
            adopt_all(page);
        }
        self.page_placed.set(None);
    }

    /// Puts the container at `visible` (the element's rect clipped by its
    /// content mask) and the page at `bounds`, both in gpui window
    /// coordinates. True when the page's new size is held back: call again on
    /// a later frame.
    pub fn place(&self, bounds: Bounds<Pixels>, visible: Bounds<Pixels>) -> bool {
        let Some(window) = live(self.window.get()) else { return false };
        let scale = scale_of(window);
        let (clip, page_rect) = layout(bounds, visible, scale);
        if self.floating.get() {
            self.raise(window);
        }
        if self.placed.get() != Some(clip) {
            self.placed.set(Some(clip));
            move_window(window, clip);
        }
        let page = live(self.page());
        let mut pending = false;
        if let Some(page) = page.filter(|_| self.page_placed.get() != Some(page_rect)) {
            let resized = self.page_placed.get().map(size) != Some(size(page_rect));
            if !resized || self.resized_at.get().is_none_or(|at| at.elapsed() >= RESIZE_INTERVAL) {
                if resized {
                    self.resized_at.set(Some(Instant::now()));
                }
                self.page_placed.set(Some(page_rect));
                move_window(page, page_rect);
            } else {
                pending = true;
            }
        }
        if self.visible.get() {
            set_window_hidden(window, false);
            if let Some(page) = page {
                set_window_hidden(page, !on_screen(window));
            }
        }
        pending
    }

    fn raise(&self, window: HWND) {
        unsafe {
            let top = GetAncestor(window, GA_PARENT);
            if GetTopWindow(Some(top)).is_ok_and(|first| first != window) {
                let _ = SetWindowPos(window, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
        }
    }

    /// Showing waits for the next [`Container::place`].
    pub fn set_visible(&self, visible: bool) {
        self.visible.set(visible);
        if !visible {
            self.set_hidden(true);
            // Chromium only notices its own window being hidden.
            if let Some(page) = live(self.page()) {
                set_window_hidden(page, true);
            }
        }
    }

    pub fn set_hidden(&self, hidden: bool) {
        if let Some(window) = live(self.window.get()) {
            set_window_hidden(window, hidden);
        }
    }

    #[cfg(test)]
    pub fn is_covered(&self) -> bool {
        self.inside.covered.get()
    }

    /// Keeps track of what gpui has over the page, as of this frame: `hit` is the page element's
    /// hitbox and `focus` its focus handle.
    pub fn follow(&self, hit: &Hitbox, focus: &FocusHandle, window: &mut Window) {
        *self.inside.focus.borrow_mut() = Some(focus.clone());
        let (inside, hit) = (self.inside.clone(), hit.clone());
        window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, _| {
            // Capture, which an overlay's listener cannot stop.
            if phase == DispatchPhase::Capture {
                inside.covered.set(!hit.is_hovered(window));
            }
        });
    }
}

impl Drop for Container {
    fn drop(&mut self) {
        // Chromium owns the page's window: it must not go down with this one.
        self.swap_page(std::ptr::null_mut());
        if let Some(window) = live(self.window.get()) {
            let _ = unsafe { DestroyWindow(window) };
        }
    }
}

/// Device pixels per logical one.
pub fn scale_of(window: HWND) -> f32 {
    unsafe { GetDpiForWindow(window) }.max(USER_DEFAULT_SCREEN_DPI) as f32 / USER_DEFAULT_SCREEN_DPI as f32
}

/// The container's rect in its parent, and the page's in the container, in device pixels.
fn layout(bounds: Bounds<Pixels>, visible: Bounds<Pixels>, scale: f32) -> (RECT, RECT) {
    // gpui's own rounding (half towards zero), so the page meets the hole's edges.
    let device = |p: Pixels| {
        let p = f32::from(p) * scale;
        (p.abs() - 0.5).ceil().copysign(p) as i32
    };
    let rect = |b: Bounds<Pixels>| RECT {
        left: device(b.left()),
        top: device(b.top()),
        right: device(b.right()),
        bottom: device(b.bottom()),
    };
    let (clip, page) = (rect(visible), rect(bounds));
    let page = RECT {
        left: page.left - clip.left,
        top: page.top - clip.top,
        right: page.right - clip.left,
        bottom: page.bottom - clip.top,
    };
    (clip, page)
}

fn size(rect: RECT) -> (i32, i32) {
    (rect.right - rect.left, rect.bottom - rect.top)
}

fn move_window(window: HWND, to: RECT) {
    let (width, height) = size(to);
    let flags = SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOACTIVATE;
    let _ = unsafe { SetWindowPos(window, None, to.left, to.top, width, height, flags) };
}

/// By its own style: `IsWindowVisible` also asks the parents.
fn is_hidden(window: HWND) -> bool {
    let style = unsafe { GetWindowLongPtrW(window, GWL_STYLE) };
    style as u32 & WS_VISIBLE.0 == 0
}

fn set_window_hidden(window: HWND, hidden: bool) {
    if is_hidden(window) != hidden {
        let _ = unsafe { ShowWindow(window, if hidden { SW_HIDE } else { SW_SHOWNA }) };
    }
}

/// Whether the window `window` is in is shown and not minimised.
fn on_screen(window: HWND) -> bool {
    let root = unsafe { GetAncestor(window, GA_ROOT) };
    unsafe { IsWindowVisible(root).as_bool() && !IsIconic(root).as_bool() }
}

/// In front of gpui's window procedure. A page counts as visible until its own window is hidden,
/// and gpui draws no frame that would do it while its window is minimised or hidden.
extern "system" fn root_proc(
    window: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, _id: usize, _data: usize,
) -> LRESULT {
    let result = unsafe { DefSubclassProc(window, msg, wparam, lparam) };
    match msg {
        WM_WINDOWPOSCHANGED => {
            let shown = on_screen(window);
            let mut child = unsafe { GetWindow(window, GW_CHILD) };
            while let Ok(container) = child {
                child = unsafe { GetWindow(container, GW_HWNDNEXT) };
                if let Some(page) = is_container(container).then(|| inside_of(container)).flatten() {
                    if let Some(page) = live(page.page.get()) {
                        set_window_hidden(page, !shown || is_hidden(container));
                    }
                }
            }
        }
        WM_NCDESTROY => {
            let _ = unsafe { RemoveWindowSubclass(window, Some(root_proc), SUBCLASS_ID) };
            let _gone = WINDOWS.with(|w| w.borrow_mut().remove(&(window.0 as isize)));
        }
        _ => {}
    }
    result
}

/// Takes a page's window out of gpui's, without destroying it.
pub fn detach(view: *mut View) {
    if let Some(window) = live(view) {
        set_window_hidden(window, true);
        let _ = unsafe { SetParent(window, Some(HWND_MESSAGE)) };
    }
}

fn create_container(parent: HWND, inside: &Rc<Inside>) -> *mut View {
    thread_local! {
        static CLASS: () = {
            let class = WNDCLASSW {
                lpfnWndProc: Some(container_proc),
                hInstance: unsafe { GetModuleHandleW(None) }.unwrap_or_default().into(),
                lpszClassName: CONTAINER_CLASS,
                ..Default::default()
            };
            unsafe { RegisterClassW(&class) };
        };
    }
    CLASS.with(|_| {});
    unsafe {
        let style = WS_CHILD | WS_CLIPSIBLINGS | WS_CLIPCHILDREN;
        let instance = GetModuleHandleW(None).ok().map(Into::into);
        let made = CreateWindowExW(
            WINDOW_EX_STYLE(0), CONTAINER_CLASS, None, style, 0, 0, 1, 1, Some(parent), None, instance, None,
        );
        match made {
            Ok(window) => {
                // Given back at WM_NCDESTROY.
                SetWindowLongPtrW(window, GWLP_USERDATA, Rc::into_raw(inside.clone()) as isize);
                // Above the pages opened before it, as the newest view is on macOS.
                let _ = SetWindowPos(window, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                window.0
            }
            Err(error) => {
                log::error!("no window for a page: {error}");
                std::ptr::null_mut()
            }
        }
    }
}

extern "system" fn container_proc(window: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        // Where the page does not reach, the mouse is gpui's.
        WM_NCHITTEST => return LRESULT(HTTRANSPARENT as isize),
        WM_ERASEBKGND => return LRESULT(1),
        // gpui's window is closing: this comes before the child windows are destroyed with it.
        WM_DESTROY => {
            if let Some(inside) = inside_of(window) {
                detach(inside.page.get());
            }
        }
        WM_NCDESTROY => {
            let inside = unsafe { SetWindowLongPtrW(window, GWLP_USERDATA, 0) } as *const Inside;
            if !inside.is_null() {
                // SAFETY: the count `create_container` gave the window.
                drop(unsafe { Rc::from_raw(inside) });
            }
        }
        _ => {}
    }
    unsafe { DefWindowProcW(window, msg, wparam, lparam) }
}

fn inside_of(container: HWND) -> Option<Rc<Inside>> {
    let inside = unsafe { GetWindowLongPtrW(container, GWLP_USERDATA) } as *const Inside;
    if inside.is_null() {
        return None;
    }
    // SAFETY: only `create_container` sets it on windows of this class, with a count of its own.
    unsafe {
        Rc::increment_strong_count(inside);
        Some(Rc::from_raw(inside))
    }
}

fn is_container(window: HWND) -> bool {
    let mut name = [0u16; 32];
    let len = unsafe { GetClassNameW(window, &mut name) } as usize;
    unsafe { CONTAINER_CLASS.as_wide() == &name[..len] }
}

fn container_above(window: HWND) -> Option<HWND> {
    let mut at = unsafe { GetAncestor(window, GA_PARENT) };
    while !at.is_invalid() {
        if is_container(at) {
            return Some(at);
        }
        at = unsafe { GetAncestor(at, GA_PARENT) };
    }
    None
}

/// Subclasses `window`; false when it already was (or is another thread's, which cannot be).
fn adopt(window: HWND) -> bool {
    unsafe {
        !GetWindowSubclass(window, Some(page_proc), SUBCLASS_ID, None).as_bool()
            && SetWindowSubclass(window, Some(page_proc), SUBCLASS_ID, 0).as_bool()
    }
}

fn adopt_all(page: HWND) {
    extern "system" fn each(window: HWND, _: LPARAM) -> BOOL {
        adopt(window);
        true.into()
    }
    adopt(page);
    let _ = unsafe { EnumChildWindows(Some(page), Some(each), LPARAM(0)) };
}

/// In front of the window procedure of a page's windows. A detached page has no container, and
/// is left as Chromium made it.
extern "system" fn page_proc(
    window: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, _id: usize, _data: usize,
) -> LRESULT {
    match msg {
        WM_NCHITTEST => {
            if container_above(window).is_some_and(|container| is_covered(container, screen_point(lparam))) {
                return LRESULT(HTTRANSPARENT as isize);
            }
        }
        WM_SETFOCUS => {
            if let Some(container) = container_above(window) {
                keep_focus_where_gpui_has_it(container);
            }
        }
        WM_NCDESTROY => {
            let _ = unsafe { RemoveWindowSubclass(window, Some(page_proc), SUBCLASS_ID) };
        }
        _ => {}
    }
    unsafe { DefSubclassProc(window, msg, wparam, lparam) }
}

/// Signed 16-bit halves: a monitor left of or above the main one has negative coordinates.
fn screen_point(lparam: LPARAM) -> POINT {
    POINT { x: lparam.0 as i16 as i32, y: (lparam.0 >> 16) as i16 as i32 }
}

/// Windows itself keeps a drag with the window it started on.
#[derive(Default)]
pub struct Mouse {}

impl Mouse {
    pub fn forget_drag(&self) {}
}

thread_local! {
    /// gpui's window behind each HWND that holds pages.
    static WINDOWS: RefCell<HashMap<isize, (AnyWindowHandle, AsyncApp)>> = RefCell::new(HashMap::new());
}

/// Lets the windows of the pages in `window` ask gpui what is over them, and hides them with it.
pub fn install_mouse_forwarding(window: &Window, cx: &App) {
    let Some(root) = live(gpui_view(window)) else { return };
    let entry = (window.window_handle(), cx.to_async());
    WINDOWS.with(|w| w.borrow_mut().insert(root.0 as isize, entry));
    let _ = unsafe { SetWindowSubclass(root, Some(root_proc), SUBCLASS_ID, 0) };
}

fn gpui_window(container: HWND) -> Option<(HWND, AnyWindowHandle, AsyncApp)> {
    let root = unsafe { GetAncestor(container, GA_ROOT) };
    WINDOWS.with(|w| w.borrow().get(&(root.0 as isize)).cloned()).map(|(window, app)| (root, window, app))
}

/// Hands gpui a mouse event at `at` (screen pixels), as if its own window had got it.
fn tell_gpui(container: HWND, at: POINT, event: impl FnOnce(Point<Pixels>) -> PlatformInput) {
    let Some((root, window, mut app)) = gpui_window(container) else { return };
    let mut at = at;
    let _ = unsafe { ScreenToClient(root, &mut at) };
    let scale = scale_of(root);
    let event = event(point(px(at.x as f32 / scale), px(at.y as f32 / scale)));
    // Not while gpui is at work already (a message sent from inside an update).
    let _ = app.update_window(window, |_, window, cx| {
        window.dispatch_event(event, cx);
    });
}

/// Whether gpui has something over the page in `container` at `at`: moves gpui's pointer there,
/// and [`Container::follow`]'s listener writes the answer down.
fn is_covered(container: HWND, at: POINT) -> bool {
    let Some(inside) = inside_of(container) else { return false };
    tell_gpui(container, at, |position| {
        PlatformInput::MouseMove(MouseMoveEvent { position, pressed_button: pressed_button(), modifiers: modifiers() })
    });
    inside.covered.get()
}

fn is_down(key: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(key.0 as i32) < 0 }
}

fn pressed_button() -> Option<MouseButton> {
    [(VK_LBUTTON, MouseButton::Left), (VK_RBUTTON, MouseButton::Right), (VK_MBUTTON, MouseButton::Middle)]
        .into_iter()
        .find_map(|(key, button)| is_down(key).then_some(button))
}

fn modifiers() -> Modifiers {
    Modifiers {
        control: is_down(VK_CONTROL),
        alt: is_down(VK_MENU),
        shift: is_down(VK_SHIFT),
        platform: is_down(VK_LWIN) || is_down(VK_RWIN),
        function: false,
    }
}

/// The button of a press or release, and how many clicks a press is (0 for a release).
fn button_event(msg: u32) -> Option<(MouseButton, usize)> {
    Some(match msg {
        // A finger or a pen is a left button to gpui.
        WM_LBUTTONDOWN | WM_POINTERDOWN => (MouseButton::Left, 1),
        WM_LBUTTONDBLCLK => (MouseButton::Left, 2),
        WM_LBUTTONUP | WM_POINTERUP => (MouseButton::Left, 0),
        WM_RBUTTONDOWN => (MouseButton::Right, 1),
        WM_RBUTTONDBLCLK => (MouseButton::Right, 2),
        WM_RBUTTONUP => (MouseButton::Right, 0),
        WM_MBUTTONDOWN => (MouseButton::Middle, 1),
        WM_MBUTTONDBLCLK => (MouseButton::Middle, 2),
        WM_MBUTTONUP => (MouseButton::Middle, 0),
        _ => return None,
    })
}

/// Copies a press or release in a page to gpui, before Chromium has it. True when the message must
/// not reach the page: Chromium made this window after the page came in, so it answered the hit
/// test itself, and gpui has something over it.
fn watch_mouse(msg: &MSG) -> bool {
    let pointer = (WM_POINTERUPDATE..=WM_POINTERUP).contains(&msg.message);
    if !pointer && !(WM_MOUSEFIRST..=WM_MOUSELAST).contains(&msg.message) {
        return false;
    }
    let Some(container) = container_above(msg.hwnd) else { return false };
    let at = if pointer { screen_point(msg.lParam) } else { msg.pt };
    if adopt(msg.hwnd) && unsafe { GetCapture() } != msg.hwnd && is_covered(container, at) {
        return true;
    }
    let modifiers = modifiers();
    match button_event(msg.message) {
        Some((button, 0)) => tell_gpui(container, at, |position| {
            PlatformInput::MouseUp(MouseUpEvent { button, position, modifiers, click_count: 1 })
        }),
        Some((button, click_count)) => tell_gpui(container, at, |position| {
            PlatformInput::MouseDown(MouseDownEvent { button, position, modifiers, click_count, first_mouse: false })
        }),
        None => {}
    }
    false
}

/// Chromium focuses its window by itself (a click, a script): a prompt or a field of baa's that has
/// gpui's focus gets the keyboard back before the next key is read.
fn keep_focus_where_gpui_has_it(container: HWND) {
    let Some((_, handle, app)) = gpui_window(container) else { return };
    // Windows forbids moving the focus from inside this message.
    app.spawn(async move |cx| {
        let _ = cx.update_window(handle, |_, window, _| {
            let Some(inside) = live(container.0).and_then(inside_of) else { return };
            let has_gpui_focus = inside.focus.borrow().as_ref().is_some_and(|focus| focus.is_focused(window));
            if !has_gpui_focus && has_first_responder(container.0) {
                make_first_responder(gpui_view(window));
            }
        });
    })
    .detach();
}

/// Offers a key press in a page to gpui's key bindings: with Ctrl, Alt or Win held, or a key that
/// types nothing.
pub fn offer_key_equivalent(event: *mut c_void) -> bool {
    if event.is_null() {
        return false;
    }
    // SAFETY: the engine's MSG, for the length of the callback.
    let msg = unsafe { &*event.cast::<MSG>() };
    let held = is_down(VK_CONTROL) || is_down(VK_MENU) || is_down(VK_LWIN) || is_down(VK_RWIN);
    is_shortcut(VIRTUAL_KEY(msg.wParam.0 as u16), held)
        && gpui_windows::offer_key(unsafe { GetAncestor(msg.hwnd, GA_ROOT) }, msg)
}

fn is_shortcut(key: VIRTUAL_KEY, held: bool) -> bool {
    match key {
        VK_SHIFT | VK_CONTROL | VK_MENU | VK_LWIN | VK_RWIN => false,
        VK_ESCAPE | VK_BROWSER_BACK | VK_BROWSER_FORWARD => true,
        key => held || (VK_F1.0..=VK_F24.0).contains(&key.0),
    }
}

/// Blink runs Ctrl+C, X, V, A, Z and Y itself on Windows (editing_behavior.cc).
pub fn run_edit_action(_event: *mut c_void) -> bool {
    false
}

pub fn make_first_responder(view: *mut View) {
    if let Some(window) = live(view) {
        let _ = unsafe { SetFocus(Some(window)) };
    }
}

/// Whether the keyboard's focus is in `view` or inside it.
pub fn has_first_responder(view: *mut View) -> bool {
    let focused = unsafe { GetFocus() };
    live(view).is_some_and(|window| focused == window || unsafe { IsChild(window, focused) }.as_bool())
}

/// Makes gpui's layer transparent over the page, rounded but for the `square` corners (top left 1,
/// top right 2, bottom left 4, bottom right 8).
pub fn punch(window: &mut Window, bounds: Bounds<Pixels>, corner_radius: f32, square: u8) {
    let radius = |bit: u8| if square & bit == 0 { px(corner_radius) } else { Pixels::ZERO };
    let radii = Corners { top_left: radius(1), top_right: radius(2), bottom_left: radius(4), bottom_right: radius(8) };
    gpui_windows::paint_hole(window, bounds, radii);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT { left, top, right, bottom }
    }

    #[test]
    fn a_page_is_placed_in_device_pixels_inside_its_clip() {
        let bounds = |x: f32, y: f32, w: f32, h: f32| Bounds::new(point(px(x), px(y)), gpui::size(px(w), px(h)));
        let page = bounds(10., 20., 100., 50.);
        assert_eq!(layout(page, page, 1.), (rect(10, 20, 110, 70), rect(0, 0, 100, 50)));
        // Edges are rounded, not sizes: 15.0 .. 165.0 and 30.0 .. 105.0.
        assert_eq!(layout(page, page, 1.5), (rect(15, 30, 165, 105), rect(0, 0, 150, 75)));
        // Scrolled half out on the left: the page keeps its size, the clip does not.
        assert_eq!(
            layout(bounds(-50., 0., 100., 50.), bounds(0., 0., 50., 50.), 2.),
            (rect(0, 0, 100, 100), rect(-100, 0, 100, 100))
        );
        // Halves go towards zero, as in gpui.
        assert_eq!(layout(bounds(0.5, 0., 1., 1.), bounds(0.5, 0., 1., 1.), 1.).0, rect(0, 0, 1, 1));
    }

    #[test]
    fn screen_points_may_be_negative() {
        let pack = |x: i16, y: i16| LPARAM(((y as u16 as isize) << 16) | x as u16 as isize);
        let at = screen_point(pack(-1200, 40));
        assert_eq!((at.x, at.y), (-1200, 40));
        let at = screen_point(pack(7, -3));
        assert_eq!((at.x, at.y), (7, -3));
    }

    #[test]
    fn only_shortcuts_are_offered_to_gpui() {
        assert!(is_shortcut(VK_T, true));
        assert!(is_shortcut(VK_ESCAPE, false) && is_shortcut(VK_F5, false));
        assert!(!is_shortcut(VK_T, false) && !is_shortcut(VK_RETURN, false), "typing is the page's");
        assert!(!is_shortcut(VK_CONTROL, true), "a modifier on its own");
        assert!(!offer_key_equivalent(std::ptr::null_mut()));
    }

    #[test]
    fn a_page_without_a_window_is_left_alone() {
        let gone = 0x1234 as *mut View;
        let container = Container::new(std::ptr::null_mut(), gone, 8.);
        assert!(!container.place(Default::default(), Default::default()));
        container.set_visible(false);
        assert!(!has_first_responder(gone));
        assert!(!container.swap_page(gone));
        assert!(container.swap_page(std::ptr::null_mut()));
    }

    fn window(parent: HWND) -> HWND {
        let made = unsafe {
            CreateWindowExW(Default::default(), w!("STATIC"), None, WS_CHILD, 0, 0, 1, 1, Some(parent), None, None, None)
        };
        made.unwrap()
    }

    #[test]
    fn a_page_is_in_its_container_and_outlives_gpuis_window() {
        let (gpui, page, next) = (window(HWND_MESSAGE), window(HWND_MESSAGE), window(HWND_MESSAGE));
        let parent = |window: HWND| unsafe { GetAncestor(window, GA_PARENT) };
        let container = Container::new(gpui.0, page.0, 0.);
        assert_eq!(parent(parent(page)), gpui);
        assert!(!adopt(page), "its hit test is ours already");
        assert_eq!(container_above(page), Some(parent(page)));

        assert!(container.swap_page(next.0));
        assert_eq!(container_above(page), None);
        assert_eq!(parent(parent(next)), gpui);

        unsafe { DestroyWindow(gpui) }.unwrap();
        assert_eq!(live(next.0), Some(next), "Chromium's window is Chromium's to destroy");
        assert!(!container.place(Default::default(), Default::default()));
    }

    #[test]
    fn a_page_is_hidden_while_its_window_is() {
        let root = unsafe {
            CreateWindowExW(Default::default(), w!("STATIC"), None, WS_POPUP, 0, 0, 1, 1, None, None, None, None)
        }
        .unwrap();
        assert!(unsafe { SetWindowSubclass(root, Some(root_proc), SUBCLASS_ID, 0) }.as_bool());
        let page = window(HWND_MESSAGE);
        let container = Container::new(root.0, page.0, 0.);
        container.place(Default::default(), Default::default());
        assert!(is_hidden(page), "gpui draws before it shows its window");
        for (command, hidden) in [(SW_SHOWNA, false), (SW_SHOWMINNOACTIVE, true), (SW_SHOWNOACTIVATE, false), (SW_HIDE, true)] {
            let _ = unsafe { ShowWindow(root, command) };
            assert_eq!(is_hidden(page), hidden, "{command:?}");
        }
        container.set_visible(false);
        let _ = unsafe { ShowWindow(root, SW_SHOWNA) };
        assert!(is_hidden(page), "the app hid this one");
        unsafe { DestroyWindow(root) }.unwrap();
    }
}
