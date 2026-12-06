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
        let on = tab == self.tab && !self.dark_page && !self.searching();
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

    fn nav_sub(&self, grown: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let on = self.dark_page && !self.searching();
        div()
            .id("settings-nav-dark")
            .debug_selector(|| "tab:dark".to_string())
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
            .on_click(cx.listener(|this, _, _, cx| this.open_dark_page(cx)))
            .child(div().truncate().child(rows::label("dark_reader")))
    }

    pub(super) fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let searching = self.motion.get(("settings-searching", 0), Feel::Glide).clamp(0., 1.);
        let grown = self.motion.get(("settings-sub", 0), Feel::Glide).clamp(0., 1.);
        let pill = nav_y(self.motion.get(("settings-pill", 0), Feel::Glide), grown);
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
                if tab == Tab::Appearance {
                    nav = nav.child(self.nav_sub(grown, cx));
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
        } else if self.dark_page {
            (rows::label("dark_reader").into(), "Only applies to sites that offer no dark theme of their own.".into())
        } else {
            (self.tab.title().into(), self.tab.subtitle().into())
        };
        let back = (self.dark_page && !self.searching()).then(|| {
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
                .child(Tab::Appearance.title());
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

/// Where each sidebar entry starts, with Appearance's sub-page grown by `grown`;
/// `None` is that sub-page.
fn nav_slots(grown: f32) -> Vec<(Option<Tab>, f32)> {
    let (mut out, mut y) = (Vec::new(), 0.);
    for (heading, tabs) in Tab::GROUPS {
        y += if heading.is_some() { NAV_HEADING } else { 0. };
        for &tab in tabs {
            out.push((Some(tab), y));
            y += NAV_ROW;
            if tab == Tab::Appearance {
                out.push((None, y));
                y += NAV_ROW * grown;
            }
        }
    }
    out
}

pub(super) fn nav_slot(tab: Tab, sub: bool) -> f32 {
    nav_slots(1.).iter().position(|(t, _)| if sub { t.is_none() } else { *t == Some(tab) }).unwrap_or(0) as f32
}

fn nav_y(slot: f32, grown: f32) -> f32 {
    let ys = nav_slots(grown);
    let i = (slot.max(0.).floor() as usize).min(ys.len() - 1);
    let next = ys.get(i + 1).map_or(ys[i].1, |s| s.1);
    ys[i].1 + (next - ys[i].1) * (slot - i as f32).clamp(0., 1.)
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

