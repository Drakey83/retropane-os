//! R1013 and R1014 (the owner, 2026-12-23): internet radio in Music's hero
//! ("i love the concept but we need to add it to the music hero (mock up
//! like a generic internet radio alubum or use a channel album if one is
//! provided)") and a way to find a station without its address ("find out
//! how other modern devices do it and design a similar concept").
//!
//! Iterate, don't imitate (rule 0), what others do:
//! - **Windows Mobile 5's Media Player** (the X51v's own): an address
//!   typed into Open URL, the stream in the song's place with no picture.
//! - **RadioDroid, RadioScout and their kin** (Android, on the open
//!   radio-browser.info directory, ~50,000 working stations, free, no key):
//!   lists by popular, votes, genre (tags), country and language, and a
//!   search; a favicon per station where it has one.
//! - **Radio Garden:** a globe of green dots, one a city; spin, tap, listen;
//!   a search by station, city or country beside it.
//! - **TuneIn, iHeart, Apple Music's radio:** a station's logo as its art,
//!   "LIVE" where the seek bar was, the stream's song title as the song.
//! - **Ours:** the station is a record on the stage he picked (N1, black
//!   glass): its logo as the sleeve when the directory has one, else a made
//!   sleeve in its genre's color; the stream's title split into song and
//!   artist; the sleeve's record keeps turning, and back and next step
//!   through his saved stations as they do through an album. Finding a
//!   station: the directory asked through LegacySync on the PC (the dock or
//!   home Wi-Fi), which answers ~100 bytes a station and a 64 px logo
//!   ready for the 2700G, only stations the X51v can play (MP3, AAC, Ogg;
//!   no HLS); away from home, straight from the directory over Wi-Fi, no
//!   logos. Three ways to browse it are drawn for his pick.
//!
//! The stations, their names and pictures are made up: no real station's
//! logo or name is in the repository.

use rp_app::kit::{self, DIM, KeyState, TEXT, keep};
use rp_app::{Cmd, Ctx, Frame, Rect};
use rp_draw::Image;

use super::redesign::{glass_sign, image, slab};
use super::{MARGIN, RADIO, W, WIDE, kept, over, painted};
use crate::app_mockups::Mock;

/// A made station: its name, genre, place, stream, and its cover's hue.
struct Station {
    name: &'static [u8],
    genre: &'static [u8],
    place: &'static [u8],
    stream: &'static [u8],
    hue: u8,
}

const STATIONS: [Station; 8] = [
    Station {
        name: b"Starlight Radio",
        genre: b"Vaporwave",
        place: b"Japan",
        stream: b"128K MP3",
        hue: 0,
    },
    Station {
        name: b"Harbor Jazz FM",
        genre: b"Jazz",
        place: b"United States",
        stream: b"192K MP3",
        hue: 1,
    },
    Station {
        name: b"Northwind Classical",
        genre: b"Classical",
        place: b"Norway",
        stream: b"128K AAC",
        hue: 2,
    },
    Station {
        name: b"Low Tide Lo-fi",
        genre: b"Lo-fi",
        place: b"United Kingdom",
        stream: b"96K AAC",
        hue: 3,
    },
    Station {
        name: b"Club Lumen",
        genre: b"Dance",
        place: b"Germany",
        stream: b"192K OGG",
        hue: 4,
    },
    Station {
        name: b"Pine Ridge Country",
        genre: b"Country",
        place: b"United States",
        stream: b"128K MP3",
        hue: 5,
    },
    Station {
        name: b"Metro News 24",
        genre: b"News",
        place: b"Canada",
        stream: b"64K AAC",
        hue: 6,
    },
    Station {
        name: b"Radio Solano",
        genre: b"Latin",
        place: b"Mexico",
        stream: b"128K MP3",
        hue: 7,
    },
];

/// The stream's title as the station sends it ("Artist - Song"), split.
const SONG: &[u8] = b"Neon Arcade";
const ARTIST: &[u8] = b"Lucid Dreams";

/// Genre `hue`'s two colors (top, foot).
fn colors(hue: u8) -> ([f32; 3], [f32; 3]) {
    match hue % 8 {
        0 => ([0.86, 0.26, 0.66], [0.16, 0.62, 0.86]),
        1 => ([0.10, 0.16, 0.36], [0.86, 0.58, 0.20]),
        2 => ([0.12, 0.20, 0.30], [0.62, 0.74, 0.86]),
        3 => ([0.34, 0.24, 0.46], [0.94, 0.62, 0.52]),
        4 => ([0.10, 0.06, 0.30], [0.20, 0.86, 0.78]),
        5 => ([0.56, 0.30, 0.12], [0.94, 0.80, 0.46]),
        6 => ([0.62, 0.08, 0.10], [0.20, 0.22, 0.28]),
        _ => ([0.96, 0.52, 0.10], [0.80, 0.14, 0.32]),
    }
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

/// A station's made cover at (`u`, `v`), each 0 to 1, in `style`:
/// 1 the tuner's dial, 2 the broadcast (waves from a mast in the genre's
/// colors), 3 the station's own logo on black glass.
pub(super) fn cover(style: u8, hue: u8, u: f32, v: f32) -> [f32; 3] {
    let (top, foot) = colors(hue);
    match style {
        // a radio's lit dial: the scale's ticks in amber on dark glass,
        // the red needle where it is tuned, the band's color above
        1 => {
            if (0.50..0.80).contains(&v) {
                let inset = (0.04..0.96).contains(&u);
                if !inset {
                    return [0.10, 0.10, 0.12];
                }
                let glow = 1.0 - ((v - 0.65).abs() / 0.15);
                let mut c = mix([0.04, 0.05, 0.06], [0.22, 0.14, 0.04], glow * 0.7);
                let k = ((u - 0.08) / 0.04).round();
                let on_tick = (u - 0.08 - k * 0.04).abs() < 0.0045 && (0.0..=21.0).contains(&k);
                let tall = (k as i32) % 5 == 0;
                if on_tick && ((0.60..0.70).contains(&v) || tall && (0.56..0.74).contains(&v)) {
                    c = [1.0, 0.72, 0.30];
                }
                if (u - 0.63).abs() < 0.007 {
                    c = [0.96, 0.18, 0.14];
                }
                return c;
            }
            if v >= 0.80 {
                // brushed metal under the dial
                let brush = 0.30 + 0.04 * ((v * 400.0).sin() * 0.5 + 0.5);
                return [brush, brush, brush * 1.05];
            }
            let c = mix(top, foot, v / 0.5);
            let c = [c[0] * 0.55, c[1] * 0.55, c[2] * 0.55];
            // the tuned lamp
            if ((u - 0.86).powi(2) + (v - 0.40).powi(2)).sqrt() < 0.03 {
                return [0.40, 1.0, 0.55];
            }
            c
        }
        // the broadcast: rings from a mast at the foot's left
        2 => {
            let base = mix(top, foot, 0.6 * v + 0.4 * u);
            let (dx, dy) = (u - 0.24, v - 0.78);
            let d = (dx * dx + dy * dy).sqrt();
            let up = dy < 0.0 && dx > -0.05;
            let ring = d > 0.10 && (d * 8.0).fract() < 0.16 && up;
            let mast = v > 0.64 && v < 0.92 && (u - 0.24).abs() < (v - 0.64) * 0.22 + 0.004;
            let lamp = ((u - 0.24).powi(2) + (v - 0.62).powi(2)).sqrt() < 0.025;
            if lamp {
                [1.0, 0.94, 0.80]
            } else if mast {
                mix(base, [1.0, 1.0, 1.0], 0.85)
            } else if ring {
                mix(base, [1.0, 1.0, 1.0], 0.38 * (1.0 - d))
            } else {
                base
            }
        }
        // the station's own logo (made: a sun cut by bars over a sea, in a
        // rounded tile) on black glass
        _ => {
            let glass = mix([0.10, 0.11, 0.13], [0.02, 0.02, 0.03], v);
            let (tx, ty, n) = (0.22, 0.14, 0.56);
            let (lu, lv) = ((u - tx) / n, (v - ty) / n);
            if !(0.0..1.0).contains(&lu) || !(0.0..1.0).contains(&lv) {
                return glass;
            }
            let corner = 0.16;
            let (qx, qy) = (
                (lu - 0.5).abs() - (0.5 - corner),
                (lv - 0.5).abs() - (0.5 - corner),
            );
            if qx > 0.0 && qy > 0.0 && (qx * qx + qy * qy).sqrt() > corner {
                return glass;
            }
            let tile = mix(top, foot, lv);
            let r = ((lu - 0.5).powi(2) + (lv - 0.52).powi(2)).sqrt();
            let cut = lv > 0.50 && ((lv - 0.50) * 14.0).fract() < 0.38;
            if lv > 0.74 {
                mix([0.08, 0.06, 0.22], tile, 0.3)
            } else if r < 0.26 && !cut {
                mix([1.0, 0.92, 0.50], [1.0, 0.42, 0.40], (lv - 0.26) / 0.48)
            } else {
                mix(tile, [0.0, 0.0, 0.0], 0.25)
            }
        }
    }
}

/// Station `k`'s small flat cover for a row, `style` as [`cover`].
fn thumb(style: u8, k: usize, size: u16) -> &'static Image {
    let hue = STATIONS[k].hue;
    kept(format!("radiothumb{style}-{hue}-{size}"), || {
        let n = f32::from(size);
        painted(size, size, |x, y| {
            let c = cover(style, hue, x / n, y / n);
            let c = [c[0], c[1], c[2], 1.0];
            if super::in_box(x, y, n, n, 3.0) < 0.0 {
                [0.0; 4]
            } else if super::in_box(x, y, n, n, 3.0) < 1.0 {
                over(c, [1.0, 1.0, 1.0, 0.35])
            } else if y < n * (0.55 - 0.3 * x / n) {
                over(c, [1.0, 1.0, 1.0, 0.12])
            } else {
                c
            }
        })
    })
}

/// The station's words printed on its made sleeve (on the X51v drawn into
/// the sleeve's picture once, as the label's turn is).
fn sleeve_words(f: &mut Frame, cx: &Ctx, style: u8, x: u16, y: u16, size: u16) {
    let name = STATIONS[0].name;
    match style {
        1 => {
            kit::text(
                f,
                x + 12,
                y + 30,
                cx.fonts.label,
                keep(0xFFF4_E6CC),
                b"STARLIGHT",
            );
            kit::text(
                f,
                x + 12,
                y + 50,
                cx.fonts.label,
                keep(0xFFCC_C0AA),
                b"RADIO",
            );
            kit::text(
                f,
                x + 14,
                y + size * 49 / 100,
                cx.fonts.label,
                keep(0xFFFF_C060),
                b"FM",
            );
        }
        2 => {
            f.text(x + 14, y + 40, cx.fonts.title, keep(0xFFFF_FFFF), b"SR");
            kit::text(f, x + 14, y + 62, cx.fonts.label, keep(0xFFF4_F0FA), name);
        }
        _ => {
            let w = cx.fonts.label.width(name);
            kit::text(
                f,
                x + size / 2 - w / 2,
                y + size - 16,
                cx.fonts.label,
                keep(0xFFE8_ECF0),
                name,
            );
        }
    }
}

/// N1's stage with the station's record: the sleeve, its record turning,
/// the needle on it, the meters (the same as a song's: the decoder's bands).
fn stage(f: &mut Frame, cx: &Ctx, card: Rect, style: u8) {
    RADIO.with(|r| r.set(style << 4 | STATIONS[0].hue));
    super::r805_stage(f, card, 176, 112);
    RADIO.with(|r| r.set(0));
    sleeve_words(f, cx, style, card.x + 20, card.y + 14, 176);
}

/// LIVE's red lamp, lit glass, `size` across.
fn lamp(size: u16) -> &'static Image {
    kept(format!("radiolamp{size}"), || {
        let n = f32::from(size);
        painted(size, size, |x, y| {
            let r = ((x - n / 2.0).powi(2) + (y - n / 2.0).powi(2)).sqrt() / (n / 2.0);
            if r > 1.0 {
                return [0.0; 4];
            }
            let shine = if y < n * 0.45 {
                0.35 * (1.0 - y / (n * 0.45))
            } else {
                0.0
            };
            over([0.92, 0.20, 0.16, 1.0], [1.0, 1.0, 1.0, shine])
        })
    })
}

/// The dock's top edge for a station: lit red the whole way (live).
fn live_line(w: u16) -> &'static Image {
    kept(format!("radioline{w}"), || {
        painted(w, 3, |_, y| [0.92, 0.22 + 0.1 * y, 0.18, 1.0])
    })
}

/// The station's lines in the song's place: the stream's song and artist,
/// LIVE where the song's number was, how long it has played, what it is.
fn lines(f: &mut Frame, cx: &Ctx, card: Rect, y: u16) {
    f.text(card.x + 16, y + 24, cx.fonts.title, TEXT, SONG);
    // LIVE: a red lamp and the word, where a song's "3 OF 12" is
    let lw = cx.fonts.label.width(b"LIVE");
    let lx = card.right() - 16 - lw;
    kit::text(f, lx, y + 20, cx.fonts.label, TEXT, b"LIVE");
    image(f, lx - 16, y + 10, lamp(12));
    let mut two = ARTIST.to_vec();
    two.extend_from_slice(b", ");
    two.extend_from_slice(STATIONS[0].name);
    kit::text(f, card.x + 16, y + 46, cx.fonts.ui, DIM, &two);
    kit::text(f, card.x + 16, y + 72, cx.fonts.label, DIM, b"12:40");
    let mut what = STATIONS[0].genre.to_ascii_uppercase();
    what.extend_from_slice(b", ");
    what.extend_from_slice(STATIONS[0].stream);
    kit::right(f, card.right() - 16, y + 72, cx.fonts.label, DIM, &what);
    // the seek bar lit whole (a live stream is always at its end), up to
    // what the station is
    let end = card.right() - 16 - cx.fonts.label.width(&what) - 12;
    f.push(Cmd::Image {
        x: card.x + 68,
        y: y + 58,
        img: super::glass_seek(end - card.x - 68, 255),
    });
}

/// The transport: STATIONS (his list), back, pause and next (his saved
/// stations in turn), SAVED (lit: this one is his).
fn transport(f: &mut Frame, cx: &Ctx, card: Rect, y: u16) {
    let bar = Rect::new(card.x + 12, y, card.w - 24, 56);
    f.push(Cmd::Image {
        x: bar.x,
        y: bar.y,
        img: super::glass_bar(bar.w, bar.h, 0),
    });
    for (x, word, on) in [
        (bar.x + 14, &b"STATIONS"[..], false),
        (bar.right() - 14 - 92, b"SAVED", true),
    ] {
        let r = Rect::new(x, bar.y + 10, 92, 36);
        let st = if on { KeyState::On } else { KeyState::Rest };
        kit::key(f, cx, r, st);
        kit::centred(f, r, r.y + 23, cx.fonts.label, TEXT, word);
    }
    super::orbs(f, W / 2, bar.y + bar.h / 2, 62, 44);
}

/// One station's row: its cover, name, what it is, saved or not.
fn row(f: &mut Frame, cx: &Ctx, r: Rect, style: u8, k: usize, on: bool, saved: bool) {
    let s = &STATIONS[k];
    if on {
        kit::key(f, cx, r, KeyState::On);
    }
    image(f, r.x + 8, r.y + 4, thumb(style, k, r.h - 8));
    let x = r.x + r.h + 10;
    kit::text(f, x, r.y + r.h / 2 - 2, cx.fonts.ui, TEXT, s.name);
    let mut what = s.genre.to_vec();
    what.extend_from_slice(b", ");
    what.extend_from_slice(s.place);
    what.extend_from_slice(b", ");
    what.extend_from_slice(s.stream);
    kit::text(f, x, r.y + r.h / 2 + 16, cx.fonts.label, DIM, &what);
    let word: &[u8] = if saved { b"SAVED" } else { b"+ SAVE" };
    kit::right(
        f,
        r.right() - 14,
        r.y + r.h / 2 + 6,
        cx.fonts.label,
        DIM,
        word,
    );
}

/// Under the stage: his saved stations, as a song's next two are.
fn saved(f: &mut Frame, cx: &Ctx, y: u16, style: u8) {
    let g = Rect::new(MARGIN, y, WIDE, 2 * 48 + 26);
    kit::panel(f, cx, g);
    kit::text(f, g.x + 14, y + 18, cx.fonts.label, DIM, b"YOUR STATIONS");
    kit::right(f, g.right() - 14, y + 18, cx.fonts.label, DIM, b"6 SAVED");
    for (i, k) in [1usize, 3].into_iter().enumerate() {
        row(
            f,
            cx,
            Rect::new(g.x, y + 24 + i as u16 * 48, g.w, 48),
            style,
            k,
            false,
            true,
        );
    }
}

/// The hero with a station: N1's page, in `style`.
fn hero(f: &mut Frame, cx: &Ctx, style: u8) {
    super::r805_page(f, cx);
    let card = Rect::new(MARGIN, 44, WIDE, 376);
    kit::panel(f, cx, card);
    stage(f, cx, card, style);
    lines(f, cx, card, card.y + 222);
    transport(f, cx, card, card.bottom() - 66);
    saved(f, cx, card.bottom() + 6, style);
}

fn h1_dial(f: &mut Frame, cx: &Ctx) {
    hero(f, cx, 1);
}

fn h2_broadcast(f: &mut Frame, cx: &Ctx) {
    hero(f, cx, 2);
}

fn h3_logo(f: &mut Frame, cx: &Ctx) {
    hero(f, cx, 3);
}

/// The finder's page: the wallpaper darkened, its own tabs and the search
/// key across the top (black glass, as Music's library), `on` lit.
fn bar(f: &mut Frame, cx: &Ctx, words: &[&[u8]], on: usize) {
    f.push(Cmd::Tint {
        r: Rect::new(0, 36, W, 564),
        color: keep(0x5800_0000),
    });
    let b = Rect::new(8, 40, W - 16, 42);
    image(f, b.x, b.y, slab(b.w, b.h, 10.0));
    let w = (b.w - 48) / words.len() as u16;
    for (k, name) in words.iter().enumerate() {
        let r = Rect::new(b.x + 2 + k as u16 * w, b.y, w, b.h);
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
    image(f, b.right() - 38, b.y + 8, glass_sign(26));
}

/// The small player that stays at the foot of the finder (Music's dock,
/// the station in it): its cover, song, station; pause; LIVE along its top.
fn dock(f: &mut Frame, cx: &Ctx, style: u8) {
    let r = Rect::new(8, 526, W - 16, 70);
    image(f, r.x, r.y, slab(r.w, r.h, 10.0));
    RADIO.with(|c| c.set(style << 4 | STATIONS[0].hue));
    image(f, r.x + 46, r.y + 9, super::vinyl(52, 24));
    RADIO.with(|c| c.set(0));
    image(f, r.x + 8, r.y + 7, thumb(style, 0, 56));
    let x = r.x + 108;
    kit::text(f, x, r.y + 30, cx.fonts.ui, keep(0xFFF0_F2F4), SONG);
    kit::text(
        f,
        x,
        r.y + 53,
        cx.fonts.label,
        keep(0xFFCC_D3DA),
        STATIONS[0].name,
    );
    image(
        f,
        r.right() - 110,
        r.y + 10,
        super::orb(52, super::ORB_BLUE, super::Sign::Pause),
    );
    image(
        f,
        r.right() - 50,
        r.y + 15,
        super::orb(42, super::ORB_SMOKE, super::Sign::Next),
    );
    image(f, r.x + 10, r.y, live_line(r.w - 20));
}

const BROWSE: [&[u8]; 4] = [b"Saved", b"Popular", b"Genres", b"Places"];

/// F1, browse as lists: Popular, his stations a tap away.
fn f1_popular(f: &mut Frame, cx: &Ctx) {
    bar(f, cx, &BROWSE, 1);
    let g = Rect::new(8, 88, W - 16, 432);
    kit::panel(f, cx, g);
    kit::text(
        f,
        g.x + 14,
        g.y + 20,
        cx.fonts.label,
        DIM,
        b"MOST PLAYED THIS WEEK",
    );
    kit::right(
        f,
        g.right() - 14,
        g.y + 20,
        cx.fonts.label,
        DIM,
        b"52,014 STATIONS",
    );
    for k in 0..7 {
        let r = Rect::new(g.x + 2, g.y + 28 + k as u16 * 57, g.w - 4, 56);
        row(f, cx, r, 2, k, k == 0, matches!(k, 0 | 1 | 3));
    }
    dock(f, cx, 2);
}

/// F1, browse as lists: Genres, each a key with its color and count.
fn f1_genres(f: &mut Frame, cx: &Ctx) {
    bar(f, cx, &BROWSE, 2);
    let g = Rect::new(8, 88, W - 16, 432);
    kit::panel(f, cx, g);
    let genres: [(&[u8], &[u8], usize); 12] = [
        (b"Pop", b"5,840", 7),
        (b"Rock", b"2,987", 6),
        (b"News", b"3,087", 6),
        (b"Talk", b"1,800", 2),
        (b"Dance", b"1,591", 4),
        (b"Jazz", b"1,204", 1),
        (b"Classical", b"1,122", 2),
        (b"Country", b"864", 5),
        (b"Latin", b"1,377", 7),
        (b"Lo-fi", b"412", 3),
        (b"Oldies", b"1,379", 5),
        (b"Vaporwave", b"96", 0),
    ];
    let (cw, ch) = ((g.w - 36) / 2, 64u16);
    for (i, (name, n, k)) in genres.iter().enumerate() {
        let (c, r) = (i as u16 % 2, i as u16 / 2);
        let key = Rect::new(g.x + 12 + c * (cw + 12), g.y + 14 + r * (ch + 4), cw, ch);
        kit::key(f, cx, key, KeyState::Rest);
        image(f, key.x + 8, key.y + 8, thumb(2, *k, 48));
        kit::text(f, key.x + 66, key.y + 30, cx.fonts.ui, TEXT, name);
        let mut s = n.to_vec();
        s.extend_from_slice(b" STATIONS");
        kit::text(f, key.x + 66, key.y + 50, cx.fonts.label, DIM, &s);
    }
    dock(f, cx, 2);
}

/// A station's sleeve turned away on its edge, its reflection in the
/// floor (F2's flow, as Music's albums).
fn turned(k: usize, w: u16, h: u16, left: bool) -> &'static Image {
    const FAR: f32 = 0.76;
    const FLOOR: f32 = 44.0;
    let hue = STATIONS[k].hue;
    kept(format!("radioturned{hue}-{w}x{h}{left}"), || {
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
                let c = cover(3, hue, u, v);
                return [c[0] * shade, c[1] * shade, c[2] * shade, 1.0];
            }
            let d = y - foot;
            let c = cover(3, hue, u, (2.0 - v).clamp(0.0, 1.0));
            let a = 0.42 * (1.0 - d / FLOOR).max(0.0);
            [c[0] * shade, c[1] * shade, c[2] * shade, a]
        })
    })
}

/// F2, a shelf: the genre's stations as sleeves on black glass (Music's
/// album flow), the one facing you named below, the genres a row of keys.
fn f2_shelf(f: &mut Frame, cx: &Ctx) {
    bar(f, cx, &[b"Pop", b"Jazz", b"Lo-fi", b"Vaporwave"], 3);
    let g = Rect::new(8, 88, W - 16, 264);
    kit::panel(f, cx, g);
    f.push(Cmd::Tint {
        r: Rect::new(g.x + 2, g.y + 2, g.w - 4, g.h - 4),
        color: keep(0xC806_080C),
    });
    let (top, size) = (100u16, 180u16);
    for (i, k) in [(0u16, 5), (1, 6), (2, 1)] {
        image(f, 18 + i * 40, top, turned(k, 74, size, true));
    }
    for (i, k) in [(2u16, 4), (1, 3), (0, 2)] {
        image(f, 306 + i * 40, top, turned(k, 74, size, false));
    }
    let x = (W - size) / 2;
    RADIO.with(|r| r.set(3 << 4 | STATIONS[0].hue));
    image(f, x - 2, top - 2, super::sleeve(size, false));
    image(
        f,
        x,
        top + size,
        super::stage_mirror(size, 44, size, 8, -100.0, 0, false),
    );
    RADIO.with(|r| r.set(0));
    sleeve_words(f, cx, 3, x, top, size);
    let name = STATIONS[0].name;
    f.text(
        W / 2 - cx.fonts.ui.width(name) / 2,
        top + size + 30,
        cx.fonts.ui,
        keep(0xFFF0_F2F4),
        name,
    );
    let sub = b"Japan, 128K MP3, 1,204 likes";
    kit::text(
        f,
        W / 2 - cx.fonts.label.width(sub) / 2,
        top + size + 52,
        cx.fonts.label,
        keep(0xFFCC_D3DA),
        sub,
    );
    let t = Rect::new(8, 358, W - 16, 3 * 52 + 6);
    kit::panel(f, cx, t);
    for (i, k) in [3usize, 4, 1].into_iter().enumerate() {
        row(
            f,
            cx,
            Rect::new(t.x + 2, t.y + 3 + i as u16 * 52, t.w - 4, 52),
            3,
            k,
            false,
            k != 4,
        );
    }
    dock(f, cx, 3);
}

/// F3's dial: black glass, the scale's ticks one a station, the genres'
/// names along its top, the red needle in the middle (lit amber, the
/// tuner's look). Turned by a drag or the D-pad, a station at each stop.
fn dial(w: u16, h: u16) -> &'static Image {
    kept(format!("radiodial{w}x{h}"), || {
        let (fw, fh) = (f32::from(w), f32::from(h));
        painted(w, h, |x, y| {
            let d = super::in_box(x, y, fw, fh, 12.0);
            if d < 0.0 {
                return [0.0; 4];
            }
            let t = y / fh;
            let mut c = [0.05 + 0.03 * (1.0 - t), 0.05, 0.06, 0.96];
            if d < 1.2 {
                return [0.70, 0.74, 0.80, 0.8];
            }
            // the lamp behind the scale
            let glow = (1.0 - ((t - 0.62).abs() / 0.30)).max(0.0);
            c = over(c, [0.95, 0.55, 0.12, 0.22 * glow]);
            // ticks: one a station, taller every tenth
            let k = (x / 6.0).round();
            let on = (x - k * 6.0).abs() < 0.7 && x > 14.0 && x < fw - 14.0;
            let tall = (k as i32) % 10 == 0;
            if on && ((0.52..0.70).contains(&t) || tall && (0.44..0.78).contains(&t)) {
                c = over(c, [1.0, 0.74, 0.32, 0.95]);
            }
            // the glass's pane
            if t < 0.32 {
                c = over(c, [1.0, 1.0, 1.0, 0.10 - 0.06 * t]);
            }
            // the needle
            if (x - fw / 2.0).abs() < 1.6 && t > 0.20 && t < 0.92 {
                c = [0.98, 0.20, 0.16, 1.0];
            }
            c
        })
    })
}

/// F3, the dial: every station on one scale by genre, the one under the
/// needle playing at once (a stop of half a second tunes it), the D-pad's
/// left and right a station each.
fn f3_dial(f: &mut Frame, cx: &Ctx) {
    bar(f, cx, &BROWSE, 2);
    let g = Rect::new(8, 88, W - 16, 150);
    image(f, g.x, g.y, dial(g.w, g.h));
    for (x, word) in [
        (18u16, &b"LATIN"[..]),
        (110, b"LO-FI"),
        (206, b"VAPORWAVE"),
        (352, b"JAZZ"),
    ] {
        kit::text(
            f,
            g.x + x,
            g.y + 34,
            cx.fonts.label,
            keep(0xFFFF_C878),
            word,
        );
    }
    kit::text(
        f,
        g.x + 14,
        g.y + 136,
        cx.fonts.label,
        keep(0xFFB8_A890),
        b"< TURN",
    );
    kit::right(
        f,
        g.right() - 14,
        g.y + 136,
        cx.fonts.label,
        keep(0xFFB8_A890),
        b"TURN >",
    );
    // the station under the needle
    let c = Rect::new(MARGIN, g.bottom() + 6, WIDE, 134);
    kit::panel(f, cx, c);
    RADIO.with(|r| r.set(2 << 4 | STATIONS[0].hue));
    image(f, c.x + 12, c.y + 9, super::sleeve(112, false));
    RADIO.with(|r| r.set(0));
    let x = c.x + 144;
    kit::text(
        f,
        x,
        c.y + 26,
        cx.fonts.label,
        DIM,
        b"TUNED  96 OF 96 VAPORWAVE",
    );
    f.text(x, c.y + 54, cx.fonts.title, TEXT, STATIONS[0].name);
    kit::text(
        f,
        x,
        c.y + 78,
        cx.fonts.ui,
        DIM,
        b"Neon Arcade, Lucid Dreams",
    );
    let save = Rect::new(x, c.y + 90, 110, 36);
    kit::key(f, cx, save, KeyState::Rest);
    kit::centred(f, save, save.y + 24, cx.fonts.label, TEXT, b"+ SAVE");
    // either side on the dial
    let n = Rect::new(MARGIN, c.bottom() + 6, WIDE, 2 * 52 + 24);
    kit::panel(f, cx, n);
    kit::text(
        f,
        n.x + 14,
        n.y + 18,
        cx.fonts.label,
        DIM,
        b"EITHER SIDE ON THE DIAL",
    );
    for (i, k) in [3usize, 1].into_iter().enumerate() {
        row(
            f,
            cx,
            Rect::new(n.x + 2, n.y + 22 + i as u16 * 52, n.w - 4, 52),
            2,
            k,
            false,
            false,
        );
    }
    dock(f, cx, 2);
}

/// The search, the same in all three: a word or two, stations by name,
/// genre and place at once, the directory's most played first.
fn s_search(f: &mut Frame, cx: &Ctx) {
    f.push(Cmd::Tint {
        r: Rect::new(0, 36, W, 564),
        color: keep(0x5800_0000),
    });
    let b = Rect::new(8, 40, W - 16, 42);
    image(f, b.x, b.y, slab(b.w, b.h, 10.0));
    image(f, b.x + 10, b.y + 8, glass_sign(26));
    kit::text(
        f,
        b.x + 46,
        b.y + 28,
        cx.fonts.ui,
        keep(0xFFF0_F2F4),
        b"star",
    );
    f.push(Cmd::Fill {
        r: Rect::new(b.x + 46 + cx.fonts.ui.width(b"star") + 2, b.y + 10, 2, 22),
        color: keep(0xFF4F_B4F5),
    });
    kit::right(
        f,
        b.right() - 14,
        b.y + 27,
        cx.fonts.label,
        keep(0xFFCC_D3DA),
        b"CANCEL",
    );
    let g = Rect::new(8, 88, W - 16, 432);
    kit::panel(f, cx, g);
    kit::text(f, g.x + 14, g.y + 20, cx.fonts.label, DIM, b"STATIONS");
    kit::right(
        f,
        g.right() - 14,
        g.y + 20,
        cx.fonts.label,
        DIM,
        b"38 FOUND",
    );
    for (i, k) in [0usize, 4, 2, 7].into_iter().enumerate() {
        let r = Rect::new(g.x + 2, g.y + 28 + i as u16 * 57, g.w - 4, 56);
        row(f, cx, r, 2, k, false, k == 0);
    }
    let y = g.y + 28 + 4 * 57 + 8;
    kit::text(
        f,
        g.x + 14,
        y + 12,
        cx.fonts.label,
        DIM,
        b"GENRES AND PLACES",
    );
    for (i, word) in [&b"Starlight Coast, US"[..], b"Star FM, Germany"]
        .iter()
        .enumerate()
    {
        let r = Rect::new(g.x + 12, y + 22 + i as u16 * 46, g.w - 24, 40);
        kit::key(f, cx, r, KeyState::Rest);
        kit::text(f, r.x + 14, r.y + 26, cx.fonts.ui, TEXT, word);
    }
    dock(f, cx, 2);
}

/// A page as the Music program shows it: its title, its soft keys.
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
    let looks: [super::Look; 8] = [
        (
            "radio-h1-dial",
            "R1013 H1: the station's sleeve a radio's lit dial",
            h1_dial,
        ),
        (
            "radio-h2-broadcast",
            "R1013 H2: the station's sleeve a mast and its waves in the genre's colors",
            h2_broadcast,
        ),
        (
            "radio-h3-logo",
            "R1013 H3: the station's own logo on a black glass sleeve",
            h3_logo,
        ),
        (
            "radio-f1-popular",
            "R1014 F1: lists, the most played",
            f1_popular,
        ),
        ("radio-f1-genres", "R1014 F1: lists, the genres", f1_genres),
        (
            "radio-f2-shelf",
            "R1014 F2: a genre's stations as sleeves",
            f2_shelf,
        ),
        (
            "radio-f3-dial",
            "R1014 F3: every station on one dial",
            f3_dial,
        ),
        (
            "radio-s-search",
            "R1014: the search, in all three",
            s_search,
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
                    super::still();
                    s.set_appearance(look);
                    let back = if name.contains("-h") {
                        "Stations"
                    } else {
                        "Now Playing"
                    };
                    crate::app_mockups::open(s, Page { draw, back });
                }),
            });
        }
    }
    all
}
