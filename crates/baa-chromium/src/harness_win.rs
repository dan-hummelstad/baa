//! `harness.rs` on Windows: synthetic input through `SendInput`, which takes the way of a real
//! mouse and keyboard, hit test and focus included. It needs an unlocked desktop with the harness's
//! window in front.

use std::mem::size_of;

use windows::Win32::{
    Foundation::{HWND, LPARAM, POINT},
    Graphics::Gdi::ClientToScreen,
    UI::{HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

use crate::native::View;

fn send(inputs: &[INPUT]) {
    let sent = unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
    if sent as usize != inputs.len() {
        eprintln!("harness: input was blocked");
    }
}

fn key(key: VIRTUAL_KEY, up: bool) -> INPUT {
    let flags = if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) };
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: key, dwFlags: flags, ..Default::default() } } }
}

fn mouse(flags: MOUSE_EVENT_FLAGS) -> INPUT {
    INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: flags, ..Default::default() } } }
}

/// Types the key that makes `chars`, whatever its macOS key code. `flags` are NSEvent's, as in the
/// scripts: ⌘ and ⌃ are Ctrl here.
pub fn post_key(_window_number: isize, _key_code: u16, chars: &str, flags: usize) {
    let Some(unit) = chars.encode_utf16().next() else { return };
    let scan = unsafe { VkKeyScanW(unit) };
    if scan == -1 {
        return eprintln!("harness: no key types {chars:?}");
    }
    let mut held = Vec::new();
    for (wanted, vk) in [
        (flags & (1 << 20 | 1 << 18) != 0, VK_CONTROL),
        (flags & (1 << 19) != 0, VK_MENU),
        (flags & (1 << 17) != 0 || scan & 0x100 != 0, VK_SHIFT),
    ] {
        if wanted {
            held.push(vk);
        }
    }
    let vk = VIRTUAL_KEY(scan as u16 & 0xff);
    let mut inputs: Vec<INPUT> = held.iter().map(|k| key(*k, false)).collect();
    inputs.extend([key(vk, false), key(vk, true)]);
    inputs.extend(held.iter().rev().map(|k| key(*k, true)));
    send(&inputs);
}

/// Clicks (with Ctrl held when `command`) at (`x`, `y`) logical pixels from `view`'s top left.
pub fn post_click(view: *mut View, x: f64, y: f64, command: bool, right: bool) {
    post_move(view, x, y);
    let (down, up) = if right {
        (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP)
    } else {
        (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP)
    };
    if command {
        send(&[key(VK_CONTROL, false), mouse(down), mouse(up), key(VK_CONTROL, true)]);
    } else {
        send(&[mouse(down), mouse(up)]);
    }
}

pub fn post_move(view: *mut View, x: f64, y: f64) {
    unsafe {
        let window = HWND(view);
        let scale = GetDpiForWindow(window) as f64 / USER_DEFAULT_SCREEN_DPI as f64;
        let mut at = POINT { x: (x * scale) as i32, y: (y * scale) as i32 };
        let _ = ClientToScreen(window, &mut at);
        let _ = SetCursorPos(at.x, at.y);
    }
}

/// Keys go to whatever has the focus; nothing here is addressed by number.
pub fn window_number(_view: *mut View) -> isize {
    0
}

/// Top-level windows the page's window owns: dialogs and popups.
pub fn child_window_count(view: *mut View) -> usize {
    struct Count(HWND, usize);
    extern "system" fn each(window: HWND, count: LPARAM) -> windows::core::BOOL {
        // SAFETY: the `Count` below, for the length of the call.
        let count = unsafe { &mut *(count.0 as *mut Count) };
        let shown = unsafe { IsWindowVisible(window) }.as_bool();
        if shown && unsafe { GetWindow(window, GW_OWNER) }.is_ok_and(|owner| owner == count.0) {
            count.1 += 1;
        }
        true.into()
    }
    let mut count = Count(unsafe { GetAncestor(HWND(view), GA_ROOT) }, 0);
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut count as isize)) };
    count.1
}
