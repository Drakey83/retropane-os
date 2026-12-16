//! Music's end of LegacySync's one connection (K12; `rp_hublink`,
//! docs/design/spotify.md "One connection"): over the station's client
//! ([`Station`]), the sound split from the answers as it arrives, the asks
//! sent, everything told again after a lost network.
//!
//! Nothing is held twice: a part is handed on from the bytes it came in,
//! the sound to the player and an answer straight to its place.

use rp_hublink::{Do, Kind, LINE, Parts};

use crate::stream::{Now, Station, Tunnel};

/// The commands' room while the line is busy: a dozen taps.
const OUT: usize = 512;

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
            got: 0,
            done: None,
            out: [0; OUT],
            out_n: 0,
            state: [0; 1024],
            state_n: 0,
            state_in: 0,
            news: false,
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

    /// The answer once it is in (said once): `Ok` its bytes, `Err` the
    /// reason's, at the front of the buffer [`Self::read`] was given.
    pub fn answer(&mut self) -> Option<Result<usize, usize>> {
        let d = self.done.take()?;
        self.want_n = 0;
        Some(d)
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
    fn tell<const RX: usize, T: Tunnel>(&mut self, st: &mut Station<RX, T>) {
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
            self.want_told = true;
        }
    }

    /// A pass: the asks sent, what came split: the sound into `sound` (how
    /// much is returned), the answer waited for into `body` (one longer is
    /// refused).
    pub fn read<const RX: usize, T: Tunnel>(
        &mut self,
        st: &mut Station<RX, T>,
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
                            }
                            self.state_in = 0;
                        }
                    }
                    Kind::Page | Kind::Cover | Kind::No => self.part(&p, body),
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
