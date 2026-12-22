//! The Windows bundle: a directory baa runs from, made of the engine's and `baa_shell.dll`.
//! The process is the engine's own exe, which its sandbox insists on, and it loads the DLL that
//! lies beside it (PLAN.md §7).

use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{ensure, Context, Result};

/// The engine's `chrome.exe`, renamed. Only these two names: under any other the engine drops
/// its children's signed-binaries-only mitigation (chromium/patches, `win-exe-name.patch`).
const EXE: &str = "baa.exe";
const SHELL: &str = "baa_shell.dll";

#[cfg(windows)]
pub fn bundle(b: crate::Bundle) -> Result<()> {
    let engine = b.engine.or_else(|| std::env::var_os("BAA_ENGINE").map(PathBuf::from));
    let engine = engine.unwrap_or_else(|| crate::target_dir().join("engine"));
    check_engine(&engine)?;
    if b.sign {
        eprintln!("note: this bundle is not signed; baa has no Windows code signing yet");
    }
    let shell = crate::build(&["rustc", "-p", "baa", "--lib", "--crate-type", "cdylib"], b.release)?.join(SHELL);
    let out = crate::target_dir().join("bundle").join("baa");
    let exe = assemble(&engine, &shell, &out)?;
    println!("{}", exe.display());
    match b.run {
        Some(args) => crate::run(std::process::Command::new(exe).args(args)),
        None => Ok(()),
    }
}

fn check_engine(dir: &Path) -> Result<()> {
    for file in ["chrome.exe", "chrome.dll"] {
        ensure!(
            dir.join(file).is_file(),
            "no engine in {}: it has no {file}. Unpack the engine.zip of a chromium-win.yml run into a \
             directory (check it against engine.zip.sha256 first), then pass --engine DIR, set BAA_ENGINE, \
             or use target\\engine",
            dir.display()
        );
    }
    Ok(())
}

/// Makes `out` afresh, so nothing of an older engine stays, and returns the exe in it.
// ponytail: copies the whole engine every time, a few hundred MB; skip unchanged files if the wait bites.
fn assemble(engine: &Path, shell: &Path, out: &Path) -> Result<PathBuf> {
    if out.exists() {
        fs::remove_dir_all(out).with_context(|| format!("removing {} (is baa running from it?)", out.display()))?;
    }
    copy_dir(engine, out)?;
    let exe = out.join(EXE);
    fs::rename(out.join("chrome.exe"), &exe)?;
    fs::copy(shell, out.join(SHELL)).with_context(|| format!("copying {}", shell.display()))?;
    Ok(exe)
}

fn copy_dir(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let (source, dest) = (entry.path(), to.join(entry.file_name()));
        if entry.file_type()?.is_dir() {
            copy_dir(&source, &dest)?;
        } else {
            fs::copy(&source, &dest).with_context(|| format!("copying {}", source.display()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bundle_is_the_engine_with_the_shell_beside_its_exe_and_nothing_older() {
        let top = std::env::temp_dir().join(format!("xtask-win-bundle-{}", std::process::id()));
        let (engine, out, shell) = (top.join("engine"), top.join("bundle/baa"), top.join("built.dll"));
        fs::create_dir_all(engine.join("locales")).unwrap();
        fs::create_dir_all(&out).unwrap();
        fs::write(out.join("old.pak"), "old").unwrap();
        fs::write(&shell, "shell").unwrap();
        fs::write(engine.join("chrome.exe"), "exe").unwrap();
        assert!(check_engine(&engine).unwrap_err().to_string().contains("no chrome.dll"));
        fs::write(engine.join("chrome.dll"), "dll").unwrap();
        fs::write(engine.join("locales/en-US.pak"), "pak").unwrap();
        check_engine(&engine).unwrap();

        let exe = assemble(&engine, &shell, &out).unwrap();
        let read = |name: &str| fs::read_to_string(out.join(name)).ok();
        assert_eq!(exe, out.join("baa.exe"));
        assert_eq!(read("baa.exe").as_deref(), Some("exe"));
        assert_eq!(read("baa_shell.dll").as_deref(), Some("shell"));
        assert_eq!((read("chrome.dll").as_deref(), read("locales/en-US.pak").as_deref()), (Some("dll"), Some("pak")));
        assert_eq!((read("chrome.exe"), read("old.pak")), (None, None));
        assert!(engine.join("chrome.exe").is_file(), "the engine is left as it was");
        fs::remove_dir_all(&top).unwrap();
    }
}
