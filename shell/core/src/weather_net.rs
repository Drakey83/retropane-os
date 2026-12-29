//! What the Weather app asks the network for, and what it does with the
//! answers (docs/design/weather-settings-build.md "The dock link, version
//! 2"). The shell only names what it wants; the device's loop sends the
//! line over the dock's USB serial port and hands the answer back
//! ([`Shell::next_ask`], [`Shell::net_answer`]). One question at a time;
//! each kind is wanted at most once (a bit), so repeated taps never queue
//! duplicates. The device names *what* it wants, never an address: the
//! relay maps each kind to a fixed URL (security.md: a cable peer can't
//! make the PC fetch anything else).
//!
//! The same asks will go over TLS from the device itself once it is live
//! (quality audit C95); only the transport changes, every reader stays.

use rp_app::Program as _;
use rp_weather::Line;

use rp_weather::settings::{Provider, Station};
use rp_weather::store;

use super::{Rect, Screen, Shell, W};

/// What can be asked, highest priority first.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ask {
    /// The stored settings (once, at start).
    Load,
    /// Keep the settings.
    Save,
    /// A place search for the typed text.
    Find,
    /// The dock PC's place.
    Here,
    /// The dock PC's clipboard.
    Clip,
    /// The forecast for the place shown, from the provider.
    Forecast,
    /// The Tempest station's readings.
    Tempest,
    /// The station's last day, for its charts (N3).
    History,
    /// The weather alerts in force for the place shown.
    Alerts,
    /// The radar's frames (their times).
    Frames,
    /// A radar tile: the map's or a rain frame's ([`Question::tile`]).
    Tile,
    /// A piece of the default icon pack's file from an offset (an image
    /// with no card: option C, docs/design/weather-rule0.md); the device
    /// keeps the answer, the shell only asks.
    Pack,
    /// The open app program's question ([`rp_app::NetAsk`]).
    Program,
    /// The open program's map (prog_map.rs): the radar's `LAYERS` for its
    /// place, after the program's own questions' turn.
    ProgMap,
    /// LegacySync's address, once each time the dock's PC is there: the
    /// organizer is kept the same by air from then on with no app ever
    /// opened (R826).
    Hub,
}

/// The device's copy of the place's radar map (R184 step 3, sheet
/// docs/research/sheets/r184-radar-map-card.md).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum CardMap {
    /// The device hasn't said yet.
    Unknown,
    /// On its card (its CRC-32): the rain is asked at once, the map
    /// checked with the relay once the rain is in.
    Kept(u32),
    /// Kept and checked (the relay's answer: the same, or a new map the
    /// device took).
    Checked,
    /// Not on the card: the dock's.
    Absent,
}

const ORDER: [Ask; 14] = [
    Ask::Load,
    Ask::Save,
    Ask::Find,
    Ask::Here,
    Ask::Clip,
    Ask::Forecast,
    Ask::Pack,
    Ask::Tempest,
    Ask::History,
    Ask::Alerts,
    Ask::Frames,
    Ask::Tile,
    Ask::ProgMap,
    Ask::Hub,
];

pub(crate) const fn bit(a: Ask) -> u16 {
    1 << a as u8
}

/// The open program's question as sent: its line and its `PUT` body's
/// length (kept to send again, [`Shell::net_retry`]).
#[derive(Clone, Copy)]
pub(crate) struct Held {
    line: [u8; 96],
    n: usize,
    stream: usize,
}

/// A question ready to send: the line (ending in a newline) and, for
/// Save, the record that follows it.
pub struct Question {
    /// What it is.
    pub ask: Ask,
    line: [u8; 96],
    n: usize,
    /// Save's record.
    pub body: Option<[u8; store::LEN]>,
    /// A tile's place: the rain frame (`None`: the map), the tile's index
    /// in the view's 3 x 3 grid, and the view.
    pub tile: Option<(Option<u8>, u8, rp_weather::tiles::View)>,
    /// The bytes of the open program's body that follow the line (a
    /// `PUT`), sent a piece at a time from [`Shell::program_body`].
    pub stream: usize,
}

/// Whether forecast and station answers are read (R427). rp-today's look
/// check build (`RP_TODAY_LOOK_CHECK`, a test image only) leaves the
/// forecast parsers out: it judges the looks' colours and chrome, which the
/// built-in stand-in forecast shows just as well, and the parsers' ~10 KB
/// was what kept the build over the loader's 928 KiB image area. Every
/// other build, and the shipped OS, reads them.
const NET_FORECAST: bool = option_env!("RP_TODAY_LOOK_CHECK").is_none();

/// Whether `c`, past ASCII, may be part of a place's name: not a control or
/// a sign (Latin-1's, the punctuation and symbol blocks, private use,
/// pictures). The relay has Unicode's own tables and checks each again; the
/// same tables here would take 2.8 KB for this one question.
const fn letter(c: char) -> bool {
    !matches!(c,
        '\0'..='\u{A9}' | '\u{AB}'..='\u{B4}' | '\u{B6}'..='\u{B9}' | '\u{BB}'..='\u{BF}'
        | '\u{D7}' | '\u{F7}' | '\u{2000}'..='\u{2BFF}' | '\u{3000}'..='\u{3004}'
        | '\u{3008}'..='\u{3020}' | '\u{E000}'..='\u{F8FF}' | '\u{FE00}'..='\u{FE6F}'
        | '\u{FF00}'..='\u{FF0F}' | '\u{1F000}'..='\u{1FAFF}' | '\u{E0000}'..)
}

impl Question {
    /// The line to send.
    #[must_use]
    pub fn line(&self) -> &[u8] {
        &self.line[..self.n]
    }

    /// The line as a log may show it: the first two words (a key after
    /// them is never logged).
    #[must_use]
    pub fn logged(&self) -> &[u8] {
        let l = self.line();
        let mut spaces = 0;
        let end = l
            .iter()
            .position(|&c| {
                spaces += usize::from(c == b' ');
                spaces == 2 && matches!(self.ask, Ask::Tempest | Ask::History)
                    || spaces == 2 && l.starts_with(b"RPNET TEMPEST")
            })
            .unwrap_or(l.len());
        &l[..end]
    }

    fn push(&mut self, b: &[u8]) {
        for &c in b {
            if self.n < self.line.len() - 1 {
                self.line[self.n] = c;
                self.n += 1;
            }
        }
    }

    /// Typed words (UTF-8: a program's argument, a place to find) onto the
    /// line: ASCII letters, digits
    /// and ` -',.#/` as they are; a letter of any other script (Zürich,
    /// Málaga, Kraków, 東京) as its UTF-8 bytes in `%XX`, whole or not at all,
    /// room for the line's end kept; anything else left out. The relay
    /// decodes them and checks them as letters again (R382: only ASCII
    /// went, so "Zürich" was asked as "Zrich": the international rule).
    fn push_arg(&mut self, arg: &[u8]) {
        const HEX: &[u8; 16] = b"0123456789ABCDEF";
        for chunk in arg.utf8_chunks() {
            for ch in chunk.valid().chars() {
                let room = self.line.len() - 2 - self.n;
                if ch.is_ascii() {
                    let c = ch as u8;
                    if (c.is_ascii_alphanumeric() || b" -',.#/".contains(&c)) && room >= 1 {
                        self.push(&[c]);
                    }
                } else if letter(ch) {
                    let mut b = [0u8; 4];
                    let bytes = ch.encode_utf8(&mut b).as_bytes();
                    if room < 3 * bytes.len() {
                        return;
                    }
                    for &x in bytes {
                        self.push(&[b'%', HEX[usize::from(x >> 4)], HEX[usize::from(x & 15)]]);
                    }
                }
            }
        }
    }
}

/// `v` thousandths of a degree as `-123.123`.
pub(crate) fn degrees(v: i32) -> Line {
    let a = v.unsigned_abs();
    let frac = a % 1000;
    let l = Line::new()
        .push(if v < 0 { b"-" } else { b"" })
        .num((a / 1000) as i32)
        .push(b".");
    let l = if frac < 100 { l.push(b"0") } else { l };
    let l = if frac < 10 { l.push(b"0") } else { l };
    l.num(frac as i32)
}

/// A radar view as the relay takes it: " zoom x y ox oy".
fn view_words(v: &rp_weather::tiles::View) -> Line {
    let mut l = Line::new()
        .push(b" ")
        .num(i32::from(rp_weather::tiles::ZOOM));
    for n in [v.tx as i32, v.ty as i32, v.ox as i32, v.oy as i32] {
        l = l.push(b" ").num(n);
    }
    l
}

impl Shell {
    /// Wants `a` asked (once, however often wanted).
    pub(crate) fn want(&mut self, a: Ask) {
        // The band's live line says updating while a first forecast is
        // wanted (`read_at`): it changes with the want (R469, fix the class:
        // a refresh from the band's menu marked only the page changed).
        if a == Ask::Forecast && !self.wants(a) {
            self.dirty(super::weather_app::HEAD);
        }
        self.wants |= bit(a);
    }

    /// Whether the question in flight is the open program's (its card
    /// question then waits: one program, one answer at a time).
    #[must_use]
    pub fn program_asking(&self) -> bool {
        self.asking == Some(Ask::Program)
    }

    /// Whether `a` is wanted or on its way.
    #[must_use]
    pub fn wants(&self, a: Ask) -> bool {
        self.wants & bit(a) != 0 || self.asking == Some(a)
    }

    /// The next question to send, if none is waiting for its answer.
    pub fn next_ask(&mut self) -> Option<Question> {
        if self.asking.is_some() {
            return None;
        }
        // The open program's question first: it is what the user is
        // looking at, and Weather's are refreshes behind it (it went only
        // when Weather wanted nothing, so it waited behind Weather's
        // start-up questions: R398). Turn about while both want, so a
        // program's run of questions (a file in pieces) never stops
        // Weather's for long either.
        if (self.wants == 0 || !self.prog_turn)
            && let Some(q) = self.program_question()
        {
            self.prog_turn = true;
            self.asking = Some(Ask::Program);
            return Some(q);
        }
        self.prog_turn = false;
        // The radar's questions first while it is open (run today-0055:
        // its frames waited 4.4 s behind the station's history, which
        // nothing on screen waits for).
        let radar = self.radar_up();
        let a = [Ask::Frames, Ask::Tile]
            .into_iter()
            .filter(|_| radar)
            .chain(ORDER)
            .find(|a| self.wants & bit(*a) != 0)?;
        self.wants &= !bit(a);
        let mut q = Question {
            ask: a,
            line: [0; 96],
            n: 0,
            body: None,
            tile: None,
            stream: 0,
        };
        q.push(b"RPNET ");
        match a {
            Ask::Load => q.push(b"LOAD"),
            Ask::Save => {
                q.push(b"SAVE ");
                q.push(Line::new().num(store::LEN as i32).as_bytes());
                q.body = Some(store::encode(&self.wset));
            }
            Ask::Find => {
                q.push(b"FIND ");
                // Only what a place name holds, in any letters ("Zürich"
                // was asked as "Zrich"): the relay checks again.
                q.push_arg(&self.typed[..self.typed_n]);
            }
            Ask::Here => q.push(b"HERE"),
            Ask::Hub => q.push(b"HUB "),
            Ask::Clip => q.push(b"CLIP"),
            // The program's map: the radar's layers for its place (the
            // device takes the answer as it takes the radar's map).
            Ask::ProgMap => {
                let line = self.prog_map_line()?;
                q.push(line.as_bytes());
                q.tile = Some((None, 0, self.radar_view()));
            }
            // Asked above, never wanted by a bit.
            Ask::Program => {}
            Ask::Pack => {
                q.push(b"PACK ");
                q.push(Line::new().num(self.pack_at as i32).as_bytes());
            }
            Ask::Forecast => {
                let p = self.wset.place();
                let provider = self.provider_here();
                q.push(match provider {
                    Provider::OpenMeteo => b"OPENMETEO ",
                    Provider::Nws => b"NWS ",
                    Provider::MetNo => b"METNO ",
                    Provider::Tempest => b"TEMPEST",
                });
                if provider == Provider::Tempest {
                    self.push_key(&mut q);
                } else {
                    q.push(degrees(p.lat).as_bytes());
                    q.push(b" ");
                    q.push(degrees(p.lon).as_bytes());
                    // P7 point 3: the kept answer's time, so the dock asks
                    // its provider "changed since?" and may answer SAME.
                    if let Some(m) = self.modified.and_then(|m| u32::try_from(m).ok())
                        && self.kept_for == Some((provider, p.lat, p.lon))
                    {
                        q.push(b" ");
                        q.push(Line::new().wide(m).as_bytes());
                    }
                }
            }
            Ask::Tempest => {
                q.push(b"TEMPEST");
                self.push_key(&mut q);
            }
            Ask::History => {
                q.push(b"HISTORY");
                self.push_key(&mut q);
            }
            // The view goes with it: the relay picks the rain's source by
            // whose radars cover it (R159).
            Ask::Frames => {
                q.push(b"FRAMES");
                q.push(view_words(&self.radar_view()).as_bytes());
            }
            Ask::Alerts => {
                let p = self.wset.place();
                q.push(b"ALERTS ");
                q.push(degrees(p.lat).as_bytes());
                q.push(b" ");
                q.push(degrees(p.lon).as_bytes());
            }
            // The map first when the card hasn't it: one layered map of
            // the whole view, drawn by the relay for the place (R184; it
            // took nine OpenStreetMap tiles, recoloured on the device).
            // Kept on the card (R184 step 3): asked last, with the kept
            // file's CRC-32, the relay answering nothing when its map is
            // the same.
            Ask::Tile if self.map_from_dock() || self.map_to_check().is_some() => {
                let v = self.radar_view();
                let p = self.wset.place();
                q.push(b"LAYERS ");
                q.push(degrees(p.lat).as_bytes());
                q.push(b" ");
                q.push(degrees(p.lon).as_bytes());
                q.push(
                    Line::new()
                        .push(b" ")
                        .num(i32::from(rp_weather::tiles::ZOOM))
                        .as_bytes(),
                );
                if let (false, Some(crc)) = (self.map_from_dock(), self.map_to_check()) {
                    const HEX: &[u8; 16] = b"0123456789abcdef";
                    q.push(b" ");
                    for i in 0..8 {
                        q.push(&[HEX[(crc >> (28 - 4 * i)) as usize & 15]]);
                    }
                }
                self.asked_map = true;
                q.tile = Some((None, 0, v));
            }
            // Then the rain, the newest frame missing first, a frame an
            // answer: the relay stitches its nine tiles to the view and
            // sends it as RPRN (R184 step 2, rp_weather::rprn; nine tile
            // asks a frame took ~2.3 s in run today-0055).
            Ask::Tile => {
                let v = self.radar_view();
                let (f, _) = self.radar_tile?;
                self.asked_map = false;
                q.push(Line::new().push(b"RAIN ").num(i32::from(f)).as_bytes());
                q.push(view_words(&v).as_bytes());
                q.tile = Some((Some(f), 0, v));
            }
        }
        q.push(b"\n");
        q.line[q.n] = 0;
        self.asking = Some(a);
        Some(q)
    }

    /// The open program's question: the one held (sent before and not
    /// answered, or asked while there was no link), else its next.
    fn program_question(&mut self) -> Option<Question> {
        let h = match self.prog_held {
            Some(h) => h,
            None => {
                let h = self.take_program_ask()?;
                self.prog_held = Some(h);
                h
            }
        };
        Some(Question {
            ask: Ask::Program,
            line: h.line,
            n: h.n,
            body: None,
            tile: None,
            stream: h.stream,
        })
    }

    /// The open program's next question, as the relay reads it.
    fn take_program_ask(&mut self) -> Option<Held> {
        let ask = self
            .program
            .borrow_mut()
            .as_mut()
            .and_then(|p| p.net_ask())?;
        // the program's text checked once, here at the boundary
        let ask = rp_app::NetAsk {
            what: ask.what,
            arg: ask.arg.sane(),
        };
        let mut q = Question {
            ask: Ask::Program,
            line: [0; 96],
            n: 0,
            body: None,
            tile: None,
            // `PUT <length> <name>`: the program's body follows the line
            // ([`Shell::program_body`]). `COVER <length>` too (R749): the
            // artist and album whose cover is asked for, of any script
            // and length.
            stream: if ask.what == b"PUT" || ask.what == b"COVER" {
                ask.arg
                    .get()
                    .split(|&c| c == b' ')
                    .next()
                    .and_then(|w| core::str::from_utf8(w).ok()?.parse().ok())
                    .unwrap_or(0)
            } else {
                0
            },
        };
        q.push(b"RPNET ");
        // Its name and argument as the relay checks them: letters (of any
        // script), digits, a few signs.
        q.push(ask.what);
        q.push(b" ");
        q.push_arg(ask.arg.get());
        // The line's end, as every question has: without it the relay read
        // no line until Weather's next question ended it, and refused the
        // two run together (the load of 2026-11-15: "ASKED ADDR", "REFUSED
        // 400 not an address"; no address, money rate or calendar was ever
        // answered on the X51v).
        q.push(
            b"
",
        );
        Some(Held {
            line: q.line,
            n: q.n,
            stream: q.stream,
        })
    }

    /// The link to the PC is up (`true`) or has been down a while: the
    /// device's loop says so each pass. Down, the open program's first
    /// question of the outage is answered no connection at once (the
    /// contact's map said for good with no link, R398) and its later ones
    /// are held for the link; up again, the next outage tells it again.
    pub fn net_link(&mut self, up: bool) {
        if up {
            // (a search the OS held goes to the relay now)
            (self.offline_told, self.cover_os) = (false, false);
            // R1053 (today-0265: 1,705 asks in 16 s at start): only once
            // the organizer is read, as the answer is kept in it. Asked
            // before, each answer was thrown away and asked for again at
            // once, the dock's one link taken from the forecast and covers
            if !self.hub_asked && self.pim().is_some_and(|s| s.loaded()) {
                self.hub_asked = true;
                self.want(Ask::Hub);
            }
            return;
        }
        self.hub_asked = false;
        self.prog_map_no_relay();
        if self.offline_told || self.asking.is_some() {
            return;
        }
        if self.prog_held.is_none() {
            self.prog_held = self.take_program_ask();
        }
        // R1040 (2026-12-24: the album stuff should work): a cover's
        // search is the OS's own to answer ([`Self::cover_wanted`])
        if self
            .prog_held
            .as_ref()
            .is_some_and(|h| h.line.starts_with(b"RPNET COVER "))
        {
            self.cover_os = true;
            return;
        }
        if self.prog_held.take().is_some() {
            self.offline_told = true;
            self.program_net(false, rp_app::NO_LINK);
        }
    }

    /// R1040: the cover search held for the OS's own finder, with no relay:
    /// its words' length (the artist and the album, a line each, read with
    /// [`Shell::program_body`]).
    #[must_use]
    pub fn cover_wanted(&self) -> Option<usize> {
        self.prog_held
            .as_ref()
            .filter(|h| self.cover_os && h.line.starts_with(b"RPNET COVER "))
            .map(|h| h.stream)
    }

    /// R1040: the OS's finder's answer to [`Self::cover_wanted`]'s search:
    /// the cover's JPEG, or why there is none (said as the relay says it).
    pub fn cover_found(&mut self, jpeg: Result<&[u8], &[u8]>) {
        if self.cover_wanted().is_none() {
            return;
        }
        (self.prog_held, self.cover_os) = (None, false);
        match jpeg {
            Ok(b) => self.program_net(true, b),
            Err(why) => self.program_net(false, why),
        }
    }

    /// Wants the default icon pack's file from byte `off` (the device
    /// keeps the answer).
    pub fn want_pack(&mut self, off: u32) {
        self.pack_at = off.min(i32::MAX as u32);
        self.want(Ask::Pack);
    }

    /// The settings the PC left on the card at the load (`RPSET`, the
    /// relay's own record): applied at start, before any picture is made,
    /// so the chosen icon pack and place show from the first frame (the
    /// relay's answer comes ~15 s in, and Today's pictures were made twice:
    /// the run, 2026-10-31). A damaged record gives the defaults; the
    /// relay's LOAD later says the same or newer.
    pub fn settings_from_card(&mut self, body: &[u8]) {
        let key = self.wset.tempest_key;
        self.wset = store::decode(body, key);
        self.apply_settings();
        self.dirty(Rect::new(0, 0, W, super::H));
    }

    /// The question in flight wasn't heard (the port closed under it):
    /// wanted again, nothing else changes.
    pub fn net_retry(&mut self) {
        // A program's question stays held, sent again as it was; a bit
        // for it was never cleared (it is in no order of Weather's), so
        // no program asked again for the rest of the run (R398).
        if let Some(a) = self.asking.take()
            && a != Ask::Program
        {
            self.want(a);
        }
    }

    /// The station key typed on the device, after a space
    /// (2026-10-31): the dev relay makes the one call with it and
    /// keeps nothing (quality audit C95); the device's log never
    /// prints it ([`Question::logged`]).
    fn push_key(&self, q: &mut Question) {
        if self.wset.tempest_key.is_set() {
            q.push(b" ");
            q.push(self.wset.tempest_key.expose());
        }
    }

    /// The answer to the question in flight: `ok` with its body, or not
    /// (the relay's error, or no answer in time: the question is wanted
    /// again only if it still matters, by the next refresh or tap).
    pub fn net_answer(&mut self, ok: bool, body: &[u8]) {
        let Some(a) = self.asking.take() else { return };
        if a == Ask::Forecast {
            // Its answer ends "updating" either way (see `want`).
            self.dirty(super::weather_app::HEAD);
        }
        if a == Ask::Program {
            self.prog_held = None;
            self.program_net(ok, body);
            return;
        }
        self.dock = ok || self.dock;
        if !ok {
            match a {
                Ask::Find => {
                    self.find_status = "No answer: is cargo xtask net running?";
                    self.dirty_matches();
                }
                // Windows' location off, or no fix yet (a desktop without
                // Wi-Fi positioning, 2026-10-31): searching still works.
                Ask::Here => {
                    self.find_status = "Your PC doesn't know its place; search instead";
                    self.dirty_matches();
                }
                Ask::Clip => self.show_notice("Nothing to paste"),
                Ask::Forecast => self.forecast_missed(),
                Ask::Tempest => self.station_live = false,
                // No stored settings: the defaults' forecast.
                Ask::Load => self.want_forecast(),
                Ask::Save => {}
                Ask::Frames => {
                    self.radar_for = None;
                    if !self.radar_offline {
                        self.radar_offline = true;
                        self.dirty(super::weather_app::PAGE);
                    }
                }
                // None (outside the US, or no answer): none shown.
                Ask::Alerts => {
                    self.n_alerts = 0;
                    self.dirty(super::weather_app::HEAD);
                }
                Ask::Tile => self.tile_failed(),
                Ask::ProgMap => self.prog_map_failed(),
                // A program's answer never reaches here (`program_net`).
                Ask::Pack | Ask::History | Ask::Program | Ask::Hub => {}
            }
            return;
        }
        match a {
            Ask::Load => {
                let key = self.wset.tempest_key;
                self.wset = store::decode(body, key);
                self.apply_settings();
                self.want_forecast();
                self.dirty(Rect::new(0, 0, W, super::H));
            }
            // The device unpacked the program's map and gave it to
            // `prog_map_layers` before it answered.
            Ask::Save | Ask::Pack | Ask::Program | Ask::ProgMap => {}
            Ask::Hub => self.hub_answer(body),
            Ask::Find | Ask::Here => {
                // Straight into the list kept (a copy on the stack was most
                // of a 4.5 KB frame, the P6 stack rule).
                let n = rp_weather::open_meteo::found(body, &mut self.found);
                self.n_found = n as u8;
                if a == Ask::Here && n > 0 && self.screen == Screen::AddPlace {
                    // The PC's place: kept at once (what the tap asked for).
                    return self.add_found(0);
                }
                self.find_status = if n == 0 { "Nothing found" } else { "" };
                self.dirty_matches();
            }
            Ask::Clip => {
                if self.screen == Screen::KeyEntry {
                    // The key out of whatever was copied (the clipboard
                    // held 96 characters around a 36-character token,
                    // 2026-10-31): the longest run of letters, digits
                    // and dashes, 8 to 64 long.
                    match key_in(body) {
                        Some(k) => {
                            self.forget_typed();
                            self.type_bytes(k);
                            self.field_changed();
                        }
                        None => self.show_notice("No key copied"),
                    }
                } else if self.prog_field.is_some() {
                    self.pc_clip_typed(body);
                    self.restate();
                } else if self.field_screen() {
                    // A place: the first line.
                    let line = body
                        .split(|b| *b == b'\n' || *b == b'\r')
                        .find(|l| !l.is_empty())
                        .unwrap_or(b"");
                    self.type_bytes(line);
                    self.field_changed();
                }
            }
            Ask::Forecast => self.forecast_answer(body),
            Ask::Alerts => {
                self.n_alerts =
                    rp_weather::alerts::from_nws(body, &mut self.alerts, &mut self.alert_text)
                        as u8;
                self.dirty(super::weather_app::HEAD);
            }
            Ask::Frames => self.frames_answer(body),
            // The device placed the tile; the next one.
            Ask::Tile => self.tile_done(),
            Ask::Tempest => self.tempest_answer(body),
            Ask::History => self.history_answer(body),
        }
    }

    /// LegacySync's address kept where Music keeps it, if it is another:
    /// an address and nothing else (the PC's answer is not trusted more than
    /// any other).
    fn hub_answer(&mut self, body: &[u8]) {
        const NAME: &[u8] = b"Music link";
        let mut was = [0u8; 200];
        let http = body.starts_with(b"http://") || body.starts_with(b"https://");
        if !http || body.len() >= was.len() || body.iter().any(|b| !b.is_ascii_graphic()) {
            return;
        }
        let Some(store) = self.pim().filter(|s| s.loaded()) else {
            // (the organizer let go since it was asked: asked once more
            // when it is read again, [`Self::net_link`])
            self.hub_asked = false;
            return;
        };
        let kept = rp_app::menu::load_from(store, NAME, &mut was);
        if !kept || was[..body.len()] != *body || was[body.len()] != 0 {
            let _ = rp_app::menu::save_to(store, NAME, body);
        }
    }

    /// The station's last day (as [`Self::forecast_answer`]): the chart
    /// open shows it.
    #[inline(never)]
    fn history_answer(&mut self, body: &[u8]) {
        let h = self
            .history
            .get_or_insert(rp_weather::tempest::History::EMPTY);
        if rp_weather::tempest::history_into(body, h) {
            self.history_at = self.now;
            self.restate();
        }
    }

    /// A forecast's answer. Each answer that builds a forecast is a
    /// function of its own (`inline(never)`): inlined, their forecasts on
    /// the stack were added up in `net_answer`'s frame (4.5 KB, over the P6
    /// rule's 4 KB).
    #[inline(never)]
    fn forecast_answer(&mut self, body: &[u8]) {
        if !NET_FORECAST {
            return;
        }
        // P7 point 3: the provider said the kept answer: no parse,
        // nothing redrawn.
        if let Some(rest) = body.strip_prefix(b"SAME") {
            self.same_answer(rest);
            self.want_station(self.provider_here());
            return;
        }
        let place = self.wset.place().name;
        let provider = self.provider_here();
        let f = match provider {
            // MET Norway's and NWS's answers come in Open-Meteo's shape:
            // the dock translates them (R143), so one reader serves all.
            Provider::OpenMeteo | Provider::MetNo | Provider::Nws => {
                rp_weather::open_meteo::forecast(body, &self.wx, place)
            }
            Provider::Tempest => {
                self.adopt_station(body);
                rp_weather::tempest::from_tempest(body, &self.wx, self.wset.place().name)
            }
        };
        if let Some(f) = f {
            self.set_forecast(f);
            self.fetched_at = Some(self.now);
            self.came_at = Some(self.now);
            self.keep_answer(provider, body);
            self.say_stand_in();
            // The alerts for the place, with each forecast.
            self.want(Ask::Alerts);
        }
        self.want_station(provider);
    }

    /// `SAME <expires>` (P7 point 3): the forecast shown, if it is still
    /// the place's and provider's, stands as just come, good until the
    /// provider's new `Expires` (Unix seconds; `-` when it gave none). The
    /// card's copy keeps its old time: the next start asks again, and the
    /// answer is this same few bytes.
    fn same_answer(&mut self, rest: &[u8]) {
        let p = self.wset.place();
        if self.kept_for != Some((self.provider_here(), p.lat, p.lon)) {
            return;
        }
        self.fetched_at = Some(self.now);
        self.came_at = Some(self.now);
        self.good_until = None;
        // " <digits>"; '-' (no Expires given) or anything else: none.
        // Unix seconds fit 32 bits unsigned until 2106: no 64-bit math.
        let mut u: u32 = 0;
        for &c in rest.get(1..).unwrap_or_default() {
            let d = c.wrapping_sub(b'0');
            match u.checked_mul(10).and_then(|x| x.checked_add(u32::from(d))) {
                Some(x) if d < 10 => u = x,
                _ => {
                    u = 0;
                    break;
                }
            }
        }
        let u = i64::from(u);
        if let Some(utc) = self.utc_now()
            && u > utc
        {
            let left = (u - utc).min(HOLD_MAX_S) * 1000;
            self.good_until = Some(self.now.wrapping_add(left as u32));
        }
        self.push_log(b"net: SAME (the kept forecast not changed since it came)\n");
        self.want(Ask::Alerts);
    }

    /// The station's reading over the forecast, at its own place.
    fn want_station(&mut self, provider: Provider) {
        if self.wset.station == Station::Tempest
            && provider != Provider::Tempest
            && (self.at_station() || !self.station_known())
        {
            self.want(Ask::Tempest);
        }
    }

    /// The PC's clock in UTC (R155): Unix seconds at 0 ms, given by the
    /// image when its clock is the PC's (`RPTIM`). Never given from the
    /// build's time: a kept forecast's age is not judged by a guess.
    pub fn set_clock_utc(&mut self, at_zero: i64) {
        self.utc_at_zero = Some(at_zero);
    }

    /// Now in Unix seconds, if the clock is the PC's.
    fn utc_now(&self) -> Option<i64> {
        Some(self.utc_at_zero? + i64::from(self.now / 1000))
    }

    /// A forecast answer that parsed: whose it is, until when its provider
    /// says it holds, and (with the PC's clock, at most
    /// [`rp_weather::fcard::MAX`] bytes) its header for the image to keep
    /// with the body on the card.
    fn keep_answer(&mut self, provider: Provider, body: &[u8]) {
        let p = self.wset.place();
        self.kept_for = Some((provider, p.lat, p.lon));
        self.modified = rp_weather::open_meteo::modified(body);
        self.good_until = None;
        self.to_keep = None;
        let Some(utc) = self.utc_now() else {
            return;
        };
        // Only Open-Meteo says it, in the body; never believed past
        // HOLD_MAX_S (a clock or slot gone wrong can't hold a forecast).
        let until = match provider {
            Provider::OpenMeteo | Provider::MetNo | Provider::Nws => {
                rp_weather::open_meteo::good_until(body)
            }
            _ => None,
        }
        .map_or(utc, |g| g.clamp(utc, utc + HOLD_MAX_S));
        if until > utc {
            self.good_until = Some(self.now.wrapping_add(((until - utc) * 1000) as u32));
        }
        if body.len() <= rp_weather::fcard::MAX {
            let h = rp_weather::fcard::Head {
                provider,
                lat: p.lat,
                lon: p.lon,
                at: utc,
                good_until: until,
                len: 0,
                crc: 0,
            };
            self.to_keep = Some(rp_weather::fcard::head(h, body));
        }
    }

    /// The header to write before the answer just given to
    /// [`Self::net_answer`] (the same bytes), once: the forecast kept on the
    /// card (R155, [`rp_weather::fcard`]).
    pub fn take_forecast_to_keep(&mut self) -> Option<[u8; rp_weather::fcard::HEAD]> {
        self.to_keep.take()
    }

    /// The forecast kept on the card (`file`: [`rp_weather::fcard`]'s
    /// header, then the provider's answer), read at start after the
    /// settings: shown when it is the place's and provider's, through the
    /// network's own checked parser, with its age when the clock is the
    /// PC's. Its header, or why it isn't used.
    ///
    /// # Errors
    /// Another place's or provider's, damaged, or not readable.
    pub fn forecast_from_card(
        &mut self,
        file: &[u8],
    ) -> Result<rp_weather::fcard::Head, &'static str> {
        use rp_weather::fcard::{Error, check};
        if !NET_FORECAST {
            return Err("no forecast reader in this build");
        }
        let p = self.wset.place();
        let provider = self.provider_here();
        let (h, body) = check(file, provider, p.lat, p.lon).map_err(|e| match e {
            Error::Key => "another place's or provider's",
            Error::Header => "its header damaged",
            Error::Body => "its forecast damaged",
        })?;
        let f = match provider {
            Provider::OpenMeteo | Provider::MetNo | Provider::Nws => {
                rp_weather::open_meteo::forecast(body, &self.wx, p.name)
            }
            Provider::Tempest => rp_weather::tempest::from_tempest(body, &self.wx, p.name),
        }
        .ok_or("not readable")?;
        self.set_forecast(f);
        self.kept_for = Some((provider, p.lat, p.lon));
        self.modified = rp_weather::open_meteo::modified(body);
        self.good_until = None;
        // Its age by the PC's clock; with a clock behind the file, or none,
        // it is shown but asked for again.
        self.fetched_at = None;
        self.came_at = None;
        if let Some(utc) = self.utc_now()
            && utc >= h.at
        {
            let age_ms = (utc - h.at)
                .saturating_mul(1000)
                .min(i64::from(u32::MAX / 2));
            self.fetched_at = Some(self.now.wrapping_sub(age_ms as u32));
            self.came_at = self.fetched_at;
            if h.good_until > utc {
                let left = (h.good_until - utc).min(HOLD_MAX_S) * 1000;
                self.good_until = Some(self.now.wrapping_add(left as u32));
            }
        }
        // The station's own answer also carries its instruments: the
        // Station key with them at once, their age the answer's
        // (2026-12-19: a start inside the refresh window read the forecast
        // back and never the instruments, and asked the station nothing).
        if provider == Provider::Tempest
            && let Some(n) = rp_weather::tempest::station_now(body)
        {
            self.station = Some(n);
            self.station_at = self.fetched_at.unwrap_or(self.now);
        }
        Ok(h)
    }

    /// The forecast shown is the place's and provider's and inside its
    /// refresh window (the setting; with, its provider's good until):
    /// nothing to ask.
    fn forecast_fresh(&self) -> bool {
        let p = self.wset.place();
        if self.kept_for != Some((self.provider_here(), p.lat, p.lon)) {
            return false;
        }
        let Some(at) = self.came_at else {
            return false;
        };
        let every = u32::from(self.wset.refresh_minutes()) * 60_000;
        if every > 0 {
            self.now.wrapping_sub(at) < every
        } else {
            self.good_until
                .is_some_and(|g| (self.now.wrapping_sub(g) as i32) < 0)
        }
    }

    /// The forecast the settings' place needs (the relay's LOAD, or none
    /// stored): asked, unless the one shown is fresh (R155: a start inside
    /// the refresh window asks only the alerts and the station).
    fn want_forecast(&mut self) {
        if !self.forecast_fresh() {
            self.want(Ask::Forecast);
            return;
        }
        let age = self
            .came_at
            .map_or(0, |at| self.now.wrapping_sub(at) / 60_000);
        self.push_log(b"forecast: the kept one is fresh, not asked (");
        self.push_log(Line::new().num(age as i32).as_bytes());
        self.push_log(b" min old)\n");
        self.want(Ask::Alerts);
        let provider = self.provider_here();
        if provider == Provider::Tempest && self.wset.station == Station::Tempest {
            // (the forecast is the station's own, not asked: its
            // instruments asked live, the kept ones as old as the file)
            self.want(Ask::Tempest);
        } else {
            self.want_station(provider);
        }
    }

    /// The station's answer (as [`Self::forecast_answer`]).
    #[inline(never)]
    fn tempest_answer(&mut self, body: &[u8]) {
        if !NET_FORECAST {
            return;
        }
        self.adopt_station(body);
        // The station's reading is "now" at its place (another place may
        // have been picked meanwhile); the forecast stays.
        if self.station_known() && !self.at_station() {
            return;
        }
        if let Some(t) = rp_weather::tempest::from_tempest(body, &self.wx, self.wx.place) {
            let mut f = self.wx;
            f.now = t.now;
            self.set_forecast(f);
            self.station_live = true;
        }
    }

    /// The station's place, the first time it answers: kept, shown and
    /// made home, and its forecast asked for (2026-10-31).
    fn adopt_station(&mut self, body: &[u8]) {
        // The instruments, every answer: the Station button and screen.
        if let Some(n) = rp_weather::tempest::station_now(body) {
            let first = self.station.is_none();
            if first && super::chart::CHARTS {
                self.want(Ask::History);
            }
            self.station = Some(n);
            self.station_at = self.now;
            self.restate();
        }
        // Its place is added and made home once, when it first connects:
        // after that, picking another place keeps it (today-0036: every
        // answer made the station current again, so Seattle never stayed).
        let station_area = rp_weather::Name::new(rp_weather::settings::STATION_AREA);
        if self.station_live || self.station_known() {
            return;
        }
        let Some((name, lat, lon)) = rp_weather::tempest::station_place(body) else {
            return;
        };
        let p = rp_weather::settings::Place {
            name,
            area: station_area,
            lat,
            lon,
        };
        let was = self.wset.current;
        if self.wset.add_place(p)
            && (self.wset.current != was || self.wset.home != self.wset.current)
        {
            self.wset.home = self.wset.current;
            self.station_live = true;
            self.apply_settings();
            self.want(Ask::Save);
            self.want(Ask::Forecast);
        }
    }

    /// Whether the place shown is the connected station's.
    pub(crate) fn at_station(&self) -> bool {
        self.wset.place().area.as_bytes() == rp_weather::settings::STATION_AREA.as_bytes()
    }

    /// Whether the station's place is among the places (it is added when
    /// the station first answers; until then its answers are asked for
    /// wherever the place shown is, to learn where it is).
    fn station_known(&self) -> bool {
        let area = rp_weather::settings::STATION_AREA.as_bytes();
        self.wset.places().iter().any(|q| q.area.as_bytes() == area)
    }

    /// Where the place shown's forecast comes from: the station's own
    /// forecast only at the station's place, the internet provider (Open-
    /// Meteo) for every other (2026-10-31: Seattle picked from the menu
    /// still showed the station's weather).
    fn provider_chosen(&self) -> Provider {
        match self.wset.provider {
            Provider::Tempest if self.station_known() && !self.at_station() => Provider::OpenMeteo,
            p => p,
        }
    }

    /// [`Self::provider_chosen`], or Open-Meteo while it stands in.
    pub(crate) fn provider_here(&self) -> Provider {
        if self.stood_in() {
            Provider::OpenMeteo
        } else {
            self.provider_chosen()
        }
    }

    /// Open-Meteo stands in for the forecast chosen, at this place.
    pub(crate) fn stood_in(&self) -> bool {
        let at = self.wset.place();
        self.stand_in.is_some_and(|(p, lat, lon, _)| {
            (p, lat, lon) == (self.provider_chosen(), at.lat, at.lon)
        })
    }

    /// The forecast chosen, for the PC's pictures.
    #[cfg(not(target_os = "none"))]
    pub fn choose_forecast(&mut self, p: Provider) {
        self.wset.provider = p;
        self.want(Ask::Forecast);
    }

    /// A forecast that didn't come. MET Norway's or the US weather
    /// service's (not reached, or no contact for MET Norway in the relay, or
    /// a place it doesn't cover): Open-Meteo's is asked for in its place, and
    /// said once it comes ([`Self::say_stand_in`]). Neither came: the one
    /// chosen is asked first again next time.
    fn forecast_missed(&mut self) {
        let p = self.provider_chosen();
        let stood = self.stood_in();
        self.stand_in = None;
        if !stood && matches!(p, Provider::MetNo | Provider::Nws) {
            let at = self.wset.place();
            self.stand_in = Some((p, at.lat, at.lon, false));
            self.want(Ask::Forecast);
        }
    }

    /// Whose forecast this is, said once when it isn't the one chosen's.
    fn say_stand_in(&mut self) {
        if !self.stood_in() {
            return;
        }
        if let Some((p, _, _, said @ false)) = &mut self.stand_in {
            *said = true;
            let what = if *p == Provider::Nws {
                "Open-Meteo: the NWS didn't answer"
            } else {
                "Open-Meteo: MET Norway didn't answer"
            };
            self.show_notice(what);
        }
    }

    /// The rain's frame list ("t1 t2... tn", oldest first; the last
    /// [`rp_weather::radar::PAST`] kept), "MRMS" before it when it is the US weather
    /// service's (R159), else RainViewer's. P7, by key: a refresh for the same place
    /// keeps the map and every frame whose time it still lists (RainViewer adds one every
    /// ten minutes: 9 tiles asked, not 117); the device moves its kept frames to their
    /// new places ([`Self::take_radar_moves`]).
    #[inline(never)]
    pub(crate) fn frames_answer(&mut self, body: &[u8]) {
        use rp_weather::radar::PAST;
        self.radar_offline = false;
        // (a frame kept from the other source is not this one's)
        let us = body.starts_with(b"MRMS ");
        let same = core::mem::replace(&mut self.radar_us, us) == us;
        let (old, old_n) = (self.radar_times, usize::from(self.radar_n));
        let mut times = [0u32; PAST];
        let mut n = 0;
        for t in body.split(|c| *c == b' ').filter(|t| !t.is_empty()) {
            let Some(v) = core::str::from_utf8(t)
                .ok()
                .and_then(|t| t.trim().parse::<u32>().ok())
            else {
                continue;
            };
            // The newest kept when the list runs long.
            if n == PAST {
                times.copy_within(1.., 0);
                n -= 1;
            }
            times[n] = v;
            n += 1;
        }
        let shown =
            (usize::from(self.radar_frame) < old_n).then(|| old[usize::from(self.radar_frame)]);
        self.radar_times = times;
        self.radar_n = n as u8;
        let mut moves = [u8::MAX; PAST];
        let mut have = 0u16;
        if core::mem::take(&mut self.radar_refresh) && self.radar_map && same {
            for (i, m) in moves.iter_mut().enumerate().take(n) {
                if let Some(j) = (0..old_n).find(|&j| old[j] == times[i])
                    && self.radar_have & 1 << j != 0
                {
                    *m = j as u8;
                    have |= 1 << i;
                }
            }
        }
        self.radar_moves = (have != 0).then_some(moves);
        self.radar_have = have;
        self.radar_lost = 0;
        self.radar_retried = 0;
        // The frame shown stays the same picture if it was kept, else the
        // newest kept (the newest, when none is).
        self.radar_frame = shown
            .and_then(|t| times[..n].iter().position(|&x| x == t))
            .filter(|&i| have & 1 << i != 0)
            .or_else(|| (0..n).rev().find(|&i| have & 1 << i != 0))
            .unwrap_or(n.saturating_sub(1)) as u8;
        self.radar_tile = None;
        self.next_radar_frame();
        self.dirty(super::weather_app::PAGE);
    }

    /// Asks for the next frame's tiles, the newest missing first; the
    /// loop starts once none is.
    pub(crate) fn next_radar_frame(&mut self) {
        let done = self.radar_have | self.radar_lost | !self.radar_wanted();
        let missing = (0..self.radar_n).rev().find(|&f| done & 1 << f == 0);
        self.radar_tile = missing.map(|f| (f, 0));
        if self.map_from_dock() || self.radar_tile.is_some() || self.map_to_check().is_some() {
            self.want(Ask::Tile);
        }
    }

    /// The map is the dock's to send: not in, and not on the device's card
    /// (or the device hasn't said, R184 step 3: the device looks in the
    /// pass Radar opens, before the frame list can answer).
    fn map_from_dock(&self) -> bool {
        !self.radar_map && matches!(self.radar_card, CardMap::Unknown | CardMap::Absent)
    }

    /// The kept map's CRC-32 to check with the relay, once every rain
    /// frame is in or lost (the rain first: nothing on screen waits for
    /// the check).
    fn map_to_check(&self) -> Option<u32> {
        match self.radar_card {
            CardMap::Kept(crc) if self.radar_tile.is_none() && self.radar_n > 0 => Some(crc),
            _ => None,
        }
    }

    /// The map or a rain frame answered (or the map not): on to the next.
    fn tile_done(&mut self) {
        if core::mem::take(&mut self.asked_map) {
            if matches!(self.radar_card, CardMap::Kept(_)) {
                // The kept map checked: the same (an empty answer), or the
                // relay's new one, which the device took.
                self.radar_card = CardMap::Checked;
            } else if !self.radar_map {
                self.radar_map = true;
                let p = self.wset.place();
                self.radar_map_for = Some((p.lat, p.lon));
                self.dirty(Rect::new(0, 0, W, super::H));
            }
        } else if let Some((f, _)) = self.radar_tile {
            // A rain frame's PNG in: the timeline's marks may change (the
            // device marks the bands it draws over the map itself).
            self.radar_have |= 1 << f;
            self.restate();
        }
        self.next_radar_frame();
    }

    /// The place whose radar map the device should look for on its card
    /// (R184 step 3): Radar open on a place whose map isn't in and that
    /// the device hasn't answered for. Answered with
    /// [`Self::radar_map_card`] in the same pass.
    #[must_use]
    pub fn radar_map_wanted(&self) -> Option<rp_weather::mapcard::Key> {
        let p = self.wset.place();
        (self.radar_up()
            && self.radar_for == Some((p.lat, p.lon))
            && !self.radar_map
            && self.radar_card == CardMap::Unknown)
            .then(|| self.radar_key())
    }

    /// The place whose map the device may make ready before Radar is opened
    /// (R1198): Weather up on another of its pages, no map of the place in,
    /// no program's map wanted. Asks nothing of the dock.
    #[must_use]
    pub fn radar_ahead(&self) -> Option<rp_weather::mapcard::Key> {
        let p = self.wset.place();
        let has = self.radar_map && self.radar_map_for == Some((p.lat, p.lon));
        (self.screen == Screen::Weather
            && self.tab != super::weather_app::RADAR
            && !has
            && self.prog_map_key().is_none())
        .then(|| self.radar_key())
    }

    /// Whether Radar asked for the place's map and was told it is on the
    /// card: it waits for [`Self::radar_map_in`].
    #[must_use]
    pub fn radar_told(&self) -> bool {
        matches!(self.radar_card, CardMap::Kept(_)) && !self.radar_map
    }

    /// The radar map's key for the place shown (its place and zoom).
    #[must_use]
    pub fn radar_key(&self) -> rp_weather::mapcard::Key {
        let p = self.wset.place();
        rp_weather::mapcard::Key {
            lat: p.lat,
            lon: p.lon,
            zoom: rp_weather::tiles::ZOOM,
        }
    }

    /// The device's answer for [`Self::radar_map_wanted`]: the kept map's
    /// CRC-32 (it reads and unpacks it, then [`Self::radar_map_in`]), or
    /// `None` (not on its card, or not readable: the dock sends it).
    pub fn radar_map_card(&mut self, crc: Option<u32>) {
        self.radar_card = crc.map_or(CardMap::Absent, CardMap::Kept);
        if self.radar_card == CardMap::Absent && self.radar_n > 0 && !self.radar_map {
            self.want(Ask::Tile);
        }
    }

    /// The device has the place's map from its card (or its RAM): shown.
    pub fn radar_map_in(&mut self) {
        let p = self.wset.place();
        self.radar_map = true;
        self.radar_map_for = Some((p.lat, p.lon));
        self.dirty(Rect::new(0, 0, W, super::H));
    }

    /// The newest rain frame's time (Unix seconds; 0 before the list):
    /// when a kept map was written, for the card's cap.
    #[must_use]
    pub fn radar_newest(&self) -> u32 {
        self.radar_n
            .checked_sub(1)
            .map_or(0, |i| self.radar_times[usize::from(i)])
    }

    /// The saved places (thousandths of a degree): their kept maps stay.
    pub fn saved_places(&self) -> impl Iterator<Item = (i32, i32)> + '_ {
        self.wset.places[..usize::from(self.wset.n_places)]
            .iter()
            .map(|p| (p.lat, p.lon))
    }

    /// A frame refused or unanswered: asked again, once; refused again, the frame is lost (a stub on the
    /// timeline, skipped by the loop), never shown as dry (run today-0054:
    /// the relay refused frames 10-12 and the newest showed no rain).
    fn tile_failed(&mut self) {
        let Some((f, _)) = self.radar_tile.filter(|_| !self.asked_map) else {
            // The map refused: from the dock, the page goes on without it
            // (dark water, never another place's); the check of a kept one,
            // the kept one stays.
            self.tile_done();
            return;
        };
        if self.radar_retried & 1 << f == 0 {
            self.radar_retried |= 1 << f;
            self.want(Ask::Tile);
            return;
        }
        self.radar_lost |= 1 << f;
        self.dirty(super::weather_app::PAGE);
        self.next_radar_frame();
    }

    /// The frames the device has composed and can show (a bit each): the
    /// loop waits until every frame in is ready.
    pub fn set_radar_ready(&mut self, ready: u16) {
        if ready != self.radar_ready {
            self.radar_ready = ready;
            self.dirty(super::weather_app::TIME_PANEL);
        }
    }

    /// Frames in and ready to show (a bit each).
    pub(crate) fn radar_shown_ready(&self) -> u16 {
        self.radar_have & self.radar_ready
    }

    /// Whether the device can hold every frame in composed at once (false:
    /// heavy rain, more bands than its room; R1009). Full, the loop no
    /// longer waits for every frame composed: each is composed as the loop
    /// comes to it, a frame passed giving way.
    pub fn set_radar_full(&mut self, full: bool) {
        if full != self.radar_full {
            self.radar_full = full;
            self.dirty(super::weather_app::TIME_PANEL);
        }
    }

    /// Frames counted in on the timeline: those ready to show, or, with the
    /// device full, every frame in (each composed as the loop comes to it).
    pub(crate) fn radar_counted(&self) -> u16 {
        if self.radar_full {
            self.radar_have
        } else {
            self.radar_shown_ready()
        }
    }

    /// The loop's state for the device's log (R1009: a heavy-rain loop
    /// showed one frame for 40 s with every frame composed, and nothing
    /// said why): whether it waits, and why it may, packed so a change is
    /// seen at a glance: the frames in, ready and lost (13 bits each), then
    /// full, complete, playing, on the radar's tab, and the frame shown.
    #[must_use]
    pub fn radar_loop_state(&self) -> (bool, [u16; 3], [bool; 4], u8) {
        let shown = self.screen == super::Screen::Weather && self.tab == super::weather_app::RADAR;
        (
            self.radar_waiting(),
            [self.radar_have, self.radar_ready, self.radar_lost],
            [
                self.radar_full,
                self.radar_complete(),
                self.radar_play,
                shown,
            ],
            self.radar_frame,
        )
    }

    /// Whether the real radar's loop waits: frames still coming, or not yet
    /// composed while the device still has room for them all (R177; R1009:
    /// waiting for every frame composed stalled heavy rain for good).
    pub(crate) fn radar_waiting(&self) -> bool {
        self.radar_real().is_some()
            && (!self.radar_complete() || self.radar_counted() != self.radar_have())
    }

    /// The device couldn't keep or read frame `f` (the rain's store full,
    /// its answer damaged, or composing it refused): asked again once,
    /// after the frames still missing newer than it; failed again, the
    /// frame is lost (a stub on the timeline, skipped by the loop, and
    /// "RAIN UNAVAILABLE" while it is the one shown), never shown dry
    /// (audit C97; before, it was asked again for ever).
    pub fn radar_forget(&mut self, f: u8) {
        if self.radar_have & 1 << f == 0 {
            return;
        }
        self.radar_have &= !(1 << f);
        if self.radar_retried & 1 << f == 0 {
            self.radar_retried |= 1 << f;
        } else {
            self.radar_lost |= 1 << f;
        }
        if self.radar_tile.is_none() && self.radar_map {
            self.next_radar_frame();
        }
        self.dirty(super::weather_app::PAGE);
    }

    /// Whether the device has 2700G memory to compose the frame shown
    /// (audit C97): without it the radar says the rain is unavailable.
    pub fn set_radar_rain_room(&mut self, room: bool) {
        if self.radar_no_room == room {
            self.radar_no_room = !room;
            self.dirty(super::weather_app::PAGE);
        }
    }

    /// Whether the rain of the frame shown can't be shown (lost after its
    /// retry, or no memory to compose it): the radar says so (audit C97).
    pub(crate) fn radar_rain_unavailable(&self) -> bool {
        self.radar_n > 0
            && (self.radar_no_room
                || self.radar_lost & 1 << self.radar_frame != 0
                || (self.radar_lost.count_ones() == u32::from(self.radar_n)))
    }

    /// The rain frames a refresh kept, by their time (P7): for each new
    /// frame, the old frame whose pixels it is (`u8::MAX`: fetched anew).
    /// Taken once; the device moves its frames (in any order: it moves
    /// their records, not pixels).
    pub fn take_radar_moves(&mut self) -> Option<[u8; rp_weather::radar::PAST]> {
        self.radar_moves.take()
    }

    /// Whether every listed rain frame is in or lost (the loop plays only
    /// then, and once the device has every one in ready).
    #[must_use]
    pub fn radar_complete(&self) -> bool {
        self.radar_map
            && self.radar_n > 0
            && (self.radar_have | self.radar_lost).count_ones() == u32::from(self.radar_n)
    }

    /// Which rain frames are in (a bit each, oldest first).
    #[must_use]
    pub fn radar_have(&self) -> u16 {
        self.radar_have
    }

    /// The radar's view: centred on the place shown.
    #[must_use]
    pub fn radar_view(&self) -> rp_weather::tiles::View {
        let p = self.wset.place();
        rp_weather::tiles::View::centred(p.lat, p.lon)
    }

    /// The real radar for the device's backdrop: `None` until its map is
    /// in; then the rain frame shown, if complete.
    #[must_use]
    pub fn radar_real(&self) -> Option<Option<u8>> {
        self.radar_map
            .then(|| Some(self.radar_frame).filter(|f| self.radar_have & 1 << f != 0))
    }

    /// Frames on the timeline: the real ones once the map is in, else the
    /// sample's.
    pub(crate) fn radar_frames(&self) -> u8 {
        if self.radar_map && self.radar_n > 0 {
            self.radar_n
        } else {
            rp_weather::radar::FRAMES
        }
    }

    /// Whether the radar's memory may be given back (os-slim R3, R955):
    /// the radar not on screen, no program's map wanted, none of its
    /// questions asked or waiting, and its frames past their ten-minute
    /// refresh (opening it again would ask for them anyway) or `game` (a
    /// game is starting: the memory is the game's). Opened again within the
    /// ten minutes, the radar is as it was left, at once.
    #[must_use]
    pub fn radar_idle(&self, game: bool) -> bool {
        // (the widget's hour is the game's memory too)
        let shown = self.radar_tab() || self.radar_up() && !game;
        let asked = [Ask::Frames, Ask::Tile, Ask::ProgMap]
            .iter()
            .any(|&a| self.asking == Some(a));
        let stale = self.radar_for.is_none() || self.now.wrapping_sub(self.radar_asked) > 600_000;
        !shown && !asked && self.prog_map_key().is_none() && (stale || game || self.radar_by_widget)
    }

    /// The radar's memory given back ([`Self::radar_idle`]): its map, frames
    /// and marks forgotten, so the next opening starts as the first did
    /// (the map from the device's copy, the frames asked for).
    pub fn radar_released(&mut self) {
        self.radar_for = None;
        self.radar_map = false;
        self.radar_map_for = None;
        self.radar_card = CardMap::Unknown;
        self.asked_map = false;
        self.radar_n = 0;
        self.radar_frame = 0;
        self.radar_have = 0;
        self.radar_ready = 0;
        self.radar_full = false;
        self.radar_tile = None;
        self.radar_lost = 0;
        self.radar_retried = 0;
        self.radar_refresh = false;
        self.radar_moves = None;
        self.wants &= !(bit(Ask::Frames) | bit(Ask::Tile));
    }

    /// Whether radar tiles are still coming.
    pub(crate) fn radar_loading(&self) -> bool {
        self.radar_for.is_some() && (!self.radar_map || self.wants(Ask::Frames))
    }

    /// The match list's area on T2.
    fn dirty_matches(&mut self) {
        if self.screen == Screen::AddPlace {
            self.dirty(Rect::new(0, 146, W, super::keyboard::PANEL.y - 146));
        }
    }

    /// Each frame: the search when typing paused, the refresh when due.
    pub(crate) fn net_tick(&mut self) {
        self.search_due();
        // The radar open on a place it hasn't been asked for: its frames
        // (then its tiles), again every ten minutes.
        let p = self.wset.place();
        if self.radar_up()
            && (self.radar_for != Some((p.lat, p.lon))
                || (self.radar_map && self.now.wrapping_sub(self.radar_asked) > 600_000))
            && !self.wants(Ask::Frames)
            && !self.wants(Ask::Tile)
        {
            // The same place again (the ten-minute refresh): the map and
            // frames stay shown until the new list says which still hold.
            self.radar_refresh = self.radar_for == Some((p.lat, p.lon)) && self.radar_map;
            if !self.radar_refresh {
                // The map stays for the same place (a frame list refused
                // with no dock: the map from the card stays shown, R184
                // step 3); another place's goes.
                if self.radar_map_for != Some((p.lat, p.lon)) {
                    self.radar_map = false;
                    self.radar_map_for = None;
                    self.radar_card = CardMap::Unknown;
                    self.asked_map = false;
                }
                self.radar_have = 0;
                self.radar_tile = None;
                self.radar_lost = 0;
                self.radar_retried = 0;
            }
            self.radar_for = Some((p.lat, p.lon));
            self.radar_asked = self.now;
            self.want(Ask::Frames);
        }
        // Radar's page opened on what the widget fetched: the rest.
        if self.radar_tab() && core::mem::take(&mut self.radar_by_widget) && self.radar_n > 0 {
            self.next_radar_frame();
        }
        let every = u32::from(self.wset.refresh_minutes()) * 60_000;
        // At the later of the setting and the provider's good until
        // (R155: never before the answer can have changed).
        if let Some(at) = self.fetched_at
            && every > 0
            && self.now.wrapping_sub(at) >= every
            && self
                .good_until
                .is_none_or(|g| (self.now.wrapping_sub(g) as i32) >= 0)
        {
            self.fetched_at = Some(self.now);
            self.want(Ask::Forecast);
        }
    }

    /// Refresh, by the softkey or a pull past the top.
    pub(crate) fn refresh(&mut self) {
        // (the forecast chosen gets another try)
        self.stand_in = None;
        self.want(Ask::Forecast);
        self.show_notice("Refreshing");
    }
}

/// The longest a provider's "good until" is believed (s): a clock or a
/// slot gone wrong never holds a forecast longer (R155).
const HOLD_MAX_S: i64 = 3 * 3600;

/// The longest run of letters, digits and dashes in `text`, 8 to 64 long:
/// a key as services print it, out of whatever surrounds it.
fn key_in(text: &[u8]) -> Option<&[u8]> {
    text.split(|c| !(c.is_ascii_alphanumeric() || *c == b'-'))
        .filter(|t| (8..=64).contains(&t.len()))
        .max_by_key(|t| t.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_found_in_whatever_was_copied() {
        let k = b"0a1b2c3d-4e5f-6789-abcd-ef0123456789";
        let text = [
            &b"Personal access token: "[..],
            k,
            b"\r\nCreated 10/31/2026, Harborview",
        ]
        .concat();
        assert_eq!(key_in(&text), Some(&k[..]));
        assert_eq!(key_in(k), Some(&k[..]));
        assert_eq!(key_in(b"no key here"), None);
    }

    #[test]
    fn degrees_keep_their_three_places_and_sign() {
        assert_eq!(degrees(44_123).as_bytes(), b"44.123");
        assert_eq!(degrees(-89_061).as_bytes(), b"-89.061");
        assert_eq!(degrees(-5).as_bytes(), b"-0.005");
        assert_eq!(degrees(180_000).as_bytes(), b"180.000");
    }

    #[test]
    fn a_tempest_question_carries_the_key_and_its_log_never_does() {
        let q0 = |ask| Question {
            ask,
            line: [0; 96],
            n: 0,
            body: None,
            tile: None,
            stream: 0,
        };
        let mut q = q0(Ask::Tempest);
        q.push(b"RPNET TEMPEST abcd-1234\n");
        assert_eq!(q.logged(), b"RPNET TEMPEST");
        let mut f = q0(Ask::Forecast);
        f.push(b"RPNET OPENMETEO 1.000 2.000\n");
        assert_eq!(f.logged(), b"RPNET OPENMETEO 1.000 2.000\n");
    }
}
