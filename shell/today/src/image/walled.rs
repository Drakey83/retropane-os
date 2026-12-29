//! Every app called through the wall (O5 P3, docs/design/app-processes.md):
//! in user mode on the shell's thread, on a stack of its own. All it can
//! reach is its own memory (its code and constants to read), the pages its
//! call is made in, the OS's code and constants and the glass's art to
//! read, and, only while it uses them, its own pictures; the organizer's
//! records the programs that keep them. A fault, or a title that isn't in
//! its own program, ends the app alone.
//!
//! Which app may reach what is changed only when another app is called, so
//! a call costs two exceptions and no page table work.

#[allow(clippy::wildcard_imports)]
use super::*;
use core::cell::RefCell;
use core::ops::Range;
use rp_app::Shapes;
use rp_app::call::{Call, From, Large, Left, Own, Room};
use rp_draw::pics::{Pic, Pics};
use rp_hal_user::app as ask;
use rp_kernel_os::Right;

/// An app's stack (words): the deepest app's path is Contacts' import.
const STACK: usize = 8192;

/// Room for an opening record wherever it starts.
const OPENING: usize = core::mem::size_of::<rp_app::Opening>() + 8;

/// What a call is made in, all of it the app's to change: the stack (first:
/// running past its end meets the page before, which no app may reach),
/// then what it is given and what it answers.
#[repr(C)]
pub(super) struct Calls {
    stack: [u32; STACK],
    room: Room,
    /// An opening record's bytes (aligned as it is placed).
    opening: [u8; OPENING],
}

/// The longest settings kept in one go (the radio's stations, 1,608 B).
const KEPT: usize = 2048;

/// The shell's own side.
pub(super) struct Desk {
    /// The frame the shell draws into.
    pub(super) frame: Frame,
    /// The picture store's handles.
    pub(super) pics: Pics<'static>,
    /// Settings on their way to or from an app.
    pub(super) answers: [u8; KEPT],
    /// A long record an app that may only read the organizer keeps.
    pub(super) large: RefCell<Large>,
}

/// The desk made in `room`, `pics` making the picture store's.
#[inline(never)]
pub(super) fn desk(
    room: &'static mut [u32],
    pics: impl FnOnce(&mut core::mem::MaybeUninit<Pics<'static>>),
) -> Option<&'static mut Desk> {
    let (m, _) = rp_hal_mem::uninit_in::<Desk>(rp_hal_mem::words_as_bytes_mut(room))?;
    Some(rp_hal_mem::in_place!(m, Desk {
        frame: @with Frame::new_in,
        pics: @with pics,
        answers: [0; KEPT],
        large: RefCell::new(Large::NONE),
    }))
}

/// The memory beside the apps' own (each on whole pages).
#[derive(Clone)]
pub(super) struct Memory {
    /// [`Calls`]'.
    pub(super) calls: Range<usize>,
    /// The glass's art, to read.
    pub(super) glass: Range<usize>,
    /// The organizer's records: for [`records`]' programs.
    pub(super) records: Range<usize>,
    /// Where the network's answers and the card's files kept lie: a long
    /// one is read there.
    pub(super) long: [Range<usize>; 2],
}

/// A program as it was laid out.
#[derive(Clone, Copy)]
struct Place {
    /// Its memory's start ([`rp_kernel_os::room_at`]).
    at: usize,
    /// Its memory's length.
    len: usize,
    /// Where what it may change starts ([`rp_today::program::Placed::own`]).
    own: usize,
    /// Its answering entry (0: none loaded).
    serve: u32,
    /// Its own corner pictures, in its memory.
    shapes: Option<&'static Shapes>,
}

const NOWHERE: Place = Place {
    at: 0,
    len: 0,
    own: 0,
    serve: 0,
    shapes: None,
};

struct Apps {
    calls: &'static mut Calls,
    answers: &'static mut [u8; KEPT],
    large: &'static RefCell<Large>,
    slots: [Place; DESKTOP + 1],
    /// The program that may reach its memory now.
    now: Option<usize>,
    records: Range<usize>,
    long: [Range<usize>; 2],
    /// The profile's count ([`super::PROFILE`]): calls and their ticks, of
    /// the drawings and of the rest.
    spent: [(u32, u32); 2],
}

/// Held for a whole call: an app's calls don't nest.
static APPS: rt::Lend<Apps> = rt::Lend::new();

/// What program `n` may do with the organizer's records: Calendar,
/// Contacts, Tasks, Notes and Calculator (its history) keep some, Pages
/// shows the day's. The others' settings are kept there for them, asked for
/// by name ([`may_keep`]).
const fn records(n: usize) -> Option<Right> {
    match n {
        0..=4 => Some(Right::Write),
        PAGES => Some(Right::Read),
        _ => None,
    }
}

const SETTINGS: usize = 5;
const PAGES: usize = 6;
const MUSIC: usize = 8;
const _: () = {
    use rp_today::program::PROGRAMS;
    assert!(
        PROGRAMS[SETTINGS].1[2] == b'S'
            && PROGRAMS[PAGES].1[2] == b'H'
            && PROGRAMS[MUSIC].1[2] == b'M'
    );
};

/// Whether program `n` may ask for the settings kept as `name`: its own,
/// and Settings every one (that is its work).
fn may_keep(n: usize, name: &[u8]) -> bool {
    match n {
        SETTINGS => true,
        MUSIC => name.starts_with(b"Music"),
        // (R844: what its Music card keeps, written after the call)
        // (and Games' own list, R1283)
        PAGES => matches!(name, b"Music lately" | b"Music resume" | b"Games page"),
        _ => false,
    }
}

const _: () = assert!(rp_kernel_os::ROOM == rp_today::program::ROOM);

/// The desktop's number, after the programs' ([`open`]).
pub(super) const DESKTOP: usize = rp_today::program::PROGRAMS.len();

/// The wall put up, its calls made in `calls`.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn start(
    calls: &'static mut [u32],
    (answers, large): (&'static mut [u8; KEPT], &'static RefCell<Large>),
    own: Memory,
) -> Result<(), &'static str> {
    use rp_kernel_os::app_may;
    let (m, _) = rp_hal_mem::uninit_in::<Calls>(rp_hal_mem::words_as_bytes_mut(calls))
        .ok_or("no room for the calls")?;
    let calls = rp_hal_mem::in_place!(m, Calls {
        stack: @each 0,
        room: @with Room::new_in,
        opening: [0; OPENING],
    });
    rp_kernel_os::apps_wall()?;
    app_may(rp_kernel_os::code_and_constants(), Some(Right::Read))?;
    app_may(own.glass, Some(Right::Read))?;
    app_may(own.calls, Some(Right::Write))?;
    APPS.put(Apps {
        calls,
        answers,
        large,
        slots: [NOWHERE; DESKTOP + 1],
        now: None,
        records: own.records,
        long: own.long,
        spent: [(0, 0); 2],
    })
    .map_err(|_| "started twice")
}

impl Apps {
    /// No program's memory within reach, and nothing of the last one's left
    /// where the next will look.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn away(&mut self) -> Result<(), &'static str> {
        use rp_kernel_os::app_may;
        if let Some(n) = self.now.take() {
            let p = self.slots[n];
            app_may(p.at..p.at + p.own, None)?;
            app_may(p.at + p.own..p.at + p.len, None)?;
            if records(n).is_some() {
                app_may(self.records.clone(), None)?;
            }
            self.calls.stack.fill(0);
            self.calls.room.wipe();
            self.calls.opening.fill(0);
        }
        Ok(())
    }

    /// `n`'s memory within reach and no other's, its code and constants to
    /// read, and the organizer's records as `n` may have them. `None`: the
    /// rights wouldn't change, and no app is called.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn turn(&mut self, n: usize) -> Option<Place> {
        if self.now == Some(n) {
            return Some(self.slots[n]);
        }
        cost::timed(cost::TURNS, || self.turned(n))
    }

    /// [`Self::turn`], from another app.
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn turned(&mut self, n: usize) -> Option<Place> {
        use rp_kernel_os::app_may;
        let p = self.slots[n];
        self.away().ok()?;
        // (its memory away: nothing to call)
        if rp_kernel_os::room_len(n) < p.len {
            return None;
        }
        self.now = Some(n);
        app_may(p.at..p.at + p.own, Some(Right::Read)).ok()?;
        app_may(p.at + p.own..p.at + p.len, Some(Right::Write)).ok()?;
        if let Some(r) = records(n) {
            app_may(self.records.clone(), Some(r)).ok()?;
        }
        Some(p)
    }
}

/// Program `n`'s memory out of reach, before it goes or is put away: its
/// place is as it was when it comes back ([`Apps::turn`]).
pub(super) fn forget(n: usize) {
    let _ = APPS.with(|a| {
        if a.now == Some(n) {
            let _ = a.away();
        }
    });
}

/// The app just laid out in program `n`'s memory, opened through its
/// entry; false when it faulted.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn open(
    n: usize,
    placed: rp_today::program::Placed,
    opening: &mut rp_app::Opening,
) -> bool {
    let at = rp_kernel_os::room_at(n);
    let rp_today::program::Placed { entry, own, len } = placed;
    if own >= len {
        return false;
    }
    let opened = APPS.with(|a| {
        // (what was there before it went out of reach when it was let go)
        a.away().ok()?;
        a.slots[n] = Place {
            at,
            len,
            own,
            serve: entry + ask::SERVE,
            shapes: None,
        };
        a.turn(n)?;
        let sp = top(a.calls);
        // (the app fills it in, so it lies where the app may write)
        let (m, _) = rp_hal_mem::uninit_in::<rp_app::Opening>(&mut a.calls.opening)?;
        let o = m.write(core::mem::replace(opening, rp_app::Opening::new(0)));
        let to = core::ptr::from_mut(o).addr() as u32;
        let ok = rp_kernel_os::call_app(entry, sp, [to, 0, 0, 0], &mut |_, _| u32::MAX);
        *opening = core::mem::replace(o, rp_app::Opening::new(0));
        let shapes = opening.shapes.take().filter(|s| {
            let p = core::ptr::from_ref(*s);
            p.addr() >= at + own
                && p.addr() + core::mem::size_of::<Shapes>() <= at + len
                && p.is_aligned()
        });
        a.slots[n].shapes = shapes;
        (ok && shapes.is_some()).then_some(())
    });
    opened.flatten().is_some()
}

fn top(calls: &Calls) -> u32 {
    calls.stack.as_ptr_range().end.addr() as u32
}

/// How many of its pictures an app may have open at once (one read while
/// another is painted from it).
const AT_ONCE: usize = 4;

/// An app's requests, answered during its call.
struct Asks<'a, 'c> {
    /// Which program.
    n: usize,
    from: From<'a, 'c>,
    answers: &'a mut [u8; KEPT],
    /// Its pictures open now: each one's key and pages.
    open: [Option<(u32, usize, usize)>; AT_ONCE],
}

impl Asks<'_, '_> {
    fn answer(&mut self, op: u32, [a, b, c]: [u32; 3]) -> u32 {
        match op {
            ask::KEPT_LOAD | ask::KEPT_SAVE => {
                let ok = self.kept(op == ask::KEPT_SAVE, a, b, c as u16, (c >> 16) as u16);
                u32::from(ok == Some(true))
            }
            _ => self
                .picture(op, a, b as u16, (b >> 16) as u16, c)
                .unwrap_or(u32::MAX),
        }
    }

    #[cfg_attr(target_os = "none", optimize(size))]
    fn picture(&mut self, op: u32, key: u32, w: u16, h: u16, rows: u32) -> Option<u32> {
        let pics = self.from.pics?;
        let pic = Pic::of_key(key, w, h);
        let held = self.open.iter_mut().find(|o| o.is_some_and(|o| o.0 == key));
        if op == ask::PIC_SHUT {
            let (_, from, to) = held?.take()?;
            return rp_kernel_os::app_may(from..to, None).ok().map(|()| 0);
        }
        if op == ask::PIC_ALLOC || op == ask::PIC_ALLOC + 1 {
            let p = if op == ask::PIC_ALLOC {
                pics.alloc(w, h)
            } else {
                pics.alloc_exact(w, h)
            };
            return p.map(|p| p.key());
        }
        // (an app's own asks are never lent: only the desktop may)
        if op == ask::PIC_LENT {
            return pics
                .lends()
                .then(|| pics.alloc_lent(w, h, key == 1))?
                .map(|p| p.key());
        }
        if op == ask::PIC_IS_LENT {
            return Some(u32::from(pics.lent(pic)));
        }
        if held.is_some() || !pics.is_mine(pic) {
            return None;
        }
        match op {
            ask::PIC_FREE => {
                pics.free(pic);
                Some(0)
            }
            ask::PIC_RENEW => pics.renew(pic).map(|p| p.key()),
            ask::PIC_ROWS => {
                pics.rows(pic, rows as u16, (rows >> 16) as u16);
                Some(0)
            }
            ask::PIC_RECIPE => {
                pics.recipe(pic, u32::from(w) | u32::from(h) << 16, rows, 0);
                Some(0)
            }
            ask::PIC_WRITE | ask::PIC_READ => {
                let place = self.open.iter_mut().find(|o| o.is_none())?;
                let write = op == ask::PIC_WRITE;
                let r = pics.place(pic, write)?;
                let (from, to) = (r.start, r.end.next_multiple_of(4096));
                let right = if write { Right::Write } else { Right::Read };
                rp_kernel_os::app_may(from..to, Some(right)).ok()?;
                *place = Some((key, from, to));
                Some(from as u32)
            }
            _ => None,
        }
    }

    /// Its settings, read or kept for it.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn kept(&mut self, save: bool, name: u32, vals: u32, n: u16, len: u16) -> Option<bool> {
        use rp_kernel_os::{app_copy_in, app_copy_out};
        let mut named = [0u8; 32];
        let named = named.get_mut(..usize::from(n))?;
        let vals_to = self.answers.get_mut(..usize::from(len))?;
        // (the values too when loading: a short record leaves the rest)
        if !app_copy_in(name, named) || !app_copy_in(vals, vals_to) || !may_keep(self.n, named) {
            return None;
        }
        if let Some(large) = self.from.large
            && save
            && len > 64
        {
            return Some(large.borrow_mut().keep(named, vals_to));
        }
        if let Some(later) = self.from.later {
            return Some(save && later.borrow_mut().keep(named, vals_to));
        }
        let store: &RefCell<_> = self.from.kept?;
        if save {
            let mut s = store.try_borrow_mut().ok()?;
            return Some(rp_app::menu::save_to(s.as_mut()?, named, vals_to));
        }
        let s = store.try_borrow().ok()?;
        Some(rp_app::menu::load_from(s.as_ref()?, named, vals_to) && app_copy_out(vals_to, vals))
    }

    /// Everything it left open closed.
    fn shut(&mut self) {
        for (_, from, to) in self.open.iter_mut().filter_map(Option::take) {
            let _ = rp_kernel_os::app_may(from..to, None);
        }
    }
}

/// Every call into an app ([`rp_app::guard::Guard`]).
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn call(c: &mut Call<'_, '_, '_, '_>) -> bool {
    use rp_app::call::Op;
    let draws = matches!(c.op, Op::Draw(..) | Op::StartDraw(..) | Op::Bars(..));
    if !super::PROFILE {
        let k = if draws { cost::DRAWS } else { cost::CALLS };
        return cost::timed(k, || APPS.with(|a| call_in(a, c))).unwrap_or(false);
    }
    let t = rt::ticks();
    APPS.with(|a| {
        let ok = call_in(a, c);
        let (n, spent) = &mut a.spent[usize::from(!draws)];
        *n += 1;
        *spent = spent.wrapping_add(rt::ticks().wrapping_sub(t));
        ok
    })
    .unwrap_or(false)
}

/// The profile's line: what the calls into apps came to.
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn say_spent() {
    let Some([d, o]) = APPS.with(|a| a.spent) else {
        return;
    };
    let us = |(n, t): (u32, u32)| (n, t / 13 * 4, t / n.max(1) * 4 / 13);
    let ((dn, dt, de), (on, ot, oe)) = (us(d), us(o));
    let _ = rp_logln!(
        RunLog,
        "PROFILE calls into apps: {dn} drawings, {dt} us, {de} us each; {on} others, {ot} us, {oe} us each"
    );
}

#[cfg_attr(target_os = "none", optimize(size))]
fn call_in(a: &mut Apps, c: &mut Call<'_, '_, '_, '_>) -> bool {
    let state = c.p.at();
    let n = a
        .slots
        .iter()
        .position(|s| s.serve != 0 && state.wrapping_sub(s.at) < s.len);
    // (in no program's memory: not an app)
    let Some((n, p)) = n.and_then(|n| Some((n, a.turn(n)?))) else {
        let _ = rp_logln!(
            RunLog,
            "app wall: {state:#010x} is no program's, or its memory couldn't be given it: not called"
        );
        return false;
    };
    let Apps {
        calls,
        answers,
        large,
        long: lends,
        ..
    } = a;
    let sp = top(calls);
    let own = Own {
        shapes: p.shapes,
        records: records(n).is_some(),
        writes: records(n) == Some(Right::Write),
        large: Some(*large),
    };
    let ok = c.through(&mut calls.room, own, &mut |c, long, from| {
        use rp_kernel_os::app_may;
        let r = long.as_ptr_range();
        let some = !r.is_empty();
        let long = r.start.addr() / 4096 * 4096..r.end.addr().next_multiple_of(4096);
        if some {
            let lent = lends
                .iter()
                .any(|l| long.start >= l.start && long.end <= l.end);
            if !lent || app_may(long.clone(), Some(Right::Read)).is_err() {
                // (the OS's own mistake, said as one: it looked like the
                // app's fault, emu-happy 2026-12-16)
                let _ = rp_logln!(
                    RunLog,
                    "app wall: program {n} handed {long:08x?}, which no app may read: not called"
                );
                return false;
            }
        }
        let mut asks = Asks {
            n,
            from,
            answers,
            open: [None; AT_ONCE],
        };
        let at = core::ptr::from_mut(c).addr() as u32;
        let ok =
            rp_kernel_os::call_app(p.serve, sp, [at, 0, 0, 0], &mut |op, a| asks.answer(op, a));
        asks.shut();
        if some {
            let _ = app_may(long, None);
        }
        ok
    });
    // its words are read by the shell later: in its own constants, which no
    // one changes, or none
    let sound = c.out.words.iter().all(|w| {
        let from = w.as_ptr().addr().wrapping_sub(p.at);
        w.is_empty()
            || (from < p.own
                && w.len() <= p.own - from
                && core::str::from_utf8(w.as_bytes()).is_ok())
    });
    let left = match calls.room.left.take() {
        None if ok && !sound => Some(Left::Words),
        l => l,
    };
    if let Some(l) = left {
        let (what, at, kind) = match l {
            Left::Records => ("its records don't add up", 0, 0),
            Left::Drawing(at, kind) => ("no command in its drawing", at, kind),
            Left::Words => ("words not its own", 0, 0),
        };
        let _ = rp_logln!(
            RunLog,
            "app wall: program {n} left what can't be taken: {what} (byte {at}, {kind}); no fault of the CPU's follows"
        );
    }
    ok && sound
}
