//! Pictures enter the content only from a file the user picked or dropped (or pasted, in the
//! page), read here and embedded as a `data:` URL: nothing is fetched.

use std::path::{Path, PathBuf};

use base64::Engine;
use baa_web::WebHost;
use gpui::{Context, PathPromptOptions, Pixels, Point, Window};
use serde_json::json;

use super::EditorId;
use crate::browser::Browser;

pub(crate) const MAX_PICTURE: u64 = 10 * 1024 * 1024;

/// The types every mail client shows, from the file's first bytes.
pub(crate) fn picture_type(bytes: &[u8]) -> Option<&'static str> {
    match bytes {
        [0x89, b'P', b'N', b'G', ..] => Some("image/png"),
        [0xFF, 0xD8, 0xFF, ..] => Some("image/jpeg"),
        [b'G', b'I', b'F', b'8', ..] => Some("image/gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("image/webp"),
        _ => None,
    }
}

/// Whether a dropped file is meant as a picture (by its name; its bytes decide later).
pub(crate) fn looks_like_picture(path: &Path) -> bool {
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp" | "heic" | "heif")
}

/// The picture as a `data:` URL and its alt text (the file's name), or why it cannot go in.
pub(crate) fn picture_source(path: &Path) -> Result<(String, String), String> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let alt = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let size = std::fs::metadata(path).ok().filter(|m| m.is_file()).map(|m| m.len()).ok_or_else(|| format!("“{name}” could not be read."))?;
    if size > MAX_PICTURE {
        return Err(format!("“{name}” is larger than 10 MB: attach it instead."));
    }
    let bytes = std::fs::read(path).map_err(|_| format!("“{name}” could not be read."))?;
    let heic = matches!(path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).as_deref(), Some("heic" | "heif"));
    match picture_type(&bytes) {
        Some(mime) => Ok((format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(&bytes)), alt)),
        // ponytail: HEIC is refused, not converted; the ceiling is ImageIO turning it into JPEG.
        None if heic => Err(format!("“{name}” is HEIC, which most mail apps cannot show: export it as JPEG first.")),
        None => Err(format!("“{name}” is not a PNG, JPEG, GIF or WebP picture.")),
    }
}

impl<H: WebHost> Browser<H> {
    pub(crate) fn pick_pictures(&mut self, id: EditorId, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: true, prompt: Some("Insert".into()) });
        let window = self.window_handle();
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picked.await {
                let _ = window.update(cx, |_, window, cx| this.update(cx, |b, cx| b.insert_pictures(id, &paths, None, window, cx)));
            }
        })
        .detach();
    }

    /// Puts each picture file of `paths` in, at the caret or at `at` (a drop, in window
    /// coordinates), and returns the files that are not pictures for the owner to attach.
    pub(crate) fn insert_pictures(&mut self, id: EditorId, paths: &[PathBuf], at: Option<Point<Pixels>>, window: &mut Window, cx: &mut Context<Self>) -> Vec<PathBuf> {
        let Some(origin) = self.editor(id).map(|e| e.page_bounds.get().origin) else { return paths.to_vec() };
        let dropped = at.is_some();
        let mut at = at.map_or(json!(null), |p| json!([f32::from(p.x - origin.x), f32::from(p.y - origin.y)]));
        let (pictures, others): (Vec<&PathBuf>, Vec<&PathBuf>) = paths.iter().partition(|p| !dropped || looks_like_picture(p));
        for path in pictures {
            match picture_source(path) {
                Ok((src, alt)) => self.editor_call(id, "insertImage", &[json!(src), json!(alt), at.take()], window, cx),
                Err(why) => self.show_toast(why, cx),
            }
        }
        others.into_iter().cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_known_by_its_bytes() {
        assert_eq!(picture_type(b"\x89PNG\r\n"), Some("image/png"));
        assert_eq!(picture_type(b"RIFF\0\0\0\0WEBPVP8"), Some("image/webp"));
        assert_eq!(picture_type(b"<svg onload=x>"), None);
        assert_eq!(picture_type(b"\0\0\0\x18ftypheic"), None);
    }
}
