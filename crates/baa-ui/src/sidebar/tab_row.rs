//! A tab's row, a split's row, and what sits in them.

use std::time::Duration;

use baa_model::{Pane, Split, Tab, TabId, Zone};
use baa_web::{PageHandle, WebHost};
use gpui::{
    div, img, prelude::*, pulsating_between, px, Animation, AnimationExt, AnyElement, Context, DragMoveEvent,
    Hsla, MouseButton, SharedString, StyledImage, Transformation,
};

use super::{drop_line, row_h, DraggedTab, ROW_GAP};
use crate::{
    browser::{feel, shadow, tab_title, Browser, List, MenuKind},
    icons::icon,
    motion::Feel,
    theme::{ascii, fade, mix, r, Theme},
};

impl<H: WebHost> Browser<H> {
    /// How much of a row is in: below 1 while it grows in, or folds away
    /// (`shown`, a closing folder).
    pub(super) fn row_shown(&self, id: TabId, shown: f32) -> f32 {
        let growing = self.motion.get(("tab-in", id.0), Feel::Glide).clamp(0.0, 1.0);
        shown.min(1. - growing)
    }

    /// The split `tab` is a pane of.
    fn split_of(&self, tab: &Tab) -> Option<&Split> {
        self.session.space(tab.space)?.split.as_ref().filter(|split| split.panes.contains(&Pane::Tab(tab.id)))
    }

    /// A split shows as one row where its first tab is; its other tabs are left out.
    pub(super) fn split_lead(&self, tab: &Tab) -> bool {
        self.split_of(tab).is_none_or(|split| split.tabs().next() == Some(tab.id))
    }

    /// A tab's row, or its split's panes side by side in one row, as in Arc.
    // ponytail: the group row takes the lead pane's drop index; dropping above it puts a
    // tab next to that pane only.
    pub(super) fn render_tab_entry(&self, tab: &Tab, index: usize, shown: f32, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        // The line sits in the gap above the row the tab would land before, or under the
        // last row of its list. ponytail: no line where the next place is a split's hidden
        // pane; the drop still lands there.
        let list: List = (tab.space, tab.zone, tab.folder);
        let line = self.drop_slot(cx).filter(|(l, _)| *l == list).and_then(|(_, slot)| {
            let at = px(-(ROW_GAP / 2.) - 1.);
            if slot == index {
                Some(drop_line(theme).top(at))
            } else if slot == index + 1 && slot == self.list_len(list) {
                Some(drop_line(theme).bottom(at))
            } else {
                None
            }
        });
        let Some(split) = self.split_of(tab) else {
            let row = self.render_tab_row(tab, index, shown, theme, cx);
            return div().relative().child(row).children(line).into_any_element();
        };
        let mut rows = Vec::new();
        for pane in &split.panes {
            let cell = match pane {
                Pane::Tab(id) => match self.session.tab(*id) {
                    Some(t) => self.render_tab_row(t, index, shown, theme, cx).into_any_element(),
                    None => continue,
                },
                Pane::Mail => self.render_mail_cell(theme, cx).into_any_element(),
            };
            rows.push(div().flex_1().min_w_0().child(cell));
        }
        div().relative().flex().gap(px(2.)).rounded(r(10.)).bg(theme.glass).children(rows).children(line).into_any_element()
    }

    /// A split's mail pane in its sidebar row. The Archive is open on Mail while mail is in
    /// front, so this row only shows with one of the tabs in front.
    fn render_mail_cell(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let key = ("mail-cell", 0);
        let h = self.motion.get(key, Feel::Hover);
        feel(
            div()
                .id("mail-cell")
                .h(px(row_h()))
                .px(px(10.))
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded(r(10.))
                .bg(fade(theme.hover, h))
                .text_size(px(14.))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(theme.ink_muted)
                .on_click(cx.listener(|this, _, window, cx| this.show_mail(true, window, cx)))
                .child(icon("mail", 16., theme.ink_muted))
                .child("Mail"),
            key,
            cx,
        )
    }

    fn render_tab_row(
        &self,
        tab: &Tab,
        index: usize,
        shown: f32,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let id = tab.id;
        let (space, zone, folder) = (tab.space, tab.zone, tab.folder);
        let title = SharedString::from(tab_title(tab).to_string());
        let loading = self
            .pages
            .get(&id)
            .is_some_and(|(p, _)| p.read(cx).is_loading());
        let accent = theme.accent;
        let drag = DraggedTab {
            id,
            title: title.clone(),
            theme: *theme,
        };
        let key = ("tab", id.0);
        let (h, p) = (self.motion.get(key, Feel::Hover), self.motion.get(key, Feel::Press));
        let sel = self.motion.get(("sel", id.0), Feel::Glide).clamp(0.0, 1.0);
        // 1 while a row that just arrived is still growing in.
        let hidden = 1. - self.row_shown(id, shown);
        let close_key = ("tab-x", id.0);
        let (ch, cp) = (self.motion.get(close_key, Feel::Hover), self.motion.get(close_key, Feel::Press));

        let row = div()
            .id(("tab", id.0))
            .debug_selector(move || format!("tab-row:{}", id.0))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(10.))
            .h(px(row_h() * (1. - hidden)))
            .opacity(1. - hidden)
            .overflow_hidden()
            .px(px(10.))
            .mx(px(2.5 * p))
            .rounded(r(10.))
            .text_size(px(14.))
            .font_weight(gpui::FontWeight::MEDIUM)
            .bg(mix(fade(theme.hover, h), theme.glass_strong, sel))
            // Claude is driving it (PLAN-m4 D4: visible at all times).
            .when(self.agent.driven.contains(&id), |d| d.border_1().border_color(Hsla { a: 0.7, ..accent }))
            .when(sel > 0.0, |d| {
                d.shadow(vec![shadow(Hsla { a: 0.14 * sel, ..theme.ink }, 1., 3.)])
            })
            .when(ascii(), |d| {
                d.relative()
                    .gap(px(8.))
                    .font_weight(if sel > 0.5 { gpui::FontWeight::BOLD } else { gpui::FontWeight::NORMAL })
                    .text_color(mix(theme.ink_muted, theme.ink, sel.max(h)))
                    .child(div().absolute().left_0().opacity(sel).text_color(accent).child("▌"))
            })
            .on_click(cx.listener(move |this, _, window, cx| this.activate_tab(id, window, cx)))
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(move |this, _, window, cx| this.close_tab_id(id, window, cx)),
            )
            .on_drag(drag, |d, _, _, cx| cx.new(|_| d.clone()))
            // Its upper half is the place before it, its lower half the place after: the end
            // of a list (Pinned, a folder, Today) is the lower half of its last row.
            .on_drag_move(cx.listener(move |this, e: &DragMoveEvent<DraggedTab>, _, cx| {
                if e.bounds.contains(&e.event.position) {
                    let after = e.event.position.y > e.bounds.center().y;
                    this.aim_drop(Some(((space, zone, folder), index + after as usize)), cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e: &gpui::MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.open_menu(MenuKind::Tab(id), e.position, window, cx);
                }),
            )
            .child({
                let icon = favicon(tab.favicon.as_ref().and_then(|url| self.favicons.get(url)).cloned(), &title, loading, 16., theme);
                // A pinned tab that has left its pinned URL goes back there from its favicon.
                let away = zone == Zone::Pinned && tab.away_from_pin().is_some();
                div()
                    .id(("pin-home", id.0))
                    .debug_selector(move || format!("pin-home-{}", id.0))
                    .flex_none()
                    .when(away, |d| {
                        d.cursor_pointer().on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.return_to_pin(id, window, cx);
                        }))
                    })
                    .child(icon)
            })
            .child(div().flex_1().min_w_0().truncate().child(title))
            .children(self.render_speaker(id, theme, cx))
            .children(self.console_badge(("console-badge", id.0), &[id], cx))
            .child(feel(
                div()
                    .id(("close", id.0))
                    .size(px(20.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(r(5.))
                    .opacity(h.max(sel * 0.6))
                    .bg(fade(theme.glass_strong, ch))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.close_tab_id(id, window, cx);
                    }))
                    .child(icon("x", 14., mix(theme.ink_muted, theme.ink, ch)).with_transformation(
                        Transformation::scale(gpui::size(1. - 0.2 * cp, 1. - 0.2 * cp))
                            .with_rotation(gpui::radians(ch * std::f32::consts::FRAC_PI_2)),
                    )),
                close_key,
                cx,
            ));
        self.card_target(id, feel(row, key, cx), cx)
    }

    /// A playing or muted tab's speaker; clicking it mutes or unmutes.
    fn render_speaker(&self, id: TabId, theme: &Theme, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let muted = self.muted.contains(&id);
        if !muted && !self.audible.contains(&id) {
            return None;
        }
        let key = ("speaker", id.0);
        let (h, p) = (self.motion.get(key, Feel::Hover), self.motion.get(key, Feel::Press));
        // Overshoots past 1 on a toggle: the icon pops.
        let pop = self.motion.get(("mute-pop", id.0), Feel::Glide);
        let pop = if pop == 0.0 { 1.0 } else { pop };
        let scale = pop * (1. - 0.2 * p);
        let el = div()
            .id(("speaker", id.0))
            .size(px(20.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(r(5.))
            .bg(fade(theme.glass_strong, h))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.toggle_mute(id, cx);
            }))
            .child(
                icon(if muted { "volume-x" } else { "volume-2" }, 14., mix(theme.ink_muted, theme.ink, h))
                    .with_transformation(Transformation::scale(gpui::size(scale, scale))),
            );
        Some(feel(el, key, cx))
    }
}

pub(super) fn favicon(
    image: Option<std::sync::Arc<gpui::Image>>,
    title: &str,
    loading: bool,
    size: f32,
    theme: &Theme,
) -> AnyElement {
    let letter: SharedString = title
        .split("://")
        .last()
        .and_then(|s| s.trim_start_matches("www.").chars().next())
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_default()
        .into();
    let accent = theme.accent;
    let fallback = move || {
        div()
            .size(px(size))
            .flex()
            .items_center()
            .justify_center()
            .rounded(r(size / 4.))
            .bg(accent)
            .text_size(px(size * 0.56))
            .font_weight(gpui::FontWeight::BOLD)
            .text_color(gpui::white())
            .child(letter.clone())
            .into_any_element()
    };
    // The page fetches its favicon through its own Space's storage.
    let icon = match image {
        Some(image) => img(image)
            .size(px(size))
            .rounded(r(size / 4.))
            .with_fallback(fallback)
            .into_any_element(),
        None => fallback(),
    };
    if !loading {
        return icon;
    }
    // with_animation honours gpui's reduce_motion on its own.
    div()
        .size(px(size))
        .child(icon)
        .with_animation(
            "loading",
            Animation::new(Duration::from_millis(900))
                .repeat()
                .with_easing(pulsating_between(0.25, 1.0)),
            |d, t| d.opacity(t),
        )
        .into_any_element()
}
