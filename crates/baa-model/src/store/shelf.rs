//! The Shelf: links, text, pictures and files put down while looking around. They leave after
//! a week (a setting) unless kept.
//!
//! Private mode is the caller's: an incognito window has no store and no Shelf, and nothing from
//! an incognito Space is passed here (tested in baa-ui).

use rusqlite::{params, Result};

use super::{is_web, Store};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Thing {
    /// http(s) only: what is put here is opened again later.
    Link(String),
    Text(String),
    /// Encoded, as it came.
    Image(Vec<u8>),
    /// A path. The Shelf points at the file; it does not copy it.
    File(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShelfItem {
    /// 0 for one not yet on the Shelf.
    pub id: i64,
    pub thing: Thing,
    pub title: String,
    /// The page it came from, and its title. Empty for one from outside baa.
    pub page: String,
    pub page_title: String,
    pub visit: Option<i64>,
    /// Unix seconds.
    pub at: i64,
    pub kept: bool,
}

impl Store {
    pub(super) fn init_shelf(&self) -> Result<()> {
        self.conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS shelf (id INTEGER PRIMARY KEY, kind INTEGER NOT NULL, thing BLOB NOT NULL, \
             title TEXT NOT NULL, page TEXT NOT NULL, page_title TEXT NOT NULL, visit INTEGER, at INTEGER NOT NULL, \
             kept INTEGER NOT NULL);",
        )
    }

    /// Returns its id; an item taken off comes back under the id it had. `None` for a link that
    /// is not http(s).
    pub fn shelve(&self, item: &ShelfItem) -> Result<Option<i64>> {
        let (kind, thing) = match &item.thing {
            Thing::Link(url) if !is_web(url) => return Ok(None),
            Thing::Link(url) => (0, url.as_bytes()),
            Thing::Text(text) => (1, text.as_bytes()),
            Thing::Image(bytes) => (2, bytes.as_slice()),
            Thing::File(path) => (3, path.as_bytes()),
        };
        let id = (item.id != 0).then_some(item.id);
        self.conn.execute(
            "INSERT OR REPLACE INTO shelf VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![id, kind, thing, item.title, item.page, item.page_title, item.visit, item.at, item.kept],
        )?;
        Ok(Some(self.conn.last_insert_rowid()))
    }

    /// Newest first. What has been here longer than `days` leaves; with 0 nothing does. A
    /// picture comes without its bytes, which are many: [`Store::shelf_picture`] has them.
    pub fn shelf(&self, now: i64, days: u32) -> Result<Vec<ShelfItem>> {
        if days > 0 {
            self.conn.execute("DELETE FROM shelf WHERE NOT kept AND at < ?1", [now - days as i64 * 86_400])?;
        }
        let mut q = self.conn.prepare("SELECT id, kind, CASE kind WHEN 2 THEN x'' ELSE thing END, title, page, page_title, visit, at, kept FROM shelf ORDER BY at DESC, id DESC")?;
        let rows = q.query_map([], |r| {
            let bytes: Vec<u8> = r.get(2)?;
            let text = |b: Vec<u8>| String::from_utf8_lossy(&b).into_owned();
            Ok(ShelfItem {
                id: r.get(0)?,
                thing: match r.get(1)? {
                    0 => Thing::Link(text(bytes)),
                    1 => Thing::Text(text(bytes)),
                    2 => Thing::Image(bytes),
                    _ => Thing::File(text(bytes)),
                },
                title: r.get(3)?,
                page: r.get(4)?,
                page_title: r.get(5)?,
                visit: r.get(6)?,
                at: r.get(7)?,
                kept: r.get(8)?,
            })
        })?;
        rows.collect()
    }

    pub fn shelf_picture(&self, id: i64) -> Result<Vec<u8>> {
        self.conn.query_row("SELECT thing FROM shelf WHERE id = ?1 AND kind = 2", [id], |r| r.get(0))
    }

    /// One let go of again has its days from now.
    pub fn keep(&self, id: i64, kept: bool, now: i64) -> Result<()> {
        self.conn
            .execute("UPDATE shelf SET kept = ?2, at = CASE WHEN ?2 THEN at ELSE ?3 END WHERE id = ?1", params![id, kept, now])
            .map(drop)
    }

    pub fn unshelve(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM shelf WHERE id = ?1", [id]).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(thing: Thing, at: i64) -> ShelfItem {
        ShelfItem { id: 0, thing, title: "t".into(), page: "https://p/".into(), page_title: "P".into(), visit: Some(4), at, kept: false }
    }

    #[test]
    fn things_go_after_a_week_unless_kept() {
        let s = Store::open(":memory:").unwrap();
        let day = 86_400;
        let things = [Thing::Link("https://a/".into()), Thing::Text("ø 2 450 kr".into()), Thing::Image(vec![0, 159, 255]), Thing::File("/tmp/a".into())];
        let ids: Vec<i64> = things.iter().map(|t| s.shelve(&item(t.clone(), day)).unwrap().unwrap()).collect();
        let back = s.shelf(8 * day, 7).unwrap();
        let listed = [things[0].clone(), things[1].clone(), Thing::Image(Vec::new()), things[3].clone()];
        assert_eq!(back.iter().rev().map(|i| &i.thing).collect::<Vec<_>>(), listed.iter().collect::<Vec<_>>());
        assert_eq!(s.shelf_picture(ids[2]).unwrap(), [0, 159, 255]);
        assert_eq!(back[3], ShelfItem { id: ids[0], ..item(things[0].clone(), day) });
        s.keep(ids[1], true, 8 * day).unwrap();
        let left = s.shelf(8 * day + 1, 7).unwrap();
        assert_eq!(left.iter().map(|i| i.id).collect::<Vec<_>>(), [ids[1]]);
        s.keep(ids[1], false, 20 * day).unwrap();
        assert_eq!(s.shelf(27 * day, 7).unwrap().len(), 1, "let go: a week from then");
        assert_eq!(s.shelf(400 * day, 0).unwrap().len(), 1, "never");
        assert!(s.shelf(27 * day + 1, 7).unwrap().is_empty());
    }

    #[test]
    fn a_thing_taken_off_comes_back_as_it_was_and_only_web_links_go_on() {
        let s = Store::open(":memory:").unwrap();
        s.shelve(&item(Thing::Text("x".into()), 5)).unwrap();
        let was = s.shelf(5, 7).unwrap().remove(0);
        s.unshelve(was.id).unwrap();
        assert!(s.shelf(5, 7).unwrap().is_empty());
        s.shelve(&was).unwrap();
        assert_eq!(s.shelf(5, 7).unwrap(), [was]);
        for bad in ["javascript:alert(1)", "file:///etc/passwd", "baa://settings", "data:text/html,x"] {
            assert_eq!(s.shelve(&item(Thing::Link(bad.into()), 5)).unwrap(), None, "{bad}");
        }
        assert_eq!(s.shelf(5, 7).unwrap().len(), 1);
    }
}
