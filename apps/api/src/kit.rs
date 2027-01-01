//! The shared app kit (design-language.md version 2): every look an app
//! needs is one call here, so five apps keep one look.
//!
//! Everything is drawn with the renderer's own commands: panels from their
//! pre-made art, colour as fills inside them, round things (avatars, the
//! tick, dots) as pictures painted once into the picture store and then
//! only placed. Nothing paints pixels per frame.

use rp_draw::look::theme;
use rp_draw::pics::{Pic, Pics};
use rp_draw::{Argb, Cmd, Font, Frame, PanelArt, Rect};

use crate::{Ctx, MARGIN, W, WIDE};

// R663 (community feedback the user adopted 2026-12-09): no decorative
// accent bars, and no line under a title that only restates it. On by
// default since approval (2026-12-10, R675), on the X51v too; the PC
// still switches it off to draw the mock-ups' "before".
//
// Per thread on the PC (the `pc` feature): a process-wide flag let one
// test's "before" mock-up change the frames another test drew at the
// same moment (conformance's warm-against-fresh hashes, the tagline and
// glass checks failed only when run in parallel, 2026-12-14).
#[cfg(feature = "pc")]
std::thread_local! {
    static PLAIN: core::cell::Cell<bool> = const { core::cell::Cell::new(true) };
}

/// R663's plain look on or off for this thread (the mock-ups'
/// before/after, PC only; the device's is always on).
pub fn set_plain(on: bool) {
    #[cfg(feature = "pc")]
    PLAIN.with(|p| p.set(on));
    #[cfg(not(feature = "pc"))]
    let _ = on;
}

/// R809's more-below key (the pick B): what comes next, `words`, and an
/// arrow, on glass under a list's last whole row `end`.
#[inline(never)]
pub fn more_key(f: &mut Frame, cx: &Ctx, win: Rect, end: u16, words: &[u8]) -> Rect {
    let font = cx.fonts.label;
    let mut n = words.len();
    while n > 1 && font.width(&words[..n]) > 260 {
        n -= 1;
    }
    let words = words[..n].trim_ascii_end();
    let w = font.width(words) + 56;
    let r = Rect::new(win.x + win.w.saturating_sub(w) / 2, end + 2, w, 30);
    key(f, cx, r, KeyState::Rest);
    text(f, r.x + 14, r.y + 20, font, TEXT, words);
    arrow(f, r.right() - 20, r.y + 12, true, TEXT);
    r
}

/// A grouped card's row lit (pressed, focused, the one playing): its key 8
/// px in from the card's sides (with the 4 above the first row, the corner's
/// 12), so in the first and last rows it lies on
/// the card's glass and not over its round corners. Over a corner the list
/// left the 3D core for the 2D path as long as the row was lit
/// (`rp_draw::on_glass`, R702: Music's lists while its song was the first).
pub fn row_key(f: &mut Frame, cx: &Ctx, r: Rect, st: KeyState) {
    key(
        f,
        cx,
        Rect::new(r.x + 8, r.y, r.w.saturating_sub(16), r.h),
        st,
    );
}

/// The arrow that says there is more: 18 px wide about `x`, its top at
/// `y`; down for what opens, up for what closes.
pub fn arrow(f: &mut Frame, x: u16, y: u16, down: bool, color: Argb) {
    // (a step's two columns are one tint: the frame holds 256 commands)
    for k in 0..5u16 {
        let dy = if down { k } else { 4 - k };
        let w = if k < 4 { 3 } else { 2 };
        for x in [x - 9 + 2 * k, x + 10 - w - 2 * k] {
            f.push(Cmd::Tint {
                r: Rect::new(x, y + dy, w, 3),
                color,
            });
        }
    }
}

/// Whether R663's plain look is on: no title bar, no app-tinted cards.
#[must_use]
pub fn plain() -> bool {
    #[cfg(feature = "pc")]
    return PLAIN.with(core::cell::Cell::get);
    #[cfg(not(feature = "pc"))]
    true
}

/// Text.
pub const TEXT: Argb = theme(0xFFF0_F2F4);
/// Secondary text: labels, hints, times.
pub const DIM: Argb = theme(0xFFCC_D3DA);
/// The system accent: focus, the caret.
pub const FOCUS: Argb = theme(0xFF7F_D0FF);
/// Done, a ticked box.
pub const DONE: Argb = theme(0xFF81_C08B);
/// What a softkey that deletes says once pressed: it asks once more.
pub const TAP_AGAIN: &str = "Tap again";

/// Whether a softkey's word deletes ("Delete 2", and its question): it is
/// in red (R692, design pick A).
#[must_use]
pub fn deletes(word: &str) -> bool {
    word == TAP_AGAIN || word.starts_with("Delete ")
}

/// Late, delete.
pub const LATE: Argb = theme(0xFFD9_9086);
/// Warning.
pub const AMBER: Argb = theme(0xFFD2_B37B);

/// The app tints (design-language.md "App tints").
pub mod tint {
    use super::{Argb, theme};
    /// Calendar.
    pub const CALENDAR: Argb = theme(0xFFD9_907E);
    /// Contacts.
    pub const CONTACTS: Argb = theme(0xFF74_B1A7);
    /// Tasks.
    pub const TASKS: Argb = theme(0xFF74_9DD3);
    /// Notes.
    pub const NOTES: Argb = theme(0xFFD2_B37B);
    /// The calculator's operators.
    pub const CALCULATOR: Argb = theme(0xFFD6_A270);
    /// Weather (the shell's own app): the sky.
    pub const WEATHER: Argb = theme(0xFF7A_ADD3);
    /// File Explorer: its glass folders' teal.
    pub const FILES: Argb = CONTACTS;
}

/// Every accent's light-look twins, (dark look, fill, text): its hue and
/// chroma kept in OKLCH, darkened until it reads on the light glass at
/// its darkest, 3:1 for a fill (a bar, a dot) and 4.5:1 for text. Written
/// by `tools/shell-assets/accents.py`, never by hand.
pub const LIGHT_TWINS: [(Argb, Argb, Argb); 17] = [
    (theme(0xFF81_C08B), theme(0xFF10_5223), theme(0xFF00_3310)),
    (theme(0xFFD9_9086), theme(0xFF73_342D), theme(0xFF54_1713)),
    (theme(0xFFD2_B37B), theme(0xFF5C_4100), theme(0xFF3C_2902)),
    (theme(0xFFD9_907E), theme(0xFF73_3425), theme(0xFF53_1708)),
    (theme(0xFF74_B1A7), theme(0xFF0C_5048), theme(0xFF00_322D)),
    (theme(0xFF74_9DD3), theme(0xFF22_4777), theme(0xFF05_2C5A)),
    (theme(0xFFD6_A270), theme(0xFF68_3C03), theme(0xFF44_2501)),
    (theme(0xFFA0_C07E), theme(0xFF33_4E0A), theme(0xFF1E_3201)),
    (theme(0xFF7A_ADD3), theme(0xFF18_4B6C), theme(0xFF01_2F4A)),
    (theme(0xFF78_86CD), theme(0xFF38_4182), theme(0xFF1F_2462)),
    (theme(0xFFA7_8ED4), theme(0xFF52_3A78), theme(0xFF38_1E5A)),
    (theme(0xFFD9_8BA6), theme(0xFF73_2F4A), theme(0xFF53_112F)),
    (theme(0xFF79_A6D5), theme(0xFF1E_4972), theme(0xFF00_2C52)),
    (theme(0xFFD5_A275), theme(0xFF69_3D0C), theme(0xFF44_2300)),
    (theme(0xFFA8_CEEC), theme(0xFF28_4A63), theme(0xFF0C_2F47)),
    (theme(0xFF76_94BB), theme(0xFF2D_486B), theme(0xFF13_2D4D)),
    (theme(0xFFCC_AA7E), theme(0xFF5E_4115), theme(0xFF40_2700)),
];

/// [`LIGHT_TWINS`] for the window's white glass (design-language.md
/// version 3): the same rule against a far lighter glass, so an accent
/// keeps its colour there. Written by `tools/shell-assets/accents.py`.
pub const WINDOW_TWINS: [(Argb, Argb, Argb); 17] = [
    (theme(0xFF81_C08B), theme(0xFF55_9260), theme(0xFF37_7444)),
    (theme(0xFFD9_9086), theme(0xFFB8_7268), theme(0xFF99_564E)),
    (theme(0xFFD2_B37B), theme(0xFF9E_8049), theme(0xFF81_642D)),
    (theme(0xFFD9_907E), theme(0xFFB9_7362), theme(0xFF99_5646)),
    (theme(0xFF74_B1A7), theme(0xFF53_8F85), theme(0xFF34_7168)),
    (theme(0xFF74_9DD3), theme(0xFF5F_87BC), theme(0xFF43_6A9C)),
    (theme(0xFFD6_A270), theme(0xFFAC_7A49), theme(0xFF8E_5E2D)),
    (theme(0xFFA0_C07E), theme(0xFF70_8E4E), theme(0xFF54_7031)),
    (theme(0xFF7A_ADD3), theme(0xFF58_89AE), theme(0xFF3C_6D90)),
    (theme(0xFF78_86CD), theme(0xFF72_80C6), theme(0xFF56_62A6)),
    (theme(0xFFA7_8ED4), theme(0xFF92_79BD), theme(0xFF74_5B9D)),
    (theme(0xFFD9_8BA6), theme(0xFFB9_6E89), theme(0xFF99_516C)),
    (theme(0xFF79_A6D5), theme(0xFF5B_87B5), theme(0xFF40_6B97)),
    (theme(0xFFD5_A275), theme(0xFFAB_7A4E), theme(0xFF8D_5E33)),
    (theme(0xFFA8_CEEC), theme(0xFF65_89A5), theme(0xFF49_6C86)),
    (theme(0xFF76_94BB), theme(0xFF69_86AD), theme(0xFF4E_6A8F)),
    (theme(0xFFCC_AA7E), theme(0xFFA0_7F54), theme(0xFF82_6339)),
];

/// An accent's twin on the light look's window glass ([`WINDOW_TWINS`]).
#[must_use]
pub fn window_twin(c: Argb, text: bool) -> Option<Argb> {
    let rgb = c & 0x00FF_FFFF;
    WINDOW_TWINS
        .iter()
        .find(|t| t.0 & 0x00FF_FFFF == rgb)
        .map(|t| (c & 0xFF00_0000) | (if text { t.2 } else { t.1 } & 0x00FF_FFFF))
}

/// A word in an accent on the dark look's glass: the accent taken toward
/// white, each as far as it needs to read there (0.7 of white's light,
/// gamma taken as 2; a green needs less than a coral). The accents were
/// muted against glass of (64, 52, 56); with the streaks, the shade and a
/// card's lit rows it is up to twice as bright, and the small capitals
/// read 3.4 to 4.4:1 on it (every app's page measured, R1173). The marks
/// (bars, dots, rings) keep the accent.
#[must_use]
pub fn dark_word(c: Argb) -> Argb {
    if light_twin(c, true).is_none() || kept(c) {
        return c;
    }
    let (mut r, mut g, mut b) = (c >> 16 & 0xFF, c >> 8 & 0xFF, c & 0xFF);
    while (2126 * r * r + 7152 * g * g + 722 * b * b) / (255 * 255) < 7200 {
        r += (0xFF - r).div_ceil(16);
        g += (0xFF - g).div_ceil(16);
        b += (0xFF - b).div_ceil(16);
    }
    (c & 0xFF00_0000) | r << 16 | g << 8 | b
}

/// [`LATE`] as a word on glass, a red that reads over any wallpaper (the
/// pick A, 2026-12-26, R1173: the accent itself reads 4:1 there).
#[must_use]
pub fn late(cx: &Ctx) -> Argb {
    if cx.look.light {
        keep(0xFF34_0A08)
    } else {
        dark_word(LATE)
    }
}

/// An accent's light-look twin (`text` for lettering), its alpha kept;
/// `None` for a colour that isn't one of the accents.
#[must_use]
pub fn light_twin(c: Argb, text: bool) -> Option<Argb> {
    let rgb = c & 0x00FF_FFFF;
    LIGHT_TWINS
        .iter()
        .find(|t| t.0 & 0x00FF_FFFF == rgb)
        .map(|t| (c & 0xFF00_0000) | (if text { t.2 } else { t.1 } & 0x00FF_FFFF))
}

/// A colour that stays itself in every look (paper, ink on it): the
/// shell's light look maps a program's colours (white text to dark, glass
/// to frosted) but leaves a kept one alone. Marked in its alpha's low
/// nibble, 0xD (no other colour in the system has it: a change of at most
/// 13/255 in opacity, unseen), so translucent ones can be kept too.
#[must_use]
pub const fn keep(c: Argb) -> Argb {
    (c & 0xF0FF_FFFF) | 0x0D00_0000
}

/// Whether `c` is [`keep`]'s.
#[must_use]
pub const fn kept(c: Argb) -> bool {
    (c >> 24) & 0xF == 0xD
}

/// The eight identity colours (calendars, lists, notes, avatars): coral,
/// amber, lime, teal, sky, indigo, violet, rose.
pub const IDENTITY: [Argb; 8] = [
    theme(0xFFD9_907E),
    theme(0xFFD2_B37B),
    theme(0xFFA0_C07E),
    theme(0xFF74_B1A7),
    theme(0xFF7A_ADD3),
    theme(0xFF78_86CD),
    theme(0xFFA7_8ED4),
    theme(0xFFD9_8BA6),
];

/// A name's identity colour: a hash of its bytes, so it never changes.
#[must_use]
pub fn colour_of(name: &[u8]) -> Argb {
    // FNV-1a: well spread for short names, a few instructions a byte.
    let h = name.iter().fold(0x811C_9DC5_u32, |h, &b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    });
    IDENTITY[(h >> 29) as usize]
}

/// `c` at `alpha` (0-255) of its own.
#[must_use]
pub const fn alpha(c: Argb, alpha: u8) -> Argb {
    (c & 0x00FF_FFFF) | ((alpha as u32) << 24)
}

/// Every size of picture an app program may ask the picture store for:
/// small marks, row avatars, the card's big avatar, a note's ink panel and
/// a note card's miniature. One list, built into the device's store and
/// the PC model's alike (2026-11-14: Notes' ink sizes were the model's
/// only, so the X51v drew no ink once the pen lifted and every check
/// passed). An app that needs a new size adds it here.
pub const PIC_CLASSES: [(u16, u16, u8); 37] = [
    // Marks, a desktop's 24 px menu icons (Classic's Start rows), and the
    // round ends of black glass (`slab`: four at most, 58 x 8 in here).
    (MARK, MARK, 40),
    (40, 40, 24),
    // The big avatars of a favourites row and small dials.
    (64, 64, 12),
    (96, 96, 2),
    (INK_LAYER.0, INK_LAYER.1, INK_LAYERS),
    (INK_MINI.0, INK_MINI.1, 4),
    // A program's map (Contacts' address, [`crate::MapAsk`]): one, at 16
    // bits two pixels a word (`Cmd::Pic16`), 301 KB of the 48 MiB RAM
    // pool, only while a program holds it.
    (MAP_PIC.0 / 2, MAP_PIC.1, 1),
    // Settings' wallpaper tiles (board P): the built-in and the pack's ten
    // at 132 x 176, the screen's 3:4, made on the PC at this size.
    (THUMB.0, THUMB.1, 11),
    // A desktop's icons, one picture each (Classic: the desktop's 48s,
    // the Start menu's recent strip and the small icon size at 32). One
    // atlas a size was the first draft: 27 icons at 48 px is 249 KB, and
    // three sizes passed the 2700G's 384 KiB picture cache in one frame;
    // only the icons shown are made, 13 at 48 px is 120 KB. Seven more in
    // the room the Games page's small pictures had (64 KB): with the marks'
    // and the albums' slots above and below, which no page up with Games
    // uses, every game's icon is kept (R1236), for no RAM more.
    (ICON.0, ICON.1, 23),
    (ICON_SMALL.0, ICON_SMALL.1, 12),
    // The ring's Pictures page (spb-pages.md SPB-7f): the card's first
    // sixteen pictures as 96 px squares at 16 bits, two pixels a word
    // (`Cmd::Pic16`): 295 KB of the pool while the page's program is up,
    // half of 32 bits, and under the 2700G's 384 KiB picture cache for a
    // screenful.
    (PHOTO.0 / 2, PHOTO.1, 16),
    // Settings' App background tiles: the ten styles in the color chosen
    // (`aurora::thumb`), at 16 bits, two pixels a word (`Cmd::Pic16`):
    // 152 KB of the pool, half of 32 bits.
    (STYLE_TILE.0 / 2, STYLE_TILE.1, 10),
    // The black-glass Music page (R708, music-player.md "The art as layers
    // of one color each"): the record's and the sleeve's black and white
    // 4-bit coverage layers (`Cmd::Cover`, eight pixels a word: 28 KB and
    // 36 KB for both), and the song's cover on the sleeve at 16 bits
    // (`Cmd::Pic16`, 62 KB).
    (MUSIC_DISC / 8, MUSIC_DISC, 2),
    ((MUSIC_SLEEVE + 16) / 8, MUSIC_SLEEVE + 16, 2),
    (MUSIC_SLEEVE / 2, MUSIC_SLEEVE, 1),
    // and the tonearm's two layers, and its next place's two read ahead
    // (35 KB a pair: the arm never leaves the deck while it steps).
    (MUSIC_ARM.0 / 8, MUSIC_ARM.1, 4),
    // Its glass floor's reflection (R708): the record's two layers flipped
    // and faded (13 KB), and the sleeve's cover flipped and faded on the
    // CPU as one 32-bit picture once a song (28 KB).
    (MUSIC_DISC / 8, MUSIC_MIRROR, 2),
    (MUSIC_SLEEVE, MUSIC_MIRROR, 1),
    // The transport's pill of black glass, painted as the mock-up paints
    // it (R755; as wide as the card since R805: shuffle and repeat are on
    // it), one 32-bit picture (95 KB).
    (MUSIC_BAR.0, MUSIC_BAR.1, 1),
    // The Music app's album covers (R756): a screenful of Albums, three
    // across and three down, and a spare, at 16 bits two pixels a word
    // (`Cmd::Pic16`): 320 KB of the pool while Home is up, a screenful
    // 288 KB, under the 2700G's 384 KiB picture cache.
    (MUSIC_ALBUM / 2, MUSIC_ALBUM, 10),
    // Songs' covers beside their songs, the dock's small cover, and its
    // Play, Pause and record (R1103, R813: 35, 6 and 32 KB).
    (MUSIC_SONG / 2, MUSIC_SONG, 10),
    // their stars, a picture a rating, and the playing screen's (R1104):
    // 22 and 20 KB.
    (STARS.0, STARS.1, 6),
    (STARS_BIG.0, STARS_BIG.1, 2),
    // the letters down Songs' side, one 4-bit coverage picture (`Cmd::Cover`)
    (LETTERS.0, LETTERS.1, 1),
    // The covers on the rows of Spotify's lists (K12), 39 KB.
    (MUSIC_ROW / 2, MUSIC_ROW, 10),
    (MUSIC_DOCK / 2, MUSIC_DOCK, 1),
    // R1060: the playing station's song's cover on Radio's tuned card,
    // 25 KB.
    (MUSIC_TUNED / 2, MUSIC_TUNED, 1),
    (52, 52, 3),
    // Albums' row of sleeves (R813), each with its reflection: those turned
    // away and the ones facing or turning (264 and 303 KB, the facing one
    // and the six shown 275 KB at once, under the 2700G's 384 KiB cache).
    (37, 220, 8),
    (88, 220, 4),
    // The Music card's four albums (R813), 77 KB.
    (49, 98, 4),
    // The radio's dial (R1023, the F3 mock-up as it paints it): its
    // glass, lamp and pane mixed, its two ends and the piece laid six
    // times between them, 104 KB while the tuner is up.
    (58, 150, 3),
    // and ten ticks of its scale, laid along it (R1068, R1096), 2 KB, a
    // coverage picture: eight words wide, so no icon past its own slots
    // fits there (at 60 x 51 pixels Home's took it behind Music, emu-radio
    // 2026-12-24).
    (8, 51, 1),
    // Videos (R1111): the glass bar under the film, 134 KB, and six films'
    // small pictures at 16 bits, 60 KB, while its page is up.
    (464, 74, 1),
    (48, 54, 6),
    // and its volume slider (finding 15), 36 KB, while it is up.
    (233, 39, 1),
    // The Games card (R682): the large picture's sides (18 KB). Its middle
    // takes the map's slot above, which no page up with Games is using.
    (8, 280, 2),
    // (Classic's instruments, R1146, have none: 337 KB of their own at
    // first, now lent by the slots above, `Pics::alloc_lent`)
];

/// The black-glass Music page's transport bar, in pixels.
pub const MUSIC_BAR: (u16, u16) = (424, 56);

/// The black-glass Music page's reflection under the sleeve's foot, tall.
pub const MUSIC_MIRROR: u16 = 40;

/// The black-glass Music page's tonearm picture, in pixels.
pub const MUSIC_ARM: (u16, u16) = (208, 170);
/// The black-glass Music page's record, across, in pixels.
pub const MUSIC_DISC: u16 = 168;
/// The black-glass Music page's sleeve (and the cover on it), a side, in
/// pixels; its laminate's layers are 16 wider and taller (the shadow).
pub const MUSIC_SLEEVE: u16 = 176;
/// An album's cover in the Music app's Albums (R756), square.
pub const MUSIC_ALBUM: u16 = 128;
/// A song's cover on its row in Songs, a side (R1103).
pub const MUSIC_SONG: u16 = 42;
/// Five stars in a row of Songs (R1104).
pub const STARS: (u16, u16) = (69, 13);
/// The playing screen's (R1104).
pub const STARS_BIG: (u16, u16) = (118, 22);
/// The letters down Songs' side as coverage, words by rows (R1103): 8 KB,
/// and one command where a letter each took the frame's last ones.
pub const LETTERS: (u16, u16) = (6, 320);
/// A cover on a row of Spotify's lists (K12).
pub const MUSIC_ROW: u16 = 44;
/// An album on the Music card (R813).
pub const MUSIC_CARD: u16 = 98;
/// The playing song's cover in the Music app's dock (R813).
pub const MUSIC_DOCK: u16 = 56;
/// The playing station's song's cover on Radio's tuned card (R1060).
pub const MUSIC_TUNED: u16 = 112;

/// An App background style's tile in pixels ([`PIC_CLASSES`]: a 16-bit
/// picture, its handle `STYLE_TILE.0 / 2` words wide): the screen's 3:4.
pub const STYLE_TILE: (u16, u16) = (76, 100);

/// A card picture's thumbnail ([`PIC_CLASSES`], 16 bits).
pub const PHOTO: (u16, u16) = (96, 96);

/// A wallpaper tile's picture ([`PIC_CLASSES`]).
pub const THUMB: (u16, u16) = (132, 176);
/// A desktop's icon ([`PIC_CLASSES`]).
pub const ICON: (u16, u16) = (48, 48);
/// A desktop's small icon.
pub const ICON_SMALL: (u16, u16) = (32, 32);

/// A program's map picture in pixels ([`crate::MapAsk`]): the radar's 480
/// x 462 view less a margin, the content's width inside its margins. It is
/// a 16-bit picture (`Cmd::Pic16`): its handle is `MAP_PIC.0 / 2` words
/// wide.
pub const MAP_PIC: (u16, u16) = (448, 336);

/// The desktop's Radar widget's map in pixels (R1146): a wide widget's
/// glass, 5 in all round, at 16 bits.
pub const RADAR_PIC: (u16, u16) = (456, 166);
/// Bytes before the pixels in the answer to its question: `W` (still
/// coming), `R` (rain), `D` (the map alone) or `N` (nothing); the frames
/// there are to go through, or those in; the frame's minute of the day (the
/// low byte first).
pub const RADAR_HEAD: usize = 4;

/// The first ink panel's picture (the design concepts name it still; the
/// store has no such class any more).
pub const INK_PIC: (u16, u16) = (448, 196);
/// A note's sheet of ink, in pixels (Notes): the whole sheet under the
/// title (the first ink panel was its top 196 rows: the user on the
/// X51v, 2026-11-15).
pub const INK_SHEET: (u16, u16) = (448, 352);
/// An ink layer's picture: the sheet's coverage in one colour, eight
/// pixels a word (`Cmd::Cover`), 79 KB.
pub const INK_LAYER: (u16, u16) = (INK_SHEET.0 / 8, INK_SHEET.1);
/// A layer for every colour ink can be (six pens, the marker's yellow and
/// its six hues): a note is never short of one.
pub const INK_LAYERS: u8 = 13;
/// A note card's ink miniature (Notes).
pub const INK_MINI: (u16, u16) = (212, 84);

/// A glass panel.
pub fn panel(f: &mut Frame, cx: &Ctx, r: Rect) {
    f.push(Cmd::Panel {
        r,
        art: cx.look.panel,
        cut: 0,
        left: 0,
    });
}

/// How far in from a panel's sides what is laid inside it begins: its rim
/// stays out.
const RIM: u16 = 2;
/// A panel's corners (`rp_shell`'s panel art, all of this radius).
const PANEL_ROUND: u16 = 12;
/// The rows of a slab's round end: the rim's curve [`RIM`] in, whose last
/// pixels off the straight are within them.
const ROUND: u16 = 8;
/// A slab's round end as a picture, words by rows: as wide as a page's
/// cards. It lies in a small mark's slot ([`PIC_CLASSES`]), in its own
/// shape, so it takes no memory of its own.
const SLAB_END: (u16, u16) = (58, ROUND);
/// A small mark's slot, a side.
const MARK: u16 = 24;
const _: () = assert!(SLAB_END.0 * SLAB_END.1 <= MARK * MARK);

/// How much of pixel (`x`, `y`) of a slab's top left corner is inside its
/// curve, in fifteenths of the four fifths a slab is dark by: 12 is whole.
const fn inside(x: u16, y: u16) -> u32 {
    let k = 16 * (PANEL_ROUND - RIM) as i32;
    if x as i32 * 16 >= k || y as i32 * 16 >= k {
        return 12;
    }
    // (64 samples a pixel)
    let (mut n, mut s) = (0, 0);
    while s < 64 {
        let (u, v) = (
            16 * x as i32 + 2 * (s % 8) + 1 - k,
            16 * y as i32 + 2 * (s / 8) + 1 - k,
        );
        n += (u * u + v * v <= k * k) as u32;
        s += 1;
    }
    (n * 12 + 32) / 64
}

/// The round ends of a program's slabs, kept in the picture store: by their
/// width, the top's and the foot's.
#[derive(Clone, Copy, Default)]
pub struct Rounds([Option<(u16, Pic)>; 4]);

impl Rounds {
    /// None made yet.
    pub const NEW: Self = Self([None; 4]);

    /// The end of a slab `w` wide, its foot's or its top's.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    fn end(&mut self, pics: &Pics<'_>, w: u16, foot: bool) -> Option<Pic> {
        let mine = |p: Option<(u16, Pic)>| p.filter(|p| p.0 == w && pics.is_live(p.1));
        for k in [usize::from(foot), usize::from(foot) + 2] {
            if let Some((_, pic)) = mine(self.0[k]) {
                return Some(pic);
            }
            if self.0[k].is_some_and(|p| pics.is_live(p.1)) {
                continue;
            }
            let mut pic = pics.alloc_exact(MARK, MARK)?;
            (pic.w, pic.h) = SLAB_END;
            pics.write(pic, |px| {
                for (i, p) in px.iter_mut().enumerate() {
                    let (at, y) = (i as u16 % SLAB_END.0 * 8, i as u16 / SLAB_END.0);
                    let y = if foot { ROUND - 1 - y } else { y };
                    *p = (0..8).fold(0, |b, x| {
                        let n = match (at + x, w - 1 - (at + x).min(w - 1)) {
                            (x, _) if x >= w => 0,
                            (l, r) => inside(l.min(r), y),
                        };
                        // (a byte's high half first)
                        b | n << (4 * (x ^ 1))
                    });
                }
            });
            self.0[k] = Some((w, pic));
            return Some(pic);
        }
        None
    }
}

/// What a slab laid inside a panel is painted with.
pub struct Slab {
    /// Its first rows ([`SLAB_END`]), as one color.
    pub top: Argb,
    /// The light on its upper half, under those.
    pub light: Option<Argb>,
    /// The rest of it.
    pub body: Argb,
    /// How many times its round ends are laid, each dark by four fifths.
    pub times: u8,
}

/// `s` laid inside the panel `r`, its corners the rim's own curve. (Laid
/// square, as Music's were until kit 22, its ends stood out past the round
/// rim wherever what is behind the panel is light.)
///
/// Iterate: a window system rounds a fill by clipping it to a path, or to a
/// mask of the whole of it, 15 KB for a bar here. Ours is the plain tint it
/// was between two strips of 8 rows, each a mask worked out once a width
/// and drawn as one command: two more a slab than a square one, smooth at
/// its edge, nothing cut or drawn twice, and no memory of its own (a size
/// of its own was the first draft: four pages of the store, 16 KB).
#[cfg_attr(target_os = "none", optimize(size))]
#[inline(never)]
pub fn slab(f: &mut Frame, cx: &Ctx, r: Rect, s: &Slab, rounds: &mut Rounds) {
    let r = Rect::new(
        r.x + RIM,
        r.y + RIM,
        r.w.saturating_sub(2 * RIM),
        r.h.saturating_sub(2 * RIM),
    );
    let tint = |f: &mut Frame, r: Rect, color: Argb| {
        if r.w > 0 && r.h > 0 {
            f.push(Cmd::Tint {
                r,
                color: keep(color),
            });
        }
    };
    if r.h < 2 * ROUND {
        // (all but gone past the top of a page: no panel is drawn)
        return tint(f, r, s.body);
    }
    for (foot, color) in [(false, s.top), (true, s.body)] {
        let y = if foot { r.bottom() - ROUND } else { r.y };
        let end = cx.pics.and_then(|p| rounds.end(p, r.w, foot));
        for _ in 0..s.times {
            if let Some(pic) = end {
                f.push(Cmd::Cover {
                    x: r.x,
                    y: y as i16,
                    pic,
                    color: keep(color | 0xFF00_0000),
                });
                continue;
            }
            // (no store, or no room in it: the curve in two steps)
            for (at, h, off) in [(0, 3, 5), (3, 5, 1)] {
                let at = if foot { ROUND - at - h } else { at };
                let r = Rect::new(r.x + off, y + at, r.w - 2 * off, h);
                tint(f, r, color & 0x00FF_FFFF | 0xC000_0000);
            }
        }
    }
    let mid = Rect::new(r.x, r.y + ROUND, r.w, r.h - 2 * ROUND);
    tint(f, mid, s.body);
    if let Some(light) = s.light {
        // the light on the upper half
        let h = ((r.h + 2 * RIM) / 2).saturating_sub(2 * RIM + ROUND);
        tint(f, Rect::new(mid.x, mid.y, mid.w, h), light);
    }
}

/// A slab of black glass on a panel of its own, the same in both looks.
pub fn black(f: &mut Frame, cx: &Ctx, r: Rect, rounds: &mut Rounds) {
    panel(f, cx, r);
    // Its top strip is the dark with the light on it as one color: the two
    // together let through 17%, the strip a fifth, so its color is made for
    // what shows there, the look's own glass (within a level of 255).
    let top = if cx.look.light { 0x24_2529 } else { 0x27_282C };
    let s = Slab {
        top,
        light: Some(0x18FF_FFFF),
        body: 0xC806_080C,
        times: 1,
    };
    slab(f, cx, r, &s, rounds);
}

/// A glass panel under the pen.
pub fn pressed(f: &mut Frame, cx: &Ctx, r: Rect) {
    f.push(Cmd::Panel {
        r,
        art: cx.look.pressed,
        cut: 0,
        left: 0,
    });
}

/// `top` laid over `base` at `strength` (0-255), as one opaque colour.
#[must_use]
pub const fn mix(base: Argb, top: Argb, strength: u8) -> Argb {
    const fn ch(base: Argb, top: Argb, s: u32, shift: u32) -> u32 {
        let b = (base >> shift) & 0xFF;
        let t = (top >> shift) & 0xFF;
        ((b * (255 - s) + t * s) / 255) << shift
    }
    let s = strength as u32;
    0xFF00_0000 | ch(base, top, s, 16) | ch(base, top, s, 8) | ch(base, top, s, 0)
}

/// The rounded shapes' corner radius.
pub const CORNER: u16 = 12;

/// The dark glass of a shape with no tint of its own.
pub const GLASS: Argb = 0xFF2A_3038;

/// A rounded rectangle in one opaque colour: two fills crossing and a disc
/// picture at each corner (painted once per colour, `Shapes`), so the
/// shape is one colour edge to edge with anti-aliased corners.
///
/// Version 2's first chips and cards laid a tint inside the glass panel's
/// art: the chosen chip read as a box on a button and the art's corners
/// showed as light squares at chip height (2026-11-14). The colour is
/// opaque on purpose: the 2D engine lays a translucent fill over the
/// wallpaper itself (`rp_mbx_render`'s `Fill`), so a translucent body and
/// its corner pictures would blend twice where they meet.
pub fn round_rect(f: &mut Frame, cx: &Ctx, r: Rect, c: Argb) {
    // Opaque; a kept colour keeps its mark (paper is paper in both looks:
    // without it the light look's pass turned a sheet into grey glass).
    let c = if kept(c) { c } else { c | 0xFF00_0000 };
    let k = CORNER;
    let disc = cx.pics.and_then(|p| cx.shapes.disc(p, c));
    if r.w < 2 * k || r.h < 2 * k || disc.is_none() {
        f.push(Cmd::Tint { r, color: c });
        return;
    }
    f.push(Cmd::Tint {
        r: Rect::new(r.x + k, r.y, r.w - 2 * k, r.h),
        color: c,
    });
    f.push(Cmd::Tint {
        r: Rect::new(r.x, r.y + k, r.w, r.h - 2 * k),
        color: c,
    });
    if let Some(pic) = disc {
        let (x1, y1) = (r.x + r.w - 2 * k, r.y + r.h - 2 * k);
        for (x, y) in [(r.x, r.y), (x1, r.y), (r.x, y1), (x1, y1)] {
            f.push(Cmd::Pic {
                x,
                y: y as i16,
                pic,
            });
        }
    }
}

/// A card that belongs to something with a colour (a calendar, a list, a
/// note): the glass panel with the colour as an accent bar on its left
/// edge. Aero, not Metro (2026-11-14): colour marks a thing, it never
/// floods a tile. `strength` above half makes the bar a little wider, for
/// the one card a screen wants to stand out.
pub fn tinted(f: &mut Frame, cx: &Ctx, r: Rect, c: Argb, strength: u8) {
    panel(f, cx, r);
    let w = if strength > 0x80 { 6 } else { 4 };
    if r.h > 16 && !plain() {
        f.push(Cmd::Fill {
            r: Rect::new(r.x + 6, r.y + 7, w, r.h - 14),
            color: c | 0xFF00_0000,
        });
    }
}

/// The plain gel tile a picture stands on until it is in: one piece, never
/// lit glass, so a page of them costs no more than its pictures.
pub fn blank(f: &mut Frame, cx: &Ctx, r: Rect) {
    f.push(Cmd::Panel {
        r,
        art: cx.look.blank,
        cut: 0,
        left: 0,
    });
}

/// An Aero glass key: at rest, under the pen, or the chosen one (the
/// blue glow).
pub fn key(f: &mut Frame, cx: &Ctx, r: Rect, state: KeyState) {
    let art = match state {
        KeyState::Rest => cx.look.key,
        KeyState::Down => cx.look.key_down,
        KeyState::On => cx.look.on,
    };
    f.push(Cmd::Panel {
        r,
        art,
        cut: 0,
        left: 0,
    });
}

/// [`key`] at `y`, which may be above the screen's top (a scrolled list,
/// R540's class: Settings' desktop keys vanished whole while their lower
/// part still showed); cut there. `None` if none of it is on the screen.
#[allow(clippy::too_many_arguments)]
pub fn key_at(
    f: &mut Frame,
    cx: &Ctx,
    x: u16,
    y: i32,
    w: u16,
    h: u16,
    state: KeyState,
) -> Option<Rect> {
    let art = match state {
        KeyState::Rest => cx.look.key,
        KeyState::Down => cx.look.key_down,
        KeyState::On => cx.look.on,
    };
    art_at(f, art, x, y, w, h)
}

/// How a key is drawn.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum KeyState {
    /// At rest.
    Rest,
    /// Under the pen.
    Down,
    /// Chosen: the blue glow.
    On,
}

/// The rows of a list's page `page`, `rows` a page, of `n` (R408: every
/// app's file list reaches every file the same way; Notes stopped at eight
/// and Contacts and Calendar at ten).
#[must_use]
pub fn page_rows(n: usize, rows: usize, page: usize) -> core::ops::Range<usize> {
    let first = (page * rows).min(n);
    first..(first + rows).min(n)
}

/// The pages of `n` rows, `rows` a page (one at least).
#[must_use]
pub fn pages(n: usize, rows: usize) -> usize {
    n.div_ceil(rows.max(1)).max(1)
}

/// A row's colour bar: 4 px on its left edge.
pub fn colour_bar(f: &mut Frame, r: Rect, c: Argb) {
    f.push(Cmd::Fill {
        r: Rect::new(r.x + 6, r.y + 7, 4, r.h.saturating_sub(14)),
        color: c,
    });
}

/// Text from the pen at `x`, baseline `y`.
pub fn text(f: &mut Frame, x: u16, y: u16, font: &'static Font, c: Argb, s: &[u8]) {
    f.text(x, y, font, c, s);
}

/// Text ending at `right`.
pub fn right(f: &mut Frame, right: u16, y: u16, font: &'static Font, c: Argb, s: &[u8]) {
    let w = font.width(s);
    f.text(right.saturating_sub(w), y, font, c, s);
}

/// Text centred in `r` across, baseline `y`.
pub fn centred(f: &mut Frame, r: Rect, y: u16, font: &'static Font, c: Argb, s: &[u8]) {
    let w = font.width(s);
    f.text(r.x + r.w.saturating_sub(w) / 2, y, font, c, s);
}

/// Text cut to `max` px wide at a character, with "..", never shrunk.
pub fn fitted(f: &mut Frame, x: u16, y: u16, font: &'static Font, c: Argb, s: &[u8], max: u16) {
    if font.width(s) <= max {
        f.text(x, y, font, c, s);
        return;
    }
    let dots = font.width(b"..");
    let mut n = s.len();
    while n > 0 && font.width(&s[..n]) + dots > max {
        n -= 1;
    }
    let mut buf = [0u8; 96];
    let n = n.min(buf.len() - 2);
    buf[..n].copy_from_slice(&s[..n]);
    buf[n..n + 2].copy_from_slice(b"..");
    f.text(x, y, font, c, &buf[..n + 2]);
}

/// Words typed into `r` on the page's glass ([`crate::typed`], the one
/// typing field): `hint` while there are none, `on` while typed in.
pub fn typed(f: &mut Frame, cx: &Ctx, r: Rect, words: &[u8], hint: &[u8], on: bool) {
    typed_words(f, cx, r, words, hint, on, &|_| None);
}

/// [`typed`], a word its own color where `word` (told where it starts)
/// gives one: what a line's reader understood.
pub fn typed_words(
    f: &mut Frame,
    cx: &Ctx,
    r: Rect,
    words: &[u8],
    hint: &[u8],
    on: bool,
    word: &dyn Fn(usize) -> Option<Argb>,
) {
    crate::typed::Typed {
        r: Rect::new(r.x + 8, r.y, r.w.saturating_sub(16), r.h),
        words,
        hint,
        on,
        black: false,
        word: Some(word),
    }
    .draw(f, cx.fonts, cx.look.light);
}

/// How far (px) a tap that touches no target may be from one and still
/// take it (R884): about 1.2 mm on the X51v's screen, inside a finger's
/// and a stylus's miss; Android and iOS widen a small target the same way.
pub const TAP_SLOP: u16 = 10;

/// The large title band's height (design-language.md "The large title").
pub const TITLE_BAND: u16 = 76;

/// The rows of the title band's glass above its top. Its square top edge
/// meets the title bar's: the rows above [`BAND_TOP`] are cut (R697: the
/// recording on kit os-0022 showed the tuck drawn over the title bar,
/// the Start key's lower part under the band's glass, on every app; the
/// bar isn't drawn after the band, so "tucked under" was never so).
const BAND_TUCK: u16 = 14;

/// R469, approval 2026-12-03: every app screen is one frame, the kit's. The
/// band's top (under the shell's title bar).
pub const BAND_TOP: u16 = 36;
/// The content's box: under the band, above the foot tabs, 16 px margins.
/// Nothing an app draws goes past it (a long text is cut with "..", a
/// long list goes to its next page): [`clipped_text`] holds it.
pub const CONTENT: Rect = Rect::new(
    MARGIN,
    BAND_TOP + TITLE_BAND + 8,
    WIDE,
    FOOT.y - 8 - (BAND_TOP + TITLE_BAND + 8),
);

/// An app screen's band: `title` in 30 px beside a tint mark, the one-line
/// live `summary` under it (cut to leave the three-dot key its room at the
/// right, [`crate::menu::MORE`]). `top` is [`BAND_TOP`] on every app
/// screen. Returns the y under the band.
pub fn large_title(
    f: &mut Frame,
    cx: &Ctx,
    top: u16,
    title: &[u8],
    summary: &[u8],
    tint: Argb,
) -> u16 {
    large_title_at(f, cx, i32::from(top), title, summary, tint);
    top + TITLE_BAND
}

/// A fixed line under a title that only says what the page is (R663: the
/// community's): gone in the plain look, the default. A line that tells
/// something live (a count, a state, an error) or that is needed to act
/// (where a file goes) is passed as it is, never through this.
#[must_use]
pub fn tagline(s: &'static [u8]) -> &'static [u8] {
    if plain() { b"" } else { s }
}

/// [`large_title`] with its top at any row, above the screen's top too:
/// what lies above row 0 is cut (the Weather app's band while it settles
/// into place, R469's two-step opening; the caller clips under the title
/// bar).
pub fn large_title_at(f: &mut Frame, cx: &Ctx, top: i32, title: &[u8], summary: &[u8], tint: Argb) {
    // A part from `y` (band rows) `h` tall, cut at row 0.
    let cut = |y: u16, h: u16| {
        let a = top + i32::from(y);
        let b = a + i32::from(h);
        (b > 0).then(|| (a.max(0) as u16, (b - a.max(0)) as u16))
    };
    // The band is the look's glass (R509: the os-0009 photo, a flat
    // gradient beside glass cards was): one panel the screen's width, its
    // top corners tucked under the title bar, so its darkness, frost and
    // streaks are every card's. Nothing of the band above the title bar's
    // bottom, whatever clip the caller has set (a nested clip, put back
    // after).
    let outer = f.clip_now();
    let under_bar = Rect::new(0, BAND_TOP, W, u16::MAX - BAND_TOP);
    f.clip(Some(outer.intersect(&under_bar)));
    let _ = panel_at(
        f,
        cx,
        0,
        top - i32::from(BAND_TUCK),
        W,
        TITLE_BAND + BAND_TUCK,
    );
    let x = if plain() {
        MARGIN
    } else {
        if let Some((y, h)) = cut(8, 30) {
            f.push(Cmd::Fill {
                r: Rect::new(MARGIN, y, 4, h),
                color: tint,
            });
        }
        MARGIN + 14
    };
    let room = WIDE - 14 - crate::menu::MORE.w - 8;
    // A line whose baseline is above the top is under the title bar whole.
    for (y, font, c, t) in [
        (37, cx.fonts.title, TEXT, title),
        (64, cx.fonts.ui, DIM, summary),
    ] {
        if let Ok(b) = u16::try_from(top + y) {
            fitted(f, x, b, font, c, t, room);
        }
    }
    f.clip(Some(outer));
}

/// A slider: its track `t`, the part up to `v` (0-100) lit, a glass knob
/// in the blue glow (Settings' and the ring's System page's).
pub fn slider(f: &mut Frame, cx: &Ctx, t: Rect, v: u8) {
    slider_from(f, cx, t, v, 0);
}

/// [`slider`] with its first part, up to `mark` (0-100; 0 = none), always
/// amber and a small line where it ends (the brightness's night levels;
/// 2026-12-26).
pub fn slider_from(f: &mut Frame, cx: &Ctx, t: Rect, v: u8, mark: u8) {
    f.push(Cmd::Tint {
        r: t,
        color: alpha(TEXT, 0x50),
    });
    let place = |v: u8| t.x + (u32::from(t.w) * u32::from(v.min(100)) / 100) as u16;
    let (at, from) = (place(v), place(mark));
    if from > t.x {
        f.push(Cmd::Fill {
            r: Rect::new(t.x, t.y, from - t.x, t.h),
            color: AMBER,
        });
    }
    if at > from {
        f.push(Cmd::Fill {
            r: Rect::new(from, t.y, at - from, t.h),
            color: FOCUS,
        });
    }
    if from > t.x {
        // (laid over with Tint: the ink lets light through in one look)
        f.push(Cmd::Tint {
            r: Rect::new(from, t.y - 5, 2, t.h + 10),
            color: TEXT,
        });
    }
    key(
        f,
        cx,
        Rect::new(at.saturating_sub(11), t.y - 11, 22, 26),
        KeyState::On,
    );
}

/// The value (0-100, to the nearest ten) of a slider with track `t` at
/// the pen's `x`.
#[must_use]
pub fn slider_at(t: Rect, x: u16) -> u8 {
    let v = (u32::from(x.clamp(t.x, t.x + t.w)) - u32::from(t.x)) * 100 / u32::from(t.w.max(1));
    ((v + 5) / 10 * 10) as u8
}

/// A grouped card's row height: a title and a line under it.
pub const ROW: u16 = 52;

/// A grouped card (design language v3: "lists in grouped cards, rows
/// inside one glass card with hairlines between, not a stack of separate
/// pills"): one panel of `rows` rows at `y`, hairlines from `lead` px in
/// (past a row's mark or picture). Returns the card; [`group_row`] gives
/// its rows.
pub fn group(f: &mut Frame, cx: &Ctx, x: u16, y: u16, w: u16, rows: u16, lead: u16) -> Rect {
    let r = Rect::new(x, y, w, rows * ROW + 8);
    panel(f, cx, r);
    for k in 1..rows {
        f.push(Cmd::Fill {
            r: Rect::new(
                x + 12 + lead,
                y + 4 + k * ROW,
                w.saturating_sub(24 + lead),
                1,
            ),
            color: alpha(TEXT, 0x28),
        });
    }
    r
}

/// A glass panel `h` rows tall whose top is at `y` on the screen, which
/// may be above its top (a tall card of a scrolled list, R540: drawn cut,
/// its shading and rims where the whole panel's would be, never left out
/// because its top is off the screen). The part on the screen, `None` if
/// none of it is.
pub fn panel_at(f: &mut Frame, cx: &Ctx, x: u16, y: i32, w: u16, h: u16) -> Option<Rect> {
    art_at(f, cx.look.panel, x, y, w, h)
}

/// [`panel_at`] under the pen ([`pressed`]).
pub fn pressed_at(f: &mut Frame, cx: &Ctx, x: u16, y: i32, w: u16, h: u16) -> Option<Rect> {
    art_at(f, cx.look.pressed, x, y, w, h)
}

fn art_at(f: &mut Frame, art: &'static PanelArt, x: u16, y: i32, w: u16, h: u16) -> Option<Rect> {
    let cut = u16::try_from(-y.min(0)).ok()?;
    let shown = h.checked_sub(cut).filter(|&n| n > 0)?;
    let r = Rect::new(x, u16::try_from(y.max(0)).ok()?, w, shown);
    f.push(Cmd::Panel {
        r,
        art,
        cut,
        left: 0,
    });
    Some(r)
}

/// A grouped card at `y`, which may be above the screen's top (a scrolled
/// list, R540): [`group`]'s card cut there ([`panel_at`]), its hairlines
/// on the screen drawn. `None` if none of it is on the screen.
#[allow(clippy::too_many_arguments)]
pub fn group_at(
    f: &mut Frame,
    cx: &Ctx,
    x: u16,
    y: i32,
    w: u16,
    rows: u16,
    lead: u16,
) -> Option<Group> {
    panel_at(f, cx, x, y, w, rows * ROW + 8)?;
    for k in 1..rows {
        if let Ok(ly) = u16::try_from(y + 4 + i32::from(k * ROW)) {
            f.push(Cmd::Tint {
                r: Rect::new(x + 12 + lead, ly, w.saturating_sub(24 + lead), 1),
                color: alpha(TEXT, 0x28),
            });
        }
    }
    Some(Group { x, y, w })
}

/// A grouped card placed by [`group_at`].
#[derive(Clone, Copy, Debug)]
pub struct Group {
    x: u16,
    y: i32,
    w: u16,
}

impl Group {
    /// Row `k`, if its top is on the screen (a row whose top is above it
    /// lies above a scrolled list's window, under its top edge).
    #[must_use]
    pub fn row(&self, k: u16) -> Option<Rect> {
        let y = u16::try_from(self.y + 4 + i32::from(k * ROW)).ok()?;
        Some(Rect::new(self.x, y, self.w, ROW))
    }
}

/// Row `k` of a grouped card `g` ([`group`]).
#[must_use]
pub const fn group_row(g: Rect, k: u16) -> Rect {
    Rect::new(g.x, g.y + 4 + k * ROW, g.w, ROW)
}

/// `t` wrapped to `max` pixels in `font` (at spaces, or anywhere in a word
/// longer than the line), each row given to `f`: how many rows (one at
/// least, for an empty line).
pub fn wrap(font: &Font, t: &[u8], max: u16, f: &mut dyn FnMut(&[u8])) -> u16 {
    if t.is_empty() {
        f(t);
        return 1;
    }
    let (mut start, mut rows) = (0usize, 0u16);
    while start < t.len() {
        let (mut end, mut w, mut space) = (start, 0u16, None);
        while end < t.len() {
            // (a whole letter at a time: one past ASCII is two or three bytes)
            let n = rp_draw::char_at(&t[end..]).1;
            let cw = font.width(&t[end..end + n]);
            if w + cw > max && end > start {
                break;
            }
            w += cw;
            if t[end] == b' ' {
                space = Some(end);
            }
            end += n;
        }
        let cut = if end < t.len() {
            space.filter(|&s| s > start).map_or(end, |s| s + 1)
        } else {
            end
        };
        // A wrapped row starts on a character, never inside one.
        let mut cut = cut;
        while cut < t.len() && cut > start + 1 && t[cut] & 0xC0 == 0x80 {
            cut -= 1;
        }
        f(&t[start..cut]);
        rows = rows.saturating_add(1);
        start = cut;
    }
    rows
}

/// A grouped row's words: `title` (with `note` under it in the label
/// font, if any) from `lead` px in, and `value` at the right in `vc`; each
/// cut to its room, never past the row.
#[allow(clippy::too_many_arguments)]
pub fn row_words(
    f: &mut Frame,
    cx: &Ctx,
    r: Rect,
    lead: u16,
    title: &[u8],
    note: &[u8],
    value: &[u8],
    vc: Argb,
) {
    let vw = if value.is_empty() {
        0
    } else {
        cx.fonts.label.width(value).min(r.w / 2) + 12
    };
    let x = r.x + 12 + lead;
    let w = r.w.saturating_sub(24 + lead + vw);
    if note.is_empty() {
        fitted(f, x, r.y + 32, cx.fonts.ui, TEXT, title, w);
    } else {
        fitted(f, x, r.y + 23, cx.fonts.ui, TEXT, title, w);
        fitted(f, x, r.y + 43, cx.fonts.label, DIM, note, w);
    }
    if !value.is_empty() {
        let vw = vw - 12;
        fitted(
            f,
            r.x + r.w - 12 - vw,
            r.y + 31,
            cx.fonts.label,
            vc,
            value,
            vw,
        );
    }
}

/// A grouped row with a meter (Settings' Memory & programs: RAM, the
/// card): `title` higher than [`row_words`] puts it, `note` under it, and
/// under both a bar of `used` in `all` across the row, clear of every
/// word (kit os-0032, the photo: the bar at the row's foot ran through
/// the note's letters). `value` at the right as in [`row_words`]; no bar
/// while `all` is 0 (still counting).
#[allow(clippy::too_many_arguments)]
pub fn meter_row(
    f: &mut Frame,
    cx: &Ctx,
    r: Rect,
    title: &[u8],
    note: &[u8],
    value: &[u8],
    used: u64,
    all: u64,
) {
    let vw = if value.is_empty() {
        0
    } else {
        cx.fonts.label.width(value).min(r.w / 2) + 12
    };
    let x = r.x + 12;
    let w = r.w.saturating_sub(24 + vw);
    fitted(f, x, r.y + 19, cx.fonts.ui, TEXT, title, w);
    fitted(f, x, r.y + 36, cx.fonts.label, DIM, note, w);
    if !value.is_empty() {
        let vw = vw - 12;
        fitted(
            f,
            r.x + r.w - 12 - vw,
            r.y + 27,
            cx.fonts.label,
            DIM,
            value,
            vw,
        );
    }
    if all == 0 {
        return;
    }
    let t = Rect::new(r.x + 12, r.y + r.h - 8, r.w.saturating_sub(24), 4);
    f.push(Cmd::Tint {
        r: t,
        color: track(cx),
    });
    let fill = (u64::from(t.w) * used.min(all) / all) as u16;
    f.push(Cmd::Fill {
        r: Rect::new(t.x, t.y, fill.max(1), t.h),
        color: tint::WEATHER,
    });
}

/// The first text of `f` a key drawn after it partly covers (R726: the photo, kit os-0020: a row's
/// line ran under its FIND key, cut to): its ink, the key and its bytes. A key is a panel no bigger
/// than a row's (56 px tall, 240 wide: a menu or a card over the words is a layer, not a key); its
/// own word lies wholly inside it. A word wholly under a layer drawn after it is hidden by the layer,
/// not cut by the layer's keys. `None` when no key sits on a word. The host checks of every app
/// screen call it, with [`clipped_text`].
#[must_use]
pub fn covered_text(f: &Frame) -> Option<(Rect, Rect, &[u8])> {
    let mut words = [(Rect::new(0, 0, 0, 0), None::<rp_draw::TextRef>); 96];
    let mut n = 0;
    let mut clip = Rect::new(0, 0, W, crate::H);
    for c in f.cmds() {
        match *c {
            Cmd::Clip { r } | Cmd::Moving { r, .. } => clip = r,
            Cmd::Text {
                x,
                baseline,
                font,
                text,
                ..
            } => {
                let Some((l, r, t, b)) = font.ink(f.text_of(text)) else {
                    continue;
                };
                let (x, y) = (i32::from(x), i32::from(baseline));
                let (x0, y0) = ((x + l).max(0), (y + t).max(0));
                let ink = Rect::new(
                    x0 as u16,
                    y0 as u16,
                    (x + r - x0).max(0) as u16,
                    (y + b - y0).max(0) as u16,
                )
                .intersect(&clip);
                if !ink.is_empty() && n < words.len() {
                    words[n] = (ink, Some(text));
                    n += 1;
                }
            }
            Cmd::Panel { r, .. } if r.h <= 56 && r.w <= 240 => {
                let key = r.intersect(&clip);
                for &(ink, text) in &words[..n] {
                    let meets = !ink.intersect(&key).is_empty();
                    let held = ink.intersect(&key) == ink;
                    if let (true, false, Some(t)) = (meets, held, text) {
                        return Some((ink, r, f.text_of(t)));
                    }
                }
            }
            // a layer over the words (a menu, the shade, the volume sheet):
            // what lies wholly under it is hidden by it, never cut by a key
            // of the layer's own (R778: Today's line under the sheet's -)
            Cmd::Panel { r, .. } => {
                let layer = r.intersect(&clip);
                for w in &mut words[..n] {
                    if w.0.intersect(&layer) == w.0 {
                        w.1 = None;
                    }
                }
            }
            _ => {}
        }
    }
    None
}

/// The first text of `f` that stands on the bare wallpaper, no pane, key
/// or picture under it (R901: only glass is thickened as a picture needs):
/// where, and its bytes. A text scrolled out of its window is hidden, not
/// bare. Settings' test calls it; Today's ring pages name their sections on
/// the wallpaper itself, in glowing words the words check judges.
#[must_use]
pub fn bare_text(f: &Frame) -> Option<(u16, u16, &[u8])> {
    f.cmds_clipped().enumerate().find_map(|(i, (c, clip))| {
        let Cmd::Text {
            x, baseline, text, ..
        } = *c
        else {
            return None;
        };
        let y = baseline.saturating_sub(4);
        let under = |(d, dc): (&Cmd, Rect)| match *d {
            Cmd::Panel { r, .. } => r.intersect(&dc).contains_point(x, y),
            Cmd::Fill { r, color } => color >> 24 == 0xFF && r.intersect(&dc).contains_point(x, y),
            _ => false,
        };
        (clip.contains_point(x, y) && !f.cmds_clipped().take(i).any(under))
            .then(|| (x, baseline, f.text_of(text)))
    })
}

/// The first text of `f` drawn past what holds it (R469, 2026-12-03): its ink (from the font's glyph masks), the box
/// it overflows and its bytes. A text's box is the last panel or opaque shape (40 px or more each way) drawn under
/// its pen, else the screen; and its clip (a text wholly outside its clip is hidden, not cut; a moving list's window
/// is its scroll edge). A text whose pen is above the foot tabs may not reach into them, one in the content may not
/// reach up into the band. `None` when every text is whole. The host checks of every app screen call it.
#[must_use]
pub fn clipped_text(f: &Frame) -> Option<(Rect, Rect, &[u8])> {
    let mut boxes = [Rect::new(0, 0, 0, 0); 64];
    let mut nb = 0;
    // The clip now, and whether it is a moving list's window (a row
    // sliding under a scrolling list's edge is the list scrolled, not a
    // text cut: the check is of what stands still).
    let (mut clip, mut moving) = (Rect::new(0, 0, W, crate::H), false);
    // The band's rule holds on a screen that has the band.
    let banded = f
        .cmds()
        .any(|c| matches!(*c, Cmd::HGradient { r, .. } if r.y == BAND_TOP && r.h == TITLE_BAND));
    for c in f.cmds() {
        match *c {
            Cmd::Clip { r } => {
                (clip, moving) = (r, false);
                continue;
            }
            Cmd::Moving { r, .. } => {
                (clip, moving) = (r, true);
                continue;
            }
            _ => {}
        }
        let shape = match *c {
            Cmd::Panel { r, .. } => Some(r),
            Cmd::Fill { r, color } if color >> 24 == 0xFF && r.w >= 40 && r.h >= 40 => Some(r),
            _ => None,
        };
        // a shape as drawn: cut by its clip (a card under a list's window
        // ends at the window, R756), none where the clip hides it all
        if let Some(r) = shape.map(|r| r.intersect(&clip)) {
            if nb < boxes.len() && !r.is_empty() {
                boxes[nb] = r;
                nb += 1;
            }
            continue;
        }
        let Cmd::Text {
            x,
            baseline,
            font,
            text,
            ..
        } = *c
        else {
            continue;
        };
        let Some((l, r, t, b)) = font.ink(f.text_of(text)) else {
            continue;
        };
        let (x, y) = (i32::from(x), i32::from(baseline));
        let ink = (x + l, y + t, x + r, y + b);
        // Where the text starts: its ink's top left (a text that starts
        // in a card and runs out of it is the card's).
        let (px, py) = (ink.0 + 1, ink.1 + 2);
        let inside = |q: &Rect| {
            px >= i32::from(q.x)
                && px < i32::from(q.x) + i32::from(q.w)
                && py >= i32::from(q.y)
                && py < i32::from(q.y) + i32::from(q.h)
        };
        let held = |q: Rect| {
            ink.0 >= i32::from(q.x)
                && ink.2 <= i32::from(q.x) + i32::from(q.w)
                && ink.1 >= i32::from(q.y)
                && ink.3 <= i32::from(q.y) + i32::from(q.h)
        };
        // A text wholly outside its clip is hidden (under the keyboard),
        // not cut.
        let meets = ink.0 < i32::from(clip.x) + i32::from(clip.w)
            && ink.2 > i32::from(clip.x)
            && ink.1 < i32::from(clip.y) + i32::from(clip.h)
            && ink.3 > i32::from(clip.y);
        if !meets {
            continue;
        }
        // Its box: the last drawn under its pen (what it is drawn on: a
        // menu's panel over a card, a row's inside its card).
        let mut within = boxes[..nb]
            .iter()
            .rev()
            .find(|q| inside(q))
            .copied()
            .unwrap_or(Rect::new(0, 0, W, crate::H));
        // The frame's own lines: the foot tabs and the band.
        if py < i32::from(FOOT.y) && within.y + within.h > FOOT.y {
            within.h = FOOT.y.saturating_sub(within.y);
        }
        if banded && y >= i32::from(CONTENT.y) && within.y < CONTENT.y - 8 {
            let end = within.y + within.h;
            within.y = CONTENT.y - 8;
            within.h = end.saturating_sub(within.y);
        }
        let ink_r = Rect::new(
            ink.0.max(0) as u16,
            ink.1.max(0) as u16,
            (ink.2 - ink.0).max(0) as u16,
            (ink.3 - ink.1).max(0) as u16,
        );
        // In a moving list a card is cut at the window too: only across.
        let across =
            ink.0 >= i32::from(within.x) && ink.2 <= i32::from(within.x) + i32::from(within.w);
        if !(held(within) || moving && across) {
            return Some((ink_r, within, f.text_of(text)));
        }
        if !moving && !held(clip) {
            return Some((ink_r, clip, f.text_of(text)));
        }
    }
    None
}

/// A section label in spaced capitals with a hairline to the right.
pub fn section(f: &mut Frame, cx: &Ctx, y: u16, s: &[u8], c: Argb) {
    section_in(f, cx, y, s, c, WIDE);
}

/// [`section`] over cards `wide` across: its line ends with them (beside
/// Contacts' letter strip it ran on through a letter, 3.1:1).
pub fn section_in(f: &mut Frame, cx: &Ctx, y: u16, s: &[u8], c: Argb, wide: u16) {
    let w = cx.fonts.label.width(s);
    text(f, MARGIN + 4, y + 15, cx.fonts.label, c, s);
    f.push(Cmd::Tint {
        r: Rect::new(MARGIN + 12 + w, y + 9, wide.saturating_sub(16 + w), 1),
        color: alpha(c, 0x60),
    });
}

/// [`section`] laid straight on the wallpaper (Today's ring pages): the word in its font's glowing twin (R722), light
/// behind a dark word, dark behind a light one, twice as strong as elsewhere (the pick B, 2026-12-26: once left 1.9 to
/// 3.6:1 on the hardest wallpapers). Its hairline, no word, has a line of the other shade a pixel under it. Rule 0:
/// Vista and Windows 7 shadow desktop icons' labels in black whatever the label's color, and so did this until R1191:
/// the light look made the shadow's letters ink as it does every word's, and the name was black on a dark picture. One
/// copy: the compiler laid it into each of the 15 headings of Home's pages, some 11 KB of that app.
#[inline(never)]
pub fn section_on_wall(f: &mut Frame, cx: &Ctx, y: u16, s: &[u8], c: Argb) {
    let label = cx.fonts.label;
    let w = label.width(s);
    f.push(Cmd::Tint {
        r: Rect::new(MARGIN + 13 + w, y + 10, WIDE.saturating_sub(16 + w), 1),
        color: alpha(0xFF00_0000, 0x60),
    });
    f.push(Cmd::Tint {
        r: Rect::new(MARGIN + 12 + w, y + 9, WIDE.saturating_sub(16 + w), 1),
        color: alpha(c, 0x60),
    });
    let start = f.len();
    text(f, MARGIN + 4, y + 15, label.glow.unwrap_or(label), c, s);
    f.glow_twice(start);
}

/// A row of chips across `r`: the chosen one filled in `tint`.
pub fn chips(f: &mut Frame, cx: &Ctx, r: Rect, labels: &[&[u8]], chosen: usize, tint: Argb) {
    for (i, l) in labels.iter().enumerate() {
        let c = chip(r, labels.len(), i);
        // Aero glass keys; the chosen one glows blue (XP and Vista's
        // selection), whatever the app's tint.
        let _ = tint;
        key(
            f,
            cx,
            c,
            if i == chosen {
                KeyState::On
            } else {
                KeyState::Rest
            },
        );
        centred(f, c, c.y + c.h / 2 + 6, cx.fonts.label, TEXT, l);
    }
}

/// Chip `i` of `n` across `r` ([`chips`]' layout: what a tap on one hits).
#[must_use]
pub fn chip(r: Rect, n: usize, i: usize) -> Rect {
    let n = n.max(1) as u16;
    let gap = 6;
    let cw = (r.w - gap * (n - 1)) / n;
    Rect::new(r.x + i as u16 * (cw + gap), r.y, cw, r.h)
}

// ---- Design language version 3: what every app's home is built from ----

/// Where the foot tabs sit: above the softkeys, under the thumb (as
/// Weather's Now / Hourly / 10 Day). Content ends at its top.
pub const FOOT: Rect = Rect::new(0, 558, crate::W, 38);

/// A glass card with a spaced-capital label in `c` (none if empty).
pub fn card(f: &mut Frame, cx: &Ctx, r: Rect, label: &[u8], c: Argb) {
    panel(f, cx, r);
    if !label.is_empty() {
        text(f, r.x + 16, r.y + 22, cx.fonts.label, c, label);
    }
}

/// A gel key with its word (the chosen or main one glows).
pub fn gel(f: &mut Frame, cx: &Ctx, r: Rect, word: &[u8], on: bool) {
    key(f, cx, r, if on { KeyState::On } else { KeyState::Rest });
    let y = r.y + r.h / 2 + 6;
    if on {
        // White on the bright "on" glass washed out (the photos, kit
        // os-0018, 2026-12-11: ON and CHECK barely readable): the word
        // lifted by a dark shadow a pixel down and right, as Aero's
        // glass buttons set theirs.
        let w = cx.fonts.label.width(word);
        let x = r.x + r.w.saturating_sub(w) / 2;
        f.text(x + 1, y + 1, cx.fonts.label, alpha(0xFF00_1030, 0xB0), word);
    }
    centred(f, r, y, cx.fonts.label, TEXT, word);
}

/// Foot tab `i` of `n` ([`foot_tabs`]' layout: what a tap on one hits).
#[must_use]
pub fn foot_tab(n: usize, i: usize) -> Rect {
    let w = WIDE / n.max(1) as u16;
    Rect::new(MARGIN + i as u16 * w, FOOT.y + 2, w, FOOT.h - 2)
}

/// An app's views as tabs along the foot: words, the chosen one brighter
/// and underlined in the app's tint.
pub fn foot_tabs(f: &mut Frame, cx: &Ctx, words: &[&[u8]], chosen: usize, c: Argb) {
    f.push(Cmd::Tint {
        r: Rect::new(0, FOOT.y, crate::W, 1),
        color: alpha(TEXT, 0x30),
    });
    for (i, word) in words.iter().enumerate() {
        let r = foot_tab(words.len(), i);
        centred(
            f,
            r,
            r.y + 24,
            cx.fonts.ui,
            if i == chosen { TEXT } else { DIM },
            word,
        );
        if i == chosen {
            f.push(Cmd::Fill {
                r: Rect::new(r.x + 12, r.y + r.h - 3, r.w - 24, 3),
                color: c,
            });
        }
    }
}

/// [`foot_tabs`] with the chosen one a lit glass key, no line under it
/// (Music's, R805: the pick N1).
pub fn foot_keys(f: &mut Frame, cx: &Ctx, words: &[&[u8]], chosen: usize) {
    for (i, word) in words.iter().enumerate() {
        let r = foot_tab(words.len(), i);
        if i == chosen {
            let k = Rect::new(r.x + 2, r.y, r.w - 4, r.h - 2);
            key(f, cx, k, KeyState::On);
        }
        centred(f, r, r.y + 24, cx.fonts.ui, TEXT, word);
    }
}

/// A stat tile: a small card with an accent bar, a label and one number
/// in the numerals' font.
pub fn stat(f: &mut Frame, cx: &Ctx, r: Rect, label: &[u8], value: &[u8], c: Argb) {
    panel(f, cx, r);
    let x = if plain() {
        r.x + 10
    } else {
        colour_bar(f, r, c);
        r.x + 16
    };
    text(f, x, r.y + 22, cx.fonts.label, DIM, label);
    text(f, x, r.y + r.h - 10, cx.fonts.num, TEXT, value);
}

/// An accent as a picture painted for this look should use it (pictures
/// aren't recoloured by the look's pass): the accent in the dark, its
/// window twin in the light.
#[must_use]
pub fn painted(cx: &Ctx, c: Argb) -> Argb {
    if cx.look.light {
        window_twin(c, false).unwrap_or(c)
    } else {
        c
    }
}

/// A gauge's track for this look: faint light on the dark glass, faint
/// slate on the white.
#[must_use]
pub fn track(cx: &Ctx) -> Argb {
    if cx.look.light {
        0x3040_5068
    } else {
        alpha(TEXT, 0x38)
    }
}

/// A ring gauge painted into `px` (`size` x `size`): a `track` all the way
/// round and `fill` over `part` of 256 of it, clockwise from the top, both
/// `thick` px wide, edges blended by coverage; a soft gloss on its upper
/// left (the Aero light). Design-language.md version 3: an app's numbers
/// are drawn, as Weather draws its dials, not only written.
pub fn paint_ring(px: &mut [Argb], size: u16, thick: u16, part: u16, fill: Argb, track: Argb) {
    let s = i32::from(size);
    let (outer, inner) = (s * 8 - 8, s * 8 - 8 - i32::from(thick) * 16);
    for y in 0..s {
        for x in 0..s {
            // The pixel's centre from the ring's, in 1/16 px.
            let (dx, dy) = (x * 16 + 8 - s * 8, y * 16 + 8 - s * 8);
            let d2 = dx * dx + dy * dy;
            // Off the ring by more than its blend: nothing, no root taken.
            let hole = inner - ROOT_OFF;
            if d2 > (outer + ROOT_OFF) * (outer + ROOT_OFF) || hole > 0 && d2 < hole * hole {
                px[(y * s + x) as usize] = 0;
                continue;
            }
            // An integer square root (Newton, three steps from a good guess).
            let mut d = (dx.abs().max(dy.abs()) + dx.abs().min(dy.abs()) / 2).max(1);
            for _ in 0..3 {
                // Never 0: an odd size has a pixel at the very middle.
                d = ((d + d2 / d) / 2).max(1);
            }
            // Coverage: a pixel's width of blend at each edge.
            let cover = ((outer - d).clamp(0, 16) * (d - inner).clamp(0, 16)) as u32;
            if cover == 0 {
                px[(y * s + x) as usize] = 0;
                continue;
            }
            // The angle clockwise from the top, 0-1023 a turn: an octant's
            // angle is near enough its tangent (within 4 degrees: a gauge,
            // not a protractor).
            let (ax, ay) = (dx.abs(), dy.abs());
            let t = if ax.max(ay) == 0 {
                0
            } else {
                ax.min(ay) * 128 / ax.max(ay)
            };
            let in_quadrant = if ax < ay { t } else { 256 - t };
            let turn = match (dx >= 0, dy < 0) {
                (true, true) => in_quadrant,
                (true, false) => 512 - in_quadrant,
                (false, false) => 512 + in_quadrant,
                (false, true) => 1024 - in_quadrant,
            };
            let on = turn * 256 < i32::from(part) * 1024;
            let c = if on { fill } else { track };
            // Gloss: lighter toward the upper left.
            let gloss = ((-(dx + dy)).clamp(0, s * 8) * 60 / (s * 8)) as u8;
            let c = if on { mix(c, 0xFFFF_FFFF, gloss) } else { c };
            let a = (c >> 24) * cover / 256;
            px[(y * s + x) as usize] = (c & 0x00FF_FFFF) | (a << 24);
        }
    }
}

/// [`paint_ring`] into a new picture of the store.
pub fn ring(pics: &Pics, size: u16, thick: u16, part: u16, fill: Argb, track: Argb) -> Option<Pic> {
    let p = pics.alloc(size, size)?;
    pics.write(p, |px| paint_ring(px, size, thick, part, fill, track));
    Some(p)
}

/// A glossy disc (an avatar's, a colour well's): `fill` with the Aero
/// light on its upper half and a darker foot, edges blended by coverage.
///
/// The PXA270 has no divide instruction and a root is three of them, so
/// the distance is taken only in the rim's few pixels, the rest is told by
/// its square, a row's color is mixed once and the glow once for its two
/// sides: Contacts' 16 discs were most of its first frame's 100 ms
/// (today-0134). The picture is the plain sum's, every pixel (a test).
pub fn paint_gloss_disc(px: &mut [Argb], size: u16, fill: Argb) {
    let s = i32::from(size);
    let r = s * 8 - 4;
    let (clear, rim) = (r + ROOT_OFF, (r - 20 - ROOT_OFF).max(0));
    let (clear, rim) = (clear * clear, rim * rim);
    let area = (s * s).max(1);
    for y in 0..s {
        // Top to foot: lit, the colour, gently shaded; the gel's
        // highlight a soft glow over the top that fades to nothing
        // (R732: its cap ended in a hard line across the middle and
        // the foot was shaded 27% to black, so on the X51v a swatch
        // read as two colours split by a dark band; a swatch is its
        // colour, whole: the middle third is the fill itself).
        let v = y * 256 / s;
        let band = if v < 96 {
            mix(fill, 0xFFFF_FFFF, ((96 - v) * 60 / 96) as u8)
        } else if v > 160 {
            mix(fill, 0xFF00_0000, ((v - 160) * 36 / 96) as u8)
        } else {
            fill
        };
        let dy = y * 16 + 8 - s * 8;
        let gy = dy + s * 4;
        for x in 0..s - s / 2 {
            let dx = x * 16 + 8 - s * 8;
            let d2 = dx * dx + dy * dy;
            let out = if d2 > clear {
                0
            } else {
                let mut c = band;
                // the glow: an ellipse over the top quarter, strongest at
                // its centre, nothing at its edge
                let e = dx * dx / 4 + gy * gy;
                if e < 16 * area {
                    c = mix(c, 0xFFFF_FFFF, ((16 - e / area) * 4) as u8);
                }
                let mut cover = 16;
                if d2 >= rim {
                    let d = near_root(dx, dy, d2);
                    cover = (r - d).clamp(0, 16) as u32;
                    // A thin dark rim.
                    if r - d < 20 {
                        c = mix(c, 0xFF00_0000, 60);
                    }
                }
                if cover == 0 {
                    0
                } else {
                    (c & 0x00FF_FFFF) | ((0xFF * cover / 16) << 24)
                }
            };
            px[(y * s + x) as usize] = out;
            px[(y * s + s - 1 - x) as usize] = out;
        }
    }
}

/// How far (in 1/16 px) [`near_root`] may be off, and more.
const ROOT_OFF: i32 = 4;

/// `d2`'s root, the length of (`dx`, `dy`): Newton, three steps from a good
/// guess; never 0 (an odd size has a pixel at the very middle).
fn near_root(dx: i32, dy: i32, d2: i32) -> i32 {
    let (a, b) = (dx.abs(), dy.abs());
    let mut d = (a.max(b) + a.min(b) / 2).max(1);
    for _ in 0..3 {
        d = ((d + d2 / d) / 2).max(1);
    }
    d
}

/// [`paint_gloss_disc`] into a new picture of the store.
pub fn gloss_disc(pics: &Pics, size: u16, fill: Argb) -> Option<Pic> {
    let p = pics.alloc(size, size)?;
    pics.write(p, |px| paint_gloss_disc(px, size, fill));
    Some(p)
}

/// What a tap can hit, recorded as a screen is drawn (2026-11-14): each
/// thing drawn that looks tappable adds its rectangle, so nothing drawn is
/// left without a target and the tap code never repeats the layout. The
/// last added wins (drawn on top).
pub struct Hits<T: Copy, const N: usize> {
    at: [(Rect, Option<T>); N],
    n: usize,
}

impl<T: Copy, const N: usize> Default for Hits<T, N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Copy, const N: usize> Hits<T, N> {
    /// None yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            at: [(Rect::new(0, 0, 0, 0), None); N],
            n: 0,
        }
    }

    /// Forgets the last drawing's (at the start of a draw).
    pub fn clear(&mut self) {
        self.n = 0;
    }

    /// `r` taps as `t` (past `N` the rest are dropped; size `N` for the
    /// busiest screen, a test checks it).
    pub fn add(&mut self, r: Rect, t: T) {
        if self.n < N {
            self.at[self.n] = (r, Some(t));
            self.n += 1;
        }
    }

    /// What a tap at (`x`, `y`) hits: the last added there.
    #[must_use]
    pub fn at(&self, x: u16, y: u16) -> Option<T> {
        self.at[..self.n]
            .iter()
            .rev()
            .find(|(r, _)| r.contains_point(x, y))
            .and_then(|(_, t)| *t)
    }

    /// A tap that touched no target, nothing else of the screen's taking
    /// it either: the nearest within [`TAP_SLOP`] (R884: today-0162..0179's
    /// ignored taps, most a few pixels off a row). Asked last, after every
    /// key of the screen's own (a list's more-below key is no target here).
    #[must_use]
    pub fn near(&self, x: u16, y: u16) -> Option<T> {
        let all = &self.at[..self.n];
        let off = |a: u16, lo: u16, len: u16| {
            let hi = lo.saturating_add(len.saturating_sub(1));
            lo.saturating_sub(a).max(a.saturating_sub(hi))
        };
        all.iter()
            .rev()
            .filter_map(|(r, t)| {
                let d = off(x, r.x, r.w).max(off(y, r.y, r.h));
                (d <= TAP_SLOP).then_some((d, (*t)?))
            })
            .min_by_key(|(d, _)| *d)
            .map(|(_, t)| t)
    }

    /// Where a target `f` accepts was drawn (the last added), if one was.
    #[must_use]
    pub fn find_by(&self, f: impl Fn(T) -> bool) -> Option<Rect> {
        self.at[..self.n]
            .iter()
            .rev()
            .find(|(_, h)| h.is_some_and(&f))
            .map(|(r, _)| *r)
    }

    /// Where `t` was drawn (the last added), if it was.
    #[must_use]
    pub fn find(&self, t: T) -> Option<Rect>
    where
        T: PartialEq,
    {
        self.at[..self.n]
            .iter()
            .rev()
            .find(|(_, h)| *h == Some(t))
            .map(|(r, _)| *r)
    }

    /// Every target with its rectangle, as drawn.
    pub fn each(&self) -> impl Iterator<Item = (Rect, T)> + '_ {
        self.at[..self.n].iter().filter_map(|&(r, t)| Some((r, t?)))
    }

    /// Every target's rectangle, as drawn (what [`Focus`] walks).
    pub fn rects(&self) -> impl Iterator<Item = Rect> + '_ {
        self.at[..self.n].iter().map(|(r, _)| *r)
    }

    /// How many were added (tests: under `N`).
    #[must_use]
    pub const fn len(&self) -> usize {
        self.n
    }

    /// Whether none were.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.n == 0
    }

    /// The target `focus` is on, as last drawn: kept before a draw clears
    /// these, for [`Self::follow`] after it.
    #[must_use]
    pub fn held(&self, focus: &Focus) -> Option<T> {
        let r = focus.rect()?;
        self.at[..self.n]
            .iter()
            .rev()
            .find(|(t, _)| *t == r)
            .and_then(|(_, t)| *t)
    }

    /// After a draw: the focus put back on the target it held, wherever
    /// the screen now drew it (the photos, kit os-0018, 2026-12-11: the
    /// ring kept its old place on screen while a card above grew, and
    /// sat across half of two rows). A target no longer drawn leaves the
    /// focus on the one nearest its old place, never on nothing.
    pub fn follow(&self, focus: &mut Focus, held: Option<T>)
    where
        T: PartialEq,
    {
        let Some(old) = focus.rect() else { return };
        if let Some(r) = held.and_then(|h| self.find(h)) {
            focus.set(r);
            return;
        }
        if self.rects().any(|r| r == old) {
            return;
        }
        let mid = |r: Rect| {
            (
                i32::from(r.x) + i32::from(r.w) / 2,
                i32::from(r.y) + i32::from(r.h) / 2,
            )
        };
        let (ox, oy) = mid(old);
        let near = self
            .rects()
            .filter(|r| r.w > 0 && r.h > 0)
            .min_by_key(|&r| {
                let (x, y) = mid(r);
                (x - ox).abs() + (y - oy).abs()
            });
        match near {
            Some(r) => focus.set(r),
            None => focus.clear(),
        }
    }

    /// Forgets those added after the first `n` (a frame that draws two
    /// screens, a zoom's, keeps only the targets of the one arriving).
    pub fn keep(&mut self, n: usize) {
        self.n = self.n.min(n);
    }
}

/// The D-pad's place on a screen (R203: the D-pad works in every app):
/// one of the screen's stylus targets, walked by the arrows, tapped by the
/// centre. Built on the targets a screen already records, so a screen
/// never keeps a second layout for the keys and nothing tappable is out
/// of the D-pad's reach. Windows Mobile walks its controls in tab order
/// whatever the arrow; this goes to the nearest target the arrow points
/// at, as a TV's remote does.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Focus(Option<Rect>);

impl Focus {
    /// Nothing focused (a tap, or another screen).
    pub fn clear(&mut self) {
        self.0 = None;
    }

    /// The focused target.
    #[must_use]
    pub const fn rect(&self) -> Option<Rect> {
        self.0
    }

    /// The point a focus on `r` taps ([`Self::point`]'s, to ask whether
    /// the focus is on `r`).
    #[must_use]
    pub fn at(r: Rect) -> Option<(u16, u16)> {
        Self(Some(r)).point()
    }

    /// The focus put on target `r` (where a screen says the arrows start,
    /// or the same target after the screen moved it).
    pub fn set(&mut self, r: Rect) {
        self.0 = Some(r);
    }

    /// The point the centre key taps: the focused target's middle.
    #[must_use]
    pub fn point(&self) -> Option<(u16, u16)> {
        self.0.map(|r| (r.x + r.w / 2, r.y + r.h / 2))
    }

    /// An arrow `k` among `rects`: the nearest target that way (the first
    /// press: the topmost, leftmost). False when `k` is no arrow or
    /// nothing lies that way (the focus stays).
    pub fn step(&mut self, k: crate::Key, mut rects: impl Iterator<Item = Rect>) -> bool {
        self.step_in(k, &mut rects)
    }

    /// [`Self::step`]'s one copy: the targets read through `dyn`, so an
    /// app's long chain of target lists isn't compiled into the search
    /// (Calendar's was 6.5 KB of step and ring, its program past the
    /// shell's 192 KiB buffer, R414, 2026-11-25).
    #[inline(never)]
    fn step_in(&mut self, k: crate::Key, rects: &mut dyn Iterator<Item = Rect>) -> bool {
        use crate::Key;
        if !matches!(k, Key::Up | Key::Down | Key::Left | Key::Right) {
            return false;
        }
        // How far apart two spans lie: 0 only where they overlap, 1 where
        // they touch (the cells of a grid touch: counted as overlapping,
        // right of a month's cell was the cell a row up, and some days
        // were out of reach; found by Calendar's reach test).
        let gap = |a: u16, al: u16, b: u16, bl: u16| {
            let (a, b) = (i32::from(a), i32::from(b));
            (b - a - i32::from(al) + 1)
                .max(a - b - i32::from(bl) + 1)
                .max(0)
        };
        let mid = |r: Rect| {
            (
                i32::from(r.x) + i32::from(r.w) / 2,
                i32::from(r.y) + i32::from(r.h) / 2,
            )
        };
        let mut best: Option<(i32, Rect)> = None;
        for r in rects
            .into_iter()
            .filter(|r| r.w > 0 && r.h > 0 && Some(*r) != self.0)
        {
            let (x, y) = mid(r);
            let score = match self.0 {
                None => y * 4 + x,
                Some(from) => {
                    let (fx, fy) = mid(from);
                    let (gx, gy) = (gap(from.x, from.w, r.x, r.w), gap(from.y, from.h, r.y, r.h));
                    // That way at all (its middle past the focus's); then
                    // the gap along the arrow, the gap off its line three
                    // times as dear, and anything in the focused target's
                    // own beam before anything beside it (a tile under a
                    // wide card is straight below it wherever it sits; a
                    // box inside its row is straight left of the row).
                    let (ahead, along, off) = match k {
                        Key::Down => (y - fy, gy, gx),
                        Key::Up => (fy - y, gy, gx),
                        Key::Right => (x - fx, gx, gy),
                        _ => (fx - x, gx, gy),
                    };
                    // Past the focused target's edge that way, or in
                    // its beam (a box inside its row): a tile up and to
                    // the left is not "left".
                    let beyond = match k {
                        Key::Down => r.y >= from.y + from.h,
                        Key::Up => r.y + r.h <= from.y,
                        Key::Right => r.x >= from.x + from.w,
                        _ => r.x + r.w <= from.x,
                    };
                    if ahead < 4 || !(beyond || off == 0) {
                        continue;
                    }
                    along + 3 * off + if off > 0 { 4096 } else { 0 }
                }
            };
            if best.is_none_or(|(b, _)| score < b) {
                best = Some((score, r));
            }
        }
        match best {
            Some((_, r)) => {
                self.0 = Some(r);
                true
            }
            None => false,
        }
    }

    /// The focus ring round the focused target, while it is one of
    /// `rects` (none once the screen changed under it).
    pub fn ring(&self, f: &mut Frame, mut rects: impl Iterator<Item = Rect>) {
        self.ring_in(f, &mut rects);
    }

    /// [`Self::ring`]'s one copy (as [`Self::step_in`]).
    #[inline(never)]
    fn ring_in(&self, f: &mut Frame, rects: &mut dyn Iterator<Item = Rect>) {
        let Some(r) = self.0 else { return };
        if Iterator::any(&mut { rects }, |q| q == r) {
            focus_ring(f, r);
        }
    }
}

/// The D-pad's focus ring round `r`: two rings just outside it, the one
/// look every screen's focus has (full-screen-apps.md F8). For a screen
/// that keeps its own focus (a list's chosen row) rather than a [`Focus`];
/// a field being typed in keeps its own single edge.
#[inline(never)]
pub fn focus_ring(f: &mut Frame, r: Rect) {
    for grow in [1u16, 2] {
        f.push(Cmd::Outline {
            r: Rect::new(
                r.x.saturating_sub(grow),
                r.y.saturating_sub(grow),
                r.w + 2 * grow,
                r.h + 2 * grow,
            ),
            color: FOCUS,
        });
    }
}

/// The 4-bit-free antialiased disc: `px` is `size` x `size` ARGB, filled
/// with `fill` inside the circle (and a `ring` of 2 px if given),
/// transparent outside, edges blended by coverage.
pub fn paint_disc(px: &mut [Argb], size: u16, fill: Argb, ring: Option<Argb>) {
    paint_disc_as(px, size, fill, ring, true);
}

/// Where a native game's sunrise rises (R1459, F of the choices): behind an
/// icon of 24, 32 or 48, or over a card's lower edge.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Rise {
    /// Behind a list's icon.
    Icon24,
    /// Behind a middling one.
    Icon32,
    /// Behind the desktop's.
    Icon48,
    /// Under a game's card.
    Card,
}

impl Rise {
    /// Half its width, its rows above the horizon and below it.
    const fn reach(self) -> (i32, i32, i32) {
        match self {
            Self::Icon24 => (16, 5, 6),
            Self::Icon32 => (22, 7, 8),
            Self::Icon48 => (32, 10, 12),
            Self::Card => (72, 20, 14),
        }
    }
}

/// The light a game made for RetroPane has under it, and an old program's
/// has not: no words, no badge. Its middle at `x`, its horizon at `y`; drawn
/// before an icon (it rises from behind it), after a card.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub fn sunrise(f: &mut Frame, cx: &Ctx, k: Rise, x: u16, y: i32) {
    let Some(pic) = cx.pics.and_then(|p| cx.shapes.sunrise(p, k)) else {
        return;
    };
    let (half, up, _) = k.reach();
    let x = x.checked_sub(half as u16);
    if let (Some(x), Ok(y)) = (x, i16::try_from(y - up)) {
        f.push(Cmd::Pic { x, y, pic });
    }
}

/// The startup globe's light: blue, white at its heart, gone at every edge.
/// In whole numbers, `(1 - d^2)^2` each way, which is as soft as a true
/// glow's and is nothing where the picture ends, so no edge can show.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(crate) fn paint_sunrise(pics: &Pics, k: Rise) -> Option<Pic> {
    const BLUE: u32 = 0x26_80FF;
    const HEART: u32 = 0xEC_F6FF;
    // of 256: how strong at `d` of `reach`
    const fn soft(d: i32, reach: i32) -> u32 {
        if d >= reach || d <= -reach {
            return 0;
        }
        let u = (256 - d * d * 256 / (reach * reach)) as u32;
        (u * u) >> 8
    }
    let (half, up, down) = k.reach();
    let p = pics.alloc(2 * half as u16, (up + down) as u16)?;
    pics.write(p, |px| {
        for (row, y) in px.chunks_exact_mut(2 * half as usize).zip(-up..) {
            let tall = if y < 0 { up } else { down };
            for (o, x) in row.iter_mut().zip(-half..) {
                // (the heart: a third as wide, a quarter as tall)
                let glow = (soft(x, half) * soft(y, tall) * 217) >> 16;
                let heart = (soft(x * 5, half * 2) * soft(y * 4, tall) * 230) >> 16;
                let a = glow + heart - glow * heart / 255;
                let tint = (heart * 255).checked_div(a).unwrap_or(0);
                let c = mix(BLUE, HEART, tint.min(255) as u8);
                *o = if a == 0 { 0 } else { a << 24 | c & 0xFF_FFFF };
            }
        }
    });
    Some(p)
}

/// A flat disc, no highlight: the rounded corners of a flat shape (a
/// sheet of paper, a bar) are quarters of one (the orb's gloss showed as
/// an arc in every corner, 2026-11-14).
pub fn flat_disc(pics: &Pics, size: u16, fill: Argb) -> Option<Pic> {
    let p = pics.alloc(size, size)?;
    pics.write(p, |px| paint_disc_as(px, size, fill, None, false));
    Some(p)
}

fn paint_disc_as(px: &mut [Argb], size: u16, fill: Argb, ring: Option<Argb>, orb: bool) {
    let s = i32::from(size);
    // Radius and the ring's inner radius, in 1/16 px.
    let r = s * 8;
    let inner = r - 32;
    for y in 0..s {
        for x in 0..s {
            // Coverage from a 4 x 4 grid of samples in the pixel, counted
            // only where an edge crosses it (each sample lies within 9 of
            // the pixel's middle): the middle says the rest whole.
            let (mx, my) = (x * 16 + 8 - r, y * 16 + 8 - r);
            let m2 = mx * mx + my * my;
            let within = |k: i32| k > 0 && m2 <= k * k;
            let mut cover = 0u32;
            let mut ring_cover = 0u32;
            let whole = if !within(r + 9) {
                true
            } else if within(inner - 9) || ring.is_none() && within(r - 9) {
                cover = 16;
                true
            } else {
                false
            };
            for sy in 0..if whole { 0 } else { 4 } {
                for sx in 0..4 {
                    let dx = (x * 16 + sx * 4 + 2) - r;
                    let dy = (y * 16 + sy * 4 + 2) - r;
                    let d2 = dx * dx + dy * dy;
                    if d2 <= r * r {
                        cover += 1;
                        if ring.is_some() && d2 > inner * inner {
                            ring_cover += 1;
                        }
                    }
                }
            }
            let i = (y * s + x) as usize;
            px[i] = if cover == 0 {
                0
            } else {
                let base = if ring_cover * 2 >= cover {
                    ring.unwrap_or(fill)
                } else {
                    fill
                };
                // The Aero orb: a soft highlight over the upper part, an
                // ellipse lit from above, and the lower edge a shade deeper.
                let lit = if orb && ring.is_none() {
                    let (hx, hy) = (x * 2 - s, y * 4 - s);
                    let d = (hx * hx + hy * hy) as u32;
                    let r2 = (s * s) as u32;
                    if y * 2 < s && d < r2 {
                        110 - 110 * d / r2
                    } else {
                        0
                    }
                } else {
                    0
                };
                let shade = if orb && ring.is_none() && y * 4 > s * 3 {
                    24
                } else {
                    0
                };
                let ch = |sh: u32| {
                    let v = (base >> sh) & 0xFF;
                    let v = v + (255 - v) * lit / 255;
                    (v * (255 - shade) / 255) << sh
                };
                let a = (base >> 24) * cover / 16;
                ch(16) | ch(8) | ch(0) | (a << 24)
            };
        }
    }
}

/// A disc picture of `size` (one of [`PIC_CLASSES`]) in `fill`, with an
/// optional ring: painted once, then only placed.
#[must_use]
pub fn disc(pics: &Pics, size: u16, fill: Argb, ring: Option<Argb>) -> Option<Pic> {
    let p = pics.alloc(size, size)?;
    pics.write(p, |px| paint_disc(px, size, fill, ring));
    Some(p)
}

/// The initials of a name: the first letter of its first two words, in
/// capitals ("Grace Hopper" is "GH").
#[must_use]
pub fn initials(name: &[u8]) -> crate::Text<6> {
    let mut out = crate::Text::EMPTY;
    let mut n = 0;
    for w in name.split(|&b| b == b' ').filter(|w| !w.is_empty()) {
        let letter = crate::words::folded(w)
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric());
        if n < 2
            && letter
            && let Some(c) = char::from_u32(rp_draw::char_at(w).0)
        {
            out.put(crate::words::upper(c));
            n += 1;
        }
    }
    out
}

/// A person's disc in this look: in the dark one `c` at 80% of its light,
/// halfway between the bright discs, too loud there, and the deep ones made
/// for white letters (the pick C, 2026-12-26, R1174); the light look's as
/// they were.
#[must_use]
pub fn person_disc(cx: &Ctx, c: Argb) -> Argb {
    if cx.look.light {
        c
    } else {
        mix(c, 0xFF00_0000, 51)
    }
}

/// The initials on it: the light look's ink in both (white read 1.4 to
/// 2:1; this 4.3 or better, 3 wanted of letters this large).
#[must_use]
pub fn person_ink(cx: &Ctx) -> Argb {
    if cx.look.light {
        TEXT
    } else {
        keep(0xFF06_0503)
    }
}

/// An avatar: the disc picture `pic` (in the person's colour,
/// [`person_disc`]) at x, y with the initials over it in `font`.
#[allow(clippy::too_many_arguments)]
pub fn avatar(
    f: &mut Frame,
    cx: &Ctx,
    pic: Option<Pic>,
    x: u16,
    y: u16,
    size: u16,
    font: &'static Font,
    name: &[u8],
) {
    if let Some(pic) = pic {
        f.push(Cmd::Pic {
            x,
            y: y as i16,
            pic,
        });
    }
    let ini = initials(name);
    let base = y + size / 2 + u16::from(font.ascent) * 2 / 5;
    let ink = person_ink(cx);
    centred(f, Rect::new(x, y, size, size), base, font, ink, ini.get());
}

/// The round tick box at x, y (24 px): `ring` open, `full` ticked (both
/// pictures from [`disc`]), with the tick drawn over a full one.
pub fn round_check(
    f: &mut Frame,
    cx: &Ctx,
    x: u16,
    y: u16,
    ring: Option<Pic>,
    full: Option<Pic>,
    done: bool,
) {
    let pic = if done { full } else { ring };
    if let Some(pic) = pic {
        f.push(Cmd::Pic {
            x,
            y: y as i16,
            pic,
        });
    }
    if done {
        centred(
            f,
            Rect::new(x, y, 24, 24),
            y + 18,
            cx.fonts.ui,
            0xFF10_1418,
            b"v",
        );
    }
}

/// A small dot picture placed at x, y.
pub fn dot(f: &mut Frame, pic: Option<Pic>, x: u16, y: u16) {
    if let Some(pic) = pic {
        f.push(Cmd::Pic {
            x,
            y: y as i16,
            pic,
        });
    }
}

/// A thin progress ring drawn as a bar under a label (rings are pictures
/// the app paints; this is the bar form for rows).
pub fn progress_bar(f: &mut Frame, r: Rect, done: u16, of: u16, c: Argb) {
    // Opaque: a translucent track is laid over the wallpaper, not the
    // panel under it (see `tinted`).
    f.push(Cmd::Fill {
        r,
        color: mix(0xFF14_181E, TEXT, 0x40),
    });
    if of > 0 {
        let w = (u32::from(r.w) * u32::from(done.min(of)) / u32::from(of)) as u16;
        f.push(Cmd::Fill {
            r: Rect::new(r.x, r.y, w, r.h),
            color: c,
        });
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::Key;

    /// A slab's round ends: the same at both sides, the foot's the top's
    /// upside down, clear at the tips, a whole four fifths along the
    /// straight, nothing past its width; and both widths kept at once.
    #[test]
    fn a_slab_s_ends_are_one_curve_turned() {
        let block = std::vec![0; Pics::words(&PIC_CLASSES)].leak();
        let pics = Pics::new(block, &PIC_CLASSES);
        let mut rounds = Rounds::NEW;
        for w in [460u16, 444] {
            let [top, foot] = [false, true].map(|foot| rounds.end(&pics, w, foot).unwrap());
            let at = |pic, x: u16, y: u16| {
                let k = usize::from(y * SLAB_END.0 + x / 8);
                let b = pics.read(pic, |px| px[k]).unwrap().to_le_bytes();
                b[usize::from(x % 8 / 2)] >> (4 * ((x % 2) ^ 1)) & 15
            };
            for (x, y) in (0..ROUND).flat_map(|y| (0..464).map(move |x| (x, y))) {
                let n = at(top, x, y);
                assert_eq!(n, at(foot, x, ROUND - 1 - y), "({x}, {y})");
                match x {
                    x if x >= w => assert_eq!(n, 0, "past it"),
                    10.. if x < w - 10 => assert_eq!(n, 12, "({x}, {y})"),
                    _ => assert_eq!(n, at(top, w - 1 - x, y), "({x}, {y})"),
                }
            }
            assert_eq!([0, 1, 2, 3].map(|x| at(top, x, 0)), [0; 4]);
            assert_eq!([1, 2, 3].map(|x| at(top, x, 7)), [12; 3]);
        }
        let had = rounds.0;
        for (k, w) in [(0, 460), (1, 460), (2, 444), (3, 444)] {
            let pic = rounds.end(&pics, w, k % 2 == 1);
            assert_eq!(pic, had[k].map(|h| h.1), "made once");
        }
    }

    #[test]
    fn the_dpad_goes_to_the_nearest_target_the_arrow_points_at() {
        // A wide card over two columns of three tiles, a row under them.
        let mut hits: Hits<u8, 16> = Hits::new();
        hits.add(Rect::new(16, 40, 448, 100), 0);
        for k in 0..6u8 {
            let (c, r) = (u16::from(k % 2), u16::from(k / 2));
            hits.add(Rect::new(16 + c * 228, 150 + r * 70, 220, 60), 1 + k);
        }
        hits.add(Rect::new(16, 370, 448, 40), 7);
        let mut fo = Focus::default();
        let go = |fo: &mut Focus, k| {
            assert!(fo.step(k, hits.rects()), "{k:?}");
            let (x, y) = fo.point().unwrap();
            hits.at(x, y).unwrap()
        };
        // The first press: the top; down the left column; across; down to
        // the row; up comes back to a tile; nothing lies left of the left.
        assert_eq!(go(&mut fo, Key::Down), 0);
        assert_eq!(go(&mut fo, Key::Down), 1);
        assert_eq!(go(&mut fo, Key::Right), 2);
        assert_eq!(go(&mut fo, Key::Down), 4);
        assert_eq!(go(&mut fo, Key::Down), 6);
        assert_eq!(go(&mut fo, Key::Down), 7);
        assert_eq!(go(&mut fo, Key::Up), 5);
        assert!(!fo.step(Key::Left, hits.rects()));
        assert!(!fo.step(Key::Enter, hits.rects()));
        // Every target is within the arrows' reach from the first press.
        let mut seen = [false; 8];
        let mut todo = std::vec![Focus::default()];
        while let Some(from) = todo.pop() {
            for k in [Key::Up, Key::Down, Key::Left, Key::Right] {
                let mut fo = from;
                if fo.step(k, hits.rects()) {
                    let (x, y) = fo.point().unwrap();
                    let t = usize::from(hits.at(x, y).unwrap());
                    if !seen[t] {
                        seen[t] = true;
                        todo.push(fo);
                    }
                }
            }
        }
        assert!(seen.iter().all(|&s| s), "{seen:?}");
    }
}

#[cfg(test)]
mod round_tests {
    extern crate std;
    use super::{paint_gloss_disc, paint_ring};

    /// An odd size has a pixel at the very middle, zero from the centre:
    /// the square root's steps divided by it (found by the music
    /// mock-ups' 25 px hub, 2026-12-12: a divide by zero on the device
    /// is a stopped program).
    #[test]
    fn a_disc_and_a_ring_of_any_size_paint() {
        for size in 1..=41u16 {
            let n = usize::from(size) * usize::from(size);
            let mut px = std::vec![0u32; n];
            paint_gloss_disc(&mut px, size, 0xFF40_80C0);
            if size >= 3 {
                assert_ne!(px[n / 2] >> 24, 0, "a {size} px disc's middle is filled");
            }
            paint_ring(&mut px, size, 2, 128, 0xFF40_80C0, 0x4040_80C0);
        }
    }
}

#[cfg(test)]
mod pager_tests {
    use super::{page_rows, pages};

    #[test]
    fn page_rows_cover_every_row_once() {
        for n in 0..30 {
            for rows in 1..10 {
                let mut seen = 0;
                for p in 0..pages(n, rows) {
                    let r = page_rows(n, rows, p);
                    assert_eq!(r.start, seen);
                    assert!(r.len() <= rows);
                    seen = r.end;
                }
                assert_eq!(seen, n);
                assert!(
                    page_rows(n, rows, pages(n, rows)).is_empty(),
                    "past the last: none"
                );
            }
        }
        assert_eq!(pages(0, 8), 1, "an empty list is one page");
    }
}

#[cfg(test)]
mod sunrise_tests {
    extern crate std;
    use super::*;

    /// A light with an edge would be a box behind the icon.
    #[test]
    fn a_sunrise_is_nothing_at_every_edge_and_whitest_at_its_heart() {
        let words = std::vec![0; Pics::words(&PIC_CLASSES)].into_boxed_slice();
        let pics = Pics::new(std::boxed::Box::leak(words), &PIC_CLASSES);
        for k in [Rise::Icon24, Rise::Icon32, Rise::Icon48, Rise::Card] {
            let p = paint_sunrise(&pics, k).unwrap();
            let px: std::vec::Vec<u32> = pics.read(p, <[u32]>::to_vec).unwrap();
            let (w, up) = (usize::from(p.w), k.reach().1 as usize);
            let a = |x: usize, y: usize| px[y * w + x] >> 24;
            for x in 0..w {
                assert!(a(x, 0) <= 2 && a(x, usize::from(p.h) - 1) <= 24, "{k:?}");
            }
            for y in 0..usize::from(p.h) {
                assert!(a(0, y) <= 2 && a(w - 1, y) <= 6, "{k:?} {}", a(w - 1, y));
            }
            let heart = px[up * w + w / 2];
            assert!(
                heart >> 24 > 225 && heart & 0xFF_0000 > 0xC0_0000,
                "{heart:x}"
            );
            assert_eq!(a(w / 2 - 5, up), a(w / 2 + 5, up), "as wide each way");
        }
    }
}

#[cfg(test)]
mod clip_tests {
    //! [`clipped_text`] (R469): the check every app screen is held to.
    extern crate std;
    use super::*;
    use rp_draw::{Font, Glyph};

    /// A 10 px wide, 12 px tall glyph for every character.
    static GLYPHS: [Glyph; 95] = [Glyph {
        w: 10,
        h: 12,
        left: 0,
        top: 12,
        advance: 10,
        cover: &[],
        sub: 0,
    }; 95];
    static FONT: Font = Font {
        line: 16,
        ascent: 12,
        first: 32,
        glyphs: &GLYPHS,
        glow: None,
        glows: false,
        more: None,
    };

    fn frame() -> std::boxed::Box<Frame> {
        std::boxed::Box::new(Frame::new())
    }

    #[test]
    fn a_text_inside_its_card_passes() {
        let mut f = frame();
        f.push(Cmd::Fill {
            r: Rect::new(16, 200, 200, 60),
            color: 0xFF20_2020,
        });
        f.text(30, 230, &FONT, TEXT, b"Hello");
        assert!(clipped_text(&f).is_none());
    }

    #[test]
    fn a_text_past_its_cards_edge_fails_both_ways() {
        // Past the right edge.
        let mut f = frame();
        f.push(Cmd::Fill {
            r: Rect::new(16, 200, 100, 60),
            color: 0xFF20_2020,
        });
        f.text(30, 230, &FONT, TEXT, b"Too long a text");
        let (_, within, text) = clipped_text(&f).expect("cut at the right");
        assert_eq!(within, Rect::new(16, 200, 100, 60));
        assert_eq!(text, b"Too long a text");
        // Past the bottom.
        let mut f = frame();
        f.push(Cmd::Fill {
            r: Rect::new(16, 200, 200, 60),
            color: 0xFF20_2020,
        });
        f.text(30, 266, &FONT, TEXT, b"Low");
        assert!(clipped_text(&f).is_some(), "cut at the bottom");
    }

    #[test]
    fn the_last_card_drawn_under_the_pen_holds_it() {
        // A menu's panel over a small tile: its row is measured against the
        // menu, not the tile under it.
        let mut f = frame();
        f.push(Cmd::Fill {
            r: Rect::new(16, 200, 80, 60),
            color: 0xFF20_2020,
        });
        f.push(Cmd::Fill {
            r: Rect::new(40, 190, 300, 100),
            color: 0xFF30_3030,
        });
        f.text(50, 230, &FONT, TEXT, b"Settings page");
        assert!(clipped_text(&f).is_none());
    }

    #[test]
    fn the_foot_tabs_and_the_band_are_edges_too() {
        // A text in the content reaching into the foot tabs.
        let mut f = frame();
        f.text(30, FOOT.y + 6, &FONT, TEXT, b"Under");
        assert!(clipped_text(&f).is_some(), "into the foot");
        // A content text up into the band, on a screen with the band.
        let mut f = frame();
        f.push(Cmd::HGradient {
            r: Rect::new(0, BAND_TOP, W, TITLE_BAND),
            left: 0,
            right: 0,
        });
        f.text(30, CONTENT.y + 2, &FONT, TEXT, b"High");
        assert!(clipped_text(&f).is_some(), "into the band");
        // The same text on a screen without the band (an editor's paper).
        let mut f = frame();
        f.text(30, CONTENT.y + 2, &FONT, TEXT, b"High");
        assert!(clipped_text(&f).is_none());
    }

    #[test]
    fn a_text_cut_by_its_clip_fails_unless_hidden_or_in_a_moving_list() {
        let mut f = frame();
        f.clip(Some(Rect::new(0, 100, W, 100)));
        f.text(30, 205, &FONT, TEXT, b"Half");
        assert!(clipped_text(&f).is_some(), "half cut by a clip");
        // Wholly outside its clip: hidden (under the keyboard), not cut.
        let mut f = frame();
        f.clip(Some(Rect::new(0, 100, W, 100)));
        f.text(30, 400, &FONT, TEXT, b"Hidden");
        assert!(clipped_text(&f).is_none());
        // A moving list's window: its edge is the list scrolled.
        let mut f = frame();
        f.push(Cmd::Moving {
            r: Rect::new(0, 100, W, 100),
            offset: 0,
        });
        f.text(30, 205, &FONT, TEXT, b"Half");
        assert!(clipped_text(&f).is_none());
    }
}

/// R732 (the photo, kit os-0020): a swatch disc reads as its colour,
/// whole: down its middle no step between two pixels is a hard edge, and
/// its centre is the fill.
#[cfg(test)]
mod swatch_tests {
    /// The discs' quick ways are the plain sums, pixel for pixel: every
    /// size a program asks for and the odd ones, with and without a ring.
    #[test]
    fn a_disc_s_quick_way_is_the_plain_sum_s_picture() {
        fn root(dx: i32, dy: i32) -> i32 {
            super::near_root(dx, dy, dx * dx + dy * dy)
        }
        for size in [1u16, 2, 3, 8, 10, 13, 16, 24, 31, 40, 41, 48, 64, 96] {
            let s = i32::from(size);
            for fill in [0xFF20_80C0u32, 0xFFF3_B455, 0xFF00_0000, 0xFFFF_FFFF] {
                let mut got = std::vec![7u32; usize::from(size) * usize::from(size)];
                super::paint_gloss_disc(&mut got, size, fill);
                let r = s * 8 - 4;
                for (i, &g) in got.iter().enumerate() {
                    let (x, y) = (i as i32 % s, i as i32 / s);
                    let (dx, dy) = (x * 16 + 8 - s * 8, y * 16 + 8 - s * 8);
                    let d = root(dx, dy);
                    let cover = (r - d).clamp(0, 16) as u32;
                    let v = y * 256 / s;
                    let mut c = if v < 96 {
                        super::mix(fill, 0xFFFF_FFFF, ((96 - v) * 60 / 96) as u8)
                    } else if v > 160 {
                        super::mix(fill, 0xFF00_0000, ((v - 160) * 36 / 96) as u8)
                    } else {
                        fill
                    };
                    let gy = dy + s * 4;
                    let e = (dx * dx / 4 + gy * gy) / (s * s).max(1);
                    if e < 16 {
                        c = super::mix(c, 0xFFFF_FFFF, ((16 - e) * 4) as u8);
                    }
                    if r - d < 20 {
                        c = super::mix(c, 0xFF00_0000, 60);
                    }
                    let want = if cover == 0 {
                        0
                    } else {
                        (c & 0x00FF_FFFF) | ((0xFF * cover / 16) << 24)
                    };
                    assert_eq!(g, want, "{size} ({x}, {y}) {fill:08x}");
                }
            }
            // (a flat white disc's alpha is its coverage alone)
            for ring in [None, Some(0xFF12_3456u32)] {
                let mut got = std::vec![7u32; usize::from(size) * usize::from(size)];
                super::paint_disc_as(&mut got, size, 0xFFFF_FFFF, ring, false);
                let (r, inner) = (s * 8, s * 8 - 32);
                for (i, &g) in got.iter().enumerate() {
                    let (x, y) = (i as i32 % s, i as i32 / s);
                    let (mut cover, mut on) = (0u32, 0u32);
                    for k in 0..16 {
                        let dx = x * 16 + k % 4 * 4 + 2 - r;
                        let dy = y * 16 + k / 4 * 4 + 2 - r;
                        let d2 = dx * dx + dy * dy;
                        cover += u32::from(d2 <= r * r);
                        on += u32::from(ring.is_some() && d2 <= r * r && d2 > inner * inner);
                    }
                    let base = if on * 2 >= cover {
                        ring.unwrap_or(0xFFFF_FFFF)
                    } else {
                        0xFFFF_FFFF
                    };
                    let want = if cover == 0 {
                        0
                    } else {
                        (base & 0x00FF_FFFF) | (0xFF * cover / 16) << 24
                    };
                    assert_eq!(g, want, "{size} ({x}, {y}) {ring:?}");
                }
            }
        }
    }

    extern crate std;
    use super::paint_gloss_disc;

    #[test]
    fn a_swatch_disc_is_its_colour_with_no_band_across_it() {
        for fill in [
            0xFF1F_5FD0u32,
            0xFFD0_2F2F,
            0xFF2F_A04F,
            0xFFE0_8A1F,
            0xFF20_2020,
        ] {
            for size in [40u16, 64] {
                let s = usize::from(size);
                let mut px = std::vec![0u32; s * s];
                paint_gloss_disc(&mut px, size, fill);
                let ch = |c: u32, k: u32| ((c >> k) & 0xFF) as i32;
                let x = s / 2;
                for y in 3..s - 4 {
                    let (a, b) = (px[y * s + x], px[(y + 1) * s + x]);
                    for k in [0, 8, 16] {
                        let step = (ch(a, k) - ch(b, k)).abs();
                        assert!(
                            step <= 12,
                            "{fill:08x} at {size}: a step of {step} at row {y}"
                        );
                    }
                }
                let c = px[(s / 2) * s + x];
                for k in [0, 8, 16] {
                    assert!(
                        (ch(c, k) - ch(fill, k)).abs() <= 6,
                        "{fill:08x} at {size}: the centre {c:08x} isn't the fill"
                    );
                }
            }
        }
    }
}

#[cfg(test)]
#[test]
fn a_tap_just_off_a_target_takes_the_nearest_within_the_slop() {
    let mut s: Hits<u8, 4> = Hits::new();
    s.add(Rect::new(0, 100, 480, 40), 1);
    s.add(Rect::new(0, 140, 480, 40), 2);
    assert_eq!(s.at(50, 120), Some(1), "inside");
    assert_eq!(s.at(50, 92), None, "exact only");
    assert_eq!(s.near(50, 92), Some(1), "8 px above the first row");
    assert_eq!(s.near(50, 185), Some(2), "6 px under the last");
    assert_eq!(s.near(50, 80), None, "20 px off: nothing");
}
