"""chromium/windows/prepare.py and build.py, as far as they run without Windows or a tree."""
import os
import sys
import tempfile
import time
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "chromium/windows"))

import build
import prepare


def write(root, files):
    for name, text in files.items():
        (root / name).parent.mkdir(parents=True, exist_ok=True)
        (root / name).write_text(text)


class Temp(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.dir = Path(folder.name)


class Prepare(Temp):
    def test_sync_leaves_the_mtime_of_what_did_not_change(self):
        new, old = self.dir / "new", self.dir / "old"
        write(new, {"same": "a", "sub/changed": "new", "added/deep": "x"})
        write(old, {"same": "a", "sub/changed": "old", "gone": "x", "out/obj": "x", "baa/a.cc": "x"})
        for name in ("same", "sub/changed"):
            os.utime(old / name, (1, 1))
        (old / "sub/changed").chmod(0o400)
        (old / "gone").chmod(0o400)
        os.symlink("nowhere", new / "link")
        os.symlink("nowhere", old / "sub/link")
        self.assertEqual(prepare.sync(new, old, ("out", "baa")), (2, 1))
        self.assertFalse((old / "link").is_symlink(), "a link that leads nowhere is not copied")
        (old / "sub/link").unlink()
        self.assertEqual((old / "same").stat().st_mtime, 1)
        self.assertGreater((old / "sub/changed").stat().st_mtime, 1)
        self.assertEqual(prepare.files(old), {"same", "sub/changed", "added/deep", "out/obj", "baa/a.cc"})

    def test_the_windows_series_is_whole_with_and_without_the_engine_ports_list(self):
        chromium = self.dir / "chromium"
        shared = prepare.MACOS_SHARED
        write(chromium, {f"helium-macos/patches/{shared}": "", "windows/patches/series": "w.patch\n",
                         "windows/patches/w.patch": "", "patches/baa/hook.patch": "",
                         "patches/baa/mac.patch": "", "patches/series": "baa/mac.patch\n"})
        with mock.patch.multiple(prepare, CHROMIUM=chromium, WINDOWS=chromium / "windows"):
            prepare.windows_patches(self.dir / "1")
            self.assertEqual(prepare.series(self.dir / "1/series"), [shared, "w.patch"])
            write(chromium, {"patches/series.windows": "# why\n\nbaa/hook.patch\n"})
            prepare.windows_patches(self.dir / "2")
            self.assertEqual(prepare.series(self.dir / "2/series"), [shared, "w.patch", "baa/hook.patch"])
            self.assertTrue((self.dir / "2/baa/hook.patch").exists())

    def test_this_checkouts_windows_series_names_files_that_exist(self):
        prepare.windows_patches(self.dir / "patches")

    def test_generated_tables_are_not_pruned(self):
        for name in ("third_party/win_build_output/mc/chrome/common/win/MSG00409.bin",
                     "chrome/app/etw_events/MSG00001.bin"):
            self.assertTrue(prepare.KEEP.search(name))
        self.assertFalse(prepare.KEEP.search("third_party/breakpad/symupload.exe"))


class Tree(Temp):
    def test_a_tree_siso_would_start_over_on_is_refused(self):
        self.assertIn("no .siso_fs_state", build.tree_problem(self.dir, "vs", "vs"))
        write(self.dir, {".siso_fs_state": "", ".siso_deps": ""})
        os.utime(self.dir / ".siso_deps", ns=(5_000_000_000, 5_000_000_000))
        self.assertIn("sub-second", build.tree_problem(self.dir, "vs", "vs"))
        os.utime(self.dir / ".siso_deps", ns=(5_000_000_100, 5_000_000_100))
        self.assertIsNone(build.tree_problem(self.dir, "vs", "vs"))
        self.assertIn("Nothing is lost", build.tree_problem(self.dir, "vs 2", "vs"))
        self.assertIsNone(build.tree_problem(self.dir, None, "vs"))


class Args(unittest.TestCase):
    def test_no_argument_is_set_twice(self):
        for mode in ("check", "dev", "release"):
            names = [line.split("=")[0].strip() for line in build.gn_args(mode).splitlines() if line]
            self.assertEqual(len(names), len(set(names)), mode)
        self.assertEqual(build.gn_args("check"), build.gn_args("dev"))
        self.assertIn("is_official_build=true", build.gn_args("release"))


class Check(Temp):
    def test_finds_the_objects_of_baa_and_of_patched_files(self):
        write(self.dir, {
            "toolchain.ninja": "subninja obj/baa/baa.ninja\nsubninja obj/chrome/app.ninja\n",
            "obj/baa/baa.ninja": "build obj/baa/baa/app.obj: cxx ../../baa/app.cc | x || y\n",
            "obj/chrome/app.ninja":
                "build obj/chrome/app/main.obj: cxx ../../chrome/app/main_win.cc || y\n"
                "build obj/chrome/a/hooked.obj: cxx ../../chrome/a/hooked.cc || y\n"
                "build obj/chrome/unit_tests/hooked_unittest.obj: cxx ../../chrome/a/hooked_unittest.cc || y\n"
                "build obj/chrome/a/gen.obj: cxx gen/chrome/a/gen.cc || y\n",
            "obj/gone.ninja": "build obj/baa/gone.obj: cxx ../../baa/gone.cc\n",
            "p.patch": "--- a/chrome/app/main_win.cc\n+++ b/chrome/app/main_win.cc\t2026\n+x\n"
                       "+++ b/chrome/a/hooked.h\n+++ b/chrome/a/mac.cc\n+++ b/chrome/BUILD.gn\n+++ /dev/null\n"
                       "+++ b/chrome/a/hooked_unittest.cc\n"})
        files = build.touched([self.dir / "p.patch"])
        wanted, missing = build.check_targets(build.objects(self.dir), files, {"//chrome:a", "//chrome:app"})
        self.assertEqual(wanted, ["obj/baa/baa/app.obj", "obj/chrome/a/hooked.obj", "obj/chrome/app/main.obj"])
        self.assertEqual(missing, ["chrome/a/hooked_unittest.cc", "chrome/a/mac.cc"])

    def test_batches_fit_a_windows_command_line(self):
        targets = [f"obj/{'x' * 90}/{i}.obj" for i in range(1000)]
        found = list(build.batches(targets))
        self.assertEqual([t for batch in found for t in batch], targets)
        self.assertLess(max(len(" ".join(batch)) for batch in found), 32_000)

    def test_errors_are_grouped_by_file(self):
        errors, outputs = build.failures([
            'FAILED: 1-2 "./obj/baa/baa/app.obj" CXX //baa:baa',
            "../../baa/app.cc(12,3): error: use of undeclared identifier 'NSApp'",
            "../../baa/app.cc(12,3): error: use of undeclared identifier 'NSApp'",
            "../../baa/baa.h:7:1: fatal error: 'x.h' file not found",
            "C:\\Program Files (x86)\\Windows Kits\\10\\um\\a.h(9,1): error: no",
            "lld-link: error: undefined symbol: foo",
            "../../baa/app.cc(14,3): warning: unused",
        ])
        self.assertEqual(outputs, ["obj/baa/baa/app.obj"])
        self.assertEqual(errors["baa/app.cc"], [("12", "use of undeclared identifier 'NSApp'")])
        self.assertEqual(errors["baa/baa.h"], [("7", "'x.h' file not found")])
        self.assertEqual(errors["C:/Program Files (x86)/Windows Kits/10/um/a.h"], [("9", "no")])
        self.assertEqual(errors["lld-link"], [("-", "undefined symbol: foo")])
        self.assertEqual(len(errors), 4)


class Verdict(unittest.TestCase):
    def status(self, code, interrupted, failed=(), steps=(1000, 5000), previous=None, last=False):
        return build.verdict(code, interrupted, failed, steps, previous, last)[0]

    def test_how_a_phase_ends(self):
        self.assertEqual(self.status(0, False), "finished")
        self.assertEqual(self.status(1, False), "failed")
        self.assertEqual(self.status(1, True), "running")
        self.assertEqual(self.status(1, True, failed=["a.obj"]), "failed")
        self.assertEqual(self.status(1, True, last=True), "failed")
        self.assertEqual(self.status(1, True, steps=None), "failed")

    def test_a_phase_has_to_keep_the_last_ones_work(self):
        self.assertEqual(self.status(1, True, previous=6000), "running")
        self.assertEqual(self.status(1, True, previous=5500), "running")
        self.assertEqual(self.status(1, True, previous=5499), "failed")


SISO = """
import signal, sys, time
def stop(*_):
    print('FAILED: 1 "./obj/killed.obj" CXX //x', flush=True)
    print(" 5.0s Build Failure: 30 done, 1 failed, 70 remaining - 6.00/s", flush=True)
    sys.exit(1)
signal.signal(signal.SIGINT, stop)
print("[1/100] CXX a.obj", flush=True)
time.sleep(float(sys.argv[1]))
print(" 1.0s Build Succeeded: 100 steps - 9.00/s", flush=True)
"""


@unittest.skipIf(build.WIN32, "the interrupt is another one there")
class RunSiso(Temp):
    def run_siso(self, sleeps, seconds):
        write(self.dir, {"siso.py": SISO})
        with mock.patch.object(build, "SRC", self.dir), mock.patch("builtins.print"):
            return build.run_siso([sys.executable, self.dir / "siso.py", str(sleeps)], None, seconds,
                                  self.dir / "log")

    def test_a_build_that_ends_by_itself(self):
        code, interrupted, lines, before = self.run_siso(0, 60)
        self.assertEqual((code, interrupted, len(lines)), (0, False, before))

    def test_an_interrupted_build_says_where_it_stopped(self):
        started = time.monotonic()
        code, interrupted, lines, before = self.run_siso(60, 2)
        self.assertLess(time.monotonic() - started, 30)
        self.assertEqual((code, interrupted), (1, True))
        # What the interrupt itself broke is not a failure of the build.
        self.assertEqual(build.failures(lines[:before]), ({}, []))
        self.assertIn("30 done, 1 failed, 70 remaining", lines[-1])


class Compile(Temp):
    """compile_ end to end, siso and gn replaced."""

    def compile(self, results, mode="dev", seconds=1000, last=False):
        src = self.dir / "src"
        write(src, {"build/config/siso/.sisoenv": "SISO_PROJECT=x\n"})
        (src / "out/Default").mkdir(parents=True, exist_ok=True)
        out = self.dir / "output"
        out.unlink(missing_ok=True)
        self.summary = self.dir / "summary"
        with mock.patch.multiple(build, ROOT=self.dir, SRC=src, OUT=src / "out/Default",
                                 REMAINING=self.dir / "remaining.txt", STATS=self.dir / "stats.txt",
                                 run_siso=mock.Mock(side_effect=results)), \
                mock.patch.dict(os.environ, GITHUB_OUTPUT=str(out), GITHUB_STEP_SUMMARY=str(self.summary)), \
                mock.patch("builtins.print"):
            build.compile_(mode, seconds, False, last)
        return out.read_text().split()

    def test_a_chain(self):
        def stopped(done, left):
            return 1, True, [f"9s Build Failure: {done} done, 0 failed, {left} remaining - 1/s"], 0
        self.assertEqual(self.compile([stopped(100, 900)]), ["status=running", "name=phase"])
        self.assertEqual(self.compile([stopped(400, 500)]), ["status=running", "name=phase"])
        self.assertEqual(self.compile([stopped(400, 890)]), ["status=failed", "name=phase"])
        self.assertEqual(self.compile([(0, False, ["ok"], 1)]), ["status=finished", "name=plain"])

    def test_a_failure_is_in_the_summary(self):
        lines = ['FAILED: 1 "./obj/a.obj" CXX //x', "../../a.cc(1,1): error: bad"]
        self.assertEqual(self.compile([(1, False, lines, 2)]), ["status=failed", "name=phase"])
        self.assertIn("**a.cc** (1)\n- 1: `bad`", self.summary.read_text())

    def test_check_goes_on_after_a_batch_with_errors_and_stops_when_the_time_is_up(self):
        lines = ['FAILED: 1 "./obj/baa/a.obj" CXX //baa', "../../baa/a.cc(1,1): error: bad"]
        two = [f"obj/baa/{'x' * 20_000}{i}.obj" for i in range(2)]
        with mock.patch.object(build, "targets_of_check", return_value=two):
            self.assertEqual(self.compile([(1, False, lines, 2), (0, False, [], 0)], "check"),
                             ["status=failed", "name=plain"])
            stopped = 1, True, ["9s Build Failure: 5 done, 0 failed, 7 remaining - 1/s"], 0
            self.assertEqual(self.compile([stopped], "check"), ["status=running", "name=phase"])
        # The second batch counts too.
        self.assertEqual((self.dir / "remaining.txt").read_text(), "8")

    def test_a_check_wants_every_object_it_asked_for(self):
        with mock.patch.object(build, "targets_of_check", return_value=["obj/baa/a.obj", "obj/b.obj"]):
            write(self.dir / "src/out/Default", {"obj/b.obj": ""})
            self.assertEqual(self.compile([(0, False, ["ok"], 1)], "check"), ["status=failed", "name=plain"])
            self.assertIn("1 objects were asked for and are not there (first: obj/baa/a.obj)", self.summary.read_text())
            write(self.dir / "src/out/Default", {"obj/baa/a.obj": ""})
            self.assertEqual(self.compile([(0, False, ["ok"], 1)], "check"), ["status=finished", "name=plain"])

    def test_no_time_left_hands_the_tree_on(self):
        self.assertEqual(self.compile([], seconds=5), ["status=running", "name=phase"])


class Package(Temp):
    def test_takes_what_chromiums_installer_takes(self):
        release = ("# x: %(no)s\n[GENERAL]\nchrome.exe: %(ChromeDir)s\\\nchrome.dll: %(VersionDir)s\\\n"
                   "*.*.*.*.manifest: %(VersionDir)s\\\nchrome_child.dll: %(VersionDir)s\\\n"
                   "locales\\*.pak: %(VersionDir)s\\Locales\n")
        write(self.dir, dict.fromkeys(("chrome.exe", "chrome.dll", "160.0.1.2.manifest", "base.dll",
                                       "locales/en-US.pak", "gen/x.dll", "chrome.dll.lib"), ""))
        files = {"chrome.exe", "chrome.dll", "160.0.1.2.manifest", "locales/en-US.pak"}
        self.assertEqual(build.runtime_files(release, self.dir, False), files)
        self.assertEqual(build.runtime_files(release, self.dir, True), files | {"base.dll"})


if __name__ == "__main__":
    unittest.main()
