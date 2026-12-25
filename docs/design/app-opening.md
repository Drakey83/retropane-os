# Opening an app from a card: the rules (proven 2026-11-01)

> **2026-12-05:** every app but Weather now opens by one place-free
> motion, Depth (the owner's pick "4"; `rp_draw::depth`; the report
> `docs/research/rule0-deep-dive-2026-12.md`, section A, "Built"). This
> page is Weather's Reveal, unchanged until he rules on it (ROADMAP O11e).

The Weather app opens from the Today card by Reveal: the app grows out of
the card in a video-plane window, then rests as the app. Since R470 (the
owner on the X51v 2026-12-03) in one motion on the app's own planes from
the first refresh: the window grows while the band and the page glide
down 42 px to their place (the page layer's window clipped to Reveal's
and lifted, screen 0 drawn only inside the window: its new edges and the
band's rows, one commit a refresh), the backdrop and the tabs still,
Today kept on screen round the window. It took a day of
the owner's runs and videos to make it clean on the X51v. Each rule below
is a fault he saw, its cause proven from the run's log or his video, and
what now prevents it. **Any app or widget that opens this way (the Modern
and Classic looks' widgets, R170; every app reusing the animation) follows
all of them.**

| # | The rule | What broke without it (proof) | Where it lives |
|---|---|---|---|
| 1 | **Never show an old picture.** Every picture composed ahead (the app's pages, a chart's line) carries the key of the draw list it was made from and is checked against the app before it shows; a stale one is composed again. Since R470 the app itself is drawn live inside the window, never composed ahead. | The opening grew the dark app in the light look, then swapped (run of 2026-11-01: no picture rebuilt for 2 minutes while the living sky ran). | `rp-today` main: `pages_check`, `keep_graph` before each frame |
| 2 | **Background work must not wait for a still screen** when something on it never stops (the living sky); but nothing heavy may run beside an animation either: a page build (~110 ms) freezes the sky 3-4 steps. Heavy work happens at the moment it is needed, behind a picture already right. | Pictures stale for minutes; the sky stuttering. | `pages_check` (still only), the hand-over's page build |
| 3 | **The opening is the app's own picture at every refresh.** Since R470 there is no hand-over: the app's planes (screen 0 inside the window, its page on the layer) are what the opening shows from the first refresh, and a host test holds them equal to the 2D path's picture inside the window at four points of the glide, in both looks. | Three pictures in 83 ms at the end (DSIG trace, the old hand-over). | `reveal_s_glide_on_the_planes_is_the_2d_path_s_picture_inside_the_window` |
| 4 | **A change of the planes is written in two parts: the window's place in scan lines 640-642, everything else from 643 to 2.** The chip takes the place once, as line 643 begins, and all else at once (night-2700g-edge, -split, -ends2; the OS's own writes whole in -own; 2026-12-25). All of it on 643 split across two refreshes (the window at its new place reading its old picture); all of it on 640-642, the rule until then, mixed two pictures in the last rows. | The page 34 px high for one refresh (the owner's video IMG_0558 frame 97, today-0048). | `rp-graphics` layer.rs `poll_commit` (`rp_drv_mbx_display::PLACE_LINES`, `flip_line`): every client gets it |
| 5 | **The layer is never switched off and on mid-sequence**; it moves. | The same one-refresh split at the hand-over. | the rest keeps the layer on, over the whole picture |
| 6 | **A press never fills over content.** On the 2D engine a fill sets its pixels (mixed with the wallpaper only); a press is the same glass drawn darker. | The card, its words and picture gone for ~130 ms under the pen (IMG_0559 frames 160-168). | `panel::draw_pressed` |
| 7 | **Text bounds hold where the glyphs fall**, not only the line box. | Clouds vanished at the right edge (skipped while visible). | `rp_draw::Cmd::bounds`, `Font::ink` |
| 8 | **Every opening logs itself:** each refresh's signature, registers and the line its last write landed on; its end in one line (picture changes after its last refresh, refreshes not sampled); what ended the rest. A clean end reads "changed 0 times". | Faults were guessed at before the trace existed ("stop guessing"). | `trace of open`, `open N end`, `rest:` lines |

How a fault is chased (the owner, 2026-11-01): the run's log first (the
card log, `cargo xtask cardlog`, when the PC's copy is missing), then his
video split into frames (`ffmpeg`, a contact sheet, the bad frames at full
size, offsets measured in screen pixels), the two matched by time; the
cause named with its evidence before any fix.

## An app's entrance out of Today (rule 0, 2026-12-05)

The owner, 2026-12-05: "I don't really dig the entry app animation ... rule
0 that". It was a mask: the app's window revealed through a square that
grew out of the touch on a 0.8 s smoothstep, the app itself never moving.

| | What it does |
|---|---|
| iOS (WWDC23 10158) | The app's picture zooms out of the touched icon on a spring (about 0.4-0.6 s, a small bounce), interruptible |
| Android 12+ | The icon grows into a splash screen, dismissed at the app's first frame (at or under 1 s) |
| Windows (Fluent motion) | Entrances 167-333 ms, `cubic-bezier(0, 0, 0, 1)`, scale and fade |
| Ours | The app's **whole window scaled into** a card that starts in the window's own shape (480 x 604) round the touch and grows to the window on the carousel's critically damped spring (`x = 1 - (1 + wt)e^-wt`, normalised to reach the window on its last step), 300 ms; 200 ms from another app (the right edge's strip, unchanged); a menu's sheet starts as the sheet |

Why ours: the picture is the real app at every step (iOS's zoom, not a
mask), no overshoot on a 640-line LCD that ghosts a bounce, Fluent's
speed, the same spring as the carousel so every motion in the shell has
one feel; the 2D engine scales the captured window (`LayerOp::Show`'s
`from` the whole window), so it costs the CPU nothing a pixel. A page
swooped into from the carousel opens in place: the swoop is its entrance.
