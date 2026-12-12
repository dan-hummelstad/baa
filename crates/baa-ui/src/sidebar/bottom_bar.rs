//! Library, the Space dots, and New Space under the lists.

use baa_model::Zone;
use baa_web::WebHost;
use gpui::{div, prelude::*, px, Context, Div, DragMoveEvent, SharedString};

use super::DraggedTab;
use crate::{
    browser::{feel, Browser, SPACE_DOT},
    motion::Feel,
    theme::{ascii, fade, r, Theme},
};

impl<H: WebHost> Browser<H> {
    pub(crate) fn render_space_dots(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let dots: Vec<_> = self
            .session
            .spaces()
            .iter()
            .map(|space| {
                let id = space.id;
                let key = ("space", id.0);
                let (h, p) = (self.motion.get(key, Feel::Hover), self.motion.get(key, Feel::Press));
                let sel = self.motion.get(("space-sel", id.0), Feel::Glide).clamp(0.0, 1.0);
                let hover = theme.glass;
                let dot = div()
                    .id(("space", id.0))
                    .debug_selector(move || format!("space-{}", id.0))
                    .size(px(SPACE_DOT))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(r(6.))
                    .bg(fade(theme.hover, h * (1. - sel)))
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.go_to_space(id, window, cx)),
                    )
                    .drag_over::<DraggedTab>(move |s, _, _, _| s.bg(hover))
                    .on_drop(cx.listener(move |this, d: &DraggedTab, window, cx| {
                        this.session.move_tab(d.id, id, Zone::Today, 0);
                        this.sync(window, cx);
                    }))
                    .child(
                        div()
                            // Emoji are text: size stands in for scale.
                            .text_size(px(14. * (1. + 0.12 * h - 0.15 * p)))
                            .opacity(0.45 + 0.55 * sel.max(h * 0.6))
                            .child(SharedString::from(space.icon.clone())),
                    );
                feel(dot, key, cx)
            })
            .collect();
        // One pill that slides to the active Space rather than a highlight per dot.
        let pill = div()
            .absolute()
            .top_0()
            .left(px(self.motion.get(("space-pill", 0), Feel::Glide)))
            .size(px(SPACE_DOT))
            .rounded(r(6.))
            .when(ascii(), |d| {
                let bracket = |c: &'static str| div().absolute().top(px(3.)).text_color(theme.accent).child(c);
                d.bg(theme.glass_strong)
                    .child(bracket("[").left(px(-4.)))
                    .child(bracket("]").right(px(-4.)))
            });
        div().relative().flex().child(pill).children(dots)
    }

    /// Library, the Space dots, and New Space.
    pub(super) fn render_bottom_bar(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let plus_turn = self.motion.get(("add-space", 0), Feel::Hover) * std::f32::consts::FRAC_PI_2;
        // A download's icon is thrown at this button; it hops when one sinks in.
        let at = self.library_at.clone();
        let hop = self.motion.get(("download-hop", 1), Feel::Glide);
        let library = self
            .pressable(("library", 0), crate::controls::Look::Icon("archive"), true, theme, cx)
            .relative()
            .top(px(-4. * hop))
            .child(gpui::canvas(move |bounds, _, _| at.set(bounds), |_, _, _, _| {}).absolute().size_full())
            .on_click(cx.listener(|this, _, window, cx| this.open_library_last(window, cx)));
        let add = self
            .icon_button("add-space", "plus", true, 0., plus_turn, theme, cx)
            .on_click(cx.listener(|this, _, window, cx| this.new_space(window, cx)));
        let row = div()
            .h(px(32.))
            .px(px(2.))
            .flex()
            .items_center()
            .when(ascii(), |d| d.border_t_1().border_color(crate::theme::ascii::rule()))
            .child(library)
            .child(div().flex_1().flex().justify_center().child(self.render_space_dots(theme, cx)))
            .child(add);
        div()
            .id("bottom-bar")
            .flex_none()
            .flex()
            .flex_col()
            .on_scroll_wheel(cx.listener(|this, e, window, cx| this.on_bottom_bar_scroll(e, window, cx)))
            // A tab dropped on a Space goes there: no gap in this Space's lists.
            .on_drag_move(cx.listener(|this, e: &DragMoveEvent<DraggedTab>, _, cx| {
                if e.bounds.contains(&e.event.position) {
                    this.aim_drop(None, cx);
                }
            }))
            .on_drag_move(cx.listener(|this, e: &DragMoveEvent<super::DraggedFolder>, _, cx| {
                if e.bounds.contains(&e.event.position) {
                    this.aim_drop(None, cx);
                }
            }))
            .child(row)
    }
}
