//! Joining a network: the chip's JOIN, then open-system authentication
//! and association, as a machine with no I/O of its own (the caller sends
//! what it says and hands it what arrives), so every path is host-tested.
//!
//! Rule 0 (acx100.md "Joining"): Windows Mobile's driver JOINs with 48
//! bytes (`FUN_024f2e70`) and then runs the exchange; Linux's mac80211
//! probes the network first when its scan data is old, and waits 200 ms
//! for each answer, three tries each (`IEEE80211_AUTH_TIMEOUT`). Ours
//! joins straight from the passive scan's [`Bss`] (rates, interval,
//! capability, DTIM all heard already: no probe), and a request the
//! access point never acknowledged (the chip's own retries spent, read
//! from the send's result) is sent again at once rather than after the
//! wait, so a lost frame costs a few milliseconds, not 200.

use crate::frame::{self, Answer, Bss, rate};

/// JOIN's parameters (Windows Mobile's `FUN_024f2e70`, 48 bytes; the
/// fields as acx-mac80211's `acx_joinbss` names them, every one matching
/// where the decompile is clear): the BSSID in reversed byte order, the
/// beacon interval, the DTIM period, the basic and supported rate masks
/// (Claim: their offsets, 9 and 10, from acx-mac80211; Ghidra lays the
/// two masks outside the block), the rate (in 100 kbit/s) and preamble of
/// frames the chip makes itself, the mode (2: a station,
/// `FUN_024eee28`), the channel, and the name.
#[must_use]
pub fn join_params(bss: &Bss) -> [u8; 48] {
    let mut p = [0u8; 48];
    for (k, b) in bss.bssid.iter().rev().enumerate() {
        p[k] = *b;
    }
    p[6..8].copy_from_slice(&bss.interval.to_le_bytes());
    p[8] = bss.dtim.max(1);
    let basic = if bss.basic == 0 { rate::R1 } else { bss.basic };
    p[9] = basic;
    p[10] = bss.rates | basic;
    // the chip's own frames at the slowest basic rate: every station of
    // the network can hear them
    let slowest = (0..4)
        .map(|k| 1u8 << k)
        .find(|b| basic & b != 0)
        .unwrap_or(rate::R1);
    p[11] = match slowest {
        rate::R1 => 10,
        rate::R2 => 20,
        rate::R5_5 => 55,
        _ => 110,
    };
    p[12] = 0;
    p[13] = MODE_STATION;
    p[14] = bss.channel;
    let name = bss.name();
    p[15] = name.len() as u8;
    p[16..16 + name.len()].copy_from_slice(name);
    p
}

/// JOIN's mode byte for a station of an access point's network.
pub const MODE_STATION: u8 = 2;

/// How long an answer is waited for before the request goes again
/// (802.11's own retries happen in the chip first).
pub const ANSWER_MS: u32 = 200;
/// Each request's tries.
pub const TRIES: u8 = 3;
/// The listen interval asked for, in beacons (the access point keeps
/// frames for a sleeping station this long).
pub const LISTEN: u16 = 10;

/// Where a join stands.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    /// Waiting for the authentication's answer (try `n`, sent at `at` ms).
    Auth {
        /// The try (1 to [`TRIES`]).
        n: u8,
        /// When it was sent, in ms.
        at: u32,
    },
    /// Waiting for the association's answer.
    Assoc {
        /// The try (1 to [`TRIES`]).
        n: u8,
        /// When it was sent, in ms.
        at: u32,
    },
    /// Joined: the association ID.
    Joined {
        /// The association ID the access point gave.
        aid: u16,
    },
    /// Gave up, and why.
    Failed(Why),
}

/// Why a join failed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Why {
    /// No answer to the authentication after every try.
    NoAuthAnswer,
    /// The access point refused the authentication (its status).
    AuthRefused(u16),
    /// No answer to the association after every try.
    NoAssocAnswer,
    /// The access point refused the association (its status).
    AssocRefused(u16),
    /// No 802.11b rate in common.
    NoRate,
    /// Protected in a way this station can't join (WEP, WPA, or an RSN
    /// network without WPA2-Personal's CCMP and PSK).
    Unsupported,
    /// The network sent a deauthentication or disassociation (its reason).
    SentAway(u16),
}

/// What the caller does next.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Do {
    /// Send this many bytes of the frame buffer (the caller's own, given
    /// to [`Join::start`] and the rest).
    Send(usize),
    /// Nothing yet.
    Wait,
    /// Joined: the association ID.
    Joined(u16),
    /// Failed.
    Failed(Why),
}

/// A join in progress with one network.
#[derive(Clone, Copy, Debug)]
pub struct Join {
    sta: [u8; 6],
    bss: Bss,
    seq: u16,
    state: State,
}

impl Join {
    /// Starts joining `bss` as `sta` at `now` ms (the chip's JOIN already
    /// sent with [`join_params`]): the authentication request into `out`.
    pub fn start(sta: [u8; 6], bss: Bss, now: u32, out: &mut [u8]) -> (Self, Do) {
        let mut j = Self {
            sta,
            bss,
            seq: 0,
            state: State::Auth { n: 1, at: now },
        };
        let joinable = match bss.protection {
            frame::Protection::Open => true,
            frame::Protection::Rsn => bss.psk_ccmp,
            frame::Protection::Wep | frame::Protection::Wpa => false,
        };
        if !joinable {
            let d = j.fail(Why::Unsupported);
            return (j, d);
        }
        let d = j.send_auth(out);
        (j, d)
    }

    /// Where it stands.
    #[must_use]
    pub fn state(&self) -> State {
        self.state
    }

    fn next_seq(&mut self) -> u16 {
        self.seq = (self.seq + 1) & 0xFFF;
        self.seq
    }

    fn send_auth(&mut self, out: &mut [u8]) -> Do {
        let seq = self.next_seq();
        match frame::auth_request(&self.sta, &self.bss.bssid, seq, out) {
            Some(n) => Do::Send(n),
            None => self.fail(Why::NoAuthAnswer),
        }
    }

    fn send_assoc(&mut self, out: &mut [u8]) -> Do {
        let seq = self.next_seq();
        match frame::assoc_request(&self.sta, &self.bss, LISTEN, seq, out) {
            Some(n) => Do::Send(n),
            None => self.fail(Why::NoRate),
        }
    }

    fn fail(&mut self, why: Why) -> Do {
        self.state = State::Failed(why);
        Do::Failed(why)
    }

    /// A frame received at `now` ms; the next request into `out` if it
    /// moved the join on.
    pub fn on_frame(&mut self, f: &[u8], now: u32, out: &mut [u8]) -> Do {
        let Some(a) = frame::parse_answer(f, &self.sta, &self.bss.bssid) else {
            return Do::Wait;
        };
        match (self.state, a) {
            (_, Answer::Deauth(r) | Answer::Disassoc(r)) => self.fail(Why::SentAway(r)),
            (State::Auth { .. }, Answer::Auth(0)) => {
                self.state = State::Assoc { n: 1, at: now };
                self.send_assoc(out)
            }
            (State::Auth { .. }, Answer::Auth(s)) => self.fail(Why::AuthRefused(s)),
            (State::Assoc { .. }, Answer::Assoc(0, aid)) => {
                self.state = State::Joined { aid };
                Do::Joined(aid)
            }
            (State::Assoc { .. }, Answer::Assoc(s, _)) => self.fail(Why::AssocRefused(s)),
            // an answer to a request no longer waited on
            _ => Do::Wait,
        }
    }

    /// The request just sent finished at `now` ms, `acked` if the access
    /// point acknowledged it (the send's result): one never acknowledged
    /// goes again at once (or the join fails after [`TRIES`]).
    pub fn on_sent(&mut self, acked: bool, now: u32, out: &mut [u8]) -> Do {
        if acked {
            return Do::Wait;
        }
        self.again(now, out)
    }

    /// Time passing (`now` ms): a request unanswered for [`ANSWER_MS`]
    /// goes again (or the join fails after [`TRIES`]).
    pub fn on_tick(&mut self, now: u32, out: &mut [u8]) -> Do {
        match self.state {
            State::Auth { at, .. } | State::Assoc { at, .. }
                if now.wrapping_sub(at) >= ANSWER_MS =>
            {
                self.again(now, out)
            }
            _ => Do::Wait,
        }
    }

    fn again(&mut self, now: u32, out: &mut [u8]) -> Do {
        match self.state {
            State::Auth { n, .. } if n >= TRIES => self.fail(Why::NoAuthAnswer),
            State::Auth { n, .. } => {
                self.state = State::Auth { n: n + 1, at: now };
                self.send_auth(out)
            }
            State::Assoc { n, .. } if n >= TRIES => self.fail(Why::NoAssocAnswer),
            State::Assoc { n, .. } => {
                self.state = State::Assoc { n: n + 1, at: now };
                self.send_assoc(out)
            }
            _ => Do::Wait,
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::frame::{ASSOC_REQUEST, ASSOC_RESPONSE, AUTH, DEAUTH, HEADER};
    use std::vec::Vec;

    const STA: [u8; 6] = [2, 0x52, 0, 0, 0, 9];
    const AP: [u8; 6] = [2, 0x52, 0x50, 0, 0, 1];

    fn bss() -> Bss {
        let mut ssid = [0u8; 32];
        ssid[..4].copy_from_slice(b"Home");
        Bss {
            bssid: AP,
            ssid,
            ssid_len: 4,
            channel: 6,
            top_rate: 22,
            ofdm: false,
            b_joins: true,
            protection: frame::Protection::Open,
            interval: 100,
            cap: 0x0021,
            rates: rate::R1 | rate::R2 | rate::R5_5 | rate::R11,
            basic: rate::R1 | rate::R2,
            dtim: 3,
            rsn: [0; frame::RSN_MAX],
            rsn_len: 0,
            psk_ccmp: false,
        }
    }

    fn from_ap(fc: u8, body: &[u8]) -> Vec<u8> {
        let mut f = std::vec![0u8; HEADER];
        f[0] = fc;
        f[4..10].copy_from_slice(&STA);
        f[10..16].copy_from_slice(&AP);
        f[16..22].copy_from_slice(&AP);
        f.extend_from_slice(body);
        f
    }

    #[test]
    fn join_params_are_windows_mobiles_layout() {
        let p = join_params(&bss());
        assert_eq!(&p[..6], &[1, 0, 0, 0x50, 0x52, 2], "the BSSID reversed");
        assert_eq!(&p[6..8], &[100, 0]);
        assert_eq!(p[8], 3, "DTIM");
        assert_eq!(
            (p[9], p[10]),
            (0x03, 0x0F),
            "basic 1 and 2; all four offered"
        );
        assert_eq!(p[11], 10, "the chip's own frames at 1 Mbit/s");
        assert_eq!((p[13], p[14], p[15]), (MODE_STATION, 6, 4));
        assert_eq!(&p[16..20], b"Home");
        assert!(p[20..].iter().all(|b| *b == 0));
        // a network requiring 11 Mbit/s only; no DTIM heard yet
        let fast = Bss {
            basic: rate::R11,
            dtim: 0,
            ..bss()
        };
        let q = join_params(&fast);
        assert_eq!((q[8], q[9], q[11]), (1, rate::R11, 110));
    }

    #[test]
    fn a_join_authenticates_then_associates() {
        let mut out = [0u8; 128];
        let (mut j, d) = Join::start(STA, bss(), 1000, &mut out);
        assert_eq!(d, Do::Send(30));
        assert_eq!(out[0], AUTH);
        assert_eq!(j.on_sent(true, 1002, &mut out), Do::Wait);
        assert_eq!(j.on_tick(1100, &mut out), Do::Wait, "still waiting");
        let d = j.on_frame(&from_ap(AUTH, &[0, 0, 2, 0, 0, 0]), 1010, &mut out);
        let Do::Send(n) = d else { panic!("{d:?}") };
        assert_eq!(out[0], ASSOC_REQUEST);
        assert_eq!(&out[22..24], &[0x20, 0], "the next sequence number");
        assert!(n > HEADER + 4);
        let d = j.on_frame(
            &from_ap(ASSOC_RESPONSE, &[0x21, 0, 0, 0, 5, 0xC0]),
            1020,
            &mut out,
        );
        assert_eq!(d, Do::Joined(5));
        assert_eq!(j.state(), State::Joined { aid: 5 });
        // once joined, a stray answer changes nothing; a deauth ends it
        assert_eq!(
            j.on_frame(&from_ap(AUTH, &[0, 0, 2, 0, 0, 0]), 1030, &mut out),
            Do::Wait
        );
        assert_eq!(j.on_tick(5000, &mut out), Do::Wait);
        assert_eq!(
            j.on_frame(&from_ap(DEAUTH, &[3, 0]), 6000, &mut out),
            Do::Failed(Why::SentAway(3))
        );
    }

    #[test]
    fn an_unacknowledged_request_goes_again_at_once_and_an_unanswered_one_after_the_wait() {
        let mut out = [0u8; 128];
        let (mut j, _) = Join::start(STA, bss(), 0, &mut out);
        // not acknowledged: again now, not after 200 ms
        assert_eq!(j.on_sent(false, 5, &mut out), Do::Send(30));
        assert_eq!(j.state(), State::Auth { n: 2, at: 5 });
        // acknowledged but unanswered: again after the wait
        assert_eq!(j.on_sent(true, 6, &mut out), Do::Wait);
        assert_eq!(j.on_tick(204, &mut out), Do::Wait);
        assert_eq!(j.on_tick(205, &mut out), Do::Send(30));
        assert_eq!(
            j.on_tick(405, &mut out),
            Do::Failed(Why::NoAuthAnswer),
            "three tries"
        );
        // the association likewise
        let (mut j, _) = Join::start(STA, bss(), 0, &mut out);
        j.on_frame(&from_ap(AUTH, &[0, 0, 2, 0, 0, 0]), 10, &mut out);
        assert!(matches!(j.on_sent(false, 11, &mut out), Do::Send(_)));
        assert!(matches!(j.on_tick(211, &mut out), Do::Send(_)));
        assert_eq!(j.on_tick(411, &mut out), Do::Failed(Why::NoAssocAnswer));
    }

    #[test]
    fn refusals_end_the_join_with_the_access_points_status() {
        let mut out = [0u8; 128];
        let (mut j, _) = Join::start(STA, bss(), 0, &mut out);
        assert_eq!(
            j.on_frame(&from_ap(AUTH, &[0, 0, 2, 0, 13, 0]), 1, &mut out),
            Do::Failed(Why::AuthRefused(13))
        );
        let (mut j, _) = Join::start(STA, bss(), 0, &mut out);
        j.on_frame(&from_ap(AUTH, &[0, 0, 2, 0, 0, 0]), 1, &mut out);
        assert_eq!(
            j.on_frame(&from_ap(ASSOC_RESPONSE, &[1, 0, 17, 0, 0, 0]), 2, &mut out),
            Do::Failed(Why::AssocRefused(17))
        );
        // nothing in common: the association isn't even asked
        let g = Bss { rates: 0, ..bss() };
        let (mut j, _) = Join::start(STA, g, 0, &mut out);
        assert_eq!(
            j.on_frame(&from_ap(AUTH, &[0, 0, 2, 0, 0, 0]), 1, &mut out),
            Do::Failed(Why::NoRate)
        );
        // another network's frames are ignored
        let mut other = from_ap(AUTH, &[0, 0, 2, 0, 0, 0]);
        other[10] ^= 1;
        let (mut j, _) = Join::start(STA, bss(), 0, &mut out);
        assert_eq!(j.on_frame(&other, 1, &mut out), Do::Wait);
    }

    #[test]
    fn a_network_this_station_cant_secure_is_never_asked() {
        for protection in [
            frame::Protection::Wep,
            frame::Protection::Wpa,
            frame::Protection::Rsn,
        ] {
            let mut out = [0u8; 128];
            let (j, d) = Join::start(
                STA,
                Bss {
                    protection,
                    ..bss()
                },
                0,
                &mut out,
            );
            assert_eq!(d, Do::Failed(Why::Unsupported));
            assert_eq!(j.state(), State::Failed(Why::Unsupported));
        }
        let mut out = [0u8; 128];
        let wpa2 = Bss {
            protection: frame::Protection::Rsn,
            psk_ccmp: true,
            ..bss()
        };
        assert!(matches!(Join::start(STA, wpa2, 0, &mut out).1, Do::Send(_)));
    }
}
