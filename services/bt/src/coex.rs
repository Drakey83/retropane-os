//! Wi-Fi and Bluetooth on one band (R673): what the Bluetooth radio is
//! told while the ACX100 is on the air.
//!
//! Dell's driver (`BTHCI.dll`, finding only, docs/hw/bluetooth.md) sends
//! TI's "Soft Gemini" command `0xFE15` with Wi-Fi's power: the BRF6150 and
//! the ACX100 then share the air over their coexistence lines (the Wi-Fi
//! side's combo bit, docs/hw/acx100.md). It leaves the hops to the radio's
//! own channel assessment, which takes seconds of lost packets to learn
//! where Wi-Fi is. Linux's TI drivers do the same handshake on the Wi-Fi
//! side only. Ours adds what the OS already knows: the channel Wi-Fi
//! joined, given to the radio as the host's channel map (HCI 1.2's Set AFH
//! Host Channel Classification), so the hops leave that band from the
//! first packet. The two commands go one at a time, the next on the
//! first's Command Complete (or after [`WAIT_MS`] with none: a radio that
//! doesn't answer a vendor command never stops the rest).

use crate::command;

/// TI's Soft Gemini command (vendor).
pub const SOFT_GEMINI: u16 = 0xFE15;
/// HCI_Set_AFH_Host_Channel_Classification.
pub const SET_AFH_HOST_CLASS: u16 = 0x0C3F;
/// HCI_Write_AFH_Channel_Assessment_Mode: the radio's own channel checks.
pub const WRITE_AFH_ASSESSMENT: u16 = 0x0C49;
/// The channel scores kept across connections (`a2dp::channels`), as the
/// test image kept them (bta2dp-0045 to -0049).
pub const SCORES_PATH: &str = "RetroPane/bt/afh-scores.bin";

/// The host's channel map from the kept scores and Wi-Fi's channel: the
/// channels scored good, Wi-Fi's band left out, at least the
/// specification's 20 (the best of the rest, Wi-Fi's band last). Without
/// scores, [`host_map`]. bta2dp-0047 to -0049 (the A50): started on its
/// good channels only, the link waited 0-12% where every channel had it
/// waiting half the time; os-0044 ran on all 79 bar Wi-Fi's, the radio
/// full half the music's passes.
#[must_use]
pub fn map_for(scores: Option<&[u8; crate::a2dp::channels::N]>, air: Option<u8>) -> [u8; 10] {
    let wifi = host_map(air);
    let Some(sc) = scores else { return wifi };
    let mut sc = *sc;
    for (c, s) in sc.iter_mut().enumerate() {
        if wifi[c / 8] >> (c % 8) & 1 == 0 {
            *s = 0;
        }
    }
    crate::a2dp::channels::seed(&sc)
}
/// A command unanswered this long: the next one goes anyway.
pub const WAIT_MS: u32 = 1000;
/// Bluetooth's channels left out on each side of a Wi-Fi channel's
/// centre: 802.11b's spectrum is 22 MHz wide (+-11 MHz).
pub const HALF_WIDTH_MHZ: u32 = 11;

/// Dell's Soft Gemini parameters (`TICoexEnable.bts` / `TICoexDisable.bts`,
/// TI's of 2004-06-13): Wi-Fi on, or off.
#[must_use]
pub const fn soft_gemini(wifi_on: bool) -> [u8; 18] {
    let m = if wifi_on { 0x00 } else { 0xFF };
    let mut p = [0xFF; 18];
    p[0] = wifi_on as u8;
    p[1] = 0xE9;
    p[2] = 0x01;
    p[14] = m;
    p[15] = m;
    p[17] = m;
    p
}

/// The host's channel map with Wi-Fi on `channel` (1-14; `None` or 0:
/// Wi-Fi not on one channel, every channel left to the radio): bit `n`
/// is Bluetooth's channel at 2402 + n MHz, set where it may hop, bit 79
/// clear as the specification requires.
#[must_use]
pub fn host_map(channel: Option<u8>) -> [u8; 10] {
    let centre = match channel {
        Some(c @ 1..=13) => Some(2407 + 5 * u32::from(c)),
        Some(14) => Some(2484),
        _ => None,
    };
    let mut map = [0u8; 10];
    for n in 0..79u32 {
        let f = 2402 + n;
        let near = centre.is_some_and(|c| f.abs_diff(c) <= HALF_WIDTH_MHZ);
        if !near {
            map[(n / 8) as usize] |= 1 << (n % 8);
        }
    }
    map
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Step {
    Idle,
    /// Soft Gemini sent at `at`, for this Wi-Fi state.
    Gemini {
        at: u32,
        air: Option<u8>,
    },
    /// R1032: the radio's channel checks turned off at `at` (a refresh:
    /// its own verdicts dropped before they're turned on again).
    AssessOff {
        at: u32,
        air: Option<u8>,
    },
    /// The radio's channel checks turned on at `at`.
    Assess {
        at: u32,
        air: Option<u8>,
    },
    /// The map sent at `at`.
    Map {
        at: u32,
        air: Option<u8>,
    },
}

/// What the radio has been told of Wi-Fi, and what it is told next.
#[derive(Clone, Copy, Debug)]
pub struct Coex {
    /// Wi-Fi now: `None` off, `Some(0)` on but on no one channel (looking),
    /// `Some(c)` joined on channel `c`.
    want: Option<u8>,
    /// What the radio last took in full (`None`: nothing since power-up).
    told: Option<Option<u8>>,
    step: Step,
    /// The kept channel scores, if the card had them.
    scores: Option<[u8; crate::a2dp::channels::N]>,
    /// R850's trial: Soft Gemini told "Wi-Fi off" though it is on, to
    /// measure what the chips' handshake costs the music.
    gemini_off: bool,
    /// R1032: the next telling turns the radio's channel checks off first.
    reassess: bool,
}

impl Default for Coex {
    fn default() -> Self {
        Self::new()
    }
}

impl Coex {
    /// Nothing told yet, Wi-Fi off.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            want: None,
            told: None,
            step: Step::Idle,
            scores: None,
            gemini_off: false,
            reassess: false,
        }
    }

    /// R850's trial: Soft Gemini on as Wi-Fi's state says (`true`, the
    /// normal), or told Wi-Fi is off whatever it is (`false`); told afresh
    /// on a change.
    pub fn trial_gemini(&mut self, on: bool) {
        if self.gemini_off == on {
            self.gemini_off = !on;
            self.told = None;
        }
    }

    /// The kept channel scores ([`SCORES_PATH`]): the map given from now
    /// on starts from them (told afresh).
    pub fn set_scores(&mut self, scores: [u8; crate::a2dp::channels::N]) {
        self.scores = Some(scores);
        self.told = None;
    }

    /// R1032 (today-0241: the A50's link went from 34 channels to the floor
    /// of 20 in 109 s and stayed there; a channel the radio's checks drop
    /// is never offered again, so the map only shrinks): every channel
    /// outside Wi-Fi's band offered again (the kept scores, from test
    /// images days old, set aside), and the radio's own checks turned off
    /// and on so its old verdicts go. Told afresh.
    pub fn refresh(&mut self) {
        self.scores = None;
        self.reassess = true;
        self.told = None;
    }

    /// The map the radio is given now.
    #[must_use]
    pub fn map(&self) -> [u8; 10] {
        map_for(self.scores.as_ref(), self.want)
    }

    /// Wi-Fi now, as [`Coex::set`] was told.
    #[must_use]
    pub const fn air(&self) -> Option<u8> {
        self.want
    }

    /// The radio powered up (again): it knows nothing; told afresh.
    pub fn reset(&mut self) {
        self.told = None;
        self.step = Step::Idle;
    }

    /// Wi-Fi's state now (see [`Coex`]'s `want`).
    pub fn set(&mut self, air: Option<u8>) {
        self.want = air;
    }

    /// Whether the radio knows Wi-Fi's state now.
    #[must_use]
    pub fn settled(&self) -> bool {
        self.step == Step::Idle && self.told == Some(self.want)
    }

    /// The next command to send, given the opcode a Command Complete just
    /// answered (if any): its length in `out`.
    pub fn next(&mut self, now: u32, completed: Option<u16>, out: &mut [u8]) -> Option<usize> {
        match self.step {
            Step::Gemini { at, air }
                if self.reassess
                    && (completed == Some(SOFT_GEMINI) || now.wrapping_sub(at) > WAIT_MS) =>
            {
                self.reassess = false;
                self.step = Step::AssessOff { at: now, air };
                return command(WRITE_AFH_ASSESSMENT, &[0], out);
            }
            Step::Gemini { at, air } | Step::AssessOff { at, air }
                if completed == Some(SOFT_GEMINI)
                    || completed == Some(WRITE_AFH_ASSESSMENT)
                    || now.wrapping_sub(at) > WAIT_MS =>
            {
                self.step = Step::Assess { at: now, air };
                // the radio's own checks on, as the test image turned them
                // on (bta2dp-0031 found them off): it drops the channels it
                // hears busy from the map given
                return command(WRITE_AFH_ASSESSMENT, &[1], out);
            }
            Step::Assess { at, air }
                if completed == Some(WRITE_AFH_ASSESSMENT) || now.wrapping_sub(at) > WAIT_MS =>
            {
                self.step = Step::Map { at: now, air };
                return command(SET_AFH_HOST_CLASS, &map_for(self.scores.as_ref(), air), out);
            }
            Step::Map { at, air }
                if completed == Some(SET_AFH_HOST_CLASS) || now.wrapping_sub(at) > WAIT_MS =>
            {
                self.step = Step::Idle;
                self.told = Some(air);
            }
            Step::Gemini { .. }
            | Step::AssessOff { .. }
            | Step::Assess { .. }
            | Step::Map { .. } => {
                return None;
            }
            Step::Idle => {}
        }
        if self.told == Some(self.want) {
            return None;
        }
        let air = self.want;
        self.step = Step::Gemini { at: now, air };
        command(
            SOFT_GEMINI,
            &soft_gemini(air.is_some() && !self.gemini_off),
            out,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op(b: &[u8]) -> u16 {
        u16::from_le_bytes([b[1], b[2]])
    }

    /// R1032: a refresh offers every channel outside Wi-Fi's band (the
    /// kept scores set aside) and turns the radio's checks off, then on,
    /// before the map.
    #[test]
    fn a_refresh_drops_the_old_verdicts_and_offers_every_channel_again() {
        let mut c = Coex::new();
        c.set_scores([0; crate::a2dp::channels::N]);
        c.set(Some(11));
        let mut b = [0u8; 32];
        let mut run = |c: &mut Coex, t: u32| -> Vec<(u16, Vec<u8>)> {
            let mut sent = Vec::new();
            let mut done = None;
            for k in 0..8 {
                if let Some(n) = c.next(t + k, done, &mut b) {
                    let o = op(&b[..n]);
                    sent.push((o, b[4..n].to_vec()));
                    done = Some(o);
                } else {
                    done = None;
                }
            }
            sent
        };
        let first = run(&mut c, 0);
        assert_eq!(
            first.iter().map(|x| x.0).collect::<Vec<_>>(),
            [SOFT_GEMINI, WRITE_AFH_ASSESSMENT, SET_AFH_HOST_CLASS]
        );
        assert!(c.settled());
        c.refresh();
        let again = run(&mut c, 100);
        assert_eq!(
            again.iter().map(|x| x.0).collect::<Vec<_>>(),
            [
                SOFT_GEMINI,
                WRITE_AFH_ASSESSMENT,
                WRITE_AFH_ASSESSMENT,
                SET_AFH_HOST_CLASS
            ]
        );
        assert_eq!(again[1].1, [0]);
        assert_eq!(again[2].1, [1]);
        assert_eq!(again[3].1, host_map(Some(11)));
        assert!(c.settled());
    }

    #[test]
    fn soft_gemini_is_dells_bytes() {
        let on = [
            0x01, 0xE9, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
            0x00, 0x00, 0xFF, 0x00,
        ];
        assert_eq!(soft_gemini(true), on);
        let mut off = [0xFF; 18];
        off[..3].copy_from_slice(&[0x00, 0xE9, 0x01]);
        assert_eq!(soft_gemini(false), off);
    }

    fn set(map: &[u8; 10], n: u32) -> bool {
        map[(n / 8) as usize] >> (n % 8) & 1 == 1
    }

    #[test]
    fn the_map_leaves_out_the_joined_channels_22_mhz_and_keeps_20_or_more() {
        // no Wi-Fi channel: all 79, bit 79 clear
        let all = host_map(None);
        assert_eq!(all, host_map(Some(0)));
        assert!((0..79).all(|n| set(&all, n)));
        assert!(!set(&all, 79));
        for c in 1..=14u8 {
            let m = host_map(Some(c));
            let centre = if c == 14 {
                2484
            } else {
                2407 + 5 * u32::from(c)
            };
            let mut good = 0;
            for n in 0..79 {
                let f = 2402 + n;
                assert_eq!(set(&m, n), f.abs_diff(centre) > 11, "channel {c}, {f} MHz");
                good += u32::from(set(&m, n));
            }
            assert!(good >= 20, "channel {c}: {good}");
            assert!(!set(&m, 79));
        }
        // channel 6 (2437 MHz): 2426-2448 out, 23 channels
        let six = host_map(Some(6));
        assert!(set(&six, 23) && !set(&six, 24) && !set(&six, 46) && set(&six, 47));
    }

    #[test]
    fn one_command_at_a_time_and_the_next_on_its_answer() {
        let mut c = Coex::new();
        let mut out = [0u8; 32];
        // Wi-Fi off and nothing told since power-up: told off
        let n = c.next(0, None, &mut out).unwrap();
        assert_eq!(op(&out[..n]), SOFT_GEMINI);
        assert_eq!(out[4], 0);
        // nothing more until the answer
        assert!(c.next(10, None, &mut out).is_none());
        let n = c.next(15, Some(SOFT_GEMINI), &mut out).unwrap();
        assert_eq!((op(&out[..n]), out[4]), (WRITE_AFH_ASSESSMENT, 1));
        let n = c.next(20, Some(WRITE_AFH_ASSESSMENT), &mut out).unwrap();
        assert_eq!(op(&out[..n]), SET_AFH_HOST_CLASS);
        assert_eq!(&out[4..14], &host_map(None));
        assert!(c.next(30, Some(SET_AFH_HOST_CLASS), &mut out).is_none());
        assert!(c.settled());
        // Wi-Fi joins channel 11: told on, then its map
        c.set(Some(11));
        assert!(!c.settled());
        let n = c.next(40, None, &mut out).unwrap();
        assert_eq!((op(&out[..n]), out[4]), (SOFT_GEMINI, 1));
        c.next(45, Some(SOFT_GEMINI), &mut out).unwrap();
        let n = c.next(50, Some(WRITE_AFH_ASSESSMENT), &mut out).unwrap();
        assert_eq!(&out[4..n], &host_map(Some(11)));
        assert!(c.next(60, Some(SET_AFH_HOST_CLASS), &mut out).is_none());
        assert!(c.settled());
        // nothing again while it holds
        assert!(c.next(70, None, &mut out).is_none());
    }

    #[test]
    fn a_change_mid_way_is_told_after_and_a_silent_radio_never_stops_it() {
        let mut c = Coex::new();
        let mut out = [0u8; 32];
        c.set(Some(0));
        c.next(0, None, &mut out).unwrap();
        // Wi-Fi joins channel 1 while Soft Gemini is unanswered
        c.set(Some(1));
        // no answer: the map goes after the wait (for the state sent)
        assert!(c.next(WAIT_MS, None, &mut out).is_none());
        c.next(WAIT_MS + 1, None, &mut out).unwrap();
        let n = c.next(2 * WAIT_MS + 2, None, &mut out).unwrap();
        assert_eq!(&out[4..n], &host_map(Some(0)));
        // no answer again: then the new state from the start
        let n = c.next(3 * WAIT_MS + 3, None, &mut out).unwrap();
        assert_eq!((op(&out[..n]), out[4]), (SOFT_GEMINI, 1));
        c.next(3 * WAIT_MS + 4, Some(SOFT_GEMINI), &mut out)
            .unwrap();
        c.next(3 * WAIT_MS + 5, Some(WRITE_AFH_ASSESSMENT), &mut out)
            .unwrap();
        assert_eq!(&out[4..14], &host_map(Some(1)));
        c.next(3 * WAIT_MS + 6, Some(SET_AFH_HOST_CLASS), &mut out);
        assert!(c.settled());
        // a power-up tells it all again
        c.reset();
        assert!(!c.settled());
        assert!(c.next(0, None, &mut out).is_some());
    }

    /// bta2dp-0047 to -0049: the A50's link clean once started on its good
    /// channels only. The kept scores give the map, Wi-Fi's band always
    /// left out, never fewer than 20 channels.
    /// R850's trial: Soft Gemini told Wi-Fi is off while it is on, then
    /// back, each a fresh telling; the map unchanged.
    #[test]
    fn the_trial_turns_soft_gemini_off_and_back() {
        let mut c = Coex::new();
        let mut out = [0u8; 32];
        c.set(Some(11));
        let mut tell = |c: &mut Coex| {
            let n = c.next(0, None, &mut out).unwrap();
            let first = out[4];
            assert_eq!(op(&out[..n]), SOFT_GEMINI);
            c.next(1, Some(SOFT_GEMINI), &mut out).unwrap();
            c.next(2, Some(WRITE_AFH_ASSESSMENT), &mut out).unwrap();
            assert_eq!(&out[4..14], &host_map(Some(11)));
            assert!(c.next(3, Some(SET_AFH_HOST_CLASS), &mut out).is_none());
            first
        };
        assert_eq!(tell(&mut c), 1);
        c.trial_gemini(false);
        assert!(!c.settled());
        assert_eq!(tell(&mut c), 0);
        c.trial_gemini(false);
        assert!(c.settled());
        c.trial_gemini(true);
        assert_eq!(tell(&mut c), 1);
    }

    #[test]
    fn the_map_is_the_good_channels_without_wi_fis_band() {
        use crate::a2dp::channels::{N, SEED_MIN, count};
        let bit = |m: &[u8; 10], c: usize| m[c / 8] >> (c % 8) & 1 == 1;
        // good everywhere but 0-29
        let sc: [u8; N] = core::array::from_fn(|c| if c < 30 { 40 } else { 200 });
        let m = map_for(Some(&sc), None);
        assert_eq!(count(&m), 49);
        assert!(!bit(&m, 10) && bit(&m, 30) && !bit(&m, 79));
        // Wi-Fi on 11 (2462 MHz): 2451-2473 out, channels 49-71
        let m = map_for(Some(&sc), Some(11));
        assert!((49..=71).all(|c| !bit(&m, c)));
        assert!(bit(&m, 48) && bit(&m, 72));
        assert!(count(&m) >= SEED_MIN);
        // few good channels: padded to 20, Wi-Fi's band last
        let few: [u8; N] = core::array::from_fn(|c| {
            if c < 5 {
                200
            } else if c >= 49 {
                120
            } else {
                100
            }
        });
        let m = map_for(Some(&few), Some(11));
        assert_eq!(count(&m), SEED_MIN);
        assert!((49..=71).all(|c| !bit(&m, c)));
        // no scores: as before
        assert_eq!(map_for(None, Some(6)), host_map(Some(6)));
        // the scores set: told again, with them
        let mut c = Coex::new();
        let mut out = [0u8; 32];
        c.next(0, None, &mut out);
        c.next(1, Some(SOFT_GEMINI), &mut out);
        c.next(2, Some(WRITE_AFH_ASSESSMENT), &mut out);
        c.next(3, Some(SET_AFH_HOST_CLASS), &mut out);
        assert!(c.settled());
        c.set_scores(sc);
        assert!(!c.settled());
        assert_eq!(c.map(), map_for(Some(&sc), None));
    }
}
