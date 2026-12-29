//! MPEG transport streams (`.ts`, `.m2ts`): recorders' and broadcasts',
//! from ITU-T H.222.0.
//!
//! **What others do.** FFmpeg gathers each stream's packets into whole
//! pieces and hands those on. **Here** every packet is a piece by itself:
//! what follows joins a picture's pieces where they are to lie anyway, so
//! no byte is copied twice and nothing is held for a stream nobody plays.
//! Lengths, times and seeks are [`Program`]'s own.

use super::super::{Coding, Source};
use super::{Piece, Program, piece};

/// Where a file's packets lie, and which are the film's.
#[derive(Clone, Copy)]
pub struct Packets {
    /// 188, or 192: a camera's have 4 bytes of time before each. 0: none,
    /// it is a program stream.
    size: u64,
    /// The pictures' number and the sound's.
    video: u16,
    sound: u16,
    /// The sound is AC-3, which its pieces don't say.
    ac3: bool,
}

/// The number of packets that only fill.
const NOBODY: u16 = 0x1FFF;
/// How far on a lost place is looked for, and a film's next packet: past it
/// the film is over.
const LOST: u64 = 1 << 20;
/// Packets looked through for the lists: they come again twice a second.
const LISTS: u32 = 16 * 1024;

struct Packet {
    stream: u16,
    /// A piece or a list starts in it.
    starts: bool,
    locked: bool,
    head: u64,
    at: u64,
    len: u32,
}

impl Packets {
    pub const NONE: Self = Self {
        size: 0,
        video: NOBODY,
        sound: NOBODY,
        ac3: false,
    };

    /// How `file`'s packets lie, if it is made of them.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn of(file: &mut impl Source) -> Option<Self> {
        let size = [188, 192].into_iter().find(|size| {
            (1..6).all(|k| {
                let mut b = [0];
                file.read(k * size - 188, &mut b) && b[0] == 0x47
            })
        })?;
        Some(Self { size, ..Self::NONE })
    }

    pub const fn any(self) -> bool {
        self.size != 0
    }
}

impl Program {
    /// The next packet from [`Self::next`] on, which moves past it.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn packet(&mut self, file: &mut impl Source) -> Option<Packet> {
        let before = self.packets.size - 188;
        let mut h = [0; 5];
        let mut head = self.next;
        if head + self.packets.size > self.end || !file.read(head + before, &mut h) {
            return None;
        }
        if h[0] != 0x47 {
            head = self.sync(file, head)?;
            if !file.read(head + before, &mut h) {
                return None;
            }
        }
        self.next = head + self.packets.size;
        let skip = match h[3] >> 4 & 3 {
            1 => 4,
            3 => 5 + u32::from(h[4]),
            _ => 188,
        };
        // One marked damaged is as good as lost.
        let whole = h[1] >> 7 == 0;
        Some(Packet {
            stream: u16::from(h[1] & 0x1F) << 8 | u16::from(h[2]),
            starts: h[1] >> 6 & 1 != 0,
            locked: h[3] >> 6 != 0,
            head,
            at: head + before + u64::from(skip),
            len: if whole {
                188u32.saturating_sub(skip)
            } else {
                0
            },
        })
    }

    /// The first packet at or after `at`, known by the two behind it.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn sync(&self, file: &mut impl Source, at: u64) -> Option<u64> {
        let size = self.packets.size as usize;
        let before = size - 188;
        let mut b = [0; 3 * 192];
        let b = &mut b[..3 * size];
        for turn in 0..LOST / size as u64 {
            let from = at + turn * size as u64;
            if from + b.len() as u64 > self.end || !file.read(from, b) {
                return None;
            }
            let found = (0..size).find(|k| (0..3).all(|n| b[k + n * size] == 0x47));
            if let Some(k) = found {
                let here = from + k as u64;
                // (its time first: that may lie before where we began)
                return Some(if k < before {
                    here + (size - before) as u64
                } else {
                    here - before as u64
                });
            }
        }
        None
    }

    /// [`Program::step`] for packets: the film's own alone.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub(super) fn step_packets(&mut self, file: &mut impl Source) -> Option<Piece> {
        let last = self.next.saturating_add(LOST);
        while self.next < last {
            let p = self.packet(file)?;
            let video = p.stream == self.packets.video;
            if !video && p.stream != self.packets.sound || p.len == 0 {
                continue;
            }
            if p.locked {
                self.locked = true;
                continue;
            }
            let id = match (video, self.packets.ac3) {
                (true, _) => 0xE0,
                (_, true) => 0x80,
                _ => 0xC0,
            };
            if !p.starts {
                return Some(Piece {
                    id,
                    head: p.head,
                    at: p.at,
                    len: p.len,
                    time: None,
                    early: false,
                });
            }
            // The first of a piece: its header, which one packet holds.
            let mut h = [0; 6];
            if p.len > 6
                && file.read(p.at, &mut h)
                && h[..3] == [0, 0, 1]
                && let Some(q) = piece(
                    file,
                    if video { 0xE0 } else { 0xC0 },
                    p.at + 6,
                    p.len - 6,
                    &mut self.locked,
                )
            {
                return Some(Piece {
                    id,
                    head: p.head,
                    ..q
                });
            }
        }
        None
    }

    /// Finds the film's streams in the file's lists: the pictures' coding
    /// and the sound's as far as the lists say them. The first film, where
    /// a recorder kept a whole channel's.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn lists(&mut self, file: &mut impl Source) -> (Coding, Coding) {
        let mut list = NOBODY;
        for _ in 0..LISTS {
            let Some(p) = self.packet(file) else { break };
            if !p.starts || p.len == 0 || p.stream != 0 && p.stream != list {
                continue;
            }
            // A list may go on in the next packet: a film's few lines don't.
            let mut b = [0; 184];
            let b = &mut b[..p.len as usize];
            if !file.read(p.at, b) {
                break;
            }
            let Some(b) = b.get(1 + usize::from(b[0])..) else {
                continue;
            };
            let Some(&[table, long, len, ..]) = b.first_chunk::<12>() else {
                continue;
            };
            let end = (usize::from(long & 15) << 8 | usize::from(len)).saturating_sub(1);
            let b = &b[..end.min(b.len())];
            match (p.stream, table) {
                (0, 0) => {
                    let films = b.get(8..).unwrap_or(&[]).as_chunks::<4>().0;
                    if let Some(f) = films.iter().find(|f| f[..2] != [0, 0]) {
                        list = number(f[2], f[3]);
                    }
                }
                (1.., 2) => {
                    let found = self.streams(b);
                    if found.0 != Coding::None {
                        return found;
                    }
                }
                _ => {}
            }
        }
        (Coding::None, Coding::None)
    }

    /// A film's streams from its list.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn streams(&mut self, b: &[u8]) -> (Coding, Coding) {
        let (mut pictures, mut sound) = (Coding::None, Coding::None);
        let size =
            |at: usize| Some(usize::from(*b.get(at)? & 15) << 8 | usize::from(*b.get(at + 1)?));
        let Some(mut at) = size(10).map(|n| 12 + n) else {
            return (pictures, sound);
        };
        while let (Some(more), Some(&[kind, high, low])) =
            (size(at + 3), b.get(at..at + 3).and_then(|e| e.as_array()))
        {
            let stream = number(high, low);
            let notes = b.get(at + 5..(at + 5 + more).min(b.len())).unwrap_or(&[]);
            at += 5 + more;
            let video = match kind {
                1 | 2 => Coding::Mpeg2,
                0x10 => Coding::Other(*b"mp4v"),
                0x1B => Coding::Other(*b"avc1"),
                0x24 => Coding::Other(*b"hvc1"),
                0xEA => Coding::Other(*b"wvc1"),
                _ => Coding::None,
            };
            if video != Coding::None {
                if pictures == Coding::None {
                    (pictures, self.packets.video) = (video, stream);
                }
                continue;
            }
            let heard = match kind {
                3 | 4 => Coding::Mp2,
                0x81 => Coding::Ac3,
                // Europe's broadcasts say it in a note.
                6 if noted(notes, 0x6A) => Coding::Ac3,
                0x0F | 0x11 => Coding::Other(*b"aac "),
                0x84 | 0x87 => Coding::Other(*b"ec-3"),
                6 if noted(notes, 0x7A) => Coding::Other(*b"ec-3"),
                0x82 | 0x85 | 0x86 | 0x8A => Coding::Other(*b"dts "),
                _ => continue,
            };
            // The first we can play, else the first.
            let ours = |c| matches!(c, Coding::Mp2 | Coding::Ac3);
            if sound == Coding::None || ours(heard) && !ours(sound) {
                (sound, self.packets.sound) = (heard, stream);
                self.packets.ac3 = heard == Coding::Ac3;
            }
        }
        (pictures, sound)
    }
}

const fn number(high: u8, low: u8) -> u16 {
    ((high & 0x1F) as u16) << 8 | low as u16
}

/// Whether a stream's notes have one of kind `tag`.
fn noted(mut notes: &[u8], tag: u8) -> bool {
    while let [t, len, rest @ ..] = notes {
        if *t == tag {
            return true;
        }
        notes = rest.get(usize::from(*len)..).unwrap_or(&[]);
    }
    false
}
