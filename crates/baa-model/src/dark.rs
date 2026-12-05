//! Dark Reader's settings, and its rules for where and when it applies (`vendor/darkreader`).
//! The rules follow its `utils/url.ts` and `utils/time.ts`.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub enum DarkMode {
    #[default]
    Off,
    On,
    Auto,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub enum DarkAuto {
    /// While baa's own look (`Settings::appearance`, or macOS's) is dark.
    #[default]
    System,
    Time,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub enum DarkEngine {
    /// Reads the page's styles and rewrites each colour.
    #[default]
    Dynamic,
    /// Inverts the whole page with a CSS filter, and its pictures back.
    Filter,
    /// The same with an SVG colour matrix, which keeps colours more vivid.
    FilterPlus,
    /// One fixed stylesheet.
    Static,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DarkTheme {
    /// false is Dark Reader's light mode: the page's own colours under the filters below.
    pub dark: bool,
    /// Percent, 50 to 150.
    pub brightness: u32,
    pub contrast: u32,
    /// Percent, 0 to 100.
    pub sepia: u32,
    pub grayscale: u32,
    /// Empty: the page's own fonts.
    pub font: String,
    /// Tenths of a pixel, 0 to 10.
    pub text_stroke: u32,
    pub engine: DarkEngine,
}

impl Default for DarkTheme {
    fn default() -> Self {
        DarkTheme { dark: true, brightness: 100, contrast: 100, sepia: 0, grayscale: 0, font: String::new(), text_stroke: 0, engine: DarkEngine::default() }
    }
}

/// Off by default. The site lists hold Dark Reader's URL patterns: `example.com` (and its
/// `www.`), `*.example.com`, `example.com/path`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DarkReader {
    pub mode: DarkMode,
    pub auto: DarkAuto,
    /// Minutes after local midnight; `from` later than `to` runs over midnight.
    pub from: u32,
    pub to: u32,
    pub theme: DarkTheme,
    /// Sites with a theme of their own (Dark Reader's "Only for"); the first match counts.
    pub site_themes: Vec<(String, DarkTheme)>,
    /// Always recoloured, a site that is dark already too.
    pub always: Vec<String>,
    pub never: Vec<String>,
    /// Only the `always` sites are recoloured.
    pub listed_only: bool,
    /// A page that looks dark already is left alone.
    pub detect_dark: bool,
}

impl Default for DarkReader {
    fn default() -> Self {
        DarkReader {
            mode: DarkMode::Off,
            auto: DarkAuto::System,
            from: 18 * 60,
            to: 9 * 60,
            theme: DarkTheme::default(),
            site_themes: Vec::new(),
            always: Vec::new(),
            never: Vec::new(),
            listed_only: false,
            detect_dark: true,
        }
    }
}

/// Sites that draw their documents themselves, where Dark Reader's own default is its filter
/// engine (`defaults.ts`).
const FILTER_SITES: [&str; 4] = ["*.officeapps.live.com", "*.sharepoint.com", "docs.google.com", "onedrive.live.com"];

impl DarkReader {
    /// Whether it is on now. `app_dark` is baa's own look, `minute` the minute of the local day.
    pub fn on(&self, app_dark: bool, minute: u32) -> bool {
        match (self.mode, self.auto) {
            (DarkMode::Off, _) => false,
            (DarkMode::On, _) => true,
            (DarkMode::Auto, DarkAuto::System) => app_dark,
            (DarkMode::Auto, DarkAuto::Time) if self.from > self.to => minute >= self.from || minute < self.to,
            (DarkMode::Auto, DarkAuto::Time) => self.from <= minute && minute < self.to,
        }
    }

    /// Whether `page` is recoloured while Dark Reader is on. `known_dark`: the site is on Dark
    /// Reader's list of sites that are dark themselves.
    pub fn applies(&self, page: &Page, known_dark: bool) -> bool {
        let always = page.in_list(&self.always);
        if self.listed_only {
            return always;
        }
        always || !(known_dark || page.in_list(&self.never))
    }

    pub fn theme_for(&self, page: &Page) -> DarkTheme {
        if let Some((_, theme)) = self.site_themes.iter().find(|(site, _)| page.matches(site)) {
            return theme.clone();
        }
        let engine = if page.in_list(&FILTER_SITES) { DarkEngine::Filter } else { self.theme.engine };
        DarkTheme { engine, ..self.theme.clone() }
    }

    /// The user's choice for `site` as it is listed: always (`true`), never, or none.
    pub fn choice(&self, site: &str) -> Option<bool> {
        let listed = |list: &[String]| list.iter().any(|s| s == site);
        if listed(&self.always) {
            Some(true)
        } else {
            listed(&self.never).then_some(false)
        }
    }

    pub fn choose(&mut self, site: &str, choice: Option<bool>) {
        self.always.retain(|s| s != site);
        self.never.retain(|s| s != site);
        match choice {
            Some(true) => self.always.push(site.to_string()),
            Some(false) => self.never.push(site.to_string()),
            None => {}
        }
    }

    /// The theme the settings edit: `site`'s own, or the one for all sites.
    pub fn theme(&self, site: Option<&str>) -> &DarkTheme {
        let own = site.and_then(|site| self.site_themes.iter().find(|(s, _)| s == site));
        own.map_or(&self.theme, |(_, theme)| theme)
    }

    pub fn theme_mut(&mut self, site: Option<&str>) -> &mut DarkTheme {
        match site.and_then(|site| self.site_themes.iter().position(|(s, _)| s == site)) {
            Some(i) => &mut self.site_themes[i].1,
            None => &mut self.theme,
        }
    }
}

/// What was typed into a site list as a pattern: no scheme, no `www.`, lower case. `None` for
/// text that names no site.
pub fn site_pattern(text: &str) -> Option<String> {
    let text = text.trim().to_lowercase();
    let text = text.split_once("://").map_or(text.as_str(), |(_, rest)| rest);
    let text = text.strip_prefix("www.").unwrap_or(text).trim_end_matches('/');
    let host = text.split(['/', ':']).next().unwrap_or_default();
    let named = host.contains('.') || host == "localhost";
    (named && !text.contains(char::is_whitespace) && !text.starts_with('/')).then(|| text.to_string())
}

/// An http(s) page's URL, split the way Dark Reader's patterns are matched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub host: String,
    scheme: String,
    port: String,
    /// The top-level domain first.
    host_parts: Vec<String>,
    path_parts: Vec<String>,
}

impl Page {
    /// `None` unless `url` is an http(s) URL with a host.
    pub fn parse(url: &str) -> Option<Page> {
        let url = url::Url::parse(url).ok()?;
        let host = url.host_str().filter(|_| matches!(url.scheme(), "http" | "https"))?.to_string();
        Some(Page {
            scheme: url.scheme().to_string(),
            port: url.port().map(|p| p.to_string()).unwrap_or_default(),
            host_parts: host.rsplit('.').map(str::to_string).collect(),
            path_parts: parts(url.path().strip_prefix('/').unwrap_or_default()).into_iter().map(str::to_string).collect(),
            host,
        })
    }

    pub fn in_list<S: AsRef<str>>(&self, patterns: &[S]) -> bool {
        patterns.iter().any(|p| self.matches(p.as_ref()))
    }

    /// Dark Reader's `isURLMatched`.
    // ponytail: its regular-expression patterns (`/…/`) match nothing here. None of the vendored
    // lists has one (a test checks); a user who types one gets no match. Upgrade: a regex crate.
    pub fn matches(&self, pattern: &str) -> bool {
        if pattern.is_empty() || is_regex(pattern) {
            return false;
        }
        let (exact_start, pattern) = pattern.strip_prefix('^').map_or((false, pattern), |p| (true, p));
        let (exact_end, pattern) = pattern.strip_suffix('$').map_or((false, pattern), |p| (true, p));
        let (scheme, pattern) = match pattern.find("://") {
            Some(i) if i > 0 => (&pattern[..i], &pattern[i + 3..]),
            _ => ("", pattern),
        };
        let (host, path) = pattern.split_once('/').unwrap_or((pattern, ""));
        // An IPv6 address has colons of its own, inside its brackets.
        let after_address = host.strip_prefix('[').and_then(|_| host.find(']')).unwrap_or(0);
        let (host, port) = match host.rfind(':') {
            Some(i) if i >= after_address => (&host[..i], &host[i + 1..]),
            _ => (host, "*"),
        };
        let host: Vec<&str> = host.rsplit('.').collect();
        let path = parts(path);
        let (ours, our_path) = (&self.host_parts, &self.path_parts);

        if host.len() > ours.len()
            || (exact_start && host.len() != ours.len())
            || (exact_end && path.len() != our_path.len())
            || (port != "*" && port != self.port)
            || (!scheme.is_empty() && scheme != self.scheme)
            || path.len() > our_path.len()
        {
            return false;
        }
        let same = |pattern: &[&str], ours: &[String]| pattern.iter().zip(ours).all(|(p, o)| *p == "*" || p == o);
        // `example.com` covers `www.example.com` and no other subdomain.
        let subdomain = host.len() >= 2
            && host.last() != Some(&"*")
            && (host.len() + 1 < ours.len() || (host.len() + 1 == ours.len() && ours.last().map(String::as_str) != Some("www")));
        same(&host, ours) && !subdomain && same(&path, our_path)
    }
}

pub fn is_regex(pattern: &str) -> bool {
    pattern.len() > 2 && pattern.starts_with('/') && pattern.ends_with('/')
}

fn parts(path: &str) -> Vec<&str> {
    let mut parts: Vec<&str> = path.split('/').collect();
    if parts.last() == Some(&"") {
        parts.pop();
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matched(url: &str, pattern: &str) -> bool {
        Page::parse(url).unwrap().matches(pattern)
    }

    // Dark Reader's own cases (tests/unit/utils/url.tests.ts).
    #[test]
    fn patterns_match_as_dark_readers_do() {
        for (url, pattern, expected) in [
            ("https://www.example.com/", "*", true),
            ("https://www.example.com/", "*.*", true),
            ("https://www.example.com/", "*.*.*", true),
            ("https://www.example.com/", "*.*.*.*", false),
            ("https://www.example.com/page/1", "example.com", true),
            ("https://www.failure.com/page/1", "example.com", false),
            ("https://xyz.example.com/page/1", "example.com", false),
            ("https://xyz.www.example.com/page/1", "example.com", false),
            ("https://xyz.example.com/page/1", "*.example.com", true),
            ("https://abc.xyz.example.com/page/1", "*.example.com", true),
            ("https://xyz.failure.com/page/1", "*.example.com", false),
            ("https://www.example.com/page/1", "example.com/page", true),
            ("https://www.example.com/fail/1", "example.com/page", false),
            ("https://example.com/page/1", "^example.com", true),
            ("https://www.example.com/page/1", "^example.com", false),
            ("https://www.example.com/", "example.com$", true),
            ("https://www.example.com/page/1", "example.com$", false),
            ("https://www.example.de/", "example.*", true),
            ("https://www.failure.com/", "example.*", false),
            ("https://www.example.co.uk/", "example.*.*", true),
            ("https://www.example.com/", "example.*.*", false),
            ("https://www.example.com/path/long/enough", "example.com/path/*", true),
            ("https://www.failure.com/fail/long/enough", "example.com/path/*", false),
            ("http://localhost:8080/", "localhost:8080", true),
            ("http://localhost:1024/", "localhost:8080", false),
            ("http://localhost:8080/", "localhost:*", true),
            ("http://172.168.0.100:8080/", "localhost:*", false),
            ("http://www.example.com/page/1", "http://*", true),
            ("https://www.example.com/page/1", "http://*", false),
            ("https://[2001:db8:ac10:fe01::200e]:8080/", "[2001:db8:ac10:fe01::200e]:8080", true),
            ("https://[2001:db8:ac10:fe02::200e]:1024/", "[2001:db8:ac10:fe01::200e]:8080", false),
            ("https://www.example.com/page/1", r"/www\.ex.*\.com/", false),
            ("https://www.example.com/", "", false),
        ] {
            assert_eq!(matched(url, pattern), expected, "{url} against {pattern}");
        }
    }

    #[test]
    fn only_web_pages_are_pages() {
        assert_eq!(Page::parse("https://News.Example.com/a?b#c").unwrap().host, "news.example.com");
        for url in ["baa://settings", "chrome://flags", "about:blank", "file:///tmp/a.html", "data:text/html,x", "chrome-extension://abc/p.html", "", "example.com"] {
            assert_eq!(Page::parse(url), None, "{url:?}");
        }
    }

    #[test]
    fn on_follows_the_mode_baas_look_and_the_hour() {
        let mut d = DarkReader::default();
        assert!(!d.on(true, 0), "off until the user turns it on");
        d.mode = DarkMode::On;
        assert!(d.on(false, 720));
        d.mode = DarkMode::Auto;
        assert!(d.on(true, 720) && !d.on(false, 0), "Auto follows baa's look");
        d.auto = DarkAuto::Time;
        for (minute, on) in [(18 * 60, true), (23 * 60 + 59, true), (0, true), (9 * 60 - 1, true), (9 * 60, false), (12 * 60, false), (18 * 60 - 1, false)] {
            assert_eq!(d.on(false, minute), on, "18:00 to 9:00 at minute {minute}");
        }
        (d.from, d.to) = (9 * 60, 18 * 60);
        assert!(d.on(true, 9 * 60) && !d.on(true, 18 * 60) && !d.on(true, 0), "a daytime range does not wrap");
    }

    #[test]
    fn lists_decide_where_it_applies() {
        let page = |url| Page::parse(url).unwrap();
        let mut d = DarkReader { never: vec!["example.com".into()], always: vec!["*.dark.example".into()], ..Default::default() };
        assert!(!d.applies(&page("https://www.example.com/a"), false), "a never site");
        assert!(d.applies(&page("https://other.example/"), false));
        assert!(!d.applies(&page("https://other.example/"), true), "a site that is dark itself is left alone");
        assert!(d.applies(&page("https://a.dark.example/"), true), "unless the user listed it");
        d.listed_only = true;
        assert!(d.applies(&page("https://a.dark.example/"), false) && !d.applies(&page("https://other.example/"), false));
    }

    #[test]
    fn a_choice_for_a_site_is_in_one_list_at_most() {
        let mut d = DarkReader::default();
        d.choose("example.com", Some(false));
        d.choose("example.com", Some(true));
        assert_eq!((d.choice("example.com"), d.never.len(), d.always.len()), (Some(true), 0, 1));
        d.choose("example.com", None);
        assert_eq!((d.choice("example.com"), d.always.len()), (None, 0));
    }

    #[test]
    fn a_site_theme_wins_over_the_one_for_all_sites() {
        let sepia = DarkTheme { sepia: 40, ..Default::default() };
        let mut d = DarkReader { site_themes: vec![("example.com".into(), sepia.clone())], ..Default::default() };
        assert_eq!(d.theme_for(&Page::parse("https://www.example.com/x").unwrap()), sepia);
        assert_eq!(d.theme_for(&Page::parse("https://sub.example.com/").unwrap()), DarkTheme::default());
        d.theme.contrast = 90;
        let sheet = d.theme_for(&Page::parse("https://docs.google.com/spreadsheets/d/1").unwrap());
        assert_eq!((sheet.engine, sheet.contrast), (DarkEngine::Filter, 90), "a canvas document gets the filter, with the user's theme");
        d.theme.contrast = 100;
        d.theme_mut(Some("example.com")).contrast = 120;
        d.theme_mut(Some("gone.example")).brightness = 90;
        d.theme_mut(None).grayscale = 10;
        assert_eq!((d.site_themes[0].1.contrast, d.theme.brightness, d.theme.grayscale), (120, 90, 10), "an unlisted site edits the common theme");
    }

    #[test]
    fn typed_sites_become_patterns() {
        assert_eq!(site_pattern(" https://WWW.Example.com/ ").as_deref(), Some("example.com"));
        assert_eq!(site_pattern("*.example.com").as_deref(), Some("*.example.com"));
        assert_eq!(site_pattern("example.com/docs/").as_deref(), Some("example.com/docs"));
        assert_eq!(site_pattern("localhost:3000").as_deref(), Some("localhost:3000"));
        for bad in ["", "not a site", "example", "/regex/"] {
            assert_eq!(site_pattern(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn settings_saved_before_dark_reader_have_it_off() {
        let s: crate::Settings = serde_json::from_str(r#"{"reduce_motion":true}"#).unwrap();
        assert_eq!(s.dark, DarkReader::default());
        assert_eq!(s.dark.mode, DarkMode::Off);
        let newer: DarkReader = serde_json::from_str(r#"{"mode":"Sunset","theme":{"engine":"Quantum","sepia":20}}"#).unwrap();
        assert_eq!((newer.mode, newer.theme.engine, newer.theme.sepia), (DarkMode::Off, DarkEngine::Dynamic, 20), "values a newer baa wrote load as the defaults");
        let mut d = DarkReader { mode: DarkMode::Auto, auto: DarkAuto::Time, listed_only: true, ..Default::default() };
        d.site_themes.push(("example.com".into(), DarkTheme { engine: DarkEngine::FilterPlus, font: "Georgia".into(), ..Default::default() }));
        assert_eq!(serde_json::from_str::<DarkReader>(&serde_json::to_string(&d).unwrap()).unwrap(), d);
    }
}
