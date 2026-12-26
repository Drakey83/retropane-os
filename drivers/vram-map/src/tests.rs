//! The map and the pool.

extern crate std;

use super::*;

#[test]
fn the_map_has_no_clashes() {
    assert_eq!(check(&MAP), Ok(()));
    // The pool runs to the fence.
    assert_eq!(POOL.end(), FENCE.at);
}

#[test]
fn a_clash_is_caught() {
    let a = r("a", 0x1000, 0x2000, 0x1000);
    let b = r("b", 0x2000, 0x1000, 0x1000);
    assert_eq!(check(&[a, b]), Err(Clash::Overlap("a", "b")));
    assert_eq!(check(&[r("c", 0x1001, 4, 4)]), Err(Clash::Misaligned("c")));
    assert_eq!(
        check(&[r("d", SIZE - 4, 8, 4)]),
        Err(Clash::OutOfRange("d"))
    );
    // The old Today screen's video plane (4:2:0, 450 KiB at 6 MiB) against
    // the image cache: the clash this crate exists for.
    let video = r("old video plane", 0x0060_0000, 480 * 640 * 3 / 2, 4);
    assert!(check(&[ROWS, video, GLYPHS]).is_err());
}

#[test]
fn the_3d_buffers_fit_the_rules_found_on_the_device() {
    // Parameter memory below 8 MiB, its block 16 KiB aligned.
    assert!(PARAMS.end() <= 0x0080_0000);
    assert_eq!(PM_TABLE.at % 0x4000, 0);
    // The pool starts 128 KiB aligned: the 3D per-tile buffer's alignment.
    assert_eq!(POOL.at % 0x2_0000, 0);
}

#[test]
fn the_pool_allocates_aligned_and_merges_on_free() {
    let mut p = Pool::new(POOL);
    let total = p.free_bytes();
    let tail = p.alloc(0x1_0000, 0x2_0000).unwrap();
    assert_eq!(tail % 0x2_0000, 0);
    let tex = p.alloc(64 * 64 * 2, 128).unwrap();
    assert_eq!(tex % 128, 0);
    assert!(tex >= tail + 0x1_0000);
    let big = p.alloc(SCREEN_BYTES, 0x1000).unwrap();
    assert_eq!(
        p.free_bytes(),
        total - 0x1_0000 - 64 * 64 * 2 - SCREEN_BYTES
    );
    // Freed in any order, the pool is whole again.
    assert!(p.free(tex, 64 * 64 * 2));
    assert!(p.free(tail, 0x1_0000));
    assert!(p.free(big, SCREEN_BYTES));
    assert_eq!(p.free_bytes(), total);
    assert_eq!(p.largest(), total);
}

#[test]
fn padding_before_an_aligned_block_stays_free() {
    let mut p = Pool::new(r("p", 0x1000, 0x10_0000, 0x1000));
    let a = p.alloc(0x100, 0x100).unwrap();
    assert_eq!(a, 0x1000);
    // Next 64 KiB-aligned block: the gap before it stays usable.
    let b = p.alloc(0x100, 0x1_0000).unwrap();
    assert_eq!(b, 0x1_0000);
    let c = p.alloc(0x100, 4).unwrap();
    assert_eq!(c, 0x1100, "the padding before b was kept free");
}

#[test]
fn double_frees_and_impossible_requests_are_refused() {
    let mut p = Pool::new(r("p", 0, 0x1000, 4));
    let a = p.alloc(0x100, 4).unwrap();
    assert!(p.free(a, 0x100));
    assert!(!p.free(a, 0x100), "double free");
    assert!(
        !p.free(0x800, 0x100),
        "never allocated: overlaps free space"
    );
    assert_eq!(p.alloc(0x2000, 4), None, "too big");
    assert_eq!(p.alloc(0x10, 3), None, "alignment not a power of two");
    assert_eq!(p.alloc(0, 4), None);
}

#[test]
fn many_small_blocks_fill_and_empty_the_pool() {
    let mut p = Pool::new(r("p", 0, 0x10000, 4));
    let mut got = [0u32; 64];
    for g in &mut got {
        *g = p.alloc(0x400, 4).unwrap();
    }
    assert_eq!(p.alloc(4, 4), None);
    // Free every other one, then the rest: fragmentation within BLOCKS.
    for g in got.iter().step_by(2).take(BLOCKS - 1) {
        assert!(p.free(*g, 0x400));
    }
    for (k, g) in got.iter().enumerate() {
        if k % 2 == 1 || k / 2 >= BLOCKS - 1 {
            assert!(p.free(*g, 0x400), "block {k}");
        }
    }
    assert_eq!(p.free_bytes(), 0x10000);
    assert_eq!(p.largest(), 0x10000);
}

#[test]
fn l1_frees_at_least_1_2_mib_and_keeps_the_32_bit_pictures() {
    // ADR-0023 Q2 L1: 16-bit screens, wallpaper and area cache; the work
    // picture and the background stay 32-bit.
    assert_eq!(SCREENS[0].size, 480 * 640 * 2);
    assert_eq!(WALLPAPER.size, SCREEN_BYTES);
    // 16-bit, a screen and 8 KiB (2026-12-15: Start's menu open and closed
    // both kept, 618,240 B)
    assert_eq!(CACHE.size, SCREEN_BYTES + 0x2000);
    const { assert!(CACHE.size >= 2 * 280 * 552 * 2) };
    assert_eq!(WORK.size, 480 * 640 * 4);
    assert_eq!(BACKGROUND.size, PICTURE32_BYTES);
    // The frost (SPB-7b, 2026-12-04) spends 600 KiB of what L1 freed, by
    // name: the pool and it together still hold L1's 1.2 MiB more.
    const { assert!(POOL.size + FROST.size >= bench32::POOL.size + 1_200 * 1024) };
    // The parameter memory and its block didn't move.
    assert_eq!((PARAMS, PM_TABLE), (bench32::PARAMS, bench32::PM_TABLE));
}

#[test]
fn the_test_images_map_is_frozen() {
    // The addresses the device runs were measured at (rp-gpubench's
    // pictures, rp-looks' screens, the bus probe's pool): never moved.
    assert_eq!(check(&bench32::MAP), Ok(()));
    let at: [u32; 14] = bench32::MAP.map(|g| g.at);
    assert_eq!(
        at,
        [
            0, 0xF_C000, 0x10_0000, 0x20_0000, 0x34_0000, 0x48_0000, 0x5C_0000, 0x60_0000,
            0x64_0000, 0x6C_0000, 0x80_0000, 0x81_0000, 0x94_0000, 0xFF_F000
        ]
    );
    assert_eq!(bench32::SCREEN_BYTES, 480 * 640 * 4);
}

#[test]
fn screen_0_alone_in_the_safe_region() {
    // C71's class fix (ADR-0034 amendment P): screen 0 at 0x0 inside the
    // safe region, the video band right after, nothing else below its end.
    assert_eq!(SCREENS[0].at, 0);
    assert!(SCREENS[0].end() <= SAFE_END);
    assert_eq!(PLANES.at, SCREENS[0].end());
    assert!(
        SAFE_END - SCREENS[0].end() >= 96 * 1024,
        "the video band's room"
    );
    assert!(safe_holds_only(&MAP, 2));
    assert!(MAP[2..].iter().all(|g| g.at >= SAFE_END));
    // The check at its edge: a region starting one word below the end is
    // refused, one at the end accepted.
    let edge = |at| [SCREENS[0], r("x", at, 4, 4)];
    assert!(!safe_holds_only(&edge(SAFE_END - 4), 1));
    assert!(safe_holds_only(&edge(SAFE_END), 1));
    // R23E's measured edge, the on-die memory's end: right to 0xB0000,
    // wrong from 0xB0400 (the owner raised it from G19's 0xAE000,
    // 2026-10-30).
    assert_eq!(SAFE_END, 0xB_0000);
}

#[test]
fn the_lists_on_die_lie_inside_the_safe_region_after_screen_0() {
    // R116: the parameter memory on die while a scene is open, in the
    // video band's place (time-shared with PLANES, never with a screen).
    let l = LISTS_ON_DIE;
    assert_eq!(l.at, SCREENS[0].end(), "right after screen 0");
    assert!(l.end() <= SAFE_END, "inside the safe region");
    assert!(l.end() <= 0xB_0000, "inside the on-die memory (R23T)");
    assert!(
        l.at >= PLANES.at && l.end() <= PLANES.end(),
        "the video band's place"
    );
    assert!(l.end() <= PM_TABLE.at && l.end() <= PARAMS.at);
    assert_eq!(l.at % l.align, 0);
    assert!(l.size >= 64 * 1024, "room for a frame's lists: {}", l.size);
    // The whole on-die rest after screen 0: 104 KiB (R23, 2026-10-30).
    assert_eq!(l.size, 104 * 1024);
}

/// R1111 (ADR-0042 decision 17): whatever was opened and closed before, in
/// whatever order, a film gets its frames once what can be made again gave
/// way (`rp-today`'s film.rs `take`); its full screen's bar never asks.
#[test]
fn a_film_s_frames_fit_after_any_history() {
    // What the shell's clients hold (bytes): the ring's band, glows and
    // plain cards, which stay; its faces; the open apps' pictures and the
    // one just left, whole; Today's three pages.
    const STAYS: [u32; 12] = [
        1024 * 288,
        8192,
        8192,
        8192,
        128,
        128,
        128,
        128,
        128,
        128,
        128,
        128,
    ];
    const FACE: u32 = 512 * 288;
    const PAGES: [u32; 3] = [1024 * 640, 1024 * 2304, 1024 * 1152];
    let mut seed = 1u32;
    let mut dice = move |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as usize % n
    };
    let (mut faces_too, mut short) = (0, 0);
    for _ in 0..20_000 {
        let mut p = Pool::new(POOL);
        // (the band first, while the pool is whole; the small ones are made
        // again whenever the look changes)
        p.alloc(STAYS[0], 128).unwrap();
        let mut stays: std::vec::Vec<(u32, u32)> = STAYS[1..]
            .iter()
            .map(|&n| (p.alloc(n, 128).unwrap(), n))
            .collect();
        // Slots: 8 faces, the apps, the whole picture, the pages.
        let size = |k: usize| match k {
            0..24 => FACE,
            24 => 1024 * 576,
            _ => PAGES[k - 25],
        };
        let mut held = [None; 28];
        for _ in 0..dice(120) {
            let k = dice(28);
            match held[k].take() {
                Some(at) => assert!(p.free(at, size(k))),
                None => held[k] = p.alloc(size(k), 128),
            }
            if dice(30) == 0 {
                for s in &mut stays {
                    assert!(p.free(s.0, s.1));
                }
                for s in &mut stays {
                    s.0 = p.alloc(s.1, 128).unwrap();
                }
            }
        }
        for (each, fixed) in [(0x2_D000, 1), (0x8_7000, 0)] {
            let mut p = p.clone();
            let mut held = held;
            let mut n = fixed;
            for (step, slots) in [0..0, 25..28, 8..25, 0..8].into_iter().enumerate() {
                for k in slots {
                    if let Some(at) = held[k].take() {
                        assert!(p.free(at, size(k)));
                    }
                }
                while n < 6 && p.alloc(each, 4096).is_some() {
                    n += 1;
                }
                if n >= 5 + usize::from(step < 2) {
                    faces_too += usize::from(step == 3);
                    break;
                }
            }
            short += usize::from(n < 5);
        }
    }
    assert_eq!(short, 0, "films with too few frames");
    std::eprintln!("the ring's faces gave way {faces_too} times in 40000 films");
}
