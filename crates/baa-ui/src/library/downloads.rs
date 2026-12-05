//! Downloads: running and finished, remembered across launches, filtered by kind.

use super::*;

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

/// A finished download's identity in the list and in its springs: its path, which the store
/// keys it by. An index would hand a removed row's hover and highlight to the next.
pub(crate) fn saved_key(path: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    path.hash(&mut h);
    h.finish()
}

/// A finished download dragged out of the Fold: to Finder, the Desktop or another app.
#[derive(Clone)]
pub(super) struct DraggedFile {
    pub(super) path: PathBuf,
    pub(super) theme: Theme,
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
pub(super) fn detail(path: &str, url: &str) -> String {
    let (_, kind, _) = file_kind(path);
    let host = host_of(url);
    if url.starts_with("http") && !host.is_empty() {
        format!("{kind} from {host}")
    } else {
        kind.to_string()
    }
}

pub(super) fn file_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string())
}

/// The group running downloads are under.
pub(super) const DOWNLOADING: &str = "Downloading";

/// A download the filter's kind and every word of the search keep.
pub(super) fn keeps(filter: Kind, query: &str, path: &str, url: &str) -> bool {
    (filter == Kind::All || file_kind(path).0 == filter) && matches(query, &[&file_name(path), url])
}

impl<H: WebHost> Browser<H> {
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
    pub(super) fn put_back_downloads(&mut self, records: Vec<DownloadRecord>, cx: &mut Context<Self>) {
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

    /// A finished download, opened by the user's click or ↩ as the Finder would; one moved
    /// or deleted since says so instead.
    pub(super) fn open_download(&mut self, path: &str, cx: &mut Context<Self>) {
        let file = Path::new(path);
        if file.exists() {
            cx.open_with_system(file);
        } else {
            self.show_toast(format!("“{}” was moved or deleted", file_name(path)), cx);
        }
    }

    /// The running downloads the search and the filter keep.
    pub(super) fn running_shown(&self, cx: &App) -> Vec<baa_web::Download> {
        let Some(library) = &self.library else { return Vec::new() };
        let query = library.search.text.trim();
        let list = self.host.downloads().read(cx);
        list.items.iter().filter(|d| d.state == DownloadState::InProgress && keeps(library.filter, query, &d.path, &d.url)).cloned().collect()
    }

    /// The finished downloads the search and the filter keep.
    pub(super) fn saved_shown(&self) -> Vec<&DownloadRecord> {
        let Some(library) = &self.library else { return Vec::new() };
        let query = library.search.text.trim();
        self.saved_downloads.iter().filter(|d| keeps(library.filter, query, &d.path, &d.url)).collect()
    }

    pub(super) fn saved_path(&self, key: u64) -> Option<String> {
        self.saved_downloads.iter().find(|d| saved_key(&d.path) == key).map(|d| d.path.clone())
    }

    /// A download Chrome holds for Keep or Discard: the header's downloads popover has both.
    pub(super) fn review_download(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let waiting = self.host.downloads().read(cx).items.iter().any(|d| d.id == id && d.danger.is_some());
        if waiting && self.popover != Some(crate::prompts::Popover::Downloads) {
            self.toggle_popover(crate::prompts::Popover::Downloads, window, cx);
        }
    }

    /// `running` and `saved` as the rows of [`Browser::fold_items`], in its order.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn download_rows(&self, library: &Library, running: &[baa_web::Download], saved: &[&DownloadRecord], focused: bool, theme: &Theme, cx: &mut Context<Self>) -> Vec<Row> {
        let hl = |n: usize| focused && library.highlight == Some(n);
        let mut rows = Vec::new();
        for (n, d) in running.iter().enumerate() {
            rows.push(Row { group: DOWNLOADING.into(), el: self.running_row(d, hl(n), theme, cx), counted: true, hl: hl(n) });
        }
        let now = now() as i64;
        let mut done: Vec<(i64, Row)> = Vec::new();
        for (n, d) in saved.iter().enumerate() {
            let hl = hl(running.len() + n);
            let el = self.saved_row(d, library.opened, hl, theme, cx);
            done.push((d.finished_at, Row { group: ago(now, d.finished_at), el, counted: true, hl }));
        }
        done.extend(self.leaving_rows(library, now, theme));
        done.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
        rows.extend(done.into_iter().map(|(_, r)| r));
        rows
    }

    /// A running download: its bar slides to each new value; with no size known, a stripe
    /// runs across it (and holds still under reduce motion). One Chrome holds for Keep or
    /// Discard says so, and a click opens the downloads popover where both are.
    pub(super) fn running_row(&self, d: &baa_web::Download, hl: bool, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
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
    pub(super) fn saved_row(&self, d: &DownloadRecord, opened: i64, hl: bool, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let id = saved_key(&d.path);
        let item = Item::Saved(id);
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
        let key = ("library-download", id);
        let sel = self.follow(("library-hl-download", id), hl, cx);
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
            let finder = self.pressable(("library-reveal", id), Look::Icon("folder-open"), true, theme, cx).opacity(shown).on_click(cx.listener(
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
        let row = row.child(self.more_button(("library-more", id), key, kind_menu.clone(), theme, cx).opacity(shown));
        let row = self.with_menu(row, key, kind_menu, cx).when(!present, |d| d.opacity(0.55));
        if d.finished_at >= opened {
            crate::browser::drop_in(row, ElementId::Name(format!("library-new-{}", d.path).into())).into_any_element()
        } else {
            row.into_any_element()
        }
    }

    /// A finished download's menu. A file moved or deleted since can only be forgotten.
    pub(crate) fn download_menu(&self, path: &str, url: &str) -> Vec<MenuEntry<H>> {
        let present = Path::new(path).exists();
        let (open, reveal, forget) = (path.to_string(), path.to_string(), path.to_string());
        vec![
            MenuEntry::item("Open", move |_, _, cx| cx.open_with_system(Path::new(&open))).enabled(present),
            MenuEntry::item("Show in Finder", move |_, _, cx| cx.reveal_path(Path::new(&reveal))).enabled(present),
            MenuEntry::Separator,
            MenuEntry::copy("Copy Download Link", url.to_string()),
            MenuEntry::Separator,
            MenuEntry::item("Remove from List", move |this, _, cx| this.remove_downloads(std::slice::from_ref(&forget), cx)),
        ]
    }

    pub(crate) fn running_download_menu(&self, id: u64, url: &str, waiting: bool) -> Vec<MenuEntry<H>> {
        let mut items = Vec::new();
        if waiting {
            items.push(MenuEntry::item("Keep or Discard…", move |this, window, cx| this.review_download(id, window, cx)));
        }
        items.push(MenuEntry::item("Cancel Download", move |this: &mut Browser<H>, _, _| this.host.cancel_download(id)));
        items.push(MenuEntry::Separator);
        items.push(MenuEntry::copy("Copy Download Link", url.to_string()));
        items
    }

    /// A group header's menu: the group's rows the search and the filter show, off the list.
    pub(crate) fn download_group_menu(&self, group: &str) -> Vec<MenuEntry<H>> {
        let now = now() as i64;
        let paths: Vec<String> = self
            .saved_shown()
            .into_iter()
            .filter(|d| ago(now, d.finished_at) == group)
            .map(|d| d.path.clone())
            .collect();
        if paths.is_empty() {
            return Vec::new();
        }
        let label = format!("Remove {} from List", plural(paths.len(), "Download"));
        vec![MenuEntry::item(label, move |this, _, cx| this.remove_downloads(&paths, cx))]
    }

    pub(crate) fn library_filter_menu(&self) -> Vec<MenuEntry<H>> {
        let current = self.library.as_ref().map_or(Kind::All, |l| l.filter);
        KINDS
            .iter()
            .map(|&(kind, label)| {
                MenuEntry::check(label, kind == current, move |this, _, cx| {
                    if let Some(library) = &mut this.library {
                        library.filter = kind;
                        library.highlight = None;
                    }
                    cx.notify();
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downloads_say_what_and_where_from() {
        assert_eq!(detail("/d/hachiman.zip", "https://release-assets.github.com/x"), "Zip Archive from release-assets.github.com");
        assert_eq!(detail("/d/r.ics", "blob:https://a.example/1"), "Calendar Event");
        assert_eq!(file_kind("/d/A.JPEG").0, Kind::Images);
        assert!(matches("hach zip", &["hachiman-macos.zip", "https://x"]));
    }
}
