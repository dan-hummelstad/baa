//! Folders and groups, one container (PLAN-dia.md §2.6): a closed pinned folder is a row, an
//! open folder or a group is a card. Their headers, contents, renaming and folding.

use std::time::Duration;

use baa_model::{Folder, FolderId, TabId};
use baa_web::WebHost;
use gpui::{
    div, linear_color_stop, linear_gradient, prelude::*, px, relative, Animation, AnimationExt, AnyElement, Context,
    DragMoveEvent, Hsla, MouseButton, SharedString, Transformation,
};

use super::{drag::lift_folder, hover_card::Hovered, rename_in, row_h, DraggedTab, Row};
use crate::{
    browser::{feel, Browser, MenuKind},
    icons::icon,
    motion::Feel,
    theme::{ascii, fade, group_tint, mix, r, GroupTint, Theme},
};

/// A card's header is taller than a row (Dia: 42 to a row's 37).
const CARD_HEADER_EXTRA: f32 = 6.;

/// How a folder draws at this frame.
#[derive(Clone, Copy)]
struct Look {
    /// How open it is, on its spring.
    t: f32,
    /// How much it is a card: a group always, a folder as it opens; a subfolder is a row in its card.
    card: f32,
    /// ASCII Chrome's box, for what would be a card.
    framed: bool,
    tint: Option<GroupTint>,
}

impl<H: WebHost> Browser<H> {
    fn look(&self, folder: &Folder, theme: &Theme) -> Look {
        let (top, open) = (folder.parent.is_none(), !folder.collapsed);
        // Overshoot would grow past the rows, so the spring is clamped.
        let t = self.folder_motion.get(&folder.id).map_or(if open { 1.0 } else { 0.0 }, |s| s.value().clamp(0.0, 1.0));
        let card = match () {
            _ if ascii() || !top => 0.0,
            _ if !folder.pinned => 1.0,
            _ => t,
        };
        let framed = ascii() && top && (!folder.pinned || open);
        Look { t, card, framed, tint: folder.color.and_then(|c| group_tint(theme, c)) }
    }

    /// The active tab's folder and every folder above it.
    fn active_folders(&self) -> Vec<FolderId> {
        let mut chain = Vec::new();
        let mut at = self.active_tab().and_then(|t| self.session.tab(t)).and_then(|t| t.folder);
        while let Some(id) = at.filter(|id| !chain.contains(id)) {
            chain.push(id);
            at = self.session.folder(id).and_then(|f| f.parent);
        }
        chain
    }

    /// A folder or group: its header, then its subfolders and tabs indented unless it is
    /// closed (its active tab still shows, as in Arc). Opening and closing spring the height,
    /// and the rows fade a step behind it. `shown`: how far the folder's parent shows it (1 at
    /// the top level); a subfolder folds with its parent.
    pub(super) fn render_folder(&self, folder: &Folder, shown: f32, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let (id, top, open) = (folder.id, folder.parent.is_none(), !folder.collapsed);
        let look = self.look(folder, theme);
        let Look { t, card, framed, tint } = look;
        let inner = t.min(shown);
        let row_theme = Theme { glass_strong: tint.map_or(theme.glass_strong, |t| t.selected), ..*theme };
        let holds_active = self.active_folders();
        let mut entries: Vec<Row> = self
            .session
            .subfolders(folder.space, Some(id))
            .filter(|f| inner > 0.0 || holds_active.contains(&f.id))
            .map(|f| {
                let gap = if holds_active.contains(&f.id) { 1.0 } else { inner };
                Row { key: ("folder", f.id.0), shown: gap, el: self.render_folder(f, inner, &row_theme, cx) }
            })
            .collect();
        // The active tab stays put while the rest fold around it.
        entries.extend(self.tab_rows((folder.space, folder.zone(), Some(id)), inner, &row_theme, cx));
        let rows = self.stack(entries, true);
        let error = self.live_errors.get(&id).filter(|_| open).map(|e| {
            div()
                .px(px(10.))
                .py(px(4.))
                .text_size(px(11.))
                .text_color(theme.ink_muted)
                .child(SharedString::from(e.clone()))
        });
        let fill = tint.map_or(theme.glass, |t| t.card);
        // When a gap enters or leaves it, its frame glides to the new height with the rows.
        let glide = self.drag.flips.borrow().gliding_height(("folder", id.0));
        let frame = |d: gpui::Div| d.rounded(r(10.)).border_1().border_color(fade(theme.divider, card)).bg(fade(fill, card));
        div()
            .flex()
            .flex_none()
            .flex_col()
            .when(top && !ascii(), |d| {
                let d = d.debug_selector(move || format!("folder-card:{}", id.0));
                match glide {
                    None => frame(d),
                    Some(h) => d
                        .relative()
                        .border_1()
                        .border_color(gpui::transparent_black())
                        .child(frame(div().debug_selector(move || format!("folder-frame:{}", id.0)).absolute().top(px(-1.)).left(px(-1.)).right(px(-1.)).h(px(h)))),
                }
            })
            // Closed, it opens a flyout of its tabs beside the sidebar.
            .child(match folder.collapsed {
                true => self.card_target(Hovered::Folder(id), self.render_folder_header(folder, shown, look, theme, cx), cx).into_any_element(),
                false => self.render_folder_header(folder, shown, look, theme, cx),
            })
            .when(!rows.is_empty() || error.is_some(), |d| {
                d.child(
                    div()
                        .pl(px(if framed { 12. } else { 16. }))
                        .pr(px(4. * card))
                        .pb(px(4. * card))
                        .flex()
                        .flex_col()
                        .debug_selector(move || if top { "folder-rows" } else { "subfolder-rows" }.into())
                        .when(framed, |d| {
                            d.mx(px(4.))
                                .pb(px(4.))
                                .border_l_1()
                                .border_r_1()
                                .border_b_1()
                                .border_color(crate::theme::ascii::frame())
                                .rounded_b(r(3.))
                        })
                        .children(error)
                        .children(rows),
                )
            })
            .into_any_element()
    }

    /// Icon, name, the chevron straight after the name, and for a group a ✕ that comes with
    /// the pointer, the name giving it room. ASCII Chrome draws it as the box's top rule.
    fn render_folder_header(&self, folder: &Folder, shown: f32, look: Look, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let (id, top) = (folder.id, folder.parent.is_none());
        let Look { t, card, framed, tint } = look;
        let key = ("folder", id.0);
        let (h, p) = (self.motion.get(key, Feel::Hover), self.motion.get(key, Feel::Press));
        // A closed coloured group's title takes its colour; ASCII has no fill, so it always does.
        let ink = match tint {
            Some(tint) => mix(theme.ink, tint.title, if ascii() { 1. } else { 1. - t }),
            None => theme.ink,
        };
        let glyph = match &folder.live {
            Some(baa_model::LiveSource::GitHub { .. }) => "git-pull-request",
            Some(baa_model::LiveSource::Feed { .. }) => "rss",
            Some(baa_model::LiveSource::DevServers) => "terminal",
            None if !folder.pinned => "layers",
            None if t > 0.5 => "folder-open",
            None => "folder",
        };
        let mark = match &folder.icon {
            Some(emoji) => div()
                .w(px(16.))
                .flex()
                .flex_none()
                .justify_center()
                .text_size(px(15.))
                .child(SharedString::from(emoji.clone()))
                .into_any_element(),
            None => icon(glyph, 16., ink)
                .with_transformation(Transformation::scale(gpui::size(1. - 0.15 * p, 1. - 0.15 * p)))
                .into_any_element(),
        };
        let renaming = self.renaming.as_ref().filter(|_| self.renaming_folder == Some(id));
        let name = match renaming {
            Some(field) => div()
                .flex_1()
                .min_w_0()
                .px(px(4.))
                .rounded(r(4.))
                .bg(theme.glass_strong)
                .track_focus(&self.input_focus)
                .on_key_down(cx.listener(Self::on_input_key))
                .on_mouse_down_out(cx.listener(|this, _, window, cx| this.commit_rename(window, cx)))
                .child(field.render(true, "Folder name", theme.ink, theme.ink_muted, Hsla { a: 0.3, ..theme.accent }))
                .with_animation("rename-in", rename_in(), |d, t| d.opacity(0.6 + 0.4 * t))
                .into_any_element(),
            None if self.naming.contains(&id) => shimmer(id, theme, cx.reduce_motion()),
            None => {
                let text = div().min_w_0().truncate().text_color(ink).child(SharedString::from(folder.name.clone()));
                // A name baa gives writes itself in; keyed by the name, so a new one fades in again.
                match folder.auto {
                    true => text
                        .with_animation(
                            SharedString::from(format!("group-name-{}-{}", id.0, folder.name)),
                            Animation::new(Duration::from_millis(220)).with_easing(gpui::ease_out_quint()),
                            |d, t| d.opacity(t),
                        )
                        .into_any_element(),
                    false => text.into_any_element(),
                }
            }
        };
        let chevron = match ascii() {
            true => div().flex_none().text_color(theme.ink_muted).child(if t > 0.5 { "▾" } else { "▸" }).into_any_element(),
            false => icon("chevron-right", 12., theme.ink_muted)
                .with_transformation(Transformation::rotate(gpui::radians(t * std::f32::consts::FRAC_PI_2)))
                .into_any_element(),
        };
        let rule = |text: &'static str| div().flex_none().text_color(crate::theme::ascii::frame()).child(text);
        // A closed dev servers folder still shows its servers' console errors.
        let badge = (t < 0.5 && matches!(folder.live, Some(baa_model::LiveSource::DevServers))).then(|| {
            let tabs: Vec<TabId> = self.session.folder_tabs(id).map(|t| t.id).collect();
            self.console_badge(("folder-console-badge", id.0), &tabs, cx)
        });
        // Only a group closes from its header: a pinned folder is kept, and goes from its menu.
        let close = (top && !folder.pinned && !framed).then(|| self.render_group_close(id, h, theme, cx));
        let glass = theme.glass;
        // A top-level folder or group is dragged by its header; a click still folds it.
        let drag = (top && renaming.is_none())
            .then(|| self.dragged_folder_value(id, SharedString::from(folder.name.clone()), glyph, theme));
        feel(
            div()
                .id(("folder", id.0))
                .when_some(drag, |d, drag| d.on_drag(drag, lift_folder))
                .debug_selector(move || if top { "folder-row" } else { "subfolder-row" }.into())
                .flex()
                .flex_none()
                .items_center()
                .gap(px(if ascii() { 6. } else { 10. }))
                .h(px((row_h() + CARD_HEADER_EXTRA * card) * shown))
                .opacity(shown)
                .overflow_hidden()
                .px(px(10.))
                .rounded(r(10.))
                .mx(px(2.5 * p))
                .text_size(px(14.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(ink)
                .bg(fade(theme.hover, h))
                .on_click(cx.listener(move |this, _, window, cx| {
                    // The first click of a double-click already toggled it.
                    let open = this.session.folder(id).is_some_and(|f| f.collapsed);
                    this.set_folder_open(id, open);
                    if crate::motion::double_click(("folder", id.0)) {
                        this.start_folder_rename(id, window, cx);
                    }
                    this.sync(window, cx);
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, e: &gpui::MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.open_menu(MenuKind::Folder(id), e.position, window, cx);
                    }),
                )
                // Over the folder itself the tab goes into it (its end): no line elsewhere.
                .on_drag_move(cx.listener(|this, e: &DragMoveEvent<DraggedTab>, _, cx| {
                    if e.bounds.contains(&e.event.position) {
                        this.aim_drop(None, cx);
                    }
                }))
                .drag_over::<DraggedTab>(move |s, _, _, _| s.bg(glass))
                .on_drop(cx.listener(move |this, d: &DraggedTab, window, cx| {
                    this.session.move_to_folder(d.id, id, usize::MAX);
                    this.set_folder_open(id, true);
                    this.sync(window, cx);
                }))
                .when(framed, |d| d.px(px(4.)).child(rule("╭─")))
                .child(mark)
                .child(name)
                .child(chevron)
                .child(match framed {
                    true => div().flex_1().min_w_0().overflow_hidden().text_color(crate::theme::ascii::frame()).child("─".repeat(160)),
                    false => div().flex_1(),
                })
                .children(badge.flatten())
                .children(close)
                .when(framed, |d| d.child(rule("╮"))),
            key,
            cx,
        )
        .into_any_element()
    }

    /// A group's ✕: it grows in with the pointer over the header, so the name truncates to
    /// make room instead of being covered.
    fn render_group_close(&self, id: FolderId, h: f32, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let key = ("folder-x", id.0);
        let (ch, cp) = (self.motion.get(key, Feel::Hover), self.motion.get(key, Feel::Press));
        let button = div()
            .id(("folder-x", id.0))
            .size(px(20.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(r(5.))
            .opacity(h)
            .bg(fade(theme.glass_strong, ch))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.close_group(id, window, cx);
            }))
            .child(icon("x", 14., mix(theme.ink_muted, theme.ink, ch)).with_transformation(
                Transformation::scale(gpui::size(1. - 0.2 * cp, 1. - 0.2 * cp))
                    .with_rotation(gpui::radians(ch * std::f32::consts::FRAC_PI_2)),
            ));
        let button = feel(self.tip(button, "Close Group", None), key, cx);
        div()
            .debug_selector(move || format!("folder-x:{}", id.0))
            .flex_none()
            .w(px(20. * h))
            .overflow_hidden()
            .child(button)
            .into_any_element()
    }
}

/// Where a group's name will be while baa thinks of one: a soft bar with a sheen crossing it.
/// Reduce Motion: the bar, still.
fn shimmer(id: FolderId, theme: &Theme, still: bool) -> AnyElement {
    let base = fade(theme.ink, 0.10);
    let sheen = Hsla { a: if theme.ink.l > 0.5 { 0.14 } else { 0.55 }, ..gpui::white() };
    let half = |from: Hsla, to: Hsla| div().flex_1().h_full().bg(linear_gradient(90., linear_color_stop(from, 0.), linear_color_stop(to, 1.)));
    let clear = Hsla { a: 0., ..sheen };
    div()
        .debug_selector(move || format!("group-naming:{}", id.0))
        .relative()
        .w(px(96.))
        .h(px(10.))
        .rounded_full()
        .overflow_hidden()
        .bg(base)
        .when(!still, |d| {
            d.child(
                div()
                    .absolute()
                    .top_0()
                    .h_full()
                    .w(relative(0.5))
                    .flex()
                    .child(half(clear, sheen))
                    .child(half(sheen, clear))
                    .with_animation(
                        ("group-naming", id.0),
                        Animation::new(Duration::from_millis(1400)).repeat().with_easing(gpui::ease_in_out),
                        |d, t| d.left(relative(-0.5 + 1.5 * t)),
                    ),
            )
        })
        .into_any_element()
}
