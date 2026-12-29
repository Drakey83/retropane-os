//! `layer2 <file.mp2> <out.raw>`: a file's Layer II frames as 16-bit samples,
//! the channels in turn (`tools/video/compare_sound.py`).

fn main() {
    let mut args = std::env::args().skip(1);
    let (Some(file), Some(out)) = (args.next(), args.next()) else {
        panic!("layer2 <file> <out.raw>");
    };
    let b = std::fs::read(file).expect("the file");
    let mut d = Box::new(rp_mp3::Decoder::new());
    let mut pcm = Box::new([[0i16; 1152]; 2]);
    let (mut at, mut raw, mut frames) = (0, Vec::new(), 0);
    while let Some((k, h)) = rp_mp3::layer2::find_frame(&b, at) {
        at = k + h.len();
        let Some(m) = d.layer2(&b[k..at.min(b.len())], &mut pcm) else {
            continue;
        };
        frames += 1;
        for i in 0..m.samples {
            for c in &pcm[..m.channels] {
                raw.extend(c[i].to_le_bytes());
            }
        }
    }
    std::fs::write(out, raw).expect("the output");
    eprintln!("{frames} frames");
}
