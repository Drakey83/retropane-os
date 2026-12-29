//! `wmv9 <film.wmv> <out.yuv>`: a film's pictures (`WMV3`) as the device
//! draws them (`paint`), in the order they are shown, planar 4:2:0, for
//! `tools/video/compare_wmv9.py` to hold against Windows' own decoder.

use rp_mpeg4::Kind;
use rp_wmv9::{
    Decoder, Stream,
    paint::{Canvas, Out, Painter, Stopped, room},
};

/// The rows of a picture, put together again.
struct Whole {
    planes: [Vec<u8>; 3],
}

impl Out for Whole {
    fn rows(&mut self, plane: usize, y: usize, wide: usize, pixels: &[u8]) -> Result<(), Stopped> {
        let p = &mut self.planes[plane];
        assert_eq!(p.len(), y * wide, "every row once, in order");
        p.extend_from_slice(pixels);
        Ok(())
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let (Some(film), Some(out)) = (args.next(), args.next()) else {
        panic!("wmv9 <film.wmv> <out.yuv>");
    };
    let bytes = std::fs::read(&film).expect("the film");
    let mut file: &[u8] = &bytes;
    let asf = rp_asf::Asf::open(&mut file).expect("a Windows Media file");
    let p = asf.pictures.expect("pictures");
    assert_eq!(&p.coding, b"WMV3", "not Windows Media Video 9");
    let stream = Stream::open(p.width as u16, p.height as u16, p.setup.bytes())
        .unwrap_or_else(|e| panic!("refused: {e:?}"));
    eprintln!("{stream:?}");
    let (cols, rows) = stream.size();
    // (nothing leaned on in it)
    let mut work = vec![0xEE; room(cols, rows).expect("a size that is drawn")];
    let mut canvas = Canvas::new();
    let mut decoder = Box::new(Decoder::new(stream));
    let mut made = Vec::new();
    let mut show = |f: &Whole| {
        for (k, p) in f.planes.iter().enumerate() {
            let half = |n: u16| usize::from(n).div_ceil(if k == 0 { 1 } else { 2 });
            let wide = cols * if k == 0 { 16 } else { 8 };
            for row in p.chunks(wide).take(half(stream.height)) {
                made.extend_from_slice(&row[..half(stream.width)]);
            }
        }
    };
    let (mut concealed, mut held) = (0, None::<Whole>);
    let mut walk = asf.walk(0);
    let mut frame = Vec::new();
    let (mut time, mut pictures) = (std::time::Duration::ZERO, 0);
    while let Some(piece) = walk.next(&asf, &mut file) {
        if piece.stream != p.number {
            continue;
        }
        if piece.from == 0 {
            frame.clear();
        }
        if piece.from as usize != frame.len() {
            continue;
        }
        let at = piece.at as usize;
        frame.extend_from_slice(&bytes[at..at + piece.len as usize]);
        if frame.len() < piece.size as usize || frame.is_empty() {
            continue;
        }
        let mut now = Whole {
            planes: [const { Vec::new() }; 3],
        };
        let from = std::time::Instant::now();
        let mut painter = Painter::new(&mut canvas, &mut work, (cols, rows), &mut now);
        let did = decoder.draw(&frame, &mut painter).expect("no error");
        time += from.elapsed();
        pictures += 1;
        match did {
            Err(e) => eprintln!("a picture refused: {e:?}"),
            Ok((picture, report)) => {
                concealed += report.concealed;
                if !stream.between || picture.kind == Kind::B {
                    show(&now);
                } else if let Some(f) = held.replace(now) {
                    show(&f);
                }
            }
        }
    }
    if let Some(f) = held {
        show(&f);
    }
    eprintln!("{concealed} macroblocks concealed; {pictures} pictures in {time:?} on this PC");
    std::fs::write(out, made).expect("the output");
}
