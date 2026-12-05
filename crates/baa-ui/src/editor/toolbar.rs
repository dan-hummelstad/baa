//! The command table drawn per skin: ASCII draws Outlook's ribbon (Message, Insert, Format
//! Text), Arc draws pills in groups and moves what does not fit into the "…" menu.

use baa_web::WebHost;
use gpui::{canvas, div, prelude::*, px, AnyElement, ClickEvent, Context, Div, Hsla, Pixels, Stateful, Window};

use super::{
    commands::{command, Cmd, Run, ALIGNS, STYLES},
    menus::font_name,
    Editor, EditorMenu,
};
use crate::{
    actions::Format,
    browser::{Browser, MenuKind},
    controls::Look,
    icons::icon,
    motion::Key,
    theme::{ascii, fade, surface, Theme},
};

use Cmd::*;

pub(crate) fn key(cmd: Cmd) -> Key {
    ("editor-cmd", cmd as u64)
}

const ARC: &[&[Cmd]] = &[
    &[Undo, Redo],
    &[Style],
    &[Font, Size],
    &[Bold, Italic, Underline, Strike],
    &[Color, Highlight],
    &[Bullets, Numbers, Outdent, Indent],
    &[Align],
    &[Link, Picture, Table],
];

const RIBBON: &[(&str, &[&[Cmd]])] = &[
    ("Message", &[&[Undo, Redo, PastePlain], &[Font, Size], &[Bold, Italic, Underline], &[Color, Highlight], &[Bullets, Numbers], &[Style], &[Link, Picture]]),
    ("Insert", &[&[Picture, Table, Link], &[Rule, Quote], &[Emoji, Date]]),
    (
        "Format Text",
        &[
            &[Font, Size, Grow, Shrink],
            &[Bold, Italic, Underline, Strike, Sub, Sup],
            &[Color, Highlight, Clear, Case, Painter],
            &[Style],
            &[Bullets, Numbers, Outdent, Indent],
            &[Left, Center, Right, Justify],
            &[Spacing, Ltr, Rtl],
        ],
    ),
];

const GAP: f32 = 12.;

/// The Arc pill's width, to know what fits before it is drawn.
fn width(cmd: Cmd) -> f32 {
    match cmd {
        Style => 104.,
        Font => 118.,
        Size => 52.,
        Color | Highlight | Align => 40.,
        _ => 26.,
    }
}

/// The Arc groups that fit in `room`, in order; the rest are in the "…" menu.
fn fitting(room: Pixels) -> usize {
    if room <= px(0.) {
        return ARC.len();
    }
    let mut used = 0.;
    ARC.iter().take_while(|group| {
        used += group.iter().map(|c| width(*c)).sum::<f32>() + GAP;
        px(used) <= room
    })
    .count()
}

fn hex(color: &str) -> Option<Hsla> {
    let n = u32::from_str_radix(color.strip_prefix('#')?, 16).ok()?;
    Some(gpui::rgb(n).into())
}

impl<H: WebHost> Browser<H> {
    fn picker_text(&self, e: &Editor<H>, cmd: Cmd) -> String {
        let s = &e.state;
        match cmd {
            Style => STYLES.iter().map(|c| command(*c)).find(|c| s.has(c.on)).map_or("Normal", |c| c.label).to_owned(),
            Font => font_name(s).to_owned(),
            Size => s.size.map(|pt| format!("{pt}")).unwrap_or_default(),
            _ => command(cmd).glyph.to_owned(),
        }
    }

    fn command_button(&self, e: &Editor<H>, cmd: Cmd, paper: &Theme, cx: &mut Context<Self>) -> Stateful<Div> {
        let (id, c) = (e.id, command(cmd));
        let s = &e.state;
        let enabled = match cmd {
            Undo => s.undo || !s.ready,
            Redo => s.redo || !s.ready,
            _ => true,
        };
        let on = s.has(c.on);
        let ink: Hsla = surface::icon().into();
        let el = match cmd {
            Font | Size | Style if !ascii() => {
                let w = width(cmd);
                self.pressable(key(cmd), Look::Quiet, enabled, paper, cx)
                    .w(px(w - 4.))
                    .justify_between()
                    .child(div().min_w_0().truncate().child(self.picker_text(e, cmd)))
                    .child(icon("chevron-down", 11., ink))
            }
            Color | Highlight if !ascii() => {
                let swatch = hex(if cmd == Color { &s.color } else { &s.highlight }).unwrap_or(if cmd == Color { ink } else { gpui::transparent_black() });
                self.pressable(key(cmd), Look::Quiet, enabled, paper, cx)
                    .px(px(6.))
                    .child(div().flex().flex_col().items_center().child(icon(c.icon, 13., ink)).child(div().w(px(14.)).h(px(3.)).bg(swatch)))
                    .child(icon("chevron-down", 10., ink))
            }
            Align if !ascii() => {
                let current = ALIGNS.iter().map(|a| command(*a)).find(|a| s.has(a.on)).unwrap_or(command(Left));
                self.pressable(key(cmd), Look::Quiet, enabled, paper, cx).px(px(6.)).child(icon(current.icon, 14., ink)).child(icon("chevron-down", 10., ink))
            }
            _ if ascii() => {
                let text = if matches!(cmd, Font | Size | Style) { format!("{} ▾", self.picker_text(e, cmd)) } else { c.glyph.to_owned() };
                self.pressable(key(cmd), Look::Quiet, enabled, paper, cx).child(text).when(matches!(c.run, Run::Menu(_)) && !matches!(cmd, Font | Size | Style), |d| d.child("▾"))
            }
            _ => self.pressable(key(cmd), Look::Icon(c.icon), enabled, paper, cx),
        };
        let el = el
            .when(on, |d| d.bg(fade(paper.accent, 0.18)).text_color(paper.accent).child(div().debug_selector(move || format!("editor-lit-{}", cmd as u64))))
            .when(cmd == Bold && ascii(), |d| d.font_weight(gpui::FontWeight::BOLD))
            .when(cmd == Italic && ascii(), |d| d.italic())
            .when(cmd == Underline && ascii(), |d| d.underline())
            .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| this.editor_command(id, cmd, Some(ev.position()), window, cx)));
        self.tip(el, c.label.trim_end_matches('…'), Some(Box::new(Format(cmd))))
    }

    fn group(&self, e: &Editor<H>, cmds: &[Cmd], paper: &Theme, cx: &mut Context<Self>) -> Div {
        div().flex().flex_none().items_center().gap(px(2.)).children(cmds.iter().map(|c| self.command_button(e, *c, paper, cx)))
    }

    fn ribbon_tabs(&self, e: &Editor<H>, paper: &Theme, cx: &mut Context<Self>) -> Div {
        let id = e.id;
        div().flex().items_center().gap(px(14.)).px(px(16.)).pt(px(6.)).children(RIBBON.iter().enumerate().map(|(i, (name, _))| {
            let on = e.ribbon == i;
            self.pressable(("editor-ribbon", i as u64), Look::Text, true, paper, cx)
                .when(on, |d| d.underline())
                .text_color(if on { paper.accent } else { surface::muted().into() })
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(e) = this.editor_mut(id) {
                        e.ribbon = i;
                    }
                    cx.notify();
                }))
                .child(name.to_uppercase())
        }))
    }

    /// The toolbar, with the bar or strip for the caret's link, picture or table under it.
    /// `trailing` is the owner's own control at its end (mail's Attach).
    pub(crate) fn render_editor_toolbar(&self, e: &Editor<H>, trailing: Option<AnyElement>, paper: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let id = e.id;
        let groups: Vec<&[Cmd]> = if ascii() { RIBBON[e.ribbon.min(RIBBON.len() - 1)].1.to_vec() } else { ARC[..fitting(e.toolbar_width.get() - px(if trailing.is_some() { 110. } else { 0. }))].to_vec() };
        let more = (!ascii()).then(|| {
            let key = ("editor-more", 0);
            let el = self.pressable(key, Look::Icon("ellipsis"), true, paper, cx).on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                this.open_menu_for(key, MenuKind::Editor(id, EditorMenu::More), ev.position(), window, cx)
            }));
            self.tip(el, "More Formatting and Insert", None)
        });
        let width = e.toolbar_width.clone();
        let row = div()
            .id("editor-toolbar")
            .debug_selector(|| "editor-toolbar".into())
            .relative()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(GAP))
            .px(px(16.))
            .py(px(6.))
            .border_b_1()
            .border_color(surface::line())
            .text_size(px(12.))
            .child(canvas(move |b, _, _| width.set(b.size.width), |_, _, _, _| {}).absolute().size_full())
            .children(groups.into_iter().map(|g| self.group(e, g, paper, cx)))
            .children(more)
            .child(div().flex_1())
            .children(trailing);
        let row = self.with_menu(row, ("editor-more", 0), MenuKind::Editor(id, EditorMenu::More), cx);
        div()
            .when(ascii(), |d| d.child(self.ribbon_tabs(e, paper, cx)))
            .child(row)
            .children(self.render_under_toolbar(id, paper, window, cx))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narrow_rows_keep_the_first_groups() {
        assert_eq!(fitting(px(0.)), ARC.len(), "not measured yet: everything");
        assert_eq!(fitting(px(10_000.)), ARC.len());
        assert_eq!(fitting(px(70.)), 1);
        assert!(fitting(px(400.)) < ARC.len());
    }
}
