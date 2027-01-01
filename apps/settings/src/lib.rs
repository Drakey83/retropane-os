//! Settings (docs/design/os-build.md O3-5): one app holding every applet, grouped as Windows Mobile
//! grouped them (Personal, System, Connections) so people find things, with a find line over them.
//! Built: **Themes & desktop** (the S0 page of classic-desktop.md: Modern or Classic, one tap, at once;
//! the motion chips) and **Wallpaper** (board P of the 2026-10-12 canvas, the pick: the built-in
//! picture, the ten approved from the card's pack, the user's own picture, glass darkness and dim at
//! night) and **App background** (the ten styles of `rp_app::aurora`, "A color for each app", and the
//! one color when they share it: the design of 2026-12-05, docs/research/rule0-deep-dive-2026-12.md
//! section B). Every other applet is listed and says "Not yet" until its work starts (2026-12-04:
//! placeholders are fine for what hasn't started).
//!
//! The program never touches the system's state: it asks for each change
//! ([`Program::change`], checked by the shell) and shows the settings the
//! shell answers with ([`Program::system`]).
//!
//! Iterate, don't imitate (rule 0). Windows Mobile 5's Settings was three
//! tabs of applet icons, each applet its own dialog with OK, its Today
//! wallpaper a file browser and a stretch; Android's is one long list
//! with search; Vista's Personalize page shows the wallpapers as tiles.
//! Ours keeps WM's groups (where people look), adds the find line
//! (Android's best part), shows wallpapers as tiles of the real picture
//! (Vista's) made once on the PC at their exact size, and every page works
//! by the D-pad and the stylus alike on the shared scroll list.

#![no_std]
#![forbid(unsafe_code)]

use rp_app::aurora::{self, Style};
use rp_app::did;
use rp_app::kit::{self, DIM, Focus, Hits, KeyState, TEXT, tint};
use rp_app::scroll::{Answer, List};
use rp_app::system::{
    AppBackground, CONTRAST_DEFAULT, CONTRAST_MAX, Change, Color, Desktop, KeySize,
    LIGHT_LEVEL_WAKE, Light, Motion, Name, Phones, Place, Power, SWATCHES, System, Tone, Wallpaper,
    light_level_at, light_level_next, light_level_place,
};
use rp_app::{
    Argb, Cmd, Ctx, Event, Field, Frame, Key, MARGIN, NetAsk, Pic, Program, Rect, Reply, Text, W,
    WIDE,
};

/// The pages.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    /// Everything in one place (R586, the pick A, 2026-12-07): the find
    /// line, the desktop's heroes, the look and the glass live, motion
    /// and the light look's level, then every applet, grouped.
    Home,
    /// Wallpaper (board P).
    Wallpaper,
    /// The card's pictures, to make one the wallpaper.
    Own,
    /// App background: its style and color.
    Background,
    /// Screen & region: the screen's alignment and the test tools (Start's
    /// three moved here, One Settings).
    Screen,
    /// About: the OS's version and the credits it owes (the kit's About
    /// page, as every app's).
    About,
    /// Today's cards (R665): which cards Today's slot pages through, and
    /// in what order.
    Today,
    /// Sounds & notifications (R781; Windows Mobile 5's Sounds &
    /// Notifications): the volume and mute, which sounds play, and Music's
    /// own sound settings.
    Sounds,
    /// Headphones: how they sound (R740), from Sounds & notifications.
    Headphones,
    /// Brightness & power (R783; Windows Mobile 5's Backlight and Power):
    /// the screen's light, when the clock face takes over on battery and
    /// on the dock, and the battery's charge.
    Power,
    /// Buttons & input (R783; Windows Mobile 5's Buttons): the program
    /// each of the Axim's program buttons opens.
    Buttons,
    /// Owner (R783; Windows Mobile 5's Owner Information): who the device
    /// belongs to, kept in the organiser's store.
    Owner,
    /// Memory & programs (R783; Windows Mobile 5's Memory): the RAM in
    /// use and the card's space.
    Memory,
    /// Clock & alarms (Windows Mobile 5's Clock & Alarms): the time, set
    /// by hand when no PC sets it, the time zone, and the alarms.
    Clock,
}

/// What the OS owes, on its About page: the icons' artist (the
/// permission, 2026-10-17) and the two Bluetooth device lists it reads
/// from the card, by name and licence (their notices beside them in
/// RetroPane/bt).
pub const CREDITS: [&[u8]; 4] = [
    b"Weather icons by VClouds",
    b"Controller list: SDL_GameControllerDB (zlib)",
    b"Bluetooth quirks: Android Open Source Project",
    b"  (Apache 2.0; notices in RetroPane/bt)",
];

/// One applet: its name, the line under it, its group, and its page if
/// it is built (or, for an app's own settings, the place it opens).
struct Applet {
    name: &'static [u8],
    note: &'static [u8],
    group: u8,
    page: Option<Page>,
    opens: Option<Place>,
}

/// The groups' headings (Windows Mobile's tabs; YOUR APPS: every app's
/// own settings, One Settings, the pick A for R586).
const GROUPS: [&[u8]; 4] = [b"PERSONAL", b"SYSTEM", b"CONNECTIONS", b"YOUR APPS"];

/// Every applet (docs/design/core-apps-list.md batches 3, 4 and 7).
const APPLETS: [Applet; 24] = [
    Applet {
        name: b"Wallpaper",
        note: b"Your picture under the glass",
        group: 0,
        page: Some(Page::Wallpaper),
        opens: None,
    },
    Applet {
        name: b"App background",
        note: b"Behind every app",
        group: 0,
        page: Some(Page::Background),
        opens: None,
    },
    Applet {
        name: b"Today's cards",
        note: b"What Today's panel pages through",
        group: 0,
        page: Some(Page::Today),
        opens: None,
    },
    Applet {
        name: b"Buttons & input",
        note: b"The buttons, the keyboard, Start",
        group: 0,
        page: Some(Page::Buttons),
        opens: None,
    },
    Applet {
        name: b"Owner & lock",
        note: b"Who it belongs to",
        group: 0,
        page: Some(Page::Owner),
        opens: None,
    },
    Applet {
        name: b"Sounds & notifications",
        note: b"Volume, headphones, which sounds play",
        group: 0,
        page: Some(Page::Sounds),
        opens: None,
    },
    Applet {
        name: b"Brightness & power",
        note: b"The light, the battery",
        group: 1,
        page: Some(Page::Power),
        opens: None,
    },
    Applet {
        name: b"Clock & alarms",
        note: b"The time, the zone, alarms",
        group: 1,
        page: Some(Page::Clock),
        opens: None,
    },
    Applet {
        name: b"Screen & region",
        note: b"Align screen, units, dates",
        group: 1,
        page: Some(Page::Screen),
        opens: None,
    },
    Applet {
        name: b"Memory & programs",
        note: b"Storage and RAM in use",
        group: 1,
        page: Some(Page::Memory),
        opens: None,
    },
    Applet {
        name: b"About",
        note: b"Version, credits",
        group: 1,
        page: Some(Page::About),
        opens: None,
    },
    Applet {
        name: b"Wi-Fi & connections",
        note: b"Networks, web proxy, the dock",
        group: 2,
        page: None,
        opens: Some(Place::App(rp_app::system::WIRELESS)),
    },
    Applet {
        name: b"Bluetooth",
        note: b"Pairing, services",
        group: 2,
        page: None,
        opens: Some(Place::Bluetooth),
    },
    Applet {
        name: b"LegacySync",
        note: b"Your PC, and what syncs with it",
        group: 2,
        page: None,
        opens: Some(Place::App(rp_app::system::LEGACYSYNC)),
    },
    Applet {
        name: b"Weather",
        note: b"Places, units, the radar",
        group: 3,
        page: None,
        opens: Some(Place::WeatherSettings),
    },
    Applet {
        name: b"Calendar",
        note: b"Alerts for new appointments",
        group: 3,
        page: None,
        opens: Some(Place::AppSettings(0)),
    },
    Applet {
        name: b"Contacts",
        note: b"Birthday reminders, vCard",
        group: 3,
        page: None,
        opens: Some(Place::AppSettings(1)),
    },
    Applet {
        name: b"Tasks",
        note: b"Reminder rings and sound",
        group: 3,
        page: None,
        opens: Some(Place::AppSettings(2)),
    },
    Applet {
        name: b"Notes",
        note: b"Paper for new notes",
        group: 3,
        page: None,
        opens: Some(Place::AppSettings(3)),
    },
    Applet {
        name: b"Calculator",
        note: b"The mode it opens in",
        group: 3,
        page: None,
        opens: Some(Place::AppSettings(4)),
    },
    Applet {
        name: b"Music",
        note: b"Equalizer, volume leveling, buttons",
        group: 3,
        page: None,
        // `rp_app::system::APPS`' Music (R775: every app with settings
        // under YOUR APPS, full-screen-apps.md F6)
        opens: Some(Place::AppSettings(8)),
    },
    Applet {
        name: b"Videos",
        note: b"When a film ends, its controls",
        group: 3,
        page: None,
        opens: Some(Place::AppSettings(rp_app::system::VIDEOS)),
    },
    Applet {
        name: b"LegacySync",
        note: b"When it syncs",
        group: 3,
        page: None,
        opens: Some(Place::AppSettings(rp_app::system::LEGACYSYNC)),
    },
    Applet {
        name: b"File Explorer",
        note: b"Lists, hidden files",
        group: 3,
        page: None,
        opens: Some(Place::AppSettings(rp_app::system::FILES)),
    },
];

/// Every app listed under YOUR APPS: its name and what it opens (R775's
/// conformance check: every full-screen app with settings has one).
pub fn your_apps() -> impl Iterator<Item = (&'static [u8], Place)> {
    APPLETS
        .iter()
        .filter(|a| a.group == 3)
        .filter_map(|a| a.opens.map(|p| (a.name, p)))
}

/// A wallpaper's tile from the card (`xtask/src/wallpacks.rs`: RGB565,
/// two pixels a word, LZ4) into `words` ([`THUMB`]'s width / 2 x height,
/// `Cmd::Pic16`'s rows), through `scratch` (the tile's bytes, kept in the
/// program, never on its stack); `false` if it isn't one. A copy, not a
/// decode: the deflate planes it replaced cost about a second of the
/// X51v's CPU for the eleven (2026-12-08).
pub fn unpack_tile(body: &[u8], scratch: &mut [u8], words: &mut [u32]) -> bool {
    const BYTES: usize = THUMB_BYTES;
    let Some(px) = scratch.get_mut(..BYTES) else {
        return false;
    };
    if words.len() * 4 < BYTES || rp_lz4::decompress(body, px) != Ok(BYTES) {
        return false;
    }
    for (w, b) in words.iter_mut().zip(px.as_chunks::<4>().0) {
        *w = u32::from_le_bytes(*b);
    }
    true
}

/// A row of Security's lock section: its target, its title, the line
/// under it and its value.
type LockRow<'a> = (Hit, &'a [u8], &'a [u8], &'a [u8]);

/// The Wi-Fi row's applet (it opens Wireless; the emulator's happy path
/// taps it), found in [`APPLETS`] by its name when built, so an applet
/// added above it can't move the emulator's tap.
pub const WIFI_APPLET: u8 = applet_named(b"Wi-Fi & connections");
/// The Bluetooth row's applet (Wireless on its Bluetooth page).
pub const BLUETOOTH_APPLET: u8 = applet_named(b"Bluetooth");

/// The applet called `name`'s place in [`APPLETS`] (a build error when
/// none is).
const fn applet_named(name: &[u8]) -> u8 {
    let mut i = 0;
    while i < APPLETS.len() {
        let a = APPLETS[i].name;
        if a.len() == name.len() {
            let mut k = 0;
            while k < a.len() && a[k] == name[k] {
                k += 1;
            }
            if k == a.len() {
                return i as u8;
            }
        }
        i += 1;
    }
    panic!("no applet by that name")
}

/// The wallpapers' names: the built-in one, then the card pack's ten in
/// its order (ui.md "Wallpaper provenance": #4, 5, 7, 18, 23, 29, 37, 39,
/// 42, 45; `cargo xtask os-build` packs them in this order).
pub const WALLPAPERS: [&[u8]; 11] = [
    b"Sunset",
    b"Aurora",
    b"Milky Way",
    b"Electric Peak",
    b"Chimney Rock",
    b"San Rafael",
    b"McDonald Lake",
    b"Morning lake",
    b"Two Medicine",
    b"Twin Lake",
    b"Delong Mountains",
];

/// A wallpaper tile's picture (3:4, the screen's shape), made on the PC
/// at this size (`cargo xtask os-build`: `WPT<n>` on the card).
pub const THUMB: (u16, u16) = kit::THUMB;
/// A tile's picture unpacked: RGB565, two bytes a pixel
/// (`unpack_tile`).
const THUMB_BYTES: usize = THUMB.0 as usize * THUMB.1 as usize * 2;
/// A tile's height: the picture and its name.
const TILE_H: u16 = 176 + 30;
/// The gap between tiles.
const TILE_GAP: u16 = 18;
/// The tiles: the built-in, the pack's ten, the user's own.
const TILES: usize = 12;
/// The card file of tile `n`'s picture (`n` 0 the built-in).
#[must_use]
pub fn thumb_stem(n: usize) -> [u8; 5] {
    if n == 0 {
        *b"WPTBI"
    } else {
        [b'W', b'P', b'T', b'0', b'0' + (n - 1) as u8]
    }
}

/// The card's pictures listed at most.
const OWN_MAX: usize = 16;
/// The card's games listed at most (Memory & programs).
const PORTS_MAX: usize = 12;

/// What a tap can hit.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hit {
    /// An applet row.
    Applet(u8),
    /// Screen & region's tool `n` ([`rp_app::system::TOOL_ALIGN`]...).
    Tool(u8),
    /// Screen & region's REGION row: the shell's region, units and clock.
    Region,
    /// The find line.
    Find,
    /// A desktop's key (0 Modern, 1 Classic).
    Desktop(u8),
    /// A motion chip.
    Motion(u8),
    /// A list motion chip (0 slid by the display, 1 as before: R524).
    Lists(u8),
    /// A look chip (0 Auto, 1 Light, 2 Dark).
    Look(u8),
    /// A wallpaper tile.
    Tile(u8),
    /// The glass's sliders (R560): 0 the shade, 1 the transparency, 2 the
    /// streaks ([`GLASS_ROWS`]).
    Glass(u8),
    /// The dim-at-night switch.
    Dim,
    /// One of the card's pictures.
    OwnFile(u8),
    /// An App background style's tile.
    Style(u8),
    /// The "A color for each app" switch.
    PerApp,
    /// The one color: the wallpaper's.
    Match,
    /// The one color: a swatch.
    Swatch(u8),
    /// The one color: the hue strip.
    Hue,
    /// The App background's lightness slider (R567).
    Lightness,
    /// The light look's level slider (Themes & desktop).
    LightLevel,
    /// The picture's contrast slider, beside the brightness
    /// (display-calibration.md, 2026-10-17).
    Contrast,
    /// The picture's chips: 0 RetroPane's, 1 the original.
    Picture(u8),
    /// Today's cards: place `n`'s switch (R665).
    CardOn(u8),
    /// Today's cards: place `n` moved up.
    CardUp(u8),
    /// Today's cards: place `n` moved down.
    CardDown(u8),
    /// Sounds: the volume's slider (R781).
    Volume,
    /// Sounds: the mute switch.
    Mute,
    /// Sounds: the Headphones page.
    Headphones,
    /// Headphones: choice `n` of [`Phones::NAMES`].
    PhoneSound(u8),
    /// Headphones: the bass (0), treble (1) or 3D sound (2) slider.
    Tone(u8),
    /// Sounds: reminders' chime on or off.
    Reminders,
    /// Sounds: an alarm ringing through mute.
    AlarmsMuted,
    /// Sounds: the OS's own as it starts and stops, on or off (R860).
    StartStop,
    /// Sounds: Music's own sound settings (the equalizer, leveling, the
    /// speaker's tuning).
    MusicSound,
    /// Brightness & power: the clock face's time on battery (R783).
    StandbyBattery,
    /// Brightness & power: the clock face's time on the dock.
    StandbyDock,
    /// Buttons & input: program button `n`'s program (R783).
    Button(u8),
    /// Buttons & input: the on-screen keyboard's size (R1128).
    KeySize(u8),
    /// Buttons & input: the keyboard's other alphabet `n`, on or off.
    Alphabet(u8),
    /// Buttons & input: Start menu entry `n` shown or left out.
    StartEntry(u8),
    /// Clock & alarms: the hand-set time's hour (0), minute (1) or day
    /// (2) stepped up (`true`) or down.
    ClockStep(u8, bool),
    /// Clock & alarms: the hand-set time made the clock's.
    ClockSet,
    /// Clock & alarms: the time zone stepped to the next.
    ClockZone,
    /// Clock & alarms: alarm `n`'s row (opens or closes its settings).
    Alarm(u8),
    /// Clock & alarms: the open alarm turned on or off.
    AlarmOn,
    /// Clock & alarms: the open alarm's hour (0) or minute (1) stepped.
    AlarmStep(u8, bool),
    /// Clock & alarms: the open alarm's weekday `n` (0 Monday) switched.
    AlarmDay(u8),
    /// Clock & alarms: the open alarm taken away.
    AlarmDelete,
    /// Clock & alarms: a new alarm.
    AlarmNew,
    /// Memory & programs: game `n` on the card (a tap asks, a second
    /// takes it away).
    Port(u8),
    /// Owner: field `n` ([`OWNER_FIELDS`]) typed into.
    OwnerField(u8),
    /// Owner & lock: the PIN set or changed (the shell's pad, R784).
    LockPin,
    /// Owner & lock: the idle time before the lock comes up, stepped.
    LockAfter,
    /// Owner & lock: the PIN turned off (asked first).
    LockOff,
    /// Owner & lock: locked now.
    LockNow,
}

/// The style tiles' size, and the room between them.
const STYLE: (u16, u16) = kit::STYLE_TILE;
const STYLE_GAP: u16 = 14;
/// The hue strip: its pieces and each one's width.
const HUE_PIECES: u16 = 30;
const HUE_PIECE: u16 = 11;

/// The settings app.
pub struct Settings {
    sys: System,
    page: Page,
    list: List,
    view: Rect,
    hits: Hits<Hit, 48>,
    /// Every target in the list's own rows (drawn or not): what the D-pad
    /// walks, so a row scrolled out of the window is still one arrow away
    /// (the rule, 2026-12-03).
    nav: Hits<Hit, 48>,
    /// The focus, in the list's rows.
    focus: Focus,
    /// The list's top on the screen at the last draw (rows to screen).
    top: i32,
    /// Changes asked for, oldest first ([`Program::change`] takes them).
    changes: [Option<Change>; 4],
    /// The picker's draft (Cancel drops it).
    draft_wall: Wallpaper,
    draft_own: Option<u16>,
    /// The wallpaper when the picker opened: Cancel puts it back (a tile
    /// changes the wallpaper at once, 2026-12-05).
    was_wall: Wallpaper,
    /// The glass and the night dimming when the picker opened: both
    /// change at once too, and Cancel puts them back.
    was_glass: [u8; 3],
    was_dim: bool,
    /// The picker's own picture is already the wallpaper (made at its tap).
    live_own: bool,
    /// The tile already made the wallpaper (asked at its tap).
    live_wall: Option<Wallpaper>,
    /// The glass's sliders as shown ([`glass_shown`]).
    draft_glass: [u8; 3],
    draft_dim: bool,
    /// The tiles' pictures, when in.
    thumbs: [Option<Pic>; TILES],
    /// The tile whose picture is being asked for; past the last: done.
    thumb_next: u8,
    /// A card question waiting to be taken.
    ask: Option<NetAsk>,
    /// A question is out (its answer not in).
    asking: bool,
    /// The card's pictures: number and name.
    own: [(u16, Text<40>); OWN_MAX],
    own_n: u8,
    own_read: bool,
    /// The glass slider under the pen.
    sliding: bool,
    /// Which glass slider the pen holds.
    slide_k: u8,
    /// The find line's words and whether it is being typed.
    find: Text<24>,
    /// The details ([`OWNER_FIELDS`]; R783), read from the store when
    /// the page first draws, kept as each is typed.
    owner: [Text<40>; 4],
    owner_read: bool,
    /// R784: a PIN kept (read from the shell's record's first bytes each
    /// time the page draws: the shell changes it), and the idle time's
    /// index ([`rp_app::system::LOCK_AFTER_MIN`]), read once.
    lock_after: Option<u8>,
    /// The owner's field being typed into.
    owner_at: Option<u8>,
    /// Clock & alarms: the time being set by hand (day, minute), from
    /// the clock's at the first step.
    clock_hand: Option<(i32, u16)>,
    /// Clock & alarms: the alarm whose settings are open.
    alarm_open: Option<u8>,
    /// The question out ([`NetAsk::what`]): which answer comes back.
    asked: &'static [u8],
    /// Memory & programs: the card's games (the folders in `Ports`),
    /// whether they were read, the one asked about, the one being taken
    /// away and its pieces gone, and why one wasn't.
    ports: [Text<64>; PORTS_MAX],
    ports_n: u8,
    ports_read: bool,
    port_sure: Option<u8>,
    port_going: Option<u8>,
    port_files: u32,
    port_said: Option<&'static [u8]>,
    /// The image's answer to `CARDSPACE` (R783): the card's size and
    /// free bytes, whether that count is whole, the RAM free and in all.
    space: Option<(u64, u64, bool, u32, u32)>,
    typing: bool,
    /// The apps' background when its page opened (Cancel puts it back:
    /// every choice there shows at once).
    was_backdrop: AppBackground,
    /// The style tiles' pictures, and the color and look they were made
    /// in.
    styles: [Option<Pic>; 10],
    styles_for: Option<(Argb, bool, u8)>,
    /// A style tile is still to make (one a frame).
    styles_wait: bool,
    /// The hue strip under the pen.
    hue_sliding: bool,
    /// The lightness slider under the pen.
    lightness_sliding: bool,
    /// The App background drafted under the pen while a hue or lightness
    /// slider is dragged: shown at once (the slider, the chosen style's
    /// tile) and asked for once, at the lift. Asking a step at a time made
    /// the shell paint the whole window's backdrop again for every step,
    /// its frame held (run os-0011: 94-98 ms of painting a step, 0.4-0.66 s
    /// before the screen answered; 2026-12-08).
    drag: Option<AppBackground>,
    /// The chosen style's tile as last made while dragging (its look).
    drag_tile: Option<AppBackground>,
    /// The light level's slider under the pen.
    level_sliding: bool,
    /// Whether the pen is on the contrast slider.
    contrast_sliding: bool,
    /// Whether the pen is on the Sounds page's volume slider (R781).
    volume_sliding: bool,
    /// The Headphones page's slider under the pen.
    tone_sliding: Option<u8>,
    /// The scratch a tile's planes are unpacked into.
    thumb_buf: [u8; THUMB_BYTES],
}

/// Every field's start (`rp_hal_mem::in_place!` in the program, the plain
/// literal on the PC).
macro_rules! settings_start {
    ($today:expr, $sys:expr, $($how:tt)*) => {
        rp_hal_mem::in_place!($($how)* Settings {
            sys: $sys,
            page: Page::Home,
            list: List::new(),
            view: HOME_VIEW,
            hits: Hits::new(),
            nav: Hits::new(),
            focus: Focus::default(),
            top: 0,
            changes: [None; 4],
            draft_wall: $sys.wallpaper,
            draft_own: None,
            was_wall: $sys.wallpaper,
            was_glass: glass_shown(&$sys),
            was_dim: $sys.dim_at_night,
            live_own: false,
            live_wall: None,
            draft_glass: glass_shown(&$sys),
            draft_dim: $sys.dim_at_night,
            thumbs: [None; TILES],
            thumb_next: 0,
            ask: None,
            asking: false,
            own: [(0, Text::EMPTY); OWN_MAX],
            own_n: 0,
            own_read: false,
            sliding: false,
            slide_k: 0,
            find: Text::EMPTY,
            owner: [Text::EMPTY; 4],
            owner_read: false,
            lock_after: None,
            owner_at: None,
            clock_hand: None,
            alarm_open: None,
            asked: b"",
            ports: [Text::EMPTY; PORTS_MAX],
            ports_n: 0,
            ports_read: false,
            port_sure: None,
            port_going: None,
            port_files: 0,
            port_said: None,
            space: None,
            typing: false,
            was_backdrop: $sys.backdrop,
            styles: [None; 10],
            styles_for: None,
            styles_wait: false,
            hue_sliding: false,
            lightness_sliding: false,
            drag: None,
            drag_tile: None,
            level_sliding: false,
            contrast_sliding: false,
            volume_sliding: false,
            tone_sliding: None,
            thumb_buf: @each 0,
        })
    };
}

/// The home page's list window: under the title band.
const HOME_VIEW: Rect = Rect::new(0, 112, W, 600 - 112);
/// A sub-page's window: under its title band.
const PAGE_VIEW: Rect = Rect::new(0, 112, W, 600 - 112);

impl Settings {
    /// Settings opened on `today` with the system's settings `sys`.
    #[must_use]
    pub fn new(today: i32, sys: System) -> Self {
        let _ = today;
        settings_start!(today, sys, value)
    }

    /// [`Settings::new`] made straight into `slot` (its 70 KB scratch
    /// never on the stack). An opening for Wallpaper's intent opens on
    /// its page.
    pub fn new_in(
        slot: &mut core::mem::MaybeUninit<Self>,
        today: i32,
        sys: System,
        intent: u8,
    ) -> &mut Self {
        let _ = today;
        let s = settings_start!(today, sys, slot,);
        if intent == rp_app::INTENT_WALLPAPER {
            s.go(Page::Wallpaper);
        }
        // the title bar's volume sheet's SETTINGS (R781)
        if intent == rp_app::INTENT_SOUNDS {
            s.go(Page::Sounds);
        }
        if intent == rp_app::INTENT_CLOCK {
            s.go(Page::Clock);
        }
        s
    }

    /// Settings opened on page `p` (the previews').
    #[must_use]
    pub fn at(today: i32, sys: System, p: Page) -> Self {
        let mut s = Self::new(today, sys);
        s.go(p);
        s
    }

    /// The page up.
    #[must_use]
    pub const fn page(&self) -> Page {
        self.page
    }

    /// Where `h` was drawn last (on the screen, as the shell hosts the
    /// app), if it was: the emulator's happy path (`cargo xtask
    /// emu-happy`, os-build.md O7) taps its PC model's spots, so its taps
    /// follow the layout as it is, never numbers copied from it.
    #[must_use]
    pub fn spot(&self, h: Hit) -> Option<Rect> {
        // (a row under the more-below key isn't shown: a tap there moves
        // the list on)
        self.hits
            .find(h)
            .filter(|r| self.nav.find(h).is_none() || !self.list.under(r.y + r.h / 2))
    }

    fn go(&mut self, p: Page) {
        if p == Page::Wallpaper && self.page != Page::Own {
            self.draft_wall = self.sys.wallpaper;
            self.draft_own = None;
            self.was_wall = self.sys.wallpaper;
            self.live_own = false;
            self.live_wall = None;
            self.draft_glass = glass_shown(&self.sys);
            self.draft_dim = self.sys.dim_at_night;
            self.was_glass = self.draft_glass;
            self.was_dim = self.sys.dim_at_night;
        }
        if p == Page::Memory {
            self.space = None;
            self.ask = Some(NetAsk {
                what: b"CARDSPACE",
                arg: Text::of(b"0"),
            });
        }
        if p == Page::Own && !self.own_read {
            self.ask = Some(NetAsk {
                what: b"CARDFILES",
                arg: Text::of(b"pic"),
            });
        }
        if p == Page::Background {
            self.was_backdrop = self.sys.backdrop;
            self.styles_wait = true;
        }
        self.hue_sliding = false;
        self.lightness_sliding = false;
        self.drag = None;
        self.level_sliding = false;
        self.contrast_sliding = false;
        self.volume_sliding = false;
        self.tone_sliding = None;
        if p == Page::Home {
            self.draft_glass = glass_shown(&self.sys);
        }
        self.page = p;
        self.list = List::new();
        self.view = if p == Page::Home {
            HOME_VIEW
        } else {
            PAGE_VIEW
        };
        self.focus.clear();
        self.typing = false;
        self.owner_at = None;
        self.sliding = false;
    }

    /// Asks for `c`; one of the same kind still waiting is replaced (a
    /// slider dragged asks once a step: only the last matters, and the
    /// four slots never fill with it).
    fn queue(&mut self, c: Change) {
        let kind = core::mem::discriminant(&c);
        let same = self.changes.iter().position(|s| {
            s.as_ref()
                .is_some_and(|s| core::mem::discriminant(s) == kind)
        });
        if let Some(k) = same.or_else(|| self.changes.iter().position(Option::is_none)) {
            self.changes[k] = Some(c);
        }
    }

    /// Glass slider `k` at `v` as shown, at once (the picker is over the
    /// wallpaper: the glass is seen as it will be).
    fn live_glass(&mut self, k: u8, v: u8) {
        let k = usize::from(k.min(2));
        if v != self.draft_glass[k] {
            self.draft_glass[k] = v;
            self.queue(glass_change(k, v));
        }
    }

    /// The applets the find line leaves (all when it is empty): by name or
    /// by what their note says they hold (a proxy is found under Wi-Fi).
    fn shown(&self, k: usize) -> bool {
        let f = self.find.get();
        let has = |t: &[u8]| rp_app::words::find(t, f).is_some();
        f.is_empty() || has(APPLETS[k].name) || has(APPLETS[k].note)
    }

    /// A grouped card of `rows` at `y` in the list, cut at the screen's top
    /// where it is above it (R540's class, run os-0012: Settings' look and
    /// glass card left out whole while its rows still showed); `None` if
    /// none of it is in the window.
    fn card_at(&self, f: &mut Frame, cx: &Ctx, y: i32, rows: u16) -> Option<kit::Group> {
        let h = rows * kit::ROW + 8;
        if self.list.shows(self.view, y, i32::from(h)) {
            kit::group_at(f, cx, MARGIN, y, WIDE, rows, 0)
        } else {
            None
        }
    }

    /// Target `h` at `r` (its `y` ignored) drawn at screen row `y`: in the
    /// D-pad's rows always, in the stylus's where it shows.
    fn target(&mut self, h: Hit, r: Rect, y: i32) {
        if let Ok(cy) = u16::try_from(y - self.top) {
            self.nav.add(Rect::new(r.x, cy, r.w, r.h), h);
        }
        if let Some(s) = at(r, y, self.view) {
            self.hits.add(clip(s, self.view), h);
        }
    }

    /// The focus ring, where the focused target shows.
    fn ring(&self, f: &mut Frame) {
        let Some(r) = self.focus.rect() else { return };
        let y = i32::from(r.y) + self.top;
        let Some(s) = at(r, y, self.view) else { return };
        let outer = f.clip_now();
        f.clip(Some(self.view.intersect(&outer)));
        for g in [1u16, 2] {
            f.push(Cmd::Outline {
                r: Rect::new(
                    s.x.saturating_sub(g),
                    s.y.saturating_sub(g),
                    s.w + 2 * g,
                    s.h + 2 * g,
                ),
                color: kit::FOCUS,
            });
        }
        f.clip(Some(outer));
    }

    // ---- Drawing ----

    fn home(&mut self, f: &mut Frame, cx: &Ctx) {
        did::shown(did::b(1));
        kit::large_title(
            f,
            cx,
            36,
            b"Settings",
            kit::tagline(b"Everything, in one place"),
            tint::WEATHER,
        );
        let view = self.view;
        let outer = self.list.window(f, view);
        let top = i32::from(view.y) - self.list.offset();
        self.top = top;
        let mut y = top + 4;
        // The find line.
        let find = Rect::new(MARGIN, 0, WIDE, 40);
        if let Some(r) = at(find, y, view) {
            kit::key(f, cx, r, KeyState::Rest);
            let hint = b"Type to find a setting";
            kit::typed(f, cx, r, self.find.get(), hint, self.typing);
        }
        self.target(Hit::Find, find, y);
        y += 52;
        // The look's own controls first (R586, A); a search shows only
        // the applets it finds.
        if self.find.is_empty() {
            y = self.desktop_part(f, cx, y);
            y = self.look_part(f, cx, y);
            y = self.motion_part(f, cx, y);
        }
        for (g, head) in GROUPS.iter().enumerate() {
            let rows: usize = (0..APPLETS.len())
                .filter(|&k| APPLETS[k].group as usize == g && self.shown(k))
                .count();
            if rows == 0 {
                continue;
            }
            if let Ok(sy) = u16::try_from(y)
                && self.list.shows(view, y, 22)
            {
                kit::section(f, cx, sy, head, DIM);
            }
            y += 24;
            let h = rows as i32 * i32::from(kit::ROW) + 8;
            let mut ks = [0usize; APPLETS.len()];
            let mut n = 0;
            for (k, a) in APPLETS.iter().enumerate() {
                if a.group as usize == g && self.shown(k) {
                    ks[n] = k;
                    n += 1;
                }
            }
            // Drawn cut where its top is above the screen's (R540: a tall
            // group scrolled up was left out whole, its rows on the screen
            // with it).
            let card = if self.list.shows(view, y, h) {
                kit::group_at(f, cx, MARGIN, y, WIDE, rows as u16, 0)
            } else {
                None
            };
            for (row, &k) in ks[..n].iter().enumerate() {
                let a = &APPLETS[k];
                let ry = y + 4 + row as i32 * i32::from(kit::ROW);
                if let Some(r) = card.and_then(|c| c.row(row as u16)) {
                    let value: &[u8] = if a.page.is_some() || a.opens.is_some() {
                        b">"
                    } else {
                        b"NOT YET"
                    };
                    kit::row_words(f, cx, r, 0, a.name, a.note, value, DIM);
                }
                self.target(
                    Hit::Applet(k as u8),
                    Rect::new(MARGIN, 0, WIDE, kit::ROW),
                    ry,
                );
            }
            y += h + 10;
        }
        let content = (y - top) as u16;
        self.list.fit(content, view.h);
        self.list.close(f, cx, view, outer);
    }

    /// DESKTOP: the Modern and Classic heroes (kept, os-0011); the
    /// next row's top.
    fn desktop_part(&mut self, f: &mut Frame, cx: &Ctx, mut y: i32) -> i32 {
        let view = self.view;
        if let Ok(sy) = u16::try_from(y)
            && self.list.shows(view, y, 22)
        {
            kit::section(f, cx, sy, b"DESKTOP", DIM);
        }
        y += 24;
        let half = (WIDE - 12) / 2;
        for (k, (name, what)) in [
            (&b"Modern"[..], &b"THE LIVING SKY"[..]),
            (b"Classic", b"ICONS AND START"),
        ]
        .iter()
        .enumerate()
        {
            let on = (k == 1) == (self.sys.desktop == Desktop::Classic);
            // 126 high: the capitals line clears the key's lip by 14 px
            // (R585: 120 left it 8 px from the glass's edge).
            let r = Rect::new(MARGIN + k as u16 * (half + 12), 0, half, 126);
            // Cut at the screen's top, never left out whole (R540's class).
            if self.list.shows(view, y, i32::from(r.h))
                && kit::key_at(
                    f,
                    cx,
                    r.x,
                    y,
                    r.w,
                    r.h,
                    if on { KeyState::On } else { KeyState::Rest },
                )
                .is_some()
            {
                if let Ok(my) = u16::try_from(y + 10) {
                    desktop_mark(f, cx, k == 1, Rect::new(r.x + (r.w - 64) / 2, my, 64, 48));
                }
                for (dy, font, c, words) in [
                    (90, cx.fonts.title, TEXT, *name),
                    (112, cx.fonts.label, DIM, *what),
                ] {
                    if let Ok(ty) = u16::try_from(y + dy) {
                        kit::centred(f, r, ty, font, c, words);
                    }
                }
            }
            self.target(Hit::Desktop(k as u8), r, y);
        }
        y + 138
    }

    /// LOOK AND GLASS: the look's three chips and the glass's three
    /// sliders in one card, each taken at once (the System page and the
    /// shade are its shortcuts); the next row's top.
    fn look_part(&mut self, f: &mut Frame, cx: &Ctx, mut y: i32) -> i32 {
        let view = self.view;
        if let Ok(sy) = u16::try_from(y)
            && self.list.shows(view, y, 22)
        {
            kit::section(f, cx, sy, b"LOOK AND GLASS", DIM);
        }
        y += 24;
        let g = Rect::new(MARGIN, 0, WIDE, 4 * kit::ROW + 8);
        let chosen = match self.sys.light {
            Light::Auto => 0,
            Light::Light => 1,
            Light::Dark => 2,
        };
        // Cut at the screen's top, its rows drawn where they show (run
        // os-0012, the photo: the whole card gone while scrolled, R540's
        // class).
        if let Some(card) = self.card_at(f, cx, y, 4) {
            if let Some(r0) = card.row(0) {
                kit::text(f, r0.x + 12, r0.y + 32, cx.fonts.ui, TEXT, b"Look");
                kit::chips(
                    f,
                    cx,
                    look_chips(r0),
                    &[b"Auto", b"Light", b"Dark"],
                    chosen,
                    tint::WEATHER,
                );
            }
            for (k, name) in GLASS_ROWS.iter().enumerate() {
                if let Some(rk) = card.row(k as u16 + 1) {
                    kit::text(f, rk.x + 12, rk.y + 32, cx.fonts.ui, TEXT, name);
                    slider(f, cx, slider_track(rk), self.draft_glass[k]);
                }
            }
        }
        let row0 = Rect::new(MARGIN, 0, WIDE, kit::ROW);
        let chips = look_chips(row0);
        for i in 0..3 {
            self.target(Hit::Look(i as u8), kit::chip(chips, 3, i), y + 4);
        }
        for k in 0..3u8 {
            self.target(
                Hit::Glass(k),
                row0,
                y + 4 + (i32::from(k) + 1) * i32::from(kit::ROW),
            );
        }
        y + i32::from(g.h) + 16
    }

    /// MOTION's chips and SCREEN's brightness, each with its caption
    /// CAPTION below the glass it explains (R585); the next row's top.
    fn motion_part(&mut self, f: &mut Frame, cx: &Ctx, mut y: i32) -> i32 {
        let view = self.view;
        if let Ok(sy) = u16::try_from(y)
            && self.list.shows(view, y, 22)
        {
            kit::section(f, cx, sy, b"MOTION", DIM);
        }
        y += 24;
        let chips = Rect::new(MARGIN, 0, WIDE, 44);
        if let Some(r) = at(chips, y, view) {
            let chosen = match self.sys.motion {
                Motion::Full => 0,
                Motion::Calm => 1,
                Motion::None => 2,
            };
            kit::chips(
                f,
                cx,
                r,
                &[b"Full", b"Calm", b"None"],
                chosen,
                tint::WEATHER,
            );
        }
        for i in 0..3 {
            self.target(Hit::Motion(i as u8), kit::chip(chips, 3, i), y);
        }
        y += i32::from(chips.h) + CAPTION;
        if let Ok(sy) = u16::try_from(y)
            && self.list.shows(view, y - 16, 20)
        {
            let note: &[u8] = match self.sys.motion {
                Motion::Full => b"FULL: EVERYTHING, LIVE WEATHER TOO",
                Motion::Calm => b"CALM: LIVE WEATHER OFF",
                Motion::None => b"NONE: PAGES AND MENUS OPEN AT ONCE",
            };
            kit::text(f, MARGIN + 4, sy, cx.fonts.label, DIM, note);
        }
        y += 24;
        // How a moving list moves (R524, the switch: the user drags the
        // same list both ways and picks).
        if let Some(r) = at(chips, y, view) {
            let chosen = usize::from(!self.sys.slide_lists);
            kit::chips(f, cx, r, &[b"Slid", b"Drawn"], chosen, tint::WEATHER);
        }
        for i in 0..2 {
            self.target(Hit::Lists(i as u8), kit::chip(chips, 2, i), y);
        }
        y += i32::from(chips.h) + CAPTION;
        if let Ok(sy) = u16::try_from(y)
            && self.list.shows(view, y - 16, 20)
        {
            let note: &[u8] = if self.sys.slide_lists {
                b"LISTS: SLID BY THE DISPLAY, DRAWN ONCE"
            } else {
                b"LISTS: DRAWN AGAIN EVERY FRAME"
            };
            kit::text(f, MARGIN + 4, sy, cx.fonts.label, DIM, note);
        }
        y += 24;
        // The screen's brightness: the backlight itself, in every look
        // (kit os-0013; R542's light-look-only dimming gone).
        if let Ok(sy) = u16::try_from(y)
            && self.list.shows(view, y, 22)
        {
            kit::section(f, cx, sy, b"SCREEN", DIM);
        }
        y += 24;
        let g = Rect::new(MARGIN, 0, WIDE, 2 * kit::ROW + 8);
        if let Some(c) = self.card_at(f, cx, y, 2) {
            if let Some(r0) = c.row(0) {
                kit::text(f, r0.x + 12, r0.y + 32, cx.fonts.ui, TEXT, b"Brightness");
                light_slider(f, cx, slider_track(r0), self.sys.light_level);
            }
            if let Some(r1) = c.row(1) {
                let word = if self.sys.original { DIM } else { TEXT };
                kit::text(f, r1.x + 12, r1.y + 32, cx.fonts.ui, word, b"Contrast");
                slider(f, cx, slider_track(r1), contrast_shown(self.sys.contrast));
            }
        }
        self.target(Hit::LightLevel, Rect::new(MARGIN, 0, WIDE, kit::ROW), y + 4);
        self.target(
            Hit::Contrast,
            Rect::new(MARGIN, 0, WIDE, kit::ROW),
            y + 4 + i32::from(kit::ROW),
        );
        y += i32::from(g.h) + CAPTION;
        if let Ok(sy) = u16::try_from(y)
            && self.list.shows(view, y - 16, 20)
        {
            kit::text(
                f,
                MARGIN + 4,
                sy,
                cx.fonts.label,
                DIM,
                b"THE BACKLIGHT, AND THE PICTURE'S CURVE",
            );
        }
        y += 24;
        // The picture: RetroPane's (the curve and color) or Windows
        // Mobile's own (display-calibration.md: "Original stays a
        // choice").
        let chips = Rect::new(MARGIN, 0, WIDE, 44);
        if let Some(r) = at(chips, y, view) {
            kit::chips(
                f,
                cx,
                r,
                &[b"RetroPane", b"Original"],
                usize::from(self.sys.original),
                tint::WEATHER,
            );
        }
        for i in 0..2 {
            self.target(Hit::Picture(i as u8), kit::chip(chips, 2, i), y);
        }
        y += i32::from(chips.h) + CAPTION;
        if let Ok(sy) = u16::try_from(y)
            && self.list.shows(view, y - 16, 20)
        {
            let mut note = *b"CONTRAST 1.75, THE DEFAULT";
            let st = 100 + 25 * u16::from(self.sys.contrast.min(CONTRAST_MAX));
            note[9] = b'0' + (st / 100) as u8;
            note[11] = b'0' + (st / 10 % 10) as u8;
            note[12] = b'0' + (st % 10) as u8;
            let text: &[u8] = if self.sys.original {
                b"ORIGINAL: WINDOWS MOBILE'S PICTURE, NO CURVE"
            } else if self.sys.contrast == CONTRAST_DEFAULT {
                &note
            } else {
                &note[..13]
            };
            kit::text(f, MARGIN + 4, sy, cx.fonts.label, DIM, text);
        }
        y + 24
    }

    /// The tile `n`'s rectangle in content rows from the grid's top.
    fn tile(n: usize) -> Rect {
        let inner = WIDE - 16;
        let gap = (inner - 3 * THUMB.0) / 2;
        let col = (n % 3) as u16;
        let row = (n / 3) as u16;
        Rect::new(
            MARGIN + 8 + col * (THUMB.0 + gap),
            row * (TILE_H + TILE_GAP),
            THUMB.0,
            TILE_H,
        )
    }

    /// Whether tile `n` is the draft's.
    fn tile_on(&self, n: usize) -> bool {
        match self.draft_wall {
            Wallpaper::BuiltIn => n == 0,
            Wallpaper::Pack(p) => n == usize::from(p) + 1,
            Wallpaper::Own => n == TILES - 1,
        }
    }

    /// Whether tile `n` can be picked now (the pack's on the card).
    fn tile_there(&self, n: usize) -> bool {
        n == 0 || n == TILES - 1 || n <= usize::from(self.sys.wallpapers)
    }

    fn wallpaper(&mut self, f: &mut Frame, cx: &Ctx) {
        let view = self.view;
        kit::large_title(
            f,
            cx,
            36,
            b"Wallpaper",
            kit::tagline(b"Glass panels sit on top"),
            tint::WEATHER,
        );
        let outer = self.list.window(f, view);
        let top = i32::from(view.y) - self.list.offset();
        self.top = top;
        let rows = TILES.div_ceil(3) as u16;
        let grid_h = rows * (TILE_H + TILE_GAP);
        let panel = Rect::new(MARGIN, 0, WIDE, grid_h + 52);
        let py = top + 4;
        if self.list.shows(view, py, i32::from(panel.h)) {
            kit::panel_at(f, cx, panel.x, py, panel.w, panel.h);
        }
        if let Ok(hy) = u16::try_from(py + 30) {
            kit::text(f, MARGIN + 14, hy, cx.fonts.ui, TEXT, b"Wallpaper");
            kit::right(
                f,
                MARGIN + WIDE - 14,
                hy,
                cx.fonts.label,
                DIM,
                b"GLASS PANELS SIT ON TOP",
            );
        }
        let gy = py + 46;
        for n in 0..TILES {
            let t = Self::tile(n);
            let ty = gy + i32::from(t.y);
            if self.tile_there(n) {
                self.target(Hit::Tile(n as u8), t, ty);
            }
            if !self.list.shows(view, ty, i32::from(t.h)) {
                continue;
            }
            let Ok(y) = u16::try_from(ty) else { continue };
            let pic = Rect::new(t.x, y, THUMB.0, THUMB.1);
            let there = self.tile_there(n);
            if n == TILES - 1 {
                // The user's own: a folder and the words.
                kit::key(f, cx, pic, KeyState::Rest);
                folder(f, Rect::new(pic.x + 38, pic.y + 46, 56, 44));
                kit::centred(f, pic, pic.y + 122, cx.fonts.label, TEXT, b"YOUR OWN");
                kit::centred(f, pic, pic.y + 142, cx.fonts.label, DIM, b"FROM SD OR CF");
            } else if let Some(p) = self.thumbs[n].filter(|_| there) {
                f.push(Cmd::Pic16 {
                    x: pic.x,
                    y: pic.y as i16,
                    pic: p,
                });
            } else {
                kit::key(f, cx, pic, KeyState::Rest);
                let w: &[u8] = if there { b"LOADING" } else { b"NOT ON CARD" };
                kit::centred(f, pic, pic.y + 94, cx.fonts.label, DIM, w);
            }
            if self.tile_on(n) {
                // The one in use, ringed in white (board P).
                for g in [1u16, 2, 3] {
                    f.push(Cmd::Outline {
                        r: Rect::new(
                            pic.x.saturating_sub(g),
                            pic.y.saturating_sub(g),
                            pic.w + 2 * g,
                            pic.h + 2 * g,
                        ),
                        color: kit::keep(0xFFFF_FFFF),
                    });
                }
            }
            let name: &[u8] = if n == TILES - 1 {
                match self.draft_own.and_then(|k| self.own_name(k)) {
                    Some(s) => s,
                    None => b"Your own picture",
                }
            } else {
                WALLPAPERS[n]
            };
            kit::fitted(
                f,
                t.x,
                y + THUMB.1 + 22,
                cx.fonts.label,
                if there { TEXT } else { DIM },
                name,
                t.w,
            );
        }
        // Dim at night (the glass is Settings' home's: R586, one place).
        let mut y = py + i32::from(panel.h) + 12;
        let g = Rect::new(MARGIN, 0, WIDE, kit::ROW + 8);
        if let Some(r0) = self.card_at(f, cx, y, 1).and_then(|c| c.row(0)) {
            kit::row_words(f, cx, r0, 0, b"Dim wallpaper at night", b"", b"", DIM);
            switch(f, cx, switch_rect(r0), self.draft_dim);
        }
        let row = Rect::new(MARGIN, 0, WIDE, kit::ROW);
        self.target(Hit::Dim, row, y + 4);
        y += i32::from(g.h) + 16;
        self.list.fit((y - top) as u16, view.h);
        self.list.close(f, cx, view, outer);
    }

    fn own_name(&self, n: u16) -> Option<&[u8]> {
        self.own[..usize::from(self.own_n)]
            .iter()
            .find(|(k, _)| *k == n)
            .map(|(_, t)| t.get())
    }

    fn own_page(&mut self, f: &mut Frame, cx: &Ctx) {
        kit::large_title(
            f,
            cx,
            36,
            b"Your own picture",
            b"A JPEG from the card's root or RetroPane folder",
            tint::WEATHER,
        );
        let view = self.view;
        let outer = self.list.window(f, view);
        let top = i32::from(view.y) - self.list.offset();
        self.top = top;
        let mut y = top + 6;
        if !self.own_read || self.own_n == 0 {
            if let Ok(sy) = u16::try_from(y + 30) {
                let w: &[u8] = if self.own_read {
                    b"No pictures on the card"
                } else {
                    b"Reading the card"
                };
                kit::text(f, MARGIN + 4, sy, cx.fonts.ui, DIM, w);
            }
            y += 48;
        } else {
            let rows = u16::from(self.own_n);
            let h = rows * kit::ROW + 8;
            if self.list.shows(view, y, i32::from(h))
                && let Some(card) = kit::group_at(f, cx, MARGIN, y, WIDE, rows, 0)
            {
                for k in 0..usize::from(self.own_n) {
                    let Some(r) = card.row(k as u16) else {
                        continue;
                    };
                    let on = self.draft_own == Some(self.own[k].0);
                    kit::row_words(
                        f,
                        cx,
                        r,
                        0,
                        self.own[k].1.get(),
                        b"",
                        if on { b"CHOSEN" } else { b"" },
                        kit::FOCUS,
                    );
                }
            }
            for k in 0..usize::from(self.own_n) {
                let r = Rect::new(MARGIN, 0, WIDE, kit::ROW);
                self.target(
                    Hit::OwnFile(k as u8),
                    r,
                    y + 4 + k as i32 * i32::from(kit::ROW),
                );
            }
            y += i32::from(h) + 8;
        }
        self.list.fit((y - top) as u16, view.h);
        self.list.close(f, cx, view, outer);
    }

    /// Style tile `n`'s rectangle in content rows from the grid's top.
    fn style_tile(n: usize) -> Rect {
        let gap = (WIDE - 16 - 5 * STYLE.0) / 4;
        Rect::new(
            MARGIN + 8 + (n % 5) as u16 * (STYLE.0 + gap),
            (n / 5) as u16 * (STYLE.1 + STYLE_GAP),
            STYLE.0,
            STYLE.1,
        )
    }

    /// The hue strip inside its target's rectangle.
    fn hue_strip(target: Rect) -> Rect {
        Rect::new(target.x + 8, target.y + 12, HUE_PIECES * HUE_PIECE, 16)
    }

    /// One more style tile made, if one is still to make: in the color
    /// and look the backdrops have now (made again when those change).
    /// One a frame, so the page is up at once and never waits for ten.
    fn next_style(&mut self, cx: &Ctx) {
        self.styles_wait = false;
        let Some(pics) = cx.pics else { return };
        if let Some(d) = self.drag {
            // Dragging: the chosen style's tile alone, made again as the
            // draft moves (one tile: 10-27 ms on the X51v by the PC's ratio
            // to the whole backdrop's 37 ms), the other nine at the lift.
            if self.drag_tile == Some(d) {
                return;
            }
            let sys = System {
                backdrop: d,
                ..self.sys
            };
            let b = sys.backdrop_for(tint::WEATHER, cx.look.light);
            let n = Style::ALL.iter().position(|s| *s == b.style).unwrap_or(0);
            if let Some(p) = self.styles[n].take() {
                pics.free(p);
            }
            let Some(p) = pics.alloc(STYLE.0 / 2, STYLE.1) else {
                return;
            };
            pics.write(p, |px| {
                aurora::thumb(b, usize::from(STYLE.0), usize::from(STYLE.1), px);
            });
            self.styles[n] = Some(p);
            self.drag_tile = Some(d);
            return;
        }
        let b = self.sys.backdrop_for(tint::WEATHER, cx.look.light);
        let key = Some((b.tint, b.light, b.lightness));
        if self.styles_for != key && !self.hue_sliding && !self.lightness_sliding {
            // The chosen style's tile made under the pen for this very
            // background stays (no flash at the lift).
            let keep = (self.drag_tile == Some(self.sys.backdrop))
                .then(|| Style::ALL.iter().position(|s| *s == b.style))
                .flatten();
            for (n, p) in self.styles.iter_mut().enumerate() {
                if Some(n) != keep
                    && let Some(p) = p.take()
                {
                    pics.free(p);
                }
            }
            self.styles_for = key;
            self.drag_tile = None;
        }
        let Some(n) = self.styles.iter().position(Option::is_none) else {
            return;
        };
        let Some(p) = pics.alloc(STYLE.0 / 2, STYLE.1) else {
            return;
        };
        let b = aurora::Backdrop {
            style: Style::ALL[n],
            ..b
        };
        pics.write(p, |px| {
            aurora::thumb(b, usize::from(STYLE.0), usize::from(STYLE.1), px);
        });
        self.styles[n] = Some(p);
        self.styles_wait = self.styles.iter().any(Option::is_none);
    }

    /// Screen & region: the screen's alignment, then the test tools
    /// (One Settings, R586: Start's three moved here; the units and dates
    /// are Weather settings' until a region page of its own).
    /// Today's cards (R665, mock-up C): each card's switch and its place,
    /// by the D-pad and the stylus alike; the last card on stays on.
    fn today_page(&mut self, f: &mut Frame, cx: &Ctx) {
        use rp_app::system::{TODAY_CARDS, TodayCard};
        kit::large_title(f, cx, 36, b"Today's cards", b"", tint::WEATHER);
        let view = self.view;
        let outer = self.list.window(f, view);
        let top = i32::from(view.y) - self.list.offset();
        self.top = top;
        let mut y = top + 4;
        let t = self.sys.today;
        let rows = TODAY_CARDS as u16;
        let card = self.card_at(f, cx, y, rows);
        let key = |row: Rect, k: u16| {
            Rect::new(
                row.x + row.w - 12 - 60 - 12 - (2 - k) * 62,
                row.y + (row.h - 40) / 2,
                56,
                40,
            )
        };
        for i in 0..TODAY_CARDS {
            let c = t.order[i];
            let note: &[u8] = match c {
                TodayCard::Agenda => b"Appointments and tasks due",
                TodayCard::Wireless => b"The network and the device joined",
            };
            let row_y = y + 4 + i as i32 * i32::from(kit::ROW);
            let line = Rect::new(MARGIN, 0, WIDE, kit::ROW);
            if let Some(r) = card.and_then(|g| g.row(i as u16)) {
                kit::row_words(f, cx, r, 0, c.name(), note, b"", DIM);
                // A key only where the card can move (the first has no Up,
                // the last no Down).
                for (k, word, can) in [
                    (0u16, &b"Up"[..], i > 0),
                    (1, &b"Down"[..], i + 1 < TODAY_CARDS),
                ] {
                    if can {
                        let b = key(r, k);
                        kit::key(f, cx, b, KeyState::Rest);
                        kit::centred(f, b, b.y + 27, cx.fonts.label, TEXT, word);
                    }
                }
                switch(f, cx, switch_rect(r), t.on[i]);
            }
            let row = Rect::new(line.x, 0, line.w, kit::ROW);
            let up = key(row, 0);
            let down = key(row, 1);
            let sw = switch_rect(row);
            if i > 0 {
                self.target(
                    Hit::CardUp(i as u8),
                    Rect::new(up.x, 0, up.w, kit::ROW),
                    row_y,
                );
            }
            if i + 1 < TODAY_CARDS {
                self.target(
                    Hit::CardDown(i as u8),
                    Rect::new(down.x, 0, down.w, kit::ROW),
                    row_y,
                );
            }
            self.target(
                Hit::CardOn(i as u8),
                Rect::new(sw.x - 8, 0, sw.w + 20, kit::ROW),
                row_y,
            );
        }
        y += i32::from(rows * kit::ROW + 8) + 16;
        // Where Windows Mobile's own plug-ins will be (ADR-0016): said
        // once, plainly, so nobody looks for them elsewhere.
        if let Ok(sy) = u16::try_from(y + 18)
            && self.list.shows(view, y, 22)
        {
            kit::fitted(
                f,
                MARGIN + 8,
                sy,
                cx.fonts.label,
                DIM,
                b"Windows Mobile Today plug-ins join this list",
                WIDE - 16,
            );
        }
        y += 30;
        self.list.fit((y - top) as u16, view.h);
        self.list.close(f, cx, view, outer);
    }

    /// Sounds & notifications (R781): the volume and mute as the title
    /// bar's sheet has them (the image's level, shown as it is), which
    /// sounds the OS makes, and Music's own sound settings. Windows Mobile
    /// 5's page had the volume, "enable sounds for" boxes and per-event
    /// sounds; ours keeps one volume (the bar's, here too), and says what
    /// each sound is for.
    fn sounds_page(&mut self, f: &mut Frame, cx: &Ctx) {
        kit::large_title(
            f,
            cx,
            36,
            b"Sounds & notifications",
            kit::tagline(b"The volume, which sounds play"),
            tint::WEATHER,
        );
        let view = self.view;
        let outer = self.list.window(f, view);
        let top = i32::from(view.y) - self.list.offset();
        self.top = top;
        let row = Rect::new(MARGIN, 0, WIDE, kit::ROW);
        let mut y = top + 4;
        let head = |f: &mut Frame, s: &Self, y: &mut i32, words: &[u8]| {
            if let Ok(sy) = u16::try_from(*y)
                && s.list.shows(view, *y, 22)
            {
                kit::section(f, cx, sy, words, DIM);
            }
            *y += 24;
        };
        head(f, self, &mut y, b"VOLUME");
        let sys = self.sys;
        if let Some(c) = self.card_at(f, cx, y, 2) {
            if let Some(r0) = c.row(0) {
                kit::text(f, r0.x + 12, r0.y + 32, cx.fonts.ui, TEXT, b"Volume");
                slider(
                    f,
                    cx,
                    slider_track(r0),
                    if sys.muted { 0 } else { sys.volume },
                );
            }
            if let Some(r1) = c.row(1) {
                kit::row_words(
                    f,
                    cx,
                    r1,
                    0,
                    b"Mute",
                    b"Chimes quiet too, the level kept",
                    b"",
                    DIM,
                );
                switch(f, cx, switch_rect(r1), sys.muted);
            }
        }
        self.target(Hit::Volume, row, y + 4);
        self.target(Hit::Mute, row, y + 4 + i32::from(kit::ROW));
        y += 2 * i32::from(kit::ROW) + 8 + 10;
        head(f, self, &mut y, b"HEADPHONES");
        if let Some(r) = self.card_at(f, cx, y, 1).and_then(|c| c.row(0)) {
            let k = usize::from(sys.sounds.phones.kind).min(Phones::NAMES.len() - 1);
            let mut said = [0u8; 8];
            let n = Phones::NAMES[k].len();
            said[..n].copy_from_slice(Phones::NAMES[k]);
            said[n..n + 2].copy_from_slice(b" >");
            kit::row_words(
                f,
                cx,
                r,
                0,
                b"Headphones",
                b"Bass, treble, 3D sound",
                &said[..n + 2],
                DIM,
            );
        }
        self.target(Hit::Headphones, row, y + 4);
        y += i32::from(kit::ROW) + 8 + 10;
        head(f, self, &mut y, b"SOUNDS FOR");
        if let Some(c) = self.card_at(f, cx, y, 3) {
            if let Some(r0) = c.row(0) {
                kit::row_words(
                    f,
                    cx,
                    r0,
                    0,
                    b"Reminders",
                    b"Calendar's alerts, a task's time",
                    b"",
                    DIM,
                );
                switch(f, cx, switch_rect(r0), sys.sounds.reminders);
            }
            if let Some(r1) = c.row(1) {
                kit::row_words(
                    f,
                    cx,
                    r1,
                    0,
                    b"Alarms when muted",
                    b"An alarm rings anyway",
                    b"",
                    DIM,
                );
                switch(f, cx, switch_rect(r1), sys.sounds.alarms_through_mute);
            }
            if let Some(r2) = c.row(2) {
                kit::row_words(
                    f,
                    cx,
                    r2,
                    0,
                    b"Startup and shutdown",
                    b"As RetroPane starts and stops",
                    b"",
                    DIM,
                );
                switch(f, cx, switch_rect(r2), sys.sounds.start_stop);
            }
        }
        self.target(Hit::Reminders, row, y + 4);
        self.target(Hit::AlarmsMuted, row, y + 4 + i32::from(kit::ROW));
        self.target(Hit::StartStop, row, y + 4 + 2 * i32::from(kit::ROW));
        y += 3 * i32::from(kit::ROW) + 8 + 10;
        head(f, self, &mut y, b"MUSIC");
        if let Some(r0) = self.card_at(f, cx, y, 1).and_then(|c| c.row(0)) {
            kit::row_words(
                f,
                cx,
                r0,
                0,
                b"Music's sound",
                b"Equalizer, volume leveling, speaker tuning",
                b">",
                DIM,
            );
        }
        self.target(Hit::MusicSound, row, y + 4);
        y += i32::from(kit::ROW) + 8 + 10;
        self.list.fit((y - top) as u16, view.h);
        self.list.close(f, cx, view, outer);
    }

    /// Headphones (R740, the pick B, 2026-12-26): the sound drawn as a
    /// curve, the ready-made sounds, and the bass, treble and 3D sound
    /// sliders. Windows Mobile had three sliders and no picture of what
    /// they did. Fits its window: nothing here scrolls.
    fn phones_page(&mut self, f: &mut Frame, cx: &Ctx) {
        kit::large_title(
            f,
            cx,
            36,
            b"Headphones",
            kit::tagline(b"How they sound, wired or Bluetooth"),
            tint::WEATHER,
        );
        self.top = i32::from(self.view.y);
        let phones = self.sys.sounds.phones;
        let now = phones.now();
        curve(f, cx, Rect::new(MARGIN, 120, WIDE, 176), now);
        let chips = Rect::new(MARGIN, 310, WIDE, 40);
        let chosen = usize::from(phones.kind);
        kit::chips(f, cx, chips, &Phones::NAMES, chosen, tint::WEATHER);
        for i in 0..Phones::NAMES.len() {
            let r = kit::chip(chips, Phones::NAMES.len(), i);
            self.target(Hit::PhoneSound(i as u8), r, i32::from(r.y));
        }
        let Some(card) = kit::group_at(f, cx, MARGIN, 364, WIDE, 3, 0) else {
            return;
        };
        for k in 0..3u8 {
            let Some(r) = card.row(u16::from(k)) else {
                continue;
            };
            let names: [&[u8]; 3] = [b"Bass", b"Treble", b"3D sound"];
            kit::text(
                f,
                r.x + 12,
                r.y + 23,
                cx.fonts.ui,
                TEXT,
                names[usize::from(k)],
            );
            let t = slider_track(r);
            let v = tone_value(now, k);
            let (at, said) = if k == 2 {
                (v as u8 * 25 / 2, WIDE_SAID[usize::from(now.wide.min(8))])
            } else {
                // as it is: a mark on the track
                f.push(Cmd::Tint {
                    r: Rect::new(t.x + t.w * 4 / 10 - 1, t.y - 7, 2, 18),
                    color: kit::alpha(TEXT, 0x90),
                });
                let i = (v - Phones::STEPS.0).clamp(0, 10) as u8;
                (i * 10, STEP_SAID[usize::from(i)])
            };
            kit::text(f, r.x + 12, r.y + 42, cx.fonts.label, DIM, said);
            slider(f, cx, t, at);
            let row = Rect::new(MARGIN, r.y, WIDE, kit::ROW);
            self.target(Hit::Tone(k), row, i32::from(r.y));
        }
    }

    /// The headphones' sound made `p`, asked for if it is another.
    fn phones(&mut self, p: Phones) -> Reply {
        let mut v = self.sys.sounds;
        if v.phones == p {
            return Reply::Nothing;
        }
        v.phones = p;
        self.queue(Change::Sounds(v));
        Reply::Redraw
    }

    /// Slider `k` of the Headphones page under the pen at `x`.
    fn tone_to(&mut self, k: u8, x: u16) -> Reply {
        let t = slider_track(Rect::new(MARGIN, 0, WIDE, kit::ROW));
        let along = u32::from(x.clamp(t.x, t.x + t.w) - t.x);
        let (steps, first) = if k == 2 {
            (u32::from(Phones::WIDE), 0)
        } else {
            (10, Phones::STEPS.0)
        };
        let v = ((along * steps + u32::from(t.w) / 2) / u32::from(t.w)) as i8 + first;
        let p = self.sys.sounds.phones;
        if tone_value(p.now(), k) == v {
            return Reply::Nothing;
        }
        self.phones(p.set(k, v))
    }

    /// Brightness & power (R783): the light (the same brightness as the
    /// Screen page's, one setting), when the clock face takes over, and
    /// the battery. Windows Mobile 5 kept these in two applets (Backlight,
    /// Power), each with its own tabs and two timeouts apiece; ours dims to
    /// the readable clock face (R136) rather than to a dark screen, so a
    /// time on battery and one on the dock are the whole choice, each a
    /// row a tap steps through (Left and Right by the D-pad).
    fn power_page(&mut self, f: &mut Frame, cx: &Ctx) {
        did::shown(did::w(13));
        kit::large_title(
            f,
            cx,
            36,
            b"Brightness & power",
            kit::tagline(b"The light, the battery"),
            tint::WEATHER,
        );
        let view = self.view;
        let outer = self.list.window(f, view);
        let top = i32::from(view.y) - self.list.offset();
        self.top = top;
        let row = Rect::new(MARGIN, 0, WIDE, kit::ROW);
        let mut y = top + 4;
        let head = |f: &mut Frame, s: &Self, y: &mut i32, words: &[u8]| {
            if let Ok(sy) = u16::try_from(*y)
                && s.list.shows(view, *y, 22)
            {
                kit::section(f, cx, sy, words, DIM);
            }
            *y += 24;
        };
        let sys = self.sys;
        head(f, self, &mut y, b"LIGHT");
        if let Some(r0) = self.card_at(f, cx, y, 1).and_then(|c| c.row(0)) {
            kit::text(f, r0.x + 12, r0.y + 32, cx.fonts.ui, TEXT, b"Brightness");
            light_slider(f, cx, slider_track(r0), sys.light_level);
        }
        self.target(Hit::LightLevel, row, y + 4);
        y += i32::from(kit::ROW) + 8 + 10;
        head(f, self, &mut y, b"CLOCK FACE AFTER");
        if let Some(c) = self.card_at(f, cx, y, 2) {
            for (k, (name, docked)) in [(&b"On battery"[..], false), (b"On the dock", true)]
                .into_iter()
                .enumerate()
            {
                if let Some(r) = c.row(k as u16) {
                    kit::row_words(
                        f,
                        cx,
                        r,
                        0,
                        name,
                        if docked {
                            b"Plugged in, it waits longer"
                        } else {
                            b"Dims to the clock, a touch wakes it"
                        },
                        idle_words(sys.power, docked),
                        DIM,
                    );
                }
            }
        }
        self.target(Hit::StandbyBattery, row, y + 4);
        self.target(Hit::StandbyDock, row, y + 4 + i32::from(kit::ROW));
        y += 2 * i32::from(kit::ROW) + 8 + 10;
        head(f, self, &mut y, b"BATTERY");
        if let Some(r0) = self.card_at(f, cx, y, 1).and_then(|c| c.row(0)) {
            let mut n = [0u8; 4];
            let (pct, said): (&[u8], &[u8]) = match sys.charge {
                Some((level, docked)) => (
                    pct_words(level, &mut n),
                    if docked {
                        b"On the dock, charging"
                    } else {
                        b"On battery"
                    },
                ),
                None => (b"", b"Not read here"),
            };
            kit::row_words(f, cx, r0, 0, b"Charge", said, pct, DIM);
        }
        y += i32::from(kit::ROW) + 8 + 10;
        self.list.fit((y - top) as u16, view.h);
        self.list.close(f, cx, view, outer);
    }

    /// Buttons & input (R783): the program each of the three program
    /// buttons opens, a row each that a tap steps through (Left and Right
    /// by the D-pad). Windows Mobile 5 listed the buttons and a program
    /// list under them to pick from; a row each with its program on it is
    /// one tap where that was two, and every choice is in sight.
    fn buttons_page(&mut self, f: &mut Frame, cx: &Ctx) {
        kit::large_title(
            f,
            cx,
            36,
            b"Buttons & input",
            kit::tagline(b"The buttons, the keyboard, Start"),
            tint::WEATHER,
        );
        let view = self.view;
        let outer = self.list.window(f, view);
        let top = i32::from(view.y) - self.list.offset();
        self.top = top;
        let row = Rect::new(MARGIN, 0, WIDE, kit::ROW);
        let mut y = top + 4;
        if let Ok(sy) = u16::try_from(y)
            && self.list.shows(view, y, 22)
        {
            kit::section(f, cx, sy, b"PROGRAM BUTTONS", DIM);
        }
        y += 24;
        let apps = self.sys.buttons.apps;
        if let Some(c) = self.card_at(f, cx, y, 3) {
            for (k, name) in rp_app::system::Buttons::NAMES.iter().enumerate() {
                if let Some(r) = c.row(k as u16) {
                    let app = rp_app::system::APPS
                        .get(usize::from(apps[k]))
                        .copied()
                        .unwrap_or("");
                    let note: &[u8] = match (k, apps[k]) {
                        (2, 3) => b"Notes, on a new note",
                        (0, 0) | (1, 1) => b"As printed on it",
                        _ => b"Tap to choose another",
                    };
                    kit::row_words(f, cx, r, 0, name.as_bytes(), note, app.as_bytes(), DIM);
                }
            }
        }
        for k in 0..3u8 {
            self.target(
                Hit::Button(k),
                row,
                y + 4 + i32::from(k) * i32::from(kit::ROW),
            );
        }
        y += 3 * i32::from(kit::ROW) + 8 + 10;
        // The on-screen keyboard's size (R1128): three chips, what the size
        // has under them.
        if let Ok(sy) = u16::try_from(y)
            && self.list.shows(view, y, 22)
        {
            kit::section(f, cx, sy, b"ON-SCREEN KEYBOARD", DIM);
        }
        y += 24;
        let chips = Rect::new(MARGIN, 0, WIDE, 44);
        if let Some(r) = at(chips, y, view) {
            let names = KeySize::ALL.map(KeySize::name);
            kit::chips(f, cx, r, &names, self.sys.keys as usize, tint::WEATHER);
        }
        for i in 0..KeySize::ALL.len() {
            self.target(
                Hit::KeySize(i as u8),
                kit::chip(chips, KeySize::ALL.len(), i),
                y,
            );
        }
        y += i32::from(chips.h) + CAPTION;
        if let Ok(sy) = u16::try_from(y)
            && self.list.shows(view, y - 16, 20)
        {
            let note: &[u8] = match self.sys.keys {
                KeySize::Small => b"DIGITS, AND A ROW OF WORDS OR SIGNS",
                KeySize::Medium => b"DIGITS; WORDS COME UP OVER THE KEYS",
                KeySize::Large => b"HOLD THE TOP ROW FOR DIGITS",
            };
            kit::text(f, MARGIN + 4, sy, cx.fonts.label, DIM, note);
        }
        y += 14;
        // Its other alphabets (R1282): one switch each, both off at first.
        let names = rp_app::system::ALPHABETS;
        if let Some(c) = self.card_at(f, cx, y, names.len() as u16) {
            for (k, name) in names.into_iter().enumerate() {
                if let Some(r) = c.row(k as u16) {
                    let on = self.sys.alphabets & (1 << k) != 0;
                    let note: &[u8] = match (on, k) {
                        (false, _) => b"Not on the keyboard",
                        (true, 0) => "The ΕΛ key, beside space".as_bytes(),
                        (true, _) => "The РУ key, beside space".as_bytes(),
                    };
                    kit::row_words(f, cx, r, 0, name, note, b"", DIM);
                    switch(f, cx, switch_rect(r), on);
                }
            }
        }
        for k in 0..names.len() as u8 {
            self.target(
                Hit::Alphabet(k),
                row,
                y + 4 + i32::from(k) * i32::from(kit::ROW),
            );
        }
        y += names.len() as i32 * i32::from(kit::ROW) + 8 + 10;
        // What Start lists (Windows Mobile's Settings > Menus): a row each
        // but Settings, a tap shows or leaves it out.
        if let Ok(sy) = u16::try_from(y)
            && self.list.shows(view, y, 22)
        {
            kit::section(f, cx, sy, b"THE START MENU LISTS", DIM);
        }
        y += 24;
        let n = rp_app::system::START_MENU.len() - 1;
        let hidden = self.sys.start_hidden;
        if let Some(c) = self.card_at(f, cx, y, n as u16) {
            for (k, name) in rp_app::system::START_MENU[..n].iter().enumerate() {
                if let Some(r) = c.row(k as u16) {
                    let out = hidden & (1 << k) != 0;
                    kit::row_words(
                        f,
                        cx,
                        r,
                        0,
                        name.as_bytes(),
                        if out {
                            b"Left out of Start"
                        } else {
                            b"In Start"
                        },
                        if out { b"HIDDEN" } else { b"SHOWN" },
                        if out { DIM } else { kit::DONE },
                    );
                }
            }
        }
        for k in 0..n as u8 {
            self.target(
                Hit::StartEntry(k),
                row,
                y + 4 + i32::from(k) * i32::from(kit::ROW),
            );
        }
        y += n as i32 * i32::from(kit::ROW) + 8 + 10;
        self.list.fit((y - top) as u16, view.h);
        self.list.close(f, cx, view, outer);
    }

    /// Clock & alarms (Windows Mobile 5's Clock & Alarms). Windows Mobile
    /// kept a home and a visiting zone, a time typed into a spin box, and
    /// three alarms in the registry; ours: the PC sets the clock on the
    /// dock (the time set here holds across a restart, anchored as the
    /// PC's is), the zone is the one Calendar and Today use (one record,
    /// stepped through the common ones here, any in Calendar), and the
    /// alarms are appointments in a hidden calendar of their own
    /// ([`rp_pim::alarm`]), so they ring, rise, snooze and ring through
    /// mute as any alarm does, six of them, every row in reach of the
    /// D-pad and the stylus.
    fn clock_page(&mut self, f: &mut Frame, cx: &Ctx) {
        kit::large_title(
            f,
            cx,
            36,
            b"Clock & alarms",
            kit::tagline(b"The time, the zone, the alarms"),
            tint::WEATHER,
        );
        let view = self.view;
        let outer = self.list.window(f, view);
        let top = i32::from(view.y) - self.list.offset();
        self.top = top;
        let row = Rect::new(MARGIN, 0, WIDE, kit::ROW);
        let rh = i32::from(kit::ROW);
        let mut y = top + 4;
        let head = |f: &mut Frame, s: &Self, y: &mut i32, words: &[u8]| {
            if let Ok(sy) = u16::try_from(*y)
                && s.list.shows(view, *y, 22)
            {
                kit::section(f, cx, sy, words, DIM);
            }
            *y += 24;
        };
        // The clock as it is.
        head(f, self, &mut y, b"CLOCK");
        if let Some(r0) = self.card_at(f, cx, y, 1).and_then(|c| c.row(0)) {
            let t = rp_app::clock::time(cx.now.minute, cx.clock12);
            let mut d = [0u8; 24];
            let n = date_words(cx.now.day, cx.us, &mut d);
            kit::row_words(f, cx, r0, 0, t.get(), &d[..n], b"", DIM);
            kit::right(
                f,
                r0.right() - 12,
                r0.y + 32,
                cx.fonts.label,
                DIM,
                b"Your PC sets it on the dock",
            );
        }
        y += rh + 8 + 10;
        // Set by hand: the hour, the minute and the day, then SET.
        head(f, self, &mut y, b"SET BY HAND");
        let (hd, hm) = self.clock_hand.unwrap_or((cx.now.day, cx.now.minute));
        let mut dw = [0u8; 24];
        let dn = date_words(hd, cx.us, &mut dw);
        let hour = rp_app::clock::hour(hm / 60, cx.clock12);
        let mut mw = [0u8; 2];
        mw[0] = b'0' + (hm % 60 / 10) as u8;
        mw[1] = b'0' + (hm % 10) as u8;
        let rows: [(&[u8], &[u8]); 3] =
            [(b"Hour", hour.get()), (b"Minute", &mw), (b"Day", &dw[..dn])];
        if let Some(c) = self.card_at(f, cx, y, 4) {
            for (k, (name, value)) in rows.iter().enumerate() {
                if let Some(r) = c.row(k as u16) {
                    stepper_row(f, cx, r, name, value);
                }
            }
            if let Some(r) = c.row(3) {
                let t = rp_app::clock::time(hm, cx.clock12);
                kit::row_words(f, cx, r, 0, b"Set the clock", t.get(), b"", DIM);
                kit::gel(f, cx, set_key(r), b"SET", self.clock_hand.is_some());
            }
        }
        for k in 0..3u8 {
            let ry = y + 4 + i32::from(k) * rh;
            let (minus, plus) = stepper_keys(row);
            self.target(Hit::ClockStep(k, false), minus, ry + i32::from(minus.y));
            self.target(Hit::ClockStep(k, true), plus, ry + i32::from(plus.y));
        }
        let sk = set_key(row);
        self.target(Hit::ClockSet, sk, y + 4 + 3 * rh + i32::from(sk.y));
        y += 4 * rh + 8 + 10;
        // The zone: Calendar's and Today's, one record.
        head(f, self, &mut y, b"TIME ZONE");
        if let Some(r0) = self.card_at(f, cx, y, 1).and_then(|c| c.row(0)) {
            let (zone, guessed) = device_zone(cx);
            let mut name = [0u8; 48];
            let n = zone.map_or(0, |z| z.name(&mut name));
            let city = city_words(&mut name[..n]);
            kit::row_words(
                f,
                cx,
                r0,
                0,
                b"Time zone",
                if guessed {
                    b"From your PC; tap for another"
                } else {
                    b"Chosen; tap for the next"
                },
                if n == 0 { b"UTC" } else { city },
                DIM,
            );
        }
        self.target(Hit::ClockZone, row, y + 4);
        y += rh + 8 + 10;
        // The alarms.
        head(f, self, &mut y, b"ALARMS");
        let (alarms, n) = alarms_of(cx);
        let open = self.alarm_open.filter(|&k| usize::from(k) < n);
        let extra = if open.is_some() { 5 } else { 0 };
        let more = usize::from(n < rp_pim::alarm::MAX);
        let rows_n = (n + extra + more) as u16;
        if rows_n > 0
            && let Some(c) = self.card_at(f, cx, y, rows_n)
        {
            let mut at = 0u16;
            for (k, a) in alarms[..n].iter().enumerate() {
                if let Some(r) = c.row(at) {
                    let t = rp_app::clock::time(a.minute, cx.clock12);
                    let mut w = [0u8; 28];
                    let wn = rp_pim::alarm::days_words(a.days, &mut w);
                    kit::row_words(
                        f,
                        cx,
                        r,
                        0,
                        t.get(),
                        &w[..wn],
                        if a.on { b"ON" } else { b"OFF" },
                        if a.on { kit::DONE } else { DIM },
                    );
                }
                at += 1;
                if open == Some(k as u8) {
                    if let Some(r) = c.row(at) {
                        kit::text(f, r.x + 12, r.y + 32, cx.fonts.ui, TEXT, b"Rings");
                        switch(f, cx, switch_rect(r), a.on);
                    }
                    let hour = rp_app::clock::hour(a.minute / 60, cx.clock12);
                    let mut am = [0u8; 2];
                    am[0] = b'0' + (a.minute % 60 / 10) as u8;
                    am[1] = b'0' + (a.minute % 10) as u8;
                    if let Some(r) = c.row(at + 1) {
                        stepper_row(f, cx, r, b"Hour", hour.get());
                    }
                    if let Some(r) = c.row(at + 2) {
                        stepper_row(f, cx, r, b"Minute (5s)", &am);
                    }
                    if let Some(r) = c.row(at + 3) {
                        const DAYS: [&[u8]; 7] = [b"M", b"T", b"W", b"T", b"F", b"S", b"S"];
                        let strip = day_strip(r);
                        for (d, l) in DAYS.iter().enumerate() {
                            let cr = kit::chip(strip, 7, d);
                            kit::gel(f, cx, cr, l, a.days & (1 << d) != 0);
                        }
                    }
                    if let Some(r) = c.row(at + 4) {
                        kit::row_words(
                            f,
                            cx,
                            r,
                            0,
                            b"Delete this alarm",
                            b"Taken away at once",
                            b"DELETE",
                            DIM,
                        );
                    }
                    at += 5;
                }
            }
            if more == 1
                && let Some(r) = c.row(at)
            {
                kit::row_words(
                    f,
                    cx,
                    r,
                    0,
                    b"New alarm",
                    b"7:00 AM on weekdays, then set it",
                    b"+",
                    kit::DONE,
                );
            }
        }
        let mut ry = y + 4;
        for k in 0..n as u8 {
            self.target(Hit::Alarm(k), row, ry);
            ry += rh;
            if open == Some(k) {
                self.target(Hit::AlarmOn, row, ry);
                let (minus, plus) = stepper_keys(row);
                for (s, step_y) in [(0u8, ry + rh), (1, ry + 2 * rh)] {
                    self.target(Hit::AlarmStep(s, false), minus, step_y + i32::from(minus.y));
                    self.target(Hit::AlarmStep(s, true), plus, step_y + i32::from(plus.y));
                }
                let strip = day_strip(row);
                for d in 0..7u8 {
                    let cr = kit::chip(strip, 7, usize::from(d));
                    self.target(Hit::AlarmDay(d), cr, ry + 3 * rh + i32::from(cr.y));
                }
                self.target(Hit::AlarmDelete, row, ry + 4 * rh);
                ry += 5 * rh;
            }
        }
        if more == 1 {
            self.target(Hit::AlarmNew, row, ry);
        }
        y += i32::from(rows_n) * rh + 8 + 10;
        self.list.fit((y - top) as u16, view.h);
        self.list.close(f, cx, view, outer);
    }

    /// Game `k`'s folder's next piece asked to go ("0 <name>").
    fn ask_port_drop(&mut self, k: u8) {
        let name = self.ports[usize::from(k)];
        let mut arg = [0u8; 64];
        arg[..2].copy_from_slice(b"0 ");
        let nm = name.get();
        let n = nm.len().min(62);
        arg[2..2 + n].copy_from_slice(&nm[..n]);
        self.ask = Some(NetAsk {
            what: b"CARDPORTDEL",
            arg: Text::of(&arg[..2 + n]),
        });
    }

    /// The hand-set time's hour, minute or day stepped (from the clock's
    /// at the first step; the hour and minute go round, the day doesn't
    /// stop).
    fn step_hand(&mut self, cx: &Ctx, what: u8, up: bool) {
        let (mut day, minute) = self.clock_hand.unwrap_or((cx.now.day, cx.now.minute));
        let (mut h, mut m) = (i32::from(minute / 60), i32::from(minute % 60));
        let by = if up { 1 } else { -1 };
        match what {
            0 => h = (h + by).rem_euclid(24),
            1 => m = (m + by).rem_euclid(60),
            _ => day += by,
        }
        self.clock_hand = Some((day, (h * 60 + m) as u16));
    }

    /// A tap in the open alarm's settings, or New alarm: kept at once.
    fn alarm_tap(&mut self, cx: &Ctx, h: Hit) {
        let (alarms, n) = alarms_of(cx);
        let Some(cell) = cx.pim else { return };
        let Ok(mut guard) = cell.try_borrow_mut() else {
            return;
        };
        let Some(store) = guard.as_mut() else { return };
        let (today, now) = (cx.now.day, cx.now.minute);
        if h == Hit::AlarmNew {
            if n < rp_pim::alarm::MAX
                && rp_pim::alarm::keep(store, &rp_pim::alarm::Alarm::NEW, today, now).is_some()
            {
                self.alarm_open = Some(n as u8);
            }
            return;
        }
        let Some(k) = self.alarm_open.map(usize::from).filter(|&k| k < n) else {
            return;
        };
        let mut a = alarms[k];
        match h {
            Hit::AlarmOn => a.on = !a.on,
            Hit::AlarmStep(0, up) => {
                let hr = (i32::from(a.minute / 60) + if up { 1 } else { -1 }).rem_euclid(24);
                a.minute = (hr * 60) as u16 + a.minute % 60;
            }
            Hit::AlarmStep(_, up) => {
                let m = (i32::from(a.minute % 60) / 5 * 5 + if up { 5 } else { -5 }).rem_euclid(60);
                a.minute = a.minute / 60 * 60 + m as u16;
            }
            Hit::AlarmDay(d) => a.days ^= 1 << d,
            Hit::AlarmDelete => {
                rp_pim::alarm::remove(store, a.id);
                self.alarm_open = None;
                return;
            }
            _ => return,
        }
        // A change switches it on (as a phone's clock does).
        if !matches!(h, Hit::AlarmOn) {
            a.on = true;
        }
        if rp_pim::alarm::keep(store, &a, today, now).is_some() {
            did::stored(did::w(11));
        }
    }

    /// Owner (R783; Windows Mobile 5's Owner Information): who the device
    /// belongs to, a field a row, typed in place (the keyboard each field
    /// wants: a phone's pad, an e-mail's `@`). Kept in the organiser's
    /// store as every app's settings are (`rp_app::menu::save`), each
    /// letter as typed, so nothing is lost to a reset.
    fn owner_page(&mut self, f: &mut Frame, cx: &Ctx) {
        if !self.owner_read {
            self.owner_read = true;
            let mut b = [0u8; OWNER_BYTES];
            if rp_app::menu::load(cx, b"Owner", &mut b) {
                self.owner = owner_of(&b);
            }
        }
        kit::large_title(
            f,
            cx,
            36,
            b"Owner",
            kit::tagline(b"Who it belongs to"),
            tint::WEATHER,
        );
        let view = self.view;
        let outer = self.list.window(f, view);
        let top = i32::from(view.y) - self.list.offset();
        self.top = top;
        let row = Rect::new(MARGIN, 0, WIDE, kit::ROW);
        let mut y = top + 4;
        if let Ok(sy) = u16::try_from(y)
            && self.list.shows(view, y, 22)
        {
            kit::section(f, cx, sy, b"OWNER INFORMATION", DIM);
        }
        y += 24;
        let n = OWNER_FIELDS.len() as u16;
        if let Some(c) = self.card_at(f, cx, y, n) {
            for (k, (label, _)) in OWNER_FIELDS.iter().enumerate() {
                let Some(r) = c.row(k as u16) else { continue };
                let on = self.owner_at == Some(k as u8);
                kit::text(f, r.x + 12, r.y + 28, cx.fonts.label, DIM, label);
                let v = self.owner[k].get();
                if on {
                    let at = Rect::new(r.x + 96, r.y + 2, r.w - 100, r.h - 4);
                    kit::typed(f, cx, at, v, b"", true);
                    continue;
                }
                let (words, col): (&[u8], Argb) = if v.is_empty() {
                    (b"Tap to add", DIM)
                } else {
                    (v, TEXT)
                };
                let x = r.x + 110;
                kit::fitted(f, x, r.y + 29, cx.fonts.ui, col, words, r.w - 124);
            }
        }
        for k in 0..n {
            self.target(
                Hit::OwnerField(k as u8),
                row,
                y + 4 + i32::from(k) * i32::from(kit::ROW),
            );
        }
        y += i32::from(n) * i32::from(kit::ROW) + 8 + 10;
        // R784: the lock (look B, the shell's pad; the PIN is the shell's,
        // never this program's).
        if let Ok(sy) = u16::try_from(y)
            && self.list.shows(view, y, 22)
        {
            kit::section(f, cx, sy, b"LOCK", DIM);
        }
        y += 24;
        let kept = pin_kept(cx);
        let after = self.lock_after_index(cx);
        let mut words = [0u8; 16];
        let rows: [LockRow<'_>; 4] = [
            (
                Hit::LockPin,
                if kept { b"Change PIN" } else { b"Set a PIN" },
                b"Asked when it wakes after the time below",
                if kept { b"On" } else { b"Off" },
            ),
            (
                Hit::LockAfter,
                b"Lock after",
                b"Unused this long",
                lock_after_words(after, &mut words),
            ),
            (Hit::LockOff, b"Turn PIN off", b"Your PIN asked first", b""),
            (Hit::LockNow, b"Lock now", b"The PIN to open it again", b""),
        ];
        let shown = if kept { 4 } else { 1 };
        if let Some(c) = self.card_at(f, cx, y, shown) {
            for (k, (_, name, note, value)) in rows.iter().take(usize::from(shown)).enumerate() {
                if let Some(r) = c.row(k as u16) {
                    kit::row_words(f, cx, r, 0, name, note, value, DIM);
                }
            }
        }
        for (k, (hit, ..)) in rows.iter().take(usize::from(shown)).enumerate() {
            self.target(*hit, row, y + 4 + k as i32 * i32::from(kit::ROW));
        }
        y += i32::from(shown) * i32::from(kit::ROW) + 8 + 10;
        self.list.fit((y - top) as u16, view.h);
        self.list.close(f, cx, view, outer);
    }

    /// Memory & programs (R783; Windows Mobile 5's Memory applet, its
    /// Main and Storage Card tabs): the RAM in use and the card's space,
    /// each a row with its bar. Windows Mobile split RAM between storage
    /// and programs and showed both; ours keeps no files in RAM, so it is
    /// one figure. The card's free space is counted a piece a question
    /// when the card can't say it at once (the row says "Counting").
    fn memory_page(&mut self, f: &mut Frame, cx: &Ctx) {
        did::shown(did::w(12));
        kit::large_title(
            f,
            cx,
            36,
            b"Memory & programs",
            kit::tagline(b"Storage and RAM in use"),
            tint::WEATHER,
        );
        let view = self.view;
        let outer = self.list.window(f, view);
        let top = i32::from(view.y) - self.list.offset();
        self.top = top;
        let mut y = top + 4;
        let head = |f: &mut Frame, s: &Self, y: &mut i32, words: &[u8]| {
            if let Ok(sy) = u16::try_from(*y)
                && s.list.shows(view, *y, 22)
            {
                kit::section(f, cx, sy, words, DIM);
            }
            *y += 24;
        };
        let space = self.space;
        head(f, self, &mut y, b"MEMORY");
        if let Some(r0) = self.card_at(f, cx, y, 1).and_then(|c| c.row(0)) {
            let (mut a, mut b) = ([0u8; 24], [0u8; 12]);
            let (note, value): (&[u8], &[u8]) = match space {
                Some((.., free, all)) if all > 0 => {
                    let used = u64::from(all.saturating_sub(free));
                    (
                        of_words(used, u64::from(all), b" in use", &mut a),
                        size_words(u64::from(free), b" free", &mut b),
                    )
                }
                _ => (b"Asking", b""),
            };
            let (used, all) = match space {
                Some((.., free, all)) => (u64::from(all.saturating_sub(free)), u64::from(all)),
                None => (0, 0),
            };
            kit::meter_row(f, cx, r0, b"RAM", note, value, used, all);
        }
        y += i32::from(kit::ROW) + 8 + 10;
        head(f, self, &mut y, b"STORAGE");
        if let Some(r0) = self.card_at(f, cx, y, 1).and_then(|c| c.row(0)) {
            let (mut a, mut b) = ([0u8; 24], [0u8; 12]);
            let (note, value): (&[u8], &[u8]) = match space {
                None => (b"Asking", b""),
                Some((0, ..)) => (b"No card in", b""),
                Some((_, _, false, ..)) => (b"Counting", b""),
                Some((all, free, true, ..)) => (
                    of_words(all - free.min(all), all, b" in use", &mut a),
                    size_words(free, b" free", &mut b),
                ),
            };
            let (used, all) = match space {
                Some((all, free, true, ..)) => (all - free.min(all), all),
                _ => (0, 0),
            };
            kit::meter_row(f, cx, r0, b"SD card", note, value, used, all);
        }
        y += i32::from(kit::ROW) + 8 + 10;
        // Remove programs (Windows Mobile 5's Remove Programs): the
        // card's games, each one's folder taken away whole. The built-in
        // apps are the OS itself and aren't listed.
        head(f, self, &mut y, b"GAMES ON THE CARD");
        let n = usize::from(self.ports_n);
        let rows = n.max(1) as u16;
        if let Some(c) = self.card_at(f, cx, y, rows) {
            if n == 0
                && let Some(r) = c.row(0)
            {
                let (t, note): (&[u8], &[u8]) = if !self.ports_read {
                    (b"Asking the card", b"")
                } else {
                    (
                        b"No games on the card",
                        b"A game goes in Ports, a folder each",
                    )
                };
                kit::row_words(f, cx, r, 0, t, note, b"", DIM);
            }
            for k in 0..n {
                let Some(r) = c.row(k as u16) else { continue };
                let mut nw = [0u8; 40];
                let (note, value, vc): (&[u8], &[u8], Argb) = if self.port_going == Some(k as u8) {
                    (pieces_words(self.port_files, &mut nw), b"...", DIM)
                } else if self.port_sure == Some(k as u8) {
                    (b"Tap again: it and all its files go", b"SURE?", kit::DONE)
                } else if let Some(why) = self.port_said.filter(|_| k == 0) {
                    (why, b"DELETE", DIM)
                } else {
                    (b"In Ports on the card", b"DELETE", DIM)
                };
                kit::row_words(f, cx, r, 0, self.ports[k].get(), note, value, vc);
            }
        }
        let row = Rect::new(MARGIN, 0, WIDE, kit::ROW);
        for k in 0..n as u8 {
            self.target(
                Hit::Port(k),
                row,
                y + 4 + i32::from(k) * i32::from(kit::ROW),
            );
        }
        y += i32::from(rows) * i32::from(kit::ROW) + 8 + 10;
        self.list.fit((y - top) as u16, view.h);
        self.list.close(f, cx, view, outer);
    }

    /// The lock's idle time's index ([`rp_app::system::LOCK_AFTER_MIN`]),
    /// read from the store the first time (R784).
    fn lock_after_index(&mut self, cx: &Ctx) -> u8 {
        if let Some(i) = self.lock_after {
            return i;
        }
        let mut b = [rp_app::system::LOCK_AFTER_DEFAULT];
        if !rp_app::menu::load(cx, rp_app::system::LOCK_AFTER_NAME, &mut b) {
            b[0] = rp_app::system::LOCK_AFTER_DEFAULT;
        }
        let i = b[0].min(rp_app::system::LOCK_AFTER_MIN.len() as u8 - 1);
        self.lock_after = Some(i);
        i
    }

    /// The lock's idle time stepped (`by`, around the list) and kept.
    fn step_lock_after(&mut self, cx: &Ctx, by: i8) -> Reply {
        let n = rp_app::system::LOCK_AFTER_MIN.len() as i8;
        let i = (self.lock_after_index(cx) as i8 + by).rem_euclid(n) as u8;
        self.lock_after = Some(i);
        if rp_app::menu::save(cx, rp_app::system::LOCK_AFTER_NAME, &[i]) {
            did::stored(did::w(4));
        }
        Reply::Redraw
    }

    /// The details kept (R783), as they stand.
    fn keep_owner(&mut self, cx: &Ctx) {
        let mut b = [0u8; OWNER_BYTES];
        let n = owner_record(&self.owner, &mut b);
        if rp_app::menu::save(cx, b"Owner", &b[..n]) {
            did::stored(did::w(6));
        }
    }

    /// The clock face's time on battery or on the dock stepped (`by` +1 or
    /// -1, around the list), asked for (R783).
    fn step_idle(&mut self, docked: bool, by: i8) -> Reply {
        let mut p = self.sys.power;
        let (at, n) = if docked {
            (&mut p.docked, Power::DOCKED_S.len() as u8)
        } else {
            (&mut p.battery, Power::BATTERY_S.len() as u8)
        };
        *at = ((i16::from(*at) + i16::from(by)).rem_euclid(i16::from(n))) as u8;
        self.queue(Change::Power(p));
        Reply::Redraw
    }

    /// The volume under the pen at `x`, asked for (to the nearest tenth,
    /// as the D-pad steps it; R781).
    fn volume_to(&mut self, x: u16) -> Reply {
        let Some(r) = self.nav.find(Hit::Volume) else {
            return Reply::Nothing;
        };
        let v = kit::slider_at(slider_track(r), x);
        if v == self.sys.volume && !self.sys.muted {
            return Reply::Nothing;
        }
        self.queue(Change::Volume(v));
        Reply::Redraw
    }

    fn screen_page(&mut self, f: &mut Frame, cx: &Ctx) {
        kit::large_title(
            f,
            cx,
            36,
            b"Screen & region",
            kit::tagline(b"Region, the pen lined up, the test tools"),
            tint::WEATHER,
        );
        let view = self.view;
        let outer = self.list.window(f, view);
        let top = i32::from(view.y) - self.list.offset();
        self.top = top;
        let mut y = top + 4;
        // REGION (Windows Mobile's Regional Settings: a locale's list of
        // formats to pick one by one): ours follows the weather place's
        // country, units, date order and clock at once, each one
        // changeable; kept where the weather's place is chosen, so this
        // row opens it there rather than keeping a second copy.
        if let Ok(sy) = u16::try_from(y)
            && self.list.shows(view, y, 22)
        {
            kit::section(f, cx, sy, b"REGION", DIM);
        }
        y += 24;
        let h = i32::from(kit::ROW) + 8;
        if self.list.shows(view, y, h)
            && let Some(r) = kit::group_at(f, cx, MARGIN, y, WIDE, 1, 0).and_then(|c| c.row(0))
        {
            kit::row_words(
                f,
                cx,
                r,
                0,
                b"Region, units and clock",
                b"Country, F or C, date order, 12 or 24 hours",
                b">",
                DIM,
            );
        }
        self.target(Hit::Region, Rect::new(MARGIN, 0, WIDE, kit::ROW), y + 4);
        y += h + 10;
        for (head, tools) in [
            (
                &b"SCREEN"[..],
                &[(
                    rp_app::system::TOOL_ALIGN,
                    &b"Align screen"[..],
                    &b"Tap the targets to line up the pen"[..],
                )][..],
            ),
            (
                b"TESTS",
                &[
                    (
                        rp_app::system::TOOL_COMPARE,
                        &b"Wallpaper compare"[..],
                        &b"Dithered or plain 16 bits, a tap each"[..],
                    ),
                    (
                        rp_app::system::TOOL_SKY,
                        b"Sky test",
                        b"Today's sky, the next weather a tap",
                    ),
                ][..],
            ),
        ] {
            if let Ok(sy) = u16::try_from(y)
                && self.list.shows(view, y, 22)
            {
                kit::section(f, cx, sy, head, DIM);
            }
            y += 24;
            let rows = tools.len() as u16;
            let h = i32::from(rows) * i32::from(kit::ROW) + 8;
            let card = if self.list.shows(view, y, h) {
                kit::group_at(f, cx, MARGIN, y, WIDE, rows, 0)
            } else {
                None
            };
            for (row, &(n, name, note)) in tools.iter().enumerate() {
                if let Some(r) = card.and_then(|c| c.row(row as u16)) {
                    kit::row_words(f, cx, r, 0, name, note, b">", DIM);
                }
                self.target(
                    Hit::Tool(n),
                    Rect::new(MARGIN, 0, WIDE, kit::ROW),
                    y + 4 + row as i32 * i32::from(kit::ROW),
                );
            }
            y += h + 10;
        }
        let content = (y - top) as u16;
        self.list.fit(content, view.h);
        self.list.close(f, cx, view, outer);
    }

    fn background(&mut self, f: &mut Frame, cx: &Ctx) {
        self.next_style(cx);
        kit::large_title(
            f,
            cx,
            36,
            b"App background",
            kit::tagline(b"Behind every app's glass"),
            tint::WEATHER,
        );
        let view = self.view;
        let outer = self.list.window(f, view);
        let top = i32::from(view.y) - self.list.offset();
        self.top = top;
        let b = self.drag.unwrap_or(self.sys.backdrop);
        let ring = |f: &mut Frame, r: Rect| {
            // The one in use, ringed in white (as the wallpaper's tile).
            for g in [1u16, 2, 3] {
                f.push(Cmd::Outline {
                    r: Rect::new(
                        r.x.saturating_sub(g),
                        r.y.saturating_sub(g),
                        r.w + 2 * g,
                        r.h + 2 * g,
                    ),
                    color: kit::keep(0xFFFF_FFFF),
                });
            }
        };
        // The styles.
        let grid_h = 2 * (STYLE.1 + STYLE_GAP);
        let panel = Rect::new(MARGIN, 0, WIDE, grid_h + 50);
        let py = top + 4;
        if self.list.shows(view, py, i32::from(panel.h)) {
            kit::panel_at(f, cx, panel.x, py, panel.w, panel.h);
        }
        if let Ok(hy) = u16::try_from(py + 30) {
            kit::text(f, MARGIN + 14, hy, cx.fonts.ui, TEXT, b"Style");
            kit::right(
                f,
                MARGIN + WIDE - 14,
                hy,
                cx.fonts.ui,
                DIM,
                Style::NAMES[b.style as usize].as_bytes(),
            );
        }
        let gy = py + 46;
        for n in 0..Style::ALL.len() {
            let t = Self::style_tile(n);
            let ty = gy + i32::from(t.y);
            self.target(Hit::Style(n as u8), t, ty);
            if !self.list.shows(view, ty, i32::from(t.h)) {
                continue;
            }
            let Ok(y) = u16::try_from(ty) else { continue };
            let pic = Rect::new(t.x, y, t.w, t.h);
            match self.styles[n] {
                Some(p) => f.push(Cmd::Pic16 {
                    x: pic.x,
                    y: pic.y as i16,
                    pic: p,
                }),
                None => kit::key(f, cx, pic, KeyState::Rest),
            }
            if Style::ALL[n] == b.style {
                ring(f, pic);
            }
        }
        // The lightness; then each app its own color, or all in one.
        let mut y = py + i32::from(panel.h) + 12;
        let g = Rect::new(MARGIN, 0, WIDE, 2 * kit::ROW + 8);
        if let Some(card) = self.card_at(f, cx, y, 2) {
            if let Some(r0) = card.row(0) {
                kit::text(f, r0.x + 12, r0.y + 32, cx.fonts.ui, TEXT, b"Lightness");
                slider(f, cx, slider_track(r0), b.lightness);
            }
            if let Some(r1) = card.row(1) {
                kit::row_words(f, cx, r1, 0, b"A color for each app", b"", b"", DIM);
                switch(f, cx, switch_rect(r1), b.per_app);
            }
        }
        let row = Rect::new(MARGIN, 0, WIDE, kit::ROW);
        self.target(Hit::Lightness, row, y + 4);
        self.target(Hit::PerApp, row, y + 4 + i32::from(kit::ROW));
        y += i32::from(g.h) + 12;
        if b.per_app {
            if let Ok(sy) = u16::try_from(y + 16)
                && self.list.shows(view, y, 24)
            {
                kit::text(
                    f,
                    MARGIN + 4,
                    sy,
                    cx.fonts.label,
                    DIM,
                    b"EACH APP KEEPS ITS OWN COLOR",
                );
            }
            y += 32;
        } else {
            // The one color: the wallpaper's, a swatch, or any hue.
            let panel = Rect::new(MARGIN, 0, WIDE, 46 + 88 + 14 + 40 + 8);
            if self.list.shows(view, y, i32::from(panel.h)) {
                kit::panel_at(f, cx, panel.x, y, panel.w, panel.h);
            }
            if let Ok(hy) = u16::try_from(y + 30) {
                kit::text(f, MARGIN + 14, hy, cx.fonts.ui, TEXT, b"Color");
                let name: &[u8] = match b.color {
                    Color::Wallpaper => b"Matches the wallpaper",
                    c => SWATCHES
                        .iter()
                        .find(|s| s.1 == c)
                        .map_or(&b"Your own"[..], |s| s.0.as_bytes()),
                };
                kit::right(f, MARGIN + WIDE - 14, hy, cx.fonts.ui, DIM, name);
            }
            let cy = y + 46;
            let m = Rect::new(MARGIN + 12, 0, 180, 40);
            if let Some(r) = at(m, cy, view) {
                let on = b.color == Color::Wallpaper;
                kit::key(f, cx, r, if on { KeyState::On } else { KeyState::Rest });
                kit::centred(f, r, r.y + 26, cx.fonts.ui, TEXT, b"Match wallpaper");
            }
            self.target(Hit::Match, m, cy);
            for (i, (_, c)) in SWATCHES.iter().enumerate() {
                let s = Rect::new(MARGIN + 208 + (i % 4) as u16 * 58, 0, 44, 40);
                let sy = cy + (i / 4) as i32 * 48;
                if let Some(r) = at(s, sy, view) {
                    kit::round_rect(f, cx, r, kit::keep(c.tint(0)));
                    if *c == b.color {
                        ring(f, r);
                    }
                }
                self.target(Hit::Swatch(i as u8), s, sy);
            }
            let hy = cy + 88 + 14;
            let target = Rect::new(MARGIN + 102, 0, HUE_PIECES * HUE_PIECE + 16, 40);
            if let Some(r) = at(target, hy, view) {
                kit::text(f, MARGIN + 14, r.y + 25, cx.fonts.ui, DIM, b"Any hue");
                let strip = Self::hue_strip(r);
                for k in 0..HUE_PIECES {
                    f.push(Cmd::Fill {
                        r: Rect::new(strip.x + k * HUE_PIECE, strip.y, HUE_PIECE, strip.h),
                        color: kit::keep(Color::Hue((k * 6 + 3) as u8).tint(0)),
                    });
                }
                if let Color::Hue(h) = b.color {
                    let x = strip.x + u16::from(h) * strip.w / 180;
                    kit::key(
                        f,
                        cx,
                        Rect::new(x.saturating_sub(11), strip.y - 5, 22, 26),
                        KeyState::On,
                    );
                }
            }
            self.target(Hit::Hue, target, hy);
            y += i32::from(panel.h) + 12;
        }
        y += 4;
        self.list.fit((y - top) as u16, view.h);
        self.list.close(f, cx, view, outer);
    }

    /// The hue under the pen at `x`, asked for.
    fn hue_to(&mut self, x: u16) -> Reply {
        let Some(r) = self.nav.find(Hit::Hue) else {
            return Reply::Nothing;
        };
        let strip = Self::hue_strip(r);
        let at = u32::from(x.clamp(strip.x, strip.x + strip.w - 1) - strip.x);
        let h = (at * 180 / u32::from(strip.w)) as u8;
        let shown = self.drag.unwrap_or(self.sys.backdrop);
        if self.hue_sliding {
            if shown.color != Color::Hue(h) {
                self.drag = Some(AppBackground {
                    color: Color::Hue(h),
                    ..shown
                });
                self.styles_wait = true;
            }
            return Reply::Redraw;
        }
        if self.sys.backdrop.color == Color::Hue(h) {
            self.drag = None;
            return Reply::Redraw;
        }
        // Shown until the shell's answer brings it (`system`).
        self.drag = Some(AppBackground {
            color: Color::Hue(h),
            ..shown
        });
        self.queue(Change::BackdropColor(Color::Hue(h)));
        Reply::Redraw
    }

    /// The lightness under the pen at `x`, asked for (to the nearest tenth,
    /// as the D-pad steps it).
    fn lightness_to(&mut self, x: u16) -> Reply {
        let Some(r) = self.nav.find(Hit::Lightness) else {
            return Reply::Nothing;
        };
        let t = slider_track(r);
        let v = (u32::from(x.clamp(t.x, t.x + t.w)) - u32::from(t.x)) * 100 / u32::from(t.w);
        let v = ((v + 5) / 10 * 10) as u8;
        let shown = self.drag.unwrap_or(self.sys.backdrop);
        if self.lightness_sliding {
            if shown.lightness != v {
                self.drag = Some(AppBackground {
                    lightness: v,
                    ..shown
                });
                self.styles_wait = true;
            }
            return Reply::Redraw;
        }
        if v == self.sys.backdrop.lightness {
            self.drag = None;
            return Reply::Redraw;
        }
        // Shown until the shell's answer brings it (`system`).
        self.drag = Some(AppBackground {
            lightness: v,
            ..shown
        });
        self.queue(Change::BackdropLightness(v));
        Reply::Redraw
    }

    /// The brightness under the pen at `x`, asked for (to the nearest
    /// stop, as the D-pad steps it: tenths, and closer below the first).
    fn level_to(&mut self, x: u16) -> Reply {
        let Some(r) = self.nav.find(Hit::LightLevel) else {
            return Reply::Nothing;
        };
        let t = slider_track(r);
        let v = (u32::from(x.clamp(t.x, t.x + t.w)) - u32::from(t.x)) * 100 / u32::from(t.w);
        let v = light_level_at(v as u8);
        if v == self.sys.light_level {
            return Reply::Nothing;
        }
        self.queue(Change::LightLevel(v));
        Reply::Redraw
    }

    /// The contrast under the pen at `x`, asked for at its nearest step
    /// (the dial's quarter steps; each shows at once, the shell loading the
    /// wallpaper through the new curve).
    fn contrast_to(&mut self, x: u16) -> Reply {
        let Some(r) = self.nav.find(Hit::Contrast) else {
            return Reply::Nothing;
        };
        let t = slider_track(r);
        let v = (u32::from(x.clamp(t.x, t.x + t.w)) - u32::from(t.x)) * u32::from(CONTRAST_MAX);
        let v = ((v + u32::from(t.w) / 2) / u32::from(t.w)) as u8;
        self.set_contrast(v)
    }

    /// Contrast step `v` asked for (and RetroPane's picture, if the
    /// original was on: moving the dial means a curve is wanted).
    fn set_contrast(&mut self, v: u8) -> Reply {
        let v = v.min(CONTRAST_MAX);
        if v == self.sys.contrast && !self.sys.original {
            return Reply::Nothing;
        }
        if self.sys.original {
            self.queue(Change::Original(false));
        }
        if v != self.sys.contrast {
            self.queue(Change::Contrast(v));
        }
        Reply::Redraw
    }

    /// Leaving App background without Done: what it opened with, back.
    fn cancel_backdrop(&mut self) {
        let (now, was) = (self.sys.backdrop, self.was_backdrop);
        if now.lightness != was.lightness {
            self.queue(Change::BackdropLightness(was.lightness));
        }
        if now.style != was.style {
            self.queue(Change::BackdropStyle(was.style));
        }
        if now.per_app != was.per_app {
            self.queue(Change::BackdropPerApp(was.per_app));
        }
        if now.color != was.color {
            self.queue(Change::BackdropColor(was.color));
        }
    }

    // ---- Answering ----

    fn tap(&mut self, h: Hit, cx: &Ctx) -> Reply {
        match h {
            Hit::Find => {
                self.typing = true;
                Reply::Redraw
            }
            Hit::Tool(n) => {
                did::did(did::b(5));
                if n == rp_app::system::TOOL_ALIGN {
                    did::did(did::w(16));
                }
                Reply::Open(Place::Tool(n))
            }
            Hit::Region => {
                did::did(did::w(14));
                Reply::Open(Place::WeatherSettings)
            }
            Hit::Applet(k) => {
                let a = &APPLETS[usize::from(k)];
                match (a.page, a.opens) {
                    (Some(p), _) => {
                        self.go(p);
                        Reply::Redraw
                    }
                    (None, Some(place)) => {
                        match place {
                            Place::Bluetooth => did::did(did::w(18)),
                            Place::App(rp_app::system::WIRELESS) => did::did(did::w(19)),
                            _ => {}
                        }
                        Reply::Open(place)
                    }
                    (None, None) => Reply::Open(Place::NotYet(Name::of(a.name))),
                }
            }
            Hit::Desktop(k) => {
                let d = if k == 1 {
                    Desktop::Classic
                } else {
                    Desktop::Modern
                };
                if d != self.sys.desktop {
                    // (Motion stays as the user set it: finding 36)
                    self.queue(Change::Desktop(d));
                }
                Reply::Redraw
            }
            Hit::Look(i) => {
                self.queue(Change::Light(match i {
                    0 => Light::Auto,
                    1 => Light::Light,
                    _ => Light::Dark,
                }));
                Reply::Redraw
            }
            Hit::Motion(i) => {
                self.queue(Change::Motion(match i {
                    0 => Motion::Full,
                    1 => Motion::Calm,
                    _ => Motion::None,
                }));
                Reply::Redraw
            }
            Hit::Lists(i) => {
                self.queue(Change::SlideLists(i == 0));
                Reply::Redraw
            }
            Hit::Tile(n) => {
                let n = usize::from(n);
                if n == TILES - 1 {
                    self.go(Page::Own);
                } else {
                    self.draft_wall = if n == 0 {
                        Wallpaper::BuiltIn
                    } else {
                        Wallpaper::Pack((n - 1) as u8)
                    };
                    self.draft_own = None;
                    // At once (the user on the kit, 2026-12-05); Cancel
                    // puts the old one back.
                    let now = self.live_wall.unwrap_or(self.sys.wallpaper);
                    if self.draft_wall != now {
                        self.queue(Change::Wallpaper(self.draft_wall));
                        self.live_wall = Some(self.draft_wall);
                    }
                }
                Reply::Redraw
            }
            Hit::Style(n) => {
                if let Some(s) = Style::of(n) {
                    self.queue(Change::BackdropStyle(s));
                }
                Reply::Redraw
            }
            Hit::PerApp => {
                self.queue(Change::BackdropPerApp(!self.sys.backdrop.per_app));
                Reply::Redraw
            }
            Hit::Match => {
                self.queue(Change::BackdropColor(Color::Wallpaper));
                Reply::Redraw
            }
            Hit::Swatch(i) => {
                if let Some((_, c)) = SWATCHES.get(usize::from(i)) {
                    self.queue(Change::BackdropColor(*c));
                }
                Reply::Redraw
            }
            Hit::Headphones => {
                self.go(Page::Headphones);
                Reply::Redraw
            }
            Hit::PhoneSound(n) => {
                self.phones(self.sys.sounds.phones.chosen(n));
                Reply::Redraw
            }
            Hit::Glass(_)
            | Hit::Tone(_)
            | Hit::Hue
            | Hit::Lightness
            | Hit::LightLevel
            | Hit::Contrast
            | Hit::Volume => Reply::Nothing,
            Hit::Mute => {
                self.queue(Change::Mute(!self.sys.muted));
                Reply::Redraw
            }
            Hit::Reminders => {
                let mut v = self.sys.sounds;
                v.reminders = !v.reminders;
                self.queue(Change::Sounds(v));
                Reply::Redraw
            }
            Hit::AlarmsMuted => {
                let mut v = self.sys.sounds;
                v.alarms_through_mute = !v.alarms_through_mute;
                self.queue(Change::Sounds(v));
                Reply::Redraw
            }
            Hit::StartStop => {
                let mut v = self.sys.sounds;
                v.start_stop = !v.start_stop;
                self.queue(Change::Sounds(v));
                Reply::Redraw
            }
            Hit::MusicSound => Reply::Open(Place::AppSettings(rp_app::system::MUSIC)),
            Hit::StandbyBattery => self.step_idle(false, 1),
            Hit::StandbyDock => self.step_idle(true, 1),
            Hit::OwnerField(k) => {
                self.owner_at = Some(k);
                Reply::Redraw
            }
            Hit::LockPin => {
                did::did(did::w(4));
                Reply::Open(Place::Lock(rp_app::system::LOCK_SET))
            }
            Hit::LockOff => {
                did::did(did::w(4));
                Reply::Open(Place::Lock(rp_app::system::LOCK_OFF))
            }
            Hit::LockNow => {
                did::did(did::w(4));
                Reply::Open(Place::Lock(rp_app::system::LOCK_NOW))
            }
            Hit::LockAfter => self.step_lock_after(cx, 1),
            Hit::Button(k) => {
                self.queue(Change::Buttons(self.sys.buttons.stepped(usize::from(k), 1)));
                Reply::Redraw
            }
            Hit::KeySize(i) => {
                self.queue(Change::Keys(KeySize::of(i)));
                Reply::Redraw
            }
            Hit::Alphabet(k) => {
                self.queue(Change::Alphabets(self.sys.alphabets ^ (1 << k)));
                Reply::Redraw
            }
            Hit::StartEntry(k) => {
                self.queue(Change::StartHidden(self.sys.start_hidden ^ (1 << k)));
                Reply::Redraw
            }
            Hit::ClockStep(what, up) => {
                self.step_hand(cx, what, up);
                Reply::Redraw
            }
            Hit::ClockSet => {
                let (day, minute) = self.clock_hand.unwrap_or((cx.now.day, cx.now.minute));
                let m = (i64::from(day) * 1440 + i64::from(minute)).max(0) as u32;
                self.queue(Change::ClockSet(m));
                self.clock_hand = None;
                Reply::Redraw
            }
            Hit::ClockZone => {
                step_zone(cx, 1);
                Reply::Redraw
            }
            Hit::Alarm(k) => {
                self.alarm_open = if self.alarm_open == Some(k) {
                    None
                } else {
                    Some(k)
                };
                Reply::Redraw
            }
            Hit::Port(k) => {
                if self.port_going.is_none() && k < self.ports_n {
                    if self.port_sure == Some(k) {
                        self.port_sure = None;
                        self.port_said = None;
                        self.port_going = Some(k);
                        self.port_files = 0;
                        self.ask_port_drop(k);
                    } else {
                        self.port_sure = Some(k);
                    }
                }
                Reply::Redraw
            }
            Hit::AlarmOn
            | Hit::AlarmStep(..)
            | Hit::AlarmDay(_)
            | Hit::AlarmDelete
            | Hit::AlarmNew => {
                self.alarm_tap(cx, h);
                Reply::Redraw
            }
            Hit::Picture(i) => {
                let original = i == 1;
                if original != self.sys.original {
                    self.queue(Change::Original(original));
                }
                Reply::Redraw
            }
            Hit::CardOn(n) => {
                let mut t = self.sys.today;
                if t.toggle(usize::from(n)) {
                    self.sys.today = t;
                    self.queue(Change::Today(t));
                }
                Reply::Redraw
            }
            Hit::CardUp(n) | Hit::CardDown(n) => {
                let mut t = self.sys.today;
                if t.shift(usize::from(n), matches!(h, Hit::CardUp(_))) {
                    self.sys.today = t;
                    self.queue(Change::Today(t));
                }
                Reply::Redraw
            }
            Hit::Dim => {
                self.draft_dim = !self.draft_dim;
                self.queue(Change::DimAtNight(self.draft_dim));
                Reply::Redraw
            }
            Hit::OwnFile(k) => {
                let n = self.own[usize::from(k)].0;
                self.draft_own = Some(n);
                self.draft_wall = Wallpaper::Own;
                self.queue(Change::OwnWallpaper(n));
                self.live_own = true;
                self.live_wall = Some(Wallpaper::Own);
                self.go(Page::Wallpaper);
                Reply::Redraw
            }
        }
    }

    /// Done on the picker: the draft asked for, each part that changed.
    fn done(&mut self) {
        match (self.draft_wall, self.draft_own) {
            (Wallpaper::Own, Some(n)) if !self.live_own => self.queue(Change::OwnWallpaper(n)),
            (Wallpaper::Own, _) => {}
            (w, _) if w != self.sys.wallpaper && Some(w) != self.live_wall => {
                self.queue(Change::Wallpaper(w));
            }
            _ => {}
        }
        // The glass and the dimming were asked for as they changed.
    }

    fn back(&mut self) -> Reply {
        match self.page {
            Page::Home => Reply::Close,
            Page::Own => {
                self.go(Page::Wallpaper);
                Reply::Redraw
            }
            Page::Headphones => {
                self.go(Page::Sounds);
                Reply::Redraw
            }
            _ => {
                if self.page == Page::Wallpaper {
                    self.cancel_wallpaper();
                }
                if self.page == Page::Background {
                    self.cancel_backdrop();
                }
                self.go(Page::Home);
                Reply::Redraw
            }
        }
    }

    /// Leaving the picker without Done: the wallpaper it opened with, back.
    /// (An own picture picked over an own picture can't be: the shell keeps
    /// one converted own picture, so the new one stays; quality audit C107.)
    fn cancel_wallpaper(&mut self) {
        if self.live_wall.is_some_and(|w| w != self.was_wall) || self.live_own {
            self.queue(Change::Wallpaper(self.was_wall));
        }
        for k in 0..3 {
            if self.draft_glass[k] != self.was_glass[k] {
                self.queue(glass_change(k, self.was_glass[k]));
            }
        }
        self.draft_glass = self.was_glass;
        if self.draft_dim != self.was_dim {
            self.queue(Change::DimAtNight(self.was_dim));
            self.draft_dim = self.was_dim;
        }
        self.live_own = false;
        self.live_wall = None;
    }

    /// The glass slider the D-pad's focus is on, if one.
    fn glass_focused(&self) -> Option<u8> {
        let at = self.focus.rect()?;
        (0..3).find(|&k| self.nav.find(Hit::Glass(k)) == Some(at))
    }

    fn slide_to(&mut self, x: u16) -> Reply {
        // The slider's row on the screen now.
        let k = self.slide_k;
        let Some(r) = self.nav.find(Hit::Glass(k)) else {
            return Reply::Nothing;
        };
        let Ok(y) = u16::try_from(i32::from(r.y) + self.top) else {
            return Reply::Nothing;
        };
        let t = slider_track(Rect::new(r.x, y, r.w, r.h));
        let v = (u32::from(x.clamp(t.x, t.x + t.w)) - u32::from(t.x)) * 100 / u32::from(t.w);
        // To the nearest tenth: the shell made the glass's records at
        // eleven steps of each once (rp_shell::glass), so the slider shows
        // exactly the glass that will be drawn.
        let v = ((v + 5) / 10 * 10) as u8;
        if v == self.draft_glass[usize::from(k)] {
            return Reply::Nothing;
        }
        self.live_glass(k, v);
        Reply::Redraw
    }

    /// The next tile's picture to ask for, if any.
    fn next_thumb(&mut self) {
        if self.page != Page::Wallpaper || self.asking || self.ask.is_some() {
            return;
        }
        while usize::from(self.thumb_next) < TILES - 1 {
            let n = usize::from(self.thumb_next);
            if self.thumbs[n].is_none() && self.tile_there(n) {
                self.ask = Some(NetAsk {
                    what: b"CARDPACK",
                    arg: Text::of(&thumb_stem(n)),
                });
                return;
            }
            self.thumb_next += 1;
        }
    }

    /// A tile's planes unpacked into a picture.
    fn take_thumb(&mut self, body: &[u8], cx: &Ctx) {
        let n = usize::from(self.thumb_next);
        self.thumb_next += 1;
        let Some(pics) = cx.pics else { return };
        let Some(p) = pics.alloc(THUMB.0 / 2, THUMB.1) else {
            return;
        };
        let mut ok = false;
        let scratch = &mut self.thumb_buf;
        pics.write(p, |px| ok = unpack_tile(body, scratch, px));
        if !ok {
            pics.free(p);
            return;
        }
        if let Some(slot) = self.thumbs.get_mut(n) {
            *slot = Some(p);
        }
    }

    /// The card's picture list ("n|name" lines).
    fn take_own(&mut self, body: &[u8]) {
        self.own_read = true;
        self.own_n = 0;
        for line in body.split(|&c| c == b'\n') {
            let mut parts = line.splitn(2, |&c| c == b'|');
            let (Some(n), Some(name)) = (parts.next(), parts.next()) else {
                continue;
            };
            let Some(n) = core::str::from_utf8(n)
                .ok()
                .and_then(|n| n.parse::<u16>().ok())
            else {
                continue;
            };
            if usize::from(self.own_n) < OWN_MAX {
                self.own[usize::from(self.own_n)] = (n, Text::of(name));
                self.own_n += 1;
            }
        }
    }

    fn key(&mut self, k: Key, cx: &Ctx) -> Reply {
        match k {
            Key::SoftRight => {
                if self.page == Page::Wallpaper {
                    self.done();
                    self.go(Page::Home);
                    return Reply::Redraw;
                }
                if self.page == Page::Background {
                    // Done: every choice was taken as it was made.
                    self.go(Page::Home);
                    return Reply::Redraw;
                }
                Reply::Nothing
            }
            Key::SoftLeft => {
                if self.page == Page::Wallpaper {
                    // Back: the draft dropped, the wallpaper put back.
                    self.cancel_wallpaper();
                    self.go(Page::Home);
                    return Reply::Redraw;
                }
                if self.page == Page::Background {
                    self.cancel_backdrop();
                    self.go(Page::Home);
                    return Reply::Redraw;
                }
                self.back()
            }
            Key::Left | Key::Right
                if let Some(b) = (0..3u8).find(|&b| {
                    self.focus.rect().is_some()
                        && self.focus.rect() == self.nav.find(Hit::Button(b))
                }) =>
            {
                let by = if k == Key::Left { -1 } else { 1 };
                self.queue(Change::Buttons(
                    self.sys.buttons.stepped(usize::from(b), by),
                ));
                Reply::Redraw
            }
            Key::Left | Key::Right
                if self.focus.rect().is_some()
                    && self.focus.rect() == self.nav.find(Hit::ClockZone) =>
            {
                step_zone(cx, if k == Key::Left { -1 } else { 1 });
                Reply::Redraw
            }
            Key::Left | Key::Right
                if self.focus.rect().is_some()
                    && self.focus.rect() == self.nav.find(Hit::LockAfter) =>
            {
                self.step_lock_after(cx, if k == Key::Left { -1 } else { 1 })
            }
            Key::Left | Key::Right
                if self.focus.rect().is_some()
                    && (self.focus.rect() == self.nav.find(Hit::StandbyBattery)
                        || self.focus.rect() == self.nav.find(Hit::StandbyDock)) =>
            {
                let docked = self.focus.rect() == self.nav.find(Hit::StandbyDock);
                self.step_idle(docked, if k == Key::Left { -1 } else { 1 })
            }
            Key::Left | Key::Right
                if let Some(t) = (0..3u8).find(|&t| {
                    self.focus.rect().is_some() && self.focus.rect() == self.nav.find(Hit::Tone(t))
                }) =>
            {
                let p = self.sys.sounds.phones;
                let v = tone_value(p.now(), t) + if k == Key::Left { -1 } else { 1 };
                let next = p.set(t, v);
                if next.now() != p.now() {
                    self.phones(next);
                }
                Reply::Redraw
            }
            Key::Left | Key::Right
                if self.focus.rect().is_some()
                    && self.focus.rect() == self.nav.find(Hit::Volume) =>
            {
                let base = if self.sys.muted { 0 } else { self.sys.volume };
                let v = if k == Key::Left {
                    base.saturating_sub(10)
                } else {
                    (base + 10).min(100)
                };
                if v != base || self.sys.muted {
                    self.queue(Change::Volume(v));
                }
                Reply::Redraw
            }
            Key::Left | Key::Right
                if self.focus.rect().is_some()
                    && self.focus.rect() == self.nav.find(Hit::LightLevel) =>
            {
                let v = light_level_next(self.sys.light_level, k == Key::Right);
                if v != self.sys.light_level {
                    self.queue(Change::LightLevel(v));
                }
                Reply::Redraw
            }
            Key::Left | Key::Right
                if self.focus.rect().is_some()
                    && self.focus.rect() == self.nav.find(Hit::Contrast) =>
            {
                let v = if k == Key::Left {
                    self.sys.contrast.saturating_sub(1)
                } else {
                    self.sys.contrast + 1
                };
                self.set_contrast(v);
                Reply::Redraw
            }
            Key::Left | Key::Right
                if self.focus.rect().is_some()
                    && self.focus.rect() == self.nav.find(Hit::Lightness) =>
            {
                let step: i16 = if k == Key::Left { -10 } else { 10 };
                let v = (i16::from(self.sys.backdrop.lightness) + step).clamp(0, 100) as u8;
                if v != self.sys.backdrop.lightness {
                    self.queue(Change::BackdropLightness(v));
                }
                Reply::Redraw
            }
            Key::Left | Key::Right
                if self.focus.rect().is_some() && self.focus.rect() == self.nav.find(Hit::Hue) =>
            {
                // Six degrees a press, round the wheel (from Sky's blue if
                // the color wasn't a hue).
                let h = match self.sys.backdrop.color {
                    Color::Hue(h) => i16::from(h),
                    _ => 105,
                };
                let step: i16 = if k == Key::Left { -3 } else { 3 };
                let h = (h + step).rem_euclid(180) as u8;
                self.queue(Change::BackdropColor(Color::Hue(h)));
                Reply::Redraw
            }
            Key::Left | Key::Right if self.glass_focused().is_some() => {
                let g = self.glass_focused().unwrap_or(0);
                let step: i16 = if k == Key::Left { -10 } else { 10 };
                let v = i16::from(self.draft_glass[usize::from(g)]) + step;
                self.live_glass(g, v.clamp(0, 100) as u8);
                Reply::Redraw
            }
            Key::Up | Key::Down | Key::Left | Key::Right => {
                if !self.focus.step(k, self.nav.rects()) {
                    return Reply::Nothing;
                }
                // Scrolled just far enough to show it: the list's rows
                // made the window's (both moved down by the same amount
                // so a row above the screen is still a rectangle).
                if let Some(r) = self.focus.rect() {
                    let lift = 30_000;
                    let y = i32::from(r.y) + self.top + lift;
                    if let Ok(sy) = u16::try_from(y) {
                        let screen = Rect::new(r.x, sy, r.w, r.h);
                        let view = Rect::new(
                            self.view.x,
                            self.view.y + lift as u16,
                            self.view.w,
                            self.view.h,
                        );
                        let d = self.list.reveal(screen, view);
                        self.top -= d;
                    }
                }
                Reply::Redraw
            }
            Key::Enter => {
                let Some((x, y)) = self.focus.point() else {
                    // The first press: the first target.
                    self.focus.step(Key::Down, self.nav.rects());
                    return Reply::Redraw;
                };
                match self.nav.at(x, y) {
                    Some(h) => self.tap(h, cx),
                    None => Reply::Nothing,
                }
            }
            Key::App => {
                let _ = cx;
                Reply::Nothing
            }
        }
    }

    /// An event answered ([`Program::event`], before its style tiles'
    /// frames).
    fn answer(&mut self, e: Event, cx: &Ctx) -> Reply {
        // A slider follows the pen once it is held.
        match e {
            Event::PenDown { x, y }
                if matches!(self.hits.at(x, y), Some(Hit::Glass(_)))
                    && x + 12 >= slider_track(Rect::new(MARGIN, 0, WIDE, kit::ROW)).x =>
            {
                if let Some(Hit::Glass(k)) = self.hits.at(x, y) {
                    self.slide_k = k;
                }
                self.sliding = true;
                self.focus.clear();
                return self.slide_to(x);
            }
            Event::PenMove { x, .. } if self.sliding => return self.slide_to(x),
            Event::PenUp { x, .. } if self.sliding => {
                self.sliding = false;
                return self.slide_to(x);
            }
            Event::PenDown { x, y }
                if self.hits.at(x, y) == Some(Hit::LightLevel)
                    && x + 12 >= slider_track(Rect::new(MARGIN, 0, WIDE, kit::ROW)).x =>
            {
                self.level_sliding = true;
                self.focus.clear();
                return self.level_to(x);
            }
            Event::PenDown { x, y }
                if self.hits.at(x, y) == Some(Hit::Contrast)
                    && x + 12 >= slider_track(Rect::new(MARGIN, 0, WIDE, kit::ROW)).x =>
            {
                self.contrast_sliding = true;
                self.focus.clear();
                return self.contrast_to(x);
            }
            Event::PenMove { x, .. } if self.contrast_sliding => return self.contrast_to(x),
            Event::PenUp { x, .. } if self.contrast_sliding => {
                self.contrast_sliding = false;
                return self.contrast_to(x);
            }
            Event::PenDown { x, y }
                if self.hits.at(x, y) == Some(Hit::Volume)
                    && x + 12 >= slider_track(Rect::new(MARGIN, 0, WIDE, kit::ROW)).x =>
            {
                self.volume_sliding = true;
                self.focus.clear();
                return self.volume_to(x);
            }
            Event::PenMove { x, .. } if self.volume_sliding => return self.volume_to(x),
            Event::PenUp { x, .. } if self.volume_sliding => {
                self.volume_sliding = false;
                return self.volume_to(x);
            }
            Event::PenDown { x, y }
                if let Some(Hit::Tone(k)) = self.hits.at(x, y)
                    && x + 12 >= slider_track(Rect::new(MARGIN, 0, WIDE, kit::ROW)).x =>
            {
                self.tone_sliding = Some(k);
                self.focus.clear();
                return self.tone_to(k, x);
            }
            Event::PenMove { x, .. } if let Some(k) = self.tone_sliding => {
                return self.tone_to(k, x);
            }
            Event::PenUp { x, .. } if let Some(k) = self.tone_sliding => {
                self.tone_sliding = None;
                return self.tone_to(k, x);
            }
            Event::PenMove { x, .. } if self.level_sliding => return self.level_to(x),
            Event::PenUp { x, .. } if self.level_sliding => {
                self.level_sliding = false;
                return self.level_to(x);
            }
            Event::PenDown { x, y }
                if self.hits.at(x, y) == Some(Hit::Lightness)
                    && x + 12 >= slider_track(Rect::new(MARGIN, 0, WIDE, kit::ROW)).x =>
            {
                self.lightness_sliding = true;
                self.focus.clear();
                return self.lightness_to(x);
            }
            Event::PenMove { x, .. } if self.lightness_sliding => return self.lightness_to(x),
            Event::PenUp { x, .. } if self.lightness_sliding => {
                // The lift asks once (the draft dropped as it does).
                self.lightness_sliding = false;
                self.styles_wait = true;
                self.lightness_to(x);
                return Reply::Redraw;
            }
            Event::PenDown { x, y } if self.hits.at(x, y) == Some(Hit::Hue) => {
                self.hue_sliding = true;
                self.focus.clear();
                return self.hue_to(x);
            }
            Event::PenMove { x, .. } if self.hue_sliding => return self.hue_to(x),
            Event::PenUp { x, .. } if self.hue_sliding => {
                self.hue_sliding = false;
                self.styles_wait = true;
                self.hue_to(x);
                return Reply::Redraw;
            }
            _ => {}
        }
        if let Some(k) = self.owner_at.map(usize::from) {
            match e {
                Event::Char(c) => {
                    if c >= ' ' && self.owner[k].put(c) {
                        self.keep_owner(cx);
                    }
                    return Reply::Redraw;
                }
                Event::Delete => {
                    self.owner[k].rub();
                    self.keep_owner(cx);
                    return Reply::Redraw;
                }
                Event::Done => {
                    self.owner_at = None;
                    return Reply::Redraw;
                }
                _ => {}
            }
        }
        match e {
            Event::Char(c) if self.typing => {
                if self.find.put(c) {
                    self.list.top();
                }
                return Reply::Redraw;
            }
            Event::Delete if self.typing => {
                self.find.rub();
                return Reply::Redraw;
            }
            Event::Done if self.typing => {
                self.typing = false;
                return Reply::Redraw;
            }
            Event::Key(k) => return self.key(k, cx),
            _ => {}
        }
        match self.list.event(e, self.view, cx.ms) {
            Answer::Tap(x, y) => {
                self.focus.clear();
                match self.hits.at(x, y) {
                    Some(h) => self.tap(h, cx),
                    None => {
                        if self.typing {
                            self.typing = false;
                            return Reply::Redraw;
                        }
                        Reply::Nothing
                    }
                }
            }
            Answer::Moved if self.list.moving() => Reply::Animate,
            Answer::Moved => Reply::Redraw,
            Answer::Nothing | Answer::Not => Reply::Nothing,
        }
    }
}

/// `r` (its rows' `y` ignored) placed at content row `y` on the screen,
/// if any of it shows in `view`. A caption's baseline below the bottom
/// of the glass it explains: the label font's capitals (11 px) then
/// clear the glass by 10 px, as the section heads clear what is above
/// them (R585, the user on the X51v 2026-12-06).
const CAPTION: i32 = 22;

/// A game being taken away's words then how many of its files and
/// folders have gone.
fn pieces_words(files: u32, out: &mut [u8; 40]) -> &[u8] {
    if files == 0 {
        return b"Taking it away";
    }
    let mut n = 0;
    for &c in b"Taking it away: " {
        out[n] = c;
        n += 1;
    }
    let mut d = [0u8; 10];
    let mut k = 0;
    let mut v = files;
    loop {
        d[k] = b'0' + (v % 10) as u8;
        k += 1;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    for i in (0..k).rev() {
        out[n] = d[i];
        n += 1;
    }
    for &c in b" gone" {
        out[n] = c;
        n += 1;
    }
    &out[..n]
}

/// A stepper row's two keys, minus then plus, at its right (in the
/// row's own coordinates: `y` from its top).
fn stepper_keys(row: Rect) -> (Rect, Rect) {
    let w = 52;
    let plus = Rect::new(row.right() - 10 - w, 8, w, row.h - 16);
    let minus = Rect::new(plus.x - 8 - w, 8, w, row.h - 16);
    (minus, plus)
}

/// A row with a value stepped by its two keys.
fn stepper_row(f: &mut Frame, cx: &Ctx, r: Rect, name: &[u8], value: &[u8]) {
    kit::text(f, r.x + 12, r.y + 32, cx.fonts.ui, TEXT, name);
    let (minus, plus) = stepper_keys(r);
    let at = |k: Rect| Rect::new(k.x, r.y + k.y, k.w, k.h);
    kit::right(f, minus.x - 14, r.y + 32, cx.fonts.ui, TEXT, value);
    kit::gel(f, cx, at(minus), b"-", false);
    kit::gel(f, cx, at(plus), b"+", false);
}

/// The Set the clock row's key (row coordinates as [`stepper_keys`]).
fn set_key(row: Rect) -> Rect {
    Rect::new(row.right() - 10 - 80, 8, 80, row.h - 16)
}

/// An alarm's weekday keys' strip (row coordinates as [`stepper_keys`]).
fn day_strip(row: Rect) -> Rect {
    Rect::new(row.x + 10, 8, row.w - 20, row.h - 16)
}

/// Day `day`'s words: "Wed, 12/16" (the US) or "Wed, 16/12".
fn date_words(day: i32, us: bool, out: &mut [u8; 24]) -> usize {
    const WD: [&[u8]; 7] = [b"Mon", b"Tue", b"Wed", b"Thu", b"Fri", b"Sat", b"Sun"];
    let d = rp_pim::date::date_of(day);
    let wd = WD[usize::from(rp_pim::date::weekday(day))];
    let mut n = 0;
    let mut put = |b: &[u8], n: &mut usize| {
        for &c in b {
            if *n < out.len() {
                out[*n] = c;
                *n += 1;
            }
        }
    };
    let num = |v: u8| -> ([u8; 2], usize) {
        if v >= 10 {
            ([b'0' + v / 10, b'0' + v % 10], 2)
        } else {
            ([b'0' + v, 0], 1)
        }
    };
    put(wd, &mut n);
    put(b", ", &mut n);
    let (a, b) = if us {
        (d.month, d.day)
    } else {
        (d.day, d.month)
    };
    let (x, xn) = num(a);
    put(&x[..xn], &mut n);
    put(b"/", &mut n);
    let (x, xn) = num(b);
    put(&x[..xn], &mut n);
    n
}

/// A zone's name's city ("America/Los_Angeles" → "Los Angeles"), in
/// place.
fn city_words(name: &mut [u8]) -> &[u8] {
    let from = name.iter().rposition(|&c| c == b'/').map_or(0, |i| i + 1);
    for c in &mut name[from..] {
        if *c == b'_' {
            *c = b' ';
        }
    }
    &name[from..]
}

/// The device's zone and whether it was guessed from the PC's offset
/// ([`rp_pim::zone::device`]: Calendar's and Today's).
fn device_zone(cx: &Ctx) -> (Option<rp_pim::zone::Zone>, bool) {
    let Some(cell) = cx.pim else {
        return (None, true);
    };
    let Ok(guard) = cell.try_borrow() else {
        return (None, true);
    };
    let Some(store) = guard.as_ref() else {
        return (None, true);
    };
    let local = i64::from(cx.now.day) * 1440 + i64::from(cx.now.minute);
    rp_pim::zone::device(store, local, cx.utc_offset)
}

/// The zone stepped `by` through the PC's guess and the common zones
/// (the guess first: it takes the record away), kept as Calendar keeps
/// it.
fn step_zone(cx: &Ctx, by: i32) {
    use rp_pim::store::{Kind, tag};
    let Some(cell) = cx.pim else { return };
    let Ok(mut guard) = cell.try_borrow_mut() else {
        return;
    };
    let Some(store) = guard.as_mut() else { return };
    let chosen = rp_pim::zone::chosen(store);
    let n = rp_pim::zone::common().count() as i32 + 1;
    let at = chosen.map_or(0, |z| {
        rp_pim::zone::common()
            .position(|c| c == z)
            .map_or(0, |i| i as i32 + 1)
    });
    let to = (at + by).rem_euclid(n);
    let old = store
        .all(Kind::Data)
        .find(|r| r.text(tag::NAME) == b"zone")
        .map(|r| r.id);
    let z = if to == 0 {
        None
    } else {
        rp_pim::zone::common().nth(to as usize - 1)
    };
    let mut name = [0u8; 48];
    let len = z.map_or(0, |z| z.name(&mut name));
    let _ = match (old, z) {
        (Some(id), Some(_)) => store.change(id, &[(tag::TEXT, &name[..len])]).is_ok(),
        (None, Some(_)) => store
            .put(
                Kind::Data,
                None,
                &[(tag::NAME, b"zone"), (tag::TEXT, &name[..len])],
            )
            .is_ok(),
        (Some(id), None) => store.remove(id).is_ok(),
        (None, None) => true,
    };
}

/// The alarms kept ([`rp_pim::alarm`]), and how many.
fn alarms_of(cx: &Ctx) -> ([rp_pim::alarm::Alarm; rp_pim::alarm::MAX], usize) {
    let mut out = [rp_pim::alarm::Alarm::NEW; rp_pim::alarm::MAX];
    let n = cx
        .pim
        .and_then(|c| c.try_borrow().ok())
        .and_then(|g| g.as_ref().map(|s| rp_pim::alarm::list(s, &mut out)))
        .unwrap_or(0);
    (out, n)
}

fn at(r: Rect, y: i32, view: Rect) -> Option<Rect> {
    let bottom = i32::from(view.y) + i32::from(view.h);
    if y + i32::from(r.h) <= i32::from(view.y) || y >= bottom || y < 0 {
        return None;
    }
    Some(Rect::new(r.x, y as u16, r.w, r.h))
}

/// (A card taller than the 112 px over the window is drawn by
/// [`Settings::card_at`], `kit::panel_at` or `kit::key_at`, cut at the
/// screen's top: `at` is for parts that are wholly out of the window once
/// their top is above the screen.)
///
/// `r` cut to `view` (what a tap there can reach).
fn clip(r: Rect, view: Rect) -> Rect {
    r.intersect(&view)
}

/// A small picture of a desktop on its key: Modern's sky and sun, or
/// Classic's icons in a grid.
pub fn desktop_mark(f: &mut Frame, cx: &Ctx, classic: bool, r: Rect) {
    if classic {
        for k in 0..8u16 {
            let c = Rect::new(r.x + 2 + (k % 4) * 16, r.y + 6 + (k / 4) * 22, 12, 12);
            f.push(Cmd::Fill {
                r: c,
                color: kit::keep(
                    [0xFF3D_7BD9, 0xFFE0_A83C, 0xFF5B_B36B, 0xFFD9_5B4A][usize::from(k % 4)],
                ),
            });
        }
        f.push(Cmd::Fill {
            r: Rect::new(r.x, r.y + r.h - 6, r.w, 6),
            color: kit::keep(0xFF2D_6FD2),
        });
    } else {
        f.push(Cmd::HGradient {
            r,
            left: kit::keep(0xFF2F_5E9A),
            right: kit::keep(0xFF8C_B8E0),
        });
        let _ = cx;
        f.push(Cmd::Fill {
            r: Rect::new(r.x + r.w - 22, r.y + 8, 12, 12),
            color: kit::keep(0xFFFF_E9A0),
        });
    }
}

/// A folder, drawn in fills (the own-picture tile).
fn folder(f: &mut Frame, r: Rect) {
    let c = kit::keep(0xFFE8_B94A);
    f.push(Cmd::Fill {
        r: Rect::new(r.x, r.y, r.w / 2, 8),
        color: c,
    });
    f.push(Cmd::Fill {
        r: Rect::new(r.x, r.y + 6, r.w, r.h - 6),
        color: c,
    });
    f.push(Cmd::Fill {
        r: Rect::new(r.x, r.y + 14, r.w, 2),
        color: kit::keep(0xFFF6_D57A),
    });
}

/// The look's chips in their row: right of the word "Look", as the
/// sliders' tracks.
fn look_chips(row: Rect) -> Rect {
    Rect::new(row.x + 150, row.y + (row.h - 36) / 2, row.w - 150 - 12, 36)
}

/// The contrast step shown on a 0-100 slider.
fn contrast_shown(step: u8) -> u8 {
    (u16::from(step.min(CONTRAST_MAX)) * 100 / u16::from(CONTRAST_MAX)) as u8
}

/// The slider's track in a row. The fields (R783): each one's label and
/// the keyboard it wants.
const OWNER_FIELDS: [(&[u8], Field); 4] = [
    (b"NAME", Field::Name),
    (b"PHONE", Field::Phone),
    (b"E-MAIL", Field::Email),
    (b"NOTES", Field::Sentence),
];
/// The owner's record: the four fields, each ended by a zero.
const OWNER_BYTES: usize = 4 * 41;

/// Whether the shell keeps a PIN (R784): its record's first bytes alone
/// (the rest is the shell's: salt and slow hash, never read here).
fn pin_kept(cx: &Ctx) -> bool {
    let mut b = [0u8; 4];
    rp_app::menu::load(cx, rp_app::system::LOCK_NAME, &mut b) && &b == b"RPL1"
}

/// The idle time's words: "5 minutes", "1 hour", "Only when asked".
fn lock_after_words(i: u8, out: &mut [u8; 16]) -> &[u8] {
    let m = rp_app::system::LOCK_AFTER_MIN
        [usize::from(i).min(rp_app::system::LOCK_AFTER_MIN.len() - 1)];
    let w: &[u8] = match m {
        0 => b"When asked",
        1 => b"1 minute",
        60 => b"1 hour",
        _ => {
            let mut n = 0;
            if m >= 10 {
                out[n] = b'0' + (m / 10) as u8;
                n += 1;
            }
            out[n] = b'0' + (m % 10) as u8;
            n += 1;
            out[n..n + 8].copy_from_slice(b" minutes");
            return &out[..n + 8];
        }
    };
    out[..w.len()].copy_from_slice(w);
    &out[..w.len()]
}

/// The owner's fields as kept: each followed by a zero; its length.
fn owner_record(o: &[Text<40>; 4], out: &mut [u8; OWNER_BYTES]) -> usize {
    let mut n = 0;
    for t in o {
        let v = t.get();
        out[n..n + v.len()].copy_from_slice(v);
        n += v.len();
        out[n] = 0;
        n += 1;
    }
    n
}

/// [`owner_record`] read back (a field missing or cut: empty or short;
/// never past its 40 bytes, never a control byte).
fn owner_of(b: &[u8]) -> [Text<40>; 4] {
    let mut o = [Text::EMPTY; 4];
    for (t, part) in o.iter_mut().zip(b.split(|&c| c == 0)) {
        let k = part
            .iter()
            .position(|&c| c < b' ')
            .unwrap_or(part.len())
            .min(40);
        *t = Text::of(&part[..k]);
    }
    o
}

/// `bytes` as a size in words with `tail`: KB, MB or GB (decimal, as
/// cards are sold), a tenth shown under ten.
fn size_words<'a>(bytes: u64, tail: &[u8], out: &'a mut [u8]) -> &'a [u8] {
    let (unit, div): (&[u8], u64) = match bytes {
        b if b >= 1_000_000_000 => (b" GB", 1_000_000_000),
        b if b >= 1_000_000 => (b" MB", 1_000_000),
        _ => (b" KB", 1_000),
    };
    let tenths = bytes * 10 / div;
    let mut d = [0u8; 20];
    let mut n = 0;
    let whole = tenths / 10;
    let mut w = whole;
    loop {
        d[n] = b'0' + (w % 10) as u8;
        n += 1;
        w /= 10;
        if w == 0 {
            break;
        }
    }
    let frac = [b'.', b'0' + (tenths % 10) as u8];
    let frac: &[u8] = if whole < 10 { &frac } else { &[] };
    let mut k = 0;
    for &c in d[..n].iter().rev().chain(frac) {
        if k < out.len() {
            out[k] = c;
            k += 1;
        }
    }
    for &c in unit.iter().chain(tail) {
        if k < out.len() {
            out[k] = c;
            k += 1;
        }
    }
    &out[..k]
}

/// "`used` of `all` in use" in words.
fn of_words<'a>(used: u64, all: u64, tail: &[u8], out: &'a mut [u8]) -> &'a [u8] {
    let mut a = [0u8; 12];
    let mut b = [0u8; 12];
    let x = size_words(used, b"", &mut a);
    let y = size_words(all, b"", &mut b);
    let mut k = 0;
    for &c in x.iter().chain(b" of").chain(b" ").chain(y).chain(tail) {
        if k < out.len() {
            out[k] = c;
            k += 1;
        }
    }
    &out[..k]
}

/// `v`% in words (R783's charge): "73%".
fn pct_words(v: u8, out: &mut [u8; 4]) -> &[u8] {
    let v = v.min(100);
    let mut k = 0;
    if v >= 100 {
        out[k] = b'1';
        k += 1;
    }
    if v >= 10 {
        out[k] = b'0' + v / 10 % 10;
        k += 1;
    }
    out[k] = b'0' + v % 10;
    out[k + 1] = b'%';
    &out[..k + 2]
}

/// The clock face's time in words (R783): the row's value.
fn idle_words(p: Power, docked: bool) -> &'static [u8] {
    match p.idle_ms(docked).map(|ms| ms / 1000) {
        None => b"Never",
        Some(30) => b"30 seconds",
        Some(60) => b"1 minute",
        Some(120) => b"2 minutes",
        Some(300) => b"5 minutes",
        Some(600) => b"10 minutes",
        Some(1800) => b"30 minutes",
        Some(_) => b"",
    }
}

/// The brightness's slider: the levels darker than Windows Mobile's dimmest
/// in amber, a line where they end.
fn light_slider(f: &mut Frame, cx: &Ctx, t: Rect, level: u8) {
    let night = light_level_place(LIGHT_LEVEL_WAKE);
    kit::slider_from(f, cx, t, light_level_place(level), night);
}

fn slider_track(row: Rect) -> Rect {
    Rect::new(row.x + 190, row.y + row.h / 2 - 2, row.w - 190 - 24, 4)
}

/// Slider `k` of the Headphones page in `t`.
const fn tone_value(t: Tone, k: u8) -> i8 {
    match k {
        0 => t.bass,
        1 => t.treble,
        _ => t.wide as i8,
    }
}

/// What a bass or treble step says, from the lowest.
const STEP_SAID: [&[u8]; 11] = [
    b"-6 dB",
    b"-4.5 dB",
    b"-3 dB",
    b"-1.5 dB",
    b"As it is",
    b"+1.5 dB",
    b"+3 dB",
    b"+4.5 dB",
    b"+6 dB",
    b"+7.5 dB",
    b"+9 dB",
];
/// What the 3D sound's level says.
const WIDE_SAID: [&[u8]; 9] = [
    b"Off", b"1 of 8", b"2 of 8", b"3 of 8", b"4 of 8", b"5 of 8", b"6 of 8", b"7 of 8", b"8 of 8",
];

/// The curve's points: one an eighth of an octave or so, 30 Hz to 18 kHz.
const POINTS: usize = 53;
/// How much of a step's gain each filter gives at each point, in 64ths:
/// bass (130 Hz), treble (8 kHz), treble from 4 kHz. Computed offline from
/// the filters a Bluetooth headset hears (`rp_audio::tone`) at 6 dB; every
/// other step is this one scaled, within 0.13 dB, a pixel.
const SHAPES: [[u8; POINTS]; 3] = [
    [
        64, 64, 63, 63, 63, 62, 60, 58, 55, 51, 46, 39, 31, 24, 17, 12, 8, 5, 3, 2, 1, 1, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ],
    [
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 1, 1, 2, 3, 5, 8, 13, 20, 28, 38, 47, 54, 59, 62, 63, 64,
    ],
    [
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        1, 1, 1, 2, 3, 6, 9, 13, 19, 26, 34, 42, 48, 54, 58, 60, 62, 63, 63, 64, 64, 64, 64,
    ],
];

/// The curve's columns, two pixels each.
const COLUMNS: usize = 208;

/// How far column `i` of the curve is above its middle line, 8 px a dB.
fn curve_at(t: Tone, i: usize) -> i32 {
    let (k, part) = (i / 4, (i % 4) as i32);
    let of = |shape: &[u8; POINTS], step: i8| {
        let v = i32::from(shape[k]) * (4 - part) + i32::from(shape[k + 1]) * part;
        // a step is 12 px, a whole shape 64 x 4
        v * i32::from(step) * 12
    };
    let sum = of(&SHAPES[0], t.bass) + of(&SHAPES[1 + usize::from(t.low)], t.treble);
    (sum + 128) >> 8
}

/// `t` as a curve in a glass card at `c`: louder up, bass on the left. Flat
/// runs, not a column each: the steepest one would fill the frame's list
/// and lose the rest of the page.
fn curve(f: &mut Frame, cx: &Ctx, c: Rect, t: Tone) {
    kit::panel(f, cx, c);
    let (x0, mid) = (c.x + 16, i32::from(c.y) + 92);
    for (db, a) in [(-3i32, 0x20), (0, 0x60), (3, 0x20), (6, 0x20)] {
        f.push(Cmd::Tint {
            r: Rect::new(x0, (mid - db * 8) as u16, 2 * COLUMNS as u16, 1),
            color: kit::alpha(TEXT, a),
        });
    }
    let v: [i32; COLUMNS] = core::array::from_fn(|i| curve_at(t, i));
    // the light under it, in steps the line hides
    let mut a = 0;
    while a < COLUMNS {
        let n = v[a..].iter().take_while(|h| (v[a] - **h).abs() < 4).count();
        let run = &v[a..a + n];
        // the least of the run, so none of it shows past the line
        let least = run.iter().copied().min_by_key(|h| h.abs()).unwrap_or(0);
        if least != 0 {
            f.push(Cmd::Tint {
                r: Rect::new(
                    x0 + 2 * a as u16,
                    (mid - least.max(0)) as u16,
                    2 * n as u16,
                    least.unsigned_abs() as u16,
                ),
                color: kit::alpha(kit::FOCUS, 0x50),
            });
        }
        a += n;
    }
    let mut a = 0;
    while a < COLUMNS {
        let n = v[a..].iter().take_while(|h| **h == v[a]).count();
        let y = mid - v[a];
        let next = v.get(a + n).map_or(y, |h| mid - h);
        f.push(Cmd::Fill {
            r: Rect::new(
                x0 + 2 * a as u16,
                y.min(next) as u16,
                2 * n as u16,
                y.abs_diff(next).max(1) as u16 + 2,
            ),
            color: kit::FOCUS,
        });
        a += n;
    }
    for (w, x) in [(&b"BASS"[..], 0u16), (b"VOICES", 172), (b"TREBLE", 356)] {
        kit::text(f, x0 + x, c.y + 166, cx.fonts.label, DIM, w);
    }
}

/// The glass's sliders' names (R560), as [`Hit::Glass`] numbers them.
const GLASS_ROWS: [&[u8]; 3] = [b"Shade", b"Transparency", b"Streaks"];

/// The glass's sliders as shown (R560): the shade (0 the darkest), the
/// transparency (the darkness the shell keeps, turned round: 0 the least
/// see-through), the streaks.
fn glass_shown(s: &System) -> [u8; 3] {
    [s.shade(), 100 - s.glass.min(100), s.streaks]
}

/// The change glass slider `k` shown at `v` asks for.
fn glass_change(k: usize, v: u8) -> Change {
    match k {
        0 => Change::Tint(v),
        1 => Change::Glass(100 - v.min(100)),
        _ => Change::Streaks(v),
    }
}

use kit::slider;

/// The switch's place in a row.
fn switch_rect(row: Rect) -> Rect {
    Rect::new(row.x + row.w - 12 - 60, row.y + (row.h - 30) / 2, 60, 30)
}

/// An on/off switch: a glass key, the knob at the right and lit when on.
fn switch(f: &mut Frame, cx: &Ctx, r: Rect, on: bool) {
    kit::key(f, cx, r, if on { KeyState::On } else { KeyState::Rest });
    let k = if on {
        Rect::new(r.x + r.w - 28, r.y + 3, 24, r.h - 6)
    } else {
        Rect::new(r.x + 4, r.y + 3, 24, r.h - 6)
    };
    kit::round_rect(f, cx, k, if on { 0xFFFF_FFFF } else { DIM });
}

impl Program for Settings {
    /// Kept warm (R779 M5b): a plain opening carries on where it was; the
    /// wallpaper's and the volume sheet's openings go to their page, as a
    /// fresh one does.
    fn reopen(&mut self, intent: u8) -> bool {
        match intent {
            0 => {}
            rp_app::INTENT_WALLPAPER => self.go(Page::Wallpaper),
            rp_app::INTENT_SOUNDS => self.go(Page::Sounds),
            rp_app::INTENT_CLOCK => self.go(Page::Clock),
            _ => return false,
        }
        true
    }
    fn title(&self) -> &'static str {
        "Settings"
    }

    fn softkeys(&self) -> (&'static str, &'static str) {
        match self.page {
            // R867: Back drops the draft, Done keeps it
            Page::Wallpaper | Page::Background => ("Back", "Done"),
            Page::Home => ("Back", ""),
            _ => ("Back", ""),
        }
    }

    fn accent(&self) -> Option<Argb> {
        Some(tint::WEATHER)
    }

    fn over_wallpaper(&self) -> bool {
        self.page == Page::Wallpaper
    }

    fn keyboard(&self) -> Option<Field> {
        if let Some(k) = self.owner_at {
            return OWNER_FIELDS.get(usize::from(k)).map(|f| f.1);
        }
        self.typing.then_some(Field::Line)
    }

    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        // the target the D-pad is on, followed wherever this draw puts it
        let held = self.nav.held(&self.focus);
        self.hits.clear();
        self.nav.clear();
        match self.page {
            Page::Home => self.home(f, cx),
            Page::Wallpaper => self.wallpaper(f, cx),
            Page::Own => self.own_page(f, cx),
            Page::Background => self.background(f, cx),
            Page::Screen => self.screen_page(f, cx),
            Page::About => rp_app::menu::about(f, cx, b"RetroPane OS", tint::WEATHER, &CREDITS),
            Page::Today => self.today_page(f, cx),
            Page::Sounds => self.sounds_page(f, cx),
            Page::Headphones => self.phones_page(f, cx),
            Page::Power => self.power_page(f, cx),
            Page::Buttons => self.buttons_page(f, cx),
            Page::Owner => self.owner_page(f, cx),
            Page::Memory => self.memory_page(f, cx),
            Page::Clock => self.clock_page(f, cx),
        }
        self.nav.follow(&mut self.focus, held);
        self.ring(f);
        self.next_thumb();
    }

    fn quick(&self) -> bool {
        self.list.moving()
    }

    fn event(&mut self, e: Event, cx: &Ctx) -> Reply {
        let _by = did::by(&e);
        let r = self.answer(e, cx);
        // A style tile still to make: another frame (one tile a frame).
        if self.page == Page::Background
            && self.styles_wait
            && matches!(r, Reply::Nothing | Reply::Redraw)
        {
            return Reply::Animate;
        }
        r
    }

    fn change(&mut self) -> Option<Change> {
        let c = self.changes[0].take()?;
        self.changes.rotate_left(1);
        // Taken by the shell, which keeps it and says so (system: kept).
        match c {
            Change::Desktop(_) | Change::Motion(_) | Change::Light(_) | Change::SlideLists(_) => {
                did::did(did::b(2));
            }
            Change::Wallpaper(_)
            | Change::OwnWallpaper(_)
            | Change::Glass(_)
            | Change::DimAtNight(_)
            | Change::Tint(_)
            | Change::Streaks(_)
            | Change::Contrast(_)
            | Change::Original(_) => did::did(did::b(3)),
            Change::BackdropStyle(_)
            | Change::BackdropPerApp(_)
            | Change::BackdropColor(_)
            | Change::BackdropLightness(_)
            | Change::LightLevel(_) => did::did(did::b(4)),
            Change::Today(_) => {
                did::did(did::b(6));
                did::did(did::w(1));
            }
            Change::Volume(_) | Change::Mute(_) | Change::Sounds(_) => did::did(did::w(7)),
            Change::Power(_) => did::did(did::w(9)),
            Change::Buttons(_) => did::did(did::w(2)),
            Change::StartHidden(_) => did::did(did::w(5)),
            Change::ClockSet(_) => did::did(did::w(11)),
            // (neither has a row of its own in the sheet)
            Change::Ring(_) | Change::Keys(_) | Change::Alphabets(_) => {}
        }
        Some(c)
    }

    fn system(&mut self, s: &System) -> Reply {
        let pack_came = s.wallpapers != self.sys.wallpapers;
        self.sys = *s;
        if !self.hue_sliding && !self.lightness_sliding {
            // The asked-for background has come (or another): the draft
            // is done.
            self.drag = None;
        }
        if self.page == Page::Home && !self.sliding {
            self.draft_glass = glass_shown(s);
        }
        if pack_came {
            self.thumb_next = 0;
        }
        if self.page == Page::Background {
            // The tiles in the new color, one a frame.
            self.styles_wait = true;
            return Reply::Animate;
        }
        Reply::Redraw
    }

    fn card_ask(&mut self) -> Option<NetAsk> {
        let a = self.ask.take()?;
        self.asking = true;
        self.asked = a.what;
        Some(a)
    }

    fn net_answer(&mut self, ok: bool, body: &[u8], cx: &Ctx) -> Reply {
        self.asking = false;
        match self.page {
            Page::Own if !self.own_read => {
                if ok {
                    self.take_own(body);
                } else {
                    self.own_read = true;
                }
            }
            Page::Memory if self.asked == b"CARDPORTS" => {
                self.ports_read = true;
                self.ports_n = 0;
                if ok {
                    for name in body.split(|&c| c == b'\n').filter(|l| !l.is_empty()) {
                        if usize::from(self.ports_n) < PORTS_MAX {
                            self.ports[usize::from(self.ports_n)] = Text::of(name);
                            self.ports_n += 1;
                        }
                    }
                }
            }
            Page::Memory if self.asked == b"CARDPORTDEL" => {
                let Some(k) = self.port_going else {
                    return Reply::Redraw;
                };
                let went = body.get(1).copied().map_or(0, u32::from);
                self.port_files = self.port_files.saturating_add(went);
                if ok && body.first() == Some(&b'0') {
                    // more to take away: asked again
                    self.ask_port_drop(k);
                } else {
                    if !ok {
                        self.port_said = Some(b"Not all of it went: the card said no");
                    }
                    self.port_going = None;
                    // the list and the card's space counted again
                    self.ports_read = false;
                    self.space = None;
                    self.ask = Some(NetAsk {
                        what: b"CARDSPACE",
                        arg: Text::of(b"0"),
                    });
                }
            }
            Page::Memory => {
                let n = body.len();
                let num = |a: usize, w: usize| {
                    body.get(a..a + w).map_or(0, |b| {
                        b.iter().rev().fold(0u64, |v, &x| v << 8 | u64::from(x))
                    })
                };
                self.space = (ok && n >= 25).then(|| {
                    (
                        num(0, 8),
                        num(8, 8),
                        body[16] == 1,
                        num(17, 4) as u32,
                        num(21, 4) as u32,
                    )
                });
                // counted on until whole (a piece a question)
                if self.space.is_some_and(|s| !s.2) {
                    self.ask = Some(NetAsk {
                        what: b"CARDSPACE",
                        arg: Text::of(b"1"),
                    });
                } else if !self.ports_read {
                    // then the card's games
                    self.ask = Some(NetAsk {
                        what: b"CARDPORTS",
                        arg: Text::of(b"0"),
                    });
                }
            }
            Page::Wallpaper => {
                if ok {
                    self.take_thumb(body, cx);
                } else {
                    self.thumb_next += 1;
                }
            }
            _ => {}
        }
        self.next_thumb();
        Reply::Redraw
    }
}

#[cfg(test)]
mod tests;
