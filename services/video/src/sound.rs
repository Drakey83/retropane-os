//! A film's sound packets as samples, for the audio service's mixer.
//!
//! One frame a call, so the longest piece of work between two pictures is
//! one frame's (26 ms of sound), whatever the file's packets hold: an AVI
//! may cut its MP3 anywhere.
//!
//! **No time is ever lost.** The sound is the film's clock, so a frame
//! that can't be decoded (the first after a seek leans on the ones before
//! it; a damaged one) gives its own length of silence.

use rp_aac::ARENA;

use crate::clip::{Clip, Coding};

/// The most samples a channel one [`Voice::next`] makes.
pub const MOST: usize = 2048;
/// Bytes of a cut MP3 frame kept until the rest comes: two of the
/// longest, so the header after a frame is seen too.
const CARRY: usize = 2 * 1441;

/// What the decoders are lent, whichever a film needs.
pub struct Room<'a> {
    /// MP3's.
    pub mp3: &'a mut rp_mp3::Decoder,
    /// AAC's.
    pub aac: &'a mut rp_aac::Decoder,
    /// AAC's working words ([`rp_aac::ARENA`]).
    pub arena: &'a mut [i32],
    /// This module's own.
    pub work: &'a mut Work,
}

/// A cut frame's bytes and a frame's samples: 7.5 KB, lent like the rest.
pub struct Work {
    pcm: [[i16; 1152]; 2],
    carry: [u8; CARRY],
}

impl Work {
    /// Empty.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            pcm: [[0; 1152]; 2],
            carry: [0; CARRY],
        }
    }
}

impl Default for Work {
    fn default() -> Self {
        Self::new()
    }
}

/// The film's sound decoder.
pub struct Voice<'a> {
    room: Room<'a>,
    coding: Coding,
    rate: u32,
    channels: usize,
    held: usize,
}

impl<'a> Voice<'a> {
    /// For `clip`'s sound; None if it has none this can decode.
    #[must_use]
    pub fn new(clip: &Clip<'_>, room: Room<'a>) -> Option<Self> {
        let (mut rate, mut channels) = (clip.rate, usize::from(clip.channels));
        match clip.sound {
            Coding::Mp3 => room.mp3.reset(),
            Coding::Aac => {
                if room.arena.len() < ARENA {
                    return None;
                }
                let config = rp_aac::config(clip.sound_setup())?;
                room.aac.start(config);
                (rate, channels) = (config.out_rate(), usize::from(config.channels));
            }
            Coding::Wave {
                tag: 1, bits: 16, ..
            } => {}
            _ => return None,
        }
        if rate == 0 || !(1..=2).contains(&channels) {
            return None;
        }
        Some(Self {
            room,
            coding: clip.sound,
            rate,
            channels,
            held: 0,
        })
    }

    /// Samples a second.
    #[must_use]
    pub const fn rate(&self) -> u32 {
        self.rate
    }

    /// Channels of [`Self::samples`]: 1 or 2.
    #[must_use]
    pub const fn channels(&self) -> usize {
        self.channels
    }

    /// The film jumped: nothing before it is leaned on.
    pub fn reset(&mut self) {
        self.held = 0;
        match self.coding {
            Coding::Mp3 => self.room.mp3.reset(),
            Coding::Aac => self.room.aac.reset(),
            _ => {}
        }
    }

    /// The next samples out of `packet`, read from `at` on (0 for a new
    /// packet): how many a channel, None once the packet is used up.
    pub fn next(&mut self, packet: &[u8], at: &mut usize) -> Option<usize> {
        match self.coding {
            Coding::Mp3 => self.mp3(packet, at),
            Coding::Aac => {
                if *at != 0 {
                    return None;
                }
                *at = packet.len().max(1);
                // A broken frame leaves silence by itself.
                let _ = self.room.aac.frame(self.room.arena, packet);
                Some(self.room.aac.config().frame_len())
            }
            Coding::Wave { .. } => {
                let each = 2 * self.channels;
                let left = packet.get(*at..)?;
                let count = (left.len() / each).min(1152);
                for (k, f) in left.chunks_exact(each).take(count).enumerate() {
                    for (c, s) in f.as_chunks::<2>().0.iter().enumerate() {
                        self.room.work.pcm[c][k] = i16::from_le_bytes(*s);
                    }
                }
                *at += count * each;
                (count != 0).then_some(count)
            }
            _ => None,
        }
    }

    fn mp3(&mut self, packet: &[u8], at: &mut usize) -> Option<usize> {
        loop {
            let left = packet.get(*at..)?;
            let n = left.len().min(CARRY - self.held);
            self.room.work.carry[self.held..self.held + n].copy_from_slice(&left[..n]);
            self.held += n;
            *at += n;
            // The first header; anything before it is no sound.
            let header = |k: usize| {
                let h = self.room.work.carry[..self.held]
                    .get(k..k + 4)?
                    .try_into()
                    .ok()?;
                rp_mp3::Header::parse(h)
            };
            let found = (0..self.held.saturating_sub(3)).find_map(|k| header(k).map(|h| (k, h)));
            let Some((k, h)) = found else {
                let keep = self.held.min(3);
                self.drop(self.held - keep);
                if *at == packet.len() {
                    return None;
                }
                continue;
            };
            let len = h.len();
            // Two headers in a row, or the frame ends what there is: else
            // four bytes that only looked like one.
            let whole = k + len <= self.held;
            if whole && k + len + 4 <= self.held && header(k + len).is_none() {
                self.drop(k + 1);
                continue;
            }
            if !whole {
                self.drop(k);
                if *at == packet.len() {
                    return None;
                }
                continue;
            }
            let made = self
                .room
                .mp3
                .frame(&self.room.work.carry[k..k + len], &mut self.room.work.pcm);
            self.drop(k + len);
            return Some(match made {
                Some(m) => m.samples,
                None => {
                    let n = h.samples().min(1152);
                    for c in &mut self.room.work.pcm {
                        c[..n].fill(0);
                    }
                    n
                }
            });
        }
    }

    fn drop(&mut self, n: usize) {
        self.room.work.carry.copy_within(n..self.held, 0);
        self.held -= n;
    }

    /// The last [`Self::next`]'s samples of channel `c`; at least as many
    /// as it said.
    #[must_use]
    pub fn samples(&self, c: usize) -> &[i16] {
        let c = c.min(self.channels - 1);
        if self.coding == Coding::Aac {
            self.room.aac.samples(c)
        } else {
            &self.room.work.pcm[c]
        }
    }
}
