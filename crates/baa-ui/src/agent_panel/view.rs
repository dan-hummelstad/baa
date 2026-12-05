//! The panel's drawing.

use baa_web::WebHost;
use gpui::{div, prelude::*, px, AnyElement, Context, Hsla, ScrollHandle, SharedString, Window};

use crate::{
    browser::{cut_left, drop_in, host_of, shadow, tab_title, Browser, MenuKind},
    icons::icon,
    input::{self, TextField},
    library::{ink_mid, ink_soft, raised},
    markdown,
    settings::Tab,
    controls::{lean, view_state, Look, State},
    theme::{ascii, fade, mix, r, Theme},
};

use super::{
    chats::{meta, Pick},
    *,
};

/// The field grows with its text to about seven lines, then scrolls.
const FIELD_MAX_H: f32 = 112.;

const INSTALL: &str = "curl -fsSL https://claude.ai/install.sh | bash";

/// Claude Code's way of saying "working on it": one playful verb per turn.
const QUIPS: &[&str] = &[
    "Thinking", "Pondering", "Musing", "Noodling", "Percolating", "Mulling", "Ruminating", "Cogitating",
    "Brewing", "Tinkering", "Wrangling", "Untangling", "Simmering", "Conjuring", "Sleuthing", "Grazing",
];

/// A star that twinkles through these while the turn runs.
const TWINKLE: &[&str] = &["·", "✢", "✳", "✶", "✻", "✽", "✻", "✶", "✳", "✢"];

pub(super) fn quip() -> &'static str {
    // ponytail: the clock's nanoseconds as the dice; nothing here needs real randomness.
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
    QUIPS[n as usize % QUIPS.len()]
}

/// "✻ Pondering…", the star twinkling and the words breathing, until the turn ends.
fn thinking(quip: &'static str, reduce: bool, theme: &Theme) -> AnyElement {
    use gpui::{pulsating_between, Animation, AnimationExt};
    if reduce {
        return div()
            .debug_selector(|| "chat-thinking".into())
            .px(px(4.))
            .flex()
            .gap(px(7.))
            .text_size(px(12.5))
            .child(div().w(px(12.)).text_color(theme.accent).child("✻"))
            .child(div().text_color(theme.ink_muted).child(format!("{quip}…")))
            .into_any_element();
    }
    let star = div().w(px(12.)).flex_none().text_color(theme.accent).with_animation(
        "chat-twinkle",
        Animation::new(std::time::Duration::from_millis(1200)).repeat(),
        |d, t| d.child(TWINKLE[((t * TWINKLE.len() as f32) as usize).min(TWINKLE.len() - 1)]),
    );
    div()
        .id("chat-thinking")
        .debug_selector(|| "chat-thinking".into())
        .flex_none()
        .px(px(4.))
        .flex()
        .items_center()
        .gap(px(7.))
        .text_size(px(12.5))
        .child(star)
        .child(div().text_color(theme.ink_muted).child(format!("{quip}…")).with_animation(
            "chat-breathe",
            Animation::new(std::time::Duration::from_millis(1600)).repeat().with_easing(pulsating_between(0.45, 1.0)),
            |d, t| d.opacity(t),
        ))
        .into_any_element()
}

/// First prompts for an empty chat; `true` for those about the page, offered only with one.
const SUGGESTIONS: &[(&str, bool)] = &[("Summarize this page", true), ("What tabs do I have open?", false)];

/// The transcript is scrolled to (near) its end, so new entries should keep it there.
pub(super) fn at_bottom(s: &ScrollHandle) -> bool {
    -s.offset().y >= s.max_offset().y - px(24.)
}

/// The motion key of code block `n` of entry `i`.
pub(super) fn code_key(i: usize, n: usize) -> u64 {
    ((i as u64) << 16) | n as u64
}

/// `read_page` reads as "Read page".
pub(super) fn tool_label(name: &str) -> String {
    let s = name.replace('_', " ");
    let mut c = s.chars();
    c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

/// The mock's milky whites on the gradient; ASCII Chrome's navy boxes.
fn milk(theme: &Theme, a: f32) -> Hsla {
    if ascii() { theme.glass_strong } else { Hsla { a, ..gpui::white() } }
}

fn step(name: &'static str, label: String, detail: String, theme: &Theme) -> gpui::Div {
    let (mid, soft) = (ink_mid(theme), ink_soft(theme));
    div()
        .flex()
        .items_center()
        .gap(px(7.))
        .text_size(px(11.5))
        .child(icon(name, 12., soft))
        .child(div().flex_none().font_weight(gpui::FontWeight::MEDIUM).text_color(mid).child(label))
        .when(!detail.is_empty(), |d| d.child(div().min_w_0().truncate().text_color(soft).child(detail)))
}

impl<H: WebHost> Browser<H> {
    /// The Library's Chat section body (pen.dev "baa · Side Panel — Chat").
    pub(crate) fn render_agent_panel(&self, theme: &Theme, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = &self.agent.panel;
        let (focus, view) = (p.focus.clone()?, p.view.clone()?);
        let shown = self.follow(("chat-switcher", 0), p.switcher, cx);
        let header = self.chat_header(shown, theme, cx);
        let switcher = self.chat_switcher(shown, theme, cx);
        let ready = self.chat_field_shown();
        let entries = self.chat_entries(theme, cx);
        let empty = entries.is_empty() && !p.busy;
        let body = self.chat_body(entries, empty, theme, cx);
        let behind = !at_bottom(&p.scroll);
        let latest = self.follow(("chat-latest", 0), behind && !empty, cx);
        let transcript = div()
            .id("agent-transcript")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&p.scroll)
            // The jump to latest comes and goes with the scroll position.
            .on_scroll_wheel(cx.listener(|_, _, _, cx| cx.notify()))
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(Self::close_switcher))
            .pt(px(16.))
            .pb(px(12.))
            .text_size(px(12.5))
            .line_height(gpui::relative(1.5))
            .child(body);
        let transcript = if ready && !empty { self.with_menu(transcript, ("agent-transcript", 0), MenuKind::Chat(ChatMenu::Transcript), cx) } else { transcript };
        let jump = self.chat_jump(latest, theme, cx);
        let transcript = div().relative().flex_1().min_h_0().child(transcript).children(jump);
        let foot = ready.then(|| self.chat_foot(&focus, theme, window, cx));

        let panel = div()
            .id("agent-panel")
            .debug_selector(|| "agent-panel-body".into())
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .track_focus(&view)
            .on_key_down(cx.listener(Self::on_view_key))
            // A press anywhere in the panel leaves the keyboard with the field, as in a chat app.
            .capture_any_mouse_down(cx.listener(|this, _, window, cx| {
                if let Some(f) = this.agent.panel.focus.clone().filter(|_| this.chat_field_shown()) {
                    window.focus(&f, cx);
                    window.prevent_default();
                }
            }))
            .child(header)
            .child(transcript)
            .children(foot)
            .children(switcher);
        Some(input::wire(panel, &focus, true, window, cx, |b| Some(&mut b.agent.panel.field), Self::on_panel_key).into_any_element())
    }

    fn chat_header(&self, shown: f32, theme: &Theme, cx: &mut Context<Self>) -> gpui::Div {
        let p = &self.agent.panel;
        div()
            .flex_none()
            .relative()
            .mt(px(6.))
            .h(px(34.))
            .flex()
            .items_center()
            .justify_center()
            .child({
                let key = ("chat-title", 0);
                let (h, pr) = self.touch(key, true);
                let title = self
                    .pressable(key, Look::Raised, true, theme, cx)
                    .max_w(px(170.))
                    .h(px(29.))
                    .px(px(11.))
                    .gap(px(6.))
                    .rounded(r(9.))
                    // Lit while the switcher it opens shows.
                    .bg(lean(theme.glass_strong, theme.ink_muted, h.max(shown), pr))
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_switcher(cx)))
                    .child(div().min_w_0().truncate().text_size(px(14.)).font_weight(gpui::FontWeight::BOLD).child(title_of(&p.chat.transcript)))
                    .child(icon("chevron-down", 14., theme.ink_muted).with_transformation(gpui::Transformation::rotate(gpui::radians(std::f32::consts::PI * shown))));
                if p.picks().contains(&Pick::Current) { self.with_menu(title, key, MenuKind::Chat(ChatMenu::Chat(None)), cx) } else { title }
            })
            .child(
                div()
                    .absolute()
                    .right_0()
                    .flex()
                    .gap(px(2.))
                    .child(
                        self.tip(self.pressable(("agent-close", 0), Look::Icon("x"), true, theme, cx), "Close", Some(Box::new(crate::actions::ToggleLibrary)))
                            .on_click(cx.listener(|this, _, window, cx| this.close_library(window, cx))),
                    ),
            )
    }

    fn chat_switcher(&self, shown: f32, theme: &Theme, cx: &mut Context<Self>) -> Option<gpui::Stateful<gpui::Div>> {
        let p = &self.agent.panel;
        let soft = ink_soft(theme);
        let now = baa_model::now();
        (shown > 0.01).then(|| {
            let picks = p.picks();
            let rows = picks.iter().enumerate().map(|(n, pick)| {
                let (key, chat) = match *pick {
                    Pick::Current => (("chat-row", 0), Some(&p.chat)),
                    Pick::Chat(i) => (("chat-row", i as u64 + 1), p.chats.get(i)),
                    Pick::New => (("chat-new", 0), None),
                };
                let sel = self.follow(("chat-pick", n as u64), p.switcher && p.pick == n, cx);
                let row = self.pressable(key, Look::Row(sel), true, theme, cx).px(px(8.)).py(px(6.)).gap(px(10.));
                let pick = *pick;
                let row = row.on_click(cx.listener(move |this, _, _, cx| {
                    this.agent.panel.pick = n;
                    this.take_pick(cx);
                }));
                let row = match pick {
                    Pick::Current => self.with_menu(row, key, MenuKind::Chat(ChatMenu::Chat(None)), cx),
                    Pick::Chat(i) => self.with_menu(row, key, MenuKind::Chat(ChatMenu::Chat(Some(i))), cx),
                    Pick::New => row,
                };
                let Some(c) = chat else {
                    return row
                        .child(icon("plus", 15., theme.ink))
                        .child(div().flex_1().text_size(px(12.5)).font_weight(gpui::FontWeight::SEMIBOLD).child("New chat"))
                        .child(div().text_size(px(10.5)).text_color(soft).child("⌘N"));
                };
                let current = pick == Pick::Current;
                let meta = meta(now, c.at, &c.host);
                row.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(1.))
                        .child(
                            div()
                                .truncate()
                                .text_size(px(12.5))
                                .font_weight(if current { gpui::FontWeight::SEMIBOLD } else { gpui::FontWeight::MEDIUM })
                                .child(title_of(&c.transcript)),
                        )
                        .when(!meta.is_empty(), |d| d.child(div().truncate().text_size(px(10.5)).text_color(soft).child(meta))),
                )
                .when(current, |d| d.child(icon("check", 14., theme.ink)))
            });
            let mut rows: Vec<_> = rows.collect();
            let new_row = rows.pop();
            raised(div().id("chat-switcher").absolute().top(px(46. - 6. * (1. - shown))).left_0().right_0().py(px(7.)).flex().flex_col().rounded(r(14.)), theme)
                .opacity(shown)
                .shadow(vec![shadow(Hsla { a: 0.12, ..theme.ink }, 8., 28.)])
                .occlude()
                .child(
                    div()
                        .px(px(14.))
                        .pt(px(6.))
                        .pb(px(7.))
                        .text_size(px(9.5))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(soft)
                        .child("RECENT CHATS"),
                )
                .when(rows.is_empty(), |d| {
                    d.child(div().px(px(14.)).py(px(7.)).text_size(px(12.5)).text_color(theme.ink_muted).child("No other chats yet"))
                })
                .child(div().px(px(6.)).flex().flex_col().children(rows))
                .child(div().my(px(6.)).h(px(1.)).bg(theme.divider))
                .child(div().px(px(6.)).children(new_row))
        })
    }

    fn chat_entries(&self, theme: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = &self.agent.panel;
        let soft = ink_soft(theme);
        p
            .chat
            .transcript
            .iter()
            .enumerate()
            .filter_map(|(i, e)| {
                let group = SharedString::from(format!("chat-entry-{i}"));
                let copy_key = ("chat-copy", i as u64);
                let row = div().id(("agent-entry", i)).flex_none().group(group.clone());
                let row = match e {
                    Entry::User(t) => row.flex().justify_end().items_center().gap(px(4.)).child(self.hover_copy_button(copy_key, t.clone(), &group, theme, cx)).child(
                        div()
                            .debug_selector(|| "chat-user".into())
                            .max_w(gpui::relative(0.8))
                            .px(px(13.))
                            .py(px(10.))
                            .rounded_tl(r(14.))
                            .rounded_tr(r(14.))
                            .rounded_bl(r(14.))
                            .rounded_br(r(4.))
                            .bg(milk(theme, 0.56))
                            .text_color(theme.ink)
                            .child(SharedString::from(t.clone())),
                    ),
                    Entry::Assistant(t) => {
                        let mut dress = |n: usize, code: &str, el: gpui::Div| {
                            let key = ("chat-code", code_key(i, n));
                            let cg = SharedString::from(format!("chat-code-{i}-{n}"));
                            let copy = self.hover_copy_button(key, code.to_string(), &cg, theme, cx).absolute().top(px(3.)).right(px(3.));
                            let el = el.id(key).relative().group(cg).pr(px(28.)).child(copy);
                            self.with_menu(el, key, MenuKind::Chat(ChatMenu::Code(i, n)), cx).into_any_element()
                        };
                        let body = markdown::render(&t.blocks, theme, &mut dress);
                        row.debug_selector(|| "chat-reply".into())
                            .px(px(4.))
                            .flex()
                            .flex_col()
                            .text_color(theme.ink)
                            .child(body)
                            .child(div().mt(px(2.)).mb(px(-8.)).flex().child(self.hover_copy_button(copy_key, t.text.clone(), &group, theme, cx)))
                    }
                    // Claude.ai and ChatGPT show reasoning as a quiet, indented aside, not as the answer.
                    Entry::Thinking(t) => {
                        let open = p.open_thoughts.contains(&i);
                        let key = ("chat-thought", i as u64);
                        let (h, _) = self.touch(key, true);
                        let head = div()
                            .id(key)
                            .debug_selector(move || format!("chat-thought-{i}"))
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .child(step("sparkles", "Thinking".into(), String::new(), theme))
                            .child(icon(if open { "chevron-up" } else { "chevron-down" }, 12., mix(soft, theme.ink, h)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let o = &mut this.agent.panel.open_thoughts;
                                if !o.remove(&i) {
                                    o.insert(i);
                                }
                                cx.notify();
                            }));
                        row.px(px(4.)).flex().flex_col().gap(px(4.)).child(self.wire(head, key, true, cx)).child(
                            div()
                                .ml(px(5.))
                                .pl(px(12.))
                                .border_l_1()
                                .border_color(fade(theme.ink, 0.15))
                                .text_size(px(11.5))
                                .text_color(soft)
                                .when(!open, |d| d.line_clamp(4))
                                .child(SharedString::from(t.clone())),
                        )
                    }
                    Entry::ToolUse { name, summary } => {
                        let row = row.px(px(4.)).child(step("terminal", tool_label(name), summary.clone(), theme));
                        if summary.is_empty() { row } else { self.tip(row, summary.clone(), None) }
                    }
                    Entry::Notice(t) => row
                        .px(px(4.))
                        .flex()
                        .gap(px(7.))
                        .text_color(theme.ink)
                        .child(div().flex_none().pt(px(2.)).child(icon("triangle-alert", 13., crate::theme::surface::warn().into())))
                        .child(div().min_w_0().child(SharedString::from(t.clone()))),
                    Entry::Done => return None,
                };
                let row = self.with_menu(row, ("chat-entry", i as u64), MenuKind::Chat(ChatMenu::Entry(i)), cx);
                Some(drop_in(row, gpui::ElementId::NamedInteger(format!("chat-in-{}", p.chat.id).into(), i as u64)).into_any_element())
            })
            .collect()
    }

    fn chat_body(&self, entries: Vec<AnyElement>, empty: bool, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let p = &self.agent.panel;
        if !self.settings.claude.enabled {
            let open = self.pressable(("agent-open-settings", 0), Look::Quiet, true, theme, cx).child("Open Settings");
            view_state(State::Empty("sparkles"), "Claude is off", Some(open.on_click(cx.listener(|this, _, _, cx| this.open_settings_at(Some(Tab::Claude), None, cx))).into_any_element()), theme)
                .size_full()
                .into_any_element()
        } else if p.not_found {
            let install = div()
                .max_w_full()
                .pl(px(10.))
                .pr(px(2.))
                .py(px(2.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(r(7.))
                .bg(fade(theme.ink, 0.06))
                .child(div().min_w_0().truncate().text_size(px(11.)).font_family("Menlo").text_color(theme.ink).child(INSTALL))
                .child(self.copy_button(("chat-install", 0), INSTALL.into(), theme, cx));
            let choose = self.pressable(("agent-open-settings", 0), Look::Quiet, true, theme, cx).child("Choose Path in Settings");
            let action = div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(10.))
                .child(install)
                .child(choose.on_click(cx.listener(|this, _, _, cx| this.open_settings_at(Some(Tab::Claude), None, cx))));
            view_state(State::Error, "Install Claude Code in Terminal, then send again", Some(action.into_any_element()), theme).size_full().into_any_element()
        } else if empty {
            let has_page = !self.chat_context().is_empty();
            let suggestions = div().flex().flex_col().items_center().gap(px(6.)).children(
                SUGGESTIONS.iter().enumerate().filter(|(_, s)| has_page || !s.1).map(|(n, (text, _))| {
                    self.pressable(("chat-suggestion", n as u64), Look::Chip(false), true, theme, cx).child(*text).on_click(cx.listener(move |this, _, _, cx| {
                        this.agent.panel.field = TextField { text: (*text).into(), ..Default::default() };
                        this.send_agent_message(cx);
                    }))
                }),
            );
            view_state(State::Empty("sparkles"), "Ask about this page, your tabs or anything else", Some(suggestions.into_any_element()), theme)
                .size_full()
                .into_any_element()
        } else {
            div().flex().flex_col().gap(px(14.)).children(entries).when(p.busy, |d| d.child(thinking(p.quip, cx.reduce_motion(), theme))).into_any_element()
        }
    }

    fn chat_jump(&self, latest: f32, theme: &Theme, cx: &mut Context<Self>) -> Option<gpui::Div> {
        (latest > 0.01).then(|| {
            let key = ("chat-latest", 0);
            let el = self.pressable(key, Look::Raised, true, theme, cx).size(px(28.)).rounded(r(14.)).opacity(latest).child(icon("arrow-down", 14., theme.ink));
            let el = self.tip(el, "Jump to latest", None).on_click(cx.listener(|this, _, _, cx| {
                this.agent.panel.scroll.scroll_to_bottom();
                cx.notify();
            }));
            div().absolute().bottom(px(8. + 6. * (1. - latest))).left_0().right_0().flex().justify_center().child(el)
        })
    }

    fn chat_foot(&self, focus: &FocusHandle, theme: &Theme, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        let p = &self.agent.panel;
        let (mid, soft) = (ink_mid(theme), ink_soft(theme));
        let foot = div()
            .flex_none()
            .pt(px(9.))
            .border_t_1()
            .border_color(theme.divider)
            .flex()
            .flex_col()
            .gap(px(9.))
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(Self::close_switcher));
        let active = self.active_tab();
        let chips = self
            .chat_context()
            .into_iter()
            .filter_map(|id| {
                let tab = self.session.tab(id)?;
                let fav = tab
                    .favicon
                    .as_ref()
                    .and_then(|f| self.favicons.get(f).cloned())
                    .map(|image| gpui::img(image).size(px(11.)).rounded(r(3.)).into_any_element())
                    .unwrap_or_else(|| icon("globe", 11., theme.ink_muted).into_any_element());
                let host = host_of(&tab.url);
                let key = ("chat-context", id.0);
                let (h, pr) = self.touch(key, true);
                let x = self.pressable(("chat-context-x", id.0), Look::Close(true), true, theme, cx).on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.remove_chat_context(id, cx);
                }));
                let x = self.tip(x, "Remove", None);
                let chip = div()
                    .id(key)
                    .debug_selector(move || format!("chat-context-{}", id.0))
                    .flex_none()
                    .max_w(px(170.))
                    .h(px(21.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .rounded(r(7.))
                    .bg(lean(milk(theme, 0.54), theme.ink_muted, h, pr))
                    .child(fav)
                    .child(cut_left(div().min_w_0().text_size(px(11.)).font_weight(gpui::FontWeight::MEDIUM).text_color(mid)).child(
                        if host.is_empty() { SharedString::from(tab_title(tab).to_string()) } else { host.into() },
                    ))
                    .child(x)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if Some(id) != active {
                            this.activate_tab(id, window, cx);
                        }
                    }));
                let chip = self.tip(self.wire(chip, key, true, cx), tab_title(tab).to_string(), None);
                Some(self.with_menu(chip, key, MenuKind::Chat(ChatMenu::Chip(id)), cx))
            })
            .collect::<Vec<_>>();
        let add_key = ("chat-add-context", 0);
        let (add_h, add_p) = self.touch(add_key, true);
        let add = div()
            .id(add_key)
            .debug_selector(|| "chat-add-context-0".into())
            .flex_none()
            .h(px(21.))
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(4.))
            .rounded(r(7.))
            .bg(lean(theme.glass, theme.ink_muted, add_h, add_p))
            .text_size(px(11.))
            .text_color(mix(theme.ink_muted, theme.ink, add_h))
            .on_click(cx.listener(move |this, e: &gpui::ClickEvent, window, cx| {
                this.open_menu_for(add_key, MenuKind::ChatContext, e.position(), window, cx)
            }))
            .child(icon("plus", 10., theme.ink_muted))
            .child("Add context");
        let add = self.wire(add, add_key, true, cx);
        let sendable = !p.field.text.trim().is_empty() && !p.busy;
        let login = p.not_logged_in.then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(7.))
                .text_size(px(12.))
                .text_color(theme.ink)
                .child(icon("triangle-alert", 13., crate::theme::surface::warn().into()))
                .child(div().flex_1().min_w_0().child("Run claude once in Terminal to log in, then send again"))
                .child(self.copy_button(("chat-login", 0), "claude".into(), theme, cx))
        });
        let send = if p.busy {
            let stop_key = ("agent-stop", 0_u64);
            let (h, pr) = self.touch(stop_key, true);
            // Send's size, so the swap does not move the field.
            let el = div()
                .id(stop_key)
                .debug_selector(|| "agent-stop-0".into())
                .flex_none()
                .size(px(24.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(r(6.))
                .bg(mix(theme.ink, theme.ink_muted, 0.3 * h + 0.2 * pr))
                .on_click(cx.listener(|this, _, _, cx| this.stop_agent(cx)))
                .child(icon("square", 10., theme.glass_strong));
            self.tip(self.wire(el, stop_key, true, cx), "Stop", None)
        } else {
            self.tip(self.pressable(("agent-send", 0), Look::Icon("arrow-up"), sendable, theme, cx), "Send", None)
                .on_click(cx.listener(|this, _, _, cx| this.send_agent_message(cx)))
        };
        foot.children(login).child(div().flex().flex_wrap().gap(px(6.)).children(chips).child(add)).child(
            div()
                .min_h(px(38.))
                .py(px(7.))
                .px(px(11.))
                .flex()
                // A grown field keeps send at its last line.
                .items_end()
                .gap(px(8.))
                .rounded(r(11.))
                .border_1()
                .border_color(if ascii() { theme.accent } else { Hsla { a: 0.77, ..gpui::white() } })
                .bg(milk(theme, 0.68))
                .text_size(px(12.5))
                .child(
                    div()
                        .id("chat-field")
                        .debug_selector(|| "chat-field".into())
                        .track_focus(focus)
                        .on_key_down(cx.listener(Self::on_panel_key))
                        .flex_1()
                        .min_w_0()
                        .min_h(px(24.))
                        .max_h(px(FIELD_MAX_H))
                        .flex()
                        .overflow_y_scroll()
                        .track_scroll(&p.field_scroll)
                        .child(p.field.render_wrapped(p.field_focused(window), "Ask baa…", theme.ink, soft, Hsla { a: 0.25, ..theme.accent })),
                )
                .child(send),
        )
    }
}
