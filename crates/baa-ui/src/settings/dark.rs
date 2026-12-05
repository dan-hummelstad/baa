//! Appearance › Dark Reader, and the browser's part in it: telling the engine whether it is
//! on now. What a page gets is `baa-web`'s (`core_host/dark.rs`).

use baa_model::{
    dark::{site_pattern, Page},
    DarkAuto, DarkEngine, DarkMode, DarkTheme, Settings,
};
use baa_web::WebHost;
use gpui::{div, prelude::*, px, AnyElement, Context, SharedString};

use super::{privacy::remove_button, tabs::labels, Field, Item, SettingsView};
use crate::{
    browser::{cut_left, host_of, Browser},
    input::TextField,
    motion::Feel,
    theme::{mix, r, surface},
};

impl<H: WebHost> Browser<H> {
    /// Dark Reader is on or off by the setting, baa's look and the hour: the engine gets
    /// which. Cheap to repeat: the host sends pages nothing while nothing changed.
    pub(crate) fn sync_dark_reader(&self) {
        let dark = &self.settings.dark;
        self.host.set_dark_reader(dark.on(self.dark, local_minute()).then_some(dark));
    }

    /// Syncs now, and from then on by the clock: a schedule has no event to wait for.
    pub(crate) fn start_dark_reader(&self, cx: &mut Context<Self>) {
        self.sync_dark_reader();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_secs(30)).await;
                if this.update(cx, |this, _| this.sync_dark_reader()).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// The site of the tab in front, to offer a choice for. None in a private window or an
    /// incognito Space: a site visited there is never written to the settings.
    pub(crate) fn dark_site(&self) -> Option<String> {
        let space = self.active_space().filter(|s| !self.private && !s.ephemeral)?;
        let url = &self.session.tab(space.active_tab?)?.url;
        Page::parse(url).map(|_| host_of(url))
    }
}

fn local_minute() -> u32 {
    // SAFETY: `time` takes a null pointer, and `localtime_r` only writes the `tm` it is
    // given, which is zeroed and ours.
    let tm = unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&now, &mut tm).is_null() {
            return 0;
        }
        tm
    };
    (tm.tm_hour * 60 + tm.tm_min) as u32
}

fn clock(minute: u32) -> String {
    format!("{}:{:02}", minute / 60, minute % 60)
}

/// "18:30", "18.30" or "18" as a minute of the day.
fn minute_of(text: &str) -> Option<u32> {
    let (hour, minute) = text.trim().split_once([':', '.']).unwrap_or((text.trim(), "0"));
    let (hour, minute) = (hour.parse::<u32>().ok()?, minute.parse::<u32>().ok()?);
    (hour < 24 && minute < 60).then_some(hour * 60 + minute)
}

impl<H: WebHost> SettingsView<H> {
    pub(super) fn seed_dark_fields(&mut self, cx: &mut Context<Self>) {
        let dark = self.browser.read(cx).settings.dark.clone();
        self.dark_site = self.dark_site.take().filter(|site| dark.site_themes.iter().any(|(s, _)| s == site));
        let font = dark.theme(self.dark_site.as_deref()).font.clone();
        for (field, text) in [(Field::DarkFrom, clock(dark.from)), (Field::DarkTo, clock(dark.to)), (Field::DarkFont, font)] {
            *self.field_mut(field) = TextField { text, ..Default::default() };
        }
    }

    fn change_dark_theme(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut DarkTheme)) {
        let site = self.dark_site.clone();
        self.change(cx, |s| f(s.dark.theme_mut(site.as_deref())));
    }

    fn edit_dark_theme(&mut self, site: Option<String>, cx: &mut Context<Self>) {
        self.dark_site = site;
        self.seed_dark_fields(cx);
        cx.notify();
    }

    pub(super) fn commit_dark(&mut self, field: Field, cx: &mut Context<Self>) {
        let text = self.text(field).trim().to_string();
        // It goes into a stylesheet as typed: nothing that ends the declaration.
        let font = text.replace(['{', '}', ';'], "").trim().to_string();
        let dark = &self.browser.read(cx).settings.dark;
        let (from, to, same_font) = (dark.from, dark.to, dark.theme(self.dark_site.as_deref()).font == font);
        match (field, minute_of(&text)) {
            (Field::DarkFrom, Some(minute)) if minute != from => self.change(cx, |s| s.dark.from = minute),
            (Field::DarkTo, Some(minute)) if minute != to => self.change(cx, |s| s.dark.to = minute),
            (Field::DarkFont, _) if !same_font => self.change_dark_theme(cx, |theme| theme.font = font),
            _ => {}
        }
        // What was kept, in place of what was typed.
        self.seed_dark_fields(cx);
    }

    /// A theme of its own for the site typed, or for `site`; it starts as the one for all sites.
    fn add_dark_theme_for(&mut self, site: String, cx: &mut Context<Self>) {
        self.change(cx, |s| {
            if !s.dark.site_themes.iter().any(|(listed, _)| *listed == site) {
                s.dark.site_themes.push((site.clone(), s.dark.theme.clone()));
            }
        });
        self.edit_dark_theme(Some(site), cx);
    }

    pub(super) fn add_dark_theme(&mut self, cx: &mut Context<Self>) {
        let Some(site) = site_pattern(self.text(Field::DarkThemeSite)) else { return };
        *self.field_mut(Field::DarkThemeSite) = Default::default();
        self.add_dark_theme_for(site, cx);
    }

    pub(super) fn add_dark_site(&mut self, always: bool, cx: &mut Context<Self>) {
        let Some(site) = site_pattern(self.text(Field::DarkSite)) else { return };
        *self.field_mut(Field::DarkSite) = Default::default();
        self.change(cx, |s| s.dark.choose(&site, Some(always)));
        cx.notify();
    }

    fn theme_segments<T: Copy + PartialEq + 'static>(&self, id: &'static str, options: &[(T, &str)], on: T, set: fn(&mut DarkTheme, T), cx: &mut Context<Self>) -> AnyElement {
        self.segments_with(id, labels(options), on, move |this, v, cx| this.change_dark_theme(cx, |theme| set(theme, v)), cx)
    }

    fn stepper(&self, id: &'static str, value: u32, range: (u32, u32, u32), shown: String, set: fn(&mut DarkTheme, u32), cx: &mut Context<Self>) -> AnyElement {
        let (min, max, step) = range;
        let mut side = |i: usize, name: &'static str, glyph: &'static str, to: u32| {
            let key = (id, i as u64);
            let el = div()
                .id((id, i))
                .debug_selector(move || format!("{id}:{name}"))
                .size(px(24.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(r(6.))
                .bg(mix(surface::key().into(), surface::line().into(), self.motion.get(key, Feel::Hover)))
                .child(glyph);
            if to == value {
                return el.opacity(0.45);
            }
            let el = el.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| this.change_dark_theme(cx, |theme| set(theme, to))));
            self.feel(el, key, cx)
        };
        let less = side(0, "less", "\u{2212}", value.saturating_sub(step).max(min));
        let more = side(1, "more", "+", (value + step).min(max));
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(less)
            .child(div().id(id).debug_selector(|| id.to_string()).w(px(56.)).flex().justify_center().text_size(px(12.5)).child(shown))
            .child(more)
            .into_any_element()
    }

    pub(super) fn dark_reader(&self, s: &Settings, cx: &mut Context<Self>) -> Vec<Item> {
        let dark = &s.dark;
        let here = self.browser.read(cx).dark_site();
        let muted = |text: &'static str| div().text_color(surface::muted()).child(text).into_any_element();
        let mut out = vec![
            self.section("Dark Reader"),
            self.row(
                "dark_reader",
                "Gives sites that have no dark theme one, with Dark Reader's own engine and site fixes.",
                self.segments("pref-dark", labels(&[(DarkMode::Off, "Off"), (DarkMode::On, "On"), (DarkMode::Auto, "Auto")]), dark.mode, |v, s| s.dark.mode = v, cx),
            ),
        ];
        if dark.mode == DarkMode::Auto {
            out.push(self.sub_row(
                "dark-auto".into(),
                muted("On"),
                self.segments("pref-dark-auto", labels(&[(DarkAuto::System, "While baa is dark"), (DarkAuto::Time, "On a schedule")]), dark.auto, |v, s| s.dark.auto = v, cx),
            ));
            if dark.auto == DarkAuto::Time {
                let times = div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(self.field(Field::DarkFrom, "dark-from", "18:00", 64., cx))
                    .child(div().text_color(surface::muted()).child("to"))
                    .child(self.field(Field::DarkTo, "dark-to", "9:00", 64., cx));
                out.push(self.sub_row("dark-schedule".into(), muted("From"), times.into_any_element()));
            }
        }
        if let Some(site) = &here {
            let pick = {
                let site = site.clone();
                move |v: Option<bool>, s: &mut Settings| s.dark.choose(&site, v)
            };
            let choice = self.segments("pref-dark-here", labels(&[(None, "As other sites"), (Some(true), "Always"), (Some(false), "Never")]), dark.choice(site), pick, cx);
            out.push(self.sub_row("dark-here".into(), cut_left(div()).child(SharedString::from(site.clone())).into_any_element(), choice));
        }
        out.extend(self.dark_theme_picker(s, here, cx));
        out.extend(self.dark_theme_rows(s, cx));
        out.extend(self.dark_site_list(s, cx));
        out
    }

    fn dark_theme_picker(&self, s: &Settings, here: Option<String>, cx: &mut Context<Self>) -> Vec<Item> {
        let dark = &s.dark;
        let muted = |text: &'static str| div().text_color(surface::muted()).child(text).into_any_element();
        // 0 is the theme for all sites, then each site's own.
        let editing = self.dark_site.as_ref().and_then(|site| dark.site_themes.iter().position(|(s, _)| s == site));
        let mut themes = vec![(0, SharedString::from("All sites"))];
        themes.extend(dark.site_themes.iter().enumerate().map(|(i, (site, _))| (i + 1, SharedString::from(site.clone()))));
        let sites: Vec<String> = dark.site_themes.iter().map(|(site, _)| site.clone()).collect();
        let mut out = vec![self.row(
            "dark_theme",
            "A site can have settings of its own.",
            self.segments_with("pref-dark-theme", themes, editing.map_or(0, |i| i + 1), move |this, i: usize, cx| this.edit_dark_theme(i.checked_sub(1).and_then(|i| sites.get(i).cloned()), cx), cx),
        )];
        if let Some(site) = self.dark_site.clone().filter(|_| editing.is_some()) {
            let gone = site.clone();
            let remove = self.button("dark-theme-remove", "Use the settings for all sites", false, cx).on_click(cx.listener(move |this, _, _, cx| {
                let gone = gone.clone();
                this.change(cx, |s| s.dark.site_themes.retain(|(site, _)| *site != gone));
                this.edit_dark_theme(None, cx);
            }));
            out.push(self.sub_row("dark-theme-own".into(), cut_left(div()).child(SharedString::from(site)).into_any_element(), remove.into_any_element()));
        } else {
            let only_here = here.filter(|site| !dark.site_themes.iter().any(|(s, _)| s == site)).map(|site| {
                self.button("dark-theme-here", format!("Only for {site}"), false, cx)
                    .max_w(px(220.))
                    .on_click(cx.listener(move |this, _, _, cx| this.add_dark_theme_for(site.clone(), cx)))
            });
            let add = div()
                .flex()
                .items_center()
                .gap(px(8.))
                .children(only_here)
                .child(self.field(Field::DarkThemeSite, "dark-theme-site", "example.com", 160., cx))
                .child(self.button("dark-theme-add", "Add site", false, cx).on_click(cx.listener(|this, _, _, cx| this.add_dark_theme(cx))));
            out.push(self.sub_row("dark-theme-new".into(), muted("Settings for one site"), add.into_any_element()));
        }
        out
    }

    fn dark_theme_rows(&self, s: &Settings, cx: &mut Context<Self>) -> Vec<Item> {
        let theme = s.dark.theme(self.dark_site.as_deref());
        let percent = |v: u32| format!("{v}%");
        let engines = [(DarkEngine::Dynamic, "Dynamic"), (DarkEngine::Filter, "Filter"), (DarkEngine::FilterPlus, "Filter+"), (DarkEngine::Static, "Static")];
        vec![
            self.row(
                "dark_mode",
                "Light keeps a page's colours and applies the rest.",
                self.theme_segments("pref-dark-mode", &[(true, "Dark"), (false, "Light")], theme.dark, |t, v| t.dark = v, cx),
            ),
            self.row("dark_brightness", "", self.stepper("dark-brightness", theme.brightness, (50, 150, 5), percent(theme.brightness), |t, v| t.brightness = v, cx)),
            self.row("dark_contrast", "", self.stepper("dark-contrast", theme.contrast, (50, 150, 5), percent(theme.contrast), |t, v| t.contrast = v, cx)),
            self.row("dark_sepia", "", self.stepper("dark-sepia", theme.sepia, (0, 100, 5), percent(theme.sepia), |t, v| t.sepia = v, cx)),
            self.row("dark_grayscale", "", self.stepper("dark-grayscale", theme.grayscale, (0, 100, 5), percent(theme.grayscale), |t, v| t.grayscale = v, cx)),
            self.row(
                "dark_engine",
                "Dynamic rewrites each colour. Filter inverts the page and is fastest. Filter+ keeps colours vivid. Static is one fixed stylesheet.",
                self.theme_segments("pref-dark-engine", &engines, theme.engine, |t, v| t.engine = v, cx),
            ),
            self.row("dark_font", "Empty keeps each page's own fonts.", self.field(Field::DarkFont, "dark-font", "Helvetica Neue", 200., cx)),
            self.row(
                "dark_stroke",
                "",
                self.stepper("dark-stroke", theme.text_stroke, (0, 10, 1), format!("{} px", theme.text_stroke as f32 / 10.), |t, v| t.text_stroke = v, cx),
            ),
        ]
    }

    fn dark_site_list(&self, s: &Settings, cx: &mut Context<Self>) -> Vec<Item> {
        let dark = &s.dark;
        let muted = |text: &'static str| div().text_color(surface::muted()).child(text).into_any_element();
        let mut out = vec![
            self.row("dark_detect", "A page that looks dark already keeps its colours.", self.toggle("pref-dark-detect", dark.detect_dark, |s, v| s.dark.detect_dark = v, cx)),
            self.row(
                "dark_sites",
                "Always also recolours a site that is dark already.",
                self.segments("pref-dark-listed", labels(&[(false, "All but Never"), (true, "Only Always")]), dark.listed_only, |v, s| s.dark.listed_only = v, cx),
            ),
        ];
        for (always, site) in dark.always.iter().map(|s| (true, s)).chain(dark.never.iter().map(|s| (false, s))) {
            let gone = site.clone();
            let remove = remove_button(format!("dark-site-remove:{site}"), cx.listener(move |this, _, _, cx| this.change(cx, |s| s.dark.choose(&gone, None))));
            let right = div().flex().items_center().gap(px(8.)).child(muted(if always { "Always" } else { "Never" })).child(remove);
            out.push(self.sub_row(format!("dark-site:{site}"), cut_left(div()).child(SharedString::from(site.clone())).into_any_element(), right.into_any_element()));
        }
        let add = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(self.button("dark-site-always", "Always", false, cx).on_click(cx.listener(|this, _, _, cx| this.add_dark_site(true, cx))))
            .child(self.button("dark-site-never", "Never", false, cx).on_click(cx.listener(|this, _, _, cx| this.add_dark_site(false, cx))));
        out.push(self.sub_row("dark-site-add".into(), self.field(Field::DarkSite, "dark-site", "example.com", 220., cx), add.into_any_element()));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schedule_times_are_read_as_typed() {
        assert_eq!(minute_of("18:30"), Some(18 * 60 + 30));
        assert_eq!(minute_of(" 9 "), Some(9 * 60));
        assert_eq!(minute_of("0.05"), Some(5));
        for bad in ["", "24:00", "9:60", "nine", "9:", "-1", "9:30:10"] {
            assert_eq!(minute_of(bad), None, "{bad:?}");
        }
        assert_eq!((clock(0), clock(9 * 60 + 5), clock(23 * 60 + 59)), ("0:00".into(), "9:05".into(), "23:59".into()));
    }
}
