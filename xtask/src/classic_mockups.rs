//! R180: the Classic desktop and the Modern / Classic switch, concept
//! screens for the votes (docs/design/classic-desktop.md). Each is drawn
//! on the X51v's own wallpaper by the image's 2D renderer code (the
//! shell's previews' home hook, host builds only) with the kit's pieces
//! (glass panels, gel keys, the blue glow) and the stand-in icon set
//! rendered once on the PC (`docs/design/mockups/classic/icon-atlas.png`,
//! made by `tools/mockups/classic_icon_atlas.py`), as the shipped set will
//! be: so each is what the X51v can draw, nothing a mock-up tool invents.
//!
//! Iterate, don't imitate (rule 0), the finding per part:
//! - **Windows Mobile 5's Today:** no desktop icons; plug-in rows (date,
//!   owner, messages, tasks, appointments); the Start menu a list from the
//!   top left with a strip of six recent programs over it; one tap opens.
//! - **Windows XP:** free icons on the wallpaper, double-click, right-click
//!   menu, Arrange Icons By, Auto Arrange, Align to Grid; a two-column
//!   Start menu (programs left, places right), the blue Luna bar.
//! - **Windows Vista / 7:** the same desktop with Sidebar gadgets (7: on
//!   the desktop anywhere); a one-column Start menu with a search box at
//!   its foot; the black Aero glass bar.
//! - **SPB Mobile Shell / Android launchers:** a grid that snaps, long
//!   press for an item's menu, folders, resizable widgets, badges.
//!
//! Ours (the page says why each beats its source): WM's one tap with XP's
//! free, editable desktop; Android's badges and snap; Vista's search but
//! typed into any Start menu; the whole desktop a still picture made once
//! (P3, P4), so Classic draws no frame at rest and costs no CPU, where the
//! living sky costs ~12% at 30 a second.

use std::sync::OnceLock;

use rp_app::kit::{self, DIM, KeyState, TEXT, keep};
use rp_app::{Argb, Cmd, Ctx, Event, Frame, Program, Rect, Reply};
use rp_draw::Image;

use crate::app_mockups::Mock;

/// The atlas's columns (tools/mockups/classic_icon_atlas.py's NAMES, in
/// its order).
const NAMES: [&str; 27] = [
    "Calendar",
    "Tasks",
    "Notes",
    "Inbox",
    "Contacts",
    "Weather",
    "Browser",
    "Media",
    "Games",
    "Settings",
    "My Device",
    "Trash can",
    "Folder",
    "Documents folder",
    "Calculator",
    "File Explorer",
    "Programs",
    "Today",
    "Start: orb",
    "Clock & Alarms",
    "Pictures & Videos",
    "LegacySync",
    "Help",
    "Search",
    "Themes & desktop",
    "Record",
    "Reader",
];
/// The atlas's rows: the sizes, stacked.
const SIZES: [u16; 4] = [64, 48, 32, 24];

/// Every icon at every size, cut from the atlas once.
fn icons() -> &'static Vec<[&'static Image; 4]> {
    static ICONS: OnceLock<Vec<[&'static Image; 4]>> = OnceLock::new();
    ICONS.get_or_init(|| {
        let png = std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../docs/design/mockups/classic/icon-atlas.png"),
        )
        .expect("the Classic icon atlas (tools/mockups/classic_icon_atlas.py)");
        let (w, h): (usize, usize) = (
            NAMES.len() * 64,
            SIZES.iter().map(|&s| usize::from(s)).sum(),
        );
        let mut out = vec![0u32; w * h];
        let mut data = vec![0u8; png.len()];
        let mut raw = vec![0u8; h * (1 + w * 4)];
        assert_eq!(
            rp_weather::png::decode(&png, &mut out, &mut data, &mut raw),
            Ok((w as u32, h as u32)),
            "the atlas's size"
        );
        (0..NAMES.len())
            .map(|i| {
                let mut y0 = 0;
                SIZES.map(|s| {
                    let s = usize::from(s);
                    let mut px = Vec::with_capacity(s * s);
                    for y in 0..s {
                        let row = (y0 + y) * w + i * 64;
                        px.extend_from_slice(&out[row..row + s]);
                    }
                    y0 += s;
                    let img: &'static Image = Box::leak(Box::new(Image {
                        w: s as u16,
                        h: s as u16,
                        px: Box::leak(px.into_boxed_slice()),
                    }));
                    img
                })
            })
            .collect()
    })
}

/// Icon `name` at `size` (one of [`SIZES`]) with its top left at x, y.
/// Icon `name` at `size`, as a picture.
#[cfg(test)]
pub(crate) fn icon_image(name: &str, size: u16) -> &'static Image {
    let i = NAMES.iter().position(|n| *n == name).expect(name);
    icons()[i][SIZES.iter().position(|&s| s == size).expect("a size")]
}

pub(crate) fn icon(f: &mut Frame, name: &str, size: u16, x: u16, y: u16) {
    let i = NAMES.iter().position(|n| *n == name).expect(name);
    let k = SIZES.iter().position(|&s| s == size).expect("a size");
    f.push(Cmd::Image {
        x,
        y,
        img: icons()[i][k],
    });
}

const W: u16 = 480;
const SHADOW: Argb = keep(0xB000_0000);
/// White kept white in either look (words on the wallpaper and the bars).
const WHITE: Argb = keep(0xFFFF_FFFF);

/// Words with a soft shadow (a desktop label on any wallpaper).
fn shadowed(f: &mut Frame, cx: &Ctx, r: Rect, y: u16, s: &[u8]) {
    let w = cx.fonts.ui.width(s);
    let x = r.x + r.w.saturating_sub(w) / 2;
    // A soft dark pill under the words, then their shadow (XP's drop
    // shadow alone fails on a bright photo: the sunset's labels were
    // unreadable without it).
    f.push(Cmd::Fill {
        r: Rect::new(x.saturating_sub(5), y - 16, w + 10, 22),
        color: keep(0x5800_0000),
    });
    f.text(x + 1, y + 1, cx.fonts.ui, SHADOW, s);
    f.text(x, y, cx.fonts.ui, WHITE, s);
}

/// A vertical gloss: `stops` colours from top to bottom, one picture
/// made once (as the shipped bar's art is made on the PC: one command a
/// bar, never a fill a row).
fn vgloss(f: &mut Frame, r: Rect, stops: &[(u16, Argb)]) {
    use std::collections::HashMap;
    use std::sync::Mutex;
    /// Each bar's picture by width, height and colours.
    type Made = Mutex<HashMap<(u16, u16, usize), &'static Image>>;
    static MADE: OnceLock<Made> = OnceLock::new();
    let key = (r.w, r.h, stops.as_ptr() as usize);
    let img = *MADE
        .get_or_init(Default::default)
        .lock()
        .unwrap()
        .entry(key)
        .or_insert_with(|| {
            let mut px = Vec::with_capacity(usize::from(r.w) * usize::from(r.h));
            for y in 0..r.h {
                let t = y * 100 / r.h.max(1);
                let mut c = stops[0].1;
                for w in stops.windows(2) {
                    if t >= w[0].0 && t <= w[1].0 {
                        let k = u32::from(t - w[0].0) * 255 / u32::from((w[1].0 - w[0].0).max(1));
                        c = lerp(w[0].1, w[1].1, k);
                    }
                }
                px.extend(std::iter::repeat_n(c, usize::from(r.w)));
            }
            Box::leak(Box::new(Image {
                w: r.w,
                h: r.h,
                px: Box::leak(px.into_boxed_slice()),
            }))
        });
    f.push(Cmd::Image {
        x: r.x,
        y: r.y,
        img,
    });
}

fn lerp(a: Argb, b: Argb, k: u32) -> Argb {
    let ch = |s: u32| {
        let (x, y) = ((a >> s) & 0xFF, (b >> s) & 0xFF);
        ((x * (255 - k) + y * k) / 255) << s
    };
    ch(24) | ch(16) | ch(8) | ch(0)
}

/// How the Classic desktop's bars look (question C3).
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Bars {
    /// B1: blue glass, XP's Luna and WM5's own blue bar (our art).
    Blue,
    /// B2: Vista's black glass with the blue glow.
    Black,
    /// B3: the bars Modern has (the shell's own), only the home differs.
    Shared,
}

const BLUE: [(u16, Argb); 4] = [
    (0, 0xFF6C_A6EE),
    (45, 0xFF2D_6FD2),
    (50, 0xFF1C_57BC),
    (100, 0xFF2A_63C6),
];
const BLACK: [(u16, Argb); 4] = [
    (0, 0xFF4A_5260),
    (48, 0xFF23_2A34),
    (52, 0xFF0E_1218),
    (100, 0xFF18_2028),
];

/// The title bar and softkeys in a look (B3 leaves the shell's).
pub(crate) fn bars(f: &mut Frame, cx: &Ctx, b: Bars, start_on: bool) {
    let stops: &[(u16, Argb)] = match b {
        Bars::Shared => return,
        Bars::Blue => &BLUE,
        Bars::Black => &BLACK,
    };
    let (top, foot) = (Rect::new(0, 0, W, 36), Rect::new(0, 600, W, 40));
    vgloss(f, top, stops);
    vgloss(f, foot, stops);
    // The glass's edge: a light line under the top bar, over the foot.
    f.push(Cmd::Fill {
        r: Rect::new(0, 35, W, 1),
        color: keep(0x60FF_FFFF),
    });
    f.push(Cmd::Fill {
        r: Rect::new(0, 600, W, 1),
        color: keep(0x60FF_FFFF),
    });
    // Start: the mark and its word; the blue glow while its menu is up.
    let start = Rect::new(2, 2, 104, 32);
    if start_on {
        kit::key(f, cx, start, KeyState::On);
    }
    icon(f, "Start: orb", 24, 10, 6);
    f.text(42, 25, cx.fonts.ui, WHITE, b"Start");
    // Status: the clock and the battery (not read yet: an outline).
    let ui = cx.fonts.ui;
    let w = ui.width(b"12:00 PM");
    f.text(W - 10 - w, 25, ui, WHITE, b"12:00 PM");
    let bx = W - 10 - w - 44;
    f.push(Cmd::Outline {
        r: Rect::new(bx, 12, 28, 13),
        color: keep(0xFFE8_F0FF),
    });
    f.push(Cmd::Fill {
        r: Rect::new(bx + 2, 14, 18, 9),
        color: keep(0xFFE8_F0FF),
    });
    f.push(Cmd::Fill {
        r: Rect::new(bx + 28, 16, 3, 5),
        color: keep(0xFFE8_F0FF),
    });
    // The softkeys (the home's decided pair) and their divider.
    kit::centred(f, Rect::new(0, 600, 240, 40), 627, ui, WHITE, b"Calendar");
    kit::centred(
        f,
        Rect::new(240, 600, 240, 40),
        627,
        ui,
        WHITE,
        b"Edit Today",
    );
    f.push(Cmd::Fill {
        r: Rect::new(239, 608, 1, 24),
        color: keep(0x80FF_FFFF),
    });
}

/// The still weather widget, large (W1): place and date, the temperature,
/// the sky in words, high and low, the next five days; no living sky.
fn widget_large(f: &mut Frame, cx: &Ctx, r: Rect) {
    kit::panel(f, cx, r);
    let deg = rp_weather::DEG;
    kit::text(
        f,
        r.x + 16,
        r.y + 26,
        cx.fonts.label,
        DIM,
        b"SEATTLE  MON 1 JAN",
    );
    f.text(r.x + 14, r.y + 96, cx.fonts.big, TEXT, b"68;");
    kit::text(f, r.x + 18, r.y + 124, cx.fonts.ui, TEXT, b"Partly cloudy");
    kit::text(
        f,
        r.x + 18,
        r.y + 148,
        cx.fonts.ui,
        DIM,
        &[b"High 75", &[deg][..], b"  Low 52", &[deg][..]].concat(),
    );
    icon(f, "Weather", 64, r.right() - 92, r.y + 26);
    let days: [(&[u8], &[u8]); 5] = [
        (b"TUE", b"73/52"),
        (b"WED", b"63/48"),
        (b"THU", b"61/48"),
        (b"FRI", b"59/46"),
        (b"SAT", b"70/50"),
    ];
    let step = (r.w - 24) / 5;
    for (k, (d, t)) in days.iter().enumerate() {
        let c = Rect::new(r.x + 12 + k as u16 * step, r.y + r.h - 40, step, 36);
        kit::centred(f, c, c.y + 14, cx.fonts.label, DIM, d);
        kit::centred(f, c, c.y + 34, cx.fonts.ui, TEXT, t);
    }
    // A line between now and the days.
    f.push(Cmd::Fill {
        r: Rect::new(r.x + 14, r.y + r.h - 46, r.w - 28, 1),
        color: 0x40FF_FFFF,
    });
}

/// The small widget (W2): one glass line.
fn widget_small(f: &mut Frame, cx: &Ctx, r: Rect) {
    kit::panel(f, cx, r);
    icon(f, "Weather", 48, r.x + 8, r.y + (r.h - 48) / 2);
    f.text(r.x + 64, r.y + 34, cx.fonts.title, TEXT, b"68");
    let dx = cx.fonts.title.width(b"68");
    kit::text(
        f,
        r.x + 64 + dx,
        r.y + 22,
        cx.fonts.ui,
        TEXT,
        &[rp_weather::DEG],
    );
    kit::text(f, r.x + 130, r.y + 25, cx.fonts.ui, TEXT, b"Partly cloudy");
    kit::text(
        f,
        r.x + 130,
        r.y + 47,
        cx.fonts.label,
        DIM,
        b"SEATTLE  H 75  L 52",
    );
}

/// One desktop icon: picture, label, an optional badge; `on` the blue
/// glow of the stylus's or the D-pad's choice.
fn desk_icon(f: &mut Frame, cx: &Ctx, cell: Rect, name: &str, label: &[u8], on: bool, badge: u8) {
    if on {
        kit::key(
            f,
            cx,
            Rect::new(cell.x + 6, cell.y, cell.w - 12, cell.h - 2),
            KeyState::On,
        );
    }
    let x = cell.x + (cell.w - 48) / 2;
    icon(f, name, 48, x, cell.y + 6);
    if badge > 0 {
        let b = Rect::new(x + 34, cell.y + 2, 22, 22);
        kit::round_rect(f, cx, b, 0xFFD8_3A2A);
        kit::centred(f, b, b.y + 17, cx.fonts.label, WHITE, &[b'0' + badge]);
    }
    shadowed(f, cx, cell, cell.y + 78, label);
}

/// The default desktop's icons, in cells of 4 columns.
const DESK: [(&str, &[u8], u8); 12] = [
    ("Calendar", b"Calendar", 0),
    ("Tasks", b"Tasks", 0),
    ("Notes", b"Notes", 0),
    ("Inbox", b"Inbox", 3),
    ("Contacts", b"Contacts", 0),
    ("Browser", b"Browser", 0),
    ("Media", b"Media", 0),
    ("Games", b"Games", 0),
    ("Documents folder", b"Files", 0),
    ("Calculator", b"Calculator", 0),
    ("Settings", b"Settings", 0),
    ("My Device", b"My Device", 0),
];
const CELL_W: u16 = 120;
const CELL_H: u16 = 94;

fn cell(col: u16, row: u16, top: u16, cols: u16) -> Rect {
    let w = W / cols;
    Rect::new(col * w, top + row * CELL_H, w, CELL_H)
}

/// The desktop's icons from `top`, `cols` wide; `on` the one chosen,
/// `skip` one left out (lifted).
fn desktop_icons(f: &mut Frame, cx: &Ctx, top: u16, cols: u16, on: Option<usize>, skip: &[usize]) {
    for (k, (name, label, badge)) in DESK.iter().enumerate() {
        if skip.contains(&k) {
            continue;
        }
        let c = cell(k as u16 % cols, k as u16 / cols, top, cols);
        desk_icon(f, cx, c, name, label, on == Some(k), *badge);
    }
}

/// The Classic desktop whole: the widget, the icons, the bars.
fn desktop(f: &mut Frame, cx: &Ctx, b: Bars) {
    widget_large(f, cx, Rect::new(12, 46, 456, 200));
    desktop_icons(f, cx, 258, 4, None, &[]);
    bars(f, cx, b, false);
}

fn desk_blue(f: &mut Frame, cx: &Ctx) {
    desktop(f, cx, Bars::Blue);
}
fn desk_black(f: &mut Frame, cx: &Ctx) {
    desktop(f, cx, Bars::Black);
}
fn desk_shared(f: &mut Frame, cx: &Ctx) {
    desktop(f, cx, Bars::Shared);
}

/// A dimmed screen under a menu.
fn dim(f: &mut Frame, r: Rect) {
    f.push(Cmd::Fill {
        r,
        color: 0x6000_0000,
    });
}

/// A menu row: a 24 px icon (or none), its word, `on` the blue glow; a
/// `more` arrow for a row that opens another.
fn row(f: &mut Frame, cx: &Ctx, r: Rect, name: Option<&str>, word: &[u8], on: bool, more: bool) {
    if on {
        kit::key(f, cx, r, KeyState::On);
    }
    let mut x = r.x + 10;
    if let Some(n) = name {
        icon(f, n, 24, x, r.y + (r.h - 24) / 2);
        x += 34;
    }
    kit::text(f, x, r.y + r.h / 2 + 7, cx.fonts.ui, TEXT, word);
    if more {
        kit::right(f, r.right() - 12, r.y + r.h / 2 + 7, cx.fonts.ui, DIM, b">");
    }
}

fn divider(f: &mut Frame, x: u16, y: u16, w: u16) {
    f.push(Cmd::Fill {
        r: Rect::new(x, y, w, 1),
        color: 0x40FF_FFFF,
    });
}

/// A typed-to-find line (what WM5's and XP's Start menus lacked).
fn find_line(f: &mut Frame, cx: &Ctx, r: Rect, hint: &[u8]) {
    kit::key(f, cx, r, KeyState::Rest);
    icon(f, "Search", 24, r.x + 8, r.y + (r.h - 24) / 2);
    kit::text(f, r.x + 40, r.y + r.h / 2 + 7, cx.fonts.ui, DIM, hint);
}

/// S1: Windows Mobile 5's Start menu, our take: the recent programs'
/// strip on top, the list with icons, Programs, Settings, Help; a find
/// line at its head.
fn start_wm5(f: &mut Frame, cx: &Ctx) {
    desktop(f, cx, Bars::Blue);
    dim(f, Rect::new(0, 36, W, 564));
    bars(f, cx, Bars::Blue, true);
    let p = Rect::new(4, 38, 300, 556);
    kit::panel(f, cx, p);
    find_line(
        f,
        cx,
        Rect::new(p.x + 8, p.y + 8, p.w - 16, 40),
        b"Type to find",
    );
    // The recent six, as WM5's strip.
    for (k, n) in [
        "Calendar",
        "Inbox",
        "Notes",
        "Weather",
        "Browser",
        "Calculator",
    ]
    .iter()
    .enumerate()
    {
        icon(f, n, 32, p.x + 14 + k as u16 * 47, p.y + 58);
    }
    divider(f, p.x + 8, p.y + 98, p.w - 16);
    let rows: [(&str, &[u8], bool); 7] = [
        ("Today", b"Today", false),
        ("Calendar", b"Calendar", false),
        ("Contacts", b"Contacts", false),
        ("Inbox", b"Inbox", false),
        ("Tasks", b"Tasks", false),
        ("Notes", b"Notes", false),
        ("Weather", b"Weather", false),
    ];
    let mut y = p.y + 104;
    for (k, (n, w, _)) in rows.iter().enumerate() {
        row(
            f,
            cx,
            Rect::new(p.x + 8, y, p.w - 16, 44),
            Some(n),
            w,
            k == 1,
            false,
        );
        y += 44;
    }
    divider(f, p.x + 8, y + 3, p.w - 16);
    y += 8;
    for (n, w, more) in [
        ("Programs", &b"Programs"[..], true),
        ("Settings", b"Settings", true),
        ("Help", b"Help", false),
    ] {
        row(
            f,
            cx,
            Rect::new(p.x + 8, y, p.w - 16, 44),
            Some(n),
            w,
            false,
            more,
        );
        y += 44;
    }
}

/// S2: XP's two columns: programs left (pinned, then most used, All
/// programs), places right on blue glass, Lock and Turn off at its foot.
fn start_xp(f: &mut Frame, cx: &Ctx) {
    desktop(f, cx, Bars::Blue);
    dim(f, Rect::new(0, 36, W, 564));
    bars(f, cx, Bars::Blue, true);
    let p = Rect::new(4, 38, 472, 556);
    kit::panel(f, cx, p);
    // Its head: the owner's name (Owner info).
    vgloss(f, Rect::new(p.x + 6, p.y + 6, p.w - 12, 50), &BLUE);
    icon(f, "Contacts", 32, p.x + 16, p.y + 15);
    kit::text(f, p.x + 58, p.y + 39, cx.fonts.ui, WHITE, b"Ada's Axim");
    let left = Rect::new(p.x + 8, p.y + 64, 262, 0);
    let rows: [(&str, &[u8]); 8] = [
        ("Browser", b"Browser"),
        ("Inbox", b"Inbox"),
        ("Calendar", b"Calendar"),
        ("Notes", b"Notes"),
        ("Weather", b"Weather"),
        ("Tasks", b"Tasks"),
        ("Calculator", b"Calculator"),
        ("Media", b"Media"),
    ];
    let mut y = left.y;
    for (k, (n, w)) in rows.iter().enumerate() {
        let r = Rect::new(left.x, y, left.w, 46);
        if k == 2 {
            kit::key(f, cx, r, KeyState::On);
        }
        icon(f, n, 32, r.x + 8, r.y + 7);
        kit::text(f, r.x + 50, r.y + 30, cx.fonts.ui, TEXT, w);
        y += 46;
        if k == 1 {
            divider(f, left.x, y + 2, left.w);
            y += 6;
        }
    }
    divider(f, left.x, y + 2, left.w);
    let all = Rect::new(left.x, y + 8, left.w, 42);
    kit::key(f, cx, all, KeyState::Rest);
    kit::text(
        f,
        all.x + 14,
        all.y + 28,
        cx.fonts.ui,
        TEXT,
        b"All programs  >",
    );
    // The places.
    let right = Rect::new(p.x + 276, p.y + 62, p.w - 284, 0);
    kit::panel(f, cx, Rect::new(right.x, right.y, right.w, 428));
    let places: [(&str, &[u8]); 8] = [
        ("Documents folder", b"Documents"),
        ("Pictures & Videos", b"Pictures"),
        ("My Device", b"My Device"),
        ("Contacts", b"Contacts"),
        ("Settings", b"Settings"),
        ("Search", b"Search"),
        ("Help", b"Help"),
        ("Clock & Alarms", b"Clock"),
    ];
    for (k, (n, w)) in places.iter().enumerate() {
        let r = Rect::new(right.x, right.y + 6 + k as u16 * 52, right.w, 50);
        icon(f, n, 24, r.x + 8, r.y + 13);
        kit::text(f, r.x + 40, r.y + 32, cx.fonts.ui, TEXT, w);
    }
    // Its foot.
    let foot = Rect::new(p.x + 6, p.bottom() - 54, p.w - 12, 48);
    vgloss(f, foot, &BLUE);
    for (k, w) in [&b"Lock"[..], b"Turn off"].iter().enumerate() {
        let r = Rect::new(foot.right() - 230 + k as u16 * 114, foot.y + 6, 108, 36);
        kit::key(f, cx, r, KeyState::Rest);
        kit::centred(f, r, r.y + 25, cx.fonts.ui, TEXT, w);
    }
}

/// S3: Vista's one column: the find line at its foot (type at once), the
/// places as a row of icons over the list.
fn start_vista(f: &mut Frame, cx: &Ctx) {
    desktop(f, cx, Bars::Black);
    dim(f, Rect::new(0, 36, W, 564));
    bars(f, cx, Bars::Black, true);
    let p = Rect::new(4, 38, 340, 556);
    kit::panel(f, cx, p);
    for (k, n) in [
        "Documents folder",
        "Pictures & Videos",
        "My Device",
        "Settings",
        "Help",
    ]
    .iter()
    .enumerate()
    {
        let r = Rect::new(p.x + 10 + k as u16 * 64, p.y + 8, 60, 52);
        kit::key(f, cx, r, KeyState::Rest);
        icon(f, n, 32, r.x + 14, r.y + 10);
    }
    let rows: [(&str, &[u8], &[u8]); 7] = [
        ("Calendar", b"Calendar", b"Lunch with Sam, 12:30"),
        ("Inbox", b"Inbox", b"3 new"),
        ("Notes", b"Notes", b""),
        ("Weather", b"Weather", b"68\x7F, partly cloudy"),
        ("Tasks", b"Tasks", b"2 due today"),
        ("Browser", b"Browser", b""),
        ("Calculator", b"Calculator", b""),
    ];
    let mut y = p.y + 70;
    for (k, (n, w, note)) in rows.iter().enumerate() {
        let r = Rect::new(p.x + 8, y, p.w - 16, 54);
        if k == 0 {
            kit::key(f, cx, r, KeyState::On);
        }
        icon(f, n, 32, r.x + 8, r.y + 11);
        if note.is_empty() {
            kit::text(f, r.x + 50, r.y + 34, cx.fonts.ui, TEXT, w);
        } else {
            kit::text(f, r.x + 50, r.y + 25, cx.fonts.ui, TEXT, w);
            kit::text(f, r.x + 50, r.y + 45, cx.fonts.label, DIM, note);
        }
        y += 54;
    }
    divider(f, p.x + 8, y + 2, p.w - 16);
    let all = Rect::new(p.x + 8, y + 6, p.w - 16, 40);
    kit::text(
        f,
        all.x + 12,
        all.y + 27,
        cx.fonts.ui,
        TEXT,
        b"All programs  >",
    );
    find_line(
        f,
        cx,
        Rect::new(p.x + 8, p.bottom() - 50, p.w - 16, 42),
        b"Start search",
    );
}

/// W2: the small widget, more room for icons.
fn widget_small_desk(f: &mut Frame, cx: &Ctx) {
    widget_small(f, cx, Rect::new(12, 46, 456, 68));
    desktop_icons(f, cx, 128, 4, None, &[]);
    let c = cell(0, 3, 128, 4);
    desk_icon(f, cx, c, "Trash can", b"Trash can", false, 0);
    desk_icon(f, cx, cell(1, 3, 128, 4), "Weather", b"Weather", false, 0);
    bars(f, cx, Bars::Blue, false);
}

/// W3: a gadget column at the right (Vista's Sidebar): the weather, a
/// clock, the next appointment, each its own glass; icons in 3 columns.
fn widget_gadgets(f: &mut Frame, cx: &Ctx) {
    let col = Rect::new(318, 44, 154, 548);
    // Weather.
    let w = Rect::new(col.x, col.y, col.w, 170);
    kit::panel(f, cx, w);
    icon(f, "Weather", 64, w.x + (w.w - 64) / 2, w.y + 6);
    kit::centred(f, w, w.y + 106, cx.fonts.title, TEXT, b"68");
    kit::centred(f, w, w.y + 130, cx.fonts.ui, TEXT, b"Partly cloudy");
    kit::centred(f, w, w.y + 154, cx.fonts.label, DIM, b"SEATTLE");
    // Clock.
    let c = Rect::new(col.x, w.bottom() + 8, col.w, 110);
    kit::panel(f, cx, c);
    icon(f, "Clock & Alarms", 48, c.x + (c.w - 48) / 2, c.y + 8);
    kit::centred(f, c, c.y + 80, cx.fonts.ui, TEXT, b"12:00 PM");
    kit::centred(f, c, c.y + 100, cx.fonts.label, DIM, b"ALARM 6:30 AM");
    // Next appointment.
    let a = Rect::new(col.x, c.bottom() + 8, col.w, 128);
    kit::panel(f, cx, a);
    kit::text(f, a.x + 12, a.y + 24, cx.fonts.label, DIM, b"NEXT");
    kit::text(f, a.x + 12, a.y + 52, cx.fonts.ui, TEXT, b"Lunch with");
    kit::text(f, a.x + 12, a.y + 74, cx.fonts.ui, TEXT, b"Sam");
    kit::text(f, a.x + 12, a.y + 104, cx.fonts.ui, DIM, b"12:30 PM");
    // The icons beside it, 3 columns in 312 px.
    for (k, (name, label, badge)) in DESK.iter().enumerate().take(15) {
        let r = Rect::new(
            (k as u16 % 3) * 104,
            48 + (k as u16 / 3) * CELL_H,
            104,
            CELL_H,
        );
        desk_icon(f, cx, r, name, label, false, *badge);
    }
    bars(f, cx, Bars::Blue, false);
}

/// D2: tap and hold on Notes: its menu.
fn icon_menu(f: &mut Frame, cx: &Ctx) {
    widget_large(f, cx, Rect::new(12, 46, 456, 200));
    desktop_icons(f, cx, 258, 4, Some(2), &[]);
    bars(f, cx, Bars::Blue, false);
    let p = Rect::new(180, 300, 284, 6 * 42 + 26);
    kit::panel(f, cx, p);
    let rows: [&[u8]; 6] = [
        b"Open",
        b"Rename",
        b"Change icon...",
        b"Move",
        b"Remove from desktop",
        b"Properties",
    ];
    let mut y = p.y + 8;
    for (k, w) in rows.iter().enumerate() {
        if k == 1 || k == 5 {
            divider(f, p.x + 8, y + 2, p.w - 16);
            y += 5;
        }
        row(
            f,
            cx,
            Rect::new(p.x + 8, y, p.w - 16, 42),
            None,
            w,
            k == 0,
            false,
        );
        y += 42;
    }
}

/// D3: Notes lifted and moving: the grid shown, its old place empty, the
/// cell it will land in outlined.
fn moving(f: &mut Frame, cx: &Ctx) {
    widget_large(f, cx, Rect::new(12, 46, 456, 200));
    // The grid: a dot at each cell's corner.
    for row in 0..4u16 {
        for col in 0..5u16 {
            f.push(Cmd::Fill {
                r: Rect::new(col * CELL_W.min(W / 4), 258 + row * CELL_H, 3, 3),
                color: 0x90FF_FFFF,
            });
        }
    }
    desktop_icons(f, cx, 258, 4, None, &[2, 9]);
    let land = cell(1, 2, 258, 4);
    f.push(Cmd::Outline {
        r: Rect::new(land.x + 4, land.y, land.w - 8, land.h - 4),
        color: 0xFF7F_D0FF,
    });
    f.push(Cmd::Fill {
        r: Rect::new(land.x + 5, land.y + 1, land.w - 10, land.h - 6),
        color: 0x307F_D0FF,
    });
    // Lifted: larger, a shadow under it, under the stylus.
    let (x, y) = (land.x + 22, land.y - 30);
    f.push(Cmd::Fill {
        r: Rect::new(x + 10, y + 64, 48, 6),
        color: 0x4000_0000,
    });
    icon(f, "Notes", 64, x, y);
    bars(f, cx, Bars::Blue, false);
    let hint = Rect::new(70, 552, 340, 36);
    kit::key(f, cx, hint, KeyState::Rest);
    kit::centred(
        f,
        hint,
        hint.y + 23,
        cx.fonts.label,
        TEXT,
        b"ALIGN TO GRID: LIFT TO DROP",
    );
}

/// D4: tap and hold on the wallpaper: the desktop's menu, Arrange icons
/// by open.
fn desktop_menu(f: &mut Frame, cx: &Ctx) {
    desktop(f, cx, Bars::Blue);
    let p = Rect::new(60, 200, 270, 9 * 42 + 30);
    kit::panel(f, cx, p);
    let rows: [(&[u8], bool); 9] = [
        (b"New shortcut...", false),
        (b"New folder", false),
        (b"Arrange icons by", true),
        (b"[x] Auto arrange", false),
        (b"[x] Align to grid", false),
        (b"Icon size", true),
        (b"Weather widget", true),
        (b"Change wallpaper...", false),
        (b"Properties", false),
    ];
    let mut y = p.y + 8;
    for (k, (w, more)) in rows.iter().enumerate() {
        if k == 2 || k == 6 || k == 8 {
            divider(f, p.x + 8, y + 2, p.w - 16);
            y += 5;
        }
        row(
            f,
            cx,
            Rect::new(p.x + 8, y, p.w - 16, 42),
            None,
            w,
            k == 2,
            *more,
        );
        y += 42;
    }
    let sub = Rect::new(p.right() - 6, p.y + 80, 150, 3 * 42 + 16);
    kit::panel(f, cx, sub);
    for (k, w) in [&b"Name"[..], b"Type", b"Most used"].iter().enumerate() {
        row(
            f,
            cx,
            Rect::new(sub.x + 8, sub.y + 8 + k as u16 * 42, sub.w - 16, 42),
            None,
            w,
            false,
            false,
        );
    }
}

/// The switch, in Settings' Themes & desktop page (S0): Modern or Classic,
/// one tap, at once; the parts each changes listed under it.
#[derive(Default)]
pub struct SwitchPage;

impl Program for SwitchPage {
    fn title(&self) -> &'static str {
        "Settings"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("Back", "")
    }
    fn accent(&self) -> Option<Argb> {
        Some(rp_app::kit::tint::WEATHER)
    }
    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        let m = rp_app::MARGIN;
        let wide = rp_app::WIDE;
        kit::large_title(
            f,
            cx,
            36,
            b"Themes & desktop",
            b"How your desktop looks and moves",
            rp_app::kit::tint::WEATHER,
        );
        kit::section(f, cx, 118, b"DESKTOP", DIM);
        let half = (wide - 12) / 2;
        for (k, (art, what, on)) in [
            (&b"Modern"[..], &b"THE LIVING SKY"[..], false),
            (b"Classic", b"ICONS AND START", true),
        ]
        .iter()
        .enumerate()
        {
            let r = Rect::new(m + k as u16 * (half + 12), 142, half, 120);
            kit::key(f, cx, r, if *on { KeyState::On } else { KeyState::Rest });
            let n = if k == 0 { "Weather" } else { "Start: orb" };
            icon(f, n, 48, r.x + (r.w - 48) / 2, r.y + 8);
            kit::centred(f, r, r.y + 86, cx.fonts.title, TEXT, art);
            kit::centred(f, r, r.y + 110, cx.fonts.label, DIM, what);
        }
        kit::section(f, cx, 272, b"CLASSIC CHANGES", DIM);
        let lines: [&[u8]; 5] = [
            b"Home: icons on your wallpaper",
            b"Start menu and bars: Classic's",
            b"Weather widget: still, no sky",
            b"Motion: calm (below)",
            b"Apps: the same in both",
        ];
        let p = Rect::new(m, 296, wide, 5 * 32 + 14);
        kit::panel(f, cx, p);
        for (k, l) in lines.iter().enumerate() {
            kit::text(f, p.x + 14, p.y + 30 + k as u16 * 32, cx.fonts.ui, TEXT, l);
        }
        kit::section(f, cx, 478, b"MOTION", DIM);
        kit::chips(
            f,
            cx,
            Rect::new(m, 502, wide, 44),
            &[b"Full", b"Calm", b"None"],
            1,
            rp_app::kit::tint::WEATHER,
        );
        kit::text(
            f,
            m + 4,
            574,
            cx.fonts.label,
            DIM,
            b"CALM: MENUS AND WINDOWS, NEVER THE SKY",
        );
    }
    fn event(&mut self, _e: Event, _cx: &Ctx) -> Reply {
        Reply::Nothing
    }
}

/// R811 (kit os-0038): how the desktop's pages show themselves
/// (docs/design/classic-pages.md).
#[derive(Clone, Copy, PartialEq)]
enum Pager {
    /// Dots in the softkey bar's middle: no row of the page taken.
    Dots,
    /// The neighbors' glass edges showing at the sides.
    Peek,
    /// Glass arrows in the softkey bar's middle, the page's number between.
    Arrows,
}

/// The icons of the sample's side pages (left, right).
const SIDE: [&[(&str, &[u8])]; 2] = [
    &[
        ("Pictures & Videos", b"Pictures"),
        ("Record", b"Record"),
        ("Reader", b"Reader"),
        ("Clock & Alarms", b"Alarms"),
        ("Help", b"Help"),
        ("Search", b"Search"),
    ],
    &[
        ("Games", b"Half-Life"),
        ("Games", b"Doom"),
        ("Games", b"Quake"),
        ("Folder", b"Work"),
        ("Browser", b"News"),
    ],
];

/// Page `page` (-1, 0, 1) drawn `dx` across: the main one with the weather
/// and the music line, a side one with icons alone from its top.
fn r811_page(f: &mut Frame, cx: &Ctx, page: i32, dx: i32, on: Option<usize>) {
    // (a cell partly off the screen is left out: the real one is a
    // picture slid by the 2D engine, cut at the edge)
    let at = |r: Rect| {
        let x = i32::from(r.x) + dx;
        (x >= 0 && x + i32::from(r.w) <= i32::from(W)).then(|| Rect::new(x as u16, r.y, r.w, r.h))
    };
    if page == 0 {
        if let Some(r) = at(Rect::new(12, 46, 456, 200)) {
            widget_large(f, cx, r);
        }
        if let Some(r) = at(Rect::new(12, 254, 456, 76)) {
            kit::panel(f, cx, r);
            icon(f, "Media", 48, r.x + 10, r.y + 14);
            kit::text(f, r.x + 70, r.y + 45, cx.fonts.ui, TEXT, b"Nothing playing");
        }
        for (k, (name, label, badge)) in DESK.iter().enumerate() {
            let c = Rect::new(k as u16 % 4 * CELL_W, 342 + k as u16 / 4 * 80, CELL_W, 80);
            if let Some(c) = at(c) {
                desk_icon(f, cx, c, name, label, on == Some(k), *badge);
            }
        }
    } else {
        for (k, (name, label)) in SIDE[usize::from(page > 0)].iter().enumerate() {
            let c = cell(k as u16 % 4, k as u16 / 4, 54, 4);
            if let Some(c) = at(c) {
                desk_icon(f, cx, c, name, label, on == Some(k), 0);
            }
        }
    }
}

/// The pager's marks on page `page` of three.
fn r811_marks(f: &mut Frame, cx: &Ctx, how: Pager, page: i32) {
    match how {
        Pager::Dots => {
            for k in -1..=1 {
                let big = if k == page { 12 } else { 8 };
                let x = (i32::from(W) / 2 + k * 20) as u16 - big / 2;
                let r = Rect::new(x, 620 - big / 2, big, big);
                let c = keep(if k == page { WHITE } else { 0xFF8A_94A4 });
                f.push(Cmd::Tint {
                    r: Rect::new(r.x + 2, r.y, r.w - 4, r.h),
                    color: c,
                });
                f.push(Cmd::Tint {
                    r: Rect::new(r.x, r.y + 2, r.w, r.h - 4),
                    color: c,
                });
            }
        }
        Pager::Peek => {
            for (side, x) in [(-1, 0), (1, W - 10)] {
                if (-1..=1).contains(&(page + side)) {
                    f.push(Cmd::Tint {
                        r: Rect::new(x, 46, 10, 544),
                        color: keep(0x70FF_FFFF),
                    });
                    f.push(Cmd::Tint {
                        r: Rect::new(if side < 0 { 9 } else { W - 10 }, 46, 1, 544),
                        color: keep(WHITE),
                    });
                }
            }
        }
        Pager::Arrows => {
            let mut n = *b"1 OF 3";
            n[0] = (i32::from(b'2') + page) as u8;
            // (the bar's divider gives way to the number)
            f.push(Cmd::Tint {
                r: Rect::new(W / 2 - 24, 604, 48, 32),
                color: keep(0xFF14_1920),
            });
            kit::centred(
                f,
                Rect::new(W / 2 - 24, 604, 48, 32),
                625,
                cx.fonts.label,
                WHITE,
                &n,
            );
            for (side, x) in [(-1i32, W / 2 - 60), (1, W / 2 + 28)] {
                if (-1..=1).contains(&(page + side)) {
                    let r = Rect::new(x, 604, 32, 32);
                    kit::key(f, cx, r, KeyState::Rest);
                    for k in 0..8u16 {
                        let x = if side < 0 { r.x + 11 + k } else { r.x + 19 - k };
                        for y in [r.y + 15 - k, r.y + 15 + k] {
                            f.push(Cmd::Tint {
                                r: Rect::new(x, y, 3, 2),
                                color: TEXT,
                            });
                        }
                    }
                }
            }
        }
    }
}

fn r811(f: &mut Frame, cx: &Ctx, how: Pager, page: i32, on: Option<usize>) {
    r811_page(f, cx, page, 0, on);
    bars(f, cx, Bars::Black, false);
    r811_marks(f, cx, how, page);
}

/// The real desktop with a page on each side, its icons from the card's
/// files, `pen` drawn across it.
pub(crate) fn built_desk(s: &mut rp_shell::Shell, dark: bool, key: &str, pen: &[(u16, u16)]) {
    let home = rp_app_classic::Classic::new(rp_app::system::System::DEFAULT);
    built_desk_with(s, dark, key, pen, Box::leak(Box::new(home)));
}

/// [`built_desk`] with `home` the desktop.
pub(crate) fn built_desk_with(
    s: &mut rp_shell::Shell,
    dark: bool,
    key: &str,
    pen: &[(u16, u16)],
    home: &'static mut dyn rp_app::desktop::Home,
) {
    use rp_shell::Input;
    if dark {
        s.set_appearance(rp_weather::settings::Appearance::Dark);
    }
    s.set_desktop(Some(home));
    let mut kept = vec![1u8, 0, 12, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
    kept.extend([0, 3, 2, 12, 5, 9]);
    kept.extend([0; 13]);
    kept.extend([3 | 1 << 4, 5, 9, 7, 3, 8, 10, 6, 0, 1, 2, 4, 5, 12]);
    s.restore_desk(&kept);
    desk_answers(s);
    if key == "pages" {
        // Edit Today, down to Pages, in
        for e in [
            Input::PenDown { x: 380, y: 620 },
            Input::PenUp { x: 380, y: 620 },
        ] {
            s.input(e);
        }
        for _ in 0..8 {
            s.input(Input::Key(rp_shell::Key::Down));
        }
        s.input(Input::Key(rp_shell::Key::Enter));
        return;
    }
    for (k, &(x, y)) in pen.iter().enumerate() {
        let e = match k {
            0 => Input::PenDown { x, y },
            _ if (x, y) == (0, 0) => Input::PenUp { x: 10, y: 450 },
            _ => Input::PenMove { x, y },
        };
        s.input(e);
    }
}

/// The photo named for the Slide show, if one is.
fn slide_photo() -> Option<Vec<u8>> {
    std::fs::read(std::env::var_os("RP_PREVIEW_SLIDE")?).ok()
}

/// The games in the folder `RP_PREVIEW_GAMES` names, a folder each: its
/// title and its program.
fn games_there() -> Vec<(String, std::path::PathBuf)> {
    let Some(at) = std::env::var_os("RP_PREVIEW_GAMES") else {
        return Vec::new();
    };
    let files = |p: &std::path::Path| {
        let all = std::fs::read_dir(p).into_iter().flatten().flatten();
        let mut all: Vec<_> = all.map(|e| e.path()).collect();
        all.sort();
        all
    };
    let program =
        |p: &std::path::PathBuf| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("exe"));
    let mut out = Vec::new();
    for dir in files(at.as_ref()) {
        if let Some(exe) = files(&dir).into_iter().find(program) {
            let title = dir.file_name().unwrap_or_default().to_string_lossy();
            out.push((title.into_owned(), exe));
        }
    }
    out
}

/// Their list and their own icons, as the shell answers for them.
fn games_answer(what: &[u8], arg: &[u8]) -> Vec<u8> {
    let all = games_there();
    if what == b"CARDGAMESNEW" {
        let mut out = format!("0 {}\n", all.len());
        for (k, (title, _)) in all.iter().enumerate() {
            out += &format!("{:08x} 1 {title}|G.EXE\n", k + 1);
        }
        return out.into_bytes();
    }
    let mut out = vec![0u8; 4];
    for (k, w) in String::from_utf8_lossy(arg).split_whitespace().enumerate() {
        out[0] += 1;
        let number = usize::from_str_radix(w, 16).unwrap_or(0);
        let file = all.get(number.wrapping_sub(1));
        let bytes = file
            .and_then(|(_, p)| std::fs::read(p).ok())
            .unwrap_or_default();
        let mut read = |at: u32, to: &mut [u8]| {
            let from = bytes.get(at as usize..).and_then(|b| b.get(..to.len()));
            from.map(|b| to.copy_from_slice(b)).is_some()
        };
        let mut px = vec![0u8; 48 * 48 * 4];
        let mut room = vec![0; rp_today::gameicon::PROGRAM_ROOM];
        let mut work = vec![0; 64 * 1024];
        if rp_today::gameicon::program(&mut read, &mut room, &mut work, &mut px, 48) {
            out[1] |= 1 << k;
            out.extend(px);
        }
    }
    out
}

/// The desktop with the cards' games on it (R1466): the page they were put
/// on, and it with some let go off the grid.
fn games_desk(s: &mut rp_shell::Shell, dark: bool, free: bool) {
    // (their icons are kept in the pictures' store as they are answered)
    s.give_pics(crate::emu::preview_pics());
    built_desk(s, dark, "", &[]);
    let mut kept = vec![4u8, u8::from(free) << 7, 0, 3, 2, 12, 5, 9];
    kept.extend([0; 14]);
    let n = games_there().len() as u8;
    kept.extend([2 | 1 << 4, n]);
    for k in 0..n {
        kept.extend((u32::from(k) + 1).to_le_bytes());
    }
    kept.extend([4, 0, 0, 1, 1, 2, 2, 3, 3, n]);
    for k in 0..n {
        if free && k % 3 != 0 {
            let (c, r) = (k % 4, k / 4);
            let (x, y) = (c * 60 + k * 5 % 23, r * 47 + k * 17 % 60);
            kept.extend([0x80 | k, 5 << 5, x.min(180), y]);
        } else {
            kept.extend([0x80 | k, k]);
        }
    }
    s.restore_desk(&kept);
    desk_answers(s);
}

/// The Radar widget's question answered as the device does: the built-in
/// map in the look up, sample rain over it (three cells, moving east).
fn radar_answer(s: &rp_shell::Shell, arg: &[u8]) -> Vec<u8> {
    use rp_app::kit::{RADAR_HEAD, RADAR_PIC};
    use rp_weather::{maplayers, radar::STEPS, tiles};
    let &[back, b' ', hour] = arg else {
        return vec![b'N', 0, 0, 0];
    };
    let back = back - b'0';
    let release = crate::arm_release(&crate::workspace_root());
    let Some(layers) = crate::emu::today_map(&release) else {
        return vec![b'N', 0, 0, 0];
    };
    let (w, h) = (tiles::VIEW_W, tiles::VIEW_H);
    let look = s.radar_look();
    let (mut map, mut rain) = (vec![0u32; w * h], vec![0u32; w * h]);
    maplayers::colour_rows(&layers, look, 0..h, &mut map);
    for (i, px) in rain.iter_mut().enumerate() {
        let (x, y) = ((i % w) as f32 + f32::from(back) * 14.0, (i / w) as f32);
        let wave = (x / 9.0).sin() * 5.0 + (y / 7.0).cos() * 5.0 + ((x + y) / 4.0).sin() * 2.0;
        let deep = [
            (95.0, 205.0, 66.0),
            (330.0, 150.0, 48.0),
            (250.0, 330.0, 60.0),
        ]
        .iter()
        .map(|(cx, cy, r)| r - ((x - cx).powi(2) + (1.5 * (y - cy)).powi(2)).sqrt() + wave)
        .fold(0.0f32, f32::max);
        *px = match deep {
            d if d > 42.0 => 0xAF00_0000 | STEPS[4].0,
            d if d > 26.0 => 0xAF00_0000 | STEPS[2].0,
            d if d > 14.0 => 0xAF00_0000 | STEPS[1].0,
            d if d > 0.0 => 0xAF00_0000 | STEPS[0].0,
            _ => 0,
        };
    }
    let mut out = vec![0u8; RADAR_HEAD + usize::from(RADAR_PIC.0) * usize::from(RADAR_PIC.1) * 2];
    let minute = (11 * 60 - u16::from(back) * 10).to_le_bytes();
    out[..4].copy_from_slice(&[b'R', if hour == b'1' { 7 } else { 1 }, minute[0], minute[1]]);
    let _ = rp_today::rain::widget(&map, Some(&rain), look, &mut out[RADAR_HEAD..]);
    out
}

/// The Slide show's questions answered from one photo.
fn slide_answer(photo: &[u8], what: &[u8], arg: &[u8]) -> Vec<u8> {
    match what {
        b"CARDFILES" => b"0|PHOTO.JPG\n".to_vec(),
        b"CARDFILE" => {
            // "n pic offset": the file's length, then a piece from there
            let at = std::str::from_utf8(arg)
                .ok()
                .and_then(|a| a.rsplit(' ').next()?.parse::<usize>().ok())
                .map_or(photo.len(), |a| a.min(photo.len()));
            let mut b = (photo.len() as u32).to_le_bytes().to_vec();
            b.extend(&photo[at..photo.len().min(at + 1500)]);
            b
        }
        _ => Vec::new(),
    }
}

/// A made-up station's logo made by the X51v's own code (R1050): a white
/// sail over water on a blue ground, as a station's server would send it.
fn station_logo() -> Vec<u8> {
    use rp_player::logo::{FILE, LAID, Maker, ROOM, SHOWN_BYTES, SIDE, shrink};
    const N: usize = 256;
    let mut raw = Vec::with_capacity(N * (3 * N + 1));
    for y in 0..N {
        raw.push(0u8);
        for x in 0..N {
            // (four by four samples a pixel)
            let mut sum = [0u32; 3];
            for s in 0..16 {
                let u = (x as f32 + (s % 4) as f32 / 4.0 + 0.125) / N as f32;
                let v = (y as f32 + (s / 4) as f32 / 4.0 + 0.125) / N as f32;
                let up = (v - 0.14) / 0.50;
                let main = u > 0.53 && (0.0..1.0).contains(&up) && u < 0.53 + 0.30 * up.powf(0.8);
                let low = (v - 0.24) / 0.40;
                let fore = u < 0.49 && (0.0..1.0).contains(&low) && u > 0.49 - 0.27 * low.powf(0.9);
                let wave = 0.76 + 0.022 * (u * 19.0).sin();
                let c = if main || fore {
                    [250, 252, 255]
                } else if v > wave && v < wave + 0.045 || v > wave + 0.09 && v < wave + 0.12 {
                    [120, 214, 240]
                } else {
                    let t = v * 60.0;
                    [14, (78.0 - t * 0.6) as u32, (150.0 - t) as u32]
                };
                for k in 0..3 {
                    sum[k] += c[k];
                }
            }
            raw.extend(sum.map(|c| (c / 16) as u8));
        }
    }
    let mut f = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8; 4], body: &[u8]| {
        f.extend((body.len() as u32).to_be_bytes());
        f.extend(kind);
        f.extend(body);
        f.extend([0; 4]);
    };
    let n = (N as u32).to_be_bytes();
    chunk(b"IHDR", &[&n[..], &n, &[8, 2, 0, 0, 0]].concat());
    chunk(b"IDAT", &rp_inflate::pack::zlib(&raw));
    chunk(b"IEND", &[]);
    let n = f.len();
    f.resize(FILE.max(n), 0);
    let mut room = vec![0; ROOM];
    let room = &mut room[..];
    let mut m = Box::new(Maker::new());
    while m.step(&mut f, n, room).is_none() {}
    let (mut laid, mut out) = (vec![0; LAID], vec![0; SHOWN_BYTES]);
    let made = m.lay(room, 0, SIDE, &mut laid) && shrink(&laid, &mut out);
    if made { out } else { Vec::new() }
}

/// The desktop's questions answered as the card answers them: its icons,
/// the wallpapers' tiles, its space.
fn desk_answers(s: &mut rp_shell::Shell) {
    let root = crate::workspace_root();
    let mut files = crate::deskicons::card_files(&root).unwrap_or_default();
    files.extend(crate::wallpacks::card_files(&root).unwrap_or_default());
    // (and the Music widget's keys, as the system's files hold them)
    files.extend(crate::music_mockups::card_files());
    let slide = slide_photo();
    for _ in 0..40 {
        s.frame(&mut Box::new(Frame::new()));
        let Some((what, arg, _)) = s.card_ask() else {
            break;
        };
        let body: Vec<u8> = if what == b"CARDSPACE" {
            let mut b = Vec::new();
            b.extend((32u64 << 30).to_le_bytes());
            b.extend((12u64 << 30).to_le_bytes());
            b.push(1);
            b.extend((33u32 << 20).to_le_bytes());
            b.extend((64u32 << 20).to_le_bytes());
            b
        } else if what == b"CARDPACK" {
            files
                .iter()
                .find(|(_, stem, _)| stem.as_bytes() == arg.get())
                .map_or_else(Vec::new, |(bytes, ..)| bytes.clone())
        } else if what == b"CARDSTATION" {
            b"P 255 3 0 12345678 0 0 0 0\nQ 0 \nR p Harbor FM\t\n".to_vec()
        } else if what == b"CARDLOGO" {
            station_logo()
        } else if what == b"CARDRADAR" {
            radar_answer(s, arg.get())
        } else if matches!(what, b"CARDGAMESNEW" | b"CARDGAMEICON") {
            games_answer(what, arg.get())
        } else if what == b"CARDGAMES" {
            // (looked through, no programs, every port's folder on the SD)
            format!("0 0{}\n", " 1".repeat(rp_app::system::GAMES.len())).into_bytes()
        } else if let Some(photo) = &slide {
            slide_answer(photo, what, arg.get())
        } else {
            Vec::new()
        };
        s.card_answer(!body.is_empty(), &body);
    }
}

/// R811's mock-ups, each in both looks.
fn r811_mocks() -> Vec<Mock> {
    type Draw = fn(&mut Frame, &Ctx);
    let all: [(&str, &str, Draw); 7] = [
        (
            "a-main",
            "A, the main page: dots between the softkeys",
            |f, cx| {
                r811(f, cx, Pager::Dots, 0, None);
            },
        ),
        (
            "a-right",
            "A, the page to its right, the D-pad on its first icon",
            |f, cx| r811(f, cx, Pager::Dots, 1, Some(0)),
        ),
        ("a-swipe", "A, half way through a swipe", |f, cx| {
            r811_page(f, cx, 0, -240, None);
            r811_page(f, cx, 1, 240, None);
            bars(f, cx, Bars::Black, false);
            r811_marks(f, cx, Pager::Dots, 0);
        }),
        (
            "b-main",
            "B, the main page: its neighbors' edges at the sides",
            |f, cx| r811(f, cx, Pager::Peek, 0, None),
        ),
        ("b-right", "B, the page to its right", |f, cx| {
            r811(f, cx, Pager::Peek, 1, Some(0));
        }),
        (
            "c-main",
            "C, the main page: glass arrows between the softkeys",
            |f, cx| {
                r811(f, cx, Pager::Arrows, 0, None);
            },
        ),
        ("c-right", "C, the page to its right", |f, cx| {
            r811(f, cx, Pager::Arrows, 1, Some(0));
        }),
    ];
    let mut out = Vec::new();
    for (key, what, draw) in all {
        for dark in [false, true] {
            let tail = if dark { "-dark" } else { "" };
            out.push(Mock {
                name: Box::leak(format!("r811-{key}{tail}").into_boxed_str()),
                what,
                prepare: Box::new(move |s| {
                    if dark {
                        s.set_appearance(rp_weather::settings::Appearance::Dark);
                    }
                    s.preview_home(Some(draw));
                }),
            });
        }
    }
    // The desktop itself, as built (the pick A): a page on each side,
    // at rest, half way through a swipe, its menus.
    /// A picture's name, what it shows, and its taps.
    type Shot = (&'static str, &'static str, &'static [(u16, u16)]);
    let built: [Shot; 5] = [
        ("main", "Today, the main page", &[]),
        (
            "swipe",
            "half way to the page on the right",
            &[(430, 450), (200, 450)],
        ),
        (
            "swipe-left",
            "a little way to the page on the left",
            &[(40, 450), (130, 450)],
        ),
        ("pages", "Edit Today > Pages", &[]),
        (
            "right",
            "the page on the right",
            &[(470, 450), (10, 450), (0, 0)],
        ),
    ];
    out.extend(r1146_built());
    for (key, free) in [("grid", false), ("free", true)] {
        for dark in [false, true] {
            let tail = if dark { "-dark" } else { "" };
            out.push(Mock {
                name: Box::leak(format!("r1466-{key}{tail}").into_boxed_str()),
                what: "R1466: the cards' games on the desktop (RP_PREVIEW_GAMES)",
                prepare: Box::new(move |s| games_desk(s, dark, free)),
            });
        }
    }
    for (key, what, pen) in built {
        for dark in [false, true] {
            let tail = if dark { "-dark" } else { "" };
            out.push(Mock {
                name: Box::leak(format!("r811-built-{key}{tail}").into_boxed_str()),
                what,
                prepare: Box::new(move |s| built_desk(s, dark, key, pen)),
            });
        }
    }
    out
}

/// R1146 as built: the real desktop's grid, its widgets moved, chosen and
/// The programs' slots' owner in a picture of the plain widgets: none a
/// program has, so none is given up.
const PLAIN_OWNER: u8 = 200;

/// R1146's screens, as built, each in both looks.
fn r1146_built() -> Vec<Mock> {
    use rp_shell::{Input, Key};
    let all: [(&str, &str, &[Option<Key>]); 27] = [
        (
            "slides",
            "the Slide show, wide and small, on RP_PREVIEW_SLIDE's photo",
            &[],
        ),
        ("game", "the Game widget, small, beside the clock", &[]),
        ("radar", "the Radar widget, the newest frame", &[]),
        ("radar-hour", "the same, the hour dragged back", &[]),
        ("radio", "the Radio widget, a station playing", &[]),
        ("radio-off", "the same, stopped, a long name", &[]),
        ("radio-logo", "the same, a station with its own logo", &[]),
        ("plain", "the instruments while no slot is free", &[]),
        (
            "plain-2",
            "the meters and puzzle while no slot is free",
            &[],
        ),
        ("home", "the desktop", &[]),
        (
            "chosen",
            "the weather chosen, Vista's strip beside it",
            &[Some(Key::Down), None],
        ),
        (
            "carried",
            "the weather in the hand, over the music",
            &[
                Some(Key::Down),
                None,
                Some(Key::Up),
                Some(Key::Enter),
                Some(Key::Down),
            ],
        ),
        (
            "gallery",
            "the widgets to add",
            &[None, Some(Key::Down), Some(Key::Enter)],
        ),
        (
            "gallery-2",
            "their next page",
            &[
                None,
                Some(Key::Down),
                Some(Key::Enter),
                Some(Key::Right),
                Some(Key::Right),
            ],
        ),
        (
            "more",
            "the empty page past the last",
            &[Some(Key::Right), Some(Key::Right)],
        ),
        ("column", "four small widgets beside the icons", &[]),
        (
            "wall",
            "the page wall",
            &[
                None,
                Some(Key::Down),
                Some(Key::Down),
                Some(Key::Down),
                Some(Key::Down),
                Some(Key::Down),
                Some(Key::Down),
                Some(Key::Down),
                Some(Key::Enter),
            ],
        ),
        (
            "wall-lifted",
            "a page in the hand on it",
            &[
                None,
                Some(Key::Down),
                Some(Key::Down),
                Some(Key::Down),
                Some(Key::Down),
                Some(Key::Down),
                Some(Key::Down),
                Some(Key::Down),
                Some(Key::Enter),
                Some(Key::Enter),
                Some(Key::Right),
            ],
        ),
        (
            "instruments",
            "the clock, calendar, battery and others",
            &[],
        ),
        (
            "meters",
            "the memory, the card, the radios and the puzzle",
            &[],
        ),
        (
            "stopwatch",
            "the stopwatch on its gauge, running, a lap taken",
            &[],
        ),
        (
            "gallery-4",
            "the last widgets",
            &[
                None,
                Some(Key::Down),
                Some(Key::Enter),
                Some(Key::Right),
                Some(Key::Right),
                Some(Key::Right),
                Some(Key::Right),
                Some(Key::Right),
                Some(Key::Right),
            ],
        ),
        ("digits", "the same, shown the other way, and small", &[]),
        ("strip", "the clock's own keys", &[Some(Key::Down), None]),
        (
            "options",
            "the clock's options",
            &[Some(Key::Down), None, None],
        ),
        (
            "gallery-3",
            "the last widgets",
            &[
                None,
                Some(Key::Down),
                Some(Key::Enter),
                Some(Key::Right),
                Some(Key::Right),
                Some(Key::Right),
                Some(Key::Right),
            ],
        ),
        (
            "sizes",
            "a page of widgets, one chosen",
            &[Some(Key::Down), Some(Key::Down), None],
        ),
    ];
    let mut out = Vec::new();
    for (key, what, keys) in all {
        for dark in [false, true] {
            let tail = if dark { "-dark" } else { "" };
            out.push(Mock {
                name: Box::leak(format!("r1146-built-{key}{tail}").into_boxed_str()),
                what,
                prepare: Box::new(move |s| {
                    let pics = crate::emu::preview_pics();
                    let (key, plain) = match key {
                        "plain" => ("instruments", true),
                        "plain-2" => ("meters", true),
                        k => (k, false),
                    };
                    pics.free_owned(PLAIN_OWNER);
                    if plain {
                        // (every slot of the programs' another one's, till
                        // the next picture's start)
                        pics.set_owner(PLAIN_OWNER);
                        while pics.alloc(1, 1).is_some() {}
                        pics.set_owner(0);
                    }
                    // with its pictures, the sample sky and records
                    s.give_pics(pics);
                    s.preview_sky(true);
                    crate::app_mockups::forecast(s);
                    crate::app_mockups::sample_week(s);
                    crate::app_mockups::sample_tasks(s);
                    if let Some(store) = s.pim() {
                        use rp_pim::store::{Kind, tag};
                        let one = 1u32.to_le_bytes();
                        for (first, last) in [
                            (b"Grace", &b"Hopper"[..]),
                            (b"Linus", b"Pauling"),
                            (b"Marie", b"Curie"),
                            (b"James", b"Watt"),
                        ] {
                            let f: [(u8, &[u8]); 3] = [
                                (tag::FIRST, first),
                                (tag::LAST, last),
                                (tag::FAVOURITE, &one),
                            ];
                            store.put(Kind::Contact, None, &f).expect("room");
                        }
                        let f: [(u8, &[u8]); 2] = [
                            (tag::TITLE, b"Shopping"),
                            (tag::TEXT, b"Milk, bread, AA batteries\nCall the garage"),
                        ];
                        store.put(Kind::Note, None, &f).expect("room");
                    }
                    s.set_battery(rp_shell::Battery {
                        mv: 3900,
                        docked: false,
                        level: 82,
                    });
                    built_desk(s, dark, "", &[]);
                    if key == "column" {
                        let mut kept = vec![1u8, 3 << 1, 12];
                        kept.extend(0..12u8);
                        kept.extend([0, 3, 2, 12, 5, 9]);
                        kept.extend([0; 13]);
                        s.restore_desk(&kept);
                    }
                    if key == "sizes" {
                        // (version 2: a page of a strip, two squares, a
                        // wide one and four icons)
                        let mut kept = vec![2u8, 0, 0, 3, 2, 12, 5, 9];
                        kept.extend([0; 13]);
                        kept.extend([1, 8]);
                        for (id, at, size) in [(0u8, 0u8, 1u8), (2, 4, 2), (3, 6, 2), (0, 12, 3)] {
                            kept.extend([0x40 | id, at | size << 5, 0]);
                        }
                        for (id, at) in [(0u8, 20u8), (5, 21), (7, 22), (10, 23)] {
                            kept.extend([id, at]);
                        }
                        s.restore_desk(&kept);
                    }
                    let small = |ids: &[(u8, u8, u8, u8)]| {
                        let mut kept = vec![2u8, 0, 0, 3, 2, 12, 5, 9];
                        kept.extend([0; 13]);
                        kept.extend([1, ids.len() as u8]);
                        for &(id, at, size, opt) in ids {
                            kept.extend([0x40 | id, at | size << 5, opt]);
                        }
                        kept
                    };
                    match key {
                        "instruments" | "options" | "strip" => s.restore_desk(&small(&[
                            (5, 0, 2, 0),
                            (6, 2, 2, 0),
                            (10, 8, 2, 0),
                            (9, 10, 2, 0),
                            (7, 16, 2, 0),
                            (8, 18, 2, 0),
                        ])),
                        "meters" => s.restore_desk(&small(&[
                            (11, 0, 2, 0),
                            (12, 2, 2, 0),
                            (13, 8, 2, 0),
                            (14, 10, 2, 0),
                            (12, 16, 2, 1),
                            (11, 18, 0, 0),
                            (12, 19, 0, 0),
                        ])),
                        "stopwatch" => s.restore_desk(&small(&[(16, 0, 2, 0), (10, 2, 2, 0)])),
                        "slides" => {
                            s.restore_desk(&small(&[(15, 0, 3, 0), (15, 8, 2, 0), (5, 10, 2, 0)]));
                        }
                        "radio" | "radio-off" | "radio-logo" => {
                            let list: &[u8] = if key == "radio" {
                                b"http://a/\tHarbor FM\tJazz, Norway\t\t\n"
                            } else if key == "radio-logo" {
                                b"http://a/\tHarbor FM\tJazz, Norway\t\tradio:a\n"
                            } else {
                                b"http://a/\tHarbor Jazz and Blues Radio\tVaporwave, Japan\t\t\n"
                            };
                            if let Some(store) = s.pim() {
                                rp_app::menu::save_to(store, b"Music radio", list);
                            }
                            s.restore_desk(&small(&[(19, 0, 2, 0), (13, 2, 2, 0)]));
                        }
                        "radar" | "radar-hour" => {
                            s.restore_desk(&small(&[(18, 0, 3, 0), (5, 8, 2, 0), (17, 10, 2, 0)]));
                        }
                        "game" => s.restore_desk(&small(&[(17, 0, 2, 0), (5, 2, 2, 0)])),
                        "digits" => s.restore_desk(&small(&[
                            (5, 0, 2, 1),
                            (6, 2, 2, 1),
                            (10, 8, 2, 1),
                            (5, 10, 0, 0),
                            (6, 11, 0, 0),
                            (10, 14, 0, 0),
                            (0, 15, 0, 0),
                            (8, 16, 1, 0),
                            (0, 20, 1, 0),
                        ])),
                        _ => {}
                    }
                    if key == "meters" {
                        let mut name = [0u8; 32];
                        name[..12].copy_from_slice(b"Home network");
                        s.set_radios(rp_app::radio::Now {
                            wifi: rp_app::radio::WifiNow::Joined {
                                name,
                                len: 12,
                                addr: [0; 4],
                            },
                            bt: rp_app::radio::BtNow::Off,
                        });
                    }
                    desk_answers(s);
                    let mut now = 1000;
                    s.tick(now);
                    for &k in keys {
                        match k {
                            Some(k) => _ = s.input(Input::Key(k)),
                            // (the right softkey)
                            None => {
                                s.input(Input::PenDown { x: 380, y: 620 });
                                s.input(Input::PenUp { x: 380, y: 620 });
                            }
                        }
                        for _ in 0..60 {
                            now += 16;
                            s.tick(now);
                            s.frame(&mut Box::new(Frame::new()));
                        }
                    }
                    desk_answers(s);
                    // (the widgets' pictures, a piece a step)
                    let slide = slide_photo().filter(|_| key == "slides");
                    for _ in 0..if slide.is_some() { 6000 } else { 80 } {
                        // (short steps: the clock screen comes on after a minute)
                        now += if slide.is_some() { 2 } else { 16 };
                        if let Some(photo) = &slide
                            && let Some((what, arg, _)) = s.card_ask()
                        {
                            let b = slide_answer(photo, what, arg.get());
                            s.card_answer(!b.is_empty(), &b);
                        }
                        s.tick(now);
                        s.frame(&mut Box::new(Frame::new()));
                    }
                    if key == "radio" || key == "radio-logo" {
                        s.input(Input::PenDown { x: 120, y: 190 });
                        s.input(Input::PenUp { x: 120, y: 190 });
                        for _ in 0..8 {
                            now += 50;
                            s.tick(now);
                            desk_answers(s);
                        }
                    }
                    if key.starts_with("radar") {
                        // (the bar at its middle: the pen there and gone)
                        if key == "radar-hour" {
                            s.input(Input::PenDown { x: 330, y: 188 });
                            s.input(Input::PenUp { x: 330, y: 188 });
                        }
                        for _ in 0..20 {
                            now += 50;
                            s.tick(now);
                            desk_answers(s);
                        }
                    }
                    if key == "stopwatch" {
                        // started, a lap at 25 s, seen at 41
                        for step in 0..410 {
                            let tap = match step {
                                0 => Some(60),
                                250 => Some(180),
                                _ => None,
                            };
                            if let Some(x) = tap {
                                s.input(Input::PenDown { x, y: 200 });
                                s.input(Input::PenUp { x, y: 200 });
                            }
                            now += 100;
                            s.tick(now);
                            s.frame(&mut Box::new(Frame::new()));
                        }
                    }
                }),
            });
        }
    }
    out
}

/// Every R180 concept screen.
pub fn mocks() -> Vec<Mock> {
    let home = |name: &'static str, what: &'static str, draw: fn(&mut Frame, &Ctx)| Mock {
        name,
        what,
        prepare: Box::new(move |s| s.preview_home(Some(draw))),
    };
    // The three bar looks in the dark look too (both looks, the rule of
    // 2026-11-14).
    let dark = |name: &'static str, what: &'static str, draw: fn(&mut Frame, &Ctx)| Mock {
        name,
        what,
        prepare: Box::new(move |s| {
            s.set_appearance(rp_weather::settings::Appearance::Dark);
            s.preview_home(Some(draw));
        }),
    };
    let mut all = r811_mocks();
    all.extend([
        dark(
            "classic-desk-b1-blue-dark",
            "B1 in the dark look",
            desk_blue,
        ),
        dark(
            "classic-desk-b2-black-dark",
            "B2 in the dark look",
            desk_black,
        ),
        dark(
            "classic-desk-b3-shared-dark",
            "B3 in the dark look",
            desk_shared,
        ),
        home(
            "classic-desk-b1-blue",
            "Classic desktop, bars B1: blue glass (XP's Luna and WM5's bar, our art); the still weather widget W1; icons tap to open",
            desk_blue,
        ),
        home(
            "classic-desk-b2-black",
            "Classic desktop, bars B2: Vista's black glass",
            desk_black,
        ),
        home(
            "classic-desk-b3-shared",
            "Classic desktop, bars B3: Modern's bars kept, only the home differs",
            desk_shared,
        ),
        home(
            "classic-start-s1-wm5",
            "Start menu S1: WM5's (recent strip, list, Programs, Settings, Help) with a find line on top",
            start_wm5,
        ),
        home(
            "classic-start-s2-xp",
            "Start menu S2: XP's two columns, programs left, places right, Lock and Turn off",
            start_xp,
        ),
        home(
            "classic-start-s3-vista",
            "Start menu S3: Vista's one column, places as icons, each row's news, search at its foot",
            start_vista,
        ),
        home(
            "classic-widget-w2-small",
            "Weather widget W2: one glass line, a fourth row of icons",
            widget_small_desk,
        ),
        home(
            "classic-widget-w3-gadgets",
            "Weather widget W3: gadgets in a column (Vista's Sidebar): weather, clock, next appointment",
            widget_gadgets,
        ),
        home(
            "classic-d2-icon-menu",
            "D2: tap and hold an icon (Notes): its menu",
            icon_menu,
        ),
        home(
            "classic-d3-moving",
            "D3: an icon lifted and moved, the grid shown, where it lands outlined",
            moving,
        ),
        home(
            "classic-d4-desktop-menu",
            "D4: tap and hold the wallpaper: the desktop's menu, Arrange icons by open",
            desktop_menu,
        ),
        Mock {
            name: "classic-s0-switch",
            what: "S0: the switch, Settings > Themes & desktop: Modern or Classic, and Classic's motion",
            prepare: Box::new(|s| {
                s.give_pics(crate::emu::preview_pics());
                s.set_guard(rp_app::guard::mocked);
                s.open_program(Box::leak(Box::new(SwitchPage)));
            }),
        },
    ]);
    all
}
