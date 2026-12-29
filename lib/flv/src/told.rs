//! What the film's maker wrote of it in its first tag: names and values, one
//! after the other, some of them lists.

use super::{Source, be, peek};

/// Values looked at: a real file has a few dozen.
const VALUES: usize = 512;

/// A list of numbers: its first, and how many.
type List = (u64, u32);
/// A number in a list: a byte of kind and eight of value.
const EACH: u64 = 9;

#[derive(Clone, Copy, Debug)]
pub(super) struct Told {
    /// Microseconds.
    pub length: i64,
    pub width: u32,
    pub height: u32,
    /// How long a picture stays (us).
    pub each: u32,
    /// Where the key pictures are, and when (seconds).
    pub places: List,
    pub times: List,
}

impl Told {
    pub(super) const NONE: Self = Self {
        length: 0,
        width: 0,
        height: 0,
        each: 0,
        places: (0, 0),
        times: (0, 0),
    };

    /// Whether nothing was told yet.
    pub(super) const fn empty(&self) -> bool {
        self.length == 0 && self.width == 0 && self.places.1 == 0
    }

    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub(super) fn read(file: &mut dyn Source, at: u64, end: u64) -> Self {
        let mut told = Self::NONE;
        let _ = told.values(file, at, end);
        told
    }

    /// None where it ends or makes no sense: what was read till then counts.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn values(&mut self, file: &mut dyn Source, mut at: u64, end: u64) -> Option<()> {
        // First the note's own name, a value like the others.
        let (mut named, mut depth) = (false, 0u32);
        for _ in 0..VALUES {
            let mut name = [0; 16];
            if named {
                let mut b = [0; 2];
                (at + 3 <= end && file.read(at, &mut b)).then_some(())?;
                let long = be(&b);
                at += 2;
                let n = long.min(16) as usize;
                (at + long < end && file.read(at, &mut name[..n])).then_some(())?;
                at += long;
            }
            let mut b = [0; 14];
            let n = peek(file, at, &mut b)? as u64;
            let left = end.checked_sub(at).filter(|&l| l > 0)?.min(n) as usize;
            let b = &b[..left];
            let long = match b[0] {
                0 => {
                    let v = be(b.get(1..9)?);
                    self.number(name.split(|&c| c == 0).next()?, v);
                    9
                }
                1 => 2,
                2 => 3 + be(b.get(1..3)?),
                // More names and values, till an end of their own.
                3 | 8 => {
                    (named, depth) = (true, depth + 1);
                    if b[0] == 3 { 1 } else { 5 }
                }
                5 | 6 => 1,
                9 => {
                    depth = depth.checked_sub(1).filter(|&d| d > 0)?;
                    1
                }
                10 => {
                    let count = be(b.get(1..5)?);
                    // (of anything but numbers there is no telling the end)
                    if count > 0 && *b.get(5)? != 0 {
                        return None;
                    }
                    let list = (at + 5, count as u32);
                    match name.split(|&c| c == 0).next()? {
                        b"filepositions" => self.places = list,
                        b"times" => self.times = list,
                        _ => {}
                    }
                    5 + count * EACH
                }
                11 => 11,
                12 => 5 + be(b.get(1..5)?),
                _ => return None,
            };
            at += long;
        }
        None
    }

    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn number(&mut self, name: &[u8], v: u64) {
        let whole = |by| times(v, by).min(u32::MAX.into()) as u32;
        match name {
            b"duration" => self.length = times(v, 1_000_000).min(1 << 60) as i64,
            b"width" => self.width = whole(1),
            b"height" => self.height = whole(1),
            b"framerate" => {
                // (more than half a picture a second, fewer than 1000)
                let fast = times(v, 1 << 32);
                if fast > 1 << 31 && fast < 1000 << 32 {
                    self.each = ((1_000_000 << 32) / fast) as u32;
                }
            }
            _ => {}
        }
    }

    /// The place in the index `back` before the last at `ms` or before.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub(super) fn place(&self, file: &mut dyn Source, ms: i64, back: u32) -> Option<u64> {
        let mut get = |list: List, n: u32| {
            let mut b = [0; EACH as usize];
            let read = file.read(list.0 + u64::from(n) * EACH, &mut b);
            (read && b[0] == 0).then(|| be(&b[1..]))
        };
        let (mut low, mut high) = (0, self.places.1.min(self.times.1));
        // Every one before `low` is at the time or before it.
        while low < high {
            let middle = low + (high - low) / 2;
            if times(get(self.times, middle)?, 1000).min(1 << 62) as i64 <= ms {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        Some(times(get(self.places, low.checked_sub(1 + back)?)?, 1))
    }
}

/// A floating-point number's bits times `by`, whole: 0 for one below 0 or
/// none at all, the most there is for a wild one. In integers, as the PXA270
/// has no floating-point unit.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
#[inline(never)]
pub(super) fn times(bits: u64, by: u64) -> u64 {
    let (up, part) = ((bits >> 52) as u32, bits & ((1 << 52) - 1));
    if up == 0 || up > 0x7FF || (up == 0x7FF && part != 0) {
        return 0;
    }
    let n = u128::from(part | 1 << 52) * u128::from(by);
    // (0.12 is kept a hair below itself: times 1000 it is 120, not 119)
    let n = n + (n >> 52);
    let n = if up < 1075 {
        n >> (1075 - up).min(127)
    } else if n.leading_zeros() > up - 1075 {
        n << (up - 1075)
    } else {
        n.min(1) * u128::MAX
    };
    u64::try_from(n).unwrap_or(u64::MAX)
}
