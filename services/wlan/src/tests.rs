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
        mic_ok(&kck, f)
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
