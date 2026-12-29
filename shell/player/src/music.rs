//! The music player's engine (R708 step 5, docs/research/music-player.md):
//! a song's bytes in, a piece at a time as the card gives them, its sound
//! out as stereo samples, as the sound's road asks for them. No file is
//! ever held whole and nothing is allocated: a window of the file, the
//! decoder (`rp-mp3`, ours), one frame's samples.
//!
//! Rule 0 (vendor way; ours; why it wins):
//! - **Windows Media Player Mobile** and the textbook player read ahead
//!   through the file system's cache from a thread of their own and decode
//!   on another. The X51v's OS has one loop, and the card's reads are
//!   ours to place.
//! - **Ours** is pulled, never pushed: the sound's road ([`Player::take`])
//!   says how many samples it can send now, a frame is decoded only then
//!   (26 ms of sound for about 2 ms of the processor), and the player
//!   says which bytes of the file it wants next ([`Player::wants`]), so
//!   the loop reads the card when it suits the loop, a window ahead. A tag
//!   at the song's start (an album picture of half a megabyte) is stepped
//!   over by its own length without being read.
//! - **A bad stretch** (a damaged file, junk between frames) costs its own
//!   length in silence, never the song: the decoder takes a frame only
//!   when the next one's header agrees, and a window with no frame in it
//!   is passed by.

use rp_audio::resample::{MAX_TAPS, OUT, Ratio};
use rp_decode_call::{Bytes, Codec, Op, Pieces, Reply};
use rp_mp3::{find_frame, id3v2_len, layer2};

/// One call of the decoders (os-slim F5: on the X51v a program of their
/// own, called from the sound thread; on the PC in place): through the
/// player's link, over its window, into its samples, the state they leave
/// kept in `ds`. A macro, not a method, so it borrows those four fields
/// alone and a caller holding another (the MP4's tables) can still call.
macro_rules! call {
    ($s:ident, $op:expr) => {
        decode($s.link, &$s.win, &mut $s.pcm, &mut $s.ds, $op)
    };
}

/// [`call!`]'s body: the reply, [`Reply::Lost`] when the link couldn't
/// make the call.
fn decode(
    link: rp_decode_call::Link,
    win: &[u8],
    pcm: &mut [[i16; 1152]; 2],
    ds: &mut rp_decode_call::State,
    op: Op,
) -> Reply {
    let mut c = rp_decode_call::Call::new(op, win, pcm);
    if !link(&mut c) {
        return Reply::Lost;
    }
    *ds = c.state;
    c.reply
}

/// The file's bytes held: a FLAC frame of 8,192 24-bit stereo samples
/// (ffmpeg's at 96 kHz) is about 30 KB, so any song's next frame is held
/// whole (R758); an MP3's 1,045 bytes at most.
pub const WINDOW: usize = 65_536;

/// The most read from the card at once (the loop's other work never waits
/// on a long read; the window is kept topped up by these).
pub const CHUNK: usize = 8192;

/// A live stream's cushion (R873, 2026-12-18: Spotify sounds bad on the
/// speaker too; today-0174: the stream ran dry 1,685 times in 133 s, each
/// a stretch of silence, the speaker's ring never short): the sound held
/// back at the start, and again after the stream ran dry, until this much
/// is in hand (ms).
///
/// Rule 0. Radio players and casting receivers keep a fixed buffer
/// (AirPlay 2 s, Chromecast and most players several seconds, set once);
/// one that plays each byte as it lands, as ours did, stutters at every
/// late packet. Ours starts small, so the first note and a skip come soon,
/// and learns the network: each time the stream runs dry the cushion grows
/// by [`LIVE_STEP_MS`], so a jittery Wi-Fi gets one short pause and then
/// plays clean, where a fixed buffer is either too short for it or too long
/// for a good one. The rate the PC's capture runs at against the X51v's
/// clock differs by parts per million: a cushion drains by it a second in
/// hours, so no rate nudging is needed.
///
/// What counts (kit e6f4914a, R873): the time in hand is the frames' own
/// (each ADTS frame is 1,024 samples: [`Player::live_ms`]), never bytes
/// over a bitrate guessed from the stream's first frame (a quiet start's
/// tiny frame read 500 ms where 60 were); and only the output running out
/// is a dry spell ([`Player::live_starved`], the speaker's ring nearly
/// empty, the headset more than a quarter second behind), never a take
/// that came short while the speaker's 743 ms ring was full: that had
/// held the stream, the ring was padded with silence, and the speaker ran
/// dry 7 times in 19 s on a clean network. It starts at a second: Wi-Fi's
/// ordinary jitter on the network (a 386 ms quiet in today-
/// e6f4914a-0001's first minute) is inside it from the first note.
pub const LIVE_START_MS: u32 = 1_000;
/// The cushion's growth at each time the stream ran dry (ms).
pub const LIVE_STEP_MS: u32 = 500;
/// The cushion's most (ms), and never past what the window holds.
pub const LIVE_MAX_MS: u32 = 2_400;

/// What a song's file is (R758), from its first bytes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// Not read yet.
    Unknown,
    /// MPEG audio, an ID3v2 tag first or not.
    Mp3,
    /// MPEG audio Layer II: a film's sound (ADR-0042 amendment A4).
    Mp2,
    /// AC-3: a film's sound too.
    Ac3,
    /// FLAC (`fLaC`).
    Flac,
    /// WAV (`RIFF` `WAVE`): PCM, 8, 16, 24 or 32 bits, G.711's two laws,
    /// Microsoft's ADPCM, GSM 6.10, or IMA ADPCM
    /// (voice notes; Windows Mobile's and a PC's recorders).
    Wav,
    /// MP4 audio (`ftyp`): AAC-LC by `rp-aac`, or Apple Lossless by
    /// `rp-alac`, from the track's sample table.
    M4a,
    /// Raw AAC in ADTS frames (`.aac`).
    Adts,
    /// Ogg Vorbis (`OggS`, its first packet `\x01vorbis`) by `rp-vorbis`.
    Ogg,
    /// Windows Media Audio 1 and 2 (`.wma`), its file by `rp-asf`.
    Wma,
}

/// A Windows Media song's place: its packets walked where they lie in the
/// window, the parts of a block moved together there.
#[derive(Clone, Copy)]
struct Wma {
    asf: rp_asf::Asf,
    walk: rp_asf::Walk,
    /// Parts of the file's header read.
    parts: usize,
    /// A block's bytes, a frame's samples, frames still in the last block.
    block: usize,
    frame: usize,
    frames: usize,
    /// The object being gathered: its size, its bytes still to come, and
    /// those at the window's place not decoded yet.
    size: u32,
    left: u32,
    got: usize,
    /// Samples to drop: the coding's first frames are no sound.
    lead: usize,
    early: usize,
    /// The song's end is told to the decoder.
    last: bool,
    /// A seek: the time wanted (ms), and the jumps it may still take.
    seek: Option<(u32, u8)>,
    /// A film's sound: blocks one after the other, no file about them.
    bare: bool,
}

const WMA0: Wma = Wma {
    asf: rp_asf::Asf::NONE,
    walk: rp_asf::Asf::NONE.walk(0),
    parts: 0,
    block: 0,
    frame: 0,
    frames: 0,
    size: 0,
    left: 0,
    got: 0,
    lead: 0,
    early: 2,
    last: false,
    seek: None,
    bare: false,
};

/// The window as the file it is a part of: what isn't held is noted.
struct Here<'a> {
    win: &'a [u8],
    start: u64,
    size: u64,
    /// The end of the bytes wanted that aren't held.
    miss: Option<u64>,
}

impl rp_asf::Source for Here<'_> {
    #[cfg_attr(target_os = "none", optimize(size))]
    fn read(&mut self, at: u64, out: &mut [u8]) -> bool {
        let end = at.saturating_add(out.len() as u64);
        let held = at
            .checked_sub(self.start)
            .and_then(|k| self.win.get(k as usize..)?.get(..out.len()));
        if let Some(b) = held {
            out.copy_from_slice(b);
            return true;
        }
        if end <= self.size {
            self.miss = Some(end);
        }
        false
    }
    fn size(&self) -> u64 {
        self.size
    }
}

/// An Ogg stream's place (R758): the window's `at` is always the page
/// holding the next packet's start, `seg` its first segment there.
#[derive(Clone, Copy)]
struct Ogg {
    /// The Vorbis stream's serial (pages of any other stream passed by).
    serial: Option<u32>,
    /// Headers read (three before audio).
    heads: u8,
    seg: usize,
    /// The file's place of the last page whose checksum passed: the pages
    /// up to it are not summed again for each of their packets.
    checked: Option<u64>,
    /// The granule of the next sample out.
    pos: u64,
    /// The granule of the stream's first sample and of its last (from its
    /// last page; 0 unknown).
    start: u64,
    total: u64,
    /// Samples a channel to drop at the start (a first page's granule
    /// short of its packets' samples: the encoder's priming).
    lead: u64,
    /// The first audio page counted (its lead or start found).
    counted: bool,
    /// The last page's granule read: 0 not yet, 1 reading the file's end,
    /// 2 done; and the page to come back to.
    tail: u8,
    back: u64,
    /// A seek's landing: the page holding the file's place `target` (or
    /// the stream's last) with a packet whole on it.
    seeking: bool,
    target: u64,
    /// The landing's last page passed (its file place), kept while the
    /// window fills.
    passed: Option<u64>,
    /// The stream's last packet was decoded: the song ends with its
    /// samples.
    last: bool,
    /// The stream is Opus (its first header `OpusHead`), not Vorbis.
    opus: bool,
}

const OGG0: Ogg = Ogg {
    serial: None,
    heads: 0,
    seg: 0,
    checked: None,
    pos: 0,
    start: 0,
    total: 0,
    lead: 0,
    counted: false,
    tail: 0,
    back: 0,
    seeking: false,
    target: 0,
    passed: None,
    last: false,
    opus: false,
};

/// The bytes of a file's end read for its last page's granule.
const OGG_TAIL: u64 = 16_384;
/// How far before a seek's place its page is looked for (pages are
/// typically 4 to 11 KB).
const OGG_BACK: u64 = 16_384;
/// Opus' samples decoded and dropped after a seek before the song plays
/// again (RFC 7845: 80 ms lets the decoder's state settle).
const OPUS_PREROLL: u64 = 3_840;
const _: () = assert!(rp_opus::ARENA <= 2 * 16_384, "Opus' arena is FLAC's block");

/// A packet gathered from the window ([`Player::ogg_gather`]).
enum Gather {
    /// Its pieces (window places), how many, the page and segment after
    /// it, and the granule of its page when it is that page's last packet
    /// (-1 otherwise) with the stream's end flag.
    Whole([(usize, usize); 8], usize, usize, usize, i64, bool),
    /// The window needs more of the file.
    Need,
    /// A page of another stream, or a fragment with no start: on from
    /// this page and segment.
    Skip(usize, usize),
    /// No page (or a bad one) here: found again from the next `OggS`.
    Lost,
}

/// The MP4 sample tables' entries held a batch at a time: sizes, chunk
/// offsets (four bytes, or eight in `co64`) and sample-to-chunk runs.
/// Small in tests, so a short song crosses batches.
const SIZES: usize = if cfg!(test) { 16 } else { 512 };
const CHUNKS: usize = if cfg!(test) { 4 } else { 128 };
const RUNS: usize = if cfg!(test) { 2 } else { 64 };

/// An MP4 table a batch is read from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Table {
    Sizes,
    Chunks,
    Runs,
}

/// An M4A's track (R758): where its sample tables are, the stream's
/// config, the edit that trims it, and the place being played.
#[derive(Clone, Copy, Default)]
struct M4a {
    /// The `moov` box's end (0: not entered yet).
    moov_end: u64,
    /// The track being walked is sound, and its tables are the ones kept.
    soun: bool,
    /// Which of `stsd`, `stsz`, `stco`, `stsc`, `mdhd` were found (bits).
    found: u8,
    movie_scale: u32,
    media_scale: u32,
    /// The track's edit: its length (the movie's scale) and its start in
    /// the media (the encoder's priming).
    edit: Option<(u64, u64)>,
    /// `stsz`: the one size (0: each its own), the count, the entries.
    fixed: u32,
    count: u32,
    sizes_at: u64,
    chunks: u32,
    chunks_at: u64,
    co64: bool,
    runs: u32,
    runs_at: u64,
    cfg: rp_aac::Config,
    /// The track is Apple Lossless (`rp-alac`), not AAC.
    alac: bool,
    /// Samples a channel in each of the track's samples: AAC's 1024, an
    /// ALAC track's frame (its last shorter).
    frame: u32,
    /// The sample decoded next, its chunk, the samples left in that
    /// chunk, its run in `stsc`, its place in the file.
    sample: u32,
    chunk: u32,
    left: u32,
    run: u32,
    off: u64,
    /// The first chunk has been begun.
    begun: bool,
    /// The source frames decoded (whole frames, priming included), and the
    /// trim: frames to drop at the start, the frame after the last kept.
    pos: u64,
    skip: u64,
    end: u64,
    /// A seek's landing sample (the one before the wanted, its overlap
    /// the wanted's start); its output dropped.
    target: Option<u32>,
    preroll: bool,
}

const FOUND_STSD: u8 = 1;
const FOUND_STSZ: u8 = 2;
const FOUND_STCO: u8 = 4;
const FOUND_STSC: u8 = 8;
const FOUND_ALL: u8 = 15;

/// A WAV's format and where its samples end.
#[derive(Clone, Copy, Default)]
struct Wav {
    channels: u8,
    bits: u8,
    align: u16,
    rate: u32,
    /// The file's place past the last sample (0: not found yet).
    end: u64,
    /// A coding in blocks: samples a channel in each of `align` bytes (0:
    /// PCM and the laws).
    per_block: u32,
    /// In blocks: the one at the window's place is part read.
    mid: bool,
    ima: rp_voice::ima::Reader,
    /// WAV's number for the coding.
    tag: u8,
    old: rp_voice::old::Reader,
}

/// The longest frame and the next one's header (MPEG-1 at 320 kbit/s and
/// 32 kHz is 1,441 bytes): the window's tail kept when no frame is found.
const TAIL: usize = 1448;

// AAC's arena (the core's and SBR's) is lent from FLAC's block, both rows
const _: () = assert!(rp_aac::ARENA <= 2 * rp_flac::MAX_BLOCK);

/// R763's equalizer's curves at 44.1 kHz (every song comes out at that
/// rate), three biquads each, Q28 (b0, b1, b2, a1, a2), computed offline
/// from the cookbook's shelves and peaks with the curve's highest boost
/// taken off the first stage, so none can clip: bass (a 100 Hz shelf,
/// +6 dB), treble (8 kHz shelf, +5 dB), vocal (120 Hz -3 dB, 2.5 kHz
/// +4 dB) and the speaker's (a 180 Hz high-pass sparing its cone, 450 Hz
/// +4 dB, a 6 kHz shelf +3 dB; R771 measures the X51v's own speaker to
/// fit it).
const EQS: [[[i32; 5]; 3]; 4] = [
    // bass
    [
        [135168831, -267100911, 131970377, -532320109, 263922905],
        [268435456, 0, 0, 0, 0],
        [268435456, 0, 0, 0, 0],
    ],
    // treble
    [
        [216569067, -143232410, 54138764, -93618474, 51850109],
        [268435456, 0, 0, 0, 0],
        [268435456, 0, 0, 0, 0],
    ],
    // vocal
    [
        [169022145, -334295723, 165314692, -529795516, 261452101],
        [287534642, -441963733, 184027984, -441963733, 203127170],
        [268435456, 0, 0, 0, 0],
    ],
    // speaker
    [
        [168396839, -336793679, 168396839, -527134800, 258872739],
        [272331552, -522472805, 251216939, -522472805, 255113036],
        [343491482, -321186300, 113560848, -207542364, 74972938],
    ],
];

/// [`Eq::set`]'s number for the X51v speaker's own curve (R763's speaker
/// tuning; the player's equalizer offers 1 to 3).
pub const SPEAKER_CURVE: u8 = 4;

/// A curve of [`EQS`] run on interleaved stereo, each channel's history
/// kept between blocks (and across songs: gapless stays seamless).
#[derive(Clone, Copy)]
pub struct Eq {
    curve: Option<usize>,
    /// Each stage's and channel's x1, x2, y1, y2.
    z: [[[i32; 4]; 2]; 3],
}

impl Eq {
    /// Flat: the sound as it is.
    pub const OFF: Self = Self {
        curve: None,
        z: [[[0; 4]; 2]; 3],
    };

    /// Curve `n` of [`EQS`] from 1 (0: off); its history from silence.
    pub fn set(&mut self, n: u8) {
        let c = usize::from(n).checked_sub(1).filter(|&c| c < EQS.len());
        if c != self.curve {
            *self = Self {
                curve: c,
                ..Self::OFF
            };
        }
    }

    /// Whether a curve is on.
    #[must_use]
    pub const fn on(&self) -> bool {
        self.curve.is_some()
    }

    /// `pcm` (stereo pairs) through the curve, held at full scale.
    #[inline(never)]
    pub fn run(&mut self, pcm: &mut [i16]) {
        let Some(c) = self.curve else { return };
        let curve = &EQS[c];
        for pair in pcm.as_chunks_mut::<2>().0 {
            for (ch, v) in pair.iter_mut().enumerate() {
                // 8 bits below the sample kept through every stage, each
                // result rounded: a 100 Hz shelf's poles sit so near the
                // unit circle that its feedback multiplies a truncation's
                // bias about 7000 times (a DC offset of whole dBs)
                let mut x = i32::from(*v) << 8;
                for (st, k) in curve.iter().enumerate() {
                    if k[1] == 0 && k[2] == 0 && k[3] == 0 && k[4] == 0 {
                        continue;
                    }
                    let z = &mut self.z[st][ch];
                    let acc = i64::from(k[0]) * i64::from(x)
                        + i64::from(k[1]) * i64::from(z[0])
                        + i64::from(k[2]) * i64::from(z[1])
                        - i64::from(k[3]) * i64::from(z[2])
                        - i64::from(k[4]) * i64::from(z[3]);
                    let y = ((acc + (1 << 27)) >> 28).clamp(-(1 << 30), 1 << 30) as i32;
                    *z = [x, z[0], y, z[2]];
                    x = y;
                }
                *v = ((x + 128) >> 8).clamp(-32768, 32767) as i16;
            }
        }
    }
}

/// A song being played.
pub struct Player {
    /// How the decoders are reached (os-slim F5: [`call!`]): their program
    /// on the X51v, loaded with the first song, in place on the PC.
    link: rp_decode_call::Link,
    /// The decoders' state after the last call.
    ds: rp_decode_call::State,
    ogg: Ogg,
    wma: Wma,
    m4a: M4a,
    /// The MP4 tables' batches held: the bytes as the file has them, the
    /// first entry's number and how many.
    sizes: [u8; 4 * SIZES],
    sizes_n: (u32, u32),
    chunk_offs: [u8; 4 * CHUNKS],
    chunks_n: (u32, u32),
    run_tab: [u8; 12 * RUNS],
    runs_n: (u32, u32),
    /// A batch wanted, and the one [`Self::wants`] gave room for.
    side: Option<(Table, u32)>,
    reading: Option<(Table, u32, usize)>,
    kind: Kind,
    /// While a FLAC's metadata blocks or a WAV's chunks are walked: the
    /// file's place of the next one's header.
    walk: Option<u64>,
    wav: Wav,
    /// A FLAC block's samples given out, of its whole.
    fpos: usize,
    flen: usize,
    /// The dither's generator (24 and 32-bit WAV).
    seed: u32,
    win: [u8; WINDOW],
    /// The window's bytes that are the file's, and the place decoded to.
    have: usize,
    at: usize,
    /// The file's place of the byte after the window's last, and its size.
    next: u64,
    size: u64,
    /// The tag at the file's start has been looked for.
    begun: bool,
    pcm: [[i16; 1152]; 2],
    /// The frame's samples made, how many were given out, its channels.
    made: usize,
    given: usize,
    channels: usize,
    rate: u32,
    /// Frames' worth of samples (a channel) given since the song's start.
    /// R763's gapless MP3: the encoder's priming still to skip, and the
    /// song's samples still to give before its padding (None: not known).
    gap_skip: u32,
    /// An AC-3 frame's second half comes next.
    second: bool,
    gap_left: Option<u64>,
    /// R1086: an MP3's whole length in samples and its table of places, as
    /// its first frame says them (0, and all zeros: it says none).
    counted: u64,
    toc: [u8; 100],
    /// R763's equalizer (Settings), on whatever road the sound takes.
    eq: Eq,
    /// R763's ReplayGain: the song's gain, Q12 (4096: as it is).
    gain: i32,
    played: u64,
    /// Frames the decoder could not make (the stream's first, bad data).
    skipped: u32,
    /// A live stream (its size unknown, [`Self::open`] with `u64::MAX`):
    /// held silent until the cushion is in hand ([`LIVE_START_MS`]).
    hold: bool,
    /// The cushion now (ms), and the times the stream ran dry mid-play.
    cushion: u32,
    rebuffers: u32,
    ended: bool,
    /// Any rate but 44.1 kHz: its conversion (R758; the mixer's measured
    /// windowed sinc, `rp_audio::resample`, so a song sounds the same on
    /// the speaker and a headset).
    conv: Option<Ratio>,
    /// The source frames the filter reads around the instant, a ring.
    hist: [[i16; 2]; HIST],
    /// Source frames put in the ring, and output frames made, since the
    /// song's start.
    pushed: u64,
    out_n: u64,
    /// The source's frames, once its last was decoded.
    src_end: Option<u64>,
    /// The conversion has given its last frame.
    drained: bool,
    /// The file's place of the music's first byte (past an ID3 tag,
    /// FLAC's metadata, WAV's chunks before its data), once found: where
    /// a seek counts from (R756).
    body: u64,
    /// The first MP3 frame's bit rate (a seek's length estimate).
    bitrate: u32,
    /// A FLAC seek waits for its first frame, whose header says where it
    /// truly landed.
    landed: bool,
}

/// The ring of source frames: the filter's two wings at 96 kHz (22 taps
/// each) fit with room.
const HIST: usize = 64;
const _: () = assert!(2 * rp_audio::resample::MAX_TAPS + 2 <= HIST);

impl Default for Player {
    fn default() -> Self {
        Self::new()
    }
}

impl Player {
    /// No song.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            link: rp_decode_call::first_link(),
            ds: rp_decode_call::State::NONE,
            ogg: OGG0,
            wma: WMA0,
            m4a: M4a {
                moov_end: 0,
                soun: false,
                found: 0,
                movie_scale: 0,
                media_scale: 0,
                edit: None,
                fixed: 0,
                count: 0,
                sizes_at: 0,
                chunks: 0,
                chunks_at: 0,
                co64: false,
                runs: 0,
                runs_at: 0,
                cfg: rp_aac::Config {
                    rate_index: 0,
                    rate: 0,
                    channels: 0,
                    sbr: false,
                },
                alac: false,
                frame: 0,
                sample: 0,
                chunk: 0,
                left: 0,
                run: 0,
                off: 0,
                begun: false,
                pos: 0,
                skip: 0,
                end: 0,
                target: None,
                preroll: false,
            },
            sizes: [0; 4 * SIZES],
            sizes_n: (0, 0),
            chunk_offs: [0; 4 * CHUNKS],
            chunks_n: (0, 0),
            run_tab: [0; 12 * RUNS],
            runs_n: (0, 0),
            side: None,
            reading: None,
            kind: Kind::Unknown,
            walk: None,
            wav: Wav {
                channels: 0,
                bits: 0,
                align: 0,
                rate: 0,
                end: 0,
                per_block: 0,
                mid: false,
                ima: rp_voice::ima::Reader::new(),
                tag: 0,
                old: rp_voice::old::Reader::new(),
            },
            fpos: 0,
            flen: 0,
            seed: 0x9E37_79B9,
            win: [0; WINDOW],
            have: 0,
            at: 0,
            next: 0,
            size: 0,
            begun: false,
            pcm: [[0; 1152]; 2],
            made: 0,
            given: 0,
            channels: 2,
            rate: 0,
            played: 0,
            gain: 4096,
            eq: Eq::OFF,
            gap_skip: 0,
            second: false,
            gap_left: None,
            counted: 0,
            toc: [0; 100],
            skipped: 0,
            hold: false,
            cushion: LIVE_START_MS,
            rebuffers: 0,
            ended: true,
            conv: None,
            hist: [[0; 2]; HIST],
            pushed: 0,
            out_n: 0,
            src_end: None,
            drained: false,
            body: 0,
            bitrate: 0,
            landed: true,
        }
    }

    /// [`new`](Self:new) made straight into `m` (about 250 KB, the FLAC
    /// block the most: never on the stack).
    pub fn make(m: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(m, Player {
            link: rp_decode_call::first_link(),
            ds: rp_decode_call::State::NONE,
            ogg: OGG0,
            wma: WMA0,
            m4a: M4a {
                moov_end: 0,
                soun: false,
                found: 0,
                movie_scale: 0,
                media_scale: 0,
                edit: None,
                fixed: 0,
                count: 0,
                sizes_at: 0,
                chunks: 0,
                chunks_at: 0,
                co64: false,
                runs: 0,
                runs_at: 0,
                cfg: rp_aac::Config {
                    rate_index: 0,
                    rate: 0,
                    channels: 0,
                    sbr: false,
                },
                alac: false,
                frame: 0,
                sample: 0,
                chunk: 0,
                left: 0,
                run: 0,
                off: 0,
                begun: false,
                pos: 0,
                skip: 0,
                end: 0,
                target: None,
                preroll: false,
            },
            sizes: [0; 4 * SIZES],
            sizes_n: (0, 0),
            chunk_offs: [0; 4 * CHUNKS],
            chunks_n: (0, 0),
            run_tab: [0; 12 * RUNS],
            runs_n: (0, 0),
            side: None,
            reading: None,
            kind: Kind::Unknown,
            walk: None,
            wav: Wav {
                channels: 0,
                bits: 0,
                align: 0,
                rate: 0,
                end: 0,
                per_block: 0,
                mid: false,
                ima: rp_voice::ima::Reader::new(),
                tag: 0,
                old: rp_voice::old::Reader::new(),
            },
            fpos: 0,
            flen: 0,
            seed: 0x9E37_79B9,
            win: [0; WINDOW],
            have: 0,
            at: 0,
            next: 0,
            size: 0,
            begun: false,
            pcm: @each [0; 1152],
            made: 0,
            given: 0,
            channels: 2,
            rate: 0,
            played: 0,
            gain: 4096,
            eq: Eq::OFF,
            gap_skip: 0,
            second: false,
            gap_left: None,
            counted: 0,
            toc: [0; 100],
            skipped: 0,
            hold: false,
            cushion: LIVE_START_MS,
            rebuffers: 0,
            ended: true,
            conv: None,
            hist: [[0; 2]; HIST],
            pushed: 0,
            out_n: 0,
            src_end: None,
            drained: false,
            body: 0,
            bitrate: 0,
            landed: true,
        })
    }

    /// The song's ReplayGain (R763), Q12; 4096 plays it as it is.
    pub fn set_gain(&mut self, q12: i32) {
        self.gain = q12.clamp(256, 16384);
    }

    /// How the decoders are reached from now on (the X51v's link to their
    /// program, set once the player is made: os-slim F5).
    pub fn set_link(&mut self, link: rp_decode_call::Link) {
        self.link = link;
    }

    /// A song of `size` bytes from its start.
    pub fn open(&mut self, size: u64) {
        (self.have, self.at, self.next, self.size) = (0, 0, 0, size);
        (self.made, self.given, self.played, self.skipped) = (0, 0, 0, 0);
        (self.begun, self.rate, self.ended) = (false, 0, size == 0);
        (self.gap_skip, self.gap_left) = (0, None);
        (self.conv, self.pushed, self.out_n) = (None, 0, 0);
        (self.src_end, self.drained) = (None, false);
        (self.kind, self.walk, self.fpos, self.flen) = (Kind::Unknown, None, 0, 0);
        (self.body, self.bitrate) = (0, 0);
        (self.counted, self.toc) = (0, [0; 100]);
        (self.hold, self.cushion, self.rebuffers) = (size == u64::MAX, LIVE_START_MS, 0);
        self.m4a = M4a::default();
        (self.sizes_n, self.chunks_n, self.runs_n) = ((0, 0), (0, 0), (0, 0));
        (self.side, self.reading) = (None, None);
        self.ogg = OGG0;
        self.wma = WMA0;
        // (a program loaded later starts at its start too)
        self.ds = rp_decode_call::State::NONE;
        call!(self, Op::Restart);
    }

    /// The song's source frames (a channel), from its container: FLAC's
    /// count, WAV's data over its frame size, an MP3's own count (R1086),
    /// else its bytes over its first frame's bit rate (exact for a constant
    /// rate); 0 unknown.
    fn src_frames(&self) -> u64 {
        match self.kind {
            Kind::Flac if self.ds.flac.0.total > 0 => self.ds.flac.0.total,
            Kind::Wav if self.wav.align > 0 => {
                let blocks = self.wav.end.saturating_sub(self.body) / u64::from(self.wav.align);
                if self.wav.per_block > 0 {
                    blocks * u64::from(self.wav.per_block)
                } else {
                    blocks
                }
            }
            Kind::M4a => self.m4a.end.saturating_sub(self.m4a.skip),
            Kind::Ogg if self.ogg.total > 0 => self.ogg.total.saturating_sub(self.ogg.start),
            Kind::Mp3 if self.counted > 0 => self.counted,
            Kind::Wma => u64::from(self.wma.asf.length) * u64::from(self.rate) / 1000,
            // (a live stream has no length)
            _ if self.bitrate > 0 && self.size != u64::MAX => {
                self.size.saturating_sub(self.body) * 8 * u64::from(self.rate)
                    / u64::from(self.bitrate)
            }
            _ => 0,
        }
    }

    /// Whether the song plays within the standby clock (208 MHz, turbo
    /// off): its codec's share of the CPU measured on the X51v by the
    /// probe's codec bench at 624 MHz (boot/suite/src/codecs.rs, R758,
    /// 2026-12-13), three times that an upper bound at 208: MP3 8.5% (25%
    /// there), FLAC 2.1% (6%), WAV next to nothing; AAC-LC 17%, Vorbis 17%,
    /// Opus 11 to 28% and HE-AAC 44% (51 to 132% there) keep turbo, with
    /// Bluetooth's encoding and the screen's work beside them. A song not
    /// read yet counts as heavy.
    #[must_use]
    pub fn light(&self) -> bool {
        matches!(self.kind, Kind::Mp3 | Kind::Flac | Kind::Wav)
    }

    /// The song's whole length in seconds (0 until its first frame).
    #[must_use]
    pub fn secs(&self) -> u32 {
        if self.rate == 0 {
            return 0;
        }
        (self.src_frames() / u64::from(self.rate)) as u32
    }

    /// On to `part` thousandths of the music (R756, the needle's place
    /// moved: a drag of the seek bar or the D-pad held): the file's place
    /// found from the music's own span (a WAV's on a frame's edge), the
    /// window refilled from there, the decoders and the conversion begun
    /// again (MP3 and FLAC find their next frame by its sync, proved by its
    /// CRC), and the seconds played counted from the place. `false` before
    /// the song's first frame, when there is nowhere yet to count from.
    pub fn seek(&mut self, part: u16) -> bool {
        if !self.begun || self.walk.is_some() || self.rate == 0 {
            return false;
        }
        let part = u64::from(part.min(999));
        if self.kind == Kind::M4a {
            return self.m4a_seek(part);
        }
        if self.kind == Kind::Wma {
            return self.wma_seek(part);
        }
        if self.kind == Kind::Ogg && !self.ogg_ready() {
            return false;
        }
        let end = match self.kind {
            Kind::Wav => self.wav.end,
            _ => self.size,
        };
        let span = end.saturating_sub(self.body);
        // R1086: an MP3 with its table of places goes by it (by bytes
        // alone a variable bit rate landed up to 2.3 s from the time shown,
        // The Dance, and its lyrics with it)
        let mut to = self.body
            + if self.kind == Kind::Mp3 && self.toc[99] > 0 {
                let (k, r) = ((part / 10) as usize, part % 10);
                let place = |k: usize| self.toc.get(k).map_or(256, |&b| u64::from(b));
                span * (place(k) * (10 - r) + place(k + 1) * r) / 2560
            } else {
                span * part / 1000
            };
        if self.kind == Kind::Wav && self.wav.align > 0 {
            // a frame's edge, or an ADPCM block's (each starts afresh)
            let a = u64::from(self.wav.align);
            to = self.body + (to - self.body) / a * a;
            self.wav.mid = false;
        }
        self.skip_to(to);
        call!(self, Op::Mp3Reset);
        // a seek's place is a guess by bytes: no gapless count holds
        (self.gap_skip, self.gap_left) = (0, None);
        (self.made, self.given, self.fpos, self.flen) = (0, 0, 0, 0);
        (self.pushed, self.out_n, self.src_end, self.drained) = (0, 0, None, false);
        self.hist = [[0; 2]; HIST];
        self.ended = false;
        self.played = self.src_frames() * part / 1000 * u64::from(OUT) / u64::from(self.rate);
        self.landed = self.kind != Kind::Flac;
        if self.kind == Kind::Ogg {
            // counted again from the granule of the page it lands on
            call!(
                self,
                if self.ogg.opus {
                    Op::OpusReset
                } else {
                    Op::VorbisReset
                }
            );
            (self.ogg.seg, self.ogg.checked, self.ogg.lead) = (0, None, 0);
            (self.ogg.seeking, self.ogg.last) = (true, false);
            // read from a little before the place, to land on the page
            // holding it
            (self.ogg.target, self.ogg.passed) = (to, None);
            self.skip_to(to.saturating_sub(OGG_BACK).max(self.body));
        }
        true
    }

    /// What the song's file is (known once its first bytes are read).
    #[must_use]
    pub const fn kind(&self) -> Kind {
        self.kind
    }

    /// The file's place of the window's first byte.
    fn win_start(&self) -> u64 {
        self.next - self.have as u64
    }

    /// On to the file's place `to`: within the window, or past it unread
    /// (a cover, a tag, a chunk the player has no use for).
    fn skip_to(&mut self, to: u64) {
        let start = self.win_start();
        if to < self.next && to >= start {
            self.at = (to - start) as usize;
        } else {
            (self.have, self.at) = (0, 0);
            self.next = to.min(self.size);
        }
    }

    /// The file's place wanted next and the room for it, or `None` while
    /// the window holds enough (or the file is all read). The caller reads
    /// up to the room's length from that place and says how much it got
    /// ([`Self::got`]).
    pub fn wants(&mut self) -> Option<(u64, &mut [u8])> {
        if self.ended {
            return None;
        }
        // an MP4 table's next batch first: into its own few kilobytes, the
        // window (the music read ahead) untouched
        if let Some((t, first)) = self.side {
            let m = self.m4a;
            let (at, width, cap, total, buf): (u64, usize, usize, u32, &mut [u8]) = match t {
                Table::Sizes => (m.sizes_at, 4, SIZES, m.count, &mut self.sizes),
                Table::Chunks => (
                    m.chunks_at,
                    if m.co64 { 8 } else { 4 },
                    CHUNKS * 4 / if m.co64 { 8 } else { 4 },
                    m.chunks,
                    &mut self.chunk_offs,
                ),
                Table::Runs => (m.runs_at, 12, RUNS, m.runs, &mut self.run_tab),
            };
            let n = (total.saturating_sub(first) as usize).min(cap);
            let pos = at + u64::from(first) * width as u64;
            if n == 0 || pos + (n * width) as u64 > self.size {
                self.ended = true;
                return None;
            }
            self.side = None;
            self.reading = Some((t, first, n));
            return Some((pos, &mut buf[..n * width]));
        }
        if self.next >= self.size {
            return None;
        }
        // Topped up a chunk at a time while a chunk's room is free.
        if self.have - self.at > WINDOW - CHUNK {
            return None;
        }
        // Moved down only when the tail can't take a chunk.
        if WINDOW - self.have < CHUNK {
            self.win.copy_within(self.at..self.have, 0);
            self.have -= self.at;
            self.at = 0;
        }
        let room = (WINDOW - self.have)
            .min(CHUNK)
            .min(usize::try_from(self.size - self.next).unwrap_or(CHUNK));
        Some((self.next, &mut self.win[self.have..self.have + room]))
    }

    /// One feed from the song cache (R779 M1b): the place the player wants
    /// served from RAM; `None` when it wants nothing, else the bytes given.
    /// An empty read is the file's end to the player, so it is given only
    /// at the end: a place not read yet (a jump: an OGG's length at the
    /// file's end, a seek) is nothing this round, the cache reading it next
    /// (os-0030's crash: the OGG's end served empty, the player cut the
    /// file there and its length scan read an empty window).
    pub fn fed_from(&mut self, cache: &mut crate::songcache::SongCache<'_>) -> Option<usize> {
        let (at, room) = self.wants()?;
        let got = cache.serve(at, room);
        if got > 0 || at >= cache.size() {
            self.got(got);
        }
        Some(got)
    }

    /// `n` bytes were read into [`Self::wants`]' room (0: the card gave
    /// none; the song ends there rather than wait for ever).
    pub fn got(&mut self, n: usize) {
        if let Some((t, first, count)) = self.reading.take() {
            let width = match t {
                Table::Sizes => 4,
                Table::Chunks if self.m4a.co64 => 8,
                Table::Chunks => 4,
                Table::Runs => 12,
            };
            if n < count * width {
                // the card gave less than the table holds: the song ends
                self.ended = true;
                return;
            }
            let held = (first, count as u32);
            match t {
                Table::Sizes => self.sizes_n = held,
                Table::Chunks => self.chunks_n = held,
                Table::Runs => self.runs_n = held,
            }
            return;
        }
        let n = n.min(WINDOW - self.have);
        if n == 0 {
            self.size = self.next;
        }
        self.have += n;
        self.next += n as u64;
        if !self.begun && (self.have >= rp_flac::HEAD || self.next >= self.size) {
            self.begun = true;
            let b = &self.win[..self.have];
            if rp_flac::is_flac(b) {
                // FLAC: its info, then its metadata walked by length
                self.kind = Kind::Flac;
                match rp_flac::info(b) {
                    Some((info, last)) if info.channels <= 2 => {
                        call!(self, Op::FlacStart(info));
                        let past = rp_flac::HEAD as u64;
                        if last {
                            self.body = past;
                            self.skip_to(past);
                        } else {
                            self.walk = Some(past);
                        }
                    }
                    _ => self.ended = true,
                }
            } else if b.len() >= 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WAVE" {
                self.kind = Kind::Wav;
                self.wav = Wav::default();
                self.walk = Some(12);
            } else if b.len() >= 4 && &b[..4] == b"OggS" {
                self.kind = Kind::Ogg;
            } else if b.len() >= 8 && &b[4..8] == b"ftyp" {
                // MP4: its boxes walked to the sound track's tables
                self.kind = Kind::M4a;
                self.walk = Some(0);
            } else if rp_asf::Asf::is(b) {
                self.kind = Kind::Wma;
                self.walk = Some(rp_asf::FIRST);
            } else if let Some(sound) = rp_asf::Sound::noted(b) {
                // (a film's: it starts anywhere, so its first frame, half of
                // the one before it, is dropped with the coding's own lead)
                self.kind = Kind::Wma;
                self.wma.bare = true;
                self.wma.asf.sound = Some(sound);
                self.ended = !self.wma_begin(&sound);
                self.body = rp_asf::HEAD as u64;
                self.at = rp_asf::HEAD;
            } else if rp_aac::adts(b).is_some() {
                self.kind = Kind::Adts;
            } else {
                self.kind = Kind::Mp3;
                // An ID3v2 tag: stepped over by its own length, unread.
                let tag = id3v2_len(b) as u64;
                self.body = tag;
                if tag > 0 {
                    self.skip_to(tag);
                }
            }
        }
    }

    /// Up to `out.len() / 2` stereo samples (left, right; a mono song on
    /// both) into `out`: how many pairs. Fewer than asked, with the song
    /// not [ended](Self:ended): the window needs the file's next bytes
    /// ([`Self::wants`]).
    pub fn take(&mut self, out: &mut [i16]) -> usize {
        let live = self.size == u64::MAX;
        if live && self.hold {
            if self.live_ms() < self.cushion {
                return 0;
            }
            self.hold = false;
        }
        let mut n = 0;
        let g = self.gain;
        for pair in out.as_chunks_mut::<2>().0 {
            let Some(s) = self.next_out() else {
                break;
            };
            *pair = if g == 4096 {
                s
            } else {
                // the song's ReplayGain, held at full scale
                s.map(|v| ((i32::from(v) * g) >> 12).clamp(-32768, 32767) as i16)
            };
            n += 1;
        }
        self.eq.run(&mut out[..2 * n]);
        self.played += n as u64;
        n
    }

    /// A live stream's sound in hand, not yet played (ms): its bytes at
    /// its bit rate (128 kbit/s until the first frame says).
    /// The sound in hand (ms): ADTS's whole frames in the window counted
    /// from their headers (1,024 samples each, exactly), other streams'
    /// bytes at their bit rate; and the samples decoded and not yet
    /// given. With it, the bytes a frame takes on average in the window
    /// (0: none counted).
    #[inline(never)]
    fn in_hand(&self) -> (u32, u32) {
        let decoded = {
            let left = (self.made - self.given) + (self.flen - self.fpos);
            let r = if self.rate > 0 { self.rate } else { 44_100 };
            (left as u64 * 1000 / u64::from(r)) as u32
        };
        // (before its first frame is decoded, a stream that starts with an
        // ADTS header is counted as one)
        let adts = self.kind == Kind::Adts
            || (self.rate == 0 && rp_aac::adts(&self.win[self.at..self.have]).is_some());
        if adts {
            let (mut at, mut frames, mut rate) = (self.at, 0u64, 0u32);
            while let Some((cfg, _, len)) = self.win.get(at..self.have).and_then(rp_aac::adts) {
                if len == 0 || at + len > self.have {
                    break;
                }
                (at, frames, rate) = (at + len, frames + 1, cfg.rate);
            }
            if rate > 0 {
                let ms = frames * rp_aac::FRAME as u64 * 1000 / u64::from(rate);
                let per = ((at - self.at) as u64 / frames) as u32;
                return (decoded + ms as u32, per);
            }
        }
        let bytes = (self.have - self.at) as u64;
        let bps = self.live_bps();
        (
            decoded + u32::try_from(bytes * 8_000 / bps).unwrap_or(u32::MAX),
            0,
        )
    }

    /// A live stream's sound in hand now (ms).
    #[must_use]
    pub fn live_ms(&self) -> u32 {
        self.in_hand().0
    }

    /// A live stream can give `ms` of sound now, whole (that much in hand,
    /// and its cushion if held): what the speaker fills a part only with,
    /// so a part is never padded with silence while the rest is coming.
    #[must_use]
    pub fn live_ready(&self, ms: u32) -> bool {
        // (held, the cushion must be in hand too: the next take lets it go)
        let need = if self.hold { ms.max(self.cushion) } else { ms };
        self.live_ms() >= need
    }

    /// The output ran out of a live stream's sound (the speaker's ring
    /// nearly empty, the headset well behind): held until a larger
    /// cushion is in hand. Nothing while held already, or not live.
    #[inline(never)]
    pub fn live_starved(&mut self) {
        if self.size != u64::MAX || self.hold || self.ended {
            return;
        }
        self.hold = true;
        self.rebuffers += 1;
        self.cushion = (self.cushion + LIVE_STEP_MS).min(self.cushion_most());
    }

    /// A live stream let go on after a pause: its cushion in hand first,
    /// as at its start. With that much kept it goes on at once; no dry
    /// spell of the stream's, so the cushion doesn't grow.
    pub const fn live_again(&mut self) {
        self.hold = self.size == u64::MAX && !self.ended;
    }

    /// The most cushion the window holds at this stream's rate (ms): its
    /// frames' measured size where counted.
    fn cushion_most(&self) -> u32 {
        let room = (WINDOW - 2 * CHUNK) as u64;
        let fits = match self.in_hand() {
            (_, per) if per > 0 && self.rate > 0 => {
                // frames that fit, each 1,024 samples at the stream's rate
                (room / u64::from(per) * rp_aac::FRAME as u64 * 1000
                    / u64::from(self.ds.aac.0.rate.max(1))) as u32
            }
            _ => {
                let bps = self.live_bps();
                (room * 8_000 / bps) as u32
            }
        };
        LIVE_MAX_MS.min(fits)
    }

    /// A live stream just opened starts with `ms` in hand: its source is no
    /// network ([`LIVE_START_MS`] is for one).
    pub const fn live_from(&mut self, ms: u32) {
        self.cushion = ms;
    }

    /// A live stream's bits a second: its samples' own size, its first
    /// frame's word, or a guess before that.
    fn live_bps(&self) -> u64 {
        if self.kind == Kind::Wav && self.wav.per_block == 0 && self.wav.align > 0 {
            u64::from(self.wav.align) * 8 * u64::from(self.wav.rate)
        } else if self.bitrate > 0 {
            u64::from(self.bitrate)
        } else {
            128_000
        }
        .max(1)
    }

    /// A live stream's cushion now (ms) and the times it ran dry mid-play.
    #[must_use]
    pub const fn cushion(&self) -> (u32, u32) {
        (self.cushion, self.rebuffers)
    }

    /// The equalizer's curve (R763): 0 off, 1 bass, 2 treble, 3 vocal.
    pub fn set_eq(&mut self, n: u8) {
        self.eq.set(n.min(3));
    }

    /// The next decoded frame of the source, as it is.
    fn next_src(&mut self) -> Option<[i16; 2]> {
        if self.given == self.made && !self.frame() {
            return None;
        }
        let s = [
            self.pcm[0][self.given],
            self.pcm[usize::from(self.channels == 2)][self.given],
        ];
        self.given += 1;
        Some(s)
    }

    /// The next output frame at 44.1 kHz: the source's own, or converted.
    fn next_out(&mut self) -> Option<[i16; 2]> {
        if self.rate == 0 && !self.frame() {
            return None;
        }
        let Some(r) = self.conv else {
            return self.next_src();
        };
        if self.drained {
            return None;
        }
        let (i, phase) = r.locate(self.out_n);
        if self.src_end.is_some_and(|end| i >= end) {
            self.drained = true;
            return None;
        }
        // every frame the right wing reads is in the ring (past the
        // source's end, silence)
        let need = i + r.taps() as u64 + 1;
        while self.pushed < need {
            let s = if self.src_end.is_some() {
                [0, 0]
            } else if let Some(s) = self.next_src() {
                s
            } else if self.ended && self.given == self.made {
                self.src_end = Some(self.pushed);
                [0, 0]
            } else {
                return None;
            };
            self.hist[(self.pushed % HIST as u64) as usize] = s;
            self.pushed += 1;
        }
        let (mut left, mut right) = ([0; MAX_TAPS], [0; MAX_TAPS]);
        r.coefs(phase, &mut left, &mut right);
        let mut acc = [0i32; 2];
        for k in 0..r.taps() {
            // before the song's start: silence
            let back = i
                .checked_sub(k as u64)
                .map(|j| self.hist[(j % HIST as u64) as usize]);
            let fwd = self.hist[((i + k as u64 + 1) % HIST as u64) as usize];
            for c in 0..2 {
                acc[c] +=
                    back.map_or(0, |b| i32::from(b[c])) * left[k] + i32::from(fwd[c]) * right[k];
            }
        }
        self.out_n += 1;
        let q = |a: i32| (Ratio::finish(a) >> 8).clamp(-32_768, 32_767) as i16;
        Some([q(acc[0]), q(acc[1])])
    }

    /// The next frame decoded into the samples; `false` when the window
    /// has none whole yet (or the song has ended).
    fn frame(&mut self) -> bool {
        if self.ended || !self.begun {
            return false;
        }
        match self.kind {
            Kind::Mp3 => self.mp3_frame(),
            Kind::Mp2 => self.mp2_frame(),
            Kind::Ac3 => self.ac3_frame(),
            Kind::Flac => self.flac_frame(),
            Kind::Wav => self.wav_frame(),
            Kind::M4a => self.m4a_frame(),
            Kind::Adts => self.adts_frame(),
            Kind::Ogg => self.ogg_frame(),
            Kind::Wma => self.wma_frame(),
            Kind::Unknown => false,
        }
    }

    /// The next MP3 frame.
    #[inline(never)]
    fn mp3_frame(&mut self) -> bool {
        // an ID3 tag before raw AAC (`.aac` files tagged): its first ADTS
        // header where the first MPEG frame was looked for
        if self.rate == 0 && rp_aac::adts(&self.win[self.at..self.have]).is_some() {
            self.kind = Kind::Adts;
            return self.adts_frame();
        }
        while !self.ended && self.begun {
            // the song given whole: its padding is never played
            if self.gap_left == Some(0) {
                self.ended = true;
                return false;
            }
            let all_read = self.next >= self.size;
            // AC-3, before any frame of ours: two headers of its own 16 bits
            // each say more than ours, so junk before them is no MP3.
            if self.rate == 0
                && let Some((at, _)) = rp_ac3::next_frame(&self.win[..self.have], self.at)
                && at < self.at + rp_ac3::LONGEST
            {
                (self.kind, self.at) = (Kind::Ac3, at);
                return self.ac3_frame();
            }
            let found = find_frame(&self.win[..self.have], self.at);
            // Layer II, before any frame of ours: known by its next header.
            if self.rate == 0
                && let Some((at, _)) = layer2::next_frame(&self.win[..self.have], self.at)
                && found.is_none_or(|(start, _)| at < start)
            {
                (self.kind, self.at) = (Kind::Mp2, at);
                return self.mp2_frame();
            }
            let Some((start, h)) = found else {
                // No frame with its follower in what is held: junk, or a
                // frame cut by the window's end.
                if all_read {
                    // The last frame has no follower to agree with it.
                    if !self.last_frame() {
                        self.ended = true;
                    }
                    return !self.ended;
                }
                // Junk is let go as it is found, all but the tail a frame
                // cut by the window's end could start in: the window then
                // asks for more ([`Self::wants`]) however little it holds.
                let tail = if self.rate == 0 {
                    rp_ac3::LONGEST + rp_ac3::HEAD
                } else {
                    TAIL
                };
                self.at = self.at.max(self.have.saturating_sub(tail));
                return false;
            };
            let end = start + h.len();
            if end > self.have {
                if all_read {
                    self.ended = true;
                }
                return false;
            }
            self.at = end;
            if self.bitrate == 0 {
                // R763: a LAME (Xing or Info) tag frame first: silence,
                // never played; its delay and padding make the song's edges
                if let Some(g) = rp_mp3::Gapless::of(&self.win[start..end], &h) {
                    let per = if h.version == rp_mp3::Version::Mpeg1 {
                        1152
                    } else {
                        576
                    };
                    (self.gap_skip, self.gap_left) = g.edges(per);
                    self.counted = self.gap_left.unwrap_or(0);
                    if let Some(t) = g.toc.and_then(|k| self.win.get(start + k..start + k + 100)) {
                        self.toc.copy_from_slice(t);
                    }
                    continue;
                }
                self.bitrate = h.bitrate;
            }
            if let Reply::Mp3(Some(m)) = call!(self, Op::Mp3Frame(Bytes::span(start..end))) {
                (self.made, self.given) = (m.samples, 0);
                self.took(m.channels, m.rate);
                if self.gap_skip > 0 {
                    let d = (self.gap_skip as usize).min(self.made);
                    self.given = d;
                    self.gap_skip -= d as u32;
                }
                if let Some(left) = self.gap_left {
                    let have = (self.made - self.given) as u64;
                    self.made = self.given + have.min(left) as usize;
                    self.gap_left = Some(left.saturating_sub(have));
                }
                if self.given == self.made {
                    continue;
                }
                return true;
            }
            self.skipped += 1;
        }
        false
    }

    /// The next Layer II frame: taken once the header after it is there to
    /// agree, or as the stream's last.
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn mp2_frame(&mut self) -> bool {
        while !self.ended {
            let b = &self.win[..self.have];
            let last = self.next >= self.size;
            let found = layer2::next_frame(b, self.at).or_else(|| {
                let whole = |f: &(usize, layer2::Header)| f.0 + f.1.len() <= b.len();
                layer2::find_frame(b, self.at)
                    .filter(whole)
                    .filter(|_| last)
            });
            let Some((start, h)) = found else {
                self.ended = last;
                let tail = self.have.saturating_sub(layer2::LONGEST + 4);
                self.at = self.at.max(tail);
                return false;
            };
            self.at = start + h.len();
            self.bitrate = h.bitrate;
            if let Reply::Mp3(Some(m)) = call!(self, Op::Mp3Frame(Bytes::span(start..self.at))) {
                (self.made, self.given) = (m.samples, 0);
                self.took(m.channels, m.rate);
                return true;
            }
            self.skipped += 1;
        }
        false
    }

    /// The next half of an AC-3 frame: the frame taken as Layer II's, and
    /// let go with its second half.
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn ac3_frame(&mut self) -> bool {
        while !self.ended {
            let b = &self.win[..self.have];
            let last = self.next >= self.size;
            let second = core::mem::take(&mut self.second);
            let whole = |at: usize| {
                let h = rp_ac3::Header::parse(b.get(at..)?)?;
                (at + h.len() <= b.len()).then_some((at, h))
            };
            let found = if second {
                whole(self.at)
            } else {
                rp_ac3::next_frame(b, self.at)
                    .or_else(|| (self.at..b.len()).find_map(whole).filter(|_| last))
            };
            let Some((start, h)) = found else {
                self.ended = last;
                let tail = self.have.saturating_sub(rp_ac3::LONGEST + rp_ac3::HEAD);
                self.at = self.at.max(tail);
                return false;
            };
            let end = start + h.len();
            self.bitrate = h.bitrate;
            let made = call!(self, Op::Ac3Half(Bytes::span(start..end), second));
            let Reply::Mp3(Some(m)) = made else {
                self.at = end;
                self.skipped += 1;
                continue;
            };
            self.at = if second { end } else { start };
            self.second = !second;
            (self.made, self.given) = (m.samples, 0);
            self.took(m.channels, m.rate);
            return true;
        }
        false
    }

    /// `n` bytes at the file's place `at`, if the window holds them; else
    /// the window is let go up to `at` (so the next read brings it) and
    /// `None`. Past the file's end: the song ends.
    fn held(&mut self, at: u64, n: usize) -> Option<usize> {
        let start = self.win_start();
        if at < start {
            self.ended = true;
            return None;
        }
        if at + n as u64 > self.size {
            self.ended = true;
            return None;
        }
        if at + n as u64 > self.next {
            // what is before `at` is no longer wanted
            if at < self.next {
                self.at = (at - start) as usize;
            } else {
                self.skip_to(at);
            }
            return None;
        }
        Some((at - start) as usize)
    }

    /// A FLAC's metadata blocks stepped over by their lengths, to its first
    /// frame; `false` while the window needs more.
    fn flac_walk(&mut self) -> bool {
        while let Some(w) = self.walk {
            let Some(i) = self.held(w, 4) else {
                return false;
            };
            let h = [
                self.win[i],
                self.win[i + 1],
                self.win[i + 2],
                self.win[i + 3],
            ];
            let (last, _, len) = rp_flac::block_header(h);
            let next = w + 4 + u64::from(len);
            if last {
                self.walk = None;
                self.body = next;
                self.skip_to(next);
            } else {
                self.walk = Some(next);
            }
        }
        true
    }

    /// The next piece of a FLAC: the block's next samples, or the next
    /// frame decoded.
    #[inline(never)]
    fn flac_frame(&mut self) -> bool {
        if !self.flac_walk() {
            return false;
        }
        loop {
            if self.fpos < self.flen {
                let n = (self.flen - self.fpos).min(1152);
                let from = self.fpos;
                call!(
                    self,
                    Op::Out {
                        codec: Codec::Flac,
                        from,
                        n
                    }
                );
                self.fpos += n;
                (self.made, self.given) = (n, 0);
                let (ch, _, _) = self.ds.flac.1;
                let rate = self.ds.flac.0.rate;
                self.took(ch, rate);
                return true;
            }
            let all_read = self.next >= self.size;
            let Some(s) = rp_flac::find_sync(&self.win[..self.have], self.at) else {
                if all_read {
                    self.ended = true;
                } else {
                    // a sync's first byte may be the window's last
                    self.at = self.at.max(self.have.saturating_sub(1));
                }
                return false;
            };
            let frame = match call!(self, Op::FlacFrame(Bytes::span(s..self.have))) {
                Reply::Flac(f) => f,
                // the decoders not reached: the song ends
                _ => {
                    self.ended = true;
                    return false;
                }
            };
            match frame {
                rp_flac::Frame::Ok { len, samples } => {
                    self.at = s + len;
                    (self.fpos, self.flen) = (0, samples);
                    if !self.landed {
                        // counted from the frame's own place, not the guess
                        self.landed = true;
                        let rate = u64::from(self.rate.max(1));
                        self.played = self.ds.flac.2 * u64::from(OUT) / rate;
                    }
                }
                rp_flac::Frame::Need if !all_read && self.have - s < WINDOW - CHUNK => {
                    self.at = s;
                    return false;
                }
                // a frame cut by the file's end, past the window, or no
                // frame at all: looked for again a byte on
                rp_flac::Frame::Need | rp_flac::Frame::Bad => {
                    self.skipped += 1;
                    self.at = s + 1;
                    if all_read && rp_flac::find_sync(&self.win[..self.have], self.at).is_none() {
                        self.ended = true;
                        return false;
                    }
                }
            }
        }
    }

    /// A WAV's chunks walked to its samples: `fmt ` read, `data` begun,
    /// the rest stepped over; `false` while the window needs more.
    fn wav_walk(&mut self) -> bool {
        while let Some(w) = self.walk {
            let Some(i) = self.held(w, 8) else {
                return false;
            };
            let b = &self.win[i..i + 8];
            let id = [b[0], b[1], b[2], b[3]];
            let len = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
            match &id {
                b"fmt " => {
                    let Some(i) = self.held(w + 8, 16) else {
                        return false;
                    };
                    let f = &self.win[i..i + 16];
                    let le16 = |k: usize| u16::from_le_bytes([f[k], f[k + 1]]);
                    let tag = le16(0);
                    let mut wav = Wav {
                        channels: le16(2) as u8,
                        rate: u32::from_le_bytes([f[4], f[5], f[6], f[7]]),
                        align: le16(12),
                        bits: le16(14) as u8,
                        ..Wav::default()
                    };
                    let per = rp_voice::ima::samples_per_block(
                        usize::from(wav.align),
                        usize::from(wav.channels),
                    );
                    // integer PCM (1, or the extensible format's), mono or
                    // stereo, 8 to 32 bits; or IMA ADPCM, 4 bits, in blocks
                    // the window holds; anything else isn't played
                    let pcm = (tag == 1 || tag == 0xFFFE)
                        && matches!(wav.bits, 8 | 16 | 24 | 32)
                        && usize::from(wav.align)
                            == usize::from(wav.channels) * usize::from(wav.bits) / 8;
                    let old = rp_voice::old::Coding::of(tag).map_or(0, |c| {
                        c.samples(usize::from(wav.align), usize::from(wav.channels))
                    });
                    let law = matches!(tag, 6 | 7) && wav.align == u16::from(wav.channels);
                    if law {
                        wav.bits = 8;
                    }
                    let ima = tag == rp_voice::FORMAT
                        && wav.bits == 4
                        && per > 0
                        && usize::from(wav.align) <= WINDOW / 2;
                    let old = if usize::from(wav.align) <= WINDOW / 2 {
                        old
                    } else {
                        0
                    };
                    if ima || old > 0 {
                        wav.per_block = if ima { per } else { old } as u32;
                    }
                    wav.tag = tag as u8;
                    let ok = (pcm || law || ima || old > 0) && (1..=2).contains(&wav.channels);
                    if !ok {
                        self.ended = true;
                        return false;
                    }
                    self.wav = wav;
                    self.walk = Some(w + 8 + u64::from(len) + u64::from(len & 1));
                }
                b"data" if self.wav.align != 0 => {
                    let start = w + 8;
                    // a length of 0 or all ones: written while recording,
                    // the samples run to the file's end
                    self.wav.end = if len == 0 || len == u32::MAX {
                        self.size
                    } else {
                        (start + u64::from(len)).min(self.size)
                    };
                    self.walk = None;
                    self.body = start;
                    self.skip_to(start);
                }
                _ => self.walk = Some(w + 8 + u64::from(len) + u64::from(len & 1)),
            }
        }
        true
    }

    /// The next piece of a WAV's samples, as 16-bit (24 and 32-bit
    /// dithered, 8-bit centred and scaled).
    #[inline(never)]
    fn wav_frame(&mut self) -> bool {
        if !self.wav_walk() {
            return false;
        }
        let w = self.wav;
        let align = usize::from(w.align);
        let left = usize::try_from(w.end.saturating_sub(self.win_start() + self.at as u64))
            .unwrap_or(usize::MAX);
        if w.per_block > 0 {
            return self.ima_frame(left);
        }
        let n = ((self.have - self.at).min(left) / align).min(1152);
        if n == 0 {
            if left < align || self.next >= self.size {
                self.ended = true;
            }
            return false;
        }
        let per = usize::from(w.bits / 8);
        for i in 0..n {
            for c in 0..usize::from(w.channels) {
                let k = self.at + i * align + c * per;
                let b = &self.win[k..k + per];
                self.pcm[c][i] = match per {
                    1 if matches!(w.tag, 6 | 7) => rp_voice::old::law(w.tag == 7, b[0]),
                    1 => (i16::from(b[0]) - 128) << 8,
                    2 => i16::from_le_bytes([b[0], b[1]]),
                    _ => {
                        // the top 24 bits, then to 16 with TPDF dither
                        let s =
                            i32::from_le_bytes([b[per - 3], b[per - 2], b[per - 1], 0]) << 8 >> 8;
                        let tri = (self.rand() & 0xFF) as i32 - (self.rand() & 0xFF) as i32;
                        ((s + tri + 0x80) >> 8).clamp(-32_768, 32_767) as i16
                    }
                };
            }
        }
        self.at += n * align;
        (self.made, self.given) = (n, 0);
        self.took(usize::from(w.channels), w.rate);
        true
    }

    /// The next piece of an IMA ADPCM WAV: up to 1,152 samples a channel
    /// of the block at the window's place (a block holding more is read
    /// over several calls), the place moved past it once it is all given;
    /// `left` the data's bytes from the place.
    #[inline(never)]
    fn ima_frame(&mut self, left: usize) -> bool {
        let align = usize::from(self.wav.align);
        let channels = usize::from(self.wav.channels);
        if left < align || self.have - self.at < align {
            // a part block at the data's end isn't played
            if left < align || self.next >= self.size {
                self.ended = true;
            }
            return false;
        }
        if !self.wav.mid {
            self.wav.ima.start();
            self.wav.old.start();
            self.wav.mid = true;
        }
        let block = &self.win[self.at..self.at + align];
        let [l, r] = &mut self.pcm;
        let old = rp_voice::old::Coding::of(self.wav.tag.into());
        let n = if let Some(old) = old {
            let mut out = [&mut l[..], &mut r[..]];
            self.wav.old.piece(old, block, &mut out[..channels])
        } else if channels == 1 {
            self.wav.ima.piece(block, 1, &mut [&mut l[..]], 1152)
        } else {
            self.wav
                .ima
                .piece(block, 2, &mut [&mut l[..], &mut r[..]], 1152)
        };
        if n > 0 {
            (self.made, self.given) = (n, 0);
            self.took(channels, self.wav.rate);
            return true;
        }
        // the block given whole: on to the next (a fresh block always
        // gives its first piece, so this goes one deep)
        self.at += align;
        self.wav.mid = false;
        self.wav_frame()
    }

    /// An MP4's boxes walked to the sound track's tables: `moov`, `trak`,
    /// `edts`, `mdia`, `minf` and `stbl` entered, their leaves read (a
    /// few dozen bytes each), the rest stepped over unread (the cover art
    /// in `udta`, the music in `mdat` when `moov` comes after it); `false`
    /// while the window needs more.
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn m4a_walk(&mut self) -> bool {
        use rp_aac::mp4;
        while let Some(w) = self.walk {
            let m = &mut self.m4a;
            if m.found == FOUND_ALL && m.moov_end > 0 && w >= m.moov_end {
                self.walk = None;
                break;
            }
            if w + 8 > self.size {
                // the file ended before the track was found
                self.ended = true;
                return false;
            }
            let room = 16.min((self.size - w) as usize);
            let Some(i) = self.held_m4a(w, room) else {
                return false;
            };
            let Some((size, kind, h)) = mp4::header(&self.win[i..i + room]) else {
                self.ended = true;
                return false;
            };
            let size = if size == 0 { self.size - w } else { size };
            let body = w + h as u64;
            let next = w + size;
            let m = &mut self.m4a;
            // a leaf's body wanted whole (capped: a sample entry's few
            // hundred bytes, never a table)
            let leaf = |len: u64| (size - h as u64).min(len) as usize;
            match &kind {
                b"moov" => {
                    m.moov_end = next;
                    self.walk = Some(body);
                }
                b"trak" => {
                    m.soun = false;
                    m.edit = None;
                    self.walk = Some(body);
                }
                b"edts" | b"mdia" | b"minf" | b"stbl" => self.walk = Some(body),
                b"mvhd" | b"mdhd" | b"hdlr" | b"elst" | b"stsd" | b"stsz" | b"stco" | b"co64"
                | b"stsc" => {
                    let n = leaf(if &kind == b"stsd" { 512 } else { 48 });
                    let Some(i) = self.held_m4a(body, n) else {
                        return false;
                    };
                    let b = &self.win[i..i + n];
                    let m = &mut self.m4a;
                    let mine = m.soun && m.found != FOUND_ALL;
                    match &kind {
                        b"mvhd" => m.movie_scale = mp4::time_header(b).map_or(0, |t| t.0),
                        b"hdlr" => {
                            m.soun = mp4::handler(b) == Some(*b"soun") && m.found == 0;
                        }
                        b"elst" => m.edit = mp4::edit(b),
                        b"mdhd" => m.media_scale = mp4::time_header(b).map_or(0, |t| t.0),
                        b"stsd" if mine => {
                            let alac = mp4::alac_cookie(b).and_then(|c| rp_alac::Config::parse(&c));
                            match (mp4::sample_entry(b), alac) {
                                (Some(cfg), _) => {
                                    (m.cfg, m.alac, m.frame) = (cfg, false, cfg.frame_len() as u32);
                                    m.found |= FOUND_STSD;
                                }
                                // Apple Lossless (R759): its own config's
                                // rate and channels
                                (None, Some(a)) => {
                                    m.cfg.rate = a.rate;
                                    m.cfg.channels = a.channels;
                                    (m.alac, m.frame) = (true, a.frame);
                                    m.found |= FOUND_STSD;
                                    call!(self, Op::AlacStart(a));
                                }
                                // AC-3, a refused profile, ALAC beyond
                                // stereo or 24 bits
                                _ => {
                                    self.ended = true;
                                    return false;
                                }
                            }
                        }
                        b"stsz" if mine => {
                            if let Some((fixed, count, e)) = mp4::sizes(b) {
                                (m.fixed, m.count, m.sizes_at) = (fixed, count, body + e as u64);
                                m.found |= FOUND_STSZ;
                            }
                        }
                        b"stco" | b"co64" if mine => {
                            if let Some((count, e)) = mp4::table(b) {
                                (m.chunks, m.chunks_at) = (count, body + e as u64);
                                m.co64 = &kind == b"co64";
                                m.found |= FOUND_STCO;
                            }
                        }
                        b"stsc" if mine => {
                            if let Some((count, e)) = mp4::table(b) {
                                (m.runs, m.runs_at) = (count, body + e as u64);
                                m.found |= FOUND_STSC;
                            }
                        }
                        _ => {}
                    }
                    self.walk = Some(next);
                }
                _ => self.walk = Some(next),
            }
        }
        // the track found: its decoder, its trim, its first chunk
        let m = &mut self.m4a;
        if m.count == 0 || m.chunks == 0 || m.runs == 0 || m.cfg.rate == 0 {
            self.ended = true;
            return false;
        }
        if !m.begun && m.sample == 0 && m.end == 0 {
            if !m.alac {
                let cfg = m.cfg;
                call!(self, Op::AacStart(cfg));
            }
            // the player's samples: HE-AAC's at its output rate
            let rate = u64::from(if m.alac { m.cfg.rate } else { m.cfg.out_rate() });
            let media = u64::from(m.media_scale.max(1));
            let whole = u64::from(m.count) * u64::from(m.frame);
            (m.skip, m.end) = match m.edit {
                Some((dur, start)) if m.movie_scale > 0 => {
                    let skip = start * rate / media;
                    let len = dur * rate / u64::from(m.movie_scale);
                    (skip, (skip + len).min(whole))
                }
                _ => (0, whole),
            };
            if m.end <= m.skip {
                (m.skip, m.end) = (0, whole);
            }
        }
        true
    }

    /// `n` bytes at the file's place `at`, from the window (MP4's boxes and
    /// samples are anywhere: a place before the window starts it again
    /// there, rather than end the song as a stream's would).
    fn held_m4a(&mut self, at: u64, n: usize) -> Option<usize> {
        if at < self.win_start() {
            (self.have, self.at) = (0, 0);
            self.next = at;
            return None;
        }
        self.held(at, n)
    }

    /// Entry `i` of an MP4 table's batch, or `None` with the batch that
    /// holds it wanted ([`Self::wants`] reads it).
    fn m4a_entry(&mut self, t: Table, i: u32) -> Option<u64> {
        let ((first, n), width, bytes): ((u32, u32), usize, &[u8]) = match t {
            Table::Sizes => (self.sizes_n, 4, &self.sizes),
            Table::Chunks => (
                self.chunks_n,
                if self.m4a.co64 { 8 } else { 4 },
                &self.chunk_offs,
            ),
            Table::Runs => (self.runs_n, 12, &self.run_tab),
        };
        if i >= first && i < first + n {
            let k = (i - first) as usize * width;
            let b = &bytes[k..k + width];
            return Some(match width {
                8 => u64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]),
                _ => u64::from(u32::from_be_bytes([b[0], b[1], b[2], b[3]])),
            });
        }
        self.side = Some((t, i));
        None
    }

    /// Run `r`'s first chunk (from 0) and its samples a chunk.
    fn m4a_run(&mut self, r: u32) -> Option<(u32, u32)> {
        let first = self.m4a_entry(Table::Runs, r)?;
        // the run's second word is the entry's next four bytes
        let (base, _) = self.runs_n;
        let k = (r - base) as usize * 12 + 4;
        let b = &self.run_tab[k..k + 4];
        let per = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
        Some(((first as u32).saturating_sub(1), per))
    }

    /// Sample `i`'s size.
    fn m4a_size(&mut self, i: u32) -> Option<u32> {
        if self.m4a.fixed > 0 {
            return Some(self.m4a.fixed);
        }
        self.m4a_entry(Table::Sizes, i).map(|s| s as u32)
    }

    /// The next sample begins its chunk: the chunk's place and samples.
    fn m4a_next_chunk(&mut self) -> Option<()> {
        let m = self.m4a;
        let c = if m.begun { m.chunk + 1 } else { 0 };
        if c >= m.chunks {
            self.ended = true;
            return None;
        }
        let mut run = m.run;
        while run + 1 < m.runs {
            let (first, _) = self.m4a_run(run + 1)?;
            if first > c {
                break;
            }
            run += 1;
        }
        let (_, per) = self.m4a_run(run)?;
        let off = self.m4a_entry(Table::Chunks, c)?;
        let m = &mut self.m4a;
        (m.chunk, m.run, m.left, m.off, m.begun) = (c, run, per, off, true);
        Some(())
    }

    /// The next MP4 sample decoded; its samples trimmed by the edit (the
    /// priming before the song, the padding after it).
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn m4a_frame(&mut self) -> bool {
        if !self.m4a_walk() {
            return false;
        }
        let frame = u64::from(self.m4a.frame);
        loop {
            // a packet's samples, 1152 at a time (ALAC's up to 4096 and
            // more, HE-AAC's 2048)
            if self.fpos < self.flen {
                let n = (self.flen - self.fpos).min(1152);
                let from = self.fpos;
                let rate = if self.m4a.alac {
                    call!(
                        self,
                        Op::Out {
                            codec: Codec::Alac,
                            from,
                            n
                        }
                    );
                    self.m4a.cfg.rate
                } else {
                    self.aac_out(n);
                    self.ds.aac.0.out_rate()
                };
                self.fpos += n;
                (self.made, self.given) = (n, 0);
                self.took(usize::from(self.m4a.cfg.channels), rate);
                return true;
            }
            if self.ended || self.m4a.sample >= self.m4a.count {
                self.ended = true;
                return false;
            }
            if self.m4a.left == 0 && self.m4a_next_chunk().is_none() {
                return false;
            }
            let m = self.m4a;
            if let Some(t) = m.target {
                // a seek: whole chunks before the landing passed by their
                // sample counts, then samples by their sizes
                if m.sample + m.left <= t {
                    self.m4a.sample += m.left;
                    self.m4a.left = 0;
                    continue;
                }
                if m.sample < t {
                    let Some(n) = self.m4a_size(m.sample) else {
                        return false;
                    };
                    let mm = &mut self.m4a;
                    (mm.off, mm.sample, mm.left) =
                        (mm.off + u64::from(n), mm.sample + 1, mm.left - 1);
                    continue;
                }
                self.m4a.target = None;
                self.m4a.pos = u64::from(t) * frame;
            }
            let Some(n) = self.m4a_size(m.sample) else {
                return false;
            };
            let n = n as usize;
            if n > WINDOW - CHUNK {
                // no AAC frame is that long, nor an ALAC one at 4096
                // samples (24-bit stereo uncoded is 24.6 KB): a broken
                // table, or an ALAC frame of 16384 uncoded
                self.ended = true;
                return false;
            }
            let Some(i) = self.held_m4a(m.off, n) else {
                return false;
            };
            let made = match call!(
                self,
                if m.alac {
                    Op::AlacFrame(Bytes::span(i..i + n))
                } else {
                    Op::AacFrame(Bytes::span(i..i + n))
                }
            ) {
                Reply::Alac(r) => r,
                Reply::Aac(r) => r
                    .map(|()| self.ds.aac.0.frame_len())
                    .map_err(|_| rp_alac::Bad::Broken),
                // the decoders not reached: the song ends
                _ => {
                    self.ended = true;
                    return false;
                }
            };
            // SBR found in a stream its config called LC (implicit, as a
            // copy from ADTS keeps it): its frames twice as long from the
            // first, the edit's places (the core's samples) with them
            if !m.alac && made.is_ok() && self.ds.aac.0.frame_len() as u32 > m.frame {
                let mm = &mut self.m4a;
                (mm.skip, mm.end, mm.pos) = (2 * mm.skip, 2 * mm.end, 2 * mm.pos);
                mm.frame *= 2;
            }
            let frame = u64::from(self.m4a.frame);
            // a frame not made is counted and heard as its length of
            // silence's place passed (ALAC's samples zeroed)
            let got = match made {
                Ok(k) => k as u64,
                Err(_) => {
                    self.skipped += 1;
                    if m.alac {
                        call!(self, Op::Silence(frame as usize));
                    }
                    frame
                }
            };
            let mm = &mut self.m4a;
            (mm.off, mm.sample, mm.left) = (mm.off + n as u64, mm.sample + 1, mm.left - 1);
            let pos = mm.pos;
            mm.pos += got;
            if core::mem::take(&mut mm.preroll) {
                continue;
            }
            // the frame's part inside the edit
            let (skip, end) = (mm.skip, mm.end);
            let from = skip.saturating_sub(pos).min(got) as usize;
            let to = end.saturating_sub(pos).min(got) as usize;
            if to <= from {
                if pos >= end {
                    self.ended = true;
                    return false;
                }
                continue;
            }
            (self.fpos, self.flen) = (from, to);
        }
    }

    /// An MP4 seek: the landing sample found by the tables as the song
    /// plays on (the sample before the wanted one decoded first, unheard,
    /// so the wanted one's overlap is whole).
    #[inline(never)]
    fn m4a_seek(&mut self, part: u64) -> bool {
        let m = &mut self.m4a;
        let frame = u64::from(m.frame.max(1));
        let want = (m.skip + (m.end - m.skip) * part / 1000) / frame;
        // AAC's frame before is decoded unheard for its overlap; ALAC's
        // packets stand alone
        let back = u32::from(!m.alac);
        let land = (want as u32)
            .saturating_sub(back)
            .min(m.count.saturating_sub(1));
        (m.sample, m.chunk, m.left, m.run, m.begun) = (0, 0, 0, 0, false);
        m.target = Some(land);
        m.preroll = land as u64 != want;
        call!(self, Op::AacReset);
        // the window starts again where the landing's chunk is
        (self.have, self.at, self.next) = (0, 0, 0);
        (self.made, self.given) = (0, 0);
        (self.fpos, self.flen) = (0, 0);
        (self.pushed, self.out_n, self.src_end, self.drained) = (0, 0, None, false);
        self.hist = [[0; 2]; HIST];
        self.ended = false;
        let start = (want * frame).max(m.skip) - m.skip;
        self.played = start * u64::from(OUT) / u64::from(self.rate);
        true
    }

    /// The window from the file's place `from`, as far as `end` to be read.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn wma_more(&mut self, from: u64, end: u64) -> bool {
        if end.saturating_sub(from) > (WINDOW - 2 * CHUNK) as u64 {
            // (no song's block, nor any part of its header, is that long)
            self.ended = true;
        } else {
            self.skip_to(from);
        }
        false
    }

    /// The window as a file.
    fn here(&self) -> Here<'_> {
        Here {
            win: &self.win[..self.have],
            start: self.win_start(),
            size: self.size,
            miss: None,
        }
    }

    /// A Windows Media file's header read to its first packet; `false` while
    /// the window needs more, or the song can't be played.
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn wma_walk(&mut self) -> bool {
        while let Some(at) = self.walk {
            let mut asf = self.wma.asf;
            let mut here = self.here();
            let part = asf.part(&mut here, at);
            if let Some(end) = here.miss {
                return self.wma_more(at, end);
            }
            self.wma.asf = asf;
            self.wma.parts += 1;
            self.ended = self.wma.parts > rp_asf::PARTS || part.is_err();
            if self.ended {
                return false;
            }
            self.walk = part.unwrap_or(None);
            if self.walk.is_some() {
                continue;
            }
            if !asf.sound.is_some_and(|s| self.wma_begin(&s)) {
                self.ended = true;
                return false;
            }
            self.wma.walk = asf.walk(0);
            self.body = self.wma.walk.place(&asf);
        }
        true
    }

    /// The decoder ready for `s`; false for a coding it hasn't.
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn wma_begin(&mut self, s: &rp_asf::Sound) -> bool {
        let mut setup = [0; 8];
        let own = s.setup.bytes();
        let n = own.len().min(setup.len());
        setup[..n].copy_from_slice(&own[..n]);
        self.wma.block = s.block as usize;
        let made = call!(
            self,
            Op::WmaStart(rp_decode_call::Wma {
                coding: s.coding,
                channels: s.channels,
                rate: s.rate,
                speed: s.speed,
                block: s.block,
                setup,
            })
        );
        let Reply::Size(Some(frame)) = made else {
            return false;
        };
        self.wma.early = s.early();
        (self.wma.frame, self.wma.lead) = (frame, s.early() * frame);
        // (a block that never fits would be waited for without end)
        s.block > 0 && s.block as usize <= WINDOW - 2 * CHUNK
    }

    /// The next samples of a Windows Media song: the last frame's, the last
    /// block's next frame, or the next block gathered from its packets.
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn wma_frame(&mut self) -> bool {
        if !self.wma_walk() {
            return false;
        }
        let Some(sound) = self.wma.asf.sound else {
            return false;
        };
        loop {
            if self.fpos < self.flen {
                let n = (self.flen - self.fpos).min(1152);
                let (codec, from) = (Codec::Wma, self.fpos);
                call!(self, Op::Out { codec, from, n });
                self.fpos += n;
                (self.made, self.given) = (n, 0);
                self.took(usize::from(sound.channels), sound.rate);
                return true;
            }
            self.ended |= self.wma.last && self.wma.frames == 0;
            if self.ended && self.wma.frames == 0 {
                // Lossless's last packet is read when no other follows.
                if self.wma.early > 0 || core::mem::replace(&mut self.wma.last, true) {
                    return false;
                }
                let none = Bytes::span(self.at..self.at);
                if let Reply::Size(Some(frames)) = call!(self, Op::WmaPacket(none)) {
                    self.wma.frames = frames;
                }
                self.ended = false;
                continue;
            }
            if self.wma.frames > 0 {
                let Reply::Size(made) = call!(self, Op::WmaFrame) else {
                    // the decoders not reached: the song ends
                    self.ended = true;
                    return false;
                };
                self.skipped += u32::from(made.is_none());
                let w = &mut self.wma;
                if made == Some(0) {
                    // (a packet that couldn't say how many it had)
                    w.frames = 0;
                    continue;
                }
                w.frames -= 1;
                (self.fpos, self.flen) = (w.lead.min(w.frame), w.frame);
                w.lead -= self.fpos;
                continue;
            }
            // a block whole, all of the object first where it was spread
            if self.wma.bare {
                self.wma.got = self.have - self.at;
                if self.wma.got < self.wma.block {
                    // (the rest of a block is none)
                    self.ended = self.next >= self.size;
                    if self.ended {
                        continue;
                    }
                    return false;
                }
            }
            let w = self.wma;
            if w.got >= w.block && (w.left == 0 || !sound.spread()) {
                let block = Bytes::span(self.at..self.at + w.block);
                let Reply::Size(Some(frames)) = call!(self, Op::WmaPacket(block)) else {
                    self.ended = true;
                    return false;
                };
                self.at += w.block;
                (self.wma.frames, self.wma.got) = (frames, w.got - w.block);
                continue;
            }
            if !self.wma_step(&sound) && !self.ended {
                return false;
            }
        }
    }

    /// One step through the packets: a piece of the sound joined to those of
    /// its object before it. `false`: the window needs more, or the song is
    /// over.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn wma_step(&mut self, sound: &rp_asf::Sound) -> bool {
        let (asf, mut walk) = (self.wma.asf, self.wma.walk);
        let place = walk.place(&asf);
        if self.wma.left == 0 {
            // (what is left of an object is no block)
            self.wma.got = 0;
            if place < self.win_start() || place > self.next {
                self.skip_to(place);
            } else {
                self.at = (place - self.win_start()) as usize;
            }
        }
        let from = self.win_start() + self.at as u64;
        let mut here = self.here();
        let met = walk.step(&asf, &mut here);
        if let Some(end) = here.miss {
            return self.wma_more(from, end);
        }
        let Some(met) = met else {
            self.ended = true;
            return false;
        };
        let Some(p) = met.filter(|p| p.stream == sound.number) else {
            self.wma.walk = walk;
            return true;
        };
        let end = p.at + u64::from(p.len);
        if end > self.next {
            // (a file cut short ends with its last whole piece)
            self.ended = end > self.size;
            return !self.ended && self.wma_more(from, end);
        }
        self.wma.walk = walk;
        let w = &mut self.wma;
        if p.from == 0 {
            if let Some((want, jumps)) = w.seek.take() {
                // told from its own time how far the guess was off
                let off = i64::from(want) - i64::from(p.time);
                let packets = off * i64::from(asf.count()) / i64::from(asf.length.max(1));
                let to = i64::from(p.packet) + packets;
                let to = to.clamp(0, i64::from(asf.count()) - 1) as u32;
                if jumps > 0 && to != p.packet {
                    (w.seek, w.walk) = (Some((want, jumps - 1)), asf.walk(to));
                    (w.left, w.got) = (0, 0);
                    return true;
                }
                // Lossless starts only where a block says it can (a bit of
                // its first byte); on to the next that does.
                let byte = (p.at - (self.next - self.have as u64)) as usize;
                if w.early == 0 && p.time > 0 && self.win[byte] & 8 == 0 {
                    w.seek = Some((want, 0));
                    (w.left, w.got) = (0, 0);
                    return true;
                }
                // The block's first whole frame is the one nearest its time,
                // and lacks the one before it: the sound is whole a frame on.
                let (rate, frame) = (u64::from(sound.rate.max(1)), w.frame as u64);
                let place = u64::from(p.time) * rate / 1000;
                if p.time > 0 {
                    w.lead = w.frame * w.early.min(1);
                    let first =
                        (place + frame / 2) / frame.max(1) + w.early.saturating_sub(1) as u64;
                    self.played = first * frame * u64::from(OUT) / rate;
                } else {
                    self.played = 0;
                }
            }
            (w.size, w.left, w.got) = (p.size, p.size, 0);
        } else if p.size != w.size || p.from != w.size - w.left {
            // the piece before it is lost, and the object with it
            (w.size, w.left, w.got) = (0, 0, 0);
            return true;
        }
        let at = (p.at - (self.next - self.have as u64)) as usize;
        let to = self.at + w.got;
        self.win.copy_within(at..at + p.len as usize, to);
        w.got += p.len as usize;
        w.left -= p.len;
        if w.left == 0 && w.got == w.size as usize {
            sound.settle(&mut self.win[self.at..self.at + w.got]);
        }
        true
    }

    /// A Windows Media seek: to the packet as far through the file, then
    /// nearer by the times found there (a rate that varies).
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn wma_seek(&mut self, part: u64) -> bool {
        call!(self, Op::WmaReset);
        let w = &mut self.wma;
        let (count, length) = (u64::from(w.asf.count()), u64::from(w.asf.length));
        w.walk = w.asf.walk((count * part / 1000) as u32);
        w.seek = Some(((length * part / 1000) as u32, 3));
        (w.frames, w.left, w.got, w.lead) = (0, 0, 0, w.early * w.frame);
        w.last = false;
        (self.made, self.given, self.fpos, self.flen) = (0, 0, 0, 0);
        (self.pushed, self.out_n, self.src_end, self.drained) = (0, 0, None, false);
        self.hist = [[0; 2]; HIST];
        self.ended = false;
        self.played = length * part / 1000 * u64::from(OUT) / 1000;
        // (the window's packets are not as the file has them any more)
        (self.have, self.at, self.next) = (0, 0, w.walk.place(&w.asf));
        true
    }

    /// The next Ogg Vorbis samples: the last packet's, or the next packet
    /// gathered from its pages and decoded (the three headers first, the
    /// file's last page read once for the song's length, a seek landed on
    /// a page's granule, the end cut at the last page's granule).
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn ogg_frame(&mut self) -> bool {
        loop {
            if self.fpos < self.flen {
                let n = (self.flen - self.fpos).min(1152);
                let (from, opus) = (self.fpos, self.ogg.opus);
                let codec = if opus { Codec::Opus } else { Codec::Vorbis };
                call!(self, Op::Out { codec, from, n });
                let (ch, rate) = if opus {
                    (self.ds.opus.1, self.ds.opus.2)
                } else {
                    (self.ds.vorbis.1, self.ds.vorbis.2)
                };
                self.fpos += n;
                (self.made, self.given) = (n, 0);
                self.took(ch, rate);
                return true;
            }
            if self.ogg.last {
                self.ended = true;
                return false;
            }
            let all_read = self.next >= self.size;
            if self.ogg.tail == 1 {
                if !self.ogg_tail(all_read) {
                    return false;
                }
                continue;
            }
            if self.ogg.seeking {
                if !self.ogg_land(all_read) {
                    return false;
                }
                continue;
            }
            match self.ogg_gather() {
                Gather::Need => {
                    if all_read {
                        // the file ends inside a page
                        self.ended = true;
                        return false;
                    }
                    if self.have - self.at > WINDOW - CHUNK {
                        // a packet longer than the window: passed by
                        self.ogg_lost();
                        continue;
                    }
                    return false;
                }
                Gather::Skip(page, seg) => (self.at, self.ogg.seg) = (page, seg),
                Gather::Lost => {
                    if self.ogg_lost() && all_read {
                        self.ended = true;
                        return false;
                    }
                }
                Gather::Whole(parts, n, page, seg, granule, eos) => {
                    let page_start = self.at;
                    let heads = self.ogg_heads();
                    if self.ogg.heads == heads && !self.ogg.counted {
                        // the first audio packet: its page counted
                        self.ogg.counted = true;
                        if self.ogg.seg == 0 {
                            self.ogg_count(page_start);
                        }
                    }
                    (self.at, self.ogg.seg) = (page, seg);
                    let mut pieces = Pieces::default();
                    for (k, &(a, b)) in parts[..n].iter().enumerate() {
                        pieces.at[k] = Bytes::span(a..b);
                    }
                    pieces.n = n as u8;
                    if self.ogg.heads < heads {
                        let opus_head = |r: Reply| matches!(r, Reply::OpusHeader(Ok(_)));
                        let ok = if self.ogg.opus {
                            opus_head(call!(self, Op::OpusHeader(pieces)))
                        } else if matches!(
                            call!(self, Op::VorbisHeader(pieces)),
                            Reply::VorbisHeader(Ok(_))
                        ) {
                            true
                        } else if self.ogg.heads == 0
                            && opus_head(call!(self, Op::OpusHeader(pieces)))
                        {
                            // `OpusHead`: an Opus stream
                            self.ogg.opus = true;
                            true
                        } else {
                            false
                        };
                        if !ok {
                            // neither (FLAC in Ogg, a multistream) or a
                            // stream too big for the arena: ended
                            self.ended = true;
                            return false;
                        }
                        self.ogg.heads += 1;
                        if self.ogg.heads == 1 {
                            self.bitrate = if self.ogg.opus { 0 } else { self.ds.vorbis.3 };
                            self.ogg_tail_begin(page_start);
                        }
                        if self.ogg.heads == self.ogg_heads() {
                            self.body = self.win_start() + self.at as u64;
                            if self.ogg.opus {
                                // the encoder's pre-skip dropped; the song
                                // counts from the first sample after it
                                let pre = u64::from(self.ds.opus.3);
                                (self.ogg.lead, self.ogg.start, self.ogg.pos) = (pre, pre, pre);
                            }
                        }
                        continue;
                    }
                    let decoded = match call!(
                        self,
                        if self.ogg.opus {
                            Op::OpusPacket(pieces)
                        } else {
                            Op::VorbisFrame(pieces)
                        }
                    ) {
                        Reply::Opus(r) => r,
                        Reply::Vorbis(r) => r.map_err(|_| rp_opus::Bad::Broken),
                        // the decoders not reached: the song ends
                        _ => {
                            self.ended = true;
                            return false;
                        }
                    };
                    let made = match decoded {
                        Ok(m) => m as u64,
                        Err(_) => {
                            self.skipped += 1;
                            0
                        }
                    };
                    let from = self.ogg.lead.min(made);
                    self.ogg.lead -= from;
                    let mut to = made;
                    if eos && granule >= 0 {
                        // the stream's last packet: cut at its granule
                        let left = (granule as u64).saturating_sub(self.ogg.pos);
                        to = to.min(from + left);
                        self.ogg.last = true;
                    }
                    self.ogg.pos += to - from;
                    (self.fpos, self.flen) = (from as usize, to as usize);
                }
            }
        }
    }

    /// Headers before an Ogg stream's audio: Vorbis' three, Opus' two.
    fn ogg_heads(&self) -> u8 {
        if self.ogg.opus { 2 } else { 3 }
    }

    /// The Ogg stream's headers are read.
    fn ogg_ready(&self) -> bool {
        if self.ogg.opus {
            self.ds.opus.0
        } else {
            self.ds.vorbis.0
        }
    }

    /// The next whole packet from the page at `at`, segment `seg`, its
    /// pieces left in the window (a packet runs across pages); each page's
    /// checksum and stream checked once.
    fn ogg_gather(&mut self) -> Gather {
        use rp_vorbis::ogg;
        let mut parts = [(0usize, 0usize); 8];
        let mut n = 0usize;
        let mut pg = self.at;
        let mut seg = self.ogg.seg;
        let base = self.win_start();
        loop {
            let b = &self.win[..self.have];
            let t = &b[pg..];
            let Some(p) = ogg::page(t) else {
                // a page's header not all in yet, or none here
                let k = t.len().min(4);
                let looks = t[..k] == b"OggS"[..k];
                return if looks && t.len() < 27 + 255 {
                    Gather::Need
                } else {
                    Gather::Lost
                };
            };
            let end = pg + p.head + p.body;
            if end > b.len() {
                return Gather::Need;
            }
            let file = base + pg as u64;
            if self.ogg.checked.is_none_or(|c| file > c) {
                if !ogg::crc_ok(&b[pg..end]) {
                    return Gather::Lost;
                }
                self.ogg.checked = Some(file);
            }
            if *self.ogg.serial.get_or_insert(p.serial) != p.serial {
                if n == 0 && pg == self.at {
                    return Gather::Skip(end, 0);
                }
                pg = end;
                continue;
            }
            let lace = ogg::lacing(&b[pg..]);
            if n > 0 && !p.continued {
                // a packet's pages broken off: on from this page
                return Gather::Skip(pg, 0);
            }
            let mut s = seg;
            if n == 0 && s == 0 && p.continued {
                // the end of a packet whose start we never had
                while s < lace.len() && lace[s] == 255 {
                    s += 1;
                }
                let s = (s + 1).min(lace.len());
                return if s == lace.len() {
                    Gather::Skip(end, 0)
                } else {
                    Gather::Skip(pg, s)
                };
            }
            let mut off = pg + p.head + lace[..s].iter().map(|&l| usize::from(l)).sum::<usize>();
            let start = off;
            while s < lace.len() {
                off += usize::from(lace[s]);
                s += 1;
                if lace[s - 1] < 255 {
                    parts[n] = (start, off);
                    let last_here = !lace[s..].iter().any(|&l| l < 255);
                    let granule = if last_here { p.granule } else { -1 };
                    let (np, ns) = if s == lace.len() { (end, 0) } else { (pg, s) };
                    return Gather::Whole(parts, n + 1, np, ns, granule, p.last && last_here);
                }
            }
            parts[n] = (start, off);
            n += 1;
            if n == parts.len() {
                return Gather::Lost;
            }
            pg = end;
            seg = 0;
        }
    }

    /// A page lost: found again at the next `OggS` past `at` (`true` when
    /// the window has none).
    fn ogg_lost(&mut self) -> bool {
        self.skipped += 1;
        self.ogg.seg = 0;
        match rp_vorbis::ogg::find(&self.win[..self.have], self.at + 1) {
            Some(i) => {
                self.at = i;
                false
            }
            None => {
                self.at = self.have.saturating_sub(3).max(self.at);
                true
            }
        }
    }

    /// After the first header: the file's end read for its last page's
    /// granule (the song's length), then back to `page`.
    fn ogg_tail_begin(&mut self, page: usize) {
        // the identification header's page is the one to come back to
        self.ogg.back = self.win_start() + page as u64;
        self.ogg.tail = 1;
        if self.size > WINDOW as u64 {
            self.skip_to(self.size - OGG_TAIL);
        }
    }

    /// The file's end in the window: its last page of our stream found
    /// and its granule kept, then back to the headers' page.
    fn ogg_tail(&mut self, all_read: bool) -> bool {
        use rp_vorbis::ogg;
        if !all_read {
            return false;
        }
        let b = &self.win[..self.have];
        let mut i = b.len().saturating_sub(27);
        loop {
            // `get`: a window shorter than a page head (an empty read)
            // holds no page, never a fault
            if b.get(i..i + 4) == Some(&b"OggS"[..])
                && let Some(p) = ogg::page(&b[i..])
                && i + p.head + p.body <= b.len()
                && Some(p.serial) == self.ogg.serial
                && p.granule >= 0
                && ogg::crc_ok(&b[i..i + p.head + p.body])
            {
                self.ogg.total = p.granule as u64;
                if self.ogg.opus && p.granule > 0 {
                    // Opus names no rate: the file's over its length
                    self.bitrate = (self.size * 8 * 48_000 / p.granule as u64) as u32;
                }
                break;
            }
            if i == 0 {
                break;
            }
            i -= 1;
        }
        self.ogg.tail = 2;
        // back to the identification header's page, past its packet
        (self.have, self.at) = (0, 0);
        self.next = self.ogg.back;
        self.ogg.seg = 1;
        self.ogg.checked = None;
        true
    }

    /// The first audio page: its packets' samples against its granule
    /// (short: the encoder's priming, dropped; over: a stream cut from a
    /// longer one, its first sample's granule).
    fn ogg_count(&mut self, page: usize) {
        let Some((made, granule)) = self.ogg_page_samples(page, 0) else {
            return;
        };
        let last = rp_vorbis::ogg::page(&self.win[page..self.have]).is_some_and(|p| p.last);
        if self.ogg.opus {
            // the pre-skip is the priming; a first granule over the page's
            // samples is a stream cut from a longer one (RFC 7845)
            let pre = u64::from(self.ds.opus.3);
            let base = if last {
                0
            } else {
                granule.saturating_sub(made)
            };
            (self.ogg.lead, self.ogg.start, self.ogg.pos) = (pre, base + pre, base + pre);
            return;
        }
        if last {
            // the first audio page is also the last: its granule cuts the
            // end (as every last page's does), not the start
            return;
        }
        if made > granule {
            self.ogg.lead = made - granule;
        } else {
            self.ogg.start = granule - made;
            self.ogg.pos = self.ogg.start;
        }
    }

    /// The samples a channel the packets starting on the page at `page`
    /// (from segment `seg`) and ending there give from the first of them
    /// (which only primes), and the page's granule; `None` without one.
    fn ogg_page_samples(&mut self, page: usize, seg: usize) -> Option<(u64, u64)> {
        let b = &self.win[page..self.have];
        let p = rp_vorbis::ogg::page(b)?;
        if p.granule < 0 || p.head + p.body > b.len() {
            return None;
        }
        let lace = rp_vorbis::ogg::lacing(b);
        let mut off = p.head + lace[..seg].iter().map(|&l| usize::from(l)).sum::<usize>();
        let mut start = off;
        let (mut prev, mut made, mut any) = (0usize, 0u64, false);
        for &l in &lace[seg..] {
            off += usize::from(l);
            if l < 255 {
                if off > start {
                    if self.ogg.opus {
                        // every packet's samples count: none only primes
                        made += rp_opus::Decoder::samples_of(&b[start..off])? as u64;
                    } else {
                        let Reply::Size(n) = call!(self, Op::VorbisBlockOf(b[start])) else {
                            return None;
                        };
                        let n = n?;
                        made += rp_vorbis::Decoder::samples_between(prev, n) as u64;
                        prev = n;
                    }
                    any = true;
                }
                start = off;
            }
        }
        any.then_some((made, p.granule as u64))
    }

    /// A seek's landing: the next page of the stream with a packet whole
    /// on it, decoding begun at that packet (which only primes) and the
    /// song's place counted from the page's granule back.
    fn ogg_land(&mut self, all_read: bool) -> bool {
        use rp_vorbis::ogg;
        loop {
            let b = &self.win[..self.have];
            let Some(i) = ogg::find(b, self.at) else {
                self.at = self.have.saturating_sub(3).max(self.at);
                if all_read {
                    self.ended = true;
                }
                return false;
            };
            self.at = i;
            let Some(p) = ogg::page(&b[i..]) else {
                return self.ogg_land_more(all_read);
            };
            if i + p.head + p.body > b.len() {
                return self.ogg_land_more(all_read);
            }
            if Some(p.serial) != self.ogg.serial || !ogg::crc_ok(&b[i..i + p.head + p.body]) {
                self.at = i + 1;
                continue;
            }
            let end = self.win_start() + (i + p.head + p.body) as u64;
            if end <= self.ogg.target && !p.last {
                // wholly before the place: on to the next
                self.ogg.passed = Some(self.win_start() + i as u64);
                self.at = i + p.head + p.body;
                continue;
            }
            // the first packet starting on the page
            let lace = ogg::lacing(&b[i..]);
            let mut seg = 0;
            if p.continued {
                while seg < lace.len() && lace[seg] == 255 {
                    seg += 1;
                }
                seg += 1;
            }
            let start = self.win_start();
            let prev = self
                .ogg
                .passed
                .and_then(|f| f.checked_sub(start))
                .map(|q| q as usize);
            if p.last
                && let Some(q) = prev
                && let Some(qs) = self.ogg_last_whole(q)
            {
                // the stream's last page: its granule is the cut end, not
                // a packet's centre, so the previous page's last whole
                // packet primes, its centre that page's granule
                return self.ogg_landed(q, qs);
            }
            // then the packet holding the place: the last whole one
            // starting at or before it
            let base = self.win_start() + i as u64;
            let mut off = p.head
                + lace[..seg.min(lace.len())]
                    .iter()
                    .map(|&l| usize::from(l))
                    .sum::<usize>();
            let (mut start, mut start_seg, mut pick) = (off, seg, seg);
            for (k, &l) in lace.iter().enumerate().skip(seg) {
                off += usize::from(l);
                if l < 255 {
                    if base + start as u64 <= self.ogg.target {
                        pick = start_seg;
                    }
                    (start, start_seg) = (off, k + 1);
                }
            }
            let seg = pick;
            if seg < lace.len() && self.ogg_landed(i, seg) {
                return true;
            }
            self.ogg.passed = Some(self.win_start() + i as u64);
            self.at = i + p.head + p.body;
        }
    }

    /// Decoding begun at the packet starting at segment `seg` of the page
    /// at `page` (it only primes): the song's place is the page's granule
    /// less the samples of the packets after it there. `false` when no
    /// packet from it ends on the page.
    fn ogg_landed(&mut self, page: usize, seg: usize) -> bool {
        let Some((made, granule)) = self.ogg_page_samples(page, seg) else {
            return false;
        };
        let mut at = granule.saturating_sub(made);
        if self.ogg.opus {
            // decoded from 80 ms before the place and that dropped (a
            // fresh decoder settles), or from the stream's start its
            // pre-skip
            let pre = u64::from(self.ds.opus.3);
            let base = self.ogg.start.saturating_sub(pre);
            let lead = if at <= base {
                self.ogg.start - at
            } else {
                OPUS_PREROLL
            };
            self.ogg.lead = lead;
            at += lead;
        }
        (self.at, self.ogg.seg, self.ogg.pos) = (page, seg, at);
        self.ogg.seeking = false;
        let from = at.saturating_sub(self.ogg.start);
        self.played = from * u64::from(OUT) / u64::from(self.rate.max(1));
        true
    }

    /// The first segment of the last packet both starting and ending on
    /// the page at `page`.
    fn ogg_last_whole(&self, page: usize) -> Option<usize> {
        let b = &self.win[page..self.have];
        let p = rp_vorbis::ogg::page(b)?;
        let lace = rp_vorbis::ogg::lacing(b);
        let mut seg = 0;
        if p.continued {
            while seg < lace.len() && lace[seg] == 255 {
                seg += 1;
            }
            seg += 1;
        }
        let (mut start, mut last) = (seg, None);
        for (k, &l) in lace.iter().enumerate().skip(seg) {
            if l < 255 {
                last = Some(start);
                start = k + 1;
            }
        }
        last
    }

    /// A landing's page not all in the window: the window kept from the
    /// last page passed (looked at again when the rest is in), so a last
    /// page can still be primed from it, unless that would leave the window
    /// no room.
    fn ogg_land_more(&mut self, all_read: bool) -> bool {
        if all_read {
            self.ended = true;
            return false;
        }
        let start = self.win_start();
        if let Some(q) = self.ogg.passed.and_then(|f| f.checked_sub(start))
            && self.have - q as usize <= WINDOW - CHUNK
        {
            self.at = q as usize;
        }
        false
    }

    /// The next raw ADTS frame decoded (a `.aac` file): each frame's
    /// header names its length; junk is passed a byte at a time to the
    /// next header.
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn adts_frame(&mut self) -> bool {
        loop {
            // the last frame's samples, 1152 at a time (HE-AAC's 2048)
            if self.fpos < self.flen {
                let n = (self.flen - self.fpos).min(1152);
                self.aac_out(n);
                self.fpos += n;
                (self.made, self.given) = (n, 0);
                let cfg = self.ds.aac.0;
                self.took(usize::from(cfg.channels), cfg.out_rate());
                return true;
            }
            let all_read = self.next >= self.size;
            let b = &self.win[self.at..self.have];
            if b.len() < 9 {
                if all_read {
                    self.ended = true;
                } else if self.at > 0 {
                    self.win.copy_within(self.at..self.have, 0);
                    self.have -= self.at;
                    self.at = 0;
                }
                return false;
            }
            let Some((cfg, head, len)) = rp_aac::adts(b) else {
                self.at += 1;
                self.skipped += 1;
                continue;
            };
            if len > b.len() {
                if all_read {
                    self.ended = true;
                }
                return false;
            }
            if self.rate == 0 {
                call!(self, Op::AacStart(cfg));
                self.bitrate = (len as u32 * 8 * cfg.rate) / rp_aac::FRAME as u32;
            } else if cfg.rate != self.ds.aac.0.rate || cfg.channels != self.ds.aac.0.channels {
                // a false sync in the music: passed by
                self.at += 1;
                self.skipped += 1;
                continue;
            }
            let start = self.at;
            self.at += len;
            match call!(self, Op::AacFrame(Bytes::span(start + head..start + len))) {
                Reply::Aac(Ok(())) => {}
                Reply::Aac(Err(_)) => self.skipped += 1,
                // the decoders not reached: the song ends
                _ => {
                    self.ended = true;
                    return false;
                }
            }
            (self.fpos, self.flen) = (0, self.ds.aac.0.frame_len());
        }
    }

    /// The AAC decoder's next `n` samples a channel from `fpos` into the
    /// player's frame (the decoder keeps its whole frame: 1024, or 2048
    /// with SBR).
    fn aac_out(&mut self, n: usize) {
        let from = self.fpos;
        call!(
            self,
            Op::Out {
                codec: Codec::Aac,
                from,
                n
            }
        );
    }

    fn rand(&mut self) -> u32 {
        let mut x = self.seed;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.seed = x;
        x
    }

    /// The file's last frame, taken on its header alone (nothing follows
    /// it to agree): decoded if it is whole.
    fn last_frame(&mut self) -> bool {
        let b = &self.win[..self.have];
        let mut at = self.at;
        while at + 4 <= b.len() {
            if let Some(h) = rp_mp3::Header::parse([b[at], b[at + 1], b[at + 2], b[at + 3]])
                && at + h.len() <= b.len()
            {
                let end = at + h.len();
                self.at = end;
                if let Reply::Mp3(Some(m)) = call!(self, Op::Mp3Frame(Bytes::span(at..end))) {
                    (self.made, self.given) = (m.samples, 0);
                    self.took(m.channels, m.rate);
                    return true;
                }
                self.skipped += 1;
                at = end;
            } else {
                at += 1;
            }
        }
        self.at = self.have;
        false
    }

    /// A frame's channels and rate: the conversion set at the song's
    /// first frame (a stream that changes rate keeps its first; a rate
    /// past 96 kHz, which MP3 can't carry, ends the song).
    fn took(&mut self, channels: usize, rate: u32) {
        self.channels = channels;
        if self.rate == 0 {
            self.rate = rate;
            self.conv = if rate == OUT {
                None
            } else if let Ok(r) = Ratio::new(rate) {
                Some(r)
            } else {
                self.ended = true;
                self.made = 0;
                None
            };
        }
    }

    /// The song has given its last sample.
    #[must_use]
    pub const fn ended(&self) -> bool {
        self.ended && self.given == self.made && (self.conv.is_none() || self.drained)
    }

    /// The rate the samples come out at: 44.1 kHz once the song's first
    /// frame is in, whatever its own (0 before).
    #[must_use]
    pub const fn rate(&self) -> u32 {
        if self.rate == 0 { 0 } else { OUT }
    }

    /// The song's own sample rate (0 before its first frame).
    #[must_use]
    pub const fn source_rate(&self) -> u32 {
        self.rate
    }

    /// Samples (a channel) given since the song's start.
    #[must_use]
    pub const fn played(&self) -> u64 {
        self.played
    }

    /// The last decoded frame's meters (R708: the decoder's own subbands,
    /// eight bars 0..=15; AAC's spectrum, and FLAC's and WAV's samples
    /// through a 64-point FFT, on the same scale). They lead the sound by
    /// what is buffered.
    #[must_use]
    pub fn meters(&self) -> [u8; 8] {
        match self.kind {
            Kind::M4a if !self.m4a.alac => rp_mp3::meters_of(&self.ds.aac.1),
            Kind::Adts => rp_mp3::meters_of(&self.ds.aac.1),
            // FLAC, WAV, ALAC and Ogg's codecs carry no spectrum here: the
            // frame's own samples
            Kind::Flac | Kind::Wav | Kind::Ogg | Kind::M4a | Kind::Wma => {
                let n = self.made.min(1152);
                let chans = [&self.pcm[0][..n], &self.pcm[1][..n]];
                rp_mp3::meters_of(&rp_aac::meter_bands(&chans[..self.channels.clamp(1, 2)]))
            }
            _ => rp_mp3::meters_of(&self.ds.mp3_bands),
        }
    }

    /// How far through the song is, in thousandths of its time (the seek
    /// bar's place). R1086 (2026-12-24): it was the file's bytes gone, the
    /// tag and its cover counted as music, so The Dance (a 317 KB cover)
    /// began 6.6% in, its lyrics 15 s ahead. By the music's bytes only
    /// where the file never says its length.
    #[must_use]
    pub fn part(&self) -> u16 {
        let whole = match self.kind {
            Kind::Mp3 if self.counted == 0 => 0,
            Kind::Adts | Kind::Unknown => 0,
            _ => self.src_frames(),
        };
        let (at, of) = if whole > 0 && self.rate > 0 {
            (
                self.played * u64::from(self.rate),
                whole * u64::from(self.rate().max(1)),
            )
        } else {
            let at = self.next.saturating_sub((self.have - self.at) as u64);
            (
                at.saturating_sub(self.body),
                self.size.saturating_sub(self.body),
            )
        };
        (at * 1000).checked_div(of).unwrap_or(0).min(1000) as u16
    }

    /// Frames passed by undecoded.
    #[must_use]
    pub const fn skipped(&self) -> u32 {
        self.skipped
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    use std::vec::Vec;

    /// A player on the heap: several held by value in one test's frame,
    /// with their copies as they returned, outgrew the test thread's stack
    /// once HE-AAC's state was in the AAC decoder.
    fn boxed() -> std::boxed::Box<Player> {
        std::boxed::Box::new(Player::new())
    }

    #[test]
    fn a_player_made_in_place_is_a_new_one() {
        let mut m = core::mem::MaybeUninit::uninit();
        let p = Player::make(&mut m);
        assert!(p.ended() && p.wants().is_none());
        let (got, _) = {
            p.open(SONG.len() as u64);
            let mut out = Vec::new();
            let mut buf = [0i16; 256];
            while !p.ended() {
                if let Some((at, room)) = p.wants() {
                    let n = room.len().min(SONG.len() - at as usize);
                    room[..n].copy_from_slice(&SONG[at as usize..at as usize + n]);
                    p.got(n);
                }
                let n = p.take(&mut buf);
                out.extend_from_slice(&buf[..n * 2]);
            }
            (out, ())
        };
        let want = whole(SONG);
        assert!(got[..want.len()] == want[..]);
    }

    const SONG: &[u8] = include_bytes!("../../../lib/mp3/data/bench-128k.mp3");

    /// R873: a live stream over a jittery network (its bytes on time on
    /// average, but in bursts, now and then 400 ms late) plays with at most
    /// a short pause or two while the cushion learns the network, where
    /// playing each byte as it lands broke into silence at every late
    /// burst; and the sound is the song's, whole and in order.
    #[test]
    fn a_live_stream_on_a_jittery_network_plays_through_its_cushion() {
        let mut m = core::mem::MaybeUninit::uninit();
        let p = Player::make(&mut m);
        p.open(u64::MAX);
        // 128 kbit/s: 160 bytes each 10 ms, sent in bursts every 150 ms,
        // a 400 ms hold every 2 s (the bytes held then come together)
        let (mut sent, mut owed, mut gaps, mut sounding, mut out) =
            (0usize, 0usize, 0, false, 0usize);
        let mut buf = [0i16; 2 * 441];
        for tick in 0..2_000usize {
            owed += 160;
            let held = (tick % 200) >= 160;
            if !held && tick % 15 == 0 {
                // the song over and over: a stream that goes on
                while owed > 0 {
                    let Some((_, room)) = p.wants() else { break };
                    let n = room.len().min(owed);
                    for (k, b) in room[..n].iter_mut().enumerate() {
                        *b = SONG[(sent + k) % SONG.len()];
                    }
                    p.got(n);
                    (sent, owed) = (sent + n, owed - n);
                }
            }
            let n = p.take(&mut buf);
            out += n;
            let now = n == 441;
            // (no ring here: a short take is the output run out)
            if !now {
                p.live_starved();
            }
            if sounding && !now {
                gaps += 1;
            }
            sounding = now;
        }
        let (cushion, dry) = p.cushion();
        assert!(out > 44_100 * 10, "it played: {out}");
        // (the 400 ms holds are inside the first cushion: never dry)
        assert_eq!(gaps, 0, "{gaps} gaps (cushion {cushion} ms, dry {dry})");
        assert!(
            (LIVE_START_MS..=LIVE_MAX_MS).contains(&cushion),
            "{cushion}"
        );
        // a file of known length is never held
        p.open(SONG.len() as u64);
        if let Some((_, room)) = p.wants() {
            let n = room.len();
            room.copy_from_slice(&SONG[..n]);
            p.got(n);
        }
        assert!(p.take(&mut buf) > 0, "a song plays at once");
    }

    /// R873 (kit e6f4914a: Spotify on the speaker ran dry 7 times in 19 s
    /// on a clean network): an AAC stream from the PC, steady but in
    /// bursts, played through a speaker ring of 32 parts of 1,024 frames
    /// that fills a part only with its sound in hand, and goes silent only
    /// when nearly empty. It never goes silent once sounding, and the time
    /// in hand is the frames' own, whatever their size.
    #[test]
    fn spotify_through_the_speaker_s_ring_never_runs_dry_on_a_steady_network() {
        let one = include_bytes!("../../../lib/aac/data/transient48.aac");
        // the file's frames and length, from its headers
        let (mut at, mut frames) = (0usize, 0u64);
        while let Some((cfg, _, len)) = rp_aac::adts(&one[at..]) {
            assert_eq!(cfg.rate, 48_000);
            (at, frames) = (at + len, frames + 1);
        }
        let file_ms = frames * 1024 * 1000 / 48_000;
        let mut m = core::mem::MaybeUninit::uninit();
        let p = Player::make(&mut m);
        p.open(u64::MAX);
        // its frames, read in hand, are what the headers say
        let room = p.wants().unwrap().1;
        let n = room.len().min(at);
        room[..n].copy_from_slice(&one[..n]);
        p.got(n);
        if n == at {
            assert_eq!(u64::from(p.live_ms()), file_ms, "the whole file in hand");
        }
        // a fresh stream, fed at its real rate in 150 ms bursts
        p.open(u64::MAX);
        let per_10ms = at as f64 / (file_ms as f64 / 10.0);
        let (mut sent, mut due) = (0usize, 0.0f64);
        const PARTS: usize = 32;
        let (mut ahead, mut played_in_part) = (0usize, 0usize);
        let (mut sounding, mut silent, mut parts) = (false, 0, 0);
        let mut part = [0i16; 2 * 1024];
        for tick in 0..3_000usize {
            due += per_10ms;
            if tick % 15 == 0 {
                while (sent as f64) < due {
                    let Some((_, room)) = p.wants() else { break };
                    let k = room.len().min(due as usize - sent).max(1);
                    for (j, b) in room[..k].iter_mut().enumerate() {
                        *b = one[(sent + j) % at];
                    }
                    p.got(k);
                    sent += k;
                }
            }
            // the speaker plays 441 frames each 10 ms
            if ahead > 0 {
                played_in_part += 441;
                while played_in_part >= 1024 && ahead > 0 {
                    played_in_part -= 1024;
                    ahead -= 1;
                }
            }
            // the loop's refill: parts with their sound, or silence when low
            while ahead < PARTS {
                if p.live_ready(24) {
                    let got = p.take(&mut part);
                    assert_eq!(got, 1024, "a ready part is whole");
                    (sounding, parts) = (true, parts + 1);
                } else if ahead <= 4 {
                    p.live_starved();
                    if sounding {
                        silent += 1;
                    }
                } else {
                    break;
                }
                ahead += 1;
            }
        }
        assert!(parts > 1_000, "it played: {parts} parts");
        assert_eq!(silent, 0, "silent parts once sounding ({:?})", p.cushion());
    }

    /// R763's equalizer: each curve's level at a frequency, measured on
    /// a sine through the fixed-point filter, is the offline design's
    /// (within 0.3 dB); off is the sound itself.
    #[test]
    fn the_equalizer_s_curves_are_their_designs() {
        let level = |curve: u8, hz: f64| {
            let mut e = Eq::OFF;
            e.set(curve);
            let n = 44_100usize;
            let mut pcm: std::vec::Vec<i16> = (0..n)
                .flat_map(|i| {
                    let v = (8000.0
                        * (2.0 * core::f64::consts::PI * hz * i as f64 / 44_100.0).sin())
                        as i16;
                    [v, v]
                })
                .collect();
            for c in pcm.chunks_mut(256) {
                e.run(c);
            }
            // the last half second, settled
            let tail = &pcm[n..];
            let rms = (tail.iter().map(|&v| f64::from(v).powi(2)).sum::<f64>() / tail.len() as f64)
                .sqrt();
            20.0 * (rms / (8000.0 / 2f64.sqrt())).log10()
        };
        for (curve, hz, want) in [
            (0u8, 1000.0, 0.0),
            (1, 60.0, -0.7),
            (1, 1000.0, -6.0),
            (2, 10_000.0, -1.2),
            (2, 1000.0, -5.0),
            (3, 3000.0, -0.5),
            (3, 60.0, -6.8),
        ] {
            let got = level(curve, hz);
            assert!(
                (got - want).abs() < 0.3,
                "curve {curve} at {hz} Hz: {got:.2} dB, designed {want}"
            );
        }
        // full scale through the loudest boost: held, never wrapped
        let mut e = Eq::OFF;
        e.set(1);
        let mut pcm = std::vec![i16::MAX; 4096];
        e.run(&mut pcm);
        assert!(pcm.iter().all(|&v| v > 0));
    }

    /// `p` fed from `file` until `done`, its sound (none kept after) given
    /// to `heard`.
    fn run_on(
        p: &mut Player,
        file: &[u8],
        done: &mut dyn FnMut(&Player) -> bool,
        heard: &mut dyn FnMut(&[i16]),
    ) {
        let mut buf = std::vec![0i16; 2 * 256];
        while !p.ended() && !done(p) {
            if let Some((at, room)) = p.wants() {
                let at = at as usize;
                let n = room.len().min(file.len() - at);
                room[..n].copy_from_slice(&file[at..at + n]);
                p.got(n);
            }
            let n = p.take(&mut buf);
            heard(&buf[..2 * n]);
        }
    }

    /// R1086 (2026-12-24: The Dance's lyrics 15 s ahead): a song behind a
    /// cover many times its own size stands at its start as it starts, and
    /// at its half when half of it has played.
    #[test]
    fn a_big_cover_is_no_part_of_the_song() {
        let first = id3v2_len(SONG);
        let mut file = b"ID3\x03\0\0".to_vec();
        let pad = 300_000usize;
        file.extend([21, 14, 7, 0].map(|s| (pad >> s & 127) as u8));
        file.resize(10 + pad, 0);
        file.extend_from_slice(&SONG[first..]);
        let mut p = std::boxed::Box::new(Player::new());
        p.open(file.len() as u64);
        run_on(&mut p, &file, &mut |p| p.played() > 0, &mut |_| {});
        assert!(p.part() < 30, "at the start: {}", p.part());
        let mut whole = 0;
        run_on(&mut p, &file, &mut |_| false, &mut |s| {
            whole += s.len() as u64 / 2
        });
        let mut p = std::boxed::Box::new(Player::new());
        p.open(file.len() as u64);
        run_on(&mut p, &file, &mut |p| p.played() >= whole / 2, &mut |_| {});
        assert!(p.part().abs_diff(500) < 40, "halfway: {}", p.part());
    }

    /// A real song (`RP_SONG`), decoded whole, then sought to six places:
    /// how far the time shown is from the sound that plays (its samples
    /// looked for in the whole).
    #[test]
    #[ignore = "needs RP_SONG"]
    fn a_real_song_s_clock_is_its_sound_s() {
        let file = std::fs::read(std::env::var("RP_SONG").unwrap()).unwrap();
        let mut whole = std::vec::Vec::new();
        let mut p = std::boxed::Box::new(Player::new());
        p.open(file.len() as u64);
        run_on(&mut p, &file, &mut |p| p.played() > 0, &mut |s| {
            whole.extend(s.iter().step_by(2).copied());
        });
        std::eprintln!("at the start: part {}, {} s long", p.part(), p.secs());
        run_on(&mut p, &file, &mut |_| false, &mut |s| {
            whole.extend(s.iter().step_by(2).copied());
        });
        for part in [50u16, 150, 300, 500, 700, 900] {
            let mut p = std::boxed::Box::new(Player::new());
            p.open(file.len() as u64);
            run_on(&mut p, &file, &mut |p| p.played() > 1000, &mut |_| {});
            assert!(p.seek(part));
            let says = p.played() as i64;
            let mut got = std::vec::Vec::new();
            run_on(
                &mut p,
                &file,
                &mut |p| p.played() as i64 > says + 30_000,
                &mut |s| {
                    got.extend(s.iter().step_by(2).copied());
                },
            );
            let want = &got[20_000..20_400];
            let at = whole.windows(400).position(|w| w == want);
            let off = at.map(|a| (a as i64 - 20_000 - says) * 1000 / 44_100);
            std::eprintln!(
                "sought to {part}: shown {} ms, off by {off:?} ms",
                says * 1000 / 44_100
            );
        }
    }

    /// R763's gapless MP3: a song with LAME's Info frame first plays
    /// exactly the samples between the encoder's priming (plus the
    /// decoder's 529) and its padding; the tag frame is never heard.
    #[test]
    fn a_lame_song_plays_without_its_priming_or_padding() {
        let (plain, _) = played(SONG, 4096, 512);
        let first = id3v2_len(SONG);
        let (start, h) = find_frame(SONG, first).unwrap();
        let frames = (plain.len() / 2 / 1152) as u32;
        let mut tag = SONG[start..start + 4].to_vec();
        tag.resize(h.len(), 0);
        let at = 4 + 2 * usize::from(h.crc) + if h.mode == rp_mp3::Mode::Mono { 17 } else { 32 };
        tag[at..at + 4].copy_from_slice(b"Info");
        tag[at + 4..at + 8].copy_from_slice(&1u32.to_be_bytes());
        tag[at + 8..at + 12].copy_from_slice(&frames.to_be_bytes());
        let lame = at + 12;
        tag[lame..lame + 9].copy_from_slice(b"LAME3.100");
        // delay 576, padding 1000
        tag[lame + 21..lame + 24].copy_from_slice(&[0x24, 0x03, 0xE8]);
        let mut file = SONG[..start].to_vec();
        file.extend_from_slice(&tag);
        file.extend_from_slice(&SONG[start..]);
        let (got, _) = played(&file, 4096, 512);
        let skip = (576 + 529) * 2;
        let total = (frames as usize * 1152 - 576 - 1000) * 2;
        assert_eq!(got.len(), total, "priming and padding left out");
        assert!(
            got[..] == plain[skip..skip + total],
            "the same samples, from past the priming"
        );
    }

    /// R763's ReplayGain: the song's gain scales every sample the player
    /// gives (half at Q12 2048), held at full scale when it boosts.
    #[test]
    fn the_songs_gain_scales_and_never_wraps() {
        let (plain, _) = played(SONG, 4096, 512);
        let mut p = boxed();
        p.set_gain(2048);
        p.open(SONG.len() as u64);
        let mut half = Vec::new();
        let mut buf = std::vec![0i16; 1024];
        while !p.ended() {
            if let Some((at, room)) = p.wants() {
                let at = at as usize;
                let n = room.len().min(4096).min(SONG.len() - at);
                room[..n].copy_from_slice(&SONG[at..at + n]);
                p.got(n);
            }
            let n = p.take(&mut buf);
            half.extend_from_slice(&buf[..n * 2]);
        }
        assert_eq!(half.len(), plain.len());
        assert!(
            plain
                .iter()
                .zip(&half)
                .all(|(a, b)| (i32::from(*a) >> 1) == i32::from(*b))
        );
        // a boost past full scale is held there, never wrapped
        let mut p = boxed();
        p.set_gain(16384);
        p.open(SONG.len() as u64);
        let mut loud = Vec::new();
        while !p.ended() {
            if let Some((at, room)) = p.wants() {
                let at = at as usize;
                let n = room.len().min(4096).min(SONG.len() - at);
                room[..n].copy_from_slice(&SONG[at..at + n]);
                p.got(n);
            }
            let n = p.take(&mut buf);
            loud.extend_from_slice(&buf[..n * 2]);
        }
        assert!(
            plain
                .iter()
                .zip(&loud)
                .all(|(a, b)| (i32::from(*a) >= 0) == (i32::from(*b) >= 0) || *a == 0)
        );
    }

    /// The whole file decoded at once, as the decoder's own example does:
    /// what the player is held to.
    fn whole(b: &[u8]) -> Vec<i16> {
        let mut d = rp_mp3::Decoder::new();
        let mut pcm = [[0i16; 1152]; 2];
        let mut out = Vec::new();
        let mut at = id3v2_len(b);
        while let Some((start, h)) = find_frame(b, at) {
            let end = (start + h.len()).min(b.len());
            if let Some(m) = d.frame(&b[start..end], &mut pcm) {
                for i in 0..m.samples {
                    out.push(pcm[0][i]);
                    out.push(pcm[usize::from(m.channels == 2)][i]);
                }
            }
            at = end;
        }
        out
    }

    /// `file` played through a player fed `piece` bytes a read and asked
    /// for `ask` pairs a time, as a loop would.
    fn played(file: &[u8], piece: usize, ask: usize) -> (Vec<i16>, std::boxed::Box<Player>) {
        let mut p = boxed();
        p.open(file.len() as u64);
        let mut out = Vec::new();
        let mut buf = std::vec![0i16; ask * 2];
        let mut turns = 0;
        while !p.ended() {
            if let Some((at, room)) = p.wants() {
                let at = at as usize;
                let n = room.len().min(piece).min(file.len() - at);
                room[..n].copy_from_slice(&file[at..at + n]);
                p.got(n);
            }
            let n = p.take(&mut buf);
            out.extend_from_slice(&buf[..n * 2]);
            turns += 1;
            assert!(turns < 200_000, "the player stopped moving");
        }
        (out, p)
    }

    /// os-0030's crash: an OGG longer than the window, fed from the song
    /// cache as the shell feeds it (the cache filled in pieces after each
    /// feed, as storage's turn), plays whole: its length read from its end
    /// through a jump, never an empty window; the same as read straight.
    #[test]
    fn an_ogg_from_the_song_cache_plays_as_read_straight() {
        let file = &include_bytes!("../../../lib/vorbis/data/long44.ogg")[..];
        assert!(file.len() > WINDOW);
        let (straight, _) = played(file, 4096, 1024);
        let mut ring = std::vec![0u8; 32_768];
        let mut cache = crate::songcache::SongCache::new(&mut ring);
        cache.begin(file.len() as u64);
        let mut p = boxed();
        p.open(file.len() as u64);
        let (mut out, mut buf, mut turns) = (Vec::new(), std::vec![0i16; 2048], 0);
        while !p.ended() {
            if let Some((at, room)) = cache.room(8192) {
                let at = at as usize;
                let n = room.len().min(file.len() - at);
                room[..n].copy_from_slice(&file[at..at + n]);
                cache.wrote(n);
            }
            let _ = p.fed_from(&mut cache);
            let n = p.take(&mut buf);
            out.extend_from_slice(&buf[..n * 2]);
            turns += 1;
            assert!(turns < 200_000, "the player stopped moving");
        }
        assert_eq!((p.secs(), p.ogg.total), (8, 8 * 44_100));
        assert_eq!(out, straight, "the same from the cache as read straight");
    }

    /// R769 (kit os-0029, the speaker, where Windows Mobile plays the same
    /// file clean): an MP3 through the player, in the card's pieces, against
    /// FFmpeg's decode of it: `RP_MP3_FILE` the MP3, `RP_MP3_PCM` FFmpeg's
    /// s16le stereo 44.1 kHz. Each 10 ms window's error against the
    /// reference's level, the worst windows named (a skip, a dropped frame
    /// or a bad block shows as a window far off).
    #[test]
    #[ignore = "needs RP_MP3_FILE and RP_MP3_PCM"]
    fn an_mp3_plays_as_ffmpeg_decodes_it() {
        let (Ok(f), Ok(r)) = (std::env::var("RP_MP3_FILE"), std::env::var("RP_MP3_PCM")) else {
            return;
        };
        let file = std::fs::read(f).unwrap();
        let want = pcm16(&std::fs::read(r).unwrap());
        let (got, _) = played(&file, CHUNK, 128);
        std::println!("ours {} samples, FFmpeg's {}", got.len(), want.len());
        // the two lined up: the offset (in frames) with the least error
        let best = (0..2400usize)
            .map(|o| {
                let e: i64 = (0..20_000)
                    .map(|i| {
                        let (a, b) = (got.get(o * 2 + i), want.get(i));
                        (i64::from(*a.unwrap_or(&0)) - i64::from(*b.unwrap_or(&0))).abs()
                    })
                    .sum();
                (e, o)
            })
            .min()
            .unwrap();
        std::println!("ours later by {} frames", best.1);
        let w = 882; // 10 ms of stereo samples
        let mut bad = Vec::new();
        let n = (want.len().min(got.len().saturating_sub(best.1 * 2))) / w;
        for k in 0..n {
            let (mut e, mut l) = (0f64, 0f64);
            for i in k * w..(k + 1) * w {
                let a = f64::from(got[best.1 * 2 + i]);
                let b = f64::from(want[i]);
                e += (a - b) * (a - b);
                l += b * b;
            }
            let snr = 10.0 * ((l + 1.0) / (e + 1.0)).log10();
            bad.push((snr, k));
        }
        bad.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        for (snr, k) in bad.iter().take(8) {
            std::println!("window at {} ms: {snr:.1} dB", k * 10);
        }
        let poor = bad.iter().filter(|(s, _)| *s < 20.0).count();
        std::println!("{poor} of {n} windows under 20 dB");
    }

    #[test]
    fn a_song_in_pieces_is_the_song_whole() {
        let want = whole(SONG);
        assert!(want.len() > 2 * 30_000, "the test song decodes");
        for (piece, ask) in [(WINDOW, 128), (333, 1152)] {
            let (got, p) = played(SONG, piece, ask);
            // The last frame has no follower: the whole-file loop leaves it
            // out, the player plays it.
            assert!(
                got.len() >= want.len(),
                "{piece} {ask}: {} of {}",
                got.len(),
                want.len()
            );
            assert!(
                got[..want.len()] == want[..],
                "{piece} bytes a read, {ask} pairs a take"
            );
            assert!(got.len() - want.len() <= 2 * 1152);
            assert_eq!(p.played(), got.len() as u64 / 2);
            assert_eq!(p.rate(), 44_100);
        }
    }

    /// R758: a song at any rate comes out at 44.1 kHz, its pitch, length
    /// and level kept (kit os-0026; 48 kHz is today's commonest rate after
    /// 44.1). Our own test tones, 1 kHz: 48 kHz stereo and 32 kHz mono.
    #[test]
    fn a_song_at_any_rate_plays_at_its_pitch_length_and_level() {
        for (file, rate, secs) in [
            (
                &include_bytes!("../../../lib/mp3/data/tone-48k.mp3")[..],
                48_000,
                3,
            ),
            (
                &include_bytes!("../../../lib/mp3/data/tone-32k-mono.mp3")[..],
                32_000,
                2,
            ),
        ] {
            let src = whole(file);
            let (got, p) = played(file, 777, 300);
            assert_eq!(p.source_rate(), rate);
            assert_eq!(p.rate(), 44_100);
            assert!(p.ended());
            // its length: the source's frames in 44.1 kHz's
            let want = (src.len() / 2) as u64 * 44_100 / u64::from(rate);
            let n = got.len() as u64 / 2;
            assert!(n.abs_diff(want) <= 1152, "{rate}: {n} frames of {want}");
            assert_eq!(n / 44_100, secs, "{rate}: whole seconds");
            assert_eq!(p.played(), n);
            // its pitch: 1 kHz, 2,000 zero crossings in a second of the middle
            let mid = &got[(2 * 22_050)..(2 * (22_050 + 44_100))];
            let left: Vec<i16> = mid.iter().step_by(2).copied().collect();
            let crossings = left.windows(2).filter(|w| (w[0] < 0) != (w[1] < 0)).count();
            assert!(
                crossings.abs_diff(2000) <= 2,
                "{rate}: {crossings} crossings"
            );
            // its level: the source's within 0.2 dB (the band is flat at 1 kHz)
            let rms = |v: &[i16]| {
                (v.iter().map(|&x| f64::from(x).powi(2)).sum::<f64>() / v.len() as f64).sqrt()
            };
            let s_mid = &src[(2 * rate as usize / 2)..(2 * (rate as usize / 2 + rate as usize))];
            let db = 20.0 * (rms(mid) / rms(s_mid)).log10();
            assert!(db.abs() < 0.2, "{rate}: {db:.3} dB");
            // both channels the same tone (the mono song on both)
            assert!(
                mid.chunks(2).all(|c| c[0].abs_diff(c[1]) <= 1),
                "{rate}: the channels"
            );
        }
    }

    /// R758: FLAC and WAV play, every bit depth and rate, through the same
    /// engine and conversion as MP3: our own 1 kHz tones (FLAC 16-bit at
    /// 44.1 kHz, WAV 24-bit stereo at 48 kHz, WAV 8-bit mono at 22.05 kHz).
    /// R756: a seek lands at its part of the song and plays on from
    /// there, at its pitch, to the song's end: an MP3 (resynced by its
    /// frames), a FLAC (by its sync and CRCs) and a 24-bit WAV (on a
    /// frame's edge), each at a rate converted; its seconds count from the
    /// place, and the length is known from the container.
    #[test]
    fn a_seek_lands_at_its_part_and_plays_on() {
        for (name, file, secs, tone) in [
            (
                "mp3",
                &include_bytes!("../../../lib/mp3/data/tone-48k.mp3")[..],
                3.024,
                1000,
            ),
            (
                "flac",
                &include_bytes!("../../../lib/flac/data/tone16.flac")[..],
                0.5,
                1000,
            ),
            (
                "wav",
                &include_bytes!("../../../lib/flac/data/tone24-48k.wav")[..],
                0.5,
                1000,
            ),
        ] {
            let mut p = boxed();
            p.open(file.len() as u64);
            let feed = |p: &mut Player| {
                if let Some((at, room)) = p.wants() {
                    let at = at as usize;
                    let n = room.len().min(4096).min(file.len() - at);
                    room[..n].copy_from_slice(&file[at..at + n]);
                    p.got(n);
                }
            };
            let mut buf = [0i16; 2 * 256];
            // before its first frame there is nowhere to count from
            assert!(!p.seek(500), "{name}");
            while p.played() < 2000 {
                feed(&mut p);
                p.take(&mut buf);
            }
            let full = (secs * 44_100.0) as u64;
            assert_eq!(u64::from(p.secs()), full / 44_100, "{name}: its length");
            assert!(p.seek(500), "{name}");
            let half = p.played();
            assert!(
                half.abs_diff(full / 2) <= full / 50,
                "{name}: {half} of {full}"
            );
            let mut after = Vec::new();
            let mut turns = 0;
            while !p.ended() {
                feed(&mut p);
                let n = p.take(&mut buf);
                after.extend_from_slice(&buf[..n * 2]);
                turns += 1;
                assert!(turns < 100_000, "{name}: stopped moving");
            }
            // on to the end from the middle: half the song, less at most one
            // FLAC block (it resumes at its next frame) or MP3 frame
            let n = (after.len() / 2) as u64;
            assert!(
                n <= full / 2 + full / 50 && n + 4800 >= full / 2,
                "{name}: {n} frames after"
            );
            // and the count of seconds, from where it truly landed, ends at
            // the song's length
            assert!(
                p.played().abs_diff(full) <= full / 50,
                "{name}: {}",
                p.played()
            );
            // its pitch past the decoders' first frame
            let mid = &after[2 * 2205..2 * (2205 + 4410)];
            let left: Vec<i16> = mid.iter().step_by(2).copied().collect();
            let crossings = left.windows(2).filter(|w| (w[0] < 0) != (w[1] < 0)).count();
            assert!(
                crossings.abs_diff(tone / 5) <= 3,
                "{name}: {crossings} in 0.1 s"
            );
        }
    }

    #[test]
    fn voice_notes_and_other_ima_adpcm_wavs_play_whole_at_their_pitch() {
        // a voice note as the recorder writes it: a 1 kHz tone, a second
        let mut rec = rp_voice::Recorder::new();
        let mut file = rp_voice::header(0, 0).to_vec();
        let frames: Vec<u32> = (0..44_100)
            .map(|k| {
                let t = f64::from(k) / 44_100.0;
                u32::from(
                    ((2.0 * core::f64::consts::PI * 1000.0 * t).sin() * 12_000.0) as i16 as u16,
                )
            })
            .collect();
        rec.push(&frames, &mut |b| file.extend_from_slice(b));
        let h = rec.finish(&mut |b| file.extend_from_slice(b));
        file[..rp_voice::HEADER].copy_from_slice(&h);
        for (piece, ask) in [(777, 300), (CHUNK, 1152)] {
            let (got, p) = played(&file, piece, ask);
            assert_eq!((p.kind(), p.source_rate()), (Kind::Wav, 22_050));
            assert_eq!(p.secs(), 1);
            // whole blocks: 22 of 1,017 samples, at 44.1 kHz
            let n = got.len() / 2;
            assert!(n.abs_diff(22 * 1017 * 2) <= 64, "{piece}: {n}");
            let left: Vec<i16> = got[2 * 4410..2 * (4410 + 11_025)]
                .iter()
                .step_by(2)
                .copied()
                .collect();
            let crossings = left.windows(2).filter(|w| (w[0] < 0) != (w[1] < 0)).count();
            assert!(
                crossings.abs_diff(500) <= 2,
                "{crossings} crossings in 0.25 s"
            );
        }
        // a while-recording file (data length 0) plays to its end too
        let mut open = file.clone();
        open[56..60].fill(0);
        let (got, _) = played(&open, 4096, 1152);
        assert!((got.len() / 2).abs_diff(22 * 1017 * 2) <= 64);
        // a PC's mono blocks of 2,048 bytes (4,089 samples, read in pieces)
        // at 44.1 kHz: two blocks, every sample
        let mut pc = rp_voice::header(0, 0).to_vec();
        pc[32..34].copy_from_slice(&2048u16.to_le_bytes());
        pc[24..28].copy_from_slice(&44_100u32.to_le_bytes());
        for _ in 0..2 {
            let mut b = std::vec![0x11u8; 2048];
            b[..4].copy_from_slice(&[0, 0, 0, 0]);
            pc.extend_from_slice(&b);
        }
        let (got, p) = played(&pc, 1000, 1152);
        assert_eq!(p.source_rate(), 44_100);
        assert_eq!(got.len() / 2, 2 * 4089);
        // a part block at the end isn't played, and a block too big for
        // the window, or 3 bits, isn't taken
        pc.truncate(pc.len() - 100);
        let (got, _) = played(&pc, 1000, 1152);
        assert_eq!(got.len() / 2, 4089);
        let mut bad = file.clone();
        bad[34] = 3;
        let (got, p) = played(&bad, 4096, 1152);
        assert!(got.is_empty() && p.ended());
    }

    #[test]
    fn the_wav_format_s_old_codings_play_whole_at_their_pitch() {
        for (file, rate) in [
            (
                &include_bytes!("../../../lib/voice/testdata/mu.wav")[..],
                8_000,
            ),
            (
                &include_bytes!("../../../lib/voice/testdata/a.wav")[..],
                8_000,
            ),
            (
                &include_bytes!("../../../lib/voice/testdata/ms1.wav")[..],
                11_025,
            ),
            (
                &include_bytes!("../../../lib/voice/testdata/ms2.wav")[..],
                22_050,
            ),
            (
                &include_bytes!("../../../lib/voice/testdata/gsm.wav")[..],
                8_000,
            ),
        ] {
            for (piece, ask) in [(777, 300), (CHUNK, 1152)] {
                let (got, p) = played(file, piece, ask);
                assert_eq!((p.kind(), p.source_rate()), (Kind::Wav, rate));
                // (a last block cut short is left out)
                let n = got.len() / 2;
                assert!((20_000..=24_100).contains(&n), "{rate}: {n}");
                let left: Vec<i16> = got[2 * 4410..2 * (4410 + 11_025)]
                    .iter()
                    .step_by(2)
                    .copied()
                    .collect();
                let crossings = left.windows(2).filter(|w| (w[0] < 0) != (w[1] < 0)).count();
                assert!(
                    crossings.abs_diff(500) <= 3,
                    "{rate}: {crossings} in 0.25 s"
                );
            }
        }
    }

    /// Every `.sound` of `RP_FILMS_DIR` (`rp-video` wrote them): its rate,
    /// length and pitch, to hold against how the films were made.
    #[test]
    #[ignore = "needs RP_FILMS_DIR"]
    fn the_films_sounds_play() {
        for f in std::fs::read_dir(std::env::var("RP_FILMS_DIR").unwrap()).unwrap() {
            let path = f.unwrap().path();
            if path.extension().is_none_or(|e| e != "sound") {
                continue;
            }
            let (got, p) = played(&std::fs::read(&path).unwrap(), CHUNK, 1152);
            let left: Vec<i16> = got.iter().step_by(2).copied().collect();
            let second = left.get(22_050..66_150).unwrap_or(&[]);
            let crossings = second
                .windows(2)
                .filter(|w| (w[0] < 0) != (w[1] < 0))
                .count();
            std::eprintln!(
                "{:<26} {:?} {} Hz, {} ms, {} Hz heard, {} skipped",
                path.file_stem().unwrap_or_default().to_string_lossy(),
                p.kind(),
                p.source_rate(),
                left.len() * 10 / 441,
                crossings / 2,
                p.skipped()
            );
        }
    }

    /// A Matroska film's sound as the film program sends it, whole and from
    /// a place sought.
    #[test]
    fn a_film_s_vorbis_and_flac_play() {
        for (file, kind) in [
            (
                &include_bytes!("../../../services/video/testdata/vorbis.ogg")[..],
                Kind::Ogg,
            ),
            (
                &include_bytes!("../../../services/video/testdata/flac.flac")[..],
                Kind::Flac,
            ),
        ] {
            let (got, p) = played(file, 777, 1152);
            assert_eq!((p.kind(), p.source_rate()), (kind, 22_050));
            let n = got.len() / 2;
            assert!((66_000..=72_000).contains(&n), "{n}");
            let left: Vec<i16> = got[2 * 8820..2 * (8820 + 44_100)]
                .iter()
                .step_by(2)
                .copied()
                .collect();
            let crossings = left.windows(2).filter(|w| (w[0] < 0) != (w[1] < 0)).count();
            assert!(crossings.abs_diff(880) <= 4, "{crossings} in a second");
        }
    }

    #[test]
    fn flac_and_wav_play_at_their_pitch_and_length() {
        for (name, file, kind, rate, secs) in [
            (
                "flac16",
                &include_bytes!("../../../lib/flac/data/tone16.flac")[..],
                Kind::Flac,
                44_100,
                0.5,
            ),
            (
                "wav24",
                &include_bytes!("../../../lib/flac/data/tone24-48k.wav")[..],
                Kind::Wav,
                48_000,
                0.5,
            ),
            (
                "wav8",
                &include_bytes!("../../../lib/flac/data/tone8-22k-mono.wav")[..],
                Kind::Wav,
                22_050,
                0.5,
            ),
        ] {
            for (piece, ask) in [(777, 300), (CHUNK, 1152)] {
                let (got, p) = played(file, piece, ask);
                assert_eq!(p.kind(), kind, "{name}");
                assert_eq!(p.source_rate(), rate, "{name}");
                assert!(p.ended(), "{name}");
                let n = got.len() / 2;
                let want = (secs * 44_100.0) as usize;
                assert!(
                    n.abs_diff(want) <= 64,
                    "{name} {piece}: {n} frames of {want}"
                );
                let mid = &got[2 * 4410..2 * (4410 + 11_025)];
                let left: Vec<i16> = mid.iter().step_by(2).copied().collect();
                let crossings = left.windows(2).filter(|w| (w[0] < 0) != (w[1] < 0)).count();
                assert!(
                    crossings.abs_diff(500) <= 2,
                    "{name}: {crossings} crossings in 0.25 s"
                );
                let peak = left.iter().map(|v| v.unsigned_abs()).max().unwrap();
                assert!(peak > 2000, "{name}: a tone, not silence ({peak})");
            }
        }
        // the 24-bit 96 kHz FLAC: tone and noise, through the conversion
        let file = &include_bytes!("../../../lib/flac/data/hires24.flac")[..];
        let (got, p) = played(file, 4096, 512);
        assert_eq!(
            (p.kind(), p.source_rate(), p.rate()),
            (Kind::Flac, 96_000, 44_100)
        );
        assert!((got.len() / 2).abs_diff(13_230) <= 64, "{}", got.len() / 2);
    }

    /// A FLAC's cover (a PICTURE block, here 300 KB of sync-like bytes) is
    /// stepped over by its length, never read, and the song plays whole.
    #[test]
    fn a_flac_cover_is_stepped_over_unread() {
        let src = &include_bytes!("../../../lib/flac/data/tone16.flac")[..];
        let pic = 300_000usize;
        let mut file = src[..rp_flac::HEAD].to_vec();
        file[4] &= 0x7F;
        file.extend_from_slice(&[6, (pic >> 16) as u8, (pic >> 8) as u8, pic as u8]);
        file.extend(std::iter::repeat_n(0xFF, pic));
        file.extend_from_slice(&src[rp_flac::HEAD..]);
        let mut p = boxed();
        p.open(file.len() as u64);
        let mut asked = Vec::new();
        let mut buf = [0i16; 512];
        let mut out = 0;
        while !p.ended() {
            if let Some((at, room)) = p.wants() {
                let at = at as usize;
                let n = room.len().min(file.len() - at);
                room[..n].copy_from_slice(&file[at..at + n]);
                asked.push(at..at + n);
                p.got(n);
            }
            out += p.take(&mut buf);
        }
        let cover = rp_flac::HEAD + 4..rp_flac::HEAD + 4 + pic;
        let read: usize = asked
            .iter()
            .map(|r| {
                r.end
                    .min(cover.end)
                    .saturating_sub(r.start.max(cover.start))
            })
            .sum();
        assert!(read <= CHUNK, "the cover read: {read} bytes");
        let (whole, _) = played(src, 4096, 512);
        assert_eq!(out, whole.len() / 2, "the song whole");
    }

    #[test]
    fn a_tag_bigger_than_the_window_is_stepped_over_unread() {
        // An ID3v2 tag of 300 KB (an album picture), full of frame syncs.
        let tag = 300_000usize;
        let mut file = std::vec![0xFFu8; 10 + tag];
        file[..6].copy_from_slice(b"ID3\x03\x00\x00");
        for (i, b) in file[6..10].iter_mut().enumerate() {
            *b = ((tag >> (7 * (3 - i))) & 0x7F) as u8;
        }
        file.extend_from_slice(SONG);
        let mut p = boxed();
        p.open(file.len() as u64);
        let (first, room) = p.wants().expect("the start");
        assert_eq!(first, 0);
        let n = room.len();
        room.copy_from_slice(&file[..n]);
        p.got(n);
        let (at, _) = p.wants().expect("the song after the tag");
        assert_eq!(at, 10 + tag as u64, "the tag's bytes are never read");
        let (got, _) = played(&file, 2000, 128);
        let want = whole(SONG);
        assert!(got[..want.len()] == want[..]);
    }

    /// AC-3 the same way, a half frame at a time.
    #[test]
    fn a_films_ac3_plays_from_wherever_it_is_cut() {
        let film = include_bytes!("../../../lib/ac3/data/two.ac3");
        let (whole, p) = played(film, 4096, 128);
        assert_eq!(
            (p.kind(), p.source_rate(), p.skipped()),
            (Kind::Ac3, 48_000, 0)
        );
        // 512 bytes a frame of 1,536 samples at 48 kHz, played at 44.1.
        let pairs = film.len() / 512 * 1536 * 441 / 480;
        assert!((whole.len() / 2).abs_diff(pairs) < 64, "{}", whole.len());
        for cut in [1, 200, 511, 512, 900] {
            for piece in [100, 1500, 60_000] {
                let (got, p) = played(&film[cut..], piece, 128);
                assert_eq!((p.kind(), p.skipped()), (Kind::Ac3, 0), "{cut}");
                let gone = cut.div_ceil(512) * 1536 * 441 / 480;
                assert!((got.len() / 2 + gone).abs_diff(pairs) < 64, "{cut}");
            }
        }
    }

    /// A film's sound (ADR-0042 amendment A4): Layer II cut anywhere, as a
    /// seek leaves it, is found by its headers and played whole, whatever
    /// a read brings; an MP3 is never taken for it.
    #[test]
    fn a_films_layer_ii_plays_from_wherever_it_is_cut() {
        let film = include_bytes!("../../../lib/mp3/data/film-128k.mp2");
        let mut d = std::boxed::Box::new(rp_mp3::Decoder::new());
        let (whole, p) = played(film, 4096, 128);
        assert_eq!(p.kind(), Kind::Mp2);
        assert_eq!((p.source_rate(), p.skipped()), (48_000, 0));
        // 42 frames of 1,152 at 48 kHz, played at 44.1.
        let pairs = film.len() / 384 * 1152 * 441 / 480;
        assert!((whole.len() / 2).abs_diff(pairs) < 64, "{}", whole.len());
        for cut in [1, 200, 383, 384, 700] {
            for piece in [100, 1500, 60_000] {
                let (got, p) = played(&film[cut..], piece, 128);
                assert_eq!((p.kind(), p.skipped()), (Kind::Mp2, 0), "{cut}");
                let gone = cut.div_ceil(384) * 1152 * 441 / 480;
                assert!((got.len() / 2 + gone).abs_diff(pairs) < 64, "{cut}");
            }
        }
        // (the decoder's own frames, for the sound itself)
        let mut pcm = [[0; 1152]; 2];
        assert!(d.layer2(&film[..384], &mut pcm).is_some());
        for song in [SONG, include_bytes!("../../../lib/mp3/data/tone-48k.mp3")] {
            assert_eq!(played(song, 1500, 128).1.kind(), Kind::Mp3);
        }
    }

    #[test]
    fn junk_and_a_cut_file_end_the_song_without_a_hang() {
        // Junk longer than the window before the song, and the song cut
        // mid-frame: what can be played is, then it ends.
        let mut file = std::vec![0x55u8; 3 * WINDOW + 17];
        file.extend_from_slice(&SONG[..SONG.len() / 3]);
        let (got, p) = played(&file, 1500, 128);
        assert!(got.len() > 2 * 5_000, "the song after the junk plays");
        assert!(p.ended());
        // Nothing at all: an empty file, and one of junk only.
        let (got, _) = played(&[], 100, 128);
        assert!(got.is_empty());
        let (got, _) = played(&[0x55; 20_000], 4096, 128);
        assert!(got.is_empty());
        // The card stops giving bytes mid-song: the song ends there.
        let mut p = boxed();
        p.open(SONG.len() as u64);
        let (_, room) = p.wants().unwrap();
        let n = room.len();
        room.copy_from_slice(&SONG[..n]);
        p.got(n);
        let mut buf = [0i16; 256];
        let mut total = 0;
        for _ in 0..100_000 {
            if p.wants().is_some() {
                p.got(0);
            }
            total += p.take(&mut buf);
            if p.ended() {
                break;
            }
        }
        assert!(p.ended() && total > 0);
    }

    const STEREO44: &[u8] = include_bytes!("../../../lib/aac/data/stereo44.aac");
    const STEREO44_PCM: &[u8] = include_bytes!("../../../lib/aac/data/stereo44.pcm");

    fn pcm16(b: &[u8]) -> Vec<i16> {
        b.as_chunks::<2>()
            .0
            .iter()
            .map(|p| i16::from_le_bytes(*p))
            .collect()
    }

    /// An M4A (moov first and moov last, in pieces of any size) and raw
    /// ADTS play FFmpeg's decode of the same stream, sample for sample
    /// (one step of rounding at most).
    #[test]
    fn m4a_and_adts_play_ffmpeg_s_decode() {
        let want = pcm16(STEREO44_PCM);
        for (name, file, kind) in [
            ("adts", STEREO44, Kind::Adts),
            (
                "moov first",
                &include_bytes!("../../../lib/aac/data/stereo44-fast.m4a")[..],
                Kind::M4a,
            ),
            (
                "moov last",
                &include_bytes!("../../../lib/aac/data/stereo44-late.m4a")[..],
                Kind::M4a,
            ),
        ] {
            for (piece, ask) in [(97, 300), (CHUNK, 1152), (WINDOW, 64)] {
                let (got, p) = played(file, piece, ask);
                assert_eq!((p.kind(), p.source_rate()), (kind, 44_100), "{name}");
                assert!(
                    got.len() >= want.len() - 2048,
                    "{name}: {} of {}",
                    got.len(),
                    want.len()
                );
                let worst = got
                    .iter()
                    .zip(&want)
                    .map(|(a, b)| (i32::from(*a) - i32::from(*b)).abs())
                    .max()
                    .unwrap();
                assert!(worst <= 1, "{name} {piece}: {worst} steps from FFmpeg's");
            }
        }
    }

    /// HE-AAC (C120): raw ADTS (SBR implicit, its header the core's 22.05
    /// kHz) and M4A (the encoder's explicit signal) play at 44.1 kHz,
    /// 2048 samples a frame served in pieces, as FFmpeg decodes them: one
    /// step past the first frame, as rp-aac's own test holds them.
    #[test]
    fn he_aac_plays_ffmpeg_s_decode() {
        let want = pcm16(include_bytes!("../../../lib/aac/data/he44.pcm"));
        for (name, file, kind) in [
            (
                "adts",
                &include_bytes!("../../../lib/aac/data/he44.aac")[..],
                Kind::Adts,
            ),
            (
                "m4a",
                &include_bytes!("../../../lib/aac/data/he44.m4a")[..],
                Kind::M4a,
            ),
        ] {
            for (piece, ask) in [(97, 300), (CHUNK, 1152), (WINDOW, 64)] {
                let (got, p) = played(file, piece, ask);
                assert_eq!((p.kind(), p.source_rate()), (kind, 44_100), "{name}");
                assert_eq!(got.len(), want.len(), "{name} {piece}");
                let worst = got[4096..]
                    .iter()
                    .zip(&want[4096..])
                    .map(|(a, b)| (i32::from(*a) - i32::from(*b)).abs())
                    .max()
                    .unwrap();
                assert!(worst <= 1, "{name} {piece}: {worst} steps from FFmpeg's");
            }
        }
    }

    /// R759: Apple Lossless in M4A plays exactly as FFmpeg decodes it (no
    /// conversion at 44.1 kHz: 16-bit sample for sample, 24-bit within the
    /// dither's one step), mono doubled, however the file is read.
    #[test]
    fn alac_plays_ffmpeg_s_decode() {
        for (name, file, want, bits, ch) in [
            (
                "16-bit stereo",
                &include_bytes!("../../../lib/alac/data/alac16-stereo.m4a")[..],
                &include_bytes!("../../../lib/alac/data/alac16-stereo.pcm")[..],
                16,
                2,
            ),
            (
                "16-bit mono with gaps",
                &include_bytes!("../../../lib/alac/data/alac16-mono-gaps.m4a")[..],
                &include_bytes!("../../../lib/alac/data/alac16-mono-gaps.pcm")[..],
                16,
                1,
            ),
            (
                "24-bit stereo",
                &include_bytes!("../../../lib/alac/data/alac24-stereo.m4a")[..],
                &include_bytes!("../../../lib/alac/data/alac24-stereo.pcm")[..],
                24,
                2,
            ),
        ] {
            let src: Vec<i32> = if bits == 16 {
                want.as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| i32::from(i16::from_le_bytes(*c)))
                    .collect()
            } else {
                // the 24 bits rounded to 16: the dither moves a sample
                // one step either side of it
                want.as_chunks::<4>()
                    .0
                    .iter()
                    .map(|c| ((i32::from_le_bytes(*c) >> 8) + 128) >> 8)
                    .collect()
            };
            // as the player gives it: stereo, mono doubled
            let mut st = Vec::new();
            for f in src.chunks(ch) {
                st.push(f[0]);
                st.push(f[ch - 1]);
            }
            for (piece, ask) in [(97, 300), (CHUNK, 1152), (WINDOW, 64)] {
                let (got, p) = played(file, piece, ask);
                assert_eq!((p.kind(), p.source_rate()), (Kind::M4a, 44_100), "{name}");
                assert_eq!(got.len(), st.len(), "{name} {piece}: every sample, no more");
                let worst = got
                    .iter()
                    .zip(&st)
                    .map(|(a, b)| (i32::from(*a) - *b).abs())
                    .max()
                    .unwrap();
                let allowed = if bits == 16 { 0 } else { 1 };
                assert!(
                    worst <= allowed,
                    "{name} {piece}: {worst} steps from FFmpeg's"
                );
                assert_eq!(p.skipped(), 0, "{name} {piece}");
            }
        }
    }

    /// A song by Windows' own encoder, longer than the window.
    const WMA: &[u8] = include_bytes!("../../../lib/wma/data/win-44100-2-96.wma");
    const LOSSLESS: &[u8] = include_bytes!("../../../lib/wma/data/win-44100-2-lossless.wma");
    const PRO: &[u8] = include_bytes!("../../../lib/wma/data/win-44100-2-64-pro.wma");

    /// The song's sound by its decoder, the file read whole.
    fn wma_whole(file: &[u8]) -> Vec<i16> {
        let mut src = file;
        let asf = rp_asf::Asf::open(&mut src).unwrap();
        let s = asf.sound.unwrap();
        let (channels, block) = (s.channels.into(), s.block as usize);
        let c = rp_wma::Config::new(s.coding, channels, s.rate, s.speed, block, s.setup.bytes());
        let (mut d, mut room) = (rp_wma::Decoder::new(), std::vec![0; rp_wma::ROOM]);
        d.start(&mut room, c.unwrap());
        let (mut bytes, mut walk) = (Vec::new(), asf.walk(0));
        while let Some(p) = walk.next(&asf, &mut src) {
            bytes.extend_from_slice(&file[p.at as usize..][..p.len as usize]);
        }
        let (mut out, mut pcm) = (Vec::new(), [[0i16; rp_wma::FRAME]; 2]);
        for b in bytes.chunks_exact(block).chain([&[][..]]) {
            for _ in 0..d.packet(&mut room, b) {
                let good = d.frame(&mut room);
                if d.over() {
                    break;
                }
                assert!(good);
                let n = d.config().frame();
                d.out16(&room, 0, pcm.each_mut().map(|c| &mut c[..]), n);
                out.extend((0..n).flat_map(|k| [pcm[0][k], pcm[1][k]]));
            }
        }
        out.split_off(2 * s.early() * d.config().frame())
    }

    /// A Windows Media song plays its decoder's sound, sample for sample,
    /// however its file is read; its first two frames are no part of it.
    #[test]
    fn wma_plays_its_decoder_s_sound() {
        let songs = [(WMA, 97, 300), (WMA, CHUNK, 1152), (WMA, WINDOW, 64)];
        for (file, piece, ask) in songs
            .into_iter()
            .chain([(PRO, 97, 300), (PRO, CHUNK, 1152)])
            .chain([(LOSSLESS, 97, 300), (LOSSLESS, CHUNK, 1152)])
        {
            let want = wma_whole(file);
            let (got, p) = played(file, piece, ask);
            assert_eq!((p.kind(), p.source_rate()), (Kind::Wma, 44_100));
            assert_eq!((p.skipped(), got.len()), (0, want.len()), "{piece}");
            assert!(got == want, "{piece}");
            let ms = got.len() as u64 / 2 * 1000 / 44_100;
            assert!(ms.abs_diff(1000 * u64::from(p.secs())) < 1000, "{ms}");
        }
    }

    /// A film's Windows Media sound, its blocks after `rp-asf`'s note, is
    /// the song's, sample for sample.
    #[test]
    fn a_films_wma_is_the_songs() {
        for file in [WMA, PRO, LOSSLESS] {
            let want = wma_whole(file);
            let asf = rp_asf::Asf::open(&mut { file }).unwrap();
            let mut sent = asf.sound.unwrap().head().to_vec();
            let mut walk = asf.walk(0);
            while let Some(p) = walk.next(&asf, &mut { file }) {
                sent.extend_from_slice(&file[p.at as usize..][..p.len as usize]);
            }
            for (piece, ask) in [(97, 300), (CHUNK, 1152)] {
                let (got, p) = played(&sent, piece, ask);
                assert_eq!((p.kind(), p.skipped()), (Kind::Wma, 0));
                assert!(got == want, "{piece}: {} of {}", got.len(), want.len());
            }
            // Cut anywhere, or a note that lies: it ends.
            for cut in [10, 32, 33, 700, sent.len() - 1] {
                let _ = played(&sent[..cut], 500, 1152);
            }
            for at in 8..32 {
                let mut b = sent[..9_000].to_vec();
                b[at] = 0xFF;
                let _ = played(&b, 500, 1152);
            }
        }
    }

    /// A damaged Windows Media song, or one cut short, ends: never a stop,
    /// nor a fault.
    #[test]
    fn a_damaged_wma_ends() {
        let mut seed = 7u32;
        for turn in 0..60 {
            let mut next = || {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 8) as usize
            };
            let mut b = [WMA, PRO, LOSSLESS][turn / 2 % 3].to_vec();
            for _ in 0..1 + next() % 40 {
                let most = if turn % 2 == 0 { 2_000 } else { b.len() };
                let at = next() % most;
                b[at] = next() as u8;
            }
            if turn % 3 == 0 {
                b.truncate(next() % b.len());
            }
            if !b.is_empty() {
                let _ = played(&b, 5_000, 1_152);
            }
        }
    }

    /// A Windows Media seek lands near the place asked for, says where it
    /// is, and plays the song's own sound from there: by a rate that
    /// varies too (a length told wrong has the first guess miss).
    #[test]
    fn a_wma_seek_lands_where_it_says() {
        for (file, wrong) in [(WMA, 1), (WMA, 2), (PRO, 1), (PRO, 2), (LOSSLESS, 1)] {
            let song = wma_whole(file);
            for part in [0, 100, 333, 500, 800 / wrong] {
                // (that song is two seconds, too short to go on from there)
                if part == 800 && file.len() == LOSSLESS.len() {
                    continue;
                }
                let (mut p, mut buf) = (boxed(), [0i16; 2048]);
                p.open(file.len() as u64);
                let mut turns = 0;
                let mut take = |p: &mut Player, buf: &mut [i16]| loop {
                    if let Some((at, room)) = p.wants() {
                        let n = room.len().min(file.len() - at as usize);
                        room[..n].copy_from_slice(&file[at as usize..][..n]);
                        p.got(n);
                    }
                    let n = p.take(buf);
                    turns += 1;
                    assert!(turns < 10_000, "it stopped");
                    if n > 0 {
                        break n;
                    }
                };
                take(&mut p, &mut buf);
                let whole = p.wma.asf.length;
                p.wma.asf.length *= wrong as u32;
                assert!(p.seek(part));
                let mut got = Vec::new();
                while got.len() < 20_000 {
                    let n = take(&mut p, &mut buf);
                    got.extend_from_slice(&buf[..2 * n]);
                }
                let at = p.played() as usize - got.len() / 2;
                let asked = u64::from(whole) * wrong as u64 * u64::from(part) / 1000;
                let off = (at as u64 * 1000 / 44_100).abs_diff(asked);
                // (two packets, or two blocks where one fills more than one)
                let s = p.wma.asf.sound.unwrap();
                let near = if p.wma.early == 0 { 4 } else { 2 };
                let near =
                    near * u64::from((whole / p.wma.asf.count()).max(1000 * s.block / s.speed));
                assert!(off <= near, "{part}: {off} ms off, not {near}");
                // sample for sample, where it says it is
                assert!(song[2 * at..].starts_with(&got), "{part}: not at {at}");
            }
        }
    }

    /// An ALAC seek lands on the packet holding the place, exact: its
    /// packets stand alone, so the sound after is the whole song's there.
    #[test]
    fn an_alac_seek_lands_exactly() {
        let file = &include_bytes!("../../../lib/alac/data/alac16-stereo.m4a")[..];
        let (whole_song, _) = played(file, 4096, 1024);
        for part in [0, 333, 500, 900] {
            let mut p = boxed();
            p.open(file.len() as u64);
            let mut buf = std::vec![0i16; 2 * 256];
            let feed = |p: &mut Player| {
                if let Some((at, room)) = p.wants() {
                    let at = at as usize;
                    let n = room.len().min(file.len() - at);
                    room[..n].copy_from_slice(&file[at..at + n]);
                    p.got(n);
                }
            };
            while p.played() < 1000 {
                feed(&mut p);
                p.take(&mut buf);
            }
            assert!(p.seek(part), "{part}");
            let at = p.played() as usize;
            let mut out = Vec::new();
            let mut turns = 0;
            while !p.ended() {
                feed(&mut p);
                let n = p.take(&mut buf);
                out.extend_from_slice(&buf[..n * 2]);
                turns += 1;
                assert!(turns < 100_000);
            }
            assert!(out.len() > 1000, "{part}: {} after", out.len());
            assert_eq!(&out[..], &whole_song[2 * at..], "{part}: landed at {at}");
        }
    }

    /// A song encoded straight to MP4 is trimmed by its edit list: the
    /// encoder's priming before it and the padding after are never heard,
    /// so an album plays gapless. The tone was made 6.000 s long, and is
    /// exactly that through the conversion from 16 kHz (FFmpeg's decode
    /// keeps the last frame's padding: 256 frames more), batches of its
    /// tables read as it plays.
    #[test]
    fn an_m4a_is_trimmed_gapless_by_its_edit() {
        let file = &include_bytes!("../../../lib/aac/data/long16.m4a")[..];
        let want = pcm16(include_bytes!("../../../lib/aac/data/long16.pcm"));
        let (got, p) = played(file, 1000, 512);
        assert_eq!(
            (p.kind(), p.source_rate(), p.rate()),
            (Kind::M4a, 16_000, 44_100)
        );
        assert_eq!(p.m4a.skip, 1024, "FFmpeg's priming, from the edit");
        let n = got.len() / 2;
        assert_eq!(n, 6 * 44_100);
        assert_eq!(want.len(), 6 * 16_000 + 256, "FFmpeg's, the padding kept");
        assert_eq!(p.secs(), 6);
        // 500 Hz throughout: the tone's pitch after the conversion
        let left: Vec<i16> = got[2 * 4410..2 * (4410 + 44_100)]
            .iter()
            .step_by(2)
            .copied()
            .collect();
        let crossings = left.windows(2).filter(|w| (w[0] < 0) != (w[1] < 0)).count();
        assert!(
            crossings.abs_diff(1000) <= 3,
            "{crossings} crossings in 1 s"
        );
        assert!(p.skipped() == 0);
    }

    /// An M4A seek lands at its part: the tables walked to the landing's
    /// chunk and sample (batches crossed on the way), the sound there the
    /// song's own, the seconds counted from it.
    /// Ogg Vorbis plays as FFmpeg decodes it (one step of rounding at
    /// most), however the card's reads cut its pages, and ends exactly at
    /// its last page's granule (the encoded 0.6 s).
    #[test]
    fn ogg_vorbis_plays_ffmpeg_s_decode() {
        for (name, file, want, ch) in [
            (
                "stereo",
                &include_bytes!("../../../lib/vorbis/data/stereo-q3.ogg")[..],
                &include_bytes!("../../../lib/vorbis/data/stereo-q3.pcm")[..],
                2,
            ),
            (
                "mono",
                &include_bytes!("../../../lib/vorbis/data/clicks-mono.ogg")[..],
                &include_bytes!("../../../lib/vorbis/data/clicks-mono.pcm")[..],
                1,
            ),
        ] {
            let want = pcm16(want);
            for (piece, ask) in [(97, 300), (CHUNK, 1152), (WINDOW, 64)] {
                let (got, p) = played(file, piece, ask);
                assert_eq!((p.kind(), p.source_rate()), (Kind::Ogg, 44_100), "{name}");
                assert_eq!(
                    got.len(),
                    2 * 26_460,
                    "{name} {piece}: the granule's length"
                );
                let worst = got
                    .chunks(2)
                    .zip(want.chunks(ch))
                    .map(|(a, b)| {
                        let l = (i32::from(a[0]) - i32::from(b[0])).abs();
                        let r = (i32::from(a[1]) - i32::from(b[ch - 1])).abs();
                        l.max(r)
                    })
                    .max()
                    .unwrap();
                assert!(worst <= 1, "{name} {piece}: {worst} steps from FFmpeg's");
                assert_eq!(p.skipped(), 0, "{name} {piece}");
            }
        }
    }

    /// A song longer than the window: its length from its last page (read
    /// once, from the file's end, before the music), exactly what plays.
    #[test]
    fn an_ogg_s_length_is_its_last_page_s() {
        let file = &include_bytes!("../../../lib/vorbis/data/long44.ogg")[..];
        assert!(file.len() > WINDOW);
        let (got, p) = played(file, 3000, 700);
        assert_eq!(got.len(), 2 * 8 * 44_100);
        assert_eq!((p.secs(), p.ogg.total), (8, 8 * 44_100));
        assert_eq!(p.skipped(), 0);
        let (again, _) = played(file, WINDOW, 1152);
        assert_eq!(got, again, "the same however it is read");
    }

    #[test]
    fn an_ogg_seek_lands_at_its_part() {
        let file = &include_bytes!("../../../lib/vorbis/data/long44.ogg")[..];
        let (whole_song, _) = played(file, 4096, 1024);
        for part in [500, 120, 900] {
            let mut p = boxed();
            p.open(file.len() as u64);
            let mut buf = std::vec![0i16; 2 * 256];
            let feed = |p: &mut Player| {
                if let Some((at, room)) = p.wants() {
                    let at = at as usize;
                    let n = room.len().min(file.len() - at);
                    room[..n].copy_from_slice(&file[at..at + n]);
                    p.got(n);
                }
            };
            while p.played() < 4410 {
                feed(&mut p);
                p.take(&mut buf);
            }
            assert!(p.seek(part));
            let mut out = Vec::new();
            let mut turns = 0;
            while out.len() < 2 * 22_050 {
                feed(&mut p);
                let n = p.take(&mut buf);
                out.extend_from_slice(&buf[..n * 2]);
                turns += 1;
                assert!(turns < 100_000);
            }
            // counted from the granule of the page it landed on, and the
            // sound there is the whole song's at that place, sample exact
            let at = p.played() as usize - out.len() / 2;
            let want = 8 * 44_100 * usize::from(part) / 1000;
            assert!(at.abs_diff(want) < 44_100 / 2, "{part}: landed at {at}");
            let from = at * 2;
            assert_eq!(&out[..], &whole_song[from..from + out.len()], "{part}");
        }
    }

    #[test]
    fn a_broken_ogg_ends_without_a_hang() {
        let file = &include_bytes!("../../../lib/vorbis/data/long44.ogg")[..];
        let mut seed = 77u32;
        for cut in [10, 60, 4000, 30_000, file.len() - 9] {
            let (_, p) = played(&file[..cut], 1000, 300);
            assert!(p.ended());
        }
        // one page's bytes damaged (its checksum fails): passed by
        let mut bad = file.to_vec();
        for _ in 0..40 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let i = 16_000 + (seed >> 8) as usize % 8000;
            bad[i] ^= (seed >> 2) as u8 | 1;
        }
        let (got, p) = played(&bad, 2000, 500);
        assert!(p.skipped() > 0);
        assert!(
            got.len() > 2 * 6 * 44_100,
            "the good pages still play: {}",
            got.len()
        );
    }

    /// A WAV of 16-bit samples (libopus' decode played as a reference
    /// through the same resampler).
    fn wav16(pcm: &[u8], ch: u16, rate: u32) -> Vec<u8> {
        let mut w = Vec::new();
        let n = pcm.len() as u32;
        w.extend_from_slice(b"RIFF");
        w.extend_from_slice(&(36 + n).to_le_bytes());
        w.extend_from_slice(b"WAVEfmt ");
        w.extend_from_slice(&16u32.to_le_bytes());
        w.extend_from_slice(&1u16.to_le_bytes());
        w.extend_from_slice(&ch.to_le_bytes());
        w.extend_from_slice(&rate.to_le_bytes());
        w.extend_from_slice(&(rate * 2 * u32::from(ch)).to_le_bytes());
        w.extend_from_slice(&(2 * ch).to_le_bytes());
        w.extend_from_slice(&16u16.to_le_bytes());
        w.extend_from_slice(b"data");
        w.extend_from_slice(&n.to_le_bytes());
        w.extend_from_slice(pcm);
        w
    }

    /// R758: Ogg Opus plays libopus' own decode (the same samples through
    /// the same 48 to 44.1 kHz resampler as its PCM in a WAV), mono and
    /// stereo, however the file comes in.
    #[test]
    fn ogg_opus_plays_libopus_decode() {
        for (name, file, want, ch) in [
            (
                "stereo",
                &include_bytes!("../../../lib/opus/data/celt20-music-128k.opus")[..],
                &include_bytes!("../../../lib/opus/data/celt20-music-128k.pcm")[..],
                2,
            ),
            (
                "mono",
                &include_bytes!("../../../lib/opus/data/celt10-clicks-mono.opus")[..],
                &include_bytes!("../../../lib/opus/data/celt10-clicks-mono.pcm")[..],
                1,
            ),
            (
                "SILK stereo, 60 ms",
                &include_bytes!("../../../lib/opus/data/silk-wb-stereo-60ms.opus")[..],
                &include_bytes!("../../../lib/opus/data/silk-wb-stereo-60ms.pcm")[..],
                2,
            ),
            (
                "hybrid and CELT",
                &include_bytes!("../../../lib/opus/data/audio-clicks-60ms.opus")[..],
                &include_bytes!("../../../lib/opus/data/audio-clicks-60ms.pcm")[..],
                1,
            ),
        ] {
            let (want, _) = played(&wav16(want, ch, 48_000), 4096, 1152);
            for (piece, ask) in [(97, 300), (CHUNK, 1152), (WINDOW, 64)] {
                let (got, p) = played(file, piece, ask);
                assert_eq!((p.kind(), p.source_rate()), (Kind::Ogg, 48_000), "{name}");
                assert_eq!(
                    got.len(),
                    want.len(),
                    "{name} {piece}: the granule's length"
                );
                let worst = got
                    .iter()
                    .zip(&want)
                    .map(|(a, b)| (i32::from(*a) - i32::from(*b)).abs())
                    .max()
                    .unwrap();
                assert!(worst <= 2, "{name} {piece}: {worst} steps from libopus'");
                assert_eq!(p.skipped(), 0, "{name} {piece}");
            }
        }
    }

    /// An Opus song longer than the window: its length from its last page
    /// less the pre-skip, and its bit rate from the file over that.
    #[test]
    fn an_opus_length_is_its_last_page_s() {
        let file = &include_bytes!("../../../lib/opus/data/long48.opus")[..];
        assert!(file.len() > WINDOW);
        let (got, p) = played(file, 3000, 700);
        assert_eq!(p.secs(), 8);
        let frames = got.len() as u64 / 2;
        assert!(frames.abs_diff(8 * 44_100) <= 1, "{frames}");
        assert!((90_000..110_000).contains(&p.bitrate), "{}", p.bitrate);
        assert_eq!(p.skipped(), 0);
        let (again, _) = played(file, WINDOW, 1152);
        assert_eq!(got, again, "the same however it is read");
    }

    /// A seek lands where it was asked, the decoder settled by its 80 ms of
    /// pre-roll. The output's 44.1 kHz restarts at its own phase of the
    /// 48 kHz source after a seek, so the check is the place to within an
    /// output sample and the sound's likeness to the whole song's there
    /// (correlation over 0.995), not each sample.
    #[test]
    fn an_opus_seek_lands_at_its_part() {
        let file = &include_bytes!("../../../lib/opus/data/long48.opus")[..];
        let (whole_song, _) = played(file, 4096, 1024);
        for part in [500, 120, 900] {
            let mut p = boxed();
            p.open(file.len() as u64);
            let mut buf = std::vec![0i16; 2 * 256];
            let feed = |p: &mut Player| {
                if let Some((at, room)) = p.wants() {
                    let at = at as usize;
                    let n = room.len().min(file.len() - at);
                    room[..n].copy_from_slice(&file[at..at + n]);
                    p.got(n);
                }
            };
            while p.played() < 4410 {
                feed(&mut p);
                p.take(&mut buf);
            }
            assert!(p.seek(part));
            let mut out = Vec::new();
            let mut turns = 0;
            while out.len() < 2 * 22_050 {
                feed(&mut p);
                let n = p.take(&mut buf);
                out.extend_from_slice(&buf[..n * 2]);
                turns += 1;
                assert!(turns < 100_000);
            }
            let at = p.played() as usize - out.len() / 2;
            let want = 8 * 44_100 * usize::from(part) / 1000;
            assert!(at.abs_diff(want) < 44_100 / 2, "{part}: landed at {at}");
            // the best match within 50 frames of the counted place
            let corr = |sh: i64| -> f64 {
                let f = (2 * at) as i64 + 2 * sh;
                let w = &whole_song[f as usize..f as usize + out.len()];
                let (mut ab, mut aa, mut bb) = (0f64, 0f64, 0f64);
                for (x, y) in out.iter().zip(w) {
                    let (x, y) = (f64::from(*x), f64::from(*y));
                    ab += x * y;
                    aa += x * x;
                    bb += y * y;
                }
                ab / (aa * bb).sqrt().max(1.0)
            };
            let (best, c) = (-50i64..=50)
                .map(|sh| (sh, corr(sh)))
                .fold((0, -1.0), |b, x| if x.1 > b.1 { x } else { b });
            assert!(
                best.abs() <= 1,
                "{part}: the sound is {best} frames from its counted place"
            );
            assert!(c > 0.995, "{part}: correlation {c}");
        }
    }

    #[test]
    fn an_m4a_seek_lands_at_its_part() {
        let file = &include_bytes!("../../../lib/aac/data/long16.m4a")[..];
        let (whole_song, _) = played(file, 4096, 1024);
        let mut p = boxed();
        p.open(file.len() as u64);
        let mut buf = std::vec![0i16; 2 * 256];
        let feed = |p: &mut Player| {
            if let Some((at, room)) = p.wants() {
                let at = at as usize;
                let n = room.len().min(file.len() - at);
                room[..n].copy_from_slice(&file[at..at + n]);
                p.got(n);
            }
        };
        while p.played() < 4410 {
            feed(&mut p);
            p.take(&mut buf);
        }
        assert!(p.seek(500));
        let at = p.played();
        assert!(
            (at as i64 - 3 * 44_100).abs() < 3000,
            "counted from the part: {at}"
        );
        let mut out = Vec::new();
        let mut turns = 0;
        while out.len() < 2 * 22_050 {
            feed(&mut p);
            let n = p.take(&mut buf);
            out.extend_from_slice(&buf[..n * 2]);
            turns += 1;
            assert!(turns < 100_000);
        }
        // the sound after the seek is the whole song's at that place
        let from = (at as usize) * 2;
        let a = &out[2 * 2048..2 * 20_000];
        let b = &whole_song[from + 2 * 2048..from + 2 * 20_000];
        let worst = a
            .iter()
            .zip(b)
            .map(|(x, y)| (i32::from(*x) - i32::from(*y)).abs())
            .max()
            .unwrap();
        assert!(worst < 600, "{worst}");
    }

    /// Broken MP4s end the song without a hang or a panic: cut anywhere,
    /// a table's count lying, junk boxes.
    #[test]
    fn a_broken_m4a_ends_without_a_hang() {
        let src = &include_bytes!("../../../lib/aac/data/stereo44-fast.m4a")[..];
        for cut in (0..src.len()).step_by(97) {
            let _ = played(&src[..cut], 512, 256);
        }
        let mut bad = src.to_vec();
        for k in (8..1000).step_by(7) {
            let keep = bad[k];
            bad[k] = 0xFF;
            let _ = played(&bad, 4096, 512);
            bad[k] = keep;
        }
    }
}
