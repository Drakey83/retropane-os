//! The frames: 12 bytes of header, then the payload. The reader is fed
//! whatever bytes arrive, cut anywhere: a serial read, a USB packet or a
//! short packet means nothing to it.
//!
//! | Bytes | Field |
//! |---|---|
//! | 4 | `RPS1` |
//! | 1 | kind: 1 a handshake message, 2 a sealed message |
//! | 1 | flags: bit 0, the message is LZ4-compressed (sealed ones only) |
//! | 2 | 0 |
//! | 4 | the payload's length, little-endian |

use crate::Bad;

/// The header's length.
pub const HEAD: usize = 12;
/// How a frame begins.
pub const MAGIC: [u8; 4] = *b"RPS1";
/// The most a message carries.
pub const DATA_MAX: usize = 64 * 1024;
/// A sealed message's tag.
pub const TAG: usize = 16;
/// The most a frame carries.
pub const PAYLOAD_MAX: usize = DATA_MAX + TAG;
/// The flag of a compressed message.
pub const LZ4: u8 = 1;

/// What a frame carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A Noise handshake message.
    Handshake,
    /// A sealed message.
    Message,
}

/// The header of a frame of `len` payload bytes; `None` for one that can't
/// be sent.
#[must_use]
pub fn head(kind: Kind, flags: u8, len: usize) -> Option<[u8; HEAD]> {
    let mut h = [0; HEAD];
    h[..4].copy_from_slice(&MAGIC);
    h[4] = match kind {
        Kind::Handshake => 1,
        Kind::Message => 2,
    };
    h[5] = flags;
    h[8..].copy_from_slice(&u32::try_from(len).ok()?.to_le_bytes());
    read_head(&h).ok().map(|_| h)
}

/// The header read: its kind and the payload's length.
fn read_head(h: &[u8; HEAD]) -> Result<(Kind, usize), Bad> {
    let len = usize::try_from(u32::from_le_bytes([h[8], h[9], h[10], h[11]])).map_err(|_| Bad)?;
    let kind = match (h[4], h[5]) {
        (1, 0) if len > 0 => Kind::Handshake,
        (2, 0 | LZ4) if len >= TAG => Kind::Message,
        _ => return Err(Bad),
    };
    if h[6..8] != [0, 0] || len > PAYLOAD_MAX {
        return Err(Bad);
    }
    Ok((kind, len))
}

/// A whole frame, its payload where it was gathered (opened in place).
#[derive(Debug, PartialEq, Eq)]
pub struct Frame<'a> {
    /// What it carries.
    pub kind: Kind,
    /// The header as it came (a sealed message's tag covers it).
    pub head: [u8; HEAD],
    /// The payload.
    pub payload: &'a mut [u8],
}

/// The receiving end: bytes in, frames out, gathered in the caller's
/// buffer. A frame too long for that buffer is refused by its header,
/// before a byte of it is kept.
pub struct Reader<'b> {
    buf: &'b mut [u8],
    head: [u8; HEAD],
    n: usize,
    /// The payload expected, once the header is in, and its bytes so far.
    want: Option<(Kind, usize)>,
    got: usize,
    dead: bool,
}

impl<'b> Reader<'b> {
    /// Nothing received yet; `buf` holds the longest payload taken.
    #[must_use]
    pub const fn new(buf: &'b mut [u8]) -> Self {
        Self {
            buf,
            head: [0; HEAD],
            n: 0,
            want: None,
            got: 0,
            dead: false,
        }
    }

    /// Ready for a new session: what was half in is forgotten.
    pub fn reset(&mut self) {
        (self.n, self.want, self.got, self.dead) = (0, None, 0, false);
    }

    /// Takes from `b` up to one frame's end: how many bytes were taken, and
    /// the frame if it is whole. Call again with the rest. Bytes before a
    /// frame's [`MAGIC`] are skipped.
    ///
    /// # Errors
    /// Not a frame of ours, or longer than the buffer: the session is over,
    /// and every call says so until [`Reader::reset`].
    pub fn push(&mut self, b: &[u8]) -> Result<(usize, Option<Frame<'_>>), Bad> {
        if self.dead {
            return Err(Bad);
        }
        let mut at = 0;
        let (kind, len) = loop {
            if let Some(w) = self.want {
                break w;
            }
            let Some(&v) = b.get(at) else {
                return Ok((at, None));
            };
            at += 1;
            if self.n < MAGIC.len() && v != MAGIC[self.n] {
                // (an `R` may begin the real one)
                self.n = usize::from(v == MAGIC[0]);
                continue;
            }
            self.head[self.n] = v;
            self.n += 1;
            if self.n == HEAD {
                match read_head(&self.head) {
                    Ok((k, l)) if l <= self.buf.len() => self.want = Some((k, l)),
                    _ => {
                        self.dead = true;
                        return Err(Bad);
                    }
                }
            }
        };
        let k = (len - self.got).min(b.len() - at);
        self.buf[self.got..self.got + k].copy_from_slice(&b[at..at + k]);
        self.got += k;
        if self.got < len {
            return Ok((at + k, None));
        }
        (self.n, self.want, self.got) = (0, None, 0);
        Ok((
            at + k,
            Some(Frame {
                kind,
                head: self.head,
                payload: &mut self.buf[..len],
            }),
        ))
    }
}
