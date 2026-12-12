//! Folder rows, their contents, and renaming and folding them.

use baa_model::{Folder, FolderId, TabId, Zone};
use baa_web::WebHost;
use gpui::{
    div, prelude::*, px, AnimationExt, AnyElement, Context, DragMoveEvent, Hsla, MouseButton, SharedString,
    Transformation,
};

use super::{rename_in, row_h, stack, DraggedTab};
use crate::{
    browser::{feel, Browser, MenuKind},
    icons::icon,
    motion::Feel,
    theme::{fade, r, Theme},
};

impl<H: WebHost> Browser<H> {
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

    /// A folder row, then its subfolders and tabs indented unless it is collapsed (its
    /// active tab still shows, as in Arc). Opening and closing springs the height.
    /// `shown`: how far the folder's parent shows it (1 at the top level). A subfolder
    /// folds with its parent: its row and tabs go as the parent's spring closes.
    pub(super) fn render_folder(&self, folder: &Folder, shown: f32, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let (id, top) = (folder.id, folder.parent.is_none());
        let open = !folder.collapsed;
        // Overshoot would grow past the rows, so the spring is clamped.
        let t = self
            .folder_motion
            .get(&id)
            .map_or(if open { 1.0 } else { 0.0 }, |s| s.value().clamp(0.0, 1.0));
        // How far its contents show: its own spring, within what its parent shows.
        let inner = t.min(shown);
        let active = self.active_tab();
        // The folders holding the active tab: they stay to show it, however closed.
        let holds_active = self.active_folders();
        let rows: Vec<(f32, AnyElement)> = self
            .session
            .folder_tabs(id)
            .enumerate()
            .filter(|(_, t)| (inner > 0.0 || active == Some(t.id)) && self.split_lead(t))
            // The active tab stays put while the rest fold around it.
            .map(|(i, tab)| {
                let shown = if active == Some(tab.id) { 1.0 } else { inner };
                (self.row_shown(tab.id, shown), self.render_tab_entry(tab, i, shown, theme, cx))
            })
            .collect();
        let mut entries: Vec<(f32, AnyElement)> = self
            .session
            .subfolders(folder.space, Some(id))
            .filter(|f| inner > 0.0 || holds_active.contains(&f.id))
            .map(|f| {
                let gap = if holds_active.contains(&f.id) { 1.0 } else { inner };
                (gap, self.render_folder(f, inner, theme, cx))
            })
            .collect();
        entries.extend(self.with_ghosts(rows, (folder.space, Zone::Pinned, Some(id)), theme));
        let rows = stack(entries, true);
        let error = self.live_errors.get(&id).filter(|_| open).map(|e| {
            div()
                .px(px(10.))
                .py(px(4.))
                .text_size(px(11.))
                .text_color(theme.ink_muted)
                .child(SharedString::from(e.clone()))
        });
        let glyph = match &folder.live {
            Some(baa_model::LiveSource::GitHub { .. }) => "git-pull-request",
            Some(baa_model::LiveSource::Feed { .. }) => "rss",
            Some(baa_model::LiveSource::DevServers) => "terminal",
            None if open => "folder-open",
            None => "folder",
        };
        let name =match self.renaming.as_ref().filter(|_| self.renaming_folder == Some(id)) {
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
            None => div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(SharedString::from(folder.name.clone()))
                .into_any_element(),
        };
        // A closed dev servers folder still shows its servers' console errors.
        let badge = (!open && matches!(folder.live, Some(baa_model::LiveSource::DevServers))).then(|| {
            let tabs: Vec<TabId> = self.session.folder_tabs(id).map(|t| t.id).collect();
            self.console_badge(("folder-console-badge", id.0), &tabs, cx)
        });
        let glass = theme.glass;
        let key = ("folder", id.0);
        let (h, p) = (self.motion.get(key, Feel::Hover), self.motion.get(key, Feel::Press));
        div()
            .flex()
            .flex_none()
            .flex_col()
            .child(feel(
                div()
                    .id(("folder", id.0))
                    .debug_selector(move || if top { "folder-row" } else { "subfolder-row" }.into())
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(10.))
                    .h(px(row_h() * shown))
                    .opacity(shown)
                    .overflow_hidden()
                    .px(px(10.))
                    .rounded(r(10.))
                    .mx(px(2.5 * p))
                    .text_size(px(14.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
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
                    .child(icon(glyph, 16., theme.ink).with_transformation(
                        Transformation::scale(gpui::size(1. - 0.15 * p, 1. - 0.15 * p)),
                    ))
                    .child(name)
                    .children(badge.flatten()),
                key,
                cx,
            ))
            .when(!rows.is_empty() || error.is_some(), |d| {
                d.child(
                    div()
                        .pl(px(16.))
                        .flex()
                        .flex_col()
                        .debug_selector(move || if top { "folder-rows" } else { "subfolder-rows" }.into())
                        .children(error)
                        .children(rows),
                )
            })
            .into_any_element()
    }
}
