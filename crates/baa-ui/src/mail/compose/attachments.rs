use std::path::{Path, PathBuf};

use baa_mail::DraftId;
use baa_web::WebHost;
use gpui::{div, prelude::*, px, Context, Hsla, PathPromptOptions};

use super::{file_name, file_size};
use crate::{
    browser::{drop_in, menus::MenuEntry, Browser, MenuKind},
    controls::Look,
    icons::icon,
    theme::{ascii, r, surface, Theme},
};

impl<H: WebHost> Browser<H> {
    pub(super) fn attach_files(&mut self, id: DraftId, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: true, prompt: Some("Attach".into()) });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picked.await {
                let _ = this.update(cx, |this, cx| this.add_attachments(id, paths, cx));
            }
        })
        .detach();
    }

    /// Pictures dropped on the body go into it; every other file is attached.
    pub(super) fn drop_files(&mut self, id: DraftId, paths: &[PathBuf], window: &mut gpui::Window, cx: &mut Context<Self>) {
        let at = window.mouse_position();
        let rest = match self.composer(id).map(|c| (c.editor.id, c.editor.page_bounds.get())) {
            Some((editor, body)) if body.contains(&at) => self.insert_pictures(editor, paths, Some(at), window, cx),
            _ => paths.to_vec(),
        };
        self.add_attachments(id, rest, cx);
    }

    pub(crate) fn add_attachments(&mut self, id: DraftId, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let Some(c) = self.composer_mut(id) else { return };
        let mut folders = false;
        for path in paths {
            match file_size(&path) {
                Some(size) if !c.attachments.iter().any(|(p, _)| *p == path) => c.attachments.push((path, Some(size))),
                Some(_) => {}
                None => folders |= path.is_dir(),
            }
        }
        c.drop_over = false;
        if folders {
            self.show_toast("A folder cannot be attached: compress it first.", cx);
        }
        self.mark_unsaved(id, cx);
    }

    pub(super) fn remove_attachment(&mut self, id: DraftId, i: usize, cx: &mut Context<Self>) {
        if let Some(c) = self.composer_mut(id).filter(|c| i < c.attachments.len()) {
            c.attachments.remove(i);
            self.mark_unsaved(id, cx);
        }
    }

    /// An attached file's right-click. Show in Finder only reveals it: nothing here opens a file.
    pub(crate) fn mail_attachment_menu(&self, id: DraftId, i: usize) -> Vec<MenuEntry<H>> {
        let Some((path, size)) = self.composer(id).and_then(|c| c.attachments.get(i).cloned()) else { return Vec::new() };
        vec![
            MenuEntry::item("Show in Finder", move |_, _, cx| cx.reveal_path(&path)).enabled(size.is_some()),
            MenuEntry::Separator,
            MenuEntry::item("Remove", move |this, _, cx| this.remove_attachment(id, i, cx)),
        ]
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn attachment_chip(&self, id: DraftId, i: usize, path: &Path, size: Option<u64>, dim: Hsla, paper: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let key = ("mail-file", i as u64);
        let name = file_name(path);
        let (stem, ext) = crate::mail::reader::attachments::shown_name(&name);
        let glyph = if size.is_none() { "triangle-alert" } else { crate::library::file_kind(&path.to_string_lossy()).2 };
        let warn: Hsla = surface::warn().into();
        let el = self
            .pressable(key, Look::Tag, true, paper, cx)
            .h(px(24.))
            .pl(px(7.))
            .pr(px(4.))
            .max_w(px(300.))
            .when(ascii() && size.is_none(), |d| d.border_color(warn))
            .when(!ascii(), |d| d.rounded(r(7.)))
            .child(icon(glyph, 13., if size.is_none() { warn } else { surface::icon().into() }))
            .child(
                div()
                    .flex()
                    .min_w_0()
                    .child(div().min_w_0().truncate().debug_selector(move || format!("mail-file-stem-{i}")).child(stem))
                    .child(div().flex_none().debug_selector(move || format!("mail-file-ext-{i}")).child(ext)),
            )
            .child(div().flex_none().debug_selector(move || format!("mail-file-size-{i}")).text_color(if size.is_none() { warn } else { dim }).child(match size {
                Some(size) => crate::prompts::bytes(size as i64),
                None => "can't be read".into(),
            }))
            .child(self.chip_x(("mail-file-x", i as u64), paper, move |this, cx| this.remove_attachment(id, i, cx), cx));
        let el = self.with_menu(el, key, MenuKind::MailAttachment(id, i), cx);
        let tip = match size {
            Some(_) => name,
            None => format!("“{name}” can no longer be read. Remove it to send."),
        };
        drop_in(self.tip(el, tip, None), ("mail-file-in", i as u64))
    }
}
