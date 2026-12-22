//! The element a page renders as, and the mouse it forwards.

use std::rc::Rc;

use gpui::{
    relative, App, Bounds, DispatchPhase, Element, ElementId, FocusHandle, GlobalElementId, Hitbox, HitboxBehavior,
    InspectorElementId, IntoElement, LayoutId, MouseDownEvent, Pixels, Style, Window,
};
#[cfg(target_os = "macos")]
use gpui::{MouseMoveEvent, MouseUpEvent, ScrollWheelEvent};

use super::{native, Shared};

/// Where the page goes: moves the native view to the laid-out rect and makes
/// gpui's layer transparent over it.
pub(super) struct PageSlot {
    pub(super) shared: Rc<Shared>,
    pub(super) focus_handle: FocusHandle,
    pub(super) corner_radius: f32,
    pub(super) square_corners: u8,
}

impl IntoElement for PageSlot {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for PageSlot {
    type RequestLayoutState = ();
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        _: &mut App,
    ) -> Hitbox {
        let visible = bounds.intersect(&window.content_mask().bounds);
        if visible.size.width > Pixels::ZERO && visible.size.height > Pixels::ZERO {
            if self.shared.container.place(bounds, visible) {
                window.request_animation_frame();
            }
        } else {
            self.shared.container.set_hidden(true);
        }
        window.insert_hitbox(bounds, HitboxBehavior::Normal)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        hitbox: &mut Hitbox,
        window: &mut Window,
        _: &mut App,
    ) {
        native::punch(window, bounds, self.corner_radius, self.square_corners);

        let (shared, hit, focus) = (self.shared.clone(), hitbox.clone(), self.focus_handle.clone());
        window.on_mouse_event(move |_: &MouseDownEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble && hit.is_hovered(window) {
                #[cfg(target_os = "macos")]
                shared.mouse.drag.set(native::forward_current_event(shared.container.page(), None));
                window.focus(&focus, cx);
                shared.run(|core, tab| (core.tab_focus)(tab));
            }
        });
        #[cfg(target_os = "macos")]
        self.forward_mouse(hitbox, window);
        // Windows gives the page its mouse; the container only learns what is over it.
        #[cfg(target_os = "windows")]
        self.shared.container.follow(hitbox, &self.focus_handle, window);
    }
}

#[cfg(target_os = "macos")]
impl PageSlot {
    /// gpui hit-tests (overlays drawn over the page keep the mouse); the
    /// page gets the original NSEvent, so Chromium sees real clicks,
    /// trackpad phases and momentum. A drag stays with the view it started on.
    fn forward_mouse(&self, hitbox: &Hitbox, window: &mut Window) {
        let (shared, hit) = (self.shared.clone(), hitbox.clone());
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, _| {
            if phase != DispatchPhase::Bubble {
                return;
            }
            if let Some(view) = shared.mouse.drag.take().filter(|_| event.pressed_button.is_some()) {
                // gpui repeats a held drag from a timer, with no NSEvent to hand on: the
                // target stays, or the release would never reach the page.
                let sent = native::forward_current_event(shared.container.page(), Some(&view));
                shared.mouse.drag.set(sent.or(Some(view)));
                return;
            }
            // Moves over the page, and the first one off it so hover ends.
            let over = hit.is_hovered(window);
            if over || shared.mouse.inside.get() {
                shared.mouse.inside.set(over);
                native::forward_current_event(shared.container.page(), None);
            }
        });
        let shared = self.shared.clone();
        window.on_mouse_event(move |_: &MouseUpEvent, phase, _, _| {
            if phase == DispatchPhase::Bubble {
                if let Some(view) = shared.mouse.drag.take() {
                    native::forward_current_event(shared.container.page(), Some(&view));
                }
            }
        });
        let (shared, hit) = (self.shared.clone(), hitbox.clone());
        window.on_mouse_event(move |_: &ScrollWheelEvent, phase, window, _| {
            if phase == DispatchPhase::Bubble && hit.should_handle_scroll(window) {
                native::forward_current_event(shared.container.page(), None);
            }
        });
    }
}
