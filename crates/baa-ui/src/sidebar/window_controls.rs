//! The sidebar toggle and back, forward and reload.

use baa_web::{PageHandle, WebHost};
use gpui::{div, prelude::*, px, Context, Div, Stateful, Window};

use crate::{browser::Browser, motion::Feel, theme::Theme};

impl<H: WebHost> Browser<H> {
    /// `room` for the traffic lights, then the sidebar toggle and back/forward/reload;
    /// `spread`: navigation at the far end, as in Arc's sidebar.
    pub(crate) fn render_window_controls(&self, theme: &Theme, spread: bool, room: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let page = self
            .active_tab()
            .and_then(|id| self.pages.get(&id))
            .map(|(p, _)| p.read(cx));
        let (back, fwd, loading) = page.map_or((false, false, false), |p| {
            (p.can_go_back(), p.can_go_forward(), p.is_loading())
        });
        let has_page = page.is_some();
        let spin = self.motion.get(("reload-spin", 0), Feel::Glide) * std::f32::consts::TAU;
        let button = |id: &'static str, name: &'static str, enabled: bool, cx: &mut Context<Self>| {
            // Back and forward lean the way they go; reload turns once per click.
            let lean = match id {
                "back" => -2.,
                "forward" => 2.,
                _ => 0.,
            };
            let turn = if id == "reload" { spin } else { 0. };
            self.icon_button(id, name, enabled, lean, turn, theme, cx)
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        };
        // Back and forward: click to go, hold (or right-click) for history.
        let history = |id: &'static str, name: &'static str, enabled: bool, back: bool, cx: &mut Context<Self>| {
            button(id, name, enabled, cx).when(enabled, |d| {
                d.on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.nav_down(back, e.position, cx);
                    }),
                )
                .on_mouse_up(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, cx| this.nav_up(cx)),
                )
                .on_mouse_down(
                    gpui::MouseButton::Right,
                    cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
                        this.show_history(back, e.position, cx)
                    }),
                )
            })
        };
        let toggle = button("toggle-sidebar", "panel-left", true, cx).on_click(|_, window, cx| {
            window.dispatch_action(Box::new(crate::actions::ToggleSidebar), cx)
        });
        let back_button = history("back", "arrow-left", back, true, cx);
        let forward_button = history("forward", "arrow-right", fwd, false, cx);
        let reload = button("reload", if loading { "x" } else { "rotate-cw" }, has_page, cx).on_click(
            cx.listener(|this, _, window, cx| {
                this.motion.from(("reload-spin", 0), Feel::Glide, 0.0, 1.0);
                window.dispatch_action(Box::new(crate::actions::Reload), cx)
            }),
        );
        div()
            .when(spread, |d| d.flex_1())
            .flex()
            .items_center()
            .gap(px(8.))
            .when(room > 0., |d| d.child(div().w(px(room))))
            .child(toggle)
            .children(spread.then(|| div().flex_1()))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(back_button)
                    .child(forward_button)
                    .child(reload),
            )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn icon_button(
        &self,
        id: &'static str,
        name: &'static str,
        enabled: bool,
        lean: f32,
        turn: f32,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let key = (id, 0);
        let (h, p) = self.touch(key, enabled);
        self.wire(crate::controls::icon_well(div().id(id).debug_selector(move || id.into()), name, h, p, lean, turn, theme), key, enabled, cx)
    }
}

/// Empty toolbar space: drags the window; a double-click zooms it (macOS).
pub(crate) fn drag_or_zoom(_: &gpui::MouseDownEvent, window: &mut Window, _: &mut gpui::App) {
    if crate::motion::double_click(("toolbar", 0)) {
        window.zoom_window();
    } else {
        window.start_window_move();
    }
}
