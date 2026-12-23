//! Another browser's bookmarks, as the pinned tabs and folders they become here.

use rusqlite::Connection;
use serde_json::Value;

use super::{with_copy, Error, Item, Link, Source, SourceKind};
use crate::store::is_web;

// ponytail: each bookmark becomes a pinned tab in the session, which is saved whole on every
// change. A bookmarks list of its own if people miss the rest.
const CAP: usize = 500;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Bookmarks {
    /// The bookmarks bar first, then the rest in folders of their own; at most 500 links.
    pub items: Vec<Item>,
    /// How many links `items` holds, and how many the browser has.
    pub kept: usize,
    pub total: usize,
}

/// None, not an error, when the browser never saved any.
pub fn read_bookmarks(source: &Source) -> Result<Bookmarks, Error> {
    let mut items = match source.kind {
        SourceKind::Chromium { .. } => match std::fs::read(source.dir.join("Bookmarks")) {
            Ok(json) => chromium(&serde_json::from_slice(&json)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e.into()),
        },
        SourceKind::Firefox => with_copy(&source.dir.join("places.sqlite"), firefox)?,
    };
    let total = count(&items);
    cap(&mut items, &mut { CAP });
    Ok(Bookmarks { kept: count(&items), items, total })
}

fn chromium(root: &Value) -> Vec<Item> {
    let children = |node: &Value| node["children"].as_array().into_iter().flatten().filter_map(chromium_item).collect::<Vec<_>>();
    let mut items = children(&root["roots"]["bookmark_bar"]);
    for (key, name) in [("other", "Other Bookmarks"), ("synced", "Mobile Bookmarks")] {
        items.extend(folder(name, children(&root["roots"][key])));
    }
    items
}

fn chromium_item(node: &Value) -> Option<Item> {
    let name = node["name"].as_str().unwrap_or_default();
    match node["type"].as_str()? {
        "folder" => folder(name, node["children"].as_array()?.iter().filter_map(chromium_item).collect()),
        _ => link(node["url"].as_str()?, name),
    }
}

fn firefox(conn: &Connection) -> Result<Vec<Item>, Error> {
    let root = |guid: &str| -> Result<Vec<Item>, Error> {
        let id = conn.query_row("SELECT id FROM moz_bookmarks WHERE guid = ?1", [guid], |r| r.get(0));
        id.map_or(Ok(Vec::new()), |id| firefox_children(conn, id))
    };
    let mut items = root("toolbar_____")?;
    for (guid, name) in [("menu________", "Bookmarks Menu"), ("unfiled_____", "Other Bookmarks"), ("mobile______", "Mobile Bookmarks")] {
        items.extend(folder(name, root(guid)?));
    }
    Ok(items)
}

fn firefox_children(conn: &Connection, parent: i64) -> Result<Vec<Item>, Error> {
    let mut stmt = conn.prepare_cached(
        "SELECT b.id, b.type, b.title, p.url FROM moz_bookmarks b LEFT JOIN moz_places p ON p.id = b.fk \
         WHERE b.parent = ?1 ORDER BY b.position",
    )?;
    let rows = stmt.query_map([parent], |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, Option<String>>(3)?))
    })?;
    let mut items = Vec::new();
    for (id, kind, title, url) in rows.collect::<Result<Vec<_>, _>>()? {
        let title = title.unwrap_or_default();
        items.extend(match (kind, url) {
            (1, Some(url)) => link(&url, &title),
            (2, _) => folder(&title, firefox_children(conn, id)?),
            _ => None,
        });
    }
    Ok(items)
}

/// Web pages only: a `javascript:` bookmarklet or a browser's own page is no tab here.
fn link(url: &str, title: &str) -> Option<Item> {
    is_web(url).then(|| Item::Tab(Link { url: url.into(), title: title.into() }))
}

fn folder(name: &str, items: Vec<Item>) -> Option<Item> {
    let name = if name.is_empty() { "Folder" } else { name };
    (!items.is_empty()).then(|| Item::Folder { name: name.into(), items })
}

fn count(items: &[Item]) -> usize {
    items.iter().map(|i| match i {
        Item::Tab(_) => 1,
        Item::Folder { items, .. } => count(items),
    }).sum()
}

/// Keeps the first `left` links in order, and no folder that is left empty.
fn cap(items: &mut Vec<Item>, left: &mut usize) {
    items.retain_mut(|item| {
        if *left == 0 {
            return false;
        }
        match item {
            Item::Tab(_) => *left -= 1,
            Item::Folder { items, .. } => cap(items, left),
        }
        true
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::test_source;

    fn tab(url: &str, title: &str) -> Item {
        Item::Tab(Link { url: url.into(), title: title.into() })
    }

    fn dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("baa-bookmarks-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn chromium_bookmarks_keep_folders_and_drop_what_is_not_a_page() {
        let dir = dir("chromium");
        let source = test_source(&dir, SourceKind::Chromium { keychain: "" });
        assert_eq!(read_bookmarks(&source).unwrap(), Bookmarks::default(), "no file: none");
        let json = serde_json::json!({"roots": {
            "bookmark_bar": {"type": "folder", "children": [
                {"type": "url", "name": "A", "url": "https://a"},
                {"type": "url", "name": "Let", "url": "javascript:alert(1)"},
                {"type": "folder", "name": "Work", "children": [
                    {"type": "url", "name": "B", "url": "http://b"},
                    {"type": "folder", "name": "Empty", "children": []}]}]},
            "other": {"type": "folder", "children": [{"type": "url", "name": "C", "url": "https://c"}]},
            "synced": {"type": "folder", "children": []}
        }});
        std::fs::write(dir.join("Bookmarks"), json.to_string()).unwrap();
        let got = read_bookmarks(&source).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(got, Bookmarks {
            items: vec![
                tab("https://a", "A"),
                Item::Folder { name: "Work".into(), items: vec![tab("http://b", "B")] },
                Item::Folder { name: "Other Bookmarks".into(), items: vec![tab("https://c", "C")] },
            ],
            kept: 3,
            total: 3,
        });
    }

    #[test]
    fn firefox_bookmarks_come_in_order() {
        let dir = dir("firefox");
        let conn = Connection::open(dir.join("places.sqlite")).unwrap();
        conn.execute_batch(
            "CREATE TABLE moz_places (id INTEGER, url TEXT);
             CREATE TABLE moz_bookmarks (id INTEGER, type INTEGER, fk INTEGER, parent INTEGER, position INTEGER, title TEXT, guid TEXT);
             INSERT INTO moz_places VALUES (1, 'https://a'), (2, 'https://b'), (3, 'place:sort=8');
             INSERT INTO moz_bookmarks VALUES (3, 2, NULL, 1, 1, 'toolbar', 'toolbar_____'),
               (10, 2, NULL, 3, 0, 'Work', 'x'), (11, 1, 2, 10, 0, 'B', 'y'), (12, 1, 1, 3, 1, 'A', 'z'),
               (13, 1, 3, 3, 2, 'Most Visited', 'w'), (14, 3, NULL, 3, 3, NULL, 'v');",
        )
        .unwrap();
        drop(conn);
        let got = read_bookmarks(&test_source(&dir, SourceKind::Firefox)).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(got.items, [Item::Folder { name: "Work".into(), items: vec![tab("https://b", "B")] }, tab("https://a", "A")]);
    }

    #[test]
    fn the_cap_drops_from_the_end_and_leaves_no_empty_folder() {
        let folder = |items| Item::Folder { name: "F".into(), items };
        let mut items = vec![tab("1", ""), folder(vec![tab("2", ""), tab("3", "")]), folder(vec![tab("4", "")])];
        cap(&mut items, &mut 2);
        assert_eq!(items, [tab("1", ""), folder(vec![tab("2", "")])]);
    }
}
