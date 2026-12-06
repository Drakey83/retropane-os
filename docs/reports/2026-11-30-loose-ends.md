# Loose ends, 2026-11-30 (first pass)

The owner, 2026-11-30: "go through the entire project and create a new
session to address any loose ends that we need to continue working on".
This is that session's first pass: repository health done, group 2's state
read row by row, and every ruling waiting on the owner gathered in one sheet
(the end of this page). The triage of all open reminders and the rest of
groups 2 and 3 carry on in the next session (the handoff at the end).

**Gate (`cargo xtask gate`, 2026-11-30):** phases 2, 4, 5: 30 of 30
architectural lines ticked (lifted by the owner); phase 7: 0 of 2; phase 9:
4 of 11; the backlog 24 optimizations (7 ticked, 16 partial, 1 open).

**GitHub, as written (2026-11-30, `git ls-remote origin`):** `main` at
de678cd5 (2026-11-13); `origin/fix/core-apps-2026-11-13` at 952b7bb5. This
branch is 662 commits ahead of `origin/main` and 132 ahead of its own remote
branch. Nothing pushed by this session. GitHub's last workflow runs
(2026-11-14, `main` and `fix/x50v-usb-2026-11-13`) all succeeded; none has
run on this branch's newer commits.

## 1. Repository health

| Row | What was wrong | Now |
|---|---|---|
| R424 | `cargo fmt --all --check` failed on 13 files | 12 formatted (57a1fafd). Left: `drivers/tsc2046/src/lib.rs` (the Half-Life session's paths); `xtask/src/main.rs` and `xtask/src/menu_mockups.rs` are already formatted in the working tree by a session that never committed them (the diff is rustfmt output only, nothing else): question 2 |
| R422 | xtask's mutant list stale | the timer-line mutant rewritten against Game Mode's line; a second stale one found (the sdcard write mutant matched twice since R431's `send`) and anchored. `cargo test -p xtask`: 246 passed |
| R192 | glesfeat G8's mutant "doesn't build" | proven: its guard is a `const { assert! }`, which kills the mutant at compile time; the runner now counts a build stopped only by const evaluation (E0080) as a kill, any other error still a stale mutant; guard test added. `RETROPANE_MUTANT="glesfeat G8" cargo xtask mutants`: killed |
| R427 | the look check's image over rp-today's 928 KiB | the look lines' derived `Debug` replaced by a hand writer (same facts): 963,336 -> 958,192 B. Still 7,920 B over: the look check costs ~10.5 KB over the same replay image, which has ~2.5 KB left. Not part of `cargo xtask ci`. Question 5 |
| R439 | `cardlog` with no argument picked an old log | suspected cause (not proven: no index copy kept): a run made while the PC held the SD card as a drive is numbered from the CF card's runs alone, so the two cards' orders stop comparing. `cardlog` now prints both cards' picks when they differ |
| (new) | the reminders table didn't parse | R427's row was out of order, and R440 was used by the Half-Life crowd work with no row: a pointer row added, its status theirs |
| R196 | 3 commits only on `fix/x50v-usb-2026-11-13` | still so (438d5869, 37450992, a0396973): question 4 |

**`cargo xtask ci` on this PC (Windows):** it stops at fmt until
`drivers/tsc2046` and the two xtask files are settled, so its other stages
were run one by one on 57a1fafd plus this session's later changes:
eol, clippy, lint, gate, reminders, adrs, test, cross, stacks and scope
all pass (a first test run's doctest error was a clash with a build of
mine running alongside; the rerun alone passed). Only fmt fails, on the
files named above. A push needs `cargo xtask ci` passed on
exactly the commit pushed, so no push can happen until question 2 and the
Half-Life session's file are settled.

## 2. The apps bugs found on the X51v

| Row | State |
|---|---|
| R398 Contact's map stuck "Finding the address..." | built 2026-11-24 (the program's question held and sent again, "no link" told, the map asking again; the relay's restart); waits for the next apps kit |
| R399 Calculator's "." | built 2026-11-24 (the field shows what was typed; the big font's point, comma and minus); waits for the kit |
| R415 Ada's address not found | built 183522fb (asked wider: without its street, then its town's first part; test `the_map_asks_wider_when_the_whole_address_finds_nothing`); waits for the kit |
| R416 keyboard DONE | cause found and built 2026-11-24 (keys typed on the pen's lift; a log line per DONE); waits for the kit |
| R420 Contacts' list in 3D | built c39181aa (the letter strip as the list's overlay); waits for the kit |
| R421 the 3D blend at alpha 255 | host model fitted to run P2's words (255 weighs 256; `a + (a >> 7)` ruled out by 0xAA) with a guard test; the QEMU fork's same line and a release still owed (its checkouts hold another session's uncommitted work) |
| R394 the apps kit crash | the log filled before it (fixed 2026-11-24); what the owner saw is owed: question 8 |
| R396 a dropped 2D frame and the plane path | open: needs the plane path's design (retry the compose, or the 2D way for that hand-off); next session |
| R401-R404 Calendar, Tasks, Notes, Contacts import/export and repeat hidden or unlabelled | open: each row names a way; question 7 asks whether they are built as written |

## 3. Owner requests waiting on a build or a design

| Row | State |
|---|---|
| R411 / R243 alarms and sounds | built 67bc8cb2 and ruled in full 2026-11-25; waits for the kit (R243's wider Settings program: R412's shared pages cover the per-app part) |
| R412 one shared menu and settings way | built 17d4ccaf, caf3001d, 6609f5ef (the owner's pick "A: drop from dots"); waits for the kit |
| R414 smooth stylus scrolling | built 2026-11-25 (`rp_app::scroll::List`, Contacts continuous and flung); waits for the kit |
| R417 LegacySync | plan written (docs/design/sync-plan.md): five owner choices, question 9 |
| R413 Wi-Fi sooner | a roadmap ruling: question 9 |
| R142 Light appearance | not built: next session (mock-ups exist: `mockups/light-dark-sheet`, approved) |
| R180 the Classic desktop | not designed: mock-ups first (next session) |

## The owner's question sheet

1. **Push.** Once `cargo xtask ci` passes on this branch, may I push
   `fix/core-apps-2026-11-13` and `backup/main-2026-11-30` (never forced,
   never GitHub's `main`)? Blocked first by questions 2 and the Half-Life
   session formatting `drivers/tsc2046`.
2. **The uncommitted xtask files.** `xtask/src/main.rs` (one `mod` line
   moved into order) and `xtask/src/menu_mockups.rs` (lines wrapped) are
   rustfmt's output only, left uncommitted by another session. Commit them
   as they are? *Recommended: yes; nothing in them changes behaviour.*
   **Answered 2026-11-30:** "Yes, commit them": committed c20e795f; fmt
   now fails only on `drivers/tsc2046` (the Half-Life session's).
3. **`main`.** It is 662 commits behind this branch (since 2026-11-13).
   Merge it up to date now, after the next apps kit proves group 2's fixes,
   or leave it? *Recommended: after the apps kit run, so main holds what
   the X51v has proven.*
4. **R196.** The X50v's three commits: merge `fix/x50v-usb-2026-11-13` into
   main, or copy the three onto this branch? *Recommended: copy them here
   (no conflicts expected; they ride along with question 3's merge).*
5. **R427, the look check's 7.9 KB.** Options (none changes what the owner
   sees): (A) the look-check build leaves out the apps it never opens (it
   drives Weather and Appearance only); (B) rp-today made smaller for every
   build, cold code built for size as R420 did (helps every image; the
   amount isn't known until tried); (C) the loader's 928 KiB image limit
   raised (a loader change and reinstall on both cards). *Recommended: B
   first, A if B falls short.*
6. **R371 and R379, the looks built as recommended.** Group A's Contacts and
   Calendar screens (`target/ui-preview/v3-contacts-*.png`,
   `v3-calendar-*.png`), and Notes' block look A (open sheet, built),
   B (framed) or C (margin) (`docs/design/mockups/notes-blocks/`). Keep
   them, or which to change?
7. **R401-R404, as each row recommends?** Calendar's CALENDARS key on its
   Today tab too; Tasks' REPEAT row beside TIME and the hint naming
   "every"; Notes' Import on its home opening a new note; Contacts' three
   dots given a word. Mock-ups first, then built, in the same apps kit.
8. **R394.** When the apps kit crashed (run today-0012): what was on the
   screen, about when, and what were you doing?
9. **R417 and R413 (docs/design/sync-plan.md "What the owner decides"):**
   the order (the secured link first, recommended); R247 (who registers
   RetroPane with Google); Notes' sync (A Markdown folder, B or D); Microsoft
   registered too or left to Outlook on the PC; and Wi-Fi moved up the
   roadmap.
10. **R126.** Who makes the Vista-style icon set for the Classic desktop:
    you, an artist with permission, or none for now?
11. **R159.** A sheet of radar sources (NOAA MRMS/NEXRAD, Iowa Mesonet,
    RainViewer, others) is owed by Claude before you choose: it comes in
    the next session.

## Handoff to the next session

Carry on in this order: the full `cargo xtask ci` once question 2 is
answered; R421's fork line and release; R396; R401-R404 mock-ups (after
question 7); R142 and R180 mock-ups; R159's sheet; then the triage of the
291 open reminders and the quality audit's open items (close what is done
with its commit, mark stale ones for the owner, list the rest by area),
written into `docs/reminders.md` and a dated note here. Then one apps kit
holding every group-2 fix, with numbered device steps.

## Second pass (2026-11-30, the follow-on session)

**Gate (`cargo xtask gate`):** phases 2, 4, 5: 30 of 30 (lifted by the
owner); phase 7: 0 of 2 (2 partial); phase 9: 4 of 11 (2 partial, 5
open); the backlog 24 optimizations (7 ticked, 16 partial, 1 open).
Nothing pushed to this repository's GitHub; the emulator fork's
`retropane` branch and tag `rp-v0.35.1` were pushed (the fork's release
rule).

| Row | Done |
|---|---|
| R421 | the fork's `m3_blend` weighs alpha 255 as 256 (fork 2556369da8, release rp-v0.35.1, property `mbx-3d-blend255`); emu-gpubench run P2 now holds all eight P2c lines word for word (rp-v0.35.0 fails it at 255, `bf7f3f`); the `moving` guards 5 of 5; the pin bumped (see its commit) |
| R396 | built e43ec236: a dropped frame ends the plane path's compose and commit (`Recovered`, the picture marked not ready, the layer part going ahead), rp-today redraws whole; guard with the model's `full_reads` and `hold`, both endings mutation-checked; the one-refresh trade against ADR-0030 rule 3 is quality audit E6 |
| R401-R404 | mock-ups 948f477d (`docs/design/mockups/r401-r404-sheet.jpg`): R401 and R404 are already covered by R412's menu (caf3001d); R402 (REPEAT row, its sheet, the hint) and R403 (Import on Notes' home) wait for question 7 |
| R142 | closed: the light look was built (f851ff59, 8a806cb2, 236458e9, 5d573e33) and proven (R185's look check, today-0062 run 3; today-0146/0147): the row was stale. ui.md's never-voted L1-L5 extras are R442 |
| R159 | the sheet: `docs/research/sheets/r159-radar-sources.md` (332bbcf4); question 11 can now be answered |

**Still to do, in order:** R180 (the Classic desktop and the Modern /
Classic switch: what one setting changes, how a screen asks, D1-D5, mock-ups
by the device's renderer with options; earlier sketches exist in
`docs/design/mockups/classic-desktop-*.jpg`, 2026-10-30, not drawn by the
renderer); the triage of the 291 open reminders and the quality audit's
open items; then, on question 7's answer, R402 and R403 built and one apps
kit with every group-2 fix (R396 included). New questions for the owner:
R442 (which of L1-L5 to build) and R159's three choices (on the sheet).

## Third pass (2026-11-30, the follow-on session)

**Gate (`cargo xtask gate`):** unchanged (phases 2, 4, 5: 30 of 30; phase
7: 0 of 2; phase 9: 4 of 11; the backlog 24, 7 ticked). Nothing pushed.

- **R180** designed for the owner's votes C1-C10 (243e1c83):
  [../design/classic-desktop.md](../design/classic-desktop.md), mock-ups
  drawn by the X51v's renderer (`../design/mockups/classic/r180-sheet.jpg`).
- **The triage:** [2026-12-01-reminders-triage.md](2026-12-01-reminders-triage.md):
  11 reminders closed with evidence (291 -> 280 open), 3 marked stale for
  the owner's reason, 6 quality-audit items closed, the rest grouped by
  area with an order (the owner's answers first, then one apps kit).
