//! The X51v's end of the organizer kept the same as it runs
//! (docs/design/legacysync-live.md; the messages: [`rp_hublink::live`]).
//!
//! Rule 0. ActiveSync's device side ran a provider for each kind, walked
//! every record to find what changed and spoke a format of its own over a
//! link that had to be held; phones today keep a queue of changes beside
//! the records. Ours keeps nothing: the store is itself the list of what
//! changed, in order, so this says where it ends, sends what is asked of
//! its end, and takes what the PC adds only where it still ends there.

pub use rp_hublink::Do;
use rp_hublink::{
    Kind,
    live::{self, Stand},
};
use rp_pim::store::{Place, Store};

/// The connection, as this uses it.
pub trait Line {
    /// Which connection it is, or 0: none.
    fn there(&self) -> u32;
    /// A message for the organizer that came whole, given once.
    fn said(&mut self) -> Option<(Kind, &[u8])>;
    /// A line sent; `false`: no room now.
    fn ask(&mut self, ask: &Do<'_>) -> bool;
}

/// How long the records are left alone before the PC is told (ms): a note
/// is written letter by letter, and each would be a sync.
pub const SETTLE_MS: u64 = 2_000;

/// What moved within this long of the last is one sync (ms).
const ONE_SYNC_MS: u64 = 60_000;

/// What the syncs did, by kind: appointments, contacts, tasks, notes (R940,
/// LegacySync's page). The PC is known to have the log up to [`Self::had`]:
/// what is past it waits.
#[derive(Clone, Copy, Debug, Default)]
pub struct Tally {
    /// What the PC has (`None`: never heard).
    pub had: Option<Place>,
    /// What the last sync brought, and what it took to the PC.
    pub came: [u16; 4],
    /// See [`Self::came`].
    pub went: [u16; 4],
    /// When something last moved.
    last: Option<u64>,
}

impl Tally {
    fn add(&mut self, moved: Option<[u16; 4]>, came: bool, now: u64) {
        let Some(moved) = moved.filter(|m| m.iter().any(|&n| n > 0)) else {
            return;
        };
        if self
            .last
            .is_none_or(|t| now.saturating_sub(t) > ONE_SYNC_MS)
        {
            (self.came, self.went) = ([0; 4], [0; 4]);
        }
        self.last = Some(now);
        let to = if came { &mut self.came } else { &mut self.went };
        for (t, m) in to.iter_mut().zip(moved) {
            *t = t.saturating_add(m);
        }
    }

    /// The PC has the log up to `at` now: what it lacked went to it.
    fn has(&mut self, store: &Store<'_>, at: Place, now: u64) {
        if self.had != Some(at) {
            self.add(self.had.and_then(|h| store.moved_since(h)), false, now);
            self.had = Some(at);
        }
    }
}

/// What this knows of the PC: nothing that can't be asked again.
#[derive(Clone, Copy, Debug, Default)]
pub struct Live {
    link: u32,
    /// Where the PC was told this stands.
    told: Option<Place>,
    /// The log being sent: from this byte, up to there.
    going: Option<(u32, Place)>,
    /// The store's count of changes last seen, where it stands, and when
    /// that moved.
    seen: Option<(u32, Place)>,
    moved: u64,
    /// The records changed by the PC since [`Self::changed`] was asked.
    took: bool,
    /// What the PC said it holds of the recording offered ([`crate::upload`]).
    have: Option<u32>,
    /// When the PC was last told or sent something, or sent something.
    said: u64,
    /// The PC has all of it: told where this stands, it asked for nothing.
    sure: bool,
    /// What the syncs did.
    pub tally: Tally,
    /// It asked for the screen (R827), or that it stop.
    screen: Option<bool>,
}

const fn stand(p: Place) -> Stand {
    [p.generation, p.used, p.crc]
}

impl Live {
    /// Nothing told yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            link: 0,
            told: None,
            going: None,
            seen: None,
            moved: 0,
            took: false,
            have: None,
            screen: None,
            said: 0,
            sure: false,
            tally: Tally {
                had: None,
                came: [0; 4],
                went: [0; 4],
                last: None,
            },
        }
    }

    /// Whether the PC is known to have it all: told where this stands, it
    /// asked for nothing more ([`Self::settled`] says only that it was told).
    #[must_use]
    pub const fn sure(&self) -> bool {
        self.sure
    }

    /// Sync asked for by hand (R940): the PC told again where this stands.
    pub const fn again(&mut self) {
        if self.going.is_none() {
            (self.told, self.sure) = (None, false);
        }
    }

    /// What the PC said it holds of the recording offered, once.
    pub const fn take_have(&mut self) -> Option<u32> {
        self.have.take()
    }

    /// Whether the PC said since this was last asked that it wants the screen,
    /// or not any more.
    pub const fn take_screen(&mut self) -> Option<bool> {
        self.screen.take()
    }

    /// Whether the PC has all of it, and nothing is on its way.
    #[must_use]
    pub fn settled(&self) -> bool {
        self.link != 0
            && self.going.is_none()
            && self.told.is_some()
            && self.told == self.seen.map(|s| s.1)
    }

    /// Whether the PC changed records since this was last asked.
    pub const fn changed(&mut self) -> bool {
        core::mem::replace(&mut self.took, false)
    }

    /// A pass at `now` (ms): what came taken, what is asked for sent as
    /// far as it goes. `card`: the card's number.
    pub fn step(&mut self, line: &mut impl Line, store: &mut Store<'_>, card: u32, now: u64) {
        let link = line.there();
        if link != self.link {
            (self.link, self.told, self.going) = (link, None, None);
            self.sure = false;
        }
        if link == 0 {
            return;
        }
        let Some(mut at) = self.place(store, now) else {
            return;
        };
        let said = line.said();
        if let Some((Kind::Have, b)) = said {
            self.have = <[u8; 4]>::try_from(b).ok().map(u32::from_le_bytes);
        } else if let Some((Kind::Screen, b)) = said {
            self.screen = Some(b == [1]);
        } else if let Some((kind, b)) = said
            && let Some((p, more)) = live::place(b)
        {
            let p = Place {
                generation: p[0],
                used: p[1],
                crc: p[2],
            };
            match kind {
                Kind::Want => {
                    (self.said, self.sure) = (now, false);
                    // (up to where it was told: what came since is told next)
                    let from = store.since(p).map_or(0, |_| p.used);
                    self.going = self.told.map(|to| (from, to));
                }
                Kind::Log => {
                    // (refused: it lacks what was written here meanwhile,
                    // and where this stands now tells it so)
                    (self.said, self.sure) = (now, false);
                    if at == p {
                        // (what it adds to, it has)
                        self.tally.has(store, p, now);
                    }
                    let took = store.take(p, more).is_ok();
                    self.took |= took;
                    self.told = None;
                    let Some(now_at) = self.place(store, now) else {
                        return;
                    };
                    at = now_at;
                    if took {
                        self.tally.add(store.moved_since(p), true, now);
                        self.tally.had = Some(at);
                    }
                }
                _ => {}
            }
        }
        while let Some((from, to)) = self.going {
            let log = store.log();
            let part = (from as usize).min(log.len())..(to.used as usize).min(log.len());
            if at.generation != to.generation || at.used < to.used || part.is_empty() {
                // packed meanwhile, or nothing to send: said again
                (self.going, self.told) = (None, None);
                break;
            }
            let part = &log[part];
            let part = &part[..part.len().min(live::BITE)];
            let mut b = [0u8; live::BITE.div_ceil(3) * 4];
            let Some(data) = live::words(part, &mut b) else {
                break;
            };
            if !line.ask(&Do::Tail { from, data }) {
                break;
            }
            self.said = now;
            let from = from + part.len() as u32;
            self.going = (from < to.used).then_some((from, to));
        }
        if self.going.is_none()
            && self.told != Some(at)
            && (self.told.is_none() || now.saturating_sub(self.moved) >= SETTLE_MS)
            && line.ask(&Do::Stand {
                at: stand(at),
                card,
            })
        {
            (self.told, self.said, self.sure) = (Some(at), now, false);
        }
        // (told, and nothing asked for since: it has it all)
        if !self.sure
            && self.going.is_none()
            && self.told == Some(at)
            && now.saturating_sub(self.said) >= SETTLE_MS
        {
            self.tally.has(store, at, now);
            self.sure = true;
        }
    }

    /// Where the store stands (worked out only when it changed).
    fn place(&mut self, store: &Store<'_>, now: u64) -> Option<Place> {
        match self.seen {
            Some((n, at)) if n == store.changes() => Some(at),
            _ => {
                let at = store.place()?;
                (self.seen, self.moved) = (Some((store.changes(), at)), now);
                Some(at)
            }
        }
    }
}

/// What [`When`] looks at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sight {
    /// The time (ms).
    pub now: u64,
    /// Wi-Fi has an address.
    pub net: bool,
    /// On the dock's power.
    pub dock: bool,
    /// The screen on (not the standby face, not asleep): someone is using
    /// the X51v.
    pub awake: bool,
    /// The connection is the organizer's ([`When::step`]'s last answer,
    /// unless a station took it).
    pub open: bool,
    /// It is up ([`Line::there`]).
    pub there: bool,
    /// [`Live::settled`].
    pub settled: bool,
    /// The store's count of changes.
    pub changes: u32,
}

/// When the organizer wants the connection. On the dock's power it is held,
/// and on the battery while the screen is on (kit os-0041: the user, on
/// Wi-Fi, saw LegacySync say "Not connected" 12 s after each sync; an idle
/// link under Wi-Fi's power save costs little beside the lit screen). With
/// the screen off the radio is asked for only what there is to say: as
/// Wi-Fi comes up, once the records changed and were left alone, and each
/// half hour the network is up anyway; then it is let go. A PC that isn't
/// there is asked again later and later.
#[derive(Clone, Copy, Debug, Default)]
pub struct When {
    /// The count the PC has.
    has: Option<u32>,
    /// The count last seen, and since when.
    seen: (u32, u64),
    /// Asked for at, and quiet since.
    opened: u64,
    quiet: Option<u64>,
    /// It was wanted at the last pass.
    was: bool,
    /// Not before this, and how long the next wait is.
    next: u64,
    wait: u64,
    /// The last PC looked for didn't answer.
    missed: bool,
}

impl When {
    /// A PC that doesn't answer is given up for now after this (ms).
    pub const REACH_MS: u64 = 20_000;
    /// Kept this long once both are the same: what the PC does with it
    /// comes back over it.
    pub const LINGER_MS: u64 = 12_000;
    /// The first wait after a PC didn't answer, and the longest.
    pub const AGAIN_MS: u64 = 30_000;
    /// On the battery each change must not call a PC that is off.
    pub const LONGEST_MS: u64 = 30 * 60_000;
    /// What the PC changed is asked for this often on the battery.
    pub const EVERY_MS: u64 = 30 * 60_000;

    /// Nothing seen yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            has: None,
            seen: (0, 0),
            opened: 0,
            quiet: None,
            was: false,
            next: 0,
            wait: Self::AGAIN_MS,
            missed: false,
        }
    }

    /// Whether the PC was looked for and didn't answer, and wasn't there
    /// since (R940).
    #[must_use]
    pub const fn missed(&self) -> bool {
        self.missed
    }

    /// Whether it is to be open now.
    pub fn step(&mut self, s: Sight) -> bool {
        if !s.net {
            *self = Self::new();
            return false;
        }
        if s.changes != self.seen.0 {
            self.seen = (s.changes, s.now);
        }
        if self.was && !s.open {
            // a station took it, or it couldn't be opened
            self.later(s.now);
        }
        self.was = if s.open {
            self.keep(s)
        } else {
            let rested = s.now.saturating_sub(self.seen.1) >= SETTLE_MS;
            let news = self.has != Some(s.changes) && (rested || self.has.is_none());
            let due = s.dock || s.awake || news || s.now >= self.opened + Self::EVERY_MS;
            if due && s.now >= self.next {
                (self.opened, self.quiet) = (s.now, None);
                true
            } else {
                false
            }
        };
        self.was
    }

    /// Whether the open one stays.
    fn keep(&mut self, s: Sight) -> bool {
        if !s.there {
            let gone = s.now.saturating_sub(self.opened) >= Self::REACH_MS;
            if gone {
                self.missed = true;
                self.later(s.now);
            }
            return !gone;
        }
        (self.wait, self.missed) = (Self::AGAIN_MS, false);
        if !s.settled {
            // (lost from here on, it has as long again to come back)
            (self.opened, self.quiet) = (s.now, None);
            return true;
        }
        self.has = Some(s.changes);
        let quiet = *self.quiet.get_or_insert(s.now);
        self.opened = s.now;
        s.dock || s.awake || s.now.saturating_sub(quiet) < Self::LINGER_MS
    }

    /// Asked for by hand (R940): no wait before the next try.
    pub const fn soon(&mut self) {
        (self.next, self.wait, self.has) = (0, Self::AGAIN_MS, None);
        (self.missed, self.was) = (false, false);
    }

    fn later(&mut self, now: u64) {
        self.next = now + self.wait;
        self.wait = (self.wait * 2).min(Self::LONGEST_MS);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A minute-by-minute life: `there` says whether the PC answers.
    struct Day {
        w: When,
        s: Sight,
        opens: u32,
        open_ms: u64,
    }

    impl Day {
        fn new(dock: bool) -> Self {
            let s = Sight {
                now: 0,
                net: true,
                dock,
                awake: false,
                open: false,
                there: false,
                settled: false,
                changes: 1,
            };
            Self {
                w: When::new(),
                s,
                opens: 0,
                open_ms: 0,
            }
        }
        fn run(&mut self, ms: u64, pc: bool) {
            for _ in 0..ms / 100 {
                self.s.now += 100;
                let on = self.w.step(self.s);
                self.opens += u32::from(on && !self.s.open);
                self.open_ms += u64::from(on) * 100;
                self.s.open = on;
                self.s.there = on && pc;
                self.s.settled = self.s.there;
            }
        }
    }

    #[test]
    fn on_the_dock_it_is_held() {
        let mut d = Day::new(true);
        d.run(3_600_000, true);
        assert_eq!(d.opens, 1);
        assert!(d.s.open);
    }

    /// R940: "can't be found" only after a look that failed, gone the moment
    /// it is there, and Sync looks at once whatever the wait had grown to.
    #[test]
    fn a_pc_not_found_is_said_and_sync_looks_again_at_once() {
        let mut d = Day::new(true);
        d.run(5_000, false);
        assert!(!d.w.missed(), "still being looked for");
        d.run(60 * 60_000, false);
        assert!(d.w.missed() && !d.s.open);
        let n = d.opens;
        d.w.soon();
        assert!(!d.w.missed());
        d.run(200, true);
        assert_eq!((d.opens, d.s.open), (n + 1, true));
        d.run(1_000, true);
        assert!(!d.w.missed());
    }

    #[test]
    fn on_the_battery_it_says_what_there_is_and_lets_go() {
        let mut d = Day::new(false);
        d.run(60_000, true);
        assert_eq!((d.opens, d.s.open), (1, false));
        // a note being typed: one connection, once it is left alone
        for _ in 0..50 {
            d.s.changes += 1;
            d.run(500, true);
        }
        assert_eq!(d.opens, 1);
        d.run(60_000, true);
        assert_eq!((d.opens, d.s.open), (2, false));
        // and the PC's own changes each half hour
        d.run(When::EVERY_MS + 60_000, true);
        assert_eq!(d.opens, 3);
        // the radio held for it seconds an hour, not minutes
        assert!(d.open_ms < 45_000, "{}", d.open_ms);
    }

    #[test]
    fn on_the_battery_with_the_screen_on_it_is_held() {
        // kit os-0041: "Not connected" 12 s after each sync while the
        // user used the X51v on Wi-Fi; held while the screen is on, let
        // go once off
        let mut d = Day::new(false);
        d.s.awake = true;
        d.run(10 * 60_000, true);
        assert_eq!(d.opens, 1);
        assert!(d.s.open);
        d.s.awake = false;
        d.run(60_000, true);
        assert!(!d.s.open, "kept with the screen off");
    }

    #[test]
    fn a_pc_that_is_off_is_asked_less_and_less() {
        let mut d = Day::new(false);
        for _ in 0..24 * 60 {
            d.s.changes += 1;
            d.run(60_000, false);
        }
        assert!(d.opens < 60, "{}", d.opens);
        // back: within the longest wait it is found, and all is well
        d.run(When::LONGEST_MS + 60_000, true);
        assert_eq!(d.w.has, Some(d.s.changes));
    }

    #[test]
    fn a_station_in_its_place_or_no_network_is_no_loop() {
        let mut d = Day::new(true);
        d.run(10_000, true);
        for _ in 0..600 {
            // (something else has the connection)
            (d.s.open, d.s.there, d.s.settled) = (false, false, false);
            d.run(100, false);
        }
        assert!(d.opens < 8, "{}", d.opens);
        d.s.net = false;
        d.run(1_000, true);
        assert!(!d.s.open);
        d.s.net = true;
        let n = d.opens;
        d.run(1_000, true);
        assert_eq!(d.opens, n + 1, "a new network is tried at once");
    }
}
