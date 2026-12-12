//! Space theme (PLAN.md §3 "theme tints the whole window chrome"): a two- or
//! three-stop gradient per Space, and every chrome colour derived from it, so a Space
//! switch crossfades two colours (§10). Values follow the pen.dev mocks.

use std::cell::Cell;

use gpui::{hsla, px, Hsla, Pixels, Rgba};

// Per thread, not per process: the app draws only on the main thread, where every window
// shares the setting, while each gpui test draws on its own thread and must not see
// another test's look mid-layout.
thread_local! {
    static ASCII: Cell<bool> = const { Cell::new(false) };
    static DARK: Cell<bool> = const { Cell::new(false) };
}

/// ASCII Chrome (pen.dev "1. ASCII Chrome"): monospace, navy, box rules.
pub fn ascii() -> bool {
    ASCII.get()
}

pub fn set_ascii(on: bool) {
    ASCII.set(on);
}

/// baa's own dark look (`Settings::appearance`, or the system's), for the surfaces.
pub fn dark() -> bool {
    DARK.get()
}

pub fn set_dark(on: bool) {
    DARK.set(on);
}

/// A corner radius; ASCII Chrome only rounds as much as a `╭` does.
pub fn r(v: f32) -> Pixels {
    px(if ascii() { v.min(3.) } else { v })
}

pub const MONO: &str = "JetBrains Mono";

/// ASCII Chrome's fixed colours (pen.dev "1. ASCII Chrome").
pub mod ascii {
    use gpui::{rgb, Rgba};
    /// Box-drawing frames around the page and overlays.
    pub fn frame() -> Rgba {
        rgb(0x2C3950)
    }
    /// Section rules and favourite boxes.
    pub fn rule() -> Rgba {
        rgb(0x1B2433)
    }
    /// "── LABEL ─────────" to the container's width.
    pub fn rule_label(label: &'static str, ink: gpui::Hsla) -> gpui::Div {
        use gpui::{div, prelude::*};
        // flex_none: in a scrolling column it would shrink and clip its own text.
        div()
            .flex()
            .flex_none()
            .items_center()
            .overflow_hidden()
            .whitespace_nowrap()
            .child(div().flex_none().text_color(ink).child(format!("── {label} ")))
            .child(div().flex_1().overflow_hidden().text_color(rule()).child("─".repeat(160)))
    }
    /// A box's outline. gpui paints a div's own border over its children, so a
    /// box with a title draws its outline as its first child instead.
    pub fn outline(radius: f32) -> gpui::Div {
        use gpui::{div, prelude::*};
        div().absolute().inset_0().border_1().border_color(frame()).rounded(super::r(radius))
    }
    /// A box's label sitting on its top edge: "╭─ LABEL ───╮". Add it last.
    pub fn box_title(label: &'static str, accent: gpui::Hsla) -> gpui::Div {
        use gpui::{div, prelude::*, px};
        div()
            .absolute()
            .top(px(-9.))
            .left(px(14.))
            .px(px(5.))
            .bg(super::surface::bg())
            .text_size(px(12.5))
            .text_color(accent)
            .child(label)
    }
}

#[derive(Clone, Copy)]
pub struct Theme {
    /// Window gradient, top and bottom, and a Space's optional middle stop.
    pub bg_top: Rgba,
    pub bg_bottom: Rgba,
    pub bg_mid: Option<Rgba>,
    /// Text and icons on the gradient, and its muted and faint variants.
    pub ink: Hsla,
    pub ink_muted: Hsla,
    pub ink_faint: Hsla,
    /// Translucent white fills: resting (URL bar, hover) and selected (active tab).
    pub glass: Hsla,
    pub glass_strong: Hsla,
    /// Hovered rows and buttons on the gradient.
    pub hover: Hsla,
    pub divider: Hsla,
    /// Saturated Space colour: command bar selection, focus rings.
    pub accent: Hsla,
}

/// Surfaces that sit on any Space: command bar, peek, menus, prompts, settings.
pub mod surface {
    use gpui::{rgba, Rgba};
    /// A colour as RRGGBBAA in the light, dark and ASCII looks.
    pub(crate) type Looks = [u32; 3];
    pub(crate) const BG: Looks = [0xFFFFFFF7, 0x1C1A22F7, 0x090C12FF];
    pub(crate) const INK: Looks = [0x17151DFF, 0xECEAF2FF, 0xC7D2E4FF];
    pub(crate) const MUTED: Looks = [0x8A8796FF, 0x9390A0FF, 0x7F8DA6FF];
    const ICON: Looks = [0x6E6A7AFF, 0xA8A5B4FF, 0x4C5A70FF];
    const LINE: Looks = [0xEFEDF3FF, 0x2B2833FF, 0x1B2433FF];
    const BORDER: Looks = [0x18122C29, 0xFFFFFF24, 0x2C3950FF];
    const KEY: Looks = [0xF3F2F6FF, 0x2B2833FF, 0x102535FF];
    pub(crate) const RAISED: Looks = [0xFFFFFFFF, 0x3D3947FF, 0x16334CFF];
    const SCRIM: Looks = [0x1814243D, 0x00000080, 0x04070CCC];
    pub(crate) const WARN: Looks = [0xC2410CFF, 0xFB923CFF, 0xFB923CFF];

    fn look(c: Looks) -> Rgba {
        rgba(c[if super::ascii() { 2 } else { super::dark() as usize }])
    }
    pub fn bg() -> Rgba {
        look(BG)
    }
    pub fn ink() -> Rgba {
        look(INK)
    }
    pub fn muted() -> Rgba {
        look(MUTED)
    }
    pub fn icon() -> Rgba {
        look(ICON)
    }
    pub fn line() -> Rgba {
        look(LINE)
    }
    pub fn border() -> Rgba {
        look(BORDER)
    }
    pub fn key() -> Rgba {
        look(KEY)
    }
    /// A raised segment or knob, and a text field.
    pub fn raised() -> Rgba {
        look(RAISED)
    }
    pub fn scrim() -> Rgba {
        look(SCRIM)
    }
    /// A security warning: an insecure connection, a risky download.
    pub fn warn() -> Rgba {
        look(WARN)
    }
}

/// A bottom stop below this lightness (OKLCH L) is a dark theme: it takes light ink.
const DEEP: f32 = 0.45;

impl Theme {
    pub fn from_gradient(top: Rgba, bottom: Rgba) -> Self {
        if ascii() {
            return Self::ascii(bottom);
        }
        let [l, c, h] = to_oklch(bottom);
        let dark = l < DEEP;
        let with_alpha = |c: Hsla, a: f32| Hsla { a, ..c };
        let ink = if dark {
            Hsla::from(from_oklch([0.96, 0.01, h]))
        } else {
            Hsla::from(from_oklch([0.22, c.min(0.04), h]))
        };
        let white = hsla(0., 0., 1., 1.);
        Self {
            bg_top: top,
            bg_bottom: bottom,
            bg_mid: None,
            ink,
            ink_muted: with_alpha(ink, 0.56),
            ink_faint: with_alpha(ink, 0.30),
            glass: with_alpha(white, if dark { 0.08 } else { 0.24 }),
            glass_strong: with_alpha(white, if dark { 0.15 } else { 0.91 }),
            hover: with_alpha(white, if dark { 0.10 } else { 0.45 }),
            divider: with_alpha(if dark { white } else { ink }, 0.12),
            accent: Hsla::from(from_oklch([if dark { 0.65 } else { 0.52 }, c.clamp(0.12, 0.2), h])),
        }
    }
}

impl Theme {
    /// This Space's accent on the surfaces' card (mail, popovers), so one control draws on glass
    /// or on paper. The card has one fill tone: resting, selected and hovered are all `key`,
    /// hover only part of the way, so a hovered row never reads as the selected one.
    pub fn paper(&self) -> Self {
        let c = |c: Rgba| Hsla::from(c);
        Self {
            ink: c(surface::ink()),
            ink_muted: c(surface::muted()),
            ink_faint: fade(c(surface::muted()), 0.6),
            glass: c(surface::key()),
            glass_strong: c(surface::key()),
            hover: fade(c(surface::key()), 0.6),
            divider: c(surface::line()),
            ..*self
        }
    }

    /// The Space's hue survives as the accent and a tint at the top of the navy.
    fn ascii(space: Rgba) -> Self {
        let [_, c, h] = to_oklch(space);
        let rgb = |hex: u32| Hsla::from(gpui::rgb(hex));
        Self {
            bg_top: from_oklch([0.31, 0.055, h]),
            bg_bottom: gpui::rgb(0x06080D),
            bg_mid: None,
            ink: rgb(0xC7D2E4),
            ink_muted: rgb(0x7F8DA6),
            ink_faint: rgb(0x4C5A70),
            glass: rgb(0x0E1D2B),
            glass_strong: rgb(0x102535),
            hover: rgb(0x0E1D2B),
            divider: rgb(0x1B2433),
            accent: Hsla::from(from_oklch([0.85, c.clamp(0.10, 0.15), h])),
        }
    }
}

/// A group's colours (PLAN-dia.md §5.2): its swatch's hue in the Space's lightness and
/// chroma band, so a red group is red in any Space and still belongs to it.
#[derive(Clone, Copy, Debug)]
pub struct GroupTint {
    /// The card's fill: a wash in a pale Space, a deep tint in a dark one.
    pub card: Hsla,
    /// The selected row in the card: the same hue, lighter.
    pub selected: Hsla,
    /// A closed group's title.
    pub title: Hsla,
}

/// The group colours after "None", in Dia's order: a name, an OKLCH hue, and the circle a
/// native menu can show beside the name.
// ponytail: emoji circles stand in for swatches drawn in the Space's band, and Unicode has
// no pink circle; a custom menu item view if the submenu reads badly.
pub const SWATCHES: [(&str, f32, &str); 7] = [
    ("Green", 150., "🟢"),
    ("Blue", 255., "🔵"),
    ("Purple", 305., "🟣"),
    ("Amber", 80., "🟡"),
    ("Pink", 350., "🩷"),
    ("Red", 25., "🔴"),
    ("Orange", 55., "🟠"),
];

/// Swatch `index` (1 to 7, as `Folder::color` holds it) in `theme`'s Space; `None` for
/// neutral or an index this build does not know.
pub fn group_tint(theme: &Theme, index: u8) -> Option<GroupTint> {
    let &(_, h, _) = SWATCHES.get(usize::from(index).checked_sub(1)?)?;
    let oklch = |l: f32, c: f32, a: f32| Hsla { a, ..Hsla::from(from_oklch([l, c, h])) };
    if ascii() {
        return Some(GroupTint { card: gpui::transparent_black(), selected: theme.glass_strong, title: oklch(0.82, 0.12, 1.) });
    }
    let [l, c, _] = to_oklch(theme.bg_bottom);
    let c = (c * 1.2).clamp(0.06, 0.12);
    Some(if theme.ink.l > 0.5 {
        let card = (l + 0.10).clamp(0.28, 0.40);
        GroupTint { card: oklch(card, c, 0.7), selected: oklch(card + 0.14, c, 0.85), title: oklch(0.84, 0.10, 1.) }
    } else {
        let card = (l + 0.06).clamp(0.82, 0.92);
        GroupTint { card: oklch(card, c, 0.75), selected: oklch((card + 0.06).min(0.97), c * 0.6, 0.95), title: oklch(0.32, 0.12, 1.) }
    })
}

/// A gradient as drawn: top, an optional middle, bottom.
pub type Stops = (Rgba, Option<Rgba>, Rgba);

/// A Space's gradient: stored stops in its mode (`Auto` is baa's own look, `dark`),
/// or for a Space from before gradients, a light-to-mid ramp of its one colour.
pub fn space_gradient(s: &baa_model::Space, dark: bool) -> Stops {
    let from = gpui::rgb(s.accent);
    let Some(to) = s.accent_to else {
        let [_, c, h] = to_oklch(from);
        return (from_oklch([0.88, (c * 0.5).min(0.06), h]), None, from_oklch([0.72, c.min(0.13), h]));
    };
    let to = gpui::rgb(to);
    let deep = match s.mode {
        // Colours already on baa's side of the ink's turn stay as picked, and so
        // does Incognito: its dark is how it is told apart, in either look.
        baa_model::ThemeMode::Auto if s.ephemeral || (to_oklch(to)[0] < DEEP) == dark => {
            return (from, s.accent_mid.map(gpui::rgb), to);
        }
        baa_model::ThemeMode::Auto => dark,
        mode => mode == baa_model::ThemeMode::Dark,
    };
    // The picker's lightness range, squeezed into a pale or a deep band so the
    // ink (chosen from the bottom stop) lands dark or light.
    let band = |c: Rgba| {
        let (lo, hi) = if deep { (0.16, 0.40) } else { (0.76, 0.96) };
        let [l, c, h] = to_oklch(c);
        from_oklch([lo + (hi - lo) * ((l - 0.30) / 0.65).clamp(0., 1.), c, h])
    };
    (band(from), s.accent_mid.map(|m| band(gpui::rgb(m))), band(to))
}

/// The middle colour of `s`, its own or halfway between the ends.
pub fn mid_of(s: Stops) -> Rgba {
    s.1.unwrap_or_else(|| lerp_oklch(s.0, s.2, 0.5))
}

pub fn lerp_oklch(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let t = t.clamp(0.0, 1.0);
    let (a_lch, b_lch) = (to_oklch(a), to_oklch(b));
    // Shortest way round the hue circle, so red→magenta does not pass green.
    let mut dh = b_lch[2] - a_lch[2];
    if dh > 180.0 {
        dh -= 360.0;
    } else if dh < -180.0 {
        dh += 360.0;
    }
    let mut out = from_oklch([
        a_lch[0] + (b_lch[0] - a_lch[0]) * t,
        a_lch[1] + (b_lch[1] - a_lch[1]) * t,
        (a_lch[2] + dh * t).rem_euclid(360.0),
    ]);
    out.a = a.a + (b.a - a.a) * t;
    out
}

/// sRGB → [L, C, h°] (Björn Ottosson's OKLab).
// Ottosson's published constants, kept verbatim so they can be checked against the source.
#[allow(clippy::excessive_precision)]
pub fn to_oklch(c: Rgba) -> [f32; 3] {
    let lin = |v: f32| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let (r, g, b) = (lin(c.r), lin(c.g), lin(c.b));
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    let ok_l = 0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s;
    let ok_a = 1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s;
    let ok_b = 0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s;
    [
        ok_l,
        ok_a.hypot(ok_b),
        ok_b.atan2(ok_a).to_degrees().rem_euclid(360.0),
    ]
}

#[allow(clippy::excessive_precision)]
pub fn from_oklch([ok_l, c, h]: [f32; 3]) -> Rgba {
    let (ok_a, ok_b) = (c * h.to_radians().cos(), c * h.to_radians().sin());
    let l = (ok_l + 0.3963377774 * ok_a + 0.2158037573 * ok_b).powi(3);
    let m = (ok_l - 0.1055613458 * ok_a - 0.0638541728 * ok_b).powi(3);
    let s = (ok_l - 0.0894841775 * ok_a - 1.2914855480 * ok_b).powi(3);
    let r = 4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s;
    let g = -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s;
    let b = -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s;
    let gamma = |v: f32| {
        let v = v.clamp(0.0, 1.0);
        if v <= 0.0031308 {
            v * 12.92
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        }
    };
    Rgba {
        r: gamma(r),
        g: gamma(g),
        b: gamma(b),
        a: 1.0,
    }
}

/// `c` with its alpha scaled by `t` (fading a hover tint in).
pub fn fade(c: Hsla, t: f32) -> Hsla {
    Hsla {
        a: c.a * t.clamp(0.0, 1.0),
        ..c
    }
}

/// Straight blend in RGB; a transparent end takes the other's colour so the
/// blend never passes through black.
pub fn mix(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let t = t.clamp(0.0, 1.0);
    let (mut x, mut y) = (a.to_rgb(), b.to_rgb());
    if x.a == 0.0 {
        x = Rgba { a: 0.0, ..y };
    }
    if y.a == 0.0 {
        y = Rgba { a: 0.0, ..x };
    }
    let l = |p: f32, q: f32| p + (q - p) * t;
    Rgba {
        r: l(x.r, y.r),
        g: l(x.g, y.g),
        b: l(x.b, y.b),
        a: l(x.a, y.a),
    }
    .into()
}

/// What is drawn on a bar its page has painted (PLAN-dia.md §2.14).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarInks {
    pub ink: Hsla,
    pub dim: Hsla,
    /// The hairline between the bar and the page.
    pub rule: Hsla,
    /// The address field's fill under the pointer.
    pub hover: Hsla,
}

/// Inks for a bar painted `colour`: dark or light, whichever contrasts more with it, at Dia's
/// strengths and stronger where those fall short of 4.5 to 1 for the text and 3 to 1 for the
/// dim text (§5.8: the host must stay readable on any colour a page picks). All opaque.
pub fn bar_inks(colour: Rgba) -> BarInks {
    let c = Rgba { a: 1., ..colour };
    let (white, black) = (gpui::rgb(0xFFFFFF), gpui::rgb(0x000000));
    let light = contrast(c, white) > contrast(c, black);
    let toward = if light { white } else { black };
    let over = |a: f32| Rgba { r: c.r + (toward.r - c.r) * a, g: c.g + (toward.g - c.g) * a, b: c.b + (toward.b - c.b) * a, a: 1. };
    let at_least = |from: f32, ratio: f32| {
        let a = (0..=100).map(|i| from + (1. - from) * i as f32 / 100.).find(|a| contrast(over(*a), c) >= ratio).unwrap_or(1.);
        Hsla::from(over(a))
    };
    // Dia: 8 levels lighter than a dark or middling bar, 8 darker than a light one.
    let step = if light { 8. } else { -8. } / 255.;
    let rule = Rgba { r: (c.r + step).clamp(0., 1.), g: (c.g + step).clamp(0., 1.), b: (c.b + step).clamp(0., 1.), a: 1. };
    BarInks {
        ink: at_least(0.80, 4.5),
        dim: at_least(0.45, 3.),
        rule: rule.into(),
        // Dia: #f5f5f5 on white, #171717 on black.
        hover: over(if light { 0.09 } else { 0.04 }).into(),
    }
}

/// WCAG 2's contrast ratio of two opaque colours.
pub fn contrast(a: Rgba, b: Rgba) -> f32 {
    let lin = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    let lum = |c: Rgba| 0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b);
    let (x, y) = (lum(a), lum(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_inks_keep_the_floor_on_every_colour() {
        let steps: Vec<f32> = (0..16).map(|i| i as f32 * 17. / 255.).collect();
        for &r in &steps {
            for &g in &steps {
                for &b in &steps {
                    let bar = Rgba { r, g, b, a: 1. };
                    let inks = bar_inks(bar);
                    let (ink, dim) = (contrast(inks.ink.to_rgb(), bar), contrast(inks.dim.to_rgb(), bar));
                    assert!(ink >= 4.5 && dim >= 3., "{bar:?}: ink {ink}, dim {dim}");
                    assert!(ink > dim, "the dim text is dimmer");
                }
            }
        }
        let white = bar_inks(rgb(0xFFFFFF));
        assert!(white.ink.l < 0.3 && close(white.hover.to_rgb(), rgb(0xF5F5F5)) && close(white.rule.to_rgb(), rgb(0xF7F7F7)));
        let black = bar_inks(rgb(0x000000));
        assert!(black.ink.l > 0.7 && close(black.hover.to_rgb(), rgb(0x171717)) && close(black.rule.to_rgb(), rgb(0x080808)));
    }

    #[test]
    fn mixing_with_transparent_keeps_the_colour() {
        let white: Hsla = gpui::white();
        let m = mix(gpui::black(), white, 0.5).to_rgb();
        assert!((m.r - 0.5).abs() < 1e-3);
        let m = mix(gpui::transparent_black(), white, 0.5).to_rgb();
        assert!((m.r - 1.0).abs() < 1e-3, "transparent end takes the other's colour");
        assert_eq!(fade(white, 0.5).a, 0.5);
    }

    #[test]
    fn paper_keeps_the_space_accent_and_takes_the_card_inks() {
        let glass = Theme::from_gradient(rgb(0xDCCFFB), rgb(0xA592EC));
        let paper = glass.paper();
        assert_eq!(paper.accent, glass.accent);
        assert_eq!(paper.ink, Hsla::from(surface::ink()));
        assert!(paper.hover.a < paper.glass_strong.a, "a hovered row is lighter than the selected one");
    }
    use gpui::rgb;

    fn close(a: Rgba, b: Rgba) -> bool {
        (a.r - b.r).abs() < 0.002 && (a.g - b.g).abs() < 0.002 && (a.b - b.b).abs() < 0.002
    }

    #[test]
    fn oklch_round_trips() {
        for hex in [0xff0000, 0x00ff00, 0x0000ff, 0x6c9cff, 0x808080, 0xffffff] {
            let c = rgb(hex);
            assert!(close(from_oklch(to_oklch(c)), c), "{hex:06x}");
        }
    }

    #[test]
    fn lerp_endpoints_and_midpoint_lightness() {
        let (a, b) = (rgb(0xff0000), rgb(0x0000ff));
        assert!(close(lerp_oklch(a, b, 0.0), a));
        assert!(close(lerp_oklch(a, b, 1.0), b));
        let mid = to_oklch(lerp_oklch(a, b, 0.5))[0];
        let expect = (to_oklch(a)[0] + to_oklch(b)[0]) / 2.0;
        assert!(
            (mid - expect).abs() < 0.02,
            "perceptual midpoint, not RGB mud"
        );
    }

    #[test]
    fn light_spaces_get_dark_ink_and_dark_spaces_light_ink() {
        let light = Theme::from_gradient(rgb(0xDCCFFB), rgb(0xA592EC));
        assert!(light.ink.l < 0.3);
        let night = Theme::from_gradient(rgb(0x34304A), rgb(0x16151E));
        assert!(night.ink.l > 0.9);
    }

    #[test]
    fn ascii_keeps_the_space_hue_on_navy() {
        let t = Theme::ascii(rgb(0x6C9CFF));
        assert!(t.ink.l > 0.8 && to_oklch(t.bg_bottom)[0] < 0.2);
        let (accent, space) = (to_oklch(t.accent.to_rgb()), to_oklch(rgb(0x6C9CFF)));
        assert!((accent[2] - space[2]).abs() < 15. && accent[0] > 0.75, "gamut clipping may shift it a little: {accent:?}");
    }

    /// WCAG 2's contrast ratio of two opaque colours.
    fn contrast(a: Rgba, b: Rgba) -> f32 {
        let lum = |c: Rgba| {
            let f = |v: f32| if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
            0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b)
        };
        let (x, y) = (lum(a), lum(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    fn over(top: Hsla, under: Rgba) -> Rgba {
        let t = top.to_rgb();
        let l = |a: f32, b: f32| b + (a - b) * t.a;
        Rgba { r: l(t.r, under.r), g: l(t.g, under.g), b: l(t.b, under.b), a: 1. }
    }

    #[test]
    fn a_group_reads_on_its_tint_in_both_looks() {
        // Pale and deep Spaces, grey and vivid ones, and each look's end nearest the ink's turn.
        let spaces = [
            (0xDCCFFB, 0xA592EC),
            (0xF1F5F9, 0x94A3B8),
            (0xDCFCE7, 0x4ADE80),
            (0xC9BEEA, 0x7F72B5),
            (0x34304A, 0x16151E),
            (0x1E3A8A, 0x172554),
            (0x6D5FA8, 0x4F4380),
        ];
        for (top, bottom) in spaces {
            let theme = Theme::from_gradient(rgb(top), rgb(bottom));
            for i in 1..=7 {
                let tint = group_tint(&theme, i).unwrap();
                for under in [theme.bg_top, theme.bg_bottom] {
                    let card = over(tint.card, under);
                    let name = format!("{top:06x}/{bottom:06x} swatch {i}");
                    assert!(contrast(tint.title.to_rgb(), card) >= 4.5, "closed title, {name}");
                    assert!(contrast(theme.ink.to_rgb(), card) >= 4.5, "title, {name}");
                    assert!(contrast(theme.ink.to_rgb(), over(tint.selected, card)) >= 4.5, "selected row, {name}");
                }
            }
            assert!(group_tint(&theme, 0).is_none() && group_tint(&theme, 8).is_none(), "neutral, and a newer baa's swatch");
        }
    }

    #[test]
    fn a_red_group_is_red_in_any_space() {
        let red = |top, bottom| to_oklch(group_tint(&Theme::from_gradient(rgb(top), rgb(bottom)), 6).unwrap().card.to_rgb())[2];
        for h in [red(0xDCFCE7, 0x4ADE80), red(0xF1F5F9, 0x94A3B8), red(0x34304A, 0x16151E)] {
            assert!(!(50.0..350.0).contains(&h), "hue {h}");
        }
    }

    #[test]
    fn hue_takes_short_way() {
        // 350° → 10° should pass through 0°, not 180°.
        let a = from_oklch([0.6, 0.15, 350.0]);
        let b = from_oklch([0.6, 0.15, 10.0]);
        let h = to_oklch(lerp_oklch(a, b, 0.5))[2];
        assert!(!(30.0..330.0).contains(&h), "hue {h}");
    }

    #[test]
    fn light_and_dark_modes_pick_the_ink_whatever_the_colours() {
        let mut s = baa_model::Session::default();
        let id = s.add_space("A", "🐑", None);
        let space = s.space_mut(id).unwrap();
        (space.accent, space.accent_mid, space.accent_to) = (0x9C7096, Some(0x5F5F7F), Some(0x34344A));
        let ink = |space: &baa_model::Space, dark: bool| {
            let (top, mid, bottom) = space_gradient(space, dark);
            assert!(mid.is_some(), "the middle stop survives every mode");
            Theme::from_gradient(top, bottom).ink.l
        };
        assert!(ink(space, false) < 0.3 && ink(space, true) > 0.8, "Auto is baa's own light or dark");
        assert_eq!(space_gradient(space, true).2, rgb(0x34344A), "and as picked where the colours already suit it");
        space.ephemeral = true;
        assert_eq!(space_gradient(space, false).2, rgb(0x34344A), "Incognito stays dark in the light look");
        space.ephemeral = false;
        space.mode = baa_model::ThemeMode::Light;
        assert!(ink(space, false) < 0.3 && ink(space, true) < 0.3, "a Space's own mode wins");
        space.mode = baa_model::ThemeMode::Dark;
        (space.accent, space.accent_to) = (0xF6F0ED, Some(0xF0E6E1));
        assert!(ink(space, false) > 0.8, "Dark turns even cream deep");
    }
}
