//! A game's sound to a Bluetooth headset (roadmap M7b): the OS hands its
//! running stream over (`rp_bt::handover`), and the game's own mixer
//! plays into it.
//!
//! Rule 0. Windows Mobile hands the mix to Bluetooth's stack, which runs
//! beside the game at normal priority (the A50 was choppy under a heavy
//! game: its threads starved, 2026-12-10). Ours keeps no stack under the
//! game: the mixer drives a software engine (`rp_audio::radio::SoftRing`)
//! that reads its ring at the headset's pace exactly as the codec's DMA
//! engine would, so the rewrite ahead, the limiter and the stops are
//! unchanged; what it reads is encoded (`rp_bt::a2dp::Stream`) and sent
//! in the radio's pieces only while the radio has a buffer free
//! (`rp_bt::handover::Media`); the radio's events are read for their
//! freed buffers, and anything else the headset says stops the music
//! until the OS is back. A few hundred bytes of state and no thread of
//! its own: it runs in every port-layer call's pump.

use rp_audio::cuts::{Cuts, Gap, Short};
use rp_audio::radio::SoftRing;
use rp_bt::a2dp::Stream;
use rp_bt::handover::{Handed, Media};
use rp_hal_api::DmaRing;
use rp_hal_cabi::Errno;

use crate::sound::{Sound, Voice};

/// The radio's line as the game drives it: H4 packets out and in.
pub trait Line {
    /// Sends one H4 packet (the radio asleep is woken first). False if
    /// the line failed.
    fn send(&mut self, packet: &[u8]) -> bool;
    /// How many packets the line takes now without the CPU waiting (R731:
    /// a send behind full buffers spun the game's CPU); a line that never
    /// waits says so with `usize::MAX`. A line that queues its sends moves
    /// its queue on here: the pump calls it every pass.
    fn free(&mut self) -> usize {
        usize::MAX
    }
    /// One whole H4 packet the radio sent, if one waits (never waits);
    /// its length in `out`.
    fn packet(&mut self, out: &mut [u8]) -> Option<usize>;
    /// The line left for the OS after the game: every send finished, the
    /// radio awake, a packet half read finished.
    fn leave(&mut self) {}
    /// The line's own counts for the run's log.
    fn note(&self, _out: &mut dyn core::fmt::Write) {}
}

/// The longest H4 packet built or read here.
const PACKET: usize = 512;

/// A held packet's room: A2DP's largest media packet (an L2CAP MTU of up
/// to 1,005; the A50's 895) and its length.
pub const SLOT: usize = 1_024;
/// Packets held for the radio (R699): about 400 ms of music at bitpool 28
/// (R753: kit os-0024's Half-Life dropped 375 of 2,254 packets with 16
/// held, about 200 ms, and its queue went 434 ms at most between two
/// looks; the room is the game's 4 MiB scratch, 16 KB more). The hold's
/// bytes are the caller's ([`Headset::new`]'s `hold`, `HELD * SLOT`), kept
/// off the stack.
pub const HELD: usize = 32;

/// What the headset holds (ms: the A50's delay report says 200). Sound this
/// late still joins on without a gap; past it the headset has already
/// played silence, so the rest is not owed.
///
/// Rule 0. Windows Mobile's and Linux's senders owe the whole wait. So did
/// ours: after a stall every millisecond of it was encoded and sent, late
/// frames as silence (today-0248: 26 in a minute, each inside what the
/// headset held), a level's load as a second of backlog that filled the
/// hold of 32 packets and then dropped them one at a time, each a cut of
/// its own (today-0165: 277). Now the engine reads only what the game has
/// really written and waits for the rest, the wait up to this long is
/// caught up when the game writes again, and what is past it is one cut.
pub const HOLDS_MS: u32 = 200;
/// [`HOLDS_MS`] in frames.
const HOLDS: u64 = HOLDS_MS as u64 * 441 / 10;

/// A wait is caught up at this many times real time once the headset has
/// half its store again, so the frame after a slow one doesn't pay for it
/// all (the encoder took 134 ms of a second in today-0248: 130 ms of sound
/// at once is 17 ms of one frame; the 30 ms past half the store and
/// [`AFTER_WAIT_MS`] more, 5 ms).
const CATCH_UP: u32 = 3;
/// A pass this long after the last (ms) is itself after a slow frame:
/// [`AFTER_WAIT_MS`] of the rest then, not its own length three times over.
const WAITED_MS: u32 = 50;
/// See [`WAITED_MS`] (ms).
const AFTER_WAIT_MS: u32 = 10;

/// The game's sound into a handed headset stream.
pub struct Headset<'a, L: Line> {
    sound: Sound<'a, SoftRing>,
    line: L,
    media: Media,
    stream: &'a mut Stream,
    /// The engine's clock started with the mixer's start.
    clocked: bool,
    out: [u8; PACKET],
    /// Frames encoded.
    pub frames: u64,
    /// Hands the record back to the OS (`rt::hand_back`).
    back: fn(&[u8]) -> bool,
    /// The play judged as it goes, for the headset's learned level (M6c).
    judge: rp_bt::a2dp::level::Judge,
    /// Packets encoded while the radio's buffers were full, oldest first,
    /// sent as it frees them (R699: kit os-0018's Half-Life dropped 986 of
    /// 2,297 packets, 43%, for a full radio: each slow frame of the game's
    /// brought a burst the radio's 6 buffers couldn't take at once, the
    /// cuts testing by ear gave). The headset's own buffer plays a late
    /// packet whole; a dropped one is a gap.
    held: &'a mut [u8],
    held_len: [u16; HELD],
    /// The first held and how many.
    held_at: u8,
    held_n: u8,
    /// The most held at once.
    pub held_most: u8,
    /// Packets dropped with the hold full.
    pub dropped: u32,
    /// The cuts, by cause, and the one being heard now.
    pub cuts: Cuts,
    gap: Gap,
    /// Frames past the headset's store, under a millisecond's, kept.
    past: u32,
    /// The last pass (ms), for the catch-up's pace.
    fed_at: u32,
    /// The bitpool steered to what the link carries (kit os-0019, the
    /// user; the hold full and 16-29% dropped at the OS's bitpool 28, held
    /// the whole game): the OS's own rate control, a window each 500 ms.
    rate: rp_bt::a2dp::Rate,
    /// The window: its start, bytes the radio took, ms the hold waited.
    win_t: u32,
    win_bytes: u64,
    win_wait: u32,
    /// The last pass's time and whether the hold had packets then.
    last_t: u32,
    /// The lowest bitpool steered to (for the run's log).
    pub low_bitpool: u8,
    /// Where the headset's time goes (R731: kit os-0020's Half-Life ran
    /// 15.4 fps on the headset against 24.0 on the speaker, the encoder
    /// untimed): the CPU's timer (its ticks and ticks a millisecond), if
    /// the runner gave it; the ticks in the encoder, in the radio's sends
    /// and reads, the feeds, and the longest wait between two (ms: the
    /// game starving the pump).
    pub clock: Option<(fn() -> u32, u32)>,
    /// R925: a packet the controller's (its reports) taken off the line
    /// before the stream sees it; true when it took it.
    pub tap: Option<fn(&[u8]) -> bool>,
    /// The timer's ticks in the encoder.
    pub enc_ticks: u64,
    /// The timer's ticks in the radio's sends and reads.
    pub line_ticks: u64,
    /// The feeds (the pump's passes).
    pub feeds: u64,
    /// The longest wait between two feeds (ms).
    pub gap_most_ms: u32,
    /// The encoder's ticks at the window's start (the CPU's rate control).
    win_enc: u64,
    /// Windows spent in the specification's cheaper stereo test.
    pub spec_windows: u32,
    last_feed_ms: u32,
    /// R980: the radio's completions (buffers freed) in the fewest of any
    /// whole second.
    pub freed_least_s: u32,
    /// R980: the whole seconds counted.
    pub seconds: u32,
    sec_from_ms: u32,
    sec_freed: u32,
    /// R980: the longest the radio had no room (or packets waited) and
    /// freed nothing while the pump looked (ms): beside the longest wait
    /// between two feeds, it tells "the radio slow" from "not looked at".
    pub stuck_most_ms: u32,
    stuck_from_ms: u32,
    freed_seen: u32,
}

/// The rate control's window (the OS's [`rp_bt::a2dp::Rate`]'s).
const WINDOW_MS: u32 = 500;

impl<'a, L: Line> Headset<'a, L> {
    /// The handed stream `h` (its encoder built in `stream`'s place by
    /// the caller from `h`'s settings) with the mixer over `sound`.
    /// `None` for settings the stream can't take (a rate other than
    /// 44.1 kHz: the software engine's pace). At the game's end
    /// ([`Voice::shut`]) the line is left and the record handed back
    /// through `back`.
    pub fn new(
        sound: Sound<'a, SoftRing>,
        line: L,
        h: Handed,
        stream: &'a mut Stream,
        hold: &'a mut [u8],
        back: fn(&[u8]) -> bool,
    ) -> Option<Self> {
        if hold.len() < HELD * SLOT {
            return None;
        }
        // 44.1 kHz (A2DP's 0x20) and the engine's pace
        if h.sbc.freq_mode & 0xF0 != 0x20 {
            return None;
        }
        stream.set_rtp((h.seq, h.stamp));
        // the level the OS's stream had come to (its safety net's)
        stream.set_bitpool(h.bitpool);
        stream.set_piece(usize::from(h.acl_max));
        if h.scms_t {
            stream.set_scms_t();
        }
        Some(Self {
            sound,
            line,
            media: Media::new(h),
            stream,
            clocked: false,
            out: [0; PACKET],
            frames: 0,
            back,
            judge: rp_bt::a2dp::level::Judge::default(),
            held: hold,
            held_len: [0; HELD],
            held_at: 0,
            held_n: 0,
            held_most: 0,
            dropped: 0,
            cuts: Cuts::NONE,
            gap: Gap::NONE,
            past: 0,
            fed_at: 0,
            rate: rp_bt::a2dp::Rate::new(),
            win_t: 0,
            win_bytes: 0,
            win_wait: 0,
            last_t: 0,
            low_bitpool: h.bitpool,
            clock: None,
            tap: None,
            enc_ticks: 0,
            line_ticks: 0,
            feeds: 0,
            gap_most_ms: 0,
            win_enc: 0,
            spec_windows: 0,
            last_feed_ms: 0,
            freed_least_s: u32::MAX,
            seconds: 0,
            sec_from_ms: 0,
            sec_freed: 0,
            stuck_most_ms: 0,
            stuck_from_ms: 0,
            freed_seen: 0,
        })
    }

    /// The record for the OS after the game: RTP's numbers, the radio's
    /// buffers, why the music stopped if it did.
    #[must_use]
    pub fn hand_back(&self) -> Handed {
        let mut h = self
            .media
            .hand_back(self.stream.rtp(), self.stream.bitpool());
        h.play = self.judge.play();
        h
    }

    /// The radio's line (to leave it for the OS after the game).
    pub fn line_mut(&mut self) -> &mut L {
        &mut self.line
    }

    /// The pump's counts.
    #[must_use]
    pub const fn media(&self) -> &Media {
        &self.media
    }

    /// R980: the radio's completions counted per whole second, and how
    /// long it freed nothing while it was full or packets waited.
    fn completions(&mut self, now_ms: u32) {
        let freed = self.media.freed;
        if freed != self.freed_seen {
            self.freed_seen = freed;
            self.stuck_from_ms = now_ms;
        } else if self.held_n > 0 || self.media.room() == 0 {
            let stuck = now_ms.wrapping_sub(self.stuck_from_ms);
            self.stuck_most_ms = self.stuck_most_ms.max(stuck);
        } else {
            self.stuck_from_ms = now_ms;
        }
        if self.feeds == 1 {
            (self.sec_from_ms, self.sec_freed) = (now_ms, freed);
        }
        if now_ms.wrapping_sub(self.sec_from_ms) >= 1_000 {
            let n = freed.wrapping_sub(self.sec_freed);
            self.freed_least_s = self.freed_least_s.min(n);
            self.seconds += 1;
            (self.sec_from_ms, self.sec_freed) = (now_ms, freed);
        }
    }

    /// The radio read, and what the engine passed by `now_ms` encoded and
    /// sent.
    fn feed(&mut self, now_ms: u32) {
        let clock = self.clock;
        let tick = || clock.map_or(0, |(f, _)| f());
        if self.feeds > 0 {
            self.gap_most_ms = self.gap_most_ms.max(now_ms.wrapping_sub(self.last_feed_ms));
        }
        self.last_feed_ms = now_ms;
        self.feeds += 1;
        let t0 = tick();
        // The line's queued sends moved on every pass, whether or not the
        // radio has a buffer for more (kit os-0023, and os-0022 before it:
        // Half-Life's sound stopped after 5 packets for the whole game).
        // The queue moved only when a send was tried, a send was tried
        // only with a radio buffer free, and the radio frees a buffer
        // only for a piece that reached it: 10 pieces queued, 5 started,
        // 5 freed, 1 buffer left for a packet of 2, and the 5 behind
        // never started.
        let _ = self.line.free();
        while let Some(n) = self.line.packet(&mut self.out) {
            let p = &self.out[..n.min(PACKET)];
            if self.tap.is_some_and(|t| t(p)) {
                continue;
            }
            self.media.heard(p);
        }
        self.completions(now_ms);
        // what was held goes first, as the radio freed buffers
        while self.held_n > 0 {
            let k = usize::from(self.held_at);
            let len = usize::from(self.held_len[k]);
            if !self.media.fits(len) || self.line.free() < self.media.pieces(len) {
                break;
            }
            let line = &mut self.line;
            let buf = &self.held[k * SLOT..k * SLOT + len];
            if self.media.send(buf, &mut self.out, &mut |b| line.send(b)) {
                self.win_bytes += len as u64;
            }
            self.held_at = (self.held_at + 1) % HELD as u8;
            self.held_n -= 1;
        }
        let t1 = tick();
        self.line_ticks += u64::from(t1.wrapping_sub(t0));
        let (_, dma) = self.sound.ring_and_dma();
        if dma.piece() == 0 {
            // not started: the clock starts with it
            self.clocked = false;
            self.judge.rest();
            return;
        }
        if !self.clocked {
            dma.clock_from(now_ms);
            self.clocked = true;
            self.fed_at = now_ms;
        }
        // past what the headset holds: played as silence already
        let past = dma.owed(now_ms).saturating_sub(HOLDS);
        let mut tail = false;
        if past > 0 {
            dma.forgive(past);
            tail = self.gap.ms() == 0;
            self.past += past as u32;
            let ms = self.past * 10 / 441;
            self.past -= ms * 441 / 10;
            if ms > 0 {
                self.gap.past(ms, &mut self.cuts);
            }
        } else if dma.owed(now_ms) <= HOLDS / 2 {
            self.gap.over();
        }
        // at once what brings the headset back to half its store, the rest
        // at CATCH_UP times real time
        // (1 ms at least: a second pass in the same millisecond still finds
        // out whether the game has sound)
        let since = now_ms.wrapping_sub(self.fed_at);
        self.fed_at = now_ms;
        let rest = if since > WAITED_MS {
            AFTER_WAIT_MS
        } else {
            (since * CATCH_UP).max(1)
        };
        let most = dma.owed(now_ms).saturating_sub(HOLDS / 2) + u64::from(rest) * 441 / 10;
        // The radio behind by all the headset holds: no more encoded for it
        // until it takes some.
        let backlog = u32::from(self.held_n) * self.stream.packet_ms() >= HOLDS_MS;
        let judged = past;
        let (media, line, out, stream) = (
            &mut self.media,
            &mut self.line,
            &mut self.out,
            &mut *self.stream,
        );
        let (held, held_len, held_at, held_n, held_most, gone) = (
            &mut *self.held,
            &mut self.held_len,
            &mut self.held_at,
            &mut self.held_n,
            &mut self.held_most,
            &mut self.dropped,
        );
        let sent = &mut self.win_bytes;
        // the play judged: the radio full while music was due, and what a
        // full radio dropped (its share of the frames fed)
        let full = media.room() == 0;
        let (mut packets, mut dropped) = (0u32, 0u32);
        // the radio's share inside the encoder's pass, taken out after
        let mut sending = 0u32;
        let t2 = tick();
        let mut sink = |pcm: &[i16]| {
            if media.stop().is_none() {
                stream.push(pcm, &mut |p| {
                    packets += 1;
                    // in order: straight out only when nothing is held
                    // and only if the line takes every piece without the
                    // CPU waiting (R731); else held, sent at a later pass
                    if *held_n == 0 && media.fits(p.len()) && line.free() >= media.pieces(p.len()) {
                        let s0 = tick();
                        if media.send(p, out, &mut |b| line.send(b)) {
                            *sent += p.len() as u64;
                        }
                        sending = sending.wrapping_add(tick().wrapping_sub(s0));
                        return;
                    }
                    if p.len() > SLOT {
                        dropped += 1;
                        *gone += 1;
                        return;
                    }
                    if usize::from(*held_n) == HELD {
                        // the hold full: the oldest goes (the music keeps
                        // its place, a gap rather than a growing delay)
                        *held_at = (*held_at + 1) % HELD as u8;
                        *held_n -= 1;
                        dropped += 1;
                        *gone += 1;
                    }
                    let k = (usize::from(*held_at) + usize::from(*held_n)) % HELD;
                    held[k * SLOT..k * SLOT + p.len()].copy_from_slice(p);
                    held_len[k] = p.len() as u16;
                    *held_n += 1;
                    *held_most = (*held_most).max(*held_n);
                });
            }
        };
        let mut fed = 0;
        let short = loop {
            if backlog {
                break Some(Short::Air);
            }
            let ahead = self.sound.sound_ahead(tail);
            let (ring, dma) = self.sound.ring_and_dma();
            let n = dma.feed_most(ring, now_ms, ahead.min(most - fed), &mut sink);
            fed += n;
            if dma.owed(now_ms) == 0 || fed >= most {
                break None;
            }
            if n == 0 {
                break Some(Short::Sound);
            }
            // (read on: what the game wrote further ahead is mixed in)
            self.sound.wake(now_ms);
        };
        self.gap.ended(short);
        let pass = tick().wrapping_sub(t2);
        self.enc_ticks += u64::from(pass.wrapping_sub(sending));
        self.line_ticks += u64::from(sending);
        self.frames += fed;
        self.steer(now_ms);
        if self.media.stop().is_none() {
            self.judge.pass(now_ms, full);
            // (the radio's losses alone teach the headset's level: a level's
            // load says nothing of the air)
            let mut lost = if self.gap.of(Short::Air) > 0 {
                judged
            } else {
                0
            };
            if dropped > 0 {
                lost += fed * u64::from(dropped) / u64::from(packets);
            }
            if lost > 0 {
                self.judge
                    .lost(u32::try_from(lost * 1000 / 44_100).unwrap_or(u32::MAX));
            }
        }
    }
}

impl<L: Line> Headset<'_, L> {
    /// The window's measures given to the rate control at each 500 ms,
    /// and its bitpool set: the radio's delivered rate over the time the
    /// hold had packets waiting (the link's limit while it was the limit),
    /// the share of the window it waited, and the hold's lag.
    fn steer(&mut self, now: u32) {
        #[cfg(test)]
        if tests::NO_STEER.with(core::cell::Cell::get) {
            return;
        }
        if self.held_n > 0 {
            self.win_wait += now.wrapping_sub(self.last_t).min(WINDOW_MS);
        }
        self.last_t = now;
        if self.win_t == 0 {
            self.win_t = now.max(1);
            return;
        }
        let w = now.wrapping_sub(self.win_t);
        if w < WINDOW_MS {
            return;
        }
        // the link's rate where it was busy; a window it never waited in
        // shows the rate it took as all it was asked
        let busy = self.win_wait.max(1);
        let span = if self.win_wait == 0 { w } else { busy };
        let d_bps = (self.win_bytes * 8 * 1000 / u64::from(span)) as u32;
        let pct = self.win_wait * 100 / w;
        // the hold's packets as time
        let per = self.stream.packet_ms();
        // held here is late, not the headset run dry (its own 200 ms
        // still plays): never the danger that takes the music under the
        // floor (bitpool 9 in the test of this: muffled, worse than a gap)
        let behind = (u32::from(self.held_n) * per).min(rp_bt::a2dp::DANGER_MS - 1);
        let now_b = self.stream.bitpool();
        let range = self.stream.range();
        let stream = &*self.stream;
        let b = self
            .rate
            .window(now_b, range, d_bps, pct, behind, now, &|b| stream.bps_of(b));
        self.stream.set_bitpool(b);
        self.low_bitpool = self.low_bitpool.min(b);
        // The CPU's own rate control (R731, 2026-12-11): the encoder's
        // share of the window; over 8% the specification's stereo test
        // (about half the encoder's time), under 4% the least-error search
        // again.
        if let Some((_, per_ms)) = self.clock {
            let enc_ms = (self.enc_ticks - self.win_enc) / u64::from(per_ms.max(1));
            self.win_enc = self.enc_ticks;
            let share = enc_ms * 100 / u64::from(w.max(1));
            let cheap = match self.stream.cheap() {
                false if share > 8 => true,
                true if share < 4 => false,
                c => c,
            };
            self.stream.set_cheap(cheap);
            if cheap {
                self.spec_windows += 1;
            }
        }
        (self.win_t, self.win_bytes, self.win_wait) = (now, 0, 0);
    }
}

impl<L: Line> Voice for Headset<'_, L> {
    fn open(&mut self, rate: u32, channels: u8, now_ms: u32) -> Result<(), Errno> {
        let r = self.sound.open(rate, channels, now_ms);
        self.feed(now_ms);
        r
    }
    fn room(&mut self, now_ms: u32) -> Result<u32, Errno> {
        self.sound.room(now_ms)
    }
    fn write(&mut self, samples: &[i16], now_ms: u32) -> Result<u32, Errno> {
        let r = self.sound.write(samples, now_ms);
        self.feed(now_ms);
        r
    }
    fn played(&mut self, now_ms: u32) -> Result<u64, Errno> {
        self.sound.played(now_ms)
    }
    fn close(&mut self, now_ms: u32) -> Result<(), Errno> {
        self.sound.close(now_ms)
    }
    fn pump(&mut self, now_ms: u32) {
        self.sound.pump(now_ms);
        self.feed(now_ms);
    }
    fn shut(&mut self) {
        self.sound.shut();
        self.line.leave();
        let _ = (self.back)(&self.hand_back().to_bytes());
    }
    fn report(&self, out: &mut dyn core::fmt::Write) {
        self.sound.report(out);
        let m = &self.media;
        let _ = writeln!(
            out,
            "sound: to the headset: {} frames encoded, {} packets sent, {} dropped (the hold of {HELD} full), {} not taken by the line (R949), {} held at most for the radio, {} buffers freed, bitpool {} now (lowest {}), stopped: {:?}",
            self.frames,
            m.sent,
            self.dropped,
            m.unsent,
            self.held_most,
            m.freed,
            self.stream.bitpool(),
            self.low_bitpool,
            m.stop()
        );
        let _ = writeln!(out, "sound: the headset's cuts: {}", self.cuts);
        if let Some((_, per_ms)) = self.clock {
            // the time as a share of the sound's own time: of each second
            // played, how many ms went to the encoder and the radio
            let played_ms = (self.frames * 1000 / 44_100).max(1);
            let ms = |t: u64| t / u64::from(per_ms.max(1));
            let _ = writeln!(
                out,
                "sound: R731 the headset's cost: the encoder {} ms, the radio's sends and reads {} ms, over {} ms of sound ({} and {} ms a second); {} feeds, the longest wait between two {} ms; {} half-seconds in the cheaper stereo test",
                ms(self.enc_ticks),
                ms(self.line_ticks),
                played_ms,
                ms(self.enc_ticks) * 1000 / played_ms,
                ms(self.line_ticks) * 1000 / played_ms,
                self.feeds,
                self.gap_most_ms,
                self.spec_windows
            );
        }
        let _ = writeln!(
            out,
            "sound: R980 the radio's completions: {} a second at the least over {} whole seconds; the longest it freed nothing while full or holding {} ms",
            if self.seconds == 0 {
                0
            } else {
                self.freed_least_s
            },
            self.seconds,
            self.stuck_most_ms
        );
        self.line.note(out);
    }
}

#[cfg(test)]
mod tests;
