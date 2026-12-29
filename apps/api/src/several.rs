//! Choosing several people or notes at once (R692, design pick A,
//! 2026-12-26: docs/design/mockups/questions/q20-several.png).
//!
//! Iterate, don't imitate (rule 0): Windows Mobile 5's Contacts and Notes
//! showed the chosen rows inverted; Android and iOS put a new bar over the
//! page and a column of boxes that pushes every row aside. Ours: a name
//! held offers it, the person's own picture turns into the check, so no row
//! moves and nothing new is on the page, and the two softkeys become what
//! can be done, Cancel and Delete with the count. Everything else on the
//! page goes on working: the search, the letters, the tabs.

use crate::kit;
use crate::{Argb, Ctx, Frame, Pic, Rect};

/// How long a name is held before it is offered (ms).
pub const HOLD_MS: u32 = 500;
/// What the key and the menu's row say.
pub const WORDS: &[u8] = b"Select several";
/// The most chosen at once (Contacts' people in view; Notes has 24).
pub const MOST: usize = 48;

/// Who is chosen.
#[derive(Debug)]
pub struct Several {
    on: bool,
    /// Delete was pressed once.
    sure: bool,
    ids: [u32; MOST],
    n: usize,
    /// The check's disc, at the size of the picture it stands for.
    disc: Option<Pic>,
}

impl Several {
    /// Nothing being chosen.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            on: false,
            sure: false,
            ids: [0; MOST],
            n: 0,
            disc: None,
        }
    }

    /// Whether taps choose.
    #[must_use]
    pub const fn on(&self) -> bool {
        self.on
    }

    /// Choosing begins, with `id` chosen if one was held.
    pub fn start(&mut self, id: Option<u32>) {
        self.end();
        self.on = true;
        if let Some(id) = id {
            self.toggle(id);
        }
    }

    /// Done choosing.
    pub fn end(&mut self) {
        self.on = false;
        self.sure = false;
        self.n = 0;
    }

    /// The chosen.
    #[must_use]
    pub fn ids(&self) -> &[u32] {
        &self.ids[..self.n]
    }

    /// Whether `id` is chosen.
    #[must_use]
    pub fn has(&self, id: u32) -> bool {
        self.on && self.ids().contains(&id)
    }

    /// `id` chosen, or not any more.
    pub fn toggle(&mut self, id: u32) {
        self.sure = false;
        if let Some(at) = self.ids().iter().position(|&i| i == id) {
            self.n -= 1;
            self.ids[at] = self.ids[self.n];
        } else if self.n < MOST {
            self.ids[self.n] = id;
            self.n += 1;
        }
    }

    /// The Delete softkey: `true` the second time, as every Delete asks
    /// once more; nothing while nobody is chosen.
    pub fn delete(&mut self) -> bool {
        self.n > 0 && core::mem::replace(&mut self.sure, true)
    }

    /// The softkeys while choosing.
    #[must_use]
    pub fn softkeys(&self) -> (&'static str, &'static str) {
        let right = match (self.n, self.sure) {
            (0, _) => "",
            (_, true) => kit::TAP_AGAIN,
            (n, false) => {
                let word = &DELETE[n.min(MOST) - 1];
                let end = word.len() - usize::from(n < 10);
                core::str::from_utf8(&word[..end]).unwrap_or("Delete")
            }
        };
        ("Cancel", right)
    }

    /// Before a page draws: the check's disc, `size` across, made while
    /// choosing and given back after.
    pub fn ready(&mut self, cx: &Ctx, size: u16) {
        let Some(pics) = cx.pics else { return };
        if self.on && self.disc.is_none() {
            self.disc = pics.alloc(size, size);
            if let Some(p) = self.disc {
                pics.write(p, |px| paint_check(px, size));
            }
        } else if !self.on
            && let Some(p) = self.disc.take()
        {
            pics.free(p);
        }
    }

    /// The check at (x, y), `size` across.
    pub fn check(&self, f: &mut Frame, cx: &Ctx, x: u16, y: u16, size: u16) {
        if let Some(pic) = self.disc {
            f.push(crate::Cmd::Pic {
                x,
                y: y as i16,
                pic,
            });
        } else {
            // No picture's slot to be had: a lit key and the mark.
            let r = Rect::new(x, y, size, size);
            kit::key(f, cx, r, kit::KeyState::On);
            kit::centred(f, r, y + size / 2 + 6, cx.fonts.ui, kit::TEXT, b"v");
        }
    }
}

impl Default for Several {
    fn default() -> Self {
        Self::new()
    }
}

/// "Delete 1" to "Delete 48": a softkey's word outlives the program's
/// draw, so each is there from the start (432 bytes).
static DELETE: [[u8; 9]; MOST] = {
    let mut out = [*b"Delete   "; MOST];
    let mut k = 0;
    while k < MOST {
        let n = k as u8 + 1;
        if n < 10 {
            out[k][7] = b'0' + n;
        } else {
            out[k][7] = b'0' + n / 10;
            out[k][8] = b'0' + n % 10;
        }
        k += 1;
    }
    out
};

/// The key offered on a held row or sheet.
pub fn offer(f: &mut Frame, cx: &Ctx, r: Rect) {
    kit::key(f, cx, r, kit::KeyState::Down);
    kit::centred(f, r, r.y + r.h / 2 + 6, cx.fonts.ui, kit::TEXT, WORDS);
}

/// The check: a round blue gel lit from above, light at its rim, and a
/// white mark, as the picked picture has it (its colors read from it, the
/// same in both looks), at any size.
pub fn paint_check(px: &mut [Argb], size: u16) {
    const RIM: Argb = 0xFF9A_AEC6;
    const MARK: Argb = 0xFFFF_FFFF;
    /// (from, to) of the lit half and the deep one.
    const HALF: [(Argb, Argb); 2] = [(0xFF70_A2DC, 0xFF28_63B1), (0xFF10_4393, 0xFF3A_79C4)];
    kit::paint_disc(px, size, 0xFF00_0000, None);
    let s = i32::from(size);
    let half = (s / 2).max(1);
    // A pixel's middle, in 1/64 of a pixel of a disc 40 across.
    let at = |v: i32| (v * 2 + 1) * MID / s;
    for y in 0..s {
        let (a, b) = HALF[usize::from(y >= half)];
        let body = kit::mix(a, b, ((y % half) * 255 / half) as u8);
        for x in 0..s {
            let p = &mut px[(y * s + x) as usize];
            let alpha = *p >> 24;
            if alpha == 0 {
                continue;
            }
            let (cx, cy) = (at(x), at(y));
            let (dx, dy) = (cx - MID, cy - MID);
            // the rim: the disc's last pixel
            let inside = MID - 64 * 40 / s;
            let c = if dx * dx + dy * dy > inside * inside {
                RIM
            } else {
                // How far from the mark's two strokes: the mark, then half
                // a pixel either way its soft edge.
                let near = off(cx, cy, STROKES[0]).min(off(cx, cy, STROKES[1]));
                kit::mix(body, MARK, ((160 - near).clamp(0, 64) * 255 / 64) as u8)
            };
            *p = alpha << 24 | c & 0x00FF_FFFF;
        }
    }
}

/// The middle of a disc 40 across, in 1/64 of a pixel.
const MID: i32 = 20 * 64;

/// The mark's strokes (from x, y to x, y), there.
const STROKES: [[i32; 4]; 2] = [
    [12 * 64, 21 * 64, 17 * 64, 26 * 64],
    [17 * 64, 26 * 64, 28 * 64, 14 * 64],
];

/// How far (x, y) lies from a stroke.
fn off(x: i32, y: i32, [x0, y0, x1, y1]: [i32; 4]) -> i32 {
    let (dx, dy) = (x1 - x0, y1 - y0);
    let (px, py) = (x - x0, y - y0);
    // where along it, in 1/256 (within 23 bits: both under 2,560)
    let t = (((px * dx + py * dy) / 8) * 32 / ((dx * dx + dy * dy) / 8)).clamp(0, 32) * 8;
    let (ex, ey) = (px - dx * t / 256, py - dy * t / 256);
    (ex * ex + ey * ey).unsigned_abs().isqrt() as i32
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    #[test]
    fn the_softkey_counts_and_asks_once_more() {
        let mut s = Several::new();
        s.start(Some(7));
        assert_eq!(s.softkeys(), ("Cancel", "Delete 1"));
        for id in 100..100 + MOST as u32 - 1 {
            s.toggle(id);
        }
        assert_eq!(s.softkeys().1, "Delete 48");
        s.toggle(999);
        assert_eq!(s.ids().len(), MOST, "no more than it can say");
        for id in 100..100 + MOST as u32 - 10 {
            s.toggle(id);
        }
        assert_eq!(s.softkeys().1, "Delete 10");
        assert!(!s.delete(), "asked first");
        assert_eq!(s.softkeys().1, kit::TAP_AGAIN);
        s.toggle(7);
        assert_eq!(s.softkeys().1, "Delete 9", "another choice unasks it");
        assert!(!s.delete() && s.delete());
        s.end();
        assert!(!s.on() && !s.has(7) && !s.delete());
    }

    /// The picture's: blue in two halves, a white mark, clear corners.
    #[test]
    fn the_check_is_the_picked_one_at_both_sizes() {
        for size in [24u16, 40] {
            let s = usize::from(size);
            let mut px = std::vec![0u32; s * s];
            paint_check(&mut px, size);
            let at = |x: usize, y: usize| px[y * s / 40 * s + x * s / 40];
            assert_eq!(at(0, 0) >> 24, 0);
            assert_eq!(at(17, 25), 0xFFFF_FFFF, "{size}");
            assert_eq!(at(23, 20), 0xFFFF_FFFF, "{size}");
            let (up, low) = (at(7, 17) & 255, at(7, 22) & 255);
            assert!(up > low, "{size}: {up:X} over {low:X}");
        }
    }
}
