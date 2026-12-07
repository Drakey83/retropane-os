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
pub mod ring;

use std::collections::BTreeMap;

use rp_app::aurora::{Backdrop, Style};
use rp_capture::event;
use rp_capture::player::{Item, Player};
use rp_draw::{Frame, Renderer, pics::Pic, pics::Pics};
use rp_gfx::layer::{Layer, PlaneFormat};
use rp_gfx::render::CpuRenderer;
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

/// A backdrop as [`event::BACKDROP`]'s bytes (none: empty), as the image
/// writes them (`rp_today::rec::backdrop_bytes`).
#[must_use]
pub fn backdrop_bytes(b: Option<Backdrop>) -> Vec<u8> {
    let (d, n) = rp_today::rec::backdrop_bytes(b);
    d[..n].to_vec()
}

/// [`backdrop_bytes`] read back.
#[must_use]
pub fn backdrop_of(d: &[u8]) -> Option<Backdrop> {
    // Seven bytes before the streaks' strength was kept (R560): 50.
    if !(7..=8).contains(&d.len()) {
        return None;
    }
    Some(Backdrop {
        tint: u32::from_le_bytes([d[0], d[1], d[2], d[3]]),
        light: d[4] != 0,
        style: *Style::ALL.get(usize::from(d[5]))?,
        lightness: d[6],
        streaks: d.get(7).copied().unwrap_or(50),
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
            rp_draw::frost::light(
                y,
                &mut lit,
                rp_draw::frost::Streaks::of(b.light).at_strength(b.streaks),
            );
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

/// A page picture as the X51v's `build_page` makes it: drawn band by
/// band by the CPU, then 32 bits a pixel (Hourly) or ARGB4444 dithered,
/// kept here as ARGB8888 words (each nibble repeated) for the blend.
struct PagePic {
    rows: u16,
    words: Vec<u32>,
}

/// The page layer as shown: the page and its window (x, y, w, h, the
/// picture's row and column at its corner).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Shown {
    tab: u8,
    win: [u16; 6],
}

/// The tallest page picture's rows (Hourly's): the CPU's layer, as the
/// image's.
fn pic_rows() -> usize {
    usize::from(rp_shell::picture_rows(1))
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
    /// The CPU's page renderer, as the image's (one for every page).
    cpu: CpuRenderer<'static>,
    pages: [Option<PagePic>; 3],
    layer: Option<Shown>,
    scene: Option<[u16; 4]>,
    /// The carousel's 3D drawing (R576).
    pub ring: ring::Ring3d,
    /// The last screen drawn, before the layer and the 3D area.
    screen: Vec<u8>,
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
        let rows = pic_rows();
        let px = Box::leak(vec![0u32; W * rows].into_boxed_slice());
        let plane = Box::leak(vec![0u8; W * 4 * rows].into_boxed_slice());
        let layer = Layer::new(px, W as u32, rows as u32, W).expect("the page layer");
        let mut cpu = CpuRenderer::new(layer, plane, W * 4, PlaneFormat::Argb8888);
        cpu.set_pics(pics);
        Self {
            gpu,
            mem: mem.clone(),
            scratch,
            window: None,
            cpu,
            pages: [None, None, None],
            layer: None,
            scene: None,
            ring: ring::Ring3d::new(&mem),
            screen: vec![0; W * H * 3],
        }
    }

    /// The look (light or dark) and the streaks' strength (R560; 50 in a
    /// recording from before it): the wallpaper's frost made again.
    pub fn look(&mut self, light: bool, streaks: u8) {
        let look = rp_draw::frost::Streaks::of(light).at_strength(streaks);
        rp_today::frost_look(&mut self.gpu, &mut self.scratch, look);
    }

    /// The app windows' backdrop.
    pub fn backdrop(&mut self, want: Option<Backdrop>) {
        paint_window_backdrop(&mut self.gpu, &self.mem, want, &mut self.window);
    }

    /// The screen as shown kept (the compositor's `keep_screen`).
    pub fn keep(&mut self) {
        self.gpu.keep_shown();
    }

    /// The next frame starts from the kept screen (drawn whole if it
    /// can't, as the compositor does).
    pub fn seed(&mut self) {
        if !self.gpu.seed() {
            self.gpu.invalidate_all();
        }
    }

    /// `f` composed into the kept screen, not shown (the compositor's
    /// `compose_kept` and its landing): drawn, copied out to the kept
    /// picture, the screen on show copied back over the back picture.
    pub fn compose_kept(&mut self, f: &Frame) {
        self.gpu.kept_composed(None);
        // Held, as the graphics service holds every frame (`hold`): the
        // composed screen lands without being shown.
        self.gpu.hold = true;
        self.gpu.draw(f);
        while self.gpu.landed().is_none() && !self.gpu.poll() {}
        self.gpu.hold = false;
        let Some(src) = self.gpu.landed() else {
            self.gpu.kept_composed(Some(false));
            return;
        };
        let (kept, front) = (self.gpu.kept_at(), self.gpu.front());
        {
            let mut m = self.mem.borrow_mut();
            m.copy_within(src..src + SCREEN_BYTES, kept);
            m.copy_within(front..front + SCREEN_BYTES, src);
        }
        self.gpu.keep_front();
        self.gpu.kept_composed(Some(true));
    }

    /// A page's band drawn by the CPU (`d`: [`event::PAGE_BAND`]'s bytes);
    /// the page's picture made when its last band is in.
    pub fn page_band(&mut self, d: &[u8], f: &Frame) {
        let Some(d) = d.get(..9) else { return };
        let u = |i: usize| u16::from_le_bytes([d[i], d[i + 1]]);
        let (tab, top, n, rows, wide, lit) = (d[0], u(1), u(3), u(5), d[7] != 0, d[8] != 0);
        self.cpu.set_streaks(
            lit.then(|| {
                i32::from(rp_shell::weather_app::PAGE.y) - i32::from(rp_shell::LAYER_MARGIN)
            }),
        );
        let _ = self.cpu.draw(f);
        if top + n < rows || usize::from(tab) >= self.pages.len() {
            return;
        }
        let rows_n = usize::from(rows).min(pic_rows());
        let mut words = vec![0u32; W * rows_n];
        if wide {
            let p = self.cpu.plane();
            for (i, w) in words.iter_mut().enumerate() {
                *w = u32::from_le_bytes([p[4 * i], p[4 * i + 1], p[4 * i + 2], p[4 * i + 3]]);
            }
        } else {
            let mut half = [0u8; W * 2];
            for y in 0..rows_n {
                let r = rp_gfx::Rect::new(0, y as u32, W as u32, 1);
                let _ = rp_gfx::layer::flush(
                    &self.cpu.layer().view(),
                    PlaneFormat::Argb4444Dithered,
                    &mut half,
                    0,
                    &[r],
                );
                for (x, q) in half.as_chunks::<2>().0.iter().enumerate() {
                    let v = u16::from_le_bytes(*q);
                    let n4 = |s: u16| u32::from((v >> s) & 15) * 17;
                    words[y * W + x] = n4(12) << 24 | n4(8) << 16 | n4(4) << 8 | n4(0);
                }
            }
        }
        self.pages[usize::from(tab)] = Some(PagePic { rows, words });
    }

    /// The page layer (`d`: [`event::LAYER`]'s bytes; empty: down).
    pub fn layer(&mut self, d: &[u8]) {
        self.layer = d.get(..13).map(|d| {
            let u = |i: usize| u16::from_le_bytes([d[1 + 2 * i], d[2 + 2 * i]]);
            Shown {
                tab: d[0],
                win: [u(0), u(1), u(2), u(3), u(4), u(5)],
            }
        });
    }

    /// The 3D area (`d`: [`event::SCENE`]'s bytes; empty: closed).
    pub fn scene(&mut self, d: &[u8]) {
        let was = self.scene;
        self.scene = d.get(..8).map(|d| {
            let u = |i: usize| u16::from_le_bytes([d[2 * i], d[2 * i + 1]]);
            [u(0), u(1), u(2), u(3)]
        });
        self.ring.area(self.scene);
        // Closed: its area goes back to 2D, drawn whole on the next frame
        // (the graphics service's `close_scene`).
        if was.is_some() && self.scene.is_none() {
            self.gpu.invalidate_all();
        }
    }

    /// The screen shown now: its first byte in the 2700G's memory.
    #[must_use]
    pub fn front(&mut self) -> usize {
        let scadr = self.gpu.parts().0.regs.reg(rp_drv_mbx_display::reg::GSCADR);
        ((scadr & 0x7F_FFFF) * 16) as usize
    }

    /// `f` drawn; the screen as RGB, the layer and the 3D area over it.
    pub fn draw(&mut self, f: &Frame) -> Vec<u8> {
        self.gpu.draw(f);
        while !self.gpu.poll() {}
        let base = self.front();
        self.screen = {
            let m = self.mem.borrow();
            m[base..base + SCREEN_BYTES]
                .as_chunks::<2>()
                .0
                .iter()
                .flat_map(|p| rgb_565(u16::from_le_bytes(*p)))
                .collect()
        };
        self.shown()
    }

    /// The last screen with the page layer blended over it (each pixel by
    /// its alpha, rounded, as the display's video plane does; a page the
    /// recording never drew shows its window plainly) and the 3D area's
    /// last ring (R576; the 2D screen there before its first, and under a
    /// moving list's scene).
    #[must_use]
    pub fn shown(&self) -> Vec<u8> {
        let mut out = self.screen.clone();
        if let Some(s) = self.layer {
            let [x0, y0, w, h, row, col] = s.win.map(usize::from);
            let page = self.pages.get(usize::from(s.tab)).and_then(Option::as_ref);
            for y in 0..h {
                for x in 0..w {
                    let (sx, sy) = (x0 + x, y0 + y);
                    if sx >= W || sy >= H {
                        continue;
                    }
                    let o = (sy * W + sx) * 3;
                    let p = match page {
                        Some(p) if row + y < usize::from(p.rows) && col + x < W => {
                            p.words[(row + y) * W + col + x]
                        }
                        Some(_) => continue,
                        // The app's own frame held aside (an opening's
                        // last step): the replay drew it on screen already.
                        None if s.tab == u8::MAX => continue,
                        // A page the recording never drew: plainly, the
                        // glass's middle grey, half through.
                        None => 0x8080_8080,
                    };
                    let a = p >> 24;
                    let c = [(p >> 16) & 255, (p >> 8) & 255, p & 255];
                    for k in 0..3 {
                        let d = u32::from(out[o + k]);
                        // The emulator's mix (intel-2700g.c's planes), rounded.
                        out[o + k] = ((c[k] * a + d * (255 - a) + 127) / 255) as u8;
                    }
                }
            }
        }
        // The carousel's frames over its area. A scene the ring never drew
        // in (a moving list's, R414: the 2D frame drew the list) leaves
        // the 2D screen there.
        if let (Some([x0, y0, w, h]), Some(ring)) =
            (self.scene.map(|a| a.map(usize::from)), self.ring.rgb())
        {
            for y in y0..(y0 + h).min(H) {
                for x in x0..(x0 + w).min(W) {
                    let o = (y * W + x) * 3;
                    let i = ((y - y0) * w + x - x0) * 3;
                    out[o..o + 3].copy_from_slice(&ring[i..i + 3]);
                }
            }
        }
        out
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
    // The carousel's held faces read ahead (R576): a face's pixels may
    // come after the frames that show it.
    let mut parts = Vec::new();
    let mut ahead = Player::new(file).map_err(bad)?;
    while let Some(i) = ahead.read().ok().flatten() {
        if let Item::Event {
            kind: event::FACE_PART,
            data,
            ..
        } = i
        {
            parts.push(ring::face_part(data).ok_or("a face's part damaged")?);
        }
    }
    let held = ring::held_faces(&parts);
    drop(parts);
    pics.clear();
    let mut screen = Replay::new(wall, pics);
    let mut map: BTreeMap<u32, Pic> = BTreeMap::new();
    let mut p = Player::new(file).map_err(bad)?;
    let mut frame = Frame::new();
    let mut end = 0;
    // Where the next frame goes, if not the screen (its event's kind and
    // bytes).
    let mut target: Option<(u8, Vec<u8>)> = None;
    // A recording cut short by a reset (R573: its file claimed whole as it
    // started) holds what was recorded, then the rest of its run: it plays
    // to its last whole record.
    let mut frames = 0u32;
    loop {
        let item = match p.read() {
            Ok(Some(i)) => i,
            Ok(None) => break,
            Err(_) if frames > 0 => break,
            Err(e) => return Err(bad(e)),
        };
        if matches!(item, Item::Frame { .. }) {
            frames += 1;
        }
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
            Item::Event { kind, data, t } => match kind {
                event::LOOK => {
                    screen.look(data.first() == Some(&1), data.get(1).copied().unwrap_or(50))
                }
                event::BACKDROP => screen.backdrop(backdrop_of(data)),
                event::KEEP => screen.keep(),
                event::SEED => screen.seed(),
                event::KEPT_NEXT | event::PAGE_BAND => target = Some((kind, data.to_vec())),
                event::FACES_DROPPED => screen.ring.drop_faces(),
                event::FACE_GONE => screen
                    .ring
                    .gone(usize::from(data.first().copied().unwrap_or(u8::MAX))),
                event::FACE => {
                    let at = screen.front();
                    screen
                        .ring
                        .take(usize::from(data.first().copied().unwrap_or(u8::MAX)), at);
                }
                event::FACE_HELD => {
                    if let Some(d) = data.get(..3) {
                        let id = u16::from_le_bytes([d[1], d[2]]);
                        screen.ring.held(usize::from(d[0]), held.get(&id));
                    }
                }
                event::RING => {
                    screen.ring.frame(data);
                    each(t, screen.shown());
                    end = t;
                }
                event::LAYER | event::SCENE => {
                    if kind == event::LAYER {
                        screen.layer(data);
                    } else {
                        screen.scene(data);
                    }
                    // The layer moves without a frame: the screen shown
                    // changes all the same.
                    each(t, screen.shown());
                    end = t;
                }
                _ => {}
            },
            Item::Frame { t } => {
                match p.frame(&mut frame, &|k| map.get(&k).copied()) {
                    Ok(()) => {}
                    // The run's old bytes past a cut-short recording.
                    Err(_) if frames > 1 => break,
                    Err(e) => return Err(bad(e)),
                }
                match target.take() {
                    Some((event::KEPT_NEXT, _)) => screen.compose_kept(&frame),
                    Some((_, d)) => screen.page_band(&d, &frame),
                    None => each(t, screen.draw(&frame)),
                }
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
