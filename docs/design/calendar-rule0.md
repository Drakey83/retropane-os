# Calendar, Rule 0 (version 2, 2026-11-14)

Version 1 (2026-11-13) surveyed the modern calendars and then built a 2005
one: grey rows, an empty hour grid, no colour, no sync, every modern
feature under "Later". The user rejected it on 2026-11-14. This version
builds what the survey found, under the rules gate's rule 6
([app-scope.md](app-scope.md)): the build list below is the build. Look:
[design-language.md](design-language.md) version 2. Records: the one store
([pim-store.md](pim-store.md)) in **internal storage**. Plans it answers
to: [apps-and-packs.md](apps-and-packs.md) (the Calendar row and §7,
connected services, decided 2026-10-17: iCal link, then CalDAV, then
Google sign-in), [ui.md](ui.md) ("a PDA, proudly": the organiser first;
page turns for the calendar's days), [interaction.md](interaction.md) (the
Calendar button).

## The core job

See what is coming at a glance, add something in a few seconds, and have
the same calendar as the phone and the PC (Google, iCloud, Outlook,
Nextcloud), on a 3.7-inch VGA screen with a stylus or the D-pad, online or
not.

## What others do (findings, not the answer)

| System | What it does well | What it costs |
|---|---|---|
| Windows Mobile 5 | Agenda, Day, Week, Month, Year behind a softkey; the Calendar button; ActiveSync with Outlook | A ten-row form of 12 px drop-downs to add one appointment; Month says busy, not with what; sync only with a desktop Outlook |
| Google Calendar (Android, 2024) | Schedule view: days with coloured event chips, a month illustration; one sentence quick add; a colour per calendar; every account syncs | Needs Google's servers for the parse; dense on a small screen |
| iOS Calendar 18 | Month over the chosen day's list; Day as a timeline with blocks sized to their length and a red "now" line; CalDAV for any server | Adding is a form with wheels |
| Fantastical 3 | The DayTicker (a strip of days you slide); the parse shown as you type with the words it understood highlighted; weather on the days | Busy when a day is full; a subscription |
| Palm Datebook | Tap an hour line and write | Little overview |
| Lean Linux (calcurse, khal + vdirsyncer) | khal shows CalDAV calendars offline, synced by vdirsyncer on a timer | Text only; setup by hand |

## Borrow and beat

| Problem | Borrowed | How ours goes further on the X51v |
|---|---|---|
| "What's next?" | Google's Schedule and Fantastical's DayTicker | The **large title** says; a **week strip** under it slides by the pen; the agenda's days carry **the Weather app's icon and high/low** for days the forecast covers (Fantastical does this from a server; ours uses the forecast the device already holds, no extra fetch) |
| Telling things apart | Google's colour per calendar | A 4 px **colour bar** and tinted block per calendar, and the calendar's name in the editor (colour never alone) |
| A day's shape | iOS's timeline | **Blocks sized to their length** in the calendar's tint, overlaps side by side, a coral **now line**, all-day items in a strip on top; the empty evening folds into one "Free after 6 PM" row instead of empty hour lines |
| Month | iOS's month over the day | Each day shows up to three **coloured bars** (not dots: a bar's colour says which calendar), and a tap **zooms** the month into that day (the 2700G scales the month's picture: one repoint a frame) and back out |
| Week | WM's week view; Google's 7-column week | Portrait 7-column week with tinted blocks and the times on the left; tap a block opens it, tap a day's header zooms into it |
| Adding | Fantastical's highlighted parse; Palm's tap-an-hour | One line ("Dentist tue 3pm 1h every 6 months") with **the understood words highlighted in the tint** as you type and a preview card; tapping an empty time in Day or Week starts the line at that time. Parsed on the device, offline |
| Details | iOS's grouped form | Grouped cards: what/where (Where uses **address suggestions**), when (steppers, all-day switch, time zone), repeat, alerts (several), calendar (colour chips), notes; field-aware keyboard (capitals at each word in a title) |
| Reminders | WM's modal box | A banner over whatever is up (the notification centre, [notifications.md](notifications.md)), **with a sound** through the audio service's notification volume and **Snooze 5 / 15 min**; never steals the keys |
| Same calendar everywhere | ActiveSync's Outlook sync; vdirsyncer | §7's order: **an iCal link** (read; Google, Outlook, iCloud and Nextcloud all give one), **CalDAV** (read and write; iCloud, Fastmail, Nextcloud, Google), **Google sign-in** by a code shown on the device (OAuth device flow, read and write). Synced on a timer and on opening, over **any connection** (Wi-Fi, or the dock's PC relay now); the local copy always opens instantly; offline changes queue with a "not yet synced" mark |
| The PDA's own touches | WM's Calendar button; paper diaries | The **Calendar button** cycles Agenda, Day, Week, Month as on WM; days turn like pages with the pen (ui.md) |

## The design

- **Home (Agenda):** large title (weekday and date in light 36 px, the
  summary under it), the week strip (seven 64 px day cells, today ringed,
  days with events marked by a colour tick), then the agenda: a day label
  ("TODAY", "TOMORROW", "MON 16 NOV") with the weather icon and high/low
  on its right, and a row per event: colour bar, start and end times
  stacked in secondary text, title, place with a pin mark. Softkeys
  **Today** and **New**; a tint chip row Agenda / Day / Week / Month.
- **Day:** the week strip, the all-day strip, then the timeline from the
  first event's hour (or 8 AM) with blocks sized to their length; free
  stretches over two hours fold into one row; the now line in the tint.
- **Week:** seven columns of tinted blocks, hours on the left.
- **Month:** a 7 x 6 grid with up to three colour bars a day and "+2" past
  three; the chosen day's events under the grid; tap the chosen day zooms
  into Day.
- **New:** a sheet rising over the dimmed screen: the line, the preview
  card (title, the day and time, the calendar's colour, repeat and alert
  marks), Add; "More" opens the full editor.
- **Editor:** grouped cards as in the table above; Delete asks in place.
- **Accounts** (Settings, Connections, shared with every app): add an
  iCal link (pasted, or sent From PC), a CalDAV server, or Google (a code
  to type at google.com/device on any phone or PC); each calendar's colour
  and on/off.

- **Birthdays as built (2026-11-23):** the contacts' birthdays and
  anniversaries worked out from Contacts each time (`rp_pim::birthdays`, no
  records copied): "Sam Lee's 41st birthday", all day, in the Birthdays
  calendar (the eighth colour, made the first time a contact has one, shown
  and hidden as any calendar, never offered in the editor's chips).
- **Today's panel as built:** T1's layout fed from the store: what is left
  of today (all day first), tomorrow's in the room it leaves, "+2" for the
  rest; hidden calendars stay off it; a tap opens Calendar. Worked once per
  change of the store or minute, not per frame (`shell/core/src/today_feed.rs`).

## Build list

| Item | From | Status | Code | Id | Level | Proof |
|---|---|---|---|---|---|---|
| Agenda with colour bars, times, places and the large title with a live summary | sheet | built | apps/calendar/src/lib.rs | b1 | X51v | 2026-12-21, kit de482bca |
| Week strip that slides under the title | sheet | built | apps/calendar/src/motion.rs, apps/calendar/src/lib.rs, apps/calendar/src/tests.rs, shell/core/src/lib.rs | b2 | code | test apps/calendar/src/tests.rs::the_strip_follows_the_pen_and_pages_a_week |
| The forecast's icon and high/low on the agenda's days | apps-and-packs: weather on the agenda's days | built | apps/calendar/src/lib.rs, shell/core/src/lib.rs | b3 | code | test apps/calendar/src/tests.rs::a_temperature_below_zero_shows_its_minus |
| Day view: blocks sized to their length, overlaps side by side, now line, all-day strip, free time folded | sheet | built | apps/calendar/src/lib.rs | b4 | code | test apps/calendar/src/tests.rs::a_long_day_keeps_every_appointment_on_the_page |
| Week view (portrait, seven columns) | apps-and-packs: week view | built | apps/calendar/src/lib.rs | b5 | code | test apps/calendar/src/tests.rs::every_tab_day_and_column_answers_the_stylus |
| Month view with coloured bars and the chosen day's list | sheet | built | apps/calendar/src/lib.rs | b6 | code | test apps/calendar/src/tests.rs::month_s_day_list_scrolls_with_the_stylus_and_the_d_pad_walks_it_all |
| Smooth zoom between month, week and day | apps-and-packs: Smooth zoom between views | built | apps/calendar/src/motion.rs, apps/calendar/src/lib.rs, drivers/draw/src/lib.rs, drivers/mbx-render/src/lib.rs, drivers/mbx-render/src/model.rs, xtask/src/motion_cost.rs | b7 | code | test apps/calendar/src/tests.rs::zooms_run_their_frames_and_land_on_the_view |
| Quick add with the understood words highlighted and a preview card | apps-and-packs: quick add | built | apps/calendar/src/lib.rs, shell/pim/src/quick.rs | b8 | code | test apps/calendar/src/tests.rs::a_typed_line_is_added_and_the_menu_goes_back_to_today (typed) |
| Editor as grouped cards; address suggestions for Where; capitals at each word in titles | sheet | built | apps/calendar/src/lib.rs, apps/calendar/src/tests.rs | b9 | code | test apps/calendar/src/tests.rs::a_long_note_from_the_pc_is_never_cut_by_an_edit (kept) |
| Several calendars, a colour each, shown and hidden | apps-and-packs: a colour per calendar | built | apps/calendar/src/lib.rs, apps/calendar/src/tests.rs | b10 | code | test apps/calendar/src/tests.rs::the_dpad_works_the_editor_the_calendars_and_the_quick_add_sheet (key) |
| Repeating appointments (daily, weekly on days, monthly by date or weekday, yearly; every N; until or N times; one occurrence changed or skipped) | apps-and-packs: repeating appointments | built | shell/pim/src/repeat.rs, apps/calendar/src/lib.rs | b11 | code | test apps/calendar/src/tests.rs::an_edit_keeps_a_repeat_the_chips_show_only_in_part |
| Reminders as a banner over any screen, several per appointment | apps-and-packs: reminders through the notification centre | built | shell/pim/src/remind.rs, shell/core/src/apps/mod.rs, shell/core/src/lib.rs, apps/calendar/src/lib.rs, apps/calendar/src/tests.rs, shell/core/src/tests.rs | b12 | code | test shell/core/src/tests.rs::several_alerts_on_one_appointment_each_sound_once |
| Reminder sound and snooze | apps-and-packs: reminder sound and snooze | built | services/audio/src/chime.rs, shell/today/src/main.rs, shell/core/src/apps/mod.rs | b13 | code | test apps/calendar/src/tests.rs::an_appointment_s_alert_picker_keeps_its_ring_and_tone (pen) |
| Online calendars: iCal link (read), CalDAV (read and write), Google sign-in (device code, read and write), over any connection, offline queue | apps-and-packs: Google Calendar and other online calendars (iCal link, CalDAV, Google sign-in: §7) | blocked: owner 2026-11-15 sign off without it: CalDAV, CardDAV and Google sign-in need an app registration and accounts only the user can create, and a server to test against (the iCal link, read only, is built) |  | b14 | missing |  |
| Birthdays from Contacts as a calendar | apps-and-packs: birthdays from Contacts | built | shell/pim/src/birthdays.rs, apps/calendar/src/lib.rs, apps/calendar/src/tests.rs | b15 | code | test apps/calendar/src/tests.rs::contacts_birthdays_make_the_birthdays_calendar |
| Tasks on their due days in the agenda | sheet | built | apps/calendar/src/lib.rs, apps/calendar/src/tests.rs | b16 | code | test apps/calendar/src/tests.rs::dates_are_written_in_the_regions_order (pen) |
| Today screen's calendar panel fed from the store | sheet | built | shell/core/src/today_feed.rs, shell/core/src/lib.rs, shell/core/src/tests.rs | b17 | code | test shell/core/src/tests.rs::todays_panel_shows_the_store_and_opens_calendar_and_tasks |
| Search in Calendar | sheet | built | apps/calendar/src/lib.rs, apps/calendar/src/tests.rs | b18 | code | test apps/calendar/src/tests.rs::search_finds_appointments_of_any_day_by_title_or_place (key) |
| .ics import and export (a file from the PC or the card) | sheet | built | shell/pim/src/ics.rs, apps/calendar/src/files.rs, shell/player/src/cardfiles.rs, shell/today/src/main.rs, xtask/src/usb.rs, apps/calendar/src/tests.rs | b19 | code | test apps/calendar/src/tests.rs::a_card_file_is_imported_once_into_its_own_calendar_and_shown_in_the_device_zone |
| Time zones: events kept in UTC with their zone; shown in the device's zone | sheet | built | shell/pim/src/zone.rs, shell/pim/src/zone_table.rs, tools/zones/gen.py, shell/pim/src/ics.rs, apps/calendar/src/files.rs, apps/calendar/src/lib.rs | b20 | code | test apps/calendar/src/tests.rs::the_time_zone_is_guessed_from_the_pc_chosen_from_the_list_and_moves_times (kept, pen) |
| Week starts on the region's day (Sunday in the US) | sheet | built | apps/calendar/src/lib.rs, apps/calendar/src/tests.rs | b21 | code | test apps/calendar/src/tests.rs::the_us_week_starts_on_sunday_and_others_on_monday |
| The Calendar button cycles the views | sheet | built | shell/core/src/lib.rs, apps/calendar/src/lib.rs, apps/calendar/src/tests.rs | b22 | code | test apps/calendar/src/tests.rs::zooms_run_their_frames_and_land_on_the_view (key) |
| The light look: the app's own light palette (its content is drawn after the shell's look pass, so rounded shapes keep one colour edge to edge) | sheet | built | shell/core/src/lib.rs, apps/api/src/kit.rs, tools/shell-assets/accents.py | b23 | code | test xtask/src/conformance.rs::every_app_has_its_own_light_look |
| Chips and cards as rounded shapes of one colour, no glass art inside (2026-11-14) | 2026-11-14 | built | apps/api/src/kit.rs, shell/core/src/panel_art.rs | b24 | code | no test |
| Its own program, loaded when opened and released when left | 2026-11-14 | built | apps/calendar/src/main.rs, shell/today/src/program.rs | b25 | X51v | today-0240.txt:12571 "program: Calendar read in 24448 us (229376 bytes, 96768 of them read ahead on the press)," |
| Records in internal storage (the card only as the test stage's stand-in) | 2026-11-14 | blocked: owner 2026-11-15 sign off without it: internal storage waits on the flash driver; the card stands in, same code and format |  | b26 | missing |  |

## Motion as built (group E, 2026-11-23; the picks: strip B, zoom D)

Mock-ups: [mockups/e-week-strip.jpg](mockups/e-week-strip.jpg),
[mockups/e-zoom.jpg](mockups/e-zoom.jpg) (the choices; B and D drawn with the scaler's
measured arithmetic, `tools/mockups/zoom_scaled.py`), and D as built by the real renderer path, [mockups/e-zoom-built.jpg](mockups/e-zoom-built.jpg).

- **The week strip** follows the pen by the pixel (after 8 px; a tap stays
  a tap) and, released, pages a week on a quarter of its width or a fling
  (12 px between two touch samples), else goes back; the D-pad across a
  week slides it in from that side. While it moves the arriving week's
  dates ride on a blue glass chip (pick B). Six frames on a fitted ease
  table (`motion.rs`: 1 - (1 - t)^3, each frame moving less than the last);
  parts left of the screen are placed exactly (glyphs dropped, spans cut,
  today's ring in four 10 px slices). Priced 4-6 ms a moving frame, the
  landing 33 ms (`cargo xtask motion-cost`).
- **The zoom** (pick D): the arriving view is captured into the 2D
  renderer's layer B over two frames (the screen unchanged, kept in layer
  A), then six frames grow it out of the chosen day's cell (the week's row,
  the day's column) by the engine's scale word, or shrink the day back into
  its cell over the month, and a last frame lands the captured view as the
  screen's with nothing drawn again (`rp_draw::LayerOp`, ADR-0023 rule 3).
  Month's chosen day tapped again, Week's wide column, the tabs and the
  Calendar button all zoom between levels. Priced: capture halves ~30 ms,
  moving frames 10-27 ms, landing 10 ms. A renderer without layers makes
  the change at once.
- **Month to Week and back: "Unfold"** (R532, built 2026-12-05; the user, then, then, of the drawing made after the research). It replaces the zoom between these two levels only. *Theirs:* Microsoft's
  calendar (patent EP3008557A2) grows the chosen week while the other weeks shrink, each day showing more as it grows; iOS 18's month pinches through densities the same way; both lay the page out again
  every frame on a GPU. *Ours:* both views' geometry is closed-form (`week_col`, `week_block`, the month's 64 x 46 cells), so a frame is each part drawn once between its two places (`unfold_view`): the
  week's dates and weekday names glide from their row to the week's header, each appointment's bar grows into its block at its hour, the chosen day's glass grows into the wide column, the other weeks
  part and fade, the day's list drops away, the hours come in. Six frames on the same ease table; it starts on the tap (no capture frames) and nothing is scaled, so every frame is sharp. The ends are
  the views' own pictures (a test holds the last frame equal to the view), and the arriving view's targets answer from the first frame (a tap or key mid-motion lands it). *Why it wins:* the same
  continuity as theirs with no layout pass, and Week's drawing now *is* the unfolding's last step (one code path for its header and blocks), so the program grew 4 KB, not a second view. Priced (`cargo
  xtask motion-cost`): Month to Week 29.5-35.5 ms a frame (the last three at 34-35.5, which is what Week's own whole redraw prices at), Week to Month 29.5-31.8 ms; the zoom it replaces spent two frames
  (25 and 37 ms) with nothing moving, then 9-19 ms a frame on a stretched picture. As built, by the program through the X51v renderer:
  [mockups/app-opening/calendar-unfold-built.jpg](mockups/app-opening/calendar-unfold-built.jpg) (the light look: [calendar-unfold-built-light.jpg](mockups/app-opening/calendar-unfold-built-light.jpg)).
  **Not run on the X51v yet** (the price runs high by the tool's own word; device times owed). Month to Day and Week to Day keep the zoom out of the day's cell (the pick D, and location-based already).
- **Found on the way (R532):** a full damage list merged into overlapping
  pieces: one unfolding frame copied 486,000 pixels for a 229,000-pixel
  change (46.5 ms priced). `rp_draw::add_damage` now folds the list to the
  one rectangle round it once its pieces add up to more (never more
  pixels, by construction; ADR-0021's "8 dirty rectangles (more merge)");
  that frame prices at 29.5 ms.
- **Found and fixed on the way:** every app reply drew the whole screen
  (~47 ms for Day); replies now go through R191's draw-list difference
  (shell `program_event`).

### Version 3 (2026-11-23): files and zones, as built

- **Time zones:** an appointment keeps the wall time of its own zone with
  the zone's tzdata name (`tag::ZONE`), RFC 5545's and Google's way, not
  bare UTC as the row first said: a weekly 9 AM meeting stays at 9 AM
  across a clock change, which a time kept in UTC gets wrong half the
  year (a time from a file in UTC is kept as UTC, its zone "UTC"). Every
  view shows it in the device's zone: the one chosen on the calendars'
  screen (a search over every zone on Earth by city), else guessed from
  the dock PC's offset, a US zone first. A new appointment is kept in the
  device's zone, so it keeps its moment if the device moves; the editor
  says where a time from elsewhere is kept ("KEPT AS 9:00 AM IN NEW
  YORK"). The zones' rules from now on: 526 names, 63 rules, 7.8 KB
  (tools/zones/gen.py from tzdata 2026e); Outlook's own zone names
  ("Pacific Standard Time") matched rule for rule from the file's
  VTIMEZONE.
- **.ics import and export:** the calendars' screen's **Import .ics**
  lists the card's (root and RetroPane folder) and the PC's
  (Documents\RetroPane, Downloads, the Desktop) calendar files together;
  the one chosen is read into a calendar of its own named after the file
  (its own colour: shown, hidden or deleted as one), an appointment
  already kept (the same title, start and zone) left out and counted.
  **Export .ics** writes every appointment, with its notes, repeat, first
  alarm and a VTIMEZONE for each zone used (Outlook needs them), to the
  card or the PC, a piece at a time; a calendar link's VTIMEZONEs now
  reach the device too.

## WM data (wm-compat.md W1 and W4, 2026-12-05)

- **Windows Mobile 5's Calendar kept:** subject, location, start, end, all
  day, reminder, recurrence and its exceptions, busy status, sensitivity,
  categories, notes, attendees and meeting status, time zone.
- **Kept in fields of ours:** what Calendar shows, plus categories and the
  UID (an export keeps the UID it came with, so Outlook updates the event
  instead of doubling it).
- **Kept whole:** every other line of the VEVENT (busy status
  `X-MICROSOFT-CDO-BUSYSTATUS` and `TRANSP`, private `CLASS`, organizer,
  attendees, `RECURRENCE-ID`, `SEQUENCE`, and an `RRULE` the
  store can't hold) in `KEEP`, written back on export. An edit changes
  only its own fields (`Store::change`), so the kept lines stay.
- **Kept as days:** a repeat's days left out (`EXDATE`), as its own wall
  days in `tag::LEFT_OUT` (`rp_pim::left_out`, R550, 2026-12-06): the
  views, Today and the reminders skip them; the file gets them back as one
  `EXDATE` line of the start's kind.
- **Proof:** `an_outlook_meeting_keeps_every_line_through_a_written_file`,
  `a_day_left_out_is_the_events_own_day_whatever_zone_the_file_names_it_in`,
  `a_repeat_shows_on_none_of_the_days_it_leaves_out`.
- **Not yet:** a moved instance shows as its own event; busy status and
  private aren't drawn; one day of a repeat can't be deleted on the
  device (R566, a look question). Each becomes a field of ours when a screen
  needs it; until then nothing is lost.

## WM parity

Windows Mobile 5's Calendar on the X51v (its menus, dialogs and help:
`outres.dll.0409.mui` and `clndr.htm` from the A08 ROM, read into
`local/research/`, findings only here), every feature and piece of
information a row (the rule since 2026-10-16, repeated 2026-12-11). Ours
may show it better or in another place; it may never be missing.

| WM feature or information | WM's | Status | Code | Id | Level | Proof |
|---|---|---|---|---|---|---|
| The agenda: the coming appointments as a list | Agenda view | built | apps/calendar/src/lib.rs | w1 | X51v | 2026-12-21, kit de482bca |
| A day's appointments by the hour | Day view | built | apps/calendar/src/lib.rs | w2 | code | test apps/calendar/src/tests.rs::every_tab_day_and_column_answers_the_stylus (pen) |
| A week at a glance | Week view | built | apps/calendar/src/lib.rs | w3 | code | test apps/calendar/src/tests.rs::month_and_week_unfold_into_one_another (pen) |
| A month at a glance, busy days marked | Month view | built | apps/calendar/src/lib.rs | w4 | code | test apps/calendar/src/tests.rs::month_and_week_unfold_into_one_another (pen) |
| A year at a glance, a day opened from it (ours: twelve glass month tiles on one page, each with its busy days counted and its weeks as strips with the busy days lit, repeats and tasks due included, today ringed, the chosen day white; a day tapped opens in Day, a month's name in Month; reached from Month's name, the menu, and the Calendar button after Month; drawn as merged runs so it fits the frame, a very busy year's weeks as spans) | Year view | built | apps/calendar/src/lib.rs | w5 | code | test apps/calendar/src/tests.rs::the_year_shows_its_busy_days_and_opens_a_day_or_a_month (key, pen) |
| Lunar dates beside the days (the Chinese, Korean and Vietnamese calendars: the international rule) (ours: Settings > Lunar dates; computed from Meeus' new moons and the sun's longitude on each calendar's own clock, no table, checked against the New Years 1900 to 2100, Tết's split years and the leap months; the agenda's day headers carry the date, Month marks each lunar month's first day and full moon; a month's astronomy worked once and kept) | Lunar view | built | shell/pim/src/lunar.rs, apps/calendar/src/lib.rs | w6 | code | test apps/calendar/src/tests.rs::every_setting_by_stylus_and_dpad_survives_a_new_opening (key, pen) |
| Back to today in one tap (ours: the Today softkey) | Go to Today | built | apps/calendar/src/lib.rs | w7 | code | test apps/calendar/src/tests.rs::a_typed_line_is_added_and_the_menu_goes_back_to_today (typed) |
| Go to any date, picked (ours: typed in the search's line the quick-add's way, "dec 25", "next fri", "3/15"; a Go key naming the day appears, Done or a tap opens it in Day) | Go to Date | built | apps/calendar/src/lib.rs | w8 | code | test apps/calendar/src/tests.rs::a_date_typed_in_the_search_goes_there (pen, typed) |
| A new appointment: subject, location, start and end, all day | New Appointment | built | apps/calendar/src/lib.rs | w9 | code | test apps/calendar/src/tests.rs::a_typed_line_is_added_and_the_menu_goes_back_to_today (kept) |
| Repeating appointments, the pattern shown in words | Occurs; Edit Pattern | built | shell/pim/src/repeat.rs, apps/calendar/src/lib.rs | w10 | code | test apps/calendar/src/tests.rs::an_edit_keeps_a_repeat_the_chips_show_only_in_part (kept, pen) |
| A reminder before it, with a sound and snooze | Reminder | built | shell/pim/src/remind.rs, services/audio/src/chime.rs, apps/calendar/src/lib.rs | w11 | code | test apps/calendar/src/tests.rs::several_alerts_are_chips_turned_on_and_off_and_kept (kept, key, pen) |
| Categories given to an appointment, chosen from a list or new (ours: the editor's More page, a typed line with the names already in use offered in the keyboard's strip as it is typed; one name a line in the store, CATEGORIES in files) | Categories | built | apps/calendar/src/lib.rs, shell/pim/src/ics.rs | w12 | code | test apps/calendar/src/tests.rs::the_more_page_keeps_a_note_categories_status_and_private (kept, pen) |
| Busy, free, tentative or out of office shown and chosen (ours: More's STATUS chips; Outlook's X-MICROSOFT-CDO-BUSYSTATUS and TRANSP read and written) | Status | built | apps/calendar/src/lib.rs, shell/pim/src/ics.rs | w13 | code | test apps/calendar/src/tests.rs::the_more_page_keeps_a_note_categories_status_and_private (kept, pen) |
| Private appointments (sensitivity; ours: More's PRIVATE, CLASS:PRIVATE in and out; outside Calendar, on Today, a reminder, the alarm and Classic's gadget, it says "Private appointment") | Sensitivity | built | apps/calendar/src/lib.rs, shell/pim/src/ics.rs, shell/pim/src/store.rs | w14 | code | test apps/calendar/src/tests.rs::the_more_page_keeps_a_note_categories_status_and_private (kept, pen) |
| Notes written on an appointment (ours: More's NOTE, typed in sentences; a longer note from the PC is written back only when changed, never cut) | Notes tab | built | apps/calendar/src/lib.rs | w15 | code | test apps/calendar/src/tests.rs::the_more_page_keeps_a_note_categories_status_and_private (kept, pen) |
| Attendees: required and optional, a meeting request sent to them | Attendees; Send meeting request | blocked: owner 2026-12-11 mail waits on the turnkey sign-in work; TLS is built now (services/tls), the mail program and its sign-in are not: a meeting request travels by e-mail |  | w16 | missing |  |
| A meeting request answered: accept, tentative, decline, propose a new time; reply and forward | Messaging's meeting request | blocked: owner 2026-12-11 mail waits on the turnkey sign-in work; TLS is built now (services/tls), the mail program and its sign-in are not: the request arrives by e-mail |  | w17 | missing |  |
| Delete an appointment, and only one day of a repeat or the series (ours: Delete, then "This day" or "All of them" for a repeat, R566) | Delete Appointment; All or One | built | apps/calendar/src/lib.rs | w18 | code | test apps/calendar/src/tests.rs::a_repeats_delete_leaves_out_only_the_day_it_was_opened_on (pen) |
| Copy an appointment (cut, copy, paste; ours: More's Copy makes the editor a new appointment with everything this one has, its day stepped on the first page, Done adds it) | Edit > Cut, Copy, Paste | built | apps/calendar/src/lib.rs | w19 | code | test apps/calendar/src/tests.rs::copy_makes_a_new_appointment_with_everything_and_leaves_the_original (pen) |
| Beam an appointment | Beam Appointment | blocked: owner 2026-10-18 ADR-0033 P3 and fix 6: beaming is OBEX, which the built-in radio's PIN pairing refuses (HID, A2DP, AVRCP, HFP and HSP only); the secure dongle's, later |  | w20 | missing |  |
| Out of Office (the Exchange server's) | Tools > Out of Office | blocked: owner 2026-11-15 sign off without it: Exchange and online accounts need an app registration and accounts only the user can create, and a server to test against |  | w21 | missing |  |
| Show only some categories (ours: the categories in use as chips on the calendars' screen, any lit show only what holds one of them, tasks too, any case; the title band says "Only Work" while a filter is on, so nothing is hidden without a word) | Filter | built | apps/calendar/src/lib.rs | w22 | code | test apps/calendar/src/tests.rs::chosen_categories_show_only_their_appointments_and_the_band_says_so (pen) |
| Which view it opens in (Settings' Opens on: Today, Agenda, Day, Week or Month) | Options > Start in | built | apps/calendar/src/lib.rs | w23 | code | test apps/calendar/src/tests.rs::every_setting_by_stylus_and_dpad_survives_a_new_opening (key, pen) |
| The week's first day chosen (ours: the region's by default; Settings' Weeks start: Sunday or Monday over it, in the strip, Week and Month) | Options > 1st day of week | built | apps/calendar/src/lib.rs | w24 | code | test apps/calendar/src/tests.rs::every_setting_by_stylus_and_dpad_survives_a_new_opening (key, pen) |
| A week of five or seven days (ours: Settings > Week view, Five days folds Saturday and Sunday to strips wherever the week starts, their appointments still seen as slivers, their room given to the weekdays; a weekend day chosen opens wide as any other) | Options > Week view | built | apps/calendar/src/lib.rs | w25 | code | test apps/calendar/src/tests.rs::every_setting_by_stylus_and_dpad_survives_a_new_opening (key, pen) |
| Half-hour slots in the day (Settings' Half hours in Day: a fainter line each) | Options > Show half hour slots | built | apps/calendar/src/lib.rs | w26 | code | test apps/calendar/src/tests.rs::every_setting_by_stylus_and_dpad_survives_a_new_opening (key, pen) |
| Week numbers shown (Settings' Week numbers: each Month row's ISO week, Outlook's) | Options > Show week numbers | built | apps/calendar/src/lib.rs | w27 | code | test apps/calendar/src/tests.rs::every_setting_by_stylus_and_dpad_survives_a_new_opening (key, pen) |
| A reminder set for every new appointment, its time chosen | Options > Set reminders for new items | built | apps/calendar/src/lib.rs | w28 | code | test apps/calendar/src/tests.rs::every_setting_by_stylus_and_dpad_survives_a_new_opening (key, pen) |
| Icons on an appointment for its reminder, repeat, notes, location, attendees and privacy (ours: always on, no option to find: a bell, a repeat loop, a page, people and a lock drawn crisp at the right of the row in the agenda and of a wide enough block in the day, the title cut short of them; the location is the row's second line already) | Options > Show icons | built | apps/calendar/src/lib.rs | w29 | code | test apps/calendar/src/tests.rs::a_long_day_keeps_every_appointment_on_the_page (shown) |
| Appointments from the PC's Outlook kept and sent back (ours: .ics files from the PC or the card, Outlook's own lines kept whole) | ActiveSync | built | shell/pim/src/ics.rs, apps/calendar/src/files.rs | w30 | code | test apps/calendar/src/tests.rs::a_card_file_is_imported_once_into_its_own_calendar_and_shown_in_the_device_zone (kept, pen) |
| Birthdays from Contacts on their days | Contacts' Birthday | built | shell/pim/src/birthdays.rs, apps/calendar/src/lib.rs | w31 | code | test apps/calendar/src/tests.rs::contacts_birthdays_make_the_birthdays_calendar (shown) |
| Tasks' due dates on the days (WM listed tasks apart) | Tasks | built | apps/calendar/src/lib.rs | w32 | code | test apps/calendar/src/tests.rs::repeating_tasks_show_on_each_of_their_days (shown) |

## What would overturn it

- The user finding the week strip or the zoom slower to use than plain
  chips on the device: then the chips lead and the strip goes.
- A day with many events being common for the user: then Day opens first.
