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
use rp_mp3::{Decoder, find_frame, id3v2_len};

/// The file's bytes held: a FLAC frame of 8,192 24-bit stereo samples
/// (ffmpeg's at 96 kHz) is about 30 KB, so any song's next frame is held
/// whole (R758); an MP3's 1,045 bytes at most.
pub const WINDOW: usize = 65_536;

/// The most read from the card at once (the loop's other work never waits
/// on a long read; the window is kept topped up by these).
pub const CHUNK: usize = 8192;

/// What a song's file is (R758), from its first bytes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// Not read yet.
    Unknown,
    /// MPEG audio, an ID3v2 tag first or not.
    Mp3,
    /// FLAC (`fLaC`).
    Flac,
    /// WAV (`RIFF` `WAVE`): PCM, 8, 16, 24 or 32 bits.
    Wav,
}

/// A WAV's format and where its samples end.
#[derive(Clone, Copy, Default)]
struct Wav {
    channels: u8,
    bits: u8,
    align: u16,
    rate: u32,
    /// The file's place past the last sample (0: not found yet).
    end: u64,
}

/// The longest frame and the next one's header (MPEG-1 at 320 kbit/s and
/// 32 kHz is 1,441 bytes): the window's tail kept when no frame is found.
const TAIL: usize = 1448;

/// A song being played.
pub struct Player {
    dec: Decoder,
    flac: rp_flac::Decoder,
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
    played: u64,
    /// Frames the decoder could not make (the stream's first, bad data).
    skipped: u32,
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
            dec: Decoder::new(),
            flac: rp_flac::Decoder::new(),
            kind: Kind::Unknown,
            walk: None,
            wav: Wav {
                channels: 0,
                bits: 0,
                align: 0,
                rate: 0,
                end: 0,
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
            skipped: 0,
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

    /// [`new`](Self::new) made straight into `m` (about 250 KB, the FLAC
    /// block the most: never on the stack).
    pub fn make(m: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(m, Player {
            dec: @with Decoder::make,
            flac: @with rp_flac::Decoder::make,
            kind: Kind::Unknown,
            walk: None,
            wav: Wav {
                channels: 0,
                bits: 0,
                align: 0,
                rate: 0,
                end: 0,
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
            skipped: 0,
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

    /// A song of `size` bytes from its start.
    pub fn open(&mut self, size: u64) {
        self.dec.reset();
        (self.have, self.at, self.next, self.size) = (0, 0, 0, size);
        (self.made, self.given, self.played, self.skipped) = (0, 0, 0, 0);
        (self.begun, self.rate, self.ended) = (false, 0, size == 0);
        (self.conv, self.pushed, self.out_n) = (None, 0, 0);
        (self.src_end, self.drained) = (None, false);
        (self.kind, self.walk, self.fpos, self.flen) = (Kind::Unknown, None, 0, 0);
        (self.body, self.bitrate) = (0, 0);
    }

    /// The song's source frames (a channel), from its container: FLAC's
    /// count, WAV's data over its frame size, an MP3's bytes over its
    /// first frame's bit rate (exact for a constant rate); 0 unknown.
    fn src_frames(&self) -> u64 {
        match self.kind {
            Kind::Flac if self.flac.info().total > 0 => self.flac.info().total,
            Kind::Wav if self.wav.align > 0 => {
                self.wav.end.saturating_sub(self.body) / u64::from(self.wav.align)
            }
            _ if self.bitrate > 0 => {
                self.size.saturating_sub(self.body) * 8 * u64::from(self.rate)
                    / u64::from(self.bitrate)
            }
            _ => 0,
        }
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
        let end = match self.kind {
            Kind::Wav => self.wav.end,
            _ => self.size,
        };
        let span = end.saturating_sub(self.body);
        let mut to = self.body + span * part / 1000;
        if self.kind == Kind::Wav && self.wav.align > 0 {
            let a = u64::from(self.wav.align);
            to = self.body + (to - self.body) / a * a;
        }
        self.skip_to(to);
        self.dec.reset();
        (self.made, self.given, self.fpos, self.flen) = (0, 0, 0, 0);
        (self.pushed, self.out_n, self.src_end, self.drained) = (0, 0, None, false);
        self.hist = [[0; 2]; HIST];
        self.ended = false;
        self.played = self.src_frames() * part / 1000 * u64::from(OUT) / u64::from(self.rate);
        self.landed = self.kind != Kind::Flac;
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
        if self.ended || self.next >= self.size {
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

    /// `n` bytes were read into [`Self::wants`]' room (0: the card gave
    /// none; the song ends there rather than wait for ever).
    pub fn got(&mut self, n: usize) {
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
                        self.flac.start(info);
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
    /// not [ended](Self::ended): the window needs the file's next bytes
    /// ([`Self::wants`]).
    pub fn take(&mut self, out: &mut [i16]) -> usize {
        let mut n = 0;
        for pair in out.as_chunks_mut::<2>().0 {
            let Some(s) = self.next_out() else {
                break;
            };
            *pair = s;
            n += 1;
        }
        self.played += n as u64;
        n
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
            Kind::Flac => self.flac_frame(),
            Kind::Wav => self.wav_frame(),
            Kind::Unknown => false,
        }
    }

    /// The next MP3 frame.
    fn mp3_frame(&mut self) -> bool {
        while !self.ended && self.begun {
            let all_read = self.next >= self.size;
            let Some((start, h)) = find_frame(&self.win[..self.have], self.at) else {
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
                self.at = self.at.max(self.have.saturating_sub(TAIL));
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
                self.bitrate = h.bitrate;
            }
            if let Some(m) = self.dec.frame(&self.win[start..end], &mut self.pcm) {
                (self.made, self.given) = (m.samples, 0);
                self.took(m.channels, m.rate);
                return true;
            }
            self.skipped += 1;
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
    fn flac_frame(&mut self) -> bool {
        if !self.flac_walk() {
            return false;
        }
        loop {
            if self.fpos < self.flen {
                let n = (self.flen - self.fpos).min(1152);
                self.flac.out16(self.fpos, &mut self.pcm, n);
                self.fpos += n;
                (self.made, self.given) = (n, 0);
                let (ch, _, _) = self.flac.shape();
                let rate = self.flac.info().rate;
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
            match self.flac.frame(&self.win[s..self.have]) {
                rp_flac::Frame::Ok { len, samples } => {
                    self.at = s + len;
                    (self.fpos, self.flen) = (0, samples);
                    if !self.landed {
                        // counted from the frame's own place, not the guess
                        self.landed = true;
                        let rate = u64::from(self.rate.max(1));
                        self.played = self.flac.first() * u64::from(OUT) / rate;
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
                    let wav = Wav {
                        channels: le16(2) as u8,
                        rate: u32::from_le_bytes([f[4], f[5], f[6], f[7]]),
                        align: le16(12),
                        bits: le16(14) as u8,
                        end: 0,
                    };
                    // integer PCM (1, or the extensible format's), mono or
                    // stereo, 8 to 32 bits; anything else isn't played
                    let ok = (tag == 1 || tag == 0xFFFE)
                        && (1..=2).contains(&wav.channels)
                        && matches!(wav.bits, 8 | 16 | 24 | 32)
                        && usize::from(wav.align)
                            == usize::from(wav.channels) * usize::from(wav.bits) / 8;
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
    fn wav_frame(&mut self) -> bool {
        if !self.wav_walk() {
            return false;
        }
        let w = self.wav;
        let align = usize::from(w.align);
        let left = usize::try_from(w.end.saturating_sub(self.win_start() + self.at as u64))
            .unwrap_or(usize::MAX);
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
                if let Some(m) = self.dec.frame(&self.win[at..end], &mut self.pcm) {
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
    /// eight bars 0..=15). They lead the sound by what is buffered.
    #[must_use]
    pub fn meters(&self) -> [u8; 8] {
        self.dec.meters()
    }

    /// How far through its file the song is, in thousandths (the seek
    /// bar's place: exact for a constant bit rate, near for a variable).
    #[must_use]
    pub fn part(&self) -> u16 {
        let at = self.next.saturating_sub((self.have - self.at) as u64);
        (at * 1000).checked_div(self.size).unwrap_or(0).min(1000) as u16
    }

    /// Frames passed by undecoded.
    #[must_use]
    pub const fn skipped(&self) -> u32 {
        self.skipped
    }
}

/// The pace of a stream sent ahead of real time: how many samples are
/// owed by now, exactly (the headset's clock is 44,100 a second: a
/// player that sends 44,000 runs it dry once a minute).
#[derive(Clone, Copy, Debug)]
pub struct Pace {
    rate: u32,
    lead: u32,
    start: u32,
    sent: u64,
}

impl Pace {
    /// A stream of `rate` samples a second starting at `now` (ms), kept
    /// `lead` samples ahead of real time.
    #[must_use]
    pub const fn new(rate: u32, lead: u32, now: u32) -> Self {
        Self {
            rate,
            lead,
            start: now,
            sent: 0,
        }
    }

    /// Samples to send now. A stream more than a second behind (the loop
    /// was away: a game, a long card write) starts its count again from
    /// now: what it missed is not sent in a burst the headset would drop.
    pub fn owed(&mut self, now: u32) -> u32 {
        let ms = u64::from(now.wrapping_sub(self.start));
        let due = ms * u64::from(self.rate) / 1000 + u64::from(self.lead);
        let owed = due.saturating_sub(self.sent);
        if owed > u64::from(self.rate + self.lead) {
            self.start = now;
            self.sent = 0;
            return self.lead;
        }
        owed as u32
    }

    /// `n` samples were sent.
    pub fn sent(&mut self, n: u32) {
        self.sent += u64::from(n);
    }

    /// How far behind real time the stream is (ms; 0 while its lead
    /// holds).
    #[must_use]
    pub fn behind_ms(&mut self, now: u32) -> u32 {
        let owed = self.owed(now);
        owed.saturating_sub(self.lead) / (self.rate / 1000).max(1)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    #[test]
    fn the_pace_is_exact_and_never_bursts() {
        let mut p = Pace::new(44_100, 4410, 1000);
        assert_eq!(p.owed(1000), 4410, "the lead at once");
        p.sent(4410);
        // an hour of 7 ms passes: every sample of 44,100 a second, no drift
        let mut sent = 4410u64;
        let mut now = 1000u32;
        for _ in 0..(3_600_000 / 7) {
            now += 7;
            let n = p.owed(now);
            assert!(n <= 441, "{n} owed after 7 ms");
            p.sent(n);
            sent += u64::from(n);
        }
        let want = u64::from(now - 1000) * 44_100 / 1000 + 4410;
        assert_eq!(sent, want);
        // the clock's wrap is nothing special
        let mut p = Pace::new(44_100, 4410, u32::MAX - 500);
        let n = p.owed(u32::MAX - 500);
        p.sent(n);
        assert_eq!(p.owed(499), 44_100, "a second across the wrap");
        // away three seconds: the count starts again, only the lead owed
        let mut p = Pace::new(44_100, 4410, 0);
        let n = p.owed(0);
        p.sent(n);
        assert_eq!(p.owed(3000), 4410);
        p.sent(4410);
        assert_eq!(p.owed(3010), 441);
        assert_eq!(p.behind_ms(3010), 0);
        // 210 ms gone, 100 ms of sound sent: 110 ms with nothing to play
        assert_eq!(p.behind_ms(3210), 110);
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

    const SONG: &[u8] = include_bytes!("../../../kernel/mp3/data/bench-128k.mp3");

    /// The whole file decoded at once, as the decoder's own example does:
    /// what the player is held to.
    fn whole(b: &[u8]) -> Vec<i16> {
        let mut d = Decoder::new();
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
    fn played(file: &[u8], piece: usize, ask: usize) -> (Vec<i16>, Player) {
        let mut p = Player::new();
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
    /// and level kept (the owner, kit os-0026: "make it work well with
    /// modern files"; 48 kHz is today's commonest rate after 44.1). Our own
    /// test tones, 1 kHz: 48 kHz stereo and 32 kHz mono.
    #[test]
    fn a_song_at_any_rate_plays_at_its_pitch_length_and_level() {
        for (file, rate, secs) in [
            (
                &include_bytes!("../../../kernel/mp3/data/tone-48k.mp3")[..],
                48_000,
                3,
            ),
            (
                &include_bytes!("../../../kernel/mp3/data/tone-32k-mono.mp3")[..],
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
                &include_bytes!("../../../kernel/mp3/data/tone-48k.mp3")[..],
                3.024,
                1000,
            ),
            (
                "flac",
                &include_bytes!("../../../kernel/flac/data/tone16.flac")[..],
                0.5,
                1000,
            ),
            (
                "wav",
                &include_bytes!("../../../kernel/flac/data/tone24-48k.wav")[..],
                0.5,
                1000,
            ),
        ] {
            let mut p = Player::new();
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
    fn flac_and_wav_play_at_their_pitch_and_length() {
        for (name, file, kind, rate, secs) in [
            (
                "flac16",
                &include_bytes!("../../../kernel/flac/data/tone16.flac")[..],
                Kind::Flac,
                44_100,
                0.5,
            ),
            (
                "wav24",
                &include_bytes!("../../../kernel/flac/data/tone24-48k.wav")[..],
                Kind::Wav,
                48_000,
                0.5,
            ),
            (
                "wav8",
                &include_bytes!("../../../kernel/flac/data/tone8-22k-mono.wav")[..],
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
        let file = &include_bytes!("../../../kernel/flac/data/hires24.flac")[..];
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
        let src = &include_bytes!("../../../kernel/flac/data/tone16.flac")[..];
        let pic = 300_000usize;
        let mut file = src[..rp_flac::HEAD].to_vec();
        file[4] &= 0x7F;
        file.extend_from_slice(&[6, (pic >> 16) as u8, (pic >> 8) as u8, pic as u8]);
        file.extend(std::iter::repeat_n(0xFF, pic));
        file.extend_from_slice(&src[rp_flac::HEAD..]);
        let mut p = Player::new();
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
        let mut p = Player::new();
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
        let mut p = Player::new();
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
}
