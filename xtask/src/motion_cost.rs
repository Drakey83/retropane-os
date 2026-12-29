//! `cargo xtask motion-cost`: Calendar's motion (calendar-rule0.md, group E)
//! drawn frame by frame through the image's own shell, the app and the 2D
//! renderer on the engine's model, each frame priced from what the engine is
//! asked to do, against the frame rule (33 ms a moving frame, one
//! whole-screen change up to 45 ms: lookcheck.rs).
//!
//! The emulator models the engine's pixels, not its time (docs/hw/
//! emulator.md: "no 2D timing is modelled"), so each frame's work (blits,
//! and pixels copied, blended, dithered, converted) is priced at the rates
//! measured on the X51v: ~6 us a command (run F), copies at 32 Mpx/s and
//! blends at 16 Mpx/s (a full-screen 2x scale 18.7 ms at half a copy's
//! speed, P6; coverage ~16 Mpx/s; the 4 x 4 dither 18.9 ms a screen,
//! ADR-0034 C2). Fitted against run today-0140/0141's frames (Today's
//! whole screen, 650 blits and ~278k blended pixels: 55.5 ms measured, 59
//! priced; the Start menu, 191 blits: 18.2 ms measured) the price runs a
//! little high: a frame priced under 33 ms is under it on the device. The
//! device's own times come with the next device run (reminder R381).

use rp_draw::{Frame, Renderer};
use rp_mbx_render::model::{self, Bus, Mem};
use rp_mbx_render::{Layout, Mbx2dRenderer};
use rp_shell::Input;

/// A frame's price, microseconds, from the engine's work.
pub(crate) fn price(s: &rp_mbx_render::FrameStats) -> u32 {
    let px = |n: u32, mpx: u32| n / mpx;
    s.blits * 6
        + px(s.px_copy, 32)
        + px(s.px_blend, 16)
        + px(s.px_text, 16)
        + px(s.px_dither, 16)
        + px(s.px_convert, 32)
}

/// The same frame's damage composed by the 3D core instead (R414's route
/// (a): the window's backdrop and its rows as two textures, blended in
/// the tile buffer and dithered on output), priced from run LIM on the
/// X51v (`docs/hw/2700g.md`, 16-bit target): ~16 us a render, each listed
/// 8 x 16 tile 5.20 us bare, a textured layer 5.6 more, a translucent
/// layer 5.18 more; the rows are a second, translucent *textured* layer,
/// whose own texture fetch LIM didn't separate, so the price is a range:
/// low 16.0 us a tile (the 5.18 taken to include it), high 21.6 (another
/// 5.6 for it). Then amendment P's copy of the area between the screens
/// (16-bit, 600 KiB in 5.0 ms: G20, ~61 Mpx/s). Microseconds, (low,
/// high); not built, so a price, never a measurement.
fn price_3d(frame: &Frame) -> (u32, u32) {
    let mut tiles = std::collections::BTreeSet::new();
    let mut px = 0u32;
    for r in frame.dirty() {
        px += u32::from(r.w) * u32::from(r.h);
        for ty in r.y / 16..r.bottom().div_ceil(16) {
            for tx in r.x / 8..r.right().div_ceil(8) {
                tiles.insert((tx, ty));
            }
        }
    }
    if tiles.is_empty() {
        return (0, 0);
    }
    let n = tiles.len() as u32;
    let copy = px * 10 / 610;
    (16 + n * 160 / 10 + copy, 16 + n * 216 / 10 + copy)
}

/// A frame's moving list sorted into the tile kinds of the 3D compose
/// (R414 build step 1, `docs/design/list-3d-compose.md` "per-tile
/// layers"), read from the list's own pixels as the CPU renderer draws
/// them alone (`CpuRenderer::draw_moving`: the rows texture's content and
/// alpha). Tiles are the core's 8 x 16, those the frame's damage meets
/// inside the list's window.
#[derive(Clone, Copy, Default, Debug)]
struct Kinds {
    /// The rows opaque over the whole tile: the rows texture alone.
    opaque: u32,
    /// Glass of one colour, or a gradient across or down, no content:
    /// the backdrop texture and one flat or Gouraud translucent quad.
    flat: u32,
    /// Glass whose rows are each one colour (a panel's body, its rim's
    /// rows), no content: the backdrop texture and a flat translucent quad
    /// for each run of rows of one colour (one translucent layer over the
    /// tile's pixels, exact: the same blend as the rows texture's).
    banded: u32,
    /// Glass with content (text, icons, edges): both textures.
    content: u32,
    /// No rows here and none last frame: unchanged, not listed.
    still: u32,
    /// No rows here, some last frame: the backdrop texture alone.
    bare: u32,
    /// Listed tiles under a lit piece (R536: the backdrop's copy lit by
    /// the glass streaks, an opaque quad over the backdrop under an Aero
    /// panel). The core textures only the nearer of two opaque layers, so
    /// the low price adds nothing and the high one a textured layer.
    lit: u32,
    /// Damage outside the list's window (px): the 2D frame's.
    outside_px: u32,
    /// Frames the built compose would leave to the 2D path
    /// (`rp_graphics::compose::eligible`, and rows not ready:
    /// [`Sorter::cold`]), and the last reason.
    by_2d: u32,
    why: Option<rp_graphics::compose::Why>,
}

impl Kinds {
    fn add(&mut self, o: &Kinds) {
        self.opaque += o.opaque;
        self.flat += o.flat;
        self.banded += o.banded;
        self.content += o.content;
        self.still += o.still;
        self.bare += o.bare;
        self.lit += o.lit;
        self.outside_px += o.outside_px;
        self.by_2d += o.by_2d;
        self.why = o.why.or(self.why);
    }

    /// The frame priced (us, low and high) from its kinds at run LIM's
    /// rates (see [`price_3d`]): a render 16 us; a listed tile 5.20 bare,
    /// a textured layer 5.6, a translucent layer 5.18 (the rows' own
    /// texture fetch 0 to 5.6 more); amendment P's copy of the listed
    /// tiles between the screens (~61 Mpx/s); the damage outside the
    /// window composed by the 2D engine (copy, blend, dither, convert:
    /// 3/16 us a pixel at its measured rates, `price`).
    fn price(&self) -> (u32, u32) {
        let listed = self.opaque + self.flat + self.banded + self.content + self.bare;
        if listed == 0 && self.outside_px == 0 {
            return (0, 0);
        }
        // Tenths of a microsecond.
        let one = 52 + 56;
        let base = 160
            + (self.opaque + self.bare) * one
            + (self.flat + self.banded) * (one + 52)
            + listed * 128 * 10 / 610
            + self.outside_px * 30 / 16;
        (
            (base + self.content * (one + 52)) / 10,
            (base + self.content * (one + 52 + 56) + self.lit * 56) / 10,
        )
    }
}

/// The CPU renderer's picture of a frame's moving list, this frame's and
/// the last (whether a tile without rows was one with them).
struct Sorter {
    now: Vec<u32>,
    last: Vec<u32>,
    /// Each content row's key as last drawn: the rows the 3D core keeps.
    held: std::collections::HashMap<i32, u64>,
}

impl Sorter {
    /// Whether over half of `frame`'s rows in `area` are new to the frames
    /// before it: the 3D core leaves such a frame to the 2D engine
    /// (`Why::Cold`), which `eligible` alone can't say (R1152: 24 of 24
    /// "by the 3D core" for a list that never was). The first frame's rows
    /// count as drawn: the image draws them while the list is still.
    fn cold(
        &mut self,
        frame: &Frame,
        win: rp_draw::Rect,
        offset: i32,
        area: rp_draw::Rect,
    ) -> bool {
        let c0 = i32::from(area.y) - i32::from(win.y) + offset;
        let mut keys = vec![0u32; 2 * usize::from(area.h)];
        let _ = rp_draw::changes::content_keys(frame, c0, &mut keys);
        let first = self.held.is_empty();
        let mut new = 0;
        for (i, k) in keys.as_chunks::<2>().0.iter().enumerate() {
            let k = u64::from(k[1]) << 32 | u64::from(k[0]);
            new += usize::from(self.held.insert(c0 + i as i32, k) != Some(k));
        }
        !first && new > usize::from(area.h) / 2
    }

    fn new() -> Self {
        Self {
            now: vec![0; 480 * 640],
            last: vec![0; 480 * 640],
            held: std::collections::HashMap::new(),
        }
    }

    /// `frame`'s list sorted into [`Kinds`]; `None` without a list.
    fn sort(&mut self, frame: &Frame) -> Option<Kinds> {
        use rp_gfx::Rect as R;
        let cold = rp_graphics::compose::eligible(frame)
            .is_ok_and(|(win, offset, area)| self.cold(frame, win, offset, area));
        std::mem::swap(&mut self.now, &mut self.last);
        let layer = rp_gfx::layer::Layer::new(&mut self.now, 480, 640, 480)?;
        let mut cpu = rp_gfx::render::CpuRenderer::new(
            layer,
            &mut [],
            0,
            rp_gfx::layer::PlaneFormat::Argb8888,
        );
        cpu.set_pics(crate::emu::preview_pics());
        let (win, _) = cpu.draw_moving(frame, R::new(0, 0, 480, 640))?;
        let win = rp_gfx::render::rect(win);
        let rows = cpu.layer();
        let last = &self.last;
        let mut k = Kinds::default();
        // The list's Aero panels: the lit backdrop's pieces under them
        // (R536), or the 2D path where they can't be had.
        let mut pieces = [rp_graphics::compose::Piece::default(); rp_graphics::compose::LITS];
        let lit = rp_graphics::compose::eligible(frame)
            .and_then(|(_, _, area)| rp_graphics::compose::lit_pieces(frame, area, &mut pieces));
        let pieces = &pieces[..*lit.as_ref().unwrap_or(&0)];
        if let Err(why) = lit {
            k.by_2d = 1;
            k.why = Some(why);
        } else if cold {
            k.by_2d = 1;
            k.why = Some(rp_graphics::compose::Why::Cold);
        }
        let mut tiles = std::collections::BTreeSet::new();
        for d in frame.dirty() {
            let d = rp_gfx::render::rect(*d);
            k.outside_px += d.w * d.h - d.intersect(&win).w * d.intersect(&win).h;
            let d = d.intersect(&win);
            for ty in d.y / 16..(d.y + d.h).div_ceil(16) {
                for tx in d.x / 8..(d.x + d.w).div_ceil(8) {
                    if d.h > 0 && d.w > 0 {
                        tiles.insert((tx, ty));
                    }
                }
            }
        }
        for (tx, ty) in tiles {
            let t = R::new(tx * 8, ty * 16, 8, 16).intersect(&win);
            let px = |x: u32, y: u32| rows.get(x, y).unwrap_or(0);
            let mut alphas = (true, true);
            let mut was_bare = true;
            for y in t.y..t.y + t.h {
                for x in t.x..t.x + t.w {
                    let a = px(x, y) >> 24;
                    alphas.0 &= a == 255;
                    alphas.1 &= a == 0;
                    was_bare &= last[(y * 480 + x) as usize] >> 24 == 0;
                }
            }
            // (A band object is a pair of columns wide, R536: one colour
            // a row over the pair.)
            let pair = R::new(t.x & !15, t.y, 16, t.h).intersect(&win);
            let under_lit = pieces
                .iter()
                .any(|p| p.covers(t.x as i32 + 4, t.y as i32 + 8));
            match alphas {
                (true, _) => k.opaque += 1,
                (_, true) if was_bare => k.still += 1,
                (_, true) => k.bare += 1,
                _ if linear(&t, &px) => k.flat += 1,
                _ if (pair.y..pair.y + pair.h)
                    .all(|y| (pair.x..pair.x + pair.w).all(|x| px(x, y) == px(pair.x, y))) =>
                {
                    k.banded += 1;
                }
                _ => k.content += 1,
            }
            if !alphas.0 && !(alphas.1 && was_bare) && under_lit {
                k.lit += 1;
            }
        }
        Some(k)
    }
}

/// R524, measured on the PC: the list in `frame` as the screen shows it now
/// (its rows over the window's backdrop, the lit copy under its glass)
/// beside the same rows as an ARGB4444 picture the display lays over the lit
/// backdrop alone: how far apart, a pixel and a 4 x 4 block's mean.
fn plane_diff(
    name: &str,
    frame: &Frame,
    b: rp_app::aurora::Backdrop,
    save: bool,
    was: &mut Vec<bool>,
) {
    const W: usize = rp_app::aurora::W;
    let up = |p: u16| {
        let p = u32::from(p);
        let (r, g, b) = (p >> 11, p >> 5 & 63, p & 31);
        0xFF00_0000 | (r << 3 | r >> 2) << 16 | (g << 2 | g >> 4) << 8 | b << 3 | b >> 2
    };
    let mut plain = vec![0u16; W * rp_app::aurora::H];
    rp_app::aurora::paint(&mut plain, b);
    let mut lit: Vec<u32> = plain
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| u32::from(p[0]) | u32::from(p[1]) << 16)
        .collect();
    let look = rp_draw::frost::Streaks::of(b.light).at_strength(b.streaks);
    for (y, row) in lit.chunks_mut(W / 2).enumerate() {
        rp_draw::frost::light_packed(y, row, look);
    }
    let lit: Vec<u16> = lit
        .iter()
        .flat_map(|w| [*w as u16, (*w >> 16) as u16])
        .collect();
    let mut px = vec![0u32; 480 * 640];
    let Some(layer) = rp_gfx::layer::Layer::new(&mut px, 480, 640, 480) else {
        return;
    };
    let mut cpu =
        rp_gfx::render::CpuRenderer::new(layer, &mut [], 0, rp_gfx::layer::PlaneFormat::Argb8888);
    cpu.set_pics(crate::emu::preview_pics());
    let Some((win, offset)) = cpu.draw_moving(frame, rp_gfx::Rect::new(0, 0, 480, 640)) else {
        return;
    };
    let win = rp_gfx::render::rect(win);
    let (mut now, mut then) = (vec![0u32; 480 * 640], vec![0u32; 480 * 640]);
    // What lies behind the rows: the lit copy under the list's glass, the
    // plain backdrop everywhere else (the shapes the 3D compose lights).
    let area = rp_graphics::compose::eligible(frame).map_or(
        rp_draw::Rect::new(win.x as u16, win.y as u16, win.w as u16, win.h as u16),
        |e| e.2,
    );
    let mut pieces = [rp_graphics::compose::Piece::default(); rp_graphics::compose::LITS];
    let n = rp_graphics::compose::lit_pieces(frame, area, &mut pieces);
    let pieces = &pieces[..*n.as_ref().unwrap_or(&0)];
    let mut glass = vec![false; 480 * 640];
    for y in win.y..win.y + win.h {
        for x in win.x..win.x + win.w {
            glass[(y * 480 + x) as usize] = pieces.iter().any(|p| p.covers(x as i32, y as i32));
        }
    }
    let turned = was.iter().zip(&glass).filter(|(a, b)| a != b).count();
    *was = glass.clone();
    let mut gaps = 0u32;
    let mut hist = [[0u32; 256]; 2];
    for y in win.y as usize..(win.y + win.h) as usize {
        for x in win.x as usize..(win.x + win.w) as usize {
            let (i, s) = (y * 480 + x, px[y * 480 + x]);
            let bare = s >> 24 == 0;
            let under = if bare { plain[i] } else { lit[i] };
            now[i] = rp_gfx::layer::over(s, up(under));
            // (dithered by its place in the list, so it rides with it)
            let row = (y as i32 + offset).rem_euclid(4) as usize;
            let q = u32::from(rp_gfx::layer::to_4444_dithered(s, x, row));
            let c = |k: u32| (q >> k & 15) * 17;
            let t = c(12) << 24 | c(8) << 16 | c(4) << 8 | c(0);
            let behind = if glass[i] { lit[i] } else { plain[i] };
            then[i] = rp_gfx::layer::over(t, up(behind));
            let far = [16, 8, 0]
                .map(|k| (now[i] >> k & 255).abs_diff(then[i] >> k & 255))
                .into_iter()
                .max()
                .unwrap_or(0);
            gaps += u32::from(bare);
            hist[usize::from(bare)][far as usize] += 1;
        }
    }
    let mut blocks = [0u32; 256];
    for y in (win.y as usize..(win.y + win.h) as usize - 3).step_by(4) {
        for x in (win.x as usize..(win.x + win.w) as usize - 3).step_by(4) {
            let mean = |p: &[u32], k: u32| {
                (0..16)
                    .map(|j| p[(y + j / 4) * 480 + x + j % 4] >> k & 255)
                    .sum::<u32>()
                    / 16
            };
            let far = [16, 8, 0].map(|k| mean(&now, k).abs_diff(mean(&then, k)));
            blocks[far.into_iter().max().unwrap_or(0) as usize] += 1;
        }
    }
    let at = |h: &[u32; 256], pct: u32| {
        let all: u32 = h.iter().sum();
        let mut left = u64::from(all) * u64::from(pct) / 100;
        h.iter()
            .position(|&n| {
                let last = left <= u64::from(n);
                left = left.saturating_sub(u64::from(n));
                last
            })
            .unwrap_or(255)
    };
    let most = |h: &[u32; 256]| h.iter().rposition(|&n| n > 0).unwrap_or(0);
    println!(
        "    R524 {name}: of 255, rows' pixels median {} 95% {} most {}; gaps ({gaps} px; {turned} px behind them turned since the last one; glass {n:?}) median {} 95% {} most {}; 4 x 4 means median {} 95% {} most {}",
        at(&hist[0], 50),
        at(&hist[0], 95),
        most(&hist[0]),
        at(&hist[1], 50),
        at(&hist[1], 95),
        most(&hist[1]),
        at(&blocks, 50),
        at(&blocks, 95),
        most(&blocks),
    );
    if save {
        let mut out = format!("P6 960 {} 255\n", win.h).into_bytes();
        for y in win.y as usize..(win.y + win.h) as usize {
            for p in [&now, &then] {
                for v in &p[y * 480..(y + 1) * 480] {
                    out.extend([(v >> 16) as u8, (v >> 8) as u8, *v as u8]);
                }
            }
        }
        let _ = std::fs::write(format!("target/r524-{}.ppm", &name[..5]), out);
    }
}

/// Whether tile `t`'s pixels are one flat or Gouraud quad's: every row
/// the same and each row linear across, or every column the same and
/// linear down (within 1 a channel of the line between its ends).
fn linear(t: &rp_gfx::Rect, px: &impl Fn(u32, u32) -> u32) -> bool {
    let line = |n: u32, at: &dyn Fn(u32) -> u32| {
        let (a, b) = (at(0), at(n - 1));
        (0..n).all(|i| {
            [0, 8, 16, 24].iter().all(|&s| {
                let (a, b, c) = ((a >> s) & 0xFF, (b >> s) & 0xFF, (at(i) >> s) & 0xFF);
                let want = (a * (n - 1 - i) + b * i) as f64 / f64::from((n - 1).max(1));
                (f64::from(c) - want).abs() <= 1.0
            })
        })
    };
    let across = (t.y..t.y + t.h).all(|y| (t.x..t.x + t.w).all(|x| px(x, y) == px(x, t.y)))
        && line(t.w, &|i| px(t.x + i, t.y));
    let down = (t.x..t.x + t.w).all(|x| (t.y..t.y + t.h).all(|y| px(x, y) == px(t.x, y)))
        && line(t.h, &|i| px(t.x, t.y + i));
    across || down
}

/// `RP_MOTION_LIGHT=1`: every scene in the light look (the rule,
/// 2026-12-05: every screen and motion drawn light and dark together), its
/// frames kept beside the dark ones in `target/motion-cost-light`.
fn motion_light() -> bool {
    std::env::var("RP_MOTION_LIGHT").is_ok_and(|v| v == "1")
}

fn motion_dir() -> &'static str {
    if motion_light() {
        "motion-cost-light"
    } else {
        "motion-cost"
    }
}

fn motion_look(shell: &mut rp_shell::Shell) {
    if motion_light() {
        shell.set_appearance(rp_weather::settings::Appearance::Light);
    }
}

/// With `RP_MOTION_DETAIL` set, a frame's pixel work, one line (R414).
fn detail(l: &rp_mbx_render::FrameStats, frame: &Frame) {
    if std::env::var("RP_MOTION_DETAIL").is_ok() {
        let area: u32 = frame
            .dirty()
            .iter()
            .map(|r| u32::from(r.w) * u32::from(r.h))
            .sum();
        println!(
            "      damage {} rects {area} px; bg {} px; copy {} blend {} text {} dither {} convert {}; blits {}",
            frame.dirty().len(),
            l.background_px,
            l.px_copy,
            l.px_blend,
            l.px_text,
            l.px_dither,
            l.px_convert,
            l.blits
        );
    }
}

/// One motion: its name (and its frames' file names), the view it starts
/// on, and what starts it.
struct Scene {
    name: &'static str,
    file: &'static str,
    view: rp_app_calendar::View,
    start: Vec<Input>,
}

pub fn run(root: &std::path::Path) -> Result<(), String> {
    let release = crate::arm_release(root);
    let wall = crate::emu::today_wallpaper(&release)?;
    use rp_app_calendar::View;
    let strip_y = 36 + 76 + 6 + 30;
    let drag: Vec<Input> = std::iter::once(Input::PenDown { x: 400, y: strip_y })
        .chain((1..=10).map(|k| Input::PenMove {
            x: 400 - k * 24,
            y: strip_y,
        }))
        .chain(std::iter::once(Input::PenUp { x: 160, y: strip_y }))
        .collect();
    // Monday 1 January 2024's cell in the month (the app's tests hold it).
    let tap = |x, y| vec![Input::PenDown { x, y }, Input::PenUp { x, y }];
    let scenes = [
        Scene {
            name: "strip: drag a week left, release, settle (Day)",
            file: "strip",
            view: View::Day,
            start: drag,
        },
        Scene {
            name: "zoom D: Month into Day (the chosen day tapped)",
            file: "month-day",
            view: View::Month,
            start: tap(110, 189),
        },
        Scene {
            name: "zoom D: Day out to Month (the Month tab)",
            file: "day-month",
            view: View::Day,
            start: tap(416, 578),
        },
        Scene {
            name: "zoom D: Week into Day (the day's wide column)",
            file: "week-day",
            view: View::Week,
            start: tap(150, 140),
        },
        Scene {
            name: "unfold: Month into Week (the Week tab; R532)",
            file: "month-week",
            view: View::Month,
            start: tap(327, 578),
        },
        Scene {
            name: "unfold: Week back to Month (the Month tab; R532)",
            file: "week-month",
            view: View::Week,
            start: tap(416, 578),
        },
    ];
    let out = root.join("target").join(motion_dir());
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let mut worst_moving = 0;
    for sc in &scenes {
        let mem = model::memory();
        let mut gpu = Mbx2dRenderer::new(
            Bus::new(mem.clone()),
            Mem(mem.clone()),
            Layout::X51V,
            || 0,
            1,
        );
        gpu.set_pics(crate::emu::preview_pics());
        rp_today::show_gpu(&mut gpu, &wall, |_| {}, &mut rp_today::WallScratch::new());
        let mut shell =
            rp_shell::Shell::new(rp_today::shell_fonts(), crate::emu::today_icons(), true);
        motion_look(&mut shell);
        shell.use_backdrops(true);
        // The two lists the image keeps (the draw-list difference).
        shell.keep_lists(vec![0u32; rp_shell::SHOWN_WORDS].leak());
        crate::app_mockups::sample_week(&mut shell);
        shell.give_pics(crate::emu::preview_pics());
        let mut c = rp_app_calendar::Calendar::new(&crate::app_mockups::CALS, 19_723);
        c.show(sc.view);
        shell.open_program(Box::leak(Box::new(c)));
        let mut frame = Frame::new();
        let mut shown = None;
        let mut now = 1000u32;
        let mut shot = 0;
        let mut draw = |shell: &mut rp_shell::Shell, gpu: &mut Mbx2dRenderer<Bus, Mem>| {
            crate::emu::backdrop(gpu, shell, &wall, None, &mut shown);
            shell.frame(&mut frame);
            gpu.draw(&frame);
            while !gpu.poll() {}
            // The screen as shown, kept (the frames the pick names).
            let scadr = gpu.parts().0.regs.reg(rp_drv_mbx_display::reg::GSCADR);
            let base = ((scadr & 0x7F_FFFF) * 16) as usize;
            let rgb: Vec<u8> = mem.borrow()[base..base + rp_mbx_render::SCREEN_BYTES]
                .as_chunks::<2>()
                .0
                .iter()
                .flat_map(|p| crate::emu::shown_565(u16::from_le_bytes(*p)))
                .collect();
            let _ = std::fs::write(
                out.join(format!("{}-{shot:02}.png", sc.file)),
                crate::ui_preview::png_rgb(480, 640, &rgb),
            );
            shot += 1;
            detail(&gpu.last, &frame);
            (price(&gpu.last), gpu.last.blits)
        };
        // Settled first (the whole screen once: not the motion's).
        for _ in 0..3 {
            shell.settle();
            draw(&mut shell, &mut gpu);
        }
        println!("{}:", sc.name);
        let mut moving = Vec::new();
        for &e in &sc.start {
            let _ = shell.input(e);
            now += 16;
            let _ = shell.tick(now);
            let (us, blits) = draw(&mut shell, &mut gpu);
            moving.push((us, blits));
        }
        // The motion's frames: a tick every 33 ms until nothing moves.
        for _ in 0..12 {
            now += 33;
            let _ = shell.tick(now);
            let (us, blits) = draw(&mut shell, &mut gpu);
            moving.push((us, blits));
        }
        let line: Vec<String> = moving
            .iter()
            .filter(|(us, _)| *us > 0)
            .map(|(us, b)| format!("{:.1} ms/{b}", f64::from(*us) / 1000.0))
            .collect();
        let worst = moving.iter().map(|m| m.0).max().unwrap_or(0);
        worst_moving = worst_moving.max(worst);
        println!("    frames (priced ms / blits): {}", line.join(", "));
        println!(
            "    worst {:.1} ms: {}",
            f64::from(worst) / 1000.0,
            if worst <= crate::lookcheck::BUDGET_US {
                "inside the 33 ms rule"
            } else if worst <= crate::lookcheck::WHOLE_SCREEN_US {
                "over 33 ms (a whole-screen change may take 45 once)"
            } else {
                "OVER the frame rule"
            }
        );
    }
    worst_moving = worst_moving.max(contacts_scroll(&wall)?);
    for (name, app) in [
        (
            "tasks: a list of 40 dragged up 300 px and flung (R414)",
            0u8,
        ),
        (
            "notes: the home's 23 sheets dragged up 300 px and flung (R414)",
            1,
        ),
        (
            "calendar: the agenda's days dragged up 300 px and flung (R414)",
            2,
        ),
    ] {
        worst_moving = worst_moving.max(list_scroll(&wall, name, app)?);
    }
    worst_moving = worst_moving.max(app_opens(&wall, &out)?);
    println!(
        "motion-cost: worst frame priced {:.1} ms (the price runs high: device times owed)",
        f64::from(worst_moving) / 1000.0
    );
    Ok(())
}

/// An app opening out of Today, and one app switched to from another (the
/// user on the X51v, 2026-11-24): each step of the window growing (or
/// coming over from the right edge) priced as drawn, planes on as on the
/// device. The worst frame priced.
fn app_opens(wall: &[u8], out: &std::path::Path) -> Result<u32, String> {
    // The renderer's clock, ms: the opening in depth's place is by it
    // (`rp_draw::depth`), so it runs with the shell's here.
    static CLOCK: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1000);
    let mem = model::memory();
    let mut gpu = Mbx2dRenderer::new(
        Bus::new(mem.clone()),
        Mem(mem.clone()),
        Layout::X51V,
        || CLOCK.load(std::sync::atomic::Ordering::Relaxed),
        1,
    );
    gpu.set_pics(crate::emu::preview_pics());
    rp_today::show_gpu(&mut gpu, wall, |_| {}, &mut rp_today::WallScratch::new());
    let mut shell = rp_shell::Shell::new(rp_today::shell_fonts(), crate::emu::today_icons(), true);
    motion_look(&mut shell);
    shell.use_backdrops(true);
    shell.use_planes(true);
    shell.use_layers(true);
    shell.keep_lists(vec![0u32; rp_shell::SHOWN_WORDS].leak());
    // Today's list and picture kept as it is left, as the image keeps
    // them: the way back starts from them (R191; an app closing in depth
    // captures Today from them, R521).
    shell.keep_today_list(vec![0u32; rp_shell::LIST_WORDS].leak());
    crate::app_mockups::sample_week(&mut shell);
    crate::app_mockups::sample_tasks(&mut shell);
    shell.give_pics(crate::emu::preview_pics());
    let mut frame = Frame::new();
    let mut shown = None;
    let mut window = None;
    let mut now = 1000u32;
    let mut shot = 0;
    let mut draw = |shell: &mut rp_shell::Shell, gpu: &mut Mbx2dRenderer<Bus, Mem>, file: &str| {
        crate::emu::backdrop(gpu, shell, wall, None, &mut shown);
        shell.frame(&mut frame);
        // The window's backdrop as the image paints it (and its copy lit
        // for the glass).
        crate::emu::window_backdrop(gpu, &mem, shell, &frame, &mut window);
        if shell.take_left_today() {
            gpu.keep_shown();
        }
        if shell.take_from_kept() && !gpu.seed() {
            frame.damage(rp_draw::Rect::new(0, 0, 480, 640));
        }
        gpu.draw(&frame);
        while !gpu.poll() {}
        // The glass as the display mixes its planes (the opening in
        // depth is two of them: `rp_drv_mbx_display::scanout`, the model
        // the emulator matches), kept: the frames the owner is shown.
        let _ = gpu.depth_tick();
        let mut rgb = vec![0u8; 480 * 640 * 3];
        {
            let regs = &gpu.parts().0.regs;
            // (This rig never starts the panel's sync, which the model
            // takes for a dark screen.)
            let read = |o| {
                let on = u32::from(o == rp_drv_mbx_display::reg::DSCTRL) << 31;
                regs.reg(o) | on
            };
            rp_drv_mbx_display::scanout::compose(read, &mem.borrow(), &mut rgb);
        }
        let _ = std::fs::write(
            out.join(format!("{file}-{shot:02}.png")),
            crate::ui_preview::png_rgb(480, 640, &rgb),
        );
        shot += 1;
        (price(&gpu.last), gpu.last.blits)
    };
    for _ in 0..3 {
        shell.settle();
        draw(&mut shell, &mut gpu, "today");
    }
    let mut worst_all = 0;
    let report = |name: &str, frames: &[(u32, u32)]| {
        let worst = frames.iter().map(|f| f.0).max().unwrap_or(0);
        let sum: u32 = frames.iter().map(|f| f.0).sum();
        let line: Vec<String> = frames
            .iter()
            .map(|(us, b)| format!("{:.1}/{b}", f64::from(*us) / 1000.0))
            .collect();
        println!("{name}:");
        println!(
            "    {} frames, priced ms/blits: {}",
            frames.len(),
            line.join(", ")
        );
        println!(
            "    worst {:.1} ms, all {:.0} ms: {}",
            f64::from(worst) / 1000.0,
            f64::from(sum) / 1000.0,
            if worst <= crate::lookcheck::BUDGET_US {
                "inside the 33 ms rule"
            } else {
                "OVER the 33 ms rule"
            }
        );
        worst
    };
    for (k, name) in [
        "app open: Calendar out of Today",
        "app switch: Tasks over Calendar",
        "app close: Tasks back to Today",
    ]
    .into_iter()
    .enumerate()
    {
        if k == 0 {
            let c = rp_app_calendar::Calendar::new(&crate::app_mockups::CALS, 19_723);
            shell.open_program(Box::leak(Box::new(c)));
        } else if k == 1 {
            let mut t = rp_app_tasks::Tasks::new(&crate::app_mockups::LISTS);
            t.show(rp_app_tasks::View::Home);
            shell.open_program(Box::leak(Box::new(t)));
        } else {
            let _ = shell.input(Input::Key(rp_shell::Key::Home));
        }
        // A tick every 16 ms (the image's pace while something moves)
        // until the window is whole.
        let mut frames = Vec::new();
        for _ in 0..60 {
            now += 16;
            CLOCK.store(now, std::sync::atomic::Ordering::Relaxed);
            let _ = shell.tick(now);
            // (Its capture, steps and landing: R395, R521.)
            let open = shell.opening_app();
            frames.push(draw(
                &mut shell,
                &mut gpu,
                ["open-depth", "switch-depth", "close-depth"][k],
            ));
            if !open {
                break;
            }
        }
        worst_all = worst_all.max(report(name, &frames));
        for _ in 0..3 {
            now += 100;
            let _ = shell.tick(now);
            shell.settle();
            draw(&mut shell, &mut gpu, "settled");
        }
    }
    Ok(worst_all)
}

/// Contacts' list under the stylus (R414): sixty people, a drag up of
/// 300 px over ten moves, its lift flung, the fling's frames until it
/// stops; each priced. Drawn as the week strip is (the list's window
/// redrawn at its offset, the draw-list difference keeping the rest).
fn contacts_scroll(wall: &[u8]) -> Result<u32, String> {
    use rp_pim::store::{Kind, tag};
    let mem = model::memory();
    let mut gpu = Mbx2dRenderer::new(
        Bus::new(mem.clone()),
        Mem(mem.clone()),
        Layout::X51V,
        || 0,
        1,
    );
    gpu.set_pics(crate::emu::preview_pics());
    rp_today::show_gpu(&mut gpu, wall, |_| {}, &mut rp_today::WallScratch::new());
    let mut shell = rp_shell::Shell::new(rp_today::shell_fonts(), crate::emu::today_icons(), true);
    motion_look(&mut shell);
    shell.use_backdrops(true);
    shell.keep_lists(vec![0u32; rp_shell::SHOWN_WORDS].leak());
    crate::app_mockups::sample_week(&mut shell);
    if let Some(s) = shell.pim() {
        for k in 0..60u8 {
            let first = [b'A' + k % 26, b'a' + k / 26];
            // ten a letter: a letter's card taller than the window (R1152)
            let last = [b'A' + k / 10, b'k'];
            let _ = s.put(
                Kind::Contact,
                None,
                &[
                    (tag::FIRST, &first),
                    (tag::LAST, &last),
                    (tag::MOBILE, b"+12065550142"),
                    (tag::COMPANY, b"RetroPane Test"),
                ],
            );
        }
    }
    shell.give_pics(crate::emu::preview_pics());
    shell.open_program(Box::leak(Box::new(rp_app_contacts::Contacts::new())));
    let mut frame = Frame::new();
    let mut shown = None;
    let mut sorter = Sorter::new();
    let mut draw = |shell: &mut rp_shell::Shell, gpu: &mut Mbx2dRenderer<Bus, Mem>| {
        crate::emu::backdrop(gpu, shell, wall, None, &mut shown);
        shell.frame(&mut frame);
        gpu.draw(&frame);
        while !gpu.poll() {}
        detail(&gpu.last, &frame);
        (
            price(&gpu.last),
            gpu.last.blits,
            price_3d(&frame),
            sorter.sort(&frame),
        )
    };
    for _ in 0..3 {
        shell.settle();
        draw(&mut shell, &mut gpu);
    }
    let mut now = 1000u32;
    let mut frames = Vec::new();
    let mut steps = vec![Input::PenDown { x: 200, y: 500 }];
    steps.extend((1..=10).map(|k| Input::PenMove {
        x: 200,
        y: 500 - k * 30,
    }));
    steps.push(Input::PenUp { x: 200, y: 200 });
    for e in steps {
        let _ = shell.input(e);
        now += 16;
        let _ = shell.tick(now);
        frames.push(draw(&mut shell, &mut gpu));
    }
    for _ in 0..30 {
        now += 33;
        let _ = shell.tick(now);
        frames.push(draw(&mut shell, &mut gpu));
    }
    let line: Vec<String> = frames
        .iter()
        .filter(|(us, ..)| *us > 0)
        .map(|(us, b, ..)| format!("{:.1} ms/{b}", f64::from(*us) / 1000.0))
        .collect();
    let worst = frames.iter().map(|m| m.0).max().unwrap_or(0);
    println!("contacts: the list dragged up 300 px and flung (R414):");
    println!("    frames (priced ms / blits): {}", line.join(", "));
    println!(
        "    worst {:.1} ms: {}",
        f64::from(worst) / 1000.0,
        if worst <= crate::lookcheck::BUDGET_US {
            "inside the 33 ms rule"
        } else {
            "OVER the 33 ms rule"
        }
    );
    print_3d(&frames);
    Ok(worst)
}

/// Another app's list dragged and flung (R414), as Contacts' is priced:
/// 0 Tasks' Today list, 1 Notes' home, 2 Calendar's agenda.
fn list_scroll(wall: &[u8], name: &str, app: u8) -> Result<u32, String> {
    use rp_pim::store::{Kind, tag};
    let mem = model::memory();
    let mut gpu = Mbx2dRenderer::new(
        Bus::new(mem.clone()),
        Mem(mem.clone()),
        Layout::X51V,
        || 0,
        1,
    );
    gpu.set_pics(crate::emu::preview_pics());
    rp_today::show_gpu(&mut gpu, wall, |_| {}, &mut rp_today::WallScratch::new());
    let mut shell = rp_shell::Shell::new(rp_today::shell_fonts(), crate::emu::today_icons(), true);
    motion_look(&mut shell);
    shell.use_backdrops(true);
    shell.keep_lists(vec![0u32; rp_shell::SHOWN_WORDS].leak());
    crate::app_mockups::sample_week(&mut shell);
    let today = 19_723i32;
    if let Some(s) = shell.pim() {
        for k in 0..40u32 {
            let title = format!("Kit item {k}");
            match app {
                0 => {
                    let due = (today as u32).to_le_bytes();
                    let _ = s.put(
                        Kind::Task,
                        None,
                        &[(tag::TITLE, title.as_bytes()), (tag::DUE, &due)],
                    );
                }
                1 if k < 23 => {
                    let text = format!(
                        "Kit note {k}
A line of it
Another"
                    );
                    let _ = s.put(Kind::Note, None, &[(tag::TEXT, text.as_bytes())]);
                }
                2 => {
                    let at = (rp_pim::date::start_of(today + (k / 2) as i32) + 9 * 60 + k * 30)
                        .to_le_bytes();
                    let _ = s.put(
                        Kind::Appointment,
                        None,
                        &[
                            (tag::TITLE, title.as_bytes()),
                            (tag::START, &at),
                            (tag::MINUTES, &30u32.to_le_bytes()),
                        ],
                    );
                }
                _ => {}
            }
        }
    }
    shell.give_pics(crate::emu::preview_pics());
    match app {
        0 => {
            let mut t = rp_app_tasks::Tasks::new(&crate::app_mockups::LISTS);
            t.show(rp_app_tasks::View::List(None));
            shell.open_program(Box::leak(Box::new(t)));
        }
        1 => shell.open_program(Box::leak(Box::new(rp_app_notes::Notes::new(&[])))),
        _ => {
            let mut c = rp_app_calendar::Calendar::new(&crate::app_mockups::CALS, today);
            c.show(rp_app_calendar::View::Agenda);
            shell.open_program(Box::leak(Box::new(c)));
        }
    }
    let mut frame = Frame::new();
    let mut shown = None;
    let mut sorter = Sorter::new();
    let mut nth = 0;
    let mut was = vec![false; 480 * 640];
    let mut draw = |shell: &mut rp_shell::Shell, gpu: &mut Mbx2dRenderer<Bus, Mem>| {
        crate::emu::backdrop(gpu, shell, wall, None, &mut shown);
        shell.frame(&mut frame);
        if let Some(b) = shell.backdrop_key()
            && std::env::var_os("RP_PLANE_DIFF").is_some()
        {
            nth += 1;
            plane_diff(name, &frame, b, nth == 10, &mut was);
        }
        gpu.draw(&frame);
        while !gpu.poll() {}
        detail(&gpu.last, &frame);
        (
            price(&gpu.last),
            gpu.last.blits,
            price_3d(&frame),
            sorter.sort(&frame),
        )
    };
    for _ in 0..3 {
        shell.settle();
        draw(&mut shell, &mut gpu);
    }
    let mut now = 1000u32;
    let mut frames = Vec::new();
    let mut steps = vec![Input::PenDown { x: 200, y: 500 }];
    steps.extend((1..=10).map(|k| Input::PenMove {
        x: 200,
        y: 500 - k * 30,
    }));
    steps.push(Input::PenUp { x: 200, y: 200 });
    for e in steps {
        let _ = shell.input(e);
        now += 16;
        let _ = shell.tick(now);
        frames.push(draw(&mut shell, &mut gpu));
    }
    for _ in 0..30 {
        now += 33;
        let _ = shell.tick(now);
        frames.push(draw(&mut shell, &mut gpu));
    }
    let moving: Vec<&Priced> = frames.iter().filter(|(us, ..)| *us > 1000).collect();
    let line: Vec<String> = moving
        .iter()
        .map(|(us, b, ..)| format!("{:.1}/{b}", f64::from(*us) / 1000.0))
        .collect();
    let worst = frames.iter().map(|m| m.0).max().unwrap_or(0);
    let median = {
        let mut v: Vec<u32> = moving.iter().map(|m| m.0).collect();
        v.sort_unstable();
        v.get(v.len() / 2).copied().unwrap_or(0)
    };
    println!("{name}:");
    println!(
        "    {} moving frames, priced ms/blits: {}",
        moving.len(),
        line.join(", ")
    );
    println!(
        "    median {:.1} ms (~{} fps), worst {:.1} ms: {}",
        f64::from(median) / 1000.0,
        1_000_000u32.checked_div(median).unwrap_or(0),
        f64::from(worst) / 1000.0,
        if worst <= crate::lookcheck::BUDGET_US {
            "inside the 33 ms rule"
        } else {
            "OVER the 33 ms rule"
        }
    );
    print_3d(&frames);
    Ok(worst)
}

/// The moving frames' 3D-core price ([`price_3d`]): median and worst, low
/// and high.
fn print_3d(frames: &[Priced]) {
    let mut lo: Vec<u32> = frames
        .iter()
        .filter(|f| f.0 > 1000)
        .map(|f| f.2.0)
        .collect();
    let mut hi: Vec<u32> = frames
        .iter()
        .filter(|f| f.0 > 1000)
        .map(|f| f.2.1)
        .collect();
    lo.sort_unstable();
    hi.sort_unstable();
    let mid = |v: &[u32]| v.get(v.len() / 2).copied().unwrap_or(0);
    let ms = |us: u32| f64::from(us) / 1000.0;
    let fps = |us: u32| 1_000_000u32.checked_div(us).unwrap_or(0);
    println!(
        "    3D core instead (priced from run LIM, not built): median {:.1}-{:.1} ms (~{}-{} fps), worst {:.1}-{:.1} ms",
        ms(mid(&lo)),
        ms(mid(&hi)),
        fps(mid(&hi)),
        fps(mid(&lo)),
        ms(lo.last().copied().unwrap_or(0)),
        ms(hi.last().copied().unwrap_or(0)),
    );
    // Per-tile layers (R414 build step 1): each tile only the layers its
    // kind needs, unchanged empty tiles not listed.
    let sorted: Vec<&Kinds> = frames
        .iter()
        .filter(|f| f.0 > 1000)
        .filter_map(|f| f.3.as_ref())
        .collect();
    if sorted.is_empty() {
        println!("    per-tile layers: no moving list in these frames");
        return;
    }
    let mut sum = Kinds::default();
    for k in &sorted {
        sum.add(k);
    }
    let n = sorted.len() as u32;
    let mut lo: Vec<u32> = sorted.iter().map(|k| k.price().0).collect();
    let mut hi: Vec<u32> = sorted.iter().map(|k| k.price().1).collect();
    lo.sort_unstable();
    hi.sort_unstable();
    println!(
        "    tiles a frame (mean of {n}): opaque {}, flat glass {}, banded glass {}, content {}, bare {}, still (not listed) {}, under the glass's lit backdrop {}; outside the window {} px",
        sum.opaque / n,
        sum.flat / n,
        sum.banded / n,
        sum.content / n,
        sum.bare / n,
        sum.still / n,
        sum.lit / n,
        sum.outside_px / n,
    );
    println!(
        "    the built compose (rp_graphics::compose::eligible, its rows ready): {} of {n} frames by the 3D core{}",
        n - sum.by_2d,
        sum.why.map_or(String::new(), |w| format!(
            ", the rest by the 2D path ({w:?})"
        ))
    );
    let worst = hi.last().copied().unwrap_or(0);
    println!(
        "    3D core, per-tile layers (priced; built, host-tested, not run on the X51v): median {:.1}-{:.1} ms (~{}-{} fps), worst {:.1} ms: {}",
        ms(mid(&lo)),
        ms(mid(&hi)),
        fps(mid(&hi)),
        fps(mid(&lo)),
        ms(worst),
        if mid(&hi) <= 33_333 {
            "30 fps or better"
        } else {
            "UNDER 30 fps"
        }
    );
}

/// A moving frame: its 2D price (us), blits, the two-layer 3D price
/// ([`price_3d`]) and its list's tile kinds ([`Sorter::sort`]).
type Priced = (u32, u32, (u32, u32), Option<Kinds>);

/// R1094 (2026-12-24): Music's dial and its lyrics moved as the user moved
/// them, through the image's shell and the 2D engine's model, each screen
/// compared with the same frame drawn whole by a second renderer.
///
/// Iterate: the emulator's looks compare a picture with one kept by hand;
/// here the screen is its own reference, so any page can be walked through
/// hundreds of frames with nothing kept, in seconds.
#[cfg(test)]
mod stale {
    use super::*;

    struct Rig {
        gpu: Mbx2dRenderer<Bus, Mem>,
        mem: model::Shared,
        shown: Option<rp_weather::maplayers::Look>,
        window: Option<rp_app::aurora::Backdrop>,
    }

    impl Rig {
        fn new(wall: &[u8]) -> Self {
            let mem = model::memory();
            let mut gpu = Mbx2dRenderer::new(
                Bus::new(mem.clone()),
                Mem(mem.clone()),
                Layout::X51V,
                || 0,
                1,
            );
            gpu.set_pics(crate::emu::preview_pics());
            rp_today::show_gpu(&mut gpu, wall, |_| {}, &mut rp_today::WallScratch::new());
            Self {
                gpu,
                mem,
                shown: None,
                window: None,
            }
        }

        fn draw(&mut self, shell: &rp_shell::Shell, wall: &[u8], f: &Frame) -> Vec<u16> {
            crate::emu::backdrop(&mut self.gpu, shell, wall, None, &mut self.shown);
            crate::emu::window_backdrop(&mut self.gpu, &self.mem, shell, f, &mut self.window);
            self.gpu.draw(f);
            while !self.gpu.poll() {}
            let at = self.gpu.parts().0.regs.reg(rp_drv_mbx_display::reg::GSCADR);
            let base = ((at & 0x7F_FFFF) * 16) as usize;
            self.mem.borrow()[base..base + rp_mbx_render::SCREEN_BYTES]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|p| u16::from_le_bytes(*p))
                .collect()
        }
    }

    /// Every preview page, both looks, drawn by the 2D engine's model one
    /// after another through one renderer (its kept letters and pictures
    /// with it), each kept raw (565) in `RP_PAGES_OUT`: run before and after
    /// a change to how things are drawn, the two folders say which pages it
    /// changed and by how much (`tools/pages_same.py`).
    #[test]
    #[ignore = "writes 600 KB a page; run it by name with RP_PAGES_OUT"]
    fn every_page_by_the_model() {
        let out = std::path::PathBuf::from(std::env::var_os("RP_PAGES_OUT").expect("RP_PAGES_OUT"));
        std::fs::create_dir_all(&out).unwrap();
        let wall: Vec<u8> = (0..480 * 640u32)
            .flat_map(|i| (((i % 480 / 16) << 11 | (i / 480 / 12) << 5 | 12) as u16).to_le_bytes())
            .collect();
        let mut rig = Rig::new(&wall);
        let mut n = 0;
        for m in crate::app_mockups::mocks() {
            let mut s = Box::new(rp_shell::Shell::new(
                rp_today::shell_fonts(),
                crate::emu::today_icons(),
                true,
            ));
            (m.prepare)(&mut s);
            for k in 0..30 {
                let _ = s.tick(1_000 + k * 20);
                s.frame(&mut Frame::new());
            }
            s.redraw_all();
            let mut f = Box::new(Frame::new());
            s.frame(&mut f);
            f.damage(rp_draw::Rect::new(0, 0, 480, 640));
            let px = rig.draw(&s, &wall, &f);
            let raw: Vec<u8> = px.iter().flat_map(|p| p.to_le_bytes()).collect();
            std::fs::write(out.join(format!("{}.565", m.name)), raw).unwrap();
            n += 1;
        }
        println!("{n} pages in {}", out.display());
    }

    /// `app` open, `steps` played (an input, or a tick alone, and whether
    /// something of the shell's own is marked): every frame alike.
    fn walk(name: &str, app: impl rp_app::Program + 'static, steps: &[(Option<Input>, bool)]) {
        let wall = vec![0u8; 480 * 640 * 2];
        let (mut a, mut b) = (Rig::new(&wall), Rig::new(&wall));
        let mut shell =
            rp_shell::Shell::new(rp_today::shell_fonts(), crate::emu::today_icons(), true);
        shell.use_backdrops(true);
        shell.keep_lists(vec![0u32; rp_shell::SHOWN_WORDS].leak());
        shell.give_pics(crate::emu::preview_pics());
        shell.open_program(Box::leak(Box::new(app)));
        let mut f = Frame::new();
        let mut now = 1000u32;
        let (mut wrong, mut moved) = (0, 0);
        let mut last = Vec::new();
        let mut cost = Vec::new();
        for (k, (input, own)) in [(None, false); 40].iter().chain(steps).enumerate() {
            if let Some(i) = input {
                let _ = shell.input(*i);
            }
            now += 33;
            let _ = shell.tick(now);
            if *own {
                shell.set_battery(rp_shell::Battery {
                    mv: 3900,
                    level: 80 - (k % 3) as u8 * 20,
                    docked: false,
                });
            }
            if !shell.needs_frame() {
                continue;
            }
            shell.frame(&mut f);
            assert!(!f.overflowed(), "{name} {k}: the frame is full");
            let got = a.draw(&shell, &wall, &f);
            cost.push(super::price(&a.gpu.last));
            f.damage(rp_draw::Rect::new(0, 0, 480, 640));
            let want = b.draw(&shell, &wall, &f);
            if k < 40 {
                continue;
            }
            moved += u32::from(last != want);
            if k % 25 == 0 {
                let rgb: Vec<u8> = got.iter().flat_map(|p| crate::emu::shown_565(*p)).collect();
                let _ = std::fs::write(
                    format!("../target/stale-{}-{k}.png", name.replace(' ', "-")),
                    crate::ui_preview::png_rgb(480, 640, &rgb),
                );
            }
            last.clone_from(&want);
            let off: Vec<usize> = (0..got.len()).filter(|&i| got[i] != want[i]).collect();
            if !off.is_empty() {
                wrong += 1;
                let xs = off.iter().map(|i| i % 480);
                let ys = off.iter().map(|i| i / 480);
                println!(
                    "{name} step {k}: {} px stale, x {:?}..{:?}, y {:?}..{:?}",
                    off.len(),
                    xs.clone().min(),
                    xs.max(),
                    ys.clone().min(),
                    ys.max()
                );
            }
        }
        // (the mean, not the median: a drag's frames are of two kinds)
        let ms = |us: u32| f64::from(us) / 1000.0;
        println!(
            "{name}: {moved} frames changed the screen; priced {:.1} ms a frame, the worst {:.1}",
            ms(cost.iter().sum::<u32>() / cost.len() as u32),
            ms(cost.iter().copied().max().unwrap_or(0))
        );
        assert!(moved > 20, "{name}: it never moved");
        assert_eq!(wrong, 0, "{name}: frames with stale pixels");
    }

    fn music() -> rp_app_music::MusicApp {
        rp_app_music::MusicApp::new(rp_app::system::System::DEFAULT)
    }

    /// The Music app with its player answering each second, up to 60 ms
    /// late, as the X51v's does: without it the song stands still 1.5 s in.
    struct Sung {
        app: rp_app_music::MusicApp,
        next: u32,
    }

    impl rp_app::Program for Sung {
        fn title(&self) -> &'static str {
            self.app.title()
        }
        fn softkeys(&self) -> (&'static str, &'static str) {
            self.app.softkeys()
        }
        fn accent(&self) -> Option<rp_app::Argb> {
            self.app.accent()
        }
        fn over_wallpaper(&self) -> bool {
            self.app.over_wallpaper()
        }
        fn shows_radios(&self) -> bool {
            self.app.shows_radios()
        }
        fn quick(&self) -> bool {
            self.app.quick()
        }
        fn draw(&mut self, f: &mut Frame, cx: &rp_app::Ctx) {
            self.app.draw(f, cx);
        }
        fn event(&mut self, e: rp_app::Event, cx: &rp_app::Ctx) -> rp_app::Reply {
            if cx.ms >= self.next {
                let late = self.next / 1000 * 23 % 60;
                self.app
                    .show_music_sung(cx.ms.saturating_sub(1000 + late), cx.ms);
                self.next += 1000;
            }
            self.app.event(e, cx)
        }
    }

    #[test]
    fn the_dial_turned_leaves_nothing_old() {
        let page = b"T\t1900\t0\t50\t\nZ\thttp://a\tA\tLo-fi\t128K\t1\tradio:a\n\
            G\t0\tLo-fi\nG\t7\tJazz\nG\t30\tRock\nG\t33\tTalk\nG\t94\tFolk\n";
        for needle in [0, 30, 900] {
            let mut p = music();
            p.show_music_tuner(page, needle, &[]);
            let y = 300;
            let mut steps = Vec::new();
            for sweep in 0..4 {
                let x = |i: i32| (240 + if sweep % 2 == 0 { -i * 7 } else { i * 7 }) as u16;
                steps.push((Some(Input::PenDown { x: 240, y }), false));
                for i in 1..=30 {
                    steps.push((Some(Input::PenMove { x: x(i), y }), i % 5 == 0));
                }
                steps.push((Some(Input::PenUp { x: x(30), y }), false));
                steps.extend([(None, false); 40]);
            }
            walk(&format!("dial at {needle}"), p, &steps);
        }
    }

    #[test]
    fn the_lyrics_sung_leave_nothing_old() {
        const LIB: &[u8] = b"0|Blue Hour|Northwind|Harbor Lights|1|214\n";
        const PLAYER: &[u8] = b"P 0 0 214\nQ 0 \n";
        let mut lrc = String::new();
        for i in 0..60 {
            let words = [
                "short",
                "a longer line of made up words here",
                "middling words",
            ][i % 3];
            lrc += &format!("[00:{:02}.{:02}]{words} {i}\n", i / 2, i % 2 * 50);
        }
        let mut p = music();
        p.show_music_app(rp_app_music::Tab::Now, LIB, PLAYER);
        p.show_music_lyrics(
            b"Blue Hour\nNorthwind\nHarbor Lights\n0 - -\n",
            lrc.as_bytes(),
            true,
        );
        let steps: Vec<_> = (0..300).map(|k| (None, k % 7 == 0)).collect();
        walk("lyrics", Sung { app: p, next: 1000 }, &steps);
    }

    /// R1062: what one step of the lyrics' roll asks of the engine, and the
    /// letters it has to make: the lines' fading must draw with letters
    /// already made, or every step makes the page's again.
    #[test]
    fn a_step_of_the_lyrics_makes_few_letters() {
        const LIB: &[u8] = b"0|Blue Hour|Northwind|Harbor Lights|1|214\n";
        const PLAYER: &[u8] = b"P 0 0 214\nQ 0 \n";
        let mut lrc = String::new();
        for i in 0..40 {
            const WORDS: [&str; 11] = [
                "Morning on the water",
                "the harbor's half asleep",
                "Blue hour, hold the light",
                "before the day begins",
                "Gulls above the ferry lane",
                "a bell across the bay",
                "Quick, the kettle's jumping",
                "we never fixed that door",
                "You wave from every window",
                "x marks an evening's rest",
                "Zero left to pay for",
            ];
            let words = WORDS[i % WORDS.len()];
            lrc += &format!("[{:02}:{:02}.00]{words}\n", i * 4 / 60, i * 4 % 60);
        }
        let mut p = music();
        p.show_music_app(rp_app_music::Tab::Now, LIB, PLAYER);
        let words = b"Blue Hour\nNorthwind\nHarbor Lights\n0 - -\n";
        p.show_music_lyrics(words, lrc.as_bytes(), true);
        let wall = vec![0u8; 480 * 640 * 2];
        let mut a = Rig::new(&wall);
        let mut shell =
            rp_shell::Shell::new(rp_today::shell_fonts(), crate::emu::today_icons(), true);
        shell.use_backdrops(true);
        shell.keep_lists(vec![0u32; rp_shell::SHOWN_WORDS].leak());
        shell.give_pics(crate::emu::preview_pics());
        shell.open_program(Box::leak(Box::new(Sung { app: p, next: 1000 })));
        let mut f = Frame::new();
        let (mut n, mut worst, mut all) = (0u32, 0, [0u64; 5]);
        // letters made in each of the song's stretches of 6.4 s
        let mut made = [0u32; 5];
        let film = std::env::var_os("RP_LYRICS_FILM").map(std::path::PathBuf::from);
        for k in 0..2000u32 {
            let _ = shell.tick(1000 + k * 16);
            if !shell.needs_frame() {
                continue;
            }
            shell.frame(&mut f);
            let got = a.draw(&shell, &wall, &f);
            let s = a.gpu.last;
            made[(k / 400) as usize] += s.glyphs;
            if k < 400 {
                continue;
            }
            n += 1;
            worst = worst.max(s.glyphs);
            for (t, v) in all.iter_mut().zip([
                s.glyphs,
                s.atlases,
                price(&s),
                s.blits,
                s.px_text + s.px_blend + s.px_copy,
            ]) {
                *t += u64::from(v);
            }
            if let Some(d) = film.as_ref().filter(|_| k < 1100) {
                let rgb: Vec<u8> = got.iter().flat_map(|p| crate::emu::shown_565(*p)).collect();
                let png = crate::ui_preview::png_rgb(480, 640, &rgb);
                std::fs::write(d.join(format!("{k:04}.png")), png).unwrap();
            }
        }
        let [glyphs, atlases, us, blits, px] = all.map(|t| t / u64::from(n.max(1)));
        assert!(n > 60, "the page rolled in {n} frames");
        assert!(
            made[1..].iter().all(|&m| m < 160),
            "{made:?}: fading made letters"
        );
        println!(
            "lyrics: {n} frames in 25.6 s; letters made each 6.4 s {made:?}; a frame: {glyphs} letters made (worst {worst}), \
             {atlases} colors, {blits} blits, {px} px, priced {us} us"
        );
    }

    /// R1183: Now Playing with a song playing, its label turning and its
    /// eight meters moving: every frame the same as drawn whole, and its
    /// changed strips drawn together (178 blits a frame drawn apart).
    #[test]
    fn now_playings_meters_are_drawn_together_and_the_same_as_whole() {
        let wall = vec![0u8; 480 * 640 * 2];
        let (mut a, mut b) = (Rig::new(&wall), Rig::new(&wall));
        let mut shell =
            rp_shell::Shell::new(rp_today::shell_fonts(), crate::emu::today_icons(), true);
        shell.use_backdrops(true);
        shell.keep_lists(vec![0u32; rp_shell::SHOWN_WORDS].leak());
        shell.give_pics(crate::emu::preview_pics());
        let mut p = music();
        p.show_music_app(
            rp_app_music::Tab::Now,
            b"0|Blue Hour|Northwind|Harbor Lights|1|214\n1|Night Drive|Northwind|Harbor Lights|2|200\n",
            b"P 0 42 200 13579bdf 0 0 153\nQ 0 0001\n",
        );
        crate::app_mockups::open_music(&mut shell, p);
        let mut f = Frame::new();
        let (mut moved, mut most, mut px) = (0, 0, 0);
        for k in 0..160u32 {
            shell.set_levels(Some(0x1357_9BDF_u32.rotate_left(k % 8 * 4)));
            let _ = shell.tick(1000 + 33 * k);
            if !shell.needs_frame() {
                continue;
            }
            shell.frame(&mut f);
            let got = a.draw(&shell, &wall, &f);
            let l = a.gpu.last;
            f.damage(rp_draw::Rect::new(0, 0, 480, 640));
            let want = b.draw(&shell, &wall, &f);
            let off = got.iter().zip(&want).filter(|(a, b)| a != b).count();
            assert_eq!(off, 0, "step {k}: pixels unlike the whole frame's");
            if k >= 60 {
                moved += 1;
                most = most.max(l.blits);
                px = px.max(l.px_convert);
            }
        }
        println!("now playing: {moved} frames, at most {most} blits, {px} px");
        assert!(moved > 90, "it never moved: {moved}");
        assert!(most <= 110, "{most} blits");
        assert!(px < 20_000, "{px} px");
    }
}
