//! GPUI views (PLAN.md §3, §8, §10). Codes only against `baa_web::WebHost`.

pub mod actions;
mod agent;
mod agent_panel;
mod browser;
mod command_bar;
mod controls;
#[cfg(test)]
mod tests_controls;
#[cfg(test)]
mod tests_library;
mod fuzzy;
mod icons;
mod input;
mod library;
mod markdown;
mod lil_baa;
mod motion;
mod onboarding;
mod os;
mod pages;
mod prompts;
mod settings;
mod skin;
mod space_picker;
mod sidebar;
mod start;
mod theme;
mod tools;
mod update;

/// What agent.sock and ipc.sock are made of. std has no Unix sockets on Windows, which has them
/// (AF_UNIX, since Windows 10 1809); `uds_windows` is the same calls over those.
#[cfg(unix)]
pub use std::os::unix::net as uds;
#[cfg(windows)]
pub use uds_windows as uds;

#[cfg(test)]
mod mock;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_dialogs;
#[cfg(test)]
mod tests_settings;
#[cfg(test)]
mod tests_onboarding;
#[cfg(test)]
mod tests_dev;
#[cfg(test)]
mod tests_agent;
#[cfg(test)]
mod tests_windows;
#[cfg(test)]
mod tests_hover;
#[cfg(test)]
mod tests_extensions;
#[cfg(test)]
mod tests_autogroup;
#[cfg(test)]
mod tests_bar;
#[cfg(test)]
mod tests_sidebar_motion;
#[cfg(test)]
mod tests_address;
#[cfg(test)]
mod tests_groups;
#[cfg(test)]
mod tests_trails;

pub use agent::{AgentPeer, AgentSwitch};
pub use browser::Browser;
pub use browser::windows::{agent_window, front_window, open_window, regular as browser_windows, window_options};
pub use lil_baa::LilBaa;
pub use icons::Assets;
pub use settings::KeymapPath;
pub use update::{UpdateCheck, Updater};

/// Registers the platform default keymap (§8). Call once at startup, then
/// `actions::bind_keymap` with the user's `keymap.json` so it overrides.
pub fn init(cx: &mut gpui::App) {
    // ASCII Chrome's face; bundled so the look does not depend on what is installed (OFL, assets/fonts).
    cx.text_system()
        .add_fonts(vec![
            include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf").as_slice().into(),
            include_bytes!("../assets/fonts/JetBrainsMono-Bold.ttf").as_slice().into(),
        ])
        .expect("bundled fonts load");
    actions::bind_keymap(actions::DEFAULT_KEYMAP, cx).expect("bundled keymap is valid JSON");
}

/// Binds the user's `keymap.json` over the defaults and remembers where it is, for the
/// settings window's "Edit keymap.json…". A missing file is fine.
pub fn load_user_keymap(path: std::path::PathBuf, cx: &mut gpui::App) {
    if let Ok(json) = std::fs::read_to_string(&path) {
        if let Err(e) = actions::bind_keymap(&json, cx) {
            log::error!("{e:#}");
        }
    }
    cx.set_global(KeymapPath(path));
}
