//! The X51v's screen, live on LegacySync's X51v page (R827): what goes over
//! the link's plain stream `to=screen` ([`crate::raw`]).
//!
//! It is the screen recorder's own stream (`rp-capture`: what the X51v was
//! asked to draw), so nothing is read off the screen and nothing encoded.
//! The PC says first what it holds of it ([`Place`]), the X51v where it goes
//! on from: the same stream at that byte, or a new one from its start. After
//! that the X51v's bytes are the recorder's, and the PC's say only that it
//! is there ([`ALIVE`]).
//!
//! Rule 0. A remote screen (ActiveSync's Remote Display, VNC, a phone's
//! mirror) sends pixels: read back, compared, squeezed, all of them again
//! at each connection. The X51v reads its screen at 12 MB/s, 50 ms a frame
//! nobody could spare. Ours sends each picture once, then tens of bytes a
//! frame, and a cut connection goes on at the byte it was cut at.

/// The stream's name in the address.
pub const NAME: &str = "screen";
/// Sent by the PC every few seconds: it looks still.
pub const ALIVE: u8 = b'.';

/// A place in a stream: which one (0: none), and how many of its bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Place {
    /// The stream.
    pub id: u32,
    /// Its bytes so far.
    pub at: u64,
}

impl Place {
    /// Its bytes on the link.
    pub const BYTES: usize = 12;

    /// As it goes.
    #[must_use]
    pub fn bytes(self) -> [u8; Self::BYTES] {
        let mut b = [0; Self::BYTES];
        b[..4].copy_from_slice(&self.id.to_le_bytes());
        b[4..].copy_from_slice(&self.at.to_le_bytes());
        b
    }

    /// Read back.
    #[must_use]
    pub fn read(b: &[u8; Self::BYTES]) -> Self {
        let mut id = [0; 4];
        let mut at = [0; 8];
        id.copy_from_slice(&b[..4]);
        at.copy_from_slice(&b[4..]);
        Self {
            id: u32::from_le_bytes(id),
            at: u64::from_le_bytes(at),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_comes_back_as_it_was() {
        let p = Place {
            id: 0xFEDC_BA98,
            at: 0x1_2345_6789,
        };
        assert_eq!(Place::read(&p.bytes()), p);
        assert_eq!(Place::read(&[0; 12]), Place::default());
    }
}
