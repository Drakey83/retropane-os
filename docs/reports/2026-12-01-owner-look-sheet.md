# The owner's sheet: looks and ports only (2026-12-01)

The owner, 2026-11-30: "I will let you make the small decisions, the only
thing I want input on are the look and design of thing and the ports". So
this sheet holds only questions about how something looks or the game
ports. Each has a recommendation; answering "as recommended" to any of them
is enough. Every other question that used to wait on him was decided by
Claude and recorded where it belongs (list at the end).

## Looks

1. **The Classic desktop (R180), votes C1-C10.** The design is in
   [design/classic-desktop.md](../design/classic-desktop.md), with the
   mock-ups on `design/mockups/classic/r180-sheet.jpg`. Recommended: each
   desktop its own program; the switch takes effect at once with a
   cross-fade; bars B4 (blue glass in light, black in dark); Start menu S1
   (Windows Mobile 5's, with a type-to-find line); the large weather widget;
   calm motion; 48 px icons with the label pill; one tap opens; a drop on
   an icon makes room; Classic's task switcher as a glass list and its
   shade opened by a tap.
2. **The Start button's mark (R127).** There are three glass candidates
   (`design/mockups/icon-drafts-device.jpg`): the glass pane R, the orb R
   and the sunrise. Pick one, or ask for more.
3. **The Classic icon set (R126).** Claude's drafted set ships as the
   stand-in. Who makes the final set: you, an artist with permission (Saki,
   author of Vista Inspirate, is the lead, and you would send the request),
   or keep the stand-in for now? Recommended: keep the stand-in until you
   want to ask Saki.
4. **The station on the Weather screens (R157, R158),
   [design/station-everywhere.md](../design/station-everywhere.md).**
   - S1, gauges on Now: A (in the cards' place), B (below the cards) or C
     (your station first). Recommended: C.
   - S2, a tile's chart: A (full screen, like Tempest's) or B (it opens in
     place). Recommended: A.
5. **N1-N4 and the living sky (R163).** Already built behind switches. You
   see them on the next apps kit run and say keep or remove.
6. **Radar (R159), [research/sheets/r159-radar-sources.md](../research/sheets/r159-radar-sources.md).**
   Choose A (RainViewer as now), B (the best open national source,
   RainViewer elsewhere) or C (B plus our own short-term forecast).
   Recommended: B now, C after it.
7. **The apps' screens as built (R371, R379, R401-R404).**
   - Contacts and Calendar group A (`target/ui-preview/v3-contacts-*.png`,
     `v3-calendar-*.png`) are built as recommended.
   - The Notes block look is A (open sheet); B (framed) and C (margin) are
     one setting away (`design/mockups/notes-blocks/`).
   - R402 Tasks' REPEAT row and its sheet, and R403 Notes' home menu with
     Import, are now built (mock-ups `r402-tasks-*`, `r403-notes-home-menu`,
     drawn by the apps themselves).
   - Keep all of these, or which to change?
8. **Light and dark, the switch itself (R442).** Should the change be a
   250 ms cross-fade, and should there be a one-tap Light/Dark toggle in
   the notification shade? Recommended: yes to both. (The role table and
   its build checks, Auto by sunrise and sunset, one day/night clock, and
   old programs following the mode were decided by Claude, as ui.md
   recommended.) **Added 2026-12-01:** where the fixed schedule goes.
   Weather settings' Appearance row is a three-way switch (Light, Dark,
   Auto). The schedule could be a fourth segment, "Times", that opens two
   time rows under it (Light from, Dark from), or Auto could open a small
   sheet with "By the sun" and "Set times". Recommended: the sheet under
   Auto, which keeps the row as it looks now. (Built since: the build
   check as a test on real pixels, and the one day/night clock.)
   **Mock-ups (drawn by the shell's own code, 2026-12-01), light and dark:**
   - **A, a fourth segment:** Auto, Times, Light, Dark; with Times lit,
     two rows under it, Light from 7:00 AM and Dark from 7:00 PM, each
     opening a time picker.
     [light](look-sheet-2026-12-01/look8-a-times-segment.png),
     [dark](look-sheet-2026-12-01/look8-a-times-segment-dark.png).
   - **B, a sheet under Auto (recommended):** the row unchanged; tapping
     Auto again opens a small sheet over the rows below: By the sun (with
     today's times, here 7:52 AM and 6:02 PM) or At set times (7:00 AM and
     7:00 PM, each changeable).
     [light](look-sheet-2026-12-01/look8-b-auto-sheet.png),
     [dark](look-sheet-2026-12-01/look8-b-auto-sheet-dark.png).

   A's segments get narrower (four in the same width) and the list two
   rows longer whenever times are on; B keeps the screen as it is, and
   the sun's times are shown where you choose, so Auto is never a mystery.
9. **An old forecast says how old it is (R155, point 4).** The forecast
   is now kept on the card, so a start with no dock shows the last real
   one instead of a stand-in. When it is older than your refresh setting,
   the hero could say so in one small dim line under the place, "Updated
   3:40 PM" (in the hero's own font and dim colour; nothing changes while
   it is fresh). The other way is no line, with the Weather app's header
   time (already there) as the only place it shows. Recommended: the
   line, because the hero is what you see first and a stale temperature
   should never pass for now. **Mock-ups (2026-12-01), light and dark:**
   with the line ([light](look-sheet-2026-12-01/look9-age-line.png),
   [dark](look-sheet-2026-12-01/look9-age-line-dark.png)): the place moves
   up 6 px and "UPDATED 3:40 PM" sits under it in the place's dim capitals;
   without ([light](look-sheet-2026-12-01/look9-no-line.png),
   [dark](look-sheet-2026-12-01/look9-no-line-dark.png)): the hero as it is
   now. A first try put the time after the place on its line, as LIVE is
   drawn; it cut SEATTLE to "SE" (the line stops before the picture's
   box), so the time has its own line.
10. **The shade's Light/Dark toggle (R448).** You said yes to a one-tap
   toggle in the notification shade, but the shade itself (W9; Classic's
   C10, opened by a tap on the status bar) was never drawn. Two ways for
   it, drawn by the shell's own code over Today, holding only what is
   built: the time and date, the look, and the reminders waiting. In both,
   a tap gives the other look at once (as a fixed Light or Dark, Auto
   off) through the new cross-fade, and a line under it says what Auto
   does ("AUTO: DARK AT 6:02 PM"), or "AUTO IS OFF (WEATHER SETTINGS)"
   once a look is set, as in these shots.
   - **A, a switch (recommended):** Light | Dark side by side, the look
     on lit, as Settings' Appearance switch, so it is the same control
     in both places. [light](look-sheet-2026-12-01/look10-a-shade-switch.png),
     [dark](look-sheet-2026-12-01/look10-a-shade-switch-dark.png).
   - **B, one key:** a square Dark key, lit blue while dark is on, its
     words beside it (phones' quick tiles). Smaller, leaving the row room
     for more keys later. [light](look-sheet-2026-12-01/look10-b-shade-key.png),
     [dark](look-sheet-2026-12-01/look10-b-shade-key-dark.png).

**The owner's picks (2026-12-01): "B and the line".** Item 8: B, the
sheet under Auto (built the same day; changing the set times is a look
not yet drawn: next sheet). Item 9: the line (built the same day). Item
8's first question (the 250 ms cross-fade, the shade's toggle) is still
open. **Then (the same day): "Yes to both".** The cross-fade is built
(ui.md "L4's cross-fade built": the display's own mixer, no frame drawn
for it); the shade's toggle waits on the shade, item 10. **Item 10, the
owner's pick (the same day): "A, the switch"**, built at once
(`shell/core/src/shade.rs`, R448): A's pictures are now the shade as
built.

11. **Changing Auto's set times (R447), open.** Auto's sheet (item 8, B)
   offers "At set times", built with 7:00 AM and 7:00 PM fixed. Two ways
   to change them, drawn by the shell's own code, light and dark:
   - **A, a picker (recommended):** tapping a time on the sheet opens a
     panel in the sheet's place: twelve hour keys, the quarter hours, AM
     and PM, and Done, the time chosen lit. Any time is two or three taps,
     every key a stylus target, and nothing scrolls (a resistive screen
     drags wheels badly). [light](look-sheet-2026-12-01/look11-a-time-picker.png),
     [dark](look-sheet-2026-12-01/look11-a-time-picker-dark.png).
   - **B, steps on the sheet:** "At set times" holds both times, each
     between a < and a > key that move it 15 minutes. Nothing new opens,
     but 7:00 PM to 10:30 PM is fourteen taps.
     [light](look-sheet-2026-12-01/look11-b-time-steps.png),
     [dark](look-sheet-2026-12-01/look11-b-time-steps-dark.png).

   Either way the times are kept in the settings record (a new version,
   the old one still read) and the look follows them at once.

   **The owner's pick (2026-12-01): "A, the picker"**, built the same day
   (R447): the set times are keys on Auto's sheet
   ([light](look-sheet-2026-12-01/look11-sheet-time-keys.png),
   [dark](look-sheet-2026-12-01/look11-sheet-time-keys-dark.png)), and A's
   pictures are now the picker as built. A 24-hour clock's keys read 0-11
   or 12-23 (the halves 00-11 and 12-23), so the panel is the same.

## Ports

Nothing is waiting on you from this session. The Half-Life rows (R212 and
on) belong to the Half-Life work, which brings its own questions when it
runs next.

## Not questions: things only you can do

- ~~A permission click~~: done on your word, 2026-12-01 (the R196 merge
  a7992db0, CLAUDE.md rule 5 at 24202cd4).
- **R247:** registering RetroPane with Google, so any user can sign in with
  no setup. It is your account and its terms. CalDAV and CardDAV go ahead
  without it.
- **R64:** one UAC click (`cargo xtask load --setup`) so the USB restart
  task can run without a window.
- **The next apps kit run on the X51v** (steps given before it, then your
  "ready"): it closes or narrows about 45 rows.

## Decided by Claude (2026-11-30), with where each is recorded

| What | Decision | Where |
|---|---|---|
| R10, R73, R74 (stale) | dropped with reasons | reminders.md |
| Sync order, Notes sync, Microsoft | secured link first; a Markdown folder; Microsoft left to Outlook for now | design/sync-plan.md "Decided" |
| R413 Wi-Fi | moved up, right after the loose ends and the apps kit | ROADMAP Phase 6 |
| R365 | no Windows Mobile run for the flash speed (wait for R6) | reminders.md |
| R402, R403 | built as their mock-ups showed | the commits |
| R427 | rp-today's own crate built for size (B), then A if short | Cargo.toml, reminders.md |
| R442 L1, L2, L3, L5 | yes, as ui.md recommended | this sheet |
| R154 (P5) | pictures drawn a band at a time only where every pixel stays the same, so nothing to look at | reminders.md |
