//! The carousel's new pages for the owner's eye (docs/design/spb-pages.md
//! "The owner's rulings for the carousel", 2026-12-04: Today, Games,
//! Applications, Music, Videos, Pictures, Agenda, System). Drawn on the
//! X51v's own wallpaper by the image's 2D renderer code with the kit's own
//! pieces (the app frame's band, grouped glass cards, gel keys, chips, the
//! blue glow), so each is what the X51v can draw. Photos and covers are
//! stand-in tinted glass here (no pictures in the repository); on the
//! device they are the card's own, cut to thumbnails once.
//!
//! Iterate, don't imitate (rule 0), the finding per page:
//! - **Applications.** WM5: Start > Programs, a folder window of 32 px
//!   icons; SPB's launcher: a scrolling grid of big icons in categories;
//!   iOS / Android: an alphabetical grid with search. Ours: SPB's big
//!   icons three across with its categories as chips, the D-pad's blue
//!   glow, WM's own folders kept as the categories (Office, Media, Tools,
//!   Games), and the most used first in "All", counted on the device.
//! - **Music.** WM5's Windows Media Player: a skin with tiny controls and
//!   a library tree; SPB's Media page: a cover and three keys; iPod /
//!   Zune: now playing big, the library in four lists. Ours: now playing
//!   as a glass card with stylus-sized keys, the library's four lists as
//!   foot tabs (Zune's), "Recently added" under it.
//! - **Videos.** WMP's file list; today's players: continue watching
//!   first, then thumbnails. Ours: Continue with the spot it stopped at,
//!   thumbnails two across with their length, cut once from the file.
//! - **Pictures.** WM5's Pictures & Videos: 13 small thumbnails a screen;
//!   phones: a date-grouped grid. Ours: four across (106 px, big enough
//!   for the stylus and a finger in Modern), grouped by month, albums and
//!   the card as foot tabs.
//! - **Agenda.** WM5's Today: one line each for appointments and tasks;
//!   SPB's Agenda page: the day's list. Ours: the clock and the next
//!   alarm large, today's events with their calendar's colour, the tasks
//!   due ticked in place, all from Calendar's and Tasks' own stores.
//! - **System.** WM5: Settings > System, five screens deep for a
//!   brightness; SPB: a profiles page. Ours: what a PDA changes daily on
//!   one page: battery and card space as measured, Wi-Fi and Bluetooth
//!   keys, brightness and volume bars, and the Classic / Modern switch.

use rp_app::kit::{self, DIM, FOCUS, KeyState, TEXT, keep};
use rp_app::{Cmd, Ctx, Frame, Rect};

use crate::app_mockups::Mock;
use crate::classic_mockups::icon;

const W: u16 = 480;
const MARGIN: u16 = 16;
const WIDE: u16 = W - 2 * MARGIN;

/// The app frame's band (R469) over the wallpaper darkened for reading.
fn frame(f: &mut Frame, cx: &Ctx, title: &[u8], live: &[u8], tint: rp_app::Argb) {
    // The window's glass as the shell gives an app: smoked in the dark
    // look, frosted pale in the light one (its text is dark).
    f.push(Cmd::Tint {
        r: Rect::new(0, 36, W, 564),
        color: keep(if cx.look.light {
            0xA0E8_ECF0
        } else {
            0x5800_0000
        }),
    });
    kit::large_title(f, cx, kit::BAND_TOP, title, live, tint);
}

/// A stand-in picture: tinted glass with a soft light from the top left,
/// where a photo, a cover or a frame goes on the device.
fn picture(f: &mut Frame, cx: &Ctx, r: Rect, c: u32) {
    let _ = cx;
    f.push(Cmd::Fill { r, color: keep(c) });
    // The light from the top: the same colour 15% toward white, opaque.
    let lift = |sh: u32| {
        let v = (c >> sh) & 0xFF;
        (v + (255 - v) * 3 / 20) << sh
    };
    f.push(Cmd::Fill {
        r: Rect::new(r.x, r.y, r.w, r.h / 3),
        color: keep(0xFF00_0000 | lift(16) | lift(8) | lift(0)),
    });
}

/// A focused or resting gel key with a word, centred.
fn word_key(f: &mut Frame, cx: &Ctx, r: Rect, word: &[u8], on: bool) {
    kit::key(f, cx, r, if on { KeyState::On } else { KeyState::Rest });
    kit::centred(f, r, r.y + r.h / 2 + 7, cx.fonts.ui, TEXT, word);
}

/// A1: Applications, SPB's big icons three across in WM's folders.
fn applications(f: &mut Frame, cx: &Ctx) {
    frame(
        f,
        cx,
        b"Applications",
        b"14 programs, 2 on the card",
        kit::FOCUS,
    );
    let top = kit::CONTENT.y;
    kit::chips(
        f,
        cx,
        Rect::new(MARGIN, top, WIDE, 36),
        &[b"All", b"Office", b"Media", b"Tools", b"Games"],
        0,
        kit::FOCUS,
    );
    let names: [(&str, &[u8]); 9] = [
        ("Calendar", b"Calendar"),
        ("Contacts", b"Contacts"),
        ("Tasks", b"Tasks"),
        ("Notes", b"Notes"),
        ("Weather", b"Weather"),
        ("Calculator", b"Calculator"),
        ("Pictures & Videos", b"Pictures"),
        ("Clock & Alarms", b"Clock"),
        ("Settings", b"Settings"),
    ];
    let cw = WIDE / 3;
    for (k, (ic, name)) in names.iter().enumerate() {
        let (col, row) = (k as u16 % 3, k as u16 / 3);
        let r = Rect::new(MARGIN + col * cw + 4, top + 46 + row * 110, cw - 8, 104);
        kit::key(f, cx, r, if k == 0 { KeyState::On } else { KeyState::Rest });
        icon(f, ic, 64, r.x + (r.w - 64) / 2, r.y + 6);
        kit::centred(f, r, r.y + 94, cx.fonts.ui, TEXT, name);
    }
    kit::more_key(
        f,
        cx,
        Rect::new(MARGIN, kit::CONTENT.bottom() - 40, WIDE, 40),
        0,
        2,
    );
}

/// M1: Music, now playing as a glass card, the library as foot tabs.
fn music(f: &mut Frame, cx: &Ctx) {
    frame(
        f,
        cx,
        b"Music",
        b"Playing: Blue Monday, 2:41 of 7:29",
        kit::tint::CONTACTS,
    );
    let top = kit::CONTENT.y;
    let card = Rect::new(MARGIN, top, WIDE, 212);
    kit::panel(f, cx, card);
    picture(
        f,
        cx,
        Rect::new(card.x + 16, card.y + 16, 128, 128),
        0xFF2E_6A8C,
    );
    icon(f, "Media", 48, card.x + 56, card.y + 56);
    f.text(
        card.x + 160,
        card.y + 44,
        cx.fonts.title,
        TEXT,
        b"Blue Monday",
    );
    kit::text(f, card.x + 160, card.y + 72, cx.fonts.ui, DIM, b"New Order");
    kit::text(
        f,
        card.x + 160,
        card.y + 96,
        cx.fonts.ui,
        DIM,
        b"Substance, 1987",
    );
    kit::progress_bar(
        f,
        Rect::new(card.x + 160, card.y + 116, card.w - 176, 8),
        161,
        449,
        kit::tint::CONTACTS,
    );
    kit::text(f, card.x + 160, card.y + 142, cx.fonts.label, DIM, b"2:41");
    kit::right(
        f,
        card.right() - 16,
        card.y + 142,
        cx.fonts.label,
        DIM,
        b"7:29",
    );
    let kw = (card.w - 32 - 16) / 3;
    for (k, w) in [&b"Back"[..], b"Pause", b"Next"].iter().enumerate() {
        word_key(
            f,
            cx,
            Rect::new(card.x + 16 + k as u16 * (kw + 8), card.y + 156, kw, 44),
            w,
            k == 1,
        );
    }
    kit::section(f, cx, top + 220, b"RECENTLY ADDED", DIM);
    let g = kit::group(f, cx, MARGIN, top + 244, WIDE, 3, 64);
    let rows: [(&[u8], &[u8], u32); 3] = [
        (b"Violator", b"Depeche Mode, 9 songs", 0xFF6E_2A2A),
        (b"Disintegration", b"The Cure, 12 songs", 0xFF3A_3A5E),
        (
            b"Power, Corruption & Lies",
            b"New Order, 8 songs",
            0xFF5A_6A2E,
        ),
    ];
    for (k, (a, b, c)) in rows.iter().enumerate() {
        let y = g.y + k as u16 * (g.h / 3);
        picture(f, cx, Rect::new(g.x + 10, y + 8, 44, 44), *c);
        kit::fitted(f, g.x + 64, y + 26, cx.fonts.ui, TEXT, a, g.w - 80);
        kit::text(f, g.x + 64, y + 48, cx.fonts.label, DIM, b);
    }
    kit::foot_tabs(
        f,
        cx,
        &[b"Now", b"Artists", b"Albums", b"Songs"],
        0,
        kit::tint::CONTACTS,
    );
}

/// V1: Videos, continue first, then thumbnails two across.
fn videos(f: &mut Frame, cx: &Ctx) {
    frame(
        f,
        cx,
        b"Videos",
        b"6 on the card, 1 part watched",
        kit::tint::CALENDAR,
    );
    let top = kit::CONTENT.y;
    let card = Rect::new(MARGIN, top, WIDE, 150);
    kit::panel(f, cx, card);
    kit::text(
        f,
        card.x + 16,
        card.y + 24,
        cx.fonts.label,
        DIM,
        b"CONTINUE",
    );
    picture(
        f,
        cx,
        Rect::new(card.x + 16, card.y + 36, 176, 99),
        0xFF4A_3A6E,
    );
    f.text(
        card.x + 208,
        card.y + 66,
        cx.fonts.title,
        TEXT,
        b"Trip to the coast",
    );
    kit::text(
        f,
        card.x + 208,
        card.y + 92,
        cx.fonts.ui,
        DIM,
        b"12:05 of 23:40",
    );
    kit::progress_bar(
        f,
        Rect::new(card.x + 208, card.y + 104, card.w - 224, 8),
        725,
        1420,
        kit::tint::CALENDAR,
    );
    word_key(
        f,
        cx,
        Rect::new(card.right() - 116, card.y + 118, 100, 24),
        b"Play",
        true,
    );
    let cw = (WIDE - 8) / 2;
    let clips: [(&[u8], &[u8], u32); 4] = [
        (b"Birthday", b"4:12", 0xFF6E_4A2A),
        (b"Snow day", b"1:58", 0xFF2A_5A6E),
        (b"Concert", b"9:31", 0xFF5E_2A4A),
        (b"Garden", b"0:47", 0xFF3A_6E3A),
    ];
    for (k, (name, len, c)) in clips.iter().enumerate() {
        let (col, row) = (k as u16 % 2, k as u16 / 2);
        let r = Rect::new(MARGIN + col * (cw + 8), top + 166 + row * 132, cw, 124);
        kit::panel(f, cx, r);
        picture(f, cx, Rect::new(r.x + 8, r.y + 8, r.w - 16, 84), *c);
        kit::right(f, r.right() - 14, r.y + 86, cx.fonts.label, TEXT, len);
        kit::text(f, r.x + 10, r.y + 114, cx.fonts.ui, TEXT, name);
    }
    kit::foot_tabs(
        f,
        cx,
        &[b"Recent", b"All", b"Folders"],
        0,
        kit::tint::CALENDAR,
    );
}

/// P1: Pictures, four across, grouped by month.
fn pictures(f: &mut Frame, cx: &Ctx) {
    frame(
        f,
        cx,
        b"Pictures",
        b"212 on the card, 9 this month",
        kit::tint::NOTES,
    );
    let top = kit::CONTENT.y;
    let side = (WIDE - 24) / 4;
    let shades = [
        0xFF2E_5A7A,
        0xFF7A_5A2E,
        0xFF3A_6E4A,
        0xFF6E_2E4A,
        0xFF4A_4A7A,
        0xFF7A_6E3A,
    ];
    let mut y = top;
    for (month, n) in [(&b"DECEMBER 2026"[..], 4u16), (b"NOVEMBER 2026", 8)] {
        kit::section(f, cx, y, month, DIM);
        y += 24;
        for k in 0..n {
            let (col, row) = (k % 4, k / 4);
            let r = Rect::new(MARGIN + col * (side + 8), y + row * (side + 8), side, side);
            picture(f, cx, r, shades[usize::from((k + n) % 6)]);
            if month.starts_with(b"DEC") && k == 0 {
                // The D-pad's focus: the blue glow round the picture.
                f.push(Cmd::Fill {
                    r: Rect::new(r.x - 3, r.y - 3, r.w + 6, 3),
                    color: FOCUS,
                });
                f.push(Cmd::Fill {
                    r: Rect::new(r.x - 3, r.bottom(), r.w + 6, 3),
                    color: FOCUS,
                });
                f.push(Cmd::Fill {
                    r: Rect::new(r.x - 3, r.y, 3, r.h),
                    color: FOCUS,
                });
                f.push(Cmd::Fill {
                    r: Rect::new(r.right(), r.y, 3, r.h),
                    color: FOCUS,
                });
            }
        }
        y += n.div_ceil(4) * (side + 8) + 4;
    }
    kit::foot_tabs(f, cx, &[b"All", b"Albums", b"Card"], 0, kit::tint::NOTES);
}

/// G1: Agenda, the clock large, today's events, the tasks due.
fn agenda(f: &mut Frame, cx: &Ctx) {
    frame(
        f,
        cx,
        b"Agenda",
        b"Thursday, December 4: 3 events, 2 tasks due",
        kit::tint::CALENDAR,
    );
    let top = kit::CONTENT.y;
    let clock = Rect::new(MARGIN, top, WIDE, 84);
    kit::panel(f, cx, clock);
    // The number font has digits only: the colon two dots, AM in the
    // title font.
    let (x0, y) = (clock.x + 16, clock.y + 58);
    f.text(x0, y, cx.fonts.num, TEXT, b"9");
    let x1 = x0 + cx.fonts.num.width(b"9") + 4;
    for dy in [26u16, 10] {
        f.push(Cmd::Fill {
            r: Rect::new(x1, y - dy, 5, 5),
            color: TEXT,
        });
    }
    f.text(x1 + 11, y, cx.fonts.num, TEXT, b"41");
    let x2 = x1 + 11 + cx.fonts.num.width(b"41") + 8;
    f.text(x2, y, cx.fonts.title, TEXT, b"AM");
    kit::right(
        f,
        clock.right() - 16,
        clock.y + 34,
        cx.fonts.ui,
        DIM,
        b"Alarm 6:30 AM",
    );
    kit::right(
        f,
        clock.right() - 16,
        clock.y + 60,
        cx.fonts.ui,
        DIM,
        b"Sunset 4:52 PM",
    );
    kit::section(f, cx, top + 92, b"TODAY", DIM);
    let g = kit::group(f, cx, MARGIN, top + 114, WIDE, 3, 96);
    let events: [(&[u8], &[u8], u32); 3] = [
        (b"10:30 AM", b"Dentist", 0xFFD9_907E),
        (b"1:00 PM", b"Lunch with Sam", 0xFF74_B1A7),
        (b"6:15 PM", b"Soccer practice", 0xFF74_9DD3),
    ];
    for (k, (t, what, c)) in events.iter().enumerate() {
        let y = g.y + k as u16 * (g.h / 3);
        kit::colour_bar(f, Rect::new(g.x + 6, y + 10, 4, g.h / 3 - 20), keep(*c));
        kit::text(f, g.x + 18, y + 30, cx.fonts.ui, DIM, t);
        kit::fitted(f, g.x + 96, y + 30, cx.fonts.ui, TEXT, what, g.w - 112);
    }
    kit::section(f, cx, g.bottom() + 6, b"TASKS DUE", DIM);
    let t = kit::group(f, cx, MARGIN, g.bottom() + 28, WIDE, 2, 48);
    for (k, (what, done)) in [
        (&b"Renew library books"[..], false),
        (b"Call the garage", true),
    ]
    .iter()
    .enumerate()
    {
        let y = t.y + k as u16 * (t.h / 2);
        let bx = Rect::new(t.x + 12, y + 12, 24, 24);
        kit::round_rect(f, cx, bx, if *done { kit::DONE } else { keep(0x40FF_FFFF) });
        kit::text(
            f,
            t.x + 48,
            y + 31,
            cx.fonts.ui,
            if *done { DIM } else { TEXT },
            what,
        );
    }
}

/// Y1: System, what a PDA changes daily, on one page.
fn system(f: &mut Frame, cx: &Ctx) {
    frame(f, cx, b"System", b"Battery 82%, about 6 h left", kit::FOCUS);
    let top = kit::CONTENT.y;
    let half = (WIDE - 8) / 2;
    kit::stat(
        f,
        cx,
        Rect::new(MARGIN, top, half, 76),
        b"BATTERY",
        b"82%",
        kit::DONE,
    );
    kit::stat(
        f,
        cx,
        Rect::new(MARGIN + half + 8, top, half, 76),
        b"CARD FREE, GB",
        b"1.2",
        kit::tint::NOTES,
    );
    word_key(
        f,
        cx,
        Rect::new(MARGIN, top + 88, half, 52),
        b"Wi-Fi: Home",
        true,
    );
    word_key(
        f,
        cx,
        Rect::new(MARGIN + half + 8, top + 88, half, 52),
        b"Bluetooth: Off",
        false,
    );
    let bars = Rect::new(MARGIN, top + 152, WIDE, 120);
    kit::panel(f, cx, bars);
    for (k, (label, v)) in [(&b"BRIGHTNESS"[..], 70u16), (b"VOLUME", 40)]
        .iter()
        .enumerate()
    {
        let y = bars.y + 14 + k as u16 * 54;
        kit::text(f, bars.x + 16, y + 12, cx.fonts.label, DIM, label);
        kit::progress_bar(
            f,
            Rect::new(bars.x + 16, y + 24, bars.w - 32, 14),
            *v,
            100,
            kit::FOCUS,
        );
    }
    kit::section(f, cx, top + 282, b"DESKTOP", DIM);
    kit::chips(
        f,
        cx,
        Rect::new(MARGIN, top + 306, WIDE, 40),
        &[b"Modern", b"Classic"],
        0,
        kit::FOCUS,
    );
    word_key(
        f,
        cx,
        Rect::new(MARGIN, top + 358, WIDE, 44),
        b"All settings",
        false,
    );
}

/// A page: its name, what it shows, how it draws.
type Look = (&'static str, &'static str, fn(&mut Frame, &Ctx));

/// Every new ring page, light and dark.
pub fn mocks() -> Vec<Mock> {
    let looks: [Look; 6] = [
        (
            "ring-a1-applications",
            "Ring page 3, Applications: SPB's big icons three across, WM's folders as chips",
            applications,
        ),
        (
            "ring-m1-music",
            "Ring page 4, Music: now playing as a glass card, the library as foot tabs",
            music,
        ),
        (
            "ring-v1-videos",
            "Ring page 5, Videos: continue first, thumbnails two across",
            videos,
        ),
        (
            "ring-p1-pictures",
            "Ring page 6, Pictures: four across, grouped by month",
            pictures,
        ),
        (
            "ring-g1-agenda",
            "Ring page 7, Agenda: the clock large, today's events, the tasks due",
            agenda,
        ),
        (
            "ring-y1-system",
            "Ring page 8, System: battery, card, Wi-Fi, Bluetooth, brightness, volume, the desktop",
            system,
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
