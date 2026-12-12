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
