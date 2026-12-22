#!/usr/bin/env python3
"""Builds the Windows engine from the tree prepare.py makes. chromium-win-phase.yml runs these
in order, each phase on a fresh runner.

  build.py setup               the runner: disk, python3, the Windows SDK
  build.py verify [--new-chain]   the unpacked tree can be gone on from
  build.py compile MODE        gn gen (--first), then siso, up to --seconds; says how it ended
                               in $GITHUB_OUTPUT: status, and the name its tree goes under
  build.py package MODE DIR    the engine: chrome.exe and what it runs on, flat, and engine.json
"""
import argparse
import collections
import hashlib
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import threading
import time
from pathlib import Path

from prepare import CHROMIUM, HELIUM, ROOT, SRC, WINDOWS, child_environment, series, windows_patches

OUT = SRC / "out/Default"
TOOLCHAIN = ROOT / "toolchain.txt"
REMAINING = ROOT / "remaining.txt"
STATS = ROOT / "stats.txt"
WIN32 = sys.platform == "win32"

# What Chromium 160 asks for (build/vs_toolchain.py SDK_VERSION, base/win/windows_version.cc);
# no hosted image has it. From developer.microsoft.com's Windows SDK page, 10.0.28000.2270. The
# installer checks every package it downloads against its own manifest.
SDK = "10.0.28000.0"
SDK_URL = ("https://download.microsoft.com/download/78b533c3-6724-4e28-a984-b9fa93265781/"
           "KIT_BUNDLE_WINDOWSSDK_MEDIACREATION/winsdksetup.exe")
SDK_SHA256 = "e9f1bde566381355e594e2f90daf4f714eb5c7ef2c45c501ce236afe2abea300"
SDK_FEATURES = ["OptionId.DesktopCPPx64", "OptionId.DesktopCPPx86", "OptionId.UWPCPP",
                "OptionId.WindowsDesktopDebuggers", "OptionId.SigningTools"]
KITS = Path("C:/Program Files (x86)/Windows Kits/10")
VSWHERE = Path("C:/Program Files (x86)/Microsoft Visual Studio/Installer/vswhere.exe")

# Sources (25 GB), build output (up to 30), the archive of both (up to 25), and a second set of
# sources while a base tree is synced.
FREE_GB = 110
# How long siso gets to write its state after the interrupt.
GRACE = 7 * 60
# Windows takes 32,767 characters of command line.
BATCH = 24_000


def fail(message):
    print(f"::error::{message}", flush=True)
    raise SystemExit(1)


def output(**values):
    with open(os.environ.get("GITHUB_OUTPUT", os.devnull), "a", encoding="utf-8") as file:
        file.writelines(f"{name}={value}\n" for name, value in values.items())


def summary(text):
    print(text, flush=True)
    with open(os.environ.get("GITHUB_STEP_SUMMARY", os.devnull), "a", encoding="utf-8") as file:
        file.write(text + "\n")


# ---- setup and verify

def toolchain():
    """The compiler headers and SDK the build output refers to by path."""
    found = subprocess.run([VSWHERE, "-latest", "-products", "*", "-property", "installationPath"],
                           check=True, capture_output=True, text=True).stdout.strip()
    version = Path(found, "VC/Auxiliary/Build/Microsoft.VCToolsVersion.default.txt")
    return f"{found} toolset {version.read_text().strip()}, SDK {SDK}"


def install_sdk():
    wanted = [KITS / "Include" / SDK / "um/Windows.h", KITS / "Debuggers/x64/dbghelp.dll"]
    if all(file.exists() for file in wanted):
        return
    installer = Path(os.environ["RUNNER_TEMP"], "winsdksetup.exe")
    for attempt in range(1, 4):
        subprocess.run(["curl", "-fsSL", "--proto", "=https", "--proto-redir", "=https",
                        "--retry", "5", "-o", installer, SDK_URL], check=True)
        if hashlib.sha256(installer.read_bytes()).hexdigest() != SDK_SHA256:
            fail(f"{SDK_URL} is not the file that was pinned")
        code = subprocess.run([installer, "/features", *SDK_FEATURES, "/quiet", "/norestart",
                               "/ceip", "off"], check=False).returncode
        # 3010: installed, wants a restart.
        if code in (0, 3010) and all(file.exists() for file in wanted):
            return
        print(f"SDK installer: exit {code}, attempt {attempt}", flush=True)
        time.sleep(60)
    fail(f"the Windows SDK {SDK} did not install")


def setup():
    drive = Path(ROOT.anchor)
    if not drive.exists():
        fail(f"this runner has no {drive}: the tree needs {FREE_GB} GB free there")
    free = shutil.disk_usage(drive).free >> 30
    if free < FREE_GB:
        fail(f"{free} GB free on {drive}, the build needs {FREE_GB}")
    ROOT.mkdir(exist_ok=True)
    # Chromium's scripts run "python3" by name (use-system-python3.patch).
    python3 = Path(sys.executable).with_name("python3.exe")
    if not python3.exists():
        shutil.copyfile(sys.executable, python3)
    install_sdk()
    print(f"{free} GB free on {drive}; {toolchain()}", flush=True)


def tree_problem(out, now, recorded):
    """Why siso would start over on this tree, or None. now is None in a chain's first phase,
    which runs gn again and may move to another toolchain."""
    if not (out / ".siso_fs_state").exists():
        return "the tree has no .siso_fs_state; the build would start over"
    if (out / ".siso_deps").stat().st_mtime_ns % 1_000_000_000 == 0:
        return "mtimes lost their sub-second part; siso would rebuild everything"
    if now is not None and now != recorded:
        return (f"the tree was built with {recorded}, this runner has {now}. Nothing is lost: "
                "re-run the failed job until it gets the other image, or start a run with this "
                "one as its base, which rebuilds what the toolchain changed")
    return None


def verify(new_chain):
    if new_chain:
        REMAINING.unlink(missing_ok=True)
        STATS.unlink(missing_ok=True)
        if not (OUT / ".siso_fs_state").exists():
            print("the base has sources and nothing compiled", flush=True)
            return
    recorded = TOOLCHAIN.read_text() if TOOLCHAIN.exists() else ""
    problem = tree_problem(OUT, None if new_chain else toolchain(), recorded)
    if problem:
        fail(problem)


# ---- gen

def gn_args(mode):
    args = (HELIUM / "flags.gn").read_text(encoding="utf-8").splitlines()
    args += (WINDOWS / "flags.windows.gn").read_text(encoding="utf-8").splitlines()
    args += ["blink_symbol_level=0", "v8_symbol_level=0"]
    if mode == "release":
        args = [a for a in args if not a.startswith("chrome_pgo_phase")]
        args += ["is_official_build=true", "chrome_pgo_phase=2"]
    else:
        # Precompiled headers: as in shared.sh, this clang rejects them in a component build.
        args += ["is_component_build=true", "enable_precompiled_headers=false"]
    return "\n".join(args) + "\n"


def gen(mode):
    OUT.mkdir(parents=True, exist_ok=True)
    (OUT / "args.gn").write_text(gn_args(mode), encoding="utf-8")
    subprocess.run([sys.executable, SRC / "build/config/siso/configure_siso.py",
                    "--rbe_instance=projects/rbe-chrome-untrusted/instances/default_instance",
                    "--reapi_address=", "--reapi_instance=", "--reapi_backend_config_path="],
                   check=True)
    result = subprocess.run([SRC / "buildtools/win/gn.exe", "gen", "out/Default",
                             "--fail-on-unused-args"], cwd=SRC, check=False,
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
                            encoding="utf-8", errors="replace")
    print(result.stdout, flush=True)
    if result.returncode:
        summary(f"### gn gen failed\n```\n{result.stdout[-4000:]}\n```")
        print("::error::gn gen failed", flush=True)
        return False
    TOOLCHAIN.write_text(toolchain())
    return True


# ---- compile

def touched(patches):
    """The files a set of patches adds or changes."""
    found = set()
    for patch in patches:
        text = patch.read_text(encoding="utf-8", errors="replace")
        found.update(re.findall(r"^\+\+\+ b/([^\t\n]+)", text, re.M))
    return found


def objects(out):
    """source path -> objects, for what the target toolchain compiles."""
    found = {}
    rule = re.compile(r"^build (obj/\S+\.obj): \w+ \.\./\.\./(\S+)", re.M)
    # Not every file under obj/: gn leaves those of targets that are gone.
    named = re.findall(r"^subninja (\S+)", (out / "toolchain.ninja").read_text(encoding="utf-8"), re.M)
    for ninja in named:
        for obj, source in rule.findall((out / ninja).read_text(encoding="utf-8")):
            found.setdefault(source, []).append(obj)
    return found


def chrome_labels():
    """The targets chrome is built from. A patch also changes files of unit tests and of
    features the patch set turns off, which no build of the browser compiles."""
    listing = subprocess.run([SRC / "buildtools/win/gn.exe", "desc", "out/Default", "//chrome:chrome",
                              "deps", "--all"], cwd=SRC, check=True, capture_output=True, text=True)
    return set(listing.stdout.split())


def label(obj):
    """obj/<the BUILD.gn's folder>/<target>/<file>.obj -> //<folder>:<target>."""
    parts = obj.split("/")
    return f"//{'/'.join(parts[1:-2])}:{parts[-2]}"


def check_targets(built, files, linked):
    """The objects of //baa and those the files have in the targets `linked`, and the C++ files
    Windows does not compile. A header stands for the source beside it."""
    wanted, missing = [], []
    for source, objs in built.items():
        if source.startswith("baa/"):
            wanted += objs
    for file in sorted(files):
        stem, suffix = os.path.splitext(file)
        if suffix not in (".cc", ".cpp", ".c", ".h"):
            continue
        sources = [stem + s for s in (".cc", ".cpp", ".c")] if suffix == ".h" else [file]
        objs = [o for s in sources for o in built.get(s, []) if label(o) in linked]
        wanted += objs
        if not objs:
            missing.append(file)
    return sorted(set(wanted)), missing


def batches(targets):
    batch, length = [], 0
    for target in targets:
        if batch and length + len(target) + 1 > BATCH:
            yield batch
            batch, length = [], 0
        batch.append(target)
        length += len(target) + 1
    if batch:
        yield batch


def run_siso(command, env, seconds, log):
    """Runs siso for so long, its output here and in log. Returns its exit code, whether it was
    interrupted, its output, and how much of that came before the interrupt."""
    # A group of its own, so the interrupt reaches siso and not this script.
    group = {"creationflags": subprocess.CREATE_NEW_PROCESS_GROUP} if WIN32 else {"start_new_session": True}
    lines = []
    process = subprocess.Popen(command, cwd=SRC, env=env, stdout=subprocess.PIPE,
                               stderr=subprocess.STDOUT, **group)

    def tee():
        with open(log, "ab") as file, process.stdout:
            for line in process.stdout:
                file.write(line)
                lines.append(line.decode("utf-8", "replace").rstrip())
                print(lines[-1], flush=True)

    reader = threading.Thread(target=tee, daemon=True)
    reader.start()
    try:
        code = process.wait(seconds)
        reader.join(60)
        return code, False, lines, len(lines)
    except subprocess.TimeoutExpired:
        before = len(lines)
    # Once: siso saves its state on the first interrupt and quits without saving on a second.
    process.send_signal(signal.CTRL_BREAK_EVENT if WIN32 else signal.SIGINT)
    try:
        code = process.wait(GRACE)
    except subprocess.TimeoutExpired:
        print("::warning::siso did not stop on the interrupt and is killed", flush=True)
        if WIN32:
            subprocess.run(["taskkill", "/T", "/F", "/PID", str(process.pid)], check=False)
        else:
            process.kill()
        code = process.wait()
    reader.join(60)
    return code, True, lines, before


FAILED = re.compile(r'^FAILED: \S+ "([^"]+)"')
ERROR = re.compile(r"^(\S.*?)(?:\((\d+)(?:,\d+)?\)|:(\d+):\d+)?: (?:fatal )?error: (.*)")
SUMMARY = re.compile(r"(\d+) done, (\d+) failed, (\d+) remaining")


def verdict(code, interrupted, failed, steps, previous, last):
    """How a phase ended: (status, why, the steps left for the next phase to compare with).
    steps is siso's last (done, remaining); previous what the phase before left."""
    if code == 0:
        return "finished", "", None
    if failed or not interrupted:
        return "failed", "", None
    if last:
        return "failed", "gave up: this was the last phase", None
    if steps is None:
        return "failed", "siso printed no step summary, so it did not save its state", None
    done, remaining = steps
    # A phase that kept the last one's work ends with far fewer steps left. Without this, a lost
    # hand-off only shows as a chain that never ends.
    if previous is not None and remaining > previous - done // 2:
        return ("failed", f"no progress kept: {remaining} steps left after {done} done; the last "
                f"phase left {previous}", None)
    return "running", f"{remaining} steps left after {done} done", remaining


def failures(lines):
    """(errors by file: [(line, message)], the outputs of the steps that failed)."""
    errors, outputs = {}, {}
    for line in lines:
        if match := FAILED.match(line):
            outputs[match[1].removeprefix("./")] = True
        elif match := ERROR.match(line):
            found = errors.setdefault(match[1].replace("\\", "/").removeprefix("../../"), [])
            entry = (match[2] or match[3] or "-", match[4])
            if entry not in found:
                found.append(entry)
    return errors, list(outputs)


def explained(log):
    """How often siso gave each reason for running a step."""
    if not log.exists():
        return []
    reasons = collections.Counter()
    with log.open(encoding="utf-8", errors="replace") as file:
        for line in file:
            reasons[re.sub(r"^(output|deps for) \S+", r"\1 _", re.sub(r" for \S+$|(?<=input) .*", "", line.strip()))] += 1
    return [f"{count:7} {reason[:200]}" for reason, count in reasons.most_common(10)]


def report(errors, outputs, lines):
    text = [f"### {len(outputs)} steps failed, errors in {len(errors)} files", ""]
    for file, found in sorted(errors.items(), key=lambda item: (not item[0].startswith("baa/"), item[0])):
        text.append(f"**{file}** ({len(found)})")
        text += [f"- {line}: `{message}`" for line, message in found[:8]]
        text += [f"- and {len(found) - 8} more"] if len(found) > 8 else []
        text.append("")
    first = next((i for i, line in enumerate(lines) if FAILED.match(line)), None)
    if first is not None and not errors:
        text += ["```", *(line[:500] for line in lines[first:first + 40]), "```"]
    text.append("<details><summary>failed outputs</summary>\n")
    text += [f"- `{name}`" for name in outputs[:300]]
    text.append("</details>")
    # GitHub drops a step summary over 1 MiB whole.
    summary("\n".join(text)[:900_000])


def targets_of_check():
    windows_patches(ROOT / "patches")
    patches = [ROOT / "patches" / p for p in series(ROOT / "patches/series")]
    patches += [HELIUM / "patches" / p for p in series(HELIUM / "patches/series")]
    wanted, missing = check_targets(objects(OUT), touched(patches), chrome_labels())
    summary(f"check: {len(wanted)} objects, {sum(o.startswith('obj/baa/') for o in wanted)} of "
            f"them //baa's own. {len(missing)} patched C++ files have none in chrome on Windows.")
    print("\n".join(["not compiled on Windows:", *missing]), flush=True)
    if not wanted:
        fail("nothing to check: no object of //baa or of a patched file in the ninja files")
    return wanted


def run_batches(targets, keep_going, seconds):
    """Builds the targets, as many siso runs as the command line needs. Returns the first bad exit
    code, whether time ran out, siso's output up to then, and (steps done, steps left)."""
    siso = [SRC / "third_party/siso/cipd/siso.exe", "ninja", "-offline", "-k", keep_going,
            "-C", "out/Default"]
    env = os.environ | dict(line.split("=", 1) for line in
                            (SRC / "build/config/siso/.sisoenv").read_text().splitlines() if "=" in line)
    end = time.monotonic() + seconds
    code, seen, waiting = 0, [], len(targets)
    for batch in batches(targets):
        left = end - time.monotonic()
        # Siso needs most of a minute to load the build before an interrupt finds it working.
        if left < 60:
            return code or 1, True, seen, (0, waiting)
        waiting -= len(batch)
        result, interrupted, lines, before = run_siso([*siso, *batch], env, left, ROOT / "build.log")
        seen += lines[:before]
        code = code or result
        if interrupted and result:
            numbers = [match for line in lines if (match := SUMMARY.search(line))]
            steps = (int(numbers[-1][1]), int(numbers[-1][3]) + waiting) if numbers else None
            return code, True, seen, steps
    return code, False, seen, None


def compile_(mode, seconds, first, last):
    if first and not gen(mode):
        # The sources took most of an hour: they are kept, and the next run goes on from them.
        output(status="failed", name="plain" if mode == "check" else "phase")
        return
    if seconds < 60:
        # The sources took the phase. The next one has all of its time for siso.
        output(status="running", name="phase")
        return
    targets = targets_of_check() if mode == "check" else ["chrome"]
    started = time.monotonic()
    # All the errors at once, except in a release, which nobody starts to find errors.
    code, interrupted, seen, steps = run_batches(targets, "1" if mode == "release" else "0", seconds)

    errors, outputs = failures(seen)
    # siso ended run 51176696429 with "0 remaining" and none of //baa's objects compiled.
    absent = [] if mode != "check" or interrupted else [
        t for t in targets if t not in outputs and not (OUT / t).exists()]
    outputs += absent
    previous = int(REMAINING.read_text()) if REMAINING.exists() else None
    status, why, remaining = verdict(code or bool(absent), interrupted, outputs, steps, previous, last)
    if absent:
        why = f"{len(absent)} objects were asked for and are not there (first: {absent[0]})"
    # The plain name is what the next run picks by itself: a finished tree, and for check one with
    # errors too. First of all, so that nothing below can lose it.
    done = status == "finished" or (mode == "check" and status == "failed")
    output(status=status, name="plain" if done else "phase")
    if remaining is not None:
        REMAINING.write_text(str(remaining))
    with STATS.open("a") as file:
        file.write(f"phase {os.environ.get('BAA_PHASE', '?')}: {status}, "
                   f"{int(time.monotonic() - started) // 60} min of siso. {why}\n")
    if status != "running":
        # siso's reasons for running a step: a resumed build should not be all "changed".
        print("\n".join(explained(OUT / "siso_explain")), flush=True)
    summary(f"### {mode}: {status}\n{why}\n```\n{STATS.read_text()}```")
    if status == "failed":
        report(errors, outputs, seen)
        print(f"::error::{why or f'{len(outputs)} steps failed, see the end of this log'}", flush=True)


# ---- package

# What the engine cannot start without. The rest of chrome.release is taken when it was built.
REQUIRED = ["chrome.exe", "chrome.dll", "chrome_elf.dll", "resources.pak", "chrome_100_percent.pak",
            "icudtl.dat", "v8_context_snapshot.bin", "locales/en-US.pak"]


def runtime_files(release, out, component):
    """The files of Chromium's own installer list that are in out, by path relative to it."""
    patterns = re.findall(r"^([^#\[\n][^:\n]*): %\(", release, re.M)
    found = {file.relative_to(out).as_posix() for pattern in patterns
             for file in out.glob(pattern.replace("\\", "/")) if file.is_file()}
    if component:
        found |= {file.name for file in out.glob("*.dll")}
    return found


def package(mode, dest):
    release = (SRC / "chrome/installer/mini_installer/chrome.release").read_text(encoding="utf-8")
    files = runtime_files(release, OUT, mode != "release")
    lower = {file.lower() for file in files}
    if missing := [file for file in REQUIRED if file.lower() not in lower]:
        fail(f"the build has no {', '.join(missing)}")
    for file in sorted(files):
        (dest / file).parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(OUT / file, dest / file)
    abi = re.search(r"^#define BAA_ABI_VERSION (\S+)", (CHROMIUM / "baa/baa.h").read_text(encoding="utf-8"), re.M)
    # The keys are the macOS engine's.
    engine = {"tree": os.environ["BAA_ENGINE_KEY"], "commit": os.environ["GITHUB_SHA"],
              "chromium": (HELIUM / "chromium_version.txt").read_text().strip(), "abi": abi[1]}
    (dest / "engine.json").write_text(json.dumps(engine, indent=2) + "\n", encoding="utf-8")
    size = sum((dest / file).stat().st_size for file in files) >> 20
    summary(f"engine: {len(files)} files, {size} MB, {json.dumps(engine)}")


def main():
    child_environment()
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("setup")
    commands.add_parser("verify").add_argument("--new-chain", action="store_true")
    modes = {"choices": ["check", "dev", "release"]}
    step = commands.add_parser("compile")
    step.add_argument("mode", **modes)
    step.add_argument("--seconds", type=int, required=True)
    step.add_argument("--first", action="store_true")
    step.add_argument("--last", action="store_true")
    step = commands.add_parser("package")
    step.add_argument("mode", **modes)
    step.add_argument("dir", type=Path)
    args = parser.parse_args()
    if args.command == "setup":
        setup()
    elif args.command == "verify":
        verify(args.new_chain)
    elif args.command == "compile":
        compile_(args.mode, args.seconds, args.first, args.last)
    else:
        package(args.mode, args.dir)


if __name__ == "__main__":
    main()
