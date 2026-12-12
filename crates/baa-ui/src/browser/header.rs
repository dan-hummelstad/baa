//! The row above the page (URL and extensions; navigation when the sidebar does not show
//! it), and the traffic lights' row at the top of a left-hand sidebar.

use super::*;
use crate::prompts::Popover;
use ext_actions::{badge_ink, badge_text};
use gpui::Bounds;
use std::time::Duration;

/// Between the address field and the card's edges, and between the header's parts.
const FIELD_INSET: f32 = 6.;
pub(crate) const FIELD_RADIUS: f32 = 8.;
const TEXT_SIZE: f32 = 13.;

/// The address field and where its first glyph starts, in window coordinates, as last
/// painted: the command bar grows out of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct AddressGeometry {
    pub field: Bounds<Pixels>,
    pub text_origin: Point<Pixels>,
    pub text_size: Pixels,
}

/// What the page is in, beyond its URL, for [`address_parts`].
#[derive(Clone, Copy, Default)]
pub(crate) struct AddressState {
    /// The pointer is in the field: the real path in place of the title.
    pub hover: bool,
    /// The page is secure and shows the committed document of its URL's own origin, with that
    /// document's title: not an error or interstitial page, not a load still on its way.
    pub settled: bool,
    /// A security prompt is showing.
    pub prompt: bool,
}

/// The address as shown: the host, always `host_of(url)`, and what follows it in the dim ink.
/// At rest that is the page's tidied title deeper in a site and nothing at its root; under the
/// pointer, the real path. The title is the page's own words beside the one thing that says
/// whose page it is, so it is left out whenever it could be read as something else (§5.6).
/// `site` is the page's registrable domain.
pub(crate) fn address_parts(url: &str, title: &str, site: &str, state: AddressState) -> (String, Option<String>) {
    let host = host_of(url);
    let Some(parsed) = url::Url::parse(url).ok().filter(|_| !host.is_empty()) else {
        return (host, None);
    };
    if state.hover {
        let path = super::hover::hover_text(url).1;
        return (host, (!path.is_empty()).then_some(path));
    }
    if parsed.scheme() != "https" || !state.settled || state.prompt || matches!(parsed.path(), "" | "/") {
        return (host, None);
    }
    let title: String = plain_text(title).trim().chars().take(TITLE_MAX).collect();
    let title = clean_title(&title, site);
    let title = Some(title).filter(|t| !t.is_empty() && !reads_as_address(t, site));
    (host, title)
}

const TITLE_MAX: usize = 200;
const SEPARATORS: [&str; 5] = [" - ", " | ", " · ", " – ", " — "];

/// "Sheep - Wikipedia" → "Sheep" on wikipedia.org: the site's own name is cut from the end of
/// a title, or from its start when it leads. A title that is only the name is kept.
pub(crate) fn clean_title(title: &str, site: &str) -> String {
    let squash = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    let labels: Vec<String> = site.split('.').rev().skip(1).map(squash).filter(|l| l.len() >= 3).collect();
    let names_site = |piece: &str| {
        let p = squash(piece);
        p.len() >= 3 && labels.iter().any(|l| p.contains(l.as_str()) || l.contains(p.as_str()))
    };
    let last = SEPARATORS.iter().filter_map(|s| title.rfind(s).map(|i| (i, s.len()))).max();
    if let Some((i, n)) = last {
        if names_site(&title[i + n..]) && !title[..i].trim().is_empty() {
            return title[..i].trim().to_string();
        }
    }
    let first = SEPARATORS.iter().filter_map(|s| title.find(s).map(|i| (i, s.len()))).min();
    if let Some((i, n)) = first {
        if names_site(&title[..i]) && !title[i + n..].trim().is_empty() {
            return title[i + n..].trim().to_string();
        }
    }
    title.to_string()
}

/// A title that could pass for an address: `://`, or a dotted name ending in letters (a
/// top-level domain's shape) that is not `site` or under it, or such a name after an `@`.
/// Stricter than a public suffix list: "Node.js" counts too, and loses only its title.
fn reads_as_address(title: &str, site: &str) -> bool {
    if title.contains("://") {
        return true;
    }
    // IDNA treats these as dots too.
    let dot = |c: char| matches!(c, '.' | '。' | '．' | '｡');
    let site = site.to_lowercase();
    let mut rest = title;
    while let Some(start) = rest.find(|c: char| c.is_alphanumeric()) {
        let after_at = rest[..start].ends_with('@');
        let run = &rest[start..];
        let len = run.find(|c: char| !(c.is_alphanumeric() || c == '-' || dot(c))).unwrap_or(run.len());
        let name: String = run[..len].chars().map(|c| if dot(c) { '.' } else { c }).flat_map(char::to_lowercase).collect();
        let name = name.trim_matches('.');
        let labels: Vec<&str> = name.split('.').collect();
        let shaped = labels.len() >= 2 && labels.last().is_some_and(|tld| tld.chars().count() >= 2 && tld.chars().all(char::is_alphabetic));
        let own = !site.is_empty() && (name == site || name.ends_with(&format!(".{site}")));
        if shaped && (after_at || !own) {
            return true;
        }
        rest = &run[len..];
    }
    false
}

pub(crate) struct Tip {
    pub(crate) text: SharedString,
    pub(crate) keys: Option<SharedString>,
}

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .debug_selector(|| "tip".into())
            .max_w(px(280.))
            .flex()
            .gap(px(8.))
            .px(px(8.))
            .py(px(4.))
            .rounded(r(6.))
            .bg(surface::bg())
            .border_1()
            .border_color(surface::border())
            .text_size(px(12.))
            .text_color(surface::ink())
            .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(self.text.clone()))
            .children(self.keys.clone().map(|keys| div().flex_none().debug_selector(|| "tip-keys".into()).text_color(surface::muted()).child(keys)))
    }
}

impl<H: WebHost> Browser<H> {
    /// The row above the page: `controls` (with that much room for the traffic lights) at the
    /// left, then the address, extensions at the right. Empty space drags the window.
    /// With a page colour the bar is the top of the page's card: its fill, the card's corners
    /// above, a hairline below. Nothing in it moves when the colour comes or goes.
    pub(super) fn render_header(&self, theme: &Theme, controls: Option<f32>, cx: &mut Context<Self>) -> impl IntoElement {
        let bar = self.page_bar(theme, cx);
        let card = bar.map(|bar| {
            div()
                .debug_selector(|| "page-bar".into())
                .absolute()
                .top(px(INSET))
                .left_0()
                .right_0()
                .bottom_0()
                .rounded_t(r(PAGE_RADIUS))
                .bg(bar.fill)
                .border_b_1()
                .border_color(bar.rule)
                .shadow(vec![shadow(Hsla { a: 0.12 * bar.fill.a, ..theme.ink }, 1., 4.)])
        });
        let theme = &bar.map_or(*theme, |bar| bar.theme);
        div()
            .id("header").debug_selector(|| "header".into())
            .relative()
            .flex_none()
            .h(px(HEADER_H))
            .pt(px(INSET))
            .children(card)
            // The page column starts INSET in: the controls start 16 from the window edge.
            // Without them the field sits as far inside the card's edge as at the right (Dia).
            .pl(px(if controls.is_some() { 16. - INSET } else { FIELD_INSET }))
            .pr(px(FIELD_INSET))
            .flex()
            .items_center()
            .gap(px(FIELD_INSET))
            .on_mouse_down(gpui::MouseButton::Left, crate::sidebar::drag_or_zoom)
            .on_scroll_wheel(cx.listener(|this, e, window, cx| this.on_chrome_scroll(e, window, cx)))
            .children(controls.map(|room| self.render_window_controls(theme, false, room, cx)))
            .child(self.render_address(theme, cx))
            .child(div().flex_1())
            .child(self.render_header_tools(theme, cx).flex_none())
    }

    /// Arc's sidebar layout (sidebar on the left): the sidebar runs the window's full height
    /// and starts with the traffic lights' row: toggle beside them, navigation at the end.
    /// `card`: in the revealed card, 4 lower, where `lights_at` puts the lights in it.
    pub(super) fn render_sidebar_top(&self, theme: &Theme, card: bool, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("sidebar-top")
            .flex_none()
            .w(px(self.sidebar_width()))
            .px(px(8.))
            .flex()
            .flex_col()
            .on_scroll_wheel(cx.listener(|this, e, window, cx| this.on_chrome_scroll(e, window, cx)))
            .child(
                div()
                    .id("toolbar").debug_selector(|| "toolbar".into())
                    // Its row lines up with the bar on the page's card; in the revealed card, 4 lower.
                    .when(!card, |d| d.h(px(HEADER_H)).pt(px(INSET)))
                    .when(card, |d| d.h(px(BAR_H)).mt(px(4.)))
                    .flex()
                    .items_center()
                    .on_mouse_down(gpui::MouseButton::Left, crate::sidebar::drag_or_zoom)
                    // Arc: the toggle's icon 12 past the lights (16 in, 59 wide on this macOS);
                    // with the 8 padding and gap, its button starts 83 in.
                    .child(self.render_window_controls(theme, true, 67., cx)),
            )
            .mb(px(4.))
    }

    /// Downloads, pinned extensions, split and the extensions menu.
    fn render_header_tools(&self, theme: &Theme, cx: &mut Context<Self>) -> gpui::Div {
        let unpinned = &self.settings.unpinned_extensions;
        let pinned = self
            .extensions
            .iter()
            .enumerate()
            .filter(|(_, ext)| !unpinned.contains(&ext.id) && self.extension_enabled(&ext.id));
        let extensions: Vec<_> = pinned.map(|(i, ext)| {
            let ext = ext.clone();
            let key = ("extension", i as u64);
            let (h, p) = (self.motion.get(key, Feel::Hover), self.motion.get(key, Feel::Press));
            let size = 18. * (1. + 0.08 * h - 0.18 * p);
            let action = self.actions.get(&ext.id);
            let badge = action.map(|a| (badge_text(&a.badge_text), a)).filter(|(t, _)| !t.is_empty()).map(|(text, a)| {
                let id = ext.id.clone();
                let bg: gpui::Hsla = a.badge_rgba.map_or(theme.accent, |c| gpui::rgba(c).into());
                div()
                    .debug_selector(move || format!("badge:{id}"))
                    .absolute()
                    .right(px(-2.))
                    .bottom(px(-1.))
                    .min_w(px(12.))
                    .h(px(12.))
                    .px(px(2.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(r(3.))
                    .bg(bg)
                    .text_color(badge_ink(bg, a.text_rgba))
                    .text_size(px(9.))
                    .line_height(px(12.))
                    .font_weight(gpui::FontWeight::BOLD)
                    .whitespace_nowrap()
                    .child(text)
            });
            let dim = action.is_some_and(|a| !a.enabled);
            let title = action.map(|a| SharedString::from(plain_text(&a.title))).filter(|t| !t.is_empty());
            let logo = crate::icons::extension_icon(&ext, size, theme.ink_muted);
            let el = div()
                .id(("extension", i))
                .relative()
                .size(px(28.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(r(6.))
                .bg(fade(theme.hover, h))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, window, cx| this.open_extension(&ext, window, cx)));
            let el = match title {
                Some(title) => self.tip(el, title, None),
                None => el,
            }
                .child(
                    div().when(dim, |d| d.opacity(0.4)).child(logo),
                )
                .children(badge);
            feel(el, key, cx)
        }).collect();
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .children(self.render_download_button(theme, cx))
            .children(extensions)
            .child(self.render_extensions_button(theme, cx))
            .child(self.render_split_button(theme, cx))
    }

    /// The address (PLAN-dia.md §2.2, §5.6): the host, then the page's title in a dim ink, as
    /// text with no fill. Under the pointer it becomes a field showing the real path, with the
    /// page's four actions at its end.
    fn render_address(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let tab = self.active_tab().and_then(|id| self.session.tab(id));
        let page = self.active_page().map(|p| p.read(cx));
        let url = tab.map(|t| t.url.clone()).unwrap_or_default();
        let host = host_of(&url);
        let site = url::Url::parse(&url).ok().and_then(|u| u.host_str().map(|h| self.host.site_of(h))).unwrap_or_default();
        let stale = tab.is_some_and(|t| self.stale_titles.contains(&t.id));
        let settled = page.is_some_and(|p| {
            let origin = |u: &str| url::Url::parse(u).ok().map(|u| u.origin()).filter(|o| o.is_tuple());
            let committed = p.committed_origin().and_then(|c| origin(&c));
            p.is_secure() && committed.is_some() && committed == origin(&p.url()) && !(stale && p.is_loading())
        });
        let state = AddressState { hover: false, settled, prompt: self.prompt_shown() };
        let (_, title) = address_parts(&url, tab.map_or("", |t| t.title.as_str()), &site, state);
        let (_, path) = address_parts(&url, "", &site, AddressState { hover: true, ..state });
        let web = page.is_some_and(|p| p.url().starts_with("http"));
        let insecure = web && page.is_some_and(|p| !p.is_secure());
        let key = ("address", 0);
        let h = self.motion.get(key, Feel::Hover);
        // The actions stay while the copy's check plays, also after ⇧⌘C.
        let copied = self.follow(("copied", 0), self.copied.is_some_and(|(k, _)| k == ("copy-link", 0)), cx);
        let shown = h.max(copied.clamp(0., 1.));
        let geometry = self.address_geometry.clone();
        let first_glyph = gpui::canvas(
            move |bounds, _, _| {
                if let Some(g) = geometry.get() {
                    geometry.set(Some(AddressGeometry { text_origin: bounds.origin, ..g }));
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();
        let host_el = if host.is_empty() {
            div().flex_none().text_color(theme.ink_muted).child("Search or enter address")
        } else {
            // Cut only when it alone is wider than the field, and then on the left.
            cut_left(div().flex_none().max_w_full()).debug_selector(|| "address-host".into()).text_color(theme.ink).child(host.clone())
        }
        .relative()
        .child(first_glyph)
        // A new host fades in; the id changes with it, so the animation restarts.
        .with_animation(
            ElementId::Name(format!("host:{host}").into()),
            Animation::new(Duration::from_millis(220)).with_easing(gpui::ease_out_quint()),
            |d, t| d.opacity(t).ml(px(4. * (1. - t))),
        );
        let dim = |text: String, selector: &'static str| {
            div().absolute().inset_0().flex().items_center().child(
                div().debug_selector(move || selector.into()).w_full().overflow_hidden().whitespace_nowrap().text_ellipsis().text_color(theme.ink_muted).child(text),
            )
        };
        // The title and the path share the room after the host and cross-fade with the hover.
        let rest = div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .children(title.filter(|_| h < 1.).map(|title| {
                let id = ElementId::Name(format!("title:{title}").into());
                // The slash is baa's, so the title cannot supply one that looks like the host's end.
                dim(format!("/ {title}"), "address-title").pl(px(5.)).with_animation(
                    id,
                    Animation::new(Duration::from_millis(220)).with_easing(gpui::ease_out_quint()),
                    move |d, t| d.opacity(t * (1. - h)),
                )
            }))
            .children(path.filter(|_| h > 0.).map(|path| dim(path, "address-path").opacity(h)));
        // On a page's colour the marks sit on chips of their own (§5.8): the page picks the colour.
        let chip = |tint: Hsla, a: f32| if self.top_color.shown.is_some() { mix(surface::bg().into(), tint, a) } else { fade(tint, a) };
        // The env the page is on, as Settings → Developer names it; production in red.
        let env = self.settings.env_of(&url).map(|(_, e)| {
            let prod = ["prod", "production"].iter().any(|p| e.label.trim().eq_ignore_ascii_case(p));
            let tint: Hsla = if prod { gpui::rgb(0xDC2626).into() } else { theme.accent };
            div()
                .debug_selector(|| "env-badge".into())
                .flex_none()
                .px(px(5.))
                .rounded(r(4.))
                .bg(chip(tint, 0.16))
                .text_color(tint)
                .text_size(px(10.))
                .font_weight(gpui::FontWeight::BOLD)
                .child(SharedString::from(e.label.trim().to_uppercase()))
        });
        let not_secure = insecure.then(|| {
            let warn: Hsla = surface::warn().into();
            let el = div()
                .id("not-secure")
                .debug_selector(|| "not-secure".into())
                .flex_none()
                .h(px(18.))
                .px(px(4.))
                .flex()
                .items_center()
                .rounded(r(4.))
                .bg(chip(warn, 0.14))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|this, _, window, cx| {
                    cx.stop_propagation();
                    this.toggle_popover(Popover::Site, window, cx)
                }))
                .child(icon("triangle-alert", 12., warn));
            self.tip(el, "Not secure", None)
        });
        let actions = (shown > 0.).then(|| self.render_address_actions(web, shown, copied, theme, cx));
        let geometry = self.address_geometry.clone();
        let measure = gpui::canvas(
            move |bounds, _, _| geometry.set(Some(AddressGeometry { field: bounds, text_origin: bounds.origin, text_size: px(TEXT_SIZE) })),
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();
        let field = div()
            .id("address")
            .debug_selector(|| "address".into())
            .relative()
            .flex_1()
            .min_w_0()
            // Room is left to drag the window by beside it.
            .max_w(px(720.))
            .h(px(30.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded(r(FIELD_RADIUS))
            .bg(fade(theme.hover, h))
            .text_size(px(TEXT_SIZE))
            .cursor(gpui::CursorStyle::IBeam)
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|this, _, window, cx| this.open_bar(Mode::Address, window, cx)))
            .child(measure)
            .children(self.render_glow(theme, cx))
            // ASCII Chrome: "│ ▸ host / title  ⌘L │".
            .when(crate::theme::ascii(), |d| {
                d.border_1().border_color(crate::theme::ascii::frame()).child(div().flex_none().text_color(theme.accent).child("▸"))
            })
            .children(not_secure)
            .children(env)
            .child(div().flex_1().min_w_0().h_full().flex().items_center().child(host_el).child(rest))
            .when(crate::theme::ascii() && shown < 1., |d| d.child(div().flex_none().opacity(1. - shown).text_color(theme.ink_faint).child("⌘L")))
            .children(actions);
        feel(field, key, cx).into_any_element()
    }

    /// Favourite, Split, Copy Link and the site's settings at the field's right end, growing
    /// in from its edge with the hover.
    fn render_address_actions(&self, web: bool, shown: f32, copied: f32, theme: &Theme, cx: &mut Context<Self>) -> gpui::Div {
        let well = |key: motion::Key, name: &'static str, on: bool, tip: &'static str, action: Option<Box<dyn gpui::Action>>, cx: &mut Context<Self>| {
            let (h, p) = (self.motion.get(key, Feel::Hover), self.motion.get(key, Feel::Press));
            let el = crate::controls::icon_well(div().id(key).debug_selector(move || key.0.into()), name, h.max(on as u8 as f32), p, 0., 0., theme)
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation());
            feel(self.tip(el, tip, action), key, cx)
        };
        let favorite = self.active_tab().and_then(|id| self.session.tab(id)).is_some_and(|t| t.zone == Zone::Favorite);
        let favorite = well(("address-favorite", 0), "bookmark", favorite, if favorite { "Remove from Favorites" } else { "Add to Favorites" }, None, cx)
            .on_click(cx.listener(|this, _, window, cx| {
                cx.stop_propagation();
                this.toggle_favorite(window, cx)
            }));
        let split_on = self.session.active_space().is_some_and(|s| self.session.shown_split(s).is_some());
        let split = well(("address-split", 0), "columns-2", split_on, "Split View", Some(Box::new(SplitView)), cx).on_click(|_, window, cx| {
            cx.stop_propagation();
            window.dispatch_action(Box::new(SplitView), cx)
        });
        let site = web.then(|| {
            well(("site-button", 0), "sliders-horizontal", self.popover == Some(Popover::Site), "Site Settings", None, cx).on_click(cx.listener(|this, _, window, cx| {
                cx.stop_propagation();
                this.toggle_popover(Popover::Site, window, cx)
            }))
        });
        // On a copy the link flips to a check that pops in; the spring's overshoot is the pop.
        let key = ("copy-link", 0);
        let (h, p) = (self.motion.get(key, Feel::Hover), self.motion.get(key, Feel::Press));
        let c = copied.clamp(0., 1.);
        let squash = 1. - 0.18 * p;
        let copy = div()
            .id(key)
            .debug_selector(|| "copy-link".into())
            .relative()
            .size(px(24.))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .rounded(r(6.))
            .bg(fade(theme.hover, h))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.copy_url(cx);
            }))
            .child(
                icon("link", 16., mix(theme.ink_muted, theme.ink, h))
                    .with_transformation(Transformation::scale(gpui::size(squash * (1. - 0.5 * c), squash * (1. - 0.5 * c))).with_rotation(gpui::radians(-0.6 * c)))
                    .opacity(1. - c),
            )
            .child(div().absolute().inset_0().flex().items_center().justify_center().child(
                icon("check", 16., theme.accent).with_transformation(Transformation::scale(gpui::size(squash * copied.max(0.), squash * copied.max(0.)))).opacity(c),
            ));
        let copy = feel(self.tip(copy, if c > 0.5 { "Copied" } else { "Copy Link" }, Some(Box::new(CopyUrl))), key, cx);
        let count = if web { 4. } else { 3. };
        div()
            .flex_none()
            .flex()
            .items_center()
            // Grown from the right: the end action shows first.
            .justify_end()
            .gap(px(2.))
            .mr(px(-6.))
            .w(px((24. * count + 2. * (count - 1.)) * shown))
            .overflow_hidden()
            .opacity(shown)
            .child(favorite)
            .child(split)
            .child(copy)
            .children(site)
    }

    /// Adds the active tab to Favorites or takes it out, as its menu does.
    fn toggle_favorite(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab().and_then(|id| self.session.tab(id)) else { return };
        let (id, own) = (tab.id, tab.space);
        if tab.zone == Zone::Favorite {
            let Some(space) = self.session.active_space() else { return };
            self.session.move_tab(id, space, Zone::Today, 0);
        } else {
            self.session.move_tab(id, own, Zone::Favorite, usize::MAX);
        }
        self.sync(window, cx);
    }

    /// Same as ⌃⇧=: splits with the Space's most recent other tab. Lit while a split is shown.
    fn render_split_button(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let key = ("split", 0);
        let (h, p) = (self.motion.get(key, Feel::Hover), self.motion.get(key, Feel::Press));
        let on = self.session.active_space().is_some_and(|s| self.session.shown_split(s).is_some());
        let el = div()
            .id("split-button")
            .size(px(28.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(r(6.))
            .bg(fade(theme.hover, h.max(on as u8 as f32)))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(|_, window, cx| window.dispatch_action(Box::new(SplitView), cx))
            .child(icon("columns-2", 15. * (1. - 0.15 * p), mix(theme.ink_muted, theme.ink, h)));
        feel(el, key, cx)
    }
}
