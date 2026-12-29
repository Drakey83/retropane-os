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
    // wrong from 0xB0400 (the user raised it from G19's 0xAE000,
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
    let first_fit = films_after_any_history(Pool::new);
    let two_ended = films_after_any_history(Pool::two_ended);
    // ADR-0011's amendment of 2026-12-26: not on kit 20's evening only
    std::eprintln!(
        "largest piece, mean and worst: first fit {first_fit:?}, two ends {two_ended:?}"
    );
    assert!(two_ended.0 > first_fit.0, "{first_fit:?} {two_ended:?}");
}

/// 20,000 histories in a pool of `make`'s, a film at the end of each; its
/// largest piece before the film, the mean and the worst.
fn films_after_any_history(make: fn(Region) -> Pool) -> (u64, u32) {
    let (mut sum, mut low) = (0u64, u32::MAX);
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
        let mut p = make(POOL);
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
        sum += u64::from(p.largest());
        low = low.min(p.largest());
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
    (sum / 20_000, low)
}

/// Kit 20's pool on the X51v (the evening of 2026-12-25), up to the game
/// that took it whole: what was taken and given between the nine times its
/// log told the free bytes and the largest piece, and those two. The log has
/// the pages, faces and app pictures made; the order between them is one a
/// search found that gives every reading to the byte (others do too). `+`
/// taken, `-` given, `m` a page made again (the old one given first), `s`
/// the page shown (the new one taken first), `l` an app left (its screen
/// kept whole, then halved), `look` the ring made again in the other look.
const KIT_20: [(&str, u32, u32); 9] = [
    ("mp0 mp1 mp0 mp1 mp2 +odd", 1_771_232, 1_771_232),
    ("-p1 -odd la9 mp0 -a9 mp1 sp2", 1_788_032, 1_129_472),
    (
        "-p1 sp0 +ring +back +lit mp2 -ring -back -lit la8 la8 mp0 look mp2 mp0 sp2 la5 mp0 mp1 mp2",
        1_493_120,
        834_560,
    ),
    ("-p1 la8 mp0 mp2 la0 mp0 la0 mp1", 1_345_664, 687_104),
    ("-p1 mp0 la2 la8 la8 mp0 mp1", 1_198_208, 658_560),
    (
        "-p1 mp2 mp0 mp2 la8 +ring +back +lit -p0 -p2",
        2_714_496,
        1_317_120,
    ),
    ("la8 mp0 -ring -back -lit +p1", 1_856_768, 658_560),
    (
        "-p0 mp1 la8 mp1 mp0 +ring +back +lit -ring -back -lit -a0",
        2_004_224,
        658_560,
    ),
    (
        "-p0 mp1 mp1 +ring +back +lit la7 -ring -back -lit mp0",
        1_856_768,
        658_560,
    ),
];

/// Every piece the pool is asked for today, its bytes and alignment.
fn piece(n: &str) -> (u32, u32) {
    match n {
        // The ring: its captions' band, its lit window, its small textures.
        "band" => (1024 * 288, 128),
        "win" => (960 * 1280, 16),
        "glow" | "halo" => (8192, 128),
        "wash" => (128, 128),
        _ if n.starts_with("plain") => (128, 128),
        // A moving list's: its window of rows, the backdrop, the lit one.
        "ring" => (1 << 20, 128),
        "back" | "lit" => (1 << 19, 128),
        // The screen of an app just left, before it is halved.
        "left" => (1024 * 576, 128),
        // Today's three pages (Hourly the long one).
        "p0" | "p2" => (960 * 686, 16),
        "p1" => (1920 * 1196, 16),
        // A thing held only while the ring is up, 16,800 bytes by kit 20's
        // readings: a scene's regions, by its size.
        "odd" => (16_800, 64),
        // A film's frame, 320 x 240 and 640 x 480 (`a_film_s_frames_fit`'s).
        "film240" => (0x2_D000, 4096),
        "film480" => (0x8_7000, 4096),
        // A face of the ring (`f`), an app's picture (`a`).
        _ => (512 * 288, 128),
    }
}

/// A pool and what is held in it, by name.
struct Holder {
    p: Pool,
    held: std::collections::BTreeMap<std::string::String, u32>,
    /// The smallest its largest piece has been, and the takes refused.
    low: u32,
    refused: u32,
}

impl Holder {
    /// The ring up with its eight faces, as the shell starts.
    fn new(p: Pool) -> Self {
        let mut h = Self {
            p,
            held: std::collections::BTreeMap::new(),
            low: u32::MAX,
            refused: 0,
        };
        h.take("band");
        h.small();
        h.take("win");
        h.faces();
        h
    }

    fn small(&mut self) {
        self.take("glow");
        self.take("halo");
        for k in 0..8 {
            self.take(&std::format!("plain{k}"));
        }
        self.take("wash");
    }

    fn faces(&mut self) {
        for k in 0..8 {
            self.take(&std::format!("f{k}"));
        }
    }

    fn take(&mut self, n: &str) -> bool {
        if self.held.contains_key(n) {
            return true;
        }
        let (z, a) = piece(n);
        let at = self.p.alloc(z, a);
        if let Some(at) = at {
            self.held.insert(n.into(), at);
        } else {
            self.refused += 1;
        }
        self.low = self.low.min(self.p.largest());
        at.is_some()
    }

    fn give(&mut self, n: &str) {
        if let Some(at) = self.held.remove(n) {
            assert!(self.p.free(at, piece(n).0));
        }
    }

    /// One step of [`KIT_20`]'s.
    fn step(&mut self, s: &str) {
        if s == "look" {
            for n in ["glow", "halo", "wash"] {
                self.give(n);
            }
            for k in 0..8 {
                self.give(&std::format!("plain{k}"));
                self.give(&std::format!("f{k}"));
            }
            self.small();
            self.faces();
            return;
        }
        let (how, n) = s.split_at(1);
        match how {
            "+" => _ = self.take(n),
            "-" => self.give(n),
            "m" => {
                self.give(n);
                self.take(n);
            }
            "s" => {
                let old = self.held.remove(n);
                let new = self.take(n);
                if let Some(old) = old {
                    if new {
                        assert!(self.p.free(old, piece(n).0));
                    } else {
                        self.held.insert(n.into(), old);
                    }
                }
            }
            _ => {
                self.take("left");
                self.take(n);
                self.give("left");
            }
        }
    }
}

/// The history played through `p`: the readings, and the smallest largest
/// piece after any step.
fn kit_20(p: Pool) -> (std::vec::Vec<(u32, u32)>, u32) {
    let mut h = Holder::new(p);
    let seen = KIT_20
        .iter()
        .map(|(steps, ..)| {
            for s in steps.split(' ') {
                h.step(s);
            }
            (h.p.free_bytes(), h.p.largest())
        })
        .collect();
    (seen, h.low)
}

/// Which end each piece goes to: what comes and goes with an app to the top,
/// what a page or a list needs whole to the bottom. A new kind of piece goes
/// on this list ([`SMALL`]'s reason holds only for what is on it).
#[test]
fn every_piece_of_today_goes_to_its_end() {
    let top = [
        "glow", "halo", "wash", "plain0", "odd", "f0", "a0", "film240",
    ];
    let bottom = [
        "band", "win", "ring", "back", "lit", "left", "p0", "p1", "p2", "film480",
    ];
    for (names, is_top) in [(&top[..], true), (&bottom[..], false)] {
        for n in names {
            let (z, a) = piece(n);
            let at = Pool::two_ended(POOL).alloc(z, a).unwrap();
            if is_top {
                assert!(POOL.end() - at - z < a, "{n}");
            } else {
                assert_eq!(at, POOL.at, "{n}");
            }
        }
    }
}

/// The first fit and the two ends, holding the same pieces: what either
/// refuses neither keeps, or the one that refused less would hold more and
/// so look fuller.
struct Both {
    h: [Holder; 2],
    /// Takes refused with bytes enough free, in pieces too small.
    pieces: [u32; 2],
}

impl Both {
    fn take(&mut self, n: &str) {
        let had = self.h[0].held.contains_key(n);
        let low = [self.h[0].low, self.h[1].low];
        let ok = [self.h[0].take(n), self.h[1].take(n)];
        if ok == [true; 2] || had {
            return;
        }
        for k in 0..2 {
            if ok[k] {
                self.h[k].give(n);
            } else {
                self.pieces[k] += u32::from(self.h[k].p.free_bytes() >= piece(n).0);
            }
            self.h[k].low = low[k];
        }
    }

    fn give(&mut self, n: &str) {
        for h in &mut self.h {
            h.give(n);
        }
    }

    /// The new one taken before the old goes, as a shown page is redrawn.
    fn swap(&mut self, n: &str) {
        if !self.h[0].held.contains_key(n) {
            return self.take(n);
        }
        let old = [0, 1].map(|k| self.h[k].held.remove(n).unwrap());
        self.take(n);
        let new = self.h[0].held.contains_key(n);
        for (h, at) in self.h.iter_mut().zip(old) {
            if new {
                assert!(h.p.free(at, piece(n).0));
            } else {
                h.held.insert(n.into(), at);
            }
        }
    }
}

/// Not fitted to one evening: 180 evenings of 600 steps, the same pieces in
/// an order a seed chooses (cards turned, apps left, lists opened, the look
/// changed), with 3, 6 and 10 apps open, through both placings. An evening
/// here and there is worse for the two ends (a few of 60), so what is held
/// to is the worst of all of them and the refusals. (This is what turned
/// down the smallest gap for the large pieces: better on kit 20's evening,
/// worse than this on the others.)
#[test]
fn the_two_ends_hold_on_evenings_never_had() {
    let mut seed = 11u32;
    let mut dice = move |n: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed % n
    };
    for apps in [3, 6, 10] {
        let (mut lows, mut pieces, mut sums) = ([u32::MAX; 2], [0u32; 2], [0u64; 2]);
        let (mut better, mut worse) = (0, 0);
        for _ in 0..60 {
            let mut b = Both {
                h: [Pool::new(POOL), Pool::two_ended(POOL)].map(Holder::new),
                pieces: [0; 2],
            };
            for _ in 0..600 {
                let page = ["p0", "p1", "p2"][dice(3) as usize];
                let app = std::format!("a{}", dice(apps));
                match dice(20) {
                    0..=8 => {
                        b.give(page);
                        b.take(page);
                    }
                    9..=10 => b.swap(page),
                    11..=14 => {
                        b.take("left");
                        b.take(&app);
                        b.give("left");
                    }
                    15 => b.give(&app),
                    16..=17 => {
                        b.give("p1");
                        for n in ["ring", "back", "lit"] {
                            b.take(n);
                        }
                        for n in ["ring", "back", "lit"] {
                            b.give(n);
                        }
                    }
                    18 => {
                        b.take("odd");
                        b.give("p0");
                        b.take("p0");
                        b.give("odd");
                    }
                    _ => b.h.iter_mut().for_each(|h| h.step("look")),
                }
                for (h, sum) in b.h.iter().zip(&mut sums) {
                    *sum += u64::from(h.p.largest());
                }
                assert_eq!(b.h[0].p.free_bytes(), b.h[1].p.free_bytes());
            }
            for k in 0..2 {
                lows[k] = lows[k].min(b.h[k].low);
                pieces[k] += b.pieces[k];
            }
            worse += u32::from(b.h[1].low < b.h[0].low);
            better += u32::from(b.h[1].low > b.h[0].low);
        }
        std::eprintln!(
            "{apps} apps, first fit then two ends: worst {lows:?}, refused though free {pieces:?}, mean {:?}; an evening's worst better in {better} of 60, worse in {worse}",
            sums.map(|s| s / 36_000)
        );
        // With ten apps' pictures the pool is full under either (15,744
        // bytes against 16,896 at the worst): no room to compare there.
        let full = piece("a0").0;
        assert!(
            lows[1] >= lows[0] || apps == 10 && lows[0] < full,
            "{apps} apps: worst {lows:?}"
        );
        assert!(pieces[1] * 2 < pieces[0] && sums[1] > sums[0] && worse * 4 < better);
    }
}

/// ADR-0011's amendment of 2026-12-26, step 1: on the evening the small
/// pieces at the pool's other end leave its largest piece never smaller
/// at a reading, and larger at the worst.
#[test]
fn kit_20_s_pool_replayed_from_both_ends() {
    let (old, old_low) = kit_20(Pool::new(POOL));
    let (new, new_low) = kit_20(Pool::two_ended(POOL));
    for (k, (_, free, largest)) in KIT_20.iter().enumerate() {
        std::eprintln!("free {free}: largest {} then, {} now", old[k].1, new[k].1);
        assert_eq!(old[k], (*free, *largest), "the log's reading {k}");
        // (a piece's own alignment may leave under 128 bytes beside it)
        assert!(new[k].1 + 128 > old[k].1, "reading {k}");
    }
    let worst = |v: &[(u32, u32)]| v.iter().map(|r| r.1).min().unwrap();
    std::eprintln!(
        "worst reading {} then, {} now; after any step {old_low} then, {new_low} now",
        worst(&old),
        worst(&new)
    );
    assert!(worst(&new) > worst(&old) && new_low > old_low);
}

/// What a two-ended pool's pieces are: aligned, inside, never overlapping,
/// and whole again when all are given back, in any order.
#[test]
fn a_two_ended_pool_keeps_its_pieces_apart() {
    let mut seed = 7u32;
    let mut dice = move |n: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed % n
    };
    let mut p = Pool::two_ended(POOL);
    let total = p.free_bytes();
    let mut held: std::vec::Vec<(u32, u32)> = std::vec::Vec::new();
    for _ in 0..200_000 {
        if held.len() < 24 && dice(2) == 0 {
            let size = [128, 8192, 16_800, 147_456, 658_560, 1 << 20][dice(6) as usize];
            let align = [16, 128, 4096][dice(3) as usize];
            if let Some(at) = p.alloc(size, align) {
                assert_eq!(at % align, 0);
                assert!(at >= POOL.at && at + size <= POOL.end());
                assert!(held.iter().all(|&(a, z)| at + size <= a || a + z <= at));
                held.push((at, size));
            }
        } else if !held.is_empty() {
            let (at, size) = held.swap_remove(dice(held.len() as u32) as usize);
            assert!(p.free(at, size));
        }
        let used: u32 = held.iter().map(|h| h.1).sum();
        assert_eq!(p.free_bytes() + used, total);
    }
    for (at, size) in held {
        assert!(p.free(at, size));
    }
    assert_eq!((p.free_bytes(), p.largest()), (total, total));
}

/// The log's history is enough to play an evening again: every piece taken
/// is there with its address, so what was free, and in how large a piece, is
/// known after each event from the log alone.
#[test]
fn a_tape_plays_the_pool_again() {
    static TAPE: tape::Tape = tape::Tape::new();
    let mut h = Holder::new(Pool::two_ended(POOL).taped(&TAPE));
    let mut log = std::string::String::new();
    let mut told = |tape: &tape::Tape| {
        while let Some(l) = tape.line(16) {
            log += &std::format!("{l}\n");
        }
    };
    for (steps, ..) in KIT_20 {
        for s in steps.split(' ') {
            h.step(s);
            told(&TAPE);
        }
    }
    let mut held = std::collections::BTreeMap::new();
    let room = |held: &std::collections::BTreeMap<u32, u32>| {
        let (mut at, mut free, mut largest) = (POOL.at, 0, 0);
        for (&a, &z) in held.iter().chain([(&POOL.end(), &0)]) {
            assert!(a >= at, "two pieces in one place");
            (free, largest) = (free + a - at, largest.max(a - at));
            at = a + z;
        }
        (free, largest)
    };
    let (mut next, mut refused) = (0, 0);
    for line in log.lines() {
        let (first, events) = line.split_once(": ").unwrap();
        assert_eq!(first.parse::<u32>().unwrap(), next, "none lost");
        for e in events.split(' ') {
            let (how, rest) = e.split_at(1);
            let (at, bytes) = rest.split_once(',').unwrap();
            let at = u32::from_str_radix(at, 16).unwrap();
            let bytes = u32::from_str_radix(bytes, 16).unwrap();
            match how {
                "+" => assert!(held.insert(at, bytes).is_none()),
                "-" => assert_eq!(held.remove(&at), Some(bytes)),
                _ => {
                    refused += 1;
                    assert_eq!(room(&held).1 & !3, at);
                }
            }
            next += 1;
        }
    }
    assert_eq!(room(&held), (h.p.free_bytes(), h.p.largest()));
    assert_eq!((refused, h.low), TAPE.worst());
    assert_eq!((h.refused, TAPE.waiting()), (refused, 0));
    std::eprintln!("{} events, {} bytes of log", next, log.len());
}

/// Events written over before the log read them are said, never skipped.
#[test]
fn a_tape_says_what_it_lost() {
    static TAPE: tape::Tape = tape::Tape::new();
    let mut p = Pool::two_ended(POOL).taped(&TAPE);
    for _ in 0..200 {
        let at = p.alloc(128, 128).unwrap();
        assert!(p.free(at, 128));
    }
    assert!(p.alloc(POOL.size + 1, 16).is_none());
    assert_eq!(TAPE.waiting(), 401);
    let first = std::format!("{}", TAPE.line(1).unwrap());
    assert!(first.starts_with("(145 lost) 145: -"), "{first}");
    assert_eq!(TAPE.waiting(), 255);
    let rest = std::format!("{}", TAPE.line(400).unwrap());
    assert!(rest.starts_with("146: +") && rest.contains(" !"), "{rest}");
    assert!(TAPE.line(16).is_none());
}
