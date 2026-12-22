#!/usr/bin/env python3
"""Prepares the Windows engine's Chromium tree: what helium-macos/devutils/shared.sh's
prepare_sources does on a Mac, in the same order, from the same vendored scripts.

  prepare.py tree     ROOT/src becomes this checkout's sources; on a ROOT that holds a tree
                      already, by content, so siso only rebuilds what changed
  prepare.py patches DIR   writes the quilt series Windows applies after chromium/helium's

This file is part of the key that says whether a tree's sources are current (inputs_key): a
change here prepares a tree again. The build itself is build.py, which is not.
"""
import argparse
import concurrent.futures
import filecmp
import hashlib
import os
import re
import shutil
import stat
import subprocess
import sys
import time
from pathlib import Path

WINDOWS = Path(__file__).resolve().parent
CHROMIUM = WINDOWS.parent
HELIUM = CHROMIUM / "helium"
# Siso keys its records by absolute path: every phase has the tree here. If it moves, rename the
# tree artifacts in chromium-win-phase.yml, or a base from the old path is picked.
ROOT = Path(os.environ.get("BAA_WIN_ROOT", "D:/bw"))
SRC = ROOT / "src"
STAMP = ROOT / "sources.txt"

# Of helium-macos's patches, the only one about more than macOS: Chromium without Safe Browsing.
MACOS_SHARED = "ungoogled-chromium/macos/fix-disabling-safebrowsing.patch"

# Generated tables Chromium checks in. The Windows build compares its own against them or links
# them, so the pruner leaves them; on a Mac nothing reads them.
KEEP = re.compile(r"(^|/)win_build_output/|^chrome/app/etw_events/")


def series(path):
    """The patches a series file names; none if the file does not exist."""
    if not path.exists():
        return []
    lines = (line.split("#")[0].strip() for line in path.read_text(encoding="utf-8").splitlines())
    return [line for line in lines if line]


def windows_patches(dest):
    """One quilt directory with everything Windows applies after chromium/helium/patches."""
    # series.windows is the engine port's list. Without it (a branch from before the port) the
    # pipeline still builds Chromium.
    sources = [
        (CHROMIUM / "helium-macos/patches", [MACOS_SHARED]),
        (WINDOWS / "patches", series(WINDOWS / "patches/series")),
        (CHROMIUM / "patches", series(CHROMIUM / "patches/series.windows")),
    ]
    names = []
    for source, patches in sources:
        for name in patches:
            if name in names:
                raise SystemExit(f"two Windows patches are called {name}")
            (dest / name).parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(source / name, dest / name)
            names.append(name)
    (dest / "series").write_text("".join(name + "\n" for name in names), encoding="utf-8")


def inputs_key():
    """One hash over what the sources are made of, //baa left out: it is copied in last."""
    listing = subprocess.run(
        ["git", "ls-tree", "HEAD:chromium", "helium", f"helium-macos/patches/{MACOS_SHARED}",
         "patches", "vendor", "windows/patches", "windows/prepare.py", "windows/resources",
         "windows/revision.txt"],
        cwd=CHROMIUM.parent, check=True, capture_output=True).stdout
    return hashlib.sha256(listing).hexdigest()


def remove(path):
    # Git's object files are read-only, and Windows does not delete a read-only file.
    def writable(function, name, _):
        os.chmod(name, stat.S_IWRITE)
        function(name)
    if path.exists():
        shutil.rmtree(path, onexc=writable)


def files(root, skip=()):
    found = set()
    for folder, folders, names in os.walk(root):
        here = Path(folder).relative_to(root).as_posix()
        prefix = "" if here == "." else here + "/"
        folders[:] = [f for f in folders if prefix + f not in skip]
        found.update(prefix + name for name in names)
    return found


def sync(new, old, skip=()):
    """Makes old's files new's by content. A file that did not change is not touched: siso
    rebuilds what has another mtime than the one it recorded. Returns (written, deleted)."""
    # The sources hold links that Windows cannot resolve (node_modules/.bin). They cannot be
    # read, 7-Zip leaves them out of a tree it packs, and no build step opens one.
    fresh = {name for name in files(new) if os.path.exists(new / name)}
    stale = {name for name in files(old, skip) if os.path.exists(old / name)}

    def differs(name):
        return name not in stale or not filecmp.cmp(new / name, old / name, shallow=False)

    def write(name):
        target = old / name
        target.parent.mkdir(parents=True, exist_ok=True)
        if target.exists():
            target.chmod(stat.S_IWRITE | stat.S_IREAD)
        shutil.copyfile(new / name, target)

    for name in stale - fresh:
        (old / name).chmod(stat.S_IWRITE | stat.S_IREAD)
        (old / name).unlink()
    with concurrent.futures.ThreadPoolExecutor(8) as pool:
        names = sorted(fresh)
        changed = [n for n, d in zip(names, pool.map(differs, names)) if d]
        list(pool.map(write, changed))
    return len(changed), len(stale - fresh)


def child_environment():
    """For everything the two scripts start."""
    os.environ["PYTHONUTF8"] = "1"
    os.environ["DEPOT_TOOLS_WIN_TOOLCHAIN"] = "0"
    if sys.platform == "win32":
        os.environ["PATCH_BIN"] = shutil.which("patch") or ""
        # Git Bash puts its own find, sort and link before Windows', and vcvarsall.bat, gclient.bat
        # and Chromium's build steps mean Windows'.
        os.environ["PATH"] = os.pathsep.join(
            folder for folder in os.environ["PATH"].split(os.pathsep)
            if not re.search(r"\\git\\(usr|mingw64)\\", folder + "\\", re.I))


def util(name, *args):
    subprocess.run([sys.executable, HELIUM / "utils" / name, *args], check=True)


def retry(step, clean=lambda: None):
    for attempt in range(1, 6):
        try:
            return step()
        except (subprocess.CalledProcessError, OSError) as error:
            if attempt == 5:
                raise
            print(f"attempt {attempt} failed ({error}); waiting {attempt} min", flush=True)
            clean()
            time.sleep(attempt * 60)


def prepare(work):
    """Fresh, patched sources in work/src. The steps rewrite files in place, so they only ever
    run on a fresh checkout."""
    src, cache = work / "src", work / "downloads"
    remove(work)
    cache.mkdir(parents=True)
    # clone.py refuses a non-empty src; its depot_tools checkout is reused.
    retry(lambda: util("clone.py", "-o", src, "-p", "win64"), lambda: remove(src))
    for folder, folders, names in os.walk(src):
        if ".git" in folders:
            folders.remove(".git")
            remove(Path(folder) / ".git")
        if ".git" in names:
            (Path(folder) / ".git").unlink()

    # What deps.ini names is in the repository; retrieve checks it against the hash there.
    for archive in (CHROMIUM / "vendor").iterdir():
        shutil.copyfile(archive, cache / archive.name)
    retry(lambda: util("downloads.py", "retrieve", "-i", HELIUM / "deps.ini", "-c", cache))
    util("downloads.py", "unpack", "-i", HELIUM / "deps.ini", "-c", cache, src)

    # The list also names files of other hosts, and the pruner fails on one that is missing.
    listed = (HELIUM / "pruning.list").read_text(encoding="utf-8").splitlines()
    present = [f for f in listed if f and not KEEP.search(f) and os.path.lexists(src / f)]
    (work / "pruning.list").write_text("\n".join(present), encoding="utf-8")
    util("prune_binaries.py", "--keep-build-dependencies", src, work / "pruning.list")

    windows_patches(work / "patches")
    util("patches.py", "apply", src, HELIUM / "patches", work / "patches")
    util("domain_substitution.py", "apply", "-r", HELIUM / "domain_regex.list",
         "-f", HELIUM / "domain_substitution.list", src)
    util("name_substitution.py", "--sub", "-t", src)
    util("i18n_apply.py", "-t", src)
    util("helium_version.py", "--tree", HELIUM, "--platform-tree", WINDOWS, "--chromium-tree", src)

    for resources, listing in ((WINDOWS / "resources", "platform_resources.txt"),
                               (HELIUM / "resources", "helium_resources.txt")):
        util("generate_resources.py", resources / "generate_resources.txt", resources)
        util("replace_resources.py", resources / listing, resources, src)

    # As shared.sh: Helium's credits entry took its licence from an archive baa does not fetch.
    shutil.copyfile(HELIUM / "LICENSE", src / "third_party/helium/LICENSE")
    readme = src / "third_party/helium/README.chromium"
    readme.write_text(re.sub(r"(?m)^License File: .*", "License File: LICENSE",
                             readme.read_text(encoding="utf-8")), encoding="utf-8")


def tree():
    key = inputs_key()
    if SRC.exists() and STAMP.exists() and STAMP.read_text() == key:
        print("the tree's sources are this commit's; only //baa is synced", flush=True)
    else:
        work = ROOT / "new"
        prepare(work)
        if SRC.exists():
            # A tree cut short in here must not pass for either commit's.
            STAMP.unlink(missing_ok=True)
            print("synced: %d files written, %d deleted" % sync(work / "src", SRC, ("out", "baa")))
        else:
            # Windows refuses while a scanner still has a file in there open.
            retry(lambda: (work / "src").rename(SRC))
        STAMP.write_text(key)
        try:
            remove(work)
        except OSError as error:
            print(f"::warning::{work} is not all gone: {error}", flush=True)
    # After name substitution, which must not rewrite baa's own code.
    print("//baa: %d files written, %d deleted" % sync(CHROMIUM / "baa", SRC / "baa"), flush=True)


if __name__ == "__main__":
    child_environment()
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("tree")
    commands.add_parser("patches").add_argument("dir", type=Path)
    args = parser.parse_args()
    if args.command == "tree":
        tree()
    else:
        windows_patches(args.dir)
