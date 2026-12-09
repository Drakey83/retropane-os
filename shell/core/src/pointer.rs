//! A mouse's pointer (ADR-0033 P4, option A): a small arrow shows while
//! the mouse moves, fades when it rests, and goes at the first stylus
//! touch. The left button is a tap (held, a drag), the right button a
//! tap-and-hold, the wheel the D-pad's up and down. Every click reaches
//! the shell as the stylus's own strokes, so every screen and every
//! program works with a mouse unchanged. The arrow is the 2700G's
//! hardware cursor plane (proven on the X51v, run blend-0008 steps 16-21:
//! shown, moved, ARGB4444 with pixel alpha, a whole-plane alpha), so
//! moving it costs a register write and no redraw; its fade is that
//! plane alpha.
//!
//! Rule 0. Windows Mobile has no pointer at all (a mouse there clicks
//! where nothing shows); desktops move it 1:1 or by a curve made for a
//! 96 dpi monitor a hand's width wide. Ours is fitted to this panel: a
//! slow hand moves under a third of a pixel a count, so one count is
//! placeable (the sub-pixel rest kept, never dropped), and a quick flick
//! crosses all 480 pixels in about four centimetres of desk; the arrow
//! itself is drawn offline at compile time from its outline with 4 x 4
//! samples a pixel, its edges antialiased in the plane's own alpha.

/// The arrow picture's side in pixels: the cursor plane's 32 x 32 size
/// (`HCSIZE` code 3; its rows are 32 pixels long, run blend-0008 step 17).
pub const SIDE: usize = 32;

/// Still this long, the pointer starts to fade (ms).
pub const REST_MS: u32 = 2_000;
/// Its fade, from whole to gone (ms).
pub const FADE_MS: u32 = 300;
/// The right button's hold: longer than every program's tap-and-hold
/// (Notes and Classic wait 500 ms) so each sees a hold.
pub const HOLD_MS: u32 = 650;

/// Sub-pixel units a pixel.
const Q: i32 = 256;

/// The arrow's outline (pixels, its tip the hot spot at 0, 0).
const ARROW: [(i32, i32); 7] = [
    (1, 1),
    (1, 23),
    (7, 18),
    (11, 27),
    (15, 25),
    (11, 17),
    (18, 17),
];
/// The dark edge's width inside the outline (1/16 pixel).
const EDGE: i32 = 24;

/// Whether `(px, py)` (1/16 pixel) is inside the outline (even-odd).
const fn inside(px: i32, py: i32) -> bool {
    let mut i = 0;
    let mut j = ARROW.len() - 1;
    let mut odd = false;
    while i < ARROW.len() {
        let (xi, yi) = (ARROW[i].0 * 16, ARROW[i].1 * 16);
        let (xj, yj) = (ARROW[j].0 * 16, ARROW[j].1 * 16);
        if (yi > py) != (yj > py) {
            // the crossing's x against px, without a division
            let lhs = (px - xi) * (yj - yi);
            let rhs = (xj - xi) * (py - yi);
            if (yj > yi && lhs < rhs) || (yj < yi && lhs > rhs) {
                odd = !odd;
            }
        }
        j = i;
        i += 1;
    }
    odd
}

/// The squared distance (1/16 pixel squared) from `(px, py)` to the
/// outline's nearest edge.
const fn edge_d2(px: i32, py: i32) -> i64 {
    let mut best = i64::MAX;
    let mut i = 0;
    while i < ARROW.len() {
        let a = ARROW[i];
        let b = ARROW[(i + 1) % ARROW.len()];
        let (ax, ay) = (a.0 as i64 * 16, a.1 as i64 * 16);
        let (bx, by) = (b.0 as i64 * 16, b.1 as i64 * 16);
        let (dx, dy) = (bx - ax, by - ay);
        let (qx, qy) = (px as i64 - ax, py as i64 - ay);
        let len = dx * dx + dy * dy;
        let t = qx * dx + qy * dy;
        let d2 = if t <= 0 {
            qx * qx + qy * qy
        } else if t >= len {
            let (rx, ry) = (px as i64 - bx, py as i64 - by);
            rx * rx + ry * ry
        } else {
            let c = qx * dy - qy * dx;
            c * c / len
        };
        if d2 < best {
            best = d2;
        }
        i += 1;
    }
    best
}

/// One ARGB4444 pixel of the arrow: 16 samples, each inside the
/// outline either the dark edge or the white body; alpha the share
/// inside, colour their mean.
const fn pixel(x: usize, y: usize) -> u16 {
    let mut n = 0u32;
    let mut white = 0u32;
    let mut sy = 0;
    while sy < 4 {
        let mut sx = 0;
        while sx < 4 {
            let px = x as i32 * 16 + sx * 4 + 2;
            let py = y as i32 * 16 + sy * 4 + 2;
            if inside(px, py) {
                n += 1;
                if edge_d2(px, py) > (EDGE * EDGE) as i64 {
                    white += 1;
                }
            }
            sx += 1;
        }
        sy += 1;
    }
    if n == 0 {
        return 0;
    }
    let a = (n * 15 + 8) / 16;
    // the edge a deep blue-black (the glass look's ink), the body white
    let (r, g, b) = (
        mix(15, 1, white, n),
        mix(15, 2, white, n),
        mix(15, 3, white, n),
    );
    (a << 12 | r << 8 | g << 4 | b) as u16
}

/// `hi` for `white` of `n` samples, `lo` for the rest, rounded.
const fn mix(hi: u32, lo: u32, white: u32, n: u32) -> u32 {
    (hi * white + lo * (n - white) + n / 2) / n
}

/// The arrow, row by row, as the cursor plane reads it.
pub static PICTURE: [u16; SIDE * SIDE] = {
    let mut p = [0u16; SIDE * SIDE];
    let mut i = 0;
    while i < SIDE * SIDE {
        p[i] = pixel(i % SIDE, i / SIDE);
        i += 1;
    }
    p
};

/// The pointer's state.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pointer {
    /// Where its tip is (1/256 pixel).
    x: i32,
    y: i32,
    /// Shown since the last move (until a touch).
    shown: bool,
    /// When it last moved.
    moved_ms: u32,
    /// The buttons held at the last report.
    buttons: u32,
    /// A right button's hold under way: where, and when it lifts.
    hold: Option<(u16, u16, u32)>,
}

/// What a report asks the shell for, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stroke {
    /// The stylus down at the pointer.
    Down(u16, u16),
    /// The stylus moved while down (a drag).
    Move(u16, u16),
    /// The stylus up.
    Up(u16, u16),
    /// A wheel notch: the D-pad's up (`true`) or down.
    Wheel(bool),
}

/// The gain for a report that moved `speed` counts (1/256): under a
/// third of a pixel a count when slow, growing with speed to two.
const fn gain(speed: i32) -> i32 {
    let g = 64 + speed * 16;
    if g > 512 { 512 } else { g }
}

impl Pointer {
    /// A new pointer, hidden, in the screen's middle.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            x: (crate::W as i32 / 2) * Q,
            y: (crate::H as i32 / 2) * Q,
            shown: false,
            moved_ms: 0,
            buttons: 0,
            hold: None,
        }
    }

    /// The tip, in pixels.
    #[must_use]
    pub const fn at(&self) -> (u16, u16) {
        ((self.x / Q) as u16, (self.y / Q) as u16)
    }

    /// One mouse report: its motion, wheel and buttons, at `ms`; the
    /// strokes it makes go to `out`.
    pub fn report(
        &mut self,
        dx: i32,
        dy: i32,
        wheel: i32,
        buttons: u32,
        ms: u32,
        out: &mut impl FnMut(Stroke),
    ) {
        if dx != 0 || dy != 0 {
            let g = gain(dx.abs().max(dy.abs()));
            self.x = (self.x + dx * g).clamp(0, (i32::from(crate::W) - 1) * Q);
            self.y = (self.y + dy * g).clamp(0, (i32::from(crate::H) - 1) * Q);
            self.shown = true;
            self.moved_ms = ms;
        }
        let (x, y) = self.at();
        let pressed = buttons & !self.buttons;
        let released = self.buttons & !buttons;
        self.buttons = buttons;
        let left = self.buttons & 1 != 0;
        if self.hold.is_none() {
            if pressed & 1 != 0 {
                out(Stroke::Down(x, y));
            } else if left && (dx != 0 || dy != 0) {
                out(Stroke::Move(x, y));
            }
            if released & 1 != 0 {
                out(Stroke::Up(x, y));
            } else if pressed & 2 != 0 && !left {
                out(Stroke::Down(x, y));
                self.hold = Some((x, y, ms.wrapping_add(HOLD_MS)));
            }
        }
        for _ in 0..wheel.unsigned_abs().min(8) {
            out(Stroke::Wheel(wheel > 0));
        }
        if pressed != 0 || wheel != 0 {
            self.shown = true;
            self.moved_ms = ms;
        }
    }

    /// Time passing: a right button's hold lifts when it is due.
    pub fn tick(&mut self, ms: u32) -> Option<Stroke> {
        let (x, y, at) = self.hold?;
        if ms.wrapping_sub(at) as i32 >= 0 {
            self.hold = None;
            return Some(Stroke::Up(x, y));
        }
        None
    }

    /// The stylus touched: the pointer goes (a hold under way stays its
    /// own, lifting when due).
    pub const fn touched(&mut self) {
        self.shown = false;
    }

    /// Whether a right button's hold is under way.
    #[must_use]
    pub const fn holding(&self) -> bool {
        self.hold.is_some()
    }

    /// Where it shows at `ms` and its alpha (255 whole), or `None` gone.
    #[must_use]
    pub const fn shown(&self, ms: u32) -> Option<(u16, u16, u8)> {
        if !self.shown {
            return None;
        }
        let still = ms.wrapping_sub(self.moved_ms);
        let alpha = if self.hold.is_some() || self.buttons != 0 || still < REST_MS {
            255
        } else if still >= REST_MS + FADE_MS {
            return None;
        } else {
            255 - (still - REST_MS) * 255 / FADE_MS
        };
        let (x, y) = self.at();
        Some((x, y, alpha as u8))
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::{FADE_MS, HOLD_MS, PICTURE, Pointer, REST_MS, SIDE, Stroke};
    use std::vec::Vec;

    fn run(p: &mut Pointer, dx: i32, dy: i32, wheel: i32, b: u32, ms: u32) -> Vec<Stroke> {
        let mut v = Vec::new();
        p.report(dx, dy, wheel, b, ms, &mut |s| v.push(s));
        v
    }

    #[test]
    fn one_slow_count_is_under_a_third_of_a_pixel_and_never_lost() {
        let mut p = Pointer::new();
        let x0 = p.x;
        run(&mut p, 1, 0, 0, 0, 0);
        let step = p.x - x0;
        assert!(step > 0 && step * 3 < super::Q, "{step}");
        // twelve slow counts: the rest kept, so they add up
        for _ in 0..11 {
            run(&mut p, 1, 0, 0, 0, 0);
        }
        assert_eq!(p.x - x0, step * 12);
        assert!(p.at().0 > crate::W / 2 + 2);
    }

    #[test]
    fn a_quick_flick_of_four_centimetres_crosses_the_screen() {
        // 800 counts an inch: 4 cm is 1260 counts, in reports of 30
        let mut p = Pointer::new();
        for _ in 0..21 {
            run(&mut p, -30, 0, 0, 0, 0);
        }
        assert_eq!(p.at().0, 0, "at the left edge");
        for _ in 0..42 {
            run(&mut p, 30, 30, 0, 0, 0);
        }
        assert_eq!(p.at(), (crate::W - 1, crate::H - 1), "held at the corner");
    }

    #[test]
    fn the_left_button_taps_and_drags_as_the_stylus() {
        let mut p = Pointer::new();
        let (x, y) = p.at();
        assert_eq!(run(&mut p, 0, 0, 0, 1, 0), [Stroke::Down(x, y)]);
        assert_eq!(run(&mut p, 0, 0, 0, 0, 10), [Stroke::Up(x, y)]);
        run(&mut p, 0, 0, 0, 1, 20);
        let v = run(&mut p, 20, 0, 0, 1, 30);
        let (x2, _) = p.at();
        assert!(x2 > x);
        assert_eq!(v, [Stroke::Move(x2, y)]);
        assert_eq!(run(&mut p, 0, 0, 0, 0, 40), [Stroke::Up(x2, y)]);
        // moving with no button: no stroke
        assert!(run(&mut p, 5, 5, 0, 0, 50).is_empty());
    }

    #[test]
    fn the_right_button_is_a_tap_and_hold_that_lifts_by_itself() {
        let mut p = Pointer::new();
        let (x, y) = p.at();
        assert_eq!(run(&mut p, 0, 0, 0, 2, 1_000), [Stroke::Down(x, y)]);
        assert!(p.holding());
        // released early, moved, clicked again: the hold goes on as is
        assert!(run(&mut p, 9, 0, 0, 0, 1_100).is_empty());
        assert!(run(&mut p, 0, 0, 0, 1, 1_200).is_empty());
        assert_eq!(p.tick(1_000 + HOLD_MS - 1), None);
        assert_eq!(p.tick(1_000 + HOLD_MS), Some(Stroke::Up(x, y)));
        assert!(!p.holding());
        assert_eq!(p.tick(5_000), None);
    }

    #[test]
    fn the_wheel_is_the_dpads_up_and_down_a_notch_at_a_time() {
        let mut p = Pointer::new();
        assert_eq!(run(&mut p, 0, 0, 2, 0, 0), [Stroke::Wheel(true); 2]);
        assert_eq!(run(&mut p, 0, 0, -1, 0, 0), [Stroke::Wheel(false)]);
        assert_eq!(run(&mut p, 0, 0, 100, 0, 0).len(), 8, "a spin capped");
    }

    #[test]
    fn it_shows_on_moving_fades_at_rest_and_goes_at_a_touch() {
        let mut p = Pointer::new();
        assert_eq!(p.shown(0), None, "hidden until the mouse moves");
        run(&mut p, 3, 0, 0, 0, 1_000);
        let (_, _, a) = p.shown(1_000 + REST_MS - 1).unwrap();
        assert_eq!(a, 255);
        let (_, _, a) = p.shown(1_000 + REST_MS + FADE_MS / 2).unwrap();
        assert!((100..160).contains(&a), "{a}");
        assert_eq!(p.shown(1_000 + REST_MS + FADE_MS), None);
        // held down, it stays whole
        run(&mut p, 1, 0, 0, 1, 9_000);
        assert_eq!(p.shown(20_000).unwrap().2, 255);
        run(&mut p, 0, 0, 0, 0, 20_000);
        p.touched();
        assert_eq!(p.shown(20_001), None);
    }

    #[test]
    fn the_arrow_has_its_tip_at_the_hot_spot_a_white_body_and_a_dark_edge() {
        let px = |x: usize, y: usize| PICTURE[y * SIDE + x];
        let alpha = |c: u16| c >> 12;
        // the tip: the pixel at the hot spot (1, 1) partly covered
        assert!(alpha(px(1, 1)) > 0);
        assert_eq!(px(0, 0), 0);
        // the body white and opaque, its left edge dark and opaque
        assert_eq!(px(4, 14), 0xFFFF);
        assert_eq!(alpha(px(1, 12)), 15);
        assert!(px(1, 12) & 0x0FFF < 0x0444, "{:04X}", px(1, 12));
        // nothing past the outline: the far corners and right of the tail
        for (x, y) in [(31, 31), (31, 0), (0, 31), (20, 5), (17, 26)] {
            assert_eq!(px(x, y), 0, "({x}, {y})");
        }
        // every pixel's colour no brighter than white, alpha 0 when empty
        assert!(PICTURE.iter().all(|&c| alpha(c) > 0 || c == 0));
    }
}

/// The arrow as raw ARGB4444 for the owner's sheet (`RP_POINTER_DUMP` names
/// the file; run with `--ignored`).
#[cfg(test)]
#[test]
#[ignore = "writes a file for the owner's sheet"]
fn dump_picture() {
    extern crate std;
    let path = std::env::var("RP_POINTER_DUMP").unwrap_or_else(|_| "pointer.raw".into());
    let bytes: std::vec::Vec<u8> = PICTURE.iter().flat_map(|p| p.to_le_bytes()).collect();
    std::fs::write(path, bytes).unwrap();
}
