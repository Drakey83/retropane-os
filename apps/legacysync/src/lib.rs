//! LegacySync's app on the X51v (R940; the pick A of 2026-12-25, "The
//! link"): the X51v and the PC with the way between them, what syncs and
//! what of it waits, and what the PC does for the X51v besides.
//!
//! Iterate, don't imitate (rule 0; docs/design/legacysync-app.md):
//! ActiveSync's page said "Connected" or "Not connected", never which PC,
//! which way or what was missing, and phones say "Last synced". Ours names
//! the PC, the way and the one part that is missing, and counts what waits
//! from the records' own order. It asks once as it opens and once each time
//! the OS says something changed, never by a clock.

#![no_std]
#![forbid(unsafe_code)]

use art::Art;
use rp_app::kit::{self, AMBER, DIM, DONE, TEXT};
use rp_app::menu::{self, Menu, Setting};
use rp_app::synced::{Stage, Synced};
use rp_app::system::{self, Place};
use rp_app::{Argb, Cmd, Ctx, Event, Frame, Key, MARGIN, NetAsk, Program, Rect, Reply, Text, WIDE};

pub mod art;

/// The app's tint: the lime of the identity colors, ActiveSync's green in
/// our muted set.
pub const TINT: Argb = kit::IDENTITY[2];
const NAME: &[u8] = b"LegacySync";

/// The app's settings (`menu::load`), a byte each; the OS reads the first
/// (`shell/today/src/osradio.rs`).
const SETTINGS: [Setting; 1] = [Setting {
    section: b"SYNCING",
    word: b"Sync",
    options: &[b"As things change", b"Only when I tap Sync"],
    tone: false,
}];

/// What syncs, in the records' own order of kinds.
const KINDS: [&[u8]; 4] = [b"Calendar", b"Contacts", b"Tasks", b"Notes"];

/// What the stylus and the D-pad reach.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hit {
    More,
    /// One of the four apps.
    App(u8),
    /// Spotify: Music.
    Music,
}

/// The app.
pub struct LegacySync {
    /// How it stands, as the OS last said.
    s: Synced,
    /// To be asked: how it stands, or (`true`) to sync now.
    ask: Option<bool>,
    out: bool,
    art: Art,
    hits: kit::Hits<Hit, 12>,
    focus: kit::Focus,
    /// The three-dot menu, the Settings or About page shown.
    menu: Menu,
    page: Option<menu::Pick>,
    prefs: [u8; SETTINGS.len()],
    prefs_read: bool,
    set_rows: [Rect; SETTINGS.len()],
    set_focus: Option<usize>,
}

impl Default for LegacySync {
    fn default() -> Self {
        Self::new()
    }
}

/// `n` as words' digits, 999 at most.
fn number<const N: usize>(t: &mut Text<N>, n: u16) {
    let n = n.min(999);
    let d = [n / 100, n / 10 % 10, n % 10].map(|d| b'0' + d as u8);
    let skip = usize::from(n < 100) + usize::from(n < 10);
    t.push(&d[skip..]);
}

/// The panel's words.
struct Words {
    /// The line under the title.
    live: Text<64>,
    /// Over the way, and its color.
    over: &'static [u8],
    over_c: Argb,
    /// Under the way.
    under: Text<8>,
    /// The dot, and the line beside it.
    dot: Argb,
    line: Text<64>,
}

impl LegacySync {
    /// The app, opened.
    #[must_use]
    pub fn new() -> Self {
        Self {
            s: Synced::default(),
            ask: Some(false),
            out: false,
            art: Art::new(),
            hits: kit::Hits::new(),
            focus: kit::Focus::default(),
            menu: Menu::new(),
            page: None,
            prefs: [0; SETTINGS.len()],
            prefs_read: false,
            set_rows: [Rect::new(0, 0, 0, 0); SETTINGS.len()],
            set_focus: None,
        }
    }

    /// The app as it stands once told `s` (tests, the previews).
    #[doc(hidden)]
    #[must_use]
    pub fn told(s: Synced) -> Self {
        Self {
            s,
            ask: None,
            ..Self::new()
        }
    }

    /// Straight to the settings page (Settings' YOUR APPS opened it).
    pub fn show_settings(&mut self) {
        self.show(menu::Pick::Settings);
    }

    fn show(&mut self, page: menu::Pick) {
        (self.page, self.set_focus) = (Some(page), None);
    }

    /// The PC as the page names it.
    fn pc(&self) -> &[u8] {
        match self.s.name.get() {
            // (an older LegacySync doesn't say its PC's name)
            b"" => b"Your PC",
            n => n,
        }
    }

    /// All that waits for the PC, if known.
    fn waits(&self) -> Option<u16> {
        self.s
            .waiting
            .map(|w| w.iter().fold(0u16, |a, &n| a.saturating_add(n)))
    }

    /// "3 changes kept, " and when they go.
    fn kept(&self, when: &[u8]) -> Text<64> {
        let mut t = Text::EMPTY;
        match self.waits() {
            Some(0) => {
                t.push(b"Nothing waits for your PC");
                return t;
            }
            Some(n) => {
                number(&mut t, n);
                t.push(if n == 1 { b" change" } else { b" changes" });
            }
            None => t.push(b"Changes are"),
        }
        t.push(b" kept, sent ");
        t.push(when);
        t
    }

    /// `s`, and how much waits.
    fn and_waiting(&self, s: &[u8]) -> Text<64> {
        let mut t = Text::of(s);
        if let Some(n @ 1..) = self.waits() {
            t.push(b", ");
            number(&mut t, n);
            t.push(b" waiting");
        }
        t
    }

    fn words(&self, cx: &Ctx) -> Words {
        let s = &self.s;
        let mut w = Words {
            live: Text::EMPTY,
            over: b"",
            over_c: DIM,
            under: Text::EMPTY,
            dot: AMBER,
            line: Text::EMPTY,
        };
        match s.stage {
            Stage::Dock | Stage::Home | Stage::Far => {
                w.over = match s.stage {
                    Stage::Dock => b"THE DOCK",
                    Stage::Home => b"HOME WI-FI",
                    _ => b"THE INTERNET",
                };
                w.over_c = TINT;
                w.dot = DONE;
                if s.sure {
                    // (a day old, the time would say the wrong one)
                    let at = s.at.filter(|at| at.0 == cx.now.day);
                    w.live.push(b"Up to date");
                    if let Some((_, m)) = at {
                        w.under = rp_app::clock::time(m, cx.clock12);
                        w.live.push(b", synced ");
                        w.live.push(w.under.get());
                    }
                    w.line.push(self.pc());
                    w.line.push(b" has everything");
                } else {
                    w.live.push(b"Syncing now");
                    w.line.push(b"Syncing with ");
                    w.line.push(match self.pc() {
                        b"Your PC" => b"your PC",
                        n => n,
                    });
                }
            }
            Stage::Lost => {
                w.live = self.and_waiting(b"Your PC can't be found");
                (w.over, w.over_c) = (b"PC NOT FOUND", AMBER);
                w.line = self.kept(b"when it's back");
            }
            Stage::Looking => {
                w.live = self.and_waiting(b"Looking for your PC");
                w.over = b"LOOKING";
                w.line = self.kept(b"when it's found");
            }
            Stage::Radio => {
                w.live = self.and_waiting(b"Syncs after the radio");
                w.over = b"RADIO PLAYING";
                w.line = self.kept(b"after the radio");
            }
            Stage::NoNet => {
                w.live = self.and_waiting(b"No Wi-Fi and no dock");
                (w.over, w.over_c) = (b"NOT CONNECTED", AMBER);
                w.line = self.kept(b"once connected");
            }
            Stage::Asked => {
                w.live = self.and_waiting(b"Syncs when you tap Sync");
                w.over = b"NOT CONNECTED";
                w.line = self.kept(b"when you sync");
                if self.waits() == Some(0) {
                    w.dot = DONE;
                }
            }
            Stage::NoPc => {
                w.live.push(b"No PC yet");
                w.over = b"NO PC YET";
                w.line.push(b"Put the X51v in the dock once");
            }
            Stage::Reading => {
                w.live.push(b"Reading your records");
                w.line.push(b"Reading your records");
                w.dot = DIM;
            }
        }
        w
    }

    /// Tile `k`'s word and its color.
    fn tile(&self, k: usize) -> (Text<16>, Argb) {
        let s = &self.s;
        let mut t = Text::EMPTY;
        match s.waiting {
            Some(w) if w[k] > 0 => {
                number(&mut t, w[k]);
                t.push(b" waiting");
                return (t, AMBER);
            }
            None if matches!(s.stage, Stage::NoPc | Stage::Reading) => {}
            None if s.stage.here() => t.push(b"Checking"),
            None => t.push(b"Kept"),
            Some(_) => {
                if s.stage.here() {
                    for (n, word) in [(s.came[k], &b" in"[..]), (s.went[k], &b" out"[..])] {
                        if n > 0 {
                            if !t.is_empty() {
                                t.push(b", ");
                            }
                            number(&mut t, n);
                            t.push(word);
                        }
                    }
                }
                if t.is_empty() {
                    t.push(b"Current");
                }
            }
        }
        (t, DIM)
    }

    /// The page: the two machines and the way, the four apps, the PC's
    /// services.
    fn link(&mut self, f: &mut Frame, cx: &Ctx, w: &Words) {
        let here = self.s.stage.here();
        let h = Rect::new(MARGIN, kit::CONTENT.y, WIDE, 164);
        kit::panel(f, cx, h);
        self.art.draw(f, cx, art::AXIM, h.x + 14, h.y + 12);
        self.art.pc(f, cx, here, h.x + h.w - 148 - 16, h.y + 8);
        let (x0, x1, ly) = (h.x + 108, h.x + h.w - 172, h.y + 62);
        self.way(f, cx, x0, ly, here);
        let mid = Rect::new(x0, h.y, x1 - x0, h.h);
        kit::centred(f, mid, ly - 20, cx.fonts.label, w.over_c, w.over);
        kit::centred(f, mid, ly + 32, cx.fonts.label, DIM, w.under.get());
        kit::round_rect(f, cx, Rect::new(h.x + 114, h.y + 141, 10, 10), w.dot);
        let (x, y) = (h.x + 132, h.y + 151);
        kit::fitted(f, x, y, cx.fonts.ui, TEXT, w.line.get(), h.w - 144);

        let y = h.y + h.h + 6;
        kit::section(f, cx, y, b"WHAT SYNCS", TINT);
        let tw = (WIDE - 3 * 8) / 4;
        for (k, name) in KINDS.into_iter().enumerate() {
            let r = Rect::new(MARGIN + k as u16 * (tw + 8), y + 24, tw, 94);
            kit::panel(f, cx, r);
            let x = r.x + (tw - 48) / 2;
            self.art.draw(f, cx, art::ICONS + k, x, r.y + 4);
            kit::centred(f, r, r.y + 67, cx.fonts.ui, TEXT, name);
            let (s, c) = self.tile(k);
            kit::centred(f, r, r.y + 85, cx.fonts.label, c, s.get());
            self.hits.add(r, Hit::App(k as u8));
        }
        let y = y + 24 + 94 + 6;
        kit::section(f, cx, y, b"THROUGH YOUR PC", TINT);
        let (word, c): (&[u8], _) = match self.s.stage {
            _ if here => (b"READY", DONE),
            Stage::Radio => (b"AFTER THE RADIO", DIM),
            _ => (b"NEEDS THE PC", AMBER),
        };
        let g = kit::group(f, cx, MARGIN, y + 24, WIDE, 2, 44);
        let rows: [(&[u8], &[u8]); 2] = [
            (b"Spotify", b"Plays through your PC"),
            (b"Recordings", b"Made into videos there"),
        ];
        for (k, (title, note)) in rows.into_iter().enumerate() {
            let r = kit::group_row(g, k as u16);
            self.art.draw(f, cx, art::ICONS + 4 + k, r.x + 12, r.y + 10);
            kit::row_words(f, cx, r, 44, title, note, word, c);
        }
        self.hits.add(kit::group_row(g, 0), Hit::Music);
    }

    /// The way between the two machines, its line at row `ly` from `x0` on:
    /// the lit tube, or nine dashes with round ends.
    fn way(&mut self, f: &mut Frame, cx: &Ctx, x0: u16, ly: u16, lit: bool) {
        if lit {
            let h = art::PIECES[art::WAY].1;
            self.art.draw(f, cx, art::WAY, x0, ly + 1 - h / 2);
            return;
        }
        for k in 0..9 {
            let x = x0 + 11 + k * 17;
            for r in [
                Rect::new(x + 1, ly - 1, 8, 1),
                Rect::new(x, ly, 10, 2),
                Rect::new(x + 1, ly + 2, 8, 1),
            ] {
                f.push(Cmd::Tint {
                    r,
                    color: kit::alpha(TEXT, 0x70),
                });
            }
        }
    }

    /// The Settings and About pages' events: a row's tap steps it, kept at
    /// once; Back goes to the page.
    fn settings_event(&mut self, e: Event, cx: &Ctx) -> Reply {
        let on = self.page == Some(menu::Pick::Settings);
        let (x, y) = match e {
            Event::Key(Key::SoftLeft | Key::App) => {
                self.page = None;
                return Reply::Redraw;
            }
            Event::PenDown { .. } if self.set_focus.take().is_some() => return Reply::Redraw,
            Event::PenUp { x, y } if on => (x, y),
            Event::Key(Key::Enter) if on && self.set_focus.is_some() => {
                (self.set_rows[0].x + 4, self.set_rows[0].y + 4)
            }
            Event::Key(Key::Down | Key::Up) if on => {
                self.set_focus = Some(0);
                return Reply::Redraw;
            }
            _ => return Reply::Nothing,
        };
        if menu::settings_tap(&SETTINGS, &mut self.prefs, &self.set_rows, x, y).is_none() {
            return Reply::Nothing;
        }
        let _ = menu::save(cx, NAME, &self.prefs);
        Reply::Redraw
    }

    fn act(&mut self, hit: Hit) -> Reply {
        match hit {
            Hit::More => {
                self.menu.open();
                Reply::Redraw
            }
            Hit::App(n) => Reply::Open(Place::App(n)),
            Hit::Music => Reply::Open(Place::App(system::MUSIC)),
        }
    }

    fn page_event(&mut self, e: Event) -> Reply {
        match e {
            Event::Key(Key::SoftRight) => {
                self.ask = Some(true);
                Reply::Nothing
            }
            Event::Key(Key::Enter) => {
                let at = self.focus.point();
                at.and_then(|(x, y)| self.hits.at(x, y))
                    .map_or(Reply::Nothing, |h| self.act(h))
            }
            Event::Key(k) => {
                let hits = &self.hits;
                if self.focus.step(k, hits.rects()) {
                    Reply::Redraw
                } else {
                    Reply::Nothing
                }
            }
            Event::PenDown { .. } if self.focus.rect().is_some() => {
                self.focus.clear();
                Reply::Redraw
            }
            Event::PenUp { x, y } => self
                .hits
                .at(x, y)
                .or_else(|| self.hits.near(x, y))
                .map_or(Reply::Nothing, |h| self.act(h)),
            _ => Reply::Nothing,
        }
    }
}

impl Program for LegacySync {
    fn title(&self) -> &'static str {
        "LegacySync"
    }

    fn softkeys(&self) -> (&'static str, &'static str) {
        if self.page.is_some() {
            return ("Back", "");
        }
        ("Back", "Sync")
    }

    fn accent(&self) -> Option<Argb> {
        Some(TINT)
    }

    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        if !core::mem::replace(&mut self.prefs_read, true) {
            menu::load(cx, NAME, &mut self.prefs);
        }
        self.hits.clear();
        match self.page {
            Some(menu::Pick::About) => {
                let lines: [&[u8]; 3] = [
                    b"Calendar, contacts, tasks and notes kept the same",
                    b"on the X51v and your PC, by LegacySync on the PC",
                    b"It finds the X51v in the dock, at home and away",
                ];
                return menu::about(f, cx, NAME, TINT, &lines);
            }
            Some(_) => {
                return menu::settings_page(
                    f,
                    cx,
                    NAME,
                    TINT,
                    &SETTINGS,
                    &self.prefs,
                    self.set_focus,
                    &mut self.set_rows,
                );
            }
            None => {}
        }
        let w = self.words(cx);
        kit::large_title(f, cx, kit::BAND_TOP, NAME, w.live.get(), TINT);
        self.menu.key(f, cx);
        self.hits.add(menu::MORE, Hit::More);
        self.link(f, cx, &w);
        self.focus.ring(f, self.hits.rects());
        self.menu.draw(f, cx, &[], NAME);
    }

    fn event(&mut self, e: Event, cx: &Ctx) -> Reply {
        // The OS says something changed: asked once.
        if e == Event::Tick {
            self.ask = self.ask.or(Some(false));
            return Reply::Nothing;
        }
        if self.page.is_some() {
            return self.settings_event(e, cx);
        }
        if e == Event::Key(Key::SoftLeft) && !self.menu.is_open() {
            return Reply::Close;
        }
        match self.menu.event(e) {
            menu::Answer::Not => self.page_event(e),
            menu::Answer::Nothing => Reply::Nothing,
            menu::Answer::Redraw => Reply::Redraw,
            menu::Answer::Picked(p) => {
                self.show(p);
                Reply::Redraw
            }
        }
    }

    fn reopen(&mut self, intent: u8) -> bool {
        self.ask = Some(false);
        self.out = false;
        intent == 0
    }

    fn card_ask(&mut self) -> Option<NetAsk> {
        if self.out {
            return None;
        }
        let go = self.ask.take()?;
        self.out = true;
        Some(NetAsk {
            what: b"CARDSYNC",
            arg: Text::of(if go { b"go" } else { b"" }),
        })
    }

    fn net_answer(&mut self, ok: bool, body: &[u8], _cx: &Ctx) -> Reply {
        self.out = false;
        match Synced::of(body).filter(|s| ok && *s != self.s) {
            Some(s) => {
                self.s = s;
                Reply::Redraw
            }
            None => Reply::Nothing,
        }
    }
}

#[cfg(test)]
mod tests;
