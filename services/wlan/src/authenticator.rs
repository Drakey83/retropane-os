//! The access point's side of the 4-way handshake (IEEE 802.11-2020
//! §12.7.6), for the emulator's WPA2 access point (`xtask emu-wifistart`)
//! and the tests: never in an OS image (the X51v is only ever a station).
//!
//! It checks the station as a strict access point would: message 2's MIC
//! under the keys its nonce makes, its RSN element byte for byte the one
//! the station associated with, message 4's MIC and replay counter. So the
//! station's code is run against every check a real network makes, not a
//! stub that always agrees.

use rp_crypto::aes;
#[cfg(test)]
use rp_crypto::wpa;

use super::{Drop, FIXED, Frame, HEAD, Igtk, KeyMgmt, RSN_DESC, Wpa2, at, info, mic_ok};

/// Where it stands.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    /// Message 1 to send.
    Start,
    /// Message 1 sent; waiting for message 2.
    Sent1,
    /// Message 3 sent; waiting for message 4.
    Sent3,
    /// Message 4 taken: the station holds the keys.
    Done,
}

/// One station's handshake at the access point, under key management
/// `K`.
pub struct Authenticator<'a, K: KeyMgmt = Wpa2> {
    pmk: [u8; 32],
    aa: [u8; 6],
    spa: [u8; 6],
    anonce: [u8; 32],
    /// The access point's RSN element (as in its beacons).
    ap_rsn: &'a [u8],
    /// The station's, as in its association request.
    sta_rsn: &'a [u8],
    gtk: [u8; 16],
    gtk_id: u8,
    ptk: [u8; 48],
    replay: u64,
    step: Step,
    akm: core::marker::PhantomData<K>,
    igtk: Option<Igtk>,
}

impl<'a> Authenticator<'a> {
    /// A WPA2-Personal handshake ([`Self::with`] for another).
    #[must_use]
    pub fn new(
        pmk: [u8; 32],
        aa: [u8; 6],
        spa: [u8; 6],
        anonce: [u8; 32],
        ap_rsn: &'a [u8],
        sta_rsn: &'a [u8],
        group: (u8, [u8; 16]),
    ) -> Self {
        Self::with(pmk, aa, spa, anonce, ap_rsn, sta_rsn, group)
    }
}

impl<'a, K: KeyMgmt> Authenticator<'a, K> {
    /// A handshake from access point `aa` (RSN element `ap_rsn`) with
    /// station `spa` (its association's RSN element `sta_rsn`), under the
    /// network key `pmk`, handing out the group key `group` (its index, 1
    /// to 3, and the key).
    #[must_use]
    pub fn with(
        pmk: [u8; 32],
        aa: [u8; 6],
        spa: [u8; 6],
        anonce: [u8; 32],
        ap_rsn: &'a [u8],
        sta_rsn: &'a [u8],
        group: (u8, [u8; 16]),
    ) -> Self {
        Self {
            pmk,
            aa,
            spa,
            anonce,
            ap_rsn,
            sta_rsn,
            gtk: group.1,
            gtk_id: group.0 & 3,
            ptk: [0; 48],
            replay: 0,
            step: Step::Start,
            akm: core::marker::PhantomData,
            igtk: None,
        }
    }

    /// Hands out `igtk` for protected management frames (`None`, the
    /// default: none sent, which a WPA3 station refuses; the tests'
    /// downgrade).
    #[must_use]
    pub fn with_igtk(mut self, igtk: Option<Igtk>) -> Self {
        self.igtk = igtk;
        self
    }

    /// Where it stands.
    #[must_use]
    pub fn step(&self) -> Step {
        self.step
    }

    /// The pairwise temporal key, once the handshake is done.
    #[must_use]
    pub fn tk(&self) -> Option<[u8; 16]> {
        (self.step == Step::Done).then(|| self.ptk[32..48].try_into().unwrap_or([0; 16]))
    }

    /// Message 1 (sent again if the station didn't answer) into `out`.
    pub fn message1(&mut self, out: &mut [u8]) -> Result<usize, Drop> {
        if !matches!(self.step, Step::Start | Step::Sent1) {
            return Err(Drop::Unexpected);
        }
        self.replay += 1;
        let n = self.frame(out, K::VERSION | info::PAIRWISE | info::ACK, &[], false)?;
        self.step = Step::Sent1;
        Ok(n)
    }

    /// Message 2 taken: message 3 written into `out`.
    pub fn message2(&mut self, frame: &[u8], out: &mut [u8]) -> Result<usize, Drop> {
        let f = Frame::parse(frame)?;
        if self.step != Step::Sent1 || f.info != K::VERSION | info::PAIRWISE | info::MIC {
            return Err(Drop::Unexpected);
        }
        if f.replay != self.replay {
            return Err(Drop::Replayed);
        }
        let ptk = K::ptk(&self.pmk, &self.aa, &self.spa, &self.anonce, &f.nonce);
        let kck: [u8; 16] = ptk[..16].try_into().unwrap_or([0; 16]);
        if !mic_ok::<K>(&kck, frame) {
            return Err(Drop::BadMic);
        }
        if f.data != self.sta_rsn {
            return Err(Drop::RsnMismatch);
        }
        self.ptk = ptk;
        self.replay += 1;
        self.send3(out)
    }

    /// Message 3 sent again with the next replay counter (the station's
    /// message 4 never came, as a real access point resends it).
    pub fn message3_again(&mut self, out: &mut [u8]) -> Result<usize, Drop> {
        if self.step != Step::Sent3 {
            return Err(Drop::Unexpected);
        }
        self.replay += 1;
        self.send3(out)
    }

    /// Message 3 into `out`.
    fn send3(&mut self, out: &mut [u8]) -> Result<usize, Drop> {
        // the key data: our RSN element, the group key's KDE, padding
        let mut kd = [0u8; 128];
        let r = self.ap_rsn.len();
        if r + 24 + 30 + 8 > kd.len() {
            return Err(Drop::NoRoom);
        }
        kd[..r].copy_from_slice(self.ap_rsn);
        let n = self.group_kdes(&mut kd, r);
        let len = self.wrapped(
            out,
            K::VERSION
                | info::PAIRWISE
                | info::INSTALL
                | info::ACK
                | info::MIC
                | info::SECURE
                | info::ENCRYPTED,
            &mut kd,
            n,
        )?;
        self.step = Step::Sent3;
        Ok(len)
    }

    /// The group keys' KDEs written into `kd` from `r`: where they end.
    fn group_kdes(&self, kd: &mut [u8; 128], r: usize) -> usize {
        kd[r..r + 8].copy_from_slice(&[0xDD, 22, 0x00, 0x0F, 0xAC, 0x01, self.gtk_id, 0]);
        kd[r + 8..r + 24].copy_from_slice(&self.gtk);
        let mut n = r + 24;
        if let Some(i) = self.igtk {
            kd[n..n + 6].copy_from_slice(&[0xDD, 28, 0x00, 0x0F, 0xAC, 0x09]);
            kd[n + 6..n + 8].copy_from_slice(&i.id.to_le_bytes());
            kd[n + 8..n + 14].copy_from_slice(&i.ipn.to_le_bytes()[..6]);
            kd[n + 14..n + 30].copy_from_slice(&i.key);
            n += 30;
        }
        n
    }

    /// Key data `kd[..n]` padded, wrapped and sent as a frame of `info`.
    fn wrapped(
        &self,
        out: &mut [u8],
        info: u16,
        kd: &mut [u8; 128],
        mut n: usize,
    ) -> Result<usize, Drop> {
        if !n.is_multiple_of(8) {
            kd[n] = 0xDD;
            n = n.next_multiple_of(8);
        }
        let mut wrapped = [0u8; 136];
        let kek: [u8; 16] = self.ptk[16..32].try_into().unwrap_or([0; 16]);
        if !aes::wrap(&kek, &kd[..n], &mut wrapped[..n + 8]) {
            return Err(Drop::BadKeyData);
        }
        self.frame(out, info, &wrapped[..n + 8], true)
    }

    /// A new group key for a station already keyed (the group key
    /// handshake's message 1, §12.7.7.2) into `out`; `group` as at
    /// [`Self::with`], `igtk` beside it under WPA3.
    pub fn renew(
        &mut self,
        group: (u8, [u8; 16]),
        igtk: Option<Igtk>,
        out: &mut [u8],
    ) -> Result<usize, Drop> {
        if self.step != Step::Done {
            return Err(Drop::Unexpected);
        }
        (self.gtk_id, self.gtk, self.igtk) = (group.0 & 3, group.1, igtk);
        self.replay += 1;
        let mut kd = [0u8; 128];
        let n = self.group_kdes(&mut kd, 0);
        self.wrapped(
            out,
            K::VERSION | info::ACK | info::MIC | info::SECURE | info::ENCRYPTED,
            &mut kd,
            n,
        )
    }

    /// The station's answer to [`Self::renew`], checked.
    pub fn renewed(&self, frame: &[u8]) -> Result<(), Drop> {
        let f = Frame::parse(frame)?;
        if self.step != Step::Done || f.info != K::VERSION | info::MIC | info::SECURE {
            return Err(Drop::Unexpected);
        }
        if f.replay != self.replay {
            return Err(Drop::Replayed);
        }
        let kck: [u8; 16] = self.ptk[..16].try_into().unwrap_or([0; 16]);
        if !mic_ok::<K>(&kck, frame) {
            return Err(Drop::BadMic);
        }
        Ok(())
    }

    /// Message 4 taken: the handshake is done.
    pub fn message4(&mut self, frame: &[u8]) -> Result<(), Drop> {
        let f = Frame::parse(frame)?;
        if self.step != Step::Sent3
            || f.info != K::VERSION | info::PAIRWISE | info::MIC | info::SECURE
        {
            return Err(Drop::Unexpected);
        }
        if f.replay != self.replay {
            return Err(Drop::Replayed);
        }
        let kck: [u8; 16] = self.ptk[..16].try_into().unwrap_or([0; 16]);
        if !mic_ok::<K>(&kck, frame) {
            return Err(Drop::BadMic);
        }
        self.step = Step::Done;
        Ok(())
    }

    fn frame(&self, out: &mut [u8], info: u16, data: &[u8], mic: bool) -> Result<usize, Drop> {
        let len = HEAD + FIXED + data.len();
        let f = out.get_mut(..len).ok_or(Drop::NoRoom)?;
        f.fill(0);
        f[0] = 2;
        f[1] = 3;
        f[2..4].copy_from_slice(&((FIXED + data.len()) as u16).to_be_bytes());
        f[at::DESC] = RSN_DESC;
        f[at::INFO..at::INFO + 2].copy_from_slice(&info.to_be_bytes());
        f[at::KEY_LEN..at::KEY_LEN + 2].copy_from_slice(&16u16.to_be_bytes());
        f[at::REPLAY..at::REPLAY + 8].copy_from_slice(&self.replay.to_be_bytes());
        f[at::NONCE..at::NONCE + 32].copy_from_slice(&self.anonce);
        f[at::DATA_LEN..at::DATA_LEN + 2].copy_from_slice(&(data.len() as u16).to_be_bytes());
        f[at::DATA..].copy_from_slice(data);
        if mic {
            let kck: [u8; 16] = self.ptk[..16].try_into().unwrap_or([0; 16]);
            let m = K::mic(&kck, f);
            f[at::MIC..at::MIC + 16].copy_from_slice(&m);
        }
        Ok(len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Handshake;

    const AA: [u8; 6] = [0x02, 0x52, 0x50, 0, 0, 2];
    const SPA: [u8; 6] = [0x02, 0, 0, 0, 0, 9];
    const RSN: [u8; 22] = [
        0x30, 20, 1, 0, 0x00, 0x0F, 0xAC, 4, 1, 0, 0x00, 0x0F, 0xAC, 4, 1, 0, 0x00, 0x0F, 0xAC, 2,
        0, 0,
    ];

    fn pair() -> (Authenticator<'static>, Handshake<'static>) {
        let pmk = wpa::psk(b"retropane-test", b"RetroPane-WPA2").unwrap();
        (
            Authenticator::new(pmk, AA, SPA, [0x5A; 32], &RSN, &RSN, (1, [0x77; 16])),
            Handshake::new(pmk, AA, SPA, [0xA5; 32], &RSN, &RSN),
        )
    }

    #[test]
    fn our_station_and_our_access_point_agree_on_the_keys() {
        let (mut ap, mut sta) = pair();
        let (mut a, mut b) = ([0u8; 256], [0u8; 256]);
        let n = ap.message1(&mut a).unwrap();
        let m = sta.message1(&a[..n], &mut b).unwrap();
        let n = ap.message2(&b[..m], &mut a).unwrap();
        let (m, keys) = sta.message3(&a[..n], &mut b).unwrap();
        ap.message4(&b[..m]).unwrap();
        let keys = keys.unwrap();
        assert_eq!(ap.tk(), Some(keys.tk));
        assert_eq!((keys.gtk_id, keys.gtk), (1, [0x77; 16]));
    }

    /// The pair with the 4-way handshake run to its end.
    fn keyed() -> (Authenticator<'static>, Handshake<'static>) {
        let (mut ap, mut sta) = pair();
        let (mut a, mut b) = ([0u8; 256], [0u8; 256]);
        let n = ap.message1(&mut a).unwrap();
        let m = sta.message1(&a[..n], &mut b).unwrap();
        let n = ap.message2(&b[..m], &mut a).unwrap();
        let (m, _) = sta.message3(&a[..n], &mut b).unwrap();
        ap.message4(&b[..m]).unwrap();
        (ap, sta)
    }

    #[test]
    fn a_renewed_group_key_is_taken_and_answered() {
        let (mut ap, mut sta) = keyed();
        let (mut a, mut b) = ([0u8; 256], [0u8; 256]);
        let n = ap.renew((2, [0x88; 16]), None, &mut a).unwrap();
        let (m, r) = sta.group1(&a[..n], &mut b).unwrap();
        ap.renewed(&b[..m]).unwrap();
        assert_eq!(r.gtk, Some((2, [0x88; 16])));
        assert_eq!(r.igtk, None);
        // the answer lost: sent again with the next counter, answered
        // again, the key named no second time (its counters stay)
        let n = ap.renew((2, [0x88; 16]), None, &mut a).unwrap();
        let (m, r) = sta.group1(&a[..n], &mut b).unwrap();
        ap.renewed(&b[..m]).unwrap();
        assert_eq!(r.gtk, None);
        // the very same frame again: a replay
        assert_eq!(sta.group1(&a[..n], &mut b), Err(Drop::Replayed));
        // the pairwise handshake's own key sent again isn't new either
        let (mut ap, mut sta) = keyed();
        let n = ap.renew((1, [0x77; 16]), None, &mut a).unwrap();
        assert_eq!(sta.group1(&a[..n], &mut b).unwrap().1.gtk, None);
    }

    #[test]
    fn a_forged_or_early_group_key_is_never_taken() {
        let (mut ap, mut sta) = keyed();
        let (mut a, mut b) = ([0u8; 256], [0u8; 256]);
        let n = ap.renew((2, [0x88; 16]), None, &mut a).unwrap();
        for at in [at::MIC, at::DATA + 3, at::REPLAY + 7] {
            let mut forged = a[..n].to_vec();
            forged[at] ^= 0x10;
            assert_eq!(sta.group1(&forged, &mut b), Err(Drop::BadMic), "{at}");
        }
        // a forged frame moved nothing: the real one is still taken
        assert!(sta.group1(&a[..n], &mut b).unwrap().1.gtk.is_some());
        // before the 4-way handshake is done
        let (_, mut fresh) = pair();
        assert_eq!(fresh.group1(&a[..n], &mut b), Err(Drop::Unexpected));
        // message 3's own shape isn't a renewal, nor a renewal message 3
        let n = ap.renew((1, [0x99; 16]), None, &mut a).unwrap();
        assert_eq!(sta.message3(&a[..n], &mut b), Err(Drop::Unexpected));
        assert_eq!(ap.renewed(&a[..n]), Err(Drop::Unexpected));
    }

    #[test]
    fn a_wrong_passphrase_or_rsn_element_is_caught_at_message_2() {
        let (mut ap, _) = pair();
        let wrong = wpa::psk(b"not-the-password", b"RetroPane-WPA2").unwrap();
        let mut sta = Handshake::new(wrong, AA, SPA, [0xA5; 32], &RSN, &RSN);
        let (mut a, mut b) = ([0u8; 256], [0u8; 256]);
        let n = ap.message1(&mut a).unwrap();
        let m = sta.message1(&a[..n], &mut b).unwrap();
        assert_eq!(ap.message2(&b[..m], &mut a), Err(Drop::BadMic));
        assert_eq!(ap.step(), Step::Sent1, "nothing moved");
        // a station whose message 2 names other ciphers than it associated with
        let (mut ap, _) = pair();
        let mut other = RSN;
        other[7] = 2;
        let pmk = wpa::psk(b"retropane-test", b"RetroPane-WPA2").unwrap();
        let mut sta = Handshake::new(pmk, AA, SPA, [0xA5; 32], &other, &RSN);
        let n = ap.message1(&mut a).unwrap();
        let m = sta.message1(&a[..n], &mut b).unwrap();
        assert_eq!(ap.message2(&b[..m], &mut a), Err(Drop::RsnMismatch));
        assert_eq!(ap.tk(), None);
    }

    #[test]
    fn message_4_must_be_signed_and_current() {
        let (mut ap, mut sta) = pair();
        let (mut a, mut b) = ([0u8; 256], [0u8; 256]);
        let n = ap.message1(&mut a).unwrap();
        let m = sta.message1(&a[..n], &mut b).unwrap();
        assert_eq!(ap.message4(&b[..m]), Err(Drop::Unexpected));
        let n = ap.message2(&b[..m], &mut a).unwrap();
        let (m, _) = sta.message3(&a[..n], &mut b).unwrap();
        let mut forged = b[..m].to_vec();
        forged[at::MIC] ^= 1;
        assert_eq!(ap.message4(&forged), Err(Drop::BadMic));
        let mut old = b[..m].to_vec();
        old[at::REPLAY + 7] -= 1;
        assert_eq!(ap.message4(&old), Err(Drop::Replayed));
        assert_eq!(ap.tk(), None);
        ap.message4(&b[..m]).unwrap();
        assert!(ap.tk().is_some());
        assert_eq!(ap.message1(&mut a), Err(Drop::Unexpected));
    }

    /// WPA3-Personal's RSN element: CCMP, AKM 8 (SAE), PMF required and
    /// capable (RSN capabilities 0x00C0).
    const RSN_SAE: [u8; 22] = [
        0x30, 20, 1, 0, 0x00, 0x0F, 0xAC, 4, 1, 0, 0x00, 0x0F, 0xAC, 4, 1, 0, 0x00, 0x0F, 0xAC, 8,
        0xC0, 0,
    ];

    const IGTK: Igtk = Igtk {
        id: 4,
        ipn: 0x0102_0304_0506,
        key: [0x99; 16],
    };

    /// SAE between the two, then the PMK it agreed into the 4-way
    /// handshake under AKM 8.
    fn sae_pmk() -> ([u8; 32], [u8; 32]) {
        use crate::sae::{Commit, pt, pwe};
        let k = |b: u8| {
            let mut k = [b; 32];
            k[0] = 0x3F;
            k
        };
        let pt = pt(b"RetroPane-WPA3", b"retropane-test", None);
        let s = Commit::new(&pwe(&pt, &SPA, &AA), &k(1), &k(2)).unwrap();
        let a = Commit::new(&pwe(&pt, &AA, &SPA), &k(3), &k(4)).unwrap();
        let xs = s.process(&a.body()).unwrap();
        let xa = a.process(&s.body()).unwrap();
        let ks = xa.accept(&xs.confirm(1)).unwrap();
        let ka = xs.accept(&xa.confirm(1)).unwrap();
        (ks.pmk, ka.pmk)
    }

    #[test]
    fn wpa3_sae_then_the_4_way_handshake_hands_out_the_igtk() {
        let (sta_pmk, ap_pmk) = sae_pmk();
        let mut ap = Authenticator::<crate::Wpa3>::with(
            ap_pmk,
            AA,
            SPA,
            [0x5A; 32],
            &RSN_SAE,
            &RSN_SAE,
            (2, [0x77; 16]),
        )
        .with_igtk(Some(IGTK));
        let mut sta =
            Handshake::<crate::Wpa3>::with(sta_pmk, AA, SPA, [0xA5; 32], &RSN_SAE, &RSN_SAE);
        let (mut a, mut b) = ([0u8; 256], [0u8; 256]);
        let n = ap.message1(&mut a).unwrap();
        // version 0 in the key information: AKM-defined
        assert_eq!(u16::from_be_bytes([a[at::INFO], a[at::INFO + 1]]) & 7, 0);
        let m = sta.message1(&a[..n], &mut b).unwrap();
        let n = ap.message2(&b[..m], &mut a).unwrap();
        let (m, keys) = sta.message3(&a[..n], &mut b).unwrap();
        ap.message4(&b[..m]).unwrap();
        let keys = keys.unwrap();
        assert_eq!(ap.tk(), Some(keys.tk));
        assert_eq!((keys.gtk_id, keys.igtk), (2, Some(IGTK)));
        // both group keys renewed; the management key sent again with the
        // packet number it has reached is the same key
        let new = Igtk {
            id: 5,
            ipn: 0,
            key: [0xAB; 16],
        };
        let n = ap.renew((1, [0x88; 16]), Some(new), &mut a).unwrap();
        let (m, r) = sta.group1(&a[..n], &mut b).unwrap();
        ap.renewed(&b[..m]).unwrap();
        assert_eq!((r.gtk, r.igtk), (Some((1, [0x88; 16])), Some(new)));
        let later = Igtk { ipn: 900, ..new };
        let n = ap.renew((2, [0x89; 16]), Some(later), &mut a).unwrap();
        let (_, r) = sta.group1(&a[..n], &mut b).unwrap();
        assert_eq!((r.gtk, r.igtk), (Some((2, [0x89; 16])), None));
    }

    #[test]
    fn wpa3_without_the_igtk_or_with_a_wpa2_station_does_not_join() {
        let (sta_pmk, ap_pmk) = sae_pmk();
        // the access point (or someone between) strips PMF's key
        let mut ap = Authenticator::<crate::Wpa3>::with(
            ap_pmk,
            AA,
            SPA,
            [0x5A; 32],
            &RSN_SAE,
            &RSN_SAE,
            (1, [0x77; 16]),
        )
        .with_igtk(None);
        let mut sta =
            Handshake::<crate::Wpa3>::with(sta_pmk, AA, SPA, [0xA5; 32], &RSN_SAE, &RSN_SAE);
        let (mut a, mut b) = ([0u8; 256], [0u8; 256]);
        let n = ap.message1(&mut a).unwrap();
        let m = sta.message1(&a[..n], &mut b).unwrap();
        let n = ap.message2(&b[..m], &mut a).unwrap();
        assert_eq!(sta.message3(&a[..n], &mut b), Err(Drop::BadKeyData));
        assert!(!sta.done());
        // a station left on WPA2's rules: message 1's version is not its own
        let mut ap = Authenticator::<crate::Wpa3>::with(
            ap_pmk,
            AA,
            SPA,
            [0x5A; 32],
            &RSN_SAE,
            &RSN_SAE,
            (1, [0x77; 16]),
        )
        .with_igtk(Some(IGTK));
        let mut sta = Handshake::new(sta_pmk, AA, SPA, [0xA5; 32], &RSN_SAE, &RSN_SAE);
        let n = ap.message1(&mut a).unwrap();
        assert_eq!(sta.message1(&a[..n], &mut b), Err(Drop::Unexpected));
        // and a WPA2 station's answer at a WPA3 access point
        let mut ap2 = Authenticator::new(
            ap_pmk,
            AA,
            SPA,
            [0x5A; 32],
            &RSN_SAE,
            &RSN_SAE,
            (1, [0x77; 16]),
        );
        let n = ap2.message1(&mut a).unwrap();
        let m = sta.message1(&a[..n], &mut b).unwrap();
        assert_eq!(ap.message2(&b[..m], &mut a), Err(Drop::Unexpected));
    }
}
