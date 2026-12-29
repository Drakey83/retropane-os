//! Every app's every page, drawn as the X51v draws it and looked at: each
//! word readable in both looks, and nothing dark or square outside a round
//! corner (tests only).
//!
//! Iterate (rule 0): a contrast checker compares the two colors a design
//! names, and a screenshot test compares today's picture with yesterday's,
//! wrong ones too. Here the real programs, hosted by the real shell with
//! sample records, are drawn and each is held to what a reader needs: the
//! words against the pixels round their strokes (`rp_gfx::readable`), and
//! the 2D engine's corners against the plain CPU renderer's. The shell's own
//! check (`every_word_reads_in_both_looks`) opened no app's page, and
//! Weather's faint grey words and kit 20's dark corners got past it
//! (R1140).

use std::collections::BTreeMap;

use rp_draw::{Cmd, Frame, Rect, Renderer};
use rp_mbx_render::model::{self, Bus, Mem};
use rp_mbx_render::{Layout, Mbx2dRenderer, SCREEN_BYTES};

/// Looks and layouts drawn for the pick and not picked, or drawn by a
/// mock-up's own code, by the start of their names: not what the X51v
/// shows, so not held. (Anything new is held until it is named here.)
const NOT_BUILT: [&str; 43] = [
    "backdrop-",
    "body-",
    "classic-",
    "film-a",
    "film-b",
    "film-c",
    "film-d",
    "games-s",
    "glass-",
    "look9-",
    "music-a1-",
    "music-a2-",
    "music-f1-",
    "music-f2-",
    "music-f3-",
    "music-m",
    "music-turn-",
    "music-w",
    "r397-",
    "r412-menu-",
    "r412-settings-page",
    "r468-",
    "r469-",
    "r476-",
    "r479-",
    "r558-",
    "r586-",
    "r663-",
    "r664-",
    "r665-",
    "r682-",
    "r805-",
    "r809-",
    "r811-a",
    "r811-b-",
    "r811-c-",
    "r813-",
    "r865",
    "r940-",
    "r1145-",
    "radio-f",
    "radio-h",
    "wireless-hero-",
];
/// The same, by their whole names (design_v3.rs's concept pages, whose
/// names start as real pages' do).
const CONCEPTS: [&str; 6] = [
    "v3-calculator",
    "v3-calendar",
    "v3-contacts",
    "v3-notes",
    "v3-notes-pen",
    "v3-tasks",
];

/// Words known to read too faintly, by screen, each with the least it may
/// read: one that gets worse is held again (R1173).
const WAITING: [(&str, &str, f64); 2] = [
    // 4.06:1 in the dark look over an all-white wallpaper: the section
    // names' glow as the user picked it (B, R1191), and STATUS as the
    // rest
    ("ring-8-system", "STATUS", 4.0),
    // 4.16:1 where a streak crosses it; its green is as pale as it goes
    ("v", "SHOWN", 4.1),
];

/// Each built screen in turn, still, with its name, its picture store as a
/// fresh start has it. One store for all of them ran out within a few
/// pages, and a page without its pictures isn't the page the X51v shows:
/// Contacts' chooser had no picture chosen, and the black word on that
/// one's dark badge was never measured (R1173).
fn screens(look: impl FnMut(&str, &rp_shell::Shell, &Frame)) {
    screens_of(|_| true, look);
}

/// [`screens`], only those whose name is `wanted`.
fn screens_of(wanted: impl Fn(&str) -> bool, look: impl FnMut(&str, &rp_shell::Shell, &Frame)) {
    screens_in(false, wanted, look);
}

/// [`screens_of`]; `full`, with not one picture's slot to be had: every
/// program kept open and holding its own (a page then draws what it can
/// without).
fn screens_in(
    full: bool,
    wanted: impl Fn(&str) -> bool,
    mut look: impl FnMut(&str, &rp_shell::Shell, &Frame),
) {
    let mut icons = crate::emu::today_icons();
    let pics = crate::emu::preview_pics();
    let mut fresh: Vec<_> = pics.held().collect();
    let only = std::env::var("RP_PREVIEW_ONLY").unwrap_or_default();
    let grid = rp_shell::glass::make(Box::leak(Box::new(rp_shell::glass::Grid {
        sets: [rp_shell::glass::NO_SET; rp_shell::glass::GRID],
        glows: rp_shell::glass::NO_GLOWS,
    })));
    for m in crate::app_mockups::mocks() {
        let concept = CONCEPTS.contains(&m.name.trim_end_matches("-dark"));
        if concept
            || NOT_BUILT.iter().any(|n| m.name.starts_with(n))
            || !m.name.contains(&only)
            || !wanted(m.name)
        {
            continue;
        }
        // what the last page left is given back, its program's and the
        // shell's own; the icons stay (made again for every page they took
        // most of twenty minutes)
        let left: Vec<_> = pics.held().filter(|p| !fresh.contains(p)).collect();
        for p in left {
            pics.free(p);
        }
        if pics.used() != fresh.len() {
            icons = crate::emu::today_icons();
            fresh = pics.held().collect();
        }
        let mut s = Box::new(rp_shell::Shell::new(rp_today::shell_fonts(), icons, true));
        rp_today::keep_graph(&mut s, pics, &mut None);
        s.use_backdrops(true);
        // (the shell's side of the wall and the programs', these under a
        // number no program has, so none is ever given up)
        for owner in [0, u8::MAX] {
            pics.set_owner(owner);
            while full && pics.alloc(1, 1).is_some() {}
        }
        pics.set_owner(0);
        assert!(!full || pics.used() == pics.slots(), "a slot left free");
        (m.prepare)(&mut s);
        // `RP_GLASS=<0 to 100>`: the page at that Transparency, the shell
        // told of a wallpaper with black and white in it (R901)
        if let Some(glass) = std::env::var("RP_GLASS").ok().and_then(|g| g.parse().ok()) {
            use rp_weather::settings::Appearance;
            let light = s.light();
            s.give_glass(Some(grid));
            let sys = rp_app::system::System {
                glass,
                ..s.system()
            };
            s.set_system(sys);
            s.set_appearance(if light {
                Appearance::Light
            } else {
                Appearance::Dark
            });
            s.set_wall((sys.wall_hue, (0, 255)));
        }
        rp_app::kit::set_plain(true);
        for k in 0..30 {
            s.tick(1_000 + k * 20);
            s.frame(&mut Frame::new());
        }
        s.redraw_all();
        let mut f = Box::new(Frame::new());
        s.frame(&mut f);
        look(m.name, &s, &f);
        // then each screenful further down (R1191: PLAYS TO under the
        // Videos card was black on black, and no page was ever scrolled)
        let base = m.name.trim_end_matches("-dark");
        let (mut now, mut at) = (2_000, f.moving());
        for k in 1..SCREENFULS {
            if at.is_none() {
                break;
            }
            drag_up(&mut s, &mut now);
            s.redraw_all();
            f.clear();
            s.frame(&mut f);
            if f.moving() == at {
                break;
            }
            at = f.moving();
            look(
                &format!("{base}, scrolled {k}{}", &m.name[base.len()..]),
                &s,
                &f,
            );
        }
    }
}

/// How far down a page is looked at (a list of hundreds repeats itself).
const SCREENFULS: u32 = 5;

/// A finger up most of the screen, held still before it lifts (no fling).
fn drag_up(s: &mut rp_shell::Shell, now: &mut u32) {
    let mut step = |s: &mut rp_shell::Shell, input: Option<rp_shell::Input>| {
        *now += 20;
        s.tick(*now);
        if let Some(i) = input {
            s.input(i);
        }
        s.frame(&mut Frame::new());
    };
    step(s, Some(rp_shell::Input::PenDown { x: 240, y: 500 }));
    for k in 1..=10 {
        step(
            s,
            Some(rp_shell::Input::PenMove {
                x: 240,
                y: 500 - 34 * k,
            }),
        );
    }
    for _ in 0..15 {
        step(s, Some(rp_shell::Input::PenMove { x: 240, y: 160 }));
    }
    step(s, Some(rp_shell::Input::PenUp { x: 240, y: 160 }));
    for _ in 0..30 {
        step(s, None);
    }
}

/// The window's painted backdrop, made again only for another.
#[derive(Default)]
struct Behind(Option<rp_app::aurora::Backdrop>, Vec<u16>);

impl Behind {
    fn of(&mut self, s: &rp_shell::Shell, f: &Frame) -> Option<&[u16]> {
        let want = s.backdrop_key().filter(|_| f.floor_picture())?;
        if self.0 != Some(want) {
            self.1.clear();
            rp_app::aurora::rows(want, |_, row| self.1.extend_from_slice(row));
            self.0 = Some(want);
        }
        Some(&self.1)
    }
}

/// The 2D engine over a wallpaper of one color: what lies behind Today's
/// words, and those of everything that opens over it (R1173).
pub(crate) struct Engine {
    gpu: Mbx2dRenderer<Bus, Mem>,
    mem: model::Shared,
    wall: rp_draw::Argb,
    /// The streaks its blur is lit with.
    lit: Option<rp_draw::frost::Streaks>,
    /// The window round the radar's map, as it is painted in the wallpaper.
    round: Option<rp_app::aurora::Backdrop>,
}

impl Engine {
    pub(crate) fn over(wall: rp_draw::Argb) -> Self {
        let mem = model::memory();
        let bus = Bus::emulator(mem.clone());
        let mut gpu = Mbx2dRenderer::new(bus, Mem(mem.clone()), Layout::X51V, || 0, 1);
        gpu.set_pics(crate::emu::preview_pics());
        for y in 0..640 {
            gpu.wallpaper_row(y, &[wall; 480]);
        }
        gpu.show(|_| {});
        Self {
            gpu,
            mem,
            wall,
            lit: None,
            round: None,
        }
    }

    /// The radar's page: its window's backdrop above and below the map, by
    /// the X51v's own code (`None`: the wallpaper there again). Without it
    /// the page's tabs were measured on a wallpaper they never lie on, and
    /// failed (R1228).
    fn window(&mut self, round: Option<rp_app::aurora::Backdrop>) {
        if self.round == round {
            return;
        }
        for y in 0..640 {
            self.gpu.wallpaper_row(y, &[self.wall; 480]);
        }
        rp_today::show_window(&mut self.gpu, round);
        self.round = round;
    }

    /// The screen it makes of `f`.
    pub(crate) fn screen(&mut self, f: &Frame) -> Vec<rp_draw::Argb> {
        let look = f.streak_look();
        if self.lit != Some(look) {
            let small = [self.wall & 0xFF_FFFF; rp_draw::frost::WORDS];
            let mut row = [0; 480];
            for y in 0..640 {
                rp_draw::frost::row(&small, y, Some(look), &mut row);
                self.gpu.frost_row(y as u16, &row);
            }
            self.lit = Some(look);
        }
        self.gpu.wallpaper_changed();
        self.gpu.draw(f);
        while !self.gpu.poll() {}
        shown(&mut self.gpu, &self.mem)
    }
}

/// The screen the engine shows.
fn shown(gpu: &mut Mbx2dRenderer<Bus, Mem>, mem: &model::Shared) -> Vec<rp_draw::Argb> {
    let at = gpu.parts().0.regs.reg(rp_drv_mbx_display::reg::GSCADR);
    let base = ((at & 0x7F_FFFF) * 16) as usize;
    mem.borrow()[base..base + SCREEN_BYTES]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| model::widen(u16::from_le_bytes(*p)))
        .collect()
}

#[test]
fn every_word_of_every_app_reads_in_both_looks() {
    let mut behind = Behind::default();
    let mut engines = rp_gfx::readable::ANY_WALL.map(Engine::over);
    // each faint word once, with the screens that show it
    let mut bad: BTreeMap<String, (String, Vec<String>)> = BTreeMap::new();
    let (mut words, mut pages) = (0, 0);
    // `RP_WORDS=<file>`: every word measured, to look through
    let mut list = std::env::var_os("RP_WORDS").map(|p| std::fs::File::create(p).expect("a file"));
    screens(|name, s, f| {
        let pics = Some(crate::emu::preview_pics());
        // (a window's page on its painted backdrop, which the CPU renderer
        // draws as the engine does; all else on the engine's own pixels)
        let mut all = if let Some(back) = behind.of(s, f) {
            rp_gfx::readable::words(
                f,
                pics,
                Some(back),
                &|_, _| rp_gfx::readable::ANY_WALL,
                s.graph(),
                &rp_shell::is_word,
                false,
            )
        } else {
            let mut draw = |bare: &Frame, wall| {
                let e = engines.iter_mut().find(|e| e.wall == wall);
                let e = e.expect("a wall it has");
                e.window(s.radar_window());
                e.screen(bare)
            };
            rp_gfx::readable::words_over(f, &mut draw, s.graph(), &rp_shell::is_word, false)
        };
        all.retain(|w| {
            !WAITING.iter().any(|(n, t, least)| {
                name.starts_with(n) && w.text.contains(t) && w.contrast >= *least
            })
        });
        pages += 1;
        for w in all {
            words += 1;
            if let Some(f) = &mut list {
                use std::io::Write;
                let _ = writeln!(
                    f,
                    "{name}\t{}\t{:08X}\t{:?}\t{:.2}\t{}\t{:08X}",
                    w.text, w.color, w.at, w.contrast, w.need, w.under.0
                );
            }
            if w.faint() {
                bad.entry(format!("{:?} {:08X}", w.text, w.color))
                    .or_insert_with(|| (w.said(), Vec::new()))
                    .1
                    .push(name.to_string());
            }
        }
    });
    assert!(
        words > 2_000 || std::env::var_os("RP_PREVIEW_ONLY").is_some(),
        "only {words} words on {pages} pages"
    );
    let said: Vec<_> = bad
        .values()
        .map(|(w, at)| format!("{w}: {} pages, {}", at.len(), at[0]))
        .collect();
    assert!(
        bad.is_empty(),
        "{} of {words} words on {pages} pages below WCAG AA:\n{}",
        bad.len(),
        said.join("\n")
    );
}

/// The user on kit 20 (2026-12-25). Outside each pane's curve the 2D
/// engine shows what the CPU renderer does, which writes nothing there;
/// and no square is laid the size of a pane under it, which would show
/// past its corners in both.
#[test]
fn nothing_square_shows_past_a_round_corner() {
    const W: usize = 480;
    let mem = model::memory();
    let mut gpu = Mbx2dRenderer::new(
        Bus::emulator(mem.clone()),
        Mem(mem.clone()),
        Layout::X51V,
        || 0,
        1,
    );
    gpu.set_pics(crate::emu::preview_pics());
    // The wallpaper red, its blur green: neither is ever a page's.
    for y in 0..640 {
        gpu.wallpaper_row(y, &[0xFFF8_0000; W]);
        gpu.frost_row(y, &[0x07E0; W]);
    }
    gpu.show(|_| {});
    let mut painted = None;
    // `RP_COST=<file>`: what each screen drawn whole costs the engine
    let mut cost = std::env::var_os("RP_COST").map(|p| std::fs::File::create(p).expect("a file"));
    let (mut bad, mut panes, mut seen) = (Vec::new(), 0, 0);
    let mut behind = Behind::default();
    screens(|name, s, f| {
        let all: Vec<(Cmd, Rect)> = f.cmds_clipped().map(|(c, clip)| (*c, clip)).collect();
        // the panes' pixels outside their curves that nothing laid over the
        // pane covers (what is laid inside one is no excuse: until
        // 2026-12-26 it was, and Music's square ends passed)
        let mut out: Vec<(Rect, u16, u16)> = Vec::new();
        for (i, &(ref c, clip)) in all.iter().enumerate() {
            let Cmd::Panel { r, art, cut, left } = *c else {
                continue;
            };
            panes += 1;
            if let Some(&(Cmd::Fill { r: q, color } | Cmd::Tint { r: q, color }, _)) =
                i.checked_sub(1).and_then(|k| all.get(k))
                && q == r
                && color >> 24 >= 0x40
            {
                bad.push(format!("{name}: a square {color:08X} under the pane {r:?}"));
            }
            rp_draw::panel_cmds(r, art, cut, left, |p| {
                let Cmd::Image { x, y, img } = p else {
                    return;
                };
                for (k, _) in img.px.iter().enumerate().filter(|(_, p)| **p >> 24 == 0) {
                    let (dx, dy) = (
                        (k % usize::from(img.w)) as u16,
                        (k / usize::from(img.w)) as u16,
                    );
                    let at = Rect::new(x.wrapping_add(dx), y + dy, 1, 1);
                    if at.intersect(&clip) == at
                        && !all[i + 1..].iter().any(|(d, dc)| {
                            let b = d.bounds(f);
                            !matches!(d, Cmd::Clip { .. } | Cmd::Moving { .. })
                                && !within(&b, &r)
                                && !b.intersect(dc).intersect(&at).is_empty()
                        })
                    {
                        out.push((r, at.x, at.y));
                    }
                }
            });
        }
        crate::emu::window_backdrop(&mut gpu, &mem, s, f, &mut painted);
        gpu.draw(f);
        while !gpu.poll() {}
        if let Some(f) = &mut cost {
            use std::io::Write;
            let n = gpu.last;
            let _ = writeln!(
                f,
                "{name}\t{}\t{}\t{}\t{}\t{}\t{}",
                crate::motion_cost::price(&n),
                all.len(),
                n.words,
                n.blits,
                n.px_copy,
                n.px_blend
            );
        }
        // Where another pane's corner lies the reference isn't one: it
        // lights the backdrop whole under a corner pixel however clear.
        let corner = |x: u16, y: u16, not: Rect| {
            all.iter().any(|(c, _)| match *c {
                Cmd::Panel { r, art, .. } if r != not && art.frost => {
                    let k = art.radius;
                    x >= r.x
                        && x < r.right()
                        && y >= r.y
                        && y < r.bottom()
                        && (x < r.x + k || x + k >= r.right())
                        && (y < r.y + k || y + k >= r.bottom())
                }
                _ => false,
            })
        };
        out.retain(|&(r, x, y)| !corner(x, y, r));
        // (over Today the panes read the wallpaper's blur, which the CPU
        // renderer has not: the windows' pages, whose panes read their lit
        // backdrop in both)
        let Some(back) = behind.of(s, f) else {
            return;
        };
        let got = shown(&mut gpu, &mem);
        let (mut px, mut plane) = (vec![0; W * 640], vec![0u8; W * 640 * 4]);
        let mut cpu = rp_gfx::render::CpuRenderer::new(
            rp_gfx::layer::Layer::new(&mut px, 480, 640, W).expect("a layer"),
            &mut plane,
            W * 4,
            rp_gfx::layer::PlaneFormat::Argb8888,
        );
        cpu.set_pics(crate::emu::preview_pics());
        cpu.set_floor_picture(Some(back));
        cpu.draw(f);
        let want = cpu.plane();
        let off = |x: u16, y: u16| -> Option<[i32; 3]> {
            let k = usize::from(y) * W + usize::from(x);
            let w = u32::from_le_bytes(want[4 * k..4 * k + 4].try_into().expect("a pixel"));
            (w >> 24 == 0xFF)
                .then(|| [16, 8, 0].map(|c| (got[k] >> c & 0xFF) as i32 - (w >> c & 0xFF) as i32))
        };
        for &(r, x, y) in &out {
            let Some(here) = off(x, y) else {
                continue;
            };
            seen += 1;
            // (the screen's 16 bits and its dither: under two steps)
            if here.iter().all(|d| d.abs() <= 16) {
                continue;
            }
            // The two renderers read a sheet's glass differently (the
            // engine its lit backdrop's blur): not the corner's doing when
            // the pixel beside the pane, which it never writes, is off alike.
            let beside = if x < r.x + r.w / 2 {
                r.x.checked_sub(1)
            } else {
                Some(r.right()).filter(|&b| usize::from(b) < W)
            };
            let there = beside.and_then(|b| off(b, y)).unwrap_or_default();
            if here.iter().zip(there).any(|(a, b)| (a - b).abs() > 16) {
                let at = Rect::new(x, y, 1, 1);
                let under: Vec<String> = all
                    .iter()
                    .filter(|(d, dc)| !d.bounds(f).intersect(dc).intersect(&at).is_empty())
                    .map(|(d, _)| format!("{d:?}").chars().take(90).collect())
                    .collect();
                bad.push(format!(
                    "{name}: past {r:?} at ({x}, {y}): off by {here:?}, beside it {there:?}: {under:#?}"
                ));
                break;
            }
        }
    });
    assert!(
        panes > 500 && seen > 1_000 || std::env::var_os("RP_PREVIEW_ONLY").is_some(),
        "only {panes} panes, {seen} pixels"
    );
    println!("{panes} panes, {seen} pixels past their corners");
    bad.dedup();
    assert!(bad.is_empty(), "{}:\n{}", bad.len(), bad.join("\n"));
}

/// Whether what is drawn in `b` is laid inside the pane `r` (a coverage
/// picture's words may end up to 8 pixels past it, clear).
fn within(b: &Rect, r: &Rect) -> bool {
    !b.is_empty() && b.intersect(&Rect::new(r.x, r.y, r.w + 8, r.h)) == *b
}

/// How much of `c` lies on pixel (`x`, `y`) of `f`: its alpha there, 0 for
/// none (words are never a corner's trouble).
fn laid(f: &Frame, c: &Cmd, x: u16, y: u16) -> u32 {
    if c.bounds(f).intersect(&Rect::new(x, y, 1, 1)).is_empty() {
        return 0;
    }
    let pics = crate::emu::preview_pics();
    let row = |top: i16| (i32::from(y) - i32::from(top)) as usize;
    match *c {
        Cmd::Fill { color, .. } | Cmd::Tint { color, .. } => color >> 24,
        Cmd::HGradient { left, right, .. } => (left >> 24).max(right >> 24),
        Cmd::Pic16 { .. } => 255,
        Cmd::Pic { x: l, y: top, pic } => pics
            .read(pic, |px| {
                px[row(top) * usize::from(pic.w) + usize::from(x - l)] >> 24
            })
            .unwrap_or(0),
        Cmd::Cover {
            x: l, y: top, pic, ..
        } => pics
            .read(pic, |px| {
                let k = usize::from(x - l);
                let b = px[row(top) * usize::from(pic.w) + k / 8].to_le_bytes()[k % 8 / 2];
                let n = if k.is_multiple_of(2) { b >> 4 } else { b & 15 };
                u32::from(n) * 17
            })
            .unwrap_or(0),
        _ => 0,
    }
}

/// The user on kit 20's corners again, seen on kit 22's drawings
/// (2026-12-26): in the light look Music's player card and tabs showed the
/// square ends of the dark laid inside their round rim. The check above
/// passed them: it leaves out a pixel something is drawn on later, and the
/// two renderers draw a square alike. So here what is laid inside a pane,
/// after it, is held to the pane's own curve: nothing of it on a pixel
/// where the pane's corner is clear. In both looks, whatever the backdrop:
/// the dark look hides the same square.
#[test]
fn nothing_laid_in_a_pane_stands_past_its_round_corners() {
    let mut bad: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let (mut panes, mut most) = (0, (0, String::new()));
    screens(|name, _, f| {
        let all: Vec<(Cmd, Rect)> = f.cmds_clipped().map(|(c, clip)| (*c, clip)).collect();
        if all.len() > most.0 {
            most = (all.len(), name.to_string());
        }
        if f.overflowed() {
            bad.entry("more drawn than a frame holds".into())
                .or_default()
                .push(name.to_string());
        }
        // (the pick B, R487: nothing cuts the wallpaper through a pane's
        // glass; a gradient may, as the user saw it)
        for (i, (c, clip)) in all.iter().enumerate() {
            if let Cmd::Fill { r, color } = c
                && rp_draw::shows_through(*color)
                && all[..i].iter().any(|(p, pc)| {
                    matches!(p, Cmd::Panel { r: p, .. }
                        if !p.intersect(pc).intersect(r).intersect(clip).is_empty())
                })
            {
                bad.entry(format!("the wallpaper through a pane: {c:?}"))
                    .or_default()
                    .push(name.to_string());
            }
        }
        for (i, &(ref c, clip)) in all.iter().enumerate() {
            let Cmd::Panel { r, art, cut, left } = *c else {
                continue;
            };
            panes += 1;
            let after = &all[i + 1..];
            let inside: Vec<usize> = (0..after.len())
                .filter(|&k| within(&after[k].0.bounds(f), &r))
                .collect();
            rp_draw::panel_cmds(r, art, cut, left, |p| {
                let Cmd::Image { x, y, img } = p else {
                    return;
                };
                for (k, _) in img.px.iter().enumerate().filter(|(_, p)| **p >> 24 == 0) {
                    let at = Rect::new(
                        x.wrapping_add((k % usize::from(img.w)) as u16),
                        y + (k / usize::from(img.w)) as u16,
                        1,
                        1,
                    );
                    if at.intersect(&clip) != at {
                        continue;
                    }
                    for &k in &inside {
                        let (d, dc) = &after[k];
                        // (a sheet or a menu laid over the page hides it)
                        let hidden = after[k + 1..].iter().any(|(e, ec)| {
                            let b = e.bounds(f);
                            matches!(e, Cmd::Panel { .. } | Cmd::Fill { .. })
                                && b.intersect(&r) != b
                                && !b.intersect(ec).intersect(&at).is_empty()
                        });
                        let a = laid(f, d, at.x, at.y);
                        if a >= 16 && !at.intersect(dc).is_empty() && !hidden {
                            let what: String = format!("{d:?}").chars().take(110).collect();
                            let on = bad.entry(format!("{what} in the pane {r:?}")).or_default();
                            if on.last().is_none_or(|n| n != name) {
                                on.push(name.to_string());
                            }
                        }
                    }
                }
            });
        }
    });
    println!(
        "{panes} panes; the fullest page {} with {} commands",
        most.1, most.0
    );
    let said: Vec<_> = bad
        .iter()
        .map(|(w, at)| format!("{w}: {} pages: {}", at.len(), at.join(" ")))
        .collect();
    assert!(
        panes > 500 || std::env::var_os("RP_PREVIEW_ONLY").is_some(),
        "only {panes} panes"
    );
    assert!(bad.is_empty(), "{}:\n{}", bad.len(), said.join("\n"));
}

/// The pages compared below: a card's large picture, a wallpaper behind
/// its settings, a chosen photo, a cover under the volume card.
const HIDING: [&str; 6] = [
    "videos-card-0",
    "videos-card-0-dark",
    "settings-app-background-dark",
    "v2-contacts-picture",
    "v2-contacts-picture-dark",
    "music-radio-over-card-song",
];

/// Every page drawn with what lies under solid pictures left out and with
/// it drawn: the same pixels, and no page dearer (R1111, the floor of 30
/// fps; the rule is every page's, not only the Videos card's). The second
/// drawing of each is compared: the first loads its pictures. The pages of
/// [`HIDING`], one of each kind the rule changes; with `RP_ALL_PAGES` set
/// every page (888, 22 minutes; 2026-12-26: 42 have a 16-bit picture, 38
/// cheaper by up to 9 ms, none dearer).
#[test]
fn hiding_under_solid_pictures_changes_no_page_and_makes_none_dearer() {
    let rig = |solids: bool| {
        let mem = model::memory();
        let mut gpu = Mbx2dRenderer::new(
            Bus::emulator(mem.clone()),
            Mem(mem.clone()),
            Layout::X51V,
            || 0,
            1,
        );
        gpu.solids = solids;
        gpu.set_pics(crate::emu::preview_pics());
        for y in 0..640u16 {
            let c = 0xFF00_0000 | u32::from(y / 3) << 16 | 0x4020;
            gpu.wallpaper_row(y, &[c; 480]);
            gpu.frost_row(y, &[0x4208; 480]);
        }
        gpu.show(|_| {});
        (gpu, mem, None)
    };
    let mut rigs = [rig(true), rig(false)];
    let (mut n, mut solid, mut bad, mut changed) = (0, 0, Vec::new(), Vec::new());
    let all = std::env::var_os("RP_ALL_PAGES").is_some();
    screens_of(
        |n| all || HIDING.contains(&n),
        |name, s, f| {
            // (a page scrolled down is not one of those named)
            if !all && !HIDING.contains(&name) {
                return;
            }
            n += 1;
            // (without one, the renderer draws as it did: nothing to compare)
            if !f.cmds().any(|c| matches!(c, Cmd::Pic16 { .. })) {
                return;
            }
            solid += 1;
            let mut got = Vec::new();
            for (gpu, mem, painted) in &mut rigs {
                crate::emu::window_backdrop(gpu, mem, s, f, painted);
                for _ in 0..2 {
                    gpu.draw(f);
                    while !gpu.poll() {}
                }
                let at = gpu.parts().0.regs.reg(rp_drv_mbx_display::reg::GSCADR);
                let base = ((at & 0x7F_FFFF) * 16) as usize;
                let px = mem.borrow()[base..base + SCREEN_BYTES].to_vec();
                got.push((px, gpu.last.blits, crate::motion_cost::price(&gpu.last)));
            }
            let (with, without) = (&got[0], &got[1]);
            if with.0 != without.0 {
                let px = |b: &[u8], i: usize| u16::from_le_bytes([b[2 * i], b[2 * i + 1]]);
                let off: Vec<usize> = (0..480 * 640)
                    .filter(|&i| px(&with.0, i) != px(&without.0, i))
                    .collect();
                let i = off[0];
                bad.push(format!(
                    "{name}: {} pixels, the first ({}, {}): {:04x}, was {:04x}; rows {} to {}",
                    off.len(),
                    i % 480,
                    i / 480,
                    px(&with.0, i),
                    px(&without.0, i),
                    i / 480,
                    off[off.len() - 1] / 480
                ));
            }
            if with.2 > without.2 {
                bad.push(format!("{name}: {} us, was {}", with.2, without.2));
            }
            if (with.1, with.2) != (without.1, without.2) {
                changed.push(format!(
                    "{name}: blits {} -> {}, {} -> {} us",
                    without.1, with.1, without.2, with.2
                ));
            }
        },
    );
    assert!(
        all || solid as usize == HIDING.len(),
        "{solid} of {HIDING:?}"
    );
    println!(
        "{n} pages, {solid} with a 16-bit picture, {} drawn with other work:",
        changed.len()
    );
    println!("{}", changed.join("\n"));
    assert!(bad.is_empty(), "{}:\n{}", bad.len(), bad.join("\n"));
}

/// Music's pages, Radio's and Home's say every word with no picture's slot
/// to be had, within a frame's commands. (Now Playing had a plain card
/// then, with no times, no LYRICS key and no stars.)
#[test]
fn a_music_page_says_every_word_with_no_room_for_a_picture() {
    let said = |full| {
        let mut all = BTreeMap::new();
        let wanted = |n: &str| n.contains("music") || n.contains("radio") || n.contains("ring-");
        screens_in(full, wanted, |name, _, f| {
            assert!(!f.overflowed(), "{name}: past a frame's commands");
            let mut t: Vec<String> = f
                .cmds()
                .filter_map(|c| match c {
                    Cmd::Text { text, .. } => Some(f.text_of(*text)),
                    _ => None,
                })
                .map(|t| String::from_utf8_lossy(t).into_owned())
                .collect();
            t.sort();
            all.insert(name.to_string(), t);
        });
        all
    };
    let (with, without) = (said(false), said(true));
    assert!(with.len() > 20 || std::env::var_os("RP_PREVIEW_ONLY").is_some());
    let mut lost = Vec::new();
    for (name, words) in &with {
        let mut left = without.get(name).cloned().unwrap_or_default();
        let mut gone = Vec::new();
        for w in words {
            match left.iter().position(|l| l == w) {
                Some(k) => {
                    left.remove(k);
                }
                None => gone.push(w),
            }
        }
        if !gone.is_empty() {
            lost.push(format!("{name}: {gone:?}"));
        }
    }
    assert!(
        lost.is_empty(),
        "{} pages:\n{}",
        lost.len(),
        lost.join("\n")
    );
}

/// No page at rest is left empty over its more-below key (R809) or under it:
/// what lies between the list's last card, the key and what stands under the
/// list is never more than a row. Notes' home was one sheet and an empty
/// page, its two columns' cards of all heights (found 2026-12-26).
#[test]
fn a_page_at_rest_is_full_down_to_its_more_below_key() {
    /// A row, the tallest thing kept whole (`Frame::list_rest`).
    const ROW: u16 = 132;
    let mut bad = BTreeMap::new();
    let mut keys = 0;
    screens(|name, _, f| {
        let cmds: Vec<_> = f.cmds().copied().collect();
        let Some(open) = cmds
            .iter()
            .position(|c| matches!(c, rp_draw::Cmd::Moving { .. }))
        else {
            return;
        };
        let rp_draw::Cmd::Moving { r: win, .. } = cmds[open] else {
            return;
        };
        // the key: 30 rows of glass, two under the window's end
        let Some(key) = cmds[open..].iter().position(|c| {
            let b = c.bounds(f);
            matches!(c, rp_draw::Cmd::Panel { .. }) && b.h == 30 && b.y == win.bottom() + 2
        }) else {
            return;
        };
        keys += 1;
        let close = cmds[open + 1..]
            .iter()
            .position(|c| matches!(c, rp_draw::Cmd::Clip { .. }))
            .map_or(cmds.len(), |k| open + 1 + k);
        let last = cmds[open + 1..close]
            .iter()
            .map(|c| c.bounds(f))
            .filter(|b| b.y < win.bottom())
            .map(|b| b.bottom().min(win.bottom()))
            .max()
            .unwrap_or(win.y);
        let foot = win.bottom() + 32;
        // (the clip the list gives back: the page's, cut at the keyboard)
        let page = match cmds.get(close) {
            Some(rp_draw::Cmd::Clip { r }) => r.bottom().clamp(foot, 600),
            _ => 600,
        };
        let under = cmds[open + key + 1..]
            .iter()
            .filter(|c| !matches!(c, rp_draw::Cmd::Clip { .. }))
            .map(|c| c.bounds(f))
            .filter(|b| b.bottom() > foot + 16 && b.h < 400)
            .map(|b| b.y.max(foot))
            .min()
            .unwrap_or(600)
            .min(page);
        let (over, under) = (win.bottom() - last, under - foot);
        if over > ROW || under > ROW {
            bad.insert(name.to_owned(), (over, under));
        }
    });
    assert!(
        keys > 5 || std::env::var_os("RP_PREVIEW_ONLY").is_some(),
        "the key found on {keys} pages only"
    );
    assert!(
        bad.is_empty(),
        "empty rows over and under the key: {bad:#?}"
    );
}
