//! Dragging tabs in the sidebar (PLAN-dia.md §2.8, Phase 7): the lifted preview, the gap that
//! follows the pointer through the lists, the drop, and the split cards over the page.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

use baa_model::{Entry, TabId, Zone};
use baa_web::WebHost;
use gpui::{
    div, prelude::*, px, relative, Animation, AnimationExt, AnyElement, App, Context, DragMoveEvent, Entity, Hsla,
    Pixels, Point, SharedString, Window,
};

use super::{
    flip::{FlipKey, Flips},
    row_h, Row,
};
use crate::{
    browser::{shadow, Browser, List, SIDEBAR_WIDTH},
    icons::icon,
    motion::{Feel, Key},
    theme::{ascii, fade, mix, r, surface, Theme},
};

/// The pointer's sideways speed, in px a second, that leans the preview all the way.
const LEAN_AT: f32 = 1600.;
/// The preview rights itself once the pointer has been still this long.
const LEAN_HOLD: Duration = Duration::from_millis(60);
const LEAN: Key = ("drag-lean", 0);

/// The tab being dragged and where on its row it was picked up, set as the drag starts.
type Held = Rc<Cell<Option<(TabId, Point<Pixels>)>>>;

/// What the drag in progress has done so far.
#[derive(Default)]
pub(crate) struct DragState {
    split_shown: bool,
    pub(super) flips: Rc<RefCell<Flips>>,
    held: Held,
    started: bool,
    /// The preview's lean, -1 to 1.
    lean: Rc<Cell<f32>>,
    last_move: Option<(Pixels, Instant)>,
    folding: bool,
}

impl<H: WebHost> Browser<H> {
    /// First thing in each sidebar frame: notices a drag starting (its gap opens where its row
    /// was, so picking a row up moves nothing) or ending, rights the preview, moves the rows.
    pub(super) fn track_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.drag.held.get().filter(|_| cx.has_active_drag()) {
            None => {
                self.drag.held.set(None);
                (self.drag.started, self.drag.last_move) = (false, None);
            }
            Some((id, _)) if !self.drag.started => {
                self.drag.started = true;
                self.drop_at = self.home_of(id);
            }
            Some(_) => {}
        }
        let now = cx.background_executor().now();
        let leaning = self.motion.target(LEAN, Feel::Springy).is_some_and(|t| t != 0.);
        if leaning && self.drag.last_move.is_none_or(|(_, at)| now.saturating_duration_since(at) > LEAN_HOLD) {
            self.motion.to(LEAN, Feel::Springy, 0.);
        }
        if leaning {
            window.request_animation_frame();
        }
        self.drag.lean.set(self.motion.get(LEAN, Feel::Springy));
        // A folding folder already springs the rows below it, up to the frame it settles in.
        let folding = !self.folder_motion.is_empty();
        let was_folding = std::mem::replace(&mut self.drag.folding, folding);
        let mut flips = self.drag.flips.borrow_mut();
        flips.snap = folding || was_folding;
        if flips.tick(now, cx.reduce_motion()) {
            window.request_animation_frame();
        }
    }

    /// Every move of a dragged tab, wherever it is: leans the preview with the pointer's speed.
    pub(super) fn lean_drag(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        if let Some((x, then)) = self.drag.last_move {
            let dt = now.saturating_duration_since(then).as_secs_f32();
            if dt > 0. {
                self.motion.to(LEAN, Feel::Springy, (f32::from(at.x - x) / dt / LEAN_AT).clamp(-1., 1.));
                cx.notify();
            }
        }
        self.drag.last_move = Some((at.x, now));
    }

    /// The tab being dragged, while it is.
    pub(super) fn dragged(&self, cx: &App) -> Option<TabId> {
        self.drag.held.get().map(|(id, _)| id).filter(|_| cx.has_active_drag())
    }

    /// The list `id` is drawn in and its place there.
    fn home_of(&self, id: TabId) -> Option<(List, usize)> {
        let tab = self.session.tab(id)?;
        let list = match tab.zone {
            Zone::Favorite => (self.session.active_space()?, Zone::Favorite, None),
            zone => (tab.space, zone, tab.folder),
        };
        Some((list, self.list_entries(list).iter().position(|e| *e == Entry::Tab(id))?))
    }

    /// `list` top to bottom: its tabs and, in Today, its groups, each where its first tab is.
    /// Places count both, as the model's Today indices do.
    pub(super) fn list_entries(&self, (space, zone, folder): List) -> Vec<Entry> {
        match folder {
            Some(folder) => self.session.folder_tabs(folder).map(|t| Entry::Tab(t.id)).collect(),
            None if zone == Zone::Today => self.session.today_entries(space),
            None => self.session.tabs(space, zone).map(|t| Entry::Tab(t.id)).collect(),
        }
    }

    /// The places in `list` with the dragged tab lifted out: where a tab dropped last goes.
    pub(super) fn list_end(&self, list: List, cx: &App) -> usize {
        let dragged = self.dragged(cx).map(Entry::Tab);
        self.list_entries(list).into_iter().filter(|e| Some(*e) != dragged).count()
    }

    /// The gap's place, while something is being dragged.
    pub(super) fn drop_slot(&self, cx: &Context<Self>) -> Option<(List, usize)> {
        self.drop_at.filter(|_| cx.has_active_drag())
    }

    pub(crate) fn aim_drop(&mut self, at: Option<(List, usize)>, cx: &mut Context<Self>) {
        if self.drop_at != at {
            self.drop_at = at;
            cx.notify();
        }
    }

    /// Lands the dragged tab in the gap, from where its preview was let go; nowhere when no gap
    /// shows.
    pub(crate) fn drop_tab(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(((space, zone, folder), index)) = self.drop_at.take() else { return };
        if let Some((_, grip)) = self.drag.held.get() {
            let key: FlipKey = (if zone == Zone::Favorite { "fav" } else { "row" }, id.0);
            self.drag.flips.borrow_mut().land(key, window.mouse_position() - grip);
        }
        match folder {
            Some(folder) => self.session.move_to_folder(id, folder, index),
            None => self.session.move_tab(id, space, zone, index),
        }
        self.sync(window, cx);
    }

    /// The empty place the dragged row would take, `h` tall.
    pub(super) fn drop_gap(&self, key: FlipKey, h: f32, theme: &Theme) -> Row {
        let el = div()
            .debug_selector(|| "drop-gap".into())
            .h(px(h))
            .rounded(r(10.))
            .bg(fade(theme.hover, 0.5))
            .when(ascii(), |d| d.border_1().border_color(crate::theme::ascii::rule()));
        Row { key, shown: 1., el: el.into_any_element() }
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

#[derive(Clone)]
pub(crate) struct DraggedTab {
    pub(crate) id: TabId,
    pub(super) title: SharedString,
    pub(super) theme: Theme,
    pub(super) held: Held,
    pub(super) lean: Rc<Cell<f32>>,
}

impl<H: WebHost> Browser<H> {
    pub(super) fn dragged_tab(&self, id: TabId, title: SharedString, theme: &Theme) -> DraggedTab {
        DraggedTab { id, title, theme: *theme, held: self.drag.held.clone(), lean: self.drag.lean.clone() }
    }
}

/// `on_drag`'s constructor: the preview, and the browser told which tab and where it was held.
pub(super) fn lift(d: &DraggedTab, grip: Point<Pixels>, _: &mut Window, cx: &mut App) -> Entity<DraggedTab> {
    d.held.set(Some((d.id, grip)));
    cx.new(|_| d.clone())
}

impl Render for DraggedTab {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        // gpui cannot turn a box, so Dia's tilt is drawn as the light would show it: the
        // preview runs a little ahead of the pointer and its shadow falls behind.
        let lean = self.lean.get();
        div()
            .relative()
            .left(px(4. * lean))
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
            .when(ascii(), |d| d.child(div().absolute().left_0().text_color(self.theme.accent).child("▌")))
            .child(div().truncate().child(self.title.clone()))
            // Lifts off the list: the shadow deepens as it lands under the pointer.
            .with_animation("lift", fade_in(), {
                let ink = self.theme.ink;
                move |d, t| {
                    let mut lift = shadow(Hsla { a: 0.22 * t, ..ink }, 2. + 6. * t, 6. + 14. * t);
                    lift.offset.x = px(-8. * lean);
                    d.opacity(0.7 + 0.25 * t).shadow(vec![lift])
                }
            })
    }
}

fn fade_in() -> Animation {
    Animation::new(Duration::from_millis(160)).with_easing(gpui::ease_out_quint())
}
