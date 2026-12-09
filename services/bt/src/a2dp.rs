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
        }
    }

    /// Frames of `frame_len` bytes one packet takes (1 to 15, SBC's
    /// header's limit).
    #[must_use]
    pub fn frames_per_packet(&self, frame_len: usize) -> usize {
        (self.mtu.saturating_sub(HEADER) / frame_len.max(1)).clamp(1, 15)
    }

    /// One packet into `out` from `frames` (whole SBC frames back to back,
    /// `n` of them, `samples` PCM samples a channel each): its length, or
    /// `None` if it doesn't fit `out` or the MTU, or `n` is 0 or past 15.
    pub fn pack(&mut self, frames: &[u8], n: usize, samples: u32, out: &mut [u8]) -> Option<usize> {
        let len = HEADER + frames.len();
        if n == 0 || n > 15 || len > out.len() || len > self.mtu {
            return None;
        }
        out[0] = 0x80;
        out[1] = PAYLOAD_TYPE;
        out[2..4].copy_from_slice(&self.seq.to_be_bytes());
        out[4..8].copy_from_slice(&self.stamp.to_be_bytes());
        out[8..12].copy_from_slice(&self.ssrc.to_be_bytes());
        out[12] = n as u8;
        out[HEADER..len].copy_from_slice(frames);
        self.seq = self.seq.wrapping_add(1);
        self.stamp = self.stamp.wrapping_add(samples * n as u32);
        Some(len)
    }
}

/// Packets queued at the radio past which the bitpool steps down.
pub const BACKLOG: u16 = 2;
/// A clear queue this long (ms) climbs one step.
pub const CLIMB_MS: u32 = 1000;
/// One step of the bitpool.
pub const STEP: u8 = 4;

/// The bitpool, steered by the radio's queue.
#[derive(Clone, Copy, Debug)]
pub struct Steer {
    min: u8,
    max: u8,
    now: u8,
    /// Packets handed to the radio and not yet reported sent.
    queued: u16,
    /// Since when the queue has been clear (ms), if it is.
    clear_since: Option<u32>,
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
        }
    }

    /// The bitpool for the next frame.
    #[must_use]
    pub const fn bitpool(&self) -> u8 {
        self.now
    }

    /// A packet handed to the radio: each one that finds the queue past
    /// [`BACKLOG`] steps the bitpool down.
    pub fn sent(&mut self) {
        self.queued = self.queued.saturating_add(1);
        self.clear_since = None;
        if self.queued > BACKLOG {
            self.now = self.now.saturating_sub(STEP).max(self.min);
        }
    }

    /// Packets at the radio now.
    #[must_use]
    pub const fn queued(&self) -> u16 {
        self.queued
    }

    /// The radio reported `n` packets sent (HCI's Number Of Completed
    /// Packets for this link) at `ms`.
    pub fn completed(&mut self, n: u16, ms: u32) {
        self.queued = self.queued.saturating_sub(n);
        if self.queued == 0 {
            match self.clear_since {
                None => self.clear_since = Some(ms),
                Some(t) if ms.wrapping_sub(t) >= CLIMB_MS => {
                    self.now = self.now.saturating_add(STEP).min(self.max);
                    self.clear_since = Some(ms);
                }
                Some(_) => {}
            }
        } else {
            self.clear_since = None;
        }
    }
}
