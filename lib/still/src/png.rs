//! PNG (RFC 2083): every color kind and depth, its rows in order. One whose
//! rows come in seven passes is refused: no program of the time wrote them.

use super::{Still, be16, rgb};
use alloc::vec::Vec;

pub fn read(file: &[u8]) -> Option<Still> {
    let (w, h) = (be16(file, 18)?, be16(file, 22)?);
    if be16(file, 16)? | be16(file, 20)? != 0 {
        return None;
    }
    let (deep, kind, passes) = (*file.get(24)?, *file.get(25)?, *file.get(28)?);
    let lanes = match (kind, deep) {
        (0, 1 | 2 | 4 | 8 | 16) | (3, 1 | 2 | 4 | 8) => 1,
        (2, 8 | 16) => 3,
        (4, 8 | 16) => 2,
        (6, 8 | 16) => 4,
        _ => return None,
    };
    if passes != 0 {
        return None;
    }
    let mut out = Still::blank(w, h)?;
    let (mut packed, mut colors, mut clear) = (Vec::new(), &[][..], &[][..]);
    let mut at = 33;
    while let Some(head) = file.get(at..at + 8) {
        let n = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
        let end = (at + 8).checked_add(n)?.min(file.len());
        let body = &file[at + 8..end];
        match &head[4..] {
            b"PLTE" => colors = body,
            b"tRNS" => clear = body,
            b"IDAT" => {
                packed.try_reserve(body.len()).ok()?;
                packed.extend_from_slice(body);
            }
            b"IEND" => break,
            _ => {}
        }
        at = end + 4;
    }
    let bits = lanes * usize::from(deep);
    let (row, step) = ((w * bits).div_ceil(8), bits.div_ceil(8));
    let mut raw = Vec::new();
    raw.try_reserve_exact((row + 1) * h).ok()?;
    raw.resize((row + 1) * h, 0);
    rp_inflate::zlib(&packed, &mut raw).ok()?;
    drop(packed);
    let mut before: &mut [u8] = &mut [];
    for (line, to) in raw
        .chunks_exact_mut(row + 1)
        .zip(out.px.chunks_exact_mut(w))
    {
        let (filter, line) = line.split_first_mut()?;
        for k in 0..row {
            let up = before.get(k).copied().unwrap_or(0);
            let (left, over) = match k.checked_sub(step) {
                Some(j) => (line[j], before.get(j).copied().unwrap_or(0)),
                None => (0, 0),
            };
            let guess = match *filter {
                0 => 0,
                1 => left,
                2 => up,
                3 => (u16::from(left) + u16::from(up)).div_euclid(2) as u8,
                4 => rp_inflate::paeth(left, up, over),
                _ => return None,
            };
            line[k] = line[k].wrapping_add(guess);
        }
        let deep = usize::from(deep);
        // (a value's high byte; under 8 bits, the value itself)
        let value = |k: usize| match deep {
            16 => line[2 * k],
            8 => line[k],
            _ => line[k * deep / 8] >> (8 - deep - k * deep % 8) & ((1 << deep) - 1),
        };
        let whole = |k: usize| match deep {
            1 => value(k) * 255,
            2 => value(k) * 85,
            4 => value(k) * 17,
            _ => value(k),
        };
        let see = |c: u32, a: u8| c & 0x00FF_FFFF | u32::from(a) << 24;
        // (the one clear color of a kind with no alpha)
        let key = |k: usize| clear.get(2 * k + usize::from(deep != 16)).copied();
        for (x, o) in to.iter_mut().enumerate() {
            let l = x * lanes;
            *o = match kind {
                0 => {
                    let v = whole(l);
                    let gone = key(0) == Some(value(l));
                    see(rgb(v, v, v), if gone { 0 } else { 255 })
                }
                2 => {
                    let c = [value(l), value(l + 1), value(l + 2)];
                    let gone = (0..3).all(|k| key(k) == Some(c[k]));
                    see(rgb(c[0], c[1], c[2]), if gone { 0 } else { 255 })
                }
                3 => {
                    let i = usize::from(value(l));
                    let c = colors.get(3 * i..3 * i + 3).unwrap_or(&[0; 3]);
                    see(rgb(c[0], c[1], c[2]), clear.get(i).copied().unwrap_or(255))
                }
                4 => see(rgb(value(l), value(l), value(l)), value(l + 1)),
                _ => see(rgb(value(l), value(l + 1), value(l + 2)), value(l + 3)),
            };
        }
        before = line;
    }
    Some(out)
}
