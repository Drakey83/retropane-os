//! Received frames kept in the OS's own memory, between the radio's thread,
//! which takes them off the chip the moment its line falls, and the loop,
//! which opens and answers them when it comes round.
//!
//! Rule 0. The ACX100 holds eight full frames, 16 ms of a full-speed
//! download, and what comes with none free is lost. Windows Mobile's driver
//! empties it from an interrupt thread into packets of its own, one
//! allocated and queued for each frame. Ours writes frames end to end in one
//! piece of memory lent to it, the same the firmware's bring-up works in and
//! nobody else needs while joined: no allocation, no list, no copy but the
//! one off the chip and the one into the opener's buffer, and 64 KB holds
//! 42 full frames, over the 42 to 102 ms the loop can be away drawing.

use rp_drv_acx100::MAX_FRAME;

/// Before each frame: its length (16 bits), its level, one spare.
const HEAD: usize = 4;
/// What the longest frame takes, its words before it.
const MOST: usize = (HEAD + MAX_FRAME).next_multiple_of(4);
/// A length that says "go on from the start".
const WRAP: u16 = u16::MAX;

/// The frames kept, oldest first.
#[derive(Debug)]
pub struct Pool {
    room: &'static mut [u8],
    /// Where the oldest is, and where the next goes.
    head: usize,
    tail: usize,
    held: u16,
    /// The most held at once, every frame ever kept, and the looks that
    /// found no room for one.
    pub most: u16,
    /// (see [`Pool::most`])
    pub kept: u32,
    /// (see [`Pool::most`])
    pub full: u32,
}

impl Pool {
    /// Frames kept in `room`; `None` when it holds fewer than two.
    #[must_use]
    pub fn new(room: &'static mut [u8]) -> Option<Self> {
        (room.len() >= 2 * MOST + HEAD).then_some(Self {
            room,
            head: 0,
            tail: 0,
            held: 0,
            most: 0,
            kept: 0,
            full: 0,
        })
    }

    /// Frames held now.
    #[must_use]
    pub fn held(&self) -> u16 {
        self.held
    }

    /// Every frame dropped (another channel's, another network's).
    pub fn clear(&mut self) {
        (self.head, self.tail, self.held) = (0, 0, 0);
    }

    /// Where the next frame goes: the longest one's room, after its words.
    /// `None`: no room (counted).
    #[expect(
        clippy::should_implement_trait,
        reason = "what it gives is borrowed from it, which no iterator can say"
    )]
    pub fn next(&mut self) -> Option<&mut [u8]> {
        if self.held == 0 {
            (self.head, self.tail) = (0, 0);
        }
        // the free part from the tail on: to the head when it is ahead,
        // else to the end, where one mark's words are always left
        let ahead = self.held > 0 && self.head >= self.tail;
        let end = if ahead {
            self.head
        } else {
            self.room.len() - HEAD
        };
        if end.saturating_sub(self.tail) < MOST {
            if ahead || self.head < MOST {
                self.full = self.full.wrapping_add(1);
                return None;
            }
            self.room[self.tail..self.tail + 2].copy_from_slice(&WRAP.to_le_bytes());
            self.tail = 0;
        }
        let at = self.tail + HEAD;
        self.room.get_mut(at..at + MAX_FRAME)
    }

    /// The frame [`Self::next`]'s room was filled with: `len` bytes at
    /// `level`.
    pub fn keep(&mut self, len: usize, level: u8) {
        let len = len.min(MAX_FRAME);
        let [a, b] = (len as u16).to_le_bytes();
        self.room[self.tail..self.tail + HEAD].copy_from_slice(&[a, b, level, 0]);
        self.tail += (HEAD + len).next_multiple_of(4);
        self.held += 1;
        self.most = self.most.max(self.held);
        self.kept = self.kept.wrapping_add(1);
    }

    /// The oldest frame into `buf`: its length and level.
    pub fn take(&mut self, buf: &mut [u8]) -> Option<(usize, u8)> {
        if self.held == 0 {
            return None;
        }
        let mut h = [0; HEAD];
        h.copy_from_slice(&self.room[self.head..self.head + HEAD]);
        if u16::from_le_bytes([h[0], h[1]]) == WRAP {
            self.head = 0;
            h.copy_from_slice(&self.room[..HEAD]);
        }
        let len = usize::from(u16::from_le_bytes([h[0], h[1]]));
        let at = self.head + HEAD;
        let n = len.min(buf.len());
        buf[..n].copy_from_slice(&self.room[at..at + n]);
        self.head += (HEAD + len).next_multiple_of(4);
        self.held -= 1;
        Some((n, h[2]))
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::boxed::Box;
    use std::collections::VecDeque;
    use std::vec;
    use std::vec::Vec;

    use super::*;

    fn pool(n: usize) -> Pool {
        Pool::new(Box::leak(vec![0xEE; n].into_boxed_slice())).expect("room")
    }

    fn put(p: &mut Pool, f: &[u8], level: u8) -> bool {
        let Some(r) = p.next() else { return false };
        r[..f.len()].copy_from_slice(f);
        p.keep(f.len(), level);
        true
    }

    #[test]
    fn too_small_a_room_is_refused() {
        assert!(Pool::new(Box::leak(vec![0; 2 * MOST].into_boxed_slice())).is_none());
    }

    /// Frames of every length, put and taken in uneven bursts, come out
    /// whole and in order, round the room's end many times over.
    #[test]
    fn every_frame_comes_out_as_it_went_in_and_in_order() {
        for size in [2 * MOST + HEAD, 3 * MOST + 40, 64 * 1024] {
            let mut p = pool(size);
            let mut model: VecDeque<(Vec<u8>, u8)> = VecDeque::new();
            let (mut x, mut refused) = (0x1234_5678u32, 0);
            let mut draw = || {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                x >> 8
            };
            let mut buf = [0u8; MAX_FRAME];
            for i in 0..40_000u32 {
                if draw() % 100 < if i / 500 % 2 == 0 { 60 } else { 40 } {
                    let n = match draw() % 4 {
                        0 => MAX_FRAME,
                        1 => 1476,
                        _ => 1 + (draw() as usize) % 300,
                    };
                    let f: Vec<u8> = (0..n).map(|k| (k as u32 ^ i) as u8).collect();
                    if put(&mut p, &f, i as u8) {
                        model.push_back((f, i as u8));
                    } else {
                        refused += 1;
                        assert!(!model.is_empty(), "an empty pool always has room");
                    }
                } else {
                    let got = p.take(&mut buf);
                    let want = model.pop_front();
                    assert_eq!(got, want.as_ref().map(|(f, l)| (f.len(), *l)));
                    if let Some((f, _)) = want {
                        assert_eq!(&buf[..f.len()], &f[..]);
                    }
                }
                assert_eq!(usize::from(p.held()), model.len());
            }
            assert!(refused > 0, "filled at times");
            assert_eq!(p.full, refused);
        }
    }

    /// What it is for: the frames of a full-speed download while the loop
    /// is away its longest.
    #[test]
    fn it_holds_a_tenth_of_a_second_of_full_frames() {
        let mut p = pool(64 * 1024);
        let mut n = 0;
        while put(&mut p, &[7; 1476], 90) {
            n += 1;
        }
        assert_eq!(n, 43);
        p.clear();
        assert!(p.take(&mut [0; MAX_FRAME]).is_none());
        assert!(put(&mut p, &[1; 60], 1));
    }
}
