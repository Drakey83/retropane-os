//! The 3.7" Sharp panel's supplies off and on (R1400, ADR-0031's amendment
//! "Screen off", docs/hw/cpld.md "The panel's power").
//!
//! Rule 0: Windows Mobile's driver walks this order inside one call and
//! waits in it, 80 ms on the way down. Only the order and the waits are the
//! panel's own. Ours is a list the loop takes a step of when it is due, so the
//! processor sleeps through every wait and a song goes on; and it refuses a
//! board that isn't as the list expects, which his never looks at.
//!
//! The X51v has shown the way back (draws2, 3 and 7, 2026-12-28). `0x14` bit
//! 3 is likely a panel supply, not proven, and is only ever moved here,
//! inside the whole of Dell's order.

/// CPLD register with three of the supplies and the panel's enable.
pub const SUPPLIES: usize = 0x12;
/// CPLD register with the fourth supply ([`FOURTH`]).
pub const MORE: usize = 0x14;
/// The bits of [`SUPPLIES`] that are the panel's.
pub const ALL: u16 = 0xF;
/// The bit of [`MORE`] that is.
pub const FOURTH: u16 = 1 << 3;
/// The serial word's lines: select (low during it), clock, data.
pub const SELECT: u8 = 115;
/// See [`SELECT`].
pub const CLOCK: u8 = 114;
/// See [`SELECT`].
pub const DATA: u8 = 116;
/// The panel's enable pin.
pub const ENABLE: u8 = 53;
/// Every pin the lists drive.
pub const PINS: [u8; 4] = [ENABLE, SELECT, CLOCK, DATA];

/// What the lists act on.
pub trait Board {
    /// A CPLD bit set or cleared, through the shadow.
    fn cpld(&mut self, reg: usize, bit: u16, on: bool);
    /// An output pin's level.
    fn pin(&mut self, pin: u8, high: bool);
    /// A microsecond at least: between two edges of the serial word.
    fn edge(&mut self);
}

/// The board as found, for [`Panel::found`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Found {
    /// The shadow of [`SUPPLIES`].
    pub supplies: u16,
    /// The shadow of [`MORE`].
    pub more: u16,
    /// Whether every one of [`PINS`] is a plain output.
    pub pins_plain: bool,
    /// Whether the panel is the 3.7" Sharp, the only one these lists fit.
    pub sharp: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// The serial word: address 6 and these five bits.
    Word(u8),
    /// A CPLD bit.
    Cpld(usize, u16, bool),
    /// A pin.
    Pin(u8, bool),
    /// Nothing more for so many ms.
    Wait(u32),
}
use Step::{Cpld, Pin, Wait, Word};

/// Down (`ddi_2700g` 0x02110568). His second step, the light's pin low, is
/// the light's own driver here: its duty is 0 before this begins.
// inherited: iv-A5, the order and the waits of Dell's display driver
const DOWN: [Step; 18] = [
    Word(5),
    Cpld(SUPPLIES, 1 << 2, false),
    Wait(20),
    Cpld(MORE, FOURTH, false),
    Wait(10),
    Cpld(SUPPLIES, 1 << 0, false),
    Wait(10),
    Cpld(SUPPLIES, 1 << 1, false),
    Wait(10),
    Word(6),
    Wait(20),
    Pin(ENABLE, false),
    Pin(DATA, false),
    Pin(CLOCK, false),
    Pin(SELECT, false),
    Wait(10),
    Cpld(SUPPLIES, 1 << 3, false),
    // (his next call is never at once: a supply off this long before it
    // comes on again)
    Wait(10),
];

/// Up (0x02110898). VCOM's PWM is never stopped here, so it isn't set again.
// inherited: iv-A5, as DOWN
const UP: [Step; 11] = [
    Cpld(SUPPLIES, 1 << 3, true),
    Pin(ENABLE, true),
    Word(7),
    Word(5),
    Wait(16),
    Cpld(SUPPLIES, 1 << 2, true),
    Wait(5),
    Cpld(SUPPLIES, 1 << 0, true),
    Cpld(MORE, FOURTH, true),
    Cpld(SUPPLIES, 1 << 1, true),
    Word(1),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum At {
    Lit,
    Dark,
    /// On the way down or up (`true`: down): the next step, and not before.
    Way(bool, usize, u32),
}

/// The panel's supplies, up as found.
#[derive(Debug)]
pub struct Panel {
    at: At,
    /// What its timing chip was last told: its 8 colors, or every one. `None`:
    /// not told since the start, and it may have kept an earlier start's.
    eight: Option<bool>,
}

/// Register 0's words: the whole picture the usual way round, in every color
/// and in the panel's 8 (the X51v, filmed 2026-12-30).
pub const EVERY_COLOR: u8 = 0x0F;
/// See [`EVERY_COLOR`].
pub const EIGHT_COLORS: u8 = 0x0D;

impl Panel {
    /// The panel, if the board is as the lists expect: every supply up, or
    /// every one off, the pins plain outputs, the panel the Sharp. All off is
    /// how the end of the way down leaves it: a start after a run that ended
    /// so brings it up, where it once took it for a strange board and stayed
    /// dark till a reset (the X51v, 2026-12-31). Some on and some off is
    /// nobody's order: left alone.
    #[must_use]
    pub fn found(f: Found) -> Option<Self> {
        if !f.sharp || !f.pins_plain {
            return None;
        }
        let at = match (f.supplies & ALL, f.more & FOURTH) {
            (ALL, FOURTH) => At::Lit,
            (0, 0) => At::Dark,
            _ => return None,
        };
        Some(Self { at, eight: None })
    }

    /// Whether every supply is up and a picture can be seen.
    #[must_use]
    pub fn lit(&self) -> bool {
        self.at == At::Lit
    }

    /// The panel's 8 colors, or every one again: a word only where it changes
    /// something, and none to a panel not lit. Whether one was sent.
    pub fn colors(&mut self, eight: bool, board: &mut impl Board) -> bool {
        if !self.lit() || self.eight == Some(eight) {
            return false;
        }
        word(board, if eight { EIGHT_COLORS } else { EVERY_COLOR });
        self.eight = Some(eight);
        true
    }

    /// Whether it may be showing its 8 colors.
    #[must_use]
    pub fn eight(&self) -> bool {
        self.eight == Some(true)
    }

    /// The moment (ms) to begin counting from for who has no clock of its own:
    /// when the next step of a way half gone is due.
    #[must_use]
    pub fn now(&self) -> u32 {
        match self.at {
            At::Way(_, _, due) => due,
            At::Lit | At::Dark => 0,
        }
    }

    /// Whether every supply is off.
    #[must_use]
    pub fn dark(&self) -> bool {
        self.at == At::Dark
    }

    /// Takes what is due at `now` (ms, wrapping) towards `off` or lit. The
    /// ms until it has to be called again; `None`: it is there. A way begun
    /// is ended before the other begins: half an order is one Dell never
    /// gave the panel. The light must be off before `off` is asked, and
    /// stay off until [`Self::lit`].
    pub fn step(&mut self, off: bool, now: u32, board: &mut impl Board) -> Option<u32> {
        if off && self.eight() {
            // (its supplies gone it starts in every color again: told so
            // before, for a way down as Dell's always is)
            self.colors(false, board);
        }
        loop {
            let (down, mut k, due) = match self.at {
                At::Lit if off => (true, 0, now),
                At::Dark if !off => (false, 0, now),
                At::Lit | At::Dark => return None,
                At::Way(down, k, due) => (down, k, due),
            };
            let left = due.wrapping_sub(now);
            if left != 0 && left < 1 << 31 {
                return Some(left);
            }
            let list: &[Step] = if down { &DOWN } else { &UP };
            let mut wait = 0;
            while let Some(&s) = list.get(k) {
                k += 1;
                match s {
                    Word(w) => word(board, 6 << 5 | w),
                    Cpld(reg, bit, on) => board.cpld(reg, bit, on),
                    Pin(pin, high) => board.pin(pin, high),
                    Wait(ms) => {
                        wait = ms;
                        break;
                    }
                }
            }
            self.at = if wait != 0 {
                // (a ms more: `now` may be the end of its own)
                At::Way(down, k, now.wrapping_add(wait + 1))
            } else if down {
                At::Dark
            } else {
                At::Lit
            };
        }
    }

    /// A word to the timing chip's register 0, which Dell never writes: bits 2
    /// and 3 turn the picture over, 0 and 1 are its size and its colors, which
    /// is which to be seen (R136, ADR-0031's amendment "8 colors"). `false`,
    /// nothing sent: any other register (3 and 4 are likely supplies), a
    /// picture turned over, or a panel not lit.
    pub fn try_word(&self, reg: u8, value: u8, board: &mut impl Board) -> bool {
        let may = self.lit() && reg == 0 && value < 32 && value & 0xC == 0xC;
        if may {
            word(board, reg << 5 | value);
        }
        may
    }

    /// To lit at once, the waits spent in `wait_ms`: a crash or the way back
    /// to the loader, where no loop comes round again.
    pub fn rescue(&mut self, board: &mut impl Board, mut wait_ms: impl FnMut(u32)) {
        if self.eight() {
            self.colors(false, board);
        }
        let mut now = self.now();
        while let Some(ms) = self.step(false, now, board) {
            wait_ms(ms);
            now = now.wrapping_add(ms);
        }
    }
}

/// Eight bits, high first, taken by the panel as the clock rises
/// (0x02110F24).
fn word(b: &mut impl Board, bits: u8) {
    b.pin(SELECT, true);
    b.pin(DATA, false);
    b.pin(CLOCK, false);
    b.edge();
    b.pin(SELECT, false);
    b.edge();
    for k in (0..8).rev() {
        b.pin(CLOCK, false);
        b.pin(DATA, bits >> k & 1 != 0);
        b.edge();
        b.pin(CLOCK, true);
        b.edge();
    }
    b.pin(DATA, false);
    b.pin(CLOCK, false);
    b.edge();
    b.pin(SELECT, true);
}

#[cfg(test)]
mod tests {
    extern crate std;
    use std::{format, string::String, vec::Vec};

    use super::*;

    /// The board as the panel sees it: whole words, not edges.
    #[derive(Default)]
    struct Play {
        said: Vec<String>,
        clock: bool,
        data: bool,
        word: Option<Vec<bool>>,
        reg: [u16; 2],
    }

    impl Board for Play {
        fn cpld(&mut self, reg: usize, bit: u16, on: bool) {
            let r = &mut self.reg[usize::from(reg == MORE)];
            *r = if on { *r | bit } else { *r & !bit };
            self.said.push(format!("{reg:x}.{bit:x}={}", u8::from(on)));
        }
        fn pin(&mut self, pin: u8, high: bool) {
            match pin {
                SELECT if !high => self.word = Some(Vec::new()),
                SELECT => {
                    if let Some(w) = self.word.take().filter(|w| !w.is_empty()) {
                        let v = w.iter().fold(0u32, |a, &b| a << 1 | u32::from(b));
                        self.said.push(format!("word{}:{v:x}", w.len()));
                    }
                }
                CLOCK => {
                    if high && !self.clock {
                        let d = self.data;
                        if let Some(w) = self.word.as_mut() {
                            w.push(d);
                        }
                    }
                    self.clock = high;
                }
                DATA => self.data = high,
                _ => self.said.push(format!("pin{pin}={}", u8::from(high))),
            }
        }
        fn edge(&mut self) {}
    }

    const AS_FOUND: Found = Found {
        supplies: 0xF,
        more: 8,
        pins_plain: true,
        sharp: true,
    };

    fn way(p: &mut Panel, b: &mut Play, off: bool, now: &mut u32) -> u32 {
        let from = *now;
        while let Some(ms) = p.step(off, *now, b) {
            *now = now.wrapping_add(ms);
        }
        now.wrapping_sub(from)
    }

    #[test]
    fn down_and_up_in_dells_order() {
        let mut p = Panel::found(AS_FOUND).unwrap();
        let mut b = Play {
            reg: [0xF, 8],
            ..Play::default()
        };
        // (the time wraps on the way)
        let mut now = u32::MAX - 30;
        let took = way(&mut p, &mut b, true, &mut now);
        assert!((90..=100).contains(&took), "{took}");
        assert!(p.dark() && !p.lit());
        assert_eq!(b.reg, [0, 0]);
        assert_eq!(
            b.said,
            [
                "word8:c5", "12.4=0", "14.8=0", "12.1=0", "12.2=0", "word8:c6", "pin53=0", "12.8=0"
            ]
        );
        b.said.clear();
        let took = way(&mut p, &mut b, false, &mut now);
        assert!((21..=25).contains(&took), "{took}");
        assert!(p.lit());
        assert_eq!(b.reg, [0xF, 8]);
        assert_eq!(
            b.said,
            [
                "12.8=1", "pin53=1", "word8:c7", "word8:c5", "12.4=1", "12.1=1", "14.8=1",
                "12.2=1", "word8:c1"
            ]
        );
    }

    #[test]
    fn a_tried_word_is_never_the_supplies_nor_sent_in_the_dark() {
        let mut p = Panel::found(AS_FOUND).unwrap();
        let mut b = Play::default();
        for reg in 0..=255 {
            for v in 0..=255 {
                let may = reg == 0 && v < 32 && v & 0xC == 0xC;
                assert_eq!(p.try_word(reg, v, &mut b), may, "{reg} {v}");
            }
        }
        assert_eq!(b.said.len(), 8);
        assert_eq!(b.said[..2], ["word8:c", "word8:d"]);
        // (GPIO106 stops the X51v when low: never one of the panel's pins)
        assert!(!PINS.contains(&106));
        let _ = p.step(true, 0, &mut b);
        b.said.clear();
        assert!(!p.try_word(0, 0xF, &mut b));
        assert!(b.said.is_empty());
    }

    #[test]
    fn no_step_before_its_time_and_nothing_once_there() {
        let mut p = Panel::found(AS_FOUND).unwrap();
        let mut b = Play::default();
        assert_eq!(p.step(false, 5, &mut b), None);
        assert!(b.said.is_empty());
        let ms = p.step(true, 5, &mut b).unwrap();
        let n = b.said.len();
        assert_eq!(p.step(true, 5 + ms - 1, &mut b), Some(1));
        assert_eq!(b.said.len(), n);
        assert!(p.step(true, 5 + ms, &mut b).is_some());
        assert!(b.said.len() > n);
    }

    #[test]
    fn a_touch_on_the_way_down_ends_that_way_first() {
        // wherever it comes, the panel ends lit with every supply up, and
        // sees the whole of both orders
        for cut in 0..7 {
            let mut p = Panel::found(AS_FOUND).unwrap();
            let mut b = Play {
                reg: [0xF, 8],
                ..Play::default()
            };
            let mut now = 0;
            for _ in 0..=cut {
                now += p.step(true, now, &mut b).unwrap_or(0);
            }
            way(&mut p, &mut b, false, &mut now);
            assert!(p.lit());
            assert_eq!((b.reg, b.said.len()), ([0xF, 8], 17), "{cut}");
        }
    }

    #[test]
    fn a_crash_brings_it_back() {
        for steps in 0..9 {
            let mut p = Panel::found(AS_FOUND).unwrap();
            let mut b = Play {
                reg: [0xF, 8],
                ..Play::default()
            };
            let mut now = 0;
            for _ in 0..steps {
                now += p.step(true, now, &mut b).unwrap_or(0);
            }
            p.rescue(&mut b, |ms| assert!(ms <= 21));
            assert!(p.lit());
            assert_eq!(b.reg, [0xF, 8]);
        }
    }

    #[test]
    fn eight_colors_are_never_left_behind() {
        let mut b = Play {
            reg: [0xF, 8],
            ..Play::default()
        };
        let mut p = Panel::found(AS_FOUND).unwrap();
        // the start: whatever an earlier run left, every color; then once each
        assert!(p.colors(false, &mut b) && !p.colors(false, &mut b));
        assert!(p.colors(true, &mut b) && !p.colors(true, &mut b));
        assert_eq!(b.said, ["word8:f", "word8:d"]);
        // a crash with the panel lit
        b.said.clear();
        p.rescue(&mut b, |_| panic!("lit: nothing to wait for"));
        assert_eq!(b.said, ["word8:f"]);
        // the supplies off: every color first, and none sent in the dark
        p.colors(true, &mut b);
        b.said.clear();
        let mut now = 0;
        way(&mut p, &mut b, true, &mut now);
        assert_eq!(b.said[0], "word8:f");
        assert!(!p.colors(true, &mut b));
    }

    #[test]
    fn a_panel_found_off_is_brought_up_in_dells_order() {
        let mut p = Panel::found(Found {
            supplies: 0,
            more: 0,
            ..AS_FOUND
        })
        .unwrap();
        assert!(p.dark());
        let (mut a, mut b) = (Play::default(), Play::default());
        assert!(!p.colors(false, &mut b), "no word to a dark panel");
        way(&mut p, &mut b, false, &mut 0);
        assert!(p.lit());
        assert_eq!(b.reg, [0xF, 8]);
        // as after a way down of its own
        let mut q = Panel::found(AS_FOUND).unwrap();
        let mut now = 0;
        way(&mut q, &mut a, true, &mut now);
        a.said.clear();
        way(&mut q, &mut a, false, &mut now);
        assert_eq!(a.said, b.said);
        assert!(p.colors(false, &mut b), "every color, once lit");
    }

    #[test]
    fn a_board_not_as_expected_is_left_alone() {
        for f in [
            Found {
                supplies: 0,
                ..AS_FOUND
            },
            Found {
                supplies: 0,
                more: 0,
                pins_plain: false,
                ..AS_FOUND
            },
            Found {
                supplies: 0x5,
                ..AS_FOUND
            },
            Found {
                more: 0,
                ..AS_FOUND
            },
            Found {
                pins_plain: false,
                ..AS_FOUND
            },
            Found {
                sharp: false,
                ..AS_FOUND
            },
        ] {
            assert!(Panel::found(f).is_none(), "{f:?}");
        }
    }
}
