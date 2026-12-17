# LegacySync's window (R786, R826)

The owner's pick, 2026-12-16: "Do B with A, I want it functionally and
design to be inspired by ActiveSync" and "B with A's X51v": glass pages
opening on the drawn X51v. Built in `pc/legacysync/src/window`; decided
under [ADR-0028](../adr/0028-legacysync.md).

## What ActiveSync did (findings, not the answer)

One small window: Sync, Schedule and Explore on a toolbar, the state in
words with a green ball and a progress bar, and a list of information types
each with its status, a highlight moving down it as it worked. Its data went
into Outlook alone, over a format only it spoke; an item changed on both
sides was a question to the owner; a wrong clock or a fresh device could
take things away; and "Not connected" never said what to do.

## Ours

| Page | What it does |
|---|---|
| X51v | Sync, Schedule, Explore, Programs, Back up; the state and the ball; the eight kinds, each with what came and went; the song playing |
| Spotify | Set up once (the app's ID, the sign-in in the browser, Soloist), then the cover, the keys, the sound's quality |
| Recordings | The X51v's recordings as videos |
| Files | The card's folders, copied either way |
| Settings | What is kept the same, when, which side wins, started with Windows |

- **The window is a drawing.** `desk::page` says everything shown, as one
  text; the page holds only which page is open. Every case is tested with
  no window. The page is in the program, drawn by the web engine Windows
  has (WebView2), with nothing downloaded and nothing from the web run.
- **Each thing is a standard file** in `Documents\X51v`: `.ics` an
  appointment or task, `.vcf` a contact, Markdown a note (its ink as SVG
  beside it). Any calendar, address book or note program opens them, and a
  synced folder of OneDrive's or Obsidian's carries them on.
- **No clocks are compared across sides.** Each side is remembered as it
  was left (`sync::files`). Changed on both: kept twice, named, unless the
  owner chose a side. Taken away: kept on the PC first. A side that comes
  back empty deletes nothing.
- **What a file can't say stays.** A change from the PC is put into the
  record that was there, so an appointment's calendar and tone, a
  favorite, and a note's ink stay through it, and through the file being
  given a new name.
- **The organizer is written whole, once.** The X51v's own store code
  (`rp-pim`) reads it and writes everything into its other slot, whose
  header goes last: cut off, the sync never happened.
- Closed, it goes on as a ball by the clock: green while the X51v is here.

## Where it stands (2026-12-16)

Built and tested on this PC with a made-up card: the window, the card in
drive mode or in a reader, files, pictures, calendar, contacts, tasks and
notes both ways, recordings. Not yet on the owner's X51v.

Still to build: the same over Wi-Fi and the dock with the X51v running (its
battery and screen on the first page with it), Back up and restore, a file
of many appointments taken apart, Outlook itself.
