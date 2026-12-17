# Tasks, Rule 0 (version 2, 2026-11-14)

Version 1 (2026-11-13) was one list of grey rows with a "!" for
priority, everything modern under "Later"; the owner rejected it on
2026-11-14. This version builds what the survey found, under the rules
gate's rule 6 ([app-scope.md](app-scope.md)). Look:
[design-language.md](design-language.md) version 2. Records: the one store
in **internal storage**. Plans it answers to: [apps-and-packs.md](apps-and-packs.md)
(the Tasks row), [ui.md](ui.md) ("tasks with real checkboxes", one tap
from Today).

## The core job

Get a task out of your head in two seconds, see what matters today, and
tick it off with a satisfying tap.

## What others do (findings, not the answer)

| System | What it does well | What it costs |
|---|---|---|
| Windows Mobile 5 Tasks | Real checkboxes; categories; due dates and priority; Outlook sync | A menu to sort; a form to add; no lists, no repeats visible |
| Things 3 | Today / Upcoming / Anytime / Someday; projects with a progress ring; the tick animates; a calm, tinted look | Apple only, no sync to others |
| Todoist | Natural-language quick add ("pay rent every 1st p1 #home") with the words highlighted; colours per project; priorities as coloured flags | Its server for sync |
| Microsoft To Do / Google Tasks | My Day; lists; subtasks (steps); sync with Outlook or Google | Plain look |
| iOS Reminders 18 | Smart lists with counts (Today, Scheduled, Flagged); list colours and icons; subtasks; CalDAV sync | Some features need iCloud |
| Lean Linux (taskwarrior, todo.txt) | Fast typed syntax; urgency computed | Text only |

## Borrow and beat

| Problem | Borrowed | How ours goes further on the X51v |
|---|---|---|
| What matters now | Things' Today; Reminders' smart lists | The home opens on **smart tiles** (Today, Upcoming, Late, All, Flagged) with counts in large numerals over the user's **lists with their colours and a progress ring each**; Today pulls in late tasks first |
| Adding | Todoist's highlighted quick add | One line: "Pay rent fri !1 #home every month" with **date, priority, list and repeat highlighted** as typed and a preview chip row; added to the list on screen |
| Ticking off | Things' animated tick; WM's real boxes | A **round checkbox** in the list's colour that fills with a tick (200 ms) and the row slides to the done group; **swipe right** to complete, **swipe left** for Tomorrow / Next week / Delete |
| Priority | Todoist's coloured flags | **Flags** in red, amber, blue (and none), with the word in the editor (colour never alone) |
| Big jobs | To Do's steps | **Subtasks** under a task with "2 of 5" and a small ring |
| Repeats and reminders | Reminders' alerts | Repeats (daily, weekdays, weekly on days, monthly, yearly, every N, after done); a **reminder** through the same banner and sound as Calendar |
| Calendar | Fantastical's tasks in the calendar | Tasks show on their due days in Calendar's agenda; **"Make a task"** from an appointment |
| Same list everywhere | To Do and Google Tasks sync; Reminders' CalDAV | **CalDAV tasks (VTODO)** and **Google Tasks** through the shared Connections page, over any connection |

## The design

- **Home:** large title "Tasks / 4 due today, 1 late"; a 2 x 2 grid of
  smart tiles (Today, Upcoming, Late, Flagged) with counts in the tint;
  then **My lists**: rows of colour dot, name, progress ring and count;
  "+ List". Softkeys **Back** and **New**.
- **A list:** its name in the list's colour, the add line at the top, open
  tasks grouped by due (Late, Today, Tomorrow, Later this week, Someday),
  each row: round checkbox, title, flag, subtask count, due in words
  ("Tomorrow", "Late 2 days" in red). Done tasks folded at the bottom
  ("12 done").
- **Editor:** title, notes, due date and time, reminder, repeat, flag,
  list (colour chips), subtasks with their own checkboxes. Delete asks in
  place.

- **Repeats as built (2026-11-23):** typed after "every" ("every 3 days",
  "every other week", "every tue and thu", "every month after done"), read
  before the date words so a weekday in a repeat is not the due date, and
  highlighted word for word. A tick moves the one task to its next day
  (past both its due day and today: a late daily task comes back tomorrow,
  not late), keeps its time, opens its steps again and logs the day in the
  task itself (32 days), which the ring, the 7-day count and the streak
  read: no copy per completion, so a daily task never fills the store.
- **Calendar tie-in as built:** a repeating task shows on each of its days
  in Calendar's agenda (after-done ones on their due day); an appointment's
  editor has **Make a task** beside Delete (alone on a calendar link's): the
  title, due on its day, "From Calendar: Mon 1 Jan, 3:00 PM, <place>" in
  the note.
- **Today's tasks line:** "3 TASKS DUE · 1 LATE" on the calendar panel's top
  line opens Tasks. The owner's pick A of three drawn (2026-11-23, R374; B,
  the panel's second row, and C, a third row, were taken out): the panel
  keeps both appointment rows and its size. Shots `docs/img/today-tasks/`.

## Build list

| Item | From | Status | Code |
|---|---|---|---|
| Home with smart tiles and counts (Today, Upcoming, Late, Flagged) and the large title | sheet | built | apps/tasks/src/lib.rs |
| Lists with colours, a progress ring each, made and renamed by the user | apps-and-packs: lists with colours | built | apps/tasks/src/lib.rs, apps/tasks/src/tests.rs |
| Quick add with date, priority, list and repeat highlighted as typed | sheet | built | apps/tasks/src/lib.rs, apps/tasks/src/tests.rs |
| Round checkbox that fills with an animated tick; the row moves to done | sheet | built | apps/tasks/src/lib.rs, shell/core/src/lib.rs |
| Swipe right to complete, swipe left for Tomorrow, Next week, Delete | apps-and-packs: Swipe to complete | built | apps/tasks/src/lib.rs, apps/tasks/src/tests.rs |
| Coloured priority flags (word in the editor) | sheet | built | apps/tasks/src/lib.rs |
| Subtasks with "2 of 5" | apps-and-packs: subtasks | built | apps/tasks/src/lib.rs, apps/tasks/src/tests.rs |
| Repeating tasks (daily, weekdays, weekly on days, monthly, yearly, every N, after done) | apps-and-packs: repeating tasks | built | shell/pim/src/repeat.rs, apps/tasks/src/lib.rs, apps/tasks/src/tests.rs |
| Reminders through the notification banner and sound | apps-and-packs: reminders | built | shell/pim/src/remind.rs, shell/core/src/apps/mod.rs, services/audio/src/chime.rs, shell/today/src/main.rs, shell/core/src/tests.rs |
| Tasks on their due days in Calendar; make a task from an appointment | apps-and-packs: tie-ins with Calendar | built | apps/calendar/src/lib.rs, apps/calendar/src/tests.rs |
| Today screen's tasks line fed from the store | sheet | built | shell/core/src/today_feed.rs, shell/core/src/lib.rs, xtask/src/app_mockups.rs, docs/img/today-tasks/today-tasks.png |
| CalDAV tasks and Google Tasks sync over any connection | sheet | blocked: owner 2026-11-15 sign off without it: CalDAV, CardDAV and Google sign-in need an app registration and accounts only the owner can create, and a server to test against | |
| Search across tasks | sheet | built | apps/tasks/src/lib.rs, apps/tasks/src/tests.rs |
| The light look: the app's own light palette (its content is drawn after the shell's look pass, so rounded shapes keep one colour edge to edge) | sheet | built | shell/core/src/lib.rs, apps/api/src/kit.rs, tools/shell-assets/accents.py |
| Chips and cards as rounded shapes of one colour, no glass art inside (the owner, 2026-11-14: "a box on top of the button") | owner 2026-11-14 | built | apps/api/src/kit.rs, shell/core/src/panel_art.rs |
| Its own program, loaded when opened and released when left | owner 2026-11-14 | built | apps/tasks/src/main.rs, shell/today/src/program.rs |
| Records in internal storage (the card only as the test stage's stand-in) | owner 2026-11-14 | blocked: owner 2026-11-15 sign off without it: internal storage waits on the flash driver; the card stands in, same code and format | |

## WM data (wm-compat.md W1 and W4, 2026-12-05)

- **Windows Mobile 5's Tasks kept:** subject, priority, status, start,
  due, complete and date completed, reminder, recurrence (regenerating or
  fixed), sensitivity, categories, notes.
- **Kept in fields of ours:** all but sensitivity: the start day (tag
  26), due day and time, the flag (iCal 1-3 high, 4 medium, 5 or none no
  flag as Outlook means "Normal", 6-9 low), done and when, repeats with
  "after done" for WM's regenerating ones (`X-RETROPANE-REGENERATE` in a
  file; Exchange ActiveSync's `Regenerate` on the wire), categories, the
  UID, and a step's task (`RELATED-TO`).
- **Kept whole:** sensitivity (`CLASS`), percent done, an in-process
  status and Outlook's own lines, in `KEEP` (`rp_pim::todo`).
- **Proof:** `a_windows_mobile_task_reads_into_the_stores_fields_and_keeps_the_rest`,
  `tasks_go_through_the_store_and_a_written_file_unchanged`.
- **Import and Export (R506, 2026-12-09):** the three-dot menu's
  *Import tasks* lists the card's and the PC's `.ics` files together (the
  apps' one file list, `rp_app::files`, which Calendar and Contacts now
  use too); the chosen file goes into a list named after it (made if
  there is room, eight lists at most, else into the first), a task kept
  already (its UID, or with none its title and due day) is left out and
  counted, and each step is joined to its task by `RELATED-TO` whatever
  the file's order. *Export every task* writes `Tasks YYYY-MM-DD.ics` to
  the card or the PC a piece at a time, a step's `RELATED-TO` naming its
  task's UID. Proof: `tasks_are_imported_from_the_cards_list_and_exported_whole_in_pieces`;
  on the emulator, `emu-apps` exports to the card and reads the file back.

## WM parity

Windows Mobile 5's Tasks on the X51v (its menus, dialogs and help:
`outres.dll.0409.mui` and `tasks.htm` from the owner's A08 ROM, read into
`local/research/`, findings only here), every feature and piece of
information a row (the owner's rule since 2026-10-16, repeated
2026-12-11). Ours may show it better or in another place; it may never
be missing.

| WM feature or information | WM's | Status | Code |
|---|---|---|---|
| A new task by its subject, typed in a bar above the list (ours: quick add, its date, priority, list and repeat understood) | New Task; Tasks entry bar | built | apps/tasks/src/lib.rs |
| Priority high, normal or low, shown on the task | Priority | built | apps/tasks/src/lib.rs |
| A due date, shown in the list | Due; Show start and due dates | built | apps/tasks/src/lib.rs |
| A start date, shown in the list (ours: the open task's chips, none, today, tomorrow or a week on; "starts Dec 21" under it while ahead) | Starts; Show start and due dates | built | apps/tasks/src/lib.rs, shell/pim/src/todo.rs |
| Repeating tasks, fixed or after done | Occurs; Edit Pattern | built | shell/pim/src/repeat.rs, apps/tasks/src/lib.rs |
| A reminder, with a sound | Reminder | built | shell/pim/src/remind.rs, apps/tasks/src/lib.rs |
| A reminder set for every new task (ours: Settings, the hour picked; one already past is not set, so nothing rings the moment a task is added) | Options > Set reminders for new items | built | apps/tasks/src/lib.rs |
| Marked complete by its box, and back to not done | Complete; Change a completed task to incomplete | built | apps/tasks/src/lib.rs |
| Only the active or the completed tasks shown (ours: the smart tiles and the done list) | Filter > Active Tasks, Completed Tasks | built | apps/tasks/src/lib.rs |
| Categories given to a task; the list shown by category (ours: lists with colours; a file's category naming a list files the task there, every task's list goes out as a category, its other categories kept) | Categories; Filter | built | apps/tasks/src/files.rs, shell/pim/src/todo.rs |
| Sorted by status, priority, subject, start or due date (ours: Settings, due then priority, priority then due, name, or start; status is the done ones after the open) | Sort By | built | apps/tasks/src/lib.rs |
| Private tasks (sensitivity; ours: the open task's PRIVATE, read and written as CLASS:PRIVATE; outside Tasks, on Today, a reminder, the alarm and the lock screen, it says "Private task") | Sensitivity | built | shell/pim/src/store.rs, shell/pim/src/todo.rs, shell/core/src/apps/mod.rs, apps/tasks/src/lib.rs |
| Notes written on a task (ours: the open task's NOTE row shows its first line; WRITE... opens it full, typed in sentences) | Notes tab | built | apps/tasks/src/lib.rs |
| A copy of a task made (ours: COPY in the open task; every field but its done day and UID, its steps copied open, the copy opened) | Create Copy | built | apps/tasks/src/lib.rs |
| Delete a task | Delete Task | built | apps/tasks/src/lib.rs |
| Beam a task | Beam Task | blocked: owner 2026-10-18 ADR-0033 P3 and fix 6: beaming is OBEX, which the built-in radio's PIN pairing refuses (HID, A2DP, AVRCP, HFP and HSP only); the secure dongle's, later |  |
| Find a task by its words | Locate a task (Search) | built | apps/tasks/src/lib.rs |
| Tasks from the PC's Outlook kept and sent back (ours: .ics files from the PC or the card, Outlook's own lines kept whole) | ActiveSync | built | shell/pim/src/todo.rs, apps/tasks/src/lib.rs |

## What would overturn it

- Swipes misfiring with the stylus on the real panel: then the swipe
  needs a longer travel, or the left swipe's choices move to a hold.
