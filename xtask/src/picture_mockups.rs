//! Contacts' picture chooser, three ways to see a picture before it is
//! taken (R397: the user on the X51v, 2026-11-24, run today-0014). Concept
//! screens for `cargo xtask ui-preview`, drawn by the shell and the
//! image's own 2D renderer with the kit's pieces only (glass panels and
//! keys, the blue glow), so each is what the X51v can draw. The thumbnails
//! are cut from the wallpaper photographs in `local/wallpapers`
//! (`target/picture-mock/thumbs.rgb`, 12 of 256 x 256 RGB, made by the
//! mock-up step), standing in for the card's and the PC's pictures.
//!
//! Iterate, don't imitate (rule 0). How others do it:
//! - **Windows Mobile 5**: Contacts' Picture opens the Pictures picker, a
//!   grid of thumbnails of My Pictures; a tap takes the picture at once,
//!   with no look at how it will sit in the contact.
//! - **iOS / Android**: a grid of the photos; a tap opens a move-and-scale
//!   screen with the round crop drawn over it, then Choose.
//! - **Today's build**: names only (the photo's file name), so nothing is
//!   seen before it is taken.
//!
//! Ours, in each: the picture seen as it will show (in the person's round
//! disc, beside its square) before it is kept, on the same screen, so no
//! extra crop screen and no second step: a tap tries a picture, USE keeps
//! it. Thumbnails come from the camera's own Exif thumbnail on the card
//! (160 x 120, already in the file: kit step 5 shows it at once) and as
//! small squares from the PC's relay, so the grid costs no full decode.
//!
//! What the X51v holds (the app picture store's classes, `kit::PIC_CLASSES`,
//! the same here as on the device): two 96 px slots, twelve 64 px, and the
//! one 16-bit 448 x 336 map picture, free while the chooser is up (the map
//! and the chooser never show together). A's twelve thumbnails are one
//! 16-bit atlas in that map slot, each drawn through a clip; B's large
//! picture is that slot; B's strip and C's rows take 64 px slots; every
//! disc a 96 px one. No new picture memory in any of them.

use rp_app::kit::{self, DIM, KeyState, TEXT, tint};
use rp_app::{Argb, Cmd, Ctx, Frame, Pic, Program, Rect};

/// The sample thumbnails: 12 of 256 x 256 RGB.
const SIDE: usize = 256;
const N: usize = 12;
/// Pictures in the built grid.
const MANY: usize = 20;

/// The sample pictures' names and where each is (true: the card).
const NAMES: [(&[u8], bool); N] = [
    (b"Northern lights", true),
    (b"Milky Way", true),
    (b"Alpenglow", true),
    (b"Forest morning", false),
    (b"Misty pines", false),
    (b"Evening ridge", false),
    (b"Canyon rim", false),
    (b"Old oak", false),
    (b"Still lake", false),
    (b"Lake stones", false),
    (b"Spring valley", false),
    (b"Red dusk", false),
];

fn thumbs() -> Vec<u8> {
    let root = crate::workspace_root();
    std::fs::read(root.join("target/picture-mock/thumbs.rgb")).unwrap_or_default()
}

/// Picture `k` scaled to `side` (box filter), as ARGB; round with a soft
/// edge when `round` (the disc a person's picture shows in).
fn scaled(all: &[u8], k: usize, side: u16, round: bool) -> Vec<Argb> {
    let s = usize::from(side);
    let mut out = vec![0u32; s * s];
    let base = k * SIDE * SIDE * 3;
    if all.len() < base + SIDE * SIDE * 3 {
        return vec![0xFF40_4850; s * s];
    }
    let r = s as f32 / 2.0;
    for y in 0..s {
        for x in 0..s {
            let (x0, x1) = (x * SIDE / s, ((x + 1) * SIDE / s).max(x * SIDE / s + 1));
            let (y0, y1) = (y * SIDE / s, ((y + 1) * SIDE / s).max(y * SIDE / s + 1));
            let (mut rs, mut gs, mut bs, mut n) = (0u32, 0u32, 0u32, 0u32);
            for yy in y0..y1 {
                for xx in x0..x1 {
                    let p = base + (yy * SIDE + xx) * 3;
                    rs += u32::from(all[p]);
                    gs += u32::from(all[p + 1]);
                    bs += u32::from(all[p + 2]);
                    n += 1;
                }
            }
            let a = if round {
                let d = ((x as f32 + 0.5 - r).powi(2) + (y as f32 + 0.5 - r).powi(2)).sqrt();
                ((r - d + 0.5).clamp(0.0, 1.0) * 255.0) as u32
            } else {
                255
            };
            out[y * s + x] = a << 24 | (rs / n) << 16 | (gs / n) << 8 | (bs / n);
        }
    }
    out
}

/// Pictures made once per size and shape, kept for the screen.
#[derive(Default)]
struct Cache {
    pics: Vec<(usize, u16, bool, Pic)>,
}

impl Cache {
    fn get(&mut self, cx: &Ctx, all: &[u8], k: usize, side: u16, round: bool) -> Option<Pic> {
        if let Some(p) = self
            .pics
            .iter()
            .find(|p| p.0 == k && p.1 == side && p.2 == round)
        {
            return Some(p.3);
        }
        let pics = cx.pics?;
        let pic = pics.alloc(side, side)?;
        let px = scaled(all, k, side, round);
        pics.write(pic, |d| d.copy_from_slice(&px));
        self.pics.push((k, side, round, pic));
        Some(pic)
    }
}

/// The map slot's 16-bit picture: the pictures `ks` in cells of `cell`
/// px, four across, each `side` px square in its cell's corner.
fn atlas(cx: &Ctx, all: &[u8], ks: &[usize], side: u16, cell: u16) -> Option<Pic> {
    let pics = cx.pics?;
    let (w, h) = rp_app::kit::MAP_PIC;
    let pic = pics.alloc(w / 2, h)?;
    let thumbs: Vec<Vec<Argb>> = ks.iter().map(|&k| scaled(all, k, side, false)).collect();
    pics.write(pic, |px| {
        let w = usize::from(w);
        let mut row = vec![0x00A0_A8B0u32; w];
        for (y, out) in px.chunks_exact_mut(w / 2).enumerate() {
            row.fill(0xFFA0_A8B0);
            for (j, t) in thumbs.iter().enumerate() {
                let (cx0, cy0) = ((j % 4) as u16 * cell, (j / 4) as u16 * cell);
                let ty = y as i32 - i32::from(cy0);
                if (0..i32::from(side)).contains(&ty) {
                    let s = usize::from(side);
                    for x in 0..s {
                        let at = usize::from(cx0) + x;
                        if at < w {
                            row[at] = t[ty as usize * s + x];
                        }
                    }
                }
            }
            for (i, pair) in out.iter_mut().enumerate() {
                let d = |k: usize| u32::from(rp_shell::prog_map::dither565(row[k], k, y));
                *pair = d(2 * i) | d(2 * i + 1) << 16;
            }
        }
    });
    Some(pic)
}

/// Cell `j` of `atlas` drawn at (`x`, `y`), `side` px square.
fn cell(f: &mut Frame, atlas: Option<Pic>, j: usize, cell: u16, side: u16, x: u16, y: u16) {
    let Some(pic) = atlas else { return };
    let (cx0, cy0) = ((j % 4) as u16 * cell, (j / 4) as u16 * cell);
    f.clip(Some(Rect::new(x, y, side, side)));
    f.push(Cmd::Pic16 {
        x: x.wrapping_sub(cx0),
        y: y as i16 - cy0 as i16,
        pic,
    });
    f.clip(None);
}

fn pic(f: &mut Frame, p: Option<Pic>, x: u16, y: u16) {
    if let Some(pic) = p {
        f.push(Cmd::Pic {
            x,
            y: y as i16,
            pic,
        });
    }
}

/// Where a picture is, as its badge says it.
fn badge(f: &mut Frame, cx: &Ctx, x: u16, y: u16, card: bool) {
    let word: &[u8] = if card { b"CARD" } else { b"PC" };
    let w = cx.fonts.label.width(word) + 10;
    f.push(Cmd::Fill {
        r: Rect::new(x, y, w, 18),
        color: kit::alpha(0xFF00_0000, 0x90),
    });
    kit::text(f, x + 5, y + 14, cx.fonts.label, 0xFFE8_ECF0, word);
}

/// The person's header: their round picture as the one tried would show,
/// the name, and what to do.
fn header(f: &mut Frame, cx: &Ctx, c: &mut Cache, all: &[u8], tried: usize, hint: &[u8]) {
    kit::panel(f, cx, Rect::new(8, 40, 464, 120));
    let p = c.get(cx, all, tried, 96, true);
    pic(f, p, 24, 52);
    kit::text(f, 136, 70, cx.fonts.label, tint::CONTACTS, b"PICTURE");
    kit::fitted(f, 136, 102, cx.fonts.title, TEXT, b"Alan Kit", 320);
    kit::fitted(f, 136, 128, cx.fonts.ui, DIM, NAMES[tried].0, 320);
    kit::fitted(f, 136, 150, cx.fonts.label, DIM, hint, 320);
}

/// A: a grid of thumbnails, four across, three down (12 a page); a tap
/// tries one in the header's disc, USE PICTURE keeps it.
#[derive(Default)]
pub struct PickGrid {
    cache: Cache,
    atlas: Option<Pic>,
}

impl Program for PickGrid {
    fn title(&self) -> &'static str {
        "Contacts"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("Back", "Use")
    }
    fn accent(&self) -> Option<Argb> {
        Some(tint::CONTACTS)
    }
    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        let all = thumbs();
        let tried = 2;
        header(
            f,
            cx,
            &mut self.cache,
            &all,
            tried,
            b"TAP A PICTURE TO TRY IT, THEN USE",
        );
        if self.atlas.is_none() {
            let ks: Vec<usize> = (0..N).collect();
            self.atlas = atlas(cx, &all, &ks, 96, 112);
        }
        for (k, &(_, card)) in NAMES.iter().enumerate() {
            let (col, row) = ((k % 4) as u16, (k / 4) as u16);
            let r = Rect::new(16 + col * 114, 172 + row * 114, 108, 108);
            kit::key(
                f,
                cx,
                r,
                if k == tried {
                    KeyState::On
                } else {
                    KeyState::Rest
                },
            );
            cell(f, self.atlas, k, 112, 96, r.x + 6, r.y + 6);
            badge(f, cx, r.x + 8, r.y + 82, card);
        }
        kit::gel(f, cx, Rect::new(16, 518, 120, 40), b"MORE", false);
        kit::gel(f, cx, Rect::new(152, 518, 160, 40), b"REMOVE", false);
        kit::gel(f, cx, Rect::new(328, 518, 136, 40), b"USE PICTURE", true);
    }
    fn event(&mut self, _e: rp_app::Event, _cx: &Ctx) -> rp_app::Reply {
        rp_app::Reply::Nothing
    }
}

/// B: the picture large, as a square and in the person's disc side by
/// side, over a strip of thumbnails to step through.
#[derive(Default)]
pub struct PickStrip {
    cache: Cache,
    big: Option<Pic>,
}

impl Program for PickStrip {
    fn title(&self) -> &'static str {
        "Contacts"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("Back", "Use")
    }
    fn accent(&self) -> Option<Argb> {
        Some(tint::CONTACTS)
    }
    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        let all = thumbs();
        let tried = 7;
        kit::panel(f, cx, Rect::new(8, 40, 464, 300));
        if self.big.is_none() {
            self.big = atlas(cx, &all, &[tried], 256, 448);
        }
        cell(f, self.big, 0, 448, 256, 24, 62);
        badge(f, cx, 32, 292, NAMES[tried].1);
        kit::text(f, 296, 72, cx.fonts.label, tint::CONTACTS, b"AS IT SHOWS");
        let disc = self.cache.get(cx, &all, tried, 96, true);
        pic(f, disc, 320, 100);
        kit::fitted(f, 296, 246, cx.fonts.ui, TEXT, b"Alan Kit", 168);
        kit::fitted(f, 296, 270, cx.fonts.ui, DIM, NAMES[tried].0, 168);
        kit::text(f, 296, 292, cx.fonts.label, DIM, b"7 OF 12");
        // The strip: five at a time, the tried one in the glow.
        kit::gel(f, cx, Rect::new(8, 372, 36, 84), b"<", false);
        kit::gel(f, cx, Rect::new(436, 372, 36, 84), b">", false);
        for (j, k) in (5..10).enumerate() {
            let r = Rect::new(52 + j as u16 * 76, 372, 72, 84);
            kit::key(
                f,
                cx,
                r,
                if k == tried {
                    KeyState::On
                } else {
                    KeyState::Rest
                },
            );
            let p = self.cache.get(cx, &all, k, 64, false);
            pic(f, p, r.x + 4, r.y + 10);
        }
        kit::gel(
            f,
            cx,
            Rect::new(16, 480, 448, 52),
            b"USE THIS PICTURE",
            true,
        );
        kit::gel(f, cx, Rect::new(16, 544, 216, 40), b"REMOVE PICTURE", false);
        kit::gel(f, cx, Rect::new(248, 544, 216, 40), b"ALL PICTURES", false);
    }
    fn event(&mut self, _e: rp_app::Event, _cx: &Ctx) -> rp_app::Reply {
        rp_app::Reply::Nothing
    }
}

/// C: today's list, each row with its thumbnail; a tap tries the row's
/// picture in the header's disc and turns the row's USE key on.
#[derive(Default)]
pub struct PickList {
    cache: Cache,
}

impl Program for PickList {
    fn title(&self) -> &'static str {
        "Contacts"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("Back", "")
    }
    fn accent(&self) -> Option<Argb> {
        Some(tint::CONTACTS)
    }
    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        let all = thumbs();
        let tried = 1;
        header(
            f,
            cx,
            &mut self.cache,
            &all,
            tried,
            b"TAP A ROW TO TRY IT, THEN USE",
        );
        for (k, &(word, card)) in NAMES.iter().enumerate().take(5) {
            let r = Rect::new(16, 172 + k as u16 * 76, 448, 72);
            if k == tried {
                kit::key(f, cx, r, KeyState::On);
            } else {
                kit::panel(f, cx, r);
            }
            let p = self.cache.get(cx, &all, k, 64, false);
            pic(f, p, r.x + 4, r.y + 4);
            kit::fitted(f, r.x + 82, r.y + 31, cx.fonts.ui, TEXT, word, 240);
            kit::text(
                f,
                r.x + 82,
                r.y + 54,
                cx.fonts.label,
                tint::CONTACTS,
                if card { b"CARD" } else { b"PC" },
            );
            if k == tried {
                kit::gel(
                    f,
                    cx,
                    Rect::new(r.right() - 88, r.y + 18, 80, 36),
                    b"USE",
                    true,
                );
            }
        }
        kit::gel(f, cx, Rect::new(16, 556, 120, 36), b"MORE", false);
    }
    fn event(&mut self, _e: rp_app::Event, _cx: &Ctx) -> rp_app::Reply {
        rp_app::Reply::Nothing
    }
}

/// Picture `k` as the relay sends a thumbnail: 96 x 96, RGB565, little
/// endian.
fn raw565(all: &[u8], k: usize) -> Vec<u8> {
    scaled(all, k, 96, false)
        .iter()
        .flat_map(|&p| {
            let (r, g, b) = ((p >> 16) & 255, (p >> 8) & 255, p & 255);
            let v = ((r >> 3) << 11 | (g >> 2) << 5 | (b >> 3)) as u16;
            v.to_le_bytes()
        })
        .collect()
}

/// The chooser as built (R397, R478), with the sample pictures as its
/// thumbnails: three on the card, the rest on the PC, the third tried.
pub struct RealGrid {
    c: rp_app_contacts::Contacts,
    fed: bool,
}

impl RealGrid {
    /// Person 0's chooser, the grid `scroll` px down.
    #[must_use]
    pub fn new(scroll: i32) -> Self {
        let mut c = rp_app_contacts::Contacts::new();
        c.show(rp_app_contacts::View::Photo(0));
        // (the sample pictures twice over: five rows)
        let mut list = [Vec::new(), Vec::new()];
        for k in 0..MANY {
            let (name, card) = NAMES[k % N];
            let of = &mut list[usize::from(k >= N || !card)];
            let j = of.iter().filter(|&&b| b == b'\n').count();
            of.extend_from_slice(format!("{j}|").as_bytes());
            of.extend_from_slice(name);
            of.push(b'\n');
        }
        c.preview_cards(&list[0]);
        c.set_pictures(&list[1]);
        c.preview_scroll(scroll);
        Self { c, fed: false }
    }
}

impl Program for RealGrid {
    fn title(&self) -> &'static str {
        self.c.title()
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        self.c.softkeys()
    }
    fn accent(&self) -> Option<Argb> {
        self.c.accent()
    }
    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        if !self.fed {
            self.fed = true;
            let all = thumbs();
            for k in 0..MANY {
                self.c.preview_thumb(cx, k, &raw565(&all, k % N), k == 2);
            }
        }
        self.c.draw(f, cx);
    }
    fn event(&mut self, e: rp_app::Event, cx: &Ctx) -> rp_app::Reply {
        self.c.event(e, cx)
    }
}
