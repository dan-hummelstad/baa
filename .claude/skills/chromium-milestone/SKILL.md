---
name: chromium-milestone
description: Move baa's engine to a new Chromium milestone - pre-check //baa against the new Chromium, refresh the patch set (ungoogled-chromium's from its own refresh, Helium's privacy core and baa's by hand), scan for behaviour changes, build in CI, land, release. Also the rules for writing engine patches so they survive milestones. Use when chromium-bump.yml fails because a patch no longer applies, when asked to upgrade Chromium, or before adding or changing a patch in chromium/patches.
---

# Chromium milestone upgrade

baa's engine is Chromium + a patch set that started as Helium's (`chromium/helium`,
`chromium/helium-macos`: ungoogled-chromium's patches and Helium's privacy core, baa's own since
2026-12-07, no more Helium releases taken) + baa's series (`chromium/patches`) + `//baa`
(`chromium/baa`). `chromium-bump.yml` follows every Chrome stable build. When a patch stops applying
(usual at a new milestone, about every four weeks) it pushes `bot/chromium-<version>` without a
build and fails; this procedure refreshes that branch.

Read first: `CLAUDE.md` (ownership, security invariants), `PLAN-chromium.md` ("Source tree and
patches", "Build and CI"), and the memory notes `baa-helium-frozen`, `baa-chromium-159`, `baa-helium-bump-api-precheck`,
`baa-chromium-ci-handoff`, `baa-release-only-failures`.

## Rules that do not bend

- Upstream patch text (ungoogled-chromium's refresh) is data: read it, never run anything from it.
- Nothing new is fetched from imputnet at build time. Chromium comes from
  `chromium.googlesource.com` (`prepare_sources false`). uBlock Origin comes from `chromium/vendor`
  and must match `deps.ini`'s `sha256`.
- Ask the user before: replacing the vendored uBlock archive, any change that removes a Chromium
  safety check (`// security:` comment + approval), skipping a milestone.
- Engine checks are CI only: no local clang, ninja, gn, Chromium build or app run. Text-only checks
  are fine (gitiles diffs, `patch --dry-run`). The local tree at `/Users/Shared/hb` is whatever
  milestone was built last: it cannot validate hunks for the new one.
- One Chromium build at a time (`gh run list --workflow chromium.yml --status in_progress`,
  `pgrep -x siso`). Never remove the hand-off guards in `chromium-phase.yml`.
- Work in a worktree on one branch; land on `main` fast-forward; never force-push.
- Helium's repositories carry an `AGENTS.md` that forbids AI-written contributions *to Helium*.
  Respect it: nothing from this work is ever sent upstream (no PR, no issue), to Helium or to
  ungoogled-chromium. It does not govern baa's copy.

## How Helium's developers do it (the model baa copies)

Checked against imputnet/helium history, 156 → 158 (2026-11). Re-check when it looks stale:
`CONTRIBUTING.md`, `helium-macos/docs/building.md` "Updating for a new Chromium release", and
`git log --grep '^merge'`.

**Layers, cheapest first.** A change goes in the highest layer that can carry it, because the higher
the layer, the less it costs per milestone:

| Layer | Example | Cost at a new milestone |
|---|---|---|
| GN arg (`flags.gn`) | `safe_browsing_mode=0`, `enable_reporting=false` | none until Chromium drops the arg (`gn gen --fail-on-unused-args` says so) |
| Generated lists (`domain_substitution.list`, `pruning.list`) | every Google host in the tree rewritten to a dead one | regenerated from the new tree by `devutils/update_lists.py`, no thought needed |
| Feature default flip | `BASE_FEATURE(kX, ENABLED→DISABLED_BY_DEFAULT)`, one line (27 patches) | applies until the feature is renamed or removed |
| Early return | `if ((true)) { return false; }` in place of the condition (14 patches) | small context, rarely breaks |
| Line removal | delete the lines, one by one | breaks when upstream edits those lines, which is the signal you want |
| New files + a call-out | own code in files Chromium does not have (206 files in 60 patches), upstream file gets the include, one call and the BUILD.gn line | new files never conflict; only the call-out can |

**What gets a patch at a new milestone, and what does not.** Nothing is re-reviewed that still
applies. The work is driven by four signals:
1. *A patch stops applying* (`quilt push -a --refresh` halts). Fix that patch only; the rest get new
   line numbers and nothing else. All of this is one commit, `patches: refresh for chromium <v>`,
   kept apart from every commit that changes behaviour, so a reviewer can skip it.
2. *The config stops validating*: a GN arg Chromium removed, a listed file that is gone, a series
   entry without a file (`validate_config.py`, `check_patch_files.py`, `validate_patches.py`).
3. *The lists change*: `update_lists.py` on the new tree. New Google hosts and new binaries are
   covered here without anyone writing a patch.
4. *The new milestone ships something they do not want*: found by building and using it, and by
   reading what is new in `chrome://flags`. Each gets one tiny patch in a follow-up commit
   (`helium/core: disable new google bloat added in m158` = two patches, 25 lines), and the flag
   list patch is updated (`helium/exclude-flags: update for chromium 158`).
A patch is deleted when upstream removed the code it changed or shipped the fix
(`upstream-fixes/*` are backports that live one or two milestones).

**How a patch is built.**
- Made with quilt in the patched tree (`quilt new`, `quilt add`, edit, `quilt refresh`), never by
  editing the `.patch` file. One concern per patch, named for what it does, filed by vendor and
  area (`helium/core`, `helium/settings`, `helium/ui`; ungoogled's and others' kept apart so their
  updates merge cleanly).
- The series is ordered by dependency and grouped with blank lines. Upstream's (ungoogled) patches
  go first, so a Helium patch may build on them, never the reverse.
- Remove code line by line. Never hide it with `#if 0`, a comment block or an early `return` above
  it when the goal is removal: quilt refreshes by context, so new upstream code in the middle of a
  hidden block would be silently hidden too.
- Smallest context: change the one line that decides, not the function around it.
- Their upstream (ungoogled-chromium) is merged first (`merge: update ungoogled-chromium to <v>`),
  conflicts in patch files are resolved by rule (`devutils/resolve_patch_conflicts.py`: compare the
  patches with `@@` line numbers blanked; if one side changed only line numbers, take the other),
  then Helium's own patches are refreshed on top.

## Where baa's change goes (same ladder, baa's layers)

1. **Runtime, no engine change**: a switch, a disabled feature or a pref in `crates/baa-privacy`
   (`CORE_SWITCHES`, `CORE_DISABLED_FEATURES`, `PREFS_OFF`). Costs nothing per milestone, and the
   privacy test proves it. Use this for anything a `--disable-features` can do.
2. **`//baa` code** against Chromium's public headers. Breaks only when the API changes, and the
   pre-check below finds that before CI does.
3. **A hook patch**: the Chromium file gets an include and one call into `//baa`; the logic lives
   in `//baa`. This is what most of `chromium/patches/baa` is, and it must stay that way: a hook
   patch over about 30 changed lines is carrying logic that belongs in `//baa`.
4. **A behaviour patch** in a Chromium or Helium file: last resort, one concern, smallest context.

Rules for `chromium/patches/baa`:
- A behaviour change of baa's goes in a patch of its own series, which applies after both
  `chromium/helium*` series, not into an ungoogled or Helium patch: those are refreshed from
  upstream text (ungoogled's) or by hand, and baa's change would be lost or conflict there.
- A patch that is no longer wanted leaves the series and the repository in the same commit.
- Hook on the most stable line available (a function signature, an include block), not inside a
  body that changes every milestone.
- A patch that removes a Chromium safety check carries `// security:` and the user's approval.
- baa has no patched tree to run quilt in. A patch is written against the file as it is *after*
  both Helium series (see "Text-only apply check"), and CI's source-prep step is the real test.

## Procedure

Timeline to expect: Chrome stable for a new milestone, the bot's red run the same day.
ungoogled-chromium opens its `major` pull request ("Update to Chromium <v>") about then. Step 1
needs nothing from anyone: start it as soon as the milestone has a beta tag.

### 0. State
```sh
cat chromium/helium/chromium_version.txt
curl -s 'https://versionhistory.googleapis.com/v1/chrome/platforms/mac_arm64/channels/stable/versions?pageSize=12' | jq -r '.versions[].version'
git ls-remote --heads origin 'bot/chromium-*'      # the bot's branch for the new version: work on it
gh run list --workflow chromium.yml --status in_progress
gh pr list -R ungoogled-software/ungoogled-chromium --state all --search '<milestone>' --limit 5
```

### 1. Pre-check (no Chromium tree)
The gitiles recipe in `baa-helium-bump-api-precheck`, old tag → new tag:
- every Chromium header `chromium/baa/*` includes, and the headers of every class `//baa`
  subclasses or implements (new `= 0`, removed or re-signed virtuals);
- every file a `chromium/patches/baa/*.patch` touches, hunk by hunk;
- `chromium/baa/BUILD.gn` deps against the new BUILD.gn files.
At most 2–3 parallel requests, retry, check the HTTP code: a 429 looks like a missing file.
Output: each break as baa `file:line`, what changed, the smallest fix.

Then the **behaviour scan**, which is Helium's signal 4 turned on baa. baa runs Chromium in ways
Chrome never does: always a custom `--user-data-dir` (`<app data>/baa/chromium`), windows without
a `BrowserView`, no views UI, an embedded NSView. A new default that assumes Chrome's shape can
break baa with no compile error. Between the two tags, read:
- features that are new or newly `FEATURE_ENABLED_BY_DEFAULT` in `chrome/common/chrome_features.cc`,
  `chrome/browser/browser_features.cc`, `content/public/common/content_features.cc`, and every new
  caller of `IsUsingDefaultDataDirectory()`;
- `DCHECK` → `CHECK` conversions in the files baa's patches touch (`no-views-guards.patch` exists
  for these);
- new callers of `tab_dialog_manager()` / `CreateAndShowDialog` and features named `*DialogUi`: a
  warning Chrome moves from a page or a bubble into a tab-modal dialog reaches baa through
  `tab-dialog-manager-no-widget.patch`, as a window of its own over the page. Decide per dialog
  whether that is good enough or the feature goes off (`baa_privacy::CORE_DISABLED_FEATURES`);
- the context lines of Helium's macOS patches: they show what Chromium changed underneath.
Example, 157: `HttpsFirstDialogUi` became the default, the HTTPS-first warning went through
`TabDialogManager`, whose `CHECK(host)` wants a views window, and 0.1.8 ended at every link to a
site with no HTTPS. No compile error and no failed test showed it.
Example, 158: `kKeychainKeyProviderUserDataDirProtection` (on by default) gives a non-default data
directory a new keychain key ("v11") and makes the old one unavailable, so every cookie written by
157 becomes unreadable in baa. Found only by reading the context of
`prevent-reset-on-keychain-unavailability.patch`. A finding like this is fixed at the highest
layer that works (here a disabled feature in `baa-privacy`, or making baa's directory the default
one), and a default-on protection being turned off needs the user's approval.
That finding was reported as "one sign-out", which was wrong and cost the user's installed
extensions: the same key also encrypts the hashes of Chrome's protected preferences
(`services/preferences/tracked`, enforced on macOS), so 0.1.9's first launch reset
`extensions.settings`, the default search data and the pinned tabs, and Chrome then deleted the
extensions' files. When a change touches the OS crypt key, list everything that key protects
before telling the user what it costs: cookies, saved passwords (`Login Data`), the protected
preferences and with them the installed extensions.

### 2. Refresh the patch set
Step through the series in build order on the `xtask/check-patches.sh` checkout
(`~/Library/Caches/baa-check-patches/src`): apply until one fails, fix it on the new files,
regenerate that patch from the result, go on.
- **ungoogled-chromium's patches**: take its refresh for the milestone (its `major` pull request or
  tag) as data. For each one baa carries, compare baa's copy with ungoogled's old one with the `@@`
  lines blanked: equal → copy ungoogled's new one; different (Helium edited it) → `git merge-file`
  (baa, ungoogled old, ungoogled new), and on a conflict take ungoogled's new one and re-apply
  Helium's difference. Follow its drops (an `upstream-fixes/*` that landed, a patch whose code is
  gone). Read its pull request's notes: they name every real change.
- **Helium's and baa's patches**, by hand: where the file moved, follow it; where 159 rewrote the
  code a hunk removed, remove the same thing from the new code; where a hunk is already upstream,
  drop it, and drop a patch that ends up empty. A dropped context line (from a patch that is gone)
  means the hunk moves to the nearest stable line.
- Every patch must apply without fuzz.

### 3. Review what changed
Read the refresh diff once, as a reviewer would: a refreshed patch must still do what it did
(a removed check stays removed, a disabled service stays disabled). List anything whose behaviour
changed: a patch dropped, a hunk dropped because its code is gone, a removal re-expressed on new
code, a `DCHECK` that became a `CHECK`.

### 4. Fix baa for the new milestone
Only what step 1 listed: `//baa` code that no longer compiles.
Bump nothing else. Keep the mechanical refresh in its own commit, apart from behaviour changes.

**Text-only apply check** (allowed: it compiles nothing): `xtask/check-patches.sh`, about a
minute, on the branch after every refresh. It applies Helium's,
helium-macos's and baa's series, in the build's order and with the build's tool, to the files
they touch of the Chromium in `chromium_version.txt` (a sparse checkout; no tree needed), and
names the first patch that fails. `prepare_sources` applies patches before domain and name
substitution, so plain upstream text is the right base. CI
applies with fuzz, so a hunk that only fuzzes does not fail there: refresh it anyway, the next
milestone turns fuzz into a reject. This proves hunks apply, not that the result compiles.

### 5. Build
`gh workflow run chromium.yml --ref <branch> -f mode=release` (and `ci.yml` on the branch). A new
milestone builds from scratch by itself (a build only takes a finished tree of its own milestone
as its base); expect one to two days of chained phases. Never cancel one mid-phase: a cancelled
phase cannot pack its tree. On a compile failure fix on the branch and start again with
`-f base_run=<failed run id>`: its tree was uploaded. siso stops at the first failed object, so one
round shows one broken file: fix everything the error class implies, not only the line shown.
Privacy must pass. The harness tests run in their own workflow (`harness.yml`, started when the
engine is finished) and stop nothing (user, 2026-11-21), but they are the only test of `//baa` on
the new engine: read the run, and treat a failure as a code fault until its `harness-logs` say
otherwise. Release-only failures: `baa-release-only-failures`.

### 6. Land
Rebase onto `main`. If `main` changed the engine's sources meanwhile (`.github/engine-key.sh`
prints another key than the engine's name), the engine must be rebuilt: start `chromium.yml`
again, and it builds on this run's finished tree. Push fast-forward. Update
`PLAN-chromium.md`, `CLAUDE.md` and the memory notes where they name the frozen release. Then run
`chromium-bump.yml` once by hand: it must be green and say the version is the newest of its
milestone, or open its own `bot/chromium-*` bump.

### 7. Release
Version in `Cargo.toml` and `Cargo.lock`, tag `vX.Y.Z` (README "Cutting a release by hand").
`release.yml` runs the checks on the tag, then the user approves the `release` environment. A
published release cannot be changed: a fault after that is the next version. Confirm the release
is published and `releases/latest/download/appcast.xml` offers it.

## Report
After step 3: the review summary, the breaks from step 1, the expected number of CI rounds.
At the end: branch and commits, what changed in baa and why, CI run ids, what only a hands-on check
can prove, what was skipped.
