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
//! count), a table of a 12-byte entry a picture (its size, condition,
//! width, height and the offset of its pixels) with room for every one
//! there is, then the pixels, each picture's from a sector of its own:
//! premultiplied ARGB, as the store holds them, little-endian words. A file
//! whose head names another pack, pack file or look is never used (a pick,
//! a new pack or the dial moved: the pictures are made as before, and the
//! file begun again). Nothing in it is trusted: sizes past a slot's side,
//! pixels past the file's end or a count over the table are refused.
//!
//! A picture made is added to it once and stays: only its own sectors and
//! then the head are written ([`send_step`]), in room the file has had since
//! it was first made, so no folder or FAT is touched and nothing waits for
//! the card. (Kit 20 wrote all of them again, 0.6 to 0.8 MB and a link that
//! held the loop 84 and 128 ms, each time a forecast brought a new one, and
//! dropped those not on the screens just then: they were made again later.)
//!
//! Iterate: phones keep a launcher's icons as decoded bitmaps in a cache
//! keyed by package version; ours keys them by pack, pack file and look
//! too, and only ever adds the ones the screens needed, so a start reads
//! ~1 MB once by DMA (~0.15 s) where it made 14 pictures in ~0.95 s.

use crate::facecard::{Saved, Sends};
use rp_shell::Size;

/// The file's name on the card.
pub const FILE: &str = "RPSNA.PAK";

const MAGIC: &[u8; 4] = b"RPSN";
const VERSION: u8 = 2;
const HEAD: usize = 16;
const ENTRY: usize = 12;
/// Most pictures kept: every size's every condition.
pub const MAX: usize = 4 * 22;
const SECTOR: usize = 512;
/// The head and the table, whole sectors: read first, written last.
pub const TOP: usize = (HEAD + MAX * ENTRY).div_ceil(SECTOR) * SECTOR;
/// Bytes sent a pass (~2.5 ms of the card's bus).
const SEND: usize = 16 * 1024;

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

/// A kept-pictures file in a buffer, pictures added to it (the store lends
/// each picture's pixels only inside its own call).
pub struct Writer<'b> {
    out: &'b mut [u8],
    n: usize,
    /// Where the next picture's pixels go.
    at: usize,
}

impl<'b> Writer<'b> {
    /// A file for `key` with nothing in it yet.
    #[optimize(size)]
    pub fn begin(key: Key, out: &'b mut [u8]) -> Option<Self> {
        let head = out.get_mut(..TOP)?;
        head.fill(0);
        head[..4].copy_from_slice(MAGIC);
        head[4] = VERSION;
        head[5] = key.pack;
        head[6] = key.step;
        head[7] = u8::from(key.original);
        head[8..12].copy_from_slice(&key.file_len.to_le_bytes());
        Some(Self { out, n: 0, at: TOP })
    }

    /// The file for `key` the buffer holds, gone on with.
    #[optimize(size)]
    pub fn go_on(key: Key, out: &'b mut [u8]) -> Option<Self> {
        let (n, at) = (Snap::read(out, key)?.len(), end(out, key)?);
        Some(Self { out, n, at })
    }

    /// Whether it holds condition `icon` at `size`.
    #[must_use]
    pub fn has(&self, size: Size, icon: u8) -> bool {
        let table = &self.out[HEAD..HEAD + self.n * ENTRY];
        let mut entries = table.as_chunks::<ENTRY>().0.iter();
        entries.any(|e| e[0] == size_code(size) && e[1] == icon)
    }

    /// Condition `icon`'s picture at `size`, `w` x `h`, its pixels `px`:
    /// `None` (nothing written) past the table's room or the buffer's, or
    /// pixels that don't match the size.
    #[optimize(size)]
    pub fn add(&mut self, size: Size, icon: u8, w: u16, h: u16, px: &[u32]) -> Option<()> {
        let bytes = usize::from(w) * usize::from(h) * 4;
        if self.n >= MAX || px.len() * 4 != bytes {
            return None;
        }
        let next = self.at.checked_add(bytes)?.div_ceil(SECTOR) * SECTOR;
        let (dst, tail) = self.out.get_mut(self.at..next)?.split_at_mut(bytes);
        for (d, p) in dst.as_chunks_mut::<4>().0.iter_mut().zip(px) {
            *d = p.to_le_bytes();
        }
        tail.fill(0);
        let e = &mut self.out[HEAD + self.n * ENTRY..HEAD + (self.n + 1) * ENTRY];
        e[0] = size_code(size);
        e[1] = icon;
        e[2..4].copy_from_slice(&w.to_le_bytes());
        e[4..6].copy_from_slice(&h.to_le_bytes());
        e[6..8].fill(0);
        e[8..12].copy_from_slice(&(self.at as u32).to_le_bytes());
        self.at = next;
        self.n += 1;
        self.out[12] = self.n as u8;
        Some(())
    }

    /// The file's bytes so far (whole sectors).
    #[must_use]
    pub const fn len(&self) -> usize {
        self.at
    }

    /// Whether it holds no picture.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.n == 0
    }
}

/// The bytes the file whose [`TOP`] is `top` takes, if it was made from
/// `key` and its table is sound.
#[must_use]
#[optimize(size)]
pub fn end(top: &[u8], key: Key) -> Option<usize> {
    let n = Snap::read(top, key)?.len();
    let table = top.get(HEAD..HEAD + n * ENTRY)?;
    table.as_chunks::<ENTRY>().0.iter().try_fold(TOP, |m, e| {
        let half = |k: usize| usize::from(u16::from_le_bytes([e[k], e[k + 1]]));
        let off = u32::from_le_bytes([e[8], e[9], e[10], e[11]]) as usize;
        let to = off.checked_add(half(2) * half(4) * 4)?;
        Some(m.max(to.checked_next_multiple_of(SECTOR)?))
    })
}

/// What of the file in the buffer the card has yet to get.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sending {
    /// The file's first sector on the card.
    lba: u32,
    /// Bytes: the next to send, and the file's end.
    at: usize,
    end: usize,
    step: Step,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// The old head and table wiped (a file begun again).
    Wipe,
    Pixels,
    Top,
    Last,
}

impl Sending {
    /// The file in `buf` (`len` bytes, `had` of them on the card already as
    /// far as is known) to the card's room at `lba`, whose [`TOP`] is `top`
    /// now. The pictures the card has are left alone if that says it is this
    /// very file; else (another card, a file for another pack or look) it
    /// is written whole.
    #[must_use]
    #[optimize(size)]
    pub fn new(lba: u32, buf: &[u8], len: usize, had: usize, top: &[u8]) -> Self {
        let n = top.get(12).map_or(0, |&n| usize::from(n));
        let same = had >= TOP
            && n > 0
            && n <= MAX
            && top.len() >= TOP
            && top[..12] == buf[..12]
            && top[HEAD..HEAD + n * ENTRY] == buf[HEAD..HEAD + n * ENTRY]
            && Self::ends(top, n) == had;
        Self {
            lba,
            at: if same { had } else { TOP },
            end: len,
            step: if same { Step::Pixels } else { Step::Wipe },
        }
    }

    /// Where the pictures of `top`'s first `n` entries end: the last added
    /// is the furthest.
    fn ends(top: &[u8], n: usize) -> usize {
        let e = &top[HEAD + (n - 1) * ENTRY..HEAD + n * ENTRY];
        let half = |k: usize| usize::from(u16::from_le_bytes([e[k], e[k + 1]]));
        let off = u32::from_le_bytes([e[8], e[9], e[10], e[11]]) as usize;
        (off.saturating_add(half(2) * half(4) * 4)).div_ceil(SECTOR) * SECTOR
    }

    /// The bytes it sends in all.
    #[must_use]
    pub const fn bytes(&self) -> usize {
        self.end - self.at + TOP
    }
}

/// The next step of the file's way to the card: the new pictures' pixels
/// [`SEND`] at a time, then the head and table that name them, each sent
/// once the card has the one before and never waited for. The table in place
/// until then names only what is there, so a power cut leaves the pictures
/// there were (a file begun again: none), never a wrong one.
///
/// # Errors
/// The card refused or lost a write.
#[inline(never)]
#[optimize(size)]
pub fn send_step(card: &mut dyn Sends, s: &mut Sending, buf: &[u8]) -> Result<Saved, &'static str> {
    const REFUSED: &str = "the card refused the write";
    if !card.sent().map_err(|_| "the card lost a write")? {
        return Ok(Saved::Waits);
    }
    if s.step == Step::Pixels && s.at >= s.end {
        s.step = Step::Top;
    }
    match s.step {
        Step::Wipe => {
            card.send(s.lba, &[0; TOP]).map_err(|_| REFUSED)?;
            s.step = Step::Pixels;
        }
        Step::Pixels => {
            let to = s.end.min(s.at + SEND);
            let part = buf.get(s.at..to).ok_or("no such picture")?;
            card.send(s.lba + (s.at / SECTOR) as u32, part)
                .map_err(|_| REFUSED)?;
            s.at = to;
        }
        Step::Top => {
            let top = buf.get(..TOP).ok_or("no such picture")?;
            card.send(s.lba, top).map_err(|_| REFUSED)?;
            s.step = Step::Last;
        }
        Step::Last => return Ok(Saved::Done),
    }
    Ok(Saved::Goes)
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
    use crate::facecard::tests::Card;
    use rp_hal_api::BlockDevice;
    use std::vec::Vec;

    const KEY: Key = Key {
        pack: 2,
        file_len: 1_408_989,
        step: 5,
        original: false,
    };
    const ROOM: usize = 1280 * 1024;
    const LBA: u32 = 7;

    /// A picture of its own for each size and condition.
    fn pic(size: Size, icon: u8) -> (u16, u16, Vec<u32>) {
        let w = size.side() - u16::from(icon % 3);
        let h = size.side() - u16::from(icon % 5);
        let seed = u32::from(size_code(size)) << 8 | u32::from(icon);
        let px = (0..u32::from(w) * u32::from(h)).map(|k| k.wrapping_mul(0x9E37_79B9) ^ seed);
        (w, h, px.collect())
    }

    fn add(w: &mut Writer<'_>, what: &[(Size, u8)]) {
        for &(size, i) in what {
            let (pw, ph, px) = pic(size, i);
            assert!(!w.has(size, i));
            w.add(size, i, pw, ph, &px).expect("room");
            assert!(w.has(size, i));
        }
    }

    fn holds(b: &[u8], what: &[(Size, u8)]) {
        let s = Snap::read(b, KEY).expect("its key");
        assert_eq!(s.len(), what.len());
        for &(size, i) in what {
            let (pw, ph, px) = pic(size, i);
            let (w, h, got) = s.get(size, usize::from(i)).expect("kept");
            let mut out = vec![0u32; px.len()];
            copy_into(got, &mut out);
            assert!((w, h) == (pw, ph) && out == px, "{size:?} {i}");
        }
    }

    fn card() -> Card {
        Card {
            bytes: vec![0xA5; (ROOM / 512 + 16) * 512],
            ..Card::default()
        }
    }

    fn top(c: &mut Card) -> Vec<u8> {
        let mut t = vec![0u8; TOP];
        c.read_blocks(LBA, &mut t).unwrap();
        t
    }

    /// The file as a start reads it: its top, then as far as that says.
    fn back(c: &mut Card) -> Option<Vec<u8>> {
        let t = top(c);
        let mut b = vec![0u8; end(&t, KEY)?];
        c.read_blocks(LBA, &mut b).unwrap();
        Some(b)
    }

    fn send(c: &mut Card, buf: &[u8], len: usize, had: usize) -> usize {
        let t = top(c);
        let mut s = Sending::new(LBA, buf, len, had, &t);
        let bytes = s.bytes();
        while send_step(c, &mut s, buf).unwrap() != Saved::Done {}
        bytes
    }

    const FIRST: [(Size, u8); 3] = [(Size::Hero, 3), (Size::Card, 17), (Size::Row, 0)];
    const NEW: [(Size, u8); 2] = [(Size::Card, 4), (Size::Row, 21)];

    #[test]
    fn a_new_picture_is_added_and_the_others_stay_and_are_not_written_again() {
        let mut c = card();
        let mut buf = vec![0u8; ROOM];
        let mut w = Writer::begin(KEY, &mut buf).unwrap();
        add(&mut w, &FIRST);
        let len = w.len();
        assert_eq!(send(&mut c, &buf, len, 0), len);
        let b = back(&mut c).unwrap();
        holds(&b, &FIRST);
        // the next start: read, and two more made
        let mut buf = vec![0u8; ROOM];
        buf[..b.len()].copy_from_slice(&b);
        let mut w = Writer::go_on(KEY, &mut buf).unwrap();
        assert_eq!(w.len(), len);
        add(&mut w, &NEW);
        let more = w.len();
        let bytes = send(&mut c, &buf, more, len);
        assert_eq!(bytes, more - len + TOP, "only the new ones and the table");
        assert!(bytes < 30 * 1024, "{bytes}");
        let all: Vec<_> = FIRST.iter().chain(&NEW).copied().collect();
        holds(&back(&mut c).unwrap(), &all);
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
            assert!(Snap::read(&buf, k).is_none(), "{k:?}");
            assert!(end(&buf, k).is_none() && Writer::go_on(k, &mut buf).is_none());
        }
    }

    /// The card isn't the one the file was read from (swapped during a
    /// game), or its file is another pack's: written whole.
    #[test]
    fn a_card_that_holds_another_file_gets_this_one_whole() {
        let mut buf = vec![0u8; ROOM];
        let mut w = Writer::begin(KEY, &mut buf).unwrap();
        add(&mut w, &FIRST);
        let had = w.len();
        add(&mut w, &NEW);
        let len = w.len();
        let mut other = vec![0u8; ROOM];
        for k in [KEY, Key { pack: 1, ..KEY }] {
            for pics in [&NEW[..], &FIRST[..1], &[]] {
                let mut c = card();
                let mut w = Writer::begin(k, &mut other).unwrap();
                add(&mut w, pics);
                let n = w.len();
                send(&mut c, &other, n, 0);
                assert_eq!(send(&mut c, &buf, len, had), len);
                let all: Vec<_> = FIRST.iter().chain(&NEW).copied().collect();
                holds(&back(&mut c).unwrap(), &all);
            }
        }
    }

    /// The power gone, the card pulled or a write lost after every step, each
    /// sector of the last landed or not: the next start finds the pictures
    /// there were or all of them, never a wrong one.
    #[test]
    fn cut_off_anywhere_it_names_only_what_is_there() {
        // (more than one sector of the table)
        let many: Vec<(Size, u8)> = (0..22)
            .flat_map(|i| [(Size::Row, i), (Size::Card, i)])
            .collect();
        let mut buf = vec![0u8; ROOM];
        let mut w = Writer::begin(KEY, &mut buf).unwrap();
        add(&mut w, &many[..40]);
        let had = w.len();
        let mut first = card();
        send(&mut first, &buf, had, 0);
        let mut w = Writer::go_on(KEY, &mut buf).unwrap();
        add(&mut w, &many[40..]);
        let len = w.len();
        for had in [had, 0] {
            let mut stop = 0;
            loop {
                let mut c = card();
                c.bytes.copy_from_slice(&first.bytes);
                let t = top(&mut c);
                let mut s = Sending::new(LBA, &buf, len, had, &t);
                let from = c.sends;
                let mut over = false;
                while c.sends - from < stop && !over {
                    over = send_step(&mut c, &mut s, &buf).unwrap() == Saved::Done;
                }
                let (lba, last) = c.pending.take().map_or((0, Vec::new()), |p| (p.0, p.1));
                let sectors = last.len() / 512;
                let base = c.bytes.clone();
                for landed in 0..1usize << sectors.min(TOP / 512) {
                    c.bytes.copy_from_slice(&base);
                    for k in (0..sectors).filter(|&k| k > 2 || landed >> k & 1 != 0) {
                        let part = &last[k * 512..(k + 1) * 512];
                        c.write_blocks(lba + k as u32, part).unwrap();
                    }
                    let Some(b) = back(&mut c) else {
                        assert!(had == 0 && !over, "the pictures there were are gone");
                        continue;
                    };
                    let f = Snap::read(&b, KEY).unwrap();
                    let mut n = 0;
                    for &(size, i) in &many {
                        if let Some((_, _, got)) = f.get(size, usize::from(i)) {
                            let (_, _, px) = pic(size, i);
                            let mut out = vec![0u32; px.len()];
                            copy_into(got, &mut out);
                            assert!(out == px, "a wrong picture after {stop}");
                            n += 1;
                        }
                    }
                    assert!(had == 0 || n >= 40, "{n} after {stop}");
                    assert!(!over || n == many.len());
                }
                if over {
                    break;
                }
                stop += 1;
            }
            assert!(stop > 3, "{stop}");
        }
        // pulled, or lost: said, and never done
        for pulled in [true, false] {
            let mut c = card();
            c.bytes.copy_from_slice(&first.bytes);
            let t = top(&mut c);
            let mut s = Sending::new(LBA, &buf, len, had, &t);
            assert_eq!(send_step(&mut c, &mut s, &buf), Ok(Saved::Goes));
            (c.pulled, c.loses) = (pulled, !pulled);
            let e = loop {
                match send_step(&mut c, &mut s, &buf) {
                    Ok(Saved::Waits) => {}
                    r => break r,
                }
            };
            assert_eq!(e, Err("the card lost a write"));
        }
    }

    #[test]
    fn a_damaged_file_is_refused_never_read_past_its_end() {
        let mut buf = vec![0u8; ROOM];
        let mut w = Writer::begin(KEY, &mut buf).unwrap();
        let px = [7u32; 4];
        w.add(Size::Card, 1, 2, 2, &px).unwrap();
        let len = w.len();
        // pixels that don't match the size, or no room: not written
        assert!(w.add(Size::Card, 2, 3, 3, &px).is_none());
        assert!(Writer::begin(KEY, &mut [0u8; 20]).is_none());
        let mut small = vec![0u8; TOP];
        let mut w = Writer::begin(KEY, &mut small).unwrap();
        assert!(w.add(Size::Card, 1, 2, 2, &px).is_none() && w.is_empty());
        // cut short: its pixels past the end
        let s = Snap::read(&buf[..TOP], KEY).unwrap();
        assert!(s.get(Size::Card, 1).is_none());
        let get = |b: &[u8]| Snap::read(b, KEY).unwrap().get(Size::Card, 1).is_some();
        assert!(get(&buf[..len]));
        // a size past the slot's side
        let mut bad = buf[..len].to_vec();
        bad[HEAD + 2..HEAD + 4].copy_from_slice(&500u16.to_le_bytes());
        assert!(!get(&bad));
        // pixels said to be past any file
        let mut bad = buf[..len].to_vec();
        bad[HEAD + 8..HEAD + 12].fill(0xFF);
        assert!(!get(&bad) && end(&bad, KEY).is_none_or(|n| n > ROOM));
        // a count past the table
        let mut bad = buf[..len].to_vec();
        bad[12] = 89;
        assert!(Snap::read(&bad, KEY).is_none());
        // the file from before, or none at all
        let mut bad = buf[..len].to_vec();
        bad[4] = 1;
        assert!(Snap::read(&bad, KEY).is_none());
        assert!(Snap::read(&[0u8; 64], KEY).is_none());
        assert!(Snap::read(&[], KEY).is_none());
    }
}
