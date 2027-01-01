//! Threads, and everything a program waits for (ADR-0043 rule 9).
//!
//! Rule 0. In Windows CE an event, a mutex and every wait on one is a call
//! into the kernel, taken or not. Here they are words beside the program,
//! changed under one short lock; the kernel only starts a thread, ends it,
//! and lets it sleep until another wakes it. So setting an event nobody
//! waits for, or taking a free mutex or section, never leaves the program.
//!
//! A waiter marks its place in the object's `waiting` bits, and whoever
//! changes the object wakes the places marked; the woken look again. Eight
//! places at most, so "wake them all" is cheap and none is forgotten.

use core::cell::UnsafeCell;
use core::ffi::c_int;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

use rp_hal_user::{
    PROGRAM_THREADS, exit, program_place, sleep, thread_end, thread_park, thread_start,
    thread_urgency, thread_wake, thread_wake_left,
};

use alloc::vec::Vec;

use crate::calls::{HZ, new_thread_words, set_last_error, ticks};
use crate::edge::call;

/// The threads there may be.
pub const PLACES: usize = PROGRAM_THREADS as usize;

/// The running thread's place, by its stack.
pub fn place() -> usize {
    let here = 0u32;
    // (never past the last: a stack of the program's own is the first's)
    (program_place(core::ptr::from_ref(&here) as usize as u32) as usize) % PLACES
}

core::arch::global_asm!(
    r#"
    .section .text.rp_ce_swap, "ax"
    .arm
    .balign 4
    @ rp_ce_swap(word, new) -> old, in one step no other thread can split.
    .global rp_ce_swap
    .type   rp_ce_swap, %function
rp_ce_swap:
    swp     r2, r1, [r0]
    mov     r0, r2
    bx      lr
    "#
);

unsafe extern "C" {
    fn rp_ce_swap(word: *mut u32, new: u32) -> u32;
}

/// What is shared between the threads, changed by one at a time.
pub struct Shared<T> {
    held: UnsafeCell<u32>,
    what: UnsafeCell<T>,
}

// SAFETY: `with` lets one thread in at a time.
unsafe impl<T> Sync for Shared<T> {}

impl<T> Shared<T> {
    /// Not held.
    pub const fn new(what: T) -> Self {
        Self {
            held: UnsafeCell::new(0),
            what: UnsafeCell::new(what),
        }
    }

    /// `f` with it. `f` is short, calls nothing of the program's, and never
    /// comes back here: a thread that finds it held sleeps a moment, so the
    /// holder runs whatever their urgencies.
    pub fn with<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        // SAFETY: a word of our own.
        while unsafe { rp_ce_swap(self.held.get(), 1) } != 0 {
            let _ = sleep(HZ / 20_000);
        }
        // SAFETY: the word above keeps every other thread out, and `f`
        // doesn't come back in, so this is the only reference.
        let r = f(unsafe { &mut *self.what.get() });
        // SAFETY: as above; the swap is a store the compiler can't move.
        unsafe { rp_ce_swap(self.held.get(), 0) };
        r
    }

    /// The same without a function to give it to: held until what comes back
    /// is dropped. One small call each way, wherever it is asked for.
    #[inline(never)]
    pub fn take(&self) -> Taken<'_, T> {
        // SAFETY: a word of our own.
        while unsafe { rp_ce_swap(self.held.get(), 1) } != 0 {
            let _ = sleep(HZ / 20_000);
        }
        Taken(self)
    }

    #[inline(never)]
    fn let_go(&self) {
        // SAFETY: as in `with`; a [`Taken`] is the one that holds it.
        unsafe { rp_ce_swap(self.held.get(), 0) };
    }
}

/// A [`Shared`] held by this thread.
pub struct Taken<'a, T>(&'a Shared<T>);

impl<T> core::ops::Deref for Taken<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: held, so no other thread has it; borrowed as this is.
        unsafe { &*self.0.what.get() }
    }
}

impl<T> core::ops::DerefMut for Taken<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: as above.
        unsafe { &mut *self.0.what.get() }
    }
}

impl<T> Drop for Taken<'_, T> {
    fn drop(&mut self) {
        self.0.let_go();
    }
}

/// One of something for each thread, reached by none but its own.
pub struct Each<T>([T; PLACES]);

// SAFETY: `mine` gives a thread its own place's, no two the same.
unsafe impl<T> Sync for Each<T> {}

impl<T> Each<T> {
    pub const fn new(all: [T; PLACES]) -> Self {
        Self(all)
    }

    pub fn mine(&self) -> &T {
        &self.0[place()]
    }
}

/// Each place's urgency (0 the most, 3 as it starts): the one it asked for,
/// and the one it runs at while a more urgent thread waits for what it holds
/// (ADR-0010 rule 7).
struct Urgency {
    own: [u8; PLACES],
    now: [u8; PLACES],
}

static URGENCY: Shared<Urgency> = Shared::new(Urgency {
    own: [3; PLACES],
    now: [3; PLACES],
});

/// The running thread is about to wait for what the thread at `owner` holds:
/// its urgency lent, so no thread between the two keeps both from running.
/// Called with the lock over what is held, so it can't be let go meanwhile.
/// (To its direct owner; what that one waits for in turn isn't followed.)
#[optimize(size)]
fn lend(owner: usize) {
    let me = place();
    let lent = URGENCY.with(|u| {
        let mine = u.now[me];
        (mine < u.now[owner]).then(|| {
            u.now[owner] = mine;
            mine
        })
    });
    if let Some(mine) = lent {
        let _ = thread_urgency(owner as u32, u32::from(mine));
    }
}

/// The running thread let something go: what it was lent goes back.
#[optimize(size)]
fn give_back() {
    let me = place();
    let back = URGENCY.with(|u| {
        let own = u.own[me];
        (core::mem::replace(&mut u.now[me], own) != own).then_some(own)
    });
    if let Some(own) = back {
        let _ = thread_urgency(me as u32, u32::from(own));
    }
}

/// The urgency of the thread at `p` as it asks for it.
#[optimize(size)]
pub fn set_urgency(p: usize, to: u8) {
    URGENCY.with(|u| (u.own[p], u.now[p]) = (to, to));
}

const INFINITE: u32 = !0;
const TIMED_OUT: u32 = 258;
const FAILED: u32 = !0;
const STILL_ACTIVE: u32 = 0x103;

const BAD_HANDLE: u32 = 6;
const NO_ROOM: u32 = 8;
const BAD_PARAMETER: u32 = 87;
const EXISTS: u32 = 183;
/// `ERROR_FILE_NOT_FOUND`: no object by that name.
const NOT_FOUND: u32 = 2;
const NOT_OWNER: u32 = 288;
const TOO_MANY: u32 = 298;

/// What a handle stands for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Free,
    /// `manual`: stays set for everyone.
    Event {
        manual: bool,
        set: bool,
    },
    /// `owner`: a place and one, 0 nobody's.
    Mutex {
        owner: u8,
        count: u32,
    },
    Semaphore {
        count: u32,
        most: u32,
    },
    /// `held`: starts still owed ([`resume`]).
    Thread {
        place: u8,
        held: u32,
        code: Option<u32>,
    },
}

#[derive(Clone, Copy)]
struct Object {
    kind: Kind,
    /// Handles open, and a running thread counts itself.
    uses: u8,
    /// Counted up each time the slot is given out, so an old handle is
    /// caught.
    turn: u8,
    /// The places waiting for it.
    waiting: u8,
    /// Those a pulse let go that haven't looked yet.
    let_go: u8,
    /// Its name's hash; 0: none.
    name: u32,
}

/// The most at a time: a guard against a program that never closes one, no
/// more. A place is taken from the heap when it is first needed.
const OBJECTS: usize = 1 << 10;

struct Table {
    objects: Vec<Object>,
    /// Each place's thread object, for `ExitThread` and `GetCurrentThread`
    /// (the first thread has none until asked for).
    own: [u16; PLACES],
}

/// No place.
const NONE: u8 = u8::MAX;
/// No object.
const NO_OBJECT: u16 = u16::MAX;

static TABLE: Shared<Table> = Shared::new(Table {
    objects: Vec::new(),
    own: [NO_OBJECT; PLACES],
});

/// Handles are none of an address's, never 0, -1, 65 or 66.
const HANDLES: u32 = 0x4000_0000;
/// `GetCurrentThread()`'s, built into programs.
const THIS_THREAD: u32 = 65;

impl Object {
    /// Its handle, at place `k`.
    fn handle(&self, k: usize) -> u32 {
        HANDLES | u32::from(self.turn) << 14 | (k as u32) << 2
    }
}

impl Table {
    fn handle(&self, k: usize) -> u32 {
        self.objects[k].handle(k)
    }

    fn index(&self, h: u32) -> Option<usize> {
        if h == THIS_THREAD {
            let own = self.own[place()];
            return (own != NO_OBJECT).then_some(usize::from(own));
        }
        let k = (h >> 2 & 0xFFF) as usize;
        let o = self.objects.get(k)?;
        (h == o.handle(k) && o.kind != Kind::Free && o.uses > 0).then_some(k)
    }

    #[optimize(size)]
    fn add(&mut self, kind: Kind, name: u32) -> Option<usize> {
        let free = self.objects.iter().position(|o| o.kind == Kind::Free);
        let k = free.unwrap_or(self.objects.len());
        if free.is_none() && (k >= OBJECTS || self.objects.try_reserve(1).is_err()) {
            return None;
        }
        let turn = free.map_or(1, |k| self.objects[k].turn.wrapping_add(1));
        let o = Object {
            kind,
            uses: 1,
            turn,
            waiting: 0,
            let_go: 0,
            name,
        };
        if free.is_some() {
            self.objects[k] = o;
        } else {
            self.objects.push(o);
        }
        Some(k)
    }

    fn drop_use(&mut self, k: usize) {
        let o = &mut self.objects[k];
        o.uses -= 1;
        if o.uses == 0 {
            o.kind = Kind::Free;
        }
    }

    /// The thread at `me` marked at object `k` where it goes on waiting,
    /// nowhere once it doesn't.
    #[inline]
    fn mark(&mut self, k: usize, me: usize, waits: bool) {
        let o = &mut self.objects[k];
        let bit = 1 << me;
        o.waiting = o.waiting & !bit | if waits { bit } else { 0 };
        o.let_go &= !bit;
        if waits
            && let Kind::Mutex {
                owner: owner @ 1.., ..
            } = o.kind
        {
            lend(usize::from(owner) - 1);
        }
    }

    /// [`take`](Self::take) for a thread that waits for `h` alone: the
    /// object found once, not once to take it and once to mark it.
    fn take_or_wait(&mut self, h: u32, me: usize) -> Result<bool, u32> {
        let k = self.index(h).ok_or(BAD_HANDLE)?;
        let got = self.take(k, me);
        self.mark(k, me, !got);
        Ok(got)
    }

    /// The same for several: which of them it took.
    #[inline(never)]
    #[optimize(size)]
    fn take_or_wait_any(&mut self, handles: &[u32], me: usize) -> Result<Option<u32>, u32> {
        let mut found = Ok(None);
        for (i, &h) in handles.iter().enumerate() {
            let Some(k) = self.index(h) else {
                found = Err(BAD_HANDLE);
                break;
            };
            if self.take(k, me) {
                found = Ok(Some(i as u32));
                break;
            }
        }
        for &h in handles {
            if let Some(k) = self.index(h) {
                self.mark(k, me, found == Ok(None));
            }
        }
        found
    }

    /// Takes object `k` for the thread at `me` if it is there to take.
    fn take(&mut self, k: usize, me: usize) -> bool {
        let o = &mut self.objects[k];
        if o.let_go & 1 << me != 0 {
            o.let_go &= !(1 << me);
            return true;
        }
        match &mut o.kind {
            Kind::Event { manual, set } => {
                let was = *set;
                *set = was && *manual;
                was
            }
            Kind::Mutex { owner, count } => {
                let mine = me as u8 + 1;
                let ours = *owner == 0 || *owner == mine;
                if ours {
                    *owner = mine;
                    *count += 1;
                }
                ours
            }
            Kind::Semaphore { count, .. } => {
                let any = *count > 0;
                *count -= u32::from(any);
                any
            }
            Kind::Thread { code, .. } => code.is_some(),
            Kind::Free => false,
        }
    }
}

/// Wakes the places in `who`.
fn wake(who: u8) {
    if who == 0 {
        return;
    }
    let me = place() as u32;
    for k in (0..PLACES).filter(|k| who & 1 << k != 0) {
        thread_wake_left(me, k as u32);
    }
}

/// `f` on `h`'s object and whom to wake after; `None`, and the error set,
/// for a handle that isn't one, or what `f` refuses.
fn change<R>(h: u32, f: impl FnOnce(&mut Object) -> Result<R, u32>) -> Option<R> {
    let done = TABLE.with(|t| {
        let k = t.index(h).ok_or(BAD_HANDLE)?;
        let r = f(&mut t.objects[k])?;
        Ok((r, core::mem::take(&mut t.objects[k].waiting)))
    });
    match done {
        Ok((r, who)) => {
            wake(who);
            Some(r)
        }
        Err(e) => {
            set_last_error(e);
            None
        }
    }
}

/// [`change`] for the calls made now and then: one copy for all of them.
#[inline(never)]
#[optimize(size)]
fn change_now_and_then(h: u32, f: &mut dyn FnMut(&mut Object) -> Result<u32, u32>) -> Option<u32> {
    change(h, f)
}

/// A name's hash, never 0; 0 for no name.
///
/// # Safety
/// `s` is null or a string of the program's.
#[optimize(size)]
unsafe fn name_of(s: *const u16) -> u32 {
    if s.is_null() {
        return 0;
    }
    let (mut h, mut p) = (0x811C_9DC5_u32, s);
    loop {
        // SAFETY: up to the string's end mark.
        let c = unsafe { p.read() };
        if c == 0 {
            return h.max(1);
        }
        h = (h ^ u32::from(c)).wrapping_mul(0x0100_0193);
        // SAFETY: as above.
        p = unsafe { p.add(1) };
    }
}

/// A new object, or the one of that name (`ERROR_ALREADY_EXISTS`); 0: none.
#[optimize(size)]
fn make(kind: Kind, name: u32) -> u32 {
    let (h, e) = TABLE.with(|t| {
        if name != 0
            && let Some(k) = t.objects.iter().position(|o| {
                o.name == name && core::mem::discriminant(&o.kind) == core::mem::discriminant(&kind)
            })
        {
            t.objects[k].uses = t.objects[k].uses.saturating_add(1);
            return (t.handle(k), EXISTS);
        }
        match t.add(kind, name) {
            Some(k) => (t.handle(k), 0),
            None => (0, NO_ROOM),
        }
    });
    set_last_error(e);
    h
}

#[optimize(size)]
pub unsafe extern "C" fn create_event(_: u32, manual: c_int, set: c_int, name: *const u16) -> u32 {
    let kind = Kind::Event {
        manual: manual != 0,
        set: set != 0,
    };
    // SAFETY: the program's string.
    make(kind, unsafe { name_of(name) })
}

/// `OpenEventW`: one there already by its name, never a new one.
#[optimize(size)]
pub unsafe extern "C" fn open_event(_: u32, _inherit: c_int, name: *const u16) -> u32 {
    // SAFETY: the program's string.
    let name = unsafe { name_of(name) };
    let found = TABLE.with(|t| {
        let k = t.objects.iter().position(|o| {
            name != 0 && o.name == name && o.uses != 0 && matches!(o.kind, Kind::Event { .. })
        })?;
        t.objects[k].uses = t.objects[k].uses.saturating_add(1);
        Some(t.handle(k))
    });
    set_last_error(if found.is_some() { 0 } else { NOT_FOUND });
    found.unwrap_or(0)
}

#[optimize(size)]
pub unsafe extern "C" fn create_mutex(_: u32, owned: c_int, name: *const u16) -> u32 {
    let mine = owned != 0;
    let kind = Kind::Mutex {
        owner: if mine { place() as u8 + 1 } else { 0 },
        count: u32::from(mine),
    };
    // SAFETY: the program's string.
    make(kind, unsafe { name_of(name) })
}

#[optimize(size)]
pub unsafe extern "C" fn create_semaphore(_: u32, count: i32, most: i32, name: *const u16) -> u32 {
    let (Ok(count), Ok(most)) = (u32::try_from(count), u32::try_from(most)) else {
        set_last_error(BAD_PARAMETER);
        return 0;
    };
    if most == 0 || count > most {
        set_last_error(BAD_PARAMETER);
        return 0;
    }
    // SAFETY: the program's string.
    make(Kind::Semaphore { count, most }, unsafe { name_of(name) })
}

/// `PulseEvent` (1), `ResetEvent` (2) and `SetEvent` (3), one function in
/// `coredll`. A pulse lets go whoever waits now (one of them, if it resets
/// itself) and leaves it reset.
pub extern "C" fn event_modify(h: u32, how: u32) -> c_int {
    let done = change(h, |o| match &mut o.kind {
        Kind::Event { manual, set } if (1..=3).contains(&how) => {
            *set = how == 3;
            if how == 1 {
                let waiting = o.waiting;
                let one = waiting & waiting.wrapping_neg();
                o.let_go |= if *manual { waiting } else { one };
            }
            Ok(())
        }
        Kind::Event { .. } => Err(BAD_PARAMETER),
        _ => Err(BAD_HANDLE),
    });
    c_int::from(done.is_some())
}

pub extern "C" fn release_mutex(h: u32) -> c_int {
    let me = place() as u8 + 1;
    let done = change(h, |o| match &mut o.kind {
        Kind::Mutex { owner, count } if *owner == me => {
            *count -= 1;
            if *count == 0 {
                *owner = 0;
            }
            Ok(())
        }
        Kind::Mutex { .. } => Err(NOT_OWNER),
        _ => Err(BAD_HANDLE),
    });
    give_back();
    c_int::from(done.is_some())
}

#[optimize(size)]
pub unsafe extern "C" fn release_semaphore(h: u32, by: i32, before: *mut i32) -> c_int {
    let done = change_now_and_then(h, &mut |o| match &mut o.kind {
        Kind::Semaphore { count, most } => {
            let was = *count;
            let to = u32::try_from(by)
                .ok()
                .filter(|&n| n > 0)
                .ok_or(BAD_PARAMETER)?;
            *count = was
                .checked_add(to)
                .filter(|n| *n <= *most)
                .ok_or(TOO_MANY)?;
            Ok(was)
        }
        _ => Err(BAD_HANDLE),
    });
    if let Some(was) = done
        && !before.is_null()
    {
        // SAFETY: the program's own word, as documented.
        unsafe { before.write(was as i32) };
    }
    c_int::from(done.is_some())
}

/// Sleeps until woken or until `end`, a second at a time (the shell asks
/// after a program that calls nothing for five); false once `end` is past.
fn doze(end: Option<u64>) -> bool {
    let left = match end {
        None => u64::from(HZ),
        Some(end) => end.saturating_sub(ticks()),
    };
    if left == 0 {
        return false;
    }
    thread_park(left.min(u64::from(HZ)) as u32);
    stand();
    true
}

/// This thread sleeps `ms` at most, less if [`stir`]red.
pub fn nap(ms: u32) {
    thread_park(ms.saturating_mul(HZ / 1_000).clamp(1, HZ));
    stand();
}

/// The thread at `place` wakes, or doesn't fall asleep once.
pub fn stir(place: usize) {
    thread_wake(place as u32);
}

/// Waits for the first of `handles` there to take: its place among them.
fn wait_any(handles: &[u32], ms: u32) -> u32 {
    let me = place();
    let end = (ms != INFINITE).then(|| ticks() + u64::from(ms) * u64::from(HZ / 1_000));
    loop {
        let got = TABLE.with(|t| {
            if let [h] = *handles {
                return t.take_or_wait(h, me).map(|got| got.then_some(0));
            }
            t.take_or_wait_any(handles, me)
        });
        match got {
            Ok(Some(i)) => return i,
            Err(e) => {
                set_last_error(e);
                return FAILED;
            }
            Ok(None) => {}
        }
        if !doze(end) {
            TABLE.with(|t| {
                for o in &mut t.objects {
                    o.waiting &= !(1 << me);
                    o.let_go &= !(1 << me);
                }
            });
            return TIMED_OUT;
        }
    }
}

/// `Sleep`: `INFINITE` for ever; the kernel sleeps a second at most a call.
#[optimize(size)]
pub extern "C" fn sleep_ms(ms: u32) {
    const INFINITE: u32 = !0;
    let mut left = ms;
    loop {
        let n = left.min(1_000);
        let _ = sleep(n * (HZ / 1_000));
        stand();
        if ms != INFINITE {
            left -= n;
            if left == 0 {
                return;
            }
        }
    }
}

pub extern "C" fn wait_one(h: u32, ms: u32) -> u32 {
    wait_any(&[h], ms)
}

/// `WaitForMultipleObjects`: any of them; Windows CE never had "all".
#[optimize(size)]
pub unsafe extern "C" fn wait_many(n: u32, handles: *const u32, all: c_int, ms: u32) -> u32 {
    if n == 0 || n > 64 || all != 0 || handles.is_null() {
        set_last_error(BAD_PARAMETER);
        return FAILED;
    }
    let mut own = [0; 64];
    let own = &mut own[..n as usize];
    for (i, h) in own.iter_mut().enumerate() {
        // SAFETY: the program's array of `n`, as documented.
        *h = unsafe { handles.add(i).read_unaligned() };
    }
    wait_any(own, ms)
}

#[optimize(size)]
pub extern "C" fn close_handle(h: u32) -> c_int {
    if let Some(closed) = crate::files::close(h) {
        return c_int::from(closed);
    }
    let closed = TABLE.with(|t| {
        t.index(h).filter(|_| h != THIS_THREAD).map(|k| {
            t.drop_use(k);
        })
    });
    if closed.is_none() {
        set_last_error(BAD_HANDLE);
    }
    c_int::from(closed.is_some())
}

/// What a new thread is to run, kept on its creator's side until it has it.
struct Start {
    run: usize,
    param: u32,
    object: u16,
}

static STARTS: Shared<[Option<Start>; PLACES]> = Shared::new([const { None }; PLACES]);

/// A thread of the program's that does our own function `which`
/// ([`crate::way`]): whether there is one.
#[must_use]
#[optimize(size)]
pub fn go(which: usize) -> bool {
    let Some(at) = crate::way(which) else {
        return false;
    };
    // SAFETY: a function of one word, which it does not read; no word asked
    // for the thread's number.
    let h = unsafe { create_thread(0, 0, at as usize, 0, 0, core::ptr::null_mut()) };
    if h != 0 {
        close_handle(h);
    }
    h != 0
}

#[optimize(size)]
pub unsafe extern "C" fn create_thread(
    _: u32,
    _stack: u32,
    run: usize,
    param: u32,
    flags: u32,
    id: *mut u32,
) -> u32 {
    const SUSPENDED: u32 = 4;
    let made = TABLE.with(|t| {
        let k = t.add(
            Kind::Thread {
                place: NONE,
                held: u32::from(flags & SUSPENDED != 0),
                code: None,
            },
            0,
        )?;
        // (one for the handle, one for the thread itself)
        t.objects[k].uses = 2;
        Some((k, t.handle(k)))
    });
    let Some((k, h)) = made else {
        set_last_error(NO_ROOM);
        return 0;
    };
    let slot = STARTS.with(|s| {
        let at = s.iter().position(Option::is_none)?;
        s[at] = Some(Start {
            run,
            param,
            object: k as u16,
        });
        Some(at)
    });
    let started = slot.and_then(|at| {
        // (it can't look at its object before this place is written: it
        // waits for it in `begin`)
        let place = thread_start(begin, at as u32);
        if place.is_none() {
            STARTS.with(|s| s[at] = None);
        }
        place
    });
    let Some(place) = started else {
        TABLE.with(|t| {
            t.drop_use(k);
            t.drop_use(k);
        });
        set_last_error(NO_ROOM);
        return 0;
    };
    // (here, not by the thread itself as it first runs: its creator may have
    // given it another by then)
    set_urgency(place as usize, 3);
    TABLE.with(|t| {
        if let Kind::Thread { place: p, .. } = &mut t.objects[k].kind {
            *p = place as u8;
        }
        t.own[place as usize] = k as u16;
    });
    STILL.fetch_and(!(1 << place), Relaxed);
    thread_wake(place);
    if !id.is_null() {
        // SAFETY: the program's own word, as documented.
        unsafe { id.write(h) };
    }
    h
}

/// Where a thread starts: ARM, as the kernel starts one.
#[instruction_set(arm::a32)]
extern "C" fn begin(at: u32) -> ! {
    started(at)
}

/// A thread's own start: its words cleared, its turn waited for, then the
/// program's function.
#[optimize(size)]
fn started(at: u32) -> ! {
    new_thread_words(place());
    let start = STARTS.with(|s| s[at as usize % PLACES].take());
    let Some(start) = start else { end(0) };
    let k = usize::from(start.object);
    loop {
        let ready = TABLE.with(
            |t| matches!(t.objects[k].kind, Kind::Thread { place, held: 0, .. } if place != NONE),
        );
        if ready {
            break;
        }
        thread_park(HZ);
    }
    // SAFETY: the program's function, given what it asked for it.
    end(unsafe { call(start.run, start.param, 0, 0, 0) })
}

/// The running thread's end: its answer kept, who waits for it woken, what
/// it held let go. The first one's end is the program's, as in Windows CE.
#[optimize(size)]
fn end(code: u32) -> ! {
    let me = place();
    if me == 0 {
        crate::files::exit(code)
    }
    let who = TABLE.with(|t| {
        let mut who = 0;
        let mine = me as u8 + 1;
        for o in &mut t.objects {
            if let Kind::Mutex { owner, count } = &mut o.kind
                && *owner == mine
            {
                (*owner, *count) = (0, 0);
                who |= core::mem::take(&mut o.waiting);
            }
        }
        let own = core::mem::replace(&mut t.own[me], NO_OBJECT);
        if own != NO_OBJECT {
            let k = usize::from(own);
            if let Kind::Thread { code: c, .. } = &mut t.objects[k].kind {
                *c = Some(code);
            }
            who |= core::mem::take(&mut t.objects[k].waiting);
            t.drop_use(k);
        }
        who
    });
    wake(who);
    thread_end();
    exit(code)
}

#[optimize(size)]
pub extern "C" fn exit_thread(code: u32) -> ! {
    end(code)
}

/// The places told to stand still ([`suspend`]), a bit each.
static STILL: AtomicU32 = AtomicU32::new(0);

/// The running thread stands still while it was told to: asked wherever one
/// waits or has slept.
fn stand() {
    let bit = 1 << place();
    while STILL.load(Relaxed) & bit != 0 {
        thread_park(HZ);
    }
}

/// `SuspendThread`: how many starts it owed before this one. Itself at once;
/// another thread the next time it waits or sleeps, not in the middle of
/// what it does (which Windows does too, and a program then hangs on
/// whatever that thread held).
#[optimize(size)]
pub extern "C" fn suspend(h: u32) -> u32 {
    const MOST: u32 = 127;
    const REFUSED: u32 = 156;
    let mark = |place: u8, held: &mut u32| {
        let was = *held;
        *held = was + 1;
        if usize::from(place) < PLACES {
            STILL.fetch_or(1 << place, Relaxed);
        }
        was
    };
    let was = change_now_and_then(h, &mut |o| match &mut o.kind {
        Kind::Thread { held, .. } if *held >= MOST => Err(REFUSED),
        Kind::Thread { code: Some(_), .. } => Err(REFUSED),
        Kind::Thread { place, held, .. } => Ok(mark(*place, held)),
        _ => Err(BAD_HANDLE),
    });
    stand();
    was.unwrap_or(FAILED)
}

/// `ResumeThread`: how many starts were owed before this one.
#[optimize(size)]
pub extern "C" fn resume(h: u32) -> u32 {
    let mut who = NONE;
    let was = change_now_and_then(h, &mut |o| match &mut o.kind {
        Kind::Thread { place, held, .. } => {
            let was = *held;
            *held = was.saturating_sub(1);
            who = *place;
            if *held == 0 && usize::from(who) < PLACES {
                STILL.fetch_and(!(1 << who), Relaxed);
            }
            Ok(was)
        }
        _ => Err(BAD_HANDLE),
    });
    if was == Some(1) && who != NONE {
        thread_wake(u32::from(who));
    }
    was.unwrap_or(FAILED)
}

#[optimize(size)]
pub unsafe extern "C" fn exit_code(h: u32, to: *mut u32) -> c_int {
    let code = TABLE.with(|t| match t.objects[t.index(h)?].kind {
        Kind::Thread { code, .. } => Some(code.unwrap_or(STILL_ACTIVE)),
        _ => None,
    });
    let Some(code) = code.filter(|_| !to.is_null()) else {
        set_last_error(BAD_HANDLE);
        return 0;
    };
    // SAFETY: the program's own word, as documented.
    unsafe { to.write(code) };
    1
}

/// A thread handle's place: the first thread's `GetCurrentThread()` too.
#[optimize(size)]
fn place_of(h: u32) -> Option<usize> {
    if h == THIS_THREAD {
        return Some(place());
    }
    TABLE.with(|t| match t.objects[t.index(h)?].kind {
        Kind::Thread {
            place, code: None, ..
        } => Some(usize::from(place)).filter(|&p| p < PLACES),
        _ => None,
    })
}

#[optimize(size)]
pub extern "C" fn set_priority(h: u32, urgency: u32) -> c_int {
    let done = place_of(h).filter(|&p| thread_urgency(p as u32, urgency));
    match done {
        Some(p) => set_urgency(p, urgency as u8),
        None => set_last_error(BAD_PARAMETER),
    }
    c_int::from(done.is_some())
}

#[optimize(size)]
pub extern "C" fn priority(h: u32) -> u32 {
    const NOT_KNOWN: u32 = 0x7FFF_FFFF;
    let found = place_of(h).map(|p| u32::from(URGENCY.with(|u| u.own[p])));
    if found.is_none() {
        set_last_error(BAD_HANDLE);
    }
    found.unwrap_or(NOT_KNOWN)
}

/// The running thread's number (`GetCurrentThreadId`): its handle's value,
/// as in Windows CE, or one of its own for the first thread.
pub fn number() -> u32 {
    TABLE.with(|t| match t.own[place()] {
        NO_OBJECT => FIRST_NUMBER,
        k => t.handle(usize::from(k)),
    })
}

/// The number of the thread at `place`, while it runs.
#[optimize(size)]
pub fn number_at(place: usize) -> Option<u32> {
    if place == 0 {
        return Some(FIRST_NUMBER);
    }
    TABLE.with(|t| {
        let k = *t.own.get(place)?;
        (k != NO_OBJECT).then(|| t.handle(usize::from(k)))
    })
}

/// The first thread's number.
const FIRST_NUMBER: u32 = HANDLES | 0x3F_FF00;

/// The place of the thread with that number, while it runs.
#[optimize(size)]
pub fn place_numbered(n: u32) -> Option<usize> {
    match n {
        FIRST_NUMBER => Some(0),
        THIS_THREAD => None,
        _ => place_of(n),
    }
}

/// `CRITICAL_SECTION`, in the program's memory: five words of ours.
#[repr(C)]
pub struct Section {
    count: u32,
    /// A place and one; 0: nobody's.
    owner: u32,
    waiting: u32,
    _rest: [u32; 2],
}

/// The lock over every section's words.
static SECTIONS: Shared<()> = Shared::new(());

#[optimize(size)]
pub unsafe extern "C" fn section_clear(s: *mut Section) {
    let clear = Section {
        count: 0,
        owner: 0,
        waiting: 0,
        _rest: [0; 2],
    };
    // SAFETY: the program's own section.
    unsafe { s.write(clear) };
}

pub unsafe extern "C" fn section_try(s: *mut Section) -> c_int {
    // SAFETY: as `section_enter`.
    c_int::from(unsafe { section_take(s, false) })
}

/// Takes `s` for the running thread, or marks it waiting.
///
/// # Safety
/// `s` is the program's own section.
unsafe fn section_take(s: *mut Section, wait: bool) -> bool {
    let me = place() as u32;
    // (a bad address faults here, not with the lock held)
    // SAFETY: the caller's.
    let _ = unsafe { (&raw const (*s).owner).read_volatile() };
    SECTIONS.with(|()| {
        // SAFETY: the program's own section, whose words only the functions
        // here change, one at a time under the lock.
        let s = unsafe { &mut *s };
        let ours = s.owner == 0 || s.owner == me + 1;
        if ours {
            s.owner = me + 1;
            s.count += 1;
            s.waiting &= !(1 << me);
        } else if wait {
            s.waiting |= 1 << me;
            lend((s.owner as usize - 1) % PLACES);
        }
        ours
    })
}

pub unsafe extern "C" fn section_enter(s: *mut Section) {
    // SAFETY: as `section_take`.
    while !unsafe { section_take(s, true) } {
        thread_park(HZ);
    }
}

pub unsafe extern "C" fn section_leave(s: *mut Section) {
    // SAFETY: as `section_take`.
    let _ = unsafe { (&raw const (*s).owner).read_volatile() };
    let who = SECTIONS.with(|()| {
        // SAFETY: as `section_take`.
        let s = unsafe { &mut *s };
        s.count = s.count.saturating_sub(1);
        if s.count > 0 {
            return 0;
        }
        s.owner = 0;
        core::mem::take(&mut s.waiting)
    });
    wake(who as u8);
    give_back();
}
