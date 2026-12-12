//! The favourites grid above the lists.

use baa_model::{SpaceId, Tab, Zone};
use baa_web::{PageHandle, WebHost};
use gpui::{div, prelude::*, px, AnyElement, Context, Hsla, MouseButton, SharedString};

use super::{favicon, DraggedTab};
use crate::{
    browser::{feel, shadow, tab_title, Browser, MenuKind},
    motion::Feel,
    theme::{ascii, mix, r, Theme},
};

impl<H: WebHost> Browser<H> {
    /// Favourites: the same tiles in every Space. With none yet, a thin strip
    /// that opens into a row while a tab is dragged over it, so starting a
    /// drag never shifts the list.
    pub(super) fn render_favorites(&self, space: SpaceId, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let favorites: Vec<&Tab> = self.session.tabs(space, Zone::Favorite).collect();
        let empty = favorites.is_empty();
        let active = self.active_tab();
        let (accent, glass) = (theme.accent, theme.glass);
        let tiles = favorites.into_iter().enumerate().map(|(i, tab)| {
            let id = tab.id;
            let selected = active == Some(id);
            let title = SharedString::from(tab_title(tab).to_string());
            let loading = self.pages.get(&id).is_some_and(|(p, _)| p.read(cx).is_loading());
            let drag = DraggedTab {
                id,
                title: title.clone(),
                theme: *theme,
            };
            let key = ("favorite", id.0);
            let (h, p) = (self.motion.get(key, Feel::Hover), self.motion.get(key, Feel::Press));
            let sel = self.motion.get(("sel", id.0), Feel::Glide).clamp(0.0, 1.0);
            let hidden = self.motion.get(("tab-in", id.0), Feel::Glide).clamp(0.0, 1.0);
            // The tile shrinks inside a fixed cell, so pressing never moves its neighbours.
            let inset = 3. * p + 16. * hidden;
            let tile = div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .rounded(r(10.))
                .opacity(1. - hidden)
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
            let cell = div()
                .id(("favorite", id.0))
                .debug_selector(move || format!("favorite-{i}"))
                .flex_1()
                .min_w_0()
                .h(px(FAV_H))
                .p(px(inset))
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
                .on_drag(drag, |d, _, _, cx| cx.new(|_| d.clone()))
                .drag_over::<DraggedTab>(move |s, _, _, _| s.border_2().border_color(accent))
                .on_drop(cx.listener(move |this, d: &DraggedTab, window, cx| {
                    this.session.move_tab(d.id, space, Zone::Favorite, i);
                    this.sync(window, cx);
                }));
            self.card_target(id, feel(cell, key, cx), cx).flex_1().min_w_0().into_any_element()
        });
        let mut rows: Vec<Vec<AnyElement>> = Vec::new();
        for (i, tile) in tiles.enumerate() {
            if i % FAV_PER_ROW == 0 {
                rows.push(Vec::new());
            }
            rows.last_mut().expect("pushed above").push(tile);
        }
        let rows = rows.into_iter().map(|row| div().flex().gap(px(8.)).children(row));
        div()
            .id("favorites")
            .flex_none()
            .when(empty, |d| d.h(px(8.)))
            .when(!empty, |d| d.mt(px(4.)).mb(px(8.)))
            .flex()
            .flex_col()
            .gap(px(8.))
            .rounded(r(10.))
            .drag_over::<DraggedTab>(move |s, _, _, _| s.bg(glass).min_h(px(FAV_H)))
            .on_drop(cx.listener(move |this, d: &DraggedTab, window, cx| {
                this.session.move_tab(d.id, space, Zone::Favorite, usize::MAX);
                this.sync(window, cx);
            }))
            .children(rows)
    }
}

/// Favourite tiles share their row's width, at most this many to a row.
const FAV_PER_ROW: usize = 4;
const FAV_H: f32 = 46.;
