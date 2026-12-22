//! Page tools and one-off jobs run from the command bar or settings: view
//! source, reader mode, Picture in Picture, translate, history import and
//! clearing, Arc import, password manager setup. Results show as a toast.

use crate::theme::r;
use baa_model::import;
use baa_web::{PageHandle, WebHost};
use gpui::{div, prelude::*, px, Context, SharedString, Window};

use crate::{
    browser::{shadow, Browser, PALETTE},
    motion::Feel,
};

/// How long a toast stays before it fades.
const TOAST_FOR: std::time::Duration = std::time::Duration::from_millis(2600);
/// A toast with Undo stays longer, so there is time to reach it.
pub(crate) const UNDO_FOR: std::time::Duration = std::time::Duration::from_secs(6);
pub(crate) const IMPORT_PRIVATE: &str = "Import from a normal window";

/// The page's main text in a clean column; run again (or reload) to go back.
// ponytail: a "most paragraph text wins" heuristic, not Readability.js. Pages
// that build their article from divs without <p> fall back to <main>/<article>.
pub(crate) const READER_SCRIPT: &str = r#"(() => {
  const root = document.documentElement;
  if (root.dataset.baaReader) { location.reload(); return; }
  const score = el => [...el.querySelectorAll('p')].reduce((n, p) => n + p.innerText.length, 0);
  const candidates = [...document.querySelectorAll('article, main, [role=main], section, div')];
  let best = document.querySelector('article') || document.body, top = 0;
  for (const el of candidates) {
    const s = score(el) - el.querySelectorAll('a').length * 20;
    if (s > top * 1.25 || (s > top && el.contains(best))) { top = s; best = el; }
  }
  const article = best.cloneNode(true);
  article.querySelectorAll('script, style, nav, aside, footer, form, iframe, button, svg, [aria-hidden=true]').forEach(e => e.remove());
  const title = (document.querySelector('h1') || {}).innerText || document.title;
  const style = document.createElement('style');
  style.textContent = ':root{color-scheme:light dark}body{margin:0;background:#FBFAF7;color:#1d1b20;font:20px/1.65 ui-serif,Georgia,serif}' +
    '@media (prefers-color-scheme:dark){body{background:#1c1b20;color:#e7e4ec}a{color:#b8a8ff}}' +
    'main{max-width:680px;margin:0 auto;padding:64px 24px 120px}h1{font:700 2em/1.2 ui-sans-serif,system-ui;margin:0 0 .8em}' +
    'img,video,figure{max-width:100%;height:auto}pre{overflow:auto;font-size:.8em}a{color:#5b45d6}table{display:none}';
  const main = document.createElement('main');
  const h1 = document.createElement('h1');
  h1.textContent = title;
  main.append(h1, ...article.childNodes);
  // The page's own styles and scripts' markup go; what is left is the text.
  document.head.replaceChildren(style);
  document.body.replaceChildren(main);
  for (const el of [root, document.body]) for (const a of [...el.attributes]) el.removeAttribute(a.name);
  document.title = title;
  root.dataset.baaReader = '1';
  scrollTo(0, 0);
})()"#;

/// The page's largest video goes into (or comes back from) Picture in Picture.
pub(crate) const PIP_SCRIPT: &str = r#"(() => {
  if (document.pictureInPictureElement) return document.exitPictureInPicture();
  const videos = [...document.querySelectorAll('video')].filter(v => v.readyState > 0);
  videos.sort((a, b) => b.clientWidth * b.clientHeight - a.clientWidth * a.clientHeight);
  if (videos[0]) videos[0].requestPictureInPicture();
})()"#;

/// Percent-encodes everything but RFC 3986's unreserved characters.
fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => (b as char).to_string(),
            b => format!("%{b:02X}"),
        })
        .collect()
}

/// The user's language for translation, e.g. "en" from `LANG=en_GB.UTF-8`.
// ponytail: LANG only; a GUI app launched from Finder often has none, so
// English. Ceiling: read the system's preferred languages.
fn language() -> String {
    std::env::var("LANG")
        .ok()
        .and_then(|l| l.split(['_', '.']).next().map(str::to_string))
        .filter(|l| l.len() == 2)
        .unwrap_or_else(|| "en".into())
}

const CHROMIUM_VERSION: &str = include_str!("../../../chromium/helium/chromium_version.txt");

const OS: &str = if cfg!(target_os = "macos") { "macOS" } else { "Windows" };
const LOG: &str = if cfg!(target_os = "macos") { "~/Library/Logs/baa/baa.log" } else { r"%LOCALAPPDATA%\baa\baa.log" };

/// Help → Report a Problem's issue text: versions and where the log is, nothing from the
/// user's browsing; they read and send it themselves.
pub(crate) fn problem_body(os_version: &str) -> String {
    format!(
        "Describe what happened and what you expected:\n\n\n---\nbaa {}\nChromium {}\n{OS} {}\n\nbaa's log is at {LOG}. Read it before attaching it: it can name sites you visited.\n",
        env!("CARGO_PKG_VERSION"),
        CHROMIUM_VERSION.trim(),
        os_version.trim(),
    )
}

pub(crate) fn problem_url(os_version: &str) -> String {
    format!("https://github.com/dan-hummelstad/baa/issues/new?title=&body={}", encode(&problem_body(os_version)))
}

fn os_version() -> String {
    let mut command = if cfg!(target_os = "macos") {
        let mut sw_vers = std::process::Command::new("/usr/bin/sw_vers");
        sw_vers.arg("-productVersion");
        sw_vers
    } else {
        // `ver` is built into cmd and prints "Microsoft Windows [Version 10.0.26100.1]".
        let mut ver = baa_model::hidden("cmd");
        ver.args(["/c", "ver"]);
        ver
    };
    command
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "unknown".into())
}

impl<H: WebHost> Browser<H> {
    /// Opens the prefilled issue in a tab of the front normal window, where the user is signed
    /// in to GitHub; baa wrote the URL, so it is the user's own load.
    pub(crate) fn report_problem(&mut self, cx: &mut Context<Self>) {
        let url = problem_url(&os_version());
        cx.defer(move |cx| {
            let Some(w) = crate::front_window::<H>(cx).or_else(|| crate::open_window::<H>(false, cx)) else { return };
            w.update(cx, |b, window, cx| {
                b.close_overlays(window, cx);
                b.open_url(&url, window, cx);
                window.activate_window();
            })
            .ok();
        });
    }

    pub(crate) fn show_toast(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.toast_for(text, TOAST_FOR, cx);
    }

    /// A toast with a button, e.g. Undo after a destructive action. It stays longer, so there is
    /// time to reach it; once it fades, or another toast takes its place, `run` is dropped unrun.
    pub(crate) fn show_toast_action(
        &mut self,
        text: impl Into<SharedString>,
        label: impl Into<SharedString>,
        run: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.toast_for(text, UNDO_FOR, cx);
        self.toast_action = Some((label.into(), Box::new(run)));
    }

    pub(crate) fn run_toast_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, run)) = self.toast_action.take() else { return };
        self.motion.to(("toast", 0), Feel::Glide, 0.0);
        run(self, window, cx);
        cx.notify();
    }

    fn toast_for(&mut self, text: impl Into<SharedString>, shown: std::time::Duration, cx: &mut Context<Self>) {
        self.toast = Some(text.into());
        self.toast_action = None;
        self.toasts += 1;
        let n = self.toasts;
        self.motion.from(("toast", 0), Feel::Glide, 0.0, 1.0);
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(shown).await;
            let _ = this.update(cx, |this, cx| {
                if this.toasts == n {
                    this.toast_action = None;
                    this.motion.to(("toast", 0), Feel::Glide, 0.0);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// ⇧⌘K: archives the active Space's Today tabs; the toast offers Undo for a few seconds.
    pub(crate) fn clear_today(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(space) = self.session.active_space() else { return };
        let shown = self.active_tab();
        // Tabs Claude is driving stay. Split panes (PLAN-m4 A) go in `keep` once they exist.
        let driven = &self.agent.driven;
        let ids = self.session.clear_today(space, baa_model::now(), |id| driven.contains(&id));
        if ids.is_empty() {
            return;
        }
        self.sync(window, cx);
        let text = match ids.len() {
            1 => "1 tab archived".to_string(),
            n => format!("{n} tabs archived"),
        };
        self.show_toast_action(text, "Undo", move |this, window, cx| this.undo_clear_today(ids, shown, window, cx), cx);
    }

    fn undo_clear_today(&mut self, ids: Vec<baa_model::TabId>, shown: Option<baa_model::TabId>, window: &mut Window, cx: &mut Context<Self>) {
        let now = baa_model::now();
        // Each goes back on top of Today, so the last first keeps their order.
        for id in ids.iter().rev() {
            self.session.restore_archived(*id, now);
        }
        if let Some(id) = shown.filter(|id| self.session.tab(*id).is_some()) {
            self.session.activate_tab(id, now);
        }
        self.sync(window, cx);
    }

    pub(crate) fn render_toast(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let t = self.motion.get(("toast", 0), Feel::Glide);
        let text = self.toast.clone().filter(|_| t > 0.01)?;
        let button = self.toast_action.as_ref().map(|(label, _)| {
            let key = ("toast-action", 0);
            let (h, p) = self.touch(key, true);
            let el = div()
                .id(key)
                .debug_selector(|| "toast-action".into())
                .ml(px(6.))
                .mr(px(-6.))
                .my(px(-3.))
                .px(px(6.))
                .py(px(3.))
                .rounded(r(6.))
                .bg(gpui::Hsla { a: 0.14 * h + 0.1 * p, ..gpui::white() })
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .on_click(cx.listener(|this, _, window, cx| this.run_toast_action(window, cx)))
                .child(label.clone());
            self.wire(el, key, true, cx)
        });
        Some(
            div()
                .absolute()
                .bottom(px(28.))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(
                    div()
                        .occlude()
                        .mb(px(-16. * (1. - t)))
                        .opacity(t.clamp(0., 1.))
                        .px(px(14.))
                        .py(px(9.))
                        .rounded(r(10.))
                        .bg(gpui::rgba(0x1E1B26F0))
                        .shadow(vec![shadow(gpui::rgba(0x0A08143D).into(), 8., 24.)])
                        .text_size(px(13.))
                        .text_color(gpui::white())
                        .flex()
                        .items_center()
                        .child(text)
                        .children(button),
                ),
        )
    }

    pub(crate) fn view_source(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(url) = self.active_page().map(|p| p.read(cx).url()) else { return };
        if !url.starts_with("view-source:") {
            self.open_url(&format!("view-source:{url}"), window, cx);
        }
    }

    /// ⌥⌘E and `env <label>`: the page's path and query on the next env of its project, or the
    /// one labelled `label`. The origin is one the user typed in Settings, so this is a load.
    pub(crate) fn switch_env(&mut self, label: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(url) = self.active_tab().and_then(|id| self.session.tab(id)).map(|t| t.url.clone()) else { return };
        match self.settings.env_url(&url, label) {
            Some(next) => self.navigate(&next, true, window, cx),
            None if self.settings.env_of(&url).is_none() => self.show_toast("This site is not in an environment (Settings → Developer)", cx),
            None => self.show_toast("No such environment", cx),
        }
    }

    // ponytail: Google Translate's page proxy, opened on the user's request;
    // Chromium's built-in translate talks to Google in the background and is off.
    pub(crate) fn translate_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(url) = self.active_page().map(|p| p.read(cx).url()) else { return };
        if !url.starts_with("http") {
            return;
        }
        let target = format!(
            "https://translate.google.com/translate?sl=auto&tl={}&u={}",
            language(),
            encode(&url)
        );
        self.navigate(&target, true, window, cx);
    }

    /// Arc's Spaces, pinned tabs, folders and favourites, as new Spaces.
    pub(crate) fn import_arc(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.import_arc_from(import::arc_sidebar_path(), window, cx);
    }

    pub(crate) fn import_arc_from(&mut self, path: Option<std::path::PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        // An incognito session numbers profiles on its own and deletes them when it closes: an
        // imported Space's profile there could be a regular Space's.
        if self.private {
            return self.show_toast(IMPORT_PRIVATE, cx);
        }
        let arc = path.ok_or_else(|| "Arc's data was not found".into()).and_then(|p| import::read_arc_sidebar(&p));
        let arc = match arc {
            Ok(arc) => arc,
            Err(e) => {
                log::error!("importing from Arc: {e}");
                return self.show_toast(format!("Couldn't import from Arc: {e}"), cx);
            }
        };
        let before: Vec<_> = self.session.spaces().iter().map(|s| s.id).collect();
        let tabs = self.session.import_arc(&arc);
        let added: Vec<_> = self.session.spaces().iter().map(|s| s.id).filter(|id| !before.contains(id)).collect();
        for (i, id) in added.iter().enumerate() {
            if let Some(space) = self.session.space_mut(*id) {
                let (top, bottom) = PALETTE[(before.len() + i) % PALETTE.len()];
                (space.accent, space.accent_to) = (top, Some(bottom));
            }
        }
        self.sync(window, cx);
        let spaces = added.len();
        self.show_toast(
            format!(
                "Imported {spaces} Space{} and {tabs} tab{} from Arc",
                if spaces == 1 { "" } else { "s" },
                if tabs == 1 { "" } else { "s" }
            ),
            cx,
        );
    }

    /// Another browser's history, read off the main thread.
    pub(crate) fn import_history(&mut self, source: import::Source, cx: &mut Context<Self>) {
        // An incognito window keeps nothing to import into.
        if self.private {
            return self.show_toast(IMPORT_PRIVATE, cx);
        }
        let name = source.name;
        let read = cx.background_spawn(async move { import::read_history(&source).map_err(|e| e.to_string()) });
        cx.spawn(async move |this, cx| {
            let result = read.await;
            let _ = this.update(cx, |this, cx| {
                let saved = result.and_then(|items| {
                    let n = items.len();
                    this.store()
                        .map(|s| s.import_history(&items))
                        .transpose()
                        .map(|_| n)
                        .map_err(|e| e.to_string())
                });
                let message = match saved {
                    Ok(n) => format!("Imported {n} pages of history from {name}"),
                    Err(e) => {
                        log::error!("importing history from {name}: {e}");
                        format!("Couldn't import history from {name}")
                    }
                };
                this.show_toast(message, cx);
            });
        })
        .detach();
    }

    /// Password manager extensions; baa-web connects them to their Mac apps.
    pub(crate) fn set_up_passwords(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_overlays(window, cx);
        self.open_url("https://chromewebstore.google.com/search/password%20manager", window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_are_encoded_for_a_query() {
        assert_eq!(encode("https://a.example/?q=1 2"), "https%3A%2F%2Fa.example%2F%3Fq%3D1%202");
    }

    #[test]
    fn a_problem_report_names_versions_and_the_log() {
        let body = problem_body("15.1\n");
        assert!(body.contains(&format!("baa {}\n", env!("CARGO_PKG_VERSION"))));
        assert!(body.contains(&format!("Chromium {}\n", CHROMIUM_VERSION.trim())));
        assert!(!CHROMIUM_VERSION.trim().is_empty());
        assert!(body.contains(&format!("{OS} 15.1\n")) && body.contains(LOG) && body.contains("Read it before attaching"));
        let url = problem_url("15.1");
        let (base, body) = url.split_once("&body=").unwrap();
        assert_eq!(base, "https://github.com/dan-hummelstad/baa/issues/new?title=");
        assert!(body.bytes().all(|b| b.is_ascii_alphanumeric() || b"%-._~".contains(&b)), "{body}");
        assert!(body.contains("%0A") && !body.contains('&'));
    }

}
