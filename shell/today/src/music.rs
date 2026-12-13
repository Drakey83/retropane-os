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

/// The file's bytes held: a 320 kbit/s frame is 1,045 bytes at most, so
/// this is at least seven frames, a quarter second at the highest rate
/// and half a second at 128 kbit/s.
pub const WINDOW: usize = 8192;

/// The longest frame and the next one's header (MPEG-1 at 320 kbit/s and
/// 32 kHz is 1,441 bytes): the window's tail kept when no frame is found.
const TAIL: usize = 1448;

/// A song being played.
pub struct Player {
    dec: Decoder,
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
        }
    }

    /// [`new`](Self::new) made straight into `m` (39 KB: never on the
    /// stack).
    pub fn make(m: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(m, Player {
            dec: @with Decoder::make,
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
    }

    /// The file's place wanted next and the room for it, or `None` while
    /// the window holds enough (or the file is all read). The caller reads
    /// up to the room's length from that place and says how much it got
    /// ([`Self::got`]).
    pub fn wants(&mut self) -> Option<(u64, &mut [u8])> {
        if self.ended || self.next >= self.size {
            return None;
        }
        // A read is worth its trip to the card only for half a window.
        if self.have - self.at > WINDOW / 2 {
            return None;
        }
        self.win.copy_within(self.at..self.have, 0);
        self.have -= self.at;
        self.at = 0;
        let room =
            (WINDOW - self.have).min(usize::try_from(self.size - self.next).unwrap_or(WINDOW));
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
        if !self.begun && (self.have >= 10 || self.next >= self.size) {
            self.begun = true;
            // An ID3v2 tag: stepped over by its own length, unread.
            let tag = id3v2_len(&self.win[..self.have]) as u64;
            if tag > 0 {
                if tag >= self.have as u64 {
                    self.next = tag.min(self.size);
                    self.have = 0;
                } else {
                    self.at = tag as usize;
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
            if let Some(m) = self.dec.frame(&self.win[start..end], &mut self.pcm) {
                (self.made, self.given) = (m.samples, 0);
                self.took(m.channels, m.rate);
                return true;
            }
            self.skipped += 1;
        }
        false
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
