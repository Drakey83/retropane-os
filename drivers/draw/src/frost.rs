//! Frost: the wallpaper blurred once, read under Aero glass (the owner's
//! sign-off of 2026-12-04, docs/design/spb-pages.md SPB-7b).
//!
//! Iterate, don't imitate (rule 0): Vista's DWM blurred what lay behind
//! every glass window with a pixel shader each frame; the textbook keeps a
//! full-size blurred copy and filters it at full size. The 2700G has no
//! shader, and a blur holds no fine detail, so ours blurs a small copy:
//! each 8 x 8 block of the wallpaper averaged into one cell (60 x 80, 19
//! KB), three box passes over the cells (about a Gaussian of 11 px), then
//! read back at the screen's size by bilinear steps with a 4 x 4 ordered
//! dither into RGB565, so a sunset's gradient does not band. Made once a
//! wallpaper change (64x less work than blurring at full size); the
//! renderer copies it under Aero panels as it copies the wallpaper, so a
//! frame costs nothing more.

/// The cells' size in screen pixels.
pub const CELL: usize = 8;
/// The screen's size.
pub const W: usize = 480;
/// See [`W`].
pub const H: usize = 640;
/// The small copy's columns.
pub const FW: usize = W / CELL;
/// The small copy's rows.
pub const FH: usize = H / CELL;
/// Words of the small copy (one `0x00RRGGBB` a cell).
pub const WORDS: usize = FW * FH;
/// The box passes and their radius in cells.
const PASSES: usize = 3;
const RADIUS: usize = 1;

/// The 4 x 4 ordered dither's thresholds (Bayer's), 0-15.
const BAYER: [[u32; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

fn ch(c: u32, s: u32) -> u32 {
    (c >> s) & 0xFF
}

/// Makes the small copy from the wallpaper (`px(x, y)`: its pixel as
/// `0x00RRGGBB`): block means, then the box passes.
pub fn make(small: &mut [u32; WORDS], mut px: impl FnMut(usize, usize) -> u32) {
    for cy in 0..FH {
        for cx in 0..FW {
            let mut sum = [0u32; 3];
            for y in cy * CELL..cy * CELL + CELL {
                for x in cx * CELL..cx * CELL + CELL {
                    let c = px(x, y);
                    sum[0] += ch(c, 16);
                    sum[1] += ch(c, 8);
                    sum[2] += ch(c, 0);
                }
            }
            let n = (CELL * CELL) as u32;
            let m = |v: u32| (v + n / 2) / n;
            small[cy * FW + cx] = m(sum[0]) << 16 | m(sum[1]) << 8 | m(sum[2]);
        }
    }
    blur(small);
}

/// The box passes over the small copy, its cells already the blocks'
/// means (a caller that reads the wallpaper row by row sums the blocks as
/// it goes: `rp-today`'s `wallpaper_rows`).
pub fn blur(small: &mut [u32; WORDS]) {
    for _ in 0..PASSES {
        blur_line(small, FW, 1, FH, FW);
        blur_line(small, FH, FW, FW, 1);
    }
}

/// One box pass along every line of `n` cells `step` apart; `lines`
/// lines, each starting `next` after the last. The ends are held (the
/// edge cell repeated), so the frame's edges keep their colour.
fn blur_line(c: &mut [u32; WORDS], n: usize, step: usize, lines: usize, next: usize) {
    let mut line = [0u32; if FW > FH { FW } else { FH }];
    let d = (2 * RADIUS + 1) as u32;
    for l in 0..lines {
        let at = |k: usize| l * next + k * step;
        for (k, v) in line.iter_mut().enumerate().take(n) {
            *v = c[at(k)];
        }
        for k in 0..n {
            let mut sum = [0u32; 3];
            for j in 0..=2 * RADIUS {
                let v = line[(k + j).saturating_sub(RADIUS).min(n - 1)];
                sum[0] += ch(v, 16);
                sum[1] += ch(v, 8);
                sum[2] += ch(v, 0);
            }
            let m = |v: u32| (v + d / 2) / d;
            c[at(k)] = m(sum[0]) << 16 | m(sum[1]) << 8 | m(sum[2]);
        }
    }
}

/// Row `y` of the frost at the screen's size, RGB565: the small copy read
/// by bilinear steps (cell centres at `CELL / 2`), then dithered.
pub fn row(small: &[u32; WORDS], y: usize, out: &mut [u16; W]) {
    // Positions in 1/256 of a cell, the cell's centre at its middle pixel.
    let pos = |p: usize, n: usize| -> (usize, usize, u32) {
        let v = (p * 256 + 128) / CELL;
        let v = v.saturating_sub(128);
        let i = (v >> 8).min(n - 1);
        (i, (i + 1).min(n - 1), (v & 0xFF) as u32)
    };
    let (y0, y1, fy) = pos(y, FH);
    let b = BAYER[y & 3];
    for (x, o) in out.iter_mut().enumerate() {
        let (x0, x1, fx) = pos(x, FW);
        let at = |cy: usize, cx: usize| small[cy * FW + cx];
        let (a, bb, c, d) = (at(y0, x0), at(y0, x1), at(y1, x0), at(y1, x1));
        // A channel at 8 bits plus 16 of fraction.
        let mix = |s: u32| {
            let top = ch(a, s) * (256 - fx) + ch(bb, s) * fx;
            let bottom = ch(c, s) * (256 - fx) + ch(d, s) * fx;
            top * (256 - fy) + bottom * fy
        };
        let t = b[x & 3] * 2 + 1; // in 1/32 of a step
        let q = |v: u32, max: u32| ((v / 255 * max + (t << 11)) >> 16).min(max);
        let r = q(mix(16), 31);
        let g = q(mix(8), 63);
        let bl = q(mix(0), 31);
        *o = (r << 11 | g << 5 | bl) as u16;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb(p: u16) -> (u32, u32, u32) {
        let p = u32::from(p);
        (
            (p >> 11) * 255 / 31,
            ((p >> 5) & 63) * 255 / 63,
            (p & 31) * 255 / 31,
        )
    }

    #[test]
    fn a_flat_wallpaper_frosts_to_its_own_colour_on_average() {
        let mut small = [0; WORDS];
        make(&mut small, |_, _| 0x00C0_6020);
        assert!(small.iter().all(|&c| c == 0x00C0_6020));
        let mut sum = (0, 0, 0);
        let mut out = [0; W];
        for y in 0..4 {
            row(&small, y, &mut out);
            for &p in &out {
                let (r, g, b) = rgb(p);
                sum = (sum.0 + r, sum.1 + g, sum.2 + b);
            }
        }
        let n = (4 * W) as u32;
        let (r, g, b) = (sum.0 / n, sum.1 / n, sum.2 / n);
        assert!(
            r.abs_diff(0xC0) <= 2 && g.abs_diff(0x60) <= 2 && b.abs_diff(0x20) <= 2,
            "{r} {g} {b}"
        );
    }

    #[test]
    fn a_hard_edge_becomes_a_soft_ramp_with_no_jump() {
        // Black left half, white right half.
        let mut small = [0; WORDS];
        make(&mut small, |x, _| if x < W / 2 { 0 } else { 0x00FF_FFFF });
        let mut out = [0; W];
        row(&small, 320, &mut out);
        let g: std::vec::Vec<u32> = out.iter().map(|&p| rgb(p).1).collect();
        // Far from the edge: the halves' own colours.
        assert!(g[0] < 8 && g[W - 1] > 247);
        // Across the edge: a ramp tens of pixels wide, each step small.
        let span = g.iter().filter(|&&v| v > 16 && v < 239).count();
        assert!(span > 24, "ramp {span} px");
        for k in 1..W {
            assert!(
                g[k].abs_diff(g[k - 1]) <= 20,
                "a jump at {k}: {} to {}",
                g[k - 1],
                g[k]
            );
        }
    }

    #[test]
    fn the_corners_and_edges_hold_their_colour() {
        let mut small = [0; WORDS];
        make(&mut small, |x, y| {
            if x < 8 && y < 8 {
                0x00FF_0000
            } else {
                0x0000_00FF
            }
        });
        let mut out = [0; W];
        row(&small, H - 1, &mut out);
        assert!(rgb(out[W - 1]).2 > 240);
    }
}
