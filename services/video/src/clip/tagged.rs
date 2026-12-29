//! A Matroska file (`.mkv`, `.webm`), read by `rp-mkv`, or a Flash one
//! (`.flv`), read by `rp-flv`, as a film. Both name their streams, tell a
//! frame at a time by where it lies, and find a key picture by a time.

use super::{Clip, Coding, Error, Packet, SETUP, Source, Stream};
use rp_flv::Flv;
use rp_mkv::Mkv;
use rp_mpeg4::short::Short;
use rp_msmpeg4::Version;

/// The film's file as the two crates read one.
struct File<'a, S>(&'a mut S);

macro_rules! source {
    ($which:ident) => {
        impl<S: Source> $which::Source for File<'_, S> {
            #[cfg_attr(target_os = "none", optimize(size))]
            fn read(&mut self, at: u64, out: &mut [u8]) -> bool {
                self.0.read(at, out)
            }
            #[cfg_attr(target_os = "none", optimize(size))]
            fn size(&self) -> u64 {
                self.0.len()
            }
        }
    };
}
source!(rp_mkv);
source!(rp_flv);

/// Such a file's place.
#[allow(clippy::large_enum_variant)] // (one a player)
pub(super) enum Tagged {
    None,
    /// And the last sound's time, for one that says none.
    Mkv(Mkv, rp_mkv::Walk, i64, Heads),
    Flv(Flv, rp_flv::Walk),
}

/// A sound's headers, which the file keeps apart from its frames: told
/// before the first of them, from the start and after a seek.
#[derive(Clone, Copy, Default)]
pub(super) struct Heads {
    parts: [(u64, u32); 3],
    told: usize,
}

impl Heads {
    /// Vorbis's three, one after the other behind their count and the first
    /// two's sizes; anything else's is one.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn of(coding: Coding, s: &rp_mkv::Setup, file: &mut dyn rp_mkv::Source) -> Option<Self> {
        let mut h = Self::default();
        if coding == Coding::Flac {
            h.parts[0] = (s.at, s.len);
            return Some(h);
        }
        // (a size is a run of 255s and a last byte: 16 KB of remarks)
        let mut b = [0; 80];
        let n = s.read(file, &mut b).min(b.len());
        let (&2, mut b) = b[..n].split_first()? else {
            return None;
        };
        let (mut at, mut left) = (1, s.len.checked_sub(1)?);
        for part in &mut h.parts[..2] {
            let k = b.iter().position(|&b| b != 255)?;
            part.1 = 255 * k as u32 + u32::from(b[k]);
            b = &b[k + 1..];
            at += k as u64 + 1;
            left = left.checked_sub(k as u32 + 1)?;
        }
        at += s.at;
        for k in 0..3 {
            if k == 2 {
                h.parts[2].1 = left;
            }
            h.parts[k].0 = at;
            at += u64::from(h.parts[k].1);
            left = left.checked_sub(h.parts[k].1)?;
        }
        Some(h)
    }
}

/// A Matroska coding as the player has it.
#[cfg_attr(target_os = "none", optimize(size))]
fn mkv_coding(c: rp_mkv::Coding) -> Coding {
    use rp_mkv::Coding as C;
    match c {
        C::Mpeg4 => Coding::Mpeg4,
        C::Mpeg1 | C::Mpeg2 => Coding::Mpeg2,
        C::Microsoft3 => Coding::Microsoft(Version::Three),
        C::Letters(l) => Coding::pictures(l),
        C::Mp3 => Coding::Mp3,
        C::Mp2 => Coding::Mp2,
        C::Aac => Coding::Aac,
        C::Ac3 => Coding::Ac3,
        // (Its size and bits come with the track.)
        C::Pcm | C::PcmBig => Coding::Wave {
            tag: if c == C::Pcm { 1 } else { Coding::TURNED },
            bits: 16,
            block: 0,
        },
        C::Wave(tag) => Coding::sound(tag, 1, 0, 0),
        C::Avc => Coding::Other(*b"avc1"),
        C::Hevc => Coding::Other(*b"hev1"),
        C::Vp8 => Coding::Other(*b"VP80"),
        C::Vp9 => Coding::Other(*b"vp09"),
        C::Av1 => Coding::Other(*b"av01"),
        C::Theora => Coding::Other(*b"theo"),
        C::Vorbis => Coding::Vorbis,
        C::Opus => Coding::Other(*b"Opus"),
        C::Flac => Coding::Flac,
        C::Dts => Coding::Other(*b"DTS "),
        C::Eac3 => Coding::Other(*b"ec-3"),
        _ => Coding::Other(*b"?   "),
    }
}

#[cfg_attr(target_os = "none", optimize(size))]
fn flv_coding(c: rp_flv::Coding, channels: u8, bits: u8) -> Coding {
    use rp_flv::Coding as C;
    let ways = u16::from(channels);
    let wave = |tag, bits: u16| Coding::sound(tag, ways, u32::from(ways * bits / 8), bits);
    match c {
        C::Sorenson => Coding::Short(Short::Flash),
        C::Mp3 => Coding::Mp3,
        C::Aac => Coding::Aac,
        C::Pcm => wave(1, bits.into()),
        C::ALaw => wave(6, 8),
        C::MuLaw => wave(7, 8),
        C::Letters(l) => Coding::Other(l),
        C::Avc => Coding::Other(*b"avc1"),
        C::Vp6 | C::Vp6Alpha => Coding::Other(*b"VP6F"),
        C::Screen => Coding::Other(*b"FSV1"),
        _ => Coding::Other(*b"?   "),
    }
}

impl Tagged {
    /// The next frame of either stream.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub(super) fn next(&mut self, file: &mut impl Source) -> Option<Packet> {
        let file = &mut File(file);
        match self {
            Self::None => None,
            Self::Flv(flv, walk) => {
                let p = walk.next(flv, file)?;
                Some(Packet {
                    stream: match p.stream {
                        rp_flv::Stream::Video => Stream::Video,
                        rp_flv::Stream::Sound => Stream::Sound,
                    },
                    at: p.at,
                    len: p.len,
                    time: p.time,
                    key: p.key,
                    of: (0, 0),
                    lead: 0,
                })
            }
            Self::Mkv(mkv, walk, last, heads) => loop {
                if let Some(&(at, len)) = heads.parts.get(heads.told)
                    && len > 0
                {
                    heads.told += 1;
                    return Some(Packet {
                        stream: Stream::Sound,
                        at,
                        len,
                        time: *last,
                        key: true,
                        of: (0, 0),
                        lead: 0,
                    });
                }
                let p = walk.next(mkv, file)?;
                let (stream, lead) = match (&mkv.pictures, &mkv.sound) {
                    (Some(v), _) if v.number == p.track => (Stream::Video, v.lead),
                    (_, Some(s)) if s.number == p.track => (Stream::Sound, s.lead),
                    _ => continue,
                };
                let time = p.time.unwrap_or(*last);
                if stream == Stream::Sound {
                    *last = time;
                }
                let lead = lead.bytes().len() as u8;
                return Some(Packet {
                    stream,
                    at: p.at,
                    len: p.len,
                    time,
                    key: p.key,
                    of: match lead {
                        0 => (0, 0),
                        n => (0, p.len.checked_add(n.into())?),
                    },
                    lead,
                });
            },
        }
    }

    /// See [`Clip::seek`].
    #[cfg_attr(target_os = "none", optimize(size))]
    pub(super) fn seek(&mut self, file: &mut impl Source, time: i64) -> Option<i64> {
        file.searches();
        let file = &mut File(file);
        match self {
            Self::None => None,
            Self::Mkv(mkv, walk, last, heads) => {
                let (to, at) = mkv.key(file, mkv.pictures?.number, time.max(0))?;
                (*walk, *last, heads.told) = (to, at, 0);
                Some(at)
            }
            Self::Flv(flv, walk) => {
                let (to, at) = flv.key(file, time.max(0))?;
                *walk = to;
                Some(at)
            }
        }
    }

    #[cfg_attr(target_os = "none", optimize(size))]
    pub(super) fn rewind(&mut self) {
        match self {
            Self::None => {}
            Self::Mkv(mkv, walk, last, heads) => (*walk, *last, heads.told) = (mkv.walk(), 0, 0),
            Self::Flv(flv, walk) => *walk = flv.walk(),
        }
    }

    /// The bytes a frame of `stream` begins with that the file keeps once.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub(super) fn settle(&self, stream: Stream, bytes: &mut [u8]) {
        let Self::Mkv(mkv, ..) = self else { return };
        let lead = match stream {
            Stream::Video => mkv.pictures.map(|p| p.lead),
            Stream::Sound => mkv.sound.map(|s| s.lead),
        };
        for (to, &b) in bytes.iter_mut().zip(lead.unwrap_or_default().bytes()) {
            *to = b;
        }
    }
}

impl Clip<'_> {
    #[cfg_attr(target_os = "none", optimize(size))]
    pub(super) fn open_mkv(&mut self, file: &mut impl Source) -> Result<Tagged, Error> {
        let file = &mut File(file);
        let plays = |c| !matches!(mkv_coding(c), Coding::Other(_));
        let mkv = Mkv::open(file, &plays).map_err(|e| match e {
            rp_mkv::Error::Kind => Error::Kind,
            rp_mkv::Error::Read => Error::Read,
            rp_mkv::Error::Locked => Error::Locked,
            _ => Error::Broken,
        })?;
        let v = mkv.pictures.ok_or(Error::NoVideo)?;
        let kept = |k| k == rp_mkv::Kept::Plain;
        self.video = if kept(v.kept) {
            match v.name.bytes() {
                b"V_MJPEG" => Coding::Jpeg,
                _ => mkv_coding(v.coding),
            }
        } else {
            Coding::Other(*b"zlib")
        };
        self.size = side(v.width, v.height);
        self.length = mkv.length;
        if matches!(
            self.video,
            Coding::Mpeg4 | Coding::Nine | Coding::Microsoft(_)
        ) {
            self.video_setup.1 = v.setup.read(file, &mut self.video_setup.0).min(SETUP);
        }
        if let Some(s) = mkv.sound.filter(|s| kept(s.kept)) {
            (self.rate, self.channels) = (s.rate, s.channels.min(8) as u8);
            let whole = u32::from(s.channels * s.bits / 8);
            self.sound = match (mkv_coding(s.coding), s.coding) {
                (Coding::Wave { tag, .. }, rp_mkv::Coding::Pcm | rp_mkv::Coding::PcmBig) => {
                    match Coding::wave(1, s.channels, whole, s.bits) {
                        Some(Coding::Wave { bits, block, .. }) if tag == 1 || s.bits == 16 => {
                            Coding::Wave { tag, bits, block }
                        }
                        _ => Coding::Other(*b"PCM "),
                    }
                }
                (_, rp_mkv::Coding::Wave(tag)) => {
                    Coding::sound(tag, s.channels, s.wave.block.into(), s.bits)
                }
                (c, _) => c,
            };
            if self.sound == Coding::Aac {
                self.sound_setup.1 = s.setup.read(file, &mut self.sound_setup.0);
                if let (0, Some(own)) = (self.sound_setup.1, s.aac()) {
                    self.sound_setup.0[..2].copy_from_slice(&own);
                    self.sound_setup.1 = 2;
                }
            }
        }
        let mut heads = Heads::default();
        if let (Coding::Vorbis | Coding::Flac, Some(s)) = (self.sound, &mkv.sound) {
            match Heads::of(self.sound, &s.setup, file) {
                Some(h) => heads = h,
                None => self.sound = Coding::Other(*b"vorb"),
            }
        }
        let mut made = Tagged::Mkv(mkv, mkv.walk(), 0, heads);
        self.each = match v.each / 1000 {
            0 => made.pace(file.0),
            n => (n as u32).clamp(1_000, 500_000),
        };
        Ok(made)
    }

    #[cfg_attr(target_os = "none", optimize(size))]
    pub(super) fn open_flv(&mut self, file: &mut impl Source) -> Result<Tagged, Error> {
        let file = &mut File(file);
        let flv = Flv::open(file).map_err(|e| match e {
            rp_flv::Error::Kind => Error::Kind,
            rp_flv::Error::Read => Error::Read,
            rp_flv::Error::Locked => Error::Locked,
            _ => Error::NoVideo,
        })?;
        let v = flv.pictures.ok_or(Error::NoVideo)?;
        self.video = flv_coding(v.coding, 1, 8);
        self.size = side(v.width, v.height);
        self.length = flv.length;
        if let Some(s) = flv.sound {
            self.sound = flv_coding(s.coding, s.channels, s.bits);
            (self.rate, self.channels) = (s.rate, s.channels);
            if self.sound == Coding::Aac {
                self.sound_setup.1 = s.setup.read(file, &mut self.sound_setup.0);
            }
        }
        let mut made = Tagged::Flv(flv, flv.walk());
        self.each = match v.each {
            0 => made.pace(file.0),
            n => n.clamp(1_000, 500_000),
        };
        Ok(made)
    }
}

#[cfg_attr(target_os = "none", optimize(size))]
fn side(w: u32, h: u32) -> (u16, u16) {
    let one = |n: u32| u16::try_from(n).unwrap_or(0);
    (one(w), one(h))
}

impl Tagged {
    /// How long a picture stays, for a file that doesn't say: the shortest
    /// step between the first ones' times.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn pace(&mut self, file: &mut impl Source) -> u32 {
        let mut times = [i64::MAX; 16];
        let mut n = 0;
        // (a second's sound may come first)
        for _ in 0..200 {
            match self.next(file) {
                Some(p) if p.stream == Stream::Video => {
                    times[n] = p.time;
                    n += 1;
                    if n == times.len() {
                        break;
                    }
                }
                Some(_) => {}
                None => break,
            }
        }
        self.rewind();
        times[..n].sort_unstable();
        let steps = times[..n].windows(2).map(|w| w[1] - w[0]);
        let each = steps.filter(|&s| s >= 5_000).min().unwrap_or(40_000);
        each.min(500_000) as u32
    }
}
