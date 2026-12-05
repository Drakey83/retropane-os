//! Run CR1's shared part on the host: the model table held to the model,
//! the maths held to the textbook, and (with `RP_RING_DUMP` set) each view
//! written as a picture to look at.

extern crate std;

use std::string::String;
use std::vec::Vec;

use rp_mbx3d_render::model::{Gpu, Mem, SimClock, memory};
use rp_mbx3d_render::{
    LocalMem as _, Picture, PixelFormat, Poll, Renderer, Target, format, upload,
};
use rp_vram_map::{POOL, Pool};

use super::*;
use crate::gc2::{HASH_START, fold};

/// Every view through the model, point sampled then bilinear: the band
/// hashes, and the pictures (RGB565 words).
fn model_views() -> ([[u32; BANDS]; 10], Vec<Vec<u32>>) {
    let m = memory();
    let mut clock = SimClock::default();
    let mut pool = Pool::new(POOL);
    let mut mem = Mem::new(m.clone());
    let mut gpu = Gpu::new(m, &clock);
    let mut r = Renderer::new(&mut pool, W as u16, H as u16).expect("renderer");
    r.set_background(Some(STAGE)).expect("background");
    let pages: [Texture; PAGES] = core::array::from_fn(|p| {
        let at = pool.alloc(PAGE_BYTES, 128).expect("page memory");
        for y in 0..PAGE_H {
            let row: Vec<u32> = (0..STRIDE / 2)
                .map(|k| u32::from(texel(p, 2 * k, y)) | u32::from(texel(p, 2 * k + 1, y)) << 16)
                .collect();
            mem.store((at + y * STRIDE * 2) as usize, &row);
        }
        Texture::rows_at(at, CODE, TALLER, format::RGB565)
    });
    let side = 8u32 << GLOW_CODE;
    let glow_texels: Vec<u16> = (0..side * side).map(|i| glow(i % side, i / side)).collect();
    let glow_tex = upload(
        &mut pool,
        &mut mem,
        GLOW_CODE,
        format::ARGB4444,
        &glow_texels,
    )
    .expect("glow")
    .with_linear(true);
    let at = pool.alloc(W * H * 2, 128).expect("target");
    let t = Target {
        picture: Picture::packed(at, W as u16, H as u16, PixelFormat::Rgb565),
        x: 0,
        y: 0,
    };
    let mut hashes = [[0; BANDS]; 10];
    let mut pictures = Vec::new();
    for linear in [false, true] {
        let pages = pages.map(|p| p.with_linear(linear));
        for (v, (_, cam, spin)) in views().iter().enumerate() {
            for (s, d) in scene(cam, *spin, &pages, None, glow_tex).iter().enumerate() {
                r.set(&mut mem, s, d.as_ref()).expect("slot");
            }
            r.invalidate_all();
            let due = r
                .render(&mut gpu, &mut mem, &mut clock, t)
                .expect("render")
                .expect("something to render");
            clock.set(due);
            loop {
                match r.poll(&mut gpu, &mut mem, &mut clock) {
                    Poll::Done(_) => break,
                    Poll::Wait(at) => clock.set(at),
                    p => panic!("{p:?}"),
                }
            }
            let words: Vec<u32> = (0..W * H / 2)
                .map(|i| mem.load((at + 4 * i) as usize).expect("in memory"))
                .collect();
            for (b, h) in hashes[usize::from(linear) * 5 + v].iter_mut().enumerate() {
                let band = &words[b * BAND_WORDS as usize..(b + 1) * BAND_WORDS as usize];
                *h = band.iter().fold(HASH_START, |h, &w| fold(h, w));
            }
            pictures.push(words);
        }
    }
    (hashes, pictures)
}

#[test]
fn the_maths_is_the_textbooks() {
    for k in -40..=40 {
        let x = k as f32 * 0.37;
        assert!((sin(x) - x.sin()).abs() < 2e-5, "sin {x}");
        assert!((cos(x) - x.cos()).abs() < 2e-5, "cos {x}");
        let y = (k * k) as f32 * 0.91 + 0.01;
        assert!((sqrt(y) - y.sqrt()).abs() <= y.sqrt() * 1e-6, "sqrt {y}");
    }
}

#[test]
fn the_front_page_fills_the_window_at_rest() {
    // level(0): the front page's edges on the screen's edges.
    let pages = [Texture::rows_at(0, CODE, TALLER, format::RGB565); PAGES];
    let glow_tex = Texture::rows_at(0, GLOW_CODE, 0, format::ARGB4444);
    let s = scene(&level(0.0), 0.0, &pages, None, glow_tex);
    let front = s[SLOTS - 1].expect("the front page drawn last");
    let px = front.corners.map(|p| (p.x / SUB, p.y / SUB));
    assert_eq!(px[0], (0, 36));
    assert_eq!(px[2], (480, 600));
}

#[test]
fn the_model_table_is_what_the_model_renders() {
    let (got, pictures) = model_views();
    if std::env::var_os("RP_RING_DUMP").is_some() {
        for (k, words) in pictures.iter().enumerate() {
            let mut ppm = std::format!("P6 {W} {H} 255\n").into_bytes();
            for w in words {
                for px in [w & 0xFFFF, w >> 16] {
                    let (r, g, b) = ((px >> 11) & 31, (px >> 5) & 63, px & 31);
                    ppm.extend([
                        (r << 3 | r >> 2) as u8,
                        (g << 2 | g >> 4) as u8,
                        (b << 3 | b >> 2) as u8,
                    ]);
                }
            }
            let path = std::format!("{}/../../target/ring-{k}.ppm", env!("CARGO_MANIFEST_DIR"));
            std::fs::write(path, ppm).expect("dump");
        }
    }
    if got != MODEL {
        let mut s = String::from("[\n");
        for bands in got {
            s.push_str("    [");
            for (b, h) in bands.iter().enumerate() {
                let sep = if b == 0 { "" } else { ", " };
                s.push_str(&std::format!("{sep}0x{h:08x}"));
            }
            s.push_str("],\n");
        }
        s.push_str("]\n");
        panic!("boot/gpubench/src/ring_model.in is out of date; the model gives:\n{s}");
    }
}

#[test]
fn small_pages_take_their_half_size_pictures() {
    let full = [Texture::rows_at(0x10_0000, CODE, TALLER, format::RGB565); PAGES];
    let half = [Texture::rows_at(0x20_0000, HALF_CODE, TALLER, format::RGB565); PAGES];
    let glow_tex = Texture::rows_at(0, GLOW_CODE, 0, format::ARGB4444);
    let is_half = |d: &Draw| matches!(d.paint, rp_mbx3d_render::Paint::Projected { tex, .. } if tex.at == 0x20_0000);
    // At rest the front page is full size; in the overview every page is small.
    let rest = scene(&level(0.0), 0.0, &full, Some(&half), glow_tex);
    assert!(!is_half(&rest[SLOTS - 1].unwrap()));
    let over = scene(&overview(), 0.0, &full, Some(&half), glow_tex);
    // Every page (the last eight slots) small in the overview: half size.
    assert!(
        over[1 + PAGES..]
            .iter()
            .all(|d| d.is_some_and(|d| is_half(&d)))
    );
    // The half picture is the page's 2 x 2 average, channel by channel
    // (worked here in floating point, rounded down as the integer sum is).
    for (page, x, y) in [(0, 0, 0), (3, 100, 150), (7, 239, 281), (5, 17, 3)] {
        let four =
            [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(dx, dy)| texel(page, 2 * x + dx, 2 * y + dy));
        let avg = |sh: u32, m: u16| {
            let sum: f64 = four.iter().map(|&v| f64::from((v >> sh) & m)).sum();
            (sum / 4.0).floor() as u16
        };
        let want = avg(11, 31) << 11 | avg(5, 63) << 5 | avg(0, 31);
        assert_eq!(half_texel(page, x, y), want, "page {page} at ({x}, {y})");
    }
}
