//! R940: LegacySync's app on the X51v, drawn again (2026-12-25). The first
//! three (2026-12-21) had no three-dot key, tabs at the top, "Sync" where
//! Back belongs and no picture; these keep
//! docs/design/full-screen-apps.md's frame and design-language.md's rule
//! that every home has a hero. Findings and reasons:
//! docs/design/legacysync-app.md.
//!
//! - **A, The link**: the X51v and the PC drawn, the way between them lit.
//! - **B, The ring**: the family's hero (Tasks, Calendar), three numbers, a
//!   row for each app.
//! - **C, The day**: the last sync's time large (Weather's hero), the day
//!   as a ribbon with a mark for every sync, what each one moved.
//!
//! Each with the PC there and with it away.
#![allow(
    clippy::too_many_lines,
    clippy::type_complexity,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)] // mock-up drawing: one screen a function; pictures painted on the PC

use std::sync::OnceLock;

use rp_app::kit::{self, AMBER, DIM, DONE, TEXT};
use rp_app::menu::Menu;
use rp_app::synced::{Stage, Synced};
use rp_app::{Argb, Cmd, Ctx, Frame, MARGIN, Pic, Program, Rect, WIDE};
use rp_draw::Image;

use crate::classic_mockups::icon;

/// The app's tint: the lime of the identity colors (ActiveSync's green, in
/// our muted set; no other app has it, and it has its light twins).
pub(crate) const TINT: Argb = kit::IDENTITY[2];

/// The three layouts.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    /// A: both machines and the way between them.
    Link,
    /// B: the ring and three numbers.
    Ring,
    /// C: the last sync's time and the day's ribbon.
    Day,
}

/// One layout of LegacySync's app.
pub struct Sync {
    layout: Layout,
    /// The PC is there.
    here: bool,
    ring: Option<Pic>,
    /// R1145, C: the VPN's switch on this page.
    pub(crate) vpn: Option<crate::vpn_mockups::State>,
}

impl Sync {
    /// `layout`, the PC there or away.
    pub const fn new(layout: Layout, here: bool) -> Self {
        Self {
            layout,
            here,
            ring: None,
            vpn: None,
        }
    }
}

/// What syncs: its icon, its name, what the last sync moved, and what
/// waits while the PC is away.
const KINDS: [(&str, &[u8], &[u8], &[u8]); 4] = [
    ("Calendar", b"Calendar", b"Up to date", b"Up to date"),
    ("Contacts", b"Contacts", b"2 in", b"Up to date"),
    ("Tasks", b"Tasks", b"Up to date", b"2 waiting"),
    ("Notes", b"Notes", b"1 out", b"1 waiting"),
];

/// What the picked picture says with the PC there, as the OS says it.
pub(crate) fn there(day: i32) -> Synced {
    Synced {
        stage: Stage::Dock,
        sure: true,
        waiting: Some([0; 4]),
        came: [0, 2, 0, 0],
        went: [0, 0, 0, 1],
        at: Some((day, 10 * 60 + 41)),
        name: rp_app::Text::of(b"DESKTOP-PC"),
    }
}

/// And with it away.
pub(crate) fn away(day: i32) -> Synced {
    Synced {
        stage: Stage::Lost,
        sure: false,
        waiting: Some([0, 0, 2, 1]),
        ..there(day)
    }
}

/// Coverage (0 to 1) of a rounded box at a point.
fn rbox(x: f32, y: f32, b: [f32; 4], r: f32) -> f32 {
    let (cx, cy) = ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
    let dx = ((x - cx).abs() - (b[2] - b[0]) / 2.0 + r).max(0.0);
    let dy = ((y - cy).abs() - (b[3] - b[1]) / 2.0 + r).max(0.0);
    (r - dx.hypot(dy) + 0.5).clamp(0.0, 1.0)
}

/// A picture `w` x `h` painted by layers.
pub(crate) struct Paint {
    w: usize,
    h: usize,
    px: Vec<[f32; 4]>,
}

impl Paint {
    pub(crate) fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            px: vec![[0.0; 4]; w * h],
        }
    }
    /// A rounded box from `top` to `foot` (each r, g, b, alpha of 1).
    pub(crate) fn put(&mut self, b: [f32; 4], r: f32, top: [f32; 4], foot: [f32; 4]) {
        for y in 0..self.h {
            for x in 0..self.w {
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                let c = rbox(fx, fy, b, r);
                if c <= 0.0 {
                    continue;
                }
                let t = ((fy - b[1]) / (b[3] - b[1])).clamp(0.0, 1.0);
                let s: [f32; 4] = std::array::from_fn(|i| top[i] + (foot[i] - top[i]) * t);
                let a = s[3] * c;
                let p = &mut self.px[y * self.w + x];
                let oa = a + p[3] * (1.0 - a);
                if oa > 0.0 {
                    for i in 0..3 {
                        p[i] = (s[i] * a + p[i] * p[3] * (1.0 - a)) / oa;
                    }
                }
                p[3] = oa;
            }
        }
    }
    /// A lit (or dark) screen with its slanted gloss.
    fn screen(&mut self, b: [f32; 4], on: bool) {
        if on {
            self.put(b, 2.0, [0.55, 0.83, 1.0, 1.0], [0.05, 0.28, 0.62, 1.0]);
        } else {
            self.put(b, 2.0, [0.16, 0.19, 0.23, 1.0], [0.05, 0.06, 0.08, 1.0]);
        }
        for y in b[1] as usize..b[3] as usize {
            for x in b[0] as usize..b[2] as usize {
                let across = (x as f32 - b[0]) / (b[2] - b[0]);
                let down = (y as f32 - b[1]) / (b[3] - b[1]);
                let g = ((0.78 - across - down * 0.6) * 12.0).clamp(0.0, 1.0);
                let k = g * if on { 0.24 } else { 0.08 };
                for v in &mut self.px[y * self.w + x][..3] {
                    *v += (1.0 - *v) * k;
                }
            }
        }
    }
    pub(crate) fn done(self) -> &'static Image {
        let px: Vec<u32> = self
            .px
            .iter()
            .map(|p| {
                let v = |i: usize| (p[i].clamp(0.0, 1.0) * 255.0).round() as u32;
                v(3) << 24 | v(0) << 16 | v(1) << 8 | v(2)
            })
            .collect();
        Box::leak(Box::new(Image {
            w: self.w as u16,
            h: self.h as u16,
            px: Box::leak(px.into_boxed_slice()),
        }))
    }
}

/// The X51v from the front, 84 x 140 (2026-12-25, picking A):
/// LegacySync's own drawing, measured on the photo, with a Today screen
/// on its display (tools/mockups/x51v_small.py).
pub(crate) fn axim() -> &'static Image {
    static A: OnceLock<&'static Image> = OnceLock::new();
    A.get_or_init(|| {
        const W: usize = 84;
        const H: usize = 140;
        let png = std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../docs/design/mockups/r940/x51v-140.png"),
        )
        .expect("the X51v small (tools/mockups/x51v_small.py)");
        let mut out = vec![0u32; W * H];
        let mut data = vec![0u8; png.len()];
        let mut raw = vec![0u8; H * (1 + W * 4)];
        assert_eq!(
            rp_weather::png::decode(&png, &mut out, &mut data, &mut raw),
            Ok((W as u32, H as u32)),
            "the picture's size"
        );
        Box::leak(Box::new(Image {
            w: W as u16,
            h: H as u16,
            px: Box::leak(out.into_boxed_slice()),
        }))
    })
}

/// The PC, 148 x 124: a wide screen on its stand; dark while it is away.
pub(crate) fn pc(on: bool) -> &'static Image {
    static P: [OnceLock<&'static Image>; 2] = [OnceLock::new(), OnceLock::new()];
    P[usize::from(on)].get_or_init(|| {
        let mut p = Paint::new(148, 124);
        p.put(
            [64., 94., 84., 114.],
            1.,
            [0.32, 0.35, 0.39, 1.],
            [0.62, 0.66, 0.71, 1.],
        );
        p.put(
            [42., 112., 106., 120.],
            4.,
            [0.86, 0.89, 0.92, 1.],
            [0.42, 0.46, 0.51, 1.],
        );
        p.put(
            [2., 6., 146., 98.],
            7.,
            [0.86, 0.89, 0.92, 1.],
            [0.42, 0.46, 0.51, 1.],
        );
        p.put(
            [4., 8., 144., 96.],
            6.,
            [0.2, 0.22, 0.25, 1.],
            [0.06, 0.07, 0.09, 1.],
        );
        p.screen([9., 13., 139., 90.], on);
        if on {
            p.put(
                [9., 83., 139., 90.],
                0.,
                [0., 0.05, 0.12, 0.7],
                [0., 0.05, 0.12, 0.7],
            );
        }
        p.done()
    })
}

pub(crate) fn image(f: &mut Frame, x: u16, y: u16, img: &'static Image) {
    f.push(Cmd::Image { x, y, img });
}

/// The way's picture: the room between the two machines, and its rows.
const WAY_W: u16 = 168;
const WAY_H: u16 = 28;

/// The lit way between the two machines (2026-12-25, of A): a light tube
/// with round ends, its glow going round them, clear of both machines; with
/// `beads`, what goes along it as three small lights. One picture, 18 KB,
/// painted once and drawn in one go: fewer steps than the line's four
/// rectangles were.
pub(crate) fn tube(beads: bool) -> &'static Image {
    static TUBE: [OnceLock<&'static Image>; 2] = [const { OnceLock::new() }; 2];
    TUBE[usize::from(beads)].get_or_init(|| {
        let (w, h) = (f32::from(WAY_W), f32::from(WAY_H));
        let mut px = Vec::new();
        for at in 0..u32::from(WAY_W) * u32::from(WAY_H) {
            let x = (at % u32::from(WAY_W)) as f32 + 0.5;
            let y = (at / u32::from(WAY_W)) as f32 + 0.5 - h / 2.0;
            let d = (x - x.clamp(15.0, w - 15.0)).hypot(y);
            // how far outside the nearest bead
            let bead = (0..3)
                .map(|k| (x - w / 2.0 - (k as f32 - 1.0) * 46.0).hypot(y) - 4.5)
                .fold(f32::MAX, f32::min);
            let bead = if beads { bead } else { f32::MAX };
            // the tube, white at its heart; then its light, gone 10 px out
            let out = (d - 2.0).min(bead).max(0.0);
            let glow = (1.0 - out / 10.0).max(0.0).powi(2) * 0.62;
            let ball = (0.5 - bead).clamp(0.0, 1.0);
            let body = (3.0 - d).clamp(0.0, 1.0).max(ball);
            let white = (1.0 - d / 2.2).clamp(0.0, 1.0).max(ball * 0.94);
            let mix = |g: f32, b: f32| g + (b + (255.0 - b) * white - g) * body;
            let [r, g, b] =
                [mix(20.0, 70.0), mix(150.0, 200.0), mix(245.0, 255.0)].map(|v| v as u32);
            let a = glow + (1.0 - glow) * body;
            px.push(((a * 255.0) as u32) << 24 | r << 16 | g << 8 | b);
        }
        Box::leak(Box::new(Image {
            w: WAY_W,
            h: WAY_H,
            px: Box::leak(px.into_boxed_slice()),
        }))
    })
}

/// The app's pictures as its file holds them (`apps/legacysync/src/art.rs`),
/// from these painters: the ends of the packed pieces, then the pieces, each
/// pixel its edge and its 16-bit color.
#[cfg(test)]
pub(crate) fn art() -> Vec<u8> {
    use rp_app_legacysync::art::{EACH, PIECES};
    let part = |img: &Image, x0: usize, w: usize| -> Vec<u32> {
        img.px
            .chunks(usize::from(img.w))
            .flat_map(|r| r[x0..x0 + w].to_vec())
            .collect()
    };
    let half = usize::from(PIECES[1].0);
    let mut all = vec![axim().px.to_vec()];
    for lit in [true, false] {
        all.extend([0, half].map(|x| part(pc(lit), x, half)));
    }
    all.push(tube(true).px.to_vec());
    for name in ["Calendar", "Contacts", "Tasks", "Notes"] {
        all.push(crate::classic_mockups::icon_image(name, 48).px.to_vec());
    }
    for name in ["Media", "Record"] {
        all.push(crate::classic_mockups::icon_image(name, 32).px.to_vec());
    }
    all.push(crate::vpn_mockups::small_pc().px.to_vec());
    assert_eq!(all.len(), PIECES.len());
    let (mut ends, mut out) = (Vec::new(), Vec::new());
    let head = 4 * (all.len() + 1);
    for (px, (w, h)) in all.iter().zip(PIECES) {
        assert_eq!(px.len(), usize::from(w) * usize::from(h));
        let raw: Vec<u8> = px
            .iter()
            .flat_map(|&p| {
                // (to the nearest of the screen's colors; nothing of a
                // pixel that isn't there, so it packs to nothing)
                let of = |s: u32, top: u32| ((p >> s & 255) * top + 127) / 255;
                let c = if p >> 24 == 0 {
                    0
                } else {
                    of(16, 31) << 11 | of(8, 63) << 5 | of(0, 31)
                };
                let [lo, hi, ..] = c.to_le_bytes();
                [(p >> 24) as u8, lo, hi]
            })
            .collect();
        assert_eq!(raw.len(), px.len() * EACH);
        let mut packed = vec![0; rp_lz4::max_compressed(raw.len())];
        let n = rp_lz4::compress(&raw, &mut packed).unwrap_or_else(|_| panic!("it packs"));
        ends.push((head + out.len()) as u32);
        out.extend_from_slice(&packed[..n]);
    }
    ends.push((head + out.len()) as u32);
    ends.iter()
        .flat_map(|e| e.to_le_bytes())
        .chain(out)
        .collect()
}

/// The way between the two machines, its line at row `ly` from `x0` on:
/// the lit tube, or nine dashes with round ends in the words' own color, so
/// they show in both looks.
pub(crate) fn draw_way(f: &mut Frame, x0: u16, ly: u16, lit: bool, beads: bool) {
    if lit {
        image(f, x0, ly + 1 - WAY_H / 2, tube(beads));
        return;
    }
    for k in 0..9 {
        let x = x0 + 11 + k * 17;
        for r in [
            Rect::new(x + 1, ly - 1, 8, 1),
            Rect::new(x, ly, 10, 2),
            Rect::new(x + 1, ly + 2, 8, 1),
        ] {
            f.push(Cmd::Tint {
                r,
                color: kit::alpha(TEXT, 0x70),
            });
        }
    }
}

/// A state's lit dot before its word.
pub(crate) fn dot(f: &mut Frame, cx: &Ctx, x: u16, y: u16, c: Argb) {
    kit::round_rect(f, cx, Rect::new(x, y, 10, 10), c);
}

/// A grouped card of rows with a 32 px icon before each.
fn rows(f: &mut Frame, cx: &Ctx, y: u16, list: &[(&str, &[u8], &[u8], &[u8], Argb)]) -> u16 {
    let g = kit::group(f, cx, MARGIN, y, WIDE, list.len() as u16, 44);
    for (k, &(pic, title, note, value, c)) in list.iter().enumerate() {
        let r = kit::group_row(g, k as u16);
        icon(f, pic, 32, r.x + 12, r.y + 10);
        kit::row_words(f, cx, r, 44, title, note, value, c);
    }
    g.y + g.h
}

impl Sync {
    /// A: the two machines, the lit way, the four apps, the PC's services.
    fn link(&self, f: &mut Frame, cx: &Ctx, y: u16) {
        let here = self.here;
        let h = Rect::new(MARGIN, y, WIDE, 164);
        kit::panel(f, cx, h);
        image(f, h.x + 14, h.y + 12, axim());
        image(f, h.x + h.w - 148 - 16, h.y + 8, pc(here));
        // the way: a glowing line with what goes along it
        let (x0, x1) = (h.x + 108, h.x + h.w - 172);
        let ly = h.y + 62;
        draw_way(f, x0, ly, here, here);
        let mid = Rect::new(x0, h.y, x1 - x0, h.h);
        let (word, under): (&[u8], &[u8]) = if here {
            (b"THE DOCK", b"10:41 AM")
        } else {
            (b"PC NOT FOUND", b"")
        };
        kit::centred(
            f,
            mid,
            ly - 20,
            cx.fonts.label,
            if here { TINT } else { AMBER },
            word,
        );
        kit::centred(f, mid, ly + 32, cx.fonts.label, DIM, under);
        let words: &[u8] = if here {
            b"DESKTOP-PC has everything"
        } else {
            b"3 changes kept, sent when it's back"
        };
        dot(f, cx, h.x + 114, h.y + 141, if here { DONE } else { AMBER });
        kit::fitted(f, h.x + 132, h.y + 151, cx.fonts.ui, TEXT, words, h.w - 144);

        let y = h.y + h.h + 6;
        kit::section(f, cx, y, b"WHAT SYNCS", TINT);
        let tw = (WIDE - 3 * 8) / 4;
        for (k, (pic, name, now, wait)) in KINDS.into_iter().enumerate() {
            let r = Rect::new(MARGIN + k as u16 * (tw + 8), y + 24, tw, 94);
            kit::panel(f, cx, r);
            icon(f, pic, 48, r.x + (tw - 48) / 2, r.y + 4);
            kit::centred(f, r, r.y + 67, cx.fonts.ui, TEXT, name);
            let (s, c) = if here { (now, DIM) } else { (wait, DIM) };
            let c = if s.ends_with(b"waiting") { AMBER } else { c };
            kit::centred(f, r, r.y + 85, cx.fonts.label, c, short(s));
        }
        let y = y + 24 + 94 + 6;
        if let Some(state) = self.vpn {
            kit::section(f, cx, y, b"INTERNET AND YOUR PC", TINT);
            crate::vpn_mockups::first_rows(f, cx, y + 24, state);
            return;
        }
        kit::section(f, cx, y, b"THROUGH YOUR PC", TINT);
        rows(f, cx, y + 24, &services(here));
    }

    /// B: the family's ring, three numbers, a row for each app.
    fn gauge(&mut self, f: &mut Frame, cx: &Ctx, y: u16) {
        let here = self.here;
        let h = Rect::new(MARGIN, y, WIDE, 112);
        kit::panel(f, cx, h);
        if self.ring.is_none()
            && let Some(p) = cx.pics
        {
            let part = if here { 256 } else { 128 };
            self.ring = kit::ring(p, 96, 10, part, kit::painted(cx, TINT), kit::track(cx));
        }
        kit::dot(f, self.ring, h.x + 8, h.y + 8);
        let at = Rect::new(h.x + 8, h.y, 96, h.h);
        let n: &[u8] = if here { b"4" } else { b"2" };
        kit::centred(f, at, h.y + 66, cx.fonts.num, TEXT, n);
        kit::centred(f, at, h.y + 84, cx.fonts.label, DIM, b"OF 4");
        let (tx, tw) = (h.x + 120, h.w - 132);
        let l: [&[u8]; 4] = if here {
            [
                b"OVER THE DOCK",
                b"DESKTOP-PC",
                b"Everything is up to date",
                b"Synced 10:41 AM",
            ]
        } else {
            [
                b"PC NOT FOUND",
                b"DESKTOP-PC",
                b"3 changes wait for it",
                b"Last synced 10:41 AM",
            ]
        };
        let c = if here { TINT } else { AMBER };
        kit::text(f, tx, h.y + 25, cx.fonts.label, c, l[0]);
        kit::fitted(f, tx, h.y + 50, cx.fonts.ui, TEXT, l[1], tw);
        kit::fitted(f, tx, h.y + 74, cx.fonts.ui, TEXT, l[2], tw);
        kit::fitted(f, tx, h.y + 97, cx.fonts.label, DIM, l[3], tw);
        let y = h.y + h.h + 6;
        let tw = (WIDE - 16) / 3;
        let nums: [(&[u8], &[u8], Argb); 3] = [
            (b"CAME IN", if here { b"2" } else { b"0" }, kit::IDENTITY[4]),
            (b"WENT OUT", if here { b"1" } else { b"0" }, TINT),
            (b"WAITING", if here { b"0" } else { b"3" }, AMBER),
        ];
        for (k, (label, v, c)) in nums.into_iter().enumerate() {
            kit::stat(
                f,
                cx,
                Rect::new(MARGIN + k as u16 * (tw + 8), y, tw, 68),
                label,
                v,
                c,
            );
        }
        let list = KINDS.map(|(pic, name, now, wait)| {
            let s = if here { now } else { wait };
            let c = if s.ends_with(b"waiting") { AMBER } else { DIM };
            (pic, name, &b""[..], s, c)
        });
        rows(f, cx, y + 68 + 8, &list);
        kit::foot_keys(f, cx, &[b"Sync", b"Through PC", b"History"], 0);
    }

    /// C: the last sync's time large, the day's ribbon, what moved.
    fn day(&self, f: &mut Frame, cx: &Ctx, y: u16) {
        let here = self.here;
        let h = Rect::new(MARGIN, y, WIDE, 152);
        kit::panel(f, cx, h);
        let c = if here { DONE } else { AMBER };
        dot(f, cx, h.x + 16, h.y + 16, c);
        let word: &[u8] = if here {
            b"DESKTOP-PC, THE DOCK"
        } else {
            b"DESKTOP-PC, AWAY"
        };
        kit::text(f, h.x + 34, h.y + 26, cx.fonts.label, DIM, word);
        let w = cx.fonts.big.width(b"10:41");
        kit::text(f, h.x + 14, h.y + 96, cx.fonts.big, TEXT, b"10:41");
        kit::text(f, h.x + 22 + w, h.y + 96, cx.fonts.label, DIM, b"AM");
        let words: &[u8] = if here {
            b"Everything is up to date"
        } else {
            b"3 changes wait for it"
        };
        kit::text(f, h.x + 16, h.y + 132, cx.fonts.ui, TEXT, words);
        image(f, h.x + h.w - 148 - 14, h.y + 14, pc(here));

        // the day: midnight to midnight, a mark for each sync, now lit
        let r = Rect::new(MARGIN, h.y + h.h + 8, WIDE, 74);
        kit::card(f, cx, r, b"TODAY, 4 SYNCS", TINT);
        let t = Rect::new(r.x + 16, r.y + 34, r.w - 32, 10);
        f.push(Cmd::Tint {
            r: t,
            color: kit::alpha(TEXT, 0x30),
        });
        let at = |m: u16| t.x + (u32::from(t.w) * u32::from(m) / 1440) as u16;
        for m in [7 * 60 + 5, 8 * 60 + 40, 9 * 60 + 5, 10 * 60 + 41] {
            f.push(Cmd::Fill {
                r: Rect::new(at(m), t.y, 4, t.h),
                color: TINT,
            });
        }
        f.push(Cmd::Fill {
            r: Rect::new(at(12 * 60), t.y - 5, 2, t.h + 10),
            color: kit::FOCUS,
        });
        for (m, s) in [
            (0, &b"12 AM"[..]),
            (360, b"6 AM"),
            (720, b"NOON"),
            (1080, b"6 PM"),
        ] {
            kit::text(f, at(m), t.y + 28, cx.fonts.label, DIM, s);
        }

        let y = r.y + r.h + 6;
        kit::section(
            f,
            cx,
            y,
            if here { b"WHAT MOVED" } else { b"WAITING" },
            TINT,
        );
        let moved: [(&str, &[u8], &[u8], &[u8], Argb); 3] = if here {
            [
                (
                    "Contacts",
                    b"2 contacts came in",
                    b"From the PC",
                    b"10:41 AM",
                    DIM,
                ),
                ("Notes", b"1 note went out", b"To the PC", b"10:41 AM", DIM),
                (
                    "Calendar",
                    b"3 appointments came in",
                    b"From the PC",
                    b"9:05 AM",
                    DIM,
                ),
            ]
        } else {
            [
                ("Tasks", b"2 tasks", b"Changed here", b"WAITING", AMBER),
                ("Notes", b"1 note", b"Changed here", b"WAITING", AMBER),
                (
                    "Contacts",
                    b"2 contacts came in",
                    b"From the PC",
                    b"10:41 AM",
                    DIM,
                ),
            ]
        };
        rows(f, cx, y + 24, &moved);
        kit::foot_keys(f, cx, &[b"Today", b"What syncs", b"Through PC"], 0);
    }
}

/// A tile's word for a state (98 px of room).
fn short(s: &'static [u8]) -> &'static [u8] {
    if s == b"Up to date" { b"Current" } else { s }
}

/// What the PC does for the X51v besides syncing.
fn services(
    here: bool,
) -> [(
    &'static str,
    &'static [u8],
    &'static [u8],
    &'static [u8],
    Argb,
); 2] {
    let (word, c): (&[u8], _) = if here {
        (b"READY", DONE)
    } else {
        (b"NEEDS THE PC", AMBER)
    };
    [
        ("Media", b"Spotify", b"Plays through your PC", word, c),
        ("Record", b"Recordings", b"Made into videos there", word, c),
    ]
}

impl Program for Sync {
    fn title(&self) -> &'static str {
        "LegacySync"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("Back", "Sync")
    }
    fn accent(&self) -> Option<Argb> {
        Some(TINT)
    }
    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        let live: &[u8] = match (self.here, self.layout) {
            _ if self.vpn == Some(crate::vpn_mockups::State::Stopped) => {
                b"VPN stopped, internet is blocked"
            }
            (true, _) => b"Up to date, synced 10:41 AM",
            (false, _) => b"Your PC can't be found, 3 waiting",
        };
        // (as on the X51v: R663's plain look, no line beside the title)
        kit::set_plain(true);
        kit::large_title(f, cx, kit::BAND_TOP, b"LegacySync", live, TINT);
        Menu::new().key(f, cx);
        let y = kit::CONTENT.y;
        match self.layout {
            Layout::Link => self.link(f, cx, y),
            Layout::Ring => self.gauge(f, cx, y),
            Layout::Day => self.day(f, cx, y),
        }
    }
    fn event(&mut self, _e: rp_app::Event, _cx: &Ctx) -> rp_app::Reply {
        rp_app::Reply::Nothing
    }
}
