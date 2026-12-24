use super::*;

pub(super) struct Leaving {
    pub(super) n: u64,
    pub(super) at: i64,
    pub(super) title: String,
    pub(super) detail: String,
    pub(super) icon: &'static str,
    pub(super) favicon: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Item {
    Running(u64),
    Saved(u64),
    Archived(TabId),
    Trail(i64),
    /// A page on a trail, by its visit.
    Visit(i64),
    /// Its place in `Trails::older`.
    Older(usize),
    Shelf(i64),
}

pub(super) struct Row {
    pub(super) group: String,
    pub(super) el: AnyElement,
    /// Things in it: two for a pair of tiles, none for one on its way out.
    pub(super) counted: usize,
    pub(super) hl: bool,
    /// The trail its group is.
    pub(super) trail: Option<i64>,
}

impl Row {
    pub(super) fn new(group: String, el: AnyElement, hl: bool) -> Self {
        Self { group, el, counted: 1, hl, trail: None }
    }
}

/// A section's part of the list's frame.
pub(super) struct Frame {
    pub(super) placeholder: &'static str,
    /// Beside the search, and in a row of its own under it.
    pub(super) beside: Option<AnyElement>,
    pub(super) tools: Option<AnyElement>,
    pub(super) before: Vec<AnyElement>,
    pub(super) rows: Vec<Row>,
    pub(super) after: Option<AnyElement>,
    pub(super) empty: Option<AnyElement>,
    pub(super) summary: String,
    pub(super) action: Option<AnyElement>,
}

/// Arc's buckets: "Today", "Yesterday", "3 days ago", "2 weeks ago", ...
pub(crate) fn ago(now: i64, then: i64) -> String {
    let days = (now - then).max(0) / 86_400;
    let plural = |n: i64, unit: &str| format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" });
    match days {
        0 => "Today".into(),
        1 => "Yesterday".into(),
        2..=6 => plural(days, "day"),
        7..=29 => plural(days / 7, "week"),
        30..=364 => plural(days / 30, "month"),
        _ => plural(days / 365, "year"),
    }
}

/// Every word of `query` appears in one of `fields`, ignoring case.
pub(super) fn matches(query: &str, fields: &[&str]) -> bool {
    let hay = fields.join(" ").to_lowercase();
    query.split_whitespace().all(|w| hay.contains(&w.to_lowercase()))
}

pub(crate) fn plural(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

pub(super) const ROW_H: f32 = 52.;

/// A row `h` high, built only while it is in sight. The whole window is laid out again on every
/// frame, and a long list's rows were most of that.
pub(super) fn lazy<H: WebHost>(
    h: f32,
    cx: &mut Context<Browser<H>>,
    build: impl FnOnce(&Browser<H>, &mut Context<Browser<H>>) -> AnyElement + 'static,
) -> AnyElement {
    let this = cx.entity();
    gpui::canvas(
        move |bounds, window, cx| {
            bounds.intersects(&window.content_mask().bounds).then(|| {
                let row = this.update(cx, |this, cx| build(this, cx));
                let mut row = div().size_full().flex().flex_col().child(row).into_any_element();
                row.prepaint_as_root(bounds.origin, bounds.size.into(), window, cx);
                row
            })
        },
        |_, row, window, cx| {
            if let Some(mut row) = row {
                row.paint(window, cx);
            }
        },
    )
    .flex_none()
    .w_full()
    .h(px(h))
    .into_any_element()
}

/// A row's thumbnail, title and detail. The detail ends in a host where it has one, so it is
/// cut on the left.
pub(super) fn row_body<E: ParentElement + Styled>(el: E, thumb: AnyElement, title: gpui::Div, detail: String, theme: &Theme) -> E {
    row_with(el, thumb, title, cut_left(div()).child(detail), theme)
}

pub(super) fn row_with<E: ParentElement + Styled>(el: E, thumb: AnyElement, title: gpui::Div, detail: gpui::Div, theme: &Theme) -> E {
    el.px(px(10.))
        .gap(px(10.))
        .child(div().size(px(30.)).flex_none().flex().items_center().justify_center().child(thumb))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(title.text_size(px(13.)).font_weight(gpui::FontWeight::SEMIBOLD))
                .child(detail.text_size(px(11.5)).text_color(ink_soft(theme))),
        )
}

pub(super) fn group_header(label: &str, glyph: Option<&'static str>, theme: &Theme) -> gpui::Div {
    div()
        .flex_none()
        .mt(px(8.))
        .pt(px(5.))
        .pb(px(5.))
        .px(px(6.))
        .flex()
        .items_center()
        .gap(px(6.))
        .rounded(r(6.))
        .text_size(px(10.5))
        .font_weight(gpui::FontWeight::BOLD)
        .text_color(ink_soft(theme))
        .children(glyph.map(|g| icon(g, 12., theme.accent)))
        .child(div().flex_1().min_w_0().truncate().child(label.to_uppercase()))
}

/// Why the list is as it is, and the way to change that.
pub(super) fn fold_banner(glyph: &'static str, text: String, action: Option<AnyElement>, theme: &Theme) -> AnyElement {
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
        .child(icon(glyph, 15., theme.accent))
        .child(div().flex_1().min_w_0().truncate().text_color(theme.ink_muted).child(text))
        .children(action)
        .into_any_element()
}

impl Library {
    pub(super) fn reset_search(&mut self) {
        self.search = TextField::default();
        self.query.clear();
        self.highlight = None;
    }

    /// After the search's text changed: a new query starts on its first match, so ↩ opens it.
    pub(super) fn set_query(&mut self) {
        self.query = self.search.text.clone();
        self.highlight = (!self.query.trim().is_empty()).then_some(0);
        self.scroll.scroll_to_item(0);
    }
}

impl<H: WebHost> Browser<H> {
    pub(super) fn leave(&mut self, at: i64, title: String, detail: String, icon: &'static str, favicon: Option<String>) {
        let Some(library) = &mut self.library else { return };
        let motion = &self.motion;
        library.leaving.retain(|l| motion.get(("library-leave", l.n), Feel::Glide) > 0.01);
        library.left += 1;
        let n = library.left;
        library.leaving.push(Leaving { n, at, title, detail, icon, favicon });
        self.motion.from(("library-leave", n), Feel::Glide, 1.0, 0.0);
    }

    pub(crate) fn fold_items(&self, cx: &App) -> Vec<Item> {
        match self.library.as_ref().map(|l| l.section) {
            Some(Section::Downloads) => {
                let running = self.running_shown(cx).into_iter().map(|d| Item::Running(d.id));
                running.chain(self.saved_shown().into_iter().map(|d| Item::Saved(saved_key(&d.path)))).collect()
            }
            Some(Section::Archive) => self.archived_shown().into_iter().map(|t| Item::Archived(t.id)).collect(),
            Some(Section::Trails) => self.trail_items().iter().map(|(_, item)| *item).collect(),
            Some(Section::Shelf) => self.shelf_items(),
            Some(Section::Chat) | None => Vec::new(),
        }
    }

    pub(super) fn move_highlight(&mut self, down: bool, cx: &mut Context<Self>) {
        let n = self.fold_items(cx).len();
        let Some(library) = &mut self.library else { return };
        library.highlight = match (n, library.highlight) {
            (0, _) => None,
            (_, None) => Some(if down { 0 } else { n - 1 }),
            (_, Some(i)) => Some(if down { (i + 1).min(n - 1) } else { i.saturating_sub(1) }),
        };
        library.reveal.set(true);
    }

    pub(super) fn clamp_highlight(&mut self, cx: &mut Context<Self>) {
        let n = self.fold_items(cx).len();
        if let Some(library) = &mut self.library {
            library.highlight = library.highlight.and_then(|i| (n > 0).then(|| i.min(n - 1)));
        }
    }

    pub(super) fn set_highlight(&mut self, item: Item, cx: &mut Context<Self>) {
        let i = self.fold_items(cx).iter().position(|it| *it == item);
        if let Some(library) = &mut self.library {
            library.highlight = i;
        }
    }

    pub(super) fn highlighted(&self, cx: &App) -> Option<Item> {
        let i = self.library.as_ref()?.highlight?;
        self.fold_items(cx).get(i).copied()
    }

    pub(super) fn open_highlighted(&mut self, background: bool, window: &mut Window, cx: &mut Context<Self>) {
        let item = self.highlighted(cx).or_else(|| {
            let searching = self.library.as_ref().is_some_and(|l| !l.search.text.trim().is_empty());
            searching.then(|| self.fold_items(cx).first().copied()).flatten()
        });
        if let Some(item) = item {
            self.open_item(item, background, window, cx);
        }
    }

    pub(super) fn open_item(&mut self, item: Item, background: bool, window: &mut Window, cx: &mut Context<Self>) {
        match item {
            Item::Saved(key) => {
                if let Some(path) = self.saved_path(key) {
                    self.open_download(&path, cx);
                }
            }
            Item::Archived(id) => self.restore_archived_tab(id, background, window, cx),
            Item::Running(id) => self.review_download(id, window, cx),
            Item::Trail(id) => self.open_map(id, None, window, cx),
            Item::Visit(id) => self.open_visit(id, background, window, cx),
            Item::Older(i) => {
                if let Some(url) = self.trails.older.get(i).map(|h| h.url.clone()) {
                    self.open_picked(&url, background, window, cx);
                }
            }
            Item::Shelf(id) => self.open_shelf_item(id, background, window, cx),
        }
    }

    /// ⌫ on a finished download or a thing on the Shelf takes it off the list, with an Undo. A
    /// running download is cancelled only by its ×, and a page forgotten only by its menu,
    /// never by a stray key.
    pub(super) fn remove_highlighted(&mut self, cx: &mut Context<Self>) {
        match self.highlighted(cx) {
            Some(Item::Saved(key)) => {
                if let Some(path) = self.saved_path(key) {
                    self.remove_downloads(&[path], cx);
                }
            }
            Some(Item::Shelf(id)) => self.take_off_shelf(id, cx),
            _ => {}
        }
    }

    /// The list takes the keyboard, unless a prompt is on screen: that keeps it.
    pub(super) fn focus_fold_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_dialog().is_some() || !self.agent.asks.is_empty() {
            return;
        }
        if let Some(library) = self.library.as_ref().filter(|l| l.section != Section::Chat) {
            window.focus(&library.list_focus, cx);
        }
    }

    pub(crate) fn focus_fold_search(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(library) = self.library.as_mut().filter(|l| l.section != Section::Chat) else {
            return false;
        };
        library.search = TextField::selected(library.search.text.clone());
        window.focus(&self.library_focus, cx);
        cx.notify();
        true
    }

    pub(crate) fn on_library_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(library) = &mut self.library else { return };
        let ks = &event.keystroke;
        if library.search.text.is_empty() && ks.key == "backspace" && ks.modifiers.secondary() {
            self.remove_highlighted(cx);
            cx.stop_propagation();
            return cx.notify();
        }
        let key = library.search.handle(ks, cx);
        match key {
            Key::Cancel if !library.search.text.is_empty() => library.reset_search(),
            Key::Cancel => self.focus_fold_list(window, cx),
            Key::Up | Key::Down => self.move_highlight(key == Key::Down, cx),
            Key::Submit => self.open_highlighted(ks.modifiers.secondary(), window, cx),
            // The input method's typing arrives here after the text has changed: the query
            // last seen tells a new query from a caret move.
            Key::Edited if library.search.text != library.query => {
                library.set_query();
                self.read_older();
            }
            _ => {}
        }
        key.stop_unless_typed(cx);
        cx.notify();
    }

    pub(super) fn on_fold_list_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &event.keystroke;
        let m = ks.modifiers;
        match ks.key.as_str() {
            "up" | "down" => self.move_highlight(ks.key == "down", cx),
            "enter" => self.open_highlighted(m.secondary(), window, cx),
            "backspace" | "delete" => self.remove_highlighted(cx),
            "escape" => self.close_library(window, cx),
            "v" if m.secondary() && self.library.as_ref().is_some_and(|l| l.section == Section::Shelf) => self.paste_on_shelf(cx),
            _ => {
                let typed = ks.key_char.as_deref().filter(|c| !m.platform && !m.control && !c.trim().is_empty());
                let (Some(text), Some(library)) = (typed, self.library.as_mut()) else { return };
                library.search.replace_text_in_range(None, text);
                library.set_query();
                window.focus(&self.library_focus, cx);
                self.read_older();
            }
        }
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn render_fold_list(&self, library: &Library, theme: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let downloads = library.section == Section::Downloads;
        let filter = downloads.then(|| {
            let key = ("library-filter", 0);
            let filtered = library.filter != Kind::All;
            let label = KINDS.iter().find(|(k, _)| *k == library.filter && filtered).map_or("All files", |(_, l)| *l);
            let el = self
                .pressable(key, Look::Picker("list-filter", filtered), true, theme, cx)
                .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| this.open_menu_for(key, MenuKind::LibraryFilter, e.position(), window, cx)))
                .child(label)
                .child(icon("chevron-down", 12., ink_soft(theme)));
            self.tip(el, "Show only one kind of file", None)
        });
        let focused = self.library_focus.is_focused(window) || library.list_focus.is_focused(window);
        let (rows, shown) = if downloads {
            let saved = self.saved_shown();
            (self.download_rows(library, &self.running_shown(cx), &saved, focused, theme, cx), saved.len())
        } else {
            (self.archive_rows(library, &self.archived_shown(), focused, theme, cx), 0)
        };
        let counted: usize = rows.iter().map(|r| r.counted).sum();
        let banner = (!downloads && self.settings.archive_after_hours > 0).then(|| self.archive_banner(theme, cx));
        let searching = !library.search.text.trim().is_empty() || library.filter != Kind::All;
        let (summary, action) = if downloads {
            let n = self.saved_downloads.len();
            let clear = (n > 0).then(|| {
                self.pressable(("library-clear", 0), Look::Text, true, theme, cx)
                    .child("Clear list")
                    .on_click(cx.listener(|this, _, _, cx| this.clear_downloads(cx)))
                    .into_any_element()
            });
            (if searching { format!("{shown} of {}", plural(n, "file")) } else { plural(n, "file") }, clear)
        } else {
            let n = self.session.archived().len();
            (if searching { format!("{counted} of {}", plural(n, "tab")) } else { plural(n, "tab") }, None)
        };
        let empty = (counted == 0).then(|| {
            let clear = self
                .pressable(("library-show-all", 0), Look::Text, true, theme, cx)
                .child(if downloads && library.filter != Kind::All { "Show All Downloads" } else { "Clear Search" })
                .on_click(cx.listener(Self::clear_fold_search))
                .into_any_element();
            let state = match (downloads, searching) {
                (_, true) => view_state(State::Empty("search"), "Nothing matches", Some(clear), theme),
                (true, false) => view_state(State::Empty("arrow-down-to-line"), "Files you download show up here", None, theme),
                (false, false) => view_state(State::Empty("archive"), "Tabs you close, and Today tabs left idle, fold away here", None, theme),
            };
            state.into_any_element()
        });
        let placeholder = if downloads { "Search downloads" } else { "Search archived tabs" };
        let beside = filter.map(IntoElement::into_any_element);
        let before = banner.into_iter().collect();
        self.fold_frame(library, Frame { placeholder, beside, tools: None, before, rows, after: None, empty, summary, action }, theme, window, cx)
    }

    fn clear_fold_search(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(library) = &mut self.library {
            library.reset_search();
            library.filter = Kind::All;
        }
        self.shelf.only = None;
        self.read_older();
        window.focus(&self.library_focus, cx);
        cx.notify();
    }

    pub(super) fn clear_search_button(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        self.pressable(("library-clear-search", 0), Look::Text, true, theme, cx)
            .child("Clear search")
            .on_click(cx.listener(Self::clear_fold_search))
            .into_any_element()
    }

    pub(super) fn fold_frame(&self, library: &Library, frame: Frame, theme: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let search = fold_search(theme)
            .id("library-search")
            .debug_selector(|| "library-search".into())
            .track_focus(&self.library_focus)
            .on_key_down(cx.listener(Self::on_library_key))
            .capture_any_mouse_down(cx.listener(|this, _, window, cx| window.focus(&this.library_focus, cx)))
            .child(library.search.render(
                self.library_focus.is_focused(window),
                frame.placeholder,
                theme.ink,
                ink_soft(theme),
                Hsla { a: 0.3, ..theme.accent },
            ))
            .children(library.search.clear_button(ink_soft(theme)));
        let Frame { beside, tools, before, rows, after, empty, summary, action, .. } = frame;
        let (children, hl) = self.grouped(rows, library.section, theme, cx);
        if library.reveal.take() {
            if let Some(i) = hl {
                library.scroll.scroll_to_item(i + before.len());
            }
        }
        let empty = empty.map(|el| slide_in(div().child(el), "library-empty", 0.));
        let tools = tools.map(|t| div().flex_none().px(px(13.)).pb(px(10.)).child(t));
        let list = div().id("library-list").debug_selector(|| "library-list".into());
        let list = if library.section == Section::Shelf { self.shelf_target(list, theme, cx) } else { list };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(div().flex_none().px(px(13.)).py(px(10.)).flex().gap(px(8.)).child(search).children(beside))
            .children(tools)
            .child(fold_rule(theme))
            .child(
                list.track_focus(&library.list_focus)
                    .on_key_down(cx.listener(Self::on_fold_list_key))
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| this.focus_fold_list(window, cx)))
                    .track_scroll(&library.scroll)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(9.))
                    .pb(px(6.))
                    .flex()
                    .flex_col()
                    .children(before)
                    .children(children)
                    .children(after)
                    .children(empty),
            )
            .child(Self::fold_footer(summary, action, theme))
            .into_any_element()
    }

    pub(super) fn grouped(&self, rows: Vec<Row>, section: Section, theme: &Theme, cx: &mut Context<Self>) -> (Vec<AnyElement>, Option<usize>) {
        let mut out = Vec::new();
        let mut hl = None;
        let mut rows = rows.into_iter().peekable();
        let mut g = 0;
        while let Some(first) = rows.next() {
            let group = first.group.clone();
            let mut members = vec![first];
            while let Some(row) = rows.next_if(|r| r.group == group && r.trail == members[0].trail) {
                members.push(row);
            }
            let n: usize = members.iter().map(|r| r.counted).sum();
            let key = ("library-group", g);
            g += 1;
            let header = group_header(&group, members[0].trail.map(|_| "route"), theme)
                .id(key)
                .debug_selector(move || format!("library-group-{}", key.1))
                .bg(fade(theme.hover, self.lit(key)))
                .when(n > 0, |d| d.child(div().font_weight(gpui::FontWeight::NORMAL).child(n.to_string())));
            let header = match (section, members[0].trail) {
                (Section::Downloads, _) if group != DOWNLOADING => self.with_menu(header, key, MenuKind::DownloadGroup(group), cx),
                (_, Some(trail)) => self
                    .with_menu(header, key, MenuKind::Trail(trail), cx)
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| this.open_map(trail, None, window, cx))),
                _ => header,
            };
            out.push(header.into_any_element());
            for row in members {
                if row.hl {
                    hl = Some(out.len());
                }
                out.push(row.el);
            }
        }
        (out, hl)
    }

    pub(super) fn library_row(
        &self,
        key: crate::motion::Key,
        thumb: AnyElement,
        (title, detail): (gpui::Div, String),
        sel: f32,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        row_body(self.pressable(key, Look::Row(sel), true, theme, cx).h(px(ROW_H)), thumb, title, detail, theme)
    }

    pub(super) fn favicon_thumb(&self, favicon: Option<&str>, fallback: &'static str, theme: &Theme) -> AnyElement {
        favicon
            .and_then(|f| self.favicons.get(f).cloned())
            .map(|image| img(image).size(px(18.)).rounded(r(4.)).into_any_element())
            .unwrap_or_else(|| icon(fallback, 18., theme.ink_muted).into_any_element())
    }

    pub(super) fn leaving_rows(&self, library: &Library, now: i64, theme: &Theme) -> Vec<(i64, Row)> {
        library
            .leaving
            .iter()
            .filter_map(|l| {
                let t = self.motion.get(("library-leave", l.n), Feel::Glide);
                (t > 0.01).then(|| {
                    let el = row_body(
                        div().flex_none().h(px(ROW_H * t)).opacity(t).overflow_hidden().flex().items_center(),
                        self.favicon_thumb(l.favicon.as_deref(), l.icon, theme),
                        div().truncate().child(l.title.clone()),
                        l.detail.clone(),
                        theme,
                    );
                    (l.at, Row { counted: 0, ..Row::new(ago(now, l.at), el.into_any_element(), false) })
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ages_read_like_arc() {
        let day = 86_400;
        assert_eq!(ago(10 * day, 10 * day), "Today");
        assert_eq!(ago(10 * day, 9 * day), "Yesterday");
        assert_eq!(ago(10 * day, 7 * day), "3 days ago");
        assert_eq!(ago(30 * day, 22 * day), "1 week ago");
        assert_eq!(ago(100 * day, 30 * day), "2 months ago");
    }
}
