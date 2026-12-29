//! A frame on the slow infrared standard: `0xC0`, the bytes, a check sum,
//! `0xC1`; those two and `0x7D` inside it escaped.

/// A frame begins.
pub const BEGIN: u8 = 0xC0;
/// A frame ends.
pub const END: u8 = 0xC1;
/// The next byte has bit 5 turned over.
pub const ESCAPE: u8 = 0x7D;
/// Sent ahead of a frame for the receiver to settle on.
pub const FILL: u8 = 0xFF;
/// The most data one frame carries.
pub const DATA: usize = 2048;
/// The check sum's start, and what a whole frame with its own leaves.
const SUM_START: u16 = 0xFFFF;
const SUM_GOOD: u16 = 0xF0B8;

/// The check sum (the X.25 one) carried on over `byte`. No table: a byte
/// takes 87 us on this line.
const fn sum(mut s: u16, byte: u8) -> u16 {
    s ^= byte as u16;
    let mut k = 0;
    while k < 8 {
        s = if s & 1 == 1 { s >> 1 ^ 0x8408 } else { s >> 1 };
        k += 1;
    }
    s
}

/// A frame on its way out, a byte at a time.
#[derive(Clone, Copy, Debug)]
pub struct Sender {
    fills: u16,
    at: usize,
    sum: u16,
    /// The second half of an escaped byte.
    half: Option<u8>,
}

impl Sender {
    /// `fills` bytes to settle on, then the frame.
    #[must_use]
    pub const fn new(fills: u16) -> Self {
        Self {
            fills,
            at: 0,
            sum: SUM_START,
            half: None,
        }
    }

    /// The next byte of `raw`'s frame for the line, `None` past its end.
    pub fn next(&mut self, raw: &[u8]) -> Option<u8> {
        if self.fills > 0 {
            self.fills -= 1;
            return Some(FILL);
        }
        if let Some(b) = self.half.take() {
            return Some(b);
        }
        let at = self.at;
        self.at += 1;
        if at == 0 {
            return Some(BEGIN);
        }
        let b = match (at - 1).checked_sub(raw.len()) {
            None => {
                let b = raw[at - 1];
                self.sum = sum(self.sum, b);
                b
            }
            Some(0) => !self.sum as u8,
            Some(1) => (!self.sum >> 8) as u8,
            Some(2) => return Some(END),
            Some(_) => return None,
        };
        if matches!(b, BEGIN | END | ESCAPE) {
            self.half = Some(b ^ 0x20);
            return Some(ESCAPE);
        }
        Some(b)
    }
}

/// The frame coming in: address, control, data and the check sum.
#[derive(Debug)]
pub struct Receiver {
    buf: [u8; DATA + 4],
    len: usize,
    sum: u16,
    /// Inside a frame; the next byte escaped; more came than fits.
    inside: bool,
    escaped: bool,
}

impl Default for Receiver {
    fn default() -> Self {
        Self {
            buf: [0; DATA + 4],
            len: 0,
            sum: SUM_START,
            inside: false,
            escaped: false,
        }
    }
}

impl Receiver {
    /// Whether a frame has begun and not ended.
    #[must_use]
    pub const fn busy(&self) -> bool {
        self.inside
    }

    /// What was coming is let go.
    pub fn reset(&mut self) {
        self.inside = false;
    }

    /// A byte off the line: the length of a whole, good frame's address,
    /// control and data as its last byte comes ([`get`](Self::get)).
    pub fn byte(&mut self, b: u8) -> Option<usize> {
        match b {
            BEGIN => {
                (self.len, self.sum) = (0, SUM_START);
                (self.inside, self.escaped) = (true, false);
            }
            END => {
                let good = self.inside && !self.escaped && self.sum == SUM_GOOD && self.len >= 4;
                self.inside = false;
                return good.then(|| self.len - 2);
            }
            ESCAPE if self.inside => self.escaped = true,
            _ if self.inside => {
                let b = if self.escaped { b ^ 0x20 } else { b };
                self.escaped = false;
                self.sum = sum(self.sum, b);
                if let Some(to) = self.buf.get_mut(self.len) {
                    *to = b;
                    self.len += 1;
                } else {
                    self.inside = false;
                }
            }
            _ => {}
        }
        None
    }

    /// The first `n` bytes of the last frame.
    #[must_use]
    pub fn get(&self, n: usize) -> &[u8] {
        &self.buf[..n.min(DATA + 4)]
    }
}
