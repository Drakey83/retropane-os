//! The driver against the software twin: whole frames fed as the X51v's
//! runs fed them, and the twin's answers against what those runs measured.

use super::*;
use crate::{
    Decode, Frame420,
    mc::{self, SECOND_REFERENCE},
    noise,
    twin::{Oddity, Twin},
};

const LEN: usize = 0x4_0000;
const REF: usize = 0x0_8000;
const REF2: usize = 0x1_0000;
const OUT: usize = 0x2_0000;

fn job() -> Decode {
    Decode {
        frame: Frame420::new(64, 64).unwrap(),
        out: OUT,
        reference: REF,
    }
}

fn unit() -> Unit<Twin<Vec<u8>>> {
    let mut m = vec![0u8; LEN];
    for y in 0..96 {
        for x in 0..256 {
            m[REF + y * 256 + x] = noise(x as u32, y as u32);
            m[REF2 + y * 256 + x] = (40 + 3 * x + 2 * y) as u8;
        }
    }
    Unit::new(Twin::new(m))
}

fn copy(u: &mut Unit<Twin<Vec<u8>>>, but: Option<u32>) {
    for mb in 0..16 {
        if Some(mb) != but {
            let w = mc::predicted(mb % 4, mb / 4, 0, (0, 0), (0, 0));
            u.send(Queue::Commands, &w).unwrap();
        }
    }
}

fn done(u: &mut Unit<Twin<Vec<u8>>>) {
    u.end().unwrap();
    u.wait().unwrap();
    assert_eq!(u.port().oddity, None);
}

#[test]
fn a_copied_frame_is_the_reference() {
    let mut u = unit();
    // Twice, with no reset between: the session word goes once.
    for _ in 0..2 {
        u.begin(&job(), None, true, LEN).unwrap();
        copy(&mut u, None);
        done(&mut u);
    }
    let m = &u.port().memory;
    for y in 0..96 {
        for (from, n) in [
            (0, if y < 64 { 64 } else { 32 }),
            (128, if y < 64 { 0 } else { 32 }),
        ] {
            let row = |base: usize| &m[base + y * 256 + from..][..n];
            assert_eq!(row(OUT), row(REF), "row {y}");
        }
    }
}

/// Runs mved-0003 to -0006: one coefficient on a prediction, the CPU's
/// residuals in rows, an intra block's + 128, two references' mean.
#[test]
fn the_twin_answers_as_the_x51v_did() {
    let own = [mc::setup(0, 0), mc::SELECT, mc::vector(32, 32)];
    let place = mc::position(1, 1, false);
    let at = |m: &[u8], base: usize, x: usize, y: usize| i32::from(m[base + y * 256 + x]);

    let mut u = unit();
    u.begin(&job(), None, true, LEN).unwrap();
    u.send(Queue::Coefficients, &[mc::scan(3)]).unwrap();
    copy(&mut u, Some(5));
    u.send(Queue::Commands, &own).unwrap();
    u.send(Queue::Commands, &[mc::block(8, 8, 0, false), place])
        .unwrap();
    u.send(Queue::Coefficients, &[mc::coefficient(0, 400, true)])
        .unwrap();
    done(&mut u);
    let m = &u.port().memory;
    for y in 16..32 {
        for x in 16..32 {
            let add = if x >= 24 && y >= 24 { 50 } else { 0 };
            assert_eq!(at(m, OUT, x, y), (at(m, REF, x, y) + add).min(255));
        }
    }

    // Residuals: 0 to 63 in rows on block 0; an intra block of 77.
    for intra in [false, true] {
        let mut u = unit();
        u.begin(&job(), None, false, LEN).unwrap();
        copy(&mut u, Some(5));
        u.send(Queue::Commands, &own).unwrap();
        let header = mc::block(0, 0, 0, intra) | if intra { 0x80 } else { 0 };
        u.send(Queue::Commands, &[header, place]).unwrap();
        let v = |k: i16| if intra { 77 } else { k };
        for k in (0..64).step_by(2) {
            u.send(Queue::Residuals, &[mc::residuals(v(k), v(k + 1))])
                .unwrap();
        }
        done(&mut u);
        let m = &u.port().memory;
        let want = if intra {
            205
        } else {
            (at(m, REF, 19, 18) + 19).min(255)
        };
        assert_eq!(at(m, OUT, 19, 18), want);
    }

    // Reference 1 one pixel right, reference 2 one left: the mean, up.
    let mut u = unit();
    u.begin(&job(), Some(REF2), true, LEN).unwrap();
    copy(&mut u, Some(5));
    u.send(
        Queue::Commands,
        &[
            mc::setup(0, mc::TWO),
            mc::SELECT,
            mc::vector(34, 32),
            mc::vector2(30, 32, true) | SECOND_REFERENCE,
            place,
        ],
    )
    .unwrap();
    done(&mut u);
    let m = &u.port().memory;
    for y in 16..32 {
        for x in 16..32 {
            let want = (at(m, REF, x + 1, y) + at(m, REF2, x - 1, y) + 1) >> 1;
            assert_eq!(at(m, OUT, x, y), want);
        }
    }
}

#[test]
fn a_unit_that_stops_is_an_error_and_comes_back() {
    let mut u = unit();
    u.begin(&job(), None, true, LEN).unwrap();
    // A header with no data: every later command waits behind it.
    u.send(
        Queue::Commands,
        &[mc::setup(0, 0), mc::block(0, 0, 0, true)],
    )
    .unwrap();
    let r = (0..100).try_for_each(|_| u.send(Queue::Commands, &[mc::position(0, 0, false)]));
    assert_eq!(r, Err(Fault::Stuck(Queue::Commands)));
    u.recover();
    assert_eq!(u.end(), Err(Fault::NoFrame));
    // Its end never comes either.
    u.begin(&job(), None, true, LEN).unwrap();
    u.send(
        Queue::Commands,
        &[mc::setup(0, 0), mc::block(0, 0, 0, true)],
    )
    .unwrap();
    u.end().unwrap();
    assert_eq!(u.wait(), Err(Fault::NoEnd));
    // The next frame begins by itself (its begin resets the unit).
    u.begin(&job(), None, true, LEN).unwrap();
    copy(&mut u, None);
    u.end().unwrap();
    u.wait().unwrap();
}

#[test]
fn a_frame_outside_the_memory_writes_no_register() {
    let mut u = unit();
    let bad = Decode {
        out: LEN - 0x1000,
        ..job()
    };
    assert_eq!(
        u.begin(&bad, None, true, LEN),
        Err(Fault::Job(JobError::OutOfMemory))
    );
    assert_eq!(
        u.begin(&job(), Some(OUT), true, LEN),
        Err(Fault::Job(JobError::Overlap)),
        "the second reference is checked as the first"
    );
    assert!(!u.busy());
}

#[test]
fn the_twin_says_what_no_run_ever_sent() {
    let mut u = unit();
    u.begin(&job(), None, true, LEN).unwrap();
    u.send(Queue::Coefficients, &[mc::coefficient(0, 1, true)])
        .unwrap();
    assert!(matches!(u.port().oddity, Some(Oddity::StrayData(_))));
}
