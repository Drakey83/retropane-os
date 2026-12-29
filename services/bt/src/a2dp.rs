//! A2DP's media path: SBC frames packed into RTP packets for the media
//! channel, and the bitpool steered by how full the radio's queue is.
//! No allocation and no I/O.
//!
//! Rule 0. Sources commonly send a fixed number of frames a packet at a
//! fixed bitpool: when Wi-Fi takes the air the radio's queue grows and the
//! sound stutters (or the bitpool is kept low all the time to leave
//! room). Ours fills each packet to the headset's channel size (fewer
//! headers on a 1.2 radio's air) and steers the bitpool from the queue
//! itself, as HCI's completed-packets events report it: a queue growing
//! past two packets steps the bitpool down at once, a queue clear for a
//! second climbs it one step back, inside the range A2DP agreed
//! (`avdtp`), so the sound gets coarser for a moment instead of breaking.

/// RTP's header (version 2, no padding, extension or CSRC) and A2DP's
/// one-byte SBC media header.
pub const HEADER: usize = 12 + 1;
/// RTP's payload type for the stream (dynamic, as A2DP sources use).
const PAYLOAD_TYPE: u8 = 96;

/// Packs SBC frames into media packets.
#[derive(Clone, Debug)]
pub struct Packer {
    seq: u16,
    /// RTP's timestamp: samples a channel sent so far.
    stamp: u32,
    ssrc: u32,
    /// The media channel's MTU (the headset's).
    mtu: usize,
    /// SCMS-T content protection agreed: a one-byte header (0, copying
    /// free) before SBC's, as Android's source sends where a headset
    /// offers it.
    scms_t: bool,
    /// The radio's ACL piece (bytes; 0 when unknown): packets are sized to
    /// fill whole pieces, each one a full baseband packet on the air.
    piece: usize,
}

/// Frames of `len` bytes a packet takes, and the radio's pieces of
/// `piece` bytes it fills, where it wastes least of them: `cap` the
/// frames' room in a packet, `over` its headers with L2CAP's. One rule for
/// the packer ([`Packer::room`]) and the level's cost
/// ([`level::pieces_x10`]), so the level is chosen by what goes on the air.
#[must_use]
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub const fn packing(len: usize, cap: usize, over: usize, piece: usize) -> (usize, usize) {
    let len = if len == 0 { 1 } else { len };
    let most = cap / len;
    let most = if most < 1 {
        1
    } else if most > 15 {
        15
    } else {
        most
    };
    let (mut best, mut best_p, mut best_fill) = (most, 1, 0);
    let mut n = 1;
    while n <= most {
        let pieces = (over + n * len).div_ceil(piece);
        // music bytes per piece's room, in thousandths
        let fill = n * len * 1000 / (pieces * piece);
        if fill >= best_fill {
            (best, best_p, best_fill) = (n, pieces, fill);
        }
        n += 1;
    }
    (best, best_p)
}

impl Packer {
    /// For a media channel of `mtu` bytes; `ssrc` the stream's random
    /// identifier.
    #[must_use]
    pub const fn new(mtu: u16, ssrc: u32) -> Self {
        Self {
            seq: 0,
            stamp: 0,
            ssrc,
            mtu: mtu as usize,
            scms_t: false,
            piece: 0,
        }
    }

    /// The frames' room in one packet for frames of `len` bytes: the MTU's,
    /// or, with the radio's piece known, the count that wastes least of
    /// the pieces it takes (L2CAP's 4-byte header counted). The BRF6150's
    /// 339-byte pieces are DH5 packets: 7 frames of 119 bytes take 851
    /// bytes, three pieces with the last 44% empty; 5 take 613, two
    /// pieces 90% full, the air used for music up from 84% to 90%.
    #[must_use]
    pub fn room(&self, len: usize) -> usize {
        let cap = self.mtu.min(MAX_PACKET).saturating_sub(self.header());
        if self.piece == 0 {
            return cap;
        }
        packing(len, cap, 4 + self.header(), self.piece).0 * len
    }

    /// The radio's ACL piece size: packets fill whole pieces.
    pub const fn set_piece(&mut self, piece: usize) {
        self.piece = piece;
    }

    /// The headers' size: RTP's, SCMS-T's where agreed, SBC's.
    #[must_use]
    pub const fn header(&self) -> usize {
        HEADER + self.scms_t as usize
    }

    /// Frames of `frame_len` bytes one packet takes (1 to 15, SBC's
    /// header's limit).
    #[must_use]
    pub fn frames_per_packet(&self, frame_len: usize) -> usize {
        (self.mtu.saturating_sub(self.header()) / frame_len.max(1)).clamp(1, 15)
    }

    /// One packet into `out` from `frames` (whole SBC frames back to back,
    /// `n` of them, `samples` PCM samples a channel each): its length, or
    /// `None` if it doesn't fit `out` or the MTU, or `n` is 0 or past 15.
    pub fn pack(&mut self, frames: &[u8], n: usize, samples: u32, out: &mut [u8]) -> Option<usize> {
        let head = self.header();
        let len = head + frames.len();
        if n == 0 || n > 15 || len > out.len() || len > self.mtu {
            return None;
        }
        out[0] = 0x80;
        out[1] = PAYLOAD_TYPE;
        out[2..4].copy_from_slice(&self.seq.to_be_bytes());
        out[4..8].copy_from_slice(&self.stamp.to_be_bytes());
        out[8..12].copy_from_slice(&self.ssrc.to_be_bytes());
        if self.scms_t {
            // SCMS-T: copying free (L and Cp bits clear)
            out[12] = 0;
        }
        out[head - 1] = n as u8;
        out[head..len].copy_from_slice(frames);
        self.seq = self.seq.wrapping_add(1);
        self.stamp = self.stamp.wrapping_add(samples * n as u32);
        Some(len)
    }
}

/// Packets queued at the radio past which the bitpool may step down.
pub const BACKLOG: u16 = 2;
/// A clear queue (or a stream keeping up) this long (ms) climbs one step:
/// 13 to 53 in five seconds.
pub const CLIMB_MS: u32 = 500;
/// A queue past [`BACKLOG`] this long (ms) is congestion: longer than the
/// BRF6150 needs to send the catch-up a quarter-second stall of the audio
/// loop hands it (about 12 packets of 880 bytes, 120 to 140 ms of air at
/// its 600 to 700 kbit/s), shorter than a headset's buffer.
pub const PERSIST_MS: u32 = 100;
/// While it stays past [`BACKLOG`], one more step this often (ms): the
/// whole range, 53 to 18, in about half a second.
pub const REPEAT_MS: u32 = 50;
/// Rate control as BBR does it for the internet (Cardwell et al., 2016),
/// fitted to A2DP: each window the link's delivery rate is measured, the
/// bottleneck is the best of the last [`RATE_WINDOWS`], and the bitpool is
/// the highest whose stream fits [`HEADROOM`]% of it; every
/// [`PROBE_EVERY_MS`] one window probes 15% higher and keeps it if the
/// radio absorbed it; a stream falling behind drops at once to 70%.
/// Android's and Windows Mobile's sources step a fixed amount on a full
/// queue and bounce off the link's limit (bta2dp-0016 to -0022 here: the
/// A50 tinny at a floor, or cutting out at the ceiling); this one goes
/// straight to the level the link carries and holds it.
#[derive(Clone, Copy, Debug)]
pub struct Rate {
    hist: [u32; RATE_WINDOWS],
    at: usize,
    probe_at: u32,
    probing: bool,
    /// The last probe was taken: the next climbs further.
    streak: bool,
    /// The last bitpool a probe failed at, and until when (ms) probes stop
    /// halfway to it: a binary search for the link's edge instead of
    /// re-trying a level that failed (the simulated shared link swung
    /// between 25 and 39 without it).
    failed: u8,
    failed_until: u32,
    /// The window after a failed probe: its backlog still draining, not a
    /// reason to step down again.
    settle: bool,
    /// The bitpool a probe climbed from: the level known to fit.
    good: u8,
    /// Why the last window chose its bitpool (for the run's log).
    pub why: &'static str,
}

/// How long a failed probe's level is remembered (ms).
pub const FAILED_MS: u32 = 8_000;

/// Windows the bottleneck is the best of (2 s of 500 ms windows).
pub const RATE_WINDOWS: usize = 4;
/// How often a window probes for more (ms).
pub const PROBE_EVERY_MS: u32 = 3_000;
/// After a probe the radio took, the next one this soon (ms).
pub const PROBE_AGAIN_MS: u32 = 1_000;
/// The share of the bottleneck sent (%): room for the headset's own
/// pauses (the A50 shares its radio with its base station).
pub const HEADROOM: u32 = 85;
/// The share of the link's delivered rate (%) a stream just past its edge
/// steps down to.
pub const EDGE_SHARE: u32 = 95;
/// The bitpool a stream starts at before any measure: under what the
/// A50's link carried at its worst (198 kbps, bta2dp-0021), so the set-up's
/// first seconds never wait on the radio (bta2dp-0026 began at 33 and 38,
/// sends waiting half the chime, "even the beeps sounded much worse"); an
/// idle radio climbs from it within seconds.
pub const START_BITPOOL: u8 = 26;
/// The least the music falls to for a lag the link can still repay: the
/// A2DP specification's low-quality level for 44.1 kHz joint stereo (19;
/// middle 35, high 53), under every rate the A50's link has carried. Never
/// under it (os-0044, the A50: a dive to 4 garbled the song and left it
/// 1006 ms behind all the same). bta2dp-0026 fell to 5-9 for a stall of
/// this side's: muffled, worse than a fixed level. The music's own last
/// resort ([`level::LAST`]): 19, the floor till 2026-12-25, costs the
/// radio what 20 does (57.4 pieces a second, [`level::pieces_x10`]), 17
/// costs 49.2 and 15 45.9, and beside a controller the A50's link carried
/// 44-48 (today-0244).
pub const FLOOR_BITPOOL: u8 = level::LAST;
/// A lag this deep (ms): the head start (100 ms) and most of the
/// headset's 200 ms spent (the game's headset caps its own measure under
/// it).
pub const DANGER_MS: u32 = 200;
/// A window in which the sender itself stalled this long (ms) measures
/// the sender, not the link: no decision is taken on it.
pub const HOST_STALL_MS: u32 = 20;

impl Default for Rate {
    fn default() -> Self {
        Self::new()
    }
}

impl Rate {
    /// No measure yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            hist: [0; RATE_WINDOWS],
            at: 0,
            // the first timed probe after the set-up's first seconds
            probe_at: PROBE_EVERY_MS,
            probing: false,
            streak: false,
            failed: 0,
            failed_until: 0,
            // the start judged at once: a busy window counts only when the
            // radio delivered less than the stream needs, so the set-up's
            // backlog alone cuts nothing (a 150 kbps link ran dry at 1.5 s
            // with the first window passed over)
            settle: false,
            good: 0,
            why: "",
        }
    }

    /// One window's measures at `ms`: the stream's bits a second the radio
    /// delivered, the share (%) of the window sends waited for a free
    /// radio buffer, how far behind real time the stream is; `now` the
    /// bitpool in use, `bps_of` a bitpool's stream rate (headers
    /// counted). The bitpool to use next, in `min..=max`.
    #[allow(clippy::too_many_arguments)]
    pub fn window(
        &mut self,
        now: u8,
        (min, max): (u8, u8),
        delivered_bps: u32,
        blocked_pct: u32,
        behind_ms: u32,
        ms: u32,
        bps_of: &dyn Fn(u8) -> u32,
    ) -> u8 {
        let b = self.decide(
            now,
            (min, max),
            delivered_bps,
            blocked_pct,
            behind_ms,
            ms,
            bps_of,
        );
        // the floor itself, not the level in use (os-0038: a stall's dive
        // to 2 made `now` the floor, and the music stayed at 2, garbled,
        // for a whole song 0 ms behind)
        let floor = FLOOR_BITPOOL.clamp(min, max);
        if b >= floor {
            return b;
        }
        // Never under the floor (os-0038, os-0041, os-0044 on the A50:
        // each dive under it, to 2 or 4, garbled the music while the lag
        // stayed, the radio passing as few blocks a second at 2 as at 28:
        // a stalled radio, which no bitpool cures). Android's and WM's
        // sources step down blind; ours keeps the level a listener can
        // bear and lets the lag be the radio's.
        self.why = "stalled: the floor held";
        floor
    }

    #[allow(clippy::too_many_arguments)]
    fn decide(
        &mut self,
        now: u8,
        (min, max): (u8, u8),
        delivered_bps: u32,
        blocked_pct: u32,
        behind_ms: u32,
        ms: u32,
        bps_of: &dyn Fn(u8) -> u32,
    ) -> u8 {
        // An app-limited window (BBR's term): sends never waited for the
        // radio, so the radio wasn't the limit; what it delivered is what
        // this side gave it (its own stall: the card log written, the
        // radio's signal read; bta2dp-0024 sank to bitpool 2 at each piece's
        // start that way). Such a sample may raise the link's rate, never
        // lower it, and its lag is caught up, not a reason to cut quality.
        let app_limited = blocked_pct <= BUSY_LOW;
        let before = self.hist.iter().copied().max().unwrap_or(0);
        if !app_limited || delivered_bps >= before {
            self.hist[self.at] = delivered_bps;
            self.at = (self.at + 1) % RATE_WINDOWS;
        }
        let btl = self.hist.iter().copied().max().unwrap_or(0);
        let fit = |target: u32| -> u8 {
            let mut b = min;
            for c in min..=max {
                if bps_of(c) <= target {
                    b = c;
                }
            }
            b
        };
        let probed = self.probing;
        self.probing = false;
        // nothing delivered yet (a stall at the start): no measure, hold
        if btl == 0 {
            self.why = "no measure";
            return now;
        }
        // backed up: fit what this window delivered (the best of the last
        // windows still remembers a faster link: the simulated slowdown
        // ran the headset dry with it)
        let recent = if delivered_bps > 0 {
            delivered_bps
        } else {
            btl
        };
        // Behind real time is a danger only when the link can't win it
        // back: the radio's surplus over the stream (delivered while it had
        // pieces to send, less what the stream needs) repaying the lag
        // within [`CATCH_UP_MS`]. A lag this side's own pause made, the
        // radio idle meanwhile, is repaid at once and costs no quality.
        let need = u64::from(bps_of(now));
        let surplus = u64::from(delivered_bps).saturating_sub(need);
        let catching = surplus * u64::from(CATCH_UP_MS) >= u64::from(behind_ms) * need;
        if behind_ms > LAG_MS && !catching {
            self.probe_at = ms.wrapping_add(PROBE_EVERY_MS);
            self.streak = false;
            self.why = "behind";
            // just enough under the link to repay the lag within
            // CATCH_UP_MS (rate r with (link - r) * CATCH_UP_MS = lag * r):
            // a 130 ms lag at the link's edge an 11% cut, not a fixed 25%
            // (the simulated A50 fell 32 to 23 after each of this side's
            // pauses); a deep lag still cuts deep
            let repay = u64::from(recent) * u64::from(CATCH_UP_MS)
                / (u64::from(CATCH_UP_MS) + u64::from(behind_ms));
            return fit(repay as u32).min(now);
        }
        // Sends waiting is a slow link only when the radio also delivered
        // less than the stream needs: a catch-up after this side's own
        // pause waits too, with the radio carrying all it can (its
        // delivered rate then the link's, a good sample, not a reason).
        if blocked_pct > BUSY_HIGH && !probed && delivered_bps < bps_of(now) {
            if core::mem::take(&mut self.settle) {
                self.why = "settling";
                return now;
            }
            self.streak = false;
            self.probe_at = ms.wrapping_add(PROBE_EVERY_MS);
            // the level the radio backed up at is the link's edge for now:
            // idle-window climbs stop short of it (as a failed probe's)
            self.failed = now;
            self.failed_until = ms.wrapping_add(FAILED_MS);
            self.why = "radio busy";
            // just past the link's edge (the stream within 10% of what the
            // radio delivered): just under it, not a full headroom's drop
            // (the simulated A50 sagged 33 to 26 at every busy window, the
            // sound going soft each time); far past it, the headroom
            let share = if bps_of(now) / 100 * 90 <= recent {
                EDGE_SHARE
            } else {
                HEADROOM
            };
            return fit(recent / 100 * share).min(now.saturating_sub(1).max(min));
        }
        if probed {
            // the radio took the probe only if it delivered the higher
            // rate: then try again sooner, climbing back fast; else back
            // under what it delivered
            // (only by what it delivered: sends need not wait yet while the
            // stream eats its head start, and the next window is 165 ms
            // behind; the simulated A50 sank 37 to 22 that way)
            if blocked_pct <= BUSY_HIGH && delivered_bps >= bps_of(now) / 100 * 95 {
                self.probe_at = ms.wrapping_add(PROBE_AGAIN_MS);
                self.streak = true;
                self.why = "probe held";
                return now;
            }
            // a failed probe: back to the level it climbed from, known to
            // fit (its window's backlog drags what it delivered under the
            // link's rate: fitting that dropped bta2dp-0025's simulation
            // from 27 to 18 at every probe, the sound going soft each time);
            // a link that really slowed shows in the next window
            self.streak = false;
            self.failed = now;
            self.failed_until = ms.wrapping_add(FAILED_MS);
            self.settle = true;
            self.probe_at = ms.wrapping_add(PROBE_EVERY_MS);
            let back = if self.good >= min && self.good < now {
                self.good
            } else {
                fit(recent / 100 * 95)
            };
            self.why = "probe failed";
            return back.min(now.saturating_sub(1).max(min));
        }
        // An idle radio (no send waited, the stream caught up) is the link
        // saying there is room: climb at once rather than on the 3 s clock
        // (bta2dp-0025 sat at 7-18 for 8 s after the set-up's messages
        // ended, the song "tinny" at its start).
        let idle = blocked_pct <= BUSY_LOW / 4 && behind_ms <= KEPT_UP_MS;
        if (idle || ms.wrapping_sub(self.probe_at) < u32::MAX / 2) && now < max {
            self.probing = true;
            self.good = now;
            let remembered = self.failed > now && self.failed_until.wrapping_sub(ms) < u32::MAX / 2;
            if remembered {
                // halfway to the level that failed; next to it, hold
                if self.failed <= now + 1 {
                    self.probing = false;
                    self.probe_at = self.failed_until;
                    self.why = "at the edge";
                    return now;
                }
                self.why = "probe halfway";
                return now + (self.failed - now) / 2;
            }
            // an idle radio's climb steps gently each half second; the 3 s
            // clock's, after a probe that held, further
            let gain = if self.streak && !idle { 130 } else { 115 };
            self.why = if idle { "probe, radio idle" } else { "probe" };
            return fit(bps_of(now) / 100 * gain).max(now + 1).min(max);
        }
        self.why = "hold";
        now
    }
}

/// The window [`Window`] measures over (ms): the game's
/// (`rp_sys::headset`).
pub const WINDOW_MS: u32 = 500;

/// [`Rate`] fed as the game's headset feeds it, for a stream whose sends
/// wait on a full radio rather than a hold of its own (the OS's music):
/// each [`WINDOW_MS`], the radio's delivered rate over the time sends
/// waited, the share of the window they waited and the lag, to [`Rate`].
///
/// Kit os-0032 (the music glitched, the game did not): the music
/// held one level (bitpool 24 a whole song, the radio full 4,725 times in
/// 4 s, 307 ms behind, past the headset's 200 ms), the game steered and
/// played clean on the same headset and air. Rule 0: Android holds one
/// level and cuts out; PipeWire steps at every backlog and is heard
/// stepping; this steps on a window's measure only, never under the floor
/// for a lag the link can repay, and climbs back on an idle radio.
#[derive(Clone, Copy, Debug, Default)]
pub struct Window {
    rate: Rate,
    t: u32,
    bytes: u64,
    wait: u32,
    last: u32,
}

impl Window {
    /// Why the last window chose its bitpool (for the run's log).
    #[must_use]
    pub const fn why(&self) -> &'static str {
        self.rate.why
    }

    /// No measure yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            rate: Rate::new(),
            t: 0,
            bytes: 0,
            wait: 0,
            last: 0,
        }
    }

    /// `n` bytes the radio took.
    pub const fn sent(&mut self, n: usize) {
        self.bytes += n as u64;
    }

    /// A pass at `ms`: `waiting` if sends due found the radio full,
    /// `behind` the stream's lag (ms); at a window's end the bitpool to
    /// set (from `now` in `range`, `bps_of` a bitpool's rate).
    pub fn pass(
        &mut self,
        ms: u32,
        waiting: bool,
        behind: u32,
        now: u8,
        range: (u8, u8),
        bps_of: &dyn Fn(u8) -> u32,
    ) -> Option<u8> {
        if waiting {
            self.wait += ms.wrapping_sub(self.last).min(WINDOW_MS);
        }
        self.last = ms;
        if self.t == 0 {
            self.t = ms.max(1);
            return None;
        }
        let w = ms.wrapping_sub(self.t);
        if w < WINDOW_MS {
            return None;
        }
        let span = if self.wait == 0 { w } else { self.wait.max(1) };
        let d_bps = (self.bytes * 8 * 1000 / u64::from(span)) as u32;
        let pct = self.wait * 100 / w;
        let b = self.rate.window(now, range, d_bps, pct, behind, ms, bps_of);
        (self.t, self.bytes, self.wait) = (ms.max(1), 0, 0);
        Some(b)
    }
}

/// One step of the bitpool.
pub const STEP: u8 = 4;
/// Behind real time past this (ms) is congestion as a long queue is: the
/// headset's buffer (the A50 reports 200 ms) drains while the stream lags.
/// Over a packet's own length at the lowest bitpool (15 frames, 43 ms) and
/// the radio's six pieces: 60 ms read normal packet timing as lag and held
/// the bitpool at 13 on a link 17% busy (bta2dp-0019).
/// 80 ms since bta2dp-0021: at 120 the stream was 230 ms behind before
/// the first step down and the A50 cut in and out; a packet at the
/// bitpools that lag spans under 15 ms.
pub const LAG_MS: u32 = 80;
/// A lag the link repays within this (ms) is no reason to cut quality.
pub const CATCH_UP_MS: u32 = 1_000;
/// How long a bitpool that lagged stays out of reach of climbs (ms): the
/// level found is held, re-tried after half a minute.
pub const CEILING_MS: u32 = 30_000;
/// Busier than this (% of a window waiting for a radio buffer): a step
/// down. Quieter than [`BUSY_LOW`]: a step up.
pub const BUSY_HIGH: u32 = 40;
/// See [`BUSY_HIGH`].
pub const BUSY_LOW: u32 = 20;
/// The window [`Steer::busy`] is read over (ms).
pub const BUSY_WINDOW_MS: u32 = 500;
/// A stream behind by no more than this (ms) counts as keeping up.
pub const KEPT_UP_MS: u32 = LAG_MS / 2;

/// The bitpool, steered by how long the radio's queue stays long.
///
/// Rule 0. Bluedroid's and PulseAudio's sources lower the bitpool when a
/// packet is handed over to a queue already long (or a send would block),
/// so a burst after a late wake (the audio loop catching up 250 ms in one
/// go) reads as a congested radio and costs seconds of lower quality while
/// the radio is fine. Ours judges persistence: a queue past [`BACKLOG`]
/// for [`PERSIST_MS`] (the radio slower than the music, or stalled while
/// Wi-Fi holds the air) steps down, then a step every [`REPEAT_MS`] while
/// it stays; a burst the radio drains in time costs nothing.
#[derive(Clone, Copy, Debug)]
pub struct Steer {
    min: u8,
    max: u8,
    now: u8,
    /// Packets handed to the radio and not yet reported sent.
    queued: u16,
    /// Since when the queue has been clear (ms), if it is.
    clear_since: Option<u32>,
    /// Since when it has been past [`BACKLOG`] (ms), and the next step's
    /// time.
    long_since: Option<(u32, u32)>,
    /// The highest bitpool climbs may reach, and until when (ms): under
    /// the last one that lagged, for [`CEILING_MS`], so the stream doesn't
    /// bounce off the link's limit (each bounce a burst of lag).
    ceiling: u8,
    ceiling_until: u32,
    /// One level for the whole play (M6c, ADR-0033 M2: the A50 heard each
    /// change of level as a cut-out, bta2dp-0039): the steering's measures
    /// go on, the bitpool doesn't move.
    held: Option<u8>,
}

impl Steer {
    /// Inside A2DP's agreed range, starting at its top.
    #[must_use]
    pub const fn new(min: u8, max: u8) -> Self {
        Self {
            min,
            max,
            now: max,
            queued: 0,
            clear_since: None,
            long_since: None,
            ceiling: max,
            ceiling_until: 0,
            held: None,
        }
    }

    /// The bitpool for the next frame.
    #[must_use]
    pub const fn bitpool(&self) -> u8 {
        match self.held {
            Some(b) => b,
            None => self.now,
        }
    }

    /// One level held for the whole play (clamped to the range), the
    /// steering's own changes ignored.
    pub fn hold(&mut self, b: u8) {
        let b = b.clamp(self.min, self.max);
        self.now = b;
        self.held = Some(b);
    }

    /// The bitpool set from outside (clamped to the range): the caller's
    /// rate control steers from here, so a held level lets go (kit
    /// os-0032: the music's start level stayed held and every step its
    /// steering set was ignored, the song cutting out at 24).
    pub fn set(&mut self, b: u8) {
        self.now = b.clamp(self.min, self.max);
        self.held = None;
    }

    /// The agreed range.
    #[must_use]
    pub const fn range(&self) -> (u8, u8) {
        (self.min, self.max)
    }

    /// A packet handed to the radio.
    pub const fn sent(&mut self) {
        // the queue's own check (completed) restarts the climb while
        // packets wait; a send alone doesn't, or a stream steered by its
        // lag never climbs (bta2dp-0018 to -0020: held at 13, then 9)
        self.queued = self.queued.saturating_add(1);
    }

    /// Packets at the radio now.
    #[must_use]
    pub const fn queued(&self) -> u16 {
        self.queued
    }

    /// The radio reported `n` packets sent (HCI's Number Of Completed
    /// Packets for this link) at `ms`; the audio loop also calls it with
    /// `n` 0 at each wake, so a radio that reports nothing is noticed.
    pub fn completed(&mut self, n: u16, ms: u32) {
        self.queued = self.queued.saturating_sub(n);
        if self.queued > BACKLOG {
            self.clear_since = None;
            match self.long_since {
                None => self.long_since = Some((ms, ms.wrapping_add(PERSIST_MS))),
                Some((t, next)) if ms.wrapping_sub(next) < u32::MAX / 2 => {
                    self.now = self.now.saturating_sub(STEP).max(self.min);
                    self.long_since = Some((t, ms.wrapping_add(REPEAT_MS)));
                }
                Some(_) => {}
            }
            return;
        }
        self.long_since = None;
        if self.queued > 0 {
            self.clear_since = None;
            return;
        }
        self.clear_for(ms);
    }

    /// The stream is `behind` ms behind real time at `ms`: past [`LAG_MS`]
    /// it steps down as a persistent queue does; caught up (under a third
    /// of it) it may climb. The sender's own measure: a radio whose
    /// completions are taken by a blocking send (the X51v's) still steers
    /// (bta2dp-0016 stayed at bitpool 53 while 9.5 s behind).
    pub fn lag(&mut self, behind: u32, ms: u32) {
        if behind > LAG_MS {
            self.clear_since = None;
            match self.long_since {
                None => self.long_since = Some((ms, ms.wrapping_add(PERSIST_MS))),
                Some((t, next)) if ms.wrapping_sub(next) < u32::MAX / 2 => {
                    // a step under the level that lagged
                    self.ceiling = self.now.saturating_sub(STEP + 1).max(self.min);
                    self.ceiling_until = ms.wrapping_add(CEILING_MS);
                    self.now = self.now.saturating_sub(STEP).max(self.min);
                    self.long_since = Some((t, ms.wrapping_add(REPEAT_MS)));
                }
                Some(_) => {}
            }
            return;
        }
        self.long_since = None;
        if behind > KEPT_UP_MS {
            self.clear_since = None;
            return;
        }
        self.clear_for(ms);
    }

    /// The radio's busyness over the last window (`pct`: the share of
    /// time sends waited for a free radio buffer) at `ms`: past
    /// [`BUSY_HIGH`] a step down, and that level out of reach for
    /// [`CEILING_MS`]; under [`BUSY_LOW`] a step up. The link's headroom
    /// read directly, before any lag reaches the listener (bta2dp-0022:
    /// 0% at bitpool 9, about 20% at the 225 kbps that lagged, where lag
    /// steering had already starved the A50).
    pub fn busy(&mut self, pct: u32, ms: u32) {
        if pct > BUSY_HIGH {
            self.ceiling = self.now.saturating_sub(1).max(self.min);
            self.ceiling_until = ms.wrapping_add(CEILING_MS);
            self.now = self.now.saturating_sub(STEP).max(self.min);
        } else if pct < BUSY_LOW {
            let top = if ms.wrapping_sub(self.ceiling_until) < u32::MAX / 2 {
                self.max
            } else {
                self.ceiling
            };
            self.now = self.now.saturating_add(STEP).min(top).max(self.now);
        }
    }

    /// A lagging stream's emergency step down (no climb, no ceiling: a
    /// stall, not the link's rate, may cause it).
    pub fn lagging(&mut self, behind: u32) {
        if behind > LAG_MS {
            self.now = self.now.saturating_sub(STEP).max(self.min);
        }
    }

    /// Clear at `ms`: a step up each [`CLIMB_MS`] it stays clear.
    fn clear_for(&mut self, ms: u32) {
        match self.clear_since {
            None => self.clear_since = Some(ms),
            Some(t) if ms.wrapping_sub(t) >= CLIMB_MS => {
                let top = if ms.wrapping_sub(self.ceiling_until) < u32::MAX / 2 {
                    self.max
                } else {
                    self.ceiling
                };
                self.now = self.now.saturating_add(STEP).min(top).max(self.now);
                self.clear_since = Some(ms);
            }
            Some(_) => {}
        }
    }
}

/// The largest packet built (bytes); a headset's larger channel is used
/// up to this.
pub const MAX_PACKET: usize = 1024;

/// One A2DP stream: the mixer's 44.1 kHz stereo in, SBC frames at the
/// steered bitpool, packets out. The volume is the mixer's (ADR-0032's
/// per-output volume, applied before its dither; unity where the headset
/// has absolute volume), never scaled again here.
#[derive(Clone, Debug)]
pub struct Stream {
    enc: rp_sbc::Encoder,
    cfg: rp_sbc::Config,
    packer: Packer,
    steer: Steer,
    /// PCM waiting for a whole frame (interleaved stereo).
    pcm: [i16; 2 * 128],
    have: usize,
    /// Frames waiting for a whole packet.
    frames: [u8; MAX_PACKET],
    used: usize,
    count: usize,
}

impl Stream {
    /// For the settings A2DP agreed (`avdtp::Source::config`: single
    /// choices and the bitpool range), the media channel's `mtu` and a
    /// random `ssrc`; `None` for settings `rp-sbc` can't encode.
    #[must_use]
    pub fn new(chosen: &crate::avdtp::Sbc, mtu: u16, ssrc: u32) -> Option<Self> {
        let cfg = rp_sbc::Config::from_a2dp(chosen.freq_mode, chosen.blocks_bands, chosen.max)?;
        let min = chosen.min.max(2);
        if !cfg.valid() || min > chosen.max {
            return None;
        }
        Some(Self {
            enc: rp_sbc::Encoder::new(),
            cfg,
            packer: Packer::new(mtu.min(MAX_PACKET as u16), ssrc),
            steer: Steer::new(min, chosen.max),
            pcm: [0; 2 * 128],
            have: 0,
            frames: [0; MAX_PACKET],
            used: 0,
            count: 0,
        })
    }

    /// SCMS-T content protection was agreed (AVDTP's configuration): each
    /// packet carries its header.
    #[must_use]
    pub const fn with_scms_t(mut self) -> Self {
        self.packer.scms_t = true;
        self
    }

    /// [`with_scms_t`](Self:with_scms_t) on a stream already in its place
    /// (a stream is too big to move through a builder's chain on the OS's
    /// stack).
    pub const fn set_scms_t(&mut self) {
        self.packer.scms_t = true;
    }

    /// RTP's sequence number and timestamp next (a stream handed to
    /// Game Mode's runner and back carries on from them, M7b).
    #[must_use]
    pub const fn rtp(&self) -> (u16, u32) {
        (self.packer.seq, self.packer.stamp)
    }

    /// Carries on from another stream's RTP (`rtp`): the headset sees one
    /// stream with no gap in its numbers.
    pub const fn set_rtp(&mut self, (seq, stamp): (u16, u32)) {
        self.packer.seq = seq;
        self.packer.stamp = stamp;
    }

    /// [`with_piece`](Self:with_piece) on a stream in its place.
    pub const fn set_piece(&mut self, piece: usize) {
        self.packer.set_piece(piece);
    }

    /// The radio's ACL piece size (HCI's Read Buffer Size): packets then
    /// fill whole pieces ([`Packer::room`]).
    #[must_use]
    pub const fn with_piece(mut self, piece: usize) -> Self {
        self.packer.set_piece(piece);
        self
    }

    /// The bitpool now.
    #[must_use]
    pub const fn bitpool(&self) -> u8 {
        self.steer.bitpool()
    }

    /// How the encoder chooses joint stereo from the next frame: the
    /// least-error search, or the specification's test at about half the
    /// encoder's time (R731: the CPU's own rate control).
    pub fn set_cheap(&mut self, cheap: bool) {
        self.enc.join = if cheap {
            rp_sbc::Join::Spec
        } else {
            rp_sbc::Join::Error
        };
    }

    /// Whether the encoder uses the specification's cheaper test now.
    #[must_use]
    pub fn cheap(&self) -> bool {
        self.enc.join == rp_sbc::Join::Spec
    }

    /// The bitpool set (within the agreed range) by the caller's rate
    /// control ([`Rate`]).
    pub fn set_bitpool(&mut self, b: u8) {
        self.steer.set(b);
    }

    /// One level for the whole play ([`Steer::hold`]): the learned level
    /// (M6c).
    pub fn hold_bitpool(&mut self, b: u8) {
        self.steer.hold(b);
    }

    /// The agreed bitpool range.
    #[must_use]
    pub const fn range(&self) -> (u8, u8) {
        self.steer.range()
    }

    /// The stream's rate at bitpool `b` (bits a second, as the radio
    /// carries it: SBC's frames and each packet's RTP, SCMS-T and L2CAP
    /// headers).
    #[must_use]
    pub fn bps_of(&self, b: u8) -> u32 {
        let cfg = rp_sbc::Config {
            bitpool: b,
            ..self.cfg
        };
        let len = cfg.frame_len().max(1);
        let n = (self.packer.room(len) / len).max(1);
        let bytes = n * len + self.packer.header() + 4;
        (bytes as u64 * 8 * 44_100 / (cfg.samples() * n) as u64) as u32
    }

    /// The music one packet carries at the bitpool now, in ms (a held
    /// packet's share of the lag, for [`Rate`]'s `behind`).
    #[must_use]
    pub fn packet_ms(&self) -> u32 {
        let cfg = rp_sbc::Config {
            bitpool: self.bitpool(),
            ..self.cfg
        };
        let len = cfg.frame_len().max(1);
        let n = (self.packer.room(len) / len).max(1);
        (cfg.samples() * n * 1000 / 44_100) as u32
    }

    /// The mixer's samples (interleaved stereo): every whole frame encoded,
    /// every whole packet sent; the rest kept for the next call.
    pub fn push(&mut self, mut pcm: &[i16], send: &mut dyn FnMut(&[u8])) {
        let want = 2 * self.cfg.samples();
        while !pcm.is_empty() {
            let n = (want - self.have).min(pcm.len());
            self.pcm[self.have..self.have + n].copy_from_slice(&pcm[..n]);
            self.have += n;
            pcm = &pcm[n..];
            if self.have == want {
                self.have = 0;
                self.frame(send);
            }
        }
    }

    /// One frame from the whole PCM block, packed; the packet sent first
    /// if this frame wouldn't fit it.
    fn frame(&mut self, send: &mut dyn FnMut(&[u8])) {
        let cfg = rp_sbc::Config {
            bitpool: self.steer.bitpool(),
            ..self.cfg
        };
        let len = cfg.frame_len();
        let room = self.packer.room(len);
        if self.count == 15 || self.used + len > room {
            self.flush(send);
        }
        let samples = cfg.samples();
        let mut mono = [0i16; 128];
        let input: &[i16] = if cfg.mode.channels() == 1 {
            for (m, lr) in mono
                .iter_mut()
                .zip(self.pcm[..2 * samples].as_chunks::<2>().0)
            {
                *m = ((i32::from(lr[0]) + i32::from(lr[1])) >> 1) as i16;
            }
            &mono[..samples]
        } else {
            &self.pcm[..2 * samples]
        };
        if let Ok(n) = self.enc.encode(&cfg, input, &mut self.frames[self.used..]) {
            self.used += n;
            self.count += 1;
        }
    }

    /// One frame encoded elsewhere (a test's reference encoder, ffmpeg's),
    /// packed as [`Self::push`] packs its own: the same RTP sequence and
    /// timestamps. A frame longer than a packet is dropped.
    pub fn push_encoded(&mut self, frame: &[u8], send: &mut dyn FnMut(&[u8])) {
        let room = self.packer.room(frame.len());
        if frame.len() > room {
            return;
        }
        if self.count == 15 || self.used + frame.len() > room {
            self.flush(send);
        }
        self.frames[self.used..self.used + frame.len()].copy_from_slice(frame);
        self.used += frame.len();
        self.count += 1;
    }

    /// Sends the frames waiting (the stream pausing, or a packet full).
    pub fn flush(&mut self, send: &mut dyn FnMut(&[u8])) {
        if self.count == 0 {
            return;
        }
        let mut out = [0u8; MAX_PACKET];
        let samples = self.cfg.samples() as u32;
        if let Some(n) = self
            .packer
            .pack(&self.frames[..self.used], self.count, samples, &mut out)
        {
            send(&out[..n]);
            self.steer.sent();
        }
        self.used = 0;
        self.count = 0;
    }

    /// The radio reported `n` of this link's packets sent at `ms`.
    pub fn completed(&mut self, n: u16, ms: u32) {
        self.steer.completed(n, ms);
    }

    /// The stream is `behind` ms behind real time at `ms` ([`Steer::lag`]).
    pub fn lag(&mut self, behind: u32, ms: u32) {
        self.steer.lag(behind, ms);
    }

    /// The radio's busyness over a window ([`Steer::busy`]).
    pub fn busy(&mut self, pct: u32, ms: u32) {
        self.steer.busy(pct, ms);
    }

    /// An emergency step down ([`Steer::lagging`]).
    pub fn lagging(&mut self, behind: u32) {
        self.steer.lagging(behind);
    }
}

/// Each headset's music level, learned between plays (ADR-0033 M2).
///
/// Rule 0. Android fixes one rate for every basic-rate headset (229 kbps, bitpool 33) and
/// never moves it; PipeWire starts at the top and steps down mid-song when its socket backs
/// up. Neither fits every headset: the A50 cut out at 33 in its slow spells (bta2dp-0037,
/// -0040), and it glitched at every change of level mid-song (bta2dp-0039: about twenty
/// changes, nothing skipped, testing by ear gave each as a cut-out). Ours holds one level for
/// a whole play and learns each headset's own best between plays: two plays in a row clean
/// with room to spare (no four-second piece with sends waiting [`ROOM_PCT`] or more) earn one
/// step up; a clean play without that room holds; a step up that fell behind goes straight
/// back to the level that played clean and waits [`AFTER_FAILED_STEP`] clean plays before
/// trying it again (a probe each few plays would be a play with cut-outs each few plays); a
/// play that fell behind at a level it had held (the air changed) steps two down. Every
/// headset settles at the highest level its own radio carries steadily, kept with its pairing
/// (`bonds::Bond::level`), and a new one starts at [`START_BITPOOL`].
pub mod level {
    /// A headset's first play: 28 (195 kbps at 44.1 kHz joint stereo), the
    /// level the A50 played clean on the X51v's basic-rate radio
    /// (bta2dp-0035), where Android's 33 cut out (bta2dp-0037) and Windows
    /// Mobile's 39 skipped (2026-12-10). A headset whose link carries more
    /// climbs from here.
    pub const START_BITPOOL: u8 = 28;
    /// The lowest a headset is taken to (17, about 135 kbps: still
    /// clearly better than a phone call). A step under 19-20's cost
    /// ([`pieces_x10`]: 49.2 pieces a second against 57.4): today-0179's
    /// drop to 19 when the music fell behind cost the radio what 20 did,
    /// so it never caught up and cut out every few seconds.
    pub const FLOOR: u8 = 17;
    /// Under the floor, only for a link that cuts at the floor itself: 15
    /// takes 45.9 pieces a second where 17 takes 49.2, and beside a PS4
    /// controller the A50's link carried 44-48 (today-0244: up to 1,007 ms
    /// behind at 17 for 20 s at a time). A little duller for as long as the
    /// air is that short beats a cut every second; never started at, never
    /// learned, and left again once the music has been calm.
    pub const LAST: u8 = 15;
    /// A piece with sends waiting this share of its time or more had no
    /// room to spare.
    pub const ROOM_PCT: u32 = 30;
    /// Clean plays in a row that earn a step up.
    pub const CLEAN_TO_CLIMB: i8 = 2;
    /// Clean plays waited after a step up fell behind, before trying it
    /// again.
    pub const AFTER_FAILED_STEP: i8 = 20;
    /// The run kept with a level just stepped up to: its first play there
    /// is a trial.
    const TRIAL: i8 = i8::MIN;

    /// How a play went.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Play {
        /// Audio skipped because the radio fell too far behind.
        pub skipped_ms: u32,
        /// The worst four-second piece's share of time sends waited for a
        /// radio buffer.
        pub worst_wait_pct: u32,
    }

    /// The piece a play is judged by (ms of music), as the test image's.
    pub const PIECE_MS: u32 = 4_000;
    /// A gap between two passes counted at most this much (a stall of the
    /// caller's own is not the radio's).
    const GAP_MS: u32 = 100;

    /// A play judged as it goes, by the OS's session and the game's pump
    /// alike (M6c): the music's time, what of it was lost, and each
    /// [`PIECE_MS`] piece's share of time the radio had no free buffer
    /// while music was due (the test image's "sends waited", for senders
    /// that never wait: a full radio is the same measure).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Judge {
        last: Option<(u32, bool)>,
        piece_ms: u32,
        piece_full_ms: u32,
        worst: u32,
        played_ms: u32,
        skipped_ms: u32,
    }

    impl Judge {
        /// Nothing judged yet (a `const` [`Default`]).
        pub const DEFAULT: Self = Self {
            last: None,
            piece_ms: 0,
            piece_full_ms: 0,
            worst: 0,
            played_ms: 0,
            skipped_ms: 0,
        };

        /// A pass at `ms` while music plays: `full` if the radio had no
        /// buffer for music that was due.
        pub fn pass(&mut self, ms: u32, full: bool) {
            if let Some((t, was_full)) = self.last {
                let d = ms.wrapping_sub(t).min(GAP_MS);
                self.played_ms = self.played_ms.saturating_add(d);
                self.piece_ms += d;
                if was_full {
                    self.piece_full_ms += d;
                }
                if self.piece_ms >= PIECE_MS {
                    self.close_piece();
                }
            }
            self.last = Some((ms, full));
        }

        fn close_piece(&mut self) {
            if let Some(pct) = (self.piece_full_ms * 100).checked_div(self.piece_ms) {
                self.worst = self.worst.max(pct);
            }
            self.piece_ms = 0;
            self.piece_full_ms = 0;
        }

        /// The music stopped (a pause): the next pass starts afresh.
        pub fn rest(&mut self) {
            self.last = None;
        }

        /// `ms` of music lost (dropped for a full radio, or fallen past
        /// what the headset holds).
        pub fn lost(&mut self, ms: u32) {
            self.skipped_ms = self.skipped_ms.saturating_add(ms);
        }

        /// The play, once at least one piece of music played (a chime
        /// alone teaches nothing).
        #[must_use]
        pub fn play(&self) -> Option<Play> {
            if self.played_ms < PIECE_MS {
                return None;
            }
            let mut j = *self;
            // a last piece of a second or more counts
            if j.piece_ms >= PIECE_MS / 4 {
                j.close_piece();
            }
            Some(Play {
                skipped_ms: j.skipped_ms,
                worst_wait_pct: j.worst,
            })
        }

        /// Whether no music plays now (none yet, or rested since).
        #[must_use]
        pub const fn resting(&self) -> bool {
            self.last.is_none()
        }

        /// Music played so far (ms).
        #[must_use]
        pub const fn played_ms(&self) -> u32 {
            self.played_ms
        }
    }

    /// The level to play at: the learned one, or the start for a headset
    /// with none, inside what it agreed.
    #[must_use]
    pub fn start(kept: (u8, u8), lo: u8, hi: u8) -> u8 {
        let b = if kept.0 == 0 { START_BITPOOL } else { kept.0 };
        b.clamp(lo.max(FLOOR.min(hi)), hi)
    }

    /// The level and clean run to keep after a play at `at`. The run is
    /// kept as a signed byte: below zero, the clean plays still owed after
    /// a failed step up.
    #[must_use]
    pub fn learn(kept: (u8, u8), at: u8, play: Play, lo: u8, hi: u8) -> (u8, u8) {
        let floor = lo.max(FLOOR.min(hi));
        let run = if kept.0 == at { kept.1 as i8 } else { 0 };
        let trial = run == TRIAL;
        let run = if trial { 0 } else { run };
        let keep = |b: u8, r: i8| (b.clamp(floor, hi), r as u8);
        if play.skipped_ms > 0 {
            // a step up that failed: back to the level below, plays owed
            return if trial {
                keep(at - 1, CLEAN_TO_CLIMB - 1 - AFTER_FAILED_STEP)
            } else {
                keep(at.saturating_sub(2), 0)
            };
        }
        if play.worst_wait_pct >= ROOM_PCT {
            return keep(at, run.min(0));
        }
        let run = run.saturating_add(1);
        if run >= CLEAN_TO_CLIMB && at < hi {
            keep(at + 1, TRIAL)
        } else {
            keep(at, run)
        }
    }

    /// The headset's room measured again (R878's half second of silence) at
    /// a play's start this long (ms) after the last: a spell of bad air is
    /// over in minutes, a connection lasts hours (kit 21, today-0291: 17
    /// for a whole station, the room measured once, at the connection).
    pub const MEASURE_AGAIN_MS: u32 = 300_000;

    /// Whether a play starting at `now` measures first, the last measure of
    /// this air on this connection at `last`.
    #[must_use]
    pub fn measure_due(last: Option<u32>, now: u32) -> bool {
        last.is_none_or(|t| now.wrapping_sub(t) >= MEASURE_AGAIN_MS)
    }

    /// What can begin a play at the headset.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Begin {
        /// The stream agreed: nothing has sounded yet.
        Opened,
        /// Music: each song, a station, a play after a pause.
        Music,
        /// A chime or the volume's tick: it must sound at once.
        Chime,
        /// Wi-Fi joined or left between two sounds.
        Air,
    }

    /// Whether a sound waits for the headset's stream, and when each air
    /// (quiet, Wi-Fi's) was last measured: what decides when the level is
    /// taken afresh and when the half second of silence may run.
    ///
    /// The silence is only ever added to silence: a sound waits from its
    /// first ask until [`Starts::paused`], songs one after another and a
    /// station changed included, and while one waits nothing measures.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Starts {
        waiting: bool,
        measured: [Option<u32>; 2],
    }

    impl Starts {
        /// No sound yet, nothing measured.
        pub const NEW: Self = Self {
            waiting: false,
            measured: [None; 2],
        };

        /// `what` begins at `now`, the stream `suspended` or not, Wi-Fi on
        /// the air or not (`busy`): `None` the level stays as it is, else
        /// the learned level taken, after a measure if `Some(true)`.
        pub fn begin(
            &mut self,
            what: Begin,
            suspended: bool,
            busy: bool,
            now: u32,
        ) -> Option<bool> {
            let due = measure_due(self.measured[usize::from(busy)], now);
            let silent = !self.waiting;
            match what {
                Begin::Opened => Some(due),
                Begin::Air => Some(due && silent),
                Begin::Music | Begin::Chime => {
                    self.waiting = true;
                    (silent && suspended).then_some(due && what == Begin::Music)
                }
            }
        }

        /// The stream told to rest: no sound waits.
        pub const fn paused(&mut self) {
            self.waiting = false;
        }

        /// Whether a sound waits.
        #[must_use]
        pub const fn waiting(&self) -> bool {
            self.waiting
        }

        /// This air measured at `now`: whether it had been before.
        pub fn measured(&mut self, busy: bool, now: u32) -> bool {
            self.measured[usize::from(busy)].replace(now).is_some()
        }
    }

    /// The level to keep after a play: `learned` ([`learn`]'s), set by
    /// the link's measured room `fit` where 2 s or more of it was
    /// measured (never past it after a lag); a play that fell behind with
    /// no room measured keeps the floor (R937, today-0220 to 0224: the
    /// game's play at 53 fell behind unmeasured, [`learn`] kept 51, and
    /// every song after it started at 51 on a link that carries about 60
    /// pieces a second, fell a second behind in its first 8 s and dropped
    /// to the floor: a cut-out at the start of each song).
    #[must_use]
    pub fn settle(learned: u8, play: Play, fit: Option<u8>, lo: u8, hi: u8) -> u8 {
        match fit {
            Some(f) if play.skipped_ms > 0 => f.min(learned),
            // (a clean play's "room" is often only its own rate: the radio
            // kept full by sound sent early, not a link at its limit)
            Some(f) => f.max(learned),
            None if play.skipped_ms > 0 => lo.max(FLOOR.min(hi)),
            None => learned,
        }
    }

    /// The radio's pieces a second a level needs (tenths): SBC at 44.1
    /// kHz, joint stereo, 8 subbands and 16 blocks makes `13 + 2 * level`
    /// bytes a frame, 344.5 frames a second, packed in whole frames into
    /// the BRF6150's 339-byte pieces as the packer packs them
    /// ([`super::packing`], L2CAP's least MTU, 672). A staircase, not a
    /// slope (today-0179: 19, 20 and 21 all take 57.4 pieces a second, 18
    /// takes 53.0): the level chosen is the top of the step the room pays
    /// for, and a drop goes down a whole step.
    #[must_use]
    pub const fn pieces_x10(level: u8) -> u32 {
        let (n, p) = super::packing(
            13 + 2 * level as usize,
            672 - super::HEADER,
            4 + super::HEADER,
            339,
        );
        (p as u32 * 34_453) / (n as u32 * 10)
    }

    /// The highest level the link's measured room carries (`room_x10`,
    /// its pieces a second while the radio was full, in tenths) with a
    /// tenth to spare, inside the headset's range and never under the
    /// floor (R866, kit e6f4914a: the learned level climbed a step per two
    /// clean songs and fell two at any lag, so the A50 sat at 19 for whole
    /// songs while its link freed what 19 needed and more).
    ///
    /// Rule 0: Android and Windows Mobile fix the level at the headset's
    /// highest (53 and 39) and let it break up; the level learned between
    /// plays (ours till now) is slow and blind to the air's room. The
    /// radio itself says the room: while all its buffers wait, the pieces
    /// it frees a second are what the link carries. Measured each play,
    /// the next play starts at the level that fits it.
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    #[must_use]
    pub fn fits(room_x10: u32, lo: u8, hi: u8) -> u8 {
        let floor = lo.max(FLOOR.min(hi));
        let room = room_x10 * 9 / 10;
        let mut b = floor;
        while b < hi && pieces_x10(b + 1) <= room {
            b += 1;
        }
        b
    }

    /// R878: the level a silent start's measure fits: `freed` pieces in
    /// `ms` with the radio kept full of silence.
    #[inline(never)]
    #[must_use]
    pub fn probed(freed: u32, ms: u32, lo: u8, hi: u8) -> u8 {
        fits(freed * 10_000 / ms.max(1), lo, hi)
    }

    /// The link's room, measured as a play goes: over each two-second
    /// stretch, the radio's pieces freed a second; a stretch whose passes
    /// found the radio full a third of the time or more ([`ROOM_PCT`]) was
    /// the link at its limit, and its rate is the room. A stretch with
    /// room to spare says only what was sent, so it counts for nothing.
    ///
    /// (today-0178: the first way, counting only between two passes that
    /// both found it full, read 41 pieces a second where 58 got through:
    /// a piece freed leaves the radio not full, so the moments it freed
    /// were the ones left out.)
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Room {
        /// The last pass: its time (ms) and the pieces freed so far; none
        /// after a pause.
        last: Option<(u32, u32)>,
        /// This stretch: its time, pieces freed, passes, passes full.
        piece: (u32, u32, u32, u32),
        /// The stretches at the link's limit: their time and pieces.
        ms: u32,
        freed: u32,
    }

    /// A stretch judged (ms).
    const ROOM_PIECE_MS: u32 = 2_000;

    impl Room {
        /// Nothing measured.
        pub const NEW: Self = Self {
            last: None,
            piece: (0, 0, 0, 0),
            ms: 0,
            freed: 0,
        };

        /// A pass at `ms`: whether the radio was `full`, and the pieces
        /// it has freed in all.
        pub fn pass(&mut self, ms: u32, full: bool, freed: u32) {
            if let Some((at, was)) = self.last {
                let p = &mut self.piece;
                p.0 += ms.wrapping_sub(at).min(GAP_MS);
                p.1 += freed.wrapping_sub(was);
                p.2 += 1;
                p.3 += u32::from(full);
                if p.0 >= ROOM_PIECE_MS {
                    if p.3 * 100 >= p.2 * ROOM_PCT {
                        self.ms += p.0;
                        self.freed += p.1;
                    }
                    *p = (0, 0, 0, 0);
                }
            }
            self.last = Some((ms, freed));
        }

        /// The music paused: the next pass starts afresh.
        pub const fn rest(&mut self) {
            self.last = None;
        }

        /// The time measured at the link's limit (ms).
        #[must_use]
        pub const fn measured_ms(&self) -> u32 {
            self.ms
        }

        /// Pieces a second at the link's limit, in tenths; 0 until a
        /// stretch was measured there.
        #[must_use]
        pub const fn x10(&self) -> u32 {
            if self.ms < ROOM_PIECE_MS {
                return 0;
            }
            self.freed * 10_000 / self.ms
        }
    }

    /// Behind real time this far (ms) mid-play, the music drops once to
    /// [`FLOOR`]: the A50 holds about 200 ms (its delay report), so past
    /// 150 the next stall is a cut-out either way.
    pub const DROP_MS: u32 = 150;

    /// The OS's music's level for the rest of a play: held where it
    /// started, never climbing mid-play, dropped once to the floor only
    /// when it falls [`DROP_MS`] behind (ADR-0033 M2: the A50 glitches at
    /// every change of level, bta2dp-0039; today-0163's steering climbed
    /// to 43 mid-song with Wi-Fi on, a second behind, and its probes up
    /// and back were the small cut-outs heard with Wi-Fi off). Climbing
    /// is [`learn`]'s, between plays.
    #[must_use]
    pub fn hold_or_drop(now: u8, lo: u8, hi: u8, behind_ms: u32) -> u8 {
        let floor = lo.max(FLOOR.min(hi));
        if behind_ms > DROP_MS && now > floor {
            floor
        } else {
            now
        }
    }

    /// R1032: behind this far (ms) mid-play, one step down the staircase
    /// ([`step_down`]) before [`DROP_MS`]'s drop to the floor, at most one
    /// a [`STEP_GAP_MS`].
    pub const EARLY_MS: u32 = 80;
    /// R1032: the least time between two mid-play steps down.
    pub const STEP_GAP_MS: u32 = 10_000;
    /// R1032: music this long under [`CALM_MS`] behind earns a step back up,
    /// never past the level the play was held at, and never sooner than
    /// this after the last change (the A50 glitches at each change,
    /// bta2dp-0039: one in 30 s at most, where a song left at the floor
    /// sounded tinny to its end, today-0241).
    pub const CLIMB_CLEAN_MS: u32 = 30_000;
    /// R1032: behind under this counts as clean for a climb.
    pub const CALM_MS: u32 = 40;

    /// R1032: the top of the staircase step under `level`'s (the level
    /// a step that saves the radio pieces lands on), never under `lo`.
    #[must_use]
    pub fn step_down(level: u8, lo: u8) -> u8 {
        let p = pieces_x10(level);
        let mut b = level;
        while b > lo && pieces_x10(b) >= p {
            b -= 1;
        }
        b
    }

    /// R1032: the top of the staircase step over `level`'s, never past
    /// `hi`.
    #[must_use]
    pub fn step_up(level: u8, hi: u8) -> u8 {
        let p = pieces_x10(level);
        let mut b = level;
        while b < hi && pieces_x10(b) <= p {
            b += 1;
        }
        while b < hi && pieces_x10(b + 1) == pieces_x10(b) {
            b += 1;
        }
        b
    }

    /// R1032: a play's mid-song steering state ([`steer_level`]).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Steer {
        /// When the level last changed mid-play (ms).
        changed: Option<u32>,
        /// Since when the music has been calm (ms).
        calm_since: Option<u32>,
    }

    impl Steer {
        /// A play begins: nothing changed, nothing calm yet.
        pub const NEW: Self = Self {
            changed: None,
            calm_since: None,
        };
    }

    /// R1032 (2026-12-23, today-0241: the first 1:30, then; the drop at
    /// 209 s went to the floor and the song stayed there, the next one
    /// "tinny"): the OS's music's level mid-play. Behind past [`DROP_MS`]:
    /// the floor at once, as [`hold_or_drop`]. Behind past [`EARLY_MS`]:
    /// one step down, at most one a [`STEP_GAP_MS`]. Calm for
    /// [`CLIMB_CLEAN_MS`]: one step back up, never past `held` (where the
    /// play started).
    ///
    /// Rule 0: Bluedroid and Windows Mobile hold one level and drop
    /// packets (the "CD skip"); today-0163's game-style steering probed up
    /// and down and the A50 glitched at each change. Ours moves only on
    /// the music's own lag, by whole staircase steps (each one saves the
    /// radio pieces, [`pieces_x10`]), a change at most each 10-30 s, and
    /// climbs back only to what the play earned at its start.
    #[must_use]
    pub fn steer_level(
        now: u8,
        held: u8,
        lo: u8,
        hi: u8,
        behind_ms: u32,
        ms: u32,
        st: &mut Steer,
    ) -> u8 {
        let floor = lo.max(FLOOR.min(hi));
        let since = |t: Option<u32>| t.map_or(u32::MAX, |t| ms.wrapping_sub(t));
        let mut next = now;
        if behind_ms > DROP_MS && now > floor {
            next = floor;
        } else if behind_ms > DROP_MS && since(st.changed) >= STEP_GAP_MS / 4 {
            // still cutting at the floor
            next = now.min(LAST.max(lo));
        } else if behind_ms > EARLY_MS && now > floor && since(st.changed) >= STEP_GAP_MS {
            next = step_down(now, floor).max(floor);
        } else if behind_ms < CALM_MS {
            let calm = *st.calm_since.get_or_insert(ms);
            if now < held.min(hi)
                && ms.wrapping_sub(calm) >= CLIMB_CLEAN_MS
                && since(st.changed) >= CLIMB_CLEAN_MS
            {
                next = step_up(now, held.min(hi));
            }
        } else {
            st.calm_since = None;
        }
        if next != now {
            st.changed = Some(ms);
            st.calm_since = (next > now).then_some(ms);
        }
        next
    }

    /// Wi-Fi's wake settings under a headset's music, in the order tried:
    /// every fifth beacon, every beacon, awake.
    pub const WAKES: usize = 3;

    /// R937: how Wi-Fi wakes under the headset's music, changed only when
    /// a 10 s window of it fell [`DROP_MS`] behind. R885 tried all three
    /// settings for 10 s each every 2.5 minutes, so a clean song spent 20
    /// s of every 2.5 minutes under worse settings: today-0216's awake
    /// turn fell 648 ms behind and testing by ear gave it cut out, while
    /// every fifth beacon won 7 of R885's 10 trials and awake one, within
    /// 5%. Now the setting stays while the music plays clean; a window
    /// that lagged marks its setting with its worst lag (ms, `worst`) and
    /// moves to the first setting not yet seen to lag, or, when all have,
    /// to the one that lagged least. Returns the setting for the next
    /// window.
    #[must_use]
    pub fn wake_next(now: u8, worst: &mut [u16; WAKES], window_behind_ms: u32) -> u8 {
        let i = usize::from(now).min(WAKES - 1);
        if window_behind_ms < DROP_MS {
            return i as u8;
        }
        worst[i] = worst[i].max(window_behind_ms.min(u32::from(u16::MAX)) as u16);
        let untried = (1..WAKES).map(|k| (i + k) % WAKES).find(|&k| worst[k] == 0);
        let pick =
            untried.unwrap_or_else(|| (0..WAKES).min_by_key(|&k| (worst[k], k)).unwrap_or(0));
        pick as u8
    }

    /// Whether a pass counts against the play (its judge's `full`): the
    /// radio full while the music is behind real time. A full radio with
    /// the music ahead (its lead, up to 200 ms, sent early) is the radio
    /// holding what plays next, not a link short of room (today-0163: 0 ms
    /// behind the whole song, yet "full" 60% of passes, so no play was
    /// ever clean and the level never climbed).
    #[must_use]
    pub const fn tight(full: bool, behind_ms: u32) -> bool {
        full && behind_ms > 0
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// Kit 21 (today-0291): the A50 at 17 for whole clean songs, "room
        /// 490" each time, which is 17's own rate: a radio kept full by
        /// sound sent early, not a link at its limit. Clean plays climb
        /// again on an air with room, and a play that lags still comes down.
        #[test]
        fn a_level_put_down_by_a_bad_spell_climbs_again_on_a_good_air() {
            let clean = Play {
                skipped_ms: 0,
                worst_wait_pct: 0,
            };
            let mut kept = (FLOOR, 0u8);
            for _ in 0..40 {
                let at = start(kept, 2, 53);
                let own = fits(pieces_x10(at), 2, 53);
                let n = learn(kept, at, clean, 2, 53);
                kept = (settle(n.0, clean, Some(own), 2, 53), n.1);
            }
            assert!(kept.0 >= 28, "after 40 clean songs: {}", kept.0);
            let lag = Play {
                skipped_ms: 300,
                worst_wait_pct: 60,
            };
            let n = learn(kept, kept.0, lag, 2, 53);
            assert_eq!(settle(n.0, lag, Some(19), 2, 53), 19);
        }

        #[test]
        fn the_room_is_measured_again_after_a_while_and_not_at_every_song() {
            assert!(measure_due(None, 0));
            assert!(!measure_due(Some(1_000), 200_000));
            assert!(measure_due(Some(1_000), 301_000));
            assert!(!measure_due(Some(u32::MAX - 10), 100), "across the wrap");
        }

        /// An album of two hours, songs of 4 minutes each: the silence at
        /// its first note only, though a measure is due at every other
        /// song; nor when the headset suspends the stream itself between
        /// two, Wi-Fi comes or goes there, or the dial is turned.
        #[test]
        fn songs_one_after_another_never_get_the_silence() {
            let mut s = Starts::NEW;
            assert_eq!(s.begin(Begin::Opened, false, true, 0), Some(true));
            assert!(!s.measured(true, 500));
            s.paused();
            let play = s.begin(Begin::Music, true, true, 600_000);
            assert_eq!(play, Some(true), "Play after ten quiet minutes");
            assert!(s.measured(true, 600_500));
            for song in 1..30u32 {
                let now = 600_000 + song * 240_000;
                for suspended in [false, true] {
                    assert_eq!(s.begin(Begin::Music, suspended, true, now), None, "{song}");
                }
                for busy in [false, true] {
                    let air = s.begin(Begin::Air, false, busy, now);
                    assert_ne!(air, Some(true), "{song}");
                }
            }
            // a pause and Play soon after: the level taken, no silence
            assert!(s.measured(true, 8_000_000));
            s.paused();
            assert_eq!(s.begin(Begin::Music, true, true, 8_060_000), Some(false));
        }

        /// A chime or the volume's tick after an hour's quiet sounds at
        /// once, and the song after it isn't cut into.
        #[test]
        fn a_chime_never_waits_for_the_measure() {
            let mut s = Starts::NEW;
            assert_eq!(s.begin(Begin::Chime, true, false, 3_600_000), Some(false));
            assert_eq!(s.begin(Begin::Music, false, false, 3_601_000), None);
            s.paused();
            let play = s.begin(Begin::Music, true, false, 3_610_000);
            assert_eq!(play, Some(true));
        }

        /// today-0244 beside the controller: 45.9 pieces a second carried
        /// where 17 needs 49.2. The level under the floor stops the cuts;
        /// calm brings the floor back, and no play starts under it.
        #[test]
        fn a_link_that_cuts_at_the_floor_goes_one_under_and_comes_back() {
            assert_eq!(pieces_x10(LAST), 459);
            let mut st = Steer::NEW;
            // 23, a long lag: the floor at once; still cutting 2.5 s on
            assert_eq!(steer_level(23, 23, 2, 53, 400, 1_000, &mut st), FLOOR);
            assert_eq!(steer_level(FLOOR, 23, 2, 53, 500, 2_000, &mut st), FLOOR);
            assert_eq!(steer_level(FLOOR, 23, 2, 53, 600, 3_500, &mut st), LAST);
            // never further
            assert_eq!(steer_level(LAST, 23, 2, 53, 900, 60_000, &mut st), LAST);
            // calm: back up after CLIMB_CLEAN_MS
            let mut b = LAST;
            for ms in (61_000..200_000).step_by(1_000) {
                b = steer_level(b, 23, 2, 53, 0, ms, &mut st);
            }
            assert!(b >= FLOOR, "{b}");
            // a headset whose lowest is over it keeps to its own range
            let mut st = Steer::NEW;
            assert_eq!(steer_level(18, 18, 18, 53, 900, 9_000, &mut st), 18);
            assert_eq!(start((LAST, 0), 2, 53), FLOOR);
        }

        #[test]
        fn a_play_that_fell_behind_unmeasured_keeps_the_floor_not_its_level() {
            let lag = Play {
                skipped_ms: 300,
                worst_wait_pct: 0,
            };
            let clean = Play {
                skipped_ms: 0,
                worst_wait_pct: 0,
            };
            // the game's play at 53, behind, no room measured: the floor
            assert_eq!(settle(51, lag, None, 2, 53), FLOOR);
            // clean and unmeasured: what was learned
            assert_eq!(settle(29, clean, None, 2, 53), 29);
            // measured: the room sets it, never past it after a lag
            assert_eq!(settle(51, lag, Some(19), 2, 53), 19);
            assert_eq!(settle(17, lag, Some(19), 2, 53), 17);
            assert_eq!(settle(17, clean, Some(19), 2, 53), 19);
        }

        #[test]
        fn wifi_wake_stays_while_the_music_plays_clean() {
            let mut worst = [0; WAKES];
            // today-0216's song: clean windows never move it (R885 tried
            // the other two every 2.5 minutes, and awake cut out)
            for _ in 0..20 {
                assert_eq!(wake_next(0, &mut worst, 149), 0);
            }
            assert_eq!(worst, [0, 0, 0]);
        }

        #[test]
        fn wifi_wake_moves_on_a_lag_and_settles_on_the_least_bad() {
            let mut worst = [0; WAKES];
            // every fifth beacon lags (today-0180: 150-980 ms behind)
            assert_eq!(wake_next(0, &mut worst, 980), 1);
            // every beacon plays clean: it stays
            assert_eq!(wake_next(1, &mut worst, 20), 1);
            // then lags: awake, not yet seen to lag
            assert_eq!(wake_next(1, &mut worst, 300), 2);
            // awake lags too (today-0216: 648 ms): the least bad, every beacon
            assert_eq!(wake_next(2, &mut worst, 648), 1);
            assert_eq!(worst, [980, 300, 648]);
            // a setting out of range is read as awake, never a panic
            assert_eq!(wake_next(9, &mut [0; WAKES], 0), 2);
        }

        const CLEAN: Play = Play {
            skipped_ms: 0,
            worst_wait_pct: 5,
        };
        const TIGHT: Play = Play {
            skipped_ms: 0,
            worst_wait_pct: 65,
        };
        const BEHIND: Play = Play {
            skipped_ms: 612,
            worst_wait_pct: 70,
        };

        /// The level for a link's measured room: today-e6f4914a-0001's
        /// A50 freed 58 pieces a second at level 19 (what 19 needs);
        /// R850's Wi-Fi-off runs freed 80-87 with the radio full, where
        /// bta2dp-0035 played clean at 28.
        #[test]
        fn the_level_fits_the_link_s_room() {
            // the staircase: 6 frames a piece from 19 to 20
            assert_eq!(pieces_x10(19), 574, "19 needs 57.4 pieces/s");
            assert_eq!(pieces_x10(20), 574, "20 costs what 19 does");
            assert_eq!(pieces_x10(18), 530);
            assert_eq!(pieces_x10(17), 492);
            // the top of the step the room pays for (today-0179's probe:
            // about 64 a second, 19 chosen where 20 cost the same)
            assert_eq!(fits(640, 2, 53), 20);
            assert_eq!(fits(870, 2, 53), 30);
            assert_eq!(fits(800, 2, 53), 26);
            // a link with no room to spare stays at the floor
            assert_eq!(fits(580, 2, 53), FLOOR);
            assert_eq!(fits(0, 2, 53), FLOOR);
            // never past the headset's highest
            assert_eq!(fits(5_000, 2, 35), 35);
        }

        /// The room is the rate of stretches at the link's limit: a
        /// stretch full a third of its passes or more counts whole (its
        /// frees included, today-0178's undercount); one with room to
        /// spare, or a pause, counts nothing.
        #[test]
        fn the_link_s_room_is_the_rate_where_the_radio_was_full() {
            let mut r = Room::NEW;
            // 4 s at 10 ms passes, 58 pieces a second, full every other
            // pass (a piece freed leaves it not full)
            for k in 0..=400u32 {
                r.pass(k * 10, k % 2 == 0, k * 58 / 100);
            }
            assert!((575..=585).contains(&r.x10()), "58 a second: {}", r.x10());
            assert_eq!(r.measured_ms(), 4_000);
            // 4 s more with room to spare (never full): nothing added
            let was = r;
            for k in 401..=800u32 {
                r.pass(k * 10, false, k * 58 / 100);
            }
            assert_eq!(
                r,
                Room {
                    last: r.last,
                    piece: r.piece,
                    ..was
                }
            );
            // a pause, then a pass 10 s on: the gap isn't counted
            r.rest();
            r.pass(20_000, true, 9_999);
            assert_eq!(r.x10(), was.x10());
        }

        /// R878: half a second of silence measured at the start sets the
        /// level the whole room fits, the same as a play's measure would.
        #[test]
        fn a_silent_start_s_measure_sets_the_level_the_room_fits() {
            for per_s in [41u32, 58, 70, 90, 120] {
                let freed = per_s / 2;
                assert_eq!(
                    probed(freed, 500, 2, 53),
                    fits(freed * 20, 2, 53),
                    "{per_s}"
                );
            }
            assert!(
                probed(60, 500, 2, 53) > probed(29, 500, 2, 53),
                "more room, a higher level"
            );
            assert_eq!(
                probed(5, 0, 2, 53),
                fits(50_000, 2, 53),
                "no time: no division by it"
            );
        }

        #[test]
        fn a_play_is_judged_by_its_worst_piece_and_a_chime_teaches_nothing() {
            let mut j = Judge::default();
            // a chime: 1.5 s, full the whole time, nothing learned
            for ms in (0..1_500).step_by(10) {
                j.pass(ms, true);
            }
            assert_eq!(j.play(), None);
            j.rest();
            // 12 s at 20 ms passes: the second piece full 3 s of 4
            let mut j = Judge::default();
            for ms in (0..12_000u32).step_by(20) {
                j.pass(ms, (5_000..8_000).contains(&ms));
            }
            let p = j.play().unwrap();
            assert_eq!(p.skipped_ms, 0);
            assert!((74..=76).contains(&p.worst_wait_pct), "{p:?}");
            // a stall of the caller's own counts 100 ms, not as full
            let mut j = Judge::default();
            j.pass(0, false);
            j.pass(10_000, false);
            assert_eq!(j.played_ms(), 100);
            // loss is skipped audio
            j.lost(250);
            for ms in (10_000..15_000u32).step_by(10) {
                j.pass(ms, false);
            }
            assert_eq!(j.play().unwrap().skipped_ms, 250);
        }

        #[test]
        fn a_held_level_never_moves_whatever_the_radio_does() {
            let mut st = crate::a2dp::Steer::new(2, 53);
            st.hold(28);
            for ms in (0..20_000u32).step_by(10) {
                for _ in 0..4 {
                    st.sent();
                }
                st.completed(0, ms);
                st.lag(400, ms);
            }
            assert_eq!(st.bitpool(), 28);
            // and clamps into the range
            st.hold(80);
            assert_eq!(st.bitpool(), 53);
        }

        /// R1032: a lag past 80 ms steps down a staircase step, past 150
        /// the floor; calm for 30 s climbs a step back, never past where
        /// the play was held; one change each 10 s down, 30 s up.
        #[test]
        fn mid_play_steps_down_early_and_climbs_back_to_the_held_level() {
            let mut st = Steer::NEW;
            // calm at the held level: nothing
            assert_eq!(steer_level(23, 23, 2, 53, 0, 1_000, &mut st), 23);
            // 90 ms behind: one step down (fewer pieces a second)
            let d = steer_level(23, 23, 2, 53, 90, 2_000, &mut st);
            assert!(d < 23 && pieces_x10(d) < pieces_x10(23), "{d}");
            // again within 10 s: held
            assert_eq!(steer_level(d, 23, 2, 53, 90, 5_000, &mut st), d);
            // calm, but not 30 s since the change: held
            assert_eq!(steer_level(d, 23, 2, 53, 0, 20_000, &mut st), d);
            // calm 30 s and 30 s since the change: back up to 23
            assert_eq!(steer_level(d, 23, 2, 53, 0, 50_000, &mut st), 23);
            // never past the held level
            assert_eq!(steer_level(23, 23, 2, 53, 0, 200_000, &mut st), 23);
            // past 150 ms: the floor at once
            assert_eq!(steer_level(23, 23, 2, 53, 151, 201_000, &mut st), FLOOR);
            // and climbs back one step at a time, once calm 30 s
            assert_eq!(steer_level(FLOOR, 23, 2, 53, 0, 205_000, &mut st), FLOOR);
            let u = steer_level(FLOOR, 23, 2, 53, 0, 240_000, &mut st);
            assert!(
                u > FLOOR && u <= 23 && pieces_x10(u) > pieces_x10(FLOOR),
                "{u}"
            );
        }

        #[test]
        fn the_music_holds_its_level_and_drops_once_to_the_floor() {
            // ahead or a little behind: held, never climbing
            assert_eq!(hold_or_drop(28, 2, 53, 0), 28);
            assert_eq!(hold_or_drop(28, 2, 53, DROP_MS), 28);
            // falling behind: once to the floor, and held there
            assert_eq!(hold_or_drop(28, 2, 53, DROP_MS + 1), FLOOR);
            assert_eq!(hold_or_drop(FLOOR, 2, 53, 900), FLOOR);
            // a headset whose range tops out under the floor
            assert_eq!(hold_or_drop(15, 2, 15, 900), 15);
            // a full radio counts only when the music is behind
            assert!(!tight(true, 0) && tight(true, 1) && !tight(false, 500));
        }

        #[test]
        fn a_new_headset_starts_at_31_inside_its_range() {
            assert_eq!(start((0, 0), 2, 53), 28);
            assert_eq!(start((0, 0), 2, 25), 25);
            assert_eq!(start((40, 1), 2, 53), 40);
            assert_eq!(start((40, 1), 2, 35), 35);
            // a learned level under the floor is lifted to it
            assert_eq!(start((5, 0), 2, 53), FLOOR);
        }

        #[test]
        fn a_play_behind_steps_down_two_and_clears_the_run() {
            assert_eq!(learn((31, 1), 31, BEHIND, 2, 53), (29, 0));
            // a failed step up: back to the clean level, 20 plays owed
            let k = learn((34, TRIAL as u8), 34, BEHIND, 2, 53);
            assert_eq!((k.0, k.1 as i8), (33, 1 - AFTER_FAILED_STEP));
            assert_eq!(learn((20, 0), 20, BEHIND, 2, 53), (18, 0));
            assert_eq!(learn((18, 0), 18, BEHIND, 2, 53), (FLOOR, 0));
        }

        #[test]
        fn two_clean_plays_with_room_climb_one() {
            let k = learn((0, 0), 31, CLEAN, 2, 53);
            assert_eq!(k, (31, 1));
            assert_eq!(learn(k, 31, CLEAN, 2, 53), (32, TRIAL as u8));
            // the trial play clean: the run starts at one
            assert_eq!(learn((32, TRIAL as u8), 32, CLEAN, 2, 53), (32, 1));
            // a clean play at the headset's top holds there
            assert_eq!(learn((53, 1), 53, CLEAN, 2, 53), (53, 2));
            // a tight play keeps what's owed
            assert_eq!(learn((33, (-5i8) as u8), 33, TIGHT, 2, 53).1 as i8, -5);
        }

        #[test]
        fn a_clean_play_without_room_holds_and_clears_the_run() {
            assert_eq!(learn((31, 1), 31, TIGHT, 2, 53), (31, 0));
        }

        /// The A50's measured plays, in order: the level settles where it
        /// plays clean and never swings mid-song.
        #[test]
        fn settles_at_the_highest_steady_level() {
            // a headset that carries 33 clean and falls behind at 35
            let carries = |b: u8| if b <= 33 { CLEAN } else { BEHIND };
            let mut k = (0u8, 0u8);
            let mut seen = [0u8; 80];
            for s in &mut seen {
                let at = start(k, 2, 53);
                *s = at;
                k = learn(k, at, carries(at), 2, 53);
            }
            // two plays a step up from the start to the headset's best
            assert_eq!(
                seen[..13],
                [28, 28, 29, 29, 30, 30, 31, 31, 32, 32, 33, 33, 34]
            );
            // after the one failed step, 33 for the next 20 plays at least
            assert!(seen[13..34].iter().all(|&b| b == 33));
            // at most one play in twenty falls behind
            let behind = seen.iter().filter(|&&b| b > 33).count();
            assert!(behind <= 4, "{behind} plays behind of 80");
        }
    }
}

/// The hopping channels a connection starts with, learned across
/// connections (ADR-0033): a score per channel, so a channel busy once
/// fades back in instead of being banned for good.
///
/// Rule 0. The specification has the master build its map from its own
/// assessment as each connection runs, starting from all 79 channels
/// every time; Android and BlueZ give the controller no history. On the
/// X51v the A50's first half minute was slow from a fresh map
/// (bta2dp-0041: waits 40-76%), and clean from the last connection's map
/// (bta2dp-0035); but that map, given as the host's classification and
/// learned on, could only shrink, 29 to 20 channels over six runs, and
/// the cut-outs grew as it did (bta2dp-0037 to -0040). Ours keeps a score
/// per channel, three quarters of the last plus a quarter of this
/// connection's verdict, and starts each connection on the channels
/// scored good only, never fewer than [`SEED_MIN`] (the specification's
/// floor of 20). bta2dp-0047 started on 40, nine of them padding the
/// scores called poor: the base station took packets half the time until
/// the radio had dropped them (8 s), then not a wait to the end. Only the
/// channels given are judged; one left out has no evidence against it, so
/// its score drifts back toward good and it is offered again about five
/// connections on (the ratchet that padding stopped, stopped without
/// starting the music on known-bad channels).
pub mod channels {
    /// Channels in the band.
    pub const N: usize = 79;
    /// A score at or over this is a good channel.
    pub const GOOD: u8 = 128;
    /// The fewest channels a connection starts with (the specification's
    /// minimum for an adaptive map).
    pub const SEED_MIN: usize = 20;
    /// Where a channel left out drifts to, a quarter of the way each
    /// connection: just over [`GOOD`], so it is offered again.
    const DRIFT_TO: u16 = 160;

    fn bit(map: &[u8; 10], c: usize) -> bool {
        map[c / 8] >> (c % 8) & 1 == 1
    }

    /// Scores from a single map (the earlier file): its channels good
    /// (192), the rest bad but one clean connection short of good (64).
    #[must_use]
    pub fn from_map(map: &[u8; 10]) -> [u8; N] {
        core::array::from_fn(|c| if bit(map, c) { 192 } else { 64 })
    }

    /// This connection's map (`used`) learned into the scores, judging
    /// only the channels it was `given`.
    pub fn learn(scores: &mut [u8; N], given: &[u8; 10], used: &[u8; 10]) {
        for (c, s) in scores.iter_mut().enumerate() {
            let v = u16::from(*s);
            let v = if !bit(given, c) {
                if v < DRIFT_TO {
                    v + (DRIFT_TO - v).div_ceil(4)
                } else {
                    v
                }
            } else {
                v * 3 / 4 + if bit(used, c) { 64 } else { 0 }
            };
            *s = v.min(255) as u8;
        }
    }

    /// The map a connection starts with: every good channel, at least
    /// [`SEED_MIN`] (the best of the rest, lowest first on a tie), bit 79
    /// clear as the specification requires.
    #[must_use]
    pub fn seed(scores: &[u8; N]) -> [u8; 10] {
        let mut map = [0u8; 10];
        let mut n = 0;
        for (c, &s) in scores.iter().enumerate() {
            if s >= GOOD {
                map[c / 8] |= 1 << (c % 8);
                n += 1;
            }
        }
        while n < SEED_MIN {
            let best = (0..N)
                .filter(|&c| !bit(&map, c))
                .max_by_key(|&c| (scores[c], core::cmp::Reverse(c)));
            let Some(c) = best else { break };
            map[c / 8] |= 1 << (c % 8);
            n += 1;
        }
        map
    }

    /// The channels a map holds.
    #[must_use]
    pub fn count(map: &[u8; 10]) -> usize {
        (0..N).filter(|&c| bit(map, c)).count()
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn map_of(chans: core::ops::Range<usize>) -> [u8; 10] {
            let mut m = [0u8; 10];
            for c in chans {
                m[c / 8] |= 1 << (c % 8);
            }
            m
        }

        #[test]
        fn the_good_ones_only_never_under_twenty_and_bit_79_clear() {
            // 31 good: those 31, no padding (bta2dp-0047)
            let s = from_map(&map_of(0..31));
            let m = seed(&s);
            assert_eq!(count(&m), 31);
            assert!((0..31).all(|c| bit(&m, c)));
            // 12 good: padded to 20 with the best of the rest
            let m = seed(&from_map(&map_of(0..12)));
            assert_eq!(count(&m), SEED_MIN);
            assert!((0..12).all(|c| bit(&m, c)));
            assert_eq!(m[9] & 0x80, 0);
        }

        /// The ratchet the A50's runs showed, run again: each connection
        /// learning a map a little smaller than it was given. Ours never
        /// falls under twenty, a channel left out is offered again, and
        /// a channel clean twice is back.
        #[test]
        fn no_ratchet() {
            let mut s = [255u8; N];
            for _ in 0..10 {
                let given = seed(&s);
                assert!(count(&given) >= 40, "{}", count(&given));
                // the radio drops 3 more of what it was given
                let mut got = given;
                let mut dropped = 0;
                for c in 0..N {
                    if dropped < 3 && bit(&got, c) {
                        got[c / 8] &= !(1 << (c % 8));
                        dropped += 1;
                    }
                }
                learn(&mut s, &given, &got);
            }
            // left out: the worst score (20, always busy) offered again in
            // five connections, a mildly poor one (108) in two
            for (from, want) in [(20u8, 5), (108, 2)] {
                let mut s = [192u8; N];
                s[0] = from;
                let mut back = 0;
                while !bit(&seed(&s), 0) {
                    let given = seed(&s);
                    learn(&mut s, &given, &given);
                    back += 1;
                }
                assert_eq!(back, want, "from {from}");
            }
            // a busy channel clean in two later connections is good again
            let mut s = from_map(&map_of(10..79));
            assert!(s[0] < GOOD);
            learn(&mut s, &map_of(0..79), &map_of(0..79));
            learn(&mut s, &map_of(0..79), &map_of(0..79));
            assert!(s[0] >= GOOD);
        }

        #[test]
        fn all_good_gives_every_channel() {
            assert_eq!(count(&seed(&[255; N])), N);
        }
    }
}

/// Whether a headset whose session ended for `why` (the OS's words) is
/// called again later, as one that didn't answer always was. Kit os-0043:
/// the A50 closed its stream 1 s after Wi-Fi joined and nothing called it
/// back; the song went to the speaker and the user forgot and paired it
/// again three minutes later. Android's PhonePolicy calls a headset back
/// only as Bluetooth turns on; ours also after the headset's own ending,
/// never after the user's ("closed by the OS": Disconnect or Forget) or a
/// stream it can't play.
#[must_use]
pub fn call_again(why: &str) -> bool {
    why.starts_with("it didn't answer")
        || why == "the headset closed the stream"
        || why == "its link went"
}

#[cfg(test)]
mod call_again_tests {
    use super::call_again;

    #[test]
    fn a_headset_that_ended_its_own_session_is_called_again_but_not_one_let_go() {
        assert!(call_again("it didn't answer (off, or out of range)"));
        assert!(call_again("the headset closed the stream"));
        assert!(call_again("its link went"));
        assert!(!call_again("closed by the OS"));
        assert!(!call_again("the stream wasn't agreed"));
        assert!(!call_again("let go"));
    }
}
