//! The parser against anything at all. Its pictures are checked against
//! FFmpeg's in `rp-video`, where the chip's twin draws them.

use super::*;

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

/// Bits put together, then their bytes.
#[derive(Default)]
struct Put(String);

impl Put {
    fn bits(mut self, v: u32, n: usize) -> Self {
        self.0.push_str(&format!("{v:0n$b}"));
        self
    }
    fn code(self, code: u8) -> Vec<u8> {
        let mut bits = self.0;
        while !bits.len().is_multiple_of(8) {
            bits.push('0');
        }
        let mut out = vec![0, 0, 1, code];
        out.extend(
            (0..bits.len() / 8).map(|k| u8::from_str_radix(&bits[k * 8..k * 8 + 8], 2).unwrap()),
        );
        out
    }
}

fn put(v: u32, n: usize) -> Put {
    Put::default().bits(v, n)
}

/// A 64 x 48 stream's description, then a picture's headers.
fn header(kind: u32, mpeg2: bool, structure: u32, frames_only: u32, tools: u32) -> Vec<u8> {
    let mut out = put(64, 12)
        .bits(48, 12)
        .bits(1, 4)
        .bits(3, 4)
        .bits(0x3FFFF, 18)
        .bits(1, 1)
        .bits(10, 10)
        .bits(0, 3)
        .code(0xB3);
    if mpeg2 {
        out.extend(
            put(1, 4)
                .bits(0x48, 8)
                .bits(1, 1)
                .bits(1, 2)
                .bits(0, 16)
                .bits(1, 1)
                .bits(0, 16)
                .code(0xB5),
        );
    }
    out.extend(
        put(5, 10)
            .bits(kind, 3)
            .bits(0xFFFF, 16)
            .bits(0b0010, 4)
            .bits(0b0010, 4)
            .bits(0, 3)
            .code(0),
    );
    if mpeg2 {
        out.extend(
            put(8, 4)
                .bits(0x2222, 16)
                .bits(tools & 3, 2)
                .bits(structure, 2)
                .bits(0, 1)
                .bits(frames_only, 1)
                .bits(tools >> 2 & 15, 4)
                .bits(0, 9)
                .code(0xB5),
        );
    }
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
    let mut d = Decoder::new();
    let (mut pictures, mut concealed, mut parsed) = (0, 0, 0);
    for round in 0..12_000 {
        let mut data = header(round % 3 + 1, round & 1 != 0, 3, 1, next());
        for row in 1..=next() % 5 {
            data.extend([0, 0, 1, row as u8, (next() | 8) as u8]);
            for _ in 0..next() % 120 {
                data.push((next() | next()) as u8);
            }
        }
        if next() & 3 == 0 {
            let at = next() as usize % data.len();
            data[at] = next() as u8;
        }
        if next() & 3 == 0 {
            data.truncate(next() as usize % data.len());
        }
        let mut from = 0;
        while let Ok(Some(p)) = d.find(&data, &mut from) {
            let (cols, rows) = d.sequence().unwrap().size();
            let mut sink = Count {
                next: 0,
                cols: cols as u32,
            };
            let r = d.picture(&data, &p, &mut sink).unwrap();
            assert_eq!(sink.next as usize, cols * rows, "every macroblock");
            pictures += 1;
            concealed += r.concealed;
            parsed += r.words;
        }
    }
    assert!(
        pictures > 6_000 && concealed > 1_000 && parsed > 10_000,
        "{pictures} {concealed} {parsed}"
    );
}

#[test]
fn refusals_have_names() {
    let slice = [0, 0, 1, 1, 0x40];
    let ask = |mut data: Vec<u8>| {
        data.extend(slice);
        Decoder::new().find(&data, &mut 0)
    };
    assert!(matches!(ask(header(1, true, 3, 1, 0)), Ok(Some(_))));
    assert!(matches!(ask(header(3, false, 3, 1, 0)), Ok(Some(_))));
    // One field alone, and a frame that may use them.
    for (structure, frames_only) in [(1, 1), (2, 0), (3, 0)] {
        assert_eq!(
            ask(header(2, true, structure, frames_only, 0)),
            Err(Error::Refused(Refused::Interlaced))
        );
    }
    let mut wide = header(1, false, 3, 1, 0);
    wide[4] = 0xFF;
    assert_eq!(ask(wide), Err(Error::Refused(Refused::Size)));
    // 4:2:2.
    let mut other = header(1, true, 3, 1, 0);
    let at = other.windows(4).position(|w| w == [0, 0, 1, 0xB5]).unwrap();
    other[at + 5] ^= 0b110;
    assert_eq!(ask(other), Err(Error::Refused(Refused::Other)));
    // A picture with no description before it.
    let alone = put(0, 10).bits(1, 3).bits(0, 19).code(0);
    assert_eq!(ask(alone), Err(Error::NoVol));
}

#[test]
fn a_start_code_is_found_wherever_it_lies() {
    for before in 0..9 {
        for fill in [0, 1, 7] {
            let mut data = vec![fill; before];
            data.extend([0, 0, 1, 0xB3]);
            assert_eq!(start_code(&data, 0), Some(before + 3), "{before} {fill}");
            data.pop();
            assert_eq!(start_code(&data, 0), None);
        }
    }
    assert_eq!(start_code(&[], 0), None);
    assert_eq!(start_code(&[0, 0, 1, 5], 9), None);
}
