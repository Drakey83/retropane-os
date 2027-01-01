//! The scheduler (ADR-0010): pure logic, tested on the host.
//!
//! - **256 priorities, CE numbering:** 0 is the highest, applications default
//!   to 251 ([`NORMAL`]). Within a priority, threads take turns (FIFO,
//!   round-robin on quantum expiry), and a thread that wakes doesn't wait
//!   out a busy peer's whole quantum: the **wake slice**
//!   ([`Scheduler::set_wake_slice`], ADR-0010 amendment).
//! - **O(1) with `CLZ`:** a 256-bit ready map plus an 8-bit summary. Bits are
//!   stored highest-priority-first from the top of each word, so finding the
//!   most urgent ready thread is two count-leading-zeros (one instruction
//!   each on ARMv5, which has `CLZ` but no count-trailing-zeros).
//! - **Tickless:** there's no periodic tick. [`Scheduler::next_deadline`]
//!   says when the timer must next fire (the running thread's quantum end or
//!   the earliest sleeper), and the kernel programs a one-shot alarm for it.
//! - **Bounded:** a fixed thread table ([`MAX_THREADS`]); queues are linked
//!   through it, so nothing allocates.
//! - **All zeros when empty:** table slot 0 is a sentinel and real threads and
//!   events start at 1, so a link of 0 means "none" and an empty scheduler is
//!   plain zeroed memory (`.bss`: nothing in the kernel image).
//!
//! The kernel owns the mechanics (stacks, context switch); this crate only
//! decides who runs.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

pub mod kdata;

/// Highest priority.
pub const HIGHEST: u8 = 0;
/// CE's default application priority (`THREAD_PRIORITY_NORMAL`).
pub const NORMAL: u8 = 251;
/// Lowest priority (the idle level).
pub const LOWEST: u8 = 255;
/// Thread table size: every 8-bit thread number but 0 (the sentinel). Raised
/// from 128 (the vote, 2026-10-15, docs/research/process-limit.md): the OS's
/// own processes take a few dozen. 24 bytes a thread.
pub const MAX_THREADS: usize = 255;
/// Whether each thread's time on the CPU is kept ([`Scheduler::ran`]): only
/// in the build that measures it (`RP_SOUND_COST`), a switch pays nothing
/// for it in any other.
pub const RAN: bool = option_env!("RP_SOUND_COST").is_some();
/// The default quantum: 20 ms, in OS-timer ticks (3.25 MHz). Measured on
/// the X51v (`rp-quantum`, ADR-0010 amendment): a program that draws in a
/// loop without blocking gets the CPU back within 25 ms of a busy peer
/// instead of 105, for ~0.5% of a busy pair's work (switches with cache
/// refills, ~100 µs each) against ~0.2% at CE's 100 ms.
pub const DEFAULT_QUANTUM: u32 = 65_000;
/// CE's default quantum, 100 ms (what `CeGetThreadQuantum` reported).
pub const CE_QUANTUM: u32 = 325_000;
/// A thread's burst is counted in units of 64 ticks (~20 µs; 16 bits hold
/// 1.3 s, ten quanta).
const BURST_SHIFT: u32 = 6;
const BURST_UNIT: u32 = 1 << BURST_SHIFT;

/// The wake slice (ADR-0010 amendment): how soon a woken thread of the
/// running thread's priority gets the CPU, at the earliest. 1 ms: a frame
/// tick waits at most that for a busy peer, and a storm of wakes can't
/// hand the CPU over more than ~1,000 times a second.
pub const DEFAULT_WAKE_SLICE: u32 = 3_250;

/// A thread's number (1-based: 0 is the table's sentinel).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(test, derive(Debug))]
pub struct Tid(pub u8);

impl Tid {
    /// A 0-based index, for the kernel's per-thread arrays (contexts,
    /// stacks).
    #[must_use]
    pub const fn index(self) -> usize {
        self.0 as usize - 1
    }
}

/// What a thread is doing.
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub enum State {
    /// Slot unused.
    Free,
    /// Waiting for the CPU.
    Ready,
    /// On the CPU.
    Running,
    /// Waiting for an event (or a sleep deadline).
    Blocked,
    /// Ready to run, but its process is frozen (Game Mode, design B, G2):
    /// off every run queue until [`Scheduler::thaw`]. A thread of a frozen
    /// process that was blocked stays [`Blocked`](Self:Blocked), its wait
    /// and its deadline held; it becomes `Frozen` when the wait ends, so a
    /// wake while frozen is kept, not lost.
    Frozen,
}

/// What [`Scheduler::freeze`] did.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub struct Freeze {
    /// Threads taken off the run queues (the running one included).
    pub parked: u32,
    /// Threads left blocked, their waits and deadlines held.
    pub blocked: u32,
    /// Mutexes a frozen thread owns while a thread of a process that runs
    /// waits for one: the caller decides (that waiter waits for the thaw).
    pub held: u32,
}

/// "No thread / no event": the sentinel slot 0.
const NONE: u8 = 0;

#[derive(Clone, Copy)]
struct Thread {
    state: State,
    /// Effective priority: `base`, or higher while a more urgent thread
    /// waits for a mutex this one owns (priority inheritance).
    priority: u8,
    /// The priority it was given.
    base: u8,
    /// The process slot it belongs to (for the FCSE PID and domains).
    slot: u8,
    /// Ready-queue / wait-queue links.
    next: u8,
    prev: u8,
    /// Sleep-queue link and deadline (when `sleeping`).
    sleep_next: u8,
    sleeping: bool,
    deadline: u32,
    /// Quantum left when it last stopped running.
    quantum: u32,
    /// CPU time used since it last woke, in units of [`BURST_UNIT`] ticks
    /// (rounded up, saturating): when it next wakes, the length of its last
    /// burst of work. 16 bits fill the record's padding, so it costs no RAM.
    burst: u16,
    /// The event it waits on (`NONE` if none), and whether it was signalled
    /// (as opposed to timing out).
    waiting_on: u8,
    signalled: bool,
    /// User address of its TLS slot array (0: none, a kernel thread).
    tls: u32,
}

const EMPTY: Thread = Thread {
    state: State::Free,
    priority: 0,
    base: 0,
    slot: 0,
    next: NONE,
    prev: NONE,
    sleep_next: NONE,
    sleeping: false,
    deadline: 0,
    quantum: 0,
    burst: 0,
    waiting_on: NONE,
    signalled: false,
    tls: 0,
};

/// Wait objects: CE's events (manual or auto reset) and mutexes share one
/// table and one waiter-queue mechanism.
pub const MAX_EVENTS: usize = 64;

/// How far priority inheritance follows a chain of owners waiting on other
/// mutexes (deeper chains are a design smell; this bounds the work).
const MAX_CHAIN: usize = 16;

#[derive(Clone, Copy)]
struct Event {
    used: bool,
    set: bool,
    manual: bool,
    /// A mutex: `owner` holds it `count` times (CE mutexes are recursive).
    mutex: bool,
    owner: u8,
    count: u16,
    /// Waiters, linked through the threads' `next`/`prev` (FIFO).
    head: u8,
    tail: u8,
}

const NO_EVENT: Event = Event {
    used: false,
    set: false,
    manual: false,
    mutex: false,
    owner: NONE,
    count: 0,
    head: NONE,
    tail: NONE,
};

/// An event's index.
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub struct Eid(pub u8);

/// Why a wait ended.
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub enum WaitResult {
    /// The event was signalled.
    Signalled,
    /// The deadline passed first.
    TimedOut,
}

/// Why an operation was refused.
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub enum Error {
    /// The thread or event table is full.
    Full,
    /// No such thread or event (or not in the right state).
    Invalid,
}

/// Is `a` at or after `b` on the wrapping 32-bit timer?
fn reached(a: u32, b: u32) -> bool {
    a.wrapping_sub(b) < u32::MAX / 2
}

/// The scheduler state, laid out as it stands here: what every switch asks
/// comes first, inside the reach of one load (the compiler put the bytes
/// past the tables, two more instructions each time, some 25 times a
/// switch), the big tables after it.
#[repr(C)]
pub struct Scheduler {
    running: u8,
    /// The thread to charge for the CPU time since `charged_from`.
    charged: u8,
    /// Sleepers, sorted by deadline.
    sleepers: u8,
    /// Bit `7 - w` set when word `w` of the map is non-zero.
    summary: u8,
    /// When the running thread's quantum ends.
    quantum_end: u32,
    charged_from: u32,
    /// Quantum in ticks; 0 means [`DEFAULT_QUANTUM`] (keeps `new` all-zero).
    quantum_setting: u32,
    /// Wake slice in ticks; 0 means [`DEFAULT_WAKE_SLICE`], `u32::MAX` off
    /// (CE's behaviour).
    wake_setting: u32,
    cut_burst: u32,
    /// A thread of the running thread's priority woke (and went to the
    /// front of its queue): the running thread's quantum is cut at the next
    /// `schedule`. `cut_burst` is the shortest last burst among them.
    cut: bool,
    /// Ready map: word `p / 32`, bit `31 - p % 32` set when priority `p` has
    /// ready threads (so `CLZ` finds the most urgent).
    map: [u32; 8],
    /// Per priority: FIFO of ready threads.
    head: [u8; 256],
    tail: [u8; 256],
    /// Bit `k` set: event `k + 1` is in use.
    events_used: u64,
    /// The mutexes someone holds, a bit each as `events_used`'s: what a
    /// thread holds is asked before every guarded unit (an app's call).
    owned: u64,
    /// Slot 0 is the sentinel; events are 1..=MAX_EVENTS.
    events: [Event; MAX_EVENTS + 1],
    /// Slot 0 is the sentinel; threads are 1..=MAX_THREADS.
    threads: [Thread; MAX_THREADS + 1],
    /// Frozen process slots: bit `s % 32` of word `s / 32` (all zero:
    /// none, so `new` stays all-zero).
    frozen: [u32; 8],
    /// The threads whose wakes may lie where the scheduler hasn't seen them
    /// ([`Scheduler::set_leaves`]): bit `t % 32` of word `t / 32`.
    leaves: [u32; 8],
    /// Each thread's ticks on the CPU, wrapping ([`RAN`]).
    ran: [u32; if RAN { MAX_THREADS + 1 } else { 0 }],
}

impl Default for Scheduler {
    fn default() -> Self {
        Self::new()
    }
}

impl Scheduler {
    /// An empty scheduler (no threads; the caller creates the idle thread).
    #[must_use]
    pub const fn new() -> Self {
        Self {
            threads: [EMPTY; MAX_THREADS + 1],
            map: [0; 8],
            summary: 0,
            head: [NONE; 256],
            tail: [NONE; 256],
            sleepers: NONE,
            events: [NO_EVENT; MAX_EVENTS + 1],
            events_used: 0,
            owned: 0,
            running: NONE,
            quantum_end: 0,
            quantum_setting: 0,
            charged: NONE,
            charged_from: 0,
            cut: false,
            cut_burst: 0,
            wake_setting: 0,
            frozen: [0; 8],
            leaves: [0; 8],
            ran: [0; if RAN { MAX_THREADS + 1 } else { 0 }],
        }
    }

    fn quantum(&self) -> u32 {
        if self.quantum_setting == 0 {
            DEFAULT_QUANTUM
        } else {
            self.quantum_setting
        }
    }

    /// Sets the quantum for threads that start running from now on.
    pub fn set_quantum(&mut self, ticks: u32) {
        self.quantum_setting = ticks.max(1);
    }

    fn wake_slice(&self) -> Option<u32> {
        match self.wake_setting {
            0 => Some(DEFAULT_WAKE_SLICE),
            u32::MAX => None,
            s => Some(s),
        }
    }

    /// Sets the wake slice (`None`: off, CE's plain round-robin). A thread
    /// that wakes while a thread of its own priority runs goes to the front
    /// of its queue, and the running thread's quantum ends `slice` ticks
    /// later, or once it has used as much of its quantum as the woken
    /// thread's last burst of work, whichever is later. So a touch or a
    /// frame tick reaches its thread within about a slice instead of up to a
    /// whole quantum, and a thread that sleeps often can't take more than
    /// an equal share from a busy one. A woken thread whose last burst was
    /// a whole quantum or more queues at the back as in CE.
    pub fn set_wake_slice(&mut self, slice: Option<u32>) {
        self.wake_setting = slice.map_or(u32::MAX, |s| s.clamp(1, u32::MAX - 1));
    }

    /// Creates a ready thread in process `slot` at `priority`.
    #[inline(never)]
    pub fn create(&mut self, slot: u8, priority: u8) -> Result<Tid, Error> {
        let i = 1 + self.threads[1..]
            .iter()
            .position(|t| t.state == State::Free)
            .ok_or(Error::Full)?;
        let quantum = self.quantum();
        self.threads[i] = Thread {
            priority,
            base: priority,
            slot,
            quantum,
            ..EMPTY
        };
        if self.is_frozen(slot) {
            self.threads[i].state = State::Frozen;
        } else {
            self.make_ready(i as u8);
        }
        Ok(Tid(i as u8))
    }

    /// Removes a thread (it exited). If it was running, nothing runs until
    /// the next [`schedule`](Self:schedule).
    #[inline(never)]
    pub fn exit(&mut self, t: Tid) -> Result<(), Error> {
        let i = self.valid(t)?;
        match self.threads[usize::from(i)].state {
            State::Ready => self.unlink_ready(i),
            State::Blocked => self.cancel_wait(i),
            State::Running => self.running = NONE,
            State::Frozen | State::Free => {}
        }
        if self.charged == i {
            self.charged = NONE;
        }
        // Mutexes it still holds pass to their next waiter (CE: abandoned).
        let mut used = self.events_used;
        while used != 0 {
            let m = used.trailing_zeros() as usize + 1;
            used &= used - 1;
            if self.events[m].mutex && self.events[m].owner == i {
                self.events[m].count = 0;
                self.set_owner(m as u8, NONE);
                self.hand_over(m as u8);
            }
        }
        self.threads[usize::from(i)] = EMPTY;
        self.set_leaves(Tid(i), false);
        Ok(())
    }

    fn valid(&self, t: Tid) -> Result<u8, Error> {
        match self.threads.get(usize::from(t.0)) {
            Some(th) if t.0 != NONE && th.state != State::Free => Ok(t.0),
            _ => Err(Error::Invalid),
        }
    }

    /// The thread on the CPU.
    #[must_use]
    pub fn running(&self) -> Option<Tid> {
        (self.running != NONE).then_some(Tid(self.running))
    }

    /// A thread's state.
    #[must_use]
    pub fn state(&self, t: Tid) -> State {
        self.threads
            .get(usize::from(t.0))
            .map_or(State::Free, |th| th.state)
    }

    /// Each thread's ticks on the CPU so far, by its number, wrapping; what
    /// it slept in place and the interrupts it met are in it. Empty but in
    /// the build that measures ([`RAN`]).
    #[must_use]
    pub fn ran(&self) -> &[u32] {
        &self.ran
    }

    /// A thread's process slot.
    #[must_use]
    pub fn slot(&self, t: Tid) -> u8 {
        self.threads[usize::from(t.0)].slot
    }

    /// A thread's priority.
    #[must_use]
    pub fn priority(&self, t: Tid) -> u8 {
        self.threads[usize::from(t.0)].priority
    }

    /// Records the user address of a thread's TLS slot array (see
    /// [`kdata::tls_at`]), which [`view`](Self:view) reports.
    pub fn set_tls(&mut self, t: Tid, tls: u32) -> Result<(), Error> {
        let i = self.valid(t)?;
        self.threads[usize::from(i)].tls = tls;
        Ok(())
    }

    /// What the KData page must say while `t` runs (ADR-0010 rule 8): its
    /// TLS array, its ID (the thread number, never 0) and its process's
    /// (the process slot).
    #[must_use]
    pub fn view(&self, t: Tid) -> kdata::ThreadView {
        let th = &self.threads[usize::from(t.0)];
        kdata::ThreadView {
            tls: th.tls,
            thread_id: u32::from(t.0),
            process_id: u32::from(th.slot),
        }
    }

    // ---- the ready queues -------------------------------------------------

    /// Queues ready thread `i` between `prev` and `next` (neighbours in
    /// its priority's queue, or `NONE` at either end). The one place that
    /// links a ready thread in: back, front and behind a peer share it.
    #[inline(never)]
    fn link(&mut self, i: u8, prev: u8, next: u8) {
        let p = usize::from(self.threads[usize::from(i)].priority);
        let th = &mut self.threads[usize::from(i)];
        th.state = State::Ready;
        th.prev = prev;
        th.next = next;
        if prev == NONE {
            self.head[p] = i;
        } else {
            self.threads[usize::from(prev)].next = i;
        }
        if next == NONE {
            self.tail[p] = i;
        } else {
            self.threads[usize::from(next)].prev = i;
        }
        self.map[p / 32] |= 1 << (31 - p % 32);
        self.summary |= 1 << (7 - p / 32);
    }

    fn make_ready(&mut self, i: u8) {
        let p = usize::from(self.threads[usize::from(i)].priority);
        self.link(i, self.tail[p], NONE);
    }

    fn make_ready_front(&mut self, i: u8) {
        let p = usize::from(self.threads[usize::from(i)].priority);
        self.link(i, NONE, self.head[p]);
    }

    fn unlink_ready(&mut self, i: u8) {
        let p = usize::from(self.threads[usize::from(i)].priority);
        let (n, pr) = {
            let th = &self.threads[usize::from(i)];
            (th.next, th.prev)
        };
        if pr == NONE {
            self.head[p] = n;
        } else {
            self.threads[usize::from(pr)].next = n;
        }
        if n == NONE {
            self.tail[p] = pr;
        } else {
            self.threads[usize::from(n)].prev = pr;
        }
        if self.head[p] == NONE {
            self.map[p / 32] &= !(1 << (31 - p % 32));
            if self.map[p / 32] == 0 {
                self.summary &= !(1 << (7 - p / 32));
            }
        }
    }

    /// The most urgent ready priority: two `CLZ`s.
    fn best_ready(&self) -> Option<u8> {
        if self.summary == 0 {
            return None;
        }
        let w = self.summary.leading_zeros() as usize;
        let b = self.map[w].leading_zeros() as usize;
        Some((w * 32 + b) as u8)
    }

    /// Decides who runs now (at `now`, OS-timer ticks): the running thread
    /// keeps the CPU unless a more urgent thread is ready, or its quantum
    /// is over and a thread of the same priority is waiting. Returns the
    /// thread to run (`None`: nothing is ready; idle).
    #[inline(never)]
    pub fn schedule(&mut self, now: u32) -> Option<Tid> {
        // Charge the CPU time since the last call to whoever had it (it may
        // have blocked since), before sleepers wake and read their bursts.
        if self.charged != NONE {
            let th = &mut self.threads[usize::from(self.charged)];
            // (a switch's time may be a little behind the timer's, which
            // some callers give: nothing then, not a whole wrap)
            let ran = now.wrapping_sub(self.charged_from);
            let ran = if ran.wrapping_neg() <= DEFAULT_QUANTUM {
                0
            } else {
                ran
            };
            if let Some(r) = self.ran.get_mut(usize::from(self.charged)) {
                *r = r.wrapping_add(ran);
            }
            let units = ran.div_ceil(BURST_UNIT);
            th.burst = th
                .burst
                .saturating_add(u16::try_from(units).unwrap_or(u16::MAX));
        }
        self.charged_from = now;
        self.expire_sleepers(now);
        let cur = self.running;
        if core::mem::take(&mut self.cut) && cur != NONE {
            self.cut_quantum(now);
        }
        let best = self.best_ready();
        if cur != NONE {
            let cp = self.threads[usize::from(cur)].priority;
            let expired = reached(now, self.quantum_end);
            let keep = match best {
                None => true,
                Some(bp) => bp > cp || (bp == cp && !expired),
            };
            if keep {
                if expired {
                    self.quantum_end = now.wrapping_add(self.quantum());
                }
                self.charged = cur;
                return Some(Tid(cur));
            }
            // Quantum over: back of its queue with a fresh quantum. Preempted
            // by a more urgent thread: *front* of its queue with what was
            // left, so it resumes before its peers (CE/NT semantics).
            // Tickless, a thread alone at its priority runs on past its
            // quantum's end (nothing needs the timer); preempted then, it
            // has used its whole quantum, so with the wake slice it keeps
            // its place with nothing left: a peer that wakes next goes
            // first (measured on the device: a fresh quantum here made the
            // UI wait one burst behind it, touch 10 ms instead of 5).
            let p = usize::from(cp);
            if expired && (self.head[p] != NONE || self.wake_slice().is_none()) {
                self.threads[usize::from(cur)].quantum = self.quantum();
                self.make_ready(cur);
            } else if expired {
                self.threads[usize::from(cur)].quantum = 0;
                self.make_ready_front(cur);
            } else {
                self.threads[usize::from(cur)].quantum = self.quantum_end.wrapping_sub(now);
                self.make_ready_front(cur);
            }
        }
        let p = usize::from(self.best_ready()?);
        let next = self.head[p];
        self.unlink_ready(next);
        let fresh = self.quantum();
        let th = &mut self.threads[usize::from(next)];
        th.state = State::Running;
        self.quantum_end = now.wrapping_add(th.quantum);
        th.quantum = fresh;
        self.running = next;
        self.charged = next;
        Some(Tid(next))
    }

    /// Whether the running thread plainly keeps the CPU after it woke
    /// another, so no [`schedule`](Self::schedule) is needed: the woken one
    /// is no more urgent and the quantum, cut for it as `schedule` would,
    /// isn't over. Half of an old program's switch is this question (its
    /// `SetEvent`), and `schedule` answered it with 120 instructions. The
    /// time used is charged at the next `schedule`, and a sleeper that is
    /// due comes by the alarm's own interrupt.
    pub fn keeps(&mut self, now: u32) -> bool {
        let cur = self.running;
        if cur == NONE {
            return false;
        }
        let cp = self.threads[usize::from(cur)].priority;
        if self.best_ready().is_some_and(|bp| bp < cp) {
            return false;
        }
        if core::mem::take(&mut self.cut) {
            self.cut_quantum(now);
        }
        !reached(now, self.quantum_end)
    }

    /// A peer of the running thread woke: its quantum ends a wake slice from
    /// `now`, or once it has used `cut_burst` of it, whichever is later
    /// (never later than it would have).
    fn cut_quantum(&mut self, now: u32) {
        let Some(slice) = self.wake_slice() else {
            return;
        };
        let start = self.quantum_end.wrapping_sub(self.quantum());
        let soonest = now.wrapping_add(slice);
        let fair = start.wrapping_add(self.cut_burst);
        let at = if reached(soonest, fair) {
            soonest
        } else {
            fair
        };
        if reached(self.quantum_end, at) {
            self.quantum_end = at;
        }
    }

    /// A blocked thread becomes ready (signalled, handed a mutex, or its
    /// time came). With a wake slice, a thread whose last burst was shorter
    /// than a quantum doesn't wait for the peer that holds its priority's
    /// turn (see [`set_wake_slice`](Self:set_wake_slice)):
    ///
    /// - that peer is running: the woken thread goes to the front of the
    ///   queue and the peer's quantum is cut at the next `schedule`;
    /// - a more urgent thread is running (the driver thread that woke it,
    ///   say) and the peer waits at the head of the queue, preempted: the
    ///   woken thread goes ahead of it if the peer has used as much of its
    ///   quantum as the woken thread's last burst, else right behind it,
    ///   with what the peer has left cut the same way.
    ///
    /// Otherwise CE's order: the back of its queue.
    #[inline(never)]
    fn wake(&mut self, i: u8) {
        if self.is_frozen(self.threads[usize::from(i)].slot) {
            // Kept for the thaw, its burst with it, so the wake slice
            // treats it then as the thread it was.
            self.threads[usize::from(i)].state = State::Frozen;
            return;
        }
        let burst =
            u32::from(core::mem::take(&mut self.threads[usize::from(i)].burst)) << BURST_SHIFT;
        let p = self.threads[usize::from(i)].priority;
        let cur = self.running;
        let Some(slice) = self
            .wake_slice()
            .filter(|_| burst < self.quantum() && cur != NONE)
        else {
            self.make_ready(i);
            return;
        };
        let cp = self.threads[usize::from(cur)].priority;
        let h = self.head[usize::from(p)];
        if cp == p {
            self.make_ready_front(i);
            if !self.cut || burst < self.cut_burst {
                self.cut_burst = burst;
            }
            self.cut = true;
        } else if cp < p && h != NONE {
            let left = self.threads[usize::from(h)].quantum;
            let used = self.quantum().saturating_sub(left);
            if used >= burst {
                self.make_ready_front(i);
            } else {
                let fair = (burst - used).max(slice);
                self.threads[usize::from(h)].quantum = left.min(fair);
                self.link(i, h, self.threads[usize::from(h)].next);
            }
        } else {
            self.make_ready(i);
        }
    }

    /// Whether any thread is waiting for the CPU (the idle loop sleeps only
    /// if not).
    #[must_use]
    pub fn has_ready(&self) -> bool {
        self.summary != 0
    }

    /// The most urgent ready priority, if any (CE numbering: lower is more
    /// urgent). The shell's nap (R779 M2) asks whether a thread more urgent
    /// than the idle thread is ready before it gives up the CPU: the idle
    /// thread is always ready while another runs, so
    /// [`has_ready`](Self:has_ready) can't say.
    #[must_use]
    pub fn best_ready_priority(&self) -> Option<u8> {
        self.best_ready()
    }

    /// Gives up the rest of the quantum: the next [`schedule`](Self:schedule)
    /// runs another thread of the same priority, if any.
    pub fn yield_now(&mut self, now: u32) {
        self.quantum_end = now;
    }

    /// Thread `t` may wake others by a word it leaves, taken up at its next
    /// way into the kernel, or no more. While it runs the timer fires a wake
    /// slice after the last scheduling point, so whom it woke waits no longer
    /// than a wake the scheduler sees makes it wait.
    pub fn set_leaves(&mut self, t: Tid, on: bool) {
        let (w, bit) = (&mut self.leaves[usize::from(t.0 / 32)], 1 << (t.0 % 32));
        if on {
            *w |= bit;
        } else {
            *w &= !bit;
        }
    }

    /// Whether the running thread leaves its wakes and has run a wake slice
    /// since the last [`schedule`](Self::schedule): with none left by now it
    /// is one that works on, and the timer isn't worth its while.
    #[must_use]
    pub fn left_none(&self, now: u32) -> bool {
        self.running != NONE && self.leaving(self.running) && reached(now, self.left_by())
    }

    /// Whether thread `t` leaves its wakes.
    fn leaving(&self, t: u8) -> bool {
        self.leaves[usize::from(t / 32)] & 1 << (t % 32) != 0
    }

    /// When a wake the running thread left is taken up at the latest.
    fn left_by(&self) -> u32 {
        self.charged_from
            .wrapping_add(self.wake_slice().unwrap_or(DEFAULT_WAKE_SLICE))
    }

    /// When the timer must next fire: the running thread's quantum end (only
    /// if another thread of its priority could take over), a wake slice for
    /// one that leaves its wakes, or the earliest sleeper. `None`: nothing
    /// time-based is pending; sleep until an interrupt.
    #[must_use]
    pub fn next_deadline(&self) -> Option<u32> {
        let quantum = (self.running != NONE)
            .then(|| {
                let th = &self.threads[usize::from(self.running)];
                if self.head[usize::from(th.priority)] != NONE {
                    Some(self.quantum_end)
                } else {
                    self.leaving(self.running).then(|| self.left_by())
                }
            })
            .flatten();
        let sleeper =
            (self.sleepers != NONE).then(|| self.threads[usize::from(self.sleepers)].deadline);
        match (quantum, sleeper) {
            (Some(a), Some(b)) => Some(if reached(b, a) { a } else { b }),
            (a, b) => a.or(b),
        }
    }

    /// Changes a thread's priority (re-queued if ready). An inherited
    /// priority stays in force until the mutex is released.
    #[inline(never)]
    pub fn set_priority(&mut self, t: Tid, priority: u8) -> Result<(), Error> {
        let i = self.valid(t)?;
        self.threads[usize::from(i)].base = priority;
        self.update_priority(i);
        Ok(())
    }

    /// A thread's own priority, before inheritance.
    #[must_use]
    pub fn base_priority(&self, t: Tid) -> u8 {
        self.threads[usize::from(t.0)].base
    }

    // ---- priority inheritance ---------------------------------------------

    /// `i`'s priority as it should be: its own, or that of the most urgent
    /// thread waiting for a mutex it owns.
    #[inline(never)]
    fn inherited(&self, i: u8) -> u8 {
        let mut p = self.threads[usize::from(i)].base;
        let mut used = self.events_used;
        while used != 0 {
            let m = used.trailing_zeros() as usize + 1;
            used &= used - 1;
            let ev = &self.events[m];
            if ev.mutex && ev.owner == i {
                let mut w = ev.head;
                while w != NONE {
                    p = p.min(self.threads[usize::from(w)].priority);
                    w = self.threads[usize::from(w)].next;
                }
            }
        }
        p
    }

    fn set_effective(&mut self, i: u8, p: u8) {
        let ready = self.threads[usize::from(i)].state == State::Ready;
        if ready {
            self.unlink_ready(i);
        }
        self.threads[usize::from(i)].priority = p;
        if ready {
            self.make_ready(i);
        }
    }

    /// Recomputes `i`'s priority and, if it changed while `i` itself waits
    /// for a mutex, that mutex's owner's (and so on up the chain).
    #[inline(never)]
    fn update_priority(&mut self, mut i: u8) {
        for _ in 0..MAX_CHAIN {
            let p = self.inherited(i);
            if p == self.threads[usize::from(i)].priority {
                return;
            }
            self.set_effective(i, p);
            let w = usize::from(self.threads[usize::from(i)].waiting_on);
            if w == usize::from(NONE) || !self.events[w].mutex || self.events[w].owner == NONE {
                return;
            }
            i = self.events[w].owner;
        }
    }

    /// The most urgent waiter of wait object `m` (the first of equals); a
    /// waiter whose process is frozen only when no other waits, so a frozen
    /// program never holds up one that runs.
    fn best_waiter(&self, m: u8) -> u8 {
        let mut best = NONE;
        let mut best_frozen = true;
        let mut w = self.events[usize::from(m)].head;
        while w != NONE {
            let th = &self.threads[usize::from(w)];
            let frozen = self.is_frozen(th.slot);
            if best == NONE
                || (best_frozen && !frozen)
                || (frozen == best_frozen && th.priority < self.threads[usize::from(best)].priority)
            {
                best = w;
                best_frozen = frozen;
            }
            w = self.threads[usize::from(w)].next;
        }
        best
    }

    /// A free mutex goes to its most urgent waiter, if any.
    #[inline(never)]
    fn hand_over(&mut self, m: u8) {
        let w = self.best_waiter(m);
        if w == NONE {
            return;
        }
        self.unlink_waiter(w);
        self.remove_sleeper(w);
        self.threads[usize::from(w)].signalled = true;
        self.set_owner(m, w);
        self.events[usize::from(m)].count = 1;
        self.wake(w);
        // Its remaining waiters now push on the new owner.
        self.update_priority(w);
    }

    // ---- sleeping and waiting --------------------------------------------

    fn insert_sleeper(&mut self, i: u8, deadline: u32) {
        let th = &mut self.threads[usize::from(i)];
        th.deadline = deadline;
        th.sleeping = true;
        let mut prev = NONE;
        let mut cur = self.sleepers;
        while cur != NONE && reached(deadline, self.threads[usize::from(cur)].deadline) {
            prev = cur;
            cur = self.threads[usize::from(cur)].sleep_next;
        }
        self.threads[usize::from(i)].sleep_next = cur;
        if prev == NONE {
            self.sleepers = i;
        } else {
            self.threads[usize::from(prev)].sleep_next = i;
        }
    }

    fn remove_sleeper(&mut self, i: u8) {
        if !self.threads[usize::from(i)].sleeping {
            return;
        }
        let mut prev = NONE;
        let mut cur = self.sleepers;
        while cur != NONE && cur != i {
            prev = cur;
            cur = self.threads[usize::from(cur)].sleep_next;
        }
        if cur == i {
            let n = self.threads[usize::from(i)].sleep_next;
            if prev == NONE {
                self.sleepers = n;
            } else {
                self.threads[usize::from(prev)].sleep_next = n;
            }
        }
        self.threads[usize::from(i)].sleeping = false;
    }

    fn expire_sleepers(&mut self, now: u32) {
        while self.sleepers != NONE {
            let i = self.sleepers;
            if !reached(now, self.threads[usize::from(i)].deadline) {
                break;
            }
            self.sleepers = self.threads[usize::from(i)].sleep_next;
            self.threads[usize::from(i)].sleeping = false;
            // A timed wait that timed out leaves its event's queue (and stops
            // lending its priority to a mutex owner).
            if self.threads[usize::from(i)].waiting_on != NONE {
                let owner = self.mutex_owner(self.threads[usize::from(i)].waiting_on);
                self.unlink_waiter(i);
                if owner != NONE {
                    self.update_priority(owner);
                }
            }
            self.threads[usize::from(i)].signalled = false;
            self.wake(i);
        }
    }

    /// Takes the running thread off the CPU until `deadline`.
    #[inline(never)]
    pub fn sleep_until(&mut self, deadline: u32) -> Result<(), Error> {
        let i = self.block_running()?;
        self.insert_sleeper(i, deadline);
        Ok(())
    }

    fn block_running(&mut self) -> Result<u8, Error> {
        let i = self.running;
        if i == NONE {
            return Err(Error::Invalid);
        }
        let fresh = self.quantum();
        let th = &mut self.threads[usize::from(i)];
        th.state = State::Blocked;
        th.quantum = fresh; // a full quantum when it next runs
        self.running = NONE;
        Ok(i)
    }

    /// Creates an event (manual reset: stays set until reset; auto reset:
    /// releases one waiter and clears).
    #[inline(never)]
    pub fn create_event(&mut self, manual: bool, set: bool) -> Result<Eid, Error> {
        let i = self.free_event().ok_or(Error::Full)?;
        // Field by field: a whole-struct store got unrolled into over 1 KiB
        // (as did an iterator search before it).
        let ev = &mut self.events[i];
        ev.used = true;
        ev.set = set;
        ev.manual = manual;
        ev.mutex = false;
        ev.owner = NONE;
        ev.count = 0;
        ev.head = NONE;
        ev.tail = NONE;
        Ok(Eid(i as u8))
    }

    /// A free event slot in O(1): bit `k` of `events_used` is event `k + 1`
    /// (a 64-step search loop got unrolled into 1 KiB).
    fn free_event(&mut self) -> Option<usize> {
        let k = (!self.events_used).trailing_zeros() as usize;
        if k >= MAX_EVENTS {
            return None;
        }
        self.events_used |= 1 << k;
        Some(k + 1)
    }

    fn event(&mut self, e: Eid) -> Result<&mut Event, Error> {
        match self.events.get_mut(usize::from(e.0)) {
            Some(ev) if e.0 != NONE && ev.used => Ok(ev),
            _ => Err(Error::Invalid),
        }
    }

    /// Mutex `m` is `who`'s (`NONE`: free): the one place an owner changes,
    /// so [`owned`](Self:owned) always says the same.
    fn set_owner(&mut self, m: u8, who: u8) {
        self.events[usize::from(m)].owner = who;
        let bit = 1u64 << (m - 1);
        if who == NONE {
            self.owned &= !bit;
        } else {
            self.owned |= bit;
        }
    }

    /// The owner of wait object `m` if it's an owned mutex, else `NONE`.
    fn mutex_owner(&self, m: u8) -> u8 {
        let ev = &self.events[usize::from(m)];
        if ev.mutex { ev.owner } else { NONE }
    }

    /// Creates a mutex, owned by the running thread if `owned`.
    #[inline(never)]
    pub fn create_mutex(&mut self, owned: bool) -> Result<Eid, Error> {
        let e = self.create_event(false, false)?;
        let owner = if owned { self.running } else { NONE };
        let ev = &mut self.events[usize::from(e.0)];
        ev.mutex = true;
        ev.count = u16::from(owner != NONE);
        self.set_owner(e.0, owner);
        Ok(e)
    }

    /// The running thread releases mutex `e` once (it must own it). When the
    /// last hold is released the mutex passes to its most urgent waiter, and
    /// any priority the releaser inherited through it is given back. Returns
    /// whether a waiter became ready (the caller should reschedule).
    #[inline(never)]
    pub fn release_mutex(&mut self, e: Eid) -> Result<bool, Error> {
        let me = self.running;
        let ev = self.event(e)?;
        if !ev.mutex || me == NONE || ev.owner != me {
            return Err(Error::Invalid);
        }
        ev.count -= 1;
        if ev.count > 0 {
            return Ok(false);
        }
        self.set_owner(e.0, NONE);
        let woke = self.events[usize::from(e.0)].head != NONE;
        self.hand_over(e.0);
        // Letting go can only lower it, to its own at the lowest: a thread
        // nobody raised (nearly every release) has nothing to work out, and
        // the walk of all events took 460 instructions each time.
        let th = &self.threads[usize::from(me)];
        if th.priority != th.base {
            self.update_priority(me);
        }
        debug_assert_eq!(self.threads[usize::from(me)].priority, self.inherited(me));
        Ok(woke)
    }

    /// The mutexes the running thread holds, a bit each ([`let_go`]'s
    /// mark, taken before a unit of work that may end by a fault).
    ///
    /// [`let_go`]: Self:let_go
    #[must_use]
    pub fn holds(&self) -> u64 {
        let mut mine = 0;
        if self.running == NONE {
            return mine;
        }
        let mut used = self.owned;
        while used != 0 {
            let bit = used.isolate_lowest_one();
            used ^= bit;
            let ev = &self.events[bit.trailing_zeros() as usize + 1];
            if ev.owner == self.running {
                mine |= bit;
            }
        }
        mine
    }

    /// The running thread's unit of work ended by a fault (R847): every
    /// mutex it took since `before` ([`holds`](Self:holds)) passes to its
    /// next waiter, however often it was taken, and the priority inherited
    /// through it is given back, as [`release_mutex`](Self:release_mutex)
    /// does. Returns whether a waiter became ready.
    #[inline(never)]
    pub fn let_go(&mut self, before: u64) -> bool {
        let mut since = self.holds() & !before;
        let mut woke = false;
        while since != 0 {
            let e = since.trailing_zeros() as u8 + 1;
            since &= since - 1;
            self.events[usize::from(e)].count = 1;
            woke |= self.release_mutex(Eid(e)).unwrap_or(false);
        }
        woke
    }

    /// The thread that owns mutex `e` (`None` if free or not a mutex).
    #[must_use]
    pub fn mutex_owner_of(&self, e: Eid) -> Option<Tid> {
        let o = self.mutex_owner(e.0);
        (o != NONE).then_some(Tid(o))
    }

    /// The running thread waits for `e`, until `deadline` if given. Returns
    /// `Some(Signalled)` at once if the event is already set (consuming it if
    /// auto reset), `None` if the thread now blocks (the caller schedules;
    /// [`wait_result`](Self:wait_result) says how it ended).
    #[inline(never)]
    pub fn wait(&mut self, e: Eid, deadline: Option<u32>) -> Result<Option<WaitResult>, Error> {
        let me = self.running;
        let ev = self.event(e)?;
        if ev.mutex {
            // A mutex is "set" when free, or already ours (recursion).
            if ev.owner == NONE && me != NONE {
                ev.count = 1;
                self.set_owner(e.0, me);
                return Ok(Some(WaitResult::Signalled));
            }
            if ev.owner == me && me != NONE {
                ev.count = ev.count.checked_add(1).ok_or(Error::Full)?;
                return Ok(Some(WaitResult::Signalled));
            }
        } else if ev.set {
            if !ev.manual {
                ev.set = false;
            }
            return Ok(Some(WaitResult::Signalled));
        }
        let i = self.block_running()?;
        let th = &mut self.threads[usize::from(i)];
        th.waiting_on = e.0;
        th.signalled = false;
        th.next = NONE;
        // Append to the event's FIFO.
        let tail = self.events[usize::from(e.0)].tail;
        self.threads[usize::from(i)].prev = tail;
        if tail == NONE {
            self.events[usize::from(e.0)].head = i;
        } else {
            self.threads[usize::from(tail)].next = i;
        }
        self.events[usize::from(e.0)].tail = i;
        if let Some(d) = deadline {
            self.insert_sleeper(i, d);
        }
        // Priority inheritance: the owner runs at least as urgently as its
        // most urgent waiter, so a middle-priority thread can't starve it.
        let owner = self.mutex_owner(e.0);
        if owner != NONE {
            self.update_priority(owner);
        }
        Ok(None)
    }

    /// How the last wait of `t` ended (after it runs again).
    #[must_use]
    pub fn wait_result(&self, t: Tid) -> WaitResult {
        if self.threads[usize::from(t.0)].signalled {
            WaitResult::Signalled
        } else {
            WaitResult::TimedOut
        }
    }

    fn unlink_waiter(&mut self, i: u8) {
        let e = usize::from(self.threads[usize::from(i)].waiting_on);
        let (n, p) = {
            let th = &self.threads[usize::from(i)];
            (th.next, th.prev)
        };
        if p == NONE {
            self.events[e].head = n;
        } else {
            self.threads[usize::from(p)].next = n;
        }
        if n == NONE {
            self.events[e].tail = p;
        } else {
            self.threads[usize::from(n)].prev = p;
        }
        self.threads[usize::from(i)].waiting_on = NONE;
    }

    fn cancel_wait(&mut self, i: u8) {
        let w = self.threads[usize::from(i)].waiting_on;
        if w != NONE {
            let owner = self.mutex_owner(w);
            self.unlink_waiter(i);
            if owner != NONE {
                self.update_priority(owner);
            }
        }
        self.remove_sleeper(i);
    }

    fn release(&mut self, i: u8) {
        self.unlink_waiter(i);
        self.remove_sleeper(i);
        self.threads[usize::from(i)].signalled = true;
        self.wake(i);
    }

    /// Sets `e`: a manual-reset event releases every waiter and stays set; an
    /// auto-reset event releases one waiter (or stays set until one comes).
    /// Returns how many threads became ready. Safe from interrupt context's
    /// deferred work (ADR-0007: interrupt lines signal events).
    #[inline(never)]
    pub fn set_event(&mut self, e: Eid) -> Result<usize, Error> {
        let ev = self.event(e)?;
        if ev.mutex {
            return Err(Error::Invalid);
        }
        let manual = ev.manual;
        let mut woken = 0;
        loop {
            let mut head = self.events[usize::from(e.0)].head;
            if head == NONE {
                break;
            }
            if !manual {
                // One waiter takes the signal: a running process's first,
                // so a frozen one never holds up one that runs (it keeps
                // its place for the next signal).
                let mut w = head;
                while w != NONE && self.is_frozen(self.threads[usize::from(w)].slot) {
                    w = self.threads[usize::from(w)].next;
                }
                if w != NONE {
                    head = w;
                }
            }
            self.release(head);
            woken += 1;
            if !manual {
                return Ok(woken);
            }
        }
        self.events[usize::from(e.0)].set = true;
        Ok(woken)
    }

    // ---- Game Mode: frozen processes (design B, G2) ------------------------

    /// Is process `slot` frozen?
    #[must_use]
    pub fn is_frozen(&self, slot: u8) -> bool {
        self.frozen[usize::from(slot / 32)] & (1 << (slot % 32)) != 0
    }

    /// Freezes process `slot`: none of its threads runs until
    /// [`thaw`](Self:thaw). Its ready threads (and the running one, if it
    /// is the process's) leave the run queues; its blocked threads keep
    /// their waits and deadlines, and one whose wait ends while frozen is
    /// kept [`State::Frozen`] for the thaw. One pass over the table; a
    /// second freeze of the same slot changes nothing. CE suspends one
    /// thread at a time by a count (racy with waits); Linux's cgroup
    /// freezer and Android's stop a whole group: this is the group, at the
    /// scheduler, with no signal to deliver and nothing to retry.
    #[inline(never)]
    pub fn freeze(&mut self, slot: u8, now: u32) -> Freeze {
        let mut f = Freeze::default();
        if self.is_frozen(slot) {
            return f;
        }
        self.frozen[usize::from(slot / 32)] |= 1 << (slot % 32);
        for i in 1..=MAX_THREADS as u8 {
            let th = self.threads[usize::from(i)];
            if th.state == State::Free || th.slot != slot {
                continue;
            }
            match th.state {
                State::Ready => {
                    self.unlink_ready(i);
                    self.threads[usize::from(i)].state = State::Frozen;
                    f.parked += 1;
                }
                State::Running => {
                    // Off the CPU with what is left of its quantum, as a
                    // preempted thread keeps it.
                    let left = self.quantum_end.wrapping_sub(now);
                    let t = &mut self.threads[usize::from(i)];
                    t.state = State::Frozen;
                    t.quantum = if reached(self.quantum_end, now) {
                        left
                    } else {
                        0
                    };
                    self.running = NONE;
                    f.parked += 1;
                }
                State::Blocked => f.blocked += 1,
                State::Frozen | State::Free => {}
            }
        }
        let mut used = self.events_used;
        while used != 0 {
            let m = used.trailing_zeros() as usize + 1;
            used &= used - 1;
            let ev = self.events[m];
            if !ev.mutex || ev.owner == NONE || self.threads[usize::from(ev.owner)].slot != slot {
                continue;
            }
            let mut w = ev.head;
            while w != NONE {
                if !self.is_frozen(self.threads[usize::from(w)].slot) {
                    f.held += 1;
                    break;
                }
                w = self.threads[usize::from(w)].next;
            }
        }
        f
    }

    /// Thaws process `slot`: every thread kept [`State::Frozen`] is ready
    /// again, at the back of its priority's queue in thread order (CE's
    /// place for a thread that becomes ready); blocked ones go on waiting.
    /// Returns how many became ready.
    #[inline(never)]
    pub fn thaw(&mut self, slot: u8) -> u32 {
        if !self.is_frozen(slot) {
            return 0;
        }
        self.frozen[usize::from(slot / 32)] &= !(1 << (slot % 32));
        let mut n = 0;
        for i in 1..=MAX_THREADS as u8 {
            let th = &self.threads[usize::from(i)];
            if th.state == State::Frozen && th.slot == slot {
                self.make_ready(i);
                n += 1;
            }
        }
        n
    }

    /// Clears `e`.
    #[inline(never)]
    pub fn reset_event(&mut self, e: Eid) -> Result<(), Error> {
        let ev = self.event(e)?;
        if ev.mutex {
            return Err(Error::Invalid);
        }
        ev.set = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
