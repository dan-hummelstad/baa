//! The sidebar toggle and back, forward and reload.

use baa_web::{PageHandle, WebHost};
use gpui::{div, prelude::*, px, Context, Div, Hsla, Stateful, Window, WindowControlArea};

use crate::{browser::Browser, motion::Feel, os::MAC, theme::{fade, Theme}};

impl<H: WebHost> Browser<H> {
    /// `room` for the traffic lights (macOS), then the sidebar toggle and back/forward/reload;
    /// `spread`: navigation at the far end, as in Arc's sidebar.
    pub(crate) fn render_window_controls(&self, theme: &Theme, spread: bool, room: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let page = self.active_page().map(|p| p.read(cx));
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
            .when(MAC && room > 0., |d| d.child(div().w(px(room))))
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

/// Empty toolbar space drags the window, and a double-click zooms it. Windows does both itself
/// for an area it is told is the caption.
pub(crate) fn drag_strip<E: InteractiveElement>(el: E) -> E {
    if MAC {
        el.on_mouse_down(gpui::MouseButton::Left, drag_or_zoom)
    } else {
        el.window_control_area(WindowControlArea::Drag)
    }
}

/// The height of [`title_strip`]: a caption button's, as Windows 11 draws them. The window's
/// content starts under it.
pub(crate) const CAPTION_H: f32 = if MAC { 0. } else { 32. };
const CAPTION_W: f32 = 46.;

/// Windows' title strip across the top of the browser window, whose titlebar baa draws: the
/// title in the middle, then minimize, maximize and close. gpui tells Windows which is which,
/// so it drags the window, does the buttons' work, and shows its snap menu over maximize.
/// Above everything else: a window can be closed whatever is open in it.
pub(crate) fn title_strip(title: &str, theme: &Theme, window: &Window) -> Option<Div> {
    let button = |id: &'static str, glyph: &'static str, area, hover: Hsla, ink: Hsla| {
        div()
            .id(id)
            .debug_selector(move || id.into())
            .occlude()
            .window_control_area(area)
            .w(px(CAPTION_W))
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .hover(move |d| d.bg(hover).text_color(ink))
            .child(glyph)
    };
    let hover = fade(theme.ink, 0.1);
    let (max, close_red) = (if window.is_maximized() { "\u{e923}" } else { "\u{e922}" }, gpui::rgb(0xC42B1C).into());
    (!MAC).then(|| {
        drag_strip(div())
            .debug_selector(|| "title-strip".into())
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(px(CAPTION_H))
            .flex()
            .justify_end()
            .child(
                // As far from the left edge as the buttons take at the right, so it is centred.
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(px(3. * CAPTION_W))
                    .right(px(3. * CAPTION_W))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(12.))
                    .text_color(theme.ink_muted)
                    .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(title.to_owned())),
            )
            .child(
                div()
                    .h_full()
                    .flex()
                    // On Windows 10 and 11 alike; 11's own Fluent font has the same code points.
                    .font_family("Segoe MDL2 Assets")
                    .text_size(px(10.))
                    .text_color(theme.ink)
                    .child(button("caption-minimize", "\u{e921}", WindowControlArea::Min, hover, theme.ink))
                    .child(button("caption-maximize", max, WindowControlArea::Max, hover, theme.ink))
                    .child(button("caption-close", "\u{e8bb}", WindowControlArea::Close, close_red, gpui::white())),
            )
    })
}

fn drag_or_zoom(_: &gpui::MouseDownEvent, window: &mut Window, _: &mut gpui::App) {
    if crate::motion::double_click(("toolbar", 0)) {
        window.zoom_window();
    } else {
        window.start_window_move();
    }
}
