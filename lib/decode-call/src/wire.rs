//! What crosses to the decoders' program and back, as words (os-slim F5):
//! the shell never reads a typed value out of the program's memory, where
//! a decoder taken over by a crafted song could have left any bits (an
//! enum's tag out of range is undefined behaviour, a jump through a table
//! in practice). The program's answer is read as words and checked here
//! ([`Reply::from_words`], [`State::from_words`]): one out of range and
//! the call is lost, the program let go, never a fault in the OS.
//!
//! Rule 0: Android's media server crosses Binder as parcels, each field
//! read back with a check; Windows Mobile's codecs ran in the caller's
//! process and were trusted. Ours is Android's discipline at a fraction of
//! its cost: a few dozen words a call, no allocation, the samples raw.

use crate::{Bytes, Codec, Op, PIECES, Pieces, Reply, State, Wma};

/// Words an [`Op`] takes (its tag and the largest, [`Pieces`]).
pub const OP_WORDS: usize = 24;
/// Words a [`Reply`] takes.
pub const REPLY_WORDS: usize = 4;
/// Words a [`State`] takes.
pub const STATE_WORDS: usize = 100;

/// The most samples any answer may name: the work block's (FLAC's and
/// ALAC's largest block, two channels flattened for Vorbis and Opus).
const SAMPLES: usize = 2 * rp_flac::MAX_BLOCK;

/// Words written one after another.
struct Put<'a> {
    w: &'a mut [u32],
    at: usize,
}

impl Put<'_> {
    fn u(&mut self, v: u32) -> &mut Self {
        if let Some(w) = self.w.get_mut(self.at) {
            *w = v;
        }
        self.at += 1;
        self
    }
    fn n(&mut self, v: usize) -> &mut Self {
        self.u(v as u32)
    }
    fn wide(&mut self, v: u64) -> &mut Self {
        self.u(v as u32).u((v >> 32) as u32)
    }
    fn bytes(&mut self, b: Bytes) -> &mut Self {
        self.u(b.at).u(b.len)
    }
    #[cfg_attr(target_os = "none", optimize(size))]
    fn pieces(&mut self, p: Pieces) -> &mut Self {
        self.u(u32::from(p.n));
        for b in p.at {
            self.bytes(b);
        }
        self
    }
    /// A decoder's result: `ok` and its value, or `ok + 1` and its fault.
    fn res<T, E: Fault>(&mut self, ok: u32, r: &Result<T, E>, v: impl FnOnce(&T) -> u32) {
        match r {
            Ok(x) => self.u(ok).u(v(x)),
            Err(f) => self.u(ok + 1).u(f.word()),
        };
    }
    #[cfg_attr(target_os = "none", optimize(size))]
    fn info(&mut self, i: &rp_flac::Info) -> &mut Self {
        self.u(i.rate)
            .u(u32::from(i.channels))
            .u(u32::from(i.bits))
            .wide(i.total)
            .u(u32::from(i.max_block))
            .u(i.max_frame);
        for q in i.md5.as_chunks::<4>().0 {
            self.u(u32::from_le_bytes(*q));
        }
        self
    }
    #[cfg_attr(target_os = "none", optimize(size))]
    fn aac(&mut self, c: &rp_aac::Config) -> &mut Self {
        self.u(u32::from(c.rate_index))
            .u(c.rate)
            .u(u32::from(c.channels))
            .u(u32::from(c.sbr))
    }
    /// ALAC's config as its 24 bytes (its present flag first: "none yet"
    /// is no config the format has).
    #[cfg_attr(target_os = "none", optimize(size))]
    fn alac(&mut self, c: &rp_alac::Config) -> &mut Self {
        self.u(u32::from(*c != rp_alac::Config::EMPTY));
        for q in c.bytes().as_chunks::<4>().0 {
            self.u(u32::from_le_bytes(*q));
        }
        self
    }
}

/// Words read one after another, each checked by its reader.
struct Take<'a> {
    w: &'a [u32],
    at: usize,
}

impl Take<'_> {
    fn u(&mut self) -> Option<u32> {
        let v = *self.w.get(self.at)?;
        self.at += 1;
        Some(v)
    }
    /// A count or a place, at most `max`.
    fn n(&mut self, max: usize) -> Option<usize> {
        let v = self.u()? as usize;
        (v <= max).then_some(v)
    }
    fn byte(&mut self) -> Option<u8> {
        u8::try_from(self.u()?).ok()
    }
    fn flag(&mut self) -> Option<bool> {
        match self.u()? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }
    fn wide(&mut self) -> Option<u64> {
        Some(u64::from(self.u()?) | u64::from(self.u()?) << 32)
    }
    fn bytes(&mut self) -> Option<Bytes> {
        Some(Bytes {
            at: self.u()?,
            len: self.u()?,
        })
    }
    #[cfg_attr(target_os = "none", optimize(size))]
    fn pieces(&mut self) -> Option<Pieces> {
        let n = self.byte().filter(|&n| usize::from(n) <= PIECES)?;
        let mut at = [Bytes::default(); PIECES];
        for b in &mut at {
            *b = self.bytes()?;
        }
        Some(Pieces { at, n })
    }
    #[cfg_attr(target_os = "none", optimize(size))]
    fn info(&mut self) -> Option<rp_flac::Info> {
        let mut i = rp_flac::Info {
            rate: self.u()?,
            channels: self.byte()?,
            bits: self.byte()?,
            total: self.wide()?,
            max_block: u16::try_from(self.u()?).ok()?,
            max_frame: self.u()?,
            md5: [0; 16],
        };
        for q in i.md5.as_chunks_mut::<4>().0 {
            *q = self.u()?.to_le_bytes();
        }
        Some(i)
    }
    #[cfg_attr(target_os = "none", optimize(size))]
    fn aac(&mut self) -> Option<rp_aac::Config> {
        Some(rp_aac::Config {
            rate_index: self.byte()?,
            rate: self.u()?,
            channels: self.byte()?,
            sbr: self.flag()?,
        })
    }
    #[cfg_attr(target_os = "none", optimize(size))]
    fn alac(&mut self) -> Option<rp_alac::Config> {
        let present = self.flag()?;
        let mut b = [0u8; 24];
        for q in b.as_chunks_mut::<4>().0 {
            *q = self.u()?.to_le_bytes();
        }
        if present {
            rp_alac::Config::parse(&b)
        } else {
            Some(rp_alac::Config::EMPTY)
        }
    }
    /// `Ok`'s value, or one of a decoder's two faults (0 broken, 1 refused).
    fn bad<T>(&mut self, broken: T, refused: T) -> Option<T> {
        match self.u()? {
            0 => Some(broken),
            1 => Some(refused),
            _ => None,
        }
    }
}

/// A decoder fault's word.
trait Fault {
    fn word(&self) -> u32;
}

macro_rules! fault {
    ($($t:ty),*) => {$(
        impl Fault for $t {
            fn word(&self) -> u32 {
                match self {
                    Self::Broken => 0,
                    Self::Refused => 1,
                }
            }
        }
    )*};
}
fault!(rp_aac::Bad, rp_alac::Bad, rp_vorbis::Bad, rp_opus::Bad);

const fn codec_word(c: Codec) -> u32 {
    match c {
        Codec::Flac => 0,
        Codec::Aac => 1,
        Codec::Alac => 2,
        Codec::Vorbis => 3,
        Codec::Opus => 4,
        Codec::Wma => 5,
    }
}

impl Op {
    /// As words.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn to_words(&self) -> [u32; OP_WORDS] {
        let mut w = [0; OP_WORDS];
        let p = &mut Put { w: &mut w, at: 0 };
        match *self {
            Self::Restart => p.u(0),
            Self::Mp3Frame(b) => p.u(1).bytes(b),
            Self::Mp3Reset => p.u(2),
            Self::FlacStart(ref i) => p.u(3).info(i),
            Self::FlacFrame(b) => p.u(4).bytes(b),
            Self::AacStart(ref c) => p.u(5).aac(c),
            Self::AacReset => p.u(6),
            Self::AacFrame(b) => p.u(7).bytes(b),
            Self::AlacStart(ref c) => p.u(8).alac(c),
            Self::AlacFrame(b) => p.u(9).bytes(b),
            Self::Silence(n) => p.u(10).n(n),
            Self::VorbisHeader(x) => p.u(11).pieces(x),
            Self::VorbisFrame(x) => p.u(12).pieces(x),
            Self::VorbisBlockOf(b) => p.u(13).u(u32::from(b)),
            Self::VorbisReset => p.u(14),
            Self::OpusHeader(x) => p.u(15).pieces(x),
            Self::OpusPacket(x) => p.u(16).pieces(x),
            Self::OpusReset => p.u(17),
            Self::Out { codec, from, n } => p.u(18).u(codec_word(codec)).n(from).n(n),
            Self::Ac3Half(b, second) => p.u(19).bytes(b).u(second.into()),
            Self::WmaStart(w) => {
                p.u(20).u(w.coding.into()).u(w.channels.into());
                p.u(w.rate).u(w.speed).u(w.block);
                p.wide(u64::from_le_bytes(w.setup))
            }
            Self::WmaPacket(b) => p.u(21).bytes(b),
            Self::WmaFrame => p.u(22),
            Self::WmaReset => p.u(23),
        };
        w
    }

    /// From words; `None` for any that aren't an op.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn from_words(w: &[u32; OP_WORDS]) -> Option<Self> {
        let t = &mut Take { w, at: 0 };
        Some(match t.u()? {
            0 => Self::Restart,
            1 => Self::Mp3Frame(t.bytes()?),
            2 => Self::Mp3Reset,
            3 => Self::FlacStart(t.info()?),
            4 => Self::FlacFrame(t.bytes()?),
            5 => Self::AacStart(t.aac()?),
            6 => Self::AacReset,
            7 => Self::AacFrame(t.bytes()?),
            8 => Self::AlacStart(t.alac()?),
            9 => Self::AlacFrame(t.bytes()?),
            10 => Self::Silence(t.n(SAMPLES)?),
            11 => Self::VorbisHeader(t.pieces()?),
            12 => Self::VorbisFrame(t.pieces()?),
            13 => Self::VorbisBlockOf(t.byte()?),
            14 => Self::VorbisReset,
            15 => Self::OpusHeader(t.pieces()?),
            16 => Self::OpusPacket(t.pieces()?),
            17 => Self::OpusReset,
            18 => Self::Out {
                codec: match t.u()? {
                    0 => Codec::Flac,
                    1 => Codec::Aac,
                    2 => Codec::Alac,
                    3 => Codec::Vorbis,
                    4 => Codec::Opus,
                    5 => Codec::Wma,
                    _ => return None,
                },
                from: t.n(SAMPLES)?,
                n: t.n(crate::PCM)?,
            },
            19 => Self::Ac3Half(t.bytes()?, t.n(1)? == 1),
            20 => Self::WmaStart(Wma {
                coding: u16::try_from(t.u()?).ok()?,
                channels: u16::try_from(t.u()?).ok()?,
                rate: t.u()?,
                speed: t.u()?,
                block: t.u()?,
                setup: t.wide()?.to_le_bytes(),
            }),
            21 => Self::WmaPacket(t.bytes()?),
            22 => Self::WmaFrame,
            23 => Self::WmaReset,
            _ => return None,
        })
    }
}

impl Reply {
    /// As words.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn to_words(&self) -> [u32; REPLY_WORDS] {
        let mut w = [0; REPLY_WORDS];
        let p = &mut Put { w: &mut w, at: 0 };
        match *self {
            Self::Done => {
                p.u(0);
            }
            Self::Mp3(None) => {
                p.u(1);
            }
            Self::Mp3(Some(m)) => {
                p.u(2).n(m.samples).n(m.channels).u(m.rate);
            }
            Self::Flac(rp_flac::Frame::Ok { len, samples }) => {
                p.u(3).n(len).n(samples);
            }
            Self::Flac(rp_flac::Frame::Need) => {
                p.u(4);
            }
            Self::Flac(rp_flac::Frame::Bad) => {
                p.u(5);
            }
            Self::Aac(ref r) => p.res(6, r, |()| 0),
            Self::Alac(ref r) => p.res(8, r, |&n| n as u32),
            Self::VorbisHeader(ref r) => p.res(10, r, |&b| u32::from(b)),
            Self::Vorbis(ref r) => p.res(12, r, |&n| n as u32),
            Self::Size(None) => {
                p.u(14);
            }
            Self::Size(Some(n)) => {
                p.u(15).n(n);
            }
            Self::OpusHeader(ref r) => p.res(16, r, |&b| u32::from(b)),
            Self::Opus(ref r) => p.res(18, r, |&n| n as u32),
            Self::Lost => {
                p.u(20);
            }
        }
        w
    }

    /// From words, every value checked; `None` for any that aren't an
    /// answer a decoder gives.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn from_words(w: &[u32; REPLY_WORDS]) -> Option<Self> {
        use rp_aac::Bad as A;
        use rp_alac::Bad as L;
        use rp_opus::Bad as O;
        use rp_vorbis::Bad as V;
        let t = &mut Take { w, at: 0 };
        Some(match t.u()? {
            0 => Self::Done,
            1 => Self::Mp3(None),
            2 => Self::Mp3(Some(rp_mp3::Made {
                samples: t.n(crate::PCM)?,
                channels: t.n(2)?,
                rate: t.u()?,
            })),
            3 => Self::Flac(rp_flac::Frame::Ok {
                len: t.n(crate::BYTES)?,
                samples: t.n(rp_flac::MAX_BLOCK)?,
            }),
            4 => Self::Flac(rp_flac::Frame::Need),
            5 => Self::Flac(rp_flac::Frame::Bad),
            6 => Self::Aac(t.n(0).map(|_| Ok(()))?),
            7 => Self::Aac(Err(t.bad(A::Broken, A::Refused)?)),
            8 => Self::Alac(Ok(t.n(rp_alac::MAX_FRAME)?)),
            9 => Self::Alac(Err(t.bad(L::Broken, L::Refused)?)),
            10 => Self::VorbisHeader(Ok(t.flag()?)),
            11 => Self::VorbisHeader(Err(t.bad(V::Broken, V::Refused)?)),
            12 => Self::Vorbis(Ok(t.n(SAMPLES)?)),
            13 => Self::Vorbis(Err(t.bad(V::Broken, V::Refused)?)),
            14 => Self::Size(None),
            15 => Self::Size(Some(t.n(SAMPLES)?)),
            16 => Self::OpusHeader(Ok(t.flag()?)),
            17 => Self::OpusHeader(Err(t.bad(O::Broken, O::Refused)?)),
            18 => Self::Opus(Ok(t.n(SAMPLES)?)),
            19 => Self::Opus(Err(t.bad(O::Broken, O::Refused)?)),
            20 => Self::Lost,
            _ => return None,
        })
    }
}

impl State {
    /// As words.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn to_words(&self) -> [u32; STATE_WORDS] {
        let mut w = [0; STATE_WORDS];
        let p = &mut Put { w: &mut w, at: 0 };
        let (info, (ch, samples, bits), first) = &self.flac;
        p.info(info)
            .n(*ch)
            .n(*samples)
            .u(u32::from(*bits))
            .wide(*first);
        p.aac(&self.aac.0);
        for b in self.aac.1.iter().chain(&self.mp3_bands) {
            p.u(*b);
        }
        p.alac(&self.alac);
        for (ready, ch, rate, more) in [self.vorbis, self.opus] {
            p.u(u32::from(ready)).n(ch).u(rate).u(more);
        }
        w
    }

    /// From words, every value checked; `None` for any that aren't.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn from_words(w: &[u32; STATE_WORDS]) -> Option<Self> {
        let t = &mut Take { w, at: 0 };
        let flac = (
            t.info()?,
            (t.n(8)?, t.n(rp_flac::MAX_BLOCK)?, t.byte()?),
            t.wide()?,
        );
        let aac_cfg = t.aac()?;
        let mut aac_bands = [0; 32];
        for b in &mut aac_bands {
            *b = t.u()?;
        }
        let mut mp3_bands = [0; 32];
        for b in &mut mp3_bands {
            *b = t.u()?;
        }
        let alac = t.alac()?;
        let mut other = || Some((t.flag()?, t.n(2)?, t.u()?, t.u()?));
        Some(Self {
            flac,
            aac: (aac_cfg, aac_bands),
            mp3_bands,
            alac,
            vorbis: other()?,
            opus: other()?,
        })
    }
}
