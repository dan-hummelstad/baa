//! What the settings window has: its tabs and one entry per row. The window,
//! its search and the command bar all read this table, so they cannot drift
//! apart; the renderers take their labels from it too.

use baa_model::Permission;

use crate::fuzzy;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Tab {
    General,
    Appearance,
    Search,
    Privacy,
    Sites,
    Passwords,
    Mail,
    Extensions,
    Spaces,
    Keyboard,
    Developer,
    Claude,
    System,
}

impl Tab {
    /// In the sidebar's order, which ⌃Tab follows.
    pub(crate) const ALL: [Tab; 13] = [
        Tab::General,
        Tab::Appearance,
        Tab::Search,
        Tab::Sites,
        Tab::Privacy,
        Tab::Passwords,
        Tab::Spaces,
        Tab::Mail,
        Tab::Extensions,
        Tab::Claude,
        Tab::Keyboard,
        Tab::Developer,
        Tab::System,
    ];

    pub(crate) const GROUPS: [(Option<&'static str>, &'static [Tab]); 4] = [
        (None, &[Tab::General, Tab::Appearance]),
        (Some("Browsing"), &[Tab::Search, Tab::Sites, Tab::Privacy, Tab::Passwords]),
        (Some("Workspace"), &[Tab::Spaces, Tab::Mail, Tab::Extensions, Tab::Claude]),
        (Some("Advanced"), &[Tab::Keyboard, Tab::Developer, Tab::System]),
    ];

    pub(crate) fn subtitle(self) -> &'static str {
        match self {
            Tab::General => "Startup, links, media and downloads.",
            Tab::Appearance => "How baa looks, and how it renders the web.",
            Tab::Search => "The engine the command bar searches with.",
            Tab::Privacy => "What sites can track, how baa connects, and what it keeps.",
            Tab::Sites => "What each site may use, per Space.",
            Tab::Passwords => "Logins and passkeys come from your password manager.",
            Tab::Mail => "Accounts, and what mail may do in the browser.",
            Tab::Extensions => "Extensions run per Space. Changes here apply to the Space you pick.",
            Tab::Spaces => "Each Space has its own cookies, logins and extensions.",
            Tab::Keyboard => "What each key does in the browser window.",
            Tab::Developer => "Tools for building sites.",
            Tab::Claude => "What Claude may see and do in baa.",
            Tab::System => "Updates, performance and reset.",
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Tab::General => "General",
            Tab::Appearance => "Appearance",
            Tab::Search => "Search",
            Tab::Privacy => "Privacy",
            Tab::Sites => "Sites",
            Tab::Passwords => "Passwords",
            Tab::Mail => "Mail",
            Tab::Extensions => "Extensions",
            Tab::Spaces => "Spaces",
            Tab::Keyboard => "Keyboard",
            Tab::Developer => "Developer",
            Tab::Claude => "Claude",
            Tab::System => "System",
        }
    }

    /// The longer name the window title and search results use.
    pub(crate) fn title(self) -> &'static str {
        match self {
            Tab::Privacy => "Privacy & Security",
            Tab::Sites => "Site Settings",
            other => other.label(),
        }
    }

    pub(crate) fn icon(self) -> &'static str {
        match self {
            Tab::General => "settings",
            Tab::Appearance => "panel-left",
            Tab::Search => "search",
            Tab::Privacy => "lock",
            Tab::Sites => "globe",
            Tab::Passwords => "key-round",
            Tab::Mail => "mail",
            Tab::Extensions => "puzzle",
            Tab::Spaces => "layers",
            Tab::Keyboard => "keyboard",
            Tab::Developer => "code-xml",
            Tab::Claude => "sparkles",
            Tab::System => "cpu",
        }
    }

    pub(crate) fn index(self) -> usize {
        Self::ALL.iter().position(|t| *t == self).unwrap_or(0)
    }
}

/// A page under a tab, opened from one of its rows; the sidebar shows it under the tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Page {
    Dark,
    Site(Permission),
    Space(baa_model::SpaceId),
    Account(baa_mail::AccountId),
    AddAccount,
}

impl Page {
    pub(crate) fn tab(self) -> Tab {
        match self {
            Page::Dark => Tab::Appearance,
            Page::Site(_) => Tab::Sites,
            Page::Space(_) => Tab::Spaces,
            Page::Account(_) | Page::AddAccount => Tab::Mail,
        }
    }
}

#[derive(Debug, PartialEq)]
pub(crate) struct Row {
    pub tab: Tab,
    pub id: &'static str,
    pub label: &'static str,
    pub keywords: &'static str,
}

const fn row(tab: Tab, id: &'static str, label: &'static str, keywords: &'static str) -> Row {
    Row { tab, id, label, keywords }
}

use Tab::*;

pub(crate) static ROWS: &[Row] = &[
    row(General, "default_browser", "Default browser", "make default http https"),
    row(General, "on_launch", "On launch", "startup restore tabs pinned"),
    row(General, "external_links", "Links from other apps", "little baa lil-baa external open"),
    row(General, "peek_links", "Links that open a new tab", "peek preview"),
    row(General, "link_groups", "⌘-clicking a link groups the new tab with this one", "tab group command cmd click link automatic"),
    row(General, "group_names", "Name new groups on this Mac", "tab group name apple intelligence on-device model ai automatic"),
    row(General, "group_emoji", "Give new groups an emoji", "tab group emoji icon"),
    row(General, "auto_pip", "Picture in Picture when switching away", "pip video float automatic"),
    row(General, "archive", "Archive Today tabs after", "auto archive hours"),
    row(General, "download_dir", "Save downloads to", "downloads folder location"),
    row(General, "ask_save", "Ask where to save each file", "download prompt"),
    row(General, "languages", "Preferred languages", "language accept"),
    row(General, "spellcheck", "Spell check", "spelling"),
    row(General, "more_languages", "More language settings…", "translate fonts"),
    row(General, "import", "Import from Arc and other browsers", "arc history spaces"),
    row(Appearance, "appearance", "Appearance", "dark light mode theme baa system"),
    row(Appearance, "chrome", "Window style", "arc ascii terminal chrome"),
    row(Appearance, "side", "Sidebar side", "left right"),
    row(Appearance, "page_colors", "Pages colour the toolbar", "website color colour tint header bar extend match"),
    row(Appearance, "page_scheme", "Website appearance", "dark light mode theme prefers-color-scheme"),
    row(Appearance, "zoom", "Default page zoom", "magnify scale"),
    row(Appearance, "font_size", "Font size", "text small large"),
    row(Appearance, "min_font_size", "Minimum font size", "text tiny"),
    row(Appearance, "dark_reader", "Sites without a dark theme", "dark reader mode night websites invert force"),
    row(Appearance, "dark_apply", "Apply a dark theme", "dark reader leave force automatic on off"),
    row(Appearance, "dark_auto", "Auto turns it on", "dark reader schedule time night system"),
    row(Appearance, "dark_theme", "Settings for", "dark reader site only for website override"),
    row(Appearance, "dark_engine", "Method", "dark reader dynamic filter static mode theme generation"),
    row(Appearance, "dark_mode", "Colours", "dark reader light mode"),
    row(Appearance, "dark_adjust", "Adjust", "dark reader brightness contrast sepia grayscale greyscale warm"),
    row(Appearance, "dark_font", "Font", "dark reader font family"),
    row(Appearance, "dark_stroke", "Text stroke", "dark reader bold thicker text"),
    row(Appearance, "dark_detect", "Leave dark sites as they are", "dark reader detect dark theme"),
    row(Appearance, "dark_sites", "Which sites", "dark reader sites always never exclude only listed exceptions"),
    row(Appearance, "reduce_motion", "Reduce motion", "animation accessibility"),
    row(Appearance, "focus_highlight", "Highlight the focused element", "accessibility outline"),
    row(Appearance, "caret_browsing", "Caret browsing", "accessibility cursor"),
    row(Search, "engine", "Search engine", "google duckduckgo bing kagi brave default"),
    row(Search, "add_engine", "Add search engine", "custom url"),
    row(Search, "suggest", "Suggestions while typing", "autocomplete"),
    row(Privacy, "cookies", "Cookies", "third-party block tracking"),
    row(Privacy, "clear_on_quit", "Clear cookies and site data when you quit", "cookies session"),
    row(Privacy, "https", "HTTPS", "secure upgrade tls"),
    row(Privacy, "preload", "Preload pages", "prefetch prediction network"),
    row(Privacy, "dns", "Secure DNS", "doh cloudflare quad9 resolver"),
    row(Privacy, "widevine", "Play DRM-protected content", "drm widevine netflix spotify video streaming"),
    row(Privacy, "webkit_drm", "Play streaming sites in WebKit", "drm fairplay netflix disney max prime hulu apple tv safari webkit video streaming"),
    row(Privacy, "extension_updates", "Update extensions automatically", "extensions web store google version"),
    row(Privacy, "revocation_updates", "Update certificate revocation list", "crlset revoked certificates https tls google"),
    row(Privacy, "dnt", "Send Do Not Track", "tracking"),
    row(Privacy, "gpc", "Global Privacy Control", "tracking"),
    row(Privacy, "clear_data", "Clear browsing data…", "history cache cookies delete"),
    row(Sites, "site.location", "Location", "geolocation gps"),
    row(Sites, "site.camera", "Camera", "video"),
    row(Sites, "site.microphone", "Microphone", "audio mic"),
    row(Sites, "site.notifications", "Notifications", "push alerts"),
    row(Sites, "site.clipboard", "Clipboard", "copy paste"),
    row(Sites, "site.midi", "MIDI devices", "sysex"),
    row(Sites, "site.popups", "Pop-ups and redirects", "popup window"),
    row(Sites, "site.sound", "Sound", "audio mute"),
    row(Sites, "site.javascript", "JavaScript", "scripts js"),
    row(Sites, "site.cookies", "Cookie exceptions", "site data allow block"),
    row(Sites, "site.downloads", "Automatic downloads", "multiple files"),
    row(Sites, "site.insecure", "Insecure content", "mixed http"),
    row(Sites, "site.sensors", "Motion sensors", "gyroscope accelerometer"),
    row(Sites, "site.windows", "Window management", "screens multi-screen"),
    row(Sites, "all_sites", "All sites and storage…", "site data usage"),
    row(Passwords, "pw_managers", "Password managers", "1password bitwarden extension passkeys"),
    row(Passwords, "pw_apple", "Apple Passwords", "icloud keychain"),
    row(Mail, "mail_enabled", "Mail", "email imap inbox"),
    row(Mail, "mail_accounts", "Mail accounts", "add account icloud gmail fastmail yahoo imap sign in remove"),
    row(Mail, "mail_images", "Remote images in mail", "tracking pixels load"),
    row(Mail, "mail_codes", "Offer verification codes from mail", "one-time code otp 2fa"),
    row(Mail, "mail_categories", "Sort the inbox into categories", "primary social promotions apple intelligence ai"),
    row(Extensions, "dev_mode", "Developer mode", "unpacked extensions developer"),
    row(Extensions, "load_unpacked", "Load unpacked…", "extension folder developer"),
    row(Extensions, "ext_list", "Installed extensions", "add-ons plugins"),
    row(Spaces, "spaces", "Spaces", "rename colour color delete incognito"),
    row(Spaces, "shared_accounts", "Accounts in every Space", "share sign in login google microsoft github"),
    row(Keyboard, "shortcuts", "Keyboard shortcuts", "keys bindings"),
    row(Keyboard, "keymap", "Edit keymap.json…", "rebind customise"),
    row(Developer, "devtools", "Developer tools", "inspect dock devtools"),
    row(Developer, "chrome_pages", "Chrome pages", "flags about gpu net-internals inspect"),
    row(Developer, "environments", "Environments", "local staging production prod origin project env"),
    row(Developer, "dev_servers", "Dev servers folder", "localhost ports node vite live"),
    row(Developer, "console_badge", "Console errors on localhost tabs", "badge console error devtools localhost"),
    row(Claude, "claude_enabled", "Let Claude use baa", "mcp agent ai assistant experimental"),
    row(Claude, "claude_spaces", "Spaces Claude can see", "allowed incognito"),
    row(Claude, "claude_evaluate", "Allow evaluate", "javascript run script"),
    row(Claude, "claude_auto", "Auto mode for the chat", "classifier permission approve ask automatic"),
    row(Claude, "claude_terminal_auto", "Auto mode for Terminal", "mcp classifier permission approve ask automatic claude code"),
    row(Claude, "claude_path", "claude path", "binary cli install"),
    row(Claude, "claude_terminal", "Use from Claude Code in Terminal", "mcp add command copy"),
    row(System, "auto_update", "Automatic updates", "update version new release about"),
    row(System, "check_update", "Check for updates", "update version new release about now latest"),
    row(System, "hw_accel", "Graphics acceleration", "gpu hardware"),
    row(System, "memory_saver", "Memory saver", "discard tabs performance"),
    row(System, "reset", "Reset settings…", "defaults restore"),
];

/// The sub-page a row is drawn on, rather than on its tab.
pub(crate) fn page_of(id: &str) -> Option<Page> {
    if id.starts_with("dark_") && id != "dark_reader" {
        return Some(Page::Dark);
    }
    SITE_KINDS.iter().find(|k| k.row == id).map(|k| Page::Site(k.kind))
}

pub(crate) fn place(row: &Row) -> String {
    match page_of(row.id) {
        Some(Page::Dark) => format!("{} › {}", row.tab.title(), label("dark_reader")),
        _ => row.tab.title().to_string(),
    }
}

/// Looks up a row; every id the renderers use is in [`ROWS`], and a test checks it.
pub(crate) fn find(id: &str) -> Option<&'static Row> {
    ROWS.iter().find(|r| r.id == id)
}

pub(crate) fn label(id: &str) -> &'static str {
    find(id).map_or("", |r| r.label)
}

/// How well `query` matches the row's label (counted double) or one of its keywords.
pub(crate) fn score(query: &str, row: &Row) -> Option<u32> {
    let by_label = fuzzy::score(query, row.label).map(|s| s * 2);
    let by_word = row.keywords.split(' ').filter_map(|w| fuzzy::score(query, w)).max();
    by_label.max(by_word)
}

/// Best matches for `query` in label and keywords, label hits first.
pub(crate) fn search(query: &str) -> Vec<&'static Row> {
    let mut hits: Vec<(u32, &Row)> = ROWS.iter().filter_map(|r| score(query, r).map(|s| (s, r))).collect();
    hits.sort_by_key(|(s, _)| std::cmp::Reverse(*s));
    hits.into_iter().map(|(_, r)| r).collect()
}

/// One site setting: the row it has here and the name Chrome's settings give it in a URL.
pub(crate) struct SiteKind {
    pub kind: Permission,
    pub row: &'static str,
    /// `baa://settings/content/<path>`
    pub path: &'static str,
}

const fn site(kind: Permission, row: &'static str, path: &'static str) -> SiteKind {
    SiteKind { kind, row, path }
}

/// The only place that pairs a site setting with its row and address.
pub(crate) static SITE_KINDS: [SiteKind; 14] = [
    site(Permission::Location, "site.location", "location"),
    site(Permission::Camera, "site.camera", "camera"),
    site(Permission::Microphone, "site.microphone", "microphone"),
    site(Permission::Notifications, "site.notifications", "notifications"),
    site(Permission::Clipboard, "site.clipboard", "clipboard"),
    site(Permission::Midi, "site.midi", "midiDevices"),
    site(Permission::Popups, "site.popups", "popups"),
    site(Permission::Sound, "site.sound", "sound"),
    site(Permission::JavaScript, "site.javascript", "javascript"),
    site(Permission::Cookies, "site.cookies", "cookies"),
    site(Permission::AutomaticDownloads, "site.downloads", "automaticDownloads"),
    site(Permission::InsecureContent, "site.insecure", "insecureContent"),
    site(Permission::Sensors, "site.sensors", "sensors"),
    site(Permission::WindowManagement, "site.windows", "windowManagement"),
];

/// The site-settings row of `kind`.
pub(crate) fn site_row(kind: Permission) -> &'static str {
    SITE_KINDS.iter().find(|k| k.kind == kind).map_or("", |k| k.row)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_and_every_site_kind_has_a_row() {
        for (i, r) in ROWS.iter().enumerate() {
            assert!(ROWS[i + 1..].iter().all(|o| o.id != r.id), "{}", r.id);
        }
        for kind in Permission::SITE_KINDS {
            assert_eq!(find(site_row(kind)).map(|r| r.tab), Some(Sites), "{kind:?}");
        }
    }

    #[test]
    fn search_ranks_the_label_first() {
        assert_eq!(search("zoom")[0].id, "zoom");
        assert_eq!(search("cookies")[0].id, "cookies");
        assert!(search("zzzz").is_empty());
    }
}
