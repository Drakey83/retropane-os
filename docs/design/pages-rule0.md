# The ring's pages (apps/home): sheet

The pages program (`apps/home`, `rp-app-home`) draws the seven pages of
Modern's carousel beside Today: Games, Applications, Music, Videos,
Pictures, Agenda and System (`rp_app::system::RING_PAGES`). Its design is
[spb-pages.md](spb-pages.md) (SPB Mobile Shell researched, then Rule 0'd
for the X51v); this sheet is the registry's list for the rules gate
(docs/design/app-scope.md): what is built, and what Windows Mobile 5
offered in the places these pages replace.

## Build list

| Item | From | Status | Code | Id | Level | Proof |
|---|---|---|---|---|---|---|
| Seven pages beside Today, each by stylus, finger and D-pad; every target reached by the D-pad | spb-pages.md SPB-7f | built | apps/home/src/lib.rs | b1 | code | test apps/home/src/tests.rs::the_d_pad_past_a_side_turns_straight_to_the_card_beside (key, soft) |
| A sideways swipe or the D-pad past a side lifts the carousel with the page beside in the glow; the softkeys turn to the pages they name (kit os-0018, R701) | 2026-12-11 | built | apps/home/src/lib.rs, shell/core/src/desktop.rs | b2 | code | test apps/home/src/tests.rs:a_swipe_lifts_the_carousel_on_the_page_beside_and_a_short_one_does_nothing (pen) |
| Games: Half-Life's tile and Play | spb-pages.md "The Games page, the SPB way" | built | apps/home/src/lib.rs | b3 | code | test apps/home/src/tests.rs::play_starts_the_game_and_its_tile_too (key, pen) |
| Applications: every program as a grid of the Classic desktop's own icons | spb-pages.md SPB-7f | built | apps/home/src/lib.rs | b4 | code | test apps/home/src/tests.rs::every_program_opens_where_it_says (pen) |
| Pictures: the card's pictures as 96 px thumbnails, read a piece at a time; one tap sets the wallpaper | spb-pages.md SPB-7f | built | apps/home/src/lib.rs | b5 | code | test apps/home/src/tests.rs::a_picture_chosen_becomes_the_wallpaper (key, pen) |
| Music and Videos: the card's files listed | spb-pages.md SPB-7f | built | apps/home/src/lib.rs | b6 | code | test apps/home/src/tests.rs::a_station_started_in_the_app_is_on_the_card_when_it_comes_back (shown) |
| A music player that plays them, Bluetooth headsets included (2026-12-11, R708) | 2026-12-11 | built | apps/home/src/lib.rs, apps/music/src/music_app.rs, services/bt-x51v/src/sink.rs | b7 | code | test apps/home/src/tests.rs:the_playing_song_shows_its_words_and_its_cover |
| Agenda: the clock, today's appointments and tasks, a late one marked | spb-pages.md SPB-7f | built | apps/home/src/lib.rs | b8 | code | test apps/home/src/tests.rs::the_agenda_reads_today_and_the_tasks_due_from_the_store (shown) |
| System: the status keys (Wi-Fi and Bluetooth live) and the key into Settings | R586, R682 | built | apps/home/src/lib.rs | b9 | code | test apps/home/src/tests.rs::system_keeps_its_status_keys_and_one_key_into_settings (key, pen, shown) |
| Lists scroll by the 3D core with their glass, row highlights inset clear of the cards' corners (R702, R705) | 2026-12-11 | built | apps/home/src/lib.rs, services/graphics/src/compose.rs | b10 | code | no test |
| Games: the Add a game tile | spb-pages.md "The Games page, the SPB way" | blocked: owner 2026-12-25 design decisions are the user's, asked before building: how a game is added (found 2026-12-25: this was marked built, and answers "Not yet") |  | b11 | missing |  |

## WM parity

What Windows Mobile 5 offered in the places these pages replace (from
Windows Mobile 5's own screens as generally documented; to be checked
against the X51v's ROM help pages in `local/imgfs-a08` before any row is
called matched, the verify-yourself rule), a row each.

| WM feature or information | WM's | Status | Code | Id | Level | Proof |
|---|---|---|---|---|---|---|
| Every installed program reachable | Start > Programs, a folder window of icons | built | apps/home/src/lib.rs | w1 | code | test apps/home/src/tests.rs::every_program_opens_where_it_says (pen) |
| Programs in folders, sorted by name | Programs' subfolders (Games, Accessories) | blocked: owner 2026-12-17 set aside at the stopping point; nothing technical blocks it now: folders in Applications, its look is the to pick first | apps/home/src/lib.rs | w2 | missing |  |
| The games installed | Programs > Games (Solitaire, Bubble Breaker) | built | apps/home/src/lib.rs | w3 | X51v | today-0275.txt:5762 "music: song 255 stopped for the game: 14 s played from 44100 Hz, 5040 blocks sent, 146 car" |
| Pictures as thumbnails by folder | Pictures & Videos' thumbnail view, its folder list | blocked: owner 2026-12-17 set aside at the stopping point; nothing technical blocks it now: the folder list, its look is the to pick first | apps/home/src/lib.rs | w4 | missing |  |
| A picture full screen, the next and previous by the D-pad | Pictures & Videos' view | blocked: owner 2026-12-17 set aside at the stopping point; nothing technical blocks it now: the full-screen picture (the Videos app's whole-screen way serves), its look is the to pick first | apps/home/src/lib.rs | w5 | missing |  |
| A slide show | Pictures & Videos > Play Slide Show | blocked: owner 2026-12-17 set aside at the stopping point; nothing technical blocks it now: follows w5 | apps/home/src/lib.rs | w6 | missing |  |
| A picture as the Today background | Pictures & Videos > Set as Today Background | built | apps/home/src/lib.rs | w7 | code | test apps/home/src/tests.rs::a_picture_chosen_becomes_the_wallpaper (key, pen) |
| Rotate, crop, autocorrect a picture | Pictures & Videos > Edit | blocked: owner 2026-12-17 set aside at the stopping point; nothing technical blocks it now: follows w5 | apps/home/src/lib.rs | w8 | missing |  |
| A picture's details (size, date, file) | Pictures & Videos > Properties | blocked: owner 2026-12-17 set aside at the stopping point; nothing technical blocks it now: size, date and file are known to the card reader; where they show, its look is the to pick first | apps/home/src/lib.rs | w9 | missing |  |
| Videos played | Pictures & Videos and Windows Media Player | built | apps/home/src/lib.rs, apps/videos/src/lib.rs | w10 | code | no test |
| Music by artist, album, genre, all music (the Music page's LIBRARY and its record open the Music app on them) | Windows Media Player 10's library | built | apps/home/src/lib.rs, apps/music/src/music_app.rs | w11 | code | test apps/home/src/tests.rs::the_record_on_the_page_opens_the_music_program |
| Now playing, a queue, playlists (the page's deck and Up Next; the Music app's queue and playlists one tap away) | Windows Media Player's Now Playing and playlists | built | apps/home/src/lib.rs, apps/music/src/music_app.rs | w12 | code | test apps/home/src/tests.rs::the_cards_covers_come_while_a_song_plays (shown) |
| Play, pause, next, previous, seek, volume, shuffle, repeat (the page's own keys, seek bar and volume slider; shuffle and repeat in the Music app) | Windows Media Player's controls | built | apps/home/src/lib.rs, apps/music/src/music_app.rs | w13 | code | test apps/home/src/tests.rs::system_s_sound_row_shows_and_sets_the_volume |
| A song's title, artist, album, time | Windows Media Player's playback screen | built | apps/home/src/lib.rs, apps/music/src/music_app.rs | w14 | code | test apps/home/src/tests.rs::the_cards_covers_come_while_a_song_plays (shown) |
| The date, today's appointments, tasks due | Today screen's Calendar and Tasks items | built | apps/home/src/lib.rs | w15 | code | test apps/home/src/tests.rs::the_agenda_reads_today_and_the_tasks_due_from_the_store (pen, shown) |
| Unread messages | Today screen's Messaging item | blocked: owner 2026-12-11 mail waits on the turnkey sign-in work; TLS is built now (services/tls), the mail program and its sign-in are not: no unread count exists | apps/home/src/lib.rs | w16 | missing |  |
| Battery level, charging (System's Battery key: its level off the dock, CHARGING or FULL on it; a tap opens Settings) | Settings > System > Power | built | apps/home/src/lib.rs, shell/today/src/osbatt.rs | w17 | code | test apps/home/src/tests.rs::system_s_sound_row_shows_and_sets_the_volume (shown) |
| Wi-Fi and Bluetooth on or off | Wireless Manager | built | apps/home/src/lib.rs | w18 | code | test apps/home/src/tests.rs::system_and_games_show_the_radios_as_they_are (pen) |
| Backlight, memory, clock and the rest of Settings | Settings' Personal, System and Connections tabs | built | apps/home/src/lib.rs | w19 | code | test apps/home/src/tests.rs::system_keeps_its_status_keys_and_one_key_into_settings (key, pen) |
