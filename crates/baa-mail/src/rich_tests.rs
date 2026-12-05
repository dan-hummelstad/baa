use super::*;
use crate::html::{tokens, Token};

const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

/// The draft's HTML cleaned, its pictures still `data:`.
fn clean(html: &str) -> String {
    rewrite(html, |src| match picture(src) {
        Some(_) => Some(src.trim_matches(|c: char| c <= ' ').to_owned()),
        None => url(src, IMAGE_SCHEMES),
    })
}

fn png() -> String {
    format!("data:image/png;base64,{PNG}")
}

const HOSTILE: &[&str] = &[
    "<script>alert(1)</script>after",
    "before<script",
    "before<script>alert(1)",
    "<scr<script>ipt>alert(1)</script>",
    "<img src=x onerror=alert(1)>",
    "<img src=\"https://x.example/a.png\"onerror=alert(1)>",
    "<img src=`https://x.example/a.png` onerror=`alert(1)`>",
    "<img\nsrc=\"https://x.example/a.png\"\nonerror\n=\nalert(1)>",
    "<IMG SRC=\"https://x.example/a.png\" OnErRoR=alert(1) oNcLiCk=\"x\">",
    "<svg><script>alert(1)</script></svg>after",
    "<svg/onload=alert(1)>after",
    "<math><mtext><style><img src=x onerror=alert(1)></style></mtext></math>after",
    "<noscript><p title=\"</noscript><img src=x onerror=alert(1)>\"></noscript>",
    "<!--><script>alert(1)</script>-->",
    "<![CDATA[<script>alert(1)</script>]]>",
    "<a href=\"jav&#x09;ascript:alert(1)\">a</a>",
    "<a href=\"&#0000106avascript:alert(1)\">a</a>",
    "<a href=\"javascript&colon;alert(1)\">a</a>",
    "<a href=\" javascript:alert(1)\">a</a>",
    "<a href=\"\u{1}javascript:alert(1)\">a</a>",
    "<a href=\"JaVaScRiPt:alert(1)\">a</a>",
    "<a href=\"java\nscript:alert(1)\">a</a>",
    "<a href=\"vbscript:x\">a</a><a href=\"file:///etc/passwd\">b</a><a href=\"blob:https://x/1\">c</a><a href=\"data:text/html,<script>\">d</a>",
    "<a href=\"//evil.example/\">a</a><a href=\"/relative\">b</a>",
    "a\0b<scr\0ipt>c</scr\0ipt>",
    "<style>p{color:red}",
    "<style>",
    "<a/href=\"https://x.example/\"/onclick=x>a</a>",
    "<a href=https://x.example/ =onclick=x on=click>a</a>",
    "<a href=\"https://x.example/\" href=\"javascript:alert(1)\">a</a>",
    "<a href=\"javascript:alert(1)\" href=\"https://x.example/\">a</a>",
    "<div style=\"background:url(https://x.example/a)\">a</div>",
    "<div style=\"background:u/**/rl(https://x.example/a); color: red\">a</div>",
    "<div style=\"background:\\75 rl(https://x.example/a)\">a</div>",
    "<div style=\"width: expression(alert(1))\">a</div>",
    "<div style=\"behavior: url(x.htc); -moz-binding: url(x)\">a</div>",
    "<div style=\"position: fixed; top: 0\">a</div>",
    "<div style=\"position:AbSoLuTe\">a</div>",
    "<div style='font-family: \"a;b\"; color: red'>a</div>",
    "<div style=\"color: red; background: '\">a</div>",
    "<div style=\"@import 'x'; color: blue\">a</div>",
    "<div style=\"color: re\\64 ; background: \\\\\">a</div>",
    "<form action=\"https://x.example/\"><input name=a><button>Go</button><select><option>x</option></select><textarea>t</textarea>kept</form>",
    "<iframe src=\"https://x.example/\"></iframe><frame src=x><object data=x>o</object><embed src=x>",
    "<base href=\"https://x.example/\"><link rel=stylesheet href=x><meta http-equiv=refresh content=\"0;url=x\">",
    "<p class=\"x\" id=\"y\" contenteditable=\"true\" srcdoc=\"<script>\" onmouseover=\"x\">p</p>",
    "<b><i>unclosed",
    "</div></blockquote></p>stray",
    "<table><tr><td>a<td>b<tr><td>c</table>",
    "<ul><li>a<li>b</ul>",
    "<p>a<p>b<div>c</div>",
    "<a href=\"https://x.example/1\">a<a href=\"https://x.example/2\">b</a>",
    "<img src=\"data:image/svg+xml;base64,PHN2Zy8+\"><img src=\"data:text/html;base64,PHNjcmlwdD4=\">",
    "<img src=\"data:image/png;base64,***\"><img src=\"data:image/png,raw\">",
    "<img src=\"data:image/png;base64,iVBORw0KGgo=\" alt=\"\\\"><script>\">",
    "<font face=\"Arial;color:red\" color=\"red;x\" size=\"9\">f</font><td width=\"100px\" align=\"evil\">",
    "<p title=\"&quot;&gt;&lt;script&gt;\">t</p>",
    "<plaintext><b>all of this</b>",
    "<xmp><script>alert(1)</script></xmp>",
    "&lt;script&gt;alert(1)&lt;/script&gt;",
];

fn names(html: &str) -> Vec<(String, Vec<String>)> {
    tokens(html)
        .filter_map(|t| match t {
            Token::Start { name, attrs, .. } => Some((name, attrs.into_iter().map(|(n, _)| n).collect())),
            Token::End(name) => Some((name, Vec::new())),
            Token::Text(_) => None,
        })
        .collect()
}

#[test]
fn cleaning_twice_changes_nothing() {
    for input in HOSTILE {
        let once = clean(input);
        assert_eq!(clean(&once), once, "{input}");
    }
}

#[test]
fn what_is_left_has_only_allowed_names() {
    for input in HOSTILE {
        let cleaned = clean(input);
        for (element_name, attrs) in names(&cleaned) {
            let (_, own) = element(&element_name).unwrap_or_else(|| panic!("{element_name} from {input}: {cleaned}"));
            for attr in attrs {
                assert!(GLOBAL.contains(&attr.as_str()) || own.contains(&attr.as_str()), "{attr} on {element_name} from {input}: {cleaned}");
            }
        }
        let lower = cleaned.to_ascii_lowercase();
        for bad in ["<script", "<style", "<svg", "<iframe", "<form", "<input", "javascript", "vbscript", "onerror", "onclick", "url(", "expression", "position: fixed"] {
            assert!(!lower.contains(bad), "{bad} from {input}: {cleaned}");
        }
    }
}

#[test]
fn script_and_its_relatives_go_with_their_content() {
    assert_eq!(clean("<script>alert(1)</script>after"), "after");
    assert_eq!(clean("before<script"), "before");
    assert_eq!(clean("before<script>alert(1)<p>more"), "before");
    assert_eq!(clean("<scr<script>ipt>alert(1)</script>"), "ipt&gt;alert(1)");
    assert_eq!(clean("<svg><script>alert(1)</script></svg>after"), "after");
    assert_eq!(clean("<svg/onload=alert(1)>after"), "", "not self-closing: the rest is inside it");
    assert_eq!(clean("<svg/>after"), "after");
    assert_eq!(clean("<math><mtext><style><img src=x onerror=alert(1)></style></mtext></math>after"), "after");
    assert_eq!(clean("<noscript><p title=\"</noscript><img src=x onerror=alert(1)>\"></noscript>"), "&quot;&gt;");
    assert_eq!(clean("<!--><script>alert(1)</script>-->"), "--&gt;");
    assert_eq!(clean("<style>p{color:red}"), "");
    assert_eq!(clean("<html><head><title>t</title><body><p>kept</p></body></html>"), "<p>kept</p>", "an unclosed head loses nothing after it");
    assert_eq!(clean("<head><script>alert(1)</script><meta charset=utf-8><p>kept"), "<p>kept</p>");
    assert_eq!(clean("<plaintext><b>all of this</b>"), "");
    assert_eq!(clean("<xmp><script>alert(1)</script></xmp>x"), "x");
    assert_eq!(clean("<select><option>x</option></select><textarea>t</textarea><button>b</button>kept"), "kept");
    assert_eq!(clean("<form action=\"https://x.example/\"><input name=a>kept</form>"), "kept");
    assert_eq!(clean("<iframe src=x>i</iframe><frame src=x><object>o</object><embed src=x><base href=x><link href=x><meta charset=x>k"), "k");
}

#[test]
fn attributes_outside_the_list_go() {
    assert_eq!(
        clean("<p class=\"x\" id=\"y\" contenteditable=\"true\" srcdoc=\"z\" onmouseover=\"x\" OnClick=\"y\" title=\"t\">p</p>"),
        "<p title=\"t\">p</p>"
    );
    assert_eq!(clean("<img src=\"https://x.example/a.png\"\nonerror=alert(1) alt=\"A\" width=\"20\" height=\"10%\">"), "<img src=\"https://x.example/a.png\" alt=\"A\" width=\"20\" height=\"10%\">");
    assert_eq!(clean("<a href=\"https://x.example/1\" href=\"javascript:x\">a</a>"), "<a href=\"https://x.example/1\">a</a>");
    assert_eq!(clean("<a href=\"javascript:x\" href=\"https://x.example/1\">a</a>"), "<a>a</a>");
    assert_eq!(
        clean("<font face=\"Arial;color:red\" color=\"red;x\" size=\"9\">f</font><table><tr><td width=\"100px\" align=\"evil\" valign=\"TOP\" colspan=\"2\">c</td></tr></table>"),
        "<font>f</font><table><tr><td valign=\"top\" colspan=\"2\">c</td></tr></table>"
    );
    assert_eq!(clean("<font face=\"'Times New Roman', serif\" color=\"#ff0000\" size=\"+2\">f</font>"), "<font face=\"'Times New Roman', serif\" color=\"#ff0000\" size=\"+2\">f</font>");
    assert_eq!(clean("<ol start=\"3\" type=\"A\"><li>x</li></ol><ul type=\"Square\"><li>y</li></ul>"), "<ol start=\"3\" type=\"A\"><li>x</li></ol><ul type=\"square\"><li>y</li></ul>");
    assert_eq!(clean("<p dir=\"rtl\" lang=\"he-IL\" align=\"center\">x</p>"), "<p dir=\"rtl\" lang=\"he-IL\" align=\"center\">x</p>");
}

#[test]
fn text_and_values_are_escaped_again() {
    assert_eq!(clean("&lt;script&gt;alert(1)&lt;/script&gt; &amp; \""), "&lt;script&gt;alert(1)&lt;/script&gt; &amp; &quot;");
    assert_eq!(clean("<p title=\"&quot;&gt;&lt;script&gt;\">t</p>"), "<p title=\"&quot;&gt;&lt;script&gt;\">t</p>");
    assert_eq!(clean("a\0b"), "a\u{FFFD}b");
}

#[test]
fn only_web_and_mail_links_keep_their_address() {
    for bad in [
        "jav&#x09;ascript:alert(1)",
        "&#0000106avascript:alert(1)",
        "javascript&colon;alert(1)",
        " javascript:alert(1)",
        "\u{1}javascript:alert(1)",
        "JaVaScRiPt:alert(1)",
        "java\nscript:alert(1)",
        "java\u{1}script:alert(1)",
        "vbscript:x",
        "file:///etc/passwd",
        "blob:https://x.example/1",
        "data:text/html,x",
        "//evil.example/",
        "/relative",
        "cid:a@x",
        "",
    ] {
        assert_eq!(clean(&format!("<a href=\"{bad}\">text</a>")), "<a>text</a>", "{bad}");
    }
    for good in ["https://x.example/a?b=1&amp;c=2", "http://x.example/", "mailto:a@x.example", "HTTPS://X.example/"] {
        assert_eq!(clean(&format!("<a href=\"{good}\">t</a>")), format!("<a href=\"{good}\">t</a>"));
    }
    assert_eq!(clean("<a href=\" https://x.example/ \">t</a>"), "<a href=\"https://x.example/\">t</a>");
}

#[test]
fn only_web_cid_and_accepted_data_pictures_stay() {
    assert_eq!(clean(&format!("<img src=\"{}\" alt=\"dot\">", png())), format!("<img src=\"{}\" alt=\"dot\">", png()));
    for kind in ["jpeg", "gif", "webp", "PNG"] {
        let src = format!("data:image/{kind};base64,{PNG}");
        assert_eq!(clean(&format!("<img src=\"{src}\">")), format!("<img src=\"{src}\">"));
    }
    for bad in [
        "data:image/svg+xml;base64,PHN2Zy8+",
        "data:text/html;base64,PHNjcmlwdD4=",
        "data:application/octet-stream;base64,AAAA",
        "data:image/png;base64,***",
        "data:image/png;base64,",
        "data:image/png,raw",
        "javascript:alert(1)",
        "x",
        "file:///a.png",
    ] {
        assert_eq!(clean(&format!("a<img src=\"{bad}\" alt=\"x\">b")), "ab", "{bad}");
    }
    assert_eq!(clean("<img src=\"cid:a@x\">"), "<img src=\"cid:a@x\">");
    assert_eq!(clean("<img alt=\"no source\">"), "");
}

#[test]
fn style_keeps_its_look_and_loses_what_loads_or_covers() {
    let style = |s: &str| clean(&format!("<span style=\"{s}\">x</span>"));
    assert_eq!(style("color: red; FONT-SIZE:14px;; font-family: 'Segoe UI', Arial"), "<span style=\"color: red; font-size: 14px; font-family: 'Segoe UI', Arial\">x</span>");
    for bad in [
        "background:url(https://x.example/a)",
        "background:URL( 'https://x.example/a')",
        "background:u/**/rl(https://x.example/a)",
        "background:\\75 rl(https://x.example/a)",
        "background:\\75rl(x)",
        "width: expression(alert(1))",
        "behavior: url(x.htc)",
        "-moz-binding: url(x)",
        "@import 'x'",
        "position: fixed",
        "position:AbSoLuTe",
        "position: sticky",
        "content: '\\\\'",
        "background: image-set('x.png' 1x)",
        "background: java\\73 cript:x",
        "color: \\2f* x",
    ] {
        assert_eq!(style(bad), "<span>x</span>", "{bad}");
    }
    assert_eq!(style("color: red; background: url(x); margin: 0"), "<span style=\"color: red; margin: 0\">x</span>");
    assert_eq!(style("font-family: &quot;a;b&quot;; color: red"), "<span style=\"font-family: &quot;a;b&quot;; color: red\">x</span>");
    assert_eq!(style("color: red /* never closed; margin: 0"), "<span style=\"color: red\">x</span>");
    assert_eq!(style("color: red; background: '"), "<span style=\"color: red\">x</span>");
    assert_eq!(style("color: re\\64 ; position: relative"), "<span style=\"color: red; position: relative\">x</span>");
}

#[test]
fn the_output_nests_and_closes() {
    assert_eq!(clean("<b><i>unclosed"), "<b><i>unclosed</i></b>");
    assert_eq!(clean("</div></blockquote></p>stray"), "stray");
    assert_eq!(clean("<b>a<i>b</b>c</i>"), "<b>a<i>b</i></b>c");
    assert_eq!(clean("<table><tr><td>a<td>b<tr><td>c</table>"), "<table><tr><td>a</td><td>b</td></tr><tr><td>c</td></tr></table>");
    assert_eq!(clean("<ul><li>a<li>b<ul><li>c</ul></ul>"), "<ul><li>a</li><li>b<ul><li>c</li></ul></li></ul>");
    assert_eq!(clean("<p>a<p>b<div>c</div>"), "<p>a</p><p>b</p><div>c</div>");
    assert_eq!(clean("<h1>a<h2>b</h2>"), "<h1>a</h1><h2>b</h2>");
    assert_eq!(clean("<a href=\"https://x.example/1\">a<a href=\"https://x.example/2\">b</a>"), "<a href=\"https://x.example/1\">a</a><a href=\"https://x.example/2\">b</a>");
    assert_eq!(clean("<blockquote type=\"cite\"><custom-el>kept <x-y>text</x-y></custom-el></blockquote>"), "<blockquote type=\"cite\">kept text</blockquote>");
    let deep = "<div>".repeat(1000) + "x";
    let cleaned = clean(&deep);
    assert_eq!(cleaned.matches("<div>").count(), MAX_DEPTH);
    assert_eq!(cleaned.matches("</div>").count(), MAX_DEPTH);
}

#[test]
fn five_megabytes_clean_in_linear_time() {
    let unit = "<p style=\"color: red\">Hello <b>there</b> &amp; <a href=\"https://x.example/\">a link</a><img src=x onerror=y></p><!-- c --><script>x</script>";
    let html = unit.repeat((5 << 20) / unit.len());
    let started = std::time::Instant::now();
    let cleaned = clean(&html);
    let text = crate::plain::text(&cleaned);
    assert!(started.elapsed() < std::time::Duration::from_secs(if cfg!(debug_assertions) { 20 } else { 3 }), "{:?}", started.elapsed());
    assert!(cleaned.len() > 1 << 20 && text.len() > 1 << 20);
    let unclosed = "<a title=\"".repeat(200_000) + &"<!--".repeat(200_000) + &"</x".repeat(200_000);
    let started = std::time::Instant::now();
    let _ = clean(&unclosed);
    let _ = clean(&format!("<style>{}", "</styl".repeat(500_000)));
    let attributes: String = (0..200_000).map(|n| format!(" a{n}")).collect();
    assert_eq!(clean(&format!("<p{attributes} dir=rtl>x</p>")), "<p>x</p>", "attributes past the cap are lost");
    let deep = "<blockquote><ul><li>".repeat(300) + &"<br>x".repeat(20_000);
    assert!(crate::plain::text(&clean(&deep)).len() < 4 << 20, "nesting does not multiply every line");
    assert!(started.elapsed() < std::time::Duration::from_secs(if cfg!(debug_assertions) { 20 } else { 3 }), "{:?}", started.elapsed());
}

#[test]
fn outgoing_moves_each_distinct_picture_into_one_cid_part() {
    let other = "R0lGODlhAQABAAAAACw=";
    let html = format!(
        "<p>a<img src=\"{}\" alt=\"one\" width=\"10\" height=\"20\"></p><img src=\"{}\"><img src=\"data:image/gif;base64,{other}\"><img src=\"data:image/svg+xml;base64,PHN2Zy8+\">",
        png(),
        png()
    );
    let mut n = 0;
    let out = outgoing(&html, || {
        n += 1;
        format!("p{n}@here.example")
    });
    assert_eq!(out.pictures.len(), 2);
    assert_eq!((out.pictures[0].cid.as_str(), out.pictures[0].mime), ("p1@here.example", "image/png"));
    assert_eq!((out.pictures[1].cid.as_str(), out.pictures[1].mime), ("p2@here.example", "image/gif"));
    assert_eq!(out.pictures[0].bytes, base64::engine::general_purpose::STANDARD.decode(PNG).unwrap());
    assert_eq!(out.pictures[0].file_name(1), "image1.png");
    assert_eq!(out.html.matches("src=\"cid:p1@here.example\"").count(), 2);
    assert!(out.html.contains("<img src=\"cid:p1@here.example\" alt=\"one\" width=\"10\" height=\"20\">"), "{}", out.html);
    assert!(!out.html.contains("data:") && !out.html.contains("svg"), "{}", out.html);
    assert!(out.html.starts_with("<!DOCTYPE html><html><head><meta http-equiv=\"Content-Type\" content=\"text/html; charset=utf-8\"></head><body><div style=\""));
    assert!(out.html.ends_with("</div></body></html>"));
    assert_eq!(out.text, "a[one]\n\n[picture][picture]");
}
