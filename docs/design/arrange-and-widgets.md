# Rearranging pages, and Classic's widgets (R1146)

2026-12-25.

**Designed only: nothing here is built until the user picks.** This page
was written before the first mock-up. The looking was web searches (help
pages, source listings, old manuals read in part, not whole), so it is
partial.

## What is already decided or built (not asked again)

| Thing | State |
|---|---|
| Modern's ring: Today, Games, Applications, Music, Videos, Pictures, Agenda, System | Order fixed in code (`rp_app::system::RING_PAGES`, `rp_ring::PAGES` = 8). SPB's "reordered, hidden" pages are listed in [spb-pages.md](spb-pages.md) and never built |
| Today's one card slot (Agenda, Wireless) | Its order and switches are already in Settings > Today's cards (R665) |
| **Classic's side pages (R811)** | **Picked 2026-12-15 (A, dots in the softkey bar) and built** ([classic-pages.md](classic-pages.md)): five pages at most, swipe, the D-pad past the last icon with its row kept, an icon carried to an edge for 600 ms makes a page. Not yet seen on the X51v |
| Moving an icon | Built: hold and drag, the others make room (C9 A); Move in its menu for the D-pad |
| Classic's weather: large, small, a gadget column, hidden (C5) | Built; the column's four gadgets are fixed |
| Music's line | Built; can be added by hand (R810) |

**The gaps the words point at.** With one page there are no dots, and
nothing tells you a second page can exist: the only ways in are Edit Today >
Pages, or carrying an icon to the edge. Side pages hold icons only, never a
widget. Widgets sit in fixed places, in fixed sizes, with no options.

## What others do (findings, not the answer)

### Moving things

| Who | How | What is wrong with it |
|---|---|---|
| iPhone | Hold until everything jiggles; drag; to the edge for the next page; the dots open small pictures of every page, to hide or (iOS 15 on) reorder them [1][2] | Two separate modes; the jiggle draws every icon every frame for as long as you edit |
| Android's launcher | Hold and drag; the others move aside after a 650 ms wait, over 150 ms [3][4]; while dragging, the next page's edge shows [5]; keyboards got their own pick up, arrows, drop [6] | The wait is there because a finger hides what it covers and wanders. A stylus does neither |
| Wear OS tiles | Hold a tile, drag it left or right [7] | One at a time: far moves are slow |
| SPB Shell 3D | Pages named, colored, reordered, hidden (spb-pages.md) | Done in a list, away from the ring |
| Web accessibility | Every drag needs a way without dragging [8]; pick up, arrows, drop, Escape puts it back [9] | Usually added afterwards |

### Widgets

| Who | How | What is wrong with it |
|---|---|---|
| **Vista's Sidebar** | A gallery window; point at a gadget and an X and a wrench appear [10][11]; drag it off the bar onto the desktop; opacity for each [12]. Docked, one was at most 130 px wide [13] | Every gadget was a web page running its own script, always. Microsoft dropped them in Windows 8 [14] |
| Vista's own set | Calendar, Clock, Contacts, CPU Meter, Currency, Feed Headlines, Notes, Picture Puzzle, Slide Show, Stocks, Weather [14] (other sources count 10 or 13) | Four of the eleven are nothing without a network |
| Windows 11 | A menu on each: Small, Medium, Large, Customize [15] | A board of its own, not the desktop |
| iPhone | Slide between sizes while adding; hold for its menu, sizes and Edit Widget [16]; several stacked in one place [17] | Three or four fixed sizes (a good idea: they always fit) |
| Android | Hold, let go, drag the dots on its frame [18]; plus and minus keys being tried [19] | Any size at all, so every widget has to survive every size |

## Rule 0: ours, and why it wins

- **One grid for icons and widgets.** Classic's page is exactly 4 x 6 icon
  cells of 120 x 94 px. A widget takes whole cells: **strip** 4 x 1,
  **small** 2 x 2, **wide** 4 x 2, **large** 4 x 4. So an icon fits anywhere
  a widget came from, nothing is ever half off the page, and no widget has to
  survive a size it wasn't drawn for.
- **The others make room at once.** No 650 ms wait: a stylus hides nothing.
  They move when the carried thing's middle crosses theirs, on the ring's own
  spring (98% there in 250 ms, `rp_ring::motion::OMEGA`), so all motion in
  the OS has one feel. No jiggle: at rest, editing draws nothing.
- **The same moves on the D-pad, designed first.** Hold Enter to pick up, the
  arrows to move, Enter to drop. Back puts it where it was. The stylus gets
  the same undo: drop it on the softkey that says Cancel.
- **Moving is pictures only.** The ring's faces and a page's picture are
  already in memory; lifting a card changes one of about 25 quads, and
  Classic's turn is the frame's own commands moved aside. Nothing is loaded,
  decoded or laid out again during a drag.
- **Widgets are ours, not scripts.** Each is drawn by the Classic program
  from what the OS already knows, only when a value on screen changes. That
  is Vista's idea without the cost or the hole that ended it. (Windows
  Mobile's own Today plug-ins join later, ADR-0016.)

## The four questions

Costs below are **estimates** made from the parts that exist (Classic's whole
program is about 57 KB); nothing was built or measured. Kit 20's size is the
yardstick, not a wall ("Picked", below): small and clever first, and what
still goes over is its own case for the user.

### 1. Modern: the cards' order

All three start the same way: hold a card in the carousel for half a second
(or hold Enter, or the Edit softkey). The order is 8 bytes in the settings.

- **A, on the ring.** The card rises out of the ring toward you; the others
  close up. Drag it round; near a side the ring turns under it. *For:* you
  never leave the carousel. *Against:* the far side is four steps away.
- **B, the ring unrolls.** The eight cards fly from the ring to a wall of
  three by three, every one in sight. Drag one anywhere; the rest flow round
  it; Done rolls them back up. *For:* any place in one move, no waiting at an
  edge, the D-pad goes four ways. *Against:* the cards are small.
- **C, a row.** The ring straightens to one row, the held card lifted over
  it. *For:* the cards stay large. *Against:* three in sight, so it scrolls.

Estimate: 5 to 8 KB of code each, B the most; no new pictures (the faces are
there), under 1 KB of RAM.

**PICKED 2026-12-25: A, on the ring**, with the reflection as fixed. Of the first
animation the user liked all but the reflection, which as the card is picked up and
put down. The rule for the build: a reflection is never switched on or off. A lifted
card's slides down the floor as far as the card has risen and grows fainter, and
comes back up to meet the card as it lands; a side card's fades as it turns edge on.
It is the same quad the ring already draws, so it adds no quad.

### 2. Classic: getting to more pages

The dots, the swipe and the D-pad's edge stay as the user picked them. The
question is how a new page is found, and how pages are kept in order.

- **A, there is always one more.** Swipe or press past the last page and an
  empty one is there, with two keys: Add icons, Add a widget. Leave it empty
  and it is gone.
- **B, the page wall.** Tap the dots (or Down to them and Enter): every page
  as a small live picture. Drag to reorder, X to remove, New page at the end.
- **C, edge tabs.** A thin glass tab at each side. Press past the last icon
  and it slides out with a picture of what is there; press again to go. Drop
  an icon on the tab to send it.

Estimate: A 2 KB; B 5 KB and its small pictures made when it opens (about
70 KB of RAM while it is up); C 3 KB.

### 3. Classic: the widget system

- **A, Vista's.** A gallery window of live gadgets. On the desktop a chosen
  gadget has Vista's strip beside it: X, options, size, a grip. Its options
  open in a small glass window.
- **B, the phone's.** The page steps back and a tray of widgets comes up from
  the foot; drag one onto the page. A chosen widget has a frame with a corner
  to pull; its options are a sheet at the foot, the widget live above it.
- **C, the Sidebar.** A dark glass bar down one side of any page, gadgets
  stacked in it, a plus at its head. Options fly out beside the gadget.

Estimate: 12 to 18 KB of code for the system; 8 bytes kept for each widget
placed; a widget draws from commands, so it holds no picture of itself unless
it shows a photo.

### 4. More widgets

| Widget | Vista had it | Needs |
|---|---|---|
| Clock | yes | nothing |
| Calendar: the month, today marked | yes | nothing |
| Next up: today's appointments | | nothing |
| Tasks due | | nothing |
| Notes: the last one, or one you pin | yes | nothing |
| Meters: processor and memory | yes | nothing |
| Battery: level, time left | | nothing |
| Timer and stopwatch | one source lists it | nothing |
| Favorite contacts | yes | nothing (their photos: the card) |
| Wireless: networks and devices, on and off | | nothing |
| Storage: space left | | nothing |
| Picture puzzle | yes | nothing (your own photo: the card) |
| Slide show | yes | a card with pictures |
| Music: the cover, the song, its keys | | a card with songs, or the PC for Spotify |
| Game: the last one played, Play | | a card with the game |
| Weather, wide and small | yes | a network, now and then |
| Radar map | | a network |
| Radio: your stations | | a network |
| Headlines | yes | a network |
| Money: exchange rates | yes | a network |

Twelve of the twenty work with nothing else. Stocks is left out: it needs a
paid or keyed service. The question for the user is the look:

- **A, instruments:** black glass gauges and a dial, Vista's own gadgets
  grown up.
- **B, large type:** the glass the OS has, one big number or word each.
- **C, photographs:** each widget a photo or cover under glass, the words in
  the dark at its foot, as the Music pages.

Estimate: 1 to 2 KB of code a widget. A adds about 60 KB of baked glass in
ROM; B nothing; C nothing in ROM and up to 80 KB of RAM for each photo shown.

## Picked (2026-12-25)

for question 1, then (the widget being moved) for the other three:

1. **Modern's cards: A, on the ring**, the reflection moving with its card.
2. **Classic's pages: A, there is always one more**, with **B, the page
   wall**, behind a tap on the dots.
3. **Widgets: A, Vista's way**: the gallery, the strip beside a chosen
   widget, the options window. The move is the animation the user liked:
   the widget lifts with its shadow and glow, the place it will land is
   outlined, the others slide over once it is half way across them, and it
   settles into its cells.
4. **The look: A, instruments**, dials and gauges under glass.

Order to build (Claude's call), for the kit after kit 20, all of it in one kit: 1, as it stands
alone; then the widgets' saved places on every page, which the rest needs; the move and the
always-one-more page; the gallery, strip and options; the page wall; then the widgets, the twelve
that need nothing first. By the estimates above about 105 to 135 KB of ROM with all twenty. Kit
20's size is the yardstick, not a wall (2026-12-25: discipline, and the budget raised case by case
where it makes the OS better): the small, clever way first, each part's cost measured and stated,
and what still goes over is brought to the user as its own case with its number. All of it stays in
ROM with no card in, and no feature is removed for it. Not settled by a pick: whether a widget can
be pulled to size by its corner (3B); 3A sizes by the strip's key.

## Where the build stands

Written on `claude/arrange-pages-widgets-89bf36`, cut from kit 20's code
(`c7a9c17b9`) and not part of kit 20. PC tests only until kit 20 is
through: no emulator run, full check or image yet, so no size and no frame
rate is known, and nothing here has run on the X51v.

1. **The ring's order: written.** Hold a card half a second (or Edit, or hold
   Enter), carry it round, let go. Done keeps it, Cancel or Esc puts it back.
   The order is one 4-byte record in the settings. The pages' swipe, their
   dots and Left and Right from Today follow the same order. The carousel's
   softkeys are Open and Edit as in the picture the user picked, so its old
   Today key is gone: Today is its own card, or the Home button. The shadow
   has a texture of its own (2 KB): made from the glow's it showed a bright
   gap round the card on the light stage, seen in the PC's model of the 3D
   core.
2. **Classic's grid, the move, one more page: written.** A page is 4 x 6
   cells and exactly its window, so the desktop no longer scrolls: an icon
   with no room goes on the next page. Moved by the stylus or by the arrows,
   to any page, with Done and Cancel. A widget carried over another swaps
   places with it once it is half way across. What was arranged before the
   grid comes back as it looked (its weather size, W3's column as four
   tiles, its side pages). Kept: at most 387 bytes. The small icon size
   keeps the four columns, its pictures smaller.
3. **The gallery and the strip: written.** Edit Today, Add a widget (or the
   empty page's key). The strip stands on the widget's own right side, or
   beside a tile, so no other widget's words are under it. The menu's old
   Weather widget and Music player rows are gone: the gallery adds, the X
   removes. The page wall (2B): a tap on the dots, or Down to them and
   Enter. Drag a page to move it, X removes it (its icons go to the first
   page with room, its widgets go), New page at the end.
4. **The options window: written.** The strip's third key or the right
   softkey, for a widget with a choice: Clock dial or digits, Calendar month
   or day, Battery, Memory and Storage gauge or digits, Notes newest or
   pinned. The choice shows at once; Save keeps it, Cancel undoes it.
5. **The widgets: fifteen written**, the twelve that need nothing among them:
   Clock, Calendar, Weather, Music, Next up, Tasks, Notes, Favorite contacts,
   Timer, Battery, Memory, Storage, Wireless, Picture puzzle, Owner.
   - The dials are painted by whole numbers when their value changes: no art
     in ROM (the estimate was 60 KB). RAM: 97 KB for the clock's picture,
     70 KB for each of three gauges, 31 KB for the puzzle, and as much again
     in the frozen store, which is sized from the same list.
   - The clock has no second hand: it would draw the screen all the time.
   - The timer is one record in the organizer's hidden Alarms calendar, so it
     rings from standby and nothing runs while it waits. No stopwatch.
   - Memory and Storage share one question to the OS: the memory every ten
     minutes, the card counted once a day.
   - The puzzle is the chosen wallpaper in nine pieces (the wallpaper has no
     small picture kept, so the built-in one). With no tile file to read, its
     pieces are numbered glass.
   - Right goes from a widget into its own keys (Music, Timer, Wireless, the
     puzzle); an arrow with no key that way comes out again.

6. **The slide show: written 2026-12-28.** Small and wide, the card's own
   pictures under the glass of the picture the user picked; tap opens
   Pictures. A camera's picture is some 20 s of CPU to read (4 MB at the 5 us
   a byte measured in today-0115), so it changes by the hour on the battery,
   by five minutes in the dock, or by the day (its options), reads nothing off
   its own page and nothing while anything moves. Its slots are lent, none its
   own. PC tests only.

**Not written:** Game, Radar map, Radio, Headlines and Money; the processor half of
Meters (the OS keeps no figure of it, and a moving meter would draw all the time); the
stopwatch; a photo of the in the puzzle; sizing by a pulled corner (3B, not picked).
Radio needs its station list there, Radar the shell's own map; Headlines and Money need a
service to be chosen.

Pictures of the built screens: `RP_PREVIEW_ONLY=r1146-built cargo xtask
ui-preview`, in `target/ui-preview`.

## The mock-ups

`RP_PREVIEW_ONLY=arrange- cargo xtask ui-preview` (with
`RP_PREVIEW_PHOTOS=<folder>`), the same for `ring-`, then
`tools/mockups/arrange_sheets.py`: sheets and animations in
`target/arrange`. The animations run at 17 to 25 frames a second because of
the file format; none has run on the X51v, so nothing here is a frame rate. Classic's screens are the shell's own
renderer; the ring's frames are its real pages placed by the ring's own
geometry, as every carousel mock-up before (`carousel_light.py`). The
photographs come from outside the repository and none is kept here, so the
sheets themselves stay in `target/`.

## Sources

1. https://support.apple.com/en-ae/108307
2. https://support.apple.com/en-az/108324
3. https://android.googlesource.com/platform/packages/apps/Launcher3/+/master/src/com/android/launcher3/Workspace.java
4. https://android.googlesource.com/platform/packages/apps/Launcher3/+/master/src/com/android/launcher3/CellLayout.java
5. https://gitlab.e.foundation/e/os/BlissLauncher3/-/commit/3186fbaed4ef7970a06fadb6319c852f94d98fc1 (one of several fork commits the search returned; which one holds the line was not checked)
6. https://gerrit.omnirom.org/plugins/gitiles/android_packages_apps_Launcher3/+/a4647b681fcdd270f22708c6e0400638eb40fdf5%5E%21
7. https://techcrunch.com/2019/05/01/googles-wear-os-gets-tiles
8. https://www.w3.org/WAI/WCAG22/Understanding/dragging-movements
9. https://medium.com/salesforce-ux/4-major-patterns-for-accessible-drag-and-drop-1d43f64ebf09
10. https://flylib.com/books/en/4.301.1.80/1/
11. https://www.gocomputertraining.com/windows-vista-gadgets.html
12. https://itprotoday.com/windows-vista-feature-focus-windows-sidebar
13. https://learn.microsoft.com/en-us/previous-versions/windows/desktop/sidebar/-sidebar-overview-gdo
14. https://en.wikipedia.org/wiki/Microsoft_Gadgets
15. https://support.microsoft.com/en-us/help/5005227
16. https://tech.yahoo.com/phones/articles/add-remove-widgets-home-screen-183015160.html
17. https://support.apple.com/en-is/118610
18. https://support.google.com/android/answer/9450271?hl=en-GB
19. https://www.androidauthority.com/widget-resizing-3633307/
