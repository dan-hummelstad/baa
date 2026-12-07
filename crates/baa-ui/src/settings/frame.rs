//! The window around the settings: the sidebar with its search field and sliding pill, the
//! page's header, the search results, and the cards the rows are drawn in.

use super::*;

impl<H: WebHost> SettingsView<H> {
    /// Tabs named like the search, or holding a setting it found.
    fn page_results(&self, hits: &[&'static Row]) -> Vec<Tab> {
        let query = self.text(Field::Search).trim();
        if query.is_empty() {
            return Vec::new();
        }
        Tab::ALL.into_iter().filter(|t| hits.iter().any(|r| r.tab == *t) || crate::fuzzy::score(query, t.title()).is_some()).collect()
    }

    pub(super) fn render_results(&self, cx: &mut Context<Self>) -> Vec<Item> {
        let query = self.text(Field::Search).trim().to_string();
        let hits = self.results();
        let pages = self.page_results(&hits);
        if hits.is_empty() && pages.is_empty() {
            return vec![self.note(if query.is_empty() { "Type to find a setting." } else { "No settings match." })];
        }
        let mut out = Vec::new();
        if !hits.is_empty() {
            out.push(self.section("Settings"));
        }
        for (i, row) in hits.into_iter().enumerate() {
            let (tab, id) = (row.tab, row.id);
            let key = ("result", i as u64);
            let lit = if i == self.selected { 1. } else { self.motion.get(key, Feel::Hover) };
            let el = div()
                .id(("result", i))
                .debug_selector(|| format!("result:{id}"))
                .my(px(4.))
                .mx(px(-8.))
                .px(px(8.))
                .py(px(6.))
                .flex()
                .flex_col()
                .gap(px(1.))
                .rounded(r(8.))
                .bg(fade(surface::key().into(), lit))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| this.go_to(Some(tab), Some(id), cx)))
                .child(div().text_size(px(13.5)).child(highlighted(row.label, &query, self.theme.accent)))
                .child(div().text_size(px(11.5)).text_color(surface::muted()).child(rows::place(row)));
            out.push((None, self.feel(el, key, cx).into_any_element()));
        }
        if !pages.is_empty() {
            out.push(self.section("Pages"));
        }
        for tab in pages {
            let key = ("page-result", tab.index() as u64);
            let h = self.motion.get(key, Feel::Hover);
            let el = div()
                .id(key)
                .debug_selector(move || format!("page:{}", tab.label()))
                .my(px(4.))
                .mx(px(-8.))
                .p(px(8.))
                .flex()
                .items_center()
                .gap(px(12.))
                .rounded(r(8.))
                .bg(fade(surface::key().into(), h))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| this.select_tab(tab, cx)))
                .child(icon_tile(tab.icon()))
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap(px(1.))
                        .child(div().text_size(px(13.5)).child(tab.title()))
                        .child(div().text_size(px(11.5)).text_color(surface::muted()).child(tab.subtitle())),
                )
                .child(icon("chevron-right", 14., surface::icon().into()));
            out.push((None, self.feel(el, key, cx).into_any_element()));
        }
        out
    }

    fn search_box(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let empty = TextField::default();
        let field = self.fields.get(&Field::Search).unwrap_or(&empty);
        let accent = self.theme.accent;
        let found = (!field.text.trim().is_empty()).then(|| {
            let hits = self.results();
            hits.len() + self.page_results(&hits).len()
        });
        let chip = |text: SharedString, on: bool| {
            div()
                .flex_none()
                .h(px(18.))
                .px(px(5.))
                .flex()
                .items_center()
                .rounded(r(5.))
                .text_size(px(10.5))
                .bg(if on { fade(accent, 0.2) } else { surface::raised().into() })
                .text_color(if on { accent } else { surface::muted().into() })
                .child(text)
        };
        div()
            .id("settings-search")
            .debug_selector(|| "search".to_string())
            .mx(px(10.))
            .mb(px(10.))
            .h(px(30.))
            .px(px(9.))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(7.))
            .rounded(r(8.))
            .border_1()
            .border_color(if self.searching() { accent } else { surface::border().into() })
            .bg(surface::key())
            .text_size(px(13.))
            .cursor_text()
            .capture_any_mouse_down(cx.listener(|this, _, _, cx| this.open_search(cx)))
            .child(icon("search", 14., surface::icon().into()))
            .child(
                div()
                    .debug_selector(|| "search-field".to_string())
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .child(field.render(self.active == Field::Search, "Search settings", surface::ink().into(), surface::muted().into(), Hsla { a: 0.25, ..accent })),
            )
            .child(match found {
                Some(n) => chip(n.to_string().into(), true),
                None => chip("⌘F".into(), false),
            })
    }

    fn nav_item(&self, tab: Tab, cx: &mut Context<Self>) -> impl IntoElement {
        let on = tab == self.tab && self.page.is_none() && !self.searching();
        let key = ("settings-nav", tab.index() as u64);
        let h = self.motion.get(key, Feel::Hover);
        let ink = mix(fade(surface::ink().into(), 0.78), surface::ink().into(), if on { 1. } else { h });
        let el = div()
            .id(key)
            .debug_selector(move || format!("tab:{}", tab.label()))
            .h(px(NAV_ROW))
            .px(px(10.))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(10.))
            .rounded(r(7.))
            .bg(fade(surface::key().into(), if on { 0. } else { 0.5 * h }))
            .text_color(ink)
            .on_click(cx.listener(move |this, _, _, cx| this.select_tab(tab, cx)))
            .child(icon(tab.icon(), 15., if on { self.theme.accent } else { mix(surface::icon().into(), ink, h) }))
            .child(div().text_size(px(13.)).child(tab.label()));
        self.feel(el, key, cx)
    }

    fn nav_sub(&self, page: Page, grown: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let on = self.page.is_some() && !self.searching();
        div()
            .id("settings-nav-sub")
            .debug_selector(|| "tab:sub".to_string())
            .h(px(NAV_ROW * grown))
            .opacity(grown)
            .overflow_hidden()
            .flex_none()
            .pl(px(35.))
            .pr(px(10.))
            .flex()
            .items_center()
            .text_size(px(12.5))
            .text_color(if on { surface::ink() } else { surface::muted() })
            .on_click(cx.listener(move |this, _, _, cx| this.open_page(page, cx)))
            .child(div().truncate().child(self.page_title(page, cx)))
    }

    pub(super) fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let searching = self.motion.get(("settings-searching", 0), Feel::Glide).clamp(0., 1.);
        let grown = self.motion.get(("settings-sub", 0), Feel::Glide).clamp(0., 1.);
        let pill = self.motion.get(("settings-pill", 0), Feel::Glide);
        let mut nav = div().relative().px(px(10.)).flex().flex_col().child(
            div().absolute().left(px(10.)).right(px(10.)).top(px(pill)).h(px(NAV_ROW)).rounded(r(7.)).bg(surface::key()).opacity(1. - searching),
        );
        for (heading, tabs) in Tab::GROUPS {
            if let Some(heading) = heading {
                nav = nav.child(
                    div()
                        .h(px(NAV_HEADING))
                        .flex_none()
                        .px(px(10.))
                        .pt(px(13.))
                        .text_size(px(10.5))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(surface::muted())
                        .child(heading.to_uppercase()),
                );
            }
            for &tab in tabs {
                nav = nav.child(self.nav_item(tab, cx));
                if let Some(page) = self.sub.filter(|p| p.tab() == tab) {
                    nav = nav.child(self.nav_sub(page, grown, cx));
                }
            }
        }
        div()
            .w(px(SIDEBAR_W))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .bg(panel())
            .border_r_1()
            .border_color(surface::line())
            .child(div().h(px(44.)).flex_none().on_mouse_down(gpui::MouseButton::Left, |_, window, _| window.start_window_move()))
            .child(self.search_box(cx))
            .child(nav)
            .child(div().flex_1())
            .child(div().px(px(20.)).pb(px(14.)).text_size(px(11.)).text_color(surface::muted()).child(concat!("baa ", env!("CARGO_PKG_VERSION"))))
    }

    pub(super) fn header(&self, cx: &mut Context<Self>) -> AnyElement {
        let query = self.text(Field::Search).trim();
        let (title, subtitle): (SharedString, SharedString) = if self.searching() && !query.is_empty() {
            let hits = self.results();
            let pages = self.page_results(&hits).len();
            let plural = |n: usize, one: &str| format!("{n} {one}{}", if n == 1 { "" } else { "s" });
            (format!("Results for “{query}”").into(), format!("{} and {}", plural(hits.len(), "setting"), plural(pages, "page")).into())
        } else if self.searching() {
            ("Search".into(), "Every setting, by name or by what it does.".into())
        } else if let Some(page) = self.page {
            (self.page_title(page, cx), self.page_subtitle(page, cx))
        } else {
            (self.tab.title().into(), self.tab.subtitle().into())
        };
        let back = self.page.filter(|_| !self.searching()).map(|page| {
            let key = ("settings-back", 0);
            let h = self.motion.get(key, Feel::Hover);
            let el = div()
                .id("settings-back")
                .debug_selector(|| "settings-back".to_string())
                .mb(px(10.))
                .h(px(26.))
                .pl(px(6.))
                .pr(px(10.))
                .flex()
                .items_center()
                .gap(px(4.))
                .rounded(r(7.))
                .bg(mix(surface::key().into(), surface::line().into(), h))
                .text_size(px(12.5))
                .cursor_pointer()
                .on_click(cx.listener(|this, _, _, cx| this.back(cx)))
                .child(icon("chevron-left", 14., surface::icon().into()))
                .child(page.tab().title());
            div().flex().child(self.feel(el, key, cx))
        });
        div()
            .flex_none()
            .pb(px(18.))
            .flex()
            .flex_col()
            .children(back)
            .child(div().text_size(px(24.)).font_weight(gpui::FontWeight::SEMIBOLD).child(title))
            .child(div().pt(px(4.)).text_size(px(12.5)).text_color(surface::muted()).child(subtitle))
            .into_any_element()
    }

    pub(super) fn nav_y(&self, grown: f32) -> f32 {
        let at = |(t, _): &&(Option<Tab>, f32)| if self.page.is_some() { t.is_none() } else { *t == Some(self.tab) };
        nav_slots(self.sub.map(Page::tab), grown).iter().find(at).map_or(0., |s| s.1)
    }

    /// The pill and the sub-page row where they belong, without moving there.
    pub(super) fn seat_nav(&mut self) {
        let open = self.page.is_some() as u8 as f32;
        let y = self.nav_y(open);
        self.motion.from(("settings-pill", 0), Feel::Glide, y, y);
        self.motion.from(("settings-sub", 0), Feel::Glide, open, open);
    }

    pub(super) fn page_title(&self, page: Page, cx: &App) -> SharedString {
        match page {
            Page::Dark => rows::label("dark_reader").into(),
            Page::Site(kind) => rows::label(rows::site_row(kind)).into(),
            Page::Space(id) => self.browser.read(cx).session.space(id).map(|s| format!("{} {}", s.icon, s.name)).unwrap_or_default().into(),
            Page::Account(id) => self.mail_account_by_id(id, cx).map(|a| a.name).unwrap_or_default().into(),
            Page::AddAccount if self.mail_setup.again.is_some() => "Sign In Again".into(),
            Page::AddAccount => "Add Account".into(),
        }
    }

    fn page_subtitle(&self, page: Page, cx: &App) -> SharedString {
        match page {
            Page::Dark => "Only applies to sites that offer no dark theme of their own.".into(),
            Page::Site(_) => "The default for every site, and the sites that differ from it.".into(),
            Page::Space(id) if self.browser.read(cx).session.space(id).is_some_and(|s| s.ephemeral) => "Incognito: it keeps nothing once its windows close.".into(),
            Page::Space(_) => "Its own cookies, logins and extensions.".into(),
            Page::Account(id) => self.mail_account_by_id(id, cx).map(|a| a.address).unwrap_or_default().into(),
            Page::AddAccount => match &self.mail_setup.again {
                Some((account, _)) => format!("{} refused its sign-in. Sign in to keep its mail coming.", account.address).into(),
                None => "baa talks only to your provider's mail servers.".into(),
            },
        }
    }

    /// A Space or account page whose subject was deleted meanwhile goes.
    pub(super) fn page_exists(&self, cx: &App) -> bool {
        match self.page {
            Some(Page::Space(id)) => self.browser.read(cx).session.space(id).is_some(),
            Some(Page::Account(id)) => self.mail_account_by_id(id, cx).is_some(),
            _ => true,
        }
    }

    pub(super) fn search_hints(&self) -> impl IntoElement {
        let hint = |keys: &[&'static str], what: &'static str| {
            div().flex().items_center().gap(px(6.)).child(tabs::key_chips(keys.iter().map(|k| SharedString::from(*k)).collect())).child(what)
        };
        div()
            .flex_none()
            .mx(px(36.))
            .mb(px(16.))
            .h(px(36.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(18.))
            .rounded(r(10.))
            .border_1()
            .border_color(surface::border())
            .bg(panel())
            .text_size(px(11.5))
            .text_color(surface::muted())
            .child(hint(&["↩"], "Open"))
            .child(hint(&["↑", "↓"], "Move"))
            .child(hint(&["esc"], "Clear"))
    }
}

pub(super) fn panel() -> Hsla {
    mix(gpui::Rgba { a: 1., ..surface::bg() }.into(), surface::key().into(), 0.45)
}

pub(super) fn icon_tile(name: &'static str) -> impl IntoElement {
    div().size(px(30.)).flex_none().flex().items_center().justify_center().rounded(r(8.)).bg(surface::key()).child(icon(name, 15., surface::icon().into()))
}

/// `label` with the part that matches `query` in the accent, when it matches as typed.
fn highlighted(label: &'static str, query: &str, accent: Hsla) -> gpui::StyledText {
    let lower = label.to_lowercase();
    let at = (lower.len() == label.len() && !query.is_empty()).then(|| lower.find(&query.to_lowercase())).flatten();
    let style = gpui::HighlightStyle { color: Some(accent), font_weight: Some(gpui::FontWeight::SEMIBOLD), ..Default::default() };
    gpui::StyledText::new(label).with_highlights(at.map(|i| (i..i + query.len(), style)))
}

/// Where each sidebar entry starts, with the sub-page under `sub` grown by `grown`;
/// `None` is that sub-page.
fn nav_slots(sub: Option<Tab>, grown: f32) -> Vec<(Option<Tab>, f32)> {
    let (mut out, mut y) = (Vec::new(), 0.);
    for (heading, tabs) in Tab::GROUPS {
        y += if heading.is_some() { NAV_HEADING } else { 0. };
        for &tab in tabs {
            out.push((Some(tab), y));
            y += NAV_ROW;
            if Some(tab) == sub {
                out.push((None, y));
                y += NAV_ROW * grown;
            }
        }
    }
    out
}

pub(super) fn into_cards(items: Vec<Item>) -> Vec<AnyElement> {
    let in_card: Vec<bool> = items.iter().map(|(id, _)| *id != HEADING && *id != BARE).collect();
    let n = items.len();
    items
        .into_iter()
        .enumerate()
        .map(|(i, (_, el))| {
            if !in_card[i] {
                return el;
            }
            let first = i == 0 || !in_card[i - 1];
            let last = i + 1 == n || !in_card[i + 1];
            div()
                .flex_none()
                .px(px(16.))
                .bg(panel())
                .border_color(surface::border())
                .border_l_1()
                .border_r_1()
                .when(first, |d| d.border_t_1().rounded_t(r(12.)))
                .when(last, |d| d.border_b_1().rounded_b(r(12.)).mb(px(8.)))
                .child(div().when(!first, |d| d.border_t_1().border_color(surface::line())).child(el))
                .into_any_element()
        })
        .collect()
}

