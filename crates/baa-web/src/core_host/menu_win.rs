//! Native context menus (`TrackPopupMenu`) for the app's own UI. Like macOS's, a menu runs its own
//! message loop until it closes.

use std::cell::RefCell;

use windows::{
    core::HSTRING,
    Win32::{
        Foundation::{HWND, POINT},
        Graphics::Gdi::ClientToScreen,
        UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
    },
};

use super::native::View;
use crate::MenuItem;

thread_local! {
    static PENDING: RefCell<Vec<Box<dyn FnOnce()>>> = const { RefCell::new(Vec::new()) };
}

/// Runs `run` on a later turn of the message loop, with nothing borrowed.
pub(super) fn popup_soon(run: impl FnOnce() + 'static) {
    extern "system" fn fire(_: HWND, _: u32, timer: usize, _: u32) {
        let _ = unsafe { KillTimer(None, timer) };
        for run in PENDING.with(|p| std::mem::take(&mut *p.borrow_mut())) {
            run();
        }
    }
    PENDING.with(|p| p.borrow_mut().push(Box::new(run)));
    unsafe { SetTimer(None, 0, 0, Some(fire)) };
}

/// A menu for `items`. A picked item reports its index in `tags`, plus one: 0 is "nothing".
fn build(items: &[MenuItem], tags: &mut Vec<usize>) -> windows::core::Result<HMENU> {
    // `&` marks an access key and a tab starts the shortcut column; a label has neither.
    let text = |label: &str| HSTRING::from(label.replace('&', "&&").replace('\t', " "));
    unsafe {
        let menu = CreatePopupMenu()?;
        for item in items {
            match item {
                MenuItem::Separator => AppendMenuW(menu, MF_SEPARATOR, 0, None)?,
                MenuItem::Action { label, enabled, checked, id } => {
                    tags.push(*id);
                    let mut flags = MF_STRING;
                    if !enabled {
                        flags |= MF_GRAYED;
                    }
                    if *checked {
                        flags |= MF_CHECKED;
                    }
                    AppendMenuW(menu, flags, tags.len(), &text(label))?;
                }
                MenuItem::Submenu { label, items } => {
                    AppendMenuW(menu, MF_POPUP, build(items, tags)?.0 as usize, &text(label))?;
                }
            }
        }
        Ok(menu)
    }
}

/// Shows `items` at `(x, y)` (logical, from the top left of `view`) until the
/// menu closes; the picked item's id.
pub(super) fn popup(view: *mut View, x: f32, y: f32, items: &[MenuItem]) -> Option<usize> {
    let view = HWND(view);
    if items.is_empty() || !unsafe { IsWindow(Some(view)) }.as_bool() {
        return None;
    }
    let mut tags = Vec::new();
    let menu = build(items, &mut tags).inspect_err(|error| log::error!("menu: {error}")).ok()?;
    let picked = unsafe {
        let scale = GetDpiForWindow(view) as f32 / USER_DEFAULT_SCREEN_DPI as f32;
        let mut at = POINT { x: (x * scale).round() as i32, y: (y * scale).round() as i32 };
        let _ = ClientToScreen(view, &mut at);
        // The top-level window owns it: a page's own may be destroyed while the menu is open.
        let owner = GetAncestor(view, GA_ROOT);
        let picked = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, at.x, at.y, None, owner, None);
        let _ = DestroyMenu(menu);
        picked.0 as usize
    };
    tags.get(picked.checked_sub(1)?).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_menu_has_the_rows_labels_and_ids_of_its_items() {
        let items = [
            MenuItem::Action { label: "Cut & paste".into(), enabled: false, checked: true, id: 40 },
            MenuItem::Separator,
            MenuItem::Submenu { label: "More".into(), items: vec![MenuItem::action("Deep", 41)] },
            MenuItem::action("Last", 42),
        ];
        let mut tags = Vec::new();
        let menu = build(&items, &mut tags).unwrap();
        assert_eq!(tags, [40, 41, 42]);
        unsafe {
            assert_eq!(GetMenuItemCount(Some(menu)), 4);
            assert_eq!(GetMenuItemID(menu, 0), 1);
            assert_eq!(GetMenuItemID(menu, 3), 3);
            assert_eq!(GetMenuItemID(GetSubMenu(menu, 2), 0), 2);
            let state = GetMenuState(menu, 0, MF_BYPOSITION);
            assert_eq!(state & (MF_GRAYED | MF_CHECKED).0, (MF_GRAYED | MF_CHECKED).0);
            let mut label = [0u16; 32];
            let len = GetMenuStringW(menu, 0, Some(&mut label), MF_BYPOSITION) as usize;
            assert_eq!(String::from_utf16_lossy(&label[..len]), "Cut && paste");
            DestroyMenu(menu).unwrap();
        }
    }
}
