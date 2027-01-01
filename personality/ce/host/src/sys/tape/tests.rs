//! A program recorded, and its recording played: the same frames, pictures
//! and sound, at the same times.

use super::super::Cx;
use super::super::desk::desk;
use super::super::pretend::Pretend;
use super::play::{Bad, Event, play};
use super::*;
use rp_ce_api::Dll::{self, Coredll, Gles};
use std::{vec, vec::Vec};

fn recorded(p: &Pretend) {
    let t = Tape::new(p);
    desk(&Cx::new(p, 0), |d| d.tape = Some(Box::new(t)));
}

fn taken(p: &Pretend) -> Vec<u8> {
    desk(&Cx::new(p, 0), |d| d.tape.as_mut().unwrap().take(0))
}

fn played(tape: &[u8]) -> Vec<(u32, Event)> {
    let mut all = vec![];
    play(tape, &mut |t, e| all.push((t, e))).unwrap();
    all
}

const ONE: u32 = 1 << 16;

/// A wall of 24 corners, its texture, and `n` frames of it as it turns.
fn drawn(p: &Pretend, n: u32) {
    let gl = |name: &str, a: &[u32]| p.ask(Gles, name, a);
    gl("eglCreateContext", &[1, 1, 0, 0]);
    let texels: Vec<u8> = (0..16 * 16 * 2).map(|k| (k * 7) as u8).collect();
    gl("glBindTexture", &[0xDE1, 5]);
    let from = p.put(&texels);
    gl(
        "glTexImage2D",
        &[0xDE1, 0, 0x1907, 16, 16, 0, 0x1907, 0x8363, from],
    );
    gl("glEnable", &[0xDE1]);
    let corners: Vec<u8> = (0..24u32)
        .flat_map(|k| [k % 5 * ONE / 8, k % 7 * ONE / 9, k * ONE / 99])
        .flat_map(u32::to_le_bytes)
        .collect();
    gl("glEnableClientState", &[0x8074]);
    gl("glVertexPointer", &[3, 0x140C, 0, p.put(&corners)]);
    for k in 0..n {
        gl("glClear", &[0x4100]);
        gl("glRotatex", &[k * ONE, 0, ONE, 0]);
        gl("glDrawArrays", &[4, 0, 24]);
        gl("eglSwapBuffers", &[1, 1]);
        p.clock.set(p.clock.get() + 33);
    }
}

#[test]
fn a_piece_goes_to_the_card_once_the_tape_holds_one() {
    let p = Pretend::new();
    recorded(&p);
    p.ask(Gles, "eglCreateContext", &[1, 1, 0, 0]);
    p.ask(Gles, "glClear", &[0x4100]);
    assert_eq!(p.reels.get(), 0, "a few bytes wait");
    let texels = (0..128 * 128 * 2u32).map(|k| ((k * k) >> 7) as u8);
    let from = p.put(&texels.collect::<Vec<_>>());
    p.ask(Gles, "glBindTexture", &[0xDE1, 5]);
    let tex = [0xDE1, 0, 0x1907, 128, 128, 0, 0x1907, 0x8363, from];
    p.ask(Gles, "glTexImage2D", &tex);
    assert_eq!(p.reels.get(), 1, "asked for as its call is done");
}

#[test]
fn a_3d_program_s_recording_draws_the_same_frames() {
    let p = Pretend::new();
    recorded(&p);
    drawn(&p, 10);
    let tape = taken(&p);
    let got = played(&tape);
    let frames: Vec<_> = got
        .iter()
        .filter_map(|(t, e)| match e {
            Event::Frame(w) => Some((*t, w.clone())),
            _ => None,
        })
        .collect();
    let want: Vec<_> = (0..).step_by(33).zip(p.frames.borrow().clone()).collect();
    assert_eq!(frames.len(), 10);
    assert!(frames == want, "the frames' words, and when");
    let texels: Vec<_> = got
        .into_iter()
        .filter_map(|(_, e)| match e {
            Event::Texels(at, t) => Some((at, t)),
            _ => None,
        })
        .collect();
    assert_eq!(texels, *p.texels.borrow());
    // each frame after the first is its calls' arguments alone: the corners
    // (288 bytes) and the words given to the chip (more) aren't there
    drawn_again(&p);
}

/// Quake 3 asks for the screen's own memory too: its video stood still from
/// its first frame, a read in the call that shows one being on the tape.
#[test]
fn a_3d_program_that_has_the_screen_s_memory_plays_whole() {
    let p = Pretend::new();
    recorded(&p);
    p.ask(Dll::Gx, "?GXOpenDisplay@@YAHPAUHWND__@@K@Z", &[0, 1]);
    p.ask(Dll::Gx, "?GXBeginDraw@@YAPAXXZ", &[]);
    drawn(&p, 10);
    let got = played(&taken(&p));
    let frames = got.iter().filter(|e| matches!(e.1, Event::Frame(_)));
    assert_eq!(frames.count(), 10);
}

fn drawn_again(p: &Pretend) {
    let from = p.frames.borrow().len();
    p.ask(Gles, "glDrawArrays", &[4, 0, 24]);
    p.ask(Gles, "eglSwapBuffers", &[1, 1]);
    let (n, words) = (taken(p).len(), p.frames.borrow()[from].len() * 4);
    assert!(n < 40 && words > 500, "{n} bytes for {words}");
}

/// The counter's number is on the tape, its tag is the PC's to draw (R1487).
#[test]
fn a_recording_has_the_counter_s_number() {
    let p = Pretend::new();
    recorded(&p);
    taped(&p, None, |m| {
        m.counted(23);
        0
    });
    let got = played(&taken(&p));
    assert!(
        got.iter()
            .any(|e| e.1 == Event::Count(23, p.fps_left(), p.way()))
    );
}

#[test]
fn a_2d_program_s_recording_shows_the_same_pictures() {
    let p = Pretend::new();
    recorded(&p);
    let s = Screen {
        at: p.room(100 * 70 * 2),
        w: 100,
        h: 70,
    };
    let whole = Rect::new(0, 0, 100, 70);
    let mut want = vec![0u16; 7000];
    let mut put = |x: usize, y: usize, c: u16| {
        want[y * 100 + x] = c;
        p.write(s.at + 2 * (y * 100 + x) as u32, &c.to_le_bytes());
        want.clone()
    };
    let show = |part| {
        taped(&p, None, |m| {
            m.show(s, part);
            m.seen();
            0
        })
    };
    let one = put(3, 2, 77);
    show(whole);
    taken(&p);
    // (a tape's pieces go together)
    let two = put(99, 69, 88);
    show(whole);
    // one square changed: the last, 4 across and 6 down
    let n = taken(&p).len();
    assert_eq!(n, 1 + 3 + 1 + 4 * 6 * 2);
    show(whole);
    assert_eq!(taken(&p), [], "nothing changed, nothing kept");
    // it all again, on one tape
    recorded(&p);
    p.write(s.at + 2 * 6999, &[0, 0]);
    show(whole);
    p.clock.set(p.clock.get() + 500);
    p.write(s.at + 2 * 6999, &88u16.to_le_bytes());
    show(Rect::new(90, 60, 100, 70));
    assert_eq!(
        played(&taken(&p)),
        [
            (0, Event::Picture(100, one)),
            (500, Event::Picture(100, two))
        ]
    );
}

#[test]
fn its_sound_and_its_questions_are_there_too() {
    let p = Pretend::new();
    recorded(&p);
    let rows: Vec<u16> = (0..480).collect();
    taped(&p, None, |m| {
        let v = m.voice(22_050, 1).unwrap();
        m.voice_loud(v, 9000);
        m.say(v, &[1, -2, 300]);
        m.voice_hold(v, true);
        m.nap(40);
        m.over(639, &rows);
        m.front(true);
        m.voice_end(v);
        0
    });
    let tape = taken(&p);
    let all = [
        (
            0,
            Event::Voice {
                v: 0,
                rate: 22_050,
                channels: 1,
            },
        ),
        (0, Event::Loud(0, 9000)),
        (0, Event::Say(0, vec![1, -2, 300])),
        (0, Event::Hold(0, true)),
        (40, Event::Row(639, rows)),
        (40, Event::Front(true)),
        (40, Event::Over(0)),
    ];
    assert_eq!(played(&tape), all);
    // cut short: all before the cut, and where it was
    let mut n = 0;
    let r = play(&tape[..tape.len() - 1], &mut |_, _| n += 1);
    assert_eq!((r, n), (Err(Bad(tape.len() - 1)), 6));
    assert_eq!(play(b"RPOP\x01", &mut |_, _| {}), Err(Bad(0)));
    // a program that is not recorded goes on as it did
    desk(&Cx::new(&p, 0), |d| d.tape = None);
    p.ask(Coredll, "GetSystemMetrics", &[0]);
}

/// A packed sheet's frames recorded by the X51v's build or by the
/// emulator's, which unpacks it here: the PC plays either.
#[test]
fn a_packed_sheet_plays_as_the_build_that_recorded_it_read_it() {
    for model in [false, true] {
        let p = Pretend::new();
        desk(&Cx::new(&p, 0), |d| d.for_the_model = Some(model));
        recorded(&p);
        let mut tape = taken(&p);
        // (the header's last number: this build is neither's by itself)
        *tape.last_mut().unwrap() = model.into();
        let gl = |name: &str, a: &[u32]| p.ask(Gles, name, a);
        gl("eglCreateContext", &[1, 1, 0, 0]);
        let sheet: Vec<u8> = (0..64 * 64 / 2).map(|k| (k * 11) as u8).collect();
        let from = p.put(&sheet);
        for name in 1..4 {
            gl("glBindTexture", &[0xDE1, name]);
            let n = sheet.len() as u32;
            gl(
                "glCompressedTexImage2D",
                &[0xDE1, 0, 0x8C00, 64, 64, 0, n, from],
            );
        }
        // (a smaller picture with no place: read before that is known by the
        // build that unpacks it, never by the other)
        gl("glBindTexture", &[0xDE1, 9]);
        gl(
            "glCompressedTexImage2D",
            &[0xDE1, 1, 0x8C00, 32, 32, 0, 512, from],
        );
        gl("eglSwapBuffers", &[1, 1]);
        let head = tape.len();
        tape.extend(taken(&p));
        let all = played(&tape);
        let texels = all.iter().filter(|(_, e)| matches!(e, Event::Texels(..)));
        assert!(texels.count() >= 3, "{model}");
        // told it was the other's, it isn't the same call any more
        tape[head - 1] ^= 1;
        assert!(play(&tape, &mut |_, _| {}).is_err(), "{model}");
    }
}

std::thread_local! {
    /// What a recording played here reads, told once more: [`the_same_shorter`].
    pub static AGAIN: std::cell::RefCell<Option<rp_ce_tape::Seen>> =
        const { std::cell::RefCell::new(None) };
}

/// A recording of the X51v's (`RP_TAPE`, by hand) as this recorder would
/// have it: its 3D calls' bytes as they are and packed, then as they'd be.
/// What the sound's own thread gives the mixer after the program's call is as
/// much a part of it: the whole of a long buffer is heard in the video.
#[test]
fn all_that_is_heard_is_recorded_not_only_what_the_call_gave() {
    let p = Pretend::new();
    recorded(&p);
    let format = p.room(18);
    p.write_words(format, &[1 | 2 << 16, 22_050, 88_200, 4 | 16 << 16]);
    let to = p.room(4);
    let open = [to, u32::MAX, format, 0, 0, 0];
    assert_eq!(p.ask(Coredll, "waveOutOpen", &open), 0);
    let h = p.word(to);
    let all: Vec<i16> = (0..9000).collect();
    let bytes: Vec<u8> = all.iter().flat_map(|s| s.to_le_bytes()).collect();
    let (data, header) = (p.put(&bytes), p.room(32));
    p.write_words(header, &[data, bytes.len() as u32, 0, 0, 0, 0, 0, 0]);
    for name in ["waveOutPrepareHeader", "waveOutWrite"] {
        assert_eq!(p.ask(Coredll, name, &[h, header, 32]), 0);
    }
    let reels = p.reels.get();
    for _ in 0..5 {
        p.clock.set(p.clock.get() + 40);
        p.voices.borrow_mut()[0].room += 700;
        super::super::wave::round(&Cx::new(&p, 0));
    }
    assert_eq!(p.voices.borrow()[0].samples, all, "heard");
    assert_eq!(
        p.reels.get(),
        reels,
        "the card waits for the program's call"
    );
    let said: Vec<(u32, Vec<i16>)> = played(&taken(&p))
        .into_iter()
        .filter_map(|(t, e)| match e {
            Event::Say(_, s) => Some((t, s)),
            _ => None,
        })
        .collect();
    let whole: Vec<i16> = said.iter().flat_map(|s| s.1.iter().copied()).collect();
    assert_eq!(whole, all, "recorded");
    assert!(said.last().unwrap().0 >= 200, "and when it was heard");
}

/// What a recording holds of a program's sound: a video without any is then
/// known for the program's own silence, or for the recorder's fault.
#[test]
#[ignore = "by hand, with recordings (RP_TAPES, a ; between two)"]
fn the_sound_in_it() {
    for path in std::env::var("RP_TAPES").unwrap().split(';') {
        let file = std::fs::read(path).unwrap();
        let tape = reel::tape_of(&file).unwrap();
        let (mut voices, mut held, mut peak, mut end) = (vec![], vec![], 0, 0);
        // samples given in each ten seconds
        let mut when = std::collections::BTreeMap::new();
        let whole = play(&tape, &mut |t, e| {
            end = t;
            match e {
                Event::Voice { rate, channels, .. } => voices.push((t, rate, channels)),
                Event::Say(_, s) => {
                    *when.entry(t / 10_000).or_insert(0) += s.len();
                    peak = s
                        .iter()
                        .map(|s| s.unsigned_abs())
                        .max()
                        .unwrap_or(0)
                        .max(peak);
                }
                Event::Hold(_, still) => held.push((t, still)),
                Event::Over(_) => held.push((t, false)),
                _ => {}
            }
        });
        if let Err(Bad(at)) = whole {
            let near = &tape[at.saturating_sub(48)..(at + 48).min(tape.len())];
            println!("breaks at {at}: {near:02x?}");
        }
        let name = path.rsplit('-').next().unwrap_or(path);
        println!(
            "{name}: {whole:?}, {} bytes, {end} ms, voices {voices:?}, peak {peak}, held {held:?}, {when:?}",
            tape.len()
        );
    }
}

/// How often a program's sound ran dry: what it gave against what was
/// played since, each voice by itself.
#[test]
#[ignore = "by hand, with recordings (RP_TAPES, a ; between two)"]
fn how_often_its_sound_ran_dry() {
    for path in std::env::var("RP_TAPES").unwrap().split(';') {
        let file = std::fs::read(path).unwrap();
        let tape = reel::tape_of(&file).unwrap();
        // voice: rate, channels, the time what it has ends, us
        let mut voices: Vec<(u32, u32, u32, u64)> = vec![];
        let (mut dry, mut dry_ms, mut gives, mut frames, mut last, mut gaps) =
            (0, 0, 0, vec![], 0, vec![]);
        let r = play(&tape, &mut |t, e| match e {
            Event::Voice { v, rate, channels } => {
                voices.retain(|k| k.0 != v);
                voices.push((v, rate, channels, 0));
                std::println!("{t} ms: voice {v}, {rate} Hz, {channels} channels");
            }
            Event::Say(v, s) => {
                let Some(k) = voices.iter_mut().find(|k| k.0 == v) else {
                    return;
                };
                let now = u64::from(t) * 1000;
                if k.3 > 0 && now > k.3 + 2000 {
                    dry += 1;
                    dry_ms += (now - k.3) / 1000;
                    gaps.push(((now - k.3) / 1000) as u32);
                }
                gives += 1;
                if let Some(to) = std::env::var_os("RP_SAMPLES") {
                    use std::io::Write as _;
                    let f = std::fs::OpenOptions::new()
                        .append(true)
                        .create(true)
                        .open(to);
                    let mut b = vec![];
                    b.extend_from_slice(&t.to_le_bytes());
                    b.extend_from_slice(&(s.len() as u32).to_le_bytes());
                    b.extend(s.iter().flat_map(|s| s.to_le_bytes()));
                    f.unwrap().write_all(&b).unwrap();
                }
                let us = s.len() as u64 * 1_000_000 / u64::from(k.1 * k.2);
                k.3 = k.3.max(now) + us;
            }
            Event::Frame(_) => {
                frames.push(t - last);
                last = t;
            }
            _ => {}
        });
        let end = last;
        frames.sort_unstable();
        gaps.sort_unstable();
        let of = |v: &[u32], p: usize| v.get(v.len() * p / 100).copied().unwrap_or(0);
        std::println!(
            "{path}: {gives} pieces to {end} ms; dry {dry} times, {dry_ms} ms in all, half of them over {} ms, a tenth over {}; frames {}: half over {} ms, a tenth over {}; {r:?}",
            of(&gaps, 50),
            of(&gaps, 90),
            frames.len(),
            of(&frames, 50),
            of(&frames, 90)
        );
    }
}

/// What the 3D calls of a recording cost: for each function its calls, the
/// bytes they left on the tape, the bytes looked at for them, and of those
/// the ones that were the same as some time before.
#[derive(Default)]
pub(super) struct Spent {
    now: usize,
    of: std::collections::BTreeMap<usize, [u64; 4]>,
    had: std::collections::HashSet<Vec<u8>>,
    sizes: std::collections::BTreeMap<(usize, usize), [u64; 3]>,
    on: bool,
}

impl Spent {
    pub fn call(&mut self, which: usize, bytes: usize) {
        self.now = which;
        let o = self.of.entry(which).or_default();
        o[0] += 1;
        o[1] += bytes as u64;
    }
    pub fn read(&mut self, b: &[u8]) {
        if self.on {
            let k = b.len().checked_ilog2().unwrap_or(0) as usize;
            let known = b.len() >= LONG && self.had.contains(b);
            let o = self.sizes.entry((self.now, k)).or_default();
            o[0] += 1;
            o[1] += b.len() as u64;
            o[2] += u64::from(known);
        }
        if self.on && b.len() >= LONG {
            let o = self.of.entry(self.now).or_default();
            o[2] += b.len() as u64;
            if !self.had.insert(b.to_vec()) {
                o[3] += b.len() as u64;
            }
        }
    }
}

std::thread_local! {
    pub(super) static SPENT: core::cell::RefCell<Spent> = core::cell::RefCell::default();
}

#[test]
#[ignore = "by hand, with recordings (RP_TAPES, a ; between two)"]
fn what_its_calls_cost() {
    for path in std::env::var("RP_TAPES").unwrap().split(';') {
        let file = std::fs::read(path).unwrap();
        let tape = reel::tape_of(&file).unwrap();
        SPENT.with(|s| {
            *s.borrow_mut() = Spent {
                on: true,
                ..Spent::default()
            }
        });
        let (mut frames, mut end) = (0, 0);
        let r = play(&tape, &mut |t, e| {
            end = t;
            frames += u32::from(matches!(e, Event::Frame(_)));
        });
        std::println!(
            "{path}: {} bytes, {frames} frames, {end} ms, {r:?}",
            tape.len()
        );
        let s = SPENT.with(core::cell::RefCell::take);
        for ((which, k), [n, bytes, known]) in s.sizes {
            if bytes > 400_000 {
                std::println!(
                    "  function {which}, reads of {} bytes on: {n}, {bytes} bytes, {known} known",
                    1 << k
                );
            }
        }
        let mut all: Vec<_> = s.of.into_iter().collect();
        all.sort_by_key(|(_, o)| core::cmp::Reverse(o[1].max(o[2])));
        for (which, [calls, left, looked, same]) in all.into_iter().take(9) {
            std::println!(
                "  function {which}: {calls} calls, {left} bytes on the tape, {looked} looked at, {same} of them known"
            );
        }
    }
}

#[test]
#[ignore = "by hand, with a recording"]
fn the_same_shorter() {
    let file = std::fs::read(std::env::var("RP_TAPE").unwrap()).unwrap();
    let tape = reel::tape_of(&file).unwrap();
    AGAIN.set(Some(rp_ce_tape::Seen::new()));
    let (mut packer, mut packed) = (pack::Packer::new(), vec![]);
    let (mut frames, bytes, mut all, mut texels) = (0, 0, vec![], 0);
    let end = play(&tape, &mut |t, e| {
        if let Event::Texels(_, t) = &e {
            texels += 2 * t.len();
        }
        if matches!(e, Event::Frame(_)) {
            frames += 1;
            AGAIN.with(|a| {
                let mut a = a.borrow_mut();
                all.append(&mut a.as_mut().unwrap().got);
            });
            if frames % 32 == 0 {
                for run in all.chunks(pack::RUN) {
                    packer.run(run, &mut packed);
                }
                std::println!(
                    "{t} ms, frame {frames}: {} bytes, {} packed a frame; texels so far {texels}",
                    (all.len() - bytes) / 32,
                    packed.len() / 32
                );
                all.clear();
                packed.clear();
            }
        }
    });
    std::println!("{end:?}");
}
