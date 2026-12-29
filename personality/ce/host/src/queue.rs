//! A thread's messages, beside the thread (ADR-0043 rule 7).
//!
//! Rule 0. Windows CE keeps them in a server process: a game that looks for
//! one between two frames pays a call into the kernel and a change of
//! process to hear there is none. Here looking is a few comparisons in the
//! program's own memory. What a program can see is kept: posted, then input,
//! quit, paint and timers, in that order (Microsoft, "Receiving and
//! Dispatching Messages"; sent ones are the caller's to serve first). Paint
//! and timer messages are never stored, only made when nothing else waits,
//! so neither can fill the queue.

use alloc::vec::Vec;

/// Posted messages that may wait.
pub const POSTED: usize = 64;
/// Input that may wait.
pub const INPUT: usize = 32;
/// Timers a thread may have.
pub const TIMERS: usize = 16;

/// A window is to be painted.
pub const WM_PAINT: u32 = 0x000F;
/// The program is to end.
pub const WM_QUIT: u32 = 0x0012;
/// A timer is due.
pub const WM_TIMER: u32 = 0x0113;
/// The stylus moved.
pub const WM_MOUSEMOVE: u32 = 0x0200;

/// The shortest timer, ms.
const SHORTEST: u32 = 10;
const LONGEST: u32 = 0x7FFF_FFFF;

/// A message as `MSG` has it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Message {
    /// Its window's handle; 0: the thread's own.
    pub window: u32,
    /// Which it is.
    pub message: u32,
    /// `wParam`.
    pub w: u32,
    /// `lParam`.
    pub l: u32,
    /// When it was put here, ms.
    pub time: u32,
    /// Where the stylus was.
    pub at: (i32, i32),
}

/// What a program asks for: `family` says whether a window is the one it
/// named, or inside it.
pub struct Filter<'a> {
    /// Whether a window is wanted (0: the thread's own messages).
    pub family: &'a dyn Fn(u32) -> bool,
    /// The lowest message; both 0: any.
    pub from: u32,
    /// The highest.
    pub to: u32,
}

impl Filter<'_> {
    fn wants(&self, message: u32) -> bool {
        (self.from, self.to) == (0, 0) || (self.from..=self.to).contains(&message)
    }

    fn takes(&self, m: &Message) -> bool {
        self.wants(m.message) && (self.family)(m.window)
    }
}

/// First in, first out, but any may be taken out of the middle; `N` at most.
/// (What waits, no more: in the heap, as `N` of them are 6 KB, more than a
/// frame of the stack may be.)
#[derive(Debug)]
struct Line<const N: usize> {
    all: Vec<Message>,
}

impl<const N: usize> Line<N> {
    const fn new() -> Self {
        Self { all: Vec::new() }
    }

    fn put(&mut self, m: Message) -> bool {
        let room = self.all.len() < N;
        if room {
            self.all.push(m);
        }
        room
    }

    fn look(&mut self, f: &Filter<'_>, take: bool) -> Option<Message> {
        let at = self.all.iter().position(|m| f.takes(m))?;
        Some(if take {
            self.all.remove(at)
        } else {
            self.all[at]
        })
    }

    fn forget(&mut self, window: u32) {
        self.all.retain(|m| m.window != window);
    }
}

#[derive(Clone, Copy, Debug)]
struct Timer {
    window: u32,
    id: u32,
    every: u32,
    /// The program's function for it, or 0.
    call: u32,
    due: u32,
}

/// One thread's.
#[derive(Debug)]
pub struct Queue {
    posted: Line<POSTED>,
    input: Line<INPUT>,
    quit: Option<u32>,
    timers: [Option<Timer>; TIMERS],
}

impl Default for Queue {
    fn default() -> Self {
        Self::new()
    }
}

/// How far past `due` it is at `now`, on a clock that wraps; `None`: before.
fn late(now: u32, due: u32) -> Option<u32> {
    let by = now.wrapping_sub(due);
    (by <= LONGEST).then_some(by)
}

impl Queue {
    /// Nothing waits.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            posted: Line::new(),
            input: Line::new(),
            quit: None,
            timers: [None; TIMERS],
        }
    }

    /// `PostMessage`: whether there was room.
    pub fn post(&mut self, m: Message) -> bool {
        self.posted.put(m)
    }

    /// Stylus and keys. A move right after a move in the same window takes
    /// its place: a slow program gets where the stylus is, not where it was.
    /// Whether there was room.
    pub fn input(&mut self, m: Message) -> bool {
        if let Some(last) = self.input.all.last_mut()
            && m.message == WM_MOUSEMOVE
            && (last.message, last.window, last.w) == (WM_MOUSEMOVE, m.window, m.w)
        {
            *last = m;
            return true;
        }
        self.input.put(m)
    }

    /// `PostQuitMessage`.
    pub fn quit(&mut self, code: u32) {
        self.quit = Some(code);
    }

    /// `SetTimer`: one with the same window and number starts again. Whether
    /// there was room.
    pub fn set_timer(&mut self, window: u32, id: u32, every: u32, call: u32, now: u32) -> bool {
        let every = every.clamp(SHORTEST, LONGEST);
        let same = |t: &Option<Timer>| t.is_some_and(|t| (t.window, t.id) == (window, id));
        let at = self.timers.iter().position(same);
        let Some(at) = at.or_else(|| self.timers.iter().position(Option::is_none)) else {
            return false;
        };
        self.timers[at] = Some(Timer {
            window,
            id,
            every,
            call,
            due: now.wrapping_add(every),
        });
        true
    }

    /// A number no timer without a window has (`SetTimer` picks it).
    #[must_use]
    pub fn free_id(&self) -> u32 {
        let taken = |id| {
            let is = |t: &Timer| (t.window, t.id) == (0, id);
            self.timers.iter().flatten().any(is)
        };
        (1..).find(|&id| !taken(id)).unwrap_or(0)
    }

    /// `KillTimer`: whether there was one.
    pub fn kill_timer(&mut self, window: u32, id: u32) -> bool {
        let same = |t: &&mut Option<Timer>| t.is_some_and(|t| (t.window, t.id) == (window, id));
        self.timers
            .iter_mut()
            .find(same)
            .is_some_and(|t| t.take().is_some())
    }

    /// A window is gone: its messages and timers with it.
    pub fn forget(&mut self, window: u32) {
        self.posted.forget(window);
        self.input.forget(window);
        for t in &mut self.timers {
            if t.is_some_and(|t| t.window == window) {
                *t = None;
            }
        }
    }

    /// `PeekMessage`: the next message `f` wants at `now`, taken out if
    /// `take`. `paint` gives a window to be painted that `f` wants: it stays
    /// one until it is painted, whatever `take` says.
    pub fn next(
        &mut self,
        f: &Filter<'_>,
        now: u32,
        take: bool,
        paint: impl FnOnce(&dyn Fn(u32) -> bool) -> Option<u32>,
    ) -> Option<Message> {
        if let Some(m) = self.posted.look(f, take) {
            return Some(m);
        }
        if let Some(m) = self.input.look(f, take) {
            return Some(m);
        }
        let made = |window, message, w, l| Message {
            window,
            message,
            w,
            l,
            time: now,
            at: (0, 0),
        };
        // (whatever is asked for: no filter holds a program back from its end)
        if let Some(code) = self.quit {
            if take {
                self.quit = None;
            }
            return Some(made(0, WM_QUIT, code, 0));
        }
        if f.wants(WM_PAINT)
            && let Some(window) = paint(f.family)
        {
            return Some(made(window, WM_PAINT, 0, 0));
        }
        if !f.wants(WM_TIMER) {
            return None;
        }
        let ripe = |t: &Timer| late(now, t.due).filter(|_| (f.family)(t.window));
        // (the one that has waited longest, so a fast one can't starve it)
        let t = self
            .timers
            .iter_mut()
            .flatten()
            .filter(|t| ripe(t).is_some())
            .max_by_key(|t| ripe(t))?;
        if take {
            // (from now, not from when it was due: missed ones don't pile up)
            t.due = now.wrapping_add(t.every);
        }
        Some(made(t.window, WM_TIMER, t.id, t.call))
    }

    /// How long a thread with nothing to do may sleep, in ms: until its next
    /// timer. `None`: until something comes.
    #[must_use]
    pub fn rest(&self, now: u32) -> Option<u32> {
        let left = |t: &Timer| match late(now, t.due) {
            Some(_) => 0,
            None => t.due.wrapping_sub(now),
        };
        self.timers.iter().flatten().map(left).min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANY: Filter<'static> = Filter {
        family: &|_| true,
        from: 0,
        to: 0,
    };

    fn m(window: u32, message: u32, w: u32) -> Message {
        Message {
            window,
            message,
            w,
            ..Message::default()
        }
    }

    fn take(q: &mut Queue, now: u32) -> Option<u32> {
        q.next(&ANY, now, true, |_| None).map(|m| m.message)
    }

    #[test]
    fn they_come_in_windows_ce_s_order() {
        let mut q = Queue::new();
        assert!(q.set_timer(1, 7, 20, 0, 0));
        q.quit(3);
        assert!(q.input(m(1, 0x201, 0)));
        assert!(q.post(m(1, 0x400, 1)) && q.post(m(1, 0x400, 2)));
        let mut unpainted = true;
        let mut got = vec![];
        for _ in 0..6 {
            let next = q.next(&ANY, 50, true, |_| unpainted.then_some(9)).unwrap();
            unpainted &= next.message != WM_PAINT;
            got.push((next.window, next.message, next.w));
        }
        assert_eq!(
            got,
            [
                (1, 0x400, 1),
                (1, 0x400, 2),
                (1, 0x201, 0),
                (0, WM_QUIT, 3),
                (9, WM_PAINT, 0),
                (1, WM_TIMER, 7),
            ]
        );
        assert_eq!(take(&mut q, 50), None);
    }

    #[test]
    fn a_look_leaves_it_and_a_filter_passes_over() {
        let mut q = Queue::new();
        q.post(m(1, 0x400, 1));
        q.post(m(2, 0x500, 2));
        q.post(m(1, 0x500, 3));
        let of_1 = Filter {
            family: &|w| w == 1,
            from: 0x500,
            to: 0x5FF,
        };
        for take in [false, true] {
            assert_eq!(q.next(&of_1, 0, take, |_| None).unwrap().w, 3);
        }
        assert_eq!(q.next(&of_1, 0, true, |_| panic!("no paint wanted")), None);
        q.quit(0);
        assert_eq!(
            q.next(&of_1, 0, false, |_| None).unwrap().message,
            WM_QUIT,
            "whatever the filter"
        );
        assert_eq!(take(&mut q, 0), Some(0x400));
        assert_eq!(take(&mut q, 0), Some(0x500));
        assert_eq!(take(&mut q, 0), Some(WM_QUIT));
        assert_eq!(take(&mut q, 0), None, "once");
    }

    #[test]
    fn a_full_queue_says_so_and_moves_are_one() {
        let mut q = Queue::new();
        for i in 0..POSTED {
            assert!(q.post(m(1, 0x400, i as u32)));
        }
        assert!(!q.post(m(1, 0x400, 0)));
        for i in 0..1000 {
            let mut at = m(1, WM_MOUSEMOVE, 1);
            at.l = i;
            assert!(q.input(at));
        }
        assert!(q.input(m(2, WM_MOUSEMOVE, 1)), "another window's");
        assert_eq!(q.input.all.len(), 2);
        assert_eq!(q.input.all[0].l, 999, "the last place");
        q.forget(1);
        assert_eq!((q.posted.all.len(), q.input.all.len()), (0, 1));
    }

    #[test]
    fn timers_start_again_wrap_and_do_not_starve() {
        let mut q = Queue::new();
        let start = u32::MAX - 15;
        assert_eq!(q.rest(start), None);
        q.set_timer(1, 1, 0, 0xAB, start);
        q.set_timer(1, 2, 30, 0, start);
        assert_eq!(q.rest(start), Some(10), "none is shorter");
        assert_eq!(take(&mut q, start.wrapping_add(9)), None);
        let now = start.wrapping_add(40);
        assert_eq!(q.rest(now), Some(0));
        let first = q.next(&ANY, now, true, |_| None).unwrap();
        assert_eq!((first.w, first.l), (1, 0xAB));
        assert_eq!(q.next(&ANY, now, true, |_| None).unwrap().w, 2);
        assert_eq!(take(&mut q, now), None, "one, however late");
        q.set_timer(1, 1, 500, 0, now);
        assert_eq!(q.rest(now), Some(30), "the first is slower now");
        assert!(q.kill_timer(1, 2) && !q.kill_timer(1, 2));
        assert_eq!(q.rest(now), Some(500));
        assert_eq!(q.free_id(), 1);
        for id in 1..TIMERS as u32 {
            assert!(q.set_timer(0, id, 10, 0, now));
        }
        assert!(!q.set_timer(0, 99, 10, 0, now), "no more");
        assert_eq!(q.free_id(), TIMERS as u32);
        q.forget(1);
        assert!(q.set_timer(0, 99, 10, 0, now));
    }
}
