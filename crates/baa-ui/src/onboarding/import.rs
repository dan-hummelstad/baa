//! The import step: the browsers here, what to take from one, and putting it in place.

use std::sync::Arc;

use baa_model::{
    import::{self, Source},
    HistoryItem,
};
use baa_web::{Cookie, WebHost};
use gpui::{div, img, prelude::*, px, AnyElement, App, Context, FontWeight, Hsla, Image, PathPromptOptions, SharedString, Window};

use super::{button, card, line, Onboarding};
use crate::{
    browser::Browser,
    icons::icon,
    theme::{fade, r, surface, Theme},
};

pub(crate) struct Found {
    source: Source,
    pub(super) denied: bool,
    icon: Option<Arc<Image>>,
}

#[derive(Clone, Copy)]
pub(crate) struct Want {
    /// Its bookmarks; Arc's Spaces, pinned tabs and favourites.
    pub items: bool,
    pub history: bool,
    pub accounts: bool,
}

/// What came off the disk, for the main thread to put in place. `None`: not asked for.
#[derive(Default)]
pub(crate) struct Read {
    pub arc: Option<Result<import::ArcSidebar, String>>,
    pub bookmarks: Option<Result<import::Bookmarks, String>>,
    pub history: Option<Result<Vec<HistoryItem>, String>>,
    /// Per Space of `arc`, or one for the active Space.
    pub cookies: Option<Result<Vec<Vec<Cookie>>, String>>,
}

/// (Whether it worked, what to say) of one thing imported.
pub(crate) type Outcome = (bool, SharedString);

impl<H: WebHost> Browser<H> {
    /// Puts `read`, from the browser called `name`, in place. `done` gets the results' lines.
    fn import(&mut self, name: &str, read: Read, window: &mut Window, cx: &mut Context<Self>, done: impl FnOnce(Vec<Outcome>, &mut App) + 'static) {
        let mut lines: Vec<Outcome> = Vec::new();
        let mut line = |what: &str, result: Result<String, String>| {
            lines.push(match result {
                Ok(text) => (true, text.into()),
                Err(e) => {
                    log::error!("importing {what} from {name}: {e}");
                    (false, format!("{what} did not come over: {e}").into())
                }
            });
        };
        let mut spaces: Vec<_> = self.session.active_space().into_iter().collect();
        if let Some(arc) = read.arc {
            line("Spaces", arc.map(|arc| {
                let (added, tabs) = self.import_arc(&arc);
                let text = format!("{} and {}", count(added.len(), "Space"), count(tabs, "pinned tab"));
                if let Some(first) = added.first() {
                    self.session.set_active_space(*first);
                    spaces = added;
                }
                text
            }));
        }
        if let Some(bookmarks) = read.bookmarks {
            line("Bookmarks", bookmarks.map(|b| {
                if let Some(space) = spaces.first().filter(|_| b.kept > 0) {
                    self.session.import_bookmarks(*space, &format!("Imported from {name}"), &b.items);
                }
                match b.kept == b.total {
                    true => count(b.total, "bookmark"),
                    false => format!("The first {} of {}", b.kept, count(b.total, "bookmark")),
                }
            }));
        }
        if let Some(history) = read.history {
            let saved = history.and_then(|items| match self.store().map(|s| s.import_history(&items)) {
                Some(Err(e)) => Err(e.to_string()),
                _ => Ok(format!("{} of history", count(items.len(), "page"))),
            });
            line("History", saved);
        }
        self.sync(window, cx);

        let cookies = match read.cookies {
            Some(Ok(cookies)) => cookies,
            Some(Err(e)) => {
                line("Accounts", Err(e));
                return done(lines, cx);
            }
            None => return done(lines, cx),
        };
        let profiles = spaces.iter().filter_map(|id| self.session.space(*id)).map(|s| s.profile);
        let jobs: Vec<_> = profiles.zip(cookies).filter(|(_, c)| !c.is_empty()).collect();
        let total: usize = jobs.iter().map(|(_, c)| c.len()).sum();
        if total == 0 {
            line("Accounts", Ok(format!("{name} is signed in nowhere")));
            return done(lines, cx);
        }
        self.host.import_cookies(jobs, window, cx, Box::new(move |kept, cx| {
            lines.push(match kept {
                0 => (false, "Accounts did not come over: the engine took none of the cookies".into()),
                _ => (true, format!("Signed-in accounts ({kept} of {})", count(total, "cookie")).into()),
            });
            done(lines, cx);
        }));
    }
}

fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

fn read(source: &Source, want: Want) -> Read {
    let text = |e: import::Error| e.to_string();
    let sidebar = source.arc_sidebar();
    let arc = sidebar.as_ref().filter(|_| want.items).map(|path| import::read_arc_sidebar(path).map_err(text));
    // Each Arc Space has the cookies of the profile it browses with.
    let profiles = match &arc {
        Some(Ok(arc)) if !arc.spaces.is_empty() => {
            arc.spaces.iter().map(|s| Source { dir: source.root.join(&s.profile), ..source.clone() }).collect()
        }
        _ => vec![source.clone()],
    };
    Read {
        bookmarks: (want.items && sidebar.is_none()).then(|| import::read_bookmarks(source).map_err(text)),
        history: want.history.then(|| import::read_history(source).map_err(text)),
        cookies: want.accounts.then(|| import::read_cookies(&profiles).map_err(text)),
        arc,
    }
}

/// The browsers here; none under test, which must not read the developer's own.
fn sources() -> Vec<Source> {
    if cfg!(test) { Vec::new() } else { import::sources() }
}

fn app_icon(bundle: &str) -> Option<Arc<Image>> {
    #[cfg(target_os = "macos")]
    return baa_web::app_icon(bundle).map(|png| Arc::new(Image::from_bytes(gpui::ImageFormat::Png, png)));
    #[cfg(not(target_os = "macos"))]
    return { let _ = bundle; None };
}

impl<H: WebHost> Onboarding<H> {
    /// Looks for browsers, off the main thread: macOS may ask the user before it lets baa see one.
    pub(super) fn look(&self, cx: &mut Context<Self>) {
        let found = cx.background_spawn(async {
            sources().into_iter().map(|s| (s.denied(), s)).collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let found = found.await;
            this.update(cx, |this, cx| this.set_found(found, cx)).ok();
        })
        .detach();
    }

    pub(crate) fn set_found(&mut self, found: Vec<(bool, Source)>, cx: &mut Context<Self>) {
        self.found = Some(found.into_iter().map(|(denied, source)| Found { icon: app_icon(source.bundle), denied, source }).collect());
        self.picked = self.picked.min(self.found().len().saturating_sub(1));
        cx.notify();
    }

    pub(super) fn start_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(from) = self.found().get(self.picked).map(|f| f.source.clone()) else { return };
        let want = self.want;
        self.importing = true;
        cx.notify();
        let name = from.name;
        let read = cx.background_spawn(async move { read(&from, want) });
        cx.spawn_in(window, async move |this, cx| {
            let read = read.await;
            this.update_in(cx, |this, window, cx| this.apply(name, read, window, cx)).ok();
        })
        .detach();
    }

    pub(crate) fn apply(&mut self, name: &'static str, read: Read, window: &mut Window, cx: &mut Context<Self>) {
        let (this, browser) = (cx.weak_entity(), self.browser.clone());
        window.defer(cx, move |window, cx| {
            let done = move |lines, cx: &mut App| {
                this.update(cx, |this, cx| {
                    (this.importing, this.results) = (false, lines);
                    cx.notify();
                })
                .ok();
            };
            browser.update(cx, |b, cx| b.import(name, read, window, cx, done)).ok();
        });
    }

    /// macOS lets baa read a folder the user picks in an open panel.
    pub(super) fn allow(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Allow Access".into()) });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(_))) = picked.await {
                this.update(cx, |this, cx| this.look(cx)).ok();
            }
        })
        .detach();
    }

    pub(super) fn pick(&mut self, i: usize, cx: &mut Context<Self>) {
        if i < self.found().len() && !self.importing {
            self.picked = i;
            cx.notify();
        }
    }

    pub(super) fn import_step(&self, theme: &Theme, cx: &Context<Self>) -> AnyElement {
        if !self.results.is_empty() {
            let warn: Hsla = surface::warn().into();
            return card()
                .children(self.results.iter().enumerate().map(|(i, (ok, text))| {
                    line()
                        .debug_selector(move || format!("onboarding-result:{i}"))
                        .child(icon(if *ok { "check" } else { "triangle-alert" }, 16., if *ok { theme.accent } else { warn }))
                        .child(div().flex_1().min_w_0().text_size(px(13.5)).child(text.clone()))
                }))
                .child(
                    line().child(
                        button("onboarding-another", "Import from another browser", false, theme)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.results.clear();
                                cx.notify();
                            })),
                    ),
                )
                .into_any_element();
        }
        let Some(from) = self.found().get(self.picked) else {
            let text = if self.found.is_none() { "Looking for your browsers…" } else { "baa found no other browser to import from." };
            return card().child(line().text_color(surface::muted()).child(text)).into_any_element();
        };
        let rows = self.found().iter().enumerate().map(|(i, f)| {
            let on = i == self.picked;
            div()
                .id(("onboarding-from", i))
                .debug_selector(move || format!("onboarding-from:{i}"))
                .h(px(44.))
                .px(px(10.))
                .flex()
                .flex_none()
                .items_center()
                .gap(px(12.))
                .rounded(r(9.))
                .cursor_pointer()
                .bg(fade(surface::ink().into(), if on { 0.08 } else { 0. }))
                .when(!on, |d| d.hover(|d| d.bg(fade(surface::ink().into(), 0.04))))
                .on_click(cx.listener(move |this, _, _, cx| this.pick(i, cx)))
                .child(match &f.icon {
                    Some(image) => img(image.clone()).size(px(28.)).into_any_element(),
                    None => div().w(px(28.)).flex().justify_center().child(icon("globe", 22., surface::icon().into())).into_any_element(),
                })
                .child(div().text_size(px(14.)).font_weight(FontWeight::MEDIUM).child(f.source.name))
                .children(f.source.profile.clone().map(|p| div().flex_1().min_w_0().truncate().text_color(surface::muted()).child(p)))
                .when(on, |d| d.child(div().flex_1()).child(icon("check", 16., theme.accent)))
        });
        let list = div().id("onboarding-browsers")
            .p(px(8.))
            // Half of a fifth row shows, so the list reads as one that scrolls.
            .max_h(px(212.)).overflow_y_scroll().flex().flex_col().gap(px(2.)).children(rows);
        let card = card().child(list).child(div().h(px(1.)).bg(surface::line()));
        if from.denied {
            let text = format!(
                "macOS keeps {}'s files private until you allow baa to read them. Click Allow Access, press ⇧⌘G, and choose this folder:",
                from.source.name
            );
            return card
                .child(
                    div()
                        .debug_selector(|| "onboarding-denied".into())
                        .p(px(18.))
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .text_size(px(13.))
                        .child(text)
                        .child(div().text_color(surface::muted()).child(from.source.root.display().to_string())),
                )
                .into_any_element();
        }
        if self.importing {
            let text = "Importing… If your Mac asks for your password, it is for the key to your accounts.";
            return card.child(line().text_color(surface::muted()).child(text)).into_any_element();
        }
        let (items, detail) = match from.source.arc_sidebar() {
            Some(_) => ("Spaces and pinned tabs", "Favourites and folders too. Each Space comes in as a new one."),
            None => ("Bookmarks", "As a folder of pinned tabs in your sidebar."),
        };
        card.child(self.toggle("onboarding-items", (items, detail), self.want.items, theme.accent, |this, on, _| this.want.items = on, cx))
            .child(self.toggle("onboarding-history", ("History", "So the command bar knows where you go."), self.want.history, theme.accent, |this, on, _| this.want.history = on, cx))
            .child(self.toggle(
                "onboarding-accounts",
                ("Accounts", "Stay signed in to your sites. Your Mac may ask for your password. Saved passwords stay in your password manager."),
                self.want.accounts,
                theme.accent,
                |this, on, _| this.want.accounts = on,
                cx,
            ))
            .into_any_element()
    }
}
