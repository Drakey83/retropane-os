use super::*;

/// Counts macroblocks and holds them to what the chip takes.
struct Count {
    next: u32,
    cols: u32,
}

impl Sink for Count {
    type Error = ();
    fn macroblock(&mut self, mb: &Macroblock<'_>) -> Result<(), ()> {
        assert_eq!(
            (mb.col, mb.row),
            (self.next % self.cols, self.next / self.cols)
        );
        self.next += 1;
        let ends = mb.words.iter().filter(|&w| w & 1 != 0).count();
        assert_eq!(ends as u32, mb.coded.count_ones());
        assert!(mb.words.last().is_none_or(|w| w & 1 != 0));
        assert!(mb.words.iter().all(|w| w & 0xFF80 == 0));
        Ok(())
    }
}

/// Two blocks made one hold the pairs' means.
#[test]
fn halving_the_coefficients_halves_the_pixels() {
    let c = |u: usize, x: usize| {
        let a = if u == 0 { 0.125f64.sqrt() } else { 0.5 };
        a * ((2 * x + 1) as f64 * u as f64 * core::f64::consts::PI / 16.0).cos()
    };
    for half in 0..2 {
        for from in 0..8 {
            for x in 0..8 {
                let made: f64 = (HALVES[1 + half].iter().enumerate())
                    .map(|(to, part)| f64::from(part[from]) / 4096.0 * c(to, x))
                    .sum();
                let want = if x / 4 == half {
                    (c(from, x % 4 * 2) + c(from, x % 4 * 2 + 1)) / 2.0
                } else {
                    0.0
                };
                assert!((made - want).abs() < 1e-3, "{half} {from} {x}");
            }
        }
    }
}

/// A picture of any sampling, its head whole, its rest any data at all.
#[test]
fn any_data_at_all_gives_whole_pictures() {
    let mut seed = 0x51F1_5EEDu32;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    let mut d = Box::new(Decoder::new());
    let (mut pictures, mut concealed, mut whole) = (0, 0, 0);
    for round in 0..6_000 {
        let size = (72 + (next() % 60) as u16, 40 + (next() % 60) as u16);
        d.begin(size).unwrap();
        let samplings = [
            [0x22, 0x11],
            [0x21, 0x11],
            [0x11, 0x11],
            [0x12, 0x12],
            [0x22, 0x21],
        ];
        let [y, c] = samplings[round % 5];
        let mut data = vec![0xFF, 0xD8, 0xFF, 0xDD, 0, 4, 0, (next() % 9) as u8];
        data.extend([0xFF, 0xC0, 0, 17, 8]);
        data.extend(size.1.to_be_bytes());
        data.extend(size.0.to_be_bytes());
        data.extend([3, 1, y, 0, 2, c, 0, 3, c, 0]);
        data.extend([0xFF, 0xDA, 0, 12, 3, 1, 0, 2, 0x11, 3, 0x11, 0, 63, 0]);
        if next() % 8 == 0 {
            let at = 2 + next() as usize % (data.len() - 2);
            data[at] = next() as u8;
        }
        for _ in 0..next() % 900 {
            // (mostly short codes, and marks)
            data.push((next() & next()) as u8);
            if next() % 40 == 0 {
                data.extend([0xFF, 0xD0 + (next() % 9) as u8]);
            }
        }
        let Ok(p) = d.find(&data) else {
            continue;
        };
        let (cols, rows) = d.blocks();
        let mut sink = Count {
            next: 0,
            cols: cols as u32,
        };
        let mut kept = vec![0xEE; d.room()];
        let r = d.picture(&data, &p, &mut kept, &mut sink).unwrap();
        assert_eq!(sink.next as usize, cols * rows, "every macroblock");
        pictures += 1;
        concealed += r.concealed;
        whole += sink.next - r.concealed;
    }
    assert!(
        pictures > 4_000 && concealed > 1_000 && whole > 1_000,
        "{pictures} {concealed} {whole}"
    );
}
