# The Music app against Windows Mobile's player, and past it (R763)

The owner, kit os-0028 (2026-12-13): "the music app in no way has the same
parity functionality as the WM music player, there isnt even a settings
menu ... let alone rule 0 for it". The rule since 2026-10-16: every app at
least Windows Mobile's feature set, then better (CLAUDE.md rule 0).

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

The look of each new screen goes to the owner as mock-ups first (his
call: visual design); the features and their order are Claude's (the
owner's delegation 2026-11-30).

## WM parity

Every feature and piece of information Windows Media Player 10 Mobile
offered, a row each (the registry's check, `docs/design/app-scope.md`).

| Windows Mobile | Ours | Status | Code |
|---|---|---|---|
| Library by artist, album, all music | Songs, Albums, Artists tabs, one walk of the card | built | apps/music/src/music_app.rs |
| Now Playing screen: title, artist, album, art, time, seek | the deck: cover, needle, time, seek bar | built | apps/music/src/music_app.rs, apps/home/src/lib.rs |
| Play, pause, next, previous | the deck's orbs and the D-pad | built | apps/music/src/music_events.rs, apps/home/src/lib.rs |
| Shuffle and repeat | the Now Playing keys and Settings | built | apps/music/src/music_app.rs, shell/player/src/queue.rs |
| Menu on every screen | the apps' menu in the Music program | built | apps/music/src/music_app.rs, apps/music/src/main.rs |
| Volume up, down | Now Playing's slider, one taper for the speaker and a headset | built | apps/music/src/music_app.rs, drivers/wm8750/src/lib.rs |
| Mute | the slider to 0 | built | apps/music/src/music_app.rs |
| Stop | the menu's Stop | built | apps/music/src/music_app.rs |
| Properties | the menu's Song details | built | apps/music/src/music_app.rs |
| Update Library | the menu's Read the card again | built | apps/music/src/music_app.rs |
| Options: time elapsed or remaining | Settings: Time shown | built | apps/music/src/music_app.rs |
| Options: start screen | Settings: Opens on | built | apps/music/src/music_app.rs |
| Fast forward, rewind held | held Next and Back scrub, 5 s steps then 20 s | built | apps/music/src/music_events.rs, apps/music/src/music_app.rs, apps/home/src/lib.rs |
| Now Playing list: remove, clear | a held Up Next row's Remove from queue; the menu's Clear the queue | built | apps/music/src/music_app.rs, shell/player/src/queue.rs |
| Now Playing list: move | a held Up Next row's (or the D-pad's focused row's) Move up and Move down, the player's `up n` and `down n`; never past the song playing (drag grips: the look is on the owner's sheet, R770) | built | apps/music/src/music_app.rs, shell/player/src/queue.rs, shell/today/src/main.rs |
| Now Playing list: save as a playlist | the menu's Save queue as playlist, a typed name, an M3U8 in RetroPane | built | apps/music/src/music_app.rs, shell/player/src/cardfiles.rs |
| Playlists: make, open, delete | M3U8 and M3U playlists from RetroPane and Music (a PC's too, Windows paths read) at Songs' top; opened, played or shuffled; ours deleted from their menu, a PC's left alone. At Songs' top, not a sixth foot tab: six tabs leave 76 px each and "Now Playing" is wider (Claude's call, the owner's delegation 2026-11-30; the look is on his next sheet) | built | apps/music/src/music_app.rs, apps/music/src/music_events.rs, shell/player/src/cardfiles.rs, shell/today/src/main.rs |
| Queue Up | a held song's Play next and Add to queue (tap-and-hold, as Windows Mobile) | built | apps/music/src/music_app.rs, shell/player/src/queue.rs, shell/today/src/main.rs |
| Genre view | Genres beside Albums and Artists: every tag format's genre, ID3's numbers named | built | apps/music/src/music_app.rs, lib/mp3/src/id3.rs, shell/player/src/cardfiles.rs |
| Ratings | Song details' Rating, 0 to 5 stars, kept by the song's title and length | built | apps/music/src/music_app.rs |
| Stars tapped on the playing screen | five stars under the meters, a tap (or the D-pad's Enter) each, the same star again takes them back; in every row of Songs, as a sort and as a filter (R1104) | built | apps/music/src/songs.rs, apps/music/src/music_app.rs |
| Delete from library or card | a held song's Delete from card, confirmed (Cancel and Delete by softkey or key); never the song playing; the player's queue renumbered with the card's list | built | apps/music/src/music_app.rs, apps/music/src/music_events.rs, shell/player/src/cardfiles.rs, shell/player/src/queue.rs, shell/today/src/main.rs |
| Hardware buttons assignable | Settings' BUTTONS WHILE MUSIC PLAYS: Calendar, Contacts and Record each Its app, Play/Pause, Next song, Last song or Stop; the OS reads them from the store as a button is pressed, so they work from any screen while a song is loaded, the app never needed open (the Settings page now scrolls: R763 found its eighth row off the screen, and every app's fixed page is guarded) | built | apps/music/src/music_app.rs, apps/api/src/menu.rs, shell/today/src/main.rs |
| Error details | the player's reason a song failed, on Now Playing until a song plays | built | apps/music/src/music_events.rs, apps/music/src/music_app.rs |
| Open URL (streaming) | Internet radio over the X51v's own Wi-Fi (ADR-0041 S3c's sockets in the shell): a plain `http://` station looked up, asked over HTTP/1.0 (never chunked), at most two redirects and only to plain HTTP, its ICY metadata taken out in place and the song title shown, a dropped station asked again three times; Open URL keeps the 8 most recent stations. `https://` waits on TLS (the owner's sheet item 10) | built | shell/player/src/stream.rs, shell/today/src/osradio.rs, shell/today/src/oswifi.rs, apps/music/src/music_app.rs |
| Skins | the agreed black glass look (the owner's pick A2) | built | apps/music/src/music_app.rs |

## Build list

| Item | From | Status | Code |
|---|---|---|---|
| The Music app its own program: Depth opening, opaque window, the apps' menu | owner 2026-12-13 | built | apps/music/src/main.rs, apps/music/src/music_app.rs, shell/core/src/desktop.rs |
| Back to the Music page as an app closes | owner 2026-12-13 | built | shell/core/src/lib.rs, shell/core/src/desktop.rs |
| A volume slider for the speaker and a headset | owner 2026-12-13 | built | apps/music/src/music_app.rs, shell/today/src/main.rs |
| The volume in the system's place and kept across restarts | owner 2026-12-13 | built | apps/home/src/lib.rs, apps/music/src/music_app.rs |
| AVRCP absolute volume for a headset that has it | sheet | built | services/bt-x51v/src/sink.rs, services/bt/src/avrcp.rs, shell/today/src/main.rs |
| Gapless playback | the queue's next song takes over inside the same speaker part or headset block, the ring never drained and the stream's pace kept (the last song of a queue still plays out); MP3's LAME/Xing tag read so the encoder's priming, the decoder's 529 samples and the padding are never heard, and the tag frame never played (AAC's edit list and Opus's pre-skip were already trimmed; FLAC, WAV and Vorbis are sample-exact) | built | lib/mp3/src/lib.rs, shell/player/src/music.rs, shell/player/src/queue.rs, shell/today/src/main.rs |
| ReplayGain | Settings' Volume leveling (by song, by album, off): the track's or album's gain from any format's tags (ID3 TXXX, Vorbis and FLAC comments, MP4 freeform, WAV, Opus R128 made ReplayGain's reference), read once at the song's start, applied in the player for speaker and headset alike, held under the tagged peak so it never clips | built | lib/mp3/src/id3.rs, shell/player/src/cardfiles.rs, shell/player/src/music.rs, shell/today/src/main.rs, apps/music/src/music_app.rs |
| Sleep timer | sheet | built | shell/today/src/main.rs, apps/music/src/music_app.rs |
| Equalizer and the speaker's loudness curve | Settings > Equalizer (Off, Bass, Treble, Vocal) on every output, and Speaker tuning (the speaker alone, never the jack or a headset). Three biquads a curve, computed offline at 44.1 kHz with the highest boost taken off the first stage so no curve can clip; the filter state is held 8 bits below the sample with rounding (the 100 Hz shelf's feedback multiplies a truncation's bias about 7000 times). Each curve is measured against its design to within 0.3 dB. The speaker curve ships Off until R771 fits it on the device | built | shell/player/src/music.rs, shell/today/src/main.rs, apps/music/src/music_app.rs |
| Search by typing | sheet | built | apps/music/src/music_app.rs, apps/music/src/music_events.rs |
| Resume where it left off | sheet | built | apps/music/src/music_events.rs, apps/music/src/music_app.rs |
| A test song in every format on each kit | owner 2026-12-13 | built | xtask/src/osbuild.rs |
