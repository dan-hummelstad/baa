//! A trail's map, over the page: time runs down, each tab is a lane, and the bold line is you.
//! Pointing at a page lights the way you came to it; a drag across empty space takes several.

use super::trails::*;
use super::*;
use baa_model::{How, Mark, Visit};
use gpui::{point, Bounds, Pixels, Point};

const HEAD_H: f32 = 61.;
const LANES_H: f32 = 43.;
/// Smaller than this, cards are icons and only pages you stayed on keep their names.
const SMALL: f32 = 0.6;
const ZOOM: (f32, f32) = (0.15, 1.5);
/// How long the pointer rests on a page before its card opens.
const REST: Duration = Duration::from_millis(350);
const CARD_W: f32 = 250.;
const CARD_H: f32 = 176.;

pub(crate) struct OpenMap {
    pub(crate) trail: i64,
    /// Visits taken with a drag or a ⇧-click.
    pub(crate) picked: Vec<i64>,
    pub(crate) focus: FocusHandle,
    /// The trail's name, being edited.
    pub(crate) name: Option<TextField>,
    pub(crate) name_focus: FocusHandle,
    zoom: f32,
    scroll: ScrollHandle,
    /// The stop under the pointer, and whether its card is open.
    over: Option<usize>,
    card: bool,
    /// The corners of the box being dragged, on the map.
    drag: Option<((f32, f32), (f32, f32))>,
}

/// Where a stop stands on the map. `x` is its line; the card or the icon hangs on it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    x: f32,
    y: f32,
    h: f32,
    left: f32,
    w: f32,
}

impl Place {
    fn bottom(&self) -> f32 {
        self.y + self.h
    }

    fn holds(&self, (x, y): (f32, f32)) -> bool {
        x >= self.left && x <= self.left + self.w && y >= self.y && y <= self.bottom()
    }

    fn meets(&self, (a, b): ((f32, f32), (f32, f32))) -> bool {
        self.left <= a.0.max(b.0) && self.left + self.w >= a.0.min(b.0) && self.y <= a.1.max(b.1) && self.bottom() >= a.1.min(b.1)
    }
}

/// The map laid out at one zoom.
struct Plot {
    small: bool,
    zoom: f32,
    places: Vec<Place>,
    lane0: f32,
    pitch: f32,
    gap: f32,
    /// Where the end cap stands.
    end: (f32, f32),
    size: (f32, f32),
}

fn plot(map: &baa_model::Map, z: f32) -> Plot {
    let small = z < SMALL;
    let (lane0, pitch, gap) = if small { (30., 246. * z, (22. * z).max(4.)) } else { (84. * z, 246. * z, 22. * z) };
    let aside = if small { 12. } else { 26. * z };
    let mut y = if small { 14. } else { 20. * z };
    let mut places = Vec::with_capacity(map.stops.len());
    for s in &map.stops {
        if s.away.is_some() && !small {
            y += 34. * z;
        }
        let x = lane0 + pitch * s.lane as f32 + if s.aside { aside } else { 0. };
        let read = s.mark == Mark::Read;
        let (h, left, w) = match (small, read) {
            (true, true) => (16., x - 8., (pitch - 14.).max(16.)),
            (true, false) => (9., x - 5., 10.),
            (false, true) => (44. * z, x - 19. * z, 220. * z),
            (false, false) => (22. * z, x - 11. * z, 190. * z),
        };
        places.push(Place { x, y, h, left, w });
        y += h + gap;
    }
    let end = (lane0 + pitch * map.stops.get(map.here).map_or(0, |s| s.lane) as f32, y + 6. * z);
    let size = (lane0 + pitch * map.lanes.len() as f32 + if small { 60. } else { 0. }, end.1 + 40.);
    Plot { small, zoom: z, places, lane0, pitch, gap, end, size }
}

/// The largest zoom that shows all of `map` in `w` × `h`, never more than life size.
fn fit(map: &baa_model::Map, w: f32, h: f32) -> f32 {
    let mut z = 1.;
    while z > ZOOM.0 {
        let size = plot(map, z).size;
        if size.0 <= w && size.1 <= h {
            break;
        }
        z -= 0.05;
    }
    z.max(ZOOM.0)
}

impl<H: WebHost> Browser<H> {
    pub(crate) fn open_trail(&self) -> Option<&Walked> {
        let id = self.trails.map.as_ref()?.trail;
        self.trails.list.iter().find(|w| w.trail.id == id)
    }

    /// The map of `trail` in place of the page, with `visit` in sight. Not while a prompt is up:
    /// it would cover it.
    pub(crate) fn open_map(&mut self, trail: i64, visit: Option<i64>, window: &mut Window, cx: &mut Context<Self>) {
        if self.prompt_shown() {
            return;
        }
        self.close_overlays(window, cx);
        self.trails.map = Some(OpenMap {
            trail,
            picked: visit.into_iter().collect(),
            focus: cx.focus_handle(),
            name: None,
            name_focus: cx.focus_handle(),
            zoom: 1.,
            scroll: ScrollHandle::new(),
            over: None,
            card: false,
            drag: None,
        });
        self.trails_changed(cx);
        self.walk_to_tab(false, cx);
        self.show_pages(cx);
        let Some(map) = &self.trails.map else { return };
        window.focus(&map.focus, cx);
        if let (Some(id), Some(w)) = (visit, self.open_trail()) {
            if let Some(i) = w.map.stops.iter().position(|s| w.trail.visits[s.visit].id == id) {
                let p = plot(&w.map, 1.).places[i];
                map.scroll.set_offset(point(px(-(p.left - 200.).max(0.)), px(-(p.y - 200.).max(0.))));
            }
        }
    }

    /// The page again. A no-op without a map.
    pub(crate) fn close_map(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.trails.map.take().is_none() {
            return;
        }
        self.walk_to_tab(false, cx);
        self.show_pages(cx);
        self.focus_page(window, cx);
        cx.notify();
    }

    pub(crate) fn rename_trail(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        if self.trails.map.as_ref().is_none_or(|m| m.trail != id) {
            self.open_map(id, None, window, cx);
        }
        let Some(name) = self.open_trail().map(|w| trail_title(&w.trail)) else { return };
        let Some(map) = &mut self.trails.map else { return };
        map.name = Some(TextField::selected(name));
        window.focus(&map.name_focus, cx);
        cx.notify();
    }

    pub(crate) fn on_trail_name_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(map) = &mut self.trails.map else { return };
        let Some(field) = &mut map.name else { return };
        let key = field.handle(&event.keystroke, cx);
        if matches!(key, Key::Submit | Key::Cancel) {
            let (name, trail) = (field.text.clone(), map.trail);
            map.name = None;
            window.focus(&map.focus, cx);
            if key == Key::Submit {
                self.change_trails(|s| s.name_trail(trail, &name).map_err(|e| e.to_string()), cx);
            }
        }
        key.stop_unless_typed(cx);
        cx.notify();
    }

    fn on_map_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let all: Vec<i64> = self.open_trail().map_or(Vec::new(), |w| w.page_ids());
        let Some(map) = &mut self.trails.map else { return };
        let ks = &event.keystroke;
        match ks.key.as_str() {
            "escape" if !map.picked.is_empty() => map.picked.clear(),
            "escape" => return self.close_map(window, cx),
            "a" if ks.modifiers.secondary() => map.picked = all,
            "=" | "+" => return self.zoom_map(1.2, None, cx),
            "-" => return self.zoom_map(1. / 1.2, None, cx),
            "0" => return self.fit_map(cx),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// What is under `at` (else the middle of the view) stays there.
    fn zoom_map(&mut self, by: f32, at: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        let Some(map) = &mut self.trails.map else { return };
        let view = map.scroll.bounds();
        let (x, y) = at.map_or((f32::from(view.size.width) / 2., f32::from(view.size.height) / 2.), |at| within(at, view));
        let old = map.zoom;
        map.zoom = (old * by).clamp(ZOOM.0, ZOOM.1);
        let grown = map.zoom / old;
        let offset = map.scroll.offset();
        let hold = |offset: Pixels, at: f32| px(((f32::from(offset) - at) * grown + at).min(0.));
        map.scroll.set_offset(point(hold(offset.x, x), hold(offset.y, y)));
        map.card = false;
        cx.stop_propagation();
        cx.notify();
    }

    fn fit_map(&mut self, cx: &mut Context<Self>) {
        let Some(size) = self.trails.map.as_ref().map(|m| m.scroll.bounds().size) else { return };
        let Some(zoom) = self.open_trail().map(|w| fit(&w.map, size.width.into(), size.height.into())) else { return };
        if let Some(map) = &mut self.trails.map {
            map.zoom = zoom;
            map.scroll.set_offset(Point::default());
        }
        cx.notify();
    }

    fn map_point(map: &OpenMap, at: Point<Pixels>) -> (f32, f32) {
        let ((x, y), offset) = (within(at, map.scroll.bounds()), map.scroll.offset());
        (x - f32::from(offset.x), y - f32::from(offset.y))
    }

    fn on_map_move(&mut self, e: &gpui::MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(w) = self.open_trail() else { return };
        let Some(map) = &self.trails.map else { return };
        let at = Self::map_point(map, e.position);
        let plot = plot(&w.map, map.zoom);
        if let Some((from, _)) = map.drag {
            let mut picked: Vec<i64> = Vec::new();
            for (s, p) in w.map.stops.iter().zip(&plot.places) {
                if s.mark != Mark::Ring && p.meets((from, at)) {
                    picked.push(w.trail.visits[s.visit].id);
                }
            }
            let map = self.trails.map.as_mut().expect("looked up above");
            (map.drag, map.picked) = (Some((from, at)), picked);
            return cx.notify();
        }
        // Over an open card the page it is about stays lit.
        let on_card = map.card && map.over.is_some_and(|i| card_at(&plot, i, map).holds(at));
        let over = if on_card { map.over } else { plot.places.iter().position(|p| p.holds(at)) };
        if over == map.over {
            return;
        }
        let map = self.trails.map.as_mut().expect("looked up above");
        (map.over, map.card) = (over, false);
        cx.notify();
        if over.is_some() {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(REST).await;
                this.update(cx, |this, cx| {
                    if let Some(map) = this.trails.map.as_mut().filter(|m| m.over == over && m.drag.is_none()) {
                        map.card = true;
                        cx.notify();
                    }
                })
                .ok();
            })
            .detach();
        }
    }

    pub(crate) fn render_trail_map(&self, theme: &Theme, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (w, map) = (self.open_trail()?, self.trails.map.as_ref()?);
        let plot = plot(&w.map, map.zoom);
        let live = self.walk.last == w.trail.visits.get(w.map.stops.get(w.map.here)?.visit).map(|v| v.id);
        let open = |lane: &baa_model::Lane| lane.closed.is_none() && self.session.tab(lane.tab).is_some();
        let way = map.over.filter(|_| map.drag.is_none()).map(|i| w.trail.way_to(&w.map, i));
        let lit = |i: usize| way.as_ref().is_none_or(|way| way.contains(&i));
        // Only what is in sight, and a little round it, so a trail of hundreds of pages scrolls.
        let (top, view_h) = (-f32::from(map.scroll.offset().y), f32::from(map.scroll.bounds().size.height).max(200.));
        let shown = |p: &Place| p.bottom() > top - 300. && p.y < top + view_h + 300.;
        let places: Vec<(usize, Place)> = plot.places.iter().copied().enumerate().filter(|(_, p)| shown(p)).collect();

        let stops: Vec<AnyElement> = places.iter().map(|(i, p)| self.render_stop(w, *i, *p, &plot, lit(*i), theme, cx)).collect();
        let ink = Hsla::from(surface_muted());
        let mut notes: Vec<AnyElement> = Vec::new();
        let note = |x: f32, y: f32, text: String, bold: bool| {
            div()
                .absolute()
                .left(px(x))
                .top(px(y - 8.))
                .text_size(px(11.))
                .line_height(px(16.))
                .whitespace_nowrap()
                .text_color(ink)
                .when(bold, |d| d.font_weight(gpui::FontWeight::SEMIBOLD))
                .child(text)
                .into_any_element()
        };
        if !plot.small {
            for (i, p) in &places {
                let s = &w.map.stops[*i];
                if s.mark != Mark::Passed || *i == 0 {
                    notes.push(note(14., p.y + p.h / 2., clock(w.trail.visits[s.visit].at), false));
                }
                if let Some(away) = s.away {
                    notes.push(note(14., p.y - 34. * plot.zoom, format!("Away {}", stayed(away).unwrap_or_default()), true));
                }
            }
        }
        let end = if live { "You are here".to_string() } else { format!("You stopped here at {}", clock(w.map.until)) };
        notes.push(note(plot.end.0 + 16., plot.end.1, end, false));

        let lanes_open: Vec<bool> = w.map.lanes.iter().map(&open).collect();
        let lines = lines(&w.map, &plot, &lanes_open, way, (top - 300., top + view_h + 300.), theme);
        let drag = map.drag.map(|(a, b)| {
            div()
                .absolute()
                .left(px(a.0.min(b.0)))
                .top(px(a.1.min(b.1)))
                .w(px((a.0 - b.0).abs()))
                .h(px((a.1 - b.1).abs()))
                .rounded(r(4.))
                .border_1()
                .border_color(fade(theme.accent, 0.6))
                .bg(fade(theme.accent, 0.08))
        });
        let card = map.over.filter(|_| map.card && map.drag.is_none()).map(|i| self.render_page_card(w, i, card_at(&plot, i, map), theme, cx));
        let content = div()
            .relative()
            .flex_none()
            .w(px(plot.size.0))
            .h(px(plot.size.1))
            .child(lines)
            .children(notes)
            .children(stops)
            .children(drag)
            .children(card);
        let body = div()
            .id("trail-map")
            .debug_selector(|| "trail-map".into())
            .flex_1()
            .min_h_0()
            .overflow_scroll()
            .track_scroll(&map.scroll)
            .on_mouse_move(cx.listener(|this, e: &gpui::MouseMoveEvent, _, cx| this.on_map_move(e, cx)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &gpui::MouseDownEvent, window, cx| {
                    let Some(map) = &mut this.trails.map else { return };
                    window.focus(&map.focus, cx);
                    let at = Self::map_point(map, e.position);
                    (map.drag, map.card, map.over) = (Some((at, at)), false, None);
                    map.picked.clear();
                    cx.notify();
                }),
            )
            .capture_any_mouse_up(cx.listener(|this, _, _, cx| {
                if this.trails.map.as_mut().is_some_and(|m| m.drag.take().is_some()) {
                    cx.notify();
                }
            }))
            .on_pinch(cx.listener(|this, e: &gpui::PinchEvent, _, cx| this.zoom_map(1. + e.delta, Some(e.position), cx)))
            .on_scroll_wheel(cx.listener(|this, e: &gpui::ScrollWheelEvent, _, cx| {
                if e.modifiers.secondary() {
                    let dy = f32::from(e.delta.pixel_delta(px(16.)).y);
                    this.zoom_map((1. + dy / 300.).clamp(0.5, 2.), Some(e.position), cx);
                }
            }))
            .child(content);
        let x = f32::from(map.scroll.offset().x);
        let heads = w.map.lanes.iter().enumerate().filter(|_| !plot.small).map(|(i, _)| {
            let on = lanes_open[i];
            let stops = || w.map.stops.iter().filter(|s| s.lane == i);
            let longest = stops().max_by_key(|s| s.secs).map_or("", |s| &w.trail.visits[s.visit].url);
            div()
                .absolute()
                .left(px(x + plot.lane0 + plot.pitch * i as f32 - 4.))
                .top_0()
                .h_full()
                .w(px(plot.pitch - 16.))
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(12.))
                .child(div().flex_none().size(px(8.)).rounded(r(4.)).bg(if on { theme.accent } else { fade(ink, 0.5) }))
                .child(cut_left(div().min_w_0()).font_weight(gpui::FontWeight::SEMIBOLD).text_color(surface_ink()).child(host_of(longest)))
                .child(div().flex_none().text_color(ink).child(if on { "Open" } else { "Closed" }))
        });
        let heads = div().relative().flex_none().h(px(if plot.small { 0. } else { LANES_H })).overflow_hidden().children(heads);
        Some(
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .w_full()
                .flex()
                .flex_col()
                .overflow_hidden()
                .rounded(r(crate::browser::PAGE_RADIUS))
                .bg(crate::theme::surface::bg())
                .text_color(surface_ink())
                .shadow(vec![shadow(Hsla { a: 0.12, ..theme.ink }, 1., 4.)])
                .when(ascii(), |d| d.border_1().border_color(crate::theme::ascii::frame()))
                .track_focus(&map.focus)
                .on_key_down(cx.listener(Self::on_map_key))
                .child(self.render_map_head(w, map, theme, window, cx))
                .child(line())
                .child(heads)
                .when(!plot.small, |d| d.child(line()))
                .child(body)
                .children((!map.picked.is_empty() && map.drag.is_none()).then(|| self.render_picked(w, map, theme, cx)))
                .into_any_element(),
        )
    }

    fn render_map_head(&self, w: &Walked, map: &OpenMap, theme: &Theme, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let id = w.trail.id;
        let page = self.surface_theme(theme);
        let first = w.trail.visits[0].at;
        let when = format!("{} {} – {}", day(now() as i64, first), clock(first), clock(w.map.until));
        let title = match &map.name {
            Some(field) => div()
                .debug_selector(|| "trail-name".into())
                .w(px(280.))
                .h(px(30.))
                .px(px(8.))
                .flex()
                .items_center()
                .rounded(r(7.))
                .border_1()
                .border_color(theme.accent)
                .track_focus(&map.name_focus)
                .on_key_down(cx.listener(Self::on_trail_name_key))
                .child(field.render(map.name_focus.is_focused(window), "Name this trail", page.ink, page.ink_faint, Hsla { a: 0.25, ..theme.accent }))
                .into_any_element(),
            None => {
                let el = self
                    .pressable(("map-rename", 0), Look::Row(0.), true, &page, cx)
                    .px(px(6.))
                    .py(px(3.))
                    .min_w_0()
                    .flex_shrink(1.)
                    .on_click(cx.listener(move |this, _, window, cx| this.rename_trail(id, window, cx)))
                    .child(div().truncate().text_size(px(16.)).font_weight(gpui::FontWeight::BOLD).child(trail_title(&w.trail)));
                self.tip(el, "Rename", None).into_any_element()
            }
        };
        let step = |key: &'static str, glyph: &'static str, by: f32, tip: &'static str, cx: &mut Context<Self>| {
            let el = self.pressable((key, 0), Look::Icon(glyph), true, &page, cx).on_click(cx.listener(move |this, _, _, cx| this.zoom_map(by, None, cx)));
            self.tip(el, tip, None)
        };
        let zoom = div()
            .flex()
            .flex_none()
            .items_center()
            .p(px(3.))
            .rounded(r(8.))
            .bg(crate::theme::surface::key())
            .child(step("map-out", "minus", 1. / 1.2, "Zoom Out", cx))
            .child(
                self.pressable(("map-fit", 0), Look::Text, true, &page, cx)
                    .mx(px(2.))
                    .text_color(page.ink)
                    .child("Fit")
                    .on_click(cx.listener(|this, _, _, cx| this.fit_map(cx))),
            )
            .child(step("map-in", "plus", 1.2, "Zoom In", cx));
        let reopen = self.map_button("map-reopen", "undo-2", "Reopen trail", true, theme, cx).on_click(cx.listener(move |this, _, window, cx| this.reopen_trail(id, window, cx)));
        let close = self.pressable(("map-close", 0), Look::Icon("x"), true, &page, cx).on_click(cx.listener(|this, _, window, cx| this.close_map(window, cx)));
        div()
            .flex_none()
            .h(px(HEAD_H - 1.))
            .px(px(16.))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(icon("route", 18., theme.accent))
            .child(title)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.5))
                    .text_color(page.ink_muted)
                    .child(format!("{when}  ·  {}  ·  {}", plural(w.pages(), "page"), plural(w.map.lanes.len(), "tab"))),
            )
            .child(zoom)
            .child(reopen)
            .child(self.more_button(("map-more", 0), ("map-more", 0), MenuKind::Trail(id), &page, cx))
            .child(self.tip(close, "Back to the Page", None))
    }

    /// `strong`: the Space's colour, for the one thing to do here.
    fn map_button(&self, key: &'static str, glyph: &'static str, label: &'static str, strong: bool, theme: &Theme, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let (h, _) = self.touch((key, 0), true);
        let ink: Hsla = if strong { on_accent(theme) } else { surface_bg_solid() };
        let el = div()
            .id(key)
            .debug_selector(move || key.into())
            .flex_none()
            .h(px(30.))
            .px(px(11.))
            .flex()
            .items_center()
            .gap(px(7.))
            .rounded(r(8.))
            .text_size(px(12.5))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(ink)
            .bg(if strong { mix(theme.accent, gpui::black(), 0.12 * h) } else { fade(ink, 0.14 * h) })
            .child(icon(glyph, 14., ink))
            .child(label);
        self.wire(el, (key, 0), true, cx)
    }

    #[allow(clippy::too_many_arguments)]
    fn render_stop(&self, w: &Walked, i: usize, p: Place, plot: &Plot, lit: bool, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let s = &w.map.stops[i];
        let v = &w.trail.visits[s.visit];
        let (id, z) = (v.id, plot.zoom);
        let picked = self.trails.map.as_ref().is_some_and(|m| m.picked.contains(&id));
        let title = page_title(&v.title, &v.url);
        let read = s.mark == Mark::Read;
        let el = div()
            .id(("trail-stop", id as u64))
            .debug_selector(move || format!("trail-stop-{id}"))
            .absolute()
            .left(px(p.left))
            .top(px(p.y))
            .w(px(p.w))
            .h(px(p.h))
            .flex()
            .items_center()
            .cursor_pointer()
            .opacity(if lit { 1. } else { 0.28 });
        let side = |size: f32| self.site_icon(v, size, theme);
        let el = match (plot.small, s.mark) {
            (true, Mark::Read) => el.gap(px(8.)).child(side(16.)).child(
                div().min_w_0().truncate().text_size(px(11.5)).font_weight(gpui::FontWeight::SEMIBOLD).child(title),
            ),
            (true, _) => el.child(div().size(px(9.)).rounded(r(3.)).bg(if picked { theme.accent } else { mix(surface_muted(), theme.accent, 0.3) })),
            // The card is a child, so its border stays under the chip.
            (false, Mark::Read) => el.child(
                div()
                .size_full()
                .flex()
                .items_center()
                .px(px(7. * z))
                .gap(px(9. * z))
                .rounded(r(9. * z))
                .bg(crate::theme::surface::raised())
                .border_1()
                .border_color(if picked || self.trails.map.as_ref().is_some_and(|m| m.over == Some(i)) { theme.accent } else { crate::theme::surface::border().into() })
                .shadow(vec![shadow(Hsla { a: 0.10, ..surface_ink() }, 1., 4.)])
                .child(side(24. * z))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().truncate().text_size(px(12.5 * z)).line_height(px(16. * z)).font_weight(gpui::FontWeight::SEMIBOLD).child(title))
                        .child(cut_left(div()).text_size(px(11. * z)).line_height(px(14. * z)).text_color(surface_muted()).child(host_of(&v.url))),
                )
                .children(stayed(s.secs).map(|t| div().flex_none().text_size(px(11. * z)).text_color(surface_muted()).child(t))),
            ),
            (false, mark) => {
                let ring = mark == Mark::Ring;
                let text = if ring { format!("Back on {title}") } else { title };
                let dot = match ring {
                    true => div()
                        .size(px(12. * z))
                        .mx(px(5. * z))
                        .rounded(r(6. * z))
                        .border_2()
                        .border_color(theme.accent)
                        .bg(crate::theme::surface::raised())
                        .into_any_element(),
                    false => side(22. * z),
                };
                el.gap(px(7. * z)).child(dot).child(
                    div().min_w_0().truncate().text_size(px(12.5 * z)).text_color(if picked { theme.accent } else { surface_ink_mid() }).child(text),
                )
            }
        };
        let chips: Vec<(&'static str, String)> = s
            .files
            .iter()
            .map(|name| ("arrow-down-to-line", name.clone()))
            .chain(self.shelf.items.iter().filter(|item| item.visit == Some(id)).map(|item| ("layers", shelf::chip(item))))
            .collect();
        let chips = (read && !plot.small && !chips.is_empty()).then(|| {
            let more = chips.len().saturating_sub(1);
            let (glyph, text) = chips[0].clone();
            div()
                .absolute()
                .right(px(6. * z))
                .bottom(px(-12. * z))
                .max_w(px(130. * z))
                .h(px(19. * z))
                .px(px(7. * z))
                .flex()
                .items_center()
                .gap(px(5. * z))
                .rounded(r(6. * z))
                .border_1()
                .border_color(crate::theme::surface::border())
                .bg(crate::theme::surface::key())
                .text_size(px(10.5 * z))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(icon(glyph, 11. * z, theme.accent))
                .child(div().min_w_0().truncate().child(text))
                .when(more > 0, |d| d.child(format!("+{more}")))
        });
        let dragged = DraggedVisit { id, title: page_title(&v.title, &v.url), theme: *theme };
        let el = el
            .children(chips)
            // The empty space round a page begins a box; the page itself does not.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                let Some(map) = &mut this.trails.map else { return };
                if e.modifiers().shift {
                    match map.picked.iter().position(|p| *p == id) {
                        Some(at) => drop(map.picked.remove(at)),
                        None => map.picked.push(id),
                    }
                    return cx.notify();
                }
                this.open_visit(id, e.modifiers().secondary(), window, cx)
            }))
            .on_drag(dragged, |d: &DraggedVisit, _, _, cx| cx.new(|_| d.clone()));
        self.with_menu(el, ("trail-stop", id as u64), MenuKind::Visit(id), cx).into_any_element()
    }

    pub(crate) fn site_icon(&self, v: &Visit, size: f32, theme: &Theme) -> AnyElement {
        let inner = match self.favicons.get(&v.icon).cloned() {
            Some(image) => img(image).size(px(size * 0.7)).rounded(r(3.)).into_any_element(),
            None => icon("globe", size * 0.6, theme.accent).into_any_element(),
        };
        div()
            .size(px(size))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(r(size * 0.27))
            .bg(mix(crate::theme::surface::raised().into(), theme.accent, 0.12))
            .child(inner)
            .into_any_element()
    }

    fn render_page_card(&self, w: &Walked, i: usize, at: Place, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let s = &w.map.stops[i];
        let v = &w.trail.visits[s.visit];
        let id = v.id;
        let from = v.from.and_then(|f| w.trail.visits.iter().find(|o| o.id == f));
        let from = match (from, v.how) {
            (_, How::Return) => "Another tab".into(),
            (Some(from), How::Link) => page_title(&from.title, &from.url),
            _ => "Typed or picked".into(),
        };
        let before = self
            .trails
            .list
            .iter()
            .flat_map(|w| &w.trail.visits)
            .filter(|o| o.at < v.at && o.url == v.url && matches!(o.how, How::Link | How::Jump))
            .max_by_key(|o| o.at);
        let stay = match stayed(s.secs) {
            Some(t) => format!("{t}, from {}", clock(v.at)),
            None => format!("A moment, at {}", clock(v.at)),
        };
        let row = |label: &'static str, value: String| {
            div()
                .flex_none()
                .flex()
                .gap(px(12.))
                .text_size(px(11.5))
                .line_height(px(18.))
                .child(div().flex_1().text_color(surface_muted()).child(label))
                .child(div().max_w(px(150.)).truncate().font_weight(gpui::FontWeight::SEMIBOLD).child(value))
        };
        let page = self.surface_theme(theme);
        let small = |key: &'static str, glyph: &'static str, tip: &'static str, cx: &mut Context<Self>| {
            self.tip(self.pressable((key, 0), Look::Icon(glyph), true, &page, cx).size(px(30.)).bg(crate::theme::surface::key()), tip, None)
        };
        let shelve = small("map-card-shelve", "layers", "Put on Shelf", cx).on_click(cx.listener(move |this, _, _, cx| this.shelve_visits(&[id], cx)));
        let forget = small("map-card-forget", "trash-2", "Forget Page", cx).on_click(cx.listener(move |this, _, _, cx| {
            if let Some(map) = &mut this.trails.map {
                (map.over, map.card) = (None, false);
            }
            this.forget_visits(&[id], cx)
        }));
        let open = self
            .map_button("map-card-open", "arrow-right", "Open", true, theme, cx)
            .flex_1()
            .justify_center()
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| this.open_visit(id, e.modifiers().secondary(), window, cx)));
        let card = div()
            .id("map-card")
            .debug_selector(|| "map-card".into())
            .occlude()
            .absolute()
            .left(px(at.left))
            .top(px(at.y))
            .w(px(CARD_W))
            .h(px(CARD_H))
            .p(px(13.))
            .flex()
            .flex_col()
            .gap(px(4.))
            .rounded(r(11.))
            .bg(crate::theme::surface::raised())
            .border_1()
            .border_color(crate::theme::surface::border())
            .shadow(vec![shadow(gpui::rgba(0x18122C29).into(), 8., 24.)])
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_move(cx.listener(|this, e: &gpui::MouseMoveEvent, _, cx| this.on_map_move(e, cx)))
            .child(div().flex_none().truncate().text_size(px(13.)).line_height(px(17.)).font_weight(gpui::FontWeight::BOLD).child(page_title(&v.title, &v.url)))
            .child(cut_left(div()).flex_none().text_size(px(11.5)).line_height(px(15.)).text_color(surface_muted()).child(host_of(&v.url)))
            .child(row("Came from", from))
            .child(row("Stayed", stay))
            .child(row("Seen before", before.map_or("No".into(), |o| format!("{} {}", day(now() as i64, o.at), clock(o.at)))))
            .child(div().flex_1())
            .child(div().flex_none().flex().gap(px(6.)).child(open).child(shelve).child(forget));
        crate::browser::appear(card, ("map-card-in", id as u64), 120, 0.)
    }

    /// The bar for the pages picked.
    fn render_picked(&self, w: &Walked, map: &OpenMap, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let picked = map.picked.clone();
        let name = trail_title(&w.trail);
        let (group, links, shelved, gone) = (picked.clone(), picked.clone(), picked.clone(), picked.clone());
        let open = self
            .map_button("map-open-group", "folder-open", "Open as group", true, theme, cx)
            .on_click(cx.listener(move |this, _, window, cx| this.open_group(&group, &name, window, cx)));
        let copy = self.map_button("map-copy", "link", "Copy links", false, theme, cx).on_click(cx.listener(move |this, _, _, cx| this.copy_visits(&links, cx)));
        let shelve =
            self.map_button("map-shelve", "layers", "Put on Shelf", false, theme, cx).on_click(cx.listener(move |this, _, _, cx| this.shelve_visits(&shelved, cx)));
        let forget = self.map_button("map-forget", "trash-2", "Forget", false, theme, cx).on_click(cx.listener(move |this, _, _, cx| {
            if let Some(map) = &mut this.trails.map {
                map.picked.clear();
            }
            this.forget_visits(&gone, cx)
        }));
        div().absolute().bottom(px(22.)).left_0().w_full().flex().justify_center().child(
            div()
                .id("map-picked")
                .debug_selector(|| "map-picked".into())
                .occlude()
                .p(px(6.))
                .pl(px(14.))
                .flex()
                .items_center()
                .gap(px(4.))
                .rounded(r(12.))
                .bg(Hsla { a: 1., ..surface_ink() })
                .shadow(vec![shadow(gpui::rgba(0x18122C40).into(), 8., 24.)])
                .child(
                    div()
                        .mr(px(8.))
                        .text_size(px(12.5))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(surface_bg_solid())
                        .child(plural(picked.len(), "page")),
                )
                .children([open, copy, shelve, forget]),
        )
    }

    /// The Space's colours for controls that sit on a page's card, not on its glass.
    fn surface_theme(&self, theme: &Theme) -> Theme {
        use crate::theme::surface;
        Theme {
            ink: surface::ink().into(),
            ink_muted: surface::muted().into(),
            ink_faint: surface::muted().into(),
            glass: surface::key().into(),
            glass_strong: surface::raised().into(),
            hover: surface::key().into(),
            divider: surface::line().into(),
            ..*theme
        }
    }
}

impl Walked {
    /// The pages on the map, returns to them left out.
    fn page_ids(&self) -> Vec<i64> {
        self.map.stops.iter().filter(|s| s.mark != Mark::Ring).map(|s| self.trail.visits[s.visit].id).collect()
    }
}

/// The page card's place: under the page, or over it where there is no room.
fn card_at(plot: &Plot, i: usize, map: &OpenMap) -> Place {
    let p = plot.places[i];
    let view = map.scroll.bounds().size;
    let offset = map.scroll.offset();
    let (right, bottom) = (f32::from(view.width - offset.x), f32::from(view.height - offset.y));
    // Touching the page, so the pointer can cross onto it.
    let y = if p.bottom() + CARD_H + 8. > bottom && p.y - CARD_H > 0. { p.y - CARD_H } else { p.bottom() };
    let left = p.left.min(right - CARD_W - 12.).max(-f32::from(offset.x) + 4.);
    Place { x: p.x, y, h: CARD_H, left, w: CARD_W }
}

/// The tabs' thin lines, the way you went, and where you are.
fn lines(map: &baa_model::Map, plot: &Plot, open: &[bool], way: Option<Vec<usize>>, (top, bottom): (f32, f32), theme: &Theme) -> impl IntoElement {
    let accent = theme.accent;
    let (wide, turn) = if plot.small { (1.5, 3.) } else { (2.5 * plot.zoom, 9. * plot.zoom) };
    let dim = if way.is_some() { 0.25 } else { 1. };
    let thin = fade(surface_muted(), 0.45 * dim);
    let mut lanes = Vec::new();
    for (i, lane) in map.lanes.iter().enumerate() {
        let last = map.stops.iter().rposition(|s| s.lane == i).unwrap_or(lane.first);
        let (to, tick) = match (lane.closed, open[i]) {
            (Some(at), _) => (plot.places[at.max(last)].bottom() + plot.gap * 0.7, true),
            (None, true) => (plot.size.1, false),
            (None, false) => (plot.places[last].bottom() + plot.gap * 0.7, true),
        };
        lanes.push((plot.lane0 + plot.pitch * i as f32, plot.places[lane.first].y, to, tick));
    }
    // (from, to, where it crosses over, colour)
    let mut steps: Vec<((f32, f32), (f32, f32), f32, Hsla)> = Vec::new();
    let cross = |to: usize| plot.places[to].y - plot.gap / 2.;
    for i in 1..map.stops.len() {
        let (a, b) = (plot.places[i - 1], plot.places[i]);
        if b.bottom() >= top && a.y <= bottom {
            let color = fade(accent, if map.stops[i].followed { dim } else { 0.4 * dim });
            steps.push(((a.x, a.bottom()), (b.x, b.y), cross(i), color));
        }
    }
    if let Some(last) = plot.places.last() {
        steps.push(((last.x, last.bottom()), plot.end, last.bottom() + plot.gap / 2., fade(accent, dim)));
    }
    for pair in way.iter().flat_map(|way| way.windows(2)) {
        let (a, b) = (plot.places[pair[0]], plot.places[pair[1]]);
        steps.push(((a.x, a.bottom()), (b.x, b.y), cross(pair[1]), accent));
    }
    // A straight run behind a gap in time.
    let rules: Vec<f32> = match plot.small {
        true => Vec::new(),
        false => map.stops.iter().zip(&plot.places).filter(|(s, _)| s.away.is_some()).map(|(_, p)| p.y - 34. * plot.zoom).collect(),
    };
    let (end, width) = (plot.end, plot.size.0);
    gpui::canvas(|_, _, _| {}, move |b: Bounds<Pixels>, _, window, _| {
        let (ox, oy) = (f32::from(b.left()), f32::from(b.top()));
        let on = |x: f32, y: f32| point(px(ox + x), px(oy + y));
        for y in rules {
            stroke(window, 1., fade(thin, 0.6), |p| {
                p.move_to(on(96., y));
                p.line_to(on(width, y));
            });
        }
        for (x, from, to, tick) in lanes {
            let (from, to) = (from.max(top), to.min(bottom.max(top)));
            if to > from {
                stroke(window, 1.5, thin, |p| {
                    p.move_to(on(x, from));
                    p.line_to(on(x, to));
                    if tick {
                        p.move_to(on(x - 5., to));
                        p.line_to(on(x + 5., to));
                    }
                });
            }
        }
        for (a, to, mid, color) in steps {
            stroke(window, wide, color, |p| route(p, (ox + a.0, oy + a.1), (ox + to.0, oy + to.1), oy + mid, corner(turn)));
        }
        let dot = Bounds::centered_at(on(end.0, end.1), gpui::size(px(12.), px(12.)));
        window.paint_quad(gpui::fill(dot, fade(accent, dim)).corner_radii(px(corner(6.))));
    })
    .absolute()
    .size_full()
}

fn line() -> gpui::Div {
    div().flex_none().h(px(1.)).bg(crate::theme::surface::line())
}

fn surface_ink() -> Hsla {
    crate::theme::surface::ink().into()
}

fn surface_muted() -> Hsla {
    crate::theme::surface::muted().into()
}

fn surface_ink_mid() -> Hsla {
    mix(surface_muted(), surface_ink(), 0.55)
}

fn surface_bg_solid() -> Hsla {
    Hsla { a: 1., ..crate::theme::surface::bg().into() }
}

fn on_accent(theme: &Theme) -> Hsla {
    let white = gpui::Rgba::from(gpui::white());
    let dark = gpui::rgb(0x17151D);
    let accent = gpui::Rgba::from(theme.accent);
    if crate::theme::contrast(white, accent) >= crate::theme::contrast(dark, accent) { white.into() } else { dark.into() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use baa_model::{Lane, Map, Stop};

    fn map(lanes: &[usize]) -> Map {
        let stop = |lane: usize| Stop { visit: 0, lane, aside: false, mark: Mark::Read, followed: true, away: None, secs: 60, files: Vec::new() };
        Map {
            lanes: (0..=lanes.iter().copied().max().unwrap()).map(|i| Lane { tab: TabId(i as u64), first: lanes.iter().position(|l| *l == i).unwrap(), closed: None }).collect(),
            stops: lanes.iter().map(|l| stop(*l)).collect(),
            here: lanes.len() - 1,
            until: 0,
        }
    }

    #[test]
    fn stops_never_overlap_and_fit_shows_them_all() {
        let m = map(&[0, 1, 0, 2, 2, 3]);
        for z in [0.2, 0.59, 0.6, 1., 1.5] {
            let p = plot(&m, z);
            assert!(p.places.windows(2).all(|w| w[1].y > w[0].bottom()), "at {z}");
            assert!(p.end.1 > p.places.last().unwrap().bottom());
        }
        assert_eq!(fit(&m, 2000., 2000.), 1., "never larger than life");
        let z = fit(&m, 500., 400.);
        let size = plot(&m, z).size;
        assert!(z < 1. && size.0 <= 500. && size.1 <= 400., "{z} {size:?}");
    }

    #[test]
    fn a_box_takes_what_it_touches() {
        let p = plot(&map(&[0, 1]), 1.);
        let (a, b) = (p.places[0], p.places[1]);
        assert!(a.meets(((a.left - 5., a.y - 5.), (a.left + 5., a.y + 5.))) && !b.meets(((a.left - 5., a.y - 5.), (a.left + 5., a.y + 5.))));
        assert!(a.meets(((b.left + 5., b.y + 5.), (a.left + 5., a.y + 5.))), "dragged up and to the left too");
    }
}
