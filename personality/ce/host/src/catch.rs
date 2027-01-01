//! A program's errors, caught by the program: `__try`, C++'s `try` and
//! `catch`, and the ends of what lies between (ADR-0043 rule 6).
//!
//! The facts are Microsoft's public ones (Windows CE 5.0: structured
//! exception handling, `PDATA`), and what the programs' own tables hold: a
//! function with a handler names, before its first instruction, a table of
//! its `__try` blocks or of its C++ states. A block's code runs with `r11`
//! the stack as it was when the function was entered; a `catch` answers the
//! address its function goes on at.
//!
//! Rule 0. Windows CE calls the program's handler for each frame, which
//! calls the system's library back, through the kernel for a fault, twice
//! over the stack. Here the two kinds of table are known by their first word
//! and read at once, in the program's own thread: a throw never leaves the
//! program, and a program that throws nothing pays nothing.

use alloc::vec::Vec;

use crate::unwind::{Function, Registers, caller, function};

const SP: usize = 13;
#[cfg(test)]
const LR: usize = 14;
const PC: usize = 15;

/// The exception C++ throws, and the marks of its tables.
pub const THROWN: u32 = 0xE06D_7363;
const TABLES: core::ops::RangeInclusive<u32> = 0x1993_0520..=0x1993_0522;
/// The most frames, blocks and states looked through.
const MOST: u32 = 4096;

/// Where an error's parts lie from the place its thread kept its registers:
/// those, `EXCEPTION_POINTERS`, `EXCEPTION_RECORD`, `CONTEXT`.
const POINTERS: u32 = 64;
const RECORD: u32 = 72;
const CONTEXT: u32 = 152;
/// All of it, in bytes (`rp_hal_ce` keeps as much).
pub const ROOM: u32 = 256;

/// What an error's walk asks of the program and the thread.
pub trait Site {
    /// The program's word at `at`; none where it has none.
    fn word(&self, at: u32) -> Option<u32>;
    /// The word `v` put at `at`.
    fn put(&self, at: u32, v: u32);
    /// A block at `f`, given `a`, with `frame` in `r11`.
    fn block(&self, f: u32, a: u32, frame: u32) -> u32;
    /// A function at `f`.
    fn call(&self, f: u32, a: [u32; 4]) -> u32;
    /// The table of functions (`.pdata`) for the code at `pc`, and how many.
    fn table(&self, pc: u32) -> Option<(u32, u32)>;
    /// Where a block that is over comes back to.
    fn over(&self) -> u32;
    /// The errors this thread is in the middle of catching.
    fn caught(&self, f: &mut dyn FnMut(&mut Vec<Caught>));
}

/// An error whose `catch` runs.
#[derive(Clone, Copy, Debug)]
pub struct Caught {
    /// The registers of the function that has the `catch`.
    of: Registers,
    /// The stack the walk stood on: a thread above it is past all this.
    stack: u32,
    object: u32,
    info: u32,
}

/// One frame of the walk.
#[derive(Clone, Copy)]
struct Frame {
    r: Registers,
    /// Those of the function itself, where this is a `catch` of its.
    own: Registers,
    /// Where it is in its function: at a call, the call.
    at: u32,
    f: Option<Function>,
    /// Its caller's registers.
    up: Registers,
    /// The stack as it was entered.
    entered: u32,
}

/// Where the walk found the error is caught.
enum Found {
    /// A C++ `catch`: its try block's first state, its entry, the type that
    /// fits.
    Catch { state: i32, entry: u32, kind: u32 },
    /// A `__try`, its number in the table and where it goes on.
    Try { block: u32, to: u32 },
    /// The program put it right: it goes on where it was.
    Mended,
}

/// An error being walked.
struct Walk<'a, S> {
    s: &'a S,
    at: u32,
    code: u32,
    object: u32,
    info: u32,
}

/// The error whose registers lie at `at`: `code`, with `args` its words
/// (C++'s: 0x19930520, the object, what it is). The registers there are what
/// the thread goes on with; `false`: nothing catches it.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn raised(s: &impl Site, at: u32, code: u32, flags: u32, args: &[u32]) -> bool {
    let r: Registers = core::array::from_fn(|k| s.word(at + 4 * k as u32).unwrap_or(0));
    let mut again = None;
    s.caught(&mut |c| {
        // (those a `longjmp` left behind)
        c.retain(|c| c.stack > at);
        again = c.last().copied();
    });
    let mut w = Walk {
        s,
        at,
        code,
        object: args.get(1).copied().unwrap_or(0),
        info: args.get(2).copied().unwrap_or(0),
    };
    if code == THROWN && w.info == 0 {
        // (`throw;`: the one being caught)
        let Some(c) = again else { return false };
        (w.object, w.info) = (c.object, c.info);
    }
    w.tell(&r, flags, args);
    w.go(r).is_some()
}

impl<S: Site> Walk<'_, S> {
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn word(&self, at: u32) -> Option<u32> {
        self.s.word(at)
    }

    /// The error as the program's own filters read it.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn tell(&self, r: &Registers, flags: u32, args: &[u32]) {
        let n = args.len().min(15);
        let put = |at: u32, v| self.s.put(self.at + at, v);
        put(POINTERS, self.at + RECORD);
        put(POINTERS + 4, self.at + CONTEXT);
        let head = [self.code, flags, 0, r[PC], n as u32];
        for (k, &v) in (0..).zip(head.iter().chain(&args[..n])) {
            put(RECORD + 4 * k, v);
        }
        put(CONTEXT, 7);
        for (k, &v) in (1..).zip(r) {
            put(CONTEXT + 4 * k, v);
        }
    }

    /// The frame with the registers `r`; `exact`: stopped there, not at a
    /// call.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn frame(&self, r: Registers, exact: bool) -> Option<Frame> {
        let at = if exact { r[PC] } else { r[PC].checked_sub(2)? };
        let (table, n) = self.s.table(at)?;
        let read = |a| self.word(a);
        let f = function(table, n, at, &read);
        // (at a call the whole frame is made)
        let mut up = caller(&r, f.as_ref(), &read)?;
        let (mut entered, mut own) = (up[SP], r);
        if up[PC] == self.s.over() & !1 {
            // a `catch` of a function further up: it is that function's
            let mut of = None;
            self.s.caught(&mut |c| {
                of = c.iter().rev().find(|c| c.stack > r[SP]).map(|c| c.of);
            });
            let host = self.frame(of?, false)?;
            (up, entered, own) = (host.up, host.entered, host.own);
        }
        Some(Frame {
            r,
            own,
            at,
            f,
            up,
            entered,
        })
    }

    /// The whole walk: found, unwound, and gone on from.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn go(&self, r: Registers) -> Option<()> {
        let exact = self.code != THROWN;
        let (mut frame, mut found) = (self.frame(r, exact)?, None);
        for _ in 0..MOST {
            found = self.catches(&frame);
            if found.is_some() {
                break;
            }
            frame = self.frame(frame.up, false)?;
        }
        let (found, last) = (found?, frame.r);
        if let Found::Mended = found {
            for k in 0..16 {
                let v = self.word(self.at + CONTEXT + 4 + 4 * k)?;
                self.s.put(self.at + 4 * k, v);
            }
            return Some(());
        }
        // what lies between ends, the innermost first
        let mut frame = self.frame(r, exact)?;
        while frame.r != last {
            self.end(&frame, -1, MOST);
            frame = self.frame(frame.up, false)?;
        }
        let to = match found {
            Found::Try { block, to } => {
                self.end(&frame, -1, block);
                to
            }
            Found::Catch { state, entry, kind } => {
                self.end(&frame, state, 0);
                self.give(&frame, entry, kind);
                let me = Caught {
                    of: frame.own,
                    stack: self.at,
                    object: self.object,
                    info: self.info,
                };
                self.s.caught(&mut |c| c.push(me));
                let to = self.s.block(self.word(entry + 16)?, 0, frame.entered);
                self.s.caught(&mut |c| {
                    c.pop();
                });
                let end = self.word(self.info + 4).unwrap_or(0);
                if self.code == THROWN && end != 0 {
                    self.s.call(end, [self.object, 0, 0, 0]);
                }
                to
            }
            Found::Mended => return None,
        };
        let mut r = frame.own;
        r[PC] = to;
        // (`__except`'s block may ask which it was)
        r[0] = self.code;
        for (k, v) in (0..).zip(r) {
            self.s.put(self.at + 4 * k, v);
        }
        Some(())
    }

    /// The C++ tables of a function: their words.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn states(&self, data: u32) -> Option<[u32; 7]> {
        TABLES.contains(&self.word(data)?).then_some(())?;
        let mut t = [0; 7];
        for (k, t) in (0..).zip(&mut t) {
            *t = self.word(data + 4 * k)?;
        }
        Some(t)
    }

    /// Which state a function is in at `pc`.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn state(&self, t: &[u32; 7], pc: u32) -> i32 {
        let mut state = -1;
        for k in 0..t[5].min(MOST) {
            let at = t[6] + 8 * k;
            if self.word(at).is_none_or(|from| from > pc) {
                break;
            }
            state = self.word(at + 4).unwrap_or(!0).cast_signed();
        }
        state
    }

    /// The `__try` blocks round `f`'s place, the inner ones first: each its
    /// number, its filter and where it goes on (0: a `__finally`).
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn blocks(&self, data: u32, pc: u32) -> impl Iterator<Item = (u32, u32, u32)> + '_ {
        let n = self.word(data).filter(|&n| n <= MOST).unwrap_or(0);
        (0..n).filter_map(move |k| {
            let at = data + 4 + 16 * k;
            let inside = (self.word(at)?..self.word(at + 4)?).contains(&pc);
            inside.then_some((k, self.word(at + 8)?, self.word(at + 12)?))
        })
    }

    /// Whether `f` catches it, and how.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn catches(&self, f: &Frame) -> Option<Found> {
        let data = f.f?.handler?.1;
        let Some(t) = self.states(data) else {
            for (block, filter, to) in self.blocks(data, f.at) {
                if to == 0 {
                    continue;
                }
                // (1: whatever it is)
                let says = match filter {
                    1 => 1,
                    _ => self.s.block(filter, self.at + POINTERS, f.entered),
                };
                match says.cast_signed() {
                    1.. => return Some(Found::Try { block, to }),
                    0 => {}
                    _ => return Some(Found::Mended),
                }
            }
            return None;
        };
        let now = self.state(&t, f.at);
        for k in 0..t[3].min(MOST) {
            let at = t[4] + 20 * k;
            let (low, high) = (self.word(at)?, self.word(at + 4)?);
            if !(low.cast_signed()..=high.cast_signed()).contains(&now) {
                continue;
            }
            let all = self.word(at + 16)?;
            for j in 0..self.word(at + 12)?.min(MOST) {
                let entry = all + 20 * j;
                if let Some(kind) = self.fits(entry) {
                    let state = low.cast_signed();
                    return Some(Found::Catch { state, entry, kind });
                }
            }
        }
        None
    }

    /// Whether the thrown object fits the `catch` at `entry`: as which of
    /// its types (0: as anything).
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn fits(&self, entry: u32) -> Option<u32> {
        let (marks, wanted) = (self.word(entry)?, self.word(entry + 4)?);
        if wanted == 0 || self.word(wanted + 8)? & 0xFF == 0 {
            return Some(0);
        }
        if self.code != THROWN {
            return None;
        }
        let kinds = self.word(self.info + 12)?;
        (0..self.word(kinds)?.min(MOST)).find_map(|k| {
            let kind = self.word(kinds + 4 + 4 * k)?;
            let is = self.word(kind + 4)?;
            let same = is == wanted || self.same(is + 8, wanted + 8);
            // (one that can't be copied fits a reference alone; what is
            // const or volatile fits only what is so too)
            let only = self.word(kind)? & 2 != 0 && marks & 8 == 0;
            let more = self.word(self.info)? & 3 & !marks;
            (same && !only && more == 0).then_some(kind)
        })
    }

    /// Whether two names are the same.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn same(&self, a: u32, b: u32) -> bool {
        let byte = |at: u32| Some(self.word(at & !3)? >> (8 * (at & 3)) & 0xFF);
        for k in 0..MOST {
            match (byte(a + k), byte(b + k)) {
                (Some(0), Some(0)) => return true,
                (Some(x), Some(y)) if x == y => {}
                _ => return false,
            }
        }
        false
    }

    /// The thrown object put where the `catch` at `entry` has it.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn give(&self, f: &Frame, entry: u32, kind: u32) -> Option<()> {
        const REFERENCE: u32 = 8;
        const SIMPLE: u32 = 1;
        let place = self.word(entry + 8)?;
        if place == 0 || kind == 0 {
            return None;
        }
        let to = f.entered.wrapping_add(place);
        let [mark, _, by, back, inside, size, copy] =
            core::array::from_fn(|k| self.word(kind + 4 * k as u32).unwrap_or(0));
        // (from the whole object to the part of it that was asked for)
        let part = |p: u32| {
            let mut to = p.wrapping_add(by);
            if back.cast_signed() >= 0 {
                let table = self.word(p.wrapping_add(back)).unwrap_or(0);
                let more = self.word(table.wrapping_add(inside)).unwrap_or(0);
                to = to.wrapping_add(back).wrapping_add(more);
            }
            to
        };
        if self.word(entry)? & REFERENCE != 0 {
            self.s.put(to, part(self.object));
        } else if mark & SIMPLE != 0 && size == 4 {
            // (a pointer to one is moved to the part as well)
            let v = self.word(self.object)?;
            self.s.put(to, if v == 0 { 0 } else { part(v) });
        } else if copy == 0 {
            for k in (0..size).step_by(4) {
                let v = self.word(self.object + k)?;
                self.s.put(to + k, v);
            }
        } else {
            self.s.call(copy, [to, part(self.object), 1, 0]);
        }
        Some(())
    }

    /// What `f` has to end on the way out: its objects down to `state`, or
    /// its `__finally` blocks before number `first`.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn end(&self, f: &Frame, state: i32, first: u32) -> Option<()> {
        let data = f.f?.handler?.1;
        if let Some(t) = self.states(data) {
            let mut now = self.state(&t, f.at);
            for _ in 0..MOST {
                if now <= state || now < 0 || now.cast_unsigned() >= t[1] {
                    break;
                }
                let at = t[2] + 8 * now.cast_unsigned();
                let end = self.word(at + 4)?;
                now = self.word(at)?.cast_signed();
                if end != 0 {
                    self.s.block(end, 0, f.entered);
                }
            }
        } else {
            for (k, end, to) in self.blocks(data, f.at) {
                if to == 0 && k < first {
                    self.s.block(end, 1, f.entered);
                }
            }
        }
        Some(())
    }
}

#[cfg(test)]
mod tests;
