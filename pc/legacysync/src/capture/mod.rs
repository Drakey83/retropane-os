//! LegacySync's screen recorder job (R554, docs/design/screen-capture.md
//! "Where the PC's part lives"): a recording made on the X51v
//! (`rp_capture`) played through the X51v's own renderers (the 2D engine's
//! model, held to the device by the emulator checks, and the image's own
//! set-up code from `rp_today`), each screen the X51v showed made again
//! pixel for pixel, then a video at a steady rate ([`video`]).
//!
//! `cargo xtask capture-check` plays its recordings through [`Replay`]
//! too, and compares every screen with the one drawn: what ships here is
//! what is checked.

pub mod avi;
pub mod jpeg;

use std::collections::BTreeMap;

use rp_app::aurora::{Backdrop, Style};
use rp_capture::event;
use rp_capture::player::{Item, Player};
use rp_draw::{Frame, Renderer, pics::Pic, pics::Pics};
use rp_mbx_render::model::{self, Bus, Mem, Shared};
use rp_mbx_render::{Layout, Mbx2dRenderer, SCREEN_BYTES, STRIDE16};

/// The 2D engine's model, as the X51v's renderer drives it.
pub type Gpu = Mbx2dRenderer<Bus, Mem>;

/// The replay's picture store's classes (width in words, rows, slots):
/// roomy enough for any picture of the X51v's store (its largest a
/// program's map), 117 slots, ~16 MB of the PC's memory.
pub const PIC_CLASSES: &[(u16, u16, u8)] = &[
    (64, 64, 64),
    (128, 128, 32),
    (256, 256, 16),
    (512, 512, 4),
    (1024, 1024, 1),
];

/// A picture store of [`PIC_CLASSES`], made for good (a renderer holds its
/// store for its life).
#[must_use]
pub fn new_pics() -> &'static Pics<'static> {
    let block = Box::leak(vec![0u32; Pics::words(PIC_CLASSES)].into_boxed_slice());
    Box::leak(Box::new(Pics::new(block, PIC_CLASSES)))
}

/// Screen width and height.
pub const W: usize = 480;
/// See [`W`].
pub const H: usize = 640;

/// A backdrop as [`event::BACKDROP`]'s bytes (none: empty).
#[must_use]
pub fn backdrop_bytes(b: Option<Backdrop>) -> Vec<u8> {
    let Some(b) = b else { return Vec::new() };
    let style = Style::ALL.iter().position(|&s| s == b.style).unwrap_or(0) as u8;
    let mut v = b.tint.to_le_bytes().to_vec();
    v.extend([u8::from(b.light), style, b.contrast]);
    v
}

/// [`backdrop_bytes`] read back.
#[must_use]
pub fn backdrop_of(d: &[u8]) -> Option<Backdrop> {
    let d: &[u8; 7] = d.try_into().ok()?;
    Some(Backdrop {
        tint: u32::from_le_bytes([d[0], d[1], d[2], d[3]]),
        light: d[4] != 0,
        style: *Style::ALL.get(usize::from(d[5]))?,
        contrast: d[6],
    })
}

/// The app windows' backdrop `want` painted into the model's pool and
/// given to the renderer, unless it is `painted` already: as the image
/// paints it (two screens, the second lit by the glass streaks).
pub fn paint_window_backdrop(
    gpu: &mut Gpu,
    mem: &Shared,
    want: Option<Backdrop>,
    painted: &mut Option<Backdrop>,
) {
    /// Its place in the model's 16 MB (the pool's far end).
    const AT: usize = 0xE6_0000;
    if want == *painted {
        return;
    }
    *painted = want;
    if let Some(b) = *painted {
        let mut m = mem.borrow_mut();
        rp_app::aurora::rows(b, |y, row| {
            let mut lit = *row;
            rp_draw::frost::light(y, &mut lit, rp_draw::frost::Streaks::of(b.light));
            for (at, row) in [(AT, row), (AT + SCREEN_BYTES, &lit)] {
                for (x, p) in row.iter().enumerate() {
                    let i = at + y * STRIDE16 + x * 2;
                    m[i..i + 2].copy_from_slice(&p.to_le_bytes());
                }
            }
        });
        drop(m);
        gpu.set_floor_picture(Some(AT));
        gpu.set_floor_frost(true);
    }
}

/// A screen pixel (RGB565) as the X51v's panel shows it, as RGB: each
/// channel shifted up, its low bits 0 (the emulator's scan-out, held to
/// the device).
#[must_use]
pub const fn rgb_565(p: u16) -> [u8; 3] {
    [
        ((p >> 11) as u8) << 3,
        (((p >> 5) & 0x3F) as u8) << 2,
        ((p & 0x1F) as u8) << 3,
    ]
}

/// The renderer a recording plays into, and what it was given outside
/// the frames.
pub struct Replay {
    /// The renderer.
    pub gpu: Gpu,
    /// Its memory (the 2700G's 16 MB, modelled).
    pub mem: Shared,
    scratch: rp_today::WallScratch,
    window: Option<Backdrop>,
}

impl Replay {
    /// A renderer showing the wallpaper `wall` (the image's own file), its
    /// pictures from `pics`.
    #[must_use]
    pub fn new(wall: &[u8], pics: &'static Pics<'static>) -> Self {
        let mem = model::memory();
        let mut gpu = Mbx2dRenderer::new(
            Bus::new(mem.clone()),
            Mem(mem.clone()),
            Layout::X51V,
            || 0,
            1,
        );
        gpu.set_pics(pics);
        let mut scratch = rp_today::WallScratch::new();
        rp_today::show_gpu(&mut gpu, wall, |_| {}, &mut scratch);
        Self {
            gpu,
            mem,
            scratch,
            window: None,
        }
    }

    /// The look (light or dark): the wallpaper's frost made again.
    pub fn look(&mut self, light: bool) {
        rp_today::frost_look(&mut self.gpu, &mut self.scratch, light);
    }

    /// The app windows' backdrop.
    pub fn backdrop(&mut self, want: Option<Backdrop>) {
        paint_window_backdrop(&mut self.gpu, &self.mem, want, &mut self.window);
    }

    /// `f` drawn; the screen as RGB.
    pub fn draw(&mut self, f: &Frame) -> Vec<u8> {
        self.gpu.draw(f);
        while !self.gpu.poll() {}
        let scadr = self.gpu.parts().0.regs.reg(rp_drv_mbx_display::reg::GSCADR);
        let base = ((scadr & 0x7F_FFFF) * 16) as usize;
        let m = self.mem.borrow();
        m[base..base + SCREEN_BYTES]
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|p| rgb_565(u16::from_le_bytes(*p)))
            .collect()
    }
}

/// A recording played: each screen it made, with its time (ms since the
/// start), to `each`; the recording's end time. `wall` is the wallpaper
/// when the recording carries none ([`event::WALLPAPER`]); `pics` the
/// store its pictures are put in (emptied first).
pub fn play(
    file: &[u8],
    wall: Option<&[u8]>,
    pics: &'static Pics<'static>,
    each: &mut dyn FnMut(u64, Vec<u8>),
) -> Result<u64, String> {
    let bad = |e| format!("the recording: {e:?}");
    // The wallpaper first: the screen starts on it.
    let mut first = Player::new(file).map_err(bad)?;
    let mut recorded = None;
    while let Some(i) = first.read().map_err(bad)? {
        match i {
            Item::Event {
                kind: event::WALLPAPER,
                data,
                ..
            } => {
                recorded = Some(data.to_vec());
                break;
            }
            Item::Frame { .. } => break,
            _ => {}
        }
    }
    let wall = recorded
        .as_deref()
        .or(wall)
        .ok_or("the recording holds no wallpaper and none was given")?;
    pics.clear();
    let mut screen = Replay::new(wall, pics);
    let mut map: BTreeMap<u32, Pic> = BTreeMap::new();
    let mut p = Player::new(file).map_err(bad)?;
    let mut frame = Frame::new();
    let mut end = 0;
    while let Some(item) = p.read().map_err(bad)? {
        match item {
            Item::Pic { key } => {
                let d = p.pic(key).ok_or("a picture lost")?;
                let h = pics
                    .alloc(d.w, d.h)
                    .ok_or_else(|| format!("no room for a {} x {} picture", d.w, d.h))?;
                let words = &d.words;
                pics.write(h, |w| {
                    let n = w.len().min(words.len());
                    w[..n].copy_from_slice(&words[..n]);
                });
                map.insert(key, h);
            }
            Item::Event { kind, data, .. } => match kind {
                event::LOOK => screen.look(data.first() == Some(&1)),
                event::BACKDROP => screen.backdrop(backdrop_of(data)),
                _ => {}
            },
            Item::Frame { t } => {
                p.frame(&mut frame, &|k| map.get(&k).copied())
                    .map_err(bad)?;
                each(t, screen.draw(&frame));
                end = t;
            }
            Item::End { t } => end = t,
            Item::Header { .. } => {}
        }
    }
    Ok(end)
}

/// A recording made a Motion-JPEG `.avi` at `fps` frames a second (each
/// video frame the screen shown at its time), JPEG quality `quality`.
pub fn video(
    file: &[u8],
    wall: Option<&[u8]>,
    pics: &'static Pics<'static>,
    fps: u32,
    quality: u8,
) -> Result<Vec<u8>, String> {
    let mut shots: Vec<(u64, Vec<u8>)> = Vec::new();
    let end = play(file, wall, pics, &mut |t, s| shots.push((t, s)))?;
    let mut avi = avi::Avi::new(W as u32, H as u32, fps);
    let frames = (end * u64::from(fps)).div_ceil(1000).max(1);
    let mut k = 0;
    let mut last: Option<(usize, Vec<u8>)> = None;
    for n in 0..frames {
        let t = n * 1000 / u64::from(fps);
        while k + 1 < shots.len() && shots[k + 1].0 <= t {
            k += 1;
        }
        let Some((_, rgb)) = shots.get(k) else { break };
        // A screen held: its picture again (encoded once).
        let jpg = match &last {
            Some((i, j)) if *i == k => j.clone(),
            _ => {
                let j = jpeg::encode(rgb, W, H, quality);
                last = Some((k, j.clone()));
                j
            }
        };
        avi.frame(&jpg);
    }
    Ok(avi.finish())
}
