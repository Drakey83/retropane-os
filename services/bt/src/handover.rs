//! A headset's stream handed from the OS to Game Mode's game and back
//! (roadmap M7b, docs/hw/bluetooth.md "Sound from the OS, games
//! included").
//!
//! Rule 0. Windows Mobile keeps Bluetooth's stack running under a game
//! at normal priority, and the owner's A50 was choppy under a heavy one
//! (its threads starved, 2026-12-10); Android keeps the stack's process
//! running beside the game. Game Mode freezes the OS, so neither is open
//! to us, and both would leave a game sharing the processor with a whole
//! stack. Ours hands the game only what a running stream needs: the
//! link's handle, the media channel, SBC's settings, RTP's numbers, the
//! radio's free buffers ([`Handed`], 40 bytes, checked both ways). The
//! game's runner then keeps the stream with a pump of a few hundred bytes
//! ([`Media`]): its mixer's own ring read at the headset's pace
//! (`rp_audio::radio::SoftRing`), encoded, cut into the radio's pieces
//! and sent only when the radio has a buffer free; the radio's events
//! read for their freed buffers. Anything else the headset says (a
//! suspend, a close, the link gone) stops the music at once and waits
//! for the OS's return, which reads [`Media::stop`] in the record handed
//! back.

use crate::acl;
use crate::avdtp::Sbc;

/// The record's bytes.
pub const LEN: usize = 40;
/// Its first two bytes: "BH" and the version.
const MAGIC: [u8; 3] = [b'B', b'H', 1];

/// H4's packet types and the events read.
const H4_EVENT: u8 = 0x04;
const H4_ACL: u8 = 0x02;
const EV_DISCONNECTION: u8 = 0x05;
const EV_COMPLETED: u8 = 0x13;

/// Why the game's pump stopped the music.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// The headset said something on the signalling channel (a suspend,
    /// a close): the OS answers it on its return.
    Asked,
    /// The link went (Disconnection Complete).
    Gone,
    /// The radio refused bytes or the line failed.
    Line,
}

impl Stop {
    const fn code(self) -> u8 {
        match self {
            Self::Asked => 1,
            Self::Gone => 2,
            Self::Line => 3,
        }
    }
    const fn from(b: u8) -> Option<Option<Self>> {
        match b {
            0 => Some(None),
            1 => Some(Some(Self::Asked)),
            2 => Some(Some(Self::Gone)),
            3 => Some(Some(Self::Line)),
            _ => None,
        }
    }
}

/// A running stream as the OS hands it to a game (and the game back).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Handed {
    /// The ACL link's handle.
    pub handle: u16,
    /// The media channel: the headset's end (where packets go) and ours.
    pub media: (u16, u16),
    /// The signalling channel's our end (anything on it stops the pump).
    pub sig: u16,
    /// The media channel's MTU.
    pub mtu: u16,
    /// The radio's ACL piece (bytes).
    pub acl_max: u16,
    /// The radio's free ACL buffers now.
    pub credits: u16,
    /// The buffers kept back for the signalling (never used by media).
    pub reserve: u16,
    /// SBC as agreed.
    pub sbc: Sbc,
    /// The bitpool playing now.
    pub bitpool: u8,
    /// SCMS-T's header agreed.
    pub scms_t: bool,
    /// RTP's stream identifier.
    pub ssrc: u32,
    /// RTP's next sequence number.
    pub seq: u16,
    /// RTP's next timestamp.
    pub stamp: u32,
    /// Why the game's pump stopped (in the record handed back).
    pub stop: Option<Stop>,
    /// How the game's music played (in the record handed back, M6c): the
    /// OS learns the headset's level from it as from its own plays.
    pub play: Option<crate::a2dp::level::Play>,
}

impl Handed {
    /// The record's bytes.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; LEN] {
        let mut b = [0u8; LEN];
        b[..3].copy_from_slice(&MAGIC);
        let mut put = |at: usize, v: &[u8]| b[at..at + v.len()].copy_from_slice(v);
        put(3, &self.handle.to_le_bytes());
        put(5, &self.media.0.to_le_bytes());
        put(7, &self.media.1.to_le_bytes());
        put(9, &self.sig.to_le_bytes());
        put(11, &self.mtu.to_le_bytes());
        put(13, &self.acl_max.to_le_bytes());
        put(15, &self.credits.to_le_bytes());
        put(17, &self.reserve.to_le_bytes());
        put(
            19,
            &[
                self.sbc.freq_mode,
                self.sbc.blocks_bands,
                self.sbc.min,
                self.sbc.max,
                self.bitpool,
                u8::from(self.scms_t),
            ],
        );
        put(25, &self.ssrc.to_le_bytes());
        put(29, &self.seq.to_le_bytes());
        put(31, &self.stamp.to_le_bytes());
        put(35, &[self.stop.map_or(0, Stop::code)]);
        if let Some(p) = self.play {
            let ms = u16::try_from(p.skipped_ms).unwrap_or(u16::MAX);
            put(36, &ms.to_le_bytes());
            put(
                38,
                &[u8::try_from(p.worst_wait_pct.min(100)).unwrap_or(100), 1],
            );
        }
        b
    }

    /// A record read back; `None` for any byte out of place (another
    /// version, a handle past HCI's 12 bits, no MTU or radio piece, a
    /// bitpool outside its range, a flag or reason unknown, the spare
    /// bytes not zero): a game never starts a stream from a guess.
    #[must_use]
    pub fn from_bytes(b: &[u8]) -> Option<Self> {
        let b: &[u8; LEN] = b.try_into().ok()?;
        if b[..3] != MAGIC {
            return None;
        }
        // the game's play: flagged, its share a percentage; none: zeros
        let play = match b[39] {
            0 if b[36..39] == [0; 3] => None,
            1 if b[38] <= 100 => Some(crate::a2dp::level::Play {
                skipped_ms: u32::from(u16::from_le_bytes([b[36], b[37]])),
                worst_wait_pct: u32::from(b[38]),
            }),
            _ => return None,
        };
        let u16_at = |at: usize| u16::from_le_bytes([b[at], b[at + 1]]);
        let u32_at = |at: usize| u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
        let h = Self {
            handle: u16_at(3),
            media: (u16_at(5), u16_at(7)),
            sig: u16_at(9),
            mtu: u16_at(11),
            acl_max: u16_at(13),
            credits: u16_at(15),
            reserve: u16_at(17),
            sbc: Sbc {
                freq_mode: b[19],
                blocks_bands: b[20],
                min: b[21],
                max: b[22],
            },
            bitpool: b[23],
            scms_t: match b[24] {
                0 => false,
                1 => true,
                _ => return None,
            },
            ssrc: u32_at(25),
            seq: u16_at(29),
            stamp: u32_at(31),
            stop: Stop::from(b[35])?,
            play,
        };
        let sound = h.handle <= 0x0EFF
            && h.mtu > 0
            && h.acl_max > 0
            && h.sbc.min <= h.bitpool
            && h.bitpool <= h.sbc.max
            && h.media.0 >= 0x40
            && h.media.1 >= 0x40
            && h.sig >= 0x40;
        sound.then_some(h)
    }
}

/// The game's side of the stream: sends cut to the radio's pieces while
/// it has buffers, its events read. No I/O: the runner gives the bytes.
#[derive(Clone, Copy, Debug)]
pub struct Media {
    h: Handed,
    /// Media packets sent.
    pub sent: u32,
    /// Media packets dropped for want of a radio buffer.
    pub dropped: u32,
    /// Buffers the radio freed while the game ran.
    pub freed: u32,
    /// Media packets the line took none of (the radio's wake unanswered):
    /// dropped, the stream going on (R949).
    pub unsent: u32,
    /// Such packets in a row; [`UNSENT_MAX`] of them stop the stream.
    streak: u16,
}

/// Packets in a row the line takes none of before the stream stops for
/// the line (about 2 s of sound): R949, today-0201's second game lost its
/// headset's sound for the whole game to one unanswered wake.
pub const UNSENT_MAX: u16 = 150;

impl Media {
    /// The pump for a handed stream.
    #[must_use]
    pub const fn new(h: Handed) -> Self {
        Self {
            h,
            sent: 0,
            dropped: 0,
            freed: 0,
            unsent: 0,
            streak: 0,
        }
    }

    /// The stream as it stands (with `rtp`, the encoder's numbers), for
    /// the OS on its return.
    #[must_use]
    pub const fn hand_back(&self, (seq, stamp): (u16, u32), bitpool: u8) -> Handed {
        let mut h = self.h;
        h.seq = seq;
        h.stamp = stamp;
        h.bitpool = bitpool;
        h
    }

    /// The pump's own record of the play (the caller's [`Judge`](crate::a2dp::level::Judge)).
    pub const fn played(&mut self, play: Option<crate::a2dp::level::Play>) {
        self.h.play = play;
    }

    /// Why it stopped, if it has.
    #[must_use]
    pub const fn stop(&self) -> Option<Stop> {
        self.h.stop
    }

    /// The radio's free buffers for media now.
    #[must_use]
    pub const fn room(&self) -> u16 {
        self.h.credits.saturating_sub(self.h.reserve)
    }

    /// The line failed: the music stops.
    pub const fn line_failed(&mut self) {
        if self.h.stop.is_none() {
            self.h.stop = Some(Stop::Line);
        }
    }

    /// A packet the radio sent (H4, its type first): freed buffers
    /// counted, the link's end or anything on the signalling channel
    /// stopping the music. Anything else (another link's traffic, an
    /// event of no concern) is let go.
    pub fn heard(&mut self, p: &[u8]) {
        match p {
            [H4_EVENT, EV_COMPLETED, _, count, rest @ ..] => {
                for i in 0..usize::from(*count) {
                    let Some(e) = rest.get(4 * i..4 * i + 4) else {
                        break;
                    };
                    if u16::from_le_bytes([e[0], e[1]]) & 0x0FFF == self.h.handle {
                        let n = u16::from_le_bytes([e[2], e[3]]);
                        self.h.credits = self.h.credits.saturating_add(n);
                        self.freed = self.freed.saturating_add(u32::from(n));
                    }
                }
            }
            [H4_EVENT, EV_DISCONNECTION, _, 0, lo, hi, ..]
                if u16::from_le_bytes([*lo, *hi]) & 0x0FFF == self.h.handle =>
            {
                self.h.stop = Some(Stop::Gone);
            }
            // the first piece of a frame on our handle to our signalling
            // channel (handle and flags, length, L2CAP's length, its CID)
            [H4_ACL, h0, h1, _, _, _, _, c0, c1, ..]
                if u16::from_le_bytes([*h0, *h1]) & 0x0FFF == self.h.handle
                    && (h1 >> 4) & 3 != 1
                    && u16::from_le_bytes([*c0, *c1]) == self.h.sig
                    && self.h.stop.is_none() =>
            {
                self.h.stop = Some(Stop::Asked);
            }
            _ => {}
        }
    }

    /// The radio's pieces a media packet of `len` bytes is sent in.
    #[must_use]
    pub fn pieces(&self, len: usize) -> usize {
        acl::pieces(len, usize::from(self.h.acl_max))
    }

    /// Whether a media packet of `len` bytes would go now: the music not
    /// stopped and a radio buffer for each of its pieces ([`Self::send`]
    /// without the drop, for a caller that holds what can't go yet).
    #[must_use]
    pub fn fits(&self, len: usize) -> bool {
        let pieces = acl::pieces(len, usize::from(self.h.acl_max));
        self.h.stop.is_none() && pieces > 0 && pieces <= usize::from(self.room())
    }

    /// One media packet (RTP and SBC, the stream's) sent in the radio's
    /// pieces through `emit` (each an H4 packet, built in `out`), only if
    /// the radio has a buffer for every piece; else dropped and counted,
    /// as the OS's loop does: a game never waits on the radio. False when
    /// dropped or stopped.
    pub fn send(
        &mut self,
        payload: &[u8],
        out: &mut [u8],
        emit: &mut dyn FnMut(&[u8]) -> bool,
    ) -> bool {
        if self.h.stop.is_some() {
            return false;
        }
        let acl_max = usize::from(self.h.acl_max);
        let pieces = acl::pieces(payload.len(), acl_max);
        if pieces == 0
            || pieces > usize::from(self.room())
            || acl::piece(self.h.handle, self.h.media.0, payload, acl_max, 0, out).is_none()
        {
            self.dropped = self.dropped.saturating_add(1);
            return false;
        }
        let mut k = 0;
        while let Some(n) = acl::piece(self.h.handle, self.h.media.0, payload, acl_max, k, out) {
            if !emit(&out[..n]) {
                // nothing of it sent (the radio's wake unanswered): this
                // packet dropped, the next tried; a packet half sent, or
                // the line refusing ~2 s on end, stops the stream
                if k == 0 {
                    self.unsent = self.unsent.saturating_add(1);
                    self.streak += 1;
                    if self.streak < UNSENT_MAX {
                        return false;
                    }
                }
                self.line_failed();
                return false;
            }
            self.h.credits -= 1;
            k += 1;
        }
        self.sent = self.sent.saturating_add(1);
        self.streak = 0;
        true
    }
}

#[cfg(test)]
mod tests;
