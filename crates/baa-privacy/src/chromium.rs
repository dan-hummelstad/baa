//! Switches, prefs and the allowlist for baa's own Chromium (PLAN.md §5).

/// What the own Chromium build (BaaCore) still needs on its command line; the rest is
/// compiled out or patched in the tree (PLAN-chromium-phase4.md, step 7).
pub const CORE_SWITCHES: &[&str] = &["disable-background-networking", "no-pings"];

/// Features the own build still turns off, in `--disable-features`. `HttpsFirstDialogUi` puts
/// the warning before an http-only page in a tab-modal dialog, which in baa is a window of its own
/// that can go behind baa's (`tab-dialog-manager-no-widget.patch`; without that patch 0.1.8 ended
/// there). Off, the same warning is a page in the tab. `GlicWarming` (on by default since 159)
/// preloads the Gemini web client. `PrivateInsightsFeature` (on by default since 160) queues events
/// about the pages a profile visits for upload to Google; only the metrics pref holds them back.
/// `LensOverlay` draws Google Lens over the page and then needs Chrome's side panel, which a baa
/// window does not have (a CHECK ends the app); off, "Search with Google Lens" opens a tab.
pub const CORE_DISABLED_FEATURES: &[&str] = &[
    "MediaRouter",
    "OptimizationHints",
    "AutofillServerCommunication",
    "AimEnabled",
    "HttpsFirstDialogUi",
    "GlicWarming",
    "PrivateInsightsFeature",
    "LensOverlay",
];

/// Features the own build turns on, in `--enable-features`. Auto Picture in Picture for any
/// playing video, not only pages that register the media session's `enterpictureinpicture`
/// (as Arc does); the AUTO_PICTURE_IN_PICTURE content setting still gates it.
pub const CORE_ENABLED_FEATURES: &[&str] = &["BrowserInitiatedAutomaticPictureInPicture"];

/// Boolean prefs set to `false` on every profile.
pub const PREFS_OFF: &[&str] = &[
    "alternate_error_pages.enabled",
    "enable_a_ping",
    "safebrowsing.enabled",
    "spellcheck.use_spelling_service",
    "translate.enabled",
    "url_keyed_anonymized_data_collection.enabled",
    "privacy_sandbox.m1.topics_enabled",
    "privacy_sandbox.m1.fledge_enabled",
    "privacy_sandbox.m1.ad_measurement_enabled",
];

/// Hosts the §5.3 CI proxy test tolerates; anything else contacted fails the run.
/// `cargo run -p baa-privacy --example proxy_allowlist` prints one per line.
pub const PROXY_ALLOWLIST: &[&str] = &[
    "localhost",
    "127.0.0.1",
    "::1",
    // Extension update checks (remove-helium-services.patch); Settings › Privacy turns them off.
    "clients2.google.com",
    // CRLSet, and Widevine once opted in (widevine-opt-in.patch); each has a setting.
    "update.googleapis.com",
];

#[cfg(test)]
mod tests {
    use super::*;

    /// Chromium ignores a name it does not know without a word, so the `k` of the C++ constant
    /// left on, or a comma inside a name, would leave the feature on.
    #[test]
    fn features_chromium_turned_on_stay_off_under_their_real_names() {
        for name in ["GlicWarming", "PrivateInsightsFeature", "LensOverlay"] {
            assert!(CORE_DISABLED_FEATURES.contains(&name), "{name}");
        }
        for name in CORE_DISABLED_FEATURES.iter().chain(CORE_ENABLED_FEATURES) {
            assert!(name.starts_with(|c: char| c.is_ascii_uppercase()), "{name}");
            assert!(name.chars().all(|c| c.is_ascii_alphanumeric()), "{name}");
        }
        assert!(CORE_ENABLED_FEATURES.iter().all(|name| !CORE_DISABLED_FEATURES.contains(name)));
    }
}
