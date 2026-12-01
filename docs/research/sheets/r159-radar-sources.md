# R159: radar sources, our options (sheet for the owner, 2026-11-30)

The owner, 2026-10-31: "is this the best radar we can find? We need to
discuss our options for radars". This sheet is for that talk: it decides
nothing. The map side (looks, zooms, labels) is already decided
(design/radar-maps.md, M1-M6, adopted 2026-11-04); this is the rain
layered over it.

## How the radar reaches the X51v today

The dock relay on the PC (`tools/maps/RpRain.cs`) fetches RainViewer's
nine tiles for the view, stitches and crops them, and sends one compact
frame (RPRN: a palette and runs) per time step; the device decodes no PNG
and parses the frame as hostile input (`rp_weather::rprn`). **So the
device's cost hardly depends on the source**: any source the PC can read
becomes the same RPRN frame. What a source changes is the picture (how
sharp the rain is at zooms 8-9), how fresh it is, how far back and ahead
it goes, where in the world it works, and whether we may ship it.

## The sources

Facts checked 2026-11-30 on each provider's own pages unless marked
**(unconfirmed)**. Cost per frame on the device: the same for every row
(one RPRN frame of the 480 x 462 view, a few KB; decode in milliseconds),
so it is not repeated in the table.

| Source | Where | Rain grid | New frame | Past / ahead | How we'd read it | Terms |
|---|---|---|---|---|---|---|
| **RainViewer** (now) | the world (where it has radars) | tiles to zoom 7 for free users per our 2026-11-04 check (a 2026 RainViewer page says zoom 10 for some endpoints: **(unconfirmed which)**) | 10 min | 2 h past; **no forecast** (its nowcast frames ended 2026-01-01, its transition page) | PNG tiles, no key | free for personal, educational and small-scale use; attribution; one colour scheme left since 2026-01-01 |
| **NOAA MRMS** (Multi-Radar Multi-Sensor: every US NEXRAD and Canadian radar merged, quality-controlled) | the 48 states (Alaska, Hawaii, Puerto Rico separately) | ~1 km | 2 min | as far back as kept; no forecast | raw GRIB2 files on NOAA's open data buckets: **the PC draws our own frames** at any zoom, in our own colours | US government work: public domain |
| **Iowa Environmental Mesonet** (NEXRAD composite, N0Q) | the 48 states | ~1 km (0.005 deg) | 5 min | timestamped layers, years of archive | ready PNG tiles by time (`ridge::USCOMP-N0Q-<UTC>`), no key | NOAA's data, IEM's service; no terms page found: **ask IEM before shipping (unconfirmed)** |
| **Environment Canada GeoMet** | Canada and the northern US (its North American composite) | 1 km | 6 min | 3 h past | WMS images by time | free under ECCC's end-user licence, attribution |
| **DWD** (Germany, RADOLAN / RV) | Germany and its borders | 1 km | 5 min | past, **and a 2 h forecast** (RV) | files on opendata.dwd.de; a GeoServer (WMS) layer | free, no registration, DWD's terms (attribution) |
| **Others** (UK Met Office, Australia's BoM, Japan's JMA, Europe's OPERA composite) | their countries | 1-2 km | 5-15 min | varies | varies | mostly a key, a fee or terms that forbid redistribution: each checked before any use **(unconfirmed)** |

## Ways to combine them

- **A. RainViewer only (as now).** Works anywhere, one code path. Blurry
  at zooms 8-9 (zoom 7 enlarged), 10-minute steps, no forecast, and a
  provider that has already cut its free API once (2026-01-01).
- **B. The best open national source where there is one, RainViewer
  everywhere else** (recommended to discuss). In the US the PC reads
  **MRMS** itself (public domain, sharp at 8-9, every 2 minutes, nothing
  to ask permission for, no tile service to depend on); Canada GeoMet,
  Germany DWD, and more countries added as their terms are checked;
  RainViewer fills the rest of the world (the international rule). The
  device sees the same RPRN frame from all of them, with the source named
  in the corner.
- **C. B plus our own nowcast** (radar-maps.md M6 b): the last frames'
  motion measured and the rain carried forward an hour, labelled
  "estimate", for the timeline's "+1 h" in every country (DWD's own
  forecast where it exists). Dark Sky did this; with 2-minute MRMS frames
  the motion is well measured.

## Rule 0: why B beats what others do

- **Windows Mobile 5:** no radar; third-party apps showed one station's
  GIF. **Phones and websites** mostly buy one global tile service
  (RainViewer, Tomorrow.io, others) and show its picture as it comes.
- **Ours (B):** the PC turns the best public data for each country into
  our own frames, at the X51v's own pixels and in our own colours, so the
  US gets the sharpest radar there is (the National Weather Service's
  own merged product) for nothing and with no terms to break, and no
  single company's API change can take the radar away. The device's
  work doesn't grow.
- **Cost of B:** a GRIB2 reader in the PC relay (C#, the PC's side: not
  on the device) and one reader per further country; the attribution
  line per source; checking each country's terms.

## What the owner decides

1. A, B or C (recommended: **B now, C after it**, which fills the
   timeline's "+1 h" the map design left empty).
2. Whether to write to IEM and RainViewer to confirm shipping terms
   (needed before the OS ships to anyone else; not for our own runs).
3. Which countries after the US and Canada (Germany has the open data
   ready).
