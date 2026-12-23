//! The first launch's steps, after Arc's and Dia's: bring your things over from another
//! browser, the ad blocker, the look, the default browser. Fills the window, on the Space's
//! own colours, so the theme is chosen on itself. The import step also opens alone.

use std::time::Instant;

use baa_model::{ChromeStyle, Cookies, PageScheme, SidebarSide};
use baa_web::{ExtensionChange, WebHost};
use gpui::{
    div, img, linear_color_stop, linear_gradient, prelude::*, px, rgb, AnyElement, Context, FocusHandle, FontWeight, Hsla,
    KeyDownEvent, MouseButton, SharedString, Stateful, WeakEntity, Window,
};

use crate::{
    browser::{appear, gradient_fill, mid_stop, shadow, Browser, HEADER_H, PALETTE},
    icons::icon,
    motion::{Feel, Motion},
    settings::switch,
    theme::{ascii, fade, r, surface, Theme},
};

mod import;

use import::{Found, Outcome, Want};
#[cfg(test)]
pub(crate) use import::Read;

/// uBlock Origin, a component extension of the engine: on in every new profile.
const UBLOCK: &str = "blockjmkbacgjkknlgpkjjiijinjdanf";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Welcome,
    Import,
    AdBlocker,
    Appearance,
    DefaultBrowser,
}

pub(crate) const ALL: &[Step] = &[Step::Welcome, Step::Import, Step::AdBlocker, Step::Appearance, Step::DefaultBrowser];
pub(crate) const IMPORT: &[Step] = &[Step::Import];

impl Step {
    fn title(self) -> &'static str {
        match self {
            Step::Welcome => "Welcome to baa",
            Step::Import => "Bring your things along",
            Step::AdBlocker => "Keep the ads out",
            Step::Appearance => "Make it yours",
            Step::DefaultBrowser => "Make baa your browser",
        }
    }

    fn subtitle(self) -> &'static str {
        match self {
            Step::Welcome => "A calmer place for your tabs. Setting it up takes about a minute.",
            Step::Import => "Pick the browser you come from. It keeps everything it has.",
            Step::AdBlocker => "baa blocks ads and trackers by itself. You decide how much.",
            Step::Appearance => "Pick a colour for your first Space. Every Space can have its own.",
            Step::DefaultBrowser => "Links from your other apps then open here.",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Primary {
    Next,
    Import,
    Allow,
}

pub(crate) struct Onboarding<H: WebHost> {
    browser: WeakEntity<Browser<H>>,
    pub(crate) focus: FocusHandle,
    steps: &'static [Step],
    at: usize,
    /// `None` while they are looked for.
    found: Option<Vec<Found>>,
    picked: usize,
    want: Want,
    importing: bool,
    pub(crate) results: Vec<Outcome>,
    adblock: bool,
    motion: Motion,
    last_frame: Instant,
}

impl<H: WebHost> Browser<H> {
    pub fn welcome(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_onboarding(ALL, window, cx);
    }

    pub(crate) fn open_onboarding(&mut self, steps: &'static [Step], window: &mut Window, cx: &mut Context<Self>) {
        // An incognito session numbers profiles on its own and deletes them when it closes: an
        // imported Space's profile there could be a regular Space's. It also keeps no settings.
        if self.private {
            return self.show_toast("Set up baa from a normal window", cx);
        }
        self.close_overlays(window, cx);
        self.close_peek(window, cx);
        self.end_fullscreen(true, window, cx);
        let browser = cx.weak_entity();
        self.onboarding = Some(cx.new(|cx| Onboarding::new(browser, steps, window, cx)));
        self.read_adblock(cx);
        self.show_pages(cx);
        self.focus_page(window, cx);
        cx.notify();
    }

    fn read_adblock(&self, cx: &mut Context<Self>) {
        let (Some(space), Some(onboarding)) = (self.active_space(), self.onboarding.clone()) else { return };
        self.host.extension_details(
            space.profile,
            cx,
            Box::new(move |list, cx| {
                let off = list.unwrap_or_default().iter().any(|e| e.id == UBLOCK && !e.enabled);
                onboarding.update(cx, |o, cx| {
                    o.adblock = !off;
                    cx.notify();
                });
            }),
        );
    }

    fn close_onboarding(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.onboarding = None;
        if let Some(Err(e)) = self.store().map(|s| s.set_onboarding_pending(false)) {
            log::error!("saving that the onboarding is done: {e}");
        }
        // Prompts that came up meanwhile are first seen now; the click that ended this must not answer one.
        let now = cx.background_executor().now();
        self.asks.values_mut().for_each(|a| a.moved(now));
        self.agent.asks.iter_mut().for_each(|a| a.shown_at = now);
        self.sync(window, cx);
    }
}

impl<H: WebHost> Onboarding<H> {
    fn new(browser: WeakEntity<Browser<H>>, steps: &'static [Step], window: &mut Window, cx: &mut Context<Self>) -> Self {
        // macOS asks about the default browser in a window of its own; back from it, read it again.
        cx.observe_window_activation(window, |_, _, cx| cx.notify()).detach();
        let this = Self {
            browser,
            focus: cx.focus_handle(),
            steps,
            at: 0,
            found: None,
            picked: 0,
            want: Want { items: true, history: true, accounts: true },
            importing: false,
            results: Vec::new(),
            adblock: true,
            motion: Motion::default(),
            last_frame: cx.background_executor().now(),
        };
        this.look(cx);
        this
    }

    fn found(&self) -> &[Found] {
        self.found.as_deref().unwrap_or_default()
    }

    pub(crate) fn step(&self) -> Step {
        self.steps[self.at]
    }

    fn primary(&self) -> Primary {
        let wanted = self.want.items || self.want.history || self.want.accounts;
        match self.found().get(self.picked) {
            Some(from) if self.step() == Step::Import && self.results.is_empty() => match from.denied {
                true => Primary::Allow,
                false if wanted => Primary::Import,
                false => Primary::Next,
            },
            _ => Primary::Next,
        }
    }

    fn run_primary(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.primary() {
            _ if self.importing => {}
            Primary::Next => self.go(1, window, cx),
            Primary::Import => self.start_import(window, cx),
            Primary::Allow => self.allow(cx),
        }
    }

    fn go(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        if self.importing {
            return;
        }
        match self.at.checked_add_signed(by) {
            Some(at) if at < self.steps.len() => self.at = at,
            Some(_) => self.close(window, cx),
            None => {}
        }
        cx.notify();
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Later: the browser drops this view.
        let browser = self.browser.clone();
        window.defer(cx, move |window, cx| {
            browser.update(cx, |b, cx| b.close_onboarding(window, cx)).ok();
        });
    }

    fn on_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if e.is_held || e.keystroke.modifiers.modified() {
            return;
        }
        match e.keystroke.key.as_str() {
            "enter" => self.run_primary(window, cx),
            "escape" if self.importing => {}
            "escape" if self.steps.len() == 1 => self.close(window, cx),
            "escape" => self.go(-1, window, cx),
            "up" if self.step() == Step::Import => self.pick(self.picked.saturating_sub(1), cx),
            "down" if self.step() == Step::Import => self.pick(self.picked + 1, cx),
            _ => {}
        }
    }

    fn in_browser(&self, cx: &mut Context<Self>, f: impl FnOnce(&mut Browser<H>, &mut Context<Browser<H>>)) {
        self.browser.update(cx, f).ok();
        cx.notify();
    }

    fn set_adblock(&mut self, on: bool, cx: &mut Context<Self>) {
        self.adblock = on;
        // ponytail: the Spaces there are now; one made later starts with it on.
        self.in_browser(cx, |b, cx| {
            let spaces: Vec<_> = b.session().spaces().iter().filter(|s| !s.ephemeral).map(|s| s.id).collect();
            for space in spaces {
                b.change_extension(space, UBLOCK, ExtensionChange::Enable(on), cx);
            }
        });
    }

    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let dt = (now - self.last_frame).as_secs_f32().min(1. / 30.);
        self.last_frame = now;
        if self.motion.tick(dt, cx.reduce_motion()) {
            window.request_animation_frame();
        }
    }

    fn toggle(
        &self,
        id: &'static str,
        (title, detail): (&'static str, &'static str),
        on: bool,
        accent: Hsla,
        set: impl Fn(&mut Self, bool, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) -> AnyElement {
        line()
            .child(words(title, detail))
            .child(switch(id, on, &self.motion, accent).cursor_pointer().on_click(cx.listener(move |this, _, _, cx| {
                if this.importing {
                    return;
                }
                this.motion.from((id, 0), Feel::Glide, on as u8 as f32, !on as u8 as f32);
                set(this, !on, cx);
                cx.notify();
            })))
            .into_any_element()
    }

    fn adblock_step(&self, b: &Browser<H>, theme: &Theme, cx: &Context<Self>) -> AnyElement {
        let web = &b.settings.web;
        card()
            .child(self.toggle(
                "onboarding-adblock",
                ("Block ads and trackers", "uBlock Origin, built in. Turn it off for one site from its button in the toolbar."),
                self.adblock,
                theme.accent,
                |this, on, cx| this.set_adblock(on, cx),
                cx,
            ))
            .child(self.toggle(
                "onboarding-cookies",
                ("Block third-party cookies", "Stops sites from following you to other sites."),
                web.cookies != Cookies::AllowAll,
                theme.accent,
                |this, on, cx| {
                    this.in_browser(cx, |b, cx| {
                        b.settings.web.cookies = if on { Cookies::BlockThirdParty } else { Cookies::AllowAll };
                        b.save_settings(cx);
                    })
                },
                cx,
            ))
            .child(self.toggle(
                "onboarding-gpc",
                ("Ask sites not to sell your data", "Sends Global Privacy Control, which some laws make sites respect."),
                web.global_privacy_control,
                theme.accent,
                |this, on, cx| {
                    this.in_browser(cx, |b, cx| {
                        b.settings.web.global_privacy_control = on;
                        b.save_settings(cx);
                    })
                },
                cx,
            ))
            .into_any_element()
    }

    fn tile(
        &self,
        (id, label): (&'static str, &'static str),
        on: bool,
        preview: AnyElement,
        theme: &Theme,
        set: impl Fn(&mut Browser<H>) + 'static,
        cx: &Context<Self>,
    ) -> Stateful<gpui::Div> {
        div()
            .id(id)
            .debug_selector(|| id.into())
            .flex_1()
            .p(px(4.))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.))
            .rounded(r(12.))
            .border_2()
            .border_color(if on { theme.accent } else { gpui::transparent_black() })
            .cursor_pointer()
            .when(!on, |d| d.hover(|d| d.bg(fade(surface::ink().into(), 0.04))))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.in_browser(cx, |b, cx| {
                    set(b);
                    b.save_settings(cx);
                })
            }))
            .child(preview)
            .child(div().pb(px(2.)).text_size(px(12.)).text_color(if on { surface::ink() } else { surface::muted() }).child(label))
    }

    fn appearance_step(&self, b: &Browser<H>, theme: &Theme, cx: &Context<Self>) -> AnyElement {
        let accent = b.active_space().map(|s| s.accent);
        let swatches = PALETTE.iter().enumerate().map(|(i, &(top, bottom))| {
            let on = accent == Some(top);
            div()
                .id(("onboarding-colour", i))
                .debug_selector(move || format!("onboarding-colour:{i}"))
                .size(px(40.))
                .p(px(3.))
                .rounded(r(20.))
                .border_2()
                .border_color(if on { theme.accent } else { gpui::transparent_black() })
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.in_browser(cx, |b, cx| {
                        if let Some(id) = b.session().active_space() {
                            b.set_space_gradient(id, top, bottom, cx);
                            b.save();
                        }
                    })
                }))
                .child(
                    div()
                        .size_full()
                        .rounded(r(17.))
                        .bg(linear_gradient(180., linear_color_stop(rgb(top), 0.), linear_color_stop(rgb(bottom), 1.)))
                        .border_1()
                        .border_color(surface::border()),
                )
        });
        let s = &b.settings;
        let (light, dark): (Hsla, Hsla) = (gpui::white(), rgb(0x1C1A22).into());
        let page = if crate::theme::dark() { dark } else { light };
        // The Space's own colours: in the terminal style `theme` has that style's.
        let (top, _, bottom) = b.gradient();
        let arc = |right, page| preview(theme, right, page, Some((top, bottom)));
        let schemes = [
            ("onboarding-system", "System", PageScheme::System, vec![light, dark]),
            ("onboarding-light", "Light", PageScheme::Light, vec![light]),
            ("onboarding-dark", "Dark", PageScheme::Dark, vec![dark]),
        ];
        let schemes = schemes.map(|(id, label, scheme, page)| {
            self.tile((id, label), s.appearance == scheme, arc(false, page), theme, move |b| b.settings.appearance = scheme, cx)
        });
        let side = b.side();
        let sides = [("onboarding-left", "Left", SidebarSide::Left), ("onboarding-right", "Right", SidebarSide::Right)];
        let sides = sides.map(|(id, label, to)| {
            self.tile((id, label), side == to, arc(to == SidebarSide::Right, vec![page]), theme, move |b| {
                b.settings.sidebar_side = to;
                // A side of the Space's own would win.
                if let Some(space) = b.session.active_space().and_then(|id| b.session.space_mut(id)) {
                    space.sidebar_side = None;
                }
                b.save();
            }, cx)
        });
        let right = side == SidebarSide::Right;
        let styles = [
            ("onboarding-arc", "Arc", ChromeStyle::Arc, arc(right, vec![page])),
            ("onboarding-ascii", "Terminal", ChromeStyle::Ascii, preview(theme, right, vec![rgb(0x090C12).into()], None)),
        ];
        let styles = styles.map(|(id, label, style, preview)| {
            self.tile((id, label), s.chrome == style, preview, theme, move |b| b.settings.chrome = style, cx)
        });
        let section = |name: &'static str| {
            let name = div().px(px(6.)).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(surface::muted()).child(name);
            div().px(px(12.)).pt(px(12.)).pb(px(8.)).flex().flex_col().gap(px(6.)).child(name)
        };
        let rule = || div().h(px(1.)).bg(surface::line());
        let row = || div().flex().gap(px(6.));
        card()
            .child(
                section("Colour theme")
                    .child(div().px(px(4.)).pb(px(4.)).flex().justify_between().children(swatches))
                    .child(row().children(schemes)),
            )
            .child(rule())
            .child(section("Sidebar").child(row().children(sides)))
            .child(rule())
            .child(section("Style").child(row().children(styles)))
            .into_any_element()
    }

    fn default_step(&self, b: &Browser<H>, theme: &Theme, cx: &Context<Self>) -> AnyElement {
        let row = if b.host.is_default_browser() {
            line().child(words("baa is your default browser", "You can change it in System Settings.")).child(icon("check", 18., theme.accent))
        } else {
            line().child(words("Open links in baa", "Your Mac asks you to confirm.")).child(
                button("onboarding-default", "Make Default", true, theme)
                    .on_click(cx.listener(|this, _, _, cx| this.in_browser(cx, |b, _| b.host.make_default_browser()))),
            )
        };
        card().child(row).into_any_element()
    }

    fn footer(&self, theme: &Theme, cx: &Context<Self>) -> gpui::Div {
        let alone = self.steps.len() == 1;
        let last = self.at + 1 == self.steps.len();
        let primary = self.primary();
        let label = match primary {
            _ if self.importing => "Importing…",
            Primary::Import => "Import",
            Primary::Allow => "Allow Access…",
            Primary::Next if self.step() == Step::Welcome => "Get Started",
            Primary::Next if alone => "Done",
            Primary::Next if last => "Start Browsing",
            Primary::Next => "Continue",
        };
        let skip = match self.step() {
            _ if self.importing => None,
            Step::Welcome => Some("Skip Setup"),
            Step::Import if primary != Primary::Next => Some(if alone { "Cancel" } else { "Not Now" }),
            _ => None,
        };
        let quiet = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .debug_selector(|| id.into())
                .h(px(40.))
                .px(px(14.))
                .flex()
                .items_center()
                .rounded(r(20.))
                .cursor_pointer()
                .text_size(px(14.))
                .text_color(theme.ink_muted)
                .hover(|d| d.text_color(theme.ink).bg(theme.hover))
                .child(label)
        };
        div()
            .flex_none()
            .h(px(88.))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(10.))
            .when(self.at > 0 && !self.importing, |d| {
                d.child(quiet("onboarding-back", "Back").on_click(cx.listener(|this, _, window, cx| this.go(-1, window, cx))))
            })
            .children(skip.map(|label| {
                quiet("onboarding-skip", label).on_click(cx.listener(|this, _, window, cx| match this.step() {
                    Step::Welcome => this.close(window, cx),
                    _ => this.go(1, window, cx),
                }))
            }))
            .child(
                div()
                    .id("onboarding-next")
                    .debug_selector(|| "onboarding-next".into())
                    .h(px(40.))
                    .min_w(px(150.))
                    .px(px(24.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(r(20.))
                    .bg(theme.accent)
                    .text_color(if ascii() { surface::bg().into() } else { gpui::white() })
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .map(|d| if self.importing { d.opacity(0.6) } else { d.cursor_pointer().hover(|d| d.opacity(0.9)).active(|d| d.opacity(0.8)) })
                    .on_click(cx.listener(|this, _, window, cx| this.run_primary(window, cx)))
                    .child(label),
            )
    }
}

impl<H: WebHost> Render for Onboarding<H> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.tick(window, cx);
        let root = div().id("onboarding").key_context("Onboarding").track_focus(&self.focus).on_key_down(cx.listener(Self::on_key));
        let Some(browser) = self.browser.upgrade() else { return root };
        let theme = browser.read(cx).theme();
        let step = self.step();
        let b = browser.read(cx);
        let body = match step {
            Step::Welcome => None,
            Step::Import => Some(self.import_step(&theme, cx)),
            Step::AdBlocker => Some(self.adblock_step(b, &theme, cx)),
            Step::Appearance => Some(self.appearance_step(b, &theme, cx)),
            Step::DefaultBrowser => Some(self.default_step(b, &theme, cx)),
        };
        let dots = (self.steps.len() > 1).then(|| {
            div().flex().justify_center().gap(px(6.)).children((0..self.steps.len()).map(|i| {
                let on = i == self.at;
                div().h(px(6.)).w(px(if on { 18. } else { 6. })).rounded(r(3.)).bg(if on { theme.ink } else { theme.ink_faint })
            }))
        });
        let subtitle = if step == Step::Import && !self.results.is_empty() { "Here is what came over." } else { step.subtitle() };
        let column = div()
            .w(px(520.))
            .max_w_full()
            .flex()
            .flex_col()
            .items_center()
            .when(step == Step::Welcome, |d| d.child(img(crate::icons::MARK).size(px(96.)).mb(px(24.))))
            .child(div().text_size(px(38.)).line_height(px(46.)).font_weight(FontWeight::BOLD).text_center().child(step.title()))
            .child(div().pt(px(8.)).pb(px(28.)).text_size(px(15.)).text_center().text_color(theme.ink_muted).child(subtitle))
            .children(body);
        root.size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(gradient_fill(&theme))
            .text_color(theme.ink)
            .text_size(px(13.))
            .when(ascii(), |d| d.font_family(crate::theme::MONO).text_size(px(12.5)))
            .children(mid_stop(&theme, 0.))
            .child(
                div()
                    .flex_none()
                    .h(px(HEADER_H))
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_mouse_down(MouseButton::Left, crate::sidebar::drag_or_zoom)
                    .children(dots),
            )
            .child(
                div().id("onboarding-body").flex_1().min_h_0().overflow_y_scroll().child(
                    div().min_h_full().px(px(24.)).flex().items_center().justify_center().child(appear(column, ("onboarding-step", self.at), 320, 10.)),
                ),
            )
            .child(self.footer(&theme, cx))
    }
}

fn card() -> gpui::Div {
    div()
        .w_full()
        .flex()
        .flex_col()
        .rounded(r(16.))
        .bg(surface::bg())
        .text_color(surface::ink())
        .overflow_hidden()
        .border_1()
        .border_color(surface::border())
        .shadow(vec![shadow(gpui::rgba(0x00000024).into(), 12., 32.)])
}

fn line() -> gpui::Div {
    div().px(px(18.)).py(px(12.)).flex().flex_none().items_center().gap(px(14.))
}

fn words(title: impl Into<SharedString>, detail: impl Into<SharedString>) -> gpui::Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(div().text_size(px(14.)).font_weight(FontWeight::MEDIUM).child(title.into()))
        .child(div().text_size(px(12.)).text_color(surface::muted()).child(detail.into()))
}

fn button(id: &'static str, label: &'static str, primary: bool, theme: &Theme) -> Stateful<gpui::Div> {
    crate::prompts::button_look((id, 0), label, primary, theme, 0., 0.).debug_selector(|| id.into()).cursor_pointer().hover(|d| d.opacity(0.85))
}

/// A window in small: a sidebar's tabs and a page, split when it has two colours, on `space`'s
/// gradient or, without one, in the terminal style.
fn preview(theme: &Theme, right: bool, page: Vec<Hsla>, space: Option<(gpui::Rgba, gpui::Rgba)>) -> AnyElement {
    let terminal = space.is_none();
    let ink = if terminal { rgb(0x7F8DA6).into() } else { theme.ink_muted };
    let tabs = (0..3).map(|i| div().h(px(4.)).w(px([18., 22., 14.][i])).rounded(r(2.)).bg(fade(ink, 0.7)));
    div()
        .w_full()
        .h(px(66.))
        .p(px(5.))
        .flex()
        .when(right, |d| d.flex_row_reverse())
        .gap(px(5.))
        .rounded(r(8.))
        .border_1()
        .border_color(surface::border())
        .map(|d| match space {
            Some((top, bottom)) => d.bg(linear_gradient(180., linear_color_stop(top, 0.), linear_color_stop(bottom, 1.))),
            None => d.bg(rgb(0x06080D)),
        })
        .child(div().w(px(28.)).pt(px(8.)).pl(px(3.)).flex().flex_col().gap(px(5.)).children(tabs))
        .child(
            div()
                .flex_1()
                .flex()
                .overflow_hidden()
                .rounded(r(5.))
                .when(terminal, |d| d.border_1().border_color(crate::theme::ascii::frame()))
                .children(page.into_iter().map(|c| div().flex_1().bg(c))),
        )
        .into_any_element()
}
