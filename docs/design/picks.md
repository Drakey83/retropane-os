# His design picks, and the commit that holds each

`cargo xtask os-build --stage` refuses a kit whose code lacks a pick marked
`in`, and names it (R1148; kit 21 went out without several, 2026-12-26).
`cargo xtask picks` says where each stands, without building.

- A new pick gets its line the day the user makes it: `waits: <why>` until
  it is built, then `in <commit>`.
- Work brought over as a new commit (not merged) changes the hash here in
  the same commit.
- What `waits` is printed as "not in this kit": it goes on the test card.
- git knows that a commit went in, not that a later change kept it: so each
  names the tests that fail without it, and one gone from the code is
  refused too. `none` where no test holds the look: those are for the eyes.
- A line never leaves the list (its history is read): a pick the user
  drops is `waits: he dropped it, <date>`, and a pick keeps the name it
  was given.

First filled from the Videos session's reading of kit 21's code, the join
and the branches (2026-12-26).

| Pick | Row | Where | Test |
|---|---|---|---|
| Songs D with growing letters and stars | R1103 | in 1f97d9aec | none |
| Radio H3 and F3, Radio the last foot tab | R1013 | in 1f97d9aec | radio_is_a_foot_tab_on_now_playing_and_the_library |
| Music app B, Now Playing K1 and N1 | Music | in 1f97d9aec | now_playing_is_whole_on_its_page |
| Videos page B, full screen 1 | R1111 | in 1f97d9aec | the_full_screens_bar_hides_by_itself_and_a_touch_only_brings_it_back |
| Volume C in the title bar | volume | in 1f97d9aec | the_title_bar_speaker_drops_the_volume_sheet_and_sets_the_level |
| Title bar marks C | title bar | in 1f97d9aec | weather_has_the_minimize_and_x_every_full_screen_app_has |
| Lock B | lock | in 1f97d9aec | none |
| More-below B | R809 | in 1f97d9aec | none |
| Classic's extra icon pages A | Classic | in 1f97d9aec | pages_are_made_on_either_side_and_filled |
| Settings heroes A, Wi-Fi and Bluetooth heroes | Settings | in 1f97d9aec | none |
| Calendar banner A | Calendar | in 1f97d9aec | none |
| Keyboard in three sizes, typing box C | R1128 | in 1f97d9aec | every_size_keeps_every_job |
| Notes blocks A | Notes | in 1f97d9aec | ink_text_and_lists_go_in_any_order_each_stroke_in_its_block |
| Contact's label row B | R1140 | in 29c9c92a1 | a_label_is_typed_with_its_number_in_view |
| The whole Music card opens Music | R1194 | in 7bcdc0f22 | all_of_the_music_card_opens_the_app |
| Music's round corners | R1172 | in 7bcdc0f22 | nothing_laid_in_a_pane_stands_past_its_round_corners |
| Sky and standby fixes | R1192, R1193 | in dcb24a09e | the_sky_asks_for_no_step_where_today_is_not_drawn |
| Music pages: Artists C, Genres A, Spotify B | Music pages | in a7f6fb09f | artists_turn_open_and_play, spotify_s_page_plays_what_played_last |
| Videos card | R1111 | in ff25a2c62 | every_film_of_the_videos_card_plays_there_by_stylus_and_by_d_pad |
| App switcher the way | R1197, R479 | in f97b5ecd7 | flicked_to_either_side_it_closes_there_and_the_next_comes_without_a_jump |
| Keyboard's size button C | R1128 | in c20ce184f | none |
| Keyboard's button in Classic's Start search, A, bottom bar | R1128 | in 076f16d2f | the_page_dots_give_way_to_the_keyboard_s_button_only_while_start_is_typed_in, classic_s_find_line_has_the_keyboard_s_button |
| Classic's bottom keys press dark blue, B | R1128 | in 8ba830ce9 | classic_s_bottom_keys_press_in_the_blue_bar_s_own_blue |
| Clock over apps with the song's name | R136 | in 449acec3d | none |
| Contacts' initials on dark discs C | R1174 | in 5e3804103 | a_person_s_disc_follows_the_look_and_its_initials_read |
| 1 LATE in red A | R1173 | in 5e3804103 | every_word_of_every_app_reads_in_both_looks |
| Radar marks B | R1176 | in 5e3804103 | the_play_mark_is_a_smooth_triangle, the_two_bars_are_told_from_a_key_without_them |
| Section names' double glow B | R1191 | in 5e3804103 | every_word_of_every_app_reads_in_both_looks |
| Alarm over the PIN lock A | R1182 | in 5e3804103 | an_alarm_is_seen_and_stopped_over_the_lock_and_the_pin_stays |
| Ring reorder 1A, Classic pages 2A and B, 3A, widgets 4A | R1146 | in 6f0ee9bf1 | a_still_press_lifts_the_card_under_it_and_a_drag_carries_it, the_gallery_adds_every_widget_by_the_keys_and_the_stylus |
| Clear glass B | R901 | in bdfc01469 | the_glass_is_thickened_just_enough |
| Start mark D | R127 | in c6c80a580 | none |
| The station's dials on Weather's Now | R157 | in c6c80a580 | the_stations_gauges_fit_now_and_each_opens_its_chart |
| Contacts' street map B | R477 | in 306feb5b4 | a_street_is_named_where_it_shows |
| A quick flick to Today, one picture that fades | R1197 | in 2e4ffbe60 | a_flick_to_today_moves_the_card_in_the_picture_that_fades |
| Swipe up A: any swipe opens the open apps, a second goes to Today | R1245 | in 94f0575ad | any_stroke_up_the_bar_opens_the_open_apps_and_a_second_goes_to_today |
| The brightness slider's night part in amber, with its line | R1151 | in 4a28df0d9 | the_brightness_slider_marks_its_night_part |
| Headphones page B | R740 | in f11478dc6 | none |
| The banner for a song the headset won't take | R856 | in c0cf296e2 | a_headset_that_takes_no_music_is_said_with_the_speaker_offered, three_seconds_of_silence_are_said_once |
| Radar from the weather service, B | R159 | in d7e69d62e | the_relay_draws_the_weather_service_s_rain_the_x51v_reads, the_weather_service_s_rain_is_named_and_never_mixed_with_rainviewer_s |
| Weather's day page A | R476 | in eed8463e4 | a_day_opens_its_own_page_and_the_days_turn, a_day_without_its_hours_says_so_and_they_are_asked_for_sparingly |
| Bluetooth and Wi-Fi shortcut F, the Map | R843 | in 403e9ea0f | the_map_opens_from_the_bar_and_connects_the_headset_in_one_tap |
| LegacySync's app on the Axim A | R940 | in 872fd6984 | the_app_is_the_picked_picture, the_d_pad_and_the_stylus_reach_everything |
| LegacySync's icon B | R940 | in e8cb2720c | legacysync_is_on_applications, legacysync_is_on_the_desktop_and_in_start |
| LegacySync's VPN page A | R1145 | waits: not built | - |
| Startup screen B, shutdown screen A, sound Q | R860 | in 8bb9f9a3a | start_has_no_globe_until_it_lands_and_the_way_out_begins_from_today |
| Games A with ten games | R682 | in 76c932951 | ten_games_are_last_played_first_found_by_a_letter_and_started, games_show_from_either_card |
| Games A with ten games, System A | R682 | in 76c932951, f80e93081 | ten_games_are_last_played_first_found_by_a_letter_and_started, system_s_dials_have_their_arcs_when_a_share_comes_later |
| "Add a game" B: tiles, the cards' keys above them, Find (2026-12-26) | R682 | in 76c932951 | a_game_is_added_and_taken_off_and_looks_like_any_other, the_d_pad_reaches_every_program |
| System A, three instruments | R682 | in f80e93081 | system_s_dials_have_their_arcs_when_a_share_comes_later |
| One scrolling photo grid B | R478 | in 27c66a005 | the_picture_grid_scrolls_through_them_all_read_ahead_and_once, the_d_pad_walks_the_whole_picture_grid_and_the_one_tried_is_kept |
| Tinted glass everywhere B | R487 | in c2fb2ec85 | nothing_laid_in_a_pane_stands_past_its_round_corners |
| Up Next line B | R1065 | in a78a1bdac | now_playing_is_whole_on_its_page, the_up_next_line_holds_any_names |
| Blurred screen C | R482 | in 44098169d | the_ground_is_the_picture_blurred_at_half_its_light |
| Choosing several A | R692 | in ab2c70a50 | a_name_held_chooses_several_and_deletes_them_together, a_note_held_chooses_several_and_deletes_them_together, a_chosen_note_shows_its_check_on_the_large_sheet_too |
| Lyrics timing in the corner | R1078 | in 907fe3645 | the_words_are_set_sooner_and_later_and_kept_with_the_song, the_words_time_is_there_when_music_opens_again |
| File Explorer D, one list first | R1352 | waits: reading built, not in a kit; writing built, switched off | - |
| File Explorer shows only SD and CF until Axim and PC have files | R1352, R1361 | waits: built, not in a kit | - |
| File Explorer's Trash can page, one can a card | R1352 | waits: not built, comes with the writing | - |
| File Explorer's Delete goes to the can at once, with UNDO | R1352 | waits: not built, comes with the writing | - |
| File Explorer's red card before emptying the can or deleting inside it | R1352 | waits: the card built, switched off with the writing | - |
