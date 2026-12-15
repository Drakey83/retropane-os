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

On the owner's word ("we should add/enable virtual memory whenever there
is an SD or CF card available"; ADR-0005's amendment): when compressed RAM
itself runs short and a card is in, the coldest compressed pages of idle
apps go to one swap file on it, still compressed, written as a log in
large sequential runs and faulted back on use. Never the foreground app,
the shell, sound or a game; CF first, SD only when it's the only card (a
CF card measured too slow to help, an app back in over about a second,
falls to SD, logged); a card pulled closes those apps cleanly; the OS is
sized and tested to multitask on RAM alone, so the card is a boost, never
a need. Its bring-back time and bytes written a day are logged. Built
with docs/design/multitasking.md M5 (R788).

*As built 2026-12-15 (K10):* what is paged is what a warm program loses,
its frozen pictures, and it is written **behind**: copied to the card in
small steps while the shell is idle, so making room only drops RAM whose
copy is already on the card, never waiting on a write; a program's
pictures are read back before it opens warm; a copy lost (written over,
a failed write, a card pulled) opens its program fresh. The file is
`RPSYS/FROZEN.SWP`, 16 MiB, apart from Game Mode's. docs/design/multitasking.md
"Paging to a card", "As built".

## Consequences

The scheduler must expose per-process last-run times; the page cache must
expose unreferenced pages in an order to drop them (oldest first); the
personality layer must deliver `WM_HIBERNATE`. Reclaim never needs to know who
maps a page beyond what the page cache already counts.
