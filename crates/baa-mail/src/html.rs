//! An HTML tokenizer after the WHATWG tokenizer's states, without tree construction: tags with
//! their attributes, text with its character references decoded; comments, doctypes and bogus
//! markup skipped. `rich.rs` and `plain.rs` use it only through [`tokens`], so a library
//! tokenizer could replace this module without touching either.

use std::borrow::Cow;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Token<'a> {
    /// Names in ASCII lower case, values decoded. A repeated attribute is left out: a browser
    /// keeps the first.
    Start { name: String, attrs: Vec<(String, String)>, self_closing: bool },
    End(String),
    Text(Cow<'a, str>),
}

/// Their content is text up to the matching end tag, as in a browser with scripting on.
const MAX_ATTRS: usize = 64;

/// What a numeric reference to 0x80..=0x9F means: the windows-1252 character, as browsers read it
/// (mail written in Word says `&#146;` for an apostrophe).
#[rustfmt::skip]
const WINDOWS_1252: [char; 32] = [
    '\u{20AC}', '\u{81}', '\u{201A}', '\u{192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{2C6}', '\u{2030}', '\u{160}', '\u{2039}', '\u{152}', '\u{8D}', '\u{17D}', '\u{8F}',
    '\u{90}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{2DC}', '\u{2122}', '\u{161}', '\u{203A}', '\u{153}', '\u{9D}', '\u{17E}', '\u{178}',
];

const RAW_TEXT: &[&str] = &["script", "style", "xmp", "iframe", "noembed", "noframes", "noscript", "textarea", "title", "plaintext"];

pub(crate) fn tokens(html: &str) -> Tokens<'_> {
    Tokens { html, at: 0, raw_until: None, done: false }
}

pub(crate) struct Tokens<'a> {
    html: &'a str,
    at: usize,
    raw_until: Option<String>,
    done: bool,
}

fn is_space(b: u8) -> bool {
    matches!(b, b'\t' | b'\n' | b'\x0c' | b'\r' | b' ')
}

impl<'a> Iterator for Tokens<'a> {
    type Item = Token<'a>;

    fn next(&mut self) -> Option<Token<'a>> {
        while !self.done && self.at < self.html.len() {
            if let Some(name) = self.raw_until.take() {
                let start = self.at;
                let end = if name == "plaintext" { None } else { find_end_tag(self.html, start, &name) };
                // Never closed, it takes the rest, as it does in a browser.
                let end = end.unwrap_or_else(|| {
                    self.done = true;
                    self.html.len()
                });
                self.at = end;
                if end > start {
                    return Some(Token::Text(Cow::Borrowed(&self.html[start..end])));
                }
                continue;
            }
            let bytes = self.html.as_bytes();
            if bytes[self.at] != b'<' {
                let start = self.at;
                let end = self.html[start..].find('<').map_or(self.html.len(), |n| start + n);
                self.at = end;
                return Some(Token::Text(decode(&self.html[start..end], false)));
            }
            let start = self.at;
            match bytes.get(start + 1) {
                Some(b) if b.is_ascii_alphabetic() => {
                    let token = self.tag(start + 1, false)?;
                    if let Token::Start { name, .. } = &token {
                        if RAW_TEXT.contains(&name.as_str()) {
                            self.raw_until = Some(name.clone());
                        }
                    }
                    return Some(token);
                }
                Some(b'/') => match bytes.get(start + 2) {
                    Some(b) if b.is_ascii_alphabetic() => return self.tag(start + 2, true),
                    Some(b'>') => self.at = start + 3,
                    Some(_) => self.skip_to_gt(start + 2),
                    None => {
                        self.at = self.html.len();
                        return Some(Token::Text(Cow::Borrowed("</")));
                    }
                },
                Some(b'!') => self.markup_declaration(start + 2),
                Some(b'?') => self.skip_to_gt(start + 1),
                _ => {
                    self.at = start + 1;
                    return Some(Token::Text(Cow::Borrowed("<")));
                }
            }
        }
        None
    }
}

impl<'a> Tokens<'a> {
    fn skip_to_gt(&mut self, from: usize) {
        self.at = self.html[from..].find('>').map_or(self.html.len(), |n| from + n + 1);
    }

    fn markup_declaration(&mut self, from: usize) {
        let Some(comment) = self.html[from..].strip_prefix("--") else { return self.skip_to_gt(from) };
        let body = from + 2;
        self.at = if comment.starts_with('>') {
            body + 1
        } else if comment.starts_with("->") {
            body + 2
        } else {
            comment_end(comment).map_or(self.html.len(), |n| body + n)
        };
    }

    /// The tag whose name begins at `from`; `None`, with the rest consumed, when the input ends
    /// inside it, since a browser drops such a tag.
    fn tag(&mut self, from: usize, end: bool) -> Option<Token<'a>> {
        let b = self.html.as_bytes();
        let mut i = from;
        while i < b.len() && !is_space(b[i]) && b[i] != b'/' && b[i] != b'>' {
            i += 1;
        }
        let name = self.html[from..i].to_ascii_lowercase();
        let mut attrs: Vec<(String, String)> = Vec::new();
        let mut self_closing = false;
        loop {
            while i < b.len() && (is_space(b[i]) || b[i] == b'/') {
                self_closing = b[i] == b'/' && b.get(i + 1) == Some(&b'>');
                i += 1;
            }
            match b.get(i) {
                None => break,
                Some(b'>') => {
                    self.at = i + 1;
                    return Some(if end { Token::End(name) } else { Token::Start { name, attrs, self_closing } });
                }
                Some(_) => self_closing = false,
            }
            let name_start = i;
            i += 1;
            while i < b.len() && !is_space(b[i]) && !matches!(b[i], b'/' | b'>' | b'=') {
                i += 1;
            }
            let attr = self.html[name_start..i].to_ascii_lowercase();
            while i < b.len() && is_space(b[i]) {
                i += 1;
            }
            let mut value = Cow::Borrowed("");
            if b.get(i) == Some(&b'=') {
                i += 1;
                while i < b.len() && is_space(b[i]) {
                    i += 1;
                }
                match b.get(i) {
                    Some(&q @ (b'"' | b'\'')) => {
                        let Some(close) = self.html[i + 1..].find(q as char).map(|n| i + 1 + n) else { break };
                        value = decode(&self.html[i + 1..close], true);
                        i = close + 1;
                    }
                    Some(b'>') | None => {}
                    Some(_) => {
                        let start = i;
                        while i < b.len() && !is_space(b[i]) && b[i] != b'>' {
                            i += 1;
                        }
                        value = decode(&self.html[start..i], true);
                    }
                }
            }
            // The first of a name wins, as in a browser. The cap keeps that scan linear over a
            // tag with hundreds of thousands of attributes; the ones past it are lost.
            if attrs.len() < MAX_ATTRS && !attrs.iter().any(|(n, _)| *n == attr) {
                attrs.push((attr, value.into_owned()));
            }
        }
        self.at = self.html.len();
        self.done = true;
        None
    }
}

/// Just past the `-->` or `--!>` that closes a comment.
fn comment_end(comment: &str) -> Option<usize> {
    let mut at = 0;
    while let Some(n) = comment[at..].find("--") {
        let dashes = at + n;
        let after = &comment[dashes + 2..];
        if after.starts_with('>') {
            return Some(dashes + 3);
        }
        if after.starts_with("!>") {
            return Some(dashes + 4);
        }
        at = dashes + 1;
    }
    None
}

fn find_end_tag(html: &str, from: usize, name: &str) -> Option<usize> {
    let b = html.as_bytes();
    let mut at = from;
    while let Some(n) = html[at..].find("</") {
        let start = at + n;
        let name_end = start + 2 + name.len();
        if b.len() >= name_end
            && b[start + 2..name_end].eq_ignore_ascii_case(name.as_bytes())
            && b.get(name_end).is_none_or(|&c| is_space(c) || c == b'/' || c == b'>')
        {
            return Some(start);
        }
        at = start + 2;
    }
    None
}

/// Character references decoded: numeric with or without `;`, named with it (and the few that
/// mail writes without). NUL and invalid code points become U+FFFD.
pub(crate) fn decode(s: &str, attribute: bool) -> Cow<'_, str> {
    if !s.contains(['&', '\0']) {
        return Cow::Borrowed(s);
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find(['&', '\0']) {
        out.push_str(&rest[..at]);
        if rest.as_bytes()[at] == 0 {
            out.push('\u{FFFD}');
            rest = &rest[at + 1..];
            continue;
        }
        let after = &rest[at + 1..];
        match reference(after, attribute) {
            Some((c, used)) => {
                out.push(c);
                rest = &after[used..];
            }
            None => {
                out.push('&');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

fn reference(s: &str, attribute: bool) -> Option<(char, usize)> {
    let b = s.as_bytes();
    if b.first() == Some(&b'#') {
        let hex = matches!(b.get(1), Some(b'x' | b'X'));
        let start = if hex { 2 } else { 1 };
        let digits = b[start..].iter().take_while(|c| if hex { c.is_ascii_hexdigit() } else { c.is_ascii_digit() }).count();
        if digits == 0 {
            return None;
        }
        let radix = if hex { 16 } else { 10 };
        let value = s[start..start + digits].chars().fold(0u32, |n, c| n.saturating_mul(radix).saturating_add(c.to_digit(16).unwrap_or(0)));
        let used = start + digits + usize::from(b.get(start + digits) == Some(&b';'));
        let c = match value {
            0 => None,
            0x80..=0x9F => Some(WINDOWS_1252[(value - 0x80) as usize]),
            _ => char::from_u32(value),
        };
        return Some((c.unwrap_or('\u{FFFD}'), used));
    }
    let len = b.iter().take(32).take_while(|c| c.is_ascii_alphanumeric()).count();
    if len == 0 {
        return None;
    }
    if b.get(len) == Some(&b';') {
        let mut decoded = String::new();
        mail_parser::decoders::html::add_html_token(&mut decoded, format!("&{}", &s[..=len]).as_bytes(), false);
        let mut chars = decoded.chars();
        return match (chars.next(), chars.next()) {
            (Some(c), None) => Some((c, len + 1)),
            _ => None,
        };
    }
    // In an attribute a browser leaves `&amp=` and `&ampx` as written.
    if attribute && b.get(len) == Some(&b'=') {
        return None;
    }
    const BARE: &[(&str, char)] = &[("amp", '&'), ("lt", '<'), ("gt", '>'), ("quot", '"'), ("nbsp", '\u{a0}')];
    BARE.iter()
        .find(|(name, _)| s.starts_with(name) && (!attribute || len == name.len()))
        .map(|(name, c)| (*c, name.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start(name: &str, attrs: &[(&str, &str)]) -> Token<'static> {
        Token::Start { name: name.into(), attrs: attrs.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect(), self_closing: false }
    }

    fn all(html: &str) -> Vec<Token<'_>> {
        tokens(html).collect()
    }

    fn texts(list: &[&'static str]) -> Vec<Token<'static>> {
        list.iter().map(|t| Token::Text(Cow::Borrowed(*t))).collect()
    }

    #[test]
    fn tags_attributes_and_text() {
        assert_eq!(
            all("<P Class=x title='a b' data-x=\"&amp;&lt;\" checked>Hi &amp; bye</p>"),
            [
                start("p", &[("class", "x"), ("title", "a b"), ("data-x", "&<"), ("checked", "")]),
                Token::Text("Hi & bye".into()),
                Token::End("p".into())
            ]
        );
        assert_eq!(all("<br/>"), [Token::Start { name: "br".into(), attrs: vec![], self_closing: true }]);
    }

    #[test]
    fn the_first_of_a_repeated_attribute_wins_and_odd_names_stay_names() {
        assert_eq!(all("<a href=1 HREF=2>"), [start("a", &[("href", "1")])]);
        assert_eq!(all("<a =x a/b=c>"), [start("a", &[("=x", ""), ("a", ""), ("b", "c")])]);
        assert_eq!(all("<img src=x\nonerror=`y`>"), [start("img", &[("src", "x"), ("onerror", "`y`")])]);
        assert_eq!(all("<img src=\"x\"onerror=y>"), [start("img", &[("src", "x"), ("onerror", "y")])]);
    }

    #[test]
    fn a_tag_cut_off_by_the_end_is_dropped() {
        assert_eq!(all("a<script"), texts(&["a"]));
        assert_eq!(all("a<img src=\"x"), texts(&["a"]));
        assert_eq!(all("a</b"), texts(&["a"]));
    }

    #[test]
    fn raw_text_runs_to_its_end_tag_or_to_the_end() {
        assert_eq!(
            all("<script>a<b>c</scriptx></SCRIPT >d"),
            [start("script", &[]), Token::Text("a<b>c</scriptx>".into()), Token::End("script".into()), Token::Text("d".into())]
        );
        assert_eq!(all("<style>p{}<p>x"), [start("style", &[]), Token::Text("p{}<p>x".into())]);
        assert_eq!(all("<plaintext></plaintext>x"), [start("plaintext", &[]), Token::Text("</plaintext>x".into())]);
    }

    #[test]
    fn comments_doctypes_and_bogus_markup_are_skipped() {
        assert_eq!(all("<!-->a<!--->b<!-- x -->c<!-- y --!>d<!DOCTYPE html>e<?xml?>f</ x>g</>h"), texts(&["a", "b", "c", "d", "e", "f", "g", "h"]));
        assert_eq!(all("a<!-- never closed <b>"), texts(&["a"]));
        assert_eq!(all("<![CDATA[<b>]]>x"), texts(&["]]>x"]));
        assert_eq!(all("1 < 2 <3 </"), texts(&["1 ", "<", " 2 ", "<", "3 ", "</"]));
    }

    #[test]
    fn references_decode_as_a_browser_decodes_them() {
        assert_eq!(decode("&#106;&#x6A;&#X6a;&#0000106avascript&colon;", true), "jjjjavascript:");
        assert_eq!(decode("&#0;&#x110000;&#99999999999999;\0", false), "\u{FFFD}\u{FFFD}\u{FFFD}\u{FFFD}");
        assert_eq!(decode("&amp &ampx &unknown; &; &# &nbsp;", false), "& &x &unknown; &; &# \u{a0}");
        assert_eq!(decode("it&#146;s &#150; &#x80;5 &#129;", false), "it\u{2019}s \u{2013} \u{20AC}5 \u{81}");
        assert_eq!(decode("?a=1&amp=2&ampx", true), "?a=1&amp=2&ampx");
    }
}
