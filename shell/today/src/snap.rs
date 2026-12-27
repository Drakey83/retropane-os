//! Today's pictures kept made (R153 step 3, P4's C; R706): the pictures
//! the screens show, at the sizes they are shown, written to the OS's own
//! card as they were made, and put straight into the store at the next
//! start instead of being inflated and made smaller again (option C's
//! decode was its missed target: 68 ms a picture, 116 ms the slowest, run
//! os-0020; its own fallback was this file,
//! docs/research/sheets/weather-p4-p5-p7.md way C).
//!
//! The file (`RPSNA.PAK`): a 16-byte head (`RPSN`, the version, the pack's
//! tag, the contrast dial's step, Original, the pack file's length, the
//! count), a 12-byte entry a picture (its size, condition, width, height
//! and the offset of its pixels), then the pixels: premultiplied ARGB, as
//! the store holds them, little-endian words. A file whose head names
//! another pack, pack file or look is never used (a pick, a new pack or the
//! dial moved: the pictures are made as before, and the file written
//! again). Nothing in it is trusted: sizes past a slot's side, pixels past
//! the file's end or a count over the table are refused.
//!
//! Iterate: phones keep a launcher's icons as decoded bitmaps in a cache
//! keyed by package version; ours keys them by pack, pack file and look
//! too, and holds exactly the pictures the screens showed last, so a start
//! reads ~1 MB once by DMA (~0.15 s) where it made 14 pictures in ~0.95 s.

use rp_shell::Size;

/// The file's name on the card.
pub const FILE: &str = "RPSNA.PAK";

const MAGIC: &[u8; 4] = b"RPSN";
const VERSION: u8 = 1;
const HEAD: usize = 16;
const ENTRY: usize = 12;
/// Most pictures kept: every size's every condition.
const MAX: usize = 4 * 22;

/// What the kept pictures were made from: a file is used only when this
/// matches what the shell would make them from now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    /// The pack's tag (0: the default pack).
    pub pack: u8,
    /// The pack file's length (its first part's), a new pack under the
    /// same tag told apart.
    pub file_len: u32,
    /// The contrast dial's step.
    pub step: u8,
    /// Original look.
    pub original: bool,
}

fn size_code(s: Size) -> u8 {
    Size::ALL.iter().position(|&z| z == s).unwrap_or(0) as u8
}

/// A kept-pictures file written into a buffer a picture at a time (the
/// store lends each picture's pixels only inside its own call).
pub struct Writer<'b> {
    out: &'b mut [u8],
    /// Entries reserved, and written.
    max: usize,
    n: usize,
    /// Where the next picture's pixels go.
    at: usize,
}

impl<'b> Writer<'b> {
    /// A file for `key` with room in its table for `count` pictures.
    #[optimize(size)]
    pub fn begin(key: Key, count: usize, out: &'b mut [u8]) -> Option<Self> {
        if count > MAX {
            return None;
        }
        let head = out.get_mut(..HEAD)?;
        head.fill(0);
        head[..4].copy_from_slice(MAGIC);
        head[4] = VERSION;
        head[5] = key.pack;
        head[6] = key.step;
        head[7] = u8::from(key.original);
        head[8..12].copy_from_slice(&key.file_len.to_le_bytes());
        let at = HEAD + count * ENTRY;
        out.get_mut(HEAD..at)?.fill(0);
        Some(Self {
            out,
            max: count,
            n: 0,
            at,
        })
    }

    /// Condition `icon`'s picture at `size`, `w` x `h`, its pixels `px`:
    /// `None` (nothing written) past the table's room or the buffer's, or
    /// pixels that don't match the size.
    #[optimize(size)]
    pub fn add(&mut self, size: Size, icon: u8, w: u16, h: u16, px: &[u32]) -> Option<()> {
        let bytes = usize::from(w) * usize::from(h) * 4;
        if self.n >= self.max || px.len() * 4 != bytes {
            return None;
        }
        let dst = self.out.get_mut(self.at..self.at.checked_add(bytes)?)?;
        for (d, p) in dst.as_chunks_mut::<4>().0.iter_mut().zip(px) {
            *d = p.to_le_bytes();
        }
        let e = &mut self.out[HEAD + self.n * ENTRY..HEAD + (self.n + 1) * ENTRY];
        e[0] = size_code(size);
        e[1] = icon;
        e[2..4].copy_from_slice(&w.to_le_bytes());
        e[4..6].copy_from_slice(&h.to_le_bytes());
        e[6..8].fill(0);
        e[8..12].copy_from_slice(&(self.at as u32).to_le_bytes());
        self.at += bytes;
        self.n += 1;
        Some(())
    }

    /// The file's length, its count written and the last sector's tail
    /// zeroed (`None`: no room for the tail).
    #[optimize(size)]
    pub fn finish(self) -> Option<usize> {
        self.out[12] = self.n as u8;
        let end = self.at.div_ceil(512) * 512;
        self.out.get_mut(self.at..end)?.fill(0);
        Some(self.at)
    }
}

/// The file's bytes for `key` and `pics` (each: its size, condition,
/// width, height and pixels) into `out` ([`Writer`] at once): its length,
/// or `None` if it doesn't fit or a picture's pixels don't match its size.
#[optimize(size)]
pub fn write(key: Key, pics: &[(Size, u8, u16, u16, &[u32])], out: &mut [u8]) -> Option<usize> {
    let mut w = Writer::begin(key, pics.len(), out)?;
    for &(size, icon, pw, ph, px) in pics {
        w.add(size, icon, pw, ph, px)?;
    }
    w.finish()
}

/// A kept-pictures file read and checked against what would be made now.
#[derive(Clone, Copy, Debug)]
pub struct Snap<'a> {
    b: &'a [u8],
    n: usize,
}

impl<'a> Snap<'a> {
    /// The file `b`, if it is one and was made from `key`.
    #[must_use]
    #[optimize(size)]
    pub fn read(b: &'a [u8], key: Key) -> Option<Self> {
        let h = b.get(..HEAD)?;
        let n = usize::from(h[12]);
        let ok = &h[..4] == MAGIC
            && h[4] == VERSION
            && h[5] == key.pack
            && h[6] == key.step
            && h[7] == u8::from(key.original)
            && u32::from_le_bytes([h[8], h[9], h[10], h[11]]) == key.file_len
            && n <= MAX
            && b.len() >= HEAD + n * ENTRY;
        ok.then_some(Self { b, n })
    }

    /// How many pictures it holds.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.n
    }

    /// Whether it holds none.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.n == 0
    }

    /// Condition `icon`'s picture at `size`: its width, height and pixels
    /// (little-endian premultiplied ARGB), if kept and sound.
    #[must_use]
    #[optimize(size)]
    pub fn get(&self, size: Size, icon: usize) -> Option<(u16, u16, &'a [u8])> {
        let code = size_code(size);
        for k in 0..self.n {
            let e = self.b.get(HEAD + k * ENTRY..HEAD + (k + 1) * ENTRY)?;
            if e[0] != code || usize::from(e[1]) != icon {
                continue;
            }
            let w = u16::from_le_bytes([e[2], e[3]]);
            let h = u16::from_le_bytes([e[4], e[5]]);
            let side = size.side();
            if w == 0 || h == 0 || w > side || h > side {
                return None;
            }
            let off = u32::from_le_bytes([e[8], e[9], e[10], e[11]]) as usize;
            let bytes = usize::from(w) * usize::from(h) * 4;
            let px = self.b.get(off..off.checked_add(bytes)?)?;
            return Some((w, h, px));
        }
        None
    }
}

/// `px` (from [`Snap::get`]) into a store picture's words.
pub fn copy_into(px: &[u8], out: &mut [u32]) {
    for (o, b) in out.iter_mut().zip(px.as_chunks::<4>().0) {
        *o = u32::from_le_bytes(*b);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: Key = Key {
        pack: 2,
        file_len: 1_408_989,
        step: 5,
        original: false,
    };

    #[test]
    fn kept_pictures_come_back_as_they_went_in_and_only_for_their_key() {
        let hero: [u32; 6] = [1, 2, 3, 4, 0xFF00_00FF, 0x8080_8080];
        let card: [u32; 4] = [9, 8, 7, 0xDEAD_BEEF];
        let mut buf = [0u8; 2048];
        let len = write(
            KEY,
            &[(Size::Hero, 3, 3, 2, &hero), (Size::Card, 17, 2, 2, &card)],
            &mut buf,
        )
        .expect("fits");
        assert_eq!(len, HEAD + 2 * ENTRY + 40);
        let s = Snap::read(&buf[..len], KEY).expect("its key");
        assert_eq!(s.len(), 2);
        let (w, h, px) = s.get(Size::Hero, 3).expect("kept");
        assert_eq!((w, h), (3, 2));
        let mut out = [0u32; 6];
        copy_into(px, &mut out);
        assert_eq!(out, hero);
        let (_, _, px) = s.get(Size::Card, 17).expect("kept");
        let mut out = [0u32; 4];
        copy_into(px, &mut out);
        assert_eq!(out, card);
        // not kept: another size or condition
        assert!(s.get(Size::Card, 3).is_none());
        assert!(s.get(Size::Row, 17).is_none());
        // another pack, pack file or look: never used
        for k in [
            Key { pack: 0, ..KEY },
            Key { file_len: 1, ..KEY },
            Key { step: 6, ..KEY },
            Key {
                original: true,
                ..KEY
            },
        ] {
            assert!(Snap::read(&buf[..len], k).is_none(), "{k:?}");
        }
    }

    #[test]
    fn a_damaged_file_is_refused_never_read_past_its_end() {
        let px = [7u32; 4];
        let mut buf = [0u8; 1024];
        let len = write(KEY, &[(Size::Card, 1, 2, 2, &px)], &mut buf).unwrap();
        // cut short: its pixels past the end
        let s = Snap::read(&buf[..len - 1], KEY).unwrap();
        assert!(s.get(Size::Card, 1).is_none());
        // a size past the slot's side
        let mut bad = buf;
        bad[HEAD + 2..HEAD + 4].copy_from_slice(&500u16.to_le_bytes());
        assert!(
            Snap::read(&bad[..len], KEY)
                .unwrap()
                .get(Size::Card, 1)
                .is_none()
        );
        // a count past the table
        let mut bad = buf;
        bad[12] = 80;
        assert!(Snap::read(&bad[..len], KEY).is_none());
        // not a kept-pictures file at all
        assert!(Snap::read(&[0u8; 64], KEY).is_none());
        assert!(Snap::read(&[], KEY).is_none());
        // pixels that don't match the size: not written
        assert!(write(KEY, &[(Size::Card, 1, 3, 3, &px)], &mut buf).is_none());
        // too small a buffer: not written
        assert!(write(KEY, &[(Size::Card, 1, 2, 2, &px)], &mut [0u8; 20]).is_none());
    }
}
