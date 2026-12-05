//! The controls the Fold and mail are built from, so hover, press, right-click, tooltips, the
//! empty, loading and error states, and rows coming and going look and feel the same
//! everywhere and are fixed in one place. Each draws on the sidebar's glass with the Space's
//! `Theme`, or on mail's card with `theme.paper()`.
//!
//! A right-click menu for a new thing: add a `MenuKind` variant (browser.rs), list its entries
//! in `Browser::sidebar_menu` (browser/menus.rs), then attach it with [`Browser::with_menu`],
//! and with [`Browser::more_button`] where the row also wants a "…".

use std::time::Duration;

use baa_web::WebHost;
use gpui::{div, prelude::*, px, Action, Animation, AnimationExt, AnyElement, ClickEvent, Context, Div, Hsla, MouseButton, MouseDownEvent, Pixels, Point, SharedString, Stateful, Transformation, Window};

use crate::{
    browser::{feel, shadow, Browser, MenuKind, Tip},
    icons::icon,
    library::raised,
    motion::{Feel, Key},
    theme::{ascii, fade, mix, r, surface, Theme},
};

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Look {
    /// The one main action of a place, filled with the accent.
    Filled,
    /// A secondary button: a quiet well.
    Quiet,
    /// An action as accent text, as "Clear list" in a footer.
    Text,
    /// An icon-only button with this lucide icon. Give it a [`Browser::tip`].
    Icon(&'static str),
    /// A list row; the number is how selected it is, 0 to 1 ([`Browser::follow`]).
    Row(f32),
    /// A pill or segment; `true` for the one picked.
    Chip(bool),
    /// A section switch with this icon, the open one raised: the Fold's segments.
    Segment(&'static str, bool),
    /// A button that opens a menu of choices, with this icon; tinted with the accent while
    /// `true`, as a filter that narrows a list.
    Picker(&'static str, bool),
    /// A button with no well until the pointer is on it, with this icon before its label
    /// (none in ASCII): mail's command row.
    Bare(Option<&'static str>),
    /// The small × of a tab or a chip, faint unless `true` or under the pointer. Tint it with
    /// the theme it is given.
    Close(bool),
    /// A chip on paper: a recipient, an attached file.
    Tag,
    /// A control raised off the glass, as the chat's title and its jump to latest. Give it its
    /// size and corners.
    Raised,
}

/// A fill under the pointer: hover leans it toward `toward`, a press further.
pub(crate) fn lean(base: Hsla, toward: Hsla, h: f32, p: f32) -> Hsla {
    mix(base, toward, 0.2 * h + 0.15 * p)
}

/// Text on an accent fill.
pub(crate) fn on_accent() -> Hsla {
    if ascii() { surface::bg().into() } else { gpui::white() }
}

/// What a pane or list shows instead of its content.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum State {
    /// Nothing to show, with this lucide icon.
    Empty(&'static str),
    /// On its way; the spinner holds still under reduce motion.
    Loading,
    /// It could not be had; give it the action that fixes it (Retry, Settings).
    Error,
}

/// A turning `loader-circle`, for a button or line that is busy. Under reduce motion gpui draws
/// a repeating animation at its start and asks for no frames, so it holds still.
pub(crate) fn spinner(size: f32, color: Hsla) -> AnyElement {
    icon("loader-circle", size, color)
        .with_animation("spinner", Animation::new(Duration::from_millis(900)).repeat(), |i, t| {
            i.with_transformation(Transformation::rotate(gpui::radians(t * std::f32::consts::TAU)))
        })
        .into_any_element()
}

/// `state` with one line of `text` and an optional `action` under it (a [`Browser::pressable`],
/// `Look::Quiet` or `Look::Text`). Centred in whatever it is given: add `.size_full()` to fill
/// a pane.
pub(crate) fn view_state(state: State, text: impl Into<SharedString>, action: Option<AnyElement>, theme: &Theme) -> Div {
    let glyph = match state {
        State::Empty(name) => icon(name, 22., theme.ink_faint).into_any_element(),
        State::Error => icon("triangle-alert", 22., surface::warn().into()).into_any_element(),
        State::Loading => spinner(20., theme.ink_muted),
    };
    div()
        .debug_selector(move || match state {
            State::Empty(_) => "view-empty".into(),
            State::Loading => "view-loading".into(),
            State::Error => "view-error".into(),
        })
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(10.))
        .px(px(16.))
        .py(px(24.))
        .text_size(px(12.5))
        .text_color(theme.ink_muted)
        .child(glyph)
        .child(div().text_center().child(text.into()))
        .children(action)
}

/// `Look::Icon`: hover fades its well in, a press shrinks the icon; `lean` nudges the icon
/// sideways on hover, `turn` rotates it (the sidebar's back, forward and reload).
pub(crate) fn icon_well(el: Stateful<Div>, name: &'static str, h: f32, p: f32, lean: f32, turn: f32, t: &Theme) -> Stateful<Div> {
    let scale = 1. - 0.18 * p;
    el.size(px(24.)).flex().flex_none().items_center().justify_center().rounded(r(6.)).bg(fade(t.hover, h)).child(
        icon(name, 16., mix(t.ink_muted, t.ink, h)).with_transformation(
            Transformation::rotate(gpui::radians(turn)).with_scaling(gpui::size(scale, scale)).with_translation(gpui::point(px(lean * h), px(0.))),
        ),
    )
}

fn draw(el: Stateful<Div>, look: Look, h: f32, p: f32, t: &Theme) -> Stateful<Div> {
    match look {
        Look::Filled => el
            .h(px(28.))
            .px(px(12.))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .rounded(r(8.))
            .text_size(px(12.))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(on_accent())
            .bg(lean(t.accent, t.ink, h, p)),
        Look::Quiet => {
            let el = el.h(px(26.)).px(px(10.)).flex().flex_none().items_center().justify_center().gap(px(4.)).text_size(px(12.)).text_color(t.ink);
            if ascii() {
                el.border_1().border_color(mix(crate::theme::ascii::frame().into(), t.ink, h)).bg(fade(t.hover, p))
            } else {
                el.rounded(r(7.)).bg(lean(t.glass, t.ink_muted, h, p))
            }
        }
        // The well reaches past the text, so it lines up where a bare label did.
        Look::Text => el
            .flex_none()
            .px(px(6.))
            .mx(px(-6.))
            .py(px(2.))
            .my(px(-2.))
            .rounded(r(6.))
            .bg(fade(t.hover, h))
            .text_size(px(11.5))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(mix(t.accent, t.ink, 0.4 * p)),
        Look::Icon(name) => icon_well(el, name, h, p, 0., 0., t),
        // The sidebar's tab row: a press pulls it in, the selection rises as a raised well.
        Look::Row(sel) => el
            .flex()
            .flex_none()
            .items_center()
            .rounded(r(10.))
            .mx(px(2.5 * p))
            .bg(mix(fade(t.hover, h), t.glass_strong, sel))
            .when(sel > 0., |d| d.shadow(vec![shadow(Hsla { a: 0.14 * sel, ..t.ink }, 1., 3.)]))
            .when(ascii(), |d| d.relative().child(div().absolute().left_0().opacity(sel).text_color(t.accent).child("▌"))),
        Look::Chip(on) => el
            .h(px(28.))
            .px(px(if on { 12. } else { 10. }))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .rounded(r(14.))
            .text_size(px(12.))
            .text_color(if on { t.ink } else { mix(t.ink_muted, t.ink, h) })
            .when(on, |d| d.font_weight(gpui::FontWeight::SEMIBOLD).bg(t.glass_strong))
            .when(!on, |d| d.bg(mix(fade(t.hover, h), t.glass_strong, 0.5 * p))),
        Look::Raised => raised(el, t).flex().items_center().justify_center().bg(lean(t.glass_strong, t.ink_muted, h, p)),
        Look::Segment(name, on) => {
            let scale = 1. - 0.12 * p;
            el.h(px(34.))
                .px(px(if on { 11. } else { 10. }))
                .flex()
                .items_center()
                .gap(px(7.))
                .rounded(r(10.))
                .when(on, |d| raised(d, t))
                .when(!on, |d| d.border_1().border_color(gpui::transparent_black()).bg(fade(t.hover, (h + 0.6 * p).min(1.))))
                .child(icon(name, 16., if on { t.accent } else { mix(t.ink_muted, t.ink, h) }).with_transformation(Transformation::scale(gpui::size(scale, scale))))
        }
        Look::Picker(name, on) => el
            .h(px(32.))
            .px(px(9.))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(5.))
            .rounded(r(8.))
            .bg(if on { fade(t.accent, 0.12 + 0.08 * h + 0.08 * p) } else { mix(t.hover, t.glass_strong, 0.5 * h + 0.3 * p) })
            .text_size(px(12.))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(if on { t.accent } else { t.ink })
            .child(icon(name, 13., if on { t.accent } else { t.ink_muted })),
        Look::Bare(glyph) => el
            .h(px(26.))
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(5.))
            .text_size(px(12.))
            .bg(lean(fade(t.glass, h), t.ink_muted, 0., p))
            .when(!ascii(), |d| d.rounded(r(7.)).children(glyph.map(|g| icon(g, 13., t.ink)))),
        Look::Close(shown) => {
            let tone = mix(t.ink_muted, t.ink, h);
            el.size(px(16.))
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .rounded(r(4.))
                .bg(fade(t.glass, h))
                .child(icon("x", 11., if shown { tone } else { fade(tone, 0.35) }))
        }
        Look::Tag => el
            .h(px(22.))
            .px(px(8.))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(5.))
            .text_size(px(12.))
            .when(ascii(), |d| d.border_1().border_color(surface::border()))
            .when(!ascii(), |d| d.rounded(r(11.)).bg(lean(t.glass, t.ink_muted, h, p))),
    }
}

impl<H: WebHost> Browser<H> {
    /// How lit `key` is: its hover, or all the way while its menu is open.
    pub(crate) fn lit(&self, key: Key) -> f32 {
        if self.menu_for == Some(key) { 1. } else { self.motion.get(key, Feel::Hover) }
    }

    /// A control drawn as `look`, with the app's hover and press springs and the pointer, its
    /// element id and debug selector ("name-n") from `key`. Add children, then `on_click`.
    /// Disabled, it is drawn faint and takes no hover, press or click: a click on it does not
    /// reach the row it is in either.
    pub(crate) fn pressable(&self, key: Key, look: Look, enabled: bool, theme: &Theme, cx: &mut Context<Self>) -> Stateful<Div> {
        let (h, p) = self.touch(key, enabled);
        let (name, n) = key;
        self.wire(draw(div().id(key).debug_selector(move || format!("{name}-{n}")), look, h, p, theme), key, enabled, cx)
    }

    /// `key`'s hover and press, 0 to 1; none while disabled.
    pub(crate) fn touch(&self, key: Key, enabled: bool) -> (f32, f32) {
        if enabled { (self.lit(key), self.motion.get(key, Feel::Press)) } else { (0., 0.) }
    }

    /// The springs and pointer of an enabled control; a disabled one is faint and swallows its
    /// presses.
    pub(crate) fn wire(&self, el: Stateful<Div>, key: Key, enabled: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        if enabled {
            feel(el, key, cx).cursor_pointer()
        } else {
            el.opacity(0.45).capture_any_mouse_down(|_, _, cx| cx.stop_propagation())
        }
    }

    /// `el` with a tooltip once the pointer rests on it: `text`, then the keys the keymap binds
    /// to `action`, so the hint never drifts from the keymap. None while a prompt shows: a
    /// tooltip never covers one.
    pub(crate) fn tip(&self, el: Stateful<Div>, text: impl Into<SharedString>, action: Option<Box<dyn Action>>) -> Stateful<Div> {
        if self.prompt_shown() {
            return el;
        }
        let text = text.into();
        el.tooltip(move |_, cx| {
            let keys = action.as_ref().and_then(|a| {
                let map = cx.key_bindings();
                let map = map.borrow();
                let chips = crate::command_bar::chips(map.bindings_for_action(&**a).last()?);
                Some(SharedString::from(chips.iter().map(|c| c.as_ref()).collect::<Vec<&str>>().join(if cfg!(target_os = "macos") { "" } else { "+" })))
            });
            cx.new(|_| Tip { text: text.clone(), keys }).into()
        })
    }

    /// Right-click on `el` opens `kind`'s native menu, with `key` lit until it closes. gpui
    /// turns a ctrl-click into a right-click, so that opens it too.
    pub(crate) fn with_menu(&self, el: Stateful<Div>, key: Key, kind: MenuKind, cx: &mut Context<Self>) -> Stateful<Div> {
        el.on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                this.open_menu_for(key, kind.clone(), e.position, window, cx);
            }),
        )
    }

    /// A "…" icon button opening the menu a right-click on the row `row` opens; the row stays
    /// lit while it is open.
    pub(crate) fn more_button(&self, key: Key, row: Key, kind: MenuKind, theme: &Theme, cx: &mut Context<Self>) -> Stateful<Div> {
        let el = self.pressable(key, Look::Icon("ellipsis"), true, theme, cx).when(self.menu_for == Some(row), |d| d.bg(theme.hover));
        self.tip(el, "More", None).on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
            cx.stop_propagation();
            this.open_menu_for(row, kind.clone(), e.position(), window, cx);
        }))
    }

    /// An icon button that copies `text` and shows a check for a moment, as the header's copy
    /// URL does.
    pub(crate) fn copy_button(&self, key: Key, text: String, theme: &Theme, cx: &mut Context<Self>) -> Stateful<Div> {
        let done = self.copied.is_some_and(|(k, _)| k == key);
        let el = self.pressable(key, Look::Icon(if done { "check" } else { "copy" }), true, theme, cx);
        self.tip(el, if done { "Copied" } else { "Copy" }, None).on_click(cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            this.copy_text(key, text.clone(), cx);
        }))
    }

    /// A [`Browser::copy_button`] shown only under the hover of `group`, or while it shows its
    /// check.
    pub(crate) fn hover_copy_button(&self, key: Key, text: String, group: &SharedString, theme: &Theme, cx: &mut Context<Self>) -> Stateful<Div> {
        let done = self.copied.is_some_and(|(k, _)| k == key);
        self.copy_button(key, text, theme, cx).when(!done, |d| d.invisible().group_hover(group.clone(), |s| s.visible()))
    }

    /// Puts `text` on the clipboard; `key`'s copy button shows its check for a moment.
    pub(crate) fn copy_text(&mut self, key: Key, text: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        let n = self.copied.map_or(0, |(_, n)| n) + 1;
        self.copied = Some((key, n));
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(crate::browser::COPIED_FOR).await;
            let _ = this.update(cx, |this, cx| {
                // A later copy restarts the moment instead.
                if this.copied.is_some_and(|(_, m)| m == n) {
                    this.copied = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn open_menu_for(&mut self, key: Key, kind: MenuKind, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.menu_for = Some(key);
        self.open_menu(kind, at, window, cx);
    }

    /// 0 to 1, following `on` with a Glide spring: a selection that slides between rows, a
    /// section that fades before it goes (draw it while this is above 0). A change starts the
    /// spring once this render is done.
    pub(crate) fn follow(&self, key: Key, on: bool, cx: &mut Context<Self>) -> f32 {
        self.glide(key, on as u8 as f32, cx)
    }

    /// [`Browser::follow`] for any number: a progress bar that slides between the values it is
    /// given. A key seen for the first time starts at 0.
    pub(crate) fn glide(&self, key: Key, target: f32, cx: &mut Context<Self>) -> f32 {
        if self.motion.target(key, Feel::Glide).unwrap_or(0.) != target {
            let this = cx.entity().downgrade();
            cx.defer(move |cx| {
                let _ = this.update(cx, |b, cx| {
                    b.motion.to(key, Feel::Glide, target);
                    cx.notify();
                });
            });
        }
        self.motion.get(key, Feel::Glide)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_press_leans_a_fill_further_than_a_hover() {
        let (base, toward): (Hsla, Hsla) = (gpui::white(), gpui::black());
        assert_eq!(lean(base, toward, 0., 0.), base);
        let (hovered, pressed) = (lean(base, toward, 1., 0.).l, lean(base, toward, 1., 1.).l);
        assert!(hovered < base.l && pressed < hovered, "{hovered} {pressed}");
    }

    struct Spinning;
    impl gpui::Render for Spinning {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().child(spinner(16., gpui::black()))
        }
    }

    fn frames_asked(reduce: bool, cx: &mut gpui::TestAppContext) -> usize {
        cx.update(|cx| cx.set_reduce_motion(reduce));
        let window = cx.add_window(|_, _| Spinning);
        cx.run_until_parked();
        let asked = window.update(cx, |_, window, cx| window.simulate_next_frame(cx)).unwrap();
        cx.run_until_parked();
        asked
    }

    #[gpui::test]
    fn the_spinner_turns_and_holds_still_under_reduce_motion(cx: &mut gpui::TestAppContext) {
        assert_eq!(frames_asked(false, cx), 1);
        assert_eq!(frames_asked(true, cx), 0);
    }
}
