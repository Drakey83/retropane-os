//! An MP3 file decoded to raw PCM (16-bit little-endian, channels
//! interleaved) on the PC, for comparing rp-mp3 with reference decoders
//! (`tools/music/compare_mp3.py`): `decode <in.mp3> <out.raw>`. Prints the
//! frames decoded, the rate and the channels.

use std::io::Write;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let [_, input, output] = &args[..] else {
        eprintln!("usage: decode <in.mp3> <out.raw>");
        std::process::exit(2);
    };
    let b = std::fs::read(input).expect("the input");
    let mut out = std::io::BufWriter::new(std::fs::File::create(output).expect("the output"));
    let mut d = rp_mp3::Decoder::new();
    let mut pcm = [[0i16; 1152]; 2];
    let (mut at, mut frames, mut skipped) = (rp_mp3::id3v2_len(&b), 0, 0);
    let mut shape = None;
    // granules by block type (long, start, short, stop) and mixed ones
    let (mut blocks, mut mixed) = ([0usize; 4], 0);
    while let Some((start, h)) = rp_mp3::find_frame(&b, at) {
        let end = (start + h.len()).min(b.len());
        if let Some(side) = b
            .get(start + h.side_at()..)
            .and_then(|s| rp_mp3::Side::parse(&h, s))
        {
            for gr in &side.gr[..h.granules()] {
                for g in &gr[..h.channels()] {
                    blocks[usize::from(g.block_type & 3)] += 1;
                    mixed += usize::from(g.mixed);
                }
            }
        }
        match d.frame(&b[start..end], &mut pcm) {
            Some(m) => {
                let (l, r) = (&pcm[0], &pcm[if m.channels == 1 { 0 } else { 1 }]);
                for (a, b) in l.iter().zip(r).take(m.samples) {
                    out.write_all(&a.to_le_bytes()).expect("written");
                    out.write_all(&b.to_le_bytes()).expect("written");
                }
                frames += 1;
                shape = Some((m.rate, m.channels));
            }
            None => skipped += 1,
        }
        at = end;
    }
    out.flush().expect("written");
    println!(
        "frames {frames}, skipped {skipped}, rate and channels {shape:?}, blocks {blocks:?} mixed {mixed}"
    );
}
