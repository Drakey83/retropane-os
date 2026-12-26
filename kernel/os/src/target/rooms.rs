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
use rp_hal_pxa27x::cpu;
use rp_hal_pxa27x::rt::Global;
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
        cache: Cache::WriteBack,
    };
    let mut p = 0;
    while p < pages {
        let at = (room_at(n) + p * PAGE) as u32;
        let took = KERNEL.with(|k| {
            FRAMES.with(|frames| {
                TABLES.with(|t| {
                    let mut mem = Mem { k };
                    let whole = p.is_multiple_of(BIG) && pages - p >= BIG;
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
    // a room in a domain of its own is reached here only for this (masked:
    // no switch sees the domain open)
    let domain = HELD.with(|h| u32::from(h[n].domain));
    let was = rp_hal_pxa27x::rt::irqs_enabled_now();
    rp_hal_pxa27x::rt::irq_disable();
    let dacr = cpu::dacr();
    cpu::set_dacr(dacr | 0b01 << (2 * domain));
    cpu::clean_invalidate_range(room_at(n) as u32, len as u32);
    cpu::set_dacr(dacr);
    if was {
        rp_hal_pxa27x::rt::irq_enable();
    }
}

/// Room `n`'s memory given back, what was in it gone. Out of every app's
/// reach first ([`super::app_may`]).
#[optimize(size)]
pub fn room_close(n: usize) {
    let len = room_len(n);
    if len == 0 {
        return;
    }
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
