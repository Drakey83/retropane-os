//! `waveOut`: an old program's sound.
//!
//! Rule 0. On Windows CE each buffer goes to the sound driver's process, is
//! mixed there, and its end comes back through a thread of the system's.
//! Here the buffers stay where the program put them, are read once, and go
//! straight to RetroPane's own mixer (`rp-audio`), which changes their rate
//! and mixes them with the program's others in the same process.

use alloc::collections::VecDeque;
use alloc::vec::Vec;

use super::desk::desk;
use super::{Cx, Sys, library, user};

const BAD_DEVICE: u64 = 2;
const BAD_HANDLE: u64 = 5;
const NO_MEMORY: u64 = 7;
const BAD_PARAMETER: u64 = 11;
const BAD_FORMAT: u64 = 32;
const STILL_PLAYING: u64 = 33;
const NOT_PREPARED: u64 = 34;

/// A buffer's marks (`WAVEHDR`'s fifth word).
const DONE: u32 = 1;
const PREPARED: u32 = 2;
const LOOP: u32 = 4 | 8;
const QUEUED: u32 = 0x10;

/// What a program is told.
const OPENED: u32 = 0x3BB;
const CLOSED: u32 = 0x3BC;
const PLAYED: u32 = 0x3BD;

/// How it wants to be told (`waveOutOpen`'s sixth, these bits).
const TOLD: u32 = 7 << 16;
const BY_WINDOW: u32 = 1 << 16;
const BY_THREAD: u32 = 2 << 16;
const BY_FUNCTION: u32 = 3 << 16;
const BY_EVENT: u32 = 5 << 16;
const ONLY_ASKED: u32 = 1;

/// A handle is this and its place.
const HANDLE: u32 = 0x5741_0000;
/// As many as the mixer has.
const MOST: usize = 8;
/// Frames read from the program at a time.
const PIECE: u32 = 256;

/// What a stream of the mixer's is doing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Heard {
    /// Frames it takes now.
    pub room: u32,
    /// Frames really heard.
    pub played: u64,
}

/// A buffer the program gave.
struct Buffer {
    /// Its header, its bytes.
    header: u32,
    data: u32,
    /// Its frames, how often it plays.
    frames: u32,
    times: u32,
    /// The frame it ends at, once it was all sent.
    end: Option<u64>,
}

/// How a program's sound is made to last until it gives more.
///
/// Iterate: a game mixes its sound once a picture, as much as it was made
/// to keep ahead (Quake 3: 200 ms); one that draws five pictures a second is
/// short by a few ms each time, and Windows Mobile plays the hole. A deeper
/// store doesn't help, the game never gives more. Ours plays what there is a
/// little slower, as a phone call over the internet does: by as much as the
/// holes ask and never more than an eighth, and as it was once they stop.
#[derive(Clone, Copy, Debug, Default)]
struct Longer {
    /// So many 64ths.
    by: u32,
    /// Short holes in a row.
    holes: u32,
    /// When it last had something to play, and when it last had a hole.
    wet: u32,
    hole: u32,
    /// The last frame sent: the next begins from it.
    last: [i16; 2],
}

impl Longer {
    /// In a hole longer than this the program had nothing to say, ms.
    const SHORT: u32 = 150;
    const MOST: u32 = 8;
    /// Without a hole for so long, it is let back a step, ms.
    const CALM: u32 = 4000;

    /// It is `now`, and all that was sent has been heard (`dry`), with more
    /// come since (`more`).
    fn look(&mut self, now: u32, dry: bool, more: bool) {
        if !dry {
            self.wet = now;
            if self.by > 0 && now.wrapping_sub(self.hole) > Self::CALM {
                (self.by, self.hole) = (self.by - 1, now);
                self.holes = if self.by == 0 { 0 } else { self.holes };
            }
        } else if more {
            if now.wrapping_sub(self.wet) > Self::SHORT {
                (self.by, self.holes) = (0, 0);
            } else {
                self.holes += 1;
                // (one or two are a map loading, or a sound after a sound)
                if self.holes > 2 {
                    self.by = (self.by + 2).min(Self::MOST);
                }
            }
            (self.wet, self.hole) = (now, now);
        }
    }

    /// `n` frames as so many.
    const fn of(&self, n: u32) -> u32 {
        n + n * self.by / 64
    }

    /// `from`, of `channels`, over the whole of `to`.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn stretch(&mut self, from: &[i16], to: &mut [i16], channels: usize) {
        let (n, m) = (from.len() / channels, to.len() / channels);
        for (j, out) in to.chunks_exact_mut(channels).enumerate() {
            let at = (j + 1) * n;
            let (i, part) = (at / m, (at % m) as i32);
            for (c, o) in out.iter_mut().enumerate() {
                let a = match i.checked_sub(1) {
                    Some(k) => from[k * channels + c],
                    None => self.last[c],
                };
                let b = from.get(i * channels + c).copied().unwrap_or(a);
                let (a, b) = (i32::from(a), i32::from(b));
                *o = (a + (b - a) * part / m as i32) as i16;
            }
        }
    }
}

/// An open `waveOut`.
pub struct Wave {
    stream: u32,
    rate: u32,
    /// Bytes a frame and a sample.
    frame: u32,
    sample: u32,
    told: (u32, u32, u32),
    queue: VecDeque<Buffer>,
    /// Frames sent of the first buffer that isn't all sent, and in all.
    into: u32,
    sent: u64,
    /// Frames of the program's own in what was sent, and how much longer
    /// they are made.
    given: u64,
    longer: Longer,
    /// A thread is sending.
    busy: bool,
    volume: u32,
}

/// All of a program's.
pub struct Waves {
    open: Vec<Option<Wave>>,
    /// Both sides' loudness for those opened later.
    volume: u32,
    /// The thread that keeps them going was started.
    going: bool,
}

impl Default for Waves {
    fn default() -> Self {
        Self::new()
    }
}

impl Waves {
    /// None.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            open: Vec::new(),
            volume: u32::MAX,
            going: false,
        }
    }

    fn get(&mut self, h: u32) -> Option<&mut Wave> {
        let at = h.checked_sub(HANDLE)? as usize;
        self.open.get_mut(at)?.as_mut()
    }
}

/// Both sides' 16 bits as the mixer's one loudness (32,768: as it is).
const fn loud(both: u32) -> u32 {
    ((both & 0xFFFF) + (both >> 16)) / 2 * 32_768 / 0xFFFF
}

/// A wave format's rate, channels and bits a sample, if it can be played.
fn format(cx: &Cx<'_>, at: u32) -> Option<(u32, u32, u32)> {
    let (kind, channels) = (cx.half(at), u32::from(cx.half(at + 2)));
    let (rate, bits) = (cx.word(at + 4), u32::from(cx.half(at + 14)));
    let known = kind == 1 && matches!(channels, 1 | 2) && matches!(bits, 8 | 16);
    (known && (4_000..=96_000).contains(&rate)).then_some((rate, channels, bits))
}

pub(super) fn open(cx: &Cx<'_>) -> u64 {
    let (to, device, asked, how) = (cx.n(0), cx.n(1), cx.n(2), cx.n(5));
    if device != 0 && device != u32::MAX {
        return BAD_DEVICE;
    }
    if asked == 0 {
        return BAD_PARAMETER;
    }
    let Some((rate, channels, bits)) = format(cx, asked) else {
        return BAD_FORMAT;
    };
    if how & ONLY_ASKED != 0 {
        return 0;
    }
    if to == 0 {
        return BAD_PARAMETER;
    }
    let Some(stream) = cx.m.voice(rate, channels) else {
        return NO_MEMORY;
    };
    let told = (how & TOLD, cx.n(3), cx.n(4));
    let got = desk(cx, |d| {
        let w = &mut d.waves;
        let at = match w.open.iter().position(Option::is_none) {
            Some(at) => at,
            None if w.open.len() < MOST => {
                w.open.push(None);
                w.open.len() - 1
            }
            None => return None,
        };
        let sample = bits / 8;
        w.open[at] = Some(Wave {
            stream,
            rate,
            frame: sample * channels,
            sample,
            told,
            queue: VecDeque::new(),
            into: 0,
            sent: 0,
            given: 0,
            longer: Longer::default(),
            busy: false,
            volume: w.volume,
        });
        let start = !core::mem::replace(&mut w.going, true);
        Some((HANDLE + at as u32, w.volume, start))
    });
    let Some((h, volume, start)) = got else {
        cx.m.voice_end(stream);
        return NO_MEMORY;
    };
    cx.m.voice_loud(stream, loud(volume));
    if start && !cx.m.keep_going() {
        // (its sound still goes on at each buffer it gives)
        desk(cx, |d| d.waves.going = false);
    }
    cx.put(to, &[h]);
    tell(cx, h, told, OPENED, 0);
    0
}

/// The program told, in the way it asked for.
fn tell(cx: &Cx<'_>, h: u32, (how, to, own): (u32, u32, u32), what: u32, header: u32) {
    match how {
        BY_WINDOW if to != 0 => {
            user::post(cx, to, what, h, header);
        }
        // (a sound library's own thread: Solterra's gave its first silence,
        // was never told it had played, and gave nothing more)
        BY_THREAD if to != 0 => {
            user::post_to(cx, to, [what, h, header]);
        }
        BY_FUNCTION if to != 0 => {
            // (its fifth, a reserved word, is not given)
            cx.m.call(to, [h, what, own, header]);
        }
        BY_EVENT if to != 0 => {
            // (`EventModify`'s 3: set)
            cx.m.system(Sys::Event, [to, 3, 0, 0]);
        }
        _ => {}
    }
}

/// `f` with `waveOut` `h`, or that there is none.
fn with(cx: &Cx<'_>, h: u32, f: impl FnOnce(&mut Wave) -> u64) -> u64 {
    desk(cx, |d| d.waves.get(h).map_or(BAD_HANDLE, f))
}

pub(super) fn prepare(cx: &Cx<'_>) -> u64 {
    let (h, header) = (cx.n(0), cx.n(1));
    let known = with(cx, h, |_| 0);
    if known == 0 {
        let marks = cx.word(header + 16);
        cx.put(header + 16, &[marks & !DONE | PREPARED]);
    }
    known
}

fn unprepare(cx: &Cx<'_>) -> u64 {
    let (h, header) = (cx.n(0), cx.n(1));
    let known = with(cx, h, |_| 0);
    if known != 0 {
        return known;
    }
    let marks = cx.word(header + 16);
    if marks & QUEUED != 0 {
        return STILL_PLAYING;
    }
    cx.put(header + 16, &[marks & !PREPARED]);
    0
}

pub(super) fn write(cx: &Cx<'_>) -> u64 {
    let (h, header) = (cx.n(0), cx.n(1));
    let [data, len, _, _, marks, loops] = cx.words(header);
    if marks & PREPARED == 0 {
        return NOT_PREPARED;
    }
    if marks & QUEUED != 0 {
        return STILL_PLAYING;
    }
    // (marked first: another thread may finish it before this one goes on)
    cx.put(header + 16, &[marks & !DONE | QUEUED]);
    let given = with(cx, h, |w| {
        w.queue.push_back(Buffer {
            header,
            data,
            frames: len / w.frame,
            times: if marks & LOOP == LOOP {
                loops.max(1)
            } else {
                1
            },
            end: None,
        });
        0
    });
    if given == 0 {
        send(cx, h);
    } else {
        cx.put(header + 16, &[marks]);
    }
    given
}

/// What there is room for goes to the mixer, and the buffers that were
/// heard go back to the program: whether `h` is still open.
fn send(cx: &Cx<'_>, h: u32) -> bool {
    let first = desk(cx, |d| {
        let w = d.waves.get(h)?;
        let free = !core::mem::replace(&mut w.busy, true);
        free.then_some((w.stream, w.frame, w.sample, w.sent))
    });
    let Some((stream, frame, sample, sent)) = first else {
        // (closed, or another thread is at it)
        return desk(cx, |d| d.waves.get(h).is_some());
    };
    let Heard { mut room, played } = cx.m.heard(stream);
    let now = cx.m.system(super::Sys::Clock, [0; 4]);
    let mut longer = desk(cx, |d| {
        let w = d.waves.get(h).filter(|w| w.stream == stream);
        w.map_or_else(Longer::default, |w| {
            let more = w.queue.iter().any(|b| b.end.is_none());
            if sent > 0 {
                w.longer.look(now, played >= sent, more);
            } else {
                w.longer.wet = now;
            }
            w.longer
        })
    });
    let mut out = [0i16; 2 * PIECE as usize];
    loop {
        // (of the program's own)
        let own = if longer.by == 0 {
            room
        } else {
            room * 64 / (64 + longer.by)
        };
        if own == 0 {
            break;
        }
        let next = desk(cx, |d| {
            let w = d.waves.get(h).filter(|w| w.stream == stream)?;
            loop {
                let b = w.queue.iter_mut().find(|b| b.end.is_none())?;
                let n = (b.frames - w.into).min(own).min(PIECE);
                let from = b.data + w.into * frame;
                w.into += n;
                w.sent += u64::from(longer.of(n));
                w.given += u64::from(n);
                if w.into == b.frames {
                    w.into = 0;
                    b.times -= 1;
                    // (an empty one is over, however often it was to play)
                    if b.times == 0 || b.frames == 0 {
                        b.end = Some(w.sent);
                    }
                }
                if n > 0 {
                    return Some((from, n));
                }
            }
        });
        let Some((from, n)) = next else { break };
        let samples = (n * frame / sample) as usize;
        let to = &mut out[..samples];
        cx.m.bytes(from, (n * frame) as usize, &mut |b| {
            if sample == 1 {
                for (t, &s) in to.iter_mut().zip(&*b) {
                    *t = (i16::from(s) - 128) << 8;
                }
            } else {
                for (t, s) in to.iter_mut().zip(b.as_chunks::<2>().0) {
                    *t = i16::from_le_bytes(*s);
                }
            }
        });
        let channels = (frame / sample) as usize;
        if longer.by > 0 {
            let mut more = [0i16; 2 * (PIECE + PIECE / 8) as usize];
            let more = &mut more[..longer.of(n) as usize * channels];
            longer.stretch(to, more, channels);
            cx.m.say(stream, more);
        } else {
            cx.m.say(stream, to);
        }
        for (l, s) in longer.last.iter_mut().zip(&to[samples - channels..]) {
            *l = *s;
        }
        room -= longer.of(n);
    }
    let played = cx.m.heard(stream).played;
    loop {
        let over = desk(cx, |d| {
            let w = d.waves.get(h).filter(|w| w.stream == stream)?;
            let over = w.queue.front()?.end.is_some_and(|e| e <= played);
            Some((w.queue.pop_front_if(|_| over)?.header, w.told))
        });
        let Some((header, told)) = over else { break };
        back(cx, h, told, header);
    }
    desk(cx, |d| {
        let w = d.waves.get(h);
        let open = w.is_some();
        if let Some(w) = w {
            w.busy = false;
            w.longer.last = longer.last;
        }
        open
    })
}

/// A buffer the program's again.
fn back(cx: &Cx<'_>, h: u32, told: (u32, u32, u32), header: u32) {
    let marks = cx.word(header + 16);
    cx.put(header + 16, &[marks & !QUEUED | DONE]);
    tell(cx, h, told, PLAYED, header);
}

pub(super) fn reset(cx: &Cx<'_>) -> u64 {
    let h = cx.n(0);
    let was = desk(cx, |d| {
        let w = d.waves.get(h)?;
        Some((w.stream, w.rate, w.frame / w.sample, w.volume))
    });
    let Some((old, rate, channels, volume)) = was else {
        return BAD_HANDLE;
    };
    // (a stream of the mixer's can't forget what it was given: a new one)
    cx.m.voice_end(old);
    let Some(stream) = cx.m.voice(rate, channels) else {
        return NO_MEMORY;
    };
    cx.m.voice_loud(stream, loud(volume));
    let (told, queue) = desk(cx, |d| match d.waves.get(h) {
        Some(w) => {
            w.stream = stream;
            (w.into, w.sent, w.given) = (0, 0, 0);
            w.longer = Longer::default();
            (w.told, core::mem::take(&mut w.queue))
        }
        None => ((0, 0, 0), VecDeque::new()),
    });
    for b in queue {
        back(cx, h, told, b.header);
    }
    0
}

pub(super) fn close(cx: &Cx<'_>) -> u64 {
    let h = cx.n(0);
    let was = desk(cx, |d| {
        let w = d.waves.get(h).ok_or(BAD_HANDLE)?;
        if !w.queue.is_empty() {
            return Err(STILL_PLAYING);
        }
        let was = (w.stream, w.told);
        d.waves.open[(h - HANDLE) as usize] = None;
        Ok(was)
    });
    match was {
        Ok((stream, told)) => {
            cx.m.voice_end(stream);
            tell(cx, h, told, CLOSED, 0);
            0
        }
        Err(e) => e,
    }
}

fn hold(cx: &Cx<'_>, still: bool) -> u64 {
    let mut stream = 0;
    let known = with(cx, cx.n(0), |w| {
        stream = w.stream;
        0
    });
    if known == 0 {
        cx.m.voice_hold(stream, still);
    }
    known
}

fn position(cx: &Cx<'_>) -> u64 {
    let (h, to) = (cx.n(0), cx.n(1));
    let of = desk(cx, |d| {
        let w = d.waves.get(h)?;
        Some((w.stream, w.rate, w.frame, w.sent, w.given, w.longer.by))
    });
    let Some((stream, rate, frame, sent, given, by)) = of else {
        return BAD_HANDLE;
    };
    // (in the program's own frames, not in what they were made to last)
    let left = sent.saturating_sub(cx.m.heard(stream).played);
    let played = given.saturating_sub(left * 64 / u64::from(64 + by));
    let (kind, n) = match cx.word(to) {
        1 => (1, played * 1000 / u64::from(rate)),
        2 => (2, played),
        _ => (4, played * u64::from(frame)),
    };
    cx.put(to, &[kind, n as u32]);
    0
}

fn volume(cx: &Cx<'_>) -> u64 {
    let (h, to) = (cx.n(0), cx.n(1));
    let v = desk(cx, |d| {
        d.waves.get(h).map(|w| w.volume).unwrap_or(d.waves.volume)
    });
    cx.put(to, &[v]);
    0
}

/// A `waveOut`'s own loudness, or (a device's number) that of all.
fn set_volume(cx: &Cx<'_>) -> u64 {
    let (h, v) = (cx.n(0), cx.n(1));
    let one = h.wrapping_sub(HANDLE) < MOST as u32;
    let streams: Vec<u32> = desk(cx, |d| {
        if !one {
            d.waves.volume = v;
        }
        let all = d.waves.open.iter_mut().enumerate();
        all.filter(|(k, _)| !one || HANDLE + *k as u32 == h)
            .filter_map(|(_, w)| {
                let w = w.as_mut()?;
                w.volume = v;
                Some(w.stream)
            })
            .collect()
    });
    if one && streams.is_empty() {
        return BAD_HANDLE;
    }
    for s in streams {
        cx.m.voice_loud(s, loud(v));
    }
    0
}

/// `WAVEOUTCAPSW`: what the device is.
fn about(cx: &Cx<'_>) -> u64 {
    let (to, room) = (cx.n(1), cx.n(2) as usize);
    let mut b = [0u8; 84];
    b[4..8].copy_from_slice(&0x0100u32.to_le_bytes());
    for (k, c) in b"Audio".iter().enumerate() {
        b[8 + 2 * k] = *c;
    }
    // (every one of its twelve usual formats; stereo; loudness, each side's)
    b[72..76].copy_from_slice(&0xFFFu32.to_le_bytes());
    b[76..78].copy_from_slice(&2u16.to_le_bytes());
    b[80..84].copy_from_slice(&(4u32 | 8).to_le_bytes());
    cx.m.write(to, &b[..room.min(84)]);
    0
}

/// Each `waveOut` given what it has room for. Of a recording's too: only what
/// a program's own call gave was on the tape, not what followed from here, so
/// Duke Nukem 3D's video had a third of its sound and SOD's half a second.
pub(super) fn round(cx: &Cx<'_>) {
    let all = |cx: &Cx<'_>| (0..MOST as u32).for_each(|k| _ = send(cx, HANDLE + k));
    if cx.m.taping() {
        super::tape::beside(cx.m, &|m| all(&Cx::new(m, 0)));
    } else {
        all(cx);
    }
}

/// The thread that keeps the sound going, for as long as the program runs.
pub fn feed(cx: &Cx<'_>) -> u64 {
    loop {
        round(cx);
        let ms = cx.m.mix();
        cx.m.nap(ms);
    }
}

library!(rp_ce_api::Dll::Coredll, LIST, FUNS, 0, {
    "waveOutOpen" => open,
    "waveOutClose" => close,
    "waveOutPrepareHeader" => prepare,
    "waveOutUnprepareHeader" => unprepare,
    "waveOutWrite" => write,
    "waveOutReset" => reset,
    "waveOutPause" => |c| hold(c, true),
    "waveOutRestart" => |c| hold(c, false),
    "waveOutGetPosition" => position,
    "waveOutGetVolume" => volume,
    "waveOutSetVolume" => set_volume,
    "waveOutGetNumDevs" => |_| 1,
    "waveOutGetDevCaps" => about,
    // The mixers of Windows CE's sound drivers: this device has none, as
    // some of its time had none, and a program goes on without.
    "mixerGetNumDevs" => |_| 0,
    "mixerOpen" => |_| BAD_DEVICE,
    "mixerClose" => |_| BAD_HANDLE,
    "mixerGetID" => |_| BAD_DEVICE,
    "mixerGetLineInfo" => |_| BAD_DEVICE,
    "mixerGetLineControls" => |_| BAD_DEVICE,
    "mixerGetControlDetails" => |_| BAD_DEVICE,
    "mixerSetControlDetails" => |_| BAD_DEVICE,
});

#[cfg(test)]
mod tests {
    use super::super::Machine as _;
    use super::super::pretend::Pretend;
    use super::*;

    /// A program that notes what it is told; `waveOut` opened by function.
    fn opened(p: &Pretend, channels: u32, bits: u32) -> u32 {
        told_by(p, channels, bits, [0xF00, 42, BY_FUNCTION])
    }

    fn told_by(p: &Pretend, channels: u32, bits: u32, how: [u32; 3]) -> u32 {
        let frame = channels * bits / 8;
        let f = p.room(18);
        let words = [
            1 | channels << 16,
            22_050,
            22_050 * frame,
            frame | bits << 16,
            0,
        ];
        p.write_words(f, &words[..4]);
        let to = p.room(4);
        let a = [to, u32::MAX, f, how[0], how[1], how[2]];
        assert_eq!(p.core("waveOutOpen", &a), 0);
        p.word(to)
    }

    fn buffer(p: &Pretend, h: u32, data: &[u8], marks: u32, loops: u32) -> u32 {
        let d = p.put(data);
        let b = p.room(32);
        p.write_words(b, &[d, data.len() as u32, 0, 0, marks, loops, 0, 0]);
        assert_eq!(p.core("waveOutPrepareHeader", &[h, b, 32]), 0);
        b
    }

    fn feed_once(p: &Pretend, h: u32) {
        send(&Cx::new(p, 0), h);
    }

    /// Solterra's sound library: its thread asks for its messages, and gives
    /// the next buffer for each it is told of.
    #[test]
    fn a_thread_is_told_by_a_message_of_its_own() {
        let p = Pretend::new();
        let me = p.number_of(p.thread()).unwrap();
        let h = told_by(&p, 1, 16, [me, 7, BY_THREAD]);
        let m = p.room(28);
        let next = || match p.core("PeekMessageW", &[m, 0, 0, 0, 1]) {
            0 => None,
            _ => Some([p.word(m), p.word(m + 4), p.word(m + 8), p.word(m + 12)]),
        };
        assert_eq!(next(), Some([0, OPENED, h, 0]));
        let b = buffer(&p, h, &[0; 8], 0, 0);
        assert_eq!(p.core("waveOutWrite", &[h, b, 32]), 0);
        assert_eq!(next(), None);
        p.voices.borrow_mut()[0].played = 4;
        feed_once(&p, h);
        assert_eq!(next(), Some([0, PLAYED, h, b]));
        assert_eq!(p.word(b + 16), PREPARED | DONE);
    }

    #[test]
    fn a_buffer_comes_back_once_it_was_heard_not_before() {
        let mut p = Pretend::new();
        let told = std::rc::Rc::new(std::cell::RefCell::new(vec![]));
        let note = told.clone();
        p.script = Box::new(move |_, f, a| {
            note.borrow_mut().push((f, a));
            0
        });
        let h = opened(&p, 1, 8);
        assert_eq!(told.borrow_mut().pop(), Some((0xF00, [h, OPENED, 42, 0])));
        let b = buffer(&p, h, &[128, 255, 0], 0, 0);
        assert_eq!(p.core("waveOutWrite", &[h, b, 32]), 0);
        // (8 bits: 128 is silence)
        assert_eq!(p.voices.borrow()[0].samples, [0, 127 << 8, -32_768]);
        assert_eq!(p.word(b + 16), PREPARED | QUEUED);
        assert_eq!(p.core("waveOutUnprepareHeader", &[h, b, 32]), 33);
        assert_eq!(p.core("waveOutClose", &[h]), 33);
        p.voices.borrow_mut()[0].played = 2;
        feed_once(&p, h);
        assert!(told.borrow().is_empty());
        p.voices.borrow_mut()[0].played = 3;
        feed_once(&p, h);
        assert_eq!(told.borrow_mut().pop(), Some((0xF00, [h, PLAYED, 42, b])));
        assert_eq!(p.word(b + 16), PREPARED | DONE);
        assert_eq!(p.core("waveOutClose", &[h]), 0);
        assert_eq!(told.borrow_mut().pop(), Some((0xF00, [h, CLOSED, 42, 0])));
        assert_eq!(p.core("waveOutClose", &[h]), 5);
    }

    #[test]
    fn sound_longer_than_the_room_goes_on_where_it_left_off() {
        let p = Pretend::new();
        let h = opened(&p, 2, 16);
        let all: Vec<i16> = (0..5000).collect();
        let bytes: Vec<u8> = all.iter().flat_map(|s| s.to_le_bytes()).collect();
        let (a, b) = bytes.split_at(6000);
        for piece in [a, b] {
            let b = buffer(&p, h, piece, 0, 0);
            assert_eq!(p.core("waveOutWrite", &[h, b, 32]), 0);
        }
        assert_eq!(p.voices.borrow()[0].samples.len(), 2000);
        for _ in 0..4 {
            p.voices.borrow_mut()[0].room += 700;
            feed_once(&p, h);
        }
        assert_eq!(p.voices.borrow()[0].samples, all);
    }

    #[test]
    fn a_looped_buffer_plays_as_often_as_it_says() {
        let p = Pretend::new();
        let h = opened(&p, 1, 16);
        let b = buffer(&p, h, &[1, 0, 2, 0], LOOP, 3);
        p.core("waveOutWrite", &[h, b, 32]);
        assert_eq!(p.voices.borrow()[0].samples, [1, 2, 1, 2, 1, 2]);
        // an empty one that plays for ever is over at once
        let b = buffer(&p, h, &[], LOOP, u32::MAX);
        p.core("waveOutWrite", &[h, b, 32]);
        p.voices.borrow_mut()[0].played = 6;
        feed_once(&p, h);
        assert_eq!(p.word(b + 16) & DONE, DONE);
    }

    /// Quake 3 at five pictures a second: 200 ms of sound each 208 ms. The
    /// holes are played over, in tune to an eighth, and not a sample is lost;
    /// a program that says something now and then is played as it is.
    #[test]
    fn sound_a_little_short_is_played_a_little_slower() {
        let run = |every: u32, times: u32| {
            let p = Pretend::new();
            p.clock.set(1000);
            let h = opened(&p, 1, 16);
            let rate = 22_000u32;
            let piece: Vec<u8> = (0..rate / 5)
                .flat_map(|k| ((k % 100) as i16 * 50).to_le_bytes())
                .collect();
            let (mut holes, mut late) = (0, 0);
            for k in 0..times {
                let b = buffer(&p, h, &piece, 0, 0);
                assert_eq!(p.core("waveOutWrite", &[h, b, 32]), 0);
                for ms in (0..every).step_by(4) {
                    p.clock.set(p.clock.get() + 4);
                    {
                        let mut v = p.voices.borrow_mut();
                        let all = v[0].samples.len() as u64;
                        let on = u64::from(rate) * 4 / 1000;
                        if v[0].played + on > all {
                            holes += 1;
                            late += u32::from(k > 12);
                        }
                        v[0].played = (v[0].played + on).min(all);
                        v[0].room = 4000;
                    }
                    let _ = ms;
                    feed_once(&p, h);
                }
            }
            let t = p.put(&[2, 0, 0, 0, 0, 0, 0, 0]);
            p.core("waveOutGetPosition", &[h, t, 8]);
            let (given, said) = (times * rate / 5, p.voices.borrow()[0].samples.len());
            assert!(p.word(t + 4) <= given && p.word(t + 4) > given - rate / 4);
            (holes, late, said as f64 / f64::from(given))
        };
        let (holes, late, longer) = run(208, 40);
        assert!(holes > 0 && late < 6, "{holes} holes, {late} late");
        assert!((1.0..1.126).contains(&longer), "{longer}");
        // (fast enough: as it was given)
        assert_eq!(run(196, 40).2, 1.0);
        // (a sound now and then)
        assert_eq!(run(600, 10).2, 1.0);
    }

    #[test]
    fn reset_gives_everything_back_and_starts_anew() {
        let p = Pretend::new();
        let h = opened(&p, 1, 16);
        let b = buffer(&p, h, &[1; 4000], 0, 0);
        p.core("waveOutWrite", &[h, b, 32]);
        assert_eq!(p.core("waveOutSetVolume", &[h, 0x8000_8000]), 0);
        assert_eq!(p.core("waveOutReset", &[h]), 0);
        assert_eq!(p.word(b + 16), PREPARED | DONE);
        let v = p.voices.borrow();
        assert!(v[0].over && v[1].loud == 16_384);
        drop(v);
        let t = p.put(&[2, 0, 0, 0, 9, 9, 9, 9]);
        p.core("waveOutGetPosition", &[h, t, 8]);
        assert_eq!(p.word(t + 4), 0);
        assert_eq!(p.core("waveOutUnprepareHeader", &[h, b, 32]), 0);
        assert_eq!(p.core("waveOutWrite", &[h, b, 32]), 34);
    }

    #[test]
    fn a_format_it_cannot_play_is_refused_before_anything_opens() {
        let p = Pretend::new();
        let f = p.room(18);
        for (kind, rate, bits, want) in [
            (0x11, 22_050, 4, 32),
            (1, 22_050, 24, 32),
            (1, 200_000, 16, 32),
            (1, 11_025, 8, 0),
        ] {
            p.write_words(f, &[kind | 1 << 16, rate, 0, 1 | bits << 16]);
            assert_eq!(p.core("waveOutOpen", &[0, 0, f, 0, 0, ONLY_ASKED]), want);
        }
        assert!(p.voices.borrow().is_empty());
    }
}
