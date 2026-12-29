# ADR-0044: One picture store for the whole OS

- **Status:** **Accepted** (Claude's call; the wish for one store is the user's,
  2026-12-27)
- **Date:** 2026-12-27
- **Covers:** every picture that is made once and shown again: the carousel's
  faces, the open apps' cards, covers, film stills, programs' icons,
  Spotify's pictures

## What was wrong (kit 22.1 on the X51v, its own log)

- Programs' icons on Games' Add a game page were kept nowhere: 55 asks for
  29 icons, 150 ms each, 8.2 s in all, again at every opening.
- An open app's picture lived in the 2700G's memory alone. One given to a
  film, or of an app put away, was gone: the open apps' page showed a plain
  colored card. So the pictures of apps put away could not be lent, and
  they stood between the holes a 640 x 480 film needs.
- Songs' covers were drawn at 42 px since R1103, a size the store did not
  keep ("not a size kept" in the log), and one refusal ended all keeping in
  Music until it was opened again. Spotify's rows never asked the store.
- A change of look dropped all eight faces before one new one was made. The
  carousel then opened with 1, 1, 2 and 3 of 8 for as long as the X51v was
  in use, because faces are drawn only while Today stands still.

## What others do (findings)

Windows Mobile's shell read each icon from its file as it drew it. Glide and
Coil on Android have one loader for a whole app, with levels: on screen, in
memory, decoded on disk, the source; least recently used goes first.
freedesktop's thumbnails are one place for all programs, in set sizes, and
keep failures too. All of them keep compressed files and decode again.

## Decision

1. **One mechanism, four levels.** The 2700G's memory; RAM (`askcache`, in
   front of every app's question); the install's card; and last whoever
   makes the picture. A question goes down only as far as it must, and the
   answer is kept on the way up.
2. **Finished pictures.** What is kept is what the screen takes: 16 bits a
   pixel, its shown size, no decoding. One read brings it.
3. **Sections.** Each kind has slots of its own length and its own number of
   them, so a long Spotify list can't push out the carousel. A section is
   one run of sectors, reserved once: no folder or FAT write afterwards.

   | Section | A picture | How many | File |
   | --- | --- | --- | --- |
   | Faces, a look each | 147,456 B | 2 x 8 | `RPSYS/FACES.RPF` |
   | Open apps' cards | 147,456 B | 16 | the same |
   | Covers: 176, 128, 98 px, Spotify's rows 44, Songs 42 | 3.5 to 62 KB | 256 each, 180 of 176 px | `RPSYS/COVERS.RPC` |
   | Photos' thumbnails, 96 px: Pictures' and Contacts' alike | 18,432 B | 256 | the same |
   | Programs' icons, and which have none | 9,216 B | 224 | the same |
   | Film stills | 10,368 B | 256 | `RPSYS/FILMS.RPC` |

   Two kinds of file: a few large pictures written over many passes, and
   many small ones found by a key. The covers' file keeps its length and its
   place on the card; its lists are new, so covers kept by kit 22 are made
   once more. An open app's card is known in RAM alone, as what it shows
   ends with that start.

4. **A picture is known by what it is,** not by where: a cover by its bytes,
   a program by its number and its file's size and date, a face by the build
   that drew it. A changed source has another key, so an old picture is
   never shown for it.
5. **Least recently used goes first.** Each section counts for itself: a
   picture taken in is the newest. One looked at is written down as used
   only once half its section is newer, so looking costs the card nothing
   most times, and what is still looked at never goes.
6. **Misses are kept:** a program without an icon is not read again.
7. **Never half a picture.** A slot is struck off before it is written and
   named after its last piece; power lost at any point leaves it empty.
8. **Nothing waits for the card.** Pieces go out while the OS stands still,
   and the card is asked, not waited for.
9. **No card, or a full or locked one:** RAM alone, said once in the log. A
   card pulled out closes its sections; the same card back opens them.
   Internal flash is not written: that needs approval.
10. **What is shown stays until its successor is there.** After a change of
    look the old faces stand until each new one is made; never plain glass.
11. **It is counted.** The log says for each section: from RAM, from the
    card, made, and made again. The last is a fault to be found.

12. **Everything the OS makes or loads is kept** (the scope settled
    2026-12-27), not only what was found slow. A picture is made again only
    when its source changed or its room was really needed; leaving a page is
    no reason. One whose room was needed comes back from a finished copy, or
    is painted again where that is shorter than reading one.
13. **What is still used stays.** The answers in RAM lie in a ring; one given
    since the ring last came round to it is passed over once. Until then the
    oldest went, used or not.
14. **Two checks hold it.** On the PC every page and app is shown twice round
    and a picture painted twice, pixel for pixel, fails the build
    (`no_picture_is_painted_twice_in_two_rounds`). On the X51v the line of a
    question whose picture was brought before says how often, how long ago and
    why (`rp_today::again`).

## Every kind of picture

What 22.1's log on the X51v counted is given; "painted" is on the CPU.

| Picture | Kept in | Goes when | Comes back from | 22.1: asked, of them again |
| --- | --- | --- | --- | --- |
| Carousel faces | 2700G, card | A film's frames, a change of look | The card's section | not counted |
| Open apps' cards | 2700G, card | A film's frames | The card's section | not counted |
| Icon packs, Music's record, keys and tonearm, wallpaper tiles | RAM (rule 13) | Other answers | The card's pack | 108, 47 |
| Covers | The app's slots | Another program's need | `COVERS.RPC` | 95, 65 |
| Programs' icons (Add a game) | The app's slots | The page's own scrolling | `COVERS.RPC` | 55, 26 |
| Film stills | The app's slots | Another program's need | `FILMS.RPC` | 145, 113 |
| Games' large and small pictures | The app's slots | Another program's need | The game's finished picture on the card, 11 reads of 7 ms | 115, 104 |
| Photos' thumbnails (Pictures, Contacts' chooser) | The app's slots | The app closed, Contacts' scrolling | `COVERS.RPC`, by the photo's own bytes; until now its JPEG was read and decoded at every opening | not counted: 1,584 pieces of files read |
| Gauges, keys, discs, reflections | The app's slots | Another program's need | Painted again | not counted |

Weather's icons are the shell's own, in slots no program can take. Not looked
at yet, so not claimed: the radar and maps, artists' photos, stations' art,
Notes' ink.

## Order of building

1. Open apps' cards in the faces' file; those of apps put away may then be
   lent to a film.
2. Faces stand through a change of look.
3. Programs' icons, Spotify's and Songs' covers; a size shown that is not
   kept does not build.
4. Film stills under rule 5 (they are 256 for at most 200 films listed, so
   none has had to go).

## Shown

(Each with its commit; nothing on the X51v yet.)
