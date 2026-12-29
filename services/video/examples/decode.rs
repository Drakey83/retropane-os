//! `decode <film> <out.yuv> [even]`: every picture of a film as the chip's twin
//! draws it, planar 4:2:0 in display order, to compare with FFmpeg's own
//! (`tools/video/compare.py`).

use std::io::Write;

use rp_drv_mved::{Frame420, twin::Twin, unit::Unit};
use rp_mpeg4::Kind;
use rp_video::{
    ahead::{Ahead, Fetch},
    clip::{Clip, ROOM as CLIP_ROOM, Source, Stream},
    draw::{Frames, SUM, add},
    parse::Decoder,
};

struct File(Vec<u8>);

/// The unit, the frames' layout and the memory's length.
type Chip = (Unit<Twin<Vec<u8>>>, Frame420, usize);

impl Source for File {
    fn read(&mut self, at: u64, out: &mut [u8]) -> bool {
        let at = at as usize;
        match self.0.get(at..at + out.len()) {
            Some(b) => {
                out.copy_from_slice(b);
                true
            }
            None => false,
        }
    }
    fn len(&self) -> u64 {
        self.0.len() as u64
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let (Some(film), Some(out)) = (args.next(), args.next()) else {
        panic!("decode <film> <out.yuv>");
    };
    // As FFmpeg rounds, to compare with it; else as the chip does.
    let even = args.next().is_some_and(|a| a == "even");
    let mut file = File(std::fs::read(film).expect("the film"));
    let mut room = vec![0; CLIP_ROOM];
    let mut clip = Clip::open(&mut file, &mut room).unwrap_or_else(|e| panic!("{e:?}"));
    eprintln!(
        "video {:?}, sound {:?} {} Hz x {}, {} ms, {} us a picture",
        clip.video,
        clip.sound,
        clip.rate,
        clip.channels,
        clip.length / 1000,
        clip.each
    );
    let mut out = std::io::BufWriter::new(std::fs::File::create(out).expect("the output"));
    let mut decoder = Box::new(Decoder::new());
    let setup = clip.video_setup().to_vec();
    decoder
        .begin(clip.video, clip.size, &setup)
        .expect("the description");
    let mut work = vec![0xEE; decoder.work()];
    let mut unit: Option<Chip> = None;
    let (mut past, mut future, mut have) = (0, 1, false);
    let (mut kinds, mut concealed, mut words) = ([0; 3], 0, 0);
    let mut save = |m: &[u8], f: &Frame420, at: usize, (w, h): (usize, usize)| {
        let s = f.stride as usize;
        for y in 0..h {
            out.write_all(&m[at + y * s..][..w]).unwrap();
        }
        for half in [0, s / 2] {
            for y in 0..h / 2 {
                out.write_all(&m[at + f.chroma() + y * s + half..][..w / 2])
                    .unwrap();
            }
        }
    };
    let mut size = (0, 0);
    let mut sum = SUM;
    // As the player reads it: a program stream's pictures joined.
    let mut room = vec![0; 2 << 20];
    let mut ahead = Ahead::new(&mut room);
    loop {
        while ahead.peek(Stream::Sound, 0).is_some() {
            ahead.used(Stream::Sound);
        }
        let Some((_, data)) = ahead.peek(Stream::Video, 0) else {
            if ahead.fetch(&mut clip, &mut file) == Fetch::End
                && ahead.peek(Stream::Video, 0).is_none()
            {
                break;
            }
            continue;
        };
        let data = data.to_vec();
        ahead.used(Stream::Video);
        let mut from = 0;
        while let Some(vop) = decoder.find(&data, &mut from).expect("a picture") {
            let vol = decoder.shape().unwrap();
            size = (vol.width.into(), vol.height.into());
            let (unit, f, len) = unit.get_or_insert_with(|| {
                let (c, r) = vol.blocks;
                let f = Frame420::new(c as u32 * 16, r as u32 * 16).unwrap();
                let len = f.bytes() * 3;
                let mut twin = Twin::new(vec![0; len]);
                twin.textbook = even;
                (Unit::new(twin), f, len)
            });
            if !vop.coded {
                continue;
            }
            let anchor = vop.kind != Kind::B && !vop.spare;
            if have && (anchor || vop.spare) {
                save(&unit.port().memory, f, future * f.bytes(), size);
                have = false;
            }
            if anchor {
                (past, future) = (future, past);
                have = true;
            }
            let slot = if anchor { future } else { 2 };
            let at = |k: usize| k * f.bytes();
            // An anchor reads the one before it; its own frame is free.
            let frames = Frames {
                frame: *f,
                turn: rp_video::draw::Turn::Upright,
                out: at(slot),
                past: at(if vop.spare { future } else { past }),
                future: at(if anchor { past } else { future }),
            };
            let (report, _) = decoder
                .picture(unit, &data, &vop, &frames, *len, &mut work)
                .unwrap_or_else(|e| panic!("{e:?}"));
            unit.wait().unwrap();
            assert_eq!(unit.port().oddity, None, "the words are the chip's");
            sum = add(sum, &unit.port().memory[frames.out..][..f.bytes()]);
            kinds[vop.kind as usize] += 1;
            concealed += report.concealed;
            words += report.words;
            if !anchor {
                save(&unit.port().memory, f, at(2), size);
            }
        }
    }
    if let (true, Some((unit, f, _))) = (have, &mut unit) {
        save(&unit.port().memory, f, future * f.bytes(), size);
    }
    eprintln!(
        "{size:?}: {} I, {} P, {} B; {words} coefficients; {concealed} macroblocks concealed; sum 0x{sum:08x}",
        kinds[0], kinds[1], kinds[2]
    );
}
