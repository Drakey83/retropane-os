# Artists, Genres and Lists: pages you know at a glance (R1139)

2026-12-25, with photos of the three pages on kit 19. Written before the
first mock-up; the looking was a web search (forums, vendors' blogs, one
paper), so partial.

## What others do (findings, not the answer)

| Who | How | What is wrong with it |
|---|---|---|
| Plexamp | artists are round photos, albums square: the shape says which | every circle the same size and weight; people ask for uncropped pictures |
| Spotify | one large picture on an artist's page; genres as colored tiles; it dropped its genre icons, and users asked for them back because an icon was quicker to find | colors carry no meaning; one tile looks like the next |
| Zune HD, Windows Phone 7 | the artist's photo behind the page and as the lock screen's picture; the lists are words only | users asked for covers beside the names |
| Streaming apps as a whole | a 2024 paper calls them strikingly alike: tiles in rows | nothing to remember a page by |
| Windows Media Player 10 Mobile | words only | what we have now |

## Ours, three ways

The first go (drawn faces, flat signs, colored tiles, crates, cassettes) was
refused the same day. It broke two rules already written (glass, never
colored tiles; no icons Claude draws). The second go draws nothing: a page is
its music's own photographs and covers under the glass, and that is what
tells one thing from the next.

- **A, pictures.** Artists as tall photographs, the name in the dark at the
  foot; a genre as its first cover's own blurred light with three covers
  standing in it; a playlist as its covers.
- **B, wide.** A row each: the photograph gone into the glass, the name
  large, the covers behind one another at the right.
- **C, things.** One artist large and the rest a strip; genres as shelves of
  black glass, the sleeves seen again in it; a playlist as a sleeve with its
  record part-way out, as the deck's.

**The picks, 2026-12-25: Artists C, Genres A.** Lists was drawn from the wrong
"Now" look, and its name was to be plainly Spotify.
So the page is **Spotify**: Search, Liked Songs, Albums, Playlists and Recently
Played, as the photo has them, drawn again three ways (A as the Genres, B as the
Artists, C sleeves with their records). **The user picked B** (2026-12-25). The
card's own playlists, where there are any, follow below.

The mock-ups read real photographs from
a folder outside the repository (`RP_PREVIEW_PHOTOS`); none is kept here.

## Built (2026-12-26, for kit 22)

`apps/music/src/tiles.rs`, drawn on the PC with real covers in both looks;
not run on the emulator or the X51v.

- **One tile for all three**: a cover's own light (three colors read off its
  small picture), up to three covers standing in it with their shadows, the
  dark foot, the shine and its rim. The light's second color, the foot and
  the shine are 4-bit masks shared by every tile of a size.
- **Genres**: two across, its first three albums' covers, its counts.
- **Artists**: the one facing large with its Play; five in the row under it,
  turned by a finger, the arrows or a tap with Albums' motion. The ends tuck
  under the next, so nothing is drawn past the page's edge.
- **Spotify**: the search, what it played last large with its Play, its three
  lists in those covers' light, the card's playlists below. The PC is asked
  one question as the page opens. The lists' counts are not known until each
  is opened, so none is shown. Its lists, the pick 2 of three (2026-12-26):
  each has two covers of the songs played last, a different one in front on
  each. They were plain glass in one cover's light (1); each list's own
  covers (3) not taken.
- Covers are made small one a frame, never while the row flies.

## The artist's picture

Not built: the large tile stands on the artist's album covers until then, so
it is never an empty frame (their covers, else the made sleeve's colors).

- The sources (2026-12-25): the Cover Art Archive and Wikimedia, no Deezer.
  The Cover Art Archive has covers only, no pictures of artists. Wikimedia has
  them, found by the artist's name through Wikidata, over https.
- Asked once, kept on the card beside the covers, "none" kept too (load once).
- A result counts only when its name is the artist's own, or a small band
  would wear somebody else's face.
- Before it is built: read Wikimedia's terms for automated asks and for the
  credit each picture needs. It sends the artist's name off the device, as
  covers do (docs/security.md).

## Their room in Music's program

An app's file is read into one buffer of 360,448 bytes
(`rp_today::program::FILE`). Music's is 351,744 with the typing box
(dae7bb192), so the pages must bring their own room. Read from that build's
symbols, 328 KB of them:

| What | Bytes | What it is |
|---|---|---|
| `app_draw` | 47,492 | every tab's page copied into one function; Artists, Genres and the lists are the same list written three times |
| `net_answer`, `event`, `card_ask` | 50,532 | run once a tap or an answer; built for size already (R1014, kit 21) |
| `deck`, `put` and ten smaller ones | about 41,000 | lay out commands or answer a tap, still built for speed |
| the JPEG encoder's two code tables | 4,096 | each made from 28 and 178 bytes of the standard's own lists |
| `rp_app_entry`, `rp_app_serve` | 18,480 | the way in, once a call: marked for size, then put inside an unmarked entry and built for speed after all |

**Measured 2026-12-26**, on kit 21's tip (7fceaf8e3) with all three pages:
368,128 B, then 356,352 B, 4,096 under the 360,448 B a file could be. What
went is code Music could never reach, or a heavier library routine than the
job needs; nothing that runs in a frame was built for size:

- the shell's picture allocator, its freezer and LZ4 (an app's picture store
  has no slots and asks the shell; only a store with slots points at them now);
- the second copy of every closure behind `&mut dyn FnMut` in the picture
  store (its table keeps a `call_once` nothing calls);
- the general text splitter and Unicode's spaces, used to cut the PC's lists
  at tabs and line ends.

What to do, in this order, each measured by the program's file size before
the next (none is done; no saving is promised here until a build shows it):

1. **One piece for all three pages.** A picture tile: two colors of a cover's
   own light, the dark foot, the shine, up to three covers standing, a name
   and a note. Genres is four of it, Artists' and Spotify's large one is it at
   464 wide, Spotify's three below carry two covers.
   The three lists go, so the pages replace code and don't add to it.
2. **What lays out commands or answers a tap built for size** (ADR-0005
   rule 8): the twelve functions of the table's second row and the way in.
   What paints pixels (the turning label, the covers) keeps its speed.
3. **The encoder's code tables not kept**: a symbol's code is found in the
   standard's own 360 bytes as it is written.

The tile's glass is masks, not pictures (the dial's way, R1023): its foot with
the covers' shadows in it, and its shine with its rim, are each one 4-bit
coverage picture kept once and colored for every tile, 21 KB each. A picture
a tile would be 83 KB, six on a scrolled page, past the 2700G's 384 KiB for
pictures. By the engine's price a tile is about 4.4 ms, a page of four about
19 ms drawn whole; a scrolled page draws only its new rows. To be priced by
`motion-cost` once built, then measured.
