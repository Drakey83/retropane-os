//! The organizer kept the same while the X51v runs (docs/design/
//! legacysync-live.md): its store is a log that only grows at its end, held
//! as the same bytes on both sides, so a side sends what it added and
//! nothing is ever compared or sent whole twice.
//!
//! The X51v says where its log stands (`stand`); the PC says from where it
//! lacks it ([`crate::Kind::Want`]); the X51v sends that (`tail`); the PC
//! sends what it added ([`crate::Kind::Log`]), which the X51v takes only if
//! its log still ends where the PC thinks it does. Then it says where it
//! stands again, and both know the other has it all.

/// Where a log stands: which packing of it, its bytes, their last sector's
/// CRC-32 (`rp_pim::store::Place`'s three numbers).
pub type Stand = [u32; 3];

/// A place's bytes at the front of a [`crate::Kind::Want`] or
/// [`crate::Kind::Log`].
pub const PLACE: usize = 12;

/// The most of the log a [`crate::Kind::Log`] carries: the X51v's room for
/// one, and as much as any record takes.
pub const MOST: usize = 8 * 512;

/// The most of the log one `tail` line carries.
pub const BITE: usize = 240;

/// `at` as it goes in a message.
#[must_use]
pub fn bytes(at: Stand) -> [u8; PLACE] {
    let mut b = [0; PLACE];
    for (b, v) in b.as_chunks_mut::<4>().0.iter_mut().zip(at) {
        *b = v.to_le_bytes();
    }
    b
}

/// The place at the front of `b`, and what follows it.
#[must_use]
pub fn place(b: &[u8]) -> Option<(Stand, &[u8])> {
    let (p, rest) = b.split_first_chunk::<PLACE>()?;
    let mut at = [0; 3];
    for (v, b) in at.iter_mut().zip(p.as_chunks::<4>().0) {
        *v = u32::from_le_bytes(*b);
    }
    Some((at, rest))
}

const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// `b` as text for a line (base64url, no padding) into `out`.
pub fn words<'o>(b: &[u8], out: &'o mut [u8]) -> Option<&'o str> {
    let mut n = 0;
    for c in b.chunks(3) {
        let v = c.iter().fold(0u32, |v, &b| v << 8 | u32::from(b)) << (8 * (3 - c.len()));
        for i in 0..=c.len() {
            *out.get_mut(n)? = ABC[(v >> (18 - 6 * i)) as usize & 63];
            n += 1;
        }
    }
    core::str::from_utf8(&out[..n]).ok()
}

/// [`words`] read back, each byte given to `each`; `false`: not that.
pub fn unwords(s: &str, mut each: impl FnMut(u8)) -> bool {
    for c in s.as_bytes().chunks(4) {
        let mut v = 0u32;
        for &b in c {
            let Some(d) = ABC.iter().position(|&a| a == b) else {
                return false;
            };
            v = v << 6 | d as u32;
        }
        if c.len() == 1 {
            return false;
        }
        v <<= 6 * (4 - c.len());
        for i in 0..c.len() - 1 {
            each((v >> (16 - 8 * i)) as u8);
        }
    }
    true
}
