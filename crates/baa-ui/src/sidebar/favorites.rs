//! The favourites grid above the lists.

use baa_model::{SpaceId, Tab, Zone};
use baa_web::{PageHandle, WebHost};
use gpui::{div, prelude::*, px, AnyElement, Context, DragMoveEvent, Hsla, MouseButton, SharedString};

use super::{drag::lift, flip::flip_origin, hover_card::Hovered, tab_row::favicon, DraggedTab};
use crate::{
    browser::{feel, shadow, tab_title, Browser, List, MenuKind},
    motion::Feel,
    theme::{ascii, fade, mix, r, Theme},
};

impl<H: WebHost> Browser<H> {
    /// Favourites: the same tiles in every Space. With none yet, a thin strip that opens into a
    /// row when a dragged tab reaches it, so starting a drag never shifts the list. Over the
    /// grid a dragged tab's gap is a tile, and the tiles make room for it.
    pub(super) fn render_favorites(&self, space: SpaceId, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let list: List = (space, Zone::Favorite, None);
        let favorites: Vec<&Tab> = self.session.tabs(space, Zone::Favorite).collect();
        let dragged = self.dragged(cx);
        let from = favorites.iter().position(|t| Some(t.id) == dragged);
        let mut gap = self.drop_slot(cx).filter(|(l, _)| *l == list).map(|(_, slot)| slot);
        let active = self.active_tab();
        let accent = theme.accent;
        let gap_tile = || {
            let tile = div()
                .debug_selector(|| "drop-gap".into())
                .flex_1()
                .min_w_0()
                .h(px(FAV_H))
                .rounded(r(10.))
                .border_2()
                .border_color(accent)
                .bg(fade(theme.hover, 0.5));
            self.flip(("fav-gap", 0), tile)
        };
        let mut tiles: Vec<AnyElement> = Vec::new();
        for (i, tab) in favorites.iter().enumerate() {
            let id = tab.id;
            if Some(id) == dragged {
                continue;
            }
            let slot = i - from.is_some_and(|from| from < i) as usize;
            if gap.is_some_and(|g| g <= slot) {
                gap = None;
                tiles.push(gap_tile());
            }
            let selected = active == Some(id);
            let title = SharedString::from(tab_title(tab).to_string());
            let loading = self.pages.get(&id).is_some_and(|(p, _)| p.read(cx).is_loading());
            let drag: DraggedTab = self.dragged_tab(id, title.clone(), theme);
            let key = ("favorite", id.0);
            let (h, p) = (self.motion.get(key, Feel::Hover), self.motion.get(key, Feel::Press));
            let sel = self.motion.get(("sel", id.0), Feel::Glide).clamp(0.0, 1.0);
            // The tile shrinks inside a fixed cell, so pressing never moves its neighbours.
            let tile = div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .rounded(r(10.))
                .bg(mix(mix(theme.glass, theme.glass_strong, 0.6 * h), theme.glass_strong, sel))
                .when(ascii(), |d| d.border_1().border_color(mix(crate::theme::ascii::rule().into(), accent, sel)))
                .when(sel > 0.0 || selected, |d| {
                    d.shadow(vec![shadow(Hsla { a: 0.14 * sel, ..theme.ink }, 1., 3.)])
                })
                .child(favicon(
                    tab.favicon.as_ref().and_then(|url| self.favicons.get(url)).cloned(),
                    &title,
                    loading,
                    20. * (1. - 0.1 * p),
                    theme,
                ));
            let shown = slot;
            let cell = div()
                .id(("favorite", id.0))
                .debug_selector(move || format!("favorite-{shown}"))
                .flex_1()
                .min_w_0()
                .h(px(FAV_H))
                .p(px(3. * p))
                .flex()
                .items_center()
                .justify_center()
                .rounded(r(10.))
                .child(tile)
                .on_click(cx.listener(move |this, _, window, cx| this.activate_tab(id, window, cx)))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, e: &gpui::MouseDownEvent, window, cx| {
                        this.open_menu(MenuKind::Tab(id), e.position, window, cx)
                    }),
                )
                .on_drag(drag, lift)
                // Its left half is the place before it, its right half the place after.
                .on_drag_move(cx.listener(move |this, e: &DragMoveEvent<DraggedTab>, _, cx| {
                    if e.bounds.contains(&e.event.position) {
                        let after = e.event.position.x > e.bounds.center().x;
                        this.aim_drop(Some((list, slot + after as usize)), cx);
                    }
                }));
            tiles.push(self.flip(("fav", id.0), self.card_target(Hovered::Tab(id), feel(cell, key, cx), cx).flex_1().min_w_0()));
        }
        if gap.is_some() {
            tiles.push(gap_tile());
        }
        let empty = tiles.is_empty();
        let mut rows: Vec<Vec<AnyElement>> = Vec::new();
        for (i, tile) in tiles.into_iter().enumerate() {
            if i % FAV_PER_ROW == 0 {
                rows.push(Vec::new());
            }
            rows.last_mut().expect("pushed above").push(tile);
        }
        let rows = rows.into_iter().map(|row| div().flex().gap(px(8.)).children(row));
        div()
            .id("favorites")
            .relative()
            .flex_none()
            .when(empty, |d| d.h(px(8.)))
            .when(!empty, |d| d.mt(px(4.)).mb(px(8.)))
            .flex()
            .flex_col()
            .gap(px(8.))
            .rounded(r(10.))
            .child(flip_origin(&self.drag.flips))
            .on_drag_move(cx.listener(move |this, e: &DragMoveEvent<DraggedTab>, _, cx| {
                if empty && e.bounds.contains(&e.event.position) {
                    this.aim_drop(Some((list, 0)), cx);
                }
            }))
            .children(rows)
    }
}

/// Favourite tiles share their row's width, at most this many to a row.
const FAV_PER_ROW: usize = 4;
const FAV_H: f32 = 46.;
