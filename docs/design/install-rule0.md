# Installer: Rule 0 sheet

A Windows Mobile program comes as a `.cab`. Tapped in File Explorer, it opens
the Installer (R1452, ADR-0043). Its look follows File Explorer's glass and
is a draft: the owner has not picked it.

- **Windows Mobile's way (a finding, known, not read from a device here):**
  the tapped `.cab` is unpacked by `wceload`, which asks where to put it when
  there is a card, shows a bar, writes the files wherever the setup file says
  and the registry, runs the program's own setup library, puts a shortcut in
  the Start menu and may delete the `.cab`. Settings' Remove Programs takes
  it off again.
- **Ours:** says what it is and who made it before a byte is written; unpacks
  a block at a time (330 KB however large the program); keeps every file
  inside the program's own folder, those for `\Windows` and `\My Documents`
  too, and its registry beside them; reads back what the card holds before it
  gets its name; stopped at any moment, it takes back what it wrote; ends
  with the program's own key. The `.cab` is left where it is.
- **Why it wins:** no part of the system can be changed by an installer, one
  that breaks half way leaves nothing behind, and a 12 MB game doesn't need
  24 MB free.
- **Measured:** 114 real installers on the PC, all but about 11 whole
  (2026-12-30; those are damaged or hold no cabinet). Not yet timed on the
  X51v.

## Build list

| Item | From | Status | Code | Id | Level | Proof |
|---|---|---|---|---|---|---|
| Tapped in File Explorer, told of, put on the SD card, started by its own key | owner 2026-12-29 | built | apps/install/src/lib.rs, apps/install/src/job.rs | b1 | code | test apps/install/src/tests.rs::an_installer_is_read_told_of_and_put_on_the_card |
| Given up half way: the card as it was | sheet | built | shell/today/src/installs.rs | b2 | code | test shell/today/src/installs_tests.rs::one_given_up_leaves_the_card_as_it_was |
| Nothing written outside its own folder | sheet | built | shell/today/src/installs.rs | b3 | code | test shell/today/src/installs_tests.rs::nothing_leads_out_of_its_folder_and_nothing_is_out_of_turn |
| Every file held against the card before it gets its name | sheet | built | shell/today/src/installs.rs | b4 | code | test shell/today/src/installs_tests.rs::what_the_card_didnt_keep_gets_no_name |
| Its icon in the Classic theme's Start menu and Programs | owner 2026-12-29 | blocked: owner 2026-12-31 put off: the old programs' work is paused for the drivers and the battery |  | b5 | missing |  |

## WM parity

| WM feature or information | WM's | Status | Code | Id | Level | Proof |
|---|---|---|---|---|---|---|
| A tapped installer puts its program on the device | a tap on the `.cab` | built | apps/install/src/job.rs | w1 | code | test apps/install/src/tests.rs::an_installer_is_read_told_of_and_put_on_the_card |
| How far it is | a bar | built | apps/install/src/lib.rs | w2 | code | test apps/install/src/tests.rs::an_installer_is_read_told_of_and_put_on_the_card |
| Its settings in the registry | the setup file's own list | built | apps/install/src/job.rs | w3 | code | test apps/install/src/tests.rs::an_installer_is_read_told_of_and_put_on_the_card |
| One there already is asked about | "will be removed / reinstalled" | built | apps/install/src/lib.rs | w4 | code | test apps/install/src/tests.rs::one_there_already_waits_for_a_word_and_one_given_up_goes |
| Too little room is said | a message | built | shell/today/src/installs.rs | w5 | code |  |
| A broken installer is said to be one | a message | built | apps/install/src/job.rs | w6 | code | test apps/install/src/tests.rs::what_is_no_installer_or_a_broken_one_writes_nothing |
| Where to put it: the device or a card | a list of places | blocked: owner 2026-12-31 put off: the SD card alone so far; the old programs' work is paused for the drivers and the battery |  | w7 | missing |  |
| The program's own setup library run | setup.dll's Install_Init and Install_Exit | blocked: owner 2026-12-31 put off: the old programs' work is paused for the drivers and the battery |  | w8 | missing |  |
| A shortcut in the Start menu | the setup file's shortcuts | blocked: owner 2026-12-31 put off: the old programs' work is paused for the drivers and the battery |  | w9 | missing |  |
| Taken off again | Settings, Remove Programs | blocked: owner 2026-12-31 put off: the old programs' work is paused for the drivers and the battery |  | w10 | missing |  |
