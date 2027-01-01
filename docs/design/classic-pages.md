# Classic's side pages (R811)

Part of [classic-desktop.md](classic-desktop.md). Research done 2026-12-15;
the pick was **A** (dots in the softkey bar) the same day; built and held by
tests, not yet seen on the X51v.

2026-12-15 (kit os-0038).

This changes one line of classic-desktop.md's table: Classic had no gesture
beyond tap, drag and hold. The words add the left and right swipe on the
desktop.

## What others do (read 2026-12-15)

- **iPhone:** a new page is made by holding an icon and dragging it to the
  screen's right edge; an icon is moved the same way toward a neighbor's dot;
  a page whose last icon leaves goes away; whole pages are hidden or reordered
  from the dots. Pages are only added at the end, so the first page is always
  the leftmost.
  https://support.apple.com/en-ke/108307 , https://support.apple.com/en-az/108324
- **Android (Launcher3, older mirrors of AOSP; today's source not read):**
  the D-pad crosses pages: Left from the leftmost column goes to the previous
  page's far column (`PREVIOUS_PAGE_RIGHT_COLUMN`), found by a matrix that
  joins the two pages, so the row is kept.
  https://git.replicant.us/replicant/packages_apps_Trebuchet/tree/src/com/android/launcher3/util/FocusLogic.java
- **Windows Mobile 5 and XP:** one desktop, no pages.

## Rule 0: ours

- **The main page stays in the middle**, with pages on both sides (iPhone's
  grow one way only). Home always returns to it.
- **Made two ways:** an icon dragged to either edge and held there, or Edit
  Today's "Add a page on the left / right" for the D-pad, which has no drag.
- **An emptied page goes away** when editing ends; none is left to clear up.
- **The D-pad keeps its row** across a page's edge (Launcher3's rule), and
  Left or Right on a page's outer edge with no neighbor does nothing.
- **A swipe and the D-pad end in the same place**, the page following the
  stylus 1:1 and slid by the 2D engine from pictures kept ready, so a swipe
  draws nothing (target 60 fps, floor 30: the motion rule).
- **Every page fits its screen:** a page holds only whole rows of icons, and
  a full page sends the next icon to a new one. Nothing scrolls.
- **At rest Classic still costs no CPU:** one still picture.

## As built (pick A, 2026-12-15)

- **Up to five pages**, the main one among them with its weather and music
  line; the others hold icons only, up to every icon there is, all on one
  screen. Dots show only when there is more than one page.
- **Swipe:** the page follows the stylus 1:1; let go past 120 px or at over
  400 px/s it goes on, else it falls back, in 220 ms easing out. Past the last
  page it gives a third as far. A stroke begun on the desktop stays the
  desktop's until it lifts, also over a bar.
- **D-pad:** Left and Right walk the icons and over the edge, keeping the row.
- **Made** by Edit Today > Pages (left, right), or by holding a moved icon at
  a side for 600 ms; the new page asks at once what to put on it (Add icons, a
  tick list that fits the page). One page is made per carry, not a row of them.
- **Removed** by Edit Today > Pages (its icons go back to the main page), or by
  itself when empty.
- **Kept** with the arrangement; an older build's record still reads, and a
  damaged pages part brings back the main page alone.
- **The turn is one frame's commands moved aside** (`Frame::shift_from`), glass
  cut at the screen's left as it already was at the top (`Cmd::Panel`'s
  `left`): no second picture of the page is kept, which would cost 600 KB.
- Recordings hold a page part-way with their own tag; older ones still play.

## The cards' games, and an icon where it is let go (2026-12-30, R1466)

Decided 2026-12-30: each game has its own icon on the desktop, as on Windows
XP's, movable to any page, snapping into place or staying where it is let go.

- **What Windows does (the finding):** an installer writes a shortcut to the
  desktop; a program copied there has none, and one that is gone leaves a dead
  one. Auto arrange and Align to grid are ticks in the desktop's menu; with
  Align to grid off an icon lies wherever it was dropped, over another too, and
  ticking it sends every icon to the nearest free place.
- **Ours:** the shell says what is really on the cards. A game new to it gets
  an icon on the main page or the next with room, once: one he takes off stays
  off. A game whose card is out isn't drawn, and its place waits for it.
  Installed programs are in Edit Today > Add icons with the games, not put on
  the desktop unasked.
- **Align to grid** (Edit Today, or hold the desktop) is Windows' switch, on as
  it comes. Off: the icon is left to the pixel (even ones), moves nothing, and
  is drawn and tapped over what it covers; the arrows carry it 12 px a press.
  A widget always stands on the grid. A page never holds more than its cells
  could, so ticking it again always has a place for each.
- **Added and deleted as on Windows** (decided 2026-12-30): hold a file or a
  program in File Explorer (or tick it, then the three dots) and "Send to
  desktop"; Edit Today > Add icons begins with "From File Explorer...". Hold an
  icon, "Delete": the icon goes, never the file or the program. A file has the
  icon of the app that opens it, a program its own. What a file's icon opens is
  looked at as it is tapped, so none opens another file than it was made for
  ([ADR-0045](../adr/0045-file-explorers-door.md), rule 20).
- **Names** too long for a cell stand on two lines, the second cut with "..".
- **Memory:** a game's 48 px icon is a picture the desktop is lent
  (`Pics::alloc_lent`): a program short of room takes it, and it is asked for
  again (the shell keeps it on the card, 2.6 ms each on the X51v). Seven are
  asked for at once. No program has less room for the desktop's games.
- **Kept** in the same settings record: a game by its number (4 bytes), an icon
  off the grid by its place (2 more). Were it ever too much for the record,
  places go to their cells first, then the games are put on anew.

## The three looks shown

How the pages show themselves: **A (picked)** dots in the softkey bar's middle;
**B** the neighbor's edge peeking in; **C** small glass arrows at the sides.
