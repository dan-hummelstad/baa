//! The bar as drawn (PLAN-dia.md §2.3): the input, the rows under a neutral selection, and a
//! tool row whose button names what Return does.

use baa_web::WebHost;
use gpui::{div, point, prelude::*, px, relative, size, AnyElement, Bounds, Context, FontWeight, Hsla, Pixels, SharedString, Window};

use super::{submit, verb, Bar, Item, Lead, Look, Mode, Row};
use crate::{
    actions,
    browser::{feel, shadow, AddressGeometry, Browser, FIELD_RADIUS},
    icons::icon,
    motion::Feel,
    pages,
    theme::{fade, mix, r, surface, Theme},
};

const WIDTH: f32 = 652.;
const RADIUS: f32 = 14.;
const INPUT_H: f32 = 57.;
/// The input's icon and its text, from the card's left edge.
const ICON_X: f32 = 21.;
const TEXT_X: f32 = 47.;
/// The least an anchored card keeps from the window's edges.
const EDGE: f32 = 6.;
/// The card's border, inside which its rows are laid out.
const BORDER: f32 = 1.;
const ROW_H: f32 = 40.;
const TOOL_H: f32 = 50.;
/// The selection's inset from the card's edges, and the button's.
const INSET: f32 = 8.;
/// The primary button's least width; a longer label widens it.
const GO_W: f32 = 102.;
const GO_H: f32 = 34.;
const GO_TEXT: f32 = 14.;

impl<H: WebHost> Browser<H> {
    /// `input`: for the input row, where a page is a globe and history has no clock.
    fn lead(&self, row: &Row, input: bool) -> Lead {
        match &row.item {
            Item::Tab(id) => self
                .session
                .tab(*id)
                .and_then(|tab| tab.favicon.clone())
                .filter(|url| self.favicons.contains_key(url))
                .map_or(Lead::Icon("globe"), Lead::Favicon),
            Item::Archived(_) => Lead::Icon("archive"),
            Item::Space(id, _) => Lead::Emoji(self.session.space(*id).map(|s| s.icon.clone()).unwrap_or_default()),
            Item::Command(c) => Lead::Icon(c.icon()),
            Item::Page(p) if matches!(p.route, pages::Route::WebUi) => Lead::Icon("globe"),
            Item::Page(_) | Item::Setting(_) => Lead::Icon("settings"),
            Item::Open(_) if row.searches() => Lead::Icon("search"),
            Item::Open(_) if row.history && !input => Lead::Icon("history"),
            Item::Open(_) => Lead::Icon("globe"),
            Item::Env(_) => Lead::Icon("terminal"),
            Item::Keyed(_) => Lead::Icon("sliders-horizontal"),
        }
    }

    fn draw_lead(&self, lead: &Lead, color: Hsla) -> AnyElement {
        match lead {
            Lead::Icon(name) => icon(name, 18., color).into_any_element(),
            Lead::Favicon(url) => match self.favicons.get(url) {
                Some(image) => gpui::img(image.clone()).size(px(18.)).rounded(r(4.)).into_any_element(),
                None => icon("globe", 18., color).into_any_element(),
            },
            Lead::Emoji(emoji) => div().w(px(18.)).text_size(px(14.)).child(SharedString::from(emoji.clone())).into_any_element(),
        }
    }

    /// `live` is false while the bar animates out: drawn, but deaf.
    pub(crate) fn render_command_bar(
        &self,
        bar: &Bar,
        live: bool,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = bar.scale.value();
        // Where the selection is, in rows; it slides rather than jumps.
        let pill = if live { self.motion.get(("bar-sel", 0), Feel::Firm) } else { bar.selected as f32 };
        let rows = bar.rows(&self.session, &self.settings, self.mail_here());
        let placeholder = match bar.mode {
            Mode::NewTab => "Search or enter address…",
            Mode::Address => "Enter address…",
            Mode::History => "Search history…",
        };
        let accent = theme.accent;
        let ascii = crate::theme::ascii();
        let typed = !bar.typed.trim().is_empty();
        let (ink, muted, icon_color): (Hsla, Hsla, Hsla) = (surface::ink().into(), surface::muted().into(), surface::icon().into());
        let list = rows.iter().enumerate().map(|(i, row)| {
            // How much the selection covers this row.
            let c = (1. - (pill - i as f32).abs()).clamp(0., 1.);
            let h = self.motion.get(("bar-row", i as u64), Feel::Hover);
            let binding = match &row.item {
                Item::Command(c) => c.action().and_then(|a| window.highest_precedence_binding_for_action(&*a)),
                Item::Space(_, n) => window.highest_precedence_binding_for_action(&actions::GoToSpace(*n)),
                _ => None,
            };
            let keys = match &row.item {
                Item::Keyed(i) => bar.keyed.get(*i).map(|k| k.keys.clone()).unwrap_or_default(),
                // ⇧⌘↩ searches what was typed from any row.
                Item::Open(_) if i == 0 && row.searches() && typed => {
                    gpui::Keystroke::parse("shift-secondary-enter").map(|k| super::stroke_chips(&k)).unwrap_or_default()
                }
                _ => binding.map(|b| super::chips(&b)).unwrap_or_default(),
            };
            // Return goes to the page; ⌘↩ switches to the tab that has it.
            let switch = row.open.is_some() || matches!(row.item, Item::Tab(_)) && typed;
            let row_el = div()
                .id(("bar-row", i))
                .h(px(ROW_H))
                .px(px(13.))
                .flex()
                .flex_none()
                .items_center()
                .gap(px(8.))
                .rounded(r(10.))
                .bg(fade(surface::key().into(), 0.6 * h * (1. - c)))
                .on_click(cx.listener(move |this, _, window, cx| submit(this, Some(i), window.modifiers(), window, cx)))
                .when(ascii, |d| d.relative().child(div().absolute().left(px(2.)).opacity(c).text_color(accent).child("▌")))
                .child(self.draw_lead(&self.lead(row, false), icon_color))
                .child(
                    div()
                        .flex_none()
                        .max_w(px(360.))
                        .truncate()
                        .text_size(px(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ink)
                        .child(SharedString::from(row.label.clone())),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(14.))
                        .text_color(muted)
                        .child(SharedString::from(row.detail.clone())),
                )
                .when(!keys.is_empty(), |d| {
                    d.child(div().flex().flex_none().gap(px(4.)).children(keys.into_iter().map(|key| {
                        div()
                            .h(px(20.))
                            .min_w(px(20.))
                            .px(px(6.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(r(5.))
                            // On the selection, the chip lifts off it.
                            .bg(mix(surface::key().into(), surface::raised().into(), c))
                            .text_size(px(11.5))
                            .text_color(icon_color)
                            .child(key)
                    })))
                })
                .when(switch && c > 0.01, |d| {
                    let hint = if cfg!(target_os = "macos") { "Hold ⌘ to switch" } else { "Hold Ctrl to switch" };
                    d.child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(px(4.))
                            .opacity(c)
                            .text_size(px(12.5))
                            .text_color(muted)
                            .child(hint)
                            // The arrow slides in with the selection.
                            .child(icon("arrow-right", 13., muted).with_transformation(
                                gpui::Transformation::translate(gpui::point(px(-6. * (1. - c)), px(0.))),
                            )),
                    )
                });
            feel(row_el, ("bar-row", i as u64), cx)
        }).collect::<Vec<_>>();
        let selection = div()
            .absolute()
            .left(px(INSET))
            .right(px(INSET))
            .top(px(ROW_H * pill))
            .h(px(ROW_H))
            .rounded(r(10.))
            .bg(if ascii { theme.glass_strong } else { surface::key().into() });

        // The input's icon and the button follow the selected row, and fade from the last one.
        let selected = rows.get(bar.selected);
        let verb = verb(selected, &bar.typed, window.modifiers(), &self.settings.search_engine.name);
        let width = text_width(window, &label(&verb), GO_TEXT);
        let look = Look {
            lead: selected.map_or(Lead::Icon("search"), |row| self.lead(row, true)),
            width: if ascii { width + 4. } else { (width + 32.).max(GO_W) },
            verb,
        };
        let face = &bar.face;
        let (now, was, f, width) = match &face.now {
            Some(now) => (now.clone(), face.was.clone().filter(|_| face.fade.value() < 1.), face.fade.value(), face.width.value()),
            None => (look.clone(), None, 1., look.width),
        };
        if live {
            if face.now.as_ref() != Some(&look) {
                window.request_animation_frame();
            }
            *face.want.borrow_mut() = Some(look);
        }
        let lead = div()
            .relative()
            .flex_none()
            .size(px(18.))
            .child(div().absolute().inset_0().opacity(f).child(self.draw_lead(&now.lead, icon_color)))
            .children(was.as_ref().map(|w| div().absolute().inset_0().opacity(1. - f).child(self.draw_lead(&w.lead, icon_color))));
        let lead = if ascii { div().text_color(accent).child("▸") } else { lead };
        let field = bar.field.render_with_caret(
            live && self.input_focus.is_focused(window),
            placeholder,
            ink,
            muted,
            if ascii { Hsla { a: 0.25, ..accent } } else { fade(ink, 0.16) },
            accent,
        );

        let enabled = !rows.is_empty();
        let hover = self.motion.get(("bar-go", 0), Feel::Hover);
        let press = self.motion.get(("bar-go", 0), Feel::Press);
        let on_accent = if crate::theme::to_oklch(accent.to_rgb())[0] > 0.62 { Hsla { a: 0.88, ..gpui::black() } } else { gpui::white() };
        let caption = |verb: &SharedString, opacity: f32| {
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .whitespace_nowrap()
                .opacity(opacity)
                .child(label(verb))
        };
        let button = div()
            .id("bar-go")
            .debug_selector(|| "bar-go".into())
            .flex_none()
            .relative()
            .overflow_hidden()
            .h(px(GO_H))
            .w(px(width))
            .rounded_full()
            .text_size(px(GO_TEXT))
            .font_weight(FontWeight::MEDIUM)
            .map(|d| {
                if ascii {
                    d.text_color(accent)
                } else {
                    d.bg(mix(mix(accent, gpui::white(), 0.12 * hover), gpui::black(), 0.15 * press)).text_color(on_accent)
                }
            })
            .when(!enabled, |d| d.opacity(0.5))
            .child(caption(&now.verb, f))
            .children(was.as_ref().map(|w| caption(&w.verb, 1. - f)));
        let button = if enabled && live {
            let button = button
                .cursor_pointer()
                .on_click(cx.listener(|this, _, window, cx| submit(this, None, window.modifiers(), window, cx)));
            feel(button, ("bar-go", 0), cx).into_any_element()
        } else {
            button.into_any_element()
        };
        let tools = div().h(px(TOOL_H)).flex_none().px(px(INSET)).flex().items_center().justify_end().child(button);
        let list = div().relative().flex_none().px(px(INSET)).flex().flex_col().when(enabled, |d| d.child(selection)).children(list);

        let card = div()
            .id("command-bar")
            .debug_selector(|| "command-bar".into())
            .when(live, |d| {
                d.track_focus(&self.input_focus)
                    .key_context("CommandBar")
                    .on_key_down(cx.listener(Self::on_input_key))
                    // The button names what a held ⌘ or ⇧⌘ makes of Return.
                    .on_modifiers_changed(cx.listener(|_, _, _, cx| cx.notify()))
                    // Clicks inside must not reach the backdrop's close handler.
                    .on_click(|_, _, cx| cx.stop_propagation())
            })
            .flex()
            .flex_col()
            .border_1()
            .text_color(ink);
        let shadows = |a: f32| {
            vec![
                shadow(fade(gpui::rgba(0x18122C52).into(), a), 30., 80.),
                shadow(fade(gpui::rgba(0x18122C1F).into(), a), 8., 24.),
            ]
        };
        let backdrop = div().id("command-bar-backdrop").absolute().inset_0().when(live, |d| {
            d.occlude()
                .on_click(cx.listener(|this, _, window, cx| this.close_overlays(window, cx)))
        });
        let anchor = self.address_geometry.get().filter(|g| bar.anchored && g.field.size.width > px(0.));
        if let Some(g) = anchor {
            // The field becomes the card: the card covers the address first, then its text and
            // rows come in over it; closing, the same backwards. The text never moves.
            let t = t.clamp(0., 1.);
            let card_in = (t / 0.35).min(1.);
            let text_in = ((t - 0.35) / 0.35).clamp(0., 1.);
            let at = grown(&g, t, rows.len(), f32::from(window.viewport_size().width));
            let input = div()
                .relative()
                .flex_none()
                .h(px(at.input_h))
                .text_size(g.text_size)
                .opacity(text_in)
                .child(div().absolute().left(px(at.text_x - TEXT_X + ICON_X)).top_0().bottom_0().flex().items_center().child(lead))
                .child(
                    div()
                        .debug_selector(|| "bar-input".into())
                        .absolute()
                        .left(px(at.text_x))
                        .right(px(20.))
                        .top_0()
                        .bottom_0()
                        .flex()
                        .items_center()
                        .child(field),
                );
            return backdrop
                .child(
                    card.absolute()
                        .left(at.bounds.origin.x)
                        .top(at.bounds.origin.y)
                        .w(at.bounds.size.width)
                        .h(at.bounds.size.height)
                        .overflow_hidden()
                        .rounded(r(at.radius))
                        .bg(fade(surface::bg().into(), card_in))
                        .border_color(fade(surface::border().into(), t))
                        .shadow(shadows(t))
                        .when(ascii, |d| d.relative().border_color(gpui::transparent_black()).child(crate::theme::ascii::outline(at.radius)))
                        .child(input)
                        .child(list.opacity(text_in))
                        .child(tools.opacity(text_in)),
                )
                .into_any_element();
        }
        let input = div()
            .h(px(INPUT_H))
            .flex_none()
            .pl(px(ICON_X))
            .pr(px(20.))
            .flex()
            .items_center()
            .gap(px(TEXT_X - ICON_X - 18.))
            .text_size(px(if ascii { 14. } else { 17. }))
            .child(lead)
            .child(field);
        backdrop
            .flex()
            .justify_center()
            .items_start()
            // Drops in from a little above; leaves the same way.
            .pt(relative(0.17))
            .child(
                card.mt(px(-14. * (1. - t)))
                    // Spring "scale-in": gpui has no transforms, so width and opacity carry it.
                    .w(px(WIDTH * (0.94 + 0.06 * t)))
                    .max_h(px(480.))
                    .opacity(t.clamp(0.0, 1.0))
                    .rounded(r(RADIUS))
                    .bg(surface::bg())
                    .border_color(surface::border())
                    .shadow(shadows(1.))
                    .when(ascii, |d| d.relative().border_color(gpui::transparent_black()).child(crate::theme::ascii::outline(RADIUS)))
                    .child(input)
                    .child(list)
                    .child(tools)
                    .when(ascii, |d| d.child(crate::theme::ascii::box_title("COMMAND", accent))),
            )
            .into_any_element()
    }
}

/// An anchored card at `t` of its spring: the address field at 0, the open card at 1, which
/// reaches up to the window's top and out to make room for the icon and a full-width list.
/// The input's text stays on the field's first glyph all the way.
#[derive(Debug, PartialEq)]
struct Grown {
    bounds: Bounds<Pixels>,
    radius: f32,
    input_h: f32,
    /// Where the text starts, from the card's left edge.
    text_x: f32,
}

fn grown(g: &AddressGeometry, t: f32, rows: usize, window_w: f32) -> Grown {
    let f = g.field;
    let (fx, fy, fw, fh) = (f32::from(f.origin.x), f32::from(f.origin.y), f32::from(f.size.width), f32::from(f.size.height));
    let text = f32::from(g.text_origin.x);
    let center = fy + fh / 2.;
    let left = (text - TEXT_X).min(fx).max(EDGE);
    let right = (fx + fw + EDGE).max(left + WIDTH).min(window_w - EDGE);
    let top = (center - INPUT_H / 2.).max(0.);
    let height = 2. * (center - top) + rows as f32 * ROW_H + TOOL_H;
    let lerp = |a: f32, b: f32| a + (b - a) * t;
    let (x, y) = (lerp(fx, left), lerp(fy, top));
    Grown {
        bounds: Bounds::new(point(px(x), px(y)), size(px(lerp(fx + fw, right) - x), px(lerp(fh, height)))),
        radius: lerp(FIELD_RADIUS, RADIUS),
        input_h: 2. * (center - y - BORDER),
        text_x: text - x - BORDER,
    }
}

/// The button's text: the verb and the Return key.
fn label(verb: &str) -> String {
    if crate::theme::ascii() {
        format!("[ {} ↵ ]", verb.to_uppercase())
    } else {
        format!("{verb} ↩")
    }
}

/// How wide `text` is drawn in the button's font.
fn text_width(window: &Window, text: &str, size: f32) -> f32 {
    let mut font = window.text_style().font();
    font.weight = FontWeight::MEDIUM;
    if crate::theme::ascii() {
        font.family = crate::theme::MONO.into();
    }
    let run = gpui::TextRun { len: text.len(), font, color: gpui::black(), background_color: None, underline: None, strikethrough: None };
    window.text_system().shape_line(text.to_string().into(), px(size), &[run], None).width().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn geometry() -> AddressGeometry {
        let field = Bounds::new(point(px(300.), px(11.5)), size(px(500.), px(30.)));
        AddressGeometry { field, text_origin: point(px(310.), px(16.)), text_size: px(13.) }
    }

    #[test]
    fn the_card_starts_as_the_field_and_its_text_never_moves() {
        let g = geometry();
        let closed = grown(&g, 0., 3, 1400.);
        assert_eq!((closed.bounds, closed.radius), (g.field, FIELD_RADIUS));
        for t in [0., 0.3, 0.7, 1.] {
            let at = grown(&g, t, 3, 1400.);
            assert_eq!(f32::from(at.bounds.origin.x) + BORDER + at.text_x, 310., "at {t}");
            assert_eq!(f32::from(at.bounds.origin.y) + BORDER + at.input_h / 2., 26.5, "the input's middle is the field's, at {t}");
        }
        let open = grown(&g, 1., 3, 1400.);
        assert_eq!(open.radius, RADIUS);
        assert_eq!(f32::from(open.bounds.origin.x), 310. - TEXT_X, "out to the left, room for the icon");
        assert_eq!(f32::from(open.bounds.origin.y), 0., "up to the window's top");
        assert_eq!(f32::from(open.bounds.size.height), 53. + 3. * ROW_H + TOOL_H);
        assert!(open.bounds.right() >= g.field.right(), "over the whole field");
        assert_eq!(f32::from(grown(&g, 1., 0, 700.).bounds.right()), 694., "kept inside the window");
    }
}
