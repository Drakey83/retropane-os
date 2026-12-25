//! The desktop the shell holds (docs/design/classic-desktop.md C1, F-D;
//! os-build.md O3-1, O3-2), the system's settings, and a program's
//! requests to go somewhere else or change a setting.
//!
//! Modern is the shell's own home (the Today screen); any other desktop
//! is a program ([`rp_app::desktop::Home`]) the caller loads into the
//! desktop's slot and hands over ([`Shell::set_desktop`]). The shell asks
//! it for the home, the Start menu and the bars' glass, never which one it
//! is; the bars' words, the status, the shade, the app programs and Game
//! Mode stay the shell's, so they hold under any desktop.
//!
//! Iterate, don't imitate (rule 0): see `rp_app::desktop` (WM5's one shell
//! with colour themes, XP's skins over one Explorer, Android's launcher
//! swapped and restarted; ours swaps the desktop live and keeps the
//! system's promises in the shell). The settings are one checked value
//! ([`rp_app::system::System::with`]) where Windows Mobile kept them as
//! registry keys any program could write.

use rp_app::Program as _;
use rp_app::desktop::Home as _;
use rp_app::desktop::{Bars, WeatherNow};
use rp_app::system::{Change, Desktop, Light, Name, Place, System};
use rp_draw::{Frame, Rect};

use crate::{Action, H, Input, Key, SOFTKEYS, Screen, Shell, TITLE, Target};

/// The picture store's owner of the desktop program's pictures (kept
/// while apps open and close over it; the app's own are
/// `PROGRAM_PICS`).
pub(crate) const DESKTOP_PICS: u8 = 2;

/// The system's look for Weather settings' appearance (the same three).
const fn light_of(a: rp_weather::settings::Appearance) -> Light {
    match a {
        rp_weather::settings::Appearance::Auto => Light::Auto,
        rp_weather::settings::Appearance::Light => Light::Light,
        rp_weather::settings::Appearance::Dark => Light::Dark,
    }
}

/// The home's area for pen input: between the bars.
const AREA: Rect = Rect::new(0, TITLE.h, crate::W, H - TITLE.h - SOFTKEYS.h);

impl Shell {
    /// The system's settings, stamped with the look shown now
    /// ([`System::lit`]: which look's shade a program shows and changes).
    #[must_use]
    pub fn system(&self) -> System {
        System {
            lit: self.light(),
            // The sound's level and mute: the image's, as the title bar
            // shows them (R781's Sounds page reads them here).
            volume: self.volume_level_now(),
            muted: self.volume_muted(),
            // The battery's charge and the dock (R783's Brightness &
            // power page shows them).
            charge: self.battery.map(|b| (b.level, b.docked)),
            // The look as set (the shade and Weather settings set it too):
            // one answer wherever it is read or kept.
            light: light_of(self.wset.appearance),
            ..self.system
        }
    }

    /// The look set from anywhere (the shade's switch, Weather settings'
    /// Appearance): the one setting, kept with the system's settings and
    /// told to the open program, so Settings' Look and the screen never
    /// disagree and a restart keeps it (the system's file is read after
    /// Weather settings' at start).
    pub(crate) fn set_look(&mut self, a: rp_weather::settings::Appearance) {
        self.wset.appearance = a;
        self.system.light = light_of(a);
        self.system_owed = true;
        self.tell_program_system();
        self.dirty(Rect::new(0, 0, crate::W, H));
    }

    /// Whether the system's settings changed outside a program's ask (the
    /// look set from the shade or Weather settings) and are to be kept.
    pub fn system_owed(&mut self) -> bool {
        core::mem::take(&mut self.system_owed)
    }

    /// The glass streaks as the look and the user's strength light them
    /// (R560).
    #[must_use]
    pub fn streaks(&self) -> rp_draw::frost::Streaks {
        rp_draw::frost::Streaks::of(self.light()).at_strength(self.system.streaks)
    }

    /// The system's settings as kept (at start: the card's copy, its
    /// `wallpapers` the card's pack count): the look follows at once; the
    /// desktop's program is the caller's to load ([`Self::set_desktop`]).
    pub fn set_system(&mut self, s: System) {
        // The wallpaper's hue is the shell's own finding
        // ([`Self::set_wall_hue`]), never a setting's to change.
        self.system = System {
            wall_hue: self.system.wall_hue,
            ..s
        };
        // The glass as set (each pair has its own art records: nothing
        // for the renderer to drop).
        self.glass = crate::glass::Glass::at(self.glass_sets, s.tints, s.glass);
        self.wset.appearance = match s.light {
            Light::Auto => rp_weather::settings::Appearance::Auto,
            Light::Light => rp_weather::settings::Appearance::Light,
            Light::Dark => rp_weather::settings::Appearance::Dark,
        };
        self.dirty(Rect::new(0, 0, crate::W, H));
    }

    /// The wallpaper under everything was changed (O3b): the whole screen
    /// drawn again over it.
    pub fn wallpaper_changed(&mut self) {
        self.dirty(Rect::new(0, 0, crate::W, H));
    }

    /// Every glass setting's art ([`crate::glass::make`], once at
    /// start-up): the settings' pair drawn from now on.
    pub fn give_glass(&mut self, sets: Option<&'static crate::glass::Grid>) {
        self.glass_sets = sets;
        self.glass = crate::glass::Glass::at(sets, self.system.tints, self.system.glass);
        self.dirty(Rect::new(0, 0, crate::W, H));
    }

    /// The desktop's program, loaded by the caller for
    /// [`Desktop::Classic`] (or `None`: Modern, the shell's own home). The
    /// old desktop's pictures are given back.
    pub fn set_desktop(&mut self, home: Option<&'static mut dyn rp_app::desktop::Home>) {
        if let Some(pics) = self.app_pics {
            pics.free_owned(DESKTOP_PICS);
        }
        *self.desk.borrow_mut() = home.map(|h| rp_app::guard::GuardedDesk::new(h, self.guard));
        let s = self.system;
        if let Some(d) = self.desk.borrow_mut().as_mut() {
            d.system(&s);
        }
        self.desk_start = false;
        self.desk_wx.set(None);
        if self.menu_open {
            self.set_menu(false);
        }
        self.set_focus(None);
        self.dirty(Rect::new(0, 0, crate::W, H));
    }

    /// The desktop's program couldn't be had (not on the card, damaged):
    /// Modern stays home, the setting with it, and the user is told.
    pub fn desktop_failed(&mut self, why: &'static str) {
        self.system.desktop = Desktop::Modern;
        self.set_desktop(None);
        self.show_notice(why);
    }

    /// The desktop that is home now (Settings' page, the log).
    #[must_use]
    pub fn desktop_name(&self) -> &'static str {
        self.desk.borrow().as_ref().map_or("Modern", |d| d.name())
    }

    /// A desktop program is home.
    #[must_use]
    pub fn has_desk(&self) -> bool {
        self.desk.borrow().is_some()
    }

    /// The home up is the desktop program's.
    pub(crate) fn desk_home(&self) -> bool {
        self.screen == Screen::Today && self.has_desk()
    }

    /// Whether the living sky may move: never under a desktop that has
    /// none (Classic), nor with motion Calm or None (C6).
    pub(crate) fn sky_allowed(&self) -> bool {
        self.system.motion == rp_app::system::Motion::Full
            && self.desk.borrow().as_ref().is_none_or(|d| d.sky())
    }

    /// Whether windows open with motion (C6: None draws them at once).
    pub(crate) fn motion_allowed(&self) -> bool {
        self.system.motion != rp_app::system::Motion::None
    }

    /// `f` with the context a program is given, its pictures the
    /// desktop's.
    fn desk_cx<R>(&self, f: impl FnOnce(&rp_app::Ctx) -> R) -> R {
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
            pim: Some(&self.lent.store),
            ms: self.now,
            levels: self.levels,
        };
        if let Some(pics) = self.app_pics {
            pics.set_owner(DESKTOP_PICS);
        }
        let r = f(&cx);
        if let Some(pics) = self.app_pics {
            pics.set_owner(0);
        }
        r
    }

    /// The weather now, as a desktop's widget shows it.
    fn weather_now(&self) -> WeatherNow {
        if self.kept_for.is_none() && !self.sky_forced {
            return WeatherNow::NONE;
        }
        let (wx, rg) = (&self.wx, &self.region);
        let d = &wx.days[0];
        // The sky drawn by Modern's hero (`sky_now`: the forecast's, or a
        // sky test's), its picture at the forecast cards' 66 px (the
        // owner's run, 2026-12-05: "the widget for the classic mode doesnt
        // show the correct weather icon": none was lent, so the widget
        // drew the Weather app's own icon whatever the sky).
        let icon = rp_weather::Icon::of(self.sky_now());
        WeatherNow {
            place: Name::of(wx.place.as_str().as_bytes()),
            temp: rg.degrees(wx.now.temp) as i16,
            sky: Name::of(icon.words().as_bytes()),
            high: rg.degrees(d.high) as i16,
            low: rg.degrees(d.low) as i16,
            icon: self.icons.card[usize::from(icon.id() - 1)],
            big: self.icons.mid[usize::from(icon.id() - 1)],
            known: true,
        }
    }

    /// The desktop's home, between the bars (drawn after the look's pass:
    /// its colours are its own, as a program's).
    pub(crate) fn desk_scene(&self, f: &mut Frame) {
        if !self.desk_home() {
            return;
        }
        let w = self.weather_now();
        let tell = self.desk_wx.get() != Some(w);
        self.desk_wx.set(Some(w));
        self.desk_cx(|cx| {
            let mut d = self.desk.borrow_mut();
            let Some(d) = d.as_mut() else { return };
            if tell {
                d.weather(&w);
            }
            f.clip(Some(AREA));
            d.draw(f, cx);
            f.clip(None);
        });
    }

    /// The desktop's Start menu over whatever is up, and the keyboard
    /// while its find line is typed.
    pub(crate) fn desk_start_scene(&self, f: &mut Frame) {
        if !self.desk_start {
            return;
        }
        self.desk_cx(|cx| {
            if let Some(d) = self.desk.borrow_mut().as_mut() {
                d.start_draw(f, cx);
            }
        });
        if self.prog_field.is_some() {
            let pressed = match self.pressed {
                Some(crate::Target::Cap(i)) => Some(i),
                _ => None,
            };
            let focus = match self.focus {
                Some(crate::Target::Cap(i)) => Some(i),
                _ => None,
            };
            self.kb.draw_named(
                f,
                (self.fonts.ui, self.fonts.label),
                pressed,
                focus,
                crate::FOCUS,
                b"DONE",
            );
        }
    }

    /// What the keyboard types into: a desktop's Start menu while it is
    /// open (its find line), else the open program.
    pub(crate) fn kb_field(&self) -> Option<rp_app::Field> {
        if self.desk_start {
            return self.desk.borrow().as_ref().and_then(|d| d.keyboard());
        }
        self.program.borrow().as_ref().and_then(|p| p.keyboard())
    }

    /// A typed character (or delete, or done) to whichever types.
    pub(crate) fn kb_event(&mut self, e: rp_app::Event) -> Action {
        if self.desk_start {
            self.desk_event(e, true)
        } else {
            self.program_event(e)
        }
    }

    /// The desktop's glass under the bars' words; `false`: the shell's
    /// own (Modern, or a desktop that keeps it).
    pub(crate) fn desk_bars(&self, f: &mut Frame) -> bool {
        let b = Bars {
            title: TITLE,
            softkeys: SOFTKEYS,
            start_open: self.desk_start,
        };
        self.desk_cx(|cx| {
            self.desk
                .borrow_mut()
                .as_mut()
                .is_some_and(|d| d.bars(f, b, cx))
        })
    }

    /// The home's softkeys under a desktop program.
    pub(crate) fn desk_softkeys(&self) -> Option<(&'static str, &'static str)> {
        if self.screen != Screen::Today {
            return None;
        }
        self.desk.borrow().as_ref().map(|d| d.softkeys())
    }

    /// The Start menu opened or closed under a desktop program.
    pub(crate) fn set_desk_start(&mut self, open: bool) {
        if open == self.desk_start {
            return;
        }
        self.desk_start = open;
        if open && let Some(d) = self.desk.borrow_mut().as_mut() {
            d.start_opened();
        }
        // Its slide in (C6), one step a frame, when motion is on.
        if open && self.motion_allowed() {
            self.prog_anim = Some(self.now.wrapping_add(16));
        }
        // The keyboard follows what types now.
        self.kb_touch = None;
        self.program_keyboard();
        self.dirty(Rect::new(0, 0, crate::W, H));
    }

    /// One event to the desktop: its home's, or its Start menu's. Its
    /// answer is the caller's to do (as [`Shell::program_event`]'s).
    #[must_use]
    fn desk_event(&mut self, e: rp_app::Event, start: bool) -> Action {
        let reply = self.desk_cx(|cx| {
            let mut d = self.desk.borrow_mut();
            match d.as_mut() {
                Some(d) if start => d.start_event(e, cx),
                Some(d) => d.event(e, cx),
                None => rp_app::Reply::Nothing,
            }
        });
        self.desk_reply(reply, start)
    }

    /// The clock's step to the desktop (its motion, a press held).
    pub(crate) fn desk_tick(&mut self) -> Action {
        let start = self.desk_start;
        self.desk_event(rp_app::Event::Tick, start)
    }

    /// The card's answer to the desktop's question.
    pub(crate) fn desk_card_answer(&mut self, ok: bool, body: &[u8]) {
        let reply = self.desk_cx(|cx| {
            self.desk
                .borrow_mut()
                .as_mut()
                .map_or(rp_app::Reply::Nothing, |d| d.card_answer(ok, body, cx))
        });
        let start = self.desk_start;
        self.desk_reply(reply, start);
    }

    /// The desktop's arrangement to keep, if it changed: its bytes into
    /// `out` (`rp_app::desktop::KEEP`), their length.
    pub fn desk_kept(&mut self, out: &mut [u8]) -> Option<usize> {
        if !core::mem::take(&mut self.desk_dirty) {
            return None;
        }
        self.desk.borrow().as_ref().map(|d| d.keep(out))
    }

    /// The desktop's arrangement as kept on the card, given at start.
    pub fn restore_desk(&mut self, kept: &[u8]) {
        if let Some(d) = self.desk.borrow_mut().as_mut() {
            d.restore(kept);
        }
        self.dirty(Rect::new(0, 0, crate::W, H));
    }

    fn desk_reply(&mut self, r: rp_app::Reply, start: bool) -> Action {
        if self
            .desk
            .borrow_mut()
            .as_mut()
            .is_some_and(|d| d.kept_changed())
        {
            self.desk_dirty = true;
        }
        match r {
            rp_app::Reply::Nothing => Action::Nothing,
            rp_app::Reply::Redraw | rp_app::Reply::Animate | rp_app::Reply::Wait => {
                if r != rp_app::Reply::Redraw {
                    let quick = self.desk.borrow().as_ref().is_some_and(|d| d.quick());
                    self.prog_anim = Some(self.now.wrapping_add(if quick { 16 } else { 30 }));
                }
                // R883: waiting, nothing drawn: only the next tick
                if r == rp_app::Reply::Wait {
                    return Action::Nothing;
                }
                self.restate();
                Action::Redraw
            }
            rp_app::Reply::Close => {
                if start {
                    self.set_desk_start(false);
                }
                Action::Redraw
            }
            rp_app::Reply::Open(p) => {
                self.set_desk_start(false);
                self.open_place(p)
            }
            rp_app::Reply::Stop(n) => self.stop_app(n),
        }
    }

    /// Input to a desktop program: its Start menu while open, its home
    /// while it is up; `None` leaves it to the shell (the bars, Home, the
    /// shade, the buttons).
    pub(crate) fn desk_input(&mut self, e: Input) -> Option<Action> {
        if !self.has_desk() || self.menu_open {
            return None;
        }
        if self.desk_start {
            // The keyboard, while the find line is typed.
            self.program_keyboard();
            if let Some(a) = self.keyboard_touch(e) {
                return Some(a);
            }
            // Start again, or Home: closed.
            return Some(match e {
                Input::PenDown { x, y } if crate::START.contains_point(x, y) => {
                    self.set_desk_start(false);
                    Action::Redraw
                }
                Input::Key(Key::Home) => {
                    self.set_desk_start(false);
                    if self.screen == Screen::Program {
                        self.go_today();
                    }
                    Action::Redraw
                }
                Input::Key(Key::Calendar | Key::Contacts | Key::Record) => {
                    self.set_desk_start(false);
                    return None;
                }
                Input::PenDown { x, y } => self.desk_event(rp_app::Event::PenDown { x, y }, true),
                Input::PenMove { x, y } => self.desk_event(rp_app::Event::PenMove { x, y }, true),
                Input::PenUp { x, y } => self.desk_event(rp_app::Event::PenUp { x, y }, true),
                Input::Key(k) => match app_key(k) {
                    Some(k) => self.desk_event(rp_app::Event::Key(k), true),
                    None => Action::Nothing,
                },
                _ => Action::Nothing,
            });
        }
        if !self.desk_home() || self.shade_open() || self.volume_open() {
            return None;
        }
        match e {
            Input::PenDown { x, y } if AREA.contains_point(x, y) => {
                self.desk_pen = true;
                Some(self.desk_event(rp_app::Event::PenDown { x, y }, false))
            }
            // (a stroke it began is its own until it lifts, over a bar too:
            // a page half turned, a list half dragged, was left there)
            Input::PenMove { x, y } if self.desk_pen || AREA.contains_point(x, y) => {
                Some(self.desk_event(rp_app::Event::PenMove { x, y }, false))
            }
            Input::PenUp { x, y } if self.desk_pen || AREA.contains_point(x, y) => {
                self.desk_pen = false;
                Some(self.desk_event(rp_app::Event::PenUp { x, y }, false))
            }
            // The D-pad: the bars' targets (Start, the softkeys) are the
            // shell's while one has the focus; else the home's.
            Input::Key(k) if matches!(self.focus, Some(Target::Start)) => match k {
                Key::Down => {
                    self.set_focus(None);
                    Some(self.desk_event(rp_app::Event::Key(rp_app::Key::Down), false))
                }
                Key::Enter => Some(self.activate(Target::Start)),
                _ => Some(Action::Nothing),
            },
            Input::Key(Key::Up) => {
                let a = self.desk_event(rp_app::Event::Key(rp_app::Key::Up), false);
                if a == Action::Nothing {
                    self.set_focus(Some(Target::Start));
                    return Some(Action::Redraw);
                }
                Some(a)
            }
            Input::Key(k) => app_key(k).map(|k| self.desk_event(rp_app::Event::Key(k), false)),
            _ => None,
        }
    }

    /// A softkey on the home, under a desktop program.
    pub(crate) fn desk_softkey(&mut self, right: bool) -> Option<Action> {
        if !self.desk_home() {
            return None;
        }
        let k = if right {
            rp_app::Key::SoftRight
        } else {
            rp_app::Key::SoftLeft
        };
        Some(self.desk_event(rp_app::Event::Key(k), false))
    }

    /// Start pressed under a desktop program: its own menu.
    pub(crate) fn desk_start_pressed(&mut self) -> bool {
        if !self.has_desk() {
            return false;
        }
        self.set_desk_start(!self.desk_start);
        true
    }

    /// Goes to `p` (a program's [`rp_app::Reply::Open`], a desktop's icon,
    /// its Start menu's row), checked: an app the caller has no programs
    /// for, or a game it can't start, says so rather than doing nothing.
    pub fn open_place(&mut self, p: Place) -> Action {
        match p {
            Place::Home => {
                self.go_today();
                Action::Redraw
            }
            Place::Weather => {
                if self.screen == Screen::Program {
                    self.go_today();
                }
                self.open_weather();
                Action::Redraw
            }
            Place::App(n) if usize::from(n) < rp_app::system::APPS.len() && self.programs => {
                Action::OpenProgram(n)
            }
            Place::App(n) => {
                let name = rp_app::system::APPS
                    .get(usize::from(n))
                    .map_or(&b"that"[..], |a| a.as_bytes());
                self.tell_not_yet(name);
                Action::Redraw
            }
            // The ring's pages program on page n (spb-pages.md SPB-7f).
            Place::Page(n) if n < 7 && self.programs => {
                self.intent = rp_app::INTENT_PAGE + n;
                Action::OpenProgram(rp_app::system::PAGES)
            }
            // Back to a page (the Music app's Back, R763): the pages
            // program opened as an app closes.
            Place::PageBack(n) if n < 7 && self.programs => {
                self.intent = rp_app::INTENT_PAGE + n;
                self.returning = true;
                Action::OpenProgram(rp_app::system::PAGES)
            }
            Place::Page(_) | Place::PageBack(_) => {
                self.tell_not_yet(b"Pages");
                Action::Redraw
            }
            // The carousel on a card (R701), as the orb lifts it.
            Place::Ring(card) if card <= 7 && self.programs => {
                self.lift_ring(usize::from(card), None)
            }
            Place::Ring(_) => {
                self.go_today();
                Action::Redraw
            }
            Place::Wallpaper if self.programs => {
                self.intent = rp_app::INTENT_WALLPAPER;
                Action::OpenProgram(5)
            }
            Place::Sounds if self.programs => {
                self.intent = rp_app::INTENT_SOUNDS;
                Action::OpenProgram(5)
            }
            Place::MusicLibrary if self.programs => {
                self.intent = rp_app::INTENT_LIBRARY;
                Action::OpenProgram(rp_app::system::MUSIC)
            }
            Place::MusicRadio if self.programs => {
                self.intent = rp_app::INTENT_RADIO;
                Action::OpenProgram(rp_app::system::MUSIC)
            }
            Place::Film(n) if self.programs => {
                self.film_pick = Some(n);
                Action::OpenProgram(rp_app::system::VIDEOS)
            }
            Place::Film(_) => {
                self.tell_not_yet(b"Videos");
                Action::Redraw
            }
            Place::MusicLibrary | Place::MusicRadio => {
                self.tell_not_yet(b"Music");
                Action::Redraw
            }
            Place::Wallpaper | Place::Sounds => {
                self.tell_not_yet(b"Settings");
                Action::Redraw
            }
            Place::AppSettings(n)
                if usize::from(n) < rp_app::system::APPS.len() && self.programs =>
            {
                self.intent = rp_app::INTENT_SETTINGS;
                Action::OpenProgram(n)
            }
            Place::AppSettings(n) => {
                let name = rp_app::system::APPS
                    .get(usize::from(n))
                    .map_or(&b"that"[..], |a| a.as_bytes());
                self.tell_not_yet(name);
                Action::Redraw
            }
            // Over the Weather app, so Back goes to it (as its own menu's
            // Settings does).
            // Screen & region's tools (Start's three until R586), each on
            // the Today screen it works over.
            Place::Tool(n) => {
                if self.screen == Screen::Program {
                    self.go_today();
                }
                match n {
                    rp_app::system::TOOL_ALIGN => self.start_align(),
                    rp_app::system::TOOL_COMPARE => {
                        // The owner's side-by-side check of a 16-bit
                        // wallpaper (2026-10-17): the wallpaper with
                        // nothing over it, a tap switching dithered and
                        // plain 16 bits (quality audit C48), Home back.
                        self.set_focus(None);
                        self.pressed = None;
                        self.bare = true;
                        self.show_depth();
                        self.dirty(Rect::new(0, 0, crate::W, H));
                    }
                    rp_app::system::TOOL_SKY => self.next_sky_test(),
                    _ => self.show_notice("No such tool"),
                }
                Action::Redraw
            }
            Place::WeatherSettings => {
                if self.screen == Screen::Program {
                    self.go_today();
                }
                self.open_weather();
                self.open(Screen::WeatherSettings);
                Action::Redraw
            }
            Place::Game(n) if usize::from(n) < rp_app::system::GAMES.len() => Action::Game(n),
            Place::Game(_) => {
                self.show_notice("No such game");
                Action::Redraw
            }
            Place::Bluetooth if self.programs => {
                self.intent = rp_app::INTENT_BLUETOOTH;
                Action::OpenProgram(rp_app::system::WIRELESS)
            }
            Place::Bluetooth => {
                self.tell_not_yet(b"Wireless");
                Action::Redraw
            }
            Place::NotYet(name) => {
                self.tell_not_yet(name.get());
                Action::Redraw
            }
            Place::Lock(n) => self.lock_place(n),
        }
    }

    /// "Not yet: <name>" in the notice.
    fn tell_not_yet(&mut self, name: &[u8]) {
        self.not_yet_name = Name::of(name);
        self.show_notice("Not yet");
        self.notice_not_yet = true;
    }

    /// The notice's words now (a named "Not yet" written out).
    pub(crate) fn notice_words(&self, n: &'static str, out: &mut [u8; 40]) -> usize {
        // the radios' step (R724)
        if let Some(w) = self.radio_words() {
            let k = w.len().min(40);
            out[..k].copy_from_slice(&w[..k]);
            return k;
        }
        if !self.notice_not_yet || n != "Not yet" {
            let k = n.len().min(40);
            out[..k].copy_from_slice(&n.as_bytes()[..k]);
            return k;
        }
        let mut k = 0;
        for &b in b"Not yet: ".iter().chain(self.not_yet_name.get()) {
            if k < out.len() {
                out[k] = b;
                k += 1;
            }
        }
        k
    }

    /// A change a program asked for: checked against what is allowed
    /// ([`System::with`]), taken by the shell where it is the shell's
    /// (the look, motion, the desktop's choice), handed to the caller for
    /// what needs the card or the screen ([`Action::Changed`]), and the
    /// program told the settings now.
    pub fn change_system(&mut self, c: Change) -> Action {
        // A shade is the look shown's.
        let Some(s) = self.system().with(c) else {
            self.show_notice("Can't change that");
            return Action::Redraw;
        };
        let was = self.system;
        self.set_system(s);
        // The sound is the image's: asked as the title bar's sheet asks it
        // (R781: Settings' Sounds page).
        match c {
            Change::Volume(v) => self.volume_level(v),
            Change::Mute(m) if m != self.volume_muted() => self.volume_mute(),
            _ => {}
        }
        if let Change::Desktop(Desktop::Modern) = c
            && was.desktop != Desktop::Modern
        {
            self.set_desktop(None);
        }
        self.tell_program_system();
        if let Some(d) = self.desk.borrow_mut().as_mut() {
            d.system(&s);
        }
        Action::Changed(c)
    }

    /// The open program told the system's settings (after a change).
    pub(crate) fn tell_program_system(&mut self) {
        let s = self.system();
        let reply = self
            .program
            .borrow_mut()
            .as_mut()
            .map_or(rp_app::Reply::Nothing, |p| p.system(&s));
        // Motion the change started (Settings' App background tiles, made
        // one a frame in the new lightness): its next step a frame later,
        // as for an event's or an answer's (R1015: the reply was taken as
        // a redraw alone, so one tile was made and nine waited for good).
        if matches!(reply, rp_app::Reply::Animate | rp_app::Reply::Wait) {
            self.prog_anim = Some(self.now.wrapping_add(self.program_step()));
        }
        if !matches!(reply, rp_app::Reply::Nothing | rp_app::Reply::Wait) {
            self.restate();
        }
    }

    /// The open program's change request, if it made one.
    pub(crate) fn program_change(&mut self) -> Option<Action> {
        let c = self
            .program
            .borrow_mut()
            .as_mut()
            .and_then(|p| p.change())?;
        Some(self.change_system(c))
    }
}

/// A shell key as a program's (Home and the program buttons stay the
/// shell's).
fn app_key(k: Key) -> Option<rp_app::Key> {
    Some(match k {
        Key::Up => rp_app::Key::Up,
        Key::Down => rp_app::Key::Down,
        Key::Left => rp_app::Key::Left,
        Key::Right => rp_app::Key::Right,
        Key::Enter => rp_app::Key::Enter,
        Key::Home | Key::Calendar | Key::Contacts | Key::Record | Key::Wireless => return None,
    })
}

#[cfg(test)]
#[path = "desktop_tests.rs"]
mod tests;
