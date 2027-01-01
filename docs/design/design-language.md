# The design language: one page every app follows

**Version 3, 2026-11-14** (the user; materials and what every screen must
contain, below the frame). Version 2 (the verdict on batch 1) and what
version 1 got right are kept.

Distilled 2026-11-13 from what is built and liked: the Today shell
(`shell/core`, `shell/today`), the Weather app and its settings screens
(`shell/core/src/weather_app.rs`, `weather_settings.rs`), the glass panels
(`shell/core/src/panel.rs`), the keyboard (`keyboard.rs`),
[icon-brief.md](icon-brief.md) and the icon prompt. It records the look; it
doesn't re-decide it. An app that needs something this page lacks adds it
here first, so five apps never drift into five looks. How a design is
argued: [principles.md](principles.md), modelled in
[weather-rule0.md](weather-rule0.md).

## The frame every screen shares (480 x 640, portrait)

| Band | Where | What |
|---|---|---|
| Title bar | y 0-36 | Start (left, 104 px), the app's name, battery and clock (right). The shell's, never the app's |
| App band (R469) | y 36-112 (`kit::BAND_TOP`, `kit::TITLE_BAND`) | The app's or screen's name in 30 px beside its tint mark, one live line under it, the three dots at the right (`menu::MORE`) |
| Content (R469) | y 120-550 (`kit::CONTENT`) | Panels on the wallpaper, 16 px side margins (448 px wide); nothing drawn past it |
| Foot tabs (R469) | y 558-596 (`kit::FOOT`) | The app's views, when it has more than one (`kit::foot_tabs`) |
| Softkey bar | y 600-640 | Two softkeys, 160 px each: left is always Back, right is the screen's one main action ("Back and the main action" below) |

(A settings, editor or picker screen below an app's home keeps its own
header row, a back chevron and the screen's name, as R412's Settings page.)

- Keys keep their Windows Mobile jobs: Home goes to Today, the D-pad moves
  a focus ring, Enter acts, the title bar's ok and the left softkey go back.
- **Every target works by stylus and by D-pad.** Nothing is reachable by
  one only.

## Version 3 (2026-11-14): the design language of the whole OS

The user on the X51v, after version 2: the apps are; an app's window;
and. Version 2's colour, type, spacing, keyboard and panel rules stand.
Version 3 adds what they lacked: **materials** and **what every screen
must contain**. Concept screens of all five apps, drawn by the shell and
renderer the X51v runs (`xtask/src/design_v3.rs`, `RP_PREVIEW_ONLY=v3-
cargo xtask ui-preview`), are in docs/reports/design-v3-2026-11-14/.

### Found: why Weather reads as finished and the apps as forms

Read off Weather's own screens beside the apps' (both rendered):

| Weather has | The version 2 apps had |
|---|---|
| A **hero**: one big number and a picture that answer at a glance | A title and rows |
| **Instruments**: data drawn (a compass, a UV arc, the sun's path, range bars, a curve) | Data written as text |
| A **varied grid**: cards of different sizes for different jobs | One row height, repeated |
| **Light behind the glass**: a photo the glass tints | A flat sheet |

### Borrow and beat

| Problem | Vista / XP / Aero | Windows Mobile, TouchFLO 3D | Today's best (iOS, Material, Fantastical, Things, GoodNotes) | Ours |
|---|---|---|---|---|
| What is behind an app's content | Aurora: a painted picture; thin glass over the desktop | A flat system colour; TouchFLO: full-screen tabs with rich graphics | Tonal surfaces from one seed colour; Liquid Glass over content | A backdrop of light **computed from the app's tint** (`rp_app::aurora`): no file, any theme colour gets one, painted when an app opens |
| Glass | Thin, a bright rim, a sheen | Opaque boxes | Frosted layers, specular edges | Two glasses: the wallpaper's near-opaque one (words over any photo) and the **window's thin one** over the calm backdrop, so the light glows through |
| Buttons | Gel: a bright upper half, a hard line, a glow when chosen | Flat grey | Flat tints, pills | The gel key in both looks; the chosen one is the blue glow (XP and Vista's selection) |
| Numbers | Gadgets: dials and meters | Text | Rings (Activity, Things), heat maps (Timepage), range bars | **Drawn**, with the kit's ring, bars, ribbon and tiles: made once as pictures, no pixel work per frame |
| Where you are in an app | Tabs under the title | Softkeys and menus; TouchFLO: a tab strip along the foot | A tab bar at the foot | Tabs along the foot, as Weather's, under the thumb; softkeys keep their Windows Mobile jobs |

### Materials (back to front)

1. **The backdrop** (`rp_app::aurora::paint`). Light falling from the top
   (lit under the title bar, deep at the softkeys), three ribbons fanning
   up to the right with a bright core in a wide glow (Aurora's), a glow
   from the top left where the Aero light comes from; in the light look
   clear at the top, the tint gathering toward the foot. Worked out on a
   grid of one node per 8 x 8 pixels in integers, spread bilinearly and
   dithered to the panel's 16 bits (no banding: a test holds neighbours
   within two levels). The tint's own bits place the ribbons, so each app
   has its own sky. The accents are muted for marks on glass (version 2);
   the backdrop takes the colour back (each channel pushed from the tint's
   grey by three quarters): light, not a mark.
2. **The window's glass** (`panel::window`). Dark: 64% opaque, a brighter
   rim, a sheen. Light: white frost at 72% with a cool darker edge (a
   white rim on white glass has no edge). Cards on the wallpaper (Today)
   keep the near-opaque glass.
3. **Gel keys** (`kit::key`): graphite gel in the dark, white gel in the
   light, the chosen one the blue glow in both.
4. **Paper** (Notes): real paper colours, marked `kit::keep`, the same in
   both looks; a sheet has a binding or a fold of shade, never a rim.
5. **Pictures an app paints** (rings, discs, avatars) use
   `kit::painted(cx, colour)` and `kit::track(cx)`: the look's pass
   doesn't recolour pictures, so they are painted for the look.

A panel's corners are painted with the same gradient rows the body's top
and bottom bands use (`rp_draw::panel_cmds`: those bands take the art's
first and last rows as they are, the middle stretches), so a corner never
differs from the body beside it on a glass with a real gradient.

### Colour on the window's glass

The light look's accents are computed twice by `accents.py`: against the
wallpaper's grey glass (`LIGHT_TWINS`, version 2) and against the window's
white glass (`WINDOW_TWINS`): the same rule (hue and chroma kept in OKLCH,
darkened only to 3:1 for a fill and 4.5:1 for text), against a far
lighter glass, so coral stays coral where it had to become maroon.

### Every app's home has (the Weather rule)

1. **A hero**: the answer to the app's first question, large (the date
   and what is next; today's progress; who you talk to; the pinned note;
   the answer).
2. **Its numbers drawn**: a ring for a part of a whole
   (`kit::ring`), a ribbon for a day, bars for load, a progress bar for a
   list. A number is written large only once a screen.
3. **A varied grid**: a hero card, a row of small tiles, then lists in
   grouped cards (rows inside one glass card with hairlines between, not
   a stack of separate pills).
4. **Actions where the subject is**: gel keys on the card they act on
   (Directions on the next appointment, Call on the person).
5. **Tabs along the foot** for an app's views (Weather's Now / Hourly /
   10 Day); the softkeys keep back and the main action.
6. **Everything drawn answers the stylus** (`kit::Hits`: what is drawn as
   tappable records its own target) and the D-pad.

### The components version 3 adds to the kit

| Component | Kit | Use |
|---|---|---|
| Ring gauge | `kit::ring`, `paint_ring` | A part of a whole: progress, a countdown |
| Glossy disc | `kit::gloss_disc` | Big avatars, colour wells |
| Flat disc | `kit::flat_disc` | The corners of flat rounded shapes (paper, bars) |
| Day ribbon | fills over a faint track, a now mark | A day's appointments at a glance |
| Stat tile | a small card: label, accent bar, one `num` value | Two to four numbers side by side |
| List tile | `kit::tinted` with a progress bar | A list, a calendar, a group |
| Grouped card | one panel, rows parted by hairlines | Any list of like things |
| Foot tabs | words, the chosen underlined in the tint | An app's views |
| Palette tray | wells 40 px wide, sizes drawn at their size, tools as gel keys | Notes' pen (the user: colours) |

### What is built, what is next

Built and tested in the emulator (2026-11-15), waiting for the X51v:

- The materials: the backdrop's painter, on the device a picture in the
  2700G's pool painted when an app opens; the renderers' picture floor;
  the window glass and light gel keys; the kit's ring, discs, cards, foot
  tabs and stat tiles.
- Calendar: the day's board; the views as foot tabs; Week with a lens on
  the chosen day (a wide column that reads, six slim ones as bars of
  colour: seven equal columns are 58 px, three letters of a title).
- Tasks: the home of numbers; every tile and row a target.
- Contacts: search first, glossy favourites, a card a letter, the list
  in pages. The card: every line copies by a tap; the editor types every
  field, changes and deletes a kept person, sets a favourite. No call
  list: the X51v is no phone (2026-11-15).
- Notes: the home as paper (the pinned note a whole sheet with its
  writing, the rest sheets of their own pastel, the filters as foot tabs,
  a drag or the D-pad turns the page so no note is out of reach); the
  palette tray; ink a stroke at a time from its bytes (no count of
  strokes), going on past the note's record into pages of its own.
- Calculator: one glass display (the tape over a hairline over the sum
  and its answer, as large as it fits), gel keys; the D-pad on every
  key, chip and tape line.
- The D-pad in every app (`kit::Focus`): the arrows go to the nearest
  thing a tap can hit the way they point, the centre taps it; built on
  the targets a screen records for the stylus, so nothing tappable is out
  of its reach and no screen keeps a second layout for the keys.

Every screen of the five answers the D-pad, each held by a test that
walks to every target it draws.

Next: what the user finds on the X51v; the card's E-mail, Map and To PC
keys (R210); what Contacts' editor does not hold yet (R211); the image's
room (R208).

## Version 2 (2026-11-14): why the first version produced plain apps

The test of batch 1: every app was the same grey row stacked on the
wallpaper. The cause was on this page: one accent for everything, "no
per-app box styles", "inside an app, controls are words... never small
pictures", no shadows, no depth. Those rules made every screen a form.
**Found** (how modern apps look attractive and stay usable, measured
against what the X51v's renderer draws: fills, gradients, outlines,
pre-rendered panel art, run-time pictures, text, clips):

| System | What makes it attractive | What it costs |
|---|---|---|
| iOS 17-18 (Calendar, Contacts, Notes, Reminders) | A large title that says where you are; grouped cards with clear hierarchy; colour per list and per calendar; avatars with initials; one tint per app | White space a 480 x 640 VGA panel can't always spare |
| Android Material 3 (Google Calendar, Contacts, Keep) | Tonal colour from one seed per app; coloured event chips sized to their time; a floating button for the main action; cards in a staggered grid | The floating button covers content; tonal palettes need many colours |
| Things 3, Todoist | Restraint: one strong colour per list, a progress ring, generous type; the tick animates | Few screens; depends on gestures |
| Fantastical | The parse shown as you type, highlighted words; the DayTicker strip | Busy when the day is full |
| SPB Mobile Shell (WM, 2008-10; ui.md) | Big photos and tiles, dark glass behind bright content, sheets over a dimmed screen, the WM bars kept | Heavier pictures |
| Windows Mobile 5 | The title bar, softkeys, Today's agenda, the Calendar button; everything a form | Plain, small targets |

**Ours** keeps the frame and the glass (the neo-retro look the pick was,
ui.md smoked glass) and takes from the modern ones exactly what a 16-bit
VGA panel and the 2700G draw cheaply: a large title with a live summary,
colour that carries identity (per app, per calendar, per list, per person),
pictures where they mean something (avatars, the weather on a day, ink),
cards and grids where a list of identical rows hid structure, and motion
that explains (a tick that fills, a sheet that rises, a month that zooms
into its day). Every item is drawn with the renderer's existing commands:
colours are panel art made once, circles are pictures made once and kept,
so nothing adds pixel work per frame.

## Colour

All colours are the dark look's, written once through `rp_draw::look::theme`;
the light look is derived from them (`light_twin`, `light_glass`,
`light_text`).

| Use | Colour (dark look) |
|---|---|
| Text | `0xFFF0F2F4` |
| Secondary text (labels, hints, times) | `0xFFCCD3DA` |
| Focus ring, the caret | `0xFF7FD0FF` (the system accent: where you are) |
| Under the pen (pressed) | `0xFF3C4656` |
| Done, held, a ticked box | `0xFF81C08B` |
| Warning, overdue, delete | the alert chip's amber and red (`weather_app`) |

**App tints** (version 2). Each app has one tint: its header's glow, its
selected chips, its main action, its empty-state mark. The focus ring
stays the system accent so "where am I" reads the same everywhere.

| App | Tint | Why |
|---|---|---|
| Calendar | coral `0xFFD9907E` | warm, the day; reads on the cool glass |
| Contacts | teal `0xFF74B1A7` | people; the icon set's teal |
| Tasks | blue `0xFF749DD3` | calm, done-ness |
| Notes | amber `0xFFD2B37B` | paper, the legal pad |
| Calculator | orange operators `0xFFD6A270` on graphite keys | the operators found by eye, the digits quiet |

**Muted, not neon** (2026-11-14: the bright accents clashed with the
Aero / XP look; the user chose 55% of four rendered strengths,
docs/reports/apps-v2-2026-11-14/accents-compare.jpg). Every accent above
and every identity colour keeps its hue with 55% of its chroma in OKLCH,
and its lightness is lowered toward the lowest that still reads at 4.5:1
on the glass cards: computed by `tools/shell-assets/accents.py`, never
picked by hand, so a new accent is muted the same way.

**An app's own window** (2026-11-14, R201): an app runs full screen in
its own window, no wallpaper behind it, title bar and softkeys included,
the way a full-screen Windows Mobile program does. Its body is opaque in
both looks: Aero's slate gradient in the dark, frosted white cooling to
the right in the light, each tinted a little by the app's accent (the
pick, C of three drawn, 2026-11-14: solid, Aero gradient, Aero tinted by
the app). The glass cards blend over the window, not the photo (the
renderers' floor, ADR-0023). Today keeps the wallpaper; Weather's full
screen has its own window too (the user, the same day), but not over the
radar (its map is the backdrop) or while it opens out of Today. Version
3 makes the body a backdrop of light (Materials, above).

**Both looks, one system** (2026-11-14, Weather and the apps cohesive). The
shell's light-look rule (`look_color`) maps the hosted programs' colours as
it maps its own screens, so every app has a light look with no palette of
its own; their corner pictures are painted in the mapped colour. Each
accent's light twins (fill 3:1, text 4.5:1 on the light glass at its
darkest, measured from the rendered screens) keep its hue and chroma in
OKLCH and only darken: computed by `tools/shell-assets/accents.py` into
`rp_app::kit::LIGHT_TWINS`. Paper and ink (Notes) are marked `kit::keep` and
stay themselves in both looks. Weather's cards carry the apps' accent bar,
by what each measures (wind teal, humidity and rain sky, pressure indigo, UV
and lightning amber, sunset coral); its switches are the Aero keys and its
section labels the Weather tint (the sky). Every mock-up is drawn in both
looks (`<name>` and `<name>-dark`;
docs/reports/apps-v2-2026-11-14/both-looks.jpg).

**Identity colours** (calendars, task lists, note colours, avatars): eight,
chosen on the X51v's panel for contrast against the glass in both looks
and so no pair is told apart by red against green alone: coral, amber,
lime, teal, sky, indigo, violet, rose. A person's avatar colour is a hash
of their name, so it never changes.

- Colour never carries meaning alone: overdue is red *and* says "Late";
  a calendar's colour is also its name in the editor.

## Glass, cards and depth

- A **panel** is the glass of version 1 (`panel::draw`, 12 px corners, rim,
  sheen). Version 2 adds **tinted panels**: the same art with the body
  tinted by an identity colour at 25% (made once per colour, kept in the
  picture store), for event blocks, note cards and list headers.
- A **card** is a panel holding a small layout (an avatar, two lines and
  an action; a note's first lines; a month). Cards replace a run of
  identical rows wherever the rows had structure.
- A **colour bar** (4 px, the item's identity colour) on a row's left edge
  says which calendar or list it belongs to.
- **Depth:** a sheet (a picker, the add panel) rises over the screen with
  the screen behind dimmed to 50%; a pressed card sinks 2 px. One soft
  shadow under sheets (pre-rendered, like the panel art).
- Bars (title, header, softkeys, the keyboard) stay the left-to-right
  glass gradients with a one-pixel light edge.

## Type

Didact Gothic, four cuts (`shell/today/src/fonts.rs`), ASCII for now:

| Font | Use |
|---|---|
| `ui` (18 px, 24 px line) | Everything read as words: rows, fields, softkeys, menus |
| `label` (spaced capitals) | Section labels, screen names, weekdays, chips, key caps |
| `big` (light numerals) | One hero number a screen: the clock, a temperature |
| `num` (36 px numerals and signs) | Numbers that are typed and read at arm's length: the calculator's display and keys (digits and `. , - + x / = %` only, 5 KB) |

- Sentence case in `ui`; capitals only through `label`.
- Text is left-aligned; a row's value is right-aligned. Numbers in columns
  align right.
- Text that doesn't fit is cut at a word or with `..`, never shrunk.
- **The large title** (version 2): an app's home screen opens with its
  name in light 36 px type over a one-line live summary in secondary text
  ("3 today, next at 3:00 PM"; "4 due, 1 late"; "128 people"). It folds
  into the header as the list scrolls (iOS's large title, kept to one
  64 px band on our 640-line screen).

## Spacing and sizes

- The grid is 4 px. Side margins 16; a 6 px gap between panels; 12 px of
  padding inside a panel before text.
- **A row is 36 px** (text baseline 25 px down), a two-line row 52. A list
  is a stack of one-row panels under spaced-capital section labels (18 px).
- **The smallest stylus target is 30 x 30** (the keyboard's keys); anything
  a thumb should hit (softkeys, calculator keys, the header) is 40 or more.
- A text field is a 40 px panel with the focus ring while typing and a
  cyan caret. The keyboard (208 px in every size) docks above the
  softkey bar; the field and what it changes stay visible above it.

## The keyboard's sizes and accents (R1128)

2026-12-25, then of the three layouts (`mockups/keyboard-again.png`) "B", then.
Settings > Buttons & input > ON-SCREEN KEYBOARD (`mockups/keyboard-sizes.png`,
`shell/core/src/keyboard.rs`):

| Size | Keys | Rows | Words | Digits |
|---|---|---|---|---|
| **Small** (a new device's) | 30 px | six | in the strip between PASTE and FROM PC; signs there while there are none | their own row |
| **Medium** | 35 px | five | over the keyboard, only while there are any | their own row |
| **Large** | 45 px | four | as Medium | hold the top row, or ?123 (two pages) |

- The panel is the same 208 px in all three, so no page is laid out again;
  keys are the kit's glass. Medium and Large have PASTE in the bottom row and
  FROM PC in its place under ?123.
- **No blank places:** a word's key is there only with a word in it, and the
  words share the row's whole width.
- **Accents and more signs:** hold a key 0.45 s; what it offers comes up over
  it, the commonest beside the key. Slide along the key or along them, and
  lift; lift without sliding for the first; slide well away for nothing. Every
  letter and sign the fonts draw is on some key in every size (a test).
- **D-pad:** Down past an app's last field comes to the keyboard, Up past its
  top goes back; Enter types, Enter held brings the accents up, Left and Right
  choose, Enter takes one, Up or Down puts them away.
- **Switching the size while typing** (the user on kit 21, then "C" of
  `mockups/keyboard-size-switch.png`; `shell/core/src/keysize.rs`): hold the
  keyboard button in the bottom bar 0.45 s and Small, Medium and Large come up
  over it, the one in use lit. Slide to one and lift, or let go and tap one. A
  tap outside, or Esc, only puts them away; a short tap on the button hides and
  brings back the keyboard as before. D-pad: Down past the keys comes to the
  button; Enter let go is the tap, Enter held brings the sizes up, Left and
  Right choose. The keys glide to their new places in 0.22 s (one that only one
  size has opens beside its neighbor or folds into the panel's top edge); the
  words typed and the page stay, and the size is kept as Settings keeps it.
  Each glide is a line in the run log: its frames, its time and its longest
  wait. Weather's Add a place and station key have the button too, and
  Classic's Start find line (2026-12-26 of
  `mockups/keyboard-size-classic.png`): there it takes the place of the home's
  page dots while the line is typed in, and they come back after; held, it is a
  darker blue on the light look's blue bar.
- **Classic's bottom keys pressed** (2026-12-26 of
  `mockups/classic-bottom-keys-pressed.png`): in the light look the bar's own
  blue, darker, as the keyboard button's press; they came out gray. The dark
  look's press stays.

## The keyboard knows the field (version 2)

Every text field declares its kind; the keyboard follows it. Phones have
done this since about 2010; Windows Mobile did none of it.

| Kind | Layout | Capitals | Helpers |
|---|---|---|---|
| Name, title, place | letters | each word | the strip suggests recent and matching names |
| Address | letters, numbers row | each word | live address suggestions (below) |
| Sentence (notes, descriptions) | letters | each sentence; "i" alone | word suggestions; a double space is ". " |
| Phone | a 3 x 4 number pad with `+ * #` | n/a | formatted as typed for the region ((206) 555-0142 in the US; the region's own pattern elsewhere: the international rule) |
| E-mail | letters with `@` and `.com` keys | none | known domains suggested |
| Number | the number pad with `.` and `-` | n/a | the region's decimal mark |
| Link | letters with `/` `.` `:` keys | none | Paste offered first |

- **Up to three suggestions** for the field's kind, where the size has them
  (above).
- **Address suggestions** come through the network service over whatever
  connection there is (Wi-Fi when it works, the dock's PC relay now):
  Photon (OpenStreetMap data, built for search as you type) asked after a
  300 ms pause, five answers, kept by key. Nominatim's public server
  forbids as-you-type use, so it is not asked while typing. With no
  connection: the region's postal-code table in internal storage (a US ZIP
  fills city and state) and the addresses typed before. A tap fills every
  address field.
- Phone formats come from a compact per-region pattern table in internal
  storage, made offline from the public numbering plans (libphonenumber's
  metadata is the finding; ours keeps only the formatting, a few KB).


## Panel rules

- Lists scroll under the header; the header and softkeys never move.
- A choice of two to four is a segmented chip row inside the row (the
  chosen one in the app tint), not a drop-down. More than four opens a list screen.
- **Changes apply as they are made.** No Save buttons for settings-like
  rows. An editor screen (a new appointment, a contact) has Done on the
  right softkey and Cancel on the left, and nothing is kept until Done.
- Deleting asks once, in place, never in a pop-up box: the control that
  deletes changes its own words for the next tap (an editor's Delete row
  reads "Tap again to delete"; a note's Delete softkey reads "Delete?"),
  and any other tap takes the question away.
- An empty list says what it is for and how to add the first one, in
  secondary text, in a panel.
- Motion: pages slide with the pen and settle in under 200 ms. Version 2
  adds feedback motion, each 150-250 ms and started only by the user's
  own act: a tick fills and the row slides to the done group; a sheet
  rises over the dimmed screen; a month zooms into the day tapped and back
  out. Every frame meets the 33/45 ms rule.

## Icons and pictures

- The Frutiger Aero glass set of [icon-brief.md](icon-brief.md) for apps
  in the Start menu, Programs and the task switcher.
- **Inside an app, pictures are used where they mean something:** a
  person's photo or initials, the weather icon on a calendar day (the
  Weather app's own icons), a list's colour dot, handwriting. Controls are
  drawn marks (chevron, tick, plus, flag, pin, bell, repeat) made once as
  pictures at their size; a word is used where no mark is the convention.
- State is a badge over a base icon (a check, a warning).

## One way into every app's menu and settings (R412, the ruling 2026-11-25)

The pick was design A (ui-preview `r412-menu-a-drop`) and the rest of the
recommendations. Survey and reasons: `xtask/src/menu_mockups.rs` (Windows
Mobile's Menu softkey, Android's three dots, iOS's "...", Windows 11's
See more).

- **The three dots**: at the right of every app's band, `menu::MORE`
  (`Rect(MARGIN + WIDE - 52, BAND_TOP + 10, 52, 40)`); since R468 a glyph,
  lit with the blue glow only while pressed or open. Reached by the D-pad
  like any key.
- **Its menu** hangs from the band as one glass panel of rows (a word and
  a line under each, hairlines between): the screen's own actions first,
  then always **Settings**, then **About**, last. No scrim (R468); a tap
  outside or Back closes it. The softkeys keep their Windows Mobile jobs.
- Every app's old way in moves onto it: Contacts' bare dots, Notes' Menu
  softkey, Calendar's CALENDARS word; Tasks and Calculator get one.
- **Settings**: one kit page layout for every app (ui-preview
  `r412-settings-page`): a large title, sections in spaced capitals, rows
  of name, value and chevron, applied as they change (no Save).
- **About**: the app's version and credits, the same layout.
- **Lists** (R414): one kit kinetic list in every app, following the
  stylus 1:1, flung and rubber-banded (the shell's motion.rs feel), moved
  on the 2700G with only the newly shown rows drawn.

## One app frame (R469, approval 2026-12-03)

The user on the five apps with R468's menu. Found: this page had asked
since version 2 for every home to open with the large title band, and none
did; each opened its own way, so the dots landed on different things; lists
were pills in some apps and grouped in others; views were foot tabs in two,
chips in one, none in two; homes packed past the foot tabs. The fix makes
the frame the kit's, so an app can't drift:

- **The band** (`kit::large_title` at `kit::BAND_TOP`): the name, one live
  line that says what matters now ("4 to do · 1 late", "Seattle · Partly
  cloudy, rain at 3 PM"), the three dots at its right. Title and line are
  cut to leave the dots their room. Weather has it too (the shell draws it
  with the same kit parts): its live line is the place (its menu), a dot
  for each place and the sky's summary sentence (the pick 2026-12-03: out
  of Now's strip, so Now fits with nothing cut); an alert in force is a
  chip on the title row, after the name.
- **Weather opens in one gliding motion** (R470, the user on the X51v
  2026-12-03, replacing R469's two steps): from Today's card, Reveal's
  window grows while the band and the page glide down 42 px with it, from
  where the card was to their place, on the window's own ease, from rest
  and to rest, ending as the window is whole; the backdrop and the tabs
  still. Rule 0: iOS and Android zoom the whole app as one picture,
  backdrop included; R469 held the app still and then settled it in a
  second motion (the user: two motions where one was wanted). Ours, on the
  planes from the first refresh: the page sits on the video layer, its
  window clipped to Reveal's and lifted (no drawing), and screen 0 draws
  only inside the window (its new edges and the band's rows), one commit a
  refresh; Today stays on screen round it, so nothing is composed ahead
  (the 600 KB app picture and its compose at each tap gone) and nothing is
  handed over at the end.
- **The menu** hangs from the band (`menu::Menu`): one glass panel of rows,
  no scrim, the dots a glyph lit only while it is open (R468, the pick A).
  The screen's actions, then Settings, then About. A tap off it closes it
  and does nothing else.
- **The content** lies in `kit::CONTENT`. A long text is cut with "..", a
  long list scrolls (a row past the search field or the tabs shows the
  part not under them, still or moving: `List::shows`, R471), a page
  too tall for it scrolls; nothing reaches the tabs or the band.
- **Lists are grouped cards** (`kit::group`, `group_row`, `row_words`): rows
  in one glass card with hairlines, a title, a note under it and a value at
  the right, each cut to its room.
- **Views are foot tabs** (`kit::foot_tabs`): Tasks' Today and Lists,
  Contacts' All and Favorites, Calculator's six modes, Weather's four
  pages.
- **The check**: `kit::clipped_text` reads each text's real glyph ink
  against what holds it (its card, its clip, the content box, the tabs).
  `cargo xtask ui-preview` prints every clipped text; the shell's and the
  kit's tests fail on one. Rule 0: iOS and Android give each app a large
  title and trust the designer; WM5 clipped nothing. Ours makes a cut word
  a failed render, before testing showed it.

**Every new app follows this frame**: its home opens with the band, its
menu is the band's, its views are foot tabs, its lists grouped cards.

## Back and the main action, the same in every app (R867, R865; approval 2026-12-18)

The user, with a picture of Calendar's softkeys ("Today" left, "New"
right); on the rule below.

Found first: iOS puts Back top-left with the last screen's name, Android
has one system Back (and since Android 12 Back on an app's first screen
sends it to the background instead of closing it), Windows 10 a title-bar
arrow, Windows Phone a Back key, Windows Mobile an "ok" top-right. Ours
keeps Windows Mobile's two softkeys and gives each one job for good:

- **Left softkey: Back, on every screen of every app.** One step up;
  on an app's main screen it minimizes the app (kept alive, as the
  minimize button). Nothing else ever goes there.
- **Right softkey: the screen's one main action**, by a fixed list of
  words: **New** (a list you add to), **Edit** (a thing you view),
  **Save** (an editor; Back leaves it, asking first if anything changed),
  **Send** (a message), **Play / Pause** (Music), **Done** (settings and
  pickers). A screen with none leaves it empty. A new word joins the list
  here before any app uses it. Added in the audit (Claude's call, the
  owner's delegation 2026-11-30: each is its screen's one job and no word
  above says it): **Copy** (Calculator's result), **Find** (a search
  screen), **Scan** (Wireless: networks or devices looked for again),
  **Delete** (a confirmation that deletes; Back is its no),
  **Refresh** (Weather and its station: the forecast fetched again;
  added 2026-12-18 when Weather took the rule, its old right softkey
  "Menu" now the band's three dots alone), **Full screen** (Videos, in
  the mock-up the owner picked, 2026-12-25), **Sync** (LegacySync's app:
  sync now, the owner's pick 2026-12-25,
  [legacysync-app.md](legacysync-app.md)), **Open** (File Explorer: the
  thing the D-pad is on, in the picked picture D, 2026-12-28,
  [files-rule0.md](files-rule0.md)).

Built 2026-12-18 in every app (Calendar, Contacts, Tasks, Settings,
Wireless, Music, Calculator, Notes): Cancel became Back, Add and Set
became New and Done, Calendar's Today went to its ⋯ menu as "Go to today",
Wireless's Scan moved right, Settings' wallpaper pages put Back (drop the
draft) left and Done right, Music's destination-named Back ("Albums", "Now
Playing") became Back and its right softkey Play or Pause, its menu the ⋯
on every page. The title bar's minimize and X are built (the shell's
`Target::Minimize`, `Target::CloseApp`), three looks drawn for the pick.
Still to build: an editor's Back asks first when something changed (today
it drops the changes as Cancel did).
- **Everything else is in the three-dot menu** (top right, R412); a
  softkey never repeats a tab or a button already on the screen.
- **The title bar's right end:** minimize and X (R865: X ends the app,
  Music's music with it; minimize keeps it, its music playing). Their
  look is the pick from mock-ups.

Every app is audited against this, D-pad and stylus both.

## What an app must not do

- Draw its own title bar, softkey bar or keyboard.
- Open its home without the band, or draw anything past `kit::CONTENT`
  (R469).
- Add a colour, a font or a size that isn't on this page (add it here
  first, with its reason).
- Ship with less than its plan: the rules gate's rule 6 holds each app's
  build to its sheet's build list ([app-scope.md](app-scope.md)).
- Put work in the touch path (principles.md P1): lists are sorted and
  searched when the data changes, not while the pen moves.
