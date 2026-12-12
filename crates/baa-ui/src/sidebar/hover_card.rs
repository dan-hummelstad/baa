//! The card beside the tab row the pointer rests on (PLAN-dia.md §2.5, Phase 8): the tab's
//! title and host, and four of its menu's actions, over the page. On a closed folder or group
//! it is the flyout: its tabs, each a click away.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    time::Duration,
};

use baa_model::{now, FolderId, Pane, TabId, Zone};
use baa_web::WebHost;
use gpui::{div, prelude::*, px, AnyElement, Bounds, Context, Div, Hsla, Pixels, Point, Stateful, Window};

use crate::{
    browser::{cut_left, host_of, plain_text, shadow, tab_title, Browser},
    controls::Look,
    motion::{Feel, Key},
    theme::{ascii, r, surface, Theme},
};

/// Inside the 120 ms to 1.2 s that Dia was measured between.
pub(crate) const DELAY: Duration = Duration::from_millis(500);
/// How long the pointer may rest on its way to the card before the row under it takes over.
const TRANSIT: Duration = Duration::from_millis(250);
const W: f32 = 264.;
const H: f32 = 116.;
/// Past the sidebar's edge, onto the page.
const OFF: f32 = 6.;
/// The pointer's path to the card may stray this far above or below it.
const SLACK: f32 = 12.;

/// A flyout lists this many tabs, then says how many more there are.
const FLYOUT_ROWS: usize = 8;
const FLYOUT_ROW_H: f32 = 30.;

const OPEN: Key = ("hover-card", 0);
const TOP: Key = ("hover-card-top", 0);
const SWAP: Key = ("hover-card-swap", 0);
const HEIGHT: Key = ("hover-card-h", 0);

/// What a card is about: a tab's row or tile, or a closed folder or group.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Hovered {
    Tab(TabId),
    Folder(FolderId),
}

#[derive(Default)]
pub(crate) struct HoverCard {
    /// Each row's bounds at its last paint.
    rows: Rc<RefCell<HashMap<Hovered, Bounds<Pixels>>>>,
    /// The sidebar's bounds at its last paint: the card sits past its edge.
    pub(super) sidebar: Rc<Cell<Bounds<Pixels>>>,
    card: Rc<Cell<Bounds<Pixels>>>,
    under: Option<Hovered>,
    shown: Option<Hovered>,
    /// What the card showed before `shown`, fading out.
    was: Option<Hovered>,
    up: bool,
    on_card: bool,
    /// Where the pointer left the shown row, while it may be on its way to the card.
    transit: Option<Point<Pixels>>,
    /// Where the pointer was before the current move: a row's leave reports it already gone.
    pointer: Point<Pixels>,
    /// Bumped by every change, so a timer that is no longer wanted does nothing.
    generation: u64,
}

/// Whether the pointer, gone from `from` to `at`, is heading for `card`: inside the wedge from
/// where it left the row to the card's near edge.
pub(crate) fn toward(from: Point<Pixels>, at: Point<Pixels>, card: Bounds<Pixels>) -> bool {
    let (dx, reach) = (f32::from(at.x - from.x), f32::from(card.left() - from.x));
    if dx <= 0. || reach <= 0. {
        return false;
    }
    let t = (dx / reach).min(1.);
    let y = |edge: Pixels| f32::from(from.y) + (f32::from(edge) - f32::from(from.y)) * t;
    (y(card.top()) - SLACK..=y(card.bottom()) + SLACK).contains(&f32::from(at.y))
}

/// The card's title (the page's words: one line of them, nothing that could reorder or hide
/// text) and host.
pub(crate) fn card_text(title: &str, url: &str) -> (String, String) {
    (plain_text(title).chars().take(300).collect(), host_of(url))
}

impl<H: WebHost> Browser<H> {
    /// `el`, a tab's row or tile or a closed folder's header, measured for the card and telling
    /// it where the pointer is.
    pub(super) fn card_target(&self, id: Hovered, el: impl IntoElement, cx: &mut Context<Self>) -> Stateful<Div> {
        let rows = self.hover_card.rows.clone();
        div()
            .id(match id {
                Hovered::Tab(t) => ("card-target", t.0),
                Hovered::Folder(f) => ("flyout-target", f.0),
            })
            .relative()
            .on_hover(cx.listener(move |this, hovered: &bool, window, cx| {
                this.card_row(id, *hovered, window.mouse_position(), cx)
            }))
            .child(el)
            .child(
                gpui::canvas(move |bounds, _, _| { rows.borrow_mut().insert(id, bounds); }, |_, _, _, _| {})
                    .absolute()
                    .inset_0(),
            )
    }

    fn card_row(&mut self, id: Hovered, hovered: bool, at: Point<Pixels>, cx: &mut Context<Self>) {
        let c = &mut self.hover_card;
        if hovered {
            c.under = Some(id);
            // On its way to the card the pointer crosses other rows: they wait.
            if c.transit.is_some_and(|from| toward(from, at, c.card.get())) {
                return;
            }
            c.transit = None;
        } else if c.under == Some(id) {
            c.under = None;
            if c.up && c.shown == Some(id) {
                c.transit = Some(c.pointer);
                self.end_transit_later(cx);
            }
        } else {
            return;
        }
        self.settle_card(cx);
    }

    /// Every move in the window: once the pointer strays from its path to the card, the row
    /// under it (or nothing) takes over.
    pub(crate) fn track_card(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let c = &mut self.hover_card;
        c.pointer = at;
        if c.transit.is_some_and(|from| !c.on_card && !toward(from, at, c.card.get())) {
            c.transit = None;
            self.settle_card(cx);
        }
    }

    fn end_transit_later(&mut self, cx: &mut Context<Self>) {
        let generation = self.hover_card.generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TRANSIT).await;
            this.update(cx, |this, cx| {
                if this.hover_card.generation == generation && this.hover_card.transit.take().is_some() {
                    this.settle_card(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Brings the card to what the pointer is on now: the same, another row at once while it
    /// is up, a row after the delay while it is not, or away.
    fn settle_card(&mut self, cx: &mut Context<Self>) {
        let c = &mut self.hover_card;
        if c.on_card || c.transit.is_some() {
            return;
        }
        c.generation += 1;
        match c.under {
            None => {
                c.up = false;
                self.motion.to(OPEN, Feel::SpringyFast, 0.);
            }
            Some(id) if c.up => {
                if c.shown != Some(id) {
                    c.was = c.shown.replace(id);
                    self.motion.from(SWAP, Feel::Firm, 0., 1.);
                }
            }
            Some(id) => {
                let generation = c.generation;
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(DELAY).await;
                    this.update(cx, |this, cx| {
                        let c = &this.hover_card;
                        if c.generation == generation && c.under == Some(id) {
                            this.open_card(id, cx);
                        }
                    })
                    .ok();
                })
                .detach();
            }
        }
        cx.notify();
    }

    fn open_card(&mut self, id: Hovered, cx: &mut Context<Self>) {
        let Some(row) = self.hover_card.rows.borrow().get(&id).copied() else { return };
        let c = &mut self.hover_card;
        (c.up, c.shown, c.was) = (true, Some(id), None);
        let top = f32::from(row.top());
        self.motion.from(TOP, Feel::Firm, top, top);
        self.motion.from(OPEN, Feel::SpringyFast, 0., 1.);
        self.motion.from(SWAP, Feel::Firm, 1., 1.);
        let h = self.card_height(id);
        self.motion.from(HEIGHT, Feel::Firm, h, h);
        cx.notify();
    }

    fn card_hovered(&mut self, hovered: bool, cx: &mut Context<Self>) {
        let c = &mut self.hover_card;
        c.on_card = hovered;
        if hovered {
            c.transit = None;
        }
        self.settle_card(cx);
    }

    /// Nothing the page or the sidebar chose shows beside a menu, a drag or a prompt.
    fn card_hidden(&self, cx: &Context<Self>) -> bool {
        self.menu_open || cx.has_active_drag() || self.prompt_shown() || self.bar.is_some() || self.library.is_some()
    }

    pub(crate) fn render_hover_card(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let hidden = self.card_hidden(cx);
        let c = &mut self.hover_card;
        if hidden {
            if c.up || c.shown.is_some() {
                (c.up, c.shown, c.was, c.transit, c.on_card) = (false, None, None, None, false);
                c.generation += 1;
                self.motion.from(OPEN, Feel::SpringyFast, 0., 0.);
            }
            return None;
        }
        let open = self.motion.get(OPEN, Feel::SpringyFast);
        if !c.up && open <= 0.001 {
            (c.shown, c.was) = (None, None);
            return None;
        }
        let id = c.shown?;
        let row = c.rows.borrow().get(&id).copied()?;
        // It travels with its row as it does from row to row, but holds still under the
        // pointer: an action that moves the row (Pin) would carry the card out from under it.
        let row_top = f32::from(row.top());
        if !c.on_card && self.motion.target(TOP, Feel::Firm) != Some(row_top) {
            self.motion.to(TOP, Feel::Firm, row_top);
            window.request_animation_frame();
        }
        // A flyout and a tab's card differ in height: it springs between them as they crossfade.
        let target = self.card_height(id);
        if self.motion.target(HEIGHT, Feel::Firm) != Some(target) {
            self.motion.to(HEIGHT, Feel::Firm, target);
            window.request_animation_frame();
        }
        let h = self.motion.get(HEIGHT, Feel::Firm);
        let room = f32::from(window.viewport_size().height) - h - 8.;
        let top = self.motion.get(TOP, Feel::Firm).min(room).max(8.);
        let c = &self.hover_card;
        let left = f32::from(c.sidebar.get().right()) + OFF;
        let swap = self.motion.get(SWAP, Feel::Firm).clamp(0., 1.);
        let was = c.was.filter(|_| swap < 0.999);
        let measured = c.card.clone();
        let theme = self.theme();
        let card = div()
            .id("hover-card")
            .debug_selector(|| "hover-card".into())
            .absolute()
            .left(px(left))
            .top(px(top + 6. * (1. - open)))
            .w(px(W))
            .h(px(h))
            .overflow_hidden()
            // Pages are native views: only occluding keeps the pointer from them.
            .occlude()
            .opacity(open.clamp(0., 1.))
            .rounded(r(12.))
            .bg(surface::bg())
            .border_1()
            .border_color(if ascii() { crate::theme::ascii::frame() } else { surface::border() })
            .shadow(vec![
                shadow(Hsla { a: 0.16, ..theme.ink }, 8., 24.),
                shadow(Hsla { a: 0.08, ..theme.ink }, 1., 3.),
            ])
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| this.card_hovered(*hovered, cx)))
            .child(gpui::canvas(move |bounds, _, _| measured.set(bounds), |_, _, _, _| {}).absolute().inset_0())
            .children(was.and_then(|was| self.card_face(was, &theme, cx)).map(|f| f.opacity(1. - swap)))
            .children(self.card_face(id, &theme, cx).map(|f| f.opacity(swap)));
        Some(card.into_any_element())
    }

    fn card_height(&self, id: Hovered) -> f32 {
        match id {
            Hovered::Tab(_) => H,
            Hovered::Folder(f) => {
                let new_tab = self.session.folder(f).is_some_and(|f| f.live.is_none());
                let n = self.session.folder_tabs(f).count() + new_tab as usize;
                let more = if n > FLYOUT_ROWS { 18. } else { 0. };
                // Padding, the name, the rows.
                6. + 32. + FLYOUT_ROW_H * n.min(FLYOUT_ROWS + new_tab as usize) as f32 + more + 6.
            }
        }
    }

    /// What the card shows for `id`, laid over the card so two can crossfade.
    fn card_face(&self, id: Hovered, theme: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        match id {
            Hovered::Tab(id) => self.tab_face(id, theme, cx),
            Hovered::Folder(id) => self.flyout_face(id, theme, cx),
        }
    }

    /// A closed folder's or group's name and its tabs; a click on one shows it.
    fn flyout_face(&self, id: FolderId, theme: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        let folder = self.session.folder(id)?;
        let tabs: Vec<_> = self.session.folder_tabs(id).collect();
        let more = tabs.len().saturating_sub(FLYOUT_ROWS);
        let active = self.active_tab();
        // First, a new tab in it: the bar opens for one, as New Tab in Group does.
        let new_tab = folder.live.is_none().then(|| {
            let key = ("flyout-new-tab", id.0);
            let (h, p) = (self.motion.get(key, Feel::Hover), self.motion.get(key, Feel::Press));
            let row = div()
                .id(key)
                .debug_selector(|| "flyout-new-tab".into())
                .h(px(FLYOUT_ROW_H))
                .px(px(8.))
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded(r(8.))
                .bg(crate::theme::fade(surface::line().into(), h))
                .text_size(px(13.))
                .text_color(surface::ink())
                .child(crate::icons::icon("plus", 16. * (1. - 0.1 * p), surface::icon().into()))
                .child("New Tab")
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_bar(crate::command_bar::Mode::NewTab, window, cx);
                    if let Some(bar) = &mut this.bar {
                        bar.group = Some(id);
                    }
                }));
            self.tip(crate::browser::feel(row, key, cx), "New Tab in Group", None)
        });
        let rows = tabs.into_iter().take(FLYOUT_ROWS).map(|tab| {
            let tab_id = tab.id;
            let key = ("flyout-row", tab_id.0);
            let (h, p) = (self.motion.get(key, Feel::Hover), self.motion.get(key, Feel::Press));
            let (title, host) = card_text(tab_title(tab), &tab.url);
            let image = tab.favicon.as_ref().and_then(|url| self.favicons.get(url)).cloned();
            let selected = active == Some(tab_id);
            let row = div()
                .id(key)
                .debug_selector(move || format!("flyout-row-{}", tab_id.0))
                .h(px(FLYOUT_ROW_H))
                .px(px(8.))
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded(r(8.))
                .bg(crate::theme::fade(surface::line().into(), (h + if selected { 1. } else { 0. }).min(1.)))
                .when(ascii() && selected, |d| d.border_1().border_color(crate::theme::ascii::frame()))
                .child(super::tab_row::favicon(image, &title, false, 16. * (1. - 0.1 * p), theme))
                .child(div().flex_1().min_w_0().truncate().text_size(px(13.)).text_color(surface::ink()).child(title))
                .on_click(cx.listener(move |this, _, window, cx| this.activate_tab(tab_id, window, cx)));
            self.tip(crate::browser::feel(row, key, cx), host, None)
        });
        Some(
            div()
                .absolute()
                .inset_0()
                .p(px(6.))
                .flex()
                .flex_col()
                .child(
                    div()
                        .h(px(32.))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .text_size(px(12.))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(surface::muted())
                        .debug_selector(|| "flyout-name".into())
                        .truncate()
                        .child(plain_text(&folder.name)),
                )
                .children(new_tab)
                .children(rows)
                .when(more > 0, |d| {
                    d.child(
                        div()
                            .h(px(18.))
                            .px(px(8.))
                            .text_size(px(11.))
                            .text_color(surface::muted())
                            .child(format!("and {more} more")),
                    )
                }),
        )
    }

    /// One tab's title, host and actions.
    fn tab_face(&self, id: TabId, theme: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        let tab = self.session.tab(id)?;
        let (title, host) = card_text(tab_title(tab), &tab.url);
        let (zone, away, url) = (tab.zone, tab.away_from_pin().is_some(), tab.url.clone());
        let in_split = self.session.spaces().iter().any(|s| s.split.as_ref().is_some_and(|p| p.panes.contains(&Pane::Tab(id))));
        let action = |key: Key, glyph: &'static str, tip: &'static str, enabled: bool, cx: &mut Context<Self>| {
            self.tip(self.pressable(key, Look::Icon(glyph), enabled, theme, cx), tip, None)
        };
        let first = if zone == Zone::Today {
            action(("card-pin", id.0), "pin", "Pin", true, cx).on_click(cx.listener(move |this, _, window, cx| {
                this.session.toggle_pin(id);
                this.sync(window, cx);
            }))
        } else {
            action(("card-home", id.0), "undo-2", "Back to Pinned Page", away, cx)
                .on_click(cx.listener(move |this, _, window, cx| this.return_to_pin(id, window, cx)))
        };
        let favorite = zone == Zone::Favorite;
        let star = action(("card-favorite", id.0), "star", if favorite { "Remove from Favorites" } else { "Add to Favorites" }, true, cx)
            .on_click(cx.listener(move |this, _, window, cx| {
                let Some(space) = this.session.tab(id).map(|t| t.space) else { return };
                match favorite {
                    true => this.session.move_tab(id, space, Zone::Today, 0),
                    false => this.session.move_tab(id, space, Zone::Favorite, usize::MAX),
                }
                this.sync(window, cx);
            }));
        let can_split = in_split || self.active_tab().is_some_and(|a| a != id);
        let split = action(("card-split", id.0), "columns-2", if in_split { "Remove from Split" } else { "Add to Split" }, can_split, cx)
            .on_click(cx.listener(move |this, _, window, cx| {
                match (in_split, this.session.tab(id).map(|t| t.space), this.session.active_space()) {
                    (true, Some(space), _) => this.session.remove_from_split(space, Pane::Tab(id)),
                    (false, _, Some(space)) => {
                        this.session.add_to_split(space, id, usize::MAX, now());
                    }
                    _ => return,
                }
                this.sync(window, cx);
            }));
        let copy_key = ("card-copy", id.0);
        let copied = self.copied.is_some_and(|(k, _)| k == copy_key);
        let copy = action(copy_key, if copied { "check" } else { "link" }, if copied { "Copied" } else { "Copy Link" }, true, cx)
            .on_click(cx.listener(move |this, _, _, cx| this.copy_text(copy_key, url.clone(), cx)));
        Some(
            div()
                .absolute()
                .inset_0()
                .p(px(12.))
                .flex()
                .flex_col()
                .child(
                    div()
                        .h(px(36.))
                        .text_size(px(13.))
                        .line_height(px(18.))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(surface::ink())
                        .line_clamp(2)
                        .debug_selector(|| "hover-card-title".into())
                        .child(title),
                )
                // The host names whose page it is: whole, or cut on the left when it alone is too wide.
                .child(
                    cut_left(div().mt(px(2.)).text_size(px(12.)).text_color(surface::muted()))
                        .debug_selector(|| "hover-card-host".into())
                        .child(host),
                )
                .child(div().flex_1())
                .child(div().flex().gap(px(4.)).child(first).child(star).child(split).child(copy)),
        )
    }
}
