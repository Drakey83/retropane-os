# Triage of the open reminders and the quality audit, 2026-12-01

The owner, 2026-11-30: "go through the entire project and ... address any
loose ends". This is the loose-ends work's third pass (the first two:
[2026-11-30-loose-ends.md](2026-11-30-loose-ends.md)): every open row of
[../reminders.md](../reminders.md) (291) and every open item of
[../quality-audit.md](../quality-audit.md) read against the code and
`git log`, not memory. Rows R428 and R436-R441 are the Half-Life crowd
session's and were left alone. Nothing pushed.

**Gate (`cargo xtask gate`, 2026-11-30):** phases 2, 4, 5: 30 of 30
architectural lines ticked (lifted by the owner); phase 7: 0 of 2 (2
partial); phase 9: 4 of 11 (2 partial, 5 open); the backlog 24
optimizations (7 ticked, 16 partial, 1 open).

**Count:** 291 open before, **280 open after** (11 closed with evidence);
3 more marked stale for the owner's reason; `cargo xtask reminders`
parses the table (280 open of 442).

## Closed, with the evidence

| Row | What it was | Evidence |
|---|---|---|
| R19 | P4: the TA against CPU-built lists | e4fe59a5: P4 ticked by the owner's ruling 2026-10-26 on `rp-tabench` run 9 (2700g-full-potential.md P4) |
| R47 | GitHub CI red on main since 2026-10-24 | `gh run list --branch main`: the last three runs (2026-11-13/14, 43397374902, 43550914437, 43551254092) all success |
| R48 | the rules gate refused backup pushes and judged the main checkout | b481cfd5 (`cargo xtask ci --backup`, backup/... only) and ea2ddc88 (the gate judges the repository the command's git acts in); `tools/remind/rules_gate.py` `is_backup_ref` |
| R51 | Windows showed a refused delete as done | the owner's ruling A (MTP) built; on the X51v 2026-10-26 a delete of haret.exe over MTP was refused at once with nothing left (96826a90, R62's check 3) |
| R53 | MTP built now | step 5, MTP on the X51v with Windows 11, ran 2026-10-26 (96826a90: speeds and what Windows read; b3741282) |
| R70 | C71's ruling | ruled R-B 2026-10-29 and built (606d7207); R99's device check (1c4bb31b: W5 under R-B 0 of 120 frames off) |
| R98 | tests hand back `MBXCLK 0x6` | ruling 4 adopted 2026-10-29: the checks keep `0x6` with the reason recorded (606d7207) |
| R107 | the loader fix reaches the X51v on reinstall | 37450992 (loader-0003 on the X51v); that commit is only on `fix/x50v-usb-2026-11-13` (R196, question 4 of the loose-ends sheet) |
| R131 | how pages arrive | the owner picked Reveal and Cascade (2026-10-30); both built (`Motion::Cascade`, test `reveal_opens_from_the_card_and_cascade_grows_down_with_nothing_inside_moving`); opening from a card proven on the X51v (2e8b28f9) |
| R193 | the X50v and X51v on USB: the two halves left | 37450992 (`unit: X51v` in the X51v's start-up log) and 438d5869 (the X50v's cable pin), both on `fix/x50v-usb-2026-11-13` only (R196) |
| R424 | `cargo fmt --all --check` failing | 1944ccf6; the check passes (run by this triage, 2026-11-30) |

Quality audit, closed (status written into each row, the old text kept
after "Before:"):

| Item | Evidence |
|---|---|
| C23 (the SRAM log copy) | the proper fix is the card log, C24, proven through a hardware watchdog reset (rp-gpubench run H2) |
| C43 (FIFO full faked; the MBX read with its clock off) | the class fix built 2026-10-22 and FS3 passed on the X51v (ROADMAP step 1) |
| C50 (images booted directly never checked their stacks) | bc4a1b5a: `cargo xtask stacks` finds every image's deepest path offline (75% limit) and a guard at every stack's bottom is checked at each check-in |
| C78 (`0x85C` bit 7) | measured 2026-10-26 (rp-tabench run 7): either form, same pictures and time; the word kept with its evidence |
| C83 (the loader's stack overflow) | bc4a1b5a: the audit it asked for is `cargo xtask stacks`; the loader's deepest path 87% -> 67% of 32 KiB |
| C93 (R20's copy fallback plan) | measured on the X51v (GC2DF, gpubench-0220): 0 torn refreshes in 32 copies begun inside the window |

## Stale: the owner's reason wanted (still open; never dropped by Claude)

Each row's text now says why, under "Stale? (triage 2026-12-01)". Only the
owner drops a row; say the word and the reason and each becomes `dropped`.

| Row | Why it looks stale |
|---|---|
| R10 | Dell's GLES register writes traced with `tools/mmiotrace`: superseded by R91 (Dell's drivers run under Unicorn, every write logged) and R92 (HaRET's MMUTRACE set up) |
| R73 | the night soak of divide 1's cures at 149.50 / 1: the chase is parked by the owner's stop rule (GC2CQ, 2026-10-28) and since 2026-11-11 each unit ships only its proven step (the X51v 137.80 / 1); R104 holds the reopening |
| R74 | the game-frame crack at 149.50 / 1: the same parked chase; games run at the unit's proven step (R189) |

## Found while triaging (small, code-only, worth doing next)

Each checked in the code today; none is a device run:

- **R67:** `install-cf` still leaves the CF card's icon pair out
  (`xtask/src/usb.rs`: `cf_kit_files` filters every `cards/` file).
- **R68:** the loader's `rm` still mounts the SD card only
  (`boot/loader/src/main.rs` `rm_command` calls `mount_any(sd)`, where
  `ls`, `get` and `hash` take `cf:`): the class fix the row names.
- **R111:** `rp-glesfeat`'s `FRAME_US` is still 16,700 us
  (`boot/glesfeat/src/main.rs`), shorter than a refresh at Windows
  Mobile's 56 Hz.
- **Audit housekeeping:** C68 and C69 are rows with two cells (the table
  wants four or five: their text sits in both); C95 and C96 have an empty
  status cell; B1 and B6 still say their fork release "waits for the
  owner's OK to push" (rp-v0.26.0), while the pinned release is now
  rp-v0.35.x: check the fork's tags and write the release each shipped in.

## The rest, by area, with a suggested order

Counts are of open rows after this triage. The order puts first what
unblocks most rows for the least device time.

1. **The owner's answers (one sheet, no device):** R39 (ADR-0035
   amendment D's votes), R116 (way D), R126 and R127 (the icon set's
   maker, the Start mark), R153-R155 (the P4/P5/P7 sheet), R157 and R158
   (S1-S3), R159 (radar), R163 (N1-N4 and the living sky), R180 (C1-C10,
   [design/classic-desktop.md](../design/classic-desktop.md)), R196, R208
   (the wallpaper as a file), R247, R413 and R417 (sync plan), R334 and
   R365 (when he asks), R371 and R379, R394, R401-R404, R427, R442, R66 (LegacySync's
   Explorer plan, parked by him until that work starts), the three stale
   rows. Most are already questions 3-11 of the loose-ends
   sheet.
2. **The next apps kit on the X51v (one watched run):** built and waiting
   only for his check: R139, R201, R203, R206, R207, R209, R213-R223,
   R224 (the chime heard), R226-R233, R236, R238-R242, R244, R245, R378,
   R369 (import and export on the device), R381, R396, R398-R400, R411, R412, R414-R416, R419, R420, and R421 (its fork release rp-v0.35.1 is out; the row
   closes with the pin's commit, the starting session's). About 45 rows
   close or narrow from one run; R402 and R403 are built first if question
   7 says yes.
3. **Small code fixes:** R67, R68, R111 above; R96 (log GC2BY's skip
   reason); R44 and audit C7 (a USB put's last packet: one class); R52 and
   R63 and audit C25, C49, C60 (emulator checks that fail under PC load:
   one class with R194, the suite's speed).
4. **Apps still to design or build:** R168 (light and dark device-wide),
   R170 (Classic's widgets open seamlessly: with R180's build), R198, R199,
   R204, R210, R211, R225, R234, R235, R243 (needs rp-today room: R427),
   R246, R248, R372 (wake from sleep: with the power service), R136 (the
   standby screen).
5. **Game Mode (with the Half-Life sessions):** R173, R364-R367, R384,
   R390-R393.
6. **Half-Life and ports (the Half-Life sessions' rows):** R212, R249-R263,
   R266-R362 as open, R423, R426, R430-R435 (R428 and R436-R441 theirs).
7. **Weather:** R124, R125, R130, R132 (TLS on the device), R133, R137,
   R138, R140, R141, R143-R147, R150, R152, R156, R164, R165, R171, R172,
   R174, R176, R178, R181, R184, R188.
8. **Storage, USB and the loader:** R21, R22, R26, R27, R28, R43, R46,
   R49, R50, R54, R62, R64, R149; audit C75-C77, C82, C84-C88.
9. **The 2700G, divide 1 and GPU research (mostly parked):** R20, R30,
   R31, R32, R38, R41, R59, R69, R80, R81, R88, R90, R104, R112, R135,
   R189; audit B3, B5, C28, C64, C67-C69, C80, C92, C101, E5, E6.
10. **Hardware facts, power, REA and the emulator:** R3, R4, R5, R6, R9,
    R11, R12, R24, R25, R33, R35, R71, R72, R83-R86, R91, R92, R122, R128,
    R194, R195, R418; audit A5, B1, B4, B6, B7, C5, C11, C19, C39, C58,
    C59, E1, E2, C100.

## What was not done

- No row was dropped (only the owner drops). Rows whose only evidence
  would be a device run or the owner's eye stay open, even where the code
  is built (order item 2).
- Rows were judged from their text, the commits that name them and a
  code check where a claim was cheap to test; a row whose state needed a
  device log not in the repository was left open.
