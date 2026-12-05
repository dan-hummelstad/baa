use baa_model::{DarkEngine, DarkMode, DarkReader};

use super::*;

const LIBRARY: &str = "Dark Reader v";

fn on() -> DarkReader {
    DarkReader { mode: DarkMode::On, ..Default::default() }
}

fn clear() {
    CALLS.with(|c| c.borrow_mut().clear());
}

fn of(tab: TabId, all: Vec<String>) -> Vec<String> {
    all.into_iter().filter(|c| c.split(' ').nth(1) == Some(&format!("{tab:?}"))).collect()
}

#[gpui::test]
fn turning_it_on_reaches_the_sites_that_are_open_and_no_chrome_page(cx: &mut TestAppContext) {
    let env = Env::new(cx);
    let site = env.page(1, "https://a.test/x", cx);
    let chrome = env.page(1, "baa://flags", cx);
    let (site_tab, chrome_tab) = (env.tab_of(&site, cx), env.tab_of(&chrome, cx));
    assert!(calls("tab_set_init_script").iter().all(|c| !c.contains(LIBRARY)), "off: no page carries the library");
    clear();

    env.host.set_dark_reader(Some(&on()));
    let scripts = calls("tab_set_init_script");
    assert_eq!(scripts.len(), 1, "the site's tab alone");
    assert!(scripts[0].contains(LIBRARY) && scripts[0].contains("\"host\":\"a.test\""));
    assert!(scripts[0].contains("location.protocol !== 'chrome:'"), "the skin's script stays in front");
    let evals = calls("tab_eval");
    assert_eq!(of(site_tab, evals.clone()).len(), 1, "the document that is up gets it now");
    assert!(evals[0].contains(LIBRARY) && evals[0].ends_with(" false"), "without a user gesture");
    assert_eq!(of(chrome_tab, calls("tab_")), Vec::<String>::new());

    clear();
    env.host.set_dark_reader(Some(&on()));
    assert_eq!(calls("tab_"), Vec::<String>::new(), "unchanged settings, nothing sent");

    let mut sepia = on();
    sepia.theme.sepia = 40;
    env.host.set_dark_reader(Some(&sepia));
    let evals = calls("tab_eval");
    assert_eq!(evals.len(), 1);
    assert!(!evals[0].contains(LIBRARY) && evals[0].contains("\"sepia\":40") && evals[0].contains("location.hostname === cfg.host"));
    assert!(calls("tab_set_init_script")[0].contains("\"sepia\":40"), "and the next document starts with it");

    clear();
    env.host.set_dark_reader(None);
    let evals = calls("tab_eval");
    assert_eq!(evals.len(), 1);
    assert!(!evals[0].contains(LIBRARY) && !evals[0].contains("a.test"), "off names no site: {}", evals[0]);
    assert!(!calls("tab_set_init_script")[0].contains(LIBRARY));
    drop((site, chrome));
}

#[gpui::test]
fn a_tab_carries_the_settings_of_the_site_it_is_at(cx: &mut TestAppContext) {
    let env = Env::new(cx);
    let mut dark = on();
    dark.never = vec!["never.test".into()];
    dark.site_themes = vec![("b.test".into(), baa_model::DarkTheme { engine: DarkEngine::Static, ..Default::default() })];
    env.host.set_dark_reader(Some(&dark));

    let page = env.page(1, "https://a.test", cx);
    let tab = env.tab_of(&page, cx);
    let scripts = calls("tab_set_init_script");
    assert_eq!(scripts.len(), 1);
    assert!(scripts[0].contains(LIBRARY) && scripts[0].contains("\"host\":\"a.test\"") && scripts[0].contains("\"engine\":\"dynamic\""));
    assert!(!scripts[0].contains("never.test") && !scripts[0].contains("b.test"), "nothing of another site");
    assert_eq!(calls("tab_eval"), Vec::<String>::new(), "a new tab has no document to change");

    clear();
    env.state(tab, &State { url: "https://a.test/", loading: true, ..Default::default() });
    env.state(tab, &State { url: "https://a.test/page?q=1", ..Default::default() });
    assert_eq!(calls("tab_"), Vec::<String>::new(), "the same site, the same script");

    env.state(tab, &State { url: "https://b.test/", ..Default::default() });
    let scripts = calls("tab_set_init_script");
    assert_eq!(scripts.len(), 1);
    assert!(scripts[0].contains("\"host\":\"b.test\"") && scripts[0].contains("\"engine\":\"static\"") && !scripts[0].contains("a.test"));
    assert_eq!(calls("tab_eval"), Vec::<String>::new(), "the init script recolours the new document, not an eval in the old one");

    clear();
    env.state(tab, &State { url: "https://www.never.test/", ..Default::default() });
    let scripts = calls("tab_set_init_script");
    assert_eq!(scripts.len(), 1);
    assert!(!scripts[0].contains(LIBRARY) && !scripts[0].contains("never.test"), "a site the user left out gets nothing");

    clear();
    env.state(tab, &State { url: "chrome://settings/", ..Default::default() });
    assert_eq!(calls("tab_set_init_script"), Vec::<String>::new(), "nothing to nothing");

    (env.callbacks.tab_closed)(env.ctx(), tab, ffi::CLOSED_BY_CHROME);
    assert!(env.dispatch.inits.borrow().is_empty(), "a closed tab is forgotten");
}

#[gpui::test]
fn a_tab_a_page_opened_gets_dark_reader_as_it_is_adopted(cx: &mut TestAppContext) {
    let env = Env::new(cx);
    env.host.set_dark_reader(Some(&on()));
    let opener = env.page(1, "https://a.test", cx);
    let opener_tab = env.tab_of(&opener, cx);
    let popup = fresh_tab();
    env.created(popup, opener_tab, ProfileId(1), "https://b.test/");
    clear();
    let page = env.opened(1, "https://b.test/", cx);
    assert_eq!(env.tab_of(&page, cx), popup);
    let scripts = calls("tab_set_init_script");
    assert!(scripts[0].contains(LIBRARY) && scripts[0].contains("\"host\":\"b.test\""));
    let evals = calls("tab_eval");
    assert_eq!(evals.len(), 1, "its document may be up already");
    assert!(evals[0].contains("if (location.hostname !== cfg.host"), "and is checked to be that site's before anything else");
}
