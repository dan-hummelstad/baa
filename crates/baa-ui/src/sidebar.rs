//! Sidebar (PLAN.md §3, pen.dev "Arc — Personal Space"): toolbar with room for
//! the traffic lights, URL bar, the Space's pinned and Today tabs with drag
//! reorder, New Tab, and the Space dots.

mod bottom_bar;
mod drag;
mod favorites;
mod flip;
mod folders;
pub(crate) mod hover_card;
mod tab_row;
mod window_controls;

pub(crate) use drag::{DragState, DraggedFolder, DraggedTab};
pub(crate) use hover_card::HoverCard;
pub(crate) use window_controls::drag_or_zoom;
use flip::{flip_origin, Flip, FlipKey};

use crate::theme::r;
use std::time::Duration;

use baa_model::{Entry, SpaceId, Zone};
use baa_web::WebHost;
use gpui::{
    div, prelude::*, px, Animation, AnimationExt, AnyElement, Context, DragMoveEvent, Hsla, MouseButton,
    SharedString, Transformation, Window,
};

use crate::{
    browser::{feel, Browser, List, MenuKind, SIDEBAR_WIDTH},
    command_bar::Mode,
    icons::icon,
    motion::Feel,
    theme::{ascii, fade, mix, Theme},
};

/// Arc's rows, or ASCII Chrome's one-line rows.
fn row_h() -> f32 {
    if ascii() { 24. } else { 36. }
}

impl<H: WebHost> Browser<H> {
    pub(crate) fn render_sidebar(&mut self, theme: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.track_drag(window, cx);
        if self.library.is_some() {
            return self.render_library(theme, window, cx);
        }
        let Some(space) = self.active_space().map(|s| s.id) else {
            return div().into_any_element();
        };
        let (space_icon, space_name) = self
            .active_space()
            .map(|s| (s.icon.clone(), s.name.clone()))
            .unwrap_or_default();

        let today: List = (space, Zone::Today, None);
        let pinned: List = (space, Zone::Pinned, None);
        let lists = div()
            .id("zones")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, e: &gpui::MouseDownEvent, window, cx| {
                    this.open_menu(MenuKind::Sidebar, e.position, window, cx)
                }),
            )
            .relative()
            .left(px(self.slide.value() * SIDEBAR_WIDTH))
            .opacity(1.0 - self.slide.value().abs().min(1.0) * 0.6)
            .pt(px(1.))
            .flex()
            .flex_col()
            .gap(px(ROW_GAP))
            .child(flip_origin(&self.drag.flips))
            .child(
                div()
                    .flex_none()
                    .h(px(row_h()))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .text_size(px(13.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(theme.ink_muted)
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, e: &gpui::MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.open_menu(MenuKind::Space(space), e.position, window, cx);
                        }),
                    )
                    .child(
                        div()
                            .id("space-icon")
                            .w(px(16.))
                            .flex()
                            .justify_center()
                            .text_size(px(15.))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, e: &gpui::ClickEvent, window, cx| {
                                this.open_space_picker(space, true, e.position(), window, cx)
                            }))
                            .child(SharedString::from(space_icon)),
                    )
                    .child(match self.renaming.as_ref().filter(|_| self.renaming_folder.is_none()) {
                        // Named in place: Enter keeps it, Esc leaves it as it was.
                        Some(field) => div()
                            .id("space-name")
                            .flex_1()
                            .min_w_0()
                            .px(px(4.))
                            .rounded(r(4.))
                            .bg(theme.glass_strong)
                            .text_color(theme.ink)
                            .track_focus(&self.input_focus)
                            .on_key_down(cx.listener(Self::on_input_key))
                            .on_mouse_down_out(cx.listener(|this, _, window, cx| this.commit_rename(window, cx)))
                            .child(field.render(
                                true,
                                "Space name",
                                theme.ink,
                                theme.ink_muted,
                                Hsla { a: 0.3, ..theme.accent },
                            ))
                            .with_animation("rename-in", rename_in(), |d, t| d.opacity(0.6 + 0.4 * t))
                            .into_any_element(),
                        None => div()
                            .id("space-name")
                            .on_click(cx.listener(|this, _, window, cx| {
                                if crate::motion::double_click(("space-name", 0)) {
                                    this.start_rename(window, cx);
                                }
                            }))
                            .child(SharedString::from(space_name))
                            .into_any_element(),
                    }),
            )
            .when(ascii(), |d| d.child(crate::theme::ascii::rule_label("PINNED", theme.ink_faint).flex_none().h(px(20.))))
            // Folders belong to the pinned section: one column, so they move as one.
            .child(
                div()
                    .flex()
                    .flex_none()
                    .flex_col()
                    .gap(px(ROW_GAP))
                    .children(self.pinned_folder_rows(space, theme, cx))
                    .child(self.render_zone(space, Zone::Pinned, theme, cx)),
            )
            // As in Arc, no divider over an empty Today: the last pinned row's lower half
            // is still the end of Pinned.
            .when(ascii() || !self.session.today_entries(space).is_empty(), |d| d.child(self.flip(("today-rule", 0), if ascii() {
                crate::theme::ascii::rule_label("TODAY", theme.ink_faint).debug_selector(|| "today-rule".into()).flex_none().h(px(20.)).mt(px(4.))
            } else {
                div()
                    .debug_selector(|| "today-rule".into())
                    .flex_none()
                    .h(px(22.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .child(div().w_full().h(px(1.)).bg(theme.divider))
            }
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, e: &gpui::MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.open_menu(MenuKind::Today, e.position, window, cx);
                }),
            )
            // The whole divider is the end of Pinned.
            .on_drag_move(cx.listener(move |this, e: &DragMoveEvent<DraggedTab>, _, cx| {
                if e.bounds.contains(&e.event.position) {
                    this.aim_drop(Some((pinned, this.list_end(pinned, cx))), cx);
                }
            }))
            .on_drag_move(cx.listener(move |this, e: &DragMoveEvent<DraggedFolder>, _, cx| {
                if e.bounds.contains(&e.event.position) {
                    this.aim_drop(Some((pinned, this.list_end(pinned, cx))), cx);
                }
            })))))
            .child(
                {
                    let key = ("new-tab", 0);
                    let (h, p) = (self.motion.get(key, Feel::Hover), self.motion.get(key, Feel::Press));
                    self.flip(key, feel(
                        div()
                            .id("new-tab")
                            .debug_selector(|| "new-tab".into())
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(px(10.))
                            .h(px(row_h()))
                            .px(px(10.))
                            .mx(px(2.5 * p))
                            .rounded(r(10.))
                            .text_size(px(14.))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(mix(theme.ink_muted, theme.ink, h))
                            .bg(fade(theme.hover, h))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.open_bar(Mode::NewTab, window, cx)),
                            )
                            // New tabs open under this row, and a dropped one lands there too.
                            .on_drag_move(cx.listener(move |this, e: &DragMoveEvent<DraggedTab>, _, cx| {
                                if e.bounds.contains(&e.event.position) {
                                    this.aim_drop(Some((today, 0)), cx);
                                }
                            }))
                            .on_drag_move(cx.listener(move |this, e: &DragMoveEvent<DraggedFolder>, _, cx| {
                                if e.bounds.contains(&e.event.position) {
                                    this.aim_drop(Some((today, 0)), cx);
                                }
                            }))
                            // The plus turns a quarter as the pointer arrives.
                            .child(icon("plus", 16., mix(theme.ink_muted, theme.ink, h)).with_transformation(
                                Transformation::rotate(gpui::radians(h * std::f32::consts::FRAC_PI_2)),
                            ))
                            .child("New Tab")
                            .when(ascii(), |d| {
                                d.child(div().flex_1()).child(div().text_color(theme.ink_faint).child("⌘T"))
                            }),
                        key,
                        cx,
                    ))
                },
            )
            .child(self.render_zone(space, Zone::Today, theme, cx))
            // Under the last tab: the end of Today.
            .child(
                div()
                    .flex_1()
                    .min_h(px(row_h()))
                    .on_drag_move(cx.listener(move |this, e: &DragMoveEvent<DraggedTab>, _, cx| {
                        if e.bounds.contains(&e.event.position) {
                            this.aim_drop(Some((today, this.list_end(today, cx))), cx);
                        }
                    }))
                    .on_drag_move(cx.listener(move |this, e: &DragMoveEvent<DraggedFolder>, _, cx| {
                        if e.bounds.contains(&e.event.position) {
                            this.aim_drop(Some((today, this.list_end(today, cx))), cx);
                        }
                    })),
            );

        let measured = self.hover_card.sidebar.clone();
        div()
            .relative()
            .w(px(SIDEBAR_WIDTH))
            .h_full()
            .flex()
            .flex_col()
            .child(gpui::canvas(move |bounds, _, _| measured.set(bounds), |_, _, _, _| {}).absolute().inset_0())
            .pr(px(8.))
            .pb(px(4.))
            .pl(px(8.))
            // One place takes the drop, wherever in the sidebar the pointer is: the tab lands in
            // the gap. Off the sidebar the gap closes.
            .on_drag_move(cx.listener(|this, e: &DragMoveEvent<DraggedTab>, _, cx| {
                this.lean_drag(e.event.position, cx);
                if !e.bounds.contains(&e.event.position) {
                    this.aim_drop(None, cx);
                }
            }))
            .on_drop(cx.listener(|this, d: &DraggedTab, window, cx| this.drop_tab(d.id, window, cx)))
            .on_drag_move(cx.listener(|this, e: &DragMoveEvent<DraggedFolder>, _, cx| {
                this.lean_drag(e.event.position, cx);
                if !e.bounds.contains(&e.event.position) {
                    this.aim_drop(None, cx);
                }
            }))
            .on_drop(cx.listener(|this, d: &DraggedFolder, window, cx| this.drop_folder(d.id, window, cx)))
            .on_scroll_wheel(cx.listener(|this, e, window, cx| this.on_chrome_scroll(e, window, cx)))
            .child(self.render_favorites(space, theme, cx))
            // The lists travel when the favourites open for a drag or close after it.
            .child(self.flip(("zones", 0), lists))
            .children(self.render_mini_player(theme, cx))
            .children(self.render_agent_strip(theme, cx))
            .children(self.render_data_notice(theme, cx))
            .children(self.render_update_card(theme, cx))
            .child(self.render_bottom_bar(theme, cx))
            .into_any_element()
    }

    fn render_zone(
        &self,
        space: SpaceId,
        zone: Zone,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let list: List = (space, zone, None);
        let rows = self.tab_rows(list, 1.0, theme, cx);
        let empty = rows.is_empty();
        div()
            .id(match zone {
                Zone::Pinned => "pinned",
                Zone::Today => "today",
                Zone::Favorite => "favorites",
            })
            .flex()
            .flex_none()
            .flex_col()
            // No gap: `stack` spaces the rows.
            // An empty zone still needs somewhere to drop.
            .min_h(px(8.))
            .relative()
            .on_drag_move(cx.listener(move |this, e: &DragMoveEvent<DraggedTab>, _, cx| {
                if empty && e.bounds.contains(&e.event.position) {
                    this.aim_drop(Some((list, 0)), cx);
                }
            }))
            // Over the pinned tabs a folder goes to the end of the pinned folders.
            .on_drag_move(cx.listener(move |this, e: &DragMoveEvent<DraggedFolder>, _, cx| {
                if e.bounds.contains(&e.event.position) && (zone == Zone::Pinned || empty) {
                    let at = if zone == Zone::Pinned { this.list_end(list, cx) } else { 0 };
                    this.aim_drop(Some((list, at)), cx);
                }
            }))
            .children(self.stack(rows, false))
    }

    /// The pinned folders, as the drag in progress has them.
    fn pinned_folder_rows(&self, space: SpaceId, theme: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let list: List = (space, Zone::Pinned, None);
        let dragged = self.dragging(cx);
        let mut gap = self.gap_in(list, true, cx);
        let gap_row = |cx: &mut Context<Self>| {
            let Row { key, el, .. } = self.drop_gap(("gap", 0), self.gap_h(cx), theme);
            self.flip(key, div().child(el))
        };
        let mut rows = Vec::new();
        let mut slot = 0;
        for f in self.session.subfolders(space, None).filter(|f| f.pinned) {
            if Some(Entry::Folder(f.id)) == dragged {
                continue;
            }
            if gap == Some(slot) {
                gap = None;
                rows.push(gap_row(cx));
            }
            let card = self.render_folder(f, 1.0, theme, cx);
            rows.push(self.flip(("folder", f.id.0), div().child(self.folder_aim(card, list, slot, cx))));
            slot += 1;
        }
        if gap.is_some() {
            rows.push(gap_row(cx));
        }
        rows
    }

    /// `list`'s rows, and in Today its groups, folded to `shown` (its active tab stays), as the
    /// drag in progress has them: the dragged tab lifted out, and a gap where it would land.
    pub(super) fn tab_rows(&self, list: List, shown: f32, theme: &Theme, cx: &mut Context<Self>) -> Vec<Row> {
        let entries = self.list_entries(list);
        let dragged = self.dragging(cx);
        // A split's row stays whole when one of its panes is picked up.
        let lifted = |e: Entry| {
            Some(e) == dragged
                && match e {
                    Entry::Tab(id) => self.session.tab(id).is_some_and(|t| self.split_of(t).is_none()),
                    Entry::Folder(_) => true,
                }
        };
        let from = entries.iter().position(|e| Some(*e) == dragged);
        let mut gap = self.gap_in(list, false, cx);
        let gap_h = self.gap_h(cx);
        // Today's own entries move a dragged folder or group: never into a group.
        let aims = list.1 == Zone::Today && list.2.is_none();
        let active = self.active_tab();
        let mut rows = Vec::new();
        for (i, entry) in entries.into_iter().enumerate() {
            if lifted(entry) {
                continue;
            }
            // Places count the list with the dragged tab out of it.
            let slot = i - from.is_some_and(|from| from < i) as usize;
            if gap.is_some_and(|g| g <= slot) {
                gap = None;
                rows.push(self.drop_gap(("gap", 0), gap_h, theme));
            }
            match entry {
                Entry::Tab(id) => {
                    let Some(tab) = self.session.tab(id).filter(|t| self.split_lead(t)) else { continue };
                    let stays = active == Some(id);
                    let shown = if stays { 1.0 } else { shown };
                    if shown <= 0.0 {
                        continue;
                    }
                    let el = self.render_tab_entry(tab, slot, shown, theme, cx);
                    // The rows fade a step behind their folder's spring.
                    let el = if shown < 1. { div().opacity(shown).child(el).into_any_element() } else { el };
                    let el = if aims { self.folder_aim(el, list, slot, cx) } else { el };
                    rows.push(Row { key: ("row", id.0), shown, el });
                }
                Entry::Folder(id) => {
                    let Some(folder) = self.session.folder(id) else { continue };
                    // A group baa just made grows in (browser/autogroup.rs sets the spring).
                    let forming = 1. - self.motion.get(("group-in", id.0), Feel::Springy).clamp(0., 1.);
                    let el = self.render_folder(folder, forming, theme, cx);
                    let el = if aims { self.folder_aim(el, list, slot, cx) } else { el };
                    rows.push(Row { key: ("folder", id.0), shown: forming, el });
                }
            }
        }
        if gap.is_some() {
            rows.push(self.drop_gap(("gap", 0), gap_h, theme));
        }
        rows
    }

    /// Rows 5px apart, each bringing the gap above it scaled by how far it and the rows
    /// before it are in, so a folding row moves everything below at its own pace. `lead`: a
    /// gap above the first row too. (Margins only ever grow: gpui's layout keeps a list's
    /// height stale when its rows pull a gap back with a negative margin, and what is below
    /// then lags.)
    pub(super) fn stack(&self, rows: Vec<Row>, lead: bool) -> Vec<AnyElement> {
        let mut before: f32 = if lead { 1. } else { 0. };
        rows.into_iter()
            .map(|Row { key, shown, el }| {
                let gap = ROW_GAP * shown * before;
                before = before.max(shown);
                self.flip(key, div().flex_none().mt(px(gap)).child(el))
            })
            .collect()
    }

    /// `el` drawn where it was last frame and sprung to where layout puts it now; new to the
    /// sidebar, it fades in.
    pub(super) fn flip(&self, key: FlipKey, el: impl IntoElement + Styled) -> AnyElement {
        let shown = self.drag.flips.borrow_mut().appear(key);
        let el = if shown < 1. { el.opacity(shown).into_any_element() } else { el.into_any_element() };
        Flip { key, flips: self.drag.flips.clone(), child: el }.into_any_element()
    }
}

/// A row of a list: its FLIP key, how far it is folded in, and what it draws.
pub(super) struct Row {
    pub(super) key: FlipKey,
    pub(super) shown: f32,
    pub(super) el: AnyElement,
}

const ROW_GAP: f32 = 5.;

/// The name turns editable at once: a short settle, never blinking out.
fn rename_in() -> Animation {
    Animation::new(Duration::from_millis(80)).with_easing(gpui::ease_out_quint())
}
