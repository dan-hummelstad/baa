---
name: chromium-milestone
description: What a new Chromium milestone needs beyond a patch refresh - pre-check //baa against the new headers, scan for behaviour changes that break baa without a compile error, review the refresh, build, land, release. Also the rules for writing engine patches so they survive milestones. Use when Chrome stable (or beta) reaches a new milestone, when asked to upgrade Chromium, or before adding or changing a patch in chromium/patches. For a red chromium-bump.yml or patches that no longer apply, start with chromium-patches.
---

# Chromium milestone upgrade

A milestone is the first number of the version; Chrome has a new one about every four weeks.
`chromium-bump.yml` puts it on `bot/chromium-<version>` and builds it like any other Chrome build.
Usually some patches no longer apply: `chromium-patches` (the skill beside this one) refreshes them
and hands the branch back. This one is the rest: what the patch check and the compiler cannot tell.

When every patch applies, the bot builds and lands a milestone without anyone reading it. The scan in
step 1 is then still worth doing: start it when the milestone goes to beta.

Read first: `CLAUDE.md` (ownership, security invariants), `PLAN-chromium.md` ("Source tree and
patches", "Build and CI"), and the memory notes `baa-chromium-159` and
`baa-chromium-ci-handoff`.

## Rules that do not bend

Those of `chromium-patches`, and:
- Ask the user before skipping a milestone, and before turning off a protection that Chromium has on
  by default.
- Engine checks run locally where they save a CI round (user, 2026-12-23), cheapest first:
  `chromium-patches`, step 5. `ci.sh`, the app and GUI checks are still not run by agents.
- Helium's repositories carry an `AGENTS.md` that forbids AI-written contributions *to Helium*.
  Respect it. It does not govern baa's copy.

## How Helium's developers do it (the model baa copies)

Checked against imputnet/helium history, 156 → 158 (2026-11). This is a record of how they
work, not a source to go back to: baa takes nothing from Helium now.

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
- A patch is written against the file as it is *after* both `chromium/helium*` series, before domain
  and name substitution. `xtask/refresh-patches.sh` keeps such a tree; `xtask/check-patches.sh`
  proves that the patch applies, not that the result compiles.

## Procedure

Step 1 needs nothing from anyone: start it as soon as the milestone has a beta tag.

### 0. State
```sh
cat chromium/helium/chromium_version.txt
curl -s 'https://versionhistory.googleapis.com/v1/chrome/platforms/mac_arm64/channels/stable/versions?pageSize=12' | jq -r '.versions[].version'
git ls-remote --heads origin 'bot/chromium-*'      # the bot's branch for the new version: work on it
gh run list --workflow chromium.yml -L 5
```

### 1. Pre-check (no Chromium tree)
In the clone with the old and the new tag that `chromium-patches` step 3b makes, `git diff old new`:
- every Chromium header `chromium/baa/*` includes, and the headers of every class `//baa`
  subclasses or implements (the commands are in its step 4);
- every file a `chromium/patches/baa/*.patch` touches: not only whether the hunk still applies, but
  whether its call site still means the same;
- `chromium/baa/BUILD.gn` deps against the new BUILD.gn files.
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
- the context lines of the macOS patches (`chromium/helium-macos/patches`): they show what Chromium
  changed underneath.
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
`chromium-patches`, steps 2 and 3, on the bot branch.

### 3. Review what changed
Read the refresh diff once, as a reviewer would: a refreshed patch must still do what it did
(a removed check stays removed, a disabled service stays disabled). List anything whose behaviour
changed: a patch dropped, a hunk dropped because its code is gone, a removal re-expressed on new
code, a `DCHECK` that became a `CHECK`.

### 4. Fix baa for the new milestone
Only what step 1 listed: `//baa` code that no longer compiles, and a feature, switch or pref in
`crates/baa-privacy` with its test. Bump nothing else. Each fix is its own commit, apart from the
refresh. Then the local checks (`chromium-patches`, step 5), with source prep and the `//baa` and
WebUI targets: a new milestone is what they are for.

### 5. Build
Push to the bot branch: the bot builds it, and `chromium-patches` step 6 has how to start it at once.
A new milestone builds from scratch by itself (a build only takes a tree of its own milestone as its
base): expect one to two days of chained phases. A failure goes back to `chromium-patches`, step 1.
Privacy must pass. The harness tests run in their own workflow (`harness.yml`, started when the
engine is finished) and stop nothing (user, 2026-11-21), but they are the only test of `//baa` on
the new engine: read the run, and treat a failure as a code fault until its `harness-logs` say
otherwise.

### 6. Land and release
The run's land job does it: the branch on `main`, baa's patch version, the tag, `release.yml`. When it
stops, `chromium-patches` step 6. The user approves the `release` environment. A published release
cannot be changed: a fault after that is the next version. Confirm that the release is published and
that `releases/latest/download/appcast.xml` offers it.

Update `PLAN-chromium.md` and the memory notes where the milestone changed what they say. Run
`chromium-bump.yml` once by hand: it must be green, or start the next build by itself.

## Report
After step 3: the review summary, the breaks from step 1, the expected number of CI rounds.
At the end: branch and commits, what changed in baa and why, CI run ids, what only a hands-on check
can prove, what was skipped.
