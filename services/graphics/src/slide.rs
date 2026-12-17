//! A moving list slid by the display (R524, docs/design/list-3d-compose.md):
//! its rows once in an ARGB4444 picture on the page layer, the backdrop
//! still behind them on the screen, and of that only what turned repainted.
//!
//! Rule 0. A scrolled layer is kept in tiles made again as they leave the
//! window (Core Animation's, Android's), each joined to the next by the GPU
//! that blends them. The display here reads one straight run of rows and
//! joins nothing, so ours keeps every row twice, [`RING`] apart: whatever
//! the offset, the window's rows lie in one run, and a list of any length
//! slides with nothing ever moved or started over.

use rp_draw::Rect;

use crate::compose::Piece;

/// Rows the picture holds before they come round again (a window is at most
/// this tall).
pub const RING: usize = 512;
/// The picture's rows: each content row twice.
pub const ROWS: usize = 2 * RING;

/// The picture's two rows for content row `row`.
#[must_use]
pub const fn places(row: i32) -> [usize; 2] {
    let at = row.rem_euclid(RING as i32) as usize;
    [at, at + RING]
}

/// The picture's row a window from content row `first` starts at: it and
/// the [`RING`] after it are the rows from `first` on.
#[must_use]
pub const fn start(first: i32) -> u16 {
    first.rem_euclid(RING as i32) as u16
}

/// Content row `row`'s pixels as the picture has them, two to a word. The
/// dither goes by the row's place in the list, so it rides with it.
pub fn pack(row: i32, px: &[u32], out: &mut [u32]) {
    let y = row.rem_euclid(4) as usize;
    for (i, (p, o)) in px.as_chunks::<2>().0.iter().zip(out).enumerate() {
        let q = |k: usize| u32::from(rp_gfx::layer::to_4444_dithered(p[k], 2 * i + k, y));
        *o = q(0) | q(1) << 16;
    }
}

/// Pieces of glass side by side on one row, at most.
const ACROSS: usize = 4;
/// A row's ends of glass: glass from each even one to the next.
type Ends = ([i32; 2 * ACROSS], usize);

/// Where the glass begins and ends on screen row `y`; `None`: more pieces
/// than [`ACROSS`].
fn ends(pieces: &[Piece], y: i32) -> Option<Ends> {
    let (mut e, mut n) = ([0; 2 * ACROSS], 0);
    for (a, b) in pieces.iter().filter_map(|p| p.span(y)) {
        if n + 2 > e.len() {
            return None;
        }
        // (kept in order across)
        let mut at = n;
        while at > 0 && e[at - 2] > a {
            (e[at], e[at + 1]) = (e[at - 2], e[at - 1]);
            at -= 2;
        }
        (e[at], e[at + 1]) = (a, b);
        n += 2;
    }
    Some((e, n))
}

/// What lies behind the rows in `area` and is not as it was when the glass
/// was `was`: each part, and whether it is glass now (the lit backdrop goes
/// there; the plain one otherwise). `false`: not to be told so (too much
/// glass across one row), and the area is to be painted whole.
pub fn turned(was: &[Piece], now: &[Piece], area: Rect, mut each: impl FnMut(Rect, bool)) -> bool {
    /// Parts of a row that turned, at most.
    const PARTS: usize = 4 * ACROSS;
    let (x0, x1) = (i32::from(area.x), i32::from(area.right()));
    // (the parts still open: from, to, lit; since which row)
    let mut open = [(0i32, 0i32, false); PARTS];
    let (mut n, mut since) = (0usize, 0i32);
    for y in i32::from(area.y)..=i32::from(area.bottom()) {
        let (mut row, mut k) = ([(0, 0, false); PARTS], 0);
        if y < i32::from(area.bottom()) {
            let (Some((a, an)), Some((b, bn))) = (ends(was, y), ends(now, y)) else {
                return false;
            };
            // across both rows' ends in order: where one has glass and the
            // other none
            let (mut i, mut j, mut x) = (0, 0, x0);
            while x < x1 {
                let next = |e: &[i32], at: usize, n: usize| if at < n { e[at] } else { x1 };
                let to = next(&a, i, an).min(next(&b, j, bn)).clamp(x, x1);
                if to > x && i % 2 != j % 2 {
                    let Some(r) = row.get_mut(k) else {
                        return false;
                    };
                    (*r, k) = ((x, to, j % 2 == 1), k + 1);
                }
                i += usize::from(i < an && a[i] <= to);
                j += usize::from(j < bn && b[j] <= to);
                if to == x1 {
                    break;
                }
                x = to;
            }
        }
        if row[..k] == open[..n] && y < i32::from(area.bottom()) {
            continue;
        }
        for &(a, b, lit) in &open[..n] {
            each(
                Rect::new(a as u16, since as u16, (b - a) as u16, (y - since) as u16),
                lit,
            );
        }
        (open, n, since) = (row, k, y);
    }
    true
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec;
    use std::vec::Vec;

    const AREA: Rect = Rect::new(0, 100, 480, 400);

    /// A card's three pieces, as `compose::lit_pieces` makes them.
    fn card(x0: i16, x1: i16, y0: i16, y1: i16) -> Vec<Piece> {
        [
            (y0, y0 + 6, x0 + 6, -1),
            (y0 + 6, y1 - 6, x0, 0),
            (y1 - 6, y1, x0, 1),
        ]
        .into_iter()
        .map(|(a, b, l, s)| Piece::of((a, b), (l, x0 + x1 - l), s))
        .collect()
    }

    fn list(by: i16, tall: i16, two: bool) -> Vec<Piece> {
        (0..40)
            .map(|k| k * (tall + 5) - by)
            .filter(|y| *y > 100 && y + tall < 500)
            .flat_map(|y| {
                let mut v = card(8, if two { 230 } else { 472 }, y, y + tall);
                if two {
                    v.extend(card(240, 472, y, y + tall));
                }
                v
            })
            .collect()
    }

    /// A piece's span is the pixels it covers, on every row.
    #[test]
    fn a_span_is_what_the_piece_covers() {
        for p in card(8, 472, 120, 166) {
            for y in 110..180 {
                let (a, b) = p.span(y).unwrap_or((0, 0));
                for x in 0..480 {
                    assert_eq!(p.covers(x, y), x >= a && x < b, "{p:?} {x} {y}");
                }
            }
        }
    }

    /// What is told turns the old picture into the new one exactly: nothing
    /// missed, nothing told that hadn't turned, nothing twice.
    #[test]
    fn only_what_turned_is_told_and_all_of_it() {
        for (two, tall) in [(false, 45), (false, 12), (true, 60)] {
            let mut was = Vec::new();
            for by in [0i16, 0, 1, 7, 37, 30, -12, 200] {
                let now = list(by, tall, two);
                let lit = |p: &[Piece], x, y| p.iter().any(|p| p.covers(x, y));
                let mut told = vec![None; 480 * 640];
                let mut n = 0;
                assert!(turned(&was, &now, AREA, |r, on| {
                    n += 1;
                    for y in r.y..r.bottom() as u16 {
                        for x in r.x..r.right() as u16 {
                            let t = &mut told[usize::from(y) * 480 + usize::from(x)];
                            assert_eq!(*t, None, "{x} {y} twice");
                            *t = Some(on);
                        }
                    }
                }));
                for y in 0..640i32 {
                    for x in 0..480i32 {
                        let (a, b) = (lit(&was, x, y), lit(&now, x, y));
                        let want = ((100..500).contains(&y) && a != b).then_some(b);
                        assert_eq!(told[(y * 480 + x) as usize], want, "{by} {x} {y}");
                    }
                }
                std::println!("{two} {tall} by {by}: {n} parts");
                was = now;
            }
        }
    }

    /// Five pieces across a row: said, not told wrong.
    #[test]
    fn too_much_glass_across_is_said() {
        let now: Vec<Piece> = (0..5)
            .flat_map(|k| card(k * 90, k * 90 + 80, 120, 160))
            .collect();
        assert!(!turned(&[], &now, AREA, |_, _| {}));
    }

    /// Any window's rows lie in one run, whatever was scrolled, and each is
    /// its row's pixels with its own dither.
    #[test]
    fn a_window_is_one_run_of_the_picture() {
        let mut pic = vec![0u32; ROWS];
        for first in [-700, -513, -1, 0, 1, 300, 511, 512, 5000] {
            for row in first..first + RING as i32 {
                for p in places(row) {
                    pic[p] = row as u32;
                }
            }
            let at = usize::from(start(first));
            for k in 0..RING {
                assert_eq!(pic[at + k], (first + k as i32) as u32, "{first} {k}");
            }
        }
        let px = [0xFF80_4020, 0x8012_3456, 0x0000_0000, 0x33FF_FFFF];
        for row in [-3, 0, 6] {
            let mut out = [0; 2];
            pack(row, &px, &mut out);
            for (x, p) in px.iter().enumerate() {
                let want = rp_gfx::layer::to_4444_dithered(*p, x, row.rem_euclid(4) as usize);
                assert_eq!((out[x / 2] >> (16 * (x % 2))) as u16, want);
            }
        }
    }
}
