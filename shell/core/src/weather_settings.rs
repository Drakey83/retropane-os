//! The Weather app's screens below its main one (docs/design/weather-settings-build.md,
//! approval 2026-10-31 on `mockups/settings-sheet.jpg`):
//!
//! - **T1 Settings:** one grouped list (Places, Weather from, Look); a tap
//!   changes or opens; changes apply at once (no Save), Back and ok return.
//! - **Places:** every place kept; a tap shows it; Remove mode takes one out.
//! - **T2 Add a place:** a field on K1 compact; the search runs as typing
//!   pauses (Open-Meteo's geocoder through the dock), up to four matches,
//!   and Near your dock PC.
//! - **T3 Weather from:** the forecast provider, and the weather stations.
//! - **The station key** on K1 compact (kept in RAM, R130).
//!
//! Iterate, don't imitate (rule 0): WM5's settings were dialogs of
//! drop-downs behind OK, and its weather programs a fixed city list; ours
//! is the modern grouped list with live changes and a worldwide search by
//! name or postal code, inside WM's frame (title bar, Back, softkeys).

use rp_draw::{Cmd, Frame, Rect};
use rp_weather::Line;
use rp_weather::settings::{
    Appearance, KEY_MAX, PLACES_MAX, Provider, STATION_KINDS, Secret, Station,
};

use super::keyboard::{self, Cap, centre_in};
use super::{
    DIM, FOCUS, GLASS_EDGE, GLASS_LEFT, GLASS_RIGHT, H, ON_TEXT, Screen, Shell, TEXT, Target, W,
};

/// The header's back control (every Weather screen).
pub(crate) const BACK: Rect = Rect::new(0, 36, 64, 58);
/// The content's top (under the header).
const TOP: u16 = 98;
/// A row: 36 px, so twelve rows and three section labels fit above the
/// bar (38 until the living sky's row, 2026-11-01).
const ROW_H: u16 = 36;
/// Thirteen (T1 with exactly two places kept) still fit.
const ROW_FULL_H: u16 = 33;
const LABEL_H: u16 = 18;
/// A provider's card on T3.
const CARD_H: u16 = 52;
/// The text field (T2 and the key).
const FIELD: Rect = Rect::new(16, 100, 448, 40);
/// T2's Near your dock PC card.
const HERE: Rect = Rect::new(16, 146, 448, 48);
/// The key screen's help panel (its count changes as a key is typed).
const KEY_HELP_Y: u16 = FIELD.y + FIELD.h + 8;
/// The most matches shown above the keyboard.
pub(crate) const MATCHES_SHOWN: u8 = 4;
/// How long typing must pause before the search goes (ms).
pub(crate) const SEARCH_PAUSE_MS: u32 = 600;

/// The set-time picker's Done key (after the hours, quarters and halves).
pub(crate) const PICK_DONE: u8 = 18;

/// Auto's set-time picker open (R447, the pick of look sheet item 11, A):
/// which time, and its draft until Done.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct TimePick {
    /// The dark look's time (else the light's).
    pub(crate) dark: bool,
    /// The draft, minutes of the day on a quarter hour.
    pub(crate) at: u16,
}

/// What a row of the screen up is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Item {
    /// T1: a place (shown now: ticked).
    Place(u8),
    /// T1: all the places (more than T1 shows).
    AllPlaces,
    /// T1 and the places list: add one.
    AddPlace,
    /// T1: the forecast's provider.
    Forecast,
    /// T1: the station.
    Station,
    /// T1: how often it refreshes.
    Updates,
    /// T1: light or dark.
    Appearance,
    /// T1: the living sky on or off.
    LivingSky,
    /// T1: whether it stops when left alone (R659).
    SkyRest,
    /// T1: the region and its units.
    Units,
    /// T1: the 12- or 24-hour clock (R383).
    Clock,
    /// T1: the icon pack.
    Icons,
    /// T3: a provider.
    Provider(u8),
    /// T3: a station kind.
    StationKind(u8),
    /// T2: Near your dock PC.
    Here,
    /// T2: a match.
    Match(u8),
}

/// Up to 16 rows.
pub(crate) type Items = ([Item; 16], u8);

impl Shell {
    /// Weather settings' Appearance row, when that screen is up: where the
    /// unattended look check's recording taps (R185, `cargo xtask
    /// look-replay`), found as the screen lays it out (its row moves with
    /// the places kept).
    #[must_use]
    pub fn appearance_row(&self) -> Option<Target> {
        let (items, n) = self.items();
        items[..usize::from(n)]
            .iter()
            .position(|i| *i == Item::Appearance)
            .map(|k| Target::Row(k as u8))
    }

    /// The rows of the screen up, in order.
    pub(crate) fn items(&self) -> Items {
        let mut out = ([Item::Icons; 16], 0u8);
        let mut add = |i: Item| {
            out.0[usize::from(out.1)] = i;
            out.1 += 1;
        };
        let n = self.wset.n_places;
        match self.screen {
            Screen::WeatherSettings => {
                // Up to two places, then Add (while there's room) and
                // Manage (remove one, choose home): reachable whatever the
                // count (2026-10-31: no way to remove Seattle).
                if n <= 2 {
                    (0..n).for_each(|i| add(Item::Place(i)));
                    add(Item::AddPlace);
                } else {
                    add(Item::Place(self.wset.current));
                    let (c, h) = (self.wset.current, self.wset.home);
                    add(Item::Place(if h != c { h } else { u8::from(c == 0) }));
                }
                add(Item::AllPlaces);
                for i in [
                    Item::Forecast,
                    Item::Station,
                    Item::Updates,
                    Item::Appearance,
                    Item::LivingSky,
                    Item::SkyRest,
                    Item::Units,
                    Item::Clock,
                    Item::Icons,
                ] {
                    add(i);
                }
            }
            Screen::WeatherPlaces => {
                (0..n).for_each(|i| add(Item::Place(i)));
                if usize::from(n) < PLACES_MAX && !self.removing {
                    add(Item::AddPlace);
                }
            }
            Screen::AddPlace => {
                add(Item::Here);
                (0..self.n_found.min(MATCHES_SHOWN)).for_each(|i| add(Item::Match(i)));
            }
            Screen::WeatherFrom => {
                (0..Provider::ALL.len() as u8).for_each(|i| add(Item::Provider(i)));
                (0..STATION_KINDS.len() as u8).for_each(|i| add(Item::StationKind(i)));
            }
            _ => {}
        }
        out
    }

    /// Row `k` of the screen up: what it is and where.
    pub(crate) fn item(&self, k: u8) -> Option<(Item, Rect)> {
        let (items, n) = self.items();
        if k >= n {
            return None;
        }
        let row_h = if n > 12 { ROW_FULL_H } else { ROW_H };
        let mut y = TOP;
        let mut prev = None;
        for (j, it) in items[..usize::from(n)].iter().enumerate() {
            let sec = self.section(*it);
            if sec.is_some() && sec != prev {
                y += LABEL_H + 5;
            }
            prev = sec;
            let (r, gap) = match it {
                Item::Here => (HERE, 4),
                Item::Provider(_) => (Rect::new(16, y, 448, CARD_H), 4),
                _ => (Rect::new(16, y, 448, row_h), 0),
            };
            if j == usize::from(k) {
                return Some((*it, r));
            }
            y = r.y + r.h + gap;
        }
        None
    }

    /// A switch's segment as the apps' Aero keys (2026-11-14: one cohesive
    /// system, Aero not Metro): the chosen one the blue glow, the others
    /// the graphite key (dark) or the frosted glass a shade down (light:
    /// the graphite key read as a hole in the white). The volume's and the
    /// shade's, a look the user picked (glass): Weather's own page has
    /// [`Self::own_segment`].
    pub(crate) fn segment(&self, f: &mut Frame, r: Rect, lit: bool) {
        if !lit && self.light() {
            super::panel::draw_pressed(f, r, self.glass, true);
        } else {
            self.own_segment(f, r, lit);
        }
    }

    /// Weather's own switches (R1181): the unlit ones the look's own key,
    /// where its words read in its window.
    fn own_segment(&self, f: &mut Frame, r: Rect, lit: bool) {
        f.push(Cmd::Panel {
            r,
            art: if lit {
                super::panel::on(self.glass, self.light())
            } else {
                super::panel::key(self.glass, self.light())
            },
            cut: 0,
            left: 0,
        });
    }

    /// The section label a row sits under (drawn above its first row).
    fn section(&self, it: Item) -> Option<&'static [u8]> {
        Some(match (self.screen, it) {
            (Screen::WeatherSettings, Item::Place(_) | Item::AllPlaces | Item::AddPlace) => {
                b"PLACES"
            }
            (Screen::WeatherSettings, Item::Forecast | Item::Station | Item::Updates) => {
                b"WEATHER FROM"
            }
            (
                Screen::WeatherSettings,
                Item::Appearance
                | Item::LivingSky
                | Item::SkyRest
                | Item::Units
                | Item::Clock
                | Item::Icons,
            ) => b"LOOK",
            (Screen::WeatherFrom, Item::Provider(_)) => b"FORECAST",
            (Screen::WeatherFrom, Item::StationKind(_)) => b"YOUR WEATHER STATION",
            (Screen::AddPlace, Item::Match(_)) => b"MATCHES",
            _ => return None,
        })
    }

    /// Where a target of these screens is.
    pub(crate) fn settings_rect(&self, t: Target) -> Rect {
        match t {
            Target::Row(i) => self.item(i).map_or(Rect::new(0, 0, 0, 0), |(_, r)| r),
            Target::Cap(i) => self.kb.cap(i).map_or(Rect::new(0, 0, 0, 0), |(_, r)| r),
            _ => BACK,
        }
    }

    /// The rows the screen up has.
    pub(crate) fn rows(&self) -> u8 {
        self.items().1
    }

    /// Whether one of the shell's own fields is typed in (not under a
    /// desktop's Start menu, whose find line has the keys then).
    pub(crate) fn field_screen(&self) -> bool {
        matches!(self.screen, Screen::AddPlace | Screen::KeyEntry) && !self.desk_start
    }

    /// Whether the screen up has the keyboard, not put away.
    pub(crate) fn has_keyboard(&self) -> bool {
        self.field_screen() && !self.kb_away
    }

    /// Opens a screen below the Weather app.
    pub(crate) fn open(&mut self, s: Screen) {
        if self.screen == Screen::KeyEntry && s != Screen::KeyEntry {
            self.forget_typed();
        }
        self.screen = s;
        self.place_menu = false;
        self.weather_menu = false;
        self.look_sheet = false;
        self.time_pick = None;
        self.chart = None;
        self.pressed = None;
        self.anim = None;
        self.removing = false;
        self.gesture = super::Gesture::None;
        self.kb_away = false;
        self.sizes_let_go();
        if s == Screen::Alert {
            self.alert_scroll = super::motion::Scroll::new(self.alert_max());
        }
        if self.has_keyboard() {
            self.forget_typed();
            self.kb = keyboard::Keyboard {
                size: self.system.keys,
                ..keyboard::Keyboard::default()
            };
            self.kb_alphabets();
            self.keys_let_go();
            self.n_found = 0;
            self.search_at = None;
        }
        if self.focus.is_some() {
            self.focus = Some(match s {
                Screen::KeyEntry => Target::Cap(0),
                _ => Target::Row(0),
            });
        }
        self.dirty(Rect::new(0, 0, W, H));
    }

    /// One screen back: a screen below the app to the one above it, the
    /// app to the Today screen.
    pub(crate) fn go_back(&mut self) {
        // Auto's sheet or the set-time picker open: back closes it (the
        // picker's draft dropped), the screen stays.
        if self.look_sheet || self.time_pick.is_some() {
            self.look_sheet = false;
            self.time_pick = None;
            self.dirty(Rect::new(0, 0, W, H));
            return;
        }
        // The band's menu up: back closes it, as every app's.
        if self.screen == Screen::Weather && core::mem::take(&mut self.weather_menu) {
            if self.focus.is_some() {
                self.focus = Some(Target::More);
            }
            self.dirty(Rect::new(0, 0, W, H));
            return;
        }
        match self.screen {
            Screen::AddPlace if self.wset.n_places > 2 => self.open(Screen::WeatherPlaces),
            Screen::WeatherPlaces | Screen::AddPlace | Screen::WeatherFrom => {
                self.open(Screen::WeatherSettings);
            }
            Screen::KeyEntry => self.open(Screen::WeatherFrom),
            Screen::WeatherSettings | Screen::Station | Screen::Alert | Screen::WeatherAbout => {
                self.open_weather();
                self.settle();
            }
            // A day open: 10 Day, which it was opened from.
            Screen::Weather if self.days.open.is_some() => self.close_day(),
            Screen::Weather => self.go_today(),
            Screen::Today => {}
            Screen::Program => self.go_today(),
        }
    }

    /// The typed text zeroed (a key is never left in RAM after its screen).
    pub(crate) fn forget_typed(&mut self) {
        self.typed = [0; KEY_MAX];
        self.typed_n = 0;
    }

    /// A row tapped.
    pub(crate) fn row_tapped(&mut self, k: u8) {
        let Some((it, r)) = self.item(k) else { return };
        match (self.screen, it) {
            (Screen::WeatherPlaces, Item::Place(i)) if self.removing => {
                if self.wset.n_places <= 1 {
                    self.show_notice("Keeps one place");
                } else {
                    self.wset.remove_place(i);
                    self.settings_changed(true);
                    self.dirty(Rect::new(0, TOP, W, H - 40 - TOP));
                }
            }
            // On the places list a tap shows it and makes it home; on T1 it
            // shows it.
            (_, Item::Place(i)) => {
                let home = self.screen == Screen::WeatherPlaces && self.wset.home != i;
                if home {
                    self.wset.home = i;
                }
                if i != self.wset.current || home {
                    self.wset.current = i;
                    self.settings_changed(true);
                }
                self.dirty(Rect::new(0, TOP, W, H - 40 - TOP));
            }
            (_, Item::AllPlaces) => self.open(Screen::WeatherPlaces),
            (_, Item::AddPlace) => self.open(Screen::AddPlace),
            (_, Item::Forecast | Item::Station) => self.open(Screen::WeatherFrom),
            (_, Item::Updates) => {
                self.wset.refresh =
                    (self.wset.refresh + 1) % rp_weather::settings::REFRESH.len() as u8;
                self.settings_changed(false);
            }
            (_, Item::Appearance) => {
                let a = Appearance::ALL;
                let i = a
                    .iter()
                    .position(|x| *x == self.wset.appearance)
                    .unwrap_or(0);
                self.set_look(a[(i + 1) % a.len()]);
                self.settings_changed(false);
                self.dirty(Rect::new(0, 0, W, H));
            }
            (_, Item::LivingSky) => {
                // large clouds, small ones, off (R1274)
                let s = &mut self.wset;
                (s.living_sky, s.small_clouds) = match (s.living_sky, s.small_clouds) {
                    (true, false) => (true, true),
                    (true, true) => (false, false),
                    (false, _) => (true, false),
                };
                self.settings_changed(false);
            }
            (_, Item::SkyRest) => {
                self.wset.sky_keeps = !self.wset.sky_keeps;
                self.settings_changed(false);
            }
            (_, Item::Units) => {
                self.wset.next_region();
                self.settings_changed(false);
            }
            (_, Item::Clock) => {
                self.wset.clock12 = !self.wset.clock12;
                self.settings_changed(false);
            }
            (_, Item::Icons) => {
                let n = rp_weather::settings::PACKS.len() as u8;
                self.wset.pack = (self.wset.pack + 1) % n;
                self.settings_changed(false);
            }
            (_, Item::Provider(i)) => {
                let p = Provider::ALL[usize::from(i) % Provider::ALL.len()];
                if p != self.wset.provider {
                    self.wset.provider = p;
                    self.settings_changed(true);
                }
                self.dirty(Rect::new(0, TOP, W, H - 40 - TOP));
            }
            (_, Item::StationKind(0)) => self.open(Screen::KeyEntry),
            (_, Item::StationKind(_)) => self.show_notice("Not connected yet"),
            (_, Item::Here) => {
                self.want(super::weather_net::Ask::Here);
                self.find_status = "Asking your dock PC";
                self.dirty(Rect::new(0, HERE.y, W, keyboard::PANEL.y - HERE.y));
            }
            (_, Item::Match(i)) => self.add_found(i),
        }
        self.dirty(r);
    }

    /// Match `i` kept as a place, and shown.
    pub(crate) fn add_found(&mut self, i: u8) {
        let Some(m) = self.found.get(usize::from(i)).copied() else {
            return;
        };
        let p = rp_weather::settings::Place {
            name: m.name,
            area: m.area,
            lat: m.lat,
            lon: m.lon,
        };
        if self.wset.add_place(p) {
            self.settings_changed(true);
            self.open(Screen::WeatherSettings);
        } else {
            self.show_notice("Ten places at most");
        }
    }

    /// The settings changed: the screens follow, the store keeps them, and
    /// (`refetch`) the forecast is asked for again.
    pub(crate) fn settings_changed(&mut self, refetch: bool) {
        self.apply_settings();
        self.want(super::weather_net::Ask::Save);
        if refetch {
            self.wx.place = self.wset.place().name;
            self.want(super::weather_net::Ask::Forecast);
        }
        self.dirty(Rect::new(0, TOP, W, H - 40 - TOP));
    }

    /// The settings into what every screen reads.
    pub(crate) fn apply_settings(&mut self) {
        let units = self.wset.units();
        if units != self.region {
            self.region = units;
            // Every number and the clock change.
            self.dirty(Rect::new(0, 0, W, H));
        }
        self.wx.place = self.wset.place().name;
    }

    /// A key on the keyboard.
    pub(crate) fn cap_tapped(&mut self, i: u8) {
        let Some((cap, r)) = self.kb.cap(i) else {
            return;
        };
        let before = self.kb;
        match self.kb.press(cap) {
            Cap::Char(c) => self.type_bytes(&[c]),
            Cap::Letter(c) => self.type_bytes(c.encode_utf8(&mut [0; 4]).as_bytes()),
            Cap::Alphabet => self.kb_turned(),
            // a held DEL's lift: its deletes are made (R1026)
            Cap::Delete if core::mem::take(&mut self.del_swallow) => {}
            Cap::Delete => rp_app::words::rub(&self.typed, &mut self.typed_n),
            Cap::Done => return self.field_done(),
            Cap::Paste => self.show_notice("Clipboard empty"),
            Cap::FromPc => {
                self.want(super::weather_net::Ask::Clip);
                self.show_notice("Asking your PC");
            }
            // The e-mail key and the suggestions are the programs' (rp-app).
            Cap::Shift | Cap::Symbols | Cap::Com | Cap::Suggest(_) => {}
        }
        self.typed[self.typed_n..].fill(0);
        if before.shift != self.kb.shift || before.symbols != self.kb.symbols {
            self.dirty(keyboard::PANEL);
        }
        self.field_changed();
        self.dirty(r);
    }

    /// Text into the field, as much as fits: a place's name in any letters,
    /// a key's printable ASCII.
    pub(crate) fn type_bytes(&mut self, b: &[u8]) {
        let max = if self.screen == Screen::KeyEntry {
            KEY_MAX
        } else {
            40
        };
        let key = self.screen == Screen::KeyEntry;
        for c in b.utf8_chunks().flat_map(|c| c.valid().chars()) {
            if c < ' ' || c == '\x7F' || (key && !c.is_ascii()) {
                continue;
            }
            if !rp_app::words::put(&mut self.typed[..max], &mut self.typed_n, c) {
                self.show_notice(if max == KEY_MAX {
                    "64 at most"
                } else {
                    "40 at most"
                });
                break;
            }
        }
    }

    /// The field changed: redrawn, and on T2 the search waits for a pause.
    pub(crate) fn field_changed(&mut self) {
        self.dirty(FIELD);
        if self.screen == Screen::KeyEntry {
            self.dirty(Rect::new(0, KEY_HELP_Y, W, 76));
        }
        if self.screen == Screen::AddPlace {
            self.search_at = (self.typed_n >= 2).then_some(self.now.wrapping_add(SEARCH_PAUSE_MS));
            if self.typed_n < 2 {
                self.n_found = 0;
                self.find_status = "";
                self.dirty(Rect::new(
                    0,
                    HERE.y + HERE.h,
                    W,
                    keyboard::PANEL.y - HERE.y - HERE.h,
                ));
            }
        }
    }

    /// Done (the keyboard's or the right softkey): T2 adds the first match
    /// (or searches now), the key screen keeps the key.
    pub(crate) fn field_done(&mut self) {
        if self.screen == Screen::AddPlace {
            if self.n_found > 0 {
                return self.add_found(0);
            }
            if self.typed_n >= 2 {
                self.search_at = Some(self.now);
            }
            return;
        }
        match Secret::new(&self.typed[..self.typed_n]) {
            Some(k) => {
                self.wset.tempest_key.clear();
                self.wset.tempest_key = k;
                self.wset.station = Station::Tempest;
                self.forget_typed();
                self.settings_changed(true);
                self.open(Screen::WeatherFrom);
                self.show_notice("Key kept");
            }
            None if self.typed_n == 0 => {
                self.wset.tempest_key.clear();
                self.wset.station = Station::None;
                self.settings_changed(true);
                self.open(Screen::WeatherFrom);
                self.show_notice("Key forgotten");
            }
            None => self.show_notice("No spaces"),
        }
    }

    /// The search, when typing has paused (called each frame).
    pub(crate) fn search_due(&mut self) {
        if let Some(at) = self.search_at
            && self.now.wrapping_sub(at) < 1 << 31
        {
            self.search_at = None;
            self.want(super::weather_net::Ask::Find);
            self.find_status = "Searching";
            self.dirty(Rect::new(
                0,
                HERE.y + HERE.h,
                W,
                keyboard::PANEL.y - HERE.y - HERE.h,
            ));
        }
    }

    /// The header of the screens below the app: the back control and the
    /// screen's name.
    pub(crate) fn sub_header(&self, f: &mut Frame, title: &[u8]) {
        // Its own band, the back control's height (the Weather app's
        // header is thinner since the mix mock-up, 2026-10-31).
        let r = Rect::new(0, BACK.y, W, BACK.h);
        f.push(Cmd::HGradient {
            r,
            left: GLASS_LEFT,
            right: GLASS_RIGHT,
        });
        f.push(Cmd::Tint {
            r: Rect::new(0, r.y + r.h - 1, W, 1),
            color: GLASS_EDGE,
        });
        self.back_arrow(f);
        f.text(72, r.y + 37, self.fonts.label, TEXT, title);
    }

    /// The back control: a chevron, its press state and focus.
    pub(crate) fn back_arrow(&self, f: &mut Frame) {
        // A chevron of steps (no glyph needed): 12 rows to the point and
        // back, 3 px thick, in 2-row steps (6 commands a side, was 12:
        // Hourly's graph needed the frame's room, 2026-10-31).
        let (cx, cy) = (26u16, BACK.y + BACK.h / 2);
        self.press_under(f, Target::Back);
        for k in (0..12u16).step_by(2) {
            for y in [cy - k - 1, cy + k] {
                f.push(Cmd::Tint {
                    r: Rect::new(cx + k, y, 4, 2),
                    color: TEXT,
                });
            }
        }
        self.decorate(f, Target::Back);
    }

    /// The rows and their section labels.
    fn rows_scene(&self, f: &mut Frame) {
        let (ui, label) = (self.fonts.ui, self.fonts.label);
        let (items, n) = self.items();
        let mut last = None;
        for k in 0..n {
            let Some((it, r)) = self.item(k) else {
                continue;
            };
            let sec = self.section(it);
            if sec.is_some() && sec != last {
                let s = sec.unwrap_or(b"");
                let w = label.width(s) + 12;
                let lr = Rect::new(r.x - 2, r.y - LABEL_H - 2, w, LABEL_H);
                // (the key's glass: a card's this small is mostly its shaded
                // edge, too dark under the light look's words: R1181)
                self.own_segment(f, lr, false);
                // In Weather's tint, as the apps' section labels.
                centre_in(f, lr, label, rp_app::kit::tint::WEATHER, s);
            }
            last = sec;
            self.glass(f, r, GLASS_LEFT, GLASS_RIGHT);
            self.press_under(f, Target::Row(k));
            self.row_body(f, items[usize::from(k)], r, (ui, label));
            self.decorate(f, Target::Row(k));
        }
    }

    /// One row's text.
    fn row_body(
        &self,
        f: &mut Frame,
        it: Item,
        r: Rect,
        (ui, label): (&'static rp_draw::Font, &'static rp_draw::Font),
    ) {
        let s = &self.wset;
        let base = r.y + (r.h + u16::from(ui.ascent) * 7 / 10) / 2;
        let right = |f: &mut Frame, text: &[u8], color| {
            let w = ui.width(text);
            f.text((r.x + r.w - 30).saturating_sub(w), base, ui, color, text);
        };
        let chevron = |f: &mut Frame| f.text(r.x + r.w - 20, base, ui, DIM, b">");
        match it {
            Item::Place(i) => {
                let p = s.places()[usize::from(i).min(s.places().len() - 1)];
                let on = i == s.current;
                if self.removing {
                    f.text(r.x + 12, base, ui, FOCUS, b"x");
                } else if on {
                    f.text(r.x + 12, base, ui, FOCUS, b"*");
                }
                f.text(r.x + 36, base, ui, TEXT, p.name.as_bytes());
                let note: &[u8] = if self.removing {
                    b"tap to remove"
                } else if i == s.home && on {
                    b"home, showing now"
                } else if on {
                    b"showing now"
                } else if i == s.home {
                    b"home"
                } else {
                    p.area.as_bytes()
                };
                right(f, note, DIM);
            }
            Item::AllPlaces => {
                f.text(
                    r.x + 36,
                    base,
                    ui,
                    TEXT,
                    Line::new()
                        .push(b"All ")
                        .num(i32::from(s.n_places))
                        .push(b" places")
                        .as_bytes(),
                );
                chevron(f);
            }
            Item::AddPlace => {
                f.text(r.x + 12, base, ui, FOCUS, b"+");
                f.text(r.x + 36, base, ui, FOCUS, b"Add a place");
                chevron(f);
            }
            Item::Forecast => {
                f.text(r.x + 12, base, ui, TEXT, b"Forecast");
                let v = if self.stood_in() {
                    "Open-Meteo for now"
                } else {
                    s.provider.short()
                };
                right(f, v.as_bytes(), DIM);
                chevron(f);
            }
            Item::Station => {
                f.text(r.x + 12, base, ui, TEXT, b"Your station");
                let v: &[u8] = match s.station {
                    Station::Tempest if self.station_live => b"Tempest, live",
                    Station::Tempest => b"Tempest",
                    Station::None => b"None",
                };
                right(f, v, DIM);
                chevron(f);
            }
            Item::Updates => {
                f.text(r.x + 12, base, ui, TEXT, b"Updates");
                right(f, s.refresh_name().as_bytes(), DIM);
            }
            Item::Appearance => {
                f.text(r.x + 12, base, ui, TEXT, b"Appearance");
                // A three-way switch, the setting lit, each segment its own
                // target (Auto, on already, opens its schedule sheet; its
                // mock-up shows Auto lit).
                let shown = if self.look_options() & super::LOOK_TIMES_ANY != 0 {
                    0
                } else {
                    Appearance::ALL
                        .iter()
                        .position(|a| *a == s.appearance)
                        .unwrap_or(0)
                };
                for (i, a) in Appearance::ALL.iter().enumerate() {
                    let seg = self.look_segment(i as u8);
                    let lit = i == shown;
                    self.own_segment(f, seg, lit);
                    self.press_under(f, Target::Look(i as u8));
                    centre_in(
                        f,
                        seg,
                        label,
                        if lit { ON_TEXT } else { DIM },
                        a.name().as_bytes(),
                    );
                    self.decorate(f, Target::Look(i as u8));
                }
            }
            Item::LivingSky => {
                f.text(r.x + 12, base, ui, TEXT, b"Living sky");
                // The setting lit, as Appearance's.
                let now = match (s.living_sky, s.small_clouds) {
                    (false, _) => 2,
                    (true, small) => u8::from(small),
                };
                let mut x = r.x + r.w - 12 - 3 * 58;
                for (k, name) in [(0, b"Large" as &[u8]), (1, b"Small"), (2, b"Off")] {
                    let seg = Rect::new(x, r.y + 7, 58, r.h - 14);
                    let lit = k == now;
                    self.own_segment(f, seg, lit);
                    centre_in(f, seg, label, if lit { ON_TEXT } else { DIM }, name);
                    x += 58;
                }
            }
            Item::SkyRest => {
                let name = b"Sky left alone";
                // (nothing to choose with no sky)
                let color = if s.living_sky { TEXT } else { DIM };
                f.text(r.x + 12, base, ui, color, name);
                let mut x = r.x + r.w - 12 - 2 * 60;
                let note = b"stopping saves power";
                f.text(
                    x.saturating_sub(10 + label.width(note)),
                    base,
                    label,
                    DIM,
                    note,
                );
                for (keeps, name) in [(false, b"Stops" as &[u8]), (true, b"Moves")] {
                    let seg = Rect::new(x, r.y + 7, 60, r.h - 14);
                    let lit = keeps == s.sky_keeps;
                    self.own_segment(f, seg, lit);
                    centre_in(f, seg, label, if lit { ON_TEXT } else { DIM }, name);
                    x += 60;
                }
            }
            Item::Units => {
                f.text(r.x + 12, base, ui, TEXT, b"Units");
                let u = s.units();
                let t = Line::new().push(s.region_info().name.as_bytes()).push(
                    if u.temp == rp_weather::Temp::F {
                        b": F, mph"
                    } else {
                        b": C"
                    },
                );
                right(f, t.as_bytes(), DIM);
            }
            Item::Clock => {
                f.text(r.x + 12, base, ui, TEXT, b"Clock");
                // A two-way switch, as Living sky's: the clock chosen lit.
                let mut x = r.x + r.w - 12 - 2 * 76;
                for (twelve, name) in [(true, b"12-hour" as &[u8]), (false, b"24-hour")] {
                    let seg = Rect::new(x, r.y + 7, 76, r.h - 14);
                    let lit = twelve == s.clock12;
                    self.own_segment(f, seg, lit);
                    centre_in(f, seg, label, if lit { ON_TEXT } else { DIM }, name);
                    x += 76;
                }
            }
            Item::Icons => {
                f.text(r.x + 12, base, ui, TEXT, b"Icons");
                let p = rp_weather::settings::PACKS
                    [usize::from(s.pack) % rp_weather::settings::PACKS.len()];
                right(f, p.as_bytes(), DIM);
            }
            Item::Provider(i) => {
                let p = Provider::ALL[usize::from(i) % Provider::ALL.len()];
                let on = p == s.provider;
                if on {
                    f.push(Cmd::Outline {
                        r: Rect::new(r.x + 1, r.y + 1, r.w - 2, r.h - 2),
                        color: FOCUS,
                    });
                }
                f.text(
                    r.x + 12,
                    r.y + 22,
                    ui,
                    if on { FOCUS } else { DIM },
                    if on { b"(*)" } else { b"( )" },
                );
                f.text(r.x + 50, r.y + 22, ui, TEXT, p.name().as_bytes());
                f.text(r.x + 50, r.y + 44, label, DIM, p.note().as_bytes());
            }
            Item::StationKind(i) => {
                let (name, needs) = STATION_KINDS[usize::from(i) % STATION_KINDS.len()];
                let tempest = i == 0;
                let on = tempest && s.station == Station::Tempest;
                f.text(r.x + 12, base, ui, FOCUS, if on { b"*" } else { b"+" });
                f.text(
                    r.x + 36,
                    base,
                    ui,
                    if on { TEXT } else { FOCUS },
                    name.as_bytes(),
                );
                let v: &[u8] = if on && self.station_live {
                    b"live"
                } else if on {
                    b"connected"
                } else {
                    needs.as_bytes()
                };
                right(f, v, DIM);
                if tempest {
                    chevron(f);
                }
            }
            Item::Here => {
                f.text(r.x + 12, r.y + 21, ui, FOCUS, b"o");
                f.text(r.x + 34, r.y + 21, ui, TEXT, b"Near your dock PC");
                f.text(
                    r.x + 34,
                    r.y + 41,
                    label,
                    DIM,
                    b"From the PC's own location service",
                );
            }
            Item::Match(i) => {
                if let Some(m) = self.found.get(usize::from(i)) {
                    f.text(r.x + 12, base, ui, TEXT, m.name.as_bytes());
                    right(f, m.area.as_bytes(), DIM);
                }
            }
        }
    }

    /// The Appearance row's place, when the screen up has one.
    fn appearance_rect(&self) -> Option<Rect> {
        let Some(Target::Row(k)) = self.appearance_row() else {
            return None;
        };
        self.item(k).map(|(_, r)| r)
    }

    /// Where the Appearance switch's segment `i` is (Auto, Light, Dark).
    pub(crate) fn look_segment(&self, i: u8) -> Rect {
        self.appearance_rect().map_or(Rect::new(0, 0, 0, 0), |r| {
            Rect::new(
                r.x + r.w - 12 - 3 * 58 + u16::from(i) * 58,
                r.y + 7,
                58,
                r.h - 14,
            )
        })
    }

    /// Auto's schedule sheet, under the Appearance row over the rows below.
    fn look_sheet_rect(&self) -> Option<Rect> {
        self.appearance_rect()
            .map(|row| Rect::new(row.x + 96, row.y + row.h + 2, row.w - 96, 2 * CARD_H + 12))
    }

    /// Where the sheet's choice `i` is (0 by the sun, 1 at set times, 2
    /// and 3 the set times' keys on it).
    pub(crate) fn look_choice(&self, i: u8) -> Rect {
        if i >= 2 {
            // The set times' keys on the At set times card (R447).
            let c = self.look_choice(1);
            return Rect::new(c.x + 94 + u16::from(i - 2) * 144, c.y + 28, 96, 22);
        }
        self.look_sheet_rect().map_or(Rect::new(0, 0, 0, 0), |r| {
            Rect::new(
                r.x + 4,
                r.y + 4 + u16::from(i) * (CARD_H + 4),
                r.w - 8,
                CARD_H,
            )
        })
    }

    /// A segment of the Appearance switch tapped: Light or Dark set at
    /// once; Auto set, or, when Auto is on already, its schedule sheet
    /// opened or closed (look sheet item 8, B, the pick).
    pub(crate) fn look_tapped(&mut self, i: u8) {
        let a = Appearance::ALL[usize::from(i) % Appearance::ALL.len()];
        if a == Appearance::Auto && self.wset.appearance == Appearance::Auto {
            self.look_sheet = !self.look_sheet;
        } else {
            self.look_sheet = false;
            self.set_look(a);
            self.settings_changed(false);
        }
        self.dirty(Rect::new(0, 0, W, H));
    }

    /// A choice in Auto's schedule sheet: by the sun or at set times (the
    /// sheet closes, and the look follows at once if the clock says so),
    /// or one of the set times (2 light, 3 dark), which opens the picker
    /// in the sheet's place (R447).
    pub(crate) fn look_chosen(&mut self, i: u8) {
        self.look_sheet = false;
        if i >= 2 {
            let dark = i == 3;
            let at = if dark {
                self.wset.dark_from
            } else {
                self.wset.light_from
            };
            self.time_pick = Some(TimePick {
                dark,
                at: at / 15 * 15,
            });
            if self.focus.is_some() {
                self.focus = Some(Target::TimePick(PICK_DONE));
            }
        } else {
            let times = i == 1;
            if times != self.wset.set_times {
                self.wset.set_times = times;
                self.settings_changed(false);
            }
        }
        self.dirty(Rect::new(0, 0, W, H));
    }

    /// Auto's schedule sheet (look sheet item 8, B, the pick
    /// 2026-12-01): how Auto changes the look, by the sun at the place
    /// shown (today's times) or at set times, each set time a key that
    /// opens the picker (R447).
    fn look_times_sheet(&self, f: &mut Frame) {
        let Some(r) = self.look_sheet_rect() else {
            return;
        };
        let (ui, label) = (self.fonts.ui, self.fonts.label);
        self.glass(f, r, GLASS_LEFT, GLASS_RIGHT);
        let at = |m: u16| self.region.time((m / 60) as u8, (m % 60) as u8, true);
        let (rise, set) = (at(self.wx.sun.0), at(self.wx.sun.1));
        let sun = Line::new()
            .push(b"Light ")
            .push(rise.as_bytes())
            .push(b", dark ")
            .push(set.as_bytes());
        for (i, name) in [b"By the sun" as &[u8], b"At set times"]
            .into_iter()
            .enumerate()
        {
            let on = (i == 1) == self.wset.set_times;
            let c = self.look_choice(i as u8);
            self.press_under(f, Target::LookSheet(i as u8));
            if on {
                f.push(Cmd::Outline { r: c, color: FOCUS });
            }
            f.text(
                c.x + 10,
                c.y + 22,
                ui,
                if on { FOCUS } else { DIM },
                if on { b"(*)" } else { b"( )" },
            );
            f.text(c.x + 48, c.y + 22, ui, TEXT, name);
            if i == 0 {
                f.text(c.x + 48, c.y + 44, label, DIM, sun.as_bytes());
            } else {
                // The set times as keys, each opening the picker.
                f.text(c.x + 48, c.y + 44, label, DIM, b"Light");
                f.text(c.x + 200, c.y + 44, label, DIM, b"dark");
                for (k, m) in [(2u8, self.wset.light_from), (3, self.wset.dark_from)] {
                    let t = Target::LookSheet(k);
                    let kr = self.look_choice(k);
                    self.own_segment(f, kr, false);
                    self.press_under(f, t);
                    centre_in(f, kr, label, TEXT, at(m).as_bytes());
                    self.decorate(f, t);
                }
            }
            self.decorate(f, Target::LookSheet(i as u8));
        }
    }

    /// The set-time picker's panel, in Auto's sheet's place (R447).
    fn time_pick_rect(&self) -> Option<Rect> {
        self.appearance_rect()
            .map(|row| Rect::new(row.x, row.y + row.h + 2, row.w, 154))
    }

    /// Where the picker's key `i` is: the twelve hours (0-11), the quarter
    /// hours (12-15), the day's halves (16 AM, 17 PM), Done
    /// ([`PICK_DONE`]).
    pub(crate) fn time_pick_key(&self, i: u8) -> Rect {
        let Some(r) = self.time_pick_rect() else {
            return Rect::new(0, 0, 0, 0);
        };
        if i >= PICK_DONE {
            return Rect::new(r.x + r.w - 82, r.y + 6, 72, 26);
        }
        let kw = (r.w - 24 - 5 * 6) / 6;
        let (col, y) = if i < 12 {
            (u16::from(i % 6), r.y + 40 + u16::from(i / 6) * 34)
        } else {
            (u16::from(i - 12), r.y + 40 + 2 * 34 + 6)
        };
        Rect::new(r.x + 12 + col * (kw + 6), y, kw, 28)
    }

    /// A picker key tapped: the draft moves to that hour, quarter or half
    /// of the day; Done keeps it (Auto at set times from then on) and
    /// closes the picker.
    pub(crate) fn time_pick_tapped(&mut self, i: u8) {
        let Some(mut p) = self.time_pick else {
            return;
        };
        let (hour, minute) = (p.at / 60, p.at % 60);
        let half = hour / 12;
        match i {
            0..12 => {
                let k = u16::from(i);
                let h = if self.region.clock12 { (k + 1) % 12 } else { k };
                p.at = (half * 12 + h) * 60 + minute;
            }
            12..16 => p.at = hour * 60 + u16::from(i - 12) * 15,
            16 | 17 => p.at = (hour % 12 + u16::from(i - 16) * 12) * 60 + minute,
            _ => {
                self.time_pick = None;
                if p.dark {
                    self.wset.dark_from = p.at;
                } else {
                    self.wset.light_from = p.at;
                }
                self.wset.set_times = true;
                self.settings_changed(false);
                if self.focus.is_some() {
                    self.focus = Some(Target::Look(0));
                }
                self.dirty(Rect::new(0, 0, W, H));
                return;
            }
        }
        self.time_pick = Some(p);
        self.dirty(Rect::new(0, 0, W, H));
    }

    /// The set-time picker (R447, the pick of look sheet item 11, A): the
    /// time named with its draft, Done, twelve hour keys, the quarter
    /// hours and the day's halves, the draft's keys lit. On a 24-hour
    /// clock the same keys read 0-11 or 12-23 and the halves 00-11 and
    /// 12-23, so the panel is the same in both.
    fn time_pick_scene(&self, f: &mut Frame, p: TimePick) {
        let Some(r) = self.time_pick_rect() else {
            return;
        };
        let (ui, label) = (self.fonts.ui, self.fonts.label);
        self.glass(f, r, GLASS_LEFT, GLASS_RIGHT);
        let name: &[u8] = if p.dark { b"Dark from" } else { b"Light from" };
        f.text(r.x + 12, r.y + 24, ui, TEXT, name);
        let draft = self.region.time((p.at / 60) as u8, (p.at % 60) as u8, true);
        f.text(r.x + 132, r.y + 24, ui, FOCUS, draft.as_bytes());
        let (hour, minute) = (p.at / 60, p.at % 60);
        let c12 = self.region.clock12;
        for i in 0..=PICK_DONE {
            let t = Target::TimePick(i);
            let k = self.time_pick_key(i);
            let mut b = [0u8; 3];
            let (lit, text): (bool, &[u8]) = match i {
                0..12 => {
                    let n = if c12 {
                        u16::from(i) + 1
                    } else {
                        hour / 12 * 12 + u16::from(i)
                    };
                    let len = if n >= 10 {
                        b[0] = b'0' + (n / 10) as u8;
                        b[1] = b'0' + (n % 10) as u8;
                        2
                    } else {
                        b[0] = b'0' + n as u8;
                        1
                    };
                    let lit = if c12 { n % 12 == hour % 12 } else { n == hour };
                    (lit, &b[..len])
                }
                12..16 => {
                    let q = u16::from(i - 12) * 15;
                    b = [b':', b'0' + (q / 10) as u8, b'0' + (q % 10) as u8];
                    (q == minute, &b)
                }
                16 | 17 => {
                    let pm = i == 17;
                    let text: &[u8] = match (c12, pm) {
                        (true, false) => b"AM",
                        (true, true) => b"PM",
                        (false, false) => b"00-11",
                        (false, true) => b"12-23",
                    };
                    ((hour >= 12) == pm, text)
                }
                _ => (true, b"Done"),
            };
            self.own_segment(f, k, lit);
            self.press_under(f, t);
            centre_in(f, k, label, if lit { ON_TEXT } else { TEXT }, text);
            self.decorate(f, t);
        }
    }

    /// T1, the places list, T3.
    pub(crate) fn settings_scene(&self, f: &mut Frame) {
        let title: &[u8] = match self.screen {
            Screen::WeatherPlaces if self.removing => b"REMOVE A PLACE",
            Screen::WeatherPlaces => b"PLACES: TAP FOR HOME",
            Screen::WeatherFrom => b"WEATHER FROM",
            _ => b"WEATHER SETTINGS",
        };
        self.sub_header(f, title);
        self.rows_scene(f);
        if let Some(p) = self.time_pick {
            self.time_pick_scene(f, p);
        } else if self.look_sheet || self.look_options() & super::LOOK_TIMES_SHEET != 0 {
            self.look_times_sheet(f);
        }
        if self.screen == Screen::WeatherPlaces && !self.removing {
            let r = Rect::new(16, H - 40 - 34, 448, 28);
            self.glass(f, r, GLASS_LEFT, GLASS_RIGHT);
            centre_in(
                f,
                r,
                self.fonts.label,
                TEXT,
                b"Remove (right softkey) takes one out",
            );
        }
        if self.screen == Screen::WeatherFrom {
            let r = Rect::new(16, H - 40 - 34, 448, 28);
            self.glass(f, r, GLASS_LEFT, GLASS_RIGHT);
            centre_in(
                f,
                r,
                self.fonts.label,
                TEXT,
                b"A station's readings replace the forecast's now",
            );
        }
    }

    /// The field: its text (masked on the key screen) and the caret.
    fn field(&self, f: &mut Frame, masked: bool) {
        self.glass(f, FIELD, GLASS_LEFT, GLASS_RIGHT);
        let typed = &self.typed[..self.typed_n];
        let shown = if masked {
            // Dots, then the last four as typed (to check it).
            let n = typed.len();
            let mut l = Line::new();
            for _ in 0..n.saturating_sub(4).min(30) {
                l = l.push(b"*");
            }
            l.push(&typed[n.saturating_sub(4)..])
        } else {
            Line::new().push(typed)
        };
        rp_app::typed::Typed {
            r: Rect::new(FIELD.x + 8, FIELD.y, FIELD.w - 16, FIELD.h),
            words: shown.as_bytes(),
            hint: b"",
            on: true,
            black: false,
            word: None,
        }
        .draw(f, &self.program_fonts(), self.light());
    }

    /// The keyboard, its pressed key and focus.
    fn keyboard_scene(&self, f: &mut Frame) {
        if !self.field_screen() {
            return;
        }
        self.with_keys(|kb, face| {
            kb.draw(f, face);
            kb.draw_over(f, face);
        });
        self.sizes_scene(f);
    }

    /// T2: the field, Near your dock PC, the matches, the keyboard.
    pub(crate) fn add_place_scene(&self, f: &mut Frame) {
        self.sub_header(f, b"ADD A PLACE");
        self.field(f, false);
        self.rows_scene(f);
        if self.n_found == 0 {
            let say: &[u8] = if self.find_status.is_empty() {
                b"Cities and ZIP or postal codes, worldwide"
            } else {
                self.find_status.as_bytes()
            };
            let r = Rect::new(16, HERE.y + HERE.h + 8, 448, 30);
            self.glass(f, r, GLASS_LEFT, GLASS_RIGHT);
            centre_in(f, r, self.fonts.label, TEXT, say);
        }
        self.keyboard_scene(f);
    }

    /// The station key: what it is for, the field (masked), the keyboard.
    pub(crate) fn key_scene(&self, f: &mut Frame) {
        let label = self.fonts.label;
        self.sub_header(f, b"TEMPEST KEY");
        self.field(f, true);
        let help = Rect::new(16, KEY_HELP_Y, 448, 76);
        self.glass(f, help, GLASS_LEFT, GLASS_RIGHT);
        let count = Line::new().num(self.typed_n as i32).push(b" characters");
        f.text(28, help.y + 22, label, TEXT, count.as_bytes());
        f.text(
            28,
            help.y + 44,
            label,
            DIM,
            b"tempestwx.com, Settings, Data Authorizations",
        );
        f.text(
            28,
            help.y + 66,
            label,
            DIM,
            b"Kept on this device (in memory for now)",
        );
        self.keyboard_scene(f);
    }
}

/// The settings' keyboard key count (the targets list's).
pub(crate) const CAPS: u8 = keyboard::CAPS;
