//! A Windows Media file (`.wmv`, `.asf`) as a film, read by `rp-asf`: each
//! frame comes in the parts its packets cut it into, [`Packet::of`] saying
//! which.

use rp_asf::{Asf, Piece, Walk};

use super::{Clip, Coding, Error, Packet, SETUP, Source, Stream};

/// The film's file as `rp-asf` reads one.
struct File<'a, S>(&'a mut S);

impl<S: Source> rp_asf::Source for File<'_, S> {
    #[cfg_attr(target_os = "none", optimize(size))]
    fn read(&mut self, at: u64, out: &mut [u8]) -> bool {
        self.0.read(at, out)
    }
    #[cfg_attr(target_os = "none", optimize(size))]
    fn size(&self) -> u64 {
        self.0.len()
    }
}

/// Such a file's place.
pub(super) struct Windows {
    asf: Asf,
    walk: Walk,
    /// The last picture's time (ms) that was believed, and a wild one since.
    good: Option<u32>,
    wild: Option<u32>,
}

/// A picture's time this far (ms) from the one before it is believed only
/// once the next picture's agrees: one damaged number would hold the picture
/// still for the rest of the film.
const LEAP: u32 = 10_000;

/// Pictures met at the start whose times say how long one stays.
const TIMED: u32 = 16;

impl Windows {
    pub(super) const NONE: Self = Self {
        asf: Asf::NONE,
        walk: Asf::NONE.walk(0),
        good: None,
        wild: None,
    };

    /// `time` (ms), or just past the last believed where it can't be right.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn believed(&mut self, time: u32) -> u32 {
        let near = |t: u32| time.abs_diff(t) <= LEAP;
        if let Some(good) = self.good
            && !near(good)
            // (a picture's other parts say the same again)
            && self.wild.is_none_or(|w| w == time || !near(w))
        {
            self.wild = Some(time);
            return good + 1;
        }
        (self.good, self.wild) = (Some(time), None);
        time
    }

    /// The next part of either stream.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub(super) fn next(&mut self, file: &mut impl Source) -> Option<Packet> {
        let (video, sound) = self.numbers();
        loop {
            let p: Piece = self.walk.next(&self.asf, &mut File(file))?;
            let stream = match Some(p.stream) {
                n if n == video => Stream::Video,
                n if n == sound => Stream::Sound,
                _ => continue,
            };
            let time = match stream {
                Stream::Video => self.believed(p.time),
                Stream::Sound => p.time,
            };
            return Some(Packet {
                stream,
                at: p.at,
                len: p.len,
                time: i64::from(time) * 1000,
                key: p.key,
                of: (p.from, p.size),
                lead: 0,
            });
        }
    }

    /// The next part of the sound on a walk of its own.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub(super) fn next_sound(&self, walk: &mut Walk, file: &mut impl Source) -> Option<Packet> {
        let sound = self.numbers().1?;
        loop {
            let p = walk.next(&self.asf, &mut File(file))?;
            if p.stream == sound {
                return Some(Packet {
                    stream: Stream::Sound,
                    at: p.at,
                    len: p.len,
                    time: i64::from(p.time) * 1000,
                    key: p.key,
                    of: (p.from, p.size),
                    lead: 0,
                });
            }
        }
    }

    pub(super) const fn walk(&self) -> Walk {
        self.walk
    }

    pub(super) const fn go(&mut self, walk: Walk) {
        self.walk = walk;
    }

    /// On to the key picture that is up at `time`, if that is one still to
    /// come after `last`: its time, and its packet's first byte.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub(super) fn leap(
        &mut self,
        file: &mut impl Source,
        (last, time): (i64, i64),
    ) -> Option<(i64, u64)> {
        let video = self.asf.pictures?.number;
        let ms = u32::try_from(time / 1000).ok()?;
        let (packet, at) = self.asf.key(&mut File(file), video, ms)?;
        let at = i64::from(at) * 1000;
        if packet <= self.walk.packet() || at <= last || at > time {
            return None;
        }
        self.walk = self.asf.walk(packet);
        (self.good, self.wild) = (None, None);
        Some((at, self.walk.place(&self.asf)))
    }

    fn numbers(&self) -> (Option<u8>, Option<u8>) {
        (
            self.asf.pictures.map(|p| p.number),
            self.asf.sound.map(|s| s.number),
        )
    }

    /// See [`Clip::seek`].
    #[cfg_attr(target_os = "none", optimize(size))]
    pub(super) fn seek(&mut self, file: &mut impl Source, time: i64) -> Option<i64> {
        file.searches();
        let ms = (time.max(0) / 1000) as u32;
        let video = self.asf.pictures?.number;
        let (packet, at) = self.asf.key(&mut File(file), video, ms)?;
        self.walk = self.asf.walk(packet);
        (self.good, self.wild) = (None, None);
        Some(i64::from(at) * 1000)
    }

    pub(super) const fn rewind(&mut self) {
        (self.good, self.wild) = (None, None);
        self.walk = self.asf.walk(0);
    }

    /// A frame of `stream`, whole, as its decoder wants it.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub(super) fn settle(&self, stream: Stream, bytes: &mut [u8]) {
        if let (Stream::Sound, Some(s)) = (stream, &self.asf.sound) {
            s.settle(bytes);
        }
    }
}

impl Clip<'_> {
    #[cfg_attr(target_os = "none", optimize(size))]
    pub(super) fn open_windows(&mut self, file: &mut impl Source) -> Result<Windows, Error> {
        let asf = Asf::open(&mut File(file)).map_err(|e| match e {
            rp_asf::Error::Kind => Error::Kind,
            rp_asf::Error::Read => Error::Read,
            rp_asf::Error::Broken => Error::Broken,
            rp_asf::Error::Locked => Error::Locked,
        })?;
        let pictures = asf.pictures.ok_or(Error::NoVideo)?;
        self.video = Coding::pictures(pictures.coding);
        let side = |n: u32| u16::try_from(n).unwrap_or(0);
        self.size = (side(pictures.width), side(pictures.height));
        let own = pictures.setup.bytes();
        let n = own.len().min(SETUP);
        self.video_setup.0[..n].copy_from_slice(&own[..n]);
        self.video_setup.1 = n;
        // (a file made as it was watched says no length, or a wild one)
        self.length = i64::from(asf.length) * 1000;
        if let Some(s) = asf.sound {
            self.rate = s.rate;
            self.channels = s.channels.min(8) as u8;
            self.sound =
                match s.coding {
                    n if matches!(n, 0x160 | 0x161) || s.fine() => {
                        self.sound_setup = (s.head(), rp_asf::HEAD);
                        Coding::Wma
                    }
                    0x55 => Coding::Mp3,
                    0x50 => Coding::Mp2,
                    n => {
                        // (it says no bits: a sample's bytes do)
                        let bits = 8 * s.block / u32::from(s.channels).max(1);
                        Coding::wave(n, s.channels, s.block, bits as u16)
                            .unwrap_or(Coding::Other([n as u8, (n >> 8) as u8, 0, 0]))
                    }
                };
        }
        let mut made = Windows {
            walk: asf.walk(0),
            good: None,
            wild: None,
            asf,
        };
        // How long a picture stays is said nowhere every file has: by the
        // first ones' times (one left out by its maker counts for more, so
        // the shortest step wins, two milliseconds of rounding allowed).
        let (mut last, mut each, mut met) = (None, i64::MAX, 0);
        let (mut first, mut steps) = (0, 0);
        while met < TIMED
            && let Some(p) = made.next(file)
        {
            if p.stream != Stream::Video || p.of.0 != 0 {
                continue;
            }
            met += 1;
            if let Some(was) = last {
                let step = p.time - was;
                if step > 0 && step + 2_000 < each {
                    (each, first, steps) = (step, was, 0);
                }
                if (step - each).abs() <= 2_000 {
                    steps += 1;
                    each = each.min((p.time - first) / steps).max(1);
                } else {
                    (first, steps) = (p.time, 0);
                }
            }
            last = Some(p.time);
        }
        self.each = if each == i64::MAX {
            40_000
        } else {
            each.clamp(10_000, 500_000) as u32
        };
        made.rewind();
        Ok(made)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_wild_time_is_not_believed_and_a_real_leap_is() {
        let mut w = Windows::NONE;
        let told = [
            40, 80, 4_000_000, 4_000_000, 120, 5, 160, 60_000, 60_040, 60_080,
        ];
        let got = told.map(|t| w.believed(t));
        assert_eq!(got, [40, 80, 81, 81, 120, 5, 160, 161, 60_040, 60_080]);
    }
}
