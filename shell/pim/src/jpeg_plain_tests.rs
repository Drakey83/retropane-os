//! The fast block and pixel paths held to the plain ones they replaced: the
//! same pixels, at every shape a file can have.

use super::*;

/// The part's pixels (`side` along this axis) source pixel `r` (of
/// `taken`) covers: one when shrinking, a run when growing (a picture
/// smaller than the part).
fn span(r: u32, taken: u32, side: u32) -> (usize, usize) {
    if taken >= side {
        let o = (r * side / taken) as usize;
        (o, o + 1)
    } else {
        (
            (r * side).div_ceil(taken) as usize,
            ((r + 1) * side).div_ceil(taken).min(side) as usize,
        )
    }
}

impl Decoder {
    /// The MCU's pixels added into the square.
    pub(super) fn put_plain(&self, px: &[u8; 6 * 64], acc: &mut [u32]) {
        let s = self.s;
        let (mw, mh) = (u32::from(self.hmax) * s, u32::from(self.vmax) * s);
        let (mx, my) = (self.mcu % self.mcus_x, self.mcu / self.mcus_x);
        // Where each component's blocks start in `px`.
        let mut first = [0usize; 3];
        let mut b = 0;
        for (k, f) in first.iter_mut().enumerate().take(self.n) {
            *f = b;
            b += usize::from(self.comps[k].h) * usize::from(self.comps[k].v);
        }
        let sample = |k: usize, x: u32, y: u32| -> i32 {
            let c = &self.comps[k];
            // The component's pixel under MCU pixel (x, y).
            let (cx, cy) = (
                x * u32::from(c.h) / u32::from(self.hmax),
                y * u32::from(c.v) / u32::from(self.vmax),
            );
            let blk = first[k] + (cy / s * u32::from(c.h) + cx / s) as usize;
            i32::from(px[blk * 64 + ((cy % s) * s + cx % s) as usize])
        };
        for y in 0..mh {
            let sy = my * mh + y;
            if sy < self.y0 || !(sy - self.y0).is_multiple_of(self.step) {
                continue;
            }
            let ry = (sy - self.y0) / self.step;
            if ry >= self.taken.1 {
                continue;
            }
            for x in 0..mw {
                let sx = mx * mw + x;
                if sx < self.x0 || !(sx - self.x0).is_multiple_of(self.step) {
                    continue;
                }
                let rx = (sx - self.x0) / self.step;
                if rx >= self.taken.0 {
                    continue;
                }
                let (r, g, b) = if self.n == 1 {
                    let v = sample(0, x, y);
                    (v, v, v)
                } else if self.rgb {
                    (sample(0, x, y), sample(1, x, y), sample(2, x, y))
                } else {
                    let (yy, cb, cr) = (
                        sample(0, x, y),
                        sample(1, x, y) - 128,
                        sample(2, x, y) - 128,
                    );
                    (
                        yy + ((1436 * cr) >> 10),
                        yy - ((352 * cb + 731 * cr) >> 10),
                        yy + ((1815 * cb) >> 10),
                    )
                };
                let v = |c: i32| c.clamp(0, 255) as u32;
                // Each pixel taken into the part's pixels it covers.
                let (cw, ch) = self.cut();
                let (ox0, ox1) = span(rx, self.taken.0, cw);
                let (oy0, oy1) = span(ry, self.taken.1, ch);
                for oy in oy0..oy1 {
                    for ox in ox0..ox1 {
                        let (fx, fy) = turn(self.orient, (cw, ch), ox, oy);
                        if let Some(w) = acc.get_mut(fy * self.out.0 as usize + fx) {
                            *w = w.wrapping_add(v(r) << 20 | v(g) << 10 | v(b));
                        }
                    }
                }
            }
        }
    }
}

/// A block's `s x s` pixels from its dequantized frequencies (the
/// lowest `s x s` of them), level-shifted and clamped.
pub(super) fn idct_plain(coef: &[i32; 64], s: usize, out: &mut [u8]) {
    if s == 1 {
        out[0] = ((coef[0] + 4) / 8 + 128).clamp(0, 255) as u8;
        return;
    }
    let k = |x: usize, u: usize| -> i64 {
        i64::from(match s {
            2 => K2[x][u],
            4 => K4[x][u],
            _ => K8[x][u],
        })
    };
    // Rows: tmp[v][x] = sum over u of K[x][u] F[v][u].
    let mut tmp = [0i64; 64];
    for v in 0..s {
        for x in 0..s {
            let mut a = 0i64;
            for u in 0..s {
                a += k(x, u) * i64::from(coef[v * 8 + u]);
            }
            tmp[v * 8 + x] = a;
        }
    }
    for y in 0..s {
        for x in 0..s {
            let mut a = 0i64;
            for v in 0..s {
                a += k(y, v) * tmp[v * 8 + x];
            }
            // 1/4, and the two 4096s.
            let p = (a + (1 << 25)) >> 26;
            out[y * s + x] = (p + 128).clamp(0, 255) as u8;
        }
    }
}

struct Rng(u32);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
    fn of(&mut self, n: u32) -> u32 {
        self.next() % n
    }
}

#[test]
fn every_shape_lands_as_the_plain_way() {
    let mut r = Rng(0x51_F0_0D);
    for _ in 0..600 {
        let mut d = Decoder::sized(1 + r.of(200) as u16, 1 + r.of(200) as u16);
        d.orient = r.of(9) as u8;
        d.n = [1, 3][r.of(2) as usize];
        d.rgb = r.of(4) == 0;
        let shapes: [[(u8, u8); 3]; 6] = [
            [(1, 1), (1, 1), (1, 1)],
            [(2, 2), (1, 1), (1, 1)],
            [(2, 1), (1, 1), (1, 1)],
            [(1, 2), (1, 1), (1, 1)],
            [(4, 1), (1, 1), (1, 1)],
            [(3, 1), (2, 1), (1, 1)],
        ];
        let shape = if d.n == 1 {
            shapes[0]
        } else {
            shapes[r.of(6) as usize]
        };
        for (c, (h, v)) in d.comps.iter_mut().zip(shape) {
            (c.h, c.v) = (h, v);
        }
        d.hmax = shape.iter().map(|c| c.0).max().unwrap();
        d.vmax = shape.iter().map(|c| c.1).max().unwrap();
        (d.width, d.height) = (1 + r.of(500), 1 + r.of(500));
        d.s = [1, 2, 4, 8][r.of(4) as usize];
        // the cut, as the frame's header sets it
        let (cw, ch) = d.cut();
        let (w, h) = (
            (d.width * d.s).div_ceil(8).max(1),
            (d.height * d.s).div_ceil(8).max(1),
        );
        let (pw, ph) = if w * ch >= h * cw {
            ((h * cw / ch).max(1), h)
        } else {
            (w, (w * ch / cw).max(1))
        };
        (d.x0, d.y0) = ((w - pw) / 2, (h - ph) / 2);
        d.step = (pw / cw).min(ph / ch).max(1);
        d.taken = ((pw / d.step).max(1), (ph / d.step).max(1));
        d.mcus_x = d.width.div_ceil(8 * u32::from(d.hmax));
        d.mcus = d.mcus_x * d.height.div_ceil(8 * u32::from(d.vmax));
        let (mut fast, mut plain) = (vec![0; d.words()], vec![0; d.words()]);
        for m in 0..d.mcus {
            d.mcu = m;
            let px: [u8; 6 * 64] = core::array::from_fn(|_| r.next() as u8);
            d.put(&px, &mut fast);
            d.put_plain(&px, &mut plain);
        }
        assert!(
            fast == plain,
            "{:?} of {}x{} at {}",
            d.out,
            d.width,
            d.height,
            d.s
        );
        let p = d.pixels();
        for y in 0..d.out.1 as usize {
            for x in 0..d.out.0 as usize {
                assert_eq!(p.rgb(&fast, x, y), d.rgb(&fast, x, y));
            }
        }
    }
}

#[test]
fn every_block_is_the_plain_sum_s() {
    let mut r = Rng(0xB10C);
    for round in 0..20_000 {
        let mut c = [0i32; 64];
        let most = [8, 200, 2_000, 32_000][round % 4];
        for _ in 0..r.of(20) {
            c[r.of(64) as usize] = r.of(2 * most) as i32 - most as i32;
        }
        c[0] = r.of(2 * most) as i32 - most as i32;
        for s in [1, 2, 4, 8] {
            let (mut a, mut b) = ([0u8; 64], [0u8; 64]);
            idct(&c, s, &mut a[..s * s]);
            idct_plain(&c, s, &mut b[..s * s]);
            assert_eq!(a, b, "{s}: {c:?}");
        }
    }
}

/// A picture taken a few bytes a feed is the one decoded whole, and no feed
/// takes much more than its share.
#[test]
fn a_paced_picture_is_the_same_picture() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/src/jpeg_fixtures");
    let mut paced = 0;
    for f in std::fs::read_dir(dir).expect("the fixtures") {
        let path = f.expect("a file").path();
        if path.extension().is_none_or(|e| e != "jpg") {
            continue;
        }
        let file = std::fs::read(&path).expect("a picture");
        let run = |pace: usize| {
            let mut d = Decoder::sized(176, 176);
            d.pace = pace;
            let mut acc = std::vec![0u32; d.words()];
            let (mut at, mut feeds) = (0, 0u32);
            loop {
                feeds += 1;
                match d.feed(&file[at..], true, &mut acc) {
                    Ok(Progress::Done) => return Some((acc, feeds)),
                    Ok(Progress::More(n)) => {
                        assert!(n >= pace, "{path:?}: a feed stopped short");
                        if at > 0 {
                            assert!(n < pace + 2048, "{path:?}: a feed of {n} bytes");
                        }
                        at += n;
                    }
                    Err(_) => return None,
                }
            }
        };
        let whole = run(usize::MAX);
        for pace in [1, 97, 1000, PACE] {
            let part = run(pace);
            assert_eq!(
                whole.as_ref().map(|w| &w.0),
                part.as_ref().map(|p| &p.0),
                "{path:?} at {pace} bytes a feed"
            );
            paced += u32::from(part.is_some_and(|p| p.1 > 1));
        }
    }
    assert!(paced > 0, "no fixture was long enough to be paced");
}

/// A start said to hold every header is one the decoder takes, and one said
/// not to is one it refuses: cut at every place of every fixture's start.
#[test]
fn a_start_is_whole_exactly_when_the_decoder_takes_it() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/src/jpeg_fixtures");
    let (mut short, mut whole) = (0, 0);
    for f in std::fs::read_dir(dir).expect("the fixtures") {
        let path = f.expect("a file").path();
        if path.extension().is_none_or(|e| e != "jpg") {
            continue;
        }
        let file = std::fs::read(&path).expect("a picture");
        // only files it reads at all (a refused kind is refused either way)
        let mut d = Decoder::sized(176, 176);
        let mut acc = std::vec![0u32; d.words()];
        if d.feed(&file, true, &mut acc).is_err()
            || matches!(
                Decoder::sized(176, 176).headers(&file, false),
                Ok((_, Some(_)))
            )
        {
            continue;
        }
        for cut in 2..file.len().min(3000) {
            let mut d = Decoder::sized(176, 176);
            let said = d.headers(&file[..cut], false);
            // (its own thumbnail is taken before the last header is there)
            let took = !matches!(said, Err(Error::Headers) | Ok((_, Some(_))));
            assert_eq!(headers_whole(&file[..cut]), took, "{path:?} cut at {cut}");
            short += u32::from(!took);
            whole += u32::from(took);
        }
    }
    assert!(short > 0 && whole > 0, "{short} short, {whole} whole");
}
