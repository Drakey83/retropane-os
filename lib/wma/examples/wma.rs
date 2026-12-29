//! `wma <file.wav> <out.raw>`: a WAV file of WMA packets as 16-bit samples,
//! the channels in turn, its first two frames too
//! (`tools/video/compare_sound.py wma`).

use rp_wma::{Config, Decoder, ROOM};

fn main() {
    let mut args = std::env::args().skip(1);
    let (Some(file), Some(out)) = (args.next(), args.next()) else {
        panic!("wma <file.wav> <out.raw>");
    };
    let b = std::fs::read(&file).expect("the file");
    let word = |k: usize| u32::from_le_bytes(*b[k..].first_chunk().expect("4 bytes"));
    let (mut at, mut song, mut data) = (12, None, 0..0);
    while at + 8 <= b.len() {
        let (body, len) = (at + 8, word(at + 4) as usize);
        match &b[at..at + 4] {
            b"fmt " => {
                let (kind, align) = (word(body), word(body + 12));
                // (Professional's flags lie further in: `rp-asf` puts them so)
                let mut setup = b[body + 18..body + len].to_vec();
                if matches!(kind as u16, 0x162 | 0x163) {
                    setup.copy_within(14..16, 4);
                }
                song = Config::new(
                    kind as u16,
                    kind as usize >> 16,
                    word(body + 4),
                    word(body + 8),
                    align as usize & 0xFFFF,
                    &setup,
                );
            }
            b"data" => data = body..b.len().min(body + len),
            _ => {}
        }
        at = body + len + len % 2;
    }
    let c = song.expect("a song of WMA 1 or 2");
    let mut room = vec![0; ROOM];
    let mut d = Decoder::new();
    d.start(&mut room, c);
    let (mut raw, mut frames, mut bad) = (Vec::new(), 0, 0);
    let mut pcm = [[0i16; rp_wma::FRAME]; 2];
    let begun = std::time::Instant::now();
    for packet in b[data].chunks_exact(c.block()).chain([&[][..]]) {
        for _ in 0..d.packet(&mut room, packet) {
            let good = d.frame(&mut room);
            if d.over() {
                break;
            }
            frames += 1;
            bad += usize::from(!good);
            let n = c.frame();
            let [left, right] = &mut pcm;
            d.out16(&room, 0, [left, right], n);
            for k in 0..n {
                for row in &pcm[..c.channels()] {
                    raw.extend(row[k].to_le_bytes());
                }
            }
        }
    }
    eprintln!(
        "{frames} frames, {bad} damaged, {} ms",
        begun.elapsed().as_millis()
    );
    std::fs::write(out, raw).expect("the output");
}
