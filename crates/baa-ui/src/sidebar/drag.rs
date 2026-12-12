//! Dragging tabs in the sidebar (PLAN-dia.md §2.8, Phase 7): the lifted preview, the gap that
//! follows the pointer through the lists, the drop, and the split cards over the page.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

use baa_model::{Entry, FolderId, Pane, TabId, Zone};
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

/// The tab, folder or group being dragged and where on it it was picked up, set as the drag
/// starts.
type Held = Rc<Cell<Option<(Entry, Point<Pixels>)>>>;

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
    /// The dragged folder's card height when it was picked up: its gap's.
    card_h: f32,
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
            Some((entry, _)) if !self.drag.started => {
                self.drag.started = true;
                self.drop_at = match entry {
                    Entry::Tab(id) => self.home_of(id),
                    Entry::Folder(id) => {
                        self.drag.card_h = self.drag.flips.borrow().height(("folder", id.0)).unwrap_or(row_h());
                        self.folder_home(id)
                    }
                };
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

    pub(super) fn dragging(&self, cx: &App) -> Option<Entry> {
        self.drag.held.get().map(|(e, _)| e).filter(|_| cx.has_active_drag())
    }

    pub(super) fn dragged(&self, cx: &App) -> Option<TabId> {
        match self.dragging(cx)? {
            Entry::Tab(id) => Some(id),
            Entry::Folder(_) => None,
        }
    }

    fn dragged_folder(&self, cx: &App) -> Option<FolderId> {
        match self.dragging(cx)? {
            Entry::Folder(id) => Some(id),
            Entry::Tab(_) => None,
        }
    }

    /// A top-level folder's or group's section and place: among the pinned folders, or among
    /// Today's entries.
    fn folder_home(&self, id: FolderId) -> Option<(List, usize)> {
        let f = self.session.folder(id).filter(|f| f.parent.is_none())?;
        match f.pinned {
            true => Some(((f.space, Zone::Pinned, None), self.pinned_folders(f.space).iter().position(|p| *p == id)?)),
            false => {
                let list = (f.space, Zone::Today, None);
                Some((list, self.list_entries(list).iter().position(|e| *e == Entry::Folder(id))?))
            }
        }
    }

    pub(super) fn pinned_folders(&self, space: baa_model::SpaceId) -> Vec<FolderId> {
        self.session.subfolders(space, None).filter(|f| f.pinned).map(|f| f.id).collect()
    }

    /// Where the gap shows in `list` (its pinned folders when `folders`): a tab's gap is in
    /// any list of tabs; a folder's only among the pinned folders or Today's entries, so a
    /// group never lands inside another.
    pub(super) fn gap_in(&self, list: List, folders: bool, cx: &App) -> Option<usize> {
        let (_, slot) = self.drop_at.filter(|(l, _)| *l == list && cx.has_active_drag())?;
        let fits = match self.dragged_folder(cx) {
            Some(_) if folders => list.1 == Zone::Pinned,
            Some(_) => list.1 == Zone::Today && list.2.is_none(),
            None => !folders,
        };
        fits.then_some(slot)
    }

    /// The gap's height: a row's, or the dragged card's.
    pub(super) fn gap_h(&self, cx: &App) -> f32 {
        match self.dragged_folder(cx) {
            Some(_) => self.drag.card_h,
            None => row_h(),
        }
    }

    /// While a tab or a folder is dragged over `el`, the gap goes where `aim` says, or closes.
    pub(super) fn aims<E: InteractiveElement>(el: E, aim: impl Fn(&Self, &App) -> Option<(List, usize)> + Clone + 'static, cx: &mut Context<Self>) -> E {
        let for_folder = aim.clone();
        el.on_drag_move(cx.listener(move |this, e: &DragMoveEvent<DraggedTab>, _, cx| {
            if e.bounds.contains(&e.event.position) {
                this.aim_drop(aim(this, cx), cx);
            }
        }))
        .on_drag_move(cx.listener(move |this, e: &DragMoveEvent<DraggedFolder>, _, cx| {
            if e.bounds.contains(&e.event.position) {
                this.aim_drop(for_folder(this, cx), cx);
            }
        }))
    }

    /// `el` takes a dragged folder to the place before it (its upper half) or after it.
    pub(super) fn folder_aim(&self, el: AnyElement, list: List, slot: usize, cx: &mut Context<Self>) -> AnyElement {
        div()
            .child(el)
            .on_drag_move(cx.listener(move |this, e: &DragMoveEvent<DraggedFolder>, _, cx| {
                if e.bounds.contains(&e.event.position) {
                    let after = e.event.position.y > e.bounds.center().y;
                    this.aim_drop(Some((list, slot + after as usize)), cx);
                }
            }))
            .into_any_element()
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

    /// The places in `list` with what is dragged lifted out: where it goes when dropped last.
    /// A folder's places in Pinned are among the pinned folders.
    pub(super) fn list_end(&self, list: List, cx: &App) -> usize {
        let dragged = self.dragging(cx);
        if list.1 == Zone::Pinned && list.2.is_none() && self.dragged_folder(cx).is_some() {
            return self.pinned_folders(list.0).into_iter().filter(|f| Some(Entry::Folder(*f)) != dragged).count();
        }
        self.list_entries(list).into_iter().filter(|e| Some(*e) != dragged).count()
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
        if let Some(tab) = self.session.tab(id).filter(|t| self.carries_split(t) == Some(false)) {
            self.session.remove_from_split(tab.space, Pane::Tab(id));
        }
        match folder {
            Some(folder) => self.session.move_to_folder(id, folder, index),
            None => self.session.move_tab(id, space, zone, index),
        }
        self.sync(window, cx);
    }

    /// Lands the dragged folder or group in the gap: in Pinned it is pinned, in Today unpinned.
    pub(crate) fn drop_folder(&mut self, id: FolderId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(((_, zone, _), index)) = self.drop_at.take() else { return };
        if let Some((_, grip)) = self.drag.held.get() {
            self.drag.flips.borrow_mut().land(("folder", id.0), window.mouse_position() - grip);
        }
        self.session.move_folder(id, zone == Zone::Pinned, index);
        self.sync(window, cx);
    }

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
    d.held.set(Some((Entry::Tab(d.id), grip)));
    cx.new(|_| d.clone())
}

/// A folder or group picked up by its header; its preview is the card's header and a count.
#[derive(Clone)]
pub(crate) struct DraggedFolder {
    pub(crate) id: FolderId,
    pub(super) name: SharedString,
    pub(super) glyph: &'static str,
    pub(super) tabs: usize,
    pub(super) theme: Theme,
    pub(super) held: Held,
    pub(super) lean: Rc<Cell<f32>>,
}

impl<H: WebHost> Browser<H> {
    pub(super) fn dragged_folder_value(&self, id: FolderId, name: SharedString, glyph: &'static str, theme: &Theme) -> DraggedFolder {
        let tabs = self.session.folder_tabs(id).count();
        DraggedFolder { id, name, glyph, tabs, theme: *theme, held: self.drag.held.clone(), lean: self.drag.lean.clone() }
    }
}

pub(super) fn lift_folder(d: &DraggedFolder, grip: Point<Pixels>, _: &mut Window, cx: &mut App) -> Entity<DraggedFolder> {
    d.held.set(Some((Entry::Folder(d.id), grip)));
    cx.new(|_| d.clone())
}

impl Render for DraggedFolder {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (lean, theme) = (self.lean.get(), self.theme);
        let count = match self.tabs {
            1 => "1 tab".to_string(),
            n => format!("{n} tabs"),
        };
        div()
            .relative()
            .left(px(4. * lean))
            .w(px(SIDEBAR_WIDTH - 16.))
            .px(px(10.))
            .pb(px(8.))
            .flex()
            .flex_col()
            .rounded(r(10.))
            .bg(theme.glass_strong)
            .border_1()
            .border_color(if ascii() { crate::theme::ascii::frame().into() } else { theme.divider })
            .child(
                div()
                    .h(px(row_h() + 6.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .text_size(px(14.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(theme.ink)
                    .child(icon(self.glyph, 16., theme.ink))
                    .child(div().truncate().child(self.name.clone())),
            )
            .child(div().pl(px(26.)).text_size(px(12.)).text_color(theme.ink_muted).child(count))
            .with_animation("lift", fade_in(), move |d, t| {
                let mut lift = shadow(Hsla { a: 0.22 * t, ..theme.ink }, 2. + 6. * t, 6. + 14. * t);
                lift.offset.x = px(-8. * lean);
                d.opacity(0.7 + 0.25 * t).shadow(vec![lift])
            })
    }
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
