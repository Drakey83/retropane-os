# LegacySync

LegacySync is RetroPane's companion program for Windows 10 and 11. It does
the jobs ActiveSync did for a Pocket PC, rebuilt for today: it keeps the
X51v's calendar, contacts, tasks, notes and pictures the same as the PC's,
streams Spotify to the X51v, turns the X51v's screen recordings into
videos, and copies files either way.

Its look and its pages follow ActiveSync's, the program Axim owners knew
(the pick, 2026-12-16). Everything behind them is new: see [What's new
compared with ActiveSync](#whats-new-compared-with-activesync).

![LegacySync's X51v page: connected, synchronized, each kind of information with its status, and the song playing](screenshots/x51v.png)

## Pages

### X51v

Sync, Schedule, Explore, Programs and Back up on one toolbar, as in
ActiveSync. The state is in plain words ("Connected", "Synchronized",
when), each kind of information shows its own status, and the song
playing on the X51v can be paused or skipped from the PC.

### Spotify

![The Spotify page: the cover, the song, the keys, the sound's quality and where it plays](screenshots/spotify.png)

<sub>The album's own cover is replaced by a public-domain photograph here.</sub>

Spotify plays on the X51v through the PC. LegacySync runs the player on
the PC (signed in once, in the browser) and streams its sound to the
X51v's Music app over the home network, with the cover, the title and the
keys. The sound's quality (Low to Best) and where it plays (the X51v, this
PC, or both) are chosen here.

### Recordings

![The Recordings page: the X51v's screen recordings, made into videos](screenshots/recordings.png)

The X51v records its own screen and sound. LegacySync takes each recording
from the X51v (over the network, or from its SD card) and makes it a video
(MP4, using the PC's graphics card), with the games' frames played in.
While a recording comes over, the page shows how much has arrived, the
rate and the time left; Windows tells you when its video is ready.

### Files

![The Files page: the X51v's SD card, copied either way](screenshots/files.png)

The X51v's SD card and its main folders (Documents, Music, Pictures,
Recordings, Programs), copied either way, and the space left.

### Settings

![The Settings page: what is kept the same, when, and which side wins](screenshots/settings.png)

Which kinds are kept the same on both, when (as things change, or by
hand), which side wins when both changed the same thing, and whether
LegacySync starts with Windows.

## What's new compared with ActiveSync

| | ActiveSync (2005) | LegacySync |
|---|---|---|
| Where your data goes | Outlook only, in its own format | Standard files any program opens: `.ics` for appointments and tasks, `.vcf` for contacts, Markdown for notes (their ink as SVG), in `Documents\X51v` |
| What changed | Clocks compared (a wrong clock could lose things) | Each side remembered as it was left; no clocks compared; a side that comes back empty deletes nothing |
| Changed on both sides | A question for every item | Merged field by field (a new phone number here and a new note there are both kept); kept twice only where the same field changed |
| When | A schedule of minutes | As things change, or by hand |
| Back up | One file, overwritten each time; a restore wiped first | Each file kept once by its content, every day restorable, checked before the card is touched |
| Music | Copying files | Spotify streamed to the X51v |
| The screen | Nothing | Screen recordings made into videos |

## Install

LegacySync is built from this repository (`pc/legacysync`):

```powershell
cargo build --release -p rp-legacysync
.\target\release\legacysync.exe install
```

`install` puts it in your user folder, starts it with Windows and opens
its window. It runs as a ball by the clock when closed.

It also asks Windows for permission once, to give the Axim its icons in
Explorer: the PDA in This PC, and SD Card, CF Card and Internal inside it.
They show while the Axim is connected as a portable device, not in drive
mode. If you say no, the rest still works. To add or remove them later:

```powershell
legacysync explorer-icons install
```

```powershell
legacysync explorer-icons remove
```

PDA icon by [Icons-Land](http://www.icons-land.com). SD and CF card icons
by Juanje, puntodepartida.com.

## Status

RetroPane and LegacySync are work in progress. Built and in use: the
window, sync of the organizer's kinds, Spotify streaming, recordings to
videos, and files. Being built: the link over the dock's USB cable (today
the X51v talks to LegacySync over Wi-Fi, or through its SD card when the
card is shared), and installing old Pocket PC programs from their
`setup.exe` as ActiveSync did.

The design notes are in [docs/design/legacysync-window.md](../design/legacysync-window.md),
[legacysync-hub.md](../design/legacysync-hub.md) and
[spotify.md](../design/spotify.md); the decision is
[ADR-0028](../adr/0028-legacysync.md).
