# Design mock-ups: the Today screen

Design mock-ups of the Today screen with the default weather icons (VClouds').
They are pictures, made from an HTML layout and rendered at 2x (the screen is
480 x 640). All sample data (temperatures in degrees Fahrenheit, wind in mph,
the city, the calendar) is made up. They are not screenshots: the shell is
still in design.

| Image | What it shows |
|---|---|
| `hl-files-steps.png`, `hl-files-short.png`, `hl-controls-doomgles.png`, `hl-controls-strafe.png` (each also `-dark`) | Half-Life (2026-11-15), drawn by the device's own shell and 2D renderer code (`RP_PREVIEW_ONLY=hl- cargo xtask ui-preview`, `xtask/src/hl_mockups.rs`): the pop-up when its icon is opened with no game files on the card (as three steps, or short), and the default controls in landscape (as DoomGLES, or the D-pad stepping sideways); the pick was the steps and the DoomGLES layout, 2026-11-15; the pop-up names `Ports > valve` since the ruling the same day ([../half-life-readiness.md](../half-life-readiness.md)) |
| `app-switch-2.webp` | 2026-12-26, the pick for the open apps with the directions: up and down through them, left or right closes (docs/design/multitasking.md) |
| `app-switch-sheet.png`, `app-switch.webp` | 2026-12-26, for the pick: a quicker way to the open apps (swipe up from the bottom bar, Home held, both, or as it is) and what a quick flick does, both looks; the second moves. The pages are the OS's own (`cargo xtask ui-preview`), moved by a PC script with the switcher's own sizes and spring; not built ([../multitasking.md](../multitasking.md), "A quicker way in") |
| `letters-16-shades.png` | R1128 (2026-12-25, for approval): Today with its letters kept in 256 shades and in 16, both looks, and three times larger, drawn on the PC by the OS's own renderer |
| `accents-typing.png` | R1128 (2026-12-25; the pick was A): typing an accent on the on-screen keyboard three ways, both looks (A a pop-up over the held key, B the number row turns into the accents, C the top strip offers them), drawn on the device's own Contacts page (`RP_PREVIEW_ONLY=r1124 cargo xtask ui-preview`) |
| `keyboard-sizes.png` | R1128 (2026-12-25): the on-screen keyboard as built, its three sizes doing each thing they do, drawn by the OS's own shell over a new person's form (`RP_PREVIEW_ONLY=r1124-keys cargo xtask ui-preview`) |
| `keyboard-again.png` | R1128 (2026-12-25; the pick was B, then asked for all three as sizes): the on-screen keyboard designed again without the empty strip, three ways, with the accents' pop-up the user picked (A of `accents-typing.png`), drawn on the real Contacts page by the kit's glass keys; its drawing code went once they were built |
| `film/film-page.jpg`, `film/film-full.jpg` | R1111 (2026-12-25, for the pick): the video player's page four ways in both looks (A Theater, B Edge to edge, C Shelf, D Film strip) and its full screen, held turned, three ways, drawn by the device's own kit and Music's own keys (`RP_PREVIEW_ONLY=film- cargo xtask ui-preview`, `xtask/src/music_mockups/film.rs` says the rule-0 survey; the sheets by `tools/mockups/film_sheet.py`). The films are made up and drawn in code |
| `themes-montage.jpg` | Six screens over six wallpapers (the picture on the front page) |
| `today-clear.jpg` | Clear sky |
| `r860/retropane-startup.webp`, `r860/retropane-shutdown.webp` | Startup and shutdown (R860, the picks, 2026-12-25), moving; on the front page. Drawn on the PC, not in the OS yet |
| `today-heavy-rain.jpg` | Heavy rain, a black-and-white wallpaper |
| `today-night-clear.jpg` | Clear night |
| `today-thunderstorm.jpg` | Thunderstorm |
| `vclouds-icons.jpg` | The 22 icons the Today screen uses, each at its own size, at 96 px and at 48 px |
| `weather-sheet.jpg` | The Weather proposal (2026-10-30): the approved Modern home, the app's seven screens, the Classic desktop and app on one sheet ([../weather-flows.md](../weather-flows.md)) |
| `weather-app-*.jpg`, `weather-classic-*.jpg` | Each of those screens at 2x, with its caption |
| `weather-wmlens-sheet.jpg`, `weather-wmlens-*.jpg` | For comparison: Weather drawn as a Windows Mobile 5 program in the retro-modern look (Now, Hourly, 10 Day, Radar, the Menu open); not the chosen design |
| `weather-mix-sheet.jpg`, `weather-mix-*.jpg` | The mix the request was for: WM's frame with the buttons at the bottom around the modern content; radar on three base maps drawn from Natural Earth (public domain) and open elevation tiles (Night, Ink, Relief) |
| `weather-light-dark-sheet.jpg`, `weather-light-*.jpg` | Light and dark mode (2026-10-30): the mix's Now, Hourly, 10 Day, Radar and Menu in both; radar on Night (dark) and Ink (light) |
| `classic-desktop-sheet.jpg`, `classic-desktop-*.jpg` | The Classic desktop (2026-10-30): the weather widget over editable XP/Vista-style desktop icons; an icon's menu, moving an icon, the desktop's menu. Icons are mock-up placeholders |
| `weather-app-preview.jpg`, `weather-motion-open.gif`, `-hourly.gif`, `-10day.gif` | The Weather app as built (2026-10-30), drawn by the device's own shell and 2D renderer code (`cargo xtask ui-preview`): Today, Now, Hourly, 10 Day; the GIFs are the entrance animations' real frames, 30 ms apart |
| `icon-drafts-128.jpg`, `icon-drafts-desktop.jpg`, `icon-drafts-small.jpg` | Claude's icon drafts in the Crystal / Vista glass style (the question was, 2026-10-30): twelve icons large, on the Classic desktop, and small on light |
| `icon-drafts-programs.jpg`, `-programs-alt.jpg`, `-programs-new.jpg`, `-settings-redo.jpg`, `-themes-new.jpg`, `-flash.jpg`, `-packs.jpg`, `-device.jpg`, `-folders.jpg`, `-files.jpg`, `-settings.jpg`, `-status.jpg` | The rest of the set, one sheet per group (icon-brief.md "The full set"): 128 px on a wallpaper, 64 and 32 px on light; the status sheet adds real-size status bars; programs-alt and programs-new hold six other takes on Programs (the folder was picked); settings-redo has new takes on Themes & desktop and Storage (card and bar picked), themes-new a second Themes round (wallpaper swap picked); flash shows the flash-storage chip in Juanje's style beside the cards, and RAM; packs has three takes on Packs with real jigsaw pieces; device has three Start-mark candidates (R127) |
| `optional-packs.jpg` | The five optional icon packs (not on the front page): six of the 22 icons each |
| `classic/r180-sheet.jpg` | R180 (2026-11-30, for votes C1-C10 of [../classic-desktop.md](../classic-desktop.md)): the Classic desktop drawn by the X51v's own renderer code on its own wallpaper (`RP_PREVIEW_ONLY=classic- cargo xtask ui-preview`, `xtask/src/classic_mockups.rs`; the sheet by `tools/mockups/classic_sheet.py`): bars B1-B3 in both looks, the switch in Settings, Start menus S1-S3, widgets W2 and W3, an icon's menu, moving with the grid, the desktop's menu. `classic/icon-atlas.png`: the stand-in icon set at 64/48/32/24 px (`tools/mockups/classic_icon_atlas.py`) |
| `r476-day-page-sheet.png` | R476 (2026-12-09, for the pick): a day's own page in Weather, three ways, in both looks, drawn by the device's own kit and Weather's pictures (`RP_PREVIEW_ONLY=r476 cargo xtask ui-preview`, `xtask/src/day_mockups.rs` says the rule-0 survey; the sheet by `tools/looks/r476_sheet.py`): A a strip of days over the day and its hours as one graph, B the hours as eight three-hourly tiles with rain, wind and UV as stats, C no new screen, the day's row opening in place in 10 Day. Every way by the D-pad (left and right a day) and the stylus |
| `r401-r404-sheet.jpg` | Question 7 (2026-11-30, the apps kit's unfollowable steps, R400): R401 and R404 as built (R412's three-dot menu reaches Calendars from Today, and says what Contacts' dots hold); R402's REPEAT row, its sheet of patterns and the add line's hint naming "every"; R403's Import on Notes' home, as a new note. Drawn by the apps' own code with each concept part drawn over by the kit (`cargo xtask ui-preview`, `RP_PREVIEW_ONLY=r40`; `xtask/src/pim_mockups.rs` says the rule-0 survey) |

The look is the smoked-glass design in [../ui.md](../ui.md); the weather
plan is in [../weather.md](../weather.md).

## Credits and licences

- **Weather icons: VClouds** ([deviantart.com/vclouds](https://www.deviantart.com/vclouds)),
  used with the permission and under the terms
  ([assets/weather/vclouds](../../../assets/weather/vclouds/README.md)). The mock-ups show
  them at their own size (175 x 120), never stretched.
- **Wallpapers** (public domain, cropped to 3:4; Wikimedia Commons files; the full
  list of approved wallpapers and their provenance is in [../ui.md](../ui.md)):
  Two Medicine Lake Reflections (GlacierNPS, National Park Service);
  Crooked River and Chimney Rock at Sunset (Bureau of Land Management Oregon and Washington);
  McDonald Lake, Glacier National Park 19 (Ansel Adams, National Park Service mural project, National Archives);
  Aurora over the boreal forest (NPS Photo / Tim Rains);
  San Rafael Swell and Canyon, Wedgepanel (BLMUtah);
  Morning Reflections at Lake McDonald (GlacierNPS, National Park Service).
  The sunset over black trees, the default wallpaper and the one on the front
  page's screens: Bureau of Land Management (My Public Lands), 2015.
- **Optional icon packs (`optional-packs.jpg`):** Golden Hour, Frosted, Noir, Aurora
  and Chrome, made by the project owner, who holds the right to distribute them
  (confirmed 2026-10-17). The licence they will ship under is the to choose; the
  suggestion is CC BY 4.0 (free to use and share with credit to the user), kept in
  the packs' own folder like VClouds'. Design mock-up only for now
  ([../weather.md](../weather.md)).
- **Typeface:** Didact Gothic, SIL Open Font License 1.1.
- **Glass panels, buttons and small line icons:** original to RetroPane.
