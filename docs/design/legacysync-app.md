# LegacySync's app on the X51v (R940)

The owner, 2026-12-21: "should there be a LegacySync companion app that
runs on the Axim". The first three mock-ups were turned down on 2026-12-25:
"LegacySync didn't look at our design language app". This page is what was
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
  impatient. Stop and what syncs are in the three-dot menu.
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

**The owner's pick, 2026-12-25: A, The link**, "but make the generic PDA
look like a Dell X50v/X51v". The X51v on it is now LegacySync's own drawing,
measured on his photo of his X51v, small, with a Today screen on its display
(`tools/mockups/x51v_small.py`): the PC's window and the X51v show the same
machine. In the OS it lives in the image, never on the card, at 16 bits and
packed (84 x 140: 23.5 KB before packing), its bytes won back elsewhere (kit
20's size is the yardstick; over it only by the owner's yes for that one
thing, 2026-12-25).
