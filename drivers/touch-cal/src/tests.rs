use super::*;

/// A panel: swapped and mirrored like the X51v's, with a little rotation.
fn panel(sx: u16, sy: u16) -> (u16, u16) {
    let (x, y) = (f64::from(sx), f64::from(sy));
    // Raw X follows the vertical, raw Y the horizontal mirrored; 1 degree.
    let rx = 120.0 + y * 4.2 + x * 0.07;
    let ry = 3700.0 - x * 7.0 + y * 0.05;
    (rx.round() as u16, ry.round() as u16)
}

fn points(targets: &[(u16, u16)]) -> Vec<Point> {
    targets
        .iter()
        .map(|&(sx, sy)| {
            let (rx, ry) = panel(sx, sy);
            Point { rx, ry, sx, sy }
        })
        .collect()
}

const FIVE: [(u16, u16); 5] = [(48, 64), (432, 64), (48, 576), (432, 576), (240, 320)];

#[test]
fn a_fit_maps_every_point_back() {
    let p = points(&FIVE);
    let cal = Calibration::fit(&p).unwrap();
    for q in &p {
        let (x, y) = cal.map(q.rx, q.ry);
        assert!(
            (x - i64::from(q.sx)).abs() <= 1 && (y - i64::from(q.sy)).abs() <= 1,
            "{q:?} -> {x} {y}"
        );
    }
    // And points it never saw.
    for (sx, sy) in [(10, 10), (470, 630), (100, 500), (300, 200)] {
        let (rx, ry) = panel(sx, sy);
        let (x, y) = cal.map(rx, ry);
        assert!(
            (x - i64::from(sx)).abs() <= 1 && (y - i64::from(sy)).abs() <= 1,
            "{sx},{sy} -> {x} {y}"
        );
    }
}

#[test]
fn the_left_out_point_shows_a_linear_panel() {
    let p = points(&FIVE);
    assert!(Calibration::check(&p, 4).unwrap() <= 1);
    // A panel bulging in the middle: the centre is missed.
    let mut bent = p.clone();
    bent[4].rx += 80;
    assert!(Calibration::check(&bent, 4).unwrap() >= 15);
}

#[test]
fn degenerate_points_give_no_fit() {
    assert!(Calibration::fit(&points(&FIVE[..2])).is_none());
    // The same raw reading for every target: nothing to solve.
    let same: Vec<Point> = FIVE
        .iter()
        .map(|&(sx, sy)| Point {
            rx: 1000,
            ry: 1000,
            sx,
            sy,
        })
        .collect();
    assert!(Calibration::fit(&same).is_none());
    // In a line.
    let line: Vec<Point> = (0..5u16)
        .map(|i| Point {
            rx: 100 * i,
            ry: 200 * i,
            sx: 10 * i,
            sy: 20 * i,
        })
        .collect();
    assert!(Calibration::fit(&line).is_none());
}

#[test]
fn per_axis_maps_scale_and_mirror() {
    let cal = Calibration::from_axes((Axis::Y, 3719, 319), (Axis::X, 99, 2741), (480, 640));
    assert_eq!(cal.to_screen(99, 3719, (480, 640)), (0, 0));
    assert_eq!(cal.to_screen(2741, 319, (480, 640)), (479, 639));
    // Off the panel: clamped.
    assert_eq!(cal.to_screen(0, 4095, (480, 640)), (0, 0));
    assert_eq!(cal.to_screen(4095, 0, (480, 640)), (479, 639));
}

#[test]
fn the_default_is_the_owners_alignment() {
    // Taps from the run after aligning (2026-10-13): Start (top left),
    // a quick button, a softkey (bottom).
    let at = |rx, ry| Calibration::X51V_DEFAULT.to_screen(rx, ry, (480, 640));
    let (x, y) = at(310, 3395);
    assert!(x < 96 && y < 36, "Start at {x} {y}");
    let (x, y) = at(2339, 3257);
    assert!(
        (16..98).contains(&x) && (416..498).contains(&y),
        "Note at {x} {y}"
    );
    let (_, y) = at(3180, 722);
    assert!(y >= 600, "softkey row at {y}");
}

#[test]
fn medians() {
    assert_eq!(median(&mut []), 0);
    assert_eq!(median(&mut [5]), 5);
    assert_eq!(median(&mut [9, 1, 5]), 5);
    assert_eq!(median(&mut [4000, 2000, 2010, 1990, 0]), 2000);
}

#[test]
fn the_most_points_fit_without_overflow() {
    // Sixteen points at the extremes of both ranges.
    let pts: Vec<Point> = (0..MAX_POINTS as u16)
        .map(|i| Point {
            rx: if i % 2 == 0 { 0 } else { 4095 },
            ry: if i % 4 < 2 { 0 } else { 4095 },
            sx: if i % 4 < 2 { 4095 } else { 0 },
            sy: if i % 2 == 0 { 0 } else { 4095 },
        })
        .collect();
    let cal = Calibration::fit(&pts).unwrap();
    assert_eq!(cal.map(4095, 0), (4095, 4095));
    assert_eq!(cal.map(0, 4095), (0, 0));
    assert!(Calibration::fit(&[pts.as_slice(), &pts[..1]].concat()).is_none());
}

#[test]
fn rounding_divides_both_signs() {
    assert_eq!(scaled_div(1, 2), Some(32768));
    assert_eq!(scaled_div(-1, 2), Some(-32768));
    assert_eq!(scaled_div(3, -4), Some(-49152));
    // Too big to scale up: the divisor goes down instead.
    assert_eq!(scaled_div(i64::MAX / 2, i64::MAX / 4), Some(131_072));
}

fn at(x: u16, y: u16, z1: u16) -> Option<Sample> {
    Some(Sample { x, y, z1 })
}

#[test]
fn pressure_decides_when_a_position_counts() {
    let mut f = Filter::new();
    // Landing: the first sample has nothing to agree with yet.
    assert_eq!(f.sample(at(2286, 3282, 1501), 0), Pen::Nothing);
    assert_eq!(f.sample(at(2318, 3285, 1578), 11), Pen::Nothing);
    // Pressure steady on two samples in a row: pressed at the newer one,
    // at the third sample (22 ms, where the first rules took 44).
    assert_eq!(f.sample(at(2313, 3288, 1598), 22), Pen::Down(2313, 3288));
    // Agreeing samples refine it; jitter of a unit or two is a hold.
    assert_eq!(f.sample(at(2318, 3287, 1619), 33), Pen::Hold(2313, 3288));
    assert_eq!(f.sample(at(2320, 3289, 1629), 44), Pen::Move(2319, 3288));
    assert_eq!(f.sample(at(2321, 3289, 1630), 50), Pen::Hold(2319, 3288));
    // A real move.
    assert_eq!(f.sample(at(2332, 3291, 1640), 55), Pen::Move(2327, 3290));
    // Lifting: pressure falls from its peak; the sliding positions don't
    // count, and the lift sample with almost no pressure ends nothing early.
    assert_eq!(f.sample(at(2283, 3277, 1546), 55), Pen::Nothing);
    assert_eq!(f.sample(at(2252, 3269, 1424), 66), Pen::Nothing);
    // One empty sample is bridged (a dropout mid-stroke); the second ends
    // the touch where it was.
    assert_eq!(f.sample(at(0, 3512, 5), 77), Pen::Nothing);
    assert!(f.down());
    assert_eq!(f.sample(None, 84), Pen::Up(2327, 3290));
    assert!(!f.down());
    // A touch that never steadied: no tap anywhere.
    let mut f = Filter::new();
    f.sample(at(100, 100, 400), 0);
    f.sample(at(900, 100, 800), 11);
    assert_eq!(f.sample(None, 22), Pen::Nothing);
    // Its landing time is known while down (for latency).
    f.sample(at(5, 5, 900), 100);
    assert_eq!(f.landed_at(), Some(100));
}

#[test]
fn a_bounce_while_landing_is_not_a_lift() {
    // The slowest touch (736 ms): pressure dipped on the second sample,
    // then held steady.
    let mut f = Filter::new();
    f.sample(at(3057, 902, 1508), 0);
    f.sample(at(2850, 903, 1195), 11);
    f.sample(at(3064, 900, 1538), 22);
    f.sample(at(3126, 901, 1601), 33);
    // Pressure steady on two samples in a row (1601, 1638): pressed.
    assert_eq!(f.sample(at(3150, 902, 1638), 44), Pen::Down(3150, 902));
}

#[test]
fn a_landing_in_place_is_pressed_on_its_second_sample() {
    // The tap on the GPU Today screen (2026-10-14, run 4): the second
    // sample is where the first was, with pressure steady (1457, 1479):
    // pressed there, 11 ms after the landing (the old rule waited for a
    // third sample, 22 ms).
    let mut f = Filter::new();
    assert_eq!(f.sample(at(2276, 2622, 1457), 0), Pen::Nothing);
    assert_eq!(f.sample(at(2274, 2628, 1479), 11), Pen::Down(2274, 2628));
    assert_eq!(f.sample(at(2283, 2629, 1494), 22), Pen::Move(2279, 2629));
    // Still sliding into place (2274 to 2300, more than STABLE_WITHIN):
    // not yet, though pressure is steady; pressed on the next steady one.
    let mut f = Filter::new();
    f.sample(at(2274, 739, 1254), 0);
    assert_eq!(f.sample(at(2300, 742, 1259), 11), Pen::Nothing);
    assert_eq!(f.sample(at(2309, 745, 1273), 22), Pen::Down(2309, 745));
}

#[test]
fn one_empty_sample_mid_stroke_does_not_end_the_touch() {
    // The swipe (2026-10-31): firm pressure either side of a single empty
    // sample; one touch, not two. As recorded (rp-today's log,
    // 23,772-23,808 ms): lands on its third.
    let mut f = Filter::new();
    f.sample(at(2236, 3306, 1561), 0);
    f.sample(at(2206, 3287, 1489), 8);
    assert!(matches!(f.sample(at(2198, 3261, 1498), 15), Pen::Down(..)));
    assert!(matches!(f.sample(at(2216, 3232, 1549), 22), Pen::Move(..)));
    assert!(matches!(f.sample(at(2209, 3195, 1537), 29), Pen::Move(..)));
    assert_eq!(f.sample(None, 36), Pen::Nothing);
    assert!(f.down());
    // Contact again: positions agree afresh, then it moves on.
    assert_eq!(f.sample(at(2194, 3147, 1505), 43), Pen::Nothing);
    assert!(matches!(f.sample(at(2171, 3109, 1486), 50), Pen::Move(..)));
}

#[test]
fn a_kept_alignment_comes_back_and_a_spoiled_one_never() {
    // the owner's four alignments and the default, all kept as they are
    for c in [
        Calibration::X51V_DEFAULT,
        Calibration {
            a: -227,
            b: -9282,
            c: 34_457_048,
            d: 13_762,
            e: 94,
            f: -2_799_521,
        },
        Calibration {
            a: -52,
            b: -9409,
            c: 34_670_057,
            d: 13_812,
            e: -104,
            f: -2_604_370,
        },
    ] {
        let k = c.to_kept();
        assert_eq!(Calibration::from_kept(&k), Some(c));
        assert_eq!(Calibration::from_kept(&k[..KEPT - 1]), None, "cut short");
        for i in 0..KEPT {
            let mut bad = k;
            bad[i] ^= 0x10;
            assert_eq!(Calibration::from_kept(&bad), None, "byte {i} changed");
        }
    }
    // whole, but it would put the screen out of the stylus's reach
    let mut far = Calibration::X51V_DEFAULT;
    far.c += 100 * ONE;
    assert_eq!(Calibration::from_kept(&far.to_kept()), None);
    let mut mirrored = Calibration::X51V_DEFAULT;
    mirrored.b = -mirrored.b;
    assert_eq!(Calibration::from_kept(&mirrored.to_kept()), None);
    assert_eq!(Calibration::from_kept(&[]), None);
}

#[test]
fn a_miss_is_the_whole_distance() {
    let p = points(&FIVE);
    let cal = Calibration::fit(&p).unwrap();
    assert!(p.iter().all(|q| cal.miss(q) <= 1));
    let mut off = cal;
    (off.c, off.f) = (off.c + 3 * ONE, off.f + 4 * ONE);
    assert!(p.iter().all(|q| (4..=6).contains(&off.miss(q))));
}
