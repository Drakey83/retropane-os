# The Music app and card, redesigned (R813)

The owner, 2026-12-15: "the music app and card. are both very bad and not
well designed in form or function, I do like the hero and the animation
though, as long as we can get it to not be choppy." The hero (the record
stage, its needle, its meters) is kept whole in every version here. Now
Playing stays N1, his pick.

Mock-ups: `xtask/src/music_mockups/redesign.rs`, drawn by the image's own
renderer (`RP_PREVIEW_ONLY=r813`), sheets in `docs/design/mockups/music/`.
The sheets: [A](mockups/music/r813-option-a.jpg), [B and C](mockups/music/r813-options-b-c.jpg),
[the card](mockups/music/r813-card.jpg), each light and dark.
**Waiting for the owner's pick: A, B or C for the app; K1, K2 or K3 for the
card.** Nothing below is built yet unless it says so.

## What is wrong with what is built

| Screen | Fault |
|---|---|
| Card | mostly settings: where it plays, finding a cover, finding all covers; no cover, no record, no seek bar |
| Songs | four songs on a 640-row screen: a band repeating the title bar's "Music", a player and a search field come first |
| Songs | the search field's right end is under the letters |
| Songs | the letters are 15 rows tall each, smaller than a fingertip |
| Songs | no covers: every row looks alike |
| Albums | one row of sleeves, a third of the page empty |
| Every list | the small player scrolls away with the list, so pausing means scrolling back up |
| Every list | the small player's keys are the words PAUSE and NEXT; the deck's are glass orbs |
| Playlists | inside Songs, with no page of their own |

## What others do (findings, not the answer)

- Windows Media Player 11 (Vista): covers through the whole library, an
  album's songs beside its sleeve. Reviewers liked that above all.
- Windows Media Player 12: the library and Now Playing apart. Also liked.
- Apple's, Spotify's and YouTube Music's players: a small player that stays
  on every page and opens the whole one.
- A common complaint about phone players: the queue and search put too many
  taps away.
- iPod's Cover Flow; Windows Phone's jump list (a tap on a letter opens all
  of them, large).

## Ours

Common to A and B: the tabs take the place of the band, so the list starts at
row 88, not 250; search is a key on the tabs; the player is docked at the
foot, stands still while the list moves, and shows the song's place along its
top edge. A tap on it opens the stage.

- **A, shelves.** Albums stand on glass shelves, six at a time. Songs shows
  seven with covers. A tap on a letter opens all the letters at a finger's
  size.
- **B, flow.** Albums are a row of sleeves on black glass, the one facing you
  open below. Songs are grouped beside their sleeves.
- **C, stage on top.** No dock: a small version of the hero is always at the
  top with back, play, next and the seek bar; the library is under it.

The card:

- **K1:** the whole hero, and four albums played lately.
- **K2:** the cover as large as the card holds, and keys into the library.
- **K3:** a smaller hero, a shelf of three albums, and the keys.

Where it plays and finding covers move to the menu and Settings.

## What the X51v has to do for them

- Row covers are 44 x 44 at 16 bits: 4 KB each, about 50 KB for a page and
  its neighbors, made once from the cover already read.
- The dock, the tabs and the hero are outside the moving list, so a drag
  costs them nothing.
- B's turned sleeves are the carousel's perspective quads on the 2700G.
- Frame rates are measured on the X51v before any is called done: 30 fps the
  floor, 60 the target.
