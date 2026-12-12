//! Tab groups that make themselves and Round Up (PLAN-dia.md Phases 6 and 9): the settings, the
//! emoji a group gets, and the naming.

use baa_model::Store;
use gpui::{px, size, Entity, Modifiers, TestAppContext, VisualTestContext};

use crate::{
    actions::*,
    mock::MockHost,
    settings::{rows, Tab},
    space_picker::group_emoji,
    Browser,
};

type B = Entity<Browser<MockHost>>;

fn browser(cx: &mut TestAppContext) -> (B, &mut VisualTestContext) {
    cx.update(crate::init);
    cx.add_window_view(|window, cx| Browser::new(MockHost::new(cx), Store::open(":memory:").unwrap(), window, cx))
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    cx.run_until_parked();
    let bounds = cx.debug_bounds(selector).unwrap_or_else(|| panic!("nothing is drawn as {selector}"));
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
}

#[test]
fn a_models_emoji_is_kept_only_if_the_picker_has_it() {
    assert_eq!(group_emoji("Rust async", Some("⚙\u{FE0F}"), true), Some("⚙️"), "with or without the variation selector");
    assert_eq!(group_emoji("Rust async", Some(" ⚙ "), true), Some("⚙️"));
    assert_eq!(group_emoji("Trip", Some("🦀"), true), Some("🦀"));
    assert_eq!(group_emoji("Trip", Some("x"), true), None);
    assert_eq!(group_emoji("Trip", Some("🦀🦀"), true), None);
    assert_eq!(group_emoji("Trip", Some("\u{202E}🦀"), true), None);
    assert_eq!(group_emoji("Crab", None, true), None, "a model that gave none gets none, whatever the name");
}

#[test]
fn a_rule_made_name_gets_an_emoji_only_when_a_word_matches() {
    assert_eq!(group_emoji("Shopping cart", None, false), Some("🛒"), "the most words, not the first match");
    assert_eq!(group_emoji("Shopping", None, false), Some("🛍️"));
    assert_eq!(group_emoji("Crab recipes", None, false), Some("🦀"));
    assert_eq!(group_emoji("Newspaper", None, false), Some("📰"));
    assert_eq!(group_emoji("GitHub", None, false), None);
    assert_eq!(group_emoji("Stack Overflow", None, false), None);
    assert_eq!(group_emoji("", None, false), None);
    assert_eq!(group_emoji("Grinning technologist", None, false), None, "faces and people are not offered");
    assert_eq!(group_emoji("The and for", None, false), None);
}

#[gpui::test]
fn the_grouping_switches_are_in_general_on_and_save(cx: &mut TestAppContext) {
    let (b, vcx) = browser(cx);
    vcx.dispatch_action(OpenSettings);
    vcx.run_until_parked();
    let h = b.read_with(vcx, |b, _| b.settings_window).expect("the settings window opened");
    let mut s = VisualTestContext::from_window(h.into(), cx);
    s.simulate_resize(size(px(900.), px(4000.)));
    for id in ["link_groups", "group_names", "group_emoji"] {
        assert_eq!(rows::find(id).map(|r| r.tab), Some(Tab::General), "{id}");
    }
    assert_eq!(b.read_with(&s, |b, _| b.settings.groups), baa_model::GroupSettings { link_groups: true, name_on_mac: true, emoji: true });
    click(&mut s, "pref-link-groups");
    click(&mut s, "pref-group-names");
    click(&mut s, "pref-group-emoji");
    b.read_with(&s, |b, _| {
        let off = baa_model::GroupSettings { link_groups: false, name_on_mac: false, emoji: false };
        assert_eq!(b.settings.groups, off);
        assert_eq!(b.store().unwrap().load_settings().unwrap().groups, off, "saved");
    });
}

/// A private window has no store, so nothing it does writes the switches, and its ⌘, opens the
/// settings of a regular window.
#[gpui::test]
fn a_private_window_cannot_write_the_grouping_switches(cx: &mut TestAppContext) {
    let (b, vcx) = browser(cx);
    b.update(vcx, |b, cx| {
        b.settings.groups.emoji = false;
        b.save_settings(cx);
    });
    let (p, pcx) = crate::tests_windows::open(vcx, true);
    p.read_with(pcx, |p, _| assert!(p.private && p.store().is_none() && !p.settings.groups.emoji, "the regular window's switches, read only"));
    pcx.dispatch_action(OpenSettings);
    pcx.run_until_parked();
    assert!(p.read_with(pcx, |p, _| p.settings_window.is_none()), "no settings window of its own");
    assert!(b.read_with(pcx, |b, _| b.settings_window.is_some()), "the regular window's opens instead");
}
