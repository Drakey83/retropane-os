//! A song's own words and picture: its title, artist and album, and where
//! its cover lies in the file (R749, music-player.md "Covers").
//!
//! Every file is hostile input (security.md): every size in a tag is
//! checked against the tag's and the file's ends, the walk is bounded in
//! frames and in reads, and a damaged tag ends the walk with what was
//! found so far; never a panic, never a read asked for outside the file.
//!
//! Iterate, don't imitate (rule 0): libid3tag and TagLib read the whole
//! tag into memory and build every frame (a 300 KB cover copied to find a
//! 10-byte title); Windows Media Player Mobile read only ID3v1's 30
//! Latin-1 letters. Ours **walks the tag in the file**: the reader asks
//! for a frame's 10-byte head, steps over what it does not want without
//! reading it, and takes at most 256 bytes of a text. The picture is
//! never read here at all: it is handed back as a place and a length, so
//! the JPEG decoder is fed straight from the card. All of ID3v2.2, 2.3
//! and 2.4 (their three size rules, 2.4's size written wrongly by one
//! well-known tagger, the unsynchronisation of a whole tag or one frame,
//! the four text encodings) and ID3v1 at the file's end, in about a
//! kilobyte of state.

/// The most bytes of a title, artist or album kept (UTF-8, cut at a
/// letter's end).
pub const TEXT: usize = 96;

/// A title, an artist or an album, as UTF-8.
#[derive(Clone, Copy)]
pub struct Text {
    b: [u8; TEXT],
    n: u8,
}

impl Text {
    /// No words.
    pub const EMPTY: Self = Self { b: [0; TEXT], n: 0 };

    /// The words (UTF-8).
    #[must_use]
    pub fn get(&self) -> &[u8] {
        &self.b[..usize::from(self.n)]
    }

    /// Whether there are none.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.n == 0
    }

    /// Words from UTF-8 bytes (another container's tag: FLAC's comments,
    /// MP4's atoms, R758): their valid start, as much as fits whole,
    /// trailing spaces dropped.
    #[must_use]
    pub fn from_utf8(b: &[u8]) -> Self {
        let ok = match core::str::from_utf8(b) {
            Ok(s) => s,
            Err(e) => core::str::from_utf8(&b[..e.valid_up_to()]).unwrap_or(""),
        };
        let mut t = Self::EMPTY;
        for c in ok.chars() {
            if !t.push(c) {
                break;
            }
        }
        t.trimmed()
    }

    /// `c` added if it fits whole; whether it did.
    fn push(&mut self, c: char) -> bool {
        let mut four = [0u8; 4];
        let s = c.encode_utf8(&mut four).as_bytes();
        let n = usize::from(self.n);
        if n + s.len() > TEXT {
            return false;
        }
        self.b[n..n + s.len()].copy_from_slice(s);
        self.n += s.len() as u8;
        true
    }

    /// Spaces and controls at its end dropped.
    fn trimmed(mut self) -> Self {
        while self.n > 0 && self.b[usize::from(self.n) - 1] <= b' ' {
            self.n -= 1;
        }
        self
    }
}

impl core::fmt::Debug for Text {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(core::str::from_utf8(self.get()).unwrap_or("?"))
    }
}

/// What a cover's bytes are, told from their first bytes (never from the
/// tag's own word for it).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// A JPEG file.
    Jpeg,
    /// A PNG file.
    Png,
}

/// What `magic` (a picture's first bytes) starts.
#[must_use]
pub fn kind_of(magic: &[u8]) -> Option<Kind> {
    if magic.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(Kind::Jpeg)
    } else if magic.starts_with(&[0x89, b'P', b'N', b'G']) {
        Some(Kind::Png)
    } else {
        None
    }
}

/// Where a song's cover lies in its file.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Cover {
    /// The picture's first byte in the file.
    pub at: u64,
    /// Its bytes as they lie in the file.
    pub len: u32,
    /// What it is.
    pub kind: Kind,
    /// Whether its bytes are unsynchronised (a zero after every 0xFF: the
    /// reader takes them out with [`destuff`]).
    pub unsync: bool,
}

/// What a song says of itself.
#[derive(Clone, Copy, Debug)]
pub struct Tags {
    /// The song's title.
    pub title: Text,
    /// Who plays it (the album's artist when the song names none).
    pub artist: Text,
    /// The album.
    pub album: Text,
    /// The cover in the file, if it has one: the front cover when there
    /// are several pictures, else the first.
    pub cover: Option<Cover>,
    /// Its place on the album (0: not said), so an album plays in order.
    pub track: u8,
    /// Its genre as the file says it (R763): a name, or ID3's number as
    /// "(17)" or "17" (the Music app names the numbers: the resident
    /// shell keeps no table of 192 names).
    pub genre: Text,
    /// Its loudness correction (R763: ReplayGain).
    pub gain: Gain,
}

/// A song's ReplayGain (R763), as its tags say it: the track's and the
/// album's gain in hundredths of a dB ([`Gain::NONE`]'s `i16::MIN`: not
/// said) and their peaks in thousandths of full scale (0: not said).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Gain {
    /// The track's gain (hundredths of a dB).
    pub track: i16,
    /// The album's gain (hundredths of a dB).
    pub album: i16,
    /// The track's loudest sample (thousandths of full scale).
    pub track_peak: u16,
    /// The album's loudest sample (thousandths of full scale).
    pub album_peak: u16,
}

impl Gain {
    /// Nothing said.
    pub const NONE: Self = Self {
        track: i16::MIN,
        album: i16::MIN,
        track_peak: 0,
        album_peak: 0,
    };

    /// A tag `key` = `value` taken if it is ReplayGain's (any format's
    /// key: Vorbis, FLAC, APE, ID3's TXXX description, MP4's freeform
    /// name; any case), or Opus's R128 (Q7.8 dB against -23 LUFS, made
    /// ReplayGain's -18 by adding 5 dB). Whether it was one.
    #[inline(never)]
    pub fn take(&mut self, key: &[u8], value: &[u8]) -> bool {
        // one compare loop over the keys (literals compared one by one
        // were unrolled into 3 KB of the resident shell)
        const KEYS: [&[u8]; 6] = [
            b"REPLAYGAIN_TRACK_GAIN",
            b"REPLAYGAIN_ALBUM_GAIN",
            b"REPLAYGAIN_TRACK_PEAK",
            b"REPLAYGAIN_ALBUM_PEAK",
            b"R128_TRACK_GAIN",
            b"R128_ALBUM_GAIN",
        ];
        let Some(k) = KEYS.iter().position(|k| same(k, key)) else {
            return false;
        };
        match k {
            0 | 1 => {
                if let Some(v) = db_of(value) {
                    *if k == 0 {
                        &mut self.track
                    } else {
                        &mut self.album
                    } = v;
                }
            }
            2 | 3 => {
                if let Some(v) = peak_of(value) {
                    *if k == 2 {
                        &mut self.track_peak
                    } else {
                        &mut self.album_peak
                    } = v;
                }
            }
            _ => {
                if let Some(q) = int_of(value) {
                    // q / 256 dB + 5 dB, in hundredths
                    let cb = (q * 100 / 256 + 500).clamp(-6000, 6000) as i16;
                    *if k == 4 {
                        &mut self.track
                    } else {
                        &mut self.album
                    } = cb;
                }
            }
        }
        true
    }

    /// The gain to play at, Q12 (4096: as it is), the album's when
    /// `album` and it is said (else the track's); a peak said keeps the
    /// loudest sample at full scale (no clipping); kept within -24..+12 dB.
    #[must_use]
    pub fn q12(&self, album: bool) -> i32 {
        let (g, p) = if album && self.album != i16::MIN {
            (self.album, self.album_peak)
        } else {
            (self.track, self.track_peak)
        };
        if g == i16::MIN {
            return 4096;
        }
        let g = i32::from(g).clamp(-2400, 1200);
        // 10^(g/2000) in Q12 by its powers of two: 2^(g / 602.06)
        let mut q = pow2_q12(g * 1000 / 602);
        if p > 0 {
            // at most full scale over the peak
            q = q.min(4096 * 1000 / i32::from(p).max(1));
        }
        q.clamp(256, 16384)
    }
}

/// Whether `a` and `b` are the same letters, case ignored (one loop).
#[inline(never)]
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.eq_ignore_ascii_case(y))
}

/// 2^(m/1000) in Q12 for m in thousandths (to within 0.1%: the octave by
/// a shift, the rest by a cubic fitted to 2^x on 0..1).
fn pow2_q12(m: i32) -> i32 {
    let (oct, frac) = (m.div_euclid(1000), m.rem_euclid(1000));
    // 2^x ~ 1 + 0.6957x + 0.2251x^2 + 0.0792x^3, x = frac/1000 (Q12)
    let x = i64::from(frac) * 4096 / 1000;
    let y = 4096 + (2850 * x + ((922 * x * x) >> 12) + ((324 * x * x * x) >> 24)) / 4096;
    let y = y as i32;
    if oct >= 0 {
        y << oct.min(4)
    } else {
        y >> (-oct).min(15)
    }
}

/// A gain's text, "-6.54 dB" or "+1.2 dB", in hundredths of a dB.
#[inline(never)]
fn db_of(v: &[u8]) -> Option<i16> {
    let (int, frac) = number(v)?;
    Some((int * 100 + frac / 10).clamp(-9999, 9999) as i16)
}

/// A peak's text, "0.988547", in thousandths.
#[inline(never)]
fn peak_of(v: &[u8]) -> Option<u16> {
    let (int, frac) = number(v)?;
    u16::try_from(int * 1000 + frac).ok().filter(|&p| p > 0)
}

/// A whole number's text ("-1536").
#[inline(never)]
fn int_of(v: &[u8]) -> Option<i32> {
    number(v).map(|(i, _)| i)
}

/// A decimal's text as its whole part and thousandths, signs kept on
/// both ("-6.543" is (-6, -543)); spaces before, words after ignored.
#[inline(never)]
fn number(v: &[u8]) -> Option<(i32, i32)> {
    let mut it = v.iter().copied().skip_while(|c| *c == b' ').peekable();
    let neg = match it.peek() {
        Some(b'-') => {
            it.next();
            true
        }
        Some(b'+') => {
            it.next();
            false
        }
        _ => false,
    };
    let (mut int, mut digits) = (0i32, 0);
    while let Some(&c) = it.peek().filter(|c| c.is_ascii_digit()) {
        int = int.saturating_mul(10).saturating_add(i32::from(c - b'0'));
        digits += 1;
        it.next();
    }
    let mut frac = 0;
    if it.peek() == Some(&b'.') {
        it.next();
        for k in 0..3 {
            match it.peek().filter(|c| c.is_ascii_digit()) {
                Some(&c) => {
                    frac += i32::from(c - b'0') * [100, 10, 1][k];
                    digits += 1;
                    it.next();
                }
                None => break,
            }
        }
    }
    if digits == 0 {
        return None;
    }
    Some(if neg { (-int, -frac) } else { (int, frac) })
}

/// A track number's text read: its leading digits ("3", "03/12"), 0
/// when it has none or is past 255.
#[must_use]
pub fn track_of(b: &[u8]) -> u8 {
    let mut n = 0u32;
    for &c in b
        .iter()
        .skip_while(|c| **c == b' ')
        .take_while(|c| c.is_ascii_digit())
    {
        n = n * 10 + u32::from(c - b'0');
        if n > 255 {
            return 0;
        }
    }
    n as u8
}

impl Tags {
    /// Nothing known.
    pub const NONE: Self = Self {
        title: Text::EMPTY,
        artist: Text::EMPTY,
        album: Text::EMPTY,
        cover: None,
        track: 0,
        genre: Text::EMPTY,
        gain: Gain::NONE,
    };
}

/// Unsynchronised bytes made plain: `data` copied to `out` (as long)
/// without the zero that follows each 0xFF; how many bytes came out.
/// `after_ff` carries the state from piece to piece (false at a
/// picture's start).
pub fn destuff(after_ff: &mut bool, data: &[u8], out: &mut [u8]) -> usize {
    let mut n = 0;
    for &b in data {
        if *after_ff && b == 0 {
            *after_ff = false;
            continue;
        }
        *after_ff = b == 0xFF;
        if let Some(o) = out.get_mut(n) {
            *o = b;
            n += 1;
        }
    }
    n
}

/// The most frames walked and buffer fills made for one file: a tag of
/// thousands of frames, or megabytes of unsynchronised bytes, is not a
/// song's tag.
const FRAMES: u32 = 512;
const FILLS: u32 = 2048;
const BUF: usize = 512;

/// The file as the walk reads it: buffered, bounded by the tag's end,
/// with a whole tag's or a frame's unsynchronisation undone as it goes.
struct Src<'a> {
    read: &'a mut dyn FnMut(u64, &mut [u8]) -> usize,
    /// The next byte's place in the file, and where reading stops.
    at: u64,
    end: u64,
    unsync: bool,
    ff: bool,
    buf: [u8; BUF],
    buf_at: u64,
    have: usize,
    fills: u32,
}

impl Src<'_> {
    fn raw(&mut self) -> Option<u8> {
        if self.at >= self.end {
            return None;
        }
        if self.at < self.buf_at || self.at >= self.buf_at + self.have as u64 {
            if self.fills >= FILLS {
                return None;
            }
            self.fills += 1;
            let want = (self.end - self.at).min(BUF as u64) as usize;
            let n = (self.read)(self.at, &mut self.buf[..want]).min(want);
            if n == 0 {
                return None;
            }
            (self.buf_at, self.have) = (self.at, n);
        }
        let b = self.buf[(self.at - self.buf_at) as usize];
        self.at += 1;
        Some(b)
    }

    fn byte(&mut self) -> Option<u8> {
        let mut b = self.raw()?;
        if self.unsync && self.ff && b == 0 {
            b = self.raw()?;
        }
        self.ff = b == 0xFF;
        Some(b)
    }

    fn take(&mut self, out: &mut [u8]) -> bool {
        for o in out {
            match self.byte() {
                Some(b) => *o = b,
                None => return false,
            }
        }
        true
    }

    /// `n` bytes passed by: free when they are plain, read through when
    /// they are unsynchronised (their count is of the plain bytes).
    fn skip(&mut self, n: u64) -> bool {
        if !self.unsync {
            self.ff = false;
            self.at = self.at.saturating_add(n);
            return self.at <= self.end;
        }
        for _ in 0..n {
            if self.byte().is_none() {
                return false;
            }
        }
        true
    }
}

/// A frame's body, counted: never more than the frame's own bytes.
struct Body<'s, 'a> {
    src: &'s mut Src<'a>,
    left: u64,
}

impl Body<'_, '_> {
    fn byte(&mut self) -> Option<u8> {
        if self.left == 0 {
            return None;
        }
        self.left -= 1;
        self.src.byte()
    }

    /// A 16-bit unit, big or little end first.
    fn unit(&mut self, big: bool) -> Option<u16> {
        let (a, b) = (self.byte()?, self.byte()?);
        Some(if big {
            u16::from_be_bytes([a, b])
        } else {
            u16::from_le_bytes([a, b])
        })
    }

    /// Words in encoding `enc` up to their end (a zero, or the frame's),
    /// as UTF-8; at most `most` letters are read.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn text(&mut self, enc: u8, most: usize) -> Text {
        let mut t = Text::EMPTY;
        match enc {
            // Latin-1: a byte is its letter
            0 => {
                for _ in 0..most {
                    match self.byte() {
                        Some(b) if b != 0 => {
                            t.push(char::from(b));
                        }
                        _ => break,
                    }
                }
            }
            // UTF-8: taken as it is as far as it is well formed
            3 => {
                let mut raw = [0u8; TEXT];
                let mut n = 0;
                for _ in 0..most {
                    match self.byte() {
                        Some(b) if b != 0 => {
                            if let Some(o) = raw.get_mut(n) {
                                *o = b;
                                n += 1;
                            }
                        }
                        _ => break,
                    }
                }
                let good = match core::str::from_utf8(&raw[..n]) {
                    Ok(s) => s,
                    Err(e) => core::str::from_utf8(&raw[..e.valid_up_to()]).unwrap_or(""),
                };
                for c in good.chars() {
                    t.push(c);
                }
            }
            // UTF-16: with its byte-order mark (1), or big end first (2)
            1 | 2 => {
                let mut big = enc == 2;
                let mut first = true;
                let mut high: Option<u16> = None;
                for _ in 0..most {
                    let Some(u) = self.unit(big) else { break };
                    if first && enc == 1 {
                        first = false;
                        if u == 0xFFFE {
                            big = !big;
                            continue;
                        }
                        if u == 0xFEFF {
                            continue;
                        }
                    }
                    if u == 0 {
                        break;
                    }
                    let c = match (high.take(), u) {
                        (Some(h), 0xDC00..=0xDFFF) => char::from_u32(
                            0x1_0000 + ((u32::from(h) - 0xD800) << 10) + (u32::from(u) - 0xDC00),
                        ),
                        (_, 0xD800..=0xDBFF) => {
                            high = Some(u);
                            continue;
                        }
                        (_, _) => char::from_u32(u32::from(u)),
                    };
                    t.push(c.unwrap_or('\u{FFFD}'));
                }
            }
            _ => {}
        }
        t.trimmed()
    }

    /// Words passed by to their end (a description nobody shows).
    fn pass_text(&mut self, enc: u8) {
        for _ in 0..1024 {
            let end = if matches!(enc, 1 | 2) {
                self.unit(true).is_none_or(|u| u == 0)
            } else {
                self.byte().is_none_or(|b| b == 0)
            };
            if end {
                break;
            }
        }
    }
}

/// Whether `id` can be a frame's name (capitals and digits).
fn named(id: &[u8]) -> bool {
    id.iter()
        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

fn syncsafe(b: &[u8]) -> u64 {
    b.iter().fold(0, |v, &x| (v << 7) | u64::from(x & 0x7F))
}

fn plain(b: &[u8]) -> u64 {
    b.iter().fold(0, |v, &x| (v << 8) | u64::from(x))
}

/// What the file of `size` bytes says of its song. `read(at, out)` fills
/// `out` with the file's bytes from `at` and says how many it gave (0: no
/// more, or the card failed); it is asked only for bytes inside the file.
#[inline(never)]
pub fn read(size: u64, read: &mut dyn FnMut(u64, &mut [u8]) -> usize) -> Tags {
    let mut tags = Tags::NONE;
    let mut src = Src {
        read,
        at: 0,
        end: size.min(10),
        unsync: false,
        ff: false,
        buf: [0; BUF],
        buf_at: 0,
        have: 0,
        fills: 0,
    };
    let mut head = [0u8; 10];
    if src.take(&mut head) && &head[..3] == b"ID3" && matches!(head[3], 2..=4) {
        v2(&mut src, &head, size, &mut tags);
    }
    v1(&mut src, size, &mut tags);
    tags
}

/// The ID3v2 tag walked, its header `head` already read.
#[inline(never)]
// a few hundred bytes a song, between card reads: built small (R901)
#[cfg_attr(target_os = "none", optimize(size))]
fn v2(src: &mut Src<'_>, head: &[u8; 10], size: u64, tags: &mut Tags) {
    let (ver, flags) = (head[3], head[5]);
    if head[6..10].iter().any(|b| b & 0x80 != 0) {
        return;
    }
    let end = (10 + syncsafe(&head[6..10])).min(size);
    src.end = end;
    // The whole tag unsynchronised: in 2.2 and 2.3 the frames' sizes count
    // the plain bytes; in 2.4 it only says every frame is.
    let whole = flags & 0x80 != 0;
    let counted_plain = whole && ver < 4;
    src.unsync = counted_plain;
    if ver >= 3 && flags & 0x40 != 0 {
        // the extended header, stepped over
        let mut four = [0u8; 4];
        if !src.take(&mut four) {
            return;
        }
        let more = if ver == 3 {
            plain(&four)
        } else {
            syncsafe(&four).saturating_sub(4)
        };
        if !src.skip(more) {
            return;
        }
    }
    let mut artist_of_album = Text::EMPTY;
    let mut front = false;
    for _ in 0..FRAMES {
        src.unsync = counted_plain;
        src.end = end;
        let mut h = [0u8; 10];
        let hn = if ver == 2 { 6 } else { 10 };
        if !src.take(&mut h[..hn]) {
            break;
        }
        let idn = if ver == 2 { 3 } else { 4 };
        let id = [h[0], h[1], h[2], if ver == 2 { b' ' } else { h[3] }];
        if !named(&h[..idn]) {
            // padding, or not a tag any more
            break;
        }
        let start = src.at;
        let mut len = match ver {
            2 => plain(&h[3..6]),
            3 => plain(&h[4..8]),
            _ => {
                let safe = syncsafe(&h[4..8]);
                let wide = plain(&h[4..8]);
                if h[4..8].iter().any(|b| b & 0x80 != 0) {
                    wide
                } else if safe != wide
                    && !follows(src, start + safe, end)
                    && follows(src, start + wide, end)
                {
                    // one well-known tagger wrote 2.4's sizes plain
                    wide
                } else {
                    safe
                }
            }
        };
        let f1 = if ver == 2 { 0 } else { h[9] };
        let (packed, own_unsync, extra) = match ver {
            3 => (f1 & 0xC0 != 0, false, u64::from(f1 & 0x20 != 0)),
            4 => (
                f1 & 0x0C != 0,
                f1 & 0x02 != 0 || whole,
                u64::from(f1 & 0x40 != 0) + 4 * u64::from(f1 & 0x01 != 0),
            ),
            _ => (false, false, 0),
        };
        if !counted_plain {
            if start.saturating_add(len) > end {
                break;
            }
            src.end = start + len;
        }
        src.unsync = counted_plain || own_unsync;
        src.ff = false;
        let mut body = Body {
            src: &mut *src,
            left: len,
        };
        let mut picture: Option<(u64, bool)> = None;
        if !packed && len > extra {
            for _ in 0..extra {
                body.byte();
            }
            match &id {
                b"TIT2" | b"TT2 " | b"TPE1" | b"TP1 " | b"TPE2" | b"TP2 " | b"TALB" | b"TAL " => {
                    let enc = body.byte().unwrap_or(0);
                    let t = body.text(enc, 256);
                    let slot = match &id {
                        b"TIT2" | b"TT2 " => &mut tags.title,
                        b"TPE1" | b"TP1 " => &mut tags.artist,
                        b"TPE2" | b"TP2 " => &mut artist_of_album,
                        _ => &mut tags.album,
                    };
                    if slot.is_empty() {
                        *slot = t;
                    }
                }
                // ReplayGain's user frame: its description, its value
                b"TXXX" | b"TXX " => {
                    let enc = body.byte().unwrap_or(0);
                    let key = body.text(enc, 40);
                    if key.get().len() > 10 && key.get()[..10].eq_ignore_ascii_case(b"REPLAYGAIN") {
                        let v = body.text(enc, 24);
                        tags.gain.take(key.get(), v.get());
                    }
                }
                b"TCON" | b"TCO " => {
                    let enc = body.byte().unwrap_or(0);
                    if tags.genre.is_empty() {
                        tags.genre = body.text(enc, 64);
                    }
                }
                b"TRCK" | b"TRK " => {
                    let enc = body.byte().unwrap_or(0);
                    tags.track = track_of(body.text(enc, 16).get());
                }
                b"APIC" | b"PIC " if !front => {
                    let enc = body.byte().unwrap_or(0);
                    if ver == 2 {
                        // the format's three letters
                        for _ in 0..3 {
                            body.byte();
                        }
                    } else {
                        body.pass_text(0);
                    }
                    let kind = body.byte().unwrap_or(0);
                    body.pass_text(enc);
                    if body.left >= 4 && (kind == 3 || tags.cover.is_none()) {
                        picture = Some((body.src.at, kind == 3));
                    }
                }
                _ => {}
            }
        }
        // The frame's end: by its count of plain bytes, or by its place.
        let left = body.left;
        if counted_plain {
            if !src.skip(left) {
                len = u64::MAX;
            }
        } else {
            src.at = start + len;
        }
        let stuffed = src.unsync;
        src.unsync = false;
        src.ff = false;
        if let Some((at, is_front)) = picture {
            let span = src.at.min(end).saturating_sub(at);
            let mut magic = [0u8; 4];
            let n = (src.read)(at, &mut magic).min(4);
            if let (Some(kind), Ok(len)) = (kind_of(&magic[..n]), u32::try_from(span)) {
                tags.cover = Some(Cover {
                    at,
                    len,
                    kind,
                    unsync: stuffed,
                });
                front = is_front;
            }
        }
        if len == u64::MAX {
            break;
        }
    }
    if tags.artist.is_empty() {
        tags.artist = artist_of_album;
    }
}

/// Whether a frame's head, the padding or the tag's end is at `at`.
fn follows(src: &mut Src<'_>, at: u64, end: u64) -> bool {
    if at == end {
        return true;
    }
    if at + 4 > end {
        return false;
    }
    let mut id = [0u8; 4];
    let n = (src.read)(at, &mut id).min(4);
    n == 4 && (named(&id) || id == [0; 4])
}

/// ID3v1's 128 bytes at the file's end, for what the newer tag left
/// unsaid: 30 Latin-1 letters each.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn v1(src: &mut Src<'_>, size: u64, tags: &mut Tags) {
    if size < 128
        || !(tags.title.is_empty()
            || tags.artist.is_empty()
            || tags.album.is_empty()
            || tags.genre.is_empty())
    {
        return;
    }
    let mut t = [0u8; 128];
    let n = (src.read)(size - 128, &mut t).min(128);
    if n < 128 || &t[..3] != b"TAG" {
        return;
    }
    // the genre's number in the last byte (255: none), as "(n)"
    if tags.genre.is_empty() && t[127] != 255 {
        let g = t[127];
        tags.genre.push('(');
        if g >= 100 {
            tags.genre.push(char::from(b'0' + g / 100));
        }
        if g >= 10 {
            tags.genre.push(char::from(b'0' + g / 10 % 10));
        }
        tags.genre.push(char::from(b'0' + g % 10));
        tags.genre.push(')');
    }
    for (slot, from) in [
        (&mut tags.title, &t[3..33]),
        (&mut tags.artist, &t[33..63]),
        (&mut tags.album, &t[63..93]),
    ] {
        if slot.is_empty() {
            let mut w = Text::EMPTY;
            for &b in from.iter().take_while(|b| **b != 0) {
                w.push(char::from(b));
            }
            *slot = w.trimmed();
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec;
    use std::vec::Vec;

    fn of(file: &[u8]) -> Tags {
        let mut asked_outside = false;
        let t = read(file.len() as u64, &mut |at, out| {
            let at = at as usize;
            if at + out.len() > file.len() {
                asked_outside = true;
            }
            let n = out.len().min(file.len().saturating_sub(at));
            out[..n].copy_from_slice(&file[at..at + n]);
            n
        });
        assert!(!asked_outside, "a read was asked for outside the file");
        t
    }

    fn safe4(n: usize) -> [u8; 4] {
        [
            (n >> 21) as u8 & 0x7F,
            (n >> 14) as u8 & 0x7F,
            (n >> 7) as u8 & 0x7F,
            n as u8 & 0x7F,
        ]
    }

    /// A tag of version `ver` holding `frames` (their bytes whole).
    fn tag(ver: u8, flags: u8, frames: &[Vec<u8>]) -> Vec<u8> {
        let body: Vec<u8> = frames.concat();
        let mut t = vec![b'I', b'D', b'3', ver, 0, flags];
        t.extend(safe4(body.len()));
        t.extend(body);
        t
    }

    fn frame(ver: u8, id: &[u8], flags: [u8; 2], body: &[u8]) -> Vec<u8> {
        let mut f = id.to_vec();
        match ver {
            2 => f.extend(&(body.len() as u32).to_be_bytes()[1..]),
            3 => f.extend((body.len() as u32).to_be_bytes()),
            _ => f.extend(safe4(body.len())),
        }
        if ver != 2 {
            f.extend(flags);
        }
        f.extend(body);
        f
    }

    fn jpeg(n: usize) -> Vec<u8> {
        let mut p = vec![0xFF, 0xD8, 0xFF, 0xE0];
        p.extend((0..n - 4).map(|k| (k * 7) as u8));
        p
    }

    fn apic(kind: u8, pic: &[u8]) -> Vec<u8> {
        let mut b = vec![0];
        b.extend(b"image/jpeg\0");
        b.push(kind);
        b.extend(b"front\0");
        b.extend(pic);
        b
    }

    fn words(t: &Text) -> &str {
        core::str::from_utf8(t.get()).unwrap()
    }

    #[test]
    fn a_23_tag_gives_its_words_and_its_cover_with_words_after_the_picture() {
        // As Windows Media Player writes them: the album first, the
        // picture in the middle, the artist after it.
        let pic = jpeg(6416);
        let mut file = tag(
            3,
            0,
            &[
                frame(3, b"TALB", [0; 2], b"\0Violator"),
                frame(3, b"TPE2", [0; 2], b"\0Various"),
                frame(3, b"TIT2", [0; 2], b"\0Enjoy the Silence\0"),
                frame(3, b"PRIV", [0; 2], &[7; 138]),
                frame(3, b"APIC", [0; 2], &apic(3, &pic)),
                frame(3, b"TPE1", [0; 2], b"\0Depeche Mode"),
            ],
        );
        file.extend([0xFF, 0xFB, 0x90, 0x00]);
        let t = of(&file);
        assert_eq!(words(&t.title), "Enjoy the Silence");
        assert_eq!(
            words(&t.artist),
            "Depeche Mode",
            "the song's artist before the album's"
        );
        assert_eq!(words(&t.album), "Violator");
        let c = t.cover.unwrap();
        assert_eq!((c.len, c.kind, c.unsync), (6416, Kind::Jpeg, false));
        assert_eq!(&file[c.at as usize..][..6416], &pic[..]);
    }

    #[test]
    fn every_text_encoding_reads_as_utf8() {
        let utf16 = |s: &str, big: bool, bom: bool| {
            let mut b = Vec::new();
            if bom {
                b.extend(if big { [0xFE, 0xFF] } else { [0xFF, 0xFE] });
            }
            for u in s.encode_utf16() {
                b.extend(if big {
                    u.to_be_bytes()
                } else {
                    u.to_le_bytes()
                });
            }
            b
        };
        let name = "Bj\u{f6}rk \u{65e5}\u{672c} \u{1F3B5}";
        let mut le = vec![1];
        le.extend(utf16(name, false, true));
        let mut be = vec![2];
        be.extend(utf16(name, true, false));
        let mut u8s = vec![3];
        u8s.extend(name.as_bytes());
        let t = of(&tag(
            4,
            0,
            &[
                frame(4, b"TIT2", [0; 2], &le),
                frame(4, b"TPE1", [0; 2], &be),
                frame(4, b"TALB", [0; 2], &u8s),
            ],
        ));
        assert_eq!(
            (words(&t.title), words(&t.artist), words(&t.album)),
            (name, name, name)
        );
        // Latin-1's high letters, and words longer than are kept cut at a
        // letter's end.
        let mut long = vec![0];
        long.extend([0xE9; 200]);
        let t = of(&tag(3, 0, &[frame(3, b"TIT2", [0; 2], &long)]));
        assert_eq!(words(&t.title), "\u{e9}".repeat(TEXT / 2));
        // UTF-8 that breaks off mid-letter is kept as far as it is good.
        let t = of(&tag(4, 0, &[frame(4, b"TIT2", [0; 2], b"\x03ab\xE6\x97")]));
        assert_eq!(words(&t.title), "ab");
    }

    #[test]
    fn a_24_tags_sizes_are_read_as_written_right_or_wrong() {
        let pic = jpeg(70_000);
        // right: syncsafe, with a data-length word before the body
        let mut body = (70_000u32 + 20).to_be_bytes().to_vec();
        body.extend(apic(3, &pic));
        let right = tag(
            4,
            0,
            &[
                frame(4, b"APIC", [0, 1], &body),
                frame(4, b"TIT2", [0; 2], b"\x03After"),
            ],
        );
        let t = of(&right);
        let c = t.cover.unwrap();
        assert_eq!(&right[c.at as usize..][..c.len as usize], &pic[..]);
        assert_eq!(words(&t.title), "After");
        // wrong: the size written plain, as one well-known tagger did
        let a = apic(3, &pic);
        let mut f = b"APIC".to_vec();
        f.extend((a.len() as u32).to_be_bytes());
        f.extend([0, 0]);
        f.extend(&a);
        let wrong = tag(4, 0, &[f, frame(4, b"TIT2", [0; 2], b"\x03After")]);
        let t = of(&wrong);
        let c = t.cover.unwrap();
        assert_eq!(&wrong[c.at as usize..][..c.len as usize], &pic[..]);
        assert_eq!(words(&t.title), "After");
    }

    #[test]
    fn a_22_tag_and_the_front_cover_among_several() {
        let (back, front) = (jpeg(900), jpeg(1200));
        let pic = |kind: u8, p: &[u8]| {
            let mut b = vec![0];
            b.extend(b"JPG");
            b.push(kind);
            b.push(0);
            b.extend(p);
            b
        };
        let file = tag(
            2,
            0,
            &[
                frame(2, b"TT2", [0; 2], b"\0Song"),
                frame(2, b"PIC", [0; 2], &pic(4, &back)),
                frame(2, b"PIC", [0; 2], &pic(3, &front)),
                frame(2, b"TAL", [0; 2], b"\0Album"),
            ],
        );
        let t = of(&file);
        assert_eq!((words(&t.title), words(&t.album)), ("Song", "Album"));
        let c = t.cover.unwrap();
        assert_eq!(&file[c.at as usize..][..c.len as usize], &front[..]);
        // A PNG is told by its bytes; a picture that is neither is none.
        let mut png = vec![0x89, b'P', b'N', b'G'];
        png.extend([1; 60]);
        let t = of(&tag(3, 0, &[frame(3, b"APIC", [0; 2], &apic(3, &png))]));
        assert_eq!(t.cover.unwrap().kind, Kind::Png);
        let t = of(&tag(
            3,
            0,
            &[frame(3, b"APIC", [0; 2], &apic(3, &[b'G'; 64]))],
        ));
        assert!(t.cover.is_none());
    }

    #[test]
    fn unsynchronised_tags_and_frames_are_read_through() {
        let stuff = |b: &[u8]| {
            let mut o = Vec::new();
            for (k, &x) in b.iter().enumerate() {
                o.push(x);
                if x == 0xFF && b.get(k + 1).is_none_or(|n| *n >= 0xE0 || *n == 0) {
                    o.push(0);
                }
            }
            o
        };
        let mut pic = jpeg(3000);
        pic.extend([0xFF, 0xE1, 0xFF, 0x00, 0xFF, 0xFF, 0x12]);
        // 2.3: the whole tag, the frames' sizes counting the plain bytes
        let frames = [
            frame(3, b"APIC", [0; 2], &apic(3, &pic)),
            frame(3, b"TIT2", [0; 2], b"\0After the picture"),
        ]
        .concat();
        let file = tag(3, 0x80, &[stuff(&frames)]);
        let t = of(&file);
        assert_eq!(words(&t.title), "After the picture");
        let c = t.cover.unwrap();
        assert!(c.unsync);
        let mut out = vec![0u8; pic.len() + 8];
        // fed in two pieces, the cut right after an 0xFF
        let lying = &file[c.at as usize..][..c.len as usize];
        let cut = lying.iter().position(|b| *b == 0xFF).unwrap() + 1;
        let mut ff = false;
        let n = destuff(&mut ff, &lying[..cut], &mut out);
        let n = n + destuff(&mut ff, &lying[cut..], &mut out[n..]);
        assert_eq!(&out[..n], &pic[..]);
        // 2.4: one frame's own flag, its size the bytes as they lie
        let file = tag(
            4,
            0,
            &[
                frame(4, b"APIC", [0, 2], &stuff(&apic(3, &pic))),
                frame(4, b"TALB", [0; 2], b"\x03Album"),
            ],
        );
        let t = of(&file);
        assert_eq!(words(&t.album), "Album");
        let c = t.cover.unwrap();
        let mut ff = false;
        let n = destuff(&mut ff, &file[c.at as usize..][..c.len as usize], &mut out);
        assert_eq!((c.unsync, &out[..n]), (true, &pic[..]));
    }

    /// R763: ReplayGain from ID3's TXXX frames; the gain made Q12, kept
    /// under the peak, and Opus's R128 made ReplayGain's reference.
    #[test]
    fn replaygain_is_read_and_made_a_gain() {
        let t = of(&tag(
            4,
            0,
            &[
                frame(4, b"TXXX", [0; 2], b"\x03REPLAYGAIN_TRACK_GAIN\0-6.54 dB"),
                frame(4, b"TXXX", [0; 2], b"\x03replaygain_track_peak\x000.988547"),
                frame(4, b"TXXX", [0; 2], b"\x03REPLAYGAIN_ALBUM_GAIN\0+2.10 dB"),
                frame(4, b"TXXX", [0; 2], b"\x03OTHER\0x"),
            ],
        ));
        assert_eq!(t.gain.track, -654);
        assert_eq!(t.gain.track_peak, 988);
        assert_eq!(t.gain.album, 210);
        // -6.54 dB is x0.4710: Q12 1929
        let q = t.gain.q12(false);
        assert!((1920..=1940).contains(&q), "{q}");
        // +2.10 dB would be x1.274, but the track's peak .988 caps it at
        // x1.012 (album peak unknown: the album's own gain stands)
        let q = t.gain.q12(true);
        assert!((5180..=5260).contains(&q), "{q}");
        let mut g = Gain::NONE;
        g.track = 300;
        g.track_peak = 900;
        assert_eq!(g.q12(false), 4096 * 1000 / 900, "kept under the peak");
        assert_eq!(Gain::NONE.q12(false), 4096);
        let mut g = Gain::NONE;
        assert!(g.take(b"R128_TRACK_GAIN", b"-1536"));
        assert_eq!(g.track, -100, "-6 dB at -23 LUFS is -1 dB at -18");
        assert!(!g.take(b"TITLE", b"x"));
        // 2^x in Q12 within 0.1% across its range
        for m in (-3000..=3000).step_by(37) {
            let want = 4096.0 * 2f64.powf(f64::from(m) / 1000.0);
            let got = f64::from(pow2_q12(m));
            assert!((got - want).abs() / want < 0.002, "{m}: {got} vs {want}");
        }
    }

    /// R763: the genre from TCON as written, else the old tag's number as
    /// "(n)"; 255 there is none.
    #[test]
    fn the_genre_is_read_as_the_file_says_it() {
        let t = of(&tag(3, 0, &[frame(3, b"TCON", [0; 2], b"\0Synthpop")]));
        assert_eq!(words(&t.genre), "Synthpop");
        let t = of(&tag(4, 0, &[frame(4, b"TCON", [0; 2], b"\x03(17)")]));
        assert_eq!(words(&t.genre), "(17)");
        let mut file = vec![0x55; 300];
        let mut old = b"TAG".to_vec();
        old.resize(127, 0);
        old.push(131);
        file.extend(&old);
        assert_eq!(words(&of(&file).genre), "(131)");
        *file.last_mut().unwrap() = 255;
        assert_eq!(words(&of(&file).genre), "");
    }

    #[test]
    fn the_old_tag_at_the_end_fills_what_is_missing() {
        let mut file = tag(3, 0, &[frame(3, b"TIT2", [0; 2], b"\0New title")]);
        file.extend([0x55; 400]);
        let mut old = b"TAG".to_vec();
        for w in [&b"Old title"[..], b"Old artist", b"Old album\xE9  "] {
            let mut f = [0u8; 30];
            f[..w.len()].copy_from_slice(w);
            old.extend(f);
        }
        old.resize(128, 0);
        file.extend(old);
        let t = of(&file);
        assert_eq!(
            (words(&t.title), words(&t.artist), words(&t.album)),
            ("New title", "Old artist", "Old album\u{e9}")
        );
        // No tag at all: nothing, and nothing asked outside the file.
        let t = of(&[0xFF, 0xFB, 0x90, 0x00, 1, 2, 3]);
        assert!(t.title.is_empty() && t.cover.is_none());
        assert!(of(&[]).title.is_empty());
    }

    #[test]
    fn hostile_tags_end_the_walk_and_never_read_outside_the_file() {
        // A picture said to be longer than the tag, then than the file.
        let mut f = b"APIC".to_vec();
        f.extend(0x7FFF_FFFFu32.to_be_bytes());
        f.extend([0, 0]);
        f.extend(apic(3, &jpeg(64)));
        assert!(of(&tag(3, 0, &[f.clone()])).cover.is_none());
        let mut cut = tag(3, 0, &[frame(3, b"TIT2", [0; 2], b"\0Kept"), f]);
        cut.truncate(cut.len() - 30);
        let t = of(&cut);
        assert_eq!(words(&t.title), "Kept");
        // A tag said to be 256 MB in a file of 40 bytes.
        let mut big = b"ID3\x03\x00\x00\x7F\x7F\x7F\x7F".to_vec();
        big.extend(frame(3, b"TALB", [0; 2], b"\0Still read"));
        big.extend([0; 9]);
        assert_eq!(words(&of(&big).album), "Still read");
        // Thousands of empty frames: the walk is bounded.
        let many: Vec<Vec<u8>> = (0..5000).map(|_| frame(3, b"TXXX", [0; 2], b"")).collect();
        let mut file = tag(3, 0, &many);
        file.extend(frame(3, b"TIT2", [0; 2], b"\0Never reached"));
        assert!(of(&file).title.is_empty());
        // Every cut of a good file, and every byte of it set to 0xFF.
        let good = tag(
            4,
            0x80,
            &[
                frame(
                    4,
                    b"TIT2",
                    [0, 3],
                    b"\x00\x00\x00\x05\x01\xFF\x00\xFEa\0b\0",
                ),
                frame(4, b"APIC", [0; 2], &apic(3, &jpeg(300))),
            ],
        );
        for n in 0..good.len() {
            let _ = of(&good[..n]);
            let mut bad = good.clone();
            bad[n] = 0xFF;
            let _ = of(&bad);
        }
    }

    /// The songs read (`RP_SONGS=<folder>`, run by hand: `cargo test -p
    /// rp-mp3 own_songs -- --ignored --nocapture`). Their words stay the
    /// user's: only lengths and the cover's facts are printed.
    #[test]
    #[ignore = "needs RP_SONGS, a folder of songs"]
    fn own_songs_read() {
        let dir = std::env::var("RP_SONGS").expect("RP_SONGS");
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if !p.extension().is_some_and(|x| x.eq_ignore_ascii_case("mp3")) {
                continue;
            }
            let file = std::fs::read(&p).unwrap();
            let t = of(&file);
            let lens = (
                t.title.get().len(),
                t.artist.get().len(),
                t.album.get().len(),
            );
            std::println!(
                "a song of {} bytes: title, artist, album of {lens:?} bytes",
                file.len()
            );
            match t.cover {
                Some(c) => {
                    let lying = &file[c.at as usize..][..c.len as usize];
                    assert_eq!(kind_of(lying), Some(c.kind));
                    let ends = lying.ends_with(&[0xFF, 0xD9]);
                    std::println!("  cover: {c:?}, ends as a JPEG ends: {ends}");
                }
                None => std::println!("  no cover in the file"),
            }
        }
    }
}
