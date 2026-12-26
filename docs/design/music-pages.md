# Artists, Genres and Lists: pages you know at a glance (R1139)

The owner, 2026-12-25, with photos of the three pages on kit 19: "these pages
are all also very boring, cant we fetch the artist picture and also redesign
it so it isnt just list like each catagory should have a icon to
differentiate itself or something". Written before the first mock-up; the
looking was a web search (forums, vendors' blogs, one paper), so partial.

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
refused the same day: "your design language looks too cartoony". It broke two
rules already written (glass, never colored tiles; no icons Claude draws).
The second go draws nothing: a page is its music's own photographs and
covers under the glass, and that is what tells one thing from the next.

- **A, pictures.** Artists as tall photographs, the name in the dark at the
  foot; a genre as its first cover's own blurred light with three covers
  standing in it; a playlist as its covers.
- **B, wide.** A row each: the photograph gone into the glass, the name
  large, the covers behind one another at the right.
- **C, things.** One artist large and the rest a strip; genres as shelves of
  black glass, the sleeves seen again in it; a playlist as a sleeve with its
  record part-way out, as the deck's.

**The owner's picks, 2026-12-25: Artists C, Genres A.** Of Lists: "you based
it off of the wrong \"Now\" look, list (not sure why its called that, should
just be Spotify)". So the page is **Spotify**: Search, Liked Songs, Albums,
Playlists and Recently Played, as his photo has them, drawn again three ways
(A as his Genres, B as his Artists, C sleeves with their records). **He picked B**
(2026-12-25). The card's own playlists, where there are any, follow below.

The mock-ups read real photographs from
a folder outside the repository (`RP_PREVIEW_PHOTOS`); none is kept here.

## The artist's picture

- Asked of the same service the radio's covers come from (R1051: plain http,
  no key, no LegacySync), by `search/artist?q=<name>`; checked 2026-12-25: a
  known name answers with a 250 px picture, an unknown one with an empty list.
- Asked once, kept on the card beside the covers, "none" kept too (load once).
- A result counts only when its name is the artist's own, or a small band
  would wear somebody else's face.
- No picture found, or no internet: the artist's own album cover in the same
  shape; with no cover, the made sleeve. Never an empty frame.
- Before it is built: read the service's terms for keeping pictures. It sends
  the artist's name off the device, as covers do (docs/security.md).
