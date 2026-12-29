use rp_capture::{Recorder, Sink, Space};
use rp_draw::{Cmd, Rect};

use super::*;
use crate::capture::{new_pics, play};

struct File(Vec<u8>);
impl Sink for File {
    fn put(&mut self, b: &[u8]) {
        self.0.extend_from_slice(b);
    }
}

fn planes() -> Vec<u8> {
    let w = rp_today::W;
    (0..rp_today::WALLPAPER_BYTES)
        .map(|i| ((i % w) * 3 + (i / w) * 5) as u8)
        .collect()
}

/// The wallpaper as the X51v's stream has it: squeezed parts.
fn wall(rec: &mut Recorder<'_>, planes: &[u8], file: &mut File) {
    let parts = planes.chunks(rp_capture::PIC_PART);
    let last = parts.len() - 1;
    for (k, p) in parts.enumerate() {
        let how = WALL_SQUEEZED | if k == last { WALL_LAST } else { 0 };
        let mut head = vec![how];
        head.extend(((k * rp_capture::PIC_PART) as u32).to_le_bytes());
        head.extend((p.len() as u16).to_le_bytes());
        rec.event_squeezed(0, event::WALL_PART, &head, p, file);
    }
}

fn fill(c: u32) -> Frame {
    let mut f = Frame::new();
    f.damage(Rect::new(0, 0, 480, 640));
    f.push(Cmd::Fill {
        r: Rect::new(0, 0, 480, 640),
        color: c,
    });
    f
}

/// Cut anywhere, the stream ends on the very screen a recording of the same
/// frames ends on, a picture that comes after its frame drawn in when it
/// comes, though no frame follows it.
#[test]
fn a_stream_cut_anywhere_shows_what_its_recording_does() {
    let store = new_pics();
    let pic = store.alloc(128, 96).unwrap();
    let mut x = 0x1234_5678u32;
    store.write(pic, |px| {
        for p in px.iter_mut() {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            *p = 0xFF00_FF00 | (x & 0x00FF_00FF);
        }
    });
    let words = |p, f: &mut dyn FnMut(&[u32])| store.read(p, |w| f(w)).is_some();
    let planes = planes();
    let mut file = File(Vec::new());
    let mut space = Space::new();
    let mut rec = Recorder::new(space.room(), b"t", 0, &mut file).unwrap();
    wall(&mut rec, &planes, &mut file);
    rec.at_once();
    rec.frame(1, &fill(0xFF20_4060), 0..0, &words, &mut file);
    let mut f = fill(0xFF60_2010);
    f.push(Cmd::Pic { x: 40, y: 8, pic });
    rec.frame(40, &f, 0..0, &words, &mut file);
    assert!(rec.owes(), "the picture goes after its frame");
    let early = file.0.len();
    while rec.owes() {
        rec.catch_up(&words, &mut file);
    }
    let green = |s: &[u8]| s[(12 * 480 + 50) * 3 + 1];

    let mut show = Show::new(new_pics());
    show.feed(&file.0[..early]).unwrap();
    assert!(green(&show.take().expect("the frame")) < 60, "not here yet");
    let mut step = 1;
    for b in file.0[early..].chunks(701) {
        // (in uneven pieces)
        let (a, c) = b.split_at(step.min(b.len()));
        show.feed(a).unwrap();
        show.feed(c).unwrap();
        step = step % 97 + 7;
    }
    let live = show.take().expect("drawn again with its picture");
    assert!(green(&live) > 240);
    assert!(show.take().is_none(), "said once");

    rec.end(100, &mut file);
    let mut last = Vec::new();
    play(&file.0, Some(&planes), new_pics(), &mut |_, s| last = s).unwrap();
    assert!(live == last, "pixel for pixel");
}

/// A look's fade ends by the stream's own clock: the X51v says nothing more
/// once its screen stands still.
#[test]
fn a_fade_ends_though_nothing_more_comes() {
    let words = |_, _: &mut dyn FnMut(&[u32])| true;
    let mut file = File(Vec::new());
    let mut space = Space::new();
    let mut rec = Recorder::new(space.room(), b"t", 0, &mut file).unwrap();
    wall(&mut rec, &planes(), &mut file);
    rec.at_once();
    rec.frame(1, &fill(0xFFFF_0000), 0..0, &words, &mut file);
    rec.event(10, event::FADE, &[], &mut file);
    rec.frame(11, &fill(0xFF00_00FF), 0..0, &words, &mut file);
    let mut show = Show::new(new_pics());
    show.feed(&file.0).unwrap();
    let old = show.take().unwrap();
    assert!(old[0] > 240 && old[2] < 10, "the old look first");
    std::thread::sleep(std::time::Duration::from_millis(
        u64::from(rp_graphics::FADE_US) / 1000 + 50,
    ));
    show.idle();
    let new = show.take().unwrap();
    assert!(new[0] < 10 && new[2] > 240, "the new one whole");
}

#[test]
fn what_is_no_stream_of_ours_is_refused() {
    let mut show = Show::new(new_pics());
    assert!(show.feed(b"RP").is_ok(), "not all here yet");
    assert!(show.feed(b"XXXXXXXX").is_err());
}
