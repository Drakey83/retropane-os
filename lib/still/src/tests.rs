use super::*;

/// Pictures made for these tests (a slope of colors with a bar across it),
/// and what another reader makes of them, a byte a lane.
macro_rules! both {
    ($n:literal) => {
        (
            &include_bytes!(concat!("../tests-data/", $n))[..],
            &include_bytes!(concat!("../tests-data/", $n, ".rgba"))[..],
        )
    };
}

/// The most a lane is off, and the mean of it in hundredths.
fn off(file: &[u8], want: &[u8]) -> (i32, i32) {
    let s = read(file).unwrap();
    assert_eq!((s.w, s.h, s.px.len()), (37, 29, 37 * 29));
    let (mut most, mut sum) = (0, 0);
    for (&p, w) in s.px.iter().zip(want.as_chunks::<4>().0) {
        assert_eq!(p >> 24, u32::from(w[3]), "alpha");
        if w[3] == 0 {
            continue;
        }
        for (by, w) in [16, 8, 0].into_iter().zip(w) {
            let d = ((p >> by & 0xFF) as i32 - i32::from(*w)).abs();
            most = most.max(d);
            sum += d;
        }
    }
    (most, sum * 100 / (37 * 29 * 3))
}

#[test]
fn gif_and_png_are_exact() {
    for (file, want) in [
        both!("rgb.png"),
        both!("rgba.png"),
        both!("pal.png"),
        both!("in.gif"),
        both!("flat.gif"),
    ] {
        assert_eq!(off(file, want), (0, 0));
    }
}

#[test]
fn jpeg_is_as_another_reader_has_it() {
    for (file, want) in [both!("c444.jpg"), both!("gray.jpg")] {
        let (most, mean) = off(file, want);
        assert!(most <= 3 && mean < 80, "{most} {mean}");
    }
    // (color kept for four pixels: the other reader smooths between them)
    let (file, want) = both!("c420.jpg");
    let (_, mean) = off(file, want);
    assert!(mean < 600, "{mean}");
}

/// Cut anywhere, or a byte changed: a picture or none, never a panic.
#[test]
fn broken_ones_end() {
    let mut seed = 7u32;
    for (file, _) in [
        both!("c420.jpg"),
        both!("c444.jpg"),
        both!("rgba.png"),
        both!("pal.png"),
        both!("in.gif"),
        both!("flat.gif"),
    ] {
        for n in 0..file.len() {
            let _ = read(&file[..n]);
        }
        for _ in 0..3000 {
            let mut b = file.to_vec();
            for _ in 0..3 {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let at = (seed >> 8) as usize % b.len();
                b[at] = (seed >> 3) as u8;
            }
            let _ = read(&b);
        }
    }
}
