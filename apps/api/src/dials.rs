//! The instruments' pictures (R1146): which are made, made again a piece a
//! step while the desktop is at rest, and how far each has come up.
//!
//! Iterate, don't imitate (rule 0): Vista's sidebar kept every gadget's
//! pictures as long as it ran. These have no room of their own: they are
//! lent slots other programs have (`Pics::alloc_lent`), those programs
//! take them back first and nothing of them is kept, for they are painted
//! again in the time a page takes to be looked at. Until they are, a
//! widget shows its number in digits, and the dial comes up over it.
//! Classic's widgets draw with them. The ring's System page (R682) is an
//! open program and no desktop: nothing is lent to it, so its gauges take
//! slots of its own ([`Dials::OWN`]), made while a page beside it is shown,
//! and kept: a page come back to paints nothing. They go when another
//! picture of the program found no slot.

use crate::dial::{self, CLOCK, GAUGE, Part, arc_colors};
use crate::kit::{self, mix};
use crate::{Cmd, Ctx, Frame, Pic, Rect, Text};

/// The dials: the clock, then the gauges (battery, memory, SD card, the
/// stopwatch).
pub const DIALS: usize = 5;

/// What is painted: the clock, the gauges' face, their arcs.
const UNITS: usize = 6;
const FACE: usize = 1;
const ARC: usize = 2;

/// How long a dial takes to come up, ms.
const COMES: u32 = 160;

/// A unit's pieces and what they show: its number, and the look.
#[derive(Clone, Copy)]
struct Made {
    pics: [Option<Pic>; 3],
    of: (u16, bool),
}

#[derive(Clone, Copy)]
struct Unit {
    /// What it should show, if a dial needs it.
    want: Option<(u16, bool)>,
    /// What is drawn, whole.
    up: Option<Made>,
    /// What is being painted to take its place.
    next: Option<Made>,
    /// How far it has come up, of 255.
    lit: u8,
    /// No slot was to be had: not asked for again until the next minute,
    /// or until its page is shown.
    refused: bool,
    /// On the page shown: only then may it take a warm program's slot.
    here: bool,
}

/// What a step did.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    /// Nothing to do.
    Rest,
    /// A piece painted: nothing to draw yet.
    Painted,
    /// Something looks another way.
    Changed,
}

/// The dials' pictures.
pub struct Dials {
    units: [Unit; UNITS],
    /// The clock at the last step.
    ms: u32,
    /// The minute slots were last refused in.
    minute: u16,
    /// They stand in slots of the program's own, not lent ones.
    own: bool,
    /// Slots refused since the last line in the log, and when the last was.
    short: u16,
    short_at: u32,
    /// [`Pics::refused`](rp_draw:pics:Pics:refused) when last looked at.
    seen: u16,
    /// Given up for another picture: none made again until they are shown.
    yielded: bool,
}

/// Refused a slot of its own, a program asks again after this long, ms.
const AGAIN_MS: u32 = 500;

impl Dials {
    /// None made.
    pub const NONE: Self = Self {
        units: [Unit {
            want: None,
            up: None,
            next: None,
            lit: 0,
            refused: false,
            here: false,
        }; UNITS],
        ms: 0,
        minute: 0,
        own: false,
        short: 0,
        short_at: 0,
        seen: 0,
        yielded: false,
    };

    /// None made; the slots are to be the program's own.
    pub const OWN: Self = Self {
        own: true,
        ..Self::NONE
    };

    /// Slots refused, for the run log: once, how many.
    pub const fn refusals(&mut self) -> Option<u16> {
        match core::mem::replace(&mut self.short, 0) {
            0 => None,
            n => Some(n),
        }
    }

    /// Pieces of unit `u`.
    const fn pieces(u: usize) -> u8 {
        match u {
            0 => 3,
            _ => 2,
        }
    }

    const fn part(u: usize, of: u16, k: u8) -> Part {
        match u {
            0 => Part::Clock(of, k),
            FACE => Part::Face(k),
            _ if k == 0 => Part::Arc(of as u8),
            _ => Part::Shine(of as u8),
        }
    }

    fn free(cx: &Ctx, m: Option<Made>) {
        if let (Some(m), Some(pics)) = (m, cx.pics) {
            for p in m.pics.into_iter().flatten() {
                pics.free(p);
            }
        }
    }

    /// The dials the desktop has somewhere and what each shows (the clock's
    /// minute, a gauge's share), before it is drawn: the pictures of the
    /// others given back, and any another program took meanwhile let go.
    /// `here`: which are on the page shown. The program's own are kept off
    /// their page as they were (a share that changed is painted when it is
    /// seen), until a picture of the program's found no slot.
    pub fn want(&mut self, cx: &Ctx, all: [Option<u16>; DIALS], here: [bool; DIALS]) {
        let Some(pics) = cx.pics else { return };
        let light = cx.look.light;
        let gauges = all[1..].iter().any(Option::is_some);
        self.units[0].want = all[0].map(|m| (m, light));
        self.units[FACE].want = gauges.then_some((0, light));
        for (u, v) in self.units[ARC..].iter_mut().zip(&all[1..]) {
            u.want = v.map(|v| (v, false));
        }
        let seen = [
            here[0],
            here[1] || here[2] || here[3] || here[4],
            here[1],
            here[2],
            here[3],
            here[4],
        ];
        for (u, here) in self.units.iter_mut().zip(seen) {
            u.refused &= !here || u.here;
            u.here = here;
        }
        if self.own {
            let had = core::mem::replace(&mut self.seen, pics.refused());
            self.yielded = !seen.contains(&true) && (self.yielded || had != self.seen);
            for (n, u) in self.units.iter_mut().enumerate().filter(|(_, u)| !u.here) {
                if self.yielded || u.refused {
                    u.want = None;
                } else if let Some(m) = u.up {
                    u.want = Some((m.of.0, n <= FACE && light));
                }
            }
        }
        let again = core::mem::replace(&mut self.minute, cx.now.minute) != cx.now.minute
            || self.own && cx.ms.wrapping_sub(self.short_at) >= AGAIN_MS;
        for u in &mut self.units {
            u.refused &= !again;
            for m in [&mut u.up, &mut u.next] {
                let gone =
                    !self.own && m.is_some_and(|m| m.pics.iter().flatten().any(|p| !pics.lent(*p)));
                if gone || u.want.is_none() {
                    Self::free(cx, m.take());
                }
            }
            if u.up.is_none() {
                u.lit = 0;
            }
        }
    }

    /// Whether a step has something to do.
    #[must_use]
    pub fn due(&self) -> bool {
        self.units.iter().any(|u| {
            let stale =
                u.want.is_some() && u.up.map(|m| m.of) != u.want && (!u.refused || self.own);
            stale || u.up.is_some() && u.lit < 255
        })
    }

    /// One step (the desktop at rest, nothing under the stylus): a piece
    /// painted; or, all of them there, the dials come up a little more.
    /// `still`: no motion (they are up at once).
    pub fn step(&mut self, cx: &Ctx, still: bool) -> Step {
        let Some(pics) = cx.pics else {
            return Step::Rest;
        };
        let gone = cx.ms.wrapping_sub(self.ms).clamp(8, 40);
        self.ms = cx.ms;
        // (the page shown first)
        for k in 0..2 * UNITS {
            let n = k % UNITS;
            let u = &mut self.units[n];
            let Some(of) = u.want else { continue };
            if u.here != (k < UNITS) || u.refused || u.up.is_some_and(|m| m.of == of) {
                continue;
            }
            if u.next.is_some_and(|m| m.of != of) {
                Self::free(cx, u.next.take());
            }
            let next = u.next.get_or_insert(Made {
                pics: [None; 3],
                of,
            });
            let k = next.pics.iter().flatten().count();
            let part = Self::part(n, of.0, k as u8);
            let (w, h) = part.size();
            let room = if self.own {
                pics.alloc(w, h)
            } else {
                pics.alloc_lent(w, h, u.here)
            };
            let Some(p) = room else {
                if u.here {
                    self.short = self.short.saturating_add(1);
                }
                self.short_at = cx.ms;
                // (its own asking is no picture's that needs these)
                self.seen = pics.refused();
                Self::free(cx, u.next.take());
                u.refused = true;
                // no slot beside the ones it has: painted over in those,
                // all in this one step (the time is never left wrong)
                if let Some(mut m) = u.up.take() {
                    for (k, p) in (0..).zip(&mut m.pics) {
                        *p = p.and_then(|p| pics.renew(p));
                        if let Some(p) = *p {
                            pics.write(p, |px| Self::part(n, of.0, k).paint(px, of.1));
                        }
                    }
                    m.of = of;
                    u.up = Some(m);
                    u.refused = false;
                }
                return Step::Changed;
            };
            pics.write(p, |px| part.paint(px, of.1));
            next.pics[k] = Some(p);
            if k + 1 < usize::from(Self::pieces(n)) {
                return Step::Painted;
            }
            // whole: every piece changes at once
            let whole = u.next.take();
            let was = core::mem::replace(&mut u.up, whole);
            if was.is_none() && !still && u.here {
                u.lit = 0;
                // (a face comes up from nothing)
                self.show(cx, n);
            } else {
                u.lit = 255;
            }
            Self::free(cx, was);
            return Step::Changed;
        }
        let more = (gone * 255 / COMES) as u8;
        let mut changed = false;
        for n in 0..UNITS {
            // (an arc comes up on a face that is)
            let base = n < ARC || self.units[FACE].lit == 255;
            let u = &mut self.units[n];
            if u.up.is_some() && u.lit < 255 && base {
                u.lit = u.lit.saturating_add(more);
                changed = true;
                self.show(cx, n);
            }
        }
        if changed { Step::Changed } else { Step::Rest }
    }

    /// Unit `n`'s face shown as far as it has come up.
    fn show(&mut self, cx: &Ctx, n: usize) {
        let side = match n {
            0 => CLOCK,
            FACE => GAUGE,
            _ => return,
        };
        let u = &mut self.units[n];
        let (Some(pics), Some(m)) = (cx.pics, &mut u.up) else {
            return;
        };
        for (k, p) in (0u8..).zip(&mut m.pics) {
            *p = p.and_then(|p| pics.renew(p));
            if let Some(p) = *p {
                pics.write(p, |px| dial::show(px, side, (k, p.w), u.lit));
            }
        }
    }

    /// How far dial `d` has come up over its digits, of 255.
    #[must_use]
    pub fn lit(&self, d: usize) -> u8 {
        let u = &self.units[if d == 0 { 0 } else { FACE }];
        if u.up.is_some() { u.lit } else { 0 }
    }

    /// Dial `d` drawn in the middle of `r`, `y` down, as far as it is up.
    pub fn draw(&self, f: &mut Frame, cx: &Ctx, d: usize, r: Rect, y: u16) {
        let (n, side) = if d == 0 { (0, CLOCK) } else { (FACE, GAUGE) };
        let (x, y) = (r.x + (r.w - side) / 2, (r.y + y) as i16);
        let Some(m) = self.units[n].up else { return };
        let mut at = x;
        for pic in m.pics.into_iter().flatten() {
            f.push(Cmd::Pic { x: at, y, pic });
            at += pic.w;
        }
        if d == 0 || self.units[n].lit < 255 {
            return;
        }
        // The arc comes up in color from the ring's own.
        let [arc, shine, ring] = arc_colors(cx.look.light);
        let u = &self.units[ARC + d - 1];
        let Some(m) = u.up.filter(|_| u.lit > 0) else {
            return;
        };
        for (pic, color) in m.pics.into_iter().flatten().zip([arc, shine]) {
            f.push(Cmd::Cover {
                x,
                y,
                pic,
                color: kit::keep(mix(ring, color, u.lit)),
            });
        }
    }
}

/// The memory and the SD card, as `CARDSPACE` says them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Space {
    /// The card's size and free bytes (0: no card in).
    pub card: (u64, u64),
    /// Its free space all counted.
    pub whole: bool,
    /// The memory free, and in all.
    pub free: (u32, u32),
}

impl Space {
    /// The share of the memory in use, or of the card once it is counted.
    #[must_use]
    pub fn share(&self, memory: bool) -> Option<u8> {
        let (all, free) = self.sizes(memory);
        // (in 1/1024ths, so no 64-bit divide by the size itself)
        let (part, used) = ((all >> 10).max(1), (all - free.min(all)) >> 10);
        (all > 0 && (memory || self.whole)).then(|| (used * 100 / part).min(100) as u8)
    }

    /// All there is and what is free of it.
    #[must_use]
    pub fn sizes(&self, memory: bool) -> (u64, u64) {
        if memory {
            (u64::from(self.free.1), u64::from(self.free.0))
        } else {
            self.card
        }
    }

    /// The words at a gauge's foot: what is free ("12.0 GB free"), or why
    /// that isn't known.
    pub fn foot(space: Option<&Self>, memory: bool) -> Text<20> {
        let Some(s) = space else {
            return Text::of(b"Reading");
        };
        let (all, free) = s.sizes(memory);
        if all == 0 {
            return Text::of(b"No card in");
        }
        if !memory && !s.whole {
            return Text::of(b"Counting");
        }
        let mb = (free >> 20) as u32;
        let (whole, tenth, unit) = if mb >= 1024 {
            (mb >> 10, Some(((mb & 1023) * 10) >> 10), b" GB free")
        } else {
            (mb, None, b" MB free")
        };
        let mut b = [0u8; 20];
        let mut n = 0;
        let mut put = |c: u8| {
            if let Some(p) = b.get_mut(n) {
                *p = c;
                n += 1;
            }
        };
        let mut unit_of = 1;
        while whole / unit_of >= 10 {
            unit_of *= 10;
        }
        while unit_of > 0 {
            put(b'0' + (whole / unit_of % 10) as u8);
            unit_of /= 10;
        }
        if let Some(t) = tenth {
            put(b'.');
            put(b'0' + t as u8);
        }
        unit.iter().for_each(|&c| put(c));
        Text::of(&b[..n])
    }

    /// From the answer's 25 bytes.
    #[must_use]
    pub fn of(b: &[u8]) -> Option<Self> {
        let long = |k: usize| Some(u64::from_le_bytes(b.get(k..k + 8)?.try_into().ok()?));
        let word = |k: usize| Some(u32::from_le_bytes(b.get(k..k + 4)?.try_into().ok()?));
        Some(Self {
            card: (long(0)?, long(8)?),
            whole: *b.get(16)? == 1,
            free: (word(17)?, word(21)?),
        })
    }
}
