# Films from somewhere else: the live stream (R1111)

**Proposed 2026-12-25. Built: the two buffers and the engine playing from
them (`services/video/src/feed.rs`), host tests only. No app, link or
converter uses them yet, and nothing is measured.** ADR-0042 amendment B2
and B3 hold the decisions: films only the PC can decode are streamed live
first; converting once is the fallback, put to the user with the numbers;
and the stream is a piece of its own that a Plex app can use later
([apps-and-packs.md](apps-and-packs.md) 7b). The link's half is the
networking session's ("The film channel" in legacysync-hub.md, on its own
branch until it is merged).

## The line between them

What plays a film today reads a file: `Clip` finds packets in it, `Ahead`
holds them, `Player` shows them. A stream has no file, so the line is drawn
at the packet:

- **A feed** says what the film is (size, rate, length, the sound's kind, the
  set-up header), gives packets (sound or picture, time, key or not, bytes),
  is asked for a time, and says one of three things when it has none: not
  yet, over, or lost.
- **The player** knows only that. It never learns whether the packets came
  from the PC, a web server or, in the tests, a file read slowly.
- **Feeds to come:** LegacySync's link (first), a server over HTTP (the Plex
  app). A server that sends a transport stream needs no new reader: A12's
  reads one from its start on. Which formats Plex and Jellyfin will send that
  the 2700G can play is **not known**; it is asked of a real server before a
  Plex app is designed.

FFmpeg and the desktop players hide a network behind a file's read call,
which waits. Here nothing waits: the thread that draws would stop with it.

## What changes in the player

| | A file | A feed |
|---|---|---|
| Buffers | one ring, in the file's order (A7) | two, in the same 384 KB: sound may never wait behind pictures |
| Asking for more | a read | credit: how far each kind may come, raised as its ring empties |
| Pause | stops reading | the credit is not raised |
| Seek | a place in the file | a new stream number and a time; what is under way for the old one is dropped |
| Nothing there | the film is over | sound out: the clock stands, the picture stays, the page says it is waiting; pictures late: sound goes on, the last picture stays |
| Security | every length checked | the same, and the film is a stranger's: the PC's bytes get no more trust than a card's |

First split of the rings: 64 KB for sound (4 s at 128 kbit/s) and the rest,
about 288 KB, for pictures (2.5 s at 900 kbit/s). R1135's longest gap
decides the real one.

**The buffers, as built.** A packet may lie across a buffer's end; the buffer
is turned once a lap to make it whole. So every byte is usable and the credit
is exact: what has come plus what is free. A ring that keeps packets in one
piece by skipping its end could not promise that without knowing the next
packet's size. Bytes past the credit, or a length no buffer could hold, end
the stream; what had come still plays. In host tests three generated films
come through byte for byte, in pieces of 1,024 bytes at most, with buffers
from their biggest packet up to the app's size.

**The engine, as built.** The same player code runs both; what holds the
packets is a file's ring or a feed (`Held`), and the sender's description
stands in for the file's (`Clip::sent`). In host tests four generated films
sent to it show the same pictures as from a file: sent at once, slowly, and
with half-second gaps; from a seek's place; and up to where a link is lost.
There the last picture may be one sent ahead of up to three before it.

**Not settled:** the clock must stand while a stream is waited for; the tests
do that, the Videos app does not yet. A minimized film's pictures come all the
same and are passed over; the PC could be told to leave them out.

## A film on the Axim's own card

It goes up while it comes back. The player opens the file and gives it a
number for that viewing; the PC asks for ranges by that number, never by a
path; a new range replaces the old; once the film is closed nothing is
answered.

Both ways share one link, so the film's own rate counts too: 802.11b carries
about 4 to 5 Mbit/s in practice (apps-and-packs.md), so a 3 Mbit/s film with
1 Mbit/s coming back would fill it. That is arithmetic, not a measurement,
and it is why the test below comes before any promise.

## The test that decides

On the dock and on home Wi-Fi, with films of the kinds, on the ready:

| Shown | Why |
|---|---|
| rate up, rate down, both at once | whether the link holds it at all |
| stalls: how many, how long | what the user would see |
| time to start, time to seek | the same |
| CPU and RAM while a film decodes | what is left for the rest |

**Order:** the link's speed alone (R1135, networking's); the player on a feed
made from a file read slowly, on the PC and in the emulator; the converter in
LegacySync; then this test. If it stalls, converting once goes to the user
with these numbers.

## Open

- **The converter.** What decodes the original on the PC, and on what
  license it ships with LegacySync, is not looked at yet.
- **Where a film's row says it is streaming, and what waiting looks like:**
  the user's, asked with a mock-up once a stream has played.
