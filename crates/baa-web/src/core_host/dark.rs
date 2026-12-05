//! Dark Reader in tabs: what a page gets for its site (`payload`), and the script that carries
//! it there (`script`, `update`). The library and its site lists are `vendor/darkreader`,
//! unchanged; the generators here follow its `src/generators`, which run in the extension's
//! background page and so are not part of the library.
//!
//! A page gets its own site's settings and nothing of another's: the script is made per
//! page here, and its first statement compares the host.
// ponytail: the script runs in the page's main world, in the main frame, through the tab's one
// init script. Ceilings: frames stay as they are; a page whose content security policy
// forbids inline styles is not recoloured; a stylesheet from another origin without CORS
// headers is not read; the library (0.4 MB) is sent again to each tab that has Dark Reader on
// when its settings change. Upgrade: an isolated world in every frame, a fetch by the browser
// and one shared copy of the library, all of which need `//baa`.

use std::sync::OnceLock;

use baa_model::{dark::Page, DarkEngine, DarkReader, DarkTheme};
use serde_json::{json, Value};

use super::{c_string, dispatch::Dispatch, ffi::TabId};

const LIB: &str = include_str!("../../../../vendor/darkreader/darkreader.js");
const GLUE: &str = include_str!("dark.js");
const DYNAMIC_FIXES: &str = include_str!("../../../../vendor/darkreader/dynamic-theme-fixes.config");
const INVERSION_FIXES: &str = include_str!("../../../../vendor/darkreader/inversion-fixes.config");
const STATIC_THEMES: &str = include_str!("../../../../vendor/darkreader/static-themes.config");
const DETECTOR_HINTS: &str = include_str!("../../../../vendor/darkreader/detector-hints.config");
const DARK_SITES: &str = include_str!("../../../../vendor/darkreader/dark-sites.config");

/// How settings reach a page that has the library already.
const EVENT: &str = "__darkreader__settings";

/// One block of a `.config`: the URL patterns it is for, then its commands (`INVERT`, `CSS`,
/// …) with the text under each.
struct Block {
    urls: Vec<&'static str>,
    commands: Vec<(&'static str, &'static str)>,
}

impl Block {
    fn has(&self, command: &str) -> bool {
        self.commands.iter().any(|(name, _)| *name == command)
    }

    fn text(&self, command: &str) -> &'static str {
        self.commands.iter().rev().find(|(name, _)| *name == command).map_or("", |(_, text)| text.trim())
    }

    fn list(&self, command: &str) -> impl Iterator<Item = &'static str> {
        self.text(command).lines().map(str::trim).filter(|line| !line.is_empty())
    }
}

/// One to three words in capitals: Dark Reader's `/^[A-Z]+(\s[A-Z]+){0,2}$/`.
fn is_command(line: &str) -> bool {
    let mut words = 0;
    line.split(|c: char| c.is_ascii_whitespace()).all(|word| {
        words += 1;
        !word.is_empty() && word.bytes().all(|b| b.is_ascii_uppercase())
    }) && words <= 3
}

fn block(text: &'static str) -> Option<Block> {
    let mut urls = Vec::new();
    let mut commands = Vec::new();
    let mut open: Option<(&'static str, usize)> = None;
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let bare = line.strip_suffix('\n').unwrap_or(line);
        if is_command(bare) {
            if let Some((name, from)) = open.take() {
                commands.push((name, &text[from..at]));
            }
            open = Some((bare, at + line.len()));
        } else if open.is_none() && !bare.trim().is_empty() {
            urls.push(bare.trim());
        }
        at += line.len();
    }
    let (name, from) = open?;
    commands.push((name, &text[from..]));
    Some(Block { urls, commands })
}

struct Config(Vec<Block>);

impl Config {
    /// Blocks are divided by a line of `=`; one without a command is skipped.
    fn parse(text: &'static str) -> Self {
        let mut blocks = Vec::new();
        let (mut start, mut at) = (0, 0);
        for line in text.split_inclusive('\n') {
            let bare = line.trim();
            if bare.len() >= 2 && bare.bytes().all(|b| b == b'=') {
                blocks.extend(block(&text[start..at]));
                start = at + line.len();
            }
            at += line.len();
        }
        blocks.extend(block(&text[start..]));
        Config(blocks)
    }

    fn common(&self) -> Option<&Block> {
        self.0.iter().find(|b| b.urls.first() == Some(&"*"))
    }

    /// The block for `page`'s site: of those with a pattern that matches, the one whose first
    /// pattern is longest, which is how Dark Reader picks the most specific.
    fn site(&self, page: &Page) -> Option<&Block> {
        let length = |b: &Block| b.urls.first().map_or(0, |u| u.len());
        self.0
            .iter()
            .filter(|b| b.urls.first() != Some(&"*") && page.in_list(&b.urls))
            .reduce(|best, b| if length(b) > length(best) { b } else { best })
    }

    fn both(&self, page: &Page) -> impl Iterator<Item = &Block> {
        self.common().into_iter().chain(self.site(page))
    }
}

struct Configs {
    dynamic: Config,
    inversion: Config,
    statics: Config,
    hints: Config,
    dark_sites: Vec<&'static str>,
}

fn configs() -> &'static Configs {
    static CONFIGS: OnceLock<Configs> = OnceLock::new();
    CONFIGS.get_or_init(|| Configs {
        dynamic: Config::parse(DYNAMIC_FIXES),
        inversion: Config::parse(INVERSION_FIXES),
        statics: Config::parse(STATIC_THEMES),
        hints: Config::parse(DETECTOR_HINTS),
        dark_sites: DARK_SITES.lines().map(str::trim).filter(|line| !line.is_empty()).collect(),
    })
}

/// A colour matrix as an SVG `feColorMatrix` takes it, with a fifth row to multiply by.
type Matrix = [[f64; 5]; 5];

const IDENTITY: Matrix = [[1., 0., 0., 0., 0.], [0., 1., 0., 0., 0.], [0., 0., 1., 0., 0.], [0., 0., 0., 1., 0.], [0., 0., 0., 0., 1.]];

/// Inverts lightness and keeps the hue.
const INVERT: Matrix = [
    [0.333, -0.667, -0.667, 0., 1.],
    [-0.667, 0.333, -0.667, 0., 1.],
    [-0.667, -0.667, 0.333, 0., 1.],
    [0., 0., 0., 1., 0.],
    [0., 0., 0., 0., 1.],
];

fn multiply(a: &Matrix, b: &Matrix) -> Matrix {
    let mut out = [[0.; 5]; 5];
    for (i, row) in out.iter_mut().enumerate() {
        for (j, cell) in row.iter_mut().enumerate() {
            *cell = (0..5).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    out
}

fn scale(v: f64, t: f64) -> Matrix {
    let mut m = IDENTITY;
    for (i, row) in m.iter_mut().enumerate().take(3) {
        row[i] = v;
        row[4] = t;
    }
    m
}

fn toward(weights: [[f64; 3]; 3], v: f64) -> Matrix {
    let mut m = IDENTITY;
    for i in 0..3 {
        for j in 0..3 {
            let rest = if i == j { 1. - weights[i][j] } else { -weights[i][j] };
            m[i][j] = weights[i][j] + rest * (1. - v);
        }
    }
    m
}

const SEPIA: [[f64; 3]; 3] = [[0.393, 0.769, 0.189], [0.349, 0.686, 0.168], [0.272, 0.534, 0.131]];
const GRAY: [[f64; 3]; 3] = [[0.2126, 0.7152, 0.0722]; 3];

/// Dark Reader's `createFilterMatrix`.
fn filter_matrix(theme: &DarkTheme, invert: bool) -> Matrix {
    let mut m = IDENTITY;
    if theme.sepia != 0 {
        m = multiply(&m, &toward(SEPIA, theme.sepia as f64 / 100.));
    }
    if theme.grayscale != 0 {
        m = multiply(&m, &toward(GRAY, theme.grayscale as f64 / 100.));
    }
    if theme.contrast != 100 {
        let v = theme.contrast as f64 / 100.;
        m = multiply(&m, &scale(v, (1. - v) / 2.));
    }
    if theme.brightness != 100 {
        m = multiply(&m, &scale(theme.brightness as f64 / 100., 0.));
    }
    if invert {
        m = multiply(&m, &INVERT);
    }
    m
}

fn svg_values(m: &Matrix) -> String {
    m[..4].iter().flatten().map(|v| format!("{v:.3}")).collect::<Vec<_>>().join(" ")
}

fn recolor(m: &Matrix, rgb: [u8; 3]) -> [u8; 3] {
    let v = [rgb[0] as f64 / 255., rgb[1] as f64 / 255., rgb[2] as f64 / 255., 1., 1.];
    [0, 1, 2].map(|i| ((0..5).map(|k| m[i][k] * v[k]).sum::<f64>() * 255.).round().clamp(0., 255.) as u8)
}

/// Icon fonts and code keep their own font.
const TEXT_EXCLUDED: &str = "pre, pre *, code, [aria-hidden=\"true\"], [class*=\"fa-\"], .fa, .fab, .fad, .fal, .far, .fas, .fass, .fasr, .fat, \
    .icofont, [style*=\"font-\"], [class*=\"icon\"], [class*=\"Icon\"], [class*=\"symbol\"], [class*=\"Symbol\"], .glyphicon, \
    [class*=\"material-symbol\"], [class*=\"material-icon\"], mu, [class*=\"mu-\"], .typcn, [class*=\"vjs-\"]";

fn stroke(theme: &DarkTheme) -> f64 {
    theme.text_stroke as f64 / 10.
}

/// Dark Reader's `createTextStyle`, or nothing when the theme changes no text.
fn text_style(theme: &DarkTheme) -> Option<String> {
    if theme.font.is_empty() && theme.text_stroke == 0 {
        return None;
    }
    let mut lines = vec![format!("*:not({TEXT_EXCLUDED}) {{")];
    if !theme.font.is_empty() {
        lines.push(format!("  font-family: {} !important;", theme.font));
    }
    if theme.text_stroke > 0 {
        let px = stroke(theme);
        lines.push(format!("  -webkit-text-stroke: {px}px !important;"));
        lines.push(format!("  text-stroke: {px}px !important;"));
    }
    lines.push("}".into());
    Some(lines.join("\n"))
}

fn rule<D: AsRef<str>>(selectors: &[&str], declarations: &[D]) -> Option<String> {
    if selectors.is_empty() {
        return None;
    }
    let selectors: Vec<&str> = selectors.iter().map(|s| s.trim_end_matches(',')).collect();
    let declarations: String = declarations.iter().map(|d| format!("  {} !important;\n", d.as_ref())).collect();
    Some(format!("{} {{\n{declarations}}}", selectors.join(",\n")))
}

/// Dark Reader's `cssFilterStyleSheetTemplate` for a top frame. `filter` goes on the root,
/// `reverse` on what must look as it did (pictures, video).
fn filter_css(theme: &DarkTheme, page: &Page, filter: Option<&str>, reverse: &str) -> String {
    let fixes: Vec<&Block> = configs().inversion.both(page).collect();
    let list = |command: &str| fixes.iter().flat_map(|b| b.list(command)).collect::<Vec<_>>();
    let filtered = |filter: &str| [format!("-webkit-filter: {filter}"), format!("filter: {filter}")];
    let mut out = vec!["@media screen {".to_string()];
    if let Some(filter) = filter {
        out.extend(rule(&["html"], &filtered(filter)));
    }
    if theme.dark {
        out.extend(rule(&list("INVERT"), &filtered(reverse)));
        out.extend(rule(&list("NO INVERT"), &["-webkit-filter: none", "filter: none"]));
        out.extend(rule(&list("REMOVE BG"), &["background: white"]));
    }
    out.extend(text_style(theme));
    out.extend(rule(&[":fullscreen, :fullscreen *"], &["-webkit-filter: none", "filter: none"]));
    out.extend(rule(&["html"], &["background: rgb(255,255,255)"]));
    if theme.dark {
        out.extend(fixes.iter().map(|b| b.text("CSS")).filter(|css| !css.is_empty()).map(str::to_string));
    }
    out.push("}".into());
    out.join("\n\n")
}

/// Dark Reader's `getCSSFilterValue`.
fn css_filter(theme: &DarkTheme) -> Option<String> {
    let mut filters = Vec::new();
    if theme.dark {
        filters.push("invert(100%) hue-rotate(180deg)".to_string());
    }
    if theme.brightness != 100 {
        filters.push(format!("brightness({}%)", theme.brightness));
    }
    if theme.contrast != 100 {
        filters.push(format!("contrast({}%)", theme.contrast));
    }
    if theme.grayscale != 0 {
        filters.push(format!("grayscale({}%)", theme.grayscale));
    }
    if theme.sepia != 0 {
        filters.push(format!("sepia({}%)", theme.sepia));
    }
    (!filters.is_empty()).then(|| filters.join(" "))
}

/// The static theme's colours: background and text of each family, and what a hovered
/// background and text are mixed toward.
struct Family {
    name: &'static str,
    dark: ([u8; 3], [u8; 3]),
    light: ([u8; 3], [u8; 3]),
    hover: ([u8; 3], [u8; 3]),
}

const FAMILIES: [Family; 4] = [
    Family { name: "NEUTRAL", dark: ([16, 20, 23], [167, 158, 139]), light: ([255, 242, 228], [0, 0, 0]), hover: ([255, 255, 255], [255, 255, 255]) },
    Family { name: "RED", dark: ([64, 12, 32], [247, 142, 102]), light: ([255, 85, 170], [140, 14, 48]), hover: ([255, 0, 64], [255, 255, 0]) },
    Family { name: "GREEN", dark: ([32, 64, 48], [128, 204, 148]), light: ([192, 255, 170], [0, 128, 0]), hover: ([128, 255, 182], [182, 255, 224]) },
    Family { name: "BLUE", dark: ([32, 48, 64], [128, 182, 204]), light: ([173, 215, 229], [28, 16, 171]), hover: ([0, 128, 255], [182, 224, 255]) },
];

fn mix(a: [u8; 3], b: [u8; 3], t: f64) -> [u8; 3] {
    [0, 1, 2].map(|i| (a[i] as f64 * (1. - t) + b[i] as f64 * t).round() as u8)
}

fn rgb([r, g, b]: [u8; 3]) -> String {
    format!("rgb({r}, {g}, {b})")
}

/// Dark Reader's `createStaticStylesheet`.
fn static_css(theme: &DarkTheme, page: &Page) -> String {
    let matrix = filter_matrix(theme, false);
    let statics = &configs().statics;
    let site = statics.site(page);
    let common = statics.common().filter(|_| site.is_none_or(|s| !s.has("NO COMMON")));
    let mut out = Vec::new();
    for block in common.into_iter().chain(site) {
        let mut state = |command: String, property: &str, value: String, suffixes: &[&str]| {
            let selectors: Vec<String> =
                block.list(&command).map(|s| suffixes.iter().map(|suffix| format!("{s}{suffix}")).collect::<Vec<_>>().join(", ")).collect();
            let selectors: Vec<&str> = selectors.iter().map(String::as_str).collect();
            out.extend(rule(&selectors, &[format!("{property}: {value}")]));
        };
        for family in &FAMILIES {
            let (bg, text) = if theme.dark { family.dark } else { family.light };
            let (bg, text) = (recolor(&matrix, bg), recolor(&matrix, text));
            for (kind, property, color, target, hover, active) in
                [("BG", "background-color", bg, family.hover.0, 0.075, 0.1), ("TEXT", "color", text, family.hover.1, 0.25, 0.5)]
            {
                let name = family.name;
                state(format!("{name} {kind}"), property, rgb(color), &[""]);
                state(format!("{name} {kind} ACTIVE"), property, rgb(color), &[""]);
                state(format!("{name} {kind} ACTIVE"), property, rgb(mix(color, target, hover)), &[":hover"]);
                state(format!("{name} {kind} ACTIVE"), property, rgb(mix(color, target, active)), &[":active", ":focus"]);
            }
            state(format!("{} BORDER", family.name), "border-color", rgb(mix(bg, text, 0.5)), &[""]);
        }
        let (fade_bg, fade_text) = if theme.dark { ([16, 20, 23], [167, 158, 139]) } else { ([0, 0, 0], [0, 0, 0]) };
        let faded = |color| {
            let [r, g, b] = recolor(&matrix, color);
            format!("rgba({r}, {g}, {b}, 0.5)")
        };
        state("FADE BG".into(), "background-color", faded(fade_bg), &[""]);
        state("FADE TEXT".into(), "color", faded(fade_text), &[""]);
        state("TRANSPARENT BG".into(), "background-color", "transparent".into(), &[""]);
        state("NO IMAGE".into(), "background-image", "none".into(), &[""]);
        state("INVERT".into(), "filter", "invert(100%) hue-rotate(180deg)".into(), &[""]);
    }
    out.extend(text_style(theme));
    out.join("\n")
}

/// The fix `DarkReader.enable` takes: the common one and the site's, combined as Dark
/// Reader's `combineFixes` does.
fn dynamic_fix(page: &Page) -> Value {
    let fixes: Vec<&Block> = configs().dynamic.both(page).collect();
    let list = |command: &str| fixes.iter().flat_map(|b| b.list(command)).collect::<Vec<_>>();
    let mut css: Vec<&str> = fixes.iter().map(|b| b.text("CSS")).filter(|css| !css.is_empty()).collect();
    // A PDF a page embeds; Dark Reader adds this while its "enable for PDF" is on.
    css.push("embed[type=\"application/pdf\"][src=\"about:blank\"] { filter: invert(100%) contrast(90%); }");
    json!({
        "url": [],
        "invert": list("INVERT"),
        "css": css.join("\n"),
        "ignoreInlineStyle": list("IGNORE INLINE STYLE"),
        "ignoreImageAnalysis": list("IGNORE IMAGE ANALYSIS"),
        "ignoreCSSUrl": list("IGNORE CSS URL"),
        "disableStyleSheetsProxy": false,
        "disableCustomElementRegistryProxy": false,
    })
}

/// The settings a page at `url` gets, as JSON for [`script`]; `None` where Dark Reader does
/// not apply: not a web page, a site the lists leave out, a site that is dark itself.
// ponytail: a PDF is left as it is. Dark Reader recolours Chrome's viewer through an
// extension-only API (`chrome.dom`); the upgrade is the engine's.
pub(super) fn payload(dark: &DarkReader, url: &str) -> Option<String> {
    let page = Page::parse(url)?;
    let path = url.split(['?', '#']).next().unwrap_or_default();
    let configs = configs();
    if path.to_ascii_lowercase().ends_with(".pdf") || !dark.applies(&page, page.in_list(&configs.dark_sites)) {
        return None;
    }
    let theme = dark.theme_for(&page);
    let mut out = match theme.engine {
        DarkEngine::Dynamic => {
            let mut options = json!({
                "mode": theme.dark as u8,
                "brightness": theme.brightness,
                "contrast": theme.contrast,
                "grayscale": theme.grayscale,
                "sepia": theme.sepia,
                "useFont": !theme.font.is_empty(),
                "textStroke": stroke(&theme),
                "engine": "dynamicTheme",
            });
            if !theme.font.is_empty() {
                options["fontFamily"] = json!(theme.font);
            }
            json!({ "engine": "dynamic", "theme": options, "fix": dynamic_fix(&page) })
        }
        DarkEngine::Filter => {
            json!({ "engine": "filter", "css": filter_css(&theme, &page, css_filter(&theme).as_deref(), "invert(100%) hue-rotate(180deg)") })
        }
        DarkEngine::FilterPlus => json!({
            "engine": "filter",
            "css": filter_css(&theme, &page, Some("url(#dark-reader-filter)"), "url(#dark-reader-reverse-filter)"),
            "matrix": svg_values(&filter_matrix(&theme, theme.dark)),
            "reverse": svg_values(&INVERT),
        }),
        DarkEngine::Static => json!({ "engine": "static", "css": static_css(&theme, &page) }),
    };
    let hint = configs.hints.site(&page).filter(|_| dark.detect_dark).map(|b| {
        json!({
            "target": b.text("TARGET"),
            "match": b.list("MATCH").collect::<Vec<_>>(),
            "noDarkTheme": b.has("NO DARK THEME"),
            "systemTheme": b.has("SYSTEM THEME"),
        })
    });
    out["host"] = json!(page.host);
    // A site the user listed is recoloured even when it looks dark.
    out["detect"] = json!(dark.detect_dark && !page.in_list(&dark.always));
    out["hint"] = json!(hint);
    Some(out.to_string())
}

/// The script that brings Dark Reader, with `payload`, to a page of the payload's site.
pub(super) fn script(payload: &str) -> String {
    static GLUE_PARTS: OnceLock<(String, String)> = OnceLock::new();
    let (head, tail) = GLUE_PARTS.get_or_init(|| {
        let glue = GLUE.replace("__EVENT__", EVENT).replace("__LIB__", LIB);
        let (head, tail) = glue.split_once("__CFG__").unwrap_or_default();
        (head.to_string(), tail.to_string())
    });
    [head, payload, tail].concat()
}

/// For a document that has the library: the new settings, or (`None`) Dark Reader off.
/// Without the library in the page it does nothing.
pub(super) fn update(payload: Option<&str>) -> String {
    match payload {
        Some(payload) => format!(
            "(() => {{ const cfg = {payload}; if (location.hostname === cfg.host) document.dispatchEvent(new CustomEvent('{EVENT}', {{cancelable: true, detail: cfg}})); }})();"
        ),
        None => format!("document.dispatchEvent(new CustomEvent('{EVENT}', {{cancelable: true, detail: {{host: location.hostname}}}}));"),
    }
}

/// What a tab's init script is made from.
#[derive(Default)]
pub(super) struct Init {
    skin: String,
    url: String,
    dark: Option<String>,
}

impl Dispatch {
    fn dark_for(&self, url: &str) -> Option<String> {
        self.dark.borrow().as_ref().and_then(|dark| payload(dark, url))
    }

    fn send_init(&self, tab: TabId, init: &Init) {
        let script = match &init.dark {
            Some(dark) => format!("{}\n{}", init.skin, script(dark)),
            None => init.skin.clone(),
        };
        (self.core.tab_set_init_script)(tab, c_string(&script).as_ptr());
    }

    /// The tab's init script from now on: `skin`, then Dark Reader for the page at `url`.
    /// `up`: the tab has a document already, which gets Dark Reader now.
    pub(super) fn set_init(&self, tab: TabId, skin: String, url: &str, up: bool) {
        let init = Init { skin, url: url.to_string(), dark: self.dark_for(url) };
        self.send_init(tab, &init);
        if let Some(dark) = init.dark.as_ref().filter(|_| up) {
            (self.core.tab_eval)(tab, c_string(&script(dark)).as_ptr(), false);
        }
        self.inits.borrow_mut().insert(tab, init);
    }

    pub(super) fn set_skin(&self, tab: TabId, skin: String) {
        let mut inits = self.inits.borrow_mut();
        let init = inits.entry(tab).or_default();
        init.skin = skin;
        self.send_init(tab, init);
    }

    /// The tab is at `url`, or on its way there: its next document gets Dark Reader for that
    /// page. Runs inside the engine's callback, because the document's root comes next.
    // ponytail: a page that changes its own URL (pushState) into or out of a listed path keeps
    // what it has until it loads again; Dark Reader has the same gap.
    pub(super) fn navigated(&self, tab: TabId, url: &str) {
        let mut inits = self.inits.borrow_mut();
        let Some(init) = inits.get_mut(&tab).filter(|init| init.url != url) else { return };
        init.url = url.to_string();
        let dark = self.dark_for(url);
        if dark != init.dark {
            init.dark = dark;
            self.send_init(tab, init);
        }
    }

    /// Dark Reader's settings while it is on, for the documents that are up and the next ones.
    pub(super) fn set_dark(&self, dark: Option<DarkReader>) {
        if *self.dark.borrow() == dark {
            return;
        }
        *self.dark.borrow_mut() = dark;
        for (&tab, init) in self.inits.borrow_mut().iter_mut() {
            let dark = self.dark_for(&init.url);
            if dark == init.dark {
                continue;
            }
            // A document without the library gets it; one with it takes the settings alone.
            let now = match (&dark, &init.dark) {
                (Some(new), None) => script(new),
                (new, _) => update(new.as_deref()),
            };
            init.dark = dark;
            self.send_init(tab, init);
            (self.core.tab_eval)(tab, c_string(&now).as_ptr(), false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on() -> DarkReader {
        DarkReader { mode: baa_model::DarkMode::On, ..Default::default() }
    }

    fn of(dark: &DarkReader, url: &str) -> Value {
        serde_json::from_str(&payload(dark, url).unwrap_or_else(|| panic!("no payload for {url}"))).unwrap()
    }

    #[test]
    fn the_vendored_files_are_what_the_wrapper_expects() {
        assert!(LIB[..40].contains(" * Dark Reader v4.9.135"), "vendor/darkreader/README.md names the version");
        assert!(LIB.contains("? factory(exports)"), "the library still fills `exports` when it has one");
        assert!(!LIB.contains('\0') && !LIB.contains("__CFG__") && !LIB.contains("__EVENT__"));
        assert_eq!(GLUE.matches("__CFG__").count(), 1);
        assert_eq!(GLUE.matches("__LIB__").count(), 1);
        let c = configs();
        assert!(c.dynamic.0.len() > 2000 && c.inversion.0.len() > 200 && c.hints.0.len() > 200 && c.statics.0.len() > 5 && c.dark_sites.len() > 1000);
        for config in [&c.dynamic, &c.inversion, &c.statics] {
            assert!(config.common().is_some(), "each has a block for every site");
        }
        let patterns = [&c.dynamic, &c.inversion, &c.statics, &c.hints].into_iter().flat_map(|c| c.0.iter().flat_map(|b| b.urls.iter())).chain(&c.dark_sites);
        for pattern in patterns {
            assert!(!baa_model::dark::is_regex(pattern), "{pattern}: the matcher reads no regular expressions");
        }
        for text in [DYNAMIC_FIXES, INVERSION_FIXES, STATIC_THEMES, DETECTOR_HINTS, DARK_SITES] {
            assert!(!text.contains('\r'));
        }
    }

    #[test]
    fn a_config_is_blocks_of_patterns_and_commands() {
        let config = Config::parse("*\n\nINVERT\nimg\n video \n\nCSS\na {\n  color: red;\n}\n\n=====\n\nexample.com\nexample.org\n\nNO DARK THEME\n\n===\n\norphan.example\n");
        assert_eq!(config.0.len(), 2, "a block without a command is no block");
        let common = config.common().unwrap();
        assert_eq!(common.list("INVERT").collect::<Vec<_>>(), ["img", "video"]);
        assert_eq!(common.text("CSS"), "a {\n  color: red;\n}");
        assert_eq!(common.text("IGNORE INLINE STYLE"), "");
        assert_eq!(config.0[1].urls, ["example.com", "example.org"]);
        assert!(config.0[1].has("NO DARK THEME") && !config.0[1].has("CSS"));
        assert!(is_command("IGNORE INLINE STYLE") && is_command("CSS"));
        for line in ["", "Css", "A B C D", " CSS", "CSS ", "a {", "IGNORE  CSS"] {
            assert!(!is_command(line), "{line:?}");
        }
    }

    #[test]
    fn the_most_specific_block_is_the_sites() {
        let config = Config::parse("*\n\nCSS\na{}\n\n==\n\nexample.com\n\nCSS\nb{}\n\n==\n\nexample.com/docs\n\nCSS\nc{}\n");
        let css = |url| config.both(&Page::parse(url).unwrap()).map(|b| b.text("CSS")).collect::<Vec<_>>();
        assert_eq!(css("https://example.com/"), ["a{}", "b{}"]);
        assert_eq!(css("https://www.example.com/docs/x"), ["a{}", "c{}"]);
        assert_eq!(css("https://other.example/"), ["a{}"]);
    }

    #[test]
    fn a_page_gets_its_own_sites_settings_and_no_other_sites() {
        let mut dark = on();
        dark.never = vec!["secret-never.example".into()];
        dark.always = vec!["secret-always.example".into()];
        dark.site_themes = vec![("secret-theme.example".into(), DarkTheme { sepia: 33, ..Default::default() })];
        let text = payload(&dark, "https://www.youtube.com/watch?v=1").unwrap();
        for other in ["secret-never", "secret-always", "secret-theme"] {
            assert!(!text.contains(other), "{other} is in a page of another site");
        }
        let cfg = of(&dark, "https://www.youtube.com/watch?v=1");
        assert_eq!(cfg["host"], "www.youtube.com");
        assert_eq!(cfg["engine"], "dynamic");
        assert_eq!(cfg["theme"]["mode"], 1);
        assert_eq!(cfg["theme"]["engine"], "dynamicTheme");
        assert_eq!(cfg["detect"], true);
        let script = script(&text);
        let guard = script.find("if (location.hostname !== cfg.host").unwrap();
        assert!(guard < script.find("dispatchEvent").unwrap() && guard < script.find("Dark Reader v").unwrap(), "the host is compared before anything else");
        assert!(update(Some(&text)).find("location.hostname === cfg.host").unwrap() < update(Some(&text)).find("dispatchEvent").unwrap());
        assert!(!update(None).contains("youtube"));
    }

    #[test]
    fn dark_reader_stays_out_of_what_is_not_a_listed_web_page() {
        let mut dark = on();
        for url in ["baa://settings", "chrome://flags", "about:blank", "", "file:///a.html", "chrome-extension://abc/popup.html", "https://example.com/paper.PDF?x=1", "devtools://devtools/x"] {
            assert_eq!(payload(&dark, url), None, "{url:?}");
        }
        let known_dark = configs().dark_sites[0];
        let url = format!("https://{}/", known_dark.replace('*', "www"));
        assert!(Page::parse(&url).unwrap().matches(known_dark), "{known_dark} is a host pattern");
        assert_eq!(payload(&dark, &url), None, "a site on Dark Reader's dark list is left alone");
        dark.always.push(known_dark.to_string());
        assert_eq!(of(&dark, &url)["detect"], false, "until the user lists it, and then its own dark theme is not looked for");
        dark.never.push("example.com".into());
        assert_eq!(payload(&dark, "https://www.example.com/a"), None);
        dark.listed_only = true;
        assert_eq!(payload(&dark, "https://example.org/"), None);
    }

    #[test]
    fn the_dynamic_fix_is_the_common_one_and_the_sites() {
        let dark = on();
        let plain = of(&dark, "https://no-fix-for-this.example/");
        let common = configs().dynamic.common().unwrap();
        assert_eq!(plain["fix"]["invert"].as_array().unwrap().len(), common.list("INVERT").count());
        assert!(plain["fix"]["css"].as_str().unwrap().ends_with("embed[type=\"application/pdf\"][src=\"about:blank\"] { filter: invert(100%) contrast(90%); }"));
        assert_eq!(plain["hint"], Value::Null);
        let github = of(&dark, "https://github.com/a/b");
        assert!(github["fix"]["css"].as_str().unwrap().len() > plain["fix"]["css"].as_str().unwrap().len(), "github.com has a fix of its own");
        assert!(github["fix"]["ignoreInlineStyle"].is_array() && github["fix"]["ignoreImageAnalysis"].is_array() && github["fix"]["ignoreCSSUrl"].is_array());
    }

    #[test]
    fn the_filter_engines_make_dark_readers_stylesheet() {
        let mut dark = on();
        dark.theme = DarkTheme { engine: DarkEngine::Filter, brightness: 110, sepia: 10, font: "Georgia".into(), text_stroke: 3, ..Default::default() };
        let cfg = of(&dark, "https://example.com/");
        let css = cfg["css"].as_str().unwrap();
        assert_eq!(cfg["engine"], "filter");
        assert_eq!(cfg["matrix"], Value::Null);
        assert!(css.starts_with("@media screen {\n\nhtml {\n  -webkit-filter: invert(100%) hue-rotate(180deg) brightness(110%) sepia(10%) !important;\n  filter: invert(100%) hue-rotate(180deg) brightness(110%) sepia(10%) !important;\n}"), "{css}");
        assert!(css.contains("img,\nvideo,") && css.contains("  filter: invert(100%) hue-rotate(180deg) !important;"), "pictures are inverted back");
        assert!(css.contains("  font-family: Georgia !important;") && css.contains("  -webkit-text-stroke: 0.3px !important;"));
        assert!(css.contains(":fullscreen, :fullscreen * {\n  -webkit-filter: none !important;") && css.ends_with("}"));

        dark.theme = DarkTheme { engine: DarkEngine::Filter, dark: false, ..Default::default() };
        let light = of(&dark, "https://example.com/");
        let css = light["css"].as_str().unwrap();
        assert!(!css.contains("invert(") && !css.contains("font-family"), "light mode with nothing changed filters nothing: {css}");

        dark.theme = DarkTheme { engine: DarkEngine::FilterPlus, ..Default::default() };
        let plus = of(&dark, "https://example.com/");
        assert!(plus["css"].as_str().unwrap().contains("html {\n  -webkit-filter: url(#dark-reader-filter) !important;"));
        assert_eq!(plus["matrix"], "0.333 -0.667 -0.667 0.000 1.000 -0.667 0.333 -0.667 0.000 1.000 -0.667 -0.667 0.333 0.000 1.000 0.000 0.000 0.000 1.000 0.000");
        assert_eq!(plus["reverse"], plus["matrix"], "with nothing else set the filter is the inversion alone");
    }

    #[test]
    fn the_filter_matrix_is_dark_readers() {
        // createFilterMatrix({mode: 0, brightness: 100, contrast: 100, sepia: 0, grayscale: 100})
        let gray = filter_matrix(&DarkTheme { grayscale: 100, ..Default::default() }, false);
        assert_eq!(recolor(&gray, [255, 0, 0]), [54, 54, 54]);
        // …contrast: 50: every channel moves halfway to mid grey.
        let flat = filter_matrix(&DarkTheme { contrast: 50, ..Default::default() }, false);
        assert_eq!(recolor(&flat, [255, 255, 255]), [191, 191, 191]);
        assert_eq!(recolor(&filter_matrix(&DarkTheme::default(), true), [255, 255, 255]), [0, 0, 0], "white inverts to black");
        assert_eq!(recolor(&filter_matrix(&DarkTheme { sepia: 100, ..Default::default() }, false), [255, 255, 255]), [255, 255, 239]);
        assert_eq!(recolor(&filter_matrix(&DarkTheme { brightness: 50, ..Default::default() }, false), [200, 100, 0]), [100, 50, 0]);
    }

    #[test]
    fn the_static_engine_makes_dark_readers_stylesheet() {
        let mut dark = on();
        dark.theme.engine = DarkEngine::Static;
        let cfg = of(&dark, "https://example.com/");
        let css = cfg["css"].as_str().unwrap();
        assert_eq!(cfg["engine"], "static");
        assert!(css.starts_with("html,\nbody,\n:not([style*=\"background-color:\"]):not(iframe) {\n  background-color: rgb(16, 20, 23) !important;\n}"), "{css}");
        assert!(css.contains("a:not([style*=\"color:\"]) {\n  color: rgb(128, 182, 204) !important;\n}"));
        assert!(css.contains("a:not([style*=\"color:\"]):hover {\n  color: rgb(142, 193, 217) !important;\n}"), "hovered link text is mixed a quarter toward its target");
        assert!(css.contains("a:not([style*=\"color:\"]):active, a:not([style*=\"color:\"]):focus {"));
        assert!(css.contains("  background-color: rgba(16, 20, 23, 0.5) !important;") && css.contains("  background-image: none !important;"));
        assert!(of(&dark, "https://github.com/").to_string().len() > cfg.to_string().len(), "github.com has rules of its own");
    }

    #[test]
    fn office_documents_get_the_filter_unless_the_user_chose() {
        let mut dark = on();
        assert_eq!(of(&dark, "https://docs.google.com/document/d/1")["engine"], "filter");
        dark.site_themes.push(("docs.google.com".into(), DarkTheme::default()));
        assert_eq!(of(&dark, "https://docs.google.com/document/d/1")["engine"], "dynamic");
    }

    #[test]
    fn detector_hints_come_with_the_page() {
        let dark = on();
        let url = |b: &Block| format!("https://{}/", b.urls[0]);
        let hinted = configs().hints.0.iter().find(|b| b.has("TARGET") && !b.urls[0].contains('*') && payload(&dark, &url(b)).is_some()).unwrap();
        let cfg = of(&dark, &url(hinted));
        assert_eq!(cfg["hint"]["target"], hinted.text("TARGET"));
        assert_eq!(cfg["hint"]["match"].as_array().unwrap().len(), hinted.list("MATCH").count());
        let off = DarkReader { detect_dark: false, ..on() };
        let cfg = of(&off, &url(hinted));
        assert_eq!((&cfg["hint"], &cfg["detect"]), (&Value::Null, &json!(false)));
    }
}
