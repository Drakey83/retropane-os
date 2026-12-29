# The Music app against Windows Mobile's player, and past it (R763)

kit os-0028 (2026-12-13). The rule since 2026-10-16: every app at least
Windows Mobile's feature set, then better (CLAUDE.md rule 0).

**Sources (facts only, paraphrased; Microsoft's files stay in `local/`):**
the X51v's own Windows Media Player 10 Mobile (`local/imgfs-a08`: its
string table in `wmploc.dll` and its help page `wmppc.htm`), and handset
manuals of the same player for the menus by screen (HTC, Motorola, HP,
Palm, on manualslib). Nothing here is from memory.

## What Windows Mobile's player does

**Library screen.** Libraries by storage (the device, each card), each
with music by artist, album, genre and all songs; video, TV, playlists.
A card put in is offered a search; "Update Library" searches again with a
count of files found and added. Menu: Queue Up (onto the end of Now
Playing), Delete from Library (and, asked, from the device), Now Playing,
Update Library, Open File, Open URL (with a history), Properties.

**Playback screen.** Play/Pause, Stop, previous and next, fast forward and
rewind held, a seek bar, volume up and down on the screen, a star rating
(tapped), the title and artist, state words (Buffering, Paused, Fast
Forwarding ...), "Up Next" naming the next song. Menu: Library, Play or
Pause, Stop, Shuffle/Repeat, Full Screen, Options, Properties, About.

**Now Playing list.** The queue as a list: Move Up, Move Down, Remove from
Playlist, Clear Now Playing (asked first), Save Playlist (named), Error
Details for a song that would not play.

**Properties.** Title, artist, album artist, album, genre, track number,
length, bit rate, audio codec and format, play count, rating, location,
protected or not.

**Options (tabs).** Playback: show time as elapsed or remaining; resume
after a phone call; start on the Library screen. Video: full screen never,
when oversized or always; scale to fit. Network: connection speed,
protocols, UDP port. Skins: choose one. Buttons: assign any hardware key
to Play/Pause, Stop, Next, Previous, Volume Up/Down, Fast Forward, Rewind,
Mute, Rating, Full Screen (press to assign, reset, none).

**Also:** the volume keys, mute, a list sorted ignoring "the" and "a",
equalizer (on some handsets), landscape and portrait skins.

## What ours has today (kit os-0028)

Now Playing (the deck, a seek bar by pen and D-pad, Play/Pause, previous,
next, shuffle and repeat, Up Next from the OS's queue), Songs (by title in
letter groups with a rail), Albums (covers), Artists, an album's and an
artist's songs, Play All and Shuffle All, the queue kept in the OS (songs
go on with the app closed). Covers from the song, the album's folder, or
found online and kept.

## The gap (Windows Mobile has it, ours does not)

| Windows Mobile | Ours | Plan |
| --- | --- | --- |
| Menu on every screen | none | the apps' menu (the shell's, as every app), by softkey |
| Volume up, down, mute on screen and by keys | **none anywhere** (R764) | a volume slider on Now Playing and in the system's place; the speaker's codec and a headset's (AVRCP absolute volume) both set |
| Stop | Pause only | Stop in the menu |
| Fast forward, rewind held | seek bar only | held Next and Back scrub, faster the longer held |
| Now Playing list: move, remove, clear, save | Up Next shows, can't edit | the queue editable: move by drag or D-pad, remove, clear (asked), save as a playlist |
| Playlists: make, open, delete | none | playlists saved on the card (M3U8, which every player reads) |
| Queue Up from the library | none | "Play next" and "Add to queue" on any song, album or artist |
| Genre view | none | Genres beside Albums and Artists |
| Properties | none | a song's details: its tags, length, format, bit rate, rate, file, plays |
| Ratings | none | stars, kept in the library's own file |
| Delete from library or card | none | Remove, asked, from the library or the card |
| Update Library, a new card found | read once per start | rescan in the menu; a card put in is read again |
| Options: time elapsed or remaining, start screen, buttons | none | Settings in the menu (below) |
| Hardware buttons assignable | fixed | the X51v's keys assignable to the player's actions |
| Error details | a song that fails is skipped silently | the reason named |
| Open URL (streaming) | none | Internet radio (R-later, with the dock's internet) |

## Past it: what today's players do and ours should (rule 0)

| Today's way | Why it wins on the X51v |
| --- | --- |
| Gapless playback (an album's tracks joined with no gap) | the decoder already runs ahead in the OS's queue: the next song's first block decoded before the last ends |
| ReplayGain (each song's loudness evened from its tags) | no jump in volume between songs from different albums; costs one multiply a sample |
| A sleep timer | the device stops the music and sleeps: battery |
| Equalizer with presets, and a loudness curve for the small speaker | the X51v's speaker is tiny: a fitted bass and treble curve made offline for it |
| Search by typing (title, artist, album) | a big library found in a few letters, not scrolled |
| Resume where a song or the list left off, across restarts | the OS keeps the queue; the place kept on the card too |
| Album artist grouping and "Various Artists" | compilations kept together, as WMP 10 on the PC did |
| Recently added, most played | from the library's own counts, no scan |
| Lyrics (embedded USLT tags) | already in the tags the reader walks |
| The lock screen and standby clock show and control the song | the standby face already runs during music (R753) |

## Settings (in the menu)

Playback: crossfade or gapless; ReplayGain off, by track, by album; time
elapsed or remaining; resume where it left off. Sound: the equalizer and
its presets; the speaker's loudness curve. Library: the folders read; read
again now; a new card read on its own. Buttons: each X51v key's action.
Sleep timer. About (the decoders and their licenses).

## Order

1. The volume control (R764), the editable queue and the menu with Stop,
   Properties and Settings, each screen as the shell's full-screen app
   (R763's opening, window and menu).
2. Playlists, Queue Up and Play next, Genres, ratings, remove, rescan.
3. Gapless, ReplayGain, sleep timer, equalizer, search, resume.
4. Lyrics, recently added, most played, hardware button assignment.

The look of each new screen goes to the user as mock-ups first (the
call: visual design); the features and their order are Claude's.

## WM parity

Every feature and piece of information Windows Media Player 10 Mobile
offered, a row each (the registry's check, `docs/design/app-scope.md`).

| Windows Mobile | Ours | Status | Code | Id | Level | Proof |
|---|---|---|---|---|---|---|
| Library by artist, album, all music | Songs, Albums, Artists tabs, one walk of the card | built | apps/music/src/music_app.rs | w1 | code | test apps/music/src/tests.rs::a_finger_on_the_letters_moves_the_list_and_grows_them (shown) |
| Now Playing screen: title, artist, album, art, time, seek | the deck: cover, needle, time, seek bar | built | apps/music/src/music_app.rs, apps/home/src/lib.rs | w2 | code | test apps/music/src/tests.rs::a_flicked_dial_spins_on_and_slows_to_a_station (shown) |
| Play, pause, next, previous | the deck's orbs and the D-pad | built | apps/music/src/music_events.rs, apps/home/src/lib.rs | w3 | X51v | os-0038-a50-card.txt:6821 "music: song 10 skipped: 0 s played from 0 Hz, 0 blocks sent, 9 card reads (longest 4212 us" |
| Shuffle and repeat | the Now Playing keys and Settings | built | apps/music/src/music_app.rs, shell/player/src/queue.rs | w4 | code | test apps/music/src/tests.rs::up_next_shows_the_os_s_queue_and_the_modes_its_keys (pen) |
| Menu on every screen | the apps' menu in the Music program | built | apps/music/src/music_app.rs, apps/music/src/main.rs | w5 | code | test apps/music/src/tests.rs::a_card_song_after_spotify_gets_its_own_cover (shown) |
| Volume up, down | Now Playing's slider, one taper for the speaker and a headset | built | apps/music/src/music_app.rs, drivers/wm8750/src/lib.rs | w6 | X51v | today-0239-full.txt:6144 "music: volume 51 at 2331931 ms" |
| Mute | the slider to 0 | built | apps/music/src/music_app.rs | w7 | code | no test |
| Stop | the menu's Stop | built | apps/music/src/music_app.rs | w8 | X51v | today-0274.txt:4255 "music: song 255 stopped: 37 s played from 48000 Hz, 12800 blocks sent, 124 card reads (lon" |
| Properties | the menu's Song details | built | apps/music/src/music_app.rs | w9 | code | test apps/music/src/tests.rs::the_music_program_is_a_full_screen_app_with_the_menu |
| Update Library | the menu's Read the card again | built | apps/music/src/music_app.rs | w10 | code | no test |
| Options: time elapsed or remaining | Settings: Time shown | built | apps/music/src/music_app.rs | w11 | code | test apps/music/src/tests.rs::the_music_program_s_menu_stops_and_its_settings_act |
| Options: start screen | Settings: Opens on | built | apps/music/src/music_app.rs | w12 | code | no test |
| Fast forward, rewind held | held Next and Back scrub, 5 s steps then 20 s | built | apps/music/src/music_events.rs, apps/music/src/music_app.rs, apps/home/src/lib.rs | w13 | code | test apps/music/src/tests.rs::next_held_scrubs_and_a_tap_still_skips (pen) |
| Now Playing list: remove, clear | a held Up Next row's Remove from queue; the menu's Clear the queue | built | apps/music/src/music_app.rs, shell/player/src/queue.rs | w14 | code | test apps/music/src/tests.rs::a_held_song_s_menu_queues_it_up |
| Now Playing list: move | a held Up Next row's (or the D-pad's focused row's) Move up and Move down, the player's `up n` and `down n`; never past the song playing (drag grips: the look is on the sheet, R770) | built | apps/music/src/music_app.rs, shell/player/src/queue.rs, shell/today/src/main.rs | w15 | code | test apps/music/src/tests.rs:up_next_rows_move_up_and_down (pen) |
| Now Playing list: save as a playlist | the menu's Save queue as playlist, a typed name, an M3U8 in RetroPane | built | apps/music/src/music_app.rs, shell/player/src/cardfiles.rs | w16 | code | test apps/music/src/tests.rs::playlists_listed_opened_saved_and_deleted (kept, typed) |
| Playlists: make, open, delete | M3U8 and M3U playlists from RetroPane and Music (a PC's too, Windows paths read) at Songs' top; opened, played or shuffled; ours deleted from their menu, a PC's left alone. At Songs' top, not a sixth foot tab: six tabs leave 76 px each and "Now Playing" is wider (Claude's call; the look is on the next sheet) | built | apps/music/src/music_app.rs, apps/music/src/music_events.rs, shell/player/src/cardfiles.rs, shell/today/src/main.rs | w17 | code | test apps/music/src/tests.rs:playlists_listed_opened_saved_and_deleted (pen) |
| Queue Up | a held song's Play next and Add to queue (tap-and-hold, as Windows Mobile) | built | apps/music/src/music_app.rs, shell/player/src/queue.rs, shell/today/src/main.rs | w18 | code | test apps/music/src/tests.rs::a_held_song_s_menu_queues_it_up (pen) |
| Genre view | Genres beside Albums and Artists: every tag format's genre, ID3's numbers named | built | apps/music/src/music_app.rs, lib/mp3/src/id3.rs, shell/player/src/cardfiles.rs | w19 | code | test apps/music/src/tests.rs::genres_name_the_numbers_and_play_a_genre (shown) |
| Ratings | Song details' Rating, 0 to 5 stars, kept by the song's title and length | built | apps/music/src/music_app.rs | w20 | code | test apps/music/src/tests.rs::a_song_s_rating_is_set_and_kept (kept, pen) |
| Stars tapped on the playing screen | five stars under the meters, a tap (or the D-pad's Enter) each, the same star again takes them back; in every row of Songs, as a sort and as a filter (R1104) | built | apps/music/src/songs.rs, apps/music/src/music_app.rs | w21 | code | test apps/music/src/tests.rs::a_song_s_rating_is_set_and_kept (kept, pen) |
| Delete from library or card | a held song's Delete from card, confirmed (Cancel and Delete by softkey or key); never the song playing; the player's queue renumbered with the card's list | built | apps/music/src/music_app.rs, apps/music/src/music_events.rs, shell/player/src/cardfiles.rs, shell/player/src/queue.rs, shell/today/src/main.rs | w22 | code | test apps/music/src/tests.rs::a_song_is_deleted_from_the_card_only_when_confirmed (kept, soft) |
| Hardware buttons assignable | Settings' BUTTONS WHILE MUSIC PLAYS: Calendar, Contacts and Record each Its app, Play/Pause, Next song, Last song or Stop; the OS reads them from the store as a button is pressed, so they work from any screen while a song is loaded, the app never needed open (the Settings page now scrolls: R763 found its eighth row off the screen, and every app's fixed page is guarded) | built | apps/music/src/music_app.rs, apps/api/src/menu.rs, shell/today/src/main.rs | w23 | code | test apps/music/src/tests.rs::the_music_buttons_are_kept_where_the_os_reads_them (kept, key) |
| Error details | the player's reason a song failed, on Now Playing until a song plays | built | apps/music/src/music_events.rs, apps/music/src/music_app.rs | w24 | code | test apps/music/src/tests.rs::a_refused_song_shows_why (shown) |
| Open URL (streaming) | Internet radio over the X51v's own Wi-Fi (ADR-0041 S3c's sockets in the shell): a plain `http://` station looked up, asked over HTTP/1.0 (never chunked), at most two redirects and only to plain HTTP, its ICY metadata taken out in place and the song title shown, a dropped station asked again three times; Open URL keeps the 8 most recent stations. `https://` waits on TLS (the sheet item 10) | built | shell/player/src/stream.rs, shell/today/src/osradio.rs, shell/today/src/oswifi.rs, apps/music/src/music_app.rs | w25 | X51v | today-0274.txt:3516 "program: Music: station on the deck: c>p, a song playing too, the station's words" |
| Skins | the agreed black glass look (the pick A2) | built | apps/music/src/music_app.rs | w26 | code | test apps/music/src/tests.rs:a_card_song_after_spotify_gets_its_own_cover (shown) |

## Build list

| Item | From | Status | Code | Id | Level | Proof |
|---|---|---|---|---|---|---|
| The Music app its own program: Depth opening, opaque window, the apps' menu | 2026-12-13 | built | apps/music/src/main.rs, apps/music/src/music_app.rs, shell/core/src/desktop.rs | b1 | code | test apps/music/src/tests.rs:the_music_program_is_a_full_screen_app_with_the_menu |
| Back to the Music page as an app closes | 2026-12-13 | built | shell/core/src/lib.rs, shell/core/src/desktop.rs | b2 | code | test shell/core/src/switcher.rs:from_an_app_back_returns_to_it_and_home_leaves_for_today |
| A volume slider for the speaker and a headset | 2026-12-13 | built | apps/music/src/music_app.rs, shell/today/src/main.rs | b3 | X51v | today-0239-full.txt:6144 "music: volume 51 at 2331931 ms" |
| The volume in the system's place and kept across restarts | 2026-12-13 | built | apps/home/src/lib.rs, apps/music/src/music_app.rs | b4 | X51v | today-0274.txt:544 "music: volume 46 (as kept) at 9358 ms" |
| AVRCP absolute volume for a headset that has it | sheet | built | services/bt-x51v/src/sink.rs, services/bt/src/avrcp.rs, shell/today/src/main.rs | b5 | X51v | today-0273.txt:1359 "music: the headset keeps the volume (AVRCP absolute volume) at 79887 ms" |
| Gapless playback | the queue's next song takes over inside the same speaker part or headset block, the ring never drained and the stream's pace kept (the last song of a queue still plays out); MP3's LAME/Xing tag read so the encoder's priming, the decoder's 529 samples and the padding are never heard, and the tag frame never played (AAC's edit list and Opus's pre-skip were already trimmed; FLAC, WAV and Vorbis are sample-exact) | built | lib/mp3/src/lib.rs, shell/player/src/music.rs, shell/player/src/queue.rs, shell/today/src/main.rs | b6 | code | test shell/player/src/music.rs::an_m4a_is_trimmed_gapless_by_its_edit |
| ReplayGain | Settings' Volume leveling (by song, by album, off): the track's or album's gain from any format's tags (ID3 TXXX, Vorbis and FLAC comments, MP4 freeform, WAV, Opus R128 made ReplayGain's reference), read once at the song's start, applied in the player for speaker and headset alike, held under the tagged peak so it never clips | built | lib/mp3/src/id3.rs, shell/player/src/cardfiles.rs, shell/player/src/music.rs, shell/today/src/main.rs, apps/music/src/music_app.rs | b7 | code | test apps/music/src/tests.rs::volume_leveling_is_the_player_s |
| Sleep timer | sheet | built | shell/today/src/main.rs, apps/music/src/music_app.rs | b8 | code | test apps/music/src/tests.rs::the_sleep_timer_is_the_player_s (pen) |
| Equalizer and the speaker's loudness curve | Settings > Equalizer (Off, Bass, Treble, Vocal) on every output, and Speaker tuning (the speaker alone, never the jack or a headset). Three biquads a curve, computed offline at 44.1 kHz with the highest boost taken off the first stage so no curve can clip; the filter state is held 8 bits below the sample with rounding (the 100 Hz shelf's feedback multiplies a truncation's bias about 7000 times). Each curve is measured against its design to within 0.3 dB. The speaker curve ships Off until R771 fits it on the device | built | shell/player/src/music.rs, shell/today/src/main.rs, apps/music/src/music_app.rs | b9 | code | test shell/player/src/music.rs::the_equalizer_s_curves_are_their_designs |
| Search by typing | sheet | built | apps/music/src/music_app.rs, apps/music/src/music_events.rs | b10 | code | test apps/music/src/tests.rs::songs_search_finds_by_any_word (typed) |
| Resume where it left off | sheet | built | apps/music/src/music_events.rs, apps/music/src/music_app.rs | b11 | code | test apps/music/src/tests.rs::play_after_a_restart_resumes_the_last_song (pen) |
| A test song in every format on each kit | 2026-12-13 | built | xtask/src/osbuild.rs | b12 | code | no test |
