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
//!   decoder made anyway. The record's ring is the song's progress. One
//!   player state feeds the page, the Classic widget and the bars' note.

use std::sync::OnceLock;

use rp_app::kit::{self, DIM, KeyState, TEXT, keep};
use rp_app::{Argb, Cmd, Ctx, Frame, Rect};
use rp_draw::Image;

use crate::app_mockups::Mock;
use crate::classic_mockups::{Bars, bars, icon};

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

/// The record: a gloss disc in the song's own color (`kit::colour_of` its
/// name, as a contact's avatar is colored), a darker label at its middle,
/// and round it the song's progress as the kit's ring gauge.
fn record(f: &mut Frame, cx: &Ctx, x: u16, y: u16, size: u16) {
    static PICS: OnceLock<Vec<(u16, bool, [&'static Image; 3])>> = OnceLock::new();
    let light = cx.look.light;
    let pics = PICS.get_or_init(|| {
        let mut all = Vec::new();
        for size in [64u16, 96, 184] {
            for light in [false, true] {
                let thick = (size / 16).max(4);
                let inner = size - 2 * thick - 8;
                let hub = inner / 3;
                let track = if light { 0x3040_5068 } else { 0x38F0_F2F4 };
                all.push((
                    size,
                    light,
                    [
                        picture(size, |px| {
                            kit::paint_ring(px, size, thick, PART, 0xFF7F_D0FF, track);
                        }),
                        picture(inner, |px| {
                            kit::paint_gloss_disc(px, inner, kit::colour_of(TITLE));
                        }),
                        picture(hub, |px| kit::paint_gloss_disc(px, hub, 0xFF1C_2228)),
                    ],
                ));
            }
        }
        all
    });
    let (_, _, [ring, disc, hub]) = pics
        .iter()
        .find(|(s, l, _)| *s == size && *l == light)
        .expect("a record's size");
    f.push(Cmd::Image { x, y, img: ring });
    let d = (size - disc.w) / 2;
    f.push(Cmd::Image {
        x: x + d,
        y: y + d,
        img: disc,
    });
    let h = (size - hub.w) / 2;
    f.push(Cmd::Image {
        x: x + h,
        y: y + h,
        img: hub,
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
        let (h, p) = (of(&BANDS).max(2), of(&PEAKS).max(4));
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
    f.text(card.x + 16, card.y + 246, cx.fonts.title, TEXT, TITLE);
    kit::text(
        f,
        card.x + 16,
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
    record(f, cx, card.x + 12, card.y + 8, 96);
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
    record(f, cx, r.x + 6, r.y + 6, 64);
    let tx = r.x + 80;
    kit::text(f, tx, r.y + 32, cx.fonts.ui, TEXT, TITLE);
    kit::text(f, tx, r.y + 56, cx.fonts.label, DIM, b"NEW ORDER  1:42");
    meters(f, cx, Rect::new(tx + 124, r.y + 14, 44, 22), 8, false);
    keys(f, cx, Rect::new(r.right() - 190, r.y + 16, 178, 44), 16);
    desk_row(f, cx, 136, 2);
    classic_bars(f, cx);
}

/// A concept: its name, what it shows, how it draws.
type Look = (&'static str, &'static str, fn(&mut Frame, &Ctx));

/// Every music player look, light and dark.
pub fn mocks() -> Vec<Mock> {
    let looks: [Look; 5] = [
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
                    s.set_appearance(look);
                    s.preview_home(Some(draw));
                }),
            });
        }
    }
    all
}
