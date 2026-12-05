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
    div, img, prelude::*, px, relative, Animation, AnimationExt, AnyElement, App, ClickEvent, ClipboardItem, Context, ElementId,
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

/// What the Downloads filter keeps.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Kind {
    All,
    Images,
    Videos,
    Audio,
    Documents,
    Archives,
}

pub(crate) const KINDS: [(Kind, &str); 6] = [
    (Kind::All, "All Downloads"),
    (Kind::Images, "Images"),
    (Kind::Videos, "Movies"),
    (Kind::Audio, "Audio"),
    (Kind::Documents, "Documents"),
    (Kind::Archives, "Archives"),
];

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

/// A row on its way out of the list.
struct Leaving {
    n: u64,
    at: i64,
    title: String,
    detail: String,
    icon: &'static str,
    favicon: Option<String>,
}

/// A row of Downloads or Archived Tabs: what a click, the keyboard and a menu act on.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Item {
    Running(u64),
    /// An index into `saved_downloads`.
    Saved(usize),
    Archived(TabId),
}

/// A finished download dragged out of the Fold: to Finder, the Desktop or another app.
#[derive(Clone)]
struct DraggedFile {
    path: PathBuf,
    theme: Theme,
}

impl gpui::Render for DraggedFile {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let name = file_name(&self.path.to_string_lossy());
        let (_, _, glyph) = file_kind(&name);
        raised(div().h(px(30.)).px(px(10.)).flex().items_center().gap(px(7.)).rounded(r(8.)), &self.theme)
            .text_size(px(12.))
            .text_color(self.theme.ink)
            .child(icon(glyph, 15., self.theme.ink_muted))
            .child(name)
    }
}

/// Fades in from `dx` to the side, once per `id`: a label or a section that has just appeared.
fn slide_in<E: IntoElement + Styled + 'static>(el: E, id: impl Into<ElementId>, dx: f32) -> impl IntoElement {
    el.with_animation(id, Animation::new(Duration::from_millis(180)).with_easing(gpui::ease_out_quint()), move |el, t| {
        el.relative().opacity(t).left(px(dx * (1. - t)))
    })
}

fn entry<H: WebHost>(
    label: impl Into<String>,
    enabled: bool,
    run: impl Fn(&mut Browser<H>, &mut Window, &mut Context<Browser<H>>) + 'static,
) -> MenuEntry<H> {
    MenuEntry::Item { label: label.into(), checked: false, enabled, run: Box::new(run) }
}

/// A list row before it is grouped: `counted` is false for a leaving row, `hl` for the
/// keyboard's.
struct Row {
    group: String,
    el: AnyElement,
    counted: bool,
    hl: bool,
}

/// What a file is, from its extension: (kind, "Zip Archive", icon).
pub(crate) fn file_kind(path: &str) -> (Kind, &'static str, &'static str) {
    let ext = Path::new(path)
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "heic" | "avif" | "bmp" | "svg" => (Kind::Images, "Image", "file-image"),
        "mp4" | "mov" | "webm" | "mkv" | "avi" | "m4v" => (Kind::Videos, "Movie", "file-video-camera"),
        "mp3" | "wav" | "m4a" | "flac" | "aac" | "ogg" => (Kind::Audio, "Audio", "file-music"),
        "zip" | "gz" | "tgz" | "tar" | "7z" | "rar" | "xz" | "bz2" => (Kind::Archives, "Zip Archive", "file-archive"),
        "dmg" | "iso" | "pkg" => (Kind::Archives, "Disk Image", "disc"),
        "pdf" => (Kind::Documents, "PDF Document", "file-text"),
        "csv" | "xls" | "xlsx" | "numbers" => (Kind::Documents, "Spreadsheet", "file-spreadsheet"),
        "ics" => (Kind::Documents, "Calendar Event", "calendar"),
        "txt" | "md" | "doc" | "docx" | "pages" | "rtf" | "json" | "html" => (Kind::Documents, "Document", "file-text"),
        _ => (Kind::All, "Download", "file"),
    }
}

/// "Zip Archive from github.com"; data and blob URLs have no host to name.
fn detail(path: &str, url: &str) -> String {
    let (_, kind, _) = file_kind(path);
    let host = host_of(url);
    if url.starts_with("http") && !host.is_empty() {
        format!("{kind} from {host}")
    } else {
        kind.to_string()
    }
}

/// Arc's buckets: "Today", "Yesterday", "3 days ago", "2 weeks ago", ...
pub(crate) fn ago(now: i64, then: i64) -> String {
    let days = (now - then).max(0) / 86_400;
    let plural = |n: i64, unit: &str| format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" });
    match days {
        0 => "Today".into(),
        1 => "Yesterday".into(),
        2..=6 => plural(days, "day"),
        7..=29 => plural(days / 7, "week"),
        30..=364 => plural(days / 30, "month"),
        _ => plural(days / 365, "year"),
    }
}

fn file_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string())
}

/// Every word of `query` appears in one of `fields`, ignoring case.
fn matches(query: &str, fields: &[&str]) -> bool {
    let hay = fields.join(" ").to_lowercase();
    query.split_whitespace().all(|w| hay.contains(&w.to_lowercase()))
}

pub(crate) fn plural(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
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
                    library.highlight = None;
                    library.search = TextField::default();
                    library.query.clear();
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

    /// Finished downloads go into the store, so the Fold keeps them.
    pub(crate) fn remember_downloads(&mut self, items: &[baa_web::Download]) {
        // An incognito download is the user's file, but no record of it is kept.
        for d in items.iter().filter(|d| d.state == DownloadState::Complete && !d.ephemeral) {
            if !self.recorded_downloads.insert(d.id) {
                continue;
            }
            let record = DownloadRecord {
                path: d.path.clone(),
                url: d.url.clone(),
                bytes: d.total_bytes.max(d.received_bytes),
                finished_at: now() as i64,
            };
            if let Some(Err(e)) = self.store().map(|s| s.record_download(&record)) {
                log::error!("saving download: {e}");
            }
            self.saved_downloads.retain(|s| s.path != record.path);
            self.saved_downloads.insert(0, record);
        }
    }

    pub(crate) fn forget_download(&mut self, path: &str, cx: &mut Context<Self>) {
        if let Some(Err(e)) = self.store().map(|s| s.remove_download(path)) {
            log::error!("removing download: {e}");
        }
        self.saved_downloads.retain(|d| d.path != path);
        cx.notify();
    }

    /// "Remove from List" for one row or a group: the rows close up, the files stay where they
    /// are, and the toast offers Undo.
    pub(crate) fn remove_downloads(&mut self, paths: &[String], cx: &mut Context<Self>) {
        let gone: Vec<DownloadRecord> = self.saved_downloads.iter().filter(|d| paths.contains(&d.path)).cloned().collect();
        let text = match gone.as_slice() {
            [] => return,
            [d] => format!("Removed “{}”", file_name(&d.path)),
            g => format!("Removed {} downloads", g.len()),
        };
        for d in &gone {
            self.forget_download(&d.path, cx);
            let (_, _, glyph) = file_kind(&d.path);
            self.leave(d.finished_at, file_name(&d.path), detail(&d.path, &d.url), glyph, None);
        }
        self.clamp_highlight(cx);
        self.show_toast_action(text, "Undo", move |this, _, cx| this.put_back_downloads(gone, cx), cx);
    }

    /// "Clear list": the Fold forgets every finished download; the files stay where they are.
    /// An incognito window has no store, so nothing is written from one.
    pub(crate) fn clear_downloads(&mut self, cx: &mut Context<Self>) {
        if let Some(Err(e)) = self.store().map(|s| s.clear_downloads_since(i64::MIN)) {
            log::error!("clearing downloads: {e}");
        }
        let gone = std::mem::take(&mut self.saved_downloads);
        cx.notify();
        if !gone.is_empty() {
            let text = format!("Cleared {}", plural(gone.len(), "download"));
            self.show_toast_action(text, "Undo", move |this, _, cx| this.put_back_downloads(gone, cx), cx);
        }
    }

    /// Undo of a removal: the records go back into the list, newest first. An incognito
    /// window has no store, so there they come back to this window's list only.
    fn put_back_downloads(&mut self, records: Vec<DownloadRecord>, cx: &mut Context<Self>) {
        for r in &records {
            if let Some(Err(e)) = self.store().map(|s| s.record_download(r)) {
                log::error!("restoring download: {e}");
            }
        }
        self.saved_downloads.retain(|d| !records.iter().any(|r| r.path == d.path));
        self.saved_downloads.extend(records);
        self.saved_downloads.sort_by_key(|d| std::cmp::Reverse(d.finished_at));
        cx.notify();
    }

    /// A row that closes up where it was; the list stops drawing it once it has.
    fn leave(&mut self, at: i64, title: String, detail: String, icon: &'static str, favicon: Option<String>) {
        let Some(library) = &mut self.library else { return };
        let motion = &self.motion;
        library.leaving.retain(|l| motion.get(("library-leave", l.n), Feel::Glide) > 0.01);
        library.left += 1;
        let n = library.left;
        library.leaving.push(Leaving { n, at, title, detail, icon, favicon });
        self.motion.from(("library-leave", n), Feel::Glide, 1.0, 0.0);
    }

    /// A finished download, opened by the user's click or ↩ as the Finder would; one moved
    /// or deleted since says so instead.
    fn open_download(&mut self, path: &str, cx: &mut Context<Self>) {
        let file = Path::new(path);
        if file.exists() {
            cx.open_with_system(file);
        } else {
            self.show_toast(format!("“{}” was moved or deleted", file_name(path)), cx);
        }
    }

    /// Back to the top of Today. In front, the Fold closes and the tab shows; in the
    /// background (⌘-click, middle-click, the menu) the Fold stays and the page in front does.
    pub(crate) fn restore_archived_tab(&mut self, id: TabId, background: bool, window: &mut Window, cx: &mut Context<Self>) {
        let shown = self.active_tab();
        let ghost = self.session.archived().iter().find(|t| t.id == id).map(|t| {
            (t.archived_at.unwrap_or(t.last_active) as i64, tab_title(t).to_string(), host_of(&t.url), t.favicon.clone())
        });
        let Some(tab) = self.session.restore_archived(id, now()) else { return };
        if !background {
            self.collapse_library();
            return self.activate_tab(tab, window, cx);
        }
        if let Some(prev) = shown {
            self.session.activate_tab(prev, now());
        }
        if let Some((at, title, host, favicon)) = ghost {
            self.leave(at, title, host, "globe", favicon);
        }
        self.clamp_highlight(cx);
        self.sync(window, cx);
    }

    /// The finished downloads the search and the filter keep, as indexes into `saved_downloads`.
    fn saved_shown(&self) -> Vec<usize> {
        let Some(library) = &self.library else { return Vec::new() };
        let query = library.search.text.trim();
        (0..self.saved_downloads.len())
            .filter(|&i| {
                let d = &self.saved_downloads[i];
                keeps(library.filter, query, &d.path, &d.url)
            })
            .collect()
    }

    /// The rows of the open list, in order.
    pub(crate) fn fold_items(&self, cx: &App) -> Vec<Item> {
        let Some(library) = &self.library else { return Vec::new() };
        let query = library.search.text.trim();
        match library.section {
            Section::Downloads => {
                let running = self.host.downloads().read(cx).items.iter().filter(|d| d.state == DownloadState::InProgress && keeps(library.filter, query, &d.path, &d.url)).map(|d| Item::Running(d.id)).collect::<Vec<_>>();
                running.into_iter().chain(self.saved_shown().into_iter().map(Item::Saved)).collect()
            }
            Section::Archive => self.session.archived().iter().filter(|t| matches(query, &[tab_title(t), &t.url])).map(|t| Item::Archived(t.id)).collect(),
            Section::Mail | Section::Chat => Vec::new(),
        }
    }

    fn move_highlight(&mut self, down: bool, cx: &mut Context<Self>) {
        let n = self.fold_items(cx).len();
        let Some(library) = &mut self.library else { return };
        library.highlight = match (n, library.highlight) {
            (0, _) => None,
            (_, None) => Some(if down { 0 } else { n - 1 }),
            (_, Some(i)) => Some(if down { (i + 1).min(n - 1) } else { i.saturating_sub(1) }),
        };
        library.reveal.set(true);
    }

    /// After rows go, the highlight stays where it was, or on the last row.
    fn clamp_highlight(&mut self, cx: &mut Context<Self>) {
        let n = self.fold_items(cx).len();
        if let Some(library) = &mut self.library {
            library.highlight = library.highlight.and_then(|i| (n > 0).then(|| i.min(n - 1)));
        }
    }

    fn set_highlight(&mut self, item: Item, cx: &mut Context<Self>) {
        let i = self.fold_items(cx).iter().position(|it| *it == item);
        if let Some(library) = &mut self.library {
            library.highlight = i;
        }
    }

    fn highlighted(&self, cx: &App) -> Option<Item> {
        let i = self.library.as_ref()?.highlight?;
        self.fold_items(cx).get(i).copied()
    }

    /// ↩ (⌘↩ in the background): what a click on the row does. With nothing highlighted, a
    /// search's first match.
    fn open_highlighted(&mut self, background: bool, window: &mut Window, cx: &mut Context<Self>) {
        let item = self.highlighted(cx).or_else(|| {
            let searching = self.library.as_ref().is_some_and(|l| !l.search.text.trim().is_empty());
            searching.then(|| self.fold_items(cx).first().copied()).flatten()
        });
        match item {
            Some(Item::Saved(i)) => {
                if let Some(path) = self.saved_downloads.get(i).map(|d| d.path.clone()) {
                    self.open_download(&path, cx);
                }
            }
            Some(Item::Archived(id)) => self.restore_archived_tab(id, background, window, cx),
            Some(Item::Running(id)) => self.review_download(id, window, cx),
            None => {}
        }
    }

    /// ⌫ on a finished download takes it off the list. A running download is cancelled only by
    /// its ×, never by a stray key.
    fn remove_highlighted(&mut self, cx: &mut Context<Self>) {
        if let Some(Item::Saved(i)) = self.highlighted(cx) {
            if let Some(path) = self.saved_downloads.get(i).map(|d| d.path.clone()) {
                self.remove_downloads(&[path], cx);
            }
        }
    }

    /// A download Chrome holds for Keep or Discard: the header's downloads popover has both.
    fn review_download(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let waiting = self.host.downloads().read(cx).items.iter().any(|d| d.id == id && d.danger.is_some());
        if waiting && self.popover != Some(crate::prompts::Popover::Downloads) {
            self.toggle_popover(crate::prompts::Popover::Downloads, window, cx);
        }
    }

    /// The list takes the keyboard, unless a prompt is on screen: that keeps it.
    fn focus_fold_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_dialog().is_some() || !self.agent.asks.is_empty() {
            return;
        }
        if let Some(library) = self.library.as_ref().filter(|l| matches!(l.section, Section::Downloads | Section::Archive)) {
            window.focus(&library.list_focus, cx);
        }
    }

    /// ⌘F while Downloads or Archived Tabs is open: its search, with what it holds selected.
    pub(crate) fn focus_fold_search(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(library) = self.library.as_mut().filter(|l| matches!(l.section, Section::Downloads | Section::Archive)) else {
            return false;
        };
        library.search = TextField::selected(library.search.text.clone());
        window.focus(&self.library_focus, cx);
        cx.notify();
        true
    }

    /// The search's keys. Esc clears the text, then gives the keyboard to the list; ↑/↓
    /// move through the rows, ↩ opens one, and ⌘⌫ with nothing left to delete removes it.
    pub(crate) fn on_library_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(library) = &mut self.library else { return };
        let ks = &event.keystroke;
        if library.search.text.is_empty() && ks.key == "backspace" && ks.modifiers.platform {
            self.remove_highlighted(cx);
            cx.stop_propagation();
            return cx.notify();
        }
        let key = library.search.handle(ks, cx);
        match key {
            Key::Cancel if !library.search.text.is_empty() => {
                library.search = TextField::default();
                library.query.clear();
                library.highlight = None;
            }
            Key::Cancel => self.focus_fold_list(window, cx),
            Key::Up | Key::Down => self.move_highlight(key == Key::Down, cx),
            Key::Submit => self.open_highlighted(ks.modifiers.platform, window, cx),
            // A new query starts on its first match, so ↩ opens it.
            // The input method's typing arrives here after the text has changed: the query
            // last seen tells a new query from a caret move.
            Key::Edited if library.search.text != library.query => {
                library.query = library.search.text.clone();
                library.highlight = (!library.search.text.trim().is_empty()).then_some(0);
                library.scroll.scroll_to_item(0);
            }
            _ => {}
        }
        key.stop_unless_typed(cx);
        cx.notify();
    }

    /// The list's keys once it has the keyboard: as the search's, plus ⌫ removes and Esc
    /// closes the Fold. A key that types goes to the search, as in Finder's windows.
    fn on_fold_list_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &event.keystroke;
        let m = ks.modifiers;
        match ks.key.as_str() {
            "up" | "down" => self.move_highlight(ks.key == "down", cx),
            "enter" => self.open_highlighted(m.platform, window, cx),
            "backspace" | "delete" => self.remove_highlighted(cx),
            "escape" => self.close_library(window, cx),
            _ => {
                let typed = ks.key_char.as_deref().filter(|c| !m.platform && !m.control && !c.trim().is_empty());
                let (Some(text), Some(library)) = (typed, self.library.as_mut()) else { return };
                library.search.replace_text_in_range(None, text);
                library.query = library.search.text.clone();
                library.highlight = Some(0);
                window.focus(&self.library_focus, cx);
            }
        }
        cx.stop_propagation();
        cx.notify();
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
        let close = self.icon_button("library-back", "x", true, 0., 0., theme, cx);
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
            let key = ("library-nav", section as u64);
            let (h, p) = self.touch(key, true);
            let on = library.section == section;
            let scale = 1. - 0.12 * p;
            let el = div()
                .id(key)
                .when(section == Section::Mail, |d| d.debug_selector(|| "library-mail".into()))
                .when(section != Section::Mail, |d| d.debug_selector(move || format!("library-nav-{}", section as u64)))
                .h(px(34.))
                .px(px(if on { 11. } else { 10. }))
                .flex()
                .items_center()
                .gap(px(7.))
                .rounded(r(10.))
                .when(on, |d| raised(d, theme))
                .when(!on, |d| d.border_1().border_color(gpui::transparent_black()).bg(fade(theme.hover, (h + 0.6 * p).min(1.))))
                .on_click(cx.listener(move |this, _, window, cx| match section {
                    Section::Chat => this.open_chat(window, cx),
                    _ => this.open_library(section, window, cx),
                }))
                .child(
                    icon(name, 16., if on { theme.accent } else { mix(theme.ink_muted, theme.ink, h) })
                        .with_transformation(gpui::Transformation::scale(gpui::size(scale, scale))),
                )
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
            let el = self.wire(el, key, true, cx);
            // The open one names itself; the others are icons only.
            segs.push(if on { el } else { self.tip(el, label, Some(action)) }.into_any_element());
        }
        let section = library.section;
        let settings = self.icon_button("library-settings", "sliders-horizontal", true, 0., 0., theme, cx);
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

    fn render_fold_list(&self, library: &Library, theme: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let downloads = library.section == Section::Downloads;
        let search = fold_search(theme)
            .id("library-search")
            .debug_selector(|| "library-search".into())
            .track_focus(&self.library_focus)
            .on_key_down(cx.listener(Self::on_library_key))
            .capture_any_mouse_down(cx.listener(|this, _, window, cx| window.focus(&this.library_focus, cx)))
            .child(library.search.render(
                self.library_focus.is_focused(window),
                if downloads { "Search downloads" } else { "Search archived tabs" },
                theme.ink,
                ink_soft(theme),
                Hsla { a: 0.3, ..theme.accent },
            ))
            .children(library.search.clear_button(ink_soft(theme)));
        let filter = downloads.then(|| {
            let key = ("library-filter", 0);
            let (h, p) = self.touch(key, true);
            let filtered = library.filter != Kind::All;
            let label = KINDS.iter().find(|(k, _)| *k == library.filter && filtered).map_or("All files", |(_, l)| *l);
            let ink = if filtered { theme.accent } else { theme.ink };
            let el = div()
                .id("library-filter")
                .debug_selector(|| "library-filter".into())
                .h(px(32.))
                .px(px(9.))
                .flex()
                .flex_none()
                .items_center()
                .gap(px(5.))
                .rounded(r(8.))
                // On while it narrows the list, so a short list is never a mystery.
                .bg(if filtered { fade(theme.accent, 0.12 + 0.08 * h + 0.08 * p) } else { mix(theme.hover, theme.glass_strong, 0.5 * h + 0.3 * p) })
                .text_size(px(12.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(ink)
                .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| this.open_menu_for(key, MenuKind::LibraryFilter, e.position(), window, cx)))
                .child(icon("list-filter", 13., if filtered { theme.accent } else { theme.ink_muted }))
                .child(label)
                .child(icon("chevron-down", 12., ink_soft(theme)));
            self.tip(self.wire(el, key, true, cx), "Show only one kind of file", None)
        });
        let focused = self.library_focus.is_focused(window) || library.list_focus.is_focused(window);
        let rows = if downloads { self.download_rows(library, focused, theme, cx) } else { self.archive_rows(library, focused, theme, cx) };
        let counted = rows.iter().filter(|r| r.counted).count();
        let banner = (!downloads && self.settings.archive_after_hours > 0).then(|| self.archive_banner(theme, cx));
        let (children, hl) = self.grouped(rows, downloads, theme, cx);
        if library.reveal.take() {
            if let Some(i) = hl {
                library.scroll.scroll_to_item(i + banner.is_some() as usize);
            }
        }
        let searching = !library.search.text.trim().is_empty() || library.filter != Kind::All;
        let (summary, action) = if downloads {
            let n = self.saved_downloads.len();
            let clear = (n > 0).then(|| {
                self.pressable(("library-clear", 0), Look::Text, true, theme, cx)
                    .child("Clear list")
                    .on_click(cx.listener(|this, _, _, cx| this.clear_downloads(cx)))
                    .into_any_element()
            });
            let shown = self.saved_shown().len();
            (if searching { format!("{shown} of {}", plural(n, "file")) } else { plural(n, "file") }, clear)
        } else {
            let n = self.session.archived().len();
            (if searching { format!("{counted} of {}", plural(n, "tab")) } else { plural(n, "tab") }, None)
        };
        let empty = (counted == 0).then(|| {
            let clear = self
                .pressable(("library-show-all", 0), Look::Text, true, theme, cx)
                .child(if downloads && library.filter != Kind::All { "Show All Downloads" } else { "Clear Search" })
                .on_click(cx.listener(|this, _, window, cx| {
                    if let Some(library) = &mut this.library {
                        library.search = TextField::default();
                    library.query.clear();
                        library.filter = Kind::All;
                        library.highlight = None;
                    }
                    window.focus(&this.library_focus, cx);
                    cx.notify();
                }))
                .into_any_element();
            let state = match (downloads, searching) {
                (_, true) => view_state(State::Empty("search"), "Nothing matches", Some(clear), theme),
                (true, false) => view_state(State::Empty("arrow-down-to-line"), "Files you download show up here", None, theme),
                (false, false) => view_state(State::Empty("archive"), "Tabs you close, and Today tabs left idle, fold away here", None, theme),
            };
            slide_in(state, "library-empty", 0.)
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(div().flex_none().px(px(13.)).py(px(10.)).flex().gap(px(8.)).child(search).children(filter))
            .child(fold_rule(theme))
            .child(
                div()
                    .id("library-list")
                    .debug_selector(|| "library-list".into())
                    .track_focus(&library.list_focus)
                    .on_key_down(cx.listener(Self::on_fold_list_key))
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| this.focus_fold_list(window, cx)))
                    .track_scroll(&library.scroll)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(9.))
                    .pb(px(6.))
                    .flex()
                    .flex_col()
                    .children(banner)
                    .children(children)
                    .children(empty),
            )
            .child(Self::fold_footer(summary, action, theme))
            .into_any_element()
    }

    /// Group headers with how many rows each holds, and the child index of the keyboard's row.
    /// A header of finished downloads has a menu to remove its group.
    fn grouped(&self, rows: Vec<Row>, downloads: bool, theme: &Theme, cx: &mut Context<Self>) -> (Vec<AnyElement>, Option<usize>) {
        let mut out = Vec::new();
        let mut hl = None;
        let mut rows = rows.into_iter().peekable();
        let mut g = 0;
        while let Some(first) = rows.next() {
            let group = first.group.clone();
            let mut members = vec![first];
            while let Some(row) = rows.next_if(|r| r.group == group) {
                members.push(row);
            }
            let n = members.iter().filter(|r| r.counted).count();
            let key = ("library-group", g);
            g += 1;
            let header = div()
                .id(key)
                .debug_selector(move || format!("library-group-{}", key.1))
                .flex_none()
                .mt(px(8.))
                .pt(px(5.))
                .pb(px(5.))
                .px(px(6.))
                .flex()
                .items_center()
                .rounded(r(6.))
                .bg(fade(theme.hover, if self.menu_for == Some(key) { 1. } else { 0. }))
                .text_size(px(10.5))
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(ink_soft(theme))
                .child(div().flex_1().child(group.to_uppercase()))
                .when(n > 0, |d| d.child(div().font_weight(gpui::FontWeight::NORMAL).child(n.to_string())));
            let header = if downloads && group != DOWNLOADING { self.with_menu(header, key, MenuKind::DownloadGroup(group), cx) } else { header };
            out.push(header.into_any_element());
            for row in members {
                if row.hl {
                    hl = Some(out.len());
                }
                out.push(row.el);
            }
        }
        (out, hl)
    }

    /// Tabs land here without being asked, so the list says why.
    fn archive_banner(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let after = match self.settings.archive_after_hours {
            24 => "a day".to_string(),
            168 => "a week".to_string(),
            h => format!("{h}h"),
        };
        div()
            .flex_none()
            .mt(px(8.))
            .h(px(33.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(r(9.))
            .bg(fade(theme.accent, 0.12))
            .text_size(px(12.))
            .child(icon("hourglass", 15., theme.accent))
            .child(div().flex_1().min_w_0().truncate().text_color(theme.ink_muted).child(format!("Tabs fold away after {after} idle")))
            .child(
                self.pressable(("library-archive-change", 0), Look::Text, true, theme, cx)
                    .child("Change")
                    .on_click(cx.listener(|this, _, _, cx| this.open_settings_at(Some(crate::settings::Tab::General), Some("archive"), cx))),
            )
            .into_any_element()
    }

    /// A row: thumbnail, title, detail; `sel` is how highlighted it is. The detail ends in a
    /// host where it has one, so it is cut on the left.
    fn library_row(
        &self,
        key: crate::motion::Key,
        thumb: AnyElement,
        (title, detail): (gpui::Div, String),
        sel: f32,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        self.pressable(key, Look::Row(sel), true, theme, cx)
            .h(px(ROW_H))
            .px(px(10.))
            .gap(px(10.))
            .child(div().size(px(30.)).flex_none().flex().items_center().justify_center().child(thumb))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(title.text_size(px(13.)).font_weight(gpui::FontWeight::SEMIBOLD))
                    .child(cut_left(div()).text_size(px(11.5)).text_color(ink_soft(theme)).child(detail)),
            )
    }

    /// The rows that are leaving, as rows that close up; each in the group it was in.
    fn leaving_rows(&self, library: &Library, now: i64, theme: &Theme) -> Vec<(i64, Row)> {
        library
            .leaving
            .iter()
            .filter_map(|l| {
                let t = self.motion.get(("library-leave", l.n), Feel::Glide);
                (t > 0.01).then(|| {
                    let thumb = l
                        .favicon
                        .as_ref()
                        .and_then(|f| self.favicons.get(f).cloned())
                        .map(|image| img(image).size(px(18.)).rounded(r(4.)).into_any_element())
                        .unwrap_or_else(|| icon(l.icon, 18., theme.ink_muted).into_any_element());
                    let el = div()
                        .flex_none()
                        .h(px(ROW_H * t))
                        .opacity(t)
                        .overflow_hidden()
                        .px(px(10.))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(div().size(px(30.)).flex_none().flex().items_center().justify_center().child(thumb))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .child(div().truncate().text_size(px(13.)).font_weight(gpui::FontWeight::SEMIBOLD).child(l.title.clone()))
                                .child(cut_left(div()).text_size(px(11.5)).text_color(ink_soft(theme)).child(l.detail.clone())),
                        );
                    (l.at, Row { group: ago(now, l.at), el: el.into_any_element(), counted: false, hl: false })
                })
            })
            .collect()
    }

    fn download_rows(&self, library: &Library, focused: bool, theme: &Theme, cx: &mut Context<Self>) -> Vec<Row> {
        let items = self.fold_items(cx);
        let hl = |i: usize| focused && library.highlight == Some(i);
        let mut rows = Vec::new();
        let list = self.host.downloads().read(cx).items.clone();
        for (n, item) in items.iter().enumerate() {
            let Item::Running(id) = *item else { continue };
            let Some(d) = list.iter().find(|d| d.id == id) else { continue };
            rows.push(Row { group: DOWNLOADING.into(), el: self.running_row(d, hl(n), theme, cx), counted: true, hl: hl(n) });
        }
        let now = now() as i64;
        let mut saved: Vec<(i64, Row)> = Vec::new();
        for (n, item) in items.iter().enumerate() {
            let Item::Saved(i) = *item else { continue };
            let d = &self.saved_downloads[i];
            let el = self.saved_row(i, *item, d, library.opened, hl(n), theme, cx);
            saved.push((d.finished_at, Row { group: ago(now, d.finished_at), el, counted: true, hl: hl(n) }));
        }
        saved.extend(self.leaving_rows(library, now, theme));
        saved.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
        rows.extend(saved.into_iter().map(|(_, r)| r));
        rows
    }

    /// A running download: its bar slides to each new value; with no size known, a stripe
    /// runs across it (and holds still under reduce motion). One Chrome holds for Keep or
    /// Discard says so, and a click opens the downloads popover where both are.
    fn running_row(&self, d: &baa_web::Download, hl: bool, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let id = d.id;
        let waiting = d.danger.is_some();
        let fraction = (d.total_bytes > 0).then(|| (d.received_bytes as f32 / d.total_bytes as f32).clamp(0., 1.));
        let (_, _, icon_name) = file_kind(&d.path);
        let name = if d.path.is_empty() { host_of(&d.url) } else { file_name(&d.path) };
        let name = if name.is_empty() { "Starting…".to_string() } else { name };
        let detail = match (waiting, d.total_bytes > 0) {
            (true, _) => "Waiting for you to keep or discard it".to_string(),
            (false, true) => format!("{} of {}", crate::prompts::bytes(d.received_bytes), crate::prompts::bytes(d.total_bytes)),
            (false, false) => crate::prompts::bytes(d.received_bytes),
        };
        let cancel = self.pressable(("library-cancel", id), Look::Icon("x"), true, theme, cx).on_click(cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            this.host.cancel_download(id);
        }));
        let key = ("library-running", id);
        let sel = self.follow(("library-hl-running", id), hl, cx);
        let row = self
            .library_row(key, icon(icon_name, 19., theme.ink_muted).into_any_element(), (cut_left(div()).child(name), detail), sel, theme, cx)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.set_highlight(Item::Running(id), cx);
                this.review_download(id, window, cx);
            }))
            .child(self.tip(cancel, "Cancel Download", None));
        let row = self.with_menu(row, key, MenuKind::RunningDownload { id, url: d.url.clone(), waiting }, cx);
        let bar = div().h_full().rounded(r(2.)).bg(if waiting { gpui::Hsla::from(crate::theme::surface::warn()) } else { theme.accent });
        let bar = match fraction {
            Some(f) => bar.w(relative(self.glide(("library-progress", id), f, cx).clamp(0.03, 1.))).into_any_element(),
            None if cx.reduce_motion() => bar.w(relative(0.3)).into_any_element(),
            None => bar
                .w(relative(0.3))
                .with_animation(("library-stripe", id), Animation::new(Duration::from_millis(1400)).repeat(), |el, t| el.relative().left(relative(1.3 * t - 0.3)))
                .into_any_element(),
        };
        let card = raised(div().flex().flex_col().rounded(r(11.)), theme)
            .child(row)
            .child(div().mx(px(50.)).mb(px(8.)).h(px(4.)).rounded(r(2.)).overflow_hidden().bg(theme.divider).child(bar));
        crate::browser::drop_in(card, ("library-new-running", id)).into_any_element()
    }

    /// A finished download. A click opens it (a double-click still opens it once), the
    /// pointer reveals Show in Finder and "…", and it drags out to Finder. A file moved or
    /// deleted since is faint and says so.
    #[allow(clippy::too_many_arguments)]
    fn saved_row(&self, i: usize, item: Item, d: &DownloadRecord, opened: i64, hl: bool, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let path = PathBuf::from(&d.path);
        let present = path.exists();
        let (kind, _, icon_name) = file_kind(&d.path);
        let muted = theme.ink_muted;
        let thumb = if kind == Kind::Images && present {
            img(path.clone())
                .size(px(30.))
                .rounded(r(6.))
                .object_fit(gpui::ObjectFit::Cover)
                .with_fallback(move || icon(icon_name, 19., muted).into_any_element())
                .into_any_element()
        } else {
            icon(icon_name, 19., muted).into_any_element()
        };
        let detail = if present { detail(&d.path, &d.url) } else { "Moved or deleted".into() };
        let key = ("library-download", i as u64);
        let sel = self.follow(("library-hl-download", i as u64), hl, cx);
        let shown = self.lit(key).max(sel);
        let kind_menu = MenuKind::Download { path: d.path.clone(), url: d.url.clone() };
        let open = d.path.clone();
        // The file name keeps its end in sight: the extension says what it is.
        let row = self
            .library_row(key, thumb, (cut_left(div()).child(file_name(&d.path)), detail), sel, theme, cx)
            .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                if e.click_count() > 1 {
                    return;
                }
                this.set_highlight(item, cx);
                this.open_download(&open, cx);
            }));
        let row = if present {
            let reveal = path.clone();
            let finder = self.pressable(("library-reveal", i as u64), Look::Icon("folder-open"), true, theme, cx).opacity(shown).on_click(cx.listener(
                move |_, _, _, cx| {
                    cx.stop_propagation();
                    cx.reveal_path(&reveal);
                },
            ));
            row.child(self.tip(finder, "Show in Finder", None))
                .on_drag(DraggedFile { path: path.clone(), theme: *theme }, |d, _, _, cx| cx.new(|_| d.clone()))
                .external_drag_payload(|d: &DraggedFile, _, _| Some(ExternalDragPayload::Files(FileDragPaths::new([(d.path.clone(), false)]))))
        } else {
            row
        };
        let row = row.child(self.more_button(("library-more", i as u64), key, kind_menu.clone(), theme, cx).opacity(shown));
        let row = self.with_menu(row, key, kind_menu, cx).when(!present, |d| d.opacity(0.55));
        if d.finished_at >= opened {
            crate::browser::drop_in(row, ElementId::Name(format!("library-new-{}", d.path).into())).into_any_element()
        } else {
            row.into_any_element()
        }
    }

    fn archive_rows(&self, library: &Library, focused: bool, theme: &Theme, cx: &mut Context<Self>) -> Vec<Row> {
        let now = now() as i64;
        let mut rows: Vec<(i64, Row)> = Vec::new();
        for (n, item) in self.fold_items(cx).into_iter().enumerate() {
            let Item::Archived(id) = item else { continue };
            let Some(t) = self.session.archived().iter().find(|t| t.id == id) else { continue };
            let at = t.archived_at.unwrap_or(t.last_active) as i64;
            let (title, url, favicon) = (tab_title(t).to_string(), t.url.clone(), t.favicon.clone());
            // The mock's site tile: the favicon on a raised square.
            let thumb = div()
                .size(px(30.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(r(8.))
                .bg(theme.glass_strong)
                .child(
                    favicon
                        .and_then(|f| self.favicons.get(&f).cloned())
                        .map(|image| img(image).size(px(18.)).rounded(r(4.)).into_any_element())
                        .unwrap_or_else(|| icon("globe", 18., theme.ink_muted).into_any_element()),
                )
                .into_any_element();
            let hl = focused && library.highlight == Some(n);
            let key = ("library-archived", id.0);
            let sel = self.follow(("library-hl-archived", id.0), hl, cx);
            let shown = self.lit(key).max(sel);
            let row = self
                .library_row(key, thumb, (div().truncate().child(title), host_of(&url)), sel, theme, cx)
                .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| this.restore_archived_tab(id, e.modifiers().platform, window, cx)))
                .on_mouse_up(MouseButton::Middle, cx.listener(move |this, _, window, cx| this.restore_archived_tab(id, true, window, cx)))
                .child(self.more_button(("library-tab-more", id.0), key, MenuKind::ArchivedTab(id), theme, cx).opacity(shown));
            let row = self.with_menu(row, key, MenuKind::ArchivedTab(id), cx);
            rows.push((at, Row { group: ago(now, at), el: row.into_any_element(), counted: true, hl }));
        }
        rows.extend(self.leaving_rows(library, now, theme));
        rows.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
        rows.into_iter().map(|(_, r)| r).collect()
    }

    /// A finished download's menu. A file moved or deleted since can only be forgotten.
    pub(crate) fn download_menu(&self, path: &str, url: &str) -> Vec<MenuEntry<H>> {
        let present = Path::new(path).exists();
        let (open, reveal, link, forget) = (path.to_string(), path.to_string(), url.to_string(), path.to_string());
        vec![
            entry("Open", present, move |_, _, cx| cx.open_with_system(Path::new(&open))),
            entry("Show in Finder", present, move |_, _, cx| cx.reveal_path(Path::new(&reveal))),
            MenuEntry::Separator,
            entry("Copy Download Link", true, move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(link.clone()))),
            MenuEntry::Separator,
            entry("Remove from List", true, move |this, _, cx| this.remove_downloads(std::slice::from_ref(&forget), cx)),
        ]
    }

    pub(crate) fn running_download_menu(&self, id: u64, url: &str, waiting: bool) -> Vec<MenuEntry<H>> {
        let link = url.to_string();
        let mut items = Vec::new();
        if waiting {
            items.push(entry("Keep or Discard…", true, move |this, window, cx| this.review_download(id, window, cx)));
        }
        items.push(entry("Cancel Download", true, move |this: &mut Browser<H>, _, _| this.host.cancel_download(id)));
        items.push(MenuEntry::Separator);
        items.push(entry("Copy Download Link", true, move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(link.clone()))));
        items
    }

    /// A group header's menu: the group's rows the search and the filter show, off the list.
    pub(crate) fn download_group_menu(&self, group: &str) -> Vec<MenuEntry<H>> {
        let now = now() as i64;
        let paths: Vec<String> = self
            .saved_shown()
            .into_iter()
            .map(|i| &self.saved_downloads[i])
            .filter(|d| ago(now, d.finished_at) == group)
            .map(|d| d.path.clone())
            .collect();
        if paths.is_empty() {
            return Vec::new();
        }
        let label = format!("Remove {} from List", plural(paths.len(), "Download"));
        vec![entry(label, true, move |this, _, cx| this.remove_downloads(&paths, cx))]
    }

    pub(crate) fn archived_tab_menu(&self, id: TabId) -> Vec<MenuEntry<H>> {
        let Some(url) = self.session.archived().iter().find(|t| t.id == id).map(|t| t.url.clone()) else { return Vec::new() };
        vec![
            entry("Restore", true, move |this, window, cx| this.restore_archived_tab(id, false, window, cx)),
            entry("Restore in Background", true, move |this, window, cx| this.restore_archived_tab(id, true, window, cx)),
            MenuEntry::Separator,
            entry("Copy Link", true, move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(url.clone()))),
        ]
    }

    pub(crate) fn library_filter_menu(&self) -> Vec<MenuEntry<H>> {
        let current = self.library.as_ref().map_or(Kind::All, |l| l.filter);
        KINDS
            .iter()
            .map(|&(kind, label)| MenuEntry::Item {
                label: label.into(),
                checked: kind == current,
                enabled: true,
                run: Box::new(move |this: &mut Browser<H>, _: &mut Window, cx: &mut Context<Browser<H>>| {
                    if let Some(library) = &mut this.library {
                        library.filter = kind;
                        library.highlight = None;
                    }
                    cx.notify();
                }),
            })
            .collect()
    }
}

/// The group running downloads are under.
const DOWNLOADING: &str = "Downloading";
/// A Downloads or Archived Tabs row.
const ROW_H: f32 = 52.;

/// A download the filter's kind and every word of the search keep.
fn keeps(filter: Kind, query: &str, path: &str, url: &str) -> bool {
    (filter == Kind::All || file_kind(path).0 == filter) && matches(query, &[&file_name(path), url])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ages_read_like_arc() {
        let day = 86_400;
        assert_eq!(ago(10 * day, 10 * day), "Today");
        assert_eq!(ago(10 * day, 9 * day), "Yesterday");
        assert_eq!(ago(10 * day, 7 * day), "3 days ago");
        assert_eq!(ago(30 * day, 22 * day), "1 week ago");
        assert_eq!(ago(100 * day, 30 * day), "2 months ago");
    }

    #[test]
    fn downloads_say_what_and_where_from() {
        assert_eq!(detail("/d/hachiman.zip", "https://release-assets.github.com/x"), "Zip Archive from release-assets.github.com");
        assert_eq!(detail("/d/r.ics", "blob:https://a.example/1"), "Calendar Event");
        assert_eq!(file_kind("/d/A.JPEG").0, Kind::Images);
        assert!(matches("hach zip", &["hachiman-macos.zip", "https://x"]));
    }
}
