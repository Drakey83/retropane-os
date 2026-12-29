//! What a provider sends made what the X51v reads: a long forecast cut to
//! its hours and days, the rain's nine tiles made one frame.

use rp_weather::rprn;
use rp_weather::tiles::{VIEW_H, VIEW_W};

/// `json` with each array named in `keep` (at any depth) cut to its first
/// so many elements, byte for byte otherwise (quality audit C103: Tempest's
/// 95 KB to about 15). Anything unexpected gives `json` back whole: the
/// X51v's own reader is the judge.
#[must_use]
pub fn arrays(json: &[u8], keep: &[(&str, usize)]) -> Vec<u8> {
    const DEEP: usize = 64;
    let mut out = Vec::with_capacity(json.len());
    let (mut limit, mut seen) = ([None::<usize>; DEEP], [0usize; DEEP]);
    let (mut depth, mut skip) = (0usize, None::<usize>);
    let (mut in_string, mut escaped) = (false, false);
    let (mut from, mut last, mut key) = (0, None::<&[u8]>, None::<&[u8]>);
    for (i, &c) in json.iter().enumerate() {
        let mut emit = skip.is_none();
        if in_string {
            if escaped {
                escaped = false;
            } else if c == b'\\' {
                escaped = true;
            } else if c == b'"' {
                in_string = false;
                last = Some(&json[from..i]);
            }
        } else {
            match c {
                b'"' => {
                    in_string = true;
                    from = i + 1;
                    last = None;
                }
                b':' => key = last,
                b'{' | b'[' => {
                    depth += 1;
                    if depth >= DEEP {
                        return json.to_vec();
                    }
                    (limit[depth], seen[depth]) = (None, 0);
                    if c == b'['
                        && skip.is_none()
                        && let Some(k) = key
                        && let Some(&(_, n)) = keep.iter().find(|(name, _)| name.as_bytes() == k)
                    {
                        limit[depth] = Some(n);
                        if n == 0 {
                            skip = Some(depth);
                        }
                    }
                    key = None;
                }
                b'}' | b']' => {
                    if skip == Some(depth) {
                        skip = None;
                        emit = true;
                    }
                    if depth == 0 {
                        return json.to_vec();
                    }
                    depth -= 1;
                    key = None;
                }
                b',' => {
                    if skip.is_none()
                        && let Some(n) = limit[depth]
                    {
                        seen[depth] += 1;
                        if seen[depth] == n {
                            skip = Some(depth);
                            emit = false;
                        }
                    }
                    key = None;
                }
                _ => {}
            }
        }
        if emit {
            out.push(c);
        }
    }
    if depth == 0 && !in_string && skip.is_none() {
        out
    } else {
        json.to_vec()
    }
}

/// A tile's side.
pub const TILE: usize = 256;

/// The view's rain from its 3 x 3 grid of tiles (ARGB, row by row; `None`
/// past a pole), its top left at (`ox`, `oy`) in the grid, as the X51v
/// reads it ([`rprn`]); `None` with more than 255 colors.
#[must_use]
pub fn rain(tiles: &[Option<Vec<u32>>; 9], ox: usize, oy: usize) -> Option<Vec<u8>> {
    let at = |x: usize, y: usize| -> u32 {
        let (x, y) = (ox + x, oy + y);
        tiles
            .get(y / TILE * 3 + x / TILE)
            .and_then(Option::as_ref)
            .and_then(|t| t.get(y % TILE * TILE + x % TILE))
            .map_or(0, |&c| if c >> 24 == 0 { 0 } else { c })
    };
    let mut pal: Vec<u32> = Vec::new();
    let mut runs = Vec::new();
    for y in 0..VIEW_H {
        let mut x = 0;
        while x < VIEW_W {
            let c = at(x, y);
            let len = (1..255.min(VIEW_W - x))
                .find(|&k| at(x + k, y) != c)
                .unwrap_or(255.min(VIEW_W - x));
            let idx = if c == 0 {
                0
            } else if let Some(k) = pal.iter().position(|&p| p == c) {
                k + 1
            } else {
                pal.push(c);
                pal.len()
            };
            runs.extend([len as u8, u8::try_from(idx).ok()?]);
            x += len;
        }
    }
    if pal.is_empty() {
        pal.push(0);
    }
    let mut f = rprn::MAGIC.to_vec();
    f.push(rprn::VERSION);
    f.extend((VIEW_W as u16).to_le_bytes());
    f.extend((VIEW_H as u16).to_le_bytes());
    f.push(pal.len() as u8);
    for c in &pal {
        f.extend(c.to_le_bytes());
    }
    f.extend(runs);
    Some(f)
}
