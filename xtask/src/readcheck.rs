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

/// Looks and layouts drawn for his pick and not picked, or drawn by a
/// mock-up's own code, by the start of their names: not what the X51v
/// shows, so not held. (Anything new is held until it is named here.)
const NOT_BUILT: [&str; 44] = [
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
    "r843-",
    "r865",
    "r940-",
    "radio-f",
    "radio-h",
    "ring-",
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

/// Words of the shell's own known to read too faintly, by screen:
/// Today's "1 LATE" is 4.04:1 at worst, over an all-black picture in the
/// light look and an all-white one in the dark (R1211).
const WAITING: [(&str, &str); 2] = [
    ("today-tasks", "LATE"),
    // 4.16:1 where a streak crosses it; its green is as pale as it goes
    ("v", "SHOWN"),
];

/// Each built screen in turn, still, with its name. `look` may ask for one
/// again with the picture store fresh (`true` the second time): hundreds
/// of pages in one store run it out, and a tick is then drawn without the
/// disc it lies on.
fn screens(mut look: impl FnMut(&str, &rp_shell::Shell, &Frame, bool) -> bool) {
    let mut icons = crate::emu::today_icons();
    let only = std::env::var("RP_PREVIEW_ONLY").unwrap_or_default();
    for m in crate::app_mockups::mocks() {
        let concept = CONCEPTS.contains(&m.name.trim_end_matches("-dark"));
        if concept || NOT_BUILT.iter().any(|n| m.name.starts_with(n)) || !m.name.contains(&only) {
            continue;
        }
        for again in [false, true] {
            let mut s = Box::new(rp_shell::Shell::new(rp_today::shell_fonts(), icons, true));
            rp_today::keep_graph(&mut s, crate::emu::preview_pics(), &mut None);
            s.use_backdrops(true);
            (m.prepare)(&mut s);
            rp_app::kit::set_plain(true);
            for k in 0..30 {
                s.tick(1_000 + k * 20);
                s.frame(&mut Frame::new());
            }
            s.redraw_all();
            let mut f = Box::new(Frame::new());
            s.frame(&mut f);
            if !look(m.name, &s, &f, again) {
                break;
            }
            icons = crate::emu::today_icons();
        }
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

#[test]
fn every_word_of_every_app_reads_in_both_looks() {
    let mut behind = Behind::default();
    // each faint word once, with the screens that show it
    let mut bad: BTreeMap<String, (String, Vec<String>)> = BTreeMap::new();
    let (mut words, mut pages) = (0, 0);
    // `RP_WORDS=<file>`: every word measured, to look through
    let mut list = std::env::var_os("RP_WORDS").map(|p| std::fs::File::create(p).expect("a file"));
    screens(|name, s, f, again| {
        let pics = Some(crate::emu::preview_pics());
        let mut all = rp_gfx::readable::words(
            f,
            pics,
            behind.of(s, f),
            &|_, _| rp_gfx::readable::ANY_WALL,
            s.graph(),
            &rp_shell::is_word,
            false,
        );
        all.retain(|w| {
            !WAITING
                .iter()
                .any(|(n, t)| name.starts_with(n) && w.text.contains(t))
        });
        // The shade's unlit keys: 3.9 and 4.0:1 on the light look's glass
        // over an all-black picture, the letters black already (the glass
        // key is the look he picked).
        all.retain(|w| {
            !(name.contains("shade") && matches!(w.text.as_str(), "DARK" | "ALL SETTINGS"))
        });
        // A person's initials on their disc: white on the bright disc in the
        // dark look, 1.4 to 2:1, the name beside them. Dark letters or a
        // deeper disc is his to pick (R1212).
        all.retain(|w| {
            // (the keyboard's pictures are of a new person's form)
            let person =
                name.contains("contacts") || (name.starts_with("r1124-keys-") && w.at.1 < 100);
            !(person && name.ends_with("-dark") && w.text.chars().count() <= 2)
        });
        if !again && all.iter().any(rp_gfx::readable::Word::faint) {
            return true;
        }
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
        false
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

/// The owner on kit 20 (2026-12-25): "the rounded edges on these buttons
/// show their true right angles very easily, this happens everywhere".
/// Outside each pane's curve the 2D engine shows what the CPU renderer
/// does, which writes nothing there; and no square is laid the size of a
/// pane under it, which would show past its corners in both.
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
    screens(|name, s, f, _| {
        let all: Vec<(Cmd, Rect)> = f.cmds_clipped().map(|(c, clip)| (*c, clip)).collect();
        // the panes' pixels outside their curves that nothing later covers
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
                            !matches!(d, Cmd::Clip { .. } | Cmd::Moving { .. })
                                && !d.bounds(f).intersect(dc).intersect(&at).is_empty()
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
            return false;
        };
        let at = gpu.parts().0.regs.reg(rp_drv_mbx_display::reg::GSCADR);
        let base = ((at & 0x7F_FFFF) * 16) as usize;
        let got: Vec<u32> = mem.borrow()[base..base + SCREEN_BYTES]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| model::widen(u16::from_le_bytes(*p)))
            .collect();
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
        false
    });
    assert!(
        panes > 500 && seen > 1_000 || std::env::var_os("RP_PREVIEW_ONLY").is_some(),
        "only {panes} panes, {seen} pixels"
    );
    println!("{panes} panes, {seen} pixels past their corners");
    bad.dedup();
    assert!(bad.is_empty(), "{}:\n{}", bad.len(), bad.join("\n"));
}
