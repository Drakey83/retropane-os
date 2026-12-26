# Songs: finding one song among many (R1103, R1104)

The owner, 2026-12-24: "songs should probably be redesigened too to make it
more user friendy to navigate through all the individual songs". Three
mock-ups (A, B, C) were drawn without looking at other apps first; he asked,
and this is the look they should have started from (2026-12-25, web search;
mostly vendors' help pages, forums and reviews, so partial).

## What others do (findings, not the answer)

| Who | How | What is wrong with it |
|---|---|---|
| Poweramp | one list, many sorts (stars included) in a menu, letters down the side | one sort at a time; letters skipped once sorted by artist; the stars' sort is far down a long menu |
| Spotify, Liked Songs | filter chips on top, made from what you own (needs 30 songs) | a mood is a guess, made by a server |
| Plexamp | filters that stay on until cleared, lit when on; Most Played, recent plays | sorts forgotten between visits |
| Doppler | search of the whole library, Artists, Albums and Songs | nothing for "something I haven't heard" |
| Windows Media Player 10 Mobile | stars tapped on the playing screen | words only in lists |

On letters: in a 2022 study of phone lists an alphabetic index beat both
swiping and a scroll bar wherever the name was, and swiping tired people.
Tognazzini's point about Apple's thin strip: once touched, the whole screen
is the target. Our own fault, already written in music-redesign.md: letters
smaller than a fingertip. Mock-up A repeated it.

## Ours

- **D, letters that grow.** Only letters with songs are there. Touched, the
  five round the finger grow to a fingertip's size, with how many songs each
  has, and the list jumps. Sort and filters stay on top and work together
  (by artist, 4 stars and up). The strip follows the sort. D-pad left and
  right go a letter at a time.
- **E, the radio's dial.** The dial he picked for Radio, with letters for
  stations and a tick a song: one way to find things in the whole app. Sort
  and filters are in the menu.
- **F, piles.** Favorites, New, Played and Unplayed made by themselves from
  the card, every song under them. No letters, so slowest on a long list.

New, Played and Unplayed need two facts a song kept on the card that the
library doesn't keep yet: when it came, and its plays. Stars are kept now.

Sheet: [r1103-songs-2.jpg](mockups/music/r1103-songs-2.jpg).

## Built (the owner's pick D, 2026-12-25)

`apps/music/src/songs.rs`. How the parts work, and Claude's calls on what
the picture doesn't say:

- **The order is made once** and kept until the card, a rating, a play or a
  key on top changes it; a frame lays only the rows near the window.
- **The strip follows the sort**: an artist's letters, the stars (5 to 1,
  then `-`), or the months songs came. At most 27; what is past them stays
  under the last.
- **D-pad**: left and right put the focus on the next letter's first song,
  so the last letters are reached though the list can't scroll that far;
  the grown letters show for 0.9 s. Up from the list goes to the keys, then
  the three dots.
- **New** is what came within 14 days of the newest song on the card, not of
  today: the last batch copied is always there, and a wrong clock hides
  nothing. The day is the file's own creation date on the card, sent with
  its words (`CARDLIB`'s last two fields: the day, and its path's key).
- **Unplayed**: the OS's player notes a song once 20 s of it were heard, or
  half of a shorter one, so songs played with Music closed count and ones
  skipped past don't. Written to the card once in a song's life. A song
  played while Unplayed is up stays in the list until the next one starts.
- **Its album** is in a held song's menu, now that the big sleeve that
  opened it is gone.
- **LYRICS** on the playing screen stands left of the stars.
- The covers beside songs went from 88 to 42 px: the picture store is about
  70 KB smaller with the stars and letters in it, twice (its frozen copy too).
- The letters are one coverage picture: a command each took the frame's last
  ones, and two of the three dots went missing.
- No more-below key here: the strip says where the list stands, and the last
  row fades at the foot, as in the picture he picked.

The four choices about what a word means (New's 14 days, Unplayed's 20 s, the
same star again, Its album) were told to the owner on 2026-12-25 and are his
to change.
