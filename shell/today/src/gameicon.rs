//! A game's own icon, from the game's files on the card (2026-12-04: the
//! Half-Life icon is to be Half-Life's): Classic's desktop shows it in
//! place of the pack's generic Games icon (`main.rs`, the `CARDPACK`
//! answer).
//!
//! **Rule 0.** Windows draws a program's icon from its own resource: the
//! entry nearest the size asked, stretched by GDI's nearest-neighbour
//! (`DrawIconEx`) when no entry fits, its AND mask the transparency.
//! Half-Life's `game.ico` (1998) holds 16 and 32 px pictures only, and
//! their mask is all opaque: the lambda is drawn and anti-aliased on solid
//! black, so Windows' way shows a black square, blocky at 48 px. Ours:
//! - **the black taken back off:** a picture with no transparency of its
//!   own whose outer ring is black is read as drawn over black, so each
//!   pixel's alpha is its brightest channel against the picture's
//!   brightest, and its colour that over its alpha (straight colour from
//!   premultiplied on black). The lambda's edge pixels, dark orange
//!   blends with the black, come back as the logo's orange partly
//!   covering: the logo on the desktop's glass with its own smooth edge,
//!   not in a box.
//! - **enlarged as a distance field, not a blur:** premultiplied pixels
//!   resampled with the Keys cubic (Catmull-Rom), then, enlarging, the
//!   alpha's ramp steepened by the scale (`128 + (a - 128) x out / in`),
//!   so an edge stays about one output pixel wide at any size, the way
//!   Valve's own 2007 distance-field text keeps edges sharp when enlarged.
//!   Bilinear would spread the 32 px edge over 1.5 px at 48; nearest
//!   doubles every third row. Shrinking, the kernel is widened by the
//!   shrink (no aliasing) and the ramp left alone.
//!
//! Every read is checked against the file's length (security.md: a card
//! file is not trusted): a malformed file returns `false`, the generic icon
//! stays, and nothing panics. Integer only (the PXA270 has no FPU), no
//! allocation: the caller lends the work bytes.

/// The largest source picture taken, a side.
pub const MAX_SIDE: usize = 64;

fn u16_at(b: &[u8], at: usize) -> Option<u32> {
    let s = b.get(at..at + 2)?;
    Some(u32::from(u16::from_le_bytes([s[0], s[1]])))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    let s = b.get(at..at + 4)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn put(px: &mut [u8], i: usize, argb: u32) {
    if let Some(p) = px.get_mut(4 * i..4 * i + 4) {
        p.copy_from_slice(&argb.to_le_bytes());
    }
}

fn get(px: &[u8], i: usize) -> u32 {
    u32_at(px, 4 * i).unwrap_or(0)
}

/// The best BMP picture in an ICO (`file`) whose side fits `cap`: the
/// largest, then the most bits a pixel. Its side, bits, offset.
#[optimize(size)]
fn ico_pick(file: &[u8], cap: usize) -> Option<(usize, u32, usize)> {
    if u16_at(file, 0)? != 0 || u16_at(file, 2)? != 1 {
        return None;
    }
    let n = u16_at(file, 4)? as usize;
    let mut best: Option<(usize, u32, usize)> = None;
    for i in 0..n.min(64) {
        let off = u32_at(file, 6 + 16 * i + 12)? as usize;
        // A BITMAPINFOHEADER (a PNG entry, b"\x89PNG", isn't taken).
        let Some(head) = u32_at(file, off) else {
            continue;
        };
        let w = u32_at(file, off + 4).unwrap_or(0) as usize;
        let h2 = u32_at(file, off + 8).unwrap_or(0) as usize;
        let bits = u16_at(file, off + 14).unwrap_or(0);
        let comp = u32_at(file, off + 16).unwrap_or(1);
        let fits = head >= 40
            && w > 0
            && w <= cap.min(MAX_SIDE)
            && h2 == 2 * w
            && comp == 0
            && matches!(bits, 1 | 4 | 8 | 24 | 32);
        if fits && best.is_none_or(|(bw, bb, _)| (w, bits) > (bw, bb)) {
            best = Some((w, bits, off));
        }
    }
    best
}

/// The ICO entry at `off` (`w` square, `bits` a pixel) into `px`.
#[optimize(size)]
fn ico_read(file: &[u8], (w, bits, off): (usize, u32, usize), px: &mut [u8]) -> Option<()> {
    let head = u32_at(file, off)? as usize;
    let used = u32_at(file, off + 32)? as usize;
    let colours = if bits <= 8 {
        if used == 0 || used > 1 << bits {
            1 << bits
        } else {
            used
        }
    } else {
        0
    };
    let pal = off.checked_add(head)?;
    let xor = pal + 4 * colours;
    let stride = (w * bits as usize).div_ceil(32) * 4;
    let and = xor + stride * w;
    let and_stride = w.div_ceil(32) * 4;
    file.get(and..and + and_stride * w)?;
    for y in 0..w {
        // Rows bottom up.
        let row = xor + (w - 1 - y) * stride;
        let mask = and + (w - 1 - y) * and_stride;
        for x in 0..w {
            let argb = match bits {
                32 => u32_at(file, row + 4 * x)?,
                24 => {
                    let p = file.get(row + 3 * x..row + 3 * x + 3)?;
                    0xFF00_0000 | u32::from(p[2]) << 16 | u32::from(p[1]) << 8 | u32::from(p[0])
                }
                _ => {
                    let bit = x * bits as usize;
                    let byte = *file.get(row + bit / 8)?;
                    let k = (byte >> (8 - bits as usize - bit % 8)) & ((1 << bits) - 1) as u8;
                    0xFF00_0000 | (u32_at(file, pal + 4 * usize::from(k))? & 0xFF_FFFF)
                }
            };
            let hidden = file.get(mask + x / 8)? >> (7 - x % 8) & 1 == 1;
            put(px, y * w + x, if hidden { 0 } else { argb });
        }
    }
    Some(())
}

/// An uncompressed TGA (24 or 32 bits a pixel, square, side within `cap`)
/// into `px`; its side.
#[optimize(size)]
fn tga_read(file: &[u8], cap: usize, px: &mut [u8]) -> Option<usize> {
    let head = file.get(..18)?;
    let (id, map, kind, bits, desc) = (head[0], head[1], head[2], head[16], head[17]);
    let w = u16_at(file, 12)? as usize;
    if map != 0 || kind != 2 || w == 0 || w > cap.min(MAX_SIDE) || u16_at(file, 14)? as usize != w {
        return None;
    }
    let step = match bits {
        24 => 3,
        32 => 4,
        _ => return None,
    };
    let data = 18 + usize::from(id);
    file.get(data..data + step * w * w)?;
    // The alpha used only when the file says it has some (bits 3:0).
    let alpha = bits == 32 && desc & 15 != 0;
    for y in 0..w {
        // Bottom up unless bit 5 says top down.
        let row = if desc & 0x20 != 0 { y } else { w - 1 - y };
        for x in 0..w {
            let p = file.get(data + step * (row * w + x)..)?;
            let a = if alpha { u32::from(p[3]) } else { 255 };
            put(
                px,
                y * w + x,
                a << 24 | u32::from(p[2]) << 16 | u32::from(p[1]) << 8 | u32::from(p[0]),
            );
        }
    }
    Some(w)
}

/// The picture in `file` (an ICO's best BMP entry, else a TGA) into `px`
/// (straight ARGB, little-endian words, rows `side` apart) if its side
/// fits `px`; its side.
#[must_use]
#[optimize(size)]
pub fn decode(file: &[u8], px: &mut [u8]) -> Option<usize> {
    let mut cap = 1;
    while (cap + 1) * (cap + 1) * 4 <= px.len() {
        cap += 1;
    }
    match ico_pick(file, cap) {
        Some(e) => ico_read(file, e, px).map(|()| e.0),
        None => tga_read(file, cap, px),
    }
}

fn hi(p: u32) -> u32 {
    (p >> 16 & 0xFF).max(p >> 8 & 0xFF).max(p & 0xFF)
}

/// If the `n` x `n` picture has no transparency and its outer ring is
/// black, takes the black off (the module's notes); whether it did.
#[optimize(size)]
pub fn key_black(px: &mut [u8], n: usize) -> bool {
    let ring = |i: usize| {
        let (x, y) = (i % n, i / n);
        x == 0 || y == 0 || x == n - 1 || y == n - 1
    };
    let mut peak = 0;
    for i in 0..n * n {
        let p = get(px, i);
        if p >> 24 != 255 || (ring(i) && hi(p) != 0) {
            return false;
        }
        peak = peak.max(hi(p));
    }
    if peak == 0 {
        return false;
    }
    for i in 0..n * n {
        let p = get(px, i);
        let m = hi(p);
        if m == 0 {
            put(px, i, 0);
            continue;
        }
        let a = (m * 255 + peak / 2) / peak;
        let c = |s: u32| ((p >> s & 0xFF) * peak + m / 2) / m;
        put(px, i, a << 24 | c(16) << 16 | c(8) << 8 | c(0));
    }
    true
}

/// The Keys cubic at `t` (1/256 px, any sign), in 1/65536.
fn keys(t: i64) -> i64 {
    let t = t.abs();
    // In 256ths: t^3 / 65536 and t^2 / 256 are 256ths; times 256 more.
    let (t2, t3) = (t * t, t * t * t);
    if t < 256 {
        (3 * t3 - 5 * 256 * t2) / 512 + 65536
    } else if t < 512 {
        (-t3 + 5 * 256 * t2) / 512 - 4 * 256 * t + 2 * 65536
    } else {
        0
    }
}

/// `src` (`n` x `n`) resampled to `out` (`s` x `s`, the pack's straight
/// ARGB words): the module's notes.
#[optimize(size)]
pub fn fit(src: &[u8], n: usize, out: &mut [u8], s: usize) {
    if n == 0 || s == 0 {
        return;
    }
    let (ni, si) = (n as i64, s as i64);
    // Shrinking widens the kernel by n / s (in 256ths of the stretch).
    let stretch = (256 * ni / si).max(256);
    let reach = (2 * stretch + 255) / 256 + 1;
    // Output j's centre in source px, 1/256: ((2j + 1) n / 2s - 1/2).
    let centre = |j: usize| ((2 * j as i64 + 1) * ni * 256) / (2 * si) - 128;
    for y in 0..s {
        let cy = centre(y);
        for x in 0..s {
            let cx = centre(x);
            let mut acc = [0i64; 4];
            let mut sum = 0i64;
            for sy in (cy / 256 - reach)..=(cy / 256 + reach + 1) {
                if !(0..ni).contains(&sy) {
                    continue;
                }
                let wy = keys((sy * 256 - cy) * 256 / stretch);
                if wy == 0 {
                    continue;
                }
                for sx in (cx / 256 - reach)..=(cx / 256 + reach + 1) {
                    if !(0..ni).contains(&sx) {
                        continue;
                    }
                    let w = wy * keys((sx * 256 - cx) * 256 / stretch) / 65536;
                    if w == 0 {
                        continue;
                    }
                    let p = get(src, sy as usize * n + sx as usize);
                    let a = i64::from(p >> 24);
                    acc[0] += w * a;
                    for (k, sh) in [16, 8, 0].into_iter().enumerate() {
                        acc[k + 1] += w * i64::from(p >> sh & 0xFF) * a;
                    }
                    sum += w;
                }
            }
            let v = |c: i64| if sum > 0 { (c / sum).clamp(0, 255) } else { 0 };
            let a = v(acc[0]);
            // Enlarging: the edge's ramp steepened back to one pixel.
            let a2 = if s > n {
                (128 + (a - 128) * si / ni).clamp(0, 255)
            } else {
                a
            };
            let argb = if a == 0 || a2 == 0 {
                0
            } else {
                // Straight colour: the alpha-weighted mean (no rounding
                // through premultiplied bytes, so a faint pixel keeps it).
                let c = |k: usize| (acc[k] / acc[0].max(1)).clamp(0, 255) as u32;
                (a2 as u32) << 24 | c(1) << 16 | c(2) << 8 | c(3)
            };
            put(out, y * s + x, argb);
        }
    }
}

/// The game's icon from `file` (its ICO or TGA) made `side` px into `out`
/// (`side * side` straight ARGB words, a pack's slot), through `work`
/// (a source picture's room: 16 KiB takes up to 64 px). False, `out`
/// untouched, when the file isn't a picture this reads.
#[optimize(size)]
pub fn icon(file: &[u8], work: &mut [u8], out: &mut [u8], side: usize) -> bool {
    if out.len() < side * side * 4 {
        return false;
    }
    let Some(n) = decode(file, work) else {
        return false;
    };
    key_black(work, n);
    fit(work, n, out, side);
    true
}

/// The room [`program`] reads a program's picture into: 64 px at 32 bits,
/// with its mask.
pub const PROGRAM_ROOM: usize = 40 + 64 * 64 * 4 + 64 * 8;

/// A program's bytes from a place in its file; false past its end.
type Read<'r> = &'r mut dyn FnMut(u32, &mut [u8]) -> bool;

/// The entry of the resource directory at `dir` numbered `id` (0: its
/// first): where it leads, from the resources' own start.
#[optimize(size)]
fn res_entry(read: Read<'_>, dir: u32, id: u32) -> Option<u32> {
    let mut h = [0u8; 16];
    if !read(dir, &mut h) {
        return None;
    }
    let n = (u16_at(&h, 12)? + u16_at(&h, 14)?).min(256);
    (0..n).find_map(|k| {
        let mut e = [0u8; 8];
        let there = read(dir.checked_add(16 + 8 * k)?, &mut e);
        (there && (id == 0 || u32_at(&e, 0)? == id)).then(|| u32_at(&e, 4))?
    })
}

/// A program's resources: their start in the file, and what an address of
/// theirs is less in the file.
struct Resources {
    at: u32,
    less: u32,
}

impl Resources {
    #[optimize(size)]
    fn of(read: Read<'_>) -> Option<Self> {
        let mut b = [0u8; 144];
        if !read(0, &mut b[..64]) || b[..2] != *b"MZ" {
            return None;
        }
        let pe = u32_at(&b, 0x3C)?;
        // (a 32-bit program, its third directory the resources)
        if !read(pe, &mut b) || b[..4] != *b"PE\0\0" || u16_at(&b, 24)? != 0x10B {
            return None;
        }
        let (n, table) = (u16_at(&b, 6)?.min(32), 24 + u16_at(&b, 20)?);
        let root = u32_at(&b, 24 + 96 + 16).filter(|&r| r != 0)?;
        (0..n).find_map(|k| {
            let mut s = [0u8; 40];
            let there = read(pe.checked_add(table + 40 * k)?, &mut s);
            let (len, rva, raw) = (u32_at(&s, 16)?, u32_at(&s, 12)?, u32_at(&s, 20)?);
            let inside = there && root >= rva && root - rva < len;
            inside.then(|| {
                Some(Self {
                    at: (root - rva).checked_add(raw)?,
                    less: rva.checked_sub(raw)?,
                })
            })?
        })
    }

    /// Resource `id` (0: the first) of `kind`: its place and length.
    #[optimize(size)]
    fn find(&self, read: Read<'_>, kind: u32, id: u32) -> Option<(u32, usize)> {
        let mut dir = self.at;
        // its kind, its number, then its first language
        for id in [kind, id, 0] {
            let to = res_entry(read, dir, id)? & 0x7FFF_FFFF;
            dir = self.at.checked_add(to)?;
        }
        let mut e = [0u8; 8];
        if !read(dir, &mut e) {
            return None;
        }
        Some((
            u32_at(&e, 0)?.checked_sub(self.less)?,
            u32_at(&e, 4)? as usize,
        ))
    }
}

/// A program's own icon (R682: a Windows Mobile game the user adds is
/// shown as itself) made `side` px into `out`, `read` giving its file's
/// bytes: its first icon's smallest picture of `side` or more, else its
/// largest. `room` is [`PROGRAM_ROOM`] bytes, `work` as [`icon`]'s.
///
/// Windows loaded the whole module to ask for its icon; a game's program
/// is up to several MB, and this reads some 2 KB of it and the picture.
#[optimize(size)]
pub fn program(
    read: Read<'_>,
    room: &mut [u8],
    work: &mut [u8],
    out: &mut [u8],
    side: usize,
) -> bool {
    if out.len() < side * side * 4 {
        return false;
    }
    let Some((w, bits)) = program_picture(read, room, work, side) else {
        return false;
    };
    if ico_read(room, (w, bits, 0), work).is_none() {
        return false;
    }
    key_black(work, w);
    fit(work, w, out, side);
    true
}

/// ... its picture's bytes in `room`: its side and bits a pixel.
#[optimize(size)]
fn program_picture(
    read: Read<'_>,
    room: &mut [u8],
    work: &[u8],
    side: usize,
) -> Option<(usize, u32)> {
    const ICON: u32 = 3;
    const GROUP: u32 = 14;
    let res = Resources::of(read)?;
    let (at, len) = res.find(read, GROUP, 0)?;
    let mut group = [0u8; 6 + 14 * 16];
    let len = len.min(group.len());
    if !read(at, &mut group[..len]) {
        return None;
    }
    let mut best: Option<(usize, u32, u32, usize)> = None;
    for k in 0..(u16_at(&group, 4)? as usize).min(16) {
        let Some(id) = u16_at(&group[..len], 6 + 14 * k + 12) else {
            break;
        };
        let Some((at, len)) = res.find(read, ICON, id) else {
            continue;
        };
        let mut h = [0u8; 40];
        if !read(at, &mut h) {
            continue;
        }
        let (w, bits) = (u32_at(&h, 4)? as usize, u16_at(&h, 14)?);
        let fits = w > 0
            && w <= MAX_SIDE
            && w * w * 4 <= work.len()
            && u32_at(&h, 8)? as usize == 2 * w
            && u32_at(&h, 16)? == 0
            && matches!(bits, 1 | 4 | 8 | 24 | 32)
            && len <= room.len();
        // (big enough first, then the smaller of those; then its colors)
        let rank = |w: usize| if w >= side { 2 * MAX_SIDE - w } else { w };
        let big = |w: usize| (w >= side, rank(w));
        if fits && best.is_none_or(|(bw, bb, ..)| (big(w), bits) > (big(bw), bb)) {
            best = Some((w, bits, at, len));
        }
    }
    let (w, bits, at, len) = best?;
    // (nothing of another program's picture behind a short one)
    room.fill(0);
    read(at, &mut room[..len]).then_some((w, bits))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Our own ICO in the shape of Half-Life's (1998): an 8-bit entry
    /// drawn on black, mask all opaque, an orange ring with a dark-orange
    /// edge; and a 4-bit 16 px entry before it.
    fn ring_ico(side: usize) -> Vec<u8> {
        let mut f = vec![0, 0, 1, 0, 2, 0];
        let entry = |w: usize, bits: usize| {
            let stride = (w * bits).div_ceil(32) * 4;
            40 + 4 * (1 << bits) + stride * w + w.div_ceil(32) * 4 * w
        };
        let sizes = [(16, 4), (side, 8)];
        let mut off = 6 + 16 * sizes.len();
        let mut body = Vec::new();
        for &(w, bits) in &sizes {
            f.extend([w as u8, w as u8, 0, 0, 1, 0, bits as u8, 0]);
            f.extend((entry(w, bits) as u32).to_le_bytes());
            f.extend((off as u32).to_le_bytes());
            off += entry(w, bits);
            let mut h = Vec::new();
            for v in [40u32, w as u32, 2 * w as u32] {
                h.extend(v.to_le_bytes());
            }
            h.extend([1, 0, bits as u8, 0]);
            h.extend([0u8; 24]);
            // Palette: 0 black, 1 orange, 2 the edge (orange at half).
            let mut pal = vec![0u8; 4 * (1 << bits)];
            pal[4..8].copy_from_slice(&[0, 0x60, 0xFF, 0]);
            pal[8..12].copy_from_slice(&[0, 0x30, 0x80, 0]);
            h.extend(pal);
            let stride = (w * bits).div_ceil(32) * 4;
            for y in (0..w).rev() {
                let mut row = vec![0u8; stride];
                for x in 0..w {
                    let (dx, dy) = (2 * x as i64 + 1 - w as i64, 2 * y as i64 + 1 - w as i64);
                    let r2 = dx * dx + dy * dy;
                    let r = (w as i64 - 6) * (w as i64 - 6);
                    let k = if (r2 - r).abs() < 4 * w as i64 {
                        1
                    } else if (r2 - r).abs() < 8 * w as i64 {
                        2
                    } else {
                        0
                    };
                    if bits == 8 {
                        row[x] = k;
                    } else {
                        row[x / 2] |= k << (4 * (1 - x % 2));
                    }
                }
                h.extend(row);
            }
            h.extend(vec![0u8; w.div_ceil(32) * 4 * w]);
            body.extend(h);
        }
        f.extend(body);
        f
    }

    fn at(px: &[u8], side: usize, x: usize, y: usize) -> u32 {
        get(px, y * side + x)
    }

    #[test]
    fn the_largest_deepest_entry_is_read_and_its_black_taken_off() {
        let f = ring_ico(32);
        let mut work = vec![0u8; 16 * 1024];
        assert_eq!(decode(&f, &mut work), Some(32));
        // The ring's orange, opaque, as the palette says.
        assert_eq!(at(&work, 32, 16, 3), 0xFFFF_6000);
        assert!(key_black(&mut work, 32));
        // Corners and the middle see through; the ring stays orange.
        assert_eq!(at(&work, 32, 0, 0), 0);
        assert_eq!(at(&work, 32, 16, 16), 0);
        assert_eq!(at(&work, 32, 16, 3), 0xFFFF_6000);
        // The edge's half orange: half covered, colour the orange's.
        let edge = (0..32)
            .map(|y| at(&work, 32, 16, y))
            .find(|p| p >> 24 != 0 && p >> 24 != 255)
            .expect("an edge pixel");
        assert_eq!(edge & 0xFF_FFFF, 0xFF_6000);
        assert_eq!(edge >> 24, 0x80);
        // Keyed once: no black ring now, so a second key does nothing.
        assert!(!key_black(&mut work, 32));
    }

    #[test]
    fn enlarged_and_shrunk_the_ring_keeps_its_colour_and_a_sharp_edge() {
        let f = ring_ico(32);
        for side in [64usize, 48, 32, 24] {
            let mut work = vec![0u8; 16 * 1024];
            let mut out = vec![0u8; side * side * 4];
            assert!(icon(&f, &mut work, &mut out, side));
            assert_eq!(at(&out, side, 0, 0), 0, "{side}: a corner shows through");
            assert_eq!(at(&out, side, side / 2, side / 2), 0, "{side}: the middle");
            // Every visible pixel is the logo's orange (no black fringe).
            let mut partial = 0;
            let mut solid = 0;
            for i in 0..side * side {
                let p = get(&out, i);
                let a = p >> 24;
                if a == 0 {
                    continue;
                }
                let (r, g, b) = (p >> 16 & 0xFF, p >> 8 & 0xFF, p & 0xFF);
                assert!(
                    r >= 0xF0 && (0x50..=0x70).contains(&g) && b < 0x10,
                    "{side}: {p:08x}"
                );
                if a == 255 { solid += 1 } else { partial += 1 }
            }
            assert!(solid > 0, "{side}: the ring is drawn");
            // Enlarged or 1:1, a sharp edge: few pixels part covered
            // against the solid ones (shrunk, a 3 px ring is mostly edge).
            if side >= 32 {
                assert!(
                    partial * 2 < solid * 3,
                    "{side}: {partial} part, {solid} solid"
                );
            }
        }
    }

    #[test]
    fn a_tga_is_read_top_down_or_bottom_up() {
        let mut f = vec![0u8, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 2, 0, 32, 0x08];
        // Bottom up: the first row in the file is the picture's last.
        for p in [
            [1u8, 2, 3, 255],
            [4, 5, 6, 255],
            [7, 8, 9, 255],
            [0, 0, 0xFF, 255],
        ] {
            f.extend(p);
        }
        let mut px = vec![0u8; 64];
        assert_eq!(decode(&f, &mut px), Some(2));
        assert_eq!(at(&px, 2, 0, 0), 0xFF09_0807);
        assert_eq!(at(&px, 2, 0, 1), 0xFF03_0201);
        f[17] |= 0x20;
        assert_eq!(decode(&f, &mut px), Some(2));
        assert_eq!(at(&px, 2, 0, 0), 0xFF03_0201);
    }

    #[test]
    fn a_damaged_file_is_refused_without_a_panic_and_out_untouched() {
        let f = ring_ico(32);
        let mut work = vec![0u8; 16 * 1024];
        let mut out = vec![0xAAu8; 48 * 48 * 4];
        // Every truncation: refused, `out` untouched, but while the 16 px
        // entry is whole and the 32 px one's header not yet there, the
        // 16 px is taken (6 + 2 x 16 + its 296 bytes; then a 40-byte
        // header).
        for n in 0..f.len() {
            if icon(&f[..n], &mut work, &mut out, 48) {
                assert!((334..374).contains(&n), "{n}");
                out.fill(0xAA);
            } else {
                assert!(out.iter().all(|&b| b == 0xAA), "{n}");
            }
        }
        for i in 0..f.len().min(400) {
            for v in [0u8, 0xFF, 0x7F] {
                let mut g = f.clone();
                g[i] = v;
                let _ = icon(&g, &mut work, &mut out, 48);
            }
        }
        // Not an icon at all, and a pack slot too small.
        let mut out = vec![0xAAu8; 48 * 48 * 4];
        assert!(!icon(b"PK\x03\x04 not an icon", &mut work, &mut out, 48));
        assert!(out.iter().all(|&b| b == 0xAA));
        assert!(!icon(&f, &mut work, &mut out[..100], 48));
        // A source bigger than the work room isn't taken (the 16 px is).
        let mut small = vec![0u8; 20 * 20 * 4];
        assert_eq!(decode(&f, &mut small), Some(16));
    }

    /// A program of ours with one icon in its resources, laid out as a
    /// linker does: its icon is read; cut short anywhere, none is, and
    /// nothing panics.
    #[test]
    fn a_program_s_own_icon_is_read_from_its_resources() {
        let ico = ring_ico(32);
        let (w, bits, off) = ico_pick(&ico, 64).unwrap();
        assert_eq!(w, 32);
        let pic = &ico[off..];
        let mut f = vec![0u8; 0x400];
        let put = |f: &mut Vec<u8>, at: usize, b: &[u8]| {
            let n = f.len().max(at + b.len());
            f.resize(n, 0);
            f[at..at + b.len()].copy_from_slice(b);
        };
        put(&mut f, 0, b"MZ");
        put(&mut f, 0x3C, &0x80u32.to_le_bytes());
        put(&mut f, 0x80, b"PE\0\0");
        put(&mut f, 0x86, &1u16.to_le_bytes());
        put(&mut f, 0x94, &0xE0u16.to_le_bytes());
        put(&mut f, 0x98, &0x10Bu16.to_le_bytes());
        put(&mut f, 0x98 + 112, &0x5000u32.to_le_bytes());
        for (k, v) in [0x2000u32, 0x5000, 0x2000, 0x400].into_iter().enumerate() {
            put(&mut f, 0x80 + 24 + 0xE0 + 8 + 4 * k, &v.to_le_bytes());
        }
        // two kinds, each one number, each one language, each its data
        let r = 0x400;
        let dir = |f: &mut Vec<u8>, at: usize, e: &[(u32, u32)]| {
            put(f, r + at + 14, &(e.len() as u16).to_le_bytes());
            for (k, (id, to)) in e.iter().enumerate() {
                put(f, r + at + 16 + 8 * k, &id.to_le_bytes());
                put(f, r + at + 20 + 8 * k, &to.to_le_bytes());
            }
        };
        const SUB: u32 = 0x8000_0000;
        dir(&mut f, 0, &[(3, SUB | 0x40), (14, SUB | 0x60)]);
        dir(&mut f, 0x40, &[(7, SUB | 0x80)]);
        dir(&mut f, 0x60, &[(1, SUB | 0xA0)]);
        dir(&mut f, 0x80, &[(1033, 0xC0)]);
        dir(&mut f, 0xA0, &[(1033, 0xD0)]);
        put(&mut f, r + 0xC0, &0x5200u32.to_le_bytes());
        put(&mut f, r + 0xC4, &(pic.len() as u32).to_le_bytes());
        put(&mut f, r + 0xD0, &0x5100u32.to_le_bytes());
        put(&mut f, r + 0xD4, &20u32.to_le_bytes());
        put(&mut f, r + 0x104, &1u16.to_le_bytes());
        put(&mut f, r + 0x100 + 6 + 12, &7u16.to_le_bytes());
        put(&mut f, r + 0x200, pic);
        let read = |len: usize, out: &mut [u8]| {
            let (mut room, mut work) = (vec![0; PROGRAM_ROOM], vec![0; 16 * 1024]);
            let mut from = |at: u32, b: &mut [u8]| {
                let at = at as usize;
                f[..len]
                    .get(at..at + b.len())
                    .map(|s| b.copy_from_slice(s))
                    .is_some()
            };
            program(&mut from, &mut room, &mut work, out, 48)
        };
        let (mut got, mut want) = (vec![0; 48 * 48 * 4], vec![0; 48 * 48 * 4]);
        assert!(read(f.len(), &mut got));
        assert!(icon(&ico, &mut vec![0; 16 * 1024], &mut want, 48));
        assert!(bits <= 8 && got == want, "the same picture as its .ico");
        for len in (0..f.len()).step_by(37) {
            assert!(!read(len, &mut got), "cut at {len}");
        }
    }
}

/// The real game's file through [`icon`] on the PC, for a look sheet
/// (`RP_GAME_ICO` the file, `RP_GAME_ICO_OUT` a folder: `icon<side>.rgba`
/// written, straight ARGB words). Never run in CI: the file is the game's.
#[cfg(test)]
#[test]
#[ignore = "needs the game's own file"]
fn render_the_games_own_icon() {
    let file = std::fs::read(std::env::var("RP_GAME_ICO").expect("RP_GAME_ICO")).expect("read");
    let dir = std::env::var("RP_GAME_ICO_OUT").expect("RP_GAME_ICO_OUT");
    for side in [64usize, 48, 32, 24] {
        let mut work = vec![0u8; 16 * 1024];
        let mut out = vec![0u8; side * side * 4];
        assert!(icon(&file, &mut work, &mut out, side));
        std::fs::write(format!("{dir}/icon{side}.rgba"), &out).expect("write");
    }
}
