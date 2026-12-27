//! Ogg pages (RFC 3533): the container of Vorbis (and Opus). A page is a
//! 27-byte header, a lacing table of up to 255 segment sizes and the
//! segments; a packet is the segments up to one shorter than 255, and may
//! run on into the next page.

/// A page's header, read and checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Page {
    /// The header's length with its lacing table.
    pub head: usize,
    /// The segments' total length.
    pub body: usize,
    /// The granule position: for Vorbis, the samples a channel decoded by
    /// the end of the last packet ending on this page (-1: none ends).
    pub granule: i64,
    /// The logical stream's serial number.
    pub serial: u32,
    /// The page's place in its stream.
    pub seq: u32,
    /// Its first packet runs on from the previous page.
    pub continued: bool,
    /// The stream's first page.
    pub first: bool,
    /// The stream's last page.
    pub last: bool,
}

/// The page whose header starts `b` (enough of it to hold the lacing
/// table); `None` when `b` is too short or holds no page header.
#[must_use]
pub fn page(b: &[u8]) -> Option<Page> {
    if b.len() < 27 || &b[..4] != b"OggS" || b[4] != 0 {
        return None;
    }
    let segs = usize::from(b[26]);
    if b.len() < 27 + segs {
        return None;
    }
    let le32 = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    Some(Page {
        head: 27 + segs,
        body: b[27..27 + segs].iter().map(|&s| usize::from(s)).sum(),
        granule: i64::from_le_bytes([b[6], b[7], b[8], b[9], b[10], b[11], b[12], b[13]]),
        serial: le32(14),
        seq: le32(18),
        continued: b[5] & 1 != 0,
        first: b[5] & 2 != 0,
        last: b[5] & 4 != 0,
    })
}

/// A page's fixed 27-byte header alone (its granule, serial and flags;
/// the lengths need the lacing table, so `head` and `body` are 0).
#[must_use]
pub fn page_header(b: &[u8]) -> Option<Page> {
    if b.len() < 27 || &b[..4] != b"OggS" || b[4] != 0 {
        return None;
    }
    let mut full = [0u8; 27];
    full.copy_from_slice(&b[..27]);
    full[26] = 0;
    page(&full)
}

/// The lacing table of a page whose header starts `b`.
#[must_use]
pub fn lacing(b: &[u8]) -> &[u8] {
    &b[27..27 + usize::from(b[26])]
}

/// The page's checksum (CRC-32, polynomial 0x04C11DB7, not reflected,
/// over the page with its own CRC field as zero) matches its header.
#[must_use]
pub fn crc_ok(page: &[u8]) -> bool {
    if page.len() < 27 {
        return false;
    }
    // a nibble at a time: 16 words of table instead of 256
    const fn table() -> [u32; 16] {
        let mut t = [0u32; 16];
        let mut i = 0;
        while i < 16 {
            let mut c = (i as u32) << 28;
            let mut k = 0;
            while k < 4 {
                c = if c & 0x8000_0000 != 0 {
                    (c << 1) ^ 0x04C1_1DB7
                } else {
                    c << 1
                };
                k += 1;
            }
            t[i] = c;
            i += 1;
        }
        t
    }
    const T: [u32; 16] = table();
    let mut crc = 0u32;
    for (i, &byte) in page.iter().enumerate() {
        let byte = if (22..26).contains(&i) { 0 } else { byte };
        crc ^= u32::from(byte) << 24;
        crc = (crc << 4) ^ T[(crc >> 28) as usize];
        crc = (crc << 4) ^ T[(crc >> 28) as usize];
    }
    crc == u32::from_le_bytes([page[22], page[23], page[24], page[25]])
}

/// The place (from `b`'s start) of the next "OggS" with a page header
/// after it, from `from`.
#[must_use]
pub fn find(b: &[u8], from: usize) -> Option<usize> {
    let mut i = from;
    while i + 4 <= b.len() {
        if &b[i..i + 4] == b"OggS" {
            return Some(i);
        }
        i += 1;
    }
    None
}
