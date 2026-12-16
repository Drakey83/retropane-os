//! Every app called through the wall (O5 P3, docs/design/app-processes.md):
//! in user mode on the shell's thread, on a stack of its own, able to write
//! its own slot and what the shell lends every app, and nothing else. A
//! fault, or a title that isn't in its own program, ends the app alone.
//!
//! Which app may write is changed only when another app is called, so a
//! call costs two exceptions and no page table work.

#[allow(clippy::wildcard_imports)]
use super::*;
use rp_app::call::{Call, Room};

/// An app's stack (words): the deepest app's path is Contacts' import.
const STACK: usize = 8192;

/// Room for an opening record wherever it starts.
const OPENING: usize = core::mem::size_of::<rp_app::Opening>() + 8;

/// What a call is made in: the stack, then where its answer lands.
#[repr(C)]
pub(super) struct Calls {
    stack: [u32; STACK],
    room: Room,
    /// An opening record's bytes (aligned as it is placed).
    opening: [u8; OPENING],
}

/// What every app may write of the image's own, on whole pages together
/// (apart, each would round up to its own). The stack first: running past
/// its end meets the page before, which no app may write.
#[repr(C, align(4096))]
pub(super) struct Desk {
    pub(super) calls: Calls,
    /// The frame the shell and the apps draw into.
    pub(super) frame: Frame,
    /// The picture store's handles.
    pub(super) pics: rp_draw::pics::Pics<'static>,
}

static DESK: rt::Slot<Desk> = rt::Slot::new();

/// The desk made in its place, `pics` making the picture store's.
#[inline(never)]
pub(super) fn desk(
    pics: impl FnOnce(&mut core::mem::MaybeUninit<rp_draw::pics::Pics<'static>>),
) -> Option<&'static mut Desk> {
    DESK.put_in(|m| {
        rp_hal_mem::in_place!(m, Desk {
            calls: @with |m: &mut core::mem::MaybeUninit<Calls>| {
                rp_hal_mem::in_place!(m, Calls {
                    stack: @each 0,
                    room: Room::new(),
                    opening: [0; OPENING],
                });
            },
            frame: @with Frame::new_in,
            pics: @with pics,
        })
    })
}

/// The pages `d` is on.
pub(super) fn pages(d: &Desk) -> core::ops::Range<usize> {
    let at = core::ptr::from_ref(d).addr();
    at..at + core::mem::size_of::<Desk>()
}

struct Apps {
    desk: Option<&'static mut Calls>,
    /// Where each program lies, and its answering entry (0: none loaded).
    slots: [(u32, u32); DESKTOP + 1],
    /// The program that may write its slot now.
    now: Option<usize>,
    /// The organizer's records (start, end): only the programs that keep
    /// some may change them ([`keeps_records`]).
    records: (usize, usize),
}

static APPS: rt::Global<Apps> = rt::Global::new(Apps {
    desk: None,
    slots: [(0, 0); DESKTOP + 1],
    now: None,
    records: (0, 0),
});

/// Whether program `n` changes the organizer's records: Calendar,
/// Contacts, Tasks, Notes and Calculator (its history). Settings, Pages,
/// Wireless and Music may read them only.
const fn keeps_records(n: usize) -> bool {
    n < 5
}

const SLOT: usize = rp_today::program::SLOT;

/// The desktop's slot, after the programs' ([`open`]).
pub(super) const DESKTOP: usize = rp_today::program::PROGRAMS.len();

/// The wall put up: `lent` is what every app may change (whole pages).
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn start(
    calls: &'static mut Calls,
    slots: &[&'static mut [u8]],
    desktop: &[u8],
    lent: &[core::ops::Range<usize>],
    records: core::ops::Range<usize>,
) -> Result<(), &'static str> {
    rp_kernel_os::apps_wall()?;
    for r in lent {
        rp_kernel_os::app_may_write(r.clone(), true)?;
    }
    APPS.with(|a| {
        for (s, p) in a.slots.iter_mut().zip(slots) {
            s.0 = p.as_ptr() as u32;
        }
        a.slots[DESKTOP].0 = desktop.as_ptr() as u32;
        a.desk = Some(calls);
        a.records = (records.start, records.end);
    });
    Ok(())
}

/// `n`'s slot writable and no other's, the organizer's records as `n` may
/// have them; `n`'s answering entry. `None`: the rights wouldn't change, and
/// no app is called.
#[cfg_attr(target_os = "none", optimize(size))]
fn turn(n: usize) -> Option<u32> {
    use rp_kernel_os::app_may_write;
    let (was, at, (from, to)) = APPS.with(|a| (a.now, a.slots[n], a.records));
    if was != Some(n) {
        let pages = |at: u32| at as usize..at as usize + SLOT;
        if let Some(w) = was {
            APPS.with(|a| a.now = None);
            app_may_write(pages(APPS.with(|a| a.slots[w].0)), false).ok()?;
            if keeps_records(w) {
                app_may_write(from..to, false).ok()?;
            }
        }
        app_may_write(pages(at.0), true).ok()?;
        if keeps_records(n) {
            app_may_write(from..to, true).ok()?;
        }
        APPS.with(|a| a.now = Some(n));
    }
    Some(at.1)
}

/// The app just laid out in slot `n` opened through `entry`; false when it
/// faulted.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn open(n: usize, entry: u32, opening: &mut rp_app::Opening) -> bool {
    let at = APPS.with(|a| {
        a.slots[n].1 = entry + rp_hal_user::app::SERVE;
        a.slots[n].0
    });
    // (its code was just written there)
    rp_hal_pxa27x::cpu::clean_invalidate_range(at, SLOT as u32);
    if !(at..at + SLOT as u32).contains(&entry) || turn(n).is_none() {
        return false;
    }
    let Some(desk) = APPS.with(|a| a.desk.take()) else {
        return false;
    };
    let sp = top(desk);
    // (the app fills it in, so it lies where the app may write)
    let ok = rp_hal_mem::uninit_in::<rp_app::Opening>(&mut desk.opening).is_some_and(|(m, _)| {
        let o = m.write(core::mem::replace(opening, rp_app::Opening::new(0)));
        let at = core::ptr::from_mut(o).addr() as u32;
        let ok = rp_kernel_os::call_app(entry, sp, [at, 0, 0, 0]);
        *opening = core::mem::replace(o, rp_app::Opening::new(0));
        ok
    });
    APPS.with(|a| a.desk = Some(desk));
    ok
}

fn top(desk: &Calls) -> u32 {
    desk.stack.as_ptr_range().end.addr() as u32
}

/// Every call into an app ([`rp_app::guard::Guard`]).
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn call(c: &mut Call<'_, '_, '_>) -> bool {
    let state = c.p.at() as u32;
    let n = APPS.with(|a| {
        a.slots
            .iter()
            .position(|s| s.1 != 0 && state.wrapping_sub(s.0) < SLOT as u32)
    });
    let Some(n) = n else {
        // (in no program's slot: not an app)
        return false;
    };
    let (Some(serve), Some(desk)) = (turn(n), APPS.with(|a| a.desk.take())) else {
        return false;
    };
    let sp = top(desk);
    let ok = c.through(&mut desk.room, &mut |c| {
        rp_kernel_os::call_app(serve, sp, [core::ptr::from_mut(c).addr() as u32, 0, 0, 0])
    });
    let at = APPS.with(|a| {
        a.desk = Some(desk);
        a.slots[n].0
    });
    // its words are read by the shell later: in its own program, or none
    ok && c.out.words.iter().all(|w| {
        let from = (w.as_ptr().addr() as u32).wrapping_sub(at) as usize;
        w.is_empty() || (from < SLOT && w.len() <= SLOT - from)
    })
}
