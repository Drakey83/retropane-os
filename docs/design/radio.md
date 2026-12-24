# Internet radio: the station in the hero, and finding one (R1013, R1014)

The owner, 2026-12-23, after kit os-slim's run:

- R1013: "iternet radio looks very ugly, i love the concept but we need to
  add it to the music hero (mock up like a generic internet radio alubum or
  use a channel album if one is provided)".
- R1014: "there needs to be a list that you can find stations without
  knowing the url, find out how other modern devices do it and design a
  similar concept".
- Both done before his next test ("i want those all done before i test
  again").

Mock-ups (drawn by the image's own 2D renderer code, both looks):
`docs/design/mockups/music/radio-hero.jpg` (H1, H2, H3) and
`radio-finder.jpg` (F1, F2, F3, the search). Source:
`xtask/src/music_mockups/radio.rs`; sheet: `tools/mockups/radio_sheet.py`.

## What others do (findings, not the answer)

| Who | Finding a station | The station playing |
|---|---|---|
| Windows Mobile 5 Media Player (the X51v's own) | Open URL: the address typed | the address as the title, no picture |
| RadioDroid, RadioScout, Internet Radio (Android, F-Droid) | the open radio-browser.info directory: popular, top voted, by genre (tags), country, language; a search | the station's favicon |
| Radio Garden | a globe of dots, one per city; spin and tap; search by station, city or country | the station's name and city |
| TuneIn, iHeart, Apple Music radio | curated rows, genres, local, search | the logo as the art, LIVE for the seek bar, the stream's song title |

## Ours, and why it beats them

- **The station is a record on his stage (N1, black glass).** Its logo
  makes the sleeve when the directory has one (H3); otherwise a made
  sleeve (H1 or H2, his pick) in the genre's colors. The record turns and
  the meters move from the decoder's bands, as for a song. The stream's
  `StreamTitle` is split at " - " into song and artist. LIVE takes the
  song number's place; the seek bar is lit whole; back and next step
  through his saved stations as they do through an album.
- **The directory:** radio-browser.info (CC0 data, no key, ~50,000 checked
  stations, mirrors). Measured 2026-12-23: 1.3 KB a station as JSON, 330
  bytes as CSV. **Direct first (the owner, 2026-12-23: "what if users
  never download legacysync?"):** the X51v asks the directory itself, over
  Wi-Fi or the dock's internet, as CSV with only the fields it uses and
  only what it plays (MP3, AAC, Ogg; no HLS, `hidebroken`): about 16 KB a
  page of 50, well under a second. LegacySync, when it is there, only adds
  each station's 64 px logo already converted for the 2700G; without it
  the station's own icon where the X51v can show it, else the made sleeve.
  (It was planned the other way, the PC first and the X51v's own ask only
  away from home: a few KB saved made the radio need the PC, R1020.)
  **Kept on the card (the owner, 2026-12-23: "offload the list to sd or
  cf card"):** the directory's playable stations fetched in the
  background into one compact file on the card the OS is installed on
  (about 100 bytes a station: 20,000 is ~2 MB), by genre and by place,
  refreshed about once a day on Wi-Fi or the dock; the dial's pages, jumps
  and turns read from it in milliseconds, browsing works with no
  connection, and each logo is kept in it once first shown. The phone apps above
  download the full JSON and every favicon on the device.
- **Three ways to browse it, for his pick:** F1 lists (Saved, Popular,
  Genres, Places: what the Android apps do), F2 a genre as sleeves on
  glass (Music's album flow), F3 a single tuner dial with every station a
  tick and genres along it, turned by a drag or the D-pad. F3 is our
  answer to Radio Garden's globe: discovery by moving through space,
  on a 480 x 640 screen with a D-pad. The search is the same in all three:
  name, genre and place at once, the most played first.

## International

Stations from every country; Places lists countries by station count.
Names and titles stay in their own script (UTF-8), and the stream's title
is no longer cut to ASCII. A font for other scripts is its own line
(R1019): until it lands, a missing glyph is left out, as in song titles.

## Open

- His pick, 2026-12-23: **H3 + F3**, built the same day (R1013, R1014):
  the build's screens are the previews `music-radio-tuner` and
  `music-radio-live`. The dial's page holds the Music app's own title
  band over it (every page of the app has it); the search key is
  the library's looking glass.
- R1033 (the owner after today-0243: "completely rebuild the dial"): the
  dial as F3 draws it and as F3 suggests it acts. The whole scale is lit
  (a station read or not is on the scale; nothing read yet, it is dim), a
  tall tick every tenth station and where a genre or a place begins, their
  names along the top across the whole dial: LegacySync sends where each
  group begins near the page as `G<tab>index<tab>name` lines after the
  stations (12 at most, the group the reach opens in from its start), so
  the names reach past the page's own 50 rows. The card under it is F3's
  (a 112 px sleeve, + SAVE 110 x 36), either side's rows 52 px, scrolled to
  with the more-below cue where the title band leaves no room. A tap on the
  scale tunes the tick tapped (on the needle, at once), a drag turns it a
  station a tick, the D-pad's left and right a station a press, Enter the
  station under the needle.
- Away from the PC the directory itself: R1020.
- R1012's fix (a gateway's 502 waited out, 36239442) is proven on the PC
  only.
