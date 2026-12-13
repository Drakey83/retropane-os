//! MP4's boxes the music player reads (ISO/IEC 14496-12 and -14): the
//! headers, the track's handler, time scales, edit list and sample entry.
//! Each takes a box's body (the bytes after its header) and checks every
//! length against what it was given (a parser on an internet-connected
//! device: a broken file is refused, never read past).
//!
//! The sample tables (`stsz`, `stsc`, `stco`, `co64`) are not read here
//! whole: the player keeps a batch of each in a few kilobytes and reads
//! the next batch as it plays (a four-minute song's sizes alone are 40 KB).

use crate::Config;

/// A box's header at `b`'s start: its whole length (0: to the file's end),
/// its type and the header's own length (8, or 16 with a 64-bit length).
#[must_use]
pub fn header(b: &[u8]) -> Option<(u64, [u8; 4], usize)> {
    let h = b.get(..8)?;
    let size = u64::from(u32::from_be_bytes([h[0], h[1], h[2], h[3]]));
    let kind = [h[4], h[5], h[6], h[7]];
    match size {
        0 => Some((0, kind, 8)),
        1 => {
            let l = b.get(8..16)?;
            let big = u64::from_be_bytes([l[0], l[1], l[2], l[3], l[4], l[5], l[6], l[7]]);
            (big >= 16).then_some((big, kind, 16))
        }
        s if s >= 8 => Some((s, kind, 8)),
        _ => None,
    }
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    let x = b.get(at..at + 4)?;
    Some(u32::from_be_bytes([x[0], x[1], x[2], x[3]]))
}

fn be64(b: &[u8], at: usize) -> Option<u64> {
    let x = b.get(at..at + 8)?;
    Some(u64::from_be_bytes([
        x[0], x[1], x[2], x[3], x[4], x[5], x[6], x[7],
    ]))
}

/// `mvhd` or `mdhd`: the time scale and the duration in it.
#[must_use]
pub fn time_header(body: &[u8]) -> Option<(u32, u64)> {
    match body.first()? {
        0 => Some((be32(body, 12)?, u64::from(be32(body, 16)?))),
        1 => Some((be32(body, 20)?, be64(body, 24)?)),
        _ => None,
    }
}

/// `hdlr`: the track's handler type (`soun` for sound).
#[must_use]
pub fn handler(body: &[u8]) -> Option<[u8; 4]> {
    let h = body.get(8..12)?;
    Some([h[0], h[1], h[2], h[3]])
}

/// `elst`'s first edit that plays the media: its length (the movie's time
/// scale) and where it starts in the media (its scale): the encoder's
/// priming stepped over and the padding cut, for gapless albums. An empty
/// edit first (a delay) is passed by.
#[must_use]
pub fn edit(body: &[u8]) -> Option<(u64, u64)> {
    let v = *body.first()?;
    let n = be32(body, 4)?;
    let mut at = 8;
    for _ in 0..n.min(8) {
        let (dur, time) = if v == 1 {
            (be64(body, at)?, be64(body, at + 8)? as i64)
        } else {
            (
                u64::from(be32(body, at)?),
                i64::from(be32(body, at + 4)? as i32),
            )
        };
        at += if v == 1 { 20 } else { 12 };
        if time >= 0 {
            return Some((dur, time as u64));
        }
    }
    None
}

/// A sample table's header: `stsz`'s one size for all (0: each its own)
/// and count, the entries' place in the body; `stsc`'s, `stco`'s and
/// `co64`'s count and place.
#[must_use]
pub fn sizes(body: &[u8]) -> Option<(u32, u32, usize)> {
    Some((be32(body, 4)?, be32(body, 8)?, 12))
}

/// `stsc`, `stco` or `co64`: the entries' count and their place.
#[must_use]
pub fn table(body: &[u8]) -> Option<(u32, usize)> {
    Some((be32(body, 4)?, 8))
}

/// `stsd`: the stream's config from its first entry, an `mp4a` with its
/// `esds` (QuickTime's sample entry versions and `wave` wrapper read too),
/// or `None` for anything else (Apple Lossless, AC-3, a refused profile).
#[must_use]
pub fn sample_entry(body: &[u8]) -> Option<Config> {
    let entry = body.get(8..)?;
    let (size, kind, _) = header(entry)?;
    let entry = entry.get(..usize::try_from(size).ok()?)?;
    if &kind != b"mp4a" {
        return None;
    }
    // the sound sample entry: QuickTime's version 1 and 2 are longer
    let version = u16::from_be_bytes([*entry.get(16)?, *entry.get(17)?]);
    let fixed = match version {
        0 => 36,
        1 => 52,
        2 => 72,
        _ => return None,
    };
    let esds = find(entry.get(fixed..)?, b"esds")
        .or_else(|| find(find(entry.get(fixed..)?, b"wave")?, b"esds"))?;
    asc(esds.get(4..)?)
}

/// An Apple Lossless sample entry's config (R759): the 24 bytes of its
/// `alac` box (after the box's version and flags), for `rp-alac`.
#[must_use]
pub fn alac_cookie(body: &[u8]) -> Option<[u8; 24]> {
    let entry = body.get(8..)?;
    let (size, kind, _) = header(entry)?;
    let entry = entry.get(..usize::try_from(size).ok()?)?;
    if &kind != b"alac" {
        return None;
    }
    let version = u16::from_be_bytes([*entry.get(16)?, *entry.get(17)?]);
    let fixed = match version {
        0 => 36,
        1 => 52,
        2 => 72,
        _ => return None,
    };
    let cookie = find(entry.get(fixed..)?, b"alac")?;
    cookie.get(4..28)?.try_into().ok()
}

/// A child box's body by type among `b`'s boxes.
fn find<'a>(mut b: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    while let Some((size, k, h)) = header(b) {
        let size = if size == 0 {
            b.len()
        } else {
            usize::try_from(size).ok()?
        };
        let whole = b.get(..size)?;
        if &k == kind {
            return whole.get(h..);
        }
        b = &b[size..];
    }
    None
}

/// The ES descriptor's decoder config: AAC (object 0x40) and its
/// AudioSpecificConfig.
fn asc(mut d: &[u8]) -> Option<Config> {
    // descriptor tag and its length (one to four bytes, seven bits each)
    let take = |d: &mut &[u8]| -> Option<(u8, usize)> {
        let tag = *d.first()?;
        let mut len = 0usize;
        let mut k = 1;
        loop {
            let b = *d.get(k)?;
            len = (len << 7) | usize::from(b & 0x7F);
            k += 1;
            if b & 0x80 == 0 || k > 4 {
                break;
            }
        }
        *d = d.get(k..)?;
        Some((tag, len))
    };
    let (tag, _) = take(&mut d)?;
    if tag != 3 {
        return None;
    }
    // ES_ID, then flags naming the optional fields
    let flags = *d.get(2)?;
    let mut skip = 3;
    if flags & 0x80 != 0 {
        skip += 2;
    }
    if flags & 0x40 != 0 {
        skip += 1 + usize::from(*d.get(skip)?);
    }
    if flags & 0x20 != 0 {
        skip += 2;
    }
    d = d.get(skip..)?;
    let (tag, _) = take(&mut d)?;
    if tag != 4 || *d.first()? != 0x40 {
        return None;
    }
    d = d.get(13..)?;
    let (tag, len) = take(&mut d)?;
    if tag != 5 {
        return None;
    }
    crate::config(d.get(..len)?)
}
