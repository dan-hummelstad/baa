//! FLIP (PLAN.md §3, PLAN-dia.md Phase 7): a row is drawn where it was and springs to where
//! layout now puts it, so rows that make room, close a gap or change lists travel there.

use std::{cell::RefCell, collections::HashMap, rc::Rc, time::Instant};

use gpui::{
    point, px, AnyElement, App, Bounds, ElementId, GlobalElementId, InspectorElementId,
    IntoElement, LayoutId, Pixels, Point, Styled, Window,
};

use crate::motion::{Feel, Spring};

pub(crate) type FlipKey = (&'static str, u64);

struct Track {
    x: Spring,
    y: Spring,
    /// Its height, for a card's frame that glides as the rows do.
    h: Spring,
    /// A row new to the sidebar fades in while the rows around it make room.
    appear: Spring,
    /// The frame it was last drawn in.
    frame: u64,
    placed: bool,
}

#[derive(Default)]
pub(crate) struct Flips {
    tracks: HashMap<FlipKey, Track>,
    frame: u64,
    last: Option<Instant>,
    /// Where the rows being drawn are measured from: their list's top, so scrolling moves none.
    origin: Point<Pixels>,
    /// How far the flips around the one being laid out are drawn from their place, and how
    /// far they were where `origin` was taken.
    lifted: Point<Pixels>,
    base: Point<Pixels>,
    /// Everything jumps this frame: something else is already animating the layout.
    pub(super) snap: bool,
    /// A dropped row starts from where its preview was let go, in window coordinates, in the
    /// frame after the drop.
    landing: Option<(FlipKey, Point<Pixels>, u64)>,
}

impl Flips {
    /// Starts a frame: advances every spring and forgets rows that were not drawn in the last
    /// one. True while one is still moving.
    pub(super) fn tick(&mut self, now: Instant, reduce: bool) -> bool {
        let dt = self
            .last
            .map_or(0., |last| now.saturating_duration_since(last).as_secs_f32());
        self.last = Some(now);
        self.frame += 1;
        let frame = self.frame;
        self.landing = self.landing.filter(|(_, _, at)| frame <= at + 1);
        self.tracks.retain(|_, t| t.frame + 1 >= frame);
        let mut moving = false;
        for t in self.tracks.values_mut() {
            moving |= t.x.tick(dt, reduce) | t.y.tick(dt, reduce) | t.h.tick(dt, reduce) | t.appear.tick(dt, reduce);
        }
        moving
    }

    pub(super) fn land(&mut self, key: FlipKey, from: Point<Pixels>) {
        self.landing = Some((key, from, self.frame));
    }

    /// Marks `key` drawn this frame; how far it has faded in.
    pub(super) fn appear(&mut self, key: FlipKey) -> f32 {
        let (frame, shown) = (
            self.frame,
            self.frame <= 1 || self.landing.is_some_and(|(k, _, _)| k == key),
        );
        let t = self.tracks.entry(key).or_insert_with(|| {
            let mut appear = Spring::feel(Feel::Firm, if shown { 1. } else { 0. });
            appear.set_target(1.);
            Track {
                x: Spring::feel(Feel::FirmFast, 0.),
                y: Spring::feel(Feel::FirmFast, 0.),
                h: Spring::feel(Feel::FirmFast, 0.),
                appear,
                frame,
                placed: false,
            }
        });
        t.frame = frame;
        t.appear.value().clamp(0., 1.)
    }

    /// `key`'s height as layout last gave it.
    pub(super) fn height(&self, key: FlipKey) -> Option<f32> {
        self.tracks.get(&key).filter(|t| t.placed).map(|t| t.h.target())
    }

    /// `key`'s height on its way to its new one, while it is on its way.
    pub(super) fn gliding_height(&self, key: FlipKey) -> Option<f32> {
        let t = self.tracks.get(&key).filter(|t| t.placed && !self.snap)?;
        ((t.h.value() - t.h.target()).abs() > 0.5).then(|| t.h.value())
    }

    /// Where `key` is drawn, from where layout put it (`at`, in the window, `h` tall).
    fn place(&mut self, key: FlipKey, at: Point<Pixels>, h: f32, window: &mut Window) -> Point<Pixels> {
        let rel = at - self.origin - (self.lifted - self.base);
        let (x, y) = (f32::from(rel.x), f32::from(rel.y));
        let landing = self
            .landing
            .filter(|(k, _, _)| *k == key)
            .map(|(_, from, _)| from - self.origin);
        let Some(t) = self.tracks.get_mut(&key) else {
            return Point::default();
        };
        if !t.placed || self.snap {
            t.h.snap(h);
        } else if t.h.target() != h {
            t.h.set_target(h);
            window.request_animation_frame();
        }
        if !t.placed {
            t.placed = true;
            match landing {
                // A short settle into its place, with a little bounce.
                Some(from) => {
                    self.landing = None;
                    (t.x, t.y) = (
                        Spring::feel(Feel::Springy, f32::from(from.x)),
                        Spring::feel(Feel::Springy, f32::from(from.y)),
                    );
                    t.x.set_target(x);
                    t.y.set_target(y);
                    window.request_animation_frame();
                }
                None => {
                    t.x.snap(x);
                    t.y.snap(y);
                }
            }
        } else if self.snap {
            t.x.snap(x);
            t.y.snap(y);
        } else if t.x.target() != x || t.y.target() != y {
            t.x.set_target(x);
            t.y.set_target(y);
            window.request_animation_frame();
        }
        point(px(t.x.value() - x), px(t.y.value() - y))
    }
}

/// Marks where the rows that follow are measured from. Drawn first in their list.
pub(super) fn flip_origin(flips: &Rc<RefCell<Flips>>) -> impl IntoElement {
    let flips = flips.clone();
    gpui::canvas(
        move |bounds: Bounds<Pixels>, _, _| {
            let mut flips = flips.borrow_mut();
            (flips.origin, flips.base) = (bounds.origin, flips.lifted);
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_0()
}

pub(super) struct Flip {
    pub(super) key: FlipKey,
    pub(super) flips: Rc<RefCell<Flips>>,
    pub(super) child: AnyElement,
}

impl IntoElement for Flip {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl gpui::Element for Flip {
    type RequestLayoutState = ();
    type PrepaintState = ();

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
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let offset = self
            .flips
            .borrow_mut()
            .place(self.key, bounds.origin, f32::from(bounds.size.height), window);
        self.flips.borrow_mut().lifted += offset;
        window.with_element_offset(offset, |window| self.child.prepaint(window, cx));
        self.flips.borrow_mut().lifted -= offset;
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}
