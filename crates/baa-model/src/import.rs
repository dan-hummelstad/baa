//! Reads other browsers' files on this machine: history here, [`bookmarks`] and [`cookies`]
//! in their own files, and Arc's sidebar.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rusqlite::Connection;
use serde_json::Value;

use crate::store::is_web;
use crate::HistoryItem;

mod bookmarks;
mod cookies;

pub use bookmarks::{read_bookmarks, Bookmarks};
pub use cookies::{read_cookies, Cookie};

pub type Error = Box<dyn std::error::Error + Send + Sync>;

// ponytail: newest 20k rows per browser; older history stays behind.
const HISTORY_CAP: usize = 20_000;
/// Seconds between 1601-01-01 (Chromium's epoch) and 1970-01-01.
const CHROMIUM_EPOCH: i64 = 11_644_473_600;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    /// `keychain`: the Keychain item that holds the key its cookies are encrypted with.
    Chromium { keychain: &'static str },
    Firefox,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub name: &'static str,
    /// Its macOS bundle id, for its icon.
    pub bundle: &'static str,
    pub profile: Option<String>,
    /// The browser's own folder, which holds `dir`.
    pub root: PathBuf,
    pub dir: PathBuf,
    pub kind: SourceKind,
}

impl Source {
    /// macOS keeps the browser's files from baa until the user allows it.
    pub fn denied(&self) -> bool {
        is_denied(&self.dir)
    }

    /// Arc's own list of Spaces and pinned tabs; it keeps those instead of bookmarks.
    pub fn arc_sidebar(&self) -> Option<PathBuf> {
        (self.name == ARC).then(|| self.root.with_file_name("StorableSidebar.json"))
    }
}

const ARC: &str = "Arc";

/// (name, bundle id, folder, Keychain item)
#[cfg(not(windows))]
const CHROMIUM: &[(&str, &str, &str, &str)] = &[
    (ARC, "company.thebrowser.Browser", "Arc/User Data", "Arc Safe Storage"),
    ("Dia", "company.thebrowser.dia", "Dia/User Data", "Dia Safe Storage"),
    ("Google Chrome", "com.google.Chrome", "Google/Chrome", "Chrome Safe Storage"),
    ("Helium", "net.imput.helium", "net.imput.helium", "Helium Storage Key"),
    ("Microsoft Edge", "com.microsoft.edgemac", "Microsoft Edge", "Microsoft Edge Safe Storage"),
    ("Brave", "com.brave.Browser", "BraveSoftware/Brave-Browser", "Brave Safe Storage"),
    ("Vivaldi", "com.vivaldi.Vivaldi", "Vivaldi", "Vivaldi Safe Storage"),
];
#[cfg(not(windows))]
const GECKO: &[(&str, &str, &str)] =
    &[("Firefox", "org.mozilla.firefox", "Firefox/Profiles"), ("Zen", "app.zen-browser.zen", "zen/Profiles")];

// ponytail: Windows paths are from the browsers' docs, untested; Arc, Dia and Helium on
// Windows are left out.
#[cfg(windows)]
const CHROMIUM: &[(&str, &str, &str, &str)] = &[
    ("Google Chrome", "", "Local/Google/Chrome/User Data", ""),
    ("Microsoft Edge", "", "Local/Microsoft/Edge/User Data", ""),
    ("Brave", "", "Local/BraveSoftware/Brave-Browser/User Data", ""),
    ("Vivaldi", "", "Local/Vivaldi/User Data", ""),
];
#[cfg(windows)]
const GECKO: &[(&str, &str, &str)] =
    &[("Firefox", "", "Roaming/Mozilla/Firefox/Profiles"), ("Zen", "", "Roaming/zen/Profiles")];

/// The browsers on this machine, a [`Source`] per profile. A browser whose files macOS keeps
/// from baa is listed with its default profile, [`Source::denied`]. Reads files, so not for
/// the main thread: macOS may ask the user before it answers.
pub fn sources() -> Vec<Source> {
    // Git's shell sets HOME on Windows too, to wherever the user likes.
    let Some(home) = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from) else {
        return Vec::new();
    };
    sources_in(&home.join(if cfg!(windows) { "AppData" } else { "Library/Application Support" }))
}

fn sources_in(data: &Path) -> Vec<Source> {
    let mut out = Vec::new();
    for &(name, bundle, folder, keychain) in CHROMIUM {
        let root = data.join(folder);
        let kind = SourceKind::Chromium { keychain };
        let source = |dir: &str, profile| Source { name, bundle, profile, dir: root.join(dir), root: root.clone(), kind };
        let mut found: Vec<Source> = match name {
            // Arc's Spaces come in whole, each with its own profile's cookies.
            ARC => Vec::new(),
            _ => chromium_profiles(&root).into_iter().map(|(dir, profile)| source(&dir, Some(profile))).collect(),
        };
        if found.is_empty() {
            found.push(source("Default", None));
        }
        found.retain(|s| s.dir.join("History").is_file() || s.denied());
        if let [only] = found.as_mut_slice() {
            only.profile = None;
        }
        out.append(&mut found);
    }
    for &(name, bundle, folder) in GECKO {
        let root = data.join(folder);
        let dir = newest_profile(&root).or_else(|| is_denied(&root).then(|| root.clone()));
        out.extend(dir.map(|dir| Source { name, bundle, profile: None, root, dir, kind: SourceKind::Firefox }));
    }
    out
}

fn is_denied(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_err_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied)
}

/// (folder, name) of each profile, as Chromium lists them for its own profile menu.
fn chromium_profiles(root: &Path) -> Vec<(String, String)> {
    let state = std::fs::read(root.join("Local State")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    let Some(Value::Object(profiles)) = state.map(|mut s| s["profile"]["info_cache"].take()) else { return Vec::new() };
    profiles
        .into_iter()
        .map(|(dir, info)| {
            let name = info["name"].as_str().unwrap_or(&dir).to_string();
            (dir, name)
        })
        .collect()
}

/// The Firefox profile whose places.sqlite was written last: the one in use.
fn newest_profile(profiles: &Path) -> Option<PathBuf> {
    std::fs::read_dir(profiles)
        .ok()?
        .flatten()
        .filter_map(|e| Some((e.path().join("places.sqlite").metadata().ok()?.modified().ok()?, e.path())))
        .max()
        .map(|(_, p)| p)
}

/// Runs `read` on a copy of `file`, so it works while the browser that owns it runs.
fn with_copy<T>(file: &Path, read: impl FnOnce(&Connection) -> Result<T, Error>) -> Result<T, Error> {
    static COPIES: AtomicU64 = AtomicU64::new(0);
    let n = COPIES.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("baa-import-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let result = (|| {
        let db = dir.join("copy.sqlite");
        std::fs::copy(file, &db)?;
        let mut wal = file.to_path_buf().into_os_string();
        wal.push("-wal");
        if Path::new(&wal).is_file() {
            std::fs::copy(&wal, dir.join("copy.sqlite-wal"))?;
        }
        // Opened writable, not read-only: SQLite must write the -shm to read a copied -wal.
        // It is our throwaway copy.
        read(&Connection::open(&db)?)
    })();
    let _ = std::fs::remove_dir_all(&dir);
    result
}

/// Newest first.
pub fn read_history(source: &Source) -> Result<Vec<HistoryItem>, Error> {
    let (file, sql) = match source.kind {
        SourceKind::Chromium { .. } => ("History", format!(
            "SELECT url, title, visit_count, last_visit_time / 1000000 - {CHROMIUM_EPOCH} FROM urls \
             WHERE hidden = 0 AND visit_count > 0 AND (url LIKE 'http://%' OR url LIKE 'https://%') \
             ORDER BY last_visit_time DESC LIMIT {HISTORY_CAP}"
        )),
        SourceKind::Firefox => ("places.sqlite", format!(
            "SELECT url, title, visit_count, last_visit_date / 1000000 FROM moz_places \
             WHERE hidden = 0 AND visit_count > 0 AND last_visit_date IS NOT NULL \
             AND (url LIKE 'http://%' OR url LIKE 'https://%') \
             ORDER BY last_visit_date DESC LIMIT {HISTORY_CAP}"
        )),
    };
    with_copy(&source.dir.join(file), |conn| {
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map([], |r| {
            Ok(HistoryItem {
                url: r.get(0)?,
                title: r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                visits: r.get(2)?,
                last_visit: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub url: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    Tab(Link),
    Folder { name: String, items: Vec<Item> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArcSpace {
    pub name: String,
    pub emoji: Option<String>,
    /// The folder in `User Data` of the profile it browses with.
    pub profile: String,
    /// The pinned section only; Arc's unpinned tabs are ephemeral.
    pub pinned: Vec<Item>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ArcSidebar {
    pub spaces: Vec<ArcSpace>,
    pub favorites: Vec<Link>,
}

/// Parses Arc's `StorableSidebar.json`. Its lists alternate `id, object`; items point
/// at their children by id.
pub fn read_arc_sidebar(path: &Path) -> Result<ArcSidebar, Error> {
    let root: Value = serde_json::from_slice(&std::fs::read(path)?)?;
    let containers = root["sidebar"]["containers"].as_array().ok_or("no sidebar.containers")?;
    let c = containers.iter().find(|c| c.get("spaces").is_some()).ok_or("no spaces container")?;
    let objects = |key: &str| c[key].as_array().into_iter().flatten().filter(|v| v.is_object());
    let items: HashMap<&str, &Value> = objects("items").filter_map(|i| Some((i["id"].as_str()?, i))).collect();
    let children = |id: &str| -> Vec<&Value> {
        let ids = items.get(id).and_then(|i| i["childrenIds"].as_array());
        ids.into_iter().flatten().filter_map(|id| items.get(id.as_str()?).copied()).collect()
    };

    let spaces = objects("spaces")
        .map(|s| {
            // containerIDs: ["pinned", <id>, "unpinned", <id>]
            let ids = s["containerIDs"].as_array().map(Vec::as_slice).unwrap_or_default();
            let pinned = ids
                .windows(2)
                .find(|w| w[0] == "pinned")
                .and_then(|w| w[1].as_str())
                .map(|id| children(id).into_iter().filter_map(|i| arc_item(i, &children)).collect())
                .unwrap_or_default();
            let icon = &s["customInfo"]["iconType"];
            let emoji = icon["emoji_v2"].as_str().map(String::from).or_else(|| {
                let c = char::from_u32(icon["emoji"].as_u64()?.try_into().ok()?)?;
                Some(c.to_string())
            });
            let profile = s["profile"]["custom"]["_0"]["directoryBasename"].as_str().unwrap_or("Default").into();
            ArcSpace { name: s["title"].as_str().unwrap_or("Arc").into(), emoji, profile, pinned }
        })
        .collect();

    // topAppsContainerIDs: [<profile>, <id>, ...]; one favourites container per Arc profile.
    let favorites = c["topAppsContainerIDs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .flat_map(&children)
        .flat_map(|i| arc_tabs(i, &children))
        .collect();
    Ok(ArcSidebar { spaces, favorites })
}

fn arc_item<'a>(item: &'a Value, children: &impl Fn(&str) -> Vec<&'a Value>) -> Option<Item> {
    if item["data"].get("list").is_some() {
        let name = item["title"].as_str().unwrap_or("Folder").into();
        let id = item["id"].as_str().unwrap_or_default();
        let items = children(id).into_iter().filter_map(|c| arc_item(c, children)).collect();
        return Some(Item::Folder { name, items });
    }
    arc_tab(item).map(Item::Tab)
}

/// The tab itself, or every tab under a folder, depth first.
fn arc_tabs<'a>(item: &'a Value, children: &impl Fn(&str) -> Vec<&'a Value>) -> Vec<Link> {
    match arc_tab(item) {
        Some(t) => vec![t],
        None => children(item["id"].as_str().unwrap_or_default())
            .into_iter()
            .flat_map(|c| arc_tabs(c, children))
            .collect(),
    }
}

fn arc_tab(item: &Value) -> Option<Link> {
    let tab = item["data"].get("tab")?;
    let url = tab["savedURL"].as_str().filter(|u| is_web(u))?;
    // A renamed tab keeps its name in the item's own title.
    let title = item["title"].as_str().or(tab["savedTitle"].as_str()).unwrap_or_default();
    Some(Link { url: url.into(), title: title.into() })
}

#[cfg(test)]
pub(crate) fn test_source(dir: &Path, kind: SourceKind) -> Source {
    Source { name: "Test", bundle: "", profile: None, root: dir.into(), dir: dir.into(), kind }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The folders are the Mac's; Windows' list has other ones, and no Arc.
    #[cfg(not(windows))]
    #[test]
    fn a_browser_is_listed_per_profile_and_arc_once() {
        let data = std::env::temp_dir().join(format!("baa-sources-{}", std::process::id()));
        let touch = |rel: &str, text: &str| {
            let file = data.join(rel);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        };
        let two = r#"{"profile":{"info_cache":{"Default":{"name":"Me"},"Profile 1":{"name":"Work"},"Profile 2":{"name":"Empty"}}}}"#;
        touch("Google/Chrome/Local State", two);
        touch("Google/Chrome/Default/History", "");
        touch("Google/Chrome/Profile 1/History", "");
        touch("Arc/User Data/Local State", two);
        touch("Arc/User Data/Default/History", "");
        touch("Vivaldi/Default/History", "");
        std::fs::create_dir_all(data.join("Microsoft Edge")).unwrap();
        touch("Firefox/Profiles/a.default/places.sqlite", "");
        let found: Vec<_> = sources_in(&data).into_iter().map(|s| (s.name, s.profile, s.dir.strip_prefix(&data).unwrap().display().to_string())).collect();
        let _ = std::fs::remove_dir_all(&data);
        assert_eq!(found, [
            ("Arc", None, "Arc/User Data/Default".to_string()),
            ("Google Chrome", Some("Me".to_string()), "Google/Chrome/Default".into()),
            ("Google Chrome", Some("Work".into()), "Google/Chrome/Profile 1".into()),
            ("Vivaldi", None, "Vivaldi/Default".into()),
            ("Firefox", None, "Firefox/Profiles/a.default".into()),
        ]);
    }

    #[cfg(unix)]
    #[test]
    fn a_browser_macos_keeps_private_is_listed_as_denied() {
        use std::os::unix::fs::PermissionsExt as _;
        let data = std::env::temp_dir().join(format!("baa-denied-{}", std::process::id()));
        let dir = data.join("Google/Chrome/Default");
        std::fs::create_dir_all(&dir).unwrap();
        let mode = |m| std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(m)).unwrap();
        mode(0o000);
        let found = sources_in(&data);
        let denied: Vec<_> = found.iter().map(|s| (s.name, s.denied())).collect();
        mode(0o700);
        let _ = std::fs::remove_dir_all(&data);
        assert_eq!(denied, [("Google Chrome", true)]);
    }

    #[test]
    fn arc_sidebar_fixture() {
        let tab = |id: &str, parent: &str, url: &str, title: Option<&str>| {
            serde_json::json!({"id": id, "parentID": parent, "childrenIds": [], "title": title,
                "data": {"tab": {"savedURL": url, "savedTitle": format!("saved {id}")}}})
        };
        let list = |id: &str, parent: &str, title: &str, kids: &[&str]| {
            serde_json::json!({"id": id, "parentID": parent, "childrenIds": kids, "title": title,
                "data": {"list": {}}})
        };
        let container = |id: &str, kids: &[&str]| {
            serde_json::json!({"id": id, "parentID": null, "childrenIds": kids, "title": null,
                "data": {"itemContainer": {"containerType": {"spaceItems": {"_0": "S1"}}}}})
        };
        let items = [
            container("P1", &["F1", "T1"]),
            container("U1", &["T9"]),
            container("TOP", &["FAV"]),
            list("F1", "P1", "Work", &["T2", "F2"]),
            list("F2", "F1", "Nested", &["T3"]),
            tab("T1", "P1", "https://one", Some("Renamed")),
            tab("T2", "F1", "https://two", None),
            tab("T3", "F2", "https://three", None),
            tab("T9", "U1", "https://today", None),
            tab("FAV", "TOP", "https://fav", None),
        ];
        let items: Vec<Value> = items.into_iter().flat_map(|i| [i["id"].clone(), i]).collect();
        let json = serde_json::json!({"version": 1, "sidebar": {"containers": [
            {"global": {}},
            {"spaces": ["S1", {"id": "S1", "title": "Home", "profile": {"default": true},
                "containerIDs": ["pinned", "P1", "unpinned", "U1"],
                "customInfo": {"iconType": {"emoji": 128038, "emoji_v2": "🐦"}}},
                "S2", {"id": "S2", "title": "Dev", "profile": {"custom": {"_0": {"directoryBasename": "Profile 1"}}}, "containerIDs": [], "customInfo": {"iconType": {"icon": "planet"}}}],
             "topAppsContainerIDs": [{"default": true}, "TOP"],
             "items": items}
        ]}});
        let path = std::env::temp_dir().join(format!("baa-arc-{}.json", std::process::id()));
        std::fs::write(&path, json.to_string()).unwrap();
        let arc = read_arc_sidebar(&path).unwrap();
        let _ = std::fs::remove_file(&path);

        let t = |url: &str, title: &str| Link { url: url.into(), title: title.into() };
        assert_eq!(arc, ArcSidebar {
            spaces: vec![
                ArcSpace {
                    name: "Home".into(),
                    emoji: Some("🐦".into()),
                    profile: "Default".into(),
                    pinned: vec![
                        Item::Folder {
                            name: "Work".into(),
                            items: vec![
                                Item::Tab(t("https://two", "saved T2")),
                                Item::Folder {
                                    name: "Nested".into(),
                                    items: vec![Item::Tab(t("https://three", "saved T3"))]
                                },
                            ]
                        },
                        Item::Tab(t("https://one", "Renamed")),
                    ],
                },
                ArcSpace { name: "Dev".into(), emoji: None, profile: "Profile 1".into(), pinned: vec![] },
            ],
            favorites: vec![t("https://fav", "saved FAV")],
        });
    }

    #[test]
    fn chromium_history_copy() {
        let dir = std::env::temp_dir().join(format!("baa-chromium-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("History");
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE urls (url TEXT, title TEXT, visit_count INTEGER, last_visit_time INTEGER, hidden INTEGER);
             INSERT INTO urls VALUES ('https://a', 'A', 3, 13000000000000000, 0),
               ('https://hidden', '', 1, 13000000000000000, 1),
               ('chrome://settings', '', 9, 13000000000000000, 0),
               ('https://never', '', 0, 13000000000000000, 0);",
        )
        .unwrap();
        // The connection stays open, as when the browser is running: rows live in the -wal.
        let got = read_history(&test_source(&dir, SourceKind::Chromium { keychain: "" })).unwrap();
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(got, [HistoryItem {
            url: "https://a".into(),
            title: "A".into(),
            visits: 3,
            last_visit: 13_000_000_000 - CHROMIUM_EPOCH
        }]);
    }
}
