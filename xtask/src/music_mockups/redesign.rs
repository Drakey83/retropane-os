//! R813 (the owner, 2026-12-15: "the music app and card. are both very bad
//! and not well designed in form or function, I do like the hero and the
//! animation though"): the library and the card three ways each, the hero
//! (the record stage) kept in all.
//!
//! The audit of the built screens (kit os-0038's code):
//! - Songs shows four songs of 640 rows of screen: a band repeating the
//!   title bar's "Music", a mini player and a search field come first, and
//!   all three scroll away, the player with them.
//! - Albums shows one row of sleeves and leaves a third of the page empty.
//! - The mini player's keys are words; the deck's are glass orbs.
//! - The letters down the side are 15 px tall, under a fingertip's size.
//! - Playlists are inside Songs, with no page of their own.
//! - The card is mostly settings (where it plays, finding covers): no
//!   cover, no record, no seek bar.
//!
//! Iterate, don't imitate (rule 0), what others do:
//! - **Windows Media Player 11** (Vista's): covers everywhere in the
//!   library, each album's songs beside its sleeve (B's Songs).
//! - **WMP 12, Apple, Spotify, YouTube Music:** browsing and playing apart,
//!   a small player that never leaves the browsing page and opens the whole
//!   one (A and B's dock).
//! - **iPod's Cover Flow**, sleeves on a black floor (B's Albums).
//! - **Windows Phone's jump list:** a tap on a letter opens them all at a
//!   finger's size (A's letters).
//! - **Ours:** the sleeves are real objects on glass shelves, the dock is
//!   the deck's own black glass with the song's place along its top edge,
//!   and the whole list moves by the 2700G with the dock standing still.

use super::{
    ALBUM, DIM, KeyState, MARGIN, Mock, ORB_BLUE, ORB_SMOKE, Rect, Sign, TEXT, W, WIDE, cover_rgb,
    glass_seek, in_box, keep, kept, kit, orb, over, painted, r805_dock, r805_song, r805_stage,
    sleeve_at, still, vinyl,
};
use rp_app::{Cmd, Ctx, Frame};
use rp_draw::Image;

/// The made albums: name, artist, songs.
const ALBUMS: [(&[u8], &[u8], &[u8]); 9] = [
    (b"Harbor Lights", b"The Northwinds", b"11"),
    (b"Paper Suns", b"Mara Vale", b"9"),
    (b"Blue Transit", b"Station Four", b"12"),
    (b"Night Garden", b"Low Tide Club", b"10"),
    (b"Signal Fires", b"The Northwinds", b"8"),
    (b"Slow Weather", b"Ida Crane", b"10"),
    (b"Open Circle", b"Otto Lind", b"13"),
    (b"Evergreen", b"Pine & Wire", b"9"),
    (b"Second Moon", b"Mara Vale", b"11"),
];

/// The made songs: title, artist, time, album.
/// A song: title, artist, length, its cover.
type Song = (&'static [u8], &'static [u8], &'static [u8], usize);
const SONGS: [Song; 8] = [
    (b"All the Way Down", b"Ida Crane", b"3:48", 5),
    (b"Almost Summer", b"Mara Vale", b"4:02", 1),
    (b"Antenna", b"Station Four", b"3:21", 2),
    (b"Back to the Harbor", b"The Northwinds", b"5:10", 0),
    (b"Black Water", b"Low Tide Club", b"4:37", 3),
    (b"Blue Transit", b"Station Four", b"6:05", 2),
    (b"Breakers", b"The Northwinds", b"3:55", 4),
    (b"Bright Morning", b"Pine & Wire", b"2:58", 7),
];

/// Album `k`'s made picture at (`u`, `v`): no real album's is in the
/// repository.
fn art(k: usize, u: f32, v: f32) -> [f32; 3] {
    let (dx, dy) = (u - 0.5, v - 0.5);
    let r = (dx * dx + dy * dy).sqrt();
    let mix = |a: [f32; 3], b: [f32; 3], t: f32| {
        let t = t.clamp(0.0, 1.0);
        [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
    };
    match k % 9 {
        0 => cover_rgb(u, v),
        // paper suns: rings of cream and red from a corner
        1 => {
            let d = ((u - 0.2).powi(2) + (v - 0.85).powi(2)).sqrt();
            if (d * 7.0).fract() < 0.5 {
                mix([0.93, 0.36, 0.22], [0.80, 0.20, 0.22], d)
            } else {
                [0.97, 0.90, 0.76]
            }
        }
        // a transit map's lines on navy
        2 => {
            let s = ((u + v) * 4.0).fract();
            if (u + v * 0.35 - 0.62).abs() < 0.035 {
                [0.98, 0.78, 0.20]
            } else if s < 0.16 {
                [0.20, 0.72, 0.84]
            } else {
                mix([0.05, 0.10, 0.28], [0.08, 0.24, 0.46], v)
            }
        }
        // a moon over leaves
        3 => {
            let leaf = 0.72 + 0.10 * (u * 17.0).sin() + 0.05 * (u * 41.0).sin();
            if v > leaf {
                [0.02, 0.10, 0.08]
            } else if ((u - 0.66).powi(2) + (v - 0.30).powi(2)).sqrt() < 0.15 {
                [0.95, 0.95, 0.84]
            } else {
                mix([0.05, 0.08, 0.20], [0.10, 0.38, 0.40], v)
            }
        }
        // embers: dots growing toward the foot
        4 => {
            let (cx, cy) = ((u * 9.0).fract() - 0.5, (v * 9.0).fract() - 0.5);
            if (cx * cx + cy * cy).sqrt() < 0.12 + 0.36 * v {
                mix([0.98, 0.70, 0.22], [0.92, 0.24, 0.10], v)
            } else {
                [0.10, 0.06, 0.07]
            }
        }
        // weather: soft bands
        5 => {
            let w = v + 0.05 * (u * 7.0 + v * 4.0).sin();
            let t = ((w * 6.0).sin() * 0.5 + 0.5) * 0.9;
            mix([0.86, 0.60, 0.70], [0.36, 0.46, 0.74], t)
        }
        // one bright ring
        6 => {
            if (r - 0.30).abs() < 0.045 {
                [0.98, 0.98, 1.0]
            } else {
                mix([0.48, 0.20, 0.66], [0.16, 0.08, 0.34], u * 0.5 + v * 0.5)
            }
        }
        // three firs
        7 => {
            let tree = |x: f32, top: f32| v > top && (u - x).abs() < (v - top) * 0.34;
            if tree(0.28, 0.30) || tree(0.74, 0.38) {
                [0.08, 0.30, 0.20]
            } else if tree(0.50, 0.16) {
                [0.12, 0.42, 0.27]
            } else {
                mix([0.94, 0.90, 0.74], [0.72, 0.84, 0.70], v)
            }
        }
        // two moons
        _ => {
            let a = ((u - 0.40).powi(2) + (v - 0.46).powi(2)).sqrt() < 0.24;
            let b = ((u - 0.60).powi(2) + (v - 0.54).powi(2)).sqrt() < 0.24;
            match (a, b) {
                (true, true) => [0.96, 0.94, 0.90],
                (true, false) => [0.22, 0.52, 0.80],
                (false, true) => [0.94, 0.44, 0.34],
                _ => [0.14, 0.15, 0.19],
            }
        }
    }
}

/// Album `k`'s sleeve standing up, `size` a side (the hero's card,
/// laminate and shadow).
fn stand(k: usize, size: u16) -> &'static Image {
    kept(format!("r813stand{k}-{size}"), || {
        let n = f32::from(size);
        painted(size + 14, size + 14, |x, y| {
            sleeve_at(x, y, n, |u, v| art(k, u, v))
        })
    })
}

/// Album `k`'s small flat cover for a row.
pub(super) fn thumb(k: usize, size: u16) -> &'static Image {
    kept(format!("r813thumb{k}-{size}"), || {
        let n = f32::from(size);
        painted(size, size, |x, y| {
            let c = art(k, x / n, y / n);
            let c = [c[0], c[1], c[2], 1.0];
            if in_box(x, y, n, n, 0.0) < 1.0 {
                over(c, [1.0, 1.0, 1.0, 0.35])
            } else if y < n * (0.55 - 0.3 * x / n) {
                over(c, [1.0, 1.0, 1.0, 0.14])
            } else {
                c
            }
        })
    })
}

pub(super) fn image(f: &mut Frame, x: u16, y: u16, img: &'static Image) {
    f.push(Cmd::Image { x, y, img });
}

/// The deck's black glass as a slab with a corner of `rad`.
pub(super) fn slab(w: u16, h: u16, rad: f32) -> &'static Image {
    kept(format!("r813slab{w}x{h}"), || {
        let (fw, fh) = (f32::from(w), f32::from(h));
        painted(w, h, |x, y| {
            let d = in_box(x, y, fw, fh, rad);
            if d < 0.0 {
                return [0.0; 4];
            }
            if d < 1.1 {
                return [0.72, 0.78, 0.86, 0.70];
            }
            let t = y / fh;
            let v = 0.13 - 0.09 * t;
            let mut c = [v * 0.9, v, v * 1.15, 0.90];
            if t < 0.48 {
                c = over(c, [1.0, 1.0, 1.0, 0.18 - 0.11 * (t / 0.48)]);
            }
            let foot = (t - 0.6).max(0.0) / 0.4;
            over(c, [0.20, 0.55, 1.0, 0.16 * foot * foot])
        })
    })
}

/// A glass shelf's front edge, `w` wide, the light of the room along it.
pub(super) fn shelf(w: u16) -> &'static Image {
    kept(format!("r813shelf{w}"), || {
        let fw = f32::from(w);
        painted(w, 14, |x, y| {
            let end = (x.min(fw - x) / 24.0).clamp(0.0, 1.0);
            if y < 1.2 {
                [1.0, 1.0, 1.0, 0.85 * end]
            } else if y < 6.0 {
                let glint = (1.0 - ((x / fw - 0.28).abs() * 5.0)).max(0.0);
                [0.62 + 0.3 * glint, 0.80, 0.92, 0.55 * end]
            } else if y < 7.2 {
                [0.0, 0.0, 0.0, 0.55 * end]
            } else {
                [0.0, 0.0, 0.0, 0.30 * end * (1.0 - (y - 7.2) / 6.8)]
            }
        })
    })
}

/// A looking glass for the search key.
pub(super) fn glass_sign(size: u16) -> &'static Image {
    kept(format!("r813search{size}"), || {
        let n = f32::from(size);
        painted(size, size, |x, y| {
            let (u, v) = (x / n, y / n);
            let r = ((u - 0.42).powi(2) + (v - 0.42).powi(2)).sqrt();
            let on_handle = u + v > 1.22 && (u - v).abs() < 0.10 && u < 0.92 && v < 0.92;
            if (r - 0.26).abs() < 0.055 || on_handle {
                [0.94, 0.95, 0.96, 1.0]
            } else {
                [0.0; 4]
            }
        })
    })
}

const TABS: [&[u8]; 5] = [b"Albums", b"Songs", b"Artists", b"Genres", b"Lists"];
/// The dock's top row.
const DOCK_Y: u16 = 526;

/// The page: the wallpaper darkened, the library's tabs and the search key
/// at the top of it (in the place of the band that said "Music" twice).
fn page(f: &mut Frame, cx: &Ctx, on: usize) {
    f.push(Cmd::Tint {
        r: Rect::new(0, 36, W, 564),
        color: keep(0x5800_0000),
    });
    tabs(f, cx, 40, on);
}

fn tabs(f: &mut Frame, cx: &Ctx, y: u16, on: usize) {
    let bar = Rect::new(8, y, W - 16, 42);
    image(f, bar.x, bar.y, slab(bar.w, bar.h, 10.0));
    let w = (bar.w - 48) / 5;
    for (k, name) in TABS.iter().enumerate() {
        let r = Rect::new(bar.x + 2 + k as u16 * w, bar.y, w, bar.h);
        if k == on {
            kit::key(
                f,
                cx,
                Rect::new(r.x + 2, r.y + 4, r.w - 4, r.h - 8),
                KeyState::On,
            );
        }
        kit::centred(f, r, r.y + 27, cx.fonts.ui, keep(0xFFF0_F2F4), name);
    }
    image(f, bar.right() - 38, bar.y + 8, glass_sign(26));
}

/// The player that never leaves: the song's cover, its names, play and
/// next, the song's place along its top edge. A tap on the rest of it opens
/// the stage; it stands still while the list above it moves.
fn dock(f: &mut Frame, cx: &Ctx) {
    let r = Rect::new(8, DOCK_Y, W - 16, 70);
    image(f, r.x, r.y, slab(r.w, r.h, 10.0));
    image(f, r.x + 46, r.y + 9, vinyl(52, 24));
    image(f, r.x + 8, r.y + 7, thumb(0, 56));
    let x = r.x + 108;
    kit::text(
        f,
        x,
        r.y + 30,
        cx.fonts.ui,
        keep(0xFFF0_F2F4),
        b"Back to the Harbor",
    );
    kit::text(
        f,
        x,
        r.y + 53,
        cx.fonts.label,
        keep(0xFFCC_D3DA),
        b"The Northwinds",
    );
    image(f, r.right() - 110, r.y + 10, orb(52, ORB_BLUE, Sign::Pause));
    image(f, r.right() - 50, r.y + 15, orb(42, ORB_SMOKE, Sign::Next));
    // the song's place
    f.push(Cmd::Fill {
        r: Rect::new(r.x + 10, r.y, r.w - 20, 3),
        color: keep(0xFF20_262C),
    });
    f.push(Cmd::Fill {
        r: Rect::new(r.x + 10, r.y, (r.w - 20) * 2 / 5, 3),
        color: keep(0xFF4F_B4F5),
    });
}

/// The cue he picked (R809 B), clear of the dock.
fn more(f: &mut Frame, cx: &Ctx, y: u16, word: &[u8]) {
    let r = Rect::new(W / 2 - 80, y, 160, 28);
    kit::key(f, cx, r, KeyState::Rest);
    kit::centred(f, r, r.y + 19, cx.fonts.label, TEXT, word);
    kit::arrow(f, r.right() - 26, r.y + 11, true, TEXT);
}

/// One song: its cover, its names, its time.
fn song(f: &mut Frame, cx: &Ctx, r: Rect, k: usize, on: bool) {
    let (title, artist, time, al) = SONGS[k];
    if on {
        kit::key(f, cx, r, KeyState::On);
    }
    image(f, r.x + 8, r.y + 4, thumb(al, 44));
    kit::text(f, r.x + 64, r.y + 23, cx.fonts.ui, TEXT, title);
    kit::text(f, r.x + 64, r.y + 43, cx.fonts.label, DIM, artist);
    kit::right(f, r.right() - 14, r.y + 32, cx.fonts.label, DIM, time);
}

/// A letter's heading: a key, the way to every letter.
fn letter(f: &mut Frame, cx: &Ctx, x: u16, y: u16, c: u8) {
    let r = Rect::new(x, y, 44, 26);
    kit::key(f, cx, r, KeyState::Rest);
    kit::centred(f, r, r.y + 19, cx.fonts.ui, TEXT, &[c]);
}

/// A, Songs: seven songs where four were, each with its cover.
fn a_songs(f: &mut Frame, cx: &Ctx) {
    page(f, cx, 1);
    let g = Rect::new(MARGIN, 88, WIDE, 2 * 30 + 7 * 52 + 6);
    kit::panel(f, cx, g);
    let mut y = g.y + 4;
    for (c, ks) in [(b'A', 0..3), (b'B', 3..7)] {
        letter(f, cx, g.x + 8, y, c);
        y += 30;
        for k in ks {
            song(f, cx, Rect::new(g.x, y, g.w, 52), k, k == 3);
            y += 52;
        }
    }
    dock(f, cx);
}

/// A, the letters: a tap on any heading; the ones with no song dimmed.
fn a_letters(f: &mut Frame, cx: &Ctx) {
    page(f, cx, 1);
    let g = Rect::new(MARGIN, 96, WIDE, 416);
    kit::panel(f, cx, g);
    let letters = b"#ABCDEFGHIJKLMNOPQRSTUVWXYZ";
    for (k, c) in letters.iter().enumerate() {
        let (col, row) = (k as u16 % 5, k as u16 / 5);
        let r = Rect::new(g.x + 14 + col * 85, g.y + 14 + row * 65, 80, 58);
        let none = b"#QUXZ".contains(c);
        let st = if *c == b'B' {
            KeyState::On
        } else {
            KeyState::Rest
        };
        if !none {
            kit::key(f, cx, r, st);
        }
        kit::centred(
            f,
            r,
            r.y + 40,
            cx.fonts.title,
            if none { DIM } else { TEXT },
            &[*c],
        );
    }
    dock(f, cx);
}

/// A, Albums: the sleeves standing on two glass shelves.
fn a_albums(f: &mut Frame, cx: &Ctx) {
    page(f, cx, 0);
    for row in 0..2u16 {
        let y = 94 + row * 202;
        let base = y + 132;
        // the words' own glass, under the shelf
        kit::panel(f, cx, Rect::new(8, base + 10, W - 16, 50));
        for col in 0..3u16 {
            let k = usize::from(row * 3 + col);
            let x = 22 + col * 151;
            image(f, x, y - 2, stand(k, 134));
            let (name, artist, _) = ALBUMS[k];
            kit::fitted(f, x, base + 31, cx.fonts.ui, TEXT, name, 138);
            kit::fitted(f, x, base + 51, cx.fonts.label, DIM, artist, 138);
        }
        image(f, 8, base + 1, shelf(W - 16));
    }
    more(f, cx, 494, b"3 MORE");
    dock(f, cx);
}

/// A, one album: its sleeve with the record half out, play and shuffle,
/// its songs.
fn a_album(f: &mut Frame, cx: &Ctx) {
    page(f, cx, 0);
    let g = Rect::new(MARGIN, 88, WIDE, 174);
    kit::panel(f, cx, g);
    image(f, g.x + 76, g.y + 18, vinyl(138, 24));
    image(f, g.x + 12, g.y + 12, stand(0, 148));
    let x = g.x + 226;
    f.text(x, g.y + 38, cx.fonts.title, TEXT, b"Harbor Lights");
    kit::text(f, x, g.y + 64, cx.fonts.ui, DIM, b"The Northwinds");
    kit::text(f, x, g.y + 88, cx.fonts.label, DIM, b"11 SONGS, 46 MIN");
    image(f, x, g.y + 102, orb(58, ORB_BLUE, Sign::Play));
    let r = Rect::new(x + 72, g.y + 112, 124, 40);
    kit::key(f, cx, r, KeyState::Rest);
    kit::centred(f, r, r.y + 25, cx.fonts.label, TEXT, b"SHUFFLE");
    let t = Rect::new(MARGIN, g.bottom() + 6, WIDE, 5 * 44 + 6);
    kit::panel(f, cx, t);
    for (k, (n, title, time)) in [
        (b"1", &b"Lanterns"[..], b"4:11"),
        (b"2", b"Back to the Harbor", b"5:10"),
        (b"3", b"Seawall", b"3:32"),
        (b"4", b"Night Ferry", b"4:48"),
        (b"5", b"Rope and Tar", b"3:07"),
    ]
    .iter()
    .enumerate()
    {
        let r = Rect::new(t.x, t.y + 3 + k as u16 * 44, t.w, 44);
        if k == 1 {
            kit::key(f, cx, r, KeyState::On);
        }
        kit::text(f, r.x + 16, r.y + 28, cx.fonts.label, DIM, *n);
        kit::text(f, r.x + 46, r.y + 28, cx.fonts.ui, TEXT, title);
        kit::right(f, r.right() - 14, r.y + 28, cx.fonts.label, DIM, *time);
    }
    more(f, cx, 496, b"6 MORE");
    dock(f, cx);
}

/// A sleeve turned away on its upright edge: its near edge `h` tall, its
/// far edge 3/4 of it, with its reflection in the floor; `left` of the
/// middle or right of it.
fn turned(k: usize, w: u16, h: u16, left: bool) -> &'static Image {
    const FAR: f32 = 0.76;
    const FLOOR: f32 = 44.0;
    kept(format!("r813turned{k}-{w}x{h}{left}"), || {
        let (fw, fh) = (f32::from(w), f32::from(h));
        painted(w, h + FLOOR as u16, |x, y| {
            let t = if left { x / fw } else { 1.0 - x / fw };
            let s = 1.0 + t * (FAR - 1.0);
            let u = t * FAR / s;
            let u = if left { u } else { 1.0 - u };
            let (top, foot) = (fh * (1.0 - s) * 0.5, fh * (1.0 + s) * 0.5);
            let v = (y - top) / (foot - top);
            if v < 0.0 {
                return [0.0; 4];
            }
            let shade = 0.78 - 0.30 * t;
            if v <= 1.0 {
                let c = art(k, u, v);
                let lit = if v < 0.012 { 0.5 } else { 0.0 };
                return over(
                    [c[0] * shade, c[1] * shade, c[2] * shade, 1.0],
                    [1.0, 1.0, 1.0, lit],
                );
            }
            let d = y - foot;
            let c = art(k, u, (2.0 - v).clamp(0.0, 1.0));
            let a = 0.42 * (1.0 - d / FLOOR).max(0.0);
            [c[0] * shade, c[1] * shade, c[2] * shade, a]
        })
    })
}

/// The middle sleeve's reflection.
fn mirror(k: usize, size: u16) -> &'static Image {
    kept(format!("r813mirror{k}-{size}"), || {
        let n = f32::from(size);
        painted(size, 44, |x, y| {
            let c = art(k, x / n, 1.0 - y / n);
            [c[0], c[1], c[2], 0.46 * (1.0 - y / 44.0)]
        })
    })
}

/// B, Albums: the sleeves on a black glass floor, the one facing you open
/// below.
fn b_flow(f: &mut Frame, cx: &Ctx) {
    page(f, cx, 0);
    // (a kit panel under black glass tints: one wide picture is larger
    // than the renderer keeps)
    let g = Rect::new(8, 88, W - 16, 264);
    kit::panel(f, cx, g);
    f.push(Cmd::Tint {
        r: Rect::new(g.x + 2, g.y + 2, g.w - 4, g.h - 4),
        color: keep(0xC806_080C),
    });
    f.push(Cmd::Tint {
        r: Rect::new(g.x + 2, g.y + 2, g.w - 4, 96),
        color: keep(0x14FF_FFFF),
    });
    let (top, size) = (100, 180);
    for (i, k) in [(0u16, 7), (1, 8), (2, 1)] {
        image(f, 18 + i * 40, top, turned(k, 74, size, true));
    }
    for (i, k) in [(2u16, 6), (1, 5), (0, 2)] {
        image(f, 306 + i * 40, top, turned(k, 74, size, false));
    }
    let x = (W - size) / 2;
    image(f, x, top + size, mirror(3, size));
    image(f, x - 2, top - 2, stand(3, size));
    f.text(
        W / 2 - cx.fonts.ui.width(b"Night Garden") / 2,
        top + size + 30,
        cx.fonts.ui,
        keep(0xFFF0_F2F4),
        b"Night Garden",
    );
    let w = cx.fonts.label.width(b"Low Tide Club, 10 songs");
    kit::text(
        f,
        W / 2 - w / 2,
        top + size + 52,
        cx.fonts.label,
        keep(0xFFCC_D3DA),
        b"Low Tide Club, 10 songs",
    );
    let t = Rect::new(8, 358, W - 16, 3 * 44 + 6);
    kit::panel(f, cx, t);
    for (k, (n, title, time)) in [
        (b"1", &b"Moonflower"[..], b"3:54"),
        (b"2", b"Black Water", b"4:37"),
        (b"3", b"The Hothouse", b"5:20"),
    ]
    .iter()
    .enumerate()
    {
        let y = t.y + 3 + k as u16 * 44;
        kit::text(f, t.x + 16, y + 28, cx.fonts.label, DIM, *n);
        kit::text(f, t.x + 46, y + 28, cx.fonts.ui, TEXT, title);
        kit::right(f, t.right() - 14, y + 28, cx.fonts.label, DIM, *time);
    }
    more(f, cx, 497, b"7 MORE");
    dock(f, cx);
}

/// B, Songs: Windows Media Player 11's library, each album's songs beside
/// its sleeve.
fn b_songs(f: &mut Frame, cx: &Ctx) {
    page(f, cx, 1);
    /// A group's cover, and its rows' two lines.
    type Group = (usize, &'static [(&'static [u8], &'static [u8])]);
    let groups: [Group; 3] = [
        (
            0,
            &[
                (b"Lanterns", b"4:11"),
                (b"Back to the Harbor", b"5:10"),
                (b"Seawall", b"3:32"),
            ],
        ),
        (
            1,
            &[
                (b"Almost Summer", b"4:02"),
                (b"Kite", b"3:16"),
                (b"Folded Maps", b"4:44"),
            ],
        ),
        (
            2,
            &[
                (b"Antenna", b"3:21"),
                (b"Blue Transit", b"6:05"),
                (b"Last Car", b"2:49"),
            ],
        ),
    ];
    for (i, (k, songs)) in groups.iter().enumerate() {
        let g = Rect::new(8, 88 + i as u16 * 145, W - 16, 140);
        kit::panel(f, cx, g);
        image(f, g.x + 8, g.y + 10, stand(*k, 88));
        let (name, artist, _) = ALBUMS[*k];
        kit::fitted(f, g.x + 10, g.y + 116, cx.fonts.label, TEXT, name, 112);
        kit::fitted(f, g.x + 10, g.y + 132, cx.fonts.label, DIM, artist, 112);
        for (j, (title, time)) in songs.iter().enumerate() {
            let r = Rect::new(g.x + 126, g.y + 4 + j as u16 * 44, g.w - 130, 44);
            if i == 0 && j == 1 {
                kit::key(f, cx, r, KeyState::On);
            }
            kit::text(f, r.x + 12, r.y + 28, cx.fonts.ui, TEXT, title);
            kit::right(f, r.right() - 12, r.y + 28, cx.fonts.label, DIM, time);
        }
    }
    dock(f, cx);
}

/// C's small stage: the hero in 148 rows, always at the top, with every
/// key it needs.
fn c_stage(f: &mut Frame, cx: &Ctx) {
    f.push(Cmd::Tint {
        r: Rect::new(0, 36, W, 564),
        color: keep(0x5800_0000),
    });
    let g = Rect::new(8, 42, W - 16, 150);
    image(f, g.x, g.y, slab(g.w, g.h, 10.2));
    image(f, g.x + 72, g.y + 16, vinyl(112, 24));
    image(f, g.x + 10, g.y + 10, stand(0, 120));
    let x = g.x + 200;
    let (hi, lo) = (keep(0xFFF0_F2F4), keep(0xFFCC_D3DA));
    kit::text(f, x, g.y + 30, cx.fonts.ui, hi, b"Back to the Harbor");
    kit::text(f, x, g.y + 52, cx.fonts.label, lo, b"The Northwinds");
    image(f, x - 2, g.y + 60, glass_seek(250, 40));
    for (sign, size, rgb, at) in [
        (Sign::Back, 42, ORB_SMOKE, 34),
        (Sign::Pause, 58, ORB_BLUE, 92),
        (Sign::Next, 42, ORB_SMOKE, 166),
    ] {
        image(f, x + at, g.y + 112 - size / 2, orb(size, rgb, sign));
    }
}

/// C, Songs under the small stage.
fn c_songs(f: &mut Frame, cx: &Ctx) {
    c_stage(f, cx);
    let g = Rect::new(8, 198, W - 16, 6 * 52 + 36);
    kit::panel(f, cx, g);
    letter(f, cx, g.x + 8, g.y + 4, b'B');
    for k in 0..6u16 {
        let r = Rect::new(g.x, g.y + 33 + k * 52, g.w, 52);
        song(f, cx, r, (usize::from(k) + 3) % 8, k == 0);
    }
    tabs(f, cx, 554, 1);
}

/// C, Albums under the small stage.
fn c_albums(f: &mut Frame, cx: &Ctx) {
    c_stage(f, cx);
    let y = 204;
    for row in 0..2u16 {
        let y = y + row * 172;
        let base = y + 112;
        kit::panel(f, cx, Rect::new(8, base + 8, W - 16, 46));
        for col in 0..4u16 {
            let k = usize::from(row * 4 + col);
            let x = 16 + col * 115;
            image(f, x, y + 8, stand(k, 102));
            let (name, artist, _) = ALBUMS[k];
            kit::fitted(f, x, base + 28, cx.fonts.label, TEXT, name, 106);
            kit::fitted(f, x, base + 46, cx.fonts.label, DIM, artist, 106);
        }
        image(f, 8, base, shelf(W - 16));
    }
    tabs(f, cx, 554, 0);
}

/// The ring's card around a look: its dots.
fn dots(f: &mut Frame) {
    for k in 0..7u16 {
        f.push(Cmd::Tint {
            r: Rect::new(W / 2 - 60 + k * 18, 578, 8, 8),
            color: if k == 2 {
                keep(0xFFFF_FFFF)
            } else {
                keep(0x70FF_FFFF)
            },
        });
    }
}

/// K1: the whole stage, and the last five albums played.
fn k1_stage(f: &mut Frame, cx: &Ctx) {
    let card = Rect::new(MARGIN, 42, WIDE, 366);
    kit::panel(f, cx, card);
    r805_stage(f, card, 176, 112);
    r805_song(f, cx, card, card.y + 216);
    r805_dock(f, cx, card, card.bottom() - 62);
    let g = Rect::new(MARGIN, card.bottom() + 8, WIDE, 150);
    kit::panel(f, cx, g);
    kit::text(f, g.x + 14, g.y + 22, cx.fonts.label, DIM, b"PLAYED LATELY");
    kit::right(
        f,
        g.right() - 14,
        g.y + 22,
        cx.fonts.label,
        DIM,
        b"LIBRARY  >",
    );
    for k in 0..4u16 {
        image(
            f,
            g.x + 12 + k * 108,
            g.y + 34,
            stand(usize::from(k) + 1, 98),
        );
    }
    dots(f);
}

/// K2: the cover as large as the card holds.
fn k2_cover(f: &mut Frame, cx: &Ctx) {
    let card = Rect::new(MARGIN, 42, WIDE, 524);
    kit::panel(f, cx, card);
    r805_stage(f, card, 256, 0);
    r805_song(f, cx, card, card.y + 306);
    r805_dock(f, cx, card, card.y + 392);
    let y = card.bottom() - 60;
    for (k, word) in [&b"Songs"[..], b"Albums", b"Artists", b"Radio"]
        .iter()
        .enumerate()
    {
        let r = Rect::new(card.x + 12 + k as u16 * 107, y, 102, 44);
        kit::key(f, cx, r, KeyState::Rest);
        kit::centred(f, r, r.y + 28, cx.fonts.ui, TEXT, word);
    }
    dots(f);
}

/// K3: a small stage over a shelf and the ways in.
fn k3_shelf(f: &mut Frame, cx: &Ctx) {
    let card = Rect::new(MARGIN, 42, WIDE, 250);
    kit::panel(f, cx, card);
    image(f, card.x + 70, card.y + 15, vinyl(126, 24));
    image(f, card.x + 12, card.y + 10, super::sleeve(132, false));
    let x = card.x + 214;
    f.text(x, card.y + 42, cx.fonts.title, TEXT, super::TITLE);
    kit::text(f, x, card.y + 70, cx.fonts.ui, DIM, super::ARTIST);
    kit::fitted(f, x, card.y + 94, cx.fonts.ui, DIM, ALBUM, 222);
    kit::text(f, x, card.y + 124, cx.fonts.label, DIM, b"A50 HEADSET");
    kit::text(f, card.x + 16, card.y + 172, cx.fonts.label, DIM, b"1:42");
    kit::right(
        f,
        card.right() - 16,
        card.y + 172,
        cx.fonts.label,
        DIM,
        b"7:29",
    );
    image(
        f,
        card.x + 68,
        card.y + 158,
        glass_seek(card.w - 136, super::PART),
    );
    r805_dock(f, cx, card, card.bottom() - 64);
    let y = card.bottom() + 8;
    for col in 0..3u16 {
        image(f, 22 + col * 151, y, stand(usize::from(col) + 1, 134));
    }
    let base = y + 134;
    kit::panel(f, cx, Rect::new(8, base + 10, W - 16, 48));
    for col in 0..3u16 {
        let (name, artist, _) = ALBUMS[usize::from(col) + 1];
        let x = 22 + col * 151;
        kit::fitted(f, x, base + 30, cx.fonts.ui, TEXT, name, 138);
        kit::fitted(f, x, base + 50, cx.fonts.label, DIM, artist, 138);
    }
    image(f, 8, base + 1, shelf(W - 16));
    for (k, word) in [&b"Songs"[..], b"Albums", b"Artists", b"Radio"]
        .iter()
        .enumerate()
    {
        let r = Rect::new(8 + k as u16 * 117, base + 64, 113, 40);
        kit::key(f, cx, r, KeyState::Rest);
        kit::centred(f, r, r.y + 26, cx.fonts.ui, TEXT, word);
    }
    dots(f);
}

/// A library page as the Music program shows it: its title, its soft keys.
struct Page {
    draw: fn(&mut Frame, &Ctx),
    back: &'static str,
}

impl rp_app::Program for Page {
    fn title(&self) -> &'static str {
        "Music"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        (self.back, "Menu")
    }
    /// The app's own calm gradient, never the wallpaper (ADR-0023 R201).
    fn over_wallpaper(&self) -> bool {
        false
    }
    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        (self.draw)(f, cx);
    }
    fn event(&mut self, _: rp_app::Event, _: &Ctx) -> rp_app::Reply {
        rp_app::Reply::Nothing
    }
}

pub(super) fn mocks() -> Vec<Mock> {
    let looks: [super::Look; 11] = [
        (
            "r813-a-songs",
            "Music A: Songs, covers, the player docked",
            a_songs,
        ),
        (
            "r813-a-letters",
            "Music A: the letters at a finger's size",
            a_letters,
        ),
        (
            "r813-a-albums",
            "Music A: Albums on glass shelves",
            a_albums,
        ),
        ("r813-a-album", "Music A: one album", a_album),
        (
            "r813-b-flow",
            "Music B: Albums as a flow of sleeves",
            b_flow,
        ),
        (
            "r813-b-songs",
            "Music B: Songs beside their sleeves",
            b_songs,
        ),
        (
            "r813-c-songs",
            "Music C: Songs under a small stage",
            c_songs,
        ),
        (
            "r813-c-albums",
            "Music C: Albums under a small stage",
            c_albums,
        ),
        (
            "r813-k1-stage",
            "Music card K1: the whole stage, albums played lately",
            k1_stage,
        ),
        (
            "r813-k2-cover",
            "Music card K2: the biggest cover",
            k2_cover,
        ),
        (
            "r813-k3-shelf",
            "Music card K3: a small stage over a shelf",
            k3_shelf,
        ),
    ];
    let mut all = Vec::new();
    for (suffix, look) in [
        ("", rp_weather::settings::Appearance::Light),
        ("-dark", rp_weather::settings::Appearance::Dark),
    ] {
        for (name, what, draw) in looks {
            all.push(Mock {
                name: Box::leak(format!("{name}{suffix}").into_boxed_str()),
                what,
                prepare: Box::new(move |s| {
                    still();
                    s.set_appearance(look);
                    // the card's three are Today's page; the rest, the app
                    if name.contains("-k") {
                        s.preview_home(Some(draw));
                    } else {
                        let back = if name == "r813-a-album" {
                            "Albums"
                        } else {
                            "Now Playing"
                        };
                        crate::app_mockups::open(s, Page { draw, back });
                    }
                }),
            });
        }
    }
    all
}
