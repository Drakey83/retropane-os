//! Bluetooth and Wi-Fi one tap away (R843; kit os-0041, 2026-12-17, and);
//! the pick of six layouts, F, the Map (2026-12-25): the X51v in the
//! middle, a lit line to each thing it is connected to, a tap connects or
//! drops one. Findings and reasons: docs/design/wireless-quick.md.
//!
//! **Rule 0.** Windows Mobile 5 had a grid of switches in Wireless Manager
//! and a bubble under the bar's mark that named no device; iOS and Android
//! put the paired headset behind a second panel. Ours hangs from the bar's
//! own Bluetooth mark on every screen, names what is connected first, and
//! has the headset one tap from connected. It shows only what the radio
//! service already tells the shell: no scan, no polling.
//!
//! The wells (a glass disc, a ring lit to a share, a mark) are words of one
//! font of coverage masks, a layer a word: the textbook way is a picture for
//! each mark, state, look and share (25 KB each). Ours is 45 KB for all of
//! them, any share and any color, packed in the image with the X51v's
//! picture (`tools/shell-assets/radio_map.py`) and unpacked once at start.

use core::cell::Cell;

use rp_app::kit::{self, AMBER, KeyState, alpha, keep};
use rp_app::radio::{Ask, BtNow, Kind, Note, WifiNow};
use rp_draw::{Argb, Cmd, Font, Frame, Glyph, Image, Rect};

use super::radio_notice::Busy;
use super::{Action, DIM, Input, Key, Shell, TEXT, W};

/// The X51v's picture.
const PDA: (usize, usize) = (84, 140);
/// Its pixels.
pub const PDA_PX: usize = PDA.0 * PDA.1;
/// The planes `radio-map.planes` holds, for packing: the X51v's red, green,
/// blue and alpha; the wells' disc, ring and glow; the shine and the marks;
/// the ring's hundred parts and its ten tenths.
pub const PLANES: [(usize, usize); 4] = [(84, 560), (80, 226), (48, 268), (8, 1780)];
/// Its bytes.
pub const BYTES: usize = 84 * 560 + MASKS;
/// Those of the masks, which follow the picture's.
pub const MASKS: usize = 80 * 226 + 48 * 268 + 8 * 1780;

/// The masks' glyphs, from [`Font::SHAPES`], each about a well's middle.
const DISC: u8 = Font::SHAPES;
const RING: u8 = DISC + 1;
const GLOW: u8 = DISC + 2;
const SHINE: u8 = DISC + 3;
const MARK: u8 = DISC + 4;
const TENTH: u8 = MARK + 5;
/// How many there are.
pub const GLYPHS: usize = WELL + 90;
/// Those of the first font, the wells'; the rest are the ring's single
/// parts, a second one: the 2700G draws no font of more than 97
/// (`rp_mbx_render::GLYPHS`, checked in the image). A tenth's last part is
/// never drawn alone, so nine a tenth are enough.
pub const WELL: usize = 19;
/// The two fonts and the X51v's picture.
pub type Art = ([&'static Font; 2], &'static Image);

/// Each part of the ring's corner in the well.
static PART_AT: [u8; 220] = *include_bytes!("radio-map.at");

const fn mask(all: &'static [u8; MASKS], k: usize) -> Glyph {
    const MID: usize = 80 * 226;
    const PARTS: usize = MID + 48 * 268;
    let (w, h, left, top, at) = match k {
        0 => (80, 80, -40, 40, 0),
        1 => (80, 80, -40, 40, 80 * 80),
        2 => (80, 66, -40, 33, 80 * 160),
        3 => (48, 28, -24, 33, MID),
        4..=8 => (48, 48, -24, 24, MID + 48 * (28 + 48 * (k - 4))),
        _ => {
            // (in the file: the hundred parts, then the ten tenths)
            let n = if k < WELL {
                k + 91
            } else {
                let part = k - WELL;
                part + part / 9
            };
            let (side, at) = if n < 100 {
                (8, 64 * n)
            } else {
                (28, 64 * 100 + 28 * 28 * (n - 100))
            };
            let (x, y) = (PART_AT[2 * n] as i8, PART_AT[2 * n + 1] as i8);
            (side, side, x - 40, 40 - y, PARTS + at)
        }
    };
    let (_, from) = all.as_slice().split_at(at);
    let (cover, _) = from.split_at(w * h);
    Glyph {
        w: w as u8,
        h: h as u8,
        left,
        top,
        advance: 0,
        cover,
        sub: 0,
    }
}

/// The glyphs of the masks `all`.
#[must_use]
pub const fn glyphs(all: &'static [u8; MASKS]) -> [Glyph; GLYPHS] {
    let mut g = [mask(all, 0); GLYPHS];
    let mut k = 1;
    while k < GLYPHS {
        g[k] = mask(all, k);
        k += 1;
    }
    g
}

/// The wells' font, or the parts', of its part of `glyphs`.
#[must_use]
pub const fn font(glyphs: &'static [Glyph]) -> Font {
    Font {
        line: 80,
        ascent: 40,
        first: Font::SHAPES,
        glyphs,
        glow: None,
        glows: false,
        more: None,
    }
}

/// The X51v's pixels of its four planes, the first of [`PLANES`].
pub const fn picture(planes: &[u8], px: &mut [Argb; PDA_PX]) {
    let mut i = 0;
    while i < PDA_PX {
        px[i] = u32::from_be_bytes([
            planes[3 * PDA_PX + i],
            planes[i],
            planes[PDA_PX + i],
            planes[2 * PDA_PX + i],
        ]);
        i += 1;
    }
}

/// The X51v's picture of its pixels.
#[must_use]
pub const fn image(px: &'static [Argb; PDA_PX]) -> Image {
    Image {
        w: PDA.0 as u16,
        h: PDA.1 as u16,
        px,
    }
}

/// The pictures built in, off the X51v.
#[cfg(not(target_os = "none"))]
mod built_in {
    use super::{BYTES, Font, GLYPHS, Glyph, Image, MASKS, PDA_PX};

    static ALL: [u8; BYTES] = *include_bytes!("radio-map.planes");
    static MASK: [u8; MASKS] = {
        let mut m = [0; MASKS];
        let mut i = 0;
        while i < MASKS {
            m[i] = ALL[BYTES - MASKS + i];
            i += 1;
        }
        m
    };
    static GLYPH: [Glyph; GLYPHS] = super::glyphs(&MASK);
    const HALVES: (&[Glyph], &[Glyph]) = GLYPH.split_at(super::WELL);
    static PX: [u32; PDA_PX] = {
        let mut px = [0; PDA_PX];
        super::picture(&ALL, &mut px);
        px
    };
    pub(super) static FONTS: [Font; 2] = [super::font(HALVES.0), super::font(HALVES.1)];
    pub(super) static PDA: Image = super::image(&PX);
}

/// The marks' font, built in.
#[cfg(not(target_os = "none"))]
pub(crate) fn built_in_font(font: &Font) -> bool {
    built_in::FONTS.iter().any(|f| core::ptr::eq(f, font))
}

/// The pictures a shell starts with (none on the X51v, until the image has
/// unpacked them: [`Shell::set_radio_art`]).
const fn start_art() -> Art {
    #[cfg(not(target_os = "none"))]
    {
        ([&built_in::FONTS[0], &built_in::FONTS[1]], &built_in::PDA)
    }
    #[cfg(target_os = "none")]
    {
        static NO_FONT: Font = font(&[]);
        static NO_PDA: Image = Image {
            w: 0,
            h: 0,
            px: &[],
        };
        ([&NO_FONT; 2], &NO_PDA)
    }
}

/// The sheet, hung from the bar.
pub const CARD: Rect = Rect::new(8, 46, W - 16, 408);
/// What a change redraws: the card, its pointer and its shadow.
const AREA: Rect = Rect::new(0, 36, W, CARD.y + CARD.h + 12 - 36);
/// The X51v's middle.
const MID: (u16, u16) = (CARD.x + CARD.w / 2, CARD.y + 170);
/// The wells' middles: Wi-Fi, the headset, the dock, another device.
const WELLS: [(u16, u16); 4] = [
    (CARD.x + 76, CARD.y + 72),
    (CARD.x + CARD.w - 76, CARD.y + 72),
    (CARD.x + 76, CARD.y + 232),
    (CARD.x + CARD.w - 76, CARD.y + 232),
];
const FOOT: u16 = CARD.y + 336;
const WIFI: Rect = Rect::new(CARD.x + 72, FOOT + 6, 60, 32);
const BT: Rect = Rect::new(CARD.x + 242, FOOT + 6, 60, 32);
const SETTINGS: Rect = Rect::new(CARD.x + CARD.w - 142, FOOT + 2, 128, 40);

/// A well and its two lines of words.
const fn well_hit(i: usize) -> Rect {
    let (x, y) = WELLS[i];
    Rect::new(x - 72, y - 44, 144, 136)
}

/// A switch with its word: a thumb's target.
const fn switch_hit(r: Rect, word: u16) -> Rect {
    Rect::new(r.x - word, FOOT - 2, r.w + word + 4, 48)
}

/// A part of the sheet (or the bar's key).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Part {
    Key,
    Well(u8),
    WifiSwitch,
    BtSwitch,
    Settings,
    Card,
    Outside,
}

/// The D-pad's stops: each with where Up, Down, Left and Right go (itself:
/// nowhere; the dock is not one, nothing to press there).
const STOPS: [(Part, [u8; 4]); 6] = [
    (Part::Well(0), [0, 3, 0, 1]),
    (Part::Well(1), [1, 2, 0, 1]),
    (Part::Well(3), [1, 5, 0, 2]),
    (Part::WifiSwitch, [0, 3, 3, 4]),
    (Part::BtSwitch, [2, 4, 3, 5]),
    (Part::Settings, [2, 5, 4, 5]),
];

/// The map's state.
pub(crate) struct RadioMap {
    open: bool,
    down: Option<Part>,
    focus: u8,
    keyed: bool,
    /// The bar's Bluetooth mark where it was last drawn (none: not shown).
    key: Cell<Rect>,
    /// Where the card's pointer points, from when it opened.
    at: u16,
    /// The joined network's signal (dBm), as last told.
    pub(crate) dbm: Option<i8>,
    /// The PC's name, once LegacySync on it has said it (R1225).
    pc: rp_app::Text<24>,
    art: Art,
}

impl RadioMap {
    pub(crate) const fn new() -> Self {
        Self {
            open: false,
            down: None,
            focus: 1,
            keyed: false,
            key: Cell::new(Rect::new(0, 0, 0, 0)),
            at: 0,
            dbm: None,
            pc: rp_app::Text::EMPTY,
            art: start_art(),
        }
    }
}

/// The colors of a well's layers in a look.
struct Paints {
    lit: Argb,
    off: Argb,
    glass: Argb,
    glow: Argb,
    shine: Argb,
    /// The mark of what is not connected.
    idle: Argb,
}

const DARK: Paints = Paints {
    lit: keep(0xFF80_DBFF),
    off: keep(0x4DFF_FFFF),
    glass: keep(0x3D99_BFE6),
    glow: keep(0x5080_DBFF),
    shine: keep(0x2EFF_FFFF),
    idle: keep(0xB2FF_FFFF),
};
const LIGHT: Paints = Paints {
    lit: keep(0xFF14_6BB8),
    off: keep(0x5933_404D),
    glass: keep(0x73FF_FFFF),
    glow: keep(0x5014_6BB8),
    shine: keep(0x80FF_FFFF),
    idle: keep(0xB233_404D),
};

/// One thing on the map.
struct Thing {
    /// Its mark (0 Wi-Fi, 1 Bluetooth, 2 headset, 3 controller, 4 PC).
    mark: u8,
    /// Its ring's share, 0-100.
    share: u8,
    name: [u8; 32],
    len: u8,
    note: rp_app::Text<24>,
    on: bool,
    /// A tap does this (nothing: only shown).
    ask: Option<Ask>,
    /// A tap opens Bluetooth's page (nothing paired yet).
    pair: bool,
}

impl Thing {
    fn new(mark: u8, name: &[u8], note: &[&[u8]]) -> Self {
        let mut t = Self {
            mark,
            share: 0,
            name: [0; 32],
            len: name.len().min(32) as u8,
            note: rp_app::Text::of(&[]),
            on: false,
            ask: None,
            pair: false,
        };
        t.name[..usize::from(t.len)].copy_from_slice(&name[..usize::from(t.len)]);
        for n in note {
            t.note.push(n);
        }
        t
    }
}

/// A Wi-Fi signal's share of its ring: full at -50 dBm, none at -95, where
/// 802.11b's slowest rate ends.
fn wifi_share(dbm: i8) -> u8 {
    ((i32::from(dbm) + 95) * 100 / 45).clamp(2, 100) as u8
}

/// A signal's share as a word.
const fn strength(share: u8) -> &'static [u8] {
    match share {
        60.. => b", strong",
        40..=59 => b", fair",
        _ => b", weak",
    }
}

impl Shell {
    /// The wells' fonts and the X51v's picture the image unpacked at start.
    pub fn set_radio_art(&mut self, art: Art) {
        self.radio_map.art = art;
    }

    /// Whether the map is down.
    #[must_use]
    pub const fn radio_map_open(&self) -> bool {
        self.radio_map.open
    }

    /// The bar's Bluetooth mark, where it was last drawn (empty: not shown).
    pub(crate) fn radio_key_at(&self) -> Rect {
        self.radio_map.key.get()
    }

    /// Whether `font` is the map's marks, no letters.
    pub(crate) fn is_radio_art(&self, font: &Font) -> bool {
        self.radio_map.art.0.iter().any(|f| core::ptr::eq(*f, font))
    }

    /// The bar's Bluetooth mark drawn with its left edge at `x` (`None`:
    /// off, no mark): its key round it, lit while the map is down.
    pub(crate) fn radio_key_drawn(&self, f: &mut Frame, x: Option<u16>) {
        let key = x.map_or(Rect::default(), |x| {
            Rect::new(x - 5, 3, super::marks::RUNE_W + 10, 30)
        });
        self.radio_map.key.set(key);
        if self.radio_map.open && key.w > 0 {
            self.segment(f, key, true);
        }
    }

    /// The map down or up (what was open under it shut, as the volume's).
    pub fn set_radio_map(&mut self, open: bool) {
        if open == self.radio_map.open {
            return;
        }
        if open {
            self.set_volume_open(false);
            self.set_shade(false);
            self.set_menu(false);
            self.place_menu = false;
            self.weather_menu = false;
            self.look_sheet = false;
            self.time_pick = None;
            self.set_focus(None);
        }
        let key = self.radio_map.key.get();
        let m = &mut self.radio_map;
        (m.open, m.down, m.focus, m.keyed) = (open, None, 1, false);
        if key.w > 0 {
            m.at = key.x + key.w / 2;
        }
        self.dirty(Rect::new(0, 0, W, super::H));
    }

    /// Opened by the D-pad: its ring shown at once.
    pub(crate) fn radio_map_by_key(&mut self) {
        self.set_radio_map(true);
        self.radio_map.keyed = true;
    }

    /// The radios, a device or the dock changed: the map drawn again.
    pub(crate) fn radio_map_changed(&mut self) {
        if self.radio_map.open {
            self.dirty(AREA);
        }
    }

    /// The PC's name, or none (R1225).
    pub fn set_radio_pc(&mut self, name: rp_app::Text<24>) {
        if name != self.radio_map.pc {
            self.radio_map.pc = name;
            self.radio_map_changed();
        }
    }

    /// A note's part for the map: the joined network's signal.
    pub(crate) fn radio_map_note(&mut self, n: Note) {
        match n {
            Note::WifiInfo(i) if i.dbm != 0 => self.radio_map.dbm = Some(i.dbm),
            Note::WifiLeft | Note::Radios { wifi: false, .. } => self.radio_map.dbm = None,
            _ => {}
        }
        self.radio_map_changed();
    }

    /// Wi-Fi as the map shows it.
    fn wifi_thing(&self) -> Thing {
        match self.radios.wifi {
            WifiNow::Joined { name, len, .. } => {
                let share = self.radio_map.dbm.map(wifi_share);
                let word = share.map_or(&b", joined"[..], strength);
                let name = &name[..usize::from(len).min(32)];
                let mut t = Thing::new(0, name, &[b"Wi-Fi", word]);
                (t.on, t.share) = (true, share.unwrap_or(100));
                t.ask = Some(Ask::WifiLeave);
                t
            }
            WifiNow::Looking => {
                let mut t = Thing::new(0, b"Wi-Fi", &[b"Tap to connect"]);
                t.ask = Some(Ask::WifiJoin);
                t
            }
            WifiNow::Off => {
                let mut t = Thing::new(0, b"Wi-Fi", &[b"Tap to turn on"]);
                t.ask = Some(Ask::WifiPower(true));
                t
            }
        }
    }

    /// The paired headset (`head`) or the first other device paired: a
    /// connected one before one that is not.
    fn device_thing(&self, head: bool) -> Thing {
        let up = !matches!(self.radios.bt, BtNow::Off);
        let mut best: Option<Thing> = None;
        for d in self.devices.iter().flatten() {
            let Note::Found {
                id,
                name,
                len,
                kind,
                connected,
                ..
            } = *d
            else {
                continue;
            };
            let on = connected && up;
            if (kind == Kind::Headset) != head || best.as_ref().is_some_and(|b| b.on || !on) {
                continue;
            }
            let (mark, word): (u8, &[u8]) = match kind {
                Kind::Headset => (2, b"Headset"),
                Kind::Controller => (3, b"Controller"),
                Kind::Keyboard => (1, b"Keyboard"),
                Kind::Mouse => (1, b"Mouse"),
                Kind::Other => (1, b"Bluetooth"),
            };
            let name = match &name[..usize::from(len).min(32)] {
                [] => word,
                n => n,
            };
            let mut t = if on {
                let signal = self.bt_signal;
                let mut t = Thing::new(mark, name, &[word, signal.map_or(&b""[..], strength)]);
                t.share = signal.unwrap_or(100);
                t.ask = Some(Ask::Disconnect(id));
                t
            } else if self.radio_busy == Some(Busy::Connect(id)) && self.notice().is_some() {
                Thing::new(mark, name, &[b"Connecting..."])
            } else {
                let mut t = Thing::new(mark, name, &[b"Tap to connect"]);
                t.ask = Some(Ask::Connect(id));
                t
            };
            t.on = on;
            best = Some(t);
        }
        best.unwrap_or_else(|| {
            let mut t = if head {
                Thing::new(2, b"Headset", &[b"Tap to pair"])
            } else {
                Thing::new(1, b"New device", &[b"Tap to pair"])
            };
            t.pair = true;
            t
        })
    }

    /// What is at well `i`.
    fn thing(&self, i: u8) -> Thing {
        match i {
            0 => self.wifi_thing(),
            2 => {
                // (on its power: `dock` stays set once the PC has answered)
                let on = self.battery.map_or(self.dock, |b| b.docked);
                let pc = self.radio_map.pc;
                let note: &[u8] = match (on, pc.is_empty()) {
                    (false, _) => b"Not connected",
                    (true, true) => b"Connected",
                    (true, false) => pc.get(),
                };
                let mut t = Thing::new(4, b"The dock", &[note]);
                (t.on, t.share) = (on, if on { 100 } else { 0 });
                t
            }
            _ => self.device_thing(i == 1),
        }
    }

    fn radio_part(&self, x: u16, y: u16) -> Part {
        let key = self.radio_map.key.get();
        if key.w > 0 && key_hit(key).contains_point(x, y) {
            return Part::Key;
        }
        if !CARD.contains_point(x, y) {
            return Part::Outside;
        }
        (0..4)
            .map(|i| (well_hit(i), Part::Well(i as u8)))
            .chain([
                (switch_hit(WIFI, 60), Part::WifiSwitch),
                (switch_hit(BT, 94), Part::BtSwitch),
                (SETTINGS, Part::Settings),
            ])
            .find(|(r, _)| r.contains_point(x, y))
            .map_or(Part::Card, |(_, p)| p)
    }

    fn radio_press(&mut self, p: Part) -> Action {
        match p {
            Part::Well(i) => {
                let t = self.thing(i);
                if t.pair {
                    self.set_radio_map(false);
                    return self.open_place(rp_app::system::Place::Bluetooth);
                }
                if let Some(a) = t.ask {
                    self.queue_radio(a);
                }
            }
            Part::WifiSwitch => {
                let on = !matches!(self.radios.wifi, WifiNow::Off);
                self.queue_radio(Ask::WifiPower(!on));
            }
            Part::BtSwitch => {
                let on = !matches!(self.radios.bt, BtNow::Off);
                self.queue_radio(Ask::Power(!on));
            }
            Part::Settings => {
                self.set_radio_map(false);
                return self.open_place(rp_app::system::Place::Bluetooth);
            }
            Part::Key | Part::Outside => self.set_radio_map(false),
            Part::Card => {}
        }
        self.radio_map_changed();
        Action::Redraw
    }

    /// A touch or key for the map: a tap on the bar's Bluetooth mark while
    /// it is up, all of them while it is down (a tap outside closes it and
    /// does nothing else). `None`: not the map's.
    pub(crate) fn radio_map_input(&mut self, e: Input) -> Option<Action> {
        if !self.radio_map.open {
            let key = self.radio_map.key.get();
            let hit = key_hit(key);
            return match e {
                Input::PenDown { x, y }
                    if key.w > 0 && !self.volume_open() && hit.contains_point(x, y) =>
                {
                    self.radio_map.down = Some(Part::Key);
                    Some(Action::Nothing)
                }
                Input::PenMove { .. } if self.radio_map.down.is_some() => Some(Action::Nothing),
                Input::PenUp { x, y } if self.radio_map.down.take().is_some() => {
                    if hit.contains_point(x, y) {
                        self.set_radio_map(true);
                    }
                    Some(Action::Redraw)
                }
                _ => None,
            };
        }
        match e {
            Input::PenDown { x, y } => {
                self.radio_map.down = Some(self.radio_part(x, y));
                self.radio_map.keyed = false;
                self.dirty(AREA);
            }
            Input::PenUp { x, y } => {
                self.dirty(AREA);
                if let Some(p) = self.radio_map.down.take()
                    && self.radio_part(x, y) == p
                {
                    return Some(self.radio_press(p));
                }
            }
            Input::Key(k) => {
                self.dirty(AREA);
                let first = !core::mem::replace(&mut self.radio_map.keyed, true);
                let at = usize::from(self.radio_map.focus) % STOPS.len();
                let (part, [up, down, left, right]) = STOPS[at];
                match k {
                    // (after the pen, the first key only shows the ring)
                    Key::Up | Key::Down | Key::Left | Key::Right if first => {}
                    // Up from the top row closes, as the volume's sheet.
                    Key::Up if usize::from(up) == at => self.set_radio_map(false),
                    Key::Up => self.radio_map.focus = up,
                    Key::Down => self.radio_map.focus = down,
                    Key::Left => self.radio_map.focus = left,
                    Key::Right => self.radio_map.focus = right,
                    Key::Enter => return Some(self.radio_press(part)),
                    // Home and the program buttons close it and go on.
                    Key::Home | Key::Calendar | Key::Contacts | Key::Record => {
                        self.set_radio_map(false);
                        return None;
                    }
                    _ => {}
                }
            }
            _ => return Some(Action::Nothing),
        }
        Some(Action::Redraw)
    }

    /// The map over the screen.
    pub(crate) fn radio_map_scene(&self, f: &mut Frame) {
        if !self.radio_map.open {
            return;
        }
        let (fonts, look) = (self.program_fonts(), self.program_look());
        let cx = &self.program_ctx(&fonts, &look);
        let c = CARD;
        // its soft shadow, then glass dark enough for words over any page
        for k in 1..=5u16 {
            f.push(Cmd::Tint {
                r: Rect::new(c.x - k, c.y, c.w + 2 * k, c.h + 2 * k),
                color: keep(0x0C00_0000),
            });
        }
        f.push(Cmd::Tint {
            r: rp_draw::ground(c, look.panel),
            color: alpha(kit::GLASS, 0xF4),
        });
        kit::panel(f, cx, c);
        // (opened with no mark on the bar: it points at nothing)
        for k in 0..if self.radio_map.at == 0 { 0 } else { 8u16 } {
            f.push(Cmd::Tint {
                r: Rect::new(self.radio_map.at - k, c.y - 8 + k, 2 * k + 1, 1),
                color: alpha(TEXT, 0xA0),
            });
        }
        let things: [Thing; 4] = core::array::from_fn(|i| self.thing(i as u8));
        let p = if self.light() { &LIGHT } else { &DARK };
        for (i, t) in things.iter().enumerate() {
            way(f, i, t.on, p.lit);
        }
        let (art, pda) = self.radio_map.art;
        f.push(Cmd::Image {
            x: MID.0 - 42,
            y: MID.1 - 72,
            img: pda,
        });
        for (i, t) in things.iter().enumerate() {
            let held = self.radio_map.down == Some(Part::Well(i as u8));
            well(f, art, WELLS[i], t, held && (t.ask.is_some() || t.pair), p);
            let (x, y) = WELLS[i];
            let ink = |on| if on { TEXT } else { DIM };
            let name = &t.name[..usize::from(t.len)];
            centered(f, x, y + 62, fonts.ui, ink(t.on), name);
            let quiet = t.on || (t.ask.is_none() && !t.pair);
            let color = if quiet { DIM } else { AMBER };
            centered(f, x, y + 82, fonts.label, color, t.note.get());
        }
        f.push(Cmd::Tint {
            r: Rect::new(c.x + 14, FOOT - 10, c.w - 28, 1),
            color: alpha(TEXT, 0x30),
        });
        let (wifi, bt) = (
            !matches!(self.radios.wifi, WifiNow::Off),
            !matches!(self.radios.bt, BtNow::Off),
        );
        kit::text(f, c.x + 16, FOOT + 28, fonts.ui, TEXT, b"Wi-Fi");
        switch(f, cx, WIFI, wifi);
        kit::text(f, c.x + 150, FOOT + 28, fonts.ui, TEXT, b"Bluetooth");
        switch(f, cx, BT, bt);
        let held = self.radio_map.down == Some(Part::Settings);
        kit::gel(f, cx, SETTINGS, b"SETTINGS", held);
        if self.radio_map.keyed {
            let r = match STOPS[usize::from(self.radio_map.focus) % STOPS.len()].0 {
                Part::Well(i) => well_hit(usize::from(i)),
                Part::WifiSwitch => WIFI,
                Part::BtSwitch => BT,
                _ => SETTINGS,
            };
            kit::focus_ring(f, r);
        }
    }
}

/// The bar's key widened to a thumb's target, short of the speaker's.
fn key_hit(key: Rect) -> Rect {
    Rect::new(key.x, 0, key.w + 4, 36)
}

/// `s` centered about `x`, cut to a well's words.
fn centered(f: &mut Frame, x: u16, y: u16, font: &'static Font, color: Argb, s: &[u8]) {
    let w = font.width(s).min(144);
    kit::fitted(f, x - w / 2, y, font, color, s, 146);
}

/// The way from the X51v's side to well `i`: out, then up or down, then on.
fn way(f: &mut Frame, i: usize, on: bool, lit: Argb) {
    let ((nx, ny), (mx, my)) = (WELLS[i], MID);
    let left = i.is_multiple_of(2);
    let (a, b) = if left {
        (nx + 40, mx - 42)
    } else {
        (mx + 42, nx - 40)
    };
    let elbow = u16::midpoint(a, b);
    let ty = if ny < my { my - 34 } else { my + 30 };
    let (near, far) = if left {
        ((elbow, b), (a, elbow))
    } else {
        ((a, elbow), (elbow, b))
    };
    let parts = [
        Rect::new(far.0, ny, far.1 - far.0 + 2, 2),
        Rect::new(elbow, ny.min(ty), 2, ny.abs_diff(ty)),
        Rect::new(near.0, ty, near.1 - near.0 + 2, 2),
    ];
    for r in parts {
        if on {
            for (d, al) in [(3u16, 0x28), (1, 0x60)] {
                f.push(Cmd::Tint {
                    r: Rect::new(r.x - d, r.y - d, r.w + 2 * d, r.h + 2 * d),
                    color: alpha(lit, al),
                });
            }
        }
        f.push(Cmd::Tint {
            r,
            color: if on { lit } else { alpha(TEXT, 0x50) },
        });
    }
}

/// A thing's glass well about (`x`, `y`), its ring lit to its share.
fn well(
    f: &mut Frame,
    [art, ring]: [&'static Font; 2],
    at: (u16, u16),
    t: &Thing,
    held: bool,
    p: &Paints,
) {
    let mut put = |font, color, words: &[u8]| f.text(at.0, at.1, font, color, words);
    put(art, p.glass, &[DISC]);
    if t.on != held {
        put(art, p.glow, &[GLOW]);
    }
    put(art, p.off, &[RING]);
    let share = usize::from(t.share.min(100));
    if share > 0 {
        let (tens, over) = (share / 10, share % 10);
        let mut parts = [0u8; 19];
        for (k, c) in (0u8..).zip(&mut parts[..tens + over]) {
            let k = usize::from(k);
            *c = if k < tens {
                TENTH + k as u8
            } else {
                Font::SHAPES + (tens * 9 + k - tens) as u8
            };
        }
        let (tenths, single) = parts[..tens + over].split_at(tens);
        put(art, p.lit, tenths);
        put(ring, p.lit, single);
    }
    put(art, p.shine, &[SHINE]);
    put(art, if t.on { p.lit } else { p.idle }, &[MARK + t.mark]);
}

/// A switch: a glass track, the knob at its lit end.
fn switch(f: &mut Frame, cx: &rp_app::Ctx, r: Rect, on: bool) {
    kit::key(f, cx, r, if on { KeyState::On } else { KeyState::Rest });
    let x = if on { r.x + r.w - 27 } else { r.x + 3 };
    let knob = Rect::new(x, r.y + 3, 24, r.h - 6);
    kit::round_rect(f, cx, knob, keep(0xFFF4_F7FA));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An app up, the headset paired and not connected, the radios on.
    fn with_a_headset() -> Shell {
        let mut s = crate::tests::contacts_shell();
        s.set_radios(rp_app::radio::Now {
            wifi: WifiNow::Looking,
            bt: BtNow::On,
        });
        let mut name = [0; 32];
        name[..3].copy_from_slice(b"A50");
        s.radio_note(Note::Found {
            id: 0x80,
            name,
            len: 3,
            kind: Kind::Headset,
            paired: true,
            connected: false,
        });
        crate::tests::drawn(&mut s);
        s
    }

    /// R843: a tap on the bar's Bluetooth mark opens it over an app, the
    /// headset is one tap from connected, a tap outside closes it, and
    /// nothing of the app under it is pressed.
    #[test]
    fn the_map_opens_from_the_bar_and_connects_the_headset_in_one_tap() {
        use crate::tests::{drawn, tap};
        let mut s = with_a_headset();
        let key = s.radio_key_at();
        assert!(key.w > 0, "no mark on the bar");
        tap(&mut s, key);
        assert!(s.radio_map_open());
        assert!(!drawn(&mut s).overflowed());
        tap(&mut s, well_hit(1));
        assert_eq!(s.take_radio_ask(), Some(Ask::Connect(0x80)));
        assert_eq!(s.take_radio_ask(), None);
        assert!(s.radio_map_open(), "it stays to show what came of it");
        tap(&mut s, Rect::new(200, 560, 20, 20));
        assert!(!s.radio_map_open());
        // (off: no mark, so no key left where it was)
        s.set_radios(rp_app::radio::Now::OFF);
        drawn(&mut s);
        assert_eq!(s.radio_key_at().w, 0);
    }

    /// R843 by the D-pad: every stop is reached, Enter does what a tap
    /// does, and Up from the top row closes it.
    #[test]
    fn the_map_is_the_d_pads_too() {
        let mut s = with_a_headset();
        s.radio_map_by_key();
        assert_eq!(s.radio_map.focus, 1);
        let mut seen = 1 << s.radio_map.focus;
        for k in [Key::Down, Key::Down, Key::Left, Key::Left, Key::Up] {
            s.input(Input::Key(k));
            seen |= 1 << s.radio_map.focus;
        }
        assert_eq!(seen, 0b11_1111, "a stop the D-pad can't reach");
        s.input(Input::Key(Key::Enter));
        assert_eq!(s.take_radio_ask(), Some(Ask::WifiJoin));
        s.input(Input::Key(Key::Up));
        assert!(!s.radio_map_open());
    }

    #[test]
    fn the_targets_lie_inside_the_card_and_apart() {
        let all = [
            well_hit(0),
            well_hit(1),
            well_hit(2),
            well_hit(3),
            switch_hit(WIFI, 60),
            switch_hit(BT, 94),
            SETTINGS,
        ];
        for (i, a) in all.iter().enumerate() {
            assert_eq!(a.intersect(&CARD), *a, "target {i} inside the card");
            for b in &all[i + 1..] {
                assert!(a.intersect(b).is_empty(), "{a:?} and {b:?} apart");
            }
        }
    }

    /// The ten tenths are the ring, each of its pixels in one of them, and
    /// the nine parts that light singly in a tenth are inside it.
    #[test]
    fn the_ring_s_parts_make_the_whole_ring_once() {
        let ([well, single], _) = start_art();
        assert!(well.glyphs.len() + single.glyphs.len() == GLYPHS);
        let add = |sum: &mut [u32], g: &Glyph| {
            let w = usize::from(g.w);
            for (i, &c) in g.cover.iter().enumerate() {
                let x = i32::from(g.left) + 40 + (i % w) as i32;
                let y = 40 - i32::from(g.top) + (i / w) as i32;
                sum[(y * 80 + x) as usize] += u32::from(c);
            }
        };
        let mut all = [0u32; 80 * 80];
        for k in 0..10u8 {
            let (mut tenth, mut nine) = ([0u32; 80 * 80], [0u32; 80 * 80]);
            add(&mut tenth, well.glyph(TENTH + k).unwrap());
            for j in 0..9 {
                add(&mut nine, single.glyph(Font::SHAPES + k * 9 + j).unwrap());
            }
            assert!(nine.iter().any(|&v| v > 0));
            for ((a, t), n) in all.iter_mut().zip(tenth).zip(nine) {
                assert!(n <= t, "a part outside its tenth {k}");
                *a += t;
            }
        }
        let ring = well.glyph(RING).unwrap();
        for (a, &b) in all.iter().zip(ring.cover) {
            assert_eq!(*a, u32::from(b));
        }
    }

    /// R1225: the dock's word is the PC's name, "Connected" with a
    /// LegacySync that doesn't say it, and never a name out of the dock.
    #[test]
    fn the_dock_names_the_pc_while_docked() {
        let mut s = with_a_headset();
        s.set_radio_map(true);
        s.battery = None;
        for (dock, name, note) in [
            (true, &b""[..], &b"Connected"[..]),
            (true, b"DESKTOP-PC", b"DESKTOP-PC"),
            (false, b"DESKTOP-PC", b"Not connected"),
        ] {
            s.dock = dock;
            s.set_radio_pc(rp_app::Text::of(name));
            assert_eq!(s.thing(2).note.get(), note);
        }
    }

    #[test]
    fn a_signal_is_its_share_and_word() {
        assert_eq!(wifi_share(-57), 84);
        assert_eq!((wifi_share(-20), wifi_share(-120)), (100, 2));
        assert_eq!(strength(84), b", strong");
        assert_eq!(strength(20), b", weak");
    }
}
