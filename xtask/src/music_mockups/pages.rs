//! R1139 (the owner, 2026-12-25: "these pages are all also very boring"):
//! Artists, Genres and Lists three ways each, on the app's own page: its
//! band, player and tabs are what the app draws, and only the list between
//! them is replaced. What other apps do, and why ours differs:
//! docs/design/music-pages.md.
//!
//! The second go (the owner on the first, drawn faces, signs and coloured
//! tiles: "your design language looks too cartoony"): nothing here is
//! drawn. A page is its music's own photographs and covers, behind and
//! under the glass, and a record as the deck's. The photographs are read
//! from `RP_PREVIEW_PHOTOS` (256 x 256 RGB files, `a<k>`, `c<k><j>`, and
//! each blurred, `...b`), kept out of the repository: no real person's
//! picture is in it. Without the folder they are plain grey.

use super::redesign::image;
use super::{
    DIM, KeyState, Mock, ORB_BLUE, Rect, Sign, TEXT, W, in_box, keep, kept, kit, orb, over, painted,
};
use rp_app::{Cmd, Ctx, Frame};
use rp_app_music::{MusicApp, Tab};
use rp_draw::Image;

/// The list's place between the band and the player.
const TOP: u16 = 114;
const FOOT: u16 = 480;
const X: u16 = 8;
const WD: u16 = W - 16;

const WHITE: u32 = 0xF6_F8FB;
const PALE: u32 = 0xD4_DCE6;
fn ink(c: u32) -> rp_app::Argb {
    keep(0xFF00_0000 | c)
}

/// Photograph `name`, 256 a side.
fn photo(name: &str) -> &'static [u8] {
    use std::collections::HashMap;
    use std::sync::{LazyLock, Mutex};
    static ALL: LazyLock<Mutex<HashMap<String, &'static [u8]>>> = LazyLock::new(Mutex::default);
    ALL.lock().unwrap().entry(name.into()).or_insert_with(|| {
        let read = std::env::var_os("RP_PREVIEW_PHOTOS")
            .and_then(|d| std::fs::read(std::path::Path::new(&d).join(format!("{name}.rgb"))).ok())
            .filter(|b| b.len() == 256 * 256 * 3);
        Box::leak(
            read.unwrap_or_else(|| vec![0x60; 256 * 256 * 3])
                .into_boxed_slice(),
        )
    })
}

/// Its color at `u`, `v` (0 to 1), over a square `size` of it wide.
fn at(p: &[u8], u: f32, v: f32, size: f32) -> [f32; 3] {
    let mut c = [0.0; 3];
    for k in 0..9 {
        let (du, dv) = ((k % 3) as f32 - 1.0, (k / 3) as f32 - 1.0);
        let q = |t: f32, d: f32| ((t + d * size / 3.0) * 256.0).clamp(0.0, 255.0) as usize;
        let i = (q(v, dv) * 256 + q(u, du)) * 3;
        for (c, &b) in c.iter_mut().zip(&p[i..i + 3]) {
            *c += f32::from(b) / 255.0 / 9.0;
        }
    }
    c
}

/// A photograph filling `w` x `h`, cut about `mid` (its height, 0 to 1),
/// under glass: a bright rim, the sheen, dark at its foot over `foot`
/// pixels for its words.
fn pane(name: &str, w: u16, h: u16, mid: f32, foot: f32) -> &'static Image {
    piece(name, (w, h), mid, foot, (0, w))
}

/// The columns `cols` of one (a picture as wide as the page is more than
/// one image holds).
fn piece(name: &str, (w, h): (u16, u16), mid: f32, foot: f32, cols: (u16, u16)) -> &'static Image {
    let p = photo(name);
    kept(format!("r1139pane{name}{w}x{h}{foot}{cols:?}"), || {
        let (fw, fh) = (f32::from(w), f32::from(h));
        let k = 1.0 / fw.max(fh);
        let (u0, v0) = (
            0.5 - fw * k / 2.0,
            (mid - fh * k / 2.0).clamp(0.0, 1.0 - fh * k),
        );
        painted(cols.1, h, |x, y| {
            let x = x + f32::from(cols.0);
            let d = in_box(x, y, fw, fh, 8.0);
            if d < 0.0 {
                return [0.0; 4];
            }
            let c = at(p, u0 + x * k, v0 + y * k, k);
            let mut c = [c[0], c[1], c[2], 1.0];
            let t = ((y - (fh - foot * 1.5)) / (foot * 0.8)).clamp(0.0, 1.0);
            c = over(c, [0.02, 0.03, 0.05, 0.80 * t * t * (3.0 - 2.0 * t)]);
            sheen(c, x, y, fw, fh, d)
        })
    })
}

/// The glass over a picture: its shine across the top, its rim.
fn sheen(c: [f32; 4], x: f32, y: f32, w: f32, h: f32, d: f32) -> [f32; 4] {
    let line = h * (0.40 - 0.16 * x / w);
    let mut c = c;
    if y < line {
        c = over(c, [1.0, 1.0, 1.0, 0.05 + 0.13 * (1.0 - y / line)]);
    }
    if d < 1.2 {
        c = over(c, [0.92, 0.96, 1.0, 0.62 - 0.30 * y / h]);
    }
    c
}

/// A photograph's left end, gone into the glass under it to the right.
fn banner(name: &str, w: u16, h: u16) -> &'static Image {
    let p = photo(name);
    kept(format!("r1139banner{name}{w}x{h}"), || {
        let (fw, fh) = (f32::from(w), f32::from(h));
        let k = 1.0 / fw.max(fh);
        let v0 = (0.36 - fh * k / 2.0).max(0.0);
        painted(w, h, |x, y| {
            let d = in_box(x, y, fw + 20.0, fh, 8.0);
            if d < 0.0 {
                return [0.0; 4];
            }
            let c = at(p, x * k, v0 + y * k, k);
            let t = ((x / fw - 0.50) / 0.50).clamp(0.0, 1.0);
            let c = sheen([c[0], c[1], c[2], 1.0], x, y, fw, fh, 9.0);
            [c[0], c[1], c[2], 1.0 - t * t * (3.0 - 2.0 * t)]
        })
    })
}

/// A cover as a sleeve: its picture, the light on its edge.
fn sleeve(name: &str, n: u16) -> &'static Image {
    let p = photo(name);
    kept(format!("r1139sleeve{name}{n}"), || {
        let f = f32::from(n);
        painted(n, n, |x, y| {
            let c = at(p, x / f, y / f, 1.0 / f);
            let c = [c[0], c[1], c[2], 1.0];
            if x < 1.0 || y < 1.0 {
                over(c, [1.0, 1.0, 1.0, 0.45])
            } else if x > f - 1.0 || y > f - 1.0 {
                over(c, [0.0, 0.0, 0.0, 0.45])
            } else {
                over(c, [1.0, 1.0, 1.0, 0.10 * (1.0 - (x + y) / f).max(0.0)])
            }
        })
    })
}

/// A soft shadow a sleeve `n` a side throws on what is behind it.
fn shade(n: u16) -> &'static Image {
    kept(format!("r1139shade{n}"), || {
        let f = f32::from(n) + 16.0;
        painted(n + 16, n + 16, |x, y| {
            let e = x.min(y).min(f - x).min(f - y) / 14.0;
            [0.0, 0.0, 0.0, 0.62 * e.clamp(0.0, 1.0).powi(2)]
        })
    })
}

fn stand(f: &mut Frame, name: &str, n: u16, x: u16, y: u16) {
    image(f, x - 6, y - 5, shade(n));
    image(f, x, y, sleeve(name, n));
}

/// Covers one behind another, the first in front at the right.
fn fan(f: &mut Frame, names: &[&str], n: u16, right: u16, y: u16) {
    for (i, name) in names.iter().enumerate().rev() {
        stand(f, name, n, right - n - i as u16 * (n * 2 / 5), y);
    }
}

/// A record as the deck's: black, its grooves catching two fans of light,
/// its label the cover's own middle.
fn record(name: &str, n: u16) -> &'static Image {
    let p = photo(name);
    kept(format!("r1139record{name}{n}"), || {
        let h = f32::from(n) / 2.0;
        painted(n, n, |x, y| {
            let (u, v) = ((x - h) / h, (y - h) / h);
            let r = u.hypot(v);
            let edge = ((1.0 - r) * h).clamp(0.0, 1.0);
            if r < 0.05 {
                return [0.02, 0.02, 0.03, 1.0];
            }
            if r < 0.34 {
                let c = at(p, 0.5 + u * 1.2, 0.5 + v * 1.2, 1.2 / h);
                return [c[0], c[1], c[2], 1.0];
            }
            let a = v.atan2(u);
            let fan = (2.0 * (a + 0.9)).cos().max(0.0).powi(10);
            let groove = 0.5 + 0.5 * (r * h * 2.1).sin();
            let gap = if (r - 0.62).abs() < 0.012 || (r - 0.80).abs() < 0.012 {
                0.4
            } else {
                1.0
            };
            let k = (0.045 + 0.02 * groove) + fan * (0.30 + 0.20 * groove) * gap;
            let rim = if r > 0.97 { 0.20 } else { 0.0 };
            [k + rim, k * 1.02 + rim, k * 1.08 + rim, edge]
        })
    })
}

/// A shelf of black glass `w` x `h`: what stands on it (`names`, `n` a side)
/// is seen again in it, the lip along its foot bright.
fn shelf(names: &[&str], n: u16, w: u16, h: u16) -> &'static Image {
    let ps: Vec<_> = names.iter().map(|a| photo(a)).collect();
    kept(format!("r1139shelf{names:?}{w}x{h}"), || {
        let (fw, fh, fnn) = (f32::from(w), f32::from(h), f32::from(n));
        let floor = fnn + 10.0;
        painted(w, h, |x, y| {
            let d = in_box(x, y, fw, fh, 8.0);
            if d < 0.0 {
                return [0.0; 4];
            }
            let mut c = if y < floor {
                // the wall behind, lit from above
                let k = 0.05 + 0.13 * (1.0 - y / floor) * (1.0 - (x / fw - 0.35).abs());
                [k * 0.92, k * 1.02, k * 1.22, 0.93]
            } else {
                let t = (y - floor) / (fh - floor);
                let mut c = [0.03, 0.035, 0.05, 0.97];
                for (i, p) in ps.iter().enumerate() {
                    let x0 = 12.0 + i as f32 * (fnn + 8.0);
                    if (x0..x0 + fnn).contains(&x) {
                        let q = at(p, (x - x0) / fnn, 1.0 - (y - floor) / fnn, 1.0 / fnn);
                        c = over(c, [q[0], q[1], q[2], 0.42 * (1.0 - t).max(0.0)]);
                    }
                }
                if y < floor + 1.2 {
                    c = over(c, [0.75, 0.86, 1.0, 0.55]);
                }
                c
            };
            if d < 1.2 {
                c = over(c, [0.92, 0.96, 1.0, 0.55 - 0.25 * y / fh]);
            }
            c
        })
    })
}

const ARTISTS: [(&[u8], &[u8], &[u8]); 6] = [
    (b"Garth Brooks", b"3 albums", b"3 albums, 34 songs"),
    (b"Big & Rich", b"1 album", b"1 album, 13 songs"),
    (b"Johnny Cash", b"2 albums", b"2 albums, 26 songs"),
    (b"Alan Jackson", b"2 albums", b"2 albums, 21 songs"),
    (b"Paul McCartney", b"1 album", b"1 album, 11 songs"),
    (b"George Strait", b"2 albums", b"2 albums, 24 songs"),
];
/// Each one's covers.
const THEIRS: [&[&str]; 6] = [
    &[],
    &["c11"],
    &["c22", "c21"],
    &["c33", "c31"],
    &["c42"],
    &["c50", "c51"],
];

fn a_artists(f: &mut Frame, cx: &Ctx) {
    for (k, (name, few, _)) in ARTISTS.iter().enumerate() {
        let (c, r) = (k as u16 % 3, k as u16 / 3);
        let r = Rect::new(X + c * 156, TOP + r * 184, 152, 180);
        image(f, r.x, r.y, pane(&format!("a{k}"), r.w, r.h, 0.4, 44.0));
        kit::centred(f, r, r.y + 152, cx.fonts.ui, ink(WHITE), name);
        kit::centred(f, r, r.y + 170, cx.fonts.label, ink(PALE), few);
    }
}

fn b_artists(f: &mut Frame, cx: &Ctx) {
    for (i, k) in [1usize, 2, 3, 5].into_iter().enumerate() {
        let (name, _, note) = &ARTISTS[k];
        let r = Rect::new(X, TOP + i as u16 * 92, WD, 88);
        kit::panel(f, cx, r);
        image(f, r.x + 1, r.y + 1, banner(&format!("a{k}"), 176, 86));
        kit::text(f, r.x + 160, r.y + 42, cx.fonts.title, TEXT, name);
        kit::text(f, r.x + 160, r.y + 68, cx.fonts.label, DIM, note);
        fan(f, THEIRS[k], 58, r.right() - 14, r.y + 15);
    }
}

fn c_artists(f: &mut Frame, cx: &Ctx) {
    let r = Rect::new(X, TOP, WD, 252);
    for k in 0..4 {
        let cols = (k * r.w / 4, r.w / 4);
        image(
            f,
            r.x + cols.0,
            r.y,
            piece("a3", (r.w, r.h), 0.30, 96.0, cols),
        );
    }
    kit::text(
        f,
        r.x + 18,
        r.y + 200,
        cx.fonts.title,
        ink(WHITE),
        ARTISTS[3].0,
    );
    kit::text(
        f,
        r.x + 18,
        r.y + 226,
        cx.fonts.label,
        ink(PALE),
        ARTISTS[3].2,
    );
    fan(f, THEIRS[3], 62, r.right() - 84, r.y + 176);
    image(f, r.right() - 70, r.y + 180, orb(54, ORB_BLUE, Sign::Play));
    for (i, k) in [1usize, 2, 3, 4, 5].into_iter().enumerate() {
        let g = Rect::new(X + i as u16 * 94, r.bottom() + 6, 88, FOOT - r.bottom() - 6);
        image(f, g.x, g.y, pane(&format!("a{k}"), g.w, g.h, 0.35, 24.0));
        let last = ARTISTS[k].0.rsplit(|&c| c == b' ').next().unwrap_or(b"");
        kit::centred(f, g, g.bottom() - 10, cx.fonts.ui, ink(WHITE), last);
        if k == 3 {
            f.push(Cmd::Tint {
                r: Rect::new(g.x + 6, g.bottom() - 4, g.w - 12, 3),
                color: keep(0xFF5A_C8FF),
            });
        }
    }
}

/// A genre or a playlist: its words, the photograph it is known by, its
/// covers.
type Kind = (
    &'static [u8],
    &'static [u8],
    &'static str,
    &'static [&'static str],
);
const GENRES: [Kind; 4] = [
    (
        b"Country",
        b"5 artists, 118 songs",
        "a5",
        &["c50", "c33", "c22", "c51", "c11"],
    ),
    (b"Rock", b"1 artist, 11 songs", "a4", &["c42", "c41"]),
    (b"Gospel", b"2 artists, 15 songs", "c32", &["c32", "c21"]),
    (
        b"Live",
        b"2 artists, 28 songs",
        "a0",
        &["c30", "c11", "c10"],
    ),
];

fn a_genres(f: &mut Frame, cx: &Ctx) {
    for (k, (name, note, by, covers)) in GENRES.iter().enumerate() {
        let (c, r) = (k as u16 % 2, k as u16 / 2);
        let r = Rect::new(X + c * 234, TOP + r * 184, 230, 180);
        image(f, r.x, r.y, pane(&format!("{by}b"), r.w, r.h, 0.45, 84.0));
        for (i, n) in covers.iter().take(3).enumerate().rev() {
            let (n_, i) = ([92, 78, 66][i], i as u16);
            stand(f, n, n_, r.x + 16 + i * 62, r.y + 22 + (92 - n_) / 2);
        }
        kit::text(f, r.x + 16, r.y + 146, cx.fonts.title, ink(WHITE), name);
        kit::text(f, r.x + 16, r.y + 168, cx.fonts.label, ink(PALE), note);
    }
}

fn b_genres(f: &mut Frame, cx: &Ctx) {
    for (k, (name, note, by, covers)) in GENRES.iter().enumerate() {
        let r = Rect::new(X, TOP + k as u16 * 92, WD, 88);
        kit::panel(f, cx, r);
        image(f, r.x + 1, r.y + 1, banner(by, 176, 86));
        kit::text(f, r.x + 160, r.y + 42, cx.fonts.title, TEXT, name);
        kit::text(f, r.x + 160, r.y + 68, cx.fonts.label, DIM, note);
        fan(
            f,
            &covers[..covers.len().min(3)],
            58,
            r.right() - 14,
            r.y + 15,
        );
    }
}

fn shelves(f: &mut Frame, cx: &Ctx, rows: &[Kind]) {
    for (k, (name, note, _, covers)) in rows.iter().take(3).enumerate() {
        let r = Rect::new(X, TOP + k as u16 * 123, WD, 119);
        let n = 74;
        image(f, r.x, r.y, shelf(covers, n, r.w, r.h));
        for (i, c) in covers.iter().enumerate() {
            image(f, r.x + 12 + i as u16 * (n + 8), r.y + 10, sleeve(c, n));
        }
        kit::text(f, r.x + 14, r.y + 108, cx.fonts.ui, ink(WHITE), name);
        let w = cx.fonts.label.width(note);
        kit::text(
            f,
            r.right() - 14 - w,
            r.y + 107,
            cx.fonts.label,
            ink(PALE),
            note,
        );
    }
}

fn c_genres(f: &mut Frame, cx: &Ctx) {
    shelves(f, cx, &GENRES);
}

/// The Spotify page's four ways in (the owner, 2026-12-25, a photo of the
/// page: "not sure why its called that, should just be Spotify").
const SPOTIFY: [Kind; 4] = [
    (b"Liked Songs", b"212 songs", "c22b", &["c22", "c50", "c33"]),
    (b"Albums", b"18 albums", "c13b", &["c13", "c31", "c42"]),
    (b"Playlists", b"9 playlists", "c30b", &["c30", "c51", "c11"]),
    (
        b"Recently Played",
        b"Man on the Run",
        "c42b",
        &["c42", "c32", "c10"],
    ),
];

/// The search, across the page's top.
fn search(f: &mut Frame, cx: &Ctx) {
    let r = Rect::new(X, TOP, WD, 44);
    kit::key(f, cx, r, KeyState::Rest);
    kit::text(f, r.x + 16, r.y + 28, cx.fonts.ui, TEXT, b"Search Spotify");
    let what = b"songs, albums, playlists, artists";
    let w = cx.fonts.label.width(what);
    kit::text(f, r.right() - 14 - w, r.y + 27, cx.fonts.label, DIM, what);
}
const UNDER: u16 = TOP + 50;

/// As the owner's Genres (A): each its covers, in their own blurred light.
fn a_lists(f: &mut Frame, cx: &Ctx) {
    search(f, cx);
    for (k, (name, note, by, covers)) in SPOTIFY.iter().enumerate() {
        let (c, r) = (k as u16 % 2, k as u16 / 2);
        let r = Rect::new(X + c * 234, UNDER + r * 159, 230, 155);
        image(f, r.x, r.y, pane(by, r.w, r.h, 0.45, 76.0));
        for (i, n) in covers.iter().enumerate().rev() {
            let (n_, i) = ([78, 68, 58][i], i as u16);
            stand(f, n, n_, r.x + 16 + i * 60, r.y + 16 + (78 - n_) / 2);
        }
        kit::text(f, r.x + 16, r.y + 124, cx.fonts.ui, ink(WHITE), name);
        kit::text(f, r.x + 16, r.y + 144, cx.fonts.label, ink(PALE), note);
    }
}

/// As the owner's Artists (C): what was played last large, ready to go on,
/// the other three under it.
fn b_lists(f: &mut Frame, cx: &Ctx) {
    search(f, cx);
    let r = Rect::new(X, UNDER, WD, 186);
    for k in 0..4 {
        let cols = (k * r.w / 4, r.w / 4);
        let p = piece("a4", (r.w, r.h), 0.34, 74.0, cols);
        image(f, r.x + cols.0, r.y, p);
    }
    let say = b"RECENTLY PLAYED";
    kit::text(f, r.x + 18, r.y + 118, cx.fonts.label, ink(PALE), say);
    kit::text(
        f,
        r.x + 18,
        r.y + 148,
        cx.fonts.title,
        ink(WHITE),
        b"Man on the Run",
    );
    kit::text(
        f,
        r.x + 18,
        r.y + 171,
        cx.fonts.label,
        ink(PALE),
        b"Paul McCartney",
    );
    fan(f, &["c42", "c32"], 62, r.right() - 84, r.y + 112);
    image(f, r.right() - 70, r.y + 116, orb(54, ORB_BLUE, Sign::Play));
    for (i, (name, note, by, _)) in SPOTIFY.iter().take(3).enumerate() {
        let y = r.bottom() + 6;
        let g = Rect::new(X + i as u16 * 156, y, 152, FOOT - y);
        image(f, g.x, g.y, pane(&by[..3], g.w, g.h, 0.45, 44.0));
        kit::centred(f, g, g.bottom() - 28, cx.fonts.ui, ink(WHITE), name);
        kit::centred(f, g, g.bottom() - 9, cx.fonts.label, ink(PALE), note);
    }
}

/// A sleeve with its record part-way out, as the deck's, for each.
fn c_lists(f: &mut Frame, cx: &Ctx) {
    search(f, cx);
    for (k, (name, note, _, covers)) in SPOTIFY.iter().enumerate() {
        let (c, r) = (k as u16 % 2, k as u16 / 2);
        let r = Rect::new(X + c * 234, UNDER + r * 159, 230, 155);
        kit::panel(f, cx, r);
        image(f, r.x + 104, r.y + 12, record(covers[0], 96));
        stand(f, covers[0], 98, r.x + 24, r.y + 11);
        kit::text(f, r.x + 14, r.y + 130, cx.fonts.ui, TEXT, name);
        kit::text(f, r.x + 14, r.y + 147, cx.fonts.label, DIM, note);
    }
}

struct Shown {
    app: MusicApp,
    list: Option<fn(&mut Frame, &Ctx)>,
}

impl rp_app::Program for Shown {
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
    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        let Some(list) = self.list else {
            return self.app.draw(f, cx);
        };
        let mut own = Box::new(Frame::new());
        self.app.draw(&mut own, cx);
        let old = |r: Rect| r.y >= TOP - 4 && r.bottom() <= FOOT + 2;
        for c in own.cmds() {
            match *c {
                Cmd::Clip { .. } | Cmd::Moving { .. } => {}
                c if old(c.bounds(&own)) => {}
                Cmd::Text {
                    x,
                    baseline,
                    font,
                    color,
                    text,
                } => {
                    // (the page and its tab take the name of what they hold)
                    let (mut x, mut t) = (x, own.text_of(text));
                    if t == b"Lists" {
                        t = b"Spotify";
                        if baseline > 500 {
                            x -= 8;
                        }
                    } else if t == b"0 playlists" {
                        t = b"9 playlists, 18 albums";
                    }
                    f.text(x, baseline, font, color, t);
                }
                c => f.push(c),
            }
        }
        list(f, cx);
    }
    fn event(&mut self, e: rp_app::Event, cx: &Ctx) -> rp_app::Reply {
        self.app.event(e, cx)
    }
}

pub(super) fn mocks() -> Vec<Mock> {
    type Draw = fn(&mut Frame, &Ctx);
    let looks: [(&str, Tab, Option<Draw>); 12] = [
        ("r1139-artists-now", Tab::Artists, None),
        ("r1139-artists-a", Tab::Artists, Some(a_artists)),
        ("r1139-artists-b", Tab::Artists, Some(b_artists)),
        ("r1139-artists-c", Tab::Artists, Some(c_artists)),
        ("r1139-genres-now", Tab::Genres, None),
        ("r1139-genres-a", Tab::Genres, Some(a_genres)),
        ("r1139-genres-b", Tab::Genres, Some(b_genres)),
        ("r1139-genres-c", Tab::Genres, Some(c_genres)),
        ("r1139-lists-now", Tab::Lists, None),
        ("r1139-lists-a", Tab::Lists, Some(a_lists)),
        ("r1139-lists-b", Tab::Lists, Some(b_lists)),
        ("r1139-lists-c", Tab::Lists, Some(c_lists)),
    ];
    const LIB: &[u8] = b"0|Blue Hour|Northwind|Harbor Lights|1|214\n1|Coastline|Northwind|Harbor Lights|2|188\n2|Driftwood|Juniper Lane|Open Roads|1|240\n3|Bells at Midnight|Carol Rivers|Winter Songs|1|180\n4|Afterglow|Mesa Verde|Desert Radio|1|251\n5|Slow River|Hollis Grant|Slow River|1|244\n6|Wildfire Season|Ada Moreno|Wildfire Season|1|218\n";
    const PLAYER: &[u8] = b"P 1 61 188 1 1 1 220\nQ 0 00010203040506\n";
    let mut all = Vec::new();
    for (suffix, look) in [
        ("", rp_weather::settings::Appearance::Light),
        ("-dark", rp_weather::settings::Appearance::Dark),
    ] {
        for (name, tab, list) in looks {
            all.push(Mock {
                name: Box::leak(format!("{name}{suffix}").into_boxed_str()),
                what: "R1139: Artists, Genres and Lists, three ways each",
                prepare: Box::new(move |s| {
                    s.set_appearance(look);
                    let mut app = MusicApp::new(rp_app::system::System::DEFAULT);
                    app.show_music_app(tab, LIB, PLAYER);
                    crate::app_mockups::open(s, Shown { app, list });
                }),
            });
        }
    }
    all
}
