//! Appearance › Sites without a dark theme (Dark Reader), and the browser's part in it: telling the engine whether it is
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
    icons::icon,
    theme::{fade, r, surface},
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
    // SAFETY: `time` takes a null pointer, and `localtime_r` (on Windows `localtime_s`) only
    // writes the `tm` it is given, which is zeroed and ours.
    let tm = unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        #[cfg(unix)]
        let ok = !libc::localtime_r(&now, &mut tm).is_null();
        #[cfg(windows)]
        let ok = libc::localtime_s(&mut tm, &now) == 0;
        if !ok {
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

    /// Steps `value` within `range` (min, max, step), under its name in small capitals.
    #[allow(clippy::too_many_arguments)]
    fn stepper(&self, id: &'static str, name: &'static str, value: u32, range: (u32, u32, u32), shown: String, set: fn(&mut DarkTheme, u32), cx: &mut Context<Self>) -> AnyElement {
        let (min, max, step) = range;
        let mut side = |i: usize, which: &'static str, glyph: &'static str, to: u32| {
            let key = (id, i as u64);
            let el = div()
                .id((id, i))
                .debug_selector(move || format!("{id}:{which}"))
                .size(px(24.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(r(6.))
                .text_color(surface::muted())
                .bg(fade(surface::raised().into(), self.motion.get(key, Feel::Hover)))
                .child(glyph);
            if to == value {
                return el.opacity(0.35);
            }
            let el = el.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| this.change_dark_theme(cx, |theme| set(theme, to))));
            self.feel(el, key, cx)
        };
        let less = side(0, "less", "\u{2212}", value.saturating_sub(step).max(min));
        let more = side(1, "more", "+", (value + step).min(max));
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(5.))
            .child(div().text_size(px(9.5)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(surface::muted()).child(name))
            .child(
                div()
                    .h(px(28.))
                    .px(px(2.))
                    .flex()
                    .items_center()
                    .rounded(r(8.))
                    .bg(surface::key())
                    .child(less)
                    .child(div().id(id).debug_selector(|| id.to_string()).w(px(44.)).flex().justify_center().text_size(px(12.5)).child(shown))
                    .child(more),
            )
            .into_any_element()
    }

    fn mode_segments(&self, s: &Settings, cx: &mut Context<Self>) -> AnyElement {
        let modes = [(DarkMode::Off, "Leave as-is"), (DarkMode::On, "Force dark"), (DarkMode::Auto, "Auto")];
        self.segments("pref-dark", labels(&modes), s.dark.mode, |v, s| s.dark.mode = v, cx)
    }

    fn mode_hint(s: &Settings) -> String {
        match (s.dark.mode, s.dark.auto) {
            (DarkMode::Off, _) => "Sites keep their own light colours.".into(),
            (DarkMode::On, _) => "Every site without a dark theme gets one.".into(),
            (DarkMode::Auto, DarkAuto::System) => "Auto forces dark only while baa's own theme is dark.".into(),
            (DarkMode::Auto, DarkAuto::Time) => format!("Auto forces dark from {} to {}.", clock(s.dark.from), clock(s.dark.to)),
        }
    }

    pub(super) fn dark_entry(&self, s: &Settings, cx: &mut Context<Self>) -> Item {
        let key = ("dark-open", 0);
        let open = div()
            .id("dark-open")
            .debug_selector(|| "dark-open".to_string())
            .size(px(28.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(r(7.))
            .bg(fade(surface::key().into(), self.motion.get(key, Feel::Hover)))
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| this.open_page(super::Page::Dark, cx)))
            .child(icon("chevron-right", 15., surface::icon().into()));
        let control = div().flex().items_center().gap(px(6.)).child(self.mode_segments(s, cx)).child(self.feel(open, key, cx));
        self.row("dark_reader", &Self::mode_hint(s), control.into_any_element())
    }

    pub(super) fn dark_page(&self, s: &Settings, cx: &mut Context<Self>) -> Vec<Item> {
        let dark = &s.dark;
        let mut out = vec![self.row("dark_apply", &Self::mode_hint(s), self.mode_segments(s, cx))];
        if dark.mode == DarkMode::Auto {
            out.push(self.row(
                "dark_auto",
                "",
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
                out.push(self.sub_row("dark-schedule".into(), div().text_color(surface::muted()).child("From").into_any_element(), times.into_any_element()));
            }
        }
        out.push(self.section("Rendering"));
        out.extend(self.dark_theme_picker(s, cx));
        out.extend(self.dark_theme_rows(s, cx));
        out.push(self.note("Dark rendering uses Dark Reader's engine and its per-site fixes."));
        out.push(self.section("Which sites"));
        out.push(self.row("dark_detect", "A page that looks dark already keeps its colours.", self.toggle("pref-dark-detect", dark.detect_dark, |s, v| s.dark.detect_dark = v, cx)));
        out.push(self.row(
            "dark_sites",
            "Only listed: only the sites set to Force dark below.",
            self.segments("pref-dark-listed", labels(&[(false, "All but Leave light"), (true, "Only listed")]), dark.listed_only, |v, s| s.dark.listed_only = v, cx),
        ));
        out.extend(self.dark_site_list(s, cx));
        out
    }

    fn dark_theme_picker(&self, s: &Settings, cx: &mut Context<Self>) -> Vec<Item> {
        let dark = &s.dark;
        let here = self.browser.read(cx).dark_site();
        // 0 is the theme for all sites, then each site's own.
        let editing = self.dark_site.as_ref().and_then(|site| dark.site_themes.iter().position(|(s, _)| s == site));
        let mut themes = vec![(0, SharedString::from("All sites"))];
        themes.extend(dark.site_themes.iter().enumerate().map(|(i, (site, _))| (i + 1, SharedString::from(site.clone()))));
        let sites: Vec<String> = dark.site_themes.iter().map(|(site, _)| site.clone()).collect();
        let pick = move |this: &mut Self, i: usize, cx: &mut Context<Self>| this.edit_dark_theme(i.checked_sub(1).and_then(|i| sites.get(i).cloned()), cx);
        let on = editing.map_or(0, |i| i + 1);
        let picker = if themes.len() < 5 { self.segments_with("pref-dark-theme", themes, on, pick, cx) } else { self.select("pref-dark-theme", themes, on, pick, cx) };
        let mut out = vec![self.row("dark_theme", "A site can have settings of its own.", picker)];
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
            out.push(self.sub_row("dark-theme-new".into(), div().text_color(surface::muted()).child("Settings for one site").into_any_element(), add.into_any_element()));
        }
        out
    }

    fn dark_theme_rows(&self, s: &Settings, cx: &mut Context<Self>) -> Vec<Item> {
        let theme = s.dark.theme(self.dark_site.as_deref());
        let engines = [(DarkEngine::Dynamic, "Dynamic"), (DarkEngine::Filter, "Filter"), (DarkEngine::FilterPlus, "Filter+"), (DarkEngine::Static, "Static")];
        let adjust = div()
            .flex()
            .gap(px(8.))
            .child(self.stepper("dark-brightness", "BRIGHTNESS", theme.brightness, (50, 150, 5), theme.brightness.to_string(), |t, v| t.brightness = v, cx))
            .child(self.stepper("dark-contrast", "CONTRAST", theme.contrast, (50, 150, 5), theme.contrast.to_string(), |t, v| t.contrast = v, cx))
            .child(self.stepper("dark-sepia", "SEPIA", theme.sepia, (0, 100, 5), theme.sepia.to_string(), |t, v| t.sepia = v, cx))
            .child(self.stepper("dark-grayscale", "GREYSCALE", theme.grayscale, (0, 100, 5), theme.grayscale.to_string(), |t, v| t.grayscale = v, cx));
        vec![
            self.row(
                "dark_engine",
                "Dynamic re-colours each element. Filter inverts the whole page. Filter+ keeps colours vivid. Static is one fixed stylesheet.",
                self.theme_segments("pref-dark-engine", &engines, theme.engine, |t, v| t.engine = v, cx),
            ),
            self.row(
                "dark_mode",
                "Light keeps a page's colours and applies the adjustments.",
                self.theme_segments("pref-dark-mode", &[(true, "Dark"), (false, "Light")], theme.dark, |t, v| t.dark = v, cx),
            ),
            self.row("dark_adjust", "Percent.", adjust.into_any_element()),
            self.row("dark_font", "Empty keeps each page's own fonts.", self.field(Field::DarkFont, "dark-font", "Helvetica Neue", 200., cx)),
            self.row(
                "dark_stroke",
                "Makes thin text bolder.",
                self.stepper("dark-stroke", "PX", theme.text_stroke, (0, 10, 1), format!("{}", theme.text_stroke as f32 / 10.), |t, v| t.text_stroke = v, cx),
            ),
        ]
    }

    fn dark_site_list(&self, s: &Settings, cx: &mut Context<Self>) -> Vec<Item> {
        let dark = &s.dark;
        let listed: Vec<(bool, &String)> = dark.always.iter().map(|s| (true, s)).chain(dark.never.iter().map(|s| (false, s))).collect();
        let add = div()
            .id("dark-site-focus")
            .debug_selector(|| "dark-site-focus".to_string())
            .text_size(px(12.))
            .text_color(surface::ink())
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| this.focus_field(Field::DarkSite, cx)))
            .child("Add site…");
        let mut out = vec![self.heading(format!("EXCEPTIONS · {}", listed.len()), Some(add.into_any_element()))];
        if let Some(site) = self.browser.read(cx).dark_site().filter(|site| dark.choice(site).is_none()) {
            let pick = {
                let site = site.clone();
                move |v: Option<bool>, s: &mut Settings| s.dark.choose(&site, v)
            };
            let choice = self.segments("pref-dark-here", labels(&[(None, "As other sites"), (Some(true), "Force dark"), (Some(false), "Leave light")]), None, pick, cx);
            let label = div().flex().items_center().gap(px(6.)).child(cut_left(div()).child(SharedString::from(site))).child(div().text_size(px(11.5)).text_color(surface::muted()).child("open now"));
            out.push(self.sub_row("dark-here".into(), label.into_any_element(), choice));
        }
        for (always, site) in listed {
            let (gone, chosen) = (site.clone(), site.clone());
            let choice = self.segments("dark-site-choice", labels(&[(true, "Force dark"), (false, "Leave light")]), always, move |v, s| s.dark.choose(&chosen, Some(v)), cx);
            let remove = remove_button(format!("dark-site-remove:{site}"), cx.listener(move |this, _, _, cx| this.change(cx, |s| s.dark.choose(&gone, None))));
            let right = div().flex().items_center().gap(px(8.)).child(choice).child(remove);
            out.push(self.sub_row(format!("dark-site:{site}"), cut_left(div()).child(SharedString::from(site.clone())).into_any_element(), right.into_any_element()));
        }
        let add = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(self.button("dark-site-always", "Force dark", false, cx).on_click(cx.listener(|this, _, _, cx| this.add_dark_site(true, cx))))
            .child(self.button("dark-site-never", "Leave light", false, cx).on_click(cx.listener(|this, _, _, cx| this.add_dark_site(false, cx))));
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
