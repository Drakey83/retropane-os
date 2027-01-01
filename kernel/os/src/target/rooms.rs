//! Each app's own memory (O5 P5, docs/design/app-processes.md): a megabyte
//! of addresses that is always its own, with only the pages it needs under
//! it, taken from what is free when it opens and given back when it goes.
//!
//! Rule 0: Windows CE gave each of 32 processes a 32 MiB slot and no more
//! processes; our first version gave each of nine apps 320 KiB for good,
//! open or not. A desktop OS gives each its own tables. Ours keeps one map
//! and one address for each app, so nothing changes on a switch, and an app
//! not there takes only a word here: how many there can be is memory's
//! limit, not the image's. Pages come 64 KiB at a time where they lie
//! together, one TLB entry for sixteen pages (the XScale has 32).

use super::{BASE, FRAMES, KERNEL, KERNEL_DOMAIN, Mem, TABLES, XscaleMmu};
use rp_hal_pxa27x::rt::Global;
use rp_hal_pxa27x::{cpu, diag, sram_map};
use rp_kernel_mm::arm::{Ap, Attrs, Cache};
use rp_kernel_mm::layout;
use rp_kernel_mm::pagetable::{FrameAlloc, PhysMem};

/// The addresses one room has.
pub const ROOM: usize = 1 << 20;
/// How many rooms there are addresses for here.
pub const ROOMS: usize = 64;

const PAGE: usize = 4096;
/// Pages in a large one.
const BIG: usize = 16;

/// Where the rooms lie: the start of the kernel's own addresses, which
/// nothing else uses below its device windows.
const AT: usize = layout::KERNEL_BASE as usize;
const _: () = assert!(AT + ROOM * ROOMS <= 0x9000_0000);

/// Every room's addresses.
pub const ROOMS_AT: core::ops::Range<usize> = AT..AT + ROOM * ROOMS;

/// A room: its pages, which of its sixteenths is one large page, and the
/// domain it is mapped in.
#[derive(Clone, Copy)]
struct Room {
    pages: u16,
    big: u16,
    domain: u8,
}

const SHUT: Room = Room {
    pages: 0,
    big: 0,
    domain: KERNEL_DOMAIN as u8,
};

static HELD: Global<[Room; ROOMS]> = Global::new([SHUT; ROOMS]);

/// Room `n`'s first address.
#[must_use]
pub const fn room_at(n: usize) -> usize {
    AT + (n % ROOMS) * ROOM
}

/// A test build's rooms take a line into the cache when it is written, not
/// only when it is read, and so lie in small pages (a large one has no such
/// kind). The film's decoder on the X51v stood 10 % of its cycles for a full
/// write buffer (2026-12-31); whether this beats the wider pages is measured
/// there with `RP_FILM_RACE`, both ways, before either is the shipped one.
const ALLOCATE: bool = option_env!("RP_TODAY_FILM_ALLOC").is_some();

/// The bytes room `n` has under it now (0: shut).
#[must_use]
pub fn room_len(n: usize) -> usize {
    HELD.with(|h| h.get(n).map_or(0, |r| usize::from(r.pages) * PAGE))
}

/// The frames opening a room of `bytes` may take, its tables' too.
#[must_use]
pub const fn room_frames(bytes: usize) -> usize {
    bytes.div_ceil(PAGE) + 1
}

/// Room `n` opened with `bytes` of zeroed memory, the shell's alone until
/// [`super::app_may`] lets an app in.
///
/// # Errors
/// No such room, more than a room holds, open already, or no memory left
/// (and then nothing is taken).
pub fn room_open(n: usize, bytes: usize) -> Result<(), &'static str> {
    room_open_in(n, bytes, KERNEL_DOMAIN)
}

/// [`room_open`] with the room mapped in `domain`: a program called from a
/// thread of its own, which alone opens that domain for its call (the
/// music decoders' room, os-slim F5: no app the shell calls meanwhile
/// reaches it, whatever its pages' rights).
///
/// # Errors
/// As [`room_open`], or a domain past the last.
#[optimize(size)]
pub fn room_open_in(n: usize, bytes: usize, domain: u32) -> Result<(), &'static str> {
    let pages = bytes.div_ceil(PAGE);
    if n >= ROOMS || bytes > ROOM || pages == 0 || domain > 15 {
        return Err("no such room");
    }
    if room_len(n) > 0 {
        return Err("the room is open");
    }
    let attrs = Attrs {
        ap: Ap::Kernel,
        cache: if ALLOCATE {
            Cache::WriteAllocate
        } else {
            Cache::WriteBack
        },
    };
    let mut p = 0;
    while p < pages {
        let at = (room_at(n) + p * PAGE) as u32;
        let took = KERNEL.with(|k| {
            FRAMES.with(|frames| {
                TABLES.with(|t| {
                    let mut mem = Mem { k };
                    let whole = !ALLOCATE && p.is_multiple_of(BIG) && pages - p >= BIG;
                    let (f, many) = match whole.then(|| FrameAlloc::alloc(frames, 4)).flatten() {
                        Some(f) => (f, BIG),
                        None => (FrameAlloc::alloc(frames, 0).ok_or("no memory left")?, 1),
                    };
                    let phys = mem.frame_phys(f);
                    for i in 0..many {
                        mem.zero(phys + (i * PAGE) as u32);
                    }
                    let r = if many == BIG {
                        t.map_large(&mut mem, frames, at, phys, domain, attrs)
                    } else {
                        t.map_small(&mut mem, frames, at, phys, domain, attrs)
                    };
                    r.map(|()| many).map_err(|e| {
                        FrameAlloc::free(frames, f);
                        e.name()
                    })
                })
            })
        });
        match took {
            Ok(many) => {
                HELD.with(|h| {
                    h[n].domain = domain as u8;
                    if many == BIG {
                        h[n].big |= 1 << (p / BIG);
                    }
                    p += many;
                    h[n].pages = p as u16;
                });
            }
            Err(e) => {
                room_close(n);
                return Err(e);
            }
        }
    }
    Ok(())
}

/// Page `page` of room `n`, for the shell to fill or to read, through the
/// memory's own address. Before filling a room's pages, or before reading
/// what was written at the room's address, [`room_settle`]. `false`: not
/// there.
pub fn room_page(n: usize, page: usize, f: impl FnOnce(&mut [u8; 4096])) -> bool {
    if page * PAGE >= room_len(n) {
        return false;
    }
    let at = (room_at(n) + page * PAGE) as u32;
    KERNEL.with(|k| {
        TABLES.with(|t| {
            let mut mem = Mem { k };
            let Some((phys, _)) = t.translate(&mut mem, at) else {
                return false;
            };
            debug_assert!(phys >= BASE);
            mem.with_page(phys & !0xFFF, f);
            true
        })
    })
}

/// What was written at room `n`'s address put in memory, and nothing of it
/// left in the caches: before [`room_page`], and after it has filled pages
/// (code among them).
pub fn room_settle(n: usize) {
    let len = room_len(n);
    if len == 0 {
        return;
    }
    room_far(n);
    to_memory(n, room_at(n) as u32, len as u32);
}

/// `len` bytes from `at`, room `n`'s, out of the caches and in memory.
fn to_memory(n: usize, at: u32, len: u32) {
    // a room in a domain of its own is reached here only for this (masked:
    // no switch sees the domain open)
    let domain = HELD.with(|h| u32::from(h[n].domain));
    let was = rp_hal_pxa27x::rt::irqs_enabled_now();
    rp_hal_pxa27x::rt::irq_disable();
    let dacr = cpu::dacr();
    cpu::set_dacr(dacr | 0b01 << (2 * domain));
    cpu::clean_invalidate_range(at, len);
    cpu::set_dacr(dacr);
    if was {
        rp_hal_pxa27x::rt::irq_enable();
    }
}

/// Pages of rooms on the processor's own memory at once: all of the range
/// kept for them.
const NEAR: usize = sram_map::KERNEL_HIGH.size / PAGE;

/// Those pages: the range once taken, and for each of its pages which
/// room's page lies there (its address, 0: none) and the memory it left.
struct Near {
    words: Option<&'static mut [u32]>,
    held: [(u32, u32); NEAR],
}

static NEARBY: Global<Near> = Global::new(Near {
    words: None,
    held: [(0, 0); NEAR],
});

/// The pages that `len` bytes from `at` lie in, of the room that `area` is
/// in (a program's call area: it names no other's memory), put on the
/// processor's own memory at the addresses they have, as far as there is
/// room for them (54 ns a cache line there against 238 on the X51v); how
/// many are there now. No bytes: all the room's go home, as they do when it
/// is settled or closed ([`room_far`]). The program must be waiting. For a program that says which of its pages it lives in:
/// the film decoder's working state and the strip it draws in.
///
/// Rule 0: a textbook program is linked for its fast memory, and Linux's
/// `sram_alloc` hands out blocks a driver copies through by hand. Ours moves
/// the page under the program while it waits: no address in it changes, it
/// may do nothing more than before, and any program can ask.
#[optimize(size)]
pub fn room_near(area: usize, at: usize, len: usize) -> usize {
    if !ROOMS_AT.contains(&area) {
        return 0;
    }
    let n = (area - AT) / ROOM;
    if len == 0 {
        room_far(n);
        return 0;
    }
    let off = at.wrapping_sub(room_at(n));
    if len > room_len(n) || off > room_len(n) - len {
        return 0;
    }
    let mut there = 0;
    for page in off / PAGE..=(off + len - 1) / PAGE {
        let mva = (room_at(n) + page * PAGE) as u32;
        there += usize::from(one_near(n, mva));
    }
    there
}

/// `len` bytes from `at`, of one open room, all in memory and as the bus has
/// them (its domain open to the caller's thread), for a channel that only reads them: pieces that lie
/// together in `out`, (address, bytes); how many, 0 where they aren't all
/// the room's or are more pieces than that. The program leaves them alone
/// until the channel is through.
#[optimize(size)]
pub fn room_pieces(at: usize, len: usize, out: &mut [(u32, u32)]) -> usize {
    if !ROOMS_AT.contains(&at) || len == 0 {
        return 0;
    }
    let n = (at - AT) / ROOM;
    let off = at - room_at(n);
    if len > room_len(n) || off > room_len(n) - len {
        return 0;
    }
    cpu::clean_range(at as u32, len as u32);
    let mut count = 0;
    KERNEL.with(|k| {
        TABLES.with(|t| {
            let mut mem = Mem { k };
            let (mut at, end) = (at as u32, (at + len) as u32);
            while at < end {
                let some = (PAGE as u32 - at % PAGE as u32).min(end - at);
                let Some((phys, _)) = t.translate(&mut mem, at) else {
                    return 0;
                };
                if let Some(last) = out[..count].last_mut()
                    && last.0 + last.1 == phys
                {
                    last.1 += some;
                } else if let Some(new) = out.get_mut(count) {
                    *new = (phys, some);
                    count += 1;
                } else {
                    return 0;
                }
                at += some;
            }
            count
        })
    })
}

/// Room `n`'s page at `mva` put there; whether it is.
fn one_near(n: usize, mva: u32) -> bool {
    NEARBY.with(|s| {
        if s.held.iter().any(|h| h.0 == mva) {
            return true;
        }
        if s.words.is_none() {
            s.words = diag::take_sram_range(sram_map::KERNEL_HIGH);
        }
        let (Some(words), Some(k)) = (&mut s.words, s.held.iter().position(|h| h.0 == 0)) else {
            return false;
        };
        let to = &mut words[k * PAGE / 4..][..PAGE / 4];
        to_memory(n, mva, PAGE as u32);
        let was = moved(mva, |mem, was| {
            mem.with_page(was, |from| {
                rp_hal_mem::words_as_bytes_mut(to).copy_from_slice(from);
            });
            cpu::clean_invalidate_range(to.as_ptr().addr() as u32, PAGE as u32);
            diag::SRAM_BASE + (sram_map::KERNEL_HIGH.at + k * PAGE) as u32
        });
        if let Some(was) = was {
            s.held[k] = (mva, was);
        }
        was.is_some()
    })
}

/// Room `n`'s pages on the processor's own memory home again, what they
/// hold with them.
#[optimize(size)]
fn room_far(n: usize) {
    let of = room_at(n)..room_at(n) + ROOM;
    NEARBY.with(|s| {
        for (k, held) in s.held.iter_mut().enumerate() {
            let (mva, home) = *held;
            let Some(words) = s.words.as_mut().filter(|_| of.contains(&(mva as usize))) else {
                continue;
            };
            let from = &mut words[k * PAGE / 4..][..PAGE / 4];
            to_memory(n, mva, PAGE as u32);
            let _ = moved(mva, |mem, _| {
                mem.with_page(home, |to| {
                    to.copy_from_slice(rp_hal_mem::words_as_bytes(from));
                });
                // (read through its own address: nothing of it stays cached)
                cpu::clean_invalidate_range(from.as_ptr().addr() as u32, PAGE as u32);
                home
            });
            *held = (0, 0);
        }
    });
}

/// The page at `mva` put on the memory `fill` says, once `fill` has written
/// it; where it was.
fn moved(mva: u32, fill: impl FnOnce(&mut Mem<'_>, u32) -> u32) -> Option<u32> {
    KERNEL.with(|k| {
        FRAMES.with(|frames| {
            TABLES.with(|t| {
                let mut mem = Mem { k };
                let (was, _) = t.translate(&mut mem, mva)?;
                let to = fill(&mut mem, was);
                t.repoint(&mut mem, frames, &mut XscaleMmu, mva, to).ok()
            })
        })
    })
}

/// Room `n`'s memory given back, what was in it gone. Out of every app's
/// reach first ([`super::app_may`]).
#[optimize(size)]
pub fn room_close(n: usize) {
    let len = room_len(n);
    if len == 0 {
        return;
    }
    room_far(n);
    let big = HELD.with(|h| core::mem::replace(&mut h[n], SHUT).big);
    let at = room_at(n) as u32;
    KERNEL.with(|k| {
        FRAMES.with(|frames| {
            TABLES.with(|t| {
                let mut mem = Mem { k };
                t.unmap(&mut mem, frames, &mut XscaleMmu, at, len as u32, |u, f| {
                    let page = ((u.mva - at) as usize) / PAGE;
                    // (a large page came as one block, given back as one)
                    if big & 1 << (page / BIG) == 0 || page.is_multiple_of(BIG) {
                        FrameAlloc::free(f, ((u.phys - BASE) / 4096) as usize);
                    }
                });
            });
        });
    });
}
