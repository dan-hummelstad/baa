//! The settings window (⌘,): its own gpui window, like Safari's, with a
//! toolbar of tabs and a search button that opens a Search page. One per app. Every change is written
//! to baa-model's `Settings` at once and pushed to the engine through
//! `WebHost::apply_settings`; there is no Apply.
//!
//! The view holds no settings itself: it reads and writes the `Browser`
//! entity, so the browser window and this one cannot disagree.

mod claude;
mod controls;
mod dark;
mod developer;
mod extensions;
pub(crate) mod mail;
mod privacy;
pub(crate) mod rows;
pub(crate) mod tabs;

use std::{collections::HashMap, time::Instant};

use baa_model::{Permission, PermissionState, Settings, SpaceId};
use baa_web::WebHost;
use gpui::{
    div, prelude::*, px, size, AnyElement, App, Bounds, Context, Entity, FocusHandle, Hsla,
    KeyDownEvent, ScrollHandle, SharedString, Subscription, TitlebarOptions, Window, WindowBounds,
    WindowOptions,
};

pub(crate) use extensions::ExtensionsPage;
pub use tabs::KeymapPath;
#[cfg(test)]
pub(crate) use tabs::ensure_keymap;
pub(crate) use tabs::shortcut_label;
pub(crate) use rows::{Row, Tab};

use crate::{
    browser::{shadow, Browser},
    icons::icon,
    input::{self, Key, TextField},
    motion::{Feel, Motion},
    theme::{ascii, fade, mix, r, surface, Theme},
};

/// A row of a tab's body, with its id when the index has it (for jumping to it).
type Item = (Option<&'static str>, AnyElement);

const TAB_W: f32 = 62.;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Field {
    Search,
    Languages,
    EngineName,
    EngineUrl,
    DnsTemplate,
    SitePattern,
    SpaceName(SpaceId),
    EnvProject,
    EnvLabel,
    EnvOrigin,
    ClaudePath,
    WebKitSite,
    DarkFrom,
    DarkTo,
    DarkFont,
    DarkThemeSite,
    DarkSite,
    Mail(crate::mail::setup::MailField),
}

pub(crate) struct SettingsView<H: WebHost> {
    pub(crate) browser: Entity<Browser<H>>,
    _sub: Subscription,
    pub(crate) tab: Tab,
    /// The Space the per-Space tabs (sites, extensions) are about.
    pub(crate) space: SpaceId,
    pub(crate) fields: HashMap<Field, TextField>,
    active: Field,
    /// The Search page is showing, opened from the toolbar button or by typing.
    search_open: bool,
    /// Highlighted search result.
    pub(crate) selected: usize,
    pub(crate) motion: Motion,
    last_frame: Instant,
    focus: FocusHandle,
    /// A Space's colour or icon picker, from the Spaces tab.
    pub(crate) picker: Option<crate::space_picker::Shown>,
    scroll: ScrollHandle,
    /// A row to scroll to and flash at the next frame, and the one flashing.
    jump: Option<&'static str>,
    flash: Option<&'static str>,
    theme: Theme,
    pub(crate) clear: Option<privacy::ClearSheet>,
    /// The origin whose own permissions the Sites tab shows instead of the list.
    site: Option<String>,
    /// The kind whose "add exception" form is open.
    adding: Option<Permission>,
    /// Chrome's rules per kind for `space`, read when needed rather than per frame.
    rules: HashMap<Permission, Vec<(String, PermissionState)>>,
    /// Reset asked once: whether site exceptions go too.
    reset: Option<bool>,
    confirm_delete: Option<SpaceId>,
    renaming: bool,
    /// `is_default_browser`, read when the window opens or regains focus.
    pub(crate) default_browser: bool,
    /// Custom DNS chosen, its address not valid yet: the engine keeps the old mode meanwhile.
    dns_pending: bool,
    /// Why the exception form could not add its rule.
    add_error: Option<String>,
    pub(crate) mail_setup: crate::mail::setup::Setup,
    /// The site whose own Dark Reader theme the Appearance tab edits; `None`: the one for all sites.
    pub(crate) dark_site: Option<String>,
    _activation: Subscription,
}

pub(crate) fn window_options(cx: &App) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(920.), px(640.)), cx))),
        titlebar: Some(TitlebarOptions { title: Some("Settings".into()), appears_transparent: false, traffic_light_position: None }),
        is_resizable: false,
        is_minimizable: true,
        ..Default::default()
    }
}

impl<H: WebHost> Browser<H> {
    /// The one entry point: opens the settings window at `tab` and `row`, or
    /// brings the open one there. `None` keeps the tab it shows.
    /// Deleting a Space goes through the Spaces tab, where the confirmation says what goes with it.
    pub(crate) fn ask_delete_space(&mut self, id: SpaceId, cx: &mut Context<Self>) {
        self.open_settings_at(Some(Tab::Spaces), Some("spaces"), cx);
        let browser = cx.entity();
        // After open_settings_at's own deferred step, so the window exists.
        cx.defer(move |cx| {
            if let Some(handle) = browser.read(cx).settings_window {
                handle
                    .update(cx, |view, _, cx| {
                        view.confirm_delete = Some(id);
                        cx.notify();
                    })
                    .ok();
            }
        });
    }

    pub(crate) fn open_settings_at(&mut self, tab: Option<Tab>, row: Option<&'static str>, cx: &mut Context<Self>) {
        // An incognito window keeps nothing, settings included: a regular window opens them.
        if self.private {
            if let Some(w) = crate::browser::windows::front_window::<H>(cx) {
                cx.defer(move |cx| {
                    w.update(cx, |b, window, cx| {
                        window.activate_window();
                        b.open_settings_at(tab, row, cx)
                    })
                    .ok();
                });
                return;
            }
        }
        let browser = cx.entity();
        // Later, outside this update: a new window draws once before it returns,
        // and that draw reads this entity.
        cx.defer(move |cx| {
            if let Some(handle) = browser.read(cx).settings_window {
                let went = handle.update(cx, |view, window, cx| {
                    view.go_to(tab, row, cx);
                    window.activate_window();
                });
                if went.is_ok() {
                    return;
                }
            }
            let this = browser.clone();
            let opened = cx.open_window(window_options(cx), |window, cx| {
                cx.new(|cx| SettingsView::new(this, tab.unwrap_or(Tab::General), row, window, cx))
            });
            match opened {
                Ok(handle) => browser.update(cx, |b, _| b.settings_window = Some(handle)),
                Err(e) => log::error!("opening settings: {e}"),
            }
        });
    }
}

impl<H: WebHost> Browser<H> {
    /// Opens settings on the Sites tab, showing only `site`'s permissions.
    pub(crate) fn open_site_settings(&mut self, site: String, cx: &mut Context<Self>) {
        self.open_settings_at(Some(Tab::Sites), None, cx);
        // After open_settings_at's own deferred open, so the window exists by now.
        let browser = cx.entity();
        cx.defer(move |cx| {
            let Some(handle) = browser.read(cx).settings_window else { return };
            // The site popover's Space, not whichever one settings last showed.
            let b = browser.read(cx);
            let space = b.session.active_space().filter(|id| b.session.space(*id).is_some_and(|s| !s.ephemeral));
            let _ = handle.update(cx, |view, _, cx| {
                view.site = Some(site);
                match space {
                    Some(id) => view.pick_space(id, cx),
                    None => cx.notify(),
                }
            });
        });
    }
}

impl<H: WebHost> SettingsView<H> {
    fn new(browser: Entity<Browser<H>>, tab: Tab, row: Option<&'static str>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let default_browser = browser.read(cx).host.is_default_browser();
        let (space, theme) = {
            let b = browser.read(cx);
            let first = b.session.spaces().iter().find(|s| !s.ephemeral).map(|s| s.id);
            let active = b.session.active_space().filter(|id| b.session.space(*id).is_some_and(|s| !s.ephemeral));
            (active.or(first).unwrap_or(SpaceId(0)), b.theme())
        };
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        window.activate_window();
        cx.observe_window_appearance(window, |_, _, cx| cx.notify()).detach();
        cx.observe_global::<crate::UpdateCheck>(|_, cx| cx.notify()).detach();
        let mut motion = Motion::default();
        let i = tab.index() as f32;
        motion.from(("settings-pill", 0), Feel::Glide, i, i);
        motion.from(("settings-tab", 0), Feel::Glide, 1., 1.);
        let mut view = Self {
            _sub: cx.observe(&browser, |_, _, cx| cx.notify()),
            browser,
            tab,
            space,
            fields: HashMap::new(),
            active: Field::Search,
            search_open: false,
            selected: 0,
            motion,
            last_frame: cx.background_executor().now(),
            focus,
            picker: None,
            scroll: ScrollHandle::new(),
            jump: None,
            flash: None,
            theme,
            clear: None,
            site: None,
            adding: None,
            rules: HashMap::new(),
            reset: None,
            confirm_delete: None,
            renaming: false,
            default_browser,
            dns_pending: false,
            add_error: None,
            mail_setup: Default::default(),
            dark_site: None,
            _activation: cx.observe_window_activation(window, |this, _, cx| this.on_activate(cx)),
        };
        view.seed_fields(cx);
        view.go_to(Some(tab), row, cx);
        view
    }

    /// Text boxes that mirror a setting start with its value.
    pub(super) fn seed_fields(&mut self, cx: &mut Context<Self>) {
        let s = self.browser.read(cx).settings.clone();
        *self.field_mut(Field::Languages) = TextField { text: s.web.languages.unwrap_or_default(), ..Default::default() };
        *self.field_mut(Field::ClaudePath) = TextField { text: s.claude.claude_path.clone().unwrap_or_default(), ..Default::default() };
        if let baa_model::SecureDns::Custom(t) = &s.web.secure_dns {
            *self.field_mut(Field::DnsTemplate) = TextField { text: t.clone(), ..Default::default() };
        }
        self.seed_dark_fields(cx);
    }

    pub(crate) fn text(&self, field: Field) -> &str {
        self.fields.get(&field).map_or("", |f| f.text.as_str())
    }

    pub(crate) fn field_mut(&mut self, field: Field) -> &mut TextField {
        self.fields.entry(field).or_default()
    }

    pub(crate) fn searching(&self) -> bool {
        self.search_open
    }

    pub(crate) fn open_search(&mut self, cx: &mut Context<Self>) {
        self.search_open = true;
        self.focus_field(Field::Search, cx);
    }

    /// Search hits in tab order, then by score.
    pub(crate) fn results(&self) -> Vec<&'static Row> {
        let mut hits = rows::search(self.text(Field::Search).trim());
        hits.sort_by_key(|r| r.tab.index());
        hits
    }

    pub(crate) fn go_to(&mut self, tab: Option<Tab>, row: Option<&'static str>, cx: &mut Context<Self>) {
        *self.field_mut(Field::Search) = TextField::default();
        self.selected = 0;
        if let Some(tab) = tab {
            self.select_tab(tab, cx);
        }
        // Routed to Extensions (the toolbar's Manage…): the Space in front is the one meant.
        if tab == Some(Tab::Extensions) {
            let b = self.browser.read(cx);
            if let Some(id) = b.session.active_space().filter(|id| b.session.space(*id).is_some_and(|s| !s.ephemeral)) {
                self.space = id;
            }
        }
        self.jump = row;
        self.flash = None;
        // The clear-data page of Chrome's settings is a sheet here.
        if row == Some("clear_data") {
            self.clear = Some(privacy::ClearSheet::default());
        }
        self.refresh(cx);
        cx.notify();
    }

    /// Regaining focus: the default browser, Chrome's rules and its extensions may have changed meanwhile.
    pub(crate) fn on_activate(&mut self, cx: &mut Context<Self>) {
        self.default_browser = self.browser.read(cx).host.is_default_browser();
        self.refresh(cx);
        cx.notify();
    }

    /// Moves the keys to `field`; what was typed in a box that applies on leaving applies now.
    pub(crate) fn focus_field(&mut self, field: Field, cx: &mut Context<Self>) {
        let left = self.active;
        self.active = field;
        if left != field {
            self.commit(left, cx);
        }
        cx.notify();
    }

    /// Writes a text box that is not applied per keystroke: languages and the DNS address.
    fn commit(&mut self, field: Field, cx: &mut Context<Self>) {
        let text = self.text(field).trim().to_string();
        match field {
            Field::Languages => {
                let new = (!text.is_empty()).then_some(text);
                if self.browser.read(cx).settings.web.languages != new {
                    self.change(cx, |s| s.web.languages = new);
                }
            }
            Field::ClaudePath => {
                let new = (!text.is_empty()).then_some(text);
                if self.browser.read(cx).settings.claude.claude_path != new {
                    self.change(cx, |s| s.claude.claude_path = new);
                }
            }
            Field::DnsTemplate if baa_model::SecureDns::valid_template(&text) => {
                self.dns_pending = false;
                self.change(cx, |s| s.web.secure_dns = baa_model::SecureDns::Custom(text));
            }
            Field::DarkFrom | Field::DarkTo | Field::DarkFont => self.commit_dark(field, cx),
            _ => {}
        }
    }

    pub(crate) fn select_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        *self.field_mut(Field::Search) = TextField::default();
        self.search_open = false;
        self.focus_field(Field::Search, cx);
        self.add_error = None;
        self.mail_close_form();
        self.adding = None;
        self.site = None;
        self.reset = None;
        self.confirm_delete = None;
        self.renaming = false;
        if tab != self.tab {
            self.tab = tab;
            self.scroll.set_offset(gpui::point(px(0.), px(0.)));
            self.motion.from(("settings-tab", 0), Feel::Glide, 0., 1.);
            self.motion.to(("settings-pill", 0), Feel::Glide, tab.index() as f32);
        }
        self.refresh(cx);
        cx.notify();
    }

    /// Reads what the tab shows from the engine.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        match self.tab {
            Tab::Sites => self.rules = self.read_rules(cx),
            Tab::Extensions => {
                let space = self.space;
                self.browser.update(cx, |b, cx| b.refresh_extensions_for(space, cx));
            }
            _ => {}
        }
    }

    fn read_rules(&self, cx: &App) -> HashMap<Permission, Vec<(String, PermissionState)>> {
        let b = self.browser.read(cx);
        let Some(profile) = b.session.space(self.space).map(|s| s.profile) else { return HashMap::new() };
        Permission::SITE_KINDS.into_iter().map(|k| (k, b.host.site_rules(profile, k))).collect()
    }

    pub(crate) fn pick_space(&mut self, id: SpaceId, cx: &mut Context<Self>) {
        self.space = id;
        self.adding = None;
        self.refresh(cx);
        cx.notify();
    }

    /// Writes a setting and pushes it to the engine.
    pub(crate) fn change(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Settings)) {
        self.browser.update(cx, |b, cx| {
            f(&mut b.settings);
            b.save_settings(cx);
        });
    }

    /// Runs `f` in the browser window, after this update: it needs that
    /// window (new tabs, Space changes), and the browser may be mid-update.
    /// `show` brings the browser window forward, for actions that open a page.
    pub(crate) fn in_browser(
        &mut self,
        cx: &mut Context<Self>,
        show: bool,
        f: impl FnOnce(&mut Browser<H>, &mut Window, &mut Context<Browser<H>>) + 'static,
    ) {
        let browser = self.browser.clone();
        let window = browser.read(cx).window_handle();
        cx.defer(move |cx| {
            window
                .update(cx, |_, window, cx| {
                    browser.update(cx, |b, cx| f(b, window, cx));
                    if show {
                        window.activate_window();
                    }
                })
                .ok();
        });
    }

    pub(crate) fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit(self.active, cx);
        window.remove_window();
    }

    // Keys: the search field has focus on open; clicking another field moves it.
    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &event.keystroke;
        if self.record_shortcut(ks, cx) {
            return cx.stop_propagation();
        }
        let m = &ks.modifiers;
        if m.secondary() && ks.key == "w" {
            return self.close(window, cx);
        }
        if m.control && ks.key == "tab" {
            let n = Tab::ALL.len() as isize;
            let i = (self.tab.index() as isize + if m.shift { -1 } else { 1 }).rem_euclid(n);
            return self.select_tab(Tab::ALL[i as usize], cx);
        }
        let active = self.active;
        let key = match active {
            Field::Mail(field) => match self.mail_key(field, ks, cx) {
                Some(key) => key,
                None => return,
            },
            _ => self.field_mut(active).handle(ks, cx),
        };
        match key {
            // A masked field typed the key itself: the input method must not type it again.
            Key::Edited => (self.edited(active), cx.stop_propagation()).1,
            Key::Cancel => self.escape(window, cx),
            Key::Submit => self.submitted(active, cx),
            Key::Up if active == Field::Search => self.selected = self.selected.saturating_sub(1),
            Key::Down if active == Field::Search => {
                self.selected = (self.selected + 1).min(self.results().len().saturating_sub(1))
            }
            _ => return,
        }
        cx.notify();
    }

    fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.clear.take().is_some() {
            return;
        }
        if self.searching() {
            *self.field_mut(Field::Search) = TextField::default();
            self.search_open = false;
            return;
        }
        if self.active != Field::Search {
            self.focus_field(Field::Search, cx);
            return;
        }
        if self.mail_escape() {
            return;
        }
        self.close(window, cx);
    }

    fn edited(&mut self, field: Field) {
        if field == Field::Search {
            self.selected = 0;
            // Typing with no box focused is a search.
            self.search_open |= !self.text(Field::Search).trim().is_empty();
        }
        self.add_error = None;
        if field == Field::Mail(crate::mail::setup::MailField::Address) {
            self.mail_address_edited();
        }
    }

    fn submitted(&mut self, field: Field, cx: &mut Context<Self>) {
        match field {
            Field::Search => {
                if let Some(row) = self.results().get(self.selected) {
                    self.go_to(Some(row.tab), Some(row.id), cx);
                }
            }
            Field::SpaceName(id) => self.finish_rename(id, cx),
            Field::EngineName | Field::EngineUrl => self.add_engine(cx),
            Field::EnvProject | Field::EnvLabel | Field::EnvOrigin => self.add_env(cx),
            Field::Languages | Field::DnsTemplate | Field::ClaudePath | Field::DarkFrom | Field::DarkTo | Field::DarkFont => self.commit(field, cx),
            Field::DarkThemeSite => self.add_dark_theme(cx),
            // Enter adds to the list that decides now.
            Field::DarkSite => self.add_dark_site(self.browser.read(cx).settings.dark.listed_only, cx),
            Field::Mail(_) => self.mail_add_account(cx),
            Field::WebKitSite => self.add_webkit_site(cx),
            _ => {}
        }
    }

    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = cx.background_executor().now(); // the fake clock under test, so motion is deterministic there
        let dt = (now - self.last_frame).as_secs_f32().min(1. / 30.);
        self.last_frame = now;
        if self.motion.tick(dt, cx.reduce_motion()) {
            window.request_animation_frame();
        }
    }

    fn tabs_for(&self, cx: &mut Context<Self>) -> Vec<Item> {
        let s = self.browser.read(cx).settings.clone();
        match self.tab {
            Tab::General => self.general(&s, cx),
            Tab::Appearance => self.appearance(&s, cx),
            Tab::Search => self.search_tab(&s, cx),
            Tab::Privacy => self.privacy(&s, cx),
            Tab::Sites => self.sites(&s, cx),
            Tab::Passwords => self.passwords(cx),
            Tab::Mail => self.mail_tab(&s, cx),
            Tab::Extensions => self.extensions_tab(&s, cx),
            Tab::Spaces => self.spaces_tab(cx),
            Tab::Keyboard => self.keyboard(cx),
            Tab::Developer => self.developer(&s, cx),
            Tab::Claude => self.claude(&s, cx),
            Tab::System => self.system(&s, cx),
        }
    }

    fn render_results(&self, cx: &mut Context<Self>) -> Vec<Item> {
        let empty = TextField::default();
        let field = div()
            .id("settings-search-field")
            .debug_selector(|| "search-field".to_string())
            .mt(px(6.))
            .mb(px(8.))
            .h(px(40.))
            .px(px(12.))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(9.))
            .rounded(r(10.))
            .border_1()
            .border_color(if self.active == Field::Search { self.theme.accent } else { surface::border().into() })
            .bg(surface::key())
            .text_size(px(15.))
            .capture_any_mouse_down(cx.listener(|this, _, _, cx| this.focus_field(Field::Search, cx)))
            .child(icon("search", 16., surface::icon().into()))
            .child(
                self.fields
                    .get(&Field::Search)
                    .unwrap_or(&empty)
                    .render(self.active == Field::Search, "Search settings", surface::ink().into(), surface::muted().into(), Hsla { a: 0.25, ..self.theme.accent }),
            )
            .children(self.fields.get(&Field::Search).and_then(|f| f.clear_button(surface::muted().into())));
        let mut out: Vec<Item> = vec![(None, field.into_any_element())];
        let hits = self.results();
        if hits.is_empty() {
            let text = if self.text(Field::Search).trim().is_empty() { "Type to find a setting." } else { "No settings match." };
            out.push(self.note(text));
            return out;
        }
        let mut group = None;
        for (i, row) in hits.into_iter().enumerate() {
            if group != Some(row.tab) {
                group = Some(row.tab);
                out.push((None, div().pt(px(14.)).pb(px(2.)).px(px(10.)).text_size(px(11.)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(surface::muted()).child(row.tab.title().to_uppercase()).into_any_element()));
            }
            let (tab, id) = (row.tab, row.id);
            let on = i == self.selected;
            let el = div()
                .id(("result", i))
                .debug_selector(|| format!("result:{id}"))
                .h(px(34.))
                .px(px(10.))
                .flex()
                .flex_none()
                .items_center()
                .rounded(r(8.))
                .bg(if on { surface::key() } else { gpui::transparent_black().into() })
                .hover(|d| d.bg(surface::key()))
                .on_click(cx.listener(move |this, _, _, cx| this.go_to(Some(tab), Some(id), cx)))
                .child(row.label);
            out.push((None, el.into_any_element()));
        }
        out
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let pill = self.motion.get(("settings-pill", 0), Feel::Glide);
        let tabs = Tab::ALL.into_iter().enumerate().map(|(i, tab)| {
            let on = tab == self.tab && !self.searching();
            let key = ("settings-tab-button", i as u64);
            let h = self.motion.get(key, Feel::Hover);
            let ink = mix(surface::muted().into(), surface::ink().into(), if on { 1. } else { h });
            let el = div()
                .id(("settings-tab-button", i))
                .debug_selector(|| format!("tab:{}", tab.label()))
                .w(px(TAB_W))
                .h(px(52.))
                .flex_none()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(4.))
                .text_color(ink)
                .on_click(cx.listener(move |this, _, _, cx| this.select_tab(tab, cx)))
                .child(icon(tab.icon(), 18., mix(surface::icon().into(), if on { self.theme.accent } else { ink }, if on { 1. } else { h })))
                // Tabs are one width (the pill slides by it); the ASCII theme's monospace
                // "Appearance" and "Extensions" only fit it at 10px.
                .child(div().whitespace_nowrap().text_size(px(if crate::theme::ascii() { 10. } else { 11. })).child(tab.label()));
            self.feel(el, key, cx)
        }).collect::<Vec<_>>();
        let on = self.searching();
        let key = ("settings-search-button", 0u64);
        let h = self.motion.get(key, Feel::Hover);
        let ink = mix(surface::muted().into(), surface::ink().into(), if on { 1. } else { h });
        let search = div()
            .id("settings-search")
            .debug_selector(|| "search".to_string())
            .w(px(TAB_W))
            .h(px(52.))
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(4.))
            .rounded(r(9.))
            .text_color(ink)
            .when(on, |d| d.bg(surface::key()))
            .on_click(cx.listener(|this, _, _, cx| this.open_search(cx)))
            .child(icon("search", 18., mix(surface::icon().into(), if on { self.theme.accent } else { ink }, if on { 1. } else { h })))
            .child(div().whitespace_nowrap().text_size(px(if crate::theme::ascii() { 10. } else { 11. })).child("Search"));
        let search = self.feel(search, key, cx);
        div()
            .h(px(64.))
            .px(px(10.))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .border_b_1()
            .border_color(surface::line())
            .child(
                div()
                    .relative()
                    .flex()
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .h(px(52.))
                            .w(px(TAB_W))
                            .left(px(TAB_W * pill))
                            .rounded(r(9.))
                            .bg(surface::key())
                            .opacity(if self.searching() { 0. } else { 1. }),
                    )
                    .children(tabs),
            )
            .child(div().flex_1())
            .child(search)
    }
}

impl<H: WebHost> gpui::Focusable for SettingsView<H> {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl<H: WebHost> Render for SettingsView<H> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.theme = self.browser.read(cx).theme();
        crate::theme::set_ascii(self.browser.read(cx).settings.chrome == baa_model::ChromeStyle::Ascii);
        crate::theme::set_dark(self.browser.read(cx).dark_in(window));
        self.tick(window, cx);
        if !self.browser.read(cx).session.space(self.space).is_some_and(|s| !s.ephemeral) {
            let first = self.browser.read(cx).session.spaces().iter().find(|s| !s.ephemeral).map(|s| s.id);
            if let Some(first) = first {
                self.space = first;
            }
        }
        let items = if self.searching() { self.render_results(cx) } else { self.tabs_for(cx) };
        if let Some(id) = self.jump.take() {
            if let Some(i) = items.iter().position(|(row, _)| *row == Some(id)) {
                // The title is the body's first child.
                self.scroll.scroll_to_item(i + 1);
                self.flash = Some(id);
                self.motion.from(("settings-flash", 0), Feel::Glide, 1., 0.);
                window.request_animation_frame();
            }
        }
        let t = self.motion.get(("settings-tab", 0), Feel::Glide).clamp(0., 1.);
        let title = if self.searching() { "Search" } else { self.tab.title() };
        let sheet = self.render_clear_sheet(cx);
        let body = div()
            .id("settings-body")
            .debug_selector(|| "body".to_string())
            .flex_1()
            .min_h_0()
            .px(px(26.))
            .pb(px(24.))
            .mt(px(6. * (1. - t)))
            .opacity(t)
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .flex()
            .flex_col()
            .child(div().pt(px(16.)).pb(px(4.)).px(px(10.)).flex_none().text_size(px(20.)).font_weight(gpui::FontWeight::SEMIBOLD).child(title))
            .children(items.into_iter().map(|(_, el)| el));
        let root = div()
            .key_context("Settings")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(gpui::Rgba { a: 1., ..surface::bg() })
            .text_color(surface::ink())
            .text_size(px(13.))
            .when(ascii(), |d| d.font_family(crate::theme::MONO).text_size(px(12.5)))
            .child(self.toolbar(cx))
            .child(body)
            .children(sheet)
            .children(self.picker.as_ref().map(|p| p.render()));
        let focus = self.focus.clone();
        input::wire(root, &focus, true, window, cx, |s| Some(s.field_mut(s.active)), Self::on_key)
    }
}
