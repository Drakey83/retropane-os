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
    // nesting past the cap; report ID 0.
    assert_eq!(Layout::parse(&[0xFE, 2, 0, 0, 0]), Err(Error::Malformed));
    assert_eq!(Layout::parse(&[0x06, 0x01]), Err(Error::Malformed));
    assert_eq!(Layout::parse(&[0xA1, 0x01]), Err(Error::Malformed));
    assert_eq!(Layout::parse(&[0xC0]), Err(Error::Malformed));
    assert_eq!(
        Layout::parse(&[0xA1, 1].repeat(DEPTH + 1)),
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

mod keymap_tests {
    use crate::keymap::{Action, Keys, LED_CAPS, Media, REPEAT_DELAY, REPEAT_EVERY};
    use crate::{Layout, State, read};
    use std::vec::Vec;

    /// A boot keyboard report: modifiers, then up to six keys.
    fn kb(mods: u8, keys: &[u8]) -> State {
        let mut r = [0u8; 8];
        r[0] = mods;
        r[2..2 + keys.len()].copy_from_slice(keys);
        read(&Layout::boot_keyboard(), &r).unwrap()
    }

    fn feed(k: &mut Keys, s: &State, ms: u32) -> Vec<Action> {
        let mut v = Vec::new();
        k.report(s, ms, &mut |a| v.push(a));
        v
    }

    const SHIFT: u8 = 0x02;
    const CTRL: u8 = 0x01;
    const ALT: u8 = 0x04;
    const GUI: u8 = 0x08;

    #[test]
    fn typing_in_the_us_layout_with_shift_and_caps_lock() {
        let mut k = Keys::new();
        let mut typed = Vec::new();
        // "Hi!" then caps lock, "ok", shift "x" under caps
        for (mods, key) in [
            (SHIFT, 0x0B),
            (0, 0x0C),
            (SHIFT, 0x1E),
            (0, 0x39),
            (0, 0x12),
            (0, 0x0E),
            (SHIFT, 0x1B),
            (0, 0x36),
            (SHIFT, 0x38),
        ] {
            typed.extend(feed(&mut k, &kb(mods, &[key]), 0));
            typed.extend(feed(&mut k, &kb(0, &[]), 0));
        }
        let chars: std::string::String = typed
            .iter()
            .filter_map(|a| {
                if let Action::Char(c) = a {
                    Some(*c)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(chars, "Hi!OKx,?");
        assert_eq!(k.leds(), LED_CAPS);
    }

    #[test]
    fn arrows_enter_esc_and_backspace_drive_the_dpad_and_fields() {
        let mut k = Keys::new();
        let mut got = Vec::new();
        for key in [0x52, 0x51, 0x50, 0x4F, 0x28, 0x58, 0x29, 0x2A, 0x2B] {
            got.extend(feed(&mut k, &kb(0, &[key]), 0));
            got.extend(feed(&mut k, &kb(0, &[]), 0));
        }
        use Action::*;
        assert_eq!(
            got,
            [Up, Down, Left, Right, Enter, Enter, Back, Delete, Tab]
        );
    }

    #[test]
    fn the_windows_key_alone_is_start_and_chords_are_shortcuts() {
        let mut k = Keys::new();
        assert!(feed(&mut k, &kb(GUI, &[]), 0).is_empty());
        assert_eq!(feed(&mut k, &kb(0, &[]), 0), [Action::Start]);
        // Windows key with another key: no Start
        feed(&mut k, &kb(GUI, &[]), 0);
        feed(&mut k, &kb(GUI, &[0x07]), 0);
        assert!(feed(&mut k, &kb(0, &[]), 0).is_empty());
        assert_eq!(feed(&mut k, &kb(ALT, &[0x2B]), 0), [Action::SwitchApps]);
        feed(&mut k, &kb(0, &[]), 0);
        let mut got = Vec::new();
        for key in [0x06, 0x1B, 0x19, 0x1D] {
            got.extend(feed(&mut k, &kb(CTRL, &[key]), 0));
            feed(&mut k, &kb(0, &[]), 0);
        }
        assert_eq!(
            got,
            [Action::Copy, Action::Cut, Action::Paste, Action::Undo]
        );
        // Ctrl with another letter types nothing
        assert!(feed(&mut k, &kb(CTRL, &[0x04]), 0).is_empty());
    }

    #[test]
    fn a_held_key_repeats_and_stops_when_released() {
        let mut k = Keys::new();
        let mut got = Vec::new();
        k.report(&kb(0, &[0x51]), 1000, &mut |a| got.push(a));
        for ms in (1000..1000 + REPEAT_DELAY + 3 * REPEAT_EVERY + 1).step_by(1) {
            k.tick(ms, &mut |a| got.push(a));
        }
        assert_eq!(got, [Action::Down; 5], "the press, then four repeats");
        k.report(&kb(0, &[]), 2000, &mut |a| got.push(a));
        k.tick(5000, &mut |a| got.push(a));
        assert_eq!(got.len(), 5);
        // Esc never repeats
        let mut got = Vec::new();
        k.report(&kb(0, &[0x29]), 0, &mut |a| got.push(a));
        k.tick(REPEAT_DELAY * 4, &mut |a| got.push(a));
        assert_eq!(got, [Action::Back]);
    }

    #[test]
    fn a_report_lost_or_repeated_never_leaves_a_key_stuck() {
        let mut k = Keys::new();
        // the press seen twice: one character
        let a = feed(&mut k, &kb(0, &[0x04]), 0);
        let b = feed(&mut k, &kb(0, &[0x04]), 0);
        assert_eq!((a.len(), b.len()), (1, 0));
        // the release lost, then another key alone: a released, b typed
        assert_eq!(feed(&mut k, &kb(0, &[0x05]), 0), [Action::Char('b')]);
        let mut got = Vec::new();
        k.tick(10_000, &mut |x| got.push(x));
        assert!(got.iter().all(|x| *x == Action::Char('b')));
    }

    #[test]
    fn media_keys_and_the_mouse() {
        let mut k = Keys::new();
        let play = State {
            media: 0xCD,
            ..State::default()
        };
        assert_eq!(feed(&mut k, &play, 0), [Action::Media(Media::PlayPause)]);
        assert!(feed(&mut k, &play, 0).is_empty(), "held: once");
        feed(&mut k, &State::default(), 0);
        let mut k = Keys::new();
        let m = read(&Layout::boot_mouse(), &[0x01, 5, 0xFD]).unwrap();
        assert_eq!(
            feed(&mut k, &m, 0),
            [Action::Pointer {
                dx: 5,
                dy: -3,
                wheel: 0,
                buttons: 1
            }]
        );
        // still, button held: nothing new
        let still = read(&Layout::boot_mouse(), &[0x01, 0, 0]).unwrap();
        assert!(feed(&mut k, &still, 0).is_empty());
        let up = read(&Layout::boot_mouse(), &[0x00, 0, 0]).unwrap();
        assert_eq!(
            feed(&mut k, &up, 0),
            [Action::Pointer {
                dx: 0,
                dy: 0,
                wheel: 0,
                buttons: 0
            }]
        );
    }
}

#[test]
fn a_report_longer_than_we_read_is_skipped_not_the_descriptor() {
    // A field bigger than any report we read: skipped, nothing kept.
    let l = Layout::parse(&[0x05, 0x07, 0x75, 0x20, 0x96, 0xFF, 0x00, 0x81, 0x00]).unwrap();
    assert!(l.fields().is_empty());
    // A PS4 controller's shape (the X51v, 2026-12-10): report 1 with its
    // sticks and 14 buttons, then report 0x11, 77 vendor bytes. The
    // buttons stay readable.
    let d = [
        0x05, 0x01, 0x09, 0x05, 0xA1, 0x01, // gamepad
        0x85, 0x01, 0x09, 0x30, 0x09, 0x31, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95, 0x02,
        0x81, 0x02, // X, Y
        0x05, 0x09, 0x19, 0x01, 0x29, 0x0E, 0x25, 0x01, 0x75, 0x01, 0x95, 0x0E, 0x81, 0x02, 0x75,
        0x02, 0x95, 0x01, 0x81, 0x01, // buttons 1-14, pad
        0x06, 0x00, 0xFF, 0x85, 0x11, 0x09, 0x20, 0x75, 0x08, 0x95, 0x4D, 0x81,
        0x02, // 0x11: 77 B
        0xC0,
    ];
    let l = Layout::parse(&d).unwrap();
    assert!(
        l.fields()
            .iter()
            .any(|f| f.page == page::BUTTONS && f.id == 1)
    );
    // Button 2 held, the sticks centred.
    let s = read(&l, &[1, 0x80, 0x80, 0b10, 0]).unwrap();
    assert_eq!(s.buttons & 0b10, 0b10);
}

#[test]
fn a_descriptor_cut_after_its_inputs_keeps_them() {
    // R945: a bond keeps a descriptor's first 256 bytes; a PS4 controller's
    // is 356, its report 1 first. Cut inside the vendor reports after it,
    // the parse stops there and report 1 reads as from the whole one.
    let mut d = [0u8; 356];
    let head = [
        0x05, 0x01, 0x09, 0x05, 0xA1, 0x01, // gamepad
        0x85, 0x01, 0x09, 0x30, 0x09, 0x31, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95, 0x02,
        0x81, 0x02, // X, Y
        0x05, 0x09, 0x19, 0x01, 0x29, 0x0E, 0x25, 0x01, 0x75, 0x01, 0x95, 0x0E, 0x81, 0x02, 0x75,
        0x02, 0x95, 0x01, 0x81, 0x01, // buttons 1-14, pad
    ];
    d[..head.len()].copy_from_slice(&head);
    // vendor feature reports to the end (ID, usage, 8-bit, count 1)
    let mut at = head.len();
    while at + 10 < d.len() {
        d[at..at + 9].copy_from_slice(&[0x85, 0x20, 0x09, 0x21, 0x75, 0x08, 0x95, 0x01, 0xB1]);
        d[at + 9] = 0x02;
        at += 10;
    }
    d[at] = 0xC0;
    let whole = Layout::parse(&d[..=at]).unwrap();
    assert!(at + 1 > 256);
    let mut cut = Layout::parse(&[]).unwrap();
    let _ = cut.parse_into(&d[..256]);
    assert!(!cut.fields().is_empty());
    let report = [1, 0x80, 0x80, 0b10, 0];
    assert_eq!(
        read(&cut, &report).unwrap().buttons,
        read(&whole, &report).unwrap().buttons
    );
    assert_eq!(read(&cut, &report).unwrap().buttons & 0b10, 0b10);
}

#[test]
fn a_ps4_controllers_dpad_right_stick_and_triggers_are_read() {
    // report 1: X Y Z Rz (8 bits each), the hat (4 bits, 0-7, 8 released),
    // 14 buttons, 6 bits pad, Rx Ry (8 bits each): the PS4 controller's
    // Bluetooth report 1 as it arrived on the X51v (bthid-0005)
    let d = [
        0x05, 0x01, 0x09, 0x05, 0xA1, 0x01, 0x85, 0x01, 0x09, 0x30, 0x09, 0x31, 0x09, 0x32, 0x09,
        0x35, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95, 0x04, 0x81, 0x02, // sticks
        0x09, 0x39, 0x15, 0x00, 0x25, 0x07, 0x75, 0x04, 0x95, 0x01, 0x81, 0x42, // hat
        0x05, 0x09, 0x19, 0x01, 0x29, 0x0E, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x0E, 0x81,
        0x02, // 14 buttons
        0x75, 0x06, 0x95, 0x01, 0x81, 0x01, // pad
        0x05, 0x01, 0x09, 0x33, 0x09, 0x34, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95, 0x02,
        0x81, 0x02, // triggers
        0xC0,
    ];
    let l = Layout::parse(&d).unwrap();
    // released: hat 8; Cross held (button 2)
    let s = read(&l, &[1, 0x7A, 0x7A, 0x7C, 0x81, 0x28, 0x00, 0x00, 0, 0]).unwrap();
    assert_eq!((s.hat, s.buttons), (HAT_NONE, 0b10));
    // D-pad right (2), the right stick pushed, R2 pulled all the way
    let s = read(&l, &[1, 0x7A, 0x7A, 0x00, 0xFF, 0x02, 0x00, 0x00, 0, 0xFF]).unwrap();
    assert_eq!((s.hat, s.z, s.rz, s.ry), (2, 0, 255, 255));
    // a device with no hat says released, not up
    assert_eq!(State::default().hat, HAT_NONE);
}

/// R1127: a report of one ID says nothing of another's: a controller's
/// Guide key in its own report lets go of nothing held, so no button is
/// pressed a second time as the next report comes; its own report does.
#[test]
fn a_pads_other_report_lets_go_of_nothing_held() {
    // ID 1: X, Y (0-255), a hat (0-7), four buttons; ID 2: a consumer key
    let d: &[u8] = &[
        0x05, 0x01, 0x09, 0x05, 0xA1, 0x01, 0x85, 0x01, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08,
        0x95, 0x02, 0x09, 0x30, 0x09, 0x31, 0x81, 0x02, 0x25, 0x07, 0x75, 0x04, 0x95, 0x01, 0x09,
        0x39, 0x81, 0x42, 0x05, 0x09, 0x19, 0x01, 0x29, 0x04, 0x25, 0x01, 0x75, 0x01, 0x95, 0x04,
        0x81, 0x02, 0x85, 0x02, 0x05, 0x0C, 0x19, 0x00, 0x2A, 0xFF, 0x03, 0x26, 0xFF, 0x03, 0x75,
        0x10, 0x95, 0x01, 0x81, 0x00, 0xC0,
    ];
    let l = Layout::parse(d).unwrap();
    let mut k = keymap::Keys::new();
    // the stick right, the D-pad right, the first button
    let held = read_held(&l, &[1, 255, 128, 0x12], k.last()).unwrap();
    assert_eq!((held.dx, held.dy, held.hat, held.buttons), (255, 128, 2, 1));
    k.hold(&held);
    let guide = read_held(&l, &[2, 0x23, 0x02], k.last()).unwrap();
    assert_eq!(guide.media, 0x223);
    assert_eq!(State { media: 0, ..guide }, held, "all still held");
    k.hold(&guide);
    let up = read_held(&l, &[1, 128, 128, 0x08], k.last()).unwrap();
    assert_eq!((up.dx, up.hat, up.buttons), (128, HAT_NONE, 0), "let go");
    assert_eq!(up.media, 0x223, "Guide still down: only its report ends it");
}
