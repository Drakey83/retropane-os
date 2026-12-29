//! The tables against themselves, and the parser against anything at all.
//! Its pictures are checked against FFmpeg's in `rp-video`, where the
//! chip's twin draws them.

use super::*;
use tables::{Code, INTER, INTRA};

/// The two coefficient tables use one set of codes: a slip in either
/// shows.
#[test]
fn both_coefficient_tables_have_the_same_codes() {
    let sorted = |codes: &[Code]| {
        let mut v = codes.to_vec();
        v.sort_unstable();
        v
    };
    assert_eq!(sorted(&INTER.codes), sorted(&INTRA.codes));
}

#[test]
fn a_vector_difference_reads_back_from_every_code() {
    // Its lengths, from the standard: 1, 2, 3, 4, 6, 7, 7, 7, then 9s.
    let mut seen = [0u32; 33];
    for next in 0..4096 {
        if let Some((size, len)) = mvd(next) {
            seen[size as usize] += 1 << len >> len;
            assert!((1..=12).contains(&len));
        }
    }
    assert!(seen.iter().all(|&n| n > 0));
}

#[test]
fn first_coefficient_sizes_are_a_whole_prefix_code() {
    for (chroma, most) in [(false, 11), (true, 12)] {
        let mut room = 0;
        for next in 0..4096u32 {
            if let Some((size, len)) = dc_size(chroma, next) {
                assert!(size <= 12 && len <= most);
                room += 1;
            }
        }
        // All but the all-zero start.
        assert_eq!(room, 4096 - (4096 >> most));
    }
}

#[test]
fn bits_read_across_words_and_past_the_end() {
    let data: Vec<u8> = (1..=9).map(|k| k * 17).collect();
    let bit = |k: usize| data.get(k / 8).map_or(0, |b| b >> (7 - k % 8) & 1);
    let mut b = Bits::new(&data);
    let mut at = 0;
    for n in [1, 7, 13, 32, 3, 25, 11] {
        let want = (at..at + n).fold(0u64, |v, k| v << 1 | u64::from(bit(k)));
        assert_eq!(u64::from(b.get(n as u32)), want, "{n} at {at}");
        at += n;
        assert_eq!(b.at(), at);
    }
    assert!(b.over());
}

struct Count {
    next: u32,
    cols: u32,
}

impl Sink for Count {
    type Error = ();
    fn macroblock(&mut self, mb: &Macroblock<'_>) -> Result<(), ()> {
        assert_eq!(
            mb.row * self.cols + mb.col,
            self.next,
            "each once, in order"
        );
        self.next += 1;
        let ends = mb.words.iter().filter(|w| *w & 1 != 0).count();
        assert_eq!(ends, mb.coded.count_ones() as usize);
        assert!(mb.words.last().is_none_or(|w| w & 1 != 0));
        Ok(())
    }
}

/// A 64 x 48 stream's description, then a picture's start.
fn header(kind: u32) -> Vec<u8> {
    let mut bits = String::new();
    let mut put = |v: u32, n: usize| bits.push_str(&format!("{v:0n$b}"));
    put(0, 1);
    put(1, 8);
    put(0, 1);
    put(1, 4);
    put(0, 1);
    put(0, 2);
    put(1, 1);
    put(25, 16);
    put(1, 1);
    put(0, 1);
    put(1, 1);
    put(64, 13);
    put(1, 1);
    put(48, 13);
    put(1, 1);
    // Not interlaced, no overlap, no sprite, 8 bits, H.263's quantiser,
    // no estimate, resync markers, not partitioned, not scalable.
    for v in [0, 1, 0, 0, 0, 1, 0, 0, 0] {
        put(v, 1);
    }
    let bytes = |bits: &mut String| {
        while !bits.len().is_multiple_of(8) {
            bits.push('1');
        }
        let v: Vec<u8> = (0..bits.len() / 8)
            .map(|k| u8::from_str_radix(&bits[k * 8..k * 8 + 8], 2).unwrap())
            .collect();
        bits.clear();
        v
    };
    let mut out = vec![0, 0, 1, 0x20];
    out.extend(bytes(&mut bits));
    out.extend([0, 0, 1, 0xB6]);
    out.push((kind << 6 | 0b01_0000) as u8);
    out
}

#[test]
fn any_data_at_all_gives_whole_pictures() {
    let mut seed = 0x1357_9BDFu32;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    let mut d = Box::new(Decoder::new());
    let (mut pictures, mut concealed) = (0, 0);
    for round in 0..6_000 {
        let mut data = header(round % 3);
        // Mostly ones: long runs of real macroblocks before the damage.
        for _ in 0..next() % 400 {
            data.push((next() | next()) as u8);
        }
        if next() & 1 != 0 {
            let at = next() as usize % data.len();
            data.splice(at..at, [0, 0, next() as u8]);
        }
        let mut from = 0;
        while let Ok(Some(vop)) = d.find(&data, &mut from) {
            if !vop.coded {
                continue;
            }
            let (cols, rows) = d.vol().unwrap().size();
            let mut sink = Count {
                next: 0,
                cols: cols as u32,
            };
            let r = d.picture(&data, &vop, &mut sink).unwrap();
            assert_eq!(sink.next as usize, cols * rows, "every macroblock");
            pictures += 1;
            concealed += r.concealed;
        }
    }
    assert!(
        pictures > 1_000 && concealed > 1_000,
        "{pictures} {concealed}"
    );
}

/// The plain formats: heads bent, and any data after a good one.
#[test]
fn any_plain_data_at_all_gives_whole_pictures() {
    use crate::short::Short;
    let mut seed = 0x2468_ACE1u32;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    let mut d = Box::new(Decoder::new());
    let mut pictures = 0;
    for round in 0..8_000 {
        // H.263 at 176 x 144 and Flash at 160 x 120, key and not.
        let start = format!("{:017b}{:05b}{:08b}", 1, next() / 2 % 2 * (round & 1), 0);
        let (short, head) = if round & 1 == 0 {
            let p = next() % 2;
            (Short::Plain, format!("{start}10000010{p}0000{:05b}00", 5))
        } else {
            let kind = next() % 3;
            (Short::Flash, format!("{start}110{kind:02b}1{:05b}0", 5))
        };
        let mut data: Vec<u8> = head
            .as_bytes()
            .chunks(8)
            .map(|b| {
                b.iter()
                    .enumerate()
                    .fold(0, |v, (k, c)| v | (c & 1) << (7 - k))
            })
            .collect();
        if next() % 4 == 0 {
            let at = next() as usize % data.len();
            data[at] ^= 1 << (next() % 8);
        }
        for _ in 0..next() % 300 {
            data.push((next() | next()) as u8);
        }
        d.short(short, (176, 144)).unwrap();
        let Ok(Some(vop)) = d.find(&data, &mut 0) else {
            continue;
        };
        let (cols, rows) = d.vol().unwrap().size();
        let mut sink = Count {
            next: 0,
            cols: cols as u32,
        };
        d.picture(&data, &vop, &mut sink).unwrap();
        assert_eq!(sink.next as usize, cols * rows, "every macroblock");
        pictures += 1;
    }
    assert!(pictures > 4_000, "{pictures}");
}

#[test]
fn refusals_have_names() {
    let mut data = header(0);
    // Too wide: the width field's top bits, 37 bits into the description.
    data[4 + 4] |= 7;
    let r = Decoder::new().find(&data, &mut 0);
    assert_eq!(r, Err(Error::Refused(Refused::Size)));
    assert_eq!(
        Decoder::new().find(&[0, 0, 1, 0xB6, 0xFF, 0xFF], &mut 0),
        Err(Error::NoVol)
    );
}
