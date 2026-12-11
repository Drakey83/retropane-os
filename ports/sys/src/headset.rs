//! A game's sound to a Bluetooth headset (roadmap M7b): the OS hands its
//! running stream over (`rp_bt::handover`), and the game's own mixer
//! plays into it.
//!
//! Rule 0. Windows Mobile hands the mix to Bluetooth's stack, which runs
//! beside the game at normal priority (the owner's A50 was choppy under a
//! heavy game: its threads starved, 2026-12-10). Ours keeps no stack
//! under the game: the mixer drives a software engine
//! (`rp_audio::radio::SoftRing`) that reads its ring at the headset's
//! pace exactly as the codec's DMA engine would, so the rewrite ahead,
//! the limiter and the stops are unchanged; what it reads is encoded
//! (`rp_bt::a2dp::Stream`) and sent in the radio's pieces only while the
//! radio has a buffer free (`rp_bt::handover::Media`); the radio's events
//! are read for their freed buffers, and anything else the headset says
//! stops the music until the OS is back. A few hundred bytes of state
//! and no thread of its own: it runs in every port-layer call's pump.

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
}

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
        back: fn(&[u8]) -> bool,
    ) -> Option<Self> {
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

    /// The radio read, and what the engine passed by `now_ms` encoded and
    /// sent.
    fn feed(&mut self, now_ms: u32) {
        while let Some(n) = self.line.packet(&mut self.out) {
            self.media.heard(&self.out[..n.min(PACKET)]);
        }
        let (ring, dma) = self.sound.ring_and_dma();
        if dma.piece() == 0 {
            // not started: the clock starts with it
            self.clocked = false;
            self.judge.rest();
            return;
        }
        if !self.clocked {
            dma.clock_from(now_ms);
            self.clocked = true;
        }
        let (media, line, out, stream) = (
            &mut self.media,
            &mut self.line,
            &mut self.out,
            &mut *self.stream,
        );
        // the play judged: the radio full while music was due, and what a
        // full radio dropped (its share of the frames fed)
        let full = media.room() == 0;
        let (mut packets, mut dropped) = (0u32, 0u32);
        let fed = dma.feed(ring, now_ms, &mut |pcm| {
            if media.stop().is_none() {
                stream.push(pcm, &mut |p| {
                    packets += 1;
                    if !media.send(p, out, &mut |b| line.send(b)) {
                        dropped += 1;
                    }
                });
            }
        });
        self.frames += fed;
        if self.media.stop().is_none() {
            self.judge.pass(now_ms, full);
            if dropped > 0 {
                let lost = fed * u64::from(dropped) / u64::from(packets) * 1000 / 44_100;
                self.judge.lost(u32::try_from(lost).unwrap_or(u32::MAX));
            }
        }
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
            "sound: to the headset: {} frames encoded, {} packets sent, {} dropped for a full radio, {} buffers freed, stopped: {:?}",
            self.frames,
            m.sent,
            m.dropped,
            m.freed,
            m.stop()
        );
        self.line.note(out);
    }
}

#[cfg(test)]
mod tests;
