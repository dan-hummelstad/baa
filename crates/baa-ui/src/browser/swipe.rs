//! Safari's history swipe: two fingers over the page slide it aside to show the
//! page before it as a sheet beneath (back), or pull the next page in over it
//! from the right (forward). The engine tracks the gesture and navigates, early
//! in the swipe where it can; this only draws it.

use std::{sync::Arc, time::Duration};

use baa_web::{SwipePhase, SwipePicture};
use gpui::{img, AnyElement, ObjectFit, RenderImage, StyledImage};

use super::*;

/// How far the page beneath trails behind, as a share of the width (Safari's parallax).
const TRAIL: f32 = 0.3;
/// The picture of a page stays over it this long after it commits, so its first
/// frame is up; at most `HOLD_MAX` once the swipe is over.
const HOLD: Duration = Duration::from_millis(150);
const HOLD_MAX: Duration = Duration::from_millis(1500);

pub(crate) struct HistorySwipe {
    tab: TabId,
    forward: bool,
    amount: f32,
    /// The page the swipe goes to.
    picture: Option<Arc<RenderImage>>,
    /// The page being left, once the tab went: this slides, and the tab's page is the other one.
    leaving: Option<Arc<RenderImage>>,
    /// The page it went to has drawn, so its picture no longer covers it.
    landed: bool,
    /// Over: the picture covers the page until the page it ended on has drawn.
    done: bool,
    /// The tab's address when it began.
    from: String,
    /// Which swipe a timer belongs to.
    started: Instant,
}

impl<H: WebHost> Browser<H> {
    pub(super) fn on_swipe(&mut self, tab: TabId, phase: &SwipePhase, forward: bool, amount: f32, cx: &mut Context<Self>) {
        match phase {
            SwipePhase::Began(picture) => {
                self.end_swipe();
                if let Some((page, _)) = self.pages.get(&tab).filter(|_| Some(tab) == self.active_tab()) {
                    self.history_swipe = Some(HistorySwipe {
                        tab,
                        forward,
                        amount,
                        picture: picture.as_ref().and_then(render_image),
                        leaving: None,
                        landed: false,
                        done: false,
                        from: page.read(cx).url(),
                        started: Instant::now(),
                    });
                }
            }
            SwipePhase::Changed => {
                if let Some(s) = self.history_swipe.as_mut().filter(|s| s.tab == tab && !s.done) {
                    s.amount = amount;
                }
            }
            SwipePhase::Went(picture) => {
                if let Some(s) = self.history_swipe.as_mut().filter(|s| s.tab == tab && !s.done) {
                    s.amount = amount;
                    s.leaving = render_image(picture);
                }
            }
            SwipePhase::Done => {
                let Some(s) = self.history_swipe.as_mut().filter(|s| s.tab == tab) else { return };
                if s.landed {
                    self.end_swipe();
                } else {
                    s.done = true;
                    Self::settle_swipe_after(s.started, HOLD_MAX, cx);
                }
            }
            SwipePhase::Cancelled => {
                let url = self.pages.get(&tab).map(|(page, _)| page.read(cx).url());
                let Some(s) = self.history_swipe.as_mut().filter(|s| s.tab == tab) else { return };
                if let Some(leaving) = s.leaving.take() {
                    self.stale_pictures.extend(s.picture.replace(leaving));
                    s.done = true;
                    // The timers of the page it went to are not this page's.
                    s.started = Instant::now();
                    let returned = url.as_ref() == Some(&s.from);
                    Self::settle_swipe_after(s.started, if returned { HOLD } else { HOLD_MAX }, cx);
                } else {
                    self.end_swipe();
                }
            }
        }
        cx.notify();
    }

    /// The tab's page changed: the picture over it goes once it has drawn.
    pub(super) fn swipe_landed(&mut self, tab: TabId, cx: &mut Context<Self>) {
        if let Some(s) = self.history_swipe.as_ref().filter(|s| s.tab == tab && (s.done || s.leaving.is_some())) {
            Self::settle_swipe_after(s.started, HOLD, cx);
        }
    }

    fn settle_swipe_after(started: Instant, wait: Duration, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update(cx, |this, cx| {
                match this.history_swipe.as_mut().filter(|s| s.started == started) {
                    Some(s) if s.done => this.end_swipe(),
                    Some(s) => s.landed = true,
                    None => return,
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Ends the swipe. Its pictures leave the atlas on the next frame.
    fn end_swipe(&mut self) {
        if let Some(s) = self.history_swipe.take() {
            self.stale_pictures.extend(s.picture.into_iter().chain(s.leaving));
        }
    }

    /// The page with the swipe around it: what it slides over or under.
    pub(super) fn render_swipe(&mut self, content: AnyElement, window: &mut Window) -> Div {
        for picture in self.stale_pictures.drain(..) {
            window.drop_image(picture).ok();
        }
        let area = div().relative().flex_1().min_h_0().min_w_0().overflow_hidden();
        let layer = |x: f32| div().absolute().top_0().bottom_0().w_full().left(relative(x));
        let sheet = |picture: &Option<Arc<RenderImage>>| match picture.clone() {
            Some(picture) => img(picture).size_full().object_fit(ObjectFit::Fill).into_any_element(),
            None => div().size_full().bg(gpui::white()).into_any_element(),
        };
        let Some(s) = self.history_swipe.as_ref().filter(|s| Some(s.tab) == self.active_tab()) else {
            return area.child(layer(0.0).child(content));
        };
        // The page itself is the one being left until the tab went, then the one it goes to,
        // which its picture covers until it draws.
        let went = s.leaving.is_some();
        let cover = (s.done || (went && !s.landed)).then(|| div().absolute().inset_0().occlude().child(sheet(&s.picture)));
        let page = |x: f32| layer(x).child(content).children(cover);
        if s.done {
            return area.child(page(0.0));
        }
        let a = s.amount;
        let other = |x: f32| layer(x).child(sheet(if went { &s.leaving } else { &s.picture }));
        // Back: the page being left slides right off the previous one, which trails in from the
        // left. Forward: the next page comes in over it from the right.
        let (under, shade, over) = if s.forward { (0.0, a, 1.0 - a) } else { (-(1.0 - a) * TRAIL, 1.0 - a, a) };
        let (under, over) = if went == s.forward { (other(under), page(over)) } else { (page(under), other(over)) };
        let dim = div().absolute().inset_0().bg(gpui::black().opacity(0.2 * shade));
        area.child(under.child(dim)).child(over.shadow(vec![shadow(gpui::black().opacity(0.25), 0., 16.)]))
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
        b.read_with(cx, |b, _| b.history_swipe.as_ref().map(|s| (s.amount, s.done, s.picture.is_some())))
    }

    #[gpui::test]
    fn the_sheet_follows_the_swipe_and_covers_the_page_until_it_has_drawn(cx: &mut TestAppContext) {
        let (b, cx) = browser(cx);
        swipe(&b, SwipePhase::Began(Some(picture())), 0.0, cx);
        swipe(&b, SwipePhase::Changed, 0.4, cx);
        assert_eq!(state(&b, cx), Some((0.4, false, true)));
        swipe(&b, SwipePhase::Done, 1.0, cx);
        assert_eq!(state(&b, cx), Some((0.4, true, true)), "held over the page after the swipe");
        emit(&b, PageEvent::UrlChanged("https://before.example/".into()), cx);
        cx.executor().advance_clock(super::HOLD);
        cx.run_until_parked();
        assert_eq!(state(&b, cx), None, "gone once the page it went to drew");
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        assert!(b.read_with(cx, |b, _| b.stale_pictures.is_empty()), "the picture left the atlas");
    }

    fn picture() -> SwipePicture {
        SwipePicture { width: 2, height: 1, bgra: Arc::new(vec![255; 8]) }
    }

    /// The tab's address changes, as when the engine commits a page.
    fn commit(b: &Entity<Browser<MockHost>>, url: &str, cx: &mut VisualTestContext) {
        let page = b.read_with(cx, |b, _| b.pages.get(&b.active_tab().unwrap()).unwrap().0.clone());
        page.read_with(cx, |p, _| *p.url.borrow_mut() = url.into());
        emit(b, PageEvent::UrlChanged(url.into()), cx);
    }

    fn wait(time: std::time::Duration, cx: &mut VisualTestContext) {
        cx.executor().advance_clock(time);
        cx.run_until_parked();
    }

    #[gpui::test]
    fn a_page_that_landed_during_the_swipe_is_free_the_moment_it_ends(cx: &mut TestAppContext) {
        let (b, cx) = browser(cx);
        for forward in [false, true] {
            let swipe = |phase, amount, cx: &mut VisualTestContext| emit(&b, PageEvent::Swipe { phase, forward, amount }, cx);
            swipe(SwipePhase::Began(Some(picture())), 0.0, cx);
            swipe(SwipePhase::Went(picture()), 0.2, cx);
            commit(&b, "https://other.example/", cx);
            assert!(!b.read_with(cx, |b, _| b.history_swipe.as_ref().unwrap().landed), "covered until it has drawn");
            wait(super::HOLD, cx);
            assert!(b.read_with(cx, |b, _| b.history_swipe.as_ref().unwrap().landed), "the live page shows mid-swipe");
            swipe(SwipePhase::Changed, 0.7, cx);
            swipe(SwipePhase::Done, 1.0, cx);
            assert_eq!(state(&b, cx), None);
        }
    }

    #[gpui::test]
    fn a_swipe_let_go_after_the_tab_went_covers_it_until_it_is_back(cx: &mut TestAppContext) {
        let (b, cx) = browser(cx);
        let from = b.read_with(cx, |b, cx| baa_web::PageHandle::url(b.pages.get(&b.active_tab().unwrap()).unwrap().0.read(cx)));
        swipe(&b, SwipePhase::Began(None), 0.0, cx);
        swipe(&b, SwipePhase::Went(picture()), 0.2, cx);
        commit(&b, "https://before.example/", cx);
        swipe(&b, SwipePhase::Cancelled, 0.0, cx);
        wait(super::HOLD, cx);
        assert_eq!(state(&b, cx), Some((0.2, true, true)), "the other page's timer does not uncover it");
        commit(&b, &from, cx);
        wait(super::HOLD, cx);
        assert_eq!(state(&b, cx), None);

        swipe(&b, SwipePhase::Began(None), 0.0, cx);
        swipe(&b, SwipePhase::Went(picture()), 0.2, cx);
        swipe(&b, SwipePhase::Cancelled, 0.0, cx);
        wait(super::HOLD, cx);
        assert_eq!(state(&b, cx), None, "the tab never got away");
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
        swipe(&b, SwipePhase::Done, 1.0, cx);
        cx.executor().advance_clock(super::HOLD_MAX);
        cx.run_until_parked();
        assert_eq!(state(&b, cx), None);
    }
}
