//! Networks' web proxies set by hand (Connections; Windows Mobile kept one
//! for "My Work Network", Android one per Wi-Fi network, as here): a small
//! plain file on the card beside the addresses' ([`crate::manual`]), a
//! record per network by its name's mark. Nothing in it is a secret, so it
//! isn't sealed; the addresses' file keeps its format.
//!
//! A record: the mark (u32, little-endian; 0 is an empty record), the port
//! (u16, little-endian), the host's length, a zero, then the host (up to
//! [`HOST`] bytes, zeros after). Oldest first; a ninth network pushes the
//! oldest out.

/// Where it is kept.
pub const PATH: &str = "RetroPane/wifi/proxy.bin";
/// A host's longest name.
pub const HOST: usize = 63;
/// A record's length.
pub const RECORD: usize = 72;
/// Records kept (as many as the sealed store's networks).
pub const MAX: usize = 8;
/// The file's length.
pub const FILE: usize = RECORD * MAX;

fn mark(r: &[u8; RECORD]) -> u32 {
    u32::from_le_bytes([r[0], r[1], r[2], r[3]])
}

/// The proxy kept for `tag` in `file` (the bytes read, any length): its
/// host (`[..len]`), length and port; `None`: none kept, or a record that
/// isn't whole or right (a host too long, a port of 0).
#[must_use]
pub fn find(file: &[u8], tag: u32) -> Option<([u8; HOST], u8, u16)> {
    let r = file
        .as_chunks::<RECORD>()
        .0
        .iter()
        .take(MAX)
        .rfind(|r| tag != 0 && mark(r) == tag)?;
    let port = u16::from_le_bytes([r[4], r[5]]);
    let len = r[6];
    if len == 0 || usize::from(len) > HOST || port == 0 {
        return None;
    }
    let mut host = [0u8; HOST];
    host[..usize::from(len)].copy_from_slice(&r[8..8 + usize::from(len)]);
    Some((host, len, port))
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

/// `host`:`port` kept for `tag`, newest: its old record replaced, the
/// oldest given way when full. An empty host (or one too long, or port
/// 0) keeps no record: no proxy.
pub fn put(file: &mut [u8; FILE], tag: u32, host: &[u8], port: u16) {
    remove(file, tag);
    if tag == 0 || host.is_empty() || host.len() > HOST || port == 0 {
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
    r[4..6].copy_from_slice(&port.to_le_bytes());
    r[6] = host.len() as u8;
    r[8..8 + host.len()].copy_from_slice(host);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn got(f: &[u8], tag: u32) -> Option<(std::vec::Vec<u8>, u16)> {
        find(f, tag).map(|(h, n, p)| (h[..usize::from(n)].to_vec(), p))
    }

    #[test]
    fn a_networks_proxy_is_kept_found_replaced_and_removed() {
        let mut f = [0u8; FILE];
        assert_eq!(got(&f, 7), None, "none kept: no proxy");
        put(&mut f, 7, b"proxy.example.org", 3128);
        put(&mut f, 9, b"10.0.0.1", 8080);
        assert_eq!(got(&f, 7), Some((b"proxy.example.org".to_vec(), 3128)));
        assert_eq!(got(&f, 9), Some((b"10.0.0.1".to_vec(), 8080)));
        put(&mut f, 7, b"other.example.org", 80);
        assert_eq!(
            got(&f, 7),
            Some((b"other.example.org".to_vec(), 80)),
            "replaced"
        );
        // an empty host: none, and no record kept
        put(&mut f, 9, b"", 8080);
        assert_eq!(got(&f, 9), None);
        assert!(remove(&mut f, 7));
        assert!(!remove(&mut f, 7));
        assert_eq!(f, [0; FILE]);
        // the mark 0 is never a network; a host too long or port 0 is none
        put(&mut f, 0, b"x.org", 80);
        put(&mut f, 3, &[b'a'; HOST + 1], 80);
        put(&mut f, 4, b"x.org", 0);
        assert_eq!(f, [0; FILE]);
        let long = [b'a'; HOST];
        put(&mut f, 5, &long, 1);
        assert_eq!(got(&f, 5), Some((long.to_vec(), 1)));
    }

    #[test]
    fn a_ninth_network_pushes_the_oldest_out_and_bad_records_are_none() {
        let mut f = [0u8; FILE];
        for t in 1..=9u32 {
            put(&mut f, t, b"p.example.org", t as u16);
        }
        assert_eq!(got(&f, 1), None, "the oldest gone");
        for t in 2..=9u32 {
            assert_eq!(got(&f, t), Some((b"p.example.org".to_vec(), t as u16)));
        }
        // a file cut short: whole records only
        assert!(got(&f[..RECORD * 2 + 3], 3).is_some());
        assert_eq!(got(&f[..RECORD * 2 + 3], 4), None);
        // a record changed on the card: a length past the host, port 0
        let mut g = f;
        g[6] = HOST as u8 + 1;
        assert_eq!(got(&g, 2), None);
        let mut g = f;
        g[4..6].fill(0);
        assert_eq!(got(&g, 2), None);
    }
}
