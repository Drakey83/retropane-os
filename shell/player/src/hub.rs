//! Music's end of LegacySync's one connection (K12; `rp_hublink`,
//! docs/design/spotify.md "One connection"): over the station's client
//! ([`Station`]), the sound split from the answers as it arrives, the asks
//! sent, everything told again after a lost network.
//!
//! Nothing is held twice: a part is handed on from the bytes it came in,
//! the sound to the player and an answer straight to its place.

use rp_hublink::{Do, Kind, LINE, Parts, State, live};

use crate::stream::{Now, Station, Tunnel, Why};

/// The commands' room while the line is busy: a dozen taps, or a pass of a
/// recording's bites (R894: at 512 one bite of 240 bytes went a pass, its
/// line 330 long, and a recording came at about 6 KB/s; the upload's eight
/// lines fit now).
const OUT: usize = 3 * 1024;

/// Whether `url` is LegacySync's one connection (its path `/link`), not a
/// station.
#[must_use]
pub fn is_hub(url: &[u8]) -> bool {
    let Some(at) = url.windows(3).position(|w| w == b"://") else {
        return false;
    };
    let rest = &url[at + 3..];
    let path = rest.iter().position(|&c| c == b'/').map(|i| &rest[i..]);
    path.is_some_and(|p| p == b"/link" || p.starts_with(b"/link?"))
}

/// An app's `words` as a numbered line, to be read as an ask.
pub fn numbered<'a>(words: &str, out: &'a mut [u8]) -> Option<&'a str> {
    let n = words.len() + 2;
    let b = out.get_mut(..n)?;
    b[..2].copy_from_slice(b"1 ");
    b[2..].copy_from_slice(words.as_bytes());
    core::str::from_utf8(b).ok()
}

/// A player key that LegacySync's player answers, in place of the queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// The next song.
    Next,
    /// The one before, or this one's start (the PC's player decides, as it
    /// does for its own key).
    Back,
    /// To this many thousandths of the song.
    Seek(u16),
    /// Songs in any order, or in theirs.
    Shuffle(bool),
    /// 0 off, 1 the whole list, 2 the one song.
    Repeat(u8),
}

/// R943: an ask with nothing heard this long after it was told (ms): the
/// connection made again. LegacySync's quiet link still sends the state
/// every second while it plays, and a search answers in under 2 s on the
/// dock (today-0189's eight that came), so 8 s is a dead link, not a slow
/// answer; Music's own 30 s still ends the wait.
const STALL_MS: u64 = 8_000;

/// The connection's state beside its [`Station`].
pub struct Hub {
    parts: Parts,
    /// Which of the station's connections this is about, and whether it is
    /// there.
    link: u32,
    up: bool,
    /// The sound is wanted; this connection has been told so.
    sound: (bool, Option<bool>),
    /// The last ask's number (0: none yet, and never used).
    last: u8,
    /// The page or cover waited for: its line, to ask again after a lost
    /// connection.
    want: [u8; LINE],
    want_n: usize,
    want_told: bool,
    /// R943: when the page or cover was told, when anything last came,
    /// and how many asks went unanswered so long the connection was made
    /// again (the dock's way, then the air's: the stream's own fallback).
    told_at: u64,
    heard_at: u64,
    /// Asks gone unanswered so long the connection was made again.
    pub stalls: u16,
    /// How much of its answer is in.
    got: usize,
    /// It ended: `Ok` its length, `Err` the refusal's words' length.
    done: Option<Result<usize, usize>>,
    /// Commands still to send.
    out: [u8; OUT],
    out_n: usize,
    /// What plays, as the PC last said, and whether it is news.
    state: [u8; 1024],
    state_n: usize,
    state_in: usize,
    news: bool,
    /// The last pass's time, and the time what plays was said at (ms): the
    /// song's place moves on between two of the PC's lines.
    now: u64,
    said: u64,
    /// A message for the organizer ([`crate::live`]): its bytes, how many
    /// are in, and what it is once it is whole.
    sync: [u8; live::PLACE + live::MOST],
    sync_n: usize,
    sync_in: Option<Kind>,
}

impl Default for Hub {
    fn default() -> Self {
        Self::new()
    }
}

impl Hub {
    /// Nothing asked, nothing said.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            parts: Parts::new(),
            link: 0,
            up: false,
            sound: (false, None),
            last: 0,
            want: [0; LINE],
            want_n: 0,
            want_told: false,
            told_at: 0,
            heard_at: 0,
            stalls: 0,
            got: 0,
            done: None,
            out: [0; OUT],
            out_n: 0,
            state: [0; 1024],
            state_n: 0,
            state_in: 0,
            news: false,
            now: 0,
            said: 0,
            sync: [0; live::PLACE + live::MOST],
            sync_n: 0,
            sync_in: None,
        }
    }

    /// The sound wanted, or not.
    pub fn sound(&mut self, on: bool) {
        self.sound.0 = on;
    }

    fn number(&mut self) -> u8 {
        self.last = self.last.checked_add(1).unwrap_or(1);
        self.last
    }

    /// `ask` made: a page or a cover in place of any still waited for, a
    /// command after those before it. False: it can't be said, or too many
    /// wait.
    pub fn ask(&mut self, ask: &Do<'_>) -> bool {
        let n = self.number();
        match ask {
            Do::Sound(on) => self.sound(*on),
            Do::Page(_) | Do::Cover(_) => {
                let Some(k) = ask.line(n, &mut self.want) else {
                    self.want_n = 0;
                    return false;
                };
                (self.want_n, self.want_told, self.got, self.done) = (k, false, 0, None);
            }
            _ => {
                let Some(k) = ask.line(n, &mut self.out[self.out_n..]) else {
                    return false;
                };
                self.out_n += k;
            }
        }
        true
    }

    /// Whether a page or a cover is still on its way.
    #[must_use]
    pub const fn waiting(&self) -> bool {
        self.want_n > 0 && self.done.is_none()
    }

    /// The answer once it is in: `Ok` its bytes, `Err` the reason's, at the
    /// front of the buffer [`Self::read`] was given. It stays there until
    /// the next page or cover is asked for, so a cover is taken in parts.
    #[must_use]
    pub const fn answer(&self) -> Option<Result<usize, usize>> {
        self.done
    }

    /// What plays, its place as it is by now.
    #[must_use]
    // cold (parsing, setup): built small (H1 made room, ADR-0005)
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn song(&self) -> Option<State<'_>> {
        let mut s = State::read(core::str::from_utf8(&self.state[..self.state_n]).ok()?)?;
        if s.playing {
            let gone = u32::try_from(self.now.saturating_sub(self.said)).unwrap_or(u32::MAX);
            s.at = s.at.saturating_add(gone).min(s.long);
        }
        Some(s)
    }

    /// What plays (`rp_hublink::State`'s line), if it has been said since
    /// this was last asked.
    pub fn state(&mut self) -> Option<&str> {
        core::mem::take(&mut self.news)
            .then(|| core::str::from_utf8(&self.state[..self.state_n]).ok())?
    }

    /// The number of the ask waited for.
    fn wanted(&self) -> u8 {
        let n = self.want[..self.want_n].iter().take_while(|&&c| c != b' ');
        n.fold(0, |v: u8, &c| v.wrapping_mul(10).wrapping_add(c - b'0'))
    }

    /// The asks sent as far as they go.
    fn tell<const RX: usize, T: Tunnel, const TX: usize>(&mut self, st: &mut Station<RX, T, TX>) {
        if self.sound.1 != Some(self.sound.0) {
            let mut b = [0u8; 16];
            let n = self.number();
            let Some(k) = Do::Sound(self.sound.0).line(n, &mut b) else {
                return;
            };
            if !st.tell(&b[..k]) {
                return;
            }
            self.sound.1 = Some(self.sound.0);
        }
        while self.out_n > 0 {
            let k = self.out[..self.out_n]
                .iter()
                .position(|&c| c == b'\n')
                .map_or(self.out_n, |i| i + 1);
            if !st.tell(&self.out[..k]) {
                return;
            }
            self.out.copy_within(k..self.out_n, 0);
            self.out_n -= k;
        }
        if self.waiting() && !self.want_told && st.tell(&self.want[..self.want_n]) {
            (self.want_told, self.told_at) = (true, self.now);
        }
    }

    /// A pass: the asks sent, what came split: the sound into `sound` (how
    /// much is returned), the answer waited for into `body` (one longer is
    /// refused).
    pub fn read<const RX: usize, T: Tunnel, const TX: usize>(
        &mut self,
        st: &mut Station<RX, T, TX>,
        sound: &mut [u8],
        body: &mut [u8],
    ) -> usize {
        let there = st.now() == Now::Playing;
        if self.up && !(there && self.link == st.connections()) {
            // the connection is lost, and the commands it never took are
            // stale by the next; ones given while there is none wait for it
            (self.up, self.out_n) = (false, 0);
        }
        if !there {
            return 0;
        }
        if !self.up {
            // a new connection knows nothing of the last one's asks
            (self.up, self.link) = (true, st.connections());
            self.parts = Parts::new();
            self.sound.1 = None;
            (self.want_told, self.got, self.state_in) = (false, 0, 0);
            (self.sync_n, self.sync_in) = (0, None);
        }
        // R943 (2026-12-21; today-0189: an ask with nothing back for 30 s
        // on a link that said it was up): nothing at all heard 8 s after
        // the ask was told, the connection is made again (a dock's that
        // broke goes over the air next) and the ask told on the new one
        if self.waiting()
            && self.want_told
            && self.heard_at <= self.told_at
            && self.now.saturating_sub(self.told_at) >= STALL_MS
        {
            st.reconnect();
            (self.want_told, self.told_at) = (false, self.now);
            self.stalls = self.stalls.wrapping_add(1);
        }
        self.tell(st);
        let (mut n, mut b) = (0, [0u8; 512]);
        while n < sound.len() {
            // (never more than the sound's room: all of it may be sound)
            let room = b.len().min(sound.len() - n);
            let k = st.read(&mut b[..room]);
            if k == 0 {
                break;
            }
            self.heard_at = self.now;
            let mut at = 0;
            while at < k {
                let Ok((used, part)) = self.parts.next(&b[at..k]) else {
                    // not our stream: asked again from the start
                    st.reconnect();
                    return n;
                };
                at += used;
                let Some(p) = part else { continue };
                match p.kind {
                    Kind::Sound => {
                        sound[n..n + p.data.len()].copy_from_slice(p.data);
                        n += p.data.len();
                    }
                    Kind::State => {
                        let to = self.state_in + p.data.len();
                        if let Some(s) = self.state.get_mut(self.state_in..to) {
                            s.copy_from_slice(p.data);
                        }
                        self.state_in = to;
                        if p.end {
                            // (one too long is not shown cut)
                            if to <= self.state.len() {
                                (self.state_n, self.news) = (to, true);
                                self.said = self.now;
                            }
                            self.state_in = 0;
                        }
                    }
                    Kind::Page | Kind::Cover | Kind::No => self.part(&p, body),
                    Kind::Want | Kind::Log | Kind::Have | Kind::Screen => {
                        let to = self.sync_n.saturating_add(p.data.len());
                        if let Some(s) = self.sync.get_mut(self.sync_n..to) {
                            s.copy_from_slice(p.data);
                        }
                        // (one too long is not taken cut)
                        self.sync_n = to;
                        let fits = to <= self.sync.len();
                        self.sync_in = (p.end && fits).then_some(p.kind);
                        if p.end && !fits {
                            self.sync_n = 0;
                        }
                    }
                }
            }
        }
        n
    }

    /// Part of an answer: the one waited for kept, any other let go.
    fn part(&mut self, p: &rp_hublink::Part<'_>, body: &mut [u8]) {
        if !self.waiting() || p.ask != self.wanted() {
            return;
        }
        let to = self.got + p.data.len();
        let fits = body
            .get_mut(self.got..to)
            .map(|b| b.copy_from_slice(p.data));
        // (one past the room is over: its length kept, its bytes not)
        self.got = if fits.is_some() { to } else { usize::MAX / 2 };
        if p.end {
            self.done = Some(match p.kind {
                _ if self.got > body.len() => Err(0),
                Kind::No => Err(self.got),
                _ => Ok(self.got),
            });
        }
    }
}

/// How long Music's connection stays open with nothing asked of it and
/// nothing playing (ms): long enough to go from list to list without a
/// second handshake, short enough that Wi-Fi isn't kept up by an app left
/// behind (Music opens it again at its next question).
pub const IDLE_MS: u64 = 120_000;

/// What plays from the network: a [`Station`], or LegacySync over the same
/// client (one connection at a time, so one slot of RAM). The player
/// plays, holds and stops it as a station; Music may keep LegacySync's
/// connection open beside that, to read its library in silence.
pub struct Source<const RX: usize, T: Tunnel, const TX: usize = 512> {
    /// The client.
    pub station: Station<RX, T, TX>,
    hub: Hub,
    /// The connection is LegacySync's.
    on: bool,
    /// Music has it open; the player plays from it.
    app: bool,
    play: bool,
    /// The organizer has it open ([`crate::live`]).
    live: bool,
    /// Nobody wants it any more: closed once the PC was told to pause.
    leaving: bool,
    /// When Music last asked something of it.
    asked: u64,
}

impl<const RX: usize, T: Tunnel, const TX: usize> Source<RX, T, TX> {
    /// Nothing asked for, over `station`.
    pub const fn with(station: Station<RX, T, TX>) -> Self {
        Self {
            station,
            hub: Hub::new(),
            on: false,
            app: false,
            play: false,
            live: false,
            leaving: false,
            asked: 0,
        }
    }

    /// The same, made in `m` over a station made there ([`Station::make`]).
    pub fn make(m: &mut core::mem::MaybeUninit<Self>, tls: T) -> &mut Self {
        rp_hal_mem::in_place!(m, Source {
            station: @with |s| Station::make(s, tls, false),
            hub: Hub::new(),
            on: false,
            app: false,
            play: false,
            live: false,
            leaving: false,
            asked: 0,
        })
    }

    /// `url` connected to, unless it is LegacySync's and there already
    /// (one it lost for good is asked for again).
    // cold (parsing, setup): built small (H1 made room, ADR-0005)
    #[cfg_attr(target_os = "none", optimize(size))]
    fn connect(&mut self, url: &[u8]) -> Result<(), Why> {
        self.leaving = false;
        if is_hub(url) && self.on && self.station.active() {
            return Ok(());
        }
        self.station.open(url)?;
        self.station.radio();
        self.on = is_hub(url);
        // (all of the last one's forgotten but the time: from 0 again,
        // Music's open looked two minutes unused and closed at the next
        // pass, R1051)
        let now = self.hub.now;
        self.hub = Hub::new();
        self.hub.now = now;
        Ok(())
    }

    /// The sound wanted as it is now: LegacySync told, its quiet no reason
    /// to ask again while nothing plays.
    fn sound(&mut self, on: bool) {
        self.hub.sound(on);
        self.station.hold(!on);
    }

    /// The player plays `url`.
    ///
    /// # Errors
    /// It can't be streamed.
    pub fn open(&mut self, url: &[u8]) -> Result<(), Why> {
        self.connect(url)?;
        self.play = true;
        self.app &= self.on;
        self.live &= self.on;
        self.sound(true);
        Ok(())
    }

    /// The player is done with it (the PC's own player pauses: it would
    /// play on to nobody).
    pub fn close(&mut self) {
        if self.on && self.play {
            let _ = self.hub.ask(&Do::Pause);
        }
        self.play = false;
        self.settle();
    }

    /// Music opens LegacySync at `url` for its library (the sound as it
    /// was), in place of no station that plays.
    ///
    /// # Errors
    /// It can't be reached so, or a station plays.
    pub fn app_open(&mut self, url: &[u8]) -> Result<(), Why> {
        if !is_hub(url) || self.play && !self.on {
            return Err(Why::BadUrl);
        }
        self.connect(url)?;
        self.app = true;
        self.asked = self.hub.now;
        self.sound(self.play);
        Ok(())
    }

    /// The organizer opens LegacySync at `url` to be kept the same, in
    /// place of no station that plays and nothing else connected.
    ///
    /// # Errors
    /// It can't be reached so, or a station plays.
    pub fn live_open(&mut self, url: &[u8]) -> Result<(), Why> {
        if !is_hub(url) || self.play && !self.on {
            return Err(Why::BadUrl);
        }
        self.connect(url)?;
        self.live = true;
        self.sound(self.play && self.hub.sound.0);
        Ok(())
    }

    /// The organizer is done with it, for now.
    pub fn live_close(&mut self) {
        if core::mem::take(&mut self.live) {
            self.settle();
        }
    }

    /// Whether the organizer has it open.
    #[must_use]
    pub const fn live(&self) -> bool {
        self.live
    }

    /// Whether the player plays from it: sound coming in, which needs the
    /// Wi-Fi radio awake. Music's library and the organizer keep the
    /// connection open in silence: they don't (today-0162: the
    /// organizer's connection held Wi-Fi out of power save for good, and
    /// the A50's music fell a second behind as it did).
    #[must_use]
    pub fn playing(&self) -> bool {
        self.play && self.station.active()
    }

    /// Whether nobody has it: no station, no LegacySync (R1020: the X51v's
    /// own directory is read over it only then, and given way to at once).
    #[must_use]
    pub const fn free(&self) -> bool {
        !self.on && !self.play && !self.app && !self.live
    }

    /// Whether the organizer alone has it: it can step aside for a page
    /// or a picture and come back (its records keep, a recording being sent
    /// goes on from where it stood).
    #[must_use]
    pub const fn spare(&self) -> bool {
        self.live && !self.play && !self.app
    }

    /// Whether something that isn't LegacySync has it: a station, or the
    /// directory's reading (R940).
    #[must_use]
    pub fn elsewhere(&self) -> bool {
        !self.on && self.station.active()
    }

    /// Which way LegacySync is reached, while it is.
    #[must_use]
    pub const fn way(&self) -> Option<rp_app::synced::Way> {
        if self.on && self.hub.up {
            Some(self.station.way())
        } else {
            None
        }
    }

    /// Music is done with it.
    pub fn app_close(&mut self) {
        self.app = false;
        self.settle();
    }

    fn settle(&mut self) {
        if self.on && (self.app || self.play || self.live) {
            self.sound(self.play);
        } else if self.on && self.hub.out_n > 0 && self.station.now() == Now::Playing {
            // (what it still has to be told goes first: [`Self::step`])
            self.sound(false);
            self.leaving = true;
        } else if !self.play {
            (self.on, self.leaving) = (false, false);
            self.station.close();
        }
    }

    /// The sound held (paused) or let go on, the PC's player with it.
    pub fn hold(&mut self, on: bool) {
        if self.on {
            let _ = self.hub.ask(if on { &Do::Pause } else { &Do::Resume });
            self.sound(!on && self.play);
        } else {
            self.station.hold(on);
        }
    }

    /// The next sound into `out`: how much; an answer on the way into
    /// `body`.
    pub fn read(&mut self, out: &mut [u8], body: &mut [u8]) -> usize {
        if self.on {
            self.hub.read(&mut self.station, out, body)
        } else {
            self.station.read(out)
        }
    }

    /// A pass: the client moved on, and what came taken in while no sound
    /// is asked for (the player's reads do it otherwise).
    pub fn step(&mut self, now: u64, draw: Option<&mut dyn FnMut() -> [u8; 32]>, body: &mut [u8]) {
        self.hub.now = now;
        if self.app && !self.play && now.saturating_sub(self.asked) >= IDLE_MS {
            self.app_close();
        }
        self.station.step(now, draw);
        if self.leaving && (self.hub.out_n == 0 || self.station.now() != Now::Playing) {
            self.settle();
        }
        if self.on && !self.hub.sound.0 {
            // (sound sent before the PC heard: let go)
            let mut b = [0u8; 512];
            while self.hub.read(&mut self.station, &mut b, body) > 0 {}
        }
    }

    /// LegacySync asked, in `rp_hublink`'s words (a line without its
    /// number); `false`: not connected, or it can't be said.
    pub fn ask(&mut self, words: &str) -> bool {
        let mut b = [0u8; LINE];
        self.asked = self.hub.now;
        if self.on {
            // R1033: an ask to a connection that failed makes it again
            self.station.revive();
        }
        self.on
            && numbered(words, &mut b)
                .and_then(Do::read)
                .is_some_and(|(_, d)| !matches!(d, Do::Sound(_)) && self.hub.ask(&d))
    }

    /// [`Hub::answer`].
    #[must_use]
    pub const fn answer(&self) -> Option<Result<usize, usize>> {
        self.hub.answer()
    }

    /// The link to LegacySync in four bits, for the run's log (R1033):
    /// 1 it is LegacySync's, 2 connected (sound or answers can come), 4 an
    /// answer waited for, 8 that answer in.
    #[must_use]
    pub fn link(&self) -> u8 {
        u8::from(self.on)
            | u8::from(self.on && self.station.now() == Now::Playing) << 1
            | u8::from(self.hub.waiting()) << 2
            | u8::from(self.hub.answer().is_some()) << 3
    }

    /// Asks gone unanswered and the connection made again (R943).
    #[must_use]
    pub const fn stalls(&self) -> u16 {
        self.hub.stalls
    }

    /// A player key while LegacySync plays; `false`: it doesn't, or the key
    /// can't be told.
    pub fn key(&mut self, k: Key) -> bool {
        if !(self.on && self.play) {
            return false;
        }
        let d = match k {
            Key::Next => Do::Next,
            Key::Back => Do::Prev,
            Key::Seek(part) => {
                let long = self.hub.song().map_or(0, |s| s.long);
                if long == 0 {
                    return false;
                }
                // (a song's ms by thousandths fits 64 bits, and its length 32)
                Do::Seek((u64::from(long) * u64::from(part.min(999)) / 1000) as u32)
            }
            Key::Shuffle(on) => Do::Shuffle(on),
            Key::Repeat(r) => Do::Repeat(r.min(2)),
        };
        self.hub.ask(&d)
    }

    /// What LegacySync plays while the player has its sound.
    #[must_use]
    pub fn song(&self) -> Option<State<'_>> {
        if self.on && self.play {
            self.hub.song()
        } else {
            None
        }
    }

    /// [`Hub::state`].
    pub fn state(&mut self) -> Option<&str> {
        self.hub.state()
    }
}

impl<const RX: usize, T: Tunnel, const TX: usize> crate::live::Line for Source<RX, T, TX> {
    fn there(&self) -> u32 {
        if self.on && self.hub.up {
            self.hub.link.max(1)
        } else {
            0
        }
    }

    fn said(&mut self) -> Option<(Kind, &[u8])> {
        let kind = self.hub.sync_in.take()?;
        let n = core::mem::take(&mut self.hub.sync_n);
        Some((kind, &self.hub.sync[..n]))
    }

    fn ask(&mut self, ask: &Do<'_>) -> bool {
        self.hub.ask(ask)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// R894: a pass of a recording's bites (the upload's eight lines of
    /// 240 bytes) fits the commands' room; at 512 one did, and a recording
    /// came at about 6 KB/s.
    #[test]
    fn a_pass_of_a_recordings_bites_fits_the_commands_room() {
        let mut hub = Hub::new();
        let bite = [0xA5u8; rp_hublink::live::BITE];
        let mut w = [0u8; rp_hublink::live::BITE.div_ceil(3) * 4];
        let data = rp_hublink::live::words(&bite, &mut w).unwrap();
        for k in 0..8u32 {
            let from = 2_400_000 + k * rp_hublink::live::BITE as u32;
            assert!(hub.ask(&Do::Bit { from, data }), "bite {k}");
        }
    }
}
