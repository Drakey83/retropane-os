//! The drivers' group test, our side (R1330): by itself first the sound and
//! the light, then the parts, then Bluetooth's current and a film by
//! themselves again. The figures it can't see come from the OS's run log, in a
//! build with `RP_TODAY_DRIVERS` (`shell/today/src/image/grouptest.rs`). Any
//! part can be begun from the first page, so a rerun repeats nothing.
//!
//! Touch and buttons as `rp-wmredo` takes them under Windows
//! Mobile (R1151; `tools/wmbench/rp-wmdrivers.c` `parts`): the same five
//! parts, words, crosses, counts and rules, received as any program receives
//! them, so the two systems' figures come from one test.
//!
//! Rule 0: a vendor's touch test is a factory's, run by who wrote it. The
//! user didn't know what our first one asked of the user (2026-12-25), so
//! each part explains itself, starts with the tap and, when it can't be
//! judged, says why and is offered again; it gives a figure only when it
//! can.
//!
//! What it can't see it leaves to the OS's own run log: the time from the
//! pen's and the buttons' interrupt to the program, and presses lost between
//! two looks at the controller. Two differences from Windows Mobile's, both
//! in the log's words: a held pen's place is looked at every tick (~30 ms,
//! there 10), and the longest wait in a drag is between the loop's passes.

#![no_std]
#![forbid(unsafe_code)]

use core::fmt::Write as _;

use rp_app::radio::Ask;
use rp_app::system::{Change, Place, System};
use rp_app::{Bytes, Cmd, Ctx, Event, Frame, H, Key, NetAsk, Program, Rect, Reply, Text, W, kit};

/// The align screen's crosses, as `rp-wmredo`'s. In the page every program
/// has, between the bar and the softkeys: a program that asks for the whole
/// screen isn't drawn (the films' way, `whole.rs`), and the Start menu would
/// stay under the stylus.
const AT: [(i32, i32); 5] = [(48, 64), (432, 64), (48, 576), (432, 576), (240, 320)];
const CROSSES: usize = 10;
const HOLDS: u32 = 3;
const HOLD_MS: u32 = 5_000;
const LANDING_MS: u32 = 300;
const DRAG_MS: u32 = 3_000;
const SLOW: u32 = 20;
const QUICK: u32 = 40;
/// Without a press for so long, a part is over.
const IDLE_MS: u32 = 20_000;
/// After the last press: a doubled one still comes.
const SETTLE_MS: u32 = 700;

/// The apps' own ink, on the page every app has: the light look turns it dark
/// (a white page of the test's own came out dark, its words with it).
const INK: u32 = kit::TEXT;
const AGAIN: Rect = Rect::new(24, 508, 204, 84);
const GO_ON: Rect = Rect::new(252, 508, 204, 84);

struct Part {
    head: &'static str,
    what: &'static [&'static str],
}

/// Presses of the Wireless button asked for: twice round its four steps.
const WIRELESS: u32 = 8;
const WIRELESS_MS: u32 = 5_000;
/// In, out, in, out.
const DOCKS: u32 = 4;
const DOCK_MS: u32 = 6_000;
/// The hold switch's part, at most.
const SWITCH_MS: u32 = 60_000;
/// Nobody there: a part waiting for a tap is left out; soon in a build that
/// is known to run alone (`RP_DRIVERTEST_ALONE=1`, docked all night).
const NOBODY_MS: u32 = if option_env!("RP_DRIVERTEST_ALONE").is_some() {
    4_000
} else {
    180_000
};
/// The first page's wait before it begins by itself.
const START_MS: u32 = 15_000;
/// A sound from the sound off: Windows Mobile's 15 s of quiet and the longest
/// tone (0.68 s). Three of them, then five 50 ms or so after one another.
const QUIET_MS: u32 = 16_000;
const NEXT_MS: u32 = 700;
const FIRSTS: u32 = 3;
const NEXTS: u32 = 5;
/// "Classic beep", 0.6 s.
const TONE: u8 = 5;
/// The long sound (R1151, `sound.underruns`): 20 s of stereo while this
/// program keeps the processor busy, as Dell's was asked (`sound_gaps`).
/// The drivers' test build alone knows it.
const LONG: u8 = 6;
const LONG_MS: u32 = 22_000;
/// Turns of [`busy`]: about 20 ms of the X51v's at 624 MHz.
const BUSY: u32 = if cfg!(target_os = "none") {
    3_000_000
} else {
    10
};
const LIGHT_MS: u32 = 150;
/// Bluetooth off, then on, each.
const RADIO_MS: u32 = 75_000;
/// The OS's own battery run (`draws`) as a part of this test, only when asked
/// for: it puts the 2700G's memory to sleep, which has not run on the X51v,
/// so it has a card and a yes of its own (`RP_DRIVERTEST_BATTERY=1`).
const BATTERY: bool = option_env!("RP_DRIVERTEST_BATTERY").is_some();
/// A join, with room.
const JOIN_MS: u32 = 30_000;
/// Wi-Fi's part at its longest: three joins at 65 s, the sends, a minute
/// listening for the PC.
const AIR_MS: u32 = 300_000;
const FILM_MS: u32 = 8_000;
const FILM_LOOK_MS: u32 = 30_000;
const FILM: &[u8] = b"clip";

/// The first page's places: where the test can begin.
const BEGIN: [&str; 16] = [
    "ALL OF IT",
    "Light",
    "Speeds",
    "Wi-Fi",
    "Battery",
    "Bluetooth",
    "Crosses",
    "Hold still",
    "Circles",
    "Slow presses",
    "Fast presses",
    "Hold switch",
    "Wireless",
    "Dock",
    "Film",
    "New speeds",
];

/// The engines' and the cards' rounds, asked of the OS one at a time (`grouptest::bench`).
/// The SD write order's run alone (R1344): 31 rounds of four passes, then
/// over (`RP_DRIVERTEST_ORDER=both` or `new`, docs/drivers/sd-write-order-card.md).
const ORDER: bool = option_env!("RP_DRIVERTEST_ORDER").is_some();
/// The round that loses over again (R1344, `RP_DRIVERTEST_ORDER=over`), one
/// thing changed in each (`image::grouptest`'s `WAYS`; a letter's low five
/// bits are the round's number).
const OVER: bool = match option_env!("RP_DRIVERTEST_ORDER") {
    Some(s) => matches!(s.as_bytes(), b"over"),
    None => false,
};
/// The sound mixer's rounds alone (`RP_DRIVERTEST_ORDER=mixer`): five whole,
/// one by stage; then the SD card's three, its own files alone written.
const MIXER: bool = match option_env!("RP_DRIVERTEST_ORDER") {
    Some(s) => matches!(s.as_bytes(), b"mixer"),
    None => false,
};
/// The CF card read each way it can be, alone (`RP_DRIVERTEST_ORDER=cf`).
const CF: bool = match option_env!("RP_DRIVERTEST_ORDER") {
    Some(s) => matches!(s.as_bytes(), b"cf"),
    None => false,
};
const ROUNDS: &[&[u8]] = if CF {
    &[b"bench rd 1", b"bench rd 2", b"bench rd 3"]
} else if MIXER {
    &[
        b"bench mixer 1",
        b"bench mixer 3",
        b"bench mixer 5",
        b"bench mixer 7",
        b"bench mixer 9",
        b"bench mixer 2",
        b"bench sd 1",
        b"bench sd 2",
        b"bench sd 3",
    ]
} else if OVER {
    &[
        b"bench over A",
        b"bench over B",
        b"bench over C",
        b"bench over D",
        b"bench over E",
        b"bench over F",
        b"bench over G",
        b"bench over H",
        b"bench over I",
        b"bench over J",
        b"bench over K",
        b"bench over L",
        b"bench over M",
        b"bench over N",
        b"bench over O",
        b"bench over P",
        b"bench over Q",
        b"bench over R",
        b"bench over S",
        b"bench over T",
        b"bench over U",
        b"bench over V",
        b"bench over W",
        b"bench over X",
        b"bench over Y",
        b"bench over Z",
    ]
} else if ORDER {
    &[b"bench order" as &[u8]; 31]
} else {
    &VISIT
};
/// The SD write order's rounds (R1344), before any other write to a card: one
/// that isn't right stops the later ones. 14 of 256 commands: at the 2 in
/// 1,376 lost on 2026-12-28, none lost by luck is 1 in 180.
const ORDERS: usize = 14;
const VISIT: [&[u8]; SPEEDS.len() + ORDERS] = {
    let mut all = [b"bench order" as &[u8]; SPEEDS.len() + ORDERS];
    let mut k = 0;
    while k < SPEEDS.len() {
        all[if k < CARDS { k } else { k + ORDERS }] = SPEEDS[k];
        k += 1;
    }
    all
};
/// "New speeds": bus timings that have not run in the OS, each asked for by
/// the tap and never a part of [`BEGIN`]'s first ("ALL OF IT").
const EXTRA: [&[u8]; 6] = [
    b"bench bus 1",
    b"bench bus 2",
    b"bench bus 3",
    b"bench rd 1",
    b"bench rd 2",
    b"bench rd 3",
];
const SPEEDS: [&[u8]; 25] = [
    b"bench chip 1",
    b"bench chip 2",
    b"bench chip 3",
    b"bench screen 1",
    b"bench screen 2",
    b"bench screen 3",
    b"bench 2d 1",
    b"bench 2d 2",
    b"bench 2d 3",
    b"bench 3d 1",
    b"bench 3d 2",
    b"bench 3d 3",
    b"bench mixer 1",
    b"bench mixer 2",
    b"bench mixer 3",
    b"bench threads 1",
    b"bench threads 2",
    b"bench threads 3",
    b"bench sd 1",
    b"bench sd 2",
    b"bench sd 3",
    b"bench cf 1",
    b"bench cf 2",
    b"bench cf 3",
    b"bench files 1",
];
/// The first of them on a card.
const CARDS: usize = 18;

/// Round `k`'s longest (from 1): a card's 12 MB at Dell's slowest, 195 KB/s,
/// and some; an engine's a second or so.
const fn round_ms(k: usize) -> u32 {
    if OVER {
        600_000
    } else if ORDER || k == ROUNDS.len() {
        // (a card's free space counted whole, twice)
        240_000
    } else if k > CARDS {
        90_000
    } else {
        10_000
    }
}

/// The processor kept from everything less urgent than this program.
fn busy() {
    let mut x = 1u32;
    for i in 0..BUSY {
        x = core::hint::black_box(x.wrapping_mul(0x9E37_79B1) ^ i);
    }
}

fn place(k: usize) -> Rect {
    Rect::new(
        24 + 220 * (k as u16 % 2),
        240 + 44 * (k as u16 / 2),
        212,
        40,
    )
}

const PARTS: [Part; 8] = [
    Part {
        head: "10 CROSSES",
        what: &[
            "A cross shows, ten times in all.",
            "Press its middle with the stylus, hold a moment, lift.",
            "About 20 seconds.",
        ],
    },
    Part {
        head: "HOLD STILL",
        what: &[
            "A cross shows, three times.",
            "Press its middle and keep the stylus still while the seconds count down. Lift when it says LIFT.",
            "5 seconds each.",
        ],
    },
    Part {
        head: "DRAW CIRCLES",
        what: &[
            "Draw big circles with the stylus, without stopping or lifting, until it says LIFT.",
            "About 4 seconds.",
        ],
    },
    Part {
        head: "20 SLOW PRESSES",
        what: &[
            "Press the middle of the D-pad about once a second.",
            "The screen counts. Stop at 20.",
            "About 20 seconds.",
        ],
    },
    Part {
        head: "40 FAST PRESSES",
        what: &[
            "Press the middle of the D-pad as fast as you can.",
            "The screen counts. Stop at 40.",
            "About 10 seconds.",
        ],
    },
    Part {
        head: "HOLD SWITCH",
        what: &[
            "Slide the Hold switch ON.",
            "Press the middle of the D-pad 20 times. Nothing should happen.",
            "Slide Hold OFF, then tap the screen.",
        ],
    },
    Part {
        head: "WIRELESS BUTTON",
        what: &[
            "Press the Wireless button on the side once each time the screen says PRESS.",
            "Eight times, 40 seconds.",
        ],
    },
    Part {
        head: "DOCK",
        what: &[
            "First put the dock's power cable back in. Put the Axim in the dock when the screen says IN, and take it out when it says OUT.",
            "Twice in, twice out, 25 seconds.",
        ],
    },
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum At {
    /// The list of what comes.
    Intro,
    /// The sounds, by themselves.
    Sounds,
    /// The light through its levels, by itself.
    Light,
    /// The cards' files, by themselves.
    Cards,
    /// Wi-Fi's joins, sends and the PC's datagrams, by the OS itself.
    Air,
    /// The OS's battery run, state by state: nothing here moves or asks
    /// until its answer.
    Draws,
    /// Bluetooth off, then on, the X51v left alone.
    Radio,
    /// The film found and opened.
    Film,
    /// A part explained, waiting for the tap.
    Ready,
    /// The part under way.
    Run,
    /// The pen still down after a hold or the drag.
    Lift,
    /// Why there is no figure: again or on.
    NotQuite(&'static str),
    Done,
}

/// The test.
pub struct Test {
    at: At,
    part: usize,
    tries: u32,
    /// The part before it was judged good.
    good: bool,
    down: bool,
    last: (i32, i32),
    /// Where the pen was: a cross's reports, a hold's looks.
    xs: [i32; 256],
    ys: [i32; 256],
    n: usize,
    /// The landing, and what the part's clock counts from.
    since: u32,
    /// Crosses or holds done, or the presses.
    k: u32,
    tried: u32,
    misses: [i32; CROSSES],
    /// A hold's distances, or a place's axis sorted.
    far: [i32; 256],
    worst: i32,
    /// The drag: reports, the last one's time, the longest wait, the box.
    reports: u32,
    seen: u32,
    wait: u32,
    left: i32,
    right: i32,
    others: u32,
    /// The verdict kept until the pen lifts.
    why: Option<&'static str>,
    shown: u32,
    said: [([u8; 96], usize); 3],
    /// Asked of the OS, taken once each.
    tone: Option<u8>,
    level: Option<u8>,
    radio: Option<Ask>,
    /// The brightness the user had.
    light: u8,
    /// The film's row once found; whether to ask again.
    film: Option<u8>,
    ask: bool,
    asked: u32,
    /// A card's round is under way.
    waits: bool,
    /// [`EXTRA`]'s rounds, not [`ROUNDS`].
    extra: bool,
    /// [`OVER`]: a round was refused or failed, said on the last page.
    early: bool,
    /// Done once: the list waits for a tap and starts nothing by itself.
    again: bool,
    /// The step's clock begins at the next tick.
    fresh: bool,
    /// [`BATTERY`].
    battery: bool,
}

fn mid(v: &mut [i32]) -> i32 {
    v.sort_unstable();
    v.get(v.len() / 2).copied().unwrap_or(0)
}

fn p90(v: &mut [i32]) -> i32 {
    v.sort_unstable();
    v.get(v.len().saturating_sub(1) * 9 / 10)
        .copied()
        .unwrap_or(0)
}

fn apart(a: (i32, i32), b: (i32, i32)) -> i32 {
    ((a.0 - b.0).pow(2) + (a.1 - b.1).pow(2)).isqrt()
}

fn inside(r: Rect, (x, y): (i32, i32)) -> bool {
    x >= i32::from(r.x)
        && x < i32::from(r.x + r.w)
        && y >= i32::from(r.y)
        && y < i32::from(r.y + r.h)
}

fn boxed(f: &mut Frame, r: Rect) {
    for r in [
        Rect::new(r.x, r.y, r.w, 2),
        Rect::new(r.x, r.y + r.h - 2, r.w, 2),
        Rect::new(r.x, r.y, 2, r.h),
        Rect::new(r.x + r.w - 2, r.y, 2, r.h),
    ] {
        f.push(Cmd::Fill { r, color: INK });
    }
}

impl Default for Test {
    fn default() -> Self {
        Self::new()
    }
}

impl Test {
    /// At the list of what comes.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            at: At::Intro,
            part: 0,
            tries: 1,
            good: false,
            down: false,
            last: (0, 0),
            xs: [0; 256],
            ys: [0; 256],
            n: 0,
            since: 0,
            k: 0,
            tried: 0,
            misses: [0; CROSSES],
            far: [0; 256],
            worst: 0,
            reports: 0,
            seen: 0,
            wait: 0,
            left: 0,
            right: 0,
            others: 0,
            why: None,
            shown: 0,
            said: [([0; 96], 0); 3],
            tone: None,
            level: None,
            radio: None,
            light: 0,
            film: None,
            ask: false,
            asked: 0,
            waits: false,
            extra: false,
            early: false,
            again: false,
            fresh: true,
            battery: BATTERY,
        }
    }

    /// At the list of what comes, the light found at `light`%: what the
    /// light's part puts back. Told as it opens, since the first change it
    /// asks for is its own (it asked for 0% back, refused, and the light
    /// would have stayed at its lowest: the emulator, 2026-12-28).
    #[must_use]
    pub const fn with_light(light: u8) -> Self {
        let mut t = Self::new();
        t.light = light;
        t
    }

    /// A line for the run log, given at the next events (one each).
    fn say(&mut self, t: core::fmt::Arguments) {
        if let Some((b, n)) = self.said.iter_mut().find(|s| s.1 == 0) {
            let mut o = Bytes::new(b);
            let _ = o.write_fmt(t);
            *n = o.len();
        }
    }

    fn note(&mut self) {
        let k = self.n.min(self.xs.len() - 1);
        (self.xs[k], self.ys[k]) = self.last;
        self.n = k + 1;
    }

    /// The median place noted, the notes left as they were.
    fn middle(&mut self) -> (i32, i32) {
        let n = self.n;
        let far = &mut self.far[..n];
        far.copy_from_slice(&self.xs[..n]);
        let x = mid(far);
        far.copy_from_slice(&self.ys[..n]);
        (x, mid(far))
    }

    /// The part begins with the tap that asked for it.
    fn begin(&mut self, ms: u32) {
        self.at = At::Run;
        self.fresh = false;
        (self.k, self.tried, self.n) = (0, 0, 0);
        (self.worst, self.reports, self.others, self.shown) = (0, 0, 0, 0);
        self.why = None;
        self.since = ms;
    }

    /// The part is over: a figure (`None`) or why there is none.
    fn over(&mut self, why: Option<&'static str>) -> Reply {
        self.good = why.is_none();
        if let Some(why) = why {
            let (p, t) = (self.part + 1, self.tries);
            self.say(format_args!("part {p}, try {t}: no figure: {why}"));
            self.at = At::NotQuite(why);
            self.fresh = true;
        } else {
            self.next();
        }
        Reply::Animate
    }

    fn next(&mut self) {
        self.part += 1;
        self.tries = 1;
        self.at = if self.part < PARTS.len() {
            At::Ready
        } else {
            At::Film
        };
        self.fresh = true;
    }

    /// The parts that need nobody, a step at a time.
    fn alone(&mut self, ms: u32) -> Reply {
        let gone = ms.wrapping_sub(self.since);
        match self.at {
            At::Sounds => {
                // (a first one is heard up to 160 ms late: the next, asked for
                // before it ended, took its line in the log, 2026-12-28)
                let wait = match self.k {
                    k if k < FIRSTS => QUIET_MS,
                    FIRSTS => NEXT_MS + 300,
                    _ => NEXT_MS,
                };
                if self.k > FIRSTS + NEXTS && gone < LONG_MS {
                    busy();
                    return Reply::Wait;
                }
                if gone < wait {
                    return Reply::Wait;
                }
                self.since = ms;
                if self.k == FIRSTS + NEXTS {
                    (self.k, self.tone) = (self.k + 1, Some(LONG));
                    self.say(format_args!("the long sound asked, the processor busy"));
                    return Reply::Wait;
                }
                if self.k > FIRSTS + NEXTS {
                    self.say(format_args!("sounds done"));
                    self.go(At::Light, ms);
                    return Reply::Animate;
                }
                self.k += 1;
                self.tone = Some(TONE);
                let k = self.k;
                if k <= FIRSTS {
                    self.say(format_args!("sound {k} from off"));
                } else {
                    self.say(format_args!("sound {k} while on"));
                }
                Reply::Wait
            }
            At::Light => {
                if gone < LIGHT_MS {
                    return Reply::Wait;
                }
                self.since = ms;
                // 100 down to the lowest the settings hold, then the own
                let low = u32::from(rp_app::system::LIGHT_LEVEL_MIN);
                if self.k <= 100 - low {
                    self.level = Some((100 - self.k) as u8);
                    self.k += 1;
                    return Reply::Wait;
                }
                self.level = Some(self.light);
                let his = self.light;
                self.say(format_args!("light done, back at {his}%"));
                self.go(At::Cards, ms);
                Reply::Animate
            }
            // each round asked, then its answer or its time waited for
            At::Cards => {
                let k = self.k as usize;
                // (an engine is timed on the pass after its answer, and the
                // screen then drawn again)
                if k > 0 && gone < if self.waits { self.round_ms(k) } else { 1_500 } {
                    return Reply::Wait;
                }
                if self.waits {
                    self.say(format_args!("round {k} never answered"));
                }
                self.waits = k < self.rounds().len();
                if self.waits {
                    self.say(format_args!("round {} asked", k + 1));
                    self.k += 1;
                    self.since = ms;
                    self.ask = true;
                    return Reply::Wait;
                }
                self.say(format_args!("rounds done"));
                if ORDER || self.extra {
                    self.at = At::Done;
                    return Reply::Animate;
                }
                self.go(At::Air, ms);
                Reply::Animate
            }
            // the OS does it all: asked every 5 s whether it is over
            At::Air => {
                if self.k == 0 {
                    (self.k, self.asked, self.ask, self.waits) = (1, ms, true, true);
                } else if !self.waits || gone > AIR_MS {
                    let how = if self.waits { "never ended" } else { "done" };
                    self.say(format_args!("wi-fi {how}"));
                    self.go(At::Draws, ms);
                    return Reply::Animate;
                } else if ms.wrapping_sub(self.asked) > 5_000 {
                    (self.k, self.asked, self.ask) = (self.k + 1, ms, true);
                }
                Reply::Wait
            }
            // the tap (`pen_up`), both radios off, then one ask; no tick is
            // wanted after it
            At::Draws => match self.k {
                0 if gone > NOBODY_MS => {
                    self.say(format_args!("battery left out: nobody there"));
                    self.part = 0;
                    self.go(At::Ready, ms);
                    Reply::Animate
                }
                0 => Reply::Wait,
                1 => {
                    self.radio = Some(Ask::WifiPower(false));
                    self.k = 2;
                    Reply::Wait
                }
                2 if gone > 1_000 => {
                    self.radio = Some(Ask::Power(false));
                    self.k = 3;
                    Reply::Wait
                }
                3 if !self.battery => {
                    self.say(format_args!("no battery run in this build"));
                    self.go(At::Radio, ms);
                    Reply::Animate
                }
                // (their power gone, the page drawn, the log written out)
                3 if gone > 8_000 => {
                    (self.k, self.ask, self.waits) = (4, true, true);
                    self.say(format_args!("battery run asked"));
                    Reply::Wait
                }
                4 if !self.waits => {
                    self.say(format_args!("battery run over"));
                    self.go(At::Radio, ms);
                    Reply::Animate
                }
                4 if !self.ask => Reply::Nothing,
                _ => Reply::Wait,
            },
            At::Radio => {
                match self.k {
                    0 => {
                        self.radio = Some(Ask::WifiPower(false));
                        self.k = 1;
                    }
                    // on first: the OS times from each switch
                    1 if gone > 1_000 => {
                        self.radio = Some(Ask::Power(true));
                        (self.k, self.since) = (2, ms);
                    }
                    2 if gone > 10_000 => {
                        self.radio = Some(Ask::Power(false));
                        self.say(format_args!("bluetooth off"));
                        (self.k, self.since) = (3, ms);
                    }
                    3 if gone > RADIO_MS => {
                        self.radio = Some(Ask::Power(true));
                        self.say(format_args!("bluetooth on"));
                        (self.k, self.since) = (4, ms);
                    }
                    4 if gone > RADIO_MS => {
                        self.radio = Some(Ask::Power(false));
                        self.say(format_args!("bluetooth done"));
                        (self.k, self.since) = (5, ms);
                    }
                    // Wi-Fi on, joined by itself, then left alone
                    5 if gone > 1_000 => {
                        self.radio = Some(Ask::WifiPower(true));
                        (self.k, self.since) = (6, ms);
                    }
                    6 if gone > JOIN_MS + RADIO_MS => {
                        self.say(format_args!("wi-fi idle done"));
                        self.part = 0;
                        self.go(At::Ready, ms);
                        return Reply::Animate;
                    }
                    _ => {}
                }
                Reply::Wait
            }
            At::Film => {
                if gone > FILM_LOOK_MS && self.film.is_none() {
                    self.say(format_args!("no film named clip on the card"));
                    self.at = At::Done;
                    return Reply::Redraw;
                }
                if let Some(row) = self.film.filter(|_| gone > FILM_MS) {
                    self.at = At::Done;
                    return Reply::Open(Place::Film(row));
                }
                self.ask |= self.film.is_none() && ms.wrapping_sub(self.asked) > 1_000;
                Reply::Wait
            }
            _ => Reply::Nothing,
        }
    }

    const fn rounds(&self) -> &'static [&'static [u8]] {
        if self.extra { &EXTRA } else { ROUNDS }
    }

    /// (4 MB seven times at the CF card's slowest way, 2 MB/s, and its sums)
    const fn round_ms(&self, k: usize) -> u32 {
        if self.extra { 90_000 } else { round_ms(k) }
    }

    fn go(&mut self, at: At, ms: u32) {
        (self.at, self.since, self.k) = (at, ms, 0);
        self.fresh = false;
    }

    /// Begun at the first page's place `k`.
    fn from(&mut self, k: usize, ms: u32) -> Reply {
        self.say(format_args!("begun at {}", BEGIN[k]));
        self.good = false;
        self.extra = k == 15;
        match k {
            0 => self.go(At::Sounds, ms),
            1 => self.go(At::Light, ms),
            2 | 15 => self.go(At::Cards, ms),
            3 => self.go(At::Air, ms),
            4 => self.go(At::Draws, ms),
            5 => self.go(At::Radio, ms),
            14 => self.go(At::Film, ms),
            _ => {
                self.part = k - 6;
                self.go(At::Ready, ms);
            }
        }
        Reply::Animate
    }

    const fn target(&self) -> Option<(i32, i32)> {
        match (self.at, self.part) {
            (At::Run, 0 | 1) => Some(AT[self.k as usize % 5]),
            _ => None,
        }
    }

    /// The pen lifted from a cross.
    fn crossed(&mut self) -> Reply {
        let cross = AT[self.k as usize % 5];
        let held = self.middle();
        self.misses[self.k as usize] = apart(held, cross);
        self.k += 1;
        self.n = 0;
        let k = self.k;
        self.say(format_args!(
            "cross_{k} at {},{} held {},{}",
            cross.0, cross.1, held.0, held.1
        ));
        if (k as usize) < CROSSES {
            return Reply::Redraw;
        }
        let far = &mut self.misses;
        let (m, most) = (mid(far), far[CROSSES - 1]);
        if most > i32::from(W) / 5 {
            return self.over(Some("Some presses were away from the cross."));
        }
        self.say(format_args!(
            "BENCH touch_miss {m} px (most {most} of {CROSSES})"
        ));
        self.over(None)
    }

    /// A hold ended: whole, or lifted before its time.
    fn held(&mut self, whole: bool) -> Reply {
        self.tried += 1;
        let n = self.n;
        if whole && n >= 50 {
            let place = self.middle();
            for i in 0..n {
                self.far[i] = apart((self.xs[i], self.ys[i]), place);
            }
            let p = p90(&mut self.far[..n]);
            self.worst = self.worst.max(p);
            self.k += 1;
            let k = self.k;
            self.say(format_args!(
                "touch_wander_{k} p90 {p} px, of {n} looks, at {},{}",
                place.0, place.1
            ));
        }
        self.n = 0;
        if self.k >= HOLDS {
            let w = self.worst;
            self.say(format_args!("BENCH touch_wander {w} px"));
            self.good = true;
        } else if self.tried >= 6 {
            self.why = Some("The stylus lifted too early.");
        }
        self.at = At::Lift;
        Reply::Redraw
    }

    /// The drag's three seconds are over, or it lifted.
    fn dragged(&mut self, ms: u32, lifted: bool) -> Reply {
        let took = ms.wrapping_sub(self.since).max(1);
        let (n, wait, wide) = (self.reports, self.wait, self.right - self.left);
        let rate = n * 1000 / took;
        self.why = if lifted {
            Some("The stylus lifted.")
        } else if wide < i32::from(W) / 5 {
            Some("The circles were very small.")
        } else if wait > 100 {
            Some("The stylus stopped on the way.")
        } else {
            None
        };
        self.say(format_args!(
            "touch_rate_counts {n} in {took} ms, longest wait {wait} ms, {wide} px wide"
        ));
        if self.why.is_none() {
            self.say(format_args!("BENCH touch_rate {rate} per second"));
        }
        self.at = At::Lift;
        Reply::Redraw
    }

    const fn want(&self) -> u32 {
        if self.part == 3 { SLOW } else { QUICK }
    }

    fn pressed(&mut self) -> Reply {
        let (n, others, want) = (self.k, self.others, self.want());
        let name = if self.part == 3 { "slow" } else { "fast" };
        self.say(format_args!(
            "button_{name} program {n}, other keys {others}"
        ));
        let why = if n < want {
            Some("There were too few presses.")
        } else if others > 0 {
            Some("More than one button was pressed.")
        } else if n > want + want / 4 {
            Some("There were too many presses.")
        } else {
            None
        };
        self.over(why)
    }

    /// The part's own clock, at each tick.
    fn tick(&mut self, ms: u32) -> Reply {
        if core::mem::take(&mut self.fresh) {
            (self.since, self.k) = (ms, 0);
        }
        let gone = ms.wrapping_sub(self.since);
        match (self.at, self.part) {
            (At::Intro, _) if !self.again && gone > START_MS => {
                self.from(if ORDER { 2 } else { 0 }, ms)
            }
            (At::Intro, _) => Reply::Wait,
            (
                At::Sounds | At::Light | At::Cards | At::Air | At::Draws | At::Radio | At::Film,
                _,
            ) => self.alone(ms),
            (At::Ready | At::NotQuite(_), _) => {
                if gone > NOBODY_MS {
                    let p = self.part + 1;
                    self.say(format_args!("part {p} left out: nobody there"));
                    self.good = false;
                    self.next();
                    return Reply::Animate;
                }
                Reply::Wait
            }
            (At::Run, 5) => {
                if gone > SWITCH_MS {
                    return self.over(Some("The screen wasn't tapped."));
                }
                Reply::Wait
            }
            (At::Run, p @ (6 | 7)) => {
                let (each, all) = if p == 6 {
                    (WIRELESS_MS, WIRELESS)
                } else {
                    (DOCK_MS, DOCKS)
                };
                let k = gone / each + 1;
                if k > all {
                    let p = p + 1;
                    self.say(format_args!("part {p} done"));
                    return self.over(None);
                }
                if core::mem::replace(&mut self.shown, k) == k {
                    Reply::Wait
                } else {
                    Reply::Animate
                }
            }
            (At::Run, 0 | 1) if !self.down => {
                if gone > IDLE_MS {
                    return self.over(Some(if self.part == 0 {
                        "Not every cross was pressed."
                    } else {
                        "The screen wasn't touched."
                    }));
                }
                Reply::Wait
            }
            (At::Run, 1) => {
                if gone < LANDING_MS {
                    return Reply::Wait;
                }
                if gone >= LANDING_MS + HOLD_MS {
                    return self.held(true);
                }
                self.note();
                let left = (HOLD_MS - (gone - LANDING_MS)).div_ceil(1000);
                if core::mem::replace(&mut self.shown, left) == left {
                    Reply::Wait
                } else {
                    Reply::Animate
                }
            }
            (At::Run, 2) => {
                if self.down && self.reports > 0 && gone >= DRAG_MS {
                    return self.dragged(ms, false);
                }
                if !self.down && gone > IDLE_MS {
                    return self.over(Some("The screen wasn't touched."));
                }
                Reply::Wait
            }
            (At::Run, 3 | 4) => {
                let done = self.k >= self.want();
                if gone > if done { SETTLE_MS } else { IDLE_MS } {
                    return self.pressed();
                }
                Reply::Wait
            }
            _ => Reply::Nothing,
        }
    }

    fn pen_down(&mut self, ms: u32) -> Reply {
        self.down = true;
        if self.at != At::Run {
            return Reply::Nothing;
        }
        self.n = 0;
        if self.part < 3 {
            self.since = ms;
        }
        match self.part {
            0 => self.note(),
            2 => {
                (self.reports, self.wait) = (0, 0);
                (self.left, self.right) = (i32::from(W), 0);
            }
            _ => {}
        }
        Reply::Wait
    }

    fn pen_move(&mut self, ms: u32) -> Reply {
        if self.at != At::Run || !self.down {
            return Reply::Nothing;
        }
        match self.part {
            0 => self.note(),
            2 => {
                // the landing left out: the clock starts after it
                if self.reports == 0 {
                    if ms.wrapping_sub(self.since) < LANDING_MS {
                        return Reply::Wait;
                    }
                    self.since = ms;
                    self.seen = ms;
                }
                self.reports += 1;
                self.wait = self.wait.max(ms.wrapping_sub(self.seen));
                self.seen = ms;
                self.left = self.left.min(self.last.0);
                self.right = self.right.max(self.last.0);
                if ms.wrapping_sub(self.since) >= DRAG_MS {
                    return self.dragged(ms, false);
                }
            }
            _ => {}
        }
        Reply::Wait
    }

    fn pen_up(&mut self, ms: u32) -> Reply {
        if !core::mem::replace(&mut self.down, false) {
            return Reply::Nothing;
        }
        match self.at {
            At::Intro => {
                let hit = (0..BEGIN.len()).find(|&k| inside(place(k), self.last));
                hit.map_or(Reply::Wait, |k| self.from(k, ms))
            }
            At::Draws if self.k == 0 => {
                self.say(format_args!("battery begun"));
                (self.k, self.since) = (1, ms);
                Reply::Animate
            }
            At::Sounds | At::Light | At::Cards | At::Air | At::Draws | At::Radio | At::Film => {
                Reply::Wait
            }
            At::Ready => {
                let (p, t) = (self.part + 1, self.tries);
                self.say(format_args!("part {p}, try {t}"));
                self.begin(ms);
                Reply::Animate
            }
            At::Run => match self.part {
                0 => {
                    self.since = ms;
                    match self.crossed() {
                        Reply::Redraw if self.at == At::Run => Reply::Animate,
                        r => r,
                    }
                }
                1 => {
                    let _ = self.held(false);
                    self.lifted(ms)
                }
                2 => {
                    let _ = self.dragged(ms, true);
                    self.lifted(ms)
                }
                5 => {
                    let k = self.k;
                    self.say(format_args!("BENCH hold_presses {k} reached the program"));
                    self.over(None)
                }
                _ => Reply::Wait,
            },
            At::Lift => self.lifted(ms),
            At::NotQuite(_) => {
                if inside(AGAIN, self.last) {
                    self.tries += 1;
                    self.at = At::Ready;
                    self.fresh = true;
                } else if inside(GO_ON, self.last) {
                    let p = self.part + 1;
                    self.say(format_args!("part {p} left out"));
                    self.next();
                } else {
                    return Reply::Wait;
                }
                Reply::Animate
            }
            // (the list again when it is next opened, for a part more)
            At::Done => {
                (self.at, self.again) = (At::Intro, true);
                Reply::Close
            }
        }
    }

    /// The pen off after a hold or the drag: the next hold, or the verdict.
    fn lifted(&mut self, ms: u32) -> Reply {
        let why = self.why.take();
        if self.part == 1 && why.is_none() && self.k < HOLDS {
            self.at = At::Run;
            self.since = ms;
            self.shown = 0;
            return Reply::Animate;
        }
        self.over(why)
    }

    fn words(&self, f: &mut Frame, cx: &Ctx, head: &str, text: &[&[u8]], top: u16) {
        const ROOM: u16 = 432;
        let all = Rect::new(0, 0, W, H);
        let mut y = top;
        if !head.is_empty() {
            kit::centred(f, all, y, cx.fonts.title, INK, head.as_bytes());
            y += 44;
        }
        for t in text {
            let _ = kit::wrap(cx.fonts.ui, t, ROOM, &mut |row| {
                kit::centred(f, all, y, cx.fonts.ui, INK, row.trim_ascii_end());
                y += 26;
            });
            y += 14;
        }
    }
}

impl Program for Test {
    fn title(&self) -> &'static str {
        "Drivers"
    }

    fn softkeys(&self) -> (&'static str, &'static str) {
        ("", "")
    }

    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        const TOP: u16 = 116;
        let mut buf = [0u8; 64];
        let mut tally = Bytes::new(&mut buf);
        match self.at {
            At::Intro => {
                self.words(
                    f,
                    cx,
                    "DRIVERS TEST",
                    &[
                        if self.again {
                            b"Done once. Nothing starts by itself now."
                        } else {
                            b"Leave it in the dock. It starts by itself in 15 seconds."
                        },
                        b"Or tap where to begin:",
                    ],
                    TOP,
                );
                for (k, t) in BEGIN.iter().enumerate() {
                    let r = place(k);
                    boxed(f, r);
                    kit::centred(f, r, r.y + 28, cx.fonts.ui, INK, t.as_bytes());
                }
            }
            At::Sounds | At::Light | At::Cards | At::Air => self.words(
                f,
                cx,
                "HANDS OFF",
                &[
                    b"In the dock, about 10 minutes.",
                    b"Quiet beeps, the light goes down and comes back, then drawing, the cards and Wi-Fi are timed.",
                    b"This page changes when it needs you.",
                ],
                TOP,
            ),
            At::Draws if !self.battery && self.k == 0 => self.words(
                f,
                cx,
                "TAKE IT OUT",
                &[
                    b"Lift the Axim out of the dock and lay it down. No cable in it.",
                    b"Tap when it is down.",
                ],
                TOP,
            ),
            At::Draws if self.k == 0 => self.words(
                f,
                cx,
                "TWO MOVES, THEN HANDS OFF",
                &[
                    b"Next the battery is read, about 12 minutes. The next page says the two moves.",
                    b"Leave it in the dock and tap when you are ready.",
                ],
                TOP,
            ),
            At::Draws if self.battery => self.words(
                f,
                cx,
                "PULL THE POWER CABLE",
                &[
                    b"Leave it in the dock, pull only the dock's power cable. The screen goes dark.",
                    b"When it lights up again, in under a minute, lift it out of the dock. Lay it down.",
                    b"Then touch nothing. It goes dark and lights up by itself for about 11 minutes.",
                ],
                TOP,
            ),
            At::Draws | At::Radio => self.words(
                f,
                cx,
                "PUT IT DOWN",
                &[
                    b"Out of the dock, no cable. Hands off, about 5 minutes.",
                    b"This page changes when it is over.",
                ],
                TOP,
            ),
            At::Film => self.words(
                f,
                cx,
                "PUT IT IN THE DOCK",
                &[
                    b"A 30 second film plays by itself. Hands off.",
                    b"When the film ends you are ALL DONE. Write \"done\" in the chat.",
                ],
                TOP,
            ),
            At::Ready => {
                let p = &PARTS[self.part];
                let _ = write!(
                    tally,
                    "{}Part {} of 8. {}",
                    if self.good { "Good. Next is " } else { "" },
                    self.part + 1,
                    if self.part == 0 {
                        "Take the Axim OUT of the dock."
                    } else {
                        "Out of the dock."
                    }
                );
                let k = tally.len();
                let mut t: [&[u8]; 5] = [b"Tap when you are ready."; 5];
                t[0] = &buf[..k];
                for (a, b) in t[1..].iter_mut().zip(p.what) {
                    *a = b.as_bytes();
                }
                self.words(f, cx, p.head, &t[..p.what.len() + 2], TOP);
                return;
            }
            At::Run => {
                let (head, what): (&str, &[u8]) = match self.part {
                    0 => ("", b"Press the middle of the cross, hold a moment, lift."),
                    1 => ("HOLD STILL", b"Press the middle of the cross."),
                    2 => (
                        "DRAW CIRCLES",
                        b"Big ones, without stopping or lifting, until this screen changes.",
                    ),
                    3 => (
                        "PRESS SLOWLY",
                        b"The middle of the D-pad, about once a second. Stop at 20.",
                    ),
                    4 => (
                        "PRESS FAST",
                        b"The middle of the D-pad, as fast as you can. Stop at 40.",
                    ),
                    5 => (
                        "HOLD SWITCH",
                        b"Hold ON. Press the middle of the D-pad 20 times. Hold OFF. Then tap here.",
                    ),
                    6 => ("PRESS", b"The Wireless button, once for each number."),
                    _ => (
                        if self.shown.is_multiple_of(2) { "OUT" } else { "IN" },
                        b"Put it in the dock at IN, take it out at OUT.",
                    ),
                };
                self.words(f, cx, head, &[what], TOP);
                let _ = match self.part {
                    0 => write!(tally, "{} of {CROSSES}", self.k),
                    1 if self.shown > 0 && self.down => write!(tally, "{}", self.shown),
                    1 => write!(tally, "{} of {HOLDS}", self.k + 1),
                    3 | 4 => write!(tally, "{} of {}", self.k, self.want()),
                    6 => write!(tally, "{} of {WIRELESS}", self.shown.max(1)),
                    7 => write!(tally, "{} of {DOCKS}", self.shown.max(1)),
                    _ => Ok(()),
                };
            }
            At::Lift => self.words(f, cx, "LIFT", &[], TOP),
            At::NotQuite(why) => {
                self.words(
                    f,
                    cx,
                    "NOT QUITE",
                    &[
                        why.as_bytes(),
                        b"AGAIN does this part once more. GO ON leaves it out.",
                    ],
                    TOP,
                );
                for (r, t) in [(AGAIN, &b"AGAIN"[..]), (GO_ON, b"GO ON")] {
                    boxed(f, r);
                    kit::centred(f, r, r.y + 52, cx.fonts.title, INK, t);
                }
            }
            At::Done => self.words(
                f,
                cx,
                if self.early { "STOPPED EARLY" } else { "ALL DONE" },
                &[
                    b"Put the Axim in the dock.",
                    b"Tap to close this, then write \"done\" in the chat.",
                ],
                TOP,
            ),
        }
        if !tally.is_empty() {
            let k = tally.len();
            let all = Rect::new(0, 0, W, H);
            kit::centred(f, all, 476, cx.fonts.title, INK, &buf[..k]);
        }
        if let Some((x, y)) = self.target() {
            let (x, y) = (x as u16, y as u16);
            for r in [Rect::new(x - 16, y, 33, 1), Rect::new(x, y - 16, 1, 33)] {
                f.push(Cmd::Fill { r, color: INK });
            }
        }
    }

    fn event(&mut self, e: Event, cx: &Ctx) -> Reply {
        match e {
            Event::PenDown { x, y } => {
                self.last = (i32::from(x), i32::from(y));
                self.pen_down(cx.ms)
            }
            Event::PenMove { x, y } => {
                self.last = (i32::from(x), i32::from(y));
                self.pen_move(cx.ms)
            }
            Event::PenUp { .. } => self.pen_up(cx.ms),
            Event::Tick => self.tick(cx.ms),
            Event::Key(Key::SoftLeft) => Reply::Close,
            Event::Key(Key::Enter) if self.at == At::Run && self.part == 5 => {
                self.k += 1;
                Reply::Wait
            }
            Event::Key(k) if self.at == At::Run && matches!(self.part, 3 | 4) => {
                if k == Key::Enter {
                    self.k += 1;
                    self.since = cx.ms;
                } else {
                    self.others += 1;
                }
                Reply::Animate
            }
            _ => Reply::Nothing,
        }
    }

    fn sound(&mut self) -> Option<u8> {
        self.tone.take()
    }

    fn change(&mut self) -> Option<Change> {
        self.level.take().map(Change::LightLevel)
    }

    fn system(&mut self, s: &System) -> Reply {
        if self.at != At::Light {
            self.light = s.light_level;
        }
        Reply::Wait
    }

    fn radio_ask(&mut self) -> Option<Ask> {
        self.radio.take()
    }

    fn card_ask(&mut self) -> Option<NetAsk> {
        if !core::mem::take(&mut self.ask) {
            return None;
        }
        Some(match self.at {
            At::Cards => NetAsk {
                what: b"CARDFILE",
                arg: Text::of(self.rounds()[(self.k as usize).clamp(1, self.rounds().len()) - 1]),
            },
            At::Draws => NetAsk {
                what: b"CARDFILE",
                arg: Text::of(b"bench draw"),
            },
            At::Air => {
                // (numbered: an answer kept is never given for a new ask)
                let mut b = [0u8; 40];
                let mut o = Bytes::new(&mut b);
                let word = if self.k == 1 { "go" } else { "at" };
                let _ = write!(o, "bench wifi {word} {}", self.asked);
                let n = o.len();
                NetAsk {
                    what: b"CARDFILE",
                    arg: Text::of(&b[..n]),
                }
            }
            _ => NetAsk {
                what: b"CARDFILMS",
                arg: Text::of(b"0"),
            },
        })
    }

    /// The films: "how many ...", then a line each in their rows' order, the
    /// name last.
    fn net_answer(&mut self, ok: bool, body: &[u8], cx: &Ctx) -> Reply {
        self.asked = cx.ms;
        if self.at == At::Air {
            self.waits = !ok;
            return Reply::Wait;
        }
        if matches!(self.at, At::Cards | At::Draws) {
            self.waits = false;
            self.early |= OVER && !ok;
            return Reply::Wait;
        }
        if ok {
            self.film = body
                .split(|b| *b == b'\n')
                .skip(1)
                .position(|l| {
                    l.rsplit(|b| *b == b'|')
                        .next()
                        .is_some_and(|n| n == FILM || n.starts_with(b"clip."))
                })
                .and_then(|r| u8::try_from(r).ok());
        }
        Reply::Wait
    }

    fn log(&mut self, out: &mut [u8]) -> usize {
        let Some((b, n)) = self.said.iter_mut().find(|s| s.1 > 0) else {
            return 0;
        };
        let k = (*n).min(out.len());
        out[..k].copy_from_slice(&b[..k]);
        *n = 0;
        k
    }
}

#[cfg(test)]
mod tests;
