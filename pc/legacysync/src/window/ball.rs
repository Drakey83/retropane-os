//! The green glass ball with its two arrows, drawn for the taskbar and the
//! clock at whatever size Windows asks (the page draws the same one in SVG).

/// A color, 0 to 255 each.
type Rgb = [f32; 3];

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t.clamp(0.0, 1.0))
}

/// Whether the arrows cover (`x`, `y`), both from the ball's middle in its
/// own 48 units.
fn arrows(x: f32, y: f32) -> bool {
    // the lower arrow is the upper one turned half round
    [(x, y), (-x, -y)].iter().any(|&(x, y)| {
        let (r, a) = (x.hypot(y), y.atan2(x).to_degrees());
        let arc = (9.4..=14.6).contains(&r) && (-165.0..=-40.0).contains(&a);
        arc || inside(x, y, [[14.4, -1.5], [15.2, -12.7], [3.4, -2.8]])
    })
}

fn inside(x: f32, y: f32, t: [[f32; 2]; 3]) -> bool {
    let side = |a: [f32; 2], b: [f32; 2]| (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0]);
    let s = [side(t[0], t[1]), side(t[1], t[2]), side(t[2], t[0])];
    s.iter().all(|&v| v >= 0.0) || s.iter().all(|&v| v <= 0.0)
}

/// The ball at `n` by `n` pixels, as Windows' icons take them (blue, green,
/// red, alpha): green while the X51v is here, gray when not.
pub(super) fn bgra(n: usize, lit: bool) -> Vec<u8> {
    const FINE: usize = 4;
    let c: [Rgb; 4] = if lit {
        [
            [227., 255., 220.],
            [98., 207., 91.],
            [20., 138., 38.],
            [73., 194., 79.],
        ]
    } else {
        [
            [244., 247., 249.],
            [169., 180., 189.],
            [102., 113., 123.],
            [151., 163., 173.],
        ]
    };
    let mut out = Vec::with_capacity(n * n * 4);
    for j in 0..n {
        for i in 0..n {
            let (mut sum, mut a) = ([0.0f32; 3], 0.0f32);
            for k in 0..FINE * FINE {
                let at = |p: usize, q: usize| {
                    (p as f32 + (q as f32 + 0.5) / FINE as f32) / n as f32 * 48.0 - 24.0
                };
                let (x, y) = (at(i, k % FINE), at(j, k / FINE));
                let r = x.hypot(y);
                if r > 23.5 {
                    continue;
                }
                let v = (y + 24.0) / 48.0;
                let mut p = if v < 0.5 {
                    mix(c[0], c[1], v * 2.0)
                } else {
                    mix(c[2], c[3], v * 2.0 - 1.0)
                };
                if r > 22.0 {
                    p = mix(p, [0.0; 3], 0.45);
                } else if arrows(x, y) {
                    p = [255.0; 3];
                }
                (0..3).for_each(|i| sum[i] += p[i]);
                a += 1.0;
            }
            let whole = (FINE * FINE) as f32;
            out.extend([2, 1, 0].map(|i| (sum[i] / a.max(1.0)) as u8));
            out.push((a / whole * 255.0) as u8);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::bgra;

    #[test]
    fn the_ball_is_round_lit_green_and_has_its_arrows() {
        for n in [16, 20, 24, 32, 48] {
            let (on, off) = (bgra(n, true), bgra(n, false));
            assert_eq!(on.len(), n * n * 4);
            let px = |b: &[u8], x: usize, y: usize| {
                let i = 4 * (y * n + x);
                [b[i], b[i + 1], b[i + 2], b[i + 3]]
            };
            assert_eq!(px(&on, 0, 0)[3], 0, "a clear corner");
            let m = px(&on, n / 2, n / 2);
            assert_eq!(m[3], 255);
            assert!(m[1] > m[0] && m[1] > m[2], "green in the middle: {m:?}");
            let g = px(&off, n / 2, n / 2);
            assert!(g[0].abs_diff(g[2]) < 30, "gray: {g:?}");
            let white = on.chunks(4).filter(|p| p[..3] == [255; 3]).count();
            assert!(white > n * n / 20, "{n}: {white}");
        }
    }
}
