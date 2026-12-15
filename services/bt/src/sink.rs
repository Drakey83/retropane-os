//! A2DP's receive path, the X51v as a phone's speaker (R786 step 3): RTP
//! packets from the media channel in, PCM at the stream's rate out to the
//! mixer. No allocation, no I/O, no floating point.
//!
//! Rule 0, per part (the usual way; ours; why it wins):
//! - **What the buffer holds.** Sinks commonly decode on arrival and hold
//!   PCM: 500 ms of 44.1 kHz stereo is 88 KB. Ours holds the packets'
//!   SBC frames as they came (500 ms at bitpool 53 is 21 KB) and decodes
//!   a frame only as the mixer asks for it, a quarter of the memory
//!   (the memory-first rule) and the same CPU.
//! - **Lost and late packets.** RTP's sequence number and timestamp say
//!   what is missing; a gap is kept in the buffer as silence of exactly
//!   its length (a record, not samples), so everything after it plays at
//!   its own time; a packet older than the one expected is dropped and
//!   counted, never played out of order. A frame that fails its CRC plays
//!   as silence for its length (the decoder refuses it whole).
//! - **The two clocks.** The phone's sample clock and the X51v's I2S clock
//!   differ by tens to hundreds of ppm, so a buffer slowly fills or
//!   empties. Simple sinks drop or repeat a whole sample or frame when the
//!   buffer crosses a line (an audible click each time). Ours smooths the
//!   fill over packets' bursts and runs a PI controller tuned critically
//!   damped for this loop (its plant is 441 samples a 10 ms call times the
//!   ratio; settling about 30 s, no overshoot), whose integral is the
//!   phone's drift itself; a linear interpolator applies the ratio every
//!   sample within ±1000 ppm: the pitch moves by under 2 cents, inaudible,
//!   and nothing is ever dropped or repeated. (Counting arrivals against
//!   samples played was tried first and measured: packets of 896 samples
//!   make it ±1,350 ppm noisy over a half-minute.)
//! - **How deep.** A fixed jitter buffer is either too shallow for a busy
//!   air (the BRF6150 shares it with Wi-Fi) or too deep for video. Ours
//!   starts at 150 ms, grows 50 ms at each underrun up to 500, and after a
//!   clean minute shrinks 10 ms at a time to 60: the depth the air needs,
//!   reported to the phone (AVDTP's delay report) so its video stays in
//!   step.

use rp_sbc::{Decoder, Header};

/// Compressed bytes held: 500 ms at 328 kbit/s (bitpool 53 joint) with
/// room for the records.
pub const RING: usize = 24 * 1024;

/// The jitter buffer's depth: start, step up, step down, bounds (ms).
const START_MS: u16 = 150;
const UP_MS: u16 = 50;
const DOWN_MS: u16 = 10;
const MAX_MS: u16 = 500;
const MIN_MS: u16 = 60;
/// Clean play before the depth shrinks a step (seconds).
const CLEAN_S: u32 = 60;

/// A gap's record in the ring: this byte (never SBC's sync), then the
/// silent samples a channel, two bytes little-endian.
const GAP: u8 = 0x00;
/// A gap longer than this (samples a channel) is a new stream, not a loss.
const MAX_GAP: u32 = 48_000;

/// The ratio's bound, parts per billion (±1000 ppm).
const MAX_PPB: i64 = 1_000_000;

/// What the receive path has seen.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Stats {
    /// Packets taken.
    pub packets: u32,
    /// Packets missing (sequence gaps), played as silence.
    pub lost: u32,
    /// Packets older than expected (or repeated), dropped.
    pub late: u32,
    /// Packets refused (malformed, fragmented, or no room).
    pub refused: u32,
    /// Frames that failed their CRC or header, played as silence.
    pub bad_frames: u32,
    /// Times the buffer ran dry while playing.
    pub underruns: u32,
    /// Times frames were dropped to bring the buffer back to its depth (a
    /// phone's burst past it while playing; at the start it's silent and
    /// not counted).
    pub trims: u32,
}

/// One stream's receive path.
pub struct Receiver {
    ring: [u8; RING],
    /// Where the oldest byte is, and how many are held.
    head: usize,
    len: usize,
    /// Samples a channel the ring's records hold.
    held: u32,
    dec: Decoder,
    /// One decoded frame (or gap piece), interleaved stereo, and where
    /// playing has reached in it (samples a channel).
    pcm: [i16; 16 * 8 * 2],
    pcm_n: usize,
    pcm_at: usize,
    /// The stream's rate (from its first frame; 0 before).
    rate: u32,
    next_seq: Option<u16>,
    next_stamp: u32,
    /// Waiting for the buffer to reach its depth before playing.
    filling: bool,
    target_ms: u16,
    /// Output samples since the last underrun or depth change.
    clean: u32,
    /// The interpolator: the two input samples around the output, and the
    /// phase between them (Q32).
    cur: [i32; 2],
    nxt: [i32; 2],
    phase: u64,
    primed: bool,
    /// The controller: the smoothed fill (samples, Q8), the integral and
    /// the ratio now (ppb).
    fill_q8: i64,
    integral: i64,
    ppb: i64,
    /// The depth changed and the phone hasn't been told.
    delay_changed: bool,
    stats: Stats,
}

impl Default for Receiver {
    fn default() -> Self {
        Self::new()
    }
}

/// Bytes of the RTP header and SCMS-T's in `p`, or `None` if it isn't an
/// RTP version 2 packet.
fn rtp_len(p: &[u8], cp: bool) -> Option<usize> {
    let b0 = *p.first()?;
    if b0 >> 6 != 2 {
        return None;
    }
    let mut n = 12 + 4 * usize::from(b0 & 0x0F);
    if b0 & 0x10 != 0 {
        // a header extension: its length in words after its own 4 bytes
        let ext = p.get(n + 2..n + 4)?;
        n += 4 + 4 * usize::from(u16::from_be_bytes([ext[0], ext[1]]));
    }
    if cp {
        n += 1;
    }
    (n < p.len()).then_some(n)
}

impl Receiver {
    /// Nothing held; the depth at its start.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            ring: [0; RING],
            head: 0,
            len: 0,
            held: 0,
            dec: Decoder::new(),
            pcm: [0; 16 * 8 * 2],
            pcm_n: 0,
            pcm_at: 0,
            rate: 0,
            next_seq: None,
            next_stamp: 0,
            filling: true,
            target_ms: START_MS,
            clean: 0,
            cur: [0; 2],
            nxt: [0; 2],
            phase: 0,
            primed: false,
            fill_q8: 0,
            integral: 0,
            ppb: 0,
            delay_changed: false,
            stats: Stats {
                packets: 0,
                lost: 0,
                late: 0,
                refused: 0,
                bad_frames: 0,
                underruns: 0,
                trims: 0,
            },
        }
    }

    /// What has been seen.
    #[must_use]
    pub const fn stats(&self) -> Stats {
        self.stats
    }

    /// The stream's rate, once a frame has come (0 before).
    #[must_use]
    pub const fn rate(&self) -> u32 {
        self.rate
    }

    /// The jitter buffer's depth (ms): the sink's delay for AVDTP's report.
    #[must_use]
    pub const fn delay_ms(&self) -> u16 {
        self.target_ms
    }

    /// The depth changed since the last call: the caller reports it to the
    /// phone (`avdtp::Source::set_delay_ms`).
    pub fn take_delay_change(&mut self) -> Option<u16> {
        core::mem::take(&mut self.delay_changed).then_some(self.target_ms)
    }

    /// The phone's clock against the X51v's, ppm (positive: the phone's
    /// faster): the controller's integral, what the ratio settles to.
    #[must_use]
    pub const fn drift_ppm(&self) -> i32 {
        (self.integral / 1000) as i32
    }

    /// Samples a channel held (in the ring and the frame being played).
    #[must_use]
    pub fn held(&self) -> u32 {
        self.held + (self.pcm_n - self.pcm_at) as u32
    }

    fn free(&self) -> usize {
        RING - self.len
    }

    fn put(&mut self, b: &[u8]) {
        for &x in b {
            self.ring[(self.head + self.len) % RING] = x;
            self.len += 1;
        }
    }

    fn peek(&self, at: usize) -> u8 {
        self.ring[(self.head + at) % RING]
    }

    fn gap(&mut self, mut n: u32) {
        while n > 0 && self.free() >= 3 {
            let k = n.min(u32::from(u16::MAX));
            let [lo, hi] = (k as u16).to_le_bytes();
            self.put(&[GAP, lo, hi]);
            self.held += k;
            n -= k;
        }
    }

    /// One packet from the media channel (`cp`: SCMS-T's byte agreed).
    /// Malformed packets are counted and dropped, never an error to act
    /// on: the sound plays on.
    pub fn push(&mut self, p: &[u8], cp: bool) {
        let Some(at) = rtp_len(p, cp) else {
            self.stats.refused += 1;
            return;
        };
        let seq = u16::from_be_bytes([p[2], p[3]]);
        let stamp = u32::from_be_bytes([p[4], p[5], p[6], p[7]]);
        let media = p[at];
        let body = &p[at + 1..];
        // fragmented frames (F) are never sent at A2DP's sizes: refused
        if media & 0x80 != 0 {
            self.stats.refused += 1;
            return;
        }
        // the frames, walked by their headers before anything is kept
        let count = usize::from(media & 0x0F);
        let (mut n, mut samples) = (0usize, 0u32);
        for _ in 0..count {
            let Some(h) = body.get(n..).and_then(Header::read) else {
                break;
            };
            if n + h.frame_len() > body.len() {
                break;
            }
            if self.rate == 0 {
                self.rate = h.rate;
            }
            n += h.frame_len();
            samples += h.samples() as u32;
        }
        if n == 0 {
            self.stats.refused += 1;
            return;
        }
        if let Some(want) = self.next_seq {
            let ahead = seq.wrapping_sub(want);
            if ahead >= 0x8000 {
                // older than expected, or a repeat
                self.stats.late += 1;
                return;
            }
            if ahead > 0 {
                self.stats.lost += u32::from(ahead);
                let missing = stamp.wrapping_sub(self.next_stamp);
                if missing <= MAX_GAP {
                    self.gap(missing);
                }
            }
        }
        // no room: the oldest goes (a buffer past its depth plays late)
        while self.free() < n {
            if !self.drop_oldest() {
                self.stats.refused += 1;
                return;
            }
        }
        self.put(&body[..n]);
        self.held += samples;
        self.stats.packets += 1;
        self.next_seq = Some(seq.wrapping_add(1));
        self.next_stamp = stamp.wrapping_add(samples);
    }

    /// The oldest records dropped while the rest still reach the depth.
    fn trim(&mut self) {
        while let Some((_, n)) = self.record() {
            if self.held - n < self.target() {
                break;
            }
            self.drop_oldest();
        }
    }

    /// The oldest record dropped; false if none.
    fn drop_oldest(&mut self) -> bool {
        let Some((len, samples)) = self.record() else {
            return false;
        };
        self.head = (self.head + len) % RING;
        self.len -= len;
        self.held -= samples;
        true
    }

    /// The oldest record's bytes and samples a channel.
    fn record(&self) -> Option<(usize, u32)> {
        if self.len == 0 {
            return None;
        }
        if self.peek(0) == GAP {
            let n = u32::from(u16::from_le_bytes([self.peek(1), self.peek(2)]));
            return Some((3, n));
        }
        let mut hdr = [0u8; 4];
        for (i, b) in hdr.iter_mut().enumerate() {
            *b = self.peek(i);
        }
        let h = Header::read(&hdr)?;
        Some((h.frame_len(), h.samples() as u32))
    }

    /// The next record into `pcm`; false if the ring is empty.
    fn refill(&mut self) -> bool {
        let Some((len, samples)) = self.record() else {
            return false;
        };
        let mut frame = [0u8; rp_sbc::MAX_FRAME];
        for (i, b) in frame.iter_mut().enumerate().take(len) {
            *b = self.peek(i);
        }
        self.head = (self.head + len) % RING;
        self.len -= len;
        self.held -= samples;
        if frame[0] == GAP {
            // a gap's silence, a frame's worth at a time
            let n = (samples as usize).min(self.pcm.len() / 2);
            self.pcm[..2 * n].fill(0);
            self.pcm_n = n;
            if (n as u32) < samples {
                // the rest stays a gap at the front
                self.unget_gap(samples - n as u32);
            }
        } else {
            let mut out = [0i16; 16 * 8 * 2];
            match self.dec.decode(&frame[..len], &mut out) {
                Ok((h, _)) => {
                    let s = h.samples();
                    if h.mode.channels() == 1 {
                        for i in 0..s {
                            self.pcm[2 * i] = out[i];
                            self.pcm[2 * i + 1] = out[i];
                        }
                    } else {
                        self.pcm[..2 * s].copy_from_slice(&out[..2 * s]);
                    }
                    self.pcm_n = s;
                }
                Err(_) => {
                    self.stats.bad_frames += 1;
                    let n = (samples as usize).min(self.pcm.len() / 2);
                    self.pcm[..2 * n].fill(0);
                    self.pcm_n = n;
                }
            }
        }
        self.pcm_at = 0;
        true
    }

    /// A gap's remainder put back at the ring's front.
    fn unget_gap(&mut self, n: u32) {
        let [lo, hi] = (n.min(u32::from(u16::MAX)) as u16).to_le_bytes();
        self.head = (self.head + RING - 3) % RING;
        self.len += 3;
        self.ring[self.head] = GAP;
        self.ring[(self.head + 1) % RING] = lo;
        self.ring[(self.head + 2) % RING] = hi;
        self.held += n;
    }

    /// The next input sample (stereo); `None` when dry.
    fn input(&mut self) -> Option<[i32; 2]> {
        if self.pcm_at >= self.pcm_n && !self.refill() {
            return None;
        }
        let i = self.pcm_at;
        self.pcm_at += 1;
        Some([i32::from(self.pcm[2 * i]), i32::from(self.pcm[2 * i + 1])])
    }

    fn target(&self) -> u32 {
        u32::from(self.target_ms) * self.rate.max(1) / 1000
    }

    fn set_target(&mut self, ms: u16) {
        let ms = ms.clamp(MIN_MS, MAX_MS);
        if ms != self.target_ms {
            self.target_ms = ms;
            self.delay_changed = true;
        }
        self.clean = 0;
    }

    /// Fills `out` with interleaved stereo at the stream's rate: silence
    /// until the buffer first reaches its depth, and after it runs dry
    /// until it has again.
    pub fn pull(&mut self, out: &mut [i16]) {
        let frames = out.len() / 2;
        if self.filling {
            if self.rate != 0 && self.held() >= self.target() {
                // a phone's opening burst past the depth: the oldest go
                // now, while it's silent, not over minutes of ratio
                self.trim();
                self.filling = false;
                self.primed = false;
                self.fill_q8 = i64::from(self.held()) << 8;
            } else {
                out.fill(0);
                return;
            }
        }
        // far past the depth while playing (200 ms): one cut, counted,
        // beats seconds of extra delay
        if self.held() > self.target() + self.rate / 5 {
            self.trim();
            self.stats.trims += 1;
            self.fill_q8 = i64::from(self.held()) << 8;
        }
        // the controller, once a call (the mixer's 10 ms): the fill
        // smoothed over packets' bursts (a 128th a call, 1.3 s), then PI
        // with the loop's natural rate a thousandth a call and damping 1:
        // Kp = 2ω/441 = 4,535 ppb a sample off, Ki = ω²/441 = 2.27 ppb a
        // sample a call (the 441 per call scales with the call's size,
        // taken at 10 ms)
        let fill = i64::from(self.held()) << 8;
        self.fill_q8 += (fill - self.fill_q8) >> 7;
        let err = (self.fill_q8 >> 8) - i64::from(self.target());
        self.integral = (self.integral + err * 227 / 100).clamp(-MAX_PPB, MAX_PPB);
        self.ppb = (err * 4535 + self.integral).clamp(-MAX_PPB, MAX_PPB);
        // input samples a output sample: 1 + ppb·10^-9, in Q32
        let step = (1u64 << 32).wrapping_add_signed(self.ppb * 4295 / 1000);
        if !self.primed {
            match (self.input(), self.input()) {
                (Some(a), Some(b)) => {
                    (self.cur, self.nxt, self.phase, self.primed) = (a, b, 0, true);
                }
                _ => return self.ran_dry(out, 0),
            }
        }
        for i in 0..frames {
            let f = (self.phase >> 16) as i32; // Q16 fraction
            for c in 0..2 {
                let a = self.cur[c];
                let v = a + (((self.nxt[c] - a) * f) >> 16);
                out[2 * i + c] = v as i16;
            }
            self.phase += step;
            while self.phase >= 1 << 32 {
                self.phase -= 1 << 32;
                self.cur = self.nxt;
                match self.input() {
                    Some(s) => self.nxt = s,
                    None => return self.ran_dry(out, i + 1),
                }
            }
        }
        self.clean = self.clean.saturating_add(frames as u32);
        if self.clean >= CLEAN_S * self.rate.max(1) {
            self.set_target(self.target_ms - DOWN_MS);
        }
    }

    /// The buffer ran dry `done` samples into `out`: the rest silent, the
    /// depth a step deeper, filling again.
    fn ran_dry(&mut self, out: &mut [i16], done: usize) {
        out[2 * done..].fill(0);
        self.stats.underruns += 1;
        self.filling = true;
        self.primed = false;
        self.ppb = 0;
        self.integral = 0;
        self.set_target(self.target_ms + UP_MS);
    }
}

#[cfg(test)]
mod tests;
