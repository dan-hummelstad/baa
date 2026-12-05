use super::*;
use base64::Engine;
use mail_parser::{MessageParser, MessagePart, PartKind};
use std::path::PathBuf;
use std::time::Duration;

const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
const GIF: &str = "R0lGODlhAQABAAAAACw=";

fn me() -> Address {
    Address { name: "Me".into(), email: "me@here.org".into() }
}

fn draft(html: &str, attachments: Vec<PathBuf>) -> Draft {
    Draft {
        to: vec![Address { name: String::new(), email: "bo@there.org".into() }],
        subject: "Pictures".into(),
        html: html.into(),
        text: "typed".into(),
        attachments,
        ..Draft::new(AccountId(1))
    }
}

fn build(d: &Draft) -> Vec<u8> {
    rfc822(d, &me(), None, UNIX_EPOCH + Duration::from_secs(1_700_000_000)).unwrap()
}

fn tree(p: &MessagePart) -> String {
    let t = p.content_type().map(|t| format!("{}/{}", t.ctype(), t.subtype().unwrap_or_default())).unwrap_or_default();
    match p.kind() {
        PartKind::Multipart => format!("{t}({})", p.children().map(|c| tree(&c)).collect::<Vec<_>>().join(",")),
        _ => t,
    }
}

fn shape(raw: &[u8]) -> String {
    tree(&MessageParser::new().parse(raw).unwrap().root_part())
}

fn pdf() -> (PathBuf, PathBuf) {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("baa-rich-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("report.pdf");
    std::fs::write(&path, b"%PDF-1.4 test").unwrap();
    (dir, path)
}

fn picture_html() -> String {
    format!("<p>Look:</p><img src=\"data:image/png;base64,{PNG}\" alt=\"dot\" width=\"1\" height=\"1\"><img src=\"data:image/png;base64,{PNG}\">")
}

#[test]
fn each_combination_has_its_mime_tree() {
    let (dir, path) = pdf();
    assert_eq!(shape(&build(&draft("", vec![]))), "text/plain");
    assert_eq!(shape(&build(&draft("", vec![path.clone()]))), "multipart/mixed(text/plain,application/pdf)");
    assert_eq!(shape(&build(&draft("<p>hi</p>", vec![]))), "multipart/alternative(text/plain,text/html)");
    assert_eq!(shape(&build(&draft(&picture_html(), vec![]))), "multipart/alternative(text/plain,multipart/related(text/html,image/png))");
    assert_eq!(
        shape(&build(&draft(&picture_html(), vec![path]))),
        "multipart/mixed(multipart/alternative(text/plain,multipart/related(text/html,image/png)),application/pdf)"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_picture_used_twice_is_one_inline_part_and_reads_back_as_the_same_bytes() {
    let html = format!("{}<img src=\"data:image/gif;base64,{GIF}\">", picture_html());
    let raw = build(&draft(&html, vec![]));
    let m = MessageParser::new().parse(&raw).unwrap();
    let pictures: Vec<_> = m.parts().filter(|p| p.content_type().is_some_and(|t| t.ctype() == "image")).collect();
    assert_eq!(pictures.len(), 2);
    let png = base64::engine::general_purpose::STANDARD.decode(PNG).unwrap();
    assert_eq!(pictures[0].decoded().as_ref(), png.as_slice());
    let disposition = pictures[0].content_disposition().unwrap();
    assert_eq!((disposition.ctype(), disposition.attribute("filename")), ("inline", Some("image1.png")));
    assert_eq!(pictures[1].content_disposition().unwrap().attribute("filename"), Some("image2.gif"));
    let cid = pictures[0].content_id().unwrap();
    assert!(cid.ends_with("@here.org") && cid.len() > 30, "{cid}");
    assert!(!String::from_utf8_lossy(&raw).contains(&std::process::id().to_string()));
    let html_part = m.body_html(0).unwrap();
    assert_eq!(html_part.matches(&format!("src=\"cid:{cid}\"")).count(), 2, "{html_part}");
    assert!(!html_part.contains("data:"));

    let read = crate::mime::body(&raw);
    assert_eq!(read.html.matches(&format!("data:image/png;base64,{PNG}")).count(), 2, "{}", read.html);
    assert!(read.attachments.is_empty(), "inline pictures are not attachments");
}

#[test]
fn svg_other_data_and_bad_base64_never_become_parts() {
    let html = "<p>x</p><img src=\"data:image/svg+xml;base64,PHN2Zy8+\"><img src=\"data:text/html;base64,PHNjcmlwdD4=\"><img src=\"data:image/png;base64,!!!\">";
    let raw = build(&draft(html, vec![]));
    assert_eq!(shape(&raw), "multipart/alternative(text/plain,text/html)");
    let lower = String::from_utf8_lossy(&raw).to_lowercase();
    assert!(!lower.contains("svg") && !lower.contains("<img") && !lower.contains("data:"), "{lower}");
}

#[test]
fn the_html_part_is_cleaned_and_the_text_part_written_from_it() {
    let raw = build(&draft("<h1>Plan</h1><ul><li>one</li></ul><script>alert(1)</script><a href=\"javascript:x\" onclick=\"y\">link</a>", vec![]));
    let m = MessageParser::new().parse(&raw).unwrap();
    let html = m.body_html(0).unwrap();
    assert!(!html.contains("script") && !html.contains("javascript") && !html.contains("onclick"), "{html}");
    assert!(html.contains(&format!("<body><div style=\"{}\"><h1>Plan</h1>", rich::BODY_STYLE)), "{html}");
    assert_eq!(m.body_text(0).unwrap().replace("\r\n", "\n").trim_end(), "Plan\n\n- one\n\nlink");
    let only_pictures = build(&draft(&format!("<img src=\"data:image/png;base64,{PNG}\">"), vec![]));
    assert_eq!(MessageParser::new().parse(&only_pictures).unwrap().body_text(0).unwrap().trim(), "[picture]");
    let empty = build(&draft("<br>", vec![]));
    assert_eq!(MessageParser::new().parse(&empty).unwrap().body_text(0).unwrap().trim(), "typed", "the typed text when the HTML gives none");
}

#[test]
fn every_line_stays_within_the_limit() {
    let long = format!("<p>{}</p><p>{}</p>", "word ".repeat(5000), "x".repeat(20_000));
    let big = vec![7u8; 300_000];
    let html = format!("{long}<img src=\"data:image/jpeg;base64,{}\">", base64::engine::general_purpose::STANDARD.encode(&big));
    let raw = build(&draft(&html, vec![]));
    let longest = raw.split(|b| *b == b'\n').map(|l| l.strip_suffix(b"\r").unwrap_or(l).len()).max().unwrap();
    assert!(longest <= 78, "{longest}");
    let m = MessageParser::new().parse(&raw).unwrap();
    assert!(m.parts().any(|p| p.decoded().as_ref() == big.as_slice()));
}

#[test]
fn a_picture_over_ten_megabytes_is_refused_and_still_counted() {
    let big = vec![1u8; rich::MAX_PICTURE + 1];
    let d = draft(&format!("<img src=\"data:image/png;base64,{}\">", base64::engine::general_purpose::STANDARD.encode(&big)), vec![]);
    assert_eq!(rfc822(&d, &me(), None, SystemTime::now()), Err(Error::PictureTooLarge(big.len() as u64)));
    assert!(size(&d).unwrap() > big.len() as u64 * 4 / 3);
    let at_limit = vec![1u8; rich::MAX_PICTURE];
    let d = draft(&format!("<img src=\"data:image/png;base64,{}\">", base64::engine::general_purpose::STANDARD.encode(&at_limit)), vec![]);
    assert!(rfc822(&d, &me(), None, SystemTime::now()).is_ok());
}

#[test]
fn the_size_is_a_little_over_what_is_built() {
    let (dir, path) = pdf();
    std::fs::write(&path, vec![9u8; 2_000_000]).unwrap();
    let pixels = base64::engine::general_purpose::STANDARD.encode(vec![3u8; 1_000_000]);
    for d in [
        draft("", vec![]),
        draft("<p>hi</p>", vec![]),
        draft(&format!("{}<img src=\"data:image/webp;base64,{pixels}\">", picture_html()), vec![path.clone()]),
    ] {
        let (built, counted) = (build(&d).len() as u64, size(&d).unwrap());
        assert!(counted >= built && counted <= built + built / 20 + 8192, "{built} {counted}");
    }
    assert!(size(&draft("", vec![dir.join("gone.pdf")])).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_reply_and_a_forward_keep_the_original_s_pictures() {
    let original = Original {
        from: Address { name: "Ann".into(), email: "ann@there.org".into() },
        reply_to: Vec::new(),
        to: vec![me()],
        cc: Vec::new(),
        subject: "Logo".into(),
        date: 1_700_000_000,
        text: "see logo".into(),
        html: format!("<p>see <img src=\"data:image/png;base64,{PNG}\" alt=\"logo\"></p><img src=\"data:image/svg+xml;base64,PHN2Zy8+\">"),
    };
    let png = base64::engine::general_purpose::STANDARD.decode(PNG).unwrap();
    for d in [reply(&original, MessageId(1), AccountId(1), "me@here.org", false), forward(&original, AccountId(1))] {
        assert!(d.html.contains(&format!("data:image/png;base64,{PNG}")), "the editor shows it");
        let raw = build(&Draft { to: vec![me()], ..d });
        assert!(shape(&raw).contains("multipart/related(text/html,image/png)"), "{}", shape(&raw));
        let m = MessageParser::new().parse(&raw).unwrap();
        assert!(m.parts().any(|p| p.decoded().as_ref() == png.as_slice()));
        assert!(!String::from_utf8_lossy(&raw).to_lowercase().contains("svg"));
        assert!(m.body_text(0).unwrap().contains("see [logo]"), "{}", m.body_text(0).unwrap());
    }
}
