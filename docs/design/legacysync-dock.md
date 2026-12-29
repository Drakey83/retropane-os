# The dock's internet from LegacySync (R1141)

The X51v on the dock has the PC's internet with nothing to start by hand.
LegacySync gives it, from the moment Windows starts it. 2026-12-25
(nothing on the PC answered: the developer's tool had ended). Area:
ADR-0028 (LegacySync), ADR-0012 (the USB link).

## In plain words

Until now a developer's program had to be running on the PC. LegacySync
starts with Windows already, so it does that job itself: weather, radio,
covers, places, the clock, files. Pull the X51v out and put it back and it
goes on. A developer's tool that is already doing it is left alone.

## Compared: a USB network adapter, or LegacySync answering

| | The X51v as a USB network adapter, Windows sharing to it | LegacySync answering over the port that is there |
|---|---|---|
| Starts by itself | the adapter does; the sharing must be set up by the user as administrator, for one chosen connection | with LegacySync, no setting |
| The PC's settings | changes them (a shared connection, its own address range and firewall rules) | none |
| Another PC, or the PC on another network | set up again | nothing |
| On the X51v | a second USB function, an Ethernet driver and DHCP on it, each request through TCP on the ARM; a web server's certificate checked by the X51v each time | what exists; a forecast comes translated and cut (Met Norway's to a few KB) |
| With no program on the PC | works, once set up | doesn't: LegacySync is the program |
| Any other device's reach into the home's network | all of it | none: the internet's addresses only |

LegacySync wins on what the request was for, nothing to do by hand. The
left column is from Windows' own documentation and our USB plan, not
measured: trying it would have changed the PC's network settings. It stays
possible later for a PC without LegacySync (ADR-0012, U4).

LegacySync is still never needed: with no PC the X51v uses Wi-Fi, and
nothing waits on the dock.

## Rule 0

- **What others do.** ActiveSync shared the PC's connection through a proxy
  service of its own. Our developer's relay was a PowerShell script: it
  asked Windows for every device each second to find the port, answered one
  question at a time, and an answer later than the X51v's 20 s was read as
  the next question's.
- **Ours.** Windows tells LegacySync when a port comes or goes; the port is
  then found by its interface. Slow answers are fetched beside the
  conversation: none is ever sent late, and one that missed its time is
  kept two minutes for the same question asked again. One kept connection
  a server, compressed, HTTP/2 where it is spoken.
- **Measured on the PC (2026-12-25, busy):** finding the port 0.04 ms,
  the script's way 684 ms, which it did again every second while the X51v
  was off the dock.
- **Not measured yet:** the first forecast's time after docking, against
  the script's, on the X51v (the test card).

## How it goes

1. The OS's port is here (USB `VID_1209&PID_0001` with no `MI_`; the
   loader's has one and is never opened).
2. LegacySync takes `relay.lock` in `%LOCALAPPDATA%\RetroPane`, the lock the
   developer's relay takes, and opens the port. Either refused: tried again
   by and by, nothing taken from anybody.
3. It answers until the cable is out, the loader is there, or a developer
   asks for the port. A port nobody asks anything on for 8 s is let go.

| A developer's | What LegacySync does |
|---|---|
| relay already running (`relay-start`) | waits; takes over when it ends |
| relay wanted in its place (`cargo xtask net --mine`) | lets go within a quarter second, takes over again after |
| command that has the X51v (`axim.lock`: a load, a test image's log) | opens nothing; an OS that is being served is not dropped |
| `cargo xtask home` | sends "back to the loader" between two answers |

By hand, its words shown: `legacysync dock`.

## What goes over it

Everything the relay answered, by the same words
([weather-settings-build.md](weather-settings-build.md), "The dock link").
What changed:

- The clipboard, pictures, files and calendars of the PC are given only
  while its user is there: a locked PC answers 403.
- The X51v's own connections go to the internet's addresses only, never to
  this PC's other programs or the home's other machines.
- Files are LegacySync's own (`%LOCALAPPDATA%\LegacySync`:
  `weather-settings.bin`, `tempest-key.txt`, `calendars.txt`); on a PC with
  a RetroPane checkout its `local/` is used where LegacySync has none. The
  radar's base maps are drawn only there: their data isn't LegacySync's to
  carry, and the X51v keeps those it had.

Open: `HUB` hands LegacySync's key to whatever says it is an X51v on the
cable, as the relay did. Pairing (device-link.md) closes it.

## Checked

- **PC:** the conversation, late answers, every question with the
  providers' recorded answers, the X51v's own connections, the locks
  (`pc/legacysync/src/dock/tests.rs`).
- **Emulator:** its dock and radio checks now have this very service on the
  PC's end in place of a stand-in (`emu-dock-clock`, `emu-radio`).
- **X51v:** not yet.
