//! A serial port's run of words, both ways at once, by two DMA channels
//! ([`rp_hal_api::SpiRunner`]): the touch screen's whole reading with the
//! processor elsewhere (R1355).
//!
//! What is sent is one word over and over, so a leg out is one descriptor
//! that never moves its source; what comes back and isn't wanted goes over
//! one word again and again. A reading's 214 conversions take 2 lines of
//! words, 11 descriptors and 26 kept answers, not two buffers of 856 bytes.

use rp_hal_api::SpiLeg;

use crate::dmachain::CHAIN_STOP;

/// The most legs of a run.
pub const LEGS: usize = 4;
/// The most answers kept.
pub const KEPT: usize = 32;

/// `DCMD`: one side counts up, or neither; which side's request paces it; 8
/// bytes a request, words.
const INC_TRG: u32 = 1 << 30;
const FLOW_SRC: u32 = 1 << 29;
const FLOW_TRG: u32 = 1 << 28;
const WORDS: u32 = 1 << 16 | 3 << 14;

/// What a run needs in memory, whole cache lines, the lines the controller
/// writes apart from those it reads.
#[repr(C, align(32))]
#[derive(Debug)]
pub struct Room {
    kept: [u32; KEPT],
    dropped: [u32; 8],
    words: [u32; 8],
    out: [[u32; 4]; LEGS],
    back: [[u32; 4]; 2 * LEGS],
}

impl Room {
    /// Empty.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            kept: [0; KEPT],
            dropped: [0; 8],
            words: [0; 8],
            out: [[0; 4]; LEGS],
            back: [[0; 4]; 2 * LEGS],
        }
    }
}

impl Default for Room {
    fn default() -> Self {
        Self::new()
    }
}

/// Where a run's parts are, as the controller sees them.
#[cfg_attr(not(all(target_arch = "arm", target_os = "none")), allow(dead_code))]
#[derive(Clone, Copy, Debug)]
struct Places {
    kept: u32,
    dropped: u32,
    words: u32,
    out: u32,
    back: u32,
    data: u32,
}

/// `legs`' chains built; how many descriptors go out and come back, and how
/// many answers are kept. `None`: more than there is room for, or an odd count
/// (the port asks for two words at a time).
#[cfg_attr(
    not(all(target_arch = "arm", target_os = "none", not(feature = "user"))),
    allow(dead_code)
)]
fn chains(room: &mut Room, at: Places, legs: &[SpiLeg]) -> Option<(usize, usize, usize)> {
    if legs.is_empty() || legs.len() > LEGS {
        return None;
    }
    let (mut n, mut kept) = (0, 0);
    for (i, l) in legs.iter().enumerate() {
        let (skip, keep) = (u32::from(l.skip), u32::from(l.keep));
        let bytes = 4 * (skip + keep);
        if (skip | keep) & 1 != 0 || bytes == 0 || bytes > crate::dmachain::CHAIN_MOST {
            return None;
        }
        room.words[i] = l.word;
        let next = at.out + 16 * (i as u32 + 1);
        room.out[i] = [
            next,
            at.words + 4 * i as u32,
            at.data,
            FLOW_TRG | WORDS | bytes,
        ];
        for (count, to, inc) in [(skip, at.dropped, 0), (keep, at.kept + 4 * kept, INC_TRG)] {
            if count != 0 {
                let next = at.back + 16 * (n as u32 + 1);
                room.back[n] = [next, at.data, to, FLOW_SRC | WORDS | inc | (4 * count)];
                n += 1;
            }
        }
        kept += keep;
        if kept as usize > KEPT {
            return None;
        }
    }
    room.out[legs.len() - 1][0] = CHAIN_STOP;
    room.back[n - 1][0] = CHAIN_STOP;
    Some((legs.len(), n, kept as usize))
}

#[cfg(all(target_arch = "arm", target_os = "none", not(feature = "user")))]
pub use hw::SpiRun;

#[cfg(all(target_arch = "arm", target_os = "none", not(feature = "user")))]
mod hw {
    use super::{KEPT, Places, Room, chains};
    use crate::cpu;
    use crate::dma::Dma;
    use rp_hal_api::{DmaEngine, SpiLeg, SpiRunner};

    /// The two channels of one port.
    pub struct SpiRun {
        out: Dma,
        back: Dma,
        /// Its data register's physical address, and its requests: what it takes,
        /// what it gives.
        data: u32,
        asks: (u8, u8),
        room: &'static mut Room,
        kept: usize,
    }

    impl SpiRun {
        /// Runs on the port whose data register is at `data`, asking by `takes`
        /// and `gives`.
        pub fn new(
            out: Dma,
            back: Dma,
            data: u32,
            (takes, gives): (u8, u8),
            room: &'static mut Room,
        ) -> Self {
            Self {
                out,
                back,
                data,
                asks: (takes, gives),
                room,
                kept: 0,
            }
        }
    }

    fn phys(virt: *const u32) -> u32 {
        crate::devmap::pa(virt as usize) as u32
    }

    impl SpiRunner for SpiRun {
        fn start(&mut self, legs: &[SpiLeg]) -> bool {
            self.stop();
            let r = &mut *self.room;
            let at = Places {
                kept: phys(r.kept.as_ptr()),
                dropped: phys(r.dropped.as_ptr()),
                words: phys(r.words.as_ptr()),
                out: phys(r.out.as_ptr().cast()),
                back: phys(r.back.as_ptr().cast()),
                data: self.data,
            };
            let Some((out, back, kept)) = chains(r, at, legs) else {
                return false;
            };
            self.kept = kept;
            // nothing of these lines written back over the answers
            cpu::clean_invalidate_range(r.kept.as_ptr() as u32, 4 * (KEPT as u32 + 8));
            cpu::clean_range(r.words.as_ptr() as u32, 32);
            // the answers' channel first: none is ever without a place
            self.back
                .arm_chain_paced(r.back[..back].as_flattened(), Some(self.asks.1))
                && self
                    .out
                    .arm_chain_paced(r.out[..out].as_flattened(), Some(self.asks.0))
        }

        fn done(&mut self) -> Option<bool> {
            let over = self.back.done()?;
            let r = &self.room;
            cpu::clean_invalidate_range(r.kept.as_ptr() as u32, 4 * KEPT as u32);
            Some(over)
        }

        fn kept(&self) -> &[u32] {
            &self.room.kept[..self.kept]
        }

        fn stop(&mut self) {
            self.out.abort();
            self.back.abort();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: Places = Places {
        kept: 0xA000_0000,
        dropped: 0xA000_0080,
        words: 0xA000_00A0,
        out: 0xA000_00C0,
        back: 0xA000_0100,
        data: 0x4100_0010,
    };
    const fn leg(word: u32, skip: u16, keep: u16) -> SpiLeg {
        SpiLeg { word, skip, keep }
    }

    #[test]
    fn the_room_is_whole_lines_in_the_order_the_places_say() {
        assert_eq!(size_of::<Room>() % 32, 0);
        assert_eq!(core::mem::offset_of!(Room, dropped), 0x80);
        assert_eq!(core::mem::offset_of!(Room, words), 0xA0);
        assert_eq!(core::mem::offset_of!(Room, out), 0xC0);
        assert_eq!(core::mem::offset_of!(Room, back), 0x100);
    }

    /// Walked as the controller does: as many words come back as go out, each
    /// leg its own word, the kept answers one behind the other.
    #[test]
    fn a_run_walked_sends_and_keeps_what_was_asked() {
        let legs = [
            leg(0xD1, 76, 8),
            leg(0x91, 76, 8),
            leg(0xB1, 36, 8),
            leg(0xC0, 0, 2),
        ];
        let mut r = Room::new();
        let (out, back, kept) = chains(&mut r, AT, &legs).unwrap();
        assert_eq!((out, back, kept), (4, 7, 26));
        let mut sent = 0;
        for (i, d) in r.out[..out].iter().enumerate() {
            let last = i + 1 == out;
            assert_eq!(
                d[0],
                if last {
                    CHAIN_STOP
                } else {
                    AT.out + 16 * (i as u32 + 1)
                }
            );
            assert_eq!((d[1], d[2]), (AT.words + 4 * i as u32, AT.data));
            assert_eq!(d[3] >> 28, 1, "paced by the port, neither side counting");
            assert_eq!(r.words[i], legs[i].word);
            sent += d[3] & 0x1FFF;
        }
        let (mut got, mut to) = (0, AT.kept);
        for (i, d) in r.back[..back].iter().enumerate() {
            let last = i + 1 == back;
            assert_eq!(
                d[0],
                if last {
                    CHAIN_STOP
                } else {
                    AT.back + 16 * (i as u32 + 1)
                }
            );
            assert_eq!(d[1], AT.data);
            let n = d[3] & 0x1FFF;
            assert_eq!(n % 8, 0, "whole requests");
            if d[3] & INC_TRG != 0 {
                assert_eq!(d[2], to);
                to += n;
            } else {
                assert_eq!(d[2], AT.dropped);
            }
            got += n;
        }
        assert_eq!((sent, got), (4 * 214, 4 * 214));
        assert_eq!(to, AT.kept + 4 * 26);
    }

    #[test]
    fn what_there_is_no_room_for_is_refused() {
        let mut r = Room::new();
        assert!(chains(&mut r, AT, &[]).is_none());
        assert!(chains(&mut r, AT, &[leg(1, 0, 2); 5]).is_none());
        assert!(chains(&mut r, AT, &[leg(1, 3, 2)]).is_none());
        assert!(chains(&mut r, AT, &[leg(1, 0, 0)]).is_none());
        assert!(chains(&mut r, AT, &[leg(1, 0, 34)]).is_none());
        assert!(chains(&mut r, AT, &[leg(1, 2048, 2)]).is_none());
        assert!(chains(&mut r, AT, &[leg(1, 0, 8); 4]).is_some());
    }
}
