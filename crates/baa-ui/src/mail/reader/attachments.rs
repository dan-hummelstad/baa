//! Saving a message's attachments, and drawing them: a dangerous one saves only on a second press.

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use baa_mail::{Attachment, BodyState, MessageId};
use baa_model::{now, DownloadRecord};
use baa_web::WebHost;
use gpui::{div, prelude::*, px, Context, Div, Hsla, Window};

use super::{Reader, ReaderMenu};
use crate::{
    browser::{feel, plain_text, Browser, MenuKind},
    controls::Look,
    icons::icon,
    prompts::ACTIVATION_DELAY,
    theme::{ascii, fade, r, surface, Theme},
};

/// How long a dangerous attachment's "Save anyway" waits for its second press.
pub(crate) const ARMED_FOR: Duration = Duration::from_secs(6);

/// A file name made safe to show, split so the extension is never what gets cut:
/// "a-very-long-na… .exe".
pub(crate) fn shown_name(name: &str) -> (String, String) {
    let name = plain_text(name);
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.is_empty() && ext.len() <= 10 => (stem.to_owned(), format!(".{ext}")),
        _ => (name, String::new()),
    }
}

fn attachment_icon(a: &Attachment) -> &'static str {
    let ext = a.name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    let (kind, sub) = a.mime.split_once('/').unwrap_or((&a.mime, ""));
    let by_name = crate::library::file_kind(&a.name).2;
    match (kind, sub, ext.as_str()) {
        _ if a.dangerous => "triangle-alert",
        ("image", ..) => "file-image",
        ("audio", ..) => "file-music",
        ("video", ..) => "file-video-camera",
        (_, "calendar", _) => "calendar",
        (_, "vcard", _) | (.., "vcf") => "user",
        ("message", ..) | (.., "eml") => "mail",
        (_, "zip" | "gzip" | "x-tar" | "x-7z-compressed", _) => "file-archive",
        (_, "csv", _) => "file-spreadsheet",
        _ if by_name != "file" => by_name,
        (_, "pdf", _) | ("text", ..) => "file-text",
        _ => "file",
    }
}

impl<H: WebHost> Browser<H> {
    pub(super) fn download_dir(&self) -> Option<PathBuf> {
        self.settings.web.download_dir.clone().or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Downloads")))
    }

    /// The attachment goes to the download folder and into the Library as a download does. A
    /// dangerous one takes a second press, as the download tray asks.
    pub(crate) fn save_attachment(&mut self, part: usize, window: &mut Window, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let Some(reader) = self.reader_mut() else { return };
        let Some(att) = reader.attachment(part).cloned() else { return };
        if att.dangerous {
            match reader.save_anyway {
                Some((armed, at)) if armed == part && now.duration_since(at) >= ACTIVATION_DELAY => {}
                Some((armed, _)) if armed == part => return,
                _ => {
                    reader.save_anyway = Some((part, now));
                    self.disarm_later(part, now, cx);
                    return cx.notify();
                }
            }
        }
        reader.save_anyway = None;
        let of = reader.shown;
        let (Some(dir), Some(mail)) = (self.download_dir(), self.mail.as_ref().map(|m| m.mail.clone())) else { return };
        let saved = mail.save_attachment(of, part, &dir);
        if let Some(path) = self.saved_attachment(of, part, att.size, saved, Some(window), cx) {
            self.toast_saved(format!("Saved {}", path.file_name().unwrap_or_default().to_string_lossy()), path, cx);
        }
    }

    pub(super) fn disarm_later(&self, part: usize, at: Instant, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(ARMED_FOR).await;
            let _ = this.update(cx, |b, cx| {
                if let Some(reader) = b.reader_mut().filter(|r| r.save_anyway == Some((part, at))) {
                    reader.save_anyway = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Every attachment of the message not saved yet, except the dangerous ones: each of
    /// those takes its own two presses.
    pub(crate) fn save_all_attachments(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(reader) = self.mail.as_ref().and_then(|m| m.reader.as_ref()) else { return };
        let BodyState::Here(body) = &reader.body else { return };
        let of = reader.shown;
        let todo: Vec<(usize, u64)> = body.attachments.iter().filter(|a| !a.dangerous && reader.saved_at(a.part).is_none()).map(|a| (a.part, a.size)).collect();
        let risky = body.attachments.iter().filter(|a| a.dangerous && reader.saved_at(a.part).is_none()).count();
        let (Some(dir), Some(mail)) = (self.download_dir(), self.mail.as_ref().map(|m| m.mail.clone())) else { return };
        let mut first = None;
        let mut n = 0;
        for (part, size) in todo {
            let saved = mail.save_attachment(of, part, &dir);
            if let Some(path) = self.saved_attachment(of, part, size, saved, None, cx) {
                first.get_or_insert(path);
                n += 1;
            }
        }
        let Some(first) = first else { return };
        self.toss_download(window, cx);
        let mut text = format!("Saved {n} attachment{}", if n == 1 { "" } else { "s" });
        if risky > 0 {
            text.push_str(if risky == 1 { ". The one that may harm your computer was not saved" } else { ". The ones that may harm your computer were not saved" });
        }
        self.toast_saved(text, first, cx);
    }

    /// Save As…: a save panel opening on the download folder, with the sender's name made safe.
    /// Not offered for a dangerous attachment, which saves only through its two presses.
    pub(crate) fn save_attachment_as(&mut self, part: usize, cx: &mut Context<Self>) {
        let Some(reader) = self.mail.as_ref().and_then(|m| m.reader.as_ref()) else { return };
        let Some(att) = reader.attachment(part).filter(|a| !a.dangerous).cloned() else { return };
        let (of, Some(dir)) = (reader.shown, self.download_dir()) else { return };
        let picked = cx.prompt_for_new_path(&dir, Some(&baa_mail::file_name(&att.name)));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = picked.await else { return };
            let _ = this.update(cx, |b, cx| {
                let Some(mail) = b.mail.as_ref().map(|m| m.mail.clone()) else { return };
                let saved = mail.save_attachment_as(of, part, &path);
                if let Some(path) = b.saved_attachment(of, part, att.size, saved, None, cx) {
                    b.toast_saved(format!("Saved {}", path.file_name().unwrap_or_default().to_string_lossy()), path, cx);
                }
            });
        })
        .detach();
    }

    /// Records a save as a download (the Library lists it) and on the attachment's card;
    /// `window` throws it to the Library as a download is.
    pub(super) fn saved_attachment(&mut self, of: MessageId, part: usize, size: u64, saved: baa_mail::Result<PathBuf>, window: Option<&mut Window>, cx: &mut Context<Self>) -> Option<PathBuf> {
        let path = match saved {
            Ok(path) => path,
            Err(e) => {
                self.show_toast(e.to_string(), cx);
                return None;
            }
        };
        let record = DownloadRecord { path: path.display().to_string(), url: String::new(), bytes: size as i64, finished_at: now() as i64 };
        if let Some(Err(e)) = self.store().map(|s| s.record_download(&record)) {
            log::error!("saving download: {e}");
        }
        self.saved_downloads.retain(|s| s.path != record.path);
        self.saved_downloads.insert(0, record);
        if let Some(reader) = self.reader_mut() {
            reader.saved.retain(|(m, p, _)| !(*m == of && *p == part));
            reader.saved.push((of, part, path.clone()));
        }
        if let Some(window) = window {
            self.toss_download(window, cx);
        }
        cx.notify();
        Some(path)
    }

    pub(super) fn toast_saved(&mut self, text: String, path: PathBuf, cx: &mut Context<Self>) {
        self.show_toast_action(text, "Show in Finder", move |_, _, cx| cx.reveal_path(&path), cx);
    }

    pub(super) fn render_attachments(&self, reader: &Reader<H>, attachments: &[Attachment], paper: &Theme, cx: &mut Context<Self>) -> Div {
        let unsaved = attachments.iter().any(|a| !a.dangerous && reader.saved_at(a.part).is_none());
        let head = (attachments.len() > 1).then(|| {
            let total: u64 = attachments.iter().map(|a| a.size).sum();
            let save_all = self
                .pressable(("mail-save-all", 0), Look::Text, unsaved, paper, cx)
                .child("Save all")
                .on_click(cx.listener(|this, _, window, cx| this.save_all_attachments(window, cx)));
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .text_size(px(11.5))
                .text_color(surface::muted())
                .child(format!("{} attachments, {}", attachments.len(), crate::prompts::bytes(total as i64)))
                .child(save_all)
        });
        div()
            .px(px(20.))
            .pt(px(10.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .children(head)
            .child(div().flex().flex_wrap().gap(px(8.)).children(attachments.iter().map(|a| {
                let armed = reader.save_anyway.is_some_and(|(p, _)| p == a.part);
                self.render_attachment(a, armed, reader.saved_at(a.part), paper, cx)
            })))
    }

    pub(super) fn render_attachment(&self, a: &Attachment, armed: bool, saved: Option<&PathBuf>, paper: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let part = a.part;
        let key = ("mail-attachment", part as u64);
        let warn = Hsla::from(surface::warn());
        let muted = Hsla::from(surface::muted());
        let (stem, ext) = shown_name(&a.name);
        let detail = match saved {
            Some(_) => div().flex().items_center().gap(px(3.)).child(icon("check", 10., muted)).child("Saved"),
            None if armed => div().text_color(warn).child("Press again to save it anyway"),
            None if a.dangerous => div().text_color(warn).child("This file may harm your computer"),
            None => div().child(crate::prompts::bytes(a.size as i64)),
        };
        let button = match saved {
            Some(path) => {
                let path = path.clone();
                self.mail_button("mail-attachment-reveal", part as u64, false, paper, cx).child("Show in Finder").on_click(move |_, _, cx| cx.reveal_path(Path::new(&path)))
            }
            None => self
                .mail_button("mail-attachment-save", part as u64, false, paper, cx)
                .when(armed, |d| d.text_color(warn))
                .child(if armed { "Save anyway" } else { "Save" })
                .on_click(cx.listener(move |this, _, window, cx| this.save_attachment(part, window, cx))),
        };
        let card = div()
            .id(key)
            .debug_selector(move || format!("mail-attachment-{part}"))
            .px(px(10.))
            .py(px(6.))
            .flex()
            .items_center()
            .gap(px(8.))
            .border_1()
            .border_color(if a.dangerous { warn } else { surface::border().into() })
            .when(!ascii(), |d| d.rounded(r(8.)))
            .bg(fade(paper.hover, self.lit(key)))
            .child(icon(attachment_icon(a), 16., if a.dangerous { warn } else { surface::icon().into() }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(div().flex().max_w(px(220.)).child(div().min_w_0().truncate().child(stem)).child(div().flex_none().child(ext)))
                    .child(detail.text_size(px(10.5)).text_color(if a.dangerous && saved.is_none() { warn } else { muted })),
            )
            .child(button);
        let card = self.tip(feel(card, key, cx), plain_text(&a.name), None);
        self.with_menu(card, key, MenuKind::MailReader(ReaderMenu::Attachment(part)), cx)
    }
}
