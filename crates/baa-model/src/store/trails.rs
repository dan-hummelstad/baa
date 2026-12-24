//! Trails: where you went, tab by tab, one row per step in the order you took them.
//!
//! Private mode is the caller's: a step in an incognito Space, or while trails are paused, is
//! never passed here (baa-ui's `browser/trails.rs`, tested there).

use rusqlite::{params, OptionalExtension, Result, Row};

use super::{is_web, Store};
use crate::{SpaceId, TabId};

/// Trails older than this go.
pub const TRAIL_DAYS: i64 = 90;
/// A trail left alone this long is over: the next step begins another.
const BREAK: i64 = 2 * 3600;
/// The most one stay counts: a page left in front over lunch is not read all that time.
const STAY_MAX: i64 = 30 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    /// Followed a link, in the tab or into a new one.
    Link,
    /// Typed or picked something new.
    Jump,
    /// Switched back to a tab that still showed the page.
    Return,
    /// Went back in the tab's history.
    Back,
    /// The tab was closed. No page of its own.
    Closed,
    /// A file downloaded from the page in `from`; `title` is its name.
    Download,
}

const HOWS: [How; 6] = [How::Link, How::Jump, How::Return, How::Back, How::Closed, How::Download];
/// The rows that put you on a page.
const ON_PAGE: &str = "how <= 3";
const COLUMNS: &str = "id, trail, tab, space, how, url, title, icon, at, secs, came_from";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Visit {
    pub id: i64,
    pub trail: i64,
    pub tab: TabId,
    pub space: SpaceId,
    pub how: How,
    pub url: String,
    pub title: String,
    /// The favicon's address (`Store::load_favicons`), or empty.
    pub icon: String,
    /// Unix seconds.
    pub at: i64,
    /// How long you stayed.
    pub secs: i64,
    /// The visit you came from.
    pub from: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trail {
    pub id: i64,
    /// Empty until the user names it.
    pub name: String,
    /// In the order they happened; never empty.
    pub visits: Vec<Visit>,
}

/// A page you are now on.
#[derive(Debug, Clone, Copy)]
pub struct Step<'a> {
    pub tab: TabId,
    pub space: SpaceId,
    pub url: &'a str,
    pub title: &'a str,
    pub icon: &'a str,
    pub at: i64,
    /// The visit whose link opened this tab.
    pub opener: Option<i64>,
    /// You typed or picked the address, rather than following a link.
    pub typed: bool,
    /// The page changed its own address (`replaceState`): still the same visit.
    pub in_place: bool,
    /// The tab can go forward, so this may be a page you went back to.
    pub back: bool,
}

fn page_of(url: &str) -> &str {
    url.split('#').next().unwrap_or(url)
}

fn visit(r: &Row) -> Result<Visit> {
    Ok(Visit {
        id: r.get(0)?,
        trail: r.get(1)?,
        tab: TabId(r.get::<_, i64>(2)? as u64),
        space: SpaceId(r.get::<_, i64>(3)? as u64),
        how: HOWS.get(r.get::<_, usize>(4)?).copied().unwrap_or(How::Closed),
        url: r.get(5)?,
        title: r.get(6)?,
        icon: r.get(7)?,
        at: r.get(8)?,
        secs: r.get(9)?,
        from: r.get(10)?,
    })
}

impl Store {
    pub(super) fn init_trails(&self) -> Result<()> {
        // AUTOINCREMENT: a Shelf item keeps its visit's id, which must not come to name another.
        self.conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS visits (id INTEGER PRIMARY KEY AUTOINCREMENT, trail INTEGER NOT NULL, \
             tab INTEGER NOT NULL, space INTEGER NOT NULL, how INTEGER NOT NULL, url TEXT NOT NULL, \
             title TEXT NOT NULL, icon TEXT NOT NULL, at INTEGER NOT NULL, secs INTEGER NOT NULL, came_from INTEGER);
             CREATE INDEX IF NOT EXISTS visits_tab ON visits (tab);
             CREATE INDEX IF NOT EXISTS visits_trail ON visits (trail);
             CREATE TABLE IF NOT EXISTS trails (id INTEGER PRIMARY KEY, name TEXT NOT NULL);",
        )
    }

    fn one_visit(&self, rest: &str, params: impl rusqlite::Params) -> Result<Option<Visit>> {
        self.conn.query_row(&format!("SELECT {COLUMNS} FROM visits WHERE {rest}"), params, visit).optional()
    }

    /// The page you were last on in `tab`.
    pub fn last_visit(&self, tab: TabId) -> Result<Option<Visit>> {
        self.one_visit(&format!("tab = ?1 AND {ON_PAGE} ORDER BY id DESC LIMIT 1"), [tab.0 as i64])
    }

    /// Records that you are on a page and returns its visit: a new one, or the one you never
    /// left. `None` for a page that is not on the web.
    pub fn trail_step(&self, s: &Step) -> Result<Option<i64>> {
        if !is_web(s.url) {
            return Ok(None);
        }
        let last = self.last_visit(s.tab)?;
        let came_from = match (&last, s.opener) {
            (Some(v), _) => Some(v.clone()),
            (None, Some(id)) => self.one_visit("id = ?1", [id])?,
            (None, None) => None,
        };
        // Over: nobody was on this trail for a while.
        let came_from = match came_from {
            Some(v) => {
                let until: i64 = self.conn.query_row("SELECT max(at + secs) FROM visits WHERE trail = ?1", [v.trail], |r| r.get(0))?;
                (s.at - until <= BREAK).then_some(v)
            }
            None => None,
        };
        let Some(from) = came_from else {
            return self.add_visit(None, How::Jump, s, None).map(Some);
        };
        let here = |v: &Visit| -> Result<bool> {
            let newest: i64 = self.conn.query_row(&format!("SELECT max(id) FROM visits WHERE trail = ?1 AND {ON_PAGE}"), [v.trail], |r| r.get(0))?;
            Ok(newest == v.id)
        };
        if last.is_some() {
            if page_of(&from.url) == page_of(s.url) {
                return match here(&from)? {
                    true => Ok(Some(from.id)),
                    false => self.add_visit(Some(from.trail), How::Return, s, Some(from.id)).map(Some),
                };
            }
            if s.back && !s.typed {
                let earlier = self.one_visit(
                    "trail = ?1 AND tab = ?2 AND how <= 1 AND substr(url, 1, instr(url || '#', '#') - 1) = ?3 ORDER BY id DESC LIMIT 1",
                    params![from.trail, s.tab.0 as i64, page_of(s.url)],
                )?;
                if let Some(earlier) = earlier {
                    return self.add_visit(Some(from.trail), How::Back, s, Some(earlier.id)).map(Some);
                }
            }
            // A redirect, or a page that rewrites its own address: one visit, not two.
            let moved_on = s.in_place || s.at - from.at <= 1;
            if moved_on && matches!(from.how, How::Link | How::Jump) && here(&from)? {
                let how = if s.typed { How::Jump } else { from.how };
                self.conn.execute("UPDATE visits SET url = ?2, how = ?3 WHERE id = ?1", params![from.id, s.url, how as i64])?;
                return Ok(Some(from.id));
            }
        }
        let how = if s.typed { How::Jump } else { How::Link };
        self.add_visit(Some(from.trail), how, s, Some(from.id)).map(Some)
    }

    /// `trail: None` begins one, named by its first visit's id.
    fn add_visit(&self, trail: Option<i64>, how: How, s: &Step, from: Option<i64>) -> Result<i64> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO visits (trail, tab, space, how, url, title, icon, at, secs, came_from) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 0, ?9)",
            params![trail.unwrap_or(0), s.tab.0 as i64, s.space.0 as i64, how as i64, s.url, s.title, s.icon, s.at, from],
        )?;
        let id = tx.last_insert_rowid();
        if trail.is_none() {
            tx.execute("UPDATE visits SET trail = id WHERE id = ?1", [id])?;
        }
        tx.commit()?;
        if trail.is_none() {
            self.prune_trails(s.at)?;
        }
        Ok(id)
    }

    /// `secs` more on a page.
    pub fn stay(&self, visit: i64, secs: i64) -> Result<()> {
        self.conn.execute("UPDATE visits SET secs = secs + ?2 WHERE id = ?1", [visit, secs.clamp(0, STAY_MAX)]).map(drop)
    }

    /// The page's title or icon, which arrive after its address. Empty ones change nothing.
    /// Returns whether it says something else now: pages set the same title again and again.
    pub fn describe_visit(&self, visit: i64, title: &str, icon: &str) -> Result<bool> {
        self.conn
            .execute(
                "UPDATE visits SET title = CASE ?2 WHEN '' THEN title ELSE ?2 END, \
                 icon = CASE ?3 WHEN '' THEN icon ELSE ?3 END \
                 WHERE id = ?1 AND (?2 NOT IN ('', title) OR ?3 NOT IN ('', icon))",
                params![visit, title, icon],
            )
            .map(|n| n > 0)
    }

    /// What happened on the page of `from`: its tab was closed ([`How::Closed`]), or the file
    /// `name` came from it ([`How::Download`]).
    pub fn trail_event(&self, from: &Visit, how: How, name: &str, at: i64) -> Result<()> {
        let s = Step { tab: from.tab, space: from.space, url: "", title: name, icon: "", at, opener: None, typed: false, in_place: false, back: false };
        self.add_visit(Some(from.trail), how, &s, Some(from.id)).map(drop)
    }

    /// The one walked last comes first.
    pub fn trails(&self) -> Result<Vec<Trail>> {
        let mut names = self.conn.prepare("SELECT id, name FROM trails")?;
        let names: std::collections::HashMap<i64, String> = names.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_>>()?;
        let mut stmt = self.conn.prepare(&format!("SELECT {COLUMNS} FROM visits ORDER BY trail, id"))?;
        let mut out: Vec<Trail> = Vec::new();
        for v in stmt.query_map([], visit)? {
            let v = v?;
            match out.last_mut().filter(|t| t.id == v.trail) {
                Some(t) => t.visits.push(v),
                None => out.push(Trail { id: v.trail, name: names.get(&v.trail).cloned().unwrap_or_default(), visits: vec![v] }),
            }
        }
        out.sort_by_key(|t| std::cmp::Reverse(t.visits.last().map(|v| v.id)));
        Ok(out)
    }

    /// A blank name gives the trail back its own.
    pub fn name_trail(&self, trail: i64, name: &str) -> Result<()> {
        match name.trim() {
            "" => self.conn.execute("DELETE FROM trails WHERE id = ?1", [trail]),
            name => self.conn.execute("INSERT OR REPLACE INTO trails VALUES (?1, ?2)", params![trail, name]),
        }
        .map(drop)
    }

    /// `visit` and all after it become a trail of their own; the one before keeps its name.
    pub fn split_trail(&self, visit: i64) -> Result<()> {
        self.conn
            .execute("UPDATE visits SET trail = ?1 WHERE id >= ?1 AND trail = (SELECT trail FROM visits WHERE id = ?1)", [visit])
            .map(drop)
    }

    /// `other`'s steps go into `trail`, which takes its name if it has none.
    pub fn join_trails(&self, trail: i64, other: i64) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("UPDATE visits SET trail = ?1 WHERE trail = ?2", [trail, other])?;
        tx.execute("INSERT OR IGNORE INTO trails SELECT ?1, name FROM trails WHERE id = ?2", [trail, other])?;
        tx.execute("DELETE FROM trails WHERE id = ?1", [other])?;
        tx.commit()
    }

    /// Takes pages out of their trails, and out of the history the command bar searches. What
    /// was reached through one is then reached from the page before it.
    pub fn forget_visits(&self, visits: &[i64]) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        for &id in visits {
            let Some(v) = self.one_visit("id = ?1", [id])? else { continue };
            // Its rings and its files say as much about the page as the visit does.
            let mut gone = vec![id];
            let mut i = 0;
            while let Some(&id) = gone.get(i) {
                let mut own = tx.prepare("SELECT id FROM visits WHERE came_from = ?1 AND how IN (2, 3, 5)")?;
                gone.extend(own.query_map([id], |r| r.get::<_, i64>(0))?.collect::<Result<Vec<_>>>()?);
                i += 1;
            }
            for id in gone {
                tx.execute("UPDATE visits SET came_from = ?2 WHERE came_from = ?1", params![id, v.from])?;
                tx.execute("DELETE FROM visits WHERE id = ?1", [id])?;
            }
            tx.execute("DELETE FROM history WHERE url = ?1", [&v.url])?;
        }
        tx.commit()?;
        self.drop_empty_trails()
    }

    pub fn forget_trail(&self, trail: i64) -> Result<()> {
        self.conn.execute("DELETE FROM history WHERE url IN (SELECT url FROM visits WHERE trail = ?1)", [trail])?;
        self.conn.execute("DELETE FROM visits WHERE trail = ?1", [trail])?;
        self.drop_empty_trails()
    }

    /// Steps taken at or after `since` (unix seconds).
    pub(super) fn clear_trails_since(&self, since: i64) -> Result<()> {
        self.conn.execute("DELETE FROM visits WHERE at >= ?1", [since])?;
        self.drop_empty_trails()
    }

    pub fn prune_trails(&self, now: i64) -> Result<()> {
        self.conn.execute("DELETE FROM visits WHERE at < ?1", [now - TRAIL_DAYS * 86_400])?;
        self.drop_empty_trails()
    }

    fn drop_empty_trails(&self) -> Result<()> {
        self.conn.execute(&format!("DELETE FROM visits WHERE trail NOT IN (SELECT trail FROM visits WHERE {ON_PAGE})"), [])?;
        self.conn.execute("DELETE FROM trails WHERE id NOT IN (SELECT trail FROM visits)", []).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: i64 = 1_800_000_000;

    fn store() -> Store {
        Store::open(":memory:").unwrap()
    }

    fn step(tab: u64, url: &str, at: i64) -> Step<'_> {
        Step { tab: TabId(tab), space: SpaceId(1), url, title: "", icon: "", at: T + at, opener: None, typed: false, in_place: false, back: false }
    }

    fn hows(s: &Store) -> Vec<Vec<(How, String)>> {
        s.trails().unwrap().into_iter().map(|t| t.visits.into_iter().map(|v| (v.how, v.url)).collect()).collect()
    }

    fn row(how: How, url: &str) -> (How, String) {
        (how, url.into())
    }

    #[test]
    fn links_jumps_back_and_other_tabs_are_one_trail() {
        let s = store();
        let a = s.trail_step(&Step { typed: true, ..step(1, "https://a/", 0) }).unwrap().unwrap();
        assert_eq!(s.trail_step(&step(1, "https://a/#part", 5)).unwrap(), Some(a), "a place in the page is the page");
        let b = s.trail_step(&step(1, "https://b/", 10)).unwrap().unwrap();
        s.trail_step(&Step { back: true, ..step(1, "https://a/", 20) }).unwrap();
        s.trail_step(&Step { opener: Some(b), ..step(2, "https://c/", 30) }).unwrap();
        s.trail_step(&step(1, "https://a/", 40)).unwrap();
        s.trail_step(&Step { typed: true, ..step(1, "https://d/", 50) }).unwrap();
        s.trail_event(&s.last_visit(TabId(2)).unwrap().unwrap(), How::Closed, "", T + 60).unwrap();
        s.trail_event(&s.last_visit(TabId(1)).unwrap().unwrap(), How::Download, "d.pdf", T + 70).unwrap();
        assert_eq!(hows(&s), [[
            row(How::Jump, "https://a/"),
            row(How::Link, "https://b/"),
            row(How::Back, "https://a/"),
            row(How::Link, "https://c/"),
            row(How::Return, "https://a/"),
            row(How::Jump, "https://d/"),
            row(How::Closed, ""),
            row(How::Download, ""),
        ]]);
        let v = s.trails().unwrap().remove(0).visits;
        assert_eq!(v[2].from, Some(a), "back is on the page it went back to");
        assert_eq!(v[3].from, Some(b), "a new tab came from its opener");
        assert_eq!(v[4].from, Some(v[2].id));
    }

    #[test]
    fn a_redirect_or_an_address_the_page_rewrites_is_one_visit() {
        let s = store();
        let a = s.trail_step(&Step { typed: true, ..step(1, "https://a.example/", 0) }).unwrap();
        assert_eq!(s.trail_step(&step(1, "https://www.a.example/", 1)).unwrap(), a);
        assert_eq!(s.trail_step(&Step { in_place: true, ..step(1, "https://www.a.example/?q=1", 60) }).unwrap(), a);
        assert_eq!(hows(&s), [[row(How::Jump, "https://www.a.example/?q=1")]]);
        s.trail_step(&step(1, "https://b.example/", 90)).unwrap();
        assert_eq!(hows(&s)[0].len(), 2);
    }

    #[test]
    fn a_break_or_a_new_tab_begins_a_trail() {
        let s = store();
        let a = s.trail_step(&step(1, "https://a/", 0)).unwrap().unwrap();
        s.stay(a, 60).unwrap();
        s.trail_step(&Step { typed: true, ..step(2, "https://new/", 100) }).unwrap();
        assert_eq!(s.trails().unwrap().len(), 2, "something new in a new tab");
        s.trail_step(&step(1, "https://b/", 60 + BREAK)).unwrap();
        assert_eq!(s.trails().unwrap().len(), 2, "the break counts from when you left");
        s.trail_step(&step(2, "https://new/", 101 + BREAK)).unwrap();
        assert_eq!(hows(&s)[0], [row(How::Jump, "https://new/")], "the same page after a break");
        assert_eq!(s.trails().unwrap().len(), 3);
        assert_eq!(s.trail_step(&step(3, "file:///etc/passwd", 0)).unwrap(), None);
        assert_eq!(s.trail_step(&step(3, "baa://settings", 0)).unwrap(), None);
    }

    #[test]
    fn stays_titles_names_splits_and_joins() {
        let s = store();
        let a = s.trail_step(&step(1, "https://a/", 0)).unwrap().unwrap();
        let b = s.trail_step(&step(1, "https://b/", 10)).unwrap().unwrap();
        let c = s.trail_step(&step(1, "https://c/", 20)).unwrap().unwrap();
        s.stay(b, 40).unwrap();
        s.stay(b, 9 * 3600).unwrap();
        assert!(s.describe_visit(b, "B", "https://b/i.png").unwrap());
        assert!(!s.describe_visit(b, "", "").unwrap());
        assert!(!s.describe_visit(b, "B", "").unwrap(), "the same again");
        s.name_trail(a, " Mine ").unwrap();
        let t = s.trails().unwrap().remove(0);
        assert_eq!((t.name.as_str(), t.visits[1].secs), ("Mine", 40 + STAY_MAX));
        assert_eq!((t.visits[1].title.as_str(), t.visits[1].icon.as_str()), ("B", "https://b/i.png"));
        s.split_trail(b).unwrap();
        let ids = |s: &Store| s.trails().unwrap().into_iter().map(|t| (t.id, t.name, t.visits.len())).collect::<Vec<_>>();
        assert_eq!(ids(&s), [(b, String::new(), 2), (a, "Mine".into(), 1)]);
        s.trail_step(&step(1, "https://d/", 30)).unwrap();
        assert_eq!(ids(&s)[0], (b, String::new(), 3), "the tab goes on in the new trail");
        s.join_trails(b, a).unwrap();
        assert_eq!(ids(&s), [(b, "Mine".into(), 4)]);
        s.name_trail(b, "").unwrap();
        assert_eq!(ids(&s), [(b, String::new(), 4)]);
        assert!(c > b);
    }

    #[test]
    fn forgetting_a_page_takes_its_traces_and_mends_the_way() {
        let s = store();
        s.record_visit("https://b/", "", T).unwrap();
        let a = s.trail_step(&step(1, "https://a/", 0)).unwrap().unwrap();
        let b = s.trail_step(&step(1, "https://b/", 10)).unwrap().unwrap();
        s.trail_event(&s.last_visit(TabId(1)).unwrap().unwrap(), How::Download, "secret.pdf", T + 11).unwrap();
        s.trail_step(&Step { opener: Some(a), ..step(2, "https://c/", 20) }).unwrap();
        s.trail_step(&step(1, "https://b/", 30)).unwrap();
        s.trail_step(&step(1, "https://d/", 40)).unwrap();
        s.forget_visits(&[b]).unwrap();
        assert_eq!(hows(&s), [[row(How::Jump, "https://a/"), row(How::Link, "https://c/"), row(How::Link, "https://d/")]]);
        assert_eq!(s.trails().unwrap()[0].visits[2].from, Some(a));
        assert!(s.recent_history(5).unwrap().is_empty(), "nor does the command bar offer it");
        s.trail_event(&s.last_visit(TabId(1)).unwrap().unwrap(), How::Closed, "", T + 50).unwrap();
        let all: Vec<i64> = s.trails().unwrap()[0].visits.iter().map(|v| v.id).collect();
        s.forget_visits(&all).unwrap();
        assert!(s.trails().unwrap().is_empty(), "no trail of only a closed tab is left");
    }

    #[test]
    fn trails_go_with_the_history_and_after_ninety_days() {
        let s = store();
        s.trail_step(&step(1, "https://a/", 0)).unwrap();
        s.trail_step(&step(1, "https://b/", 100)).unwrap();
        s.clear_history_since(T + 50).unwrap();
        assert_eq!(hows(&s), [[row(How::Link, "https://a/")]].map(|t| t.map(|(_, u)| (How::Jump, u))));
        s.name_trail(s.trails().unwrap()[0].id, "Old").unwrap();
        s.trail_step(&step(2, "https://new/", TRAIL_DAYS * 86_400 + 1)).unwrap();
        assert_eq!(hows(&s), [[row(How::Jump, "https://new/")]]);
        s.clear_history().unwrap();
        assert!(s.trails().unwrap().is_empty());
    }
}
