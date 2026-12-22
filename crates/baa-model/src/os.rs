//! What differs between the systems baa runs on, for code with no window: where its data
//! lives and how it runs a helper program.

use std::{path::PathBuf, process::Command};

/// baa's data directory: `baa.db`, `chromium/`, `keymap.json`, the instance lock and the two
/// sockets. A debug build is "baa Dev" (xtask gives its bundle its own id) so it runs beside
/// an installed baa instead of handing off to it. `BAA_DATA_DIR` replaces it, for tests.
pub fn data_dir() -> PathBuf {
    let var = |name| std::env::var_os(name).map(PathBuf::from);
    if let Some(dir) = var("BAA_DATA_DIR") {
        return dir;
    }
    // Local, not Roaming: a Chrome profile must not follow the user to another PC.
    let base = if cfg!(windows) { var("LOCALAPPDATA") } else { var("HOME").map(|h| h.join("Library/Application Support")) };
    base.unwrap_or_else(std::env::temp_dir).join(if cfg!(debug_assertions) { "baa Dev" } else { "baa" })
}

/// A console program run behind baa's back. baa has no console on Windows, where such a
/// program would open one of its own on the screen.
pub fn hidden(program: impl AsRef<std::ffi::OsStr>) -> Command {
    #[allow(unused_mut, reason = "changed on Windows only")]
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}
