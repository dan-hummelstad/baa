//! Archived Tabs: the tabs that folded away, and restoring them.

use super::*;

impl<H: WebHost> Browser<H> {
    /// Back to the top of Today. In front, the Fold closes and the tab shows; in the
    /// background (⌘-click, middle-click, the menu) the Fold stays and the page in front does.
    pub(crate) fn restore_archived_tab(&mut self, id: TabId, background: bool, window: &mut Window, cx: &mut Context<Self>) {
        let shown = self.active_tab();
        let ghost = self.session.archived().iter().find(|t| t.id == id).map(|t| {
            (t.archived_at.unwrap_or(t.last_active) as i64, tab_title(t).to_string(), host_of(&t.url), t.favicon.clone())
        });
        let Some(tab) = self.session.restore_archived(id, now()) else { return };
        if !background {
            self.collapse_library();
            return self.activate_tab(tab, window, cx);
        }
        if let Some(prev) = shown {
            self.session.activate_tab(prev, now());
        }
        if let Some((at, title, host, favicon)) = ghost {
            self.leave(at, title, host, "globe", favicon);
        }
        self.clamp_highlight(cx);
        self.sync(window, cx);
    }

    pub(super) fn archived_shown(&self) -> Vec<&baa_model::Tab> {
        let Some(library) = &self.library else { return Vec::new() };
        let query = library.search.text.trim();
        self.session.archived().iter().filter(|t| matches(query, &[tab_title(t), &t.url])).collect()
    }

    /// Tabs land here without being asked, so the list says why.
    pub(super) fn archive_banner(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let after = match self.settings.archive_after_hours {
            24 => "a day".to_string(),
            168 => "a week".to_string(),
            h => format!("{h}h"),
        };
        div()
            .flex_none()
            .mt(px(8.))
            .h(px(33.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(r(9.))
            .bg(fade(theme.accent, 0.12))
            .text_size(px(12.))
            .child(icon("hourglass", 15., theme.accent))
            .child(div().flex_1().min_w_0().truncate().text_color(theme.ink_muted).child(format!("Tabs fold away after {after} idle")))
            .child(
                self.pressable(("library-archive-change", 0), Look::Text, true, theme, cx)
                    .child("Change")
                    .on_click(cx.listener(|this, _, _, cx| this.open_settings_at(Some(crate::settings::Tab::General), Some("archive"), cx))),
            )
            .into_any_element()
    }

    pub(super) fn archive_rows(&self, library: &Library, tabs: &[&baa_model::Tab], focused: bool, theme: &Theme, cx: &mut Context<Self>) -> Vec<Row> {
        let now = now() as i64;
        let mut rows: Vec<(i64, Row)> = Vec::new();
        for (n, t) in tabs.iter().enumerate() {
            let id = t.id;
            let at = t.archived_at.unwrap_or(t.last_active) as i64;
            let (title, url, favicon) = (tab_title(t).to_string(), t.url.clone(), t.favicon.clone());
            // The mock's site tile: the favicon on a raised square.
            let thumb = div()
                .size(px(30.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(r(8.))
                .bg(theme.glass_strong)
                .child(self.favicon_thumb(favicon.as_deref(), "globe", theme))
                .into_any_element();
            let hl = focused && library.highlight == Some(n);
            let key = ("library-archived", id.0);
            let sel = self.follow(("library-hl-archived", id.0), hl, cx);
            let shown = self.lit(key).max(sel);
            let row = self
                .library_row(key, thumb, (div().truncate().child(title), host_of(&url)), sel, theme, cx)
                .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| this.restore_archived_tab(id, e.modifiers().platform, window, cx)))
                .on_mouse_up(MouseButton::Middle, cx.listener(move |this, _, window, cx| this.restore_archived_tab(id, true, window, cx)))
                .child(self.more_button(("library-tab-more", id.0), key, MenuKind::ArchivedTab(id), theme, cx).opacity(shown));
            let row = self.with_menu(row, key, MenuKind::ArchivedTab(id), cx);
            rows.push((at, Row { group: ago(now, at), el: row.into_any_element(), counted: true, hl }));
        }
        rows.extend(self.leaving_rows(library, now, theme));
        rows.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
        rows.into_iter().map(|(_, r)| r).collect()
    }

    pub(crate) fn archived_tab_menu(&self, id: TabId) -> Vec<MenuEntry<H>> {
        let Some(url) = self.session.archived().iter().find(|t| t.id == id).map(|t| t.url.clone()) else { return Vec::new() };
        vec![
            MenuEntry::item("Restore", move |this, window, cx| this.restore_archived_tab(id, false, window, cx)),
            MenuEntry::item("Restore in Background", move |this, window, cx| this.restore_archived_tab(id, true, window, cx)),
            MenuEntry::Separator,
            MenuEntry::copy("Copy Link", url),
        ]
    }
}
