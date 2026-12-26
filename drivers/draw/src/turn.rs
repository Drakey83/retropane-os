//! The record's label turned (the black-glass Music page, R708; the plan
//! in docs/research/music-player.md "Only the label turns").
//!
//! Iterate, don't imitate (rule 0): a phone player turns its whole disc
//! picture (a GPU rotation of a big texture each frame, glints and all,
//! which a real record never does: its light stays where the lamp is).
//! The grooves look the same at every angle, so ours bakes the vinyl and
//! its glints once and turns only the label, the album's cover cut round:
//! [`SIDE`] x [`SIDE`] pixels made each frame by nearest-pixel lookup
//! through a sine table made offline, integers only (the OS image has no
//! floats), about 4,100 pixels a frame.

/// The label's side in pixels (a 32-bit picture: [`rp_app::kit`]'s 64 px
/// class).
pub const SIDE: usize = 64;

/// sin(i * pi / 128) * 32767 for i in 0..=64: a quarter turn in 64 steps
/// (computed offline in Python, `round(math.sin(i * math.pi / 128) *
/// 32767)`), so a whole turn is 256 steps.
const QUARTER: [i32; 65] = [
    0, 804, 1608, 2410, 3212, 4011, 4808, 5602, 6393, 7179, 7962, 8739, 9512, 10278, 11039, 11793,
    12539, 13279, 14010, 14732, 15446, 16151, 16846, 17530, 18204, 18868, 19519, 20159, 20787,
    21403, 22005, 22594, 23170, 23731, 24279, 24811, 25329, 25832, 26319, 26790, 27245, 27683,
    28105, 28510, 28898, 29268, 29621, 29956, 30273, 30571, 30852, 31113, 31356, 31580, 31785,
    31971, 32137, 32285, 32412, 32521, 32609, 32678, 32728, 32757, 32767,
];

/// sin of `a` 256ths of a turn, times 32767.
fn sin(a: u8) -> i32 {
    let i = usize::from(a & 63);
    match a >> 6 {
        0 => QUARTER[i],
        1 => QUARTER[64 - i],
        2 => -QUARTER[i],
        _ => -QUARTER[64 - i],
    }
}

/// cos of `a` 256ths of a turn, times 32767.
fn cos(a: u8) -> i32 {
    sin(a.wrapping_add(64))
}

/// Outside the label or in its hole: nothing drawn.
const NONE: u8 = u8::MAX;

/// How each pixel of a quarter of the label is lit, the same at every turn:
/// (its darkening in 256ths, 0 to 90, or [`NONE`]; its alpha),
/// worked out by the compiler. Each frame did it again for every pixel, a
/// square root by division included, on a CPU with no divide.
const LIT: [[(u8, u8); SIDE / 2]; SIDE / 2] = {
    let mut t = [[(NONE, 0u8); SIDE / 2]; SIDE / 2];
    let half = (SIDE as i32) * 8;
    let hole = half / 11;
    let rim = half - half * 3 / 40;
    let mut i = 0;
    while i < SIDE * SIDE / 4 {
        let (x, y) = (i % (SIDE / 2), i / (SIDE / 2));
        let (dx, dy) = (x as i32 * 16 + 8, y as i32 * 16 + 8);
        let r2 = dx * dx + dy * dy;
        if r2 < half * half && r2 >= hole * hole {
            let r = isqrt(r2 as u32) as i32;
            // Pressed in: 35% darker over its outer 3/40.
            let past = if r > rim { r - rim } else { 0 };
            let dark = past * 90 / (half - rim);
            // A pixel of soft edge, outside and round the hole.
            let edge = if half - r < r - hole {
                half - r
            } else {
                r - hole
            };
            let edge = if edge > 16 { 16 } else { edge };
            t[y][x] = (
                if dark > 90 { 90 } else { dark } as u8,
                (edge * 255 / 16) as u8,
            );
        }
        i += 1;
    }
    t
};

/// The label turned `a` 256ths of a turn into `out` ([`SIDE`] x [`SIDE`]
/// ARGB, rows [`SIDE`] apart), from a square picture `src_side` pixels
/// across whose pixel (x, y) `src` gives as RGB. Round: outside the
/// circle see-through, its edge a pixel of soft alpha; darker toward its
/// rim as if pressed into the vinyl; the spindle's hole in its middle.
pub fn label(a: u8, src_side: usize, src: impl Fn(usize, usize) -> u32, out: &mut [u32]) {
    let (s, c) = (sin(a), cos(a));
    // Coordinates in 16ths of a pixel from the label's middle.
    let half = (SIDE as i32) * 8;
    for (y, row) in out
        .as_chunks_mut::<SIDE>()
        .0
        .iter_mut()
        .take(SIDE)
        .enumerate()
    {
        let dy = (y as i32) * 16 + 8 - half;
        let mid = |k: usize| k.max(SIDE - 1 - k) - SIDE / 2;
        let lit = &LIT[mid(y)];
        for (x, px) in row.iter_mut().enumerate() {
            let dx = (x as i32) * 16 + 8 - half;
            let (dark, alpha) = lit[mid(x)];
            if dark == NONE {
                *px = 0;
                continue;
            }
            // The source pixel under it, turned back.
            let rx = (dx * c + dy * s) >> 15;
            let ry = (-dx * s + dy * c) >> 15;
            let fx = ((rx + half) * src_side as i32 / (2 * half)).clamp(0, src_side as i32 - 1);
            let fy = ((ry + half) * src_side as i32 / (2 * half)).clamp(0, src_side as i32 - 1);
            let rgb = src(fx as usize, fy as usize);
            let k = 256 - i32::from(dark);
            let ch = |v: u32| (((v & 0xFF) as i32 * k) >> 8) as u32;
            let rgb = (ch(rgb >> 16) << 16) | (ch(rgb >> 8) << 8) | ch(rgb);
            *px = u32::from(alpha) << 24 | rgb;
        }
    }
}

/// The integer square root (Newton's way from above).
const fn isqrt(n: u32) -> u32 {
    if n < 2 {
        return n;
    }
    let mut x = n;
    let mut y = x.div_ceil(2);
    while y < x {
        x = y;
        y = (x + n / x) / 2;
    }
    x
}

/// The label's recipe ([`crate::pics::Pics::recipe`], R926): turned `a`,
/// from a cover `n` texels a side (a [`crate::Cmd::Pic16`], its key the
/// recipe's second word), or `n` 0: [`band`]s from the second word's color
/// to the third's (0 there: one color). The
/// owner 2026-12-20: the screen capture "definitely doesn't handle the
/// music hero animation correctly at all": the label, renewed every frame,
/// was 16 KB of picture a frame, the recorder's whole share, so the
/// hero's frames waited on it. As a recipe it is a few bytes.
#[must_use]
pub const fn recipe(a: u8, n: u16) -> u32 {
    4 | (a as u32) << 8 | (n as u32) << 16
}

/// [`recipe`]'s turn and cover side back; `None`: not a label's.
#[must_use]
pub const fn of_recipe(r: u32) -> Option<(u8, u16)> {
    if r & 0xFF != 4 {
        return None;
    }
    Some(((r >> 8) as u8, (r >> 16) as u16))
}

/// The label from its recipe `r` and `b` (the cover's words, two RGB565
/// pixels a word, when `n` isn't 0; else `b` the two colors) into `out`
/// ([`SIDE`] x [`SIDE`]): the words the app made; `None` when the cover
/// or `out` is the wrong size.
pub fn from_recipe(r: u32, b: (u32, u32), cover: Option<&[u32]>, out: &mut [u32]) -> Option<()> {
    let (a, n) = of_recipe(r)?;
    if out.len() < SIDE * SIDE {
        return None;
    }
    if n == 0 {
        if b.1 == 0 {
            label(a, 1, |_, _| b.0, out);
        } else {
            // the bands made once, not a mix a pixel
            let bands: [u32; 8] = core::array::from_fn(|t| band(b, t as u32));
            label(a, 8, |_, y| bands[y & 7], out);
        }
        return Some(());
    }
    let px = cover?;
    let n = usize::from(n);
    if px.len() < n / 2 * n {
        return None;
    }
    label(
        a,
        n,
        |cx, cy| rgb_of_565((px[cy * (n / 2) + cx / 2] >> (16 * (cx & 1))) as u16),
        out,
    );
    Some(())
}

/// The made sleeves' two colors: a station's tiles by its group (0 to 7),
/// then a song's with no cover. No two begin with the same color, so the
/// first alone names its pair ([`partner`]).
pub const PAIRS: [(u32, u32); 9] = [
    (0xFFDB_42A8, 0xFF29_9EDB),
    (0xFF1A_295C, 0xFFDB_9433),
    (0xFF1F_334D, 0xFF9E_BDDB),
    (0xFF57_3D75, 0xFFF0_9E85),
    (0xFF1A_0F4D, 0xFF33_DBC7),
    (0xFF8F_4D1F, 0xFFF0_CC75),
    (0xFF9E_141A, 0xFF33_3847),
    (0xFFF5_851A, 0xFFCC_2452),
    (0xFF3A_2E5C, 0xFF8A_7CB8),
];

/// The second color of the pair ([`PAIRS`]) `first` begins, 0 if none
/// does. R1101 (the owner, 2026-12-24: "not all the music hero animation
/// seem to show up in the recording but i think they showed up on the
/// device ... its around the radio tests"): an app program's call carries
/// a recipe's first two words alone, so a recording has the label's first
/// color, and its turning bands played back as one flat color.
#[must_use]
pub fn partner(first: u32) -> u32 {
    PAIRS.iter().find(|p| p.0 == first).map_or(0, |p| p.1)
}

/// Band `t` of eight from color `a` to `b`: a sleeve's and a label's where
/// there is no cover (R1059: one flat color turned looks still).
#[must_use]
pub fn band((a, b): (u32, u32), t: u32) -> u32 {
    let c = |s: u32| {
        let (x, y) = ((a >> s) & 0xFF, (b >> s) & 0xFF);
        (x * (7 - t) + y * t) / 7
    };
    0xFF00_0000 | c(16) << 16 | c(8) << 8 | c(0)
}

/// An RGB565 pixel as RGB.
#[must_use]
pub fn rgb_of_565(p: u16) -> u32 {
    let (r, g, b) = (
        u32::from(p >> 11),
        u32::from((p >> 5) & 63),
        u32::from(p & 31),
    );
    ((r << 3 | r >> 2) << 16) | ((g << 2 | g >> 4) << 8) | (b << 3 | b >> 2)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec;

    #[test]
    fn the_sine_table_is_a_whole_turn() {
        assert_eq!((sin(0), sin(64), sin(128), sin(192)), (0, 32767, 0, -32767));
        assert_eq!((cos(0), cos(64), cos(128)), (32767, 0, -32767));
        for a in 0..=255u8 {
            let (s, c) = (i64::from(sin(a)), i64::from(cos(a)));
            let one = s * s + c * c;
            assert!((one - 32767 * 32767).abs() < 32767 * 4, "step {a}");
        }
    }

    /// A picture with each quarter its own color: turned, the quarters go
    /// round with it.
    #[test]
    fn the_label_turns_its_picture_and_is_round() {
        let quarters = |x: usize, y: usize| match (x < 48, y < 48) {
            (true, true) => 0xFF_00_00,
            (false, true) => 0x00_FF_00,
            (true, false) => 0x00_00_FF,
            (false, false) => 0xFF_FF_FF,
        };
        let mut out = vec![0u32; SIDE * SIDE];
        label(0, 96, quarters, &mut out);
        let at = |o: &[u32], x: usize, y: usize| o[y * SIDE + x] & 0xFF_FF_FF;
        // unturned: red top left, green top right
        assert_eq!(at(&out, 20, 20), 0xFF_00_00);
        assert_eq!(at(&out, 44, 20), 0x00_FF_00);
        // round: the corners and the hole see-through, the inside solid
        assert_eq!(out[0] >> 24, 0);
        assert_eq!(out[SIDE * SIDE - 1] >> 24, 0);
        assert_eq!(out[32 * SIDE + 32] >> 24, 0, "the spindle's hole");
        assert_eq!(out[20 * SIDE + 20] >> 24, 255);
        // a quarter turn on: what was top left is now top right
        label(64, 96, quarters, &mut out);
        assert_eq!(at(&out, 44, 20), 0xFF_00_00);
        assert_eq!(at(&out, 44, 44), 0x00_FF_00);
        // a half turn: top left shows the bottom right's white
        label(128, 96, quarters, &mut out);
        assert_eq!(at(&out, 20, 20), 0xFF_FF_FF);
    }

    /// [`label`] as it was until kit 21, all of it worked out each frame.
    fn label_the_long_way(a: u8, n: usize, src: impl Fn(usize, usize) -> u32, out: &mut [u32]) {
        let (s, c) = (sin(a), cos(a));
        let half = (SIDE as i32) * 8;
        let hole = half / 11;
        let rim = half - half * 3 / 40;
        for (i, px) in out.iter_mut().enumerate() {
            let dx = ((i % SIDE) as i32) * 16 + 8 - half;
            let dy = ((i / SIDE) as i32) * 16 + 8 - half;
            let r2 = dx * dx + dy * dy;
            if r2 >= half * half || r2 < hole * hole {
                *px = 0;
                continue;
            }
            let rx = (dx * c + dy * s) >> 15;
            let ry = (-dx * s + dy * c) >> 15;
            let fx = ((rx + half) * n as i32 / (2 * half)).clamp(0, n as i32 - 1);
            let fy = ((ry + half) * n as i32 / (2 * half)).clamp(0, n as i32 - 1);
            let rgb = src(fx as usize, fy as usize);
            let r = isqrt(r2 as u32) as i32;
            let k = 256 - (((r - rim).max(0) * 90) / (half - rim)).min(90);
            let ch = |v: u32| (((v & 0xFF) as i32 * k) >> 8) as u32;
            let dark = (ch(rgb >> 16) << 16) | (ch(rgb >> 8) << 8) | ch(rgb);
            let edge = (half - r).min(r - hole).clamp(0, 16) as u32;
            *px = (edge * 255 / 16) << 24 | dark;
        }
    }

    #[test]
    fn the_label_lit_from_its_table_is_the_same_at_every_turn() {
        let src = |x: usize, y: usize| (x as u32 * 0x02_0503) ^ (y as u32 * 0x07_0211) & 0xFF_FFFF;
        let (mut new, mut old) = (vec![1u32; SIDE * SIDE], vec![2u32; SIDE * SIDE]);
        for n in [1, 8, 96, 176] {
            for a in 0..=255 {
                label(a, n, src, &mut new);
                label_the_long_way(a, n, src, &mut old);
                assert_eq!(new, old, "turn {a}, from {n}");
            }
        }
    }

    #[test]
    fn the_rim_is_pressed_darker() {
        let mut out = vec![0u32; SIDE * SIDE];
        label(0, 96, |_, _| 0xC8_C8_C8, &mut out);
        let mid = out[32 * SIDE + 16] & 0xFF;
        let rim = out[32 * SIDE] & 0xFF;
        assert_eq!(mid, 0xC8);
        assert!(rim < mid * 3 / 4, "rim {rim} mid {mid}");
    }

    #[test]
    fn rgb565_widens_to_full_range() {
        assert_eq!(rgb_of_565(0xFFFF), 0xFF_FF_FF);
        assert_eq!(rgb_of_565(0), 0);
        assert_eq!(rgb_of_565(0xF800), 0xFF_00_00);
    }
}
