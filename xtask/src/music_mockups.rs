//! R708 step 2: the music player's looks for the owner's pick
//! (docs/research/music-player.md). Drawn on the X51v's own wallpaper by
//! the image's 2D renderer code (the shell's previews' home hook, host
//! builds only) with the kit's own pieces: the app frame's band, glass
//! cards, gel keys, the slider, the ring gauge and the gloss disc, so each
//! is what the X51v can draw. The keys' signs (play, pause, next, back)
//! are small pictures painted by the CPU, as the ring gauge is.
//!
//! The song shown is the home page's own test data; no real file's name
//! or album picture is in the repository.
//!
//! Iterate, don't imitate (rule 0), the finding per look:
//! - **Windows Media Player 10 Mobile** (the X51v's own): a skin picture
//!   with a seek bar, five keys and the title; the library a separate
//!   screen; nothing moves but the seek bar (music-player.md).
//! - **Android's players** (media3's session): the art large, the keys
//!   under it, a mini player that stays over the library.
//! - **Winamp, foobar2000, MPD's clients:** the spectrum as the thing that
//!   moves, a peak cap over each bar.
//! - **Ours:** the decoder already has the sound's 32 bands every 26 ms
//!   (the MP3's own subbands, before synthesis), so the meters cost no
//!   FFT at all: bars with falling peak caps at 60 fps from numbers the
//!   decoder made anyway. The record's ring is the song's progress; the
//!   record is black vinyl with the song's cover as its label, and turns
//!   (the owner, 2026-12-12: album covers, a turning record). One
//!   player state feeds the page, the Classic widget and the bars' note.

use std::sync::OnceLock;

use rp_app::kit::{self, DIM, KeyState, TEXT, keep};
use rp_app::{Argb, Cmd, Ctx, Frame, Rect};
use rp_draw::Image;

use crate::app_mockups::Mock;
use crate::classic_mockups::{Bars, bars, icon};

pub(crate) mod film;
mod pages;
mod radio;
mod redesign;

const W: u16 = 480;
const MARGIN: u16 = 16;
const WIDE: u16 = W - 2 * MARGIN;

const TITLE: &[u8] = b"Blue Monday";
const ARTIST: &[u8] = b"New Order";
const ALBUM: &[u8] = b"Power, Corruption & Lies";
/// The page's live line.
const LIVE: &[u8] = b"Playing to the A50 headset, 12 songs";
/// The song's place: 102 s of 449.
const PART: u16 = 58;
/// The frames of the record's turn drawn for the moving picture.
const TURN_FRAMES: u16 = 18;
/// The frames of A2's film (80 ms each).
const FILM_FRAMES: u16 = 30;

/// The sound's 32 bands as the decoder has them at one moment (a made-up
/// moment: bass heavy, a voice's hump, air falling away), of 100.
const BANDS: [u8; 32] = [
    78, 92, 86, 70, 64, 58, 66, 74, 62, 50, 46, 55, 60, 48, 40, 36, 42, 38, 30, 28, 33, 26, 22, 20,
    24, 18, 14, 12, 15, 10, 7, 5,
];
/// Each band's peak cap, still falling from a moment before.
const PEAKS: [u8; 32] = [
    90, 96, 94, 82, 70, 66, 78, 80, 70, 62, 52, 60, 68, 56, 48, 40, 50, 44, 38, 32, 40, 30, 28, 24,
    30, 22, 18, 16, 20, 14, 10, 8,
];

/// A key's sign.
#[derive(Clone, Copy, PartialEq)]
enum Sign {
    Play,
    Pause,
    Next,
    Back,
}

/// Whether (`x`, `y`) of 64ths in a `s` x `s` box is inside the sign.
fn inside(sign: Sign, x: i32, y: i32, s: i32) -> bool {
    // A triangle pointing right, from `x0` to `x1`, the box's height.
    let tri = |x0: i32, x1: i32, x: i32| {
        let half = s / 2 * (x1 - x) / (x1 - x0);
        x >= x0 && x <= x1 && (y - s / 2).abs() <= half
    };
    let bar = |x0: i32, x1: i32| x >= x0 && x < x1;
    match sign {
        Sign::Play => tri(s / 5, s * 9 / 10, x),
        Sign::Pause => bar(s / 6, s * 5 / 12) || bar(s * 7 / 12, s * 5 / 6),
        Sign::Next => tri(s / 10, s * 7 / 10, x) || bar(s * 3 / 4, s * 9 / 10),
        Sign::Back => tri(s / 10, s * 7 / 10, s - x) || bar(s / 10, s / 4),
    }
}

/// A sign painted `size` square in `color`, its edges blended by coverage
/// (4 x 4 samples a pixel), as the X51v's CPU would paint it once into a
/// picture.
fn sign(sign: Sign, size: u16, color: Argb) -> &'static Image {
    let s = usize::from(size);
    let mut px = vec![0u32; s * s];
    for y in 0..s {
        for x in 0..s {
            let mut hit = 0u32;
            for sy in 0..4 {
                for sx in 0..4 {
                    let (fx, fy) = ((x * 4 + sx) as i32 * 16 + 8, (y * 4 + sy) as i32 * 16 + 8);
                    hit += u32::from(inside(sign, fx, fy, s as i32 * 64));
                }
            }
            let a = (color >> 24) * hit / 16;
            px[y * s + x] = a << 24 | color & 0x00FF_FFFF;
        }
    }
    Box::leak(Box::new(Image {
        w: size,
        h: size,
        px: Box::leak(px.into_boxed_slice()),
    }))
}

/// A picture made once by `paint` (`size` square).
fn picture(size: u16, paint: impl FnOnce(&mut [Argb])) -> &'static Image {
    let mut px = vec![0u32; usize::from(size) * usize::from(size)];
    paint(&mut px);
    Box::leak(Box::new(Image {
        w: size,
        h: size,
        px: Box::leak(px.into_boxed_slice()),
    }))
}

thread_local! {
    /// How far the record has turned, in degrees (the turn's frames set it).
    static TURNED: std::cell::Cell<u16> = const { std::cell::Cell::new(0) };
    /// How far the record is out of its sleeve (0 to 100).
    static OUT: std::cell::Cell<u16> = const { std::cell::Cell::new(100) };
    /// How far the needle has come onto the record (0: at rest beside it).
    static ARM: std::cell::Cell<u16> = const { std::cell::Cell::new(100) };
    /// The song has no cover yet: the made sleeve, and the row to find one.
    static BLANK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Which of A2's treatments is drawn (`STYLES`' number).
    static STYLE: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
    /// The moving picture's frame (the meters' bounce).
    static STEP: std::cell::Cell<u16> = const { std::cell::Cell::new(0) };
    /// R1013: a station's made cover in the song's place (0: the song's
    /// own; else `radio::cover`'s style and hue, style * 16 + hue).
    static RADIO: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

/// A made album cover's color at (`u`, `v`), each 0 to 1: a dusk sky, a
/// low sun cut by three bands, water under it. Drawn here so no real
/// album's picture is in the repository; on the X51v the cover is the
/// song's own (the JPEG inside the MP3's tag, or `cover.jpg` beside it,
/// through the picture reader Settings' wallpapers already use).
fn cover_rgb(u: f32, v: f32) -> [f32; 3] {
    if let r @ 1.. = RADIO.with(std::cell::Cell::get) {
        return radio::cover(r >> 4, r & 15, u, v);
    }
    let mix = |a: [f32; 3], b: [f32; 3], t: f32| {
        let t = t.clamp(0.0, 1.0);
        [
            a[0] + (b[0] - a[0]) * t,
            a[1] + (b[1] - a[1]) * t,
            a[2] + (b[2] - a[2]) * t,
        ]
    };
    let sky = if v < 0.45 {
        mix([0.09, 0.10, 0.32], [0.62, 0.18, 0.52], v / 0.45)
    } else {
        mix([0.62, 0.18, 0.52], [1.0, 0.56, 0.20], (v - 0.45) / 0.23)
    };
    if v > 0.68 {
        // water: the sky darker, the sun's road down its middle
        let depth = (v - 0.68) / 0.32;
        let road = (1.0 - (u - 0.5).abs() * (7.0 - 4.0 * depth)).max(0.0);
        let ripple = ((v * 90.0).sin() * 0.5 + 0.5) * road;
        return mix([0.10, 0.08, 0.26], [1.0, 0.72, 0.36], ripple * 0.8);
    }
    let (dx, dy) = (u - 0.5, v - 0.50);
    let d = (dx * dx + dy * dy).sqrt();
    let band = v > 0.44 && ((v - 0.44) * 16.0).fract() < 0.34;
    if d < 0.25 && !band {
        return mix([1.0, 0.93, 0.62], [1.0, 0.50, 0.30], (v - 0.25) / 0.43);
    }
    mix(sky, [1.0, 0.80, 0.50], (0.34 - d) * 1.6)
}

fn pack(c: [f32; 4]) -> Argb {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    b(c[3]) << 24 | b(c[0]) << 16 | b(c[1]) << 8 | b(c[2])
}

/// The cover square, `size` a side, a dark hairline round it.
fn cover(size: u16) -> &'static Image {
    static PICS: OnceLock<std::sync::Mutex<Vec<&'static Image>>> = OnceLock::new();
    let mut pics = PICS.get_or_init(Default::default).lock().expect("covers");
    if let Some(p) = pics.iter().find(|p| p.w == size) {
        return p;
    }
    let n = usize::from(size);
    let img = picture(size, |px| {
        for y in 0..n {
            for x in 0..n {
                let edge = x == 0 || y == 0 || x == n - 1 || y == n - 1;
                let mut c = [0.0f32; 3];
                for k in 0..4 {
                    let (sx, sy) = ((k % 2) as f32 * 0.5 + 0.25, (k / 2) as f32 * 0.5 + 0.25);
                    let rgb = cover_rgb((x as f32 + sx) / n as f32, (y as f32 + sy) / n as f32);
                    for i in 0..3 {
                        c[i] += rgb[i] / 4.0;
                    }
                }
                let k = if edge { 0.45 } else { 1.0 };
                px[y * n + x] = pack([c[0] * k, c[1] * k, c[2] * k, 1.0]);
            }
        }
    });
    pics.push(img);
    img
}

/// The record's color at (`dx`, `dy`) from its middle (1 at its rim),
/// `half` its radius in pixels, turned `deg` degrees.
fn vinyl_rgba(dx: f32, dy: f32, half: f32, deg: u16) -> [f32; 4] {
    const LABEL: f32 = 0.40;
    let (sin, cos) = f32::from(deg).to_radians().sin_cos();
    let r = (dx * dx + dy * dy).sqrt();
    if r > 1.0 {
        return [0.0; 4];
    }
    if r < 0.035 {
        return [0.05, 0.06, 0.07, 1.0];
    }
    if r < LABEL {
        // the label: the cover, turned
        let (rx, ry) = (dx * cos + dy * sin, -dx * sin + dy * cos);
        let c = cover_rgb(0.5 + rx / (2.0 * LABEL), 0.5 + ry / (2.0 * LABEL));
        // pressed a little into the vinyl: darker at its rim
        let k = 1.0 - 0.35 * ((r - LABEL + 0.03) / 0.03).clamp(0.0, 1.0);
        return [c[0] * k, c[1] * k, c[2] * k, 1.0];
    }
    // the vinyl: grooves, three gaps between songs, the rim
    let groove = 0.5 + 0.5 * (r * half * 1.9).sin();
    let gap = [0.56f32, 0.72, 0.87].iter().any(|g| (r - g).abs() < 0.008);
    let theta = dy.atan2(dx);
    // the lamp's two glints, fixed on the screen
    let glint = (theta + 0.9).cos().abs().powi(18);
    let sheen = (theta - 0.5).cos().abs().powi(6) * 0.25;
    let mut v = 0.045 + 0.03 * groove + (0.50 * glint + 0.10 * sheen) * (0.55 + 0.45 * groove);
    if gap {
        v = v * 0.5 + 0.10 * glint;
    }
    if r > 0.975 {
        v += 0.10;
    }
    if r < LABEL + 0.03 {
        v *= 0.6;
    }
    [v * 0.95, v, v * 1.08, 1.0]
}

/// The record, `size` across, turned `deg` degrees: black vinyl with its
/// grooves and the gaps between songs, the cover as its round label, the
/// spindle's hole. The light's two glints stay where the lamp is while
/// the label goes round: that is what makes a record look as if it turns.
/// On the X51v it is one textured disc the 3D engine spins (the label and
/// grooves one picture, the glints a second that stays still over it), so
/// a turn costs the processor nothing.
fn vinyl(size: u16, deg: u16) -> &'static Image {
    type Kept = Vec<(u16, u16, u8, &'static Image)>;
    static PICS: OnceLock<std::sync::Mutex<Kept>> = OnceLock::new();
    let mut pics = PICS.get_or_init(Default::default).lock().expect("records");
    let radio = RADIO.with(std::cell::Cell::get);
    if let Some((.., p)) = pics
        .iter()
        .find(|(s, d, r, _)| *s == size && *d == deg && *r == radio)
    {
        return p;
    }
    let n = usize::from(size);
    let half = n as f32 / 2.0;
    let at = |fx: f32, fy: f32| vinyl_rgba((fx - half) / half, (fy - half) / half, half, deg);
    let img = picture(size, |px| {
        for y in 0..n {
            for x in 0..n {
                let mut c = [0.0f32; 4];
                for k in 0..16 {
                    let s = at(
                        x as f32 + ((k % 4) as f32 + 0.5) / 4.0,
                        y as f32 + ((k / 4) as f32 + 0.5) / 4.0,
                    );
                    // premultiplied while summing, so the edge has no dark fringe
                    for i in 0..3 {
                        c[i] += s[i] * s[3] / 16.0;
                    }
                    c[3] += s[3] / 16.0;
                }
                let a = c[3];
                if a > 0.0 {
                    for v in &mut c[..3] {
                        *v /= a;
                    }
                }
                px[y * n + x] = pack(c);
            }
        }
    });
    pics.push((size, deg, radio, img));
    img
}

/// The record with the song's progress round it as the kit's ring gauge.
fn record(f: &mut Frame, cx: &Ctx, x: u16, y: u16, size: u16) {
    type Kept = Vec<(u16, bool, &'static Image)>;
    static RINGS: OnceLock<std::sync::Mutex<Kept>> = OnceLock::new();
    let light = cx.look.light;
    let thick = (size / 20).max(3);
    let ring = {
        let mut rings = RINGS.get_or_init(Default::default).lock().expect("rings");
        if let Some((_, _, r)) = rings.iter().find(|(s, l, _)| *s == size && *l == light) {
            *r
        } else {
            let track = if light { 0x3040_5068 } else { 0x38F0_F2F4 };
            let r = picture(size, |px| {
                kit::paint_ring(px, size, thick, PART, 0xFF7F_D0FF, track);
            });
            rings.push((size, light, r));
            r
        }
    };
    f.push(Cmd::Image { x, y, img: ring });
    let inner = size - 2 * thick - 4;
    let d = (size - inner) / 2;
    f.push(Cmd::Image {
        x: x + d,
        y: y + d,
        img: vinyl(inner, TURNED.with(std::cell::Cell::get)),
    });
}

/// The song's cover as a square.
fn cover_at(f: &mut Frame, x: u16, y: u16, size: u16) {
    f.push(Cmd::Image {
        x,
        y,
        img: cover(size),
    });
}

/// The meters in `r`: `n` bars (the 32 bands joined into `n`), a peak cap
/// over each; `mirror`: a faint reflection under them (glass under a
/// light, the Aero way).
fn meters(f: &mut Frame, cx: &Ctx, r: Rect, n: usize, mirror: bool) {
    // Solid colors only: the 2700G's see-through fills lie on the wallpaper,
    // never over a glass panel.
    let (body, head, glint) = if cx.look.light {
        (keep(0xFF2F_7FC4), keep(0xFF5F_B4F0), keep(0xFFB4_CCE2))
    } else {
        (keep(0xFF3C_8ED0), keep(0xFF8F_D8FF), keep(0xFF2C_4A66))
    };
    let per = 32 / n;
    let gap = if n > 16 { 3 } else { 4 };
    let bw = (r.w + gap) / n as u16 - gap;
    let floor = if mirror {
        r.y + r.h * 3 / 4
    } else {
        r.bottom()
    };
    let tall = floor - r.y;
    for k in 0..n {
        let of = |v: &[u8; 32]| {
            let sum: u32 = v[k * per..(k + 1) * per]
                .iter()
                .map(|&b| u32::from(b))
                .sum();
            (sum / per as u32 * u32::from(tall) / 100) as u16
        };
        // a moving picture's frame: each bar at its own place in its bounce
        let step = f32::from(STEP.with(std::cell::Cell::get));
        let live = 0.78 + 0.22 * (step * 1.05 + k as f32 * 1.7).sin();
        let p = of(&PEAKS).max(4);
        let h = ((f32::from(of(&BANDS)) * live) as u16).clamp(2, p);
        let x = r.x + k as u16 * (bw + gap);
        // The bar: its foot deeper, its head lighter (two fills, no ramp).
        f.push(Cmd::Fill {
            r: Rect::new(x, floor - h, bw, h),
            color: body,
        });
        f.push(Cmd::Fill {
            r: Rect::new(x, floor - h, bw, (h / 3).max(1)),
            color: head,
        });
        f.push(Cmd::Fill {
            r: Rect::new(x, floor - p - 3, bw, 2),
            color: TEXT,
        });
        if mirror {
            f.push(Cmd::Fill {
                r: Rect::new(x, floor + 2, bw, (h / 3).min(r.bottom() - floor - 2)),
                color: glint,
            });
        }
    }
}

/// The three keys in `r`, the middle one on: back, pause, next.
fn keys(f: &mut Frame, cx: &Ctx, r: Rect, size: u16) {
    static SIGNS: OnceLock<Vec<(Sign, u16, bool, &'static Image)>> = OnceLock::new();
    let light = cx.look.light;
    let signs = SIGNS.get_or_init(|| {
        let mut all = Vec::new();
        for s in [Sign::Back, Sign::Pause, Sign::Next, Sign::Play] {
            for size in [16u16, 20, 24] {
                for light in [false, true] {
                    // The on key's sign stays white (the gel's lit glass);
                    // the others take the look's text color.
                    let c = if light && s != Sign::Pause {
                        0xFF1C_2228
                    } else {
                        0xFFF0_F2F4
                    };
                    all.push((s, size, light, sign(s, size, c)));
                }
            }
        }
        all
    });
    let kw = (r.w - 16) / 3;
    for (k, s) in [Sign::Back, Sign::Pause, Sign::Next]
        .into_iter()
        .enumerate()
    {
        let key = Rect::new(r.x + k as u16 * (kw + 8), r.y, kw, r.h);
        kit::key(
            f,
            cx,
            key,
            if s == Sign::Pause {
                KeyState::On
            } else {
                KeyState::Rest
            },
        );
        let (_, _, _, img) = signs
            .iter()
            .find(|(g, z, l, _)| *g == s && *z == size && *l == light)
            .expect("a sign's size");
        f.push(Cmd::Image {
            x: key.x + (key.w - size) / 2,
            y: key.y + (key.h - size) / 2,
            img,
        });
    }
}

/// The app frame's band over a window darkened for reading.
fn frame(f: &mut Frame, cx: &Ctx) {
    f.push(Cmd::Tint {
        r: Rect::new(0, 36, W, 564),
        color: keep(0x5800_0000),
    });
    kit::large_title(f, cx, kit::BAND_TOP, b"Music", LIVE, kit::tint::NOTES);
}

/// The seek bar with its two times.
fn seek(f: &mut Frame, cx: &Ctx, x: u16, y: u16, w: u16) {
    kit::text(f, x, y + 8, cx.fonts.label, DIM, b"1:42");
    kit::right(f, x + w, y + 8, cx.fonts.label, DIM, b"7:29");
    kit::slider(f, cx, Rect::new(x + 52, y, w - 104, 4), 23);
}

/// Where the sound goes: the page's own PLAYS TO row.
fn plays_to(f: &mut Frame, cx: &Ctx, y: u16) {
    let r = Rect::new(MARGIN, y, WIDE, kit::ROW + 8);
    kit::panel(f, cx, r);
    kit::row_words(
        f,
        cx,
        Rect::new(r.x, r.y + 4, r.w, kit::ROW),
        12,
        b"Sound",
        b"A50 headset",
        b"HEADSET",
        DIM,
    );
}

/// The songs after this one.
const NEXT: [(&[u8], &[u8], &[u8]); 5] = [
    (b"Age of Consent", b"New Order", b"5:16"),
    (b"Your Silent Face", b"New Order", b"6:00"),
    (b"Leave Me Alone", b"New Order", b"4:40"),
    (b"The Village", b"New Order", b"4:37"),
    (b"Ultraviolence", b"New Order", b"4:52"),
];

/// `n` rows of the list from `y`, in one glass group.
fn list(f: &mut Frame, cx: &Ctx, y: u16, n: usize, playing: bool) {
    let g = Rect::new(MARGIN, y, WIDE, n as u16 * kit::ROW + 8);
    kit::panel(f, cx, g);
    for (k, (title, artist, time)) in NEXT.iter().take(n).enumerate() {
        let row = Rect::new(g.x, g.y + 4 + k as u16 * kit::ROW, g.w, kit::ROW);
        let (title, artist, time) = if playing && k == 0 {
            (TITLE, ARTIST, &b"7:29"[..])
        } else {
            (*title, *artist, *time)
        };
        if playing && k == 0 {
            kit::key(f, cx, row, KeyState::On);
            // The playing row's own small meters.
            meters(f, cx, Rect::new(row.x + 14, row.y + 14, 28, 24), 4, false);
            kit::text(f, row.x + 54, row.y + 22, cx.fonts.ui, TEXT, title);
            kit::text(f, row.x + 54, row.y + 44, cx.fonts.label, DIM, artist);
        } else {
            kit::text(f, row.x + 16, row.y + 22, cx.fonts.ui, TEXT, title);
            kit::text(f, row.x + 16, row.y + 44, cx.fonts.label, DIM, artist);
        }
        kit::right(f, row.right() - 16, row.y + 32, cx.fonts.ui, DIM, time);
    }
}

/// M1, "Record": the song as a record whose ring is its progress, the
/// meters under it, the keys, where it plays, what is next.
fn m1_record(f: &mut Frame, cx: &Ctx) {
    frame(f, cx);
    let top = kit::CONTENT.y;
    let card = Rect::new(MARGIN, top, WIDE, 300);
    kit::panel(f, cx, card);
    record(f, cx, card.x + 16, card.y + 16, 184);
    let tx = card.x + 216;
    kit::text(f, tx, card.y + 40, cx.fonts.label, DIM, b"NOW PLAYING");
    f.text(tx, card.y + 76, cx.fonts.title, TEXT, TITLE);
    kit::text(f, tx, card.y + 104, cx.fonts.ui, TEXT, ARTIST);
    kit::fitted(
        f,
        tx,
        card.y + 128,
        cx.fonts.ui,
        DIM,
        ALBUM,
        card.right() - 12 - tx,
    );
    meters(
        f,
        cx,
        Rect::new(tx, card.y + 144, card.right() - 16 - tx, 52),
        16,
        false,
    );
    seek(f, cx, card.x + 16, card.y + 220, card.w - 32);
    keys(
        f,
        cx,
        Rect::new(card.x + 16, card.y + 244, card.w - 32, 44),
        20,
    );
    plays_to(f, cx, card.bottom() + 8);
    let y = card.bottom() + 8 + kit::ROW + 16;
    list(f, cx, y, 1, false);
}

/// M2, "Meters": the sound itself is the picture: the 32 bands wide with
/// their peak caps and a reflection, the time large.
fn m2_meters(f: &mut Frame, cx: &Ctx) {
    frame(f, cx);
    let top = kit::CONTENT.y;
    let card = Rect::new(MARGIN, top, WIDE, 358);
    kit::panel(f, cx, card);
    kit::text(
        f,
        card.x + 16,
        card.y + 26,
        cx.fonts.label,
        DIM,
        b"NOW PLAYING",
    );
    kit::right(
        f,
        card.right() - 16,
        card.y + 26,
        cx.fonts.label,
        DIM,
        b"3 OF 12",
    );
    meters(
        f,
        cx,
        Rect::new(card.x + 16, card.y + 40, card.w - 32, 168),
        32,
        true,
    );
    cover_at(f, card.x + 16, card.y + 220, 60);
    f.text(card.x + 88, card.y + 246, cx.fonts.title, TEXT, TITLE);
    kit::text(
        f,
        card.x + 88,
        card.y + 272,
        cx.fonts.ui,
        DIM,
        b"New Order, Power, Corruption & Lies",
    );
    seek(f, cx, card.x + 16, card.y + 288, card.w - 32);
    keys(
        f,
        cx,
        Rect::new(card.x + 16, card.y + 306, card.w - 32, 44),
        20,
    );
    plays_to(f, cx, card.bottom() + 8);
}

/// M3, "Library first": the songs fill the page; the player is a card at
/// the top that stays as the list moves (Android's mini player, ours with
/// the record and the keys in it).
fn m3_library(f: &mut Frame, cx: &Ctx) {
    frame(f, cx);
    let top = kit::CONTENT.y;
    let card = Rect::new(MARGIN, top, WIDE, 112);
    kit::panel(f, cx, card);
    cover_at(f, card.x + 12, card.y + 8, 96);
    let tx = card.x + 120;
    f.text(tx, card.y + 36, cx.fonts.title, TEXT, TITLE);
    kit::text(
        f,
        tx,
        card.y + 60,
        cx.fonts.ui,
        DIM,
        b"New Order   1:42 of 7:29",
    );
    keys(
        f,
        cx,
        Rect::new(tx, card.y + 68, card.right() - 12 - tx, 36),
        16,
    );
    let chips = Rect::new(MARGIN, card.bottom() + 10, WIDE, 36);
    kit::chips(
        f,
        cx,
        chips,
        &[b"Songs", b"Artists", b"Albums", b"Playlists"],
        0,
        kit::tint::NOTES,
    );
    list(f, cx, chips.bottom() + 10, 5, true);
}

/// A row of desktop icons under a widget (Classic's own cells).
fn desk_row(f: &mut Frame, cx: &Ctx, top: u16, rows: u16) {
    const ICONS: [(&str, &[u8]); 8] = [
        ("Calendar", b"Calendar"),
        ("Tasks", b"Tasks"),
        ("Notes", b"Notes"),
        ("Inbox", b"Inbox"),
        ("Contacts", b"Contacts"),
        ("Browser", b"Browser"),
        ("Media", b"Media"),
        ("Games", b"Games"),
    ];
    for (k, (name, label)) in ICONS.iter().enumerate().take(usize::from(rows) * 4) {
        let cell = Rect::new((k as u16 % 4) * 120, top + (k as u16 / 4) * 94, 120, 94);
        icon(f, name, 48, cell.x + 36, cell.y + 6);
        let w = cx.fonts.ui.width(label);
        let x = cell.x + (cell.w - w) / 2;
        f.text(x + 1, cell.y + 79, cx.fonts.ui, keep(0xB000_0000), label);
        f.text(x, cell.y + 78, cx.fonts.ui, keep(0xFFFF_FFFF), label);
    }
}

/// Classic's bars in the look's color.
fn classic_bars(f: &mut Frame, cx: &Ctx) {
    bars(
        f,
        cx,
        if cx.look.light {
            Bars::Blue
        } else {
            Bars::Black
        },
        false,
    );
}

/// W1: the Classic desktop's large widget: the record, the song, the
/// meters, the seek bar and the keys on one glass.
fn w1_large(f: &mut Frame, cx: &Ctx) {
    let r = Rect::new(12, 46, 456, 200);
    kit::panel(f, cx, r);
    record(f, cx, r.x + 12, r.y + 12, 96);
    let tx = r.x + 122;
    kit::text(f, tx, r.y + 30, cx.fonts.label, DIM, b"NOW PLAYING");
    f.text(tx, r.y + 62, cx.fonts.title, TEXT, TITLE);
    kit::text(f, tx, r.y + 88, cx.fonts.ui, DIM, ARTIST);
    meters(
        f,
        cx,
        Rect::new(r.right() - 150, r.y + 62, 134, 40),
        16,
        false,
    );
    seek(f, cx, r.x + 16, r.y + 124, r.w - 32);
    keys(f, cx, Rect::new(r.x + 16, r.y + 146, r.w - 32, 42), 20);
    desk_row(f, cx, 258, 2);
    classic_bars(f, cx);
}

/// W2: the small widget, one glass line: the record, the song, the keys;
/// the meters small beside the name. More room for icons.
fn w2_small(f: &mut Frame, cx: &Ctx) {
    let r = Rect::new(12, 46, 456, 76);
    kit::panel(f, cx, r);
    cover_at(f, r.x + 6, r.y + 6, 64);
    let tx = r.x + 80;
    kit::text(f, tx, r.y + 32, cx.fonts.ui, TEXT, TITLE);
    kit::text(f, tx, r.y + 56, cx.fonts.label, DIM, b"NEW ORDER  1:42");
    meters(f, cx, Rect::new(tx + 124, r.y + 14, 44, 22), 8, false);
    keys(f, cx, Rect::new(r.right() - 190, r.y + 16, 178, 44), 16);
    desk_row(f, cx, 136, 2);
    classic_bars(f, cx);
}

// ---- The realistic looks (the owner, 2026-12-12: "realistic vista xp
// looking animation app"): the player as an object under a lamp, the
// Aero way: a deck, a platter, a tonearm, orb keys, a cover with its
// reflection. Every piece is a picture the CPU paints once at the app's
// start (as the ring gauge and the gloss disc are); what moves is the
// 3D engine turning or sliding those pictures, so the motion is free.

/// A picture `w` x `h` whose color at a point is `at` (straight alpha),
/// its edges blended by 3 x 3 samples a pixel.
fn painted(w: u16, h: u16, at: impl Fn(f32, f32) -> [f32; 4]) -> &'static Image {
    painted_from(0, 0, w, h, at)
}

/// [`painted`], the picture the `w` x `h` part of the drawing whose corner
/// is (`ox`, `oy`).
fn painted_from(
    ox: u16,
    oy: u16,
    w: u16,
    h: u16,
    at: impl Fn(f32, f32) -> [f32; 4],
) -> &'static Image {
    let at = |x: f32, y: f32| at(x + f32::from(ox), y + f32::from(oy));
    let (pw, ph) = (usize::from(w), usize::from(h));
    let mut px = vec![0u32; pw * ph];
    for y in 0..ph {
        for x in 0..pw {
            let mut c = [0.0f32; 4];
            for k in 0..9 {
                let s = at(
                    x as f32 + ((k % 3) as f32 + 0.5) / 3.0,
                    y as f32 + ((k / 3) as f32 + 0.5) / 3.0,
                );
                for i in 0..3 {
                    c[i] += s[i] * s[3] / 9.0;
                }
                c[3] += s[3] / 9.0;
            }
            let a = c[3];
            if a > 0.0 {
                for v in &mut c[..3] {
                    *v /= a;
                }
            }
            px[y * pw + x] = pack(c);
        }
    }
    Box::leak(Box::new(Image {
        w,
        h,
        px: Box::leak(px.into_boxed_slice()),
    }))
}

/// A picture kept by its name, painted once.
fn kept(name: String, make: impl FnOnce() -> &'static Image) -> &'static Image {
    type Kept = Vec<(String, &'static Image)>;
    static PICS: OnceLock<std::sync::Mutex<Kept>> = OnceLock::new();
    let mut pics = PICS.get_or_init(Default::default).lock().expect("pictures");
    if let Some((_, p)) = pics.iter().find(|(n, _)| *n == name) {
        return p;
    }
    let img = make();
    pics.push((name, img));
    img
}

/// `top` laid over `under` (straight alpha).
fn over(under: [f32; 4], top: [f32; 4]) -> [f32; 4] {
    let a = top[3] + under[3] * (1.0 - top[3]);
    if a <= 0.0 {
        return [0.0; 4];
    }
    let mut c = [0.0, 0.0, 0.0, a];
    for i in 0..3 {
        c[i] = (top[i] * top[3] + under[i] * under[3] * (1.0 - top[3])) / a;
    }
    c
}

/// How far inside a rounded box (`w` x `h`, corners `rad`) a point is,
/// in pixels (negative outside).
fn in_box(x: f32, y: f32, w: f32, h: f32, rad: f32) -> f32 {
    let qx = (x - w / 2.0).abs() - (w / 2.0 - rad);
    let qy = (y - h / 2.0).abs() - (h / 2.0 - rad);
    let out = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    rad - out - qx.max(qy).min(0.0)
}

/// The 2D engine's picture cache is 384 KiB, so the mock-up draws the deck
/// as two halves (`part` 0 and 1) and the arm as its own box; on the X51v
/// the deck is two shaded 3D quads with no picture at all, and the platter
/// with its record one 16-bit texture.
///
/// The deck: piano-black lacquer with the lamp's band across it, a fine
/// light edge, a small blue lamp by the speed mark.
fn deck(w: u16, h: u16, part: u16) -> &'static Image {
    kept(format!("deck{w}x{h}-{part}"), || {
        let (fw, fh) = (f32::from(w), f32::from(h));
        painted_from(0, part * (h / 2), w, h / 2, |x, y| {
            let d = in_box(x, y, fw, fh, 16.0);
            if d < 0.0 {
                return [0.0; 4];
            }
            let mut v = 0.115 - 0.07 * (y / fh);
            // the lamp's band, falling from the upper left
            let band = (x * 0.55 + y) / fh;
            if band < 0.62 {
                v += 0.075 * (1.0 - (band / 0.62).powi(2));
            }
            let mut c = [v * 0.92, v, v * 1.12, 1.0];
            if d < 1.2 {
                c = [0.55, 0.60, 0.68, 1.0];
            } else if d < 2.6 {
                c = [0.02, 0.02, 0.03, 1.0];
            }
            // the speed lamp
            let (lx, ly) = (x - (fw - 34.0), y - (fh - 30.0));
            let l = (lx * lx + ly * ly).sqrt();
            if l < 4.5 {
                c = [0.55, 0.85, 1.0, 1.0];
            } else if l < 14.0 {
                let g = (1.0 - (l - 4.5) / 9.5).powi(2) * 0.55;
                c = over(c, [0.25, 0.60, 1.0, g]);
            }
            c
        })
    })
}

/// The platter: turned aluminum (the lathe's rings catch the lamp in
/// two fans), its rim's strobe dots, a soft shadow under it.
fn platter(size: u16) -> &'static Image {
    kept(format!("platter{size}"), || {
        let half = f32::from(size) / 2.0;
        painted(size, size, |x, y| {
            let (dx, dy) = ((x - half) / half, (y - half) / half);
            let r = (dx * dx + dy * dy).sqrt();
            if r > 1.0 {
                return [0.0; 4];
            }
            if r > 0.955 {
                // the shadow on the deck
                return [0.0, 0.0, 0.0, 0.55 * (1.0 - (r - 0.955) / 0.045)];
            }
            let rr = r / 0.955;
            let theta = dy.atan2(dx);
            let fan = (theta + 0.9).cos().abs().powi(5);
            let rings = 0.5 + 0.5 * (rr * half * 2.6).sin();
            let mut v = 0.42 + 0.44 * fan + 0.05 * rings;
            if rr > 0.90 {
                // the rim: a bevel, the strobe's dots
                let dot = ((theta / std::f32::consts::PI * 48.0).floor() as i32).rem_euclid(2) == 0;
                v = if rr > 0.975 {
                    0.80
                } else if dot && rr > 0.915 && rr < 0.96 {
                    0.16
                } else {
                    0.52 + 0.30 * fan
                };
            }
            [v * 0.97, v, v * 1.04, 1.0]
        })
    })
}

/// A point's distance from the line from `a` to `b`, and how far along
/// it (0 at `a`, 1 at `b`).
fn from_line(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> (f32, f32) {
    let (vx, vy) = (b.0 - a.0, b.1 - a.1);
    let t = (((p.0 - a.0) * vx + (p.1 - a.1) * vy) / (vx * vx + vy * vy)).clamp(0.0, 1.0);
    let (cx, cy) = (a.0 + vx * t - p.0, a.1 + vy * t - p.1);
    ((cx * cx + cy * cy).sqrt(), t)
}

/// Where the needle sits: on the record (centre `c`) at `rho` from its
/// middle, the arm `len` long from its pivot `p`.
fn needle(p: (f32, f32), c: (f32, f32), len: f32, rho: f32) -> (f32, f32) {
    let (ux, uy) = (c.0 - p.0, c.1 - p.1);
    let d = (ux * ux + uy * uy).sqrt();
    let (ux, uy) = (ux / d, uy / d);
    let a = (d * d + len * len - rho * rho) / (2.0 * d);
    let h = (len * len - a * a).max(0.0).sqrt();
    // the lower of the two places (the arm comes round the record's right)
    let (nx, ny) = if ux < 0.0 { (uy, -ux) } else { (-uy, ux) };
    (p.0 + a * ux + h * nx, p.1 + a * uy + h * ny)
}

/// The tonearm over a `w` x `h` deck: its pivot at `p`, its needle at
/// `tip`: a chromed tube, the headshell, the counterweight, the bearing's
/// cap, and its shadow on what is under it. On the X51v the arm is one
/// picture the 3D engine turns about its pivot as the song plays.
fn tonearm(area: Rect, p: (f32, f32), tip: (f32, f32), k: f32, name: &str) -> &'static Image {
    kept(
        format!("arm{name}-{}-{}", tip.0 as i32, tip.1 as i32),
        || {
            let (ux, uy) = (tip.0 - p.0, tip.1 - p.1);
            let len = (ux * ux + uy * uy).sqrt();
            let (ux, uy) = (ux / len, uy / len);
            let along = |k: f32| (p.0 + ux * k, p.1 + uy * k);
            let shape = |x: f32, y: f32| -> [f32; 4] {
                let q = (x, y);
                let mut c = [0.0f32; 4];
                let metal = |d: f32, half: f32, lo: f32, hi: f32| {
                    // a tube under a lamp: a bright line off its middle
                    let k = 1.0 - ((d / half) - 0.25).abs().min(1.0);
                    let v = lo + (hi - lo) * k.powi(2);
                    [v * 0.96, v, v * 1.05, 1.0]
                };
                // the bearing's base
                let pd = ((x - p.0).powi(2) + (y - p.1).powi(2)).sqrt();
                if pd < 27.0 * k {
                    let v = if pd > 24.0 * k {
                        0.50
                    } else {
                        0.13 + 0.10 * (1.0 - pd / (24.0 * k))
                    };
                    c = [v, v, v * 1.08, 1.0];
                }
                // the counterweight, behind the pivot
                let (d, _) = from_line(q, along(-22.0 * k), along(-52.0 * k));
                if d < 12.0 * k {
                    c = over(c, metal(d, 12.0 * k, 0.10, 0.46));
                }
                // the tube
                let (d, _) = from_line(q, along(-22.0 * k), along(len - 30.0 * k));
                if d < 3.6 * k.max(0.75) {
                    c = over(c, metal(d, 3.6 * k.max(0.75), 0.48, 1.0));
                }
                // the headshell, and the finger lift off its side
                let (d, t) = from_line(q, along(len - 32.0 * k), along(len + 6.0 * k));
                if d < 8.0 * k && t > 0.0 && t < 1.0 {
                    c = over(c, metal(d, 8.0 * k, 0.07, 0.34));
                }
                let lift = (
                    tip.0 - uy * 15.0 * k + ux * 2.0,
                    tip.1 + ux * 15.0 * k + uy * 2.0,
                );
                let (d, _) = from_line(q, tip, lift);
                if d < 1.8 {
                    c = over(c, metal(d, 1.8, 0.5, 0.95));
                }
                // the bearing's cap
                if pd < 13.0 * k {
                    let v = 0.55 + 0.42 * (1.0 - ((pd / (13.0 * k)) - 0.3).abs()).powi(3);
                    c = [v * 0.97, v, v * 1.04, 1.0];
                }
                c
            };
            painted_from(area.x, area.y, area.w, area.h, |x, y| {
                // the shadow, the lamp up and to the left
                let s = shape(x - 5.0 * k, y - 8.0 * k);
                over([0.0, 0.0, 0.0, s[3] * 0.38], shape(x, y))
            })
        },
    )
}

/// An orb key (the Aero way): a glass ball lit from inside at its foot,
/// the lamp's gloss across its top, a chrome ring round it, its sign in
/// white. `rgb` is the glass's color.
fn orb(size: u16, rgb: [f32; 3], sign: Sign) -> &'static Image {
    let name = format!(
        "orb{size}-{}-{}",
        pack([rgb[0], rgb[1], rgb[2], 1.0]),
        sign as u8
    );
    kept(name, || {
        let half = f32::from(size) / 2.0;
        painted(size, size, |x, y| {
            let (dx, dy) = ((x - half) / half, (y - half) / half);
            let r = (dx * dx + dy * dy).sqrt();
            if r > 1.0 {
                return [0.0; 4];
            }
            if r > 0.88 {
                // the chrome ring
                let theta = dy.atan2(dx);
                let v = 0.38 + 0.58 * (theta + 0.9).cos().abs().powi(3);
                let v = if r > 0.975 || r < 0.895 { v * 0.45 } else { v };
                return [v * 0.97, v, v * 1.05, 1.0];
            }
            let rr = r / 0.88;
            // lit from inside at the foot, dark at the shoulder
            let glow = (-(dx * dx * 1.6 + (dy - 0.62).powi(2) * 2.4)).exp();
            let k = (0.34 + 1.15 * glow) * (1.0 - 0.45 * rr.powi(5));
            let mut c = [
                rgb[0] * k + 0.30 * glow,
                rgb[1] * k + 0.34 * glow,
                rgb[2] * k + 0.36 * glow,
                1.0,
            ];
            // the sign, with its shadow
            let box_px = f32::from(size) * 0.40;
            let to = |v: f32, o: f32| (((v - o) - (half - box_px / 2.0)) * 64.0) as i32;
            let b = (box_px * 64.0) as i32;
            let hit = |o: f32| {
                let (sx, sy) = (to(x, o), to(y, o));
                sx >= 0 && sy >= 0 && sx < b && sy < b && inside(sign, sx, sy, b)
            };
            let pale = rgb[0] + rgb[1] + rgb[2] > 1.8;
            if hit(1.2) {
                c = over(
                    c,
                    if pale {
                        [1.0, 1.0, 1.0, 0.6]
                    } else {
                        [0.0, 0.0, 0.0, 0.45]
                    },
                );
            }
            if hit(0.0) {
                c = if pale {
                    [0.12, 0.15, 0.20, 1.0]
                } else {
                    [0.97, 0.98, 1.0, 1.0]
                };
            }
            // the lamp's gloss: the top half, brightest at its crown
            let (ex, ey) = (dx / 0.70, (dy + 0.44) / 0.42);
            if ex * ex + ey * ey < 1.0 {
                let g = 0.62 - 0.40 * ((dy + 0.86) / 0.84).clamp(0.0, 1.0);
                c = over(c, [1.0, 1.0, 1.0, g]);
            }
            c
        })
    })
}

const ORB_BLUE: [f32; 3] = [0.10, 0.42, 0.92];
const ORB_SMOKE: [f32; 3] = [0.22, 0.25, 0.30];

/// The three orb keys centred on (`cx_`, `cy`): back, the large pause
/// (blue: it is playing), next.
fn orbs(f: &mut Frame, mid: u16, cy: u16, big: u16, small: u16) {
    let (main, side) = match STYLE.with(std::cell::Cell::get) {
        1 => (ORB_BLUE, [0.06, 0.20, 0.52]),
        2 => (ORB_BLUE, [0.80, 0.83, 0.87]),
        3 => ([0.96, 0.52, 0.06], ORB_SMOKE),
        _ => (ORB_BLUE, ORB_SMOKE),
    };
    let gap = 18;
    for (sign, size, rgb, x) in [
        (Sign::Back, small, side, mid - big / 2 - gap - small),
        (Sign::Pause, big, main, mid - big / 2),
        (Sign::Next, small, side, mid + big / 2 + gap),
    ] {
        f.push(Cmd::Image {
            x,
            y: cy - size / 2,
            img: orb(size, rgb, sign),
        });
    }
}

/// A1, "Turntable": the player is a record deck under a lamp. The record
/// turns, the tonearm tracks across it as the song plays (its place is
/// the song's progress), the keys are glass orbs.
fn a1_turntable(f: &mut Frame, cx: &Ctx) {
    frame(f, cx);
    let top = kit::CONTENT.y;
    let (dw, dh) = (WIDE, 292);
    for part in 0..2 {
        f.push(Cmd::Image {
            x: MARGIN,
            y: top + part * (dh / 2),
            img: deck(dw, dh, part),
        });
    }
    let (plat, disc) = (276u16, 248u16);
    let centre = (MARGIN + 16 + plat / 2, top + dh / 2);
    f.push(Cmd::Image {
        x: centre.0 - plat / 2,
        y: centre.1 - plat / 2,
        img: platter(plat),
    });
    f.push(Cmd::Image {
        x: centre.0 - disc / 2,
        y: centre.1 - disc / 2,
        img: vinyl(disc, TURNED.with(std::cell::Cell::get)),
    });
    // the arm: its needle 23% of the way in (the song's 1:42 of 7:29)
    let pivot = (f32::from(dw) - 74.0, 62.0);
    let c = (f32::from(centre.0 - MARGIN), f32::from(dh) / 2.0);
    let rho = 118.0 - 0.23 * (118.0 - 56.0);
    let tip = needle(pivot, c, 236.0, rho);
    // the arm's own box on the deck: from the needle to the counterweight
    let left = tip.0 as u16 - 28;
    let area = Rect::new(left, 2, dw - left, tip.1 as u16 + 26);
    f.push(Cmd::Image {
        x: MARGIN + area.x,
        y: top + area.y,
        img: tonearm(area, pivot, tip, 1.0, "a1"),
    });
    let card = Rect::new(MARGIN, top + dh + 8, WIDE, 172);
    kit::panel(f, cx, card);
    f.text(card.x + 16, card.y + 34, cx.fonts.title, TEXT, TITLE);
    kit::text(
        f,
        card.x + 16,
        card.y + 60,
        cx.fonts.ui,
        DIM,
        b"New Order, Power, Corruption & Lies",
    );
    seek(f, cx, card.x + 16, card.y + 80, card.w - 32);
    orbs(f, W / 2, card.y + 130, 68, 50);
    kit::right(
        f,
        card.right() - 16,
        card.y + 32,
        cx.fonts.label,
        DIM,
        b"3 OF 12",
    );
}

/// A sleeve's face at (`u`, `v`): the song's cover, or with none yet the
/// made sleeve every album gets until its cover is found: card in the
/// album's own color (`kit::colour_of` its name), a record's ring pressed
/// through it, a small disc at its middle.
fn sleeve_rgb(u: f32, v: f32, blank: bool) -> [f32; 3] {
    if !blank {
        return cover_rgb(u, v);
    }
    let c = kit::colour_of(ALBUM);
    let ch = |s: u32| ((c >> s) & 0xFF) as f32 / 255.0;
    let base = [ch(16), ch(8), ch(0)];
    let (dx, dy) = (u - 0.5, v - 0.5);
    let r = (dx * dx + dy * dy).sqrt();
    // card stock: lighter at the lamp's corner
    let mut k = 0.62 + 0.30 * (1.0 - (u + v) / 2.0);
    // the record's ring, worn through from inside
    if (r - 0.44).abs() < 0.012 {
        k += 0.10;
    }
    // the disc at the middle, its hole
    if r < 0.16 {
        k = if r < 0.03 { 0.25 } else { 1.25 - r * 1.5 };
    } else if r < 0.175 {
        k *= 0.7;
    }
    [base[0] * k, base[1] * k, base[2] * k]
}

/// The record's sleeve (`size` a side, in a picture 14 wider and taller
/// for its shadow): the cover printed on card under a laminate, the Aero
/// way: the lamp's reflection a bright curved pane across its top left,
/// a light edge where the card catches it, the mouth at its right edge
/// (two lips of card, the dark between them) that the record slides out
/// of, its shadow on the glass behind.
fn sleeve(size: u16, blank: bool) -> &'static Image {
    let radio = RADIO.with(std::cell::Cell::get);
    kept(format!("sleeve{size}{blank}{radio}"), || {
        let n = f32::from(size);
        painted(size + 14, size + 14, |x, y| {
            sleeve_at(x, y, n, |u, v| sleeve_rgb(u, v, blank))
        })
    })
}

/// The sleeve's pixel at (`x`, `y`) of its picture (`n` a side, 14 more
/// for the shadow), the cover's print at (`u`, `v`) given by `print`.
fn sleeve_at(x: f32, y: f32, n: f32, print: impl Fn(f32, f32) -> [f32; 3]) -> [f32; 4] {
    // the shadow, down and to the right of the lamp
    let d = in_box(x - 9.0, y - 11.0, n, n, 4.0);
    let shade = [0.0, 0.0, 0.0, 0.50 * ((d + 5.0) / 9.0).clamp(0.0, 1.0)];
    let (sx, sy) = (x - 2.0, y - 2.0);
    if in_box(sx, sy, n, n, 1.5) < 0.0 {
        return shade;
    }
    let (u, v) = (sx / n, sy / n);
    let rgb = print(u, v);
    // away from the lamp the card is a little darker
    let dim = 1.0 - 0.12 * (u + v) / 2.0;
    let mut c = [rgb[0] * dim, rgb[1] * dim, rgb[2] * dim, 1.0];
    // the laminate's reflection: a pane with a curved lower edge
    let arc = 0.56 - 0.34 * u - 0.12 * u * u;
    if v < arc {
        c = over(c, [1.0, 1.0, 1.0, 0.24 - 0.14 * (v / arc)]);
    } else if v < arc + 0.012 {
        c = over(c, [1.0, 1.0, 1.0, 0.10]);
    }
    // a second, faint pane low on the right (the room behind)
    if u + v > 1.55 {
        c = over(c, [1.0, 1.0, 1.0, 0.05]);
    }
    let right = n - sx;
    if sx < 1.0 || sy < 1.0 {
        c = over(c, [1.0, 1.0, 1.0, 0.55]);
    } else if sx < 3.0 {
        // the spine's fold
        c = over(c, [0.0, 0.0, 0.0, 0.20]);
    }
    if right < 1.0 {
        c = over(c, [1.0, 1.0, 1.0, 0.40]);
    } else if right < 3.2 {
        c = over(c, [0.0, 0.0, 0.0, 0.62]);
    } else if right < 4.2 {
        c = over(c, [1.0, 1.0, 1.0, 0.30]);
    }
    if n - sy < 1.0 {
        c = over(c, [0.0, 0.0, 0.0, 0.45]);
    }
    c
}

/// The sleeve and the record mirrored in the glass they stand on (`w`
/// wide, `h` tall, under the sleeve's foot): the sleeve `size` a side at
/// the left, the record (`disc` across, its middle `mid` from the left,
/// turned `deg`) behind it; fading out.
fn stage_mirror(
    w: u16,
    h: u16,
    size: u16,
    disc: u16,
    mid: f32,
    deg: u16,
    blank: bool,
) -> &'static Image {
    let radio = RADIO.with(std::cell::Cell::get);
    kept(format!("mirror{w}-{mid}-{deg}-{blank}-{radio}"), || {
        let (n, half) = (f32::from(size), f32::from(disc) / 2.0);
        painted(w, h, |x, y| {
            // the floor's line is the sleeve's foot: this row shows the
            // row as far above it
            let up = n - y;
            let a = 0.62 * (1.0 - y / f32::from(h)).powf(1.3);
            if x < n {
                let rgb = sleeve_rgb(x / n, up / n, blank);
                return [rgb[0], rgb[1], rgb[2], a];
            }
            let c = vinyl_rgba((x - mid) / half, (up - n / 2.0) / half, half, deg);
            [c[0], c[1], c[2], c[3] * a]
        })
    })
}

/// The meters as glass (`w` x `h`, `n` bars) at the moving picture's
/// `step`: each bar a lit tube (deep blue at its foot to cyan at its
/// head, the lamp's line down its left), a bright cap at its peak, its
/// reflection in the glass under it. One small picture the CPU repaints
/// each frame from the decoder's bands (10,000 pixels: under a
/// millisecond on the X51v).
fn glass_meters(w: u16, h: u16, n: usize, step: u16, style: u8) -> &'static Image {
    kept(format!("meters{w}x{h}-{n}-{step}-{style}"), || {
        let per = 32 / n;
        let floor = f32::from(h) * 0.74;
        let pitch = f32::from(w) / n as f32;
        let bw = pitch - 4.0;
        let level = |v: &[u8; 32], k: usize| {
            let sum: u32 = v[k * per..(k + 1) * per]
                .iter()
                .map(|&b| u32::from(b))
                .sum();
            sum as f32 / per as f32 / 100.0 * floor
        };
        painted(w, h, |x, y| {
            let k = ((x / pitch) as usize).min(n - 1);
            let fx = (x - k as f32 * pitch) / bw;
            if fx > 1.0 {
                return [0.0; 4];
            }
            let live = 0.78 + 0.22 * (f32::from(step) * 1.05 + k as f32 * 1.7).sin();
            let peak = level(&PEAKS, k).max(5.0);
            let tall = (level(&BANDS, k) * live).clamp(3.0, peak);
            // above the floor, or its mirror below
            let (up, fade) = if y <= floor {
                (floor - y, 1.0)
            } else {
                let t = y - floor;
                (
                    t,
                    0.34 * (1.0 - t / (f32::from(h) - floor)).max(0.0).powf(1.4),
                )
            };
            let tube = 0.72 + 0.50 * (1.0 - ((fx - 0.30).abs() / 0.70).min(1.0)).powi(2);
            if up <= tall {
                let t = up / floor;
                if style == 3 {
                    // the hi-fi's lamps: segments, green to amber to red
                    if up % 6.0 > 4.4 {
                        return [0.0; 4];
                    }
                    let c = if t < 0.55 {
                        [0.25, 0.95, 0.35]
                    } else if t < 0.8 {
                        [1.0, 0.78, 0.12]
                    } else {
                        [1.0, 0.28, 0.16]
                    };
                    return [c[0] * tube, c[1] * tube, c[2] * tube, fade];
                }
                let c = [
                    (0.05 + 0.55 * t) * tube,
                    (0.32 + 0.62 * t) * tube,
                    (0.80 + 0.20 * t) * tube,
                ];
                return [c[0], c[1], c[2], fade];
            }
            if up >= peak && up < peak + 2.5 {
                return [0.85, 0.97, 1.0, fade];
            }
            [0.0; 4]
        })
    })
}

/// The transport's bar, the Aero way: a pill of black glass, its upper
/// half the lamp's gel (a hard line where it ends), a light rim.
fn glass_bar(w: u16, h: u16, style: u8) -> &'static Image {
    kept(format!("bar{w}x{h}-{style}"), || {
        let (fw, fh) = (f32::from(w), f32::from(h));
        painted(w, h, |x, y| {
            let d = in_box(x, y, fw, fh, fh / 2.0);
            if d < 0.0 {
                return [0.0; 4];
            }
            let t = y / fh;
            match style {
                // chrome: bright above the hard line, the floor's light
                // coming back up below it
                2 => {
                    if d < 1.1 {
                        return [0.42, 0.45, 0.50, 1.0];
                    }
                    let v = if t < 0.48 {
                        0.98 - 0.16 * t
                    } else {
                        0.66 + 0.26 * (t - 0.48) / 0.52
                    };
                    [v * 0.98, v * 0.99, v, 1.0]
                }
                // brushed aluminum: the brush's fine lines along it
                3 => {
                    if d < 1.1 {
                        return [0.90, 0.90, 0.88, 1.0];
                    }
                    if d < 2.2 {
                        return [0.25, 0.24, 0.23, 1.0];
                    }
                    let line = ((y * 91.7 + (x / 29.0).floor() * 7.3).sin() * 43_758.5)
                        .fract()
                        .abs();
                    let v = 0.60 + 0.16 * (1.0 - t) + 0.07 * line;
                    [v, v * 0.99, v * 0.96, 1.0]
                }
                _ => {
                    if d < 1.1 {
                        return [0.72, 0.78, 0.86, 0.85];
                    }
                    if d < 2.3 {
                        return [0.0, 0.0, 0.0, 0.9];
                    }
                    let v = 0.13 - 0.09 * t;
                    // black glass, or Media Center's blue
                    let mut c = if style == 1 {
                        [0.05 - 0.03 * t, 0.22 - 0.13 * t, 0.60 - 0.30 * t, 0.94]
                    } else {
                        [v * 0.9, v, v * 1.15, 0.90]
                    };
                    if t < 0.48 {
                        c = over(c, [1.0, 1.0, 1.0, 0.20 - 0.12 * (t / 0.48)]);
                    }
                    // a little of the lamp's blue coming up from the foot
                    let foot = (t - 0.6).max(0.0) / 0.4;
                    over(c, [0.20, 0.55, 1.0, 0.16 * foot * foot])
                }
            }
        })
    })
}

/// The stage behind the sleeve (`w` x `h`, its floor's line `floor` down;
/// drawn as two halves, `part` 0 and 1, each inside the picture cache):
/// treatment 1, Media Center's blue hall with its two sweeps of light and
/// a glossy floor; 2, a white studio with a pale floor; 3, a hi-fi shelf:
/// a charcoal wall under a warm lamp, the shelf walnut.
fn stage(w: u16, h: u16, floor: f32, part: u16, style: u8) -> &'static Image {
    kept(format!("stage{w}x{h}-{part}-{style}"), || {
        let (fw, fh) = (f32::from(w), f32::from(h));
        let mix = |a: [f32; 3], b: [f32; 3], t: f32| {
            let t = t.clamp(0.0, 1.0);
            [
                a[0] + (b[0] - a[0]) * t,
                a[1] + (b[1] - a[1]) * t,
                a[2] + (b[2] - a[2]) * t,
            ]
        };
        painted_from(0, part * (h / 2), w, h / 2, |x, y| {
            if in_box(x, y, fw, fh, 10.0) < 0.0 {
                return [0.0; 4];
            }
            let down = (y - floor) / (fh - floor);
            let wall = y < floor;
            let rgb = match style {
                1 => {
                    if wall {
                        let d = ((x - fw * 0.34).powi(2) + (y + 30.0).powi(2)).sqrt() / (fw * 0.85);
                        let mut c = mix([0.16, 0.52, 0.95], [0.02, 0.07, 0.27], d);
                        // the two sweeps of light
                        for (mid, swing, turn, at, wide, a) in [
                            (62.0, 30.0, 3.1, 0.6, 26.0, 0.26),
                            (124.0, 22.0, 4.0, 2.2, 16.0, 0.15),
                        ] {
                            let line = mid + swing * (x / fw * turn + at).sin();
                            let k = 1.0 - ((y - line).abs() / wide).min(1.0);
                            c = mix(c, [0.55, 0.92, 1.0], a * k * k);
                        }
                        // the floor's glow on the wall's foot
                        mix(
                            c,
                            [0.45, 0.85, 1.0],
                            0.30 * (1.0 - (floor - y) / 14.0).max(0.0),
                        )
                    } else if y < floor + 1.4 {
                        [0.70, 0.92, 1.0]
                    } else {
                        mix([0.05, 0.18, 0.46], [0.01, 0.03, 0.12], down)
                    }
                }
                2 => {
                    if wall {
                        let v = 0.97 - 0.15 * (y / floor);
                        let edge = ((x / fw - 0.5).abs() * 2.0).powi(3) * 0.07;
                        [(v - edge) * 0.975, (v - edge) * 0.985, v - edge]
                    } else if y < floor + 1.2 {
                        [0.60, 0.63, 0.68]
                    } else {
                        let v = 0.90 - 0.12 * down;
                        [v * 0.97, v * 0.98, v]
                    }
                }
                _ => {
                    if wall {
                        let d = ((x - fw * 0.30).powi(2) + (y + 40.0).powi(2)).sqrt() / (fw * 0.75);
                        mix([0.52, 0.38, 0.22], [0.10, 0.09, 0.09], d)
                    } else if y < floor + 1.2 {
                        [0.10, 0.05, 0.02]
                    } else if y < floor + 2.4 {
                        [0.72, 0.52, 0.32]
                    } else {
                        // walnut: the grain's long waves and its fine lines
                        let wave = (x * 0.045 + 3.0 * (y * 0.33 + x * 0.012).sin()).sin();
                        let fine = (x * 0.9 + y * 2.3).sin() * 0.03;
                        let c = mix([0.42, 0.25, 0.13], [0.25, 0.13, 0.06], 0.5 + 0.5 * wave);
                        let k = 1.0 - 0.35 * down + fine;
                        [c[0] * k, c[1] * k, c[2] * k]
                    }
                }
            };
            [rgb[0], rgb[1], rgb[2], 1.0]
        })
    })
}

/// The seek bar as glass (`w` wide): a groove, the played part a lit
/// tube with its glow, a glass bead where the song is (`part` of 255).
fn glass_seek(w: u16, part: u16) -> &'static Image {
    kept(format!("seek{w}-{part}"), || {
        let (fw, mid) = (f32::from(w), 9.0f32);
        let at = 9.0 + (fw - 18.0) * f32::from(part) / 255.0;
        painted(w, 18, |x, y| {
            let mut c = [0.0f32; 4];
            let dy = (y - mid).abs();
            let ends = x > 6.0 && x < fw - 6.0;
            // the played part's glow, then the groove, then the tube
            if x < at && ends && dy < 7.0 {
                c = [0.30, 0.75, 1.0, 0.30 * (1.0 - dy / 7.0).powi(2)];
            }
            if ends && dy < 3.0 {
                c = over(
                    c,
                    if y > mid + 1.6 {
                        [1.0, 1.0, 1.0, 0.30]
                    } else {
                        [0.0, 0.0, 0.0, 0.55]
                    },
                );
                if x < at && dy < 2.2 {
                    let t = (y - (mid - 2.2)) / 4.4;
                    c = [0.55 - 0.40 * t, 0.95 - 0.40 * t, 1.0, 1.0];
                }
            }
            // the bead
            let r = ((x - at).powi(2) + (y - mid).powi(2)).sqrt() / 8.0;
            if r < 1.0 {
                let glow =
                    (-((x - at) / 8.0).powi(2) * 1.6 - ((y - mid) / 8.0 - 0.5).powi(2) * 2.4).exp();
                let k = 0.55 + 0.9 * glow;
                let mut b = [0.35 * k + 0.4 * glow, 0.62 * k + 0.4 * glow, 0.98 * k, 1.0];
                if y < mid - 0.5 && r < 0.8 {
                    b = over(b, [1.0, 1.0, 1.0, 0.45]);
                }
                if r > 0.86 {
                    b = [0.80, 0.86, 0.94, 1.0];
                }
                c = b;
            }
            c
        })
    })
}

/// A2, "Glass stage" (the owner's pick of the first drafts, 2026-12-12,
/// with his asks: more real, more Vista, the cover on the record's box,
/// the record moving, a needle). The song's sleeve stands on glass with
/// its reflection; the record slides out of the sleeve's mouth when a song
/// starts and turns while it plays; a small tonearm comes onto it, its
/// place the song's progress; the meters are lit glass tubes; the keys are
/// orbs on a bar of black glass.
///
/// Rule 0: Windows Media Player 11 on Vista shows a flat cover and the
/// Aero frame round it; Aero's own rules (Microsoft's four words for it:
/// authentic, energetic, reflective, open) are light from the top left,
/// glass that reflects, a glow on what is lit, things that move as real
/// things do. Ours takes those rules to the thing itself, which the 2700G
/// can afford: each piece is one picture painted once; the 3D engine
/// slides the record, turns it and swings the arm, so the motion is 60
/// frames a second while the processor decodes the song.
fn a2_stage(f: &mut Frame, cx: &Ctx) {
    frame(f, cx);
    let get =
        |c: &'static std::thread::LocalKey<std::cell::Cell<u16>>| c.with(std::cell::Cell::get);
    let (out, arm, deg, step) = (get(&OUT), get(&ARM), get(&TURNED), get(&STEP));
    let blank = BLANK.with(std::cell::Cell::get);
    let top = kit::CONTENT.y;
    let card = Rect::new(MARGIN, top, WIDE, 380);
    kit::panel(f, cx, card);
    let style = STYLE.with(std::cell::Cell::get);
    let (size, disc) = (176u16, 168u16);
    let (x, y) = (card.x + 24, card.y + 16);
    if style != 0 {
        // the stage behind it all, its floor's line the sleeve's foot
        let (sw, sh) = (card.w - 12, 232u16);
        for part in 0..2 {
            f.push(Cmd::Image {
                x: card.x + 6,
                y: card.y + 6 + part * (sh / 2),
                img: stage(sw, sh, f32::from(y + size - card.y - 6), part, style),
            });
        }
    }
    // the record first: the sleeve lies over what is still inside it
    let inside = x + size - disc - 6;
    let shown = x + size - disc / 2 + 4;
    let rx = inside + (shown - inside) * out / 100;
    f.push(Cmd::Image {
        x: rx,
        y: y + (size - disc) / 2,
        img: vinyl(disc, deg),
    });
    f.push(Cmd::Image {
        x: x - 2,
        y: y - 2,
        img: sleeve(size, blank),
    });
    let mw = shown + disc - x;
    f.push(Cmd::Image {
        x,
        y: y + size + 1,
        img: stage_mirror(mw, 42, size, disc, f32::from(rx + disc / 2 - x), deg, blank),
    });
    // the needle: at rest beside the record, then onto it, 23% of the way in
    let centre = (
        f32::from(shown + disc / 2 - card.x),
        f32::from(y + size / 2 - card.y),
    );
    let pivot = (f32::from(card.w) - 44.0, 44.0);
    let on = 78.0 - 0.23 * 38.0;
    let rho = 100.0 + (on - 100.0) * f32::from(arm) / 100.0;
    let tip = needle(pivot, centre, 150.0, rho);
    let area = Rect::new(card.w - 204, 6, 204, 170);
    f.push(Cmd::Image {
        x: card.x + area.x,
        y: card.y + area.y,
        img: tonearm(area, pivot, tip, 0.62, "a2"),
    });
    let mx = card.right() - 16 - 112;
    f.push(Cmd::Image {
        x: mx,
        y: card.y + 106,
        img: glass_meters(112, 122, 8, step, style),
    });
    f.text(card.x + 16, card.y + 266, cx.fonts.title, TEXT, TITLE);
    kit::right(
        f,
        card.right() - 16,
        card.y + 262,
        cx.fonts.label,
        DIM,
        b"3 OF 12",
    );
    kit::text(
        f,
        card.x + 16,
        card.y + 288,
        cx.fonts.ui,
        DIM,
        b"New Order, Power, Corruption & Lies",
    );
    let sy = card.y + 298;
    kit::text(f, card.x + 16, sy + 14, cx.fonts.label, DIM, b"1:42");
    kit::right(f, card.right() - 16, sy + 14, cx.fonts.label, DIM, b"7:29");
    f.push(Cmd::Image {
        x: card.x + 68,
        y: sy,
        img: glass_seek(card.w - 136, PART),
    });
    let bar = Rect::new(card.x + 56, card.y + 326, card.w - 112, 46);
    f.push(Cmd::Image {
        x: bar.x,
        y: bar.y,
        img: glass_bar(bar.w, bar.h, style),
    });
    orbs(f, W / 2, bar.y + bar.h / 2, 62, 40);
    if blank {
        // the cover's own row: where it was looked for, the key that
        // looks online (the dock or Wi-Fi) and keeps what it finds
        let r = Rect::new(MARGIN, card.bottom() + 8, WIDE, kit::ROW + 8);
        kit::panel(f, cx, r);
        kit::row_words(
            f,
            cx,
            Rect::new(r.x, r.y + 4, r.w, kit::ROW),
            12,
            b"Album cover",
            b"None in the song or on the card",
            b"FIND ONLINE",
            DIM,
        );
    } else {
        plays_to(f, cx, card.bottom() + 8);
    }
}

/// The still looks' state: the record out and turned a little, the needle
/// on it, the song's own cover.
fn still() {
    TURNED.with(|t| t.set(24));
    STEP.with(|t| t.set(0));
    OUT.with(|t| t.set(100));
    ARM.with(|t| t.set(100));
    BLANK.with(|t| t.set(false));
    STYLE.with(|t| t.set(0));
}

/// A2's treatments, for the owner's choice (2026-12-12: "I like the
/// layout but not the look, give me mockups to choose from"): the same
/// layout and motion, four materials.
const STYLES: [(&str, &str); 4] = [
    (
        "black",
        "black glass: the card's own Aero glass, the transport a pill of black glass",
    ),
    (
        "blue",
        "Media Center blue: a deep blue hall with two sweeps of light and a glossy floor, a blue glass transport",
    ),
    (
        "silver",
        "silver: a white studio, the transport chrome, silver side keys",
    ),
    (
        "hifi",
        "hi-fi shelf: a charcoal wall under a warm lamp, a walnut shelf, brushed aluminum, lamp meters, an amber key",
    ),
];

/// R756's full-screen app: the mini player that stays at the top of its
/// library screens (the record turning, the song, its keys).
fn mini_player(f: &mut Frame, cx: &Ctx, y: u16) {
    let r = Rect::new(MARGIN, y, WIDE, 72);
    kit::panel(f, cx, r);
    record(f, cx, r.x + 10, r.y + 8, 56);
    kit::text(f, r.x + 78, r.y + 30, cx.fonts.ui, TEXT, TITLE);
    kit::text(f, r.x + 78, r.y + 52, cx.fonts.label, DIM, ARTIST);
    orbs(f, r.right() - 76, r.y + 36, 40, 28);
}

/// The library's tabs, `on` the chosen one.
fn tabs(f: &mut Frame, cx: &Ctx, y: u16, on: usize) {
    let names: [&[u8]; 4] = [b"Songs", b"Albums", b"Artists", b"Playlists"];
    let w = (WIDE - 3 * 6) / 4;
    for (k, name) in names.iter().enumerate() {
        let r = Rect::new(MARGIN + k as u16 * (w + 6), y, w, 40);
        kit::key(
            f,
            cx,
            r,
            if k == on {
                KeyState::On
            } else {
                KeyState::Rest
            },
        );
        kit::centred(f, r, r.y + 26, cx.fonts.label, TEXT, name);
    }
}

/// F1, Now Playing: the black-glass stage whole, and under it what plays
/// next (the queue, reordered by dragging a row), with shuffle and repeat.
fn f1_now(f: &mut Frame, cx: &Ctx) {
    a2_stage(f, cx);
    let y = kit::CONTENT.y + 388;
    kit::text(f, MARGIN + 4, y + 16, cx.fonts.label, DIM, b"UP NEXT");
    kit::right(
        f,
        W - MARGIN - 4,
        y + 16,
        cx.fonts.label,
        DIM,
        b"SHUFFLE   REPEAT ALL",
    );
    list(f, cx, y + 24, 2, false);
}

/// F2, Albums: every album a sleeve on the wall (its own cover, or the made
/// sleeve in its color until one is found), the mini player above.
fn f2_albums(f: &mut Frame, cx: &Ctx) {
    frame(f, cx);
    let top = kit::CONTENT.y;
    mini_player(f, cx, top);
    tabs(f, cx, top + 80, 1);
    let names: [&[u8]; 6] = [
        b"Power, Corruption",
        b"Low-Life",
        b"Technique",
        b"Brotherhood",
        b"Substance",
        b"Movement",
    ];
    let side = 120u16;
    let gap = (WIDE - 3 * (side + 14)) / 2;
    for (k, name) in names.iter().enumerate() {
        let (col, row) = (k as u16 % 3, k as u16 / 3);
        let x = MARGIN + col * (side + 14 + gap);
        let y = top + 132 + row * (side + 50);
        f.push(Cmd::Image {
            x,
            y,
            img: sleeve(side, k % 2 == 1),
        });
        kit::text(f, x + 2, y + side + 32, cx.fonts.label, TEXT, name);
    }
}

/// F3, Songs: every song by title in letter groups, the letters down the
/// right edge to jump (a stylus drag or the D-pad), the mini player above.
fn f3_songs(f: &mut Frame, cx: &Ctx) {
    frame(f, cx);
    let top = kit::CONTENT.y;
    mini_player(f, cx, top);
    tabs(f, cx, top + 80, 0);
    let y = top + 128;
    kit::text(f, MARGIN + 4, y + 16, cx.fonts.label, DIM, b"A");
    let g = Rect::new(MARGIN, y + 24, WIDE - 30, 5 * kit::ROW + 8);
    kit::panel(f, cx, g);
    let songs: [(&[u8], &[u8], &[u8]); 5] = [
        (b"Age of Consent", b"New Order", b"5:16"),
        (b"All Day Long", b"New Order", b"5:13"),
        (b"Angel Dust", b"New Order", b"3:44"),
        (b"As It Is When It Was", b"New Order", b"3:46"),
        (b"Avalanche", b"New Order", b"3:13"),
    ];
    for (k, (title, artist, time)) in songs.iter().enumerate() {
        let row = Rect::new(g.x, g.y + 4 + k as u16 * kit::ROW, g.w, kit::ROW);
        kit::text(f, row.x + 16, row.y + 22, cx.fonts.ui, TEXT, title);
        kit::text(f, row.x + 16, row.y + 44, cx.fonts.label, DIM, artist);
        kit::right(f, row.right() - 16, row.y + 32, cx.fonts.ui, DIM, time);
    }
    // the letters
    let rail = Rect::new(W - MARGIN - 24, y, 24, 5 * kit::ROW + 32);
    kit::panel(f, cx, rail);
    for (k, c) in b"ABCDEFGHIJKLMNOPRSTW".iter().enumerate() {
        let at = rail.y + 14 + k as u16 * 14;
        let r = Rect::new(rail.x, at - 11, rail.w, 14);
        kit::centred(
            f,
            r,
            at,
            cx.fonts.label,
            if k == 0 { TEXT } else { DIM },
            &[*c],
        );
    }
}

/// A concept: its name, what it shows, how it draws.
type Look = (&'static str, &'static str, fn(&mut Frame, &Ctx));

/// Every music player look, light and dark.
/// R805 (the owner, kit os-0038: "in 'Now playing' the buttons are halfway
/// off the screen, the whole thing needs a redesign to look and function
/// better"): the full-screen Now Playing three ways, each in the picked
/// black glass with everything whole on one page: no band repeating the
/// title bar's "Music" (76 px), shuffle and repeat in the transport itself.
///
/// The stage in `card`: the sleeve `size` square, its record, the needle
/// and the meters.
fn r805_stage(f: &mut Frame, card: Rect, size: u16, meters_w: u16) {
    let disc = size - 8;
    let (x, y) = (card.x + 20, card.y + 14);
    let shown = x + size - disc / 2 + 4;
    f.push(Cmd::Image {
        x: shown,
        y: y + (size - disc) / 2,
        img: vinyl(disc, 24),
    });
    f.push(Cmd::Image {
        x: x - 2,
        y: y - 2,
        img: sleeve(size, false),
    });
    let mw = shown + disc - x;
    f.push(Cmd::Image {
        x,
        y: y + size + 1,
        img: stage_mirror(
            mw,
            30,
            size,
            disc,
            f32::from(shown + disc / 2 - x),
            24,
            false,
        ),
    });
    let centre = (
        f32::from(shown + disc / 2 - card.x),
        f32::from(y + size / 2 - card.y),
    );
    let pivot = (
        f32::from(card.w) - 40.0,
        if size > 200 { 66.0 } else { 40.0 },
    );
    let k = f32::from(size) / 176.0;
    let tip = needle(
        pivot,
        centre,
        (f32::from(card.w) - 40.0 - centre.0) * 0.82,
        70.0 * k,
    );
    let area = Rect::new(card.w - 204, 6, 204, 170);
    f.push(Cmd::Image {
        x: card.x + area.x,
        y: card.y + area.y,
        img: tonearm(
            area,
            pivot,
            tip,
            0.62,
            if size > 200 { "r805big" } else { "r805" },
        ),
    });
    if meters_w > 0 {
        f.push(Cmd::Image {
            x: card.right() - 16 - meters_w,
            y: y + size - 76,
            img: glass_meters(meters_w, 106, 8, 0, 0),
        });
    }
}

/// The song's two lines and the seek bar from `y`.
fn r805_song(f: &mut Frame, cx: &Ctx, card: Rect, y: u16) {
    f.text(card.x + 16, y + 24, cx.fonts.title, TEXT, TITLE);
    kit::right(
        f,
        card.right() - 16,
        y + 20,
        cx.fonts.label,
        DIM,
        b"3 OF 12",
    );
    kit::text(
        f,
        card.x + 16,
        y + 46,
        cx.fonts.ui,
        DIM,
        b"New Order, Power, Corruption & Lies",
    );
    kit::text(f, card.x + 16, y + 72, cx.fonts.label, DIM, b"1:42");
    kit::right(f, card.right() - 16, y + 72, cx.fonts.label, DIM, b"7:29");
    f.push(Cmd::Image {
        x: card.x + 68,
        y: y + 58,
        img: glass_seek(card.w - 136, PART),
    });
}

/// The transport whole: shuffle, back, play, next, repeat on one bar.
fn r805_dock(f: &mut Frame, cx: &Ctx, card: Rect, y: u16) {
    let bar = Rect::new(card.x + 12, y, card.w - 24, 56);
    f.push(Cmd::Image {
        x: bar.x,
        y: bar.y,
        img: glass_bar(bar.w, bar.h, 0),
    });
    for (x, word, on) in [
        (bar.x + 14, &b"SHUFFLE"[..], false),
        (bar.right() - 14 - 92, b"REPEAT", true),
    ] {
        let r = Rect::new(x, bar.y + 10, 92, 36);
        let st = if on { KeyState::On } else { KeyState::Rest };
        kit::key(f, cx, r, st);
        kit::centred(f, r, r.y + 23, cx.fonts.label, TEXT, word);
    }
    orbs(f, W / 2, bar.y + bar.h / 2, 62, 44);
}

/// The page behind: the window darkened, the app's five tabs at its foot.
fn r805_page(f: &mut Frame, cx: &Ctx) {
    f.push(Cmd::Tint {
        r: Rect::new(0, 36, W, 564),
        color: keep(0x5800_0000),
    });
    let names: [&[u8]; 5] = [b"Playing", b"Songs", b"Albums", b"Artists", b"Genres"];
    let w = WIDE / 5;
    for (k, name) in names.iter().enumerate() {
        let r = Rect::new(MARGIN + k as u16 * w, 554, w, 42);
        if k == 0 {
            kit::key(
                f,
                cx,
                Rect::new(r.x + 2, r.y + 2, r.w - 4, r.h - 4),
                KeyState::On,
            );
        }
        kit::centred(f, r, r.y + 27, cx.fonts.ui, TEXT, name);
    }
}

/// What plays next, `n` whole rows from `y`.
fn r805_next(f: &mut Frame, cx: &Ctx, y: u16, n: usize) {
    // (its heading on the glass with its rows, read over any picture)
    let g = Rect::new(MARGIN, y, WIDE, n as u16 * 44 + 26);
    kit::panel(f, cx, g);
    kit::text(f, g.x + 14, y + 18, cx.fonts.label, DIM, b"UP NEXT");
    kit::right(
        f,
        g.right() - 14,
        y + 18,
        cx.fonts.label,
        DIM,
        b"9 SONGS, 42 MIN",
    );
    for (k, (title, artist, time)) in NEXT.iter().take(n).enumerate() {
        let r = Rect::new(g.x, g.y + 22 + k as u16 * 44, g.w, 44);
        kit::text(f, r.x + 14, r.y + 20, cx.fonts.ui, TEXT, title);
        kit::text(f, r.x + 14, r.y + 37, cx.fonts.label, DIM, artist);
        kit::right(f, r.right() - 14, r.y + 27, cx.fonts.label, DIM, time);
    }
}

/// N1: the stage, the whole transport, the next two songs.
fn r805_n1(f: &mut Frame, cx: &Ctx) {
    r805_page(f, cx);
    let card = Rect::new(MARGIN, 44, WIDE, 376);
    kit::panel(f, cx, card);
    r805_stage(f, card, 176, 112);
    r805_song(f, cx, card, card.y + 222);
    r805_dock(f, cx, card, card.bottom() - 66);
    r805_next(f, cx, card.bottom() + 6, 2);
}

/// N2: the cover as big as the page allows, the volume under it.
fn r805_n2(f: &mut Frame, cx: &Ctx) {
    r805_page(f, cx);
    let card = Rect::new(MARGIN, 44, WIDE, 502);
    kit::panel(f, cx, card);
    r805_stage(f, card, 256, 0);
    r805_song(f, cx, card, card.y + 302);
    r805_dock(f, cx, card, card.y + 386);
    let y = card.bottom() - 34;
    kit::text(f, card.x + 16, y + 12, cx.fonts.label, DIM, b"VOLUME");
    kit::slider(f, cx, Rect::new(card.x + 92, y + 6, card.w - 156, 4), 60);
    kit::right(f, card.right() - 16, y + 12, cx.fonts.label, DIM, b"60%");
}

/// N3: a small stage, the queue the page's main part.
fn r805_n3(f: &mut Frame, cx: &Ctx) {
    r805_page(f, cx);
    let card = Rect::new(MARGIN, 44, WIDE, 250);
    kit::panel(f, cx, card);
    let (x, y) = (card.x + 14, card.y + 12);
    f.push(Cmd::Image {
        x: x + 44,
        y: y + 3,
        img: vinyl(90, 24),
    });
    f.push(Cmd::Image {
        x: x - 2,
        y: y - 2,
        img: sleeve(96, false),
    });
    let tx = x + 148;
    f.text(tx, y + 28, cx.fonts.title, TEXT, TITLE);
    kit::text(f, tx, y + 54, cx.fonts.ui, DIM, ARTIST);
    kit::text(f, tx, y + 78, cx.fonts.ui, DIM, ALBUM);
    kit::text(f, card.x + 16, y + 132, cx.fonts.label, DIM, b"1:42");
    kit::right(f, card.right() - 16, y + 132, cx.fonts.label, DIM, b"7:29");
    f.push(Cmd::Image {
        x: card.x + 68,
        y: y + 118,
        img: glass_seek(card.w - 136, PART),
    });
    r805_dock(f, cx, card, card.bottom() - 70);
    r805_next(f, cx, card.bottom() + 4, 5);
}

pub fn mocks() -> Vec<Mock> {
    let looks: [Look; 17] = [
        (
            "r805-n1-stage",
            "Now Playing N1: the record stage, every key on one bar, the next two songs",
            r805_n1,
        ),
        (
            "r805-n2-cover",
            "Now Playing N2: the biggest cover the page holds, every key on one bar, the volume",
            r805_n2,
        ),
        (
            "r805-n3-queue",
            "Now Playing N3: a small player over the next five songs",
            r805_n3,
        ),
        (
            "music-f1-now",
            "Music F1 (R756), the full-screen app's Now Playing: the black-glass stage whole, what plays next under it, shuffle and repeat",
            f1_now,
        ),
        (
            "music-f2-albums",
            "Music F2 (R756), the full-screen app's Albums: every album a sleeve on the wall, the mini player and the library's tabs above",
            f2_albums,
        ),
        (
            "music-f3-songs",
            "Music F3 (R756), the full-screen app's Songs: every song in letter groups, the letters down the edge to jump, the mini player above",
            f3_songs,
        ),
        (
            "music-a1-turntable",
            "Music A1, Turntable: a record deck under a lamp: the record turns, the tonearm's place is the song's progress, glass orb keys",
            a1_turntable,
        ),
        (
            "music-a2-stage",
            "Music A2, Glass stage: the sleeve standing on glass with its reflection, the record out of its mouth and turning, the needle on it, glass meters, orb keys on black glass",
            a2_stage,
        ),
        (
            "music-a2-blue",
            "Music A2 in Media Center blue: a deep blue hall with two sweeps of light and a glossy floor, a blue glass transport",
            a2_stage,
        ),
        (
            "music-a2-silver",
            "Music A2 in silver: a white studio, a chrome transport, silver side keys",
            a2_stage,
        ),
        (
            "music-a2-hifi",
            "Music A2 as a hi-fi shelf: a charcoal wall under a warm lamp, a walnut shelf, brushed aluminum, lamp meters, an amber key",
            a2_stage,
        ),
        (
            "music-a2-nocover",
            "Music A2 with no cover yet: the made sleeve in the album's color, and the row that finds the cover online and keeps it",
            a2_stage,
        ),
        (
            "music-m1-record",
            "Music M1, Record: the song as a record whose ring is its progress, the meters, the keys, where it plays, what is next",
            m1_record,
        ),
        (
            "music-m2-meters",
            "Music M2, Meters: the sound's 32 bands wide with peak caps and a reflection, the song and keys under them",
            m2_meters,
        ),
        (
            "music-m3-library",
            "Music M3, Library first: the player a card that stays at the top, the songs filling the page",
            m3_library,
        ),
        (
            "music-w1-classic-large",
            "Music W1: Classic's large widget: record, song, meters, seek bar and keys on one glass",
            w1_large,
        ),
        (
            "music-w2-classic-small",
            "Music W2: Classic's small widget: one glass line, record, song and keys",
            w2_small,
        ),
    ];
    let mut all = redesign::mocks();
    all.extend(radio::mocks());
    all.extend(film::mocks());
    all.extend(pages::mocks());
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
                    BLANK.with(|b| b.set(name.ends_with("nocover")));
                    let style = STYLES.iter().position(|(n, _)| name.ends_with(n));
                    STYLE.with(|t| t.set(style.unwrap_or(0) as u8));
                    s.set_appearance(look);
                    s.preview_home(Some(draw));
                }),
            });
        }
    }
    // The moving pictures, both looks (the sheet tool joins the frames):
    // A1's record turning; A2 from a song's start: the record out of its
    // sleeve, the needle onto it, the turn.
    for (suffix, look) in [
        ("", rp_weather::settings::Appearance::Light),
        ("-dark", rp_weather::settings::Appearance::Dark),
    ] {
        for k in 0..TURN_FRAMES {
            all.push(Mock {
                name: Box::leak(format!("music-turn-a1{suffix}-{k:02}").into_boxed_str()),
                what: "Music A1's moving picture (one frame of the record's turn)",
                prepare: Box::new(move |s| {
                    still();
                    TURNED.with(|t| t.set(k * 360 / TURN_FRAMES));
                    STEP.with(|t| t.set(k));
                    s.set_appearance(look);
                    s.preview_home(Some(a1_turntable));
                }),
            });
        }
        for (style, (which, _)) in STYLES.iter().enumerate() {
            for k in 0..FILM_FRAMES {
                all.push(Mock {
                    name: Box::leak(
                        format!("music-turn-a2{which}{suffix}-{k:02}").into_boxed_str(),
                    ),
                    what: "Music A2's moving picture (one frame: the record out of its sleeve, the needle on, the turn)",
                    prepare: Box::new(move |s| {
                        still();
                        STYLE.with(|t| t.set(style as u8));
                        // out over 10 frames, eased; the needle over the next 6
                        let t = f32::from(k.min(10)) / 10.0;
                        OUT.with(|o| o.set((100.0 * (1.0 - (1.0 - t).powi(3))) as u16));
                        ARM.with(|a| a.set((k.saturating_sub(9) * 100 / 6).min(100)));
                        TURNED.with(|d| d.set(k.saturating_sub(6) * 16 % 360));
                        STEP.with(|t| t.set(k));
                        s.set_appearance(look);
                        s.preview_home(Some(a2_stage));
                    }),
                });
            }
        }
    }
    all
}

/// The black-glass page's pieces for the X51v (R708; docs/research/
/// music-player.md "The art as layers of one color each"): each a black
/// and a white 4-bit coverage picture (`Cmd::Cover`) the device draws in
/// that order over whatever is behind (the glass, the cover, the label).
///
/// Exact, not fitted: a stack of black and white see-through layers maps
/// what is behind, `b`, to `b * m + add` (one straight line), so the
/// piece painted over black gives `add` and over white `m + add`; then
/// the white layer is `add` and the black `1 - m / (1 - add)`, right to
/// within the sixteen steps of alpha. `at(x, y, behind)` paints the piece
/// with `behind` (0 black, 1 white) wherever the device shows something
/// else through it.
pub(crate) fn layers(
    w: u16,
    h: u16,
    white: [f32; 3],
    at: impl Fn(f32, f32, f32) -> [f32; 4],
) -> (Vec<u32>, Vec<u32>) {
    assert!(
        w.is_multiple_of(8),
        "a coverage picture is whole words wide"
    );
    let (pw, ph) = (usize::from(w), usize::from(h));
    let row = pw / 8;
    let (mut black, mut light) = (vec![0u32; row * ph], vec![0u32; row * ph]);
    for y in 0..ph {
        for x in 0..pw {
            // over black and over white, 16 samples a pixel
            let mut seen = [0.0f32; 2];
            for (k, b) in [0.0f32, 1.0].into_iter().enumerate() {
                for q in 0..16 {
                    let c = at(
                        x as f32 + ((q % 4) as f32 + 0.5) / 4.0,
                        y as f32 + ((q / 4) as f32 + 0.5) / 4.0,
                        b,
                    );
                    // green stands for the gray (the white layer's tint
                    // carries the rest)
                    seen[k] += (c[1] * c[3] + b * (1.0 - c[3])) / 16.0;
                }
            }
            let add = (seen[0] / white[1]).clamp(0.0, 1.0);
            let m = (seen[1] - seen[0]).clamp(0.0, 1.0);
            let k = if add >= 1.0 {
                0.0
            } else {
                (1.0 - m / (1.0 - add)).clamp(0.0, 1.0)
            };
            let nib = |v: f32| (v * 15.0 + 0.5) as u32;
            let at_bits = 8 * ((x / 2) % 4) + if x % 2 == 0 { 4 } else { 0 };
            black[y * row + x / 8] |= nib(k) << at_bits;
            light[y * row + x / 8] |= nib(add) << at_bits;
        }
    }
    (black, light)
}

/// The record without its label (`disc` across): the vinyl's black and
/// its grooves' and glints' light; the label is turned on the device.
pub(crate) fn record_layers(disc: u16) -> (Vec<u32>, Vec<u32>) {
    let half = f32::from(disc) / 2.0;
    layers(disc, disc, [0.95, 1.0, 1.0], |x, y, behind| {
        let (dx, dy) = ((x - half) / half, (y - half) / half);
        if (dx * dx + dy * dy).sqrt() < 0.40 {
            return [behind; 4].map(|_| 0.0);
        }
        vinyl_rgba(dx, dy, half, 0)
    })
}

/// The record's reflection in the glass floor under the sleeve's foot
/// (`disc` across, `h` tall), as the mock-up's `stage_mirror` paints it:
/// the record's lower half flipped, fading out downward (62% at the foot).
/// The label's place is left clear: the device has no turned label there.
pub(crate) fn record_mirror_layers(disc: u16, size: u16, h: u16) -> (Vec<u32>, Vec<u32>) {
    let (half, n) = (f32::from(disc) / 2.0, f32::from(size));
    layers(disc, h, [0.95, 1.0, 1.0], |x, y, _| {
        let a = 0.62 * (1.0 - y / f32::from(h)).powf(1.3);
        let (dx, dy) = ((x - half) / half, (n / 2.0 - y) / half);
        if (dx * dx + dy * dy).sqrt() < 0.40 {
            return [0.0; 4];
        }
        let c = vinyl_rgba(dx, dy, half, 0);
        [c[0], c[1], c[2], c[3] * a]
    })
}

/// The sleeve's laminate, edges and shadow over its cover (`size` a side,
/// in a picture 16 wider and taller: whole words): the device draws the
/// cover first, then these.
pub(crate) fn sleeve_layers(size: u16) -> (Vec<u32>, Vec<u32>) {
    let n = f32::from(size);
    layers(size + 16, size + 16, [1.0; 3], |x, y, behind| {
        sleeve_at(x, y, n, |_, _| [behind; 3])
    })
}

/// A picture already painted (straight alpha) as black and white
/// layers: over nothing, so what is behind shows wherever it is
/// see-through.
fn image_layers(img: &Image, w: u16, white: [f32; 3]) -> (Vec<u32>, Vec<u32>) {
    let at = |x: f32, y: f32| -> [f32; 4] {
        let (px, py) = (x as usize, y as usize);
        if px >= usize::from(img.w) || py >= usize::from(img.h) {
            return [0.0; 4];
        }
        let c = img.px[py * usize::from(img.w) + px];
        let ch = |s: u32| ((c >> s) & 0xFF) as f32 / 255.0;
        [ch(16), ch(8), ch(0), ch(24)]
    };
    layers(w, img.h, white, |x, y, _| at(x, y))
}

/// The places the tonearm is baked at across a song, from the record's
/// outer groove to its last, each its own pair of card files: the page
/// holds one and reads the next as the song passes it.
pub(crate) const ARM_STEPS: usize = 16;
/// The letter naming arm place `k` in its card stems (`MUS`, the letter,
/// then `B` or `W`): digits then letters, none that names the deck's other
/// pieces (`B`, `O`, `R`, `S`). The page's `ARM_PLACES` is the same list.
pub(crate) const ARM_PLACES: &[u8; ARM_STEPS] = b"0123456789ACDEFG";

/// The A2 deck's tonearm on the device (`a2_stage`'s geometry, from the
/// card's corner) with its needle `part` of the way through the song (0
/// the outer groove, 1 the last): its picture's box, its pivot and its
/// needle's tip.
pub(crate) fn deck_arm_at(part: f32) -> (Rect, (f32, f32), (f32, f32)) {
    let (size, disc) = (rp_app::kit::MUSIC_SLEEVE, rp_app::kit::MUSIC_DISC);
    let (x, y) = (20u16, 14u16);
    let shown = x + size - disc / 2 + 4;
    let centre = (f32::from(shown + disc / 2), f32::from(y + size / 2));
    let pivot = (f32::from(WIDE) - 44.0, 44.0);
    let on = 78.0 - part * 38.0;
    let tip = needle(pivot, centre, 150.0, on);
    let (w, h) = rp_app::kit::MUSIC_ARM;
    (Rect::new(WIDE - w, 6, w, h), pivot, tip)
}

/// A colored picture as the device keeps one (ARGB words, little-endian),
/// `side` a square, `img` in its middle.
fn argb_square(img: &Image, side: u16) -> Vec<u8> {
    let (s, iw, ih) = (usize::from(side), usize::from(img.w), usize::from(img.h));
    let (ox, oy) = ((s - iw) / 2, (s - ih) / 2);
    let mut px = vec![0u32; s * s];
    for y in 0..ih {
        for x in 0..iw {
            px[(oy + y) * s + ox + x] = img.px[y * iw + x];
        }
    }
    px.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// The black-glass Music page's baked pieces on the card (R708), each a
/// system picture file the page asks for by stem (`rp_today::system_pack`:
/// `MUS` and two letters), its words little-endian: the record's, the
/// sleeve's and the tonearm's black and white coverage layers; the orb
/// keys (32-bit: their glass is colored) and the seek bar's bead.
pub fn card_files() -> Vec<crate::usb::CardFile> {
    STYLE.with(|c| c.set(0));
    let bytes = |w: Vec<u32>| w.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
    let (rb, rw) = record_layers(rp_app::kit::MUSIC_DISC);
    let (sb, sw) = sleeve_layers(rp_app::kit::MUSIC_SLEEVE);
    let arm = |k: usize| {
        let (area, pivot, tip) = deck_arm_at(k as f32 / (ARM_STEPS - 1) as f32);
        let from = |p: (f32, f32)| (p.0 - f32::from(area.x), p.1 - f32::from(area.y));
        let name = format!("dev{k}");
        let img = tonearm(
            Rect::new(0, 0, area.w, area.h),
            from(pivot),
            from(tip),
            0.62,
            &name,
        );
        image_layers(img, area.w, [0.97, 1.0, 1.0])
    };
    let big = |sign| argb_square(orb(62, ORB_BLUE, sign), 64);
    let small = |sign| argb_square(orb(40, ORB_SMOKE, sign), 40);
    let named = |b: Vec<u8>, stem: &str, what| (b, stem.to_string(), what);
    let (mb, mw) = record_mirror_layers(
        rp_app::kit::MUSIC_DISC,
        rp_app::kit::MUSIC_SLEEVE,
        rp_app::kit::MUSIC_MIRROR,
    );
    let mut files = vec![
        named(bytes(rb), "MUSRB", "Music: the record's black"),
        named(bytes(rw), "MUSRW", "Music: the record's grooves and glints"),
        named(bytes(sb), "MUSSB", "Music: the sleeve's shadow and edges"),
        named(bytes(sw), "MUSSW", "Music: the sleeve's laminate"),
        named(big(Sign::Play), "MUSOP", "Music: the Play orb"),
        named(big(Sign::Pause), "MUSOH", "Music: the Pause orb"),
        named(small(Sign::Back), "MUSOB", "Music: the Back orb"),
        named(small(Sign::Next), "MUSON", "Music: the Next orb"),
        named(bytes(mb), "MUSMB", "Music: the record's reflection, shade"),
        named(bytes(mw), "MUSMW", "Music: the record's reflection, light"),
        named(
            {
                let (w, h) = rp_app::kit::MUSIC_BAR;
                glass_bar(w, h, 0)
                    .px
                    .iter()
                    .flat_map(|v| v.to_le_bytes())
                    .collect()
            },
            "MUSBR",
            "Music: the transport's black glass",
        ),
        // the dock's (R813): its record's label plain, whatever plays
        named(
            argb_square(orb(52, ORB_BLUE, Sign::Play), 52),
            "MUSQP",
            "Music: the dock's Play",
        ),
        named(
            argb_square(orb(52, ORB_BLUE, Sign::Pause), 52),
            "MUSQH",
            "Music: the dock's Pause",
        ),
        named(
            argb_square(vinyl(52, 24), 52)
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|p| {
                    let g = (u32::from(p[0]) + u32::from(p[1]) * 2 + u32::from(p[2])) / 4;
                    [g as u8, g as u8, g as u8, p[3]]
                })
                .collect(),
            "MUSQV",
            "Music: the dock's record",
        ),
    ];
    for (k, c) in ARM_PLACES.iter().enumerate() {
        let (b, w) = arm(k);
        let c = char::from(*c);
        files.push(named(
            bytes(b),
            &format!("MUS{c}B"),
            "Music: the tonearm's shade",
        ));
        files.push(named(
            bytes(w),
            &format!("MUS{c}W"),
            "Music: the tonearm's chrome",
        ));
    }
    files
}

#[cfg(test)]
mod layer_tests {
    use super::*;

    /// The two layers drawn as the X51v draws them (black, then white,
    /// each nibble widened by 17) over a gray `b`.
    fn shown(black: &[u32], light: &[u32], w: usize, x: usize, y: usize, b: f32) -> f32 {
        let nib = |words: &[u32]| {
            let word = words[y * (w / 8) + x / 8];
            let byte = (word >> (8 * ((x / 2) % 4))) & 0xFF;
            let n = if x.is_multiple_of(2) {
                byte >> 4
            } else {
                byte & 15
            };
            (n * 17) as f32 / 255.0
        };
        let (k, a) = (nib(black), nib(light));
        b * (1.0 - k) * (1.0 - a) + a
    }

    /// The sleeve's layers over three covers (black, mid, white) give the
    /// painted sleeve within the sixteen alpha steps' error, everywhere.
    #[test]
    fn the_layers_rebuild_the_painted_sleeve_over_any_cover() {
        let size = 64u16;
        let (black, light) = sleeve_layers(size);
        let w = usize::from(size) + 16;
        let n = f32::from(size);
        let mut worst = 0.0f32;
        for b in [0.0f32, 0.5, 1.0] {
            for y in 0..w {
                for x in 0..w {
                    let mut want = 0.0;
                    for q in 0..16 {
                        let c = sleeve_at(
                            x as f32 + ((q % 4) as f32 + 0.5) / 4.0,
                            y as f32 + ((q / 4) as f32 + 0.5) / 4.0,
                            n,
                            |_, _| [b; 3],
                        );
                        want += (c[1] * c[3] + b * (1.0 - c[3])) / 16.0;
                    }
                    worst = worst.max((shown(&black, &light, w, x, y, b) - want).abs());
                }
            }
        }
        assert!(worst < 0.06, "worst error {worst}");
    }

    #[test]
    fn the_record_is_opaque_vinyl_round_a_clear_label() {
        let disc = 64u16;
        let (black, light) = record_layers(disc);
        let w = usize::from(disc);
        // the vinyl hides what is behind: the same over black and white
        let (a, b) = (
            shown(&black, &light, w, 50, 32, 0.0),
            shown(&black, &light, w, 50, 32, 1.0),
        );
        assert!((a - b).abs() < 0.07, "{a} {b}");
        // the label's place shows what is behind; outside the disc too
        assert!((shown(&black, &light, w, 32, 32, 1.0) - 1.0).abs() < 0.01);
        assert!((shown(&black, &light, w, 0, 0, 1.0) - 1.0).abs() < 0.01);
    }
}
