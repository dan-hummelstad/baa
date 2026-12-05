//! The text/plain alternative of outgoing mail, written from the cleaned HTML: the editor's
//! `innerText` loses the lists, quotes and links.

use crate::html::{tokens, Token};

pub(crate) fn text(html: &str) -> String {
    let mut w = Writer { line_start: true, ..Writer::default() };
    for token in tokens(html) {
        match token {
            Token::Text(t) if w.pre > 0 => {
                for (i, line) in t.split('\n').enumerate() {
                    if i > 0 {
                        w.newlines += 1;
                    }
                    w.put(line);
                }
            }
            Token::Text(t) => {
                if t.starts_with(|c: char| c.is_ascii_whitespace()) {
                    w.space = true;
                }
                for (i, word) in t.split_ascii_whitespace().enumerate() {
                    if i > 0 {
                        w.space = true;
                    }
                    w.put(&word.replace('\u{a0}', " "));
                }
                if t.ends_with(|c: char| c.is_ascii_whitespace()) {
                    w.space = true;
                }
            }
            Token::Start { name, attrs, .. } => w.start(&name, &attrs),
            Token::End(name) => w.end(&name),
        }
    }
    w.out.truncate(w.out.trim_end().len());
    w.out
}

/// Set apart from what is around them by a blank line.
/// The deepest quote or list a line is marked for. A stranger's message can nest hundreds, and
/// every line would then carry them all.
const MAX_PREFIX: usize = 16;

const PARAGRAPHS: &[&str] = &["h1", "h2", "h3", "h4", "h5", "h6", "p", "table", "dl", "address", "center"];

#[derive(Default)]
struct Writer {
    out: String,
    /// `None` for bullets, else the next number.
    lists: Vec<Option<u32>>,
    quote: usize,
    pre: usize,
    newlines: usize,
    /// The quote depth for the blank lines of `newlines`: the shallower of before and after.
    break_quote: usize,
    line_start: bool,
    space: bool,
    marker: Option<String>,
    cell: bool,
    /// Each open link's address, and where its text starts once some is written.
    links: Vec<(String, Option<usize>)>,
}

impl Writer {
    fn block(&mut self, n: usize) {
        if self.newlines == 0 {
            self.break_quote = self.quote;
        }
        self.break_quote = self.break_quote.min(self.quote);
        self.newlines = self.newlines.max(n);
    }

    fn put(&mut self, s: &str) {
        if s.is_empty() {
            return;
        }
        if self.out.is_empty() {
            self.newlines = 0;
        }
        for i in 0..self.newlines {
            if i > 0 {
                self.out.push_str(&">".repeat(self.break_quote.min(MAX_PREFIX)));
            }
            self.out.push('\n');
            self.line_start = true;
        }
        self.newlines = 0;
        if self.line_start {
            self.out.push_str(&"> ".repeat(self.quote.min(MAX_PREFIX)));
            let depth = self.lists.len().min(MAX_PREFIX);
            match self.marker.take() {
                Some(marker) => {
                    self.out.push_str(&"  ".repeat(depth.saturating_sub(1)));
                    self.out.push_str(&marker);
                }
                None => self.out.push_str(&"  ".repeat(depth)),
            }
            self.line_start = false;
        } else if self.space {
            self.out.push(' ');
        }
        self.space = false;
        for link in &mut self.links {
            link.1.get_or_insert(self.out.len());
        }
        self.out.push_str(s);
    }

    fn start(&mut self, name: &str, attrs: &[(String, String)]) {
        let attr = |n: &str| attrs.iter().find(|(a, _)| a == n).map(|(_, v)| v.as_str());
        match name {
            _ if PARAGRAPHS.contains(&name) => self.block(2),
            "div" | "tr" | "dt" | "dd" | "caption" => self.block(1),
            "pre" => {
                self.block(2);
                self.pre += 1;
            }
            "blockquote" => {
                self.block(2);
                self.quote += 1;
            }
            "ul" | "ol" => {
                self.block(if self.lists.is_empty() { 2 } else { 1 });
                let first = attr("start").and_then(|s| s.parse().ok()).unwrap_or(1);
                self.lists.push((name == "ol").then_some(first));
            }
            "li" => {
                self.block(1);
                self.marker = Some(match self.lists.last_mut() {
                    Some(Some(n)) => {
                        *n += 1;
                        format!("{}. ", *n - 1)
                    }
                    _ => "- ".into(),
                });
            }
            "br" => {
                if self.newlines == 0 {
                    self.break_quote = self.quote;
                }
                self.newlines += 1;
                self.space = false;
            }
            "hr" => {
                self.block(1);
                self.put(&"-".repeat(30));
                self.block(1);
            }
            "td" | "th" => {
                if self.cell {
                    self.space = true;
                    self.put("|");
                    self.space = true;
                }
                self.cell = true;
            }
            "img" => {
                let alt = attr("alt").map(str::trim).filter(|a| !a.is_empty()).unwrap_or("picture");
                self.put(&format!("[{alt}]"));
            }
            "a" => self.links.push((attr("href").unwrap_or_default().to_owned(), None)),
            _ => {}
        }
        if name == "tr" {
            self.cell = false;
        }
    }

    fn end(&mut self, name: &str) {
        match name {
            _ if PARAGRAPHS.contains(&name) => self.block(2),
            "div" | "tr" | "li" | "dt" | "dd" | "caption" => self.block(1),
            "pre" => {
                self.pre = self.pre.saturating_sub(1);
                self.block(2);
            }
            "blockquote" => {
                self.quote = self.quote.saturating_sub(1);
                self.block(2);
            }
            "ul" | "ol" => {
                self.lists.pop();
                self.block(if self.lists.is_empty() { 2 } else { 1 });
            }
            "a" => {
                let Some((href, start)) = self.links.pop() else { return };
                let shown = start.map_or("", |s| self.out[s..].trim());
                let same = shown == href || href.strip_prefix("mailto:").is_some_and(|a| a == shown);
                if !href.is_empty() && !same {
                    self.space = !shown.is_empty();
                    self.put(&format!("<{href}>"));
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::text;

    #[test]
    fn headings_and_paragraphs_are_set_apart_by_a_blank_line() {
        assert_eq!(text("<h1>Title</h1><p>One  two\nthree</p><p>Four<br>five</p>"), "Title\n\nOne two three\n\nFour\nfive");
        assert_eq!(text("<div>a</div><div>b</div>"), "a\nb");
        assert_eq!(text("a &amp; b&nbsp;c &lt;d&gt;"), "a & b c <d>");
    }

    #[test]
    fn lists_have_markers_and_nest_indented() {
        assert_eq!(
            text("<ul><li>a</li><li>b<ol start=\"3\"><li>c</li><li>d</li></ol></li><li>e</li></ul><p>after</p>"),
            "- a\n- b\n  3. c\n  4. d\n- e\n\nafter"
        );
    }

    #[test]
    fn quotes_are_prefixed_on_every_line_and_nest() {
        assert_eq!(
            text("<p>Hi</p><blockquote type=\"cite\"><p>one</p><p>two</p><blockquote>deep</blockquote></blockquote><p>bye</p>"),
            "Hi\n\n> one\n>\n> two\n>\n> > deep\n\nbye"
        );
    }

    #[test]
    fn links_show_their_address_unless_the_text_is_it() {
        assert_eq!(text("<a href=\"https://x.example/\">the site</a>."), "the site <https://x.example/>.");
        assert_eq!(text("<a href=\"https://x.example/\">https://x.example/</a>"), "https://x.example/");
        assert_eq!(text("<a href=\"mailto:a@x.example\">a@x.example</a>"), "a@x.example");
        assert_eq!(text("<a>no address</a>"), "no address");
    }

    #[test]
    fn pictures_rules_tables_and_pre() {
        assert_eq!(text("x <img src=\"cid:a\" alt=\"Logo\"> <img src=\"cid:b\">"), "x [Logo] [picture]");
        assert_eq!(text("a<hr>b"), "a\n------------------------------\nb");
        assert_eq!(
            text("<table><tr><th>Name</th><th>Qty</th></tr><tr><td>Tea</td><td>2</td></tr></table>"),
            "Name | Qty\nTea | 2"
        );
        assert_eq!(text("<p>x</p><pre>  a  b\n    c</pre>"), "x\n\n  a  b\n    c");
    }
}
