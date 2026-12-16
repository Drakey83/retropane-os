# Classic's side pages (R811)

Part of [classic-desktop.md](classic-desktop.md). Research done 2026-12-15;
the owner picked **A** (dots in the softkey bar) the same day; built and held
by tests, not yet seen on the X51v.

The owner, 2026-12-15 (kit os-0038): "classi mode should be able to create
multiple pages to the left and right of the main page, to house icons",
"that you should be able to navigat to through the dpad or swipe to with
left and right swipe".

This changes one line of classic-desktop.md's table: Classic had no gesture
beyond tap, drag and hold. The owner's words add the left and right swipe on
the desktop.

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

## The three looks shown

How the pages show themselves: **A (picked)** dots in the softkey bar's middle;
**B** the neighbor's edge peeking in; **C** small glass arrows at the sides.
