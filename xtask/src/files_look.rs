//! File Explorer's look sheet: three ways to lay it out, drawn with the kit,
//! the shell and the 2D engine every real page is drawn by, so what is
//! picked can be built as shown (docs/design/files-rule0.md). Test builds
//! only; the pictures come from `tools/mockups/files_art.py`.

use rp_app::kit::{self, DIM, KeyState, TEXT};
use rp_app::{Argb, Ctx, Event, Program, Reply};
use rp_draw::{Cmd, Frame, Image, Rect};
use rp_weather::settings::Appearance;

/// The app's tint: the glass folders' teal.
const TINT: Argb = 0xFF74_B1A7;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Home,
    Folder,
    Several,
    Look,
}

/// Choice `way` (A, B, C) at one of its pages.
struct Files {
    way: u8,
    page: Page,
}

fn folder() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/files-look")
}

/// Picture `name`, `w` x `h`, its top left at x, y.
fn art(f: &mut Frame, name: &str, (w, h): (u16, u16), x: u16, y: u16) {
    use std::collections::HashMap;
    use std::sync::Mutex;
    static KEPT: Mutex<Option<HashMap<String, &'static Image>>> = Mutex::new(None);
    let key = format!("{name}-{w}x{h}");
    let mut kept = KEPT.lock().unwrap();
    let img = *kept
        .get_or_insert_with(HashMap::new)
        .entry(key.clone())
        .or_insert_with(|| {
            let raw = std::fs::read(folder().join(format!("{key}.argb")))
                .unwrap_or_else(|e| panic!("{key}: {e} (tools/mockups/files_art.py)"));
            let px: Vec<u32> = raw
                .as_chunks::<4>()
                .0
                .iter()
                .map(|p| u32::from_le_bytes(*p))
                .collect();
            Box::leak(Box::new(Image {
                w,
                h,
                px: px.leak(),
            }))
        });
    f.push(Cmd::Image { x, y, img });
}

fn icon(f: &mut Frame, name: &str, s: u16, x: u16, y: u16) {
    art(f, name, (s, s), x, y);
}

/// How full a place is: a bar with a rim of its own.
fn bar(f: &mut Frame, r: Rect, used: u16) {
    kit::progress_bar(f, r, used, 100, kit::keep(0xFF3A_9BE8));
}

/// The tick over a chosen file's picture.
fn tick(f: &mut Frame, cx: &Ctx, x: u16, y: u16, s: u16) {
    let mut one = rp_app::several::Several::new();
    one.start(Some(1));
    if let Some(p) = CHECK.with(std::cell::Cell::get).or_else(|| {
        let pics = cx.pics?;
        let p = pics.alloc(s, s)?;
        pics.write(p, |px| rp_app::several::paint_check(px, s));
        CHECK.with(|c| c.set(Some(p)));
        Some(p)
    }) {
        f.push(Cmd::Pic {
            x,
            y: y as i16,
            pic: p,
        });
    } else {
        one.check(f, cx, x, y, s);
    }
}

thread_local! {
    static CHECK: std::cell::Cell<Option<rp_app::Pic>> = const { std::cell::Cell::new(None) };
}

/// A file or a folder: its picture (an icon, or its own as `photo`/`cover`),
/// its name, and what is said of it.
type Item = (&'static str, &'static [u8], &'static [u8]);

const SD: [Item; 9] = [
    ("Folder", b"Road trip", b"48 files"),
    ("photo4", b"Electric Peak.jpg", b"1.9 MB"),
    ("photo5", b"Thunderstorm.jpg", b"2.3 MB"),
    ("photo6", b"Snowy dune.jpg", b"1.6 MB"),
    ("cover0", b"Blue Hour.mp3", b"5.1 MB"),
    ("Video file", b"Drive home.mp4", b"38 MB"),
    ("PDF file", b"Map and tickets.pdf", b"640 KB"),
    ("Text file", b"Packing list.txt", b"2 KB"),
    ("Archive (zip)", b"Photos 2025.zip", b"112 MB"),
];
/// The same folder with the kinds that show in four rows.
const FEW: [Item; 4] = [SD[0], SD[1], SD[4], SD[6]];
const CF: [Item; 7] = [
    ("Games folder", b"Games", b"9 folders"),
    ("Music", b"Music", b"212 files"),
    ("Pictures folder", b"Pictures", b"31 files"),
    ("Documents folder", b"Documents", b"17 files"),
    ("cover1", b"Driftwood.mp3", b"4.4 MB"),
    ("Spreadsheet file", b"Budget.xls", b"88 KB"),
    ("Program file", b"Setup.exe", b"1.2 MB"),
];

/// `item`'s picture in a square of `s` at x, y (its icon a little smaller).
fn face(f: &mut Frame, item: &Item, x: u16, y: u16) {
    if item.0.starts_with("photo") || item.0.starts_with("cover") {
        art(f, item.0, (36, 36), x, y);
    } else {
        icon(f, item.0, 32, x + 2, y + 2);
    }
}

fn hairline(f: &mut Frame, x: u16, y: u16, w: u16) {
    f.push(Cmd::Tint {
        r: Rect::new(x, y, w, 1),
        color: kit::alpha(TEXT, 0x28),
    });
}

/// One pane: where it is, then its files. `picked`: the chosen ones' bits.
#[allow(clippy::too_many_arguments)]
fn pane(
    f: &mut Frame,
    cx: &Ctx,
    r: Rect,
    (card, path, count): (&str, &[u8], &[u8]),
    items: &[Item],
    step: u16,
    picked: u16,
    ring: Option<usize>,
) {
    kit::panel(f, cx, r);
    icon(f, card, 24, r.x + 10, r.y + 6);
    kit::fitted(
        f,
        r.x + 42,
        r.y + 25,
        cx.fonts.ui,
        TEXT,
        path,
        r.w - 86 - cx.fonts.label.width(count),
    );
    kit::right(f, r.right() - 40, r.y + 25, cx.fonts.label, DIM, count);
    kit::arrow(f, r.right() - 20, r.y + 15, false, TEXT);
    let two = r.w < 300;
    for (k, it) in items.iter().enumerate() {
        let y = r.y + 36 + k as u16 * step;
        hairline(f, r.x + 10, y, r.w - 20);
        let top = y + (step - 36) / 2;
        if picked >> k & 1 == 1 {
            tick(f, cx, r.x + 10, top, 36);
        } else {
            face(f, it, r.x + 10, top);
        }
        let x = r.x + 56;
        if two {
            kit::fitted(f, x, y + 22, cx.fonts.ui, TEXT, it.1, r.w - 66);
            kit::text(f, x, y + 41, cx.fonts.label, DIM, it.2);
        } else {
            kit::fitted(f, x, y + step / 2 + 6, cx.fonts.ui, TEXT, it.1, r.w - 160);
            kit::right(
                f,
                r.right() - 14,
                y + step / 2 + 6,
                cx.fonts.label,
                DIM,
                it.2,
            );
        }
        if ring == Some(k) {
            kit::focus_ring(f, Rect::new(r.x + 6, y + 2, r.w - 12, step - 3));
        }
    }
}

/// A small place: icon, name, what is free, how full.
fn place(f: &mut Frame, cx: &Ctx, r: Rect, pic: &str, name: &[u8], free: &[u8], used: Option<u16>) {
    kit::panel(f, cx, r);
    icon(f, pic, 32, r.x + 10, r.y + 10);
    kit::fitted(f, r.x + 48, r.y + 32, cx.fonts.ui, TEXT, name, r.w - 54);
    kit::text(f, r.x + 12, r.y + 62, cx.fonts.label, DIM, free);
    if let Some(u) = used {
        bar(f, Rect::new(r.x + 12, r.y + 72, r.w - 24, 7), u);
    }
}

/// What a file's Properties say of the picture looked at.
const FACTS: [(&[u8], &[u8]); 4] = [
    (b"Picture", b"1600 x 1200"),
    (b"Size", b"1.9 MB"),
    (b"Changed", b"Dec 21, 4:12 PM"),
    (b"Read-only, hidden", b"No, no"),
];

/// [`FACTS`], one under another.
fn facts(f: &mut Frame, cx: &Ctx, x: u16, y: u16, w: u16) {
    for (k, (a, b)) in FACTS.into_iter().enumerate() {
        let y = y + 44 * k as u16;
        kit::text(f, x, y, cx.fonts.label, DIM, a);
        kit::fitted(f, x, y + 21, cx.fonts.ui, TEXT, b, w);
    }
}

fn keys(f: &mut Frame, cx: &Ctx, r: Rect, words: &[&[u8]], on: usize) {
    for (i, w) in words.iter().enumerate() {
        let k = kit::chip(r, words.len(), i);
        kit::gel(f, cx, k, w, i == on);
    }
}

impl Files {
    /// A: both places one over the other, whole names.
    fn stacked(&self, f: &mut Frame, cx: &Ctx) {
        let lower: (&str, &[u8], &[u8]) = ("CF card (Juanje)", b"CF Card", b"7 here");
        let upper: (&str, &[u8], &[u8]) = ("SD card (Juanje)", b"SD Card > Trips", b"9 here");
        match self.page {
            Page::Home => {
                let h = Rect::new(16, 120, 448, 132);
                kit::panel(f, cx, h);
                icon(f, "SD card (Juanje)", 64, 30, 134);
                kit::text(f, 108, 150, cx.fonts.ui, DIM, b"SD Card");
                kit::text(f, 108, 190, cx.fonts.title, TEXT, b"104 GB free");
                kit::right(f, 448, 150, cx.fonts.label, DIM, b"119 GB");
                bar(f, Rect::new(30, 212, 420, 12), 13);
                kit::text(f, 30, 243, cx.fonts.label, DIM, b"6,214 files");
                for (k, (p, n, w, u)) in [
                    (
                        "CF card (Juanje)",
                        &b"CF Card"[..],
                        &b"2.1 GB free"[..],
                        Some(46),
                    ),
                    ("My Device", b"Axim", b"71 MB free", Some(44)),
                    ("USB PC", b"PC", b"In the dock", None),
                ]
                .into_iter()
                .enumerate()
                {
                    let r = Rect::new(16 + 152 * k as u16, 260, 144, 90);
                    place(f, cx, r, p, n, w, u);
                }
                kit::section(f, cx, 358, b"BY KIND", TEXT);
                for (k, (p, n, c)) in [
                    ("Pictures folder", &b"Pictures"[..], &b"1,204"[..]),
                    ("Music", b"Music", b"846"),
                    ("Video folder", b"Videos", b"37"),
                    ("Documents folder", b"Papers", b"92"),
                    ("Programs folder", b"Programs", b"18"),
                    ("Downloads folder", b"New", b"12"),
                ]
                .into_iter()
                .enumerate()
                {
                    let (c0, r0) = (k as u16 % 3, k as u16 / 3);
                    let r = Rect::new(16 + 152 * c0, 380 + 66 * r0, 144, 60);
                    kit::panel(f, cx, r);
                    icon(f, p, 32, r.x + 8, r.y + 14);
                    kit::fitted(f, r.x + 46, r.y + 27, cx.fonts.ui, TEXT, n, r.w - 50);
                    kit::text(f, r.x + 46, r.y + 47, cx.fonts.label, DIM, c);
                }
                kit::focus_ring(f, h);
                let _ = kit::more_key(f, cx, kit::CONTENT, 512, b"Recent");
            }
            Page::Folder => {
                pane(
                    f,
                    cx,
                    Rect::new(16, 120, 448, 210),
                    upper,
                    &FEW,
                    43,
                    0,
                    Some(1),
                );
                pane(
                    f,
                    cx,
                    Rect::new(16, 338, 448, 210),
                    lower,
                    &CF[..4],
                    43,
                    0,
                    None,
                );
            }
            Page::Several => {
                pane(
                    f,
                    cx,
                    Rect::new(16, 120, 448, 210),
                    upper,
                    &FEW,
                    43,
                    0b1110,
                    None,
                );
                let r = Rect::new(16, 336, 448, 40);
                keys(f, cx, r, &[b"Copy down", b"Move down", b"Rename"], 0);
                pane(
                    f,
                    cx,
                    Rect::new(16, 382, 448, 167),
                    lower,
                    &CF[..3],
                    43,
                    0,
                    None,
                );
            }
            Page::Look => {
                pane(
                    f,
                    cx,
                    Rect::new(16, 120, 448, 210),
                    upper,
                    &FEW,
                    43,
                    0,
                    Some(1),
                );
                kit::panel(f, cx, Rect::new(16, 338, 448, 210));
                art(f, "photo4", (240, 180), 30, 353);
                facts(f, cx, 284, 372, 170);
            }
        }
    }

    /// B: one folder with large pictures; the other place slides over it.
    fn sliding(&self, f: &mut Frame, cx: &Ctx) {
        if self.page == Page::Home {
            let find = Rect::new(16, 120, 448, 38);
            kit::key(f, cx, find, KeyState::Rest);
            icon(f, "Search", 24, 26, 127);
            kit::text(f, 60, 145, cx.fonts.ui, DIM, b"Find a file on any card");
            let h = Rect::new(16, 166, 448, 118);
            kit::panel(f, cx, h);
            kit::text(f, 28, 188, cx.fonts.ui, TEXT, b"New on the SD Card");
            kit::right(f, 452, 188, cx.fonts.label, DIM, b"12 today");
            for (k, p) in ["photo5", "photo6", "photo8", "photo4"]
                .into_iter()
                .enumerate()
            {
                art(f, p, (100, 74), 28 + 108 * k as u16, 200);
            }
            for (k, (p, n)) in [
                ("Pictures folder", &b"Pictures"[..]),
                ("Music", b"Music"),
                ("Video folder", b"Videos"),
                ("Documents folder", b"Papers"),
            ]
            .into_iter()
            .enumerate()
            {
                let r = Rect::new(16 + 114 * k as u16, 292, 106, 88);
                kit::panel(f, cx, r);
                icon(f, p, 48, r.x + 29, r.y + 8);
                kit::centred(f, r, r.y + 76, cx.fonts.ui, TEXT, n);
            }
            let g = Rect::new(16, 388, 448, 160);
            kit::panel(f, cx, g);
            for (k, (p, n, w, u)) in [
                (
                    "SD card (Juanje)",
                    &b"SD Card"[..],
                    &b"104 GB free"[..],
                    Some(13),
                ),
                ("CF card (Juanje)", b"CF Card", b"2.1 GB free", Some(46)),
                ("My Device", b"Axim", b"71 MB free", Some(44)),
                ("USB PC", b"PC", b"In the dock", None),
            ]
            .into_iter()
            .enumerate()
            {
                let y = 391 + 39 * k as u16;
                if k > 0 {
                    hairline(f, 28, y, 424);
                }
                icon(f, p, 32, 28, y + 3);
                kit::text(f, 72, y + 25, cx.fonts.ui, TEXT, n);
                if let Some(u) = u {
                    bar(f, Rect::new(180, y + 16, 140, 8), u);
                }
                kit::right(f, 450, y + 25, cx.fonts.label, DIM, w);
            }
            kit::focus_ring(f, h);
            return;
        }
        if self.page == Page::Look {
            kit::panel(f, cx, Rect::new(16, 120, 448, 312));
            // (in quarters: whole it is larger than the preview's icon pool; on
            // the X51v it is a picture of the store, as Pictures shows one)
            for (k, q) in ["big0", "big1", "big2", "big3"].into_iter().enumerate() {
                let (c, r0) = (k as u16 % 2, k as u16 / 2);
                art(f, q, (218, 150), 22 + 218 * c, 126 + 150 * r0);
            }
            kit::panel(f, cx, Rect::new(16, 440, 448, 108));
            for (k, (a, b)) in FACTS.into_iter().enumerate() {
                let (x, y) = (30 + 220 * (k as u16 / 2), 474 + 44 * (k as u16 % 2));
                kit::text(f, x, y, cx.fonts.label, DIM, a);
                kit::text(f, x, y + 21, cx.fonts.ui, TEXT, b);
            }
            return;
        }
        let several = self.page == Page::Several;
        let step = if several { 112 } else { 142 };
        for (k, it) in SD.iter().enumerate() {
            // (the other place comes: the page gives way, nothing is cut)
            let across = if several { 2 } else { 3 };
            let (c, r0) = (k as u16 % across, k as u16 / across);
            if several && r0 == 3 {
                break;
            }
            let (w, gap) = if several { (96, 102) } else { (132, 138) };
            let r = Rect::new(16 + gap * c, 120 + step * r0, w, step - 6);
            kit::panel(f, cx, r);
            let photo = it.0.starts_with("photo") || it.0.starts_with("cover");
            if several {
                if [1, 3, 4].contains(&k) {
                    tick(f, cx, r.x + 30, r.y + 24, 36);
                } else if photo {
                    art(f, it.0, (84, 66), r.x + 6, r.y + 6);
                } else {
                    icon(f, it.0, 48, r.x + 24, r.y + 18);
                }
            } else if photo {
                art(f, it.0, (122, 84), r.x + 5, r.y + 5);
            } else {
                icon(f, it.0, 64, r.x + 34, r.y + 16);
            }
            let y = r.bottom() - if several { 14 } else { 26 };
            let w = r.w - 12;
            kit::fitted(f, r.x + 6, y, cx.fonts.ui, TEXT, it.1, w);
            if !several {
                kit::text(f, r.x + 6, y + 18, cx.fonts.label, DIM, it.2);
            }
        }
        if several {
            // the other place, beside what is left of the page
            let p = Rect::new(222, 120, 242, 330);
            pane(
                f,
                cx,
                p,
                ("CF card (Juanje)", b"CF Card", b"7 here"),
                &CF[..5],
                57,
                0,
                None,
            );
            let s = Rect::new(16, 462, 448, 86);
            kit::panel(f, cx, s);
            for (k, i) in [1usize, 3, 4].into_iter().enumerate() {
                face(f, &SD[i], 28 + 42 * k as u16, 470);
            }
            kit::text(f, 164, 494, cx.fonts.ui, TEXT, b"3 files, 8.6 MB");
            let r = Rect::new(24, 510, 432, 34);
            keys(f, cx, r, &[b"Copy here", b"Move here", b"Rename"], 0);
        } else {
            // the other place's edge: a tap or Right brings it
            let e = Rect::new(434, 250, 46, 120);
            kit::key(f, cx, e, KeyState::Rest);
            icon(f, "CF card (Juanje)", 32, 441, 268);
            kit::centred(f, e, 330, cx.fonts.ui, TEXT, b"CF");
            kit::focus_ring(f, Rect::new(154, 120, 132, 136));
        }
    }

    /// C: both cards beside each other, all the time.
    fn beside(&self, f: &mut Frame, cx: &Ctx) {
        let (l, r) = (Rect::new(16, 120, 220, 0), Rect::new(244, 120, 220, 0));
        let tall = |r: Rect, h: u16| Rect::new(r.x, r.y, r.w, h);
        match self.page {
            Page::Home => {
                for (c, pic, name, free, used, top) in [
                    (
                        tall(l, 330),
                        "SD card (Juanje)",
                        &b"SD Card"[..],
                        &b"104 GB"[..],
                        13,
                        [
                            ("Pictures folder", &b"Pictures"[..]),
                            ("Music", b"Music"),
                            ("Video folder", b"Videos"),
                            ("Downloads folder", b"Downloads"),
                        ],
                    ),
                    (
                        tall(r, 330),
                        "CF card (Juanje)",
                        b"CF Card",
                        b"2.1 GB",
                        46,
                        [
                            ("Games folder", b"Games"),
                            ("Music", b"Music"),
                            ("Pictures folder", b"Pictures"),
                            ("Documents folder", b"Documents"),
                        ],
                    ),
                ] {
                    kit::panel(f, cx, c);
                    icon(f, pic, 64, c.x + 12, c.y + 12);
                    kit::text(f, c.x + 86, c.y + 32, cx.fonts.ui, DIM, name);
                    kit::text(f, c.x + 86, c.y + 64, cx.fonts.title, TEXT, free);
                    kit::text(f, c.x + 14, c.y + 98, cx.fonts.label, DIM, b"free");
                    bar(f, Rect::new(c.x + 54, c.y + 88, c.w - 70, 10), used);
                    for (k, (p, n)) in top.into_iter().enumerate() {
                        let y = c.y + 114 + 53 * k as u16;
                        hairline(f, c.x + 10, y, c.w - 20);
                        icon(f, p, 32, c.x + 14, y + 10);
                        kit::text(f, c.x + 58, y + 32, cx.fonts.ui, TEXT, n);
                    }
                }
                place(
                    f,
                    cx,
                    Rect::new(16, 458, 220, 90),
                    "My Device",
                    b"Axim",
                    b"71 MB free",
                    Some(44),
                );
                place(
                    f,
                    cx,
                    Rect::new(244, 458, 220, 90),
                    "USB PC",
                    b"DESKTOP-PC",
                    b"In the dock",
                    None,
                );
                kit::focus_ring(f, tall(l, 330));
            }
            Page::Folder | Page::Several | Page::Look => {
                let several = self.page == Page::Several;
                let (n, h) = if several { (6, 378) } else { (7, 428) };
                let step = 56;
                let bits = if several { 0b1_1010 } else { 0 };
                let ring = (!several).then_some(1);
                let look = self.page == Page::Look;
                pane(
                    f,
                    cx,
                    tall(l, h),
                    ("SD card (Juanje)", b"Trips", b"9 here"),
                    &SD[..n],
                    step,
                    bits,
                    ring,
                );
                if look {
                    kit::panel(f, cx, tall(r, h));
                    art(f, "photo4", (204, 153), 252, 128);
                    facts(f, cx, 262, 318, 190);
                } else {
                    pane(
                        f,
                        cx,
                        tall(r, h),
                        ("CF card (Juanje)", b"CF Card", b"7 here"),
                        &CF[..n],
                        step,
                        0,
                        None,
                    );
                }
                if several {
                    let k = Rect::new(16, 508, 448, 40);
                    keys(f, cx, k, &[b"Copy across", b"Move across", b"Rename"], 0);
                }
            }
        }
    }
}

impl Program for Files {
    fn title(&self) -> &'static str {
        "File Explorer"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        match self.page {
            Page::Home => ("Back", "Open"),
            Page::Folder | Page::Look => ("Back", "Open"),
            Page::Several => ("Cancel", "Delete (3)"),
        }
    }
    fn accent(&self) -> Option<Argb> {
        Some(TINT)
    }
    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        kit::set_plain(true);
        let (title, live): (&[u8], &[u8]) = match self.page {
            Page::Home => (b"File Explorer", b"2 cards in, 106 GB free"),
            Page::Folder => (b"Trips", b"SD Card, 9 here, newest first"),
            Page::Several if self.way == b'A' => {
                (b"3 chosen", b"7.6 MB, there is room on the CF Card")
            }
            Page::Several => (b"3 chosen", b"8.6 MB, there is room on the CF Card"),
            Page::Look => (b"Electric Peak.jpg", b"SD Card > Trips, 2 of 9"),
        };
        kit::large_title(f, cx, kit::BAND_TOP, title, live, TINT);
        rp_app::menu::Menu::new().key(f, cx);
        match self.way {
            b'A' => self.stacked(f, cx),
            b'B' => self.sliding(f, cx),
            _ => self.beside(f, cx),
        }
        let tabs: [&[u8]; 3] = match self.way {
            b'A' => [b"Places", b"Folders", b"Search"],
            b'B' => [b"Home", b"Folders", b"Recent"],
            _ => [b"Cards", b"Folders", b"Search"],
        };
        kit::foot_keys(f, cx, &tabs, usize::from(self.page != Page::Home));
    }
    fn event(&mut self, _: Event, _: &Ctx) -> Reply {
        Reply::Nothing
    }
}

/// Every choice's pages in both looks, as PNGs in `target/files-look/`
/// (`tools/mockups/files_sheet.py` lays them out).
#[test]
#[ignore = "draws the look sheet's pages (tools/mockups/files_art.py first)"]
fn file_explorers_choices() {
    let wall = vec![0x80u8; 460_800];
    let mut bad = Vec::new();
    for look in [Appearance::Light, Appearance::Dark] {
        for way in *b"ABC" {
            for page in [Page::Home, Page::Folder, Page::Several, Page::Look] {
                CHECK.with(|c| c.set(None));
                let all = crate::emu::today_screens(&wall, None, &[], true, None, &|s| {
                    s.set_appearance(look);
                    crate::app_mockups::open(s, Files { way, page });
                });
                let name = format!("{}-{page:?}-{look:?}", char::from(way));
                let png = crate::ui_preview::png_rgb(480, 640, &all[0]);
                std::fs::write(folder().join(format!("{name}.png")), png).unwrap();
                for list in [&crate::emu::CLIPPED, &crate::emu::THROUGH] {
                    bad.extend(
                        list.lock()
                            .unwrap()
                            .drain(..)
                            .map(|c| format!("{name}: {c}")),
                    );
                }
            }
        }
    }
    println!("{}", bad.join("\n"));
}
