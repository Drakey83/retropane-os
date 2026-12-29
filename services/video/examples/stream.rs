//! `stream <film.m1v or .m2v> <out.yuv> [even]`: `decode`, for MPEG-1 and
//! MPEG-2 pictures in a file of their own (ADR-0042 amendment A).

use std::io::Write;

use rp_drv_mved::{Frame420, twin::Twin, unit::Unit};
use rp_mpeg2::{Decoder, Kind};
use rp_video::draw::{Frames, Turn, drawn};

fn main() {
    let mut args = std::env::args().skip(1);
    let (Some(film), Some(out)) = (args.next(), args.next()) else {
        panic!("stream <film> <out.yuv>");
    };
    // As FFmpeg rounds, to compare with it; else as the chip does.
    let even = args.next().is_some_and(|a| a == "even");
    let data = std::fs::read(film).expect("the film");
    let mut out = std::io::BufWriter::new(std::fs::File::create(out).expect("the output"));
    let mut decoder = Decoder::new();
    let mut chip: Option<(Unit<Twin<Vec<u8>>>, Frame420)> = None;
    let mut size = (0, 0);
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
    let (mut past, mut future, mut have) = (0, 1, false);
    let (mut kinds, mut concealed, mut words) = ([0; 3], 0, 0);
    let mut from = 0;
    while let Some(p) = decoder.find(&data, &mut from).expect("a picture") {
        let s = *decoder.sequence().unwrap();
        size = (s.width.into(), s.height.into());
        let (unit, f) = chip.get_or_insert_with(|| {
            let (c, r) = s.size();
            let f = Frame420::new(c as u32 * 16, r as u32 * 16).unwrap();
            let mut twin = Twin::new(vec![0; f.bytes() * 3]);
            twin.textbook = even;
            (Unit::new(twin), f)
        });
        let anchor = p.kind != Kind::B;
        if anchor {
            if have {
                save(&unit.port().memory, f, future * f.bytes(), size);
            }
            (past, future, have) = (future, past, true);
        }
        let at = |k: usize| k * f.bytes();
        let frames = Frames {
            frame: *f,
            turn: Turn::Upright,
            out: at(if anchor { future } else { 2 }),
            past: at(past),
            future: at(if anchor { past } else { future }),
        };
        let (report, _) = drawn(unit, false, &frames, at(3), |to| {
            decoder.picture(&data, &p, to)
        })
        .unwrap_or_else(|e| panic!("{e:?}"));
        unit.wait().unwrap();
        assert_eq!(unit.port().oddity, None, "the words are the chip's");
        kinds[p.kind as usize] += 1;
        concealed += report.concealed;
        words += report.words;
        if !anchor {
            save(&unit.port().memory, f, at(2), size);
        }
    }
    if let Some((unit, f)) = &mut chip {
        save(&unit.port().memory, f, future * f.bytes(), size);
    }
    eprintln!(
        "{size:?}: {} I, {} P, {} B; {words} coefficients; {concealed} macroblocks concealed",
        kinds[0], kinds[1], kinds[2]
    );
}
