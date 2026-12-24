//! Trails in the Fold: the one you are on, live, then every other as a small picture of its map.
//! Pages from before trails were kept follow them, from the plain history.

use super::*;
use crate::browser::clean_title;
use baa_model::{HistoryItem, How, Map, Mark, SpaceId, Trail, Visit, TRAIL_DAYS};
use gpui::{point, Bounds, PathBuilder, Pixels, Point};
use std::{cell::RefCell, rc::Rc};

/// Trails listed before "Show More".
const SHOWN: usize = 60;
/// Pages a search lists, from trails and from the history before them.
const FOUND: usize = 50;
/// The live trail shows its last few stops; the map has the rest.
const LIVE_STOPS: usize = 7;
const LIVE_H: f32 = 27.;
const LIVE_LANE: f32 = 20.;

pub(crate) struct Walked {
    pub(crate) trail: Trail,
    pub(crate) map: Map,
}

/// What the Fold and the map show of the trails; the store has the truth.
#[derive(Default)]
pub(crate) struct Trails {
    /// Read while something shows them, the one walked last first.
    pub(crate) list: Vec<Walked>,
    /// History from before the trails, or matching the search and on none.
    pub(crate) older: Vec<HistoryItem>,
    /// Only this Space's.
    pub(crate) space: Option<SpaceId>,
    pub(crate) map: Option<map::OpenMap>,
    all: bool,
    pub(super) listed: RefCell<Option<Listed>>,
}

/// The rows, and what they were made for: the search, the Space, whether all show, the live
/// trail, and the time to a quarter of an hour (a day begins on one everywhere).
pub(super) type Listed = ((String, Option<SpaceId>, bool, Option<i64>, i64), Rc<Vec<(String, Item)>>);

/// A page taken from the map to the Shelf.
#[derive(Clone)]
pub(crate) struct DraggedVisit {
    pub(crate) id: i64,
    pub(crate) title: String,
    pub(crate) theme: Theme,
}

impl gpui::Render for DraggedVisit {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        drag_label("link", self.title.clone(), &self.theme)
    }
}

/// "19:42".
pub(crate) fn clock(at: i64) -> String {
    crate::os::local_time(at).map_or(String::new(), |t| format!("{}:{:02}", t.tm_hour, t.tm_min))
}

/// "Today", "Yesterday", "Tuesday", "12 November": the calendar's day, not 24 hours.
pub(crate) fn day(now: i64, at: i64) -> String {
    const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    const MONTHS: [&str; 12] =
        ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    let (Some(n), Some(t)) = (crate::os::local_time(now), crate::os::local_time(at)) else { return String::new() };
    let midnight = |unix: i64, tm: &libc::tm| unix - (tm.tm_hour as i64 * 3600 + tm.tm_min as i64 * 60 + tm.tm_sec as i64);
    // Rounded: a day the clocks change on is an hour off.
    match (midnight(now, &n) - midnight(at, &t) + 43_200).div_euclid(86_400) {
        ..=0 => "Today".into(),
        1 => "Yesterday".into(),
        2..=6 => DAYS[t.tm_wday as usize % 7].into(),
        _ => format!("{} {}", t.tm_mday, MONTHS[t.tm_mon as usize % 12]),
    }
}

/// "4m", "1h 5m"; nothing under half a minute.
pub(crate) fn stayed(secs: i64) -> Option<String> {
    match (secs + 30) / 60 {
        0 => None,
        m @ 1..60 => Some(format!("{m}m")),
        m if m % 60 == 0 => Some(format!("{}h", m / 60)),
        m => Some(format!("{}h {}m", m / 60, m % 60)),
    }
}

/// A page's title without its site's name, else its host.
pub(crate) fn page_title(title: &str, url: &str) -> String {
    let host = host_of(url);
    match crate::browser::plain_text(&clean_title(title, &host)) {
        t if t.trim().is_empty() => host,
        t => t,
    }
}

/// A line from `a` down to `b`, crossing over at height `mid` round corners of `radius`.
pub(crate) fn route(p: &mut PathBuilder, a: (f32, f32), b: (f32, f32), mid: f32, radius: f32) {
    let at = |x: f32, y: f32| point(px(x), px(y));
    p.move_to(at(a.0, a.1));
    let (dx, dy) = (b.0 - a.0, radius.min((mid - a.1).abs()).min((b.1 - mid).abs()));
    if dx.abs() > 0.5 {
        let turn = dy.min(dx.abs() / 2.) * dx.signum();
        p.line_to(at(a.0, mid - turn.abs()));
        p.curve_to(at(a.0 + turn, mid), at(a.0, mid));
        p.line_to(at(b.0 - turn, mid));
        p.curve_to(at(b.0, mid + turn.abs()), at(b.0, mid));
    }
    p.line_to(at(b.0, b.1));
}

pub(crate) fn stroke(window: &mut Window, width: f32, color: Hsla, draw: impl FnOnce(&mut PathBuilder)) {
    let mut p = PathBuilder::stroke(px(width));
    draw(&mut p);
    if let Ok(path) = p.build() {
        window.paint_path(path, color);
    }
}

pub(crate) fn corner(radius: f32) -> f32 {
    if ascii() { 0. } else { radius }
}

/// The map's shape in the size of an icon.
fn thumb(map: &Map, theme: &Theme) -> AnyElement {
    /// More turns than this are a blot at this size.
    const TURNS: usize = 16;
    let step = map.stops.len().div_ceil(TURNS).max(1);
    let mut at: Vec<f32> = map.stops.iter().step_by(step).map(|s| s.lane as f32 + if s.aside { 0.5 } else { 0. }).collect();
    if at.len() == 1 {
        at.push(at[0]);
    }
    let lanes = map.lanes.len();
    let (line, thin) = (theme.accent, theme.divider);
    let picture = gpui::canvas(|_, _, _| {}, move |b: Bounds<Pixels>, _, window, _| {
        let (left, top, w, h) = (f32::from(b.left()), f32::from(b.top()), f32::from(b.size.width), f32::from(b.size.height));
        let pitch = if lanes > 1 { w / (lanes - 1) as f32 } else { 0. };
        let x = |lane: f32| if lanes > 1 { (left + lane * pitch).min(left + w) } else { left + w / 2. + lane * 8. };
        let y = |i: usize| top + h * i as f32 / (at.len() - 1) as f32;
        for lane in 0..lanes.min(6) {
            let x = x(lane as f32);
            let from = at.iter().position(|l| *l as usize == lane).unwrap_or(0);
            stroke(window, 1., thin, |p| {
                p.move_to(point(px(x), px(y(from))));
                p.line_to(point(px(x), px(top + h)));
            });
        }
        stroke(window, 2., line, |p| {
            for i in 1..at.len() {
                let (a, b) = ((x(at[i - 1]), y(i - 1)), (x(at[i]), y(i)));
                route(p, a, b, (a.1 + b.1) / 2., corner(1.5));
            }
        });
    });
    div()
        .w(px(32.))
        .h(px(40.))
        .flex_none()
        .p(px(7.))
        .rounded(r(6.))
        .border_1()
        .border_color(theme.divider)
        .bg(theme.glass_strong)
        .child(picture.size_full())
        .into_any_element()
}

impl<H: WebHost> Browser<H> {
    /// A step was taken or taken back: whatever shows the trails reads them again.
    // ponytail: reads all 90 days, 4 ms for 10 000 pages (30 in a debug build), and only while
    // they are on screen. Read the one trail that changed if that shows.
    pub(crate) fn trails_changed(&mut self, cx: &mut Context<Self>) {
        let listed = self.library.as_ref().is_some_and(|l| matches!(l.section, Section::Trails | Section::Shelf));
        if !listed && self.trails.map.is_none() {
            return;
        }
        let found = self.store().map_or(Ok(Vec::new()), |s| s.trails());
        match found {
            Ok(list) => {
                self.trails.list = list.into_iter().map(|trail| Walked { map: trail.map(), trail }).collect();
            }
            Err(e) => log::error!("reading trails: {e}"),
        }
        self.read_older();
        cx.notify();
    }

    /// The history no trail tells: older than all of them, or, in a search, on none.
    pub(super) fn read_older(&mut self) {
        self.trails.listed.take();
        let query = self.library.as_ref().filter(|l| l.section == Section::Trails).map(|l| l.search.text.trim().to_string());
        let (Some(query), Some(store)) = (query, self.store()) else { return };
        let found = if query.is_empty() { store.recent_history(4 * FOUND) } else { store.search_history(&query, 2 * FOUND) };
        let mut found = found.unwrap_or_else(|e| {
            log::error!("reading history: {e}");
            Vec::new()
        });
        let on_trails: std::collections::HashSet<&str> =
            self.trails.list.iter().flat_map(|w| &w.trail.visits).map(|v| v.url.as_str()).collect();
        found.retain(|h| !on_trails.contains(h.url.as_str()));
        found.truncate(FOUND);
        self.trails.older = found;
    }

    pub(crate) fn visit(&self, id: i64) -> Option<(&Walked, &Visit)> {
        self.trails.list.iter().find_map(|w| Some((w, &w.trail.visits[w.trail.visits.binary_search_by_key(&id, |v| v.id).ok()?])))
    }

    /// The trail you are on, while it has a stop to show.
    fn live_trail(&self) -> Option<&Walked> {
        let (walked, _) = self.visit(self.walk.last?)?;
        self.in_space(walked).then_some(walked)
    }

    fn in_space(&self, w: &Walked) -> bool {
        self.trails.space.is_none_or(|s| w.trail.visits.iter().any(|v| v.space == s))
    }

    /// The rows under the live trail, each with its group, in the order they show.
    pub(crate) fn trail_items(&self) -> Rc<Vec<(String, Item)>> {
        let query = self.library.as_ref().map_or("", |l| l.search.text.trim());
        let now = now() as i64;
        let key = (query.to_string(), self.trails.space, self.trails.all, self.live_trail().map(|w| w.trail.id), now / 900);
        if let Some((_, rows)) = self.trails.listed.borrow().as_ref().filter(|(k, _)| *k == key) {
            return rows.clone();
        }
        let rows = Rc::new(self.list_trails(query, key.3, now));
        *self.trails.listed.borrow_mut() = Some((key, rows.clone()));
        rows
    }

    fn list_trails(&self, query: &str, live: Option<i64>, now: i64) -> Vec<(String, Item)> {
        let trails = self.trails.list.iter().filter(|w| self.in_space(w));
        let older = |group: &str| (0..self.trails.older.len()).map(|i| (group.to_string(), Item::Older(i))).collect::<Vec<_>>();
        if query.is_empty() {
            let mut rows: Vec<_> = trails
                .filter(|w| Some(w.trail.id) != live)
                .take(if self.trails.all { usize::MAX } else { SHOWN })
                .map(|w| (day(now, w.trail.visits[0].at), Item::Trail(w.trail.id)))
                .collect();
            if self.trails.space.is_none() {
                rows.extend(older("Before trails"));
            }
            return rows;
        }
        let mut seen = std::collections::HashSet::new();
        let mut rows = Vec::new();
        let mut named = Vec::new();
        for w in trails {
            let title = w.trail.title();
            for v in w.trail.visits.iter().rev().filter(|v| matches!(v.how, How::Link | How::Jump)) {
                if rows.len() < FOUND && matches(query, &[&v.title, &v.url]) && seen.insert(&v.url) {
                    rows.push(("Pages".to_string(), Item::Visit(v.id)));
                }
            }
            if matches(query, &[title]) {
                named.push(("Trails".to_string(), Item::Trail(w.trail.id)));
            }
        }
        rows.extend(named);
        rows.extend(self.shelf.items.iter().filter(|i| shelf::matching(i, query)).map(|i| ("On the Shelf".to_string(), Item::Shelf(i.id))));
        if self.trails.space.is_none() {
            rows.extend(older("Older pages"));
        }
        rows
    }

    pub(super) fn render_trails(&self, library: &Library, theme: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let searching = !library.search.text.trim().is_empty();
        let paused = self.settings.trails_paused;
        let key = ("trails-space", 0);
        let space = self.trails.space.and_then(|id| self.session.space(id)).map(|s| s.name.clone());
        let picker = self
            .pressable(key, Look::Picker("layout-grid", space.is_some()), true, theme, cx)
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| this.open_menu_for(key, MenuKind::TrailSpaces, e.position(), window, cx)))
            .child(space.unwrap_or_else(|| "All Spaces".into()))
            .child(icon("chevron-down", 12., ink_soft(theme)));
        let pause = self
            .pressable(("trails-pause", 0), Look::Picker(if paused { "play" } else { "pause" }, paused), !self.private, theme, cx)
            .child(if paused { "Resume trails" } else { "Pause trails" })
            .on_click(cx.listener(|this, _, _, cx| this.pause_trails(!this.settings.trails_paused, cx)));
        let tools = div().flex().items_center().child(picker).child(div().flex_1()).child(pause).into_any_element();

        let focused = self.library_focus.is_focused(window) || library.list_focus.is_focused(window);
        let items = self.trail_items();
        let live = if searching { None } else { self.live_trail() };
        let mut before: Vec<AnyElement> = live.map(|w| self.render_live(w, theme, cx)).into_iter().collect();
        if paused {
            before.insert(0, fold_banner("pause", "Paused: where you go is not recorded".into(), None, theme));
        }
        let rows: Vec<Row> = items
            .iter()
            .enumerate()
            .map(|(n, (group, item))| {
                let hl = focused && library.highlight == Some(n);
                Row::new(group.clone(), self.fold_row(*item, hl, theme, cx), hl)
            })
            .collect();
        let hidden = !searching && !self.trails.all && self.trails.list.len() > SHOWN;
        let after = hidden.then(|| {
            self.pressable(("trails-more", 0), Look::Text, true, theme, cx)
                .child("Show More")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.trails.all = true;
                    cx.notify();
                }))
                .into_any_element()
        });
        let n = self.trails.list.len();
        let empty = (rows.is_empty() && before.is_empty()).then_some(match (self.private, searching) {
            (true, _) => "Incognito windows have no trails",
            (_, true) => "Nothing matches",
            _ => "Where you go shows up here, as a map of each trail",
        });
        let empty = empty.map(|text| view_state(State::Empty("route"), text, None, theme).into_any_element());
        let summary = if searching { format!("{} found", rows.len()) } else { format!("{} · kept for {TRAIL_DAYS} days", plural(n, "trail")) };
        let action = if searching {
            self.clear_search_button(theme, cx)
        } else {
            let key = ("trails-forget", 0);
            self.pressable(key, Look::Text, n > 0, theme, cx)
                .child("Forget…")
                .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| this.open_menu_for(key, MenuKind::TrailsForget, e.position(), window, cx)))
                .into_any_element()
        };
        self.fold_frame(
            library,
            Frame { placeholder: "Search pages and trails", beside: None, tools: Some(tools), before, rows, after, empty, summary, action: Some(action) },
            theme,
            window,
            cx,
        )
    }

    fn render_live(&self, w: &Walked, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let id = w.trail.id;
        let (map, visits) = (&w.map, &w.trail.visits);
        let from = map.stops.len().saturating_sub(LIVE_STOPS);
        let stops = &map.stops[from..];
        // Its own lanes, so a long trail's last tabs do not start far to the right.
        let mut lanes: Vec<usize> = stops.iter().map(|s| s.lane).collect();
        lanes.sort_unstable();
        lanes.dedup();
        let x = |s: &baa_model::Stop| {
            let lane = lanes.iter().position(|l| *l == s.lane).unwrap_or(0).min(5) as f32;
            14. + LIVE_LANE * (lane + if s.aside { 0.5 } else { 0. })
        };
        let xs: Vec<(f32, bool, usize)> = stops.iter().map(|s| (x(s), s.followed, s.lane)).collect();
        let here = map.here.saturating_sub(from);
        let rows: Vec<AnyElement> = stops
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let v = &visits[s.visit];
                let (vid, at) = (v.id, i == here);
                let passed = s.mark != Mark::Read && !at;
                let right = if at { "You are here".to_string() } else { stayed(s.secs).unwrap_or_else(|| clock(v.at)) };
                self.pressable(("trails-live", vid as u64), Look::Row(0.), true, theme, cx)
                    .h(px(LIVE_H))
                    .pl(px(xs[i].0 + 14.))
                    .pr(px(6.))
                    .gap(px(8.))
                    .text_size(px(12.5))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(if passed { theme.ink_muted } else { theme.ink })
                            .when(at, |d| d.font_weight(gpui::FontWeight::SEMIBOLD))
                            .child(page_title(&v.title, &v.url)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(11.))
                            .text_color(if at { theme.accent } else { ink_soft(theme) })
                            .when(at, |d| d.font_weight(gpui::FontWeight::SEMIBOLD))
                            .child(right),
                    )
                    .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| this.open_visit(vid, e.modifiers().secondary(), window, cx)))
                    .into_any_element()
            })
            .collect();
        let (accent, thin, paper) = (theme.accent, theme.divider, theme.bg_top);
        let lines = gpui::canvas(|_, _, _| {}, move |b: Bounds<Pixels>, _, window, _| {
            let (left, top) = (f32::from(b.left()), f32::from(b.top()));
            let y = |i: usize| top + LIVE_H * (i as f32 + 0.5);
            for (i, (x, _, lane)) in xs.iter().enumerate() {
                if xs[..i].iter().all(|(_, _, l)| l != lane) {
                    stroke(window, 1.5, thin, |p| {
                        p.move_to(point(px(left + x), px(y(i))));
                        p.line_to(point(px(left + x), px(f32::from(b.bottom()))));
                    });
                }
            }
            for i in 1..xs.len() {
                let (a, to) = ((left + xs[i - 1].0, y(i - 1)), (left + xs[i].0, y(i)));
                let color = if xs[i].1 { accent } else { fade(accent, 0.4) };
                stroke(window, 2.5, color, |p| route(p, a, to, (a.1 + to.1) / 2., corner(5.)));
            }
            for (i, (x, ..)) in xs.iter().enumerate() {
                let dot = |window: &mut Window, r: f32, color: Hsla| {
                    let c = point(px(left + x), px(y(i)));
                    window.paint_quad(gpui::fill(Bounds::centered_at(c, gpui::size(px(2. * r), px(2. * r))), color).corner_radii(px(corner(r))));
                };
                if i == here {
                    dot(window, 8., fade(accent, 0.18));
                    dot(window, 5., accent);
                } else {
                    dot(window, 5., accent);
                    dot(window, 2.8, paper.into());
                }
            }
        });
        let head = self
            .pressable(("trails-live-head", id as u64), Look::Row(0.), true, theme, cx)
            .h(px(30.))
            .px(px(6.))
            .gap(px(8.))
            .child(div().flex_1().min_w_0().truncate().text_size(px(13.)).font_weight(gpui::FontWeight::SEMIBOLD).child(trail_title(&w.trail)))
            .child(div().flex_none().text_size(px(11.)).text_color(ink_soft(theme)).child(format!("since {}", clock(visits[0].at))))
            .on_click(cx.listener(move |this, _, window, cx| this.open_map(id, None, window, cx)));
        let head = self.with_menu(head, ("trails-live-head", id as u64), MenuKind::Trail(id), cx);
        div()
            .flex_none()
            .flex()
            .flex_col()
            .debug_selector(|| "trails-live".into())
            .child(group_header("Now", None, theme))
            .child(head)
            .child(div().relative().flex().flex_col().child(lines.absolute().size_full()).children(rows))
            .into_any_element()
    }

    pub(super) fn fold_row(&self, item: Item, hl: bool, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let theme = *theme;
        lazy(ROW_H, cx, move |this, cx| this.trail_row(item, hl, &theme, cx))
    }

    fn trail_row(&self, item: Item, hl: bool, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let now = now() as i64;
        let right = |text: String| div().flex_none().text_size(px(11.5)).text_color(ink_soft(theme)).child(text);
        let open = cx.listener(move |this, e: &ClickEvent, window, cx| {
            this.set_highlight(item, cx);
            this.open_item(item, e.modifiers().secondary(), window, cx)
        });
        match item {
            Item::Trail(id) => {
                let Some(w) = self.trails.list.iter().find(|w| w.trail.id == id) else { return div().into_any_element() };
                let key = ("library-trail", id as u64);
                let shown = hl || self.trails.map.as_ref().is_some_and(|m| m.trail == id);
                let sel = self.follow(("library-hl-trail", id as u64), shown, cx);
                let first = &w.trail.visits[0];
                let mut detail = format!("{} · {}", plural(w.pages(), "page"), plural(w.map.lanes.len(), "tab"));
                if let Some(space) = self.session.space(first.space).filter(|s| Some(s.id) != self.session.active_space()) {
                    detail += &format!(" · {}", space.name);
                }
                let row = self
                    .library_row(key, thumb(&w.map, theme), (div().truncate().child(trail_title(&w.trail)), detail), sel, theme, cx)
                    .child(right(clock(first.at)))
                    .on_click(open);
                self.with_menu(row, key, MenuKind::Trail(id), cx).into_any_element()
            }
            Item::Visit(id) => {
                let Some((w, v)) = self.visit(id) else { return div().into_any_element() };
                let key = ("library-visit", id as u64);
                let sel = self.follow(("library-hl-visit", id as u64), hl, cx);
                let thumb = self.favicon_thumb(Some(&v.icon), "globe", theme);
                let detail = format!("in {} · {} {}", trail_title(&w.trail), day(now, v.at), clock(v.at));
                let title = div().truncate().child(page_title(&v.title, &v.url));
                let row = row_with(self.pressable(key, Look::Row(sel), true, theme, cx).h(px(ROW_H)), thumb, title, div().truncate().child(detail), theme)
                    .children(stayed(v.secs).map(right))
                    .on_click(open);
                self.with_menu(row, key, MenuKind::Visit(id), cx).into_any_element()
            }
            Item::Older(i) => {
                let Some(h) = self.trails.older.get(i) else { return div().into_any_element() };
                let key = ("library-older", i as u64);
                let sel = self.follow(("library-hl-older", i as u64), hl, cx);
                let title = div().truncate().child(page_title(&h.title, &h.url));
                let row = self
                    .library_row(key, self.favicon_thumb(None, "history", theme), (title, host_of(&h.url)), sel, theme, cx)
                    .child(right(day(now, h.last_visit)))
                    .on_click(open);
                self.with_menu(row, key, MenuKind::OlderPage(h.url.clone()), cx).into_any_element()
            }
            Item::Shelf(id) => match self.shelf.items.iter().find(|i| i.id == id) {
                Some(item) => self.shelf_row(item, hl, theme, cx),
                None => div().into_any_element(),
            },
            Item::Running(_) | Item::Saved(_) | Item::Archived(_) => div().into_any_element(),
        }
    }

    pub(crate) fn pause_trails(&mut self, on: bool, cx: &mut Context<Self>) {
        self.walk_pause();
        self.settings.trails_paused = on;
        self.walk_to_tab(false, cx);
        self.save_settings(cx);
    }

    /// The tab that still shows the page, else a new one that carries on from it. The address is
    /// one the user picks from their own trail, and only http(s) ones are recorded.
    pub(crate) fn open_visit(&mut self, id: i64, background: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(v) = self.visit(id).map(|(_, v)| v.clone()) else { return };
        let open = self.session.tab(v.tab).is_some_and(|t| t.url == v.url);
        if open && !background {
            self.close_map(window, cx);
            return self.activate_tab(v.tab, window, cx);
        }
        self.open_picked(&v.url, background, window, cx);
    }

    /// A tab for an address the user picked from what baa kept of their own browsing.
    pub(crate) fn open_picked(&mut self, url: &str, background: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(space) = self.session.active_space().filter(|_| baa_model::is_web(url)) else { return };
        if !background {
            self.close_map(window, cx);
            return self.open_url(url, window, cx);
        }
        let shown = self.active_tab();
        self.session.open_tab(space, url, now());
        if let Some(shown) = shown {
            self.session.activate_tab(shown, now());
        }
        self.sync(window, cx);
        self.cue_new_tab(cx);
    }

    /// `visits` as a group of tabs named `name`; the first is in front.
    pub(crate) fn open_group(&mut self, visits: &[i64], name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let urls: Vec<String> = visits.iter().filter_map(|id| self.visit(*id).map(|(_, v)| v.url.clone())).collect();
        let Some(space) = self.session.active_space().filter(|_| !urls.is_empty()) else { return };
        self.close_map(window, cx);
        // Each opens on top of Today, so the last opened is the first of them.
        let mut tabs: Vec<TabId> = urls.iter().rev().map(|url| self.session.open_tab(space, url, now())).collect();
        tabs.reverse();
        if tabs.len() > 1 {
            self.session.add_group(&tabs, name, false);
        }
        self.close_library(window, cx);
        self.sync(window, cx);
    }

    /// The page each tab of the trail was last on.
    pub(crate) fn reopen_trail(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(w) = self.trails.list.iter().find(|w| w.trail.id == id) else { return };
        let last: Vec<i64> = (0..w.map.lanes.len())
            .filter_map(|lane| w.map.stops.iter().rev().find(|s| s.lane == lane && !s.aside))
            .map(|s| w.trail.visits[s.visit].id)
            .collect();
        let name = trail_title(&w.trail);
        self.open_group(&last, &name, window, cx);
    }

    /// Runs `change` on the store and shows what came of it.
    pub(crate) fn change_trails(&mut self, change: impl FnOnce(&baa_model::Store) -> Result<(), String>, cx: &mut Context<Self>) {
        if let Some(Err(e)) = self.store().map(change) {
            log::error!("changing trails: {e}");
            self.show_toast("The trail could not be changed", cx);
        }
        self.trails_changed(cx);
    }

    pub(crate) fn forget_visits(&mut self, ids: &[i64], cx: &mut Context<Self>) {
        self.change_trails(|s| s.forget_visits(ids).map_err(|e| e.to_string()), cx);
    }

    fn copy_links(&mut self, urls: Vec<String>, cx: &mut Context<Self>) {
        let n = urls.len();
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(urls.join("\n")));
        self.show_toast(format!("Copied {}", plural(n, "link")), cx);
    }

    pub(crate) fn copy_visits(&mut self, ids: &[i64], cx: &mut Context<Self>) {
        let urls = ids.iter().filter_map(|id| self.visit(*id).map(|(_, v)| v.url.clone())).collect();
        self.copy_links(urls, cx);
    }

    pub(crate) fn trail_spaces_menu(&self) -> Vec<MenuEntry<H>> {
        let pick = |label: String, space: Option<SpaceId>| {
            MenuEntry::check(label, self.trails.space == space, move |this, _, cx| {
                this.trails.space = space;
                if let Some(library) = &mut this.library {
                    library.highlight = None;
                }
                cx.notify();
            })
        };
        let spaces = self.session.spaces().iter().filter(|s| !s.ephemeral).map(|s| pick(format!("{} {}", s.icon, s.name), Some(s.id)));
        std::iter::once(pick("All Spaces".into(), None)).chain([MenuEntry::Separator]).chain(spaces).collect()
    }

    pub(crate) fn trails_forget_menu(&self) -> Vec<MenuEntry<H>> {
        let since = |label: &str, secs: i64| {
            MenuEntry::item(label, move |this: &mut Browser<H>, _, cx| {
                let since = now() as i64 - secs;
                this.change_trails(|s| s.clear_history_since(since).map_err(|e| e.to_string()), cx);
            })
        };
        vec![
            since("Forget the Last Hour", 3600),
            since("Forget the Last Day", 86_400),
            MenuEntry::Separator,
            MenuEntry::item("Clear Browsing Data…", |this, _, cx| this.open_settings_at(Some(crate::settings::Tab::Privacy), Some("clear_data"), cx)),
        ]
    }

    pub(crate) fn trail_menu(&self, id: i64) -> Vec<MenuEntry<H>> {
        let Some(w) = self.trails.list.iter().find(|w| w.trail.id == id) else { return Vec::new() };
        let first = w.trail.visits[0].at;
        let earlier = self.trails.list.iter().filter(|o| o.trail.visits[0].at < first).max_by_key(|o| o.trail.visits[0].at);
        let picked = self.trails.map.as_ref().filter(|m| m.trail == id).and_then(|m| match m.picked.as_slice() {
            [one] if *one != w.trail.visits[0].id => Some(*one),
            _ => None,
        });
        let urls: Vec<String> = w.map.stops.iter().filter(|s| s.mark != Mark::Ring).map(|s| w.trail.visits[s.visit].url.clone()).collect();
        let mut items = vec![
            MenuEntry::item("Show Map", move |this, window, cx| this.open_map(id, None, window, cx)),
            MenuEntry::item("Reopen Trail", move |this, window, cx| this.reopen_trail(id, window, cx)),
            MenuEntry::item("Copy Links", move |this, _, cx| this.copy_links(urls.clone(), cx)),
            MenuEntry::Separator,
            MenuEntry::item("Rename Trail…", move |this, window, cx| this.rename_trail(id, window, cx)),
        ];
        if let Some(earlier) = earlier {
            let (other, name) = (earlier.trail.id, trail_title(&earlier.trail));
            items.push(MenuEntry::item(format!("Join with “{}”", short(&name)), move |this, _, cx| {
                this.change_trails(|s| s.join_trails(id, other).map_err(|e| e.to_string()), cx);
            }));
        }
        items.push(
            MenuEntry::item("Split at Selected Page", move |this, _, cx| {
                if let Some(at) = picked {
                    this.change_trails(|s| s.split_trail(at).map_err(|e| e.to_string()), cx);
                }
            })
            .enabled(picked.is_some()),
        );
        items.push(MenuEntry::Separator);
        items.push(MenuEntry::item("Forget Trail", move |this, _, cx| this.change_trails(|s| s.forget_trail(id).map_err(|e| e.to_string()), cx)));
        items
    }

    pub(crate) fn visit_menu(&self, id: i64) -> Vec<MenuEntry<H>> {
        let Some((w, v)) = self.visit(id) else { return Vec::new() };
        let (trail, first) = (w.trail.id, w.trail.visits[0].id == id);
        let mut items = vec![
            MenuEntry::item("Open", move |this, window, cx| this.open_visit(id, false, window, cx)),
            MenuEntry::item("Open in Background", move |this, window, cx| this.open_visit(id, true, window, cx)),
            MenuEntry::Separator,
            MenuEntry::copy("Copy Link", v.url.clone()),
            MenuEntry::item("Put on Shelf", move |this, _, cx| this.shelve_visits(&[id], cx)),
        ];
        if self.trails.map.as_ref().is_none_or(|m| m.trail != trail) {
            items.push(MenuEntry::item("Show on Trail", move |this, window, cx| this.open_map(trail, Some(id), window, cx)));
        }
        items.push(MenuEntry::Separator);
        items.push(
            MenuEntry::item("Start a New Trail Here", move |this, _, cx| this.change_trails(|s| s.split_trail(id).map_err(|e| e.to_string()), cx))
                .enabled(!first),
        );
        items.push(MenuEntry::item("Forget Page", move |this, _, cx| this.forget_visits(&[id], cx)));
        items
    }

    pub(crate) fn older_page_menu(&self, url: &str) -> Vec<MenuEntry<H>> {
        let (open, forget) = (url.to_string(), url.to_string());
        vec![
            MenuEntry::item("Open", move |this, window, cx| this.open_picked(&open, false, window, cx)),
            MenuEntry::copy("Copy Link", url.to_string()),
            MenuEntry::Separator,
            MenuEntry::item("Forget Page", move |this, _, cx| this.change_trails(|s| s.remove_history(&forget).map_err(|e| e.to_string()), cx)),
        ]
    }
}

impl Walked {
    /// Pages, not returns to them.
    pub(crate) fn pages(&self) -> usize {
        self.map.stops.iter().filter(|s| s.mark != Mark::Ring).count()
    }
}

pub(crate) fn trail_title(trail: &Trail) -> String {
    match trail.name.as_str() {
        "" => {
            let title = trail.title();
            let url = trail.visits.iter().find(|v| v.title == title).map_or(title, |v| &v.url);
            page_title(if url == title { "" } else { title }, url)
        }
        name => name.into(),
    }
}

/// A name that fits a menu.
fn short(name: &str) -> String {
    match name.char_indices().nth(28) {
        Some((cut, _)) => format!("{}…", name[..cut].trim_end()),
        None => name.into(),
    }
}

/// Where the pointer is in `bounds`.
pub(crate) fn within(at: Point<Pixels>, bounds: Bounds<Pixels>) -> (f32, f32) {
    (f32::from(at.x - bounds.left()), f32::from(at.y - bounds.top()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_are_the_calendars() {
        let now = 1_800_000_000;
        let tm = crate::os::local_time(now).unwrap();
        let midnight = now - (tm.tm_hour as i64 * 3600 + tm.tm_min as i64 * 60 + tm.tm_sec as i64);
        assert_eq!(day(now, midnight), "Today");
        assert_eq!(day(midnight + 60, midnight - 60), "Yesterday", "two minutes ago");
        assert!(day(now, now - 3 * 86_400).ends_with("day"));
        assert!(day(now, now - 40 * 86_400).starts_with(|c: char| c.is_ascii_digit()));
    }

    #[test]
    fn stays_and_titles_read_short() {
        assert_eq!([20, 40, 3600, 3900].map(stayed), [None, Some("1m".into()), Some("1h".into()), Some("1h 5m".into())]);
        assert_eq!(page_title("Sheep - Wikipedia", "https://en.wikipedia.org/wiki/Sheep"), "Sheep");
        assert_eq!(page_title("", "https://www.yr.no/x"), "yr.no");
        assert_eq!(page_title("a\u{202E}b", "https://x.example/"), "ab");
    }
}
