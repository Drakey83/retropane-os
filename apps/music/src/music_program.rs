//! The Music app as its own program (R763; R787c step 6: its own type, no
//! longer the ring's pages with a flag). It holds only what the app uses:
//! the card pipeline ([`Media`]: the lists, the reader, the player's link
//! and Music), the app's surface and the stroke under way; the ring's
//! seven pages are not in it at all, so neither are their code paths.

use super::cloud::{Cloud, Hub, WORDS};
use super::media::Media;
use super::music_app::{Host, Tab, Target, View};
use super::music_events::Stroke;
use super::{Air, Ask, MUSIC, TINTS, Text, VIEW, num};
use rp_app::page::Surface;
use rp_app::system::System;
use rp_app::{Argb, Ctx, Event, Frame, NetAsk, Program, Reply, radio};

/// The Music app's targets as its own program: the app's, the band's
/// three-dot key, and a Bluetooth row.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Spot {
    /// One of the app's targets.
    Music(Target),
    /// The band's three-dot key.
    Menu,
    /// A Bluetooth row (`0`: the controller, `1`: the sound).
    Ready(u8),
}

impl Host for Spot {
    fn of(t: Target) -> Self {
        Self::Music(t)
    }
    fn music(self) -> Option<Target> {
        match self {
            Self::Music(t) => Some(t),
            _ => None,
        }
    }
    const MENU: Self = Self::Menu;
    fn ready(n: u8) -> Self {
        Self::Ready(n)
    }
}

/// Every field's start, made as a value or straight into a slot.
macro_rules! music_start {
    ($($how:tt)*) => {
        rp_hal_mem::in_place!($($how)* MusicApp {
            lib: @with Media::make,
            cloud: @with Cloud::make,
            s: Surface::new(VIEW),
            stroke: None,
            air: Air::NONE,
            ms: 0,
            rolling: false,
        })
    };
}

/// The full-screen Music app.
pub struct MusicApp {
    pub(crate) lib: Media,
    /// Spotify's library, from the PC.
    pub(crate) cloud: Cloud,
    pub(crate) s: Surface<Spot, 72>,
    stroke: Option<Stroke>,
    air: Air,
    ms: u32,
    /// This tick moved the lyrics' roll and nothing else.
    rolling: bool,
}

impl MusicApp {
    /// R1014's tuner, a step at a tick (`crate::tuner`): the dial rested,
    /// the station playing let go, the page and the sleeve read over the
    /// one connection, then the station played.
    #[optimize(size)]
    #[inline(never)]
    fn tune(&mut self, cx: &Ctx) {
        use crate::Want;
        use crate::cloud::Load;
        use crate::tuner::{Station, Step};
        use crate::tuner_view::station_at;
        let ms = cx.ms;
        let m = &mut self.lib.m;
        // (R1033: turned while empty, then read: the needle back on the
        // scale)
        let n = crate::tuner_view::total(m, Some(&self.cloud), m.tune.band);
        if n > 0 {
            m.tune.needle = m.tune.needle.min(n - 1);
        }
        let mut left = false;
        if m.tune.due(ms) {
            m.tune.turned = None;
            let here =
                station_at(m, Some(&self.cloud), m.tune.band, m.tune.needle).map(|s| s.record());
            let same = here.is_some_and(|h| {
                Station::read(h.get()).url == Station::read(m.tune.tuned.get()).url
                    && m.station.is_some_and(|s| s.phase != b'f')
            });
            if !same {
                m.tune.pick = here.unwrap_or(crate::tuner::Rec::EMPTY);
                // (R1022: a station LegacySync plays is changed there, its
                // link kept: nothing to stop first)
                let on_pc = m.hub_song.get().starts_with(b"radio:");
                left = true;
                if m.station.is_some() && !on_pc {
                    m.want = Some(Want::Stop);
                    m.tune.go(Step::Stop, ms);
                } else {
                    m.tune.go(Step::Page, ms);
                    // (a card song before it: the station is up at once)
                    if m.station.is_none() && m.playing.is_none() {
                        m.station = m.next_station();
                    }
                }
            }
        }
        if left {
            self.lib.cover_yields(false);
        }
        let m = &mut self.lib.m;
        let waited = m.tune.waited(ms);
        match m.tune.step {
            Step::Idle => {}
            Step::Stop => {
                if (m.want.is_none()
                    && m.station
                        .is_none_or(|s| s.phase == b'f' || s.why == crate::shared::TUNED_NEXT))
                    || waited > 4_000
                {
                    m.tune.go(Step::Page, ms);
                }
            }
            Step::Page => {
                let band = m.tune.band;
                let needle = m.tune.needle;
                match band.list() {
                    Some(list) => {
                        let c = &mut self.cloud;
                        // (its stations: a search's genres and places
                        // follow them, no station's place on the dial)
                        let (from, n) = (c.page.from, c.page.stations());
                        let read = c.list == list && c.load == Load::Ready;
                        // R1093: the page asked for is in and hasn't it (a
                        // jump under the needle, a list grown shorter):
                        // asked again, the same page would come for ever
                        let at = needle.saturating_sub(25);
                        let asked = read && from == at && c.is_from(at);
                        if read && (asked || needle >= from && needle < from + n) {
                            let here =
                                station_at(m, Some(&self.cloud), band, needle).map(|s| s.record());
                            match here {
                                Some(h) => {
                                    m.tune.pick = h;
                                    self.lib.tune_sleeve(&Station::read(h.get()), cx);
                                    self.lib.m.tune.go(Step::Sleeve, ms);
                                }
                                None => m.tune.go(Step::Idle, ms),
                            }
                        } else if c.list == list && c.load == Load::Failed || waited > 20_000 {
                            // (R1087: the station it was turned to is known:
                            // played, its page or not)
                            let to = if m.tune.pick.is_empty() {
                                Step::Idle
                            } else {
                                Step::Play
                            };
                            m.tune.go(to, ms);
                        } else if !matches!(c.load, Load::Due | Load::Asked) || c.list != list {
                            // (the page with the needle at its middle; read
                            // again where a station had the connection)
                            c.dial(list, at, b"");
                        }
                    }
                    None => {
                        let st = Station::read(m.tune.pick.get());
                        if st.url.is_empty() {
                            m.tune.go(Step::Idle, ms);
                        } else if st.cover.is_empty() || !self.cloud.linked() || waited > 8_000 {
                            // R1046: the station never waits on LegacySync:
                            // its sleeve only when LegacySync's connection
                            // is already open
                            m.tune.go(Step::Play, ms);
                        } else if self.cloud.linked() {
                            let pick = m.tune.pick;
                            self.lib.tune_sleeve(&Station::read(pick.get()), cx);
                            self.lib.m.tune.go(Step::Sleeve, ms);
                        } else if self.cloud.next(false).is_none() {
                            // (it didn't open: once more, until the wait ends)
                            self.cloud.connect();
                        }
                    }
                }
            }
            Step::Sleeve => {
                if self.lib.m.cover != crate::Thumb::No || waited > 6_000 {
                    self.lib.m.tune.go(Step::Play, ms);
                }
            }
            Step::Play => {
                let m = &mut self.lib.m;
                let st = Station::read(m.tune.pick.get());
                // R1022 (the owner, 2026-12-23: "Genres inside radio doesnt
                // work", "popular just stopped working"): a station played
                // by the X51v held its one connection, and the dial's pages
                // had none. With LegacySync there the PC plays a dial's
                // station down its link, as Spotify's sound comes, so the
                // pages and sleeves still come; away from it (or an address
                // typed) the X51v plays it itself.
                // (its address kept either way: the deck's SAVE keeps it)
                m.url = Text::of(st.url);
                // R1046 (the owner, 2026-12-24: "I told you to NOT make radio
                // working dependent on Legacysync"): the X51v plays every
                // station itself; the dial's pages come from its own
                // directory, kept on the card, so a playing station never
                // takes them away.
                m.radio_go = true;
                m.tune.tuned = m.tune.pick;
                m.tune.on_at = ms;
                m.tune.go(Step::Idle, ms);
                // R1030: the station kept as the last played (a card song
                // played after it takes its place)
                if rp_app::menu::save(cx, b"Music station", m.tune.tuned.get()) {
                    let _ = rp_app::menu::save(cx, b"Music resume", &[2, 0, 0, 0, 0, 0, 0]);
                    (m.resume, m.resume_kept, m.cued_station) = (None, None, false);
                }
            }
        }
    }

    /// An event to what it is for ([`Program::event`] without its DONE
    /// guard).
    fn routed(&mut self, e: Event, cx: &Ctx) -> Reply {
        self.ms = cx.ms;
        let mut v = self.view();
        v.keep_stations(cx);
        if let Some(r) = v.text_event(e) {
            return r;
        }
        if let Some(r) = v.music_alone_event(e, cx) {
            return r;
        }
        if let Some(r) = v.search_event(e) {
            return r;
        }
        if self.lib.m.detail == Some(crate::music_app::Detail::Cloud) && self.cloud.typing {
            match e {
                Event::Char(c) => self.cloud.letter(Some(c), cx.ms),
                Event::Delete => self.cloud.letter(None, cx.ms),
                Event::Done => self.cloud.typed(),
                _ => {}
            }
            // (stepped on: the search is asked for once the typing rests)
            if matches!(e, Event::Char(_) | Event::Delete | Event::Done) {
                self.s.list.top();
                return Reply::Animate;
            }
        }
        match e {
            Event::Key(k) => self.view().app_key(k, cx.ms),
            Event::PenDown { .. } | Event::PenMove { .. } | Event::PenUp { .. } | Event::Tick => {
                if matches!(e, Event::Tick) {
                    // a song may have ended since: asked again, once a
                    // second
                    self.lib.ticked(cx.ms);
                    self.lib.heal(cx);
                    self.cloud.step(cx.ms);
                    self.tune(cx);
                }
                let r = {
                    let MusicApp {
                        lib,
                        cloud,
                        s,
                        stroke,
                        air,
                        ..
                    } = self;
                    let mut v = View {
                        m: &mut lib.m,
                        s,
                        files: &mut lib.files,
                        air: *air,
                        icons: &lib.icons,
                        cloud: Some(cloud),
                    };
                    v.app_pen(e, cx, stroke)
                };
                // (an answer on its way is looked for at each step; the
                // tuner's steps, and its dial resting, are timed by them)
                let t = &self.lib.m.tune;
                let tuning = t.turned.is_some() || t.step != crate::tuner::Step::Idle;
                // R1029 (the owner, 2026-12-23: "The progress bar count
                // for music play doesnt update in real time"): a song
                // playing waits on its next second wherever the app is (the
                // plain card, a page where nothing moves): the shell ticks
                // a program only while it answers Animate or Wait, so an
                // answer of Nothing left its state unasked until a tap
                // (a station is one that plays too, R1059: a tick that found
                // the deck's pictures not in yet, the app just opened or
                // back warm, answered Nothing for it, and no tick came
                // again: the hero stood still until a touch)
                let sounding = self.lib.m.deck_playing().is_some_and(|p| !p.held);
                let waits = self.cloud.waiting() || self.lib.waits() || tuning || sounding;
                // R883: waiting with nothing moving draws nothing, only
                // the next tick (its whole page every 30 ms, today-0179)
                let deck = self.lib.deck_moves(cx.ms, cx.levels);
                let due = self.lib.m.lyrics_due(cx.ms);
                if due && !deck && matches!((e, r), (Event::Tick, Reply::Nothing | Reply::Wait)) {
                    self.rolling = true;
                    self.lib.m.lyrics.judge.ask(crate::lyrics::Judge::ROLL);
                }
                let moves = deck || due;
                Reply::moving(matches!(e, Event::Tick), r, moves, waits)
            }
            _ => Reply::Nothing,
        }
    }

    /// [`Program::net_answer`], its frame not yet counted.
    // per event, not per frame: built small (R1014 made room, ADR-0005)
    #[optimize(size)]
    fn answered(&mut self, ok: bool, body: &[u8], cx: &Ctx) -> Reply {
        // R1051: LegacySync's open refused while one of the X51v's own
        // stations holds the connection: the station stopped, Spotify's
        // open asked again (the radio gives way to Spotify)
        let refused = !(ok && body.first() == Some(&b'1'));
        if self.lib.asking == Some(Ask::Hub(Hub::Open))
            && refused
            && self.lib.station_holds_link()
            && self.cloud.open_after_station()
        {
            self.lib.asking = None;
            self.lib.m.want = Some(crate::shared::Want::Stop);
            return Reply::Animate;
        }
        // R1119: "not in yet" changes nothing shown: asked again, no frame
        // (the page was drawn eight times a second while a station's list
        // was on its way, X51v 2026-12-25)
        let not_yet = ok
            && body.first() == Some(&b'-')
            && matches!(
                self.lib.asking,
                Some(Ask::Hub(Hub::Taken | Hub::CoverTaken | Hub::RowTaken))
            );
        match self.lib.asking {
            Some(Ask::Hub(q)) => self.cloud.answer(q, ok, body, self.ms),
            Some(Ask::Dock) => self.cloud.dock(ok, body),
            _ => {}
        }
        match self.lib.net_answer(ok, body, cx) {
            Reply::Redraw if not_yet => Reply::Wait,
            Reply::Redraw if self.cloud.waiting() || self.lib.waits() => Reply::Animate,
            r => r,
        }
    }

    /// A frame drawn, told to the lyrics' judge: their page, or another.
    fn drew(&mut self) {
        let m = &mut self.lib.m;
        let page = m.detail == Some(crate::music_app::Detail::Lyrics) && m.mpage.is_none();
        let l = &mut m.lyrics;
        let steady = page && l.roll.on && !l.roll.seeks();
        l.judge.drew(steady);
    }

    /// What `r` asks a frame for, told to the lyrics' judge: a tick on
    /// which nothing but the roll moved has told it already.
    fn asks(&mut self, r: Reply) {
        let j = &mut self.lib.m.lyrics.judge;
        if !matches!(r, Reply::Nothing | Reply::Wait) && !core::mem::take(&mut self.rolling) {
            j.ask(crate::lyrics::Judge::OTHER);
        }
    }

    /// Every field's keys put away (a DONE that found one still standing).
    fn keys_away(&mut self) {
        let m = &mut self.lib.m;
        (m.naming, m.typing_url, m.searching) = (false, false, false);
        if self.cloud.typing {
            self.cloud.typed();
        }
    }

    /// Made in `slot` (the program's own memory, a field at a time: the
    /// library is large), on Now Playing.
    pub fn make_in(slot: &mut core::mem::MaybeUninit<Self>, _sys: System) -> &mut Self {
        let a = music_start!(slot,);
        a.on_now();
        a
    }

    /// [`Self::make_in`] by value (the PC's tests and previews).
    #[must_use]
    pub fn new(_sys: System) -> Self {
        let mut a = music_start!(value);
        a.on_now();
        a
    }

    /// The app alone, whole, on Now Playing.
    fn on_now(&mut self) {
        self.lib.here = MUSIC;
        self.lib.m.alone = true;
        self.lib.m.app = Some(Tab::Now);
    }

    /// Target `h`'s place on the screen, if it is shown.
    #[must_use]
    pub fn spot(&self, h: Spot) -> Option<rp_app::Rect> {
        self.s.spot(h)
    }

    /// The app's view: its state, its surface.
    pub fn view(&mut self) -> View<'_, Spot> {
        View {
            m: &mut self.lib.m,
            s: &mut self.s,
            files: &mut self.lib.files,
            air: self.air,
            icons: &self.lib.icons,
            cloud: Some(&mut self.cloud),
        }
    }

    /// Straight to the library: its albums (the card's LIBRARY, R813).
    pub fn show_library(&mut self) {
        self.lib.m.mpage = None;
        // (Settings' Opens on has its say at a plain opening only)
        self.lib.m.library_first = true;
        self.view().app_tab(Tab::Albums);
    }

    /// R1060 (the owner, 2026-12-24: "stations button on music card does
    /// nothing"): the app on Radio's dial, as its foot's Radio tab opens it.
    pub fn show_radio(&mut self) {
        self.lib.m.mpage = None;
        self.lib.m.library_first = true;
        self.view().app_tab(Tab::Now);
        let _ = self.view().act(Spot::Music(Target::Tuner));
    }

    /// The tab shown.
    #[must_use]
    pub fn tab(&self) -> Option<Tab> {
        self.lib.m.app()
    }
}

impl Program for MusicApp {
    /// Kept warm (R779 M5b): a plain opening carries on where it was;
    /// Settings' YOUR APPS opens its Settings page.
    fn reopen(&mut self, intent: u8) -> bool {
        self.cloud.opened();
        // R1143: the card may have started or stopped something meanwhile
        self.lib.m.asked_player = false;
        match intent {
            0 => {
                self.lib.m.lately_read = false;
                true
            }
            rp_app::INTENT_LIBRARY => {
                self.lib.m.lately_read = false;
                self.show_library();
                true
            }
            rp_app::INTENT_RADIO => {
                self.show_radio();
                true
            }
            rp_app::INTENT_SETTINGS => {
                self.show_settings();
                true
            }
            _ => false,
        }
    }

    fn title(&self) -> &'static str {
        "Music"
    }

    fn log(&mut self, out: &mut [u8]) -> usize {
        // (Music's own line first; Spotify's lists' the pass after, R874)
        let said = match core::mem::replace(&mut self.lib.m.said, Text::EMPTY) {
            t if t.is_empty() => {
                let c = core::mem::replace(&mut self.cloud.said, Text::EMPTY);
                if c.is_empty() {
                    // (and how the lyrics rolled, when neither has a word)
                    let open = self.lib.m.detail == Some(crate::music_app::Detail::Lyrics);
                    return self.lib.m.lyrics.judge.say(open, out);
                }
                Text::of(c.get())
            }
            t => t,
        };
        let n = said.get().len().min(out.len());
        out[..n].copy_from_slice(&said.get()[..n]);
        n
    }

    fn keyboard(&self) -> Option<rp_app::Field> {
        let m = &self.lib.m;
        if m.naming {
            return Some(rp_app::Field::Name);
        }
        if m.typing_url {
            return Some(rp_app::Field::Line);
        }
        if m.detail == Some(crate::music_app::Detail::Cloud) && self.cloud.typing {
            return Some(rp_app::Field::Line);
        }
        (m.searching && m.app() == Some(Tab::Songs) && m.detail.is_none())
            .then_some(rp_app::Field::Line)
    }

    fn softkeys(&self) -> (&'static str, &'static str) {
        let m = &self.lib.m;
        // R867: Back left on every screen; the main action right
        if m.naming || m.typing_url {
            return ("Back", "");
        }
        if m.confirm_del.is_some() {
            return ("Back", "Delete");
        }
        if m.mpage.is_some() {
            return ("Back", "");
        }
        m.app_softkeys()
    }

    fn accent(&self) -> Option<Argb> {
        Some(TINTS[usize::from(MUSIC)])
    }

    /// A full-screen app: the opaque calm gradient, never the wallpaper
    /// (R763, ADR-0023 R201).
    fn over_wallpaper(&self) -> bool {
        false
    }

    // the page laid out as commands, its pixels rp-draw's: built small, as
    // `app_draw` (the typing field made room for, ADR-0005)
    #[optimize(size)]
    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        self.ms = cx.ms;
        self.lib.dock_cover(cx);
        self.cloud.store(cx);
        if !self.view().flowing() {
            self.lib.flow_end(cx);
        }
        let mut v = self.view();
        v.keep_resume(cx);
        v.keep_lately(cx);
        if v.music_alone_draw(f, cx) {
            self.drew();
            return;
        }
        let tall = v.app_draw(f, cx);
        self.s.tall = tall;
        self.s.list.fit(tall, self.s.view.h);
        self.s.focus_ring(f);
        self.drew();
    }

    fn quick(&self) -> bool {
        self.lib.quick()
    }

    fn rolls(&self) -> bool {
        self.lib.m.lyrics.judge.rolled
    }

    // per event, not per frame: built small (R1014 made room, ADR-0005)
    #[optimize(size)]
    fn event(&mut self, e: Event, cx: &Ctx) -> Reply {
        match e {
            Event::PenDown { .. } => self.lib.m.lyrics.judge.pen = true,
            Event::PenUp { .. } => self.lib.m.lyrics.judge.pen = false,
            _ => {}
        }
        let typing = self.keyboard().is_some();
        self.rolling = false;
        let r = self.routed(e, cx);
        self.asks(r);
        // DONE always puts the keys away (kit os-0041: "they keyboard close
        // button isnt working"), whatever field was left standing
        if e == Event::Done && typing && self.keyboard().is_some() {
            self.keys_away();
            return if r == Reply::Nothing {
                Reply::Redraw
            } else {
                r
            };
        }
        r
    }

    fn radio(&mut self, n: radio::Note, _cx: &Ctx) -> Reply {
        let _ = self.air.note(n);
        Reply::Nothing
    }

    fn system(&mut self, _s: &System) -> Reply {
        self.rolling = false;
        self.asks(Reply::Redraw);
        Reply::Redraw
    }

    /// Spotify's questions after a key's and the cover's under way (the
    /// connection keeps one answer), before the rest of the card's.
    // per event, not per frame: built small (R1014 made room, ADR-0005)
    #[optimize(size)]
    fn card_ask(&mut self) -> Option<NetAsk> {
        let wants = self.cloud.next(!self.lib.m.hub_song.is_empty());
        // R1087 (the owner, 2026-12-24: "radio crashed or something, it
        // stopped working"; today-0273: LegacySync's connection closed with
        // a station's cover asked of it, and the dial's next page waited
        // behind that cover, up to 30 s, longer than the dial waits for a
        // station): a page wanted never waits for a cover; the cover is
        // asked for again after it
        let page = matches!(wants, Some(Hub::Page | Hub::Open));
        if page && self.lib.asking.is_none() {
            self.lib.cover_yields(true);
        }
        self.lib.hub_busy = page || self.cloud.asking();
        // what Spotify plays next, where it is in view: read as the song
        // changes
        let near = match self.lib.m.detail {
            None => self.tab() == Some(Tab::Now),
            Some(crate::music_app::Detail::Cloud) => self.cloud.list == crate::cloud::List::Queue,
            _ => false,
        };
        let song = self.lib.m.hub_song.get();
        if near && !song.is_empty() && !song.starts_with(b"radio:") && self.cloud.there() {
            self.cloud.queue(self.lib.m.hub_song.get());
        }
        // the rows' covers: the page shown's alone, and after everything
        // else the connection is wanted for
        let rows = self.lib.m.detail == Some(crate::music_app::Detail::Cloud)
            && self.cloud.load == crate::cloud::Load::Ready;
        let waits = self.cloud.next(!self.lib.m.hub_song.is_empty()).is_some();
        if self.lib.asking.is_none() {
            if let Some(r) = &self.lib.row
                && (!rows || waits || r.epoch != self.cloud.epoch)
            {
                self.lib.row_drop();
            }
            if rows
                && !waits
                && self.lib.row_free()
                && let Some((k, n)) = self.lib.row_want()
            {
                let at = self.cloud.page.row(usize::from(n)).map_or("", |r| r.cover);
                let epoch = self.cloud.epoch;
                self.lib.row_begin(k, n, epoch, at.as_bytes());
            }
        }
        // R896 (the owner, 2026-12-24: "albums and the music app rely WAY
        // too much on LegacySync ... simple things like album covers
        // should" work without it): the card's asks go first, so a cover,
        // a page of the library or a song's words never waits in line
        // behind LegacySync's (today-0248: 4 card covers read in the whole
        // run, the album grid's held behind asks of the PC's)
        // (a play asked here, the owner's own act, goes before them; one
        // call of the card's ask, the image's room kept)
        let hub =
            if self.lib.asking.is_none() && self.lib.m.want.is_none() && !self.lib.cover_waits() {
                self.cloud.next(!self.lib.m.hub_song.is_empty())
            } else {
                None
            };
        if hub.is_none() || !self.cloud.play_waits() {
            let a = self.lib.card_ask();
            if a.is_some() || hub.is_none() {
                return a;
            }
        }
        if let Some(q) = hub {
            let n = self.cloud.words(q, &mut [0; WORDS]);
            let what: &'static [u8] = if q == Hub::Sound {
                b"CARDRADIO"
            } else {
                b"CARDHUB"
            };
            self.lib.asking = Some(Ask::Hub(q));
            return Some(NetAsk {
                what,
                arg: Text::of(num(n, &mut [0; 4])),
            });
        }
        None
    }

    fn player_waits(&self) -> bool {
        self.lib.player_next().is_some()
    }

    fn player_ask(&mut self) -> Option<NetAsk> {
        self.lib.player_ask()
    }

    fn net_answer(&mut self, ok: bool, body: &[u8], cx: &Ctx) -> Reply {
        let r = self.answered(ok, body, cx);
        self.asks(r);
        r
    }

    fn net_ask(&mut self) -> Option<NetAsk> {
        // the PC's address, once an opening, when its lists are in view or
        // a page of LegacySync's waits with none known (R1033, today-0246:
        // Music reopened on Radio never learned it, and asked nothing)
        if self.lib.asking.is_none()
            && (self.tab() == Some(Tab::Lists) || !self.cloud.there() && self.cloud.waiting())
            && self.cloud.ask_dock()
        {
            self.lib.asking = Some(Ask::Dock);
            return Some(NetAsk {
                what: b"HUB",
                arg: Text::EMPTY,
            });
        }
        self.lib.net_ask()
    }

    // per event, not per frame: built small (R1014 made room, ADR-0005)
    #[optimize(size)]
    fn net_body(&mut self, at: usize, out: &mut [u8], cx: &Ctx) -> usize {
        if let Some(Ask::Hub(q)) = self.lib.asking
            && !matches!(q, Hub::Cover | Hub::CoverTaken | Hub::Row | Hub::RowTaken)
        {
            let mut b = [0; WORDS];
            let n = self.cloud.words(q, &mut b);
            let from = b[..n].get(at..).unwrap_or(&[]);
            let k = from.len().min(out.len());
            out[..k].copy_from_slice(&from[..k]);
            return k;
        }
        self.lib.net_body(at, out, cx)
    }
}
