//! Bytes in and out: a writer that never panics (it says when it ran out)
//! and a reader that never reads past its end. Numbers as LEB128 varints
//! (small ones, a byte), colours and words as 4 little-endian bytes.

/// Where bytes go: a slice ([`Writer`]), a count ([`Count`]), a card.
pub trait Out {
    /// Bytes as they are.
    fn put(&mut self, b: &[u8]);

    /// One byte.
    fn u8(&mut self, b: u8) {
        self.put(&[b]);
    }

    /// An unsigned number, 7 bits a byte, low first.
    fn var(&mut self, mut v: u32) {
        let mut b = [0u8; 5];
        let mut n = 0;
        while v >= 0x80 {
            b[n] = v as u8 | 0x80;
            v >>= 7;
            n += 1;
        }
        b[n] = v as u8;
        self.put(&b[..=n]);
    }

    /// A signed number (zigzag: small either side of 0, a byte).
    fn svar(&mut self, v: i32) {
        self.var(((v << 1) ^ (v >> 31)) as u32);
    }

    /// A word, 4 bytes little-endian.
    fn u32(&mut self, v: u32) {
        self.put(&v.to_le_bytes());
    }
}

/// Counts what would be written (a record's length before it is sent).
#[derive(Default)]
pub struct Count(pub usize);

impl Out for Count {
    fn put(&mut self, b: &[u8]) {
        self.0 += b.len();
    }
}

/// Writes into a slice; past its end it writes nothing more and says so.
pub struct Writer<'a> {
    buf: &'a mut [u8],
    n: usize,
    full: bool,
}

impl<'a> Writer<'a> {
    /// A writer at the start of `buf`.
    pub fn new(buf: &'a mut [u8]) -> Self {
        Self {
            buf,
            n: 0,
            full: false,
        }
    }

    /// The bytes written.
    #[must_use]
    pub fn len(&self) -> usize {
        self.n
    }

    /// Nothing written yet.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.n == 0
    }

    /// Whether a write didn't fit (what was written after is lost).
    #[must_use]
    pub fn full(&self) -> bool {
        self.full
    }

    /// The bytes written so far.
    #[must_use]
    pub fn written(&self) -> &[u8] {
        &self.buf[..self.n]
    }
}

impl Out for Writer<'_> {
    fn put(&mut self, b: &[u8]) {
        match self.buf.get_mut(self.n..self.n + b.len()) {
            Some(s) if !self.full => {
                s.copy_from_slice(b);
                self.n += b.len();
            }
            _ => self.full = true,
        }
    }
}

/// Reads from a slice; `None` past its end or on a malformed number.
pub struct Reader<'a> {
    buf: &'a [u8],
    n: usize,
}

impl<'a> Reader<'a> {
    /// A reader at the start of `buf`.
    #[must_use]
    pub const fn new(buf: &'a [u8]) -> Self {
        Self { buf, n: 0 }
    }

    /// Whether everything was read.
    #[must_use]
    pub const fn done(&self) -> bool {
        self.n >= self.buf.len()
    }

    /// What is left to read.
    #[must_use]
    pub const fn left(&self) -> usize {
        self.buf.len().saturating_sub(self.n)
    }

    /// Where it is.
    #[must_use]
    pub const fn at(&self) -> usize {
        self.n
    }

    /// One byte.
    pub fn u8(&mut self) -> Option<u8> {
        let b = *self.buf.get(self.n)?;
        self.n += 1;
        Some(b)
    }

    /// `len` bytes.
    pub fn bytes(&mut self, len: usize) -> Option<&'a [u8]> {
        let b = self.buf.get(self.n..self.n.checked_add(len)?)?;
        self.n += len;
        Some(b)
    }

    /// An unsigned number ([`Writer::var`]); `None` past 32 bits.
    pub fn var(&mut self) -> Option<u32> {
        let mut v = 0u32;
        for shift in (0..35).step_by(7) {
            let b = self.u8()?;
            let part = u32::from(b & 0x7F);
            if shift == 28 && part > 0x0F {
                return None;
            }
            v |= part << shift;
            if b & 0x80 == 0 {
                return Some(v);
            }
        }
        None
    }

    /// A number that must fit 16 bits.
    pub fn var16(&mut self) -> Option<u16> {
        u16::try_from(self.var()?).ok()
    }

    /// A signed number ([`Writer::svar`]).
    pub fn svar(&mut self) -> Option<i32> {
        let v = self.var()?;
        Some((v >> 1) as i32 ^ -((v & 1) as i32))
    }

    /// A word.
    pub fn u32(&mut self) -> Option<u32> {
        let b = self.bytes(4)?;
        Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
}
