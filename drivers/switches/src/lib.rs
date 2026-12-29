//! The X51v's buttons and switches that aren't on the keypad controller:
//! the power button, the hold switch, the battery's latch and the button on
//! a headset's cord. Written from `docs/hw/keypad.md` and `docs/hw/audio.md`.
//!
//! Levels and times in, what happened out: no register is touched here, so
//! every rule is tested on the PC. Times are milliseconds that may wrap.
//!
//! **Rule 0.** Dell reads each of these in a different driver and believes
//! the line outright. Ours is one place, and a switch that can take the
//! device away from its owner (hold, the latch) is believed only after its
//! line has been seen at rest: a line stuck or not wired (another board
//! revision, the emulator) can never lock the buttons. Dell's headset
//! button is one key; ours tells one, two and three presses apart. Dell
//! wakes on the power button's release; ours on the press.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

/// The power button (1 = pressed).
pub const POWER_GPIO: u8 = 0;
/// The hold switch (0 = held).
pub const HOLD_GPIO: u8 = 52;
/// The headset's cord: its microphone at rest (0), its button pressed (1).
/// Valid only while the codec has power.
pub const CORD_GPIO: u8 = 96;
/// The infrared transceiver's shutdown (1 = off; docs/hw/serial.md).
pub const IR_OFF_GPIO: u8 = 81;
/// The SD slot's card detect (0 = a card in; docs/hw/sd.md).
pub const SD_DETECT_GPIO: u8 = 12;
/// The SD card's lock tab (1 = locked).
pub const SD_LOCK_GPIO: u8 = 27;
/// The two lines that say what is on the dock connector
/// (docs/hw/serial.md); both high is nothing.
pub const ATTACHED_GPIOS: [u8; 2] = [86, 87];
/// The CPLD's status register the battery latch reads in.
pub const LATCH_REG: usize = 0x04;
/// The latch's bit there (set = open).
pub const LATCH_BIT: u16 = 0x0100;

/// Whether `ms` have passed from `since` to `now` (which may have wrapped).
const fn passed(now: u32, since: u32, ms: u32) -> bool {
    now.wrapping_sub(since) >= ms
}

/// A line believed once it has kept its level for a while.
#[derive(Clone, Copy, Debug, Default)]
struct Steady {
    level: bool,
    /// The other level, since when.
    moving: Option<u32>,
}

impl Steady {
    /// The line reads `level` at `now`: true when that is news, the line
    /// having kept it for `ms`.
    fn update(&mut self, now: u32, level: bool, ms: u32) -> bool {
        if level == self.level {
            self.moving = None;
            return false;
        }
        let since = *self.moving.get_or_insert(now);
        if passed(now, since, ms) {
            self.level = level;
            self.moving = None;
            return true;
        }
        false
    }
}

/// What the power button asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerAct {
    /// Off (a press let go).
    Off,
    /// On again (pressed while off: at once, not on the release).
    Wake,
    /// Held: the light off, or on again.
    Light,
}

/// The power button.
#[derive(Clone, Copy, Debug, Default)]
pub struct Power {
    /// Pressed since; whether the press has done its job already.
    down: Option<(u32, bool)>,
    /// The last release (a bounce's edges after it are not a press).
    up_at: Option<u32>,
}

impl Power {
    /// Held this long, the button is the light's (Dell's 2 s).
    pub const HOLD_MS: u32 = 2_000;
    /// Edges this soon after a release are the contact's bounce.
    pub const BOUNCE_MS: u32 = 60;

    /// The line at `now`. `edge`: it moved since the last look (the GPIO
    /// controller's latch), so a press shorter than a look still counts.
    /// `off`: the device is off, as the caller has it.
    pub fn update(&mut self, now: u32, level: bool, edge: bool, off: bool) -> Option<PowerAct> {
        let bounce = self.up_at.is_some_and(|t| !passed(now, t, Self::BOUNCE_MS));
        match (self.down, level) {
            (None, true) if !bounce => {
                self.down = Some((now, off));
                off.then_some(PowerAct::Wake)
            }
            // pressed and let go between two looks
            (None, false) if edge && !bounce => {
                self.up_at = Some(now);
                Some(if off { PowerAct::Wake } else { PowerAct::Off })
            }
            (Some((since, false)), true) if passed(now, since, Self::HOLD_MS) => {
                self.down = Some((since, true));
                Some(PowerAct::Light)
            }
            (Some((_, done)), false) => {
                self.down = None;
                self.up_at = Some(now);
                (!done).then_some(PowerAct::Off)
            }
            _ => None,
        }
    }

    /// The button was someone else's until now (a game's way out): what is
    /// still held, or just let go, asks nothing.
    pub fn taken(&mut self, now: u32, level: bool) {
        self.down = level.then_some((now, true));
        self.up_at = Some(now);
    }

    /// Whether the button is down (the caller looks again soon).
    #[must_use]
    pub const fn is_down(&self) -> bool {
        self.down.is_some()
    }
}

/// Power and the D-pad's centre together: the way to the touch screen's
/// alignment when touches land too far off to get there by them.
///
/// Rule 0: Dell's list of pairs is searched on every key by a driver of its
/// own; this is one comparison, and the button given up to the pair does
/// nothing else, however the two are let go.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pair {
    made: bool,
}

impl Pair {
    /// The two buttons as they are: `true` once, as both are down.
    pub fn update(&mut self, power: bool, centre: bool) -> bool {
        let now = power && centre && !self.made;
        // over only when both are up: one let go first is not a press of
        // the other
        self.made = now || self.made && (power || centre);
        now
    }

    /// Whether the centre's press is the pair's (nobody else is given it).
    #[must_use]
    pub const fn holds(&self) -> bool {
        self.made
    }
}

/// A switch that rests at one level, believed only after it was seen there.
#[derive(Clone, Copy, Debug, Default)]
struct Guarded {
    seen_rest: bool,
    on: Steady,
}

impl Guarded {
    fn update(&mut self, now: u32, on: bool, ms: u32) -> Option<bool> {
        self.seen_rest |= !on;
        if !self.seen_rest {
            return None;
        }
        self.on.update(now, on, ms).then_some(on)
    }
}

/// The hold switch: while on, no button or touch reaches the OS (power
/// still does).
#[derive(Clone, Copy, Debug, Default)]
pub struct Hold(Guarded);

impl Hold {
    /// A slide switch's contacts settle well inside this.
    pub const SETTLE_MS: u32 = 20;

    /// GPIO52's level at `now`: `Some` when the switch moved, with whether
    /// it is on.
    pub fn update(&mut self, now: u32, level: bool) -> Option<bool> {
        self.0.update(now, !level, Self::SETTLE_MS)
    }

    /// Whether the switch is on.
    #[must_use]
    pub const fn on(&self) -> bool {
        self.0.on.level
    }
}

/// The battery's latch.
#[derive(Clone, Copy, Debug, Default)]
pub struct Latch(Guarded);

impl Latch {
    /// Open this long before it is believed. Dell waits 50 ms; what follows
    /// here only saves, so sooner is safer.
    pub const SETTLE_MS: u32 = 20;

    /// The CPLD's `0x04` at `now`: `Some(true)` as the latch opens,
    /// `Some(false)` as it closes.
    pub fn update(&mut self, now: u32, status: u16) -> Option<bool> {
        // a bus that isn't answering reads all ones: no latch
        if status == 0xFFFF {
            return None;
        }
        self.0.update(now, status & LATCH_BIT != 0, Self::SETTLE_MS)
    }
}

/// The SD slot: whether a card is in, once its contacts have settled.
#[derive(Clone, Copy, Debug, Default)]
pub struct Slot {
    /// As it was at the start; then what moves is news.
    began: bool,
    card: Steady,
    /// The card's lock tab.
    lock: Steady,
    /// The tab looked at once.
    looked: bool,
    /// The card has left since the start: another may be in now.
    left: bool,
    /// The contacts moved, last at this time: looked at once they rest.
    moved: Option<u32>,
}

impl Slot {
    /// A card sliding in or out chatters its switch this long at most.
    pub const SETTLE_MS: u32 = 200;

    /// GPIO12's level at `now`: `Some` when a card came (`true`) or went.
    /// `edge`: the line moved since the last look, or since it was first
    /// watched, so a card swapped between two looks, or in a game, is seen
    /// though the level is the same.
    pub fn update(&mut self, now: u32, level: bool, edge: bool) -> Option<bool> {
        if !self.began {
            self.began = true;
            self.card.level = !level;
        }
        // (at the first look too: the line is watched from before the card
        // was first read, and it may have been changed since)
        if edge {
            self.moved = Some(now);
            self.left = true;
        }
        if let Some(since) = self.moved {
            if !passed(now, since, Self::SETTLE_MS) {
                return None;
            }
            self.moved = None;
            self.card = Steady {
                level: !level,
                ..Steady::default()
            };
            return Some(!level);
        }
        let news = self
            .card
            .update(now, !level, Self::SETTLE_MS)
            .then_some(!level);
        self.left |= news == Some(false);
        news
    }

    /// GPIO27's level at `now`, looked at after [`update`](Self:update):
    /// `Some(true)` when the card in the slot is found locked. An empty
    /// slot's tab reads anything and is not looked at.
    pub fn tab(&mut self, now: u32, level: bool) -> Option<bool> {
        let level = level && self.card.level;
        if !self.looked {
            // at the start the card has long been still: believed at once,
            // before anything is saved to it
            self.looked = true;
            self.lock.level = level;
            return level.then_some(true);
        }
        self.lock
            .update(now, level, Self::SETTLE_MS)
            .then_some(level)
    }

    /// The card in the slot is the one the system started with.
    pub const fn known(&mut self) {
        self.left = false;
    }

    /// Whether the contacts have just moved (the caller looks again soon).
    #[must_use]
    pub const fn busy(&self) -> bool {
        self.moved.is_some() || self.card.moving.is_some()
    }

    /// Whether the slot was empty at any look since the card was last
    /// known, settled or not: a CompactFlash card put in answers at once,
    /// so nothing may wait for the contacts to rest.
    pub fn left_now(&mut self, level: bool) -> bool {
        self.left |= self.began && self.card.level && level;
        self.left
    }

    /// Whether the card's own lock tab is on.
    #[must_use]
    pub const fn locked(&self) -> bool {
        self.lock.level
    }

    /// Whether the card must not be written: locked by its tab, or not
    /// surely the card the system started with.
    #[must_use]
    pub const fn no_writes(&self) -> bool {
        self.lock.level || self.left
    }
}

/// What is on the dock connector, as its two lines say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Attached {
    /// Nothing, or a cradle these lines don't tell (USB's own link does).
    #[default]
    Nothing,
    /// A serial cradle.
    SerialCradle,
    /// The snap-on keyboard.
    Keyboard,
    /// A debug cable, by Dell's name; what most of the X51v's saved logs read
    /// (docs/hw/serial.md), and an X50v in its USB cradle: never the serial
    /// port's.
    DebugCable,
}

impl Attached {
    /// From GPIO86's and GPIO87's levels.
    #[must_use]
    pub const fn of(levels: [bool; 2]) -> Self {
        match levels {
            [true, true] => Self::Nothing,
            [true, false] => Self::SerialCradle,
            [false, true] => Self::Keyboard,
            [false, false] => Self::DebugCable,
        }
    }

    /// Whether it wants the serial port joined to the connector.
    #[must_use]
    pub const fn wants_port(self) -> bool {
        matches!(self, Self::SerialCradle | Self::Keyboard)
    }
}

/// The dock connector watched.
///
/// Rule 0: Dell waits 5 ms, then 50 ms, and reads the lines once: a pin that
/// touches late is taken for another attachment. Here the pair must hold one
/// answer for the whole wait, and any change begins it again.
#[derive(Clone, Copy, Debug, Default)]
pub struct Dock {
    on: Attached,
    /// Another answer, since when.
    moving: Option<(Attached, u32)>,
}

impl Dock {
    /// One answer kept this long is believed (Dell's two waits together).
    pub const SETTLE_MS: u32 = 55;

    /// The lines at `now`: `Some` when what is attached changed. One that
    /// was on at the start is news too: it has to be served.
    pub fn update(&mut self, now: u32, levels: [bool; 2]) -> Option<Attached> {
        let is = Attached::of(levels);
        if is == self.on {
            self.moving = None;
            return None;
        }
        match self.moving {
            Some((to, since)) if to == is => {
                if !passed(now, since, Self::SETTLE_MS) {
                    return None;
                }
                self.on = is;
                self.moving = None;
                Some(is)
            }
            _ => {
                self.moving = Some((is, now));
                None
            }
        }
    }

    /// Whether an answer is settling (the caller looks again soon).
    #[must_use]
    pub const fn busy(&self) -> bool {
        self.moving.is_some()
    }
}

/// How long a headset's button goes on being heard with nothing playing.
///
/// The sound chip sleeps a few seconds after a song is held up, and its
/// button can't be read without it: a press would pause a song and never
/// start it again. A press keeps the chip awake for the next one.
#[derive(Clone, Copy, Debug, Default)]
pub struct Heard(Option<u32>);

impl Heard {
    /// Awake this long after a press: a stop to talk, not an evening (the
    /// awake chip takes 10 to 35 mA, docs/hw/audio.md).
    pub const KEEP_MS: u32 = 600_000;

    /// Whether a press is being kept.
    #[must_use]
    pub const fn on(self) -> bool {
        self.0.is_some()
    }

    /// Whether the sound chip is to stay awake at `now`. `pressed`: the
    /// button just was; `gone`: the chip is awake and says no plug is in;
    /// `off`: the device is off.
    pub fn update(&mut self, now: u32, pressed: bool, gone: bool, off: bool) -> bool {
        if pressed {
            self.0 = Some(now);
        }
        if gone || off || self.0.is_some_and(|t| passed(now, t, Self::KEEP_MS)) {
            self.0 = None;
        }
        self.0.is_some()
    }
}

/// The button on a headset's cord.
#[derive(Clone, Copy, Debug, Default)]
pub struct Cord {
    /// The microphone seen at rest since: a plug without one reads as
    /// pressed for as long as it is in, and is never a button.
    ready: Option<u32>,
    line: Steady,
    /// Pressed since.
    down: Option<u32>,
    /// Presses so far, the last one's release.
    clicks: (u8, u32),
}

impl Cord {
    /// The line believed after this (Dell's 50 ms).
    pub const SETTLE_MS: u32 = 50;
    /// The microphone at rest this long before the button counts: a plug
    /// sliding in passes its contacts over each other (Dell's 500 ms).
    pub const PLUG_MS: u32 = 500;
    /// Longer than this is no press.
    pub const PRESS_MS: u32 = 800;
    /// Another press within this belongs to the same ask.
    pub const NEXT_MS: u32 = 350;

    /// The lines at `now` (`jack`: a plug is in and the codec has power;
    /// `line`: GPIO96): the presses made, once no more can follow, 1 to 3.
    pub fn update(&mut self, now: u32, jack: bool, line: bool) -> Option<u8> {
        if !jack {
            *self = Self::default();
            return None;
        }
        let Some(rest) = self.ready else {
            // not yet at rest: from now while low
            if !line {
                self.ready = Some(now);
            }
            return None;
        };
        if !passed(now, rest, Self::PLUG_MS) {
            if line {
                self.ready = None;
            }
            return None;
        }
        if self.line.update(now, line, Self::SETTLE_MS) {
            if line {
                self.down = Some(now);
            } else if let Some(t) = self.down.take() {
                if passed(now, t, Self::PRESS_MS) {
                    self.clicks = (0, 0);
                } else {
                    self.clicks = (self.clicks.0 + 1, now);
                }
            }
        }
        let (n, at) = self.clicks;
        let settled = self.down.is_none() && self.line.moving.is_none();
        if n >= 3 || n > 0 && settled && passed(now, at, Self::NEXT_MS) {
            self.clicks = (0, 0);
            return Some(n);
        }
        None
    }

    /// Whether a press is being counted (the caller looks again soon).
    #[must_use]
    pub const fn busy(&self) -> bool {
        self.down.is_some() || self.clicks.0 > 0 || self.line.moving.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Near the wrap, so every test crosses it.
    const T: u32 = u32::MAX - 700;

    fn at(ms: u32) -> u32 {
        T.wrapping_add(ms)
    }

    #[test]
    fn a_paused_song_can_be_started_from_the_cord_for_ten_minutes() {
        let mut h = Heard::default();
        assert!(!h.update(at(0), false, false, false), "nothing pressed");
        assert!(h.update(at(100), true, false, false));
        assert!(h.update(at(599_000), false, false, false));
        // another press begins the time again
        assert!(h.update(at(599_500), true, false, false));
        assert!(h.update(at(1_199_000), false, false, false));
        assert!(!h.update(at(1_199_500), false, false, false));
        assert!(
            !h.update(at(1_199_600), false, false, false),
            "and stays so"
        );
        // the plug pulled, or the device turned off
        for (gone, off) in [(true, false), (false, true)] {
            assert!(h.update(at(2_000_000), true, false, false));
            assert!(!h.update(at(2_000_100), false, gone, off));
            assert!(!h.update(at(2_000_200), false, false, false));
        }
    }

    #[test]
    fn a_press_let_go_is_off_and_a_press_while_off_wakes_at_once() {
        let mut p = Power::default();
        assert_eq!(p.update(at(0), true, true, false), None);
        assert!(p.is_down());
        assert_eq!(p.update(at(200), false, true, false), Some(PowerAct::Off));
        assert_eq!(p.update(at(1000), true, true, true), Some(PowerAct::Wake));
        // the caller is awake now: this press's release is not another off,
        // and holding on is not the light
        assert_eq!(p.update(at(3500), true, false, false), None);
        assert_eq!(p.update(at(3600), false, true, false), None);
    }

    #[test]
    fn held_two_seconds_is_the_light_once_and_not_off() {
        let mut p = Power::default();
        assert_eq!(p.update(at(0), true, true, false), None);
        assert_eq!(p.update(at(1999), true, false, false), None);
        assert_eq!(
            p.update(at(2000), true, false, false),
            Some(PowerAct::Light)
        );
        assert_eq!(p.update(at(5000), true, false, false), None);
        assert_eq!(p.update(at(5100), false, true, false), None);
    }

    #[test]
    fn power_and_the_centre_are_one_ask_and_neither_does_its_own_job() {
        let (mut p, mut pair) = (Power::default(), Pair::default());
        assert_eq!(p.update(at(0), true, true, false), None);
        assert!(!pair.update(p.is_down(), false));
        assert!(pair.update(p.is_down(), true));
        p.taken(at(100), true);
        assert!(!pair.update(p.is_down(), true) && pair.holds());
        // held on past the light's two seconds, then let go: nothing more
        assert_eq!(p.update(at(3000), true, false, false), None);
        assert_eq!(p.update(at(3100), false, true, false), None);
        assert!(!pair.update(p.is_down(), true) && pair.holds());
        assert!(!pair.update(false, false) && !pair.holds());
        assert_eq!(p.update(at(4000), true, true, false), None);
        assert_eq!(p.update(at(4100), false, true, false), Some(PowerAct::Off));
    }

    #[test]
    fn a_press_between_two_looks_counts_and_a_bounce_does_not() {
        let mut p = Power::default();
        assert_eq!(p.update(at(0), false, false, false), None);
        assert_eq!(p.update(at(50), false, true, false), Some(PowerAct::Off));
        // the contact bouncing after the release, seen both ways
        assert_eq!(p.update(at(60), false, true, true), None);
        assert_eq!(p.update(at(70), true, true, true), None);
        assert_eq!(p.update(at(80), false, true, true), None);
        assert_eq!(p.update(at(300), false, true, true), Some(PowerAct::Wake));
    }

    #[test]
    fn the_press_that_left_a_game_asks_nothing_after_it() {
        // still held as the game ends
        let mut p = Power::default();
        p.taken(at(0), true);
        assert_eq!(p.update(at(10), true, true, false), None);
        assert_eq!(p.update(at(2500), true, false, false), None);
        assert_eq!(p.update(at(2600), false, true, false), None);
        assert_eq!(p.update(at(3000), true, true, false), None);
        assert_eq!(p.update(at(3100), false, true, false), Some(PowerAct::Off));
        // let go before it ended
        let mut p = Power::default();
        p.taken(at(0), false);
        assert_eq!(p.update(at(10), false, true, false), None);
    }

    #[test]
    fn hold_is_low_and_only_after_it_was_seen_off() {
        let mut stuck = Hold::default();
        for ms in 0..500 {
            assert_eq!(stuck.update(at(ms), false), None);
        }
        assert!(!stuck.on(), "a line never seen at rest locks nothing");
        let mut h = Hold::default();
        assert_eq!(h.update(at(0), true), None);
        assert_eq!(h.update(at(10), false), None);
        assert_eq!(h.update(at(30), false), Some(true));
        assert!(h.on());
        // a bounce while it stays on
        assert_eq!(h.update(at(40), true), None);
        assert_eq!(h.update(at(45), false), None);
        assert!(h.on());
        assert_eq!(h.update(at(100), true), None);
        assert_eq!(h.update(at(120), true), Some(false));
        assert!(!h.on());
    }

    #[test]
    fn the_latch_opens_and_closes_by_its_own_bit() {
        let mut l = Latch::default();
        // the levels the X51v reads with the latch closed
        assert_eq!(l.update(at(0), 0x00A0), None);
        assert_eq!(l.update(at(10), 0x01A0), None);
        assert_eq!(l.update(at(30), 0x01A0), Some(true));
        assert_eq!(l.update(at(40), 0xFFFF), None, "no answer is no latch");
        assert_eq!(l.update(at(50), 0x00A2), None);
        assert_eq!(l.update(at(70), 0x00A2), Some(false));
        let mut never = Latch::default();
        assert_eq!(never.update(at(0), 0x0100), None);
        assert_eq!(never.update(at(100), 0x0100), None);
    }

    #[test]
    fn a_card_out_and_in_is_news_once_settled_and_the_start_is_not() {
        let mut s = Slot::default();
        assert_eq!(s.update(at(0), false, false), None, "in at the start");
        assert_eq!(s.update(at(100), true, false), None);
        assert_eq!(s.update(at(150), false, false), None, "a chatter");
        assert_eq!(s.update(at(200), true, false), None);
        assert_eq!(s.update(at(400), true, false), Some(false));
        assert_eq!(s.update(at(900), false, false), None);
        assert_eq!(s.update(at(1100), false, false), Some(true));
        let mut empty = Slot::default();
        assert_eq!(empty.update(at(0), true, false), None);
        assert_eq!(empty.update(at(5000), true, false), None);
    }

    #[test]
    fn a_compact_flash_card_is_let_go_at_the_first_look_without_it() {
        let mut s = Slot::default();
        assert!(!s.left_now(true), "nothing known yet");
        s.update(at(0), false, false);
        assert!(!s.left_now(false));
        assert!(s.left_now(true), "at once");
        assert_eq!(s.update(at(10), true, false), None);
        assert!(s.busy());
        assert!(s.left_now(false), "and for good, whatever is in now");
        // a slot empty from the start has no card to lose
        let mut empty = Slot::default();
        empty.update(at(0), true, false);
        assert!(!empty.left_now(true));
    }

    #[test]
    fn a_card_swapped_between_two_looks_is_seen_though_the_level_is_the_same() {
        let mut s = Slot::default();
        s.update(at(0), false, false);
        assert!(!s.no_writes());
        assert_eq!(s.update(at(500), false, true), None);
        assert!(s.no_writes() && s.busy(), "at once");
        // it chatters on: the wait starts again
        assert_eq!(s.update(at(600), true, true), None);
        assert_eq!(s.update(at(799), false, false), None);
        assert_eq!(s.update(at(800), false, false), Some(true));
        assert!(s.no_writes() && !s.busy(), "until it is known");
        s.known();
        assert!(!s.no_writes());
        assert_eq!(s.update(at(900), true, true), None);
        assert_eq!(s.update(at(1100), true, false), Some(false));
        assert_eq!(s.update(at(2000), true, false), None, "said once");
    }

    #[test]
    fn a_card_swapped_while_the_system_starts_is_seen_at_the_first_look() {
        let mut s = Slot::default();
        assert_eq!(s.update(at(0), false, true), None);
        assert!(s.no_writes() && s.busy(), "at once");
        assert_eq!(s.update(at(200), false, false), Some(true));
        assert!(s.no_writes(), "until it is known");
    }

    #[test]
    fn a_locked_card_and_one_that_left_are_never_written() {
        let mut s = Slot::default();
        s.update(at(0), false, false);
        assert_eq!(s.tab(at(0), true), Some(true), "at once at the start");
        assert!(s.no_writes());
        assert_eq!(s.tab(at(100), false), None);
        assert_eq!(s.tab(at(300), false), Some(false), "slid open in the slot");
        assert!(!s.no_writes());
        s.update(at(1000), true, false);
        s.update(at(1200), true, false);
        assert!(s.no_writes());
        assert_eq!(
            s.tab(at(1300), true),
            None,
            "an empty slot's tab says nothing"
        );
        s.update(at(2000), false, false);
        s.update(at(2200), false, false);
        assert!(s.no_writes(), "another may be in now");
    }

    #[test]
    fn an_attachment_is_believed_only_once_both_lines_agree_for_the_whole_wait() {
        let mut d = Dock::default();
        assert_eq!(d.update(at(0), [true, true]), None);
        // a serial cradle whose first pin touches late: the keyboard and the
        // debug cable go by and neither is believed
        assert_eq!(d.update(at(10), [false, true]), None);
        assert_eq!(d.update(at(50), [false, false]), None);
        assert!(d.busy());
        assert_eq!(d.update(at(70), [true, false]), None);
        assert_eq!(d.update(at(124), [true, false]), None);
        assert_eq!(
            d.update(at(125), [true, false]),
            Some(Attached::SerialCradle)
        );
        assert!(!d.busy());
        // a rattle in the cradle is no news
        assert_eq!(d.update(at(900), [true, true]), None);
        assert_eq!(d.update(at(930), [true, false]), None);
        assert_eq!(d.update(at(990), [true, false]), None);
        // taken out
        assert_eq!(d.update(at(1000), [true, true]), None);
        assert_eq!(d.update(at(1055), [true, true]), Some(Attached::Nothing));
    }

    #[test]
    fn what_is_on_at_the_start_is_told() {
        let mut d = Dock::default();
        assert_eq!(d.update(at(0), [false, true]), None);
        assert_eq!(d.update(at(60), [false, true]), Some(Attached::Keyboard));
    }

    /// Runs the cord's line (`(from, level)` pairs) a look every 10 ms.
    fn cord(line: &[(u32, bool)], until: u32) -> Vec<u8> {
        let mut c = Cord::default();
        (0..until)
            .step_by(10)
            .filter_map(|ms| {
                let level = line.iter().rev().find(|(f, _)| *f <= ms).unwrap().1;
                c.update(at(ms), true, level)
            })
            .collect()
    }

    #[test]
    fn one_two_and_three_presses_are_told_apart() {
        let one = [(0, false), (1000, true), (1150, false)];
        assert_eq!(cord(&one, 3000), [1]);
        let two = [
            (0, false),
            (1000, true),
            (1150, false),
            (1300, true),
            (1450, false),
        ];
        assert_eq!(cord(&two, 3000), [2]);
        let three = [
            (0, false),
            (1000, true),
            (1150, false),
            (1300, true),
            (1450, false),
            (1600, true),
            (1750, false),
        ];
        assert_eq!(cord(&three, 3000), [3]);
    }

    #[test]
    fn a_plain_plug_a_tap_of_noise_and_a_long_press_are_no_button() {
        assert!(cord(&[(0, true)], 5000).is_empty(), "no microphone");
        assert!(cord(&[(0, false), (1000, true), (1030, false)], 3000).is_empty());
        assert!(cord(&[(0, false), (1000, true), (2500, false)], 4000).is_empty());
        // the plug going in: its contacts pass while it settles
        assert!(cord(&[(0, false), (200, true), (350, false)], 3000).is_empty());
    }

    #[test]
    fn a_plug_pulled_mid_press_is_forgotten() {
        let mut c = Cord::default();
        for ms in (0..1000).step_by(10) {
            assert_eq!(c.update(at(ms), true, false), None);
        }
        for ms in (1000..1100).step_by(10) {
            assert_eq!(c.update(at(ms), true, true), None);
        }
        assert!(c.busy());
        assert_eq!(c.update(at(1100), false, false), None);
        assert!(!c.busy());
    }
}
