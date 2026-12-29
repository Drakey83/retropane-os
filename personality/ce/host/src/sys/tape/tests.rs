//! A program recorded, and its recording played: the same frames, pictures
//! and sound, at the same times.

use super::super::Cx;
use super::super::desk::desk;
use super::super::pretend::Pretend;
use super::play::{Bad, Event, play};
use super::*;
use rp_ce_api::Dll::{Coredll, Gles};
use std::{vec, vec::Vec};

fn recorded(p: &Pretend) {
    let t = Tape::new(p);
    desk(&Cx::new(p, 0), |d| d.tape = Some(Box::new(t)));
}

fn taken(p: &Pretend) -> Vec<u8> {
    desk(&Cx::new(p, 0), |d| d.tape.as_mut().unwrap().take())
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
    let from = p.put(&vec![7; 128 * 128 * 2]);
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

fn drawn_again(p: &Pretend) {
    let from = p.frames.borrow().len();
    p.ask(Gles, "glDrawArrays", &[4, 0, 24]);
    p.ask(Gles, "eglSwapBuffers", &[1, 1]);
    let (n, words) = (taken(p).len(), p.frames.borrow()[from].len() * 4);
    assert!(n < 40 && words > 500, "{n} bytes for {words}");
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
