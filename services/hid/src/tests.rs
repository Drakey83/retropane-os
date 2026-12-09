//! The HID specification's own sample descriptors (HID 1.11, Appendix
//! E.6's keyboard and B.2's mouse), a composite with report IDs, refusals,
//! and random descriptors and reports.

use super::*;

/// HID 1.11 Appendix E.6: the boot keyboard's descriptor.
const KEYBOARD: &[u8] = &[
    0x05, 0x01, 0x09, 0x06, 0xA1, 0x01, 0x05, 0x07, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0x00, 0x25, 0x01,
    0x75, 0x01, 0x95, 0x08, 0x81, 0x02, 0x95, 0x01, 0x75, 0x08, 0x81, 0x01, 0x95, 0x05, 0x75, 0x01,
    0x05, 0x08, 0x19, 0x01, 0x29, 0x05, 0x91, 0x02, 0x95, 0x01, 0x75, 0x03, 0x91, 0x01, 0x95, 0x06,
    0x75, 0x08, 0x15, 0x00, 0x25, 0x65, 0x05, 0x07, 0x19, 0x00, 0x29, 0x65, 0x81, 0x00, 0xC0,
];

/// HID 1.11 Appendix B.2: the boot mouse's descriptor.
const MOUSE: &[u8] = &[
    0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, 0x09, 0x01, 0xA1, 0x00, 0x05, 0x09, 0x19, 0x01, 0x29, 0x03,
    0x15, 0x00, 0x25, 0x01, 0x95, 0x03, 0x75, 0x01, 0x81, 0x02, 0x95, 0x01, 0x75, 0x05, 0x81, 0x01,
    0x05, 0x01, 0x09, 0x30, 0x09, 0x31, 0x15, 0x81, 0x25, 0x7F, 0x75, 0x08, 0x95, 0x02, 0x81, 0x06,
    0xC0, 0xC0,
];

#[test]
fn the_specifications_keyboard_types_as_the_boot_keyboard_does() {
    let l = Layout::parse(KEYBOARD).unwrap();
    assert!(!l.ids);
    // Left shift and Right GUI held, "a" (4) and "z" (0x1D).
    let r = [0b1000_0010, 0, 4, 0x1D, 0, 0, 0, 0];
    let s = read(&l, &r).unwrap();
    let b = read(&Layout::boot_keyboard(), &r).unwrap();
    assert_eq!(s, b);
    assert!(s.key(0xE1) && s.key(0xE7) && s.key(4) && s.key(0x1D));
    assert!(!s.key(0xE0) && !s.key(5));
    // Too many keys: ErrorRollOver in every slot, the last state stands.
    assert_eq!(read(&l, &[0, 0, 1, 1, 1, 1, 1, 1]), Err(Skip::Rollover));
    // A report shorter than its fields.
    assert_eq!(read(&l, &[0, 0, 4]), Err(Skip::Malformed));
}

#[test]
fn keys_pressed_and_released_are_each_said_once() {
    let l = Layout::boot_keyboard();
    let a = read(&l, &[0, 0, 4, 0, 0, 0, 0, 0]).unwrap();
    let b = read(&l, &[2, 0, 5, 4, 0, 0, 0, 0]).unwrap();
    let c: Vec<_> = changes(&a, &b).collect();
    assert_eq!(c, [(5, true), (0xE1, true)]);
    let c: Vec<_> = changes(&b, &State::default()).collect();
    assert_eq!(c, [(4, false), (5, false), (0xE1, false)]);
}

#[test]
fn the_specifications_mouse_moves_as_the_boot_mouse_does() {
    let l = Layout::parse(MOUSE).unwrap();
    let r = [0b101, 0xFB, 7];
    let s = read(&l, &r).unwrap();
    assert_eq!(s, read(&Layout::boot_mouse(), &r).unwrap());
    assert_eq!((s.buttons, s.dx, s.dy), (0b101, -5, 7));
}

#[test]
fn a_composite_with_report_ids_reads_each_report_by_its_id() {
    // ID 1: a wheel mouse with 12-bit X and Y; ID 2: one media key (an
    // array of consumer usages 0-0x3FF).
    let d: &[u8] = &[
        0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, 0x85, 0x01, 0x05, 0x09, 0x19, 0x01, 0x29, 0x05, 0x15,
        0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x05, 0x81, 0x02, 0x75, 0x03, 0x95, 0x01, 0x81, 0x01,
        0x05, 0x01, 0x16, 0x01, 0xF8, 0x26, 0xFF, 0x07, 0x75, 0x0C, 0x95, 0x02, 0x09, 0x30, 0x09,
        0x31, 0x81, 0x06, 0x15, 0x81, 0x25, 0x7F, 0x75, 0x08, 0x95, 0x01, 0x09, 0x38, 0x81, 0x06,
        0xC0, 0x05, 0x0C, 0x09, 0x01, 0xA1, 0x01, 0x85, 0x02, 0x15, 0x00, 0x26, 0xFF, 0x03, 0x19,
        0x00, 0x2A, 0xFF, 0x03, 0x75, 0x10, 0x95, 0x01, 0x81, 0x00, 0xC0,
    ];
    let l = Layout::parse(d).unwrap();
    assert!(l.ids);
    // X = -2 (0xFFE), Y = +3: 12 bits each from bit 8.
    let s = read(&l, &[1, 0b10, 0xFE, 0x3F, 0x00, 0xFF]).unwrap();
    assert_eq!((s.buttons, s.dx, s.dy, s.wheel), (0b10, -2, 3, -1));
    // Play/Pause (0xCD).
    assert_eq!(read(&l, &[2, 0xCD, 0]).unwrap().media, 0xCD);
    // An ID the device never described.
    assert_eq!(read(&l, &[3, 0, 0]), Err(Skip::Malformed));
}

#[test]
fn hostile_descriptors_are_refused_not_followed() {
    // A long item; an item running past the bytes; unbalanced collections;
    // nesting past the cap; a field bigger than any report; report ID 0.
    assert_eq!(Layout::parse(&[0xFE, 2, 0, 0, 0]), Err(Error::Malformed));
    assert_eq!(Layout::parse(&[0x06, 0x01]), Err(Error::Malformed));
    assert_eq!(Layout::parse(&[0xA1, 0x01]), Err(Error::Malformed));
    assert_eq!(Layout::parse(&[0xC0]), Err(Error::Malformed));
    assert_eq!(
        Layout::parse(&[0xA1, 1].repeat(DEPTH + 1)),
        Err(Error::Malformed)
    );
    assert_eq!(
        Layout::parse(&[0x05, 0x07, 0x75, 0x20, 0x96, 0xFF, 0x00, 0x81, 0x00]),
        Err(Error::Malformed)
    );
    assert_eq!(Layout::parse(&[0x85, 0x00]), Err(Error::Malformed));
    // More fields than the table holds.
    let mut many = vec![0x05, 0x07, 0x75, 0x01, 0x95, 0x01];
    for _ in 0..=FIELDS {
        many.extend_from_slice(&[0x09, 0x04, 0x81, 0x02]);
    }
    assert_eq!(Layout::parse(&many), Err(Error::TooMany));
}

#[test]
fn bits_are_read_across_bytes_and_never_past_the_end() {
    assert_eq!(bits(&[0xAB, 0xCD], 4, 8), Some(0xDA));
    assert_eq!(
        bits(&[0xFF, 0xFF, 0xFF, 0xFF, 0xFF], 7, 32),
        Some(0xFFFF_FFFF)
    );
    assert_eq!(bits(&[0xFF], 4, 8), None);
    assert_eq!(bits(&[0xFF], u32::MAX, 8), None);
    assert_eq!(bits(&[0xFF], 0, 0), None);
}

#[test]
fn random_descriptors_and_reports_never_panic() {
    let mut seed = 0x0BAD_F00D_u32;
    let mut rnd = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    let items = [
        0x05, 0x09, 0x19, 0x29, 0x15, 0x25, 0x75, 0x95, 0x81, 0x85, 0xA1, 0xC0, 0xA4, 0xB4,
    ];
    for _ in 0..30_000 {
        let n = (rnd() % 20) as usize;
        let mut d = Vec::new();
        for _ in 0..n {
            d.push(items[(rnd() % items.len() as u32) as usize]);
            d.push(rnd() as u8);
        }
        if let Ok(l) = Layout::parse(&d) {
            for _ in 0..4 {
                let m = (rnd() % 12) as usize;
                let r: Vec<u8> = (0..m).map(|_| rnd() as u8).collect();
                let _ = read(&l, &r);
            }
        }
    }
}
