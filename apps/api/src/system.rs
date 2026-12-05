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
    /// The game port `n` of [`GAMES`], in Game Mode
    /// (docs/design/game-mode.md).
    Game(u8),
    /// The ring's page `n` beside Today (0 Games ..= 6 System,
    /// docs/design/spb-pages.md SPB-7f): the pages program opened on it.
    Page(u8),
    /// Something not built yet, by its name: the shell's "Not yet" notice
    /// (the owner, 2026-12-04: placeholders are fine for what hasn't
    /// started).
    NotYet(Name),
}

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

    /// The bytes.
    #[must_use]
    pub fn get(&self) -> &[u8] {
        &self.b[..usize::from(self.n)]
    }
}

/// The app programs a [`Place::App`] names, in the Start menu's order:
/// the shell's table of card files keeps this order
/// (`rp_today::program::PROGRAMS`, checked by a test there).
pub const APPS: [&str; 7] = [
    "Calendar",
    "Contacts",
    "Tasks",
    "Notes",
    "Calculator",
    "Settings",
    // The ring's pages beside Today (spb-pages.md SPB-7f): opened on a
    // page (`crate::INTENT_PAGE`), never a Start menu row of its own.
    "Pages",
];

/// [`APPS`]' index of the ring's pages program.
pub const PAGES: u8 = 6;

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
    };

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
    /// built-in (the pack taken off the card).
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
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn names_are_kept_by_value_and_apps_found_by_name() {
        assert_eq!(Name::of(b"Inbox").get(), b"Inbox");
        assert_eq!(Name::of(&[b'x'; 40]).get().len(), 24);
        assert_eq!(app(b"Settings"), Some(5));
        assert_eq!(app(b"Calendar"), Some(0));
        assert_eq!(app(b"Inbox"), None);
    }
}
