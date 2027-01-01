# Weather: the app, the Today screen and the icon packs

> **Overtaken (marked 2026-12-05, R529).** This is the first plan of
> 2026-10-16, kept for its history. The Weather app as designed and built
> is in [weather-rule0.md](weather-rule0.md); read that, not this.

A headline feature Windows Mobile never had by default (2026-10-16). The look is in [ui.md](ui.md) ("Weather and icons", "The
smoked-glass design language", boards N-R); the app list it belongs to is in [apps-and-packs.md](apps-and-packs.md).

## What it is

- **The Today screen's hero:** the current conditions large, front and
  centre, the sky as the wallpaper, the icon breaking out of its glass tile
  ([ui.md](ui.md)).
- **A Weather app:** now, hourly, days ahead, saved places. Its screens
  and flows, both looks: [weather-flows.md](weather-flows.md) (a draft
  for a vote, 2026-10-30).
- **Forecast data** over the network once networking lands (ROADMAP
  Phase 6): source, privacy and caching are a design to come; every feed
  is parsed as hostile input (`docs/security.md`).

## Icon packs (decided 2026-10-16)

- **One pack in the system** (flash), keeping the base small. **It is VClouds'
  weather icons** (2026-10-17), used with the permission and credited to the
  user on the About screen and beside the files
  ([assets/weather/vclouds/](../../assets/weather/vclouds/README.md)).
- **Five more packs**, the (Golden Hour, Frosted, Noir, Aurora, Chrome),
  install onto the SD or CF card when one is present, from the expansion
  pack ([ADR-0018](../adr/0018-optional-packs.md),
  [apps-and-packs.md](apps-and-packs.md) §5). With no card, the one
  built-in pack is the only option.
- **Bring your own:** users add their own pack from the card.
- **Where the extra packs come from:** artists' packs with a free licence that allows shipping in RetroPane, ones
  the user likes (still to find); or packs the user makes. Never icons drawn by Claude. Ruled out by hand for
  looks: Meteocons, Erik Flowers' Weather Icons, Oxygen, Tango.

### The pack format: keyed by the WMO weather codes

Forecast feeds send a condition *code*, not a picture: the World
Meteorological Organization's weather interpretation codes (the
WMO 4677 family, as the open feeds use them). A pack is a set of pictures
named for the icons below, each covering a group of codes, so any pack that
has every name works. Pictures are transparent PNGs, all the same size
within a pack: square and 512 px or larger (1024 or 816 are fine), or the
native size of an older set such as VClouds' (175 x 120, never stretched to
square); the build (or the installer, for a user's pack) scales them into the
asset atlas, so they cost nothing while running (design-brief.md). A pack
is data only, checked like any input: size-capped, decoded by our own
validating PNG reader, refused if damaged.

| File | Icon | WMO codes |
|---|---|---|
| `01` | Clear sky, day | 0, 1 |
| `02` | Clear sky, night | 0, 1 |
| `03` | Partly cloudy, day | 2 |
| `04` | Partly cloudy, night | 2 |
| `05` | Cloudy | 3 (thin) |
| `06` | Overcast | 3 |
| `07` | Fog | 45, 48 |
| `08` | Drizzle | 51, 53, 55 |
| `09` | Light rain | 61 |
| `10` | Heavy rain | 63, 65 |
| `11` | Freezing rain | 56, 57, 66, 67 |
| `12` | Rain showers, day | 80, 81, 82 |
| `13` | Rain showers, night | 80, 81, 82 |
| `14` | Light snow | 71, 77 |
| `15` | Heavy snow | 73, 75 |
| `16` | Sleet | mixed rain and snow |
| `17` | Snow showers, day | 85, 86 |
| `18` | Snow showers, night | 85, 86 |
| `19` | Thunderstorm | 95 |
| `20` | Thunderstorm with hail | 96, 99 |
| `21` | Windy | (from wind speed, not a code) |
| `22` | Unknown / no data | anything else |

Open: the exact code-to-file mapping (some codes, such as 3 split into
cloudy and overcast, depend on extra data like cloud cover), and whether a
pack may leave optional icons out (night variants falling back to day).

## Mock-ups (2026-10-17)

The Today screen with the default pack, VClouds' icons. Credits and licences:
[mockups/README.md](mockups/README.md).

<table>
<tr>
<td><img src="mockups/today-clear.jpg" width="320" alt="Today screen, clear sky"></td>
<td><img src="mockups/today-heavy-rain.jpg" width="320" alt="Today screen, heavy rain"></td>
</tr>
<tr>
<td><img src="mockups/today-night-clear.jpg" width="320" alt="Today screen, clear night"></td>
<td><img src="mockups/today-thunderstorm.jpg" width="320" alt="Today screen, thunderstorm"></td>
</tr>
</table>

<img src="mockups/vclouds-icons.jpg" width="720" alt="The 22 VClouds icons the Today screen uses, at their own size, 96 px and 48 px">

The five optional packs (made by hand), six icons each:

<img src="mockups/optional-packs.jpg" width="720" alt="The five optional icon packs: Golden Hour, Frosted, Noir, Aurora and Chrome, six icons each">

What the mock-ups showed: the icons keep real transparency and clean edges on
any wallpaper, and the sun, clouds and moon stay recognizable at 48 px; the fog
and clear-night icons (07, 02) are the faintest on a bright wallpaper.

## The live weather rests (R659, 2026-12-27)

In Full motion the sky slows from 50 s after the last touch or button to a
stand at 55 s, and starts again over 1.2 s at the next one. It has a time of its
own that runs slower and slower at the full 30 steps a second, so nothing jumps
and nothing stutters: the rain goes on from the very drop it stood at, and a
storm never stands lit by a flash. At rest nothing is drawn and nothing asks the
loop to wake (`shell/core/src/skyrest.rs`; the shell's test
`the_sky_rests_after_a_minute_and_goes_on_from_where_it_stood`). How it looks on
the X51v is not seen yet.

## The large clouds (R1274, picked 2026-12-28)

Seven clouds, each also mirrored: fourteen shapes. `tools/shell-assets/sky_cloud_3d.py
bake` lights them in 3D on the PC and writes two masks a cloud, its cover and
the light on it (`shell/core/src/sky-large.alpha`); the 2D engine blends the
first in the shade's color and the second in the light's, so the billows and
the dark underside cost it two blends and no computing. The undersides are
deepened on purpose (the bottom third keeps 38% of its light): that is what makes
a cloud look solid.

- **How many:** one under 30% cloud cover, two under 80%, else three.
- **No repeats to see:** they come in an order in which no two shapes follow
  each other twice in a round of 42. Height, mirror, thickness and speed differ
  from one to the next. A cloud never changes while it drifts.
- **The words:** clouds behind the small words are thinner than those above.
- **A storm** lights a whole cloud from within, its underside too, for 0.14 s
  every 5.2 s.
- **The card's sides:** a cloud, large or small, thins over the last 24 pixels
  there, pixel by pixel, and none ends in a straight line. Those pixels are a
  small picture of their own (`Cmd::Cover`, four bits a pixel, 24 x 54, 648
  bytes; six at most, 3.9 KB), painted as the cloud moves, so the 2D engine
  keeps no glyph at another strength (strips of the glyph itself took 27 font
  and strength pairs, where the glyph memory's test allows 16).
- **Cost of a step** (the frame price model over six minutes of drifting, cover
  90, no rain; not measured on the X51v): large, light look 4.6 ms in the
  middle and 5.5 at most, dark 4.7 and 6.0, the same with the thinned sides as
  without. The model leaves out the processor's painting of the strips. A step
  has 33 ms.
- **Off or small:** Weather > Settings > Living sky has Large, Small (the first
  clouds) and Off. Settings kept from before read as Large.
- **Left alone** (R659): the row under it, Sky left alone, has Stops (as it
  comes: from 50 s after the last touch it slows to a stand) and Moves (it goes
  on while Today is on the screen). On the battery the standby clock comes up
  over either after its minute, and nothing of the sky moves under it. Settings
  kept from before read as Stops, and an older image leaves the choice unread.
- **Motion and rest** are the sky's own, unchanged (above).
