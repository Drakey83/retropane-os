//! What each end can do, said once as the link is made.

use crate::frame::DATA;

/// The speeds by their bit, slowest first; bit 1 is where every link begins.
const SPEEDS: [u32; 6] = [2_400, 9_600, 19_200, 38_400, 57_600, 115_200];
/// The speed every link begins and ends at.
pub const START: u32 = 9_600;
/// The bytes to settle on at 115,200 baud, by bit.
const FILLS: [u8; 8] = [48, 24, 12, 5, 3, 2, 1, 0];
/// The rest an end needs after it sent before it can hear, in ms, by bit
/// (under a millisecond is one).
const RESTS: [u8; 8] = [10, 5, 1, 1, 1, 1, 1, 0];
/// How long nothing may be heard before the link is given up, seconds.
const LOST: [u8; 8] = [3, 8, 12, 16, 20, 25, 30, 40];

/// One end's abilities, as bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Qos {
    speeds: u8,
    sizes: u8,
    fills: u8,
    rest: u8,
    lost: u8,
}

/// This device's: 9,600 to 115,200 baud (the port's slow standard), frames
/// of up to 2,048 bytes one a turn. The five settling bytes and the 10 ms
/// rest are the careful values until a run on the X51v times its part.
pub const OURS: Qos = Qos {
    speeds: 0x3E,
    sizes: 0x3F,
    fills: 0x08,
    rest: 0x01,
    lost: 0x07,
};

/// What two ends agreed on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Agreed {
    /// The line's speed.
    pub speed: u32,
    /// The most data the other end takes in a frame at that speed.
    pub size: usize,
    /// The bytes it needs to settle on.
    pub fills: u16,
    /// The rest it needs before it can hear, ms.
    pub rest: u8,
    /// Nothing heard this long is the end, ms.
    pub lost: u32,
}

/// The highest bit set, `none` where there is none.
const fn top(bits: u8, none: usize) -> usize {
    match bits.checked_ilog2() {
        Some(b) => b as usize,
        None => none,
    }
}

impl Qos {
    /// The bytes that say it.
    #[must_use]
    pub const fn said(&self) -> [u8; 21] {
        [
            0x01,
            1,
            self.speeds, // speed
            0x82,
            1,
            0x01, // the longest turn: 500 ms, the slow speeds' only one
            0x83,
            1,
            self.sizes, // a frame's data
            0x84,
            1,
            0x01, // frames a turn: one
            0x85,
            1,
            self.fills, // settling bytes
            0x86,
            1,
            self.rest, // rest before hearing
            0x08,
            1,
            self.lost, // when to give up
        ]
    }

    /// Read from the other end's. What it leaves out is the standard's least.
    #[must_use]
    pub fn read(mut b: &[u8]) -> Self {
        let mut q = Self {
            speeds: 0x02,
            sizes: 0x01,
            fills: 0x01,
            rest: 0x01,
            lost: 0x01,
        };
        while let [id, n, rest @ ..] = b {
            let Some((value, after)) = rest.split_at_checked(usize::from(*n)) else {
                break;
            };
            if let Some(&v) = value.first() {
                match id {
                    0x01 => q.speeds = v,
                    0x83 => q.sizes = v,
                    0x85 => q.fills = v,
                    0x86 => q.rest = v,
                    0x08 => q.lost = v,
                    _ => {}
                }
            }
            b = after;
        }
        q
    }

    /// What this end and `peer` agree on: both work it out alike.
    #[must_use]
    pub fn agree(&self, peer: &Self) -> Agreed {
        let speed = SPEEDS[top(self.speeds & peer.speeds & 0x3F, 1)];
        // no turn may pass 500 ms: a slow line carries less in one
        let fits = match speed {
            ..=9_600 => 256,
            19_200 => 512,
            38_400 => 1024,
            _ => DATA,
        };
        let fills = u32::from(FILLS[peer.fills.trailing_zeros().min(7) as usize]);
        Agreed {
            speed,
            size: (64usize << top(peer.sizes & 0x3F, 0)).min(fits),
            fills: (fills * speed).div_ceil(115_200) as u16,
            rest: RESTS[peer.rest.trailing_zeros().min(7) as usize],
            lost: u32::from(LOST[top(self.lost & peer.lost, 0)]) * 1_000,
        }
    }
}
