//! Phase 2 spike: a gpui window with a bar and one Chromium page from
//! BaaCore.framework. Run it with `crates/baa-chromium/ci.sh`. On Windows it is `lib.rs`.

#[cfg(target_os = "macos")]
mod app;
#[cfg(target_os = "macos")]
#[path = "../../baa-web/src/core_host/ffi.rs"]
#[allow(dead_code)] // the harness drives a subset of the ABI
mod ffi;
#[cfg(target_os = "macos")]
mod harness;
#[cfg(target_os = "macos")]
#[path = "../../baa-web/src/core_host/native.rs"]
#[allow(dead_code)] // the harness uses part of what the app needs
mod native;

#[cfg(target_os = "macos")]
fn main() {
    std::process::exit(app::main())
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("spike: on Windows the harness is spike_shell.dll. Put it beside chrome.exe as baa_shell.dll and start chrome.exe.");
    std::process::exit(1);
}
