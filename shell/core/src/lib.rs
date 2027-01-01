//! The shell (ADR-0021): the Today screen, the title bar with Start, the
//! Start menu and the two softkeys (docs/design/ui.md), in the smoked-glass
//! look the pick was.
//!
//! It owns layout, focus, touch and D-pad handling and what changed; it
//! draws nothing itself. Each frame it fills an `rp_draw::Frame` (dirty
//! rectangles plus the whole scene) for whatever renderer is underneath:
//! the CPU renderer now, the MBX one after item 69, the kernel's display
//! service later. It depends on `rp-draw` only, so it can't reach pixels.
//!
//! Input is stylus and D-pad equally (the rule): every target can be
//! tapped and reached with the D-pad, a focus ring shows where the D-pad
//! is, Enter acts. Keys keep their Windows Mobile jobs: Home goes to the
//! Today screen.
//!
//! Placeholders say so: weather is the sample forecast (`rp-weather`) until
//! there is a network, and entries without a program yet show "Not yet" in
//! the softkey bar.
//!
//! Two screens so far: the Today screen (the home, the weather hero on top)
//! and the Weather app ([`weather_app`]), which the hero opens; both read
//! the same forecast.

#![cfg_attr(not(test), no_std)]
#![cfg_attr(target_os = "none", feature(optimize_attribute))]
#![forbid(unsafe_code)]

pub mod align;
pub mod apps;
mod behind;
mod caps;
mod cards;
mod warm;
pub use cards::WIRELESS_PROGRAM;
pub mod carousel;
pub mod chart;
mod day_page;
pub mod desktop;
pub mod glass;
pub use glass::NO_SHADES;
mod bar_mix;
pub mod delete_ask;
mod headset_note;
pub mod hwkeys;
#[cfg(not(target_os = "none"))]
pub mod key_map;
mod keyboard;
mod keys;
mod keysize;
mod lock;
mod marks;
pub mod motion;
mod now_gauges;
mod orb_art;
pub mod panel;
mod panel_art;
pub mod pointer;
pub mod prog_map;
pub mod radar_widget;
pub mod radio_map;
pub mod radio_notice;
/// The fonts the OS is built with (what they draw, the keys must type).
#[cfg(test)]
#[path = "../../today/src/fonts.rs"]
#[allow(dead_code)]
mod real_fonts;
pub mod recorder;
pub mod shade;
mod standby;
mod standby_sky;
mod strokes;
pub mod switcher;
// R778: the title bar's speaker and its volume sheet.
pub mod volume;
/// The standby face's sky glyph's side (px): the picture store gives it a
/// slot of its own (`rp_today::PIC_CLASSES`).
pub const STANDBY_GLYPH: u16 = standby_sky::SIDE;
pub use standby::{EMPTY_AGAIN_MS, EMPTY_LIT_MS, IDLE_BATTERY_MS, IDLE_DOCKED_MS, STANDBY_LIGHT};
pub mod sky;
pub mod skyrest;
mod start_art;
pub mod station;
pub mod street_view;
mod today_feed;
pub mod weather_app;
mod weather_net;
mod weather_settings;
pub use weather_net::{Ask, Question};

pub use weather_app::{LAYER_MARGIN, Motion, PageView, picture_rows};

use rp_app::Program as _;
use rp_draw::pics::Pic;
use rp_draw::{Argb, Cmd, Font, Frame, Image, Rect};
pub use rp_touch_cal::Calibration;
use rp_weather::{Forecast, Icon, Line, Region};

/// Screen width.
pub const W: u16 = 480;
/// Screen height.
pub const H: u16 = 640;

/// The fonts the shell draws with (made on the PC at build time).
pub struct Fonts {
    /// Menus, softkeys, small text.
    pub ui: &'static Font,
    /// Spaced capitals for labels and dates.
    pub label: &'static Font,
    /// The big light numerals (the clock, the temperature).
    pub big: &'static Font,
    /// Numerals at 36 px with their signs (`0-9 . , - + x / = %`): the
    /// calculator's display and keys (docs/design/design-language.md).
    pub num: &'static Font,
    /// 30 px: an app's large title (design-language.md version 2).
    pub title: &'static Font,
}

/// A size the shell shows a weather picture at: a class of slots in the
/// device's picture store (option C, docs/design/weather-rule0.md).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Size {
    /// The hero panel's and the Now page's (250 px).
    Hero,
    /// Hourly's card ([`weather_app::HOUR_PIC_W`]).
    Mid,
    /// The forecast cards' (66 px).
    Card,
    /// The Weather app's rows (40 px).
    Row,
}

impl Size {
    /// Every size, in [`Wanted`]'s order.
    pub const ALL: [Self; 4] = [Self::Hero, Self::Mid, Self::Card, Self::Row];

    /// Its side in px: the largest picture of the size (its store slots').
    #[must_use]
    pub const fn side(self) -> u16 {
        match self {
            Self::Hero => 250,
            Self::Mid => weather_app::HOUR_PIC_W,
            Self::Card => 66,
            Self::Row => 40,
        }
    }

    const fn at(self) -> usize {
        self as usize
    }
}

/// The weather pictures: handles to the device's picture store
/// (`rp_draw::pics`), decoded at run time at each size from the pack's big
/// pictures. The shell holds handles only, never pixels (ADR-0021 rule 1);
/// a missing one is drawn as nothing. Indexed by pack id less one
/// ([`rp_weather::Icon::id`]).
#[derive(Clone, Copy)]
pub struct Icons {
    /// The big ones (250 px) in the hero panel and the app's Now page.
    pub hero: [Option<Pic>; 22],
    /// Hourly's card ([`weather_app::HOUR_PIC_W`]).
    pub mid: [Option<Pic>; 22],
    /// The forecast cards' size (66 px).
    pub card: [Option<Pic>; 22],
    /// The Weather app's rows (40 px).
    pub row: [Option<Pic>; 22],
    /// The radar's rain cells ([`rp_weather::radar::CELLS`]), made at start.
    pub radar: [Option<&'static Image>; 3],
}

impl Icons {
    /// The big picture for `icon`: its own, else its card size (until the
    /// big one is decoded), else none.
    #[must_use]
    pub fn big(&self, icon: Icon) -> Option<Pic> {
        let i = usize::from(icon.id() - 1);
        self.hero[i].or(self.card[i])
    }

    /// The pictures of `size`.
    #[must_use]
    pub const fn of(&self, size: Size) -> &[Option<Pic>; 22] {
        match size {
            Size::Hero => &self.hero,
            Size::Mid => &self.mid,
            Size::Card => &self.card,
            Size::Row => &self.row,
        }
    }

    /// The pictures of `size`, to change.
    pub const fn of_mut(&mut self, size: Size) -> &mut [Option<Pic>; 22] {
        match size {
            Size::Hero => &mut self.hero,
            Size::Mid => &mut self.mid,
            Size::Card => &mut self.card,
            Size::Row => &mut self.row,
        }
    }

    /// No pictures.
    pub const NONE: Self = Self {
        hero: [None; 22],
        mid: [None; 22],
        card: [None; 22],
        row: [None; 22],
        radar: [None; 3],
    };
}

/// The pictures the screens show with the forecast in hand: a bit per
/// condition (pack id less one) per [`Size`]. The device decodes these
/// (and gives the rest back) when the forecast, the pack or the place
/// changes, never during touch (P1, P2: docs/design/principles.md).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Wanted(pub [u32; 4]);

impl Wanted {
    /// Whether `icon` (pack id less one) at `size` is wanted.
    #[must_use]
    pub const fn has(&self, size: Size, icon: usize) -> bool {
        icon < 22 && self.0[size.at()] >> icon & 1 != 0
    }

    /// `icon` (pack id less one) at `size` wanted.
    pub const fn add(&mut self, size: Size, icon: usize) {
        if icon < 22 {
            self.0[size.at()] |= 1 << icon;
        }
    }

    /// How many pictures are wanted.
    #[must_use]
    pub const fn count(&self) -> u32 {
        self.0[0].count_ones()
            + self.0[1].count_ones()
            + self.0[2].count_ones()
            + self.0[3].count_ones()
    }
}

/// A colour's light twin: a neutral one (its channels within 40 of each
/// other: glass, bars, text, edges) mirrored in lightness, alpha kept; any
/// other (an accent) as it is.
#[must_use]
pub const fn light_twin(c: Argb) -> Argb {
    let (r, g, b) = ((c >> 16) & 0xFF, (c >> 8) & 0xFF, c & 0xFF);
    let max = if r > g {
        if r > b { r } else { b }
    } else if g > b {
        g
    } else {
        b
    };
    let min = if r < g {
        if r < b { r } else { b }
    } else if g < b {
        g
    } else {
        b
    };
    if max - min > 40 {
        return c;
    }
    // Mirrored onto 0-196, not 0-255: the glass a mid light grey rather
    // than near white, which washed out the lettering and the pictures
    // (run, 2026-11-01, the pick A; 0-224 was).
    (c & 0xFF00_0000)
        | ((255 - r) * 196 / 255) << 16
        | ((255 - g) * 196 / 255) << 8
        | ((255 - b) * 196 / 255)
}

/// How a notice shows (R558, found 2026-12-06: since the bar's orb, the
/// slot between the soft keys holds the orb on Today and the pages, and a
/// longer notice runs over the soft keys' words and the orb). The pick of
/// the drawn ways; [`Self::Slot`] is the way as built.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NoticeStyle {
    /// In the slot between the soft keys, one line (as built).
    Slot,
    /// A glass plate the width of its words just above the bar, the bar,
    /// its soft keys and the orb untouched (a toast).
    Toast,
    /// The whole bar a glass plate for the notice's two seconds, the soft
    /// keys and the orb under it.
    Bar,
}

/// How the light look keeps text readable over the photo (run, 2026-11-01:
/// grey glass was and): three approaches drawn for the pick.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LightStyle {
    /// The grey glass of the first two runs (neutrals mirrored onto 0-196).
    Grey,
    /// A: iOS's way: near-opaque frosted white glass, near-black text.
    Frosted,
    /// B: Material You's way: near-opaque glass tinted from the wallpaper
    /// (the sunset's rose).
    Tonal,
    /// C: frosted glass, and the wallpaper itself veiled light between the
    /// panels.
    Washed,
    /// Inside an app's own window, over its light backdrop
    /// (design-language.md version 3): the white window glass, the accents'
    /// window twins. Chosen by the shell where a window is up, not a
    /// setting.
    Window,
}

/// An app's own window: what fills it behind the program, so no wallpaper
/// shows through (2026-11-14, run the way a full-screen Windows Mobile
/// program does). Three drawn for the pick.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WindowBody {
    /// Windows Mobile's way: one flat window colour.
    Solid,
    /// Aero's frame: the title bar's slate gradient carried down the
    /// window, left to right.
    Aero,
    /// Aero's frame tinted by the app: its accent mixed a little into the
    /// slate (Calendar's coral, Contacts' teal), so each window is its own.
    Tinted,
}

/// The previews' home hook ([`Shell::preview_home`]): host builds only;
/// in a device image it is nothing (no byte, no branch).
#[cfg(not(target_os = "none"))]
type PreviewHome = Option<fn(&mut Frame, &rp_app::Ctx)>;
#[cfg(target_os = "none")]
type PreviewHome = ();
#[cfg(not(target_os = "none"))]
const NO_PREVIEW_HOME: PreviewHome = None;
#[cfg(target_os = "none")]
const NO_PREVIEW_HOME: PreviewHome = ();

/// [`Shell::preview_look`]'s options: host builds only; nothing in a
/// device image.
#[cfg(not(target_os = "none"))]
type LookPreview = u8;
#[cfg(target_os = "none")]
type LookPreview = ();
#[cfg(not(target_os = "none"))]
const NO_LOOK_PREVIEW: LookPreview = 0;
#[cfg(target_os = "none")]
const NO_LOOK_PREVIEW: LookPreview = ();

/// Look sheet item 8, B: Auto's small sheet, "By the sun" or (the pick; A,
/// a fourth segment, was not: its pictures stay in
/// docs/reports/look-sheet-2026-12-01).
pub const LOOK_TIMES_SHEET: u8 = 2;
/// Look sheet item 9: an old forecast's time after the hero's place.
pub const LOOK_AGE_LINE: u8 = 4;
/// Look sheet item 10, A (the pick, built): the shade open.
pub const LOOK_SHADE: u8 = 8;
/// Look sheet item 11, A (the pick, built: R447): the set-time picker
/// open on Dark from.
pub const LOOK_TIMES_PICKER: u8 = 16;
/// Every option that puts Weather settings up with Auto lit.
pub(crate) const LOOK_TIMES_ANY: u8 = LOOK_TIMES_SHEET | LOOK_TIMES_PICKER;
/// The screen recorder's controls as the pick was them (R554,
/// `recorder.rs`): with [`LOOK_SHADE`], the shade's RECORD SCREEN key.
pub const LOOK_REC: u8 = 32;
/// A recording running: the bar's dot and time (A, the pick
/// 2026-12-06), or with [`LOOK_SHADE`] the shade's STOP RECORDING.
pub const LOOK_REC_ON: u8 = 64;
/// The banner after a stop: saved, DELETE and OK.
pub const LOOK_REC_SAVED: u8 = 128;

/// The washed wallpaper's veil (C), drawn first, kept by the look.
pub(crate) const WASH: Argb = 0x9CF4_F2F6;

/// The frosted glass's opacity in the light look.
pub(crate) const LIGHT_GLASS_ALPHA: u32 = 0xB8;

/// A neutral fill's colour in the light look's `style`; accents kept.
#[must_use]
pub const fn light_glass(c: Argb, style: LightStyle) -> Argb {
    // (Dark glass's channels are under 0x80: lifted to 0xE0-0xFF, tinted.)
    let t = light_twin(c);
    if t == c {
        return light_accent_fill(c);
    }
    if matches!(style, LightStyle::Grey) {
        return t;
    }
    let (r, g, b) = ((c >> 16) & 0xFF, (c >> 8) & 0xFF, c & 0xFF);
    let a = c >> 24;
    // Dark glass (the panels) to near-opaque light glass; light lines
    // (edges, dividers) to soft dark ones.
    if (r + g + b) / 3 < 0x80 {
        let (tr, tg, tb) = match style {
            // (Soft, not white: 250 and 244-250 before the of
            // 2026-11-15; the keyboard was the brightest thing left, 68%
            // of white's light.)
            LightStyle::Tonal => (204, 192, 198),
            _ => (198, 202, 209),
        };
        // As see-through as every word's 4.5:1 allows over the darkest
        // wallpaper (2026-11-01: readable): 72%, found by the light
        // look's contrast test (66% left the live green at 4.43:1). In
        // proportion: the dark glass's opacity (0xC8 and over) to the
        // light's, a fading edge's lower ones scaled the same.
        let a = if a >= 0xC8 {
            LIGHT_GLASS_ALPHA
        } else {
            a * LIGHT_GLASS_ALPHA / 0xC8
        };
        a << 24
            | ((255 - r / 4) * tr / 255) << 16
            | ((255 - g / 4) * tg / 255) << 8
            | ((255 - b / 4) * tb / 255)
    } else {
        (a / 2) << 24 | 0x0030_3640
    }
}

/// A colour in the light look's `style` (`text` for lettering): the one
/// rule for the shell's screens and the hosted programs' (2026-11-14:
/// design for both looks, everything cohesive).
#[must_use]
pub fn look_color(c: Argb, text: bool, style: LightStyle) -> Argb {
    // A clear (a fill of nothing: "the window here", rp_draw::CLEAR) stays
    // one in either look (Calendar's zoom clears its card to the window;
    // made glass it showed the month through the day, 2026-11-23).
    if c == rp_draw::CLEAR {
        return c;
    }
    if sky::is_ink(c)
        || panel::is_panel(c)
        || c == WASH
        || c == keyboard::DONE_TEXT
        || c == weather_app::SHADOW_LIGHT
        || rp_app::kit::kept(c)
    {
        // The living sky's own colours, chosen for each look, the washed
        // wallpaper's veil, the dark text on an accent fill (a lit switch,
        // Done), which stays light in both looks (mirrored it was light
        // grey on light blue, 1.4:1, the light look's contrast test), and
        // a program's kept colours (paper and its ink).
        c
    } else if let Some(t) = if matches!(style, LightStyle::Window) && !text {
        // (the marks only: the window's glass is far darker than the white
        // its words' twins were computed for, and they read 1.7 to 3:1 on
        // it; every word in an accent has Today's deep twin)
        rp_app::kit::window_twin(c, text)
    } else {
        rp_app::kit::light_twin(c, text)
    } {
        // An accent: its computed twin (hue and chroma kept) for the
        // glass it sits on.
        t
    } else if text {
        light_text(c)
    } else {
        light_glass(c, style)
    }
}

/// Whether text in `font` and `color` is a word to read, not the living
/// sky's glyphs or a word's own shadow (`rp_gfx::readable`'s checks).
#[cfg(not(target_os = "none"))]
#[must_use]
pub fn is_word(font: &Font, color: Argb) -> bool {
    !(core::ptr::eq(font, &sky::SKY)
        || sky::is_clouds(font)
        || radio_map::built_in_font(font)
        // (a see-through word, 0x80 and under: a key with nothing to do)
        || color >> 24 <= 0x80
        || color == weather_app::SHADOW_LIGHT
        || color == weather_app::SHADOW_DARK
        // (`kit::gel`'s shadow under a lit key's word)
        || color & 0x00FF_FFFF == 0x00_1030)
}

/// The light look's turn of every color from command `start` on
/// ([`look_color`]), but for what lies on the chosen key's glass (R1147):
/// that glass is the same deep blue in both looks, so its words stay
/// light. Turned dark with the rest they read 2.3 to 2.7:1 on it (the VPN page's
/// pictures, 2026-12-25; R1140 had made the glass deep for them).
fn light_pass(f: &mut Frame, start: usize, style: LightStyle) {
    f.keep_on(
        start,
        |art| core::ptr::eq(art.rows, panel_art::ON.rows),
        rp_app::kit::keep,
    );
    f.map_colors_from(start, |c, text| look_color(c, text, style));
}

/// `c` through the contrast dial's map `m`, channel by channel, alpha
/// kept; the colors that are identities rather than paint (a clear, the
/// sky's ink, the panels' tokens, the wash, a program's kept paper and
/// ink: [`look_color`]'s set) stay as they are.
#[must_use]
pub fn dial_color(c: Argb, m: &[u8; 256]) -> Argb {
    if c == rp_draw::CLEAR
        || sky::is_ink(c)
        || panel::is_panel(c)
        || c == WASH
        || rp_app::kit::kept(c)
    {
        return c;
    }
    (c & 0xFF00_0000)
        | u32::from(m[(c >> 16 & 0xFF) as usize]) << 16
        | u32::from(m[(c >> 8 & 0xFF) as usize]) << 8
        | u32::from(m[(c & 0xFF) as usize])
}

/// The fill colour a program's corner pictures are painted in, per light
/// style (a function, not a closure: `rp_app::Shapes` keeps a plain `fn`).
/// The record of what Half-Life was last told of its frame rate: one byte.
const PORT_FPS_TOLD: &[u8] = b"Frame rate told";

const LIGHT_FILLS: [fn(Argb) -> Argb; 5] = [
    |c| look_color(c, false, LightStyle::Grey),
    |c| look_color(c, false, LightStyle::Frosted),
    |c| look_color(c, false, LightStyle::Tonal),
    |c| look_color(c, false, LightStyle::Washed),
    |c| look_color(c, false, LightStyle::Window),
];

/// An accent fill (a card's bar, a meter, the rain bars, the temperature
/// scale) in the light look: its hue kept, darkened until it stands at 3:1
/// (WCAG's floor for marks that aren't text) against the light glass at
/// its brightest. The muted accents (2026-11-14) are tuned for the dark
/// glass; on the frosted white they washed out. Luminance with gamma
/// taken as 2, as [`light_text`]: 0.25 or under.
#[must_use]
pub const fn light_accent_fill(c: Argb) -> Argb {
    let (mut r, mut g, mut b) = ((c >> 16) & 0xFF, (c >> 8) & 0xFF, c & 0xFF);
    while (2126 * r * r + 7152 * g * g + 722 * b * b) / (255 * 255) > 2500 {
        r = r * 15 / 16;
        g = g * 15 / 16;
        b = b * 15 / 16;
    }
    (c & 0xFF00_0000) | r << 16 | g << 8 | b
}

/// DEL held (R1026, 2026-12-23). iOS waits ~0.5 s, repeats a letter ~10
/// times a second, then words; Gboard repeats letters and speeds up;
/// Windows Mobile's SIP had the PC's fixed typematic rate. Ours: the first
/// after [`DEL_HOLD_MS`], letters each [`DEL_SLOW_MS`], each
/// [`DEL_FAST_MS`] from [`DEL_FAST_AFTER`], and at [`DEL_CLEAR_AFTER`] a
/// one-line field (a name, an address, a search) emptied at once;
/// sentences (a note, a message) keep the fast letters, never wiped whole
/// by a held key.
#[derive(Clone, Copy, Debug)]
struct DelHold {
    since: u32,
    next: u32,
    n: u16,
    cleared: bool,
}

/// How long DEL is held before it repeats (ms).
const DEL_HOLD_MS: u32 = 450;
/// Its first repeats' spacing (ms).
const DEL_SLOW_MS: u32 = 110;
/// Its spacing from [`DEL_FAST_AFTER`] (ms).
const DEL_FAST_MS: u32 = 60;
/// When it speeds up (ms held).
const DEL_FAST_AFTER: u32 = 1_500;
/// When a one-line field is emptied (ms held).
const DEL_CLEAR_AFTER: u32 = 2_200;
/// Deletes that empty a one-line field (longer than any the apps keep).
const DEL_CLEAR_MAX: u16 = 192;

/// The light look's neutral words: the dark look's mirrored onto 0 to
/// this (R1010: 196, the glass's own mirror, left the light look's default
/// Today line "High 75 Low 52" at 4.44:1 without its halo, and 128 left
/// Today's words at 4.47:1 at glass 70 and the darkest shade; at 64 every
/// Today word of the shell's contrast test holds 4.5:1 on its glass alone).
const TEXT_MIRROR: u32 = 64;

/// Text's colour in the light look: a neutral one as [`light_twin`]; a
/// light accent (the rain blue, the focus blue) darkened to 55% so it reads
/// on the white glass (the first render: cyan "Add a place" and the rain
/// percentages were faint).
#[must_use]
pub const fn light_text(c: Argb) -> Argb {
    let t = light_twin(c);
    if t != c {
        // A neutral word mirrored onto 0-TEXT_MIRROR, darker than the
        // glass's 0-196: near-black for the white words, a dark gray for
        // the dim ones, readable on the light glass without a halo (R1010)
        let (r, g, b) = ((c >> 16) & 0xFF, (c >> 8) & 0xFF, c & 0xFF);
        return (c & 0xFF00_0000)
            | ((255 - r) * TEXT_MIRROR / 255) << 16
            | ((255 - g) * TEXT_MIRROR / 255) << 8
            | ((255 - b) * TEXT_MIRROR / 255);
    }
    // An accent kept in its hue, darkened until it reads at 4.5:1 on the
    // frosted glass (a fixed 55% left the live green at 3.46:1: the light
    // look's contrast test, 2026-11-01): its luminance, gamma taken as 2,
    // under 0.012: the grey glass's darkest, its bottom at 93% over a
    // black wallpaper pixel, is ~0.27 (2026-11-01; 0.05 held on the white
    // glass before it, and at 0.05 the live green read 3.55:1 on the
    // grey). Under 0.0015 since R1010: without the white halo the live
    // green at 0.012 read 4.39:1 on the default glass over a black
    // wallpaper pixel, at 0.006 4.28:1 at glass 70 and the darkest shade,
    // at 0.003 4.42:1.
    let (mut r, mut g, mut b) = ((c >> 16) & 0xFF, (c >> 8) & 0xFF, c & 0xFF);
    while (2126 * r * r + 7152 * g * g + 722 * b * b) / (255 * 255) > 15 {
        r = r * 9 / 10;
        g = g * 9 / 10;
        b = b * 9 / 10;
    }
    (c & 0xFF00_0000) | r << 16 | g << 8 | b
}

/// Which screen is up.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Screen {
    /// The Today screen (the home).
    Today,
    /// The Weather app.
    Weather,
    /// The Weather app's settings.
    WeatherSettings,
    /// The Weather app's places (and removing one).
    WeatherPlaces,
    /// Adding a place: a search by name or postal code.
    AddPlace,
    /// Where the weather comes from: providers and stations.
    WeatherFrom,
    /// The station key, typed on the on-screen keyboard.
    KeyEntry,
    /// Your weather station's instruments now.
    Station,
    /// A weather alert in full.
    Alert,
    /// About Weather: its version and credits (the band menu's last row,
    /// as every app's).
    WeatherAbout,
    /// An app program ([`rp_app::Program`]): the shell keeps the bars, the
    /// program draws its area (2026-11-14: every app its own program).
    Program,
}

impl Screen {
    /// Its name, for the run log (the input trail).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Today => "Today",
            Self::Weather => "Weather",
            Self::WeatherSettings => "WeatherSettings",
            Self::WeatherPlaces => "WeatherPlaces",
            Self::AddPlace => "AddPlace",
            Self::WeatherFrom => "WeatherFrom",
            Self::KeyEntry => "KeyEntry",
            Self::Station => "Station",
            Self::Alert => "Alert",
            Self::WeatherAbout => "WeatherAbout",
            Self::Program => "Program",
        }
    }
}

/// The keys the shell reacts to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    /// D-pad up.
    Up,
    /// D-pad down.
    Down,
    /// D-pad left.
    Left,
    /// D-pad right.
    Right,
    /// D-pad centre: act on the focused target.
    Enter,
    /// The Home button: back to the Today screen.
    Home,
    /// The Calendar button: opens Calendar (Windows Mobile's job for it).
    Calendar,
    /// The Contacts button: opens Contacts.
    Contacts,
    /// The Record button: opens Notes on a new note (Windows Mobile's
    /// opens Notes recording one; ours has no voice notes yet).
    Record,
    /// The Wireless button on the side: pressed twice within 5 seconds,
    /// all wireless off or on, as Windows Mobile's (R696,
    /// [`wireless_key`]).
    Wireless,
}

impl Key {
    /// Its name, for the run log (the input trail).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Up => "Up",
            Self::Down => "Down",
            Self::Left => "Left",
            Self::Right => "Right",
            Self::Enter => "Enter",
            Self::Home => "Home",
            Self::Calendar => "Calendar",
            Self::Contacts => "Contacts",
            Self::Record => "Record",
            Self::Wireless => "Wireless",
        }
    }
}

/// One input event.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Input {
    /// The stylus touched the screen.
    PenDown {
        /// Screen x.
        x: u16,
        /// Screen y.
        y: u16,
    },
    /// The stylus left the screen (where it last was).
    PenUp {
        /// Screen x.
        x: u16,
        /// Screen y.
        y: u16,
    },
    /// The stylus moved while down (every sample the touch filter calls a
    /// move): lists follow it, swipes are measured as it goes.
    PenMove {
        /// Screen x.
        x: u16,
        /// Screen y.
        y: u16,
    },
    /// A key went down.
    Key(Key),
    /// A key has been held ([`Key::Enter`] alone: a letter's accents on the
    /// on-screen keyboard, R1128).
    Held(Key),
    /// A key let go before it was held that long ([`Key::Enter`] alone: the
    /// bar's keyboard button is tapped by it, and held for the sizes).
    Lifted(Key),
    /// A raw touch reading while the pen is down: sent instead of
    /// `PenDown`/`PenUp` while [`Shell::wants_raw`] (the align screen).
    Raw {
        /// Raw X channel.
        rx: u16,
        /// Raw Y channel.
        ry: u16,
    },
    /// The pen lifted, while [`Shell::wants_raw`].
    RawUp,
}

/// What the caller should do after an input.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    /// Nothing to show.
    Nothing,
    /// Something changed: build and draw a frame.
    Redraw,
    /// The test image's "Back to loader" entry was chosen.
    BackToLoader,
    /// App program `n` (of [`rp_app::system::APPS`]: Calendar, Contacts,
    /// Tasks, Notes, the Calculator, Settings) is to be loaded and opened
    /// ([`Shell::open_program`]); only when the caller said it has
    /// programs ([`Shell::use_programs`]).
    OpenProgram(u8),
    /// A system setting changed ([`Shell::system`] holds it already): the
    /// caller keeps the settings and does what needs the card or the
    /// screen (the desktop's program loaded, a wallpaper unpacked).
    Changed(rp_app::system::Change),
    /// Game port `n` ([`rp_app::system::GAMES`]) is to start in Game Mode
    /// (docs/design/game-mode.md): the caller hands the device over and
    /// restores the shell after.
    Game(u8),
    /// Run a Windows Mobile program, by its number in the cards' list, in
    /// Game Mode (ADR-0043).
    OldGame(u32),
    /// The align screen finished: map touches with this from now on.
    Calibrated(Calibration),
    /// The test image's wallpaper comparison: show the wallpaper dithered
    /// to 16 bits or plainly truncated to them from now on, then redraw
    /// everything (the screens and the wallpaper are RGB565 since ADR-0023's
    /// L1, 2026-10-21; before it the other side was full depth).
    WallpaperDepth {
        /// Dithered (the wallpaper as the OS keeps it) rather than plain.
        dithered: bool,
    },
    /// The screen recorder's controls (R554): start, stop, or delete the
    /// recording just saved; only when the caller records
    /// ([`Shell::use_recorder`]).
    Recorder(recorder::RecAct),
}

impl Action {
    /// Whether the pen's next waiting sample may be given in the same pass
    /// (R1049): nothing here for the caller to do but draw, and one frame
    /// draws them all.
    #[must_use]
    pub const fn takes_more(self) -> bool {
        matches!(self, Self::Nothing | Self::Redraw)
    }

    /// This answer and the `next` sample's as one: what the caller must do
    /// is never lost to a frame to draw.
    #[must_use]
    pub const fn and(self, next: Self) -> Self {
        match (self, next) {
            (Self::Nothing, _) => next,
            (Self::Redraw, Self::Nothing) => self,
            (Self::Redraw, _) => next,
            _ => self,
        }
    }
}

/// Wall-clock time as the shell shows it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Time {
    /// 0..=23.
    pub hour: u8,
    /// 0..=59.
    pub minute: u8,
    /// 0 Monday ..= 6 Sunday.
    pub weekday: u8,
    /// 1..=31.
    pub day: u8,
    /// 1..=12.
    pub month: u8,
}

/// One of the Weather band menu's own actions.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WeatherAct {
    /// Read the forecast again.
    Refresh,
    /// The places list.
    Places,
    /// The station's instruments.
    Station,
}

/// A Weather band menu row: its action, its word, the line under it.
pub type WeatherRow = (WeatherAct, &'static [u8], &'static [u8]);

/// Something that can be tapped or focused.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Target {
    /// Start, top left.
    Start,
    /// A full-screen app's minimize, at the title bar's right end (R865,
    /// 2026-12-18): the app off the screen and kept alive, its music
    /// playing.
    Minimize,
    /// A full-screen app's X (R865): the app's process ended, and Music's
    /// music with it.
    CloseApp,
    /// The status bar right of Start: the shade (R448), the D-pad's way in
    /// (R555: Enter opens it, as a tap on the bar does).
    Bar,
    /// The bar's speaker (R778): Right of the status bar, Enter drops the
    /// volume sheet, as a tap on it does.
    Volume,
    /// The bar's Bluetooth mark, while it shows (R843): Right of the
    /// speaker, Enter drops the map, as a tap on it does.
    Radios,
    /// A quick button on the Today screen.
    Quick(u8),
    /// The left softkey (Calendar).
    SoftLeft,
    /// The right softkey (Edit Today).
    SoftRight,
    /// The carousel's glass orb in the middle of the bottom bar
    /// (2026-12-05, as SPB Mobile Shell's): on Today and the ring's
    /// pages, a tap or Enter lifts the ring, a drag up lifts it with the
    /// stylus.
    Orb,
    /// The keyboard's own button, in the middle of the bottom bar while a
    /// program has a field (kit os-0018, 2026-12-11; Windows Mobile's
    /// input panel button sat in the same place): a tap or Enter puts the
    /// keyboard away, another brings it back.
    Keys,
    /// A Start menu entry.
    Menu(u8),
    /// The Today screen's weather hero (opens the Weather app).
    Hero,
    /// One of Today's next five days (0 tomorrow): opens Weather on its
    /// days (weather-flows.md's D-pad table: "a day: open that day").
    Day(u8),
    /// A row of 10 Day (0 today): opens that day's page (R476).
    DayRow(u8),
    /// A chip of the day page's strip.
    Chip(u8),
    /// A tab of the Weather app.
    Tab(u8),
    /// The header's back control (the Weather app and the screens below it).
    Back,
    /// A row of a settings or places list.
    Row(u8),
    /// A key of the on-screen keyboard.
    Cap(u8),
    /// The radar's play and pause.
    Play,
    /// The radar's timeline (a tap picks the frame).
    Timeline,
    /// The Weather band's three dots: its menu (R469, as every app's).
    More,
    /// A row of that menu ([`Shell::weather_actions`], then Settings and
    /// About).
    MoreItem(u8),
    /// The title bar's ok: back, as Windows Mobile's.
    Ok,
    /// The Weather header's place: its menu of places.
    PlaceMenu,
    /// The Weather band's STATION key: your station's screen (R138's
    /// button, back on the band; run os-0012: the screen had
    /// no key that led to it).
    StationKey,
    /// A place in that menu.
    PlaceItem(u8),
    /// A segment of Weather settings' Appearance switch (Auto, Light,
    /// Dark); Auto when it is on opens its schedule sheet.
    Look(u8),
    /// A choice in Auto's schedule sheet (0 by the sun, 1 at set times;
    /// 2 and 3 the set times' keys, opening the picker).
    LookSheet(u8),
    /// A key of the set-time picker (R447): the hours 0-11, the quarter
    /// hours 12-15, the halves 16 and 17, Done 18.
    TimePick(u8),
    /// The Weather header's alert: the alert in full.
    Alert,
    /// A reading that opens its chart ([`chart::Reading::ALL`]'s order).
    Reading(u8),
    /// The chart's span chip (0: 12 hours, 1: 2 days).
    Span(u8),
    /// Today's calendar panel (opens Calendar).
    Agenda,
    /// The tasks line on the panel's top right (opens Tasks).
    TasksLine,
    /// The dots under Today's card slot: the next card (R665).
    Cards,
}

// ---- Layout (480 x 640, portrait) --------------------------------------

const TITLE: Rect = Rect::new(0, 0, W, 36);
/// Start, top left.
pub const START: Rect = Rect::new(0, 0, 104, 36);
/// The Start button's box and the ok box (the mix mock-up's title bar).
const START_BOX: Rect = Rect::new(6, 4, 92, 28);
const OK_BOX: Rect = Rect::new(W - 46, 4, 40, 28);
/// A full-screen app's X and minimize (R865), the title bar's right end.
pub const CAPTION_X: Rect = Rect::new(W - 38, 4, 34, 28);
// (32 wide and 6 px right of R865's first place: every app's and
// Weather's title still fits beside a Bluetooth device's status)
const CAPTION_MIN: Rect = Rect::new(W - 72, 4, 32, 28);
/// The title bar's box lines.
const EDGE_LIGHT: Argb = rp_draw::look::theme(0x70FF_FFFF);
/// The weather hero panel: the place, the temperature, the condition, today's
/// high and low, and the date (docs/design/ui.md "Weather and icons").
/// Exactly the Weather app's Now panel (its place and size): the app opens
/// from it by Reveal reading the app in place, so the window's wallpaper
/// meets Today's and its first refresh is the card itself (run, 2026-11-01,
/// the trace: read 28 rows lower to meet a card at y 52, the app's wallpaper
/// moved inside the window).
const HERO: Rect = Rect::new(16, 80, 448, 206);
/// The box of the weather icon: 8 px past the panel's right edge, its top
/// 2 px under the title bar (the mock-ups' 48 px above the panel put tall
/// pictures over the clock: the photo, 2026-10-31; the picture keeps its
/// size, the box moved down); the picture is centred vertically in it and
/// sits against its right side.
const HERO_ICON: Rect = Rect::new(16 + 448 + 8 - 250, 80 - 14, 250, 176);
/// The big pictures' height at most (they fit the hero's 250 x 176 box):
/// the picture store's slots for them are that, not square.
pub const HERO_PIC_H: u16 = HERO_ICON.h;
/// The hero's place line stops short of the icon.
pub(crate) const HERO_LABEL_W: u16 = HERO_ICON.x - HERO.x - 28;
/// The date at the hero's bottom right (its text depends on the day).
pub const DATE_BOX: Rect = Rect::new(280, 80 + 176 - 24, 170, 40);
/// The five-day forecast row with the room above it for the icons that
/// reach over the cards' top edge (its day names depend on the day).
pub const FORECAST_ROW: Rect = Rect::new(16, 292, 448, 88);
/// The cards' top: the row's top plus the icons' headroom.
const FORECAST_TOP: u16 = 306;
const FORECAST_H: u16 = 74;
const FORECAST_W: u16 = 83;
const FORECAST_STEP: u16 = 91;
/// The alert's words' window on its card (under its name and times, over
/// the line of how many more).
const ALERT_BOX: Rect = Rect::new(12, 112, 456, 448);
/// Today's day tiles (tomorrow and the four after it).
const DAY_TILES: u8 = 5;

/// Today's day tile `i` (0 tomorrow).
const fn day_rect(i: u8) -> Rect {
    Rect::new(
        FORECAST_ROW.x + i as u16 * FORECAST_STEP,
        FORECAST_TOP,
        FORECAST_W,
        FORECAST_H,
    )
}
const CALENDAR_PANEL: Rect = Rect::new(16, 392, 448, 104);
/// The tasks line: the calendar panel's top right, beside "TODAY".
const TASKS_LINE: Rect = Rect::new(
    CALENDAR_PANEL.x + 152,
    CALENDAR_PANEL.y + 6,
    CALENDAR_PANEL.w - 158,
    32,
);
const SOFTKEYS: Rect = Rect::new(0, H - 40, W, 40);
/// The Start bar's top line (the device's R697 check reads the planes
/// against it).
pub const SOFTKEYS_TOP: u16 = SOFTKEYS.y;
const SOFT_LEFT: Rect = Rect::new(0, H - 40, 160, 40);
const SOFT_RIGHT: Rect = Rect::new(W - 160, H - 40, 160, 40);
/// Where the "Not yet" notice and the title clock sit.
const NOTICE: Rect = Rect::new(160, H - 40, 160, 40);
/// An app's entrance out of Today (rule 0, spb-pages.md's motion:
/// 2026-12-05): Fluent's entrances are 167-333 ms, iOS's zoom about 0.4
/// s; ours 300 ms on the spring, the scaling by the 2D engine.
const ENTRANCE_MS: u32 = 300;
/// One app over another: a switch, quicker than an entrance.
const SWITCH_MS: u32 = 200;

/// `r` as the window's shape (480 x 600) round its centre, as wide as it
/// is: the picture grows out of it without being squashed.
fn window_shaped(r: Rect) -> Rect {
    let wh = H - TITLE.h;
    let h = (u32::from(r.w) * u32::from(wh) / u32::from(W)).min(u32::from(wh)) as u16;
    let cy = r.y + r.h / 2;
    let y = cy.saturating_sub(h / 2).clamp(TITLE.h, H - h);
    Rect::new(r.x, y, r.w, h)
}

/// The carousel orb's target: 40 x 40 in the bar's middle, its picture
/// (34 px) centred in it.
const ORB: Rect = Rect::new(W / 2 - 20, H - 40, 40, 40);
/// [`Target::Keys`]: the middle of the bottom bar, between the softkeys.
const KEYS: Rect = Rect::new(W / 2 - 36, H - 40, 72, 40);

/// The run-log lines kept between two looks by the loop (a few DONEs).
const LOG_BYTES: usize = 384;

/// `t` at `x` in the title bar, whole if it fits in `room` px, else cut
/// at a letter with "..." after it inside `room`.
#[inline(never)]
fn title_fitted(f: &mut Frame, x: u16, ui: &'static rp_draw::Font, t: &[u8], room: u16) {
    if ui.width(t) <= room {
        f.text(x, 25, ui, TEXT, t);
        return;
    }
    let dots = ui.width(b"...");
    let mut b = [0u8; 48];
    let n = rp_app::words::fit(ui, t, room.saturating_sub(dots));
    let n = rp_app::words::cut(&t[..n], b.len() - 3);
    b[..n].copy_from_slice(&t[..n]);
    b[n..n + 3].copy_from_slice(b"...");
    f.text(x, 25, ui, TEXT, &b[..n + 3]);
}

/// The Bluetooth rune at `at` (its room's left) in the title bar, a dot at
/// each side while `linked`. Where it starts.
fn bt_rune(f: &mut Frame, at: u16, color: Argb, linked: bool) -> u16 {
    let m = if linked {
        marks::RUNE_LINKED
    } else {
        marks::RUNE
    };
    marks::mark(f, at, 9, color, m);
    at
}

/// The title bar's clock and status (depends on the time): the speaker
/// (R778) and the battery are placed from the clock's width, so they move
/// with it (the online ring and the speaker beside the battery reach 240).
// (W - 300: with the minimize and X on the bar, R865, the status sits 88
// px further left; at 240 a long status with a Bluetooth device named
// reached past what its redraw covered, and was left stale in every app)
pub const TITLE_CLOCK: Rect = Rect::new(W - 300, 0, 300, 36);
/// The quick buttons (docs/design/ui.md "A PDA, proudly").
const QUICK: [&str; 5] = ["Note", "Record", "Reader", "Media", "Games"];
const QUICK_Y: u16 = 532;
const QUICK_W: u16 = 84;
const QUICK_H: u16 = 54;

fn quick_rect(i: u8) -> Rect {
    Rect::new(16 + u16::from(i) * 91, QUICK_Y, QUICK_W, QUICK_H)
}

// The degree sign in the big font (the small fonts' is `rp_weather::DEG`).
use rp_weather::DEG_BIG;

/// The Start menu (docs/design/ui.md), "Back to loader" only in test
/// images; those Settings leaves out are skipped
/// ([`rp_app::system::System::start_hidden`]).
const MENU: [&str; rp_app::system::START_MENU.len()] = rp_app::system::START_MENU;
const BACK_TO_LOADER: &str = "Back to loader";
/// The notice naming the wallpaper after a switch (it goes after
/// NOTICE_MS).
const SHOWING_DITHERED: &str = "16-bit dithered";
const SHOWING_PLAIN: &str = "16-bit plain";
/// The notice's backing in the wallpaper-only view (readable on any picture).
const NOTICE_BACK: Argb = rp_draw::look::theme(0xD000_0000);
/// The test image's extra Start menu entries, after the OS's: the align
/// screen, the wallpaper comparison and the sky test only where Settings
/// isn't on the card (the emulator's test cards; [`Shell::start_tools`]):
/// with it they are Settings' Screen & region's (One Settings, the pick A
/// for R586: [`rp_app::system::Place::Tool`]), Start keeping Back to
/// loader alone.
const DEV_MENU: [&str; 4] = [
    "Wallpaper compare",
    "Sky test",
    "Align screen",
    BACK_TO_LOADER,
];
/// [`DEV_MENU`]'s tools, as [`rp_app::system::Place::Tool`] numbers them.
const DEV_TOOLS: [u8; 3] = [
    rp_app::system::TOOL_COMPARE,
    rp_app::system::TOOL_SKY,
    rp_app::system::TOOL_ALIGN,
];
const MENU_X: u16 = 0;
const MENU_Y: u16 = 36;
const MENU_W: u16 = 280;
/// 32 px: the test image's seventeen rows (Music joined the OS's, kit
/// os-0031) fit between the title bar and the softkeys. The menu's area
/// open and closed (280 x 552 each, RGB565) are 618,240 B together, past a
/// screen's 614,400, so the renderer's area cache is a screen and 8 KiB
/// since 2026-12-15 (ADR-0027's amendment): before, each pushed the other
/// out and every opening was drawn again (rp-today's test
/// `gpu_today_matches_the_cpu_renderer` counts the cache's hits).
const MENU_ROW: u16 = 32;

// ---- Colours (the smoked glass, docs/design/ui.md) -------------

// Every glass made denser (2026-10-30): panels 72-55% to 85-74%, bars
// 85-69% to 91-82%, menus 88-82% to 93-88%.

const GLASS_LEFT: Argb = rp_draw::look::theme(0xE010_1418);
const GLASS_RIGHT: Argb = rp_draw::look::theme(0xC844_4C54);
const GLASS_EDGE: Argb = rp_draw::look::theme(0x50FF_FFFF);
/// The apps' chrome, the agreed mix mock-up's colours (read from its
/// pixels): the title bar, the softkeys and their divider, opaque.
const APP_TITLE_LEFT: Argb = rp_draw::look::theme(0xFF12_171D);
const APP_TITLE_RIGHT: Argb = rp_draw::look::theme(0xFF1D_262F);
const APP_SOFT_LEFT: Argb = rp_draw::look::theme(0xFF02_0305);
const APP_SOFT_RIGHT: Argb = rp_draw::look::theme(0xFF1A_1D22);
const APP_SOFT_DIVIDER: Argb = rp_draw::look::theme(0xFF59_5D60);
/// The picture store's owner tag for the app program open
/// (`rp_draw::pics::Pics::set_owner`).
const PROGRAM_PICS: u8 = 1;

/// An app's bars in the light look: solid, not glass (2026-11-14: the
/// title bar in a full screen app). Aero's frosted blue-white, cooling
/// to the right, the softkeys a shade under the title; kept by the
/// look's pass.
const APP_TITLE_LIGHT: (Argb, Argb) = (
    rp_app::kit::keep(rp_draw::look::theme(0xFFA8_B0BA)),
    rp_app::kit::keep(rp_draw::look::theme(0xFF98_A2AE)),
);
const APP_SOFT_LIGHT: (Argb, Argb) = (
    rp_app::kit::keep(rp_draw::look::theme(0xFF9E_A7B2)),
    rp_app::kit::keep(rp_draw::look::theme(0xFF8E_98A4)),
);
const APP_SOFT_DIVIDER_LIGHT: Argb = rp_app::kit::keep(rp_draw::look::theme(0xFF70_7C88));
const MENU_LEFT: Argb = rp_draw::look::theme(0xEE08_0A0C);
const MENU_RIGHT: Argb = rp_draw::look::theme(0xE02C_3238);
const TEXT: Argb = rp_draw::look::theme(0xFFF0_F2F4);
/// Words on a lit switch segment (the blue `ON` gel, the same in both
/// looks): light in both, as the gel is (mirrored to near-black they read
/// 3.85:1 on it in the light look, `every_word_reads_in_both_looks`).
const ON_TEXT: Argb = rp_app::kit::keep(TEXT);
const DIM: Argb = rp_draw::look::theme(0xFFCC_D3DA);
const FOCUS: Argb = rp_draw::look::theme(0xFF7F_D0FF);
/// A pressed button: solid slate under its label (the pick of three
/// drawn, 2026-10-31: a see-through press;
/// docs/design/mockups/pressed-look-choices.png).
const PRESSED_UNDER: Argb = rp_draw::look::theme(0xFF3C_4656);
/// An app's window body (left, right), each look's own: the dark one
/// a shade under the title bar's slate, the light one Aero's frosted white
/// cooling to the right.
const BODY_DARK: (Argb, Argb) = (
    rp_draw::look::theme(0xFF0E_1216),
    rp_draw::look::theme(0xFF1A_2027),
);
const BODY_LIGHT: (Argb, Argb) = (
    rp_draw::look::theme(0xFF9C_A2AA),
    rp_draw::look::theme(0xFF8E_96A0),
);

/// `a` toward `b`, `k` of `n`, opaque.
fn mix(a: Argb, b: Argb, k: u32, n: u32) -> Argb {
    let ch = |s: u32| {
        let (x, y) = ((a >> s) & 0xFF, (b >> s) & 0xFF);
        ((x * (n - k) + y * k) / n) << s
    };
    0xFF00_0000 | ch(16) | ch(8) | ch(0)
}

/// The align screen's background (opaque: the wallpaper would distract).
const ALIGN_BACK: Argb = rp_draw::look::theme(0xFF0C_1014);
/// A target held long enough.
const HELD: Argb = rp_draw::look::theme(0xFF5C_E07A);

/// How long a notice stays (milliseconds).
const NOTICE_MS: u32 = 2000;

/// Dirty rectangles the shell gathers between frames.
const MAX_DAMAGE: usize = 8;

/// Words [`Shell::keep_lists`] takes: two frames' command keys.
pub const SHOWN_WORDS: usize = 2 * LIST_WORDS;

/// Words one frame's command keys take ([`Shell::keep_today_list`]).
pub const LIST_WORDS: usize = rp_draw::MAX_CMDS * rp_draw::changes::KEY_WORDS;

/// What a stroke on the Weather app's page has turned out to be.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Gesture {
    /// No stroke on the page.
    None,
    /// Down, not yet moved past the slop: may still be a tap.
    Pending {
        /// Where it went down.
        x0: u16,
        /// See `x0`.
        y0: u16,
    },
    /// Up or down: the list follows the pen.
    Scroll,
    /// Across: turns the page when it lifts far enough; the tab's
    /// underline follows it meanwhile.
    Swipe {
        /// Where it went down.
        x0: u16,
        /// How far it has gone (negative: left).
        dx: i16,
    },
    /// Along the chart's line: the marker follows the pen.
    Scrub,
    /// Across Hourly's graph: the picked hour follows the pen (R698: the
    /// hour was picked only as the pen lifted, and a stroke along the
    /// graph turned the page instead).
    HourScrub,
    /// Down from the chart sheet's top: far enough closes it.
    Sheet {
        /// Where it went down.
        y0: u16,
    },
}

/// How far the pen may move before a press stops being a tap (px): the one
/// measured value every scroller shares ([`rp_app::scroll::DRAG_PX`], R841).
const SLOP: i32 = rp_app::scroll::DRAG_PX as i32;

/// A stroke from Hourly's graph that passes the slop this soon (ms) is a
/// flick that turns the page; slower, the hour follows the pen (R698).
/// Phones' charts in paging views wait for a long press (half a second)
/// before they scrub, which is the lag testing showed; here the touch
/// picks at once and the stroke's own speed tells a flick from a scrub, no
/// wait.
const FLICK_MS: u32 = 120;
/// A swipe this far across turns the page.
const SWIPE_TURN: i32 = 60;
/// How far past the top a pull must go to refresh (px; T4's 70 px drawn,
/// the band halves the pen's travel past an end).
const PULL_REFRESH: i32 = 56;

/// The frames an opening app is captured in (`LayerOp::Capture`'s `of`):
/// four bands of rows, each a quarter of the app's whole draw (Calendar's
/// Day out of Today priced 52.4 and 39.2 ms in two halves, over the 33 ms
/// rule; its zoom keeps two, its views drawing less).
pub const CAPTURE_PARTS: u8 = 4;

/// An app's window opening on the renderer's layers (R395; ADR-0023 rule
/// 3's `Layers`): the frame the next one is.
///
/// Iterate, don't imitate (rule 0):
/// - **Theirs.** Windows Mobile 5 opened a program with no motion at all;
///   iOS and Android zoom a window out of its icon on a GPU compositor,
///   the app's first frame drawn once into a surface and only the surface
///   moved. Our first take drew the app again inside its growing window
///   every step (a clip): Calendar out of Today 35 steps rising from 3 to
///   72.9 ms, 1,120 ms of drawing for a 540 ms motion (priced, `cargo
///   xtask motion-cost`), the owner's.
/// - **Ours.** The compositor's way on the 2D engine we have, with no
///   memory added: the arriving app captured once into layer B, a quarter a
///   frame (the screen as it was kept in layer A), then each step the
///   window's part of B copied as it is (no scale word: half the scaler's
///   price), over a back picture that already holds A round the last
///   window, so a step costs its window, one copy; a last frame lands B as
///   the screen, nothing drawn again (where the clip's way drew the whole
///   app once more at the end). The look is the agreed one: the window
///   grows from what was touched, or comes over from the right edge.
/// - **Why it wins.** Every step priced under 33 ms (`cargo xtask
///   motion-cost`), the same frames the eye saw, and nothing in the app
///   drawn while it moves. Anything that changes under it (a tap, the
///   clock's minute) ends it at once, the screen drawn whole: never a
///   stale picture.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OpenStep {
    /// The app drawn into layer B, a band of rows a frame, top first
    /// ([`CAPTURE_PARTS`]).
    Capture(u8),
    /// The growing window shows B's part of it over A.
    Show,
    /// B landed as the screen.
    Land,
}

/// The shell's state.
pub struct Shell {
    /// The organiser apps' state ([`apps`]).
    apps: apps::Apps,
    /// What Today's calendar panel shows, worked from the store when it
    /// changes ([`today_feed`]).
    feed: core::cell::RefCell<today_feed::Feed>,
    /// The clouds' font ([`sky::cloud_glyphs`]): built in off the X51v, made
    /// by the image at start on it (`set_clouds`, its covers in the pool).
    clouds: &'static Font,
    /// The large ones' ([`sky::Large`]), the same way.
    large: Option<&'static sky::Large>,
    /// Their last pixels at the card's sides.
    sky_edges: sky::Edges,
    /// Today's card slot's page (R665; taken modulo the cards shown).
    card_at: u8,
    /// The radios as the OS hands them over (Today's Wireless card).
    radios: rp_app::radio::Now,
    /// The paired devices as the radio service last told them (their
    /// `Note::Found`), told again to each program opened (kit os-0019:
    /// the Games page said with the headset connected: an app heard a
    /// device only when it changed).
    devices: [Option<rp_app::radio::Note>; 8],
    /// The connected link's signal as last told (a program opened later
    /// is told it with the devices); dropped once nothing is connected.
    bt_signal: Option<u8>,
    /// The Wireless button's first press, waiting for its second (R696).
    wl_first: Option<u32>,
    /// The radios the Wireless button last asked for, until they report
    /// it (its cycle goes on from there).
    wl_want: Option<(bool, bool)>,
    /// The Wireless button's card (R724).
    wl_card: wireless_key::Card,
    /// The device's offset from UTC, minutes (the clock file's).
    utc_offset: i32,
    /// What every program may change ([`Lent`]).
    lent: Lent,
    /// The app program open, if any ([`Screen::Program`]).
    program: core::cell::RefCell<Option<rp_app::guard::Guarded>>,
    /// A ring page held behind Today for its carousel face ([`behind`]).
    behind: Option<rp_app::guard::Guarded>,
    /// R779 M5 ([`warm`]): the open program's number and the day it opened
    /// on, the user its pictures are asked under, and the programs left
    /// and kept as they were (by number, with their day).
    open_n: Option<(u8, i32)>,
    /// The question before files are deleted.
    del: delete_ask::DeleteAsk,
    /// Questions refused as not the open app's to ask, not yet told
    /// ([`Self::strays`]).
    strays: u16,
    prog_owner: u8,
    /// Its page drawn since [`Self::paced`] was last told.
    prog_drew: core::cell::Cell<bool>,
    warm: [Option<(rp_app::guard::Guarded, i32)>; warm::WARM],
    /// What every call into an app's code goes through (R694: a fault in
    /// it closes the app, not the OS): the device's guarded call, set by
    /// [`Self::set_guard`]; host builds only run the call.
    guard: rp_app::guard::Guard,
    /// Whether the card question being answered is the page behind's.
    behind_asking: bool,
    /// The desktop when it is a program (Classic, [`desktop`]); `None`:
    /// Modern, the shell's own.
    desk: core::cell::RefCell<Option<rp_app::guard::GuardedDesk>>,
    /// The desktop's Start menu is open (over whatever is up).
    desk_start: bool,
    /// The system's settings changed outside a program ([`Self::system_owed`]).
    system_owed: bool,
    /// Start's tools in a test image's menu ([`Self::start_tools`]).
    start_tools: bool,
    /// Start without its mark: the startup screen's globe hasn't landed in
    /// it, or the shutdown screen's has left it (R860).
    start_bare: bool,
    /// The weather last told the desktop (its widget is redrawn only when
    /// it changes).
    desk_wx: core::cell::Cell<Option<rp_app::desktop::WeatherNow>>,
    /// What the desktop was last told ([`Shell::desk_look`]).
    desk_looked: bool,
    /// The desktop drew the bars' glass this frame (the softkey bar's
    /// gradient left out under it).
    desk_bars_drawn: core::cell::Cell<bool>,
    /// The bars' words that come and go as drawn last ([`bar_mix`]).
    bar_runs: core::cell::Cell<bar_mix::Runs>,
    /// Where the title bar's status began as last drawn (its leftmost
    /// mark, the recording's pill aside): the title's room ends there.
    status_left: core::cell::Cell<u16>,
    /// The networks already told nearby this power-on (their names' FNV
    /// hashes, the oldest written over): each said once.
    nets_told: [u32; 8],
    /// Networks told so far (where the next hash goes) and those new in
    /// the scan under way.
    nets_new: (u8, u8),
    /// The first new network of the scan under way (said by name when it
    /// is the only one).
    nets_name: ([u8; 32], u8),
    /// The notice up is a named "Not yet" ([`Self::not_yet_name`]).
    notice_not_yet: bool,
    /// The card's answer in flight is the desktop's, not the app's.
    desk_asking: bool,
    /// What the desktop's Radar widget has of the radar (R1146), and that
    /// Radar's memory was opened for it alone: given back as it is done.
    radar_widget: radar_widget::Widget,
    radar_by_widget: bool,
    /// It is on the page shown.
    radar_asks: bool,
    /// The stroke under way began on the desktop.
    desk_pen: bool,
    /// The desktop's arrangement changed: to keep on the card.
    desk_dirty: bool,
    /// The glass at the darkness set (O3b, [`glass::Glass`]).
    pub(crate) glass: glass::Glass,
    /// Every glass setting's art, made once by the image
    /// ([`Self::give_glass`]).
    glass_sets: Option<&'static glass::Grid>,
    /// The wallpaper's darkest and lightest spots ([`Self::set_wall`]).
    wall: (u8, u8),
    /// The system's settings ([`rp_app::system::System`]).
    system: rp_app::system::System,
    /// A "Not yet" notice's words for a place a program named
    /// ([`rp_app::system::Place::NotYet`]).
    not_yet_name: rp_app::system::Name,
    /// The organiser's entries open app programs (the caller loads them)
    /// rather than the apps built into the shell.
    programs: bool,
    /// The next program's intent (the Note button: a new note).
    intent: u8,
    /// The film Videos opens on ([`Self::take_film_pick`]).
    film_pick: Option<u8>,
    /// The next program is gone back to ([`rp_app::system::Place::PageBack`]):
    /// it opens as an app closes, in depth backwards (R763).
    returning: bool,
    /// The app open and the app that opened it: its Back goes there.
    came_from: Option<(u8, u8)>,
    /// When the open program's motion wants its next step (ms).
    prog_anim: Option<u32>,
    /// A place the open program's answer from the card or the network opens
    /// (a file handed to its app), or that it closes: done at the next tick,
    /// which can tell the caller.
    prog_owed: Option<rp_app::Reply>,
    /// What the desktop's late answer opens: a file whose icon was tapped.
    desk_owed: Option<rp_app::system::Place>,
    /// An app opening out of Today: when it began (ms) and the rectangle
    /// its window grows from ([`Self::prog_window`]).
    prog_open: Option<(u32, Rect, u32)>,
    /// Where the stylus last left the screen (`None` after a key): what
    /// an app's window opens out of.
    tap: Option<(u16, u16)>,
    /// The opening has not had its first step yet.
    prog_fresh: bool,
    /// Today changed under its closing motion ([`OpenStep`], R703): drawn
    /// whole as the motion lands.
    back_stale: bool,
    /// The opening's use of the renderer's two layers (R395): which frame
    /// comes next ([`OpenStep`]); `None` when nothing opens.
    prog_step: Option<OpenStep>,
    /// The motion under way is an app closing back to Today (the opening
    /// in depth backwards: Today captured, then rising under the app
    /// leaving), not one opening.
    prog_back: bool,
    /// The renderer keeps two layers (`rp_draw::LayerOp`): an app opens on
    /// them, else at once.
    layers: bool,
    /// An app opens in depth ([`rp_draw::depth`], the pick of 2026-12-05:
    /// one motion, the same from the Start menu, a button, an icon or a
    /// card); off, its window grows from what was touched as before
    /// (R395).
    depth: bool,
    /// The Start menu's sheet an app was picked from (what its window
    /// opens out of), and whether an app was left with no frame drawn
    /// since (it is still on the screen): another opened now comes over
    /// it.
    open_from: Option<Rect>,
    left_app: bool,
    /// The last program opened ([`Action::OpenProgram`]'s number), for a
    /// keyboard's Alt+Tab back to it ([`hwkeys`]).
    last_app: Option<u8>,
    /// A mouse's pointer ([`pointer`]).
    ptr: pointer::Pointer,
    /// The strokes now going in are the pointer's (not the stylus's).
    ptr_pen: bool,
    /// The stroke's landing, and whether it has since moved past the tap's
    /// slop (R777: a drag is no press to paint a backdrop ahead for).
    stroke_at: Option<(u16, u16)>,
    stroke_moved: bool,
    /// The field the program's keyboard was set for, and the last
    /// character typed (the automatic capitals).
    prog_field: Option<rp_app::Field>,
    /// The field the program asks for, shown or not, and whether the
    /// person put its keyboard away ([`Target::Keys`]); a new field asked
    /// for brings it back.
    kb_asked: Option<rp_app::Field>,
    kb_away: bool,
    /// Weather minimized (the title bar's minimize, R865 for every
    /// full-screen app): the screen and view it was on, opened there
    /// again; its X lets it go.
    weather_kept: Option<(Screen, u8, Option<u8>)>,
    prog_last: u8,
    /// A touch that went down on the program's keyboard, and where (its
    /// key is typed on the lift: R416).
    kb_touch: Option<(u16, u16)>,
    /// Where that touch is now, and since when it is on its key while the
    /// key still has choices to bring up (R1128).
    kb_pen: (u16, u16),
    kb_since: Option<u32>,
    /// The held key's choices, up; and the ones Enter brings up if it is
    /// held on (its press types the letter at once).
    kb_hold: Option<keyboard::Hold>,
    kb_enter: Option<keyboard::Hold>,
    /// Since when the bar's keyboard button is down, the sizes it brings
    /// up, and the keys on their way to one ([`keysize`]).
    kb_button: Option<u32>,
    kb_sizes: Option<keysize::Sizes>,
    kb_glide: Option<keysize::Glide>,
    /// DEL held down (R1026): since when, the next delete's time, and how
    /// many it has made; and whether a hold that deleted ended, so its
    /// lift types nothing more.
    del_hold: Option<DelHold>,
    del_swallow: bool,
    /// The touch that woke standby, still down: the rest of it does nothing.
    waking: bool,
    /// The last button woke standby: its hold and its lift are part of it.
    woke_key: bool,
    /// What plays, for the standby clock's line ([`Shell::set_playing`]).
    playing: [u8; standby::NAME],
    playing_n: u8,
    /// Lines for the run log ([`Shell::take_log`]): each keyboard key a
    /// program was sent that ends a field, and what the program did.
    log: [u8; LOG_BYTES],
    log_n: usize,
    /// The picture store programs paint their avatars and marks into.
    app_pics: Option<&'static rp_draw::pics::Pics<'static>>,
    /// The forecast by day, lent to programs (the calendar's days).
    forecast: [rp_app::DayWeather; 10],
    forecast_n: u8,
    fonts: Fonts,
    icons: Icons,
    /// Whether the Start menu offers "Back to loader" (test images only).
    dev_exit: bool,
    menu_open: bool,
    focus: Option<Target>,
    pressed: Option<Target>,
    time: Time,
    notice: Option<(&'static str, u32)>,
    /// The radios' step in the notice (R724: its words are made, not a
    /// fixed text; the notice's own text is empty while they show).
    radio_words: [u8; radio_notice::WORDS],
    radio_len: u8,
    /// The step under way the radio's notice tells (it ends on its result).
    radio_busy: Option<radio_notice::Busy>,
    /// The radios as last told (only a change is said).
    radio_seen: Option<(bool, bool)>,
    /// The network last said joined (its name's hash: told again as each
    /// program opens, said once).
    radio_net: Option<u32>,
    /// The battery as last read (R707), `None` until the first reading.
    battery: Option<Battery>,
    /// The low-battery notice given (again only after the dock's power or
    /// a charge).
    battery_warned: u8,
    /// The battery too hot (R741): said and rested once a heat.
    battery_hot: bool,
    /// The standby screen (R136), when up.
    standby: Option<standby::Standby>,
    /// The panel shows the standby face in its 8 colors ([`Shell::set_eight`]).
    eight: bool,
    /// The light put out by hand ([`Shell::toggle_light`]).
    light_off: bool,
    /// Standby allowed ([`Shell::allow_standby`]).
    standby_ok: bool,
    /// The standby face's weather glyph and the sky it shows (made when
    /// the face first needs it, given back on waking).
    standby_sky: core::cell::Cell<Option<(Pic, u8)>>,
    /// When the last input came (ms), for standby's idle time.
    last_input: u32,
    /// A game has just ended ([`Shell::back_from_game`]).
    played: bool,
    /// R784: the lock up (or a PIN being set), the PIN's record as kept
    /// (read from the organiser's store once), and the salt's pool: every
    /// press and touch's time and place stirred into SHA-256 (a salt needs
    /// to be unique, not secret).
    lock: Option<lock::Lock>,
    /// The lock page's pictures while it is up, and the look they are for.
    lock_pics: core::cell::Cell<Option<(bool, lock::Pics)>>,
    lock_rec: core::cell::Cell<Option<Option<lock::Record>>>,
    pool: [u8; 32],
    /// When the lock's due was last checked (ms), and a change of PIN
    /// under way (the old one asked first).
    lock_checked: u32,
    lock_changing: bool,
    now: u32,
    /// The playing song's level meters (`rp_app::Ctx::levels`).
    levels: Option<u32>,
    damage: [Rect; MAX_DAMAGE],
    damaged: usize,
    /// Every mark counted (K9): a mark merged into the list may leave its
    /// length as it was, so a pass asks this whether it marked anything.
    marks: u32,
    /// Data changed that may show anywhere (a picture, a forecast, a radar
    /// frame): the next frame finds where by comparing its draw list with
    /// the last one drawn ([`rp_draw::changes`], R191), not by drawing the
    /// whole screen.
    restated: bool,
    /// The last two frames' command keys ([`SHOWN_WORDS`], the device's
    /// RAM pool: its zeroed RAM budget had no 8 KB left), a list in each
    /// half: `shown_at` names the half holding the last frame drawn,
    /// `shown_n` its length (`None`: unknown, or no lists given, and a
    /// restatement draws whole).
    shown: Option<&'static mut [u32]>,
    shown_at: usize,
    shown_n: Option<usize>,
    /// Today's last list as it was left ([`LIST_WORDS`], the device's RAM
    /// pool) and its length: a return to Today marks only where its list
    /// differs from it, the device starting the frame from Today's kept
    /// picture (the ruling of 2026-11-12 on R191). `None`: the caller
    /// keeps no picture, and a return is drawn whole.
    today_kept: Option<&'static mut [u32]>,
    today_kept_n: Option<usize>,
    /// The look it is in (light).
    today_kept_light: bool,
    /// The screen of the last frame built (`None`: none yet).
    drawn_screen: Option<(Screen, bool)>,
    /// The last frame left Today (the caller keeps the picture shown), or
    /// returned to it marking only what differs from the kept list (the
    /// caller starts it from that picture or marks the whole screen).
    left_today: bool,
    /// The X closed Music: its music stops too (R865), told to the image.
    stop_music: bool,
    /// Videos was closed (its X, a swipe in the switcher, Stop): its film
    /// ends (R1111), told to the image. Minimized, it plays on.
    stop_film: bool,
    from_kept: bool,
    /// The align screen, while it runs (over everything).
    align: Option<align::Align>,
    /// The last whole alignment's readings ([`Shell::aligned`]).
    aligned: Option<[rp_touch_cal::Point; 5]>,
    /// The test image's comparison: the wallpaper plainly truncated (not
    /// dithered).
    wall_plain: bool,
    /// The test image's comparison: the wallpaper alone, nothing over it.
    bare: bool,
    /// The screen up.
    screen: Screen,
    /// The forecast every screen reads (the sample until there is a network).
    wx: Forecast,
    /// How numbers and times are shown (US customary by default).
    region: Region,
    /// The Weather app's page: 0 Now, 1 Hourly, 2 10 Day.
    tab: u8,
    /// The page's scroll (each page starts at its top).
    scroll: motion::Scroll,
    /// What the pen is doing on the Weather app's page.
    gesture: Gesture,
    /// Where a stroke on Modern's Today went down (spb-pages.md SPB-7f:
    /// a swipe across Today turns the ring to the page beside it).
    today_stroke: Option<(u16, u16)>,
    /// The carousel (SPB-3e), while the swipe lifts it, it is open, or it
    /// swoops into a card.
    carousel: Option<carousel::Carousel>,
    /// The carousel's stage drawn under it since it opened.
    carousel_staged: bool,
    /// Its softkeys as last drawn: Done and Cancel, a card held (R1146).
    carousel_held: bool,
    /// The carousel's softkey a stroke went down on (the left, Open or
    /// Done; the right, Edit or Cancel): pressed when the stroke lifts on it.
    carousel_soft: Option<bool>,
    /// The apps as last used, for the task switcher (R479).
    recent: switcher::Recent,
    /// When the stylus's next sample was taken ([`Shell::pen_at`]).
    pen_ms: Option<u32>,
    /// Strokes the panel broke, joined (R1239).
    strokes: strokes::Strokes,
    /// The task switcher, while it is up over the home.
    switch: Option<switcher::Up>,
    /// A stroke that went down on the bottom bar (R1197).
    bar_stroke: Option<switcher::Bar>,
    /// A stroke from the bar or just over it, not taken for it so far.
    bar_missed: Option<switcher::Missed>,
    /// Home was the last key, and did its job: held on, the open apps.
    home_press: bool,
    /// The switcher was left by a flick for Today, this fast (rows a
    /// second; [`Self::flicked`]).
    flicked: Option<u32>,
    /// The switcher as that flick left it, the step its bars were drawn at
    /// last and when ([`Self::bars_after`]).
    bars_left: Option<(switcher::Up, Option<u8>, u32)>,
    /// Where a stroke on the orb went down (its row): a drag up from it
    /// lifts the ring.
    orb_down: Option<u16>,
    /// The rows an open 3D scene covers, opaque, on the home (the ring, the
    /// task switcher): nothing is drawn under it ([`Self::set_scene_rows`]).
    scene_rows: Option<(u16, u16)>,
    /// The next program opens in place, without its window's entrance:
    /// the carousel's swoop has already brought its page to full size.
    open_in_place: bool,
    /// When the page's entrance started (none: everything in place).
    anim: Option<u32>,
    /// How pages arrive, and whether this entrance came from the hero.
    motion: weather_app::Motion,
    expanding: bool,
    /// The Weather app's settings (kept through the dock: `Ask::Save`).
    wset: rp_weather::settings::Settings,
    /// The field being typed (a place's name, or the key: zeroed when done
    /// or left).
    typed: [u8; rp_weather::settings::KEY_MAX],
    typed_n: usize,
    /// The keyboard (K1 compact): shift and the symbols layer.
    kb: keyboard::Keyboard,
    /// The alphabet typed last (0 the plain one): the next field has it.
    kb_letters: u8,
    /// The places list in Remove mode.
    removing: bool,
    /// The place search's matches, how many, when it is due, and what it
    /// says while there are none.
    found: [rp_weather::open_meteo::Found; rp_weather::open_meteo::FOUND_MAX],
    n_found: u8,
    search_at: Option<u32>,
    find_status: &'static str,
    /// The dock's questions wanted (bits of [`Ask`]) and the one in flight.
    wants: u16,
    asking: Option<Ask>,
    /// The open program's question taken from it and not yet answered:
    /// kept to send again when the port closed under it, or to send when
    /// the link comes back (R398: it became a wanted bit no question
    /// clears, and no program asked again for the rest of the run).
    prog_held: Option<weather_net::Held>,
    /// The last question sent was the open program's (Weather's next).
    prog_turn: bool,
    /// The program was told this link outage that there is no link (once
    /// an outage: its later questions are held for the link).
    offline_told: bool,
    /// R1040: the program's cover search held for the X51v's own finder
    /// (no relay: the OS reads MusicBrainz and the Cover Art Archive).
    cover_os: bool,
    /// The dock's PC was asked for LegacySync's address.
    hub_asked: bool,
    /// Weather's day page and its hours (R476).
    days: day_page::Days,
    /// The hour Hourly's card shows.
    hour_pick: u8,
    /// The press under way went down on Hourly's graph (R698): when (ms)
    /// and the hour picked before it (a flick there turns the page and
    /// puts that hour back).
    graph_press: bool,
    graph_press_at: u32,
    graph_before: u8,
    /// The alert's words (R475: a long warning scrolls by stylus and
    /// D-pad; its end was cut off).
    alert_scroll: motion::Scroll,
    /// The header's place menu is open.
    place_menu: bool,
    /// The Weather band's menu (its three dots) is open.
    weather_menu: bool,
    /// The weather alerts in force for the place shown.
    alerts: [rp_weather::alerts::Alert; rp_weather::alerts::ALERTS_MAX],
    /// The first alert's words (the one its screen shows).
    alert_text: rp_weather::alerts::Long<{ rp_weather::alerts::TEXT_MAX }>,
    n_alerts: u8,
    /// Hourly's graph, one store picture ([`Shell::paint_graph`]).
    graph: Option<Pic>,
    /// The open chart's line, a picture of its own ([`Shell::paint_chart_pic`]):
    /// in Hourly's slot, opening a chart repainted Hourly's line away and
    /// rebuilt Hourly's page around the chart's (~190 ms each, the run of
    /// 2026-11-01).
    chart_pic: Option<Pic>,
    /// The Station screen's dials (painted at start by the device).
    dials: station::Dials,
    /// The real radar (R184 step 2): its frames' times (Unix, oldest
    /// first), how many, the place it was asked for, whether the map is in,
    /// which rain frames are complete (a bit each), and the frame being
    /// fetched with its next tile (the newest missing first).
    radar_times: [u32; rp_weather::radar::PAST],
    radar_n: u8,
    radar_for: Option<(i32, i32)>,
    radar_map: bool,
    radar_have: u16,
    radar_tile: Option<(u8, u8)>,
    /// Rain frames the relay refused twice (shown as missing, never dry:
    /// run today-0054), those asked again once, and those the device has
    /// composed and can show (the loop waits for every one).
    radar_lost: u16,
    radar_retried: u16,
    radar_ready: u16,
    /// The device holds no more composed frames than it has (heavy rain:
    /// run today-0239's 13 frames wanted 143 band slots of its 36): the
    /// loop plays once every frame is in, each composed as it comes round
    /// (R1009).
    radar_full: bool,
    /// The device has no 2700G memory to compose the frame shown (audit
    /// C97): the radar says the rain is unavailable, never a dry map.
    radar_no_room: bool,
    /// The relay didn't answer the radar's frame list (no dock): said so
    /// on the radar, never a sample's rain instead.
    radar_offline: bool,
    /// The forecast chosen didn't answer, for this place: Open-Meteo's
    /// stands in, and whether that was said.
    stand_in: Option<(rp_weather::settings::Provider, i32, i32, bool)>,
    /// The rain is the US weather service's (R159), else RainViewer's.
    radar_us: bool,
    /// A refresh of the radar for the same place (its map and frames kept
    /// until the new list says which still hold), and the frames moved by
    /// their time for the device to apply (P7: [`Shell::take_radar_moves`]).
    radar_refresh: bool,
    radar_moves: Option<[u8; rp_weather::radar::PAST]>,
    radar_asked: u32,
    /// The place whose map is in (kept across a refused frame list for the
    /// same place: the device's layers are still that place's), the
    /// device's copy of the place's map (R184 step 3: on its card, read
    /// and checked with the relay once the rain is in) and whether the
    /// question in flight is the map's.
    radar_map_for: Option<(i32, i32)>,
    radar_card: weather_net::CardMap,
    asked_map: bool,
    /// The open program's map (prog_map.rs).
    pmap: prog_map::ProgMap,
    /// The default icon pack's offset asked next ([`Ask::Pack`]).
    pack_at: u32,
    /// The station's instruments and when they came (ms).
    station: Option<rp_weather::tempest::StationNow>,
    /// The headset isn't taking the music (R856): its card.
    hs_note: headset_note::HeadsetNote,
    station_at: u32,
    /// The station's last day (for its charts) and when it came (ms).
    history: Option<rp_weather::tempest::History>,
    history_at: u32,
    /// The chart sheet open, if any (N3, N4: [`chart`]).
    chart: Option<chart::Chart>,
    /// When the living sky last moved (ms), and the previews' word that it
    /// moves with the sample forecast ([`sky`]).
    sky_at: u32,
    /// The sky's steps so far (its clouds move a whole pixel a step), and
    /// how many of them changed what is on screen (the device's log:
    /// 2026-11-06).
    sky_n: u32,
    /// The clouds' part of a step while it slows, in 65,536ths; the sky's
    /// own time; and whether its stand is drawn ([`skyrest`]).
    sky_part: u32,
    sky_pace: skyrest::Pace,
    sky_stood: bool,
    sky_moved: u32,
    sky_forced: bool,
    /// The sky's weather at its last step (R183: a change, rain to dry,
    /// redraws the whole card once, so no streak of the old weather stays).
    sky_was: Option<(u8, bool, bool, u8)>,
    /// The light look's style, and its panels' ([`soft`]).
    light_style: LightStyle,
    /// The contrast dial's map from the default picture's colors to the
    /// chosen step's ([`Self::set_dial`]); `None` at the default.
    dial: Option<[u8; 256]>,
    /// Its setting, for the frame ([`Frame::set_dial`]).
    dial_key: Option<rp_draw::DialKey>,
    /// How a notice shows ([`NoticeStyle`], R558: the pick).
    notice_style: NoticeStyle,
    /// What fills an app's window behind it ([`WindowBody`]).
    window_body: WindowBody,
    /// The floor of the last frame made ([`Self::floor`]).
    floor_was: Option<(Rect, Argb, Argb)>,
    /// The last frame was full and dropped its last commands (R1011): the
    /// next one is drawn whole, so what was dropped can't stay missing
    /// behind redraws of only what changed (Calendar's Day, Week and Month
    /// tabs, gone until the app closed).
    dropped: bool,
    /// Where the open program's commands began and ended in the last frame
    /// (for the run log's line on a full frame, R1011).
    prog_span: core::cell::Cell<(u16, u16)>,
    /// The same, counted in the kept list's keys (R1094; `None`: another
    /// screen was up).
    prog_keys: Option<(usize, usize)>,
    /// The host paints window backdrops ([`Self::use_backdrops`]).
    backdrops: bool,
    /// The previews' panels left out (mock-ups composite their own).
    panels_off: bool,
    /// The previews' home drawn by a mock-up in place of Today's scene
    /// (the Classic desktop's concepts, R180), on the wallpaper by the same
    /// renderer. Host builds only: never in a device image.
    preview_home: PreviewHome,
    /// The look sheet's options drawn for their mock-ups (items 8 and 9,
    /// 2026-12-01): host builds only, [`Shell::preview_look`].
    look_preview: LookPreview,
    /// The test image's sky test: 0 the forecast's sky, else the weather
    /// it shows ([`sky`]).
    sky_test: u8,
    /// When the forecast last came (ms), whether the dock ever answered,
    /// and whether the station's readings are in.
    fetched_at: Option<u32>,
    /// When the forecast shown came (ms; from the card, its age by the
    /// PC's clock): `fetched_at` is when one was last asked (the refresh
    /// timer resets it whether or not an answer comes), so the header's
    /// time, the hero's UPDATED line and P7's freshness read this.
    came_at: Option<u32>,
    dock: bool,
    station_live: bool,
    /// The forecast kept on the card (R155): whose the forecast shown is
    /// (provider and place, by the network's answer or the card's), until
    /// when its provider says it holds (ms), the PC's clock in UTC (Unix
    /// seconds at 0 ms: none from the build's time, so an age is never
    /// judged by a guessed clock), and the header of an answer for the
    /// image to keep.
    kept_for: Option<(rp_weather::settings::Provider, i32, i32)>,
    /// Whether the hero last drew the forecast as old (look sheet item 9:
    /// its "UPDATED" line), so the minute it turns old the hero redraws.
    hero_old: bool,
    /// Auto's schedule sheet open over Weather settings (look sheet item
    /// 8, B, the pick 2026-12-01).
    look_sheet: bool,
    /// Auto's set-time picker, open with its draft (R447).
    time_pick: Option<weather_settings::TimePick>,
    /// The notification shade open (R448, `shade.rs`).
    shade: bool,
    /// What the touch on the shade, or on the bar under it, went down on.
    shade_down: Option<shade::Part>,
    /// The D-pad's focus on the shade's All settings key.
    shade_settings_focus: bool,
    /// The D-pad's focus is on the shade's open apps (R479).
    shade_apps_focus: bool,
    /// The screen recorder's controls (R554).
    rec: recorder::Rec,
    /// The volume and its title-bar speaker (R778).
    volume: volume::Volume,
    /// The Bluetooth and Wi-Fi map and its title-bar mark (R843).
    radio_map: radio_map::RadioMap,
    good_until: Option<u32>,
    /// The kept forecast's `Last-Modified` as the dock wrote it on a
    /// translated answer (Unix seconds): sent back with the next ask (P7
    /// point 3), so an unchanged forecast comes back as `SAME`.
    modified: Option<i64>,
    utc_at_zero: Option<i64>,
    to_keep: Option<[u8; rp_weather::fcard::HEAD]>,
    /// The radar loop: the frame shown, whether it plays, when it last
    /// moved on (ms).
    radar_frame: u8,
    radar_play: bool,
    radar_at: u32,
    /// The plane path (sheet weather-gpu-movement.md, ADR-0034 C4 as
    /// changed, L2): the Weather pages on the page layer, screen 0 their
    /// chrome. Set by the device; the preview draws everything in 2D.
    planes: bool,
    /// Whether the last frame left the page to the layer (a change redraws
    /// the page's area on screen 0).
    layer_was: bool,
    /// While a page is drawn into its picture: the picture's rows drawn
    /// (top, bottom), in picture rows.
    band: Option<(i32, i32)>,
    /// Reveal's window at the last step drawn on the planes (R470: each
    /// step redraws only the edge it grew by and the gliding band).
    reveal_last: Option<Rect>,
}

impl Shell {
    /// The Today screen, all of it to be drawn.
    #[must_use]
    pub fn new(fonts: Fonts, icons: Icons, dev_exit: bool) -> Self {
        let mut s = shell_start!(fonts, icons, dev_exit; value);
        s.dirty(Rect::new(0, 0, W, H));
        s
    }

    /// [`Shell::new`] made straight into `slot` (the device's, in `.bss`), a
    /// field at a time: the Shell is 8.5 KB, and made on the stack and
    /// moved it took a 15.8 KB frame at start (then 8.9 KB through
    /// `slot.write`), which with `main`'s 8.7 KB overflowed the image's
    /// stack (today-0036, -0037 on the X51v). `cargo xtask stacks` (P6)
    /// keeps every such frame under 4 KB.
    pub fn new_in(
        slot: &mut core::mem::MaybeUninit<Self>,
        fonts: Fonts,
        icons: Icons,
        dev_exit: bool,
    ) -> &mut Self {
        let s = shell_start!(fonts, icons, dev_exit; slot,);
        s.dirty(Rect::new(0, 0, W, H));
        s
    }
}

/// What a program is lent during a call: copied to it and taken back checked
/// (O5 P3, `rp_app::call`), never these themselves.
struct Lent {
    /// The clipboard programs share.
    clip: core::cell::RefCell<rp_app::Text<64>>,
    /// Programs' rounded shapes' corners, painted once per colour.
    shapes: rp_app::Shapes,
    /// The organiser's store ([`rp_app::Ctx::pim`]).
    store: core::cell::RefCell<Option<rp_pim::store::Store<'static>>>,
}

impl Lent {
    fn new_in(slot: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(
            slot,
            Lent {
                clip: core::cell::RefCell::new(rp_app::Text::EMPTY),
                shapes: rp_app::Shapes::new(),
                store: core::cell::RefCell::new(None),
            }
        )
    }
}

/// Every field's start, made as a value or straight into a slot
/// (`rp_hal_mem::in_place!`): one list for [`Shell::new`] and
/// [`Shell::new_in`].
macro_rules! shell_start {
    ($fonts:expr, $icons:expr, $dev_exit:expr; $($how:tt)*) => {
        rp_hal_mem::in_place!($($how)* Shell {
            apps: apps::Apps::new(),
            feed: core::cell::RefCell::new(today_feed::Feed::new()),
            clouds: sky::start_clouds(),
            large: sky::start_large(),
            sky_edges: sky::no_edges(),
            card_at: 0,
            radios: rp_app::radio::Now::OFF,
            devices: [None; 8],
            bt_signal: None,
            wl_first: None,
            wl_want: None,
            wl_card: wireless_key::Card::default(),
            utc_offset: 0,
            lent: @with Lent::new_in,
            program: core::cell::RefCell::new(None),
            behind: None,
            open_n: None,
            del: delete_ask::DeleteAsk::default(),
            strays: 0,
            prog_owner: PROGRAM_PICS,
            prog_drew: core::cell::Cell::new(false),
            warm: [const { None }; warm::WARM],
            guard: rp_app::guard::unguarded,
            behind_asking: false,
            desk: core::cell::RefCell::new(None),
            desk_start: false,
            system_owed: false,
            start_tools: true,
            start_bare: false,
            desk_wx: core::cell::Cell::new(None),
            desk_looked: true,
            desk_bars_drawn: core::cell::Cell::new(false),
            bar_runs: core::cell::Cell::new([(0, 0); 4]),
            status_left: core::cell::Cell::new(W),
            nets_told: [0; 8],
            nets_new: (0, 0),
            nets_name: ([0; 32], 0),
            notice_not_yet: false,
            desk_asking: false,
            radar_widget: radar_widget::Widget::Off,
            radar_by_widget: false,
            radar_asks: false,
            desk_pen: false,
            desk_dirty: false,
            glass: glass::Glass::APPROVED,
            wall: NO_SHADES,
            glass_sets: None,
            system: rp_app::system::System::DEFAULT,
            not_yet_name: rp_app::system::Name::of(b""),
            programs: false,
            intent: 0,
            film_pick: None,
            returning: false,
            came_from: None,
            prog_anim: None,
            prog_owed: None,
            desk_owed: None,
            prog_open: None,
            prog_step: None,
            layers: false,
            depth: true,
            tap: None,
            prog_fresh: false,
            prog_back: false,
            back_stale: false,
            open_from: None,
            left_app: false,
            last_app: None,
            ptr: pointer::Pointer::new(),
            ptr_pen: false,
            stroke_at: None,
            stroke_moved: false,
            prog_field: None,
            kb_asked: None,
            kb_away: false,
            kb_button: None,
            kb_sizes: None,
            kb_glide: None,
            weather_kept: None,
            prog_last: b' ',
            kb_touch: None,
            kb_pen: (0, 0),
            kb_since: None,
            kb_hold: None,
            kb_enter: None,
            del_hold: None,
            del_swallow: false,
            waking: false,
            woke_key: false,
            playing: [0; standby::NAME],
            playing_n: 0,
            log: [0; LOG_BYTES],
            log_n: 0,
            app_pics: None,
            forecast: [rp_app::DayWeather {
                day: 0,
                high: 0,
                low: 0,
                icon: None,
            }; 10],
            forecast_n: 0,
            fonts: $fonts,
            icons: $icons,
            dev_exit: $dev_exit,
            menu_open: false,
            focus: None,
            pressed: None,
            time: Time::default(),
            notice: None,
            radio_words: [0; radio_notice::WORDS],
            radio_len: 0,
            radio_busy: None,
            radio_seen: None,
            radio_net: None,
            battery: None,
            battery_warned: 100,
            battery_hot: false,
            now: 0,
            levels: None,
            damage: [Rect::default(); MAX_DAMAGE],
            damaged: 0,
            marks: 0,
            restated: false,
            shown: None,
            shown_at: 0,
            shown_n: None,
            today_kept: None,
            today_kept_n: None,
            today_kept_light: false,
            drawn_screen: None,
            left_today: false,
            stop_music: false,
            stop_film: false,
            from_kept: false,
            align: None,
            aligned: None,
            standby: None,
            eight: false,
            light_off: false,
            standby_ok: true,
            standby_sky: core::cell::Cell::new(None),
            last_input: 0,
            played: false,
            lock: None,
            lock_pics: core::cell::Cell::new(None),
            lock_rec: core::cell::Cell::new(None),
            pool: [0; 32],
            lock_checked: 0,
            lock_changing: false,
            wall_plain: false,
            bare: false,
            screen: Screen::Today,
            wx: rp_weather::sample(),
            region: Region::US,
            tab: 0,
            scroll: motion::Scroll::new(0),
            gesture: Gesture::None,
            today_stroke: None,
            carousel: None,
            carousel_staged: false,
            carousel_held: false,
            carousel_soft: None,
            recent: switcher::Recent::new(),
            switch: None,
            bar_stroke: None,
            bar_missed: None,
            pen_ms: None,
            strokes: strokes::Strokes::default(),
            home_press: false,
            flicked: None,
            bars_left: None,
            orb_down: None,
            scene_rows: None,
            open_in_place: false,
            anim: None,
            motion: weather_app::Motion::Stagger,
            expanding: false,
            wset: rp_weather::settings::Settings::DEFAULT,
            typed: [0; rp_weather::settings::KEY_MAX],
            typed_n: 0,
            kb: keyboard::Keyboard::default(),
            kb_letters: 0,
            removing: false,
            found: @each rp_weather::open_meteo::Found {
                name: rp_weather::Name::EMPTY,
                area: rp_weather::Name::EMPTY,
                lat: 0,
                lon: 0,
            },
            n_found: 0,
            search_at: None,
            find_status: "",
            // The stored settings first, then the forecast they name.
            wants: 1 << Ask::Load as u16,
            asking: None,
            prog_held: None,
            prog_turn: false,
            offline_told: false,
            cover_os: false,
            hub_asked: false,
            days: day_page::Days::NEW,
            hour_pick: 0,
            graph_press: false,
            graph_press_at: 0,
            graph_before: 0,
            alert_scroll: motion::Scroll::new(0),
            place_menu: false,
            weather_menu: false,
            alerts: @each rp_weather::alerts::Alert::NONE,
            alert_text: rp_weather::alerts::Long::EMPTY,
            n_alerts: 0,
            graph: None,
            chart_pic: None,
            dials: station::Dials::NONE,
            radar_times: [0; rp_weather::radar::PAST],
            radar_n: 0,
            radar_for: None,
            radar_map: false,
            radar_have: 0,
            radar_tile: None,
            radar_lost: 0,
            radar_retried: 0,
            radar_ready: 0,
            radar_full: false,
            radar_no_room: false,
            radar_offline: false,
            radar_us: false,
            stand_in: None,
            radar_refresh: false,
            radar_moves: None,
            radar_asked: 0,
            radar_map_for: None,
            radar_card: weather_net::CardMap::Unknown,
            asked_map: false,
            pmap: prog_map::ProgMap::default(),
            pack_at: 0,
            station: None,
            hs_note: headset_note::HeadsetNote::new(),
            station_at: 0,
            history: None,
            history_at: 0,
            chart: None,
            sky_at: 0,
            sky_was: None,
            sky_n: 0,
            sky_part: 0,
            sky_pace: skyrest::Pace::NEW,
            sky_stood: false,
            sky_moved: 0,
            sky_forced: false,
            light_style: LightStyle::Frosted,
            dial: None,
            dial_key: None,
            // R558: the pick, kit os-0025 (2026-12-12): the toast above the bar.
            notice_style: NoticeStyle::Toast,
            window_body: WindowBody::Tinted,
            floor_was: None,
            dropped: false,
            prog_span: core::cell::Cell::new((0, 0)),
            prog_keys: None,
            backdrops: false,
            panels_off: false,
            preview_home: NO_PREVIEW_HOME,
            look_preview: NO_LOOK_PREVIEW,
            sky_test: 0,
            fetched_at: None,
            came_at: None,
            dock: false,
            station_live: false,
            kept_for: None,
            hero_old: false,
            look_sheet: false,
            time_pick: None,
            shade: false,
            shade_down: None,
            shade_settings_focus: false,
            shade_apps_focus: false,
            rec: recorder::Rec::off(),
            volume: volume::Volume::new(),
            radio_map: radio_map::RadioMap::new(),
            good_until: None,
            modified: None,
            utc_at_zero: None,
            to_keep: None,
            radar_frame: 0,
            radar_play: true,
            radar_at: 0,
            planes: false,
            layer_was: false,
            band: None,
            reveal_last: None,
        })
    };
}
use shell_start;

impl Shell {
    /// The focused target, if the D-pad has been used.
    #[must_use]
    pub fn focus(&self) -> Option<Target> {
        self.focus
    }

    /// Whether the Start menu is open.
    #[must_use]
    pub fn menu_open(&self) -> bool {
        self.menu_open
    }

    /// The screen up.
    #[must_use]
    pub fn screen(&self) -> Screen {
        self.screen
    }

    /// The Weather app's page (0 Now, 1 Hourly, 2 10 Day) and how far it
    /// is scrolled (px; negative or past its end while pulled).
    #[must_use]
    pub fn weather_page(&self) -> (u8, i32) {
        (self.tab, self.scroll.offset())
    }

    /// While the Weather app opens by Reveal, the window it shows through
    /// and how many rows lower the app is read inside it (the plane path's
    /// video window and start offset; the preview composes that look).
    #[must_use]
    pub fn reveal_window(&self) -> Option<Rect> {
        self.reveal().filter(|_| self.screen == Screen::Weather)
    }

    /// The renderer keeps two layers (`rp_draw::LayerOp`, the X51v's 2D
    /// engine): an app's window opens on them (R395). Without, an app
    /// opens at once.
    pub fn use_layers(&mut self, on: bool) {
        self.layers = on;
    }

    /// Whether an app opens in depth (the default) or as a window growing
    /// from what was touched (R395's look, kept for a renderer or a fault
    /// that needs it).
    pub fn open_in_depth(&mut self, on: bool) {
        self.depth = on;
    }

    /// An app's window is opening (its capture, its steps or its landing
    /// still to come).
    #[must_use]
    pub fn opening_app(&self) -> bool {
        self.prog_open.is_some() || self.prog_step.is_some()
    }

    /// Whether that motion is an app closing back to Today (in depth,
    /// backwards), not one opening.
    #[must_use]
    pub fn closing_app(&self) -> bool {
        self.prog_back && self.opening_app()
    }

    /// The opening's next frame ([`OpenStep`]).
    #[must_use]
    pub fn open_step(&self) -> Option<OpenStep> {
        self.prog_step
    }

    /// Ends an opening at once, the screen drawn whole (what the layers
    /// hold is no longer the app).
    fn end_opening(&mut self) {
        if self.prog_open.take().is_some() | self.prog_step.take().is_some() {
            self.dirty(Rect::new(0, 0, W, H));
        }
        self.prog_back = false;
    }

    /// The ring page shown now (0..= 6, `rp_app::system::RING_PAGES`), if
    /// the pages program is open: its picture is kept as its carousel face
    /// when it is left (SPB-3e step 1).
    #[must_use]
    pub fn ring_page_shown(&self) -> Option<u8> {
        if self.screen != Screen::Program || self.opening_app() {
            return None;
        }
        // the ring's pages are the Pages program's: the full-screen Music
        // app is titled "Music" too, and showed the carousel's orb (kit
        // os-0032)
        if let Some((n, _)) = self.open_n
            && Some(n) != rp_app::system::app(b"Pages")
        {
            return None;
        }
        let t = self.title();
        rp_app::system::RING_PAGES
            .iter()
            .position(|&n| n == t)
            .map(|i| i as u8)
    }

    /// Whether the keyboard's button shows: a program asks for a field,
    /// or the screen is one of the shell's own, and the orb doesn't hold the middle.
    #[must_use]
    pub fn keys_shown(&self) -> bool {
        if self.desk_start {
            return self.kb_asked.is_some();
        }
        let asked = match self.screen {
            Screen::Program => self.kb_asked.is_some(),
            _ => self.field_screen(),
        };
        asked && !self.orb_shown()
    }

    /// Whether the carousel's orb is in the bar: Modern's Today and the
    /// ring's pages, the carousel not up.
    fn orb_shown(&self) -> bool {
        self.programs
            && !self.has_desk()
            // (it stays where it is while the D-pad turns the cards)
            && self.carousel.is_none_or(|c| c.turning().is_some())
            && self.switch.is_none()
            && (self.screen == Screen::Today || self.ring_page_shown().is_some())
    }

    /// The orb pressed: the ring lifted from the page shown (its card in
    /// front), by itself (`y0` none: a tap or Enter) or with a drag up
    /// from `y0`.
    fn orb_open(&mut self, y0: Option<u16>) -> Action {
        let card = self.ring_page_shown().map_or(0, |p| usize::from(p) + 1);
        self.lift_ring(card, y0)
    }

    /// The carousel lifted with `card` in front and in the glow (0 Today,
    /// 1 + a page), from wherever the user is; with the stylus from `y0`.
    pub(crate) fn lift_ring(&mut self, card: usize, y0: Option<u16>) -> Action {
        self.set_pressed(None);
        self.orb_down = None;
        self.today_stroke = None;
        self.gesture = Gesture::None;
        if self.screen != Screen::Today {
            self.go_today();
        }
        self.carousel = Some(match y0 {
            Some(y) => carousel::Carousel::rise(y, card, self.system.ring.cards(), self.now),
            None => carousel::Carousel::open_at(card, self.system.ring.cards(), self.now),
        });
        self.carousel_out(carousel::Out::Moved)
    }

    /// The page shown turned past its side to `card` beside it, on the ring
    /// at full size (finding 42: the turn the carousel makes with its card
    /// grown whole, now for every D-pad move between cards).
    pub(crate) fn turn_ring(&mut self, card: usize) -> Action {
        let from = self.ring_page_shown().map_or(0, |p| usize::from(p) + 1);
        self.set_pressed(None);
        self.orb_down = None;
        self.today_stroke = None;
        self.gesture = Gesture::None;
        if self.screen != Screen::Today {
            self.go_today();
        }
        let cards = self.system.ring.cards();
        self.carousel = Some(carousel::Carousel::turn(from, card, cards, self.now));
        self.dirty(TITLE);
        self.carousel_out(carousel::Out::Moved)
    }

    /// The card the D-pad turns to, while it does.
    fn turning(&self) -> Option<u8> {
        self.carousel.and_then(|c| c.turning()).map(|c| c as u8)
    }

    /// The carousel to draw over Today's page area, if it is up (SPB-3e).
    #[must_use]
    pub fn carousel_view(&self) -> Option<carousel::View> {
        self.carousel.map(|c| c.view(self.now))
    }

    /// The rows the 3D core's scene covers, opaque, while the ring or the
    /// task switcher is up (`None`: no scene, their stage is ours to draw).
    /// Told each pass, before the frame.
    pub fn set_scene_rows(&mut self, rows: Option<(u16, u16)>) {
        self.scene_rows = rows;
    }

    /// The card a press just begun may lift the ring with (1 + a page, 0
    /// Today): the orb down, or the stylus on Modern's Today.
    #[must_use]
    pub fn may_lift(&self) -> Option<usize> {
        if self.carousel.is_some() || self.switch.is_some() {
            return None;
        }
        if self.orb_down.is_some() {
            return Some(self.ring_page_shown().map_or(0, |p| usize::from(p) + 1));
        }
        (self.today_stroke.is_some() && self.screen == Screen::Today).then_some(0)
    }

    /// Closes the carousel where it is: Today again, drawn whole.
    fn close_carousel(&mut self) {
        if self.carousel.take().is_some() {
            self.carousel_staged = false;
            self.carousel_held = false;
            self.carousel_soft = None;
            self.dirty(Rect::new(0, 0, W, H));
        }
    }

    /// The D-pad's centre by its press and its lift, as the keypad says
    /// them: in the carousel a press held lifts the card in the glow
    /// (R1146), so there it acts on the lift; everywhere else on the press.
    pub fn centre(&mut self, down: bool) -> Action {
        let now = self.now;
        match self.carousel.as_mut() {
            Some(c) => {
                let o = c.centre(down, now);
                self.carousel_out(o)
            }
            None if down => self.input(Input::Key(Key::Enter)),
            None => Action::Nothing,
        }
    }

    /// The carousel moved (`o`): a frame, Today again, or a card's page.
    fn carousel_out(&mut self, o: carousel::Out) -> Action {
        if let Some(c) = self.carousel.as_mut() {
            // Lifted or put down: the softkeys say so.
            let holding = c.holding();
            let order = c.rearranged();
            if self.carousel_held != holding {
                self.carousel_held = holding;
                self.dirty(Rect::new(0, SOFT_LEFT.y, W, SOFT_LEFT.h));
            }
            // Put down in a new place: kept (R1146).
            if let Some(o) = order.and_then(|o| rp_app::system::RingOrder::of_cards(&o)) {
                return self.change_system(rp_app::system::Change::Ring(o));
            }
        }
        match o {
            carousel::Out::Still => Action::Nothing,
            carousel::Out::Moved => {
                // The first frame of it draws the stage under the ring and
                // the softkeys it answers to (Today, Open).
                if !self.carousel_staged {
                    self.carousel_staged = true;
                    // The ring's lift is the way out of what was shown: no
                    // window closing (or opening) in depth under it,
                    // however the ring was lifted (a page's orb, a swipe
                    // or Home while an app still closes). Left running,
                    // its clock stood still (the ring's tick comes first)
                    // and every ring frame carried its step: 2D work under
                    // the scene each frame, three refreshes a frame where
                    // the ring alone takes two (run os-0010, R571: 80
                    // frames 45.5 ms apart with 5.1 ms of the engine each,
                    // against 120 at 34.5 ms from Today; "close: ... 86
                    // frames ... in 7509 ms").
                    self.end_opening();
                    self.dirty(Rect::new(
                        0,
                        rp_ring::TOP as u16,
                        W,
                        H - rp_ring::TOP as u16,
                    ));
                }
                Action::Redraw
            }
            carousel::Out::Today => {
                self.close_carousel();
                Action::Redraw
            }
            carousel::Out::Page(n) => {
                self.close_carousel();
                // The swoop was the entrance (run, 2026-12-05: a second
                // one after it, the window landing, read as the page
                // glitching, vanishing and loading again).
                self.open_in_place = true;
                self.open_place(rp_app::system::Place::Page(n as u8 - 1))
            }
        }
    }

    /// Whether something moves by itself (a page's entrance, a fling or a
    /// rebound): the caller keeps drawing frames.
    #[must_use]
    pub fn animating(&self) -> bool {
        // (under the standby clock the tick takes no step of any of these,
        // so none may ask for one: the loop would wake for it until a touch)
        if self.standby.is_some() {
            return false;
        }
        self.anim.is_some()
            || self.carousel.is_some_and(|c| c.moving())
            || self.switch.as_ref().is_some_and(switcher::Up::moving)
            || self.scroll.moving()
            || self.strokes.holds()
            || (self.screen == Screen::Alert && self.alert_scroll.moving())
            || self.opening_app()
            || self.del_hold.is_some_and(|h| !h.cleared)
            || self.kb_since.is_some()
            || self.sizes_moving()
    }

    /// Ends any movement at once, everything in place (pictures for the
    /// preview; the device lets it run).
    pub fn settle(&mut self) {
        if self.anim.take().is_some() {
            self.dirty(Rect::new(0, 0, W, H));
        }
        self.reveal_last = None;
        self.end_opening();
        if self.scroll.moving() {
            let at = self.scroll.offset().clamp(0, self.scroll.max());
            self.scroll.set(at);
            self.dirty(weather_app::PAGE);
        }
    }

    /// The notice showing, if any.
    #[must_use]
    pub fn notice(&self) -> Option<&'static str> {
        self.notice.map(|(n, _)| n)
    }

    /// Whether a notice's time runs, so its end must be looked for. Not
    /// behind the clock face, lit or dark: it waits there for the wake
    /// (R1182), and nothing of it needs a look until then (R1502).
    #[must_use]
    pub fn notice_runs(&self) -> bool {
        self.notice.is_some() && self.standby.is_none()
    }

    fn dirty(&mut self, r: Rect) {
        if r.is_empty() {
            return;
        }
        // K9 (2026-12-15): the renderer's own merge, never everything in
        // one rectangle when the list is full (Weather's Reveal, three
        // refreshes' thin edges piled up while the engine was busy, drew
        // its whole window: 283,000 pixels a frame for ~60,000 changed)
        rp_draw::add_damage(&mut self.damage, &mut self.damaged, r);
        self.marks = self.marks.wrapping_add(1);
    }

    /// The forecast every screen reads.
    #[must_use]
    pub fn forecast(&self) -> &rp_weather::Forecast {
        &self.wx
    }

    /// A new forecast (a fetch through the dock's relay, R132): every
    /// screen that shows it is redrawn; the Weather pages' pictures are
    /// checked against their draw lists and rebuilt.
    pub fn set_forecast(&mut self, f: rp_weather::Forecast) {
        self.wx = f;
        self.restate();
    }

    /// The units and formats shown (the settings set them; tests and
    /// previews show a country's at once).
    pub fn set_region(&mut self, r: Region) {
        self.region = r;
        self.restate();
    }

    /// The icon pack the settings name (the device loads it from the card
    /// and hands it over with [`Shell::set_icons`]).
    #[must_use]
    pub fn icon_pack(&self) -> u8 {
        self.wset.pack
    }

    /// New pictures (a whole set at once: the previews' and the tests'):
    /// every screen redrawn with them.
    pub fn set_icons(&mut self, icons: Icons) {
        self.icons = icons;
        self.restate();
    }

    /// One picture decoded (or given back, `None`): `icon` is the pack id
    /// less one. Every screen is redrawn: the pages' draw lists key the
    /// handle, so only a page that shows it is composed again.
    pub fn set_pic(&mut self, size: Size, icon: usize, pic: Option<Pic>) {
        if let Some(p) = self.icons.of_mut(size).get_mut(icon)
            && *p != pic
        {
            *p = pic;
            self.restate();
        }
    }

    /// The picture held for `icon` (pack id less one) at `size`.
    #[must_use]
    pub fn pic(&self, size: Size, icon: usize) -> Option<Pic> {
        self.icons.of(size).get(icon).copied().flatten()
    }

    /// Whether the title bar shows Windows Mobile's "ok" (closes the screen).
    /// Not in the Weather app: back and Home do its job (the ruling,
    /// 2026-10-31, R162). Every screen so far is the Weather app's or Today,
    /// so none shows it; an app that wants it says so here.
    const fn shows_ok(&self) -> bool {
        false
    }

    /// The pictures the screens show with this forecast: the hero's and
    /// the Now page's big one, the five forecast cards, Hourly's card for
    /// any hour picked and the rows of its 24 hours and of 10 Day. Every
    /// hour's card picture is listed (a pick never waits on a decode, P1).
    #[must_use]
    pub fn wanted(&self) -> Wanted {
        let mut w = Wanted::default();
        let id = |sky| usize::from(Icon::of(sky).id() - 1);
        w.add(Size::Hero, id(self.wx.now.sky));
        // The sky the hero draws ([`Self::sky_now`]: the sky test's while
        // it is on). Its big picture was never asked for, so the hero
        // showed the forecast card's 66 px one in its place (the user on
        // the X51v, 2026-11-14, R207). The forecast's stays wanted beside
        // it (the store has two big slots): back from the test without a
        // decode.
        w.add(Size::Hero, id(self.sky_now()));
        // The same sky at the cards' 66 px: Classic's weather widget draws
        // it ([`Self::weather_now`]). It was made only when a forecast card
        // had that sky, so on a day whose sky no card showed the widget
        // drew the Weather app's own icon (the user on the X51v,
        // 2026-12-05, after the first fix). Wanted always, not only under
        // Classic: the desktop changes with no new forecast, and one more
        // 66 px picture in the store costs less than a widget drawn wrong
        // until the next.
        w.add(Size::Card, id(self.sky_now()));
        // And at Hourly's 160 px: the large widget's own picture (R544). It
        // was made only when an hour row had that sky, so with the
        // station's live sky in no hour (run os-0012: Tempest's Sunny, the
        // hours' skies cloudier) the widget drew the 66 px one in its place
        // (2026-12-07).
        w.add(Size::Mid, id(self.sky_now()));
        for d in &self.wx.days[1..6] {
            w.add(Size::Card, id(d.sky));
        }
        for h in &self.wx.hours {
            w.add(Size::Mid, id(h.sky));
            w.add(Size::Row, id(h.sky));
        }
        for d in &self.wx.days {
            w.add(Size::Row, id(d.sky));
        }
        w
    }

    /// The Today screen's five forecast cards: each day's condition (pack
    /// id less one) and the picture its card shows (`None`: the card is
    /// drawn without one). For the run log (R181: a card shown without its
    /// icon said nothing).
    #[must_use]
    pub fn today_cards(&self) -> [(u8, Option<Pic>); 5] {
        let mut out = [(0, None); 5];
        for (o, d) in out.iter_mut().zip(&self.wx.days[1..6]) {
            let id = Icon::of(d.sky).id() - 1;
            *o = (id, self.icons.card[usize::from(id)]);
        }
        out
    }

    /// The first alert in force's name (the header's chip).
    pub(crate) fn alert_name(&self) -> Option<&[u8]> {
        (self.n_alerts > 0).then(|| self.alerts[0].event.as_bytes())
    }

    /// Where the header's alert chip is (after the place and its dots).
    /// The live line's room: the band's width left of its dots.
    pub(crate) fn live_room(&self) -> u16 {
        rp_app::menu::MORE.x - 8 - (weather_app::PLACE_BTN.x + rp_app::MARGIN + 14)
    }

    /// Where the place menu's mark goes: after the place's name (cut to
    /// half the live line).
    pub(crate) fn place_mark_x(&self) -> u16 {
        let name = self.fonts.ui.width(self.wx.place.as_bytes());
        weather_app::PLACE_BTN.x + rp_app::MARGIN + 14 + name.min(self.live_room() / 2) + 6
    }

    /// The place menu's tap area: the live line from its left edge through
    /// the menu's mark and a finger's width past it, wherever the name ends
    /// (run, 2026-12-03: a long name, put the mark past the fixed 200 px
    /// button, so the arrow did nothing). Never under the three dots.
    pub(crate) fn place_rect(&self) -> Rect {
        let b = weather_app::PLACE_BTN;
        let end = (self.place_mark_x() + 8 + 22).min(rp_app::menu::MORE.x - 8);
        Rect::new(b.x, b.y, end.max(b.x + b.w) - b.x, b.h)
    }

    /// The Weather band menu's own actions (then Settings and About, as
    /// every app's, R412): Refresh, Places, and the station's instruments
    /// once one answers. With how many there are.
    #[must_use]
    pub fn weather_actions(&self) -> ([WeatherRow; 3], u8) {
        let acts = [
            (
                WeatherAct::Refresh,
                &b"Refresh"[..],
                &b"Read the forecast now"[..],
            ),
            (WeatherAct::Places, b"Places", b"Add, remove, choose"),
            (
                WeatherAct::Station,
                b"Station",
                b"Your station's instruments",
            ),
        ];
        (acts, if self.station.is_some() { 3 } else { 2 })
    }

    /// The band's menu over the page: the kit's ([`rp_app::menu::Menu`]),
    /// one glass panel under the dots, the actions, then Settings and
    /// About after a divider; the row pressed or focused in the blue glow.
    pub(crate) fn weather_menu_scene(&self, f: &mut Frame) {
        use rp_app::kit;
        use rp_app::menu::Menu;
        let (fonts, look) = (self.program_fonts(), self.program_look());
        let cx = self.program_ctx(&fonts, &look);
        let (acts, n) = self.weather_actions();
        kit::panel(f, &cx, Menu::sheet(n));
        let tail = [
            (&b"Settings"[..], &b"Weather's own page"[..]),
            (b"About", b"Version, credits"),
        ];
        let rows = acts[..usize::from(n)]
            .iter()
            .map(|a| (a.1, a.2))
            .chain(tail);
        let lit = |k: u8| {
            self.pressed == Some(Target::MoreItem(k)) || self.focus == Some(Target::MoreItem(k))
        };
        for (k, (word, note)) in rows.enumerate() {
            let k = k as u8;
            let r = Menu::row(n, k);
            if lit(k) {
                kit::key(f, &cx, r, kit::KeyState::On);
            } else if k > 0 && !lit(k - 1) {
                let (y, a) = if k == n {
                    (r.y - 5, 0x70)
                } else {
                    (r.y - 2, 0x28)
                };
                f.push(Cmd::Tint {
                    r: Rect::new(r.x + 10, y, r.w - 20, 1),
                    color: kit::alpha(TEXT, a),
                });
            }
            kit::text(f, r.x + 12, r.y + 21, cx.fonts.ui, TEXT, word);
            kit::fitted(f, r.x + 12, r.y + 40, cx.fonts.label, DIM, note, r.w - 24);
        }
    }

    /// About Weather: the kit's About page (as every app's), with the
    /// credits Weather owes.
    pub(crate) fn weather_about_scene(&self, f: &mut Frame) {
        let (fonts, look) = (self.program_fonts(), self.program_look());
        let cx = self.program_ctx(&fonts, &look);
        rp_app::menu::about(
            f,
            &cx,
            b"Weather",
            rp_app::kit::tint::WEATHER,
            &[
                b"Forecasts: Open-Meteo, the NWS",
                b"Weather icons by VClouds",
                b"Radar: NOAA MRMS, RainViewer; maps: Natural Earth, Mapzen",
            ],
        );
    }

    pub(crate) fn alert_rect(&self) -> Rect {
        self.alert_chip().map_or(Rect::new(0, 0, 0, 0), |(r, _)| r)
    }

    /// The band's alert chip and the part of the alert's name that fits
    /// it: it ends before the dots, a long name cut with ".." (run,
    /// 2026-10-31).
    pub(crate) fn station_key(&self) -> Option<Rect> {
        self.station?;
        let m = rp_app::menu::MORE;
        let w = self.fonts.label.width(b"STATION") + 28;
        Some(Rect::new(m.x - 8 - w, m.y, w, m.h))
    }

    /// The alert's chip on the band, and its words fitted (none if no
    /// alert is in force).
    pub(crate) fn alert_chip(&self) -> Option<(Rect, Line)> {
        let label = self.fonts.label;
        let name = self.alert_name()?;
        // On the band's title row, after "Weather", before the dots (R469:
        // the live line under it holds the place and the sky's summary).
        let x = rp_app::MARGIN + 14 + self.fonts.title.width(b"Weather") + 14;
        // Before the STATION key, as R147 had it.
        let end = self.station_key().map_or(rp_app::menu::MORE.x, |k| k.x) - 8;
        let room = end.saturating_sub(x + 34);
        let text = if label.width(name) > room {
            let k = rp_app::words::fit(label, name, room.saturating_sub(label.width(b"..")));
            Line::new().push(&name[..k]).push(b"..")
        } else {
            Line::new().push(name)
        };
        (room > 0).then(|| {
            (
                Rect::new(
                    x,
                    weather_app::HEAD.y + 12,
                    label.width(text.as_bytes()) + 34,
                    24,
                ),
                text,
            )
        })
    }

    /// The forecast shown is older than the refresh setting (3 hours
    /// with): the hero says when it came (look sheet item 9, the pick
    /// 2026-12-01). A stand-in has no age.
    pub(crate) fn forecast_old(&self) -> bool {
        let every = match u32::from(self.wset.refresh_minutes()) * 60_000 {
            0 => 3 * 3600 * 1000,
            e => e,
        };
        self.came_at
            .is_some_and(|at| self.now.wrapping_sub(at) >= every)
    }

    /// When the forecast was read, as a clock time ("sample" before any).
    pub(crate) fn read_at(&self) -> Line {
        match self.came_at {
            None if self.wants(Ask::Forecast) => Line::new().push(b"updating"),
            None => Line::new().push(b"sample"),
            Some(at) => {
                let ago = (self.now.wrapping_sub(at) / 60_000) as i32;
                let m = (i32::from(self.time.hour) * 60 + i32::from(self.time.minute) - ago)
                    .rem_euclid(24 * 60);
                self.region.time((m / 60) as u8, (m % 60) as u8, true)
            }
        }
    }

    /// Place `i` in the header's menu.
    const fn place_item(i: u8) -> Rect {
        Rect::new(
            8,
            weather_app::HEAD.y + weather_app::HEAD.h + i as u16 * 42,
            280,
            42,
        )
    }

    /// The header's place menu over the page.
    pub(crate) fn place_menu_scene(&self, f: &mut Frame) {
        let ui = self.fonts.ui;
        let n = self.wset.n_places;
        let r = Rect::new(
            8,
            weather_app::HEAD.y + weather_app::HEAD.h,
            280,
            u16::from(n) * 42,
        );
        self.glass(f, r, MENU_LEFT, MENU_RIGHT);
        for i in 0..n {
            let e = Self::place_item(i);
            let p = self.wset.places()[usize::from(i)];
            let color = if i == self.wset.current { FOCUS } else { TEXT };
            self.press_under(f, Target::PlaceItem(i));
            f.text(e.x + 16, e.y + 28, ui, color, p.name.as_bytes());
            self.decorate(f, Target::PlaceItem(i));
        }
    }

    /// An alert in full: its name, how severe and until when, the headline
    /// and its text, wrapped to the screen.
    pub(crate) fn alert_scene(&self, f: &mut Frame) {
        let (ui, label) = (self.fonts.ui, self.fonts.label);
        let r = Rect::new(12, 46, 456, H - 40 - 56);
        self.glass(f, r, MENU_LEFT, MENU_RIGHT);
        let Some(a) = self.alerts.first().filter(|_| self.n_alerts > 0) else {
            f.text(r.x + 16, r.y + 34, ui, TEXT, b"No alerts in force");
            return;
        };
        f.text(
            r.x + 16,
            r.y + 34,
            ui,
            weather_app::ALERT_TEXT,
            a.event.as_bytes(),
        );
        let sev: &[u8] = match a.severity {
            rp_weather::alerts::Severity::Extreme => b"EXTREME",
            rp_weather::alerts::Severity::Severe => b"SEVERE",
            rp_weather::alerts::Severity::Moderate => b"MODERATE",
            rp_weather::alerts::Severity::Minor => b"MINOR",
            rp_weather::alerts::Severity::Unknown => b"",
        };
        // Until "NOVEMBER 2 11:00 AM" (or "2 NOVEMBER 11:00", the region's
        // order and clock), from the service's local ISO time
        // ("2026-11-02T11:00:00-07:00"); anything else as it came.
        let u = a.until.as_bytes();
        let num = |r: core::ops::Range<usize>| {
            u.get(r)?
                .iter()
                .try_fold(0u8, |n, &c| c.is_ascii_digit().then(|| n * 10 + (c - b'0')))
        };
        let until = match (num(5..7), num(8..10), num(11..13), num(14..16)) {
            (Some(mo @ 1..=12), Some(d @ 1..=31), Some(h @ 0..=23), Some(mi @ 0..=59)) => {
                let month = MONTHS[usize::from(mo - 1)];
                let date = if self.region.month_first {
                    Line::new().push(month).push(b" ").num(i32::from(d))
                } else {
                    Line::new().num(i32::from(d)).push(b" ").push(month)
                };
                date.push(b" ")
                    .push(self.region.time(h, mi, true).as_bytes())
            }
            _ => Line::new().push(u.get(..16).unwrap_or(u)),
        };
        let meta = Line::new()
            .push(sev)
            .push(b"  UNTIL ")
            .push(until.as_bytes());
        f.text(r.x + 16, r.y + 58, label, DIM, meta.as_bytes());
        // The headline and the words, all of them, in a window the stylus
        // drags and the D-pad scrolls (R475, 2026-12-03: every screen by
        // D-pad and stylus; a long warning's end was cut off).
        f.push(Cmd::Clip { r: ALERT_BOX });
        let top = i32::from(ALERT_BOX.y) + 26 - self.alert_scroll.offset();
        self.alert_words(Some(f), top);
        f.push(Cmd::Clip {
            r: Rect::new(0, 0, W, H),
        });
        if self.n_alerts > 1 {
            let more = Line::new()
                .num(i32::from(self.n_alerts - 1))
                .push(b" more in force");
            f.text(r.x + 16, r.y + r.h - 12, label, DIM, more.as_bytes());
        }
    }

    /// The alert's headline and words from `top` (the first line's
    /// baseline), each line to the card's width, drawn into `f` where they
    /// show in [`ALERT_BOX`]; returns how tall they are.
    fn alert_words(&self, mut f: Option<&mut Frame>, top: i32) -> i32 {
        let Some(a) = self.alerts.first().filter(|_| self.n_alerts > 0) else {
            return 0;
        };
        let ui = self.fonts.ui;
        let mut y = top;
        for (text, color) in [
            (a.headline.as_bytes(), TEXT),
            (self.alert_text.as_bytes(), DIM),
        ] {
            let mut rest = text;
            while !rest.is_empty() {
                // Words to the line's width.
                let mut end = rest.len();
                while ui.width(&rest[..end]) > ALERT_BOX.w - 32 {
                    end = rest[..end]
                        .iter()
                        .rposition(|&b| b == b' ')
                        .unwrap_or_else(|| rp_app::words::back(rest, end));
                }
                let (lo, hi) = (
                    i32::from(ALERT_BOX.y),
                    i32::from(ALERT_BOX.y) + i32::from(ALERT_BOX.h),
                );
                if let Some(f) = f.as_deref_mut()
                    && y + 8 > lo
                    && y - 22 < hi
                {
                    f.text(ALERT_BOX.x + 16, y as u16, ui, color, &rest[..end]);
                }
                rest = rest[end..].strip_prefix(b" ").unwrap_or(&rest[end..]);
                y += 26;
            }
            y += 12;
        }
        y - top
    }

    /// How far the alert's words scroll (their height past the window).
    fn alert_max(&self) -> u16 {
        (self.alert_words(None, 0) + 8 - i32::from(ALERT_BOX.h)).clamp(0, 30_000) as u16
    }

    /// The app's name in the title bar.
    pub fn title(&self) -> &'static str {
        if let Some(l) = &self.lock {
            return if l.mode == lock::Mode::Unlock {
                "Locked"
            } else {
                "PIN"
            };
        }
        match self.screen {
            // the switcher's: the app whose card is in front
            Screen::Today => match self.turning() {
                Some(c @ 1..) => rp_app::system::RING_PAGES[usize::from(c) - 1],
                _ => self.switcher_title(),
            },
            Screen::Weather => "Weather",
            Screen::WeatherSettings => "Weather settings",
            Screen::WeatherPlaces => "Places",
            Screen::AddPlace => "Add a place",
            Screen::WeatherFrom => "Weather from",
            Screen::KeyEntry => "Station key",
            Screen::Station => "Your station",
            Screen::Alert => "Weather alert",
            Screen::WeatherAbout => "About Weather",
            Screen::Program => self.program.borrow().as_ref().map_or("", |p| p.title()),
        }
    }

    /// The alerts in force as the service answers them (NWS GeoJSON), as
    /// the dock's relay brings them: for the PC's previews, which have no
    /// relay.
    pub fn set_alerts_from_nws(&mut self, json: &[u8]) {
        self.n_alerts =
            rp_weather::alerts::from_nws(json, &mut self.alerts, &mut self.alert_text) as u8;
        self.dirty(weather_app::HEAD);
    }

    /// A station's reading as Tempest answers it: for the PC's previews,
    /// which have no relay.
    pub fn set_station_from_tempest(&mut self, json: &[u8]) {
        self.station = rp_weather::tempest::station_now(json);
        self.station_at = self.now;
        self.restate();
    }

    /// Hourly's graph picture, painted by the device with
    /// [`Shell::paint_graph`] for the forecast [`Shell::graph_key`] names.
    pub fn set_graph(&mut self, pic: Option<Pic>) {
        if self.graph != pic {
            self.graph = pic;
            self.restate();
        }
    }

    /// Hourly's graph picture held.
    #[must_use]
    pub fn graph(&self) -> Option<Pic> {
        self.graph
    }

    /// The size of Hourly's graph picture.
    #[must_use]
    pub fn graph_size(&self) -> (u16, u16) {
        weather_app::GRAPH_PIC
    }

    /// The open chart's line picture held.
    #[must_use]
    pub fn chart_pic(&self) -> Option<Pic> {
        self.chart_pic
    }

    /// The open chart's line picture, painted by the device with
    /// [`Shell::paint_chart_pic`] for the chart [`Shell::chart_pic_key`]
    /// names.
    pub fn set_chart_pic(&mut self, pic: Option<Pic>) {
        if self.chart_pic != pic {
            self.chart_pic = pic;
            self.restate();
        }
    }

    /// What the open chart's line shows (`None`: no chart open): a new key
    /// is a new picture to paint.
    #[must_use]
    pub fn chart_pic_key(&self) -> Option<u32> {
        self.chart.map(|c| self.chart_key(c))
    }

    /// What Hourly's graph picture shows (its hours' temperatures): a new
    /// key is a new picture to paint.
    #[must_use]
    pub fn graph_key(&self) -> u32 {
        self.wx.hours[..12].iter().fold(0x811C_9DC5u32, |h, x| {
            (h ^ u32::from(x.temp.cast_unsigned())).wrapping_mul(0x0100_0193)
        })
    }

    /// An icon pack is being read from the card (about two seconds the
    /// first time): said at once, so the tap is seen to have worked.
    pub fn icons_loading(&mut self) {
        self.show_notice("Loading icons");
    }

    /// The pack the settings name couldn't be read: back to the default.
    pub fn icon_pack_failed(&mut self) {
        self.wset.pack = 0;
        self.show_notice("Pack not on the card");
        self.want(Ask::Save);
        self.dirty(Rect::new(0, 0, W, H));
    }

    /// Marks the whole screen to be drawn (the device's hand-back from a
    /// picture composed ahead to the renderer's own screens).
    pub fn redraw_all(&mut self) {
        self.dirty(Rect::new(0, 0, W, H));
    }

    /// The 2700G's memory was a game's (Game Mode's hand-back, os-build.md
    /// O4c-7): the whole screen drawn, and no return to Today started from
    /// a picture kept before the game (it is gone).
    pub fn chip_memory_lost(&mut self) {
        self.today_kept_n = None;
        self.from_kept = false;
        self.redraw_all();
    }

    /// A game ended, its last scene kept: the program open under it carries
    /// on as one opened again does, and asks anew what may have changed.
    pub fn game_ended(&mut self) {
        if let Some(p) = self.program.borrow_mut().as_mut() {
            // (a plain opening: no program has a reason to say no)
            let _ = self.owning(|| rp_app::Program::reopen(p, 0));
        }
        self.redraw_all();
    }

    /// Marks `r` to be drawn: the device changed what lies under it (the
    /// radar's wallpaper bands switched to another frame, R184 step 2).
    pub fn redraw(&mut self, r: Rect) {
        self.dirty(r);
    }

    /// Whether anything waits to be drawn.
    #[must_use]
    pub fn needs_frame(&self) -> bool {
        // (the light off, the battery empty: nobody sees one, so what
        // changed waits for the light)
        (self.damaged > 0 || self.restated) && !self.light_off()
    }

    /// Data changed that may show on any screen, or none: the next frame
    /// draws only where its draw list differs from the last one's (R191:
    /// marked whole, Today was drawn whole for each icon decoded at
    /// start-up and Settings for each forecast and radar answer, though
    /// nothing on it changed, run today-0115). Never for a change under
    /// the list (the wallpaper, the radar map): those mark their area.
    pub(crate) fn restate(&mut self) {
        self.restated = true;
    }

    /// Room for the last two frames' command keys ([`SHOWN_WORDS`] words
    /// or more), so a restatement draws only what changed. Without it every
    /// restatement draws the whole screen.
    pub fn keep_lists(&mut self, words: &'static mut [u32]) {
        if words.len() >= SHOWN_WORDS {
            self.shown = Some(words);
            self.shown_n = None;
        }
    }

    /// Room for Today's last list as it is left ([`LIST_WORDS`] words or
    /// more), for a caller that keeps Today's picture as it leaves
    /// ([`Self::take_left_today`]) and starts the return from it
    /// ([`Self::take_from_kept`]): the return then marks only where Today's
    /// list differs from the kept one (the ruling of 2026-11-12 on R191:
    /// the return was drawn whole, 706 blits, 55.5 ms on the X51v). Needs
    /// [`Self::keep_lists`] too.
    pub fn keep_today_list(&mut self, words: &'static mut [u32]) {
        if words.len() >= LIST_WORDS {
            self.today_kept = Some(words);
            self.today_kept_n = None;
        }
    }

    /// While another screen is up: Today's frame as a return would draw it
    /// now (the menu closed, nothing focused), built into `f` with the
    /// whole screen marked, the shell's state unchanged; and whether the
    /// list kept as Today was left still matches it. `None` on Today or
    /// with no kept list. Stale, the caller composes `f` into the kept
    /// picture and calls [`Self::today_composed`] (the ruling of 2026-11-12
    /// on R191, the Reveal pattern: run today-0139 kept Today in the light
    /// look and came back in the dark, half the screen redrawn).
    pub fn today_ahead(&mut self, f: &mut Frame) -> Option<bool> {
        if self.screen == Screen::Today || self.today_kept.is_none() {
            return None;
        }
        let saved = (self.screen, self.menu_open, self.focus, self.pressed);
        (self.screen, self.menu_open, self.focus, self.pressed) =
            (Screen::Today, false, None, None);
        f.clear();
        f.damage(Rect::new(0, 0, W, H));
        self.scene(f);
        self.look(f);
        self.home_over(f);
        self.glow_pass(f, 0);
        self.contrast_pass(f, 0);
        f.tint_the_glass(); // (as `frame` ends, R487)
        (self.screen, self.menu_open, self.focus, self.pressed) = saved;
        let k = rp_draw::changes::KEY_WORDS;
        let kept = self.today_kept.as_deref()?;
        Some(
            self.today_kept_n
                .is_some_and(|m| rp_draw::changes::same_keys(f, &kept[..m * k])),
        )
    }

    /// `f` (from [`Self::today_ahead`]) was composed into the kept picture:
    /// a return now marks only where Today differs from it.
    pub fn today_composed(&mut self, f: &Frame) {
        if let Some(kept) = self.today_kept.as_deref_mut() {
            self.today_kept_n = rp_draw::changes::cmd_keys(f, kept);
            self.today_kept_light = self.light();
        }
    }

    /// Whether the last frame left Today (once): the caller keeps the
    /// picture shown before that frame draws.
    pub fn take_left_today(&mut self) -> bool {
        core::mem::take(&mut self.left_today)
    }

    /// Whether the music is to stop (Music closed by its X, R865), once.
    pub fn take_stop_music(&mut self) -> bool {
        core::mem::take(&mut self.stop_music)
    }

    /// Whether a full-screen app's minimize and X show: an app open in its
    /// window, not a desktop's, not under the lock.
    fn shows_caption(&self) -> bool {
        // every full-screen app, Weather's screens too (2026-12-18)
        !matches!(self.screen, Screen::Today)
            && !self.has_desk()
            && self.lock.is_none()
            && self.align.is_none()
            && self.standby.is_none()
    }

    /// The minimize and X, the marks alone on the bar (the pick C from
    /// R865's sheet, 2026-12-18), stylus-pressed and D-pad-focused as
    /// every title-bar key.
    #[inline(never)]
    fn draw_caption(&self, f: &mut Frame) {
        let mark = TEXT;
        for t in [Target::Minimize, Target::CloseApp] {
            self.press_under(f, t);
        }
        // minimize: a bar low in its box
        f.push(Cmd::Tint {
            r: Rect::new(CAPTION_MIN.x + 10, 22, 14, 3),
            color: mark,
        });
        marks::mark(f, CAPTION_X.x + 11, 11, mark, marks::CLOSE);
        self.decorate(f, Target::Minimize);
        self.decorate(f, Target::CloseApp);
    }

    /// Whether `x, y` is on a full-screen app's minimize or X (the bar's
    /// shade leaves them their taps).
    pub(crate) fn on_caption(&self, x: u16, y: u16) -> bool {
        self.shows_caption() && (CAPTION_MIN.contains_point(x, y) || CAPTION_X.contains_point(x, y))
    }

    /// The open app minimized (R865): off the screen, kept alive and warm,
    /// back at once from the switcher; its music plays on.
    fn minimize_app(&mut self) -> Action {
        if self.screen != Screen::Program {
            self.weather_kept = Some((self.screen, self.tab, self.day_open()));
        }
        self.go_today();
        Action::Redraw
    }

    /// The open app closed by its X (R865): its process ended as a swipe
    /// in the switcher ends it, and Music's music with it (2026-12-18).
    fn close_app(&mut self) -> Action {
        let n = self
            .open_n
            .map(|(n, _)| n)
            .filter(|_| self.screen == Screen::Program);
        self.weather_kept = None;
        self.go_today();
        if let Some(n) = n {
            self.end_app(n);
            self.tell_running();
        }
        Action::Redraw
    }

    /// App `n` ended by hand: its warm copy and its place in the switcher
    /// let go, and Videos' film or Music's song with it, as by the app's
    /// own X (minimized, they play on).
    pub(crate) fn end_app(&mut self, n: u8) {
        self.stop_music |= n == rp_app::system::MUSIC;
        self.drop_warm(n);
        self.recent.forget(n);
        self.stop_film |= n == rp_app::system::VIDEOS;
    }

    /// Whether the last frame returned to Today marking only where its list
    /// differs from the one kept as it was left (once): the caller starts
    /// that frame from the picture kept then, or, if it can't, marks the
    /// whole screen.
    pub fn take_from_kept(&mut self) -> bool {
        core::mem::take(&mut self.from_kept)
    }

    /// Whether this is a development image (its Start menu has "Back to
    /// loader"): only then does the PC's `RPCMD HOME` do the same.
    #[must_use]
    pub const fn dev_exit(&self) -> bool {
        self.dev_exit
    }

    fn menu_len(&self) -> u8 {
        let dev = match (self.dev_exit, self.start_tools) {
            (false, _) => 0,
            (true, true) => DEV_MENU.len(),
            (true, false) => 1,
        };
        (MENU.len() + dev) as u8 - self.start_hides().count_ones() as u8
    }

    /// [`MENU`]'s entries not in Start now: those the user left out, and
    /// Videos while a test image has its tools there (no program is on that
    /// card, and with its row the tools ran under the softkeys).
    fn start_hides(&self) -> u16 {
        let tools = self.dev_exit && self.start_tools;
        self.system.start_hidden & rp_app::system::START_HIDEABLE
            | u16::from(tools) << rp_app::system::START_VIDEOS
    }

    /// Start's row `i` as an index in [`MENU`] (its left-out entries
    /// skipped), or past it into the test image's own.
    fn menu_index(&self, i: u8) -> usize {
        let hidden = self.start_hides();
        let mut row = 0;
        for k in 0..MENU.len() {
            if hidden & (1 << k) != 0 {
                continue;
            }
            if row == usize::from(i) {
                return k;
            }
            row += 1;
        }
        MENU.len() + usize::from(i) - row
    }

    /// How many entries the Start menu has (`dev`: a test image's; `tools`:
    /// with Start's tools, Settings not on the card).
    #[must_use]
    pub const fn menu_entries(dev: bool, tools: bool) -> u8 {
        MENU.len() as u8
            + match (dev, tools) {
                (false, _) => 0,
                // (Videos' row out: [`Self::start_hides`])
                (true, true) => DEV_MENU.len() as u8 - 1,
                (true, false) => 1,
            }
    }

    /// Start's tools (the align screen, the wallpaper comparison, the sky
    /// test) in a test image's menu: on where Settings isn't on the card
    /// (the emulator's test cards), off where Settings' Screen & region
    /// has them (One Settings, R586). On until told.
    pub fn start_tools(&mut self, on: bool) {
        self.start_tools = on;
    }

    /// Start's mark left out (R860), or back in.
    pub fn start_bare(&mut self, on: bool) {
        if self.start_bare != on {
            self.start_bare = on;
            self.dirty(START_BOX);
        }
    }

    /// The OS is on its way out (R860): the Start menu closed and Today up,
    /// as Home does it; the shutdown screen begins from there.
    pub fn leaving(&mut self) {
        self.set_menu(false);
        self.go_today();
    }

    fn menu_rect(&self) -> Rect {
        Rect::new(
            MENU_X,
            MENU_Y,
            MENU_W,
            u16::from(self.menu_len()) * MENU_ROW + 8,
        )
    }

    /// Start menu entry `label`'s row, by name, so a test that taps Start
    /// never counts rows (kit os-0031: Music's row moved every row below
    /// it and the emulator's happy path tapped Programs' old place).
    ///
    /// # Panics
    /// `label` isn't one of the OS's entries (a test's typo, at once).
    #[must_use]
    pub fn menu_row(label: &str) -> u8 {
        let mut i = 0;
        while i < MENU.len() {
            if MENU[i].eq_ignore_ascii_case(label) {
                return i as u8;
            }
            i += 1;
        }
        panic!("no such Start menu entry");
    }

    /// Where Start menu entry `i` is.
    #[must_use]
    pub fn menu_entry(i: u8) -> Rect {
        Rect::new(
            MENU_X + 4,
            MENU_Y + 4 + u16::from(i) * MENU_ROW,
            MENU_W - 8,
            MENU_ROW,
        )
    }

    /// Start's row `i`'s label.
    #[must_use]
    pub fn menu_label(&self, i: u8) -> &'static str {
        let i = self.menu_index(i);
        MENU.get(i)
            .or_else(|| DEV_MENU.get(i - MENU.len()).filter(|_| self.start_tools))
            .copied()
            .unwrap_or(BACK_TO_LOADER)
    }

    /// Whether the wallpaper-only view is up (the test image's comparison).
    #[must_use]
    pub fn wallpaper_only(&self) -> bool {
        self.bare
    }

    /// The notice naming the comparison's wallpaper.
    fn show_depth(&mut self) {
        self.show_notice(if self.wall_plain {
            SHOWING_PLAIN
        } else {
            SHOWING_DITHERED
        });
    }

    /// Switches the comparison's wallpaper (dithered or plain): everything
    /// is redrawn over the new wallpaper, and a notice names it.
    fn switch_depth(&mut self) -> Action {
        self.wall_plain = !self.wall_plain;
        self.show_depth();
        self.dirty(Rect::new(0, 0, W, H));
        Action::WallpaperDepth {
            dithered: !self.wall_plain,
        }
    }

    /// Where a target is on screen.
    #[must_use]
    pub fn rect_of(&self, t: Target) -> Rect {
        match t {
            Target::Start => START,
            Target::Bar => shade::BAR,
            Target::Volume => self.volume_key(),
            Target::Radios => self.radio_key_at(),
            Target::Quick(i) => quick_rect(i),
            Target::SoftLeft => SOFT_LEFT,
            Target::SoftRight => SOFT_RIGHT,
            Target::Orb => ORB,
            Target::Keys => KEYS,
            Target::Menu(i) => Self::menu_entry(i),
            Target::Hero => HERO,
            Target::Day(i) => day_rect(i),
            Target::DayRow(i) => weather_app::day_row(i),
            Target::Chip(i) => Self::chip_rect(i),
            Target::Tab(i) => weather_app::tab_rect(i),
            Target::Back | Target::Row(_) | Target::Cap(_) => self.settings_rect(t),
            Target::Play => weather_app::PLAY,
            Target::More => rp_app::menu::MORE,
            Target::MoreItem(k) => rp_app::menu::Menu::row(self.weather_actions().1, k),
            Target::Ok => OK_BOX,
            Target::Minimize => CAPTION_MIN,
            Target::CloseApp => CAPTION_X,
            Target::PlaceMenu => self.place_rect(),
            Target::StationKey => self.station_key().unwrap_or(Rect::new(0, 0, 0, 0)),
            Target::PlaceItem(i) => Self::place_item(i),
            Target::Look(i) => self.look_segment(i),
            Target::LookSheet(i) => self.look_choice(i),
            Target::TimePick(i) => self.time_pick_key(i),
            Target::Alert => self.alert_rect(),
            Target::Timeline => weather_app::TIMELINE,
            Target::Reading(i) => self.reading_rect(i),
            Target::Span(i) => chart::span_chip(i),
            Target::Agenda => CALENDAR_PANEL,
            Target::Cards => cards::DOTS,
            Target::TasksLine => TASKS_LINE,
        }
    }

    /// The targets that can be tapped or focused now, front first.
    fn targets(&self) -> impl Iterator<Item = Target> + '_ {
        let menu = (0..self.menu_len())
            .filter(|_| self.menu_open)
            .map(Target::Menu);
        let (hero, quick, tabs) = match self.screen {
            Screen::Today => (1, QUICK.len() as u8, 0),
            Screen::Weather => (0, 0, weather_app::TAB_NAMES.len() as u8),
            _ => (0, 0, 0),
        };
        let back = u8::from(self.screen != Screen::Today);
        // (a day open lies over the tabs' own controls)
        let tabbed = self.on_tabs();
        let weather = self.screen == Screen::Weather;
        let radar = u8::from(self.screen == Screen::Weather && self.tab == weather_app::RADAR);
        let caps = if self.has_keyboard() {
            weather_settings::CAPS
        } else {
            0
        };
        // The organiser apps' controls and the reminder banner's buttons
        // before what they may lie over (the banner over Today's hero).
        // (minimize and X before the bar they lie on)
        // (one list either way: a chain per key grew every caller, R865)
        const HEAD: [Target; 5] = [
            Target::Start,
            Target::Minimize,
            Target::CloseApp,
            Target::Bar,
            Target::Volume,
        ];
        const HEAD_BARE: [Target; 3] = [Target::Start, Target::Bar, Target::Volume];
        let head: &'static [Target] = if self.shows_caption() {
            &HEAD
        } else {
            &HEAD_BARE
        };
        let today = head
            .iter()
            .copied()
            .chain(self.shows_ok().then_some(Target::Ok))
            .chain((0..back).map(|_| Target::Back))
            .chain((0..hero).map(|_| Target::Hero))
            .chain((0..hero * DAY_TILES).map(Target::Day))
            // The tasks line before the panel it lies on.
            .chain(
                (0..hero)
                    .filter(|_| self.today_card() == rp_app::system::TodayCard::Agenda)
                    .map(|_| Target::TasksLine),
            )
            .chain((0..hero).map(|_| Target::Agenda))
            .chain(
                (0..hero)
                    .filter(|_| self.cards() > 1)
                    .map(|_| Target::Cards),
            )
            .chain((0..quick).map(Target::Quick))
            .chain((0..tabs).map(Target::Tab))
            .chain(
                (0..rp_weather::DAYS as u8)
                    .filter(move |_| {
                        tabbed && self.tab == 2 && !self.place_menu && !self.weather_menu
                    })
                    .map(Target::DayRow),
            )
            .chain(
                (0..day_page::CHIPS)
                    .filter(move |_| self.day_open().is_some() && !self.weather_menu)
                    .map(Target::Chip),
            )
            .chain(
                (0..self.weather_actions().1 + 2)
                    .filter(move |_| self.weather_menu && weather)
                    .map(Target::MoreItem),
            )
            .chain((weather).then_some(Target::More))
            .chain((tabbed && self.station.is_some()).then_some(Target::StationKey))
            .chain((tabbed).then_some(Target::PlaceMenu))
            .chain((tabbed && self.alert_name().is_some()).then_some(Target::Alert))
            .chain(
                (0..self.wset.n_places)
                    .filter(move |_| self.place_menu && tabbed)
                    .map(Target::PlaceItem),
            )
            .chain(
                // The set times' keys before the card they lie on.
                [2, 3, 0, 1]
                    .into_iter()
                    .filter(|_| self.look_sheet && self.screen == Screen::WeatherSettings)
                    .map(Target::LookSheet),
            )
            .chain(
                (0..=weather_settings::PICK_DONE)
                    .filter(|_| self.time_pick.is_some() && self.screen == Screen::WeatherSettings)
                    .map(Target::TimePick),
            )
            .chain(
                (0..3)
                    .filter(|_| {
                        self.screen == Screen::WeatherSettings && self.appearance_row().is_some()
                    })
                    .map(Target::Look),
            )
            .chain((0..self.rows()).map(Target::Row))
            .chain((0..caps).map(Target::Cap))
            .chain((0..radar).flat_map(|_| [Target::Play, Target::Timeline]))
            .chain(
                (0..8)
                    .filter(|&i| self.reading_shown(i))
                    .map(Target::Reading),
            )
            .chain((0..2).filter(|_| self.chart.is_some()).map(Target::Span))
            .chain([Target::SoftLeft])
            .chain(self.orb_shown().then_some(Target::Orb))
            .chain(self.keys_shown().then_some(Target::Keys))
            .chain([Target::SoftRight])
            // With the menu open only Start (to close it) and the menu act;
            // with a chart open, Start, its chips and the softkeys.
            .filter(|t| !self.menu_open || *t == Target::Start)
            .filter(|t| {
                self.chart.is_none()
                    || matches!(
                        t,
                        Target::Start | Target::Span(_) | Target::SoftLeft | Target::SoftRight
                    )
            });
        menu.chain(today)
    }

    fn hit(&self, x: u16, y: u16) -> Option<Target> {
        // The status bar's tap is the shade's own (`shade_input`), its
        // speaker's the volume's (`volume_input`), first.
        self.targets()
            .filter(|&t| !matches!(t, Target::Bar | Target::Volume | Target::Radios))
            .find(|&t| self.rect_of(t).contains_point(x, y))
    }

    /// Advances time to `now_ms` (any monotonic millisecond count): a
    /// notice past its time goes.
    pub fn tick(&mut self, now_ms: u32) -> Action {
        // A mouse's right-button hold lifting (ADR-0033 P4).
        let lifted = self.ptr.tick(now_ms).map(|s| {
            self.now = now_ms;
            self.stroke(s)
        });
        // A lift held back: nothing followed it (R1239).
        let owed = self.strokes.due(now_ms).map(|l| self.owed_lift(l));
        let a = self.tick_inner(now_ms);
        let a = owed.map_or(a, |o| o.and(a));
        let held = self.del_tick(now_ms) | self.hold_tick() | self.sizes_tick();
        let a = if held && a == Action::Nothing {
            Action::Redraw
        } else {
            a
        };
        match lifted {
            Some(l) if !matches!(l, Action::Nothing | Action::Redraw) => l,
            Some(Action::Redraw) if a == Action::Nothing => Action::Redraw,
            _ => a,
        }
    }

    /// DEL's hold at `now` (R1026): its next delete made when due, or a
    /// one-line field emptied once it is held long enough. Whether it
    /// deleted.
    fn del_tick(&mut self, now: u32) -> bool {
        let Some(mut h) = self.del_hold else {
            return false;
        };
        if h.cleared || now.wrapping_sub(h.next) >= 1 << 31 {
            return false;
        }
        let held = now.wrapping_sub(h.since);
        let line = !matches!(self.prog_field, Some(rp_app::Field::Sentence));
        let n = if line && held >= DEL_CLEAR_AFTER {
            h.cleared = true;
            DEL_CLEAR_MAX
        } else {
            1
        };
        for _ in 0..n {
            self.del_once();
        }
        h.n = h.n.saturating_add(n);
        h.next = now.wrapping_add(if held >= DEL_FAST_AFTER {
            DEL_FAST_MS
        } else {
            DEL_SLOW_MS
        });
        self.del_hold = Some(h);
        true
    }

    /// One delete into the field the keyboard types in: the program's, or
    /// the shell's own (Weather settings' typed line).
    fn del_once(&mut self) {
        if self.prog_field.is_some() {
            self.kb_event(rp_app::Event::Delete);
        } else if self.typed_n > 0 {
            rp_app::words::rub(&self.typed, &mut self.typed_n);
            self.typed[self.typed_n..].fill(0);
            self.field_changed();
        }
    }

    fn tick_inner(&mut self, now_ms: u32) -> Action {
        self.now = now_ms;
        if core::mem::take(&mut self.played) {
            self.last_input = now_ms;
        }
        self.rec_tick(now_ms);
        self.delete_tick(now_ms);
        self.volume_keep();
        // A ringing alarm is seen, lit and heard until it is answered: no
        // clock face, dimmed light, lock or ring of pages in its way, and
        // its next ring before anything below can return (R1182).
        if self.alarm_up() && self.standby.is_some() {
            self.wake_for_alert();
            return Action::Redraw;
        }
        self.alarm_tick();
        if let Some(a) = self.alarm_hold_tick() {
            return a;
        }
        if !self.alarm_up() && self.lock_due(now_ms) {
            self.lock_up(lock::Mode::Unlock);
        }
        self.words_tick(now_ms);
        let entered = self.standby_due(now_ms);
        if entered {
            self.enter_standby();
        }
        // The face up: only its minute; a notice said under it (the battery
        // low) waits for the wake and has its time then (R1182: it ended
        // unseen, and is said once a drain). An app under it is held.
        if self.standby.is_some() {
            match self.notice.as_mut() {
                // (one shown before the face, its time over)
                Some((_, until)) if entered && now_ms.wrapping_sub(*until) < 1 << 31 => {
                    self.notice = None;
                }
                Some((_, until)) => *until = now_ms.wrapping_add(NOTICE_MS),
                None => {}
            }
            return if self.standby_tick() || entered {
                Action::Redraw
            } else {
                self.held_tick(now_ms)
            };
        }
        if self.carousel.is_some() && self.screen != Screen::Today {
            self.close_carousel();
        }
        let slow = self.motion_allowed();
        if let Some(c) = self.carousel.as_mut() {
            let o = if slow { None } else { c.at_once() };
            let o = o.unwrap_or_else(|| c.tick(now_ms));
            return self.carousel_out(o);
        }
        if let Some(a) = self.switcher_tick(now_ms) {
            return a;
        }
        self.net_tick();
        // An app's window opening: its next step, then the whole screen
        // once it is open.
        // (Opening, the app's screen; closing, Today's: anywhere else it
        // was left mid-way.)
        let its_screen = if self.prog_back && self.program.borrow().is_none() {
            Screen::Today
        } else {
            Screen::Program
        };
        if self.prog_step.is_some() && self.screen != its_screen {
            self.end_opening();
            return Action::Redraw;
        }
        if let Some((start, from, ms)) = self.prog_open {
            // Captured first (four frames, the screen as it was), the clock
            // not running yet.
            if matches!(self.prog_step, Some(OpenStep::Capture(_))) {
                self.restate();
                return Action::Redraw;
            }
            // It begins at the first step after the capture, not at the
            // touch.
            let start = if core::mem::take(&mut self.prog_fresh) {
                self.prog_open = Some((now_ms, from, ms));
                now_ms
            } else {
                start
            };
            if now_ms.wrapping_sub(start) >= ms {
                // Whole: one frame more lands it.
                self.prog_open = None;
                self.prog_step = Some(OpenStep::Land);
            }
            // (The step is the frame's layers, not its list: nothing in it
            // changed.)
            self.restate();
            return Action::Redraw;
        }
        // The desktop has something to paint while it is at rest (R1146:
        // its dials' pieces, a step each): its first step.
        self.desk_look();
        if self.prog_anim.is_none()
            && self.desk_home()
            && !self.desk_start
            && (self.desk_due_in(now_ms) == Some(0)
                || self
                    .desk
                    .borrow()
                    .as_ref()
                    .is_some_and(rp_app::desktop::Home::quick))
        {
            self.prog_anim = Some(now_ms);
        }
        // What the program's late answer opens.
        if self.screen == Screen::Program
            && let Some(r) = self.prog_owed.take()
        {
            return self.program_done(r);
        }
        if let Some(p) = self.desk_owed.take()
            && (self.desk_home() || self.desk_start)
        {
            self.set_desk_start(false);
            return self.open_place(p);
        }
        // A program's motion: its next step when due.
        if let Some(due) = self.prog_anim
            && now_ms.wrapping_sub(due) < 1 << 31
        {
            self.prog_anim = None;
            if self.desk_start || self.desk_home() {
                // A desktop's motion or its press held (its icon menu).
                let a = self.desk_tick();
                if a != Action::Nothing {
                    return a;
                }
            } else if self.screen == Screen::Program {
                // The program's answer itself: a change or a place asked
                // on a step of its clock is the caller's to do.
                let a = self.program_event(rp_app::Event::Tick);
                if a != Action::Nothing {
                    return a;
                }
            }
        }
        if self.radar_step(now_ms) && self.anim.is_none() && self.notice.is_none() {
            return Action::Redraw;
        }
        if self.sky_step(now_ms) && self.notice.is_none() {
            return Action::Redraw;
        }
        if self.screen == Screen::Alert && self.alert_scroll.step(now_ms) {
            self.dirty(ALERT_BOX);
            return Action::Redraw;
        }
        if self.screen == Screen::Weather && self.scroll.step(now_ms) {
            self.page_moved();
            if self.anim.is_none() && self.notice.is_none() {
                return Action::Redraw;
            }
        }
        if let Some(start) = self.anim {
            // A page arriving: redraw it every pass until it's in place.
            let area = self.page_area();
            // On the planes an entrance moves the layer's window only
            // (Reveal: its window's new edge and the gliding band on screen
            // 0 too, R470).
            let planes = self.layer_tab().is_some();
            let was = self.reveal_last.take();
            if now_ms.wrapping_sub(start) >= weather_app::ANIM_MS {
                self.anim = None;
                self.expanding = false;
            }
            if let Some(was) = was.filter(|_| self.screen == Screen::Weather) {
                let now = self.reveal_window();
                self.reveal_dirty(was, now.unwrap_or(Rect::new(0, TITLE.h, W, H - TITLE.h)));
                self.reveal_last = now;
            }
            if !planes {
                self.dirty(area);
            }
            if self.notice.is_none() {
                return Action::Redraw;
            }
        }
        if self.wl_tick(now_ms) && self.notice.is_none() {
            return Action::Redraw;
        }
        match self.notice {
            Some((_, until)) if now_ms.wrapping_sub(until) < 1 << 31 => {
                self.notice = None;
                self.dirty(self.notice_area());
                Action::Redraw
            }
            _ => Action::Nothing,
        }
    }

    /// Sets the time shown; only what changed is redrawn.
    pub fn set_time(&mut self, t: Time) -> Action {
        if t == self.time {
            return Action::Nothing;
        }
        let date_changed =
            (t.weekday, t.day, t.month) != (self.time.weekday, self.time.day, self.time.month);
        let was_light = self.light();
        self.time = t;
        self.dirty(TITLE_CLOCK);
        // The shade's time, date and Auto's line (R448).
        if self.shade {
            self.dirty(shade::SHEET);
        }
        // The forecast turning old: the hero (and the Now page's card)
        // gains its UPDATED line (look sheet item 9).
        if self.forecast_old() != self.hero_old {
            self.hero_old = !self.hero_old;
            self.dirty(HERO);
            if self.screen == Screen::Weather {
                self.dirty(weather_app::PAGE);
            }
        }
        let _ = date_changed;
        self.reminders_tick();
        // Auto's change at sunrise or sunset: every screen in the other look,
        // and the open program told (each look has its own glass shade: its
        // slider shows the look now shown's).
        if self.light() != was_light {
            self.dirty(Rect::new(0, 0, W, H));
            self.tell_program_system();
        }
        if self.screen == Screen::Weather {
            // The header's "read at" time; the Now page's sunset bar.
            self.dirty(weather_app::HEAD);
            // On the planes the Now page's picture is checked against its
            // draw list when this frame is drawn (the device's).
            if self.tab == 0 && self.layer_tab().is_none() {
                self.dirty(weather_app::PAGE);
            }
        }
        if date_changed {
            self.dirty(DATE_BOX);
            self.dirty(FORECAST_ROW);
        }
        Action::Redraw
    }

    fn set_focus(&mut self, f: Option<Target>) {
        if f == self.focus {
            return;
        }
        if let Some(old) = self.focus {
            self.dirty(self.rect_of(old));
        }
        if let Some(new) = f {
            self.dirty(self.rect_of(new));
        }
        self.focus = f;
    }

    fn set_pressed(&mut self, p: Option<Target>) {
        if p == self.pressed {
            return;
        }
        // DEL down starts its hold; anything else ends it (R1026)
        let del = matches!(p, Some(Target::Cap(i))
            if self.kb.cap(i).is_some_and(|(c, _)| c == keyboard::Cap::Delete));
        if del {
            self.del_hold = Some(DelHold {
                since: self.now,
                next: self.now.wrapping_add(DEL_HOLD_MS),
                n: 0,
                cleared: false,
            });
            self.del_swallow = false;
        } else if let Some(h) = self.del_hold.take() {
            self.del_swallow = h.n > 0;
        }
        // A letter down starts its hold: its choices come up in a while.
        self.kb_since = match p {
            Some(Target::Cap(i)) if self.kb.hold(i, None).is_some() => Some(self.now),
            _ => None,
        };
        self.kb_button = (p == Some(Target::Keys)).then_some(self.now);
        for t in [self.pressed, p].into_iter().flatten() {
            // (a 10 Day row looks the same pressed: a drag that starts on
            // it draws no frame for nothing)
            if matches!(t, Target::DayRow(_)) {
                continue;
            }
            self.dirty(self.rect_of(t));
            // A key's enlargement above it, and what it covered.
            if let Target::Cap(i) = t
                && let Some(r) = self.kb.pop_rect(i)
            {
                self.dirty(r);
            }
        }
        self.pressed = p;
    }

    /// Shows `what` in the notice for a moment (the caller's word, as a
    /// program that could not be opened).
    pub fn tell(&mut self, what: &'static str) {
        self.show_notice(what);
    }

    /// A card left its slot or came back: the open program, the page behind
    /// Today and the desktop told, so what they show of it goes with it
    /// (R682).
    pub fn cards_moved(&mut self) {
        let s = self.system();
        if let Some(p) = self.behind.as_mut() {
            let _ = p.system(&s);
        }
        self.tell_program_system();
        self.tell_desk_system();
    }

    /// Every call into an app's code from here goes through `guard`
    /// (R694; the device's `rt::guarded`).
    pub fn set_guard(&mut self, guard: rp_app::guard::Guard) {
        self.guard = guard;
    }

    /// An app that faulted, closed: the open one (back to Today, a notice
    /// said) or the page held behind Today (let go; its card keeps the face
    /// it had). Which, for the run's log; `None` when none faulted. Asked
    /// every pass (R694).
    pub fn app_fault(&mut self) -> Option<&'static str> {
        if self.program.borrow().as_ref().is_some_and(|p| p.fault()) {
            // (never kept warm: a fault is a fresh opening next time)
            self.leave_program();
            if self.screen == Screen::Program {
                self.go_today();
            }
            self.show_notice("App stopped: closed");
            return Some("the open app");
        }
        if self.behind.as_ref().is_some_and(|p| p.fault()) {
            self.drop_behind();
            return Some("the page behind Today");
        }
        // (the home itself: Modern, the shell's own, takes its place)
        if self.desk.borrow().as_ref().is_some_and(|d| d.fault()) {
            self.desktop_failed("Classic stopped: Modern is home");
            return Some("the desktop");
        }
        None
    }

    /// The battery as the OS read it (R707): the status bar's gauge
    /// filled, and at [`BATTERY_LOW`] off the dock's power a notice, once
    /// per drain.
    pub fn set_battery(&mut self, b: Battery) {
        if self.battery == Some(b) {
            return;
        }
        let level = |b: Option<Battery>| b.map(|b| (b.level / 10, b.docked));
        if level(self.battery) != level(Some(b)) {
            self.dirty(TITLE_CLOCK);
        }
        let was_empty = self.battery_empty();
        let told = self.battery.map(|b| (b.level, b.docked)) != Some((b.level, b.docked));
        self.battery = Some(b);
        self.system = self.system.on_power(b.docked);
        // The open program's copy of the settings says the charge (R783:
        // Settings' Brightness & power shows it as it changes).
        if told {
            self.tell_program_system();
            // The desktop's too: a battery widget shows it, drawn again at
            // the minute if there is one (R1146).
            self.tell_desk_system();
            // and the map's dock (R843)
            self.radio_map_changed();
        }
        // Empty off the dock (R707: never to the end unwarned): the face at
        // once, its words lit low for a while, then dark; a touch lights them
        // again, and one in their light wakes the OS (a gauge still learning
        // its battery may be early) until the idle brings it back.
        // (put off by the power button it stays dark, all else as here)
        if self.battery_empty() && !was_empty {
            if !self.is_off() {
                self.leave_standby();
                self.enter_standby();
            }
            self.empty_began();
        } else if was_empty && !self.battery_empty() {
            self.empty_over();
        }
        if b.docked || b.level > BATTERY_LOW + 5 {
            self.battery_warned = 100;
            // (docked since: no longer to be said)
            if self
                .notice
                .is_some_and(|(n, _)| BATTERY_WARNINGS.iter().any(|(_, w)| n == *w))
            {
                self.notice = None;
                self.dirty(self.notice_area());
            }
        } else if let Some(&(at, words)) = BATTERY_WARNINGS
            .iter()
            .find(|(at, _)| b.level <= *at && *at < self.battery_warned)
        {
            self.battery_warned = at;
            // (empty in one step: its own words are up)
            if !self.battery_empty() {
                self.show_notice(words);
            }
        }
    }

    /// The battery too hot or not (R741: the OS's judgment of its
    /// thermistor, Dell's 63 C on two readings): the first time, said and
    /// the device rested (the standby face, the light down; Dell's driver
    /// forced a suspend, which RetroPane doesn't have yet), so the heat it
    /// makes stops; a touch still wakes it, and it isn't said again until
    /// the battery has cooled.
    pub fn set_battery_hot(&mut self, hot: bool) {
        if hot == self.battery_hot {
            return;
        }
        self.battery_hot = hot;
        if hot {
            if !self.is_off() {
                self.leave_standby();
                self.enter_standby();
            }
            self.show_notice("Battery hot: resting");
        }
    }

    /// The battery as last read.
    #[must_use]
    pub const fn battery(&self) -> Option<Battery> {
        self.battery
    }

    pub(crate) fn show_notice(&mut self, what: &'static str) {
        self.notice_not_yet = false;
        self.notice = Some((what, self.now.wrapping_add(NOTICE_MS)));
        self.dirty(self.notice_area());
    }

    fn set_menu(&mut self, open: bool) {
        if open == self.menu_open {
            return;
        }
        // The menu's area, before and after (the Today screen shows again).
        self.dirty(self.menu_rect());
        self.dirty(START);
        self.menu_open = open;
        if matches!(self.focus, Some(Target::Menu(_))) || open {
            let f = if open {
                Some(Target::Menu(0))
            } else {
                Some(Target::Start)
            };
            // Keep the D-pad where the user is only if they were using it.
            let f = if self.focus.is_some() { f } else { None };
            self.set_focus(f);
        }
    }

    /// R779 M3b (docs/design/multitasking.md): the program the press held
    /// now would open on its release, so its file can be read while the
    /// stylus is still down. The same choices as [`Self::activate`]'s
    /// arms that open a program; the test
    /// `a_press_predicts_exactly_the_program_its_release_opens` holds the
    /// two together for every target.
    #[must_use]
    pub fn press_opens(&self) -> Option<u8> {
        if !self.programs || self.chart.is_some() {
            return None;
        }
        let pages = rp_app::system::PAGES;
        // the Classic desktop's icons: its own answer (its touches are its)
        if self.desk_home()
            && let Ok(d) = self.desk.try_borrow()
            && let Some(rp_app::system::Place::App(n)) =
                d.as_ref().and_then(rp_app::desktop::Home::press_opens)
        {
            return (usize::from(n) < rp_app::system::APPS.len()).then_some(n);
        }
        match self.pressed? {
            Target::Quick(0) => Some(3),
            Target::Quick(3 | 4) => Some(pages),
            Target::SoftLeft if self.screen == Screen::Today && !self.desk_home() => Some(0),
            Target::Agenda if self.today_card() == rp_app::system::TodayCard::Wireless => {
                Some(cards::WIRELESS_PROGRAM)
            }
            Target::Agenda => Some(0),
            Target::TasksLine => Some(2),
            Target::Menu(i) => match self.menu_label(i) {
                "Programs" => Some(pages),
                label if label == BACK_TO_LOADER || DEV_MENU.contains(&label) => None,
                label => rp_app::system::app(label.as_bytes()),
            },
            _ => None,
        }
    }

    #[cfg_attr(target_os = "none", optimize(size))]
    fn activate(&mut self, t: Target) -> Action {
        // The chart's softkeys: Close, and the other span.
        if let Some(c) = self.chart {
            match t {
                Target::SoftLeft => {
                    self.close_chart();
                    return Action::Redraw;
                }
                Target::SoftRight => {
                    self.set_chart_span(1 - c.span);
                    return Action::Redraw;
                }
                _ => {}
            }
        }
        match t {
            Target::Orb => return self.orb_open(None),
            Target::Keys => {
                self.kb_away = !self.kb_away;
                if self.field_screen() {
                    self.keys_let_go();
                    self.dirty(Rect::new(0, 0, W, H));
                    return Action::Redraw;
                }
                self.program_keyboard();
                // R868: every tap on the bar's keyboard button in the run
                // log, with what the shell did, so the X51v says which
                // road the does nothing took
                self.log_keys_button();
            }
            Target::Bar => {
                self.set_shade(true);
                return Action::Redraw;
            }
            Target::Volume => {
                self.set_focus(None);
                self.set_volume_open(true);
                // opened by the D-pad: its ring on the slider at once
                self.volume.keyed = true;
                return Action::Redraw;
            }
            Target::Radios => {
                self.radio_map_by_key();
                return Action::Redraw;
            }
            Target::Start => {
                if !self.desk_start_pressed() {
                    self.set_menu(!self.menu_open);
                }
            }
            // The first quick button starts a note (the Notes program).
            Target::Quick(0) if self.programs => {
                self.intent = rp_app::INTENT_NEW;
                return Action::OpenProgram(3);
            }
            // Media and Games: the ring's Music and Games pages.
            Target::Quick(3) if self.programs => {
                return self.open_place(rp_app::system::Place::Page(2));
            }
            Target::Quick(4) if self.programs => {
                return self.open_place(rp_app::system::Place::Page(0));
            }
            Target::Quick(i) => {
                self.show_notice(not_yet(QUICK[usize::from(i).min(QUICK.len() - 1)]))
            }
            Target::SoftLeft if self.desk_home() => {
                return self.desk_softkey(false).unwrap_or(Action::Nothing);
            }
            Target::SoftRight if self.desk_home() => {
                return self.desk_softkey(true).unwrap_or(Action::Redraw);
            }
            Target::SoftLeft => match self.screen {
                // Today's left softkey opens Calendar (the Calendar program).
                Screen::Today if self.programs => return Action::OpenProgram(0),
                Screen::Today => self.show_notice(not_yet("Calendar")),
                Screen::Program => {
                    return self.program_event(rp_app::Event::Key(rp_app::Key::SoftLeft));
                }
                // Back (Cancel on the keyboard), I7: the left softkey and
                // the header's control do the same.
                _ => self.go_back(),
            },
            Target::SoftRight => match self.screen {
                Screen::Today => self.show_notice(not_yet(self.softkeys().1)),
                // Refresh (R867: the menu is the band's dots alone)
                Screen::Weather => self.refresh(),
                Screen::KeyEntry | Screen::AddPlace => self.field_done(),
                Screen::WeatherPlaces => {
                    self.removing = !self.removing;
                    self.dirty(Rect::new(0, 0, W, H));
                }
                Screen::WeatherSettings
                | Screen::WeatherFrom
                | Screen::Alert
                | Screen::WeatherAbout => {}
                Screen::Station => self.refresh(),
                Screen::Program => {
                    return self.program_event(rp_app::Event::Key(rp_app::Key::SoftRight));
                }
            },
            Target::Hero => {
                self.open_weather();
                // minimized: back where it was left
                if let Some((screen, tab, day)) = self.weather_kept.take() {
                    self.tab = tab;
                    self.days.open = day;
                    if screen != Screen::Weather {
                        self.open(screen);
                    }
                }
            }
            // (Today's tiles are the days after today)
            Target::Day(i) => {
                self.open_weather_days();
                self.open_day(i + 1);
            }
            Target::DayRow(i) => self.open_day(i),
            Target::Chip(i) => self.turn_day(self.chip_day(i)),
            // The calendar panel opens Calendar and its tasks line Tasks
            // (ui.md: each one tap from Today).
            // Today's slot: each card opens its app (R665).
            Target::Agenda
                if self.programs && self.today_card() == rp_app::system::TodayCard::Wireless =>
            {
                return Action::OpenProgram(cards::WIRELESS_PROGRAM);
            }
            Target::Agenda if self.today_card() == rp_app::system::TodayCard::Wireless => {
                self.show_notice(not_yet("Wireless"));
            }
            Target::Cards => self.next_card(),
            Target::Agenda if self.programs => return Action::OpenProgram(0),
            Target::Agenda => self.show_notice(not_yet("Calendar")),
            Target::TasksLine if self.programs => return Action::OpenProgram(2),
            Target::TasksLine => self.show_notice(not_yet("Tasks")),
            Target::More => {
                self.weather_menu = !self.weather_menu;
                self.place_menu = false;
                if self.weather_menu && self.focus.is_some() {
                    self.focus = Some(Target::MoreItem(0));
                }
                self.dirty(Rect::new(0, 0, W, H));
            }
            Target::MoreItem(k) => {
                self.weather_menu = false;
                self.dirty(Rect::new(0, 0, W, H));
                if self.focus.is_some() {
                    self.focus = Some(Target::More);
                }
                let (acts, n) = self.weather_actions();
                match acts.get(usize::from(k)).filter(|_| k < n).map(|a| a.0) {
                    Some(WeatherAct::Refresh) => self.refresh(),
                    Some(WeatherAct::Places) => self.open(Screen::WeatherPlaces),
                    Some(WeatherAct::Station) => self.open(Screen::Station),
                    None if k == n => self.open(Screen::WeatherSettings),
                    None => self.open(Screen::WeatherAbout),
                }
            }
            Target::Ok => self.go_back(),
            Target::Minimize => return self.minimize_app(),
            Target::CloseApp => return self.close_app(),
            Target::StationKey => self.open(Screen::Station),
            Target::PlaceMenu => {
                self.place_menu = !self.place_menu;
                self.dirty(Rect::new(0, 0, W, H));
            }
            Target::PlaceItem(i) => {
                self.place_menu = false;
                if i != self.wset.current {
                    self.wset.current = i;
                    self.settings_changed(true);
                }
                self.dirty(Rect::new(0, 0, W, H));
            }
            Target::Alert => self.open(Screen::Alert),
            Target::Reading(i) => self.open_chart(self.reading_of(i)),
            Target::Span(i) => self.set_chart_span(i),
            Target::Tab(i) => self.set_tab(i),
            Target::Back => self.go_back(),
            Target::Row(i) => self.row_tapped(i),
            Target::Look(i) => self.look_tapped(i),
            Target::LookSheet(i) => self.look_chosen(i),
            Target::TimePick(i) => self.time_pick_tapped(i),
            Target::Cap(i) => self.cap_tapped(i),
            Target::Play => {
                // (its first step at once: `radar_step`)
                self.radar_play = !self.radar_play;
                self.dirty(weather_app::PAGE);
            }
            Target::Timeline => {
                // A pick by the D-pad's Enter keeps the frame; a tap's x is
                // taken in `PenUp`.
                self.radar_play = false;
                self.dirty(weather_app::PAGE);
            }
            Target::Menu(i) => {
                let label = self.menu_label(i);
                if label == BACK_TO_LOADER {
                    return Action::BackToLoader;
                }
                if let Some(k) = DEV_MENU.iter().position(|&d| d == label)
                    && let Some(&t) = DEV_TOOLS.get(k)
                {
                    self.set_menu(false);
                    return self.open_place(rp_app::system::Place::Tool(t));
                }
                let sheet = self.menu_rect();
                self.set_menu(false);
                if self.programs
                    && let Some(n) = rp_app::system::app(label.as_bytes())
                {
                    // (It opens out of the menu's sheet.)
                    self.open_from = Some(sheet);
                    return Action::OpenProgram(n);
                }
                if label == "Programs" && self.programs {
                    // Every program: the ring's Applications page.
                    self.open_from = Some(sheet);
                    return self.open_place(rp_app::system::Place::Page(1));
                }
                if label == "Today" {
                    self.go_today();
                } else {
                    self.show_notice(not_yet(label));
                }
            }
        }
        Action::Redraw
    }

    /// Back to the Today screen (from anywhere).
    fn go_today(&mut self) {
        self.came_from = None;
        // Left mid-way, an opening or a closing ends here.
        self.end_opening();
        if self.screen == Screen::Program {
            // The app closes as it opened, backwards (the pick "4",
            // 2026-12-05): Today is captured (from its kept picture where
            // there is one: one frame), then rises from 94% and brightens
            // under the app's last picture going forward to 106% and
            // fading out.
            if self.depth && self.layers && self.shown.is_some() && self.motion_allowed() {
                self.prog_open = Some((self.now, Rect::default(), rp_draw::depth::MS + 34));
                self.prog_step = Some(OpenStep::Capture(0));
                self.prog_fresh = true;
                self.prog_back = true;
            }
            self.left_app = true;
            // kept warm (M5), or let go with its pictures
            self.leave_program();
            self.prog_held = None;
            self.lent.shapes.forget();
            self.prog_map_closed();
        }
        // A swoop's page that never opened (its program refused) leaves
        // no in-place opening behind for the next one.
        self.open_in_place = false;
        if self.screen != Screen::Today {
            // A key half typed is forgotten on the way.
            self.typed = [0; rp_weather::settings::KEY_MAX];
            self.typed_n = 0;
            self.screen = Screen::Today;
            self.place_menu = false;
            self.weather_menu = false;
            self.chart = None;
            self.anim = None;
            self.reveal_last = None;
            self.pressed = None;
            if self.focus.is_some() {
                self.focus = Some(Target::Hero);
            }
            self.dirty(Rect::new(0, 0, W, H));
        }
    }

    /// [`Target::Keys`]'s picture: a keyboard (its outline, two rows of
    /// keys and the space bar) over a chevron saying where a tap sends it:
    /// down while it is up, up while it is away.
    fn keys_glyph(&self, f: &mut Frame) {
        let (x, y) = (KEYS.x + (KEYS.w - 30) / 2, KEYS.y + 7);
        let m = if self.kb_away {
            marks::KEYS_AWAY
        } else {
            marks::KEYS_UP
        };
        marks::mark(f, x, y, TEXT, m);
    }

    /// The softkey bar with labels `(l, r)`.
    fn softkey_bar(&self, f: &mut Frame, (l, r): (&str, &str)) {
        let ui = self.fonts.ui;
        let mix = self.bar_mix();
        let old = mix.is_some_and(bar_mix::Mix::old);
        let own = self.screen != Screen::Today;
        let app = own || old;
        let solid = self.solid_bars() || old && self.light();
        let (left, right) =
            self.bar_back(mix, own, APP_SOFT_LIGHT, (APP_SOFT_LEFT, APP_SOFT_RIGHT));
        if !self.desk_bars_drawn.get() {
            f.push(Cmd::HGradient {
                r: SOFTKEYS,
                left,
                right,
            });
        }
        let orb = self.orb_shown();
        // A notice in the middle slot takes the divider's place (the
        // previews' "Key kept" had the line through its words).
        let slot_notice = self.notice().is_some() && self.notice_style == NoticeStyle::Slot;
        let keys = self.keys_shown();
        let divider = f.len();
        if app && !r.is_empty() && !orb && !slot_notice && !keys {
            f.push(Cmd::Tint {
                r: Rect::new(W / 2, SOFTKEYS.y + 6, 1, SOFTKEYS.h - 12),
                color: if solid {
                    APP_SOFT_DIVIDER_LIGHT
                } else {
                    APP_SOFT_DIVIDER
                },
            });
        }
        let divided = f.len();
        self.press_under(f, Target::SoftLeft);
        self.press_under(f, Target::SoftRight);
        let at_left = f.len();
        self.centred(f, SOFT_LEFT, H - 14, ui, TEXT, l.as_bytes());
        let at_right = f.len();
        // (a word that deletes in red, R692: the picture's own two)
        let ink = match (rp_app::kit::deletes(r), solid) {
            (false, _) => TEXT,
            (true, true) => rp_app::kit::keep(0xFFA0_1814),
            (true, false) => rp_app::kit::keep(0xFFFF_968C),
        };
        self.centred(f, SOFT_RIGHT, H - 14, ui, ink, r.as_bytes());
        if let Some(m) = mix {
            // (the left word stays where both bars have the same)
            let same = self.kept_words(m.app).1.0 == self.softkeys().0;
            let run = |a: usize, b: usize| (a as u16, b as u16);
            let [title, ..] = self.bar_runs.get();
            self.bar_runs.set([
                title,
                run(divider, divided),
                run(at_left, if same { at_left } else { at_right }),
                run(at_right, f.len()),
            ]);
        }
        self.decorate(f, Target::SoftLeft);
        self.decorate(f, Target::SoftRight);
        if keys && !slot_notice {
            self.press_under(f, Target::Keys);
            self.keys_glyph(f);
            self.decorate(f, Target::Keys);
        }
        if orb {
            self.press_under(f, Target::Orb);
            f.push(Cmd::Image {
                x: ORB.x + (ORB.w - orb_art::ORB.w) / 2,
                y: ORB.y + (ORB.h - orb_art::ORB.h) / 2,
                img: &orb_art::ORB,
            });
            self.decorate(f, Target::Orb);
        }
    }

    /// A bar's background, left and right: an app's in the light look
    /// (`solid`) or as the look turns it (`app`), the one glass over the
    /// wallpaper, or on its way from the one to the other. `own`: the screen
    /// up is an app's.
    fn bar_back(
        &self,
        mix: Option<bar_mix::Mix>,
        own: bool,
        solid: (Argb, Argb),
        app: (Argb, Argb),
    ) -> (Argb, Argb) {
        if self.solid_bars() {
            return solid;
        }
        if own {
            return app;
        }
        // over the wallpaper: the one glass, at the settings
        let c = self.bar_glass();
        let Some(m) = mix else {
            return (c, c);
        };
        let (l, r) = if self.light() { solid } else { app };
        let (l, r) = (m.back(l, c), m.back(r, c));
        // (the light look has turned them already)
        if self.light() {
            (rp_app::kit::keep(l), rp_app::kit::keep(r))
        } else {
            // (a mix never bears `keep`'s mark by chance: the dial would
            // pass it by for that step)
            let plain = |c: Argb| c + (u32::from(rp_app::kit::kept(c)) << 24);
            (plain(l), plain(r))
        }
    }

    /// The softkeys' names on the screen up.
    fn softkeys(&self) -> (&'static str, &'static str) {
        if self.lock.is_some() {
            return ("", "");
        }
        if let Some(k) = self.chart_softkeys() {
            return k;
        }
        if let Some(k) = self.desk_softkeys() {
            return k;
        }
        match self.screen {
            // The carousel's own (D-pad and stylus everywhere): Open into
            // the card in the glow as Enter does, Edit lifts it out of the
            // ring to be put in another place (R1146, as the mock-up the
            // pick was shows them; Home and Today's own card swoop back).
            Screen::Today if self.turning().is_some_and(|c| c > 0) => {
                // (the card's own already: the ones beside it)
                let card = self.turning().unwrap_or(0);
                let name = |by| match self.system.ring.beside(card, by) {
                    0 => "Today",
                    c => rp_app::system::RING_PAGES[usize::from(c) - 1],
                };
                (name(-1), name(1))
            }
            Screen::Today if self.turning().is_some() => ("Calendar", "Edit"),
            Screen::Today if self.carousel_held => ("Done", "Cancel"),
            Screen::Today if self.carousel_staged => ("Open", "Edit"),
            Screen::Today if self.switch.is_some() => ("Back", "Close"),
            Screen::Today => ("Calendar", "Edit"),
            // R867 (Back left in every full-screen app, 2026-12-18):
            // Back, and Refresh; the menu is the band's three dots alone
            Screen::Weather => ("Back", "Refresh"),
            Screen::WeatherSettings | Screen::WeatherFrom => ("Back", ""),
            Screen::WeatherPlaces if self.removing => ("Back", "Done"),
            Screen::WeatherPlaces => ("Back", "Edit"),
            Screen::AddPlace => ("Back", "Save"),
            Screen::KeyEntry => ("Back", "Done"),
            Screen::Station => ("Back", "Refresh"),
            Screen::Alert | Screen::WeatherAbout => ("Back", ""),
            Screen::Program => self
                .program
                .borrow()
                .as_ref()
                .map_or(("Back", ""), |p| p.softkeys()),
        }
    }

    /// Whether a stroke from `(x, y)` is the Weather page's.
    fn on_page(&self, x: u16, y: u16) -> bool {
        self.screen == Screen::Weather
            && !self.menu_open
            && self.chart.is_none()
            && weather_app::PAGE.contains_point(x, y)
    }

    /// Whether a press that landed on `t` is still on it with the pen at
    /// `(x, y)`: inside it, or outside by no more than a still press
    /// wanders ([`SLOP`], measured from the taps: median 4 px, 98 in 100
    /// within 22). R1180: the press on the radar's key landed inside and
    /// lifted one pixel above it, and nothing happened. Farther off it has
    /// slid away and is no tap.
    fn on_pressed(&self, t: Target, x: u16, y: u16) -> bool {
        let r = self.rect_of(t);
        let off = |v: u16, at: u16, len: u16| {
            let (v, at) = (i32::from(v), i32::from(at));
            (at - v).max(v - at - i32::from(len) + 1)
        };
        off(x, r.x, r.w) <= SLOP && off(y, r.y, r.h) <= SLOP
    }

    /// The pen moved: a press slid off its target loses its press state;
    /// on the Weather page, past the slop a stroke becomes a scroll (up or
    /// down) or a swipe (across), and stops being a tap.
    fn pen_move(&mut self, x: u16, y: u16) {
        if let Some(p) = self.pressed
            && !self.on_pressed(p, x, y)
        {
            self.set_pressed(None);
        }
        match self.gesture {
            Gesture::None => {}
            // The alert's words: up and down only.
            Gesture::Pending { x0, y0 } if self.screen == Screen::Alert => {
                let (dx, dy) = (i32::from(x) - i32::from(x0), i32::from(y) - i32::from(y0));
                if dy.abs() >= SLOP && dy.abs() >= dx.abs() {
                    self.gesture = Gesture::Scroll;
                    self.set_pressed(None);
                    self.scroll_to_pen(y);
                } else if dx.abs() >= SLOP {
                    self.gesture = Gesture::None;
                    self.alert_scroll.release(self.now);
                }
            }
            Gesture::Pending { x0, y0 } => {
                let (dx, dy) = (i32::from(x) - i32::from(x0), i32::from(y) - i32::from(y0));
                let flick =
                    dx.abs() >= SLOP && self.now.wrapping_sub(self.graph_press_at) < FLICK_MS;
                if self.graph_press && flick {
                    // A quick stroke across the graph turns the page as
                    // anywhere else: the hour the touch picked put back.
                    self.graph_press = false;
                    self.pick_hour(self.graph_before);
                    self.pen_move(x, y);
                } else if self.graph_press && !(dy.abs() >= SLOP && dy.abs() >= dx.abs()) {
                    // Along Hourly's graph: the hour follows the pen from
                    // the first move; past the slop it's a scrub (up or
                    // down still scrolls the page).
                    if dx.abs() >= SLOP {
                        self.gesture = Gesture::HourScrub;
                    }
                    self.hour_to_pen(x);
                } else if dy.abs() >= SLOP && dy.abs() >= dx.abs() && self.tab == weather_app::RADAR
                {
                    // The map doesn't scroll: a stroke there is nothing.
                    self.gesture = Gesture::None;
                    self.scroll.release(self.now);
                } else if dy.abs() >= SLOP && dy.abs() >= dx.abs() {
                    self.gesture = Gesture::Scroll;
                    self.set_pressed(None);
                    self.scroll_to_pen(y);
                } else if dx.abs() >= SLOP {
                    self.gesture = Gesture::Swipe { x0, dx: 0 };
                    self.set_pressed(None);
                    self.pen_move(x, y);
                }
            }
            Gesture::Scroll => self.scroll_to_pen(y),
            Gesture::HourScrub => self.hour_to_pen(x),
            // The chart's own ([`Shell::chart_input`]).
            Gesture::Scrub | Gesture::Sheet { .. } => {}
            Gesture::Swipe { x0, dx } => {
                let d = (i32::from(x) - i32::from(x0)).clamp(-i32::from(W), i32::from(W)) as i16;
                if d != dx {
                    self.gesture = Gesture::Swipe { x0, dx: d };
                    self.dirty(weather_app::TABS);
                }
            }
        }
    }

    /// The picked hour to the one under the pen at `x` on Hourly's graph
    /// (kept on the graph however far the pen goes).
    /// The pen held on Hourly's graph (a press or a scrub under way): the
    /// page's picture follows with the marks alone, the card when it lifts
    /// (R698).
    pub fn hour_held(&self) -> bool {
        matches!(self.gesture, Gesture::HourScrub)
            || (self.graph_press && matches!(self.gesture, Gesture::Pending { .. }))
    }

    fn hour_to_pen(&mut self, x: u16) {
        let g = weather_app::HOURLY_GRAPH;
        let x = x.clamp(g.x, g.x + g.w - 1);
        if let Some(h) = weather_app::graph_hour(x) {
            self.pick_hour(h);
        }
    }

    /// Hour `h` into Hourly's card, the page redrawn only if it changed.
    fn pick_hour(&mut self, h: u8) {
        if self.hour_pick != h {
            self.hour_pick = h;
            self.dirty(weather_app::PAGE);
        }
    }

    /// The list follows the pen to `y`.
    fn scroll_to_pen(&mut self, y: u16) {
        if self.screen == Screen::Alert {
            let before = self.alert_scroll.offset();
            self.alert_scroll.drag(y, self.now);
            if self.alert_scroll.offset() != before {
                self.dirty(ALERT_BOX);
            }
            return;
        }
        let before = self.scroll.offset();
        self.scroll.drag(y, self.now);
        if self.scroll.offset() != before {
            self.page_moved();
        }
    }

    /// The pen lifted at `(x, y)` from a stroke on the page: `Some` if it
    /// was a scroll or a swipe (not a tap).
    fn pen_lift(&mut self, x: u16, y: u16) -> Option<Action> {
        if let Gesture::Pending { .. } = self.gesture {
            // No moves reported between down and up (a quick stroke): the
            // lift point is the move.
            self.pen_move(x, y);
        }
        let g = core::mem::replace(&mut self.gesture, Gesture::None);
        if self.screen == Screen::Alert {
            return match g {
                Gesture::Scroll => {
                    self.alert_scroll.release(self.now);
                    Some(Action::Redraw)
                }
                Gesture::Pending { .. } => {
                    self.alert_scroll.release(self.now);
                    None
                }
                _ => None,
            };
        }
        match g {
            Gesture::Scroll => {
                // T4: let go pulled past the top's rebound: refresh.
                if self.scroll.offset() <= -PULL_REFRESH {
                    self.refresh();
                }
                self.scroll.release(self.now);
                Some(Action::Redraw)
            }
            Gesture::Swipe { dx, .. } => {
                self.dirty(weather_app::TABS);
                if i32::from(dx).abs() >= SWIPE_TURN
                    && let Some(k) = self.day_open()
                {
                    self.turn_day(if dx < 0 { k + 1 } else { k.saturating_sub(1) });
                } else if i32::from(dx).abs() >= SWIPE_TURN {
                    let t = if dx < 0 {
                        self.tab + 1
                    } else {
                        self.tab.saturating_sub(1)
                    };
                    self.set_tab(t);
                }
                Some(Action::Redraw)
            }
            // A press that didn't start on the page (another screen, the
            // menu over it) is never a tap on the page: Hourly scrolled, then
            // Home, the Start menu's last entry fell on a grid cell and
            // picked an hour instead of going back to the loader
            // (emu-today, 2026-10-31).
            Gesture::None | Gesture::Scrub | Gesture::Sheet { .. } => None,
            // Picked as it moved: the lift is not a tap.
            Gesture::HourScrub => {
                self.scroll.release(self.now);
                Some(Action::Redraw)
            }
            Gesture::Pending { .. } => {
                // Still a tap: the scroll lets go where it is.
                self.scroll.release(self.now);
                // On Hourly's graph: that hour into the card.
                if let Some(h) = self.hour_at(x, y) {
                    self.hour_pick = h;
                    self.dirty(weather_app::PAGE);
                    return Some(Action::Redraw);
                }
                None
            }
        }
    }

    /// How far a swipe in progress has gone (px, negative: left), for the
    /// tabs' underline.
    pub(crate) fn swipe_dx(&self) -> i16 {
        match self.gesture {
            // (a day open: the days turn, not the tabs)
            Gesture::Swipe { dx, .. } if self.days.open.is_none() => dx,
            _ => 0,
        }
    }

    /// Starts the align screen (over everything until it finishes or Home).
    pub fn start_align(&mut self) {
        self.menu_open = false;
        self.pressed = None;
        self.focus = None;
        self.align = Some(align::Align::new());
        self.dirty(Rect::new(0, 0, W, H));
    }

    /// The readings the last [`Action::Calibrated`] came from, once: what
    /// the alignment before it missed each cross by (R1151).
    pub fn aligned(&mut self) -> Option<[rp_touch_cal::Point; 5]> {
        self.aligned.take()
    }

    /// Whether the align screen is up.
    #[must_use]
    pub fn aligning(&self) -> bool {
        self.align.is_some()
    }

    /// Whether the shell wants raw touch readings ([`Input::Raw`]) rather
    /// than screen points: while the align screen is up.
    #[must_use]
    pub fn wants_raw(&self) -> bool {
        self.aligning()
    }

    fn align_input(&mut self, e: Input) -> Action {
        let Some(a) = self.align.as_mut() else {
            return Action::Nothing;
        };
        let step = match e {
            Input::Raw { rx, ry } => a.reading(rx, ry),
            Input::RawUp => a.lift(),
            Input::Key(Key::Home) => {
                // Leaves with the calibration it had.
                self.align = None;
                self.dirty(Rect::new(0, 0, W, H));
                return Action::Redraw;
            }
            _ => align::Step::Same,
        };
        match step {
            align::Step::Same => Action::Nothing,
            align::Step::Changed => {
                self.dirty(Rect::new(0, 0, W, H));
                Action::Redraw
            }
            align::Step::Done(cal) => {
                self.aligned = self.align.take().map(|a| *a.points());
                self.dirty(Rect::new(0, 0, W, H));
                Action::Calibrated(cal)
            }
        }
    }

    /// Opens the app program `p` ([`Screen::Program`]), its number not
    /// known (never kept warm: [`Self::open_program_n`] is).
    pub fn open_program(&mut self, p: &'static mut dyn rp_app::Program) {
        let g = rp_app::guard::Guarded::new(p, self.guard);
        self.open_guarded(None, g);
    }

    /// Opens `g` as program `n` (if known): the one open before kept warm
    /// or let go.
    fn open_guarded(&mut self, n: Option<u8>, g: rp_app::guard::Guarded) {
        // Out of Today its window opens as Weather's does (the user on
        // the X51v, 2026-11-15): it grows from what was touched (the
        // Start menu's sheet, the tile under the stylus, the screen's
        // middle for a button) to the whole window. Weather's page is a
        // picture on the video plane, which an app's live screen is not;
        // an app's window is the renderer's floor and a clip, and only
        // the window is drawn each step: Today stays on the screen round
        // it, not drawn again. From one app to another (its button,
        // pressed in another app: 2026-11-15; it grew from a square in
        // the middle of the old app): the new app comes over the old one
        // from the right edge, the old one left on the screen until it is
        // covered, as a page is turned.
        let from_app = self.screen == Screen::Program || self.left_app;
        self.left_app = false;
        let from = if let Some(menu) = self.open_from.take() {
            menu
        } else if from_app {
            Rect::new(W - 8, TITLE.h, 8, H - TITLE.h)
        } else {
            // The window's own shape round the touch (the app grows out
            // of it unsquashed); a menu's sheet and a switch's strip are
            // the shapes they are.
            let (x, y) = self.tap.unwrap_or((W / 2, H / 2));
            window_shaped(Rect::new(
                x.saturating_sub(48).min(W - 96),
                y.saturating_sub(48),
                96,
                96,
            ))
        };
        // On the renderer's layers (R395), with the lists kept that tell
        // whether anything changed under it; else at once.
        let in_place = core::mem::take(&mut self.open_in_place);
        let opening = (self.screen == Screen::Today || from_app)
            && self.layers
            && self.shown.is_some()
            && self.motion_allowed()
            && !in_place;
        self.set_menu(false);
        // The one open before kept warm or let go (M5); this one's
        // pictures asked under its own owner, given back when it's let go.
        self.leave_program();
        self.open_n = n.map(|n| (n, self.today_days()));
        self.came_from = self.came_from.filter(|&(to, _)| Some(to) == n);
        self.prog_owed = None;
        if let Some(n) = n {
            self.recent.used(n);
        }
        self.prog_owner = n
            .filter(|&n| usize::from(n) < warm::WARM)
            .map_or(PROGRAM_PICS, warm::warm_owner);
        self.lent.shapes.forget();
        self.prog_map_closed();
        *self.program.borrow_mut() = Some(g);
        self.prog_held = None;
        self.screen = Screen::Program;
        self.prog_field = None;
        self.program_keyboard();
        self.pressed = None;
        self.focus = None;
        self.prog_open = None;
        self.prog_step = None;
        self.prog_back = false;
        let returning = core::mem::take(&mut self.returning);
        if opening {
            // Gone back to (the Music app's Back to its page, R763): the
            // app left goes forward and fades over this one rising, as an
            // app closes to Today (the pick "4"); this program's picture
            // is captured whole first, as Today's is.
            self.prog_back = returning && self.depth;
            // Captured into layer B over four frames, then the window grows
            // over the screen as it was (layer A) to the whole window, then
            // B lands ([`OpenStep`]). (Over another app in half the time:
            // a switch, not an entrance.)
            // In depth: the motion's own length, and a frame more for its
            // last alpha to be on the glass before it lands (the motion's
            // clock is the renderer's, started at its first flip).
            let ms = if self.depth {
                rp_draw::depth::MS + 34
            } else if from_app {
                SWITCH_MS
            } else {
                ENTRANCE_MS
            };
            self.prog_open = Some((self.now, from, ms));
            self.prog_step = Some(OpenStep::Capture(0));
            self.prog_fresh = true;
        }
        // R928 (2026-12-21): a program steps by the clock only once a reply
        // of its own asks for the next step, and one reopened warm with its
        // motion under way (Music's record turning, its pictures all kept)
        // had nothing to answer, so no step came and it stood still.
        // Whatever moves by the clock gets its first step now, as an
        // event's reply would give it (one tick to any program: a still one
        // answers Nothing).
        self.prog_anim = Some(self.now.wrapping_add(self.program_step()));
        self.tell_radios();
        self.dirty(Rect::new(0, 0, W, H));
    }

    /// The radios as the OS sees them, told to the program just opened (kit
    /// os-0018, 2026-12-11: Today's card showed Wi-Fi and Bluetooth on,
    /// Wireless opened showing both off, so no connection card and no
    /// DETAILS: an app heard the radios only when they changed). Each radio
    /// on or off, and the network Wi-Fi has joined.
    fn tell_radios(&mut self) {
        use rp_app::radio::{BtNow, Note, WifiNow};
        let now = self.radios;
        self.radio_note(Note::Radios {
            wifi: !matches!(now.wifi, WifiNow::Off),
            bt: !matches!(now.bt, BtNow::Off),
        });
        if let WifiNow::Joined { name, len, addr } = now.wifi {
            self.radio_note(Note::WifiJoined { name, len, addr });
        }
        // and each paired device as last told, connected or not (only
        // while Bluetooth is on: off, none is)
        if !matches!(now.bt, BtNow::Off) {
            for d in self.devices.into_iter().flatten() {
                self.radio_note(d);
            }
            if let Some(percent) = self.bt_signal {
                self.radio_note(Note::BtSignal { percent });
            }
        }
    }

    /// What a page's face shows of the radios, as one number: each radio
    /// on or off, and each device connected (its kind and name). The
    /// carousel takes its faces again when it changes (kit os-0019: the
    /// Games card's face was taken before the headset connected and
    /// kept).
    #[must_use]
    pub fn air_key(&self) -> u32 {
        use rp_app::radio::{BtNow, Note, WifiNow};
        let mut h = 0x811C_9DC5u32;
        let mut eat = |b: u8| h = (h ^ u32::from(b)).wrapping_mul(0x0100_0193);
        eat(u8::from(!matches!(self.radios.wifi, WifiNow::Off)));
        eat(u8::from(!matches!(self.radios.bt, BtNow::Off)));
        for d in self.devices.iter().flatten() {
            if let Note::Found {
                name,
                len,
                kind,
                connected: true,
                ..
            } = *d
            {
                eat(kind as u8 + 1);
                for &b in &name[..usize::from(len).min(name.len())] {
                    eat(b);
                }
            }
        }
        h
    }

    /// A paired device's note kept for [`Self::tell_radios`]; a forgotten
    /// one's dropped (the service tells the ones left again).
    fn keep_device(&mut self, n: rp_app::radio::Note) {
        use rp_app::radio::Note;
        match n {
            Note::Found {
                id, paired: true, ..
            } => {
                let same =
                    |d: &Option<Note>| matches!(*d, Some(Note::Found { id: i, .. }) if i == id);
                if let Some(slot) = self.devices.iter_mut().find(|d| same(d)) {
                    *slot = Some(n);
                } else if let Some(slot) = self.devices.iter_mut().find(|d| d.is_none()) {
                    *slot = Some(n);
                }
            }
            Note::Forgot => self.devices = [None; 8],
            Note::BtSignal { percent } => self.bt_signal = Some(percent),
            _ => {}
        }
        let linked = self.devices.iter().flatten().any(|d| {
            matches!(
                *d,
                Note::Found {
                    connected: true,
                    ..
                }
            )
        });
        if !linked && !matches!(n, Note::BtSignal { .. }) {
            self.bt_signal = None;
        }
    }

    /// While an app opens out of Today: the card its whole window is drawn
    /// into, scaled, so far: out of what was touched, on the carousel's
    /// critically damped spring (fastest at the start, settling without
    /// overshoot, 98% in the opening's time).
    #[must_use]
    pub fn prog_window(&self) -> Option<Rect> {
        let (start, from, ms) = self.prog_open.filter(|_| self.screen == Screen::Program)?;
        // (Where it began until its first step: the clock starts after
        // the capture.)
        let t = if self.prog_fresh {
            0.0
        } else {
            self.now.wrapping_sub(start).min(ms) as f32 / ms as f32
        };
        // x(t) = 1 - (1 + wt) e^-wt, w for 98% at the end (wT = 5.83),
        // over x(1) so the last step is the whole window: no 2% jump when
        // it lands.
        let x = |t: f32| 1.0 - (1.0 + 5.83 * t) * rp_ring::motion::exp_neg(5.83 * t);
        let done = (x(t) / x(1.0)).clamp(0.0, 1.0);
        let left = ((1.0 - done) * 1024.0) as i32;
        let lerp =
            |a: u16, b: u16| (i32::from(b) + (i32::from(a) - i32::from(b)) * left / 1024) as u16;
        Some(Rect::new(
            lerp(from.x, 0),
            lerp(from.y, TITLE.h),
            lerp(from.w, W),
            lerp(from.h, H - TITLE.h),
        ))
    }

    /// The look's setting (Light, Dark, Auto with the sun): the previews
    /// draw each.
    pub fn set_appearance(&mut self, a: rp_weather::settings::Appearance) {
        self.wset.appearance = a;
        self.dirty(Rect::new(0, 0, W, H));
    }

    /// The keyboard follows the program's field (design-language.md
    /// version 2): the pad for numbers, ".com" for e-mail, capitals ready
    /// at the start of a name, an address or a sentence.
    fn program_keyboard(&mut self) {
        let asked = self.kb_field();
        if asked != self.kb_asked {
            // another field (or none): its keyboard comes up
            self.kb_asked = asked;
            self.kb_away = false;
            self.sizes_let_go();
            if self.focus == Some(Target::Keys) {
                self.set_focus(None);
            }
        }
        let field = asked.filter(|_| !self.kb_away);
        if field != self.prog_field {
            self.prog_field = field;
            self.kb = keyboard::Keyboard {
                pad: matches!(field, Some(rp_app::Field::Phone | rp_app::Field::Number)),
                email: field == Some(rp_app::Field::Email),
                shift: matches!(
                    field,
                    Some(rp_app::Field::Name | rp_app::Field::Address | rp_app::Field::Sentence)
                ),
                symbols: false,
                size: self.system.keys,
                ..keyboard::Keyboard::default()
            };
            self.kb_alphabets();
            self.keys_let_go();
            self.keys_words();
            self.dirty(Rect::new(0, 0, W, H));
        }
    }

    /// What the next program opened is for ([`rp_app::Opening::intent`]),
    /// taken once.
    pub fn take_intent(&mut self) -> u8 {
        core::mem::take(&mut self.intent)
    }

    /// The intent the next opening carries, left in place (M5: a warm
    /// program asked first whether it takes it).
    #[must_use]
    pub fn peek_intent(&self) -> u8 {
        self.intent
    }

    /// The organiser's Start menu entries open app programs from now on
    /// ([`Action::OpenProgram`]).
    pub fn use_programs(&mut self, yes: bool) {
        self.programs = yes;
    }

    /// The playing song's level meters as they are now (`None`: none
    /// plays), for the app that draws them.
    pub fn set_levels(&mut self, levels: Option<u32>) {
        self.levels = levels;
    }

    /// The device's offset from UTC (minutes): online calendars' UTC
    /// times are moved by it.
    pub fn set_utc_offset(&mut self, minutes: i32) {
        self.utc_offset = minutes;
    }

    /// The device's offset from UTC (minutes), as last set.
    #[must_use]
    pub const fn utc_offset(&self) -> i32 {
        self.utc_offset
    }

    /// The picture store programs paint into (the renderer's own).
    pub fn give_pics(&mut self, pics: &'static rp_draw::pics::Pics<'static>) {
        self.app_pics = Some(pics);
        // the standby face's glyph's own slot (one of exactly its size, so
        // a store without one loses nothing), taken first: once the pack's
        // pictures are in, a card's picture short of its own slots would
        // take the next size up, this (2026-12-11)
        self.standby_sky.set(
            pics.alloc_exact(standby_sky::SIDE, standby_sky::SIDE)
                .map(|p| (p, 0)),
        );
    }

    /// The Weather app's row-size picture for icon `id` (1-22), lent to
    /// programs (the calendar's days).
    #[must_use]
    pub fn row_icon(&self, id: u8) -> Option<Pic> {
        self.icons
            .row
            .get(usize::from(id.checked_sub(1)?))
            .copied()
            .flatten()
    }

    /// The forecast cards' picture for icon `id` (1-22, 66 px).
    #[must_use]
    pub fn card_icon(&self, id: u8) -> Option<Pic> {
        self.icons
            .card
            .get(usize::from(id.checked_sub(1)?))
            .copied()
            .flatten()
    }

    /// The Weather app's big picture for icon `id` (1-22), else its card
    /// size until the big one is made (as [`Icons::big`]).
    #[must_use]
    pub fn hero_icon(&self, id: u8) -> Option<Pic> {
        let k = usize::from(id.checked_sub(1)?);
        let pic = |a: &[Option<Pic>; 22]| a.get(k).copied().flatten();
        pic(&self.icons.hero).or(pic(&self.icons.card))
    }

    /// The forecast by day, as programs are lent it.
    pub fn set_app_forecast(&mut self, days: &[rp_app::DayWeather]) {
        let n = days.len().min(self.forecast.len());
        self.forecast[..n].copy_from_slice(&days[..n]);
        self.forecast_n = n as u8;
    }

    /// What a program is lent each call.
    fn program_fonts(&self) -> rp_app::Fonts {
        rp_app::Fonts {
            ui: self.fonts.ui,
            label: self.fonts.label,
            big: self.fonts.big,
            num: self.fonts.num,
            title: self.fonts.title,
        }
    }

    fn program_look(&self) -> rp_app::Look {
        let light = self.light();
        // In its own window over the backdrop: the window's glass and, in
        // the light look, the white gel keys (design-language.md version 3).
        let window = self.backdrops;
        rp_app::Look {
            light,
            panel: if window {
                panel::window(self.glass, light)
            } else {
                panel::art(self.glass, light)
            },
            pressed: if window {
                panel::window_pressed(self.glass, light)
            } else {
                panel::pressed(self.glass, light)
            },
            // The graphite keys read as holes in the frosted white: the
            // light look's keys are its glass, a shade down under the pen;
            // the chosen one is the blue glow in both.
            key: match (light, window) {
                (true, false) => panel::art(self.glass, true),
                _ => panel::key(self.glass, light),
            },
            key_down: match (light, window) {
                (true, false) => panel::pressed(self.glass, true),
                _ => panel::key_down(self.glass, light),
            },
            on: panel::on(self.glass, light),
            blank: panel::key(self.glass, light),
        }
    }

    /// Game `n` ([`rp_app::system::GAMES`]) is about to start: when, kept
    /// for the Games card's order (R682), whichever desktop, card or key
    /// asked for it.
    pub fn game_starts(&mut self, n: u8) {
        use rp_app::system::{GAMES, GAMES_PLAYED};
        let at = self.last_of_all();
        let mut b = [0u8; GAMES.len() * 4];
        let Some(store) = self.pim().filter(|s| s.loaded()) else {
            return;
        };
        let _ = rp_app::menu::load_from(store, GAMES_PLAYED, &mut b);
        if let Some(g) = b.as_chunks_mut::<4>().0.get_mut(usize::from(n)) {
            *g = at.to_le_bytes();
            let _ = rp_app::menu::save_to(store, GAMES_PLAYED, &b);
        }
    }

    /// Where a game about to start shows its frame rate (`OLD_GAMES_FPS`):
    /// what the Games page's menu was last told; never told, at the right if
    /// the card's file `says`, kept from then on so the menu says the same.
    pub fn old_game_fps(&mut self, says: bool) -> u8 {
        use rp_app::system::{FPS_RIGHT, OLD_GAMES_FPS};
        let Some(store) = self.pim().filter(|s| s.loaded()) else {
            return u8::from(says) * FPS_RIGHT;
        };
        let mut b = [0];
        if rp_app::menu::load_from(store, OLD_GAMES_FPS, &mut b) {
            return b[0];
        }
        if says {
            let _ = rp_app::menu::save_to(store, OLD_GAMES_FPS, &[FPS_RIGHT]);
        }
        u8::from(says) * FPS_RIGHT
    }

    /// What Half-Life is to be told of its frame rate as it starts, if the
    /// menu's choice (`says` as [`Self::old_game_fps`]'s) is not what it was
    /// told last: told once, so its own menu's box stands after that.
    pub fn port_fps_news(&mut self, says: bool) -> Option<u8> {
        let shown = self.old_game_fps(says);
        let store = self.pim().filter(|s| s.loaded())?;
        let mut b = [0];
        rp_app::menu::load_from(store, PORT_FPS_TOLD, &mut b);
        // (never told and not wanted: its own box is as he left it)
        (shown != b[0]).then_some(shown)
    }

    /// Half-Life was told `shown`.
    pub fn port_fps_told(&mut self, shown: u8) {
        if let Some(store) = self.pim().filter(|s| s.loaded()) {
            let _ = rp_app::menu::save_to(store, PORT_FPS_TOLD, &[shown]);
        }
    }

    /// Windows Mobile game `number` is about to start: when, kept for the
    /// Games card as [`Self::game_starts`] keeps a port's, the last first.
    pub fn old_game_starts(&mut self, number: u32) {
        use rp_app::system::{OLD_GAMES_KEPT, OLD_GAMES_PLAYED};
        let at = self.last_of_all();
        let mut b = [0u8; OLD_GAMES_KEPT * 8];
        let Some(store) = self.pim().filter(|s| s.loaded()) else {
            return;
        };
        let _ = rp_app::menu::load_from(store, OLD_GAMES_PLAYED, &mut b);
        let all = b.as_chunks_mut::<8>().0;
        let of = |e: &[u8; 8]| e[..4] == number.to_le_bytes();
        let k = all.iter().position(of).unwrap_or(OLD_GAMES_KEPT - 1);
        all[..=k].rotate_right(1);
        all[0][..4].copy_from_slice(&number.to_le_bytes());
        all[0][4..].copy_from_slice(&at.to_le_bytes());
        let _ = rp_app::menu::save_to(store, OLD_GAMES_PLAYED, &b);
    }

    /// The minute a game starts now, later than any game's before it: two
    /// begun in one minute, or a clock set back, and the Games page named the
    /// wrong one as the last (the X51v, 2026-12-30).
    fn last_of_all(&mut self) -> u32 {
        use rp_app::system::{GAMES, GAMES_PLAYED, OLD_GAMES_KEPT, OLD_GAMES_PLAYED};
        let now = self.program_now();
        let at = now.day.unsigned_abs() * 1440 + u32::from(now.minute);
        let Some(store) = self.pim().filter(|s| s.loaded()) else {
            return at;
        };
        let mut old = [0u8; OLD_GAMES_KEPT * 8];
        let _ = rp_app::menu::load_from(store, OLD_GAMES_PLAYED, &mut old);
        let mut ports = [0u8; GAMES.len() * 4];
        let _ = rp_app::menu::load_from(store, GAMES_PLAYED, &mut ports);
        let old = old
            .as_chunks::<8>()
            .0
            .iter()
            .map(|e| [e[4], e[5], e[6], e[7]]);
        let all = old.chain(ports.as_chunks::<4>().0.iter().copied());
        all.map(u32::from_le_bytes)
            .fold(at, |at, had| at.max(had.saturating_add(1)))
    }

    fn program_now(&self) -> rp_app::Now {
        rp_app::Now {
            day: self.today(),
            minute: u16::from(self.time.hour) * 60 + u16::from(self.time.minute),
        }
    }

    /// A program's keyboard, when it types (its area is drawn after the
    /// look's pass, [`Self::program_content`]).
    ///
    /// R868 (kit after kit: the keyboard's button does nothing): the keys
    /// drawn only while they are up. The program still asks for its field
    /// once they are put away, and the shell drew them from that ask: put
    /// away, they were drawn again in the same frame, so the button looked
    /// dead.
    ///
    /// A desktop's Start menu open over the program draws its own keys, over
    /// itself (`desk_start_scene`): drawn here too they lay under the
    /// program, hidden, a whole keyboard's work in each frame.
    fn program_scene(&self, f: &mut Frame) {
        if !self.desk_start {
            self.with_keys(|kb, face| kb.draw(f, face));
        }
    }

    /// What of the keyboard lies over the program's area, drawn after it:
    /// the words, the pressed letter, a held key's choices.
    fn program_keys_over(&self, f: &mut Frame) {
        if self.screen == Screen::Program && self.lock.is_none() {
            if !self.desk_start {
                self.with_keys(|kb, face| kb.draw_over(f, face));
            }
            self.sizes_scene(f);
        }
    }

    /// Runs `f` (a call into the app program) with the picture store
    /// naming the program as the user of what it asks for: only what the
    /// program itself asks for is its own (the shell's pictures made while
    /// an app is up stay the shell's).
    fn owning<R>(&self, f: impl FnOnce() -> R) -> R {
        self.owning_as(self.prog_owner, f)
    }

    /// [`Self::owning`] with the pictures named `owner`'s (a warm program
    /// called before it's open again, M5).
    fn owning_as<R>(&self, owner: u8, f: impl FnOnce() -> R) -> R {
        if let Some(pics) = self.app_pics {
            pics.set_owner(owner);
        }
        let r = f();
        if let Some(pics) = self.app_pics {
            pics.set_owner(0);
        }
        r
    }

    /// The open program's area, drawn after the look's pass: a program
    /// chooses its own colours (its rounded shapes' corners are pictures
    /// the pass can't recolour, so the pass would split body from corner).
    fn program_content(&self, f: &mut Frame) {
        // The lock is modal: nothing of the program over its pad (kit
        // os-0032, the photo of Set a PIN: Settings' Owner page drawn
        // over the keys, clearly broken).
        if self.screen != Screen::Program || self.lock.is_some() {
            return;
        }
        // (Before the program is borrowed: the style asks it its accent.)
        let style = self.style_now();
        let on_wall = !self.windowed();
        let (fonts, look) = (self.program_fonts(), self.program_look());
        let cx = rp_app::Ctx {
            fonts: &fonts,
            look: &look,
            now: self.program_now(),
            pics: self.app_pics,
            forecast: &self.forecast[..usize::from(self.forecast_n)],
            // The region's date order and the clock chosen (R383: it was
            // `true` whatever the settings said).
            us: self.region.month_first,
            clock12: self.region.clock12,
            utc_offset: self.utc_offset,
            shapes: &self.lent.shapes,
            clip: &self.lent.clip,
            pim: Some(&self.lent.store),
            ms: self.now,
            levels: self.levels,
            motion: self.system.motion,
        };
        let mut p = self.program.borrow_mut();
        let Some(p) = p.as_mut() else { return };
        // Under the keyboard when one is up (up: not put away, R868).
        let keys = p.keyboard().is_some() && self.prog_field.is_some();
        let area = if keys {
            Rect::new(
                0,
                rp_app::CONTENT.y,
                W,
                keyboard::PANEL.y - rp_app::CONTENT.y,
            )
        } else {
            rp_app::CONTENT
        };
        // In the light look the program's colours take the same rule as
        // the shell's (its own pass ran before the program drew), its
        // corner pictures painted to match.
        let light = self.light();
        self.lent.shapes.set_paint(if light {
            LIGHT_FILLS[match style {
                LightStyle::Grey => 0,
                LightStyle::Frosted => 1,
                LightStyle::Tonal => 2,
                LightStyle::Washed => 3,
                LightStyle::Window => 4,
            }]
        } else {
            |c| c
        });
        // Its own window, no wallpaper behind: the renderer's floor
        // ([`Self::floor`]).
        let start = f.len();
        f.clip(Some(area));
        f.hide_below(if keys {
            Some(area.bottom())
        } else {
            self.start_keys()
        });
        self.owning(|| p.draw(f, &cx));
        self.prog_drew.set(true);
        f.hide_below(None);
        self.prog_span
            .set((start as u16, f.len().min(usize::from(u16::MAX)) as u16));
        f.clip(None);
        if light {
            light_pass(f, start, style);
        } else {
            f.map_colors_from(
                start,
                |c, text| {
                    if text { rp_app::kit::dark_word(c) } else { c }
                },
            );
            // A page on the wallpaper itself, no window under it, glows as
            // Today does (R900's own aim: its pass ran before the program
            // drew, so no word here ever had it, R1191). In the light look
            // only the headings on the bare picture do, from the kit: a
            // white ring round a dark word on glass reads gray (R1010).
            if on_wall {
                self.glow_pass(f, start);
            }
        }
    }

    /// How long until the open program's motion steps again (ms): a frame of
    /// the screen where it moves by the clock ([`rp_app::Program::quick`]),
    /// else 30, the tick its counts are in.
    fn program_step(&self) -> u32 {
        let quick = self.program.borrow().as_ref().is_some_and(|p| p.quick());
        if quick { 16 } else { 30 }
    }

    /// The answer to the open program's network question.
    pub(crate) fn program_net(&mut self, ok: bool, body: &[u8]) {
        let reply = self.program_net_reply(ok, body);
        if matches!(reply, rp_app::Reply::Open(_) | rp_app::Reply::Close) {
            // (dropped here till 2026-12-30: a file tapped in File Explorer
            // was handed to its app, and that app never opened)
            self.prog_owed = Some(reply);
            self.prog_anim = Some(self.now);
            return;
        }
        if matches!(reply, rp_app::Reply::Animate | rp_app::Reply::Wait) {
            // Motion an answer started (the Music deck's record out of its
            // sleeve as a song begins): its next step a frame later, as
            // for an event's (`program_event`).
            self.prog_anim = Some(self.now.wrapping_add(self.program_step()));
        }
        if !matches!(reply, rp_app::Reply::Nothing | rp_app::Reply::Wait) {
            // (as an event's: only where its list changed. Marked whole,
            // each answer about the song playing drew all of Music again,
            // 38 ms, and its hero skipped two frames a second: today-0141)
            self.restate();
        }
    }

    /// The open program's answer to `body`, nothing marked to redraw (the
    /// page behind Today: R504).
    /// What the program says it did, when it says, as a run-log line.
    fn program_said(&mut self) {
        let mut said = [0u8; 96];
        let (title, n) = match self.program.borrow_mut().as_mut() {
            Some(p) => (p.title(), p.log(&mut said)),
            None => ("", 0),
        };
        self.say_program(title, &said[..n.min(said.len())]);
    }

    /// `said` by the program `title`, as a run-log line, if anything.
    pub(crate) fn say_program(&mut self, title: &str, said: &[u8]) {
        if !said.is_empty() {
            let mut buf = [0u8; 160];
            let mut line = rp_app::Bytes::new(&mut buf[..159]);
            let _ = core::fmt::Write::write_fmt(&mut line, format_args!("program: {title}: "));
            line.push(said);
            let k = line.len();
            buf[k] = b'\n';
            self.push_log(&buf[..=k]);
        }
    }

    pub(crate) fn program_net_reply(&mut self, ok: bool, body: &[u8]) -> rp_app::Reply {
        let r = self.program_net_answered(ok, body);
        // what an answer brought, said (kit os-0041: Spotify's songs left
        // no line in the card log)
        self.program_said();
        r
    }

    fn program_net_answered(&mut self, ok: bool, body: &[u8]) -> rp_app::Reply {
        let (fonts, look) = (self.program_fonts(), self.program_look());
        {
            let cx = rp_app::Ctx {
                fonts: &fonts,
                look: &look,
                now: self.program_now(),
                pics: self.app_pics,
                forecast: &self.forecast[..usize::from(self.forecast_n)],
                // The region's date order and the clock chosen (R383: it was
                // `true` whatever the settings said).
                us: self.region.month_first,
                clock12: self.region.clock12,
                utc_offset: self.utc_offset,
                shapes: &self.lent.shapes,
                clip: &self.lent.clip,
                pim: Some(&self.lent.store),
                ms: self.now,
                levels: self.levels,
                motion: self.system.motion,
            };
            let mut p = self.program.borrow_mut();
            match p.as_mut() {
                Some(p) => self.owning(|| p.net_answer(ok, body, &cx)),
                None => rp_app::Reply::Nothing,
            }
        }
    }

    /// What the program asks of the radios (R667), queued for the OS:
    /// after each of its events and after each word from the radios (kit
    /// os-0023: the connection Wireless asks when a pairing ends, and the
    /// chime owed once a headset connects, were taken only after the next
    /// tap, 6.6 s later in the log).
    fn program_radio_asks(&mut self) {
        loop {
            let ask = self
                .program
                .borrow_mut()
                .as_mut()
                .and_then(|p| p.radio_ask());
            let Some(a) = ask else { break };
            match self.apps.radio.iter_mut().find(|s| s.is_none()) {
                Some(s) => *s = Some(a),
                None => break,
            }
        }
    }

    /// The radios' word for the open program (R667: a device found, a
    /// pairing's end, the generator's bytes); its screen redrawn when it
    /// answers. Nothing open: dropped (the service stops by itself).
    #[inline(never)]
    pub fn radio_note(&mut self, n: rp_app::radio::Note) {
        self.radio_heard(n);
        self.keep_device(n);
        self.radio_map_note(n);
        let (fonts, look) = (self.program_fonts(), self.program_look());
        let reply = {
            let cx = rp_app::Ctx {
                fonts: &fonts,
                look: &look,
                now: self.program_now(),
                pics: self.app_pics,
                forecast: &self.forecast[..usize::from(self.forecast_n)],
                us: self.region.month_first,
                clock12: self.region.clock12,
                utc_offset: self.utc_offset,
                shapes: &self.lent.shapes,
                clip: &self.lent.clip,
                pim: Some(&self.lent.store),
                ms: self.now,
                levels: self.levels,
                motion: self.system.motion,
            };
            let mut p = self.program.borrow_mut();
            match p.as_mut() {
                Some(p) => self.owning(|| p.radio(n, &cx)),
                None => rp_app::Reply::Nothing,
            }
        };
        self.program_radio_asks();
        if reply != rp_app::Reply::Nothing {
            self.restate();
        }
    }

    /// Whether a program is open (the radio service stops a search or a
    /// pairing once it is closed).
    #[must_use]
    pub fn program_open(&self) -> bool {
        self.program.borrow().is_some()
    }

    /// The open program's body for its question in flight (a `PUT` to the
    /// PC or a `CARDPUT`): its bytes from `at` into `out`, how many (0: no
    /// more).
    pub fn program_body(&mut self, at: usize, out: &mut [u8]) -> usize {
        // (asked by the page behind Today: its own body, R1067)
        if self.behind_asking {
            return self
                .with_behind(|s| s.body_of_program(at, out))
                .unwrap_or(0);
        }
        self.body_of_program(at, out)
    }

    /// Its pictures its own while it is asked, as in every other call
    /// (R1067: they weren't, so the store refused a body read from a
    /// picture: kit 38243dec's small covers, and what "Find all missing
    /// covers" found was never kept).
    fn body_of_program(&mut self, at: usize, out: &mut [u8]) -> usize {
        let (fonts, look) = (self.program_fonts(), self.program_look());
        let cx = rp_app::Ctx {
            fonts: &fonts,
            look: &look,
            now: self.program_now(),
            pics: self.app_pics,
            forecast: &self.forecast[..usize::from(self.forecast_n)],
            // The region's date order and the clock chosen (R383).
            us: self.region.month_first,
            clock12: self.region.clock12,
            utc_offset: self.utc_offset,
            shapes: &self.lent.shapes,
            clip: &self.lent.clip,
            pim: Some(&self.lent.store),
            ms: self.now,
            levels: self.levels,
            motion: self.system.motion,
        };
        let mut p = self.program.borrow_mut();
        p.as_mut()
            .map_or(0, |p| self.owning(|| p.net_body(at, out, &cx)))
    }

    /// The open program's question for the device's own card
    /// ([`rp_app::Program::card_ask`]), taken: its name, argument, and (a
    /// `CARDPUT`) the body's length. The device answers it with
    /// [`Shell::card_answer`]; no dock is needed.
    pub fn card_ask(&mut self) -> Option<(&'static [u8], rp_app::Text<64>, usize)> {
        let ask = self
            .program
            .borrow_mut()
            .as_mut()
            .and_then(|p| p.card_ask());
        // (whose question it is: File Explorer's door and the file it hands
        // over answer the open app they are for, no page and no desktop:
        // ADR-0045 rules 1 and 7)
        let app = self.open_n.map(|(n, _)| n).filter(|_| ask.is_some());
        // The page behind Today's (R504), when no app is open.
        let ask = match ask {
            Some(a) => Some(a),
            None if self.behind.is_some() => self.behind_card_ask(),
            None => None,
        };
        // A desktop's own (its icons), when no app asks.
        let ask = match ask {
            Some(a) => {
                self.desk_asking = false;
                a
            }
            None => {
                self.desk_look();
                let a = self
                    .desk
                    .borrow_mut()
                    .as_mut()
                    .and_then(rp_app::desktop::Home::card_ask)?;
                self.desk_asking = true;
                a
            }
        };
        // the program's text checked once, here at the boundary
        let ask = rp_app::NetAsk {
            what: ask.what,
            arg: ask.arg.sane(),
        };
        let may = if matches!(ask.what, rp_app::door::ASK | rp_app::door::EDIT) {
            app == Some(rp_app::system::FILES)
        } else if ask.what == rp_app::install::ASK {
            app == Some(rp_app::system::INSTALLER)
        } else if rp_app::door::handed_ask(ask.what, ask.arg.get()).is_some() {
            app.is_some_and(|n| rp_app::system::READS_FILE.contains(&n))
        } else {
            true
        };
        if !may {
            self.strays = self.strays.saturating_add(1);
            self.card_answer(false, b"not this app's to ask");
            return None;
        }
        let len = if matches!(ask.what, b"CARDPUT" | rp_app::install::ASK) {
            ask.arg
                .get()
                .split(|&c| c == b' ')
                .next()
                .and_then(|w| core::str::from_utf8(w).ok()?.parse().ok())
                .unwrap_or(0)
        } else {
            0
        };
        Some((ask.what, ask.arg, len))
    }

    /// The day since 1970 and the minute of it, as a program is told them.
    #[must_use]
    pub fn now_parts(&self) -> (i32, u16) {
        let now = self.program_now();
        (now.day, now.minute)
    }

    /// How many questions were refused since the last look, as another app's
    /// to ask (ADR-0045 rule 1): for the log.
    pub fn strays(&mut self) -> u16 {
        core::mem::take(&mut self.strays)
    }

    /// The open app's number ([`rp_app::system::APPS`]).
    #[must_use]
    pub fn open_app(&self) -> Option<u8> {
        self.open_n.map(|(n, _)| n)
    }

    /// R1049: the open program's word for the music player, taken
    /// ([`rp_app::Program::player_ask`]): its name and argument. Answered at
    /// once, by [`Shell::player_answer`], whatever else is under way.
    pub fn player_ask(&mut self) -> Option<(&'static [u8], rp_app::Text<64>)> {
        let mut p = self.program.borrow_mut();
        let p = p.as_mut().filter(|p| p.player_waits())?;
        p.player_ask().map(|a| (a.what, a.arg.sane()))
    }

    /// The player's answer to [`Shell::player_ask`].
    pub fn player_answer(&mut self, ok: bool, body: &[u8]) {
        self.program_net(ok, body);
    }

    /// The device's answer to the open program's card question.
    pub fn card_answer(&mut self, ok: bool, body: &[u8]) {
        if self.behind_asking {
            self.behind_card_answer(ok, body);
        } else if core::mem::take(&mut self.desk_asking) {
            self.desk_card_answer(ok, body);
        } else {
            self.program_net(ok, body);
        }
    }

    /// The open program's answer to `e`, nothing done with it yet.
    pub(crate) fn program_answers(&mut self, e: rp_app::Event) -> rp_app::Reply {
        let (fonts, look) = (self.program_fonts(), self.program_look());
        let cx = rp_app::Ctx {
            fonts: &fonts,
            look: &look,
            now: self.program_now(),
            pics: self.app_pics,
            forecast: &self.forecast[..usize::from(self.forecast_n)],
            // The region's date order and the clock chosen (R383: it was
            // `true` whatever the settings said).
            us: self.region.month_first,
            clock12: self.region.clock12,
            utc_offset: self.utc_offset,
            shapes: &self.lent.shapes,
            clip: &self.lent.clip,
            pim: Some(&self.lent.store),
            ms: self.now,
            levels: self.levels,
            motion: self.system.motion,
        };
        let mut p = self.program.borrow_mut();
        match p.as_mut() {
            Some(p) => self.owning(|| p.event(e, &cx)),
            None => rp_app::Reply::Nothing,
        }
    }

    /// Sends `e` to the open program and does what it answers. The answer
    /// carries what the caller must do (a change of the system's settings
    /// for the card, a place to open): never dropped (the soft keys did,
    /// so Settings' Done never changed the wallpaper: emu-happy,
    /// 2026-12-04).
    #[must_use]
    fn program_event(&mut self, e: rp_app::Event) -> Action {
        let reply = self.program_answers(e);
        // What the program says it did, when it says (the ring's pages: the
        // page turned to), as a run-log line: the keyboard's DONE has its
        // own (`log_done`), and the clock's ticks say nothing (but in the
        // drivers' test build, whose parts run with nobody touching it).
        let quiet = match e {
            rp_app::Event::Done => true,
            rp_app::Event::Tick => option_env!("RP_TODAY_DRIVERS").is_none(),
            _ => false,
        };
        if !quiet {
            self.program_said();
        }
        // A Settings page's Sound row tapped: its tone (R411).
        let tone = self.program.borrow_mut().as_mut().and_then(|p| p.sound());
        if let Some(t) = tone {
            self.play_tone(t);
        }
        self.program_radio_asks();
        self.program_keyboard();
        self.keys_words();
        self.reminders_follow();
        self.program_caps();
        // A setting the program asked to change (Settings' pages): the
        // caller keeps it and does what needs the card.
        if let Some(a) = self.program_change() {
            // (its next step too: only a change that was taken told it the
            // settings and so gave it one, and one refused stopped the
            // program's clock for good: the drivers' test, 2026-12-28)
            if matches!(reply, rp_app::Reply::Animate | rp_app::Reply::Wait) {
                self.prog_anim = Some(self.now.wrapping_add(self.program_step()));
            }
            self.restate();
            return a;
        }
        // What changed is found from the draw lists (R191's difference,
        // `rp_draw::changes`): a program can't say where its answer shows,
        // and marking the whole screen drew all of it again for every
        // reply, ~500 blits and ~47 ms a frame for Calendar's Day (priced,
        // `cargo xtask motion-cost`), a week strip's 448 x 62 slide
        // included. With no lists kept, a restatement is the whole screen
        // as before.
        self.program_done(reply)
    }

    /// Does what the open program answered.
    fn program_done(&mut self, reply: rp_app::Reply) -> Action {
        match reply {
            rp_app::Reply::Nothing => Action::Nothing,
            rp_app::Reply::Redraw => {
                self.restate();
                Action::Redraw
            }
            rp_app::Reply::Animate | rp_app::Reply::Wait => {
                // The next step about a frame later.
                self.prog_anim = Some(self.now.wrapping_add(self.program_step()));
                // R883: waiting, nothing drawn: only the next tick
                if reply == rp_app::Reply::Wait {
                    return Action::Nothing;
                }
                self.restate();
                Action::Redraw
            }
            rp_app::Reply::Close => {
                // Back goes to the app that opened it, while that is still
                // open; Home and the X go to Today as ever.
                let here = self.open_n.map(|(n, _)| n);
                if let Some((n, from)) = self.came_from.take()
                    && here == Some(n)
                    && self.is_warm(from)
                {
                    self.returning = true;
                    return Action::OpenProgram(from);
                }
                // Videos goes back to the page it belongs to, its film on
                // the card there (finding 11), as Music does to its own.
                if here == Some(rp_app::system::VIDEOS) && self.programs && !self.has_desk() {
                    let page = rp_app::system::PAGE_VIDEOS;
                    return self.open_place(rp_app::system::Place::PageBack(page));
                }
                self.go_today();
                Action::Redraw
            }
            rp_app::Reply::Open(p) => {
                let here = self.open_n.map(|(n, _)| n);
                let a = self.open_place(p);
                self.came_from = match (a, here) {
                    (Action::OpenProgram(n), Some(from)) if n != from && !self.returning => {
                        Some((n, from))
                    }
                    _ => None,
                };
                a
            }
            // a desktop's alone: no app stops another
            rp_app::Reply::Stop(_) => Action::Nothing,
        }
    }

    /// The pen in a program's area and keyboard, and the D-pad, while a
    /// program is open; `None` leaves the input to the shell (the bars,
    /// Start, Home, the softkeys).
    fn program_input(&mut self, e: Input) -> Option<Action> {
        // a stroke that went down on the orb is the orb's, past the bar too
        // (R841: its drag-up starts past the measured slop, over the page)
        if self.screen != Screen::Program || self.menu_open || self.orb_down.is_some() {
            return None;
        }
        self.program_keyboard();
        if let Some(a) = self.sizes_input(e).or_else(|| self.keys_button_key(e)) {
            return Some(a);
        }
        let typing = self.prog_field.is_some();
        if let Some(a) = self.keyboard_touch(e) {
            return Some(a);
        }
        if let Some(a) = self.keyboard_key(e) {
            return Some(a);
        }
        let kb = self.kb;
        self.program_pen_and_keys(e, |x, y| {
            rp_app::CONTENT.contains_point(x, y) && !(typing && kb.covers(x, y))
        })
    }

    /// The program's pen in `area` and its keys (the keyboard's touch
    /// already taken by [`Self::keyboard_touch`]).
    fn program_pen_and_keys(
        &mut self,
        e: Input,
        area: impl Fn(u16, u16) -> bool,
    ) -> Option<Action> {
        match e {
            Input::PenDown { x, y } if area(x, y) => {
                let a = self.program_event(rp_app::Event::PenDown { x, y });
                self.apps.down_drew = matches!(a, Action::Redraw);
                Some(a)
            }
            Input::PenMove { x, y } if area(x, y) => {
                let a = self.program_event(rp_app::Event::PenMove { x, y });
                self.apps.down_drew |= matches!(a, Action::Redraw);
                Some(a)
            }
            // A lift the program answers with nothing, after a touch that
            // drew (its press shown), is drawn anyway (R688: os-0016 had 4
            // lifts in apps with no frame after a touch that drew, the
            // user's): the program's press cleared on the lift reaches the
            // screen. The draw is a difference of the lists, so nothing
            // changed costs no blits.
            Input::PenUp { x, y } if area(x, y) => {
                let a = self.program_event(rp_app::Event::PenUp { x, y });
                Some(
                    if core::mem::take(&mut self.apps.down_drew) && matches!(a, Action::Nothing) {
                        self.restate();
                        Action::Redraw
                    } else {
                        a
                    },
                )
            }
            // The Start key from inside an app (the user on the X51v,
            // 2026-11-15): the app has the arrows, so Start was out of
            // their reach. Up, where the app has nothing higher to go to,
            // lands on Start; there the centre opens the menu and down
            // gives the arrows back to the app.
            Input::Key(k) if self.focus == Some(Target::Start) => Some(match k {
                Key::Enter => self.activate(Target::Start),
                Key::Down => {
                    self.set_focus(None);
                    Action::Redraw
                }
                // Right to the status bar: the shade (R555).
                Key::Right => {
                    self.set_focus(Some(Target::Bar));
                    Action::Redraw
                }
                _ => Action::Nothing,
            }),
            // The status bar from inside an app (R555): the centre opens
            // the shade, Left back to Start, Down gives the arrows back.
            Input::Key(k) if self.focus == Some(Target::Bar) => Some(match k {
                Key::Enter => self.activate(Target::Bar),
                Key::Left => {
                    self.set_focus(Some(Target::Start));
                    Action::Redraw
                }
                // Right to the speaker (R778).
                Key::Right => {
                    self.set_focus(Some(Target::Volume));
                    Action::Redraw
                }
                Key::Down => {
                    self.set_focus(None);
                    Action::Redraw
                }
                _ => Action::Nothing,
            }),
            // The bar's speaker (R778): the centre drops the volume sheet,
            // Left back to the status bar, Down gives the arrows back.
            Input::Key(k) if self.focus == Some(Target::Volume) => Some(match k {
                Key::Enter => self.activate(Target::Volume),
                Key::Left => {
                    self.set_focus(Some(Target::Bar));
                    Action::Redraw
                }
                Key::Right if self.radio_key_at().w > 0 => {
                    self.set_focus(Some(Target::Radios));
                    Action::Redraw
                }
                Key::Down => {
                    self.set_focus(None);
                    Action::Redraw
                }
                _ => Action::Nothing,
            }),
            // The bar's Bluetooth mark (R843), right of the speaker.
            Input::Key(k) if self.focus == Some(Target::Radios) => Some(match k {
                Key::Enter => self.activate(Target::Radios),
                Key::Left => {
                    self.set_focus(Some(Target::Volume));
                    Action::Redraw
                }
                Key::Down => {
                    self.set_focus(None);
                    Action::Redraw
                }
                _ => Action::Nothing,
            }),
            // The orb from inside a ring page (the user on the X51v,
            // 2026-12-05): Down, where the app has nothing lower to go
            // to, lands on it, as Up lands on Start; the centre lifts the
            // ring, up gives the arrows back.
            Input::Key(k) if self.focus == Some(Target::Orb) => Some(match k {
                Key::Enter => self.activate(Target::Orb),
                Key::Up => {
                    self.set_focus(None);
                    Action::Redraw
                }
                _ => Action::Nothing,
            }),
            Input::Key(Key::Up) => {
                let a = self.program_event(rp_app::Event::Key(rp_app::Key::Up));
                if a == Action::Nothing && self.prog_field.is_none() {
                    self.set_focus(Some(Target::Start));
                    return Some(Action::Redraw);
                }
                Some(a)
            }
            Input::Key(Key::Down)
                if (self.orb_shown() || self.keys_shown()) && self.prog_field.is_none() =>
            {
                let a = self.program_event(rp_app::Event::Key(rp_app::Key::Down));
                if a == Action::Nothing {
                    // (the keyboard's button, its keys away)
                    self.set_focus(Some(if self.orb_shown() {
                        Target::Orb
                    } else {
                        Target::Keys
                    }));
                    return Some(Action::Redraw);
                }
                Some(a)
            }
            Input::Key(k) => {
                let k = match k {
                    Key::Up => rp_app::Key::Up,
                    Key::Down => rp_app::Key::Down,
                    Key::Left => rp_app::Key::Left,
                    Key::Right => rp_app::Key::Right,
                    Key::Enter => rp_app::Key::Enter,
                    Key::Home | Key::Calendar | Key::Contacts | Key::Record | Key::Wireless => {
                        return None;
                    }
                };
                Some(self.program_event(rp_app::Event::Key(k)))
            }
            _ => None,
        }
    }

    /// One run-log line for the keyboard's DONE (or NEXT): where the
    /// touch went down and lifted, the key the landing was on when it was
    /// another (the case R416 found), and what the program said it did.
    fn log_done(&mut self, next: bool, down: (u16, u16), up: (u16, u16)) {
        let mut said = [0u8; 96];
        let (title, n) = match self.program.borrow_mut().as_mut() {
            Some(p) => (p.title(), p.log(&mut said)),
            None => ("no program", 0),
        };
        let landed = match self.cap_at(down.0, down.1).and_then(|i| self.kb.cap(i)) {
            Some((keyboard::Cap::Done, _)) => "",
            Some(_) => " (landed on another key)",
            None => " (landed between keys)",
        };
        let mut buf = [0u8; 192];
        let mut line = rp_app::Bytes::new(&mut buf[..191]);
        let _ = core::fmt::Write::write_fmt(
            &mut line,
            format_args!(
                "keyboard: {} to {title}, down {},{} up {},{}{landed}: ",
                if next { "NEXT" } else { "DONE" },
                down.0,
                down.1,
                up.0,
                up.1
            ),
        );
        line.push(if n == 0 {
            b"(the program said nothing)"
        } else {
            &said[..n.min(said.len())]
        });
        // R868: whether the keys went away after it
        line.push(if self.prog_field.is_some() {
            b"; the keys still up"
        } else {
            b"; the keys away"
        });
        // The newline always fits: the line was cut one byte short.
        let n = line.len();
        buf[n] = b'\n';
        self.push_log(&buf[..=n]);
        // (the sheet's rows it had no room for, R689)
        self.program_said();
    }

    /// R868's line: the bar's keyboard button tapped, the field the
    /// program asks for, and whether the keys are now up or away.
    fn log_keys_button(&mut self) {
        let asked = self.kb_asked;
        let line: &[u8] = match (asked.is_some(), self.prog_field.is_some()) {
            (false, _) => b"keyboard: its button tapped, no field asked\n",
            (true, true) => b"keyboard: its button tapped, the keys up\n",
            (true, false) => b"keyboard: its button tapped, the keys away\n",
        };
        self.push_log(line);
    }

    fn push_log(&mut self, l: &[u8]) {
        let room = LOG_BYTES - self.log_n;
        if l.len() <= room {
            self.log[self.log_n..self.log_n + l.len()].copy_from_slice(l);
            self.log_n += l.len();
        }
    }

    /// Where the on-screen keyboard types `b` now (line end: its Done), for
    /// a scripted walk (`cargo xtask parity-walk`): none if it isn't up, or
    /// Shift or the symbols come first.
    #[must_use]
    pub fn key_for(&self, b: u8) -> Option<Rect> {
        self.prog_field?;
        let i = match b {
            b'\n' => (0..keyboard::CAPS)
                .find(|&i| matches!(self.kb.cap(i), Some((keyboard::Cap::Done, _)))),
            0 => (0..keyboard::CAPS)
                .find(|&i| matches!(self.kb.cap(i), Some((keyboard::Cap::Symbols, _)))),
            1 => (0..keyboard::CAPS)
                .find(|&i| matches!(self.kb.cap(i), Some((keyboard::Cap::Shift, _)))),
            _ => self.kb.cap_of(b),
        }?;
        self.kb.cap(i).map(|(_, r)| r)
    }

    /// The lines for the run log since the last call (whole lines, each
    /// ending in a newline), handed to `f` and forgotten.
    pub fn take_log(&mut self, f: impl FnOnce(&[u8])) {
        if self.log_n > 0 {
            f(&self.log[..self.log_n]);
            self.log_n = 0;
        }
    }

    /// The lift [`strokes`] held back, now.
    fn owed_lift(&mut self, (x, y, at): (u16, u16, u32)) -> Action {
        self.pen_ms = Some(at);
        self.input_one(Input::PenUp { x, y })
    }

    /// Handles one input event. A stylus's with its sample's time
    /// ([`Self::pen_at`]) goes by that time and not the last frame's: a slow
    /// frame hands over many at once, and by its clock a flick had no speed
    /// and a list stopped dead (R1239). The parts of a stroke the panel
    /// broke are joined first ([`strokes`]), but in the open apps' cards,
    /// which take back what they began, and where an app is written on.
    pub fn input(&mut self, e: Input) -> Action {
        use strokes::Give;
        let pen = matches!(
            e,
            Input::PenDown { .. } | Input::PenMove { .. } | Input::PenUp { .. }
        );
        let Some(at) = self.pen_ms.filter(|_| pen) else {
            // (a button: what the stylus did before it comes first)
            let owed = match e {
                Input::Key(_) => self.strokes.drop_all(),
                _ => None,
            };
            let first = owed.map_or(Action::Nothing, |l| self.owed_lift(l));
            return first.and(self.input_one(e));
        };
        let on = !matches!(e, Input::PenDown { .. })
            || !(self.switch.is_some() || self.standby.is_some() || self.written_on());
        if !on {
            let owed = self.strokes.drop_all();
            let first = owed.map_or(Action::Nothing, |l| self.owed_lift(l));
            self.pen_ms = Some(at);
            return first.and(self.input_one(e));
        }
        let give = match e {
            Input::PenDown { x, y } => self.strokes.down(x, y, at),
            Input::PenMove { x, y } => self.strokes.moved(x, y),
            Input::PenUp { x, y } => self.strokes.up(x, y, at),
            _ => Give::Same,
        };
        let first = match give {
            Give::Same => Action::Nothing,
            Give::Nothing => {
                self.pen_ms = None;
                return Action::Nothing;
            }
            Give::Move(x, y) => return self.input_one(Input::PenMove { x, y }),
            Give::LiftFirst(x, y, t) => self.owed_lift((x, y, t)),
            Give::LandFirst(x, y, t) => {
                self.pen_ms = Some(t);
                self.input_one(Input::PenDown { x, y })
            }
        };
        self.pen_ms = Some(at);
        first.and(self.input_one(e))
    }

    /// Whether the app in front is written or drawn on now.
    fn written_on(&self) -> bool {
        self.program
            .borrow()
            .as_ref()
            .is_some_and(|p| p.written_on())
    }

    fn input_one(&mut self, e: Input) -> Action {
        // (forward only: a tick may already have been told a later time)
        if let Some(at) = self.pen_ms
            && at.wrapping_sub(self.now) < 1 << 31
        {
            self.now = at;
        }
        // A key let go is the bar's keyboard button's alone: anywhere else it
        // would undo what its press began (where an opening app grows from).
        if matches!(e, Input::Lifted(_)) && !self.wants_lift() {
            return Action::Nothing;
        }
        // The stylus touching hides a mouse's pointer (ADR-0033 P4).
        if !self.ptr_pen && matches!(e, Input::PenDown { .. }) {
            self.ptr.touched();
        }
        match e {
            Input::PenDown { x, y } => {
                (self.stroke_at, self.stroke_moved) = (Some((x, y)), false);
                self.bar_stroke = None;
                self.bar_missed = self.may_miss(x, y);
            }
            Input::Key(_) => self.home_press = false,
            Input::PenMove { x, y } => {
                if let Some((x0, y0)) = self.stroke_at {
                    let far = |a: u16, b: u16| (i32::from(a) - i32::from(b)).abs() > SLOP;
                    self.stroke_moved |= far(x, x0) || far(y, y0);
                }
            }
            Input::PenUp { .. } => (self.stroke_at, self.stroke_moved) = (None, false),
            _ => {}
        }
        let mut a = self.input_inner(e);
        self.pen_ms = None;
        if let Input::PenUp { x, y } = e {
            self.log_missed(x, y);
            match self.bar_stroke_lifted() {
                Action::Nothing => {}
                list => a = list,
            }
        }
        if let Action::OpenProgram(n) = a {
            self.last_app = Some(n);
        }
        a
    }

    fn input_inner(&mut self, e: Input) -> Action {
        self.last_input = self.now;
        self.stir(e);
        // Standby (R136): any key or touch wakes it, and only wakes it (the
        // touch isn't also a tap on what lies under). It wakes as it lands:
        // on its lift, a finger's own ~80 ms came before the first picture.
        // (nor what follows of a button that woke it, or of one held or let
        // go beside a waking touch or under the clock)
        match e {
            Input::Key(_) => self.woke_key = self.standby.is_some(),
            Input::Held(_) | Input::Lifted(_)
                if self.woke_key || self.waking || self.standby.is_some() =>
            {
                return Action::Nothing;
            }
            _ => {}
        }
        if core::mem::take(&mut self.waking) {
            match e {
                Input::PenUp { .. } | Input::RawUp => return Action::Nothing,
                Input::PenMove { .. } | Input::Raw { .. } => {
                    self.waking = true;
                    return Action::Nothing;
                }
                // (a key meanwhile is its own; a new touch, the lift lost)
                Input::PenDown { .. } => {}
                _ => self.waking = true,
            }
        }
        if self.standby.is_some() {
            if self.wakes(e) {
                self.waking |= matches!(e, Input::PenDown { .. } | Input::Raw { .. });
                // (dark on an empty battery: only its words lit)
                if self.lights_words() {
                    return Action::Redraw;
                }
                self.leave_standby();
                if matches!(e, Input::Key(_))
                    && self.system.light_level < rp_app::system::LIGHT_LEVEL_WAKE
                {
                    self.system.light_level = rp_app::system::LIGHT_LEVEL_WAKE;
                    self.tell_program_system();
                }
                return Action::Redraw;
            }
            return Action::Nothing;
        }
        // The lock (R784): everything goes to it while it's up.
        if self.lock.is_some() {
            return self.lock_input(e);
        }
        match e {
            Input::PenUp { x, y } => self.tap = Some((x, y)),
            Input::Key(_) => self.tap = None,
            _ => {}
        }
        self.open_from = None;
        if self.align.is_some() {
            return self.align_input(e);
        }
        // The Wireless button does its one job from any screen (R696).
        if e == Input::Key(Key::Wireless) {
            return self.wireless_button();
        }
        if self.bare {
            // The wallpaper alone: a tap switches the depth, Home goes back.
            return match e {
                Input::PenUp { .. } => self.switch_depth(),
                Input::Key(Key::Home) => {
                    self.bare = false;
                    self.show_depth();
                    self.dirty(Rect::new(0, 0, W, H));
                    Action::Redraw
                }
                _ => Action::Nothing,
            };
        }
        // An app with the whole screen: a full-screen film (R1111).
        if let Some(a) = self.whole_input(e) {
            return a;
        }
        match e {
            Input::Key(Key::Home) => self.home_press = true,
            Input::Held(Key::Home) => return self.home_held(),
            _ => {}
        }
        // The title bar's Start over the carousel (run os-0012): a stroke
        // down on it closes the carousel and is Start's, as on every other
        // screen (the carousel took every touch, Start's too).
        if self.carousel.is_some()
            && let Input::PenDown { x, y } = e
            && START.contains_point(x, y)
        {
            self.close_carousel();
        }
        // The carousel over Today: every touch and the D-pad are its; a
        // key it doesn't take (the program buttons) closes it and goes on.
        if let Some(c) = self.carousel.as_mut() {
            let now = self.now;
            // A held card let go on the softkey that says Cancel goes back.
            if let Input::PenUp { x, y } = e
                && c.carried()
                && SOFT_RIGHT.contains_point(x, y)
            {
                let o = c.cancel();
                return self.carousel_out(o);
            }
            // Its softkeys by stylus: a stroke down on one presses it as it
            // lifts there (Windows Mobile's softkeys act on the lift).
            let soft = |x, y| {
                if !self.carousel_staged {
                    None
                } else if SOFT_LEFT.contains_point(x, y) {
                    Some(false)
                } else if SOFT_RIGHT.contains_point(x, y) {
                    Some(true)
                } else {
                    None
                }
            };
            match e {
                Input::PenDown { x, y } if soft(x, y).is_some() => {
                    self.carousel_soft = soft(x, y);
                    return Action::Nothing;
                }
                Input::PenMove { .. } if self.carousel_soft.is_some() => return Action::Nothing,
                Input::PenUp { x, y } if self.carousel_soft.is_some() => {
                    let k = self.carousel_soft.take().filter(|&k| soft(x, y) == Some(k));
                    let out = k.and_then(|right| match (right, c.holding()) {
                        (false, _) => c.key(Key::Enter, now),
                        (true, false) => Some(c.edit(now)),
                        (true, true) => Some(c.cancel()),
                    });
                    return out.map_or(Action::Nothing, |o| self.carousel_out(o));
                }
                _ => {}
            }
            let out = match e {
                Input::PenDown { x, y } => Some(c.pen_down(x, y, now)),
                Input::PenMove { x, y } => Some(c.pen_move(x, y, now)),
                Input::PenUp { x, y } => Some(c.pen_up(x, y, now)),
                Input::Key(k) => c.key(k, now),
                _ => Some(carousel::Out::Still),
            };
            match out {
                Some(o) => return self.carousel_out(o),
                None => self.close_carousel(),
            }
        }
        // The task switcher over the home (R479): as the carousel, every
        // touch and the D-pad are its.
        if let Some(a) = self.switcher_input(e) {
            return a;
        }
        // The volume sheet (R778) before the shade: down, every touch is
        // its; up, a tap on the bar's speaker opens it (the bar's other
        // taps the shade's).
        if let Some(a) = self.volume_input(e) {
            return a;
        }
        // The Bluetooth and Wi-Fi map (R843), as the volume's sheet.
        if let Some(a) = self.radio_map_input(e) {
            return a;
        }
        // The shade before anything (R448): open, every touch is its.
        if let Some(a) = self.shade_input(e) {
            return a;
        }
        // The Wireless button's card (R724), over everything but the shade.
        if let Some(a) = self.wl_card_input(e) {
            return a;
        }
        // The recorder's saved banner (R554), over the screen and any
        // reminder's banner.
        if !self.menu_open
            && let Some(a) = self.rec_banner_input(e)
        {
            return a;
        }
        // The question before files are deleted, over the app that asked.
        if !self.menu_open
            && let Some(a) = self.delete_input(e)
        {
            return a;
        }
        // The program buttons (2026-11-14): from any screen, the app
        // open closed first.
        if let Input::Key(k @ (Key::Calendar | Key::Contacts | Key::Record)) = e {
            if !self.programs {
                return Action::Nothing;
            }
            // The program each button opens (Settings > Buttons & input,
            // R783; as printed on them unless set otherwise).
            let b = match k {
                Key::Calendar => 0,
                Key::Contacts => 1,
                _ => 2,
            };
            let n = self.system.buttons.apps[b];
            // Its own button, pressed while the app is open, is the app's
            // to answer (Calendar steps through its views, as Windows
            // Mobile's does; Contacts goes back to its list): it is not
            // closed and opened again.
            let own = rp_app::system::APPS
                .get(usize::from(n))
                .copied()
                .unwrap_or("");
            if self.screen == Screen::Program
                && self
                    .program
                    .borrow()
                    .as_ref()
                    .is_some_and(|p| p.title() == own)
            {
                return self.program_event(rp_app::Event::Key(rp_app::Key::App));
            }
            self.set_menu(false);
            self.go_today();
            // Record on Notes: a new note (Windows Mobile's opened one
            // recording)
            if k == Key::Record && n == 3 {
                self.intent = rp_app::INTENT_NEW;
            }
            return Action::OpenProgram(n);
        }
        // The headset's card (R856), drawn over a reminder's: before it.
        if !self.menu_open
            && let Some(a) = self.headset_note_input(e)
        {
            return a;
        }
        // The reminder banner over any screen, before what lies under it
        // (an app program's area took its touches: its keys were dead over
        // an open app). The Start menu lies over the banner.
        if !self.menu_open
            && let Some(a) = self.banner_input(e)
        {
            return a;
        }
        // A stroke up from the bottom bar (R1197): the open apps.
        if let Some(a) = self.bar_stroke_input(e) {
            return a;
        }
        let before = self.marks;
        if let Some(a) = self.chart_input(e) {
            return match a {
                Action::Nothing if self.marks != before => Action::Redraw,
                a => a,
            };
        }
        // An app program's area, its keyboard and its keys.
        if let Some(a) = self.desk_input(e) {
            return a;
        }
        if let Some(a) = self.program_input(e) {
            return a;
        }
        // The keyboard of the shell's own fields.
        if self.field_screen()
            && !self.menu_open
            && let Some(a) = self
                .sizes_input(e)
                .or_else(|| self.keys_button_key(e))
                .or_else(|| self.keyboard_touch(e))
                .or_else(|| self.keyboard_key(e))
        {
            return a;
        }
        let act = match e {
            Input::PenDown { x, y } => {
                self.gesture = Gesture::None;
                self.today_stroke = (self.screen == Screen::Today
                    && !self.has_desk()
                    && !self.menu_open
                    && self.programs)
                    .then_some((x, y));
                if self.on_page(x, y) {
                    // A touch catches a moving list; it may still be a tap.
                    let moving = self.scroll.moving();
                    self.scroll.press(y, self.now);
                    self.gesture = if moving {
                        Gesture::Scroll
                    } else {
                        Gesture::Pending { x0: x, y0: y }
                    };
                    // On Hourly's graph the hour answers the touch itself,
                    // in the next frame, not the lift (R698).
                    self.graph_press = false;
                    if !moving && let Some(h) = self.graph_hour_at(x, y) {
                        self.graph_press = true;
                        self.graph_press_at = self.now;
                        self.graph_before = self.hour_pick;
                        self.pick_hour(h);
                    }
                } else if self.screen == Screen::Alert && ALERT_BOX.contains_point(x, y) {
                    // The alert's words the same way (R475).
                    let moving = self.alert_scroll.moving();
                    self.alert_scroll.press(y, self.now);
                    self.gesture = if moving {
                        Gesture::Scroll
                    } else {
                        Gesture::Pending { x0: x, y0: y }
                    };
                }
                let t = self.hit(x, y);
                if t.is_none() && self.menu_open && !self.menu_rect().contains_point(x, y) {
                    // A tap outside the open menu closes it.
                    self.set_menu(false);
                }
                // The place menu the same way: left open, it kept the page
                // off its layer and stayed drawn behind Today and the app
                // (run, 2026-10-31). The press starts no page gesture: it
                // only closes the menu.
                if self.place_menu && !matches!(t, Some(Target::PlaceItem(_) | Target::PlaceMenu)) {
                    self.place_menu = false;
                    self.gesture = Gesture::None;
                    self.dirty(Rect::new(0, 0, W, H));
                }
                // The band's menu the same way, and the tap that closes it
                // does nothing else (it lies over the page), as every app's.
                let t = if self.weather_menu
                    && !matches!(t, Some(Target::MoreItem(_) | Target::More))
                {
                    self.weather_menu = false;
                    self.gesture = Gesture::None;
                    self.dirty(Rect::new(0, 0, W, H));
                    None
                } else {
                    t
                };
                // Auto's schedule sheet the same way, and the tap that
                // closes it does nothing else (it lies over the rows).
                let t = if self.look_sheet
                    && !matches!(t, Some(Target::LookSheet(_) | Target::Look(0)))
                {
                    self.look_sheet = false;
                    self.dirty(Rect::new(0, 0, W, H));
                    None
                } else {
                    t
                };
                // The set-time picker the same way: a tap outside drops
                // its draft and does nothing else.
                let t = if self.time_pick.is_some() && !matches!(t, Some(Target::TimePick(_))) {
                    self.time_pick = None;
                    self.dirty(Rect::new(0, 0, W, H));
                    None
                } else {
                    t
                };
                self.orb_down = (t == Some(Target::Orb)).then_some(y);
                self.set_pressed(t);
                Action::Nothing
            }
            Input::PenMove { x, y } => {
                // A drag up from the orb lifts the ring with the stylus
                // (SPB Shell 3D's bottom centre button, dragged up).
                if let Some(y0) = self.orb_down
                    && i32::from(y0) - i32::from(y) >= carousel::START_PX
                {
                    return self.orb_open(Some(y0));
                }
                // A swipe across Modern's Today lifts the carousel as it
                // moves (2026-12-05: right to left the overview with Games
                // in the glow, left to right with System).
                if let Some((x0, y0)) = self.today_stroke {
                    let (dx, dy) = (i32::from(x) - i32::from(x0), i32::from(y) - i32::from(y0));
                    if dx.abs() >= carousel::START_PX && dx.abs() > 2 * dy.abs() {
                        self.today_stroke = None;
                        self.set_pressed(None);
                        self.gesture = Gesture::None;
                        self.carousel = Some(carousel::Carousel::lift(
                            x0,
                            dx,
                            self.system.ring.cards(),
                            self.now,
                        ));
                        return self.carousel_out(carousel::Out::Moved);
                    }
                }
                self.pen_move(x, y);
                Action::Nothing
            }
            Input::PenUp { x, y } => {
                if let Some(a) = self.pen_lift(x, y) {
                    self.set_pressed(None);
                    return a;
                }
                self.today_stroke = None;
                self.orb_down = None;
                let t = self.pressed;
                self.set_pressed(None);
                if t == Some(Target::Timeline) && self.on_pressed(Target::Timeline, x, y) {
                    self.radar_frame = weather_app::frame_at(x, self.radar_frames());
                }
                match t {
                    Some(t) if self.on_pressed(t, x, y) => self.activate(t),
                    _ => Action::Nothing,
                }
            }
            // Home on Today itself lifts the carousel (2026-12-05; HTC
            // Sense's Leap and TouchWiz's overview are the home key
            // pressed at home). Anywhere else Home goes to Today, as
            // Windows Mobile's; a second press is the ring.
            Input::Key(Key::Home)
                if self.screen == Screen::Today
                    && !self.menu_open
                    && self.ring_page_shown().is_none()
                    && self.orb_shown() =>
            {
                self.set_focus(None);
                self.orb_open(None)
            }
            Input::Key(Key::Home) => {
                self.set_menu(false);
                self.set_focus(None);
                self.go_today();
                Action::Nothing
            }
            // Raw readings matter only to the align screen.
            Input::Raw { .. } | Input::RawUp | Input::Held(_) | Input::Lifted(_) => Action::Nothing,
            Input::Key(Key::Enter) => match self.focus {
                Some(t) => self.activate(t),
                None => {
                    self.set_focus(Some(Target::Start));
                    Action::Nothing
                }
            },
            // In the Weather app left and right turn the page, and up and
            // down scroll the Hourly list (WM's keys: the D-pad moves within
            // what is shown).
            // (But Right from Start, and the status bar's own keys, reach
            // the shade's bar: R555.)
            // On the band (the place, the alert, STATION, the dots) left
            // and right walk along it instead (run os-0012: the band's
            // right side, the STATION key with it, had no D-pad way in).
            Input::Key(k @ (Key::Left | Key::Right))
                if self.screen == Screen::Weather
                    && !self.menu_open
                    && !(self.focus == Some(Target::Start) && k == Key::Right)
                    && self.focus != Some(Target::Bar)
                    && !matches!(
                        self.focus,
                        Some(Target::PlaceMenu | Target::Alert | Target::StationKey | Target::More)
                    ) =>
            {
                let by = |v: u8| {
                    if k == Key::Left {
                        v.saturating_sub(1)
                    } else {
                        v + 1
                    }
                };
                if let Some(d) = self.day_open() {
                    // A day a press; along the foot tabs and the keys
                    // under them, those.
                    if let Some(t) = self.focus
                        && !matches!(t, Target::Chip(_))
                    {
                        let next = self.neighbour(t, k).unwrap_or(t);
                        self.set_focus(Some(next));
                    } else {
                        self.turn_day(by(d));
                    }
                    return Action::Redraw;
                }
                self.set_tab(by(self.tab));
                if self.focus.is_some() {
                    self.set_focus(Some(Target::Tab(self.tab)));
                }
                Action::Nothing
            }
            // The alert's words by three lines (R475).
            Input::Key(k @ (Key::Up | Key::Down))
                if self.screen == Screen::Alert && self.alert_scroll.max() > 0 =>
            {
                let before = self.alert_scroll.offset();
                self.alert_scroll
                    .set(before + if k == Key::Up { -78 } else { 78 });
                if self.alert_scroll.offset() != before {
                    self.dirty(ALERT_BOX);
                }
                Action::Nothing
            }
            Input::Key(k @ (Key::Up | Key::Down))
                if self.screen == Screen::Weather && self.scroll.max() > 0 && !self.menu_open =>
            {
                self.scroll_by(if k == Key::Up { -1 } else { 1 });
                Action::Nothing
            }
            Input::Key(k) => {
                // Modern's Today: the D-pad past the last target on the
                // right opens the carousel on Games, past the left on
                // System (the swipe's two ways, D-pad and stylus
                // everywhere). Nothing focused yet, the same (R701: the
                // first press had put the focus on Start).
                if matches!(k, Key::Left | Key::Right)
                    && self.screen == Screen::Today
                    && !self.has_desk()
                    && !self.menu_open
                    && self.programs
                    && self.focus.is_none_or(|f| self.neighbour(f, k).is_none())
                {
                    // Straight to the card beside, Games on the right,
                    // System on the left (R730, 2026-12-11): the swipe
                    // keeps the carousel.
                    self.set_focus(None);
                    // (in the user's own order, R1146)
                    let by = if k == Key::Right { 1 } else { -1 };
                    let card = self.system.ring.beside(0, by);
                    return self.open_place(rp_app::system::Place::Turn(card));
                }
                let next = match self.focus {
                    None => Some(if self.menu_open {
                        Target::Menu(0)
                    } else {
                        Target::Start
                    }),
                    Some(f) => self.neighbour(f, k).or(Some(f)),
                };
                self.set_focus(next);
                Action::Nothing
            }
        };
        match act {
            Action::Nothing if self.marks != before => Action::Redraw,
            a => a,
        }
    }

    /// The nearest target from `from` in the direction of `k`.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn neighbour(&self, from: Target, k: Key) -> Option<Target> {
        // The tasks line lies on the calendar panel: up and down reach the
        // panel, right from it the line, left from the line the panel back;
        // from the line, up and down go on as from the panel.
        let from = match (from, k) {
            (Target::Agenda, Key::Right) => return Some(Target::TasksLine),
            // The status bar is right of Start, whatever lies near (R555).
            (Target::Start, Key::Right) => return Some(Target::Bar),
            (Target::Bar, Key::Right) => return Some(Target::Volume),
            (Target::Volume, Key::Left) => return Some(Target::Bar),
            (Target::Volume, Key::Right) if self.radio_key_at().w > 0 => {
                return Some(Target::Radios);
            }
            (Target::Radios, Key::Left) => return Some(Target::Volume),
            (Target::Volume | Target::Radios, _) => return None,
            (Target::TasksLine, Key::Left) => return Some(Target::Agenda),
            (Target::TasksLine, Key::Right) => return None,
            (Target::TasksLine, _) => Target::Agenda,
            _ => from,
        };
        let c = |r: Rect| {
            (
                i32::from(r.x) + i32::from(r.w) / 2,
                i32::from(r.y) + i32::from(r.h) / 2,
            )
        };
        let (fx, fy) = c(self.rect_of(from));
        // How far a point is from a span: 0 inside it. Up and down measure
        // a wide target (the hero) from its nearest edge, so it is reachable
        // straight down or up from anything above or below it.
        let off = |p: i32, a: u16, w: u16| {
            let (a, b) = (i32::from(a), i32::from(a) + i32::from(w));
            if p < a {
                a - p
            } else if p > b {
                b - p
            } else {
                0
            }
        };
        self.targets()
            .filter(|&t| t != from && t != Target::TasksLine)
            // The status bar only by Right from Start (above, R555): Up from
            // below still lands on Start, as the user learned it; the
            // speaker only by Right from the bar (R778).
            .filter(|&t| !matches!(t, Target::Bar | Target::Volume | Target::Radios))
            .filter_map(|t| {
                let r = self.rect_of(t);
                let (x, y) = c(r);
                let (dx, dy) = (x - fx, y - fy);
                let (along, across) = match k {
                    Key::Up => (-dy, off(fx, r.x, r.w)),
                    Key::Down => (dy, off(fx, r.x, r.w)),
                    // Left and right stay on their row: centres, as before.
                    Key::Left => (-dx, dy),
                    Key::Right => (dx, dy),
                    _ => return None,
                };
                // In that direction; nearest, straightest. Up and down accept
                // 45 degrees; left and right stay near their row (the quick
                // row sits just above the softkeys: Left from the right
                // softkey must reach the left one, not a quick button).
                let wide = if matches!(k, Key::Left | Key::Right) {
                    4
                } else {
                    1
                };
                (along > 0 && wide * across.abs() <= along).then_some((along + 2 * across.abs(), t))
            })
            .min_by_key(|&(d, _)| d)
            .map(|(_, t)| t)
    }

    /// What Today's home draws after the look's pass, in its own colours:
    /// the carousel's stage, a desktop program's home (Classic), the
    /// previews' home. One copy for [`Self::frame`] and
    /// [`Self::today_ahead`] (R715: the picture composed ahead lacked
    /// Classic's desktop, never matched, and every app's close landed on a
    /// bare picture before Classic was drawn whole over it).
    fn home_over(&self, f: &mut Frame) {
        // (Nothing of a home over the lock's pad: see program_content.)
        if self.lock.is_some() {
            return;
        }
        // The carousel over Today: its stage under the 3D area (the area is
        // whole 16-row tiles, 560 of the window's 564 rows: the last four
        // are 2D's, in the stage's colour; the scene draws the rest).
        if (self.carousel.is_some() || self.switch.is_some()) && self.screen == Screen::Today {
            f.push(Cmd::Fill {
                r: Rect::new(0, rp_ring::TOP as u16, W, rp_ring::VIEW_H as u16),
                // The stage in the look's own colour (R511: both looks).
                color: rp_ring::Look::of(self.light()).stage,
            });
        }
        // A desktop program's home, its colours its own as a program's
        // (never under the lock, R784).
        if self.lock.is_none() {
            let start = f.len();
            self.desk_scene(f);
            if self.light() && f.len() > start {
                let style = self.style_now();
                light_pass(f, start, style);
            }
        }
        // The previews' home, over everything (bars too), its colours its
        // own as a program's are, the light look's rule after.
        #[cfg(not(target_os = "none"))]
        if self.screen == Screen::Today && self.preview_home.is_some() && self.lock.is_none() {
            let start = f.len();
            self.preview_home_scene(f);
            if self.light() {
                let style = self.style_now();
                light_pass(f, start, style);
            }
        }
    }

    /// Where the open program's commands began and ended in the last frame
    /// drawn: what the shell drew before it, and the program's own share.
    #[must_use]
    pub fn program_span(&self) -> (u16, u16) {
        self.prog_span.get()
    }

    /// Fills `f` with the changed rectangles and the whole scene, and
    /// forgets the changes.
    pub fn frame(&mut self, f: &mut Frame) {
        self.frame_marked(f);
        // Under the ring's scene nothing drawn is ever seen: only the bars
        // outside it. (On the X51v Today's 1,200 blits, or the stage alone's
        // 270,000 pixels filled, dithered and converted, came before the
        // ring's first frame: 23 ms of CPU and 23 of the engine, today-0274.)
        if let Some((y0, y1)) = self.scene_rows
            && (self.carousel.is_some() || self.switch.is_some())
            && self.screen == Screen::Today
            && self.lock.is_none()
        {
            f.undamage_rows(y0, y1);
        }
    }

    fn frame_marked(&mut self, f: &mut Frame) {
        // The page handed to the layer or back: its area on screen 0 is
        // the wallpaper or the page.
        // Opening by Reveal on the planes, only inside its window (R470:
        // Today stays round it).
        let opening = self
            .reveal_window()
            .filter(|_| self.planes)
            .unwrap_or(Rect::new(0, 0, W, H));
        let layer = self.layer_tab().is_some();
        if layer != self.layer_was {
            self.layer_was = layer;
            self.dirty(weather_app::PAGE.intersect(&opening));
        }
        // Leaving Today, or back to it (the ruling of 2026-11-12 on R191):
        // back, with Today's list kept as it was left, the frame marks only
        // where its list differs from that one (the caller starts it from the
        // picture kept then), not the change of screen. (R1197: under the app
        // switcher's stage none of Today is drawn: it is left as the stack
        // comes, back as it goes. Taken for Today still, a flick to it drew
        // all of it between the card's flight and the fade.)
        let stack = self.switch.is_some();
        let was = self.drawn_screen.replace((self.screen, stack));
        let today = self.screen == Screen::Today && !stack;
        let was_today = was == Some((Screen::Today, false));
        let leaving = !today && was_today;
        let from_kept = today
            && was.is_some()
            && !was_today
            && self.today_kept_n.is_some()
            && self.shown.is_some();
        // An opening app (R395): anything marked since its capture began
        // changed what the layers hold.
        let marked = self.damaged > 0;
        let card = self.prog_window();
        f.clear();
        if !from_kept {
            for d in &self.damage[..self.damaged] {
                f.damage(*d);
            }
        }
        self.damaged = 0;
        if core::mem::take(&mut self.dropped) {
            f.damage(Rect::new(0, 0, W, H));
        }
        // An app's own window under it (R201), carried by the frame; where
        // it came, went or changed, everything under it is new (not on the
        // way back to Today's kept picture, already right).
        let floor = self.floor();
        if floor != self.floor_was && !from_kept {
            f.damage(opening);
        }
        self.floor_was = floor;
        f.set_floor(floor);
        f.set_floor_picture(self.backdrops && floor.is_some());
        f.set_streak_look(self.streaks());
        let keys = self.softkeys();
        self.left_app = false;
        self.glide_drawn();
        self.scene(f);
        self.look(f);
        // The standby clock is all there is: what is drawn after the scene
        // (an app's page, a desktop's home, what lies over them) is under it.
        let clock = self.standby.is_some();
        if !clock {
            self.program_content(f);
            self.home_over(f);
        }
        // A program that changed its screen as it drew (Notes opened for
        // a new note: its softkey read "New" on the note until something
        // else redrew the bar, found by the apps check, 2026-11-15): the
        // frame made again, once, with the bar it has now.
        if self.softkeys() != keys {
            self.dirty(Rect::new(0, 0, W, H));
            self.drawn_screen = was;
            return self.frame_marked(f);
        }
        if !clock && (self.screen == Screen::Program || self.desk_home()) {
            // Over the app or a desktop's home: its overlays, in the look's
            // colours (R1027).
            let start = f.len();
            self.program_keys_over(f);
            self.notice_scene(f);
            self.overlays(f);
            if self.light() {
                let style = self.style_now();
                light_pass(f, start, style);
            }
        }
        // Words on the glass over the wallpaper glow (an app's own window
        // over its backdrop reads without).
        if clock || self.screen != Screen::Program {
            self.glow_pass(f, 0);
        }
        // A desktop program's Start menu over everything (after its home
        // and any app).
        if self.desk_start && !clock {
            // (typed in, the menu and the keyboard hide most of the home, a
            // page of widgets may be under them, and all three wouldn't fit
            // the frame: what they hide whole isn't drawn)
            if self.prog_field.is_some() && self.moving().is_none() {
                let s = rp_app::desktop::START;
                let glass = Rect::new(s.x + 8, s.y + 8, s.w - 16, s.h - 16);
                f.drop_under(&[glass, keyboard::PANEL]);
            }
            let start = f.len();
            self.desk_start_scene(f);
            if self.light() {
                let style = self.style_now();
                light_pass(f, start, style);
            }
            self.glow_pass(f, start);
        }
        self.contrast_pass(f, 0);
        self.bars_fade(f);
        // One sheet of glass everywhere (the pick B, R487): no fill cuts
        // the wallpaper through a pane, whoever drew it.
        f.tint_the_glass();
        self.dropped = f.overflowed();
        // The list kept for the next frame, and a restatement's areas: where
        // this list differs from the last one drawn. R1094 (2026-12-24): a
        // program's list is made again in every frame, whoever asked for it
        // (the clock's minute, the battery), and what a program shows may
        // have moved on by itself since (a lyric's time come, a page's
        // stations in). Kept as shown with only the clock's place marked,
        // its old pixels stayed under the new until that spot next changed.
        // So a program's own part of the list is always compared (its alone:
        // the shell marks what it changes, and a volume drag over an app
        // stays its band's 38,000 pixels).
        let restated = core::mem::take(&mut self.restated);
        let program = (self.screen == Screen::Program && !clock).then(|| {
            let (from, to) = self.prog_span.get();
            let keys = |n: u16| {
                f.cmds()
                    .take(usize::from(n))
                    .filter(|c| !matches!(c, Cmd::Clip { .. } | Cmd::Moving { .. }))
                    .count()
            };
            (keys(from), keys(to))
        });
        let program_was = core::mem::replace(&mut self.prog_keys, program);
        let light = self.light();
        let Some(shown) = self.shown.as_deref_mut() else {
            if restated {
                f.damage(Rect::new(0, 0, W, H));
            }
            // (An opening needs the lists: it never began.)
            return;
        };
        let (lo, hi) = shown.split_at_mut(LIST_WORDS);
        let (last, now) = if self.shown_at == 0 {
            (lo, hi)
        } else {
            (hi, lo)
        };
        let k = rp_draw::changes::KEY_WORDS;
        // R899: a picture renewed from the one the last frame showed (Notes'
        // ink) compared as that one, its changed rows marked alone, its own
        // key put back for the next frame
        let mut renewed = [(0usize, [0u32; 4], Rect::new(0, 0, 0, 0)); 4];
        let mut nr = 0;
        let n = match self.app_pics {
            Some(p) => {
                rp_draw::changes::cmd_keys_by(f, now, &|pic| p.delta(pic), 4, &mut |i, key, r| {
                    renewed[nr] = (i, key, r);
                    nr += 1;
                })
            }
            None => rp_draw::changes::cmd_keys(f, now),
        };
        if leaving {
            // Today's last list, as the picture the caller keeps shows it.
            self.left_today = true;
            self.today_kept_n = None;
            if let (Some(kept), Some(m)) = (self.today_kept.as_deref_mut(), self.shown_n) {
                kept[..m * k].copy_from_slice(&last[..m * k]);
                self.today_kept_n = Some(m);
                self.today_kept_light = light;
            }
        }
        if from_kept {
            let kept = self.today_kept.as_deref().unwrap_or_default();
            match (self.today_kept_n, n) {
                (Some(m), Some(n)) => {
                    rp_draw::changes::changed_areas(&kept[..m * k], &now[..n * k], |r| {
                        f.damage(r);
                    });
                    self.from_kept = true;
                }
                _ => f.damage(Rect::new(0, 0, W, H)),
            }
        } else if restated {
            match (self.shown_n, n) {
                (Some(m), Some(n)) => {
                    rp_draw::changes::changed_areas(&last[..m * k], &now[..n * k], |r| {
                        f.damage(r);
                    });
                }
                _ => f.damage(Rect::new(0, 0, W, H)),
            }
            for &(_, _, r) in &renewed[..nr] {
                if r.w > 0 && r.h > 0 {
                    f.damage(r);
                }
            }
        } else if let (Some((a, b)), Some((c, d)), Some(m), Some(n)) =
            (program_was, program, self.shown_n, n)
        {
            if let (Some(old), Some(new)) = (
                last[..m * k].get(a * k..b * k),
                now[..n * k].get(c * k..d * k),
            ) {
                rp_draw::changes::changed_areas(old, new, |r| f.damage(r));
            }
            for &(_, _, r) in &renewed[..nr] {
                f.damage(r);
            }
        }
        for &(i, key, _) in &renewed[..nr] {
            if let Some(s) = now.get_mut(i * k..(i + 1) * k) {
                s.copy_from_slice(&key);
            }
        }
        // An app's window opening on the renderer's layers ([`OpenStep`]):
        // the frame's use of them, after its list (the list is the app's
        // whole, the same every frame; the op is not in it, so the frame
        // after the landing differs from it nowhere). After the capture's
        // first frame the list must not change: what changed would not be
        // in layer B, so the opening ends and the screen is drawn whole.
        if let Some(step) = self.prog_step {
            // Closing to Today: its picture was captured whole; a change
            // after (the clock's minute, a card's radios) lands with the
            // motion's end instead of ending it half-way and drawing Today
            // again (R703).
            let back_moved = self.prog_back
                && step != OpenStep::Capture(0)
                && !(match (self.shown_n, n) {
                    (Some(m), Some(n)) => last[..m * k] == now[..n * k],
                    _ => false,
                } && !marked);
            if back_moved {
                self.back_stale = true;
            }
            let still = step == OpenStep::Capture(0)
                || self.prog_back
                || !marked
                    && match (self.shown_n, n) {
                        // The same keys: nothing in the list changed (a
                        // plain comparison, no second walk of the lists).
                        (Some(m), Some(n)) => last[..m * k] == now[..n * k],
                        _ => false,
                    };
            // (Closing: Today in one frame, its kept picture under it.)
            let parts = if self.prog_back { 1 } else { CAPTURE_PARTS };
            let op = match step {
                OpenStep::Capture(part) => Some(rp_draw::LayerOp::Capture { part, of: parts }),
                OpenStep::Show if self.depth => {
                    // Its place by the shell's clock (the frame's key: each
                    // step is a new frame; the renderer keeps its own
                    // clock for what it shows).
                    let us = self.prog_open.map_or(u32::MAX, |(start, _, _)| {
                        if self.prog_fresh {
                            0
                        } else {
                            self.now.wrapping_sub(start).saturating_mul(1000)
                        }
                    });
                    Some(rp_draw::LayerOp::Depth {
                        p: rp_draw::depth::progress(us),
                        back: self.prog_back,
                    })
                }
                OpenStep::Show => card.map(|card| rp_draw::LayerOp::Show {
                    card,
                    // The whole window, scaled into the card: the app
                    // comes out of what was touched (iOS, Android 12,
                    // Fluent alike), not a mask wiping over it.
                    from: Rect::new(0, TITLE.h, W, H - TITLE.h),
                    arriving_in_card: true,
                    // The arriving app's title bar with its window's
                    // first step, as the window grows.
                    band: TITLE.h as u8,
                }),
                OpenStep::Land => Some(rp_draw::LayerOp::Land),
            };
            match op.filter(|_| still) {
                Some(op) => {
                    f.push(Cmd::Layers { op });
                    self.prog_step = match step {
                        OpenStep::Capture(k) if k + 1 < parts => Some(OpenStep::Capture(k + 1)),
                        OpenStep::Capture(_) | OpenStep::Show => Some(OpenStep::Show),
                        OpenStep::Land => {
                            self.prog_back = false;
                            if core::mem::take(&mut self.back_stale) {
                                f.damage(Rect::new(0, 0, W, H));
                            }
                            None
                        }
                    };
                }
                None => {
                    self.prog_open = None;
                    self.prog_step = None;
                    self.prog_back = false;
                    f.damage(Rect::new(0, 0, W, H));
                }
            }
            // The opening over, the ring's pages show the orb: this frame's
            // bar was drawn while it ran (no orb), so the next one draws it
            // (emu-apps' Pages screen kept its divider, 2026-12-06).
            // (Today's orb never waits on an opening: only a page's.)
            if !self.opening_app() && self.ring_page_shown().is_some() && self.orb_shown() {
                self.dirty(SOFTKEYS);
            }
        }
        self.shown_at ^= 1;
        self.shown_n = n;
    }

    /// The look's setting as chosen (the replay scripts put it back).
    #[must_use]
    pub fn appearance(&self) -> rp_weather::settings::Appearance {
        self.wset.appearance
    }

    /// Whether the light look is on: the settings' Light, or Auto between
    /// sunrise and sunset at the place shown (ui.md "Light and dark":
    /// decided both modes, a toggle and a change with the time of day).
    #[must_use]
    pub fn light(&self) -> bool {
        match self.wset.appearance {
            rp_weather::settings::Appearance::Light => true,
            rp_weather::settings::Appearance::Dark => false,
            rp_weather::settings::Appearance::Auto => !self.night(),
        }
    }

    /// The system's one day/night clock (ui.md L3, decided 2026-11-30):
    /// night from sunset to sunrise at the place shown, worked out on the
    /// device. Auto's look keys on it, and so must every other part that
    /// changes by night (the night light's backlight, the wallpaper's
    /// dimming, the radar map through the look), so nothing disagrees
    /// about whether it is night.
    #[must_use]
    pub fn night(&self) -> bool {
        let m = u16::from(self.time.hour) * 60 + u16::from(self.time.minute);
        // Auto's schedule (look sheet item 8, B): the sun at the place
        // shown, or the set times.
        let (light, dark) = self.wset.schedule(self.wx.sun);
        rp_weather::settings::night_at(m, light, dark)
    }

    /// The look on a frame just drawn: in the light look every neutral
    /// colour (glass, bars, text, edges) turned to its light twin (ui.md:
    /// frosted white glass and dark text over the same photo); accents
    /// (the focus blue, rain, the temperature colours) and pictures keep
    /// theirs. One switch for every screen, so none is forgotten in one
    /// look (run, 2026-10-31: Light and Dark changed nothing, R160). The
    /// light style of the screen up: the window's where an app's own
    /// window is under it with its backdrop, the setting elsewhere.
    fn style_now(&self) -> LightStyle {
        if self.windowed() && self.standby.is_none() {
            LightStyle::Window
        } else {
            self.light_style
        }
    }

    fn look(&self, f: &mut Frame) {
        if self.light() {
            let style = self.style_now();
            if matches!(style, LightStyle::Window) {
                // R1181: Weather's own words take the wallpaper glass's
                // deep accents in its window too. The window's paler ones
                // (kept for fills) read 1.6 to 3:1 on the panes at the
                // settings, only the white ring lifting them.
                f.keep_on(
                    0,
                    |art| core::ptr::eq(art.rows, panel_art::ON.rows),
                    rp_app::kit::keep,
                );
                f.map_colors_from(0, |c, text| {
                    look_color(c, text, if text { self.light_style } else { style })
                });
            } else {
                light_pass(f, 0, style);
            }
        }
        // the words on the glass over the wallpaper glow (an app's own
        // window over its backdrop reads without). R900 (2026-12-19, kit
        // 85b19e11's video: Home's System and Games pages, "STATUS",
        // "SOUND", "READY TO PLAY" white on the snow, dark on the
        // mountains): a program drawn on the wallpaper itself, no window
        // under it, glows as the shell's own screens do
        if self.standby.is_some() || self.screen != Screen::Program || !self.windowed() {
            self.glow_pass(f, 0);
        }
    }

    /// The colors drawn from now on through the contrast dial's `step`
    /// (or the original; R629, display-calibration.md): the theme's
    /// colors and every program's, made for the default picture, land on
    /// the chosen curve as the wallpaper and icons do. The whole screen
    /// is drawn again: marked whole, as the dial is under the draw list
    /// (the panels' art takes it as the renderer expands it, R630), never
    /// [`Self::restate`], which draws only where the list differs (R963:
    /// the start-up's dial, set after the first frame, left every panel
    /// not drawn since under the old curve, the Play key 2 steps off).
    pub fn set_dial(&mut self, step: u8, original: bool) {
        let dial = (step != rp_draw::look::DEFAULT_STEP || original)
            .then(|| rp_draw::look::from_default(step, original));
        if dial != self.dial {
            self.dial = dial;
            self.dial_key = dial.map(|_| (step, original));
            self.dirty(Rect::new(0, 0, W, H));
        }
    }

    /// The glow behind the words from command `start` ([`Frame::glow_words`]):
    /// each word's font swapped for its glowing twin (dark under the dark
    /// look's light words, light under the light look's dark ones). Not
    /// the sky's glyphs nor the weather's word shadows (they are the
    /// words' own glow already).
    /// The bar's words and marks from `start` kept light over a desktop
    /// theme's own bars in the light look (R1028: Classic's blue bars read
    /// black words at 3.16:1, lifted only by the white halo; XP and
    /// Windows Mobile drew white words on their blue bars).
    fn desk_bar_ink(&self, f: &mut Frame, start: usize) {
        if self.light() && self.desk_bars_drawn.get() {
            f.map_colors_from(start, |c, _| {
                if c == TEXT || c == DIM || c == EDGE_LIGHT {
                    rp_app::kit::keep(c)
                } else {
                    c
                }
            });
        }
    }

    fn glow_pass(&self, f: &mut Frame, start: usize) {
        // R1010 (2026-12-23, radio kit d91b8edc; R914's probe, run
        // today-0186, read those words back pure black): a dark word's glow
        // is white, and on Today's light glass that ring round thin strokes
        // is what the eye mixed to gray. Today's glass holds its words at
        // 4.5:1 alone at every glass and shade (the shell's contrast test,
        // the sliders' ends and the user's), so its dark words draw crisp,
        // as iOS's light look does. The shell's other screens too since kit
        // 20 (R1181), held by the same test; a program with no window under
        // it keeps the ring. (R1028: Classic's bar words kept white on its
        // blue bars, its home too). (R1197: an app's bar words as they fade
        // out over the switcher have theirs, or it would go in one frame)
        let halo = !self.light()
            || self.screen == Screen::Program
            || self.bar_mix().is_some_and(bar_mix::Mix::old);
        f.glow_words(start, |font, c| {
            core::ptr::eq(font, &sky::SKY)
                || sky::is_clouds(font)
                || self.is_radio_art(font)
                || c == weather_app::SHADOW_LIGHT
                || c == weather_app::SHADOW_DARK
                // (a lit key's word stands on its own shadow)
                || c == keyboard::LIT_SHADOW
                || (!halo && !rp_draw::glows_dark(c))
        });
    }

    /// The dial's pass over every command from `start` (after the look's):
    /// nothing at the default step, so that frame is byte for byte today's.
    /// The glass panels' art, which the renderer expands, takes the map
    /// with the frame ([`Frame::set_dial`], R630).
    fn contrast_pass(&self, f: &mut Frame, start: usize) {
        f.set_dial(self.dial_key);
        if let Some(m) = &self.dial {
            f.map_colors_from(start, |c, _| dial_color(c, m));
        }
    }

    /// The previews' screens without their panels (the mock-ups of panel
    /// designs composite theirs under the words).
    /// The previews' home drawn by `draw` in place of Today's scene, over
    /// the wallpaper and under nothing (it may draw over the bars too): the
    /// Classic desktop's concepts (R180). Host builds only.
    #[cfg(not(target_os = "none"))]
    pub fn preview_home(&mut self, draw: Option<fn(&mut Frame, &rp_app::Ctx)>) {
        self.preview_home = draw;
        self.dirty(Rect::new(0, 0, W, H));
    }

    /// The look sheet's options drawn for the mock-ups (host builds only;
    /// nothing in a device image): [`LOOK_TIMES_SHEET`] opens Weather
    /// settings with Auto's schedule sheet up; [`LOOK_AGE_LINE`] puts item
    /// 9's age under the hero's place whatever its age.
    #[cfg(not(target_os = "none"))]
    pub fn preview_look(&mut self, v: u8) {
        self.look_preview = v;
        if v & LOOK_TIMES_ANY != 0 {
            self.open(Screen::WeatherSettings);
        }
        if v & LOOK_TIMES_PICKER != 0 {
            self.wset.set_times = true;
            self.look_chosen(3);
        }
        // The recorder's previews (R554): its key, a recording running
        // (42 seconds, 1.2 MB so far) and the banner after a stop.
        self.use_recorder(v & (LOOK_REC | LOOK_REC_ON | LOOK_REC_SAVED) != 0);
        self.set_recording((v & LOOK_REC_ON != 0).then_some(recorder::Run {
            ms: 42_000,
            bytes: 1_258_291,
        }));
        self.rec_saved((v & LOOK_REC_SAVED != 0).then_some(recorder::Run {
            ms: 84_000,
            bytes: 2_202_009,
        }));
        if v & LOOK_SHADE != 0 {
            self.set_shade(true);
            if v & LOOK_REC != 0 && v & LOOK_REC_ON == 0 {
                self.rec_key_focus(true);
            }
        }
        self.dirty(Rect::new(0, 0, W, H));
    }

    /// [`Self::preview_look`]'s options: none in a device image, so every
    /// branch on them is dropped there.
    pub(crate) fn look_options(&self) -> u8 {
        #[cfg(not(target_os = "none"))]
        {
            self.look_preview
        }
        #[cfg(target_os = "none")]
        {
            0
        }
    }

    #[cfg(not(target_os = "none"))]
    fn preview_home_scene(&self, f: &mut Frame) {
        let Some(draw) = self.preview_home else {
            return;
        };
        let (fonts, look) = (self.program_fonts(), self.program_look());
        let cx = rp_app::Ctx {
            fonts: &fonts,
            look: &look,
            now: self.program_now(),
            pics: self.app_pics,
            forecast: &self.forecast[..usize::from(self.forecast_n)],
            us: self.region.month_first,
            clock12: self.region.clock12,
            utc_offset: self.utc_offset,
            shapes: &self.lent.shapes,
            clip: &self.lent.clip,
            pim: None,
            ms: self.now,
            levels: self.levels,
            motion: self.system.motion,
        };
        draw(f, &cx);
    }

    /// The previews' Today panels left out (mock-ups composite their own).
    pub fn preview_panels_off(&mut self, off: bool) {
        self.panels_off = off;
        self.dirty(Rect::new(0, 0, W, H));
    }

    /// How a notice shows (R558; the previews draw each for the pick).
    pub fn set_notice_style(&mut self, style: NoticeStyle) {
        self.notice_style = style;
        self.dirty(Rect::new(0, 0, W, H));
    }

    /// Every place a notice of this style can be drawn: what a notice's
    /// start, change or end repaints (R558: a toast is as wide as its
    /// words, so the old one's plate, wider or gone, must go too).
    pub(crate) fn notice_area(&self) -> Rect {
        // (the wallpaper alone has its own, between where the softkeys
        // were: R990, the toast's place repainted left it on screen)
        if self.bare {
            return NOTICE;
        }
        match self.notice_style {
            NoticeStyle::Toast => Rect::new(8, H - 40 - 48, W - 16, 40),
            _ => self.notice_rect(),
        }
    }

    /// Where the notice up now is drawn ([`NoticeStyle`]).
    fn notice_rect(&self) -> Rect {
        match self.notice_style {
            NoticeStyle::Slot => NOTICE,
            NoticeStyle::Toast => {
                let n = self.notice.map_or("", |(n, _)| n);
                let mut words = [0u8; 40];
                let k = self.notice_words(n, &mut words);
                let w = (self.fonts.ui.width(&words[..k]) + 40).min(W - 16);
                Rect::new((W - w) / 2, H - 40 - 48, w, 40)
            }
            NoticeStyle::Bar => Rect::new(0, H - 40, W, 40),
        }
    }

    /// The light look's style (the pick of the three drawn,
    /// 2026-11-01; the previews draw each).
    pub fn set_light_style(&mut self, style: LightStyle) {
        self.light_style = style;
        self.dirty(Rect::new(0, 0, W, H));
    }

    /// What fills an app's window behind it (the previews draw each).
    pub fn set_window_body(&mut self, b: WindowBody) {
        self.window_body = b;
        self.dirty(Rect::new(0, 0, W, H));
    }

    /// The host paints each window's backdrop (design-language.md version
    /// 3, light behind the glass: `rp_app::aurora`) into the renderer's
    /// floor picture: before drawing a frame whose `floor_picture` is set,
    /// it paints [`Self::backdrop_key`]'s if that isn't the one painted.
    pub fn use_backdrops(&mut self, yes: bool) {
        self.backdrops = yes;
        self.dirty(Rect::new(0, 0, W, H));
    }

    /// The backdrop the screen up wants (its colour, look and style, as
    /// Settings > App background has them); `None` where there is no
    /// window (Today, the radar).
    #[must_use]
    pub fn backdrop_key(&self) -> Option<rp_app::aurora::Backdrop> {
        self.floor()?;
        Some(self.system.backdrop_for(self.window_tint()?, self.light()))
    }

    /// The backdrop the thing under the stylus or the focus would open a
    /// window on, while no window is up: the host paints it ahead, in
    /// slices, so the frame that opens the window doesn't (R547: painted
    /// in that frame it was 37 of its 37.4 ms, over the 33 ms a frame may
    /// take). The web's "preload on touch-down" on a device where the
    /// stylus is down ~150 ms before it lifts. A guess: a stroke that
    /// ends elsewhere leaves a picture nobody reads, and the open paints
    /// its own as before. With nothing pressed or focused, Weather's (the
    /// likeliest, R777). With an app up, only a press on another app's row
    /// in the Start menu names one (R823: each open from the menu over an
    /// app waited 118 ms on the X51v, its whole painting): the host then
    /// paints only while the app up needs no frame. With the switcher up,
    /// the front card's. `None` when what is pressed or focused opens none
    /// known here (a ring page's tint is its own: painted at its open).
    #[must_use]
    pub fn backdrop_ahead(&self) -> Option<rp_app::aurora::Backdrop> {
        use rp_app::kit::tint;
        let menu = matches!(self.pressed, Some(Target::Menu(_)));
        if self.screen != Screen::Today && !menu || self.has_desk() || self.stroke_moved {
            return None;
        }
        // Each app's accent, in `rp_app::system::APPS`' order (Settings
        // wears Weather's; the pages have their own each).
        const APP_TINTS: [Argb; 6] = [
            tint::CALENDAR,
            tint::CONTACTS,
            tint::TASKS,
            tint::NOTES,
            tint::CALCULATOR,
            tint::WEATHER,
        ];
        let app = |n: u8| match n {
            rp_app::system::MUSIC => Some(tint::CONTACTS),
            rp_app::system::VIDEOS => Some(tint::NOTES),
            rp_app::system::LEGACYSYNC => Some(rp_app::kit::IDENTITY[2]),
            rp_app::system::FILES | rp_app::system::INSTALLER => Some(tint::FILES),
            n => APP_TINTS.get(usize::from(n)).copied(),
        };
        if let Some(n) = self.switcher().and_then(|s| s.front_app()) {
            return app(n).map(|t| self.system.backdrop_for(t, self.light()));
        }
        // (R777) nothing pressed or focused: Weather's, the likeliest open
        // from Today (the hero is its largest target, Weather the default
        // home): the motion replay's Weather opening painted 111 of its
        // ~186 ms in its first frame, the press's ~150 ms of slices too few.
        // Painted in the idle passes, so a frame never waits on it; a
        // press elsewhere names its own as before.
        let Some(pressed) = self.pressed.or(self.focus) else {
            return Some(self.system.backdrop_for(tint::WEATHER, self.light()));
        };
        let tint = match pressed {
            Target::Hero | Target::Day(_) => Some(tint::WEATHER),
            Target::Agenda if self.today_card() == rp_app::system::TodayCard::Wireless => None,
            Target::Agenda | Target::SoftLeft if self.programs => app(0),
            Target::TasksLine if self.programs => app(2),
            Target::Quick(0) if self.programs => app(3),
            Target::Menu(i) if self.programs => {
                rp_app::system::app(self.menu_label(i).as_bytes()).and_then(app)
            }
            _ => None,
        }?;
        Some(self.system.backdrop_for(tint, self.light()))
    }

    /// The stroke under way has moved past the tap's slop: a drag, which
    /// opens no window (R777: the host paints no backdrop ahead under it,
    /// its slices then only delay the drag's frames).
    #[must_use]
    pub fn stroke_moved(&self) -> bool {
        self.stroke_moved
    }

    /// The wallpaper's leading hue (`rp_app::system::leading_hue`), told
    /// by the host whenever it loads a wallpaper: the apps' backgrounds
    /// follow it where they match the wallpaper, and the open program is
    /// told; and its darkest and lightest spots, which the glass is
    /// thickened for ([`glass::enough`], R901).
    pub fn set_wall(&mut self, (hue, shades): (u8, (u8, u8))) {
        if self.system.wall_hue != hue || self.wall != shades {
            self.system.wall_hue = hue;
            self.wall = shades;
            self.glass_set();
            self.tell_program_system();
            self.dirty(Rect::new(0, 0, W, H));
        }
    }

    /// The tint of the window up: the app's accent, Weather's sky.
    fn window_tint(&self) -> Option<Argb> {
        match self.screen {
            Screen::Today => None,
            Screen::Program => self.program.borrow().as_ref().and_then(|p| p.accent()),
            _ => Some(rp_app::kit::tint::WEATHER),
        }
    }

    /// An app's bars drawn solid in the light look (the dark look's are
    /// opaque already; the light look's pass would make them glass).
    fn solid_bars(&self) -> bool {
        (self.floor().is_some() || self.radar_window().is_some()) && self.light()
    }

    /// The open app's window body for the renderer (`set_floor` on
    /// both): its area and its row's left and right colours, opaque, in
    /// the look chosen; `None` off an app (the wallpaper). The renderer
    /// puts it wherever it would read the wallpaper, so the program's glass
    /// blends over the window, not the photo, at no cost per frame.
    #[must_use]
    pub fn floor(&self) -> Option<(Rect, Argb, Argb)> {
        // Weather full screen too (2026-11-14), but not over the radar (its
        // map is the backdrop). While it opens out of Today, inside
        // Reveal's window only (the Today screen round it): the app as the
        // device's picture of it has it (R469).
        let weather = self.screen != Screen::Today && self.screen != Screen::Program;
        if self.screen == Screen::Today || weather && self.backdrop().is_some() {
            return None;
        }
        // The wallpaper picker: the wallpaper itself behind its glass.
        if self.screen == Screen::Program
            && self
                .program
                .borrow()
                .as_ref()
                .is_some_and(|p| p.over_wallpaper())
        {
            return None;
        }
        let light = self.light();
        let (left, right) = if light { BODY_LIGHT } else { BODY_DARK };
        let (left, right) = match self.window_body {
            WindowBody::Solid => (left, left),
            WindowBody::Aero => (left, right),
            WindowBody::Tinted => {
                let tint = self.window_tint().unwrap_or(left);
                let k = if light { 6 } else { 10 };
                (mix(left, tint, k, 100), mix(right, tint, k, 100))
            }
        };
        // The whole screen (the light look's glass bars too; an opening
        // app is drawn whole into its layer).
        // (On the planes Reveal's window is the frame's damage, the floor
        // the whole screen, so it never changes as the window grows.)
        let r = self
            .reveal_window()
            .filter(|_| !self.planes)
            .unwrap_or(Rect::new(0, 0, W, H));
        Some((r, left, right))
    }

    /// A bar over the wallpaper (Today's title bar and soft keys): the
    /// one glass's colour at the settings in the look, kept from the light
    /// look's pass (it is that look's colour already).
    fn bar_glass(&self) -> Argb {
        rp_app::kit::keep(panel::bar(self.glass, self.light()))
    }

    fn glass(&self, f: &mut Frame, r: Rect, left: Argb, right: Argb) {
        if self.panels_off {
            return;
        }
        // Every box the same glass (2026-11-01): the tints once
        // passed here belonged to the flat look before it.
        let _ = (left, right);
        self.card(f, r);
    }

    /// Whether the screen up is in its own window over a backdrop the
    /// host paints (design-language.md version 3).
    pub(crate) fn windowed(&self) -> bool {
        // (The radar's window is painted round its map: no floor.)
        self.backdrops && (self.floor().is_some() || self.backdrop().is_some())
    }

    /// A glass card in the look: the window's thin glass in a window, the
    /// wallpaper's elsewhere (one place decides, for every shell screen).
    pub(crate) fn card(&self, f: &mut Frame, r: Rect) {
        if self.windowed() {
            panel::draw_window(f, r, self.glass, self.light());
        } else {
            panel::draw(f, r, self.glass, self.light());
        }
    }

    fn centred(
        &self,
        f: &mut Frame,
        r: Rect,
        baseline: u16,
        font: &'static Font,
        color: Argb,
        text: &[u8],
    ) {
        let w = font.width(text);
        let x = r.x + r.w.saturating_sub(w) / 2;
        f.text(x, baseline, font, color, text);
    }

    /// A pressed button's solid fill, drawn under its label (every button
    /// but the weather card, which darkens).
    fn press_under(&self, f: &mut Frame, t: Target) {
        if self.pressed == Some(t) {
            let r = self.rect_of(t);
            let foot = matches!(t, Target::Keys | Target::SoftLeft | Target::SoftRight);
            if foot && self.light() && self.desk_bars_drawn.get() {
                // (on Classic's blue bar the bar's own blue, darker, as the
                // picks are drawn: the solid fill came out gray)
                f.push(Cmd::Tint {
                    r,
                    color: rp_app::kit::keep(0x6000_0000),
                });
                return;
            }
            // (over what lies there, never in its place: the light look
            // turns the slate to glass, and a fill of that showed the
            // wallpaper through the bar, the see-through press the user
            // refused on 2026-10-31; the dark look's is solid either way)
            f.push(Cmd::Tint {
                r,
                color: PRESSED_UNDER,
            });
        }
    }

    fn decorate(&self, f: &mut Frame, t: Target) {
        let r = self.rect_of(t);
        // The weather card opens the app: pressed, its glass darkens
        // (`today_scene`; a pale fill over its glass read as the screen
        // flashing white, the photo 2026-10-30, and a dark one replaced the
        // card, words and picture, with the wallpaper, the video
        // 2026-11-01). Every other button's press is solid, under its label
        // (`press_under`).
        if self.focus == Some(t) {
            f.push(Cmd::Outline { r, color: FOCUS });
            f.push(Cmd::Outline {
                r: Rect::new(
                    r.x + 1,
                    r.y + 1,
                    r.w.saturating_sub(2),
                    r.h.saturating_sub(2),
                ),
                color: FOCUS,
            });
        }
    }

    fn align_scene(&self, f: &mut Frame, a: &align::Align) {
        let (ui, label) = (self.fonts.ui, self.fonts.label);
        let all = Rect::new(0, 0, W, H);
        f.push(Cmd::Fill {
            r: all,
            color: ALIGN_BACK,
        });
        self.centred(f, all, 150, label, TEXT, b"ALIGN SCREEN");
        let (line1, line2): (&[u8], &[u8]) = match a.stage() {
            align::Stage::Target(_) => (
                b"Touch the center of the target",
                b"and hold until it turns green.",
            ),
            align::Stage::Check(_) => (b"Now touch the dot to check.", b""),
        };
        self.centred(f, all, 200, ui, TEXT, line1);
        self.centred(f, all, 226, ui, TEXT, line2);
        let mut buf = [0u8; 32];
        if let align::Stage::Target(i) = a.stage() {
            let n = b'1' + i;
            let s = b"Point 0 of 5";
            buf[..s.len()].copy_from_slice(s);
            buf[6] = n;
            self.centred(f, all, 262, ui, DIM, &buf[..s.len()]);
        }
        if let Some(note) = a.note() {
            self.centred(f, all, 400, ui, FOCUS, note.as_bytes());
        }
        self.centred(f, all, 610, ui, DIM, b"Home: leave without changing");
        let (x, y) = a.target();
        let color = if a.held() { HELD } else { TEXT };
        match a.stage() {
            align::Stage::Target(_) => {
                // A crosshair: the centre is the point.
                f.push(Cmd::Tint {
                    r: Rect::new(x - 14, y - 1, 29, 3),
                    color,
                });
                f.push(Cmd::Tint {
                    r: Rect::new(x - 1, y - 14, 3, 29),
                    color,
                });
                f.push(Cmd::Outline {
                    r: Rect::new(x - 8, y - 8, 17, 17),
                    color,
                });
            }
            align::Stage::Check(_) => {
                f.push(Cmd::Fill {
                    r: Rect::new(x - 4, y - 4, 9, 9),
                    color,
                });
            }
        }
    }

    fn scene(&self, f: &mut Frame) {
        if self.standby.is_some() {
            self.standby_scene(f);
            return;
        }
        if let Some(a) = &self.align {
            self.align_scene(f, a);
            return;
        }
        if self.bare {
            // Nothing over the wallpaper but the depth's notice, for its
            // two seconds.
            if let Some(n) = self.notice() {
                f.push(Cmd::Tint {
                    r: NOTICE,
                    color: NOTICE_BACK,
                });
                let mut words = [0u8; 40];
                let k = self.notice_words(n, &mut words);
                self.centred(f, NOTICE, H - 14, self.fonts.ui, TEXT, &words[..k]);
            }
            return;
        }
        let ui = self.fonts.ui;
        if self.light() && self.light_style == LightStyle::Washed {
            f.push(Cmd::Tint {
                r: Rect::new(0, 0, W, H),
                color: WASH,
            });
        }

        // Title bar (the agreed mix mock-up's, Windows Mobile's layout): a
        // boxed Start, the app's name, the status and time, and ok (back)
        // in an app.
        // (the switcher's card near the app's window: that app's bar still,
        // on its way to the switcher's)
        let mix = self.bar_mix();
        let old = mix.filter(|m| m.old());
        let app = self.screen != Screen::Today || old.is_some();
        let (left, right) = self.bar_back(
            mix,
            self.screen != Screen::Today,
            APP_TITLE_LIGHT,
            (APP_TITLE_LEFT, APP_TITLE_RIGHT),
        );
        // A desktop program's glass under both bars (C3), else the
        // shell's.
        let desk_bars = self.desk_bars(f);
        self.desk_bars_drawn.set(desk_bars);
        let bar_ink = f.len();
        if !desk_bars {
            f.push(Cmd::HGradient {
                r: TITLE,
                left,
                right,
            });
        }
        self.press_under(f, Target::Start);
        f.push(Cmd::Outline {
            r: START_BOX,
            color: EDGE_LIGHT,
        });
        // The pick D (R127), until the OS has its logo (R1218).
        if !self.start_bare {
            f.push(Cmd::Image {
                x: START_BOX.x + 4,
                y: START_BOX.y + 2,
                img: &start_art::MARK,
            });
        }
        f.text(START_BOX.x + 33, 25, ui, TEXT, b"Start");
        self.decorate(f, Target::Start);
        let words = f.len();
        if app && self.shows_ok() {
            self.press_under(f, Target::Ok);
            f.push(Cmd::Outline {
                r: OK_BOX,
                color: EDGE_LIGHT,
            });
            keyboard::centre_in(f, OK_BOX, ui, TEXT, b"ok");
            self.decorate(f, Target::Ok);
        }
        let caption = self.shows_caption() || old.is_some();
        if caption {
            self.draw_caption(f);
        }
        let right = if self.shows_ok() {
            OK_BOX.x - 10
        } else if caption {
            // (6: a long title beside a Bluetooth device's status fits)
            CAPTION_MIN.x - 6
        } else {
            W - 10
        };
        let hm = self.region.time(self.time.hour, self.time.minute, true);
        let w = ui.width(hm.as_bytes());
        f.text(right - w, 25, ui, TEXT, hm.as_bytes());
        // Battery: an outline, filled to its level once read (R707); on
        // the dock's power the fill in the focus blue.
        let bx = right - w - 44;
        let edge = if self.battery.is_some() { TEXT } else { DIM };
        f.push(Cmd::Outline {
            r: Rect::new(bx, 12, 28, 13),
            color: edge,
        });
        f.push(Cmd::Tint {
            r: Rect::new(bx + 28, 16, 3, 5),
            color: edge,
        });
        if let Some(b) = self.battery {
            let lv = b.level.min(100);
            let fw = (24 * u16::from(lv)).div_ceil(100).max(1);
            let color = if b.docked {
                FOCUS
            } else if lv <= BATTERY_LOW {
                0xFFD0_3A2A
            } else {
                TEXT
            };
            // (ink over the bar's glass: a fill of TEXT is light glass in the
            // light look, the wallpaper showing through the level, R755)
            f.push(Cmd::Tint {
                r: Rect::new(bx + 2, 14, fw, 9),
                color,
            });
        }
        // Online through the dock: a ring with a dot (only when it is).
        let mut lx = bx;
        if self.dock {
            lx = bx - 26;
            let c = Rect::new(bx - 26, 11, 15, 15);
            f.push(Cmd::Outline { r: c, color: TEXT });
            f.push(Cmd::Tint {
                r: Rect::new(c.x + 5, c.y + 5, 5, 5),
                color: TEXT,
            });
        }
        // Bluetooth on (Windows Mobile's BTTray): its rune, dim while on
        // with nothing connected; with a device, in full ink and a dot at
        // each side (a shape, as Android's: the light look inks both the
        // same).
        let rune =
            (!matches!(self.radios.bt, rp_app::radio::BtNow::Off)).then(|| lx - 8 - marks::RUNE_W);
        self.radio_key_drawn(f, rune);
        let lx = match self.radios.bt {
            rp_app::radio::BtNow::Off => lx,
            rp_app::radio::BtNow::On => bt_rune(f, lx - 8 - marks::RUNE_W, DIM, false),
            rp_app::radio::BtNow::Connected { .. } => {
                bt_rune(f, lx - 8 - marks::RUNE_W, TEXT, true)
            }
        };
        // The speaker (R778), then a recording running (R554's previews).
        let lx = self.volume_icon(f, lx - 8) + 8;
        self.status_left.set(lx - 4);
        if app {
            // the title after the status, in the room it leaves: a long one
            // beside the minimize, X and a Bluetooth device's status ends in
            // dots rather than under the icons
            let x = START_BOX.x + START_BOX.w + 16;
            let room = (lx - 4).saturating_sub(x + 8);
            let title = old.map_or_else(|| self.title(), |m| self.kept_words(m.app).0);
            title_fitted(f, x, ui, title.as_bytes(), room);
        }
        self.rec_bar(f, lx - 10);
        self.bar_runs
            .set([(words as u16, f.len() as u16), (0, 0), (0, 0), (0, 0)]);
        // The D-pad's focus on the bar (R555: Enter opens the shade) and
        // on its speaker (R778).
        self.decorate(f, Target::Bar);
        self.decorate(f, Target::Volume);
        self.decorate(f, Target::Radios);
        self.desk_bar_ink(f, bar_ink);

        // On the planes too (R470): screen 0 draws the app's part inside
        // the window, Today kept round it.
        let reveal = self.reveal_window();
        // A chart open: what is under its sheet isn't drawn (its pictures
        // would take the 2D engine's cache from the chart's).
        if self.chart.is_some() {
            f.clip(Some(Rect::new(0, 36, W, chart::SHEET.y - 36)));
        }
        if self.lock.is_some() {
            self.lock_scene(f);
        } else {
            match self.screen {
                // (The previews' home is drawn after the look's pass: frame.)
                #[cfg(not(target_os = "none"))]
                Screen::Today if self.preview_home.is_some() => {}
                // (A desktop program's home is drawn after the look's pass:
                // frame.)
                Screen::Today if self.has_desk() => {}
                // (Under the switcher's stage none of it shows: kit 21 on
                // the X51v spent 42 ms of the first frame drawing it.)
                Screen::Today if self.switch.is_some() => {}
                Screen::Today => self.today_scene(f),
                Screen::Weather => {
                    // Reveal on the 2D renderer: the app inside the opening
                    // window over the wallpaper. On the X51v's plane path the
                    // window shows the app's picture over the Today screen
                    // (sheet weather-gpu-movement.md); the preview composes
                    // that look from these frames.
                    if reveal.is_some() {
                        f.clip(reveal);
                    }
                    self.weather_scene(f, reveal);
                    if self.place_menu {
                        f.clip(None);
                        self.place_menu_scene(f);
                    }
                    if self.weather_menu {
                        f.clip(None);
                        self.weather_menu_scene(f);
                    }
                }
                Screen::WeatherSettings | Screen::WeatherPlaces | Screen::WeatherFrom => {
                    self.settings_scene(f);
                }
                Screen::AddPlace => self.add_place_scene(f),
                Screen::KeyEntry => self.key_scene(f),
                Screen::Station => self.station_scene(f),
                Screen::Alert => self.alert_scene(f),
                Screen::WeatherAbout => self.weather_about_scene(f),
                Screen::Program => self.program_scene(f),
            }
        }
        if self.chart.is_some() {
            f.clip(None);
        }
        // A row of 10 Day or a day's chip focused.
        if self.lock.is_none()
            && let Some(t @ (Target::DayRow(_) | Target::Chip(_))) = self.focus
        {
            self.decorate(f, t);
        }
        // A reading pressed or focused, then the chart's sheet over all.
        for i in 0..8 {
            if self.lock.is_none() && self.reading_shown(i) {
                self.decorate(f, Target::Reading(i));
            }
        }
        if let Some(c) = self.chart
            && self.lock.is_none()
        {
            self.chart_scene(f, c);
        }

        // Softkeys and the notice between them.
        let keys_ink = f.len();
        self.softkey_bar(
            f,
            old.map_or_else(|| self.softkeys(), |m| self.kept_words(m.app).1),
        );
        self.desk_bar_ink(f, keys_ink);
        if reveal.is_some() {
            f.clip(None);
        }
        // Over an app the overlays are drawn after its content
        // ([`Self::frame`]): the app's own window would cover them
        // (2026-11-14). Over a desktop's home too (R1027, the photo of
        // 2026-12-23: Classic's home, drawn after, covered the drop-down):
        // [`Self::frame`] draws them after it.
        let over = self.screen == Screen::Program || self.desk_home();
        if !over || self.standby.is_some() {
            self.notice_scene(f);
        }
        if !over {
            self.overlays(f);
        }
    }

    /// The notice up now, over the page (an app's own is drawn after the
    /// bars: Calendar's tabs lay over the note's words, R843).
    fn notice_scene(&self, f: &mut Frame) {
        let ui = self.fonts.ui;
        if let Some(n) = self.notice() {
            let mut words = [0u8; 40];
            let k = self.notice_words(n, &mut words);
            let words = &words[..k];
            match self.notice_style {
                NoticeStyle::Slot => self.centred(f, NOTICE, H - 14, ui, FOCUS, words),
                // A glass plate the width of its words over the bar's top
                // edge, the bar under it untouched.
                NoticeStyle::Toast => {
                    let r = self.notice_rect();
                    // (a sheet, on its own ground: thin glass alone let
                    // Calendar's tabs read through the words, R843)
                    panel::draw_sheet(f, r, self.glass, self.light());
                    self.centred(f, r, r.y + 27, ui, TEXT, words);
                }
                // The whole bar a glass plate for its two seconds.
                NoticeStyle::Bar => {
                    let r = self.notice_rect();
                    self.glass(f, r, GLASS_LEFT, GLASS_RIGHT);
                    self.centred(f, r, H - 14, ui, TEXT, words);
                }
            }
        }
    }

    /// Whether anything [`Self::overlays`] draws is up, Classic's own Start
    /// menu too. A page on its layer is drawn over the 2D frame, so the
    /// Weather page leaves its layer while one is ([`Self::layer_tab`]).
    /// R976 (2026-12-22, photo at 11:51: the Wireless card's tiles crossed
    /// by Now's temperature panel): the layer's own list had missed the
    /// Wireless card and the recording's banner. One list now, kept beside
    /// what draws them.
    pub(crate) fn overlay_up(&self) -> bool {
        self.menu_open
            || self.desk_start
            || self.shade
            || self.volume_open()
            || self.radio_map_open()
            || self.reminder_shown()
            || self.wl_card_up()
            || self.rec_banner_up()
            || self.delete_up()
            || self.headset_note_up()
    }

    /// What goes over whatever is up: a reminder's banner (the
    /// notification centre's, docs/design/calendar-rule0.md) and the Start
    /// menu over everything. Each one is also in [`Self::overlay_up`].
    fn overlays(&self, f: &mut Frame) {
        // (No banner, card or menu over the lock's pad: it is modal. An
        // alarm ringing alone is seen and answered there: the pick A,
        // 2026-12-26, R1182.)
        if self.lock.is_some() {
            if self.alarm_up() {
                self.banner_scene(f);
            }
            return;
        }
        let ui = self.fonts.ui;
        self.delete_scene(f);
        self.banner_scene(f);
        self.headset_note_scene(f);
        self.rec_banner(f);
        // The Wireless button's card over both (R724).
        self.wl_card_scene(f);
        // The shade over the banner (R448).
        self.shade_scene(f);
        self.volume_scene(f);
        self.radio_map_scene(f);
        if self.menu_open {
            let r = self.menu_rect();
            self.glass(f, r, MENU_LEFT, MENU_RIGHT);
            for i in 0..self.menu_len() {
                let e = Self::menu_entry(i);
                self.press_under(f, Target::Menu(i));
                f.text(e.x + 16, e.y + 24, ui, TEXT, self.menu_label(i).as_bytes());
                self.decorate(f, Target::Menu(i));
            }
        }
    }

    /// Today's calendar panel from the store ([`today_feed`]), in the T1
    /// layout (today-screen-plan.md): "TODAY" and up to two rows of a time
    /// and a title; what is left of today first, all day first, then
    /// tomorrow's in the room they leave; on the top right the tasks line,
    /// "3 TASKS DUE · 1 LATE". A tap on the panel opens Calendar, on the
    /// tasks line Tasks.
    fn calendar_panel(&self, f: &mut Frame) {
        let (ui, label) = (self.fonts.ui, self.fonts.label);
        let (p, line) = (CALENDAR_PANEL, TASKS_LINE);
        let now = self.program_now();
        let feed = {
            let mut feed = self.feed.borrow_mut();
            let store = self.lent.store.try_borrow().ok();
            feed.update(
                store.as_ref().and_then(|s| s.as_ref()),
                now.day,
                now.minute,
                self.utc_offset,
            );
            *feed
        };
        if self.pressed == Some(Target::Agenda) && !self.panels_off {
            panel::draw_pressed(f, p, self.glass, self.light());
        } else {
            self.glass(f, p, GLASS_LEFT, GLASS_RIGHT);
        }
        let all = &feed.rows[..usize::from(feed.n)];
        let rows = &all[..all.len().min(2)];
        let more =
            u16::from(feed.more) + all[rows.len()..].iter().filter(|r| !r.tomorrow).count() as u16;
        let head: &[u8] = if !rows.is_empty() && rows.iter().all(|r| r.tomorrow) {
            b"TOMORROW"
        } else {
            b"TODAY"
        };
        f.text(p.x + 16, p.y + 28, label, DIM, head);
        // The tasks line, right-aligned: the count due, then the late ones
        // in the late colour (the words say it too: colour never alone).
        // (The pick A of three drawn, 2026-11-23, R374: the panel keeps
        // both appointment rows.)
        if feed.ready {
            self.press_under(f, Target::TasksLine);
            let mut due = Line::new();
            if feed.due == 0 {
                due = due.push(b"NO TASKS DUE");
            } else {
                due = due.num(i32::from(feed.due)).push(if feed.due == 1 {
                    b" TASK DUE"
                } else {
                    b" TASKS DUE"
                });
            }
            let late = if feed.late > 0 {
                Line::new()
                    .push(b"  \x80  ")
                    .num(i32::from(feed.late))
                    .push(b" LATE")
            } else {
                Line::new()
            };
            let right = line.x + line.w - 10;
            let lw = label.width(late.as_bytes());
            let dw = label.width(due.as_bytes());
            let x = right - lw - dw;
            f.text(x, p.y + 28, label, DIM, due.as_bytes());
            // a red that reads on any wallpaper (the pick A, 2026-12-26:
            // LATE itself was 4.2:1 here in the light look and 4:1 in the
            // dark; R1173)
            let red = if self.light() {
                rp_app::kit::keep(0xFF34_0A08)
            } else {
                rp_app::kit::dark_word(rp_app::kit::LATE)
            };
            f.text(x + dw, p.y + 28, label, red, late.as_bytes());
            self.decorate(f, Target::TasksLine);
        }
        // The rows: a time (or "All day", or "Tomorrow" beside today's)
        // and the title, cut to the panel.
        let mixed = rows.iter().any(|r| !r.tomorrow);
        for (k, r) in rows.iter().enumerate() {
            let y = p.y + 58 + k as u16 * 28;
            let when = match r.at {
                _ if r.tomorrow && mixed => Line::new().push(b"Tomorrow"),
                Some(m) => self.region.time((m / 60) as u8, (m % 60) as u8, true),
                None => Line::new().push(b"All day"),
            };
            f.text(p.x + 16, y, ui, DIM, when.as_bytes());
            let mut room = p.w - 112 - 16;
            // "+2" after the last row: today's that did not fit.
            if k + 1 == rows.len() && more > 0 {
                let more = Line::new().push(b"+").num(i32::from(more));
                let mw = ui.width(more.as_bytes());
                f.text(p.x + p.w - 16 - mw, y, ui, DIM, more.as_bytes());
                room -= mw + 12;
            }
            rp_app::kit::fitted(f, p.x + 112, y, ui, TEXT, r.title(), room);
        }
        if rows.is_empty() {
            let words: &[u8] = if feed.ready {
                b"Nothing more today"
            } else {
                b"Calendar loading"
            };
            f.text(p.x + 16, p.y + 58, ui, DIM, words);
        }
        self.decorate(f, Target::Agenda);
    }

    /// The Today screen under the title bar: the weather hero and the next
    /// five days (from the shell's forecast), the calendar, the quick
    /// buttons.
    fn today_scene(&self, f: &mut Frame) {
        let (ui, label) = (self.fonts.ui, self.fonts.label);
        let (wx, rg) = (&self.wx, &self.region);

        // The weather hero (a tap opens the Weather app), the living sky
        // behind its words and picture.
        if self.pressed == Some(Target::Hero) && !self.panels_off {
            panel::draw_pressed(f, HERO, self.glass, self.light());
        } else {
            self.glass(f, HERO, GLASS_LEFT, GLASS_RIGHT);
        }
        self.sky_scene(f);
        // The card, as the Weather app's Now panel draws it (Reveal opens
        // from one to the other with nothing changing).
        self.weather_card(f, HERO.x, i32::from(HERO.y), 0);
        self.decorate(f, Target::Hero);

        // The next five days: the card, its icon over the card's top edge,
        // the day name and the high and low. Each is a button (the user on
        // the X51v 2026-12-03): pressed, its glass darkens as the hero's
        // does.
        const DAYS: [&[u8]; 7] = [b"MON", b"TUE", b"WED", b"THU", b"FRI", b"SAT", b"SUN"];
        for (i, d) in wx.days[1..=usize::from(DAY_TILES)].iter().enumerate() {
            let t = Target::Day(i as u8);
            let r = day_rect(i as u8);
            if self.pressed == Some(t) && !self.panels_off {
                panel::draw_pressed(f, r, self.glass, self.light());
            } else {
                self.glass(f, r, GLASS_LEFT, GLASS_RIGHT);
            }
            // The icon's 66 px box reaches 30 px above the card (as in the mock-ups).
            if let Some(pic) = self.icons.card[usize::from(Icon::of(d.sky).id() - 1)] {
                f.push(Cmd::Pic {
                    x: r.x + r.w.saturating_sub(pic.w) / 2,
                    y: ((r.y + 36).saturating_sub(66) + 66u16.saturating_sub(pic.h) / 2)
                        .cast_signed(),
                    pic,
                });
            }
            self.centred(
                f,
                r,
                r.y + 44,
                label,
                DIM,
                DAYS[usize::from(d.weekday.min(6))],
            );
            let hl = rg.temp(d.high).push(b" ").push(rg.temp(d.low).as_bytes());
            self.centred(f, r, r.y + r.h - 8, ui, TEXT, hl.as_bytes());
            self.decorate(f, t);
        }

        self.card_slot(f);

        // Quick buttons.
        for (i, name) in QUICK.iter().enumerate() {
            let t = Target::Quick(i as u8);
            let r = self.rect_of(t);
            self.glass(f, r, GLASS_LEFT, GLASS_RIGHT);
            self.press_under(f, t);
            self.centred(f, r, r.y + r.h - 14, ui, TEXT, name.as_bytes());
            self.decorate(f, t);
        }
    }
}

/// Text in capitals (the label font's spaced capitals).
pub(crate) fn upper(s: &str) -> Line {
    let mut l = Line::new();
    for b in s.bytes() {
        l = l.push(&[b.to_ascii_uppercase()]);
    }
    l
}

/// The battery as the OS reads it (R707).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battery {
    /// Its voltage, mV.
    pub mv: u16,
    /// On the dock's power (the battery's current line reads 0).
    pub docked: bool,
    /// Its level, % (the OS's gauge: the voltage corrected for the load,
    /// `rp_drv_battmeter::fuel`).
    pub level: u8,
}

/// At or under this level off the dock's power, the low notice (R707).
pub const BATTERY_LOW: u8 = 10;

/// The low battery's notices, the lowest first: each once a drain, and the
/// lower alone when a drain skips past the higher. (Dell's are three: low,
/// very low and critical; the last of ours is the empty face, R707.)
const BATTERY_WARNINGS: [(u8, &str); 2] = [
    (4, "Battery almost empty"),
    (BATTERY_LOW, "Battery low: dock it"),
];

/// Every notice the shell shows: each must fit the notice's area between
/// the softkeys in the real font (rp-today's test; 2026-10-30: two
/// settings notices ran past it and were left on screen).
pub const NOTICES: [&str; 49] = [
    "40 at most",
    "64 at most",
    "Again: wireless off",
    "Again: wireless on",
    "App stopped: closed",
    "Asking your PC",
    "Battery hot: resting",
    "Battery low: dock it",
    "Battery almost empty",
    "SD card out",
    "SD card is failing",
    "SD card locked",
    "Restart to use card",
    "CF card out",
    "SD card didn't start",
    "SD card back",
    "SD card ready",
    "Battery latch open",
    "Hold is on",
    "Clipboard empty",
    "Keeps one place",
    "Key forgotten",
    "Key kept",
    "Loading icons",
    "No key copied",
    "No spaces",
    "Not connected yet",
    "Not yet: Browser",
    "Not yet: Calendar",
    "Not yet: Documents",
    "Not yet: Edit",
    "Not yet: Files",
    "Not yet: Games",
    "Not yet: Inbox",
    "Not yet: Media",
    "Not yet: Menu",
    "Not yet: Notes",
    "Not yet: Places",
    "Not yet: Programs",
    "Not yet: Reader",
    "Not yet: Record",
    "Not yet: Settings",
    "Not yet: Tasks",
    "Nothing to paste",
    "Pack not on the card",
    "Refreshing",
    "Ten places at most",
    "Wireless off",
    "Wireless on",
];

/// The notice's area's width.
pub const NOTICE_W: u16 = NOTICE.w;

/// "Not yet: <name>" for the entries without a program yet.
fn not_yet(name: &str) -> &'static str {
    match name {
        "Note" | "Notes" => "Not yet: Notes",
        "Record" => "Not yet: Record",
        "Reader" => "Not yet: Reader",
        "Media" => "Not yet: Media",
        "Games" => "Not yet: Games",
        "Calendar" => "Not yet: Calendar",
        "Edit" => "Not yet: Edit",
        "Tasks" => "Not yet: Tasks",
        "Documents" => "Not yet: Documents",
        "File Explorer" => "Not yet: Files",
        "Inbox" => "Not yet: Inbox",
        "Browser" => "Not yet: Browser",
        "Programs" => "Not yet: Programs",
        "Settings" => "Not yet: Settings",
        "Places" => "Not yet: Places",
        "Menu" => "Not yet: Menu",
        _ => "Not yet",
    }
}

/// The months' names (the label font spaces capitals).
const MONTHS: [&[u8]; 12] = [
    b"JANUARY",
    b"FEBRUARY",
    b"MARCH",
    b"APRIL",
    b"MAY",
    b"JUNE",
    b"JULY",
    b"AUGUST",
    b"SEPTEMBER",
    b"OCTOBER",
    b"NOVEMBER",
    b"DECEMBER",
];

/// `MON OCTOBER 13` (`month_first`, the US's order) or `MON 13 OCTOBER`
/// into `buf` (spaced capitals are the label font's job).
pub(crate) fn date_line(buf: &mut [u8; 32], t: Time, month_first: bool) -> &[u8] {
    const DAYS: [&[u8]; 7] = [b"MON", b"TUE", b"WED", b"THU", b"FRI", b"SAT", b"SUN"];
    let day = DAYS[usize::from(t.weekday.min(6))];
    let month = MONTHS[usize::from(t.month.clamp(1, 12) - 1)];
    let d = t.day.clamp(1, 31);
    let digits = [b'0' + d / 10, b'0' + d % 10];
    let dd: &[u8] = if d >= 10 { &digits } else { &digits[1..] };
    let mut n = 0;
    let (a, b) = if month_first {
        (month, dd)
    } else {
        (dd, month)
    };
    for part in [day, b" ", a, b" ", b] {
        buf[n..n + part.len()].copy_from_slice(part);
        n += part.len();
    }
    &buf[..n]
}

#[cfg(test)]
mod covered;
#[cfg(test)]
mod tests;
mod whole;
mod wireless_key;
