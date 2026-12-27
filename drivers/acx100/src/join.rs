//! Joining a network: the chip's JOIN, then open-system authentication
//! (or WPA3's SAE) and association, as a machine with no I/O of its own
//! (the caller sends what it says and hands it what arrives), so every
//! path is host-tested.
//!
//! SAE (WPA3-Personal): Linux hands SAE's frames up to wpa_supplicant, a
//! separate process with its own timers. Here the machine holds the
//! commit and the confirms the caller made (`rp_wlan::sae`; the driver
//! has no cryptography) and runs their tries itself: a commit sent again
//! unchanged, each confirm's try with the next counter (made ahead, so a
//! try is never waited on), an anti-clogging token answered at once. It
//! stops only when the access point's commit or confirm needs checking.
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
/// An SAE commit's body on group 19: the group, the scalar, the element.
pub const SAE_COMMIT: usize = 2 + 32 + 64;
/// An SAE confirm's body: the send-confirm counter and the confirm.
pub const SAE_CONFIRM: usize = 2 + 32;
/// The longest anti-clogging token kept (hostapd's are 32 bytes plus a
/// prefix; a longer one fails the join rather than being cut).
pub const TOKEN_MAX: usize = 64;

/// SAE's part of a join: what the caller made, kept for the tries.
#[derive(Clone, Copy, Debug)]
struct Sae {
    commit: [u8; SAE_COMMIT],
    token: [u8; TOKEN_MAX],
    token_len: u8,
    /// The confirms for counters 1 to [`TRIES`], one per try.
    confirms: [[u8; SAE_CONFIRM]; TRIES as usize],
    /// The commit's status: [`frame::STATUS_H2E`] or 0.
    status: u16,
}

/// Where a join stands.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    /// SAE: our commit sent; waiting for the access point's.
    SaeCommit {
        /// The try (1 to [`TRIES`]).
        n: u8,
        /// When it was sent, in ms.
        at: u32,
    },
    /// SAE: our confirm sent; waiting for the access point's.
    SaeConfirm {
        /// The try (1 to [`TRIES`]).
        n: u8,
        /// When it was sent, in ms.
        at: u32,
    },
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
    /// Refused for now: the access point still holds this station's last
    /// association (protected management frames); ask again in this many
    /// ms ([`frame::later_ms`]).
    Later(u16),
    /// No 802.11b rate in common.
    NoRate,
    /// Protected in a way this station can't join (WEP, WPA, or an RSN
    /// network offering neither WPA2-Personal nor WPA3-Personal as this
    /// station speaks them).
    Unsupported,
    /// SAE's check failed: the access point's commit or confirm didn't
    /// verify (most often the wrong password), or its commit used another
    /// derivation than ours.
    SaeFailed,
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
    /// SAE: the access point's commit arrived (its body from
    /// [`frame::AUTH_BODY`] of the frame just given): check it, then
    /// [`Join::confirm`] or [`Join::sae_failed`].
    SaeCommit,
    /// SAE: the access point's confirm arrived (the same): check it, then
    /// [`Join::accepted`] or [`Join::sae_failed`].
    SaeConfirm,
}

/// A join in progress with one network.
#[derive(Clone, Copy, Debug)]
pub struct Join {
    sta: [u8; 6],
    bss: Bss,
    seq: u16,
    state: State,
    sae: Option<Sae>,
    /// A kept SAE key's PMKID: the rejoin skips SAE ([`Self::start_cached`]).
    pmkid: Option<[u8; 16]>,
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
            sae: None,
            pmkid: None,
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

    /// Starts joining a WPA3-Personal network ([`Bss::sae_ccmp`]) as
    /// `sta` at `now` ms with SAE: `commit` is ours, made for this
    /// network's derivation (hash-to-element when [`Bss::h2e`]); the
    /// commit frame into `out`.
    pub fn start_sae(
        sta: [u8; 6],
        bss: Bss,
        now: u32,
        commit: &[u8; SAE_COMMIT],
        out: &mut [u8],
    ) -> (Self, Do) {
        let mut j = Self {
            sta,
            bss,
            seq: 0,
            state: State::SaeCommit { n: 1, at: now },
            sae: Some(Sae {
                commit: *commit,
                token: [0; TOKEN_MAX],
                token_len: 0,
                confirms: [[0; SAE_CONFIRM]; TRIES as usize],
                status: if bss.h2e { frame::STATUS_H2E } else { 0 },
            }),
            pmkid: None,
        };
        if bss.protection != frame::Protection::Rsn || !bss.sae_ccmp {
            let d = j.fail(Why::Unsupported);
            return (j, d);
        }
        let d = j.send_commit(out);
        (j, d)
    }

    /// Rejoins a WPA3-Personal network from a kept SAE key (PMKSA
    /// caching): an open authentication, then an association whose RSN
    /// element names `pmkid`; the 4-way handshake follows on the kept PMK.
    /// No SAE: the two elliptic-curve exchanges (about 70 ms of the X51v's
    /// CPU and two round trips) are skipped. Windows Mobile 5 has no WPA3;
    /// Linux does this through wpa_supplicant's PMKSA cache. An access
    /// point that no longer holds the PMKID answers status 53
    /// ([`frame::STATUS_INVALID_PMKID`]): the join fails and the caller
    /// runs SAE.
    pub fn start_cached(
        sta: [u8; 6],
        bss: Bss,
        now: u32,
        pmkid: [u8; 16],
        out: &mut [u8],
    ) -> (Self, Do) {
        let mut j = Self {
            sta,
            bss,
            seq: 0,
            state: State::Auth { n: 1, at: now },
            sae: None,
            pmkid: Some(pmkid),
        };
        if bss.protection != frame::Protection::Rsn || !bss.sae_ccmp {
            let d = j.fail(Why::Unsupported);
            return (j, d);
        }
        let d = j.send_auth(out);
        (j, d)
    }

    /// SAE: the access point's commit checked; our confirms for counters
    /// 1 to [`TRIES`] (one per try) given, the first sent into `out`.
    pub fn confirm(
        &mut self,
        confirms: &[[u8; SAE_CONFIRM]; TRIES as usize],
        now: u32,
        out: &mut [u8],
    ) -> Do {
        let (State::SaeCommit { .. }, Some(sae)) = (self.state, self.sae.as_mut()) else {
            return Do::Wait;
        };
        sae.confirms = *confirms;
        self.state = State::SaeConfirm { n: 1, at: now };
        self.send_confirm(1, out)
    }

    /// SAE: the access point's confirm checked: the association request
    /// into `out`.
    pub fn accepted(&mut self, now: u32, out: &mut [u8]) -> Do {
        if !matches!(self.state, State::SaeConfirm { .. }) {
            return Do::Wait;
        }
        self.state = State::Assoc { n: 1, at: now };
        self.send_assoc(out)
    }

    /// SAE: the access point's commit or confirm didn't check.
    pub fn sae_failed(&mut self) -> Do {
        self.fail(Why::SaeFailed)
    }

    /// Where it stands.
    #[must_use]
    pub fn state(&self) -> State {
        self.state
    }

    fn send_commit(&mut self, out: &mut [u8]) -> Do {
        let seq = self.next_seq();
        let Some(sae) = self.sae else {
            return Do::Wait;
        };
        let token = &sae.token[..usize::from(sae.token_len)];
        match frame::sae_auth(
            &self.sta,
            &self.bss.bssid,
            seq,
            1,
            sae.status,
            &[&sae.commit[..2], token, &sae.commit[2..]],
            out,
        ) {
            Some(n) => Do::Send(n),
            None => self.fail(Why::NoAuthAnswer),
        }
    }

    fn send_confirm(&mut self, n: u8, out: &mut [u8]) -> Do {
        let seq = self.next_seq();
        let Some(sae) = self.sae else {
            return Do::Wait;
        };
        let body = sae.confirms[usize::from(n.clamp(1, TRIES) - 1)];
        match frame::sae_auth(&self.sta, &self.bss.bssid, seq, 2, 0, &[&body], out) {
            Some(n) => Do::Send(n),
            None => self.fail(Why::NoAuthAnswer),
        }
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
        let wpa3 = self.sae.is_some();
        let built = match &self.pmkid {
            Some(id) => frame::assoc_request_cached(&self.sta, &self.bss, id, LISTEN, seq, out),
            None => frame::assoc_request(&self.sta, &self.bss, wpa3, LISTEN, seq, out),
        };
        match built {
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
            // the access point wants its token back first: kept, and the
            // commit sent again with it (once: a second ask is refused)
            (State::SaeCommit { n, .. }, Answer::Sae(1, frame::STATUS_TOKEN)) => {
                let body = f.get(frame::AUTH_BODY..).unwrap_or(&[]);
                let Some(sae) = self.sae.as_mut() else {
                    return Do::Wait;
                };
                let token = body.get(2..).unwrap_or(&[]);
                if sae.token_len != 0
                    || body.get(..2) != Some(&sae.commit[..2])
                    || token.is_empty()
                    || token.len() > TOKEN_MAX
                {
                    return self.fail(Why::AuthRefused(frame::STATUS_TOKEN));
                }
                sae.token[..token.len()].copy_from_slice(token);
                sae.token_len = token.len() as u8;
                self.state = State::SaeCommit { n, at: now };
                self.send_commit(out)
            }
            (State::SaeCommit { .. }, Answer::Sae(1, s)) => match self.sae {
                // the same derivation as ours, or no join: an access point
                // answering hash-to-element with the older one (or the
                // reverse) is refused, never followed
                Some(sae) if s == sae.status => Do::SaeCommit,
                _ if s == 0 || s == frame::STATUS_H2E => self.fail(Why::SaeFailed),
                _ => self.fail(Why::AuthRefused(s)),
            },
            (State::SaeConfirm { .. }, Answer::Sae(2, 0)) => Do::SaeConfirm,
            (State::SaeConfirm { .. }, Answer::Sae(2, s)) => self.fail(Why::AuthRefused(s)),
            (State::Auth { .. }, Answer::Auth(0)) => {
                self.state = State::Assoc { n: 1, at: now };
                self.send_assoc(out)
            }
            (State::Auth { .. }, Answer::Auth(s)) => self.fail(Why::AuthRefused(s)),
            (State::Assoc { .. }, Answer::Assoc(0, aid)) => {
                self.state = State::Joined { aid };
                Do::Joined(aid)
            }
            (State::Assoc { .. }, Answer::Assoc(frame::STATUS_LATER, _)) => {
                self.fail(Why::Later(frame::later_ms(f)))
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
            State::Auth { at, .. }
            | State::Assoc { at, .. }
            | State::SaeCommit { at, .. }
            | State::SaeConfirm { at, .. }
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
            State::SaeCommit { n, .. } | State::SaeConfirm { n, .. } if n >= TRIES => {
                self.fail(Why::NoAuthAnswer)
            }
            State::SaeCommit { n, .. } => {
                self.state = State::SaeCommit { n: n + 1, at: now };
                self.send_commit(out)
            }
            State::SaeConfirm { n, .. } => {
                self.state = State::SaeConfirm { n: n + 1, at: now };
                self.send_confirm(n + 1, out)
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
            sae_ccmp: false,
            h2e: false,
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
    fn a_cached_rejoin_authenticates_open_and_names_its_pmkid() {
        let mut out = [0u8; 160];
        let id = [0x5Au8; 16];
        let (mut j, d) = Join::start_cached(STA, wpa3(false), 1000, id, &mut out);
        assert_eq!(d, Do::Send(30), "open authentication, not SAE's commit");
        assert_eq!(out[0], AUTH);
        assert_eq!(&out[24..26], &[0, 0], "algorithm 0, open");
        assert_eq!(j.on_sent(true, 1002, &mut out), Do::Wait);
        let d = j.on_frame(&from_ap(AUTH, &[0, 0, 2, 0, 0, 0]), 1010, &mut out);
        let Do::Send(n) = d else { panic!("{d:?}") };
        assert_eq!(out[0], ASSOC_REQUEST);
        assert_eq!(&out[n - 16..n], &id, "the PMKID last in the RSN element");
        // not for a network without SAE
        let (_, d) = Join::start_cached(STA, bss(), 0, id, &mut out);
        assert!(matches!(d, Do::Failed(Why::Unsupported)), "{d:?}");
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
        // refused for now: when to ask again, as the access point says
        let (mut j, _) = Join::start(STA, bss(), 0, &mut out);
        j.on_frame(&from_ap(AUTH, &[0, 0, 2, 0, 0, 0]), 1, &mut out);
        let later = [1, 0, 30, 0, 0, 0, 56, 5, 3, 0xC8, 0, 0, 0];
        assert_eq!(
            j.on_frame(&from_ap(ASSOC_RESPONSE, &later), 2, &mut out),
            Do::Failed(Why::Later(204))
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

    fn wpa3(h2e: bool) -> Bss {
        let mut rsn = [0u8; frame::RSN_MAX];
        rsn[..22].copy_from_slice(&frame::STA_RSN_SAE);
        Bss {
            protection: frame::Protection::Rsn,
            rsn,
            rsn_len: 22,
            sae_ccmp: true,
            h2e,
            ..bss()
        }
    }

    /// An SAE authentication frame from the access point.
    fn sae_from_ap(transaction: u16, status: u16, body: &[u8]) -> Vec<u8> {
        let mut b = std::vec![3, 0];
        b.extend_from_slice(&transaction.to_le_bytes());
        b.extend_from_slice(&status.to_le_bytes());
        b.extend_from_slice(body);
        from_ap(AUTH, &b)
    }

    const COMMIT: [u8; SAE_COMMIT] = {
        let mut c = [0x11u8; SAE_COMMIT];
        c[0] = 19;
        c[1] = 0;
        c
    };

    fn confirms() -> [[u8; SAE_CONFIRM]; TRIES as usize] {
        let mut c = [[0u8; SAE_CONFIRM]; TRIES as usize];
        for (k, b) in c.iter_mut().enumerate() {
            b[0] = k as u8 + 1;
            b[2..].fill(0x40 + k as u8);
        }
        c
    }

    #[test]
    fn wpa3_commits_confirms_then_associates_with_saes_rsn_element() {
        let mut out = [0u8; 256];
        let (mut j, d) = Join::start_sae(STA, wpa3(true), 0, &COMMIT, &mut out);
        assert_eq!(d, Do::Send(frame::AUTH_BODY + SAE_COMMIT));
        // algorithm 3, transaction 1, status 126 (hash-to-element), the commit
        assert_eq!(&out[HEADER..frame::AUTH_BODY], &[3, 0, 1, 0, 126, 0]);
        assert_eq!(
            &out[frame::AUTH_BODY..frame::AUTH_BODY + SAE_COMMIT],
            &COMMIT[..]
        );
        let peer = [0x22u8; SAE_COMMIT];
        assert_eq!(
            j.on_frame(&sae_from_ap(1, 126, &peer), 10, &mut out),
            Do::SaeCommit
        );
        let d = j.confirm(&confirms(), 11, &mut out);
        assert_eq!(d, Do::Send(frame::AUTH_BODY + SAE_CONFIRM));
        assert_eq!(&out[HEADER..frame::AUTH_BODY], &[3, 0, 2, 0, 0, 0]);
        assert_eq!(out[frame::AUTH_BODY], 1, "counter 1 first");
        assert_eq!(
            j.on_frame(&sae_from_ap(2, 0, &[0; 34]), 20, &mut out),
            Do::SaeConfirm
        );
        let Do::Send(n) = j.accepted(21, &mut out) else {
            panic!()
        };
        assert_eq!(out[0], ASSOC_REQUEST);
        // SAE's RSN element, then the RSNXE for hash-to-element
        let tail = &out[n - 25..n];
        assert_eq!(&tail[..22], &frame::STA_RSN_SAE[..]);
        assert_eq!(&tail[22..], &frame::STA_RSNXE[..]);
        let d = j.on_frame(
            &from_ap(ASSOC_RESPONSE, &[0x21, 0, 0, 0, 5, 0xC0]),
            30,
            &mut out,
        );
        assert_eq!(d, Do::Joined(5));
    }

    #[test]
    fn wpa3s_tries_resend_the_commit_and_step_the_confirms_counter() {
        let mut out = [0u8; 256];
        let (mut j, _) = Join::start_sae(STA, wpa3(false), 0, &COMMIT, &mut out);
        assert_eq!(
            &out[HEADER..frame::AUTH_BODY],
            &[3, 0, 1, 0, 0, 0],
            "hunting and pecking: status 0"
        );
        // an unacknowledged commit goes again at once, the same
        assert_eq!(
            j.on_sent(false, 2, &mut out),
            Do::Send(frame::AUTH_BODY + SAE_COMMIT)
        );
        assert_eq!(
            &out[frame::AUTH_BODY..frame::AUTH_BODY + SAE_COMMIT],
            &COMMIT[..]
        );
        assert_eq!(
            j.on_frame(&sae_from_ap(1, 0, &[0x22; SAE_COMMIT]), 10, &mut out),
            Do::SaeCommit
        );
        let _ = j.confirm(&confirms(), 11, &mut out);
        // unanswered: the next try carries counter 2 and its own confirm
        assert_eq!(
            j.on_tick(211, &mut out),
            Do::Send(frame::AUTH_BODY + SAE_CONFIRM)
        );
        assert_eq!(out[frame::AUTH_BODY], 2);
        assert_eq!(out[frame::AUTH_BODY + 2], 0x41);
        assert_eq!(
            j.on_sent(false, 212, &mut out),
            Do::Send(frame::AUTH_BODY + SAE_CONFIRM)
        );
        assert_eq!(out[frame::AUTH_BODY], 3);
        assert_eq!(j.on_tick(412, &mut out), Do::Failed(Why::NoAuthAnswer));
    }

    #[test]
    fn wpa3_answers_the_token_once_and_refuses_a_changed_derivation() {
        let mut out = [0u8; 256];
        let (mut j, _) = Join::start_sae(STA, wpa3(true), 0, &COMMIT, &mut out);
        let mut ask = std::vec![19, 0];
        ask.extend_from_slice(&[0xAB; 32]);
        let Do::Send(n) = j.on_frame(&sae_from_ap(1, 76, &ask), 5, &mut out) else {
            panic!()
        };
        // the group, the token, then the scalar and element
        assert_eq!(n, frame::AUTH_BODY + SAE_COMMIT + 32);
        let b = &out[frame::AUTH_BODY..n];
        assert_eq!(
            (&b[..2], &b[2..34], &b[34..]),
            (&COMMIT[..2], &[0xAB; 32][..], &COMMIT[2..])
        );
        // asked again: refused (no token loop)
        assert_eq!(
            j.on_frame(&sae_from_ap(1, 76, &ask), 6, &mut out),
            Do::Failed(Why::AuthRefused(76))
        );
        // a token for another group, or too long: refused
        for bad in [[20u8, 0].as_slice(), &[19, 0][..]] {
            let (mut j, _) = Join::start_sae(STA, wpa3(true), 0, &COMMIT, &mut out);
            let mut a = bad.to_vec();
            a.resize(2 + TOKEN_MAX + usize::from(bad[0] == 19), 0);
            assert!(matches!(
                j.on_frame(&sae_from_ap(1, 76, &a), 1, &mut out),
                Do::Failed(_)
            ));
        }
        // we sent hash-to-element; an answer by the older derivation is refused
        let (mut j, _) = Join::start_sae(STA, wpa3(true), 0, &COMMIT, &mut out);
        assert_eq!(
            j.on_frame(&sae_from_ap(1, 0, &[0x22; SAE_COMMIT]), 1, &mut out),
            Do::Failed(Why::SaeFailed)
        );
        // the group refused (77), and a failed check by the caller
        let (mut j, _) = Join::start_sae(STA, wpa3(true), 0, &COMMIT, &mut out);
        assert_eq!(
            j.on_frame(&sae_from_ap(1, 77, &[19, 0]), 1, &mut out),
            Do::Failed(Why::AuthRefused(77))
        );
        let (mut j, _) = Join::start_sae(STA, wpa3(true), 0, &COMMIT, &mut out);
        let _ = j.on_frame(&sae_from_ap(1, 126, &[0x22; SAE_COMMIT]), 1, &mut out);
        assert_eq!(j.sae_failed(), Do::Failed(Why::SaeFailed));
        // a confirm or acceptance out of turn moves nothing
        let (mut j, _) = Join::start_sae(STA, wpa3(true), 0, &COMMIT, &mut out);
        assert_eq!(j.accepted(1, &mut out), Do::Wait);
        assert_eq!(
            j.on_frame(&sae_from_ap(2, 0, &[0; 34]), 1, &mut out),
            Do::Wait
        );
    }

    #[test]
    fn sae_is_never_started_with_a_network_that_doesnt_offer_it() {
        let mut out = [0u8; 256];
        let wpa2 = Bss {
            protection: frame::Protection::Rsn,
            psk_ccmp: true,
            ..bss()
        };
        for b in [bss(), wpa2] {
            assert_eq!(
                Join::start_sae(STA, b, 0, &COMMIT, &mut out).1,
                Do::Failed(Why::Unsupported)
            );
        }
        // and an open-system start never offers SAE's element
        let (mut j, _) = Join::start(STA, wpa2, 0, &mut out);
        let Do::Send(n) = j.on_frame(&from_ap(AUTH, &[0, 0, 2, 0, 0, 0]), 1, &mut out) else {
            panic!()
        };
        assert_eq!(&out[n - 22..n], &frame::STA_RSN[..]);
    }
}
