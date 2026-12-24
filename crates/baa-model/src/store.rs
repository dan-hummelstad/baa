use std::path::Path;

use rusqlite::{types::Type, Connection, Error, OptionalExtension, Result};
use serde::{Deserialize, Serialize};

use crate::{Session, Settings, SpaceId};

pub(crate) mod shelf;
pub(crate) mod trails;

/// One history row per URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryItem {
    pub url: String,
    pub title: String,
    pub visits: u32,
    /// Unix seconds.
    pub last_visit: i64,
}

pub fn is_web(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://")
}

/// SQLite file holding the session and settings, each as one JSON value;
/// `serde(default)` makes added fields migration-free.
// ponytail: whole-session rewrite per save; fine for hundreds of tabs. Give tabs their own
// table if saves show up in profiles.
/// A finished download, as the Library lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadRecord {
    pub path: String,
    pub url: String,
    pub bytes: i64,
    /// Unix seconds.
    pub finished_at: i64,
}

pub struct Store {
    conn: Connection,
}

/// The data version this build writes, as SQLite's `user_version`. Raise it when a change is not
/// covered by `serde(default)`, and convert the older data in `Store::init`.
const SCHEMA: u32 = 1;

/// The browser window as it was last left.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowFrame {
    /// The display it was on (its UUID), if that could be read.
    pub display: Option<String>,
    /// x, y, width and height on that display, in points from its top left.
    pub frame: [f32; 4],
}

impl Store {
    pub fn open(path: impl AsRef<Path>) -> Result<Store> {
        Self::init(Connection::open(path)?)
    }

    fn init(conn: Connection) -> Result<Store> {
        let stored: u32 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        let has_kv: bool = conn.query_row(
            "SELECT count(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = 'kv'",
            [],
            |r| r.get(0),
        )?;
        let has_data = has_kv && conn.query_row("SELECT count(*) > 0 FROM kv", [], |r| r.get(0))?;
        if stored > SCHEMA {
            return Err(Error::ToSqlConversionFailure(
                format!(
                    "baa.db was written by a newer baa (data version {stored}; this build reads up to {SCHEMA}). \
                     Update baa, or move baa.db out of the data folder to start fresh."
                )
                .into(),
            ));
        }
        // Before this build first writes to data an older one left. VACUUM INTO is a consistent
        // copy even with a WAL beside the file; the old backup stays until the new one is whole.
        // Private mode: the copy holds only what baa.db already holds, and incognito Spaces never
        // reach baa.db (`save_session` strips them), so they never reach the backup either. The
        // data version is a number in the file header, not a row.
        if has_data && stored < SCHEMA {
            if let Some(db) = conn.path().filter(|p| !p.is_empty()) {
                let (bak, tmp) = (format!("{db}.bak"), format!("{db}.bak.tmp"));
                let _ = std::fs::remove_file(&tmp);
                conn.execute("VACUUM INTO ?1", [&tmp])?;
                std::fs::rename(&tmp, &bak).map_err(|e| Error::ToSqlConversionFailure(e.into()))?;
            }
        }
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.execute("CREATE TABLE IF NOT EXISTS kv (key TEXT PRIMARY KEY, value TEXT NOT NULL)", [])?;
        conn.execute("CREATE TABLE IF NOT EXISTS favicons (url TEXT PRIMARY KEY, png BLOB NOT NULL)", [])?;
        conn.execute(
            "CREATE TABLE IF NOT EXISTS history (url TEXT PRIMARY KEY, title TEXT NOT NULL, \
             visits INTEGER NOT NULL, last_visit INTEGER NOT NULL)",
            [],
        )?;
        conn.execute(
            "CREATE TABLE IF NOT EXISTS downloads (path TEXT PRIMARY KEY, url TEXT NOT NULL, \
             bytes INTEGER NOT NULL, finished_at INTEGER NOT NULL)",
            [],
        )?;
        conn.execute(
            "CREATE TABLE IF NOT EXISTS chats (id INTEGER PRIMARY KEY, at INTEGER NOT NULL, host TEXT NOT NULL, \
             session TEXT, transcript TEXT NOT NULL)",
            [],
        )?;
        if stored != SCHEMA {
            conn.pragma_update(None, "user_version", SCHEMA)?;
        }
        let store = Store { conn };
        store.init_trails()?;
        store.init_shelf()?;
        Ok(store)
    }

    /// No stored Space → [`Session::first_run`]. An unreadable session is an error, not a
    /// silent reset, so the next save cannot overwrite it.
    pub fn load_session(&self) -> Result<Session> {
        let stored: Option<Session> = self
            .get("session")?
            .map(|v| serde_json::from_str(&v))
            .transpose()
            .map_err(|e| Error::FromSqlConversionFailure(0, Type::Text, e.into()))?;
        let mut s = stored.filter(|s| !s.spaces.is_empty()).unwrap_or_else(Session::first_run);
        // Pinned before tabs remembered a pinned URL: where they are now is it.
        for t in s.tabs.iter_mut().filter(|t| t.zone != crate::Zone::Today && t.pinned_url.is_none()) {
            t.pinned_url = Some(t.url.clone());
        }
        // An incognito Space that was active is not stored; open the first one instead.
        if s.active_space.is_none_or(|id| s.space(id).is_none()) {
            s.active_space = s.spaces.first().map(|sp| sp.id);
        }
        Ok(s)
    }

    /// Incognito Spaces and their tabs are left out.
    pub fn save_session(&self, s: &Session) -> Result<()> {
        let incognito: Vec<SpaceId> = s.spaces.iter().filter(|sp| sp.ephemeral).map(|sp| sp.id).collect();
        let mut s = s.clone();
        s.spaces.retain(|sp| !sp.ephemeral);
        s.tabs.retain(|t| !incognito.contains(&t.space));
        s.folders.retain(|f| !incognito.contains(&f.space));
        s.active_space = s.active_space.filter(|id| !incognito.contains(id));
        self.put("session", &s)
    }

    /// None stored → defaults. Unreadable settings are an error, so the caller can keep them
    /// on disk for a fixed or newer baa instead of saving defaults over them.
    pub fn load_settings(&self) -> Result<Settings> {
        let Some(v) = self.get("settings")? else { return Ok(Settings::default()) };
        serde_json::from_str(&v).map_err(|e| Error::FromSqlConversionFailure(0, Type::Text, e.into()))
    }

    pub fn save_settings(&self, settings: &Settings) -> Result<()> {
        self.put("settings", settings)
    }

    /// Whether the welcome flow is still to be finished: on a first launch, and on later ones
    /// until it is. Remembers a first launch, which the next one could not tell.
    pub fn onboarding_pending(&self) -> Result<bool> {
        if let Some(v) = self.get("onboarding")? {
            return Ok(v == "true");
        }
        let first = self.get("session")?.is_none();
        self.set_onboarding_pending(first)?;
        Ok(first)
    }

    pub fn set_onboarding_pending(&self, pending: bool) -> Result<()> {
        self.put("onboarding", &pending)
    }

    /// Where the browser window was last left; nothing saved, or unreadable, is `None`. An
    /// unreadable frame is overwritten by the next save: it is only a window position.
    pub fn window_frame(&self) -> Result<Option<WindowFrame>> {
        Ok(self.get("window")?.and_then(|v| serde_json::from_str(&v).ok()))
    }

    /// The window's own state, not browsing: it is saved the same with an incognito Space open.
    pub fn save_window_frame(&self, frame: &WindowFrame) -> Result<()> {
        self.put("window", frame)
    }

    /// Favicons as PNG, by their URL, so restored tabs show theirs at launch.
    // ponytail: never pruned. Ceiling: one row per site ever visited; drop rows
    // no tab references if the file grows.
    pub fn load_favicons(&self) -> Result<Vec<(String, Vec<u8>)>> {
        let mut stmt = self.conn.prepare("SELECT url, png FROM favicons")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect()
    }

    pub fn save_favicon(&self, url: &str, png: &[u8]) -> Result<()> {
        self.conn
            .execute("INSERT OR REPLACE INTO favicons VALUES (?1, ?2)", rusqlite::params![url, png])
            .map(drop)
    }

    /// Non-http(s) URLs are ignored; an empty title keeps the known one.
    pub fn record_visit(&self, url: &str, title: &str, at: i64) -> Result<()> {
        if !is_web(url) {
            return Ok(());
        }
        self.conn
            .execute(
                "INSERT INTO history VALUES (?1, ?2, 1, ?3) ON CONFLICT(url) DO UPDATE SET visits = visits + 1, \
                 last_visit = max(last_visit, excluded.last_visit), \
                 title = CASE excluded.title WHEN '' THEN title ELSE excluded.title END",
                rusqlite::params![url, title, at],
            )
            .map(drop)
    }

    pub fn set_history_title(&self, url: &str, title: &str) -> Result<()> {
        self.conn
            .execute("UPDATE history SET title = ?2 WHERE url = ?1 AND ?2 != ''", [url, title])
            .map(drop)
    }

    /// Every whitespace-separated word must appear in the URL or title.
    // ponytail: SQLite LIKE folds ASCII case only, and it is a table scan. Ceiling: fine for
    // ~100k rows; past that, FTS5.
    pub fn search_history(&self, query: &str, limit: usize) -> Result<Vec<HistoryItem>> {
        let words: Vec<String> = query
            .split_whitespace()
            .map(|w| format!("%{}%", w.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")))
            .collect();
        let mut sql = String::from("SELECT url, title, visits, last_visit FROM history WHERE 1");
        for i in 1..=words.len() {
            sql += &format!(" AND (url LIKE ?{i} ESCAPE '\\' OR title LIKE ?{i} ESCAPE '\\')");
        }
        // Frecency: visits divided by (1 + days since the last one), so a page visited
        // ten times last month ranks with one visited once today.
        sql += &format!(
            " ORDER BY visits / (1.0 + max(0, {} - last_visit) / 86400.0) DESC LIMIT {limit}",
            crate::now()
        );
        self.history_rows(&sql, rusqlite::params_from_iter(words))
    }

    /// Newest first.
    pub fn recent_history(&self, limit: usize) -> Result<Vec<HistoryItem>> {
        self.history_rows(
            &format!("SELECT url, title, visits, last_visit FROM history ORDER BY last_visit DESC LIMIT {limit}"),
            [],
        )
    }

    pub fn remove_history(&self, url: &str) -> Result<()> {
        self.conn.execute("DELETE FROM history WHERE url = ?1", [url]).map(drop)
    }

    /// The trails go too.
    pub fn clear_history(&self) -> Result<()> {
        self.conn.execute("DELETE FROM history", [])?;
        self.clear_trails_since(i64::MIN)
    }

    /// Removes rows last visited at or after `since` (unix seconds, like the rows), and the
    /// steps of trails taken since then.
    pub fn clear_history_since(&self, since: i64) -> Result<()> {
        self.conn.execute("DELETE FROM history WHERE last_visit >= ?1", [since])?;
        self.clear_trails_since(since)
    }

    /// Merges into what is there: visit counts add up, the newest visit wins, a known
    /// title is kept. Non-http(s) URLs are skipped.
    pub fn import_history(&self, items: &[HistoryItem]) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO history VALUES (?1, ?2, ?3, ?4) ON CONFLICT(url) DO UPDATE SET \
                 visits = visits + excluded.visits, last_visit = max(last_visit, excluded.last_visit), \
                 title = CASE title WHEN '' THEN excluded.title ELSE title END",
            )?;
            for h in items.iter().filter(|h| is_web(&h.url)) {
                stmt.execute(rusqlite::params![h.url, h.title, h.visits, h.last_visit])?;
            }
        }
        tx.commit()
    }

    fn history_rows(&self, sql: &str, params: impl rusqlite::Params) -> Result<Vec<HistoryItem>> {
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map(params, |r| {
            Ok(HistoryItem { url: r.get(0)?, title: r.get(1)?, visits: r.get(2)?, last_visit: r.get(3)? })
        })?;
        rows.collect()
    }

    fn get(&self, key: &str) -> Result<Option<String>> {
        self.conn.query_row("SELECT value FROM kv WHERE key = ?1", [key], |r| r.get(0)).optional()
    }

    fn put(&self, key: &str, value: &impl Serialize) -> Result<()> {
        let json = serde_json::to_string(value).expect("model types serialize");
        self.conn.execute("INSERT OR REPLACE INTO kv VALUES (?1, ?2)", [key, &json]).map(drop)
    }

    /// Saving the same file again (a re-download over it) updates the row.
    pub fn record_download(&self, d: &DownloadRecord) -> Result<()> {
        self.conn
            .execute(
                "INSERT OR REPLACE INTO downloads VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![d.path, d.url, d.bytes, d.finished_at],
            )
            .map(drop)
    }

    /// Newest first.
    pub fn downloads(&self) -> Result<Vec<DownloadRecord>> {
        let mut q = self
            .conn
            .prepare("SELECT path, url, bytes, finished_at FROM downloads ORDER BY finished_at DESC")?;
        let rows = q.query_map([], |r| {
            Ok(DownloadRecord { path: r.get(0)?, url: r.get(1)?, bytes: r.get(2)?, finished_at: r.get(3)? })
        })?;
        rows.collect()
    }

    /// Removes records finished at or after `since` (unix seconds).
    pub fn clear_downloads_since(&self, since: i64) -> Result<()> {
        self.conn.execute("DELETE FROM downloads WHERE finished_at >= ?1", [since]).map(drop)
    }

    pub fn remove_download(&self, path: &str) -> Result<()> {
        self.conn.execute("DELETE FROM downloads WHERE path = ?1", [path]).map(drop)
    }

    /// Private mode is the caller's: it never passes an incognito chat here, and removes one
    /// that turned incognito after it was saved.
    pub fn save_chat(&self, c: &ChatRecord) -> Result<()> {
        self.conn
            .execute(
                "INSERT OR REPLACE INTO chats VALUES (?1, ?2, ?3, ?4, ?5)",
                rusqlite::params![c.id, c.at, c.host, c.session, c.transcript],
            )
            .map(drop)
    }

    /// Newest first.
    pub fn chats(&self, limit: usize) -> Result<Vec<ChatRecord>> {
        let mut q = self.conn.prepare("SELECT id, at, host, session, transcript FROM chats ORDER BY at DESC LIMIT ?1")?;
        let rows = q.query_map([limit as i64], |r| {
            Ok(ChatRecord { id: r.get(0)?, at: r.get(1)?, host: r.get(2)?, session: r.get(3)?, transcript: r.get(4)? })
        })?;
        rows.collect()
    }

    pub fn remove_chat(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM chats WHERE id = ?1", [id]).map(drop)
    }
}

/// A Claude chat. `transcript` is baa-ui's JSON, opaque here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatRecord {
    pub id: i64,
    /// Unix seconds of the last message.
    pub at: i64,
    pub host: String,
    /// `claude`'s session id, so the chat resumes.
    pub session: Option<String>,
    pub transcript: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_frame_is_kept_and_a_broken_one_is_no_frame() {
        let store = Store::open(":memory:").unwrap();
        assert_eq!(store.window_frame().unwrap(), None);
        let frame = WindowFrame { display: Some("d1".into()), frame: [40., 60., 1400., 900.] };
        store.save_window_frame(&frame).unwrap();
        assert_eq!(store.window_frame().unwrap(), Some(frame));
        store.put("window", &"nonsense").unwrap();
        assert_eq!(store.window_frame().unwrap(), None);
    }

    #[test]
    fn downloads_are_kept_newest_first_and_one_per_file() {
        let store = Store::open(":memory:").unwrap();
        let rec = |path: &str, at| DownloadRecord { path: path.into(), url: "https://a.example/f".into(), bytes: 3, finished_at: at };
        store.record_download(&rec("/d/a", 1)).unwrap();
        store.record_download(&rec("/d/b", 2)).unwrap();
        store.record_download(&rec("/d/a", 3)).unwrap();
        let paths: Vec<String> = store.downloads().unwrap().into_iter().map(|d| d.path).collect();
        assert_eq!(paths, ["/d/a", "/d/b"]);
        store.remove_download("/d/a").unwrap();
        assert_eq!(store.downloads().unwrap().len(), 1);
    }
    use crate::{ProfileId, SidebarSide, TabId, Zone};

    #[test]
    fn clear_since_keeps_older_rows() {
        let store = Store::open(":memory:").unwrap();
        store.record_visit("https://old.example", "", 100).unwrap();
        store.record_visit("https://new.example", "", 200).unwrap();
        store.clear_history_since(150).unwrap();
        let urls: Vec<String> = store.recent_history(10).unwrap().into_iter().map(|h| h.url).collect();
        assert_eq!(urls, ["https://old.example"]);
        let rec = |path: &str, at| DownloadRecord { path: path.into(), url: "https://a.example/f".into(), bytes: 3, finished_at: at };
        store.record_download(&rec("/d/old", 100)).unwrap();
        store.record_download(&rec("/d/new", 200)).unwrap();
        store.clear_downloads_since(150).unwrap();
        let paths: Vec<String> = store.downloads().unwrap().into_iter().map(|d| d.path).collect();
        assert_eq!(paths, ["/d/old"]);
    }

    #[test]
    fn chats_are_newest_first_and_one_row_per_id() {
        let store = Store::open(":memory:").unwrap();
        let rec = |id, at| ChatRecord { id, at, host: "a.example".into(), session: Some("s".into()), transcript: "[]".into() };
        store.save_chat(&rec(1, 10)).unwrap();
        store.save_chat(&rec(2, 20)).unwrap();
        store.save_chat(&rec(1, 30)).unwrap();
        assert_eq!(store.chats(10).unwrap(), [rec(1, 30), rec(2, 20)]);
        assert_eq!(store.chats(1).unwrap().len(), 1);
        store.remove_chat(1).unwrap();
        assert_eq!(store.chats(10).unwrap(), [rec(2, 20)]);
    }

    #[test]
    fn favicons_round_trip() {
        let store = Store::open(":memory:").unwrap();
        store.save_favicon("https://a/f.ico", b"png1").unwrap();
        store.save_favicon("https://a/f.ico", b"png2").unwrap();
        assert_eq!(store.load_favicons().unwrap(), [("https://a/f.ico".to_string(), b"png2".to_vec())]);
    }

    #[test]
    fn history_records_searches_and_merges() {
        let store = Store::open(":memory:").unwrap();
        let now = crate::now() as i64;
        store.record_visit("https://docs.rs/rusqlite", "rusqlite - Rust", now - 30 * 86400).unwrap();
        for _ in 0..3 {
            store.record_visit("https://docs.rs/rusqlite", "", now - 30 * 86400).unwrap();
        }
        store.record_visit("https://docs.rs/serde", "", now).unwrap();
        store.set_history_title("https://docs.rs/serde", "Serde Docs").unwrap();
        store.record_visit("about:blank", "x", now).unwrap();
        store.record_visit("https://100%_sure.example", "", now).unwrap();

        let hit = |q: &str| store.search_history(q, 10).unwrap().into_iter().map(|h| h.url).collect::<Vec<_>>();
        assert_eq!(hit("DOCS rust"), ["https://docs.rs/rusqlite"], "every word, any case, url or title");
        assert_eq!(hit("docs"), ["https://docs.rs/serde", "https://docs.rs/rusqlite"], "recent beats frequent-but-old");
        assert_eq!(hit("%_"), ["https://100%_sure.example"], "wildcards are literal");
        let r = store.recent_history(10).unwrap();
        assert_eq!(r.len(), 3);
        assert_eq!(r[2], HistoryItem {
            url: "https://docs.rs/rusqlite".into(),
            title: "rusqlite - Rust".into(),
            visits: 4,
            last_visit: now - 30 * 86400
        });

        store
            .import_history(&[
                HistoryItem { url: "https://docs.rs/serde".into(), title: "old".into(), visits: 5, last_visit: 1 },
                HistoryItem { url: "https://new.example".into(), title: "New".into(), visits: 2, last_visit: 7 },
                HistoryItem { url: "file:///etc".into(), title: String::new(), visits: 1, last_visit: 7 },
            ])
            .unwrap();
        let serde = store.search_history("serde", 1).unwrap().remove(0);
        assert_eq!((serde.title.as_str(), serde.visits, serde.last_visit), ("Serde Docs", 6, now));
        store.remove_history("https://new.example").unwrap();
        assert_eq!(store.recent_history(10).unwrap().len(), 3);
        store.clear_history().unwrap();
        assert!(store.recent_history(10).unwrap().is_empty());
    }

    #[test]
    fn tabs_pinned_before_pinned_urls_existed_take_their_current_url() {
        let store = Store::open(":memory:").unwrap();
        let mut s = Session::first_run();
        let sp = s.active_space().unwrap();
        let a = s.open_tab(sp, "https://a/now", 0);
        s.toggle_pin(a);
        s.open_tab(sp, "https://today", 1);
        // As an older baa wrote it: no pinned_url at all.
        let mut json = serde_json::to_value(&s).unwrap();
        for t in json["tabs"].as_array_mut().unwrap() {
            t.as_object_mut().unwrap().remove("pinned_url");
        }
        store.put("session", &json).unwrap();
        let s = store.load_session().unwrap();
        assert_eq!(s.tab(a).unwrap().pinned_url.as_deref(), Some("https://a/now"));
        assert!(s.tabs(sp, Zone::Today).all(|t| t.pinned_url.is_none()));
    }

    #[test]
    fn session_round_trip_skips_incognito() {
        let mut s = Session::first_run();
        let sp = s.active_space().unwrap();
        let a = s.open_tab(sp, "https://a", 10);
        s.tab_mut(a).unwrap().favicon = Some("https://a/f.ico".into());
        let b = s.open_tab(sp, "https://b", 11);
        s.toggle_pin(b);
        s.open_tab(sp, "https://c", 12);
        let c = s.tabs(sp, Zone::Today).next().unwrap().id;
        s.close_tab(c, 13);
        let work = s.add_space("Work", "💼", None);
        s.space_mut(work).unwrap().sidebar_side = Some(SidebarSide::Right);
        let incog = s.add_ephemeral_space("Incognito", ProfileId(u64::MAX));
        s.open_tab(incog, "https://secret", 14);
        s.sidebar_collapsed = true;

        let store = Store::init(Connection::open_in_memory().unwrap()).unwrap();
        store.save_session(&s).unwrap();
        let back = store.load_session().unwrap();

        assert_eq!(back.spaces().len(), 2);
        assert_eq!(back.space(work), s.space(work));
        assert_eq!(back.space(sp), s.space(sp));
        assert_eq!(back.profiles(), s.profiles());
        assert_eq!(back.tabs(sp, Zone::Pinned).collect::<Vec<_>>(), s.tabs(sp, Zone::Pinned).collect::<Vec<_>>());
        assert_eq!(back.tabs(sp, Zone::Today).collect::<Vec<_>>(), s.tabs(sp, Zone::Today).collect::<Vec<_>>());
        assert_eq!(back.archived(), s.archived());
        assert_eq!(back.active_space(), Some(sp), "incognito was active, so the first Space opens");
        assert!(back.tabs.iter().all(|t| t.space != incog));
        assert!(back.sidebar_collapsed, "the window's own state is kept, incognito or not");
        assert_eq!(back.last_id, s.last_id);
    }

    /// A session as baa 0.1.9 saved it: a split of two tabs.
    const SESSION_0_1_9: &str = r#"{"profiles":[{"id":1,"name":"Personal"}],"spaces":[{"id":2,"name":"Personal","icon":"🐑","accent":7118079,"accent_to":null,"accent_mid":null,"mode":"Auto","profile":1,"sidebar_side":null,"active_tab":4,"split":{"tabs":[5,4],"widths":[0.25,0.75]}}],"tabs":[{"id":5,"space":2,"zone":"Today","folder":null,"url":"https://c/","pinned_url":null,"title":"","favicon":null,"last_active":14,"archived_at":null},{"id":4,"space":2,"zone":"Today","folder":null,"url":"https://b/","pinned_url":null,"title":"","favicon":null,"last_active":14,"archived_at":null},{"id":3,"space":2,"zone":"Today","folder":null,"url":"https://a/","pinned_url":null,"title":"","favicon":null,"last_active":12,"archived_at":null}],"folders":[],"archive":[],"active_space":2,"sidebar_collapsed":false,"last_id":5}"#;

    fn stored_session(store: &Store) -> String {
        store.get("session").unwrap().unwrap()
    }

    #[test]
    fn an_old_session_loads_and_is_saved_as_it_was() {
        let store = Store::open(":memory:").unwrap();
        store.conn.execute("INSERT INTO kv VALUES ('session', ?1)", [SESSION_0_1_9]).unwrap();
        let s = store.load_session().unwrap();
        let space = &s.spaces()[0];
        let split = s.shown_split(space.id).expect("the split is on screen");
        assert_eq!((split.tabs.clone(), split.widths.clone()), (vec![TabId(5), TabId(4)], vec![0.25, 0.75]));
        store.save_session(&s).unwrap();
        assert_eq!(stored_session(&store), SESSION_0_1_9, "an older baa reads what this one saves");
    }

    /// baa 0.2 to 0.4 had a mail client: its pane could be in a split and its settings are in the JSON.
    #[test]
    fn a_session_and_settings_with_mail_in_them_still_load() {
        let store = Store::open(":memory:").unwrap();
        let old = SESSION_0_1_9.replace(r#""split":{"tabs":[5,4],"widths":[0.25,0.75]}"#, r#""split":{"tabs":["mail",4],"widths":[0.4,0.6]},"showing":"Mail""#);
        assert_ne!(old, SESSION_0_1_9);
        store.conn.execute("INSERT INTO kv VALUES ('session', ?1)", [&old]).unwrap();
        let s = store.load_session().unwrap();
        let space = &s.spaces()[0];
        assert_eq!((space.split.clone(), space.active_tab), (None, Some(TabId(4))));
        assert_eq!(s.tabs(space.id, Zone::Today).count(), 3, "no tab is lost");
        let settings: crate::Settings = serde_json::from_str(r#"{"reduce_motion":true,"mail":{"enabled":true,"remote_images":"Never"}}"#).unwrap();
        assert!(settings.reduce_motion);
    }

    #[test]
    fn folders_from_before_groups_load_pinned_and_groups_round_trip() {
        let store = Store::open(":memory:").unwrap();
        let old = SESSION_0_1_9.replace(
            r#""folders":[]"#,
            r#""folders":[{"id":6,"space":2,"name":"Reading","collapsed":false,"parent":null,"live":null}]"#,
        );
        store.conn.execute("INSERT INTO kv VALUES ('session', ?1)", [&old]).unwrap();
        let mut s = store.load_session().unwrap();
        let f = s.folder(crate::FolderId(6)).unwrap();
        assert!(f.pinned && !f.auto && f.color.is_none() && f.icon.is_none());
        let g = s.add_group(&[TabId(4), TabId(3)], "Sheep", true).unwrap();
        s.set_folder_icon(g, Some("🐑".into()));
        s.set_folder_color(g, Some(5));
        store.save_session(&s).unwrap();
        let back = store.load_session().unwrap();
        assert_eq!(back.folder(g), s.folder(g));
        assert_eq!(back.today_entries(back.spaces()[0].id), s.today_entries(s.spaces()[0].id));
    }

    /// Private mode: what is done to groups in an incognito Space never reaches baa.db.
    #[test]
    fn groups_in_an_incognito_space_are_never_saved() {
        let store = Store::open(":memory:").unwrap();
        let mut s = Session::first_run();
        let sp = s.active_space().unwrap();
        s.add_folder(sp, "Mine");
        let incog = s.add_ephemeral_space("Incognito", ProfileId(u64::MAX));
        let a = s.open_tab(incog, "https://secret-a/", 1);
        let b = s.open_tab(incog, "https://secret-b/", 2);
        let c = s.open_tab(incog, "https://secret-c/", 3);
        let saved = |s: &Session| {
            store.save_session(s).unwrap();
            let json = stored_session(&store);
            assert!(!json.contains("secret") && !json.contains("Hidden"), "{json}");
            let back = store.load_session().unwrap();
            assert_eq!(back.folders(sp).map(|f| f.name.as_str()).collect::<Vec<_>>(), ["Mine"]);
            assert!(back.archived().is_empty());
        };
        let g = s.add_group(&[a, b], "Hidden", true).unwrap();
        saved(&s);
        s.rename_folder(g, "Hidden too");
        saved(&s);
        s.set_folder_color(g, Some(1));
        s.set_folder_icon(g, Some("🕶".into()));
        saved(&s);
        s.pin_folder(g);
        saved(&s);
        s.unpin_folder(g);
        s.move_folder(g, false, usize::MAX);
        saved(&s);
        s.move_folder(g, true, 0);
        saved(&s);
        s.move_folder(g, false, 0);
        let auto = s.add_group(&[c, a], "Hidden auto", true).unwrap();
        s.close_tab(c, 4);
        assert!(s.folder(auto).is_none(), "dissolved");
        saved(&s);
        s.close_folder(g, 5);
        saved(&s);
        assert_eq!(s.reopen_closed(6), Some(b), "the reopen stack is memory, so incognito keeps it");
        saved(&s);
    }

    struct TempDir(std::path::PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("baa-model-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }
        fn db(&self) -> std::path::PathBuf {
            self.0.join("baa.db")
        }
        fn bak(&self) -> std::path::PathBuf {
            self.0.join("baa.db.bak")
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn schema_of(store: &Store) -> u32 {
        store.conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap()
    }

    #[test]
    fn unreadable_settings_are_an_error() {
        let store = Store::open(":memory:").unwrap();
        store.put("settings", &serde_json::json!({ "archive_after_hours": "soon" })).unwrap();
        assert!(store.load_settings().is_err());
    }

    #[test]
    fn a_fresh_database_gets_the_schema_and_no_backup() {
        let dir = TempDir::new("fresh");
        let store = Store::open(dir.db()).unwrap();
        assert_eq!(schema_of(&store), SCHEMA);
        assert!(!dir.bak().exists());
        drop(store);
        Store::open(dir.db()).unwrap();
        assert!(!dir.bak().exists(), "a database this build made is not backed up");
    }

    #[test]
    fn a_newer_schema_is_refused_and_the_file_is_left_as_it_was() {
        let dir = TempDir::new("newer");
        {
            let store = Store::open(dir.db()).unwrap();
            store.save_settings(&Settings { reduce_motion: true, ..Settings::default() }).unwrap();
            store.conn.pragma_update(None, "user_version", SCHEMA + 1).unwrap();
        }
        let before = std::fs::read(dir.db()).unwrap();
        let Err(e) = Store::open(dir.db()) else { panic!("a newer database opened") };
        assert!(e.to_string().starts_with(&format!("baa.db was written by a newer baa (data version {}", SCHEMA + 1)));
        assert_eq!(std::fs::read(dir.db()).unwrap(), before);
        assert!(!dir.bak().exists());
    }

    #[test]
    fn an_older_schema_is_backed_up_once_then_carries_the_current_one() {
        let older = SCHEMA - 1;
        let dir = TempDir::new("older");
        {
            let store = Store::open(dir.db()).unwrap();
            store.save_settings(&Settings { reduce_motion: true, ..Settings::default() }).unwrap();
            store.conn.pragma_update(None, "user_version", older).unwrap();
        }
        std::fs::write(dir.bak(), b"an older backup").unwrap();
        let store = Store::open(dir.db()).unwrap();
        assert_eq!(schema_of(&store), SCHEMA);
        assert!(store.load_settings().unwrap().reduce_motion);

        let bak = Store { conn: Connection::open(dir.bak()).unwrap() };
        assert!(bak.load_settings().unwrap().reduce_motion, "the backup replaced the older one");
        assert_eq!(schema_of(&bak), older, "the backup is the data as it was");
        drop((store, bak));

        std::fs::remove_file(dir.bak()).unwrap();
        Store::open(dir.db()).unwrap();
        assert!(!dir.bak().exists(), "backed up once");
    }

    #[test]
    fn the_backup_never_holds_an_incognito_space() {
        let dir = TempDir::new("incognito");
        {
            let store = Store::open(dir.db()).unwrap();
            let mut s = Session::first_run();
            let sp = s.active_space().unwrap();
            s.open_tab(sp, "https://kept.example/", 1);
            let incog = s.add_ephemeral_space("Incognito", ProfileId(u64::MAX));
            s.open_tab(incog, "https://secret.example/incognito", 2);
            store.save_session(&s).unwrap();
            store.conn.pragma_update(None, "user_version", 0).unwrap();
        }
        drop(Store::open(dir.db()).unwrap());
        let has = |bytes: &[u8], what: &str| bytes.windows(what.len()).any(|w| w == what.as_bytes());
        let bak = std::fs::read(dir.bak()).unwrap();
        assert!(has(&bak, "https://kept.example/"), "the backup holds the session");
        assert!(!has(&bak, "secret.example"));
        assert!(!has(&std::fs::read(dir.db()).unwrap(), "secret.example"));
    }

    #[test]
    fn onboarding_waits_until_it_is_finished_and_never_for_an_existing_user() {
        let new = Store::open(":memory:").unwrap();
        assert!(new.onboarding_pending().unwrap());
        new.save_session(&Session::first_run()).unwrap();
        assert!(new.onboarding_pending().unwrap(), "quit half-way: it comes back");
        new.set_onboarding_pending(false).unwrap();
        assert!(!new.onboarding_pending().unwrap());

        let old = Store::open(":memory:").unwrap();
        old.save_session(&Session::first_run()).unwrap();
        assert!(!old.onboarding_pending().unwrap(), "used baa before the flow existed");
    }

    #[test]
    fn empty_db_is_first_run_and_settings_persist() {
        let dir = std::env::temp_dir().join(format!("baa-model-{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&dir);
        {
            let store = Store::open(&dir).unwrap();
            assert_eq!(store.load_session().unwrap().spaces().len(), 1);
            assert_eq!(store.load_settings().unwrap(), Settings::default());
            let settings = Settings { reduce_motion: true, ..Settings::default() };
            store.save_settings(&settings).unwrap();
        }
        let store = Store::open(&dir).unwrap();
        assert!(store.load_settings().unwrap().reduce_motion);
        drop(store);
        for ext in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{ext}", dir.display()));
        }
    }
}
