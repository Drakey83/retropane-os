//! What a program may ask of the system beyond its own area
//! (docs/design/os-build.md O3-2): to send the user somewhere else
//! ([`Place`], by [`crate::Reply::Open`]) and to change one of the
//! system's settings ([`Change`], by [`crate::Program::change`]). Both are
//! requests: the shell checks each against what exists and what is
//! allowed, and a program never touches the shell's state.
//!
//! Iterate, don't imitate (rule 0). Windows Mobile let any program call
//! `SystemParametersInfo` or write the registry keys the Today screen and
//! the shell read, so a program could change the wallpaper behind the
//! user's back and leave the shell to notice; Android names targets by
//! intent strings resolved at run time and guards settings by a
//! permission per kind. Ours is a closed list of places and changes the
//! compiler checks: a program can only ask for what exists, the shell
//! answers each in one place, and under the kernel (ADR-0016) the same
//! two values cross IPC as they are.

use crate::Argb;
use crate::aurora::{Backdrop, Style};
use rp_draw::look::theme;

/// Where a program can send the user.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Place {
    /// The home: the desktop chosen (Modern's Today, Classic's icons).
    Home,
    /// The Weather app.
    Weather,
    /// App program `n` of [`APPS`].
    App(u8),
    /// Settings on its Wallpaper page (a desktop's "Change
    /// wallpaper...").
    Wallpaper,
    /// App program `n` of [`APPS`] on its own settings page (Settings'
    /// YOUR APPS: One Settings, the pick A for R586).
    AppSettings(u8),
    /// The Weather app's settings (Settings' YOUR APPS).
    WeatherSettings,
    /// One of Screen & region's tools (One Settings: Start's three tools
    /// moved into Settings, R586): [`TOOL_ALIGN`], [`TOOL_COMPARE`],
    /// [`TOOL_SKY`].
    Tool(u8),
    /// The game port `n` of [`GAMES`], in Game Mode
    /// (docs/design/game-mode.md).
    Game(u8),
    /// A Windows Mobile program on a card, by its number in the cards' list
    /// (`rp_player::programs`), run by the compatibility layer in Game Mode
    /// (ADR-0043).
    OldGame(u32),
    /// The ring's page `n` beside Today (0 Games..= 6 System,
    /// docs/design/spb-pages.md SPB-7f): the pages program opened on it.
    Page(u8),
    /// The carousel lifted with ring card `n` in the glow (0 Today, then
    /// the pages, Games first): a page's sideways swipe or the D-pad past
    /// its side, Today's way on every page (R701: kit os-0018).
    Ring(u8),
    /// Ring card `n` (0 Today) from the one beside it by the D-pad: the two
    /// turned past each other as faces of the ring (finding 42).
    Turn(u8),
    /// The Music app on its library (the Music card's LIBRARY, R813).
    MusicLibrary,
    /// The Music app on Radio's dial (the Music card's STATIONS while a
    /// station plays, R1060).
    MusicRadio,
    /// Videos on the film in row `n` of the cards' list (the ring's Videos
    /// page shows the same one), played at once (R1111).
    Film(u8),
    /// Settings on its Sounds & notifications page (the title bar's volume
    /// sheet's SETTINGS, R781).
    Sounds,
    /// Settings on its Clock & alarms page (the Agenda page's clock).
    Clock,
    /// Wireless on its Bluetooth page (Settings' Bluetooth row; Wi-Fi's
    /// row is [`Place::App`]`(`[`WIRELESS`]`)`, docs/design/wireless.md).
    Bluetooth,
    /// The ring's page `n`, gone back to: the pages program opened as an
    /// app closes (in depth, backwards), the Music app's Back to the page
    /// it was opened from (R763).
    PageBack(u8),
    /// Something not built yet, by its name: the shell's "Not yet" notice
    /// (2026-12-04: placeholders are fine for what hasn't started).
    NotYet(Name),
    /// The shell's lock (R784): [`LOCK_SET`] a new PIN, [`LOCK_OFF`] the PIN
    /// turned off (asked first), [`LOCK_NOW`] the device locked at once.
    /// The shell keeps the PIN; a program never sees it.
    Lock(u8),
    /// Weather on its Radar page (the desktop's Radar widget, R1146).
    WeatherRadar,
    /// App program `n` of [`APPS`] with the file File Explorer's door handed
    /// over for it (ADR-0045 rule 7, [`crate::INTENT_FILE`]).
    Handed(u8),
}

/// [`Place::Lock`]: a new PIN chosen (or the PIN changed).
pub const LOCK_SET: u8 = 0;
/// [`Place::Lock`]: the PIN turned off, the PIN asked first.
pub const LOCK_OFF: u8 = 1;
/// [`Place::Lock`]: the device locked now.
pub const LOCK_NOW: u8 = 2;
/// The idle minutes before the lock comes up, Settings' choices in order
/// (0: only when asked); kept by Settings as one byte, the index, under
/// [`LOCK_AFTER_NAME`]. Five minutes until chosen (Windows Mobile's own
/// choices ran 0 minutes to 24 hours; these are the ones worth a row).
pub const LOCK_AFTER_MIN: [u16; 6] = [0, 1, 5, 15, 30, 60];
/// [`LOCK_AFTER_MIN`]'s index until one is chosen.
pub const LOCK_AFTER_DEFAULT: u8 = 2;
/// Where Settings keeps [`LOCK_AFTER_MIN`]'s index.
pub const LOCK_AFTER_NAME: &[u8] = b"LockAfter";
/// Where the shell keeps the PIN's record (salted slow hash; the shell's
/// alone: Settings reads only whether one is kept).
pub const LOCK_NAME: &[u8] = b"Lock";

/// [`Place::Tool`]: the screen's alignment (the pen lined up).
pub const TOOL_ALIGN: u8 = 0;
/// [`Place::Tool`]: the wallpaper alone, dithered against plain 16 bits.
pub const TOOL_COMPARE: u8 = 1;
/// [`Place::Tool`]: Today's sky, the next test weather each time.
pub const TOOL_SKY: u8 = 2;

/// A short name carried by value (a program's own strings live in its
/// image, which the next program loaded replaces: nothing it hands the
/// shell may point into it).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Name {
    b: [u8; 24],
    n: u8,
}

impl Name {
    /// `s`, cut to 24 bytes.
    #[must_use]
    pub const fn of(s: &[u8]) -> Self {
        let mut b = [0u8; 24];
        let mut n = 0;
        while n < s.len() && n < 24 {
            b[n] = s[n];
            n += 1;
        }
        Self { b, n: n as u8 }
    }

    /// The bytes. The length is checked here, not trusted: a `Name`
    /// crosses from a program's image to the shell, and a program built
    /// before a change to this type hands over another layout (os-0030's
    /// crash: an old Settings app's 87 in a 24-byte name panicked the
    /// shell). A bad length gives the whole buffer, never a panic.
    #[must_use]
    #[inline(never)]
    pub fn get(&self) -> &[u8] {
        &self.b[..usize::from(self.n).min(self.b.len())]
    }
}

/// The Start menu's entries, in order (docs/design/ui.md): each one can be
/// left out in Settings' Buttons & input but Settings itself.
pub const START_MENU: [&str; 14] = [
    "Today",
    "Calendar",
    "Contacts",
    "Tasks",
    "Notes",
    // The full-screen Music app (R763), a row like the other apps' (kit
    // os-0031).
    "Music",
    // R1111: beside Music, as the ring has it.
    "Videos",
    "Calculator",
    "Documents",
    "File Explorer",
    "Inbox",
    "Browser",
    "Programs",
    "Settings",
];
/// The entries that can be left out: all but Settings (the way back to
/// this choice is never hidden).
pub const START_HIDEABLE: u16 = (1 << (START_MENU.len() - 1)) - 1;
/// Videos' entry, and its bit on the card: the first one free when it
/// came, so what was left out before it came stays left out.
pub const START_VIDEOS: u32 = 6;
const START_VIDEOS_KEPT: u32 = 12;

/// [`System::start_hidden`] as the card keeps it.
#[must_use]
pub const fn start_kept(hidden: u16) -> u16 {
    let low = (1 << START_VIDEOS) - 1;
    let rest = (hidden & START_HIDEABLE) >> (START_VIDEOS + 1) << START_VIDEOS;
    (hidden & low) | rest | (hidden >> START_VIDEOS & 1) << START_VIDEOS_KEPT
}

/// [`start_kept`] read back.
#[must_use]
pub const fn start_from_kept(kept: u16) -> u16 {
    let low = (1 << START_VIDEOS) - 1;
    let rest = kept & ((1 << START_VIDEOS_KEPT) - 1) & !low;
    ((kept & low) | rest << 1 | (kept >> START_VIDEOS_KEPT & 1) << START_VIDEOS) & START_HIDEABLE
}

/// The app programs a [`Place::App`] names, in the Start menu's order:
/// the shell's table of card files keeps this order
/// (`rp_today::program::PROGRAMS`, checked by a test there).
pub const APPS: [&str; 13] = [
    "Calendar",
    "Contacts",
    "Tasks",
    "Notes",
    "Calculator",
    "Settings",
    // The ring's pages beside Today (spb-pages.md SPB-7f): opened on a
    // page (`crate::INTENT_PAGE`), never a Start menu row of its own.
    "Pages",
    // Wi-Fi and Bluetooth (docs/design/wireless.md): opened from Settings'
    // two rows, never a Start menu row of its own.
    "Wireless",
    // The full-screen Music app (R763): opened from the Music page's
    // record, never a Start menu row of its own.
    "Music",
    // The films on the cards (R1111).
    "Videos",
    // The PC and what syncs with it (R940): opened from Settings'
    // CONNECTIONS.
    "LegacySync",
    // The cards' folders and files (R1352, ADR-0045).
    "File Explorer",
    // An old program's own installer put on the card (R1452, ADR-0043
    // rule 11): opened by a `.cab` in File Explorer, never a Start menu row.
    "Installer",
];

/// [`APPS`]' index of the ring's pages program.
pub const PAGES: u8 = 6;
/// [`APPS`]' index of Wireless.
pub const WIRELESS: u8 = 7;
/// [`APPS`]' index of the full-screen Music app.
pub const MUSIC: u8 = 8;
/// [`APPS`]' index of Calendar.
pub const CALENDAR: u8 = 0;
/// [`APPS`]' index of Contacts.
pub const CONTACTS: u8 = 1;
/// [`APPS`]' index of Notes.
pub const NOTES: u8 = 3;
/// [`APPS`]' index of Videos.
pub const VIDEOS: u8 = 9;
/// [`APPS`]' index of LegacySync's app.
pub const LEGACYSYNC: u8 = 10;
/// [`APPS`]' index of File Explorer.
pub const FILES: u8 = 11;
/// [`APPS`]' index of the Installer.
pub const INSTALLER: u8 = 12;
/// [`Place::Handed`] of a file whose icon is on the desktop and that isn't
/// where it was: the shell says so.
pub const GONE: u8 = 0xFE;
/// The apps a file can be handed to ([`Place::Handed`]): Calendar, Contacts,
/// Notes, Music, Videos, the Installer.
pub const TAKES_FILE: [u8; 6] = [CALENDAR, CONTACTS, NOTES, MUSIC, VIDEOS, INSTALLER];
/// Those of them that read it for themselves ([`crate::INTENT_FILE`]); the
/// others play it from their own lists, and open as they always do.
pub const READS_FILE: [u8; 4] = [CALENDAR, CONTACTS, NOTES, INSTALLER];

/// The ring's pages after Today, in its order (the pages program's titles;
/// `Place::Page(n)` opens `RING_PAGES[n]`, the carousel's card `n + 1`).
pub const RING_PAGES: [&str; 7] = [
    "Games",
    "Applications",
    "Music",
    "Videos",
    "Pictures",
    "Agenda",
    "System",
];

/// [`RING_PAGES`]' index of the Games page.
pub const PAGE_GAMES: u8 = 0;
/// [`RING_PAGES`]' index of the Music page (`Place::Page(PAGE_MUSIC)`; a
/// named page, never a bare number: R1008's Classic music line asked for
/// `Place::Ring(2)`, which R701 had made the carousel).
pub const PAGE_MUSIC: u8 = 2;
const _: () = assert!(matches!(
    RING_PAGES[PAGE_MUSIC as usize].as_bytes(),
    b"Music"
));
/// [`RING_PAGES`]' index of the Videos page, whose card plays a film.
pub const PAGE_VIDEOS: u8 = 3;
const _: () = assert!(matches!(
    RING_PAGES[PAGE_VIDEOS as usize].as_bytes(),
    b"Videos"
));
/// The large film on that card: its left edge, how wide and how high.
pub const FILM_CARD: (u16, u16, u16) = (28, 424, 238);
/// [`RING_PAGES`]' index of the Pictures page (Classic's slide show opens
/// it).
pub const PAGE_PICTURES: u8 = 4;
const _: () = assert!(matches!(
    RING_PAGES[PAGE_PICTURES as usize].as_bytes(),
    b"Pictures"
));
/// [`RING_PAGES`]' index of the System page, whose gauges its card shows.
pub const PAGE_SYSTEM: u8 = 6;
const _: () = assert!(matches!(
    RING_PAGES[PAGE_SYSTEM as usize].as_bytes(),
    b"System"
));

/// The ring's cards in the user's own order (R1146): the pages after Today
/// as [`RING_PAGES`]' indexes. Today leads always (a ring has no first
/// place), so seven say it all.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RingOrder([u8; 7]);

impl RingOrder {
    /// As it ships.
    pub const DEFAULT: Self = Self([0, 1, 2, 3, 4, 5, 6]);

    /// From the carousel's cards by place, Today (0) first; `None` unless
    /// each is there once.
    #[must_use]
    pub fn of_cards(cards: &[u8; 8]) -> Option<Self> {
        let mut o = [0; 7];
        let mut seen = 0u8;
        for (p, &c) in o.iter_mut().zip(&cards[1..]) {
            *p = c.checked_sub(1).filter(|&n| n < 7)?;
            seen |= 1 << *p;
        }
        (cards[0] == 0 && seen == 0x7F).then_some(Self(o))
    }

    /// The carousel's cards by place: Today, then each page plus one.
    #[must_use]
    pub fn cards(&self) -> [u8; 8] {
        let mut c = [0; 8];
        for (c, p) in c[1..].iter_mut().zip(self.0) {
            *c = p + 1;
        }
        c
    }

    /// Card `card`'s place, 0 (Today) to 7.
    #[must_use]
    pub fn place(&self, card: u8) -> u8 {
        self.cards().iter().position(|&c| c == card).unwrap_or(0) as u8
    }

    /// The card `by` places on from `card` (0 Today).
    #[must_use]
    pub fn beside(&self, card: u8, by: i8) -> u8 {
        let p = (i16::from(self.place(card)) + i16::from(by)).rem_euclid(8);
        self.cards()[p as usize]
    }

    /// As kept beside the settings: a mark, then the pages, three bits
    /// each.
    #[must_use]
    pub fn record(&self) -> [u8; 4] {
        let v = (0..7).fold(0u32, |v, k| v | u32::from(self.0[k]) << (3 * k));
        let [a, b, c, _] = v.to_le_bytes();
        [0xD8, a, b, c]
    }

    /// A [`Self::record`] read back; `None` unless whole, each page once.
    #[must_use]
    pub fn of(b: &[u8]) -> Option<Self> {
        let &[0xD8, x, y, z] = b.get(..4)? else {
            return None;
        };
        let v = u32::from_le_bytes([x, y, z, 0]);
        let mut cards = [0u8; 8];
        for (k, c) in cards[1..].iter_mut().enumerate() {
            *c = (v >> (3 * k) & 7) as u8 + 1;
        }
        Self::of_cards(&cards).filter(|_| v >> 21 == 0)
    }
}

/// [`APPS`]' index of `name`, if it is an app program.
#[must_use]
pub fn app(name: &[u8]) -> Option<u8> {
    APPS.iter()
        .position(|a| a.as_bytes() == name)
        .map(|n| n as u8)
}

/// The game ports a [`Place::Game`] names (docs/design/porting-guide.md).
pub const GAMES: [&str; 1] = ["Half-Life"];
/// Each one's folder in `Ports` on the card, the files: a game is on the
/// Games card while its folder is there (R682).
pub const GAME_FOLDERS: [&str; 1] = ["valve"];

/// The record of when each of [`GAMES`] was started last, in their order:
/// minutes since 1970, four bytes each, 0 never (the Games card's order,
/// R682; the OS writes it as a game starts, whoever asked).
pub const GAMES_PLAYED: &[u8] = b"Games played";
/// The record of when each Windows Mobile game was started last: its number
/// in the cards' list and minutes since 1970, four bytes each, the last
/// played first; the OS writes it as one starts.
pub const OLD_GAMES_PLAYED: &[u8] = b"Old games played";
/// The record of where games, Half-Life too, show their frame rate: one byte
/// (the Games page's menu; R1443), [`FPS_RIGHT`], [`FPS_LEFT`] or 0, nowhere.
pub const OLD_GAMES_FPS: &[u8] = b"Frame rate shown";
/// [`OLD_GAMES_FPS`]: at the picture's top right.
pub const FPS_RIGHT: u8 = 1;
/// [`OLD_GAMES_FPS`]: at its top left.
pub const FPS_LEFT: u8 = 2;
/// How many games [`OLD_GAMES_PLAYED`] holds.
pub const OLD_GAMES_KEPT: usize = 44;

/// The desktop icon packs' slot (Classic's `ICONS`) each of [`GAMES`]
/// shows: the shell fills it with the game's own icon from the game's
/// files when it gives a pack out (`rp_today::gameicon`), so each game
/// needs a slot of its own, past the set's own icons: Games (slot 8) stays
/// the generic games icon (run, 2026-12-05).
pub const GAME_ICONS: [u8; 1] = [27];
/// The desktop widgets' own pictures, 64 px a side: the weather's, the
/// Games icon, then each game's own (the shell puts it in, as in the packs).
pub const WIDGET_PACK: [u8; 5] = *b"DKIWX";
/// Where the games' own start in it.
pub const WIDGET_GAMES: usize = 2;

/// The desktops (docs/design/classic-desktop.md C1): which one is home.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Desktop {
    /// SPB Mobile Shell's way, finger-friendly: the living sky.
    #[default]
    Modern,
    /// Windows Mobile 5's way, modernised: icons and Start, no sky.
    Classic,
}

/// Who started a movement (docs/design/motion.md): that decides whether it
/// may move, never how large it is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cause {
    /// The movement is what was asked for: a film, a game, a song's
    /// progress, the radar played, anything dragged.
    Job,
    /// The answer to a touch or a button: an app opening, a card turning.
    Hand,
    /// Nobody asked just now: the live weather, glints.
    Itself,
}

/// How much moves (docs/design/motion.md, finding 43): the user's alone to
/// change, whatever the look.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Motion {
    /// Everything; what moves by itself rests when left alone.
    #[default]
    Full,
    /// What was asked for and what answers a hand; nothing by itself.
    Calm,
    /// Only what was asked for; the rest is there at once.
    None,
}

impl Motion {
    /// Whether what `who` started may move: the one place that decides.
    #[must_use]
    pub const fn moves(self, who: Cause) -> bool {
        match who {
            Cause::Job => true,
            Cause::Hand => !matches!(self, Self::None),
            Cause::Itself => matches!(self, Self::Full),
        }
    }
}

/// The look's light (`rp_weather::settings::Appearance`, as the Weather
/// settings keep it).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Light {
    /// Light by day, dark by night.
    #[default]
    Auto,
    /// Always light.
    Light,
    /// Always dark.
    Dark,
}

/// Which wallpaper is up.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Wallpaper {
    /// The one built into the OS (the base carries one, ui.md).
    BuiltIn,
    /// Number `n` of the card's pack (the ten approved, ui.md
    /// "Wallpaper provenance").
    Pack(u8),
    /// The user's own picture, converted once and kept.
    Own,
}

/// The settings a program may read when it opens (Settings' pages show
/// them) and ask to change ([`Change`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct System {
    /// The desktop that is home.
    pub desktop: Desktop,
    /// How much moves.
    pub motion: Motion,
    /// Light, dark or by the sun.
    pub light: Light,
    /// The wallpaper up.
    pub wallpaper: Wallpaper,
    /// How dark the glass is over the wallpaper, 0 (clearest) to 100.
    pub glass: u8,
    /// The wallpaper dimmed at night.
    pub dim_at_night: bool,
    /// How many wallpapers the card's pack holds (0: no pack on the card).
    pub wallpapers: u8,
    /// The apps' background (Settings > App background).
    pub backdrop: AppBackground,
    /// The wallpaper's leading hue ([`leading_hue`]; [`NO_HUE`]: a grey
    /// one), worked out by the shell whenever the wallpaper changes, never
    /// kept.
    pub wall_hue: u8,
    /// The screen's brightness, the backlight itself in every look
    /// ([`LIGHT_LEVEL_MIN`] to 100 percent, perceptual: 50 looks half as
    /// bright; kit os-0013, 2026-12-08). Kept under its first name
    /// (R235, R542's light-look-only dimming), so a card's kept level
    /// reads back unchanged.
    pub light_level: u8,
    /// The brightness for the other power source, battery or the dock's
    /// (0: none chosen, the same), and whether [`Self::light_level`] is the
    /// dock's. Whatever the slider sets is the power's it is on; the two
    /// change places as the dock comes and goes ([`Self::on_power`]).
    pub light_other: (u8, bool),
    /// The glass's shade in each look (dark, light), 0 (darkest) to 100
    /// (lightest), 50 the approved art, each mapped into its look's band
    /// where its words keep 7:1 ([`TINT_BANDS`]). Each look keeps its own
    /// (2026-12-06, R560): switching looks brings back that look's.
    pub tints: [u8; 2],
    /// Whether the light look is on now: the shell's own finding, stamped
    /// on every copy it hands out (`Shell::system`), never kept. A shade
    /// change ([`Change::Tint`]) is the look shown's.
    pub lit: bool,
    /// The glass's streaks' strength, 0 (none) to 100 (twice the
    /// approved), 50 the approved art (R560).
    pub streaks: u8,
    /// The picture's contrast: the S-curve's strength `1 + contrast / 4`
    /// (0: no curve, 1.00, to [`CONTRAST_MAX`]: 4.00), [`CONTRAST_DEFAULT`]
    /// (1.75) the pick (display-calibration.md, 2026-10-17).
    pub contrast: u8,
    /// Windows Mobile's own picture: no curve and no added saturation
    /// (display-calibration.md: "Original stays a choice").
    pub original: bool,
    /// The cards Today's slot pages through, in order, each on or off
    /// (R665, Settings > Today's cards).
    pub today: TodayCards,
    /// The ring's cards in the user's own order (R1146).
    pub ring: RingOrder,
    /// Which sounds the OS makes (Settings > Sounds & notifications, R781).
    pub sounds: Sounds,
    /// The sound's level, 0-100, and whether it is muted: the image's
    /// (it owns the codec and the headset), stamped by the shell on every
    /// copy it hands out (`Shell::system`), never kept here. Settings'
    /// Sounds page shows them and asks [`Change::Volume`], [`Change::Mute`].
    pub volume: u8,
    /// See [`Self::volume`].
    pub muted: bool,
    /// When the screen goes to standby, on battery and on the dock
    /// (Settings > Brightness & power, R783).
    pub power: Power,
    /// The battery's charge, 0-100 (`None` unread: the emulator, the PC),
    /// and whether the dock's power is in: the image's, stamped by the
    /// shell on every copy it hands out as [`Self::volume`] is, never kept.
    pub charge: Option<(u8, bool)>,
    /// The radios as the OS sees them, stamped as [`Self::charge`] is
    /// (Classic's Wireless widget, R1146), never kept.
    pub radios: crate::radio::Now,
    /// The program each of the Axim's program buttons opens (Settings >
    /// Buttons & input, R783).
    pub buttons: Buttons,
    /// A moving list slid by the display, its rows drawn once into a
    /// picture the display moves (R524, the switch of 2026-12-16: the
    /// user drags the same list both ways and picks); else, as before,
    /// composed each frame.
    pub slide_lists: bool,
    /// The Start menu's entries left out (bit `i` for
    /// [`START_MENU`]`[i]`; Settings never: [`START_HIDEABLE`]).
    pub start_hidden: u16,
    /// The on-screen keyboard's size (Settings > Buttons & input, R1128).
    pub keys: KeySize,
    /// The alphabets the on-screen keyboard has beside the plain letters
    /// (R1282; bit `i` for [`ALPHABETS`]`[i]`), none until one is asked for.
    pub alphabets: u8,
}

/// The on-screen keyboard's other alphabets, as Settings names them.
pub const ALPHABETS: [&[u8]; 2] = [b"Greek", b"Cyrillic"];

/// The on-screen keyboard's size (R1128; 2026-12-25). Windows Mobile had
/// two, "large keys" or not, behind its keyboard's own options; ours is
/// three layouts, each filling the same panel, so the bigger the key the
/// fewer the rows, and no page has less room for it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(u8)]
pub enum KeySize {
    /// 30 px keys, six rows: digits, and a strip of words or signs.
    #[default]
    Small,
    /// 35 px keys, five rows: digits; words come up over the keyboard.
    Medium,
    /// 45 px keys, a phone's four rows: digits on a held top row.
    Large,
}

impl KeySize {
    /// Every size, smallest first.
    pub const ALL: [Self; 3] = [Self::Small, Self::Medium, Self::Large];

    /// Its name in Settings.
    #[must_use]
    pub const fn name(self) -> &'static [u8] {
        match self {
            Self::Small => b"Small",
            Self::Medium => b"Medium",
            Self::Large => b"Large",
        }
    }

    /// The size kept as `b` (one that isn't: Small).
    #[must_use]
    pub const fn of(b: u8) -> Self {
        match b {
            1 => Self::Medium,
            2 => Self::Large,
            _ => Self::Small,
        }
    }
}

/// The program each of the Axim's three program buttons opens (Settings >
/// Buttons & input, R783): Windows Mobile 5's Buttons applet let any
/// button start any program. Ours keeps that and the D-pad and Home as
/// they are (the rule: keys behave like Windows Mobile's).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Buttons {
    /// [`APPS`]' index for the Calendar, Contacts and Record buttons, in
    /// that order; each one of [`Buttons::CHOICES`].
    pub apps: [u8; 3],
}

impl Buttons {
    /// The programs a button may open, in the order a tap steps through
    /// them (the ring's pages are reached by their own orbs).
    pub const CHOICES: [u8; 8] = [0, 1, 2, 3, 4, MUSIC, 5, WIRELESS];
    /// The buttons' names, in [`Self::apps`]' order.
    pub const NAMES: [&'static str; 3] = ["Calendar button", "Contacts button", "Record button"];
    /// A new device's: as printed on them, Record a new note (Windows
    /// Mobile's opened Notes recording one).
    pub const DEFAULT: Self = Self { apps: [0, 1, 3] };

    /// As kept beside the settings: a mark, then each button's program.
    #[must_use]
    pub const fn record(&self) -> [u8; 4] {
        [0xB7, self.apps[0], self.apps[1], self.apps[2]]
    }

    /// A [`Self::record`] read back: `None` unless it is one, whole.
    #[must_use]
    pub fn of(b: &[u8]) -> Option<Self> {
        let b = b.get(..4)?;
        let ok = b[0] == 0xB7 && b[1..].iter().all(|a| Self::CHOICES.contains(a));
        ok.then(|| Self {
            apps: [b[1], b[2], b[3]],
        })
    }

    /// Button `k`'s program stepped `by` (+1 or -1) around [`Self::CHOICES`].
    #[must_use]
    pub fn stepped(mut self, k: usize, by: i8) -> Self {
        if let Some(a) = self.apps.get_mut(k) {
            let at = Self::CHOICES.iter().position(|c| c == a).unwrap_or(0);
            let n = Self::CHOICES.len() as i16;
            *a = Self::CHOICES[(at as i16 + i16::from(by)).rem_euclid(n) as usize];
        }
        self
    }
}

/// When the screen goes to standby (R136's dimmed clock face) after the
/// last touch or press (Settings > Brightness & power, R783). Windows
/// Mobile 5's Backlight applet had two "turn off backlight if device is not
/// used for" times, on battery and on external power, then a second pair
/// to suspend; ours dims to the clock face (readable, R136), so one time
/// each is the whole choice, picked from a short list (the D-pad steps it).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Power {
    /// The time on battery: an index into [`Power::BATTERY_S`].
    pub battery: u8,
    /// The time on the dock's power: an index into [`Power::DOCKED_S`].
    pub docked: u8,
}

impl Power {
    /// On battery's times, seconds (0: never).
    pub const BATTERY_S: [u16; 5] = [30, 60, 120, 300, 0];
    /// On the dock's times, seconds (0: never).
    pub const DOCKED_S: [u16; 5] = [60, 300, 600, 1800, 0];
    /// A new device's: a minute on battery, five on the dock (R136's).
    pub const DEFAULT: Self = Self {
        battery: 1,
        docked: 1,
    };

    /// The idle time before standby, ms (`None`: never), on the dock's
    /// power or on battery.
    #[must_use]
    pub fn idle_ms(&self, docked: bool) -> Option<u32> {
        let (list, at) = if docked {
            (&Self::DOCKED_S, self.docked)
        } else {
            (&Self::BATTERY_S, self.battery)
        };
        let s = list.get(usize::from(at)).copied().unwrap_or(0);
        (s != 0).then(|| u32::from(s) * 1000)
    }

    /// As kept beside the settings: a mark, the two indexes, a zero.
    #[must_use]
    pub const fn record(&self) -> [u8; 4] {
        [0xB0, self.battery, self.docked, 0]
    }

    /// A [`Self::record`] read back: `None` unless it is one, whole.
    #[must_use]
    pub fn of(b: &[u8]) -> Option<Self> {
        let b = b.get(..4)?;
        let ok = b[0] == 0xB0
            && usize::from(b[1]) < Self::BATTERY_S.len()
            && usize::from(b[2]) < Self::DOCKED_S.len()
            && b[3] == 0;
        ok.then_some(Self {
            battery: b[1],
            docked: b[2],
        })
    }
}

/// Which sounds the OS makes (Settings > Sounds & notifications, R781;
/// Windows Mobile 5's Sounds & Notifications "Enable sounds for" boxes).
/// The volume itself is the title bar's (R778) and the image's.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Sounds {
    /// A reminder (Calendar's alert, a task's time) chimes; off, it shows
    /// its banner silently. An alarm rings either way.
    pub reminders: bool,
    /// An alarm rings while the sound is muted (as a phone's alarm does on
    /// silent; Windows Mobile's Off silenced it too, and a missed alarm is
    /// worse than a sound when muted).
    pub alarms_through_mute: bool,
    /// The OS's own sound as it starts and as it stops (R860).
    pub start_stop: bool,
    /// How headphones sound, wired or Bluetooth.
    pub phones: Phones,
}

/// Bass, treble and 3D sound.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Tone {
    /// Bass, 1.5 dB steps from -4 to 6 (0: as it is).
    pub bass: i8,
    /// Treble, the same steps.
    pub treble: i8,
    /// Treble from 4 kHz up, where voices are clear, not from 8.
    pub low: bool,
    /// 3D sound, 0 (off) to 8.
    pub wide: u8,
}

/// How headphones sound (Settings > Sounds & notifications > Headphones,
/// R740; the pick B, 2026-12-26). Windows Mobile's three sliders reached
/// the wired jack alone; ours are heard on a Bluetooth headset too, with
/// three sounds ready made beside the user's own.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Phones {
    /// Which of [`Phones::NAMES`]: 0 is off, the last the user's own.
    pub kind: u8,
    /// The user's own, kept while another is chosen.
    pub own: Tone,
}

impl Phones {
    /// The choices, in their order.
    pub const NAMES: [&[u8]; 5] = [b"Off", b"Bass", b"Voices", b"Bright", b"My own"];
    /// The user's own in [`Self::NAMES`].
    pub const OWN: u8 = 4;
    /// The lowest and the highest step of bass and treble.
    pub const STEPS: (i8, i8) = (-4, 6);
    /// The strongest 3D sound.
    pub const WIDE: u8 = 8;

    /// The sound chosen.
    #[must_use]
    pub const fn now(&self) -> Tone {
        let (bass, treble, low) = match self.kind {
            1 => (4, 0, false),
            2 => (-2, 2, true),
            3 => (0, 4, false),
            Self::OWN => return self.own,
            _ => (0, 0, false),
        };
        Tone {
            bass,
            treble,
            low,
            wide: 0,
        }
    }

    /// Choice `kind` taken. The user's own, never set yet, starts as what
    /// is heard now.
    #[must_use]
    pub fn chosen(mut self, kind: u8) -> Self {
        if kind == Self::OWN && self.own == Tone::default() {
            self.own = self.now();
        }
        self.kind = kind.min(Self::OWN);
        self
    }

    /// Slider `k` (bass, treble, 3D sound) at `v`, held in its range: the
    /// user's own from here on, the rest as heard now.
    #[must_use]
    pub fn set(self, k: u8, v: i8) -> Self {
        let mut own = self.now();
        let tone = v.clamp(Self::STEPS.0, Self::STEPS.1);
        match k {
            0 => own.bass = tone,
            1 => own.treble = tone,
            _ => own.wide = v.clamp(0, Self::WIDE as i8) as u8,
        }
        Self {
            kind: Self::OWN,
            own,
        }
    }
}

impl Sounds {
    /// A new device's: reminders chime, alarms ring through mute.
    pub const DEFAULT: Self = Self {
        reminders: true,
        alarms_through_mute: true,
        start_stop: true,
        phones: Phones {
            kind: 0,
            own: Tone {
                bass: 0,
                treble: 0,
                low: false,
                wide: 0,
            },
        },
    };

    /// As kept beside the settings: a mark; a bit each, then the
    /// headphones' choice (3 bits) and their treble's corner; their bass
    /// and treble, a signed half each; their 3D sound. A record from before
    /// the headphones has zeros for them: off. The startup and shutdown
    /// sounds' bit is set when they are *off*, for the same reason.
    #[must_use]
    pub const fn record(&self) -> [u8; 4] {
        [
            0x5D,
            self.reminders as u8
                | (self.alarms_through_mute as u8) << 1
                | self.phones.kind << 2
                | (self.phones.own.low as u8) << 5
                | (!self.start_stop as u8) << 6,
            self.phones.own.bass as u8 & 15 | (self.phones.own.treble as u8) << 4,
            self.phones.own.wide,
        ]
    }

    /// A [`Self::record`] read back: `None` unless it is one, whole.
    #[must_use]
    pub fn of(b: &[u8]) -> Option<Self> {
        let b = b.get(..4)?;
        // (the halves' signs)
        let (bass, treble) = ((b[2] << 4) as i8 >> 4, b[2] as i8 >> 4);
        let (low, high) = Phones::STEPS;
        let kind = b[1] >> 2 & 7;
        if b[0] != 0x5D
            || b[1] >> 7 != 0
            || kind > Phones::OWN
            || bass.min(treble) < low
            || bass.max(treble) > high
            || b[3] > Phones::WIDE
        {
            return None;
        }
        Some(Self {
            reminders: b[1] & 1 != 0,
            alarms_through_mute: b[1] & 2 != 0,
            start_stop: b[1] & 64 == 0,
            phones: Phones {
                kind,
                own: Tone {
                    bass,
                    treble,
                    low: b[1] & 32 != 0,
                    wide: b[3],
                },
            },
        })
    }
}

/// A card Today's slot can show (R665, the community's). Windows Mobile
/// stacked its Today items as rows until the screen ran out; SPB Mobile
/// Shell paged widgets. Ours: Modern's one card slot pages through the
/// cards chosen here, in the order set (a tap on its dots or the D-pad's
/// Left and Right on it), and Classic shows them as rows; Windows Mobile's
/// own plug-ins join the list once the compatibility layer runs them
/// (ADR-0016).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum TodayCard {
    /// The day's appointments and the tasks due (Calendar and Tasks).
    Agenda = 0,
    /// The network joined and the Bluetooth device connected.
    Wireless = 1,
}

impl TodayCard {
    /// Every card, in the default order.
    pub const ALL: [Self; TODAY_CARDS] = [Self::Agenda, Self::Wireless];

    /// Its name in Settings.
    #[must_use]
    pub const fn name(self) -> &'static [u8] {
        match self {
            Self::Agenda => b"Agenda",
            Self::Wireless => b"Wireless",
        }
    }

    const fn of(b: u8) -> Option<Self> {
        match b {
            0 => Some(Self::Agenda),
            1 => Some(Self::Wireless),
            _ => None,
        }
    }
}

/// How many cards there are.
pub const TODAY_CARDS: usize = 2;

/// Today's cards: their order and which are on (`on[i]` is `order[i]`'s).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TodayCards {
    /// The cards in the order they page.
    pub order: [TodayCard; TODAY_CARDS],
    /// Each place's card shown.
    pub on: [bool; TODAY_CARDS],
}

impl TodayCards {
    /// Every card on, Agenda first (Today as it was before R665).
    pub const DEFAULT: Self = Self {
        order: TodayCard::ALL,
        on: [true; TODAY_CARDS],
    };

    /// The cards shown, in order.
    pub fn shown(&self) -> impl Iterator<Item = TodayCard> + '_ {
        self.order
            .iter()
            .zip(self.on)
            .filter(|(_, o)| *o)
            .map(|(c, _)| *c)
    }

    /// The place `at` switched on or off; the last card on stays on (the
    /// slot is never empty). Whether it changed.
    pub fn toggle(&mut self, at: usize) -> bool {
        let Some(&o) = self.on.get(at) else {
            return false;
        };
        if o && self.on.iter().filter(|o| **o).count() == 1 {
            return false;
        }
        self.on[at] = !o;
        true
    }

    /// The place `at` moved one up (`up`) or down, its switch with it.
    /// Whether it moved.
    pub fn shift(&mut self, at: usize, up: bool) -> bool {
        let to = if up {
            at.checked_sub(1)
        } else {
            Some(at + 1).filter(|&t| t < TODAY_CARDS)
        };
        let Some(to) = to.filter(|_| at < TODAY_CARDS) else {
            return false;
        };
        self.order.swap(at, to);
        self.on.swap(at, to);
        true
    }

    /// As kept beside the settings: a mark, then each place's card with
    /// bit 7 set when it is off, the rest zero.
    #[must_use]
    pub fn record(&self) -> [u8; 4] {
        let mut b = [0xD7, 0, 0, 0];
        for i in 0..TODAY_CARDS {
            b[1 + i] = self.order[i] as u8 | if self.on[i] { 0 } else { 0x80 };
        }
        b
    }

    /// A [`Self::record`] read back: `None` unless whole, each card once,
    /// and one on.
    #[must_use]
    pub fn of(b: &[u8]) -> Option<Self> {
        let b = b.get(..4)?;
        if b[0] != 0xD7 || b[1 + TODAY_CARDS..].iter().any(|&x| x != 0) {
            return None;
        }
        let mut t = Self::DEFAULT;
        for i in 0..TODAY_CARDS {
            t.order[i] = TodayCard::of(b[1 + i] & 0x7F)?;
            t.on[i] = b[1 + i] & 0x80 == 0;
        }
        let each_once = TodayCard::ALL
            .iter()
            .all(|c| t.order.iter().filter(|o| *o == c).count() == 1);
        (each_once && t.on.contains(&true)).then_some(t)
    }
}

/// The contrast slider's last step (strength 4.00).
pub const CONTRAST_MAX: u8 = 12;
/// The pick, strength 1.75 (looks strength run 4, 2026-10-17).
pub const CONTRAST_DEFAULT: u8 = 3;

/// The picture's contrast and Original as kept beside the settings (four
/// bytes: a mark, the contrast step, Original, a spare); `None` for
/// anything else (a record from before the setting: the default stands).
#[must_use]
pub const fn picture_record(contrast: u8, original: bool) -> [u8; 4] {
    [0xD5, contrast, original as u8, 0]
}

/// The contrast and Original [`picture_record`] kept, if whole and in
/// range.
#[must_use]
pub fn picture_of(b: &[u8]) -> Option<(u8, bool)> {
    match *b.get(..4)? {
        [0xD5, c, o, 0] if c <= CONTRAST_MAX && o <= 1 => Some((c, o == 1)),
        _ => None,
    }
}

/// Each look's glass shade at the tint slider's ends (dark look, light
/// look): the RGB the glass's colours move toward below 50 and above it.
/// The dark look runs from black to the lightest grey white words keep
/// 7:1 on (relative luminance 0.10: sRGB 0x59), the light look from the
/// darkest grey black words keep 7:1 on (0.30: sRGB 0x95) to white.
pub const TINT_BANDS: [(u32, u32); 2] = [(0x00_0000, 0x59_5959), (0x95_9595, 0xFF_FFFF)];

/// The glass's shades and streaks as kept beside the settings (four
/// bytes: a mark, the dark look's shade, the streaks, the light look's
/// shade; R560).
#[must_use]
pub const fn glass_record(tints: [u8; 2], streaks: u8) -> [u8; 4] {
    [0xD4, tints[0], streaks, tints[1]]
}

/// The shades (dark, light) and streaks [`glass_record`] kept, if whole
/// and in range; a record of the one shade both looks shared (mark 0xD3,
/// 2026-12-06's first build) gives it to both. A record from before them:
/// `None`, the approved 50s stand.
#[must_use]
pub fn glass_of(b: &[u8]) -> Option<([u8; 2], u8)> {
    match *b.get(..4)? {
        [0xD4, d, s, l] if d <= 100 && s <= 100 && l <= 100 => Some(([d, l], s)),
        [0xD3, t, s, 0] if t <= 100 && s <= 100 => Some(([t, t], s)),
        _ => None,
    }
}

/// The dimmest the brightness goes (percent, perceptual): the light at its
/// own dimmest, Windows Mobile's, and the picture at an eighth ("very dark"
/// but readable, 2026-10-16; docs/hw/backlight.md).
pub const LIGHT_LEVEL_MIN: u8 = 2;

/// The light's own dimmest, Windows Mobile's: a button that wakes the screen
/// never brings it back darker (2026-10-16).
pub const LIGHT_LEVEL_WAKE: u8 = 5;

/// The levels the brightness slider stops at: [`LIGHT_LEVEL_WAKE`] is Windows Mobile's
/// dimmest light, and below it the picture darkens instead (the choice A, 2026-10-16).
pub const LIGHT_LEVELS: [u8; 15] = [2, 3, 4, 5, 7, 10, 20, 30, 40, 50, 60, 70, 80, 90, 100];

/// Where `level` stands on the slider's track, 0-100: the stops evenly
/// apart, so the pen reaches the night ones as easily as the rest (at their
/// own percent they would be 2 px from one another).
#[must_use]
pub fn light_level_place(level: u8) -> u8 {
    let k = LIGHT_LEVELS.iter().filter(|&&l| l < level).count();
    (k * 100 / (LIGHT_LEVELS.len() - 1)) as u8
}

/// The stop nearest `place` on the track ([`light_level_place`]).
#[must_use]
pub fn light_level_at(place: u8) -> u8 {
    LIGHT_LEVELS
        .into_iter()
        .min_by_key(|&l| light_level_place(l).abs_diff(place))
        .unwrap_or(100)
}

/// The next stop from `v`, brighter or darker; the last one stays.
#[must_use]
pub fn light_level_next(v: u8, brighter: bool) -> u8 {
    if brighter {
        LIGHT_LEVELS.into_iter().find(|&l| l > v).unwrap_or(100)
    } else {
        LIGHT_LEVELS
            .into_iter()
            .rfind(|&l| l < v)
            .unwrap_or(LIGHT_LEVEL_MIN)
    }
}

/// The brightness as kept beside the settings: its own four bytes, a mark,
/// the level in use, the other power source's (0: the same) and whether the
/// level in use is the dock's. The last two were zeros before they were
/// kept, so an older record reads back unchanged.
#[must_use]
pub const fn light_level_record(level: u8, other: (u8, bool)) -> [u8; 4] {
    [0xD1, level, other.0, other.1 as u8]
}

/// What [`light_level_record`] kept, if whole and in range; `None` for
/// anything else (a record from before the setting: 100 stands).
#[must_use]
pub fn light_level_of(b: &[u8]) -> Option<(u8, (u8, bool))> {
    let good = |l: u8| (LIGHT_LEVEL_MIN..=100).contains(&l);
    match *b.get(..4)? {
        [0xD1, l, o, d @ 0..=1] if good(l) && (o == 0 || good(o)) => Some((l, (o, d == 1))),
        _ => None,
    }
}

impl System {
    /// The settings on the dock's power or on battery: the brightness that
    /// source had last.
    ///
    /// Rule 0: Windows Mobile keeps the two apart behind two pages of
    /// sliders; ours has the one slider, which means the power you are on.
    #[must_use]
    pub const fn on_power(mut self, docked: bool) -> Self {
        let (other, is_docks) = self.light_other;
        if is_docks != docked {
            let now = self.light_level;
            if other != 0 {
                self.light_level = other;
            }
            self.light_other = (now, docked);
        }
        self
    }
}

/// No hue: a grey picture ([`leading_hue`]).
pub const NO_HUE: u8 = 255;

/// The one color of the apps' backgrounds when each app doesn't have its
/// own.
///
/// Iterate, don't imitate (rule 0). **Windows Vista** gave a color mixer
/// (hue, saturation, brightness: most mixes made the glass unreadable);
/// **Windows Mobile** a list of fixed themes; **Android 12** takes the
/// colors from the wallpaper and nothing else. **Ours** lets the user pick
/// only the hue (from the wallpaper, a swatch, or anywhere on a strip):
/// how strong and how bright it is stay the look's, as the apps' own
/// colors are, so every choice keeps the words' contrast and no check can
/// fail on a user's color. One byte.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Color {
    /// The wallpaper's leading hue (a grey wallpaper: [`Color::Graphite`]).
    #[default]
    Wallpaper,
    /// A cool grey.
    Graphite,
    /// A hue, in steps of two degrees (0 to 179: red, round through green
    /// and blue).
    Hue(u8),
}

/// The swatches the page offers: their names and colors ([`Color::Hue`]s
/// but the first).
pub const SWATCHES: [(&str, Color); 8] = [
    ("Graphite", Color::Graphite),
    ("Sky", Color::Hue(105)),
    ("Teal", Color::Hue(85)),
    ("Moss", Color::Hue(50)),
    ("Amber", Color::Hue(15)),
    ("Clay", Color::Hue(6)),
    ("Rose", Color::Hue(170)),
    ("Violet", Color::Hue(125)),
];

impl Color {
    /// The color itself, as an app's own is (muted for the glass, the
    /// look's curve on it), the wallpaper's hue `wall_hue` given.
    #[must_use]
    pub const fn tint(self, wall_hue: u8) -> Argb {
        let h = match self {
            Self::Wallpaper if wall_hue < 180 => wall_hue,
            Self::Hue(h) if h < 180 => h,
            _ => return theme(0xFF8E_96A0),
        };
        // The apps' own colors' strength and brightness (47%, 85%).
        let (v, s) = (217i32, 120i32);
        let (sector, f) = (h as i32 / 30, h as i32 % 30);
        let p = v * (256 - s) / 256;
        let q = v * (256 - s * f / 30) / 256;
        let t = v * (256 - s * (30 - f) / 30) / 256;
        let (r, g, b) = match sector {
            0 => (v, t, p),
            1 => (q, v, p),
            2 => (p, v, t),
            3 => (p, q, v),
            4 => (t, p, v),
            _ => (v, p, q),
        };
        theme(0xFF00_0000 | (r as u32) << 16 | (g as u32) << 8 | b as u32)
    }

    const fn byte(self) -> u8 {
        match self {
            Self::Hue(h) => h,
            Self::Graphite => 254,
            Self::Wallpaper => 255,
        }
    }

    const fn of(b: u8) -> Option<Self> {
        match b {
            0..180 => Some(Self::Hue(b)),
            254 => Some(Self::Graphite),
            255 => Some(Self::Wallpaper),
            _ => None,
        }
    }
}

/// The leading hue of a picture given as small cells (`0xRRGGBB` each: the
/// 60 x 80 means the frost is made from, so it costs no pass of its own):
/// the hue most of its color lies near, in [`Color::Hue`]'s steps, or
/// [`NO_HUE`] for a picture with next to no color.
///
/// Android 12 clusters the wallpaper's pixels in a perceptual color space
/// and scores the clusters (its Monet engine: thousands of lines, floating
/// point). All a backdrop needs is one hue, so ours is twelve bins of hue
/// weighted by how colorful each cell is, and the heaviest bin's own mean:
/// whole numbers, one pass over 4,800 cells.
#[must_use]
pub fn leading_hue(cells: &[u32]) -> u8 {
    let mut weight = [0u32; 12];
    let mut sum = [0u32; 12];
    for &c in cells {
        let (r, g, b) = (
            ((c >> 16) & 0xFF) as i32,
            ((c >> 8) & 0xFF) as i32,
            (c & 0xFF) as i32,
        );
        let (max, min) = (r.max(g).max(b), r.min(g).min(b));
        let chroma = max - min;
        if chroma < 20 {
            continue;
        }
        let h = if max == r {
            30 * (g - b) / chroma
        } else if max == g {
            60 + 30 * (b - r) / chroma
        } else {
            120 + 30 * (r - g) / chroma
        }
        .rem_euclid(180) as u32;
        let bin = (h / 15) as usize;
        weight[bin] += chroma as u32;
        sum[bin] += h * chroma as u32;
    }
    let best = (0..12).max_by_key(|&k| weight[k]).unwrap_or(0);
    // Next to no color: under three levels of it a cell, in its best bin.
    if weight[best] < 3 * cells.len().max(1) as u32 {
        return NO_HUE;
    }
    (sum[best] / weight[best]) as u8
}

/// The apps' background: what Settings > App background keeps.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct AppBackground {
    /// Its style.
    pub style: Style,
    /// Each app in its own color ("A color for each app").
    pub per_app: bool,
    /// The one color when they don't.
    pub color: Color,
    /// How light the whole picture is, 0 to 100
    /// (`aurora::Backdrop::lightness`; R567: the byte the Contrast slider
    /// kept, 50 the style as drawn either way).
    pub lightness: u8,
}

impl AppBackground {
    /// A new device's: Soft ribbons (2026-12-05), each app its own
    /// color as before.
    pub const DEFAULT: Self = Self {
        style: Style::SoftRibbons,
        per_app: true,
        color: Color::Wallpaper,
        lightness: crate::aurora::LIGHTNESS,
    };

    /// The bytes [`AppBackground::decode`] reads (the last three spare).
    #[must_use]
    pub const fn encode(&self) -> [u8; 8] {
        [
            0xB1,
            self.style as u8,
            self.per_app as u8,
            self.color.byte(),
            self.lightness,
            0,
            0,
            0,
        ]
    }

    /// What `b` keeps; `None` for anything else (a record from before the
    /// setting, damage: the default stands).
    #[must_use]
    pub fn decode(b: &[u8]) -> Option<Self> {
        let b: &[u8; 8] = b.get(..8)?.try_into().ok()?;
        if b[0] != 0xB1 || b[2] > 1 || b[4] > 100 {
            return None;
        }
        Some(Self {
            style: Style::of(b[1])?,
            per_app: b[2] == 1,
            color: Color::of(b[3])?,
            lightness: b[4],
        })
    }
}

impl System {
    /// The settings of a new device.
    pub const DEFAULT: Self = Self {
        desktop: Desktop::Modern,
        motion: Motion::Full,
        light: Light::Auto,
        wallpaper: Wallpaper::BuiltIn,
        glass: 50,
        dim_at_night: false,
        wallpapers: 0,
        backdrop: AppBackground::DEFAULT,
        wall_hue: NO_HUE,
        light_level: 100,
        light_other: (0, false),
        tints: [50, 50],
        lit: false,
        streaks: 50,
        contrast: CONTRAST_DEFAULT,
        original: false,
        today: TodayCards::DEFAULT,
        ring: RingOrder::DEFAULT,
        sounds: Sounds::DEFAULT,
        volume: 50,
        muted: false,
        power: Power::DEFAULT,
        charge: None,
        radios: crate::radio::Now::OFF,
        buttons: Buttons::DEFAULT,
        slide_lists: false,
        start_hidden: 0,
        keys: KeySize::Small,
        alphabets: 0,
    };

    /// The glass's shade in the look shown now ([`Self::lit`]).
    #[must_use]
    pub const fn shade(&self) -> u8 {
        self.tints[self.lit as usize]
    }

    /// The backdrop behind an app whose own color is `app`, in the `light`
    /// or the dark look.
    #[must_use]
    pub const fn backdrop_for(&self, app: Argb, light: bool) -> Backdrop {
        Backdrop {
            tint: if self.backdrop.per_app {
                app
            } else {
                self.backdrop.color.tint(self.wall_hue)
            },
            light,
            style: self.backdrop.style,
            lightness: self.backdrop.lightness,
            streaks: self.streaks,
        }
    }

    /// `c` applied, if it is allowed now (a pack number past the card's
    /// pack, a darkness over 100: refused, `None`).
    #[must_use]
    pub fn with(self, c: Change) -> Option<Self> {
        let mut s = self;
        match c {
            Change::Desktop(d) => s.desktop = d,
            Change::Motion(m) => s.motion = m,
            Change::Light(l) => s.light = l,
            Change::Wallpaper(Wallpaper::Pack(n)) if n >= self.wallpapers => return None,
            Change::Wallpaper(w) => s.wallpaper = w,
            Change::OwnWallpaper(_) => s.wallpaper = Wallpaper::Own,
            Change::Glass(g) if g > 100 => return None,
            Change::Glass(g) => s.glass = g,
            Change::DimAtNight(d) => s.dim_at_night = d,
            Change::BackdropStyle(v) => s.backdrop.style = v,
            Change::BackdropPerApp(v) => s.backdrop.per_app = v,
            Change::BackdropColor(Color::Hue(h)) if h >= 180 => return None,
            Change::BackdropColor(v) => s.backdrop.color = v,
            Change::BackdropLightness(v) if v > 100 => return None,
            Change::BackdropLightness(v) => s.backdrop.lightness = v,
            Change::LightLevel(v) if !(LIGHT_LEVEL_MIN..=100).contains(&v) => return None,
            Change::LightLevel(v) => s.light_level = v,
            Change::Tint(v) | Change::Streaks(v) if v > 100 => return None,
            Change::Tint(v) => s.tints[usize::from(s.lit)] = v,
            Change::Streaks(v) => s.streaks = v,
            Change::Contrast(v) if v > CONTRAST_MAX => return None,
            Change::Contrast(v) => s.contrast = v,
            Change::Original(v) => s.original = v,
            Change::Today(t) if !t.on.contains(&true) => return None,
            Change::Today(t) => s.today = t,
            Change::Ring(o) => s.ring = o,
            Change::Volume(v) if v > 100 => return None,
            // (a level set unmutes, as the title bar's slider does)
            Change::Volume(v) => (s.volume, s.muted) = (v, false),
            Change::Mute(m) => s.muted = m,
            Change::Sounds(v) => s.sounds = v,
            Change::Power(p) if Power::of(&p.record()).is_none() => return None,
            Change::Power(p) => s.power = p,
            Change::Buttons(b) if Buttons::of(&b.record()).is_none() => return None,
            Change::Buttons(b) => s.buttons = b,
            Change::SlideLists(v) => s.slide_lists = v,
            Change::StartHidden(v) => s.start_hidden = v & START_HIDEABLE,
            Change::Keys(v) => s.keys = v,
            Change::Alphabets(v) => s.alphabets = v & ((1 << ALPHABETS.len()) - 1),
            // An act, not a setting: nothing kept here (the image sets
            // its clock).
            Change::ClockSet(_) => {}
        }
        Some(s)
    }
}

impl System {
    /// The bytes [`System::decode`] reads: a version, then each setting
    /// (`wallpapers` is the card's, counted at each start, never kept).
    #[must_use]
    pub const fn encode(&self) -> [u8; 8] {
        let (wall, n) = match self.wallpaper {
            Wallpaper::BuiltIn => (0, 0),
            Wallpaper::Pack(n) => (1, n),
            Wallpaper::Own => (2, 0),
        };
        [
            1,
            self.desktop as u8,
            self.motion as u8,
            self.light as u8,
            wall,
            n,
            self.glass,
            self.dim_at_night as u8,
        ]
    }

    /// The settings `b` keeps, any value out of range refused whole (a
    /// damaged record never half applies), the card's pack count
    /// `wallpapers` given; a pack wallpaper past it falls back to the
    /// built-in (the pack taken off the card). The apps' background is
    /// kept beside these bytes ([`AppBackground::encode`]): the default
    /// here, as the wallpaper's hue is.
    #[must_use]
    pub fn decode(b: &[u8], wallpapers: u8) -> Option<Self> {
        let b: &[u8; 8] = b.get(..8)?.try_into().ok()?;
        if b[0] != 1 || b[6] > 100 || b[7] > 1 {
            return None;
        }
        let wallpaper = match (b[4], b[5]) {
            (0, _) => Wallpaper::BuiltIn,
            (1, n) if n < wallpapers => Wallpaper::Pack(n),
            (1, _) => Wallpaper::BuiltIn,
            (2, _) => Wallpaper::Own,
            _ => return None,
        };
        Some(Self {
            desktop: [Desktop::Modern, Desktop::Classic]
                .get(usize::from(b[1]))
                .copied()?,
            motion: [Motion::Full, Motion::Calm, Motion::None]
                .get(usize::from(b[2]))
                .copied()?,
            light: [Light::Auto, Light::Light, Light::Dark]
                .get(usize::from(b[3]))
                .copied()?,
            wallpaper,
            glass: b[6],
            dim_at_night: b[7] == 1,
            wallpapers,
            backdrop: AppBackground::DEFAULT,
            wall_hue: NO_HUE,
            light_level: 100,
            light_other: (0, false),
            tints: [50, 50],
            lit: false,
            streaks: 50,
            contrast: CONTRAST_DEFAULT,
            original: false,
            today: TodayCards::DEFAULT,
            ring: RingOrder::DEFAULT,
            sounds: Sounds::DEFAULT,
            volume: 50,
            muted: false,
            power: Power::DEFAULT,
            charge: None,
            radios: crate::radio::Now::OFF,
            buttons: Buttons::DEFAULT,
            keys: KeySize::Small,
            alphabets: 0,
            slide_lists: false,
            start_hidden: 0,
        })
    }
}

impl Default for System {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// A change to the system's settings a program asks for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Change {
    /// The desktop that is home, switched at once (C2).
    Desktop(Desktop),
    /// How much moves.
    Motion(Motion),
    /// Light, dark or by the sun.
    Light(Light),
    /// The built-in wallpaper or one of the pack's.
    Wallpaper(Wallpaper),
    /// The card's picture `n` (of the `CARDFILES pic` list) made the
    /// wallpaper: cropped to the screen's 3:4, converted once and kept.
    OwnWallpaper(u16),
    /// The glass's darkness, 0-100.
    Glass(u8),
    /// The wallpaper dimmed at night.
    DimAtNight(bool),
    /// The apps' background's style.
    BackdropStyle(Style),
    /// Each app's background in its own color, or all in one.
    BackdropPerApp(bool),
    /// The one color.
    BackdropColor(Color),
    /// How far the apps' background's darks and lights stand apart, 0-100.
    BackdropLightness(u8),
    /// The screen's brightness, [`LIGHT_LEVEL_MIN`]-100 percent.
    LightLevel(u8),
    /// The glass's shade in the look shown now ([`System::lit`]), 0
    /// (darkest) to 100 (lightest).
    Tint(u8),
    /// The glass's streaks' strength, 0-100.
    Streaks(u8),
    /// The picture's contrast step, 0-[`CONTRAST_MAX`].
    Contrast(u8),
    /// Windows Mobile's own picture on or off.
    Original(bool),
    /// Today's cards, their order and which are on (R665).
    Today(TodayCards),
    /// The ring's cards put in another order (R1146, by the shell's own
    /// carousel).
    Ring(RingOrder),
    /// The sound's level, 0-100 (R781: the image's, asked through the
    /// shell as the title bar's slider asks).
    Volume(u8),
    /// The sound muted or not (the title bar's MUTE).
    Mute(bool),
    /// Which sounds the OS makes (R781).
    Sounds(Sounds),
    /// When the screen goes to standby (R783).
    Power(Power),
    /// The program each program button opens (R783).
    Buttons(Buttons),
    /// Moving lists slid by the display, or composed each frame (R524).
    SlideLists(bool),
    /// The Start menu's entries left out ([`System::start_hidden`];
    /// Windows Mobile's Settings > Menus).
    StartHidden(u16),
    /// The on-screen keyboard's size (R1128).
    Keys(KeySize),
    /// The on-screen keyboard's other alphabets ([`System::alphabets`]).
    Alphabets(u8),
    /// The clock set by hand (Settings > Clock & alarms): the local
    /// minute since 1970 it is now. The image takes it as it takes the
    /// PC's time over the dock (anchored to the real-time clock and the
    /// card), so it holds across a restart; the PC's time wins again when
    /// docked.
    ClockSet(u32),
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    #[test]
    fn who_started_it_decides_what_moves() {
        for (m, own) in [
            (Motion::Full, [true, true, true]),
            (Motion::Calm, [true, true, false]),
            (Motion::None, [true, false, false]),
        ] {
            assert_eq!(
                [Cause::Job, Cause::Hand, Cause::Itself].map(|c| m.moves(c)),
                own
            );
        }
    }

    /// Nothing asks the setting itself (docs/design/motion.md): only
    /// `Motion::moves` decides, and Settings' own page shows it.
    #[test]
    fn no_source_compares_the_motion_setting() {
        fn walk(d: &std::path::Path, bad: &mut std::vec::Vec<std::string::String>) {
            for e in std::fs::read_dir(d).unwrap().flatten() {
                let p = e.path();
                let name = e.file_name().into_string().unwrap();
                if p.is_dir() {
                    if name != "target" && name != "tests" {
                        walk(&p, bad);
                    }
                } else if name.ends_with(".rs") && !name.contains("tests") {
                    let settings = p.ends_with("settings/src/lib.rs");
                    for (n, l) in std::fs::read_to_string(&p).unwrap().lines().enumerate() {
                        let asks = [
                            "sys.motion",
                            "system.motion",
                            "system().motion",
                            "cx.motion",
                        ]
                        .iter()
                        .any(|m| {
                            l.split(m).skip(1).any(|r| {
                                let r = r.trim_start();
                                ["==", "!=", "{", " as"].iter().any(|o| r.starts_with(o))
                            })
                        });
                        if asks && !settings {
                            bad.push(std::format!("{}:{}: {}", p.display(), n + 1, l.trim()));
                        }
                    }
                }
            }
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut bad = std::vec::Vec::new();
        for d in ["apps", "shell", "services"] {
            walk(&root.join(d), &mut bad);
        }
        assert!(bad.is_empty(), "ask Motion::moves: {bad:#?}");
    }

    /// os-0030's crash: a name handed over by a program built with
    /// another layout has a length past its buffer; it reads as the whole
    /// buffer, never a panic.
    #[test]
    fn a_name_s_bad_length_never_panics() {
        let bad = Name {
            b: [b'x'; 24],
            n: 87,
        };
        assert_eq!(bad.get().len(), 24);
        assert_eq!(Name::of(b"Settings").get(), b"Settings");
        // a program's Text with a bad length: checked at the boundary
        let t = crate::Text::<64>::bad_len_for_test(crate::Text::of(b"CARDPLAY"), 200);
        assert_eq!(t.sane().get().len(), 64);
        assert!(t.sane().get().starts_with(b"CARDPLAY"));
    }

    /// R665: Today's cards toggle (never the last one off), move with
    /// their switches, keep through their record, and a damaged or
    /// doubled record is refused.
    #[test]
    fn todays_cards_order_switch_and_keep() {
        let mut t = TodayCards::DEFAULT;
        {
            let mut k = t.shown();
            assert_eq!(
                (k.next(), k.next(), k.next()),
                (Some(TodayCard::Agenda), Some(TodayCard::Wireless), None)
            );
        }
        assert!(t.toggle(0));
        assert!(!t.toggle(1), "the last card on stays on");
        {
            let mut k = t.shown();
            assert_eq!((k.next(), k.next()), (Some(TodayCard::Wireless), None));
        }
        assert!(t.shift(1, true));
        assert_eq!(t.order, [TodayCard::Wireless, TodayCard::Agenda]);
        assert_eq!(t.on, [true, false]);
        assert!(!t.shift(0, true) && !t.shift(1, false) && !t.shift(5, true));
        assert_eq!(TodayCards::of(&t.record()), Some(t));
        assert_eq!(TodayCards::of(&[0xD7, 0, 0, 0]), None, "Agenda twice");
        assert_eq!(TodayCards::of(&[0xD7, 0x80, 0x81, 0]), None, "none on");
        assert_eq!(TodayCards::of(&[0xD5, 0, 1, 0]), None);
        assert_eq!(TodayCards::of(&[0xD7, 0, 1]), None);
        // Which sounds play (R781): each kept, a damaged record refused
        for v in [
            Sounds::DEFAULT,
            Sounds {
                reminders: false,
                start_stop: false,
                ..Sounds::DEFAULT
            },
            Sounds {
                alarms_through_mute: false,
                ..Sounds::DEFAULT
            },
        ] {
            assert_eq!(Sounds::of(&v.record()), Some(v));
        }
        // (a record kept before the startup sound's bit: on, R860)
        assert_eq!(Sounds::of(&[0x5D, 3, 0, 0]), Some(Sounds::DEFAULT));
        assert!(!Sounds::of(&[0x5D, 0x43, 0, 0]).unwrap().start_stop);
        assert_eq!(
            Sounds::of(&[0; 4]),
            None,
            "a record from before: the default"
        );
        // The headphones' beside them (R740): a record from before them is
        // off, every step kept, one past its range refused
        let was = Sounds::of(&[0x5D, 3, 0, 0]);
        assert_eq!(was, Some(Sounds::DEFAULT));
        assert_eq!(Sounds::DEFAULT.phones.now(), Tone::default());
        for bass in -4..=6 {
            for (treble, wide) in [(-4, 0), (0, 3), (6, 8)] {
                let own = Tone {
                    bass,
                    treble,
                    low: wide == 3,
                    wide,
                };
                for kind in 0..=Phones::OWN {
                    let v = Sounds {
                        phones: Phones { kind, own },
                        start_stop: bass & 1 == 0,
                        ..Sounds::DEFAULT
                    };
                    assert_eq!(Sounds::of(&v.record()), Some(v));
                }
            }
        }
        for bad in [
            [0x5D, 5 << 2, 0, 0],
            [0x5D, 0x80, 0, 0],
            [0x5D, 0, 7, 0],
            [0x5D, 0, 0xB0, 0],
            [0x5D, 0, 0, 9],
        ] {
            assert_eq!(Sounds::of(&bad), None, "{bad:02X?}");
        }
        // A slider moved makes the sound the user's own, from what was
        // heard; the ready-made ones leave the user's as it is.
        let mine = Phones::default().chosen(1).set(1, 9);
        assert_eq!((mine.kind, mine.own.bass, mine.own.treble), (4, 4, 6));
        assert_eq!(mine.set(2, -1).own.wide, 0);
        assert_eq!(mine.chosen(3).own, mine.own);
        assert_eq!(mine.chosen(3).chosen(4), mine);
        let first = Phones::default().chosen(2).chosen(4);
        assert_eq!(first.own, Phones::default().chosen(2).now());
        // When the screen goes to standby (R783)
        let p = Power {
            battery: 4,
            docked: 2,
        };
        assert_eq!(Power::of(&p.record()), Some(p));
        assert_eq!((p.idle_ms(false), p.idle_ms(true)), (None, Some(600_000)));
        assert_eq!(Power::DEFAULT.idle_ms(false), Some(60_000));
        assert_eq!(Power::of(&[0xB0, 5, 0, 0]), None);
        assert_eq!(Power::of(&[0; 4]), None);
        let bad = Power {
            battery: 9,
            docked: 0,
        };
        assert_eq!(System::DEFAULT.with(Change::Power(bad)), None);
        // The program buttons (R783): kept, stepped around, never Pages
        let b = Buttons::DEFAULT.stepped(2, 1).stepped(0, -1);
        assert_eq!(b.apps, [WIRELESS, 1, 4]);
        assert_eq!(Buttons::of(&b.record()), Some(b));
        assert_eq!(Buttons::of(&[0xB7, 0, 1, PAGES]), None);
        assert_eq!(Buttons::of(&[0; 4]), None);
        let mut round = Buttons::DEFAULT;
        for _ in 0..Buttons::CHOICES.len() {
            round = round.stepped(1, 1);
        }
        assert_eq!(round, Buttons::DEFAULT, "all the way round");
        let bad = Buttons { apps: [9, 0, 0] };
        assert_eq!(System::DEFAULT.with(Change::Buttons(bad)), None);
        assert_eq!(System::DEFAULT.with(Change::Volume(101)), None);
        let m = System::DEFAULT.with(Change::Mute(true)).unwrap();
        assert!(m.muted);
        assert_eq!(
            m.with(Change::Volume(30)).map(|s| (s.volume, s.muted)),
            Some((30, false))
        );
        let s = System::DEFAULT;
        let mut off = TodayCards::DEFAULT;
        off.on = [false; TODAY_CARDS];
        assert_eq!(s.with(Change::Today(off)), None);
        assert_eq!(s.with(Change::Today(t)).map(|s| s.today), Some(t));
    }

    /// R1146: the ring's order goes through the carousel's cards and its
    /// record whole, knows who is beside whom, and a damaged one is refused.
    #[test]
    fn the_ring_s_order_is_kept_and_says_who_is_beside_whom() {
        assert_eq!(RingOrder::DEFAULT.cards(), [0, 1, 2, 3, 4, 5, 6, 7]);
        let o = RingOrder::of_cards(&[0, 3, 1, 2, 7, 5, 6, 4]).unwrap();
        assert_eq!(o.cards(), [0, 3, 1, 2, 7, 5, 6, 4]);
        assert_eq!(RingOrder::of(&o.record()), Some(o));
        assert_eq!(
            RingOrder::of(&RingOrder::DEFAULT.record()),
            Some(RingOrder::DEFAULT)
        );
        assert_eq!((o.beside(0, 1), o.beside(0, -1)), (3, 4));
        assert_eq!((o.beside(3, -1), o.beside(4, 1)), (0, 0));
        assert_eq!((o.place(7), o.place(0)), (4, 0));
        for bad in [
            [1, 0, 2, 3, 4, 5, 6, 7],
            [0, 1, 1, 3, 4, 5, 6, 7],
            [0, 1, 2, 3, 4, 5, 6, 8],
        ] {
            assert_eq!(RingOrder::of_cards(&bad), None, "{bad:?}");
        }
        assert_eq!(RingOrder::of(&[0; 4]), None, "a record from before");
        assert_eq!(RingOrder::of(&[0xD8, 0, 0, 0]), None, "Games seven times");
        let mut b = o.record();
        b[3] |= 0x80;
        assert_eq!(RingOrder::of(&b), None);
        assert_eq!(
            System::DEFAULT.with(Change::Ring(o)).map(|s| s.ring),
            Some(o)
        );
    }

    #[test]
    fn the_picture_is_checked_and_kept_in_its_own_record() {
        let s = System::DEFAULT;
        assert_eq!((s.contrast, s.original), (CONTRAST_DEFAULT, false));
        assert_eq!(s.with(Change::Contrast(CONTRAST_MAX + 1)), None);
        assert_eq!(s.with(Change::Contrast(0)).map(|s| s.contrast), Some(0));
        assert_eq!(
            s.with(Change::Original(true)).map(|s| s.original),
            Some(true)
        );
        for c in 0..=CONTRAST_MAX {
            for o in [false, true] {
                assert_eq!(picture_of(&picture_record(c, o)), Some((c, o)));
            }
        }
        assert_eq!(picture_of(&[0; 4]), None, "from before the setting");
        assert_eq!(picture_of(&[0xD5, CONTRAST_MAX + 1, 0, 0]), None);
        assert_eq!(picture_of(&[0xD5, 3, 2, 0]), None);
        assert_eq!(picture_of(&[0xD5, 3, 0, 1]), None);
        assert_eq!(picture_of(&[0xD5, 3]), None);
    }

    #[test]
    fn the_brightness_stops_go_down_past_windows_mobiles_dimmest_and_back() {
        let mut v = 100;
        for want in LIGHT_LEVELS.into_iter().rev() {
            assert_eq!(v, want);
            assert_eq!(light_level_at(light_level_place(v)), v);
            v = light_level_next(v, false);
        }
        assert_eq!(v, LIGHT_LEVEL_MIN, "the last one stays");
        for want in LIGHT_LEVELS {
            assert_eq!(v, want);
            v = light_level_next(v, true);
        }
        assert_eq!(v, 100);
        assert_eq!(
            (light_level_at(0), light_level_at(100)),
            (LIGHT_LEVEL_MIN, 100)
        );
        assert_eq!((light_level_place(2), light_level_place(100)), (0, 100));
        // a level kept by an older OS, or none of ours
        assert_eq!(light_level_next(55, false), 50);
    }

    #[test]
    fn the_light_level_is_checked_and_kept_in_its_own_record() {
        let s = System::DEFAULT;
        assert_eq!(s.light_level, 100);
        assert_eq!(s.with(Change::LightLevel(LIGHT_LEVEL_MIN - 1)), None);
        assert_eq!(s.with(Change::LightLevel(101)), None);
        assert_eq!(
            s.with(Change::LightLevel(LIGHT_LEVEL_MIN))
                .map(|s| s.light_level),
            Some(LIGHT_LEVEL_MIN)
        );
        for l in LIGHT_LEVEL_MIN..=100 {
            assert_eq!(
                light_level_of(&light_level_record(l, (0, false))),
                Some((l, (0, false)))
            );
        }
        // A record from before the setting (zeros), damage, a short one.
        assert_eq!(light_level_of(&[0; 4]), None);
        assert_eq!(light_level_of(&[0xD1, LIGHT_LEVEL_MIN - 1, 0, 0]), None);
        assert_eq!(light_level_of(&[0xD1, 101, 0, 0]), None);
        assert_eq!(light_level_of(&[0xD1, 80, 1, 0]), None);
        assert_eq!(light_level_of(&[0xD1, 80, 40, 2]), None);
        assert_eq!(light_level_of(&[0xD1, 80]), None);
    }

    #[test]
    fn each_look_keeps_its_own_shade_and_the_record_both() {
        // A change is the look shown's; the other look's stays.
        let dark = System::DEFAULT.with(Change::Tint(20)).unwrap();
        assert_eq!(dark.tints, [20, 50]);
        let lit = System { lit: true, ..dark };
        assert_eq!(lit.shade(), 50, "the light look's own");
        let both = lit.with(Change::Tint(90)).unwrap();
        assert_eq!(both.tints, [20, 90]);
        assert_eq!(System { lit: false, ..both }.shade(), 20);
        assert_eq!(lit.with(Change::Tint(101)), None);
        // Kept and read back; the first build's one shared shade (0xD3)
        // given to both; damage and old records refused.
        assert_eq!(glass_of(&glass_record([20, 90], 70)), Some(([20, 90], 70)));
        assert_eq!(glass_of(&[0xD3, 30, 60, 0]), Some(([30, 30], 60)));
        assert_eq!(glass_of(&[0xD4, 30, 60, 101]), None);
        assert_eq!(glass_of(&[0; 4]), None);
        assert_eq!(glass_of(&[0xD4, 30]), None);
    }

    #[test]
    fn a_change_is_checked_before_it_is_taken() {
        let s = System {
            wallpapers: 10,
            ..System::DEFAULT
        };
        assert_eq!(
            s.with(Change::Wallpaper(Wallpaper::Pack(9)))
                .map(|s| s.wallpaper),
            Some(Wallpaper::Pack(9))
        );
        assert_eq!(s.with(Change::Wallpaper(Wallpaper::Pack(10))), None);
        assert_eq!(
            System::DEFAULT.with(Change::Wallpaper(Wallpaper::Pack(0))),
            None,
            "no pack on the card"
        );
        assert_eq!(s.with(Change::Glass(101)), None);
        assert_eq!(s.with(Change::Glass(100)).map(|s| s.glass), Some(100));
        assert_eq!(
            s.with(Change::Desktop(Desktop::Classic)).map(|s| s.desktop),
            Some(Desktop::Classic)
        );
        assert_eq!(
            s.with(Change::OwnWallpaper(3)).map(|s| s.wallpaper),
            Some(Wallpaper::Own)
        );
    }

    #[test]
    fn the_settings_come_back_as_kept_and_damage_is_refused() {
        let s = System {
            desktop: Desktop::Classic,
            motion: Motion::Calm,
            light: Light::Dark,
            wallpaper: Wallpaper::Pack(7),
            glass: 80,
            dim_at_night: true,
            wallpapers: 10,
            ..System::DEFAULT
        };
        assert_eq!(System::decode(&s.encode(), 10), Some(s));
        // The pack gone from the card: the built-in, the rest kept.
        assert_eq!(
            System::decode(&s.encode(), 0).map(|s| s.wallpaper),
            Some(Wallpaper::BuiltIn)
        );
        for (at, bad) in [(0, 2), (1, 2), (2, 3), (3, 3), (4, 3), (6, 101), (7, 2)] {
            let mut b = s.encode();
            b[at] = bad;
            assert_eq!(System::decode(&b, 10), None, "byte {at} = {bad}");
        }
        assert_eq!(System::decode(&[1, 0, 0], 10), None, "short");
        let own = System {
            wallpaper: Wallpaper::Own,
            ..System::DEFAULT
        };
        assert_eq!(System::decode(&own.encode(), 0), Some(own));
    }

    #[test]
    fn the_apps_background_comes_back_as_kept_and_damage_is_the_default() {
        assert_eq!(AppBackground::DEFAULT.style, Style::SoftRibbons);
        for style in Style::ALL {
            for per_app in [false, true] {
                for color in [
                    Color::Wallpaper,
                    Color::Graphite,
                    Color::Hue(0),
                    Color::Hue(179),
                ] {
                    for lightness in [0, 50, 100] {
                        let b = AppBackground {
                            style,
                            per_app,
                            color,
                            lightness,
                        };
                        assert_eq!(AppBackground::decode(&b.encode()), Some(b));
                    }
                }
            }
        }
        // A record from before the setting (zeros), and each byte wrong.
        assert_eq!(AppBackground::decode(&[0; 8]), None);
        assert_eq!(AppBackground::decode(&[0xB1, 1]), None, "short");
        for (at, bad) in [(0, 0xB0), (1, 10), (2, 2), (3, 180), (3, 253), (4, 101)] {
            let mut b = AppBackground::DEFAULT.encode();
            b[at] = bad;
            assert_eq!(AppBackground::decode(&b), None, "byte {at} = {bad}");
        }
        let s = System::DEFAULT;
        assert_eq!(s.with(Change::BackdropColor(Color::Hue(180))), None);
        assert_eq!(s.with(Change::BackdropLightness(101)), None);
        assert_eq!(
            s.with(Change::BackdropLightness(100))
                .map(|s| s.backdrop_for(1, false).lightness),
            Some(100)
        );
        assert_eq!(
            s.with(Change::BackdropStyle(Style::Linen))
                .map(|s| s.backdrop.style),
            Some(Style::Linen)
        );
    }

    #[test]
    fn one_color_for_every_app_or_each_its_own() {
        let app = 0xFF12_3456;
        let mut s = System::DEFAULT;
        assert_eq!(s.backdrop_for(app, false).tint, app);
        assert_eq!(s.backdrop_for(app, true).style, Style::SoftRibbons);
        s.backdrop.per_app = false;
        // No wallpaper hue known, or a grey wallpaper: graphite.
        assert_eq!(s.backdrop_for(app, false).tint, Color::Graphite.tint(0));
        s.wall_hue = 105;
        assert_eq!(s.backdrop_for(app, false).tint, Color::Hue(105).tint(0));
        s.backdrop.color = Color::Hue(6);
        assert_eq!(s.backdrop_for(app, false).tint, Color::Hue(6).tint(99));
        assert_eq!(SWATCHES[0].1, Color::Graphite);
        assert_ne!(Color::Hue(0).tint(0), Color::Hue(90).tint(0));
    }

    #[test]
    fn a_pictures_leading_hue_is_where_most_of_its_color_is() {
        // A blue sky over a little orange sand: blue (hue 105, 210
        // degrees), the grey cells counting for nothing.
        let mut cells = [0x0080_8080u32; 4800];
        cells[..3000].fill(0x0040_80C0);
        cells[3000..3600].fill(0x00D0_9040);
        assert_eq!(leading_hue(&cells), 105);
        assert_eq!(leading_hue(&[0x00C0_4040; 100]), 0);
        // A grey picture, a nearly grey one, and none at all: no hue.
        assert_eq!(leading_hue(&[0x0070_7070; 4800]), NO_HUE);
        let mut faint = [0x0070_7070u32; 4800];
        faint[..50].fill(0x00FF_0000);
        assert_eq!(leading_hue(&faint), NO_HUE);
        assert_eq!(leading_hue(&[]), NO_HUE);
    }

    #[test]
    fn names_are_kept_by_value_and_apps_found_by_name() {
        assert_eq!(Name::of(b"Inbox").get(), b"Inbox");
        assert_eq!(Name::of(&[b'x'; 40]).get().len(), 24);
        assert_eq!(app(b"Settings"), Some(5));
        assert_eq!(app(b"Calendar"), Some(0));
        assert_eq!(app(b"Inbox"), None);
    }
}
