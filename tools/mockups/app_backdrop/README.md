# App backdrop mock-ups (2026-12-05)

Concept sketches for a look by eye, not device renders: the backdrops are
computed here as `apps/api/src/aurora.rs` computes its own (the same light
field, ported; within one dither step of the device code's dump) and cut to
RGB565; the glass frame over them is drawn with PIL, not the X51v's
renderer. Any idea the user picks gets a `ui-preview` sheet before it is
built.

    python solutions.py <output folder>

`field.py`: the port of `aurora::node` and the dithers; `look.py`: the
default picture's curve (`rp_draw::look::theme`); `solutions.py`: the ten
styles' sheet, the colour sheet and the Settings page's sketch
(docs/design/mockups/app-backdrop/).
Needs numpy and Pillow.
