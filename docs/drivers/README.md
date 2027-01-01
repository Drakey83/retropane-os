# Every driver's record: Dell's figures, ours, and the proof

2026-12-25. Rule 0 (CLAUDE.md) used to be checked by words: a commit
needed an `Iterate:` line of 60 characters, and nothing asked for a
measurement. This folder is the measurement.

One file a driver, `<part>.toml`. The page made from them all is
[docs/design/device-rule0.md](../design/device-rule0.md). What each chip could give and our share of it:
[CEILINGS.md](CEILINGS.md).

```
python tools/remind/drivers.py          the count, and each driver's state
python tools/remind/drivers.py write    the page, after changing a record
cargo xtask drivers                     what CI checks, and the guards' own tests
```

## How drivers got through before (found 2026-12-25)

1. **The gate looked at new commits only.** It was made on 2026-10-25,
   after most of the older drivers were written, and never went back: 19 of
   CompactFlash's 20 commits, 18 of 24 for the SD card, 18 of 24 for USB, 13
   of 19 for touch, 5 of 6 for the buttons and 8 of 10 for the CPLD came
   before it.
2. **Any words passed.** The buttons' only later `Iterate:` line is about
   gradients and ink, CompactFlash's is about sound, one of touch's is about
   scrolling. The Wi-Fi and Bluetooth drivers had a line on every commit (26
   of 26, 7 of 7, 105 of 105) and still no comparison.
3. **Copied values were counted, never asked for a verdict.** The lint
   printed "27 copied values" and passed.
4. **The comparison the decision was on 2026-12-12 (R740) was written down
   and buried.** The reminders print at every session's start, but the app
   shows a session only the first 2,000 characters of them, and R740 was
   hundreds of rows down.
5. **Nothing ran the gate's own tests**, a commit made from PowerShell
   skipped the first of its two checks, and `git commit --no-verify` would
   have skipped the second.

## A record

```toml
title = "Touch screen"
dell = ["touch.dll"]
code = ["drivers/tsc2046/"]      # path prefixes; empty: not built

[[measure]]                      # what is compared, one entry a figure
id = "delay"
what = "From the pen interrupt to the position reaching a program"
unit = "ms"
better = "lower"                 # or "higher"
noise = 5                        # percent inside which two figures are level
test = "the test both sides run"
# not_same_test = "why"          # figures kept, but they compare nothing
# note = "..."                   # shown beside the state

[[measure.dell]]                 # one a run, in date order; ours the same
value = 20
date = "2026-12-28"
run = "docs/reports/runs/<report>.md"
log = "local/<the device's whole log>"
quote = "the log's own line holding the figure"
# whole_os = true                # on a figure of ours only: taken in the whole
                                 # OS (the log must hold RETROPANE-TODAY-UP).
                                 # Without it a figure is never a win: Dell's
                                 # ran in the whole of Windows Mobile (the
                                 # owner, 2026-12-26). It can still be a loss.

[[copied]]                       # one for each `// inherited:` line
id = "touch.settle"
what = "..."
path = "drivers/tsc2046/src/lib.rs"
tag = "the words after `// inherited:`"
verdict = "owed"                 # best / beaten (run, log, quote) / hardware (source, quote)

[[job]]                          # what Dell's driver does for the user
id = "14.2"                      # its number, kept: reminders and commits name it
what = "..."
source = "docs/hw/<page>.md"     # or Dell's program and the address read in it
read = "read"                    # part / unread: how far Dell's code is read
state = "proven"                 # shown on the X51v; says nothing about beating Dell's
                                 # emulator / part / missing / declined / blocked
code = ["drivers/..."]
note = "..."                     # what is left, or why not (part, declined, blocked:
                                 # "hardware|arch N|owner YYYY-MM-DD <why>")
# missing: reminder = "R740", or with = "1.5" (the job it comes with)
```

**The state is never written, it is worked out:** beats, level, worse, or
never compared, from the last run on each side; a driver is as good as its
worst figure. "Level" becomes settled only with `best_proof`, a run showing
nothing better (`run`, `log`, `quote`).

## Dell's jobs: how the list was made (R740, 2026-12-25)

From the ROM, not from memory. The A08 ROM (Windows Mobile 6.1, the user's)
holds 510 programs. Three nets, joined: every driver its registry loads; every
program whose code holds the address of a hardware register, the CPLD or the
drivers' shared memory (29 of the 510); the panels and helpers that act on
those. `cargo xtask drivers` fails while one of those 64 programs is in no
record's `dell` list ([rom-drivers.md](../hw/rom-drivers.md) has the names that
look like a driver and aren't).

Decided 2026-12-25, when three small jobs could have been skipped: RetroPane does
everything Windows Mobile could do, and does it better. So `declined` is only for what the X51v never did, or was never the
user's; never because ours has another way or few would use it.

## What is refused

In CI (`cargo xtask drivers`, so before any push):

- a figure with no committed report, a report that doesn't say X51v, a
  quote that isn't in the report or (on the PC) in the device's own log, or
  a value that isn't in the quote;
- a driver crate with no record, a built driver with nothing to compare;
- a copied value with no row, a new one called `owed`, and `best`, `beaten`
  or `hardware` without its proof. The values owed on 2026-12-25 are listed
  in `tools/remind/drivers.py`; that list only gets shorter;
- a figure of ours that got worse, unless the user took it (`accepted =
  "owner YYYY-MM-DD: the decision"`). The first run of Dell's own test, after
  runs the record had already called another test (`not_same_test`), says
  so with `first_same_test = "what the runs before were"`: those stay in
  the record and compare nothing. Refused on a figure that was being
  compared.

At a commit:

- driver code changed with no `Record:` line. Either the figures it may
  move, `Record: touch.delay touch.jitter`, or `Record: touch none: <why no
  figure can move>`;
- a run, a measure, a copied value or a record removed, a run rewritten,
  the noise widened, or a comparison called "the same test" with no new run
  (only with `Records-owner: owner YYYY-MM-DD: the decision`);
- `--no-verify`, `core.hooksPath` or a cleared `CLAUDECODE`.

**A driver behind Dell's is not refused.** It is owed: the count is the
first thing every session prints.

## What the guard cannot catch

Rule 0 is not impossible to break, and nobody is to promise that again.
This guard makes the usual ways visible. It cannot see:

- **a made-up log.** The figure must be in a report and in the device's log
  on the PC, but whoever writes both can write anything;
- **an unfair or easy test.** It checks that both sides name one test, not
  that the test is the right one or was run the same way; one lucky run
  counts as much as ten;
- **a figure nobody listed.** If a driver is slow at something no
  `[[measure]]` names, its record looks fine;
- **a copied value with no `// inherited:` line.** Nothing recognizes a
  Dell number that isn't tagged;
- **a wrong reason** after `none:` or a wrong claim that the decision
  was something: it checks the form, not the truth;
- **old proof.** A figure stays after the code changes. `drivers.py` lists
  those as "measured on older code"; it doesn't refuse them;
- **whether the design is clever.** A driver can beat Dell's and still be
  far from the best it could be;
- **other ways round:** a commit made outside Claude's tools, or this file
  and the scripts being edited. Changes to `tools/remind/` deserve a look
  in every review.
