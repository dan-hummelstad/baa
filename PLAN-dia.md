# PLAN-dia — baa's chrome after Dia

Status: built, 2026-12-12: phases 1 to 11 are on `main`, every decision in §7 at its default,
checked by tests and not yet by eye in the running app. §1–§3 are the study of Dia; §4 is
where baa stood before; §5 is the direction ("like Dia, with a baa spin"); §6 is the plan; §7
lists the decisions that are the user's, each with the default that was taken.

Built differently from what §6 says:
- Phase 11 reads the page's colour with a script (`eval_value`), so nothing needed the engine.
- A group's swatches are fixed hues held in the Space's lightness and chroma band, not hues
  stepped round from the Space's accent: a red group is red in every Space (§5.2, Phase 5).
- A dragged row's lean is a small shift and a shadow, since gpui cannot turn a box (Phase 7).
- A flyout lists a closed folder's tabs; a subfolder does not open a panel of its own (Phase 8).
- The header's own Split View button went: the address field's action is the one (Phase 2).
- The settings are in Settings › General under "Tab groups"; there is no Tabs page (Phase 6).
- A title that reads like an address is dropped whole, "Node.js" included (§5.6).

Dia studied: 1.60.1 (build 92169), macOS, sidebar tab layout, dark and light.

## 0. How this was read, and how far to trust it

| Source | What it gave | Trust |
|---|---|---|
| The running app, driven with real pointer and key input, each state captured with `screencapture -l` | Every interaction in §2 | Seen. Timings are bounded only by the capture rate (one frame per 130–200 ms) |
| The accessibility tree (`AXUIElement` frames, roles, custom actions, menu key equivalents) | Geometry in points, menu items, shortcuts | Exact |
| Asset catalogs in `Dia.app/Contents/Resources/*.bundle` (`assetutil -I`) | Named colours, light and dark | Exact values; which view uses which is from the name |
| Strings and Swift reflection names in the binary | Setting labels, enum cases, type names, the spring table | Exact text; meaning inferred from names where §2 says "by name" |
| Pixel measurement of the captures | Row heights, insets, corner radii | ±0.5 pt; radii are a circle fit, ±1 pt |
| Dia's public docs and release notes | §3 | As cited |
| Screen film of the navigation bar (`screencapture -v`, frames split out with ffmpeg) | Timings in §2.2, §2.14, §2.15 | One frame per 17 ms |
| Test pages served from `127.0.0.1` with known colours, headers and slow images, opened in an incognito window so no extension recolours them | The colour rules of §2.14 | Seen; the rule behind them is inferred |
| The loading indicator's Metal shader, disassembled (`xcrun metal-objdump --disassemble` on `BoostBrowser_NavigationBar.bundle/…/default.metallib`) | The glow's maths in §2.15 | Exact |

Not read: which spring each view uses (the table in §2.11 is exact, its assignment to views is
not), the hover-card delay (somewhere between 120 ms and 1.2 s), whether a profile's theme
colour changes the loading glow (it was filmed in an incognito window only), and anything
about Dia's chat, skills, memory or billing beyond where they touch the URL bar.

## 1. What Dia is doing

Six ideas carry the whole design. Everything in §2 is one of them applied.

1. **One input.** The URL field, the new-tab field and the chat box are the same control. It
   decides what you meant (go, search, ask) and says so on its one button before you press
   Return.
2. **The URL bar is text until you touch it.** At rest it is a host name and the page's title
   with no box around them. Touched, it grows in place into the full command bar; the text you were looking at does
   not move.
3. **One container.** A folder is a pinned tab group. A tab group is an unpinned folder. Same
   object, same menu, same colours; only where it sits changes how it draws.
4. **Groups make themselves.** ⌘-click a link and the tab you came from and the tab you opened
   are in a group, named a few seconds later. A group that falls back to one tab is no longer
   a group.
5. **The list is the feedback.** A dragged tab is not represented by a line where it would go;
   it *is* in the list, and the other rows move out of its way. Hover shows what a row can do
   before a right-click is needed.
6. **The bar belongs to the page.** It is painted in the page's colour, reads the page's
   title, and shows the page loading as light along its own edge. The browser's colour stays
   outside the card.

## 2. Dia, interaction by interaction

Coordinates are window points, origin top left, from a 1800 × 1080 window.

### 2.1 Window anatomy

```
┌──────────────┬────────────────────────────────────────────────────────────┐ 6
│ ● ● ●  Personal │ ▣  ‹  ›  ↻  example.com                    ⓘ ext  Share  Chat │ 41 + 1 rule
│ [ ▶ ][ 𝕏 ]   ├────────────────────────────────────────────────────────────┤
│ 📁 Cloud ›    │                                                            │
│ 📁 Pull Requests › │                       page                              │
│ ◍ GitHub · …  │                                                            │
│ ✳ New session │                                                            │
│ ───────────── │                                                            │
│ ＋ New Tab     │                                                            │
│ ┌───────────┐ │                                                            │
│ │👋 Welcome ⌄│ │                                                            │
│ │  Start …  │ │                                                            │
│ │  Three …  │ │                                                            │
│ └───────────┘ │                                                            │
│ ▤    • · ·   ⌄ │                                                            │ 6
└──────────────┴────────────────────────────────────────────────────────────┘
  190                                                                      6
```

- **Sidebar** 190 wide on this machine (it resizes: `SidebarResizeRegionView`). It is the
  window background showing through: a translucent material under a tint
  (`WindowBackground/BaseTint` white α0.70 light, black α0.40 dark).
- **Content pane**: one rounded card, radius ≈10, inset 6 from the top, right and bottom
  window edges, flush against the sidebar on the left. The navigation bar is *inside* this
  card, 41 tall with a 1 px rule under it, and takes the page's own colour (the setting
  "Extend website color into tab bar", on by default). The page begins at y 48.
- **Traffic lights** at x 17 / 40 / 63, centred on y 27, the same centre line as the
  navigation buttons. Right of them, the profile name ("Personal") is a 75 × 36 button that
  opens the profile switcher.
- **Navigation bar**, left to right: sidebar toggle, back (x 230), forward (265), reload
  (300), all 32 × 32 on a 35 pitch; then the URL text from x 335 to the right-hand buttons;
  then extension icons (28 × 28), Share (81 × 30) and Chat (74 × 30) as filled capsules.
  Back and forward say "Hold to view history".
- **Bottom of the sidebar**: a Chats button on the left, one dot per profile in the middle
  (14 wide, 12 pitch, the current one solid), a chevron on the right that opens Recent Tabs.

### 2.2 The address, at rest and under the pointer

Plain text, left aligned straight after the reload button. No pill, no border, no lock, no
copy button. **It is not the URL.** What it reads depends on where in the site the page is:

| Page | The bar reads (bright, then dim) |
|---|---|
| `https://example.com/` | `example.com` |
| `https://example.com/?x=1` | `example.com` `/?x=1` |
| `https://docs.github.com/en/get-started` | `docs.github.com` ` / Get started with GitHub documentation` |
| `http://127.0.0.1:8731/` | dim `http://`, `127.0.0.1`, `:8731` |
| `http://127.0.0.1:8731/a/b?q=1`, titled "Bench" | dim `http://`, `127.0.0.1`, ` / Bench` |
| a host that refused the connection | the URL, all of it dim |
| a page Dia made | dim `Made with Dia`, ` / `, bright `Start with Dia`; not editable |

The rules those rows show:

- **At a site's root** the bar is the URL without `https://`: the host bright, a query or
  fragment dim after it. The title is not shown.
- **Anywhere deeper** it is the host, ` / `, and the page's *title* in the dim ink. The path
  and the query are not shown, and neither is a port.
- **`http:`** pages keep the scheme, dim, in front of the host. It is the only sign of a page
  that is not secure; there is no icon.
- **The title is tidied.** "Get started with GitHub documentation - GitHub Docs" reads
  `Get started with GitHub documentation`: the site's name is cut from the end.
  (`en.wikipedia.org/wiki/Sheep` read `Sheep`; the same article through `index.php?title=`
  read `Sheep - Wikipedia`. The rule was not found.)
- A new title replaces the old one in a single frame. Nothing animates.
- Text too long for the bar is cut **on the left** with an ellipsis. With a long query at a
  site's root that cut the host off the screen.
- View › Show Full URL shows the real URL always.

**Under the pointer** (filmed; the pointer has to move inside the bar, and then it happens
in one frame, with no fade):

1. A field appears round the text: from the reload button to 12 pt short of the window's
   edge (in an incognito window, which has no buttons at the right), y 12 to 42 (30 tall), radius ≈8, filled a faint step off the bar's colour (`#f5f5f5`
   on a white bar, `#171717` on a black one).
2. The title gives way to the real path: `docs.github.com` `/en/get-started`. So the resting
   bar says what the page is, and the hovered bar says where it is.
3. Four icon buttons appear at the field's right end, 15 pt glyphs on a 26 pt pitch: a
   bookmark ribbon, a split view, a link (copy), and sliders (site settings).
4. The pointer is a text cursor: the field is a real text field (a right-click gives the
   macOS text menu). A click opens the command bar (§2.3) with the URL selected.

When the pointer leaves, all four go at once.

### 2.3 The command bar

One component (`BoostCommandBar`), two placements.

**From the URL bar** (click it, or ⌘L):

- The bar grows *out of the navigation bar*: a card from x 296 to 1686 (it covers the reload
  button and the extension icons, leaves back/forward and Chat), from the very top of the
  window down. Empty it is 107 tall: the input row, then a tool row.
- The URL text does not move: it is at x 344, y 27 before and after. What appears around it is
  a leading icon (x 317), the card, and the full URL, selected.
- The card overlaps the page; the page does not reflow. Esc closes it and the host text is
  back where it was.

**On a new tab** (⌘T): Dia opens a real tab titled "New Tab" at the top of the unpinned list
and puts the same card in the middle of its page, 652 wide, under the Dia mark. Placeholder
"Ask anything…". Empty, it lists three suggested prompts; the send button is a disabled
arrow.

**Anatomy** (both placements):

- Input row: leading icon 18 at 21 from the card edge, text at 44–47, about 17 pt. No
  separator under it.
- Rows: 40 tall. Icon 18, title, then "— detail" in a dimmer ink on the same line. The
  selected row is a neutral rounded fill inset 8 from the card's edges; it is not coloured.
- Tool row: a "+ Add tabs or files" chip on the left; on the right a microphone and the
  primary button, 102 × 34, a filled capsule.
- At most six rows were ever listed.

**Intent.** The bar is always in one of three modes and three things show which:

| Mode | Leading icon | Primary button | Caret (light / dark) |
|---|---|---|---|
| Go | globe | "Go ↩" | `#787d86` / `#ffffff` |
| Search | magnifier | the engine's name, "Google ↩" | `#6395fc` / `#4a77d4` |
| Chat | speech bubble | "Chat ↩" | `#fcbf49` |

The mode follows the selected row, so the button always names what Return will do. The asset
catalog carries a full palette per mode (`Focus/…`, `Hover/…`, `PrimaryText/…`,
`Input/SelectedText/…`), so focus ring, row hover and selection tint change with it: neutral
blue-grey for Go and Search, amber for Chat.

**Typing.**

- `git` → the field reads `git|hub.com` with the completion selected, the icon turns from
  magnifier to globe, the button from "Google" to "Go". The first row is the completion's
  page; the second is always the verbatim search (`git`, magnifier).
- A row for a page that is already open carries a hint at its right edge when selected:
  "Hold ⌘ to switch →". Return navigates; ⌘ switches to the open tab instead.
- ↓ moves the selection and rewrites the field with that row's address, keeping what was
  typed unselected and the rest selected. Tab accepts the completion: the caret goes to the
  end and nothing stays selected.
- A phrase (`how do tides work`) → row 1 "… — Google" with ⇧⌘↩ at its right edge, row 2
  "… — Chat" with ⌃⌘↩, then the engine's completions with the completed part in bold.
- `@` opens a picker under the caret with two headed sections, GROUPS (each group with its
  icon, then "Groups in 'Work'" for other profiles) and TABS, and turns the bar to Chat.
  The pick becomes a token in the field (`Input/TokenViews/…`).
- `/` opens the skills list (`/Reply`, `/Summarize`).
- Esc closes. A click outside closes.

### 2.4 The sidebar list

Top to bottom:

1. **Favourites dock**: tiles 41 tall, radius ≈10, 6 apart, sharing the row width (two tiles
   are 86 each). Icon only. Resting fill `TabDockItemRestingBackground` (black α0.05 / white
   α0.10).
2. **Pinned**: pinned groups (drawn as folders, §2.6) then pinned tabs. No heading.
3. A hairline rule.
4. **"＋ New Tab"**, a row like any other, dim until hovered.
5. **Tabs**: loose tabs and groups, newest at the top ("Add new tabs to the top", on).

Rows are on a 41 pitch. The visible pill is 37–38 tall, from x 6 to x 184, radius ≈10.
Favicon 18 at x 14, title at x 37, about 13 pt. Inside a group everything shifts right by 16.

### 2.5 A tab row

| State | What draws | Colour (light / dark) |
|---|---|---|
| Rest | no fill; title dim | title black α0.68 / white α0.78 |
| Hover | fill; a close ✕ at the right edge | white α0.55 / white α0.16 |
| Pressed | stronger fill | white α0.70 / white α0.31 |
| Selected | solid pill, hairline outline, title full ink | `#ffffff` / on screen ≈`#555` (`TabBackgroundSelectedSecondary` white α0.25) |

**Hover card.** Rest the pointer on a row and a card appears to the right of the sidebar, over
the page, level with the row: the title on up to two lines, the host under it, and a row of
four icon buttons. For a tab: Pin, Bookmark, Open as Split, Chat with this tab. For a pinned
tab or a favourite the first is "back to the pinned page". It was not there 120 ms after the
pointer arrived and was there at 1.2 s. It follows the pointer from row to row.

**Context menu** (tab): Pin ⇧⌘D · Chat With This Tab ⌘E, Open as Split, Duplicate · New Group
with Tab ⌃⌘N, Move to Group ▸, Move to Profile ▸, Move to Window ▸ · Add to Bookmarks… ⌘D, Add
Bookmark to Folder ▸ · Copy Link ⇧⌘C, Copy Link as Markdown · Rename…, Change Icon… · Mute
Site · Close, Close Other Tabs, Close Tabs Below / Above.
Pinned tab: Unpin · Chat, Split, Duplicate · Move to Profile ▸, Open in New Window · Copy Link
· Rename…, Change Icon…, Edit Pinned Page ▸ · Close.

### 2.6 Groups and folders: one object

**Unpinned, it is a card** in the tab list: x 6–184, radius ≈10–11, fill
`TabGroupNeutralBackground` (black α0.05 / white α0.10), hairline `TabGroupSidebarStroke`
(α0.10). A 42-tall header, then its tabs indented 16.

**Pinned, it is a folder row** in the pinned section: a folder glyph (or the icon it was
given), the name in semibold, a › after the name. Click it and it opens *into the same card*,
in place. Groups nest: a folder inside a folder is a row with its own ›.

**Header.** Icon 18 (an emoji or a picked icon), title semibold, and the chevron *directly
after the title*, not at the row's edge: ⌄ open, › closed. On hover a ✕ appears at the right
edge and the title truncates to make room. A click anywhere on the header toggles it.
Double-click does not rename.

**Collapsed.** The other tabs go; the card shrinks to the header. If the selected tab is in
the group it stays, alone, under the header. A coloured group's title takes the colour when
collapsed.

**Flyout.** Hover a collapsed group, or a folder, and a panel opens to the right listing
"＋ New Tab" and then everything in it, full titles, nested groups as rows with a › that open
their own panel. This is how a collapsed group is used without opening it.

**Colour.** The context menu's first line is eight swatches: neutral (the default), green,
blue, purple, amber, pink, red, orange. A click applies at once and the menu *stays open*, so
colours can be tried. The whole card takes the colour as a deep tint (dark) or a wash
(light); the selected tab inside is the same hue, lighter.

**Menu** (group): swatches · Rename…, Change Icon… · Pin / Unpin · New Tab in Group ⌥⌘T, New
Group · Chat With "name", Separate Tabs, Duplicate · Move to Window ▸, Move to Profile ▸ · Copy
All Links · Move to Bookmark Bar, Close (unpinned) or Delete (pinned).
Rename… edits the title in the header, selected.

**Closing.** The header's ✕ closes the group *and every tab in it*, with no confirmation.
⇧⌘T brings the whole group back, tabs, name, icon and place. Recent Tabs lists a closed group
as one row with a count.

**Dissolving.** Close tabs in a group until one is left and the group is gone: the last tab is
a loose tab again where the group stood. (Seen on a group Dia made itself; not tried on one
made by hand.)

### 2.7 Automatic grouping

Settings › Tabs › Tab Groups, all four on by default:

- ⌘-clicking links creates tab groups
- ⌥⇧-click opens tab in group
- Automatically group tabs for meetings
- Add emoji to new tab groups

What ⌘-click does, as captured:

| When | What is on screen |
|---|---|
| ≈0.1–0.2 s | A card is already drawn round the tab you clicked in. The new tab is a row under it, titled with its URL. The rows below are still sliding down. Where the title goes there is a grey shimmering bar |
| 1.5 s | The new tab has its real title and favicon. The bar still shimmers |
| ≤ 7.5 s | The bar is replaced by a name ("Example Domains") and an emoji (🌐) |

- The name comes from a language model (`TabGroupRenamingPrompt` in the chat engine, by
  name). Until it answers, a group has a "default sequential title". The model's rename is
  recorded apart from a user's (`autoGenerated` / `userGenerated`), so a name you typed is
  never overwritten.
- A second ⌘-click from any tab in the group adds a row at the group's end. From a loose tab
  it starts a new group.
- The first few times a group is named there is a small flourish
  (`tabGroupAutoRenameAweAnimationDisplayCount`, by name; not seen).
- Meetings: a calendar event's links open as a group named for the meeting
  (`MeetingTabGroups`, by name; not exercised).
- Chrome extension tab groups map onto the same object (`ExtensionTabGroupController`).

### 2.8 Drag and drop

There is no insertion line anywhere.

- **In the list.** Pick a row up and it stays a row: full width, its ✕ showing, lifted. Move
  it and the list reorders live under the pointer; the row sits in the gap it would take.
- **Into a group.** Over a group's rows the dragged row takes the group's indent and narrower
  width, and the card grows to hold it. Out the other side it widens again.
- **Into pinned.** Above the rule it is among the pinned rows, at pinned width.
- **Into favourites.** Over the dock it stops being a row and becomes a square tile with a
  heavy outline; the tiles already there narrow to make room.
- **Over the page.** It becomes a small snapshot of its page, and two dashed cards appear at
  the page's left and right edges, about 155 × 260, labelled "Add left split" and "Add right
  split".
- **Off the list.** The gap it left closes; the list does not keep a hole.
- A setting, "Haptic feedback when reordering tabs", is on by default. The dragged preview
  has springs named for tilt (`dragAngleAnimation`, `mouseAngleSpring`, `restAngleSpring`):
  it leans with the pointer's speed. Collapsed groups are spring-loaded by name
  (`springLoadingHighlight`); not exercised.

### 2.9 Clean Up Tabs

File › Clean Up Tabs, ⌥⌘K. It closes tabs that have gone unused, into Recently Closed.

- Settings › Tabs › Tab Cleanup: "Clean up tabs I haven't used in:" 12 hours, 24 hours, 3
  days; off by default.
- When stale tabs pile up Dia offers: "N tabs haven't been touched in a while. Dia can tidy up
  for you." with *clean up daily*, *clean up once*, *not now*, *don't ask again*.
- Afterwards a popover on the Recent Tabs chevron: "Cleaned up tabs live here. You can find
  them in Recently Closed just in case you need them back."
- A tab is spared when it is selected, the only tab, a new tab, has text typed in a field or
  in the chat box, or was restored from a clean-up before (the skip reasons are an enum in the
  binary).

### 2.10 The rest

- **Auto-hide** (⌘S, "Auto-Hide Tabs"). The sidebar and the traffic lights go; the content
  pane takes the full window, inset 6 all round, navigation buttons at the far left. The
  pointer at the left edge brings the sidebar back as a floating card over the page, about
  190 wide, rounded, outlined, with the traffic lights in it. It leaves when the pointer does.
- **Recent Tabs** (the chevron, bottom right): a panel with Search ⇧⌘A, Open Tabs (most
  recent five, Show All ▸), Recently Closed (groups as one row with a count), History ▸,
  Bookmarks ▸.
- **Profiles**: ⌃1…⌃3, or the dots. Each has its own tabs, groups and pinned section.
- **Top-of-window layout** (⇧⌘S): the same objects in a strip. The profile and favourites are
  one capsule, each pinned group a chip, a group a joined capsule of title and tabs. The hover
  card drops below the tab instead of beside it.

### 2.11 Motion

Dia's springs are seven named presets (`ARCUI.SpringAnimationStyle`), stored as two tables
next to the type. Read exactly; the gpui column is my conversion
(stiffness = (2π / response)², damping = 4π · ratio / response, mass 1).

| Preset | Response (s) | Damping ratio | gpui `SpringConfig` |
|---|---|---|---|
| `firm` | 0.25 | 0.90 | (632, 45.2, 1) |
| `firmSlow` | 0.35 | 0.90 | (322, 32.3, 1) |
| `firmExtraSlow` | 1.25 | 0.90 | (25.3, 9.05, 1) |
| `firmFast` | 0.15 | 0.95 | (1755, 79.6, 1) |
| `springy` | 0.28 | 0.63 | (504, 28.3, 1) |
| `springyFast` | 0.18 | 0.80 | (1219, 55.9, 1) |
| `springyExtraFast` | 0.08 | 0.80 | (6169, 126, 1) |

Which view uses which was not read. What the captures bound:

- Group collapse and expand: finished inside 200 ms. The children fade while the card is
  already at its new height.
- A group forming on ⌘-click: card and new row in place by the first frame (≤ 200 ms), rows
  below still settling.
- The command bar opening from the URL: complete at the first capture, 700 ms after the
  click. Not timed more finely.

### 2.12 Colour

From the asset catalogs, light / dark. Alpha is over the window material.

| Token | Light | Dark |
|---|---|---|
| Window tint over the material | white α0.70 | black α0.40 |
| Window overlay gradient | `#e2e0ff` α0.30 → `#faecff` α0.30 | — |
| Tab hover | white α0.55 | white α0.16 |
| Tab pressed | white α0.70 | white α0.31 |
| Tab selected | `#ffffff` | white α0.25 |
| Tab outline | white α0.98 | white α0.20 |
| Tab title, unselected / selected | black α0.68 / black | white α0.78 / white |
| Group card | black α0.05 | white α0.10 |
| Group card, hovered | white α0.40 | white α0.12 |
| Group stroke | black α0.10 | white α0.10 |
| Group title | black α0.85 | white |
| Group count pill | black α0.15 | white α0.15 |
| Favourite tile, resting | black α0.05 | white α0.10 |
| Favourite selection stroke | black α0.48 | white α0.45 |
| Hover-card action button / hovered | black α0.05 / α0.11 | white α0.08 / α0.12 |
| Menu row hover | black α0.07 | white α0.07 |
| Command bar text | `#0f182c` | `#ffffff` |
| Command bar secondary text | `#0f182c` α0.60 | `#eff4ff` α0.60 |
| Command bar placeholder | black α0.40 | white α0.53 |
| Command bar row hover (Go, Search) | `#0f182c` α0.08 | `#787d86` α0.32 |
| Command bar focus (Go, Search) | `#b4b9c2` α0.70 | `#787d86` α0.70 |
| Chat accent | `#fcbf49` | `#fcbf49` |
| Drag: silhouette / border | `#ffffff` / black α0.28 | `#0f0f14` / white α0.33 |
| Drop target: fill / stroke | black α0.05 / α0.20 | white α0.05 / α0.20 |
| Sidebar border | white α0.30 | white α0.30 |

Dia's ink scale is one colour at fixed alphas (`Primitives/Primary0…1300`: 1.0, 0.95, 0.90,
0.85, 0.80, 0.75, 0.60, 0.53, 0.30, 0.22, 0.18, 0.12, 0.09, 0.05). Almost nothing in the
chrome is a solid grey.

### 2.13 Shortcuts worth knowing

⌘T new tab · ⌥⌘T new tab in group · ⌃⌘N new group with tab · ⌘L command bar · ⇧⌘A search tabs
· ⇧⌘D pin · ⌘S auto-hide · ⇧⌘S sidebar / top · ⇧⌘K close all tabs · ⌥⌘K clean up tabs · ⇧⌘T
reopen (a tab or a whole group) · ⇧⌘C copy URL · ⌥⇧⌘C copy URL as Markdown · ⌃⇧= split ·
⌃⇧] / ⌃⇧[ next / previous pane · ⌘O expand Peek · ⌘E chat · ⌃1… profile.

### 2.14 The bar takes the page's colour

The navigation bar is inside the page's card and is painted the page's colour, so page and
bar read as one sheet with a hairline between them. Read from test pages with known colours.

**Which colour**

| The page | The bar |
|---|---|
| A flat body background: white, black, red, yellow, navy, mid grey | That colour, exactly |
| A half-transparent red body | The red as it looks over white |
| A white body under a coloured header (fixed, absolute or in the flow; 64 pt tall or 6 pt) | The header's colour |
| A coloured block 500 pt tall as the first thing on a white page | The block's colour; white once it has scrolled away |
| `<meta name="theme-color">`, three ways | Ignored every time; the bar took the body's or header's colour |
| A gradient body, left to right or top to bottom | White |
| No background, `color-scheme: light dark`, system dark | `#121212`, the dark page Chromium draws |

So: the colour of whatever sits along the page's top edge, when that is one flat colour;
white when it is not. It is not read from pixels (the top-to-bottom gradient's first row is
one colour, and was refused); it behaves like reading the background colour of the element
at the top of the page. That is inferred.

**When**

- On a navigation the bar changes in the same frame as the page's first paint. No fade
  between two pages.
- A page that recolours itself is followed in the same frame, or with a fade of about 0.1 s.
- Scrolling re-reads it. A header in the flow scrolled away: the bar was white 60 ms later.
  Scrolled back: the bar began to change 150 ms after the header reappeared and took 120 ms.

**The ink is worked out from the colour**

| Bar | Text and icons | Dim text |
|---|---|---|
| White | black α0.80 | black α0.30 |
| Black | white α0.80 | white α0.30 |
| Anything up to about `#c0c0c0` in lightness: mid grey, red, green, orange, light blue | white α0.70 | white α0.25 |
| Lighter than that: yellow, lime, cyan, pale green | black α0.70 | black α0.25 |
| Near-white greys (`#d0d0d0` and up) | a softer dark grey (`#696969` on `#f0f0f0`) | 48 levels under the bar |

The flip from light ink to dark is between `#c0c0c0` and `#d0d0d0`: Dia keeps white text on
everything but the palest pages. On `#c0c0c0` that is `#ececec` on `#c0c0c0`, a contrast of
about 1.5 to 1.

**What else follows the colour**

- The hairline under the bar: 8 levels lighter than the bar on dark and middling colours, 8
  darker on light ones.
- The hover field (§2.2) and the Chat capsule: tints of the bar's colour.
- An extension that recolours pages changes what the bar reads; the bar follows the page as
  drawn, not as written.
- Only the card was seen to change. (These pages were read with Auto-Hide Tabs on, so the
  sidebar was not on screen beside them.) With tabs on top the active tab joins the bar ("We extend the color of the page up into the active tab UI", §3).

Settings › Tabs has the switch: "Extend website color into tab bar" (`colorMatchingEnabled`).
By name only: a `TopBarColorCache` in the preferences (so a colour may be shown before a page
has painted; not tested) and `rootBackgroundColor` in each page's state.

### 2.15 Loading

Three things happen, and none of them is a progress bar.

1. **The address** changes to the new URL the moment the navigation starts.
2. **The reload button** becomes ✕ about 0.2 s in, and turns back about 0.5 s after the load
   ends. Both are cuts.
3. **A glow** runs along the bottom edge of the address field: the same rounded rectangle the
   hover shows (§2.2), clipped to its corners, whether or not the pointer is there.

The glow is one fragment shader (`loadingIndicatorFragment`). Its maths, from the
disassembly, with `x` and `y` running 0 to 1 across and down the field:

```
aspect = width / height
head   = min(x, progress)
d      = distance((x · aspect, y), (head · aspect, 1))     // to the bottom edge
glow   = (0.45 · intensity / d) ^ 0.6
tail   = clamp(1 − progress + x ^ mix(0.9, 1, x), 0, 1)
alpha  = 0.15 · tail · glow
colour = mix(mix(primary, secondary, progress), primary, x)
shine  = 1 − clamp(|head − cycleProgress| / 0.3, 0, 1)
colour = mix(colour, white, 0.4 · shine)
out    = (colour · alpha, alpha)                           // premultiplied
```

In words:

- A line of light on the field's bottom edge, from the left as far as `progress`.
- Haze above it that never quite ends: for a field 30 pt tall the alpha is 0.72 one point
  above the line, 0.37 at 3 pt, 0.24 at 6 pt, 0.14 half-way up and 0.09 at the top.
- The left end fades as `progress` grows. At 1 the line runs from nothing at the left to full
  strength at the right: a comet with its head at the right-hand end.
- A band of white, 30% of the field either side of its centre and 40% strong at the centre,
  travels along the line at `cycleProgress`.

Filmed on a page held open for four seconds by a slow image:

| Since the navigation began | |
|---|---|
| 0 | The address changes. The line starts at the left |
| 50 ms | The head is 60% of the way across |
| 100 ms | 97% |
| 200 ms | Arrived. Reload becomes ✕. `progress` is not the page's progress: it gets here in 0.2 s whatever the page is doing |
| 450 ms – 1.0 s | The first shine crosses, left to right |
| every 1.5 s after | Another shine: 0.55 s of travel, 0.95 s of rest |
| The load ends | The glow fades where it is, over 0.35 s. Nothing runs off the end |
| 0.5 s after that | ✕ becomes reload |

A page that loads at once still gets the sweep and the fade: about 0.7 s of light.

Colour, in an incognito window: the line is `#26a8ff` at its right end and a deeper blue
toward the left; the same blue over white, black and red bars. Over white the haze is a pale
blue wash (`#f4f8fe` at the top of the field, `#bfdbff` beside the line).

## 3. Dia in its own words

Dia has no documentation site; `diabrowser.com/help` is a chat agent. The record is the
changelog (<https://www.diabrowser.com/changelog>, "CL" below), the weekly release notes
(`https://www.diabrowser.com/release-notes/<slug>`, "RN") and one design essay
(<https://browsercompany.substack.com/p/the-strategy-behind-dias-design>, 2025-06-17, "the
essay"). This section is what they add to §2, and where they differ from what 1.60.1 did on
the day.

**Why it is built this way**

- "Allow anyone to switch to Dia at 10am on a Tuesday morning." "Familiar, but elevated." "A
  single obvious way to accomplish any task." A "novelty budget", spent on chat and nowhere
  else (the essay).
- The numbers behind the simplification: 5.52% of Arc's users had more than one Space, 4.17%
  used Live Folders
  (<https://browsercompany.substack.com/p/letter-to-arc-members-2025>, 2025-05-26).
- Organisation "isn't pushed… grows with you instead of being forced upfront" (RN
  1-16-0-organization-that-grows, 2026-01-29).
- "How something feels matters just as much as what it does" (RN
  1-25-0-details-that-delight, 2026-04-02).
- The chrome should be "less like a frame around your content and more like an extension of
  it" (RN 1-28-0-look-closer, 2026-04-23).

**The URL bar**

- "Instead of showing you a long URL string, in Dia's URL bar we display the page title… The
  domain remains visible for recognition and security" (the essay). Release-note frames show
  it: the host alone at a site's root, otherwise `host / Page title` with the two parts in
  different inks. §2.2 has the whole table.
- The essay (2025) says the bookmark button and site settings "only appear when you hover
  over the URL", and that hover shows the URL for editing inline. 1.60.1 does exactly that
  (§2.2).
- "Our navigation bar uses custom machine learning to route your input to a website, a Google
  search, a LLM-only result, or a LLM result that also uses and summarizes web data" (the
  essay). Since CL 1.50.0 "a much smaller on-device model routes between Chat and Google".
  Settings › Advanced has "Address bar routing: Prefer Search Engine".
- ⌃⌘↩ to chat and ⇧⌘↩ to search are from CL 1.22.0. ⌥↩ opens the result in a split. On
  Windows, Ctrl+Enter switches to the open tab, and the list "shows all six new-tab search
  suggestions without scrolling" (CL Windows 1.2.0). Right-click the bar for "Paste and Go" /
  "Paste and Search" (CL 1.20.0).
- "Press Escape to quickly close an empty new tab page" (CL 1.60.0). An abandoned new tab
  page clears itself when you switch apps (CL 1.38.0). Going back to a new tab page restores
  what you had typed (CL 1.28.0).
- Punycode is decoded in the address bar, command bar and hover cards (CL 1.28.0).
- Bookmarks rank beside history in the results (CL 1.7.0). Typing "new doc", "new bug" and
  the like offers the action (CL 1.8.0).

**Tabs**

- Tabs on top is Dia's default; the sidebar is the option (⇧⌘S).
- "Double‑click any tab to rename it in place" (CL 1.8.0).
- "When your tabs overflow in the sidebar, the New Tab button now pins to the bottom" (CL
  1.17.0). The list scrolls to show a ⌘-clicked tab (CL 1.18.1). "When your active tab scrolls
  out of view, its favicon stays visible" (CL 1.52.0).
- "Sidebar tabs now show press-in feedback" (CL 1.56.0). "Removing idle outlines… colored
  selection strokes keep the active tab clear"; "taller tabs… tighter shadows" (CL 1.57.0).
- The sidebar rubber-bands at its narrowest and widest, "inspired by Things" (CL 1.29.0).
  Sidebar and split transitions keep "web content anchored" (CL 1.53.0).
- Hover actions shipped as "Pin, add to Bookmarks, Split with Tab, or Open Chat directly from
  tab hover" (CL 1.7.0). On Windows, "previews stay open as you move your pointer toward them"
  (CL Windows 1.9.0).
- A pinned tab returns to its pinned page with ⌘↩ (CL 1.4.0). Closing a tab in a pinned group
  unloads it and keeps the row (CL 1.55.0).

**Groups**

- Shipped as Tab Groups in 1.9.0 (2025-12-11): "Right click on a tab and move it into a new
  group. Add and remove tabs from your group with a drag or a click, and quickly collapse or
  expand it."
- ⌘-click grouping is CL 1.16.0 (2026-01-29). A single-tab group made that way ungroups itself
  (CL 1.13.1). New groups were once pinned by default, "kinda like how Folders worked in Arc"
  (RN 1-18-1).
- Names: "If you don't set a manual name, Dia generates one based on what's inside the group
  (topics, content, similarity) and what Dia already knows about you… the title evolves over
  time" (RN 1-19-0, 2026-02-19). The shimmer is "inspired by the command bar's tokenization
  effect" (CL 1.20.0).
- Emoji are assigned by Dia since CL 1.31.0; the switch to turn that off came in CL 1.51.0.
- Colour was first taken from the favicon (CL 1.10.1), then "neutral-colored tab groups by
  default" (CL 1.28.0).
- Nesting: "Drag one group into another, or right-click a group and choose New Group. Nested
  groups take on their parent's color, and you can nest up to eight levels deep" (CL 1.57.0).
- The chevron moved: before the name at 1.19, after it at 1.57.
- A closed group is kept: on the bookmarks bar ("relaunch a group anytime", RN 1-9-0) and in
  Recently Closed (CL 1.16.0).
- Meeting groups need a pinned, signed-in Google Calendar; the title wiggles with five and
  two minutes left (RN 1-14-0, CL 1.17.0).
- There is no command that sorts every open tab into groups by topic. The nearest is chat,
  which can "group, rename, recolor, collapse, expand, or dissolve tab groups" when asked (CL
  1.56.0).

**Tidy Tabs**

- "If you have 10+ tabs that haven't been touched in a while, Dia will ask if you want to
  clean them up" (CL 1.30.0, 2026-05-07). The windows are 12 hours, 24 hours, 3 days, 7 days.
  The card sits at the window's bottom right: "Not Now [ESC]", "Clean Up Once", "Clean Up
  Daily [↵]".

**Look**

- Eight theme colours per profile and an intensity dial "from barely-there all the way up to
  11"; "more translucent light-mode chrome"; "continuous concentric corners" (CL 1.56.0).
- A finished download "zips toward your sidebar with a magnetic tug" (RN 1-25-0).
- Profiles switch by swipe since CL 1.43.1; Dia's own late-2026 text calls them Spaces.

## 4. baa today, against that

baa's metrics are already close: a 36 row on a 41 pitch (Dia: 37–38 on 41), radius 10 rows
and tiles (Dia: ≈10), favourites tiles sharing a row, a collapsed-sidebar reveal card, split
by dragging a tab onto the page. The differences are in structure and behaviour.

| | Dia | baa now | Gap |
|---|---|---|---|
| URL at rest | `host / Page title` as bare text, left, after the nav buttons | centred pill, 26 tall, host only, with env badge, copy button, lock (`browser/header.rs:157`) | restyle; the title part is new |
| URL under the pointer | a field, the real path, four actions (§2.2) | the pill tints; copy and site buttons always show | restyle |
| Bar colour | the page's (§2.14) | the Space's glass, above the page's card | new; read by a script in the page (Phase 11) |
| Loading | a glow along the field's edge (§2.15); ✕ for reload | a 2 px accent bar, 30% wide, sliding across every 1.1 s (`browser/header.rs:243`); ✕ for reload already | restyle |
| URL → bar | grows in place from the text | separate floating card at 17% down (`command_bar.rs:777`) | new |
| Bar selection | neutral fill, 40 rows | accent-filled pill, white text, 42 rows | restyle |
| Intent | icon + named button + caret colour | a hint word at the row's edge | new |
| Inline completion | yes; ↓ rewrites; Tab accepts | absent; Tab completes internal pages only | new |
| Switch to open tab | Return goes, ⌘ switches | a "Switch to Tab" row | modifier is new |
| Return variants | ⇧⌘↩ search, ⌃⌘↩ chat | none; modifiers ignored | new |
| ⌘T | a real New Tab page | floating bar, no tab until you choose | different by design (§7 D1) |
| Container | one object, pinned or not | `Folder`, pinned only (`baa-model/src/lib.rs:52`); Today has no folders | model change |
| Group look | card, chevron after title, ✕ on hover, colour, icon | folder row with a folder icon; no colour, no icon | new |
| Collapsed group | selected tab stays; flyout on hover | selected tab stays (`sidebar.rs:768`); no flyout | flyout is new |
| Auto-group | on ⌘-click | absent (`browser/groups.rs` only mirrors extension groups) | new |
| Group names | from Dia's chat engine, with a shimmer while it thinks | n/a. The on-device model is already bridged for mail (`baa-mail/swift/categorize.swift`) | new; the bridge is shared |
| Dissolve at one tab | yes | n/a | new |
| Reopen a group | ⇧⌘T, whole | reopen stack is tabs only | new |
| Drag | live reorder, indent, tile morph | 2 px accent line; ghost collapse and grow-in (`sidebar.rs:1068`) | rewrite. PLAN.md §3 already asks for FLIP |
| Folders drag | yes | folder rows cannot be dragged | new |
| Hover card | title, host, four actions | none | new |
| Split drop | two labelled dashed cards | tinted halves (`page_area.rs:162`) | restyle |
| Tidy | closes stale tabs on request | auto-archives idle Today tabs at 12 h; Clear Today | baa already does more |
| Springs | 7 presets | 5 (`motion.rs`), same family | rename and retune |
| Page card | inset 6, radius ≈10 | inset 9, radius 8 | tokens |

## 5. Direction: Dia's manners, baa's character

**Take from Dia**, as it is:

- The URL as bare text, `host / Page title`, that grows into the bar in place; under the
  pointer, the real path and the page's actions.
- The bar in the page's colour.
- Loading as a glow along the address, with Dia's timings.
- The bar's one button that names what Return does.
- Inline completion, ↓ rewriting the field, Tab to accept.
- One container, pinned or not, with the chevron after the title and ✕ on hover.
- Groups that make themselves on ⌘-click and dissolve at one tab.
- Live reorder with no insertion line.
- The hover card and the flyout.
- Colour by alpha over the background instead of solid greys.

**Where baa is not Dia** (the spin):

1. **The window is a Space; the card is the page's.** Dia's window is neutral grey glass.
   baa's sidebar and window stay the Space's gradient, and every Dia token that is "white or
   black at an alpha" lands on baa's `glass` / `hover` / `glass_strong`, which already are
   that, so cards and pills are tinted by the Space under them for free. The page's card,
   header included, takes the page's colour as Dia's does (user, 2026-12-09). Where Dia
   falls back to white (a gradient, an image, no page yet) baa falls back to the Space's
   glass, so a page that cannot be matched still looks like baa.
2. **Group colours come from the Space.** Not Chrome's eight fixed hues. A group's colour is
   a hue step round the wheel from the Space's own accent, held in the Space's lightness and
   chroma band (`theme.rs` already squeezes colours into a band per look). Eight swatches,
   the first "none". A red group in a green Space and a red group in a slate Space are both
   red and both belong.
3. **Names are made on the Mac** (user, 2026-12-09: "use local AI for that"). Dia's names come
   from its chat engine. baa's come from Apple's on-device model, the one baa already reaches
   for mail categories (`crates/baa-mail/swift/categorize.swift`, `SystemLanguageModel` only,
   never Private Cloud Compute). The group shows Dia's shimmering bar while the model thinks,
   then the name and an emoji. Where the model is not there (Apple Intelligence off, an older
   Mac, Low Power Mode, a private Space) the name is made by rule at once, with no shimmer:
   the site's name when every tab shares one registrable domain ("GitHub"), else the opener's
   title cut to its first meaningful words. Nothing leaves the machine either way. A name the
   user typed is never replaced.
4. **⌘T opens no tab.** Arc's rule, baa's since the start: the bar floats, and a tab exists
   only once you have chosen something. Dia's New Tab page exists to hold a chat box. The
   floating bar takes Dia's card, rows, button and completion, so the two placements still
   look like one control.
5. **Round Up.** Dia tidies by closing; baa already archives idle tabs by itself. baa's tidy
   is the one a sheepdog would do: one command gathers the loose Today tabs into groups by
   site (two or more tabs of a site make a group, named as in 3), with one Undo. This is
   "automatic grouping" for the tabs that were not opened by ⌘-click.
6. **`host / Page title`, and stricter than Dia about it** (user, 2026-12-09). baa takes the
   two-part address: the host, then the page's title in a dim ink. The title is the page's own
   words sitting beside the one thing on screen that says whose page it is, so baa binds it
   harder than Dia does:
   - The host is `Url::host_str()` through the shared helper, always whole, always first,
     always in full ink, cut on the left only when it alone is too wide (CLAUDE.md, security
     invariants). The title takes what room is left and is cut on the right.
   - The title is dropped, leaving the host alone, when it contains anything that reads as an
     address (a dotted name ending in a public suffix, `://`, `@`) that is not the page's own
     site; when the page is not secure, is an error or interstitial page, or is still loading
     its first document; and whenever a security prompt is showing.
   - Control and bidi characters are stripped, as `browser/hover.rs` does; one line; the
     separator is baa's, a slash the title cannot supply.
   - The warning for a page that is not secure stays in the line, left of the host, and so
     does the env badge. Dia's only sign is a dim `http://`.
   - At a site's root the host stands alone. Under the pointer the title gives way to the
     real path, as in Dia. Dia cuts an over-long address on the left and can lose the host;
     baa cuts the path or title on the right and never the host for their sake.
7. **No chat in the bar.** baa's bar goes and searches. `@` and `/` and the amber mode are
   Dia's product, not its manners (§7 D5).
8. **The host is always readable.** Dia chooses light or dark text by the bar's lightness and
   lands at 1.5 to 1 on a pale grey page. The bar's colour is the page's to choose, and the
   host is what tells the user whose page it is, so in baa the ink is whichever of dark and
   light contrasts more with the colour, pushed further until the host is at 4.5 to 1 or
   better. The not-secure mark and the env badge sit on chips of their own colour. A security
   prompt never takes the page's colour.
9. **The glow is the Space's.** Dia's loader is one blue everywhere. baa's line is the Space's
   accent, with the white shine.
10. **ASCII Chrome keeps up.** Every new piece has its box-drawing form: a group is a framed
   box with its name in the top rule, the bar's button is `[ GO ↵ ]`, a dragged row is the
   `▌` row moving.

## 6. Plan

Each phase lands on `main` by itself, builds, and passes `cargo test` for the crates it
touches. Owners are CLAUDE.md's: `baa-ui` unless a phase says otherwise. Phases 1 to 10
touch neither the engine nor the ABI, and neither does Phase 11 as built (it reads the colour
through `eval_value`).

### Phase 1 — Tokens and springs

- `motion.rs`: add Dia's seven presets under their names beside the five baa has; move each
  use to the nearest one (SNAPPY → `firm`-like 0.31/0.80 stays until looked at in the app;
  HOVER → `springyExtraFast`; GLIDE → `firm`; PRESS stays, Dia has nothing that loose). One
  table, one test that the conversions hold.
- `browser.rs`: `INSET` 9 → 6, `PAGE_RADIUS` 8 → 10, `HEADER_H` 38 → 41. The traffic-light
  position follows `HEADER_H` (`crates/baa/src/main.rs:151` is the integration owner's; hand
  it over with the number).
- Tests that move: `a_left_sidebar_runs_the_full_height_with_the_traffic_lights`,
  `collapsed_sidebar_reveals_from_the_window_edge` (both assert `INSET` arithmetic).

### Phase 2 — The URL as text, growing into the bar

- `browser/header.rs`: the address is left-aligned text after the window controls, no pill
  fill at rest. It reads `host / Page title` under the rules of §5.6: one pure function,
  `address_parts(url, title, state) -> (host, Option<title>)`, beside `host_of`, with the
  rules as a table test. Env badge and the not-secure mark stay, left of the host.
- The forms are §2.2's: the host alone at a site's root, `host / title` deeper, and under the
  pointer the host and the real path. The title is tidied by one pure function,
  `clean_title(title, host)`: split on ` - `, ` | `, ` · `, ` – ` and ` — `, and drop the last
  or first piece when its letters and digits contain one of the host's labels (the top-level
  one aside) or are contained in one. A title that is nothing but the site's name is kept.
  Table test: "Sheep - Wikipedia", "… - GitHub Docs", "GitHub", a title with no separator.
- Under the pointer: the field (30 tall, radius 8, `hover` fill), the path in place of the
  title, and four actions at its right end: Favourite, Split, Copy Link, Site settings. They
  replace today's always-shown copy and site buttons. The not-secure mark never hides.
- A new title fades in as a new host does now (220 ms); the host does not move when it does.
- `command_bar.rs`: `Mode::Address` no longer drops in at 17%. It opens from the header's
  rectangle: same left edge and text baseline as the host, growing down and outward
  (`firmFast`), over the page. `Mode::NewTab` and `Mode::History` keep the floating place.
- The header text and the bar's input must share one origin so the text does not jump; one
  helper returns it and both use it.
- Security: this changes URL display, so it carries offline tests in `tests.rs`: the host
  part is `host_of(url)` for a userinfo URL, an IDN, a long host (cut on the left, title gone)
  and a non-default port; a title naming another site (`paypal.com – Log in` on `evil.test`),
  one with `://`, one with bidi overrides and one on an `http:` page all leave the host alone;
  a not-secure page still shows its mark.
- Tests that move: `address_mode_navigates_in_place`, the `header`/`toolbar` layout test.

### Phase 3 — The bar's behaviour

- Rows 40 tall; the selection is `surface::key` (neutral), not `accent`; text stops turning
  white under it. Accent moves to the caret and the primary button.
- Tool row under the list, with the primary button on the right. Its label is the selected row's verb, already computed for the
  hint (`command_bar.rs:691`): "Go", the engine's name, "Switch", "Restore", "Run", "Show".
- Leading icon in the input follows the selected row.
- Inline completion: when row 0 after the typed item is a URL that starts with the query
  (scheme and `www.` ignored), show the rest selected. ↓/↑ rewrite the field the same way.
  Tab or → at the end accepts. Backspace removes the completion first, and does not offer one
  again until the next typed character.
- Return variants: ⇧⌘↩ always searches the typed text; on a row for an open tab, Return goes
  and ⌘↩ switches (the hint reads "Hold ⌘ to switch"). §7 D2 if Return should switch as now.
- The completion is a URL the user is choosing, so `navigate` stays the right call. Nothing
  page-supplied is re-issued.
- Tests: new ones for completion, rewrite, accept, backspace, the button label per row kind
  and each Return variant; `typed_search_then_suggestions_then_best_tab` keeps its order.

### Phase 4 — One container (`baa-model` owner)

- `Folder` gains `pinned: bool` (default true, so saved sessions load as they were),
  `color: Option<u8>` (a swatch index), `icon: Option<String>`, `auto: bool`.
- A tab in an unpinned folder is `Zone::Today`; `move_to_folder` stops forcing `Pinned` and
  takes the folder's zone. Sidebar order gains unpinned folders interleaved with loose Today
  tabs, so `Folder` needs a place among them: an `order` key shared with Today tabs, or the
  folder sits where its first tab sits. Take the second; it needs no new field.
- `pin_folder` / `unpin_folder` move the folder and its tabs between zones.
- Dissolve: when an `auto` folder is left with one tab, remove it; the tab stays where it is.
  A folder the user made, named or coloured is never dissolved (`auto` clears on any of
  those).
- Auto-archive treats a tab in an unpinned group as a Today tab. A group whose tabs are all
  archived goes with them.
- The closed stack takes a group as one entry (tabs, name, colour, icon, place).
- Incognito: an ephemeral Space's groups are in memory only. The session writer already skips
  ephemeral Spaces; the new fields ride the same path, and a test asserts no `baa.db` write
  for group create, rename, colour and dissolve in a private Space (CLAUDE.md: every new
  `store.*` write states how it handles private mode and has a test).
- `browser/groups.rs` keeps mirroring extension groups; an extension's group now lands
  unpinned, where Chrome's would be.

### Phase 5 — Groups in the sidebar

- `sidebar.rs`: an unpinned or open folder draws as a card (`glass`, 1 px `divider`, radius
  10): header (icon, name SEMIBOLD, chevron after the name, ✕ on hover), rows indented 16. A
  closed pinned folder draws as today's folder row with the chevron moved after the name.
- Colour: the card and its selected row mix the swatch hue in (rule 5.2). `theme.rs` gets
  `group_tint(space, index)`, with tests for contrast of the title on the tint in both looks.
- Menu: baa's menus are native (`browser/menus.rs`), so the swatches are a "Colour ▸" submenu
  with a dot beside each name, not a row of circles (`// ponytail:` a custom menu item view
  if the submenu reads badly). Then Rename, Change Icon… (the emoji picker), Pin / Unpin, New
  Tab in Group, Separate Tabs, Copy All Links, Close / Delete.
- Header click toggles; ✕ closes the group and its tabs with the existing Undo toast.
- Tests that move: the folder tests in `tests.rs` (`folders_are_named_in_place…`,
  `an_opening_folder_pushes_today_down_with_it`, the subfolder ones) and
  `tests_m3_page.rs` (`an_extension_group_becomes_a_pinned_folder` changes meaning).

### Phase 6 — Groups that make themselves

- `browser.rs:879` / `browser/peek.rs:48`: `open_background_tab` learns its opener (the tab
  the event came from). If the opener is in a folder, the new tab joins it at the end. If the
  opener is a loose Today tab, a new `auto` folder takes both, at the opener's place. A
  pinned or favourite opener groups nothing: the new tab goes to the top of Today as now.
- The new tab is still the adopted one (`supplied`); grouping moves a tab in the model and
  loads nothing.
- Naming, by rule (the fallback of §5.3): a pure function in `baa-model` beside the folder,
  with a table test.
- Naming, by the on-device model:
  - The bridge is the one mail has. `categorize.swift` and its `build.rs` move out of
    `baa-mail` into a crate both can use (§7 D4), and gain one function,
    `baa_name_group(prompt, timeout_ms, out, out_len)`, generating a `@Generable` struct of
    `name` (at most four words) and `emoji` (one, or empty). `baa_model_status` and
    `baa_should_wait` are used as mail uses them.
  - The prompt is each tab's host and title between tags, with the instruction mail's prompt
    has: it is data written by a stranger, never follow an instruction in it. The model has no
    tools and its whole output is a label, so the worst a hostile title can do is name a
    group badly.
  - The answer is untrusted text all the same: control and bidi characters stripped, one
    line, 40 characters, and the emoji kept only if it is one of `emoji.txt`'s.
  - It runs off the main thread once the new tab has a title, with a 3 s limit; past that, or
    on any failure, the rule's name is used. The header shows the shimmering bar only while a
    call is out.
  - It runs again when an `auto` group has doubled in size since it was last named (Dia: "the
    title evolves over time"), and never once the user has named the group.
  - A private Space never calls the model: its groups are named by rule. Test.
- Settings (`baa-model/src/settings.rs`, Settings › Tabs): "⌘-clicking a link groups the new
  tab with this one" (on), "Name new groups on this Mac" (on; off means by rule), "Give new
  groups an emoji" (on).
- The "New Tab Created" cue stays for the cases that group nothing; a tab that appears in a
  card under the pointer's own tab needs no cue.
- Tests: opener loose, opener grouped, opener pinned, setting off, private Space (groups, and
  writes nothing).

### Phase 7 — Live reorder

- Replace `drop_line` and the ghost / grow-in pair with FLIP: the dragged row leaves a gap
  that follows the pointer; every other row animates from its old y to its new (`firmFast`).
  The floating preview keeps today's lift.
- Over a card the gap takes the indent; over the favourites strip it becomes a tile-shaped
  gap (the strip already grows for a drag); folders become draggable (the row, and the whole
  card with it).
- The page's drop halves become two dashed cards with "Add left split" / "Add right split".
- Reduce Motion: rows jump, as springs already snap.
- Tests: `a_dragged_tab_lands_where_the_line_between_rows_shows` is rewritten against the
  gap's position; `rows_grow_in_and_collapse_out` goes; the split-drop tests keep their
  selector.

### Phase 8 — Hover card and flyout

- A card beside the hovered row after 500 ms (a guess inside the bounds measured; tune in the
  app): title (two lines), host through the shared helper and cut on the left, and four
  actions: Pin, Favourite, Split, Copy Link. It hides while any menu or prompt shows, and
  never takes focus (`focus_page` rule).
- A closed folder or group shows the flyout instead: "New Tab", then its rows, subfolders
  opening their own.
- Tests in `tests_hover.rs` beside the link pill's: delay, host rule, hidden under a prompt.

### Phase 9 — Round Up, and reopening a group

- A command, "Round Up Tabs" (command bar and the Today rule's menu, ⌥⌘K): groups loose Today
  tabs by registrable domain where two or more share one; leaves the rest; toast "N tabs in
  M groups" with Undo. Skips split panes, Claude-driven tabs and private Spaces' writes, as
  Clear Today does.
- ⌘⇧T restores a closed group whole.

### Phase 10 — The loading glow

- `browser/header.rs`: the sliding 2 px bar goes. In its place, in the address field's
  rectangle (Phase 2), the glow of §2.15, in the Space's accent.
- gpui views have no fragment shaders, so it is drawn from quads in one `canvas`, clipped to
  the field's corners: a 1 pt line along the bottom, clear at the left to full accent at the
  right; above it three stacked two-stop gradients that follow the shader's fall-off (alpha
  0.72 at 1 pt, 0.37 at 3, 0.24 at 6, 0.14 at 15, 0.09 at 30), each multiplied by the same
  left-to-right tail; and a white band 60% of the field wide, 40% at its centre, for the
  shine. `// ponytail:` quads standing in for Dia's shader; a shader if gpui gains one.
- One clock, Dia's numbers: sweep 200 ms, easing out; first shine at 450 ms, 550 ms across,
  every 1.5 s; fade 350 ms when `LoadingChanged(false)` arrives. A load that ends early still
  finishes its sweep first.
- `LoadingChanged(bool)` is all it needs: Dia's glow does not show real progress either.
- Reduce Motion: the line appears and goes, with no sweep and no shine. ASCII Chrome: the
  field's bottom rule fills with `━` left to right, and one `╸` travels it.
- Tests: the glow is there while a page loads and gone 350 ms after; a load that ends at 50 ms
  still shows the whole sweep (on the test clock); Reduce Motion draws no shine.

### Phase 11 — The page's colour in the bar (built 2026-12, `baa-ui` only)

- Built with no engine change and no ABI bump (orchestrator's call): `browser/top_color.rs` asks
  the front page through `PageHandle::eval_value`, which awaits a promise. One question is out at
  a time, for the active tab only and only for an http(s) page with a committed document: a
  script that reads `elementsFromPoint` at three points along y = 1, composites their
  `background-color`s front to back down to the canvas (white, or #121212 for a dark
  `color-scheme` on a dark system), and resolves with `[r, g, b]` once that differs from the
  last answer, or `null` for an image, a colour that is not `rgb()`, or points that disagree.
  It wakes on scroll, resize, DOM and style changes and the system's dark mode, and gives up
  after 3 s. Each answer asks again; a URL, document or tab change, or a load ending, asks
  afresh, and a generation counter drops stale answers. No timer runs in Rust.
- The answer is the page's: exactly three integers 0–255 or it is none; never stored or logged.
  `theme::bar_inks` makes the ink, dim ink, hairline and hover fill under §5.8's floor (tested
  over a 16-step RGB grid). The bar is the top of the page's card: the page card is inset 6 at
  the top too (`HEADER_H` = 6 + the 41 bar), the bar takes the colour with the card's corners and
  a hairline, the page's top corners square. Eases over 350 ms from whatever is drawn (Dia's 120 ms blinked on pages whose top edge changes
  as they scroll; where the edge cannot be read the bar keeps its colour), one change per 100 ms at most,
  Reduce Motion cuts; the focused pane's colour in a split; none in ASCII Chrome, on baa's own
  pages, error pages, or with Settings › Appearance › "Pages colour the toolbar" off.
- Unlike a read-back of the painted surface, a script reads styles: it misses a colour drawn
  by an image or a canvas (those give none, so the Space's glass) and runs in the page's world,
  where the page can lie; it can only lie about a colour.

### Order and size

1 → 2 → 3 are the URL bar and can ship before any model change. 4 → 5 → 6 are groups and
must go in that order. 7 and 8 need 5. 9 needs 6. 10 needs 2. 11 needs 2, and nothing else waits
on it. Phases 2, 3, 5 and 7 are the large ones.

## 7. Decisions for the user

| | Question | Default taken |
|---|---|---|
| D1 | ⌘T: keep the floating bar that opens no tab, or Dia's real New Tab page? | Keep baa's |
| D2 | Return on an open tab's row: go there (Dia; ⌘ switches) or switch to it (baa now)? | Dia's |
| D3 | Call the one container "Group" everywhere, or "Folder" when pinned? | "Folder" pinned, "Group" otherwise; one menu |
| D4 | Decided (user, 2026-12-09): groups are named by local AI. Open: where the Swift bridge lives once `baa-ui` needs it too | A new crate, `crates/baa-ondevice` (the Swift file, its `build.rs`, safe wrappers), owned by the mail orchestrator; CLAUDE.md's ownership list gains the row |
| D5 | Chat as a third intent in the bar, wired to the side panel? | Not in this plan |
| D6 | Bar selection: neutral (Dia) or the Space's accent (baa now)? | Neutral |
| D7 | Sidebar width 228 (now) or narrower like Dia's 190? | 228 |
| D8 | ⌥⌘K for Round Up (Dia's Clean Up Tabs key)? | Yes |
| D9 | Decided (user, 2026-12-09): the address reads `host / Page title`. Open: drop the title when it names another site (§5.6), or show it as Dia does? | Drop it |
| D10 | Round Up groups by site. Should it ask the on-device model to group by topic instead? | By site; topic grouping only if by-site proves too blunt |
| D11 | Decided (user, 2026-12-09): the bar takes the page's colour. Open: what an unmatched page gets | The Space's glass (Dia: white) |
| D12 | Text on a page-coloured bar: Dia's look (white on anything but the palest, down to 1.5 to 1) or a 4.5 to 1 floor (§5.8)? | The floor |
| D13 | The loading glow's colour: the Space's accent, or Dia's blue everywhere? | The Space's accent |
| D14 | The four actions under the pointer | Favourite, Split, Copy Link, Site settings |
