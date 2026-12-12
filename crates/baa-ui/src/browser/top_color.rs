//! The bar on the page's card takes the colour along the page's top edge (PLAN-dia.md §2.14,
//! Phase 11). A script in the page works the colour out and answers when it changes, so the
//! answer is the page's to give: it is a colour and nothing else, never stored or logged, and
//! only the bar's fill, inks and hairline are made from it.

use super::*;
use crate::theme::{bar_inks, BarInks};
use gpui::App;
use std::time::Duration;

/// Long enough to read as the bar easing to the page, not blinking at it (Dia's is 120 ms, and
/// on a page whose top edge changes as it scrolls that drew the eye).
const FADE: Duration = Duration::from_millis(350);
/// A page cannot strobe the bar: at most one colour is taken this often.
const TAKE_EVERY: Duration = Duration::from_millis(100);

/// Called with the last answer (or `null`); resolves with `[r, g, b]` or `null` once the colour
/// along the top edge differs from it, or after a few seconds whatever it is. The colour is
/// what sits under a few points along y = 1, composited front to back by background colour
/// until opaque, through to the canvas; an image on the way, or points that disagree, is none.
/// Where that cannot be told, the colour the bar has stays: a picture scrolling past the top
/// edge must not blink the bar. It looks again once the page has been still for 150 ms, and
/// every half second while it keeps moving.
pub(crate) const SCRIPT: &str = r#"(prev) => new Promise((resolve) => {
  const parse = (s) => {
    const m = /^rgba?\(([\d.]+),\s*([\d.]+),\s*([\d.]+)(?:,\s*([\d.]+))?\)$/.exec(s);
    return m && [+m[1], +m[2], +m[3], m[4] === undefined ? 1 : +m[4]];
  };
  const media = /^(IMG|VIDEO|CANVAS|IFRAME|EMBED|OBJECT|PICTURE|svg)$/;
  const canvas = () => {
    const root = document.documentElement, body = document.body;
    for (const el of [root, body]) {
      if (!el) continue;
      const s = getComputedStyle(el);
      if (s.backgroundImage !== 'none') return undefined;
      const c = parse(s.backgroundColor);
      if (!c) return undefined;
      if (c[3] > 0) return c;
    }
    return null;
  };
  const base = () => {
    const css = getComputedStyle(document.documentElement).colorScheme || 'normal';
    const meta = document.querySelector('meta[name="color-scheme"]');
    const scheme = css !== 'normal' ? css : (meta ? meta.content : '');
    const dark = scheme.includes('dark') && (!scheme.includes('light') || matchMedia('(prefers-color-scheme: dark)').matches);
    return dark ? [18, 18, 18] : [255, 255, 255];
  };
  const at = (x) => {
    let r = 0, g = 0, b = 0, a = 0;
    const add = (c) => {
      const k = (1 - a) * c[3];
      r += k * c[0]; g += k * c[1]; b += k * c[2]; a += k;
    };
    for (const el of document.elementsFromPoint(x, 1)) {
      if (el === document.documentElement || el === document.body) continue;
      if (media.test(el.tagName)) return undefined;
      const s = getComputedStyle(el);
      if (s.backgroundImage !== 'none') return undefined;
      const c = parse(s.backgroundColor);
      if (!c) return undefined;
      if (c[3] > 0) add(c);
      if (a > 0.999) break;
    }
    if (a <= 0.999) {
      const c = canvas();
      if (c === undefined) return undefined;
      if (c) add(c);
      if (a <= 0.999) add([...base(), 1]);
    }
    return [Math.round(r), Math.round(g), Math.round(b)];
  };
  const read = () => {
    let colour = null;
    for (const f of [0.2, 0.5, 0.8]) {
      const c = at(Math.floor(innerWidth * f));
      if (!c) return null;
      if (colour && c.some((v, i) => v !== colour[i])) return null;
      colour = c;
    }
    return colour;
  };
  // What cannot be told keeps the colour the bar already has.
  const seen = () => read() || prev;
  let done = false, pending = 0, first = 0;
  const mo = new MutationObserver(() => wake());
  const mq = matchMedia('(prefers-color-scheme: dark)');
  const finish = (c) => {
    if (done) return;
    done = true;
    clearTimeout(timer);
    clearTimeout(pending);
    mo.disconnect();
    removeEventListener('scroll', wake, true);
    removeEventListener('resize', wake);
    mq.removeEventListener('change', wake);
    resolve(c);
  };
  const check = () => {
    const c = seen();
    if (JSON.stringify(c) !== JSON.stringify(prev)) finish(c);
  };
  const wake = () => {
    if (done) return;
    const now = performance.now();
    first = first || now;
    clearTimeout(pending);
    pending = setTimeout(() => { first = 0; check(); }, Math.max(0, Math.min(150, first + 500 - now)));
  };
  const timer = setTimeout(() => finish(seen()), 3000);
  addEventListener('scroll', wake, { capture: true, passive: true });
  addEventListener('resize', wake);
  mq.addEventListener('change', wake);
  mo.observe(document.documentElement, { attributes: true, childList: true, subtree: true });
  check();
})"#;

#[derive(Default)]
pub(crate) struct TopColor {
    /// Bumped by every question; an answer to an older one is dropped.
    generation: u64,
    /// The page asked about: its tab, URL and committed origin.
    watching: Option<(TabId, String, String)>,
    /// The page's last answer, passed back so the next question waits for a change.
    reported: Option<[u8; 3]>,
    /// The colour the bar is on its way to, or has; `None` is the Space's glass.
    pub(crate) shown: Option<[u8; 3]>,
    /// What was drawn when `shown` was taken, a colour and how much of it: a change that comes
    /// mid-fade starts from there, so nothing jumps.
    from: (Rgba, f32),
    since: Option<Instant>,
    /// A newer colour waiting for the 100 ms gate.
    held: Option<Option<[u8; 3]>>,
}

#[derive(Clone, Copy)]
pub(crate) struct Bar {
    pub fill: Hsla,
    pub rule: Hsla,
    pub theme: Theme,
}

/// Exactly three integers 0–255; anything else a page answers is no colour.
pub(crate) fn parse_colour(value: &serde_json::Value) -> Option<[u8; 3]> {
    let parts = value.as_array().filter(|a| a.len() == 3)?;
    let mut out = [0u8; 3];
    for (o, v) in out.iter_mut().zip(parts) {
        *o = u8::try_from(v.as_u64()?).ok()?;
    }
    Some(out)
}

fn rgb_of([r, g, b]: [u8; 3]) -> Rgba {
    Rgba { r: r as f32 / 255., g: g as f32 / 255., b: b as f32 / 255., a: 1. }
}

fn toward(theme: &Theme, inks: BarInks, k: f32) -> Theme {
    Theme {
        ink: mix(theme.ink, inks.ink, k),
        ink_muted: mix(theme.ink_muted, inks.dim, k),
        ink_faint: mix(theme.ink_faint, inks.dim, k),
        hover: mix(theme.hover, inks.hover, k),
        divider: mix(theme.divider, inks.rule, k),
        ..*theme
    }
}

impl TopColor {
    fn bar(&self, theme: &Theme, now: Instant, reduce: bool) -> Option<Bar> {
        let (colour, k) = self.drawn(now, reduce);
        if self.shown.is_none() && k <= 0. {
            return None;
        }
        let inks = bar_inks(colour);
        Some(Bar { fill: fade(colour.into(), k), rule: fade(inks.rule, k), theme: toward(theme, inks, k) })
    }

    /// The colour drawn at `now` and how much of it (0 is the glass), eased from `from`.
    fn drawn(&self, now: Instant, reduce: bool) -> (Rgba, f32) {
        let t = match self.since {
            Some(since) if !reduce => (now.saturating_duration_since(since).as_secs_f32() / FADE.as_secs_f32()).min(1.),
            _ => 1.,
        };
        let t = t * t * (3. - 2. * t);
        let (from, was) = self.from;
        let (to, is) = self.shown.map_or((from, 0.), |c| (rgb_of(c), 1.));
        // Out of the glass there is no colour to come from: the new one fades in as itself.
        let colour = if was > 0. { lerp(from, to, t) } else { to };
        (colour, was + (is - was) * t)
    }

    fn fading(&self, now: Instant) -> bool {
        self.since.is_some_and(|since| now < since + FADE)
    }
}

fn lerp(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let l = |x: f32, y: f32| x + (y - x) * t;
    Rgba { r: l(a.r, b.r), g: l(a.g, b.g), b: l(a.b, b.b), a: 1. }
}

impl<H: WebHost> Browser<H> {
    fn colour_source(&self, cx: &App) -> Option<(TabId, String, String)> {
        if !self.settings.page_colors || crate::theme::ascii() {
            return None;
        }
        let tab = self.front()?.tab()?;
        let page = self.pages.get(&tab)?.0.read(cx);
        let url = page.url();
        let web = url::Url::parse(&url).is_ok_and(|u| matches!(u.scheme(), "http" | "https"));
        if !web {
            return None;
        }
        Some((tab, url, page.committed_origin()?))
    }

    pub(super) fn sync_top_color(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let source = self.colour_source(cx);
        if source != self.top_color.watching {
            let same_tab = matches!((&source, &self.top_color.watching), (Some(a), Some(b)) if a.0 == b.0);
            self.top_color.watching = source;
            self.top_color.reported = None;
            // A URL change keeps the colour until the page says otherwise; another page starts from none.
            if !same_tab {
                self.take_colour(None, cx);
            }
            self.ask_top_color(cx);
        }
        if self.top_color.fading(cx.background_executor().now()) {
            window.request_animation_frame();
        }
    }

    /// The front page finished loading: what is on its top edge now may be new.
    pub(super) fn top_color_load_ended(&mut self, tab: TabId, cx: &mut Context<Self>) {
        if self.top_color.watching.as_ref().is_some_and(|w| w.0 == tab) {
            self.ask_top_color(cx);
        }
    }

    fn ask_top_color(&mut self, cx: &mut Context<Self>) {
        self.top_color.generation += 1;
        let Some(page) = self.top_color.watching.as_ref().and_then(|w| self.pages.get(&w.0)).map(|(p, _)| p) else { return };
        let generation = self.top_color.generation;
        let prev = self.top_color.reported.map_or("null".into(), |[r, g, b]| format!("[{r},{g},{b}]"));
        let this = cx.entity().downgrade();
        page.read(cx).eval_value(
            &format!("({SCRIPT})({prev})"),
            Box::new(move |answer, cx| {
                this.update(cx, |b, cx| b.on_top_color(generation, answer, cx)).ok();
            }),
        );
    }

    /// A failed question (the document went) is not asked again until the page changes or
    /// finishes loading.
    fn on_top_color(&mut self, generation: u64, answer: Result<serde_json::Value, String>, cx: &mut Context<Self>) {
        if generation != self.top_color.generation {
            return;
        }
        let Ok(value) = answer else { return };
        let colour = parse_colour(&value);
        self.top_color.reported = colour;
        self.take_colour(colour, cx);
        // A page can answer at once every time; it is asked as often as its colour is taken.
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TAKE_EVERY).await;
            this.update(cx, |b, cx| {
                if b.top_color.generation == generation {
                    b.ask_top_color(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn take_colour(&mut self, colour: Option<[u8; 3]>, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let t = &mut self.top_color;
        if colour == t.shown {
            t.held = None;
            return;
        }
        if let Some(open) = t.since.map(|since| since + TAKE_EVERY).filter(|open| now < *open) {
            if t.held.replace(colour).is_none() {
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(open - now).await;
                    this.update(cx, |b, cx| {
                        if let Some(colour) = b.top_color.held.take() {
                            b.take_colour(colour, cx);
                        }
                    })
                    .ok();
                })
                .detach();
            }
            return;
        }
        t.held = None;
        t.from = t.drawn(now, cx.reduce_motion());
        t.shown = colour;
        t.since = Some(now);
        cx.notify();
    }

    /// The bar as the page's colour has it now; `None` is the Space's glass.
    pub(crate) fn page_bar(&self, theme: &Theme, cx: &App) -> Option<Bar> {
        self.top_color.bar(theme, cx.background_executor().now(), cx.reduce_motion())
    }
}
