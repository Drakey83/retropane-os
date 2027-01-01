//! GIF's first frame (GIF89a): LZW, its rows in order or in four passes.

use super::{Still, rgb};
use alloc::vec::Vec;

/// The most codes LZW has.
const CODES: usize = 4096;

fn le16(b: &[u8], at: usize) -> Option<usize> {
    Some(usize::from(*b.get(at)?) | usize::from(*b.get(at + 1)?) << 8)
}

pub fn read(file: &[u8]) -> Option<Still> {
    let flags = *file.get(10)?;
    let mut out = Still::blank(le16(file, 6)?, le16(file, 8)?)?;
    let table = |flags: u8, at: usize| {
        let n = 3 << ((flags & 7) + 1);
        (flags & 0x80 != 0).then(|| (file.get(at..at + n), at + n))
    };
    let (mut colors, mut at) = match table(flags, 13) {
        Some((t, end)) => (t?, end),
        None => (&[][..], 13),
    };
    let mut clear = None;
    loop {
        match *file.get(at)? {
            // an extension: the one that names the clear color is kept
            0x21 => {
                let label = *file.get(at + 1)?;
                if label == 0xF9 && *file.get(at + 3)? & 1 != 0 {
                    clear = Some(*file.get(at + 6)?);
                }
                at += 2;
                loop {
                    let n = usize::from(*file.get(at)?);
                    at += n + 1;
                    if n == 0 {
                        break;
                    }
                }
            }
            0x2C => break,
            _ => return None,
        }
    }
    let [x, y, w, h] = [1, 3, 5, 7].map(|k| le16(file, at + k));
    let (x, y, w, h) = (x?, y?, w?, h?);
    let flags = *file.get(at + 9)?;
    at += 10;
    if let Some((t, end)) = table(flags, at) {
        (colors, at) = (t?, end);
    }
    let mut n = 0usize;
    let passes: &[(usize, usize)] = if flags & 0x40 != 0 {
        &[(0, 8), (4, 8), (2, 4), (1, 2)]
    } else {
        &[(0, 1)]
    };
    let mut rows = passes.iter().flat_map(|&(from, by)| (from..h).step_by(by));
    let mut row = rows.next();
    let least = u32::from(*file.get(at)?);
    unpack(file, at + 1, least, &mut |c| {
        let Some(py) = row else { return false };
        let place = (x + n, y + py);
        if Some(c) != clear
            && place.0 < out.w
            && let Some([r, g, b]) = colors.get(usize::from(c) * 3..usize::from(c) * 3 + 3)
            && let Some(p) = out.px.get_mut(place.1 * out.w + place.0)
        {
            *p = rgb(*r, *g, *b);
        }
        n += 1;
        if n >= w {
            n = 0;
            row = rows.next();
        }
        true
    })?;
    Some(out)
}

/// The colors packed from `at` on, one at a time to `put`, until it wants no
/// more, they end, or are cut short.
fn unpack(file: &[u8], mut at: usize, least: u32, put: &mut dyn FnMut(u8) -> bool) -> Option<()> {
    if !(2..=8).contains(&least) {
        return None;
    }
    let (reset, end) = (1usize << least, (1usize << least) + 1);
    // Each code: the one before it, its last color, its length.
    let mut codes: Vec<(u16, u8)> = Vec::new();
    codes.try_reserve_exact(CODES).ok()?;
    codes.extend((0..=end).map(|k| (0, k as u8)));
    // (4 KB: on the heap, not in the frame)
    let mut run: Vec<u8> = Vec::new();
    run.try_reserve_exact(CODES + 1).ok()?;
    run.resize(CODES + 1, 0);
    let (mut bits, mut have, mut wide) = (0u32, 0, least + 1);
    let mut left = 0usize;
    let mut last: Option<usize> = None;
    let mut first = 0u8;
    loop {
        while have < wide {
            if left == 0 {
                left = usize::from(file.get(at).copied().unwrap_or(0));
                at += 1;
                if left == 0 {
                    return Some(());
                }
            }
            let Some(&b) = file.get(at) else {
                return Some(());
            };
            bits |= u32::from(b) << have;
            have += 8;
            at += 1;
            left -= 1;
        }
        let code = (bits & ((1 << wide) - 1)) as usize;
        bits >>= wide;
        have -= wide;
        if code == reset {
            codes.truncate(end + 1);
            wide = least + 1;
            last = None;
            continue;
        }
        if code == end || code > codes.len() || (code == codes.len() && last.is_none()) {
            return Some(());
        }
        // Its colors, the last first; one not known yet is the last one's
        // and that one's first again.
        let mut n = 0;
        let mut k = code;
        if code == codes.len() {
            run[0] = first;
            n = 1;
            k = last?;
        }
        while k > end {
            let (before, c) = *codes.get(k)?;
            *run.get_mut(n)? = c;
            n += 1;
            k = usize::from(before);
        }
        first = k as u8;
        *run.get_mut(n)? = first;
        for &c in run[..=n].iter().rev() {
            if !put(c) {
                return Some(());
            }
        }
        if let Some(l) = last
            && codes.len() < CODES
        {
            codes.push((l as u16, first));
            if codes.len() == 1 << wide && wide < 12 {
                wide += 1;
            }
        }
        last = Some(code);
    }
}
