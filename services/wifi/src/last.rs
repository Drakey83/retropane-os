//! What the last join of each network left (R888), so the next is quick:
//! the address the router gave, our own address there, the channel. A small
//! plain file on the card, a record per network by its name's mark, as
//! [`crate::manual`]'s. Nothing in it is a secret.
//!
//! Rule 0. Windows Mobile asked for a new address at every join with the
//! card's one factory address, the same on every network it ever met. Ours
//! had a random address at each power-up: private, but a stranger to the
//! router each time, which then handed out a new address after its own
//! check that nobody has it (the X51v 2026-12: joined in 171-335 ms, the
//! address at 1.4-1.7 s and up to 5.1 s, another one each time). Ours now
//! keeps one random address per network (as Android and iOS do: no tracking
//! from one network to another) and asks for the lease it had, which a
//! router grants in one exchange.

use rp_net::Ip;

/// Where it is kept.
pub const PATH: &str = "RetroPane/wifi/last.bin";
/// A record's length: the mark, the address, ours, the channel, one spare.
pub const RECORD: usize = 16;
/// Records kept (as many as the sealed store's networks).
pub const MAX: usize = 8;
/// The file's length.
pub const FILE: usize = RECORD * MAX;

/// A network's last join.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Last {
    /// The network's mark (its name's; never 0).
    pub tag: u32,
    /// The address the router gave (zeros: none yet).
    pub addr: Ip,
    /// Our own address on it.
    pub sta: [u8; 6],
    /// Its access point's channel.
    pub channel: u8,
}

impl Last {
    /// The address to ask for again, if one was given.
    #[must_use]
    pub fn ask(&self) -> Option<Ip> {
        (self.addr != [0; 4]).then_some(self.addr)
    }

    fn read(r: &[u8; RECORD]) -> Option<Self> {
        let l = Self {
            tag: u32::from_le_bytes([r[0], r[1], r[2], r[3]]),
            addr: [r[4], r[5], r[6], r[7]],
            sta: [r[8], r[9], r[10], r[11], r[12], r[13]],
            channel: r[14],
        };
        // our own address is unicast and locally administered, or the
        // record is damaged and not used
        (l.tag != 0 && l.sta[0] & 3 == 2).then_some(l)
    }
}

/// The network joined last, heard at this or better (dBm) on the channel it
/// had, is joined without the other ten listened to (ADR-0041 R16): 802.11b's
/// full 11 Mbit/s needs about -76 here, and the rest is margin for a hand.
pub const GOOD_DBM: i16 = -70;

/// The channel after `ch` in a pass of channels 1 to `n`, begun on `first`
/// where one is given: that one, then the others from 1 up.
#[must_use]
pub fn next_channel(first: Option<u8>, ch: u8, n: u8) -> Option<u8> {
    let mut k = if first == Some(ch) { 1 } else { ch + 1 };
    if first == Some(k) {
        k += 1;
    }
    (k <= n).then_some(k)
}

fn records(file: &[u8]) -> impl DoubleEndedIterator<Item = Last> {
    file.as_chunks::<RECORD>()
        .0
        .iter()
        .take(MAX)
        .filter_map(Last::read)
}

/// The record kept for `tag` in `file` (the bytes read, any length).
#[must_use]
pub fn find(file: &[u8], tag: u32) -> Option<Last> {
    records(file).rfind(|l| l.tag == tag)
}

/// The network joined last.
#[must_use]
pub fn newest(file: &[u8]) -> Option<Last> {
    records(file).next_back()
}

/// `tag`'s record removed, the rest closed up oldest first; whether one
/// was.
pub fn remove(file: &mut [u8; FILE], tag: u32) -> bool {
    let Some(i) = file
        .as_chunks::<RECORD>()
        .0
        .iter()
        .position(|r| tag != 0 && r[..4] == tag.to_le_bytes())
    else {
        return false;
    };
    file.copy_within((i + 1) * RECORD.., i * RECORD);
    file[FILE - RECORD..].fill(0);
    true
}

/// `l` kept, newest: its network's old record replaced, the oldest given
/// way when full. Whether the file changed (the card is written only then).
pub fn put(file: &mut [u8; FILE], l: Last) -> bool {
    if l.tag == 0 || newest(file) == Some(l) {
        return false;
    }
    remove(file, l.tag);
    let rs = file.as_chunks_mut::<RECORD>().0;
    if rs[MAX - 1][..4] != [0; 4] {
        rs.copy_within(1.., 0);
        rs[MAX - 1] = [0; RECORD];
    }
    if let Some(r) = rs.iter_mut().find(|r| r[..4] == [0; 4]) {
        r[..4].copy_from_slice(&l.tag.to_le_bytes());
        r[4..8].copy_from_slice(&l.addr);
        r[8..14].copy_from_slice(&l.sta);
        r[14] = l.channel;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn joined(tag: u32) -> Last {
        Last {
            tag,
            addr: [192, 168, 1, tag as u8],
            sta: [2, 0, 0, 0, 0, tag as u8],
            channel: 6,
        }
    }

    #[test]
    fn a_pass_hears_every_channel_once_its_first_one_first() {
        for first in (1..=11).map(Some).chain([None]) {
            let mut at = first.or(Some(1));
            let mut heard = Vec::new();
            while let Some(ch) = at {
                heard.push(ch);
                assert!(heard.len() <= 11, "{first:?}: {heard:?}");
                at = next_channel(first, ch, 11);
            }
            assert_eq!(heard[0], first.unwrap_or(1));
            heard.sort_unstable();
            assert!(heard.iter().copied().eq(1..=11), "{first:?}: {heard:?}");
        }
    }

    #[test]
    fn a_networks_last_join_is_kept_replaced_and_removed() {
        let mut f = [0u8; FILE];
        assert_eq!((find(&f, 7), newest(&f)), (None, None));
        assert!(put(&mut f, joined(7)));
        assert!(put(&mut f, joined(9)));
        assert_eq!(find(&f, 7), Some(joined(7)));
        assert_eq!(newest(&f), Some(joined(9)));
        assert!(!put(&mut f, joined(9)), "the same again: no card write");
        // joined again on another channel: newest, one record
        let moved = Last {
            channel: 11,
            ..joined(7)
        };
        assert!(put(&mut f, moved));
        assert_eq!((find(&f, 7), newest(&f)), (Some(moved), Some(moved)));
        assert!(remove(&mut f, 7));
        assert!(!remove(&mut f, 7));
        assert_eq!((find(&f, 7), newest(&f)), (None, Some(joined(9))));
        assert!(!put(&mut f, joined(0)), "the mark 0 is never a network");
    }

    #[test]
    fn a_ninth_network_pushes_the_oldest_out_and_a_damaged_record_is_not_used() {
        let mut f = [0u8; FILE];
        for t in 1..=9 {
            assert!(put(&mut f, joined(t)));
        }
        assert_eq!(find(&f, 1), None, "the oldest gone");
        assert_eq!(newest(&f), Some(joined(9)));
        // a file cut short: whole records only
        assert_eq!(find(&f[..RECORD + 3], 3), None);
        // our address no longer one of ours to use: a multicast bit
        f[8] |= 1;
        assert_eq!(find(&f, 2), None);
        // no address given yet: none asked for
        let bare = Last {
            addr: [0; 4],
            ..joined(3)
        };
        assert_eq!(
            (bare.ask(), joined(3).ask()),
            (None, Some([192, 168, 1, 3]))
        );
    }
}
