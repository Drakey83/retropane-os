# ADR-0011: Reclaiming memory without accessed bits

- **Status:** Accepted (2026-10-11, by the project owner)
- **Date:** 2026-10-11
- **Last verified:** 2026-10-13 (against commit 3158b26)

## Context

With 64 MiB and no swap device worth using (ADR-0005), RetroPane must free
memory under pressure: drop clean pages that can be read again, and compress
idle anonymous pages (compressed RAM, live in the VM since ADR-0008's
update). Textbook reclaim (LRU or clock over every page) depends on the
hardware's *accessed* bits, which tell the kernel which pages were used
recently. **ARMv5 has none.** Emulating them means unmapping pages and taking
a soft fault on each touch: a page fault (microseconds) per sampled page,
forever.

What this system knows for free:

- **Which process ran when.** Every process switch is a PID and DACR write
  (ADR-0008, ADR-0010); the scheduler knows exactly when each process last
  ran.
- **A handheld runs one foreground app** and keeps others in the background
  (Windows Mobile's "smart minimize"). Background apps' pages are idle almost
  by definition.
- **Page-cache references.** The page cache counts the mappings of each page
  (`PageCache::get` / `release`): a cached page with no references is mapped
  by nobody and can be dropped at once.
- **WM apps understand `WM_HIBERNATE`**, the message Windows Mobile sends
  under low memory asking apps to free what they can. Legacy apps already
  handle it.

## Decision

> **As built (note added 2026-10-13, item 79):** `kernel/mm` reclaims with
> a **second-chance clock** over each space's pages (`Vm::reclaim`): the
> first visit marks a page "aged" (unmapped, kept resident); a page still
> untouched on the next visit is compressed or dropped. That is the
> per-page sampling of tier 3 applied to every process, and it needs no
> hardware accessed bit. The process tiers below are still the order the
> reclaimer will visit spaces in once there are several apps; the tiers
> themselves aren't built yet.

Reclaim works on **processes**, in tiers, cheapest first, with no
per-page access tracking and no reverse map.

1. **Unmapped cache pages** (reference count 0): dropped immediately. They
   are re-read from the image view or the file on next use.
2. **Background processes, least recently run first:**
   - their mappings of clean file pages are unmapped (walking the process's
     own regions and page tables; references drop, and pages nobody else
     maps fall into tier 1);
   - their anonymous pages are compressed (`Vm::compress`; poorly
     compressing pages are left alone).
   A backgrounded app that comes back faults its pages in as it touches them:
   decompression costs microseconds per page, far cheaper than relaunching.
3. **The foreground process**, only if tiers 1-2 weren't enough: the same, on
   pages chosen by a rate-limited sampling clock (a page is unmapped from the
   foreground app only if it wasn't touched across a sampling interval).
4. **`WM_HIBERNATE`** to background apps, then to the foreground app (CE's
   semantics), before anything is refused.
5. **Watermarks.** Reclaim starts below a *low* free-frame mark and stops at a
   *high* mark, running in a low-priority kernel thread (ADR-0010); an
   allocation that finds no frame triggers it synchronously.

Ages come from the scheduler (last-run time per process), so "least recently
used" costs nothing to maintain.

## The four lenses

| Lens | Effect |
|---|---|
| 🔁 Iterate | Metrics per tier (frames freed, faults caused, time to bring an app back); a memory-pressure benchmark with several apps |
| ✨ Modernize | Compressed RAM and tiered reclaim, as modern phone OSes do, designed around the missing accessed bit |
| 🗄️ Legacy support | `WM_HIBERNATE` keeps its CE meaning; apps aren't killed while memory can still be compressed |
| ⚡ Better / faster | No sampling faults in steady state, no reverse map memory, background apps come back by decompression instead of relaunch |

## Alternatives considered

- **Software accessed bits for every page (soft-fault sampling):** a fault per
  sampled page, constantly; kept only for the rare foreground tier.
- **A reverse map (frame → mappings):** memory per page and complexity; process
  walks plus page-cache reference counts cover the same cases here.
- **Kill background apps (Android's low-memory killer):** loses user state;
  compressing first keeps it.

## Amendment 2026-12-14: a third tier on a card

On approval (ADR-0005's amendment): when compressed RAM itself runs short
and a card is in, the coldest compressed pages of idle apps go to one swap
file on it, still compressed, written as a log in large sequential runs
and faulted back on use. Never the foreground app, the shell, sound or a
game; CF first, SD only when it's the only card (a CF card measured too
slow to help, an app back in over about a second, falls to SD, logged); a
card pulled closes those apps cleanly; the OS is sized and tested to
multitask on RAM alone, so the card is a boost, never a need. Its
bring-back time and bytes written a day are logged. Built with
docs/design/multitasking.md M5 (R788).

*As built 2026-12-15 (K10):* what is paged is what a warm program loses,
its frozen pictures, and it is written **behind**: copied to the card in
small steps while the shell is idle, so making room only drops RAM whose
copy is already on the card, never waiting on a write; a program's
pictures are read back before it opens warm; a copy lost (written over,
a failed write, a card pulled) opens its program fresh. The file is
`RPSYS/FROZEN.SWP`, 16 MiB, apart from Game Mode's. docs/design/multitasking.md
"Paging to a card", "As built".

## Amendment 2026-12-26: one rule for who gives way

Claude's call, made by the kit 20 session, on and (R1185). **Step 1 below is
decided. Steps 2 to 5 are proposed, not decided:** they wait for step 1's own
run and for the user to have had them in plain words.

In kit 20 a film was refused with 2,714,496 bytes of the 2700G's pool free,
in pieces of at most 1,317,120, and lists were refused four times with about
1.9 MB free and no piece over 658,560. ADR-0042 decision 17 gives a film its
certain room in kit 21; this is for everything else that asks.

**The steps, each with its own run**

1. **Two ends in the pool (decided).** Pieces under 200,000 bytes (a ring face, an app's picture,
   the ring's small textures, a small film's frame) are placed from the pool's top down, the others
   (pages, a list's textures, a large film's frames) from its bottom up, first fit each. Pieces
   that come and go with each app no longer land between the large ones. Nothing testing showed
   changes: the same pieces, the same sizes, other addresses. The pool keeps a record of every
   take, give and refusal for the log (`rp_vram_map::tape`, 2 KB), so the next evening is read, not
   inferred.
2. **Owners and prices (proposed).** One list, `rooms::OPENED`, orders the
   owners of both memories. What gives way first is what costs least to make
   again, weighed by how likely the user is to come back to it; never what
   is on the screen, in use or read by an engine. The three ways of today (a
   list's, an opening app's, a film's) become this one. An app's picture may
   go before a page only once it can be drawn again before the switcher
   shows it; until then pages go first, as in kit 21.
3. **Wants (proposed).** An app names what it may want next, by its largest
   piece; the room is made at rest, in passes that come anyway, with no timer
   and nothing on standby. A want holds its room only while its app is in
   front or likely next, and what it dropped isn't made again while it
   stands. Test: two apps that both want the largest piece, switched 200
   times; nothing is made more than once a switch.
4. **Ordinary RAM's Radar and secure link ask the same way (proposed).**
5. **Pieces moved together (proposed),** only if a log shows 1 to 3 weren't
   enough.

A refusal is the last resort: said in words as the thing opens, and logged
with the free bytes and the largest piece.

**Why step 1, measured.** Kit 20's log doesn't list takes and gives, but it
does list the pages, faces and app pictures made, and nine times the pool's
free bytes and largest piece. A search over the orders those lines allow
finds histories that reproduce all nine readings to the byte. The test
`kit_20_s_pool_replayed_from_both_ends` plays one through both placings:

| Reading (s) | Free | Largest, first fit | Largest, two ends |
|---|---|---|---|
| 2,292 | 1,771,232 | 1,771,232 | 1,771,232 |
| 7,660 | 1,788,032 | 1,129,472 | 1,129,472 |
| 8,255 | 1,493,120 | 834,560 | 834,560 |
| 8,273 | 1,345,664 | 687,104 | 1,345,664 |
| 8,535 | 1,198,208 | 658,560 | 1,198,208 |
| the film, 8,553 | 2,714,496 | 1,317,120 | 1,397,376 |
| 8,681 | 1,856,768 | 658,560 | 1,856,768 |
| 8,692 | 2,004,224 | 658,560 | 1,856,768 |
| 8,707 | 1,856,768 | 658,560 | 1,856,768 |

The worst reading goes from 658,560 to 834,560, and none is worse (the first
by 32 bytes, a piece's own alignment). The histories are inferred, not
recorded, and differ in places the readings can't tell apart. The film's row
shows that two ends alone would not have given that film its room.

**Not fitted to one evening.** `the_two_ends_hold_on_evenings_never_had` plays
180 made-up evenings of 600 steps, the same pieces in an order a seed chooses,
both placings always holding the same pieces:

| Apps open | Refused with bytes enough free: first fit, two ends | Largest piece, mean | At the worst | Evenings whose worst is better, worse (of 60) |
|---|---|---|---|---|
| 3 | 1,033, 22 | 1,579,665, 2,227,796 | 150,272, 150,272 | 58, 0 |
| 6 | 2,846, 13 | 1,510,119, 2,194,949 | 97,280, 244,736 | 43, 5 |
| 10 | 5,933, 1,608 | 1,552,106, 2,320,015 | 16,896, 15,744 | 41, 2 |

**What step 1 is held to** (Claude's call, the kit 20 session): over the
made-up evenings, fewer requests refused with bytes enough free, at 3, 6 and
10 apps' pictures; on kit 20's own evening, never a smaller largest piece at
a reading. A refusal is what the user feels. The first bar, the largest
piece never smaller at the worst moment, measured nothing where the pool is
full, and two cases miss it:

- With ten apps' pictures the worst moment is 15,744 bytes against first
  fit's 16,896. Both refuse everything that asks.
- 7 of the 180 evenings have a worse worst moment. In five, with six apps,
  383 to 527 KB is free and an app closed since has left a gap of one picture
  (147,456 bytes) among the pictures at the top, which the next app's picture
  fills. The other two hold ten pictures: one is the full pool above, the
  other has 306 KB free, 67 of it between two large pieces. No kind of piece
  is at the wrong end, so nothing is changed for them. A full pool is what
  steps 2 and 3 are for.

**What others do** (looked up 2026-12-26). Android kills the least essential
processes under memory pressure; since Android 14 an app gets only two trim
callbacks, hidden and in the background. iOS lets an app mark a graphics
resource volatile for the system to discard. Linux's drivers for cards with
their own memory keep a least recently used list for each kind of memory, and
its range allocator can place from the top down, or by best fit, on request
(`drm_mm.h`: `DRM_MM_INSERT_HIGH`, `DRM_MM_INSERT_BEST`); which piece goes
where is the driver's to say, and ours has a history to say it from. Neither phone
system, in what was read, makes graphics room ahead of a press or weighs the
time to make a thing again; that is an absence in what was read, not proof.

**Alternatives for step 1.** The smallest gap that holds it, for the large
pieces: better on kit 20's evening (worst reading 1,129,472), and this
amendment's first form for some minutes; on made-up evenings it refused more
and had a lower worst moment than first fit from the two ends, so it was
fitted to one evening. The smallest gap for every piece from one end: 608,384
at kit 20's worst reading, under first fit's. Fixed places for every client
would be certain, as the film's now are, but the pool would have to hold every
client at once. Moving pieces costs engine time and changes every address held
elsewhere: step 5.

## Consequences

The scheduler must expose per-process last-run times; the page cache must
expose unreferenced pages in an order to drop them (oldest first); the
personality layer must deliver `WM_HIBERNATE`. Reclaim never needs to know who
maps a page beyond what the page cache already counts.
