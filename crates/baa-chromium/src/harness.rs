//! Harness-only helpers: synthetic input. The page view
//! machinery is baa-web's `native.rs`, shared through `#[path]`.

use objc2::{
    class, msg_send,
    runtime::{AnyObject, Bool},
};

use crate::native::{CGPoint, CGRect};

/// Queues a key press (down and up) for the window numbered `window_number`,
/// through the same `-[NSApp sendEvent:]` path as a real keystroke. `flags` are NSEvent's
/// modifier flags (⌘ 1 << 20, ⌥ 1 << 19, ⌃ 1 << 18, ⇧ 1 << 17).
pub fn post_key(window_number: isize, key_code: u16, chars: &str, flags: usize) {
    unsafe {
        let chars = std::ffi::CString::new(chars).unwrap();
        let chars: *mut AnyObject = msg_send![class!(NSString), stringWithUTF8String: chars.as_ptr()];
        let info: *mut AnyObject = msg_send![class!(NSProcessInfo), processInfo];
        let now: f64 = msg_send![info, systemUptime];
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        for kind in [10usize, 11] {
            let event: *mut AnyObject = msg_send![
                class!(NSEvent),
                keyEventWithType: kind,
                location: CGPoint { x: 0., y: 0. },
                modifierFlags: flags,
                timestamp: now,
                windowNumber: window_number,
                context: std::ptr::null_mut::<AnyObject>(),
                characters: chars,
                charactersIgnoringModifiers: chars,
                isARepeat: Bool::NO,
                keyCode: key_code
            ];
            let _: () = msg_send![app, postEvent: event, atStart: Bool::NO];
        }
    }
}

/// Queues a left click (with ⌘ held when `command`) at (`x`, `y`) points from `view`'s top left.
pub fn post_click(view: *mut AnyObject, x: f64, y: f64, command: bool, right: bool) {
    // NSEventTypeLeftMouseDown/Up, or the right ones (3, 4).
    post_mouse(view, x, y, if right { &[3, 4] } else { &[1, 2] }, if command { 1 << 20 } else { 0 });
}

pub fn post_move(view: *mut AnyObject, x: f64, y: f64) {
    post_mouse(view, x, y, &[5], 0);
}

fn post_mouse(view: *mut AnyObject, x: f64, y: f64, kinds: &[usize], flags: usize) {
    unsafe {
        let bounds: CGRect = msg_send![view, bounds];
        let flipped: Bool = msg_send![view, isFlipped];
        let y = if flipped.as_bool() { y } else { bounds.size.height - y };
        let point: CGPoint = msg_send![view, convertPoint: CGPoint { x, y }, toView: std::ptr::null_mut::<AnyObject>()];
        let window: *mut AnyObject = msg_send![view, window];
        let number: isize = msg_send![window, windowNumber];
        let info: *mut AnyObject = msg_send![class!(NSProcessInfo), processInfo];
        let now: f64 = msg_send![info, systemUptime];
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        for &kind in kinds {
            let event: *mut AnyObject = msg_send![
                class!(NSEvent),
                mouseEventWithType: kind,
                location: point,
                modifierFlags: flags,
                timestamp: now,
                windowNumber: number,
                context: std::ptr::null_mut::<AnyObject>(),
                eventNumber: 0isize,
                clickCount: 1isize,
                pressure: if kind == 1 || kind == 3 { 1.0f32 } else { 0.0f32 }
            ];
            let _: () = msg_send![app, postEvent: event, atStart: Bool::NO];
        }
    }
}

pub fn window_number(view: *mut AnyObject) -> isize {
    unsafe {
        let window: *mut AnyObject = msg_send![view, window];
        msg_send![window, windowNumber]
    }
}

pub fn child_window_count(view: *mut AnyObject) -> usize {
    unsafe {
        let window: *mut AnyObject = msg_send![view, window];
        if window.is_null() {
            return 0;
        }
        let children: *mut AnyObject = msg_send![window, childWindows];
        if children.is_null() { 0 } else { msg_send![children, count] }
    }
}
