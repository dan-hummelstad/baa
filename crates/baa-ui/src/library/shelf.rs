//! The Shelf in the Fold: what you put down while looking around, by the trail it came from.

use super::trails::*;
use super::*;
use baa_model::{ShelfItem, Thing, Visit};
use baa_web::PageHandle;
use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use gpui::{ClipboardEntry, ClipboardItem, DragMoveEvent, Entity, ExternalPaths, Image, ImageFormat, WeakEntity};
use serde_json::Value;
use std::{collections::HashMap, sync::Arc};

/// A larger picture is refused: the Shelf reads all of its pictures into memory.
const PICTURE_MAX: usize = 20 << 20;
const TILE_H: f32 = 136.;
const SCRIPT: &str = include_str!("shelf.js");
const NO_SHELF: &str = "Incognito windows have no Shelf";

/// What the Fold and the map show of the Shelf; the store has the truth.
#[derive(Default)]
pub(crate) struct Shelf {
    /// Newest first. A picture's bytes are in `pictures`.
    pub(crate) items: Vec<ShelfItem>,
    pictures: HashMap<i64, Arc<Image>>,
    pub(super) only: Option<What>,
    /// A drag that could go on the Shelf is over the sidebar: files (gpui's drags), or anything
    /// else (`drop_target.rs`).
    files_over: bool,
    over: bool,
    #[cfg(target_os = "macos")]
    drop_target: Option<std::rc::Rc<super::drop_target::DropTarget>>,
}

impl Shelf {
    pub(super) fn wanted(&self) -> bool {
        self.files_over || self.over
    }
}

/// A drag over the sidebar that is no file. Only macOS tells of those.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Debug, PartialEq)]
pub(crate) enum Dragged {
    Over(bool),
    /// `own`: out of the page in this window.
    Put { thing: Thing, title: String, own: bool },
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum What {
    Links,
    Text,
    Pictures,
    Files,
}

/// The page something was taken from.
#[derive(Clone, Default)]
pub(crate) struct Source {
    pub(crate) page: String,
    pub(crate) title: String,
    pub(crate) visit: Option<i64>,
}

impl From<&Visit> for Source {
    fn from(v: &Visit) -> Self {
        Self { page: v.url.clone(), title: v.title.clone(), visit: Some(v.id) }
    }
}

fn what(item: &ShelfItem) -> What {
    match item.thing {
        Thing::Link(_) => What::Links,
        Thing::Text(_) => What::Text,
        Thing::Image(_) => What::Pictures,
        Thing::File(_) => What::Files,
    }
}

/// What the map calls it on the page it came from.
pub(super) fn chip(item: &ShelfItem) -> String {
    match &item.thing {
        Thing::Link(_) => "Link".into(),
        Thing::Text(_) => "Quote".into(),
        Thing::Image(_) => "Picture".into(),
        Thing::File(path) => file_name(path),
    }
}

pub(super) fn matching(item: &ShelfItem, query: &str) -> bool {
    let own = match &item.thing {
        Thing::Link(s) | Thing::Text(s) | Thing::File(s) => s,
        Thing::Image(_) => "picture",
    };
    matches(query, &[&item.title, &item.page_title, &item.page, own])
}

fn picture_format(bytes: &[u8]) -> Option<(ImageFormat, &'static str)> {
    use image::ImageFormat as F;
    Some(match image::guess_format(bytes).ok()? {
        F::Png => (ImageFormat::Png, "png"),
        F::Jpeg => (ImageFormat::Jpeg, "jpg"),
        F::Gif => (ImageFormat::Gif, "gif"),
        F::WebP => (ImageFormat::Webp, "webp"),
        F::Bmp => (ImageFormat::Bmp, "bmp"),
        F::Tiff => (ImageFormat::Tiff, "tiff"),
        _ => return None,
    })
}

/// Text that is one web address is a link.
pub(crate) fn text_thing(text: &str) -> Option<Thing> {
    match text.trim() {
        "" => None,
        t if baa_model::is_web(t) && !t.contains(char::is_whitespace) => Some(Thing::Link(t.into())),
        _ => Some(Thing::Text(text.into())),
    }
}

/// What `shelf.js` found, by the page's word: `put_on_shelf` checks it.
fn found_thing(found: &Value) -> Option<(Thing, String)> {
    let title = found["title"].as_str().unwrap_or_default().to_string();
    if let Some(text) = found["text"].as_str() {
        return Some((text_thing(text)?, title));
    }
    if let Some(link) = found["link"].as_str() {
        return Some((Thing::Link(link.into()), title));
    }
    let bytes = BASE64.decode(found["data"].as_str()?).ok()?;
    picture_format(&bytes)?;
    Some((Thing::Image(bytes), title))
}

/// `area` of a base64 PNG, its edges as shares of the whole.
fn cut_out(png: &str, area: &Value) -> Option<Vec<u8>> {
    let whole = image::load_from_memory_with_format(&BASE64.decode(png).ok()?, image::ImageFormat::Png).ok()?;
    let edge = |i: usize, size: u32| Some((area[i].as_f64()?.clamp(0., 1.) * size as f64).round() as u32);
    let (x, y) = (edge(0, whole.width())?, edge(1, whole.height())?);
    let (w, h) = (edge(2, whole.width())?.checked_sub(x)?, edge(3, whole.height())?.checked_sub(y)?);
    if w == 0 || h == 0 {
        return None;
    }
    let mut out = std::io::Cursor::new(Vec::new());
    whole.crop_imm(x, y, w, h).write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

fn files(paths: &ExternalPaths) -> Vec<(Thing, String)> {
    paths.paths().iter().map(|p| (Thing::File(p.to_string_lossy().into_owned()), String::new())).collect()
}

/// "6d": how long it still has.
fn left(item: &ShelfItem, days: u32, now: i64) -> String {
    match (item.kept, days) {
        (true, _) => "Kept".into(),
        (_, 0) => String::new(),
        _ => format!("{}d", ((item.at + days as i64 * 86_400 - now).max(1) as u64).div_ceil(86_400)),
    }
}

/// A thing on its way out of the Shelf. Files and pictures can leave the window.
#[derive(Clone)]
struct DraggedThing {
    name: String,
    glyph: &'static str,
    file: Option<PathBuf>,
    picture: Option<(i64, Arc<Image>)>,
    theme: Theme,
}

impl gpui::Render for DraggedThing {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        drag_label(self.glyph, self.name.clone(), &self.theme)
    }
}

impl DraggedThing {
    /// A picture is a file only once it leaves baa.
    fn payload(&self) -> Option<ExternalDragPayload> {
        let path = match (&self.file, &self.picture) {
            (Some(file), _) => file.clone(),
            (None, Some((id, picture))) => {
                let (_, ext) = picture_format(&picture.bytes)?;
                let dir = std::env::temp_dir().join("baa-shelf");
                let path = dir.join(format!("picture-{id}.{ext}"));
                if let Err(e) = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&path, &picture.bytes)) {
                    log::error!("writing a picture to drag: {e}");
                    return None;
                }
                path
            }
            _ => return None,
        };
        Some(ExternalDragPayload::Files(FileDragPaths::new([(path, false)])))
    }
}

type Group<'a> = (Option<i64>, String, Vec<&'a ShelfItem>);

impl<H: WebHost> Browser<H> {
    /// Where things go. None in an incognito window, which has no store, and in an incognito Space.
    fn shelf_store(&self) -> Option<std::rc::Rc<baa_model::Store>> {
        self.store.clone().filter(|_| !self.private && self.active_space().is_none_or(|s| !s.ephemeral))
    }

    pub(crate) fn shelf_changed(&mut self, cx: &mut Context<Self>) {
        let days = self.settings.shelf_days;
        let found = self.store().map_or(Ok(Vec::new()), |s| s.shelf(now() as i64, days));
        let items = found.unwrap_or_else(|e| {
            log::error!("reading the Shelf: {e}");
            Vec::new()
        });
        let was = std::mem::take(&mut self.shelf.items);
        // An id may be another thing's by now, if another window took this one off.
        self.shelf.pictures.retain(|id, _| items.iter().any(|i| i.id == *id && was.contains(i)));
        for item in items.iter().filter(|i| matches!(i.thing, Thing::Image(_))) {
            if self.shelf.pictures.contains_key(&item.id) {
                continue;
            }
            match self.store().map_or(Ok(Vec::new()), |s| s.shelf_picture(item.id)) {
                Ok(bytes) => {
                    if let Some((format, _)) = picture_format(&bytes) {
                        self.shelf.pictures.insert(item.id, Arc::new(Image::from_bytes(format, bytes)));
                    }
                }
                Err(e) => log::error!("reading the Shelf: {e}"),
            }
        }
        self.shelf.items = items;
        self.trails.listed.take();
        self.clamp_highlight(cx);
        cx.notify();
    }

    /// Each thing with its title. The page they are from says nothing about them: a link is
    /// http(s) or it is dropped, and a picture is one only if its bytes say so.
    pub(crate) fn put_on_shelf(&mut self, things: Vec<(Thing, String)>, from: Source, cx: &mut Context<Self>) {
        let Some(store) = self.shelf_store() else { return self.show_toast(NO_SHELF, cx) };
        let mut put = 0;
        for (thing, title) in things {
            if matches!(&thing, Thing::Image(b) if b.len() > PICTURE_MAX || picture_format(b).is_none()) {
                continue;
            }
            let (page, page_title) = (from.page.clone(), from.title.clone());
            let item = ShelfItem { id: 0, thing, title, page, page_title, visit: from.visit, at: now() as i64, kept: false };
            match store.shelve(&item) {
                Ok(id) => put += id.is_some() as usize,
                Err(e) => log::error!("putting on the Shelf: {e}"),
            }
        }
        self.shelf_changed(cx);
        if put == 0 {
            return self.show_toast("That cannot go on the Shelf", cx);
        }
        if self.library.as_ref().is_some_and(|l| l.section == Section::Shelf) {
            return;
        }
        let text = if put == 1 { "On the Shelf".to_string() } else { format!("{put} things on the Shelf") };
        self.show_toast_action(text, "Show", |this, window, cx| this.open_library(Section::Shelf, window, cx), cx);
    }

    pub(crate) fn shelve_visits(&mut self, ids: &[i64], cx: &mut Context<Self>) {
        let visits: Vec<Visit> = ids.iter().filter_map(|id| self.visit(*id).map(|(_, v)| v.clone())).collect();
        let Some(store) = self.shelf_store() else { return self.show_toast(NO_SHELF, cx) };
        drop(store);
        for v in visits {
            self.put_on_shelf(vec![(Thing::Link(v.url.clone()), v.title.clone())], (&v).into(), cx);
        }
    }

    pub(super) fn paste_on_shelf(&mut self, cx: &mut Context<Self>) {
        let entries = cx.read_from_clipboard().map_or(Vec::new(), |c| c.entries);
        let (mut things, mut texts) = (Vec::new(), Vec::new());
        for entry in entries {
            match entry {
                ClipboardEntry::Image(image) => things.push((Thing::Image(image.bytes), String::new())),
                ClipboardEntry::ExternalPaths(paths) => things.extend(files(&paths)),
                ClipboardEntry::String(s) => texts.extend(text_thing(s.text()).map(|t| (t, String::new()))),
            }
        }
        // A copied picture or file also comes as its address or name.
        if things.is_empty() {
            things = texts;
        }
        if things.is_empty() {
            return self.show_toast("Nothing to paste", cx);
        }
        self.put_on_shelf(things, Source::default(), cx);
    }

    /// Puts what is at (`x`, `y`) of `page`'s view on the Shelf, or else the page itself.
    pub(crate) fn shelve_from_page(&mut self, page: &Entity<H::Page>, (x, y): (f32, f32), from: Source, scale: f32, cx: &mut Context<Self>) {
        let script = format!("({SCRIPT})({x}, {y}, {scale}, {PICTURE_MAX})");
        let itself = (Thing::Link(from.page.clone()), from.title.clone());
        let (this, shown) = (cx.weak_entity(), page.downgrade());
        page.read(cx).eval_value(&script, Box::new(move |found, cx| {
            let found = found.unwrap_or_else(|e| {
                log::warn!("asking a page what to shelve: {e}");
                Value::Null
            });
            let put = move |this: &WeakEntity<Self>, thing: (Thing, String), cx: &mut App| {
                this.update(cx, |this, cx| this.put_on_shelf(vec![thing], from, cx)).ok();
            };
            if let Some(thing) = found_thing(&found) {
                return put(&this, thing, cx);
            }
            let (Some(address), Some(page)) = (found["image"].as_str().map(String::from), shown.upgrade()) else {
                return put(&this, itself, cx);
            };
            // ponytail: what the window shows of it, at that size. The picture itself needs a CDP
            // method that reads any resource of the page (Page.getResourceContent).
            page.read(cx).screenshot(Box::new(move |shot, cx| {
                let thing = match shot.ok().and_then(|png: String| cut_out(png.as_str(), &found["box"])) {
                    Some(bytes) => Thing::Image(bytes),
                    None => Thing::Link(address),
                };
                put(&this, (thing, found["title"].as_str().unwrap_or_default().into()), cx);
            }));
        }));
    }

    /// The same for a tab, unless it is incognito.
    pub(crate) fn shelve_from_tab(&mut self, tab: TabId, at: (f32, f32), scale: f32, cx: &mut Context<Self>) {
        let Some(from) = self.tab_source(tab) else { return self.show_toast(NO_SHELF, cx) };
        let Some((page, _)) = self.pages.get(&tab) else { return };
        self.shelve_from_page(&page.clone(), at, from, scale, cx);
    }

    /// None for an incognito tab.
    fn tab_source(&mut self, tab: TabId) -> Option<Source> {
        let (space, page, title) = self.session.tab(tab).map(|t| (t.space, t.url.clone(), t.title.clone()))?;
        if self.private || self.session.space(space).is_none_or(|s| s.ephemeral) {
            return None;
        }
        Some(Source { page, title, visit: self.walk_visit(tab).map(|v| v.id) })
    }

    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(crate) fn on_dragged(&mut self, dragged: Dragged, cx: &mut Context<Self>) {
        self.shelf.over = matches!(dragged, Dragged::Over(true));
        // gpui hears no mouse during the drag, so nothing else brings a hidden sidebar out.
        if !self.docked() {
            self.set_reveal(self.shelf.over, cx);
        }
        cx.notify();
        let Dragged::Put { thing, title, own } = dragged else { return };
        let from = self.active_tab().filter(|_| own).and_then(|t| self.tab_source(t)).unwrap_or_default();
        self.put_on_shelf(vec![(thing, title)], from, cx);
    }

    /// Each frame. `shown`: there is a sidebar to drop on.
    pub(crate) fn track_shelf_drags(&mut self, shown: bool, window: &Window, cx: &mut Context<Self>) {
        if !cx.has_active_drag() && std::mem::take(&mut self.shelf.files_over) && !self.docked() {
            self.set_reveal(false, cx);
        }
        #[cfg(target_os = "macos")]
        if !shown || self.shelf_store().is_none() {
            self.shelf.drop_target = None;
            self.shelf.over = false;
        } else if self.shelf.drop_target.is_none() {
            // Through a channel: AppKit asks in the middle of a drag, when gpui may be busy.
            let (tell, mut told) = futures::channel::mpsc::unbounded();
            let Some(target) = super::drop_target::DropTarget::new(window, tell) else { return };
            self.shelf.drop_target = Some(std::rc::Rc::new(target));
            cx.spawn(async move |this, cx| {
                while let Some(dragged) = futures::StreamExt::next(&mut told).await {
                    if this.update(cx, |this, cx| this.on_dragged(dragged, cx)).is_err() {
                        return;
                    }
                }
            })
            .detach();
        }
        #[cfg(not(target_os = "macos"))]
        let _ = (shown, window);
    }

    /// Where a drag that is not files is the Shelf's: the sidebar, and while that is hidden the
    /// window's edge it comes out of.
    pub(crate) fn shelf_drop_edge(&self) -> Option<impl IntoElement> {
        #[cfg(target_os = "macos")]
        return self.shelf.drop_target.clone().map(|target| {
            let (w, over_page) = (self.shelf_drop_width(), !self.docked() && self.peek.is_none());
            gpui::canvas(move |bounds, _, _| target.place(bounds, over_page), |_, _, _, _| {})
                .absolute()
                .top_0()
                .bottom_0()
                .w(px(w))
                .map(|d| if self.side() == baa_model::SidebarSide::Right { d.right_0() } else { d.left_0() })
        });
        #[cfg(not(target_os = "macos"))]
        None::<gpui::Div>
    }

    /// The whole sidebar takes files.
    pub(crate) fn shelf_drop_area(&self, sidebar: gpui::Div, cx: &mut Context<Self>) -> gpui::Div {
        sidebar
            .on_drag_move(cx.listener(|this, e: &DragMoveEvent<ExternalPaths>, _, cx| {
                let over = e.bounds.contains(&e.event.position) && this.shelf_store().is_some();
                if std::mem::replace(&mut this.shelf.files_over, over) != over {
                    cx.notify();
                }
            }))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| this.put_on_shelf(files(paths), Source::default(), cx)))
    }

    /// Up at the sidebar's bottom for as long as the drag is over it.
    pub(crate) fn render_shelf_well(&self, theme: &Theme) -> Option<AnyElement> {
        self.shelf.wanted().then(|| {
            div()
                .debug_selector(|| "shelf-well".into())
                .flex_none()
                .mt(px(8.))
                .h(px(124.))
                .p(px(14.))
                .rounded(r(12.))
                .border_2()
                .border_color(theme.accent)
                .bg(fade(theme.accent, 0.14))
                .flex()
                .flex_col()
                .justify_end()
                .gap(px(4.))
                .child(icon("layers", 20., theme.accent))
                .child(div().mt(px(4.)).text_size(px(13.)).font_weight(gpui::FontWeight::BOLD).text_color(theme.ink).child("Put on the Shelf"))
                .child(div().text_size(px(11.5)).text_color(ink_soft(theme)).child("Keeps it, and where it came from"))
                .with_animation(
                    "shelf-well-in",
                    gpui::Animation::new(std::time::Duration::from_millis(160)).with_easing(gpui::ease_out_quint()),
                    |d, t| d.opacity(t).h(px(124. * (0.6 + 0.4 * t))),
                )
                .into_any_element()
        })
    }

    /// `el` takes downloads and pages from the map; files go anywhere on the sidebar.
    pub(super) fn shelf_target<E: InteractiveElement>(&self, el: E, theme: &Theme, cx: &mut Context<Self>) -> E {
        let lit = fade(theme.accent, 0.12);
        el.drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(lit))
            .drag_over::<DraggedVisit>(move |s, _, _, _| s.bg(lit))
            .drag_over::<DraggedFile>(move |s, _, _, _| s.bg(lit))
            .on_drop(cx.listener(|this, visit: &DraggedVisit, _, cx| this.shelve_visits(&[visit.id], cx)))
            .on_drop(cx.listener(|this, file: &DraggedFile, _, cx| {
                let path = file.path.to_string_lossy().into_owned();
                this.put_on_shelf(vec![(Thing::File(path), String::new())], Source::default(), cx)
            }))
    }

    /// By trail, the one something was put down from last first; tiles before rows.
    fn shelf_groups(&self) -> Vec<Group<'_>> {
        let query = self.library.as_ref().map_or("", |l| l.search.text.trim());
        let mut groups: Vec<Group> = Vec::new();
        for item in self.shelf.items.iter().filter(|i| matching(i, query) && self.shelf.only.is_none_or(|w| w == what(i))) {
            let trail = item.visit.and_then(|v| self.visit(v)).map(|(w, _)| &w.trail);
            let (id, name) = match trail {
                Some(trail) => (Some(trail.id), trail_title(trail)),
                None if item.page.is_empty() => (None, "From outside baa".into()),
                None => (None, "From other pages".into()),
            };
            match groups.iter_mut().find(|g| (g.0, &g.1) == (id, &name)) {
                Some(group) => group.2.push(item),
                None => groups.push((id, name, vec![item])),
            }
        }
        for (_, _, items) in &mut groups {
            items.sort_by_key(|i| !is_tile(i));
        }
        groups
    }

    pub(super) fn shelf_items(&self) -> Vec<Item> {
        self.shelf_groups().iter().flat_map(|(_, _, items)| items.iter().map(|i| Item::Shelf(i.id))).collect()
    }

    pub(super) fn render_shelf(&self, library: &Library, theme: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (days, key) = (self.settings.shelf_days, ("shelf-filter", 0));
        let only = self.shelf.only;
        let label = WHATS.iter().find(|(w, _)| Some(*w) == only).map_or("Everything", |(_, l)| *l);
        let filter = self
            .pressable(key, Look::Picker("list-filter", only.is_some()), true, theme, cx)
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| this.open_menu_for(key, MenuKind::ShelfFilter, e.position(), window, cx)))
            .child(label)
            .child(icon("chevron-down", 12., ink_soft(theme)));
        let paste = self
            .pressable(("shelf-paste", 0), Look::Picker("clipboard", false), !self.private, theme, cx)
            .child("Paste")
            .on_click(cx.listener(|this, _, _, cx| this.paste_on_shelf(cx)));
        let tools = div().flex().items_center().child(filter).child(div().flex_1()).child(paste).into_any_element();
        let before = (days > 0 && !self.shelf.items.is_empty()).then(|| {
            let change = self
                .pressable(("shelf-days", 0), Look::Text, true, theme, cx)
                .child("Change")
                .on_click(cx.listener(|this, _, _, cx| this.open_settings_at(Some(crate::settings::Tab::General), Some("shelf"), cx)));
            fold_banner("hourglass", format!("Things leave after {}", plural(days as usize, "day")), Some(change.into_any_element()), theme)
        });

        let focused = self.library_focus.is_focused(window) || library.list_focus.is_focused(window);
        let mut rows = Vec::new();
        let mut n = 0;
        for (trail, name, items) in self.shelf_groups() {
            let mut hl = || {
                n += 1;
                focused && library.highlight == Some(n - 1)
            };
            let (tiles, lines) = items.split_at(items.iter().filter(|i| is_tile(i)).count());
            for pair in tiles.chunks(2) {
                let tall = pair.iter().any(|i| what(i) == What::Pictures);
                let lit: Vec<bool> = pair.iter().map(|_| hl()).collect();
                let ids: Vec<(i64, bool)> = pair.iter().map(|i| i.id).zip(lit.iter().copied()).collect();
                // ponytail: tiles of text only are as high as their text, so they are always built.
                let el = if tall {
                    let theme = *theme;
                    lazy(TILE_H + 8., cx, move |this, cx| this.shelf_tiles(&ids, true, &theme, cx))
                } else {
                    self.shelf_tiles(&ids, false, theme, cx)
                };
                rows.push(Row { counted: pair.len(), trail, ..Row::new(name.clone(), el, lit.contains(&true)) });
            }
            for item in lines {
                let hl = hl();
                rows.push(Row { trail, ..Row::new(name.clone(), self.fold_row(Item::Shelf(item.id), hl, theme, cx), hl) });
            }
        }
        let searching = !library.search.text.trim().is_empty() || only.is_some();
        let empty = rows.is_empty().then(|| if searching { view_state(State::Empty("search"), "Nothing matches", None, theme).into_any_element() } else { self.empty_shelf(theme, cx) });
        let kept = self.shelf.items.iter().filter(|i| i.kept).count();
        let summary = match (self.private, self.shelf.items.len()) {
            (true, _) => NO_SHELF.into(),
            (_, n) if searching => format!("{} of {}", rows.iter().map(|r| r.counted).sum::<usize>(), plural(n, "thing")),
            (_, n) if kept > 0 => format!("{} · {kept} kept", plural(n, "thing")),
            (_, n) => plural(n, "thing"),
        };
        let action = if searching {
            Some(self.clear_search_button(theme, cx))
        } else {
            (!self.shelf.items.is_empty()).then(|| {
                self.pressable(("shelf-copy", 0), Look::Text, true, theme, cx)
                    .child("Copy all")
                    .on_click(cx.listener(|this, _, _, cx| this.copy_shelf(cx)))
                    .into_any_element()
            })
        };
        let frame = Frame { placeholder: "Search the Shelf", beside: None, tools: Some(tools), before: before.into_iter().collect(), rows, after: None, empty, summary, action };
        self.fold_frame(library, frame, theme, window, cx)
    }

    fn empty_shelf(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        if self.private {
            return view_state(State::Empty("layers"), NO_SHELF, None, theme).into_any_element();
        }
        let way = |glyph: &'static str, text: &'static str| {
            div().h(px(27.)).flex().items_center().gap(px(10.)).text_size(px(12.5)).text_color(theme.ink).child(icon(glyph, 15., theme.ink_muted)).child(text)
        };
        let leave = match self.settings.shelf_days {
            0 => String::new(),
            days => format!(", and leaves after {}", plural(days as usize, "day")),
        };
        div()
            .debug_selector(|| "shelf-empty".into())
            .flex_none()
            .px(px(28.))
            .pt(px(120.))
            .flex()
            .flex_col()
            .child(icon("layers", 26., theme.accent))
            .child(div().mt(px(8.)).text_size(px(15.)).font_weight(gpui::FontWeight::BOLD).text_color(theme.ink).child("Nothing on the Shelf"))
            .child(
                div()
                    .mt(px(4.))
                    .mb(px(12.))
                    .text_size(px(12.5))
                    .line_height(px(20.))
                    .text_color(theme.ink_muted)
                    .child(format!("Put down what you find while you look around. Each thing remembers the page it came from{leave}.")),
            )
            .child(way("mouse-pointer-2", "Drag a link, picture, text or file here"))
            .child(way("square-mouse-pointer", "Right-click, Put on Shelf"))
            .child(
                way("clipboard", "Paste")
                    .child(div().flex_1())
                    .child(div().px(px(6.)).py(px(1.)).rounded(r(5.)).bg(theme.hover).text_size(px(11.)).text_color(ink_soft(theme)).child(per_os("⌘V", "Ctrl V")))
                    .id("shelf-empty-paste")
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| this.paste_on_shelf(cx))),
            )
            .into_any_element()
    }

    /// Keep, show on its trail, take off.
    fn shelf_actions(&self, item: &ShelfItem, theme: &Theme, cx: &mut Context<Self>) -> [Option<AnyElement>; 3] {
        let (id, kept) = (item.id, item.kept);
        let trail = item.visit.and_then(|v| self.visit(v)).map(|(w, v)| (w.trail.id, v.id));
        let act = |key: &'static str, glyph: &'static str, tip: &'static str, cx: &mut Context<Self>| {
            self.tip(self.pressable((key, id as u64), Look::Icon(glyph), true, theme, cx).bg(theme.glass_strong), tip, None)
        };
        let keep = act("shelf-keep", if kept { "pin-off" } else { "pin" }, if kept { "Let Go" } else { "Keep" }, cx).on_click(cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            this.keep_on_shelf(id, !kept, cx);
        }));
        let show = trail.map(|(trail, visit)| {
            act("shelf-trail", "route", "Show on Trail", cx).on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.open_map(trail, Some(visit), window, cx);
            }))
        });
        let off = act("shelf-off", "x", "Take Off", cx).on_click(cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            this.take_off_shelf(id, cx);
        }));
        [Some(keep.into_any_element()), show.map(|e| e.into_any_element()), Some(off.into_any_element())]
    }

    fn dragged_thing(&self, item: &ShelfItem, theme: &Theme) -> DraggedThing {
        let (glyph, file) = match &item.thing {
            Thing::Link(_) => ("link", None),
            Thing::Text(_) => ("type", None),
            Thing::Image(_) => ("image", None),
            Thing::File(path) => (file_kind(path).2, Some(PathBuf::from(path))),
        };
        let picture = self.shelf.pictures.get(&item.id).map(|p| (item.id, p.clone()));
        DraggedThing { name: shelf_title(item), glyph, file, picture, theme: *theme }
    }

    fn shelf_tiles(&self, ids: &[(i64, bool)], tall: bool, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let items = ids.iter().filter_map(|(id, hl)| Some((self.shelf.items.iter().find(|i| i.id == *id)?, *hl)));
        let tiles: Vec<AnyElement> = items.map(|(i, hl)| self.shelf_tile(i, tall, hl, theme, cx)).collect();
        div().flex_none().mt(px(4.)).mb(px(4.)).flex().gap(px(8.)).children(tiles).into_any_element()
    }

    fn shelf_tile(&self, item: &ShelfItem, tall: bool, hl: bool, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let id = item.id;
        let key = ("shelf-tile", id as u64);
        let sel = self.follow(("shelf-hl", id as u64), hl, cx);
        let shown = self.lit(key).max(sel);
        let el = div().id(key).debug_selector(move || format!("shelf-tile-{id}"));
        let el = raised(self.wire(el, key, true, cx), theme)
            .relative()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .rounded(r(10.))
            .when(tall, |d| d.h(px(TILE_H)))
            .when(sel > 0.5, |d| d.border_color(theme.accent));
        let from = (!item.page_title.is_empty()).then(|| page_title(&item.page_title, &item.page));
        let el = match &item.thing {
            Thing::Text(text) => {
                // Shaping stops where the tile does.
                let text: String = crate::browser::plain_text(text.trim()).chars().take(400).collect();
                // Padding on the tile itself would make it the wider one of a pair.
                el.child(
                    div()
                    .p(px(11.))
                    .when(tall, |d| d.h_full())
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .text_size(px(12.5))
                    .line_height(px(18.))
                    .text_color(theme.ink)
                    .child(div().when(tall, |d| d.flex_1()).min_h_0().overflow_hidden().line_clamp(if tall { 5 } else { 4 }).child(text))
                    .children(from.map(|from| {
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .text_size(px(11.))
                            .line_height(px(14.))
                            .text_color(theme.ink_muted)
                            .child(icon("corner-down-right", 11., ink_soft(theme)))
                            .child(div().min_w_0().truncate().child(from))
                    })),
                )
            }
            _ => match self.shelf.pictures.get(&id) {
                Some(picture) => el.child(img(picture.clone()).size_full().rounded(r(9.)).object_fit(gpui::ObjectFit::Cover)),
                None => el.flex().items_center().justify_center().child(icon("image", 22., theme.ink_faint)),
            },
        };
        let actions = (shown > 0.).then(|| self.shelf_actions(item, theme, cx));
        let label = left(item, self.settings.shelf_days, now() as i64);
        let el = el
            .child(div().absolute().top(px(6.)).right(px(6.)).flex().gap(px(4.)).opacity(shown).children(actions.into_iter().flatten().flatten()))
            .when(item.kept, |d| {
                d.child(
                    div()
                        .absolute()
                        .right(px(7.))
                        .bottom(px(7.))
                        .px(px(6.))
                        .rounded(r(6.))
                        .bg(theme.glass_strong)
                        .text_size(px(10.5))
                        .text_color(theme.ink_muted)
                        .child(label),
                )
            })
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                this.set_highlight(Item::Shelf(id), cx);
                this.open_shelf_item(id, e.modifiers().secondary(), window, cx)
            }))
            .on_drag(self.dragged_thing(item, theme), |d, _, _, cx| cx.new(|_| d.clone()))
            .external_drag_payload(|d: &DraggedThing, _, _| d.payload());
        self.with_menu(el, key, MenuKind::ShelfItem(id), cx).into_any_element()
    }

    /// A link or a file; in a search's results, a text or a picture too.
    pub(super) fn shelf_row(&self, item: &ShelfItem, hl: bool, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let id = item.id;
        let key = ("shelf-row", id as u64);
        let sel = self.follow(("shelf-hl", id as u64), hl, cx);
        let shown = self.lit(key).max(sel);
        let from = if item.page_title.is_empty() { None } else { Some(format!("from {}", page_title(&item.page_title, &item.page))) };
        let (thumb, detail) = match &item.thing {
            Thing::Link(url) => (self.favicon_thumb(self.visit_icon(item), "link", theme), host_of(url)),
            Thing::File(path) => {
                let size = std::fs::metadata(path).ok().map(|m| if m.is_dir() { "Folder".into() } else { crate::prompts::bytes(m.len() as i64) });
                let detail = match (&size, from) {
                    (None, _) => "Moved or deleted".into(),
                    (Some(size), Some(from)) => format!("{from} · {size}"),
                    (Some(size), None) => size.clone(),
                };
                (icon(file_kind(path).2, 19., theme.ink_muted).into_any_element(), detail)
            }
            Thing::Text(_) => (icon("type", 18., theme.ink_muted).into_any_element(), from.unwrap_or_default()),
            Thing::Image(_) => {
                let thumb = match self.shelf.pictures.get(&id) {
                    Some(picture) => img(picture.clone()).size(px(30.)).rounded(r(6.)).object_fit(gpui::ObjectFit::Cover).into_any_element(),
                    None => icon("image", 18., theme.ink_muted).into_any_element(),
                };
                (thumb, from.unwrap_or_default())
            }
        };
        let title = match item.thing {
            Thing::File(_) => cut_left(div()),
            _ => div().truncate(),
        };
        let label = left(item, self.settings.shelf_days, now() as i64);
        let actions = (shown > 0.).then(|| self.shelf_actions(item, theme, cx));
        let row = self
            .library_row(key, thumb, (title.child(shelf_title(item)), detail), sel, theme, cx)
            .relative()
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                this.set_highlight(Item::Shelf(id), cx);
                this.open_shelf_item(id, e.modifiers().secondary(), window, cx)
            }))
            .child(div().flex_none().text_size(px(11.5)).text_color(ink_soft(theme)).opacity(1. - shown).child(label))
            .child(div().absolute().right(px(9.)).flex().gap(px(4.)).opacity(shown).children(actions.into_iter().flatten().flatten()))
            .on_drag(self.dragged_thing(item, theme), |d, _, _, cx| cx.new(|_| d.clone()))
            .external_drag_payload(|d: &DraggedThing, _, _| d.payload());
        self.with_menu(row, key, MenuKind::ShelfItem(id), cx).into_any_element()
    }

    fn visit_icon(&self, item: &ShelfItem) -> Option<&str> {
        let (_, v) = self.visit(item.visit?)?;
        matches!(&item.thing, Thing::Link(url) if *url == v.url).then_some(v.icon.as_str())
    }

    pub(crate) fn open_shelf_item(&mut self, id: i64, background: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.shelf.items.iter().find(|i| i.id == id) else { return };
        match item.thing.clone() {
            // The user's own pick, off their own Shelf.
            Thing::Link(url) => self.open_picked(&url, background, window, cx),
            Thing::File(path) => self.open_download(&path, cx),
            Thing::Text(_) | Thing::Image(_) => self.copy_shelf_item(id, cx),
        }
    }

    fn copy_shelf_item(&mut self, id: i64, cx: &mut Context<Self>) {
        let Some(item) = self.shelf.items.iter().find(|i| i.id == id) else { return };
        let clip = match (&item.thing, self.shelf.pictures.get(&id)) {
            (Thing::Link(s) | Thing::Text(s) | Thing::File(s), _) => ClipboardItem::new_string(s.clone()),
            (Thing::Image(_), Some(picture)) => ClipboardItem::new_image(picture),
            (Thing::Image(_), None) => return,
        };
        cx.write_to_clipboard(clip);
        self.show_toast("Copied", cx);
    }

    fn copy_shelf(&mut self, cx: &mut Context<Self>) {
        let all: Vec<&str> = self
            .shelf
            .items
            .iter()
            .filter_map(|i| match &i.thing {
                Thing::Link(s) | Thing::Text(s) | Thing::File(s) => Some(s.as_str()),
                Thing::Image(_) => None,
            })
            .collect();
        let n = all.len();
        cx.write_to_clipboard(ClipboardItem::new_string(all.join("\n\n")));
        self.show_toast(format!("Copied {}", plural(n, "thing")), cx);
    }

    fn keep_on_shelf(&mut self, id: i64, kept: bool, cx: &mut Context<Self>) {
        if let Some(Err(e)) = self.store().map(|s| s.keep(id, kept, now() as i64)) {
            log::error!("keeping on the Shelf: {e}");
        }
        self.shelf_changed(cx);
    }

    pub(super) fn take_off_shelf(&mut self, id: i64, cx: &mut Context<Self>) {
        let Some(mut was) = self.shelf.items.iter().find(|i| i.id == id).cloned() else { return };
        if let (Thing::Image(bytes), Some(store)) = (&mut was.thing, self.store()) {
            match store.shelf_picture(id) {
                Ok(found) => *bytes = found,
                // It could not be put back.
                Err(e) => return log::error!("reading the Shelf: {e}"),
            }
        }
        if let Some(Err(e)) = self.store().map(|s| s.unshelve(id)) {
            log::error!("taking off the Shelf: {e}");
        }
        self.shelf_changed(cx);
        self.show_toast_action(
            "Taken off the Shelf",
            "Undo",
            move |this, _, cx| {
                if let Some(Err(e)) = this.store().map(|s| s.shelve(&was)) {
                    log::error!("putting on the Shelf: {e}");
                }
                this.shelf_changed(cx);
            },
            cx,
        );
    }

    pub(crate) fn shelf_filter_menu(&self) -> Vec<MenuEntry<H>> {
        let pick = |label: &str, only: Option<What>| {
            MenuEntry::check(label, self.shelf.only == only, move |this, _, cx| {
                this.shelf.only = only;
                if let Some(library) = &mut this.library {
                    library.highlight = None;
                }
                cx.notify();
            })
        };
        std::iter::once(pick("Everything", None)).chain(WHATS.iter().map(|(what, label)| pick(label, Some(*what)))).collect()
    }

    pub(crate) fn shelf_item_menu(&self, id: i64) -> Vec<MenuEntry<H>> {
        let Some(item) = self.shelf.items.iter().find(|i| i.id == id) else { return Vec::new() };
        let kept = item.kept;
        let mut items = Vec::new();
        match &item.thing {
            Thing::Link(_) => {
                items.push(MenuEntry::item("Open", move |this, window, cx| this.open_shelf_item(id, false, window, cx)));
                items.push(MenuEntry::item("Open in Background", move |this, window, cx| this.open_shelf_item(id, true, window, cx)));
            }
            Thing::File(path) => {
                let (present, reveal) = (Path::new(path).exists(), path.clone());
                items.push(MenuEntry::item("Open", move |this, window, cx| this.open_shelf_item(id, false, window, cx)).enabled(present));
                items.push(
                    MenuEntry::item(per_os("Show in Finder", "Show in Explorer"), move |_, _, cx| cx.reveal_path(Path::new(&reveal))).enabled(present),
                );
            }
            Thing::Text(_) | Thing::Image(_) => {}
        }
        items.push(MenuEntry::item("Copy", move |this, _, cx| this.copy_shelf_item(id, cx)));
        items.push(MenuEntry::Separator);
        if baa_model::is_web(&item.page) {
            let page = item.page.clone();
            items.push(MenuEntry::item("Open the Page It Came From", move |this, window, cx| this.open_picked(&page, false, window, cx)));
        }
        if let Some((trail, visit)) = item.visit.and_then(|v| self.visit(v)).map(|(w, v)| (w.trail.id, v.id)) {
            items.push(MenuEntry::item("Show on Trail", move |this, window, cx| this.open_map(trail, Some(visit), window, cx)));
        }
        items.push(MenuEntry::check("Keep", kept, move |this, _, cx| this.keep_on_shelf(id, !kept, cx)));
        items.push(MenuEntry::Separator);
        items.push(MenuEntry::item("Take Off the Shelf", move |this, _, cx| this.take_off_shelf(id, cx)));
        items
    }
}

const WHATS: [(What, &str); 4] = [(What::Links, "Links"), (What::Text, "Text"), (What::Pictures, "Pictures"), (What::Files, "Files")];

fn is_tile(item: &ShelfItem) -> bool {
    matches!(what(item), What::Text | What::Pictures)
}

fn shelf_title(item: &ShelfItem) -> String {
    match &item.thing {
        Thing::Link(url) => page_title(&item.title, url),
        Thing::File(path) => file_name(path),
        Thing::Text(text) => crate::browser::plain_text(text.trim().lines().next().unwrap_or_default()),
        Thing::Image(_) => match item.title.is_empty() {
            true => "Picture".into(),
            false => crate::browser::plain_text(&item.title),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_pasted_is_told_apart() {
        assert_eq!(text_thing(" https://a.example/x \n"), Some(Thing::Link("https://a.example/x".into())));
        assert_eq!(text_thing("see https://a.example/x"), Some(Thing::Text("see https://a.example/x".into())));
        assert_eq!(text_thing("javascript:alert(1)"), Some(Thing::Text("javascript:alert(1)".into())));
        assert_eq!(text_thing(" \n"), None);
        assert!(picture_format(b"<svg xmlns='http://www.w3.org/2000/svg'/>").is_none(), "a picture is pixels");
        assert_eq!(picture_format(b"\x89PNG\r\n\x1a\n").map(|f| f.1), Some("png"));
    }

    #[test]
    fn the_days_left_count_down_to_one() {
        let day = 86_400;
        let mut item = ShelfItem { id: 1, thing: Thing::Text("x".into()), title: String::new(), page: String::new(), page_title: String::new(), visit: None, at: 0, kept: false };
        assert_eq!([0, day, 7 * day - 1].map(|now| left(&item, 7, now)), ["7d", "6d", "1d"]);
        assert_eq!(left(&item, 0, day), "", "they never leave");
        item.kept = true;
        assert_eq!(left(&item, 7, day), "Kept");
    }
}
