# Settings (apps/settings): sheet

One app holding every setting (One Settings, R586, the pick A,
2026-12-07), grouped as Windows Mobile grouped them, with a find line over
them. Its design: the module's own notes in `apps/settings/src/lib.rs` and
[classic-desktop.md](classic-desktop.md) (its S0 page). This sheet is the
registry's list for the rules gate (docs/design/app-scope.md).

## Build list

| Item | From | Status | Code | Id | Level | Proof |
|---|---|---|---|---|---|---|
| One page holding every setting, grouped Personal, System, Connections, with a find line | R586 (the pick A, 2026-12-07) | built | apps/settings/src/lib.rs | b1 | code | test apps/settings/src/tests.rs:a_page_at_rest_ends_on_whole_rows_and_its_key_moves_on (shown) |
| Modern or Classic in one tap, the motion chips | classic-desktop.md S0 | built | apps/settings/src/lib.rs | b2 | X51v | today-0240.txt:13294 "system: changed: desktop 1 motion 0 light 2 wallpaper 1 2 glass 60 dim 0 light level 100 s" |
| Wallpaper: the built-in picture, the pack's approved ten, your own picture from the card, glass darkness, dim at night | the board P, 2026-10-12 | built | apps/settings/src/lib.rs | b3 | code | test apps/settings/src/tests.rs:a_tile_changes_the_wallpaper_at_once_and_cancel_puts_it_back (pen, soft) |
| App background: ten styles, a color for each app or one shared | the design, 2026-12-05 | built | apps/settings/src/lib.rs | b4 | code | test apps/settings/src/tests.rs:the_lightness_slider_follows_the_pen_and_the_d_pad_and_cancel_puts_it_back (key, pen, soft) |
| Screen & region: the screen's alignment and the test tools | R586 | built | apps/settings/src/lib.rs | b5 | code | test apps/settings/src/tests.rs::screen_and_region_holds_start_s_three_tools (pen) |
| Today's cards: which cards Today pages through, in what order | R665 | built | apps/settings/src/lib.rs | b6 | code | test apps/settings/src/tests.rs::todays_cards_switch_and_move (pen) |
| About: the version and the credits owed | the kit's About page | built | apps/settings/src/lib.rs | b7 | code | test apps/settings/src/tests.rs::about_shows_the_credits_and_goes_back |
| The D-pad's ring stays on its target as a page changes under it (R705) | 2026-12-11 | built | apps/settings/src/lib.rs, apps/api/src/kit.rs | b8 | code | no test |

## WM parity

What Windows Mobile 5's Settings offered on its three tabs (from WM5's
own Settings as generally documented; to be checked against the X51v's
ROM help pages in `local/imgfs-a08` before a row is called matched, the
verify-yourself rule), a row each.

| WM feature or information | WM's | Status | Code | Id | Level | Proof |
|---|---|---|---|---|---|---|
| The Today screen's look and items | Personal > Today | built | apps/settings/src/lib.rs | w1 | code | test apps/settings/src/tests.rs::todays_cards_switch_and_move (pen) |
| Hardware buttons' programs | Personal > Buttons | built | apps/settings/src/lib.rs | w2 | code | test apps/settings/src/tests.rs::buttons_and_input_sets_each_program_button_s_program (key, pen) |
| Input: keyboard, letter recognizer, word completion | Personal > Input | blocked: owner 2026-12-17 set aside at the stopping point; nothing technical blocks it now: keyboard and word options exist in no page; the page, its look is the to pick first | apps/settings/src/lib.rs | w3 | missing |  |
| Device lock and password (Owner & lock: a PIN set, changed or off, lock after, lock now) | Personal > Lock, Password | built | apps/settings/src/lib.rs | w4 | code | test apps/settings/src/tests.rs::owner_and_lock_asks_the_shell_for_the_pin_and_steps_its_time (pen) |
| Start menu's programs (ours: Buttons & input lists every Start entry but Settings, a tap leaves one out or brings it back; kept with the system's settings on the card, so the shell's Start skips it at once and after a restart; Settings is never hidden, so the way back is always there) | Personal > Menus | built | apps/settings/src/lib.rs, apps/api/src/system.rs, shell/core/src/lib.rs, shell/today/src/syscard.rs | w5 | code | test apps/settings/src/tests.rs::buttons_and_input_chooses_what_start_lists (pen) |
| The name and details (Owner & lock's OWNER INFORMATION, kept in the organizer's store) | Personal > Owner Information | built | apps/settings/src/lib.rs | w6 | code | test apps/settings/src/tests.rs:owner_keeps_who_it_belongs_to_as_typed |
| Sounds and notifications, volume | Personal > Sounds & Notifications | built | apps/settings/src/lib.rs | w7 | code | test apps/settings/src/tests.rs::sounds_and_notifications_sets_the_volume_and_which_sounds_play (key, pen) |
| The version, the device's details | System > About | built | apps/settings/src/lib.rs | w8 | code | test apps/settings/src/tests.rs::about_shows_the_credits_and_goes_back |
| Backlight brightness and timeouts (Brightness & power: the light, the clock face after a time on battery and on the dock) | System > Backlight | built | apps/settings/src/lib.rs | w9 | code | test apps/settings/src/tests.rs::brightness_and_power_sets_the_light_and_the_clock_face_s_times (key, pen) |
| Certificates | System > Certificates | blocked: owner 2026-12-11 waited on TLS, which is built now (lib/tls, services/tls: our own roots); a page listing them, and adding one, is left, its look is the to pick first | apps/settings/src/lib.rs | w10 | missing |  |
| Clock, time zone, alarms (ours: Settings > Clock & alarms; the PC sets the clock on the dock, a time set by hand goes the dock's way, anchored to the real-time clock and the card so it holds across a restart; the zone is Calendar's and Today's one record, stepped through the common zones; alarms are appointments in a hidden calendar of their own, so the one reminder scan rings, rises, snoozes and rings through mute as any alarm, six of them with their days) | System > Clock & Alarms | built | apps/settings/src/lib.rs, shell/pim/src/alarm.rs, apps/api/src/system.rs, shell/today/src/image/input.rs | w11 | code | test apps/settings/src/tests.rs::alarms_are_made_set_kept_and_taken_away (kept, pen) |
| Memory: storage and program memory, running programs (Memory & programs: RAM and the card; the running programs are the switcher's, which shows and closes them) | System > Memory | built | apps/settings/src/lib.rs, shell/core/src/switcher.rs | w12 | code | test apps/settings/src/tests.rs::a_game_on_the_card_is_asked_about_then_taken_away_a_piece_at_a_time (shown) |
| Battery level, charging, power timeouts | System > Power | built | apps/settings/src/lib.rs, shell/today/src/osbatt.rs | w13 | code | test apps/settings/src/tests.rs::brightness_and_power_sets_the_light_and_the_clock_face_s_times (shown) |
| Regional settings: language, units, date and time formats (ours: Screen & region's REGION row opens the region kept with the weather's place: the country sets units, date order and clock at once, each changeable; English is the one language, as the X51v ROM) | System > Regional Settings | built | apps/settings/src/lib.rs, shell/core/src/weather_settings.rs | w14 | code | test apps/settings/src/tests.rs:screen_and_region_holds_start_s_three_tools (pen) |
| Remove programs (ours: Memory & programs lists the card's games, the folders in Ports; a tap asks SURE?, a second takes its whole folder away, deepest first, a few entries a question so the X51v and its music carry on, crash-safe at every step, then the space is counted again; the built-in apps are the OS itself and aren't listed) | System > Remove Programs | built | apps/settings/src/lib.rs, shell/player/src/cardfiles.rs, shell/today/src/image/player.rs | w15 | code | test apps/settings/src/tests.rs::a_game_on_the_card_is_asked_about_then_taken_away_a_piece_at_a_time |
| Screen alignment, orientation, text size | System > Screen | built | apps/settings/src/lib.rs | w16 | code | test apps/settings/src/tests.rs::screen_and_region_holds_start_s_three_tools (pen) |
| Beaming | Connections > Beam | blocked: owner 2026-10-18 ADR-0033 P3 and fix 6: beaming is OBEX, which the built-in radio's PIN pairing refuses; the secure dongle's, later | apps/settings/src/lib.rs | w17 | missing |  |
| Bluetooth | Connections > Bluetooth | built | apps/wireless/src/lib.rs | w18 | code | test apps/settings/src/tests.rs::no_applet_is_left_not_yet (pen) |
| Wi-Fi networks and network cards | Connections > Network Cards, Wireless Manager | built | apps/wireless/src/lib.rs | w19 | code | test apps/settings/src/tests.rs::no_applet_is_left_not_yet (pen) |
| Connections (internet, work, proxies; ours: a web proxy per Wi-Fi network on its IP settings page, as Android keeps it, plain `http://` in absolute form and `https://` through `CONNECT` with the TLS still end to end; home, Tailscale and link-local hosts never sent to it, so no exceptions list to type; Settings' find line finds it by what an applet holds) | Connections > Connections | built | apps/settings/src/lib.rs, apps/wireless/src/lib.rs, apps/api/src/radio.rs, services/wifi/src/proxy.rs, shell/player/src/stream.rs, shell/today/src/oswifi.rs, shell/today/src/osradio.rs | w20 | code | test services/wifi/src/proxy.rs:a_networks_proxy_is_kept_found_replaced_and_removed |
