//! The music player's newer decoders on the X51v (R758, the rule-0 page's
//! "each measured on the device before it ships"): AAC-LC, HE-AAC,
//! Vorbis, Opus in its three modes, FLAC and WMA 2, each on a committed fixture.
//!
//! Each decode is integer only, so its PCM is the same bits on the PC, in
//! the emulator and on the PXA270: the hash of every sample it puts out is
//! held to the PC's ([`EXPECT`], pinned by this crate's host test), then
//! the whole fixture is decoded again, timed. Ticks a run against the
//! sound's own length ([`Fixture::seconds`]) is the share of the CPU the
//! player's decoding of that codec takes at this clock.
//!
//! The containers are walked in place (ADTS frames, Ogg pages handed to
//! the decoders as pieces, FLAC frames by their sync), as the player
//! does, so the times are the decoders' alone plus a scan of the bytes.

/// One fixture: its name in the results, the file, its codec, its
/// length in samples a channel and its rate (so `seconds`).
pub struct Fixture {
    /// The result's name.
    pub name: &'static str,
    /// The file.
    pub file: &'static [u8],
    /// How it is decoded.
    pub codec: Codec,
    /// The samples a channel it puts out (with any pre-roll).
    pub frames: u32,
    /// The rate they are put out at.
    pub rate: u32,
}

impl Fixture {
    /// The sound's length.
    #[must_use]
    pub fn seconds(&self) -> f32 {
        self.frames as f32 / self.rate as f32
    }
}

/// The decoders.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Codec {
    /// AAC in ADTS (LC, or HE where SBR is present).
    Aac,
    /// Vorbis in Ogg.
    Vorbis,
    /// Opus in Ogg.
    Opus,
    /// FLAC.
    Flac,
    /// WMA 2, its packets alone.
    Wma,
}

macro_rules! data {
    ($krate:literal, $file:literal) => {
        include_bytes!(concat!("../../../lib/", $krate, "/data/", $file))
    };
}

/// The fixtures, the hashes of their PCM and their lengths (the host test
/// pins both).
pub const FIXTURES: [Fixture; 8] = [
    // Windows' encoder, AAC-LC stereo at 44.1 kHz
    Fixture {
        name: "aac_lc_44k",
        file: data!("aac", "mf44.aac"),
        codec: Codec::Aac,
        frames: EXPECT[0].1,
        rate: 44_100,
    },
    // Windows' encoder, HE-AAC stereo: SBR from a 22.05 kHz core
    Fixture {
        name: "aac_he_44k",
        file: data!("aac", "he44.aac"),
        codec: Codec::Aac,
        frames: EXPECT[1].1,
        rate: 44_100,
    },
    Fixture {
        name: "vorbis_q3",
        file: data!("vorbis", "stereo-q3.ogg"),
        codec: Codec::Vorbis,
        frames: EXPECT[2].1,
        rate: 44_100,
    },
    // Opus's three modes: CELT music, hybrid music, SILK wideband
    Fixture {
        name: "opus_celt_128k",
        file: data!("opus", "celt20-music-128k.opus"),
        codec: Codec::Opus,
        frames: EXPECT[3].1,
        rate: 48_000,
    },
    Fixture {
        name: "opus_hybrid_32k",
        file: data!("opus", "audio-music-32k.opus"),
        codec: Codec::Opus,
        frames: EXPECT[4].1,
        rate: 48_000,
    },
    Fixture {
        name: "opus_silk_24k",
        file: data!("opus", "silk-wb-stereo-24k.opus"),
        codec: Codec::Opus,
        frames: EXPECT[5].1,
        rate: 48_000,
    },
    Fixture {
        name: "flac_48k",
        file: data!("flac", "fixed48.flac"),
        codec: Codec::Flac,
        frames: EXPECT[6].1,
        rate: 48_000,
    },
    // Windows' encoder, WMA 2 stereo at 64 kbit/s
    Fixture {
        name: "wma2_64k",
        file: data!("wma", "win-44100-2-64.wma2"),
        codec: Codec::Wma,
        frames: EXPECT[7].1,
        rate: 44_100,
    },
];

/// Each fixture's PCM hash (FNV-1a over its samples, little-endian,
/// channels interleaved) and its samples a channel, as the PC decodes it.
pub const EXPECT: [(u32, u32); 8] = [
    (0xd671_d2d6, 22_528), // 0.511 s
    (0x06c0_ee01, 24_576), // 0.557 s
    (0x3db5_0513, 27_200), // 0.617 s
    (0xd1db_1150, 29_760), // 0.620 s
    (0x713f_254e, 29_760), // 0.620 s
    (0x80c0_7df1, 29_760), // 0.620 s
    (0xa97e_41c5, 19_200), // 0.400 s
    (0x34c8_4706, 49_152), // 1.115 s
];

/// Words of the shared arena (the player's: AAC's, Vorbis' and Opus' fit).
pub const ARENA: usize = 32_768;

const _: () = assert!(rp_aac::ARENA <= ARENA && rp_opus::ARENA <= ARENA && rp_wma::ROOM == ARENA);

/// The decoders, as the player holds them (one at a time in use): about
/// 29 KiB with their initial values. FLAC's block and the arena are all
/// zeros, held apart so they stay out of the loaded image.
pub struct Decoders {
    aac: rp_aac::Decoder,
    vorbis: rp_vorbis::Decoder,
    opus: rp_opus::Decoder,
    flac: rp_flac::Decoder,
    wma: rp_wma::Decoder,
    pcm: [[i16; 1152]; 2],
}

/// The zeroed memory the decoders work in: the shared arena and FLAC's
/// block.
pub struct Work {
    /// The shared arena.
    pub arena: [i32; ARENA],
    /// FLAC's block.
    pub block: rp_flac::Block,
}

impl Work {
    /// All zeros.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            arena: [0; ARENA],
            block: [[0; rp_flac::MAX_BLOCK]; rp_flac::MAX_CH],
        }
    }
}

impl Default for Work {
    fn default() -> Self {
        Self::new()
    }
}

impl Decoders {
    /// Fresh decoders.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            aac: rp_aac::Decoder::new(),
            vorbis: rp_vorbis::Decoder::new(),
            opus: rp_opus::Decoder::new(),
            flac: rp_flac::Decoder::new(),
            wma: rp_wma::Decoder::new(),
            pcm: [[0; 1152]; 2],
        }
    }
}

impl Default for Decoders {
    fn default() -> Self {
        Self::new()
    }
}

/// FNV-1a over 16-bit samples.
struct Hash(u32, u32);

impl Hash {
    fn add(&mut self, s: i16) {
        for b in s.to_le_bytes() {
            self.0 = (self.0 ^ u32::from(b)).wrapping_mul(0x0100_0193);
        }
    }
}

/// Decodes `f` whole: its PCM's hash and samples a channel, or `None` if
/// the decoder refused a frame.
pub fn decode(d: &mut Decoders, w: &mut Work, f: &Fixture) -> Option<(u32, u32)> {
    let mut h = Hash(0x811C_9DC5, 0);
    let arena = &mut w.arena[..];
    match f.codec {
        Codec::Aac => aac(d, arena, f.file, &mut h)?,
        Codec::Vorbis => vorbis(d, arena, f.file, &mut h)?,
        Codec::Opus => opus(d, arena, f.file, &mut h)?,
        Codec::Flac => flac(d, &mut w.block, f.file, &mut h)?,
        Codec::Wma => wma(d, arena, f.file, &mut h)?,
    }
    Some((h.0, h.1))
}

/// The PCM `n` samples a channel from `pcm` into the hash.
fn take(h: &mut Hash, pcm: &[[i16; 1152]; 2], ch: usize, n: usize) {
    for i in 0..n {
        for row in pcm.iter().take(ch) {
            h.add(row[i]);
        }
    }
    h.1 += n as u32;
}

fn aac(d: &mut Decoders, arena: &mut [i32], b: &[u8], h: &mut Hash) -> Option<()> {
    let mut at = 0;
    let mut started = false;
    while let Some((cfg, head, len)) = rp_aac::adts(&b[at..]) {
        if !started {
            d.aac.start(cfg);
            started = true;
        }
        d.aac.frame(arena, &b[at + head..at + len]).ok()?;
        let n = d.aac.config().frame_len();
        let ch = usize::from(cfg.channels);
        for i in 0..n {
            for c in 0..ch {
                h.add(d.aac.samples(c)[i]);
            }
        }
        h.1 += n as u32;
        at += len;
    }
    started.then_some(())
}

/// Ogg's packets, each as the pieces it lies in across pages: `each`
/// takes a packet's pieces and its place in the stream.
/// What [`ogg`] calls for each packet: its pieces and its place.
type Each<'a> = dyn FnMut(&[&[u8]], usize) -> Option<()> + 'a;

fn ogg(b: &[u8], each: &mut Each) -> Option<()> {
    let mut parts: [&[u8]; 16] = [&[]; 16];
    let mut n = 0;
    let mut k = 0;
    let mut i = 0;
    while i + 27 <= b.len() {
        if &b[i..i + 4] != b"OggS" {
            return None;
        }
        let segs = usize::from(b[i + 26]);
        let lace = b.get(i + 27..i + 27 + segs)?;
        let mut body = i + 27 + segs;
        let mut from = body;
        for &l in lace {
            body += usize::from(l);
            if l < 255 {
                if n == parts.len() {
                    return None;
                }
                parts[n] = b.get(from..body)?;
                n += 1;
                each(&parts[..n], k)?;
                k += 1;
                n = 0;
                from = body;
            }
        }
        if from < body {
            if n == parts.len() {
                return None;
            }
            parts[n] = b.get(from..body)?;
            n += 1;
        }
        i = body;
    }
    Some(())
}

fn vorbis(d: &mut Decoders, arena: &mut [i32], b: &[u8], h: &mut Hash) -> Option<()> {
    let Decoders { vorbis: v, pcm, .. } = d;
    v.restart();
    ogg(b, &mut |p, k| {
        if k < 3 {
            return (v.header(arena, p).ok()? == (k == 2)).then_some(());
        }
        let made = v.frame(arena, p).ok()?;
        let mut from = 0;
        while from < made {
            let n = (made - from).min(1152);
            v.out16(arena, from, pcm, n);
            take(h, pcm, v.channels(), n);
            from += n;
        }
        Some(())
    })
}

fn opus(d: &mut Decoders, arena: &mut [i32], b: &[u8], h: &mut Hash) -> Option<()> {
    let Decoders { opus: o, pcm, .. } = d;
    o.restart();
    o.reset(arena);
    ogg(b, &mut |p, k| {
        if k < 2 {
            return (o.header(p).ok()? == (k == 1)).then_some(());
        }
        let made = o.packet(arena, p).ok()?;
        let mut from = 0;
        while from < made {
            let n = (made - from).min(1152);
            o.out16(arena, from, pcm, n);
            take(h, pcm, o.channels(), n);
            from += n;
        }
        Some(())
    })
}

fn flac(d: &mut Decoders, block: &mut rp_flac::Block, b: &[u8], h: &mut Hash) -> Option<()> {
    let (info, _) = rp_flac::info(b)?;
    let ch = usize::from(info.channels);
    d.flac.start(info);
    // the first frame: past the metadata blocks
    let mut at = 4;
    loop {
        let (last, _, len) = rp_flac::block_header(b.get(at..at + 4)?.try_into().ok()?);
        at += 4 + len as usize;
        if last {
            break;
        }
    }
    while let Some(s) = rp_flac::find_sync(b, at) {
        match d.flac.frame(block, &b[s..]) {
            rp_flac::Frame::Ok { len, samples } => {
                let mut from = 0;
                while from < samples {
                    let n = (samples - from).min(1152);
                    d.flac.out16(block, from, &mut d.pcm, n);
                    take(h, &d.pcm, ch, n);
                    from += n;
                }
                at = s + len;
            }
            rp_flac::Frame::Bad => return None,
            rp_flac::Frame::Need => break,
        }
    }
    Some(())
}

fn wma(d: &mut Decoders, arena: &mut [i32], b: &[u8], h: &mut Hash) -> Option<()> {
    const BLOCK: usize = 2_973;
    let setup = [0, 0x88, 0, 0, 0x0F, 0, 0, 0];
    let song = rp_wma::Config::new(0x161, 2, 44_100, 8_003, BLOCK, &setup)?;
    d.wma.start(arena, song);
    for packet in b.as_chunks::<BLOCK>().0 {
        for _ in 0..d.wma.packet(arena, packet) {
            if !d.wma.frame(arena) {
                return None;
            }
            for from in [0, 1024] {
                let pcm = d.pcm.each_mut().map(|c| &mut c[..]);
                d.wma.out16(arena, from, pcm, 1024);
                take(h, &d.pcm, 2, 1024);
            }
        }
    }
    Some(())
}

#[cfg(all(test, not(target_os = "none")))]
mod tests {
    use super::*;

    /// The PC's decode of every fixture: the hashes and lengths the X51v
    /// is held to.
    #[test]
    fn the_pcs_hashes_are_pinned() {
        // the decoders are large: a thread with room for them
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(pinned)
            .unwrap()
            .join()
            .unwrap();
    }

    fn pinned() {
        let mut d = std::boxed::Box::new(Decoders::new());
        let mut w = std::boxed::Box::new(Work::new());
        let mut got = std::vec::Vec::new();
        for f in &FIXTURES {
            let r = decode(&mut d, &mut w, f).unwrap_or_else(|| panic!("{} refused", f.name));
            // a second decode through the same decoder and arena is the
            // same sound (the X51v's run decodes each three times: AAC's
            // noise seed carried over from the last stream showed it)
            assert_eq!(decode(&mut d, &mut w, f), Some(r), "{} again", f.name);
            std::eprintln!(
                "{}: (0x{:08x}, {}), {:.3} s",
                f.name,
                r.0,
                r.1,
                r.1 as f32 / f.rate as f32
            );
            got.push(r);
        }
        assert_eq!(got, EXPECT.to_vec());
    }
}
