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

fn reader(t: &[u8]) -> impl FnMut(u32, &mut [u8]) -> bool + '_ {
    |at, buf| match t.get(at as usize..at as usize + buf.len()) {
        Some(s) => {
            buf.copy_from_slice(s);
            true
        }
        None => false,
    }
}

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
    let mut r = reader(&t);
    let p = find_pad(&mut r, t.len() as u32, 0x054C, 0x09CC)
        .unwrap()
        .unwrap();
    assert_eq!(p.name(), "PS4 Controller");
    assert_eq!(p.map[Target::A as usize], source::BUTTON | 1);
    assert_eq!(p.map[Target::RightY as usize], source::AXIS | 5);
    assert_eq!(p.map[Target::DpLeft as usize], source::HAT | 8);
    let m = find_pad(&mut r, t.len() as u32, 0x045E, 0x0028)
        .unwrap()
        .unwrap();
    assert_eq!(
        m.map[Target::RightY as usize],
        source::AXIS | source::INVERT | 1
    );
    assert_eq!(
        find_pad(&mut r, t.len() as u32, 0x054C, 0x05C4).unwrap(),
        None
    );
    assert_eq!(find_pad(&mut r, t.len() as u32, 0, 0).unwrap(), None);
}

#[test]
fn a_ps4_report_reads_as_the_standard_controls() {
    let (t, _) = pack::pads(SDL);
    let p = find_pad(&mut reader(&t), t.len() as u32, 0x054C, 0x09CC)
        .unwrap()
        .unwrap();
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
    let p = find_pad(&mut reader(&t), t.len() as u32, 0x045E, 0x0028)
        .unwrap()
        .unwrap();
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
    assert_eq!(p.name(), "Standard layout");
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
    let len = t.len() as u32;
    let mut r = reader(&t);
    let addr = |a: [u8; 6]| Known {
        addr: Some(a),
        ..Known::default()
    };
    assert_eq!(
        quirks(&mut r, len, &addr([0x00, 0x11, 0x22, 1, 2, 3])).unwrap(),
        quirk::NO_ROLE_SWITCH | quirk::NO_ABSOLUTE_VOLUME
    );
    assert_eq!(
        quirks(&mut r, len, &addr([0x00, 0x33, 0x44, 1, 2, 3])).unwrap(),
        0
    );
    let name = Known {
        name: Some(b"Sample Headset Pro"),
        ..Known::default()
    };
    assert_eq!(quirks(&mut r, len, &name).unwrap(), quirk::NO_ROLE_SWITCH);
    let short = Known {
        name: Some(b"Sample"),
        ..Known::default()
    };
    assert_eq!(quirks(&mut r, len, &short).unwrap(), 0);
    let ids = Known {
        ids: Some((0x0A12, 0x0001)),
        maker: Some(0x0023),
        ..Known::default()
    };
    assert_eq!(
        quirks(&mut r, len, &ids).unwrap(),
        quirk::NO_ROLE_SWITCH | quirk::NO_ABSOLUTE_VOLUME
    );
}

#[test]
fn damaged_tables_are_refused_whole() {
    let (t, _) = pack::pads(SDL);
    let len = t.len() as u32;
    let refused =
        |t: &[u8], len: u32| find_pad(&mut reader(t), len, 0x054C, 0x09CC) == Err(Error::Malformed);
    // cut short, one byte long, another kind, another magic, a count
    // that doesn't fill it, a record size not ours
    assert!(refused(&t[..t.len() - 1], len - 1));
    assert!(refused(&[0u8; 1], 1));
    let mut k = t.clone();
    k[5] = KIND_QUIRKS;
    assert!(refused(&k, len));
    let mut m = t.clone();
    m[0] = b'X';
    assert!(refused(&m, len));
    let mut c = t.clone();
    c[8] = 3;
    assert!(refused(&c, len));
    let mut s = t.clone();
    s[6] = 99;
    assert!(refused(&s, len));
    // a reader that fails is said so
    let mut fail = |_: u32, _: &mut [u8]| false;
    assert_eq!(find_pad(&mut fail, len, 1, 1), Err(Error::Read));
    // a quirks table read as pads
    let (q, _) = pack::quirks(AOSP);
    assert!(refused(&q, q.len() as u32));
}

#[test]
fn names_keep_whole_characters() {
    let p = Pad::new(1, 2, "ÉÉÉÉÉÉÉÉÉÉÉÉÉÉÉÉÉÉÉÉÉÉÉÉ", [0; 27]);
    assert_eq!(p.name().chars().count(), 20);
    let q = Pad::from_bytes(&p.to_bytes());
    assert_eq!(q, p);
}

/// The whole downloads (local only, not in the repository): every row
/// accounted for, the tables sorted, the owner's PS4 controller found.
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
    let keys: Vec<u32> = t[HEADER..]
        .chunks(PAD_RECORD)
        .map(|r| {
            u32::from(u16::from_le_bytes([r[0], r[1]])) << 16
                | u32::from(u16::from_le_bytes([r[2], r[3]]))
        })
        .collect();
    assert!(keys.windows(2).all(|w| w[0] < w[1]));
    for (v, p) in [(0x054C, 0x05C4), (0x054C, 0x09CC), (0x054C, 0x0CE6)] {
        let pad = find_pad(&mut reader(&t), t.len() as u32, v, p).unwrap();
        assert!(pad.is_some(), "{v:04x}:{p:04x}");
    }
    let aosp = std::fs::read_to_string(root.join("aosp-interop/interop_database.conf")).unwrap();
    let (q, rep) = pack::quirks(&aosp);
    std::println!("quirks: {} ({} bytes)", rep.line(), q.len());
    assert!(rep.kept > 100);
}

/// The same lookups with the table fed in pieces of every size (the card's
/// FAT reads a file front to back, a cluster at a time): the same answer,
/// and a table cut, padded or of the wrong kind refused whole.
#[test]
fn streamed_lookups_match_and_refuse_damage() {
    let (t, _) = pack::pads(SDL);
    let (q, _) = pack::quirks(AOSP);
    for size in [1usize, 7, 98, 512, 4096] {
        let feed = |t: &[u8]| {
            let t = t.to_vec();
            move |f: &mut dyn FnMut(&[u8])| {
                for c in t.chunks(size) {
                    f(c);
                }
                true
            }
        };
        let p = find_pad_streamed(&mut feed(&t), 0x054C, 0x09CC)
            .unwrap()
            .unwrap();
        assert_eq!(p.name(), "PS4 Controller", "pieces of {size}");
        assert_eq!(find_pad_streamed(&mut feed(&t), 1, 1).unwrap(), None);
        let d = Known {
            addr: Some([0x00, 0x11, 0x22, 1, 2, 3]),
            ..Known::default()
        };
        assert_eq!(
            quirks_streamed(&mut feed(&q), &d).unwrap(),
            quirk::NO_ROLE_SWITCH | quirk::NO_ABSOLUTE_VOLUME
        );
        let mut cut = t.clone();
        cut.pop();
        assert_eq!(
            find_pad_streamed(&mut feed(&cut), 0x054C, 0x09CC),
            Err(Error::Malformed)
        );
        let mut long = t.clone();
        long.push(0);
        assert_eq!(
            find_pad_streamed(&mut feed(&long), 0x054C, 0x09CC),
            Err(Error::Malformed)
        );
        assert_eq!(
            find_pad_streamed(&mut feed(&q), 0x054C, 0x09CC),
            Err(Error::Malformed)
        );
    }
    let mut unread = |_: &mut dyn FnMut(&[u8])| false;
    assert_eq!(find_pad_streamed(&mut unread, 1, 1), Err(Error::Read));
}
