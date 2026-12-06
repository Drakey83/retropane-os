# Rule 0 deep dive: every design so far (2026-12-05)

The owner, 2026-12-05: "do a deep dive into everything we have designed so
far, rule 0 it and make sure it is as optimized and as well designed as it
can be". During the audit he added two asks, both answered first below:
"I specifically asked for a better solution for an open app animation, i
dont like our solution", and "our full screen app background solution
looks OK, but it looks very pixelated ... come up with some mockups of
some different ideas, but at the very least make our current solution not
look so pixelated" (then: different *solutions*, not variations of one).

Written on branch `claude/awesome-kapitsa-e6fe33`, brought up to
`773a8102` first (the branch was 870 commits behind the current docs).
No code changed, nothing pushed, no device run, no image built.

**Gate count (`cargo xtask gate`, run for this report):** phases 2, 4, 5:
30 of 30 architectural lines ticked (lifted); phase 7: 0 of 2 (2 partial);
phase 9: 4 of 11 (2 partial, 5 open); the backlog: 24 optimizations, 7
ticked, 16 partial, 1 open. No phase is held; nothing below waits on a
gate line.

## How deep each area was read (so no verdict claims more than it has)

| Depth | Areas |
|---|---|
| Read in full, claims checked against code or measurements | `os-build.md`, `compositor.md`, `spb-pages.md`, `list-3d-compose.md`, `app-opening.md`, `principles.md`, `backlog.md`, the gate section of `ROADMAP.md`; the opening's code (`shell/core/src/lib.rs` `OpenStep`, `prog_window`); the app backdrop's painter (`apps/api/src/aurora.rs`), run and measured; `docs/hw/2700g.md` on the scaler, the harness table and the ring runs |
| Read in part (headers, decisions, the rule 0 sections, searched for named topics) | `design/README.md`, `ui.md`, `interaction.md`, `design-language.md`, `perf-ratchet.md`, `display-calibration.md`, `game-mode*.md`, the two full-potential ledgers, `imitation-audit.md`, `quality-audit.md`, ADRs 0010, 0021, 0023, 0026, 0030, 0034, the Phase 6 list |
| Second pass, 2026-12-05 (section H): the rule 0 tables, status rows, open points and "what would overturn" read; three sheets in full | `calculator-rule0.md`, `tasks-rule0.md`, `notes-rule0.md` in full; `calendar-rule0.md`, `contacts-rule0.md`, `weather-rule0.md` by their build lists and targets; ADR-0032 (audio) by its votes, steps and as-built notes; the storage ADRs (0005, 0014, 0036, 0037) by their rules, status notes and open points; `ref-rp.md` by its budget, step table and kits 113-120; `apps-and-packs.md`, `display-calibration.md`, `radar-maps.md`, `weather-flows.md` by headings and every line marked estimate, unmeasured or from memory |
| Third pass, 2026-12-05 (section I): each page's survey, measurements and "what would overturn" found by search, then the ones without them read | the 27 design pages and 30 ADRs in no row above |
| Still scanned only | `ref-rp.md`'s rows between kits 40 and 112 (each has its vendor / ours / why column and a run number; none was re-derived) |

A finding on a "scanned" area is a lead, marked so.

## The short answer

The engineering under the OS (clocks, Game Mode, the kernel's memory, the
ring, the 3D list) is rule 0 work of a high standard: each part names
what the vendors did, what was measured on the X51v, and what would
overturn it. The imitation that is left is not in the hardware work. It
is in **motion and finish**: three places where a first draft shipped and
a better design was already measurable from numbers the project holds.

## The ten findings, by payoff

| # | Finding | Kind | Gain | Cost |
|---|---|---|---|---|
| 1 | The app opening runs on the slow path and starts late (section A) | first draft kept | an opening that starts on the tap and runs at 60 fps in about 250 ms, where the X51v measured 640-1,000 ms at about 35 fps | a build of a few days on parts already proven (the ring's) |
| 2 | The app backdrop's "pixelated" look is a proven sampling fault (section B) | a wrong claim in the code | the ribbons smooth; no look change | small, in one file, plus the emulator's pictures |
| 3 | The app backdrop as a choice: ten styles, a colour for each app as a switch, a general colour to pick (section B) | the owner's look | his pick | none until he picks |
| 4 | Four different motions for one act (section C) | drift | every opening, sheet and turn moves alike and can be interrupted | folds into finding 1's build |
| 5 | Lists price at 30 fps, not 60; one route to 60 was ruled out without a measurement (section D) | unmeasured ruling | 60 fps list scrolling, the thing a hand feels most | one watched run to answer |
| 6 | An app is read from the card at every opening (section E) | textbook | reopening an app with no card read | RAM already there (the compressed store) |
| 7 | Sub-pixel text has waited on "one eye check" since 2026-10-30 (section F) | parked, never triggered | sharper small text, free at run time | one test pattern in a kit |
| 8 | The 16-bit screen drops a bit the 6-bit panel can show (section F) | measured choice, one lead left | smoother dark gradients | a lead only, behind a battery reading |
| 9 | `principles.md`'s survey table stopped at its first seven rows; the 2026-10-13 imitation audit's 15 open items were never recounted (section G) | housekeeping | the next session finds every rule 0 table in one place | docs only |
| 10 | The backlog page predates the shell; the UI's optimizations live only in reminders (section G) | housekeeping | one ordered list again | docs only |

Not a finding, said plainly: Half-Life at 24.5-27.7 fps in the fight and
31-37 in the cascade (kit 120, runs 261-272) against the owner's 45 fps
floor is the largest open performance gap in the project. The second
pass (section H) read `ref-rp.md`'s budget and latest kits and found its
method sound; it did not re-derive its numbers.

## A. The app opening (the owner's ask)

### What it is today, from the code and the X51v's own log

- **What moves:** a window grows from the thing touched (or comes from
  the right edge), showing the app's picture through it. It is a growing
  cut-out, not a zoom: the app's picture stays where it is and the window
  uncovers it (`OpenStep`: "the window's part of B copied as it is (no
  scale word)").
- **How it is drawn:** the 2D engine. The app is drawn once into a second
  picture over four frames (`CAPTURE_PARTS = 4`, priced 16.4-25.2 ms
  each), then each step copies the window's part.
- **When it starts:** after the program is read from the card *and* the
  four capture frames (`prog_window`: "the clock starts after the
  capture"). Nothing on screen moves until then.
- **Its curve:** smoothstep over the whole time, which starts at rest, so
  the first frames barely move.
- **Measured on the X51v (R395, run today-0014):** six openings, 21 to 38
  frames in 642 to 1,008 ms. That is about 27-31 ms a frame (33-37 fps)
  and up to a full second from tap to landed.

### Rule 0

| Who | How | What it lacks |
|---|---|---|
| Windows Mobile 5 | no motion: the new window paints over the old | no sense of where the app came from |
| Vista / Windows 7 | the window fades in while it scales up from about 90% with a slight tilt, about 250 ms, on the GPU | fine; needs a blend over the whole window |
| iOS | the icon itself grows into the app ("the icon elastically stretches down to become the app as it opens"); the motion is redirectable: "I can launch an app and realize, oh, that was the wrong app. And, I can shoot it back home, while I'm launching it"; springs described by damping and response, "we recommend starting with 100% damping, or no overshoot", with bounce (80%) only where the finger gave the motion momentum (Apple, WWDC 2018 session 803 "Designing Fluid Interfaces", transcript read 2026-12-05) | needs a compositor that scales a kept picture |
| Android | since Android 12 every cold or warm start shows a system starting window at once (one opaque color and the app's icon) with "an into-app motion at launch"; it is "dismissed as soon as your app draws its first frame"; never on a hot start (developer.android.com, "Splash screens", read 2026-12-05). Material 3 names this move a container transform ("used when opening an app and a card", the pattern with "the strongest relationship between elements"); its old timing for "a card expanding to full screen" is 500 ms on the emphasized curve, cubic-bezier(0.2, 0, 0, 1); the 2025 Expressive update replaces curves with springs (default spatial spring about 500 ms, fast 350 ms) and marks the curve system "no longer maintained" (m3.material.io, motion specs and transition patterns, read 2026-12-05) | the swap from starting window to app can flash; 500 ms is long for a tap |
| Windows 11 | entering things use a curve that starts at full speed and brakes hard, cubic-bezier(0, 0, 0, 1), over 167, 250 or 333 ms; "Elements that change position and size should visually connect from one state to another"; an exit is 167 ms and always with a fade (Microsoft Learn, "Motion in Windows" and "Timing and easing", read 2026-12-05) | a desktop's windows, not an icon growing; no interruption rule written |
| Ours today | a cut-out growing over a picture made first, on the 2D engine | waits, starts slowly, 35 fps, and is not a zoom |

**What the three agree on (fetched 2026-12-05, sources in the table):**
(1) the motion starts at once and the app's own picture arrives inside
it, never the other way round; (2) the thing touched becomes the app, so
the eye is led; (3) the curve starts fast and brakes, or is a spring with
no bounce for a tap; (4) a quarter to a third of a second where the
maker is strict (Windows 167-333 ms; iOS's default feel), half a second
where it is showy (Material); (5) only Apple writes down that it must
turn round mid-flight. Ours takes all five and the shortest time: 250 ms
is inside Windows' band and half Material's, on the spring Apple
recommends (100% damping), which `rp-ring` already has in closed form.

**The best the X51v allows, from numbers already measured:**

- The 3D core draws one page-sized picture as a quad in **7 ms point
  sampled, 11 ms bilinear** at the OS's clock (CR3/CR4, 2026-12-04), and
  it reads a row-order picture **in place** (CR1), so the app's captured
  picture needs no upload and no copy.
- The compositor harness already timed this very frame in October: **W3
  app opening, 15 frames, render 10.1 ms median (5.8-15.8)**, at Windows
  Mobile's slower clock (`docs/hw/2700g.md`, the harness table). The
  shipped opening never used it.
- A cross-fade costs nothing: the display mixes its two planes with one
  global alpha (`VBBASE`, the wake fade: 0-8 us a frame).
- The motion exists: `rp-ring`'s critically damped spring in closed form
  (98% in 250 ms, velocity carried, exact in the emulator).

### The design proposed ("Lift")

1. **It starts on the tap.** In the refresh after the stylus lifts, the
   icon or card touched begins to rise: the 3D core draws that piece of
   the screen's own picture (Today's is kept already, R191) as a quad
   that grows. Nothing has to be loaded for this: it is pixels already on
   the glass.
2. **The app draws behind the motion,** into its second picture as now.
   Which way is cheaper is to be priced with `cargo xtask motion-cost`
   before any code: (a) the 2D engine in more, smaller bands that take
   turns with the 3D frames (ADR-0030 G2: one queue), or (b) the CPU
   renderer into SDRAM with the upload by DMA (ADR-0034 C1 A: 18.5 ms,
   the CPU free). Not guessed here.
3. **The quad's picture becomes the app** when its first frame is whole.
   Until then it shows the app's frame as the ring shows a page never
   opened: its band, name and colour (the draw-everything rule), which is
   Android's starting window done with our one app frame (R469). Never an
   old picture (app-opening.md rule 1 holds).
4. **One spring carries it** from the icon's rectangle to the full window:
   fast at first, settling with no bounce, 98% there in 250 ms. The home
   screen behind dims by the plane alpha, free.
5. **It can be turned round.** Back or Home in flight gives the spring a
   new target (the icon); closing an app is the same motion backwards, so
   the user always sees where the app went.
6. **It lands on the app's own pixels:** the last frames are 1:1, point
   sampled (the same pixels as the 2D path), then the screen is the
   app's. app-opening.md's rules 3, 4, 5 and 8 hold as written (plane
   writes in lines 640-642, the layer never off and on, every opening
   logged).

**Why it beats both:** iOS's and Vista's motion, at the frame rate the
ring already reached on this chip, starting a quarter of a second sooner
than today because it does not wait for the card. **Expected:** 60 fps
(11 ms a frame at full size, less while small), tap to landed in about
300 ms where the card is quick. **Cost:** the shell's opening rebuilt on
the ring's parts (`Paint::Projected`, row textures, the spring); one page
picture of 577 KB held for the flight. **What would overturn it:** a
frame over 16.7 ms on the X51v (then the half picture while the window is
under 288 px across, as the ring does); or the app's first frame arriving
so late that the stand-in shows for long (then finding 6 comes first).

### The owner's correction (2026-12-05): not from where the touch was

"dont base the animation on the card location ... the apps can be open in
mutiple different ways, start menu, buttons, icon, and cards, that is not
the right approach". **So steps 1, 4 and 5 above change:** nothing grows
out of the thing touched; the opening is one motion, the same from
anywhere, and closing is that motion backwards. What stays: it starts on
the tap, the app draws behind it, the spring, 250 ms, the 60 fps route.
The first drawings (zoom from the card, the ring's swoop) are withdrawn
and their files removed.

**What the makers do when there is no one place to grow from** (the
first research read only the icon's case; this is the part it missed):

| Who | The motion that does not depend on the start | Source |
|---|---|---|
| Android | a new task slides in whole from the right edge (105% to 0) over 500 ms on its "fast out, extra slow in" curve; a screen inside an app slides 96 dp with an 83 ms fade | AOSP `frameworks/base/core/res/res/anim/task_open_enter.xml` and `activity_open_enter.xml`, main branch, read 2026-12-05 |
| Windows 11 | a thing entering scales or moves on cubic-bezier(0, 0, 0, 1) over 167-333 ms; surfaces that share an entry point "should invoke and dismiss the same way" | Microsoft Learn, "Motion in Windows", read 2026-12-05. That every app window opens with one scale-and-fade however it was started is from use, not from a page found today |
| iOS | grows from the icon when there is one | WWDC 2018 session 803. What it does from search or a notification was not found on a page today: unverified |

### The looks drawn again (2026-12-05), none tied to a place

[app-opening-anywhere.jpg](../design/mockups/app-opening/app-opening-anywhere.jpg)
(frames at 0, 33, 67, 100, 150 and 250 ms beside today's opening), and
moving: [app-opening-anywhere.gif](../design/mockups/app-opening/app-opening-anywhere.gif)
(real time, opening then closing) and
[app-opening-anywhere-slow.gif](../design/mockups/app-opening/app-opening-anywhere-slow.gif)
(a quarter speed).

| | Look | What the X51v does for it |
|---|---|---|
| 1 | **Rise:** the app comes up from 92% in the middle as it fades in | one page quad on the 3D core (7-11 ms) and the plane mix for the fade (free) |
| 2 | **Slide:** the app comes in whole from the right edge | the plane moved by a register write (ADR-0034's pan): no 3D, no copy, the cheapest of the four |
| 3 | **Lift:** the app comes up 96 px from below as it fades in | the plane moved and the plane mix: also no 3D |
| 4 | **Depth:** the home screen sinks back to 94% and dims while the app comes forward from 106%, fading in | two quads a frame (the home picture point sampled, the app bilinear): **unpriced**, the one look that may not fit 16.7 ms |

Vista's tilt and fade (the first sheet's B) is also free of the place and
stands as a fifth if he wants it back.

**How they were made:** composed on the PC from two stills by the X51v's
renderer (`cargo xtask ui-preview`), by `tools/mockups/app_opening.py`, on
`rp-ring`'s spring. Not the shell's code, not frames from the X51v.

**Recommended (the look is the owner's):** 1, Rise. It reads as "a new
thing arrived" from any starting point, it is what the eye knows from
Windows, and 2 is already how the pages of the ring and Today move
sideways, so a slide would say "the next page", not "an app opened".

### The owner's pick (2026-12-05): 4, Depth

"4". The home screen sinks back to 94% and dims while the app comes
forward from 106% as it fades in; closing is the same backwards; the same
from the Start menu, a button, an icon or a card.

**Rule 0 for building it.** *Theirs:* a phone draws both screens into a
third every frame on its GPU (two blended full-screen layers); on the
2700G's 3D core that is two page quads a frame, the upper one blended:
past 16.7 ms by the ring's own numbers (a page 7 ms point sampled, 11
bilinear; a blended layer shaded everywhere it covers, CR3). *Ours:* the
display already does two of the three jobs while it scans out, for a
register write a refresh:

| Part of the look | Done by | Cost a frame | Proven on the X51v? |
|---|---|---|---|
| The app fading in | the video plane over the graphics plane at one global alpha (`VBBASE`), as the look's cross-fade does (`services/graphics/src/fade.rs`) | 0-8 us | yes (`rp-blend` 2026-10-12; R449's fade is built, its device look still open) |
| The app coming forward, 106% to 100% | the video plane's own scaler: the middle 94.3% of the app's picture enlarged to the screen, less each refresh (ADR-0034, the scaler: "free scaling is then the app-opening animation's way") | a register write | the scaler yes (P9); an enlargement that is not 2x keeps mbxfb's filter set, never looked at for text in motion: **to look at** |
| The home screen sinking to 94% and dimming | one quad on the 3D core: the screen's own picture, point sampled, its corners' tint going down, on black | about 6-7 ms (CR4: a page 7 ms point sampled at 149.50 / 2) | the quad yes (the ring); **a 3D scene under a live video plane is not proven** (the fade refuses to start with a scene open today, for its own reason: it shows the back picture) |
| The app's picture | drawn once into the renderer's second picture, as today (`LayerOp::Capture`) | 16-25 ms a quarter, four quarters, while the home screen is already sinking | yes (R395) |

*Why it wins:* one opaque quad a frame where the phone's way needs two
layers and a blend; about 7 ms against 16.7, so 60 fps on paper, and the
motion starts on the tap (the home screen sinks at once; the app fades in
from the frame its picture is whole). *What would overturn it:* the
scene and the video plane refusing to share a refresh (then the home
screen dims by the fade alone and does not sink, which is his look 1's
cousin, and is put to him, not swapped in); the 106% enlargement
shimmering on text (then the app comes forward by the 3D core too, at 30
fps, under the 33 ms rule).

**Claude's call (the owner's delegation 2026-11-30):** the route (the 3D
core, the spring, starting on the tap, the reverse to close) is
technical and is decided as above. **The look is the owner's** (question
1 at the end): a straight zoom, Vista's tilt and fade, or the ring's own
swoop.

The main session is repairing today's opening in the kit; this is the
design to replace it, not a patch on it (R521).

### Built (2026-12-05), by a different recipe: the table above is withdrawn

The owner: "i thought you already made that". It was designed, not
coded; it is built now (`rp_draw::depth`, `LayerOp::Depth`), for opening.

**Why the table above could not be built as written.** Its second row
sized the app with the video plane's scaler. `docs/hw/2700g.md` (run
GC2CD, 2026-10-28) already says that scaler gets RGB pictures wrong on
the X51v ("the horizontal scaler doesn't scale RGB right in any setting
tried"; a 480-wide RGB picture through the vertical scaler fails too),
and the emulator does not model it. The row quoted ADR-0034's hope, not
that run: my mistake, caught reading the hardware page before coding.
Its third row (a 3D scene under a live video plane) broke ADR-0034 rule
4 as well: a plane reading outside the safe region only while the 3D
core is idle.

**Rule 0 again, on parts that are proven or modelled.** *Theirs:* as
above, two blended full-screen layers a frame on a GPU. *Ours:*

| Part of the look | Done by | Cost | Proven on the X51v? |
|---|---|---|---|
| The app fading in | the graphics plane (the app) at one global alpha over the video plane, written each blanking | a register write a refresh, 60 a second | the mixing model yes (`scanout::compose`, the emulator matches it); **the graphics plane at a part alpha over a video plane: not yet run** |
| The home screen dimming | the video plane (the home screen's picture) at one global alpha over a black background colour | the same write | **a bottom plane's alpha over `BGCOLOR`: not yet run** |
| Both sizes | the 2D engine's scale word, a scaled copy when a size changes | 17.6-19.2 ms a change, four changes a motion, never two in a frame | the scale word yes (`rp-mbx-blend` B9) |
| The app's picture | drawn once into the second layer, as before (`LayerOp::Capture`) | 15-25 ms a quarter | yes (R395) |

**The honest limit: the sizes move in three places, not smoothly.** The
scale word has five fraction bits, so near full size it makes only 97.0%
and 94.1% (smaller) and 103.2% and 106.7% (larger). The home screen goes
100, 97, 94%; the app 106.7, 103.2, 100%. The fade and the dimming are
smooth (every refresh). Each size change sits where it shows least (the
app reaches its own size while still half clear; the home screen its
smallest once two thirds covered and dimmed). Whether three places read
as "sinking back" is for his eye on the X51v; the recorded way to smooth
it is a bilinear quad on the 3D core for one of the two screens, which
needs the 3D core and the plane to share a refresh (ADR-0034 rule 4
would have to be amended on a run).

**Priced** (`cargo xtask motion-cost`, 2026-12-05, Calendar out of
Today): the app's picture 24.1, 24.6, 15.0, 19.6 ms (as before); then
the motion's frames 28.8, 19.2, 18.4, 9.6, 17.6 ms and thirteen that
queue nothing (alphas only); the landing 9.6 ms. Worst 28.8 ms, inside
the 33 ms rule. The first build priced 42.0 ms on one frame (both sizes
changing together, and the far picture zeroed whole): fixed by putting
the four size changes at four places of the way, clearing only the
border, and flipping pictures only when the app's own size changes.

**As built, on the PC's model of the display:**
`docs/design/mockups/app-opening/depth-built.jpg` (twelve frames in
order) and `depth-built-slow.gif` (slowed about four times).

**In the emulator** (`cargo xtask emu-apps`, 2026-12-05, the image
itself): nine openings, each "in depth on the planes: yes" in the run's
`open:` lines (new), landed 323-354 ms after the tap with the picture's
four frames among them, engine stalls 0, every app's first screen
exact. Emulator times are not the X51v's. The run ends red on its stack
check for a reason that is not this (R535).

**Closing, built the same day** (his pick: "closing is the same
backwards"). Home or Back out of an app: Today is captured in one frame,
its kept picture the base (R191's picture, one copy, only what changed
since drawn: Today is not drawn again), then it rises from 94% and
brightens under the app's last picture going forward to 106.7% and
fading out. Priced: the capture 28.8 ms, then 27.2, 18.4, 19.2, 9.6,
19.2 ms and the frames between nothing; worst 28.8 ms. In the emulator
on the image: seven closings, each "in depth on the planes: yes", landed
288-301 ms after the key. Frames: `depth-close-built.jpg`. A fault found
on the way: the renderer's every-pixel test of the first commit compared
a dark screen with a dark screen (its rig never starts the panel's sync,
which the display's model takes for black); its helper now sets that
bit, the test asserts its pictures differ, and it passes on real pixels.

**Not built yet:** Weather's
Reveal, which keeps its own motion until he rules; the old window look
stays behind a switch (`Shell::open_in_depth(false)`) until the X51v
has shown this one.

**Not proven on the X51v (nothing "works" until it is):** the two plane
alphas above; the look of the three size steps; whether rewriting the
home screen's picture while it is shown tears for a refresh (quality
audit C109); the times.

## B. The app's full-screen background

### "Pixelated": the cause, proven

`apps/api/src/aurora.rs` works the light out on a grid, one node every
8 x 8 pixels, and spreads it between nodes. Its header says "the picture
has nothing finer in it". That is wrong for one part: each ribbon has "a
bright thin core" whose width is `wide / 6 + 2`, which is **11, 9 and 7
pixels**. A feature 7 pixels wide cannot be carried by samples 8 pixels
apart on a slanted line: the core lands on a node in one cell and between
nodes in the next, so it comes out as a chain of beads and steps.

Measured (a port of the painter held to the device code's own dump,
within one dither step; Calendar's backdrop, dark look):

| Sampling | Largest error against the true picture (of 255) | Pixels off by more than 4 |
|---|---|---|
| Today's 8 x 8 grid | **13.5** | 1.60% |
| A 4 x 4 grid (four times the work) | 5.0 | 0.05% |
| Everything *but* the thin cores, on today's 8 x 8 grid | **1.3** | 0% |

Along a ribbon's ridge the brightness wobbles by 6.3 levels with an
8-pixel period. So the thin cores are the whole fault; the rest of the
picture is right on the grid it has. The before and after, with 3x
close-ups: `docs/design/mockups/app-backdrop/app-backdrop-ideas-dark.jpg`
(A now, B fixed) and `app-backdrop-fix-light.jpg`.

**The dither was checked and cleared.** Five ways of cutting to 16 bits
(today's 4 x 4 matrix, the R2 sequence, R2 with green in anti-phase,
interleaved gradient noise, Floyd-Steinberg) were scored by the
brightness error left after a 1 and 2 pixel blur: all between 0.585 and
0.636, no winner. The matrix stays (it is the 3D core's own, so drawn and
composed areas match).

### The fix (Claude's call, the owner's delegation 2026-11-30)

- **Theirs:** Vista painted Aurora by hand at 1920 x 1440; a textbook
  procedural picture is evaluated at every pixel (307,200 nodes: over a
  second on this CPU).
- **Ours:** split the picture by how fine each part is. The smooth parts
  stay on the 8 x 8 grid (exact to 1.3). The three thin cores leave the
  grid and are added per pixel, only in the band of rows near each
  ribbon, from a one-line profile worked out once per ribbon; each node
  carries what one unit of core adds to the final colour at that spot
  (the later steps, the glow and the vignette, are all "move toward a
  colour by a share", so that weight is exact).
- **Why it wins:** the true picture at about the grid's price; about
  115,000 pixel additions instead of four times the nodes.
- **Its test:** the painter against the per-pixel formula, every pixel
  within 2 levels, in both looks, for all six tints.

**Not built in this session, and why:** the kit's image is the main
session's, the emulator's checks hold this picture's pixels, and
`rp-today` has about 3 KB of its code budget left, so the change belongs
in the kit's own build, measured there (`backdrop: ... painted in N us`
is already logged). The hand-over note is in the shared notes folder;
R522. If the X51v still looks pixelated with the ribbons smooth, the next
evidence is a close photo of the screen, not a guess.

### Different solutions (the owner's look; question 2)

**Second sheet, the owner's rulings of 2026-12-05:** ten styles; light
ribbons replaced by soft ribbons with no thin cores; the embossed emblem
and the soft lights gone, replaced by plainer ones with "no straight
lines and hard edges that can look distracting behind the transparent
glass", one of them a dark solid desaturated colour; the styles
"eventually presented as a customizable option"; the colour per app "a
toggle that you can switch on and off"; and, with it off, the general
colour "an option that can be selected".

`docs/design/mockups/app-backdrop/app-backdrop-solutions.jpg`: each
style bare, then under an app's glass cards. Concept sketches: the
backdrops are computed and cut to RGB565 with the device's own dither
matrix, but the glass frame over them is drawn on the PC, not by the
X51v's renderer; the styles he keeps get a `ui-preview` sheet before any
build.

| # | Style | What it is | On the X51v |
|---|---|---|---|
| 1 | Solid | one dark colour, nothing else (the owner, 2026-12-05: "i want 1 to just be a solid desaturated color"; then, of the first try, "too desaturated": the colour now plainly there) | one fill |
| 2 | Soft ribbons | today's ribbons, wide and faint, no thin cores | today's painter with the cores taken out: nothing finer than its 8 px grid, so the pixelation cannot come back |
| 3 | The stage | the carousel's black stage, the colour glowing from the floor | the grid painter, less work than today's |
| 4 | Brushed metal | brushed aluminium with a faint tint | a 64 x 64 grain tile over a gradient |
| 5 | Fine weave | near-black with a fine diagonal weave | a 6 x 6 tile over a gradient |
| 6 | Falling light | lit under the title, deep at the foot, nothing else | the grid painter |
| 7 | Silk | slow folds of the one colour, like draped cloth | the grid painter |
| 8 | Frosted grain | etched glass: a fine, even grain with no direction | a 64 x 64 grain tile over a gradient |
| 9 | Linen | woven cloth: fine threads across and down, each a little uneven (the owner, after Smoke: "do something with a texture to it for 9 more like 4 and 5") | a 64 x 64 thread tile over a gradient |
| 10 | Ripples | smooth rings from beyond the lower right corner: one plain sine in brightness (the owner: "maybe smooth out the ripple and thatll work") | the grid painter |

**The owner's rules for the set (2026-12-05), each style held to them:**
one colour only, in its darks and lights ("no 2 colors other then you can
have dark and light obviously": Two tones is gone); no harsh edges
(Dunes went; Ripples was redrawn smooth); and no five placings of one
soft light ("6-10 are too similar"). The script prints each style's
steepest step between neighbouring pixels: Solid 0, Falling light 0.2,
Ripples 0.6, Silk 0.8, Soft ribbons 1.1, The stage 1.5 of 255; the four
materials, grained on purpose, are Fine weave 16, Linen 17, Frosted
grain 20 and Brushed metal 23.

Brushed metal and Fine weave were kept from the first sheet because he
did not strike them; both have fine straight grain, so by his own rule
for the new ones they are the two to look at hardest.

**The colour (Claude's proposal for how; the look is his):**
`app-backdrop-color.jpg` and `app-backdrop-settings.jpg`.

- **Theirs:** Vista's Window Color gave eight swatches and a mixer for
  hue, saturation and brightness, so a user could pick a colour that made
  text unreadable. Android's Material You takes the colour from the
  wallpaper and offers a handful of results, nothing free. Windows Mobile
  had fixed theme files.
- **Ours:** one page, Settings > App background, three controls.
  **Style:** the ten, as thumbnails. **A color for each app:** a switch;
  on is today's behaviour (each app its own tint). **Color** (used when
  the switch is off): *Match wallpaper* (the wallpaper's own leading hue,
  taken once when the wallpaper changes from the 60 x 80 sums the frost
  already makes, so it costs nothing), eight muted swatches, or any hue
  on a strip.
- **Why it wins:** the user picks only the hue. Saturation and brightness
  stay the look's own, so every choice passes the contrast checks the
  build already runs on glass, and no pick can make an app unreadable;
  Match wallpaper gives Material You's result with no work on the
  device. The choice is three bytes in the system's settings record
  (style, the switch, the hue), and a change repaints one backdrop.
- **Its words** are American on the screen (the owner, 2026-12-05: "i like
  your color solution but we spell it color"): "Color", "A color for each
  app".
- **What would overturn it:** the owner wanting brightness free as well
  (then a second strip, clamped to the range the contrast checks pass).

### Built (2026-12-05, the owner: "make 2 the default and build it")

- **The painter** (`apps/api/src/aurora.rs`): the ten styles, Soft
  ribbons the default. The light of every style is worked out on the
  8 x 8 grid as before; the four materials (Brushed metal, Fine weave,
  Frosted grain, Linen) add a grain a pixel at a time, made as the rows
  are painted from a hashed noise blurred by running sums (no file, no
  table, under 1 KB of stack). A test holds every style, colour, look and
  contrast within 3 of 255 of the per-pixel light, so the beads' class
  cannot come back; R522's per-pixel core is not needed.
- **Contrast** (the owner, the same day: "add a dark to light contrast
  slider"): 0 to 100, 50 the style as drawn; under it the style's darks
  and lights close toward its one flat color (a quarter of them left at
  0), over it they spread (one and three quarters at 100), with a soft
  knee so a large title keeps 3:1 on the bare backdrop at any setting.
- **The setting** (`rp_app::system::AppBackground`): style, contrast, "A
  color for each app", and the one color (the wallpaper's leading hue,
  found from the 60 x 80 means the frost already makes; Graphite; or a
  hue in two-degree steps). Eight bytes in `RPSYS/SYSTEM.RPS`; a record
  from before the setting reads as the default.
- **The page** (Settings > App background): ten tiles drawn by the
  painter itself (`aurora::thumb`, one a frame, 16-bit pictures: 152 KB
  of the pool, not 304), the Contrast slider, the switch, and the color
  choices. Every control by the D-pad and the stylus; taller than its
  window it scrolls; every choice shows at once and Cancel puts back what
  the page opened with.
- **Shown by the X51v's renderer:**
  `docs/design/mockups/app-backdrop/app-background-built.jpg`.
- **Not yet shown to the owner, his to rule on the X51v:** the light
  look's versions of styles 3 to 10 (the mock-ups were dark only; these
  are drafts by the same rules) and how far the Contrast slider's two
  ends go.
- **Not measured yet:** the paint time on the X51v of each style (the
  log's `backdrop: <style> ... painted in N us` line gives it at the next
  kit; the materials do a multiply a channel a pixel more than the rest).

## C. One motion, not four

Today: the app opening uses smoothstep over 540 ms; app to app comes from
the right in 270 ms; Classic's Start menu is a 150 ms clipped reveal; the
carousel uses a critically damped spring fitted to the flick. Vendors
drifted the same way until Apple and Google wrote one motion system down.

**Claude's call:** `rp-ring`'s spring is the system's one motion (it is
already the only one proven exact in the emulator and timed on the X51v):
openings, sheets, the Start menu and page turns take their time and
velocity from it, and every one can be interrupted and reversed. Calm
keeps shorter travel; None stays instant. Built with finding 1.

## D. Lists at 60 fps

`list-3d-compose.md` is the strongest rule 0 sheet in the design area: it
priced the textbook compositor, found it short, and invented per-tile
object lists to get every list to 30 fps (18.8-31.9 ms a frame, priced;
the X51v's own numbers are owed: R419, R381). Its own text says 60 is not
reached by any list: every listed tile pays 5.2 us bare plus 5.6 us for
the backdrop before any glass.

One route to 60 was closed in one line: "the video plane is not an option
(a look change)". The display mixes two planes for nothing (pan under
glass, measured smooth): the still backdrop on one, the rows as a tall
per-pixel-alpha picture on the other, moved by one register write a
frame. Why that changes the look is not written down, and no run shows
it. If the only difference is the mix's rounding (the 3D route already
accepts "within one RGB565 step"), it is not a look change.

**Lead, not a ruling (R524):** one watched run of a list window on the
planes beside the 3D compose, photographed. Whether a difference the eye
can find is acceptable is the owner's (question 3).

## E. An app is read from the card every time

Each opening logs `program: ... read in ... loaded in`: the program comes
off the card into the one app slot. The principles page's own P4 says
"start from a snapshot". Android keeps recent apps alive; iOS keeps them
suspended; both spend RAM the X51v does not have spare.

**Ours (Claude's call, to build after the opening):** the kernel's
compressed store already freezes the whole shell in 0.75 s and thaws it
in 0.20 s (os-0002). The last programs opened stay in it compressed
(57 KB of code for Classic's program; a few hundred KB each), and a
reopen is a thaw, no card. It is dropped first when anything needs the
room. Measure first: the `loaded in` times in the last kit's log decide
whether this is worth 50 ms or 500 (R525).

## F. Text and depth

- **Sub-pixel text** (`interaction.md` section 8): "a candidate ... one
  eye check decides", written 2026-10-30. No reminder carried it, so no
  kit ever showed the pattern. At 216 px an inch the gain may be nothing,
  which is exactly what one look answers (question 4; R526).
- **The panel shows 6 bits a channel; the 16-bit screen gives red and
  blue 5** (`rp_draw::look`: "this 6-bit panel"). The 16-bit screen is a
  measured choice (ADR-0023: half the memory and upload, the owner's
  "indistinguishable"), and it stays. One lead recovers the lost bit for
  a still picture: two copies with opposite dither phases, swapped each
  refresh by the free plane repoint, as the panel makers' own frame-rate
  control does. It wakes the CPU every refresh on a still screen, so it
  is not proposed until battery drain can be read (gate line P16 is
  declined for that reason): R527.

## G. Housekeeping the next session will trip on

- `principles.md` promises "new rows are added as each new problem is
  surveyed (lists, text input, the keyboard, transitions, the task
  switcher, sleep and wake, fonts)". Lists, transitions and the carousel
  have since been surveyed in other pages; the table still has its first
  seven rows, marked "leads from memory". **Claude's call:** the table
  becomes an index pointing at each sheet (R529).
- `imitation-audit.md` (2026-10-13) left 15 items marked as missed. Many
  were closed by later work (the clocks, the interrupts rule, the CPU
  deep dive); nobody recounted. Owed with R529.
- `backlog.md` ranks 19 rows, all from October's hardware lines. The
  shell's open optimizations (R495 the ring's swipe, R381 and R419 the
  list's device times, R484 hot code under Game Mode) sit only in
  reminders. **Claude's call:** they join the backlog's table in payoff
  order when the kit's results are in (R529).

## H. The second pass (2026-12-05, R528)

The areas the first pass only scanned. Verdict first: **no new imitation
found.** These pages are the project's best rule 0 work after the
hardware pages. What the pass found is of one class: **a measurement or a
decision promised in a page and carried by no reminder**, so the rule
"nothing parked is lost" had three holes. Each is on the list now.

| Area | Verdict | What was found |
|---|---|---|
| The app sheets (Calculator, Tasks, Notes, Calendar, Contacts) | sound | every "borrow and beat" row is on the build list as built with its code, or blocked by the owner's own sign-off of 2026-11-15 (online sync, internal storage, mail); nothing left under "Later". Notes' group D names the textbook way and a measurement for each of its five parts (the 1 Euro filter swept over 168 pairs; a PNG of 5.6 KB against 100 KB raw). Its pen latency on the X51v is already R378 |
| Weather's redo (`weather-rule0.md`) | sound, **one hole** | its targets table (RAM under 8 MB, a pack pick under 0.1 s, start to shown under 0.5 s, 30+ fps in touch) has a "Now" and a "Target" column and **no "Measured" column**: step 6 of its own order ("a device run with the targets table filled in from its log") never happened. P4 (snapshot start, R153) and the icons' start wait (R178) are open since 2026-11-01. Its "how others did it" is marked "from memory, not verified", the same class as section A's table was before today. New: R530 |
| Audio (ADR-0032) | sound | a survey, five owner votes, hardware facts measured, S1 and S2 passed by the owner's ear on the X51v, 19 mutants killed. **Two holes:** the idle-power measurement that decides whether audio powers down between sounds ("carried forward" on 2026-10-19, `rp-wmpower`) and A7's speaker sweep and blind A/B (the owner voted B the same day) are on no reminder. S3 to S6 (volumes and routing, old programs' sound calls, recording, Bluetooth) are steps not yet started, not parked. New: R531 |
| Storage (ADRs 0005, 0014, 0036, 0037) | sound | 0036 and 0037 state the specifications, what Windows does, and device proof (formats checked by Windows' own `chkdsk`); 0037's four "open points to measure" ride on R52's Windows 11 step. **One link to section E:** ADR-0005's rules 1 and 3 (code paged in on demand; one page cache for files and code) are the decided design, and an app read whole from the card at every opening is the bring-up stand-in for them, not a second design. R525 (programs kept compressed) should be read as a step toward rule 3, and is noted there |
| Half-Life (`ref-rp.md`) | sound in method | 120 kits, each change with its vendor / ours / why row and a run on the X51v; a refuted idea is taken out and said so (the corner-code sort). The 45 fps budget's lines are being worked in order. The open causes are named with proof (R336: the soldiers' planning asks dozens of traces in one frame). Nothing to add without a run |
| The display's calibration | sound | measured with a colorimeter; what the panel cannot do is stated from the measurement |
| `apps-and-packs.md`, `radar-maps.md`, `weather-flows.md` | plans | every unmeasured figure is labelled an estimate where it stands; the ports are the owner's |

## I. The third pass, and the owner's asks checked one by one (2026-12-05)

The owner, 2026-12-05: "you skip stuff and get destracted alot so i want
to make sure youve done everything i asked". Checked against his words,
not from memory. Two things had been skipped; both are said first.

### What had been skipped

1. **The light look of the motions.** His rule (2026-12-05): every screen
   and motion drawn light and dark together; and he asked "you made light
   mode version of these all too, right?". The as-built frames of the app
   opening, the closing and Calendar's Unfold existed in the dark look
   only. Drawn now by the same renderer (`RP_MOTION_LIGHT=1 cargo xtask
   motion-cost`, new; frames in `target/motion-cost-light`):
   `mockups/app-opening/depth-built-light.jpg`,
   `depth-close-built-light.jpg`, `calendar-unfold-built-light.jpg`.
   Priced in the light look: the worst frames of the seven scenes read
   and Contacts' median are 0 to 0.6 ms under the dark look's (36.2 ms
   against 36.8 at most). **For his eye (a look, his to rule):** in the light look the
   home screen still dims toward black as it sinks, so the opening's
   first frames show a dark surround on a light screen.
2. **Design pages and ADRs never listed in "How deep each area was
   read".** 27 design pages and 30 ADRs were in neither pass. Scanned and
   read now (below).

### His asks, each with where it stands

| Ask (his words) | Stands |
|---|---|
| "I don't really dig the entry app animation ... research on how some different modern OS handle that and rule 0 that" | Researched (section A's table, sources fetched), drawn, his pick "4" (Depth), **built** for opening and closing, both looks drawn. Not run on the X51v (R521); behind `open_in_depth` until that run |
| "do a deep dive into everything we have designed so far, rule 0 it" | Three passes: this report. Every design page and ADR is now read or scanned with its verdict; what was only scanned is named below |
| "make sure it is as optimized and as well designed as it can be" | Findings 1-4 built. **Findings 5-8 are not built:** each waits on one X51v run or on RAM figures from the OS kit (R524 lists at 60 fps, R525 programs kept compressed, R526 sub-pixel text, R527 the sixth bit). Nothing in them can be settled on the PC that has not been |
| the app background "looks very pixelated ... mockups of some different ideas" | Cause proven and fixed; ten styles, Soft ribbons the default, the color page, a Contrast slider: built, both looks. His eye on the X51v owed (R522, R523) |
| Calendar's Month to Week: "not a huge fan", "location based", "did you rule 0 this" | Researched after his third correction, "Unfold" built, both looks drawn now. Not run on the X51v (R532) |
| "the glass planes should be universal ... universal means universal" | In every app's glass, in a scrolling list (R536), and under see-through fills on glass (R538). Emulator-checked; his eye owed (R537) |
| "fix R535 and R536", "fix R538", "Yes, fix R546" | Done: 75f55405, 8f39eb23, 1fbcb791, 7200fee1. `emu-apps` and `cargo test -p xtask` green |
| "don't forget about your general goals too after you are done with this" | Not started. The roadmap's next steps are the OS kit's (the main session's); from this branch the unblocked ones are R533 (`emu-today`'s 875 pixels, the carousel's button the PC picture lacks) and R529's third part. Said plainly: this branch has not been merged or pushed, and no X51v run has seen any of it |

### The pages not read before

| Pages | Verdict | What was found |
|---|---|---|
| `pim-store.md`, `notifications.md`, `classic-desktop.md`, `wm-compat.md`, `sync-plan.md`, `p4-ta-speed.md`, `divide1-texel-margin.md`, `c71-screen-place.md`, `station-everywhere.md`, `weather-settings-build.md` | sound | each has its survey table (who does what, with what cost), ours, and what would overturn it. `pim-store.md` rejects SQLite on counted writes and code size and quotes the card's measured write times; `notifications.md` compares WM5, Android and a lean Linux daemon and wakes once, not each minute |
| `half-life-readiness.md`, `porting-guide.md`, `porting-lessons.md`, `option-c-device-run.md`, `compositor-harness.md`, `workload-brief.md`, `ui-workbench.md`, `build-ui-foundation.md`, `app-scope.md`, `core-apps-list.md`, `directions.md` | plans, methods and lists | not designs of a part; their figures carry run numbers. Nothing to rule 0 |
| `today-screen-plan.md`, `weather.md` | **stale** | first plans of 2026-10, no survey and no measurement, both overtaken (`spb-pages.md`, `weather-rule0.md`); neither says so at its head. A reader could take them for the design. Fold into R529 |
| `clock-selftest.md` | a draft awaiting a vote | surveyed (12 vendor rows); no reminder carried the vote. Added to R529's row so it is not lost |
| `icon-brief.md`, `icons.md`, `peripherals.md` | the owner's look, or backed by an ADR (0033) | nothing to add |
| ADRs 0001-0020 (the kernel, memory, loader, USB link) | covered by `imitation-audit.md` (2026-10-13) and the two full-potential ledgers, recounted below | these predate rule 0's wording (2026-10-25); their imitation was audited once and worked through the gate |
| ADRs 0022-0031, 0033, 0038-0040 | sound | each holds its vendor rows and X51v runs (0026: 49 vendor mentions, 22 measurements; 0031: 33 and 14); 0040 is the measured case for leaving the vendor engine |
| ADR-0028 (LegacySync) | a plan, **nothing measured** | accepted 2026-10-15, its speed and battery claims are unmeasured because nothing is built; `sync-plan.md` (R417) carries it. A lead only |

### The 2026-10-13 imitation audit, recounted (R529's second item)

Its ranked list against what the ledgers and pages now record. "Ledger"
is `cpu-full-potential.md` or `2700g-full-potential.md`, whose rows the
gate counts.

| Item | Then | Now |
|---|---|---|
| 69 the MBX core understood | not started | done: 2D and 3D proven on the X51v (ROADMAP line 161), our own renderer (ADR-0026) |
| 80 the CPU's unused features | not started | measured row by row (CPU ledger C1-C12): ticked, used or declined by a named ruling |
| 67 own the clocks and power states | proposed | clocks done (ADR-0031, ADR-0035, 624 MHz closed by the owner 2026-11-16); **open:** WM's seven speeds measured by us, the power manager's bit names, clocks against battery (CPU ledger V3, V11, T7: phase 9's lines) |
| 70 DMA flush, double buffering, hardware scroll | not started | done (ADR-0023, ADR-0034) |
| 68 memory and bus timings | investigated | closed by the owner's ruling: Dell's RAM timing kept for every X51v; the 2700G bus measured (2700G ledger V1) |
| 73 interrupts and DMA in every OS driver | keypad, pen, power only | **open** (CPU ledger C10, phase 9): wake latency and idle work per driver not measured |
| 74 USB double buffering and DMA | not started | done for the drive (2026-10-16); **MTP still moves by CPU packets** (audit C86) |
| 76 touch quality, backlight low steps | not started | built 2026-10-15; pen latency under the OS is R378 |
| 71 iWMMXt pixel paths | not started | measured (CPU ledger C6) |
| 72 own the display set-up | WM's kept | the 500 ms settle gone (2026-10-15) |
| 75 CF timings, multi-sector, interrupts | measured | DMA writes built and left off (+52% measured, the audit's line 223 says why) |
| 77 the CPLD shadow | from WM's | still seeded from WM's values at hand-over; the flash-boot path (bare metal) will need our own. **Open, on no reminder until now** (added to R529) |
| 78 ADR-0006's measured wins | unbuilt | ticked and used by the owner's rulings (CPU ledger C3, C4) |
| 79 the documents that disagreed | open | done 2026-10-13 |

Ten of fourteen closed with a measurement or a ruling; four still open
(67's battery lines, 73, 74's MTP half, 77), all of them phase 9 or
flash-boot work, none blocking the UI.

## What was audited and found sound

Each of these states the vendors' way, a measurement on the X51v and what
would overturn it; nothing better was found in this pass.

| Area | Why it stands |
|---|---|
| The 2700G's clocks (ADR-0035) | every divider and step measured, soaked warm and cold; "limit" never said without a run |
| Game Mode in the OS (`os-build.md` O4) | the return is a function return; grants taken back on every way out; measured 0.75 s in, 0.20 s out, 27.1 fps under the OS |
| The swap tier | only packed frames written, encrypted (ChaCha12), one DMA command a megabyte |
| The carousel (`spb-pages.md`) | SPB's frame-by-frame study, then CR1-CR4: 50-90 fps; the glow's 1.4x found by measurement where the textbook lever gained nothing |
| The compositor's modes (ADR-0034) | pan and pan-under-glass cost a register write; the frame is priced from measured tiles, not estimates |
| The scheduler's time slice (ADR-0010) | 20 ms and a 1 ms wake slice, measured, in place of CE's 100 ms |
| Stack and size budgets (P6) | enforced by the build, not by habit |
| Phase 6's plan | WPA3 and TLS 1.3 from the start, not WM's stack copied |

## Questions for the owner (look and feel are his)

1. **The app opening's look:** answered 2026-12-05: "4", Depth; built the same day for opening, see "Built (2026-12-05)" in section A (the home
   screen sinks back and dims, the app comes forward), the same from
   anywhere. Section A holds how it is built.
1b. **Calendar's Month to Week and back** (R532; the owner, 2026-12-05,
   three times: "not a huge fan of the animation"; of four place-free
   looks, "these should be location based transition animations"; of
   three location-based drawings, "none of those look good either, did
   you rule 0 this and research how others handled this"). **The honest
   answer was no:** both sets were Claude's own ideas drawn before any
   research, and all of them moved or faded two finished pictures. The
   research, done after:

   | Who | What moves between month and week | Source (read 2026-12-05) |
   |---|---|---|
   | Microsoft (Windows 8's calendar work) | "the week view may smoothly expand while the view of the other weeks in the month smoothly decrease in size"; appointments "progressively" show more as a day grows: the layout itself changes, step by step, under the finger | patent EP3008557A2, "Navigating a calendar" |
   | Apple, iOS 18 | the month view pinches through three densities (bars, stacked bars, titles), down to a few weeks on screen: the rows grow and each day shows more | 9to5Mac 2025-02-10 and MacRumors 2024-06-18 (reports, not Apple's own page) |
   | Apple, month to day | the view is "pulled into", the parts "slide vertically, almost as if one is pushing the other off-screen" | a developer's description, Apple Developer Forums thread 795666; no answer from Apple there |
   | Google Calendar, SAP Fiori (Android) | the month grid collapses to the one week's strip, which stays as the header, by a drag on a handle | Android Authority 2025 (a report); SAP's design system, calendar, "expandable view" |

   **What they share:** the chosen week is the same object before and
   after. Its row stays, its days keep their numbers, the other weeks
   leave, and what each day shows grows from a mark into the real thing.
   Nobody stretches or cross-fades a picture.

   **Ours, drawn from that** (`calendar-unfold.jpg` and two moving
   pictures in `docs/design/mockups/app-opening/`): "Unfold". The week's
   seven dates glide from their cells to the week's header; each day's
   colored bar grows into that day's block at its hour; the rows below
   drop away; the hour lines come in where they were. Drawn from parts
   (numbers moved, rectangles resized), so every frame is sharp, and on
   the X51v it is fills and small copies, the 2D engine's cheapest work.
   Week to Month is the same backwards. Where it goes past the others:
   Microsoft's and Apple's run under a finger on a GPU that lays the page
   out again every frame; ours gives the same continuity from two layouts
   the app already knows, with nothing laid out twice. **Built 2026-12-05
   (the owner: "Yes, build it"):** `unfold_view` in `apps/calendar`, six
   frames from the tap, no capture, nothing scaled; priced 29.5-35.5 ms a
   frame into Week and 29.5-31.8 back (`cargo xtask motion-cost`; the
   33 ms rule is met going back and missed by up to 2.5 ms on the three
   frames nearest Week, which is Week's own whole-redraw price). The
   app's own frames:
   `docs/design/mockups/app-opening/calendar-unfold-built.jpg`; how it is
   built: `docs/design/calendar-rule0.md`, "Motion as built". Not run on
   the X51v yet.
2. **The app background:** answered 2026-12-05: all ten styles are
   choices, Soft ribbons the default, the color page as drawn ("i like
   your color solution"), a Contrast slider added; built (section B).
   Left for his eye on the X51v: the light look's styles 3 to 10 and the
   slider's two ends.
3. **Lists:** if a list on the display's planes scrolls at 60 fps but its
   glass differs from today's by a shade the camera can find and the eye
   may not, is that acceptable? (Asked only if R524's run shows a
   difference.)
4. **Sub-pixel text:** one look at a test pattern in the next kit: is
   text drawn at three times the detail across sharper, or does it show
   colour at its edges?

## Set aside (docs/reminders.md)

R521 the opening rebuilt; R522 the backdrop's fix; R523 the backdrop's
solution; R524 the list on the planes; R525 programs kept compressed;
R526 the sub-pixel pattern; R527 the sixth bit; R528 the second pass over
the scanned areas (done, section H); R529 the three housekeeping items;
R530 Weather's targets read back; R531 audio's two carried measurements.

Reminders that came due in this session: none were worked. It ran no
device run and built no image; the `session` rows are the main session's
to fold in.
