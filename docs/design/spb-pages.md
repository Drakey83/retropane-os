# SPB's pages and design language, and the Games page (2026-12-04)

The owner, 2026-12-04: "research how SPB pages are laid out and its design
language, and I want there to be a game page started to store the game Icon
for HL like how the mobile shell would have. I also want you to start
building out the looks and functionality of both modern and classic view.
make sure we are utilizing rule 0".

The study of SPB's 3.5 demo video (2026-10-19) is in [ui.md](ui.md) "SPB
Mobile Shell's philosophy". This page adds what SPB's manuals and reviews
say about how the pages are laid out, then designs the Games page from it.
Findings only (docs/CLEANROOM.md): no SPB artwork, layout or name is
copied.

## How SPB Mobile Shell laid out its pages (findings)

Sources: Windows Central's reviews of SPB Mobile Shell 3.0 and 3.5,
Mobility Digest's 3.5 review, the XDA thread on 3.5, TechCredo; for the
later Android Shell 3D, Android Authority and Engadget.

- **Two home layouts, switched by an up or down swipe.** *Professional*:
  one screen, a snapshot of the day (the date and time, the weather,
  messages, the calendar). *Lifestyle*: a main page with side pages
  swiped left and right (three by default, up to five in 3.5), each
  holding widgets. The background picture pans a little with each page
  (parallax), so the pages read as one wide wall.
- **Widgets** in three sizes (small, medium, big) and three styles
  (simple, professional, text): a clock, the weather, the connection
  manager, the phone profile, mail / SMS / missed calls, tasks, the
  calendar, contacts as photo widgets, program shortcuts, social status,
  search. *Edit layout*: drag and drop, resize, change the skin, a trash
  can to remove.
- **The bottom bar**: two big buttons, Launcher and Contacts, between the
  Windows Mobile softkeys; a Menu tab at the bottom right (a pop-up
  window of icons, not a list) and the Carousel tab at the bottom left.
- **The carousel**: every page (the home pages, Launcher, Contacts,
  Weather, Agenda, the phone profile, the time, the contact carousel) on a
  3D ring turned by the finger; a tap brings one to full screen. A flat
  tile view instead, and tilting with the G-sensor, were options. 3.5 added
  3D message views (a message a 3D page).
- **The launcher**: either favourites plus the recently used, or **folders
  by category**: Internet, Tools, Programs... These were Windows Mobile's
  own Start Menu groups, so **Games was a folder**, as WM5's
  `\Windows\Start Menu\Programs\Games` was. It scrolled up and down, three
  big icons across. (SPB Shell 3D on Android named such folders itself,
  "Games" among them.)
- **The design language**: black or dark glass behind bright content;
  big targets for the finger; sheets that slide over a dimmed screen; a
  title bar on each page; Windows Mobile's own title bar and softkeys kept;
  motion that moves whole pages (the turn, the pull-back and zoom), never
  small things for show.

## What RetroPane has already (ruled and built)

- **Modern** (the default): the weather-led Today screen with its quick
  buttons (Note, Record, Reader, Media, **Games**: "Not yet" today), the
  Weather app's four pages swiped left and right (Now, Hourly, 10 Day,
  Radar), the Start menu; the carousel designed (ui.md, item 6) and on
  the step list (ROADMAP O8, R491).
- **Classic** (C1-C10 voted 2026-12-04): the free icon desktop, Half-Life
  one of its icons, WM5's Start menu with a find line; its "Games" icon
  drawn in the icon set but unused; Start → Programs "Not yet".
- **One app frame** (R469): the large title band with a live line and the
  three dots, content in grouped glass cards, views as foot tabs; every
  screen by D-pad and stylus; the frame is the same under either desktop.
- **Half-Life's icon** cut from the game's own `game.ico` on the card at
  24, 32 and 48 px (`shell/today/src/gameicon.rs`); none of Valve's art in
  the repository.

## Rule 0 for the Games page

| Who | How games were kept | What it lacked |
|---|---|---|
| Windows Mobile 5 | The Games folder in Start → Programs: icons and names, nothing else (Solitaire, Bubble Breaker) | No facts, no last played; a folder like any other |
| SPB Mobile Shell 3 | The launcher's Games category (WM's folder shown bigger); a game could be a carousel page's shortcut | Still only icons; nothing about the game |
| Android | Auto-made "Games" folders; Google Play Games' library (last played, achievements) | Needs an account and the network for most of it |
| iOS | The App Library's Games group; Game Center | Icons only on the device; the rest is an online service |
| Steam Deck / Big Picture | A library of large cover art, last played first, play time, a big Play button, the game's own page | Art and data from Steam's servers; a 1280 x 800 screen and a fast GPU |

**Ours.** The Games page is one page of the app frame, the same under both
desktops:

- **The band**: "Games", its live line from the device itself ("Half-Life ·
  played today · 27.1 fps last time"), the three dots (Controls, the Ports
  folder, About).
- **Each game a glass card**: its own icon from its own files (never art
  of ours or downloaded), its name, and the facts the X51v measures with
  no service at all: when it was last played, the time played, its
  average fps last time (the owner's FPS rule), the space its files take,
  and whether its files are on the card.
- **One way to play**: a tap on the card or its Play key, or the D-pad onto
  it and Enter (up and down between cards; the dots by the menu key). Tap
  and hold: the game's menu (Controls, Play from the menu, the files'
  folder).
- **A game whose files are missing still shows** (the draw-everything
  rule): its card says "Its files aren't on the card: Ports\valve" instead
  of vanishing, so the user knows what to copy.
- **Where it opens**: Modern's **Games** quick button (no longer "Not
  yet"), and later its own page on the carousel's ring (O8); Classic's
  **Games** folder icon on the desktop and Start → Programs → Games, as
  WM5 had it.

**Why ours wins:** Windows Mobile and SPB showed icons; Steam showed facts
from a server. Ours shows the facts the device measured itself (fps, time,
space), offline, with the game's own icon, at stylus and D-pad scale, and
never hides a game whose files are missing.

**What would overturn it:** more than a handful of ports with long names
(then a grid like SPB's launcher wins on space; G2 is that look), or the
owner preferring the folder's plainness in Classic (then Classic's Games is
a WM folder window and Modern keeps the cards).

## The looks for the owner's pick (mock-ups)

Drawn by the image's own renderer code (`cargo xtask ui-preview`,
`RP_PREVIEW_ONLY=games-`), each in the light and dark looks, Half-Life's
icon shown by the stand-in Games icon (Valve's never goes into the
repository; on the X51v it is the game's own). The sheet:
`docs/design/mockups/games/games-sheet.jpg`.

- **G1 Cards**: a glass card per game, its icon at 64 px, name, the facts,
  a Play key (Steam's page made small).
- **G2 Grid**: SPB's launcher: big icons three across with names, the facts
  of the one in focus in a strip at the foot.
- **G3 Hero**: the last played game large at the top with Play and its
  facts, the others as rows of a grouped card below.
- **Classic**: the chosen look in Classic's bars, opened from the Games
  folder icon.

## The carousel's looks for the owner's pick (O8, R491)

Drawn the same way (`RP_PREVIEW_ONLY=carousel-`): each page one quad on
a six-sided drum in perspective, its floor reflection the quad mirrored
and faded, as the 2700G will draw it. Glass with names and icons stand for
the pages; on the X51v each is the page's own picture, kept as last drawn
(Today's pages already are). The sheet:
`docs/design/mockups/games/carousel-sheet.jpg`.

- **C1 Black stage**: SPB's near-black stage and glossy floor.
- **C2 Smoked**: the same drum over our own wallpaper, smoked, so the
  glass language and the owner's wallpaper stay.
- **C3 Turning**: mid-turn, the camera pulled back, every page small,
  the nearest lit.

Motion (not a look question, Claude's call, the owner's delegation
2026-11-30): the drum follows the finger 1:1 and settles on the nearest
page with the window's own ease; the D-pad's left and right turn a page a
press, with SPB's pull-back only for a turn of more than one page. **Rule
0:** SPB pulled back on every turn (1.5-2 s in its demo); Android's cube
follows the finger without one. Ours follows the finger (Android's
directness) and keeps SPB's pull-back where it helps: a long jump, where
seeing the ring tells the user where they are going.

## Steps (ROADMAP, under O8's SPB work)

- [ ] SPB-1. This page, and the mock-ups for the owner's pick.
- [ ] SPB-2. The Games page as a program of its own (`apps/games`, the app
  frame), its facts kept with the system's settings (last played, time,
  last fps from the runner's log line); Modern's Games button and
  Classic's Games icon and Start → Programs → Games opening it.
- [ ] SPB-3. Modern's carousel (O8): the views on the 3D ring.
- [ ] SPB-4. The launcher (SPB's, WM's Start → Programs): every program by
  category, three big icons across in Modern, WM's folder list in Classic.
