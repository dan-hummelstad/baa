//! The spike on Windows. Only Chromium's own exe can start sandboxed children, so the harness is
//! what that exe loads as `baa_shell.dll` (rename the build's `spike_shell.dll`), like the app.
#![cfg(target_os = "windows")]

mod app;
#[path = "../../baa-web/src/core_host/ffi.rs"]
#[allow(dead_code)] // the harness drives a subset of the ABI
mod ffi;
#[path = "harness_win.rs"]
mod harness;
#[path = "../../baa-web/src/core_host/native_win.rs"]
#[allow(dead_code)] // the harness uses part of what the app needs
mod native;

/// Called on the main thread in place of `ChromeMain`; the process's exit code.
#[no_mangle]
pub extern "C" fn baa_shell_main() -> std::ffi::c_int {
    app::main()
}
