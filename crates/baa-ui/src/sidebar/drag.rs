//! Dragging tabs in the sidebar: the dragged row, where it would land, and the drop.

use std::time::Duration;

use baa_model::TabId;
use baa_web::WebHost;
use gpui::{div, prelude::*, px, Animation, AnimationExt, Context, Div, Hsla, SharedString, Window};

use super::row_h;
use crate::{
    browser::{shadow, Browser, List, SIDEBAR_WIDTH},
    theme::{r, Theme},
};

impl<H: WebHost> Browser<H> {
    /// Tabs in `list`, split panes and all: the place after its last one.
    pub(super) fn list_len(&self, (space, zone, folder): List) -> usize {
        match folder {
            Some(folder) => self.session.folder_tabs(folder).count(),
            None => self.session.tabs(space, zone).count(),
        }
    }

    /// The slot to draw a line at: only while something is being dragged.
    pub(super) fn drop_slot(&self, cx: &Context<Self>) -> Option<(List, usize)> {
        self.drop_at.filter(|_| cx.has_active_drag())
    }

    pub(crate) fn aim_drop(&mut self, at: Option<(List, usize)>, cx: &mut Context<Self>) {
        if self.drop_at != at {
            self.drop_at = at;
            cx.notify();
        }
    }

    /// Lands the dragged tab where the line shows; nowhere when there is none.
    pub(crate) fn drop_tab(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        let Some((list, slot)) = self.drop_at.take() else { return };
        let (space, zone, folder) = list;
        let here = self.session.tab(id).filter(|t| (t.space, t.zone, t.folder) == list).is_some();
        let from = here
            .then(|| match folder {
                Some(folder) => self.session.folder_tabs(folder).position(|t| t.id == id),
                None => self.session.tabs(space, zone).position(|t| t.id == id),
            })
            .flatten();
        let index = landing(slot, from);
        match folder {
            Some(folder) => self.session.move_to_folder(id, folder, index),
            None => self.session.move_tab(id, space, zone, index),
        }
        self.sync(window, cx);
    }
}

#[derive(Clone)]
pub(crate) struct DraggedTab {
    pub(crate) id: TabId,
    pub(super) title: SharedString,
    pub(super) theme: Theme,
}

impl Render for DraggedTab {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(px(SIDEBAR_WIDTH - 16.))
            .h(px(row_h()))
            .px(px(10.))
            .flex()
            .items_center()
            .rounded(r(10.))
            .bg(self.theme.glass_strong)
            .text_color(self.theme.ink)
            .text_size(px(14.))
            .font_weight(gpui::FontWeight::MEDIUM)
            .child(div().truncate().child(self.title.clone()))
            // Lifts off the list: the shadow deepens as it lands under the pointer.
            .with_animation("lift", fade_in(), {
                let ink = self.theme.ink;
                move |d, t| {
                    d.opacity(0.7 + 0.25 * t)
                        .shadow(vec![shadow(Hsla { a: 0.22 * t, ..ink }, 2. + 6. * t, 6. + 14. * t)])
                }
            })
    }
}

/// Where a tab dropped on `slot` goes once it is lifted out of the list: slots count the
/// list as drawn, the dragged tab (at `from`, if it is in this list) included.
pub(crate) fn landing(slot: usize, from: Option<usize>) -> usize {
    slot - from.is_some_and(|from| from < slot) as usize
}

/// The insertion line, for the gap between two rows; the caller places it.
pub(super) fn drop_line(theme: &Theme) -> Div {
    div().debug_selector(|| "drop-line".into()).absolute().left(px(6.)).right(px(6.)).h(px(2.)).rounded_full().bg(theme.accent)
}

fn fade_in() -> Animation {
    Animation::new(Duration::from_millis(160)).with_easing(gpui::ease_out_quint())
}
