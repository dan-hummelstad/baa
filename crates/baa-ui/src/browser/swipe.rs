//! Safari's history swipe: two fingers over the page slide it aside to show the
//! page before it as a sheet beneath (back), or pull the next page in over it
//! from the right (forward). The engine tracks the gesture and navigates when
//! the fingers lift; this only draws it. While the swipe settles, the page it
//! went to takes its picture's place, so the page is live when the swipe ends.

use std::{sync::Arc, time::Duration};

use baa_web::{SwipePhase, SwipePicture};
use gpui::{img, AnyElement, ObjectFit, RenderImage, StyledImage};

use super::*;

/// How far the page beneath trails behind, as a share of the width (Safari's parallax).
const TRAIL: f32 = 0.3;
/// The page the swipe went to replaces its picture this long after it commits, so its
/// first frame is up. A finished swipe whose navigation never commits lets go after `HOLD_MAX`.
const HOLD: Duration = Duration::from_millis(100);
const HOLD_MAX: Duration = Duration::from_millis(1500);

pub(crate) struct HistorySwipe {
    tab: TabId,
    forward: bool,
    amount: f32,
    /// The page the swipe goes to, as it was left.
    to: Option<Arc<RenderImage>>,
    /// The page it leaves, once the fingers lifted.
    from: Option<Arc<RenderImage>>,
    released: bool,
    /// The tab's page is the one the swipe went to, drawn: it is shown, not its picture.
    landed: bool,
    /// Settled before the page landed: the picture covers the page until it does.
    done: bool,
    /// Which swipe a timer belongs to.
    started: Instant,
}

impl<H: WebHost> Browser<H> {
    pub(super) fn on_swipe(&mut self, tab: TabId, phase: &SwipePhase, forward: bool, amount: f32, cx: &mut Context<Self>) {
        match phase {
            SwipePhase::Began(picture) => {
                self.end_swipe(None);
                if Some(tab) == self.active_tab() {
                    let to = picture.as_ref().and_then(render_image);
                    let started = Instant::now();
                    self.history_swipe =
                        Some(HistorySwipe { tab, forward, amount, to, from: None, released: false, landed: false, done: false, started });
                }
            }
            SwipePhase::Changed => {
                if let Some(s) = self.history_swipe.as_mut().filter(|s| s.tab == tab && !s.done) {
                    s.amount = amount;
                }
            }
            SwipePhase::Released(picture) => {
                if let Some(s) = self.history_swipe.as_mut().filter(|s| s.tab == tab) {
                    s.released = true;
                    s.amount = amount;
                    s.from = picture.as_ref().and_then(render_image);
                }
            }
            SwipePhase::Landed => self.swipe_landed(tab, cx),
            SwipePhase::Done => {
                let Some(s) = self.history_swipe.as_mut().filter(|s| s.tab == tab) else { return };
                if s.landed {
                    self.end_swipe(None);
                } else {
                    s.done = true;
                    s.amount = 1.0;
                    Self::clear_swipe_after(s.started, HOLD_MAX, cx);
                }
            }
            SwipePhase::Cancelled => {
                if self.history_swipe.as_ref().is_some_and(|s| s.tab == tab) {
                    self.end_swipe(None);
                }
            }
        }
        cx.notify();
    }

    /// Once the page the swipe went to has drawn, it takes the place of its picture.
    fn swipe_landed(&mut self, tab: TabId, cx: &mut Context<Self>) {
        let Some(started) = self.history_swipe.as_ref().filter(|s| s.tab == tab && s.released).map(|s| s.started) else { return };
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(HOLD).await;
            this.update(cx, |this, cx| {
                let Some(s) = this.history_swipe.as_mut().filter(|s| s.started == started) else { return };
                s.landed = true;
                if s.done {
                    this.end_swipe(None);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn clear_swipe_after(started: Instant, wait: Duration, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update(cx, |this, cx| {
                this.end_swipe(Some(started));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Ends the swipe (only `started`'s, if given). Its pictures leave the atlas on the next frame.
    fn end_swipe(&mut self, started: Option<Instant>) {
        if started.is_some_and(|t| self.history_swipe.as_ref().is_none_or(|s| s.started != t)) {
            return;
        }
        if let Some(s) = self.history_swipe.take() {
            self.stale_pictures.extend(s.to.into_iter().chain(s.from));
        }
    }

    /// The page with the swipe around it: what it slides over or under.
    pub(super) fn render_swipe(&mut self, content: AnyElement, window: &mut Window) -> Div {
        for picture in self.stale_pictures.drain(..) {
            window.drop_image(picture).ok();
        }
        let frame = div().relative().flex_1().min_h_0().min_w_0().overflow_hidden();
        let layer = || div().absolute().top_0().bottom_0().w_full();
        let Some(s) = self.history_swipe.as_ref().filter(|s| Some(s.tab) == self.active_tab()) else {
            return frame.child(layer().child(content));
        };
        let sheet = |picture: &Option<Arc<RenderImage>>| -> AnyElement {
            match picture.clone() {
                Some(picture) => img(picture).size_full().object_fit(ObjectFit::Fill).into_any_element(),
                None => div().size_full().bg(gpui::white()).into_any_element(),
            }
        };
        if s.done {
            return frame.child(layer().child(content)).child(div().absolute().inset_0().occlude().child(sheet(&s.to)));
        }
        let (leaving, arriving) = if s.landed { (sheet(&s.from), content) } else { (content, sheet(&s.to)) };
        let a = s.amount;
        let edge = || vec![shadow(gpui::black().opacity(0.25), 0., 16.)];
        let dim = |alpha: f32| div().absolute().inset_0().bg(gpui::black().opacity(0.2 * alpha));
        if s.forward {
            // The next page comes in over this one from the right.
            frame
                .child(layer().child(leaving))
                .child(dim(a))
                .child(layer().left(relative(1.0 - a)).shadow(edge()).child(arriving))
        } else {
            // The page slides right off the previous one, which trails in from the left.
            frame
                .child(layer().left(relative(-(1.0 - a) * TRAIL)).child(arriving).child(dim(1.0 - a)))
                .child(layer().left(relative(a)).shadow(edge()).child(leaving))
        }
    }
}

/// The engine's BGRA rows as a gpui image (gpui wants BGRA in its "RGBA" frames).
fn render_image(p: &SwipePicture) -> Option<Arc<RenderImage>> {
    let buffer = image::RgbaImage::from_raw(p.width, p.height, p.bgra.to_vec())?;
    Some(Arc::new(RenderImage::new([image::Frame::new(buffer)])))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use baa_model::Store;
    use baa_web::{PageEvent, SwipePhase, SwipePicture};
    use gpui::{Entity, TestAppContext, VisualTestContext};

    use crate::{mock::MockHost, Browser};

    fn browser(cx: &mut TestAppContext) -> (Entity<Browser<MockHost>>, &mut VisualTestContext) {
        cx.update(crate::init);
        let (b, cx) = cx.add_window_view(|window, cx| Browser::new(MockHost::new(cx), Store::open(":memory:").unwrap(), window, cx));
        cx.simulate_keystrokes("secondary-t");
        cx.simulate_input("a.example");
        cx.simulate_keystrokes("enter");
        (b, cx)
    }

    fn emit(b: &Entity<Browser<MockHost>>, event: PageEvent, cx: &mut VisualTestContext) {
        let page = b.read_with(cx, |b, _| b.pages.get(&b.active_tab().unwrap()).unwrap().0.clone());
        page.update(cx, |_, cx| cx.emit(event));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }

    fn swipe(b: &Entity<Browser<MockHost>>, phase: SwipePhase, amount: f32, cx: &mut VisualTestContext) {
        emit(b, PageEvent::Swipe { phase, forward: false, amount }, cx);
    }

    fn state(b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext) -> Option<(f32, bool, bool)> {
        b.read_with(cx, |b, _| b.history_swipe.as_ref().map(|s| (s.amount, s.landed, s.done)))
    }

    fn picture() -> Option<SwipePicture> {
        Some(SwipePicture { width: 2, height: 1, bgra: Arc::new(vec![255; 8]) })
    }

    fn land(b: &Entity<Browser<MockHost>>, cx: &mut VisualTestContext) {
        swipe(b, SwipePhase::Landed, 1.0, cx);
        cx.executor().advance_clock(super::HOLD);
        cx.run_until_parked();
    }

    #[gpui::test]
    fn the_page_is_live_as_soon_as_the_swipe_settles(cx: &mut TestAppContext) {
        let (b, cx) = browser(cx);
        swipe(&b, SwipePhase::Began(picture()), 0.0, cx);
        swipe(&b, SwipePhase::Changed, 0.4, cx);
        assert_eq!(state(&b, cx), Some((0.4, false, false)));
        swipe(&b, SwipePhase::Released(picture()), 0.5, cx);
        land(&b, cx);
        swipe(&b, SwipePhase::Changed, 0.8, cx);
        assert_eq!(state(&b, cx), Some((0.8, true, false)), "the page it went to slides in place of its picture");
        swipe(&b, SwipePhase::Done, 1.0, cx);
        assert_eq!(state(&b, cx), None, "settled: nothing over the page");
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        assert!(b.read_with(cx, |b, _| b.stale_pictures.is_empty()), "both pictures left the atlas");
    }

    #[gpui::test]
    fn a_page_slower_than_the_swipe_is_covered_by_its_picture_until_it_draws(cx: &mut TestAppContext) {
        let (b, cx) = browser(cx);
        swipe(&b, SwipePhase::Began(picture()), 0.0, cx);
        swipe(&b, SwipePhase::Released(picture()), 0.6, cx);
        swipe(&b, SwipePhase::Done, 1.0, cx);
        assert_eq!(state(&b, cx), Some((1.0, false, true)));
        land(&b, cx);
        assert_eq!(state(&b, cx), None);
    }

    #[gpui::test]
    fn a_cancelled_swipe_leaves_the_page_as_it_was(cx: &mut TestAppContext) {
        let (b, cx) = browser(cx);
        swipe(&b, SwipePhase::Began(None), 0.0, cx);
        swipe(&b, SwipePhase::Changed, 0.2, cx);
        assert_eq!(state(&b, cx), Some((0.2, false, false)), "no picture: a blank sheet");
        swipe(&b, SwipePhase::Cancelled, 0.0, cx);
        assert_eq!(state(&b, cx), None);
    }

    #[gpui::test]
    fn a_finished_swipe_that_never_lands_still_lets_go(cx: &mut TestAppContext) {
        let (b, cx) = browser(cx);
        swipe(&b, SwipePhase::Began(None), 0.0, cx);
        swipe(&b, SwipePhase::Released(None), 0.6, cx);
        swipe(&b, SwipePhase::Done, 1.0, cx);
        cx.executor().advance_clock(super::HOLD_MAX);
        cx.run_until_parked();
        assert_eq!(state(&b, cx), None);
    }
}
