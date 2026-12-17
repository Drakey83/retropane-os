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

## Rule 0, part by part

The owner, 2026-12-16: "make sure to rule 0 legacysync". Each part against
what ActiveSync did and what today's best do. "Copied" is a finding against
us, with what takes its place.

| Part | ActiveSync | Today's best | Ours | Stands |
|---|---|---|---|---|
| What changed | Clocks compared | Dropbox, Syncthing: each side remembered | Each side remembered as it was left; no clock compared across sides; an empty side deletes nothing | built |
| Changed on both sides | A question for every item | A second "conflicted copy" | An appointment or a person is fields, not one lump: a new phone number here and a new note there are both right. Merged field by field (a note line by line) against the last text both had; kept twice only where the same part was changed two ways (kept twice always until the owner's word: copied from the file-sync tools) | built |
| When | A schedule: a list of minutes | Phones: pushed as it changes | A change is the only good reason to sync: this PC's folders watched, a file taken once it is done being saved; one switch, as it changes or by hand (a schedule with "Every hour" until the owner's word: copied). The X51v saying when its own changed comes with the link | built, the PC's side |
| Back up | One file, written over each time; restore wipes first | Time Machine, restic: each file once, any day | Each file once by its content; every day whole; all proved before the card is touched; the card backed up before a restore; a password if wanted | built, the PC only |
| Before the first sync | Nothing: a first sync could empty a side | Nothing | What LegacySync may write to backed up by itself before it first does; not backed up, not written to | built |
| Programs | A list, and each installer run on the PC | App stores | **Not even that:** a folder opened. A program dropped on the page, checked on the PC first (built for the X51v? does it fit? does it need a file that is missing?), then put on the card, with what it added known so it can go cleanly | waits for the X51v running Windows Mobile programs: until then it would check programs nothing runs |
| Explore | An Explorer folder | The same | The card's folders in the window and Explorer; a file saved or dropped in this PC's X51v folder goes over by itself | built |
| Where it works | The cradle; Wi-Fi taken out in 4.x for security | Anywhere, through a company's server | Dock, home Wi-Fi and away over one sealed link to the owner's own PC | Spotify, and calendar, contacts, tasks and notes as the X51v runs ([legacysync-live.md](legacysync-live.md)); **files, pictures and music need the card or drive mode** |
| The data on the PC | Outlook only | A company's account | Standard files any program opens | built |
| The window | Words and a list | Web pages in a shell (~150 MB each) | A drawing of one tested text in the engine Windows has; under 2 MB | built |

Next, in the order that helps the owner most: the X51v's screen on the
first page, files and pictures over the link, then Programs.

## Where it stands (2026-12-16)

Built and tested on this PC with a made-up card: the window, the card in
drive mode or in a reader, files, pictures, calendar, contacts, tasks and
notes both ways, recordings, and backups. Not yet on the owner's X51v.

The same night the organizer over the link with the X51v running, and its
battery on the first page (host-tested; not on the X51v yet).

Still to build: files and pictures over the link, the X51v's screen on the
first page (R827), a file of many appointments taken apart, Outlook itself.
