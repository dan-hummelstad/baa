//! The HTML part of outgoing mail (PLAN-mail.md §8): a draft's body, which may quote a
//! stranger's message, rewritten to an allow-list, its pictures moved into `cid:` parts.

// security: the output is written here from tokens, never copied from the input. It holds only
// the element and attribute names in the lists below, every text run and attribute value is
// escaped again (`& < > "`), and every value is double-quoted. Nothing inside a dropped element
// is written, and one that is never closed takes the rest of the input with it. A tokenizer that
// reads the input otherwise than the recipient's parser can therefore lose or garble content,
// never inject markup.

use base64::Engine;

use crate::html::{tokens, Token};

/// A picture larger than this is refused rather than sent inline.
pub(crate) const MAX_PICTURE: usize = 10 << 20;

/// What a message's text looks like when nothing in it sets a font. The composer gives its
/// editor the same style, so what is sent is what was written.
pub const BODY_STYLE: &str = "font-family: -apple-system, 'Segoe UI', Helvetica, Arial, sans-serif; font-size: 11pt";

const MAX_DEPTH: usize = 256;

/// Dropped with everything inside them.
const DROP: &[&str] = &[
    "script", "style", "template", "textarea", "title", "xmp", "iframe", "noembed", "noframes", "noscript", "plaintext", "object",
    "applet", "svg", "math", "head", "select", "button", "option", "optgroup", "datalist", "frameset", "audio", "video", "canvas",
    "map",
];

const VOID: &[&str] = &["br", "hr", "img", "col"];

const GLOBAL: &[&str] = &["style", "dir", "lang", "title", "align"];

/// Every element that is written, and its own attributes. Any other element is unwrapped.
fn element(name: &str) -> Option<(&'static str, &'static [&'static str])> {
    const PLAIN: &[&str] = &[
        "abbr", "address", "b", "big", "br", "caption", "center", "cite", "code", "dd", "del", "div", "dl", "dt", "em", "h1", "h2", "h3",
        "h4", "h5", "h6", "i", "ins", "kbd", "li", "mark", "p", "pre", "q", "s", "samp", "small", "span", "strike", "strong", "sub",
        "sup", "tt", "u", "var",
    ];
    const WITH: &[(&str, &[&str])] = &[
        ("a", &["href"]),
        ("img", &["src", "alt", "width", "height", "border"]),
        ("table", &["border", "cellpadding", "cellspacing", "bgcolor", "width", "height"]),
        ("tr", &["bgcolor", "valign", "height"]),
        ("td", &["colspan", "rowspan", "bgcolor", "valign", "width", "height"]),
        ("th", &["colspan", "rowspan", "bgcolor", "valign", "width", "height"]),
        ("thead", &["valign"]),
        ("tbody", &["valign"]),
        ("tfoot", &["valign"]),
        ("colgroup", &["span", "width", "valign"]),
        ("col", &["span", "width", "valign"]),
        ("font", &["color", "face", "size"]),
        ("ol", &["start", "type"]),
        ("ul", &["type"]),
        ("blockquote", &["type"]),
        ("hr", &["width"]),
    ];
    if let Some(e) = PLAIN.iter().find(|e| **e == name) {
        return Some((e, &[]));
    }
    WITH.iter().find(|(e, _)| *e == name).copied()
}

fn escape(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
}

/// `src` gives what an `<img src>` becomes, or `None` to leave the picture out.
fn rewrite(html: &str, mut src: impl FnMut(&str) -> Option<String>) -> String {
    let mut w = Writer { out: String::with_capacity(html.len()), open: Vec::new() };
    let mut skip: Option<(String, usize)> = None;
    for token in tokens(html) {
        if let Some((name, depth)) = &mut skip {
            match &token {
                // A browser ends a `<head>` that was never closed where the body starts.
                Token::Start { name: n, .. } if name == "head" && n == "body" => skip = None,
                Token::Start { name: n, self_closing, .. } if n == name && !self_closing => *depth += 1,
                Token::End(n) if n == name => {
                    *depth -= 1;
                    if *depth == 0 {
                        skip = None;
                    }
                }
                _ => {}
            }
            continue;
        }
        match token {
            Token::Text(text) => escape(&text, &mut w.out),
            Token::End(name) => w.close(&[name.as_str()], &[]),
            Token::Start { name, attrs, self_closing } => {
                if DROP.contains(&name.as_str()) {
                    // `<svg/>` is whole in foreign content; `<script/>` is not.
                    if !(self_closing && (name == "svg" || name == "math")) {
                        skip = Some((name, 1));
                    }
                    continue;
                }
                w.start(&name, &attrs, &mut src);
            }
        }
    }
    while let Some(tag) = w.open.pop() {
        w.end(tag);
    }
    w.out
}

struct Writer {
    out: String,
    open: Vec<&'static str>,
}

const HEADINGS: &[&str] = &["h1", "h2", "h3", "h4", "h5", "h6"];
const BLOCKS: &[&str] = &[
    "address", "blockquote", "center", "dd", "div", "dl", "dt", "h1", "h2", "h3", "h4", "h5", "h6", "hr", "li", "ol", "p", "pre", "table",
    "ul",
];

impl Writer {
    fn start(&mut self, name: &str, attrs: &[(String, String)], src: &mut impl FnMut(&str) -> Option<String>) {
        let Some((tag, own)) = element(name) else { return };
        let void = VOID.contains(&tag);
        if self.open.len() >= MAX_DEPTH && !void {
            return;
        }
        let (mut written, mut has_src) = (String::new(), false);
        for (attr, value) in attrs {
            let Some(attr) = GLOBAL.iter().chain(own).find(|a| *a == attr) else { continue };
            let value = if *attr == "src" { src(value) } else { check(tag, attr, value) };
            if let Some(value) = value {
                has_src |= *attr == "src";
                written.push(' ');
                written.push_str(attr);
                written.push_str("=\"");
                escape(&value, &mut written);
                written.push('"');
            }
        }
        if tag == "img" && !has_src {
            return;
        }
        self.imply_ends(tag);
        self.out.push('<');
        self.out.push_str(tag);
        self.out.push_str(&written);
        self.out.push('>');
        if !void {
            self.open.push(tag);
        }
    }

    fn end(&mut self, tag: &str) {
        self.out.push_str("</");
        self.out.push_str(tag);
        self.out.push('>');
    }

    /// Closes the innermost open element named in `targets`, and all inside it, unless an element
    /// in `boundary` comes first.
    fn close(&mut self, targets: &[&str], boundary: &[&str]) {
        for i in (0..self.open.len()).rev() {
            if targets.contains(&self.open[i]) {
                while self.open.len() > i {
                    let tag = self.open.pop().expect("longer than i");
                    self.end(tag);
                }
                return;
            }
            if boundary.contains(&self.open[i]) {
                return;
            }
        }
    }

    /// The end tags a browser implies before `tag`, written out so the output nests as it
    /// will be read.
    fn imply_ends(&mut self, tag: &str) {
        match tag {
            "li" => self.close(&["li"], &["ul", "ol"]),
            "dt" | "dd" => self.close(&["dt", "dd"], &["dl"]),
            "tr" => self.close(&["tr"], &["table", "thead", "tbody", "tfoot"]),
            "td" | "th" => self.close(&["td", "th"], &["tr", "table"]),
            "thead" | "tbody" | "tfoot" => self.close(&["thead", "tbody", "tfoot"], &["table"]),
            "a" => self.close(&["a"], &[]),
            _ => {}
        }
        if HEADINGS.contains(&tag) && self.open.last().is_some_and(|t| HEADINGS.contains(t)) {
            self.close(HEADINGS, &[]);
        }
        if BLOCKS.contains(&tag) {
            self.close(&["p"], &["td", "th", "caption", "table"]);
        }
    }
}

fn digits(v: &str, percent: bool) -> bool {
    let v = if percent { v.strip_suffix('%').unwrap_or(v) } else { v };
    (1..=5).contains(&v.len()) && v.bytes().all(|b| b.is_ascii_digit())
}

fn keyword(v: &str, allowed: &[&str]) -> Option<String> {
    let v = v.to_ascii_lowercase();
    allowed.contains(&v.as_str()).then_some(v)
}

fn check(tag: &str, attr: &str, value: &str) -> Option<String> {
    let v = value.trim_matches(|c: char| c.is_ascii_whitespace());
    let ok = |b: bool| b.then(|| v.to_owned());
    match attr {
        "style" => css(value),
        "href" => url(value, &["http", "https", "mailto"]),
        "alt" | "title" => Some(value.to_owned()),
        "width" | "height" => ok(digits(v, true)),
        "border" | "cellpadding" | "cellspacing" | "colspan" | "rowspan" | "span" | "start" => ok(digits(v, false)),
        "size" => ok(matches!(v.as_bytes(), [b'1'..=b'7'] | [b'+' | b'-', b'1'..=b'7'])),
        "align" => keyword(v, &["left", "right", "center", "justify", "top", "middle", "bottom"]),
        "valign" => keyword(v, &["top", "middle", "bottom", "baseline"]),
        "dir" => keyword(v, &["ltr", "rtl", "auto"]),
        "type" => match tag {
            "ol" => ok(matches!(v, "1" | "a" | "A" | "i" | "I")),
            "ul" => keyword(v, &["disc", "circle", "square"]),
            _ => keyword(v, &["cite"]),
        },
        "color" | "bgcolor" => ok((1..=20).contains(&v.len()) && v.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'#')),
        "face" => ok((1..=100).contains(&v.len()) && v.bytes().all(|b| b.is_ascii_alphanumeric() || b" ,-_'\"".contains(&b))),
        "lang" => ok((1..=35).contains(&v.len()) && v.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')),
        _ => None,
    }
}

/// An absolute URL of one of `schemes`, as written but for the spaces and controls around it and
/// the tabs and line breaks inside, which a browser drops too. Anything relative goes: a
/// message has no base.
fn url(value: &str, schemes: &[&str]) -> Option<String> {
    let v: String = value.trim_matches(|c: char| c <= ' ').chars().filter(|c| !matches!(c, '\t' | '\n' | '\r')).collect();
    if v.chars().any(char::is_control) {
        return None;
    }
    let parsed = url::Url::parse(&v).ok()?;
    schemes.contains(&parsed.scheme()).then_some(v)
}

/// The type and bytes of a `data:` picture of an accepted type whose base64 decodes.
fn picture(value: &str) -> Option<(&'static str, Vec<u8>)> {
    let (head, data) = value.trim_matches(|c: char| c <= ' ').split_once(',')?;
    let mime = match head.to_ascii_lowercase().as_str() {
        "data:image/png;base64" => "image/png",
        "data:image/jpeg;base64" => "image/jpeg",
        "data:image/gif;base64" => "image/gif",
        "data:image/webp;base64" => "image/webp",
        _ => return None,
    };
    let data: String = data.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    let bytes = base64::engine::general_purpose::STANDARD.decode(data).ok()?;
    (!bytes.is_empty()).then_some((mime, bytes))
}

const IMAGE_SCHEMES: &[&str] = &["http", "https", "cid"];

/// The draft's HTML cleaned, its pictures still `data:`.
#[cfg(test)]
pub(crate) fn clean(html: &str) -> String {
    rewrite(html, |src| match picture(src) {
        Some(_) => Some(src.trim_matches(|c: char| c <= ' ').to_owned()),
        None => url(src, IMAGE_SCHEMES),
    })
}

pub(crate) struct Picture {
    pub cid: String,
    pub mime: &'static str,
    pub bytes: Vec<u8>,
}

impl Picture {
    pub(crate) fn file_name(&self, n: usize) -> String {
        let extension = self.mime.strip_prefix("image/").unwrap_or("bin");
        format!("image{n}.{}", if extension == "jpeg" { "jpg" } else { extension })
    }
}

pub(crate) struct Outgoing {
    /// A whole document.
    pub html: String,
    pub text: String,
    /// Each distinct picture once, in the order of first use.
    pub pictures: Vec<Picture>,
}

/// `new_cid` names each distinct picture.
pub(crate) fn outgoing(html: &str, mut new_cid: impl FnMut() -> String) -> Outgoing {
    let mut pictures: Vec<Picture> = Vec::new();
    let body = rewrite(html, |src| match picture(src) {
        Some((mime, bytes)) => {
            let i = pictures.iter().position(|p| p.bytes == bytes).unwrap_or_else(|| {
                pictures.push(Picture { cid: new_cid(), mime, bytes });
                pictures.len() - 1
            });
            Some(format!("cid:{}", pictures[i].cid))
        }
        None => url(src, IMAGE_SCHEMES),
    });
    let text = crate::plain::text(&body);
    let html = format!(
        "<!DOCTYPE html><html><head><meta http-equiv=\"Content-Type\" content=\"text/html; charset=utf-8\"></head>\
         <body><div style=\"{BODY_STYLE}\">{body}</div></body></html>"
    );
    Outgoing { html, text, pictures }
}

/// Declarations in `style` that can load, run or cover anything go, so do any the comments and
/// escapes hid; the rest are written back as `name: value`.
fn css(style: &str) -> Option<String> {
    let mut plain = String::with_capacity(style.len());
    let mut rest = style;
    while let Some(at) = rest.find("/*") {
        plain.push_str(&rest[..at]);
        rest = rest[at + 2..].find("*/").map_or("", |end| &rest[at + 2 + end + 2..]);
    }
    plain.push_str(rest);
    let resolved = unescape(&plain);
    const BAD: &[&str] = &["\\", "url(", "image(", "image-set(", "expression(", "@", "behavior", "-moz-binding", "javascript:", "/*", "*/"];
    let kept: Vec<String> = declarations(&resolved)
        .into_iter()
        .filter_map(|declaration| {
            let (name, value) = declaration.split_once(':')?;
            let (name, value) = (name.trim().to_ascii_lowercase(), value.trim());
            let lower = value.to_ascii_lowercase();
            let bad = name.is_empty()
                || value.is_empty()
                || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                || BAD.iter().any(|b| lower.contains(b))
                || value.chars().any(|c| c.is_control() || c == '<' || c == '>')
                || (name == "position" && ["fixed", "absolute", "sticky"].iter().any(|p| lower.contains(p)));
            (!bad).then(|| format!("{name}: {value}"))
        })
        .collect();
    (!kept.is_empty()).then(|| kept.join("; "))
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let mut hex = String::new();
        while hex.len() < 6 {
            match chars.peek() {
                Some(h) if h.is_ascii_hexdigit() => {
                    hex.push(*h);
                    chars.next();
                }
                _ => break,
            }
        }
        if hex.is_empty() {
            match chars.next() {
                Some('\n' | '\r' | '\x0c') | None => {}
                Some(other) => out.push(other),
            }
        } else {
            let value = u32::from_str_radix(&hex, 16).unwrap_or(0);
            out.push(if value == 0 { '\u{FFFD}' } else { char::from_u32(value).unwrap_or('\u{FFFD}') });
            if matches!(chars.peek(), Some(' ' | '\t' | '\n' | '\r' | '\x0c')) {
                chars.next();
            }
        }
    }
    out
}

/// Split at the semicolons outside strings and brackets; a declaration whose string or bracket
/// does not close is left out.
fn declarations(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut start, mut quote, mut depth) = (0, None, 0i32);
    for (i, c) in s.char_indices() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(') => depth += 1,
            (None, ')') => depth -= 1,
            (None, ';') if depth > 0 => {}
            (None, ';') => {
                if depth == 0 {
                    out.push(&s[start..i]);
                }
                start = i + 1;
                depth = 0;
            }
            _ => {}
        }
    }
    if quote.is_none() && depth == 0 {
        out.push(&s[start..]);
    }
    out
}

#[cfg(test)]
#[path = "rich_tests.rs"]
mod tests;
