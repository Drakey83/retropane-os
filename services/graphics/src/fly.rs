//! The app switcher's front card flying off as Today fades in (R1197, the
//! moving mock-up the decision was to, 2026-12-26: 0.3 s in all, both at
//! once).
//!
//! **Rule 0.** Phones draw every card and the home screen again in each of
//! those frames, mixed on the GPU. On the 2700G that is a full-screen
//! blended layer over the stack, past a frame, and while the 3D core draws
//! no plane may read outside the safe region (ADR-0034 amendment P), so
//! Today can't fade in over a stack still drawn in 3D. Ours stops the core
//! as the stylus lifts: Today's kept picture is on the graphics plane by
//! one engine copy, the stack's last picture on the video plane over it,
//! its alpha falling a register a refresh, and the card moves inside that
//! picture by one engine copy of itself upward and a strip of what it lay
//! on. Both start in the blanking and run down the rows several times as
//! fast as the scan (~5 us a row against 26), so it never shows half a
//! step, with no second buffer. The one thing drawn in 3D is what lies
//! under the card, once.
//!
//! The curve is the carousel's spring (critically damped, `w = 5.83 / 0.25`
//! a second) solved offline for the two things that vary, the way to go and
//! the speed at the lift, so the device does no exponent.

use rp_draw::Rect;

/// The fade's and the flight's length, us.
pub const FLY_US: u32 = 300_000;
/// How far up the card is on its way to, rows.
const FAR: u64 = 300;
/// Its speed at the start, of the stylus's as it lifted (tenths).
const TAKES: u64 = 3;

/// `1 - (1 + w t) e^-wt` at 32nds of [`FLY_US`], in 1/65,536ths.
const PLACE: [u16; 33] = [
    0, 1356, 4706, 9216, 14300, 19559, 24729, 29641, 34197, 38348, 42078, 45391, 48307, 50855,
    53067, 54976, 56616, 58019, 59215, 60231, 61092, 61819, 62432, 62948, 63380, 63743, 64046,
    64299, 64511, 64686, 64833, 64954, 65055,
];
/// `t e^-wt` there, in 2^-21 s.
const SPEED: [u16; 33] = [
    0, 15800, 25394, 30611, 32800, 32948, 31774, 29790, 27360, 24735, 22086, 19524, 17116, 14901,
    12896, 11104, 9518, 8127, 6915, 5866, 4962, 4187, 3525, 2962, 2484, 2079, 1738, 1450, 1208,
    1006, 836, 694, 576,
];

/// How many rows up the card is `t` us after the lift, let go at `v` rows a
/// second.
#[must_use]
pub fn risen(t: u32, v: u32) -> u16 {
    let at = u64::from(t.min(FLY_US)) * 32 * 256 / u64::from(FLY_US);
    let (k, f) = ((at >> 8) as usize, at & 255);
    let of = |c: &[u16; 33]| {
        let (a, b) = (u64::from(c[k]), u64::from(c[(k + 1).min(32)]));
        // (the second falls past its top)
        (a * (256 - f) + b * f) >> 8
    };
    let v = u64::from(v.min(10_000)) * TAKES / 10;
    (((of(&PLACE) * FAR) >> 16) + ((of(&SPEED) * v) >> 21)) as u16
}

/// A flight: the card as it is in the picture now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Fly {
    /// What of the card shows, in the fading picture.
    card: Rect,
    /// The picture's top row a card may show in (below the title bar).
    top: u16,
    /// Rows it has risen.
    up: u16,
    /// The stylus's speed as it lifted, rows a second, up.
    v: u32,
    /// The picture of what lies under it: its address and its stride, its
    /// first pixel the one under `from`.
    pub under: (u32, u32),
    from: (u16, u16),
}

/// A step's copies: the card's rows up (to, and the row they come from) and
/// the strip it left (where, and the place in the picture under it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Moves {
    pub card: Option<(Rect, u16)>,
    pub strip: Rect,
    pub under: (u16, u16),
}

impl Fly {
    pub const fn new(card: Rect, top: u16, v: u32, under: (u32, u32)) -> Self {
        Self {
            card,
            top,
            up: 0,
            v,
            under,
            from: (card.x, card.y),
        }
    }

    /// On to `t` us into the fade: what to copy, `None` when it hasn't moved by a row or
    /// has gone.
    pub fn step(&mut self, t: u32) -> Option<Moves> {
        let c = self.card;
        // (never back: near the end a fast one's curve turns)
        let up = risen(t, self.v).max(self.up);
        let by = up - self.up;
        if by == 0 || c.h == 0 {
            return None;
        }
        self.up = up;
        let foot = c.bottom();
        // its foot rises by all of it, its top no further than the area's
        let new_foot = foot.saturating_sub(by).max(self.top);
        let y = c.y.saturating_sub(by).max(self.top);
        let to = Rect::new(c.x, y, c.w, new_foot.saturating_sub(y));
        self.card = to;
        let strip = Rect::new(c.x, new_foot.max(c.y), c.w, foot - new_foot.max(c.y));
        Some(Moves {
            // (the rows that land on `y` are `by` lower now)
            card: (to.h > 0).then_some((to, y + by)),
            strip,
            under: (c.x - self.from.0, strip.y - self.from.1),
        })
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use std::{vec, vec::Vec};

    use super::*;

    /// The mock-up's own spring, step by step.
    fn spring(t: f64, v: f64) -> f64 {
        let w = 5.83 / 0.25;
        300.0 - (300.0 + (w * 300.0 - v * 0.3) * t) * (-w * t).exp()
    }

    #[test]
    fn the_curve_is_the_mock_up_s_to_a_row() {
        for v in [0, 1_000, 2_000, 5_000] {
            for t in (0..=FLY_US).step_by(1_000) {
                let want = spring(f64::from(t) / 1e6, f64::from(v));
                let got = f64::from(risen(t, v));
                assert!((got - want).abs() < 3.0, "{v} at {t}: {got}, not {want}");
            }
        }
    }

    /// Each step's copies, done row by row downward as the engine does them,
    /// leave the card moved whole and what it lay on where it was.
    #[test]
    fn the_copies_move_the_card_and_uncover_what_is_under_it() {
        const W: usize = 48;
        const H: usize = 640;
        for (y, h, v) in [
            (136u16, 376u16, 1_400u32),
            (36, 564, 1_000),
            (60, 380, 6_000),
        ] {
            let card = Rect::new(8, y, 32, h);
            let ground = |x: usize, y: usize| 1_000_000 + (y * W + x) as u32;
            let face = |x: usize, y: usize| (y * W + x) as u32;
            let mut px: Vec<u32> = vec![0; W * H];
            for (i, p) in px.iter_mut().enumerate() {
                let (x, y) = (i % W, i / W);
                *p = if card.contains_point(x as u16, y as u16) {
                    face(x - 8, y - usize::from(card.y))
                } else {
                    ground(x, y)
                };
            }
            let mut f = Fly::new(card, 36, v, (0, 0));
            let mut now = 0u32;
            while now < FLY_US + 40_000 {
                now += 16_600;
                if let Some(m) = f.step(now) {
                    if let Some((to, from)) = m.card {
                        assert!(from > to.y && from + to.h <= 600);
                        for r in 0..usize::from(to.h) {
                            let (a, b) = (usize::from(from) + r, usize::from(to.y) + r);
                            px.copy_within(a * W + 8..a * W + 40, b * W + 8);
                        }
                    }
                    for r in 0..usize::from(m.strip.h) {
                        for x in 0..usize::from(m.strip.w) {
                            // the picture under it, from its own first pixel
                            let (sx, sy) = (usize::from(m.under.0) + x, usize::from(m.under.1) + r);
                            px[(usize::from(m.strip.y) + r) * W + 8 + x] =
                                ground(8 + sx, usize::from(card.y) + sy);
                        }
                    }
                }
                let up = i32::from(risen(now, v).max(f.up));
                for (i, &p) in px.iter().enumerate() {
                    let (x, y) = (i % W, (i / W) as i32);
                    let row = y - (i32::from(card.y) - up);
                    let on = (8..40).contains(&x)
                        && (36..600).contains(&y)
                        && (0..i32::from(card.h)).contains(&row);
                    let want = if on {
                        face(x - 8, row as usize)
                    } else {
                        ground(x, y as usize)
                    };
                    assert_eq!(p, want, "({x}, {y}) {up} rows up, from {y}");
                }
            }
        }
    }
}
