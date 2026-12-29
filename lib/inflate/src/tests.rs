//! Against Python's `zlib` (the packer): fixtures made by it, decoded
//! byte for byte; damage of every kind refused without a panic or a write
//! past the output.

use super::*;

/// (name, packed, original): made by `zlib.compress` at the level named
/// (0: stored blocks; `fixed`: the fixed code, `Z_FIXED`; the rest dynamic;
/// `mixed`: dynamic blocks with flushes' empty stored blocks between, so a
/// stored block starts after bits the decoder read ahead).
const CASES: [(&str, &[u8], &[u8]); 7] = [
    (
        "mixed",
        include_bytes!("data/mixed.zz"),
        include_bytes!("data/mixed.raw"),
    ),
    (
        "text9",
        include_bytes!("data/text9.zz"),
        include_bytes!("data/text9.raw"),
    ),
    (
        "text1",
        include_bytes!("data/text1.zz"),
        include_bytes!("data/text1.raw"),
    ),
    (
        "rand0",
        include_bytes!("data/rand0.zz"),
        include_bytes!("data/rand0.raw"),
    ),
    (
        "rand6",
        include_bytes!("data/rand6.zz"),
        include_bytes!("data/rand6.raw"),
    ),
    (
        "runs9",
        include_bytes!("data/runs9.zz"),
        include_bytes!("data/runs9.raw"),
    ),
    (
        "fixed",
        include_bytes!("data/fixed.zz"),
        include_bytes!("data/fixed.raw"),
    ),
];

#[test]
fn every_block_type_decodes_as_zlib_made_it() {
    for (name, z, raw) in CASES {
        let mut out = vec![0u8; raw.len()];
        assert_eq!(zlib(z, &mut out), Ok(raw.len()), "{name}");
        assert_eq!(out, raw, "{name}");
    }
}

/// The same, a part at a time (an icon's picture beside a moving sky): any
/// part's size gives the same bytes, and the same unpacker takes the next
/// stream after one that failed.
#[test]
fn a_stream_unpacked_in_parts_is_the_whole_ones_bytes() {
    let mut u = Unpacker::new();
    for (name, z, raw) in CASES {
        for bytes in [1, 7, 512, 8192] {
            let mut out = vec![0u8; raw.len()];
            u.restart();
            assert!(u.zlib(&z[..z.len() / 2], &mut out, usize::MAX).is_err());
            u.restart();
            let mut parts = 0;
            let n = loop {
                parts += 1;
                if let Some(n) = u.zlib(z, &mut out, bytes).unwrap() {
                    break n;
                }
                assert!(parts <= raw.len() + 2, "{name} by {bytes}: it ends");
            };
            assert_eq!((n, &out[..]), (raw.len(), raw), "{name} by {bytes}");
        }
    }
}

#[test]
fn too_small_an_output_is_full_never_a_write_past_it() {
    for (name, z, raw) in CASES {
        let mut out = vec![0u8; raw.len() - 1];
        assert_eq!(zlib(z, &mut out), Err(Error::Full), "{name}");
    }
}

#[test]
fn every_truncation_is_refused() {
    for (name, z, raw) in CASES {
        for n in 0..z.len() {
            let mut out = vec![0u8; raw.len()];
            assert!(zlib(&z[..n], &mut out).is_err(), "{name} cut at {n}");
        }
    }
}

/// Every single bit flipped in every fixture: an error or a result inside
/// the output, never a panic. Adler-32 is the format's only check and
/// isn't perfect (a flip in a dynamic block's code table can change many
/// bytes whose sums cancel): changed output may pass at most once in
/// 10,000 flips (measured: 1 of ~136,000).
#[test]
fn every_bit_flipped_is_refused_or_caught() {
    let (mut flips, mut passed_changed) = (0u32, 0u32);
    for (name, z, raw) in CASES {
        let mut bad = z.to_vec();
        for i in 0..z.len() {
            for bit in 0..8 {
                bad[i] ^= 1 << bit;
                flips += 1;
                let mut out = vec![0u8; raw.len() + 64];
                if let Ok(n) = zlib(&bad, &mut out) {
                    assert!(n <= out.len(), "{name} {i}:{bit}");
                    passed_changed += u32::from(&out[..n] != raw);
                }
                bad[i] ^= 1 << bit;
            }
        }
    }
    assert!(
        passed_changed * 10_000 <= flips,
        "{passed_changed} of {flips}"
    );
}

#[test]
fn headers_the_format_forbids_are_refused() {
    let (_, z, raw) = CASES[0];
    let mut out = vec![0u8; raw.len()];
    for head in [[0x78, 0x9D], [0x79, 0x9C], [0x88, 0x9C], [0x78, 0xBB]] {
        let mut bad = z.to_vec();
        bad[..2].copy_from_slice(&head);
        assert_eq!(zlib(&bad, &mut out), Err(Error::Header), "{head:02x?}");
    }
    assert_eq!(zlib(&[0x78], &mut out), Err(Error::Truncated));
}

#[test]
fn a_reference_before_the_start_is_refused() {
    // Fixed block: literal 'a', then length 3 (code 257) at distance 2
    // (code 1): one byte back is all there is.
    // Bits (first first): 1 (last) 10 (fixed), 'a' = 0x61 -> 8-bit code
    // 0x30 + 0x61 = 0x91, length 257 -> 7-bit code 1, distance code 1 (5
    // bits).
    let mut bits = Vec::new();
    let mut put = |v: u32, n: u32, msb_first: bool| {
        for k in 0..n {
            let s = if msb_first { n - 1 - k } else { k };
            bits.push((v >> s) & 1);
        }
    };
    put(1, 1, false);
    put(1, 2, false);
    put(0x91, 8, true);
    put(1, 7, true);
    put(1, 5, true);
    put(0, 7, true);
    let mut bytes = vec![0u8; bits.len().div_ceil(8)];
    for (i, b) in bits.iter().enumerate() {
        bytes[i / 8] |= (*b as u8) << (i % 8);
    }
    let mut out = [0u8; 16];
    assert_eq!(inflate(&bytes, &mut out), Err(Error::Distance));
}

#[test]
fn paeth_undone_restores_the_plane() {
    let (w, h) = (37, 23);
    let plane: Vec<u8> = (0..w * h)
        .map(|i| ((i * 7919 + (i / w) * 31) % 251) as u8)
        .collect();
    // Filtered as the packer does.
    let at = |x: usize, y: usize| plane[y * w + x];
    let mut f = vec![0u8; w * h];
    for y in 0..h {
        for x in 0..w {
            let a = if x > 0 { at(x - 1, y) } else { 0 };
            let b = if y > 0 { at(x, y - 1) } else { 0 };
            let c = if x > 0 && y > 0 { at(x - 1, y - 1) } else { 0 };
            f[y * w + x] = at(x, y).wrapping_sub(paeth(a, b, c));
        }
    }
    unpaeth(&mut f, w, h);
    assert_eq!(f, plane);
    // Too short: left alone.
    let mut short = vec![9u8; 10];
    unpaeth(&mut short, w, h);
    assert_eq!(short, vec![9u8; 10]);
}

#[test]
fn adler32_matches_rfc_1950s_example() {
    assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
    assert_eq!(adler32(b""), 1);
}

/// Our packer's output, read back: every fixture, empty input, and a
/// photo-like plane through the Paeth filter.
#[test]
fn what_the_packer_makes_decodes_to_the_original() {
    let plane: Vec<u8> = (0..480 * 64)
        .map(|i: usize| ((i % 480) / 3 + (i / 480) * 2 + ((i * 2_654_435_761) >> 29) % 5) as u8)
        .collect();
    let filtered = pack::paeth_filter(&plane, 480, 64);
    let inputs: Vec<&[u8]> = CASES
        .iter()
        .map(|c| c.2)
        .chain([&[][..], &filtered[..], &[7u8; 70_000][..]])
        .collect();
    for (k, raw) in inputs.iter().enumerate() {
        let z = pack::zlib(raw);
        let mut out = vec![0u8; raw.len()];
        assert_eq!(zlib(&z, &mut out), Ok(raw.len()), "input {k}");
        assert_eq!(&out, raw, "input {k}");
    }
    let mut back = filtered.clone();
    unpaeth(&mut back, 480, 64);
    assert_eq!(back, plane);
    // Packs: the filtered plane well under half.
    assert!(pack::zlib(&filtered).len() * 2 < filtered.len());
}

/// Planes for the `RPPL` tests: a photo-like gradient with noise, every
/// byte value, a flat plane, single rows and columns (the edges' rules).
fn rppl_cases() -> Vec<(Vec<u8>, usize, usize)> {
    let photo: Vec<u8> = (0..97 * 61)
        .map(|i: usize| ((i % 97) * 2 + (i / 97) + ((i * 2_654_435_761) >> 28) % 7) as u8)
        .collect();
    let every: Vec<u8> = (0..=255u8).cycle().take(256 * 3).collect();
    // Worst case for the differences: +-128 jumps.
    let jumps: Vec<u8> = (0..40 * 40)
        .map(|i| if (i / 40 + i) % 2 == 0 { 0 } else { 128 })
        .collect();
    vec![
        (photo, 97, 61),
        (every, 256, 3),
        (vec![200; 33 * 17], 33, 17),
        (jumps, 40, 40),
        ((0..50).map(|i| (i * 37) as u8).collect(), 50, 1),
        ((0..50).map(|i| (i * 91) as u8).collect(), 1, 50),
        (vec![255], 1, 1),
    ]
}

/// The test image's generated sky (what a checkout without
/// `local/wallpapers` builds, shell/today/build.rs `sky`): 480 x 640 rows
/// of one value each, and its half-size U and V.
fn generated_sky() -> Vec<(Vec<u8>, usize, usize)> {
    let (w, h) = (480usize, 640usize);
    let y = (0..h).flat_map(|r| std::iter::repeat_n((24 + r * 255 / (h - 1) * 90 / 255) as u8, w));
    let uv = |a: usize, b: usize, up: bool| -> Vec<u8> {
        (0..h / 2)
            .flat_map(|r| {
                let t = r * 255 / (h / 2 - 1) * b / 255;
                std::iter::repeat_n((if up { a + t } else { a - t }) as u8, w / 2)
            })
            .collect()
    };
    vec![
        (y.collect(), w, h),
        (uv(150, 40, false), w / 2, h / 2),
        (uv(118, 30, true), w / 2, h / 2),
    ]
}

/// Any picture round-trips at every adaptation rate, not only the one the
/// packer picks: the generated sky (flat rows drive the probabilities to
/// their ends, where a decoder normalising once fell out of step with the
/// encoder, R208), all one value, noise, one row, one column, every value
/// with clear low bits.
#[test]
fn rppl_every_picture_round_trips_at_every_rate() {
    let noise: Vec<u8> = (0..300 * 200u32)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8)
        .collect();
    let mut sets: Vec<Vec<(Vec<u8>, usize, usize)>> = vec![
        generated_sky(),
        vec![(vec![0; 480 * 64], 480, 64)],
        vec![(vec![255; 480 * 64], 480, 64)],
        vec![(noise, 300, 200)],
        vec![((0..480).map(|i| (i * 7) as u8).collect(), 480, 1)],
        vec![((0..640).map(|i| (i * 3) as u8 & 0xF0).collect(), 1, 640)],
    ];
    sets.extend(rppl_cases().into_iter().map(|c| vec![c]));
    for (k, set) in sets.iter().enumerate() {
        let planes: Vec<(&[u8], usize, usize)> =
            set.iter().map(|(p, w, h)| (&p[..], *w, *h)).collect();
        let dims: Vec<(usize, usize)> = planes.iter().map(|&(_, w, h)| (w, h)).collect();
        let want: Vec<u8> = planes
            .iter()
            .flat_map(|&(p, _, _)| p.iter().copied())
            .collect();
        let mut zs: Vec<Vec<u8>> = plane::RATES
            .map(|r| plane::pack::pack_planes_at(&planes, r))
            .collect();
        zs.push(plane::pack::pack_planes(&planes));
        for (j, z) in zs.iter().enumerate() {
            let mut out = vec![0u8; want.len()];
            assert_eq!(
                unpack_planes(z, &dims, &mut out),
                Ok(want.len()),
                "set {k}, try {j}"
            );
            assert!(out == want, "set {k}, try {j}: wrong bytes");
        }
    }
}

/// Every case packed alone and all together decodes byte for byte, and
/// the photo-like plane packs well under half.
#[test]
fn rppl_planes_decode_to_the_original() {
    let cases = rppl_cases();
    for (k, (px, w, h)) in cases.iter().enumerate() {
        let z = plane::pack::pack_planes(&[(px, *w, *h)]);
        let mut out = vec![0u8; w * h];
        assert_eq!(
            unpack_planes(&z, &[(*w, *h)], &mut out),
            Ok(w * h),
            "case {k}"
        );
        assert_eq!(&out, px, "case {k}");
    }
    let all: Vec<(&[u8], usize, usize)> = cases[..4]
        .iter()
        .map(|(p, w, h)| (&p[..], *w, *h))
        .collect();
    let dims: Vec<(usize, usize)> = all.iter().map(|&(_, w, h)| (w, h)).collect();
    let z = plane::pack::pack_planes(&all);
    let total: usize = dims.iter().map(|&(w, h)| w * h).sum();
    let mut out = vec![0u8; total + 9];
    assert_eq!(unpack_planes(&z, &dims, &mut out), Ok(total));
    let want: Vec<u8> = all
        .iter()
        .flat_map(|&(p, _, _)| p.iter().copied())
        .collect();
    assert_eq!(&out[..total], &want[..]);
    assert_eq!(out[total..], [0u8; 9], "nothing written past the planes");
    let photo = &cases[0].0;
    assert!(plane::pack::pack_planes(&[(photo, 97, 61)]).len() * 2 < photo.len());
}

/// Damage anywhere is an error or (a flipped bit the coder never needed)
/// the original exactly, never a panic, wrong pixels or a write past
/// `dst`: each byte flipped, every cut short, sizes the caller didn't ask
/// for, a `dst` too small.
#[test]
fn rppl_damage_is_refused() {
    let (px, w, h) = rppl_cases().swap_remove(0);
    let z = plane::pack::pack_planes(&[(&px, w, h)]);
    let mut out = vec![0u8; w * h];
    for i in 0..z.len() {
        let mut bad = z.clone();
        bad[i] ^= 0x41;
        match unpack_planes(&bad, &[(w, h)], &mut out) {
            Err(_) => {}
            Ok(n) => assert!(n == w * h && out == px, "byte {i} flipped: wrong pixels"),
        }
    }
    for n in 0..z.len() {
        assert!(
            unpack_planes(&z[..n], &[(w, h)], &mut out).is_err(),
            "cut at {n}"
        );
    }
    assert_eq!(unpack_planes(&z, &[(h, w)], &mut out), Err(Error::Header));
    assert_eq!(
        unpack_planes(&z, &[(w, h), (1, 1)], &mut out),
        Err(Error::Header)
    );
    assert_eq!(
        unpack_planes(&z, &[(w, h)], &mut out[..w * h - 1]),
        Err(Error::Full)
    );
    // Random bytes behind a good header: refused, no panic.
    let mut junk = z[..15].to_vec();
    junk.extend((0..4000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8));
    assert!(unpack_planes(&junk, &[(w, h)], &mut out).is_err());
}
