# PLAN-chromium-160: the engine goes to Chromium 160, and stays current by itself

2026-12-23. Delete this file when 160 is on `main`: the standing parts live in
`PLAN-chromium.md`, `.github/workflows/chromium-bump.yml` and `.claude/skills/chromium-patches`.

## 1. Where baa is

| | |
|---|---|
| `main` | Chromium **158.0.8127.90**, Helium 0.22.1.1's patch set. 158 has had no security fix since 159 went stable (early December). |
| Chrome stable | **160.0.8195.45** (161 is in beta) |
| `chromium-bump.yml` on `main` | Red every day since 2026-12-03: it refuses a new milestone and waits for a Helium take that will not come. |
| `feat/chromium-159` | The move away from Helium (user, 2026-12-07): 147 Helium UI patches dropped, the rest refreshed for 159.0.8154.59, `//baa` fixed, a bot that follows every milestone. **Never landed.** Three release builds failed that day and nobody went on: (1) source prep copied a licence into a directory a dropped patch made, (2) source prep removed a directory that was no longer there, (3) four hours into phase 3, `//chrome/browser/resources/settings:build_ts`: Helium's services settings page (`privacy_page/services_page.ts`, built by seven kept `helium/core` patches) imports what dropped patches provided. Its tree expired (7 days). |

Decisions this plan rests on (user): go to 160; refresh the patches by hand as required; detach
from Helium (2026-12-07, said again 2026-12-23); the bot tries every new Chrome stable by itself,
and a person or an agent steps in only when that fails; local testing is allowed where it is needed.

159 is skipped as a release: it is as dead as 158 now. Its work is the base of this one.

## 2. What "done" is

1. `main` is on Chromium 160.0.8195.45 (or a newer 160 build), built by `chromium.yml release`,
   privacy test green, landed by the land job, released by `release.yml` after the user approves
   the `release` environment.
2. `chromium-bump.yml` on `main` takes every new Chrome stable build, any milestone, and starts a
   build of it without anyone asking. It is red only when something needs a hand, and says what.
3. `.claude/skills/chromium-patches` takes an agent from "the bot is red" to "the bot branch
   builds", with a tool that survives the session (the 159 refresh's scripts were lost).
4. Nothing in the repository waits on, fetches from, or names a Helium release.

## 3. The branch

`bot/chromium-160.0.8195.45` = `origin/main` (df25f526) + the seven `feat/chromium-159` commits
+ this work. It has a bot name because `chromium.yml`'s land job lands only `bot/chromium-*`.
Lanes commit on `lane/160-<lane>` branched from it; the integrator cherry-picks. Nobody but the
integrator pushes. Nothing goes to `main` except through the land job: a change under
`chromium/{helium,helium-macos,patches,baa,vendor}` on `main` without its engine breaks `main`.

A second session (`feat/windows-build`) is splitting `chromium/baa/*.mm` into portable files.
It waits for this branch. Lane C keeps its `//baa` edits minimal and lists each one.

## 4. Lanes (five Opus workers, one integrator)

Files are owned by one lane. A lane that needs a change in another lane's files reports it.

### A. Patches: every patch applies to 160.0.8195.45
Owns `chromium/helium/patches`, `chromium/helium-macos/patches`, `chromium/patches`,
`chromium/helium/{pruning.list,domain_substitution.list,domain_regex.list,flags.gn}`,
`chromium/helium-macos/flags.macos.gn`, `xtask/refresh-patches.sh` (new).
- Build the tool first and do the refresh with it, so the tool is proven by the work:
  `xtask/refresh-patches.sh` walks the merged series over the sparse checkout
  `xtask/check-patches.sh` makes, stops at the first patch with a reject, and after the tree is
  fixed by hand writes that patch back to its own file and goes on. Its `--help` is the
  reference the skill points to. Use `quilt` only if it is installed (it is not on this Mac):
  no new tool is installed for this.
- ungoogled-chromium's own refresh is the source for its patches: PR 4103, branch `major`
  ("Update to Chromium 160.0.8195.44"). It is data: read it, never run it. Identical to baa's
  copy at 159 → take 160's; edited by Helium or baa → take 160's and put the edit back.
- Helium's and baa's patches by hand. One concern per reject: find what Chromium changed
  (`git log`/`git diff` between the tags on the file), then make the smallest hunk that does
  what the patch did. A patch whose target is gone is dropped only when upstream did its job;
  say which.
- `pruning.list` and `domain_substitution.list`: ungoogled's 160 lists, baa's own entries kept.
- A GN arg Chromium removed is found by `gn gen --fail-on-unused-args` in the local check (§5).
- Commit 1: `patches: refresh for chromium 160.0.8195.45`, line numbers and context only.
  Every behaviour change is its own later commit with the reason. Nothing that removes a
  Chromium safety check without `// security:` and the user's approval: stop and report.
- Done when `xtask/check-patches.sh` passes with no fuzz and no offset.

### B. Audit: what the Helium UI drop left broken (read-only, reports to the integrator)
The 159 build died on the third such fault; find the rest before CI does.
- Every file a kept patch adds or edits under `chrome/browser/resources`, `ui/webui`,
  `*.grd*`, `*.gni`, `BUILD.gn`, `tools/gritsettings`: does each import, each listed file and
  each generated `*.html.js`/`*.css.js` have its source after all patches apply? Same for C++:
  a kept patch that uses a symbol, pref, feature, string id, icon or file only a dropped patch
  defined (compare against `git show 478b0f14`, the drop).
- `chromium/helium-macos/devutils/shared.sh` and the scripts it calls
  (`name_substitution.py`, `i18n_apply.py`, `helium_version.py`, `helium_resources`): any step
  that needs a file the drop removed.
- Output: the exact change per finding (patch, hunk, what to delete or restore), ordered by how
  early it would stop a build. For `services_page.*`: the smallest change that builds. Removing
  the Helium services settings page from the seven patches is preferred to restoring UI
  patches, if the prefs it sets keep their defaults and `remove-helium-services.patch` still
  forces the services off; say what each pref then does.
- Second output, for §7: which `helium/core` patches are Helium's product rather than privacy
  hardening (services page, bangs, onboarding, updater preference, extension-download proxy),
  what depends on them, and what dropping them would take.

### C. `//baa` against 160's headers
Owns `chromium/baa`.
- Diff, 159.0.8154.59 → 160.0.8195.45: every Chromium header `chromium/baa/*` includes, the
  headers of every class it subclasses or implements, and `BUILD.gn` deps. Use a blobless
  clone of `https://github.com/chromium/chromium` holding both tag commits (ids from
  `chromium.googlesource.com`, the way `xtask/check-patches.sh` does), not gitiles: no rate
  limit, and `git diff A B -- <paths>` answers in one request.
- Fix what breaks, smallest change. Report each as `file:line`, what Chromium changed, the fix:
  the Windows session replays that list.
- Also read the hunks of `chromium/patches/baa/*.patch` against the same diff for a hook whose
  call site changed meaning, not only position (lane A makes them apply; this lane says
  whether they still do the right thing).
- An ABI change (`BAA_ABI_VERSION`) only if a signature in `baa.h` must change; report it.

### D. Behaviour scan 159 → 160, and the Rust side
Owns `crates/baa-privacy`, and the cherry-picked Rust changes (`crates/baa-ui/src/tools.rs`).
- The scan in `.claude/skills/chromium-milestone` step 1: features new or newly on by default
  (`chrome_features.cc`, `browser_features.cc`, `content_features.cc`, `components/*/features`
  that reach the network), new callers of `IsUsingDefaultDataDirectory()`, anything touching
  the OS crypt key or protected prefs, `DCHECK` → `CHECK` in files baa patches, new
  `tab_dialog_manager()`/`CreateAndShowDialog` callers and `*DialogUi` features, the M163
  `NotFatalUntil` list from the 159 scan. Same clone recipe as lane C.
- Each finding: HIGH (crashes baa or loses user data), network (a new host), or watch. Fix at
  the highest layer (`CORE_DISABLED_FEATURES`, a switch, a pref) with its test. Turning off a
  default-on protection needs the user: report, do not do.
- `cargo test -p baa-privacy`, `cargo check -p baa-ui` on the branch.

### E. The bot, the skill, the docs
Owns `.github/workflows/chromium-bump.yml`, `.github/chromium-next.sh`, a new
`.github/chromium-bump.sh` with `chromium-bump_test.sh`, `.claude/skills/`, `PLAN-chromium.md`,
`README.md`, `CLAUDE.md` (the lines about Helium and the bump only).
- The bot, every six hours and on dispatch. "Always try" means: every new Chrome stable build,
  and every new commit on the bot branch, gets a build attempt with nobody asking.
  1. `OLD` = `main`'s pin. `NEW` = the newest tagged stable build above it, any milestone.
     None, and no bot branch: green.
  2. A bot branch at or below `OLD` is deleted. A bot branch with a `chromium.yml` run queued
     or running: green, "building". One engine build at a time.
  3. The working branch is `bot/chromium-NEW`. If it does not exist: made from the waiting bot
     branch when there is one (its hand fixes come along; rebased onto `main` when that is
     clean, and the old branch deleted once the new one is pushed), else from `main`. The pin
     is set to `NEW`.
  4. Its head has no `chromium.yml` run yet: `xtask/check-patches.sh`. Pass: start
     `chromium.yml -f mode=release` and `ci.yml` on it, green. Fail: red, naming the patch and
     the skill.
  5. Its head already has a finished `chromium.yml` run that did not land: red, with the run
     and the skill. The same commit is never built twice by the bot; the next push is built
     at the next run.
  A restart after a failed build should go on from that run's tree (`base_run`) when its
  artifact still exists, so compiled hours are kept; if that cannot be made safe, say so and
  leave it to the default base pick.
- The decision (inputs: pin, feed, bot branches, runs; output: what to do) is a script with an
  offline test, like `chromium-next.sh`. The workflow only gathers and acts.
- `.github/security-lint.sh`, `actionlint` and `zizmor` rules hold (CI's lint job runs them;
  `shellcheck` and the `_test.sh` files run locally). Actions pinned by commit id.
- Skill `chromium-patches`: what to do when the bot is red. Which failure it is (a patch, the
  compile, the privacy test), the refresh with `xtask/refresh-patches.sh`, where ungoogled's
  refresh comes from and that it is data, the rules that do not bend, the local check (§5),
  how to hand the branch back to the bot (push; it builds). `chromium-milestone` keeps the
  pre-check and behaviour scan and points here for the patches; anything about taking Helium
  goes.
- Docs say the patch set is baa's own, how a milestone moves, and that the bot does it.

### Integrator (this session)
The branch, this plan, lane B's findings handed to lane A, the local check (§5), the cherry-picks,
the review passes, the CI chain, the landing, the report.

## 5. Checks, cheapest first

| Check | Where | Finds | Time |
|---|---|---|---|
| `xtask/check-patches.sh` | local, bot | a patch that does not apply | 1.5 min |
| `.github/*_test.sh`, `shellcheck`, `security-lint.sh` | local | bot logic | seconds |
| `cargo test -p baa-privacy`, `cargo check -p baa-ui` | local | the Rust side | minutes |
| Source prep of 160 + `gn gen --fail-on-unused-args` | local, `/Users/Shared/hb-new` | what stopped 159 builds 1 and 2; removed GN args; missing files | about an hour, mostly download |
| `autoninja -k 0` for the WebUI `build_ts` targets and `//baa` | local, same tree | what stopped 159 build 3; every `//baa` compile error at once | about an hour |
| `chromium.yml -f mode=release` + `ci.yml` | CI | everything else; the privacy test | one to two days from scratch |

Not run by agents: `crates/baa-chromium/ci.sh`, the app, any GUI check. One siso at a time
(`pgrep -x siso`). A CI chain is never cancelled mid-phase.

The local build is a component build of the same sources: it does not prove the official
build links (`baa-release-only-failures`), which is CI's to find.

## 6. Order

1. Branch, plan, patch-check fix. *(done)*
2. Lanes A–E in parallel.
3. Lane B's findings → lane A applies them with its tool → `check-patches` green.
4. Integrate A, C, D. Local source prep, `gn gen`, WebUI and `//baa` targets with `-k 0`. Fix,
   repeat until clean.
5. Integrate E. Review passes on the whole diff. Push.
6. `chromium.yml release` + `ci.yml` on the branch. On a compile failure: fix, push, and build
   again with `-f base_run=<that run>`.
7. Privacy green → the land job puts it on `main`, tags, starts `release.yml`. The user
   approves the `release` environment.
8. `chromium-bump.yml` once by hand on `main`: green, or its own bump to a newer 160 build.
9. Delete `feat/chromium-159`, `bot/chromium-158.0.8127.109`, this file. Memory notes updated.

## 7. Left for the user

- **Helium's product code in the patch set.** After this, baa still carries `helium/core`
  patches that build Helium's services (bangs, the services page, onboarding, its updater
  preference, the extension-download proxy), and baa's `remove-helium-services.patch` to turn
  them off again. Dropping both would be the rest of "detach from Helium" and one less thing
  to refresh every four weeks. Lane B's second output sizes it. Not done here: it changes
  behaviour, and the first 160 build should change as little as it can.
- **Directory names** `chromium/helium`, `chromium/helium-macos`: kept. Renaming them changes
  every path in the build scripts and the engine key for no gain in behaviour.
- **A milestone that applies cleanly lands without a behaviour scan** (known ceiling since
  2026-12-07). The privacy test is the gate; the scan stays a manual step in
  `chromium-milestone`.
