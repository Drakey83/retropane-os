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
    /// YOUR APPS: One Settings, the owner's pick A for R586).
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
    /// The ring's page `n` beside Today (0 Games ..= 6 System,
    /// docs/design/spb-pages.md SPB-7f): the pages program opened on it.
    Page(u8),
    /// The carousel lifted with ring card `n` in the glow (0 Today, then
    /// the pages, Games first): a page's sideways swipe or the D-pad past
    /// its side, Today's way on every page (R701: the owner, kit os-0018,
    /// "doesnt bring you to carousel view, it just goes to the next page").
    Ring(u8),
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
    /// Wireless on its Bluetooth page (Settings' Bluetooth row; Wi-Fi's
    /// row is [`Place::App`]`(`[`WIRELESS`]`)`, docs/design/wireless.md).
    Bluetooth,
    /// The ring's page `n`, gone back to: the pages program opened as an
    /// app closes (in depth, backwards), the Music app's Back to the page
    /// it was opened from (R763).
    PageBack(u8),
    /// Something not built yet, by its name: the shell's "Not yet" notice
    /// (the owner, 2026-12-04: placeholders are fine for what hasn't
    /// started).
    NotYet(Name),
    /// The shell's lock (R784): [`LOCK_SET`] a new PIN, [`LOCK_OFF`] the PIN
    /// turned off (asked first), [`LOCK_NOW`] the device locked at once.
    /// The shell keeps the PIN; a program never sees it.
    Lock(u8),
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
    // The full-screen Music app (R763), a row like the other apps' (the
    // owner, kit os-0031: "start menu has no music app, like the rest of
    // the other apps have").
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
pub const APPS: [&str; 10] = [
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
];

/// [`APPS`]' index of the ring's pages program.
pub const PAGES: u8 = 6;
/// [`APPS`]' index of Wireless.
pub const WIRELESS: u8 = 7;
/// [`APPS`]' index of the full-screen Music app.
pub const MUSIC: u8 = 8;
/// [`APPS`]' index of Videos.
pub const VIDEOS: u8 = 9;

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

/// [`RING_PAGES`]' index of the Music page (`Place::Page(PAGE_MUSIC)`; a
/// named page, never a bare number: R1008's Classic music line asked for
/// `Place::Ring(2)`, which R701 had made the carousel).
pub const PAGE_MUSIC: u8 = 2;
const _: () = assert!(matches!(
    RING_PAGES[PAGE_MUSIC as usize].as_bytes(),
    b"Music"
));

/// [`APPS`]' index of `name`, if it is an app program.
#[must_use]
pub fn app(name: &[u8]) -> Option<u8> {
    APPS.iter()
        .position(|a| a.as_bytes() == name)
        .map(|n| n as u8)
}

/// The game ports a [`Place::Game`] names (docs/design/porting-guide.md).
pub const GAMES: [&str; 1] = ["Half-Life"];

/// The desktop icon packs' slot (Classic's `ICONS`) each of [`GAMES`]
/// shows: the shell fills it with the game's own icon from the game's
/// files when it gives a pack out (`rp_today::gameicon`), so each game
/// needs a slot of its own, past the set's own icons: Games (slot 8) stays
/// the generic games icon (the owner's run, 2026-12-05: "the half life
/// icon should only be used for its self not just generic games").
pub const GAME_ICONS: [u8; 1] = [27];

/// The desktops (docs/design/classic-desktop.md C1): which one is home.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Desktop {
    /// SPB Mobile Shell's way, finger-friendly: the living sky.
    #[default]
    Modern,
    /// Windows Mobile 5's way, modernised: icons and Start, no sky.
    Classic,
}

/// How much moves (classic-desktop.md C6, the S0 page's chips).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Motion {
    /// Everything: the sky, Reveal, Cascade.
    #[default]
    Full,
    /// Menus slide and windows open; never the sky (Classic's default).
    Calm,
    /// Everything appears at once.
    None,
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
    /// bright; the owner, kit os-0013, 2026-12-08: "convert that to do
    /// that"). Kept under its first name (R235, R542's light-look-only
    /// dimming), so a card's kept level reads back unchanged.
    pub light_level: u8,
    /// The glass's shade in each look (dark, light), 0 (darkest) to 100
    /// (lightest), 50 the approved art, each mapped into its look's band
    /// where its words keep 7:1 ([`TINT_BANDS`]). Each look keeps its own
    /// (the owner, 2026-12-06, R560: "a separate Shade for each look ...
    /// do this"): switching looks brings back that look's.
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
    /// (1.75) the owner's pick (display-calibration.md, "Settings > Display
    /// gets a contrast slider next to the brightness slider", 2026-10-17).
    pub contrast: u8,
    /// Windows Mobile's own picture: no curve and no added saturation
    /// (display-calibration.md: "Original stays a choice").
    pub original: bool,
    /// The cards Today's slot pages through, in order, each on or off
    /// (R665, Settings > Today's cards).
    pub today: TodayCards,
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
    /// The program each of the Axim's program buttons opens (Settings >
    /// Buttons & input, R783).
    pub buttons: Buttons,
    /// A moving list slid by the display, its rows drawn once into a
    /// picture the display moves (R524, the owner's switch of 2026-12-16:
    /// he drags the same list both ways and picks); else, as before,
    /// composed each frame.
    pub slide_lists: bool,
    /// The Start menu's entries left out (bit `i` for
    /// [`START_MENU`]`[i]`; Settings never: [`START_HIDEABLE`]).
    pub start_hidden: u16,
    /// The on-screen keyboard's size (Settings > Buttons & input, R1128).
    pub keys: KeySize,
}

/// The on-screen keyboard's size (R1128; the owner, 2026-12-25: "some
/// people might need bigger keyboards and some need smaller"). Windows
/// Mobile had two, "large keys" or not, behind its keyboard's own options;
/// ours is three layouts, each filling the same panel, so the bigger the
/// key the fewer the rows, and no page has less room for it.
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
/// they are (the owner's rule: keys behave like Windows Mobile's).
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
}

impl Sounds {
    /// A new device's: reminders chime, alarms ring through mute.
    pub const DEFAULT: Self = Self {
        reminders: true,
        alarms_through_mute: true,
    };

    /// As kept beside the settings: a mark, then a bit each, the rest zero
    /// (room for the screen taps' and buttons' sounds, R779's sound
    /// thread).
    #[must_use]
    pub const fn record(&self) -> [u8; 4] {
        [
            0x5D,
            self.reminders as u8 | (self.alarms_through_mute as u8) << 1,
            0,
            0,
        ]
    }

    /// A [`Self::record`] read back: `None` unless it is one, whole.
    #[must_use]
    pub fn of(b: &[u8]) -> Option<Self> {
        let b = b.get(..4)?;
        if b[0] != 0x5D || b[1] > 3 || b[2] != 0 || b[3] != 0 {
            return None;
        }
        Some(Self {
            reminders: b[1] & 1 != 0,
            alarms_through_mute: b[1] & 2 != 0,
        })
    }
}

/// A card Today's slot can show (R665, the community's "where my Today
/// Screen plugins would go"). Windows Mobile stacked its Today items as
/// rows until the screen ran out; SPB Mobile Shell paged widgets. Ours:
/// Modern's one card slot pages through the cards chosen here, in the
/// order set (a tap on its dots or the D-pad's Left and Right on it), and
/// Classic shows them as rows; Windows Mobile's own plug-ins join the list
/// once the compatibility layer runs them (ADR-0016).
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
/// The owner's pick, strength 1.75 (looks strength run 4, 2026-10-17).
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

/// The dimmest the brightness goes (percent, perceptual): 1% of full
/// duty, 4 of the PWM's 432 counts, twice Windows Mobile's dimmest step
/// (1 of 216), so the slider's whole travel is visible light, never off.
pub const LIGHT_LEVEL_MIN: u8 = 10;

/// The light look's level as kept beside the settings (its own four
/// bytes: a mark, the level, two spare); `None` for anything else (a
/// record from before the setting: 100 stands).
#[must_use]
pub const fn light_level_record(level: u8) -> [u8; 4] {
    [0xD1, level, 0, 0]
}

/// The level [`light_level_record`] kept, if whole and in range.
#[must_use]
pub fn light_level_of(b: &[u8]) -> Option<u8> {
    match *b.get(..4)? {
        [0xD1, l, 0, 0] if (LIGHT_LEVEL_MIN..=100).contains(&l) => Some(l),
        _ => None,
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
    /// A new device's: Soft ribbons (the owner, 2026-12-05: "make 2 the
    /// default"), each app its own color as before.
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
        tints: [50, 50],
        lit: false,
        streaks: 50,
        contrast: CONTRAST_DEFAULT,
        original: false,
        today: TodayCards::DEFAULT,
        sounds: Sounds::DEFAULT,
        volume: 50,
        muted: false,
        power: Power::DEFAULT,
        charge: None,
        buttons: Buttons::DEFAULT,
        slide_lists: false,
        start_hidden: 0,
        keys: KeySize::Small,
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
            tints: [50, 50],
            lit: false,
            streaks: 50,
            contrast: CONTRAST_DEFAULT,
            original: false,
            today: TodayCards::DEFAULT,
            sounds: Sounds::DEFAULT,
            volume: 50,
            muted: false,
            power: Power::DEFAULT,
            charge: None,
            buttons: Buttons::DEFAULT,
            keys: KeySize::Small,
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
    /// The clock set by hand (Settings > Clock & alarms): the local
    /// minute since 1970 it is now. The image takes it as it takes the
    /// PC's time over the dock (anchored to the real-time clock and the
    /// card), so it holds across a restart; the PC's time wins again when
    /// docked.
    ClockSet(u32),
}

#[cfg(test)]
mod tests {
    use super::*;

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
                alarms_through_mute: true,
            },
            Sounds {
                reminders: true,
                alarms_through_mute: false,
            },
        ] {
            assert_eq!(Sounds::of(&v.record()), Some(v));
        }
        assert_eq!(
            Sounds::of(&[0; 4]),
            None,
            "a record from before: the default"
        );
        assert_eq!(Sounds::of(&[0x5D, 4, 0, 0]), None);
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
            assert_eq!(light_level_of(&light_level_record(l)), Some(l));
        }
        // A record from before the setting (zeros), damage, a short one.
        assert_eq!(light_level_of(&[0; 4]), None);
        assert_eq!(light_level_of(&[0xD1, LIGHT_LEVEL_MIN - 1, 0, 0]), None);
        assert_eq!(light_level_of(&[0xD1, 101, 0, 0]), None);
        assert_eq!(light_level_of(&[0xD1, 80, 1, 0]), None);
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
