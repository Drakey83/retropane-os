# The link's speed test (R1165)

How fast LegacySync's sealed link carries bytes on the X51v, alone and beside
a film. Built and tried on the PC only: nothing here has
run on an X51v.

## What it measures

Twelve rounds of 60 s, each its own connection:

| | down (PC to X51v) | up (X51v to PC) | both at once |
|---|---|---|---|
| dock, nothing else going on | 1 | 2 | 3 |
| Wi-Fi, nothing else going on | 4 | 5 | 6 |
| dock, a film playing from the card | 7 | 8 | 9 |
| Wi-Fi, a film playing from the card | 10 | 11 | 12 |

Each round is one `speed:` line in the run's log: bytes a second each way,
the longest gap between two pieces, whether any piece was lost or out of
order, and the passes the OS made. The pieces are numbered, so
a lost one is seen. LegacySync logs its own count of the same round.

The film rounds run while a film plays and the quiet ones while none does,
so the order is the user's. A round the film starts or stops in is done
again.

Iterate: a speed test (iperf, a phone's) runs alone on an idle machine and
gives one figure. This one runs beside a film's decoding, sound and pictures,
on the same connection, seal and passes a film sent to the PC would use, so
the figure is the one the film channel will really have.

**No figure for the CPU's sleep.** The log says. Counting it
(`rt::count_sleeps`) has never run on an X51v, and `rp-power`'s docked run
hung in its first timed sleep (quality audit C126, the cause not proven). A
hang here would cost the user a watchdog reset, so the figure waits for a
short run of its own once C126 is settled (`RP_TODAY_SLEEP_LOG=1` adds it).
Until then what the link costs a film is seen in the film: its own log lines,
and a look by eye.

## The image

`RP_TODAY_LINK_SPEED=1` on the OS's own build. A normal image has none of it:
the side connection keeps its 512 B send buffer and 4 KB receive buffer (the
test's has 8 KB and 16 KB).

Checked 2026-12-25 with the normal OS image built with and without this
change: code 1,675,484 B, constants 336,340 B, zeroed RAM 149,320 B, the same
in both.

## The run (waits for the ready)

Before it, one of one here or the main session's steps: the LegacySync on
the PC must be one built with the plain stream (`rp_hublink::raw`); an older
one refuses it, and the log then says no connection for every round.

1. The X51v on the dock, the test image started, Wi-Fi's network in reach.
   The image turns Wi-Fi on itself.
2. Open Videos and play a film longer than 8 minutes, from the card.
3. When it ends (or after 8 minutes, stop it), leave the X51v alone on the
   dock for 8 minutes. The image goes back to the loader by itself.

About 17 minutes in all. No round needs a hand; the screen may go dark in the
quiet ones.

## Reading the figures

- **Up over the dock** goes at most about 0.9 KB a question (the buffer the
  relay's questions are written in), one question at a time. If up is slow and
  the passes are many, it is likely that and the relay's answer time. A
  bigger buffer has to leave the main stack first: 1 KB took that 32 B past
  its limit, 4 KB to 84% (tried 2026-12-25).
- **Up alone** has a trickle down: the PC sends a 512 B piece every 5 s,
  because the X51v takes a connection it hears nothing on for 15 s for a dead
  one. The film channel's credit will do the same.

## In the emulator

`RP_TODAY_LINK_SPEED=1 cargo xtask emu-link-speed`: the three quiet rounds
over the emulated dock, against LegacySync's own server code. It shows the
test runs to its end with no piece lost; its speeds are the emulator's and
its stand-in relay's, and say nothing of the X51v's.

One run on 2026-12-25 had all three rounds to their end, every piece in order
at both ends. **Two later runs lost the link**, both with the PC at 100%:

- In the first, the stand-in relay said the connection was closed, three times
  in the down round. Which end closed it was not logged.
- In the second, down and up ran to their end; half a second later a question
  of the X51v's had no answer in 20 s, so the stand-in relay itself had
  stopped. It could wait for good in two places: for a question's missing
  bytes, or for LegacySync to take some. It now says which, and gives up after
  a minute (the PC's own relay gives up on missing bytes after 5 s).

Neither is explained until a run on a quiet PC shows it. That comes before the
X51v's.

The test found two faults first, both of which would have spoiled the X51v's
run:

- The connection was shut as it opened whenever LegacySync's other one stood:
  a connection to LegacySync at home or over the dock was counted as having
  the X51v's one TLS session, which it never uses. In the normal OS that also
  turned away secure covers while LegacySync was connected. Fixed in
  `Station::wants_tls`.
- Up alone was dropped after 15 s of hearing nothing (above).
