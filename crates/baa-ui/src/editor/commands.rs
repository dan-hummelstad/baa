//! The one command table: the toolbar, the menus, the keymap's `baa::Format` actions and the
//! tooltips all read a command from here. Its keys live in the keymap (`keymaps/macos.json`,
//! context `RichText`), and a tooltip asks the keymap for them, so they are written once too.

use serde::Deserialize;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize, gpui::private::schemars::JsonSchema)]
#[schemars(crate = "gpui::private::schemars")]
#[serde(rename_all = "snake_case")]
pub enum Cmd {
    Undo,
    Redo,
    PastePlain,
    Bold,
    Italic,
    Underline,
    Strike,
    Sub,
    Sup,
    Grow,
    Shrink,
    Clear,
    Painter,
    Font,
    Size,
    Color,
    Highlight,
    Case,
    Lower,
    Upper,
    Words,
    Sentence,
    Style,
    Normal,
    H1,
    H2,
    H3,
    Title,
    Subtitle,
    Quote,
    Code,
    Bullets,
    Numbers,
    Outdent,
    Indent,
    Align,
    Left,
    Center,
    Right,
    Justify,
    Spacing,
    Line1,
    Line115,
    Line15,
    Line2,
    Space0,
    Space6,
    Space12,
    Ltr,
    Rtl,
    Link,
    Picture,
    Table,
    Rule,
    Emoji,
    Date,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Arg {
    None,
    Str(&'static str),
    Num(i32),
}

/// A picker: a native menu, since nothing GPUI draws can float over the page.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Pick {
    Of(&'static [Cmd]),
    Font,
    Size,
    Color,
    Highlight,
    Table,
    Date,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Run {
    /// `baaEd.<name>(arg)` in the page (`editor.js`).
    Js(&'static str, Arg),
    Menu(Pick),
    Link,
    Picture,
    PastePlain,
    Emoji,
}

pub(crate) struct Command {
    pub(crate) cmd: Cmd,
    pub(crate) label: &'static str,
    /// A Lucide icon for the Arc skin; "" draws `glyph` instead.
    pub(crate) icon: &'static str,
    /// The ASCII skin's text.
    pub(crate) glyph: &'static str,
    pub(crate) run: Run,
    /// The key in the page's state that lights it ("" for none): see `state()` in `editor.js`.
    pub(crate) on: &'static str,
}

const fn c(cmd: Cmd, label: &'static str, icon: &'static str, glyph: &'static str, run: Run, on: &'static str) -> Command {
    Command { cmd, label, icon, glyph, run, on }
}

const fn exec(name: &'static str) -> Run {
    Run::Js("exec", Arg::Str(name))
}

const fn block(style: &'static str) -> Run {
    Run::Js("block", Arg::Str(style))
}

pub(crate) const STYLES: &[Cmd] = &[Cmd::Normal, Cmd::H1, Cmd::H2, Cmd::H3, Cmd::Title, Cmd::Subtitle, Cmd::Quote, Cmd::Code];
pub(crate) const ALIGNS: &[Cmd] = &[Cmd::Left, Cmd::Center, Cmd::Right, Cmd::Justify];
const CASES: &[Cmd] = &[Cmd::Sentence, Cmd::Lower, Cmd::Upper, Cmd::Words];
const SPACINGS: &[Cmd] = &[Cmd::Line1, Cmd::Line115, Cmd::Line15, Cmd::Line2, Cmd::Space0, Cmd::Space6, Cmd::Space12];

#[rustfmt::skip]
pub(crate) const COMMANDS: &[Command] = &[
    c(Cmd::Undo, "Undo", "undo-2", "↶", exec("undo"), ""),
    c(Cmd::Redo, "Redo", "redo-2", "↷", exec("redo"), ""),
    c(Cmd::PastePlain, "Paste and Match Style", "clipboard-paste", "Paste", Run::PastePlain, ""),
    c(Cmd::Bold, "Bold", "bold", "B", exec("bold"), "bold"),
    c(Cmd::Italic, "Italic", "italic", "I", exec("italic"), "italic"),
    c(Cmd::Underline, "Underline", "underline", "U", exec("underline"), "underline"),
    c(Cmd::Strike, "Strikethrough", "strikethrough", "S", exec("strikeThrough"), "strike"),
    c(Cmd::Sub, "Subscript", "subscript", "x₂", exec("subscript"), "sub"),
    c(Cmd::Sup, "Superscript", "superscript", "x²", exec("superscript"), "sup"),
    c(Cmd::Grow, "Grow Font", "a-arrow-up", "A+", Run::Js("grow", Arg::Num(1)), ""),
    c(Cmd::Shrink, "Shrink Font", "a-arrow-down", "A-", Run::Js("grow", Arg::Num(-1)), ""),
    c(Cmd::Clear, "Clear Formatting", "remove-formatting", "Clear", Run::Js("clear", Arg::None), ""),
    c(Cmd::Painter, "Format Painter", "paintbrush", "Painter", Run::Js("painter", Arg::None), "painter"),
    c(Cmd::Font, "Font", "type", "Font", Run::Menu(Pick::Font), ""),
    c(Cmd::Size, "Font Size", "", "Size", Run::Menu(Pick::Size), ""),
    c(Cmd::Color, "Font Colour", "baseline", "Colour", Run::Menu(Pick::Color), ""),
    c(Cmd::Highlight, "Highlight", "highlighter", "Highlight", Run::Menu(Pick::Highlight), ""),
    c(Cmd::Case, "Change Case", "case-sensitive", "Aa", Run::Menu(Pick::Of(CASES)), ""),
    c(Cmd::Sentence, "Sentence case.", "", "", Run::Js("changeCase", Arg::Str("sentence")), ""),
    c(Cmd::Lower, "lowercase", "", "", Run::Js("changeCase", Arg::Str("lower")), ""),
    c(Cmd::Upper, "UPPERCASE", "", "", Run::Js("changeCase", Arg::Str("upper")), ""),
    c(Cmd::Words, "Capitalize Each Word", "", "", Run::Js("changeCase", Arg::Str("words")), ""),
    c(Cmd::Style, "Styles", "heading", "Style", Run::Menu(Pick::Of(STYLES)), ""),
    c(Cmd::Normal, "Normal", "", "", block("normal"), "normal"),
    c(Cmd::H1, "Heading 1", "", "", block("h1"), "h1"),
    c(Cmd::H2, "Heading 2", "", "", block("h2"), "h2"),
    c(Cmd::H3, "Heading 3", "", "", block("h3"), "h3"),
    c(Cmd::Title, "Title", "", "", block("title"), "title"),
    c(Cmd::Subtitle, "Subtitle", "", "", block("subtitle"), "subtitle"),
    c(Cmd::Quote, "Quote", "text-quote", "❝", block("quote"), "quote"),
    c(Cmd::Code, "Code", "", "", block("code"), "code"),
    c(Cmd::Bullets, "Bullets", "list", "•", exec("insertUnorderedList"), "ul"),
    c(Cmd::Numbers, "Numbering", "list-ordered", "1.", exec("insertOrderedList"), "ol"),
    c(Cmd::Outdent, "Decrease Indent", "indent-decrease", "⇤", exec("outdent"), ""),
    c(Cmd::Indent, "Increase Indent", "indent-increase", "⇥", exec("indent"), ""),
    c(Cmd::Align, "Align", "text-align-start", "Align", Run::Menu(Pick::Of(ALIGNS)), ""),
    c(Cmd::Left, "Align Left", "text-align-start", "⫷", Run::Js("align", Arg::Str("left")), "left"),
    c(Cmd::Center, "Center", "text-align-center", "≡", Run::Js("align", Arg::Str("center")), "center"),
    c(Cmd::Right, "Align Right", "text-align-end", "⫸", Run::Js("align", Arg::Str("right")), "right"),
    c(Cmd::Justify, "Justify", "text-align-justify", "☰", Run::Js("align", Arg::Str("justify")), "justify"),
    c(Cmd::Spacing, "Line and Paragraph Spacing", "list-collapse", "Spacing", Run::Menu(Pick::Of(SPACINGS)), ""),
    c(Cmd::Line1, "Line Spacing 1.0", "", "", Run::Js("lineHeight", Arg::Str("1")), "line:1"),
    c(Cmd::Line115, "Line Spacing 1.15", "", "", Run::Js("lineHeight", Arg::Str("1.15")), "line:1.15"),
    c(Cmd::Line15, "Line Spacing 1.5", "", "", Run::Js("lineHeight", Arg::Str("1.5")), "line:1.5"),
    c(Cmd::Line2, "Line Spacing 2.0", "", "", Run::Js("lineHeight", Arg::Str("2")), "line:2"),
    c(Cmd::Space0, "No Space After Paragraph", "", "", Run::Js("spacing", Arg::Num(0)), "space:0"),
    c(Cmd::Space6, "6 pt After Paragraph", "", "", Run::Js("spacing", Arg::Num(6)), "space:6"),
    c(Cmd::Space12, "12 pt After Paragraph", "", "", Run::Js("spacing", Arg::Num(12)), "space:12"),
    c(Cmd::Ltr, "Left-to-Right Text", "pilcrow-right", "¶→", Run::Js("dir", Arg::Str("ltr")), "ltr"),
    c(Cmd::Rtl, "Right-to-Left Text", "pilcrow-left", "←¶", Run::Js("dir", Arg::Str("rtl")), "rtl"),
    c(Cmd::Link, "Link…", "link", "Link", Run::Link, ""),
    c(Cmd::Picture, "Pictures…", "image", "Picture", Run::Picture, ""),
    c(Cmd::Table, "Table", "table", "Table", Run::Menu(Pick::Table), ""),
    c(Cmd::Rule, "Horizontal Line", "separator-horizontal", "──", exec("insertHorizontalRule"), ""),
    c(Cmd::Emoji, "Emoji & Symbols", "smile", "☺", Run::Emoji, ""),
    c(Cmd::Date, "Date & Time", "calendar-clock", "Date", Run::Menu(Pick::Date), ""),
];

pub(crate) fn command(cmd: Cmd) -> &'static Command {
    COMMANDS.iter().find(|c| c.cmd == cmd).expect("every Cmd is in COMMANDS")
}

/// Fonts on both macOS and Windows, each with its fallbacks; `None` is the reader's default.
pub(crate) const FONTS: &[(&str, Option<&str>)] = &[
    ("Default", None),
    ("Arial", Some("Arial, Helvetica, sans-serif")),
    ("Georgia", Some("Georgia, serif")),
    ("Times New Roman", Some("'Times New Roman', Times, serif")),
    ("Verdana", Some("Verdana, Geneva, sans-serif")),
    ("Tahoma", Some("Tahoma, Geneva, sans-serif")),
    ("Trebuchet MS", Some("'Trebuchet MS', Helvetica, sans-serif")),
    ("Courier New", Some("'Courier New', Courier, monospace")),
];

/// Outlook's point sizes.
pub(crate) const SIZES: &[f32] = &[8., 9., 10., 10.5, 11., 12., 14., 16., 18., 20., 22., 24., 26., 28., 36., 48., 72.];

pub(crate) const COLORS: &[(&str, Option<&str>)] = &[
    ("Automatic", None),
    ("Black", Some("#000000")),
    ("Dark Red", Some("#c00000")),
    ("Red", Some("#ff0000")),
    ("Orange", Some("#ffc000")),
    ("Yellow", Some("#ffff00")),
    ("Light Green", Some("#92d050")),
    ("Green", Some("#00b050")),
    ("Light Blue", Some("#00b0f0")),
    ("Blue", Some("#0070c0")),
    ("Dark Blue", Some("#002060")),
    ("Purple", Some("#7030a0")),
    ("Grey", Some("#7f7f7f")),
];

pub(crate) const HIGHLIGHTS: &[(&str, Option<&str>)] = &[
    ("No Colour", None),
    ("Yellow", Some("#ffff00")),
    ("Bright Green", Some("#00ff00")),
    ("Turquoise", Some("#00ffff")),
    ("Pink", Some("#ff00ff")),
    ("Blue", Some("#0000ff")),
    ("Red", Some("#ff0000")),
    ("Teal", Some("#008080")),
    ("Green", Some("#008000")),
    ("Violet", Some("#800080")),
    ("Grey 25%", Some("#c0c0c0")),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_is_in_the_table_once() {
        for (i, a) in COMMANDS.iter().enumerate() {
            assert!(COMMANDS[i + 1..].iter().all(|b| b.cmd != a.cmd), "{:?} twice", a.cmd);
            assert!(!a.label.is_empty());
        }
        assert_eq!(COMMANDS.len(), Cmd::Date as usize + 1, "a Cmd without a row");
    }
}
