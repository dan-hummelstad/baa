//! Native context menus for the app's own UI and for Chrome's.
//!
//! A menu runs its own nested event loop until it closes, so it is never
//! opened from inside a gpui update: gpui's state would stay borrowed while
//! its callbacks keep running under it. `popup_soon` opens it on a later run
//! loop turn instead.

use std::{ffi::c_int, rc::Rc};

use gpui::{App, Pixels, Window};

use super::{
    ffi, from_c,
    native,
    popup::{popup, popup_soon},
    profiles::is_ephemeral,
    PageKind, Shared,
};
use crate::{MenuDone, MenuItem, ProfileId};

/// Opens `items` at `at` (window coordinates) on a later run loop turn;
/// `done` gets the picked item's id.
pub fn show_menu(window: &mut Window, cx: &mut App, at: gpui::Point<Pixels>, items: Vec<MenuItem>, done: MenuDone) {
    let view = native::gpui_view(window);
    let handle = window.window_handle();
    let mut cx = cx.to_async();
    popup_soon(move || {
        let picked = popup(view, f32::from(at.x), f32::from(at.y), &items);
        let _ = gpui::AppContext::update_window(&mut cx, handle, |_, window, cx| done(picked, window, cx));
    });
}

/// Opens `items` over the page view (`view` is asked for when the menu is
/// about to open: the page may be gone by then) at (`x`, `y`) in it; `done`
/// gets the picked item's id. Later run loop turn, never inside a callback.
pub fn show_at(
    view: impl FnOnce() -> *mut native::View + 'static,
    x: f32,
    y: f32,
    items: Vec<MenuItem>,
    done: impl FnOnce(Option<usize>) + 'static,
) {
    popup_soon(move || done(popup(view(), x, y, &items)));
}

/// One row of a context menu, as Chrome flattened it.
pub(super) struct Row {
    pub(super) label: String,
    pub(super) command: c_int,
    pub(super) depth: u8,
    pub(super) kind: u8,
    pub(super) enabled: bool,
    pub(super) checked: bool,
}

impl Row {
    pub(super) fn from_c(items: *const ffi::MenuItem, count: usize) -> Vec<Row> {
        if items.is_null() {
            return Vec::new();
        }
        unsafe { std::slice::from_raw_parts(items, count) }
            .iter()
            .map(|item| Row {
                label: unsafe { from_c(item.label) },
                command: item.command,
                depth: item.depth,
                kind: item.kind,
                enabled: item.enabled,
                checked: item.checked,
            })
            .collect()
    }
}

/// The rows as a menu tree; an action's id is its row index.
pub(super) fn menu_tree(rows: &[Row]) -> Vec<MenuItem> {
    fn level(rows: &[Row], at: &mut usize, depth: u8) -> Vec<MenuItem> {
        let mut items = Vec::new();
        while let Some(row) = rows.get(*at).filter(|row| row.depth == depth) {
            let index = *at;
            *at += 1;
            items.push(match row.kind {
                ffi::MENU_SEPARATOR => MenuItem::Separator,
                ffi::MENU_SUBMENU => MenuItem::Submenu { label: row.label.clone(), items: level(rows, at, depth + 1) },
                _ => MenuItem::Action { label: row.label.clone(), enabled: row.enabled, checked: row.checked, id: index },
            });
        }
        items
    }
    let mut at = 0;
    let mut items = level(rows, &mut at, 0);
    // Rows that skip a depth (a malformed list) end the menu rather than loop.
    while at < rows.len() && rows[at].depth == 0 {
        items.extend(level(rows, &mut at, 0));
    }
    items
}

/// A pick in Chrome's menu that baa runs itself.
#[derive(Debug, PartialEq)]
pub(super) enum Own {
    /// Chrome's Inspect would open its window against our hidden one, so on a tab it is not run.
    Inspect,
    Shelf,
}

/// An incognito page gets nothing that would put it in baa.db; a popup and DevTools are no pages.
pub(super) fn offers_shelf(kind: PageKind, profile: ProfileId) -> bool {
    kind == PageKind::Tab && !is_ephemeral(profile)
}

/// `items` (from [`menu_tree`]) with Put on Shelf in it, above the last group: Inspect's. Its id
/// is one past `rows`.
pub(super) fn with_shelf(mut items: Vec<MenuItem>, rows: &[Row]) -> Vec<MenuItem> {
    let at = items.iter().rposition(|i| *i == MenuItem::Separator).unwrap_or(items.len());
    let shelf = MenuItem::Action { label: "Put on Shelf".into(), enabled: true, checked: false, id: rows.len() };
    items.splice(at..at, [MenuItem::Separator, shelf]);
    items
}

/// What to tell Chrome once the menu closed, and what baa does instead.
pub(super) fn menu_answer(rows: &[Row], picked: Option<usize>, kind: PageKind) -> (c_int, Option<Own>) {
    match picked.map(|index| (index, rows.get(index))) {
        Some((_, Some(row))) if row.kind == ffi::MENU_INSPECT && kind == PageKind::Tab => (-1, Some(Own::Inspect)),
        Some((_, Some(row))) => (row.command, None),
        Some((index, None)) if index == rows.len() => (-1, Some(Own::Shelf)),
        _ => (-1, None),
    }
}

/// Opens Chrome's menu over `shared`'s view and tells Chrome the outcome once;
/// `on_own` runs what baa does itself. `shelf`: the menu has Put on Shelf.
#[allow(clippy::too_many_arguments)]
pub(super) fn present_menu(shared: Rc<Shared>, id: u64, x: f32, y: f32, rows: Vec<Row>, kind: PageKind, shelf: bool, on_own: impl FnOnce(Own) + 'static) {
    let core = shared.core;
    let mut items = menu_tree(&rows);
    if shelf {
        items = with_shelf(items, &rows);
    }
    show_at(move || shared.container.page(), x, y, items, move |picked| {
        let (command, own) = menu_answer(&rows, picked, kind);
        (core.context_menu_done)(id, command);
        if let Some(own) = own {
            on_own(own);
        }
    });
}
