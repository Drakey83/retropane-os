# File Explorer: Rule 0 sheet

Windows Mobile 5's File Explorer has no counterpart in RetroPane OS yet:
Applications' and Classic's Files icons, and Classic's My Device, answer
"Not yet". Until 2026-12-25 no sheet said so, and the parity counts left
the whole app out (R689). This sheet is the list of what is owed; the
design was picked 2026-12-28.

- **Windows Mobile's way (a finding):** one folder at a time in a flat
  list, a pull-down for the way up, copy and paste through a menu, no
  search in the app, no preview, and a long copy that blocks it.
- **What there is to build on:** the card reader and writer apps already
  ask through (`shell/player/src/cardfiles.rs`), Settings' removal of a
  game's whole folder a few entries a question, LegacySync's Explore for
  the PC's side.

## Borrow and beat (researched 2026-12-28)

Read for it: Total Commander/CE's own help (ghisler.com/cecmd.htm), ixbt's
review of Resco Explorer 6.10 (ixbt.com/soft/resco-explorer-6.shtml), Apple's
iPhone guide for Files, 9to5Google and Google's help on Android's Files,
Yazi's own blog (yazi-rs.github.io/blog). "Known" marks what comes from
using the program, with no page read for it this time.

| Problem | Their way | Ours | Why ours wins |
|---|---|---|---|
| Two places on a small upright screen | Total Commander/CE: one window as it comes; two are stacked, or one shows with a < > key to the other. Windows Mobile 5: one folder (known). Android: a second window beside the first | One list as it opens; Two panes a tab, the pane worked in larger | Ten files a page, and where a file goes can be seen before it is sent |
| Copying from here to there | Windows Mobile: Copy, walk to the folder, Paste (known). Total Commander: a dialog with the path to type or a tree. iOS: a sheet to walk through again | In Two panes the other side is where it goes; from one list, the place is chosen along the top | No path typed |
| Choosing several | iOS: Select, then the files. Total Commander: tap, or a Ctl key and a drag; a pattern for many | A check box on every row; the count, the size and whether there is room are in the band | No mode to enter first, and a copy that can't fit is known before it starts |
| A folder of many files | Known of Windows Mobile: the whole folder is read, then shown. Yazi: listing, kinds, pictures and folder sizes are separate jobs that can be dropped | The first screenful as soon as it is read; the rest while it stands; sizes of folders only for the ones on screen; all of it dropped as the folder is left | The page is never waited for, and nothing is read that nobody sees |
| Pictures and covers | Windows Mobile: an icon for the kind; Resco: a viewer. Phones: thumbnails remade when their store is emptied | A switch, off as it comes. On: made once, kept on the card they belong to with the file's size and date, a file with none remembered too | The second opening decodes nothing |
| A long copy | Windows Mobile: a box over the program until it ends (known) | In the background with its bar in the band, the program in use, stopped by one key | Nothing waits |
| Moving between cards | Usual: write the copy, delete the original | Written, read back from the card and compared, then deleted | A card that loses a write loses no file (R828) |
| Deleting | Total Commander/CE deletes at once, past any bin. Resco has a bin for its own deletes | At once into a Trash can on the same card, with UNDO (picked 2026-12-28, not built); only emptying it, or deleting inside it, asks, and that question is the shell's, not the program's | Nothing to read before an everyday delete, and a File Explorer gone wrong deletes nothing for good |
| Finding a file | Total Commander, Resco: name, text, date, size, one folder tree at a time (known) | Every card at once, results as they are found, by name first | One question for all cards |
| The D-pad | Resco 6: Left doesn't go up a folder, named as its fault in the review | Every row, box, place and tool reached by it; how is settled as it is built | Everything without the stylus |

### To be measured on the X51v

Same card, same folders, Windows Mobile's File Explorer first and then ours.
No win is claimed before the run; the targets are what the design is held to.

| Measure | Target |
|---|---|
| A folder of 1,000 files: first screenful shown | 100 ms, and under Windows Mobile's |
| The same folder whole, sorted by date | 500 ms, and under Windows Mobile's |
| Scrolling it | 60 fps, never under 30 |
| A folder of 100 pictures, first opening: every thumbnail on screen in | 1.5 s |
| The same, second opening | 150 ms |
| A 50 MB file copied SD Card to CF Card, read back | no slower than Windows Mobile's copy without its check |
| Memory while open | 1 MB at most; 0 after it closes |
| Frames while a copy runs | 30 fps at least |

How each is taken, the same card and folders in both systems:

- **Listing:** the image says it itself (`files: a folder of card 0: its first
  .. bytes in .. us`, `files: listing 0 whole in .. ms`). Windows Mobile's
  from a camera's frames, tap to list, ours filmed too so that both have the
  same clock.
- **Scrolling, and frames while a copy runs:** the frame log of the run, as for
  the other lists.
- **The copy:** needs a test build (`RP_FILE_WRITES=1`) and a card with nothing
  on it to lose, after the SD card's writing is proven (`files: a copy ended:
  done, .. bytes in .. ms`, its reading back in it).
- **Memory:** 724 KB open as built 2026-12-28 before the keys that change a card
  (`xtask/src/userimg.rs` holds it to 760); 0 after it closes from the run's log.
- **Pictures:** not until Small pictures is built (R1360).

### The look: picked D (2026-12-28)

Picked from the second sheet (D, E, F): what it does before how it looks.
For the kit after 23.

- **One list as it opens:** ten rows a page, each with its check box, name,
  size and date. The places along the top: SD and CF. Axim and PC are
  left out until they have files to show (picked 2026-12-28), then come back in
  their places (`WORKS` in `apps/files/src/lib.rs`), PC only while connected.
- **Copy, Move, Rename, Delete, New** always in sight.
- **Two panes** is a tab, the pane worked in larger. **Search** is a tab over
  both cards.
- **No preview:** a file tapped opens in its app. "Small pictures" is a
  switch, off as it comes.
- **Delete moves to a Trash can at once,** with no question, one can on each
  card (picked 2026-12-28, not built). The keys under the list give way to one
  wide UNDO for six seconds, and the band says how many things went.
  A late press on UNDO must hit nothing else: the keys come back only once no
  pen or key is down, and take no press in their first half second, nor one
  that began on UNDO. UNDO's time stops while it is held.
- **The can's page** is reached from the three dots (its things and their size
  beside it): name, the folder it was in, size; PUT BACK, DELETE, EMPTY. Emptying
  it, and deleting inside it, ask with the shell's own card (the saved
  recording's look, a red bar, KEEP lit) that says there is no way back.

**A door of its own, decided before any code:** today no app names a path. It
gets files by number, from a card's root and its `RetroPane` folder alone
(`shell/player/src/cardfiles.rs`), so that none can read outside them. File
Explorer needs a door only it may use, reading only at first, with the
security decision written down first:
[ADR-0045](../adr/0045-file-explorers-door.md) (2026-12-28, changed after its
first review).

Copy, move, rename, delete and new folder are built (2026-12-28) and switched
off (`RP_FILE_WRITES`): the page answers "Changing files is switched off for
now". Rows w4 to w7 below stay pending until the switch is on.

Two parts: reading first (all places, sorting, search, opening, properties,
hidden files); then writing, behind a switch that stays off until the SD
card's test has passed on the X51v.

The first sheet (A, B, C:
[files-light.jpg](mockups/files/files-light.jpg),
[files-dark.jpg](mockups/files/files-dark.jpg)) was not picked. Its photos are
the wallpaper candidates of [ui.md](ui.md); its file names are made up.

## Build list

| Item | From | Status | Code | Id | Level | Proof |
|---|---|---|---|---|---|---|
| One list and a tab of two panes, search, small pictures as a switch, the PC's drives | apps-and-packs: Two-pane mode, both cards side by side, search, previews, the PC drive view | blocked: owner 2026-12-31 put off: today's list stands; the two panes, search and small pictures are not written yet |  | b1 | missing |  |
| Its own program, loaded when opened and released when left | sheet | built | apps/files/src/main.rs | b2 | code | test xtask/src/conformance.rs::every_full_screen_app_keeps_the_frame_s_rules |

## WM parity

| WM feature or information | WM's | Status | Code | Id | Level | Proof |
|---|---|---|---|---|---|---|
| The folders and files of the device and each card | File Explorer's list; My Device | blocked: owner 2026-12-31 put off: each card's folders are listed; the device's own wait on its built-in storage |  | w1 | missing |  |
| Sorted by name, date, size or type | Sort By | built | apps/files/src/shelf.rs | w2 | code | test apps/files/src/tests.rs::it_sorts_by_each_head_and_the_other_way_again |
| A file opened by the app it belongs to | a tap | built | shell/today/src/filedoor.rs | w3 | code | test shell/today/src/filedoor.rs::a_file_is_handed_to_its_app_and_no_other_reads_it |
| Cut, copy and paste, of several at once | Edit > Cut, Copy, Paste | blocked: owner 2026-12-31 put off: written and tested on the PC, off in every kit until card writes have passed on the X51v |  | w4 | missing |  |
| A new folder | New Folder | blocked: owner 2026-12-31 put off: written and tested on the PC, off in every kit until card writes have passed on the X51v |  | w5 | missing |  |
| Renamed | Rename | blocked: owner 2026-12-31 put off: written and tested on the PC, off in every kit until card writes have passed on the X51v |  | w6 | missing |  |
| Deleted | Delete | blocked: owner 2026-12-31 put off: written and tested on the PC, off in every kit until card writes have passed on the X51v |  | w7 | missing |  |
| A file's size, date and whether it is read-only or hidden | Properties | built | apps/files/src/lib.rs | w8 | code | test apps/files/src/tests.rs::properties_tell_the_picked_file |
| Hidden files shown | Show All Files | built | apps/files/src/lib.rs | w9 | code | test apps/files/src/tests.rs::hidden_things_show_when_asked_for_and_are_never_picked_unseen |
| A shared folder of a PC on the network | Open Path; Go to network share | blocked: owner 2026-12-31 put off: no network file sharing is written yet |  | w10 | missing |  |
| A file sent by e-mail | Send | blocked: owner 2026-12-11 mail waits on the turnkey sign-in work; there is no mail program |  | w11 | missing |  |
| A file beamed | Beam File | blocked: owner 2026-10-18 ADR-0033 P3 and fix 6: beaming is OBEX, which the built-in radio's PIN pairing refuses; the secure dongle's, later |  | w12 | missing |  |
