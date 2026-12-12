//! Sidebar (PLAN.md §3, pen.dev "Arc — Personal Space"): toolbar with room for
//! the traffic lights, URL bar, the Space's pinned and Today tabs with drag
//! reorder, New Tab, and the Space dots.

mod bottom_bar;
mod drag;
mod favorites;
mod folders;
pub(crate) mod hover_card;
mod tab_row;
mod window_controls;

pub(crate) use drag::{DragState, DraggedTab};
pub(crate) use hover_card::HoverCard;
#[cfg(test)]
pub(crate) use drag::landing;
pub(crate) use window_controls::drag_or_zoom;
use drag::drop_line;
use tab_row::favicon;

use crate::theme::r;
use std::time::Duration;

use baa_model::{SpaceId, Zone};
use baa_web::WebHost;
use gpui::{
    div, prelude::*, px, Animation, AnimationExt, AnyElement, Context, DragMoveEvent, Hsla, MouseButton,
    SharedString, Transformation, Window,
};

use crate::{
    browser::{feel, Browser, Ghost, List, MenuKind, SIDEBAR_WIDTH},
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
    pub(crate) fn render_sidebar(&self, theme: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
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
            // One place takes the drop, wherever in the lists the pointer is: the tab lands
            // where the line shows, also from the gap between two rows.
            .on_drag_move(cx.listener(|this, e: &DragMoveEvent<DraggedTab>, _, cx| {
                if !e.bounds.contains(&e.event.position) {
                    this.aim_drop(None, cx);
                }
            }))
            .on_drop(cx.listener(|this, d: &DraggedTab, window, cx| this.drop_tab(d.id, window, cx)))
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
                    .children(
                        self.session
                            .subfolders(space, None)
                            .filter(|f| f.pinned)
                            .map(|f| self.render_folder(f, 1.0, theme, cx))
                            .collect::<Vec<_>>(),
                    )
                    .child(self.render_zone(space, Zone::Pinned, theme, cx)),
            )
            // As in Arc, no divider over an empty Today: the last pinned row's lower half
            // is still the end of Pinned.
            .when(ascii() || self.list_len(today) > 0, |d| d.child(if ascii() {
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
                    this.aim_drop(Some((pinned, this.list_len(pinned))), cx);
                }
            }))))
            .child(
                {
                    let key = ("new-tab", 0);
                    let (h, p) = (self.motion.get(key, Feel::Hover), self.motion.get(key, Feel::Press));
                    feel(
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
                    )
                },
            )
            .child(self.render_zone(space, Zone::Today, theme, cx))
            // Under the last tab: the end of Today.
            .child(div().flex_1().min_h(px(row_h())).on_drag_move(cx.listener(
                move |this, e: &DragMoveEvent<DraggedTab>, _, cx| {
                    if e.bounds.contains(&e.event.position) {
                        this.aim_drop(Some((today, this.list_len(today))), cx);
                    }
                },
            )));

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
            .on_scroll_wheel(cx.listener(|this, e, window, cx| this.on_chrome_scroll(e, window, cx)))
            .child(self.render_favorites(space, theme, cx))
            .child(lists)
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
        let rows: Vec<(f32, AnyElement)> = match zone {
            Zone::Today => self.today_rows(space, theme, cx),
            _ => self
                .session
                .tabs(space, zone)
                .enumerate()
                .filter(|(_, t)| self.split_lead(t))
                .map(|(i, tab)| (self.row_shown(tab.id, 1.0), self.render_tab_entry(tab, i, 1.0, theme, cx)))
                .collect(),
        };
        let list: List = (space, zone, None);
        // An empty zone has no row to carry the line.
        let empty = rows.is_empty();
        let line = (empty && self.drop_slot(cx).is_some_and(|(l, _)| l == list)).then(|| drop_line(theme).top(px(3.)));
        let rows = stack(self.with_ghosts(rows, list, theme), false);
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
            .children(rows)
            .children(line)
    }

    /// `rows` with the rows that just left `list` collapsing at their old places.
    fn with_ghosts(&self, mut rows: Vec<(f32, AnyElement)>, list: List, theme: &Theme) -> Vec<(f32, AnyElement)> {
        let mut ghosts: Vec<&Ghost> = self.ghosts.iter().filter(|g| g.list == list).collect();
        ghosts.sort_by_key(|g| g.index);
        for g in ghosts {
            let t = self.motion.get(("ghost", g.id.0), Feel::Glide).clamp(0.0, 1.0);
            let image = g.favicon.as_ref().and_then(|url| self.favicons.get(url)).cloned();
            let row = div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(10.))
                .h(px(row_h() * t))
                .px(px(10.))
                .overflow_hidden()
                .opacity(t)
                .rounded(r(10.))
                .text_size(px(14.))
                .font_weight(gpui::FontWeight::MEDIUM)
                .child(favicon(image, &g.title, false, 16., theme))
                .child(div().flex_1().min_w_0().truncate().child(g.title.clone()));
            rows.insert(g.index.min(rows.len()), (t, row.into_any_element()));
        }
        rows
    }
}

/// Rows 6px apart, each `(shown, row)` bringing the gap above it scaled by
/// how far it and the rows before it are in, so a growing or folding row moves
/// everything below at its own pace. `lead`: a gap above the first row too.
/// (Margins only ever grow: gpui's layout keeps a list's height stale when its
/// rows pull a gap back with a negative margin, and what is below then lags.)
fn stack(rows: Vec<(f32, AnyElement)>, lead: bool) -> Vec<AnyElement> {
    let mut before: f32 = if lead { 1. } else { 0. };
    rows.into_iter()
        .map(|(shown, row)| {
            let gap = ROW_GAP * shown * before;
            before = before.max(shown);
            div().flex_none().mt(px(gap)).child(row).into_any_element()
        })
        .collect()
}

const ROW_GAP: f32 = 5.;

/// The name turns editable at once: a short settle, never blinking out.
fn rename_in() -> Animation {
    Animation::new(Duration::from_millis(80)).with_easing(gpui::ease_out_quint())
}
