# LegacySync with the X51v running

The organizer (calendar, contacts, tasks, notes) kept the same on the
X51v and the PC while the X51v runs, over the connection Music already
uses for Spotify. With the card in the PC the older way stays
([legacysync-window.md](legacysync-window.md)): it carries everything.
Area: ADR-0028 (LegacySync), ADR-0041 (Wi-Fi), ADR-0005 (size, tools).

## Rule 0

- **What others do.** ActiveSync ran a provider for each kind on the
  device, walked every record to find what had changed and spoke a format
  of its own over a link that had to be held. Phones today keep a queue
  of changes beside the records and send each as its own message to a
  server in between.
- **What we have that they didn't.** The organizer's store is already a
  list of every change, in order, that only grows at its end until it is
  packed ([pim-store.md](pim-store.md)). The same bytes lie in the X51v's
  RAM, on its card and in the PC's copy.
- **Ours.** Nothing is tracked, queued or walked. A *place* (generation,
  length, the checksum of the last 512 bytes) names an exact state of the
  store, so each side says where it stands and sends only the end the
  other lacks. What was sent is exactly what the card will hold. The
  merging, field by field, is the PC's and is the same code as for the
  card, so there is one set of rules.
- **Why it is better.** A changed appointment is its own record on the
  air, some hundred bytes. A lost line costs nothing: no state of the link
  is kept, both sides say where they stand again. There is no server.

## The lines

From the X51v, as words on the connection's lines:

| Line | Meaning |
|---|---|
| `stand <generation> <used> <checksum> <card>` | where its store stands; the card's number names the books |
| `battery dock/own <percent>` | the battery, as the connection opens and as it changes |
| `tail <bytes> <from>` | the log from byte `from` (base64url), 0 being all of it |

From the PC, in the stream:

| Message | Meaning |
|---|---|
| `Want` (a place) | the PC's copy ends here: send what follows, or all if that isn't a place of yours |
| `Log` (a place, records) | add these, if you still end at this place |

A `Log` the X51v can't take (something was written there meanwhile) is
refused by where it says it stands next; the PC reads that change, merges
again and sends again. So neither side ever writes over the other.

The PC changes its *books* (what both sides held last time) in a copy and
puts them in place only once the X51v has taken everything. A line lost in
between is as if that pass never was.

Before the PC first writes to an X51v's organizer it keeps it as a backup
(Backups, "Kept before the first sync").

## When the X51v connects

The OS asks the dock's PC for LegacySync's address once each time it is
docked and keeps it where Music does, so it works with no app ever opened.

On the dock's power the connection is held, and on the battery while the screen is
on (kit os-0041, 2026-12-17: testing showed "Not connected" 12 s after each sync
while the user used the X51v on Wi-Fi). With the screen off it is opened for what
there is to say and then let go (`rp_player::live::When`):

| Moment | Why |
|---|---|
| Wi-Fi got an address | both may have changed since |
| the records changed and were left alone 2 s | a note is typed letter by letter; that is one sync |
| every 30 min the network is up anyway | what changed on the PC |

It stays 12 s after both are the same, so what the PC makes of it comes
back on the same connection. A PC that doesn't answer is given up after
20 s and asked again after 30 s, then twice as long each time up to 30
min. A station that plays is never cut off for it.

## Checked

- Host: random changes on both sides, the line lost at random moments, the
  log packed: the same on both, nothing lost or doubled (`live_tests.rs`);
  the connecting rule over simulated days (`live.rs`); the card's number
  from FAT16, FAT32 and exFAT.
- Over LegacySync's own service at a socket, the X51v's code at the other
  end (`over_the_service_s_own_connection`).
- The X51v's image calls it and builds; on the X51v: not yet.

## Not here yet

Pictures, documents and music while it runs (the card in the PC carries
them); the live screen on LegacySync's X51v (R827); programs.
