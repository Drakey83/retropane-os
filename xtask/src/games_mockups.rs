//! R493: the Games page's looks for the owner's pick
//! (docs/design/spb-pages.md). Drawn on the X51v's own wallpaper by the
//! image's 2D renderer code (the shell's previews' home hook, host builds
//! only) with the kit's own pieces: the app frame's band, glass cards, gel
//! keys and the blue glow, so each is what the X51v can draw.
//!
//! Half-Life's icon is shown by the stand-in Games icon: Valve's art never
//! goes into the repository; on the X51v the card shows the game's own,
//! cut from its `game.ico` (`shell/today/src/gameicon.rs`).
//!
//! Iterate, don't imitate (rule 0), the finding per look:
//! - **SPB Shell's smart folder** (its demo video, 36-56 s): a glass
//!   "Games" folder on a page, a row of icons, opened in place to its grid
//!   with a tap; icons and names only (S1, S2).
//! - **Windows Mobile 5:** Start > Programs > Games, a folder window (S3).
//! - **Steam Deck / Big Picture:** last played first with a big Play, its
//!   facts from Steam's servers.
//! - **Ours:** SPB's folder plus a Continue card with the facts the X51v
//!   measures itself (last played, time played, the last run's average
//!   fps, the files' space), offline, with the game's own icon.

use rp_app::kit::{self, DIM, KeyState, TEXT, keep};
use rp_app::{Cmd, Ctx, Frame, Rect};

use crate::app_mockups::Mock;
use crate::classic_mockups::{Bars, bars, icon};

const W: u16 = 480;
const MARGIN: u16 = 16;
const WIDE: u16 = W - 2 * MARGIN;

/// The page's live line: what matters now, measured on the device.
const LIVE: &[u8] = b"Half-Life, played today, 27.1 fps last time";

/// The app frame's band (R469) over a window darkened for reading.
fn frame(f: &mut Frame, cx: &Ctx) {
    f.push(Cmd::Tint {
        r: Rect::new(0, 36, W, 564),
        color: keep(0x5800_0000),
    });
    kit::large_title(f, cx, kit::BAND_TOP, b"Games", LIVE, kit::tint::TASKS);
}

/// The facts of Half-Life the device keeps, as two lines.
fn facts(f: &mut Frame, cx: &Ctx, x: u16, y: u16) {
    kit::text(f, x, y, cx.fonts.ui, DIM, b"Played today, 25 min in all");
    kit::text(
        f,
        x,
        y + 24,
        cx.fonts.ui,
        DIM,
        b"27.1 fps last time, 509 MB",
    );
}

/// A gel key with its word.
fn play_key(f: &mut Frame, cx: &Ctx, r: Rect, on: bool) {
    kit::key(f, cx, r, if on { KeyState::On } else { KeyState::Rest });
    kit::centred(f, r, r.y + r.h / 2 + 7, cx.fonts.ui, TEXT, b"Play");
}

/// SPB's smart folder, ours: a glass folder titled with its count, the
/// games as big icons, filled by itself from `Ports` on the cards.
/// `open`: grown in place to its grid (SPB opened a folder where it
/// stood); closed: one row.
fn folder(f: &mut Frame, cx: &Ctx, r: Rect, open: bool) {
    kit::panel(f, cx, r);
    kit::text(f, r.x + 16, r.y + 26, cx.fonts.label, DIM, b"GAMES  1");
    kit::right(
        f,
        r.right() - 16,
        r.y + 26,
        cx.fonts.label,
        DIM,
        if open { b"CLOSE" } else { b"OPEN" },
    );
    f.push(Cmd::Fill {
        r: Rect::new(r.x + 12, r.y + 36, r.w - 24, 1),
        color: keep(0x40FF_FFFF),
    });
    let cw = (r.w - 24) / 3;
    let tile =
        |k: u16, row: u16| Rect::new(r.x + 12 + k * cw + 4, r.y + 46 + row * 128, cw - 8, 120);
    // Half-Life, in focus (the D-pad's glow).
    let hl = tile(0, 0);
    kit::key(f, cx, hl, KeyState::On);
    icon(f, "Games", 64, hl.x + (hl.w - 64) / 2, hl.y + 12);
    kit::centred(f, hl, hl.y + 104, cx.fonts.ui, TEXT, b"Half-Life");
    // Where the next port's icon will be: said, not hidden.
    let add = tile(1, 0);
    kit::key(f, cx, add, KeyState::Rest);
    icon(f, "Folder", 64, add.x + (add.w - 64) / 2, add.y + 12);
    kit::centred(f, add, add.y + 104, cx.fonts.ui, DIM, b"Add a game");
    if open {
        // The open folder's foot: the game in focus, its facts and Play.
        let foot = Rect::new(r.x + 12, r.bottom() - 108, r.w - 24, 96);
        f.push(Cmd::Fill {
            r: Rect::new(foot.x, foot.y - 6, foot.w, 1),
            color: keep(0x40FF_FFFF),
        });
        f.text(foot.x + 4, foot.y + 26, cx.fonts.title, TEXT, b"Half-Life");
        facts(f, cx, foot.x + 4, foot.y + 54);
        play_key(
            f,
            cx,
            Rect::new(foot.right() - 120, foot.y + 40, 116, 44),
            true,
        );
    }
}

/// The last played game, large: the page's first thing (ours: the
/// device's own facts; SPB had none).
fn continue_card(f: &mut Frame, cx: &Ctx, r: Rect) {
    kit::panel(f, cx, r);
    kit::text(f, r.x + 16, r.y + 26, cx.fonts.label, DIM, b"CONTINUE");
    icon(f, "Games", 64, r.x + 16, r.y + 40);
    f.text(r.x + 96, r.y + 70, cx.fonts.title, TEXT, b"Half-Life");
    facts(f, cx, r.x + 96, r.y + 96);
    play_key(
        f,
        cx,
        Rect::new(r.right() - 132, r.bottom() - 56, 116, 44),
        false,
    );
}

/// S1: the Games page on the ring (a page as SPB's Media or
/// Communication were): the last played large, the Games folder closed.
fn page(f: &mut Frame, cx: &Ctx) {
    frame(f, cx);
    let top = kit::CONTENT.y;
    continue_card(f, cx, Rect::new(MARGIN, top, WIDE, 168));
    folder(f, cx, Rect::new(MARGIN, top + 180, WIDE, 184), false);
}

/// S2: the folder opened in place over the dimmed page, its grid and the
/// game in focus with Play.
fn opened(f: &mut Frame, cx: &Ctx) {
    frame(f, cx);
    f.push(Cmd::Tint {
        r: Rect::new(0, 36, W, 564),
        color: keep(0x7000_0000),
    });
    folder(
        f,
        cx,
        Rect::new(MARGIN, kit::CONTENT.y - 40, WIDE, 470),
        true,
    );
}

/// S3: Classic: Windows Mobile 5's Programs > Games folder, at stylus
/// scale, in Classic's bars: the folder's icons with their names, the
/// focused game's facts in a line at its foot.
fn classic_folder(f: &mut Frame, cx: &Ctx) {
    f.push(Cmd::Tint {
        r: Rect::new(0, 36, W, 564),
        color: keep(0x6000_0000),
    });
    let r = Rect::new(8, 44, W - 16, 548);
    kit::panel(f, cx, r);
    icon(f, "Folder", 32, r.x + 12, r.y + 10);
    f.text(r.x + 54, r.y + 34, cx.fonts.ui, TEXT, b"Programs  >  Games");
    f.push(Cmd::Fill {
        r: Rect::new(r.x + 8, r.y + 50, r.w - 16, 1),
        color: keep(0x40FF_FFFF),
    });
    let cell = |k: u16| Rect::new(r.x + 8 + k * 112, r.y + 60, 108, 100);
    let hl = cell(0);
    kit::key(f, cx, hl, KeyState::On);
    icon(f, "Games", 48, hl.x + 30, hl.y + 10);
    kit::centred(f, hl, hl.y + 84, cx.fonts.ui, TEXT, b"Half-Life");
    let add = cell(1);
    icon(f, "Folder", 48, add.x + 30, add.y + 10);
    kit::centred(f, add, add.y + 84, cx.fonts.ui, DIM, b"Add a game");
    let foot = Rect::new(r.x + 8, r.bottom() - 64, r.w - 16, 56);
    f.push(Cmd::Fill {
        r: Rect::new(foot.x, foot.y, foot.w, 1),
        color: keep(0x40FF_FFFF),
    });
    kit::text(
        f,
        foot.x + 6,
        foot.y + 24,
        cx.fonts.ui,
        TEXT,
        b"Half-Life: played today, 25 min",
    );
    kit::text(
        f,
        foot.x + 6,
        foot.y + 48,
        cx.fonts.ui,
        DIM,
        b"27.1 fps last time, 509 MB on the card",
    );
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

/// A concept: its name, what it shows, how it draws.
type Look = (&'static str, &'static str, fn(&mut Frame, &Ctx));

/// Every Games page look, light and dark.
pub fn mocks() -> Vec<Mock> {
    let looks: [Look; 3] = [
        (
            "games-s1-page",
            "Games S1: the Games page on the ring: the last played large, SPB's Games folder closed",
            page,
        ),
        (
            "games-s2-opened",
            "Games S2: the Games folder opened in place (SPB's smart folder), the game in focus and Play",
            opened,
        ),
        (
            "games-s3-classic",
            "Games S3: Classic, WM5's Programs > Games folder at stylus scale",
            classic_folder,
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
