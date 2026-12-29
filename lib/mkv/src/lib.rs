//! Matroska and WebM, the files of `.mkv` and `.webm` films.
//!
//! Written from the published format, RFC 9559 (Matroska) and RFC 8794
//! (EBML, the boxes it is made of).
//!
//! **What others do.** FFmpeg and VLC read the whole index into memory (two
//! hours can have ten thousand places), unpack a laced block into a list of
//! frames, and without an index read the file from its start. **Here**
//! nothing is kept: the index is searched by halving where it lies in the
//! file, a dozen small reads whatever its length; a laced block's frames are
//! told one at a time, their sizes read again as they come; without an index
//! a time is found by halving the file itself. A frame's bytes are told by
//! where they lie, for the caller to read straight to where it wants them.
//!
//! **Damage.** Every size is held against the box it lies in and the file. A
//! block that makes no sense costs its cluster at most; the walk goes on at
//! the next cluster there is. A file cut short, or never finished by its
//! recorder, plays to its last whole block.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]
#![cfg_attr(target_os = "none", feature(optimize_attribute))]

mod seek;

/// The file.
pub trait Source {
    /// Fills `out` from byte `at`; false if it could not, all of it.
    fn read(&mut self, at: u64, out: &mut [u8]) -> bool;
    /// Its length in bytes.
    fn size(&self) -> u64;
}

impl Source for &[u8] {
    fn read(&mut self, at: u64, out: &mut [u8]) -> bool {
        let part = usize::try_from(at)
            .ok()
            .and_then(|at| self.get(at..)?.get(..out.len()));
        part.map(|p| out.copy_from_slice(p)).is_some()
    }
    fn size(&self) -> u64 {
        self.len() as u64
    }
}

/// Why a file can't be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// It is no Matroska.
    Kind,
    /// Its bytes could not be read.
    Read,
    /// Its structure makes no sense.
    Broken,
    /// Its pictures and sound are all copy-protected.
    Locked,
}

const EBML: u32 = 0x1A45_DFA3;
const DOC_TYPE: u32 = 0x4282;
const SEGMENT: u32 = 0x1853_8067;
const SEEK_HEAD: u32 = 0x114D_9B74;
const INFO: u32 = 0x1549_A966;
const TRACKS: u32 = 0x1654_AE6B;
const CLUSTER: u32 = 0x1F43_B675;
const CUES: u32 = 0x1C53_BB6B;
const TIMESTAMP: u32 = 0xE7;
const SIMPLE: u32 = 0xA3;
const GROUP: u32 = 0xA0;
/// Boxes looked at in any one place: a real header has a dozen or two.
const PARTS: usize = 512;
/// The most bytes read for a box's own numbers: its name and size, and a
/// block's track, time, flags and count.
const PEEK: usize = 24;
/// Bytes looked through for the next cluster after damage.
const LOST: u64 = 4 << 20;
/// A film that starts later than this (us) is a piece of a broadcast.
const LATE: i64 = 1_000_000;
/// Steps with no frame in them before a film counts as over: more than
/// [`LOST`] takes.
const IDLE: u32 = 20_000;
/// The most bytes one size in runs of 255 may take: a frame of a megabyte.
const RUN: u64 = 4096;

/// What a track is coded as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Coding {
    /// MPEG-1 pictures.
    Mpeg1,
    /// MPEG-2 pictures.
    Mpeg2,
    /// MPEG-4 Part 2 (`Xvid`, `DivX`).
    Mpeg4,
    /// Microsoft's MPEG-4, version 3 (`DivX` 3).
    Microsoft3,
    /// Pictures named by four letters, as an AVI's.
    Letters([u8; 4]),
    /// H.264.
    Avc,
    /// H.265.
    Hevc,
    /// VP8.
    Vp8,
    /// VP9.
    Vp9,
    /// AV1.
    Av1,
    /// Theora.
    Theora,
    /// MPEG audio Layer III.
    Mp3,
    /// MPEG audio Layer I or II.
    Mp2,
    /// AAC.
    Aac,
    /// AC-3.
    Ac3,
    /// Enhanced AC-3.
    Eac3,
    /// DTS.
    Dts,
    /// Dolby `TrueHD`.
    TrueHd,
    /// Vorbis.
    Vorbis,
    /// Opus.
    Opus,
    /// FLAC.
    Flac,
    /// Apple Lossless.
    Alac,
    /// Whole samples, the low byte first.
    Pcm,
    /// Whole samples, the high byte first.
    PcmBig,
    /// Samples as floating-point numbers.
    PcmFloat,
    /// Sound numbered as WAV files number it ([`Sound::wave`]).
    Wave(u16),
    /// Something else ([`Name`] says what).
    Other,
}

/// A coding's name as the file has it (`V_MPEG4/ISO/ASP`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Name([u8; 32], u8);

impl Name {
    /// Its letters, the first 32.
    #[must_use]
    #[cfg_attr(target_os = "none", instruction_set(arm::t32))]
    pub fn bytes(&self) -> &[u8] {
        &self.0[..usize::from(self.1).min(32)]
    }

    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn coding(&self) -> Coding {
        const NAMES: [(&[u8], Coding); 25] = [
            (b"V_MPEG1", Coding::Mpeg1),
            (b"V_MPEG2", Coding::Mpeg2),
            (b"V_MPEG4/ISO/AVC", Coding::Avc),
            (b"V_MPEG4/ISO/", Coding::Mpeg4),
            (b"V_MPEG4/MS/V3", Coding::Microsoft3),
            (b"V_MPEGH/ISO/HEVC", Coding::Hevc),
            (b"V_VP8", Coding::Vp8),
            (b"V_VP9", Coding::Vp9),
            (b"V_AV1", Coding::Av1),
            (b"V_THEORA", Coding::Theora),
            (b"A_MPEG/L3", Coding::Mp3),
            (b"A_MPEG/L", Coding::Mp2),
            (b"A_AAC", Coding::Aac),
            (b"A_AC3", Coding::Ac3),
            (b"A_EAC3", Coding::Eac3),
            (b"A_DTS", Coding::Dts),
            (b"A_TRUEHD", Coding::TrueHd),
            (b"A_VORBIS", Coding::Vorbis),
            (b"A_OPUS", Coding::Opus),
            (b"A_FLAC", Coding::Flac),
            (b"A_ALAC", Coding::Alac),
            (b"A_PCM/INT/LIT", Coding::Pcm),
            (b"A_PCM/INT/BIG", Coding::PcmBig),
            (b"A_PCM/FLOAT", Coding::PcmFloat),
            (b"A_MS/ACM", Coding::Wave(0)),
        ];
        let known = NAMES.iter().find(|(n, _)| self.bytes().starts_with(n));
        known.map_or(Coding::Other, |(_, c)| *c)
    }
}

/// A decoder's own description, where it lies in the file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Setup {
    /// Its first byte.
    pub at: u64,
    /// Its bytes; 0: none.
    pub len: u32,
}

impl Setup {
    /// Reads its start, as much as `out` holds; how many bytes there are.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn read(&self, file: &mut dyn Source, out: &mut [u8]) -> usize {
        let n = out.len().min(self.len as usize);
        if file.read(self.at, &mut out[..n]) {
            n
        } else {
            0
        }
    }
}

/// Bytes every frame of a track begins with, left out of the file to make it
/// smaller. They come before a frame's own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Lead([u8; 16], u8);

impl Lead {
    /// The bytes.
    #[must_use]
    #[cfg_attr(target_os = "none", instruction_set(arm::t32))]
    pub fn bytes(&self) -> &[u8] {
        &self.0[..usize::from(self.1).min(16)]
    }
}

/// How a track's frames are kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kept {
    /// As they are, [`Lead`] aside.
    Plain,
    /// Packed smaller, by zlib or another: no film's pictures are.
    Packed,
    /// Scrambled.
    Locked,
}

/// The film's pictures.
#[derive(Clone, Copy, Debug)]
pub struct Pictures {
    /// Their track.
    pub number: u64,
    /// Their coding.
    pub coding: Coding,
    /// Its name.
    pub name: Name,
    /// The decoder's own description.
    pub setup: Setup,
    /// What each frame begins with.
    pub lead: Lead,
    /// How they are kept.
    pub kept: Kept,
    /// Their width.
    pub width: u32,
    /// Their height.
    pub height: u32,
    /// How long one stays, in nanoseconds; 0: not said.
    pub each: u64,
}

/// What a WAV file would say of a sound.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Wave {
    /// Bytes a second.
    pub speed: u32,
    /// Bytes the decoder takes at a time.
    pub block: u16,
}

/// The film's sound.
#[derive(Clone, Copy, Debug)]
pub struct Sound {
    /// Its track.
    pub number: u64,
    /// Its coding.
    pub coding: Coding,
    /// Its name.
    pub name: Name,
    /// The decoder's own description.
    pub setup: Setup,
    /// What each frame begins with.
    pub lead: Lead,
    /// How it is kept.
    pub kept: Kept,
    /// Samples a second, before any doubling the decoder does.
    pub rate: u32,
    /// Channels.
    pub channels: u16,
    /// Bits a sample; 0: not said.
    pub bits: u16,
    /// How long one frame lasts, in nanoseconds; 0: not said.
    pub each: u64,
    /// For [`Coding::Wave`].
    pub wave: Wave,
}

impl Sound {
    /// What an AAC decoder needs to know, made from the name and the rate:
    /// for a file with no [`Self::setup`], as old ones have none.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn aac(&self) -> Option<[u8; 2]> {
        const RATES: [u32; 13] = [
            96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025,
            8_000, 7_350,
        ];
        let name = self.name.bytes();
        let has = |part: &[u8]| name.windows(part.len()).any(|w| w == part);
        let profile = match () {
            () if self.coding != Coding::Aac => return None,
            () if has(b"/MAIN") => 1,
            () if has(b"/SSR") => 3,
            () if has(b"/LTP") => 4,
            () => 2u16,
        };
        let rate = RATES.iter().position(|&r| r == self.rate)? as u16;
        let channels = (1..=7).contains(&self.channels).then_some(self.channels)?;
        Some((profile << 11 | rate << 7 | channels << 3).to_be_bytes())
    }
}

/// A film's file, opened.
#[derive(Clone, Copy, Debug)]
pub struct Mkv {
    /// What the places in the file count from.
    base: u64,
    /// The first cluster.
    first: u64,
    /// Nanoseconds a tick.
    scale: u64,
    /// The first frame's time (us), taken off every one: a recording of a
    /// broadcast may start hours in.
    early: i64,
    /// Its length in microseconds, as the file says, else by its last
    /// frames; 0: neither.
    pub length: i64,
    /// Its pictures.
    pub pictures: Option<Pictures>,
    /// Its sound.
    pub sound: Option<Sound>,
    /// The index: its first byte and its end.
    cues: Option<(u64, u64)>,
}

/// Reads up to `out.len()` bytes, fewer only at the file's end; how many.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
#[inline(never)]
fn peek(file: &mut dyn Source, at: u64, out: &mut [u8]) -> Option<usize> {
    let left = file.size().checked_sub(at)?;
    let n = left.min(out.len() as u64) as usize;
    (n > 0 && file.read(at, &mut out[..n])).then_some(n)
}

/// A number of a variable length at the start of `b`: its value and its
/// bytes, the length's mark taken off. [`u64::MAX`]: all its bits set, "not
/// known".
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
#[inline(never)]
fn vint(b: &[u8]) -> Option<(u64, usize)> {
    let long = b.first()?.leading_zeros() as usize + 1;
    let v = be(b.get(..long).filter(|_| long <= 8)?) & ((1 << (7 * long)) - 1);
    let unknown = v == (1 << (7 * long)) - 1;
    Some((if unknown { u64::MAX } else { v }, long))
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
#[inline(never)]
fn be(b: &[u8]) -> u64 {
    b.iter().fold(0, |n, &b| n << 8 | u64::from(b))
}

/// A box: its name, where its insides start, and their size (None: not
/// known, it goes on till something that can't be in it).
#[derive(Clone, Copy, Debug)]
struct Part {
    id: u32,
    body: u64,
    size: Option<u64>,
}

impl Part {
    /// The box whose first bytes, at `at`, are `b`.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    #[inline(never)]
    fn parse(b: &[u8], at: u64) -> Option<Self> {
        let long = b.first()?.leading_zeros() as usize + 1;
        let id = be(b.get(..long).filter(|_| long <= 4)?) as u32;
        let (size, more) = vint(&b[long..])?;
        Some(Self {
            id,
            body: at + (long + more) as u64,
            size: (size != u64::MAX).then_some(size),
        })
    }

    /// Where it ends, if that is inside `end`.
    #[inline(never)]
    #[cfg_attr(target_os = "none", instruction_set(arm::t32))]
    fn end(&self, end: u64) -> Option<u64> {
        self.body.checked_add(self.size?).filter(|&e| e <= end)
    }
}

/// The boxes inside another, one after the other.
struct Parts {
    at: u64,
    end: u64,
    left: usize,
}

impl Parts {
    #[cfg_attr(target_os = "none", instruction_set(arm::t32))]
    const fn of(at: u64, end: u64) -> Self {
        Self {
            at,
            end,
            left: PARTS,
        }
    }

    /// The next: its name, first byte and size. None at the end, and at one
    /// that makes no sense.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    #[inline(never)]
    fn next(&mut self, file: &mut dyn Source) -> Option<(u32, u64, u64)> {
        if self.at >= self.end || self.left == 0 {
            return None;
        }
        let mut b = [0; 12];
        let n = peek(file, self.at, &mut b)?;
        let p = Part::parse(&b[..n], self.at)?;
        self.at = p.end(self.end)?;
        self.left -= 1;
        Some((p.id, p.body, p.size?))
    }
}

/// The whole number a box of `size` bytes holds.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
#[inline(never)]
fn number(file: &mut dyn Source, at: u64, size: u64) -> Option<u64> {
    let mut b = [0; 8];
    let n = usize::try_from(size).ok().filter(|&n| n <= 8)?;
    (n == 0 || file.read(at, &mut b[..n])).then(|| be(&b[..n]))
}

/// The floating-point number a box holds, as the eight-byte kind's bits
/// ([`times`] reads them); 0 for none.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
#[inline(never)]
fn float(file: &mut dyn Source, at: u64, size: u64) -> u64 {
    match (number(file, at, size), size) {
        // The short kind: its sign, power and part moved to the long's places.
        (Some(n), 4) => {
            let up = match n >> 23 & 0xFF {
                0 => return 0,
                0xFF => 0x7FF,
                up => up + 1023 - 127,
            };
            n >> 31 << 63 | up << 52 | (n & 0x7F_FFFF) << 29
        }
        (Some(n), 8) => n,
        _ => 0,
    }
}

/// A floating-point number's bits times `by`, whole: 0 for one below 0 or
/// none at all, the most there is for a wild one. In integers, as the PXA270
/// has no floating-point unit.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
#[inline(never)]
fn times(bits: u64, by: u64) -> u64 {
    let (up, part) = ((bits >> 52) as u32, bits & ((1 << 52) - 1));
    if up == 0 || up > 0x7FF || (up == 0x7FF && part != 0) {
        return 0;
    }
    let n = u128::from(part | 1 << 52) * u128::from(by);
    // (0.12 is kept a hair below itself: times 1000 it is 120, not 119)
    let n = n + (n >> 52);
    let n = if up < 1075 {
        n >> (1075 - up).min(127)
    } else if n.leading_zeros() > up - 1075 {
        n << (up - 1075)
    } else {
        n.min(1) * u128::MAX
    };
    u64::try_from(n).unwrap_or(u64::MAX)
}

/// A track as the header describes it.
struct Entry {
    number: u64,
    kind: u64,
    enabled: bool,
    default: bool,
    each: u64,
    name: Name,
    setup: Setup,
    lead: Lead,
    kept: Kept,
    size: (u32, u32),
    rate: u32,
    channels: u16,
    bits: u16,
}

impl Mkv {
    /// Whether a file that starts with `head` is one.
    #[must_use]
    #[cfg_attr(target_os = "none", instruction_set(arm::t32))]
    pub fn is(head: &[u8]) -> bool {
        head.starts_with(&EBML.to_be_bytes())
    }

    /// A file not read yet.
    pub const NONE: Self = Self {
        base: 0,
        first: 0,
        scale: 1_000_000,
        early: 0,
        length: 0,
        pictures: None,
        sound: None,
        cues: None,
    };

    /// Reads what `file` says of itself. Of several sounds, and of several
    /// pictures, the one taken is one `plays` says yes to, and among those
    /// the one the file prefers, else its first.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn open(file: &mut dyn Source, plays: &dyn Fn(Coding) -> bool) -> Result<Self, Error> {
        let size = file.size();
        let mut b = [0; 12];
        let n = peek(file, 0, &mut b).ok_or(Error::Read)?;
        let head = Part::parse(&b[..n], 0).filter(|p| p.id == EBML);
        let end = head.and_then(|p| p.end(size)).ok_or(Error::Kind)?;
        let mut parts = Parts::of(head.map_or(0, |p| p.body), end);
        while let Some((id, at, n)) = parts.next(file) {
            if id == DOC_TYPE {
                let mut kind = [0; 8];
                let n = n.min(8) as usize;
                if !file.read(at, &mut kind[..n]) || !matches!(&kind, b"matroska" | b"webm\0\0\0\0")
                {
                    return Err(Error::Kind);
                }
            }
        }
        let mut mkv = Self::NONE;
        let (mut at, mut seen) = (end, [None; 4]);
        let (mut best, mut locked) = ([0; 2], false);
        for _ in 0..PARTS {
            // (a file with no picture in it yet, or damaged in its header:
            // a walk looks for a cluster from there)
            mkv.first = at;
            let Some(n) = peek(file, at, &mut b) else {
                break;
            };
            let Some(p) = Part::parse(&b[..n], at).filter(|p| p.id != CLUSTER) else {
                break;
            };
            if p.id == SEGMENT {
                (mkv.base, at) = (p.body, p.body);
                continue;
            }
            let Some(end) = p.end(size) else {
                break;
            };
            mkv.header(file, p, end, &mut seen, plays, &mut best, &mut locked);
            at = end;
        }
        // What the header's list of places names and wasn't met before the
        // first cluster: usually the index, sometimes a second such list.
        for k in 0..4 {
            if let Some(at) = seen[k]
                && let Some(n) = peek(file, at, &mut b)
                && let Some(p) = Part::parse(&b[..n], at)
                && let Some(end) = p.end(size)
            {
                mkv.header(file, p, end, &mut seen, plays, &mut best, &mut locked);
            }
        }
        if mkv.base == 0 {
            return Err(Error::Broken);
        }
        if mkv.pictures.is_none() && mkv.sound.is_none() {
            return Err(if locked { Error::Locked } else { Error::Broken });
        }
        let first = mkv.walk().next(&mkv, file).and_then(|p| p.time);
        mkv.early = first.unwrap_or(0).max(0);
        if mkv.length == 0 || mkv.early > LATE {
            // (some writers count the length from 0, some from the start)
            mkv.length = mkv.measure(file);
        }
        Ok(mkv)
    }

    /// One part of the header. `seen`: where the file says a second list, the
    /// film's own numbers, the tracks and the index are, until met.
    #[allow(clippy::too_many_arguments)]
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn header(
        &mut self,
        file: &mut dyn Source,
        p: Part,
        end: u64,
        seen: &mut [Option<u64>; 4],
        plays: &dyn Fn(Coding) -> bool,
        best: &mut [u8; 2],
        locked: &mut bool,
    ) {
        const KINDS: [u32; 4] = [SEEK_HEAD, INFO, TRACKS, CUES];
        let Some(which) = KINDS.iter().position(|&k| k == p.id) else {
            return;
        };
        // (met: a place told again is the same one)
        seen[which] = None;
        let mut parts = Parts::of(p.body, end);
        match p.id {
            SEEK_HEAD => {
                while let Some((id, at, n)) = parts.next(file) {
                    if id != 0x4DBB {
                        continue;
                    }
                    let (mut inner, mut name, mut place) = (Parts::of(at, at + n), 0, None);
                    while let Some((id, at, n)) = inner.next(file) {
                        match id {
                            0x53AB => name = number(file, at, n).unwrap_or(0),
                            0x53AC => place = number(file, at, n),
                            _ => {}
                        }
                    }
                    let at = place.and_then(|p| p.checked_add(self.base));
                    if let Some(k) = KINDS.iter().position(|&k| u64::from(k) == name)
                        && !(k == 0 && at == Some(p.body))
                        && !self.has(k)
                    {
                        seen[k] = at;
                    }
                }
            }
            INFO => {
                let mut ticks = 0;
                while let Some((id, at, n)) = parts.next(file) {
                    match id {
                        0x2AD7B1 => {
                            self.scale = number(file, at, n)
                                .filter(|s| (1..=1 << 40).contains(s))
                                .unwrap_or(1_000_000);
                        }
                        0x4489 => ticks = float(file, at, n),
                        _ => {}
                    }
                }
                self.length = (times(ticks, self.scale) / 1000).min(1 << 60) as i64;
            }
            TRACKS => {
                while let Some((id, at, n)) = parts.next(file) {
                    if id == 0xAE {
                        let e = entry(file, at, at + n);
                        self.track(file, &e, plays, best, locked);
                    }
                }
            }
            _ => self.cues = Some((p.body, end)),
        }
    }

    /// Whether the header's part `k` was read already.
    #[cfg_attr(target_os = "none", instruction_set(arm::t32))]
    const fn has(&self, k: usize) -> bool {
        match k {
            2 => self.pictures.is_some() || self.sound.is_some(),
            3 => self.cues.is_some(),
            _ => false,
        }
    }

    /// Takes a track, if it is better than the one of its kind there is.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn track(
        &mut self,
        file: &mut dyn Source,
        e: &Entry,
        plays: &dyn Fn(Coding) -> bool,
        best: &mut [u8; 2],
        locked: &mut bool,
    ) {
        let which = match e.kind {
            1 => 0,
            2 => 1,
            _ => return,
        };
        if e.kept == Kept::Locked {
            *locked = true;
            return;
        }
        if !e.enabled || e.number == 0 {
            return;
        }
        let (mut coding, mut setup) = (e.name.coding(), e.setup);
        let (mut rate, mut channels, mut bits) = (e.rate, e.channels, e.bits);
        let mut wave = Wave::default();
        // Windows' own descriptions, as an AVI or a WAV has them.
        if e.name.bytes().starts_with(b"V_MS/VFW/FOURCC") {
            let mut b = [0; 40];
            if setup.len >= 40 && file.read(setup.at, &mut b) {
                coding = Coding::Letters([b[16], b[17], b[18], b[19]]);
                setup = Setup {
                    at: setup.at + 40,
                    len: setup.len - 40,
                };
            }
        } else if coding == Coding::Wave(0) {
            let mut b = [0; 18];
            let n = (setup.len as usize).min(18);
            if n >= 16 && file.read(setup.at, &mut b[..n]) {
                let word = |k: usize| u16::from_le_bytes([b[k], b[k + 1]]);
                let long = |k: usize| u32::from(word(k)) | u32::from(word(k + 2)) << 16;
                coding = Coding::Wave(word(0));
                (channels, rate, bits) = (word(2), long(4), word(14));
                wave = Wave {
                    speed: long(8),
                    block: word(12),
                };
                setup = Setup {
                    at: setup.at + n as u64,
                    len: u32::from(word(16)).min(setup.len - n as u32),
                };
            }
        }
        let yes = e.kept == Kept::Plain && plays(coding);
        let worth = 1 + u8::from(e.default) + 2 * u8::from(yes);
        if worth <= best[which] {
            return;
        }
        best[which] = worth;
        if which == 0 {
            self.pictures = Some(Pictures {
                number: e.number,
                coding,
                name: e.name,
                setup,
                lead: e.lead,
                kept: e.kept,
                width: e.size.0,
                height: e.size.1,
                each: e.each,
            });
        } else {
            self.sound = Some(Sound {
                number: e.number,
                coding,
                name: e.name,
                setup,
                lead: e.lead,
                kept: e.kept,
                rate,
                channels,
                bits,
                each: e.each,
                wave,
            });
        }
    }

    /// `ticks` in microseconds.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    #[inline(never)]
    fn time(&self, ticks: i64) -> i64 {
        // (a broken file's: held at 292,000 years, where sums of a few
        // can't wrap)
        ticks.saturating_mul(self.scale as i64) / 1000 - self.early
    }

    /// How long a frame of track `number` lasts (ns); 0: not said.
    #[cfg_attr(target_os = "none", instruction_set(arm::t32))]
    fn each(&self, number: u64) -> u64 {
        match (&self.pictures, &self.sound) {
            (Some(p), _) if p.number == number => p.each,
            (_, Some(s)) if s.number == number => s.each,
            _ => 0,
        }
    }

    /// The film's frames from its first on.
    #[must_use]
    #[cfg_attr(target_os = "none", instruction_set(arm::t32))]
    pub const fn walk(&self) -> Walk {
        Walk::at(self.first)
    }
}

/// A track's own description, from `at` to `end`.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
#[inline(never)]
fn entry(file: &mut dyn Source, at: u64, end: u64) -> Entry {
    let mut e = Entry {
        number: 0,
        kind: 0,
        enabled: true,
        default: true,
        each: 0,
        name: Name([0; 32], 0),
        setup: Setup::default(),
        lead: Lead::default(),
        kept: Kept::Plain,
        size: (0, 0),
        rate: 8000,
        channels: 1,
        bits: 0,
    };
    let mut parts = Parts::of(at, end);
    while let Some((id, at, n)) = parts.next(file) {
        let mut num = |or: u64| number(file, at, n).unwrap_or(or);
        match id {
            0xD7 => e.number = num(0),
            0x83 => e.kind = num(0),
            0xB9 => e.enabled = num(1) != 0,
            0x88 => e.default = num(1) != 0,
            0x23E383 => e.each = num(0).min(1 << 40),
            0x86 => {
                let k = n.min(32) as usize;
                if file.read(at, &mut e.name.0[..k]) {
                    e.name.1 = k as u8;
                }
            }
            0x63A2 => {
                e.setup = Setup {
                    at,
                    len: u32::try_from(n).unwrap_or(0),
                };
            }
            // Its pictures' and its sound's own numbers.
            0xE0 | 0xE1 => {
                let mut inner = Parts::of(at, at + n);
                while let Some((id, at, n)) = inner.next(file) {
                    let whole = |file: &mut dyn Source| number(file, at, n).unwrap_or(0);
                    match id {
                        0xB0 => e.size.0 = whole(file) as u32,
                        0xBA => e.size.1 = whole(file) as u32,
                        0xB5 => e.rate = times(float(file, at, n), 1).min(u32::MAX.into()) as u32,
                        0x9F => e.channels = whole(file).min(255) as u16,
                        0x6264 => e.bits = whole(file).min(255) as u16,
                        _ => {}
                    }
                }
            }
            0x6D80 => {
                let mut inner = Parts::of(at, at + n);
                while let Some((id, at, n)) = inner.next(file) {
                    if id == 0x6240 {
                        encoding(file, at, at + n, &mut e);
                    }
                }
            }
            _ => {}
        }
    }
    e
}

/// One way a track's frames were changed for the file.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
#[inline(never)]
fn encoding(file: &mut dyn Source, at: u64, end: u64, e: &mut Entry) {
    // (what is left out has a meaning: every frame, squeezed, by zlib)
    let (mut scope, mut kind, mut how, mut lead) = (1, 0, 0, Some(Lead::default()));
    let mut parts = Parts::of(at, end);
    while let Some((id, at, n)) = parts.next(file) {
        match id {
            0x5032 => scope = number(file, at, n).unwrap_or(1),
            0x5033 => kind = number(file, at, n).unwrap_or(0),
            0x5034 => {
                let mut inner = Parts::of(at, at + n);
                while let Some((id, at, n)) = inner.next(file) {
                    match id {
                        0x4254 => how = number(file, at, n).unwrap_or(0),
                        0x4255 => {
                            let mut l = Lead([0; 16], n.min(255) as u8);
                            let whole = n <= 16 && file.read(at, &mut l.0[..n as usize]);
                            lead = whole.then_some(l);
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    if kind == 1 {
        e.kept = Kept::Locked;
    } else if scope & 1 != 0 && e.kept != Kept::Locked {
        match lead {
            Some(l) if how == 3 && e.lead.1 == 0 => e.lead = l,
            _ => e.kept = Kept::Packed,
        }
    }
    // (a decoder's description changed as well is of no use as it lies)
    if scope & 2 != 0 {
        e.setup.len = 0;
        e.kept = if kind == 1 {
            Kept::Locked
        } else {
            Kept::Packed
        };
    }
}

/// A frame, where it lies in the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    /// Its track.
    pub track: u64,
    /// Its time in microseconds. None: the file doesn't say, a later one of
    /// several laced together in a track with no [`Sound::each`]: it follows
    /// the one before.
    pub time: Option<i64>,
    /// It needs none before it, as far as the file says.
    pub key: bool,
    /// Its first byte in the file: [`Lead`]'s come before it.
    pub at: u64,
    /// Its bytes in the file, [`Lead`]'s not counted.
    pub len: u32,
}

/// How a block's frames' sizes are written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sizes {
    /// In runs of 255.
    Runs,
    /// All the same.
    Same(u32),
    /// Each as its difference from the one before.
    Steps,
}

/// Several frames in one block, being told one at a time.
#[derive(Clone, Copy, Debug)]
struct Lace {
    track: u64,
    key: bool,
    time: i64,
    /// How long each lasts (ns).
    each: u64,
    sizes: Sizes,
    told: u16,
    count: u16,
    /// The next size, the next frame, the block's end, the last size.
    size_at: u64,
    at: u64,
    end: u64,
    last: u32,
}

impl Lace {
    /// The size after those told: how long it is and what it says. None: it
    /// can't be read; a size of 0 bytes: it makes no sense.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn size(&self, file: &mut dyn Source) -> Option<(u32, u64)> {
        const WRONG: (u32, u64) = (0, 0);
        let mut b = [0; 8];
        match self.sizes {
            Sizes::Same(n) => Some((n, 0)),
            Sizes::Steps => {
                let n = peek(file, self.size_at, &mut b)?;
                let Some((v, long)) = vint(&b[..n]).filter(|(v, _)| *v != u64::MAX) else {
                    return Some(WRONG);
                };
                let size = if self.told == 0 {
                    v as i64
                } else {
                    i64::from(self.last) + v as i64 - ((1 << (7 * long - 1)) - 1)
                };
                Some(u32::try_from(size).map_or(WRONG, |s| (s, long as u64)))
            }
            Sizes::Runs => {
                let (mut size, mut at) = (0, self.size_at);
                while at < self.end && at - self.size_at < RUN {
                    let n = peek(file, at, &mut b)?;
                    for &v in &b[..n] {
                        (size, at) = (size + u32::from(v), at + 1);
                        if v != 255 {
                            return Some((size, at - self.size_at));
                        }
                    }
                }
                Some(WRONG)
            }
        }
    }

    /// Goes past the sizes to where the first frame lies. Some(false): they
    /// make no sense.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn begin(&mut self, file: &mut dyn Source) -> Option<bool> {
        if matches!(self.sizes, Sizes::Same(_)) {
            return Some(true);
        }
        let (mut l, mut sum) = (*self, 0);
        while l.told + 1 < l.count {
            let (size, long) = l.size(file)?;
            sum += u64::from(size);
            l.size_at += long;
            if long == 0 || l.size_at + sum > l.end {
                return Some(false);
            }
            (l.last, l.told) = (size, l.told + 1);
        }
        self.at = l.size_at;
        Some(true)
    }

    /// The next frame.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn next(&mut self, file: &mut dyn Source) -> Option<Option<Piece>> {
        let (size, long) = if self.told + 1 == self.count {
            // The last has what is left.
            (u32::try_from(self.end - self.at).unwrap_or(0), 0)
        } else {
            self.size(file)?
        };
        let at = self.at;
        if at + u64::from(size) > self.end {
            self.told = self.count;
            return Some(None);
        }
        let past = i64::from(self.told) * self.each as i64 / 1000;
        let time = (self.told == 0 || self.each > 0).then_some(self.time + past);
        self.at += u64::from(size);
        self.size_at += long;
        (self.last, self.told) = (size, self.told + 1);
        Some((size > 0).then_some(Piece {
            track: self.track,
            time,
            key: self.key,
            at,
            len: size,
        }))
    }
}

/// A search's reads, counted: a place in time that takes more than this is
/// not found, and the player stays where it is.
struct Limited<'a> {
    file: &'a mut dyn Source,
    /// The part of the file last read, and parts and reads left.
    part: u64,
    parts: u32,
    reads: u32,
}

impl<'a> Limited<'a> {
    /// The parts are as large as those the player keeps of the card.
    const PART: u64 = 1 << 14;

    #[cfg_attr(target_os = "none", instruction_set(arm::t32))]
    fn new(file: &'a mut dyn Source) -> Self {
        Self {
            file,
            part: u64::MAX,
            // (2.5 MB, a second or so of a card's)
            parts: 160,
            reads: 12_000,
        }
    }
}

impl Source for Limited<'_> {
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn read(&mut self, at: u64, out: &mut [u8]) -> bool {
        let part = at / Self::PART;
        if part != self.part {
            if self.parts == 0 {
                return false;
            }
            (self.part, self.parts) = (part, self.parts - 1);
        }
        if self.reads == 0 {
            return false;
        }
        self.reads -= 1;
        self.file.read(at, out)
    }
    #[cfg_attr(target_os = "none", instruction_set(arm::t32))]
    fn size(&self) -> u64 {
        self.file.size()
    }
}

/// So much of `whole` as `part` is of `all`, near enough for a guess.
#[inline(never)]
#[cfg_attr(target_os = "none", instruction_set(arm::t32))]
fn share(whole: u64, part: i64, all: i64) -> u64 {
    let of = (part / 1000).max(0) * 4096 / (all / 1000).max(1);
    whole / 4096 * of.clamp(0, 4095) as u64
}

/// A walk through the film, frame by frame.
#[derive(Clone, Copy, Debug)]
pub struct Walk {
    /// The next box.
    at: u64,
    /// The cluster's time in ticks, and its end ([`u64::MAX`]: not said).
    ticks: Option<u64>,
    end: u64,
    lace: Option<Lace>,
    /// Bytes looked through for the next cluster so far; None: not lost.
    lost: Option<u64>,
}

impl Walk {
    #[cfg_attr(target_os = "none", instruction_set(arm::t32))]
    const fn at(at: u64) -> Self {
        Self {
            at,
            ticks: None,
            end: u64::MAX,
            lace: None,
            lost: None,
        }
    }

    /// The next frame of any track; None at the end, and where the file
    /// can't be read any more.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn next(&mut self, mkv: &Mkv, file: &mut dyn Source) -> Option<Piece> {
        // (a film never has so much between two frames; a bad file could
        // have millions of empty boxes)
        for _ in 0..IDLE {
            if let Some(p) = self.step(mkv, file)? {
                return Some(p);
            }
        }
        None
    }

    /// Where the next step starts to read.
    #[must_use]
    #[cfg_attr(target_os = "none", instruction_set(arm::t32))]
    pub const fn place(&self) -> u64 {
        match self.lace {
            Some(l) => l.size_at,
            None => self.at,
        }
    }

    /// One step of [`Self::next`], which may meet no frame. A file that comes
    /// a piece at a time: where a read failed, the walk is as it was before
    /// the step, and goes on once the bytes are there.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn step(&mut self, mkv: &Mkv, file: &mut dyn Source) -> Option<Option<Piece>> {
        let mut next = *self;
        let met = next.go(mkv, file)?;
        *self = next;
        Some(met)
    }

    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn go(&mut self, mkv: &Mkv, file: &mut dyn Source) -> Option<Option<Piece>> {
        if let Some(l) = self.lace.as_mut() {
            let met = l.next(file)?;
            if l.told >= l.count {
                self.lace = None;
            }
            return Some(met);
        }
        if self.lost.is_some() {
            return self.search(file).map(|()| None);
        }
        if self.at >= self.end {
            (self.ticks, self.end) = (None, u64::MAX);
        }
        let mut b = [0; PEEK];
        let n = peek(file, self.at, &mut b)?;
        let (b, size) = (&b[..n], file.size());
        let Some(p) = Part::parse(b, self.at) else {
            self.lose();
            return Some(None);
        };
        if p.id == CLUSTER {
            // (one longer than the file was cut, or never finished)
            self.end = p.end(size).unwrap_or(u64::MAX);
            (self.at, self.ticks) = (p.body, None);
            return Some(None);
        }
        let Some(end) = p.end(self.end.min(size)) else {
            self.lose();
            return Some(None);
        };
        let inside = &b[((p.body - self.at) as usize).min(n)..];
        self.at = end;
        match p.id {
            // Another film joined on has its own times and tracks.
            EBML => return None,
            TIMESTAMP => self.ticks = number(file, p.body, end - p.body),
            SIMPLE => return self.block(mkv, file, inside, p.body, end, None),
            GROUP => return self.group(mkv, file, p.body, end),
            _ => {}
        }
        Some(None)
    }

    /// What is here makes no sense: the next cluster is where this one ends,
    /// or has to be looked for.
    #[cfg_attr(target_os = "none", instruction_set(arm::t32))]
    fn lose(&mut self) {
        if self.end == u64::MAX {
            (self.at, self.lost, self.ticks) = (self.at + 1, Some(0), None);
        } else {
            self.at = self.end;
        }
    }

    /// Looks for a cluster in the next few bytes. None: there is none.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn search(&mut self, file: &mut dyn Source) -> Option<()> {
        let gone = self.lost.filter(|&n| n < LOST)?;
        let (found, next) = sync(file, self.at)?;
        self.lost = (!found).then_some(gone + (next - self.at));
        self.at = next;
        Some(())
    }

    /// A block's frame, or the first of its several. `b`: its first bytes.
    /// `key`: what its group says, for one in a group.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn block(
        &mut self,
        mkv: &Mkv,
        file: &mut dyn Source,
        b: &[u8],
        at: u64,
        end: u64,
        key: Option<bool>,
    ) -> Option<Option<Piece>> {
        // (one with no time to count from, or too short to be one, is
        // passed over)
        let head = vint(b).and_then(|(track, n)| Some((track, n, b.get(n..n + 3)?)));
        let (Some(ticks), Some((track, n, &[high, low, flags]))) = (self.ticks, head) else {
            return Some(None);
        };
        let from = at + n as u64 + 3;
        if from >= end {
            return Some(None);
        }
        let ticks = i64::try_from(ticks).unwrap_or(i64::MAX);
        let ticks = ticks.saturating_add(i16::from_be_bytes([high, low]).into());
        let (time, key) = (mkv.time(ticks), key.unwrap_or(flags & 0x80 != 0));
        let how = flags >> 1 & 3;
        if how == 0 {
            return Some(u32::try_from(end - from).ok().map(|len| Piece {
                track,
                time: Some(time),
                key,
                at: from,
                len,
            }));
        }
        let Some(&count) = b.get(n + 3) else {
            return Some(None);
        };
        let (count, from) = (u16::from(count) + 1, from + 1);
        let each = u32::try_from((end - from) / u64::from(count)).unwrap_or(0);
        let mut lace = Lace {
            track,
            key,
            time,
            each: mkv.each(track),
            sizes: match how {
                1 => Sizes::Runs,
                2 => Sizes::Same(each),
                _ => Sizes::Steps,
            },
            told: 0,
            count,
            size_at: from,
            at: from,
            end,
            last: 0,
        };
        if lace.begin(file)? {
            self.lace = Some(lace);
        }
        Some(None)
    }

    /// The block in a group, which says beside it what it is built on.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn group(
        &mut self,
        mkv: &Mkv,
        file: &mut dyn Source,
        mut at: u64,
        end: u64,
    ) -> Option<Option<Piece>> {
        let (mut block, mut key) = (None, true);
        for _ in 0..PARTS {
            if at >= end {
                break;
            }
            let mut b = [0; 12];
            let n = peek(file, at, &mut b)?;
            let Some((p, next)) = Part::parse(&b[..n], at).and_then(|p| p.end(end).map(|e| (p, e)))
            else {
                break;
            };
            match p.id {
                0xA1 => block = Some((p.body, next)),
                0xFB => key = false,
                _ => {}
            }
            at = next;
        }
        let Some((at, end)) = block else {
            return Some(None);
        };
        let mut b = [0; PEEK];
        let n = peek(file, at, &mut b)?.min((end - at) as usize);
        self.block(mkv, file, &b[..n], at, end, Some(key))
    }
}

/// Whether there is nothing but zeros at `at`: a film whose copying was
/// broken off may end in gigabytes of them.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn empty(file: &mut dyn Source, at: u64) -> bool {
    let mut b = [0; 64];
    peek(file, at, &mut b).is_none_or(|n| n == b.len() && b == [0; 64])
}

/// Looks for a cluster's beginning in a few bytes from `at`: whether one was
/// found, and where it is or the search goes on. None: the file ends.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn sync(file: &mut dyn Source, at: u64) -> Option<(bool, u64)> {
    let mut b = [0; 256];
    let n = peek(file, at, &mut b)?;
    let name = CLUSTER.to_be_bytes();
    for k in 0..n.saturating_sub(4) {
        if b[k] != name[0] || b[k..k + 4] != name {
            continue;
        }
        // Four such bytes could be a picture's: something that starts a
        // cluster has to follow.
        let (from, mut h) = (at + k as u64, [0; 13]);
        let n = peek(file, from, &mut h)?;
        if let Some(p) = Part::parse(&h[..n], from)
            && let Some(first) = h[..n].get((p.body - from) as usize)
            && [0xE7, 0xBF, 0xA7, 0xAB, 0xEC].contains(first)
        {
            return Some((true, from));
        }
    }
    // (the last few again: a name may lie across the edge)
    (n > 4).then(|| (false, at + n as u64 - 4))
}

#[cfg(test)]
mod tests;
