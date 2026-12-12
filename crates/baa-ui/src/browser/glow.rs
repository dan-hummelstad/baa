//! The loading glow along the address field's bottom edge (PLAN-dia.md §2.15, Phase 10).

use super::*;
use crate::theme::{from_oklch, to_oklch};
use gpui::{fill, App, Bounds, ContentMask};
use header::FIELD_RADIUS;
use std::time::Duration;

/// The loading glow's clock (PLAN-dia.md §2.15): when the front page's load began, and when
/// it ended, if it has.
pub(crate) struct Glow {
    tab: TabId,
    start: Instant,
    end: Option<Instant>,
}

/// The glow at one moment: how far the line has come (0–1), its strength as it fades, and
/// where the shine's centre is, while one crosses (−0.3 to 1.3 of the field).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GlowFrame {
    pub progress: f32,
    pub alpha: f32,
    pub shine: Option<f32>,
}

const SWEEP: Duration = Duration::from_millis(200);
const FADE: Duration = Duration::from_millis(350);
const SHINE_AT: f32 = 0.45;
const SHINE_TRAVEL: f32 = 0.55;
const SHINE_EVERY: f32 = 1.5;

impl Glow {
    pub(crate) fn frame(&self, now: Instant, reduce: bool) -> GlowFrame {
        let t = now.saturating_duration_since(self.start).as_secs_f32();
        let fading = self.end.map_or(0., |end| now.saturating_duration_since(end).as_secs_f32() / FADE.as_secs_f32());
        let shine = t - SHINE_AT;
        let cycle = shine.rem_euclid(SHINE_EVERY);
        GlowFrame {
            progress: if reduce { 1. } else { 1. - (1. - (t / SWEEP.as_secs_f32()).min(1.)).powi(4) },
            alpha: (1. - fading).clamp(0., 1.),
            shine: (!reduce && shine >= 0. && cycle < SHINE_TRAVEL).then(|| -0.3 + 1.6 * cycle / SHINE_TRAVEL),
        }
    }
}

/// Dia's loading shader from quads: each 1 px row of the field is a left-to-right gradient
/// carrying the shader's tail, at the alpha its fall-off gives that height
/// (0.15 · (0.45 · height / above)^0.6), cut short where the field's corners round off; the
/// shine is a white band over the rows.
// ponytail: quads standing in for Dia's fragment shader; a shader if gpui gains one.
fn paint_glow(b: Bounds<Pixels>, f: GlowFrame, primary: Hsla, secondary: Hsla, window: &mut Window) {
    let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
    let head = f.progress * w;
    if head < 0.5 || f.alpha <= 0. {
        return;
    }
    let left = mix(primary, secondary, f.progress);
    let right = mix(left, primary, f.progress);
    let tail = |x: f32| (1. - f.progress + x).clamp(0., 1.);
    let white: Hsla = gpui::white();
    for i in 0..h.floor() as usize {
        let above = i as f32 + 0.5;
        let a = f.alpha * (0.15 * (0.45 * h / above).powf(0.6)).min(1.);
        let edge = above.min(h - above);
        let inset = if edge < FIELD_RADIUS { FIELD_RADIUS - (FIELD_RADIUS.powi(2) - (FIELD_RADIUS - edge).powi(2)).sqrt() } else { 0. };
        let (x0, x1) = (inset, head.min(w - inset));
        if x1 <= x0 {
            continue;
        }
        let row = Bounds::new(point(b.left() + px(x0), b.bottom() - px(i as f32 + 1.)), gpui::size(px(x1 - x0), px(1.)));
        let stop = |c: Hsla, alpha: f32, at: f32| linear_color_stop(fade(c, alpha), at);
        window.paint_quad(fill(row, linear_gradient(90., stop(left, a * tail(0.), 0.), stop(right, a, 1.))));
        if let Some(c) = f.shine {
            let (mid, half, s) = (c * w, 0.3 * w, 0.4 * a * tail(c));
            let band = |x: f32| Bounds::new(point(b.left() + px(x), row.top()), gpui::size(px(half), px(1.)));
            window.with_content_mask(Some(ContentMask { bounds: row }), |window| {
                window.paint_quad(fill(band(mid - half), linear_gradient(90., stop(white, 0., 0.), stop(white, s, 1.))));
                window.paint_quad(fill(band(mid), linear_gradient(90., stop(white, s, 0.), stop(white, 0., 1.))));
            });
        }
    }
}

impl<H: WebHost> Browser<H> {
    /// Starts the glow as the front page starts loading, lets it finish its sweep and fade
    /// once it stops, and asks for frames while it shows.
    pub(super) fn tick_glow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let tab = self.active_tab();
        let loading = self.active_page().is_some_and(|p| p.read(cx).is_loading());
        let running = self.glow.as_ref().is_some_and(|g| Some(g.tab) == tab && g.end.is_none());
        self.glow = match (self.glow.take(), loading) {
            (Some(g), true) if running => Some(g),
            (_, true) => tab.map(|tab| Glow { tab, start: now, end: None }),
            // Under Reduce Motion the line goes with the load.
            (Some(g), false) if Some(g.tab) == tab && !cx.reduce_motion() => {
                let end = g.end.unwrap_or(now.max(g.start + SWEEP));
                (now < end + FADE).then_some(Glow { end: Some(end), ..g })
            }
            _ => None,
        };
        if self.glow.is_some() {
            window.request_animation_frame();
        }
    }

    pub(crate) fn glow_frame(&self, cx: &App) -> Option<GlowFrame> {
        Some(self.glow.as_ref()?.frame(cx.background_executor().now(), cx.reduce_motion()))
    }

    /// The loading glow along the field's bottom edge, in the Space's accent; ASCII Chrome
    /// fills the bottom rule with ━ and runs one ╸ along it.
    pub(super) fn render_glow(&self, theme: &Theme, cx: &App) -> Option<gpui::Div> {
        let f = self.glow_frame(cx)?;
        let layer = div().debug_selector(|| "address-glow".into()).absolute().inset_0();
        if crate::theme::ascii() {
            let line = |d: gpui::Div| d.absolute().bottom(px(-9.)).h(px(16.)).overflow_hidden().whitespace_nowrap();
            let shine = f.shine.filter(|c| (0. ..f.progress).contains(c)).map(|c| line(div().left(relative(c))).text_color(theme.ink).child("╸"));
            return Some(layer.opacity(f.alpha).child(line(div().left_0().w(relative(f.progress))).text_color(theme.accent).child("━".repeat(240))).children(shine));
        }
        let [l, c, h] = to_oklch(theme.accent.to_rgb());
        let (primary, secondary) = (theme.accent, Hsla::from(from_oklch([l * 0.72, c, h])));
        Some(layer.child(gpui::canvas(|_, _, _| {}, move |bounds, _, window, _| paint_glow(bounds, f, primary, secondary, window)).size_full()))
    }
}
