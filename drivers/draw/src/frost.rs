//! Frost: the wallpaper blurred once, read under Aero glass (the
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

/// Vista's glass streaks, lit into the frost (SPB-7c): soft diagonal
/// bands of light, a pixel's at `x + 0.55 y` (screen pixels). Three
/// waves of unequal width, as the signed-off mock-up
/// (`tools/mockups/spb_aero.py`), computed offline (the X51v has no FPU
/// for `sin`) at 65% of white at most: under the dark glass's 80% they
/// show as the mock-up's ~13% light; white words over them stay near
/// 7:1 on a black wallpaper (a white one is white already). Fixed to
/// the screen as Vista's were to the window: Today's panels don't move.
pub const STREAKS: [u8; 833] = [
    42, 53, 60, 60, 53, 42, 30, 20, 13, 9, 8, 9, 10, 11, 13, 16, 19, 22, 26, 31, 36, 42, 48, 55,
    63, 71, 79, 87, 95, 103, 111, 118, 124, 129, 134, 138, 140, 141, 142, 141, 139, 136, 133, 129,
    124, 119, 114, 109, 104, 100, 96, 92, 90, 91, 95, 103, 113, 125, 134, 137, 133, 124, 112, 101,
    92, 86, 84, 83, 82, 83, 83, 83, 83, 83, 83, 82, 82, 81, 81, 80, 80, 79, 78, 77, 76, 75, 74, 73,
    71, 70, 69, 67, 66, 64, 63, 61, 59, 58, 56, 54, 53, 51, 49, 47, 45, 44, 42, 40, 40, 40, 43, 49,
    58, 69, 79, 84, 83, 75, 62, 48, 36, 27, 21, 17, 15, 14, 13, 12, 11, 10, 9, 8, 7, 7, 6, 5, 5, 4,
    4, 3, 3, 3, 2, 2, 2, 1, 1, 1, 1, 1, 1, 0, 0, 0, 1, 1, 1, 2, 3, 4, 6, 8, 11, 14, 18, 24, 32, 43,
    58, 76, 95, 112, 122, 126, 123, 117, 110, 104, 101, 100, 100, 100, 98, 96, 93, 89, 84, 79, 73,
    66, 60, 53, 46, 40, 34, 28, 23, 19, 15, 12, 9, 6, 5, 3, 2, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 1, 3, 7, 14, 25, 38, 49, 57, 58, 52, 41, 28, 17, 9, 4, 1, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 2, 4, 10, 19, 31, 43, 53, 58, 56, 47, 35, 23, 13, 6, 2, 1, 0, 0, 0, 0, 0, 1, 1, 2, 2, 3, 5,
    7, 9, 12, 16, 20, 24, 29, 35, 41, 48, 54, 61, 68, 74, 80, 85, 90, 94, 97, 99, 99, 99, 98, 95,
    91, 87, 82, 76, 70, 64, 59, 56, 57, 61, 68, 74, 77, 75, 66, 52, 37, 23, 13, 7, 3, 1, 1, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 2, 2, 2, 2,
    3, 3, 4, 4, 5, 7, 10, 16, 25, 37, 51, 62, 68, 68, 61, 50, 39, 30, 24, 21, 20, 21, 22, 24, 25,
    27, 28, 30, 32, 33, 35, 37, 38, 40, 42, 44, 45, 47, 49, 51, 52, 54, 56, 57, 59, 61, 62, 64, 66,
    67, 68, 70, 71, 73, 74, 75, 76, 77, 79, 80, 82, 84, 87, 93, 103, 116, 131, 147, 160, 168, 168,
    164, 157, 152, 149, 150, 153, 157, 162, 166, 169, 172, 173, 173, 172, 170, 167, 162, 157, 151,
    144, 136, 128, 120, 111, 103, 95, 87, 80, 73, 67, 61, 56, 51, 47, 44, 40, 38, 35, 33, 31, 29,
    28, 26, 24, 23, 22, 21, 20, 21, 25, 32, 42, 54, 64, 68, 67, 58, 46, 33, 21, 13, 8, 6, 5, 4, 3,
    3, 3, 2, 2, 2, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 1, 2, 6, 12, 22, 34, 46, 55, 58, 54, 44, 32, 20, 11, 5, 2, 1, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 1, 1, 1, 2, 3, 5, 7, 9, 12, 16, 20, 24, 29, 35, 41, 48, 54, 61, 67, 74, 80, 85,
    90, 94, 97, 99, 99, 99, 98, 96, 95, 95, 98, 103, 109, 114, 114, 107, 94, 76, 58, 41, 29, 20,
    14, 10, 8, 6, 4, 3, 2, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 2, 5, 11, 21, 33, 45, 54, 58, 55, 45, 33, 21, 12, 5, 2, 1, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 1, 3, 8, 16, 27, 40, 53, 61, 63, 59, 51, 41, 34, 30, 30, 33, 38, 44, 51,
    57, 64, 71, 77, 83, 88, 92, 96, 98, 100, 100, 99, 97, 94, 91, 86, 81, 75, 69, 62, 56, 50, 44,
    38, 33, 29, 25, 21, 19, 17, 15, 14, 14, 13, 14, 14, 15, 16, 19, 23, 30, 40, 53, 67, 79, 84, 83,
    76, 66, 55, 47, 42, 40, 40, 41, 43, 45, 47, 48, 50, 52, 54, 55, 57, 59, 60, 62, 64, 65, 67, 68,
    69, 71, 72, 73, 75, 76, 77, 78, 79, 79, 80, 81, 81,
];

/// The streaks as the light look draws them: a quarter of [`STREAKS`]
/// (R542, the pick 2026-12-05, "C: quarter", from four strengths on
/// Settings and Calendar). Rendered through the image's own paths
/// (2026-12-06), a light screen with none, a quarter and the full streaks
/// is 39.2 / 39.5 / 40.3% of white's light (Settings) and 37.0 / 37.3 /
/// 38.0% (Calendar's agenda): inside R234's band for low vision (34-49%)
/// at every strength, the streaks a small part of the light. Computed
/// when the image is built: no multiply a pixel, the same code path as
/// the dark look's.
pub const STREAKS_LIGHT: [u8; 833] = quarter(STREAKS);

/// `t` at a quarter of its strength, rounded.
const fn quarter(t: [u8; 833]) -> [u8; 833] {
    let mut o = [0; 833];
    let mut i = 0;
    while i < o.len() {
        o[i] = ((t[i] as u16 + 2) / 4) as u8;
        i += 1;
    }
    o
}

/// Which strength the streaks are lit at: the dark look's ([`STREAKS`])
/// or the light look's ([`STREAKS_LIGHT`]), times the user's streak
/// strength (System's Streaks slider, R560: 50 the approved art, 0 none,
/// 100 twice it). The frame carries it (`Frame::streak_look`), so every
/// renderer lights the same glass alike.
///
/// Iterate, don't imitate (rule 0): Vista drew its streaks into the glass
/// texture, one strength, no setting; a table a strength would be 833
/// bytes each. Ours scales the look's one table by a gain at the lookup
/// (one multiply a lit pixel, none at the approved strength), so any
/// strength costs no memory and is the same everywhere it is drawn.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Streaks {
    table: &'static [u8; 833],
    light: bool,
    /// The share's gain, 256 = the table's own.
    gain: u16,
}

/// The table gain of strength `s` (0-100; 50 the table's own).
const fn gain(s: u8) -> u16 {
    let s = if s > 100 { 100 } else { s };
    (s as u16 * 256 + 25) / 50
}

impl Streaks {
    /// The dark look's streaks.
    pub const DARK: Self = Self {
        table: &STREAKS,
        light: false,
        gain: 256,
    };
    /// The light look's streaks.
    pub const LIGHT: Self = Self {
        table: &STREAKS_LIGHT,
        light: true,
        gain: 256,
    };

    /// The streaks of the light look when `light`, else the dark look's.
    #[must_use]
    pub const fn of(light: bool) -> Self {
        if light { Self::LIGHT } else { Self::DARK }
    }

    /// These streaks at strength `s` (0-100; 50 the approved art).
    #[must_use]
    pub const fn at_strength(self, s: u8) -> Self {
        Self {
            gain: gain(s),
            ..self
        }
    }

    /// The strength (0-100) these streaks are lit at.
    #[must_use]
    pub const fn strength(self) -> u8 {
        ((self.gain as u32 * 50 + 128) / 256) as u8
    }

    /// Whether these are the light look's streaks.
    #[must_use]
    pub const fn is_light(self) -> bool {
        self.light
    }

    /// The share of white at screen pixel (`x`, `y`), 0-255.
    #[inline]
    #[must_use]
    pub fn at(self, x: usize, y: usize) -> u8 {
        self.share(x + y * 11 / 20)
    }

    /// The share at `at` (`x + y * 11 / 20`).
    #[inline]
    fn share(self, at: usize) -> u8 {
        let v = self.table[at.min(STREAKS.len() - 1)];
        if self.gain == 256 {
            v
        } else {
            ((u32::from(v) * u32::from(self.gain)) >> 8).min(255) as u8
        }
    }
}

impl core::fmt::Debug for Streaks {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(if self.light {
            "Streaks::LIGHT"
        } else {
            "Streaks::DARK"
        })?;
        match self.strength() {
            50 => Ok(()),
            n => write!(f, " at {n}"),
        }
    }
}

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

/// The darkest and the lightest of `cells`, as greys (Rec. 709's weights
/// over 256: what a word's contrast goes by).
#[must_use]
pub fn shades(cells: &[u32]) -> (u8, u8) {
    cells.iter().fold((255, 0), |(lo, hi), &c| {
        let g = ((ch(c, 16) * 54 + ch(c, 8) * 183 + ch(c, 0) * 19) >> 8) as u8;
        (lo.min(g), hi.max(g))
    })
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
/// by bilinear steps (cell centres at `CELL / 2`), lit by Vista's streaks
/// (`streaks`, the look's) when some, then dithered.
///
/// R616 (backlog rank 1): the vertical step is done once a cell column
/// (the two cells above and below each channel blended by `fy`), so a
/// pixel only blends across: 6 multiplies a pixel instead of 12, and the
/// streak's row offset once a row. Bit-exact with blending across then
/// down: `(A(256-fx) + B fx)(256-fy) + (C(256-fx) + D fx) fy` and
/// `(A(256-fy) + C fy)(256-fx) + (B(256-fy) + D fy) fx` are the same
/// integers, with no rounding between the steps (guard test
/// `the_row_is_the_per_pixel_bilinear_s_exactly`). The emulator's split
/// put the frost's write at 94 of a wallpaper load's 257 ms.
#[inline(never)]
pub fn row(small: &[u32; WORDS], y: usize, streaks: Option<Streaks>, out: &mut [u16; W]) {
    let (y0, y1, fy) = pos(y, FH);
    let b = BAYER[y & 3];
    let mut col = [[0u32; 3]; FW];
    for (cx, c) in col.iter_mut().enumerate() {
        let (top, bottom) = (small[y0 * FW + cx], small[y1 * FW + cx]);
        for (k, s) in [16u32, 8, 0].into_iter().enumerate() {
            c[k] = ch(top, s) * (256 - fy) + ch(bottom, s) * fy;
        }
    }
    let off = y * 11 / 20;
    // No streaks: gain 0 lights nothing, one path for both.
    let s = streaks.unwrap_or(Streaks {
        gain: 0,
        ..Streaks::DARK
    });
    // Between two cell centres a channel moves by the same step a pixel,
    // so a pixel adds where it multiplied; a run is from one centre to the
    // next (the first starts before the screen, clamped to its own cell).
    let mut x = 0;
    while x < W {
        let (x0, x1, fx) = pos(x, FW);
        let (left, right) = (&col[x0], &col[x1]);
        let edge = x < CELL / 2;
        let run = if edge { CELL / 2 } else { CELL.min(W - x) };
        let first = |k: usize| left[k] * (256 - fx) + right[k] * fx;
        let step = |k: usize| {
            if edge {
                0
            } else {
                right[k]
                    .wrapping_sub(left[k])
                    .wrapping_mul(256 / CELL as u32)
            }
        };
        let (mut r, mut g, mut bl) = (first(0), first(1), first(2));
        let (dr, dg, db) = (step(0), step(1), step(2));
        for (i, o) in out[x..x + run].iter_mut().enumerate() {
            let t = (b[(x + i) & 3] * 2 + 1) << 11; // in 1/32 of a step
            // No clamp: d255(v) <= 65536 and the dither < 65536, so <= max.
            let q = |v: u32, max: u32| (d255(v) * max + t) >> 16;
            // The streak's light: toward white by its share, at 8 + 16
            // bits; where it is 0 (much of the screen) nothing to add.
            let k = u32::from(s.share(x + i + off));
            let (mut lr, mut lg, mut lb) = (r, g, bl);
            if k != 0 {
                let lit = |v: u32| v + d255((255 << 16) - v) * k;
                (lr, lg, lb) = (lit(r), lit(g), lit(bl));
            }
            *o = (q(lr, 31) << 11 | q(lg, 63) << 5 | q(lb, 31)) as u16;
            r = r.wrapping_add(dr);
            g = g.wrapping_add(dg);
            bl = bl.wrapping_add(db);
        }
        x += run;
    }
}

/// `x / 255`, exact for every `u32`, as one multiply (what the compiler
/// makes of `/ 255` for speed, kept whatever the build's mode).
fn d255(x: u32) -> u32 {
    ((u64::from(x) * 0x8080_8081) >> 39) as u32
}

/// A screen position `p` in a small copy of `n` cells: the cell before it,
/// the one after (both inside), and the fraction between them in 1/256
/// (cell centres at their middle pixel).
fn pos(p: usize, n: usize) -> (usize, usize, u32) {
    let v = (p * 256 + 128) / CELL;
    let v = v.saturating_sub(128);
    let i = (v >> 8).min(n - 1);
    (i, (i + 1).min(n - 1), (v & 0xFF) as u32)
}

/// Screen pixel (`x`, `y`) of RGB565 `p` lit by Vista's streaks as the
/// frost lights them ([`row`]): the glass's streaks over a picture that is
/// not the wallpaper (an app's backdrop under its window's glass, the run
/// of 2026-12-05).
#[must_use]
pub fn streaked(p: u16, x: usize, y: usize, s: Streaks) -> u16 {
    let k = u32::from(s.at(x, y));
    let lit = |v: u32, max: u32| v + ((max - v) * k + 127) / 255;
    let p = u32::from(p);
    (lit(p >> 11, 31) << 11 | lit((p >> 5) & 63, 63) << 5 | lit(p & 31, 31)) as u16
}

/// A straight-alpha ARGB pixel `p` of a layer drawn over a picture (the
/// page layer over an app's backdrop, or an opaque floor) changed so that
/// what shows is the picture under it lit by the streaks at screen pixel
/// (`x`, `y`), as [`streaked`] lights the GPU's twin (R509: the CPU's
/// glass the GPU's in every window). Exact for any picture under it: with
/// the streak's share `k`, `p` over (`s` lit toward white by `k`) equals
/// (alpha `a + (1 - a) k`, colour `(a p + (1 - a) k white) / that`) over
/// `s`. An opaque pixel hides the picture, so it stays as it is; clear
/// becomes white at alpha `k`. (A pixel that *is* the picture: [`lit`].)
#[must_use]
pub fn streak_argb(p: u32, x: usize, y: usize, s: Streaks) -> u32 {
    let k = u32::from(s.at(x, y));
    if k == 0 {
        return p;
    }
    let a = p >> 24;
    // In 255ths: a' = a + (255 - a) k / 255.
    let rest = (255 - a) * k; // (1 - a) k, in 255^2
    let a2 = (a * 255 + rest + 127) / 255;
    if a2 == 0 {
        return p;
    }
    let ch = |shift: u32| {
        let c = (p >> shift) & 0xFF;
        // (a c + (1 - a) k 255) / a', all in 255ths.
        let num = a * c * 255 + rest * 255;
        (num / 255 + a2 / 2) / a2
    };
    a2.min(255) << 24 | ch(16).min(255) << 16 | ch(8).min(255) << 8 | ch(0).min(255)
}

/// ARGB pixel `p` lit toward white by the streaks at screen pixel (`x`,
/// `y`), its alpha kept: [`streaked`] at 8 bits a channel, for a picture
/// under the glass held at 32 bits (the CPU's floor, R509).
#[must_use]
pub fn lit(p: u32, x: usize, y: usize, s: Streaks) -> u32 {
    let k = u32::from(s.at(x, y));
    let ch = |s: u32| {
        let v = (p >> s) & 0xFF;
        (v + ((255 - v) * k + 127) / 255) << s
    };
    p & 0xFF00_0000 | ch(16) | ch(8) | ch(0)
}

/// Row `y` of an RGB565 picture lit by Vista's streaks ([`STREAKS`]) as
/// [`row`] lights the frost: toward white by the streak's share, dithered
/// again where it is lit, left exactly as it is where no streak falls.
/// For glass over something that is not the wallpaper (an app's window
/// backdrop: 2026-12-05): the same light, at the same place on the
/// screen, under every glass panel.
pub fn light(y: usize, px: &mut [u16], s: Streaks) {
    let (base, b) = (y * 11 / 20, BAYER[y & 3]);
    for (x, o) in px.iter_mut().enumerate().take(W) {
        *o = lit_at(s.share(base + x), b[x & 3], *o);
    }
}

/// [`light`] on a row packed two pixels a word (the low half first), in
/// place: the image paints an app's backdrop a pair of rows at a time into
/// the 2700G's memory and lights the same words for its second copy
/// (nothing more on its stack).
pub fn light_packed(y: usize, words: &mut [u32], s: Streaks) {
    let (base, b) = (y * 11 / 20, BAYER[y & 3]);
    for (i, w) in words.iter_mut().enumerate().take(W / 2) {
        let x = 2 * i;
        let (j, k) = (s.share(base + x), s.share(base + x + 1));
        if j | k == 0 {
            // (between two streaks: as it is)
            continue;
        }
        let lo = lit_at(j, b[x & 3], *w as u16);
        let hi = lit_at(k, b[(x + 1) & 3], (*w >> 16) as u16);
        *w = u32::from(lo) | u32::from(hi) << 16;
    }
}

/// The words of [`light_flat`]'s line.
pub const FLAT_LINE: usize = (H * 11 / 20 + W) / 2 + 1;

/// Where a row of a picture of one color lies in its kind's line
/// ([`light_flat`]): the kind (0-15) and its first word; [`W`]` / 2` words
/// from there are the row.
#[must_use]
pub const fn flat_row(y: usize) -> (usize, usize) {
    let base = y * 11 / 20;
    ((base & 3) << 2 | y & 3, base / 2)
}

/// [`light_packed`] for a picture of one color (`four`: its rows' dither,
/// `[y & 3][x & 3]`), every row of `kind` at once ([`flat_row`]).
///
/// The streaks lean: a row down is the row above moved along the same table.
/// So all rows with the same dither and the same place in it are pieces of
/// one line, and 16 lines (13,000 pixels) are the whole 307,200.
pub fn light_flat(kind: usize, four: &[[u16; 4]; 4], s: Streaks, line: &mut [u32; FLAT_LINE]) {
    let (y, base) = (kind & 3, kind >> 2 & 3);
    let (p, b) = (&four[y], BAYER[y]);
    let at = |i: usize| {
        let x = i.wrapping_sub(base) & 3;
        u32::from(lit_at(s.share(i), b[x], p[x]))
    };
    for (i, w) in line.iter_mut().enumerate() {
        let i = 2 * i + (base & 1);
        *w = at(i) | at(i + 1) << 16;
    }
}

/// A pixel under a streak of share `k` (0-255), `t` its dither threshold
/// (0..= 15): each channel toward its full value by the streak's share. In
/// the channel's own bits (three multiplies a pixel, no divide: the X51v
/// paints 307,200 of these as an app opens; the first version widened to
/// 24 bits and divided, 175 ms in the emulator's count).
#[inline]
fn lit_at(k: u8, t: u32, p: u16) -> u16 {
    let k = u32::from(k);
    if k == 0 {
        return p;
    }
    let p = u32::from(p);
    let (r, g, b) = (p >> 11, (p >> 5) & 0x3F, p & 0x1F);
    // (max - c) * k / 255, rounded by the dither's threshold: k of 255 as
    // k * 257 of 65,536, the threshold in sixteenths of a step.
    let k = k * 257;
    let d = t << 12 | 0x800;
    let up = |c: u32, max: u32| c + (((max - c) * k + d) >> 16);
    (up(r, 31) << 11 | up(g, 63) << 5 | up(b, 31)) as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every row of a picture of one color is the piece of its kind's line
    /// said to be it, for both looks' streaks, a strength of its own and
    /// colors from black to white, each pixel as [`light_packed`] lights it.
    #[test]
    fn a_flat_picture_s_lit_rows_are_pieces_of_sixteen_lines() {
        for s in [Streaks::DARK, Streaks::LIGHT, Streaks::DARK.at_strength(83)] {
            for c in [0u16, 0x1234, 0x7BEF, 0xFFFF] {
                let four: [[u16; 4]; 4] = core::array::from_fn(|y| {
                    core::array::from_fn(|x| c ^ u16::from(BAYER[y][x] > 7))
                });
                let mut seen = 0;
                for kind in 0..16 {
                    let mut line = [0; FLAT_LINE];
                    light_flat(kind, &four, s, &mut line);
                    for y in (0..H).filter(|y| flat_row(*y).0 == kind) {
                        let p = four[y & 3].map(u32::from);
                        let mut want = [0; W / 2];
                        for (i, w) in want.iter_mut().enumerate() {
                            *w = p[(2 * i) & 3] | p[(2 * i + 1) & 3] << 16;
                        }
                        light_packed(y, &mut want, s);
                        let at = flat_row(y).1;
                        assert!(line[at..at + W / 2] == want, "row {y}, {c:#x}");
                        seen += 1;
                    }
                }
                assert_eq!(seen, H);
            }
        }
    }

    /// The frost's row as it was before R616, pixel by pixel (four cells
    /// read and blended across then down at each pixel): the reference
    /// the faster [`row`] must equal.
    fn row_per_pixel(small: &[u32; WORDS], y: usize, streaks: Option<Streaks>, out: &mut [u16; W]) {
        let (y0, y1, fy) = pos(y, FH);
        let b = BAYER[y & 3];
        for (x, o) in out.iter_mut().enumerate() {
            let (x0, x1, fx) = pos(x, FW);
            let at = |cy: usize, cx: usize| small[cy * FW + cx];
            let (a, bb, c, d) = (at(y0, x0), at(y0, x1), at(y1, x0), at(y1, x1));
            let mix = |s: u32| {
                let top = ch(a, s) * (256 - fx) + ch(bb, s) * fx;
                let bottom = ch(c, s) * (256 - fx) + ch(d, s) * fx;
                top * (256 - fy) + bottom * fy
            };
            let t = b[x & 3] * 2 + 1;
            let q = |v: u32, max: u32| ((v / 255 * max + (t << 11)) >> 16).min(max);
            let k = streaks.map_or(0, |s| u32::from(s.at(x, y)));
            let lit = |v: u32| v + ((255 << 16) - v) / 255 * k;
            let r = q(lit(mix(16)), 31);
            let g = q(lit(mix(8)), 63);
            let bl = q(lit(mix(0)), 31);
            *o = (r << 11 | g << 5 | bl) as u16;
        }
    }

    /// R616: the row with the vertical step once a column equals the
    /// per-pixel bilinear's bit for bit, on every row of the screen, for
    /// small copies of extremes (all 0, all 255, a 0/255 checker) and
    /// noise, with no streaks, either look's, and a look at another
    /// strength (the gain's own rounding).
    #[test]
    fn the_row_is_the_per_pixel_bilinear_s_exactly() {
        let mut seed = 0x1234_5678u32;
        let mut noise = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            seed >> 8 & 0x00FF_FFFF
        };
        let mut smalls: Vec<[u32; WORDS]> = vec![[0; WORDS], [0x00FF_FFFF; WORDS]];
        let mut checker = [0u32; WORDS];
        for (i, c) in checker.iter_mut().enumerate() {
            *c = if (i % FW + i / FW).is_multiple_of(2) {
                0x00FF_FFFF
            } else {
                0
            };
        }
        smalls.push(checker);
        for _ in 0..2 {
            let mut n = [0u32; WORDS];
            n.iter_mut().for_each(|c| *c = noise());
            smalls.push(n);
        }
        let looks = [
            None,
            Some(Streaks::DARK),
            Some(Streaks::LIGHT),
            Some(Streaks::DARK.at_strength(73)),
        ];
        let (mut got, mut want) = ([0u16; W], [0u16; W]);
        for small in &smalls {
            for look in looks {
                for y in 0..H {
                    row(small, y, look, &mut got);
                    row_per_pixel(small, y, look, &mut want);
                    assert_eq!(got, want, "row {y}, look {look:?}");
                }
            }
        }
    }

    /// `p` (straight alpha) over opaque `s`, each channel rounded.
    fn over(p: u32, s: u32) -> u32 {
        let a = p >> 24;
        let ch = |sh: u32| (((p >> sh) & 0xFF) * a + ((s >> sh) & 0xFF) * (255 - a) + 127) / 255;
        ch(16) << 16 | ch(8) << 8 | ch(0)
    }

    #[test]
    fn the_streaks_strength_scales_every_share_and_50_is_the_table() {
        for light in [false, true] {
            let s = Streaks::of(light);
            assert_eq!(s.at_strength(50), s);
            assert_eq!(s.strength(), 50);
            for n in [0u8, 25, 75, 100] {
                assert_eq!(s.at_strength(n).strength(), n);
            }
            for (x, y) in [(0, 0), (100, 40), (300, 600), (479, 639)] {
                let v = u32::from(s.at(x, y));
                assert_eq!(s.at_strength(0).at(x, y), 0, "none");
                assert_eq!(u32::from(s.at_strength(100).at(x, y)), (2 * v).min(255));
                let half = u32::from(s.at_strength(25).at(x, y));
                assert!(half.abs_diff(v / 2) <= 1, "{half} {v}");
            }
            assert_eq!(s.at_strength(200), s.at_strength(100), "clamped");
        }
    }

    #[test]
    fn a_streaked_layer_pixel_over_the_picture_is_the_pixel_over_the_streaked_picture() {
        // Every streak share the table has, layer alphas from clear to
        // opaque, pictures from black to white: within a step of 8 bits'
        // rounding twice.
        for (x, y) in [(0usize, 0usize), (37, 5), (120, 40), (300, 300), (479, 639)] {
            let k = u32::from(Streaks::DARK.at(x, y));
            for a in [0u32, 1, 40, 128, 200, 254, 255] {
                for c in [0x00_0000u32, 0x20_4060, 0x80_8080, 0xFF_FFFF] {
                    let p = a << 24 | c;
                    for s in [0x00_0000u32, 0x10_2030, 0x7F_7F7F, 0xFF_FFFF] {
                        let lit = |v: u32| v + ((255 - v) * k + 127) / 255;
                        let st =
                            lit(s >> 16 & 0xFF) << 16 | lit(s >> 8 & 0xFF) << 8 | lit(s & 0xFF);
                        let want = over(p, st);
                        let got = over(streak_argb(p, x, y, Streaks::DARK), s);
                        for sh in [0, 8, 16] {
                            let d = ((want >> sh) & 0xFF).abs_diff((got >> sh) & 0xFF);
                            assert!(
                                d <= 2,
                                "x {x} y {y} a {a} c {c:06X} s {s:06X}: {want:06X} {got:06X}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn no_streak_changes_nothing_and_clear_becomes_the_streak_s_white() {
        let (x, y) = (0..480)
            .map(|x| (x, 0))
            .find(|&(x, y)| Streaks::DARK.at(x, y) > 0)
            .expect("a streak on the top row");
        let k = u32::from(Streaks::DARK.at(x, y));
        assert_eq!(streak_argb(0, x, y, Streaks::DARK), k << 24 | 0xFF_FFFF);
        assert_eq!(
            streak_argb(0xFF12_3456, x, y, Streaks::DARK) >> 24,
            0xFF,
            "opaque stays opaque"
        );
        if let Some((x0, y0)) = (0..480)
            .map(|x| (x, 0))
            .find(|&(x, y)| Streaks::DARK.at(x, y) == 0)
        {
            assert_eq!(streak_argb(0x8012_3456, x0, y0, Streaks::DARK), 0x8012_3456);
        }
    }

    #[test]
    fn a_streaked_pixel_only_ever_lightens_and_keeps_white() {
        for (x, y) in [(0, 0), (100, 300), (479, 639)] {
            for p in [0u16, 0x1234, 0x8410, 0xFFFF] {
                let s = streaked(p, x, y, Streaks::DARK);
                assert!(s >> 11 >= p >> 11 && (s >> 5) & 63 >= (p >> 5) & 63 && s & 31 >= p & 31);
            }
        }
        assert_eq!(streaked(0xFFFF, 200, 200, Streaks::DARK), 0xFFFF);
        // Somewhere on the screen a streak lights black.
        assert!((0..480).any(|x| streaked(0, x, 0, Streaks::DARK) != 0));
    }

    #[test]
    fn a_packed_row_is_lit_as_the_row_is() {
        for y in [0, 1, 2, 3, 333, 639] {
            let mut row = [0u16; W];
            for (x, p) in row.iter_mut().enumerate() {
                *p = (x * 131 + y * 17) as u16;
            }
            let mut words = [0u32; W / 2];
            for (w, p) in words.iter_mut().zip(row.as_chunks::<2>().0) {
                *w = u32::from(p[0]) | u32::from(p[1]) << 16;
            }
            light(y, &mut row, Streaks::DARK);
            light_packed(y, &mut words, Streaks::DARK);
            for (w, p) in words.iter().zip(row.as_chunks::<2>().0) {
                assert_eq!(*w, u32::from(p[0]) | u32::from(p[1]) << 16, "row {y}");
            }
        }
    }

    #[test]
    fn a_finished_row_takes_the_same_light_as_the_frost() {
        // The same streaks at the same place: a flat picture lit by
        // `light` is the frost of that flat picture lit by `row`, within
        // the two ditherings' one step.
        let mut small = [0; WORDS];
        make(&mut small, |_, _| 0x0020_3040);
        let (mut plain, mut frost, mut lit) = ([0; W], [0; W], [0; W]);
        let mut changed = 0;
        for y in [0, 37, 300, 639] {
            row(&small, y, None, &mut plain);
            row(&small, y, Some(Streaks::DARK), &mut frost);
            lit = plain;
            light(y, &mut lit, Streaks::DARK);
            for x in 0..W {
                let (a, b) = (rgb(frost[x]), rgb(lit[x]));
                assert!(
                    a.0.abs_diff(b.0) <= 9 && a.1.abs_diff(b.1) <= 5 && a.2.abs_diff(b.2) <= 9,
                    "({x}, {y}): {a:?} against {b:?}"
                );
                // Never darker; untouched where no streak falls.
                assert!(rgb(lit[x]).1 + 4 >= rgb(plain[x]).1);
                if STREAKS[(x + y * 11 / 20).min(STREAKS.len() - 1)] == 0 {
                    assert_eq!(lit[x], plain[x]);
                } else if lit[x] != plain[x] {
                    changed += 1;
                }
            }
        }
        assert!(changed > 400, "no light: {changed}");
        let _ = lit;
    }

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
            row(&small, y, None, &mut out);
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
        row(&small, 320, None, &mut out);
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
        row(&small, H - 1, None, &mut out);
        assert!(rgb(out[W - 1]).2 > 240);
    }

    #[test]
    fn the_light_look_s_streaks_are_a_quarter_of_the_dark_look_s_in_the_same_place() {
        // R542 (the pick, "C: quarter"): every share a quarter,
        // rounded; a streak's peak on the light glass (170 of 255) kept
        // under R234's 55% for keys.
        for (d, l) in STREAKS.iter().zip(STREAKS_LIGHT.iter()) {
            assert_eq!(u16::from(*l), (u16::from(*d) + 2) / 4);
        }
        let peak = u32::from(*STREAKS_LIGHT.iter().max().unwrap());
        assert!(
            170 + (255 - 170) * peak / 255 < 255 * 55 / 100 + 50,
            "{peak}"
        );
        assert!(peak > 0, "the light look keeps its streaks");
        assert_eq!(Streaks::of(true), Streaks::LIGHT);
        assert_eq!(Streaks::of(false), Streaks::DARK);
        // The light look's frost: lit where the dark look's is, less.
        let mut small = [0; WORDS];
        make(&mut small, |_, _| 0x0080_8080);
        let (mut d, mut l) = ([0; W], [0; W]);
        row(&small, 100, Some(Streaks::DARK), &mut d);
        row(&small, 100, Some(Streaks::LIGHT), &mut l);
        let sum = |v: &[u16; W]| v.iter().map(|&p| rgb(p).1).sum::<u32>();
        let mut plain = [0; W];
        row(&small, 100, None, &mut plain);
        assert!(sum(&plain) < sum(&l) && sum(&l) < sum(&d));
        assert_eq!(format!("{:?}", Streaks::LIGHT), "Streaks::LIGHT");
    }

    #[test]
    fn the_streaks_only_lighten_run_on_the_diagonal_and_stay_faint() {
        let mut small = [0; WORDS];
        make(&mut small, |_, _| 0x0010_1010);
        let (mut a, mut b) = ([0; W], [0; W]);
        let mut lifted = 0;
        for y in [0, 100, 400] {
            row(&small, y, None, &mut a);
            row(&small, y, Some(Streaks::DARK), &mut b);
            for x in 0..W {
                let (p, q) = (rgb(a[x]).1, rgb(b[x]).1);
                assert!(q + 8 >= p, "darker at {x}, {y}");
                assert!(q <= 0x10 + 255 * 68 / 100, "too bright at {x}, {y}: {q}");
                if q > p + 24 {
                    lifted += 1;
                }
            }
        }
        assert!(lifted > 100, "no streaks: {lifted}");
        // Along the streak (x + 0.55 y the same) the light is the same.
        row(&small, 0, Some(Streaks::DARK), &mut a);
        row(&small, 200, Some(Streaks::DARK), &mut b);
        let g = |v: &[u16; W], x: usize| rgb(v[x]).1;
        for x in 120..300 {
            assert!(g(&a, x + 110).abs_diff(g(&b, x)) <= 12, "at {x}");
        }
    }
}
