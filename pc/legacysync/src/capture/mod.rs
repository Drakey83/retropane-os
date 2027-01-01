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
#[cfg(windows)]
pub mod crop;
pub mod cursor;
pub mod film;
pub mod jpeg;
pub mod kept;
pub mod live;
pub mod maps;
#[cfg(windows)]
pub mod mp4;
pub mod ring;
pub mod smaller;
pub mod video;

use std::collections::BTreeMap;

use rp_app::aurora::{Backdrop, Style};
use rp_capture::event;
use rp_capture::player::{Item, Player};
use rp_draw::{Frame, Renderer, pics::Pic, pics::Pics};
use rp_gfx::layer::{Layer, PlaneFormat};
use rp_gfx::render::CpuRenderer;
use rp_graphics::host::{Both, both};
use rp_graphics::{Graphics, Step, ThreeD};
use rp_mbx_render::model::{self, Mem, Shared};
use rp_mbx_render::{Layout, Mbx2dRenderer, SCREEN_BYTES, STRIDE16};
use rp_mbx3d_render::model::SimClock;
use rp_vram_map::{POOL, Pool, Region};

/// The 2D engine's model, as the X51v's renderer drives it, on the
/// register window it shares with the 3D core's model (audit C112: the
/// graphics service composes a moving list by the 3D core, as on the X51v).
pub type Gpu = Mbx2dRenderer<Both, Mem>;

/// The renderer's time source: a count that moves on every read (as the
/// graphics service's host tests give it), so a wait the renderer bounds
/// by time ends on the models, which never take any.
fn ticks() -> u32 {
    static T: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    T.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// A refresh of the X51v's panel at 60 Hz, microseconds.
const REFRESH_US: u32 = 16_667;

/// The app windows' backdrop's place in the model's 16 MB (the pool's far
/// end): the replay's graphics service gives out the pool below it.
pub const WINDOW_BACKDROP_AT: usize = 0xE6_0000;

/// The replay's picture store's classes (width in words, rows, slots):
/// roomy enough for any picture of the X51v's store (its largest a
/// program's map) and for every picture a recording defines at once,
/// within the store's 256 slots on the PC (~52 MB, the PC's memory no
/// limit). os-0012's recording (One Settings) defined 90: 29 up to 64
/// px, 58 up to 128 (the old 32 such slots: "no room for a 38 x 100
/// picture"), 2 up to 256, 1 up to 512. os-0041's (2026-12-17, the
/// switcher's cards) defined 54 up to 256 and ran the old 40 out: no
/// video at all; 106 now (the store's 318 slots: 314), and when one class
/// is full anyway the picture drawn longest ago gives way.
pub const PIC_CLASSES: &[(u16, u16, u8)] = &[
    (64, 64, 96),
    (128, 128, 96),
    (256, 256, 106),
    (512, 512, 16),
    (1024, 1024, 4),
];

/// Picture `k` (its slot above 16 bits, its version below), else the
/// newest version of its slot held before it, else any held version of
/// it: a picture renewed while its new version was still coming in
/// (Spotify's cover, Notes' ink) shows as it was, not as a hole for those
/// frames (2026-12-20; remake of 233231: 416 frames drew without a
/// picture begun but not whole).
fn held_pic(map: &BTreeMap<u32, Pic>, k: u32) -> Option<Pic> {
    if let Some(h) = map.get(&k) {
        return Some(*h);
    }
    let slot = k & !0xFFFF;
    map.range(slot..k)
        .next_back()
        .or_else(|| map.range(k..=slot | 0xFFFF).next())
        .map(|(_, h)| *h)
}

/// Room for a `w` x `h` picture in a full store: the pictures drawn
/// longest ago (never drawn first) give way, one at a time, until it fits.
/// Lossy only for a picture the recording draws again after so long, and
/// the old way was no video at all.
fn make_room(
    pics: &Pics<'_>,
    map: &mut BTreeMap<u32, Pic>,
    last: &BTreeMap<u32, u64>,
    w: u16,
    h: u16,
) -> Option<Pic> {
    let mut order: Vec<(u64, u32)> = map
        .keys()
        .map(|k| (last.get(k).copied().unwrap_or(0), *k))
        .collect();
    order.sort_unstable();
    for (_, k) in order {
        if let Some(old) = map.remove(&k) {
            pics.free(old);
        }
        if let Some(h) = pics.alloc(w, h) {
            return Some(h);
        }
    }
    None
}

/// A picture store of [`PIC_CLASSES`], made for good (a renderer holds its
/// store for its life).
#[must_use]
pub fn new_pics() -> &'static Pics<'static> {
    let block = Box::leak(vec![0u32; Pics::words(PIC_CLASSES)].into_boxed_slice());
    Box::leak(Box::new(Pics::new(block, PIC_CLASSES)))
}

/// Replays done on one thread for this program's life, with one picture
/// store (R897: LegacySync's window made one for each video, 69 MB, and
/// held every one until it closed).
struct Replayer<T>(std::sync::Mutex<Option<std::sync::mpsc::Sender<Job<T>>>>);

/// A recording to replay, the wallpaper given for it, and where what comes
/// of it goes.
type Job<T> = (
    Vec<u8>,
    Option<Vec<u8>>,
    std::sync::mpsc::Sender<Result<T, String>>,
);

/// What a [`Replayer`] does with a recording.
type Work<T> = fn(&[u8], Option<&[u8]>, &'static Pics<'static>) -> Result<T, String>;

impl<T: Send + 'static> Replayer<T> {
    const fn new() -> Self {
        Self(std::sync::Mutex::new(None))
    }

    fn run(&self, file: Vec<u8>, wall: Option<Vec<u8>>, work: Work<T>) -> Result<T, String> {
        let failed = || "the screens' replay failed".to_string();
        let (back, done) = std::sync::mpsc::channel();
        {
            let mut to = self.0.lock().map_err(|_| failed())?;
            let job = (file, wall, back);
            let left = match to.as_ref() {
                Some(t) => t.send(job).err().map(|e| e.0),
                None => Some(job),
            };
            // none yet, or the last one panicked in a recording
            if let Some(job) = left {
                let (tx, jobs) = std::sync::mpsc::channel::<Job<T>>();
                std::thread::spawn(move || {
                    crate::recordings::unthrottled();
                    let pics = new_pics();
                    for (file, wall, back) in jobs {
                        let _ = back.send(work(&file, wall.as_deref(), pics));
                    }
                });
                tx.send(job).map_err(|_| failed())?;
                *to = Some(tx);
            }
        }
        done.recv().map_err(|_| failed())?
    }
}

/// [`screens`] of `file`, on the thread that replays recordings.
///
/// # Errors
/// The recording can't be read, or its replay failed.
pub fn replayed(file: Vec<u8>) -> Result<Screens, String> {
    static ONE: Replayer<Screens> = Replayer::new();
    ONE.run(file, None, screens)
}

/// The film's window of each screen, and when.
type Windows = Vec<(u64, std::sync::Arc<Vec<u8>>)>;

/// `file`'s page with the film's window white: a second replay beside the
/// first, on a thread and with a store of its own.
fn whites(file: &[u8], wall: Option<&[u8]>) -> Result<Windows, String> {
    static ONE: Replayer<Windows> = Replayer::new();
    ONE.run(
        file.to_vec(),
        wall.map(<[u8]>::to_vec),
        |file, wall, pics| {
            let mut seen: Windows = Vec::new();
            play_as(file, wall, pics, true, &mut |t, px| {
                let w = film::window(&px);
                let w = match seen.last() {
                    Some(l) if *l.1 == w => l.1.clone(),
                    _ => std::sync::Arc::new(w),
                };
                seen.push((t, w));
            })
            .map(|_| seen)
        },
    )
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
pub fn paint_window_backdrop<R: rp_hal_api::RegisterBus>(
    gpu: &mut Mbx2dRenderer<R, Mem>,
    mem: &Shared,
    want: Option<Backdrop>,
    painted: &mut Option<Backdrop>,
) {
    const AT: usize = WINDOW_BACKDROP_AT;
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
    /// The graphics service, as rp-today drives it (its 2D renderer and 3D
    /// core; a moving list composed by the 3D core: audit C112).
    g: Graphics<'static, Both, Mem>,
    /// The service's clock (the models run in no time; waits jump it).
    clock: SimClock,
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
    /// An app opening in depth on the planes (R557): when its first frame
    /// showed (ms), whether it is a closing, the leaving screen's picture
    /// on the video plane (RGB), and the time shown (ms).
    depth: Option<(u64, bool, Vec<u8>)>,
    at_ms: u64,
    /// The wallpaper's file, for the radar's going (R898).
    wall: Option<Vec<u8>>,
    /// R898: the radar's map shown (colored), its look and window.
    radar_map: Option<(Vec<u32>, rp_weather::maplayers::Look, Option<Backdrop>)>,
    /// R898: the rain frames the recording gave, decoded, by number.
    rain: Vec<Option<Vec<u32>>>,
}

/// R897: the renderer is leaked (it asks for memory held for good, as the
/// image's is), so the 2700G's 16 MB it was lent is let go here: nothing
/// draws in it again.
impl Drop for Replay {
    fn drop(&mut self) {
        if let Ok(mut m) = self.mem.try_borrow_mut() {
            *m = Vec::new();
        }
    }
}

impl Replay {
    /// A renderer showing the wallpaper `wall` (the image's own file), its
    /// pictures from `pics`.
    #[must_use]
    pub fn new(wall: &[u8], pics: &'static Pics<'static>) -> Self {
        let mem = model::memory();
        let clock = SimClock::default();
        let mut gpu =
            Mbx2dRenderer::new(both(&mem, &clock), Mem(mem.clone()), Layout::X51V, ticks, 1);
        gpu.set_pics(pics);
        let mut scratch = rp_today::WallScratch::new();
        rp_today::show_gpu(&mut gpu, wall, |_| {}, &mut scratch);
        let wall = Some(wall.to_vec());
        let (radar_map, rain) = (None, vec![None; rp_weather::radar::PAST]);
        // The service's parts live as long as the program (a replay's
        // renderer, 3D state and the compose's rows: ~3 MB a recording
        // played, as the image holds them for good).
        let pool = Region {
            size: WINDOW_BACKDROP_AT as u32 - POOL.at,
            ..POOL
        };
        let mut g = Graphics::new(
            Box::leak(Box::new(gpu)),
            Pool::new(pool),
            Some(Box::leak(Box::new(ThreeD::new()))),
        );
        let rows = Box::leak(vec![0u32; rp_graphics::compose::WORDS].into_boxed_slice());
        assert!(g.lend_rows(rows), "the compose's rows");
        // The X51v's measured times (docs/hw/2700g.md: the whole screen's
        // copy 3,149 us; a scene's render 6,900-8,400 us, rp-mbx3d-render's
        // scan tests): the models take none.
        g.host_times((6_900, 8_400), 3_149);
        let rows = pic_rows();
        let px = Box::leak(vec![0u32; W * rows].into_boxed_slice());
        let plane = Box::leak(vec![0u8; W * 4 * rows].into_boxed_slice());
        let layer = Layer::new(px, W as u32, rows as u32, W).expect("the page layer");
        let mut cpu = CpuRenderer::new(layer, plane, W * 4, PlaneFormat::Argb8888);
        cpu.set_pics(pics);
        Self {
            g,
            clock,
            mem: mem.clone(),
            scratch,
            window: None,
            cpu,
            pages: [None, None, None],
            layer: None,
            scene: None,
            // Its own memory: the ring's textures and scene would share the
            // pool and 3D regions with the service's.
            ring: ring::Ring3d::new(&model::memory()),
            screen: vec![0; W * H * 3],
            depth: None,
            at_ms: 0,
            wall,
            radar_map,
            rain,
        }
    }

    /// The look (light or dark) and the streaks' strength (R560; 50 in a
    /// recording from before it): the wallpaper's frost made again.
    pub fn look(&mut self, light: bool, streaks: u8) {
        let look = rp_draw::frost::Streaks::of(light).at_strength(streaks);
        rp_today::frost_look(self.g.two_d(), &mut self.scratch, look);
    }

    /// The contrast dial moved ([`event::DIAL`]): the wallpaper made again
    /// through its curve, as the X51v makes it (the recording holds the
    /// wallpaper's file, before any curve), under the radar's map if up.
    /// The glass takes the dial from each frame.
    pub fn dial(&mut self, data: &[u8]) {
        let (step, original) = match *data {
            [step, original] => (step, original == 1),
            _ => (rp_draw::look::DEFAULT_STEP, false),
        };
        let Some(wall) = self.wall.as_deref() else {
            return;
        };
        if !self.scratch.set_picture(step, original) {
            return;
        }
        let two_d = self.g.two_d();
        let _ = rp_today::show_backdrop(two_d, wall, None, None, &mut self.scratch, 0);
        if let Some((map, _, window)) = self.radar_map.as_ref() {
            let s = &mut self.scratch;
            let _ = rp_today::show_backdrop(two_d, wall, Some(map), *window, s, 0);
            rp_today::show_radar(two_d, map, None);
            rp_today::show_window(two_d, *window);
        }
    }

    /// R898: the radar's map into the wallpaper ([`event::RADAR`]): from
    /// the card's own map file, the look's water while it is missing;
    /// empty `data`, the wallpaper back.
    pub fn radar(&mut self, data: &[u8]) {
        use rp_weather::maplayers;
        let Some(wall) = self.wall.clone() else {
            return;
        };
        self.rain.iter_mut().for_each(|f| *f = None);
        if data.len() < 10 {
            self.radar_map = None;
            let _ =
                rp_today::show_backdrop(self.g.two_d(), &wall, None, None, &mut self.scratch, 0);
            return;
        }
        let look = match data[0] {
            0 => maplayers::Look::Paper,
            2 => maplayers::Look::Night,
            _ => maplayers::Look::Ink,
        };
        let i32_at =
            |k: usize| i32::from_le_bytes([data[k], data[k + 1], data[k + 2], data[k + 3]]);
        let key = rp_weather::mapcard::Key {
            lat: i32_at(1),
            lon: i32_at(5),
            zoom: data[9],
        };
        let window = backdrop_of(&data[10..]);
        let mut map = vec![maplayers::water(look); maplayers::W * maplayers::H];
        if data[0] != 0xFF
            && let Some(layers) = layers_of(key)
        {
            maplayers::colour(&layers, look, &mut map);
        }
        let _ = rp_today::show_backdrop(
            self.g.two_d(),
            &wall,
            Some(&map),
            window,
            &mut self.scratch,
            0,
        );
        rp_today::show_radar(self.g.two_d(), &map, None);
        rp_today::show_window(self.g.two_d(), window);
        self.radar_map = Some((map, look, window));
    }

    /// R898: the radar's rain frame shown ([`event::RAIN`]): its file kept
    /// when given (checked as the X51v checks it), then blended over the
    /// map as the X51v blends it (`maplayers::rain_over`).
    pub fn rain(&mut self, data: &[u8]) {
        use rp_weather::maplayers;
        let Some((&f, file)) = data.split_first() else {
            return;
        };
        let f = usize::from(f);
        if !file.is_empty() && f < self.rain.len() {
            let mut px = vec![0u32; maplayers::W * maplayers::H];
            self.rain[f] = rp_weather::rprn::decode(file, &mut px)
                .is_ok()
                .then_some(px);
        }
        let Some((map, look, window)) = self.radar_map.as_ref() else {
            return;
        };
        let shown = self.rain.get(f).and_then(Option::as_ref).map(|rain| {
            map.iter()
                .zip(rain)
                .map(|(&m, &c)| maplayers::rain_over(m, c, *look))
                .collect::<Vec<u32>>()
        });
        rp_today::show_radar(self.g.two_d(), shown.as_deref().unwrap_or(map), None);
        rp_today::show_window(self.g.two_d(), *window);
    }

    /// The app windows' backdrop.
    pub fn backdrop(&mut self, want: Option<Backdrop>) {
        paint_window_backdrop(self.g.two_d(), &self.mem, want, &mut self.window);
    }

    /// The screen as shown kept (the compositor's `keep_screen`).
    pub fn keep(&mut self) {
        self.g.two_d().keep_shown();
    }

    /// The next frame starts from the kept screen (drawn whole if it
    /// can't, as the compositor does).
    pub fn seed(&mut self) {
        if !self.g.two_d().seed() {
            self.g.two_d().invalidate_all();
        }
    }

    /// `f` composed into the kept screen, not shown (the compositor's
    /// `compose_kept` and its landing): drawn, copied out to the kept
    /// picture, the screen on show copied back over the back picture.
    pub fn compose_kept(&mut self, f: &Frame) {
        let gpu = self.g.two_d();
        gpu.kept_composed(None);
        // Held, as the graphics service holds every frame (`hold`): the
        // composed screen lands without being shown.
        gpu.hold = true;
        gpu.draw(f);
        while gpu.landed().is_none() && !gpu.poll() {}
        gpu.hold = false;
        let Some(src) = gpu.landed() else {
            gpu.kept_composed(Some(false));
            return;
        };
        let (kept, front) = (gpu.kept_at(), gpu.front());
        {
            let mut m = self.mem.borrow_mut();
            m.copy_within(src..src + SCREEN_BYTES, kept);
            m.copy_within(front..front + SCREEN_BYTES, src);
        }
        let gpu = self.g.two_d();
        gpu.keep_front();
        gpu.kept_composed(Some(true));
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
            self.g.two_d().invalidate_all();
        }
    }

    /// What an event outside the frames does to the screen; whether what is
    /// shown changed by it. `None`: not one of those (the fade, where a
    /// frame goes, the faces' pixels and the sound are the caller's).
    fn told(&mut self, kind: u8, data: &[u8]) -> Option<bool> {
        let card = usize::from(data.first().copied().unwrap_or(u8::MAX));
        match kind {
            event::LOOK => self.look(card == 1, data.get(1).copied().unwrap_or(50)),
            event::BACKDROP => self.backdrop(backdrop_of(data)),
            event::RADAR => self.radar(data),
            event::DIAL => self.dial(data),
            event::PLACES => self.ring.stand(data),
            event::RAIN => self.rain(data),
            event::KEEP => self.keep(),
            event::SEED => self.seed(),
            event::FACES_DROPPED => self.ring.drop_faces(),
            event::FACE_GONE => self.ring.gone(card),
            event::FACE => {
                let at = self.front();
                self.ring.take(card, &self.mem, at);
            }
            event::RING => self.ring.frame(data),
            event::CARDS => self.ring.cards(data),
            // The layer moves without a frame: the screen shown changes all
            // the same.
            event::LAYER => self.layer(data),
            event::SCENE => self.scene(data),
            _ => return None,
        }
        Some(matches!(
            kind,
            event::RING | event::CARDS | event::LAYER | event::SCENE
        ))
    }

    /// The screen shown now: its first byte in the 2700G's memory.
    #[must_use]
    pub fn front(&mut self) -> usize {
        let scadr = self
            .g
            .two_d()
            .parts()
            .0
            .regs
            .two
            .reg(rp_drv_mbx_display::reg::GSCADR);
        ((scadr & 0x7F_FFFF) * 16) as usize
    }

    /// `f` drawn; the screen as RGB, the layer and the 3D area over it.
    ///
    /// Drawn by the graphics service as rp-today draws it
    /// (`frame_moving`): a moving list composed by the 3D core where the
    /// X51v's is, so its pixels are the device's (audit C112); `f`'s
    /// damage is cut where the scene draws.
    ///
    /// `t_ms`: the frame's time in the recording, the service's clock (the
    /// scan's place decides when a 3D render may start, as on the X51v).
    /// A list frame whose render the service put off (held for the scan,
    /// or screen 0 not caught up) is given the refreshes the device gave
    /// it: its passes with nothing new aren't recorded (the same frame
    /// again), so empty frames a refresh apart stand in for them.
    pub fn draw(&mut self, f: &mut Frame, t_ms: u64) -> Vec<u8> {
        let now = u32::try_from(t_ms.saturating_mul(1000)).unwrap_or(u32::MAX);
        if now > self.clock.0.get() {
            self.clock.set(now);
        }
        let listed = f.moving().is_some();
        // A client's scene open (the carousel's): the compose yields to
        // it, as the service does.
        let mut step = if self.scene.is_some() {
            self.g.frame(f, &mut self.clock)
        } else {
            self.g.frame_moving(f, &mut self.clock)
        };
        self.settle(&mut step);
        let mut empty = Frame::new();
        for _ in 0..8 {
            if !listed || self.scene.is_some() || !matches!(step, Ok(Step::Idle)) {
                break;
            }
            if self.g.scene_area().is_none() {
                break;
            }
            self.clock.set(self.clock.0.get().wrapping_add(REFRESH_US));
            empty.clear();
            step = self.g.frame(&empty, &mut self.clock);
            self.settle(&mut step);
        }
        if step.is_err() {
            // Refused (the service busy, which a replay's one frame at a
            // time never leaves it): drawn by the 2D engine.
            let gpu = self.g.two_d();
            gpu.draw(f);
            while !gpu.poll() {}
        }
        let base = self.front();
        let rgb = |at: usize| -> Vec<u8> {
            let m = self.mem.borrow();
            m[at..at + SCREEN_BYTES]
                .as_chunks::<2>()
                .0
                .iter()
                .flat_map(|p| rgb_565(u16::from_le_bytes(*p)))
                .collect()
        };
        self.screen = rgb(base);
        // An opening in depth (R557): the leaving screen as the renderer
        // put it on the video plane (its address in `VSCADR`); its clock
        // from the frame that first shows it, as the renderer's.
        self.at_ms = t_ms;
        self.depth = if self.g.two_d().depth_shown() {
            let vscadr = self
                .g
                .two_d()
                .parts()
                .0
                .regs
                .two
                .reg(rp_drv_mbx_display::layers::reg::VSCADR);
            let under = rgb(((vscadr & 0x7F_FFFF) * 16) as usize);
            let back = f.cmds().any(|c| {
                matches!(
                    c,
                    rp_draw::Cmd::Layers {
                        op: rp_draw::LayerOp::Depth { back: true, .. }
                    }
                )
            });
            let since = self.depth.as_ref().map_or(t_ms, |d| d.0);
            Some((since, back, under))
        } else {
            None
        };
        self.shown()
    }

    /// An opening in depth's refreshes (60 a second) before `t` (ms) to
    /// `each`: the planes' alphas move every refresh between its frames
    /// (the renderer's `depth_tick`), its pictures only with them.
    pub fn depth_steps(&mut self, t: u64, each: &mut dyn FnMut(u64, Vec<u8>)) {
        let Some(since) = self.depth.as_ref().map(|d| d.0) else {
            return;
        };
        let len = u64::from(rp_draw::depth::MS);
        for k in 1.. {
            let at = since + (k * 1000 + 30) / 60;
            if at >= t || at > since + len {
                break;
            }
            if at > self.at_ms {
                self.at_ms = at;
                each(at, self.shown());
            }
        }
    }

    /// `step` run to its end: the models take no time, so each wait is
    /// the clock jumped to it.
    fn settle(&mut self, step: &mut Result<Step, rp_graphics::Error>) {
        for _ in 0..100_000 {
            match *step {
                Ok(Step::Wait(t)) => {
                    self.clock.set(t);
                    *step = Ok(self.g.poll(&mut self.clock));
                }
                _ => break,
            }
        }
    }

    /// The last screen with the page layer blended over it (each pixel by
    /// its alpha, rounded, as the display's video plane does; a page the
    /// recording never drew shows its window plainly) and the 3D area's
    /// last ring (R576; the 2D screen there before its first, and under a
    /// moving list's scene).
    #[must_use]
    pub fn shown(&self) -> Vec<u8> {
        let mut out = self.screen.clone();
        // An opening in depth: the arriving screen (the graphics plane, its
        // alpha) over the leaving one (the video plane, its alpha over the
        // black background), each mixed with the layer's rounding.
        if let Some((since, back, under)) = self.depth.as_ref() {
            let us = (self.at_ms - since).saturating_mul(1000);
            let p = rp_draw::depth::progress(u32::try_from(us).unwrap_or(u32::MAX));
            let q = if *back { 255 - p } else { p };
            let (ag, av) = (
                u32::from(rp_draw::depth::alpha(q)),
                u32::from(rp_draw::depth::dim(q)),
            );
            for (o, &v) in out.iter_mut().zip(under) {
                let v = (u32::from(v) * av + 127) / 255;
                *o = ((u32::from(*o) * ag + v * (255 - ag) + 127) / 255) as u8;
            }
        }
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

/// The look's cross-fade as the X51v shows it (`rp_graphics`'s fade): the
/// old screen on the video plane over the new look's frame, its alpha
/// stepped down once a refresh along [`rp_graphics::alpha_at`], mixed as
/// the display mixes its planes (the layer's rounding above).
struct Fade {
    /// The screen shown when it began.
    old: Vec<u8>,
    /// The new look's frame drawn under it, and its time (ms).
    under: Option<(u64, Vec<u8>)>,
}

impl Fade {
    /// Its refreshes (60 a second) before `t` (ms) to `each`; at its end
    /// the new frame alone. Whether it is over by `t` (a newer screen ends
    /// it sooner: the caller's).
    fn steps(&mut self, t: u64, each: &mut dyn FnMut(u64, Vec<u8>)) -> bool {
        let Some((from, new)) = self.under.as_ref() else {
            return false;
        };
        let len = u64::from(rp_graphics::FADE_US) / 1000;
        for k in 1.. {
            let at = from + (k * 1000 + 30) / 60;
            if at >= t || at >= from + len {
                break;
            }
            let a = u32::from(rp_graphics::alpha_at(((at - from) * 1000) as u32));
            let mix = self
                .old
                .iter()
                .zip(new)
                .map(|(&o, &n)| ((u32::from(o) * a + u32::from(n) * (255 - a) + 127) / 255) as u8)
                .collect();
            each(at, mix);
        }
        let over = t >= from + len;
        if over {
            each(from + len, new.clone());
        }
        over
    }
}

/// R898: the X51v's card (its root), where a replay finds the maps it
/// kept ([`map_from_card`]); set by whoever makes the video from it.
static CARD: std::sync::Mutex<Option<std::path::PathBuf>> = std::sync::Mutex::new(None);

/// The card a recording's maps are read from (once; later calls keep it).
pub fn use_card(root: &std::path::Path) {
    // (the newest: a video made with the card away must not hold the rest
    // of this run to that)
    if let Ok(mut c) = CARD.lock() {
        *c = Some(root.to_path_buf());
    }
}

/// A map picture from its recipe ([`rp_shell::prog_map::map_recipe`],
/// latitude, longitude): the X51v's own kept map file for that place and
/// zoom, checked as the X51v checks it (the card is the X51v's, hostile
/// input), colored as it colored it.
fn map_from_card(a: u32, lat: u32, lon: u32, w: u16, h: u16) -> Option<Vec<u32>> {
    use rp_weather::{mapcard, maplayers};
    let (zoom, light) = rp_shell::prog_map::of_map_recipe(a)?;
    let (mw, mh) = rp_app::kit::MAP_PIC;
    if (w, h) != (mw / 2, mh) {
        return None;
    }
    let key = mapcard::Key {
        lat: lat.cast_signed(),
        lon: lon.cast_signed(),
        zoom,
    };
    let layers = layers_of(key)?;
    let look = if light {
        maplayers::Look::Paper
    } else {
        maplayers::Look::Night
    };
    let mut out = vec![0u32; usize::from(w) * usize::from(h)];
    rp_shell::prog_map::map_picture(&layers, look, &mut out);
    Some(out)
}

thread_local! {
    /// The maps the recording this thread replays holds itself ([`play`]).
    static MAPS: std::cell::RefCell<Option<rp_capture::map::Maps>> =
        const { std::cell::RefCell::new(None) };
}

/// The unpacked layers of `key`'s map: the recording's own, else the
/// card's or the PC's copy of it; none of them, and the video says so.
fn layers_of(key: rp_weather::mapcard::Key) -> Option<Vec<u8>> {
    let own = MAPS.with_borrow(|m| {
        let packed = m.as_ref()?.get((key.lat, key.lon, key.zoom))?;
        maps::layers(packed)
    });
    let found = own.or_else(|| {
        let card = CARD.lock().ok()?.clone();
        crate::recordings::map_layers(&crate::recordings::cards(card.as_deref(), false), key)
    });
    if found.is_none() {
        film::lack(film::Lack::Map(key));
    }
    found
}

/// R894 (2026-12-19): the video being made, as LegacySync's window
/// shows it: per-mille done (0 = none being made), the screens' replay
/// 0-600 by the bytes read, the encoding 600-1000 by its frames.
pub static PROGRESS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// When the video being made began (ms since 1970), for its time left.
pub static PROGRESS_FROM: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// How far the video being made is ([`rendering`]; 0: not begun).
pub fn progress(permille: u32) {
    use std::sync::atomic::Ordering::Relaxed;
    if permille > 0 && PROGRESS.load(Relaxed) == 0 {
        PROGRESS_FROM.store(now_ms(), Relaxed);
    }
    PROGRESS.store(permille.min(999), Relaxed);
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// The video being made: (per-mille done, seconds left once it can be
/// told), none when none is.
#[must_use]
pub fn rendering() -> Option<(u32, Option<u64>)> {
    use std::sync::atomic::Ordering::Relaxed;
    let p = PROGRESS.load(Relaxed);
    if p == 0 {
        return None;
    }
    let spent = now_ms().saturating_sub(PROGRESS_FROM.load(Relaxed));
    let left =
        (p >= 30 && spent >= 2000).then(|| spent * u64::from(1000 - p) / u64::from(p) / 1000);
    Some((p, left))
}

/// The video made (or given up): its progress gone from the window.
pub fn rendered() {
    PROGRESS.store(0, std::sync::atomic::Ordering::Relaxed);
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
    play_as(file, wall, pics, false, each)
}

/// [`play`]; `white`: the film's window drawn white ([`film`]).
fn play_as(
    file: &[u8],
    wall: Option<&[u8]>,
    pics: &'static Pics<'static>,
    white: bool,
    each: &mut dyn FnMut(u64, Vec<u8>),
) -> Result<u64, String> {
    let bad = |e| format!("the recording: {e:?}");
    // The wallpaper first: the screen starts on it.
    let mut first = Player::new(file).map_err(bad)?;
    let mut recorded = None;
    // The packed wallpaper's pieces (R573), joined, then unpacked.
    let mut packed: Option<Vec<u8>> = None;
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
            Item::Event {
                kind: event::WALLPAPER_PACKED,
                data,
                ..
            } => packed.get_or_insert_with(Vec::new).extend_from_slice(data),
            Item::Frame { .. } => break,
            _ => {}
        }
    }
    if let (None, Some(p)) = (&recorded, packed) {
        let mut planes = vec![0u8; rp_today::WALLPAPER_BYTES];
        rp_today::unpack_wallpaper(&p, &mut planes).map_err(|e| {
            format!(
                "the recording's packed wallpaper ({} bytes) doesn't unpack: {e:?}",
                p.len()
            )
        })?;
        recorded = Some(planes);
    }
    let wall = recorded
        .as_deref()
        .or(wall)
        .ok_or("the recording holds no wallpaper and none was given")?;
    let held = maps::held(file)?;
    MAPS.set(Some(held));
    // The carousel's held faces read ahead (R576): a face's pixels may
    // come after the frames that show it.
    let mut parts = Vec::new();
    let mut ahead = Player::new(file).map_err(bad)?;
    ahead.maker = Some(Box::new(map_from_card));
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
    // R890: a frame may come before a picture it shows is whole (the
    // device records every frame now and sends a big picture a share a
    // frame): each picture's first whole words, read ahead.
    let mut later: BTreeMap<u32, (u16, u16, Vec<u32>)> = BTreeMap::new();
    let mut ahead = Player::new(file).map_err(bad)?;
    ahead.maker = Some(Box::new(map_from_card));
    while let Some(i) = ahead.read().ok().flatten() {
        if let Item::Pic { key } = i
            && !later.contains_key(&key)
            && let Some(d) = ahead.pic(key)
        {
            later.insert(key, (d.w, d.h, d.words.clone()));
        }
    }
    // (kept to the end: R898's account of the pictures a frame missed)
    let (mut early, mut skipped) = (0u32, 0u32);
    let mut missed: BTreeMap<u32, u32> = BTreeMap::new();
    pics.clear();
    let mut screen = Replay::new(wall, pics);
    let mut map: BTreeMap<u32, Pic> = BTreeMap::new();
    // The frame each picture was last drawn in (a full store's way out).
    let last: std::cell::RefCell<BTreeMap<u32, u64>> = std::cell::RefCell::default();
    let mut p = Player::new(file).map_err(bad)?;
    p.maker = Some(Box::new(map_from_card));
    p.white = white.then_some(film::PAGE);
    let mut frame = Frame::new();
    let mut end = 0;
    // Where the next frame goes, if not the screen (its event's kind and
    // bytes).
    let mut target: Option<(u8, Vec<u8>)> = None;
    // A recording cut short by a reset (R573: its file claimed whole as it
    // started) holds what was recorded, then the rest of its run: it plays
    // to its last whole record.
    let mut frames = 0u32;
    // The look's cross-fade (R557, [`event::FADE`]): the screen shown as it
    // began, and once the new look's frame is drawn under it, that frame
    // and its time.
    let mut fade: Option<Fade> = None;
    loop {
        // (the film's pass runs beside the one that is told of)
        if !white {
            progress(1 + (p.at() as u64 * 599 / file.len().max(1) as u64) as u32);
        }
        let item = match p.read() {
            Ok(Some(i)) => i,
            Ok(None) => break,
            Err(e) if frames > 0 => {
                // Said, never silent (the os-0011 video ended at the game
                // with nothing to say why): a recording cut short ends
                // here too, so it is a note, not a failure.
                eprintln!(
                    "legacysync: the recording read to frame {frames}, then {e:?} at byte {} of {}",
                    p.at(),
                    file.len()
                );
                break;
            }
            Err(e) => return Err(bad(e)),
        };
        if matches!(item, Item::Frame { .. }) {
            frames += 1;
        }
        // The fade's steps up to this item (a newer screen ends it below:
        // the image ends it before any newer frame).
        if let Item::Frame { t } | Item::Event { t, .. } | Item::End { t } = item {
            if let Some(f) = fade.as_mut()
                && f.steps(t, each)
            {
                fade = None;
            }
            screen.depth_steps(t, each);
        }
        match item {
            Item::Pic { key } => {
                let d = p.pic(key).ok_or("a picture lost")?;
                // Defined again (after a game a picture whose words
                // changed is, R570's `lent_back`, R557's hash; the os-0012
                // recording ran the store out with both copies kept): the
                // old copy freed first.
                if let Some(old) = map.remove(&key) {
                    pics.free(old);
                }
                let h = match pics.alloc(d.w, d.h) {
                    Some(h) => h,
                    None => make_room(pics, &mut map, &last.borrow(), d.w, d.h)
                        .ok_or_else(|| format!("no room for a {} x {} picture", d.w, d.h))?,
                };
                let words = &d.words;
                pics.write(h, |w| {
                    let n = w.len().min(words.len());
                    w[..n].copy_from_slice(&words[..n]);
                });
                map.insert(key, h);
            }
            Item::Event { kind, data, t } => match kind {
                event::FADE => {
                    fade = Some(Fade {
                        old: screen.shown(),
                        under: None,
                    });
                }
                event::KEPT_NEXT | event::PAGE_BAND => target = Some((kind, data.to_vec())),
                event::FACE_HELD => {
                    if let Some(d) = data.get(..3) {
                        let id = u16::from_le_bytes([d[1], d[2]]);
                        screen.ring.held(usize::from(d[0]), held.get(&id));
                    }
                }
                _ => {
                    if screen.told(kind, data) == Some(true) {
                        fade = None;
                        each(t, screen.shown());
                        end = t;
                    }
                }
            },
            Item::Frame { t } => {
                // Its pictures not defined yet, taken from further on: every
                // one of them (R1100, 2026-12-24: `frame` stops at the first
                // it lacks, so a page that opened with two late pictures
                // lost the second, and its layer kept the hole for as long
                // as the page stood).
                let missing = std::cell::RefCell::new(Vec::new());
                let _ = p.frame_without(&mut frame, &|k| {
                    let h = map.get(&k).copied();
                    if h.is_none() {
                        missing.borrow_mut().push(k);
                    }
                    h
                });
                for k in missing.into_inner() {
                    let Some((w, h, words)) = later.get(&k) else {
                        continue;
                    };
                    let Some(at) = pics
                        .alloc(*w, *h)
                        .or_else(|| make_room(pics, &mut map, &last.borrow(), *w, *h))
                    else {
                        continue;
                    };
                    pics.write(at, |px| {
                        let n = px.len().min(words.len());
                        px[..n].copy_from_slice(&words[..n]);
                    });
                    map.insert(k, at);
                    early += 1;
                }
                match p.frame(&mut frame, &|k| {
                    last.borrow_mut().insert(k, frames as u64);
                    held_pic(&map, k)
                }) {
                    Ok(()) => {}
                    // The run's old bytes past a cut-short recording.
                    Err(e) if frames > 1 => {
                        // Which picture it asked for and the recording
                        // never defined, if that was it (else a font, an
                        // image or the body itself).
                        let missing = std::cell::Cell::new(None);
                        let _ = p.frame(&mut frame, &|k| {
                            let h = map.get(&k).copied();
                            if h.is_none() {
                                missing.set(Some(k));
                            }
                            h
                        });
                        // R890: a picture never defined (freed before it
                        // was whole) loses that frame alone; it ended the
                        // whole video before (2026-12-18) R898: drawn
                        // without it (its area shows what lies under it),
                        // not left out: a frame left out lost everything
                        // else it showed (the Notes, the map page, the
                        // album row, 2026-12-19)
                        if let Some(k) = missing.get() {
                            *missed.entry(k).or_insert(0) += 1;
                            skipped += 1;
                            if skipped <= 3 {
                                eprintln!(
                                    "legacysync: frame {frames} names picture {k:#x}, never defined: drawn without it"
                                );
                            }
                            if p.frame_without(&mut frame, &|k| map.get(&k).copied())
                                .is_err()
                            {
                                continue;
                            }
                        } else {
                            eprintln!(
                                "legacysync: frame {frames} unreadable ({e:?}) at byte {} of {} (every picture it named defined): played to the one before",
                                p.at(),
                                file.len(),
                            );
                            break;
                        }
                    }
                    Err(e) => return Err(bad(e)),
                }
                match target.take() {
                    Some((event::KEPT_NEXT, _)) => screen.compose_kept(&frame),
                    Some((_, d)) => screen.page_band(&d, &frame),
                    None => {
                        let new = screen.draw(&mut frame, t);
                        match fade.as_mut() {
                            // The new look's frame, under the old screen:
                            // nothing on the glass changes yet.
                            Some(f) if f.under.is_none() => {
                                each(t, f.old.clone());
                                f.under = Some((t, new));
                            }
                            _ => {
                                fade = None;
                                each(t, new);
                            }
                        }
                    }
                }
                end = t;
            }
            Item::End { t } => end = t,
            Item::Header { .. } => {}
        }
    }
    if early > 0 || skipped > 0 {
        eprintln!(
            "legacysync: {early} pictures taken from further on for frames recorded before them, {skipped} frames drawn without a picture never defined (R890, R898)"
        );
    }
    // R898: why each missing picture never came: never begun (the device
    // couldn't read it), or begun and cut short (its share of the frames
    // ran out before it was freed)
    if !missed.is_empty() {
        let mut never = 0;
        for (k, n) in &missed {
            let why = match ahead.pic(*k) {
                Some(d) if d.words.len() < d.want => {
                    format!("begun, {} of {} words", d.words.len(), d.want)
                }
                Some(d) => format!("whole only later ({} x {})", d.w, d.h),
                None => {
                    never += 1;
                    "never begun".to_string()
                }
            };
            eprintln!("legacysync: picture {k:#x}: {n} frames left out; {why}");
        }
        eprintln!(
            "legacysync: {} pictures missing, {never} of them never begun (R898)",
            missed.len()
        );
    }
    Ok(end)
}

/// A recording made a Motion-JPEG `.avi` at `fps` frames a second (each
/// video frame the screen shown at its time), JPEG quality `quality`. A
/// game's span (R570) holds the last screen before it: [`video_with_games`]
/// puts the game in.
pub fn video(
    file: &[u8],
    wall: Option<&[u8]>,
    pics: &'static Pics<'static>,
    fps: u32,
    quality: u8,
) -> Result<Vec<u8>, String> {
    video_with_games(file, wall, pics, fps, quality, &mut |_| None)
}

/// The games a recording went through (R570): each [`event::GAME`]'s time
/// (ms since the start) and its demo's name (the engine's `.dem` on the
/// card, `rp-xash/game/valve/<name>.dem`, with `<name>-1.dem` and on after
/// a level change).
pub fn games(file: &[u8]) -> Result<Vec<(u64, String)>, String> {
    let mut p = Player::new(file).map_err(|e| format!("the recording: {e:?}"))?;
    let mut out = Vec::new();
    while let Ok(Some(i)) = p.read() {
        if let Item::Event {
            kind: event::GAME,
            data,
            t,
        } = i
        {
            out.push((t, String::from_utf8_lossy(data).into_owned()));
        }
    }
    Ok(out)
}

/// The sounds the OS played (R620, [`event::SOUND`]): each one's time (ms
/// since the start), its tone and its amplitude as played.
pub fn sounds(file: &[u8]) -> Result<Vec<(u64, u8, u16)>, String> {
    let mut p = Player::new(file).map_err(|e| format!("the recording: {e:?}"))?;
    let mut out = Vec::new();
    while let Ok(Some(i)) = p.read() {
        if let Item::Event {
            kind: event::SOUND,
            data: &[tone, lo, hi],
            t,
        } = i
        {
            out.push((t, tone, u16::from_le_bytes([lo, hi])));
        }
    }
    Ok(out)
}

/// A chime as the device made it (`rp_audio::chime::Chime`, the tone its
/// index in `TONES`; 6 the volume's tick, R904): stereo frames at `rate`.
fn chime(tone: u8, amplitude: u16, rate: u32) -> Vec<i16> {
    let notes: &[rp_audio::chime::Note] = if tone == 6 {
        &rp_audio::chime::TICK
    } else {
        &rp_audio::chime::TONES[usize::from(tone).min(5)]
    };
    rp_audio::chime::Sound::new(notes, rate, amplitude.min(16_383))
        .flat_map(|f| [(f >> 16) as u16 as i16, f as u16 as i16])
        .collect()
}

/// The video's sound (R620): each game's under its span (from its first
/// frame's time), each OS chime at its time (moved as the OS's screens
/// are, after a game), silence elsewhere: stereo at `rate`, `frames`
/// video frames' worth at `fps`.
#[allow(clippy::too_many_arguments)] // the track's parts, each its own kind
fn track(
    line: &[(u64, Pick)],
    times: &[u64],
    games: &[Option<&crate::game::Sound>],
    chimes: &[(u64, u8, u16)],
    songs: &[(u64, Vec<i16>)],
    rate: u32,
    frames: u64,
    fps: u32,
) -> Vec<i16> {
    let r = u64::from(rate);
    let len = (frames * r / u64::from(fps)) as usize;
    let mut out = vec![0i16; 2 * len];
    let mut put = |from_ms: u64, s: &[i16]| {
        let at = 2 * (from_ms * r / 1000) as usize;
        for (o, v) in out.iter_mut().skip(at).zip(s) {
            *o = o.saturating_add(*v);
        }
    };
    for (g, snd) in games.iter().enumerate() {
        if let Some(snd) = snd
            && let Some(&(from, _)) = line.iter().find(|e| e.1 == Pick::Game(g, 0))
        {
            put(from, &stereo_at(snd, rate));
        }
    }
    for &(t, tone, amp) in chimes {
        // the OS screen shown at t: its place in the video, t's offset
        // from it kept
        let k = times.partition_point(|&x| x <= t).checked_sub(1);
        let at = k
            .and_then(|k| {
                line.iter()
                    .find(|e| e.1 == Pick::Os(k))
                    .map(|e| e.0 + (t - times[k]))
            })
            .unwrap_or(t);
        put(at, &chime(tone, amp, rate));
    }
    // R898: each song's span from where its first screen went
    for (t, pcm) in songs {
        let k = times.partition_point(|&x| x <= *t).checked_sub(1);
        let at = k
            .and_then(|k| {
                line.iter()
                    .find(|e| e.1 == Pick::Os(k))
                    .map(|e| e.0 + (t - times[k]))
            })
            .unwrap_or(*t);
        put(at, pcm);
    }
    out
}

/// A game's span in the video (R570 (b)): its demo played frame by frame,
/// `frames` of them at the video's rate, `frame(k)` the k-th as the screen
/// showed it (RGB, [`W`] x [`H`]); read one at a time, never all held.
pub struct GameSpan<'a> {
    /// How many.
    pub frames: usize,
    /// The k-th.
    pub frame: Box<dyn FnMut(usize) -> Result<Vec<u8>, String> + 'a>,
    /// The game's sound under its frames (R620), if it was played with it.
    pub sound: Option<crate::game::Sound>,
    /// Its frames are as the X51v's own clock had them (an old program's
    /// tape), a black start too: none of it is left out (R1486: 27 of Pocket
    /// Cube's 73 s were).
    pub timed: bool,
}

/// Whether a game's frame (RGB, 3 bytes a pixel) shows the game: a
/// fifth of it or more lit, where loading is black with a few lines of
/// console text (R898).
fn lit(rgb: &[u8]) -> bool {
    let px = rgb.len() / 3;
    let on = rgb
        .as_chunks::<3>()
        .0
        .iter()
        .step_by(7)
        .filter(|p| u16::from(p[0]) + u16::from(p[1]) + u16::from(p[2]) > 90)
        .count();
    on * 7 * 5 >= px
}

/// `span` from its first [`lit`] frame (at most 30 s looked through; none
/// lit: it as it was), its sound cut to match.
fn from_first_lit(mut span: GameSpan<'_>, fps: u32) -> GameSpan<'_> {
    let most = span.frames.min(30 * fps as usize);
    let mut lead = 0;
    while lead < most && !(span.frame)(lead).is_ok_and(|f| lit(&f)) {
        lead += 1;
    }
    if lead == 0 || lead == most {
        return span;
    }
    eprintln!(
        "legacysync: the game's first {:.1} s (loading, black) left out",
        lead as f32 / fps as f32
    );
    let mut frame = span.frame;
    let sound = span.sound.map(|mut s| {
        let cut = (lead as u64 * u64::from(s.rate) / u64::from(fps)) as usize
            * usize::from(s.channels.max(1));
        s.samples.drain(..cut.min(s.samples.len()));
        s
    });
    GameSpan {
        frames: span.frames - lead,
        frame: Box::new(move |k| frame(k + lead)),
        sound,
        timed: span.timed,
    }
}

/// A game's sound as the video's: stereo at `rate` (a mono one doubled,
/// another rate stepped through linearly).
fn stereo_at(s: &crate::game::Sound, rate: u32) -> Vec<i16> {
    let ch = usize::from(s.channels.max(1));
    let n = s.samples.len() / ch;
    let at = |i: usize, c: usize| s.samples[i * ch + c.min(ch - 1)];
    if s.rate == rate {
        return (0..n).flat_map(|i| [at(i, 0), at(i, 1)]).collect();
    }
    let out_n = (n as u64 * u64::from(rate) / u64::from(s.rate.max(1))) as usize;
    (0..out_n)
        .flat_map(|j| {
            let x = j as u64 * u64::from(s.rate);
            let (i, f) = ((x / u64::from(rate)) as usize, (x % u64::from(rate)) as i64);
            let lerp = |c: usize| {
                let a = i64::from(at(i.min(n - 1), c));
                let b = i64::from(at((i + 1).min(n - 1), c));
                (a + (b - a) * f / i64::from(rate)) as i16
            };
            [lerp(0), lerp(1)]
        })
        .collect()
}

/// What a video frame shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Pick {
    /// The OS's screen, the replay's k-th.
    Os(usize),
    /// Game g's k-th frame.
    Game(usize, usize),
}

/// The video's timeline: the OS's screens at their times until a game, the
/// game's frames one a video frame from there, then the OS again from its
/// first screen after the game, moved to follow the game's last frame (the
/// recording's gap, Game Mode's hand-over and the load, is not in the
/// video: the game's own frames stand for it). A game without frames
/// (`spans[g]` 0) keeps the gap, the last screen before it held, as before.
/// Each entry: its time in the video (ms) and what it shows; the video's end.
fn timeline(
    shots: &[u64],
    end: u64,
    games: &[u64],
    spans: &[usize],
    fps: u32,
) -> (Vec<(u64, Pick)>, u64) {
    let mut out = Vec::with_capacity(shots.len());
    let mut shift: i64 = 0;
    let mut g = 0;
    let at = |t: u64, shift: i64| u64::try_from(t as i64 + shift).unwrap_or(0);
    let each = |n: usize| n as u64 * 1000 / u64::from(fps);
    for (k, &t) in shots.iter().enumerate() {
        while g < games.len() && t > games[g] {
            let n = spans.get(g).copied().unwrap_or(0);
            if n > 0 {
                let from = at(games[g], shift);
                for f in 0..n {
                    out.push((from + each(f), Pick::Game(g, f)));
                }
                shift = (from + each(n)) as i64 - t as i64;
            }
            g += 1;
        }
        out.push((at(t, shift), Pick::Os(k)));
    }
    let mut end = at(end, shift);
    // A game the recording ended in (it never came back): its frames, then
    // the end.
    while g < games.len() {
        let n = spans.get(g).copied().unwrap_or(0);
        let from = at(games[g], shift);
        for f in 0..n {
            out.push((from + each(f), Pick::Game(g, f)));
        }
        end = end.max(from + each(n));
        g += 1;
    }
    (out, end)
}

/// What a video is made as (R557 (2)).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// Motion-JPEG `.avi` at this JPEG quality: no encoder needed.
    Avi(u8),
    /// H.264 and AAC `.mp4` ([`video::Video`]): under a tenth of the
    /// `.avi`.
    Mp4(video::Kind),
}

impl Format {
    /// By the file's name: `.mp4` the `.mp4` (every frame kept to the bit
    /// at `quality` 100), else the `.avi` at `quality`.
    #[must_use]
    pub fn for_path(path: &std::path::Path, quality: u8) -> Self {
        if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("mp4"))
        {
            Format::Mp4(if quality >= 100 {
                video::Kind::Exact
            } else {
                video::Kind::First
            })
        } else {
            Format::Avi(quality)
        }
    }
}

/// The writer a [`Format`] makes.
enum Out {
    Avi(avi::Avi, u8),
    Mp4(video::Video),
}

impl Out {
    fn new(format: Format, fps: u32) -> Result<Self, String> {
        match format {
            Format::Avi(q) => Ok(Out::Avi(avi::Avi::new(W as u32, H as u32, fps), q)),
            Format::Mp4(kind) => Ok(Out::Mp4(video::Video::new(W as u32, H as u32, fps, kind)?)),
        }
    }

    fn with_sound(&mut self, rate: u32, channels: u16) -> Result<(), String> {
        match self {
            Out::Avi(a, _) => {
                a.with_sound(rate, channels);
                Ok(())
            }
            Out::Mp4(m) => m.with_sound(rate, channels),
        }
    }

    fn frame(&mut self, rgb: &[u8]) -> Result<(), String> {
        match self {
            Out::Avi(a, q) => {
                a.frame(&jpeg::encode(rgb, W, H, *q));
                Ok(())
            }
            Out::Mp4(m) => m.frame(rgb),
        }
    }

    fn repeat(&mut self) -> Result<(), String> {
        match self {
            Out::Avi(a, _) => {
                a.repeat();
                Ok(())
            }
            Out::Mp4(m) => m.repeat(),
        }
    }

    fn sound(&mut self, s: &[i16]) {
        match self {
            Out::Avi(a, _) => a.sound(s),
            Out::Mp4(m) => m.sound(s),
        }
    }

    fn finish(self) -> Result<Vec<u8>, String> {
        match self {
            Out::Avi(a, _) => Ok(a.finish()),
            Out::Mp4(m) => m.finish(),
        }
    }
}

/// [`video`] with each game's span played (R570 (b)): `game(name)` the
/// span of the demo the recording names, `None` if it has none (that span
/// then holds the last screen before it, and is said).
pub fn video_with_games<'a>(
    file: &[u8],
    wall: Option<&[u8]>,
    pics: &'static Pics<'static>,
    fps: u32,
    quality: u8,
    game: &mut dyn FnMut(&str) -> Option<GameSpan<'a>>,
) -> Result<Vec<u8>, String> {
    video_as(file, wall, pics, fps, Format::Avi(quality), game, &no_songs)
}

/// [`video_with_games`] made as `format`.
///
/// # Errors
/// The recording can't be read, a game's frame is wrong, or the `.mp4`'s
/// encoder failed.
pub fn video_as<'a>(
    file: &[u8],
    wall: Option<&[u8]>,
    pics: &'static Pics<'static>,
    fps: u32,
    format: Format,
    game: &mut dyn FnMut(&str) -> Option<GameSpan<'a>>,
    songs: Songs<'_>,
) -> Result<Vec<u8>, String> {
    let screens = screens(file, wall, pics)?;
    video_from(screens, file, fps, format, game, songs)
}

/// A song's file by its path on the X51v's card (R898): the card's own
/// folder, else the same file in this PC's Music; `None`: not found (the
/// video goes without that song).
pub type Songs<'a> = &'a dyn Fn(&[u8]) -> Option<Vec<u8>>;

/// One change of the music ([`music`]): its time (ms), playing (1) /
/// paused (2) / stopped (0), its place in the song (ms), the song's path.
pub type MusicChange = (u64, u8, u32, Vec<u8>);

/// No songs ([`Songs`]): a video without its music.
pub fn no_songs(_: &[u8]) -> Option<Vec<u8>> {
    None
}

/// The music's changes in a recording ([`event::MUSIC`]): each one's time
/// (ms), playing (1) / paused (2) / stopped (0), its place in the song
/// (ms), and the song's path on the card (empty: a stream; [`STREAM`]:
/// LegacySync's own).
pub fn music(file: &[u8]) -> Result<Vec<MusicChange>, String> {
    let mut p = Player::new(file).map_err(|e| format!("the recording: {e:?}"))?;
    let mut out = Vec::new();
    while let Ok(Some(i)) = p.read() {
        if let Item::Event {
            kind: event::MUSIC,
            data,
            t,
        } = i
            && data.len() >= 6
        {
            let at = u32::from_le_bytes([data[2], data[3], data[4], data[5]]);
            // (LegacySync's own link, whose sound this PC kept)
            let path = if data[1] == 2 {
                STREAM.as_bytes().to_vec()
            } else {
                data[6..].to_vec()
            };
            out.push((t, data[0], at, path));
        }
    }
    Ok(out)
}

/// The stations' own sound in a recording ([`event::RADIO`]).
pub fn stations(file: &[u8]) -> Result<Vec<StationSound>, String> {
    let mut p = Player::new(file).map_err(|e| format!("the recording: {e:?}"))?;
    let mut out: Vec<StationSound> = Vec::new();
    while let Ok(Some(i)) = p.read() {
        if let Item::Event {
            kind: event::RADIO,
            data,
            t,
        } = i
            && data.len() > 5
        {
            if data[0] == 1 || out.is_empty() {
                out.push(StationSound {
                    t,
                    from_ms: u32::from_le_bytes([data[1], data[2], data[3], data[4]]),
                    bytes: Vec::new(),
                });
            }
            if let Some(s) = out.last_mut() {
                s.bytes.extend_from_slice(&data[5..]);
            }
        }
    }
    Ok(out)
}

/// One station's sound as the X51v recorded it: when its first bytes came
/// (ms), the place in the station's playing they are heard at (ms), and
/// its bytes as the station sent them.
pub struct StationSound {
    /// When its first bytes came, ms.
    pub t: u64,
    /// The place in its playing they are heard at, ms.
    pub from_ms: u32,
    /// Its bytes.
    pub bytes: Vec<u8>,
}

impl StationSound {
    /// `ms` of it from place `at` in its playing, stereo at `rate`: silent
    /// before the first byte recorded is heard.
    fn pcm(&self, at: u32, ms: u64, rate: u32) -> Option<Vec<i16>> {
        let quiet = u64::from(self.from_ms.saturating_sub(at)).min(ms);
        let mut out = vec![0i16; (quiet * u64::from(rate) / 1000) as usize * 2];
        let from = at.saturating_sub(self.from_ms);
        out.extend(song_pcm(&self.bytes, from, ms - quiet, rate)?);
        Some(out)
    }
}

/// `file` (a song, any kind the X51v plays) from `from_ms` for `ms`,
/// through the X51v's own player, as stereo at `rate`: what the X51v
/// played.
pub(crate) fn song_pcm(file: &[u8], from_ms: u32, ms: u64, rate: u32) -> Option<Vec<i16>> {
    let file = file.to_vec();
    // the player is large: on a thread with room for it
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let mut p = Box::new(rp_player::music::Player::new());
            p.open(file.len() as u64);
            let mut out: Vec<i16> = Vec::new();
            let mut buf = vec![0i16; 2 * 2048];
            let want = |r: u32| (u64::from(from_ms) + ms) * u64::from(r.max(1)) / 1000;
            let mut idle = 0;
            while !p.ended() && idle < 10_000 {
                if let Some((at, room)) = p.wants() {
                    let at = (at as usize).min(file.len());
                    let n = room.len().min(file.len() - at);
                    room[..n].copy_from_slice(&file[at..at + n]);
                    p.got(n);
                }
                let n = p.take(&mut buf);
                idle = if n == 0 { idle + 1 } else { 0 };
                out.extend_from_slice(&buf[..n * 2]);
                if out.len() as u64 / 2 >= want(p.rate()) {
                    break;
                }
            }
            let r = p.rate().max(1);
            let a = (u64::from(from_ms) * u64::from(r) / 1000) as usize * 2;
            let b = (want(r) as usize * 2).min(out.len());
            let samples = out.get(a.min(b)..b)?.to_vec();
            let s = crate::game::Sound {
                rate: r,
                channels: 2,
                samples,
            };
            // the speaker's level against a game's: under it
            Some(
                stereo_at(&s, rate)
                    .into_iter()
                    .map(|v| (i32::from(v) * 7 / 10) as i16)
                    .collect(),
            )
        })
        .ok()?
        .join()
        .ok()
        .flatten()
}

/// The music's sound (R898): each span the X51v played a song, from its
/// place, for as long as it played; `(start ms, stereo at rate)`.
/// R898: a stream's span asks the songs for `STREAM`, its time in the
/// recording, its place in its playing and its length (`<ms>:<ms>:<ms>`): the sound LegacySync kept as it sent it.
pub const STREAM: &str = "\u{0}stream:";

/// The video a recording had before, while it is made again
/// ([`use_old`]): the sound of a span whose song or stream is gone.
static OLD: std::sync::Mutex<Option<std::path::PathBuf>> = std::sync::Mutex::new(None);

/// The video the recording being made has already, its times the
/// recording's own (none with a game played in, whose span is as long as
/// its frames).
pub fn use_old(video: Option<std::path::PathBuf>) {
    if let Ok(mut o) = OLD.lock() {
        *o = video;
    }
}

/// `ms` of the old video's sound from `t`, stereo at `rate`; `None`: no
/// old video, or it is silent there too.
fn old_sound(t: u64, ms: u64, rate: u32) -> Option<Vec<i16>> {
    #[cfg(windows)]
    {
        let old = OLD.lock().ok()?.clone()?;
        let (r, samples) = crop::sound_of(&old, t, ms).ok()??;
        if samples.iter().all(|v| v.unsigned_abs() < 64) {
            return None;
        }
        eprintln!(
            "legacysync: the sound at {} s: from the video before",
            t / 1000
        );
        let s = crate::game::Sound {
            rate: r,
            channels: 2,
            samples,
        };
        Some(stereo_at(&s, rate))
    }
    #[cfg(not(windows))]
    {
        let _ = (t, ms, rate, &OLD);
        None
    }
}

fn music_spans(
    changes: &[MusicChange],
    stations: &[StationSound],
    end: u64,
    songs: Songs<'_>,
    rate: u32,
) -> Vec<(u64, Vec<i16>)> {
    let mut out = Vec::new();
    let mut files: BTreeMap<Vec<u8>, Option<Vec<u8>>> = BTreeMap::new();
    for (k, (t, state, at, path)) in changes.iter().enumerate() {
        if *state != 1 {
            continue;
        }
        let until = changes.get(k + 1).map_or(end, |c| c.0);
        let long = until.saturating_sub(*t);
        let hub = path == STREAM.as_bytes();
        if path.is_empty() || hub {
            // a station the X51v played itself: its sound is in the
            // recording (its first bytes come a moment after it is asked
            // for: the last one begun before this span ends)
            if let Some(s) = stations.iter().rev().find(|s| !hub && s.t < until) {
                match s.pcm(*at, until.saturating_sub(*t), rate) {
                    Some(pcm) => out.push((*t, pcm)),
                    None => eprintln!(
                        "legacysync: the station at {} s: its sound in the recording ({} KB) couldn't be read",
                        t / 1000,
                        s.bytes.len() / 1024
                    ),
                }
                continue;
            }
            // R898: a stream (LegacySync's Spotify): its sound kept on this
            // PC as it was sent, asked by the recording's time
            let key = format!("{STREAM}{t}:{at}:{long}");
            // (said, never silent: R911, a video without Spotify's sound
            // and no word why)
            match songs(key.as_bytes()) {
                Some(file) => match song_pcm(&file, 0, until.saturating_sub(*t), rate) {
                    Some(pcm) => {
                        eprintln!(
                            "legacysync: the stream at {} s, {} s of it: its sound from what this PC kept",
                            t / 1000,
                            until.saturating_sub(*t) / 1000
                        );
                        out.push((*t, pcm));
                    }
                    None => eprintln!(
                        "legacysync: the stream at {} s: the sound kept ({} KB) couldn't be read",
                        t / 1000,
                        file.len() / 1024
                    ),
                },
                None if let Some(pcm) = old_sound(*t, long, rate) => out.push((*t, pcm)),
                None => eprintln!(
                    "legacysync: the stream at {} s ({} s of it) wasn't kept on this PC: the video goes without its sound",
                    t / 1000,
                    until.saturating_sub(*t) / 1000
                ),
            }
            continue;
        }
        let file = files.entry(path.clone()).or_insert_with(|| songs(path));
        let Some(file) = file else {
            if let Some(pcm) = old_sound(*t, long, rate) {
                out.push((*t, pcm));
                continue;
            }
            eprintln!(
                "legacysync: the song {} isn't on the card or in this PC's Music: the video goes without it",
                String::from_utf8_lossy(path)
            );
            continue;
        };
        if let Some(pcm) = song_pcm(file, *at, until.saturating_sub(*t), rate) {
            out.push((*t, pcm));
        }
    }
    out
}

/// A recording's screens replayed (the OS's, each with its time), and its
/// end (ms): [`video_from`]'s first half, on its own so it can run beside
/// the games' play (2026-12-19: the two one after the other, 24.8 s and
/// 38.8 s of a 5-minute recording's 77).
pub struct Screens {
    shots: kept::Kept,
    end: u64,
    /// The film's window through what was drawn over it ([`film::Glass`]);
    /// empty: no film was seen on the page.
    glass: film::Glass,
}

/// [`Screens`] of `file`.
///
/// # Errors
/// The recording can't be read.
pub fn screens(
    file: &[u8],
    wall: Option<&[u8]>,
    pics: &'static Pics<'static>,
) -> Result<Screens, String> {
    let mut shots = kept::Kept::new();
    let t0 = std::time::Instant::now();
    let on_page = film::changes(file)?
        .iter()
        .any(|c| c.state != 0 && !c.full() && c.place[2] > 0);
    let (end, white) = std::thread::scope(|s| {
        // the page again with the film's window white, on a core of its own
        let white = on_page.then(|| s.spawn(|| whites(file, wall)));
        let end = play(file, wall, pics, &mut |t, s| shots.push(t, &s));
        (end, white.map(|w| w.join()))
    });
    let end = end?;
    let glass = match white {
        Some(Ok(Ok(w))) if w.iter().map(|s| s.0).eq(shots.times()) => glass_of(&shots, &w)?,
        Some(_) => {
            return Err("the film's page didn't replay the same twice".into());
        }
        None => Vec::new(),
    };
    eprintln!(
        "legacysync: the recording's {} screens replayed in {:.1} s ({} s of it), kept in {} KB (R1082: {} KB whole)",
        shots.len(),
        t0.elapsed().as_secs_f32(),
        end / 1000,
        shots.bytes() / 1024,
        shots.len() * W * H * 3 / 1024
    );
    Ok(Screens { shots, end, glass })
}

/// Each screen's glass over the film, from the page's two replays.
fn glass_of(shots: &kept::Kept, white: &Windows) -> Result<film::Glass, String> {
    let mut out: film::Glass = Vec::with_capacity(shots.len());
    let mut reel = shots.reel();
    for (i, (_, w)) in white.iter().enumerate() {
        let g = film::through(&film::window(reel.at(i)?), w);
        out.push(match out.last() {
            Some(Some(l)) if **l == g => Some(l.clone()),
            _ => Some(std::sync::Arc::new(g)),
        });
    }
    Ok(out)
}

/// The video of `file` from its replayed `screens`, its games played in.
///
/// # Errors
/// A game's frame is wrong, or the encoder failed.
pub fn video_from<'a>(
    screens: Screens,
    file: &[u8],
    fps: u32,
    format: Format,
    game: &mut dyn FnMut(&str) -> Option<GameSpan<'a>>,
    songs: Songs<'_>,
) -> Result<Vec<u8>, String> {
    let Screens { shots, end, glass } = screens;
    let told = film::changes(file)?;
    let card = CARD.lock().ok().and_then(|c| c.clone());
    let mut films = film::Films::new(
        told,
        &|c| crate::recordings::film_file(&crate::recordings::cards(card.as_deref(), c.cf()), c),
        fps,
    );
    let pointer = cursor::moves(file)?;
    let rec_end = end;
    // R898: the recording's first screens black (it starts once a frame's
    // pictures are whole): the first screen shown in their place, so the
    // video, and Windows' thumbnail of it, opens on the X51v's screen
    let dark = |rgb: &[u8]| rgb.iter().step_by(97).all(|&b| b < 24);
    let mut look = shots.reel();
    let mut lead = 0;
    while lead < shots.len() && dark(look.at(lead)?) {
        lead += 1;
    }
    drop(look);
    // (none lit: as they were)
    let lead = if lead == shots.len() { 0 } else { lead };
    let mut reel = shots.reel();
    let t1 = std::time::Instant::now();
    let named = games(file)?;
    let mut spans: Vec<Option<GameSpan<'a>>> = named
        .iter()
        .map(|(t, name)| {
            let span = game(name);
            if span.is_none() {
                eprintln!(
                    "legacysync: the game at {t} ms ({name}.dem) has no frames: its span holds the screen before it"
                );
            }
            span
        })
        .collect();
    // R898: a game's span from its first lit frame: the PC build's
    // loading (black, its console's text; about 10 s in 155919's video)
    // left out, the X51v's own screen kept till the game showed
    for span in spans.iter_mut() {
        if let Some(s) = span.take_if(|s| !s.timed) {
            *span = Some(from_first_lit(s, fps));
        }
    }
    let counts: Vec<usize> = spans
        .iter()
        .map(|s| s.as_ref().map_or(0, |s| s.frames))
        .collect();
    let times = shots.times();
    let starts: Vec<u64> = named.iter().map(|g| g.0).collect();
    let (line, end) = timeline(&times, end, &starts, &counts, fps);
    let mut avi = Out::new(format, fps)?;
    let frames = (end * u64::from(fps)).div_ceil(1000).max(1);
    // The sound (R620): a track when a game played with sound or the OS
    // played a chime; the first game's rate, else the device's link rate.
    let chimes = sounds(file)?;
    let game_sounds: Vec<Option<&crate::game::Sound>> = spans
        .iter()
        .map(|s| s.as_ref().and_then(|s| s.sound.as_ref()))
        .collect();
    let rate = game_sounds.iter().flatten().map(|s| s.rate).next();
    let changes = music(file)?;
    let rate = rate.or((!chimes.is_empty() || !changes.is_empty() || films.any())
        .then(|| rp_audio::LINK_RATE.hz()));
    let radio = stations(file)?;
    let sound = rate.map(|r| {
        let mut songs = music_spans(&changes, &radio, end, songs, r);
        songs.extend(films.sounds(rec_end, r));
        (
            r,
            track(&line, &times, &game_sounds, &chimes, &songs, r, frames, fps),
        )
    });
    if let Some((r, _)) = &sound {
        avi.with_sound(*r, 2)?;
    }
    // video frame n's sound: sample frames n * rate / fps on
    let sound_of = |n: u64, _: Pick| -> &[i16] {
        let Some((r, s)) = &sound else {
            return &[];
        };
        let r = u64::from(*r);
        let (a, b) = (n * r / u64::from(fps), (n + 1) * r / u64::from(fps));
        s.get(2 * a as usize..2 * b as usize).unwrap_or(&[])
    };
    let mut k = 0;
    let mut last: Option<Pick> = None;
    let mut pointed = None;
    let mut shown_px: Option<Vec<u8>> = None;
    for n in 0..frames {
        progress(600 + (n * 400 / frames.max(1)) as u32);
        let t = n * 1000 / u64::from(fps);
        while k + 1 < line.len() && line[k + 1].0 <= t {
            k += 1;
        }
        let Some(&(from, shown)) = line.get(k) else {
            break;
        };
        // the recording's own time, whether a film is on the glass then,
        // and where the mouse's pointer is over it all
        let now = match shown {
            Pick::Os(i) => Some((i, times[i] + t.saturating_sub(from))),
            Pick::Game(..) => None,
        };
        let film = now.filter(|&(_, t)| films.shown(t));
        let points = now.and_then(|(_, t)| cursor::at(&pointer, t));
        if film.is_some() || points != pointed {
            last = None;
        }
        pointed = points;
        // A screen held: the frame before held (AVI's empty frame).
        if last == Some(shown) {
            avi.repeat()?;
            avi.sound(sound_of(n, shown));
            continue;
        }
        let mut rgb = match shown {
            Pick::Os(i) => match film {
                Some((_, t)) => {
                    let mut px = reel.at(i.max(lead))?.to_vec();
                    let glass = glass.get(i).and_then(Option::as_ref);
                    films.put(t, &mut px, glass.map(|g| &g[..]));
                    std::borrow::Cow::Owned(px)
                }
                None => std::borrow::Cow::Borrowed(reel.at(i.max(lead))?),
            },
            Pick::Game(g, f) => {
                let span = spans[g].as_mut().ok_or("a game's span lost")?;
                let rgb = (span.frame)(f)?;
                if rgb.len() != W * H * 3 {
                    return Err(format!(
                        "the game's frame {f} is {} bytes, not a {W} x {H} screen",
                        rgb.len()
                    ));
                }
                std::borrow::Cow::Owned(rgb)
            }
        };
        if let Some(p) = points {
            cursor::draw(rgb.to_mut(), p);
        }
        // (a film moves under a screen that stands)
        last = film.is_none().then_some(shown);
        // Another screen with the same pixels (os-0012: 115 of its 637
        // pictures the one before again): held too.
        if shown_px.as_deref() == Some(&rgb[..]) {
            avi.repeat()?;
            avi.sound(sound_of(n, shown));
            continue;
        }
        avi.frame(&rgb)?;
        avi.sound(sound_of(n, shown));
        shown_px = Some(rgb.into_owned());
    }
    let t2 = std::time::Instant::now();
    let out = avi.finish();
    eprintln!(
        "legacysync: {frames} video frames encoded in {:.1} s, finished in {:.1} s",
        t2.duration_since(t1).as_secs_f32(),
        t2.elapsed().as_secs_f32()
    );
    out
}

#[cfg(test)]
mod tests {
    use rp_capture::{Recorder, Sink, Space, event};

    use super::*;

    /// R897: the 2700G's memory goes with its replay.
    #[test]
    fn a_replays_memory_goes_with_it() {
        let r = Replay::new(&vec![0; rp_today::WALLPAPER_BYTES], new_pics());
        let mem = r.mem.clone();
        assert_eq!(mem.borrow().len(), 16 << 20);
        drop(r);
        assert_eq!(mem.borrow().capacity(), 0);
    }

    /// R897: a recording that can't be read is said, and the next is still
    /// replayed.
    #[test]
    fn a_bad_recording_never_stops_the_replayer() {
        for _ in 0..2 {
            assert!(super::replayed(vec![1, 2, 3]).is_err());
        }
    }

    /// os-0041's recording ran a class out ("no room for a 88 x 220
    /// picture": no video at all): a full class gives up the picture drawn
    /// longest ago, never one drawn since. 2026-12-24: a station's bytes
    /// in the recording come back as its sound, from its place, the same
    /// samples its file gives; one already playing as the recording began
    /// is silent until its first recorded byte is heard; LegacySync's own
    /// link never takes a station's sound.
    #[test]
    fn a_stations_sound_in_a_recording_is_in_its_video() {
        const SONG: &[u8] = include_bytes!("../../../../lib/mp3/data/bench-128k.mp3");
        let made = |pos: u32, kind: u8| {
            let mut file = File(Vec::new());
            let mut space = rp_capture::Space::new();
            let mut rec =
                rp_capture::Recorder::new(space.room(), b"t", 0, &mut file).expect("room");
            let mut data = vec![1, kind];
            data.extend(0u32.to_le_bytes());
            rec.event(1_000, event::MUSIC, &data, &mut file);
            for (k, part) in SONG.chunks(512).enumerate() {
                let mut d = vec![u8::from(k == 0)];
                d.extend(pos.to_le_bytes());
                d.extend(part);
                rec.event(1_100 + k as u64, event::RADIO, &d, &mut file);
            }
            rec.end(3_000, &mut file);
            music_spans(
                &music(&file.0).unwrap(),
                &stations(&file.0).unwrap(),
                3_000,
                &no_songs,
                44_100,
            )
        };
        let whole = song_pcm(SONG, 0, 2_000, 44_100).expect("the song");
        assert!(whole.iter().any(|&v| v.unsigned_abs() > 500), "a sound");
        let got = made(0, 1);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].0, 1_000, "where it began to play");
        assert!(got[0].1 == whole, "the station's own sound");
        // half a second heard before the recording had its bytes
        let late = made(500, 1);
        let n = 22_050 * 2;
        assert!(late[0].1[..n].iter().all(|&v| v == 0));
        let heard = &late[0].1[n..];
        let both = heard.len().min(whole.len());
        assert!(both > 44_100 && heard[..both] == whole[..both]);
        assert!(made(0, 2).is_empty(), "LegacySync's link: not this sound");
    }

    #[test]
    fn a_full_picture_class_gives_up_the_one_drawn_longest_ago() {
        let classes = &[(64u16, 64u16, 2u8)];
        let block = Box::leak(vec![0u32; Pics::words(classes)].into_boxed_slice());
        let pics = Pics::new(block, classes);
        let mut map = BTreeMap::new();
        map.insert(1, pics.alloc(10, 10).unwrap());
        map.insert(2, pics.alloc(10, 10).unwrap());
        assert!(pics.alloc(10, 10).is_none());
        let last = BTreeMap::from([(1u32, 9u64), (2, 3)]);
        let h = make_room(&pics, &mut map, &last, 10, 10);
        assert!(h.is_some());
        assert!(map.contains_key(&1) && !map.contains_key(&2));
    }

    struct File(Vec<u8>);
    impl Sink for File {
        fn put(&mut self, b: &[u8]) {
            self.0.extend_from_slice(b);
        }
    }

    /// A recording with the wallpaper given by `wall` (its event's kind
    /// and pieces), one empty frame, the end: every screen it replays.
    fn replayed(wall: &[(u8, &[u8])]) -> Vec<Vec<u8>> {
        let mut file = File(Vec::new());
        let mut space = Space::new();
        let mut rec = Recorder::new(space.room(), b"t", 0, &mut file).unwrap();
        for &(kind, piece) in wall {
            rec.event(0, kind, piece, &mut file);
        }
        let words = |_, _: &mut dyn FnMut(&[u32])| true;
        rec.frame(1, &rp_draw::Frame::new(), 0..0, &words, &mut file);
        rec.end(2, &mut file);
        let mut shown = Vec::new();
        play(&file.0, None, new_pics(), &mut |_, s| shown.push(s)).unwrap();
        shown
    }

    /// R1244: the wallpaper follows the contrast dial in a video, and is
    /// the default's again, to the pixel, when the dial comes back.
    #[test]
    fn the_wallpaper_follows_the_contrast_dial_and_comes_back() {
        let wall: Vec<u8> = (0..rp_today::WALLPAPER_BYTES)
            .map(|i| if i < W * H { (i % W / 2) as u8 } else { 128 })
            .collect();
        let mut file = File(Vec::new());
        let mut space = Space::new();
        let mut rec = Recorder::new(space.room(), b"t", 0, &mut file).unwrap();
        rec.event(0, event::WALLPAPER, &wall, &mut file);
        let words = |_, _: &mut dyn FnMut(&[u32])| true;
        let mut f = rp_draw::Frame::new();
        for (t, dial) in [None, Some((9, false)), Some((9, true)), None]
            .into_iter()
            .enumerate()
        {
            f.set_dial(dial);
            f.damage(rp_draw::Rect::new(0, 0, 480, 640));
            rec.frame(t as u64, &f, 0..0, &words, &mut file);
        }
        rec.end(9, &mut file);
        let mut shown = Vec::new();
        play(&file.0, None, new_pics(), &mut |_, s| shown.push(s)).unwrap();
        assert_eq!(shown.len(), 4);
        assert!(shown[0] != shown[1] && shown[1] != shown[2] && shown[2] != shown[0]);
        assert!(shown[3] == shown[0], "the default's picture again");
    }

    /// The replay's store makes every slot its classes list (the store's
    /// slot cap would drop the rest without a word: os-0012's recording
    /// ran out with slots listed and never made).
    #[test]
    fn the_replay_store_makes_every_slot_it_lists() {
        let listed: usize = PIC_CLASSES.iter().map(|c| usize::from(c.2)).sum();
        assert_eq!(new_pics().slots(), listed);
        assert!(PIC_CLASSES[1].2 >= 58, "os-0012's 58 pictures up to 128 px");
    }

    /// R570 (b): a game's frames go in at its mark, one a video frame, and
    /// the OS's screens after it follow its last frame (the recording's
    /// gap, the hand-over and the load, left out); a game without frames
    /// keeps the gap, the screen before it held.
    #[test]
    fn a_game_s_frames_go_in_at_its_mark_and_the_os_follows_them() {
        // Screens at 0, 100, 200; the game at 250 ms; the OS back at 9000.
        let shots = [0, 100, 200, 9000, 9100];
        let (line, end) = timeline(&shots, 9200, &[250], &[3], 30);
        assert_eq!(
            line,
            vec![
                (0, Pick::Os(0)),
                (100, Pick::Os(1)),
                (200, Pick::Os(2)),
                (250, Pick::Game(0, 0)),
                (283, Pick::Game(0, 1)),
                (316, Pick::Game(0, 2)),
                (350, Pick::Os(3)),
                (450, Pick::Os(4)),
            ]
        );
        assert_eq!(end, 550);
        // No frames: as before, every time where it was.
        let (line, end) = timeline(&shots, 9200, &[250], &[0], 30);
        let os: Vec<(u64, Pick)> = shots
            .iter()
            .enumerate()
            .map(|(k, &t)| (t, Pick::Os(k)))
            .collect();
        assert_eq!((line, end), (os, 9200));
        // A game the recording ended in: its frames, the end after them.
        let (line, end) = timeline(&[0, 100], 300, &[200], &[30], 30);
        assert_eq!(line.len(), 32);
        assert_eq!(line[2], (200, Pick::Game(0, 0)));
        assert_eq!(end, 1200);
        // Two games: the second's mark moved by the first's shift.
        let (line, _) = timeline(&[0, 5000, 6000, 12000], 12100, &[100, 6100], &[30, 15], 30);
        assert_eq!(line[1], (100, Pick::Game(0, 0)));
        assert_eq!(line[31], (1100, Pick::Os(1)));
        assert_eq!(line[32], (2100, Pick::Os(2)));
        assert_eq!(line[33], (2200, Pick::Game(1, 0)));
        assert_eq!(line[48], (2700, Pick::Os(3)));
    }

    /// R620: the video's sound: a game's under its first frame, a chime
    /// after the game where its OS screen went (moved with the screens),
    /// silence between.
    #[test]
    fn the_track_puts_a_game_s_sound_at_its_span_and_a_chime_where_its_screen_went() {
        let shots = [0, 100, 200, 9000, 9100];
        let (line, end) = timeline(&shots, 9200, &[250], &[3], 30);
        let game = crate::game::Sound {
            rate: 8000,
            channels: 1,
            samples: vec![100; 10],
        };
        let frames = end * 30 / 1000;
        let t = track(
            &line,
            &shots,
            &[Some(&game)],
            &[(9050, 0, 8000)],
            &[],
            8000,
            frames,
            30,
        );
        assert_eq!(t.len(), 2 * (frames * 8000 / 30) as usize);
        // the game at 250 ms: sample frame 2000, both channels
        assert_eq!((t[3998], t[3999], t[4000], t[4001]), (0, 0, 100, 100));
        assert_eq!(t[4020], 0, "the game's 10 frames, then nothing");
        // the chime at 9050 ms, its screen (9000) at 350 in the video: 400
        assert!(t[4022..6400].iter().all(|&v| v == 0));
        assert!(t[6400..6800].iter().any(|&v| v != 0));
        // the same on both channels, as the device's chime
        assert!(t[6400..6800].chunks(2).all(|p| p[0] == p[1]));
    }

    /// R573: the wallpaper recorded packed, in pieces, replays exactly as
    /// the same wallpaper recorded as its planes.
    /// The look's cross-fade (R557): the frame after [`event::FADE`] shows
    /// the old screen first, then each refresh mixes it over the new one
    /// along the display's curve, and at 250 ms the new one alone; a
    /// newer frame ends it at once.
    #[test]
    fn a_look_s_fade_replays_as_the_display_mixes_it() {
        let solid = |c: u32| {
            let mut f = rp_draw::Frame::new();
            f.damage(rp_draw::Rect::new(0, 0, 480, 640));
            f.push(rp_draw::Cmd::Fill {
                r: rp_draw::Rect::new(0, 0, 480, 640),
                color: c,
            });
            f
        };
        let words = |_, _: &mut dyn FnMut(&[u32])| true;
        let run = |last: u64| {
            let mut file = File(Vec::new());
            let mut space = Space::new();
            let mut rec = Recorder::new(space.room(), b"t", 0, &mut file).unwrap();
            rec.frame(1, &solid(0xFFFF_FFFF), 0..0, &words, &mut file);
            rec.event(10, event::FADE, &[0], &mut file);
            rec.frame(10, &solid(0xFF00_0000), 0..0, &words, &mut file);
            // (a frame like the last is skipped by the recorder: grey)
            rec.frame(last, &solid(0xFF40_4040), 0..0, &words, &mut file);
            rec.end(last + 1, &mut file);
            let mut shown = Vec::new();
            let wall = vec![0u8; rp_today::WALLPAPER_BYTES];
            play(&file.0, Some(&wall), new_pics(), &mut |t, s| {
                shown.push((t, s[0]))
            })
            .unwrap();
            shown
        };
        // Left alone: white, white held over the black frame, 14 steps
        // (60 a second to 250 ms) each darker, then black.
        let s = run(1000);
        // (White as RGB565 reads back 248.)
        assert_eq!(&s[..2], &[(1, 248), (10, 248)]);
        let steps = &s[2..s.len() - 2];
        assert_eq!(steps.len(), 14, "{s:?}");
        assert_eq!(steps[0].0, 27);
        for w in steps.windows(2) {
            assert!(w[1].1 <= w[0].1 && w[1].0 > w[0].0, "{s:?}");
        }
        assert!(steps[0].1 > 200 && steps[13].1 < 10, "{s:?}");
        assert_eq!(s[s.len() - 2], (260, 0));
        // A frame at 50 ms ends it: two steps, then that frame.
        let s = run(60);
        assert_eq!(
            s.iter().map(|x| x.0).collect::<Vec<_>>(),
            [1, 10, 27, 43, 60]
        );
        assert_eq!(s[4].1, 64);
    }

    /// R890: a frame recorded before a big picture it shows is whole (the
    /// device sends a picture a share a frame, and no longer drops the
    /// frames meanwhile: up to 269 of 598 in the recordings) plays with
    /// the picture, read ahead from further on in the file; and with two
    /// such, both (R1100: the second was left out).
    #[test]
    fn a_frame_recorded_before_its_picture_is_whole_plays_with_it() {
        use rp_draw::pics::Pics;
        use rp_draw::{Cmd, Rect};
        // four frames' shares each as it squeezes, so eight for both; the
        // recording goes on four past that (six frames, kit 16's, ended
        // with the second picture half sent: the test couldn't pass)
        const LAST: u32 = 14;
        let (w, h) = (128u16, 96u16);
        let block: &'static mut [u32] =
            Box::leak(vec![0u32; Pics::words(&[(w, h, 2)])].into_boxed_slice());
        let store: &'static Pics<'static> = Box::leak(Box::new(Pics::new(block, &[(w, h, 2)])));
        let both = [store.alloc(w, h).unwrap(), store.alloc(w, h).unwrap()];
        // green under noise in the low bits: it doesn't squeeze, so it
        // still takes three frames' shares (R906 charges the squeezed
        // words; a plain fill went whole in the first)
        let mut x = 0x1234_5678u32;
        for pic in both {
            store.write(pic, |px| {
                for p in px.iter_mut() {
                    x ^= x << 13;
                    x ^= x >> 17;
                    x ^= x << 5;
                    *p = 0xFF00_FF00 | (x & 0x00FF_00FF) | (x >> 8 & 0x1F00);
                }
            });
        }
        let words = |p, f: &mut dyn FnMut(&[u32])| store.read(p, |w| f(w)).is_some();
        let frame = |n: u32, with: bool| {
            let mut f = rp_draw::Frame::new();
            f.damage(Rect::new(0, 0, 480, 640));
            f.push(Cmd::Fill {
                r: Rect::new(0, 0, 480, 640),
                color: 0xFF00_0000 | n,
            });
            if with {
                for (x, pic) in [(0, both[0]), (200, both[1])] {
                    f.push(Cmd::Pic { x, y: 0, pic });
                }
            }
            f
        };
        let mut file = File(Vec::new());
        let mut space = Space::new();
        let mut rec = Recorder::new(space.room(), b"t", 0, &mut file).unwrap();
        rec.frame(1, &frame(1, false), 0..0, &words, &mut file);
        for n in 2..LAST {
            rec.frame(u64::from(n) * 33, &frame(n, true), 0..0, &words, &mut file);
        }
        assert_eq!(rec.stopped(), None);
        assert_eq!(
            (rec.frames, rec.waited),
            (LAST - 1, 0),
            "every frame recorded"
        );
        assert!(rec.early >= 2, "{} before the picture was whole", rec.early);
        rec.end(1000, &mut file);
        let mut shown = Vec::new();
        let wall = vec![0u8; rp_today::WALLPAPER_BYTES];
        play(&file.0, Some(&wall), new_pics(), &mut |t, s| {
            let green = |x: usize| s[(10 * 480 + x) * 3 + 1];
            shown.push((t, green(10).min(green(210))));
        })
        .unwrap();
        let after: Vec<_> = shown.iter().filter(|x| x.0 >= 66).collect();
        assert_eq!(after.len(), LAST as usize - 2, "{shown:?}");
        assert!(
            after.iter().all(|x| x.1 > 240),
            "both pictures in each: {shown:?}"
        );
    }

    /// An app opening in depth (R557): the arriving screen fades in over
    /// the leaving one, which dims to half, every refresh of the 250 ms
    /// (the display's two plane alphas), then the app alone at its
    /// landing.
    #[test]
    fn an_opening_in_depth_replays_as_the_planes_mix_it() {
        use rp_draw::{Cmd, LayerOp, Rect};
        let layered = |c: u32, op: Option<LayerOp>| {
            let mut f = rp_draw::Frame::new();
            f.damage(Rect::new(0, 0, 480, 640));
            f.push(Cmd::Fill {
                r: Rect::new(0, 0, 480, 640),
                color: c,
            });
            if let Some(op) = op {
                f.push(Cmd::Layers { op });
            }
            f
        };
        let words = |_, _: &mut dyn FnMut(&[u32])| true;
        let mut file = File(Vec::new());
        let mut space = Space::new();
        let mut rec = Recorder::new(space.room(), b"t", 0, &mut file).unwrap();
        // Red leaving, white arriving.
        rec.frame(1, &layered(0xFFFF_0000, None), 0..0, &words, &mut file);
        for part in 0..2 {
            let op = LayerOp::Capture { part, of: 2 };
            rec.frame(
                2 + u64::from(part),
                &layered(0xFFFF_FFFF, Some(op)),
                0..0,
                &words,
                &mut file,
            );
        }
        let depth = |p| Some(LayerOp::Depth { p, back: false });
        rec.frame(
            100,
            &layered(0xFFFF_FFFF, depth(0)),
            0..0,
            &words,
            &mut file,
        );
        rec.frame(
            400,
            &layered(0xFFFF_FFFF, Some(LayerOp::Land)),
            0..0,
            &words,
            &mut file,
        );
        rec.end(500, &mut file);
        let mut shown = Vec::new();
        let wall = vec![0u8; rp_today::WALLPAPER_BYTES];
        play(&file.0, Some(&wall), new_pics(), &mut |t, s| {
            // The middle's red and green (white's green rises as it comes).
            let o = (320 * 480 + 240) * 3;
            shown.push((t, s[o], s[o + 1]));
        })
        .unwrap();
        let at = |t: u64| shown.iter().rev().find(|x| x.0 == t).copied();
        // Its first frame: the leaving screen whole and bright.
        assert_eq!(at(100), Some((100, 248, 0)), "{shown:?}");
        let steps: Vec<_> = shown.iter().filter(|x| x.0 > 100 && x.0 < 400).collect();
        assert!(steps.len() >= 14, "a step a refresh: {shown:?}");
        for w in steps.windows(2) {
            assert!(w[1].2 >= w[0].2 && w[1].0 > w[0].0, "{shown:?}");
        }
        // Half way the leaving red still shows under the arriving white.
        let mid = steps.iter().find(|x| x.0 >= 140).unwrap();
        assert!(mid.2 > 60 && mid.2 < 245, "{mid:?} in {shown:?}");
        // At 250 ms the arriving screen whole (white's green reads 252 as
        // RGB565); the landing the same.
        assert_eq!(**steps.last().unwrap(), (350, 248, 252), "{shown:?}");
        assert_eq!(at(400), Some((400, 248, 252)));
    }

    #[test]
    fn a_packed_wallpaper_replays_as_its_planes() {
        let (w, h) = (rp_today::W, rp_today::H);
        let planes: Vec<u8> = (0..rp_today::WALLPAPER_BYTES)
            .map(|i| ((i % w) * 3 + (i / w) * 5) as u8)
            .collect();
        let (y, uv) = planes.split_at(w * h);
        let (u, v) = uv.split_at(w * h / 4);
        let packed = rp_inflate::plane::pack::pack_planes(&[
            (y, w, h),
            (u, w / 2, h / 2),
            (v, w / 2, h / 2),
        ]);
        assert!(packed.len() < planes.len() / 2, "packing pays");
        // Pieces smaller than the image's 32 KiB, so several are joined.
        let pieces: Vec<(u8, &[u8])> = packed
            .chunks(packed.len().div_ceil(3))
            .map(|p| (event::WALLPAPER_PACKED, p))
            .collect();
        assert!(pieces.len() > 1, "more than one piece");
        let raw = replayed(&[(event::WALLPAPER, &planes)]);
        assert!(!raw.is_empty());
        assert_eq!(replayed(&pieces), raw);
    }

    /// Finding 31: the radar's map was in the video only while the X51v's
    /// card was on the PC. The recording holds the map itself now: the video
    /// shows it with no card, in pieces that come after the radar opened;
    /// without them it says what it waits for.
    #[test]
    fn the_radar_s_map_is_in_the_video_with_no_card() {
        use rp_weather::maplayers::{BYTES, H as MH, Look, W as MW, colour, pack, unpack};
        let key = (34_684i32, 33_037i32, 7u8);
        let layers: Vec<u8> = (0..BYTES)
            .map(|i| if i % MW > MW / 2 { 255 } else { 0 })
            .collect();
        let packed = pack(&layers);
        let mut back = vec![0; BYTES];
        unpack(&packed, &mut back).unwrap();
        assert!(back == layers);
        let mut map = vec![0; MW * MH];
        colour(&layers, Look::Night, &mut map);
        assert!(map.iter().any(|&p| p != map[0]), "land and water");
        let planes = vec![0x80u8; rp_today::WALLPAPER_BYTES];
        let mut radar = vec![2u8];
        radar.extend(key.0.to_le_bytes());
        radar.extend(key.1.to_le_bytes());
        radar.push(key.2);
        let pieces: Vec<Vec<u8>> = packed
            .chunks(packed.len().div_ceil(3))
            .scan(0, |at, p| {
                let mut d = rp_capture::map::head(key, packed.len(), *at).to_vec();
                d.extend(p);
                *at += p.len();
                Some(d)
            })
            .collect();
        let mut all: Vec<(u8, &[u8])> = vec![(event::WALLPAPER, &planes), (event::RADAR, &radar)];
        let _one = film::one_video();
        let _ = film::take_lacks();
        let water = replayed(&all);
        let lacks = film::take_lacks();
        let k = rp_weather::mapcard::Key {
            lat: key.0,
            lon: key.1,
            zoom: key.2,
        };
        assert!(lacks.contains(&film::Lack::Map(k)), "{lacks:?}");
        all.extend(pieces.iter().map(|p| (event::MAP, &p[..])));
        let whole = replayed(&all);
        let (w, m) = (water.last().unwrap(), whole.last().unwrap());
        let differ = w.chunks(3).zip(m.chunks(3)).filter(|(a, b)| a != b).count();
        assert!(differ > MW * MH / 4, "{differ} pixels of the map");
        // (a piece lost: the water again, never half a map)
        all.remove(3);
        assert!(replayed(&all).last() == Some(w));
    }
}
