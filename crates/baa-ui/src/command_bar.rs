//! ⌘T / ⌘L command bar (PLAN.md §3, pen.dev "Arc — Command Bar"): URL or
//! search with the engine's suggestions as you type, fuzzy matches over open
//! tabs, Spaces and quick commands, each with its keyboard shortcut. Every action the keymap
//! binds can be typed too, where it would run.

use std::cell::RefCell;

use crate::{
    pages::{self, Page},
    settings::Row as SettingRow,
};
use baa_model::{FolderId, HistoryItem, Session, Settings, SpaceId, TabId};
use baa_web::{Suggestion, WebHost};
use gpui::{Context, Modifiers, SharedString, Window};

use crate::{
    actions,
    browser::{host_of, tab_title, Browser},
    fuzzy,
    input::{Key, TextField},
    motion::{Feel, Spring},
};

mod keys;
mod view;
pub(crate) use keys::{chips, keyed, stroke_chips, Keyed};

const MAX_ROWS: usize = 9;
const MAX_SUGGESTIONS: usize = 4;
/// Pages listed under a typed address.
const MAX_PAGES: usize = 6;
/// Pages and settings rows that join a plain-word search, each.
const MAX_EXTRA: usize = 3;
/// Visited pages listed under a typed query.
const MAX_HISTORY: usize = 3;
/// Typing pauses this long before asking the search engine.
const SUGGEST_DELAY: std::time::Duration = std::time::Duration::from_millis(120);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    /// ⌘T: Enter opens a new tab.
    NewTab,
    /// ⌘L: prefilled with the current URL; Enter navigates the current tab.
    Address,
    /// ⌘Y: searches pages visited before; Enter opens one in a new tab.
    History,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    NewSpace,
    NewFolder,
    NewLiveFolder,
    NewWindow,
    NewIncognitoWindow,
    ToggleSidebar,
    CopyUrl,
    Find,
    ReopenClosedTab,
    RenameSpace,
    ChangeSpaceColor,
    DeleteSpace,
    SwapSidebarSide,
    DevTools,
    Extensions,
    ExtensionStore,
    Print,
    ViewSource,
    ReaderMode,
    PictureInPicture,
    TranslatePage,
    MuteTab,
    SiteSettings,
    Downloads,
    History,
    ClearHistory,
    Settings,
    ImportFromArc,
    SetUpPasswords,
    ClearToday,
    RoundUpTabs,
    Archive,
    SplitView,
    ResponsiveView,
    OpenMail,
    ClearDownloads,
}

/// In the order an empty bar lists them.
const COMMANDS: [(Command, &str); 36] = [
    (Command::NewSpace, "New Space"),
    (Command::ToggleSidebar, "Toggle Sidebar"),
    (Command::CopyUrl, "Copy URL"),
    (Command::Find, "Find in Page"),
    (Command::ReopenClosedTab, "Reopen Closed Tab"),
    (Command::NewWindow, "New Window"),
    (Command::NewIncognitoWindow, "New Incognito Window"),
    (Command::NewFolder, "New Folder"),
    (Command::NewLiveFolder, "New Live Folder from This Page"),
    (Command::RenameSpace, "Rename Space"),
    (Command::ChangeSpaceColor, "Change Space Color"),
    (Command::SwapSidebarSide, "Move Sidebar to Other Side"),
    (Command::DevTools, "Developer Tools"),
    (Command::Extensions, "Extensions"),
    (Command::ExtensionStore, "Chrome Web Store"),
    (Command::DeleteSpace, "Delete Space"),
    (Command::Print, "Print…"),
    (Command::ViewSource, "View Page Source"),
    (Command::ReaderMode, "Reader Mode"),
    (Command::PictureInPicture, "Picture in Picture"),
    (Command::TranslatePage, "Translate Page"),
    (Command::MuteTab, "Mute or Unmute Tab"),
    (Command::SiteSettings, "Site Settings"),
    (Command::Downloads, "Downloads"),
    (Command::History, "History"),
    (Command::ClearHistory, "Clear Browsing Data…"),
    (Command::Settings, "Settings"),
    (Command::ImportFromArc, "Import Spaces from Arc"),
    (Command::SetUpPasswords, "Password Manager Extensions"),
    (Command::ClearToday, "Clear Today"),
    (Command::RoundUpTabs, "Round Up Tabs"),
    (Command::Archive, "Archived Tabs"),
    (Command::SplitView, "Split View"),
    (Command::ResponsiveView, "Responsive View"),
    (Command::OpenMail, "Open Mail"),
    (Command::ClearDownloads, "Clear Downloads List"),
];
/// How many an empty bar shows, after recent tabs.
const QUICK_COMMANDS: usize = 6;

impl Command {
    /// The action it runs when it has one, for its shortcut chips.
    pub(crate) fn action(self) -> Option<Box<dyn gpui::Action>> {
        Some(match self {
            Command::NewSpace => Box::new(actions::NewSpace),
            Command::NewWindow => Box::new(actions::NewWindow),
            Command::NewIncognitoWindow => Box::new(actions::NewIncognitoWindow),
            Command::ToggleSidebar => Box::new(actions::ToggleSidebar),
            Command::CopyUrl => Box::new(actions::CopyUrl),
            Command::Find => Box::new(actions::Find),
            Command::ReopenClosedTab => Box::new(actions::ReopenClosedTab),
            Command::DevTools => Box::new(actions::DevTools),
            Command::Print => Box::new(actions::Print),
            Command::ViewSource => Box::new(actions::ViewSource),
            Command::ReaderMode => Box::new(actions::ReaderMode),
            Command::PictureInPicture => Box::new(actions::PictureInPicture),
            Command::MuteTab => Box::new(actions::MuteTab),
            Command::Downloads => Box::new(actions::ShowDownloads),
            Command::History => Box::new(actions::ShowHistory),
            Command::Settings => Box::new(actions::OpenSettings),
            Command::ClearToday => Box::new(actions::ClearToday),
            Command::RoundUpTabs => Box::new(actions::RoundUpTabs),
            Command::Archive => Box::new(actions::ShowArchive),
            Command::SplitView => Box::new(actions::SplitView),
            Command::ResponsiveView => Box::new(actions::ResponsiveView),
            Command::OpenMail => Box::new(actions::ShowMail),
            _ => return None,
        })
    }

    pub(crate) fn icon(self) -> &'static str {
        match self {
            Command::NewSpace | Command::NewWindow | Command::NewIncognitoWindow => "plus",
            Command::ToggleSidebar | Command::SwapSidebarSide => "panel-left",
            Command::CopyUrl => "link",
            Command::Find => "search",
            Command::ReopenClosedTab => "rotate-cw",
            Command::NewFolder | Command::RoundUpTabs => "folder",
            Command::NewLiveFolder => "rss",
            Command::DeleteSpace => "x",
            Command::RenameSpace | Command::ChangeSpaceColor => "house",
            Command::Print => "printer",
            Command::ViewSource | Command::DevTools => "code-xml",
            Command::ReaderMode => "book-open",
            Command::PictureInPicture => "picture-in-picture-2",
            Command::TranslatePage => "languages",
            Command::MuteTab => "volume-2",
            Command::SiteSettings => "lock",
            Command::Downloads => "arrow-down-to-line",
            Command::History => "history",
            Command::ClearHistory => "trash-2",
            Command::Settings => "settings",
            Command::ImportFromArc => "import",
            Command::SetUpPasswords => "key-round",
            Command::ClearToday | Command::Archive => "archive",
            Command::ClearDownloads => "arrow-down-to-line",
            Command::SplitView | Command::ResponsiveView => "columns-2",
            Command::OpenMail => "mail",
            _ => "sliders-horizontal",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Item {
    /// Go to this URL (typed, or a search).
    Open(String),
    Tab(TabId),
    /// An archived tab; restored to the top of its Space's Today.
    Archived(TabId),
    /// A Space, with its position for the ⌃n shortcut.
    Space(SpaceId, usize),
    Command(Command),
    /// A first-party or WebUI page, found by its address.
    Page(&'static Page),
    /// A row of the settings window.
    Setting(&'static SettingRow),
    /// `env <label>`: the active tab on this env of its project.
    Env(String),
    /// `Bar::keyed[i]`.
    Keyed(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Row {
    pub item: Item,
    pub label: String,
    pub detail: String,
    /// A search engine suggestion (drawn with the search icon).
    pub suggestion: bool,
    /// A page from history (drawn with the clock).
    pub history: bool,
    /// The open tab that already shows this page.
    pub open: Option<TabId>,
}

impl Row {
    fn searches(&self) -> bool {
        matches!(self.item, Item::Open(_)) && (self.suggestion || self.detail.starts_with("— Search"))
    }

    /// The open tab ⌘↩ switches to.
    fn tab(&self) -> Option<TabId> {
        match self.item {
            Item::Tab(id) => Some(id),
            _ => self.open,
        }
    }
}

/// A row's icon: the input's follows the selected row.
#[derive(Clone, Debug, PartialEq)]
enum Lead {
    Icon(&'static str),
    Favicon(String),
    Emoji(String),
}

/// The input's icon and the button's label for the selected row, and the button's width.
#[derive(Clone, Debug, PartialEq)]
struct Look {
    lead: Lead,
    verb: SharedString,
    width: f32,
}

/// `want` is what the last frame drew for; `tick` fades from `was` to `now` and slides the width.
struct Face {
    want: RefCell<Option<Look>>,
    now: Option<Look>,
    was: Option<Look>,
    fade: Spring,
    width: Spring,
}

pub struct Bar {
    pub mode: Mode,
    pub field: TextField,
    pub selected: usize,
    pub scale: Spring,
    /// Chrome's omnibox matches for what was typed, once they arrive (history, searches, calculator).
    pub matches: Vec<Suggestion>,
    /// History mode: visited pages matching what was typed, from baa-model.
    pub history: Vec<HistoryItem>,
    pub keyed: Vec<Keyed>,
    /// Bumped per edit, so a late answer for older text is dropped.
    seq: u64,
    /// The rows are for this. The field shows more than it while a row's address fills it in.
    typed: String,
    /// The field's text as the bar last saw or wrote it: a key that leaves it so moved the caret.
    seen: String,
    /// The last edit typed a character, so the field may complete it.
    may_complete: bool,
    face: Face,
    /// "New Tab in Group": the tab this bar opens goes at the end of this group or folder.
    pub(crate) group: Option<FolderId>,
    /// Grows out of the header's address field instead of floating (`anchor`).
    anchored: bool,
}

impl Bar {
    pub fn new(mode: Mode, field: TextField) -> Self {
        let mut scale = Spring::new(0.0);
        scale.set_target(1.0);
        Self {
            mode,
            typed: field.text.clone(),
            seen: field.text.clone(),
            field,
            selected: 0,
            scale,
            matches: Vec::new(),
            history: Vec::new(),
            keyed: Vec::new(),
            seq: 0,
            may_complete: false,
            face: Face {
                want: RefCell::new(None),
                now: None,
                was: None,
                fade: Spring::feel(Feel::Firm, 1.),
                width: Spring::feel(Feel::Firm, 0.),
            },
            group: None,
            anchored: false,
        }
    }

    /// Opens out of the header's address field, on a spring for a surface this size.
    pub(crate) fn anchor(&mut self) {
        self.anchored = true;
        self.scale = Spring::feel(Feel::FirmSlow, 0.);
        self.scale.set_target(1.);
    }

    pub(crate) fn rows(&self, session: &Session, settings: &Settings, mail: bool) -> Vec<Row> {
        if self.mode == Mode::History {
            return self.history.iter().take(MAX_ROWS).map(history_row).collect();
        }
        let keyed: Vec<&str> = self.keyed.iter().map(|k| k.label.as_str()).collect();
        let mut out = rows(&self.typed, session, settings, &self.matches, &keyed);
        out.retain(|r| mail || !matches!(r.item, Item::Command(Command::OpenMail)));
        out
    }

    /// Selects row `i` and fills the field in with its address, so Return goes where the field
    /// says. Under the input method's composition the field stays as typed, and so the row is the first.
    fn select(&mut self, rows: &[Row], i: usize, session: &Session) {
        self.selected = i;
        if self.mode == Mode::History {
            return;
        }
        let (text, from) = shown(&self.typed, rows.get(i).filter(|_| i > 0), session);
        if text != self.field.text && !self.field.show(text, from) {
            self.selected = 0;
        }
        self.seen = self.field.text.clone();
    }

    /// Completes what was typed to the page from history that follows it, when that begins with it.
    fn complete(&mut self, rows: &[Row], session: &Session) {
        let page = rows.get(1).filter(|r| r.history && !r.suggestion);
        if self.may_complete && page.is_some_and(|r| matches!(&r.item, Item::Open(url) if inline(&self.typed, url).is_some())) {
            self.select(rows, 1, session);
        }
    }

    /// The field's text becomes what was typed; the same row stays selected if it is still listed.
    fn accept(&mut self, session: &Session, settings: &Settings, mail: bool) {
        let item = self.rows(session, settings, mail).get(self.selected).map(|r| r.item.clone());
        self.typed = self.field.text.clone();
        self.may_complete = false;
        let rows = self.rows(session, settings, mail);
        let i = item.and_then(|item| rows.iter().position(|r| r.item == item)).unwrap_or(0);
        self.select(&rows, i, session);
    }

    /// Moves the input's icon and the button toward what the last frame drew for.
    pub(crate) fn tick(&mut self, dt: f32, reduce: bool) -> bool {
        let face = &mut self.face;
        let want = face.want.borrow().clone();
        if let Some(want) = want.filter(|w| face.now.as_ref() != Some(w)) {
            if face.now.is_none() {
                face.width.snap(want.width);
            } else {
                face.fade.snap(0.);
                face.fade.set_target(1.);
                face.width.set_target(want.width);
            }
            face.was = face.now.replace(want);
        }
        let mut moving = self.scale.tick(dt, reduce);
        moving |= face.fade.tick(dt, reduce);
        moving |= face.width.tick(dt, reduce);
        moving
    }
}

/// A URL as the field writes it: no user name or password, and no lone `/` after the host.
fn clean(url: &str) -> String {
    let Ok(mut u) = url::Url::parse(url) else { return url.to_string() };
    let _ = u.set_username("");
    let _ = u.set_password(None);
    let mut s: String = u.into();
    let host = s.find("://").map_or(0, |i| i + 3);
    if s[host..].find('/') == Some(s.len() - host - 1) {
        s.pop();
    }
    s
}

/// What may be typed of a cleaned URL: all of it, without its scheme, without `www.` too.
fn forms(clean: &str) -> [&str; 3] {
    let bare = clean.split_once("://").map_or(clean, |(_, rest)| rest);
    [clean, bare, bare.strip_prefix("www.").unwrap_or(bare)]
}

/// The rest of the first form that begins with `typed`, letter case aside.
fn after<'a>(typed: &str, forms: &[&'a str]) -> Option<&'a str> {
    forms.iter().find_map(|f| f.get(..typed.len()).filter(|p| p.eq_ignore_ascii_case(typed)).map(|_| &f[typed.len()..]))
}

/// `url`, as written to load, when the field may complete `typed` to it: a web address with no
/// user name or password, which begins with what was typed and goes on past it.
pub(crate) fn inline(typed: &str, url: &str) -> Option<String> {
    let u = url::Url::parse(url).ok()?;
    let web = matches!(u.scheme(), "http" | "https") && u.host_str().is_some() && u.username().is_empty() && u.password().is_none();
    if !web || typed.is_empty() || typed.contains(char::is_whitespace) {
        return None;
    }
    let clean = clean(u.as_str());
    after(typed, &forms(&clean)).filter(|rest| !rest.is_empty())?;
    Some(u.into())
}

/// The field's text for `row` and where its selection starts: what was typed, then the rest
/// of the row's address. An address that does not begin with it takes the field whole.
fn shown(typed: &str, row: Option<&Row>, session: &Session) -> (String, usize) {
    let address = row.and_then(|row| match &row.item {
        Item::Open(_) if row.searches() => Some((row.label.clone(), false)),
        Item::Open(url) => Some((clean(url), true)),
        Item::Tab(id) | Item::Archived(id) => session.tab(*id).map(|t| (clean(&t.url), true)),
        Item::Page(p) => Some((p.url.to_string(), false)),
        _ => None,
    });
    let Some((address, url)) = address else { return (typed.to_string(), typed.len()) };
    let found = if url { after(typed, &forms(&address)) } else { after(typed, &[&address]) };
    match found {
        Some(rest) => (format!("{typed}{rest}"), typed.len()),
        None => {
            let address = address.strip_prefix("https://").unwrap_or(&address).to_string();
            let end = address.len();
            (address, end)
        }
    }
}

/// What Return does on `row`, as the button names it. `typed` empty: the bar lists recent tabs,
/// and Return switches to them.
fn verb(row: Option<&Row>, typed: &str, mods: Modifiers, engine: &str) -> SharedString {
    let typed = !typed.trim().is_empty();
    if mods.secondary() && mods.shift && typed {
        return engine.to_string().into();
    }
    let Some(row) = row else { return "Go".into() };
    if mods.secondary() && row.tab().is_some() {
        return "Switch".into();
    }
    match row.item {
        Item::Open(_) if row.searches() => return engine.to_string().into(),
        Item::Open(_) | Item::Page(_) => "Go",
        Item::Tab(_) if typed => "Go",
        Item::Tab(_) | Item::Space(..) | Item::Env(_) => "Switch",
        Item::Archived(_) => "Restore",
        Item::Command(_) | Item::Keyed(_) => "Run",
        Item::Setting(_) => "Show",
    }
    .into()
}

/// A query for the search engine, whatever it looks like.
fn search_url(settings: &Settings, text: &str) -> String {
    let q: String = url::form_urlencoded::byte_serialize(text.as_bytes()).collect();
    settings.search_engine.url.replace("%s", &q)
}

fn history_row(item: &HistoryItem) -> Row {
    let label = if item.title.is_empty() { &item.url } else { &item.title };
    Row {
        history: true,
        ..row(Item::Open(item.url.clone()), label.clone(), host_of(&item.url))
    }
}

fn row(item: Item, label: impl Into<String>, detail: impl Into<String>) -> Row {
    Row {
        item,
        label: label.into(),
        detail: detail.into(),
        suggestion: false,
        history: false,
        open: None,
    }
}

/// What the bar lists. Empty: recent tabs, then quick commands. Typed: the
/// URL or search first, Chrome's search matches, then the best fuzzy matches
/// across tabs (all Spaces), Spaces and commands, then Chrome's page matches.
pub(crate) fn rows(
    query: &str,
    session: &Session,
    settings: &Settings,
    matches: &[Suggestion],
    keyed: &[&str],
) -> Vec<Row> {
    let query = query.trim();
    let active = session.active_space();
    let tab_row = |tab: &baa_model::Tab| {
        let space = session.space(tab.space);
        let host = host_of(&tab.url);
        let detail = match space {
            Some(s) if Some(s.id) != active => format!("{} {} · {host}", s.icon, s.name),
            _ => host,
        };
        row(Item::Tab(tab.id), tab_title(tab), detail)
    };
    if query.is_empty() {
        let mut tabs: Vec<&baa_model::Tab> = session.spaces().iter().flat_map(|s| session.space_tabs(s.id)).collect();
        tabs.sort_by_key(|t| std::cmp::Reverse(t.last_active));
        let mut out: Vec<Row> = tabs.into_iter().take(3).map(tab_row).collect();
        out.extend(
            COMMANDS
                .iter()
                .take(QUICK_COMMANDS)
                .map(|(c, label)| row(Item::Command(*c), *label, "")),
        );
        return out;
    }

    let mut out = env_rows(query, session, settings);
    if !out.is_empty() {
        return out;
    }
    let url = settings.resolve_input(query);
    // Typing an address: the pages it could be, then the plain "Open".
    let looks_like_page = pages::looks_like_page(query);
    if looks_like_page {
        out.extend(pages::complete(query, MAX_PAGES).into_iter().map(|p| row(Item::Page(p), p.label, p.url)));
        out.push(row(Item::Open(url.clone()), url, "— Open"));
        return out;
    }
    let search_prefix = settings.search_engine.url.split("%s").next().unwrap_or_default();
    if url.starts_with(search_prefix) {
        out.push(row(Item::Open(url), query, format!("— Search {}", settings.search_engine.name)));
    } else {
        out.push(row(Item::Open(url.clone()), url, "— Open"));
    }
    let typed = out[0].item.clone();
    let same = |a: &str, b: &str| a.trim_end_matches('/') == b.trim_end_matches('/');
    let open: Vec<&baa_model::Tab> = session.spaces().iter().flat_map(|s| session.space_tabs(s.id)).collect();
    let (searches, pages): (Vec<&Suggestion>, Vec<&Suggestion>) = matches.iter().partition(|m| m.search);
    let mut pages: Vec<&Suggestion> = pages
        .into_iter()
        .filter(|m| !matches!(&typed, Item::Open(t) if same(t, &m.url)))
        .collect();
    // The page from history that what was typed begins comes next: the field completes to it.
    let completed = pages.iter().position(|m| inline(query, &m.url).is_some()).map(|i| pages.remove(i));
    let completed = completed.and_then(|m| {
        let url = inline(query, &m.url)?;
        let label = if m.description.is_empty() { &url } else { &m.description };
        let tab = open.iter().find(|t| same(&t.url, &url)).map(|t| t.id);
        out.push(Row { history: true, open: tab, ..row(Item::Open(url.clone()), label.clone(), host_of(&url)) });
        tab
    });
    out.extend(
        searches
            .into_iter()
            .filter(|m| !m.text.eq_ignore_ascii_case(query))
            .take(MAX_SUGGESTIONS)
            .map(|m| Row {
                suggestion: true,
                // A calculator result carries no URL: searching it is the best Chrome offers.
                ..row(
                    Item::Open(if m.url.is_empty() { settings.resolve_input(&m.text) } else { m.url.clone() }),
                    m.text.clone(),
                    m.description.clone(),
                )
            }),
    );
    let mut scored: Vec<(u32, Row)> = Vec::new();
    for space in session.spaces() {
        for tab in session.space_tabs(space.id).filter(|t| Some(t.id) != completed) {
            let score = fuzzy::score(query, tab_title(tab)).max(fuzzy::score(query, &tab.url));
            if let Some(score) = score {
                scored.push((score, tab_row(tab)));
            }
        }
    }
    for (i, space) in session.spaces().iter().enumerate() {
        let label = format!("Switch to {}", space.name);
        if let Some(score) = fuzzy::score(query, &label) {
            scored.push((score, row(Item::Space(space.id, i), label, "")));
        }
    }
    for (command, label) in COMMANDS {
        if let Some(score) = fuzzy::score(query, label) {
            scored.push((score, row(Item::Command(command), label, "")));
        }
    }
    for (i, label) in keyed.iter().enumerate() {
        if let Some(score) = fuzzy::score(query, label) {
            scored.push((score, row(Item::Keyed(i), *label, "")));
        }
    }
    // After commands, so equal scores keep: tabs, Spaces, commands, pages, settings.
    let best = |mut hits: Vec<(u32, Row)>| {
        hits.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
        hits.truncate(MAX_EXTRA);
        hits
    };
    // Pages that have a command of their own (Settings, Extensions, History, Downloads) are not listed twice.
    scored.extend(best(
        pages::all()
            .filter(|p| matches!(p.route, pages::Route::WebUi | pages::Route::Settings(..)) && p.url != "baa://settings")
            .filter_map(|p| {
                let score = fuzzy::score(query, p.label).max(fuzzy::score(query, p.keywords))?;
                Some((score, row(Item::Page(p), p.label, p.url)))
            })
            .collect(),
    ));
    scored.extend(best(
        crate::settings::rows::ROWS
            .iter()
            .filter_map(|r| Some((crate::settings::rows::score(query, r)?, row(Item::Setting(r), r.label, format!("Settings › {}", r.tab.title())))))
            .collect(),
    ));
    // Stable sort keeps sidebar order among equal scores.
    scored.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    // Visited pages come after open tabs and commands: those are one step away.
    let pages: Vec<&Suggestion> = pages
        .into_iter()
        .filter(|m| !open.iter().any(|t| same(&t.url, &m.url)))
        .take(MAX_HISTORY)
        .collect();
    // Archived tabs rank below open ones: a match that is still open is not listed again.
    let mut archived: Vec<(u32, Row)> = session
        .archived()
        .iter()
        .filter(|t| !open.iter().any(|o| same(&o.url, &t.url)))
        .filter_map(|t| {
            let score = fuzzy::score(query, tab_title(t)).max(fuzzy::score(query, &t.url))?;
            Some((score, row(Item::Archived(t.id), tab_title(t), format!("Archived · {}", host_of(&t.url)))))
        })
        .collect();
    archived.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    let room = MAX_ROWS.saturating_sub(out.len() + pages.len());
    // They take room from Spaces and commands, never from open tabs.
    let open_hits = scored.iter().filter(|(_, r)| matches!(r.item, Item::Tab(_))).count();
    archived.truncate(MAX_EXTRA.min(room.saturating_sub(open_hits)));
    out.extend(scored.into_iter().map(|(_, row)| row).take(room - archived.len()));
    out.extend(archived.into_iter().map(|(_, row)| row));
    out.extend(pages.into_iter().map(|m| {
        let label = if m.description.is_empty() { &m.url } else { &m.description };
        Row { history: true, ..row(Item::Open(m.url.clone()), label.clone(), host_of(&m.url)) }
    }));
    out.truncate(MAX_ROWS);
    out
}

/// `env <label>`: the other envs of the active tab's project whose label starts with `label`.
fn env_rows(query: &str, session: &Session, settings: &Settings) -> Vec<Row> {
    let query = query.to_lowercase();
    let Some(want) = (query == "env").then_some("").or_else(|| query.strip_prefix("env ")).map(str::trim) else {
        return Vec::new();
    };
    let tab = session.active_space().and_then(|id| session.space(id)?.active_tab).and_then(|id| session.tab(id));
    let Some((project, here)) = tab.and_then(|t| settings.env_of(&t.url)) else { return Vec::new() };
    project
        .envs
        .iter()
        .filter(|e| !std::ptr::eq(*e, here) && e.label.to_lowercase().starts_with(want))
        .map(|e| row(Item::Env(e.label.clone()), format!("Switch to {}", e.label), format!("{} · {}", project.name, e.origin)))
        .collect()
}

pub(crate) fn on_key<H: WebHost>(
    this: &mut Browser<H>,
    key: Key,
    mods: Modifiers,
    window: &mut Window,
    cx: &mut Context<Browser<H>>,
) {
    let mail = this.mail_here();
    let (session, settings) = (&this.session, &this.settings);
    let Some(bar) = &mut this.bar else { return };
    match key {
        // The caret moved in a row's address: that is the text now.
        Key::Edited if bar.field.text == bar.seen && bar.field.text != bar.typed => {
            bar.accept(session, settings, mail);
            request_matches(this, cx);
        }
        Key::Edited if bar.field.text == bar.seen => {}
        Key::Edited => {
            bar.typed = bar.field.text.clone();
            bar.seen = bar.typed.clone();
            bar.may_complete = bar.field.last_typed();
            bar.selected = 0;
            if bar.mode == Mode::History {
                refresh_history(this);
            } else {
                let rows = bar.rows(session, settings, mail);
                bar.complete(&rows, session);
                request_matches(this, cx);
            }
        }
        Key::Complete if bar.field.text != bar.typed => {
            let end = bar.field.text.len();
            bar.field.show(bar.field.text.clone(), end);
            bar.accept(session, settings, mail);
            request_matches(this, cx);
        }
        Key::Complete => {
            // The autofill: the selected page's address replaces what was typed.
            let rows = bar.rows(session, settings, mail);
            if let Some(Item::Page(page)) = rows.get(bar.selected).map(|r| &r.item) {
                bar.field = TextField { text: page.url.into(), ..Default::default() };
                bar.typed = page.url.into();
                bar.seen = page.url.into();
                bar.selected = 0;
            }
        }
        Key::Up | Key::Down => {
            let rows = bar.rows(session, settings, mail);
            let i = match key {
                Key::Up => bar.selected.saturating_sub(1),
                _ => (bar.selected + 1).min(rows.len().saturating_sub(1)),
            };
            bar.may_complete = false;
            bar.select(&rows, i, session);
        }
        Key::Cancel => this.close_overlays(window, cx),
        Key::Submit => submit(this, None, mods, window, cx),
        Key::Ignored | Key::Text => {}
    }
}

/// History mode's list: what is typed, or the latest visits.
pub(crate) fn refresh_history<H: WebHost>(this: &mut Browser<H>) {
    let Some(bar) = &this.bar else { return };
    let query = bar.typed.trim().to_string();
    let found = match (this.store(), bar.mode) {
        (Some(store), Mode::History) if query.is_empty() => store.recent_history(MAX_ROWS),
        (Some(store), Mode::History) => store.search_history(&query, MAX_ROWS),
        _ => Ok(Vec::new()),
    };
    if let Some(bar) = &mut this.bar {
        bar.history = found.unwrap_or_else(|e| {
            log::error!("reading history: {e}");
            Vec::new()
        });
    }
}

/// Asks Chrome's omnibox once typing pauses; answers for text that has since
/// changed are dropped. Empty text asks too, which stops Chrome's last query.
/// No gate on `settings.search_suggest`: Chrome's `search.suggest_enabled` follows it
/// (PLAN-m3 WP-R2), and without it the omnibox only reads local history.
fn request_matches<H: WebHost>(this: &mut Browser<H>, cx: &mut Context<Browser<H>>) {
    let profile = this.active_space().map(|s| s.profile);
    let Some(bar) = &mut this.bar else { return };
    bar.seq += 1;
    let seq = bar.seq;
    let query = bar.typed.trim().to_string();
    let Some(profile) = profile else { return };
    cx.spawn(async move |this, cx| {
        cx.background_executor().timer(SUGGEST_DELAY).await;
        let weak = this.clone();
        let _ = this.update(cx, |browser, _| {
            if browser.bar.as_ref().is_none_or(|bar| bar.seq != seq) {
                return;
            }
            browser.host.autocomplete(
                profile,
                &query,
                Box::new(move |matches, cx| {
                    let _ = weak.update(cx, |browser, cx| {
                        let mail = browser.mail_here();
                        let (session, settings) = (&browser.session, &browser.settings);
                        let Some(bar) = browser.bar.as_mut().filter(|bar| bar.seq == seq) else { return };
                        // The selected row stays selected where the new list has it, so the
                        // field never shows one row while Return would run another.
                        let item = bar.rows(session, settings, mail).get(bar.selected).map(|r| r.item.clone());
                        bar.matches = matches;
                        let rows = bar.rows(session, settings, mail);
                        match item.and_then(|item| rows.iter().position(|r| r.item == item)) {
                            Some(i) if i > 0 => bar.select(&rows, i, session),
                            _ => {
                                bar.select(&rows, 0, session);
                                bar.complete(&rows, session);
                            }
                        }
                        cx.notify();
                    });
                }),
            );
        });
    })
    .detach();
}

/// Run the selected row (or `row`, when clicked). ⇧⌘ searches what was typed; ⌘ switches to
/// the tab that already shows the row's page.
fn submit<H: WebHost>(
    this: &mut Browser<H>,
    row: Option<usize>,
    mods: Modifiers,
    window: &mut Window,
    cx: &mut Context<Browser<H>>,
) {
    let Some(bar) = this.bar.as_ref() else { return };
    let in_place = bar.mode == Mode::Address;
    let typed = bar.typed.trim().to_string();
    let group = bar.group;
    let go = move |this: &mut Browser<H>, url: &str, window: &mut Window, cx: &mut Context<Browser<H>>| match (group, this.session.active_space()) {
        (Some(group), Some(space)) if !in_place => this.open_tab_in(space, url, Some(group), window, cx),
        _ => this.navigate(url, in_place, window, cx),
    };
    if mods.secondary() && mods.shift && !typed.is_empty() {
        let url = search_url(&this.settings, &typed);
        this.close_overlays(window, cx);
        return go(this, &url, window, cx);
    }
    let rows = bar.rows(&this.session, &this.settings, this.mail_here());
    let Some(row) = rows.into_iter().nth(row.unwrap_or(bar.selected)) else {
        return;
    };
    let keyed = match row.item {
        Item::Keyed(i) => bar.keyed.get(i).map(|k| k.action.boxed_clone()),
        _ => None,
    };
    this.close_overlays(window, cx);
    if let Some(id) = row.tab().filter(|_| mods.secondary() || typed.is_empty()) {
        return this.activate_tab(id, window, cx);
    }
    match row.item {
        Item::Open(url) => go(this, &url, window, cx),
        Item::Command(c) => this.run_command(c, window, cx),
        // Return goes to an open tab's page; ⌘↩ switches to the tab (above).
        Item::Tab(id) => {
            if let Some(url) = this.session.tab(id).map(|t| t.url.clone()) {
                go(this, &url, window, cx);
            }
        }
        Item::Archived(id) => {
            this.session.restore_archived(id, baa_model::now());
            this.sync(window, cx);
        }
        Item::Space(id, _) => this.activate_space(id, window, cx),
        Item::Page(page) => go(this, page.url, window, cx),
        Item::Setting(r) => this.open_settings_at(Some(r.tab), Some(r.id), cx),
        Item::Env(label) => this.switch_env(Some(&label), window, cx),
        // Dispatched from where close_overlays put the focus, as its shortcut would be.
        Item::Keyed(_) => {
            if let Some(action) = keyed {
                window.dispatch_action(action, cx);
            }
        }
    }
}

impl<H: WebHost> Browser<H> {
    pub(crate) fn run_command(&mut self, c: Command, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(action) = c.action() {
            return window.dispatch_action(action, cx);
        }
        match c {
            Command::NewFolder => self.new_folder(None, None, window, cx),
            Command::NewLiveFolder => {
                if let Some((name, source)) = self.live_source_here() {
                    self.new_live_folder(&name, source, window, cx);
                }
            }
            Command::RenameSpace => self.start_rename(window, cx),
            Command::ChangeSpaceColor => {
                if let Some(id) = self.session.active_space() {
                    self.cycle_color_of(id, window, cx);
                }
            }
            Command::DeleteSpace => {
                if let Some(id) = self.session.active_space() {
                    self.ask_delete_space(id, cx);
                }
            }
            Command::SwapSidebarSide => self.swap_sidebar_side(cx),
            Command::Extensions => {
                self.open_own_page("baa://extensions", window, cx);
            }
            Command::ExtensionStore => {
                self.close_overlays(window, cx);
                self.open_url("https://chromewebstore.google.com/", window, cx)
            }
            Command::TranslatePage => self.translate_page(window, cx),
            Command::SiteSettings => self.toggle_popover(crate::prompts::Popover::Site, window, cx),
            Command::ClearHistory => self.open_settings_at(Some(crate::settings::Tab::Privacy), Some("clear_data"), cx),
            Command::ImportFromArc => self.import_arc(window, cx),
            Command::SetUpPasswords => self.set_up_passwords(window, cx),
            Command::ClearDownloads => self.clear_downloads(cx),
            // The rest have actions, dispatched above.
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> (Session, TabId, TabId) {
        let mut s = Session::first_run();
        let sp = s.active_space().unwrap();
        let gh = s.open_tab(sp, "https://github.com", 1);
        s.tab_mut(gh).unwrap().title = "GitHub".into();
        let ls = s.open_tab(sp, "https://lightshow.example", 2);
        s.tab_mut(ls).unwrap().title = "lightshow".into();
        (s, gh, ls)
    }

    fn search(text: &str) -> Suggestion {
        Suggestion { url: String::new(), text: text.into(), description: String::new(), search: true }
    }

    fn page(url: &str, title: &str) -> Suggestion {
        Suggestion { url: url.into(), text: url.into(), description: title.into(), search: false }
    }

    #[test]
    fn empty_query_lists_recent_tabs_then_quick_commands() {
        let (s, gh, ls) = session();
        let r = rows("", &s, &Settings::default(), &[], &[]);
        assert_eq!(r[0].item, Item::Tab(ls), "most recent first");
        assert_eq!(r[1].item, Item::Tab(gh));
        assert_eq!(r[2].item, Item::Command(Command::NewSpace));
        assert_eq!(r.len(), 2 + QUICK_COMMANDS);
    }

    #[test]
    fn mail_commands_are_offered_only_where_mail_is() {
        let (s, ..) = session();
        let bar = Bar::new(Mode::NewTab, TextField::selected("open mail".into()));
        let has = |bar: &Bar, mail| {
            bar.rows(&s, &Settings::default(), mail)
                .iter()
                .any(|r| r.item == Item::Command(Command::OpenMail))
        };
        assert!(!has(&bar, false));
        assert!(has(&bar, true));
    }

    #[test]
    fn typed_search_then_suggestions_then_best_tab() {
        let (s, gh, _) = session();
        let matches = [search("gh cli"), search("gh")];
        let r = rows("gh", &s, &Settings::default(), &matches, &[]);
        assert_eq!(r[0].item, Item::Open("https://www.google.com/search?q=gh".into()));
        assert_eq!((r[0].label.as_str(), r[0].detail.as_str()), ("gh", "— Search Google"));
        assert!(r[1].suggestion);
        assert_eq!(r[1].item, Item::Open("https://www.google.com/search?q=gh+cli".into()));
        assert!(r.iter().any(|r| r.item == Item::Tab(gh)));
    }

    #[test]
    fn urls_spaces_and_commands() {
        let (s, ..) = session();
        assert_eq!(rows("example.com", &s, &Settings::default(), &[], &[])[0].label, "https://example.com/");
        let r = rows("new space", &s, &Settings::default(), &[], &[]);
        assert!(r.iter().any(|r| r.item == Item::Command(Command::NewSpace)));
        let r = rows("personal", &s, &Settings::default(), &[], &[]);
        assert!(r.iter().any(|r| matches!(r.item, Item::Space(_, 0))));
    }

    #[test]
    fn page_matches_become_history_rows_unless_open() {
        let (s, ..) = session();
        let matches = [search("gh cli"), page("https://github.com/", "GitHub"), page("https://docs.rs/gpui", "gpui docs")];
        let r = rows("gh", &s, &Settings::default(), &matches, &[]);
        assert!(r[0].detail.starts_with("— Search"));
        assert!(r[1].suggestion);
        let from_history: Vec<&str> = r.iter().filter(|r| r.history).map(|r| r.label.as_str()).collect();
        assert_eq!(from_history, ["gpui docs"], "GitHub is open as a tab already");
        assert!(r.last().unwrap().history);
    }

    #[test]
    fn archived_tabs_rank_below_open_ones_unless_still_open() {
        let (mut s, gh, ls) = session();
        let sp = s.active_space().unwrap();
        let old = s.open_tab(sp, "https://github.com/old", 3);
        s.tab_mut(old).unwrap().title = "GitHub old".into();
        let dup = s.open_tab(sp, "https://github.com", 4);
        s.close_tab(old, 5);
        s.close_tab(dup, 6);
        let r = rows("github", &s, &Settings::default(), &[], &[]);
        let at = |item: Item| r.iter().position(|r| r.item == item);
        assert!(at(Item::Archived(old)).unwrap() > at(Item::Tab(gh)).unwrap());
        assert_eq!(at(Item::Archived(dup)), None, "GitHub is open as a tab already");
        assert_eq!(r[at(Item::Archived(old)).unwrap()].detail, "Archived · github.com");
        assert_eq!(at(Item::Tab(ls)), None);
    }

    #[test]
    fn shortcut_chips_split_modifiers() {
        let binding = gpui::KeyBinding::new("ctrl-shift-=", actions::ToggleSidebar, None);
        let expected: Vec<SharedString> = if cfg!(target_os = "macos") {
            vec!["⌃".into(), "⇧".into(), "=".into()]
        } else {
            vec!["Ctrl".into(), "Shift".into(), "=".into()]
        };
        assert_eq!(chips(&binding), expected);
    }

    #[test]
    fn env_lists_the_other_envs_of_the_tabs_project() {
        let (mut s, _, _) = session();
        let sp = s.active_space().unwrap();
        s.open_tab(sp, "https://staging.shop.com/cart?id=1", 3);
        let env = |label: &str, origin: &str| baa_model::Env { label: label.into(), origin: origin.into() };
        let settings = Settings {
            environments: vec![baa_model::Project {
                name: "shop".into(),
                envs: vec![env("Local", "http://localhost:3000"), env("Staging", "https://staging.shop.com"), env("Prod", "https://shop.com")],
            }],
            ..Default::default()
        };
        let r = rows("env ", &s, &settings, &[], &[]);
        assert_eq!(r.iter().map(|r| r.item.clone()).collect::<Vec<_>>(), [Item::Env("Local".into()), Item::Env("Prod".into())]);
        assert_eq!(rows("ENV pr", &s, &settings, &[], &[]).iter().map(|r| r.label.as_str()).collect::<Vec<_>>(), ["Switch to Prod"]);
        assert!(!rows("env qa", &s, &settings, &[], &[]).iter().any(|r| matches!(r.item, Item::Env(_))), "falls back to a search");
        assert!(!rows("env prod", &s, &Settings::default(), &[], &[]).iter().any(|r| matches!(r.item, Item::Env(_))));
    }

    #[test]
    fn a_page_from_history_that_begins_with_the_typed_text_comes_next() {
        let (s, ..) = session();
        let matches = [search("git commands"), page("https://gitlab.example/", "GitLab")];
        let r = rows("git", &s, &Settings::default(), &matches, &[]);
        assert!(r[0].searches());
        assert_eq!((r[1].item.clone(), r[1].history), (Item::Open("https://gitlab.example/".into()), true));
        assert!(r[2].suggestion);
        assert_eq!(r.iter().filter(|r| r.label == "GitLab").count(), 1, "listed once");
    }

    #[test]
    fn a_completed_page_that_is_open_carries_its_tab_and_is_listed_once() {
        let (s, gh, _) = session();
        let r = rows("git", &s, &Settings::default(), &[page("https://github.com/", "GitHub")], &[]);
        assert_eq!((r[1].item.clone(), r[1].open), (Item::Open("https://github.com/".into()), Some(gh)));
        assert_eq!(r[1].tab(), Some(gh));
        assert!(!r.iter().any(|r| r.item == Item::Tab(gh)));
    }

    #[test]
    fn only_web_addresses_without_user_names_complete_inline() {
        let some = |typed: &str, url: &str| inline(typed, url).is_some();
        assert!(some("git", "https://github.com/"));
        assert!(some("GIT", "http://github.com/x"));
        assert!(some("you", "https://www.youtube.com/"), "www. aside");
        assert!(some("https://git", "https://github.com/"), "scheme typed");
        assert!(!some("github.com", "https://github.com/"), "nothing past what was typed");
        assert!(!some("git hub", "https://github.com/"));
        assert!(!some("", "https://github.com/"));
        assert!(!some("jav", "javascript:alert(1)"));
        assert!(!some("file", "file:///etc/passwd"));
        assert!(!some("data", "data:text/html,hi"));
        assert!(!some("baa", "baa://settings"));
        assert!(!some("user", "https://user:pw@evil.example/"));
        assert!(!some("github.com", "https://github.com@evil.example/"));
        assert!(!some("git", "https://github.com:x@evil.example/"));
    }

    #[test]
    fn the_field_shows_what_was_typed_then_the_rest_of_the_rows_address() {
        let (s, gh, _) = session();
        let open = |url: &str| row(Item::Open(url.into()), url, "");
        assert_eq!(shown("git", Some(&open("https://github.com/")), &s), ("github.com".into(), 3));
        assert_eq!(shown("Git", Some(&open("https://github.com/a?b")), &s), ("Github.com/a?b".into(), 3));
        assert_eq!(shown("you", Some(&open("https://www.youtube.com/")), &s), ("youtube.com".into(), 3));
        assert_eq!(shown("www.y", Some(&open("https://www.youtube.com/")), &s), ("www.youtube.com".into(), 5));
        assert_eq!(shown("x", Some(&open("https://example.com/a")), &s), ("example.com/a".into(), 13), "does not begin with it: whole");
        assert_eq!(shown("x", Some(&open("http://example.com/")), &s), ("http://example.com".into(), 18), "http stays in sight");
        assert_eq!(shown("z", Some(&open("https://github.com@evil.example/")), &s), ("evil.example".into(), 12), "no user name");
        let suggestion = Row { suggestion: true, ..row(Item::Open("https://www.google.com/search?q=gh+cli".into()), "gh cli", "") };
        assert_eq!(shown("gh", Some(&suggestion), &s), ("gh cli".into(), 2));
        assert_eq!(shown("gh", Some(&row(Item::Tab(gh), "GitHub", "")), &s), ("github.com".into(), 10));
        assert_eq!(shown("gh", Some(&row(Item::Command(Command::NewSpace), "New Space", "")), &s), ("gh".into(), 2));
        assert_eq!(shown("gh", None, &s), ("gh".into(), 2));
    }

    #[test]
    fn the_button_names_what_return_does_on_each_kind_of_row() {
        let (s, gh, _) = session();
        let none = Modifiers::default();
        let cmd = Modifiers::secondary_key();
        let shift_cmd = Modifiers { shift: true, ..cmd };
        let name = |r: &Row, typed: &str, m: Modifiers| verb(Some(r), typed, m, "Google").to_string();
        let r = rows("gh", &s, &Settings::default(), &[search("gh cli")], &[]);
        assert_eq!(name(&r[0], "gh", none), "Google", "the typed search");
        assert_eq!(name(&r[1], "gh", none), "Google", "a suggestion");
        let url = rows("example.com", &s, &Settings::default(), &[], &[]);
        assert_eq!(name(&url[0], "example.com", none), "Go");
        assert_eq!(name(&url[0], "example.com", shift_cmd), "Google", "⇧⌘ searches what was typed");
        let tab = row(Item::Tab(gh), "GitHub", "");
        assert_eq!(name(&tab, "gh", none), "Go", "Return goes to the page");
        assert_eq!(name(&tab, "gh", cmd), "Switch", "⌘ switches to the tab");
        assert_eq!(name(&tab, "", none), "Switch", "a recent tab, nothing typed");
        assert_eq!(name(&row(Item::Archived(gh), "", ""), "gh", none), "Restore");
        let space = s.spaces()[0].id;
        assert_eq!(name(&row(Item::Space(space, 0), "", ""), "p", none), "Switch");
        assert_eq!(name(&row(Item::Env("Prod".into()), "", ""), "env", none), "Switch");
        assert_eq!(name(&row(Item::Command(Command::NewSpace), "", ""), "new", none), "Run");
        assert_eq!(name(&row(Item::Keyed(0), "", ""), "re", none), "Run");
        assert_eq!(name(&row(Item::Command(Command::NewSpace), "", ""), "new", cmd), "Run", "no tab to switch to");
        let setting = &crate::settings::rows::ROWS[0];
        assert_eq!(name(&row(Item::Setting(setting), "", ""), "x", none), "Show");
        let page = pages::all().next().unwrap();
        assert_eq!(name(&row(Item::Page(page), "", ""), "baa", none), "Go");
        assert_eq!(verb(None, "", none, "Google"), "Go");
    }
}
