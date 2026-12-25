//! The tables: packed from real rows (SDL's database, Android's list),
//! looked up, applied to a report, and refused when damaged.

extern crate std;
use super::*;
use std::vec::Vec;

/// Rows as SDL's database has them (2026-12-10): Sony's own PS4
/// controller, a Microsoft pad with an inverted axis, a row for Linux
/// (skipped), an XInput row with no IDs (skipped), and a second row for
/// the same IDs (skipped).
const SDL: &str = "\
# Windows
030000004c050000cc09000000000000,PS4 Controller,a:b1,b:b2,back:b8,dpdown:h0.4,dpleft:h0.8,dpright:h0.2,dpup:h0.1,guide:b12,leftshoulder:b4,leftstick:b10,lefttrigger:a3,leftx:a0,lefty:a1,rightshoulder:b5,rightstick:b11,righttrigger:a4,rightx:a2,righty:a5,start:b9,touchpad:b13,x:b0,y:b3,platform:Windows,
030000005e0400002800000000000000,Microsoft Dual Strike,a:b3,b:b2,back:b4,dpdown:h0.4,dpleft:h0.8,dpright:h0.2,dpup:h0.1,leftshoulder:b6,lefttrigger:b8,rightshoulder:b7,rightx:a0,righty:a1~,start:b5,x:b1,y:b0,platform:Windows,
030000004c050000cc09000000000000,PS4 Controller again,a:b9,platform:Windows,
xinput,XInput Controller,a:b0,b:b1,platform:Windows,
050000004c050000cc09000000010000,PS4 Controller,a:b0,b:b1,platform:Linux,
";

fn ps4_axes() -> Axes {
    // the PS4's descriptor: X, Y, Z, Rx, Ry, Rz, each 0-255
    Axes {
        present: 0b11_1111,
        min: [0; AXES],
        max: [255, 255, 255, 255, 255, 255, 0, 0],
    }
}

#[test]
fn sdl_rows_pack_and_are_found() {
    let (t, rep) = pack::pads(SDL);
    assert_eq!(rep.kept, 2, "{}", rep.line());
    assert_eq!(rep.skipped.values().sum::<usize>(), 3, "{}", rep.line());
    let p = find_pad_in(&t, 0x054C, 0x09CC).unwrap();
    assert_eq!((p.vendor, p.product), (0x054C, 0x09CC));
    assert_eq!(p.map[Target::A as usize], source::BUTTON | 1);
    assert_eq!(p.map[Target::RightY as usize], source::AXIS | 5);
    assert_eq!(p.map[Target::DpLeft as usize], source::HAT | 8);
    assert_eq!(p.map[Target::Paddle1 as usize], source::NONE);
    let m = find_pad_in(&t, 0x045E, 0x0028).unwrap();
    assert_eq!(
        m.map[Target::RightY as usize],
        source::AXIS | source::INVERT | 1
    );
    assert_eq!(find_pad_in(&t, 0x054C, 0x05C4), None);
    assert_eq!(find_pad_in(&t, 0x045E, 0x09CC), None);
    assert_eq!(find_pad_in(&t, 0, 0), None);
}

#[test]
fn a_ps4_report_reads_as_the_standard_controls() {
    let (t, _) = pack::pads(SDL);
    let p = find_pad_in(&t, 0x054C, 0x09CC).unwrap();
    // cross (button 2), R1 (button 6); the D-pad right; left stick full
    // left, right stick centred, left trigger full
    let mut s = State {
        buttons: 1 << 1 | 1 << 5,
        hat: 2,
        axes: [0, 128, 128, 255, 0, 128, 0, 0],
        ..State::default()
    };
    let g = p.apply(&ps4_axes(), &s);
    assert!(g.held(Target::A) && g.held(Target::RightShoulder) && g.held(Target::DpRight));
    assert!(!g.held(Target::B) && !g.held(Target::DpUp) && !g.held(Target::DpDown));
    assert_eq!(g.axes[0], -32_768, "left x");
    assert!(g.axes[2].abs() < 200, "right x centred: {}", g.axes[2]);
    assert_eq!(g.axes[4], 32_767, "left trigger");
    assert_eq!(g.axes[5], 0, "right trigger");
    // a diagonal sets both directions
    s.hat = 3;
    let g = p.apply(&ps4_axes(), &s);
    assert!(g.held(Target::DpRight) && g.held(Target::DpDown));
}

#[test]
fn an_inverted_axis_reads_inverted() {
    let (t, _) = pack::pads(SDL);
    let p = find_pad_in(&t, 0x045E, 0x0028).unwrap();
    let axes = Axes {
        present: 0b11,
        min: [-512, -512, 0, 0, 0, 0, 0, 0],
        max: [511, 511, 0, 0, 0, 0, 0, 0],
    };
    let mut s = State::default();
    s.axes[1] = -512;
    let g = p.apply(&axes, &s);
    assert_eq!(g.axes[3], 32_767, "up inverted is down");
}

#[test]
fn an_unlisted_pad_gets_the_standard_layout() {
    let p = Pad::standard();
    let s = State {
        buttons: 1,
        hat: 0,
        ..State::default()
    };
    let g = p.apply(&ps4_axes(), &s);
    assert!(g.held(Target::A) && g.held(Target::DpUp));
}

#[test]
fn values_parse_as_sdl_writes_them() {
    use pack::parse_source as p;
    assert_eq!(p("b12"), Some(source::BUTTON | 12));
    assert_eq!(p("a3~"), Some(source::AXIS | source::INVERT | 3));
    assert_eq!(p("+a2"), Some(source::AXIS | source::PLUS | 2));
    assert_eq!(p("-a1"), Some(source::AXIS | source::MINUS | 1));
    assert_eq!(p("h0.4"), Some(source::HAT | 4));
    for bad in [
        "", "b", "b99", "a16", "h0.0", "h0.16", "x1", "+b1", "b1~", "h0",
    ] {
        assert_eq!(p(bad), None, "{bad}");
    }
    assert_eq!(
        pack::guid_ids("030000004c050000cc09000000000000"),
        Some((0x054C, 0x09CC))
    );
    assert_eq!(pack::guid_ids("xinput"), None);
    assert_eq!(pack::guid_ids("03000000ffff0000ffff00ff00000000"), None);
}

/// Android's format, sections this host uses and one it doesn't.
const AOSP: &str = "\
# a comment
[INTEROP_DISABLE_ROLE_SWITCH]
00:11:22 = Address_Based
Sample Headset = Name_Based
0X0A12-0X0001 = Vndr_Prdt_Based

[INTEROP_DISABLE_LE_SECURE_CONNECTIONS]
00:33:44 = Address_Based

[INTEROP_DISABLE_ABSOLUTE_VOLUME]
00:11:22 = Address_Based
0X0023 = Manufacturer_Based
00:01:03-0X00AB = SSR_Max_Lat_Based
zz:11:22 = Address_Based
";

#[test]
fn android_rows_pack_merge_and_match() {
    let (t, rep) = pack::quirks(AOSP);
    // the address in two sections merged into one record
    assert_eq!(rep.kept, 4, "{}", rep.line());
    assert_eq!(rep.skipped.values().sum::<usize>(), 3, "{}", rep.line());
    let addr = |a: [u8; 6]| Known {
        addr: Some(a),
        ..Known::default()
    };
    assert_eq!(
        quirks_in(&t, &addr([0x00, 0x11, 0x22, 1, 2, 3])),
        quirk::NO_ROLE_SWITCH | quirk::NO_ABSOLUTE_VOLUME
    );
    assert_eq!(quirks_in(&t, &addr([0x00, 0x33, 0x44, 1, 2, 3])), 0);
    let name = Known {
        name: Some(b"Sample Headset Pro"),
        ..Known::default()
    };
    assert_eq!(quirks_in(&t, &name), quirk::NO_ROLE_SWITCH);
    let short = Known {
        name: Some(b"Sample"),
        ..Known::default()
    };
    assert_eq!(quirks_in(&t, &short), 0);
    let ids = Known {
        ids: Some((0x0A12, 0x0001)),
        maker: Some(0x0023),
        ..Known::default()
    };
    assert_eq!(
        quirks_in(&t, &ids),
        quirk::NO_ROLE_SWITCH | quirk::NO_ABSOLUTE_VOLUME
    );
}

/// A layout past the first 128 (its number two bytes long), one that moves
/// every control, and a vendor of more than 255 products.
#[test]
fn many_layouts_and_products_are_each_found() {
    let row = |v: u16, p: u16, map: &[u8; 27]| {
        let mut s = std::format!(
            "03000000{:04x}0000{:04x}000000000000,Pad,",
            v.swap_bytes(),
            p.swap_bytes()
        );
        for (n, b) in NAMES.iter().zip(map) {
            s += &std::format!("{n}:b{},", b & 31);
        }
        s + "platform:Windows,\n"
    };
    let map = |i: u16| {
        core::array::from_fn(|k| {
            source::BUTTON | (usize::from(i) >> (k % 9)) as u8 & 1 | (k as u8 & 0xE)
        })
    };
    let text: std::string::String = (0..300).map(|i| row(0x1234, i, &map(i))).collect();
    let (t, rep) = pack::pads(&text);
    assert_eq!(rep.kept, 300);
    for i in 0..300 {
        assert_eq!(find_pad_in(&t, 0x1234, i).unwrap().map, map(i), "{i}");
    }
    assert_eq!(find_pad_in(&t, 0x1234, 300), None);
}

/// Cut anywhere or with any byte turned, a table ends a lookup or gives a
/// wrong answer, never a panic or a read past its end.
#[test]
fn a_damaged_table_is_never_followed_out_of_bounds() {
    let (pads, _) = pack::pads(SDL);
    let (q, _) = pack::quirks(AOSP);
    let known = Known {
        addr: Some([0x00, 0x11, 0x22, 1, 2, 3]),
        name: Some(b"Sample Headset"),
        ids: Some((1, 2)),
        maker: Some(0x23),
    };
    let look = |t: &[u8]| {
        let _ = find_pad_in(t, 0x054C, 0x09CC);
        let _ = quirks_in(t, &known);
        let _ = usb::find_usb_in(t, 1, 2);
        let _ = usb::find_keys_in(t, 9);
    };
    for t in [&pads[..], &q, usb::KEYS] {
        for n in 0..t.len() {
            look(&t[..n]);
            for x in [0x01, 0x80, 0xFF] {
                let mut t = t.to_vec();
                t[n] ^= x;
                look(&t);
            }
        }
    }
    // the last layout cut short is no layout
    let last = pads.len() - 1;
    let found = [(0x054C, 0x09CC), (0x045E, 0x0028)]
        .iter()
        .filter(|(v, p)| find_pad_in(&pads[..last], *v, *p).is_some());
    assert_eq!(found.count(), 1);
}

/// What the OS carries (`data/`): every controller and work-around whole,
/// to the table's last byte, and the owner's PS4 controller, the DualSense
/// and the emulator's own among them.
#[test]
fn the_lists_inside_the_os_are_whole() {
    let mut w = Walk(PADS);
    let n = w.u8().unwrap();
    w.take(usize::from(n) * 27).unwrap();
    let (mut ids, mut layouts) = (Vec::new(), 0);
    for _ in 0..w.u8().unwrap() {
        let v = w.u16().unwrap();
        for _ in 0..w.u8().unwrap() {
            ids.push((v, w.u16().unwrap()));
            let i = w.u8().map(u16::from).unwrap();
            let i = if i < 128 {
                i
            } else {
                (i & 0x7F) << 8 | u16::from(w.u8().unwrap())
            };
            layouts = layouts.max(i + 1);
        }
    }
    assert!(ids.len() > 800 && ids.is_sorted());
    for _ in 0..layouts {
        let mark = u32::from(w.u16().unwrap()) | u32::from(w.u16().unwrap()) << 16;
        assert!(mark >> 27 < u32::from(n));
        w.take((mark & 0x07FF_FFFF).count_ones() as usize).unwrap();
    }
    assert!(w.0.is_empty());
    for (v, p) in ids {
        let m = find_pad(v, p).unwrap().map;
        assert!(m.iter().any(|s| *s != source::NONE), "{v:04x}:{p:04x}");
    }
    let ps4 = find_pad(0x054C, 0x09CC).unwrap();
    assert_eq!(ps4.map[Target::A as usize], source::BUTTON | 1);
    assert_eq!(ps4.map[Target::DpUp as usize], source::HAT | 1);
    assert!(find_pad(0x054C, 0x05C4).is_some() && find_pad(0x054C, 0x0CE6).is_some());
    let ours = find_pad(0x5250, 0x4B01).unwrap();
    assert_eq!(ours.map[Target::Start as usize], source::BUTTON | 2);

    let mut w = Walk(QUIRKS);
    let sets = w.u8().unwrap();
    w.take(usize::from(sets) * 3).unwrap();
    let mut n = 0;
    while let Some(h) = w.u8() {
        let key = w.take(usize::from(h & 0x3F) + 1).unwrap();
        assert!(w.u8().unwrap() < sets);
        if h >> 6 == by::NAME - 1 {
            let d = Known {
                name: Some(key),
                ..Known::default()
            };
            assert_ne!(quirks(&d), 0);
        }
        n += 1;
    }
    assert!(n > 100);
}

/// The whole downloads (local only, not in the repository): every row
/// accounted for, and each one's map read back as SDL has it.
#[test]
#[ignore = "needs local/dl's downloads"]
fn the_whole_downloads_pack() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../local/dl");
    let sdl = std::fs::read_to_string(root.join("sdl-gcdb/gamecontrollerdb.txt")).unwrap();
    let (t, rep) = pack::pads(&sdl);
    std::println!("controllers: {} ({} bytes)", rep.line(), t.len());
    let rows = sdl
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .count();
    assert_eq!(rep.kept + rep.skipped.values().sum::<usize>(), rows);
    let aosp = std::fs::read_to_string(root.join("aosp-interop/interop_database.conf")).unwrap();
    let (q, rep) = pack::quirks(&aosp);
    std::println!("quirks: {} ({} bytes)", rep.line(), q.len());
    assert!(rep.kept > 100);
}
