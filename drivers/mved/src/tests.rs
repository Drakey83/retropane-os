//! The register values against the survey (docs/hw/2700g.md, "The MVED1
//! video decoder"), the job checks, and the references against a direct
//! computation, so a change can't drift from the found format unnoticed.

use super::*;

const VRAM: usize = 16 << 20;

fn frame() -> Frame420 {
    Frame420::new(64, 64).unwrap()
}

fn job(dst_stride: u32) -> Convert {
    Convert {
        frame: frame(),
        src: 0x40_0000,
        dst: 0x41_0000,
        dst_stride,
    }
}

#[test]
fn only_dells_three_registers_are_readable() {
    for off in (0..0x1000).step_by(4) {
        assert_eq!(
            may_read(off),
            [0x50, 0x80, 0xA0].contains(&off),
            "0x{off:x}"
        );
    }
    assert!(!WINDOWS.contains(&(MVED + reg::STATUS)));
    assert_eq!(MVED + 0x0FFE_0000, 0x0FFE_3000);
    assert_eq!(WINDOWS.start + 0x0FFE_0000, 0x0FFF_0000);
}

#[test]
fn the_clock_goes_on_from_wms_idle_value() {
    assert_eq!(m24clk_on(0x2), 0x3, "WM idles at 0x2, on is 0x3");
    assert_eq!(m24clk_on(0x3), 0x3);
    assert_eq!(m24clk_on(0x4), 0x5, "the divider found is kept");
    assert_eq!(m24clk_on(0x0), 0x3, "never divide by 1");
    assert_eq!(m24clk_on(0x1), 0x3);
    assert_eq!(m24clk_on(0x100), 0x103, "higher bits kept");
}

#[test]
fn the_reset_pulses_then_acknowledges_both_bits() {
    assert_eq!(RESET_SEQUENCE, [(0x00, 1), (0x00, 0), (0x88, 3)]);
}

#[test]
fn fifo_levels_decode_from_dells_bit_fields() {
    assert!(Fifo::from_reg(0).empty());
    assert_eq!(Fifo::from_reg(0).command_room(), 62);
    let f = Fifo::from_reg(5 << 6 | 7 << 13 | 3 << 21);
    assert_eq!((f.command, f.residual, f.coefficient), (5, 7, 3));
    assert_eq!(f.command_room(), 52);
    // Bits outside the three fields are ignored.
    assert!(Fifo::from_reg(0x3F | 0xFC00_0000).empty());
    assert_eq!(
        Fifo::from_reg(0x7F << 6).command_room(),
        0,
        "never negative"
    );
}

#[test]
fn frames_round_the_stride_to_256() {
    let f = frame();
    assert_eq!(f.stride, 256);
    assert_eq!(f.bytes(), 256 * 64 * 3 / 2);
    assert_eq!(f.chroma(), 256 * 64);
    assert_eq!(Frame420::new(320, 240).unwrap().stride, 512);
    assert_eq!(Frame420::new(640, 480).unwrap().stride, 768);
    assert_eq!(Frame420::new(63, 64), None);
    assert_eq!(Frame420::new(0, 64), None);
    assert_eq!(Frame420::new(2048, 64), None);
}

#[test]
fn the_test_frame_is_laid_out_imc2_style() {
    let f = frame();
    assert_eq!(test_frame_byte(&f, 0), 16);
    assert_eq!(test_frame_byte(&f, 63), luma(63, 0));
    assert_eq!(test_frame_byte(&f, 64), 0, "padding");
    assert_eq!(test_frame_byte(&f, 256 * 5 + 7), luma(7, 5));
    let c = f.chroma();
    assert_eq!(test_frame_byte(&f, c), 0x40);
    assert_eq!(test_frame_byte(&f, c + 31), 0x7E);
    assert_eq!(test_frame_byte(&f, c + 32), 0, "padding");
    assert_eq!(
        test_frame_byte(&f, c + 128),
        0xC0,
        "second half at stride / 2"
    );
    assert_eq!(test_frame_byte(&f, c + 128 + 31), 0x82);
    assert_eq!(
        test_frame_byte(&f, c + 31 * 256 + 128),
        0xC0,
        "constant down"
    );
    assert_eq!(test_frame_byte(&f, f.bytes()), 0, "past the frame");
    assert_eq!(
        test_frame_word(&f, c + 128),
        u32::from_le_bytes([0xC0, 0xBE, 0xBC, 0xBA])
    );
}

#[test]
fn the_pattern_tells_every_hypothesis_apart() {
    for cx in 0..32 {
        for cy in 0..32 {
            assert_ne!(chroma_first(cx), chroma_second(cy));
        }
    }
    let max = (0..64)
        .flat_map(|y| (0..64).map(move |x| luma(x, y)))
        .max()
        .unwrap();
    assert!(max <= 235, "studio range");
    // The YUY2 references differ in every chroma byte.
    for xb in [1u32, 3, 41, 127] {
        assert_ne!(
            yuy2_byte(ChromaOrder::UFirst, xb, 0),
            yuy2_byte(ChromaOrder::VFirst, xb, 0)
        );
    }
    // And the four RGB hypotheses all differ somewhere in the first row.
    for (i, a) in Rgb3::ALL.iter().enumerate() {
        for b in &Rgb3::ALL[i + 1..] {
            assert!(
                (0..192).any(|xb| rgb3_byte(*a, xb, 0).abs_diff(rgb3_byte(*b, xb, 0)) > 8),
                "{a:?} vs {b:?}"
            );
        }
    }
}

/// YUY2 straight from the frame bytes: the reference must agree with a
/// conversion that only reads `test_frame_byte`.
#[test]
fn the_yuy2_reference_matches_a_direct_conversion() {
    let f = frame();
    for y in 0..64u32 {
        for x in (0..64u32).step_by(2) {
            let l = |x: u32| test_frame_byte(&f, (y * 256 + x) as usize);
            let crow = f.chroma() + (y / 2 * 256) as usize;
            let a = test_frame_byte(&f, crow + (x / 2) as usize);
            let b = test_frame_byte(&f, crow + 128 + (x / 2) as usize);
            let want = [l(x), a, l(x + 1), b];
            for (k, &w) in want.iter().enumerate() {
                assert_eq!(yuy2_byte(ChromaOrder::UFirst, x * 2 + k as u32, y), w);
            }
            assert_eq!(yuy2_byte(ChromaOrder::VFirst, x * 2 + 1, y), b);
            assert_eq!(yuy2_byte(ChromaOrder::VFirst, x * 2 + 3, y), a);
        }
    }
}

#[test]
fn bt601_matches_the_mixing_rule() {
    assert_eq!(rgb601(16, 128, 128), [0, 0, 0]);
    assert_eq!(rgb601(235, 128, 128), [255, 255, 255]);
    assert_eq!(rgb601(126, 128, 128), [128, 128, 128]);
    // Red-ish (V high), blue-ish (U high), clamped.
    assert_eq!(rgb601(81, 90, 240), [255, 0, 0]);
    assert_eq!(rgb601(41, 240, 110), [0, 0, 255]);
    let h = Rgb3 {
        order: ChromaOrder::UFirst,
        bgr: false,
    };
    let p = rgb601(luma(0, 0), chroma_first(0), chroma_second(0));
    assert_eq!(
        [rgb3_byte(h, 0, 0), rgb3_byte(h, 1, 0), rgb3_byte(h, 2, 0)],
        p
    );
    let h = Rgb3 { bgr: true, ..h };
    assert_eq!(rgb3_byte(h, 0, 0), p[2]);
}

#[test]
fn the_yuy2_job_writes_the_found_fields_start_last() {
    let w = convert_yuy2(&job(128), VRAM).unwrap();
    assert_eq!(
        w,
        [
            (0x30, 0x40_0000 / 8),
            (0x34, 0x41_0000 / 8),
            (0x38, 64 | 64 << 11),
            (0x3C, ((128 / 8) << 9) | (256 / 8)),
            (0x48, 1),
        ]
    );
    assert_eq!(job(128).dst_bytes(2), 63 * 128 + 128);
}

#[test]
fn the_rgb3_job_writes_the_found_fields_start_last() {
    let w = convert_rgb3(&job(192), VRAM).unwrap();
    assert_eq!(
        w,
        [
            (0x30, 0x40_0000 / 8),
            (0x40, 0x41_0000 / 8),
            (0x38, 64 | 64 << 11),
            (0x3C, 256 / 8),
            (0x44, 192 / 8),
            (0x48, 3),
        ]
    );
}

#[test]
fn jobs_aimed_outside_their_frames_are_refused() {
    let ok = job(128);
    assert_eq!(
        convert_yuy2(
            &Convert {
                src: ok.src + 4,
                ..ok
            },
            VRAM
        ),
        Err(JobError::Unaligned)
    );
    assert_eq!(
        convert_yuy2(
            &Convert {
                dst: ok.dst + 4,
                ..ok
            },
            VRAM
        ),
        Err(JobError::Unaligned)
    );
    assert_eq!(
        convert_yuy2(
            &Convert {
                dst_stride: 96,
                ..ok
            },
            VRAM
        ),
        Err(JobError::Stride)
    );
    assert_eq!(
        convert_yuy2(
            &Convert {
                dst_stride: 130,
                ..ok
            },
            VRAM
        ),
        Err(JobError::Stride)
    );
    assert_eq!(
        convert_rgb3(&ok, VRAM),
        Err(JobError::Stride),
        "3 bytes a pixel"
    );
    let bad = Frame420 {
        stride: 200,
        ..ok.frame
    };
    assert_eq!(
        convert_yuy2(&Convert { frame: bad, ..ok }, VRAM),
        Err(JobError::Stride)
    );
    let odd = Frame420 {
        width: 63,
        ..ok.frame
    };
    assert_eq!(
        convert_yuy2(&Convert { frame: odd, ..ok }, VRAM),
        Err(JobError::Field)
    );
    // The end of memory, exactly and one row past.
    let end = VRAM - ok.dst_bytes(2);
    assert!(convert_yuy2(&Convert { dst: end, ..ok }, VRAM).is_ok());
    assert_eq!(
        convert_yuy2(&Convert { dst: end + 8, ..ok }, VRAM),
        Err(JobError::OutOfMemory)
    );
    assert_eq!(
        convert_yuy2(
            &Convert {
                src: VRAM - 8,
                ..ok
            },
            VRAM
        ),
        Err(JobError::OutOfMemory)
    );
    assert_eq!(
        convert_yuy2(
            &Convert {
                dst: usize::MAX & !7,
                ..ok
            },
            VRAM
        ),
        Err(JobError::OutOfMemory),
        "no overflow"
    );
    // Overlap either way; touching is fine.
    assert_eq!(
        convert_yuy2(
            &Convert {
                dst: ok.src + 256,
                ..ok
            },
            VRAM
        ),
        Err(JobError::Overlap)
    );
    assert_eq!(
        convert_yuy2(
            &Convert {
                src: ok.src + 0x1000,
                dst: ok.src,
                ..ok
            },
            VRAM
        ),
        Err(JobError::Overlap)
    );
    assert!(
        convert_yuy2(
            &Convert {
                dst: ok.src + ok.frame.bytes(),
                ..ok
            },
            VRAM
        )
        .is_ok()
    );
    // A source stride past the 9-bit field.
    let wide = Frame420 {
        width: 2046,
        height: 2,
        stride: 4096,
    };
    assert_eq!(
        convert_yuy2(
            &Convert {
                frame: wide,
                src: 0,
                dst: 0x80_0000,
                dst_stride: 4096
            },
            VRAM
        ),
        Err(JobError::Field)
    );
}

#[test]
fn diffs_count_past_the_tolerance() {
    let mut d = Diff::default();
    assert!(!d.matches(), "nothing compared");
    d.add(0, 0, 10, 11, 1);
    assert!(d.matches());
    d.add(5, 2, 10, 13, 1);
    d.add(6, 2, 0, 255, 1);
    assert_eq!((d.bytes, d.wrong, d.max), (3, 2, 255));
    assert_eq!(d.first, Some((5, 2, 10, 13)));
}

/// The command words against the decoder's own, value by value: the
/// session word is the chroma position of macroblock 0, 0; a skipped
/// macroblock's twelve words as `0x10010914` sends them.
#[test]
fn the_command_words_are_the_decoders() {
    assert_eq!(mc::position(0, 0, true), mc::SESSION);
    assert_eq!(mc::position(0, 0, false), 0x1D00_0000);
    assert_eq!(
        mc::position(3, 2, false),
        0x1D00_0000 | (2 * 16) << 11 | (3 * 16)
    );
    assert_eq!(
        mc::position(3, 2, true),
        0x1A80_0000 | (2 * 8) << 11 | (3 * 8)
    );
    assert_eq!(mc::setup(0, 0), 0x28);
    assert_eq!(mc::setup(1, 0), 0x15);
    assert_eq!(mc::setup(2, mc::FLAG6), 0x56);
    assert_eq!(mc::setup(0, mc::QUARTER), 0x328);
    // Bit 31 the word's kind, bit 30 "the first vector".
    assert_eq!(mc::vector(0, 0), 0xC000_0000);
    assert_eq!(mc::vector(-1, 2), 0xC000_0000 | 2 << 14 | 0x3FFF);
    let w = mc::predicted(1, 2, 0, (0, 0), (0, 0));
    assert_eq!(
        w,
        [
            0x28,
            0x0800_0000,
            mc::vector(32, 64),
            mc::position(1, 2, false),
            0x15,
            0x0800_0000,
            mc::vector(16, 32),
            mc::position(1, 2, true),
            0x16,
            0x0800_0000,
            mc::vector(16, 32),
            mc::position(1, 2, true),
        ]
    );
    // Quarter units: 64 a macroblock for luma; chroma keeps its own.
    let q = mc::predicted(1, 0, mc::QUARTER, (4, 0), (2, 0));
    assert_eq!(
        (q[0], q[2], q[4], q[6]),
        (0x328, mc::vector(68, 0), 0x15, mc::vector(18, 0))
    );
}

/// Block headers, the scan word and coefficients as `0x1000F8EC`,
/// `M24VA_SetIZZMode` and `M24VA_WriteIZZData` build them.
#[test]
fn block_and_coefficient_words() {
    assert_eq!(mc::block(0, 0, 0, true), 0x1000_0002);
    assert_eq!(mc::block(8, 8, 0, true), 0x1000_002A);
    assert_eq!(mc::block(4, 12, 3, false), 0x1000_0334);
    assert_eq!(mc::scan(3), 0xE000);
    assert_eq!(mc::scan(0), 0x8000);
    assert_eq!(mc::coefficient(0, 400, true), 400 << 16 | 1);
    assert_eq!(mc::coefficient(5, -1, false), 0xFFFF_0000 | 5 << 1);
    let m = mc::intra(1, 1);
    assert_eq!(m.iter().filter(|w| *w >> 27 == 2).count(), 6, "six blocks");
    assert_eq!(m[0], 0x28);
    assert_eq!(m[5], mc::position(1, 1, false));
}

/// A decode is refused unless both frames are whole macroblocks, aligned,
/// apart and inside 2700G memory.
#[test]
fn decode_start_checks_its_frames() {
    let f = frame();
    let ok = Decode {
        frame: f,
        out: 0x45_0000,
        reference: 0x44_0000,
    };
    assert_eq!(
        decode_start(&ok, true, VRAM),
        Ok([
            (0x20, 64 | 64 << 11),
            (0x90, 1),
            (0x10, 0x45_0000 / 8),
            (0x24, 32),
            (0x14, 0x44_0000 / 8),
        ])
    );
    assert_eq!(decode_start(&ok, false, VRAM).unwrap()[1], (0x90, 0));
    let bad = |d: Decode| decode_start(&d, false, VRAM);
    assert_eq!(
        bad(Decode {
            out: 0x45_0004,
            ..ok
        }),
        Err(JobError::Unaligned)
    );
    assert_eq!(
        bad(Decode {
            out: 0x44_1000,
            ..ok
        }),
        Err(JobError::Overlap)
    );
    assert_eq!(
        bad(Decode {
            out: VRAM - 8,
            ..ok
        }),
        Err(JobError::OutOfMemory)
    );
    let odd = Frame420 { width: 72, ..f };
    assert_eq!(bad(Decode { frame: odd, ..ok }), Err(JobError::Field));
    let narrow = Frame420 { stride: 128, ..f };
    assert_eq!(
        bad(Decode {
            frame: narrow,
            ..ok
        }),
        Err(JobError::Stride)
    );
}

/// The tally names the commonest difference; the noise stays in range
/// and differs between neighbours.
#[test]
fn shift_tally_and_noise() {
    let mut s = Shift::default();
    for (g, w) in [(10u8, 8u8), (12, 10), (9, 9), (200, 10), (0, 8)] {
        s.add(g, w);
    }
    assert_eq!(s.commonest(), (2, 2));
    assert_eq!((s.beyond, s.total()), (1, 5));
    assert_eq!(s.by[0], 1, "-8 is inside");
    let mut same = 0;
    for y in 0..64 {
        for x in 0..63 {
            assert!((16..=235).contains(&noise(x, y)));
            same += u32::from(noise(x, y) == noise(x + 1, y));
        }
    }
    assert!(same < 100, "{same} equal neighbours");
    assert_eq!(Fifo::from_reg(31 << 21).coefficient_room(), 0);
    assert_eq!(Fifo::from_reg(0).coefficient_room(), 62);
}

/// S5's words as Dell's decoder forms them (`0x1000FC80`, `0x1000F7F8`,
/// `0x1000FE70`, `0x1000FAA0`).
#[test]
fn the_words_of_the_decoders_other_macroblocks() {
    use crate::mc::{TWO, block, residuals, select, setup, setup_quarter, vector, vector2};
    assert_eq!(setup(0, TWO), 0x428);
    assert_eq!(setup_quarter(0), 0x14);
    assert_eq!(select(false, false), 0x0800_0000);
    assert_eq!(select(true, false), 0x0800_0040);
    assert_eq!(select(true, true), 0x0800_0050);
    assert_eq!(vector(34, 32) & 0x3FFF_FFFF, vector2(34, 32, false));
    assert_eq!(vector2(34, 32, true), 0x8008_0022);
    assert_eq!(vector2(-2, 0, false), 0x3FFE);
    assert_eq!(residuals(1, -1), 0xFFFF_0001);
    assert_eq!(block(8, 8, 0, false), 0x1000_0028);
    // A B frame's two words as run mved-0006 sent them: the first on
    // reference 1, the second (bit 31, bit 30 clear) on reference 2.
    use crate::mc::SECOND_REFERENCE;
    assert_eq!(vector(34, 32) >> 28, 0xC);
    assert_eq!((vector2(30, 32, true) | SECOND_REFERENCE) >> 28, 0x9);
    assert_eq!((vector(33, 33) | SECOND_REFERENCE) >> 28, 0xD);
    assert_eq!(crate::dreg::REFERENCE2, 0x18);
}

/// The chip's transform against the textbook's (run mved-0004, S5 case
/// l): five coefficients at raster places 0, 1, 8, 18 and 63 of an intra
/// block; the X51v's 64 pixels are the ideal inverse DCT, rounded to
/// nearest and clamped at 0, with no bias.
#[test]
fn the_transform_is_the_ideal_one_on_the_x51v() {
    const GOT: [[u8; 8]; 8] = [
        [11, 21, 40, 53, 65, 63, 61, 56],
        [15, 25, 30, 49, 49, 63, 58, 62],
        [23, 19, 30, 23, 45, 44, 64, 66],
        [22, 24, 8, 24, 17, 47, 53, 70],
        [19, 8, 15, 2, 26, 27, 56, 60],
        [2, 8, 0, 18, 13, 37, 38, 50],
        [0, 0, 9, 12, 30, 27, 35, 32],
        [0, 0, 5, 23, 29, 33, 26, 24],
    ];
    let mut f = [[0.0f64; 8]; 8];
    for (place, level) in [
        (0usize, 240.0),
        (1, -130.0),
        (8, 95.0),
        (18, -60.0),
        (63, 33.0),
    ] {
        f[place / 8][place % 8] = level;
    }
    let c = |k: usize| if k == 0 { 0.5f64.sqrt() } else { 1.0 };
    for (y, row) in GOT.iter().enumerate() {
        for (x, &got) in row.iter().enumerate() {
            let mut sum = 0.0;
            for (v, line) in f.iter().enumerate() {
                for (u, &level) in line.iter().enumerate() {
                    let angle = |n: usize, k: usize| {
                        ((2 * n + 1) as f64 * k as f64 * core::f64::consts::PI / 16.0).cos()
                    };
                    sum += c(u) * c(v) * level * angle(x, u) * angle(y, v);
                }
            }
            let want = (sum / 4.0 + 0.5).floor().clamp(0.0, 255.0) as u8;
            assert_eq!(got, want, "pixel ({x}, {y})");
        }
    }
}

/// [`crate::idct::chip`] against run night-mved-s10-0001's fourteen
/// frames of 96 blocks (`rp-mved` S9a, the same seeds): the samples that
/// were not the ideal's nearest level, how many ties went up, and how many
/// samples lay past a byte. The ties were not used to find the transform.
#[test]
fn the_chips_transform_counts_as_the_x51vs() {
    use crate::idct::{chip, ideal, nearest};
    // Intra, coefficients, largest, seed; off, ties, ties up, past.
    const RUN: [(bool, u32, u32, u32, [u32; 4]); 14] = [
        (true, 0, 0, 0, [0, 3072, 3072, 0]),
        (false, 0, 0, 0, [0, 3072, 3072, 0]),
        (true, 3, 300, 0x1111_1111, [10, 72, 37, 0]),
        (false, 3, 300, 0x2222_2222, [20, 46, 22, 5]),
        (false, 6, 200, 0x3333_3333, [32, 52, 21, 5]),
        (true, 6, 200, 0x4444_4444, [24, 57, 33, 1]),
        (false, 12, 120, 0x5555_5555, [39, 47, 19, 1]),
        (true, 12, 120, 0x6666_6666, [38, 61, 27, 0]),
        (false, 30, 70, 0x7777_7777, [34, 68, 38, 0]),
        (true, 30, 70, 0x1234_5678, [42, 50, 24, 0]),
        (false, 64, 50, 0x8765_4321, [39, 37, 14, 0]),
        (false, 64, 5, 0x0BAD_CAFE, [47, 51, 30, 0]),
        (false, 2, 1000, 0x0F0F_0F0F, [30, 76, 45, 1444]),
        (false, 1, 2047, 0x7E57_AB1E, [64, 96, 80, 2248]),
    ];
    for (intra, n, most, mut seed, want) in RUN {
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        let mut got = [0; 4];
        for b in 0..96i16 {
            let mut block = [0i16; 64];
            let mut used = 0u64;
            if n == 0 {
                block[0] = 4 * b - if intra { 0 } else { 192 };
            }
            let level = |m: u32, next: &mut dyn FnMut() -> u32| {
                ((next() >> 8) % (2 * m + 1)) as i16 - m as i16
            };
            if n != 0 && intra {
                block[0] = 1024 + level(200, &mut next);
                used = 1;
            }
            while used.count_ones() < n {
                let mut at = next() as usize >> 9 & 63;
                while used >> at & 1 != 0 {
                    at = (at + 1) & 63;
                }
                used |= 1 << at;
                block[at] = level(most, &mut next);
            }
            let base = if intra { 0 } else { 128 };
            for (v, ours) in ideal(&block).into_iter().zip(chip(&block)) {
                let ours = (ours + base).clamp(0, 255);
                let (near, tie) = nearest(v);
                got[3] += u32::from(!(0..=255).contains(&(near + base)));
                let near = (near + base).clamp(0, 255);
                got[0] += u32::from(ours != near && !(tie && ours == near - 1));
                got[1] += u32::from(tie);
                got[2] += u32::from(tie && ours == near);
            }
        }
        assert_eq!(got, want, "{n} coefficients to {most}, intra {intra}");
    }
}

/// Blocks from films `rp-film` played, each with the one sample where a
/// second pass that drops 3 bits early, as software does, goes wrong. The
/// frames above can't tell the two apart; the X51v's own sums of the
/// first six pictures of three films (run night-film-0001) can, and all
/// 18 are [`crate::idct::chip`]'s.
#[test]
fn the_chips_second_pass_drops_no_bits_early() {
    type Case = (&'static [(usize, i16)], usize, i32);
    const CASES: [Case; 4] = [
        (&[(4, 5), (28, 5), (29, -5)], 13, -1),
        (&[(3, -5), (7, 5), (22, -5), (31, -5), (62, -5)], 22, 2),
        (
            &[
                (0, 33),
                (1, -9),
                (7, 5),
                (8, 13),
                (16, -5),
                (25, -5),
                (41, 5),
                (55, 5),
            ],
            30,
            5,
        ),
        (
            &[
                (10, 5),
                (27, 5),
                (30, 5),
                (43, -5),
                (45, 5),
                (46, -5),
                (59, 5),
                (62, 5),
            ],
            55,
            -2,
        ),
    ];
    for (levels, at, want) in CASES {
        let mut block = [0; 64];
        for &(place, level) in levels {
            block[place] = level;
        }
        assert_eq!(crate::idct::chip(&block)[at], want, "{levels:?}");
    }
}

/// [`crate::model::predict`] against rows the X51v decoded in run
/// mved-0002 (S3 cases j, r, l, o, q and t; the reference is
/// [`crate::noise`], row 24 from x 16).
#[test]
fn the_whole_prediction_matches_the_x51v() {
    use crate::model::predict;
    let at = |x: i32, y: i32| crate::noise(x.clamp(0, 63) as u32, y.clamp(0, 63) as u32);
    let cases: [(u32, (i32, i32), [u8; 16]); 6] = [
        (
            0,
            (1, 1),
            [
                0x7d, 0x48, 0x5c, 0x7d, 0x53, 0x40, 0x68, 0x7c, 0x88, 0x9e, 0x8c, 0x5d, 0x58, 0x68,
                0x7e, 0x6d,
            ],
        ),
        (
            0x40,
            (1, 1),
            [
                0x7d, 0x48, 0x5c, 0x7c, 0x53, 0x3f, 0x68, 0x7c, 0x88, 0x9e, 0x8c, 0x5d, 0x57, 0x68,
                0x7e, 0x6d,
            ],
        ),
        (
            0x300,
            (3, 0),
            [
                0x63, 0x42, 0x48, 0x67, 0x22, 0x6a, 0xdb, 0x56, 0x96, 0x9f, 0x5a, 0x68, 0x7b, 0x7b,
                0x55, 0x60,
            ],
        ),
        (
            0x300,
            (0, 3),
            [
                0xa8, 0x5e, 0x2b, 0x99, 0x83, 0x3a, 0x28, 0x48, 0x9e, 0x88, 0xb7, 0x7e, 0x28, 0x59,
                0x56, 0xbf,
            ],
        ),
        (
            0x300,
            (2, 2),
            [
                0x86, 0x39, 0x54, 0x84, 0x51, 0x33, 0x64, 0x7b, 0x89, 0xa8, 0x8e, 0x4f, 0x4f, 0x5f,
                0x80, 0x71,
            ],
        ),
        (
            0x340,
            (2, 0),
            [
                0x7e, 0x41, 0x47, 0x5f, 0x39, 0x48, 0xc9, 0x84, 0x6f, 0xae, 0x68, 0x5f, 0x79, 0x7c,
                0x60, 0x56,
            ],
        ),
    ];
    for (flags, v, row) in cases {
        for (k, want) in row.into_iter().enumerate() {
            let got = predict(at, 16 + k as i32, 24, v, flags);
            assert_eq!(got, want, "flags {flags:#x}, vector {v:?}, x {}", 16 + k);
        }
    }
    // A whole-pixel vector copies, in either mode.
    assert_eq!(predict(at, 20, 20, (2, 0), 0), at(21, 20));
    assert_eq!(predict(at, 20, 20, (4, -4), 0x300), at(21, 19));
}

/// The prediction model against the X51v's own rows (run mved-0001, S3
/// cases f, g, h, i, j: reference rows 20 and 21 from x 15, the decoded
/// row 20 from x 16).
#[test]
fn prediction_model_matches_the_x51v() {
    use crate::model::{half, half_both, quarter};
    const R20: [u8; 20] = [
        0x53, 0x1a, 0xae, 0x4d, 0x61, 0xcb, 0x41, 0x2e, 0xb1, 0x2a, 0x90, 0x61, 0x66, 0x91, 0xb5,
        0xcf, 0x59, 0x26, 0x3d, 0xda,
    ];
    const R21: [u8; 20] = [
        0x20, 0x69, 0x55, 0x1c, 0x9d, 0xbb, 0x34, 0xc8, 0x34, 0xa8, 0xce, 0xd3, 0x23, 0x17, 0xe4,
        0x82, 0x96, 0xe1, 0x50, 0x58,
    ];
    const F: [u8; 16] = [
        0x64, 0x7e, 0x57, 0x96, 0x86, 0x38, 0x70, 0x6e, 0x5d, 0x79, 0x64, 0x7c, 0xa3, 0xc2, 0x94,
        0x40,
    ];
    const G: [u8; 16] = [
        0x64, 0x7d, 0x57, 0x96, 0x86, 0x37, 0x6f, 0x6d, 0x5d, 0x78, 0x63, 0x7b, 0xa3, 0xc2, 0x94,
        0x3f,
    ];
    const H: [u8; 16] = [
        0x3e, 0xa0, 0x47, 0x82, 0xb2, 0x2e, 0x52, 0x95, 0x3c, 0x8b, 0x5d, 0x6f, 0x9b, 0xc3, 0xb7,
        0x45,
    ];
    const I: [u8; 16] = [
        0x42, 0x82, 0x35, 0x7f, 0xc3, 0x3b, 0x7b, 0x73, 0x69, 0xaf, 0x9a, 0x45, 0x54, 0xcd, 0xa9,
        0x78,
    ];
    const J: [u8; 16] = [
        0x62, 0x5b, 0x5a, 0xa1, 0x7f, 0x5b, 0x77, 0x6e, 0x8c, 0xa5, 0x6f, 0x4c, 0x90, 0xbb, 0x90,
        0x7e,
    ];
    for k in 0..16 {
        // Pixel x = 16 + k is index k + 1 of the rows from x 15.
        let (a, b) = (R20[k + 1], R20[k + 2]);
        assert_eq!(half(a, b, false), F[k], "f at {k}");
        assert_eq!(half(a, b, true), G[k], "g at {k}");
        assert_eq!(half(a, R21[k + 1], false), I[k], "i at {k}");
        assert_eq!(half_both(a, b, R21[k + 1], R21[k + 2]), J[k], "j at {k}");
        assert_eq!(quarter([R20[k], a, b, R20[k + 3]]), H[k], "h at {k}");
    }
}
