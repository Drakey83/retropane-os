# Notes, Rule 0 (version 2, 2026-11-14)

Version 1 (2026-11-13) was a list of grey rows and a plain text box, with
handwriting, the PDA's heart (ui.md: "notes written with the stylus"), put off
to a later batch. The user rejected it on 2026-11-14. This version builds what
the survey found, under the rules gate's rule 6
([app-scope.md](app-scope.md)). Look: [design-language.md](design-language.md)
version 2. Records: the one store in **internal storage** (ink strokes
included). Plans it answers to: [apps-and-packs.md](apps-and-packs.md) (the
Notes row: smooth ink on the GPU), [ui.md](ui.md) (capture; page turns for the
notes; the Today screen's Note button).

## The core job

Catch a thought in a second, by stylus or keyboard, and find it again.

## What others do (findings, not the answer)

| System | What it does well | What it costs |
|---|---|---|
| Windows Mobile 5 Notes | Writing and typing modes; ink on ruled lines; a voice recording in a note; the Record button | One-colour ink, jagged strokes; a plain list of names |
| Apple Notes 18 | Folders, pinned notes, checklists, search, ink mixed with text, smart handwriting (straightens, searchable) | Heavy; iCloud |
| Google Keep | A staggered grid of coloured cards; pinned; checklists; labels; quick capture | Little structure for long notes |
| Samsung Notes / GoodNotes | Smooth ink with pressure and palm rejection; paper styles | Tablets and pens |
| Lean Linux (Xournal++, plain Markdown) | Ink to SVG/PDF; text notes as files | Desktop sized |

## Borrow and beat

| Problem | Borrowed | How ours goes further on the X51v |
|---|---|---|
| Seeing your notes | Keep's grid of coloured cards; Apple's pinned | A **two-column grid of cards** in the note's colour, each showing the first lines or a **miniature of the ink**, pinned notes first; a list view one tap away |
| Writing | WM's ink on ruled lines; Samsung's smooth strokes | **Ink smoothed on the fly** (points from the touch controller filtered, then drawn as anti-aliased strokes by the 2700G, so the pen never waits on the CPU); width from speed (no pressure on the TSC2046), five colours, a highlighter, an eraser by stroke; **ruled paper**, plain or grid |
| Mixing | Apple's text and ink together | A note is **blocks**: text paragraphs, ink panels and checklists, in any order; the keyboard or the pen at any point |
| Lists | Keep's checklists | **Checklists** with the same round tick as Tasks; ticked items sink |
| Finding | Apple's search | **Search** over the typed text and titles with the match highlighted |
| Keeping it | WM's sync | **Export** a note as text or Markdown, and its ink as an SVG or PNG, to the PC or the card; import text files |
| Length | n/a | Notes **as long as the user writes** (the store's chained groups; version 1 stopped at 2,000 bytes) |
| Mistakes | Apple's undo | **Undo and redo** for typing and strokes |
| The PDA's own touches | the paper notebook; WM's Record button | Pages turn with the pen between notes (ui.md); the Today screen's Note button opens a new ink note at once |

## The design

- **Home:** large title "Notes / 23 notes", search field, pinned cards,
  then the grid (two columns of 216 px cards, heights from their content,
  up to 180 px). Softkeys **Back** and **New** (New asks nothing: a new
  note opens ready for the pen, the keyboard one tap away).
- **A note:** the title line (first line if not set), then its blocks on
  ruled paper in the note's colour; a tool strip at the bottom over the
  softkeys: Pen (colours), Highlighter, Eraser, Text, Checklist, Undo.
  Softkeys **Back** (keeps it) and **Menu** (Pin, Colour, Paper, Export,
  Delete; Delete asks in place).

## Build list

| Item | From | Status | Code | Id | Level | Proof |
|---|---|---|---|---|---|---|
| Home grid of cards in their colours with text previews and ink miniatures; list view | apps-and-packs: a grid of note cards | built | apps/notes/src/lib.rs, apps/notes/src/tests.rs | b1 | code | test apps/notes/src/tests.rs::a_long_title_survives_its_naming_line (shown) |
| Pinned notes first | apps-and-packs: pinned notes | built | apps/notes/src/lib.rs | b2 | code | test apps/notes/src/tests.rs::the_dpad_reaches_an_open_note_s_tools_colours_sizes_and_menu (kept, key) |
| Smooth ink drawn by the GPU: filtered points, anti-aliased strokes, width from speed, five colours, highlighter, stroke eraser | apps-and-packs: Smooth ink on the GPU | built | apps/notes/src/pen.rs, apps/notes/src/lib.rs, apps/notes/src/tests_d.rs | b3 | code | test apps/notes/src/tests.rs::the_palette_picks_colour_and_size_and_a_stroke_keeps_both (kept, pen) |
| Ruled, plain and grid paper | sheet | built | apps/notes/src/lib.rs, shell/pim/src/store.rs | b4 | code | test apps/notes/src/tests.rs::search_finds_by_title_and_text_and_the_menu_pins_papers_and_deletes (kept, pen) |
| A note as blocks: text, ink and checklists in any order | sheet | built | apps/notes/src/doc.rs, apps/notes/src/lib.rs, apps/notes/src/tests_d.rs, xtask/src/app_mockups.rs | b5 | code | test apps/notes/src/tests_d.rs::a_note_kept_before_blocks_opens_as_it_was (shown) |
| Checklists with the round tick | apps-and-packs: checklists | built | apps/notes/src/lib.rs, apps/notes/src/tests.rs | b6 | code | test apps/notes/src/tests.rs::a_checklist_item_ticks_and_unticks (kept, pen) |
| Search over typed text and titles with the match highlighted | apps-and-packs: search typed notes | built | apps/notes/src/lib.rs, apps/notes/src/tests.rs | b7 | code | test apps/notes/src/tests.rs::search_finds_by_title_and_text_and_the_menu_pins_papers_and_deletes (typed) |
| Export as text or Markdown, ink as SVG or PNG; import text files | apps-and-packs: export | built | apps/notes/src/export.rs, apps/notes/src/import.rs, shell/player/src/cardfiles.rs, shell/today/src/main.rs, xtask/src/emu/apps.rs | b8 | code | test apps/notes/src/tests_d.rs::the_app_imports_into_the_note_and_takes_a_damaged_file_back_out (kept, pen) |
| Notes of any length | sheet | built | apps/notes/src/doc.rs, shell/pim/src/store.rs, apps/notes/src/tests_d.rs | b9 | code | test apps/notes/src/tests_d.rs::a_note_grows_past_one_record_into_pages_and_reads_back_whole |
| Undo and redo for typing and strokes | sheet | built | apps/notes/src/lib.rs, apps/notes/src/tests.rs | b10 | code | test apps/notes/src/tests.rs::new_then_write_a_stroke_then_undo_it (pen) |
| Sentence capitals and word suggestions in text blocks | sheet | built | apps/notes/src/words.rs, apps/notes/words/en-US.txt, apps/notes/build.rs, shell/core/src/caps.rs | b11 | code | test apps/notes/src/tests_d.rs::typing_in_the_app_offers_words_and_capitals (typed) |
| The Today screen's Note button opens a new ink note | sheet | built | shell/core/src/lib.rs, apps/notes/src/lib.rs | b12 | code | test shell/core/src/tests.rs::todays_note_button_opens_notes_on_a_new_note (key) |
| The light look: the app's own light palette (its content is drawn after the shell's look pass, so rounded shapes keep one colour edge to edge) | sheet | built | shell/core/src/lib.rs, apps/api/src/kit.rs, tools/shell-assets/accents.py | b13 | code | test xtask/src/conformance.rs::every_app_has_its_own_light_look |
| Chips and cards as rounded shapes of one colour, no glass art inside (2026-11-14) | 2026-11-14 | built | apps/api/src/kit.rs, shell/core/src/panel_art.rs | b14 | code | no test |
| Its own program, loaded when opened and released when left | 2026-11-14 | built | apps/notes/src/main.rs, shell/today/src/program.rs | b15 | X51v | today-0239-full.txt:4098 "program: Notes read in 29140 us (228352 bytes, 54272 of them read ahead on the press), loa" |
| Records in internal storage (the card only as the test stage's stand-in) | 2026-11-14 | blocked: owner 2026-11-15 sign off without it: internal storage waits on the flash driver; the card stands in, same code and format |  | b16 | missing |  |

## Group D as built (2026-11-23)

Five rows built in one go (the ask of 2026-11-23). For each: the vendor
or textbook way (a finding), ours, why ours wins, and what was measured.

- **Smooth ink.** WM drew raw points as one-pixel lines; the textbook
  smoothing (a moving average) lags most when the pen is fastest. Ours is
  the 1 Euro filter (Casiez et al., CHI 2012) in integer arithmetic
  (`pen.rs`), its two constants chosen by sweeping 168 pairs over a measured
  test (a circle written at 1.5-12 px a sample with a +-2 px noise band,
  `tests_d.rs`): a slow pen's jitter **12 -> 5 tenths of a pixel**, **no
  lag** from 6 px a sample, 2.2 px at the slowest, and the stroke's end
  snapped to the lift. Width comes from speed (the TSC2046 has no pressure):
  each point keeps a 4-bit width in the stroke (format version 2, below),
  and the brush goes from one point's width to the next. Six pen colours
  (five planned; the request was for more on 2026-11-14), the highlighter in
  its own or any pen's colour (its see-through band shown over each well
  while chosen), the eraser by stroke within its block (a ring where it is).
  **The GPU's part:** each new segment is painted once into a 4-bit coverage
  layer (a few hundred pixels, microseconds) and the 2700G composes the
  layers every frame (`Cmd::Cover`, anti-aliased, tinted); re-sending every
  stroke as triangles each frame was rejected: its cost grows with the ink,
  the coverage layer's never does. Latency and the filter on the X51v's own
  noise: R378 (device run).
- **Blocks in any order.** A note's lines are text, checklist items and
  **ink blocks** (`0x01` and the block's number); each stroke names its
  block in a version-2 extension byte (style bit 7), in the block's own
  coordinates, so text typed above a drawing moves it down whole (version
  1's sheet-wide ink lay under later text). A block is as tall as its
  writing plus a row and a half (seven rows while empty) and grows as it is
  written lower; the pen on blank paper below the last line grows the last
  block or starts a new one; TEXT and LIST put a paragraph or an item after
  the caret's line; a tap on a line moves the caret there. The note scrolls
  (a drag off the ink, or the rail along the right edge). **Looks for the
  pick (R379)**, drawn by the real program (`cargo xtask ui-preview`,
  `v3-notes-*`; copies in [mockups/notes-blocks/](mockups/notes-blocks/)):
  A open sheet (built as the default: the ink blocks unmarked, like the
  whole-sheet ink the user used on 2026-11-15), B framed pads, C margin
  marks; the ink tools (marker wells, eraser ring), Export, and typing with
  suggestions.
- **Any length.** WM rewrote a note's file whole; version 1 stopped at
  2,000 bytes. Ours keeps the lines in **chunks** (the note's own `TEXT`,
  then text pages: `Kind::Ink` records with `tag::ORDER`, `doc.rs`), each
  edit rewriting the one chunk it touches (a keystroke in a 60 KB note: one
  record appended, tested), a chunk past its room split at the line
  nearest its middle, a line longer than a chunk going on as continuation
  lines (typing goes to the paragraph's end). Bounded only by the store's
  room. **Migration:** none needed: version-2 notes read as they are (their
  ink is block 0, their strokes version 1), tested with a note in the old
  format.
- **Export and import.** WM saved only `.pwi`. Ours streams standard files
  a piece at a time (no buffer a file's size in the 256 KB program slot):
  text (CRLF), Markdown (task items, ink as images beside it), SVG (the
  brush's own Catmull-Rom as exact Beziers, a path per run of one width)
  and PNG (indexed colour, deflate with matches one byte and one row back:
  **5.6 KB for a 448 x 224 block, 100 KB raw**, decoded back to the brush's
  coverage in a host test). Files go to the card's `RetroPane` folder
  through group A's card file service (`Program::card_ask`: `CARDPUT`,
  `CARDFILES`, `CARDFILE`; `rp_today::cardfiles`), one service for every
  app (R380), where the PC sees them over MTP. Notes brought it two things:
  a write streams from the app a piece at a time into a staged run linked
  whole at the end (`put_from`: no file need fit the image's 256 KB pool,
  and a pulled card or a note changed mid-write leaves the old file), and
  text files (`.txt`, `.md`) read a piece at a time, like pictures. The
  image checks every name again (`.vcf .ics .txt .md .svg .png` only, no
  path, no `..`) and passes a refusal's reason back for the tray.
  `emu-apps` exports a note on the image and reads both files off the
  emulator's card. Import lists the card's text files by number (root and
  `RetroPane`) and reads one into the open note, refusing damaged files by
  offset (security.md, 2026-11-23).
- **Sentence capitals and word suggestions.** WM's completion list never
  learned; Android's LatinIME carries 1-2 MB a language. Ours: a ranked US
  English list front-coded at build time (**1,029 words in 6.3 KB**, read
  in place: no RAM), plus the words the user wrote, counted from the store
  when the keyboard is up (names and places offered after two uses);
  capitals as typed. Another language is a word list in
  `apps/notes/words/`. Capitals: the app tells the keyboard where its caret
  is (`Program::caps`): a new paragraph, an item, and after `. `, `! `, `? `.

## WM data (wm-compat.md rule 3)

Kept today: a note's text, pages, ink, paper, colour and pin. Not yet:
Pocket Notes' own `.pwi` file (typed text and ink with pen widths and
colours, a recording inside), which is wm-compat.md's step W3 (read on
the PC side first, from a file copied off a Windows Mobile device).

## WM parity

Windows Mobile 5's Notes on the X51v (its menus, dialogs and help:
`shellresapps.dll.0409.mui` and `notes.htm` from the A08 ROM, read into
`local/research/`, findings only here), every feature and piece of
information a row (the rule since 2026-10-16, repeated 2026-12-11). Ours
may show it better or in another place; it may never be missing.

| WM feature or information | WM's | Status | Code | Id | Level | Proof |
|---|---|---|---|---|---|---|
| A new note, handwritten or typed | New; Writing or Typing mode | built | apps/notes/src/lib.rs, apps/notes/src/doc.rs | w1 | code | test apps/notes/src/tests.rs::typing_a_list_adds_items_and_return_starts_the_next (kept, typed) |
| Drawing in a note | Draw | built | apps/notes/src/lib.rs | w2 | code | test apps/notes/src/tests.rs::the_palette_picks_colour_and_size_and_a_stroke_keeps_both (kept, pen) |
| Which mode a new note starts in (Settings' Starts: writing by pen, or typing with the keyboard up and the caret on the first line to fill) | Options > Default mode | built | apps/notes/src/lib.rs | w3 | code | test apps/notes/src/tests_d.rs::typing_today_offers_the_date_and_now_the_time (kept, soft) |
| A new note from a template (meeting notes, phone memo, to do; ours: Settings' Template, with checklists where a list belongs and the day and time already written in) | Options > Default template; New from template | built | apps/notes/src/lib.rs | w4 | code | test apps/notes/src/tests_d.rs::a_new_note_starts_typing_from_its_template (kept, soft) |
| Handwriting turned into text | Tools > Recognize | blocked: owner 2026-12-17 set aside at the stopping point; nothing technical blocks it now: no recognizer is written yet, and where its words show, its look is the to pick first |  | w5 | missing |  |
| Zoomed in and out (ours: the title row's ZOOM; at 200% the words reflow in the 30 px font, so typing never scrolls sideways, and the writing is drawn twice as big; a stroke written there is kept at the sheet's size, so it is finer; the band under the rows slides the sheet a quarter at a time, by stylus or D-pad) | Zoom 100%, 200% | built | apps/notes/src/lib.rs | w6 | code | test apps/notes/src/tests_d.rs::zoomed_the_rows_double_the_writing_is_kept_at_its_size_and_slides (pen) |
| Undo and redo | Edit > Undo, Redo | built | apps/notes/src/lib.rs | w7 | code | test apps/notes/src/tests.rs::new_then_write_a_stroke_then_undo_it (pen) |
| Cut, copy and paste, select all (ours: the strip's EDIT, or a line held half a second, selects whole lines by stylus or D-pad, a page of writing with its strokes; ALL, CUT, COPY, PASTE in the tray; pasted writing takes a block number of its own, so nothing is drawn over; the words go on the programs' clipboard too, and another program's copy is pasted as a line; a cut or a paste is undone and redone; more than the 8 KB clipboard holds is refused, nothing cut) | Edit > Cut, Copy, Paste, Select All | built | apps/notes/src/lib.rs, apps/notes/src/clip.rs | w8 | code | test apps/notes/src/tests_d.rs::lines_and_writing_are_cut_copied_and_pasted_whole_and_undone (kept, pen) |
| Today's date put in a note (ours: typing "today" or "date" offers the day first in the keyboard's strip, "now" or "time" the time, the region's way; no menu to open) | Insert Date | built | apps/notes/src/lib.rs | w9 | code | test apps/notes/src/tests_d.rs::typing_today_offers_the_date_and_now_the_time (kept, typed) |
| A voice note recorded, alone or inside a note, and played (2026-12-17: the microphone's driver layer and the voice encoder built, voice notes play in Music; the recording itself, A5's question and Notes' part left, R832) | Recording toolbar; Voice Note | blocked: owner 2026-12-17 set aside at the stopping point; nothing technical blocks it now: the microphone driver, the encoder and playing are built (R832); the recording strip in Notes is left, its look is the to pick first | drivers/wm8750/src/lib.rs, services/audio/src/lib.rs, lib/voice/src/lib.rs | w10 | missing |  |
| What the Record button does from any screen | Options > Record button action | blocked: owner 2026-12-17 set aside at the stopping point; nothing technical blocks it now: waits only on w10, a voice note to start |  | w11 | missing |  |
| The notes listed, sorted by name, date, size or type (ours: a grid of cards, pinned first; Settings' Order: last changed first, oldest first, name, or as made; a note's time kept once as it is left changed, never a write a keystroke) | Sort By | built | apps/notes/src/lib.rs | w12 | code | test apps/notes/src/tests_d.rs::the_list_orders_by_last_change_name_or_as_made |
| Folders: notes kept in them, folders made, renamed and deleted (ours: a folder is made by naming it on a note; the home's menu opens Folders: All notes and each folder with its count, a row shows its notes on the home, Rename and Delete keys, Delete asking once and leaving the notes out of any folder; a folder's name typed in the search finds its notes too) | Folders; Add/Delete Folders | built | apps/notes/src/lib.rs | w13 | code | test apps/notes/src/tests_d.rs::notes_are_named_filed_and_their_folders_kept (kept, pen, typed) |
| A note renamed or moved to a folder (ours: tap its title over the paper to type it; tap its folder key to type a folder, the folders in use offered in the keyboard's strip; kept on Done, Back or a tap elsewhere) | Rename/Move | built | apps/notes/src/lib.rs | w14 | code | test apps/notes/src/tests_d.rs::a_ninth_folder_is_refused_and_said (kept, typed) |
| A copy of a note made (the menu's Copy: every field, text page and ink page, "Copy of" its title, opened at once; out of room, the half copy taken back) | Create Copy | built | apps/notes/src/lib.rs, shell/pim/src/store.rs | w15 | code | test apps/notes/src/tests_d.rs::copy_makes_a_whole_new_note_with_its_pages (kept, soft) |
| A note deleted | Delete | built | apps/notes/src/lib.rs | w16 | code | test apps/notes/src/tests.rs::a_long_press_on_a_sheet_offers_delete (kept, pen) |
| A note sent by e-mail | Send | blocked: owner 2026-11-15 sign off without them: no mail program and no PC side for a sent note exist yet |  | w17 | missing |  |
| A note beamed | Beam File | blocked: owner 2026-10-18 ADR-0033 P3 and fix 6: beaming is OBEX, which the built-in radio's PIN pairing refuses (HID, A2DP, AVRCP, HFP and HSP only); the secure dongle's, later |  | w18 | missing |  |
| Where notes are kept: main memory or the card | Options > Save to | blocked: owner 2026-11-15 sign off without it: internal storage waits on the flash driver; the card stands in, same code and format |  | w19 | missing |  |
| Rich text (rtf) and text (txt) saved (ours: Export's RTF and TEXT; the RTF any language by `\u`, checklists as ballot boxes) | Save As types | built | apps/notes/src/export.rs | w20 | code | test apps/notes/src/tests_d.rs:rtf_writes_the_title_lines_checklists_and_any_letter |
| Pocket Notes' own files (pwi) read and written | Save As types | blocked: owner 2026-12-17 set aside at the stopping point; nothing technical blocks it now: the format is undocumented; needs a few .pwi files off a real Windows Mobile to check against |  | w21 | missing |  |
| Notes from the PC kept and sent back (ours: text and Markdown export, text import) | ActiveSync's Notes | built | apps/notes/src/export.rs, apps/notes/src/import.rs | w22 | code | test apps/notes/src/tests_d.rs::the_app_imports_into_the_note_and_takes_a_damaged_file_back_out (kept, pen) |
| Several notes deleted at once | Delete | blocked: owner 2026-12-25 design decisions are the user's, asked before building: how several notes are chosen at once (found 2026-12-25: this was marked built with no code) |  | w23 | missing |  |

## What would overturn it

- Ink feeling laggy on the device past one frame: then strokes are drawn
  by the CPU into the layer as the pen moves and only re-smoothed on lift.
- Handwriting recognition becoming the wish: a separate item with its own
  Rule 0 (an on-device recogniser's size against 64 MB).
