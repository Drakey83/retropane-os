# LegacySync while the X51v runs: its screen (R827)

Nothing to press. Area: ADR-0028 (LegacySync). Music and Radio never wait
on it, and an X51v with no PC misses nothing.

(Files kept the same, R828, and LegacySync's own updates, R849, were built
with it and are held on `claude/hf-files-screen`; the X51v says what it can
be asked for with a bit each, `rp_hublink::Do::Able`, so they can come
later.)

## In plain words

- **The screen.** LegacySync's X51v page shows the X51v's own screen, live,
  for as long as that page is open. Closed, nothing is sent.
## Its connection

The X51v opens a second connection to LegacySync beside the one its music
comes over (`to=screen`: `rp_hublink::raw`), the one covers already use. A
cover asked for goes first.

## The screen (R827)

**What others do.** ActiveSync Remote Display and every screen sharer since
read the pixels back, pack them and send what changed. On the X51v reading
the 2700G's memory is slow, and the CPU packing a picture is a CPU not
drawing.

**Ours.** The screen recorder (R554) already writes each screen as the
drawing that made it, and LegacySync already plays that through the X51v's
own renderers. So the live screen is that stream, and no pixel is read
back.

- A stream begins with the wallpaper, then the whole screen once, then only
  what is drawn. Each picture goes once.
- The X51v remembers the last 224 KB it sent (the recorder's ring). A
  connection lost, or the page closed and opened, goes on from the byte the
  PC has. If that byte is gone the stream begins again.
- A frame never waits for the link. With the ring three quarters full the
  screen's frames are left out and the screen is drawn whole once there is
  room.
- A picture not yet there is drawn in when it comes (a recording's player
  reads ahead in its file instead; a live one can't).
- Beside a playing stream it is held to 20 KB/s.
- Recording to the card, and games, have the recorder to themselves: the
  live screen stops, and goes on after.

LegacySync draws at most 25 pictures a second for the page.

**Still to measure on the X51v:** that it costs no frame. The log's line
("live screen: ... (R827)") has the CPU's time for each frame and the most
at once.
