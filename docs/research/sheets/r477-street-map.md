# R477: the map at street level (sheet for 2026-12-25)

2026-12-03 Today + stops at the town and its main roads (zoom 10): that is
as fine as Natural Earth, the map's data, goes. Streets need
OpenStreetMap's data. The terms below were read on the providers' own
pages on 2026-12-25. Nothing has been downloaded; a download waits for the
yes.

## The pick, 2026-12-25: B

First A, streets only, then
B. So: streets as you look, recent places remembered (A), and
the "Keep this area" button (B). No whole states (C). The picture the
user saw: docs/design/mockups/r477-street-map.png.

**Every country** (2026-12-25): the data is the whole world's, as finely
as people there have mapped it. A place's name comes in its own writing
and in Latin letters (`name`, `name:latin`); the font has Latin-1 only
(R1019), so a name it can't show whole is shown in its Latin letters,
never with letters missing. Read right on six real tiles of Seattle the
same day (1.4 MB).

**Always true, whichever is picked.** The world map to zoom 10 stays in
the OS, as now, with no card. Streets are an addition: with no card and no
network, + stops at 10 as today, never at an empty page.

| | A. Streets as you look | B. Save my town | C. Whole country on the card |
|---|---|---|---|
| What happens | Press + past 10: the streets there come over Wi-Fi or the dock and are kept | A button on the map: "Keep this area". Streets there then work with no network | Nothing to press: a card file holds a whole state or country |
| Source | OpenFreeMap | OpenFreeMap | Protomaps' OpenStreetMap file, cut on the PC |
| Terms | Free, no key. Only what the user is looking at | Free. An area the user picks, at most 50 MB and 3,000 tiles each, 4 requests at a time | Free data (ODbL). They ask that we host our own copy rather than link to theirs |
| Size | A few tiles a view; a small cache in memory and flash, more with a card | Never over 50 MB an area; a town's true size not measured yet | The whole world is about 120 GB, and each zoom level about doubles it; a state not measured yet |
| Where it is kept | Flash, a small fixed cache; the card if there is one | The card; one small area in flash without one | The card only |
| No card | Works | Works for one small area | Doesn't exist |
| Needs a PC | No | No | Yes, or our own hosting |

All three must show "OpenStreetMap" credit on the map. How deep: zoom 14
is where the data ends; the X51v can draw it larger to 16 (single
streets), because it is lines, not a picture.

**Recommended: A and B together.** It is one reader and one drawer: A is
what you see now, B is "keep it". It works with no card, as the OS must,
and puts no server or bill on the project. C later, only if people ask for
whole states off line.

Rule 0. Windows Mobile's maps were pictures from the PC or a paid card.
Phones fetch vector tiles and draw them on the GPU. Ours does the same
drawing in our own look and font, but turns each tile once into the
display lists the radar map already draws from, so a pan costs what it
costs today. To be measured on the X51v before it is called done.

**Risk:** OpenFreeMap promises no uptime. If it goes, streets stop coming
(kept areas stay) and the address is one line to change: its tiles are a
common format that others serve too.

Sources: openfreemap.org/tos/, docs.protomaps.com/basemaps/downloads.
