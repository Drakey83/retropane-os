# Showing that more scrolls in (R809)

The owner, 2026-12-15 (kit os-0038, the Applications card and Music's Now
Playing running off the bottom): "everything should fit on the page even if
you can keep scrolling under it, there should be some visual representation
that you can keep scrolling though ... please reaserch this and come up with
some mockups." And the rule that followed (ui.md, "Everything fits its
page"): nothing falls off the bottom of any app or card.

## What the platforms do (read 2026-12-15)

- **Android (AOSP, `ViewConfiguration.java`, `ScrollView.java`):** a
  fading edge, 12 dp (`FADING_EDGE_LENGTH`), drawn only on a side with more
  content: its strength is the content left past the edge over the fade's
  length (`getBottomFadingEdgeStrength`: `span / length`, 1.0 once 12 dp or
  more remain), so it fades out exactly as the end arrives. Scroll bars 4 dp
  (`SCROLL_BAR_SIZE`), shown while moving and faded 250 ms
  (`SCROLL_BAR_FADE_DURATION`) after a 300 ms wait
  (`SCROLL_BAR_DEFAULT_DELAY`).
  https://android.googlesource.com/platform/frameworks/base/+/refs/heads/main/core/java/android/view/ViewConfiguration.java
  https://android.googlesource.com/platform/frameworks/base/+/refs/heads/main/core/java/android/widget/ScrollView.java
- **Apple (HIG, Scroll views):** the scroll indicator is translucent and
  typically appears only after scrolling starts, so the HIG says to make
  scrollable content apparent another way, naming partial content at the
  view's edge as the cue; scroll edge effects separate floating bars from
  content behind them, not decoration.
  https://developer.apple.com/design/human-interface-guidelines/scroll-views
- **Microsoft Fluent (WinUI scroll viewer):** a thin panning indicator
  appears when the region is scrolled by touch, showing the position; it
  becomes the full scroll bar under a mouse or pen.
  https://learn.microsoft.com/en-us/windows/apps/develop/ui/controls/scroll-controls
- **Material 3 (Dialogs):** most content should avoid scrolling; when it
  must, title and buttons stay pinned, the content scrolls between them
  (optional dividers mark the edges).
  https://m3.material.io/components/dialogs/guidelines
- **Windows Mobile 5/6:** a classic always-visible scroll bar on the right
  (no Microsoft source fetched this time; from the device itself).

## Rule 0: ours

Each platform's cue alone has a cost on this screen: Android's fade dims
real content; Apple's peek depends on where a row happens to fall; a scroll
bar that hides at rest says nothing at rest; Windows Mobile's always-on bar
takes width. Ours combines what works: the page rests on whole rows (the
rule), so nothing is ever cut, and the more-below cue is drawn in the
glass's own language at the page's bottom edge, its strength following
the content left (Android's measured ramp, so it is gone exactly at the
end), with a thin position bar while moving (Fluent's indicator). The
mock-ups show the cue's variants for the owner's pick, both looks.

## The owner's pick and what was built (2026-12-15)

He picked **B**: whole rows, and what comes next named on a small glass key
under them. Built once, in `List::close` (apps/api/src/scroll.rs), so every
scrolling page of every program has it and a new one can't leave it out:

- **At rest with more below**, the window ends on the last whole row and the
  key under it carries the next section's words and an arrow. A tap on it
  moves on by what was shown. At the page's end the key goes.
- **No page says where its rows are.** The end is found from the commands the
  page has just drawn (`Frame::list_rest`): a row's glass covers its words,
  so nothing is cut that was drawn as one piece. A card taller than 132 rows
  is cut between its own rows; a heading never ends a window alone.
- **Moving costs what it did:** nothing but the rows is drawn in a drag.
- **The D-pad** stops its row above the key (`foot`), never under it.
- Held by a test that rests Settings at every seventh row of its length and
  by each program's walk of its targets.

Where it beats the originals: Windows Mobile's bar and Android's fade say
only that there is more; this says what, cuts nothing, and is a target.

- **A small line right under a title is its row's** (a song and its artist):
  the cut never falls between them.

## No edge is a hard line (2026-12-16)

The owner, on a picture of Music's Lists: "i want this hard line to fade
out in any situation that it is present, i know it means you can keep
scrolling but it looks broken". The window ended on the last whole row, so
a card that goes on was cut straight across.

- **Vendor / textbook:** Android dims the window's last 12 dp by drawing
  the whole view into an off-screen layer and masking it (its measured ramp
  is above); iOS masks or blurs the content under its bars. Both fade the
  words at rest too, and pay for a layer the window's size every frame.
- **Ours:** what is under everything is already held by each renderer, so
  an edge is faded by laying the page back over it (`Cmd::Fade`), 32 rows at
  most, as many as have gone past the edge: nothing pops in as a drag
  starts. At the top as at the bottom.
  - **Moving**, the 3D core lays the backdrop texture it holds for the list
    over the edge, its alpha on the quad's corners: no row drawn, nothing
    stored, no off-screen layer.
  - **The 2D engine** makes it from four blits and one small ramp: the page
    copied aside and darkened to its share of each row, the drawn rows
    darkened to the rest, the two added. No pixel passes through the CPU.
  - **At rest** pick B stands: the last whole row ends the words and the key
    names what comes next. Only the card's glass runs on past it, behind the
    key, and fades there: no word is ever half shown.
- **Why it wins:** Android's look without its dimmed words or its layer, on
  a chip twenty years older, with the key he picked unchanged.
- **One place:** `List::close`, so every list of every app has it.
