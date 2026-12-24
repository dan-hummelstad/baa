# Privacy

baa has no server of its own. It sends no telemetry and no usage statistics. This page lists
everything baa contacts without you opening a page, when it does so, and how to turn it off.

## What baa contacts by itself

**Updates (GitHub).** Once a day, baa downloads the update feed
`https://github.com/dan-hummelstad/baa/releases/latest/download/appcast.xml` from GitHub. When a
new version exists, it downloads the DMG from GitHub too. Turn it off: Settings › System ›
Automatic updates. "Check for Updates" on the same page still works by hand.

**Search suggestions (your search engine).** While you type in the command bar (⌘T or ⌘L), baa
sends what you type to your default search engine to get suggestions. The default search engine
is Google, and suggestions are on by default. Turn it off, or pick another engine:
Settings › Search › Suggestions while typing. With suggestions off, typing contacts nobody.

**Extension updates (Google).** In builds that have the setting, baa checks Google's Chrome Web
Store update server about every five hours for new versions of your extensions. The check sends
the ids and versions of the extensions you installed. Turn it off: Settings › Privacy › Update extensions automatically. Builds
without the setting never update extensions.

**Certificate revocation list (Google).** In builds that have the setting, baa downloads
Chromium's list of revoked certificates (CRLSet) from Google's update server. Turn it off:
Settings › Privacy › Update certificate revocation list (applies after a restart).

**DRM video (Google).** Only when "Play DRM-protected content" is on (it is off by default), baa
downloads the Widevine module from Google's update server. Turn it off: Settings › Privacy ›
Play DRM-protected content (applies after a restart).

**Streaming sites in WebKit (Apple).** Only when "Play streaming sites in WebKit" is on (it is off
by default), the listed streaming sites and the sites you add open in macOS's WebKit instead of
Chromium. WebKit then does what it does in Safari for those pages: FairPlay licence requests go to
the site, and WebKit may check the pages against its fraudulent website list. Their cookies and
storage are kept by WebKit, one store per Space, in memory for a private Space. Turn it off:
Settings › Privacy › Play streaming sites in WebKit.

**Live folders (the sites you chose).** A live folder fetches the feed or page you added every
ten minutes, and when you choose Refresh. A GitHub live folder calls GitHub's API with your own
GitHub token (`GH_TOKEN`, `GITHUB_TOKEN`, or the GitHub CLI's login, `gh auth token`). The token
goes only to GitHub. Turn it off: delete the folder.

**uBlock Origin's filter lists.** The default lists are bundled with baa and update with baa. They
are not downloaded. A list that you add in uBlock Origin's settings is downloaded from that list's
own site. Turn it off: remove the list.

**Dark Reader.** Off by default. Its site lists are bundled with baa and update with baa. They are
not downloaded. While it is on, a page fetches again the stylesheets and background images that it
uses from other sites, without cookies and from the cache when they are there, so that their
colours can be read. Turn it off: Settings › Appearance.

**Claude (Anthropic).** Off by default and experimental. When you turn it on in Settings › Claude,
baa runs your own `claude` command-line tool, signed in with your own account. What you ask
Claude, and the pages you let it read, go to Anthropic through that tool. baa adds no account or
server of its own. Turn it off: Settings › Claude › Let Claude use baa.

Extensions you install can contact any site they have permission for. That is up to each extension.

## What baa does not do

- No baa server and no baa account.
- No telemetry, analytics or usage statistics.
- No crash upload. Crash dumps stay on your Mac in
  `~/Library/Application Support/baa/chromium/Crashpad/`.
- No Safe Browsing. baa does not check sites against Google's lists, so it does not warn about
  phishing or malware sites. Downloads are judged by file type only.
- No sync. Your history, tabs and settings stay on your Mac.

## What baa keeps on your Mac

**Trails and the Shelf.** Trails keep each page you go to in the window in front of you: its title, address, icon and time,
how long you stayed, the tab and Space, the page you came from, and the names of files you downloaded there. They hold no
page text and no pictures of pages. A trail goes after 90 days. "Pause trails" in the Fold (⌘Y) stops them until you turn them on
again. What you put on the Shelf goes after 7 days unless you keep it (Settings › General). Incognito
windows and incognito Spaces have neither. Settings › Privacy › Clear browsing data › Browsing history clears
trails too.

## Checked by CI

Before each release is published, CI starts the signed app behind a proxy and fails the release if
baa contacts a host it does not expect (`crates/baa-privacy`). The proxy sees what the browser
engine contacts. It does not see the connections baa makes itself for live folders; those are held to the servers you chose by the code and its tests.
