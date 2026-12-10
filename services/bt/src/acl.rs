//! ACL data (H4's type `02`) and L2CAP's basic frames carried in it:
//! read, reassembled into a buffer the caller owns, and written in pieces
//! the radio's buffers take (Bluetooth 1.2, Volume 2 Part E 5.4.2 and
//! Volume 3 Part A 3.1).
//!
//! Rule 0. A stack that allocates per frame and trusts L2CAP's length
//! field until the last piece lets a stranger make it hold memory or read
//! past a buffer. Ours reassembles in place into a fixed buffer, refuses a
//! frame longer than it before taking a second piece, and drops a piece
//! that continues nothing: no allocation, nothing read past a buffer.

/// H4's packet type for ACL data.
pub const H4_ACL: u8 = 0x02;
/// Packet boundary: the first piece of a frame (Bluetooth 1.2's `0b10`).
const PB_FIRST: u16 = 0b10;
/// Packet boundary: a continuing piece.
const PB_CONT: u16 = 0b01;

/// One ACL packet read.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Acl<'a> {
    /// The connection handle (12 bits).
    pub handle: u16,
    /// The first piece of an L2CAP frame.
    pub first: bool,
    /// The piece's bytes.
    pub data: &'a [u8],
}

/// Why an ACL packet or frame was not taken.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    /// Not an ACL packet, or its length disagrees with the bytes.
    Malformed,
    /// A frame longer than the buffer (dropped up to the next first piece).
    TooLong,
    /// A continuing piece with no frame begun, or for another handle.
    Stray,
    /// More bytes than the frame's length said.
    Overrun,
}

/// Reads an H4 ACL packet: type, handle and flags, length, data.
pub fn read(p: &[u8]) -> Result<Acl<'_>, Error> {
    let [H4_ACL, h0, h1, l0, l1, data @ ..] = p else {
        return Err(Error::Malformed);
    };
    let hf = u16::from_le_bytes([*h0, *h1]);
    if usize::from(u16::from_le_bytes([*l0, *l1])) != data.len() {
        return Err(Error::Malformed);
    }
    let pb = (hf >> 12) & 3;
    Ok(Acl {
        handle: hf & 0x0FFF,
        first: pb != PB_CONT,
        data,
    })
}

/// One link's L2CAP frames put back together, in `N` bytes (the 4-byte
/// header and the payload).
pub struct Reassembly<const N: usize> {
    buf: [u8; N],
    have: usize,
    want: Option<usize>,
    handle: u16,
    dropping: bool,
}

impl<const N: usize> Reassembly<N> {
    /// Nothing being joined (a link gone), the buffer kept as it is.
    pub fn clear(&mut self) {
        self.have = 0;
        self.want = None;
        self.handle = 0;
        self.dropping = false;
    }
}

impl<const N: usize> Default for Reassembly<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> Reassembly<N> {
    /// Empty.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            buf: [0; N],
            have: 0,
            want: None,
            handle: 0,
            dropping: false,
        }
    }

    /// Takes a piece; a whole frame gives its channel and payload.
    pub fn push(&mut self, a: &Acl<'_>) -> Result<Option<(u16, &[u8])>, Error> {
        if a.first {
            self.have = 0;
            self.want = None;
            self.handle = a.handle;
            self.dropping = false;
        } else if self.dropping {
            return Ok(None);
        } else if self.have == 0 || a.handle != self.handle {
            return Err(Error::Stray);
        }
        let room = N - self.have;
        let take = a.data.len().min(room);
        self.buf[self.have..self.have + take].copy_from_slice(&a.data[..take]);
        self.have += take;
        if self.want.is_none() && self.have >= 4 {
            let want = 4 + usize::from(u16::from_le_bytes([self.buf[0], self.buf[1]]));
            if want > N {
                self.drop_frame();
                return Err(Error::TooLong);
            }
            self.want = Some(want);
        }
        if take < a.data.len() || self.want.is_some_and(|w| self.have > w) {
            self.drop_frame();
            return Err(Error::Overrun);
        }
        match self.want {
            Some(w) if self.have == w => {
                self.have = 0;
                self.want = None;
                let cid = u16::from_le_bytes([self.buf[2], self.buf[3]]);
                Ok(Some((cid, &self.buf[4..w])))
            }
            _ => Ok(None),
        }
    }

    fn drop_frame(&mut self) {
        self.have = 0;
        self.want = None;
        self.dropping = true;
    }
}

/// How many ACL packets an L2CAP frame of `payload` bytes needs with the
/// radio taking `acl_max` bytes a packet.
#[must_use]
pub const fn pieces(payload: usize, acl_max: usize) -> usize {
    if acl_max == 0 {
        0
    } else {
        (payload + 4).div_ceil(acl_max)
    }
}

/// Piece `k` of the L2CAP frame (`cid`, `payload`) on `handle` as an H4
/// ACL packet in `out`: its length, `None` past the last piece, with no
/// room, or a payload over L2CAP's 65,535 bytes.
#[must_use]
pub fn piece(
    handle: u16,
    cid: u16,
    payload: &[u8],
    acl_max: usize,
    k: usize,
    out: &mut [u8],
) -> Option<usize> {
    let len = u16::try_from(payload.len()).ok()?;
    let total = payload.len() + 4;
    let start = k.checked_mul(acl_max)?;
    if acl_max == 0 || start >= total {
        return None;
    }
    let n = (total - start).min(acl_max);
    if out.len() < 5 + n {
        return None;
    }
    let pb = if k == 0 { PB_FIRST } else { PB_CONT };
    out[0] = H4_ACL;
    out[1..3].copy_from_slice(&((handle & 0x0FFF) | pb << 12).to_le_bytes());
    out[3..5].copy_from_slice(&(n as u16).to_le_bytes());
    let mut head = [0u8; 4];
    head[..2].copy_from_slice(&len.to_le_bytes());
    head[2..].copy_from_slice(&cid.to_le_bytes());
    for (i, o) in out[5..5 + n].iter_mut().enumerate() {
        let at = start + i;
        *o = if at < 4 { head[at] } else { payload[at - 4] };
    }
    Some(5 + n)
}
