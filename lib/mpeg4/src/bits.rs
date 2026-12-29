//! The bit reader: two words in hand, so a look at up to 32 bits is two
//! shifts, and a word is loaded once every 32 bits. Past the end it reads
//! zeros and [`Bits::over`] says so.

/// The reader.
#[derive(Clone, Copy)]
pub struct Bits<'a> {
    data: &'a [u8],
    /// The byte the next word is loaded from.
    next: usize,
    high: u32,
    low: u32,
    /// Bits of `high` already taken (0 to 31).
    used: u32,
}

impl<'a> Bits<'a> {
    /// At `data`'s first bit.
    #[must_use]
    pub fn new(data: &'a [u8]) -> Self {
        let mut b = Self {
            data,
            next: 0,
            high: 0,
            low: 0,
            used: 0,
        };
        b.high = b.word();
        b.low = b.word();
        b
    }

    fn word(&mut self) -> u32 {
        let at = self.next;
        self.next = at + 4;
        if let Some(&[a, b, c, d]) = self.data.get(at..at + 4) {
            return u32::from_be_bytes([a, b, c, d]);
        }
        let get = |k| self.data.get(at + k).copied().unwrap_or(0);
        u32::from_be_bytes([get(0), get(1), get(2), get(3)])
    }

    /// The next `n` bits (1 to 32), not taken.
    #[inline(always)]
    pub fn peek(&self, n: u32) -> u32 {
        // `low >> 1 >> (31 - used)`: no shift of 32 when nothing is used.
        (self.high << self.used | self.low >> 1 >> (31 - self.used)) >> (32 - n)
    }

    /// `n` bits taken (0 to 32).
    #[inline(always)]
    pub fn skip(&mut self, n: u32) {
        self.used += n;
        if self.used >= 32 {
            self.used -= 32;
            self.high = self.low;
            self.low = self.word();
        }
    }

    /// The next `n` bits (1 to 32), taken.
    #[inline(always)]
    pub fn get(&mut self, n: u32) -> u32 {
        let v = self.peek(n);
        self.skip(n);
        v
    }

    /// One bit, taken.
    #[inline(always)]
    pub fn flag(&mut self) -> bool {
        self.get(1) != 0
    }

    /// Bits taken so far.
    pub fn at(&self) -> usize {
        (self.next - 8) * 8 + self.used as usize
    }

    /// Goes to bit `at` (a whole byte's first).
    pub fn seek(&mut self, at: usize) {
        self.next = at / 8;
        self.high = self.word();
        self.low = self.word();
        self.used = 0;
    }

    /// Whether more was taken than there is.
    pub fn over(&self) -> bool {
        self.at() > self.data.len() * 8
    }

    /// The next `n` bits (1 to 25) after `ahead` more (0 to 7).
    pub fn peek_after(&self, ahead: u32, n: u32) -> u32 {
        self.peek(ahead + n) & ((1 << n) - 1)
    }

    /// The bits left.
    pub fn left(&self) -> usize {
        (self.data.len() * 8).saturating_sub(self.at())
    }
}

/// The same reader for headers, met once a picture at most: its calls stay
/// calls, where [`Bits`]' are copied in at every use (a header of 30 fields
/// was 3 KB of code so, 2026-12-27).
pub struct Header<'a>(Bits<'a>);

impl<'a> Header<'a> {
    /// At `data`'s first bit.
    #[must_use]
    pub fn new(data: &'a [u8]) -> Self {
        Self(Bits::new(data))
    }

    /// The next `n` bits (1 to 32), not taken.
    #[inline(never)]
    pub fn peek(&self, n: u32) -> u32 {
        self.0.peek(n)
    }

    /// `n` bits taken (0 to 32).
    #[inline(never)]
    pub fn skip(&mut self, n: u32) {
        self.0.skip(n);
    }

    /// The next `n` bits (1 to 32), taken.
    #[inline(never)]
    pub fn get(&mut self, n: u32) -> u32 {
        self.0.get(n)
    }

    /// One bit, taken.
    #[inline(never)]
    pub fn flag(&mut self) -> bool {
        self.0.flag()
    }

    /// Bits taken so far.
    pub fn at(&self) -> usize {
        self.0.at()
    }

    /// Whether more was taken than there is.
    pub fn over(&self) -> bool {
        self.0.over()
    }

    /// The bits left.
    pub fn left(&self) -> usize {
        self.0.left()
    }
}
