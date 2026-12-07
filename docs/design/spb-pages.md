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
- **The carousel**: every page on a 3D ring; how it worked, measured
  frame by frame, is in "How SPB's carousel worked" below.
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

**What would overturn it:** the owner preferring plain folders with no
facts (then the Continue card goes and the folder stays); the research
below moved the cards into SPB's smart folder (S1, S2), and Classic is
WM's folder window (S3).

## The owner's rulings for the carousel (2026-12-04)

- **How it works: swipe and overview** (the owner's pick on the card,
  "Swipe + overview"): a swipe left or right on a page turns the ring to
  the next page, seen turning in 3D, and lands flat on it; the carousel
  button lifts the camera to the whole ring on the black stage, a drag
  spins it, a tap swoops into a page.
- **The ring's eight pages, in order** (the owner: "1 Today 2 Games 3
  application 4 music 5 videos 6 pictures 7 time/calendar 8 misc.? unless
  you can think of better options for the last 2?"; Claude offered Agenda
  and System, the owner picked "Agenda + System"):
  1. **Today** (built).
  2. **Games** (SPB-2; mock-ups S1-S3 below).
  3. **Applications**: every program (SPB-4, the launcher).
  4. **Music**, 5. **Videos**, 6. **Pictures**: the card's media.
  7. **Agenda**: the clock, today's events and tasks due on one page.
  8. **System**: Wi-Fi, Bluetooth, brightness, volume, battery, card
     space, the Classic / Modern switch.
- This replaces the mock-up's ring (Today, Weather's four pages, Calendar,
  Tasks, Games): Weather stays an app with its own page swipe; the
  carousel goes into the happy path's kit once every page is built (the
  owner: "build this into the happy path test ... but everything needs to
  be built first").

## SPB Mobile Shell's design language and functions (studied 2026-12-04)

The owner, 2026-12-04, after the first redraw looked "VERY basic": "research
SPB mobile shells design language, borrow from that, and make it look even
cooler, big xp/visa/areo/glass inspiration!!!" and "dont just borrow from
the design language but also the functionality". Studied from Mobile Shell
3.0/3.5's own screens (Brighthub's panel overview, generation-nt's 3.5
carousel, eprice.com.hk's 3.0 shots, Windows Central's review shots,
Gunther Willemsen's Clockworks widget) and Shell 3D's (Android Authority's
2012 review, the owner's five shots).

**The look (what makes it SPB):**

- **Panels are objects**, not flat screens: each page in a thick
  brushed-silver bezel, a metal name strip across its top with the name
  centred in white ("Lifestyle Home", "Professional Home", "Launcher"),
  chrome corner keys (a back triangle, the keyboard) and a glossy grey
  bar at the foot with icon-and-word buttons (Launcher, Contacts).
- **The hero is a big physical clock**: an LCD flip clock in glossy
  dark-blue tiles split by a hinge line ("20:21"), the date above and the
  next alarm under it; or a large glass analog clock in a chrome ring
  (the Clockworks skeleton clock with gold gears).
- **Status as 3D objects with their values**: a battery cell (100%), a
  sun-and-cloud with 19°, Wi-Fi, the speaker; mail and SMS tiles with
  counters, a red badge when something is new.
- **Two moods**: Lifestyle, a photo sky behind glossy icons; Professional,
  dark with a gold tint, a big clock, a month grid and the next
  appointments.
- **Shell 3D's panels**: dark glass slabs with a metal header, the page's
  colour glowing up from the bottom edge and down the sides (green,
  purple, teal, yellow), widgets standing in them (a 3D globe with world
  clocks over it, sticky notes on cork, a photo stack fanned in
  perspective), the panels see-through, a mirror floor, a chrome capsule
  for the carousel.

**The functions (what SPB let you do):**

1. **Widgets you place**: "Choose Widget" (Shortcut, Contact, Analog
   Clock, Digital Clock, Tasks, Picture...), dragged where you want them
   in an edit mode; pages added, removed, renamed, reordered.
2. **Live tiles**: unread mail and messages counted on their tiles, the
   badge red when new; the next appointment and the next alarm shown
   where the clock is.
3. **Status you tap**: battery opens power, Wi-Fi and Bluetooth toggle,
   the speaker mutes, the clock opens alarms.
4. **The launcher**: Favorites at the top, Recently used under them, then
   every program; big icons for the finger.
5. **People first**: favourite contacts as a grid of photos, a contacts
   carousel, the call log.
6. **Weather**: the widget with four days, a full-screen animated view
   of the current conditions on a tap.
7. **The carousel and the flat view**: every page as a panel to spin
   through, or all of them flat in a grid to pick from.
8. **The task manager**: running programs listed and closed from the
   shell.

**Ours, from that base (rule 0: borrow the winner, beat it on the X51v):**

- **Aero glass instead of SPB's grey chrome**: every panel and widget in
  smoked glass over the wallpaper blurred once (the blur made when the
  wallpaper changes, so the glass costs one texture, not a filter a
  frame), a diagonal specular sheen, a light inner edge and a dark outer
  one, a soft shadow under; Vista's colourisation: each page's colour
  tints its glass frame and glows from its foot as Shell 3D's did.
- **XP Luna's gel and Vista's orb**: the carousel button a glass orb (the
  Vista Start orb's sphere and highlight, in our blue), keys as gel
  capsules, the focused thing in our blue glow.
- **Bigger, flashier heroes**: the flip clock in glass tiles with a
  reflection under them and the hinge's shadow, the seconds as a thin
  light running round its frame; weather as a 3D glyph standing out of
  its glass; a light sweep across the chrome when a page lands.
- **SPB's functions, all of them**, on the X51v's own facts: widgets
  placed in an edit mode (D-pad and stylus), live counts from our own
  stores, status tiles that toggle the real hardware, the launcher's
  Favorites and Recently used counted on the device, the flat grid, the
  task manager over our program slots.
- **Why ours wins**: SPB's sense of objects and depth, Aero's glass and
  glow, at the frame rate SPB never had (CR4: 50-90 fps), every widget
  live from the device's own data with nothing to install.

## The look, second pass: realistic Aero in SPB's layout (2026-12-04)

The owner, on the first pass: "VERY basic", then "not so cartoony and not
so colorful, hints of color is ok", and the aim: "chrome glass sleek
modern retro, realism Areo", "window vista styler". The redraw
(`tools/mockups/spb_aero.py` for the eight pages, `tools/mockups/carousel_ring.py`
for the ring; sheets in `docs/design/mockups/ring/` locally) keeps SPB's
layout and functions above and dresses them as Vista's window glass:

- **Panels:** the wallpaper blurred once (one texture, made when it
  changes) seen through smoked glass; Vista's soft diagonal light streaks;
  a bright band along the top edge; a thin chrome rim lit at top and
  bottom; a black outer line and a faint inner light line; a soft shadow.
- **Keys:** Vista taskbar-style black gloss: near-black, the upper half
  lit, the page's colour only as a faint glow from the key's foot.
- **Colour as a hint:** page colours mixed toward their grey and used only
  as a thin line on a panel's foot, the ring panels' header line and the
  gauges' arcs; the wallpaper partly desaturated; the blue focus glow
  stays (ui.md's selection).
- **Ring panels:** a brushed-metal header with the page's name pressed in
  and a thin colour line under it, a chrome rim, the colour faint at the
  foot; the dock's carousel key is a Vista-style glass orb.
- **How the X51v draws it:** blurred backing and streaks are pictures made
  once (2D engine blends at draw time, ARGB4444 or pre-blended RGB565 as
  CR4 did for the floor); chrome rims and gloss keys are small nine-slice
  pictures; cover flow, the photo stack and reflections are 3D-core quads
  (`Paint::Projected`, proven by CR1-CR4). Nothing per-frame beyond what
  the pages already draw.

## The owner's reference shots of SPB Shell 3D (2026-12-04)

The owner sent five shots of SPB Shell 3D (its level view on three
phones, an overview on black, an elevated overview); what they show
that the first mock-ups and the probe lacked, each to be drawn into the
carousel's next mock-ups for his eye before it is built:

1. **Each page is a glass panel with its name on a tab above it**
   ("Home", "Weather", "Calendar", "Game", "Main"), and **each page has
   its own colour on its frame and glow** (green, red, purple, yellow,
   teal). Ours: each page's tint (the app tints) on its frame and tab.
2. **The panels are see-through**: the pages behind show through them,
   the far ones from behind with their names mirrored. A blended layer
   costs where it covers (CR3), so this is measured (CR5) and its cost
   won back by rule 0, never by dropping the look.
3. **A mirror floor**: the reflections strong and clear.
4. **A dock under the ring**: the page dots with a home mark, then Back
   (left), the carousel button (middle) and the grid of pages (right,
   the flat view).
5. **The level view**: the front page flat and large under its name
   tab, its neighbours bending away in an arc, the back of the ring
   above and behind through the glass.

The black stage he picked stays (his fourth shot, "Main", is on black).

## How SPB's carousel worked (measured, 2026-12-04)

The owner, 2026-12-04: "you need to research it like I told you to and
rule 0 it to work on this hardware ... i said research it as in figure out
how it worked!" Sources: SPB's own demo video *SPB Shell 3D*
(youtube.com/watch?v=hVU84J1ShSQ, spbsoftware), stepped frame by frame
(25-32 s the carousel, 36-56 s the smart folders); the 3.5.3 carousel
videos on a Touch Pro 2 (f9bAfUL2F7Y) and an HD2 (8N0kJxOGuyo); the
owner's four screenshots; reviews by Pocketnow (SPB Mobile Shell 3.0),
Windows Central (the 3.0 update), GearDiary (2009), Engadget (Shell 3D,
2011), Mobile-Review (Shell 3D), FoneArena, Softpedia and ITC.ua (Shell 3D
needs OpenGL ES 2.0).

- **What is on the ring: the screens themselves.** Each face is a whole
  live page with its own title bar and colours (the Professional and
  Lifestyle homes, the launcher, SPB Menu, the call log, favourite
  contacts, the weather, the agenda...): up to 12 on Windows Mobile, 16
  panels in Shell 3D. Not icons, not cards: the real screen, small.
- **How it opens.** A button (3.0's carousel tab at the bottom left; Shell
  3D's bottom centre button, tapped or dragged up). The camera rises and
  pulls back in about 1 s (25 → 26 s in the video) to an **elevated view
  looking down on the ring**: the front pages low and large, the back ones
  higher and smaller, a glowing floor under them, black around.
- **How it turns.** A horizontal drag spins the ring under the finger;
  let go and it runs on with momentum, slows, and stops with a page in
  front. The D-pad (and a swipe on the home screen in 3.5) turned one face
  at a time.
- **How a page is chosen.** A tap on any page swoops the camera down and
  in until that page fills the screen (about 1 s, 30.5 → 32 s); the page
  is live from then on.
- **At rest in 3.5** (the owner's third shot): a level camera, the page
  full face, its neighbours turned at both edges on black.
- **Options:** a flat panel view instead of the ring; pages named,
  coloured, reordered and hidden; favourite contacts had a carousel of
  their own.
- **What the reviews faulted:** it stuttered on the phones of the day,
  and the 1 s camera moves felt slow once learned; Shell 3D needed a GLES
  2.0 GPU.

## Rule 0 for the carousel on the X51v

| Who | How | What it lacked |
|---|---|---|
| SPB Mobile Shell 3.x (WM) | The ring of live pages, an elevated overview, drag with momentum, tap to swoop in | Stutter on 2009 phones; 1 s camera moves every time |
| SPB Shell 3D (Android) | The same in GLES 2.0, 16 panels, the flat panel view as an option | Needed a newer GPU; still slow moves |
| Android home / iOS | Flat pages swiped 1:1; an overview of thumbnails (the task switcher) | No sense of a place: a strip, not a ring |
| The textbook 3D way | Draw every page's whole UI in 3D each frame | Far too much work for a 624 MHz ARM |

**Ours, drawn by the 2700G (an MBX Lite) as the mock-ups below are:**

- **Each page is a texture of its last-drawn picture**, not drawn again:
  480 x 564 between the bars in RGB565, read by the 3D core straight from
  its rows at a 512-texel stride (no copy into the twiddled order; proven
  by CR1), with a half-size picture beside it for pages small on the
  screen (the row mode has no mip levels); eight pages and their halves
  are about 5.8 MiB of the 16 MB video memory. Today's pages already keep
  their pictures.
- **About 17 projective textured quads a frame**: the pages, their floor
  reflections (the same texture flipped, faded by a vertex alpha), the
  floor's glow. The MBX's tiles make overdraw cheap, so painter's order
  far to near; distant pages dimmed by vertex colour; bilinear on the mip
  level nearest the page's size on screen. The mock-ups are drawn the same
  way (`tools/mockups/carousel_3d.py`) and cut to RGB565.
- **60 fps the aim, never below 30**, what SPB couldn't hold: the textures
  change only when a page does; the CPU sends 17 quads.
- **Faster where SPB was slow**: the lift and the swoop take 0.4 s, not
  1 s, eased (smootherstep), so the place is seen but nothing waits on it;
  a drag follows the finger 1:1, runs on after a flick, then a critically
  damped snap to the nearest page (no overshoot, no bounce).
- **Every way in** (D-pad and stylus everywhere, no new button jobs): in
  Modern a swipe left or right turns the ring one page in the level view
  (R1, R2), its neighbours turned at the edges; the carousel tab opens the
  overview (R3); a drag or the D-pad spins it, the focused page in our blue
  glow; a tap or Enter swoops into it (R5).
- **The flat view** (SPB's option) stays an option: the same textures as a
  grid.

**Why ours wins:** SPB's look and sense of place, at the frame rate SPB
never had, with motion that never makes the user wait, drawn from pictures
the pages already keep.

### R577: the ring follows the finger every way (researched 2026-12-06)

The owner, 2026-12-06: "you should be able to move your finger or stylus
all around and it moves the cards around, up should move the cards closer
and down further away and so on". How others turn one finger into two 3D
motions:

| Who | How | What it lacks here |
|---|---|---|
| SPB Mobile Shell 3.x | Sideways drag spins; up and down do nothing; the overview and the level view are two fixed cameras, a 1 s move between them | Nearer or further only by a tap |
| HTC Sense 3.0's home carousel | A swipe spins the seven screens, hard and fast; dropped in Sense 4 after users asked how to turn it off | One axis; a spin with no hold under the finger |
| three.js OrbitControls (the web's 3D default) | One finger orbits (both angles), two fingers dolly; optional damping, a fixed gain per pixel | A gain, not "under the finger"; dolly needs two fingers, which the X51v's resistive screen can't sense |
| Browsers, SwiftUI, Firefox | A drag "rails" to its first axis (a dead zone, then the other axis ignored), `scroll-axis-lock: none` / `.disabled` to move freely | Railing is the opposite of "all around" |

**Ours (rule 0):**

- **Both axes at once, no railing** (the owner's "all around"): after a
  dead zone of 8 px (use-gesture's own pen threshold; a stylus is precise),
  sideways spins and up and down brings the ring nearer or further, in the
  same drag.
- **Under the finger, not a gain:** the spin is the angle that keeps the
  page point first touched under the stylus's x (the ring's radius as
  projected now, so it is 1:1 near and far alike); the nearness is the
  `pull` that keeps that point at the stylus's y, solved from the camera
  (`rp_ring::level`) each frame (two or three steps of Newton's method, a
  few hundred cycles). OrbitControls' fixed gain feels fast near and slow
  far; ours never slips.
- **Up = nearer, down = further** as the owner said, clamped between the
  level view (the page full face) and the overview.
- **Let go:** the spin runs on and lands on a page, critically damped as
  now (no bounce); the nearness keeps its own speed and stops, damped, at
  the clamp or where it slows. Where it may rest (anywhere, or only at the
  level view and the overview) is a look choice for the owner, shown in
  the motion mock-ups.
- **D-pad equal:** left and right one page as now; up and down step the
  nearness (held: continuous, the same easing), Enter swoops in.
- **Cost:** the ring's quads as now; the drag is one solve a frame on the
  CPU, so the 60 fps aim is untouched.

Sources: [three.js OrbitControls](https://threejs.org/docs/pages/OrbitControls.html);
[PhoneArena, Sense on the Flyer](https://www.phonearena.com/news/HTC-Sense-UI-for-tablets-Walkthrough_id19559);
[PhoneArena, Sense 4.0 hands-on](https://www.phonearena.com/news/HTC-Sense-4.0-hands-on_id27408);
[Chrome, two-dimensional panning](https://developer.chrome.com/docs/modern-web-guidance/guides/ui-behaviors/2d-panning);
[SwiftUI scrollGestureAxisLock](https://developer.apple.com/documentation/swiftui/view/scrollgestureaxislock(_:).md);
[use-gesture's axis threshold](https://redirect.github.com/pmndrs/use-gesture/commit/670e6e2db).
Mock-ups: `tools/mockups/carousel_drag.py` (drag-a/b, dark and light, drag-sheet.jpg). **The owner's ruling (2026-12-07): A, the ring rests where it is let go** (any nearness between the level view and the overview; the spin still lands on a page).

**As built (2026-12-07):** the plan's "hold the touched point at the
stylus's y" turned out unsolvable: measured on the built cameras, a point's
height on the screen rises and falls again between the two views (the
front card's top edge at 36, 332, 317 pixels for pulls 0, 0.7, 1), so some
strokes have no pull that answers them, and a point below the card's middle
moves against the stylus (down would bring it nearer, against the owner's
words). What falls the whole way is the front card's height (564 pixels
level, 160 in the overview): the drag holds that to the stylus instead,
every pixel down a pixel off the card's height (`rp_ring::motion::tall`,
solved by `pull_for` in one or two Newton steps a sample), still 1:1 and
never slipping, the gain three.js would fix by hand found from the camera.
Sideways the spin follows each move's step over the card's width as drawn
at that moment, so a stroke both ways at once stays under the stylus while
the ring grows or shrinks. Let go, the nearness keeps the stylus's speed
(its own 64 ms least-squares flick) into the one damped spring and rests
where the projection stops, clamped to the two views. The D-pad's Up and
Down step to the next quarter mark (a stroke's rest between marks steps
onto them).

**What would overturn it:** a 2700G measurement under 30 fps for 17 quads
with eight 512 x 512 textures (then the 256 level only, or six pages), or
the owner preferring SPB's slower 1 s moves.

## The Games page, the SPB way (the smart folder)

SPB's demo (36-56 s) shows how games lived in its shell: a glass
**"Games" smart folder** on a page, filled by itself by category, shown
closed as a row of the games' icons, beside a "Tools" folder of toggles.
**A tap opens it in place**, growing into a grid of every game; the same
tap closes it. Shell 3D also let a folder be an icon, a quick-launch panel
of four, or a two-level panel.

**Ours** (with "Rule 0 for the Games page" above): the Games page is a
page on the ring like any other, holding:

- **Continue**: the last played game large with Play and the facts the
  X51v measured itself (played today, 25 min in all, 27.1 fps last time,
  509 MB); SPB had nothing of the kind.
- **The Games folder**: SPB's smart folder, filled by itself from `Ports`
  on the card, closed to one row of big icons; a tap or Enter opens it in
  place to its grid, the focused game's facts and Play at its foot.
  Half-Life's icon is its own `game.ico`; "Add a game" says where the next
  port goes rather than hiding the space.
- **Classic**: Windows Mobile 5's Start → Programs → Games folder window,
  at stylus scale, the focused game's facts in a line at its foot.

**Widgets only where they make sense** (the owner, 2026-12-04: "not
everything needs to be available as a widget, only the things that make
sense as widgets"). SPB offered nearly everything as a widget; ours offers
a widget only for something with live, glanceable facts or one-tap
actions: the clock, the weather, the next appointments, tasks due,
messages and missed calls, the connection and battery, now playing, and
the Games folder (its icons and Continue). Whole apps (Notes, the
calculator, the settings) stay apps, reached from the launcher or the
ring, not shrunk into widgets.

## The mock-ups (for the owner's eye)

**The six new pages** (2026-12-04, his rulings above):
`docs/design/mockups/ring/ring-pages-dark.jpg` and `-light.jpg`
(`RP_PREVIEW_ONLY=ring- cargo xtask ui-preview`, `xtask/src/ring_pages_mockups.rs`,
rule 0 per page in its header): **A1** Applications (SPB's big icons
three across, WM's folders as chips, More for page 2), **M1** Music (now
playing as a glass card, the library's four lists as foot tabs), **V1**
Videos (continue first, thumbnails two across), **P1** Pictures (four
across, by month), **G1** Agenda (the clock, today's events, the tasks
due), **Y1** System (battery, card, Wi-Fi, Bluetooth, brightness,
volume, the desktop switch). Photos and covers are stand-in colour (no
pictures in the repository).

**The carousel**: `docs/design/mockups/games/carousel-sheet.jpg` and the
motion `carousel-motion.gif` (a drag released, the lift to the ring, a
flick to Games, the swoop in), drawn from the real pages
(`cargo xtask ui-preview`, then `python tools/mockups/carousel_3d.py`):

- **R1 pages held**: the level view, Today full face, the neighbours
  turned at the edges (SPB 3.5's look).
- **R2 a swipe**: the ring turning under the finger, level, pulled back a
  little.
- **R3 the overview**: the camera up and back, the whole ring of real
  pages, Today focused in the blue glow.
- **R4 spun to Games**: after a drag or the D-pad.
- **R5 the swoop**: a tap on Games, mid-flight down into it.
- R2 and R3 again on our own wallpaper, smoked, instead of SPB's black
  stage. **The owner picked the black stage (2026-12-04: "Black stage")**:
  near-black around the ring, the blue glow on the floor under it.
- **Its light twin (R511, 2026-12-05)**: those sheets were drawn dark
  only, against ui.md's "Light and dark, from the start"; the owner:
  "we are supposed to be designing the light mode and dark mode
  simultaneously!!". `docs/design/mockups/ring/stage-light-dark-sheet.jpg`
  (`python tools/mockups/carousel_light.py`, the real ring pages of each
  look): the dark look as built beside **L1 white stage** (the black stage
  mirrored in lightness, `0xF3F5F9` in its cool hue, L1's rule), **L2
  pearl stage** (light grey, darker toward the floor) and **L3 frosted
  wallpaper** (the wallpaper under the light look's frosted veil). **The
  owner picked L2 (2026-12-05: "L2 pearl stage")**, built
  (`rp_ring::Look::LIGHT`): the stage `0xE8ECF2` at the view's top shaded
  down to the floor's `0xC4CCD8` at the floor glow's far edge (one
  opaque quad, the pages' textured path, tinted per corner), the floor's
  colour below it as the background, so the glow, baked over the floor
  colour, meets it exactly; the floor glow's blue
  kept (an accent) at 0x80 over the floor, the focus glow in the
  light accent twin (`0xFF437DAB`), far pages faded toward the stage by a
  pearl-coloured quad blended over each (the reflections' path, proven
  on the X51v; the dark look's tint can only darken), backs through
  frosted white glass, reflections faded by their alpha alone; the ring
  made again at a look switch, its faces drawn again behind Today (R504).
  Rule: the 3D scene is outside `look_color`, so every colour it uses
  comes from `rp_ring::Look` (`the_carousel_s_stage_is_each_look_s_own`,
  `the_light_ring_fades_toward_its_own_stage_and_the_dark_one_is_as_built`).

**The Games page**: `docs/design/mockups/games/games-sheet.jpg`
(`RP_PREVIEW_ONLY=games- cargo xtask ui-preview`, then
`python tools/mockups/games_sheet.py`), light and dark: **S1** the page
(Continue and the folder closed), **S2** the folder opened in place,
**S3** Classic's Programs → Games. Half-Life's icon shown by the stand-in
Games icon (Valve's never goes into the repository).

The first drafts (G1 cards, G2 grid, G3 hero; carousel C1-C3, blank glass
on a drum) were drawn before this research and are retired.

## The ring measured on the X51v (CR1 and CR2, 2026-12-04)

`rp-gpubench` runs CR1 and CR2 (`RP_GPUBENCH_RING`, `boot/gpubench/src/ring_run.rs`)
drew the ring exactly as planned above: 8 page pictures 480 x 564 in RGB565
read in row order at a 512-texel stride (a rectangle, no copy into the
twiddled order), 8 reflections, the floor glow, 17 perspective quads, in
painter's order on the black stage. Five views (level at rest, mid-swipe,
the overview, the overview half a page turned, the swoop) were checked
against the model of the 3D core, then the overview spun and the level
view swiped through one page, 120 frames each. **0 renders hung in either
run.**

- **Drawn right.** CR1 put every page, reflection and the glow where the
  model does, but the pages came out undimmed: the combine word for opaque
  textures replaces the colour with the texel's (2700g.md "The carousel's
  ring"). The driver now modulates for tinted perspective quads; in CR2 the
  device's mean colour matches the model's (view 0: 34/51/118 against
  33/48/116; the overview: 13/26/53 against 15/28/54). The pixels that
  differ are all on page edges, 1-pixel lines and the 2 x 2 checker test
  patch: where the core's sub-texel rounding and the model's part by a
  texel (R494).
- **Speed** (the whole frame: setting the 17 quads, about 0.9 ms, plus the
  render; median fps, then the slowest frame's):

| View | Pictures | Sampling | WM's 99.67 / 2 | The OS's 149.50 / 2 |
|---|---|---|---|---|
| Overview spin | full only | point | 41 (28) | 52 (26) |
| Overview spin | full only | bilinear | 29 (28) | 35 (34) |
| Overview spin | **with halves** | point | 44 (36) | **60 (43)** |
| Overview spin | **with halves** | bilinear | 37 (36) | **49 (48)** |
| Level swipe | full only | point | 36 (33) | 50 (45) |
| Level swipe | full only | bilinear | 27 (26) | 37 (36) |
| Level swipe | with halves | point | 36 (32) | 51 (45) |
| Level swipe | with halves | bilinear | 29 (27) | 40 (38) |

CR1 (WM's clock, the target outside the safe region): 35 / 31 fps point,
23 bilinear. **What it means:** on the OS's clock every way holds the
30 fps floor at the median, so the overturn line above is not crossed: 8
pages and their reflections stay. The half-size pictures pay in the
overview (+7 to +40% in frame rate, most with bilinear), not in the level view, where the pages are big.
60 fps is reached only by the overview, point sampled; the level swipe's
render (17-24 ms) is the part still short of the aim.

**Where the time went (CR3) and the fix (CR4), 2026-12-04, at 149.50 / 2,
halves on.** The textbook lever, the pages drawn with depth so the
hidden-surface pass drops what the front page hides, changed nothing (the
same picture, the same times to 0.1%): G2 had already shown hidden opaque
layers are almost free with painter's order. Taking parts out found the
cost: **the blended floor glow 5-6 ms a frame**, the reflections about 3
ms, the front page alone 7 ms (point) to 11 ms (bilinear) in the level
view. A blended layer is shaded everywhere it covers, pages or not. The
stage is one flat colour, so the glow is now blended over it once, ahead
(`ring::glow_over_stage`), and drawn opaque: the same picture (at most
9 of 255 in a channel, about one RGB565 step), skipped under the pages.

| View | Sampling | CR2 | **CR4 (opaque glow)** | CR4 without reflections |
|---|---|---|---|---|
| Overview spin | point | 60 (43) | **90 (72)** | 116 (62) |
| Overview spin | bilinear | 49 (48) | **68 (66)** | 86 (84) |
| Level swipe | point | 51 (45) | **70 (62)** | 89 (68) |
| Level swipe | bilinear | 40 (38) | **50 (48)** | 62 (59) |

**What it means:** the ring as designed, bilinear, runs 50-68 fps; point
sampled, 70-90. The only way left under 60 is the level swipe bilinear,
bound by the front page's own texels (11 ms) and the reflections (3-4
ms): R495 holds the two leads.

## Steps (ROADMAP, under O8's SPB work)

- [ ] SPB-1. This page, and the mock-ups for the owner's pick.
- [ ] SPB-2. The Games page as a program of its own (`apps/games`, the app
  frame), its facts kept with the system's settings (last played, time,
  last fps from the runner's log line); Modern's Games button and
  Classic's Games icon and Start → Programs → Games opening it.
- [ ] SPB-3. Modern's carousel (O8): the views on the 3D ring as
  measured above (page textures, 17 quads, the overview, drag with
  momentum, the swoop).
  - [x] SPB-3a. The driver: `Paint::Projected` (per-corner 1/w), row-order
    rectangle textures (`Texture::rows_at`), the modulate combine word for
    tinted opaque textures; the host model reads rows and the replace word
    as the device does (2026-12-04).
  - [x] SPB-3b. The overturn test on the X51v: CR1, CR2 (above): 0 hangs,
    the floor held on the OS's clock; 60 fps in the overview.
  - [x] SPB-3c. CR3, CR4: where the frame's time goes; depth gains
    nothing, the glow blended beforehand and drawn opaque gains 1.4-1.5x
    (2026-12-04).
  - [ ] SPB-3c2. The carousel's look to the owner's reference shots
    (above: page frames and name tabs in each page's colour, see-through
    glass, the mirror floor, the dock): mock-ups first, then CR5 times it
    on the X51v.
  - [ ] SPB-3d. The graphics service: `Fill::Projected`, page pictures kept
    at a 512 stride as row textures, the half pictures made by the 3D
    core (rule 0 below: the 2D engine's scaler only feeds the screen's
    planes, it can't write a picture to memory).
  - [ ] SPB-3e. The shell: the swipe, the overview, the drag with momentum
    and snap, the swoop; D-pad and stylus (and finger in Modern).
    **Order (Claude's call, the owner's delegation 2026-11-30; his kit
    answer 2026-12-05: a swipe on Today "should trigger the carousel menu
    navigation", not open the page flat):**
    1. The ring's faces: Today's kept picture (the shell keeps it already,
       R191) and each page's picture kept from the last time it was shown
       (the pages program draws through the same renderer); a page never
       shown yet is drawn plainly (its name tab and colour, the
       draw-everything rule), never left out.
    2. The swipe on Today **opens the carousel view** (the owner,
       2026-12-05: "right to left opening up games, but you should have it
       hover over the games card in carousel navigation view, and then
       left to right being setting, but in carousel navigation view"):
       right to left, the overview (K3) with the Games card in the blue
       glow (hovered, not opened); left to right, the overview with System
       in the glow. The ring follows the stylus 1:1 while it moves.
    3. In the carousel view: a drag spins it with momentum and lands on
       a card (one damped spring, under 300 ms, not SPB's 1 s the reviews
       faulted; rule 0 below); the D-pad moves the glow a card at a time; a tap
       on the glowing card (or Enter) swoops in (K5) and opens it
       (`Place::Page`), Today's card goes back to Today; Home leaves.
    4. The carousel key: the owner, 2026-12-05, "build the carousel
       button in the middle of the bottom bar like the default SPB mobile
       shell flow has". A Vista-style glass orb (this page's look) in the
       bar's middle on Today and the ring's pages: a tap, or Enter with
       the D-pad on it, lifts the overview with the page shown in front
       and in the glow; a drag up from it lifts the ring with the stylus
       and, let go short, falls back into that page. The D-pad and a drag
       spin it, a tap swoops in (K5).
    **Built 2026-12-05 (not yet on the X51v):** `rp-ring` (the bench's
    geometry, shared) with its motion (the one spring, the flick's fit,
    the hit test) and the focus glow (`halo`, our selection blue round the
    card in focus, 1.2 times it, clear over it); the shell's carousel
    (steps 2 and 3: the lift following the stylus, open or fall back, the
    drag, the D-pad, the tap, Enter, Home, a program button closing it;
    the D-pad past Today's last target opens it as the swipe does, Right
    on Games, Left on System: D-pad and stylus everywhere);
    the service's faces (SPB-3d: `picture_texture`, `copy_rows_into`,
    `halve_into` by `0x644`, `Fill::Projected`; the compose yields the 3D
    core to them); the Today image's ring (Today's face taken as the swipe
    starts, each ring page's as it is left, the plain card in its colour
    before that; the scene over the window's 560 tile rows, the shell's
    stage under the last four; a frame-time line as it closes, R502).
    In the overview the softkeys are the carousel's own, **Today** (back,
    as Home) and **Open** (into the card in the glow, as Enter), pressed
    by a tap that lifts on them: Today's Calendar and Edit would be dead
    under the ring (Claude's call, the owner's delegation 2026-11-30).
    The scene is marked closed only once the service has closed it (a
    close refused as Busy had left it live and refused every face after
    it: emu-happy, 2026-12-05). Step 4's orb built the same day (above);
    a dock, if the owner wants one (SPB-3c2), would hold the same key.
    Each step: its host test against the 3D core's model, emu-happy's ring
    walk by the swipe, then the X51v's frame times (CR5).
    **Rule 0 for the build (the owner, 2026-12-05: "rule 0 the plan"),
    each part before its code:**

    | Part | SPB / iOS / Android / textbook | Ours | Why ours wins |
    |---|---|---|---|
    | The ring's maths | Textbook: a 4x4 matrix stack per frame; SPB: its own engine | `ring.rs` (CR1-CR4, held to the 3D core's model and timed on the X51v) moved into one crate, `rp-ring`, used by both the bench and the shell | The code the X51v timed is the code that ships; no second copy to drift. Its floats are a few hundred per frame (soft float, well under 0.1 ms), so fixed point gains nothing measurable |
    | Half pictures | iOS / Android: the compositor shrinks a snapshot on the GPU; SPB on WM: GDI `StretchBlt` on the CPU (point sampled, text shimmers) | The 3D core draws the page's picture 1:1 with `0x644` bits 0 and 1 set: its write-out stores each 2 x 2 block's average (docs/hw/2700g.md runs T2, T3: measured on the X51v, costs nothing, saves ~1.4 ms of write-out); no CPU work | The 2D scaler can't write to memory (it feeds the screen's planes); point sampling aliases text; the CPU would spend ~10 ms a page |
    | The carousel key | SPB 3.x: a tab at the bottom left; Shell 3D: the bottom centre button, tapped or dragged up, then a fixed 1 s move; Android: an overview key; Vista's orb: a bitmap drawn by hand per size | A glass orb computed offline (`tools/shell-assets/orb_art.py`: the sphere, gloss cap, blue foot and the ring of cards inside, 4 x 4 samples a pixel), one 34 px picture; tap or Enter opens on the page shown; a drag up follows the stylus 1:1 as the swipe does | SPB's flow and look, but the gesture is the animation and the page you are on stays in front, so the ring opens where you are; no drawing at run time |
    | Swipe into the overview | iOS app switcher: interactive, follows the finger; SPB: a fixed 1 s animation after the gesture | The camera's pull follows the stylus 1:1 from the first 8 px (`level(pull)` toward `overview()`); on lift, distance plus projected velocity decide open or fall back | Nothing plays at the user; the gesture is the animation |
    | Momentum and snap | iOS: exponential decay (0.998 a ms) then a separate paging snap; Android: `OverScroller` spline fling, then a snap; the old plan: smootherstep | Project where the flick lands (position + velocity x 0.12 s), round to the nearest card, then **one critically damped spring** from the current angle and velocity to it, in closed form (x(t) = (x0 + (v0 + w x0) t) e^-wt, w for 98% in 250 ms) | One motion, velocity continuous: no slow-down-then-correct kink that two phases (and smootherstep, which starts at rest) give; frame-rate independent and exact, so the emulator's hashes hold |
    | The flick's speed | WM / classic: the last two samples (the resistive panel's jitter makes it noisy); Android `VelocityTracker`: least squares over 100 ms | A least-squares line over the last 64 ms of pen samples, their own timestamps | Steady on a resistive panel, without a quadratic fit's cost |
    | The D-pad | Jump a card at once, or a fixed tween per press | Each press moves the spring's target one card; held or repeated presses carry the speed on | Smooth spinning under the key, the same motion as the stylus |
    | When it draws | A game loop: every refresh | Frames only while the spring moves (stops under 1/64 card and 1/64 card a second); the screen keeps the last one | No CPU or GPU at rest; the battery sees nothing |

    **What would overturn it:** the X51v's CR5 frame time over 16.7 ms with
    the spring (then the landing is drawn at 30 fps, still one motion), or
    the box-averaged halves reading soft to the owner (then 3:4 pictures).

    **Memory (rule 0, 2026-12-05):** SPB-3d's plan held eight full page
    pictures (8 x 577 KB at the 512 stride, plus halves: 5.8 MB of the
    pool's 7.75 MiB). With the swipe opening the overview, where a card is
    under ~200 px across (`HALF_BELOW_PX` 288), the ring holds only the
    half pictures (240 x 282 at a 256 stride, 144 KB each, 1.15 MB), made
    by the 2D engine's scaled copy as each page is left; the swoop's
    target alone gets its full picture (one 577 KB upload at the swoop's
    start, or the live page in its last frames). Freed when the carousel
    closes, so Half-Life's Game Mode and the apps see the pool as today.
- [ ] SPB-5. The ring's new pages, each built after the owner's look:
  Applications (with SPB-4), Music, Videos, Pictures (the card's media,
  thumbnails cut once), Agenda (Calendar's and Tasks' stores), System.
- [ ] SPB-7. The look the owner signed off ("Yes, build it", 2026-12-04, on
  the second pass above), built into Modern (Claude's call, the owner's
  delegation 2026-11-30: the order below, each step committed and checked
  by its own tests and ui-preview before the next):
  - [x] SPB-7a. The Aero panel art (`tools/shell-assets/panel_art.py`):
    smoked glass with the bright top band, the chrome rim lit at top and
    bottom, the black outer line; the black gloss key; Modern's dark look
    drawn with it.
  - [x] SPB-7b. Frost: the wallpaper blurred once when it changes, kept
    beside it, and read under Aero glass in place of the sharp wallpaper
    (2026-12-04). `rp_draw::frost` sums the wallpaper's 8 x 8 blocks as
    its rows are made (60 x 80 cells, 19 KB), three box passes, then
    bilinear rows with a 4 x 4 ordered dither into the `FROST` region
    (RGB565, 600 KB, the pool 8.4 -> 7.75 MiB, ADR-0027); the 2D engine's
    renderer copies it under a panel whose art has `frost` (the dark
    look's) exactly as it copies the wallpaper. The CPU renderer has no
    frost: it draws the Weather app's pages, whose glass is the window's,
    not Aero over the wallpaper; the ring's page pictures (SPB-3d) are
    made by the 2D engine's renderer and carry it. On the X51v: R497.
  - [x] SPB-7c. Vista's streaks (2026-12-04): lit into the frost itself
    rather than drawn over each panel as first planned (a coverage picture
    over a panel leaked past its rounded corners and cost commands every
    frame; the frost is read only under Aero glass, so the streaks are
    there and nowhere else, at no cost): `rp_draw::frost::STREAKS`, three
    diagonal waves made offline, at 65% of white under the glass (~13%
    seen through it, the mock-up's).
  - [x] SPB-7e. The glass look everywhere (the owner, 2026-12-04: "I like
    these shiny glass transparency textures, use this look on the today
    screen and the apps we have made"): the light look's panels and keys
    and the apps' windows (dark and light) frosted with the streaks and
    the chrome rim, their opacities the lightest every contrast test
    passes (light 0.82, the dark window 0.70); the apps' window backdrop
    is the wallpaper itself, greyed a third and dimmed (dark) or lifted
    (light) with a tenth of the app's colour (`rp_today::glass_backdrop_rows`),
    replacing the calm gradient (`rp_app::aurora`), made once an app opens.
    **Taken back 2026-12-05** (the owner on the kit: "full screen apps
    shouldnt be transparent and shouldnt show the wallpaper, we already
    established this", R201 in ADR-0023): the apps' windows are the calm
    gradient again, opaque; their glass panels keep the frost, streaks and
    rims, and read the window's floor, never the wallpaper. The wallpaper
    backdrop was Claude's over-reading of "use this look ... on the apps".
    **Corrected 2026-12-05** (the owner, on frames of Tasks: "I said the
    glass planes should be universal, why are the first 4 or 5 frames of
    the Task frames not showing the glass streaks ... universal means
    universal!"). The line above was wrong about the streaks: they are lit
    into the frost (SPB-7c), and since the take-back glass in an app reads
    the window's backdrop, which had none, so every app's glass lost them
    (not Tasks alone, and not the opening's doing). Fixed the same day:
    the backdrop picture is two screens, the second the first lit by the
    same streaks at the same place on the screen (`rp_draw::frost::light`,
    painted with it as an app opens: 10 ms more, 35 against 25 in the
    emulator's count); Aero glass inside a window reads the second
    (`Mbx2dRenderer::set_floor_frost`), the bare backdrop the first. Both
    looks, all ten backgrounds: `mockups/app-backdrop/app-background-built-dark.jpg`
    and `-light.jpg`, by the X51v renderer's model. Open: a list while it
    moves on the 3D core (R536).
    **A moving list too (R536, 2026-12-05):** a list the 3D core composes
    had no streaks in its glass (`emu-apps`: Calendar's calendars, 40,785
    pixels); the lit copy is now a second backdrop texture drawn under
    each Aero panel of the list (`docs/design/list-3d-compose.md`, "The
    glass streaks"). Built and model-tested, not run on the X51v.
  - [x] SPB-7f. The seven new pages as one program, `apps/home`
    (rp-app-home, the card's `APHOM`), Claude's call (the owner's
    delegation 2026-11-30), so the owner can walk every page tonight
    before the carousel's 3D turn (SPB-3d, SPB-3e) is in the shell:
    an app program the shell opens on a page (`rp_app::INTENT_PAGE`
    plus the page), in the apps' frosted glass window over the
    wallpaper. Reached from Today by a swipe across it (left: Games,
    right: System, the ring's two sides of Today), Today's Games and
    Media keys, and Start's Programs; inside, a swipe or the softkeys
    (named for the pages beside) turn the page, the D-pad moves the
    blue glow and turns the page past the last thing on a side; the
    page past Games or System is Today (the program closes). Each page
    from the data there is: Games (Half-Life, Play starting it in Game
    Mode), Applications (favourites and every program with its icon
    from the card's `DKI48`), Music and Videos (the card's files by
    kind, listed: no player yet, said so), Pictures (the card's
    pictures as thumbnails cut once by `rp_pim::jpeg`, a tap making
    one the wallpaper), Agenda (the clock, today's events and the tasks
    due from the one store, a tap opening Calendar or Tasks), System
    (the look, the motion, the glass, the desktop, the wallpaper and
    all Settings working; battery, Wi-Fi, Bluetooth, brightness and
    volume shown plainly as not read yet: no drivers for them yet).
    Every page scrolls 1:1 when taller than its window.
    Built 2026-12-04: `rp_pim::agenda` (one walk of the store for Today's
    panel and the Agenda page), the 16-bit thumbnail class
    (`rp_app::kit::PHOTO`, the store's slots 200 -> 216), the previews
    (`ring-2-games` .. `ring-8-system`, the program itself); each page's
    every target reached by the D-pad (a test walks them). On the X51v:
    R498. Not in this step: Applications' "Recently used" (the program
    keeps nothing between openings yet; R499), players for Music and
    Videos, battery, Wi-Fi, Bluetooth, brightness and volume (no drivers).
  - [ ] SPB-7d. The pages in the new look, from the shell's real data:
    Today (flip clock, weather, status tiles, live counts), Applications,
    Agenda, System, then Music, Videos, Pictures (the card's media) and
    Games (SPB-2).
- [ ] SPB-6. The carousel in the happy path (os-build.md): a swipe
  between two pages and the overview, a tap into a page, by stylus and
  D-pad, checked by the image's own log lines, once every page is built.
- [ ] SPB-4. The launcher (SPB's, WM's Start → Programs): every program by
  category, three big icons across in Modern, WM's folder list in Classic.
