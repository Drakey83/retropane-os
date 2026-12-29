//! `ac3 <file.ac3> <out.raw> [still]`: a file as 16-bit samples, the channels
//! in turn; `still`: the file itself written again with its noise flags off,
//! so two decoders can agree on it (`tools/video/compare_sound.py ac3`).

use rp_ac3::{Decoder, HEAD, Header, ROOM, SAMPLES};

fn main() {
    let mut args = std::env::args().skip(1);
    let (Some(file), Some(out)) = (args.next(), args.next()) else {
        panic!("ac3 <file> <out.raw> [still]");
    };
    let mut b = std::fs::read(&file).expect("the file");
    let mut d = Decoder::new();
    let mut room = vec![0; ROOM];
    let (mut at, mut raw, mut frames, mut bad) = (0, Vec::new(), 0, 0);
    while at + HEAD <= b.len() {
        let Some(h) = Header::parse(&b[at..]) else {
            at += 1;
            continue;
        };
        let end = b.len().min(at + h.len());
        for second in [false, true] {
            let [mut left, mut right] = [[0i16; SAMPLES]; 2];
            let pcm = [&mut left[..], &mut right[..]];
            bad += usize::from(d.half(&mut room, &b[at..end], second, pcm).is_none());
            for (from, count) in d.flags {
                for k in from..from + count {
                    b[at + k / 8] &= !(0x80 >> (k % 8));
                }
            }
            for (l, r) in left.into_iter().zip(right) {
                raw.extend(l.to_le_bytes());
                if h.channels == 2 {
                    raw.extend(r.to_le_bytes());
                }
            }
        }
        frames += 1;
        at += h.len();
    }
    std::fs::write(out, raw).expect("the output");
    if args.next().is_some() {
        std::fs::write(file, b).expect("the file again");
    }
    eprintln!("{frames} frames, {bad} halves damaged");
}
