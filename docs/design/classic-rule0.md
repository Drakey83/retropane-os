# Classic desktop (apps/classic): sheet

Windows Mobile 5's home modernised at stylus scale (the votes C1-C10 of
2026-12-04). Its design: [classic-desktop.md](classic-desktop.md). This
sheet is the registry's list for the rules gate (docs/design/app-scope.md).

## Build list

| Item | From | Status | Code | Id | Level | Proof |
|---|---|---|---|---|---|---|
| The weather widget over free glossy icons, one tap opens | classic-desktop.md C1, D1, D2 | built | apps/classic/src/lib.rs | b1 | code | test apps/classic/src/tests.rs::a_press_says_exactly_which_app_its_lift_opens (pen, shown) |
| Hold for an icon's menu; hold and drag to move it, the others making room | classic-desktop.md D3, C9 A | built | apps/classic/src/lib.rs | b2 | code | test apps/classic/src/tests.rs::move_by_the_keys_walks_an_icon_through_the_grid (key, pen) |
| The desktop's own menu | classic-desktop.md D4 | built | apps/classic/src/lib.rs | b3 | code | test apps/classic/src/tests.rs::the_desktop_menu_by_hold_and_by_edit_today_and_every_row (key, pen) |
| WM5's Start menu with a find line, most used counted on the device only | classic-desktop.md S1 | built | apps/classic/src/lib.rs | b4 | code | test apps/classic/src/tests.rs::start_every_row_by_tap_and_keys_and_the_find_line (pen) |
| Blue glass bars in the light look, black in the dark; calm motion | classic-desktop.md B4, C6 | built | apps/classic/src/lib.rs | b5 | code | test apps/classic/src/tests.rs::the_home_and_start_fit_one_frame_with_room_for_the_keyboard (shown) |
| Every part by the D-pad and the stylus; scrolls 1:1 when taller than its window | the rule 2026-12-03 | built | apps/classic/src/lib.rs | b6 | code | test apps/classic/src/tests.rs:start_every_row_by_tap_and_keys_and_the_find_line (pen, typed) |

## WM parity

What Windows Mobile 5's Today screen and Start menu offered (from WM5 as
generally documented; to be checked against the X51v's ROM help pages in
`local/imgfs-a08` before a row is called matched), a row each.

| WM feature or information | WM's | Status | Code | Id | Level | Proof |
|---|---|---|---|---|---|---|
| The date and time | Today's title bar and Date item | built | apps/classic/src/lib.rs | w1 | code | test apps/classic/src/tests.rs::the_icons_are_asked_for_by_size_and_cut_into_pictures (shown) |
| The information (W3's OWNER gadget, the name from Settings > Owner; a tap opens Settings) | Today's Owner Info item | built | apps/classic/src/lib.rs | w2 | code | test apps/classic/src/tests.rs:w3_gadgets_show_todays_glances_and_open_their_apps (pen, shown) |
| The next appointment (W3's NEXT gadget: the next one still to come today, its time and title, a private one by its kind; a tap opens Calendar) | Today's Calendar item | built | apps/classic/src/lib.rs | w3 | code | test apps/classic/src/tests.rs::w3_gadgets_show_todays_glances_and_open_their_apps (pen, shown) |
| Tasks due (W3's TASKS gadget: how many due, how many late, the first; a tap opens Tasks) | Today's Tasks item | built | apps/classic/src/lib.rs | w4 | code | test apps/classic/src/tests.rs::w3_gadgets_show_todays_glances_and_open_their_apps (pen, shown) |
| Unread messages | Today's Messaging item | blocked: owner 2026-12-11 mail waits on the turnkey sign-in work; TLS is built now (services/tls), the mail program and its sign-in are not: no unread count exists | apps/classic/src/lib.rs | w5 | missing |  |
| Six recent programs | Start menu's recent row | built | apps/classic/src/lib.rs | w6 | code | test apps/classic/src/tests.rs::start_every_row_by_tap_and_keys_and_the_find_line |
| Every program by its folder | Start > Programs | built | apps/classic/src/lib.rs | w7 | code | test apps/classic/src/tests.rs::programs_are_headed_by_folder_and_walked_in_that_order (pen) |
| Settings and Find | Start menu's foot | built | apps/classic/src/lib.rs | w8 | code | test apps/classic/src/tests.rs::start_settings_row_is_where_the_walks_tap (pen) |
| Battery and connection status | Today's title bar icons | built | shell/core/src/lib.rs | w9 | code | test apps/classic/src/tests.rs::the_home_and_start_fit_one_frame_with_room_for_the_keyboard (shown) |
| A wallpaper behind it | Today's background picture | built | apps/classic/src/lib.rs | w10 | code | no test |
| Help | Start menu's foot | blocked: owner 2026-12-25 design decisions are the user's, asked before building: what Help shows (found 2026-12-25: this was marked built, and answers "Not yet: Help") |  | w11 | missing |  |
