//! Dragging tabs in the sidebar: the dragged row, where it would land, and the drop.

use std::time::Duration;

use baa_model::{Entry, TabId, Zone};
use baa_web::WebHost;
use gpui::{
    div, prelude::*, px, relative, Animation, AnimationExt, AnyElement, Context, Div, DragMoveEvent, Hsla, SharedString,
    Window,
};

use super::row_h;
use crate::{
    browser::{shadow, Browser, List, SIDEBAR_WIDTH},
    icons::icon,
    motion::{Feel, Key},
    theme::{ascii, fade, mix, r, surface, Theme},
};

impl<H: WebHost> Browser<H> {
    /// Tabs in `list`, split panes and all: the place after its last one.
    pub(super) fn list_len(&self, (space, zone, folder): List) -> usize {
        match folder {
            Some(folder) => self.session.folder_tabs(folder).count(),
            None if zone == Zone::Today => self.session.today_entries(space).len(),
            None => self.session.tabs(space, zone).count(),
        }
    }

    /// The slot to draw a line at: only while something is being dragged.
    pub(super) fn drop_slot(&self, cx: &Context<Self>) -> Option<(List, usize)> {
        self.drop_at.filter(|_| cx.has_active_drag())
    }

    pub(crate) fn aim_drop(&mut self, at: Option<(List, usize)>, cx: &mut Context<Self>) {
        if self.drop_at != at {
            self.drop_at = at;
            cx.notify();
        }
    }

    /// Lands the dragged tab where the line shows; nowhere when there is none.
    pub(crate) fn drop_tab(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        let Some((list, slot)) = self.drop_at.take() else { return };
        let (space, zone, folder) = list;
        let here = self.session.tab(id).filter(|t| (t.space, t.zone, t.folder) == list).is_some();
        let from = here
            .then(|| match folder {
                Some(folder) => self.session.folder_tabs(folder).position(|t| t.id == id),
                // Today's slots count its groups too, as the model's do.
                None if zone == Zone::Today => self.session.today_entries(space).iter().position(|e| *e == Entry::Tab(id)),
                None => self.session.tabs(space, zone).position(|t| t.id == id),
            })
            .flatten();
        let index = landing(slot, from);
        match folder {
            Some(folder) => self.session.move_to_folder(id, folder, index),
            None => self.session.move_tab(id, space, zone, index),
        }
        self.sync(window, cx);
    }

    /// While a tab is dragged over the page (`shown`): a dashed card at each of its edges, Dia's
    /// "Add left split" and "Add right split". Each half of the page takes the drop and lights
    /// its card, so the target is the whole half and the card says what it does.
    pub(crate) fn render_split_drop(&mut self, shown: bool, theme: &Theme, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !shown {
            if std::mem::take(&mut self.drag.split_shown) {
                self.motion.forget("split-drop");
                self.motion.forget("split-card");
            }
            return None;
        }
        // The drag has just come onto the page.
        if !std::mem::replace(&mut self.drag.split_shown, true) {
            self.motion.to(SPLIT_IN, Feel::Firm, 1.);
            window.request_animation_frame();
        }
        let t = self.motion.get(SPLIT_IN, Feel::Firm);
        let accent = theme.accent;
        let half = |left: bool, cx: &mut Context<Self>| {
            let key = ("split-card", left as u64);
            let lit = self.motion.get(key, Feel::Hover).clamp(0., 1.);
            let ink = mix(surface::muted().into(), accent, lit);
            // Slides in from its own edge.
            let at = 12. - 24. * (1. - t);
            let card = div()
                .debug_selector(move || if left { "split-card-left" } else { "split-card-right" }.into())
                .absolute()
                .top(relative(0.5))
                .mt(px(-SPLIT_CARD.1 / 2.))
                .w(px(SPLIT_CARD.0))
                .h(px(SPLIT_CARD.1))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.))
                .opacity(t.clamp(0., 1.))
                .rounded(r(14.))
                .border_2()
                .border_dashed()
                .border_color(if ascii() { mix(crate::theme::ascii::frame().into(), accent, lit) } else { ink })
                .bg(mix(fade(surface::bg().into(), 0.88), fade(accent, 0.16), lit))
                .shadow(vec![shadow(Hsla { a: 0.10 + 0.08 * lit, ..theme.ink }, 4., 16.)])
                .text_size(px(13.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(ink)
                .child(icon("columns-2", 20., ink))
                .child(if left { "Add left split" } else { "Add right split" });
            let card = if left { card.left(px(at)) } else { card.right(px(at)) };
            div()
                .id(if left { "split-drop-left" } else { "split-drop-right" })
                .relative()
                .flex_1()
                .h_full()
                .on_drag_move(cx.listener(move |this, e: &DragMoveEvent<DraggedTab>, _, cx| {
                    let over = e.bounds.contains(&e.event.position) as u8 as f32;
                    if this.motion.target(key, Feel::Hover).unwrap_or(0.) != over {
                        this.motion.to(key, Feel::Hover, over);
                        cx.notify();
                    }
                }))
                .on_drop(cx.listener(move |this, d: &DraggedTab, window, cx| this.drop_in_split(d.id, left, window, cx)))
                .child(card)
        };
        // Occludes, or the page under it would take the hover (slot.rs forwards it to Chromium).
        Some(
            div()
                .id("split-drop")
                .debug_selector(|| "split-drop".into())
                .absolute()
                .inset_0()
                .occlude()
                // Back over the sidebar the cards step aside, ready to come back.
                .on_drag_move(cx.listener(|this, e: &DragMoveEvent<DraggedTab>, _, cx| {
                    let over = e.bounds.contains(&e.event.position) as u8 as f32;
                    if this.motion.target(SPLIT_IN, Feel::Firm) != Some(over) {
                        this.motion.to(SPLIT_IN, Feel::Firm, over);
                        cx.notify();
                    }
                }))
                .flex()
                .child(half(true, cx))
                .child(half(false, cx))
                .into_any_element(),
        )
    }
}

const SPLIT_IN: Key = ("split-drop", 0);
/// Dia's, measured on screen.
const SPLIT_CARD: (f32, f32) = (155., 260.);

/// What a drag in progress has shown so far.
#[derive(Default)]
pub(crate) struct DragState {
    split_shown: bool,
}

#[derive(Clone)]
pub(crate) struct DraggedTab {
    pub(crate) id: TabId,
    pub(super) title: SharedString,
    pub(super) theme: Theme,
}

impl Render for DraggedTab {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(px(SIDEBAR_WIDTH - 16.))
            .h(px(row_h()))
            .px(px(10.))
            .flex()
            .items_center()
            .rounded(r(10.))
            .bg(self.theme.glass_strong)
            .text_color(self.theme.ink)
            .text_size(px(14.))
            .font_weight(gpui::FontWeight::MEDIUM)
            .child(div().truncate().child(self.title.clone()))
            // Lifts off the list: the shadow deepens as it lands under the pointer.
            .with_animation("lift", fade_in(), {
                let ink = self.theme.ink;
                move |d, t| {
                    d.opacity(0.7 + 0.25 * t)
                        .shadow(vec![shadow(Hsla { a: 0.22 * t, ..ink }, 2. + 6. * t, 6. + 14. * t)])
                }
            })
    }
}

/// Where a tab dropped on `slot` goes once it is lifted out of the list: slots count the
/// list as drawn, the dragged tab (at `from`, if it is in this list) included.
pub(crate) fn landing(slot: usize, from: Option<usize>) -> usize {
    slot - from.is_some_and(|from| from < slot) as usize
}

/// The insertion line, for the gap between two rows; the caller places it.
pub(super) fn drop_line(theme: &Theme) -> Div {
    div().debug_selector(|| "drop-line".into()).absolute().left(px(6.)).right(px(6.)).h(px(2.)).rounded_full().bg(theme.accent)
}

fn fade_in() -> Animation {
    Animation::new(Duration::from_millis(160)).with_easing(gpui::ease_out_quint())
}
