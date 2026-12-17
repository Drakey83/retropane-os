# The ring's pages (apps/home): sheet

The pages program (`apps/home`, `rp-app-home`) draws the seven pages of
Modern's carousel beside Today: Games, Applications, Music, Videos,
Pictures, Agenda and System (`rp_app::system::RING_PAGES`). Its design is
[spb-pages.md](spb-pages.md) (SPB Mobile Shell researched, then Rule 0'd
for the X51v); this sheet is the registry's list for the rules gate
(docs/design/app-scope.md): what is built, and what Windows Mobile 5
offered in the places these pages replace.

## Build list

| Item | From | Status | Code |
|---|---|---|---|
| Seven pages beside Today, each by stylus, finger and D-pad; every target reached by the D-pad | spb-pages.md SPB-7f | built | apps/home/src/lib.rs |
| A sideways swipe or the D-pad past a side lifts the carousel with the page beside in the glow; the softkeys turn to the pages they name (the owner, kit os-0018, R701) | the owner 2026-12-11 | built | apps/home/src/lib.rs, shell/core/src/desktop.rs |
| Games: Half-Life's tile and Play, an Add a game tile | spb-pages.md "The Games page, the SPB way" | built | apps/home/src/lib.rs |
| Applications: every program as a grid of the Classic desktop's own icons | spb-pages.md SPB-7f | built | apps/home/src/lib.rs |
| Pictures: the card's pictures as 96 px thumbnails, read a piece at a time; one tap sets the wallpaper | spb-pages.md SPB-7f | built | apps/home/src/lib.rs |
| Music and Videos: the card's files listed | spb-pages.md SPB-7f | built | apps/home/src/lib.rs |
| A music player that plays them, Bluetooth headsets included (the owner, 2026-12-11, R708) | the owner 2026-12-11 | built | apps/home/src/lib.rs, apps/music/src/music_app.rs, services/bt-x51v/src/sink.rs |
| Agenda: the clock, today's appointments and tasks, a late one marked | spb-pages.md SPB-7f | built | apps/home/src/lib.rs |
| System: the status keys (Wi-Fi and Bluetooth live) and the key into Settings | R586, R682 | built | apps/home/src/lib.rs |
| Lists scroll by the 3D core with their glass, row highlights inset clear of the cards' corners (R702, R705) | the owner 2026-12-11 | built | apps/home/src/lib.rs, services/graphics/src/compose.rs |

## WM parity

What Windows Mobile 5 offered in the places these pages replace (from
Windows Mobile 5's own screens as generally documented; to be checked
against the X51v's ROM help pages in `local/imgfs-a08` before any row is
called matched, the verify-yourself rule), a row each.

| WM feature or information | WM's | Status | Code |
|---|---|---|---|
| Every installed program reachable | Start > Programs, a folder window of icons | built | apps/home/src/lib.rs |
| Programs in folders, sorted by name | Programs' subfolders (Games, Accessories) | blocked: owner 2026-12-17 set aside at the stopping point ("get to a stopping point with everything ... I want to test what we have now"): taken up one session at a time from docs/ROADMAP.md "Now: kit os-0041" | apps/home/src/lib.rs |
| The games installed | Programs > Games (Solitaire, Bubble Breaker) | built | apps/home/src/lib.rs |
| Pictures as thumbnails by folder | Pictures & Videos' thumbnail view, its folder list | blocked: owner 2026-12-17 set aside at the stopping point ("get to a stopping point with everything ... I want to test what we have now"): taken up one session at a time from docs/ROADMAP.md "Now: kit os-0041" | apps/home/src/lib.rs |
| A picture full screen, the next and previous by the D-pad | Pictures & Videos' view | blocked: owner 2026-12-17 set aside at the stopping point ("get to a stopping point with everything ... I want to test what we have now"): taken up one session at a time from docs/ROADMAP.md "Now: kit os-0041" | apps/home/src/lib.rs |
| A slide show | Pictures & Videos > Play Slide Show | blocked: owner 2026-12-17 set aside at the stopping point ("get to a stopping point with everything ... I want to test what we have now"): taken up one session at a time from docs/ROADMAP.md "Now: kit os-0041" | apps/home/src/lib.rs |
| A picture as the Today background | Pictures & Videos > Set as Today Background | built | apps/home/src/lib.rs |
| Rotate, crop, autocorrect a picture | Pictures & Videos > Edit | blocked: owner 2026-12-17 set aside at the stopping point ("get to a stopping point with everything ... I want to test what we have now"): taken up one session at a time from docs/ROADMAP.md "Now: kit os-0041" | apps/home/src/lib.rs |
| A picture's details (size, date, file) | Pictures & Videos > Properties | blocked: owner 2026-12-17 set aside at the stopping point ("get to a stopping point with everything ... I want to test what we have now"): taken up one session at a time from docs/ROADMAP.md "Now: kit os-0041" | apps/home/src/lib.rs |
| Videos played | Pictures & Videos and Windows Media Player | blocked: owner 2026-12-17 set aside at the stopping point ("get to a stopping point with everything ... I want to test what we have now"): taken up one session at a time from docs/ROADMAP.md "Now: kit os-0041" | apps/home/src/lib.rs |
| Music by artist, album, genre, all music (the Music page's LIBRARY and its record open the Music app on them) | Windows Media Player 10's library | built | apps/home/src/lib.rs, apps/music/src/music_app.rs |
| Now playing, a queue, playlists (the page's deck and Up Next; the Music app's queue and playlists one tap away) | Windows Media Player's Now Playing and playlists | built | apps/home/src/lib.rs, apps/music/src/music_app.rs |
| Play, pause, next, previous, seek, volume, shuffle, repeat (the page's own keys, seek bar and volume slider; shuffle and repeat in the Music app) | Windows Media Player's controls | built | apps/home/src/lib.rs, apps/music/src/music_app.rs |
| A song's title, artist, album, time | Windows Media Player's playback screen | built | apps/home/src/lib.rs, apps/music/src/music_app.rs |
| The date, today's appointments, tasks due | Today screen's Calendar and Tasks items | built | apps/home/src/lib.rs |
| Unread messages | Today screen's Messaging item | blocked: owner 2026-12-11 mail waits on the turnkey sign-in work (R642's TLS needs his yes) | apps/home/src/lib.rs |
| Battery level, charging (System's Battery key: its level off the dock, CHARGING or FULL on it; a tap opens Settings) | Settings > System > Power | built | apps/home/src/lib.rs, shell/today/src/osbatt.rs |
| Wi-Fi and Bluetooth on or off | Wireless Manager | built | apps/home/src/lib.rs |
| Backlight, memory, clock and the rest of Settings | Settings' Personal, System and Connections tabs | built | apps/home/src/lib.rs |
