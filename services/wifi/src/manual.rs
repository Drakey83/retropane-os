//! Networks' addresses set by hand (Windows Mobile's Network Adapters
//! page; kept per network, as Android does): a small plain file on the
//! card, a record per network by its name's mark. Nothing in it is a
//! secret, so it isn't sealed; the sealed store's format stays as it is
//! (networks already saved aren't lost).
//!
//! A record: the mark (u32, little-endian; 0 is an empty record), then
//! [`Manual`]'s five addresses, four bytes each, as it lies (zeros: none).
//! Oldest first; a ninth network pushes the oldest out.

use crate::session::Manual;

/// Where it is kept.
pub const PATH: &str = "RetroPane/wifi/address.bin";
/// A record's length.
pub const RECORD: usize = 24;
/// Records kept (as many as the sealed store's networks).
pub const MAX: usize = 8;
/// The file's length.
pub const FILE: usize = RECORD * MAX;

fn mark(r: &[u8; RECORD]) -> u32 {
    u32::from_le_bytes([r[0], r[1], r[2], r[3]])
}

/// The settings kept for `tag` in `file` (the bytes read, any length):
/// none kept (or a record that isn't whole) is DHCP and the server's
/// name servers.
#[must_use]
pub fn find(file: &[u8], tag: u32) -> Manual {
    let mut m = Manual::default();
    if let Some(r) = file
        .as_chunks::<RECORD>()
        .0
        .iter()
        .take(MAX)
        .rfind(|r| tag != 0 && mark(r) == tag)
    {
        let ip = |k: usize| [r[k], r[k + 1], r[k + 2], r[k + 3]];
        m = Manual {
            addr: ip(4),
            mask: ip(8),
            router: ip(12),
            dns: [ip(16), ip(20)],
        };
    }
    m
}

/// `tag`'s record removed, the rest closed up oldest first; whether one
/// was.
pub fn remove(file: &mut [u8; FILE], tag: u32) -> bool {
    let Some(i) = file
        .as_chunks::<RECORD>()
        .0
        .iter()
        .position(|r| tag != 0 && mark(r) == tag)
    else {
        return false;
    };
    file.copy_within((i + 1) * RECORD.., i * RECORD);
    file[FILE - RECORD..].fill(0);
    true
}

/// `m` kept for `tag`, newest: its old record replaced, the oldest given
/// way when full. Settings that are all DHCP's keep no record.
pub fn put(file: &mut [u8; FILE], tag: u32, m: Manual) {
    remove(file, tag);
    if tag == 0 || m == Manual::default() {
        return;
    }
    if file[FILE - RECORD..FILE - RECORD + 4] != [0; 4] {
        file.copy_within(RECORD.., 0);
        file[FILE - RECORD..].fill(0);
    }
    let Some(r) = file
        .as_chunks_mut::<RECORD>()
        .0
        .iter_mut()
        .find(|r| mark(r) == 0)
    else {
        return;
    };
    r[..4].copy_from_slice(&tag.to_le_bytes());
    for (ip, at) in [m.addr, m.mask, m.router, m.dns[0], m.dns[1]]
        .into_iter()
        .zip((4..RECORD).step_by(4))
    {
        r[at..at + 4].copy_from_slice(&ip);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn by_hand(last: u8) -> Manual {
        Manual {
            addr: [192, 168, 1, last],
            mask: [255, 255, 255, 0],
            router: [192, 168, 1, 1],
            dns: [[9, 9, 9, 9], [0; 4]],
        }
    }

    #[test]
    fn a_networks_settings_are_kept_found_replaced_and_removed() {
        let mut f = [0u8; FILE];
        assert_eq!(find(&f, 7), Manual::default(), "none kept: DHCP");
        put(&mut f, 7, by_hand(50));
        let dns_only = Manual {
            dns: [[0; 4], [1, 1, 1, 1]],
            ..Manual::default()
        };
        put(&mut f, 9, dns_only);
        assert_eq!(find(&f, 7), by_hand(50));
        assert_eq!(find(&f, 9), dns_only);
        assert!(!find(&f, 9).by_hand());
        let no_gateway = Manual {
            addr: [10, 0, 0, 5],
            mask: [255, 0, 0, 0],
            ..Manual::default()
        };
        put(&mut f, 7, no_gateway);
        assert_eq!(find(&f, 7), no_gateway, "replaced");
        assert_eq!(
            f.as_chunks::<RECORD>()
                .0
                .iter()
                .filter(|r| mark(r) != 0)
                .count(),
            2
        );
        // back to all DHCP: no record kept
        put(&mut f, 9, Manual::default());
        assert_eq!(find(&f, 9), Manual::default());
        assert!(remove(&mut f, 7));
        assert!(!remove(&mut f, 7));
        assert_eq!(f, [0; FILE]);
        // the mark 0 is never a network
        put(&mut f, 0, by_hand(9));
        assert_eq!(f, [0; FILE]);
    }

    #[test]
    fn a_ninth_network_pushes_the_oldest_out_and_a_short_file_is_read_whole_records() {
        let mut f = [0u8; FILE];
        for t in 1..=9u32 {
            put(&mut f, t, by_hand(t as u8 + 10));
        }
        assert_eq!(find(&f, 1), Manual::default(), "the oldest gone");
        for t in 2..=9u32 {
            assert_eq!(find(&f, t), by_hand(t as u8 + 10));
        }
        // a file cut short: whole records only, the cut one not read
        assert_eq!(find(&f[..RECORD * 2 + 3], 3), by_hand(13));
        assert_eq!(find(&f[..RECORD * 2 + 3], 4), Manual::default());
    }
}
