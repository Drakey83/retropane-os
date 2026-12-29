//! A Bluetooth headset's output (ADR-0032 S6, "another `Output`"): the
//! mixer's own ring read by software at the headset's pace instead of by
//! the DMA engine at the codec's.
//!
//! Rule 0. Windows Mobile's Bluetooth stack (and BlueZ's, through
//! PulseAudio) takes the mix as a second stream: a copy of the sound
//! handed over once written, so nothing written can change after, and a
//! sound starting now waits behind everything already queued for the
//! radio. Ours gives the mixer the same engine it already drives
//! ([`DmaRing`]), one that reads the ring as time passes: the rewrite
//! ahead (a click or a notification mixed in within a few milliseconds,
//! ADR-0032 R3), the snapshots, the limiter and the end-of-sound stop all
//! work unchanged, and only what is due leaves for the radio. The pace is
//! exact 44.1 kHz from the millisecond clock (the remainder kept, no drift
//! over hours); the SBC encoder's bitpool rides the radio's queue (rp-bt
//! `a2dp::Steer`) for the headset's own clock.

use rp_hal_api::{DmaRing, Port, RingEnd};

/// Bytes per piece, as the PXA's ring is cut (4 KiB: 1024 frames).
pub const PIECE: usize = 4096;

/// The software engine: where it reads, and where the sound ends.
#[derive(Clone, Copy, Debug, Default)]
pub struct SoftRing {
    /// The ring's length (bytes), while started.
    len: usize,
    /// Frames read since start.
    played: u64,
    started: bool,
    moving: bool,
    /// The piece the sound ends in.
    end: Option<u64>,
    /// When it started (ms) and the frames due since.
    start_ms: u32,
    due: u64,
}

impl SoftRing {
    /// Not started.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            len: 0,
            played: 0,
            started: false,
            moving: false,
            end: None,
            start_ms: 0,
            due: 0,
        }
    }

    const fn frames(&self) -> u64 {
        (self.len / 4) as u64
    }

    const fn piece_frames() -> u64 {
        (PIECE / 4) as u64
    }

    /// Starts the clock at `now_ms` (the first [`SoftRing::pull`] after
    /// the mixer started this engine takes what is due from here).
    pub const fn clock_from(&mut self, now_ms: u32) {
        self.start_ms = now_ms;
        self.due = 0;
    }

    /// The frames due by `now_ms` at 44.1 kHz, not yet read.
    #[must_use]
    pub fn owed(&self, now_ms: u32) -> u64 {
        let ms = u64::from(now_ms.wrapping_sub(self.start_ms));
        (ms * 441 / 10).saturating_sub(self.due)
    }

    /// `frames` due and never to be read: the headset has played them as
    /// silence already. Where the engine reads stays put, so the sound goes
    /// on from where it stopped.
    pub const fn forgive(&mut self, frames: u64) {
        self.due += frames;
    }

    /// Reads what is due by `now_ms` (at most `out.len() / 2` frames) into
    /// `out` as interleaved stereo; silence where the sound has ended.
    /// Returns the frames given (0 when not started). It reads behind the
    /// mixer's lead (written at every wake ahead of where it reads, as
    /// for the DMA engine), so it may run before or after the mixer's tick.
    pub fn pull(&mut self, ring: &[u8], now_ms: u32, out: &mut [i16]) -> usize {
        if !self.started || ring.len() != self.len {
            return 0;
        }
        let n = (self.owed(now_ms) as usize).min(out.len() / 2);
        let pf = Self::piece_frames();
        let pieces = self.frames() / pf;
        for f in out[..2 * n].as_chunks_mut::<2>().0 {
            if !self.moving {
                *f = [0, 0];
                continue;
            }
            let at = (self.played % self.frames()) as usize * 4;
            let b = &ring[at..at + 4];
            *f = [
                i16::from_le_bytes([b[0], b[1]]),
                i16::from_le_bytes([b[2], b[3]]),
            ];
            self.played += 1;
            if self.played.is_multiple_of(pf)
                && self.end == Some((self.played / pf + pieces - 1) % pieces)
            {
                self.moving = false;
            }
        }
        self.due += n as u64;
        n
    }
}

/// Frames [`SoftRing::feed`] hands over at a time (one SBC frame's worth
/// at 8 subbands and 16 blocks; 512 bytes of stack).
pub const FEED: usize = 128;

impl SoftRing {
    /// Everything due by `now_ms`, read and handed to `sink` in blocks of
    /// at most [`FEED`] frames (interleaved stereo), so a late wake
    /// catches up without a buffer sized for the longest gap. The device's
    /// audio loop gives `rp_bt::a2dp::Stream::push` as the sink (R640).
    /// Returns the frames handed over.
    pub fn feed(&mut self, ring: &[u8], now_ms: u32, sink: &mut dyn FnMut(&[i16])) -> u64 {
        self.feed_most(ring, now_ms, u64::MAX, sink)
    }

    /// [`SoftRing::feed`], `most` frames of it at most (what the mixer has
    /// really mixed: `Mixer::sound_ahead`).
    pub fn feed_most(
        &mut self,
        ring: &[u8],
        now_ms: u32,
        most: u64,
        sink: &mut dyn FnMut(&[i16]),
    ) -> u64 {
        let mut block = [0i16; 2 * FEED];
        let mut total = 0;
        loop {
            let want = (most - total).min(FEED as u64) as usize;
            let n = self.pull(ring, now_ms, &mut block[..2 * want]);
            if n == 0 {
                return total;
            }
            sink(&block[..2 * n]);
            total += n as u64;
        }
    }
}

impl DmaRing for SoftRing {
    fn start(&mut self, _port: Port, ring: &[u8]) -> bool {
        if ring.is_empty() || !ring.len().is_multiple_of(PIECE) {
            return false;
        }
        self.len = ring.len();
        self.played = 0;
        self.started = true;
        self.moving = true;
        self.end = None;
        true
    }

    fn position(&mut self) -> Option<usize> {
        self.started
            .then(|| (self.played % self.frames()) as usize * 4)
    }

    fn filled(&mut self, _part: &[u8]) {}

    fn stop(&mut self) {
        self.started = false;
        self.moving = false;
    }

    fn piece(&self) -> usize {
        if self.started { PIECE } else { 0 }
    }

    fn stopped(&mut self) -> bool {
        self.started && !self.moving
    }

    fn end_at(&mut self, at: usize) -> RingEnd {
        if !self.started || at >= self.len {
            return RingEnd::Failed;
        }
        let pf = Self::piece_frames();
        let pieces = self.frames() / pf;
        let k = at as u64 / 4 / pf;
        self.end = Some(k);
        if self.moving {
            // Read by software, all at once: the end is seen as the piece
            // finishes, so there is no race to lose.
            return RingEnd::Running;
        }
        if self.played / pf % pieces == (k + 1) % pieces {
            return RingEnd::Stopped;
        }
        self.moving = true;
        RingEnd::Restarted
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::{PIECE, SoftRing};
    use rp_drv_pxa_i2s::TX_PORT as PORT;
    use rp_hal_api::{DmaRing, RingEnd};
    use std::vec;

    #[test]
    fn the_pace_is_exact_over_an_hour() {
        let mut r = SoftRing::new();
        r.clock_from(5);
        assert_eq!(r.owed(5 + 3_600_000), 158_760_000);
        // taken in odd pieces, nothing gained or lost
        let ring = [0u8; 4 * PIECE];
        assert!(r.start(PORT, &ring));
        let mut out = [0i16; 2 * 300];
        let mut got = 0;
        for ms in (5..=5 + 10_000).step_by(3) {
            got += r.pull(&ring, ms, &mut out);
        }
        assert_eq!(
            got as u64 + r.owed(5 + 10_000 - 1),
            10_000 / 3 * 3 * 441 / 10
        );
    }

    #[test]
    fn feed_hands_over_what_pull_would_in_blocks_at_any_wake() {
        let mut ring = [0u8; 4 * PIECE];
        for (i, f) in ring.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            *f = [i as u8, (i >> 8) as u8, !(i as u8), 0];
        }
        let (mut a, mut b) = (SoftRing::new(), SoftRing::new());
        for r in [&mut a, &mut b] {
            r.clock_from(100);
            assert!(r.start(PORT, &ring));
        }
        // a: woken unevenly (a 250 ms stall among them); b: one big pull
        let mut fed = vec::Vec::new();
        let mut biggest = 0;
        for ms in [101, 104, 105, 130, 380, 381, 399, 1_100] {
            a.feed(&ring, ms, &mut |pcm| {
                biggest = biggest.max(pcm.len() / 2);
                fed.extend_from_slice(pcm);
            });
        }
        let mut all = vec![0i16; 2 * 44_100];
        let n = b.pull(&ring, 1_100, &mut all);
        assert_eq!(n, 44_100);
        assert_eq!(fed.len(), 2 * n);
        assert_eq!(fed, all[..2 * n]);
        assert_eq!(biggest, super::FEED);
        // nothing more due, nothing handed over; nothing before start
        assert_eq!(a.feed(&ring, 1_100, &mut |_| panic!("nothing due")), 0);
        let mut c = SoftRing::new();
        assert_eq!(c.feed(&ring, 5_000, &mut |_| panic!("not started")), 0);
    }

    #[test]
    fn it_stops_after_the_end_piece_and_starts_where_it_stopped() {
        let mut ring = [0u8; 4 * PIECE];
        for (i, f) in ring.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            *f = [(i % 251) as u8 + 1, 0, 1, 0];
        }
        let mut r = SoftRing::new();
        r.clock_from(0);
        assert!(r.start(PORT, &ring));
        assert_eq!(r.piece(), PIECE);
        // the sound ends in piece 1: it plays pieces 0 and 1, then silence
        assert_eq!(r.end_at(PIECE + 8), RingEnd::Running);
        let mut out = vec![0i16; 2 * 4096];
        let n = r.pull(&ring, 1_000, &mut out);
        assert_eq!(n, 4096);
        let pf = PIECE / 4;
        assert!(out[..2 * 2 * pf].chunks(2).all(|f| f[1] == 1));
        assert!(out[2 * 2 * pf..].iter().all(|&s| s == 0));
        assert!(r.stopped());
        assert_eq!(r.position(), Some(2 * PIECE));
        // an end at the piece it stopped after: still stopped
        assert_eq!(r.end_at(PIECE), RingEnd::Stopped);
        // further on: it starts again where it stopped
        assert_eq!(r.end_at(3 * PIECE), RingEnd::Restarted);
        let n = r.pull(&ring, 1_020, &mut out);
        assert!(n > 0 && out[1] == 1 && out[0] == ((2 * pf) % 251) as i16 + 1);
        // nothing outside the ring, nothing when stopped
        assert_eq!(r.end_at(4 * PIECE), RingEnd::Failed);
        r.stop();
        assert_eq!(r.pull(&ring, 2_000, &mut out), 0);
        assert!(!r.start(PORT, &ring[..100]), "a ring not in whole pieces");
    }
}
