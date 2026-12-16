//! R664 and R665 (community questions the owner took up, 2026-12-09): the
//! task switcher with its carousel off, and where Today-screen plug-ins go.
//! Drawn on the X51v's own wallpaper by the image's 2D renderer code (the
//! shell's previews' home hook, host builds only) with the kit's own
//! pieces: glass panels, gel keys and the blue glow, so each is what the
//! X51v can draw. A program's picture in the switcher is a stand-in here
//! (its icon, name and a few lines); on the X51v it is the program's last
//! frame, scaled by the 2700G as the carousel's cards are.
//!
//! Iterate, don't imitate (rule 0), the finding per part:
//! - **Windows Mobile 5:** Settings > Memory > Running Programs, a list
//!   with Activate, Stop and Stop All; no pictures. Third-party Today
//!   plug-ins are DLLs that draw their own row on the Today screen, set on
//!   and off and ordered in Settings > Today > Items.
//! - **Windows XP / 7:** Alt+Tab's row of icons (7: of live thumbnails);
//!   Vista's Flip 3D, the stack, could be turned off for the row.
//! - **iOS / Android:** a stack or grid of the programs' last screens,
//!   swipe one away to close; Android's widgets, resizable cards on the
//!   home pages.
//! - **Ours:** the carousel's look stays the default and a plain switcher
//!   is one setting away (as Windows let Flip 3D go), the list showing what
//!   each program is doing (WM's list gave only names) and the grid the
//!   programs' own last frames; every choice walked by the D-pad and the
//!   stylus alike. Legacy WM plug-ins run in the compatibility layer and
//!   draw their own row as they always did, framed so they sit with our
//!   cards in Modern and as rows in Classic; our own plug-ins are cards
//!   that follow the look, light and dark.

use rp_app::kit::{self, DIM, KeyState, TEXT, keep};
use rp_app::{Cmd, Ctx, Frame, Rect};

use crate::app_mockups::Mock;
use crate::classic_mockups::{Bars, bars, icon};

const W: u16 = 480;
const MARGIN: u16 = 16;
const WIDE: u16 = W - 2 * MARGIN;

/// A running program: its icon, name, what it is doing, and a few of its
/// screen's lines (the stand-in picture's).
type Running = (
    &'static str,
    &'static [u8],
    &'static [u8],
    [&'static [u8]; 4],
);

/// The four programs running in every switcher mock-up.
const RUNNING: [Running; 4] = [
    (
        "Calendar",
        b"Calendar",
        b"Agenda: Lunch with Sam, 12:30 PM",
        [
            b"9:00 AM  Stand-up",
            b"12:30 PM  Lunch with Sam",
            b"3:00 PM  Dentist",
            b"6:00 PM  Soccer practice",
        ],
    ),
    (
        "Contacts",
        b"Contacts",
        b"Ada Lovelace",
        [
            b"Ada Lovelace",
            b"Mobile  (206) 555-0147",
            b"Work  (206) 555-0110",
            b"ada@example.com",
        ],
    ),
    (
        "Notes",
        b"Notes",
        b"Shopping list, edited 2 min ago",
        [
            b"Shopping list",
            b"Milk, eggs, bread",
            b"Coffee filters",
            b"AA batteries",
        ],
    ),
    (
        "Weather",
        b"Weather",
        b"Seattle, rain at 3 PM",
        [
            b"Seattle",
            b"Partly cloudy",
            b"Rain at 3 PM",
            b"Tomorrow: showers",
        ],
    ),
];

/// The window darkened for reading, under the status bar.
fn dim(f: &mut Frame, alpha: u32) {
    f.push(Cmd::Tint {
        r: Rect::new(0, 36, W, 564),
        color: keep(alpha << 24),
    });
}

/// A program's picture, stand-in: its icon and name on a glass card, with
/// a few of its lines (on the X51v: its last frame, scaled).
fn thumb(f: &mut Frame, cx: &Ctx, r: Rect, p: Running) {
    kit::panel(f, cx, r);
    icon(f, p.0, 24, r.x + 8, r.y + 8);
    kit::text(f, r.x + 40, r.y + 26, cx.fonts.label, TEXT, p.1);
    f.push(Cmd::Fill {
        r: Rect::new(r.x + 8, r.y + 40, r.w - 16, 1),
        color: keep(0x40FF_FFFF),
    });
    let mut y = r.y + 66;
    for line in p.3 {
        if y + 4 > r.bottom() {
            break;
        }
        kit::text(f, r.x + 12, y, cx.fonts.label, DIM, line);
        y += 24;
    }
}

/// The glow around a focused rectangle (the D-pad's focus).
fn glow(f: &mut Frame, cx: &Ctx, r: Rect) {
    kit::key(
        f,
        cx,
        Rect::new(r.x - 4, r.y - 4, r.w + 8, r.h + 8),
        KeyState::On,
    );
}

/// The switcher's foot: Close all, and how to leave.
fn foot(f: &mut Frame, cx: &Ctx) {
    let r = Rect::new(MARGIN, 540, 150, 44);
    kit::key(f, cx, r, KeyState::Rest);
    kit::centred(f, r, r.y + 29, cx.fonts.ui, TEXT, b"Close all");
}

/// A: Modern's card stack as designed (W5): the programs' pictures fanned
/// on the ring, the front one in the glow.
fn cards(f: &mut Frame, cx: &Ctx) {
    dim(f, 0x60);
    for k in 0..4u16 {
        let w = 230 + k * 30;
        let h = (w * 4 / 3).min(430 - k * 28);
        let r = Rect::new((W - w) / 2, 52 + k * 28, w, h);
        if k == 3 {
            glow(f, cx, r);
        }
        thumb(f, cx, r, RUNNING[3 - k as usize]);
    }
    foot(f, cx);
}

/// B: the plain list (R664's setting): one glass row per program, what it
/// is doing under its name, a close key on each; the first in the glow.
fn list(f: &mut Frame, cx: &Ctx) {
    dim(f, 0x70);
    kit::text(f, MARGIN, 72, cx.fonts.title, TEXT, b"Running programs");
    for (k, p) in RUNNING.iter().enumerate() {
        let r = Rect::new(MARGIN, 92 + k as u16 * 84, WIDE, 76);
        if k == 0 {
            glow(f, cx, r);
        }
        kit::panel(f, cx, r);
        icon(f, p.0, 48, r.x + 12, r.y + 14);
        f.text(r.x + 74, r.y + 32, cx.fonts.ui, TEXT, p.1);
        kit::text(f, r.x + 74, r.y + 58, cx.fonts.label, DIM, p.2);
        let x = Rect::new(r.right() - 52, r.y + 16, 44, 44);
        kit::key(f, cx, x, KeyState::Rest);
        kit::centred(f, x, x.y + 30, cx.fonts.ui, TEXT, b"X");
    }
    foot(f, cx);
}

/// C: the plain grid (R664's setting): the programs' pictures two by two,
/// names under them; the first in the glow.
fn grid(f: &mut Frame, cx: &Ctx) {
    dim(f, 0x70);
    kit::text(f, MARGIN, 72, cx.fonts.title, TEXT, b"Running programs");
    let (cw, ch) = (212u16, 200u16);
    for (k, p) in RUNNING.iter().enumerate() {
        let (c, row) = (k as u16 % 2, k as u16 / 2);
        let r = Rect::new(MARGIN + 8 + c * (cw + 24), 96 + row * (ch + 22), cw, ch);
        if k == 0 {
            glow(f, cx, r);
        }
        thumb(f, cx, r, *p);
    }
    foot(f, cx);
}

/// D: Classic's Running Programs (C10, voted): the same list in Classic's
/// bars, at stylus scale, with Stop and Stop All as WM5 had them.
fn classic(f: &mut Frame, cx: &Ctx) {
    dim(f, 0x60);
    let r = Rect::new(8, 44, W - 16, 548);
    kit::panel(f, cx, r);
    icon(f, "Programs", 32, r.x + 12, r.y + 10);
    f.text(r.x + 54, r.y + 34, cx.fonts.ui, TEXT, b"Running Programs");
    f.push(Cmd::Fill {
        r: Rect::new(r.x + 8, r.y + 50, r.w - 16, 1),
        color: keep(0x40FF_FFFF),
    });
    for (k, p) in RUNNING.iter().enumerate() {
        let row = Rect::new(r.x + 8, r.y + 58 + k as u16 * 56, r.w - 16, 52);
        if k == 0 {
            kit::key(f, cx, row, KeyState::On);
        }
        icon(f, p.0, 32, row.x + 8, row.y + 10);
        kit::text(f, row.x + 50, row.y + 22, cx.fonts.ui, TEXT, p.1);
        kit::text(f, row.x + 50, row.y + 44, cx.fonts.label, DIM, p.2);
    }
    let keys: [&[u8]; 3] = [b"Activate", b"Stop", b"Stop All"];
    for (k, w) in keys.iter().enumerate() {
        let b = Rect::new(r.x + 12 + k as u16 * 150, r.bottom() - 60, 138, 44);
        kit::key(f, cx, b, KeyState::Rest);
        kit::centred(f, b, b.y + 29, cx.fonts.ui, TEXT, w);
    }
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

/// E: the setting itself, in Settings > Home: the switcher's three looks
/// as chips, the carousel first (the default).
fn setting(f: &mut Frame, cx: &Ctx) {
    dim(f, 0x58);
    kit::large_title(f, cx, kit::BAND_TOP, b"Home", b"", kit::tint::TASKS);
    let top = kit::CONTENT.y;
    let r = Rect::new(MARGIN, top, WIDE, 150);
    kit::panel(f, cx, r);
    f.text(r.x + 16, r.y + 32, cx.fonts.ui, TEXT, b"Switching programs");
    kit::text(
        f,
        r.x + 16,
        r.y + 56,
        cx.fonts.label,
        DIM,
        b"What the clock in the status bar opens",
    );
    kit::chips(
        f,
        cx,
        Rect::new(r.x + 12, r.y + 80, r.w - 24, 52),
        &[b"Cards", b"List", b"Grid"],
        0,
        kit::tint::TASKS,
    );
    let r2 = Rect::new(MARGIN, top + 166, WIDE, 96);
    kit::panel(f, cx, r2);
    f.text(
        r2.x + 16,
        r2.y + 32,
        cx.fonts.ui,
        TEXT,
        b"The carousel on Today",
    );
    kit::text(
        f,
        r2.x + 16,
        r2.y + 58,
        cx.fonts.label,
        DIM,
        b"Off: a swipe across Today turns the page flat",
    );
    let sw = Rect::new(r2.right() - 92, r2.y + 26, 76, 40);
    kit::key(f, cx, sw, KeyState::On);
    kit::centred(f, sw, sw.y + 27, cx.fonts.ui, TEXT, b"On");
}

/// Today's top, as Modern draws it (the hero's time and place).
fn today_top(f: &mut Frame, cx: &Ctx) {
    dim(f, 0x30);
    f.text(MARGIN, 104, cx.fonts.title, TEXT, b"12:15 PM");
    kit::text(
        f,
        MARGIN,
        130,
        cx.fonts.ui,
        DIM,
        b"Monday, January 1, Seattle",
    );
}

/// A legacy WM Today plug-in's own drawing (a battery and memory row, as
/// many shipped): white, Tahoma-sized, its own icon; we draw only what it
/// drew.
fn legacy_row(f: &mut Frame, cx: &Ctx, r: Rect, framed: bool) {
    f.push(Cmd::Fill {
        r,
        color: keep(if framed { 0xF0FF_FFFF } else { 0xFFFF_FFFF }),
    });
    f.push(Cmd::Fill {
        r: Rect::new(r.x + 6, r.y + 8, 16, 16),
        color: keep(0xFF2E_8B57),
    });
    kit::text(
        f,
        r.x + 30,
        r.y + 22,
        cx.fonts.label,
        keep(0xFF00_0000),
        b"Battery: 87%   Memory: 31 MB free",
    );
}

/// A: Modern: our own plug-in as a card in the look, and a legacy WM
/// plug-in's own row framed as a card beside it, labelled as one.
fn plugins_modern(f: &mut Frame, cx: &Ctx) {
    today_top(f, cx);
    let r = Rect::new(MARGIN, 160, WIDE, 104);
    kit::panel(f, cx, r);
    kit::text(f, r.x + 16, r.y + 26, cx.fonts.label, DIM, b"NEXT ALARM");
    icon(f, "Clock & Alarms", 48, r.x + 16, r.y + 38);
    f.text(r.x + 76, r.y + 70, cx.fonts.title, TEXT, b"6:30 AM");
    kit::text(f, r.x + 196, r.y + 70, cx.fonts.ui, DIM, b"tomorrow");
    let l = Rect::new(MARGIN, 280, WIDE, 96);
    kit::panel(f, cx, l);
    kit::text(
        f,
        l.x + 16,
        l.y + 26,
        cx.fonts.label,
        DIM,
        b"WINDOWS MOBILE PLUG-IN",
    );
    legacy_row(f, cx, Rect::new(l.x + 12, l.y + 46, l.w - 24, 32), true);
    let e = Rect::new(MARGIN, 400, WIDE, 64);
    kit::key(f, cx, e, KeyState::Rest);
    kit::centred(f, e, e.y + 40, cx.fonts.ui, TEXT, b"Edit Today's cards");
}

/// B: Classic: WM5's Today rows: the date, our plug-ins as rows, and the
/// legacy plug-in's row as it always drew, in Classic's bars.
fn plugins_classic(f: &mut Frame, cx: &Ctx) {
    dim(f, 0x40);
    let rows: [(&str, &[u8]); 4] = [
        ("Today", b"Monday, January 1, 2027"),
        ("Inbox", b"No unread messages"),
        ("Tasks", b"2 active tasks"),
        ("Calendar", b"Lunch with Sam  12:30 PM"),
    ];
    for (k, (i, t)) in rows.iter().enumerate() {
        let y = 52 + k as u16 * 44;
        if k == 0 {
            kit::key(f, cx, Rect::new(4, y - 2, W - 8, 42), KeyState::On);
        }
        icon(f, i, 32, 12, y + 2);
        kit::text(f, 54, y + 26, cx.fonts.ui, TEXT, t);
    }
    legacy_row(f, cx, Rect::new(4, 52 + 4 * 44, W - 8, 32), false);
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

/// C: choosing and ordering them, as WM's Settings > Today > Items did,
/// in both looks: ours and legacy plug-ins in one list.
fn plugins_items(f: &mut Frame, cx: &Ctx) {
    dim(f, 0x58);
    kit::large_title(
        f,
        cx,
        kit::BAND_TOP,
        b"Today's cards",
        b"",
        kit::tint::TASKS,
    );
    let items: [(&[u8], &[u8], bool); 5] = [
        (b"Weather", b"RetroPane", true),
        (b"Next alarm", b"RetroPane", true),
        (b"Agenda", b"RetroPane", true),
        (b"Battery & memory", b"Windows Mobile plug-in", true),
        (b"Tasks", b"RetroPane", false),
    ];
    let top = kit::CONTENT.y;
    for (k, (name, from, on)) in items.iter().enumerate() {
        let r = Rect::new(MARGIN, top + k as u16 * 66, WIDE, 58);
        if k == 3 {
            glow(f, cx, r);
        }
        kit::panel(f, cx, r);
        let c = Rect::new(r.x + 12, r.y + 12, 34, 34);
        kit::key(f, cx, c, if *on { KeyState::On } else { KeyState::Rest });
        if *on {
            kit::centred(f, c, c.y + 25, cx.fonts.ui, TEXT, b"v");
        }
        kit::text(f, r.x + 60, r.y + 26, cx.fonts.ui, TEXT, name);
        kit::text(f, r.x + 60, r.y + 48, cx.fonts.label, DIM, from);
        for (j, w) in [b"Up", b"Dn"].iter().enumerate() {
            let b = Rect::new(r.right() - 108 + j as u16 * 52, r.y + 9, 44, 40);
            kit::key(f, cx, b, KeyState::Rest);
            kit::centred(f, b, b.y + 27, cx.fonts.label, TEXT, *w);
        }
    }
}

/// A concept: its name, what it shows, how it draws.
type Look = (&'static str, &'static str, fn(&mut Frame, &Ctx));

/// An app to be open: nothing of it shows.
struct Plain;
impl rp_app::Program for Plain {
    fn title(&self) -> &'static str {
        ""
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("", "")
    }
    fn draw(&mut self, _: &mut Frame, _: &Ctx) {}
    fn event(&mut self, _: rp_app::Event, _: &Ctx) -> rp_app::Reply {
        rp_app::Reply::Nothing
    }
    fn reopen(&mut self, _: u8) -> bool {
        true
    }
}

/// `open` apps opened in turn and left, then the pull-down.
fn opened(s: &mut rp_shell::Shell, open: &[u8]) {
    s.use_programs(true);
    s.use_recorder(true);
    for &n in open {
        s.open_program_n(n, Box::leak(Box::new(Plain)));
        s.settle();
        s.input(rp_shell::Input::Key(rp_shell::Key::Home));
        s.settle();
    }
    tap(s, rp_shell::shade::BAR);
}

fn tap(s: &mut rp_shell::Shell, r: Rect) {
    let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
    s.input(rp_shell::Input::PenDown { x, y });
    s.input(rp_shell::Input::PenUp { x, y });
}

/// The switcher as built (R479): the pull-down's row over Today, and
/// Classic's list, from the real shell and desktop.
fn built() -> Vec<Mock> {
    let mut all = Vec::new();
    for (name, dark, open) in [
        ("r479-pulldown", false, &[0u8, 2, 3][..]),
        ("r479-pulldown-dark", true, &[0, 2, 3]),
    ] {
        all.push(Mock {
            name,
            what: "The pull-down's OPEN APPS row, with the D-pad's focus on it",
            prepare: Box::new(move |s| {
                if dark {
                    s.set_appearance(rp_weather::settings::Appearance::Dark);
                }
                opened(s, open);
                for _ in 0..2 {
                    s.input(rp_shell::Input::Key(rp_shell::Key::Down));
                }
            }),
        });
    }
    for (name, dark, open) in [
        ("r479-classic", false, &[0u8, 2, 3, 8][..]),
        ("r479-classic-dark", true, &[0, 2, 3, 8]),
        ("r479-classic-all", false, &[0, 1, 2, 3, 4, 5, 7, 8]),
    ] {
        all.push(Mock {
            name,
            what: "Classic's Running Programs, from the real desktop",
            prepare: Box::new(move |s| {
                crate::classic_mockups::built_desk(s, dark, "", &[]);
                opened(s, open);
                tap(s, rp_shell::shade::apps_key(true));
            }),
        });
    }
    all
}

/// Every R664 and R665 look, light and dark.
pub fn mocks() -> Vec<Mock> {
    let looks: [Look; 8] = [
        (
            "r664-a-cards",
            "R664 A: Modern's card stack as designed (W5), the default",
            cards,
        ),
        (
            "r664-b-list",
            "R664 B: the plain list, one setting away: each program's name and what it is doing, a close key",
            list,
        ),
        (
            "r664-c-grid",
            "R664 C: the plain grid, one setting away: the programs' last frames two by two",
            grid,
        ),
        (
            "r664-d-classic",
            "R664 D: Classic's Running Programs (C10, voted), WM5's Activate, Stop, Stop All",
            classic,
        ),
        (
            "r664-e-setting",
            "R664 E: the setting in Settings > Home: Cards, List or Grid, and the carousel on Today on or off",
            setting,
        ),
        (
            "r665-a-modern",
            "R665 A: Modern's Today: our plug-in a card, a WM plug-in's own row framed as a card and labelled",
            plugins_modern,
        ),
        (
            "r665-b-classic",
            "R665 B: Classic's Today: WM5's rows, the WM plug-in's row as it always drew",
            plugins_classic,
        ),
        (
            "r665-c-items",
            "R665 C: choosing and ordering Today's cards, ours and WM plug-ins in one list (WM's Today > Items)",
            plugins_items,
        ),
    ];
    let mut all = built();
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
