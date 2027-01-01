# ADR-0045: File Explorer's door to the cards

- **Status:** Accepted for reading (rules 1 to 11), 2026-12-28, after the
  coordinator's review. **Writing (rules 12 to 19) is not accepted:** it is
  built only behind a switch that is in no kit, and waits on rule 12's
  conditions
- **Date:** 2026-12-28
- **Covers:** which program may see the cards' folders, what it is told, what
  it may ask for, and how a file reaches the app that opens it. The page:
  [files-rule0.md](../design/files-rule0.md)

## Context

No app names a file or a folder. An app asks for a kind (`CARDFILES "txt"`)
and gets names with numbers, from the card's root, its `RetroPane` folder and,
for songs, `Music` (`shell/player/src/cardfiles.rs`). It can't read outside
them, whatever goes wrong inside it. File Explorer has to show every folder of
both cards, so it needs more than that, and nobody else should get it.

What the code gives us today:

- Each app is a program of its own behind a wall. The shell calls it and takes
  its questions, so the shell knows who asks without being told.
- `rp-fat` can list, read, write, rename, move and delete by an entry's place
  on the card (`kernel/fat/src/node.rs`, made for the PC's file access,
  ADR-0037), with whole names of up to 255 letters in any alphabet. A place is
  checked before use, but it is only a number: a program could make one up.
- What an app hands the shell is checked at the boundary (`apps/api/src/wire.rs`).

## Decision

### The door

1. **One question for reading, `CARDDIR`, answered for one program.** The shell
   answers it when the program in front is the one it loaded as File Explorer.
   Asked by any other app, a page behind Today or a desktop, it is refused in
   the shell, written in the log, and never reaches a card. Nothing in the
   question says who asks. The log gets at most 20 refusals a start, and no
   name of a file.
2. **No path goes in.** A row comes with a **ticket**: the entry's place and a
   seal over the place, the card, what it opens (a card's root, a folder, a
   file), whether it is RetroPane's own (rule 8), and the entry's long name,
   size, dates, attributes and first cluster (HMAC-SHA-256 cut to 8 bytes,
   with a key made at each start and held by the shell). The card is its slot,
   its volume number and a count that goes up each time a card leaves or comes,
   or the PC has had it: no ticket outlives that, and a copy of a card, volume
   number and all, takes none of the first one's. To open a folder or a file, the program gives the ticket
   back. The shell reads the entry at that place again and works the seal out
   again. A ticket made up, from another card, from before a restart, or for
   an entry that has changed since is refused (compared in constant time), and
   what is then opened is the entry the seal was just checked on, not a second
   reading of it. The ticket of a card's root has no entry: it stands for place
   0 under a parent called `Card`, which no entry's ticket can carry. Until the
   device's random numbers are ready there is no key and everything is refused,
   never a weaker key; the page asks again by itself, and the log says when the
   key came. The program shows whole paths
   from the names it was given; it can't ask by one.
3. **Names, never contents.** The door tells names, sizes, dates, attributes,
   how many things a folder holds, and a card's size and free space. No byte
   of any file comes through it. Small pictures (a switch, off as it comes)
   are made by the OS and handed over as finished pixels from the one picture
   store (ADR-0044). Copying, comparing and deleting are the OS's work. So a
   File Explorer gone wrong can leak names and 40-pixel pictures, and nothing
   else.
4. **The shell keeps the place in a listing**, not the program: one for each
   pane, 40 bytes each. The program says only "more of pane 0".
5. **A bounded piece at a time.** A question reads the card for at most 8 ms,
   then answers with the rows it has. It is asked only while nothing moves on
   the screen, as every card question is.
6. **Search is listing.** The program opens folder after folder by their
   tickets and compares the names itself. There is no second way in.

### A file opened in its app

7. **The OS chooses the app** by the file's kind and hands over that one file.
   The app reads it by a number no list uses (255; a list ends at 249, held by
   the compiler), through the reader it already has for its kind, read only. It gets the name and the bytes, not the
   folder or what lies beside it. Music and Videos get no bytes at all: the OS
   starts that song or film from their own lists. A contact or calendar file
   waits on the app's import page for a tap; nothing is added by opening it.
   The grant is for one app, one file and one stay of the card: it ends when
   the app closes, when another file is handed over, or when the card leaves,
   back in or not. Programs (.exe, .cab) are not handed over by this decision:
   they are ADR-0043's.
8. **RetroPane's own files are shown and never handed over,** on either card.
   What is the owner's is named, not what is the OS's, so a private file made
   by next year's code is safe before anybody thinks of it:
   - everything under `RPSYS`, and under `RetroPane` every folder but
     `lyrics`. Today that is `bt` (the Bluetooth keys), `wifi` (a password may
     lie there in plain text), `os`, `Radio` and `covers`;
   - a file lying straight in `RetroPane` unless it is of a kind the apps put
     there or take from there (notes, contacts, calendars, drawings, pictures,
     playlists, songs) and not a text of the OS or of a test. **The other half
     of this:** the OS never puts anything private straight into `RetroPane`,
     only into a folder of its own there;
   - in the card's root: the files that start the device, `*.PAK`,
     `CRASHLOG.TXT` and the run logs' folder `rplog`.

   The shell works this out while it lists, from the entry's long name in any
   case and from what the parent's ticket says, and seals the answer: whatever
   lies in a folder of RetroPane's own is its own, at any depth, reached by
   search or not. A name a program sends plays no part. On a card whose long
   names are damaged only the short one is left (`RETROP~1`); it counts as
   `RetroPane`.

### What is shown

9. **Everything, honestly.** Hidden and system entries, and RetroPane's own
   folders, show only with Hidden files on. A folder that can't be read to
   its end says so under its name ("the rest can't be read"), never cut short in
   silence.
10. **The Axim's own memory** can't be read by our code yet (R6, R21). Its tab
    is left out until it can (the owner's pick, 2026-12-28). Once it can, it is a third card to this door, and the
    organizer's records and the settings stay outside it: they aren't files to
    an app.
11. **The PC** is listed by LegacySync, not by this door: the PC decides what it
    shows, makes its own tickets, and answers only while its user is there
    (a locked PC refuses, as for its other files). The tab is left out until
    that works (R1361), then shows only while it is connected.

### Writing (built, switched off)

12. **A question of its own, `CARDEDIT`,** for the open File Explorer alone,
    refused unless the image was built with the writing switch
    (`RP_FILE_WRITES`, in no kit). The switch stays off until the SD card's lost
    writes of 2026-12-28 are explained and the cure is proven on the X51v.
    Reading never depends on it. **Two more conditions before it is ever on in
    a kit:** the change's code read by the coordinator on its own, and the
    question of the program itself looked at again (R1363): whether the
    File Explorer that was loaded is ours, checked as it is loaded, and
    ADR-0017's signature before a release.
13. **It takes tickets, and one new name** for Rename and New folder, checked
    by the file system's own rule (`valid_name`: no slash, no `..`, no control
    letters).
14. **The files that start the device, and rule 8's, are refused** by the OS
    whatever is asked: renamed, moved, deleted or written over.
15. **The shell asks before a delete, not the program.** The OS counts what
    would go. Then the shell itself draws the question over the page (the
    first name, how many more, files, folders and bytes, all of its own
    counting) and takes the answer itself: no press reaches the program
    meanwhile, none counts in the first half second, and the D-pad starts on
    KEEP. Only a DELETE there opens the way, for just the things counted
    before it: each has a number worked out over its ticket, that asking,
    that count, and one running hash (SHA-256) of every entry found in it: its
    name, place, size, date and first cluster. What a thing holds is counted
    once more as it is deleted, and if anything in it came, went or was put in
    another's place, it stays and is to be asked about again. The yes is gone with the next count, or when File Explorer
    closes. A move over an existing file, or Replace, would need the same
    question; neither exists (rule 17).
16. **A move deletes the original last:** written with no name yet, read back
    from the card itself (what is kept of it in RAM let go first) and
    compared by a 64-bit sum, named, and only then the original goes, if it
    is still as it was. A difference leaves the original and removes the
    copy. On one card only the entry moves, and no byte of the file is
    written. A copy is read back the same way.
17. **Nothing is ever written over.** A name that is taken gets a number,
    " (2)" to " (99)"; Rename and New folder say the name is taken.
18. **Stopped, or failed, it takes back** what it made of the thing it was at;
    things done before it stay done. File Explorer closed in the middle is a
    stop. A card pulled in the middle keeps a part of the copy, and the page
    says so; the original is whole.

19. **Deleted things go to a Trash can** (the owner's pick, 2026-12-28; planned,
    not built). Each card has its own, a folder of RetroPane's own on that card
    (`RetroPane/Trash`), so rule 8 already keeps every app, search and
    list out of it, and the PC's side leaves it out too.
    - Into it, only the entry moves: no byte of the file is written, no file is
      too large, and no free space is won until the can is emptied. Each thing
      gets a folder of its own there, with a small record of where it was,
      written first and read back from the card before the entry moves. If it
      isn't as written, nothing moves and the page says so. A battery out
      between the two loses nothing.
    - **Put back** makes the folder again if it is gone, and gives a number if
      the name is taken (rule 17). The record is a card's bytes like any other:
      each name in it is checked (rule 13), and it can't lead into what rule
      8 or 14 keeps. A thing whose record is missing or damaged still shows,
      under its own name, and Put back asks where to; it is never hidden and
      never cleared away as a leftover.
    - The can carries a mark of ours. A folder called `Trash` that was there
      before, without it, isn't taken for the can. What an old program or a PC
      with a card reader changed in it is outside input like any folder's:
      bounded walks, and the can stays where it is.
    - Moving there is done at once, not asked, with an UNDO key for a few
      seconds (picked 2026-12-28); UNDO is Put back for all of that delete. So a
      File Explorer gone wrong could put things in the can unasked; they can
      all be put back. Rule 15's question is for real deletes: **Empty,** and deleting from inside the can, are the only ones,
      asked with the card that says there is no way back.
    - Never emptied by itself. When a copy doesn't fit, the page says how much
      the can holds and offers to empty it. Where a card's free space is shown,
      so is what its can holds, on the PC's side too, which doesn't list the
      can: a card never looks full for no reason.
    - The can is reached by a ticket of its own kind (rule 2): shown to File
      Explorer, never opened in an app.

### On the desktop

20. **A program or a file can be sent to the desktop** (decided 2026-12-30, as
    Windows' Send to > Desktop): File Explorer gives its ticket (`CARDDIR`'s
    `d`), and the OS keeps a record of 96 bytes in `RetroPane/desktop.bin` on
    the SD card, 24 at most. No path is kept and no shortcut file is written: a
    program is its number in the cards' list, a file is the volume's number,
    its entry's place, what it lies in, and its name.
    - Rules 2 and 8 hold when it is sent: RetroPane's own files are refused.
    - The desktop never learns the place. It gets a number, a name and which
      app it is for, and says only "open this number", "its icon is on" and
      "it was deleted".
    - Opened, the entry is read again. Another card, another name there, a
      folder: refused, and the shell says the file isn't there any more. Then
      it gets a new ticket and goes through rule 7 like any tapped file.
    - Deleting the icon deletes the record alone, never the file.
    - **What this doesn't hold back:** the record lies on the card, so who
      writes the card can write one that names a file of RetroPane's own on
      that same card. It opens only by the owner's tap, in the app for its
      kind, read only; he sees his own file. The record can't be sealed with the
      door's key, which is made anew at each start.
    - Folders can't be sent yet (R1474).

## The four lenses

| Lens | Effect |
|---|---|
| 🔁 Iterate | Every refusal has a PC test: another program, a made-up ticket, one flipped bit, a changed entry, another card, the same card put in again, RetroPane's own files at any depth. The time a sealed row costs is measured on the X51v with the page |
| ✨ Modernize | A program gets keys to things it was shown, not the run of the disk |
| 🗄️ Legacy support | Old Windows Mobile programs are untouched: theirs is ADR-0043 rule 8. FAT12 to exFAT alike, names in any alphabet |
| ⚡ Better / faster | No path is looked up folder by folder: an entry is one read from its place. A folder kept by the program costs the card nothing the second time |

## Hardware limit or choice?

All of it is a choice. Windows Mobile let every program read and change every
file, its own system's included; that was software.

## Alternatives considered

- **Whole paths in, checked by the shell** (Windows Mobile, Total Commander,
  most systems). Simple, and every check for `..`, case, short names and odd
  letters has to be right for good. A path is also looked up a folder at a
  time. Rejected: a ticket has nothing to check but its seal.
- **Bare places, as the PC's file access uses them.** `rp-fat` checks that a
  place looks like an entry, and a file can be written that looks like one.
  Over the cable the PC may read the whole card anyway; an app may not.
- **The shell keeps every listing and the program names rows by number.** Safe
  as well, but 1,000 rows are some 50 KB of the shell's memory, held open or
  not. The seal keeps nothing.
- **A picker the OS draws** (iOS and Android's way for other apps). Right for an
  app that wants one file. File Explorer is the picker.
- **A right to edit sealed into each row's ticket.** Any program that may list
  could ask for such a row, so it would hold nothing back. The switch (rule 12)
  and the shell's own question (rule 15) do.
- **Trusting only a File Explorer file whose hash the OS carries.** Whoever can
  replace the program's file on a card already holds the card and can read
  everything on it, and rule 3 leaves little to win. That holds for reading;
  for writing it is looked at again (rule 12). It would cost time at
  every opening. When the apps are installed in the device's own memory their
  signature covers this one too (ADR-0017).

## Consequences

- Every app that opens files has to take one handed to it (Notes, Contacts,
  Calendar, Music, Videos, Pictures). Until an app does, File Explorer says
  there is no app for that kind.
- A ticket dies when its entry changes. After a change the page lists the folder
  again and keeps its place by name.
- Format card (ADR-0036) will be a row in the three dots under a card's tab. It
  gets a question of its own and the owner's yes by name; nothing here allows
  it.
- Known limits of the writing: a copy doesn't carry the read-only and system marks; a
  song playing while it is deleted is not looked for first; 512 things in one
  go, a folder counting as one.
- Known limit of the reading: a copy of RetroPane's private folders that
  somebody made under another name is an ordinary folder to the door.

## Security checklist (docs/security.md)

- **Outside input:** the card's folders (hostile cards: bounded walks in
  `rp-fat`, 1,500-card corruption tests) and the program's questions (ticket
  length, card number and pane checked; anything else is an error).
- **Exposed, to whom:** names, sizes and dates, to File Explorer alone; one
  file's bytes, to the app the user opened it in, by the user's tap.
- **Privileged:** listing, sealing and copying run in the shell. The program
  runs unprivileged behind its wall.
