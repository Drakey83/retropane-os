# LegacySync's app on the X51v (R940)

2026-12-21. The first three mock-ups were turned down on 2026-12-25:
they did not follow the design language. This page is what was
wrong, what others do, and what ours does. The PC's window is
[legacysync-window.md](legacysync-window.md).

## What was wrong with the first three

Held against [full-screen-apps.md](full-screen-apps.md) and
[design-language.md](design-language.md): no three-dot key; tabs at the top
of the page, not along the foot; "Sync" on the left softkey, where Back is
in every app, and "Menu" on the right; no hero, nothing drawn, only words
in cards; Weather's tint, not one of its own; and numbers the app could not
have (songs counted as synced, though music goes over in drive mode).

## What others do (findings, not the answer)

| | Its first screen | What we take, what we leave |
|---|---|---|
| ActiveSync on Windows Mobile 5 | The link's state in words, the last sync's time, Sync and Stop | The one question it answers. Left: it never named the PC, the way it was reached, or what failed |
| Fitbit's device page (2025) | A large picture of the device; battery, last sync and the link's state under it; Sync now in a corner | The picture as the hero, the state beside it |
| Google's offline and sync guidelines | Separate marks for offline, syncing, done and failed; offline is not shown as an error; changes are said to be kept and sent later | "3 changes kept, sent when it's back": amber, never red |
| Atlassian's apps | A mark that waits, turns while syncing, and goes away when done | The same three states |

Sources: [Google's Open Health Stack guidelines](https://developers.google.com/open-health-stack/design/offline-sync-guideline),
[Android Authority on Fitbit's page](https://www.androidauthority.com/fitbit-app-new-settings-page-3567716),
[Atlassian](https://www.atlassian.com/engineering/).

## Ours

- **It answers "is everything on both?" at a glance**, then "what moved?",
  then "what does my PC do for me?".
- **It names the PC, the way there and the part that failed.** ActiveSync's
  "Not connected" said none of them.
- **Syncing stays automatic** (R826). Sync, on the right softkey, is for the
  impatient. Stopping is in
  the three-dot menu's Settings.
- **It shows only what it does:** calendar, contacts, tasks and notes over
  the link; Spotify and recordings through the PC. Nothing else on the
  X51v waits on it.
- **The frame is every app's:** the band with its live line and three dots,
  a hero, the content box, tabs along the foot where there are views, Back
  left, the D-pad on every row and tile.
- **Its tint is the identity lime**, the muted form of ActiveSync's green
  ball; no other app has it and its light twins are already made.
- **Cost:** kit parts, the shipped icons and at most two pictures made once.
  No polling: the link says when something changed.

"Sync" joins the right softkey's words in design-language.md: it is this
screen's one job and no word there says it.

## The three layouts (`RP_PREVIEW_ONLY=r940 cargo xtask ui-preview`)

| | Hero | Under it | Tabs |
|---|---|---|---|
| **A, The link** | The X51v and the PC drawn, the way between them lit, broken while the PC is away | The four apps as icon tiles; Spotify through the PC | none: one page |
| **B, The ring** | Tasks' and Calendar's ring: how many of the four apps are up to date | Came in, went out, waiting; a row for each app | Sync, Through PC, History |
| **C, The day** | The last sync's time large, as Weather's temperature | The day as a ribbon, a mark for each sync; what each moved | Today, What syncs, Through PC |

Each was drawn with the PC there and away, in both looks.

**The pick, 2026-12-25: A, The link**. The X51v on it is now LegacySync's
own drawing, measured on the photo of the X51v, small, with a Today screen
on its display (`tools/mockups/x51v_small.py`): the PC's window and the X51v
show the same machine. In the OS it lives in the image, never on the card,
at 16 bits and packed (84 x 140: 23.5 KB before packing), its bytes won back
elsewhere (kit 20's size is the yardstick; over it only by approval for that
one thing, 2026-12-25).

## As built (2026-12-26, kit 22; host-tested, not run on the X51v yet)

`apps/legacysync`, opened from Settings > Connections (its setting under
YOUR APPS). The page is the picked picture, held to it pixel by pixel in
both looks by `the_app_is_the_picked_picture`.

**Its icon** is the pick of 2026-12-26, B, the round green arrows ([the
three](mockups/r940/icon-abc.png)), our own drawing
(`tools/mockups/icon_drafts_9c_legacysync.js`), at 64, 48, 32 and 24 px in
the icon files. It took the column of an icon nothing used ("Web page"),
since a 29th would not fit the shell's 256 KB answer. It is on Applications
in Reader's place and on Classic's first desktop in My Device's, both only
"Not yet" (R1231), and in Classic's Start under Programs. A desktop the
user arranged before comes back cell for cell.

| | Then | Ours |
|---|---|---|
| What waits | ActiveSync walked every record against a table of its last state | The record log's own order: a record whose newest copy lies past the place the PC is known to have (`Store::moved_since`), counted only when the records change |
| How the page stays right | "Connected", asked by a clock | The OS says when something changed; the app asks once. Nothing is asked between |
| What is wrong | "Not connected" | The one thing missing: no network, the PC not found, a radio station on the one connection, no PC yet |
| Its pictures | Files read as the page opens (two icon packs, 360 KB) | In the program, 16-bit color, packed, unpacked straight into the slot with no buffer between; the slots are ones other apps' covers have, so no RAM of its own |

**With an older LegacySync on the PC:** all of it works but the PC's name,
which older ones don't say: the page then reads "Your PC has everything".
**With none, or away:** what waits is counted and said, nothing else on the
X51v waits. After a restart, until the PC is met once, the count isn't
known, and the page says with no number.

**Setting:** Sync, "As things change" (the start) or "Only when I tap Sync".
Which of the four sync is not a setting: LegacySync keeps all four the same.

## Build list

| Item | From | Status | Code |
|---|---|---|---|
| The page, layout A, in both looks | 2026-12-25 | built | apps/legacysync/src/lib.rs, xtask/src/legacysync_look.rs |
| The X51v drawn on it | 2026-12-25 | built | apps/legacysync/src/art.rs |
| How the PC is reached: the dock, home Wi-Fi, the internet | sheet | built | apps/legacysync/src/lib.rs, shell/player/src/live.rs |
| The one part that is missing, named | sheet | built | apps/legacysync/src/lib.rs, apps/api/src/synced.rs |
| What waits, counted by kind and said to be kept | sheet | built | shell/pim/src/store.rs, apps/legacysync/src/lib.rs |
| What the last sync brought in and sent, by kind | sheet | built | shell/player/src/live.rs, apps/legacysync/src/lib.rs |
| What runs through the PC: Spotify, recordings | sheet | built | apps/legacysync/src/lib.rs |
| The PC's name | sheet | built | pc/legacysync/src/stream/link.rs, shell/player/src/stream.rs |
| Sync as things change, or only by hand | sheet | built | apps/legacysync/src/lib.rs |
| An icon on Applications, Classic's desktop and Start (B, the green arrows) | 2026-12-26 | built | apps/home/src/lib.rs, apps/classic/src/lib.rs |
| The VPN page (R1145, A) | 2026-12-25 | blocked: owner 2026-12-31 put off: the drivers and the battery come first; its look is decided (R1145) | |

## WM parity

ActiveSync's own screens on the X51v. The state, Sync and Stop are from R940's row; the
schedule from the Windows Mobile makers' manuals ([Toshiba
e800](https://www.manualsdir.com/manuals/26318/toshiba-pocket-pc-e800.html?page=63), [Asus
M930](https://www.manualslib.com/manual/373735/Asus-M930.html?page=73)); what syncs from
ADR-0028; the check boxes from HTC's
([Pure](https://www.manualslib.com/manual/359405/Htc-Pure.html?page=107), a newer Windows
Mobile than the X51v's 5.0). The rows marked * are from memory, no source found (searched
2026-12-26): R1232 checks them on the X51v's Windows Mobile. What the PC's side did is
ADR-0028's.

| Windows Mobile | Where | Status | Code |
|---|---|---|---|
| Connected or not | ActiveSync's screen | built | apps/legacysync/src/lib.rs |
| When it last synced | ActiveSync's screen | built | apps/legacysync/src/lib.rs |
| Sync now | ActiveSync's screen | built | apps/legacysync/src/lib.rs |
| Stop a sync under way (ours stops syncing by itself, in Settings, but not one that has begun) | ActiveSync's screen | blocked: owner 2026-12-31 put off: the drivers and the battery come first | |
| Each kind with its own state * | ActiveSync's screen | built | apps/legacysync/src/lib.rs |
| Calendar, contacts, tasks and notes synced | What syncs | built | shell/pim/src/store.rs, shell/player/src/live.rs |
| Which kinds sync, a check box each; Favorites and Files only from the PC | Menu > Options | blocked: owner 2026-12-31 put off: the drivers and the battery come first | |
| Files synced (R828, built on its own branch, not joined) | What syncs | blocked: owner 2026-12-31 put off: built on its own branch, not joined; the drivers and the battery come first | |
| The browser's favorites synced (no browser yet) | What syncs | blocked: owner 2026-12-31 put off: there is no browser yet | |
| E-mail synced | What syncs | blocked: owner 2026-12-11 mail waits on the turnkey sign-in work (R642's TLS needs the yes) | |
| A company's Exchange server as the source * | Menu | blocked: owner 2026-11-15 sign off without it: Exchange and online accounts need an app registration and accounts only the user can create, and a server to test against | |
| Sync by itself, as items arrive | Schedule | built | apps/legacysync/src/lib.rs |
| Sync by hand only | Schedule | built | apps/legacysync/src/lib.rs |
| Every so many minutes, peak and off-peak hours apart (ours sends a change as it happens, with nothing to time) | Schedule | built | shell/player/src/live.rs |
| Connect over Bluetooth | Menu | blocked: owner 2026-12-31 put off: the drivers and the battery come first | |
