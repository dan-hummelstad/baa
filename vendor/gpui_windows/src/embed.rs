//! baa: what a program that hosts gpui's windows inside another toolkit's message loop needs.

use std::{cell::OnceCell, ops::Range};

use gpui::{Bounds, Corners, Hsla, Pixels, Quad, Window, fill};
use windows::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::*,
};

use crate::{WINDOW_CLASS_NAME, WM_GPUI_KEYDOWN};

/// Who owns this thread's message loop, when it is not gpui.
pub struct MainLoop {
    /// Runs the loop until the app quits. It calls its argument, gpui's own start-up, once the
    /// loop is ready for windows and before it takes the first message.
    pub run: Box<dyn Fn(Box<dyn FnOnce()>)>,
    /// What the loop does with a message before it is translated and dispatched; true: nothing more.
    pub pre_translate: fn(&MSG) -> bool,
    /// Asks the loop to end, in place of `PostQuitMessage`.
    pub quit: Box<dyn Fn()>,
}

thread_local! {
    static MAIN_LOOP: OnceCell<&'static MainLoop> = const { OnceCell::new() };
}

/// Gives this thread's message loop to `main_loop`. Call it before `Application::run`.
pub fn set_main_loop(main_loop: MainLoop) {
    MAIN_LOOP.with(|l| assert!(l.set(Box::leak(Box::new(main_loop))).is_ok(), "the main loop is already set"));
}

pub(crate) fn main_loop() -> Option<&'static MainLoop> {
    MAIN_LOOP.with(|l| l.get().copied())
}

pub(crate) fn quit_main_loop() {
    match main_loop() {
        Some(main_loop) => (main_loop.quit)(),
        None => unsafe { PostQuitMessage(0) },
    }
}

/// Offers a key press to gpui's key bindings: `msg` itself when it goes to a gpui window. True when
/// gpui took it.
pub fn translate_accelerator(msg: &MSG) -> bool {
    offer_key(msg.hwnd, msg)
}

/// Offers the key press `msg`, which another window has, to the gpui window `hwnd`.
pub fn offer_key(hwnd: HWND, msg: &MSG) -> bool {
    if (msg.message != WM_KEYDOWN && msg.message != WM_SYSKEYDOWN) || !is_gpui_window(hwnd) {
        return false;
    }
    let result = unsafe { SendMessageW(hwnd, WM_GPUI_KEYDOWN, Some(msg.wParam), Some(msg.lParam)) };
    result.0 == 0
}

/// `WM_GPUI_KEYDOWN` means nothing to another toolkit's window, whose default answer, 0, would
/// read as "handled".
fn is_gpui_window(hwnd: HWND) -> bool {
    let mut name = [0u16; 32];
    let len = unsafe { GetClassNameW(hwnd, &mut name) } as usize;
    unsafe { WINDOW_CLASS_NAME.as_wide() == &name[..len] }
}

/// No colour gpui makes has this hue.
const HOLE_HUE: f32 = -1.;

/// Erases what the window has painted inside `bounds`, so a child window under gpui's layer shows
/// there. What is painted later goes on top.
pub fn paint_hole(window: &mut Window, bounds: Bounds<Pixels>, corner_radii: Corners<Pixels>) {
    let marker = Hsla { h: HOLE_HUE, s: 0., l: 0., a: 1. };
    window.paint_quad(fill(bounds, marker).corner_radii(corner_radii));
}

fn is_hole(quad: &Quad) -> bool {
    quad.background.as_solid().is_some_and(|color| color.h == HOLE_HUE)
}

/// `quads` cut into runs that are drawn in one go; true for a run of one hole.
pub(crate) fn quad_runs(quads: &[Quad]) -> impl Iterator<Item = (Range<usize>, bool)> + '_ {
    let mut start = 0;
    quads.chunk_by(|a, b| !is_hole(a) && !is_hole(b)).map(move |run| {
        let range = start..start + run.len();
        start = range.end;
        (range, is_hole(&run[0]))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::{LPARAM, WPARAM};

    #[test]
    fn a_hole_is_drawn_alone_and_in_order() {
        let quad = |h| Quad { background: Hsla { h, s: 0., l: 0., a: 1. }.into(), ..Default::default() };
        let quads = [quad(0.), quad(0.5), quad(HOLE_HUE), quad(HOLE_HUE), quad(0.)];
        let runs: Vec<_> = quad_runs(&quads).collect();
        assert_eq!(runs, [(0..2, false), (2..3, true), (3..4, true), (4..5, false)]);
        assert_eq!(quad_runs(&[]).count(), 0);
    }

    #[test]
    fn only_gpuis_own_windows_are_offered_keys() {
        let msg = MSG { message: WM_KEYDOWN, wParam: WPARAM(0x41), lParam: LPARAM(0), ..Default::default() };
        assert!(!translate_accelerator(&msg), "no window");
        assert!(!offer_key(unsafe { GetDesktopWindow() }, &msg));
    }
}
