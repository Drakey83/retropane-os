//! The radio's ACL buffers as this host counts them (HCI's flow control,
//! Core 4.1.1): how many are free, and whose the others are.
//!
//! Found: the radio reports sent pieces per link, and when a link ends it
//! reports nothing for the pieces still waiting on it; the host is to count
//! them free itself (Core 7.7.5, Disconnection Complete). Until 2026-12-15
//! this host never did, so every drop in the middle of a song shrank the
//! radio's room until Bluetooth was turned off (os-0038: "the radio full"
//! about 2,300 times in 10 s with the music at its lowest rate).
//!
//! Ours: each piece kept with its link until its report, so a link's end
//! gives back exactly its own, two links never mix (a controller beside a
//! headset), and the free count can never pass what the radio has.

/// Pieces kept until the radio reports them (more than any radio's buffers).
const FLIGHT: usize = 16;

/// The radio's buffers.
#[derive(Clone, Copy, Debug)]
pub struct Room {
    total: u16,
    free: u16,
    /// Each piece out: its link's handle and its bytes, oldest first.
    out: [(u16, u16); FLIGHT],
    n: usize,
    /// Buffers taken back as their link ended.
    pub rescued: u32,
}

impl Default for Room {
    fn default() -> Self {
        Self::new()
    }
}

impl Room {
    /// None until the radio says ([`Room::set`]).
    #[must_use]
    pub const fn new() -> Self {
        Self {
            total: 0,
            free: 0,
            out: [(0, 0); FLIGHT],
            n: 0,
            rescued: 0,
        }
    }

    /// The radio has `total`, all free.
    pub fn set(&mut self, total: u16) {
        *self = Self {
            total,
            free: total,
            rescued: self.rescued,
            ..Self::new()
        };
    }

    /// The free buffers.
    #[must_use]
    pub const fn free(&self) -> u16 {
        self.free
    }

    /// Whether the radio holds nothing to send.
    #[must_use]
    pub const fn idle(&self) -> bool {
        self.n == 0
    }

    /// The oldest piece of `handle` (of any link: `None`) off the list: its
    /// bytes.
    fn take(&mut self, handle: Option<u16>) -> Option<u16> {
        let i = self.out[..self.n]
            .iter()
            .position(|(h, _)| handle.is_none_or(|w| w == *h))?;
        let bytes = self.out[i].1;
        self.out.copy_within(i + 1..self.n, i);
        self.n -= 1;
        Some(bytes)
    }

    /// A piece of `bytes` handed over on `handle`.
    pub fn sent(&mut self, handle: u16, bytes: usize) {
        self.free = self.free.saturating_sub(1);
        if self.n == FLIGHT {
            let _ = self.take(None);
        }
        self.out[self.n] = (handle, u16::try_from(bytes).unwrap_or(u16::MAX));
        self.n += 1;
    }

    /// The radio reported `count` pieces of `handle` sent: their bytes.
    pub fn done(&mut self, handle: u16, count: u16) -> u64 {
        self.free = self.free.saturating_add(count).min(self.total);
        (0..count)
            .map_while(|_| self.take(Some(handle)))
            .map(u64::from)
            .sum()
    }

    /// `handle`'s link ended: its pieces free again; how many.
    pub fn gone(&mut self, handle: u16) -> u16 {
        let mut back = 0;
        while self.take(Some(handle)).is_some() {
            back += 1;
        }
        self.free = self.free.saturating_add(back).min(self.total);
        self.rescued = self.rescued.saturating_add(u32::from(back));
        back
    }

    /// Every piece out counted free again (the radio's reports of them
    /// lost: `rp_bt_x51v`'s stall check); how many.
    pub fn reclaim(&mut self) -> u16 {
        let back = self.n as u16;
        self.n = 0;
        self.free = self.total;
        back
    }

    /// The stream on `handle` back from a game with `free` buffers free: the
    /// rest are its.
    pub fn back_from_game(&mut self, free: u16, handle: u16) {
        let total = self.total;
        self.set(total);
        for _ in free..total {
            self.sent(handle, 0);
        }
    }
}

/// Each `(handle, count)` of a Number Of Completed Packets event (H4's byte
/// first); nothing for any other packet.
pub fn completed(p: &[u8]) -> impl Iterator<Item = (u16, u16)> + '_ {
    let rest = match p {
        [0x04, 0x13, _, count, rest @ ..] => &rest[..rest.len().min(usize::from(*count) * 4)],
        _ => &[][..],
    };
    rest.as_chunks::<4>().0.iter().map(|c| {
        (
            u16::from_le_bytes([c[0], c[1]]),
            u16::from_le_bytes([c[2], c[3]]),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// os-0038: a link that ended with pieces waiting kept their buffers for
    /// good; a few drops and the radio was always "full".
    #[test]
    fn a_link_that_ends_gives_back_its_buffers_and_no_other_s() {
        let mut r = Room::new();
        r.set(8);
        for drop in 0..20u16 {
            let (headset, pad) = (drop * 2 + 1, 0x80);
            for _ in 0..6 {
                r.sent(headset, 339);
            }
            r.sent(pad, 20);
            assert_eq!(r.free(), 1);
            assert_eq!(r.done(headset, 2), 678, "its bytes");
            assert_eq!(r.gone(headset), 4);
            assert_eq!(r.free(), 7, "drop {drop}: the controller's still out");
            assert_eq!(r.done(pad, 1), 20);
            assert_eq!(r.free(), 8, "whole after drop {drop}");
            assert!(r.idle());
        }
        assert_eq!(r.rescued, 80);
    }

    #[test]
    fn the_count_never_passes_the_radio_s_and_the_event_is_read_by_link() {
        let mut r = Room::new();
        r.set(4);
        assert_eq!(r.done(1, 9), 0);
        assert_eq!(r.free(), 4);
        // back from a game with one free: three are its stream's
        r.back_from_game(1, 5);
        assert_eq!((r.free(), r.gone(5), r.free()), (1, 3, 4));
        let ev = [0x04, 0x13, 9, 2, 1, 0, 3, 0, 0x2A, 0, 1, 0];
        let got: std::vec::Vec<_> = completed(&ev).collect();
        assert_eq!(got, [(1, 3), (0x2A, 1)]);
        assert_eq!(completed(&ev[..6]).count(), 0, "cut short");
        assert_eq!(completed(&[0x04, 0x0F, 4, 1, 1, 0, 3, 0]).count(), 0);
    }

    /// os-0043: five of six pieces never reported, the room stuck at one
    /// free; a reclaim puts it whole, and later reports of them can't
    /// push it past the radio's.
    #[test]
    fn a_reclaim_makes_the_room_whole_and_late_reports_stay_inside_it() {
        let mut r = Room::new();
        r.set(6);
        for _ in 0..5 {
            r.sent(3, 339);
        }
        assert_eq!(r.free(), 1);
        assert_eq!(r.reclaim(), 5);
        assert_eq!(r.free(), 6);
        assert!(r.idle());
        assert_eq!(r.done(3, 5), 0, "nothing of theirs left to count");
        assert_eq!(r.free(), 6);
        assert_eq!(r.reclaim(), 0);
    }
}
