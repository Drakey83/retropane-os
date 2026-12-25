//! The open memory lines of docs/research/backlog.md in one unattended run
//! (`rp-probe` `RP_PROBE_MEM`): the I-cache's real size (V1), events
//! around the other benches (C8), DMA channels against each other and
//! against the SD card (V8), the 16-bit texture reorder (T5), and the
//! wallpaper's conversion and the frost's row (C6).
//!
//! Rule 0: a textbook sweep times each alone; ours counts why as it times
//! (three events and the cycles a pass) and runs the DMA beside the real
//! card, so a line closes on its cause in one run.

use core::hint::black_box;

use rp_drv_sdcard::{BLOCK, SdCard, SdHost};
use rp_hal_api::DmaEngine;
use rp_hal_pxa27x::cpu::StraightCode;
use rp_hal_pxa27x::dma::Dma;
use rp_hal_pxa27x::dmachain::chain_descriptor;
use rp_hal_pxa27x::pmu::{self, Event};
use rp_hal_pxa27x::{cpu, rt};

use super::target::Runner;

/// The I-cache's size (V1): straight-line code of 4 to 64 KiB run again
/// and again; past the cache every line of a pass misses (round robin,
/// a walk in order). `buf` needs 64 KiB, on a cache line.
#[inline(never)]
pub fn icache_walk(r: &mut Runner, buf: &mut [u32]) {
    const WALKS: [(usize, &str, &str); 8] = [
        (4, "iwalk_4k", "iwalk_4k_imiss"),
        (16, "iwalk_16k", "iwalk_16k_imiss"),
        (24, "iwalk_24k", "iwalk_24k_imiss"),
        (28, "iwalk_28k", "iwalk_28k_imiss"),
        (32, "iwalk_32k", "iwalk_32k_imiss"),
        (36, "iwalk_36k", "iwalk_36k_imiss"),
        (40, "iwalk_40k", "iwalk_40k_imiss"),
        (64, "iwalk_64k", "iwalk_64k_imiss"),
    ];
    for (kib, time, misses) in WALKS {
        let Some(code) = buf.get_mut(..kib * 256).and_then(StraightCode::new) else {
            r.check(time, false, "no room");
            continue;
        };
        r.run(time, 64, &mut || code.run());
        let s = pmu::start([Event::IcacheMiss, Event::IcacheStall, Event::Instruction]);
        code.run();
        r.count(misses, pmu::read(s).events[0]);
    }
}

/// `f` run warm and counted twice: cycles and instructions, then where
/// the cycles go. Six names: cycles, instructions, D-cache misses,
/// data-stall cycles, buffer-stall cycles, fetch-stall cycles.
fn events(r: &mut Runner, names: [&'static str; 6], f: &mut dyn FnMut()) {
    f();
    let s = pmu::start([Event::Instruction, Event::DcacheMiss, Event::DataStall]);
    f();
    let a = pmu::read(s);
    let s = pmu::start([
        Event::BufferStallCycles,
        Event::IcacheStall,
        Event::BranchMiss,
    ]);
    f();
    let b = pmu::read(s);
    r.count(names[0], a.cycles);
    r.count(names[1], a.events[0]);
    r.count(names[2], a.events[1]);
    r.count(names[3], a.events[2]);
    r.count(names[4], b.events[0]);
    r.count(names[5], b.events[1]);
    rt::check_in();
}

/// The six names of [`events`] for one bench.
macro_rules! named {
    ($n:literal) => {
        [
            concat!($n, "_cycles"),
            concat!($n, "_insns"),
            concat!($n, "_dmiss"),
            concat!($n, "_datastall"),
            concat!($n, "_bufstall"),
            concat!($n, "_fetchstall"),
        ]
    };
}

/// The wallpaper's row and the frost's (C6), timed over a screen's rows
/// and counted: a smooth picture (the memo holds nearly every colour) and
/// noise (it holds none), so a wallpaper's time follows from its share of
/// repeats; the frost with the dark look's streaks and with none. Each
/// row's pixels summed, so the compiler keeps them.
#[inline(never)]
pub fn wallpaper(r: &mut Runner, words: &mut [u32]) {
    use rp_draw::frost::{self, FW, H, Streaks, W, WORDS};
    use rp_draw::wall::Colours;
    let Some((slot, rest)) =
        rp_hal_mem::uninit_in::<Colours>(rp_hal_mem::words_as_bytes_mut(words))
    else {
        r.check("wall", false, "no room");
        return;
    };
    let colours = Colours::place(slot);
    let Some(rest) = rp_hal_mem::bytes_as_words_mut(rest) else {
        r.check("wall", false, "misaligned");
        return;
    };
    let (out, rest) = rest.split_at_mut(W);
    let (small, rest) = rest.split_at_mut(WORDS);
    let (Ok(out), Ok(small)) = (
        <&mut [u32; W]>::try_from(out),
        <&mut [u32; WORDS]>::try_from(small),
    ) else {
        return;
    };
    let _ = rest;
    let mut err = [[0i32; W + 2]; 2];
    let mut acc = [[0u32; 3]; FW];
    let mut noise = 0x2545_F491u32;
    for (time, counted, smooth) in [
        ("wall_vga_smooth", named!("wallrow_smooth"), true),
        ("wall_vga_noise", named!("wallrow_noise"), false),
    ] {
        colours.set(rp_draw::look::DEFAULT_STEP, false);
        let (mut y, mut u, mut v) = ([0u8; W], [0u8; W / 2], [0u8; W / 2]);
        for (x, p) in y.iter_mut().enumerate() {
            noise ^= noise << 13;
            noise ^= noise >> 17;
            noise ^= noise << 5;
            *p = if smooth {
                60 + (x / 8) as u8
            } else {
                noise as u8
            };
        }
        for (x, (u, v)) in u.iter_mut().zip(&mut v).enumerate() {
            (*u, *v) = if smooth {
                (110 + (x / 40) as u8, 140)
            } else {
                (y[x].wrapping_mul(3), y[x + W / 2])
            };
        }
        let mut n = 0u8;
        let mut row = |k: usize| {
            if !smooth {
                // Another row's colours: nothing the memo has seen lately.
                n = n.wrapping_add(37);
                for p in y.iter_mut() {
                    *p = p.wrapping_add(n);
                }
            }
            let [a, b] = &mut err;
            let rows = if k % 2 == 0 {
                (&*a, &mut *b)
            } else {
                (&*b, &mut *a)
            };
            colours.row((&y, &u, &v), rows, true, out, &mut acc);
            black_box(&*out);
        };
        r.run(time, 1, &mut || (0..H).for_each(&mut row));
        let mut k = 0;
        events(r, counted, &mut || {
            k += 1;
            row(k);
        });
    }
    for (i, c) in small.iter_mut().enumerate() {
        *c = (i as u32).wrapping_mul(0x9E37_79B1) >> 8;
    }
    let mut row = [0u16; W];
    for (time, look) in [
        ("frost_vga_streaks", Some(Streaks::DARK)),
        ("frost_vga_plain", None),
    ] {
        r.run(time, 1, &mut || {
            for y in 0..H {
                frost::row(small, y, look, &mut row);
                black_box(&row);
            }
        });
    }
    events(r, named!("frostrow"), &mut || {
        frost::row(small, 300, Some(Streaks::DARK), &mut row);
        black_box(&row);
    });
}

/// Events around the benches that had only times (C8): LZ4 on a page, a
/// random hop, a full-screen blend row.
#[inline(never)]
pub fn counts(r: &mut Runner, buf: &mut [u8]) {
    let (page, rest) = buf.split_at_mut(4096);
    let (packed, rest) = rest.split_at_mut(rp_lz4::max_compressed(4096).next_multiple_of(32));
    let (back, rest) = rest.split_at_mut(4096);
    for (i, b) in page.iter_mut().enumerate() {
        *b = if i % 16 < 6 { (i / 16) as u8 } else { 0 };
    }
    let mut table = [0u16; rp_lz4::TABLE_LEN];
    let n = rp_lz4::compress_with(&mut table, page, packed).unwrap_or(0);
    events(r, named!("lz4c"), &mut || {
        black_box(rp_lz4::compress_with(&mut table, black_box(&*page), packed).ok());
    });
    events(r, named!("lz4d"), &mut || {
        black_box(rp_lz4::decompress(black_box(&packed[..n]), back).ok());
    });
    let Some(area) = rest.get_mut(..256 << 10) else {
        r.check("counts", false, "no room");
        return;
    };
    const LINES: usize = (256 << 10) / 32;
    for i in 0..LINES {
        let next = (i + LINES * 5 / 8 + 1) % LINES;
        area[i * 32..i * 32 + 4].copy_from_slice(&(next as u32).to_le_bytes());
    }
    let mut at = 0usize;
    events(r, named!("chase4096"), &mut || {
        for _ in 0..super::CHASE_HOPS {
            at = rp_hal_pxa27x::diag::read_word(area, at * 32) as usize;
        }
        black_box(at);
    });
    if let Some(px) = rp_hal_mem::bytes_as_pixels_mut(&mut area[..480 * 64 * 2])
        && let Some(mut s) = rp_gfx::Surface::new(px, 480, 64, 480)
    {
        let all = s.bounds();
        events(r, named!("blend64"), &mut || {
            s.blend_fill(black_box(all), 0x4208, 160);
        });
    }
}

/// The 16-bit reorder (T5): a 512 x 512 RGB565 picture from rows into the
/// 2700G's twiddled order (y in the even bits), a word of two texels at a
/// time by two small tables; the plain one a texel at a time by the bit
/// loop's table-free sums, over an eighth of it. Checked against each
/// other there. `src` and `dst` 128 Ki words each.
#[inline(never)]
pub fn reorder16(r: &mut Runner, src: &mut [u32], dst: &mut [u32]) {
    const N: usize = 512;
    for (i, w) in src.iter_mut().enumerate() {
        *w = (i as u32).wrapping_mul(0x9E37_79B1);
    }
    // Bit k of an index to bit 2k: a 9-bit side's 512 places.
    let mut spread = [0u32; N];
    for (i, s) in spread.iter_mut().enumerate() {
        *s = (0..9).fold(0, |s, k| s | (i as u32 >> k & 1) << (2 * k));
    }
    let half = |w: u32, x: usize| w >> (16 * (x & 1)) & 0xFFFF;
    r.run("reorder16_plain_64k", 1, &mut || {
        for (at, d) in dst[..16 << 10].iter_mut().enumerate() {
            let i = 2 * at as u32;
            let (mut x, mut y) = (0usize, 0usize);
            for k in 0..9 {
                y |= ((i >> (2 * k) & 1) as usize) << k;
                x |= ((i >> (2 * k + 1) & 1) as usize) << k;
            }
            *d = half(src[(y * N + x) / 2], x) | half(src[((y + 1) * N + x) / 2], x) << 16;
        }
        black_box(&*dst);
    });
    let want = super::fnv(&dst[..16 << 10]);
    // Two rows and two columns make two words side by side: (x, y),
    // (x, y + 1) then (x + 1, y), (x + 1, y + 1), each row's pair one load.
    let fast = |dst: &mut [u32]| {
        for y in (0..N).step_by(2) {
            let (a, b) = src[y * N / 2..(y + 2) * N / 2].split_at(N / 2);
            let ty = spread[y];
            for (x, (&a, &b)) in a.iter().zip(b).enumerate() {
                // The texel index over two: the word.
                let at = ((ty | spread[2 * x] << 1) >> 1) as usize;
                if let Some([p, q]) = dst.get_mut(at..at + 2) {
                    *p = a & 0xFFFF | b << 16;
                    *q = a >> 16 | b & 0xFFFF_0000;
                }
            }
        }
        black_box(&*dst);
    };
    r.run("reorder16_table_512k", 2, &mut || fast(dst));
    r.check(
        "reorder16",
        super::fnv(&dst[..16 << 10]) == want,
        "unlike plain",
    );
}

/// The copy run beside a measured one: [`FLOOD`] descriptors of a page
/// each, 4 MiB, several times longer than anything timed beside it. Long
/// and not endless (a descriptor linked to itself), which the emulator,
/// running a chain to its end at once, never came back from.
const FLOOD: usize = 1024;

/// DMA channels against each other (V8): the PXA27x serves channels 0-3
/// first, 4-7 next ([Intel], a claim until seen). A 128 KiB copy on
/// channel `a` (2) and on `b` (4), alone, then beside a long copy on the
/// other ([`FLOOD`], armed for each); the SD card's reads (channel 0) and a
/// CPU copy beside nothing and beside each. The long copy is halted before
/// anything else runs, and `flood_short` counts those that ended before
/// what they ran beside (0 on the device, or the row says too little);
/// the card is only read. `buf` needs 512 KiB, on a line.
#[inline(never)]
pub fn contention<H: SdHost>(
    r: &mut Runner,
    card: Option<&mut SdCard<H>>,
    a: &mut Dma,
    b: &mut Dma,
    buf: &mut [u8],
) {
    let Some(buf) = buf.get_mut(..512 << 10) else {
        r.check("dma_beside", false, "no room");
        return;
    };
    let (from, rest) = buf.split_at_mut(128 << 10);
    let (to, rest) = rest.split_at_mut(128 << 10);
    let (big, flood) = rest.split_at_mut(128 << 10);
    for (i, v) in from.iter_mut().enumerate() {
        *v = (i * 11) as u8;
    }
    let f = flood.as_ptr() as u32;
    let (moved, table) = flood.split_at_mut(64 << 10);
    let (m, mlen) = (moved.as_ptr() as u32, moved.len() as u32);
    cpu::clean_invalidate_range(m, mlen);
    let Some(table) = rp_hal_mem::bytes_as_words_mut(table) else {
        r.check("dma_beside", false, "misaligned");
        return;
    };
    let table = &mut table[..4 * FLOOD];
    let at = table.as_ptr() as u32;
    for (i, d) in table.chunks_exact_mut(4).enumerate() {
        let next = (i + 1 < FLOOD).then_some(at + 16 * (i as u32 + 1));
        d.copy_from_slice(&chain_descriptor(next, f, f + (32 << 10), 4096));
    }
    let table = &*table;
    let mut short = 0u32;
    // `f` timed beside the long copy on `d`, halted after.
    let mut beside = |d: Option<&mut Dma>, f: &mut dyn FnMut()| -> bool {
        let Some(d) = d else {
            f();
            return true;
        };
        let armed = d.arm_chain(table);
        f();
        short += u32::from(d.done().is_some());
        DmaEngine::abort(d);
        armed
    };
    let copy = |d: &mut Dma, to: &mut [u8]| -> bool {
        if !d.arm_copy(from, to) {
            return false;
        }
        for _ in 0..1u32 << 20 {
            for k in 0..200u32 {
                black_box(k);
            }
            if let Some(ok) = d.done() {
                return ok;
            }
        }
        d.abort();
        false
    };
    let mut ok = true;
    for (name, on_a, both) in [
        ("dma2_alone", true, false),
        ("dma2_beside_4", true, true),
        ("dma4_alone", false, false),
        ("dma4_beside_2", false, true),
    ] {
        let (d, other) = if on_a {
            (&mut *a, &mut *b)
        } else {
            (&mut *b, &mut *a)
        };
        r.run(name, 4, &mut || {
            let mut right = false;
            ok &= beside(both.then_some(&mut *other), &mut || right = copy(d, to));
            ok &= right;
        });
        ok &= to == from;
    }
    r.check("dma_beside", ok, "a copy wrong");
    let mut card = card;
    let mut first = 0u32;
    let mut same = true;
    for (k, (sd, cpu_row)) in [
        ("sd_dma_alone", "memcpy128k_alone"),
        ("sd_dma_beside_2", "memcpy128k_beside_2"),
        ("sd_dma_beside_4", "memcpy128k_beside_4"),
    ]
    .into_iter()
    .enumerate()
    {
        let other = match k {
            1 => Some(&mut *a),
            2 => Some(&mut *b),
            _ => None,
        };
        let mut other = other;
        if let Some(c) = card.as_mut() {
            r.run(sd, 4, &mut || {
                let mut read = false;
                same &= beside(other.as_deref_mut(), &mut || {
                    read = c.read_many(0, &mut big[..256 * BLOCK]).is_ok();
                });
                same &= read;
            });
        }
        r.run(cpu_row, 8, &mut || {
            same &= beside(other.as_deref_mut(), &mut || {
                to.copy_from_slice(black_box(&*from));
                black_box(&*to);
            });
        });
        if card.is_some() {
            let sum = big.iter().fold(0x811C_9DC5u32, |h, &b| {
                (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
            });
            same &= k == 0 || sum == first;
            first = sum;
        }
    }
    cpu::clean_invalidate_range(m, mlen);
    r.count("flood_short", short);
    r.check("sd_beside", same, "a read differs");
}
