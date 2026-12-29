//! The picture puzzle (the pick 4A's list, R1146): the wallpaper the
//! user has, cut into nine with one taken out, slid back into place.
//!
//! Iterate, don't imitate (rule 0): Vista's was sixteen pieces, some four
//! millimeters across on this screen, shuffled by swapping (half of all
//! swaps can't be solved, so it had to check). Ours is nine that a stylus
//! and the arrows reach, mixed by its own legal moves, so it always
//! solves; each piece is one small picture painted once, and a slide is
//! only its place changing.

use rp_app::dials::Step;
use rp_app::kit::{self, DIM, KeyState, TEXT};
use rp_app::{Cmd, Ctx, Frame, NetAsk, Pic, Rect, Text};

/// A piece's side, and the wallpaper tile it is cut from.
pub const SIDE: u16 = 44;
const THUMB: (usize, usize) = (kit::THUMB.0 as usize, kit::THUMB.1 as usize);
/// Rows of that tile above the square used.
const ABOVE: usize = (THUMB.1 - 3 * SIDE as usize) / 2;
/// The place with no piece in it, by its number.
const HOLE: u8 = 8;
/// A slide's length, ms.
const SLIDE: u32 = 130;
/// How long the picture takes to come up over the numbers, ms.
const COMES: u32 = 160;

/// The key that mixes it, after the nine places.
pub const MIX: u8 = 9;

pub struct Puzzle {
    pieces: [Option<Pic>; 8],
    /// The whole tile, while the pieces are cut from it.
    room: Option<Pic>,
    here: bool,
    /// How far the picture has come up over the numbers, of 255.
    lit: u8,
    /// Which wallpaper they are of (`None`: none asked for yet).
    of: Option<u8>,
    asked: bool,
    /// The piece at each place, left to right, top to bottom.
    at: [u8; 9],
    moves: u16,
    /// A piece on its way: its place, the one it left, and since when.
    slide: Option<(u8, u8, u32)>,
    ms: u32,
}

impl Puzzle {
    pub const NEW: Self = Self {
        pieces: [None; 8],
        room: None,
        here: false,
        lit: 0,
        of: None,
        asked: false,
        at: [0, 1, 2, 3, 4, 5, 6, 7, HOLE],
        moves: 0,
        slide: None,
        ms: 0,
    };

    /// The question for wallpaper `w` (0 the built-in, else the pack's
    /// number and one), unless it is here or was asked for.
    pub fn ask(&mut self, w: u8) -> Option<NetAsk> {
        if self.asked || self.of == Some(w) {
            return None;
        }
        self.of = Some(w);
        self.asked = true;
        let stem = match w {
            0 => *b"WPTBI",
            n => [b'W', b'P', b'T', b'0', b'0' + (n - 1).min(9)],
        };
        Some(NetAsk {
            what: b"CARDPACK",
            arg: Text::of(&stem),
        })
    }

    pub const fn asked(&self) -> bool {
        self.asked
    }

    /// A piece another program took the slot of: all let go, so the
    /// picture is asked for again (its numbers stand in till then). `here`:
    /// it is on the page shown, and as that comes to be, one that got no
    /// slots asks again.
    pub fn check(&mut self, cx: &Ctx, here: bool) {
        let gone = |p: &Pic| cx.pics.is_some_and(|pics| !pics.lent(*p));
        let came = here && !core::mem::replace(&mut self.here, here);
        let none = self.room.is_none() && !self.asked && !self.whole();
        if self.pieces.iter().chain([&self.room]).flatten().any(gone) || came && none {
            self.free(cx);
            self.of = None;
        }
    }

    /// The wallpaper's tile (RGB565, LZ4) unpacked in a slot it gives back
    /// once cut ([`Self::step`]), so it keeps no room for that.
    pub fn answer(&mut self, ok: bool, body: &[u8], cx: &Ctx) {
        self.asked = false;
        self.free(cx);
        let Some(pics) = cx.pics.filter(|_| ok) else {
            return;
        };
        self.room = pics.alloc_lent(kit::THUMB.0 / 2, kit::THUMB.1, true);
        let Some(room) = self.room else { return };
        let mut whole = false;
        pics.write(room, |px| {
            let px = rp_hal_mem::words_as_bytes_mut(px);
            whole = rp_lz4::decompress(body, px) == Ok(px.len());
        });
        if !whole {
            self.free(cx);
        }
    }

    /// Whether a step has something to do.
    pub fn due(&self) -> bool {
        self.room.is_some() || self.whole() && self.lit < 255
    }

    fn whole(&self) -> bool {
        self.room.is_none() && self.pieces.iter().all(Option::is_some)
    }

    /// One step, the desktop at rest: a piece cut into a slot, or, all of
    /// them there, the picture come up a little more over its numbers.
    pub fn step(&mut self, cx: &Ctx, still: bool) -> Step {
        let Some(pics) = cx.pics else {
            return Step::Rest;
        };
        let Some(room) = self.room else {
            if !self.due() {
                return Step::Rest;
            }
            let gone = cx.ms.wrapping_sub(self.ms).clamp(8, 40);
            let more = if still { 255 } else { gone * 255 / COMES };
            self.lit = self.lit.saturating_add(more as u8);
            return Step::Changed;
        };
        let n = self.pieces.iter().flatten().count();
        let p = pics
            .alloc_lent(SIDE / 2, SIDE, true)
            .filter(|_| pics.lent(room));
        let Some(p) = p else {
            // (no slot to be had: its numbers stay)
            self.free(cx);
            return Step::Rest;
        };
        self.pieces[n] = Some(p);
        // (a row at a time, by way of the stack: two pictures are never
        // open at once)
        let side = usize::from(SIDE);
        for y in 0..side {
            let from = ((ABOVE + n / 3 * side + y) * THUMB.0 + n % 3 * side) / 2;
            let mut row = [0; SIDE as usize / 2];
            let _ = pics.read(room, |px| row.copy_from_slice(&px[from..][..side / 2]));
            pics.write(p, |px| px[y * side / 2..][..side / 2].copy_from_slice(&row));
        }
        if n + 1 == self.pieces.len() {
            pics.free(room);
            self.room = None;
        }
        Step::Painted
    }

    fn free(&mut self, cx: &Ctx) {
        self.lit = 0;
        let all = self.pieces.iter_mut().chain([&mut self.room]);
        for p in all.filter_map(Option::take) {
            if let Some(pics) = cx.pics {
                pics.free(p);
            }
        }
    }

    /// Its pictures given back: it is on no page.
    pub fn put_away(&mut self, cx: &Ctx) {
        if self.of.is_some() && !self.asked {
            self.free(cx);
            self.of = None;
        }
    }

    pub fn solved(&self) -> bool {
        self.at.iter().zip(0..).all(|(a, k)| *a == k)
    }

    fn hole(&self) -> u8 {
        self.at.iter().position(|&p| p == HOLE).unwrap_or(0) as u8
    }

    /// The piece at `k` slid into the empty place beside it.
    fn push(&mut self, k: u8) -> bool {
        let h = self.hole();
        let beside = k.abs_diff(h) == 3 || (k.abs_diff(h) == 1 && k / 3 == h / 3);
        if k < 9 && beside {
            self.at.swap(usize::from(k), usize::from(h));
        }
        k < 9 && beside
    }

    /// Key `n`: a place (its piece slides if it can), or Mix.
    pub fn press(&mut self, n: u8, ms: u32) {
        if n == MIX {
            // (its own moves, none taking the last one back)
            let (mut x, mut last) = (ms | 1, HOLE);
            let mut left = 60;
            while left > 0 || self.solved() {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                let (k, h) = ((x >> 8) as u8 % 9, self.hole());
                if k != last && self.push(k) {
                    last = h;
                    left -= i32::from(left > 0);
                }
            }
            self.moves = 0;
            self.slide = None;
            return;
        }
        let h = self.hole();
        if self.push(n) {
            self.moves = self.moves.saturating_add(1);
            self.slide = Some((h, n, ms));
            self.ms = ms;
        }
    }

    /// The clock: whether a piece is still on its way.
    pub fn tick(&mut self, ms: u32) -> bool {
        self.ms = ms;
        let on = self.slide.is_some();
        if self
            .slide
            .is_some_and(|(.., t)| ms.wrapping_sub(t) >= SLIDE)
        {
            self.slide = None;
        }
        on
    }

    pub const fn sliding(&self) -> bool {
        self.slide.is_some()
    }

    pub fn draw(&self, f: &mut Frame, cx: &Ctx, r: Rect, key: &mut dyn FnMut(Rect, u8)) {
        let (x, y) = (r.x + 14, r.y + (r.h - 3 * SIDE) / 2);
        let place = |k: u8| (x + u16::from(k) % 3 * SIDE, y + u16::from(k) / 3 * SIDE);
        for k in 0..9u8 {
            let (px, py) = place(k);
            let c = Rect::new(px, py, SIDE, SIDE);
            key(c, k);
            let p = self.at[usize::from(k)];
            if p == HOLE {
                continue;
            }
            let c = match self.slide {
                Some((to, from, t)) if to == k => {
                    // fast, then settling
                    let gone = self.ms.wrapping_sub(t).min(SLIDE);
                    let left = (SLIDE - gone) * (SLIDE - gone) / SLIDE;
                    let (fx, fy) = place(from);
                    let go = |a: u16, b: u16| {
                        let d = (i32::from(a) - i32::from(b)) * left as i32 / SLIDE as i32;
                        (i32::from(b) + d) as u16
                    };
                    Rect::new(go(fx, px), go(fy, py), SIDE, SIDE)
                }
                _ => c,
            };
            if let Some(pic) = self.pieces[usize::from(p)].filter(|_| self.whole() && self.lit > 0)
            {
                f.push(Cmd::Pic16 {
                    x: c.x,
                    y: c.y as i16,
                    pic,
                });
                if self.lit < 255 {
                    let plate = if cx.look.light { 0xE6_E9ED } else { 0x1C_2026 };
                    f.tint(c, u32::from(255 - self.lit) << 24 | plate);
                }
                f.push(Cmd::Outline { r: c, color: EDGE });
            } else {
                kit::key(f, cx, c, KeyState::Rest);
                kit::centred(f, c, c.y + 28, cx.fonts.ui, TEXT, &[b'1' + p]);
            }
        }
        let side = Rect::new(x + 3 * SIDE + 8, y, r.right() - x - 3 * SIDE - 18, 3 * SIDE);
        let mut b = [0u8; 8];
        let n = {
            let mut o = rp_app::Bytes::new(&mut b);
            let _ = core::fmt::Write::write_fmt(&mut o, format_args!("{}", self.moves));
            o.len()
        };
        let head: &[u8] = if self.solved() { b"DONE" } else { b"MOVES" };
        kit::centred(f, side, y + 16, cx.fonts.label, DIM, head);
        kit::centred(f, side, y + 50, cx.fonts.title, TEXT, &b[..n]);
        let mix = Rect::new(side.x, side.bottom() - 44, side.w, 44);
        kit::key(f, cx, mix, KeyState::Rest);
        kit::centred(f, mix, mix.y + 28, cx.fonts.ui, TEXT, b"Mix");
        key(mix, MIX);
    }
}

/// The light along a piece's edge.
const EDGE: u32 = kit::keep(0x70FF_FFFF);

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    /// The fewest moves back to whole, by trying them all, a move deeper
    /// each time: a mixed puzzle must always have a way.
    #[test]
    fn a_mixed_puzzle_can_always_be_solved_and_only_a_piece_beside_the_hole_moves() {
        use std::collections::{HashSet, VecDeque};
        let mut p = std::boxed::Box::new(Puzzle::NEW);
        assert!(p.solved());
        // Every arrangement its moves can reach from whole.
        let (mut seen, mut next) = (HashSet::new(), VecDeque::from([p.at]));
        while let Some(a) = next.pop_front() {
            if seen.insert(a) {
                for k in 0..9 {
                    p.at = a;
                    if p.push(k) {
                        next.push_back(p.at);
                    }
                }
            }
        }
        assert_eq!(seen.len(), 181_440, "half of 9!: the half that solves");
        p.at = Puzzle::NEW.at;
        for ms in 0..500 {
            p.press(MIX, ms * 7919);
            assert!(!p.solved() && seen.contains(&p.at));
        }
        // From whole, the hole last: 5 and 7 can move, the rest can't.
        for k in 0..9 {
            p.at = Puzzle::NEW.at;
            p.press(k, 5);
            assert_eq!(!p.solved(), k == 5 || k == 7, "{k}");
        }
    }
}
