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
//! - **Windows Mobile 5 / SPB Mobile Shell:** the Games folder, icons and
//!   names only (G2 keeps SPB's three-across grid and adds the facts).
//! - **Steam Deck / Big Picture:** a page per game, its art, last played,
//!   play time, a big Play button, all from Steam's servers (G1 and G3).
//! - **Ours:** the facts the X51v measures itself (last played, time
//!   played, the last run's average fps, the files' space), offline, with
//!   the game's own icon; a game whose files are missing still shown.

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

/// The "add a game" card: where a port's files go.
fn add_card(f: &mut Frame, cx: &Ctx, r: Rect) {
    kit::panel(f, cx, r);
    icon(f, "Folder", 48, r.x + 16, r.y + (r.h - 48) / 2);
    kit::text(f, r.x + 80, r.y + 32, cx.fonts.ui, TEXT, b"Add a game");
    kit::text(
        f,
        r.x + 80,
        r.y + 56,
        cx.fonts.ui,
        DIM,
        b"Its files go in Ports on the card",
    );
}

/// G1: a glass card per game, its icon at 64 px, the facts, a Play key.
fn cards_body(f: &mut Frame, cx: &Ctx) {
    frame(f, cx);
    let card = Rect::new(MARGIN, kit::CONTENT.y, WIDE, 150);
    kit::panel(f, cx, card);
    // The focus: the D-pad's ring on the card.
    f.push(Cmd::Outline {
        r: card,
        color: keep(0xFF6C_B4FF),
    });
    icon(f, "Games", 64, card.x + 16, card.y + 18);
    f.text(card.x + 96, card.y + 48, cx.fonts.title, TEXT, b"Half-Life");
    facts(f, cx, card.x + 96, card.y + 78);
    play_key(
        f,
        cx,
        Rect::new(card.right() - 132, card.y + 98, 116, 40),
        true,
    );
    add_card(f, cx, Rect::new(MARGIN, card.bottom() + 12, WIDE, 88));
}

fn cards(f: &mut Frame, cx: &Ctx) {
    cards_body(f, cx);
}

/// G2: SPB's launcher grid, three across, the focused game's facts in a
/// strip at the foot.
fn grid(f: &mut Frame, cx: &Ctx) {
    frame(f, cx);
    let cw = WIDE / 3;
    let tile = |k: u16| Rect::new(MARGIN + k * cw + 4, kit::CONTENT.y, cw - 8, 132);
    let hl = tile(0);
    kit::key(f, cx, hl, KeyState::On);
    icon(f, "Games", 64, hl.x + (hl.w - 64) / 2, hl.y + 16);
    kit::centred(f, hl, hl.y + 112, cx.fonts.ui, TEXT, b"Half-Life");
    let add = tile(1);
    kit::key(f, cx, add, KeyState::Rest);
    icon(f, "Folder", 64, add.x + (add.w - 64) / 2, add.y + 16);
    kit::centred(f, add, add.y + 112, cx.fonts.ui, DIM, b"Add a game");
    let strip = Rect::new(MARGIN, kit::FOOT.y - 8 - 96, WIDE, 96);
    kit::panel(f, cx, strip);
    kit::text(
        f,
        strip.x + 16,
        strip.y + 30,
        cx.fonts.ui,
        TEXT,
        b"Half-Life",
    );
    facts(f, cx, strip.x + 16, strip.y + 56);
}

/// G3: the last played game large with Play, the rest as grouped rows.
fn hero(f: &mut Frame, cx: &Ctx) {
    frame(f, cx);
    let h = Rect::new(MARGIN, kit::CONTENT.y, WIDE, 220);
    kit::panel(f, cx, h);
    kit::text(f, h.x + 16, h.y + 26, cx.fonts.label, DIM, b"LAST PLAYED");
    icon(f, "Games", 64, h.x + 16, h.y + 40);
    f.text(h.x + 96, h.y + 76, cx.fonts.title, TEXT, b"Half-Life");
    facts(f, cx, h.x + 96, h.y + 104);
    play_key(
        f,
        cx,
        Rect::new(h.x + 16, h.bottom() - 60, h.w - 32, 44),
        true,
    );
    let g = kit::group(f, cx, MARGIN, h.bottom() + 12, WIDE, 2, 0);
    let row = |k: u16| Rect::new(g.x, g.y + 4 + k * kit::ROW, g.w, kit::ROW);
    kit::row_words(
        f,
        cx,
        row(0),
        0,
        b"Add a game",
        b"Its files go in Ports on the card",
        b"",
        DIM,
    );
    kit::row_words(
        f,
        cx,
        row(1),
        0,
        b"Controls",
        b"The D-pad, the keys and touch in games",
        b"",
        DIM,
    );
}

/// The chosen look under Classic: its bars, opened from the Games icon.
fn classic(f: &mut Frame, cx: &Ctx) {
    cards_body(f, cx);
    // B4: blue glass in the light look, black in the dark.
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
    let looks: [Look; 4] = [
        (
            "games-g1-cards",
            "Games G1: a glass card per game, its facts and Play",
            cards,
        ),
        (
            "games-g2-grid",
            "Games G2: SPB's launcher grid, the focused game's facts at the foot",
            grid,
        ),
        (
            "games-g3-hero",
            "Games G3: the last played large, the rest as grouped rows",
            hero,
        ),
        (
            "games-classic",
            "Games under Classic (G1 in Classic's bars: blue light, black dark)",
            classic,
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
