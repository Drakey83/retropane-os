//! The X51v's end of the link's speed test (R1165; the PC's and the bytes:
//! [`rp_hublink::raw`]). In a test image only.

use rp_hublink::raw::{Came, PIECE, piece};

pub use rp_hublink::raw::Way;

use crate::stream::{Now, Station, Tunnel};

/// One way's test under way.
pub struct Speed {
    way: Way,
    next: u32,
    /// What was taken to send (at most a buffer of it still on its way).
    pub up: Came,
    /// What came.
    pub down: Came,
}

impl Speed {
    /// Not begun.
    #[must_use]
    pub const fn new(way: Way) -> Self {
        Self {
            way,
            next: 0,
            up: Came::new(),
            down: Came::new(),
        }
    }

    /// The address to open for `way`, from LegacySync's `url`, into `out`:
    /// its length.
    pub fn address(way: Way, url: &[u8], out: &mut [u8]) -> Option<usize> {
        rp_hublink::raw::key(url)?;
        let mut n = 0;
        for part in [url, rp_hublink::raw::TO.as_bytes(), way.name().as_bytes()] {
            out.get_mut(n..n + part.len())?.copy_from_slice(part);
            n += part.len();
        }
        Some(n)
    }

    /// A piece sent and a piece read at `now`, as the way and the room
    /// allow: whether either went.
    pub fn step<const RX: usize, T: Tunnel, const TX: usize>(
        &mut self,
        st: &mut Station<RX, T, TX>,
        now: u64,
    ) -> bool {
        if st.now() != Now::Playing {
            return false;
        }
        let sent = self.way.up() && st.tell(&piece(self.next));
        if sent {
            self.next += 1;
            self.up.count(PIECE, now);
        }
        let mut b = [0u8; PIECE];
        let n = st.read(&mut b);
        self.down.take(&b[..n], now);
        sent || n > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_address_names_the_way_after_the_key() {
        let url = b"http://legacysync/link?k=0123456789abcdef0123456789abcdef";
        let mut o = [0u8; 100];
        let n = Speed::address(Way::Both, url, &mut o).unwrap();
        assert!(o[..n].ends_with(b"cdef&to=speed-both"));
        assert!(rp_hublink::raw::key(&o[..n]).is_some());
        assert!(crate::hub::is_hub(&o[..n]));
        assert!(Speed::address(Way::Up, url, &mut [0; 60]).is_none());
        assert!(Speed::address(Way::Up, b"http://a/link", &mut o).is_none());
    }
}
