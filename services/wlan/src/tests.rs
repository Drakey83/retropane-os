//! The handshake against an access point built from the same standard
//! (its primitives each checked against the IEEE's and the RFCs' vectors
//! in rp-crypto): the whole exchange, then every way a frame can be wrong.

use super::*;
use rp_crypto::aes::Aes128;

const AA: [u8; 6] = [0x02, 0, 0, 0, 0, 1];
const SPA: [u8; 6] = [0x02, 0, 0, 0, 0, 2];
/// An RSN element: CCMP group and pairwise, PSK.
const RSN: [u8; 22] = [
    0x30, 20, 1, 0, 0x00, 0x0F, 0xAC, 4, 1, 0, 0x00, 0x0F, 0xAC, 4, 1, 0, 0x00, 0x0F, 0xAC, 2, 0, 0,
];
const GTK: [u8; 16] = [0x77; 16];

/// RFC 3394 wrap (the access point's side, for the test).
fn wrap(kek: &[u8; 16], plain: &[u8]) -> Vec<u8> {
    let aes = Aes128::new(kek);
    let n = plain.len() / 8;
    let mut a = [0xA6u8; 8];
    let mut r = plain.to_vec();
    for j in 0..6 {
        for i in 1..=n {
            let mut b = [0u8; 16];
            b[..8].copy_from_slice(&a);
            b[8..].copy_from_slice(&r[8 * (i - 1)..8 * i]);
            aes.encrypt(&mut b);
            let t = ((n * j) + i) as u64;
            a.copy_from_slice(&b[..8]);
            for (x, y) in a.iter_mut().zip(t.to_be_bytes()) {
                *x ^= y;
            }
            r[8 * (i - 1)..8 * i].copy_from_slice(&b[8..]);
        }
    }
    let mut out = a.to_vec();
    out.extend_from_slice(&r);
    out
}

struct Ap {
    pmk: [u8; 32],
    anonce: [u8; 32],
    ptk: [u8; 48],
}

impl Ap {
    fn frame(&self, info: u16, replay: u64, nonce: [u8; 32], data: &[u8], mic: bool) -> Vec<u8> {
        let mut f = vec![0u8; HEAD + FIXED + data.len()];
        f[0] = 2;
        f[1] = 3;
        f[2..4].copy_from_slice(&((FIXED + data.len()) as u16).to_be_bytes());
        f[at::DESC] = RSN_DESC;
        f[at::INFO..at::INFO + 2].copy_from_slice(&info.to_be_bytes());
        f[at::KEY_LEN..at::KEY_LEN + 2].copy_from_slice(&16u16.to_be_bytes());
        f[at::REPLAY..at::REPLAY + 8].copy_from_slice(&replay.to_be_bytes());
        f[at::NONCE..at::NONCE + 32].copy_from_slice(&nonce);
        f[at::DATA_LEN..at::DATA_LEN + 2].copy_from_slice(&(data.len() as u16).to_be_bytes());
        f[at::DATA..].copy_from_slice(data);
        if mic {
            let kck: [u8; 16] = self.ptk[..16].try_into().unwrap();
            let m = wpa::mic(&kck, &f);
            f[at::MIC..at::MIC + 16].copy_from_slice(&m);
        }
        f
    }

    fn message1(&self, replay: u64) -> Vec<u8> {
        self.frame(
            info::VERSION2 | info::PAIRWISE | info::ACK,
            replay,
            self.anonce,
            &[],
            false,
        )
    }

    fn message3(&self, replay: u64, rsn: &[u8]) -> Vec<u8> {
        let mut kd = rsn.to_vec();
        kd.extend_from_slice(&[0xDD, 22, 0x00, 0x0F, 0xAC, 0x01, 1, 0]);
        kd.extend_from_slice(&GTK);
        kd.push(0xDD);
        while !kd.len().is_multiple_of(8) {
            kd.push(0);
        }
        let kek: [u8; 16] = self.ptk[16..32].try_into().unwrap();
        let wrapped = wrap(&kek, &kd);
        self.frame(
            info::VERSION2
                | info::PAIRWISE
                | info::INSTALL
                | info::ACK
                | info::MIC
                | info::SECURE
                | info::ENCRYPTED,
            replay,
            self.anonce,
            &wrapped,
            true,
        )
    }

    /// The station's answer checked as the access point checks it.
    fn check(&self, f: &[u8]) -> bool {
        let kck: [u8; 16] = self.ptk[..16].try_into().unwrap();
        mic_ok(crate::Akm::Psk, &kck, f)
    }
}

fn pair() -> (Ap, Handshake<'static>) {
    let pmk = wpa::psk(b"correct horse battery", b"HomeNet").unwrap();
    let anonce = [0x11; 32];
    let snonce = [0x22; 32];
    let ap = Ap {
        pmk,
        anonce,
        ptk: wpa::ptk(&pmk, &AA, &SPA, &anonce, &snonce),
    };
    let hs = Handshake::new(pmk, AA, SPA, snonce, &RSN, &RSN);
    (ap, hs)
}

#[test]
fn a_whole_handshake_gives_the_keys_once() {
    let (ap, mut hs) = pair();
    let mut out = [0u8; 256];
    let n = hs.message1(&ap.message1(1), &mut out).expect("message 2");
    let m2 = &out[..n];
    assert!(ap.check(m2), "the access point accepts message 2's MIC");
    assert_eq!(&m2[at::NONCE..at::NONCE + 32], &[0x22; 32]);
    assert_eq!(&m2[at::DATA..], &RSN);
    let (n, keys) = hs
        .message3(&ap.message3(2, &RSN), &mut out)
        .expect("message 4");
    assert!(ap.check(&out[..n]));
    let keys = keys.expect("keys the first time");
    assert_eq!(keys.tk, ap.ptk[32..48]);
    assert_eq!((keys.gtk, keys.gtk_id), (GTK, 1));
    assert!(hs.done());
    // A retransmitted message 3 (a newer counter): answered, no keys
    // (KRACK's reinstall has no path).
    let (_, again) = hs.message3(&ap.message3(3, &RSN), &mut out).unwrap();
    assert_eq!(again, None);
    let _ = ap.pmk;
}

#[test]
fn every_wrong_frame_is_dropped_and_answered_with_nothing() {
    let (ap, mut hs) = pair();
    let mut out = [0u8; 256];
    // Message 3 before message 1.
    assert_eq!(
        hs.message3(&ap.message3(2, &RSN), &mut out).err(),
        Some(Drop::Unexpected)
    );
    // Short, wrong type, lengths that disagree.
    let m1 = ap.message1(5);
    assert_eq!(
        hs.message1(&m1[..50], &mut out).err(),
        Some(Drop::Malformed)
    );
    let mut bad = m1.clone();
    bad[1] = 0;
    assert_eq!(hs.message1(&bad, &mut out).err(), Some(Drop::Malformed));
    let mut bad = m1.clone();
    bad[3] ^= 1;
    assert_eq!(hs.message1(&bad, &mut out).err(), Some(Drop::Malformed));
    hs.message1(&m1, &mut out).unwrap();
    // A message 1 that didn't rise.
    assert_eq!(hs.message1(&m1, &mut out).err(), Some(Drop::Replayed));
    // Message 3 with a flipped bit: the MIC catches it.
    let mut m3 = ap.message3(6, &RSN);
    m3[at::DATA + 3] ^= 1;
    assert_eq!(hs.message3(&m3, &mut out).err(), Some(Drop::BadMic));
    // An older counter.
    assert_eq!(
        hs.message3(&ap.message3(4, &RSN), &mut out).err(),
        Some(Drop::Replayed)
    );
    // A downgraded RSN element (TKIP pairwise), properly signed.
    let mut weak = RSN;
    weak[13] = 2;
    assert_eq!(
        hs.message3(&ap.message3(7, &weak), &mut out).err(),
        Some(Drop::RsnMismatch)
    );
    // Another network's key: the MIC fails.
    let other = Ap {
        pmk: [9; 32],
        anonce: ap.anonce,
        ptk: wpa::ptk(&[9; 32], &AA, &SPA, &ap.anonce, &[0x22; 32]),
    };
    assert_eq!(
        hs.message3(&other.message3(8, &RSN), &mut out).err(),
        Some(Drop::BadMic)
    );
    assert!(!hs.done());
    // And the right one still works after all of that.
    let (_, keys) = hs.message3(&ap.message3(9, &RSN), &mut out).unwrap();
    assert!(keys.is_some());
}

#[test]
fn an_answer_that_doesnt_fit_is_refused() {
    let (ap, mut hs) = pair();
    let mut small = [0u8; 50];
    assert_eq!(
        hs.message1(&ap.message1(1), &mut small).err(),
        Some(Drop::NoRoom)
    );
}

mod rate_control {
    use crate::rate::{Control, RATES, Rate, airtime_us};

    /// Windows Mobile's algorithm as `tiacxwln.dll` runs it (acx100.md
    /// "Rate control"): its defaults, one step at a time.
    struct Wm {
        rates: [Rate; 5],
        cur: usize,
        count: u32,
        bad: u32,
        probing: bool,
        next: u64,
    }

    impl Wm {
        fn new() -> Self {
            // It starts at the table's top below PBCC (11 Mbit/s).
            Self {
                rates: RATES,
                cur: 3,
                count: 0,
                bad: 0,
                probing: false,
                next: 1000,
            }
        }
        fn pick(&self) -> Rate {
            self.rates[self.cur]
        }
        fn report(&mut self, ok: bool, now: u64) {
            self.count += 1;
            self.bad += u32::from(!ok);
            if now <= self.next {
                return;
            }
            let loss = self.bad * 100 / self.count;
            if self.probing && self.count > 10 {
                self.probing = false;
                if loss > 50 && self.cur > 0 {
                    self.cur -= 1;
                }
            } else {
                if self.count <= 30 {
                    return;
                }
                if loss > 50 && self.cur > 0 {
                    self.cur -= 1;
                } else if loss < 42 && self.cur + 1 < self.rates.len() {
                    self.cur += 1;
                    self.probing = true;
                }
            }
            self.count = 0;
            self.bad = 0;
            self.next = now + if self.probing { 50 } else { 1000 };
        }
    }

    struct Rng(u32);
    impl Rng {
        fn next(&mut self) -> u32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 17;
            self.0 ^= self.0 << 5;
            self.0
        }
    }

    /// Success out of 1000 at each of `RATES` for time `t` ms.
    type Channel = fn(u64) -> [u32; 5];

    /// Sends back to back for `ms`, each frame taking its airtime; the
    /// frames delivered in `[from, to)` ms. `ours` picks the algorithm.
    fn run(ch: Channel, ms: u64, ours: bool, (from, to): (u64, u64), seed: u32) -> u32 {
        let mut c = Control::new(&RATES, 0);
        let mut w = Wm::new();
        let mut rng = Rng(seed);
        let (mut us, mut got) = (0u64, 0u32);
        while us < ms * 1000 {
            let now = us / 1000;
            let rate = if ours { c.pick() } else { w.pick() };
            let i = RATES.iter().position(|&r| r == rate).unwrap();
            let ok = rng.next() % 1000 < ch(now)[i];
            us += u64::from(airtime_us(rate));
            let now = us / 1000;
            if ok && (from..to).contains(&now) {
                got += 1;
            }
            if ours {
                c.report(rate, ok, now);
            } else {
                w.report(ok, now);
            }
        }
        got
    }

    fn steady(_: u64) -> [u32; 5] {
        [1000, 990, 950, 800, 100]
    }

    /// The link worsens at 2 s (walking away: 11 Mbit/s mostly lost).
    fn worsens(t: u64) -> [u32; 5] {
        if t < 2000 {
            [1000, 990, 950, 900, 150]
        } else {
            [990, 950, 550, 120, 0]
        }
    }

    /// The link improves at 2 s (walking back).
    fn improves(t: u64) -> [u32; 5] {
        if t < 2000 {
            [990, 950, 550, 120, 0]
        } else {
            [1000, 990, 950, 900, 150]
        }
    }

    /// A clean room where the access point speaks PBCC.
    fn pbcc(_: u64) -> [u32; 5] {
        [1000, 1000, 990, 980, 900]
    }

    #[test]
    fn airtimes_are_worked_out_for_a_full_frame() {
        assert_eq!(airtime_us(110), 192 + 1090 + 10 + 304 + 50 + 310);
        assert!(
            RATES
                .windows(2)
                .all(|w| airtime_us(w[0]) > airtime_us(w[1]))
        );
    }

    /// Frames delivered over eight seeds: (ours, Windows Mobile's).
    fn both(ch: Channel, ms: u64, window: (u64, u64)) -> (u32, u32) {
        let (mut o, mut w) = (0, 0);
        for seed in 1..=8 {
            o += run(ch, ms, true, window, seed);
            w += run(ch, ms, false, window, seed);
        }
        eprintln!("{window:?}: ours {o}, Windows Mobile's {w}");
        (o, w)
    }

    #[test]
    fn ours_delivers_more_on_a_steady_link() {
        let (o, w) = both(steady, 6000, (1000, 6000));
        assert!(o * 100 >= w * 102, "ours {o}, Windows Mobile's {w}");
    }

    #[test]
    fn ours_follows_a_worsening_link_sooner_and_delivers_more() {
        // The second after the change: ours has moved, Windows Mobile's
        // is still sending most frames into the loss.
        let (o, w) = both(worsens, 5000, (2000, 3000));
        assert!(o * 10 >= w * 15, "ours {o}, Windows Mobile's {w}");
    }

    #[test]
    fn ours_climbs_back_sooner_when_the_link_improves() {
        let (o, w) = both(improves, 6000, (2000, 3000));
        assert!(o * 10 >= w * 12, "ours {o}, Windows Mobile's {w}");
    }

    #[test]
    fn pbcc_is_used_where_offered_and_never_where_not() {
        let o = run(pbcc, 4000, true, (1000, 4000), 5);
        let w = run(pbcc, 4000, false, (1000, 4000), 5);
        eprintln!("pbcc: ours {o}, Windows Mobile's {w}");
        // Both reach 22 Mbit/s: a tie, within ours's sampling.
        assert!(o * 100 >= w * 99, "ours {o}, Windows Mobile's {w}");
        let mut c = Control::new(&[10, 20, 55, 110], 0);
        for t in 0..10_000 {
            let r = c.pick();
            assert_ne!(r, 220);
            c.report(r, true, t);
        }
        assert_eq!(c.best(), 110);
    }

    #[test]
    fn a_network_offering_nothing_known_still_sends_at_one_megabit() {
        let mut c = Control::new(&[60, 120], 0);
        assert_eq!(c.rates(), [10]);
        assert_eq!(c.pick(), 10);
    }

    #[test]
    #[ignore = "a trace for tuning"]
    fn trace() {
        let which = std::env::var("RP_CH").unwrap_or_default();
        let seed: u32 = std::env::var("RP_SEED")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(1);
        let ch: Channel = match which.as_str() {
            "improves" => improves,
            "worsens" => worsens,
            "pbcc" => pbcc,
            _ => steady,
        };
        let mut c = Control::new(&RATES, 0);
        let mut rng = Rng(seed);
        let (mut us, mut last) = (0u64, 0u64);
        let mut picks = [0u32; 5];
        while us < 4_000_000 {
            let now = us / 1000;
            let rate = c.pick();
            let i = RATES.iter().position(|&r| r == rate).unwrap();
            picks[i] += 1;
            let ok = rng.next() % 1000 < ch(now)[i];
            us += u64::from(airtime_us(rate));
            c.report(rate, ok, us / 1000);
            if us / 1000 >= last + 100 {
                last = us / 1000;
                eprintln!("{last} best {} picks {picks:?} {c:?}", c.best());
                picks = [0; 5];
            }
        }
    }
}
