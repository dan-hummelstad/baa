//! The controls the tabs are built from: switches, segments, buttons, fields and rows.

use super::*;

impl<H: WebHost> SettingsView<H> {
    /// Hover and press feel for anything the pointer touches here.
    pub(crate) fn feel(&self, el: gpui::Stateful<gpui::Div>, key: crate::motion::Key, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let (down, up) = (
            cx.listener(move |this, _: &gpui::MouseDownEvent, _, cx| {
                this.motion.to(key, Feel::Press, 1.);
                cx.notify();
            }),
            cx.listener(move |this, _: &gpui::MouseUpEvent, _, cx| {
                this.motion.to(key, Feel::Press, 0.);
                cx.notify();
            }),
        );
        el.on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
            this.motion.to(key, Feel::Hover, *hovered as u8 as f32);
            cx.notify();
        }))
        .capture_any_mouse_down(move |e, w, cx| down(e, w, cx))
        .capture_any_mouse_up(move |e, w, cx| up(e, w, cx))
    }

    /// The look of a switch; the caller adds the click.
    pub(crate) fn switch(&self, id: &'static str, on: bool) -> gpui::Stateful<gpui::Div> {
        let base = div().id(id).debug_selector(|| id.to_string()).flex_none();
        if ascii() {
            return base.text_color(if on { self.theme.accent } else { surface::icon().into() }).child(if on { "[x]" } else { "[ ]" });
        }
        // The knob springs once it has been flipped; before that it just sits.
        let t = match self.motion.target((id, 0), Feel::Glide) {
            Some(target) if (target > 0.5) == on => self.motion.get((id, 0), Feel::Glide),
            _ => on as u8 as f32,
        };
        base.w(px(36.))
            .h(px(22.))
            .p(px(2.))
            .rounded(r(11.))
            .bg(mix(surface::line().into(), self.theme.accent, t.clamp(0., 1.)))
            .child(
                div()
                    .size(px(18.))
                    .ml(px(14. * t))
                    .rounded(r(9.))
                    .bg(gpui::white())
                    .shadow(vec![shadow(gpui::rgba(0x00000033).into(), 1., 3.)]),
            )
    }

    pub(crate) fn toggle(&self, id: &'static str, on: bool, set: fn(&mut Settings, bool), cx: &mut Context<Self>) -> AnyElement {
        self.switch(id, on)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.motion.from((id, 0), Feel::Glide, on as u8 as f32, !on as u8 as f32);
                this.change(cx, |s| set(s, !on));
            }))
            .into_any_element()
    }

    /// A segmented control; `on` picks the highlighted segment.
    pub(crate) fn segments<T: Copy + PartialEq + 'static>(
        &self,
        id: &'static str,
        options: Vec<(T, SharedString)>,
        on: T,
        set: impl Fn(T, &mut Settings) + Clone + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.segments_with(id, options, on, move |this, v, cx| {
            let set = set.clone();
            this.change(cx, move |s| set(v, s))
        }, cx)
    }

    /// Segments whose click does something other than write a setting.
    pub(crate) fn segments_with<T: Copy + PartialEq + 'static>(
        &self,
        id: &'static str,
        options: Vec<(T, SharedString)>,
        on: T,
        pick: impl Fn(&mut Self, T, &mut Context<Self>) + Clone + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let was = options.iter().position(|(v, _)| *v == on);
        div()
            .id(id)
            .p(px(3.))
            .flex()
            .flex_none()
            .gap(px(2.))
            .rounded(r(9.))
            .when(!ascii(), |d| d.bg(surface::key()))
            .children(options.into_iter().enumerate().map(|(i, (value, label))| {
                let selected = value == on;
                let key = (id, i as u64);
                let h = self.motion.get(key, Feel::Hover);
                // The chosen segment fades in as the one before fades out.
                let lit = match self.motion.target(key, Feel::Glide) {
                    Some(target) if (target > 0.5) == selected => self.motion.get(key, Feel::Glide).clamp(0., 1.),
                    _ => selected as u8 as f32,
                };
                let pick = pick.clone();
                let el = div()
                    .id((id, i))
                    .debug_selector(|| format!("{id}:{i}"))
                    .h(px(24.))
                    .px(px(11.))
                    .flex()
                    .flex_none()
                    .items_center()
                    .rounded(r(6.))
                    .text_size(px(12.5))
                    .whitespace_nowrap()
                    .bg(mix(fade(surface::raised().into(), 0.5 * h), surface::raised().into(), lit))
                    .when(selected, |d| d.shadow(vec![shadow(gpui::rgba(0x0000001F).into(), 1., 2.)]))
                    .text_color(mix(surface::muted().into(), surface::ink().into(), lit.max(h * 0.6)))
                    .when(ascii() && selected, |d| d.bg(surface::key()).text_color(self.theme.accent))
                    .when(!selected, |d| d.cursor_pointer())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if was != Some(i) {
                            this.motion.from(key, Feel::Glide, 0., 1.);
                            if let Some(was) = was {
                                this.motion.from((id, was as u64), Feel::Glide, 1., 0.);
                            }
                        }
                        pick(this, value, cx)
                    }))
                    .child(if ascii() {
                        SharedString::from(format!("[{} {label} ]", if selected { "◉" } else { " " }))
                    } else {
                        label
                    });
                self.feel(el, key, cx)
            }))
            .into_any_element()
    }

    pub(crate) fn button(&self, id: &'static str, label: impl Into<SharedString>, strong: bool, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        self.button_with(id, label, strong, true, cx)
    }

    pub(crate) fn button_with(&self, id: &'static str, label: impl Into<SharedString>, strong: bool, enabled: bool, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let key = (id, 0);
        let (h, p) = (self.motion.get(key, Feel::Hover), self.motion.get(key, Feel::Press));
        let el = div()
            .id(id)
            .debug_selector(|| id.to_string())
            .h(px(26.))
            .px(px(11.))
            .mx(px(1.5 * p))
            .flex()
            .flex_none()
            .items_center()
            .rounded(r(7.))
            .text_size(px(12.5))
            .font_weight(gpui::FontWeight::MEDIUM)
            .bg(if strong {
                mix(self.theme.accent, gpui::black(), 0.12 * h)
            } else {
                mix(surface::key().into(), surface::line().into(), h)
            })
            .text_color(if strong { gpui::white() } else { surface::ink().into() })
            .child(label.into());
        if !enabled {
            return el.opacity(0.45).capture_any_mouse_down(|_, _, cx| cx.stop_propagation());
        }
        self.feel(el.cursor_pointer(), key, cx)
    }

    /// A one-line text box; clicking it sends the keys there.
    pub(crate) fn field(&self, field: Field, id: &'static str, placeholder: &'static str, w: f32, cx: &mut Context<Self>) -> AnyElement {
        let active = self.active == field;
        let at_fault = matches!(field, Field::Mail(m) if self.mail_setup.fault == Some(m));
        let empty = self.text(field).is_empty();
        let accent = self.theme.accent;
        let shown: AnyElement = match self.fields.get(&field) {
            Some(f) if active => f.render(true, placeholder, surface::ink().into(), surface::muted().into(), Hsla { a: 0.25, ..accent }).into_any_element(),
            Some(f) if !empty && f.masked => div().truncate().child("\u{2022}".repeat(f.text.chars().count())).into_any_element(),
            Some(f) if !empty => div().truncate().child(SharedString::from(f.text.clone())).into_any_element(),
            _ if active => TextField::default().render(true, placeholder, surface::ink().into(), surface::muted().into(), accent).into_any_element(),
            _ => div().truncate().text_color(surface::muted()).child(placeholder).into_any_element(),
        };
        div()
            .id(id)
            .debug_selector(|| id.to_string())
            .w(px(w))
            .h(px(26.))
            .px(px(8.))
            .flex()
            .items_center()
            .overflow_hidden()
            .rounded(r(7.))
            .border_1()
            .border_color(if at_fault { surface::warn().into() } else if active { accent } else { surface::border().into() })
            .bg(surface::key())
            .text_size(px(12.5))
            .cursor_text()
            .capture_any_mouse_down(cx.listener(move |this, _, _, cx| this.focus_field(field, cx)))
            .child(shown)
            .into_any_element()
    }

    pub(crate) fn section(&self, title: &'static str) -> Item {
        if ascii() {
            return (HEADING, crate::theme::ascii::rule_label(title, surface::icon().into()).pt(px(16.)).pb(px(2.)).into_any_element());
        }
        self.heading(title.to_uppercase(), None)
    }

    pub(crate) fn heading(&self, title: String, right: Option<AnyElement>) -> Item {
        let el = div()
            .flex_none()
            .pt(px(14.))
            .pb(px(8.))
            .px(px(2.))
            .flex()
            .items_end()
            .justify_between()
            .child(div().text_size(px(10.5)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(surface::muted()).child(title))
            .children(right);
        (HEADING, el.into_any_element())
    }

    /// One setting: its label from the index, a hint, and the control.
    pub(crate) fn row(&self, id: &'static str, detail: &str, control: AnyElement) -> Item {
        debug_assert!(rows::find(id).is_some(), "{id} is not in ROWS");
        let flash = if self.flash == Some(id) { self.motion.get(("settings-flash", 0), Feel::Glide) } else { 0. };
        let detail = (!detail.is_empty()).then(|| SharedString::from(detail.to_string()));
        let el = div()
            .id(("row", rows::ROWS.iter().position(|r| r.id == id).unwrap_or(0)))
            .debug_selector(|| format!("row:{id}"))
            .min_h(px(48.))
            .py(px(10.))
            .mx(px(-8.))
            .px(px(8.))
            .rounded(r(8.))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(14.))
            .bg(fade(self.theme.accent, 0.16 * flash.clamp(0., 1.)))
            .children(featured_icon(id).filter(|_| !ascii()).map(super::icon_tile))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(div().text_size(px(13.5)).child(rows::label(id)))
                    .children(detail.map(|d| div().text_size(px(11.5)).text_color(surface::muted()).child(d))),
            )
            .child(div().flex_none().max_w(px(460.)).flex().justify_end().child(control));
        (Some(id), el.into_any_element())
    }

    /// A line under a row (an exception, a shortcut); not in the index.
    pub(crate) fn sub_row(&self, selector: String, left: AnyElement, right: AnyElement) -> Item {
        let el = div()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector)
            .min_h(px(44.))
            .py(px(8.))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(12.))
            .child(div().flex_1().min_w_0().truncate().text_size(px(13.)).child(left))
            .child(div().flex_none().flex().items_center().gap(px(8.)).child(right));
        (None, el.into_any_element())
    }

    pub(crate) fn link_row(
        &self,
        selector: String,
        leading: Option<AnyElement>,
        left: AnyElement,
        trailing: Option<AnyElement>,
        open: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let key = ("link-row", std::hash::BuildHasher::hash_one(&std::hash::BuildHasherDefault::<std::hash::DefaultHasher>::default(), &selector));
        let h = self.motion.get(key, Feel::Hover);
        let el = div()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector)
            .min_h(px(52.))
            .py(px(8.))
            .mx(px(-8.))
            .px(px(8.))
            .rounded(r(8.))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(12.))
            .bg(fade(surface::key().into(), 0.6 * h))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| open(this, cx)))
            .children(leading)
            .child(div().flex_1().min_w_0().child(left))
            .children(trailing.map(|t| div().flex_none().flex().items_center().gap(px(8.)).child(t)))
            .child(icon("chevron-right", 15., mix(surface::muted().into(), surface::icon().into(), h)));
        self.feel(el, key, cx)
    }

    pub(crate) fn note(&self, text: impl Into<SharedString>) -> Item {
        (None, div().py(px(12.)).text_size(px(12.)).text_color(surface::muted()).child(text.into()).into_any_element())
    }

    /// The Spaces of the per-Space tabs, to pick from.
    pub(crate) fn space_picker(&self, right: Option<AnyElement>, cx: &mut Context<Self>) -> Item {
        let b = self.browser.read(cx);
        let options: Vec<(SpaceId, SharedString)> = b
            .session
            .spaces()
            .iter()
            .filter(|s| !s.ephemeral)
            .map(|s| (s.id, SharedString::from(format!("{} {}", s.icon, s.name))))
            .collect();
        let el = div()
            .flex_none()
            .pb(px(6.))
            .flex()
            .items_center()
            .gap(px(12.))
            .child(div().text_size(px(12.5)).text_color(surface::muted()).child("Space"))
            .child(self.segments_with("space-picker", options, self.space, |this, id, cx| this.pick_space(id, cx), cx))
            .child(div().flex_1())
            .children(right);
        (BARE, el.into_any_element())
    }

    /// Five or more options: the one chosen, and a menu of all of them on click.
    pub(crate) fn select<T: Copy + PartialEq + 'static>(
        &self,
        id: &'static str,
        options: Vec<(T, SharedString)>,
        on: T,
        pick: impl Fn(&mut Self, T, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = (id, 0);
        let h = self.motion.get(key, Feel::Hover);
        let shown = options.iter().find(|(v, _)| *v == on).map(|(_, l)| l.clone()).unwrap_or_default();
        let pick = std::rc::Rc::new(pick);
        let el = div()
            .id(id)
            .debug_selector(|| id.to_string())
            .h(px(28.))
            .pl(px(11.))
            .pr(px(8.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(r(8.))
            .bg(mix(surface::key().into(), surface::line().into(), h))
            .text_size(px(12.5))
            .cursor_pointer()
            .child(shown)
            .child(icon("chevron-down", 13., surface::icon().into()))
            .on_click(cx.listener(move |_, e: &gpui::ClickEvent, window, cx| {
                let Some(crate::input::Menus(show)) = cx.try_global::<crate::input::Menus>().cloned() else { return };
                let items = options
                    .iter()
                    .enumerate()
                    .map(|(i, (v, label))| baa_web::MenuItem::Action { label: label.to_string(), enabled: true, checked: *v == on, id: i })
                    .collect();
                let values: Vec<T> = options.iter().map(|(v, _)| *v).collect();
                let (view, pick) = (cx.entity().downgrade(), pick.clone());
                show(e.position(), items, window, cx, Box::new(move |picked, _, cx| {
                    let Some(value) = picked.and_then(|i| values.get(i).copied()) else { return };
                    view.update(cx, |this, cx| {
                        pick(this, value, cx);
                        cx.notify();
                    })
                    .ok();
                }));
            }));
        self.feel(el, key, cx).into_any_element()
    }
}

pub(crate) fn labeled(title: impl Into<SharedString>, detail: Option<AnyElement>) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(div().truncate().text_size(px(13.5)).child(title.into()))
        .children(detail.map(|d| div().truncate().text_size(px(11.5)).text_color(surface::muted()).child(d)))
        .into_any_element()
}

/// A round badge: `text`'s first letter, or an icon, on `colour`.
pub(crate) fn avatar(text: &str, icon_name: Option<&'static str>, colour: u32, size: f32) -> AnyElement {
    let letter: String = text.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_default();
    div()
        .size(px(size))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(r(size / 2.))
        .bg(gpui::rgb(colour))
        .text_color(gpui::white())
        .text_size(px(size * 0.44))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .map(|d| match icon_name {
            Some(name) => d.child(icon(name, size * 0.5, gpui::white())),
            None => d.child(letter),
        })
        .into_any_element()
}

fn featured_icon(id: &str) -> Option<&'static str> {
    Some(match id {
        "default_browser" => "globe",
        "on_launch" => "power",
        "archive" => "archive",
        "appearance" => "sun-moon",
        "chrome" => "panel-left",
        "zoom" => "zoom-in",
        "cookies" => "cookie",
        "https" => "shield-check",
        "dns" => "server",
        "mail_enabled" => "mail",
        _ => return None,
    })
}
