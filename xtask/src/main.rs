//! Dev and release plumbing. `cargo bundle` is an alias for `bundle`.
//!
//! On macOS:
//! - `bundle [--release] [--engine DIR] [--no-sign] [--run [args…]]`: builds `baa` and puts the
//!   binary into a copy of the engine's `baa.app` (BaaCore.framework and helpers).
//! - `sign <file>`: Developer ID `codesign --timestamp` of a file (the DMG). The app itself is
//!   signed by `chromium/packaging/sign_chrome.py` (release.yml). Identity from `MACOS_SIGN_IDENTITY`.
//! - `notarize <file.dmg>`: notarytool + staple. Needs `APPLE_ID`, `APPLE_TEAM_ID`,
//!   `APPLE_APP_PASSWORD` (an app-specific password).
//!
//! On Windows:
//! - `bundle [--release] [--engine DIR] [--run [args…]]`: builds `baa_shell.dll` and puts it into
//!   a copy of the engine's directory, whose `chrome.exe` becomes `baa.exe`. There is no installer
//!   and no code signing yet.

use anyhow::{bail, Context, Result};
use std::{
    env,
    path::{Path, PathBuf},
    process::Command,
};

#[cfg(target_os = "macos")]
mod mac;
#[cfg(any(windows, test))]
mod win;

#[cfg(target_os = "macos")]
const USAGE: &str = "usage: xtask bundle [--release] [--engine DIR] [--no-sign] [--run args…] | sign <file> | notarize <file>";
#[cfg(windows)]
const USAGE: &str = "usage: xtask bundle [--release] [--engine DIR] [--run args…]\n\
    (a directory to run baa from; there is no installer and no code signing on Windows yet)";

fn main() -> Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        #[cfg(target_os = "macos")]
        ["bundle", ref rest @ ..] => mac::bundle(parse_bundle(rest)?),
        #[cfg(target_os = "macos")]
        ["sign", path] => mac::sign(Path::new(path)),
        #[cfg(target_os = "macos")]
        ["notarize", path] => mac::notarize(Path::new(path)),
        #[cfg(windows)]
        ["bundle", ref rest @ ..] => win::bundle(parse_bundle(rest)?),
        _ => bail!("{USAGE}"),
    }
}

fn workspace_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
}

fn target_dir() -> PathBuf {
    env::var_os("CARGO_TARGET_DIR").map_or_else(|| workspace_root().join("target"), PathBuf::from)
}

fn run(cmd: &mut Command) -> Result<()> {
    let status = cmd.status().with_context(|| format!("spawning {cmd:?}"))?;
    if !status.success() {
        bail!("{cmd:?} failed: {status}");
    }
    Ok(())
}

/// Runs Cargo in the workspace. Returns the directory with what it built.
fn build(args: &[&str], release: bool) -> Result<PathBuf> {
    let mut cargo = Command::new(env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
    cargo.current_dir(workspace_root()).args(args).args(release.then_some("--release"));
    run(&mut cargo)?;
    Ok(target_dir().join(if release { "release" } else { "debug" }))
}

struct Bundle {
    release: bool,
    engine: Option<PathBuf>,
    sign: bool,
    run: Option<Vec<String>>,
}

fn parse_bundle(args: &[&str]) -> Result<Bundle> {
    let mut b = Bundle { release: false, engine: None, sign: true, run: None };
    let mut it = args.iter();
    while let Some(&arg) = it.next() {
        match arg {
            "--release" => b.release = true,
            "--no-sign" => b.sign = false,
            "--engine" => b.engine = Some(it.next().context("--engine needs a directory")?.into()),
            // Everything after --run goes to baa (Chromium switches, URLs).
            "--run" => {
                b.run = Some(it.map(|a| a.to_string()).collect());
                break;
            }
            other => bail!("unknown bundle argument {other}"),
        }
    }
    Ok(b)
}
