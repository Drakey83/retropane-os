//! The engine behind the wall, on the PC: the program and the shell's desk
//! over one mail, the pictures drawn by the chip's twin.

use std::cell::RefCell;

use rp_drv_mved::{twin::Twin, unit::Unit};
use rp_mpeg4::Decoder;

use super::*;
use crate::tests as whole;

type Chip = Unit<Twin<Vec<u8>>>;
/// Room for a frame either way up.
const EACH: usize = 256 * 96 * 3 / 2;
const RING: usize = 24 * 1024;
/// The film's frames lie after this: the program must not know.
const BEFORE: usize = 3 * 4096;

struct Rig {
    mail: &'static Shared,
    program: Program<'static>,
    unit: Chip,
    guard: Guard,
    film: &'static [u8],
    buffer: Vec<u8>,
}

impl Rig {
    fn new(film: &'static [u8], frames: usize) -> Self {
        let mail: &'static Shared =
            Box::leak(Box::new(RefCell::new(Box::leak(Box::new([0; mail::LEN])))));
        let bases: Vec<usize> = (0..frames).map(|k| BEFORE + k * EACH).collect();
        Self {
            mail,
            program: Program::new(
                mail,
                Box::leak(Box::new(Decoder::new())),
                vec![0xEE; clip::ROOM].leak(),
                vec![0; RING].leak(),
            ),
            unit: Unit::new(Twin::new(
                [vec![0x5A; BEFORE], vec![0; frames * EACH]].concat(),
            )),
            guard: Guard::new(&bases, EACH),
            film,
            buffer: vec![0; WINDOW],
        }
    }

    fn call(&mut self, op: Op) -> Reply {
        let film = self.film;
        let mut file = |at: u64, out: &mut [u8]| (&mut &*film).read(at, out);
        // As the X51v's: the thread that draws has no file, the loop that
        // reads no decoder.
        let draws = matches!(op, Op::Turn { .. });
        let vram = self.unit.port().memory.len();
        let mut desk = Desk {
            guard: &mut self.guard,
            unit: draws.then_some(&mut self.unit),
            file: if draws { None } else { Some(&mut file) },
            buffer: &mut self.buffer,
            vram,
        };
        let mail = self.mail;
        let frames = desk.guard.frames;
        through(&mut { mail }, op, frames, || {
            self.program
                .pass(&mut |op, w| desk.answer(&mut { mail }, op, w));
            true
        })
        .expect("an answer")
    }

    fn open(&mut self, turn: Turn) -> Reply {
        let op = Op::Open {
            len: self.film.len() as u64,
            frames: self.guard.frames,
            each: EACH as u32,
            turn,
        };
        self.call(op)
    }

    /// The film from here on, a quarter of a picture a turn: each picture
    /// shown, its time and its sum.
    fn play(&mut self, from: i64) -> Vec<(i64, u32)> {
        let (mut now, mut shown) = (from, Vec::new());
        for _ in 0..10_000 {
            let read = self.call(Op::Fetch);
            assert!(matches!(read, Reply::Fetched(_)), "{read:?}");
            let _ = self.call(Op::Sound);
            let Reply::Turned(t) = self.call(Op::Turn { now, draw: true }) else {
                panic!("stopped at {now}");
            };
            if let Some((k, time)) = t.shown {
                let at = self.guard.bases[usize::from(k)];
                let sum = pixels(&self.unit.port().memory[at..at + whole::ROOM]);
                shown.push((time, sum));
            }
            if t.done {
                return shown;
            }
            // The clock stands until a seek's picture is there.
            if now < 0 || !shown.is_empty() {
                now += whole::EACH / 4;
            }
        }
        panic!("no end");
    }
}

/// An upright picture's sum, what lies between its rows left out: it may
/// be a turned one's.
fn pixels(frame: &[u8]) -> u32 {
    let mut own = vec![0; frame.len()];
    for (k, (to, from)) in own.chunks_mut(256).zip(frame.chunks(256)).enumerate() {
        for part in if k < 80 {
            [0..96, 0..0]
        } else {
            [0..48, 128..176]
        } {
            to[part.clone()].copy_from_slice(&from[part]);
        }
    }
    crate::draw::add(crate::draw::SUM, &own)
}

#[test]
fn the_walled_film_is_the_film() {
    for film in [whole::AVI, whole::MP4] {
        let want: Vec<_> = (0..)
            .map(|k| k * whole::EACH)
            .zip(whole::straight(film))
            .collect();
        let mut rig = Rig::new(film, 6);
        // Twice, with a file that is no film between: nothing of the first
        // is left in the second, and its memory comes back.
        for _ in 0..2 {
            let Reply::Opened(f) = rig.open(Turn::Upright) else {
                panic!("not opened");
            };
            assert!(
                (1_900_000..2_100_000).contains(&f.length) && f.sound,
                "{f:?}"
            );
            assert_eq!(rig.play(-whole::EACH), want);
            rig.film = b"no film at all, but long enough to be looked at";
            assert_eq!(rig.open(Turn::Upright), Reply::Refused(Why::Kind));
            assert_eq!(rig.call(Op::Fetch), Reply::Closed);
            rig.film = film;
        }
        assert_eq!(rig.guard.refused, 0);
        assert_eq!(rig.unit.port().oddity, None);
        assert!(
            rig.unit.port().memory[..BEFORE].iter().all(|&b| b == 0x5A),
            "nothing drawn before its frames"
        );
    }
}

#[test]
fn a_seek_turns_the_film_and_back() {
    let mut rig = Rig::new(whole::MP4, 6);
    let want = whole::straight(whole::MP4);
    let _ = rig.open(Turn::Upright);
    for turn in [Turn::Left, Turn::Upright] {
        let time = 20 * whole::EACH;
        let Reply::Sought(Some(to)) = rig.call(Op::Seek { time, turn }) else {
            panic!("no seek");
        };
        assert!(to <= time);
        let shown = rig.play(time);
        assert_eq!(shown[0].0, time);
        assert_eq!(shown[0].1 == want[20], turn == Turn::Upright);
        assert_eq!(shown.len(), 30);
    }
    assert_eq!(rig.guard.refused, 0);
}

/// The sound's whole stream, as the Music player gets it.
fn stream(film: &'static [u8]) -> Vec<u8> {
    let mut rig = Rig::new(film, 6);
    let _ = rig.open(Turn::Upright);
    let (mut out, mut now) = (Vec::new(), 0);
    loop {
        let _ = rig.call(Op::Fetch);
        let _ = rig.call(Op::Turn { now, draw: true });
        now += whole::EACH;
        let Reply::Sound { len, over, .. } = rig.call(Op::Sound) else {
            panic!("no sound");
        };
        out.extend_from_slice(&rig.mail.borrow()[mail::OUT..][..len as usize]);
        if over {
            return out;
        }
    }
}

#[test]
fn the_sound_is_a_stream_the_music_player_reads() {
    // MP3 as it is.
    let s = stream(whole::AVI);
    let h = rp_mp3::Header::parse(s[..4].try_into().unwrap()).expect("a frame");
    assert_eq!(h.rate, 44_100);
    // AAC in ADTS frames, one after the other to the end.
    let s = stream(whole::MP4);
    let (mut at, mut frames) = (0, 0);
    while at < s.len() {
        let (c, _, len) = rp_aac::adts(&s[at..]).expect("a frame");
        assert_eq!((c.rate, c.channels), (44_100, 1));
        at += len;
        frames += 1;
    }
    assert!(at == s.len() && frames > 80, "{frames}");
}

#[test]
fn a_wav_header_says_what_it_should() {
    let h = wav(48_000, 2);
    assert_eq!(&h[8..16], b"WAVEfmt ");
    assert_eq!((h[16], h[20], h[22], h[32], h[34]), (16, 1, 2, 4, 16));
    assert_eq!(h[24..28], 48_000_u32.to_le_bytes());
    assert_eq!(h[28..32], 192_000_u32.to_le_bytes());
    assert_eq!(&h[36..40], b"data");
}

/// Every request a program that has been taken over might make.
#[test]
fn nothing_outside_the_film_can_be_asked_of_the_decoder() {
    let mut rig = Rig::new(whole::AVI, 5);
    let mail = rig.mail;
    let vram = rig.unit.port().memory.len();
    let mut ask = |op: u32, w: [u32; 3], words: &[u32]| {
        put_words(&mut mail.borrow_mut()[..], mail::OUT, words);
        Desk {
            guard: &mut rig.guard,
            unit: Some(&mut rig.unit),
            file: None,
            buffer: &mut rig.buffer,
            vram,
        }
        .answer(&mut { mail }, op, w)
    };
    let size = 96 | 80 << 16;
    let good = 1 << 8 | 2 << 16;
    // A frame that isn't one of the film's; bigger than its frames; none.
    for (frames, size) in [
        (5, size),
        (good | 9 << 8, size),
        (good | 1 << 24, size),
        (good, 640 | 480 << 16),
        (good, 0),
        // Drawn over the picture it is read from.
        (0, size),
    ] {
        assert!(ask(want::BEGIN, [frames, size, 0], &[]) & FAULT != 0);
    }
    assert_eq!(ask(want::BEGIN, [good, size, 0], &[]), 0);
    let one = |w: u32, queue: u32| [queue << 16 | 1, w];
    for w in [
        mc::position(6, 0, false),
        mc::position(0, 5, true),
        mc::END_FRAME,
        mc::position(0, 0, false) | 1,
        0x2000_0000,
        0x1000_0100,
    ] {
        assert!(
            ask(want::WORDS, [2, 0, 0], &one(w, 0)) & FAULT != 0,
            "{w:#x}"
        );
    }
    assert!(ask(want::WORDS, [2, 0, 0], &one(mc::scan(1), 1)) & FAULT != 0);
    assert!(ask(want::WORDS, [2, 0, 0], &one(0, 2)) & FAULT != 0);
    // A run longer than what was handed over, a block longer than one.
    assert!(ask(want::WORDS, [2, 0, 0], &[9, 0]) & FAULT != 0);
    assert!(ask(want::WORDS, [BLOCK as u32 + 1, 0, 0], &[]) & FAULT != 0);
    // The file from the thread that draws.
    assert_eq!(ask(want::READ, [0, 0, 16], &[]), 1);
    assert!(ask(77, [0; 3], &[]) & FAULT != 0);
    for w in mc::predicted(5, 4, mc::FLAG6, (1, 1), (0, 0))
        .into_iter()
        .chain(mc::intra(5, 4))
    {
        assert!(rig.guard.command(w), "{w:#x}");
    }
}

#[test]
fn what_crosses_comes_back_as_it_was() {
    for op in [
        Op::Open {
            len: 5 << 33 | 7,
            frames: 6,
            each: 460_800,
            turn: Turn::Left,
        },
        Op::Fetch,
        Op::Turn {
            now: -40_000,
            draw: true,
        },
        Op::Sound,
        Op::Seek {
            time: 1 << 40,
            turn: Turn::Right,
        },
        Op::Close,
    ] {
        assert_eq!(Op::from_words(op.to_words()), Some(op));
    }
    for why in [
        Why::Kind,
        Why::Read,
        Why::Broken,
        Why::NoVideo,
        Why::Coding(*b"H264"),
        Why::Interlaced,
        Why::Advanced,
        Why::Size,
        Why::Unit,
    ] {
        assert_eq!(Why::from_words(why.to_words()), why);
    }
    let turned = Reply::Turned(Turned {
        shown: Some((4, -1)),
        next: Some(1 << 35),
        busy: true,
        size: (640, 480),
        pixel: (12, 11),
        ..Turned::default()
    });
    let w = turned.to_words();
    assert_eq!(Reply::from_words(&w, 5), Some(turned));
    // A frame the film doesn't have; more sound than there is room for.
    assert_eq!(Reply::from_words(&w, 4), None);
    let much = Reply::Sound {
        len: OUT as u32 + 1,
        time: 0,
        over: false,
    };
    assert_eq!(Reply::from_words(&much.to_words(), 5), None);
}
