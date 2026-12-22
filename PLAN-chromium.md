# baa — own Chromium build + GPUI shell, ADK-style (draft, 2026-10-31)

Replaced PLAN.md §1, §2 (Engine host, De-Googling, Extensions rows), §5, §7 and the CEF parts of §13;
done 2026-11-06 (PLAN.md now points here). baa is open source under GPL-3.0 (`GPL-3.0-only`).

## Goal

Build Chromium from source the way Helium does (Helium's patch set, chained CI), and draw the whole outer
chrome in Rust/GPUI the way Arc does it in Swift: an **ADK-style layer** inside Chromium that exposes
browsers, profiles and tabs to the UI, so UI work never touches C++. Chrome's views UI (`BrowserView`,
tab strip, toolbar, omnibox) is never created. Small patches to Chromium-drawn dialogs are fine.

## What Arc's ADK actually is (read from Arc 1.x on this Mac, 2026-10-31)

Public sources only say ADK is "an internal SDK for building browsers … lets ex-iOS engineers prototype
native browser UI quickly, without touching C++". The installed `Arc.app` shows how:

- **Bundle:** `MacOS/Arc` (Swift, 158 MB) links `Frameworks/ArcCore.framework` (Chromium + ADK, 500 MB,
  version 8078.x = Chromium build number). Chromium's helper apps live inside the framework
  (`ArcCore.framework/Helpers/Browser Helper (Renderer|GPU|Alerts).app`), plus `app_mode_loader` for PWAs.
- **ADK source lives in the Chromium tree at `//arc`** (paths `../../arc/browser/ui/window.cc`, …).
- **Three layers:**
  1. `arc::` C++ over `//chrome`: `arc::BrowserApplication`, `arc::BrowserContext` (= Profile),
     `arc::Browser`, `arc::SessionWindow`, `arc::PermissionRequest`, each a value type holding
     `shared_ptr<Impl>`. Delegates: `arc::BrowserApplicationDelegate` (`DidInitializeBrowserProcess`,
     `DidCreateNewBrowser`, `DidReceiveGPUCrashNotification`, …), `BrowserDelegate`,
     `BrowserContextDelegate`, `WebContentsUIDelegate`.
  2. **`arc::browser::ui::Window` implements Chrome's `BrowserWindow`** (`AsBrowserView`,
     `CreateFindBar`, `GetLocationBar`, `OnActiveTabChanged`, `PreHandleKeyboardEvent`,
     `ShowBookmarkBubble`, … mostly no-ops or forwards), and `arc::browser::ui::LocationBar` implements
     `LocationBar`. So Arc keeps real Chrome `Browser` objects with its own window.
  3. Objective-C wrappers exported from the framework for Swift: `ArcBrowserApplication`, `ArcBrowser`,
     `ArcBrowserContext` (+ `…Extensions/Downloads/History/Preferences/Autocomplete/DevTools`),
     `ArcWebContents` (+ `…NavigationController/MediaSession/PiP/PDF/DevTools`), and data classes
     (`ArcSessionTab`, `ArcExtensionToolbarAction`, `ArcPermissionRequest`, `ArcMenuModel`,
     `ArcAutocompleteMatch`, `ArcDownloadItem`, …). C++ `…DelegateBridge` objects turn Chromium events
     into ObjC delegate calls.
- **Delegate surface (selectors, abridged):**
  - browser: `didCreateNewWebContents:isActive:`, `didOpenExtensionPopup:webContents:`,
    `didResizeExtensionPopup:size:`, `didUpdateExtensionToolbarActions:`,
    `didRequestExtensionPermissions:completion:`, `createTabGroupWithSessionIds:properties:completion:`
    (+ get/update/move/remove tab groups: **`chrome.tabGroups` is answered by the Swift UI**),
    `didChangeFullscreenState:initiatedBy:`.
  - browserContext: extension install/uninstall/enable/errors, `extensionPermissionPrompt:…completion:`,
    downloads (`onDownloadCreated/Updated/Removed`, `onDeterminingFilename:…`), `didVisitURL:`,
    `showDevTools:for:`, search engine and preference changes.
  - webContents: navigation lifecycle, `willAskForPermission:withRequests:…completion:`, JS
    alert/confirm/prompt/beforeunload panels, `willShowContextMenu:withElement:`,
    `showHungRendererDialog:`, `showExternalProtocolDialog:`, `showWebLoginDialog:` (HTTP auth),
    translate, PiP, media session, audible/mute/camera/mic state, `didSubmitCredentials:` /
    `didSubmitCreditCardInfo:` (save prompts drawn by Swift), `didSampleTopBandColor:` (page colour for
    theming), overscroll/swipe events, `didCreateNewWebContent:targetURL:disposition:` (popups → Peek).
  - Every UI decision Chromium needs comes back through a `completion:` callback.
- **Run loop:** `NSPrincipalClass` is `Arc.BrowserApp`, a Swift `NSApplication` subclass implementing
  Chromium's `CrAppProtocol`/`CrAppControlProtocol` (`isHandlingSendEvent`, `setHandlingSendEvent:`).
  Chromium's main-thread pump is a CFRunLoop source on the same AppKit loop the Swift UI uses. There is
  one loop, and the UI owns `NSApp`.

## baa's version of it

```
baa.app/Contents/
  MacOS/baa                           Rust: GPUI shell (baa-ui, baa-model, baa-privacy, baa-web)
  Frameworks/BaaCore.framework        GN-built: //chrome + //baa, exports a C ABI
    Helpers/baa Helper (Renderer|GPU|Plugin|Alerts).app, app_mode_loader
```

| Arc | baa | Change and why |
|---|---|---|
| `//arc` in Chromium tree | `//baa` (repo `chromium/baa`, copied into `src/baa` last by `prepare_sources`; reached from `//chrome:dependencies` by `patches/baa/add-baa-layer.patch`) | same |
| `arc::` C++ layer, `shared_ptr<Impl>` handles, `…Delegate` interfaces | `baa::` C++ layer, same shape | same |
| `arc::browser::ui::Window : BrowserWindow`, `LocationBar` | `baa::ui::Window`, `baa::ui::LocationBar` | same; one patch makes `BrowserWindow::CreateBrowserWindow` build ours |
| ObjC wrappers + `DelegateBridge` for Swift | **C ABI** (`baa.h`: opaque handles, `extern "C"` calls, one struct of callback fn pointers per delegate) | Rust has no ObjC/C++ interop worth using; a C ABI is the stable boundary. Rust side hand-written in `baa-web`, not bindgen. |
| `completion:` blocks | callback + `BaaCompletion*` token Rust resolves later | same semantics, C-friendly |
| Swift `NSApplication` + `CrAppProtocol` | GPUI's NSApp + `CrAppProtocol` (proven in the phase 2 spike) | already proven with CEF |
| Swift views own pages' NSViews | GPUI page element places `WebContents`' NSView under GPUI's layer, punches the hole (exists) | same as today |
| `ArcBrowserContext` per Arc profile | `BaaProfile` per storage profile (Chrome `Profile` via `ProfileManager`) | same as today's model |
| Swift answers `chrome.tabGroups` | baa-model answers it: folders are tab groups | baa-model stays the source of truth for Spaces/pinned/folders |
| `ArcAutocompleteMatch` (Chrome's omnibox engine) | command bar uses Chrome's `AutocompleteController` | better ranking than our own history search, free |
| ObjC data classes | `#[repr(C)]` structs + borrowed UTF-8 strings | — |

**Threading:** every call and callback runs on the main thread (Chromium's UI thread on macOS).
**Start-up (revised 2026-11-06):** Chromium owns `[NSApp run]`, as in
Arc (`-[ArcBrowserApplication run]` returns the exit code) and in Chrome. NSApp is `BaaApplication :
BrowserCrApplication` from `//baa`, created before gpui. gpui's `[NSApp run]` lands in its `-run`
override, which calls `ChromeMain`. Chromium's `RunLoop::Run` then calls `[NSApp run]` again, which goes
to `[super run]`, and gpui's `didFinishLaunching` fires from there. "Initialize without Run" does not
work on Mac: the pump runs tasks only while `RunLoop::Run` is on the stack
(`base/message_loop/message_pump_apple.mm`).

### Who draws what

Like Arc, everything with a delegate callback is drawn by GPUI: permissions, JS dialogs, context menus
(Chrome's `RenderViewContextMenu` model → GPUI or native NSMenu), find bar, downloads, extension
toolbar actions/badges, extension install and permission prompts, hung-renderer and external-protocol
dialogs, HTTP auth, password/card save prompts, translate, PiP controls, DevTools docking.
Chromium-drawn (minor re-skin patches allowed): extension popups' contents (a `WebContents` in a GPUI
popover), chrome:// WebUI pages, print preview, autofill dropdown at first (GPUI later via
`AutofillPopupView`).

## Source tree and patches

```
chromium/
  helium/                 patches (ungoogled-chromium's, Helium's privacy core), utils, flags, resources
  helium-macos/           macOS patches, flags, build scripts
  patches/                baa's own patches, applied last
  baa/                    //baa: BUILD.gn, baa.h, baa::* layer, baa::ui::Window
  vendor/                 the uBlock Origin archive
```

`helium` and `helium-macos` started as copies of Helium's repositories. They are baa's own since
2026-12-07 and keep their names for history's sake. baa's changes to them (list begun 2026-10-31):
- **Branding:** `BRANDING` → baa / `me.baa.browser` / no team ID (`helium/core/change-chromium-branding.patch`);
  name substitution rewrites Chrome/Chromium/Helium → baa and `chrome://`/`helium://` → `baa://` in
  user-visible strings, except "Helium services";
  `kHeliumUIScheme` = "baa" (`override-chrome-protocol.patch`); data folder `me.baa.browser`, Keychain item
  "baa Storage Key" (macOS patches). Helium's wordmarks and vector logos are not applied (Chromium's stock
  art). The raster product logos (`baa://version`, `product_logo_*.png`) come from
  `helium/resources/branding/app_icon/raw.png`, which is baa's "The leap, solid"; the app icon is set
  by `cargo bundle` from `assets/baa.icns`.
- **Cookie key:** baa always passes `--user-data-dir`, which is not the engine's default folder, so
  from Chromium 158 (`KeychainKeyProviderUserDataDirProtection`) its cookies are encrypted with the
  Keychain key's "v11" form and data written by 157 ("v10") cannot be read: the 158 update signs
  everyone out once (the user accepted this, 2026-11-20). Making baa's folder the default one
  (`CrProductDirName`) would switch back to v10 and sign everyone out again.
  It also removes every installed extension, which was not known when that was accepted: the
  hashes of Chrome's protected preferences are encrypted with the same key, so 0.1.9's first launch
  reset `extensions.settings` (and the default search data and pinned tabs) and Chrome deleted the
  extensions' files. Their stored data stays, so installing them again brings their settings back.
  Any change of this key does the same again.
- **Dropped:** Helium's UI, layout and settings-page patches (147, 2026-12-07): baa draws none of that UI.
- **baa's own patches** live in `chromium/patches/` (applied after both `helium*` series, by
  `prepare_sources`), so a refresh of ungoogled-chromium's patches never touches them:
  - `baa/remove-helium-services.patch`: Helium's servers are never contacted. `ShouldAccessServices` is
    false and the default origin is the dummy host, so every service takes its built-in "off" path
    (component updates, spellcheck dictionaries, bangs list, uBO asset config, browser updates, and
    since Helium 0.22 web push, whose `ShouldAccessPushService` needs `ShouldAccessServices`);
    extension installs and updates go straight to the Chrome Web Store, as in stock Chromium; the
    settings entry and the services onboarding are gone. When baa runs its own services, point
    `kHeliumDefaultOrigin`/`ShouldAccessServices` in `components/helium_services` there, and
    `kHeliumDefaultPushServer` too: it is its own constant (`wss://push.helium.computer/`), not
    derived from the origin.
  - `baa/no-crash-uploads.patch`: no upload URL and uploads forced off; crashpad keeps reports in
    `<user data>/Crashpad/`. The crash-reporting toggle in settings now does nothing (still to remove).
  - `baa/tab-dialog-manager-no-widget.patch`: Chrome's newer tab-modal dialogs (`tabs::TabDialogManager`:
    the HTTPS-first warning, the FedCM account chooser, autofill's card dialogs) need the browser
    window's views widget, which baa's window is not; `CHECK(host)` ended 0.1.8 at a link to a site
    with no HTTPS. With no host widget the dialog opens over the page of the tab that asked, placed by
    baa's dialog host like Chrome's older tab-modal dialogs. Ceiling: it is a window of its own and can
    go behind baa's. The HTTPS-first warning does not come this way in the app: `HttpsFirstDialogUi` is
    off (`baa_privacy::CORE_DISABLED_FEATURES`), so it is a page in the tab.

**The patch set is baa's own** (user, 2026-12-07). baa follows Chrome stable directly and takes no
Helium release. The set has three parts:
- ungoogled-chromium's patches (BSD). Its own refresh for a new Chromium version (a pull request,
  ready around Chrome stable) is the source for these.
- Helium's privacy core (GPL-3.0): services off, fingerprint noise, sync, crash reporting, AI and ad
  topics off, uBlock. Maintained here, refreshed by hand.
- baa's patches (`chromium/patches`), refreshed by hand.

How a refresh is done is in `.claude/skills/chromium-patches`. The tools are
`xtask/check-patches.sh` (does every patch apply) and `xtask/refresh-patches.sh` (walk the series and
write the fixed patches back).

- Checkout (~100 GB) lives outside the repo at `~/chromium/src`.
- With CEF gone, runtime stripping shrinks to what is left in `baa-privacy`: `CORE_SWITCHES`,
  `CORE_DISABLED_FEATURES`, `PREFS_OFF` and `PROXY_ALLOWLIST`. The host blocklist and the request filter
  are gone. The CI proxy test stays.

## Build and CI

- **`chromium.yml`** builds the pinned Chromium with the patch set in one run of chained ~4.75 h phases on free runners, like Helium's `building.yml`.
  `mode=release` = an official build; it builds
  `chrome chrome/installer/mac`, uploads `baa-engine-<T>` (`<T>` = `.github/engine-key.sh`, a hash of the five `chromium/` directories the build takes;
  `baa.app`, `baa Packaging`, `engine.json`; 90 days) and runs the `privacy` job on it. It starts by
  hand or from `chromium-bump.yml`, not on every push (decided 2026-11-06). `mode=dev` = component
  build on the `xcode-27` runner with Xcode 27.2 (same as the dev Mac) at `/Users/Shared/hb`, a path that exists on both, since siso keys its records by absolute path; the finished tree is kept
  30 days to unpack locally (at `/Users/Shared/hb`) and build incrementally (`//baa` edits rebuild in minutes).
- **Local:** `chromium/local-build.sh` syncs the checkout's `chromium/` into `/Users/Shared/hb` by content
  (unchanged files keep their mtimes) and builds `chrome`. Only `//baa` changed: copied straight in. Any
  patch change: a fresh `prepare_sources` in `/Users/Shared/hb-new` (tarball cached in
  `/Users/Shared/hb-downloads`), synced over the tree like CI does.
- **Source reference:** a blobless clone of Chromium's GitHub mirror with only the versions compared
  (`.claude/skills/chromium-patches`, step 3b): seconds to make, and `git diff` works between them.
- **Faster later:** Helium uses `sccache` in CI and NativeLink remote execution for dev; add a cache
  backend or a self-hosted runner if chained phases are too slow.
- **Chromium bumps follow every Chrome stable build, any milestone, and run themselves to a release**
  (user, 2026-12-07 and 2026-12-23). `chromium-bump.yml` runs every six hours. Every new Chrome
  stable build, and every new commit on the bot branch, gets a build attempt with nobody asking.
  - It asks Google's version history for Chrome stable on macOS, and `.github/chromium-next.sh` picks
    the newest build that `chromium.googlesource.com` has tagged. `.github/chromium-bump.sh` decides
    what to do; both have offline tests in `ci.yml`.
  - The version goes on `bot/chromium-<version>`. When every patch applies
    (`xtask/check-patches.sh`), it starts `chromium.yml` (release) and `ci.yml` there.
  - One engine build at a time: while any `chromium.yml` run is unfinished, it waits.
  - A newer Chrome build replaces a bump that is stuck. The new branch is made from the old one, so
    fixes made by hand come along, rebased onto `main` when that is clean.
  - After a failed build, the next one goes on from the tree that run uploaded, when it has not expired,
    is of the same milestone and no finished tree is newer.
  - It never builds the same commit twice. When a patch does not apply, or a build did not land, it is
    red and names the patch or the run. `.claude/skills/chromium-patches` is how to fix it: push
    to the bot branch, and the next run builds that.
  - When the build passes its privacy test and `ci.yml` is green (the harness tests run beside it in
    `harness.yml` and stop nothing: user, 2026-11-21), `chromium.yml`'s `land` job rebases the branch
    onto `main`, pushes it fast-forward, bumps the patch version, tags `v<version>` and starts
    `release.yml`. No PR.
  - Ceiling: a new milestone whose patches all apply lands without a person reading it. The behaviour
    scan of `.claude/skills/chromium-milestone` (new default-on features, data-directory and keychain
    changes, new tab-modal dialogs) happens only when someone runs it. The privacy test and
    `ci.yml` still gate the land.
  - **Nothing is fetched from imputnet at build time** (user, 2026-11-16). Chromium comes from
    `chromium.googlesource.com`: both callers run `prepare_sources false`, which is Helium's
    `utils/clone.py` (`gclient sync` at the version's tag; dependencies and toolchains from Google).
    `.git` directories are removed after the sync, as in imputnet's tarballs. `chromium-next.sh`
    asks for the tag, not for a tarball. `downloads.ini` and `downloads.arm64.ini` are unused.
  - uBlock Origin is Helium's 1.76.4 build, kept as `chromium/vendor/ublock-origin-1.76.4.zip` and
    checked against `deps.ini`'s `sha256` (`fetch_sources` puts `chromium/vendor/*` in the download
    cache). Its version and bundled filter lists change only when that file does, and only on the user's word; a new one must be
    Helium's build (its patches expect the fork: DNS uncloaking, Helium's `assets.json`) and needs
    `devutils/clear-ublock-assets.js`.
  - Dropped: the search-engine logos (`fix-search-engine-icons.patch` is out of the series, so
    `enable_builtin_search_provider_assets` is Chromium's default, off; baa's own settings and command
    bar never used them) and Helium's onboarding page `chrome://setup`
    (`baa/no-helium-onboarding.patch`; baa starts with `--no-first-run`, so it never opened, and the
    start page is baa's onboarding). Its C++ stays in the tree, unbuilt.
  - Still fetched from outside Google: Sparkle's source, from its own project, pinned by `sha512`
    (`helium-macos/downloads.ini`).
- **Release:** `release.yml` on a `vX.Y.Z` tag uses exactly the `baa-engine-<T>` of the tagged
  commit's `chromium/` tree (equal tree hashes mean the same `baa.h` ABI and patches), adds the Rust
  binary, signs, notarises and publishes. No such artifact: the run fails and names the command.
- **Cost to accept:** security-fix latency = up to six hours until the bot runs + a patch refresh when one is needed + build time. Before the move it
  was Spotify's problem.

## Phases

| # | Phase | Done when |
|---|---|---|
| 0 | **Measure** | `chromium.yml` release run timed on free runners; dev tree downloaded and an incremental build confirmed locally. Runner decision. |
| 1 | **Tree tooling** | `chromium/patches` + `//baa` applied by `chromium.yml` and by a local script on the unpacked tree. |
| 2 | **Spike (shape check)** | `BaaCore.framework` with a minimal `//baa`; Rust `main` (GPUI, `CrAppProtocol` NSApp) starts it; one `WebContents` NSView in a GPUI hole; 120 Hz scroll, typing, IME, ⌘ keys to GPUI. |
| 3 | **ADK core** | `baa::BrowserApplication/Profile/Browser/WebContents` + `baa::ui::Window`; C ABI + Rust wrapper; Spaces as profiles; tabs in a real `TabStripModel`; 1Password signs in and sees tabs with no shim; Chrome-made tabs and `window.open` arrive via `didCreateNewWebContents`. |
| 4 | **Delegate surface** | The Arc delegate list above, drawn in GPUI; extension toolbar actions + popups; `chrome.tabGroups` ↔ folders; command bar on `AutocompleteController`. M3 done 2026-11-06 (ABI 6); deferred to M4: `chrome.commands`, `chrome.action.openPopup`, badges/dynamic icons, screen-share picker, dangerous-download keep/discard. |
| 5 | **Parity + delete CEF** | Done 2026-11-06: `baa-web` backend on BaaCore behind `WebHost`; `vendor/gpui-cef`, the tabs shim, `ChromeTabClient`, hidden tab windows, Origin-null fix, hidden chrome://extensions page and ⌘C routing are deleted. The §5.0 parity checklist runs in CI later. |
| 6 | **Ship** | Done 2026-11-06 as workflows: `release.yml`, `helium-bump.yml`, the `privacy` job. The first release chain, tag and notarised DMG are still to run. |
| — | Windows | WebView2 was removed in phase 5 (tag `cef-final`). The `//baa` HWND port is written, not yet run: "Windows" below. |

## Windows

**Processes.** Chromium's sandbox works only when its broker is linked into the running exe and the
children run that same exe (`sandbox/win/src/broker_services.cc`, `target_process.cc`). So the exe is
Chromium's own `chrome.exe`, renamed `baa.exe`, for the browser process and every child, and the Rust
app is `baa_shell.dll` beside it. `win-shell-loader.patch` makes the browser process (no `--type=`)
load that DLL by full path and call `int baa_shell_main(void)` where Chrome would call `ChromeMain`.
Without the DLL the exe is plain Chromium. The exe may be called `chrome.exe` or `baa.exe` and
nothing else: `win-exe-name.patch` says which names keep the children's signed-binaries-only
mitigation.

**Start.** `baa_shell_main` does what needs no engine (`baa.exe mcp`, single instance) and may return
there. Otherwise `baa_install_app(callbacks, ctx, argc, argv)`, then `baa_run(&loop, ctx)`, which
returns when Chrome has shut down; `baa_shell_main` returns that code. By then the exe has already
started crashpad's handler (its folder is `%LOCALAPPDATA%\baa\User Data\Crashpad`, whatever the
app's data folder is; uploads stay off) and set the working directory to its own.

**Loop.** Chromium's `MessagePumpForUI` owns the thread. gpui does not pump: `started` is its
`on_finish_launching`, `pre_translate` its look at each message before dispatch. `PostQuitMessage`
becomes Chrome's own quit, which a page's "Leave site?" can refuse. No window before `started`: the
process is not yet per-monitor DPI aware.

**Views.** The rules are at the top of `baa.h`. The engine never moves, sizes, shows or re-parents a
page's HWND; `platform_win.cc` follows the app through the window's own messages and a WinEvent hook,
because Windows tells a child nothing when a window above it moves. `win-child-view.patch` makes a
child count as active while it has the keyboard. The app gives the page the keyboard back when its
own window is activated again.

**Not on Windows.** The history swipe (Chrome's own gesture stays), a tray icon and start at login for
background extensions, and occlusion tracking (a page fully behind another app's window keeps
painting). `baa_set_default_browser` opens the system's settings. Nothing yet handles the end of the
Windows session (`WM_QUERYENDSESSION`): the app's top-level window has to.

**Patches.** `chromium/patches/series.windows` is the whole list of baa's patches for a Windows build.
A new patch in `series` that is not macOS code goes there too.

## Open questions

1. Release builds: free chained runners, paid runners, or this Mac self-hosted? Answered by the first measured release chain (record the hours here).
2. Proprietary codecs (H.264/AAC) in our build? Kept, as Helium ships them.
3. Widevine needs Google's VMP signing agreement (Arc has one). Out of scope unless pursued.
