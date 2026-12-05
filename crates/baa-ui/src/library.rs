//! The Fold (was the Archive), in the sidebar: what lives outside any Space. Opened from the
//! archive button, ⌘⇧A, a swipe up over the bottom bar or a ⌘-swipe, on the section it was last
//! on. Every section has the same spine: identity, segments, toolbar, list, footer. Sections:
//! Mail (each account's folders, while the page area shows the mail view), Downloads
//! (kept across launches, grouped by age, searchable and filtered by kind),
//! Archived Tabs, and Chat (the Claude panel, ⌘J).

use crate::theme::r;
use std::{
    cell::Cell,
    path::{Path, PathBuf},
    time::Duration,
};
use baa_model::{now, DownloadRecord, TabId};
use baa_web::{DownloadState, WebHost};
use gpui::{
    div, img, prelude::*, px, relative, Animation, AnimationExt, AnyElement, App, ClickEvent, Context, ElementId,
    ExternalDragPayload, FileDragPaths, FocusHandle, Hsla, KeyDownEvent, MouseButton, ScrollHandle, Window,
};
use crate::{
    browser::{cut_left, host_of, menus::MenuEntry, shadow, tab_title, Browser, MenuKind, SIDEBAR_WIDTH},
    controls::{view_state, Look, State},
    icons::icon,
    input::{Key, TextField},
    motion::Feel,
    theme::{ascii, fade, mix, Theme},
};

mod archived;
mod downloads;
mod list;

pub(crate) use downloads::{file_kind, saved_key, Kind};
pub(crate) use list::{ago, plural};
use downloads::*;
use list::*;

/// The mock's in-between inks: group headers and chips; placeholders and meta lines.
pub(crate) fn ink_mid(theme: &Theme) -> Hsla {
    mix(theme.ink_muted, theme.ink, 0.5)
}

pub(crate) fn ink_soft(theme: &Theme) -> Hsla {
    mix(theme.ink_faint, theme.ink_muted, 0.5)
}

/// The mocks' raised white card (active segment, chat title, switcher); ASCII Chrome boxes it instead.
pub(crate) fn raised<E: Styled>(d: E, theme: &Theme) -> E {
    d.bg(theme.glass_strong)
        .border_1()
        .border_color(if ascii() { crate::theme::ascii::frame().into() } else { Hsla { a: 0.79, ..gpui::white() } })
        .shadow(vec![shadow(Hsla { a: 0.14, ..theme.ink }, 3., 14.)])
}

pub(crate) fn fold_rule(theme: &Theme) -> gpui::Div {
    div().flex_none().h(px(1.)).bg(if ascii() { crate::theme::ascii::rule().into() } else { theme.divider })
}

pub(crate) fn fold_search(theme: &Theme) -> gpui::Div {
    div()
        .flex_1()
        .min_w_0()
        .h(px(32.))
        .px(px(10.))
        .flex()
        .items_center()
        .gap(px(7.))
        .rounded(r(9.))
        .text_size(px(12.5))
        .border_1()
        .border_color(if ascii() { crate::theme::ascii::rule().into() } else { theme.divider })
        .when(!ascii(), |d| d.bg(theme.glass))
        .child(icon("search", 14., ink_soft(theme)))
}

/// The sidebar while the Fold is open.
pub(crate) const LIBRARY_WIDTH: f32 = 374.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Section {
    Mail,
    Downloads,
    Archive,
    Chat,
}

pub(crate) struct Library {
    pub section: Section,
    pub search: TextField,
    pub filter: Kind,
    /// The row the keyboard is on, an index into [`Browser::fold_items`].
    pub highlight: Option<usize>,
    /// The list's own keys (↑/↓, ↩, ⌫, Esc), once the search gives the keyboard back.
    pub list_focus: FocusHandle,
    scroll: ScrollHandle,
    /// A keyboard move: the next frame scrolls the highlighted row into sight.
    reveal: Cell<bool>,
    /// The section before the last switch: the new one comes in from that side.
    from: Section,
    /// Rows that arrive after this (unix seconds) drop in.
    opened: i64,
    /// Rows just removed or restored, drawn closing up until their spring is spent.
    leaving: Vec<Leaving>,
    left: u64,
    query: String,
}

/// Fades in from `dx` to the side, once per `id`: a label or a section that has just appeared.
fn slide_in<E: IntoElement + Styled + 'static>(el: E, id: impl Into<ElementId>, dx: f32) -> impl IntoElement {
    el.with_animation(id, Animation::new(Duration::from_millis(180)).with_easing(gpui::ease_out_quint()), move |el, t| {
        el.relative().opacity(t).left(px(dx * (1. - t)))
    })
}

impl<H: WebHost> Browser<H> {
    /// The sidebar's width now: wider while the Fold is open.
    pub(crate) fn sidebar_width(&self) -> f32 {
        if self.library.is_some() {
            LIBRARY_WIDTH
        } else {
            SIDEBAR_WIDTH
        }
    }

    /// Mail is the active Space showing mail ([`Browser::show_mail`]); any other section
    /// leaves mail for the browser. Downloads and Archived Tabs take the keyboard, so ↑/↓
    /// and ↩ work at once.
    pub(crate) fn open_library(&mut self, section: Section, window: &mut Window, cx: &mut Context<Self>) {
        // library_last may be the Mail of a Space that has mail, and this one may not.
        match section {
            Section::Mail if self.mail_here() => return self.show_mail(true, window, cx),
            Section::Mail => self.set_library(Section::Downloads, cx),
            section => self.set_library(section, cx),
        }
        if self.mail_in_front() {
            self.show_mail(false, window, cx);
        }
        self.focus_fold_list(window, cx);
    }

    fn set_library(&mut self, section: Section, cx: &mut Context<Self>) {
        self.library_last = section;
        match &mut self.library {
            Some(library) => {
                // A query typed for one list means nothing in the next.
                if library.section != section {
                    library.from = library.section;
                    library.reset_search();
                    library.leaving.clear();
                }
                library.section = section;
            }
            None => {
                self.library = Some(Library {
                    section,
                    search: TextField::default(),
                    filter: Kind::All,
                    highlight: None,
                    list_focus: cx.focus_handle(),
                    scroll: ScrollHandle::new(),
                    reveal: Cell::new(false),
                    from: section,
                    opened: now() as i64,
                    leaving: Vec::new(),
                    left: 0,
                    query: String::new(),
                });
                self.motion.from(("library", 0), Feel::Glide, 0.0, 1.0);
            }
        }
        self.sidebar_w.set_target(LIBRARY_WIDTH);
        cx.notify();
    }

    /// After every session change: the Fold is open on Mail exactly while the active
    /// Space shows mail, so a Space switch, a split's focus and ⌘⇧M all move it.
    pub(crate) fn sync_library(&mut self, cx: &mut Context<Self>) {
        let on_mail = self.library.as_ref().is_some_and(|l| l.section == Section::Mail);
        if self.mail_in_front() && !on_mail {
            self.set_library(Section::Mail, cx);
        } else if !self.mail_in_front() && on_mail {
            self.collapse_library();
        }
    }

    pub(crate) fn open_library_last(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.library_last {
            // Chat also takes focus for its field.
            Section::Chat => self.open_chat(window, cx),
            last => self.open_library(last, window, cx),
        }
    }

    pub(crate) fn toggle_library(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.library.is_some() {
            self.close_library(window, cx);
        } else {
            self.open_library_last(window, cx);
        }
    }

    /// The Fold always shows docked; closing it brings back the user's `sidebar_open`, which it never changes.
    pub(crate) fn docked(&self) -> bool {
        self.sidebar_open || self.library.is_some()
    }

    /// Back to the Spaces; the first comes in from the right, as it lies. Closed on Mail,
    /// the page the Space was on comes back.
    pub(crate) fn close_library(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(library) = self.collapse_library() else { return };
        self.close_overlays(window, cx);
        if library.section == Section::Mail && self.mail_in_front() {
            self.show_mail(false, window, cx);
        }
    }

    fn collapse_library(&mut self) -> Option<Library> {
        let library = self.library.take()?;
        self.sidebar_w.set_target(if self.sidebar_open { SIDEBAR_WIDTH } else { 0. });
        self.slide.snap(1.0);
        self.slide.set_target(0.0);
        Some(library)
    }

    pub(crate) fn render_library(&self, theme: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(library) = &self.library else { return div().into_any_element() };
        let t = self.motion.get(("library", 0), Feel::Glide);
        let body = match library.section {
            Section::Mail => self.render_nav(theme, window, cx),
            Section::Chat => div()
                .size_full()
                .px(px(13.))
                .flex()
                .child(self.render_agent_panel(theme, window, cx).unwrap_or_else(|| div().into_any_element()))
                .into_any_element(),
            Section::Downloads | Section::Archive => self.render_fold_list(library, theme, window, cx),
        };
        // From the side of the segment it came from, as the segments lie.
        let (from, to) = (library.from as u64, library.section as u64);
        let dx = 18. * (to as f32 - from as f32).signum();
        let body_el = slide_in(div().size_full().flex().flex_col().child(body), ("library-body", from * 4 + to), dx);
        let slide = self.slide.value();
        div()
            .w(px(LIBRARY_WIDTH))
            .h_full()
            .flex()
            .flex_col()
            // Comes in from the left, where it sits before the first Space.
            .ml(px(-40. * (1. - t)))
            .opacity(t.clamp(0., 1.))
            // Vertical scrolls stay with the lists: the swipe takes only mostly-horizontal ones.
            .on_scroll_wheel(cx.listener(|this, e, window, cx| this.on_chrome_scroll(e, window, cx)))
            .child(self.render_fold_identity(theme, cx))
            .child(fold_rule(theme))
            .child(self.render_fold_segments(library, theme, cx))
            .child(fold_rule(theme))
            .child(
                // Clipped, so a Space switch's slide never passes over the segments.
                div().flex_1().min_h_0().overflow_hidden().child(
                    div()
                        .size_full()
                        .flex()
                        .flex_col()
                        .relative()
                        .left(px(slide * SIDEBAR_WIDTH))
                        .opacity(1.0 - slide.abs().min(1.0) * 0.6)
                        .child(body_el),
                ),
            )
            // The Spaces stay in sight under every section: a dot switches, a swipe down closes.
            .child(
                div()
                    .id("library-bottom")
                    .debug_selector(|| "library-bottom".into())
                    .flex_none()
                    .h(px(32.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(ascii(), |d| d.border_t_1().border_color(crate::theme::ascii::rule()))
                    .on_scroll_wheel(cx.listener(|this, e, window, cx| this.on_bottom_bar_scroll(e, window, cx)))
                    .child(self.render_space_dots(theme, cx)),
            )
            .into_any_element()
    }

    fn render_fold_identity(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let soft = ink_soft(theme);
        let close = self.pressable(("library-back", 0), Look::Icon("x"), true, theme, cx);
        let close = self
            .tip(close, "Close the Fold", Some(Box::new(crate::actions::ToggleLibrary)))
            .on_click(cx.listener(|this, _, window, cx| this.close_library(window, cx)));
        // The gesture that opened it, so the way out is always in sight.
        let hint = div()
            .id("library-hint")
            .flex()
            .items_center()
            .gap(px(5.))
            .px(px(7.))
            .py(px(3.))
            .rounded(r(7.))
            .bg(theme.hover)
            .text_size(px(11.))
            .text_color(soft)
            .child("⌘")
            .child(icon("chevrons-left-right", 13., soft));
        let hint = self.tip(hint, "Swipe sideways with ⌘ held to open or close", Some(Box::new(crate::actions::ToggleLibrary)));
        div()
            .flex_none()
            .h(px(44.))
            .px(px(13.))
            .flex()
            .items_center()
            .gap(px(9.))
            .child(img(crate::icons::MARK).size(px(19.)).rounded(r(5.)))
            .child(div().text_size(px(13.5)).font_weight(gpui::FontWeight::BOLD).text_color(theme.ink).child("The Fold"))
            .child(div().flex_1())
            .child(hint)
            .child(close)
    }

    fn render_fold_segments(&self, library: &Library, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        // Only the open segment shows its count.
        let n = match library.section {
            Section::Mail => self.mail_space().map_or(0, |(mail, space)| crate::mail::inbox_unread(&mail.folders(space), None) as usize),
            Section::Downloads => self.host.downloads().read(cx).items.iter().filter(|d| d.state == DownloadState::InProgress).count(),
            Section::Archive => self.session.archived().len(),
            Section::Chat => 0,
        };
        let mut sections: Vec<(Section, &str, &str, Box<dyn gpui::Action>)> = vec![
            (Section::Downloads, "arrow-down-to-line", "Downloads", Box::new(crate::actions::ShowDownloads)),
            (Section::Archive, "archive", "Tabs", Box::new(crate::actions::ShowArchive)),
            (Section::Chat, "sparkles", "Chat", Box::new(crate::actions::ToggleAgent)),
        ];
        if self.mail_here() {
            sections.insert(0, (Section::Mail, "mail", "Mail", Box::new(crate::actions::ToggleMail)));
        }
        let mut segs = Vec::new();
        for (section, name, label, action) in sections {
            let on = library.section == section;
            let el = self
                .pressable(("library-nav", section as u64), Look::Segment(name, on), true, theme, cx)
                .on_click(cx.listener(move |this, _, window, cx| match section {
                    Section::Chat => this.open_chat(window, cx),
                    _ => this.open_library(section, window, cx),
                }))
                .when(on, |d| {
                    d.child(slide_in(
                        div().text_size(px(12.5)).font_weight(gpui::FontWeight::BOLD).text_color(theme.ink).child(label),
                        ("library-seg-label", section as u64),
                        -6.,
                    ))
                    .when(n > 0, |d| {
                        // A new count replays its entrance, so a change is seen.
                        d.child(slide_in(
                            div()
                                .px(px(5.))
                                .rounded(r(6.))
                                .bg(fade(theme.accent, 0.12))
                                .text_size(px(10.5))
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(theme.accent)
                                .child(n.to_string()),
                            ElementId::Name(format!("library-badge-{n}").into()),
                            0.,
                        ))
                    })
                });
            // The open one names itself; the others are icons only.
            segs.push(if on { el } else { self.tip(el, label, Some(action)) }.into_any_element());
        }
        let section = library.section;
        let settings = self.pressable(("library-settings", 0), Look::Icon("sliders-horizontal"), true, theme, cx);
        let settings = self.tip(settings, "Settings", Some(Box::new(crate::actions::OpenSettings))).on_click(cx.listener(move |this, _, _, cx| {
            use crate::settings::Tab;
            let (tab, row) = match section {
                Section::Mail => (Tab::Mail, None),
                Section::Archive => (Tab::General, Some("archive")),
                Section::Downloads => (Tab::General, None),
                Section::Chat => (Tab::Claude, None),
            };
            this.open_settings_at(Some(tab), row, cx)
        }));
        div().flex_none().h(px(50.)).px(px(10.)).flex().items_center().gap(px(3.)).children(segs).child(div().flex_1()).child(settings)
    }

    pub(crate) fn fold_footer(summary: String, action: Option<AnyElement>, theme: &Theme) -> AnyElement {
        div()
            .flex_none()
            .flex()
            .flex_col()
            .child(fold_rule(theme))
            .child(
                div()
                    .h(px(46.))
                    .px(px(14.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .bg(theme.glass)
                    .text_size(px(11.5))
                    .child(div().flex_1().min_w_0().truncate().text_color(ink_soft(theme)).child(summary))
                    .children(action),
            )
            .into_any_element()
    }
}
