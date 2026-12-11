# Loose ends, pass 4: one session, Claude decides (2026-11-30 to 12-01)

The owner, 2026-11-30: "I want to start working only in one session and
addressing all of the things that were missed or left behind ... I will let
you make the small decisions, the only thing I want input on are the look
and design of thing and the ports". Then: "stop asking me to keep going,
just keep working until you are done doing everything you can do without
needing my input". This session worked that way on
`fix/core-apps-2026-11-13`. His one sheet of questions, looks and ports
only: [2026-12-01-owner-look-sheet.md](2026-12-01-owner-look-sheet.md).

## Fixed and built

| What | Commit | Proof |
|---|---|---|
| R68: the loader's `rm` takes `cf:` (boot folder refused in any case or slash; MTP, medium change, guard follow the unit) | 5c94a435 | emu-format, emu-usb-suite |
| R67: `install-cf` gives the CF card its drive icon | 5c94a435 | host test |
| R111: rp-glesfeat's frame wait from the measured scan (17,712 us) | 5c94a435 | host test; the suite's glesfeat |
| C7/R44: a frame the loader got short is sent again (twice at most); the cause's lead (`TRN`) recorded | edd22db3 | host test |
| Three loader replies had lost their `\r\n` since b6dd9e14 | edd22db3 | emu-usb-suite |
| R52: naps judged by the controller's pending work, the PC's pace counted apart | edd22db3 | emu-drive |
| R96: rp-gpubench logs why at every helper that gives up without a picture | edd22db3 | the suite's gpubench (0 skips) |
| R402: Tasks' REPEAT row and sheet; a cancelled Typed... no longer captures the next task | edd22db3, 2c4948e4 | host tests, mock-ups |
| R403: Notes' Import on its home; a cancelled import leaves no blank note | 6d070481, 11fd009d | host tests, mock-up |
| R427: the look check fits again (forecast parsers out of that test build only) and passes | 6d070481 | emu-today-look: 0 wrong, worst moving 13.3 ms |
| R248: Today composed ahead once a minute, not every second | f5ad36d9 | emu-today |
| rp-today back inside its area: rp-graphics' generic control code held to size (952,520 -> 949,812 B) | f5ad36d9 | cross, emu-today, apps, look (worst moving 13.5 ms) |
| R149: rp-noise off the stack line, `DEPTH_OVER` empty | 694c77b8 | `cargo xtask stacks`, emu noise |
| R443: the fork's broken rp-v0.35.1 release marked | (GitHub) | the release page |
| R194: every suite check timed; runs remembered by what they ran (gpubench first) | f5ad36d9, 9f6385d9 | host tests; first timed run |
| `emu-audio-s2` broken since 24f27fc3 (the codec's taper): found, bisected, fixed | this pass | bisect of seven tree exports; the suite |

## Decided by Claude (recorded where each lives)

R10, R73, R74 dropped with reasons; R413 Wi-Fi moved up (ROADMAP Phase 6);
the sync plan's order, Notes format and Microsoft (sync-plan.md
"Decided"); R365 dropped; R153 (P4) and R155 (P7) adopted as their sheet
proposes; R154 (P5) only where pixels stay the same; R442's L1, L2, L3, L5;
R427's option.

## Started: Wi-Fi (Phase 6)

[docs/hw/acx100.md](../hw/acx100.md): two firmware files and their checked
format; the driver's register layer (direct below `0x400`, an address/data
pair at `+4`/`+8`); 20 of its 30 offsets matched to acx-mac80211's ACX100
table; the chip ID (`0x8400104C`, register `0x900`) and the start sequence
from the driver. `rp-wifiprobe` (R444) reads all of it with Windows Mobile
powering the chip, writing nothing; `emu-wifiprobe` passes.

## Found

- **The suite's hour (R194):** of 5,087 s to audio S2, rp-gpubench took
  2,958 s (~300 research runs). The memo skips runs byte-identical to a pass.
- **C102:** the suite ran too rarely, so audio S2 was broken unseen for two
  weeks; the memo is the way to run it on every change.
- **R208:** rp-today's 928 KiB area is a layout choice; the plan for 4 MiB
  is in [memory-map.md](../hw/memory-map.md) "Planned", shared with the
  port runner.

## Waiting on the owner (not questions: things only he can do)

- Permission clicks: the push of `fix/core-apps-2026-11-13` and
  `backup/main-2026-12-01` (CI passed on f5ad36d9), the R196 merge, an edit
  to CLAUDE.md recording his one-session rule.
- R247 (Google registration), R64 (one UAC click).
- The next kit run on the X51v, with R444's step: Wi-Fi switched on in
  Windows Mobile before starting the loader.

## Push record (2026-12-01)

On the owner's "Yes, push": `fix/core-apps-2026-11-13` moved 952b7bb5 ->
8226fd30 (a fast-forward) and `backup/main-2026-12-01` created at
8226fd30, both on GitHub; `cargo xtask ci` had passed clean on exactly
8226fd30. Never forced; GitHub's `main` untouched. The R196 merge and the
CLAUDE.md edit waited for his word (below).

## Continued (2026-12-01, the owner's "keep working on the next things on your list")

| What | Commit | Proof |
|---|---|---|
| R442 L1: every word on every shell screen checked on its real pixels in both looks over any wallpaper; it found the light look's lit switch words at 3.85:1, now light on the gel | f8ea659f | `every_word_reads_in_both_looks` (868 words) |
| R442 L3: one day/night clock (`Shell::night`) | 71997e27 | host test |
| R194/C102: the memo covers glesfeat, Today and the apps | 2447547d | unchanged glesfeat + Today + apps 1,083 s -> 58 s, every skip said |
| R153 step 1: card reads by DMA, 64 sectors a command (the stack scratch was off cache lines, so the CPU moved them) | c25dc2aa | emu-today, emu-apps; the X51v's next Today run |
| R153 step 2: the Weather pages made after Today, not before | c25dc2aa | emu-today (the plane path on) |
| Wi-Fi (R413): the start, the firmware download and the command mailbox read from Windows Mobile's driver | d419d8ba | facts tagged, acx100.md |
| R208: the image area to 4,064 KiB (the fixed pages moved above the resident loader; zeroed RAM and stacks after each image's bytes) | (R208 commit) | the full emulator suite: 27 of 28 checks, then the apps check alone |
| emu-apps keeps the screen after each tap (R446: step 12 went astray once in the suite, never again alone or with all 28 cores busy; a walk waiting on each tap's model screen was tried and taken out) | (R208 commit) | emu-apps |

**Found on the way:** the load knob (`RETROPANE_EMU_LOAD=1`) can't run, WSL's
emulator being rp-v0.33.0 (R445).

| P7 (R155) points 1-2: the forecast kept on the card (`RPFC.BIN`), shown at start before any dock answer, asked only past its refresh window and its provider's good-until; rp-today's budget 928 -> 936 KiB (Claude's call) | (P7 commit) | host tests (format, card, shell rules), emu-today (its start line), emu-apps; the X51v's next Today run |

Waiting on the owner: L2's control (look sheet item 8) and item 9 (an old
forecast's age on the hero).

## Merge and push record (2026-12-01, later)

On the owner's "do the merge and edit Claude.md": `fix/x50v-usb-2026-11-13`
merged (a7992db0; docs-only conflicts; `cargo xtask cross` and
emu-usb-suite passed on it), CLAUDE.md rule 5 written (24202cd4). `cargo
xtask ci` passed clean on 24202cd4; both `fix/core-apps-2026-11-13` and
`backup/main-2026-12-01` moved 8226fd30 -> 24202cd4 on GitHub (never
forced; `main` untouched).

## Push record (2026-12-01, evening)

On the owner's "Yes, push" (relayed again by the loose-ends session):
`fix/core-apps-2026-11-13` and `backup/main-2026-12-01` moved 24202cd4 ->
6c5c3425 on GitHub, fast-forwards, never forced; `main` untouched. `cargo
xtask ci` passed clean on exactly 6c5c3425 after three failed runs, each
fixed in its own commit: clippy's constant assert (9ec8538f), rustfmt on
that fix (2c9d824e), and the PC sizing a `put` by R208's new area while the
cards' loader takes 928 KiB (6c5c3425, audit C104).

## Push record (2026-12-01, later): P7

`fix/core-apps-2026-11-13` and `backup/main-2026-12-01` moved 6c5c3425 ->
49726f0d (P7, R155), fast-forwards, never forced; `main` untouched. `cargo
xtask ci` passed clean on exactly 49726f0d first time (formatting and
clippy run before it). GitHub's own CI runs only on `main` and pull
requests, so these branch pushes have no GitHub run.

## Look sheet items 8 and 9: mock-ups

Drawn by the shell's own code (`Shell::preview_look`, host builds only;
a device image has none of it), light and dark, linked from
[the sheet](2026-12-01-owner-look-sheet.md): item 8's two places for the
light-and-dark schedule, item 9's hero with and without an old forecast's
time.

## Push record (2026-12-01, later): the mock-ups

Both branches moved 49726f0d -> b1e77a04 (the look sheet's mock-ups),
fast-forwards, never forced; `main` untouched; `cargo xtask ci` passed
clean on exactly b1e77a04.

## Wi-Fi: every ACX100 command named

Windows Mobile's driver sends each command through its own small
function; acx-mac80211's list names every code, both agreeing (Likely
until the X51v answers): [acx100.md](../hw/acx100.md). FCC_TEST (`0x17`)
is known to both and sent by neither (Claude first told the owner in
chat that Windows Mobile sends it: wrong, its send function only gives it
a fixed timeout).

## Push record (2026-12-01, later): Wi-Fi commands and C104 part 1

Both branches moved b1e77a04 -> 397b5ae3 (424ad068 the ACX100 commands
named, c19b8086 the loader's `room` command, 397b5ae3 its reply's line
ending), fast-forwards, never forced; `main` untouched. CI failed once on
c19b8086 (a scripted edit left a real line break, so a CRLF, inside the
reply's string) and passed clean on exactly 397b5ae3.

## The owner's picks built, and their push (2026-12-01, evening)

The owner: "B and the line". Built the same day (966d481e): Auto's
schedule sheet (look sheet item 8, B; changing the set times is R447, a
look for the next sheet) and an old forecast's UPDATED line (item 9). Its
test found the refresh timer resetting the forecast's time with no answer,
fixed as a class (`came_at`). Both branches moved 397b5ae3 -> 966d481e
(76e5bfe7 the previous push record, then 966d481e), fast-forwards, never
forced; `main` untouched; `cargo xtask ci` passed clean on exactly
966d481e. Item 8's other question (cross-fade, the shade's toggle) is
still the owner's.

**Push record (2026-12-01, after the owner's "Yes to both" to item 8's
first question).** f69a97cd: the look's 250 ms cross-fade on the
display's own mixer (R442 L4; emu-today-look 0 wrong, both switches
faded; rp-today's budget 936 -> 944 KiB) and look sheet item 10, the
shade's toggle as mock-ups A and B (the shade was never drawn: R448);
74fe70e9: R448's row fixed (a bar in its words split the table, the
first CI run's one failure). Both branches moved 966d481e -> 74fe70e9,
fast-forwards, never forced; `main` untouched; `cargo xtask ci` passed
clean on exactly 74fe70e9.

**Push record (2026-12-01, after the owner's pick of item 10, "A, the
switch").** 9508d3e0 (the last push's record) and 47a27a68: the shade
with its Light | Dark switch, built as picked (R448; emu-today and
emu-apps pass). Both branches moved 74fe70e9 -> 47a27a68, fast-forwards,
never forced; `main` untouched; `cargo xtask ci` passed clean on exactly
47a27a68.

## Look sheet item 11 and its pick (2026-12-01, night)

Drawn (1ea396e1, R447): two ways to change Auto's set times, A a picker
and B steps of 15 minutes, light and dark; R442 closed (L1-L4 and the
shade's toggle built, L5 with the Windows Mobile layer). The owner: "A,
the picker". Built the same day: the set times as keys on Auto's sheet,
the picker in its place (a draft kept only by Done; one panel for both
clocks), the settings record's version 3 (versions 2 and 1 still read,
the dock taking both lengths), the day/night rule for either order.
rp-today's budget 944 -> 952 KiB (Claude's call: 971,448 B measured; the
picker out of line was tried first and was 524 B worse). Host tests
(rp-shell 148, rp-weather 51), clippy and fmt pass; on the pinned
emulator (rp-v0.35.3) emu-today-look (0 wrong, worst moving 11.8 ms,
worst whole-screen change 43.6 ms) and emu-apps pass; emu-today passed
on its second run, its first having one whole-screen change at 45,116 us
against the 45,000 allowed (R450). Not pushed yet.

**Push record (2026-12-01, after the owner's "Yes, push").** Both
branches moved 47a27a68 -> 61498497 (2a349bb9 the last push's record,
1ea396e1 look sheet item 11's mock-ups, d23f676d the picker, 61498497
R447's row), fast-forwards, never forced; `main` untouched; `cargo xtask
ci` passed clean on exactly 61498497.

## Forecasts from MET Norway and NWS, and "changed since?" (2026-12-01, late)

R143: the dock translates MET Norway's and NWS's answers into the one
shape the device reads (`cargo xtask forecast-convert`), e5020b19; R445:
`cargo xtask qemu-pinned` builds the pinned emulator in WSL, same commit;
P7 point 3 (R155): the provider's `Last-Modified` sent back, the relay's
`If-Modified-Since`, a 304 reaching the device as `SAME <expires>`,
628ba307 (live from the PC: MET Norway 62 KB then 304, NWS 163 KB then
304; rp-today 973,068 of 974,848 B); R63: emu-mtp 3 of 3 under the load
knob, 02bb7869. Host tests (rp-shell 149, rp-weather 51, xtask 264),
clippy, emu-today, emu-today-look and emu-apps pass.

**Push record (2026-12-01, after the owner's "Yes, push").** Both
branches moved 61498497 -> 02bb7869 (de3bdde4 the last push's record,
e5020b19, ad06215f, 628ba307, d1be03d0, 02bb7869), fast-forwards, never
forced; `main` untouched; `cargo xtask ci` passed clean on exactly
02bb7869.

**Push record (2026-12-02, after the owner's "Push it").**
`fix/core-apps-2026-11-13` moved 6e02f731 -> e0eb16c9 (0a67a337 R463 MTP
overlap, f62f40ce R461 plan screens, 407a6c2f C3 SRAM map, dbad56a6 T2
staged uploads, e0eb16c9 its clippy fix), a fast-forward, never forced;
new backup branch `backup/main-2026-12-02` at e0eb16c9; `main` untouched.
`cargo xtask ci` (this PC, Windows) passed clean on exactly e0eb16c9;
checked with `git ls-remote origin` after the push. Branch pushes have no
GitHub workflow run.

**Push record (2026-12-02, after the owner's "Push it").** Both
`fix/core-apps-2026-11-13` and `backup/main-2026-12-02` moved e0eb16c9 ->
5d7a5317 (9d753ca8 the last push's record, ea0156aa run E and the MTP
finding, 6c3831c5 the DMA channel freed at every bus reset, 94b80558,
0c99ae17 the FAT's merged writes, 5d7a5317 MTP's read-ahead and 64 KiB
staging), fast-forwards, never forced; `main` untouched (de678cd5).
`cargo xtask ci` (this PC, Windows) passed clean on exactly 5d7a5317;
checked with `git ls-remote origin` after the push.

**Push record (2026-12-03, after the owner's "push it").**
`fix/core-apps-2026-11-13` moved 5d7a5317 -> 966d30c3 (e20cbaec the last
push's record; d5f1d909 R465 staged uploads; 8bf50f23 R463 MTP reads;
f4d7b4d4 R467 sky test; d55de0a9 R468 concepts; 318fe4e1, df08cc8a,
00f73842, 269d9390, 0cee65ab, bfd953c7, e07fd3fd R469 one app frame;
966d30c3 R469 Weather's summary in the band and Reveal in two steps), a
fast-forward, never forced; new backup branch `backup/main-2026-12-03` at
966d30c3; `main` untouched (de678cd5). `cargo xtask ci` (this PC,
Windows) passed clean on exactly 966d30c3; checked with `git ls-remote
origin` after the push. Branch pushes have no GitHub workflow run.

**Merge record, 2026-12-05** (the owner: "why has nothing been pushed live
since november?", then "I already said so"): `fix/core-apps-2026-11-13`
pushed from 966d30c3 to df9cc6e7 (the carousel, the orb, the owner's
2026-12-05 run answers, the ring library moved to `drivers/ring`), a
fast-forward, never forced; new backup branch `backup/main-2026-12-05` at
df9cc6e7; pull request 18 opened to `main`
(https://github.com/Drakey83/retropane-os/pull/18); `main` untouched
(de678cd5) until it is merged. `cargo xtask ci` (this PC, Windows) passed
clean on exactly df9cc6e7; checked with `git ls-remote origin` after the
push. GitHub's workflow (Linux) started on the pull request (run
47559564520), its result not in when this was written.

**Merge record, 2026-12-05 (second push)**: `fix/core-apps-2026-11-13`
and `backup/main-2026-12-05` pushed from df9cc6e7 to cc36f4b8 (the merge
record above, the Windows Mobile data work b47afe6a: wm-compat.md W1, W4
and W2's data, and the iCal reader's stack fix cc36f4b8), a fast-forward,
never forced; pull request 18 to `main` follows it; `main` untouched
(de678cd5). `cargo xtask ci` (this PC, Windows) passed clean on exactly
cc36f4b8 (its first try on b47afe6a was refused by the stack rule: the
iCal reader's frame at 4,416 B, fixed by cc36f4b8); checked with
`git ls-remote origin` after the push. GitHub's workflow (Linux) on
df9cc6e7 (run 47559564520) failed in `cargo xtask emu`'s first check:
`boot_hello`'s screen has its top 160 rows black (62,367 to 122,287
pixels wrong, varying by machine). It fails the same here on emulators
rp-v0.34.0 and rp-v0.35.3, so the cause is in the code since de678cd5
(main's last green run, 2026-11-14): being found by bisection. Run
47563538390 on cc36f4b8 was queued when this was written.

**Merge record, 2026-12-05 (third push)**: `fix/core-apps-2026-11-13`
and `backup/main-2026-12-05` pushed from cc36f4b8 to 35cbfa52 (the second
push's merge record 876d20d0 and the emulator screenshot fix 35cbfa52), a
fast-forward, never forced; pull request 18 to `main` follows it; `main`
untouched (de678cd5). The bisection (de678cd5 good, cc36f4b8 bad) named
6f860f12 (O4c-6a), whose non-blocking monitor drain took away the 300 ms
the screendump used to wait: `boot_hello`'s one screenshot caught the
screen before the emulated display's refresh. Every Boot screenshot now
retries until its check passes (`screen_until`); `boot_hello` and
`boot_probe` pass here alone. `cargo xtask ci` (this PC, Windows) passed
clean on exactly 35cbfa52; checked with `git ls-remote origin` after the
push. GitHub's run 47563538390 on cc36f4b8 failed only in "boot in x51v
emulator" (every other job green); run 47573088232 on 35cbfa52 was in
progress when this was written.

**Merge record, 2026-12-05 (fourth push)**: `fix/core-apps-2026-11-13`
and `backup/main-2026-12-05` pushed from 35cbfa52 to da46b02b (the third
push's merge record 603f4f63; boot_kernel's test-kernel start word
ef791eaf; Classic's sky icon 0eac532d; run os-0007's reminders d9dd40ee;
R509's window glass on the CPU fdd59c8d; R504's faces drawn behind Today
25bf667c; rp-gpubench's test budget 43533605; the stack rule's two frames
1ad4370a; R511's carousel in both looks b641e2f6 and the owner's pick, L2
pearl, da46b02b), a fast-forward, never forced; pull request 18 to `main`
follows it; `main` untouched (de678cd5). `cargo xtask ci` (this PC,
Windows) passed clean on exactly da46b02b (its run on 43533605 was refused
by the stack rule: `paint_backdrop` 7,168 B and `CpuRenderer::set_columns`
5,352 B, fixed by 1ad4370a); checked with `git ls-remote origin` after the
push. The emulator suite here from boot_kernel on (35cbfa52 with
ef791eaf's fix) passed every check through tabench run 8, then stopped on
rp-gpubench's size (fixed by 43533605); emu-game and emu-happy passed on
the R504 and R511 builds. GitHub's run 47573088232 on 35cbfa52 failed in
boot_kernel (the cause fixed by ef791eaf); the run on da46b02b had not
started when this was written.

**Merge record, 2026-12-06 (fifth push)**: `fix/core-apps-2026-11-13`
pushed from da46b02b to 8f79977c, a fast-forward, never forced, and the
same commit as a new backup branch `backup/main-2026-12-06`; `main`
untouched. In it: run os-0008's answers (32d129e1), the faces kept on the
card, the card answers in RAM and the cut panel (0db8458f, R504, R540,
R541), the light look's level and Classic's sky at 160 px and the game's
screen logging (9a3f618d, R235, R542, R544, R545), emu-today's references
(d9efd552), the light look's streaks at a quarter (8150c965, the owner's
pick for R542), and the rule 0 deep dive's branch merged again (c9e98fd5,
the owner's "Yes, merge it": the background painted ahead in bands R547,
programs read into their slots R548, its emulator-check fixes; this
branch's Windows Mobile data design kept over its packed field, Claude's
call), then three fixes `cargo xtask ci` asked for: clippy with warnings
denied (8c86f4ca), the reminders' numbers without a gap (3ee991a9), the
stack rule (8f79977c, rp-today 76% -> 74%). `cargo xtask ci` (this PC,
Windows) passed clean on exactly 8f79977c; checked with `git ls-remote
origin` after the push. GitHub's run 47583195185 on da46b02b failed only
in "boot in x51v emulator" (the emu-today reference and frame-budget
causes both fixed in this push); its run 47650914986 on 8f79977c was in
progress when this was written. Nothing in this push has run on the
X51v.

**Merge record, 2026-12-06 (sixth push)**: `fix/core-apps-2026-11-13`
and `backup/main-2026-12-06` pushed from 8f79977c to d055807e, a
fast-forward, never forced; `main` untouched. In it: the fifth push's
merge record (c8045831), the screen recorder researched and designed
(d0fae78e, 8a9f2389, ed2e8a18: R554, docs/design/screen-capture.md, the
PC's half in LegacySync), and its controls drawn for the owner's pick
(d055807e: the workflow, the mock-ups in both looks, R555 parked).
`cargo xtask ci` (this PC, Windows) passed clean on exactly d055807e;
checked with `git ls-remote origin` after the push. GitHub's runs
47650914986 (8f79977c) and 47663166431 (d055807e) were in progress when
this was written. Nothing in this push has run on the X51v.

**Merge record, 2026-12-06 (seventh and eighth pushes)**: the branch
and `backup/main-2026-12-06` pushed from d055807e to 4560ceeb (the
sixth push's record 22e8f0b2, the shade's D-pad way in ca3ba704 for
R555, R555 closed 4560ceeb), then to fe5cfa6e (GitHub's emulator job
given the card it lacked without the art, R556), each a fast-forward,
never forced; `main` untouched. `cargo xtask ci` passed clean on exactly
4560ceeb and exactly fe5cfa6e; checked with `git ls-remote origin` after
each push. GitHub's run 47650914986 on 8f79977c failed in "boot in x51v
emulator" (`today: the run had no SD card`, R556's cause); 47664074467
(4560ceeb) and 47666256815 (fe5cfa6e) were running when this was
written. fe5cfa6e's fix was checked first in a worktree with no local/
(today OK, every screen pixel-exact). Nothing in these pushes has run on
the X51v.

**Merge record, 2026-12-06 (ninth push)**: the branch and
`backup/main-2026-12-06` pushed from fe5cfa6e to af70fb7c, a
fast-forward, never forced; `main` untouched. In it: the eighth push's
record (17c6f715), the recorder's bar mark A (685ca67c), the recorder
proved on the PC (f98d3ccd), then built into the X51v image and proved
end to end in the emulator (4a0fe238: the shade's RECORD SCREEN, the
dot and time, the saved banner, the card's reserved run, LegacySync's
replay; `cargo xtask emu-rec` replays all eight screens pixel-exact),
rp-capture's `forbid(unsafe_code)` (a8eef63b), the recorder's state in a
slot for the stack rule (3264e526) and its measured figure (af70fb7c).
`cargo xtask ci` passed clean on exactly af70fb7c, and `cargo xtask
emu-rec` passed on it; checked with `git ls-remote origin` after the
push. GitHub's run 47666256815 on fe5cfa6e failed in "boot in x51v
emulator" on emu-apps' Pages screen (855 pixels from its model, on a
runner with no art); today passed there, so R556's own cause is fixed.
The Pages difference is being reproduced in a worktree with no local/.
Nothing in this push has run on the X51v.

**Merge record, 2026-12-06 (tenth push)**: the branch and
`backup/main-2026-12-06` pushed from af70fb7c to 8f762028, a
fast-forward, never forced; `main` untouched. In it: the ninth push's
record, and the cause of GitHub's emu-apps failure fixed (a ring page's
orb drawn once its opening lands, with a guard test; emu-apps' ending no
longer lifts the carousel on Today). `cargo xtask emu-apps` passed here
on that code, and `cargo xtask ci` passed clean on exactly 8f762028;
checked with `git ls-remote origin` after the push. GitHub's run
47680774956 (af70fb7c) was in progress when this was written. Nothing in
this push has run on the X51v.

**Merge record, 2026-12-06 (eleventh push)**: the branch and
`backup/main-2026-12-06` pushed from 8f762028 to 9b18ee72, a
fast-forward, never forced; `main` untouched. In it: the tenth push's
record (ac6929c8), and the owner's run os-0009 answered: the shell's card
wait on every pass held the pen to one read in 140 ms (R562, R559), the
run log kept to its 256 KiB of RAM (R563), a running recording saved on
the way out and its free-run search sped up (R561), and the motion
verdict on every log read. `cargo xtask ci` passed clean on exactly
9b18ee72; checked with `git ls-remote origin` after the push. GitHub's
run 47688394772 on 8f762028 failed in `cardlog sdtime` ("the CF card
wasn't vouched for after a run that left it alone"), not in emu-apps
(R556); run 47711019160 on 9b18ee72 was queued when this was written.
Nothing in this push has run on the X51v.

**Merge record, 2026-12-06 (twelfth push)**: the branch and
`backup/main-2026-12-06` pushed from 9b18ee72 to 09b83ae5, a
fast-forward, never forced; `main` untouched. In it: the eleventh push's
record; the glass's three sliders, Shade, Transparency and Streaks, on
System and in Settings (R560: one shade both looks keep, each look's band
kept to 7:1 for its words; any setting drawn exactly by a transform on
the approved art, 205 KB of the RAM pool freed); Agenda's clock card and
every title band made glass (R509); the carousel's faces taken under a
moving sky (R504); the PC's time staged with a kit (R564); and R545's
cause proven: kits os-0008 and os-0009 packed a Half-Life runner built
before both of its fixes, so os-build now rebuilds the runner whenever
what it was built from differs from the checkout. `cargo xtask ci` passed
clean on exactly 09b83ae5 (an earlier pass on 0c2789db was dirty: a test
file left out of 2349a546, committed in 09b83ae5); checked with `git
ls-remote origin` after the push. GitHub's runs 47711019160 (9b18ee72)
and 47716739807 (09b83ae5) were in progress when this was written.
Nothing in this push has run on the X51v.

**Merge record, 2026-12-06 (thirteenth push)**: the branch and
`backup/main-2026-12-06` pushed from 09b83ae5 to 50580a54, a
fast-forward, never forced; `main` untouched. In it: the deep dive's
branch merged (0108df7c: a repeat's days left out, `EXDATE`, honoured by
every view, the agenda and the reminders; R550, R552, R553) and each look
keeping its own glass shade (R560, the owner's "actually, do this").
`cargo xtask ci` passed clean on exactly 50580a54; checked with `git
ls-remote origin` after the push. GitHub's run 47719757445 was in
progress when this was written. Nothing in this push has run on the
X51v.

**Merge record, 2026-12-06 (fourteenth push)**: the branch and
`backup/main-2026-12-06` pushed from 50580a54 to 382289ef, a
fast-forward, never forced; `main` untouched. In it: the sky's clouds
moving every frame by quarter pixels (R565); the recorder defining 16 KB
of pictures a frame, so its start never stalls the screen (R561); the
loader vouching again for a card a run left alone, and saying why not
(R556); a moving app list refused for room borrowing Today's pages'
pictures, so it composes on the 3D core again, with emu-apps failing on
any refusal for room (R559, beside R562's pen fix); the PC's time taken
from the dock link's ping (R564); a repeat's Delete asking This day or
All of them (R566); and three notice ways drawn for the owner's pick
(R558). `cargo xtask ci` passed clean on exactly 382289ef (runs on
0af74e23 and cbb4b91e failed on two mutants left pointing at code this
push changed, both fixed); checked with `git ls-remote origin` after the
push. GitHub's run 47726781734 was queued when this was written. Nothing
in this push has run on the X51v.

**Push record (2026-12-07, the screen recorder replayed exactly).** Both
`fix/core-apps-2026-11-13` and `backup/main-2026-12-06` moved 382289ef ->
011d2e57, fast-forwards, never forced; `main` untouched. In it: the
carousel recorded and replayed, a recording started in 8 ms from a card
run found ahead and cut to its length at the end, and Lightness for the
app background (R576, R573, R578, R567: 3754a9d1, f9a2b25c); the fps-60
session's R571 work merged (2807826c); the replay drawing through the
graphics service on both engines' models, so a composed list is the
device's own pixels, and a frame using the layers never dropped while its
pictures are defined (C112 fixed, R579 done: 01ba3555); R577's research
and drag mock-ups (f5d40a83); rp-today's stack back under its rule
(8d3a1d46, 011d2e57). `cargo xtask emu-rec` on the row-texture emulator:
every one of its 12 screens replayed exactly, no pixel allowed off.
`cargo xtask ci` passed clean on exactly 011d2e57 (runs on 350d53f8 and
f5d40a83 failed on a reminder row's state column, a rustc crash while a
mock-up rendered, and the stack rule, each fixed); checked with
`git ls-remote origin` after the push. GitHub's runs on 382289ef and the
two before it failed in emu-apps: a moving list went by the 2D path for
want of room (75 frames, reason 7), being run locally on 011d2e57 now.
Nothing in this push has run on the X51v.

**Push record (2026-12-07, gameplay recorded through a game; the dock
link's clock).** Both branches, `fix/core-apps-2026-11-13` and
`backup/main-2026-12-06`, 011d2e57 -> cb79255a (with 314c5c4e, the last
record). In it: the screen recording goes on through a game, the engine's
own demo streamed to the card beside it (R570's hand-over, streamed
`.dem` files, rp-fat's `node_cut`); rp-today and rp-usb present
themselves to the PC by the SE0 unplug instead of GPIO2 (R572, found by
the new `cargo xtask emu-dock-clock`, which now passes: the PC's time
taken over the link); R574 traced to os-0010's stale build. `cargo xtask
ci` passed clean on exactly cb79255a; checked with `git ls-remote origin`
after the push. Nothing in this push has run on the X51v.

**Push record (2026-12-07, the carousel's drag both ways; the kit's
packs guarded).** Both branches, `fix/core-apps-2026-11-13` and
`backup/main-2026-12-06`, cb79255a -> 3be1dd2f (with this report's last
record, 3a948f10 and 3be1dd2f). In it: the carousel follows the stylus
every way, up nearer and down further, resting where it is let go (R577,
the owner's ruling "A"), the D-pad's Up and Down stepping the nearness;
a kit is staged only with the wallpaper and icon packs (this checkout's
`local/wallpapers`, `icons`, `maps` and `concept` had been emptied on
2026-12-06 at 22:53, restored from the owner's other copy; `photos` had
none); rp-today's budget 1307 KiB measured with the real sunset; a
page's picture refusal logged once a streak (R582); emu-happy reads the
RAM ring past its 64 KiB run log (R583) and passes whole. `cargo xtask
ci` passed clean on exactly 3be1dd2f; checked with `git ls-remote
origin` after the push. Nothing in this push has run on the X51v.

**Push record (2026-12-07, Wi-Fi: the emulator's ACX100 and rp-wifistart;
R444's first X51v run).** Both branches, `fix/core-apps-2026-11-13` and
`backup/main-2026-12-06`, 3be1dd2f -> fd7640f7 (with 9e256d61, the last
record; bc49947f, 815d6ec9, fd7640f7). In it: emulator rp-v0.36.0 pinned
(the fork's ACX100 in socket 0, released the same day from fork commit
9295c26953), emu-wifiprobe both hand-overs, rp-wifistart and
emu-wifistart, R444's X51v reading (Wi-Fi powered down), the CF drive's
event trail on a first-question failure (R584). `cargo xtask ci` failed
once on 815d6ec9 (a pipe in R444's note split its table row), then passed
clean on exactly fd7640f7; checked with `git ls-remote origin` after the
push. Of this push only rp-wifiprobe and the loader have run on the X51v
(kit os-0011, its loader installed from this branch's 3be1dd2f build).

**Push record (2026-12-07, os-0011's asks; the fps-60 merge; emulator
rp-v0.37.0).** Both branches, `fix/core-apps-2026-11-13` and
`backup/main-2026-12-06`, fd7640f7 -> 447948ac (with 5a629609, the last
record; 6af2698c, 1acd0941, 2eca1e38, ef8046a1, 447948ac). In it: a long
staged run linked in a few FAT writes (R573); Settings > Themes &
desktop's captions clear of their glass (R585); power held in a game
quits it gracefully, the demo closed (R570); the carousel's faces
retaken when the glass sliders move (R560); the dock's time kept with the
RTC count (R572); a recording's owed frames redrawn and its wallpaper
recorded packed (R573, R587); the R586 sheet of settings-place choices;
the fps-60 session's steady-scene plan for the ring merged (R571, R510;
its rows renumbered R589, R590); emulator rp-v0.37.0 (rp-v0.36.0 with
row-order textures, R501) published from fork tag 60151a5a49 and pinned,
on which emu-rec replays the whole tour, the carousel included,
exactly. `cargo xtask ci` passed on ef8046a1 (a push refused by the gate
while the pin edit was uncommitted) and passed clean on exactly 447948ac;
checked with `git ls-remote origin` after the push. Nothing in this push
has run on the X51v.

**Push record (2026-12-07, the art lost and guarded; rp-today's budget).**
Both branches, `fix/core-apps-2026-11-13` and `backup/main-2026-12-06`,
447948ac -> 7590f4d2 (ddfc10a7, the last record; 4bdd799a, 7590f4d2). In
it: `cargo xtask worktree-remove` and the gate's refusal of git's plain
worktree removal (R591: the owner's art emptied through a worktree's
links, restored, 227 files); the size check refusing a checkout without
the art; rp-today 1314 KiB measured with it (the merged steady-scene
plan). emu-happy passed whole on rp-v0.37.0 (published 21:08 UTC).
`cargo xtask ci` passed clean on exactly 7590f4d2; checked with `git
ls-remote origin` after the push. Nothing in this push has run on the
X51v.

**Push record (2026-12-07, One Settings: the owner's pick A for R586;
the rpnoise port).** Both branches, `fix/core-apps-2026-11-13` and
`backup/main-2026-12-06`, 7590f4d2 -> c7de9a83 (with 2e4b1910, the last
record; 0194a37b, 86a0352f, 9d64bfef, e5c5376d, 29f76d04, c7de9a83). In
it: the gate refusing a foreground wait on a run; rp-noise's files in
`rpnoise/` (01136bb8 ported; emu-noise passed); One Settings (Settings'
home with the heroes, look and glass live, every applet and YOUR APPS;
Screen & region with Start's three tools; the shade's ALL SETTINGS key;
the ring's System page slimmed to its status keys and All settings); the
look made one setting (the shade's and Weather settings' look kept with
the system's and told to the open program); guards that Settings' home,
Wallpaper and every ring page compose their glass in 3D (App background
the known refusal, R592); rp-today 1316 KiB. `cargo xtask ci` failed once
on 9d64bfef (clippy: a helper after the test module, from the rpnoise
port), then passed clean on exactly c7de9a83; emu-happy passed on the
rows emulator; checked with `git ls-remote origin` after the push. None
of it has run on the X51v yet (kit os-0012).

**Push record (2026-12-07, R570 (b): the game's frames in the video;
R582, R588, R594-R596; LegacySync receive).** Both branches,
`fix/core-apps-2026-11-13` and `backup/main-2026-12-06`, c7de9a83 ->
68c318e8 (the One Settings record's push; 794be466 to 68c318e8). In it:
the port's `-rpdemoshots` and `cargo xtask rec-video` render a recording's
game span frame by frame in the emulator (the os-0012 demo's frames drawn,
the tram ride at frame 40), on emulator rp-v0.38.0 (published 2026-12-07:
TA bit 21, two-unit objects under our own table as os-0012 drew them, a
mip past the 1-texel level no longer a host divide by 0; 2700g.md and the
datasheet corrected); LegacySync's `receive`, its held frames as empty AVI
chunks (19x smaller); R588's killed-demo keep (its scan split under the
stack rule); R582, R594, R595, R596. `cargo xtask ci` failed on e138f931
(an unused import) and 7674313f's first run (the stack rule; then a run
with a test uncommitted, which the gate refused), then passed clean on
exactly 68c318e8; checked with `git ls-remote origin` after the push. The
full os-0012 video holds only 23 s of the game: its demo reached the card
cut to 262,161 bytes (open, being traced). Nothing in this push has run on
the X51v.

**Push record (2026-12-07, the files report; GitHub CI's apps check).**
Both branches, `fix/core-apps-2026-11-13` and `backup/main-2026-12-06`,
68c318e8 -> c09c07cf (the last record; a6fac3bb, 5879302e, c09c07cf). In
it: the game's `files:` line at its end (demos streamed or kept in the
room and why, writes refused and the first one's place and error; R597,
the os-0012 demo cut short, waits for the next device run with a game:
the emulator's recorded game streamed whole, 0 refusals); emu-apps'
model told that Settings is on its card (GitHub CI failed on c7de9a83:
the menu-over-app screen 58,079 pixels off, the image right under One
Settings; emu-apps passed locally on rp-v0.38.0). `cargo xtask ci` failed
once on 5879302e (the reminder numbered R602, renumbered R597), then
passed clean on exactly c09c07cf; checked with `git ls-remote origin`
after the push. Nothing in this push has run on the X51v.

**Push record (2026-12-07, emu-happy on rp-v0.38.0).** Both branches,
`fix/core-apps-2026-11-13` and `backup/main-2026-12-06`, c09c07cf ->
e24f161e (with c09c07cf's record). In it: the happy card's clock at noon
(the build's 6:02 PM minute turned Auto dark two minutes in and dropped
the carousel's faces before the glass check), and the "same screen after
a game" checks (happy, game) held to the two draw paths' one-step
rounding with a 32-pixel corner budget (Classic composed by the 3D core
before the game since R594, by the 2D path after it: 18,021 pixels one
step apart, 7 at the card's corners). emu-happy passed whole; `cargo
xtask ci` passed clean on exactly e24f161e; checked with `git ls-remote
origin` after the push. Nothing in this push runs on the X51v (emulator
checks only).

**Push record (2026-12-07, the 2700G unknowns branch merged).** Both
branches, `fix/core-apps-2026-11-13` and `backup/main-2026-12-06`,
e24f161e -> 7cbbaae7 (2d498133, e24f161e's record; the merge 7cbbaae7 of
`claude/strange-boyd-a3b13c` at 22cdf992, on the owner's word in this
session: "Yes, merge it"). In it: the strip header's bit 17 (the port's
primitive check; a fixed-point emit path behind RP_TA17, off), the
display's palette loader and the hidden cursor parked, depth kept between
scenes and per-vertex fog as the bit-17 session measured them on the X51v
(glesfeat runs to 0041), its reminders R598-R608. `cargo xtask ci` passed
clean on exactly 7cbbaae7 (and on 22cdf992 in that session); checked with
`git ls-remote origin` after the push. The OS image's changes in it have
not run on the X51v as an OS kit yet.

**Push record (2026-12-08, the 2700G unknowns branch merged again).** Both
branches, `fix/core-apps-2026-11-13` and `backup/main-2026-12-06`,
7cbbaae7 -> f995710c (1b26f16c, 7cbbaae7's record; three merges of
`claude/strange-boyd-a3b13c`, made in this checkout by the bit-17 session:
6398069b at 5daa367b, ab89aa6c at 17f8b54d, f995710c at c1de8ad5; the
owner's word in this session: "Yes, keep and push"). In it: the display's
register load list, the video decoder's coded macroblocks and second
reference (runs mved-0002 to -0008), the keys, cursor, gamma tables and
chains seen on the panel (runs blend-0011 to -0015, mbx-blend-0052),
Dell's GPU code swept for unnamed registers (none; GPIO0 held low, now by
our rebuild too), reminders R609-R614. `cargo xtask ci` passed clean on
exactly 6398069b and on exactly f995710c; checked with `git ls-remote
origin` after the push. The OS image's changes in it (the rebuild's GPIO0
write) have not run on the X51v as an OS kit yet.

**Push record (2026-12-08, the recording's game span and the card log's
tail).** Both branches, `fix/core-apps-2026-11-13` and
`backup/main-2026-12-06`, f995710c -> dd5f74ed (82c3c973, f995710c's
record). In it: R570 (b), the game in the recording's video at 1/30 s a
frame (the port's clock a frame count while the video is made, since the
engine skips host_framerate in demo playback; rec-video's guard against
the demo's own play time; os-0012's video rendered whole in the
emulator, 1,850 frames for 61.6 s; `-rpquiet` for the render's log);
R615, the card log's 32 KiB tail ring for what its ring can't take,
spilled after a note at the loader's close; budgets ratcheted for test
and development images (rp-blend 68 KiB, the cause of GitHub's failure on
7cbbaae7; rp-hello 40 KiB; rp-loader 258 KiB). `cargo xtask ci` failed
once on 6a84aef7 (the two budgets), then passed clean on exactly
dd5f74ed; checked with `git ls-remote origin` after the push. No CI run
overflowed a log, so R615's tail hasn't run in the emulator or on the
X51v yet; nothing in this push has run on the X51v.

**Push record (2026-12-08, R615 shown in the emulator).** Both branches,
`fix/core-apps-2026-11-13` and `backup/main-2026-12-06`, dd5f74ed ->
eacd9f5b (e5fd6561, dd5f74ed's record; b3fce451 and fb6c0f9b,
`RETROPANE_REC_LOUD=1` for a render that overflows the log; eacd9f5b,
R615's row: the tail ring kept all 13,967 bytes past the full ring and
frames 1,763 to 1,850 reached the harness only through it). `cargo xtask
ci` passed clean on exactly eacd9f5b; checked with `git ls-remote origin`
after the push. The loader's spill at a run's close hasn't run yet;
nothing in this push has run on the X51v.


**Push record (2026-12-08, the wallpaper split and the faster frost
row).** Both branches, `fix/core-apps-2026-11-13` and
`backup/main-2026-12-06`, eacd9f5b -> e2549637 (b90613d8, eacd9f5b's
record; 8ff74232, R616's `wallpaper load by part` line; bec8da1d, the
frost row's vertical blend once per cell column, bit-exact by test, the
emulator's frost written 94 -> 69.8 ms, the bytes from the two weather
parsers built for size; e2549637, its test's clippy fix). `cargo xtask
ci` passed clean on exactly e2549637; checked with `git ls-remote
origin` after the push. GitHub CI was green on dd5f74ed. Nothing in this
push has run on the X51v.

**Push record (2026-12-08, the wallpaper dither carried).** Both
branches, `fix/core-apps-2026-11-13` and `backup/main-2026-12-06`,
e2549637 -> 00330453 (055a7ef1, e2549637's record; 00330453, the
Floyd-Steinberg dither's errors carried in registers, equal output by a
host test on five wallpapers, the emulator's convert 146.2 -> 134.2 ms,
every Today screen pixel-exact). `cargo xtask ci` passed clean on
exactly 00330453; checked with `git ls-remote origin` after the push.
Nothing in this push has run on the X51v.

**Push record (2026-12-08, R616's next step recorded).** Both branches,
00330453 -> dc4eb2bc (2048649e, 00330453's record; dc4eb2bc, R616: the
conversion's next step chosen from the X51v's split). Docs only; `cargo
xtask ci` passed clean on exactly dc4eb2bc; checked with `git ls-remote
origin` after the push.

**Push record (2026-12-08, the recorder's tape and the PC engine).** Both
branches, dc4eb2bc -> 4cf6faf3 (10b1b2d7 through 0e8401b3, R620: the PC
plays a recording's game, its counter the X51v's frames; 11c703e4, the
hlsdk patch applies again, guard test; c353b27b, R624: every port
recorded by its inputs, the tape on the X51v and its replay on the PC;
4cf6faf3, R622: the emulator is rp-v0.39.0, the PC's 2700G model the
fork's unmodified). `cargo xtask ci` passed clean on exactly 4cf6faf3;
checked with `git ls-remote origin` after the push. Nothing in this push
has run on the X51v (the tape and the chime wait for the next kit, R623,
R624).

**Push record (2026-12-08, night: Wi-Fi's bring-up and scan, the contrast
dial, the System page).** Both branches, 4cf6faf3 -> 00de3079: the
wallpaper tiles as RGB565 (f6563207); Wi-Fi's rings, 802.11 frames and
rp-wifistart's steps 5-7 (87f34db8), then Windows Mobile's whole
bring-up and a passive scan (116ba6fb) and the host-set block size with
chained transmit areas (5f5f0318), emu-wifistart passing on the fork's
unreleased model (r622-bbox 51638629f5); the contrast slider (e8e2cf84,
846824a7) reaching icons and the theme's colors (98b274c3, R629, closed
3aa612f7; the maker in a slot for the stack rule, 00de3079); the fuller
System page with shadowed section names (bd7f83e2). `cargo xtask ci`
passed clean on exactly 00de3079; checked with `git ls-remote origin`
after the push. Nothing in this push has run on the X51v (R628 waits for
a device run; the slider and the System page for the owner's look).

**Push record (2026-12-08, night, later: Bluetooth's first step).** Both
branches, 00de3079 -> 26692505 (cf5bcf9c, the record above; 26692505,
rp-btstart and emu-btstart on the fork's BRF6150 model, the emulator pin
to rp-v0.40.0, tagged on the fork at d889801821 and pushed with its
branch `retropane`). `cargo xtask ci` passed clean on exactly 26692505;
checked with `git ls-remote origin` after the push. emu-btstart and
emu-wifistart passed on the WSL build of that fork commit; nothing has
run on the X51v (R628, R631 wait for device runs).

**Push record (2026-12-09, early: Wi-Fi's chained sends).** Both
branches, 26692505 -> 710334dd (fda50ec7, the record above; f913f7a8,
R627: Wi-Fi sends of any size along chained blocks in Windows Mobile's
format from a host-side ring, the chain format read from tiacxwln.dll
and the earlier raw-address links fixed before any device run; 710334dd,
R627 closed). `cargo xtask ci` passed clean on exactly 710334dd; checked
with `git ls-remote origin` after the push. emu-wifistart passed on the
fork's unreleased chain model (54a85f3607); nothing has run on the X51v.

**Push record (2026-12-09, night: the contrast dial and the stack rule).**
Both branches, 710334dd -> f85d76c5 (8839228c, R630: the contrast dial
reaches the glass panels in both renderers; 7debc91e, the record above;
abf46f3b, the dial carried on the frame as a two-byte key, each renderer
making its map once when it changes; 834eb327, the 2D renderer's columns
in 128-column runs and exFAT's up-case pass on its own frame, rp-today's
deepest path 75% -> 73% of its stack; 7a572180 and f85d76c5, rustfmt and
clippy on the runs test). `cargo xtask ci` passed clean on exactly
f85d76c5; checked with `git ls-remote origin` after the push. Nothing
has run on the X51v.

**Push record (2026-12-09, morning: Wi-Fi's keys, CCMP and DHCP).**
Both branches, f85d76c5 -> 97a3ee20 (ce7f48a4, the record above;
a399db28, wifi/join merged: joining, WPA2-Personal's handshake and CCMP,
rp-net's IPv4, ARP and DHCP, checked in the emulator over the fork's air
to xtask's Rust access point, rp-v0.42.0 pinned; 49204523, rp-wifistart
moved to services/ for the layering rule; 97a3ee20, R580: the motion
verdict counts repaints apart). `cargo xtask ci` passed clean on exactly
97a3ee20; checked with `git ls-remote origin` after the push. The fork's
rp-v0.42.0 release was built by its workflow. Nothing has run on the X51v.

**Push record (2026-12-09, day: Wi-Fi's receive race, Bluetooth's
devices and sleep, Tasks' files).** Both branches, 97a3ee20 -> 52342bf8
(7e1dd40f, the record above and R580, R622 closed; 2f3742a8, DHCP renews
a lease without a server by broadcast; ed00cc0d, R633: the ACX100's
receive reads the control byte first, five clean air runs, 1dbb9ba7;
dded7b2d, rp-bt: inquiry with signal and names; 878a6e67, TI's sleep
protocol read from Dell's BTHCI.dll and built into the driver; 8c17d2dc
and c907700f, R487's tints rendered for the owner's look pick; 37a43426,
rp-btstart step 7 against the fork's three devices, rp-v0.43.0; d8993cb8
and 31220438, R506: the apps' one file list and Tasks' import and
export, emu-apps checked; c0bd6712, the link's sleep protocol, rp-v0.44.0;
52342bf8, R634). `cargo xtask ci` failed once on 31220438 (R634:
rp-graphics' test binary crashed, not reproduced in 20 runs) and passed
clean on exactly 52342bf8; checked with `git ls-remote origin` after the
push. The fork's rp-v0.43.0 and rp-v0.44.0 were tagged and pushed; their
releases are built by its workflow. Nothing has run on the X51v.

### Push 2026-12-09: 92c8a098 → 492bb1cb

Both `fix/core-apps-2026-11-13` and `backup/main-2026-12-06` on `origin`
moved from 92c8a098 to 492bb1cb. New in them: R626 (ref_rp's atlas relights
faces after a gamma change; the light tables land on a counted frame;
rec-video's seam check runs, reports pixels apart and keeps each frame's
light state), the emulator download made safe for many callers at once,
and the rec/mp4 merge (LegacySync's MP4 output by Media Foundation; the
recorder re-sends a picture after a game only when its hash changed, R557).
`cargo xtask ci` passed clean on exactly 492bb1cb (an earlier run on
ab977856 stopped at `cargo fmt`, fixed in 492bb1cb); checked with
`git ls-remote origin` after the push. Nothing has run on the X51v.

### Push 2026-12-09: 40744ae7 → 961bf6d7

Both `fix/core-apps-2026-11-13` and `backup/main-2026-12-06` on `origin`
moved from 40744ae7 to 961bf6d7. New in them: R589 (a return seeds from
the kept picture whatever the screens hold, test first; proved in
emu-happy r589-happy3), R557's cross-fade recorded and replayed with the
display's curve, emu-happy reaching System's All settings by the D-pad
(the fuller page put it below the screen), and R489's counter, whose run
closed it (0 frames onto the shown screen mid-opening). `cargo xtask ci`
passed clean on exactly 961bf6d7 (the run before, on f7dc9ddc, failed the
mutants test: the counter split a mutant's anchor, moved in 961bf6d7);
checked with `git ls-remote origin` after the push. Nothing has run on
the X51v.

### Push 2026-12-09: 2530e728 → d4aee545

Both `fix/core-apps-2026-11-13` and `backup/main-2026-12-06` on `origin`
moved from 961bf6d7 (and its push record 2530e728) to d4aee545. New in
them: emu-apps' Tasks import tap waits for the card's list (R506, R556:
the step had never passed in the emulator; emu-apps passes locally), and
R542's highlight variants sheet with its script. `cargo xtask ci` passed
and recorded d4aee545; it began on 5949316f, and d4aee545 landed during it
(the sheet image, `tools/looks/r542_sheet.py` and a reminders row, none
read by CI's steps). Checked with `git ls-remote origin` after the push.
Nothing has run on the X51v.

### Push 2026-12-09: 6e2db574 → 4f4e13ca

Both `fix/core-apps-2026-11-13` and `backup/main-2026-12-06` on `origin`
moved from d4aee545 (and its push record 6e2db574) to 4f4e13ca. New in
them: R624's emulator tape notes; R473's measurements and the slow answer
line's engine pixel counts (rp-today's load budget 1353 KiB, ADR-0005);
the recording replay of an app opening in depth (R557, its test); R476's
day page mock-ups with their sheet and `Shell::card_icon`. `cargo xtask
ci` passed and recorded 4f4e13ca clean (an earlier run on f9ce56d4 failed
on the budget, read by a stale xtask; the next on 435337d1 failed on
`cargo fmt` for a `mod` line out of order, fixed in 4f4e13ca). Checked
with `git ls-remote origin` after the push. Nothing has run on the X51v.

### Push 2026-12-09: 00d07253 → d57f0be4

Both `fix/core-apps-2026-11-13` and `backup/main-2026-12-06` on `origin`
moved from 4f4e13ca to d57f0be4. New in them: the 4f4e13ca push record
(00d07253), R473's read of the band's engine work and its two-plane
hypothesis (c3b16c58), and R476's mock-ups laid over the glass as tints
(d57f0be4). `cargo xtask ci` passed and recorded d57f0be4 clean. Checked
with `git ls-remote origin` after the push. Nothing has run on the X51v.

### Push 2026-12-09: cf290011 → 52493045

Both `fix/core-apps-2026-11-13` and `backup/main-2026-12-06` on `origin`
moved from d57f0be4 to 52493045. New in them: the d57f0be4 push record
(cf290011); R634 closed by its stop rule (4dbaf830); LegacySync's receive
and capture make MP4 by default (R593, 848ff499); the owner's sheet of
2026-12-09 with R558's notice sheet (52493045). The three were made in a
side worktree (`night/2026-12-09`) while CI ran here and cherry-picked.
`cargo xtask ci` passed and recorded 52493045 clean. Checked with
`git ls-remote origin` after the push. Nothing has run on the X51v.

### Push 2026-12-09: 52493045 → 1ee8463c

Both `fix/core-apps-2026-11-13` and `backup/main-2026-12-06` on `origin`
moved from 52493045 to 1ee8463c. New in them: the 52493045 push record
(6c304c5c); emu-happy playing Half-Life on the 2700G path again (R490,
71be0ca6); the wallpaper conversion's row-once BT.601 (R616, b5c985eb,
edcc2cda); Wi-Fi and Bluetooth sharing the air, read from Dell's drivers
and built (48c5239f); `rp-bt`'s ACL reassembly, L2CAP signalling and the
profile allowlist (744ef1a4), links and pairing (61689db5) and SDP's
client (1ee8463c). `cargo xtask ci` passed and recorded 1ee8463c clean,
run in the side worktree `../rp-night` on that exact commit while work
went on here; the push went from there. Checked with `git ls-remote
origin` after the push. Nothing has run on the X51v.

### Push 2026-12-09: 1ee8463c → 45058f33

Both `fix/core-apps-2026-11-13` and `backup/main-2026-12-06` on `origin`
moved from 1ee8463c to 45058f33. New in them: `rp-hid`, one HID parser
for USB and Bluetooth (7a061254); `rp-bt`'s HIDP channels (79a5d30e);
`rp-net`'s TCP client (81624c9e) and DNS stub resolver (730bd4de); the
1ee8463c push record (45058f33). `cargo xtask ci` passed and recorded
45058f33 clean, run in `../rp-night` on that exact commit while rate
control was built here; the push went from there. Checked with `git
ls-remote origin` after the push. Nothing has run on the X51v.

### Push 2026-12-09: 45058f33 → 399340ec

Both `fix/core-apps-2026-11-13` and `backup/main-2026-12-06` on `origin`
moved from 45058f33 to 399340ec. New in them: `rp-wlan`'s transmit rate
control, with Windows Mobile's read from `tiacxwln.dll` (22087de5), and
the 45058f33 push record (399340ec). `cargo xtask ci` passed and
recorded 399340ec clean, run in `../rp-night` on that exact commit; the
push went from there. Checked with `git ls-remote origin` after the
push. Nothing has run on the X51v.

### Push 2026-12-09: 399340ec → 1ec77731

Both `fix/core-apps-2026-11-13` and `backup/main-2026-12-06` on `origin`
moved from 399340ec to 1ec77731. New in them: the Wireless app taking
the radios' real reports (b0b76959), the 399340ec push record
(3ebaa33b) and `rp-bt`'s RFCOMM for the headset profiles (1ec77731).
`cargo xtask ci` passed and recorded 1ec77731 clean, run in
`../rp-night` on that exact commit; the push went from there. Checked
with `git ls-remote origin` after the push. Nothing has run on the X51v.

### Push 2026-12-09: 1ec77731 → 326a2158

Both `fix/core-apps-2026-11-13` and `backup/main-2026-12-06` on `origin`
moved from 1ec77731 to 326a2158. New in them: `rp-bt`'s headset control
channel as the audio gateway (654cc202) and A2DP's signalling (f49ffe59),
and the 1ec77731 push record (326a2158). `cargo xtask ci` passed and
recorded 326a2158 clean, run in `../rp-night` on that exact commit; the
push went from there. Checked with `git ls-remote origin` after the
push. Nothing has run on the X51v.

### Push 2026-12-09: 326a2158 → e5d3e418

Both `fix/core-apps-2026-11-13` and `backup/main-2026-12-06` on `origin`
moved from 326a2158 to e5d3e418. New in them: the 326a2158 push record
(98e43326) and `rp-sbc`, A2DP's fixed-point SBC encoder with its
prototype filter measured against ffmpeg's decoder and confirmed by
Windows Mobile's table (e5d3e418). `cargo xtask ci` passed and recorded
e5d3e418 clean, run in `../rp-night` on that exact commit; the push went
from there. Checked with `git ls-remote origin` after the push. Nothing
has run on the X51v.

### Push 2026-12-09: e5d3e418 → 5a688e10

Both `fix/core-apps-2026-11-13` and `backup/main-2026-12-06` on `origin`
moved from e5d3e418 to 5a688e10. New in them: A2DP's media packets and
the bitpool steered by the radio's queue (4854d4f1), AVRCP's media keys
and absolute volume (89a205f2), keyboards and mice to input actions
(a7eade43), the e5d3e418 push record (6570d679), and A2DP's stream from
the mixer's samples to packets (5a688e10). `cargo xtask ci` passed and
recorded 5a688e10 clean, run in `../rp-night` on that exact commit; the
push went from there. Checked with `git ls-remote origin` after the
push. Nothing has run on the X51v.

### Push 2026-12-09: 5a688e10 → be1dc464

Both `fix/core-apps-2026-11-13` and `backup/main-2026-12-06` on `origin`
moved from 5a688e10 to be1dc464. New in them: the user's bass and treble
in software for a Bluetooth output (fb891d41), Wireless's pairing flow
(f6a02bd9) and the 5a688e10 push record (be1dc464). `cargo xtask ci`
passed and recorded be1dc464 clean, run in `../rp-night` on that exact
commit; the push went from there. Checked with `git ls-remote origin`
after the push. Nothing has run on the X51v.

### Push 2026-12-09: be1dc464 → 76a36303

`cargo xtask ci` passed on 76a36303 (clean, in the night worktree); pushed
to `fix/core-apps-2026-11-13` and `backup/main-2026-12-06`. In it: TCP's
SACK on the receive side (f72e7afc), the Wireless pairing page (e2f8b6ae)
and its push record. Not yet pushed: 2b9e2289 (SACK sends), 6b9b4dde (the
shell taking a keyboard's actions).

### Push 2026-12-09: 76a36303 → ecd82d15

`cargo xtask ci` passed on ecd82d15 (clean, in the night worktree);
pushed to `fix/core-apps-2026-11-13` and `backup/main-2026-12-06`. In it:
TCP's SACK on the sending side (2b9e2289), the shell taking a keyboard's
actions (6b9b4dde), and the record of the push before. Not yet pushed:
f3f099b0 (the mouse's pointer), 6d316aaf (a headset as an audio output).

### Push 2026-12-09: ecd82d15 → 8687c66e

`cargo xtask ci` passed on 8687c66e (clean, in the night worktree);
pushed to `fix/core-apps-2026-11-13` and `backup/main-2026-12-06`. In it:
the mouse's pointer on the cursor plane (f3f099b0), a headset as an audio
output (6d316aaf), compose's room refusals named (8eb8be23, R581), owner
sheet item 9 (da1cce33), the tone's in-place save (ac938f4b, a61c8db5),
rp-crypto's TLS 1.3 pieces: Poly1305 and the AEAD (a7b84e65), HKDF
(206191c7), X25519 (390528e1), SHA-512/384 (9620769a), ECDSA P-256/P-384
(14069aad), RSA PKCS #1 and PSS (cee6c60f), and rp-audio-s2's frame
reviewed (8687c66e). Not yet pushed: dc498391 (owner sheet item 10,
R642), 2441e648 (the headset chain and the bitpool's persistence rule).

### Push 2026-12-09: 8687c66e → 0564dc02

`cargo xtask ci` passed on 0564dc02 (clean, in the night worktree);
pushed to `fix/core-apps-2026-11-13` and `backup/main-2026-12-06`. In it:
owner sheet item 10 and R642 (dc498391), the last push's record
(ca5f08f8), the headset chain and the bitpool's persistence rule
(2441e648), the ACX100 firmware's reading (75953998, e3604c9c), WPA3:
constant-time P-256 (b321bf3e), RFC 9380's SWU map (3d1b6420), SAE with
hash-to-element (7c09f50b) and hunting and pecking (dcaec879), AES-CMAC
and the SHA-256 KDF (4074648d), the 4-way handshake under AKM 8 with
PMF's IGTK (74967a3b), the driver's WPA3 join and the selector fix
(f29a4abd), R581's reading under load and R646 (f36b4284), and
wireless.md's security row with R647 (0564dc02). Not yet pushed:
83a46c2d (protected management frames), 2cbb6e82 (IPv6's packet layer).

### Push 2026-12-09: 0564dc02 → 7b44d0fe

`cargo xtask ci` passed on 7b44d0fe (clean, in the night worktree);
pushed to `fix/core-apps-2026-11-13` and `backup/main-2026-12-06`. In it:
protected management frames (83a46c2d), IPv6's packet layer (2cbb6e82),
the last push's record (8bfb515b), Neighbor Discovery and SLAAC
(5c19398a), DNS's AAAA (7b44d0fe). Not yet pushed: ea076990 (mDNS).

### Push 2026-12-09: 7b44d0fe → a8a9fc23

`cargo xtask ci` passed on a8a9fc23 (clean, in the night worktree);
pushed to `fix/core-apps-2026-11-13` and `backup/main-2026-12-06`. In it:
multicast DNS (ea076990) and the last push's record (a8a9fc23).

### Push 2026-12-09: a8a9fc23 → 335112f0

`cargo xtask ci` passed on 335112f0 (clean, in the night worktree);
pushed to `fix/core-apps-2026-11-13` and `backup/main-2026-12-06`. In it:
the last push's record (5fa315cf) and Wi-Fi and Bluetooth up on the X51v
with our own drivers, kit os-0014 (335112f0).

### Push 2026-12-09: 335112f0 → 5348f578

`cargo xtask ci` passed on 5348f578 (clean, in the night worktree);
pushed to `fix/core-apps-2026-11-13` and `backup/main-2026-12-06`. In it:
the push record 979a04b7, the scan's BSSIDs and two beacon intervals
(1fa5667a), R650's word (57923720), and received frames read along their
block chain (5348f578).

### Push 2026-12-09: 5348f578 → 7372d960

`cargo xtask ci` passed on 7372d960 (clean, in the night worktree);
pushed to `fix/core-apps-2026-11-13` and `backup/main-2026-12-06`. In it:
WPA3's join with the owner's network, `rp_crypto::drbg` (ADR-0029's
generator) and the ACX100's served interrupt bits acknowledged.

### Push 2026-12-09: 7372d960 → ea322d37

`cargo xtask ci` passed on ea322d37 (clean, in the night worktree);
pushed to `fix/core-apps-2026-11-13` and `backup/main-2026-12-06`. In it:
a timed-out command waited for before the next (d6313c6d), and a full
receive ring emptied before any command, the station address and retry
limits set, the reclaim cycle and frame control as Windows Mobile has
them (ea322d37).

### Push 2026-12-09: ea322d37 → 2a6acd79

`cargo xtask ci` passed on 2a6acd79 (clean, in the night worktree);
pushed to `fix/core-apps-2026-11-13` and `backup/main-2026-12-06`. In it
(with the push record 5dc28972): the ACX100's info mailbox taken, the
Windows Mobile reader rp-wmwifi (registers, pins, 64 KiB of chip memory),
rp-wifistart's memory diff with the firmware file, and the USB restart
task's rescan when no Axim entry is left (2a6acd79).

### Push 2026-12-09: 2a6acd79 → ac08bb1e

`cargo xtask ci` passed on ac08bb1e (clean, in the night worktree);
pushed to `fix/core-apps-2026-11-13` and `backup/main-2026-12-06`. In it:
the ACX100's send blocks on the chip's 32-byte grid and the radio phase's
log lines held in memory, the two causes of R652 (the X51v's first
association with the owner's access point), and the push record for
2a6acd79 (ac08bb1e).

### Push 2026-12-09: ac08bb1e → 9835db40

`cargo xtask ci` passed on 9835db40 (clean, in the night worktree);
pushed to `fix/core-apps-2026-11-13` and `backup/main-2026-12-06`. In it:
the memory read out and held lines written a line at a time (08cf23d3),
and the option word's host-crypto bits, frames from the access point
matched by their transmitter and the driver's ring timing (9835db40):
the X51v's first WPA3 join, DHCP address and gateway ping (wifistart-81).

### Push 2026-12-09: 9835db40 → c28fc9e8

`cargo xtask ci` passed on c28fc9e8 (clean, in the night worktree);
pushed to `fix/core-apps-2026-11-13` and `backup/main-2026-12-06`. In it:
R655's six items (interrupt-gated receive, the rate chooser and true send
results, the column AES, PMF's SA Query, the restart resumed without a
handshake, power save as Windows Mobile drives it; 056ccdcc..aacd54d8),
the battery meter and its on-battery readings (76c325e5, 7b57a306), the
stack rule's fixes (32f4209a), rp-wmudp's window (e8377209), and the
Windows Mobile comparison with rp-wifistart on an open network
(c28fc9e8: ours 3.5 Mbit/s against 2.2-2.8).

### Push 2026-12-09: c28fc9e8 → 0e65e92a

`cargo xtask ci` passed on 0e65e92a (clean, in the night worktree);
pushed to `fix/core-apps-2026-11-13` and `backup/main-2026-12-06`. In it:
the push record (1164a163), the rules gate reading past here-document
bodies (236a54d1, the owner's fix), and R657 (0e65e92a): the ACX100's
interrupt line on and the processor asleep between frames, idle on the
network 276-281 mA against Windows Mobile's 341-350; R659 opened.

### Push 2026-12-09: 0e65e92a → 59b162d6

`cargo xtask ci` passed on 59b162d6 (clean, in the night worktree);
pushed to `fix/core-apps-2026-11-13` and `backup/main-2026-12-06`. In it:
R658 (59b162d6): power save turned off mid-association measured on the
X51v (wifistart-111..114); the cause is still open (R660), and power save
stays on for the whole association, as Windows Mobile does.

### Push 2026-12-09: 59b162d6 → db5b28be

`cargo xtask ci` passed on db5b28be (clean, in the night worktree);
pushed to `fix/core-apps-2026-11-13` and `backup/main-2026-12-06`. In it:
the push record (12a736fd) and R658's real cause (db5b28be): the pings
lost after power save was turned off were the gateway's unanswered ARP
requests, not power save; 10 of 10 in every phase once answered, and
59b162d6's "keep power save on" corrected.

### Push 2026-12-09: db5b28be → b91dd931

`cargo xtask ci` passed on b91dd931 (clean, in the night worktree);
pushed to `fix/core-apps-2026-11-13` and `backup/main-2026-12-06`. In it:
R660 (b91dd931): the ACX100 passes action frames only in promiscuous
mode, so an action window (promiscuous with the BSSID and address
filters) opens around SA Query exchanges; proven in wifistart-125 (our
query answered in 4.8 ms, the access point's two answered, no
disassociation).

### Push 2026-12-09: b91dd931 → 43cd806e

`cargo xtask ci` passed on 43cd806e (clean, in the night worktree; an
earlier run on 7f9b872d failed on a reminder status written "done:",
fixed in 43cd806e); pushed to `fix/core-apps-2026-11-13` and
`backup/main-2026-12-06`. In it: the push record for db5b28be
(ca97c7f5); R632, R643, R644 and R652 closed (138786a4, 7f9b872d,
43cd806e); R647 (cb4e931b): the Wireless app says WPA3 networks join;
R648 (2cd46e3c): the received level is the descriptor's +0x2C, dBm on a
provisional scale, and rp-wmrssi to calibrate it.

### Push 2026-12-09: 43cd806e → 031e4b34

`cargo xtask ci` passed on 031e4b34 (clean, in the night worktree; the
first run, on 002f1bfc, failed on rustfmt in the new battery meter, fixed
in 031e4b34); pushed to `fix/core-apps-2026-11-13` and
`backup/main-2026-12-06`. In it: R659 (19084ecb): the battery meter as a
driver (`rp_drv_battmeter`, shared with `rp-wifistart`), `rp-power` for
RetroPane's states and `rp-wmstates` for Windows Mobile's; the push
records for b91dd931 and 43cd806e (002f1bfc).

### Push 2026-12-09: 031e4b34 → bf569cd7

`cargo xtask ci` passed on bf569cd7 (clean, in the night worktree, with
xtask rebuilt first: the run on 94f4fb37 used a stale xtask whose
reviewed-frames list lacked wifistart's `ps_step`); pushed to
`fix/core-apps-2026-11-13` and `backup/main-2026-12-06`. In it: ADR-0041
S2 proven and the emulator's radios (a6b13575, rp-v0.45.0); S3b's radio
serve and Radio (7c3416e0), the board crate and the service alone
(a3bea409), proven on the X51v (wifinet-1: the owner's WPA3 network
joined by SAE, 10 of 10 pings, 98.1% asleep while idle); S3c's sockets
(`rp_net::stack`, bf569cd7); rustfmt on gpubench (94f4fb37).

### Push 2026-12-09: bf569cd7 → 3e69aac1

`cargo xtask ci` passed on 3e69aac1 (clean, in the night worktree; the run
on dacfb4e0 failed on rp-wifinet's 4 KiB `run` frame, fixed in 3c2a6ff3);
pushed to `fix/core-apps-2026-11-13` and `backup/main-2026-12-06`. In it:
WPA3's deauthentication checked by SA Query, rp-wifinet's lookup and page
over `rp_net::stack`, WPA2 on a transition network (dacfb4e0); the frame
fix (3c2a6ff3); S3c proven on the X51v with the stack 11.5 of 16 KiB deep
(3e69aac1); R654's Widcomm settings and speed change (cc646b39, 028ca349);
the push record for bf569cd7 (37d2103d).

### Push 2026-12-09: 3e69aac1 → c644db32

`cargo xtask ci` passed on c644db32 (in the night worktree); pushed to
`fix/core-apps-2026-11-13` and `backup/main-2026-12-06`. In it: WPA2 proven
on the X51v beside WPA3 (326e1753); the watched idle-power run's results
and rp-wmstates kept awake (c644db32); the push record for 3e69aac1
(c405b0ae).

### Push 2026-12-09: c644db32 → 2b59b03f

`cargo xtask ci` passed on 2b59b03f (in the night worktree); pushed to the
same two branches. In it: R659's idle-power chase and R136's low-power
screen planned after Bluetooth (0e7fcfc8, 48b1f855); R654's Widcomm port
thread, v0.5 read against Dell's, and Dell's call-audio switch
(e5be3ed3, f6273240, 2b59b03f).

### Push 2026-12-09: 2b59b03f → d41d0d00

`cargo xtask ci` passed on d41d0d00 (in the night worktree); pushed to the
same two branches. In it: the community's feedback parked as R663-R666
(24119dac); romdump reading Dell's WM2003SE update images and Dell's own
Widcomm 1.5 read (d41d0d00). 90c7fe0c (docs) is not pushed yet.

### Push 2026-12-09: d41d0d00 → 64857caf

`cargo xtask ci` passed on 64857caf (clean, in the night worktree);
pushed to `fix/core-apps-2026-11-13` and `backup/main-2026-12-06`. In it:
Dell's Widcomm 1.5 against v0.5's 1.7.1 (90c7fe0c); ADR-0033 P-S3 and P-S4,
rp-bthid and rp-bta2dp on one shared host, fork rp-v0.46.0 (e63c7c9a); the
owed push records (9f0ab481); R669, the generator sampling further apart
when the core misses a tick and the Bluetooth host draining the line before
a send, fork rp-v0.47.0 (64857caf). The fork's releases rp-v0.46.0
(cb4366ffa3) and rp-v0.47.0 (6c599b73a0) were published to
`Drakey83/retropane-qemu` the same night. emu-bthid, emu-bta2dp and
emu-btstart pass on rp-v0.47.0; nothing of P-S3 or P-S4 has run on the
X51v with a device yet (R670).

### Push 2026-12-10: 64857caf → db66534d

`cargo xtask ci` passed on db66534d (clean, in the night worktree);
pushed to `fix/core-apps-2026-11-13` and `backup/main-2026-12-06`. In it:
the push record for 64857caf (d43e0e3c); R667, bonds kept sealed on the
card, the radio powered up from off by Dell's sequence and the OS's
Bluetooth input service, a bonded keyboard reconnecting into the shell
(73bffc04, 1b6eeafb, d4586698); R667's pairing from the Wireless app inside
the OS and P-S5's call audio image rp-bthfp, with R668's and R136's desk
findings and R663's mock-ups (23e2fe72); formatting (ad911627) and clippy's
lints (db66534d). The fork's release rp-v0.49.0 (222eb63742, the hands-free
headset) was published to `Drakey83/retropane-qemu` the same night.
emu-bthfp, emu-today-bt, emu-btpower and emu-bthid pass on rp-v0.49.0;
`emu-today-btpair` does not yet (quality audit C114). Nothing of R667 or
P-S5 has run on the X51v yet.

### Push 2026-12-10: db66534d → 6abe3036

`cargo xtask ci` passed on 6abe3036 (clean, in the night worktree);
pushed to `fix/core-apps-2026-11-13` and `backup/main-2026-12-06`. In it:
the push record and R663's row (b1e2bc71, e9227f9e); C114 closed, the
emulator's timer model meeting a match equal to the count only after the
wrap, the fork's rp-v0.50.0 pinned (399247a7); R646's button pressed again
only after the image's own 2 s, R664's and R665's mock-ups, R668's desk
step 2, R556 closed (6abe3036). The fork's release rp-v0.50.0 (c5611e5fac)
was published to `Drakey83/retropane-qemu` the same morning. On it
emu-today-btpair, emu-bthid, emu-bta2dp, emu-bthfp, emu-btpower,
emu-btstart, emu-today-bt, emu-today and emu-apps pass, emu-apps three of
three under load. Nothing of R667 or P-S5 has run on the X51v yet.

**Push, 2026-12-10 evening.** `cargo xtask ci` passed on ad8b29fe (clean,
in the night worktree, pushed from there under its own stamp); pushed to
`fix/core-apps-2026-11-13` and `backup/main-2026-12-06`. In it (R670,
R674): every classic Bluetooth device: missed pages paged again, the fixed
PINs tried in turn, HSP-only headsets, a plain SCO call no longer ending
the headset's link, a headset's own voice link accepted, controllers named
from SDL_GameControllerDB (304d0c09); rp-sbc's test formatted (22f18500);
the OS reads a controller's Device ID into a version 3 bond (version 2
still opened) and maps it through the controller list, Android's quirks
acted on in the images, Wireless pages a missed device again, the OS card
carries both lists with their notices and Settings' About credits them
(f9280f33); on_secure's frame back under the stack rule, one layout parsed
in place (ad8b29fe). The fork's releases rp-v0.51.0 (3bd44af834) and
rp-v0.52.0 (aad65ef2cc, the bonded controller `btpadbond`) were published to
`Drakey83/retropane-qemu` the same afternoon, both built by its workflow. On
rp-v0.52.0 emu-today-btpad, emu-today-bt, emu-today-btpair, emu-bthid,
emu-bta2dp, emu-bthfp, emu-btpower and emu-wifistart pass. Nothing of
R670's new code has run on the X51v yet; the A50 run (24) waits for the
owner's Ready.

**Push, 2026-12-10 night.** `cargo xtask ci` passed on 3fbe9247 (clean, in
the night worktree); pushed to `fix/core-apps-2026-11-13` and
`backup/main-2026-12-06`. In it, R670's music runs 26-44 on the X51v with
the Astro A50 X: the bitpool held fixed from the first note (1e7e3c5b),
its edge measured (6c597984), the start-and-step and warm-up tries
(0c8d1dde, 964e5573), then one level a play, learned per headset between
plays and kept in the sealed bond (version 4), the channel scores kept
across connections, the radio's queue held to four of six buffers
(641ce341), and the A50 X's Bluetooth found to live in its HDMI base
station, which takes packets only part of the time on a perfect link
(3fbe9247). The emulator's music checks passed on that code; the A50 still
cuts out on the X51v, as Windows Mobile's own run with the same song does.

**Push, 2026-12-11 00:21 CST.** `cargo xtask ci` passed on 65310ba6 (clean,
in the night worktree); pushed to `fix/core-apps-2026-11-13` and
`backup/main-2026-12-06`. In it: the community's plain look on by default
(e43c20ee), the Wireless app finished and Modern's category cards filled
out (5dbb3663), the OS's own Wi-Fi in the shell, joining the saved network
by WPA2/WPA3 and taking an address (dc053e6b; emu-today-wifi passed on
40f84484), Today's card slot with the agenda and Wireless cards (40f84484),
the OS's own headset session with the chime routed to it and Wireless's
hero in three ways for the owner's pick (4a20ad45; emu-today-btsound passed
on 1c90a1aa), Home's Games and System reading the radios live (2afcbd2f),
the community's notes on modern keyboards with old PDAs (c83522f4), OBEX
Object Push and File Transfer servers built and tested on the host (R677
O1, 4ec14907), and the stack rule's three new frames fixed (65310ba6).
Nothing of this night's Bluetooth sound or Wi-Fi code has run on the X51v
yet: the morning kit carries it.

**Push, 2026-12-11 00:41 CST.** `cargo xtask ci` passed on 063fa1e3 (clean,
in the night worktree); pushed to `fix/core-apps-2026-11-13` and
`backup/main-2026-12-06`. In it, M7a: the BTUART's sends by DMA (one of two
cache-line buffers handed to channel 5, the next queued behind it, the
CPU's own bytes held until the channel is done), zeroed RAM on a cache
line, and the emulator fork's DMAE and transmit request (6ea49c1f8a, not
yet a release). On that fork build emu-bta2dp (sending 0.8% of the
processor against 10.3% on rp-v0.52.0), emu-today-btsound (the chime as
129 DMA packets, no faults) and emu-bthid pass. Not yet run on the X51v.

**Push, 2026-12-11 01:18 CST.** `cargo xtask ci` passed on 68e3b668 (clean,
in the night worktree); pushed to `fix/core-apps-2026-11-13` and
`backup/main-2026-12-06`. In it, M7b (a game's sound to the headset: the
shell hands Game Mode's game the running stream as a 40-byte record, the
runner encodes its mixer and sends by DMA on the BTUART's lent channel) and
M6c (the headset's learned level held for the whole play, each play judged
and learned, kept in the bond), with rp-today's budgets at 1624 KiB loaded
and 332 KiB zeroed. The emulator's `emu-game --xash --headset` walk had not
run yet (the night worktree lacked the port's sources; copied from this
checkout, it runs next). Not yet run on the X51v.

**Push, 2026-12-11 04:07 CST.** `cargo xtask ci` passed on 7e74c3eb (clean,
in the CI checkout; the first try on 1d8defde stopped at `cargo fmt`,
fixed by 7e74c3eb); pushed to `fix/core-apps-2026-11-13` and
`backup/main-2026-12-06`, the remote confirmed at 7e74c3eb0ac4. In it: the
xtask toolchain unpack fixed (llvm-objcopy), R677 file transfer O2a-O2c
(the session, the service and the shell's staged folder, Wireless's
incoming-file page with two layouts for the owner's pick), all off on the
built-in radio by ADR-0033 P3 (a constant: rp-today carries none of it,
1660596 of 1662976 B loaded), O1's 10 KB and 6.4 KB stack frames removed
(rp-today's deepest path 74%), R682's Music and Videos PLAYS TO row, and
the C115 audit row. The emulator's Half-Life headset walk was still
converting models. Not yet run on the X51v.

**Push, 2026-12-11, between 04:19 and 04:56 CST (the push's own minute wasn't logged).** `cargo xtask ci` passed on 97ca2c48 (clean,
in the CI checkout); pushed to `fix/core-apps-2026-11-13` and
`backup/main-2026-12-06`, the remote confirmed at 97ca2c48dca4. In it:
R673's coexistence (the BRF6150 told Wi-Fi's channel, the ACX100's combo
mode), the rules gate's heredoc fix, R651's loop notes.

**Push, 2026-12-11 05:06 CST.** `cargo xtask ci` passed on 28e0fc25 (clean,
in the CI checkout); pushed to `fix/core-apps-2026-11-13` and
`backup/main-2026-12-06`, the remote confirmed at 28e0fc25a45a. In it: the
Half-Life headset walk's Settings row on Classic's own Start (cc74fc73),
R646 closed, C118 (`fits`) and C117 (rename and move on FAT and exFAT),
rp-noise's timer probe (a match at 10 first), and the card log's "told
Wi-Fi" line. Not yet run on the X51v.

**Push, 2026-12-11 05:16 CST.** `cargo xtask ci` passed on 20ef6118 (clean,
in the CI checkout); pushed to `fix/core-apps-2026-11-13` and
`backup/main-2026-12-06`, the remote confirmed at 20ef6118b411. In it:
why cold crates stay at opt-level "s" (Cargo.toml), R685's time-zone
table as one bit stream (rp-today 2,040 B smaller), the push records
before it. Not yet run on the X51v.

**Push, 2026-12-11 05:29 CST.** `cargo xtask ci` passed on 78746ab4 (clean,
in the CI checkout); pushed to `fix/core-apps-2026-11-13` and
`backup/main-2026-12-06`, the remote confirmed at 78746ab49e1a. In it:
R668 desk steps 4 and 5 (the monitor output's CPLD bit, the sync
connector's VGA pins as claims), R684's design note, R686 (the Half-Life
headset walk's 28-minute hang recorded; an emulator walk's hold capped in
the PC's time). Not yet run on the X51v.

**Push, 2026-12-11 06:28 CST.** `cargo xtask ci` passed on 3623cad0 (clean,
in the CI checkout); pushed to `fix/core-apps-2026-11-13` and
`backup/main-2026-12-06`, the remote confirmed at 3623cad0ba34. In it:
R686's cause and fixes (emu-game leaves Wireless by Home; a press that
starts no game fails in two minutes), R687 (a return to the Classic
desktop drawn whole, not from the kept 2D picture: the emulator's
Half-Life headset walk passed with it). The morning kit os-0016 was
staged from this commit onto the X51v's card (106 files, the boot files
this build's). Not yet run on the X51v.

**Push, 2026-12-11 07:03 CST.** `cargo xtask ci` passed on 59494081 (clean,
in the CI checkout; f8978b70 before it passed too); pushed to
`fix/core-apps-2026-11-13` and `backup/main-2026-12-06`, the remote
confirmed at 59494081c485. In it: the emulator rp-v0.53.0 pinned (R684:
OS timer channels by the X51v's rule, confirmed on the device at 06:15),
R651's loop result, rp-devdb's tests built without xtask (GitHub's
coverage job had failed on every run since 304d0c09), and R581's room
relief running again (dead since 8eb8be23). The morning kit os-0016 was
restaged from this commit (the card matches the build). GitHub's own
workflow runs on tonight's pushes were still in progress when this was
written (07:05); 7e74c3eb's had failed on coverage and the emulator job.
Not yet run on the X51v.

**Merge record, 2026-12-11 07:21 CST.** On the owner's "push everything
live": GitHub `main` fast-forwarded from de678cd5 to 59494081 (1,503
commits; `git merge-base --is-ancestor` checked first, `cargo xtask ci`
passed on 59494081 in the CI checkout), the remote confirmed at
59494081c485 by `git ls-remote`. The commits after it on the branch
(this record and the 07:03 push record) are docs only and go out with the
next push after CI.

**Merge record, 2026-12-11 07:26 CST.** `cargo xtask ci` passed on
e404a89a (clean, in the CI checkout); `main`, `fix/core-apps-2026-11-13`
and `backup/main-2026-12-06` all pushed to it (fast-forwards from
59494081), the remote confirmed at e404a89ab6fa for all three. This
record itself goes out with the next push.

**Merge record, 2026-12-11 08:22 CST.** On the owner's "please update the
documentation on git": the README's status (2026-12-11) and the roadmap's
Bluetooth and Wi-Fi lines (1b2e6652); `cargo xtask ci` passed on it
(clean, in the CI checkout); `main`, `fix/core-apps-2026-11-13` and
`backup/main-2026-12-06` pushed to it from e404a89a, the remote confirmed
at 1b2e6652028a for all three. This record and the 07:26 one go out with
the next push.

**Merge record, 2026-12-11 09:28 CST.** On the owner's "Yes, push it":
the roadmap's gate count brought to 2026-12-11 (0a0ae9a2, with the 07:26
and 08:22 records); `cargo xtask ci` passed on it (clean, in the CI
checkout); `main`, `fix/core-apps-2026-11-13` and `backup/main-2026-12-06`
pushed to it from 1b2e6652, the remote confirmed at 0a0ae9a20329 for all
three. This record goes out with the next push.
