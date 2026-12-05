//! The editor's native menus: its pickers, the "…" menu, and the link, picture and table
//! controls' menus.

use baa_web::WebHost;
use serde_json::{json, Value};

use super::{
    bars::BarKind,
    commands::{command, Cmd, Pick, Run, COLORS, FONTS, HIGHLIGHTS, SIZES},
    EditorId, Selection,
};
use crate::browser::{menus::MenuEntry, Browser};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum EditorMenu {
    Pick(Cmd),
    More,
    Link,
    Picture,
    Table,
}

/// The "…" menu's sections, as Outlook's ribbon names them.
const MORE: &[(&str, &[Cmd])] = &[
    ("Insert", &[Cmd::Picture, Cmd::Table, Cmd::Link, Cmd::Rule, Cmd::Quote, Cmd::Emoji, Cmd::Date]),
    (
        "Format Text",
        &[Cmd::Font, Cmd::Size, Cmd::Grow, Cmd::Shrink, Cmd::Bold, Cmd::Italic, Cmd::Underline, Cmd::Strike, Cmd::Sub, Cmd::Sup, Cmd::Color, Cmd::Highlight, Cmd::Case, Cmd::Clear, Cmd::Painter],
    ),
    ("Paragraph", &[Cmd::Style, Cmd::Bullets, Cmd::Numbers, Cmd::Outdent, Cmd::Indent, Cmd::Align, Cmd::Spacing, Cmd::Ltr, Cmd::Rtl]),
    ("Edit", &[Cmd::Undo, Cmd::Redo, Cmd::PastePlain]),
];

const WIDTHS: &[(&str, &str)] = &[("Small", "small"), ("Medium", "medium"), ("Original Size", "original"), ("Fit to Window", "fit")];
const PIXELS: &[u32] = &[100, 200, 320, 480, 640];
const POSITIONS: &[(&str, &str)] = &[("In Line with Text", "inline"), ("Left", "left"), ("Centre", "center"), ("Right", "right")];

/// A command as a menu row: a picker becomes a submenu of its choices.
fn entry<H: WebHost>(id: EditorId, cmd: Cmd, state: &Selection) -> MenuEntry<H> {
    let c = command(cmd);
    match c.run {
        Run::Menu(pick) => MenuEntry::Submenu(c.label.trim_end_matches('…').into(), pick_entries(id, pick, state)),
        _ => MenuEntry::check(c.label, state.has(c.on), move |this, window, cx| this.editor_command(id, cmd, None, window, cx)),
    }
}

fn call<H: WebHost>(id: EditorId, label: impl Into<String>, checked: bool, name: &'static str, args: Vec<Value>) -> MenuEntry<H> {
    MenuEntry::check(label, checked, move |this, window, cx| this.editor_call(id, name, &args, window, cx))
}

fn colors<H: WebHost>(id: EditorId, list: &[(&str, Option<&str>)], current: &str, name: &'static str) -> Vec<MenuEntry<H>> {
    list.iter().map(|(label, hex)| call(id, *label, hex.unwrap_or("") == current, name, vec![json!(hex)])).collect()
}

fn pick_entries<H: WebHost>(id: EditorId, pick: Pick, state: &Selection) -> Vec<MenuEntry<H>> {
    match pick {
        Pick::Of(cmds) => cmds.iter().map(|c| entry(id, *c, state)).collect(),
        Pick::Font => FONTS.iter().map(|(name, stack)| call(id, *name, font_name(state) == *name, "font", vec![json!(stack)])).collect(),
        Pick::Size => SIZES.iter().map(|pt| call(id, pt.to_string(), state.size == Some(*pt as f64), "size", vec![json!(pt)])).collect(),
        Pick::Color => colors(id, COLORS, &state.color, "color"),
        Pick::Highlight => colors(id, HIGHLIGHTS, &state.highlight, "highlight"),
        Pick::Table => (1..=8)
            .map(|rows| {
                let cols = (1..=8).map(|cols| call(id, format!("{rows} × {cols}"), false, "table", vec![json!(rows), json!(cols)])).collect();
                MenuEntry::Submenu(if rows == 1 { "1 Row".into() } else { format!("{rows} Rows") }, cols)
            })
            .collect(),
        Pick::Date => date_choices(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())).into_iter().map(|text| call(id, text.clone(), false, "insertText", vec![json!(text)])).collect(),
    }
}

/// The font as the toolbar names it: one of `FONTS`, the page's own name for another, or
/// "Default" for the body's.
pub(crate) fn font_name(state: &Selection) -> &str {
    let first = state.font.trim_matches(['"', '\'']);
    match FONTS[1..].iter().find(|(name, _)| name.eq_ignore_ascii_case(first)) {
        Some((name, _)) => name,
        // The page says "" for the owner's own body font.
        None if first.is_empty() => "Default",
        None => first,
    }
}

/// Today in a few common forms, in local time.
fn date_choices(now: u64) -> Vec<String> {
    const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    let t = now as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: both pointers are to locals that outlive the call.
    unsafe { libc::localtime_r(&t, &mut tm) };
    let (day, month, year) = (tm.tm_mday, MONTHS[tm.tm_mon.clamp(0, 11) as usize], 1900 + tm.tm_year);
    let weekday = DAYS[tm.tm_wday.clamp(0, 6) as usize];
    let time = format!("{:02}:{:02}", tm.tm_hour, tm.tm_min);
    vec![
        format!("{day} {month} {year}"),
        format!("{weekday}, {day} {month} {year}"),
        format!("{year}-{:02}-{day:02}", tm.tm_mon + 1),
        time.clone(),
        format!("{day} {month} {year}, {time}"),
    ]
}

impl<H: WebHost> Browser<H> {
    pub(crate) fn editor_menu(&self, id: EditorId, menu: EditorMenu) -> Vec<MenuEntry<H>> {
        let Some(e) = self.editor(id) else { return Vec::new() };
        let state = &e.state;
        match menu {
            EditorMenu::Pick(cmd) => match command(cmd).run {
                Run::Menu(pick) => pick_entries(id, pick, state),
                _ => vec![entry(id, cmd, state)],
            },
            EditorMenu::More => MORE.iter().map(|(label, cmds)| MenuEntry::Submenu((*label).into(), cmds.iter().map(|c| entry(id, *c, state)).collect())).collect(),
            EditorMenu::Link => {
                let href = state.link.as_ref().map(|l| l.href.clone()).unwrap_or_default();
                vec![
                    MenuEntry::item("Edit Link…", move |this, window, cx| this.open_editor_bar(id, BarKind::Link, window, cx)),
                    MenuEntry::copy(if href.starts_with("mailto:") { "Copy Email Address" } else { "Copy Link" }, href.trim_start_matches("mailto:").to_owned()),
                    MenuEntry::Separator,
                    call(id, "Remove Link", false, "unlink", vec![]),
                ]
            }
            EditorMenu::Picture => {
                let image = state.image.clone().unwrap_or_default();
                let mut sizes: Vec<MenuEntry<H>> = WIDTHS.iter().map(|(label, w)| call(id, *label, false, "image", vec![json!("width"), json!(w)])).collect();
                sizes.push(MenuEntry::Separator);
                sizes.extend(PIXELS.iter().map(|px| call(id, format!("{px} px Wide"), image.width == Some(*px as f64), "image", vec![json!("width"), json!(px)])));
                let positions = POSITIONS.iter().map(|(label, a)| call(id, *label, image.align == *a || (image.align.is_empty() && *a == "inline"), "image", vec![json!("align"), json!(a)])).collect();
                vec![
                    MenuEntry::Submenu("Size".into(), sizes),
                    MenuEntry::Submenu("Position".into(), positions),
                    MenuEntry::item("Alt Text…", move |this, window, cx| this.open_editor_bar(id, BarKind::Alt, window, cx)),
                    MenuEntry::Separator,
                    call(id, "Remove Picture", false, "image", vec![json!("remove"), json!(null)]),
                ]
            }
            EditorMenu::Table => {
                let table = state.table.clone().unwrap_or_default();
                let op = |label: &str, op: &str, on: bool| call(id, label, on, "tableOp", vec![json!(op)]);
                vec![
                    MenuEntry::Submenu(
                        "Insert".into(),
                        vec![op("Row Above", "rowAbove", false), op("Row Below", "rowBelow", false), op("Column Left", "colLeft", false), op("Column Right", "colRight", false)],
                    ),
                    MenuEntry::Submenu("Delete".into(), vec![op("Row", "delRow", false), op("Column", "delCol", false), op("Table", "delTable", false)]),
                    MenuEntry::Separator,
                    op("Header Row", "header", table.header),
                    op("Borders", "borders", table.borders),
                    MenuEntry::Submenu("Cell Colour".into(), colors(id, HIGHLIGHTS, "", "cellColor")),
                ]
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::commands::COMMANDS;

    #[test]
    fn every_command_is_reachable_from_the_more_menu() {
        let listed: Vec<Cmd> = MORE.iter().flat_map(|(_, cmds)| cmds.iter().copied()).collect();
        let in_pickers: Vec<Cmd> = COMMANDS
            .iter()
            .filter_map(|c| match c.run {
                Run::Menu(Pick::Of(cmds)) => Some(cmds),
                _ => None,
            })
            .flatten()
            .copied()
            .collect();
        for c in COMMANDS {
            assert!(listed.contains(&c.cmd) || in_pickers.contains(&c.cmd), "{:?} is in no menu", c.cmd);
        }
    }

    #[test]
    fn the_date_is_local_and_complete() {
        let dates = date_choices(1_765_000_000);
        assert_eq!(dates.len(), 5);
        assert!(dates[0].ends_with(" 2025") && dates[2].starts_with("2025-12-"), "{dates:?}");
    }
}
