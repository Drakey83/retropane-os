mod vectors;

use rp_crypto::x25519;

use crate::frame::{DATA_MAX, Frame, HEAD, Kind, LZ4, PAYLOAD_MAX, Reader, TAG, head};
use crate::noise::{Handshake, Key, Role, Session};
use crate::pairing::{Code, Device, Pc, Tries};
use crate::partners::{Allowed, FILE, MOST, NAME, Partner, Partners, Refused, SealKey};
use crate::{Bad, PROLOGUE};

fn hex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn key(s: &str) -> Key {
    hex(s).try_into().unwrap()
}

#[test]
fn the_published_vectors_hold_byte_for_byte() {
    assert_eq!(vectors::VECTORS.len(), 4);
    for v in vectors::VECTORS {
        let p = hex(v.prologue);
        let (is, rs) = (key(v.init_static), key(v.resp_static));
        let (ie, re) = (key(v.init_ephemeral), key(v.resp_ephemeral));
        let (mut i, mut r) = if v.kk {
            (
                Handshake::kk(Role::Initiator, &p, is, x25519::public(&rs), ie),
                Handshake::kk(Role::Responder, &p, rs, x25519::public(&is), re),
            )
        } else {
            (
                Handshake::xx(Role::Initiator, &p, is, ie),
                Handshake::xx(Role::Responder, &p, rs, re),
            )
        };
        let mut said = v.messages.iter();
        let mut from_i = true;
        while !i.done() {
            let (payload, want) = said.next().unwrap();
            let (a, b) = if from_i {
                (&mut i, &mut r)
            } else {
                (&mut r, &mut i)
            };
            let mut m = vec![0; 512];
            let n = a.write(&hex(payload), &mut m).unwrap();
            assert_eq!(m[..n], hex(want));
            assert_eq!(b.read(&mut m[..n]).unwrap(), hex(payload));
            from_i = !from_i;
        }
        let (mut i, mut r) = (i.finish().unwrap(), r.finish().unwrap());
        assert_eq!(i.hash(), r.hash());
        if !v.hash.is_empty() {
            assert_eq!(i.hash()[..], hex(v.hash));
        }
        assert_eq!(*i.peer(), x25519::public(&rs));
        assert_eq!(*r.peer(), x25519::public(&is));
        for (payload, want) in said {
            let mut m = hex(payload);
            let s = if from_i { &mut i } else { &mut r };
            let tag = s.raw(true, &mut m).unwrap();
            m.extend_from_slice(&tag);
            assert_eq!(m, hex(want));
            from_i = !from_i;
        }
    }
}

const PC: Key = [0x11; 32];
const X51V: Key = [0x22; 32];

/// Both ends after a whole handshake of ours.
fn pair(kk: bool) -> (Session, Session) {
    let (mut i, mut r) = ends(kk);
    while !i.done() {
        let (a, b) = if i.ours() {
            (&mut i, &mut r)
        } else {
            (&mut r, &mut i)
        };
        let mut m = [0; 256];
        let n = a.write(&[], &mut m).unwrap();
        assert!(b.read(&mut m[..n]).unwrap().is_empty());
    }
    (i.finish().unwrap(), r.finish().unwrap())
}

fn ends(kk: bool) -> (Handshake, Handshake) {
    let (ie, re) = ([0x33; 32], [0x44; 32]);
    if kk {
        (
            Handshake::kk(Role::Initiator, PROLOGUE, PC, x25519::public(&X51V), ie),
            Handshake::kk(Role::Responder, PROLOGUE, X51V, x25519::public(&PC), re),
        )
    } else {
        (
            Handshake::xx(Role::Initiator, PROLOGUE, PC, ie),
            Handshake::xx(Role::Responder, PROLOGUE, X51V, re),
        )
    }
}

#[test]
fn both_patterns_open_a_session_and_prove_both_ends() {
    for kk in [false, true] {
        let (i, r) = pair(kk);
        assert_eq!(i.hash(), r.hash());
        assert_eq!(*i.peer(), x25519::public(&X51V));
        assert_eq!(*r.peer(), x25519::public(&PC));
    }
}

/// Every byte of every handshake message matters: one bit changed, or the
/// message cut short, and the two ends never open a session.
#[test]
fn a_handshake_message_changed_anywhere_ends_it() {
    for kk in [false, true] {
        let steps = if kk { 2 } else { 3 };
        for bad in 0..steps {
            let mut at = 0;
            loop {
                let (mut i, mut r) = ends(kk);
                let mut failed = false;
                let mut len = 0;
                for step in 0..steps {
                    let (a, b) = if step % 2 == 0 {
                        (&mut i, &mut r)
                    } else {
                        (&mut r, &mut i)
                    };
                    let mut m = [0; 256];
                    let Ok(n) = a.write(&[], &mut m) else {
                        failed = true;
                        break;
                    };
                    if step == bad {
                        len = n;
                        m[at] ^= 0x10;
                    }
                    if b.read(&mut m[..n]).is_err() {
                        failed = true;
                        assert_eq!(b.write(&[], &mut [0; 256]), Err(Bad), "dead for good");
                        break;
                    }
                }
                assert!(failed, "kk {kk}, message {bad}, byte {at}");
                at += 7;
                if at >= len {
                    break;
                }
            }
        }
    }
    for n in 0..96 {
        let (mut i, mut r) = ends(false);
        let mut m = [0; 256];
        let k = i.write(&[], &mut m).unwrap();
        r.read(&mut m[..k]).unwrap();
        r.write(&[], &mut m).unwrap();
        assert_eq!(i.read(&mut m[..n]), Err(Bad), "cut to {n}");
    }
}

#[test]
fn a_stranger_another_version_or_a_weak_point_gets_nothing() {
    // a PC whose key isn't the one kept
    let mut i = Handshake::kk(
        Role::Initiator,
        PROLOGUE,
        [0x55; 32],
        x25519::public(&X51V),
        [0x33; 32],
    );
    let (_, mut r) = ends(true);
    let mut m = [0; 256];
    let n = i.write(&[], &mut m).unwrap();
    assert_eq!(r.read(&mut m[..n]), Err(Bad));
    // another version's prologue
    let (_, mut r) = ends(false);
    let mut i = Handshake::xx(Role::Initiator, b"RPS1 LegacySync 2", PC, [0x33; 32]);
    let n = i.write(&[], &mut m).unwrap();
    r.read(&mut m[..n]).unwrap();
    let n = r.write(&[], &mut m).unwrap();
    assert_eq!(i.read(&mut m[..n]), Err(Bad));
    // points of small order: the shared secret would be all zeros
    for weak in [[0u8; 32], {
        let mut one = [0; 32];
        one[0] = 1;
        one
    }] {
        let (_, mut r) = ends(false);
        let mut m = weak;
        r.read(&mut m).unwrap();
        assert_eq!(r.write(&[], &mut [0; 256]), Err(Bad));
    }
}

#[test]
fn turns_are_kept_and_an_unfinished_handshake_opens_nothing() {
    let (mut i, mut r) = ends(false);
    assert_eq!(r.write(&[], &mut [0; 256]), Err(Bad));
    assert_eq!(i.read(&mut [0; 96]), Err(Bad));
    assert!(i.finish().is_err());
    let (mut i, _) = ends(false);
    assert_eq!(i.write(&[], &mut [0; 31]), Err(Bad), "no room");
}

/// A sealed frame of `data` from `s`.
fn sealed(s: &mut Session, flags: u8, data: &[u8]) -> Vec<u8> {
    let mut f = vec![0; HEAD + data.len() + TAG];
    f[HEAD..HEAD + data.len()].copy_from_slice(data);
    assert_eq!(s.seal(flags, &mut f, data.len()), Ok(f.len()));
    f
}

/// What `s` makes of the one frame in `f`.
fn opened(s: &mut Session, f: &[u8]) -> Result<(u8, Vec<u8>), Bad> {
    let mut buf = vec![0; PAYLOAD_MAX];
    let mut r = Reader::new(&mut buf);
    let (_, frame) = r.push(f)?;
    s.open(frame.ok_or(Bad)?).map(|(k, d)| (k, d.to_vec()))
}

#[test]
fn messages_open_once_in_order_and_untouched() {
    let (mut i, mut r) = pair(true);
    let one = sealed(&mut i, 0, b"one");
    let two = sealed(&mut i, LZ4, b"two");
    assert_eq!(opened(&mut r, &one), Ok((0, b"one".to_vec())));
    assert_eq!(opened(&mut r, &two), Ok((LZ4, b"two".to_vec())));
    // and back
    let up = sealed(&mut r, 0, b"");
    assert_eq!(opened(&mut i, &up), Ok((0, vec![])));
    // again, out of order, or its own sent back: over, for good
    for (first, then) in [(&one, &one), (&two, &one)] {
        let (_, mut r) = pair(true);
        let _ = opened(&mut r, first);
        assert_eq!(opened(&mut r, then), Err(Bad));
        assert_eq!(r.seal(0, &mut [0; 64], 1), Err(Bad));
    }
    let (mut i, _) = pair(true);
    let own = sealed(&mut i, 0, b"one");
    assert_eq!(opened(&mut i, &own), Err(Bad));
    // any bit of it, the header's flag included
    for at in 0..one.len() {
        let (_, mut r) = pair(true);
        let mut f = one.clone();
        f[at] ^= 1;
        assert_eq!(opened(&mut r, &f), Err(Bad), "byte {at}");
    }
    let (mut i, _) = pair(true);
    assert_eq!(
        i.seal(0, &mut vec![0; PAYLOAD_MAX + 99], DATA_MAX + 1),
        Err(Bad)
    );
    assert_eq!(i.seal(2, &mut [0; 64], 1), Err(Bad));
}

/// Every frame `r` finds in `bytes` handed over `cut` at a time.
fn frames(bytes: &[u8], cut: usize) -> Result<Vec<(Kind, Vec<u8>)>, Bad> {
    let mut buf = vec![0; 4096];
    let mut r = Reader::new(&mut buf);
    let mut v = Vec::new();
    for mut b in bytes.chunks(cut) {
        while !b.is_empty() {
            let (n, f) = r.push(b)?;
            if let Some(Frame { kind, payload, .. }) = f {
                v.push((kind, payload.to_vec()));
            }
            b = &b[n..];
        }
    }
    Ok(v)
}

/// The design's guard test: split at every byte, merged into one, cut into
/// 64-byte packets, with a terminal's strays between: the same frames.
#[test]
fn frames_are_the_same_however_the_bytes_are_cut() {
    let mut want = Vec::new();
    let mut all = b"RPLOAD1 READY\r\nRPRPS".to_vec();
    for (k, len) in [(1, 32), (1, 96), (2, 16), (2, 200), (2, 4096), (1, 1)] {
        let kind = if k == 1 {
            Kind::Handshake
        } else {
            Kind::Message
        };
        let p: Vec<u8> = (0..len).map(|i| (i * 7 + k) as u8).collect();
        all.extend_from_slice(&head(kind, 0, len).unwrap());
        all.extend_from_slice(&p);
        all.extend_from_slice(b"RP\r\n");
        want.push((kind, p));
    }
    for cut in [all.len(), 1, 2, 3, 11, 12, 13, 63, 64, 65, 512] {
        assert_eq!(frames(&all, cut).unwrap(), want, "cut {cut}");
    }
    for at in 1..300 {
        let mut buf = vec![0; 4096];
        let mut r = Reader::new(&mut buf);
        let mut n = 0;
        for mut b in [&all[..at], &all[at..]] {
            while !b.is_empty() {
                let (k, f) = r.push(b).unwrap();
                n += usize::from(f.is_some());
                b = &b[k..];
            }
        }
        assert_eq!(n, want.len(), "split at {at}");
    }
}

#[test]
fn a_header_not_ours_ends_the_session_before_its_bytes_are_kept() {
    let good = head(Kind::Message, 0, 100).unwrap();
    let long = u32::MAX.to_le_bytes();
    for (at, b) in [
        (4, &[0u8][..]),
        (4, &[3]),
        (5, &[2]),
        (6, &[1]),
        (7, &[1]),
        (8, &[15, 0]),
        (8, &long),
        (8, &4097u32.to_le_bytes()),
    ] {
        let mut h = good;
        h[at..at + b.len()].copy_from_slice(b);
        let mut buf = vec![0; 4096];
        let mut r = Reader::new(&mut buf);
        assert_eq!(r.push(&h).err(), Some(Bad), "{at}: {b:?}");
        assert_eq!(r.push(&good).err(), Some(Bad), "over until reset");
        r.reset();
        assert!(r.push(&good).is_ok());
    }
    assert_eq!(head(Kind::Handshake, LZ4, 32), None);
    assert_eq!(head(Kind::Handshake, 0, 0), None);
    assert_eq!(head(Kind::Message, 0, PAYLOAD_MAX + 1), None);
}

#[test]
fn hostile_bytes_never_panic_and_never_open() {
    let mut seed = 0x1234_5678u32;
    let mut rnd = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    let good = sealed(&mut Session::receiving([7; 32]), 0, b"hello");
    let mut whole = 0;
    for _ in 0..5_000 {
        let mut f = good.clone();
        for _ in 0..rnd() % 4 {
            let at = rnd() as usize % f.len();
            f[at] ^= 1 << (rnd() % 8);
        }
        if rnd() % 4 == 0 {
            f.truncate(rnd() as usize % f.len());
        }
        let mut buf = [0; 64];
        let mut r = Reader::new(&mut buf);
        if let Ok((_, Some(frame))) = r.push(&f) {
            let genuine = f == good;
            whole += u32::from(genuine);
            assert_eq!(Session::receiving([7; 32]).open(frame).is_ok(), genuine);
        }
    }
    assert!(whole > 100, "some went untouched, and opened");
    // bytes that were never a handshake
    for n in [0, 1, 31, 32, 47, 48, 49, 64, 96, 119] {
        for kk in [false, true] {
            let mut m: Vec<u8> = (0..n).map(|_| rnd() as u8).collect();
            let (mut i, mut r) = ends(kk);
            if r.read(&mut m.clone()).is_ok() {
                assert!(!kk && n >= 32, "only XX's first is in the clear");
            }
            i.write(&[], &mut [0; 256]).unwrap();
            assert!(i.read(&mut m).is_err());
        }
    }
}

/// An `XX` session's two ends, their fresh keys made from `n`.
fn met(n: u32) -> (Session, Session) {
    // (hashed: X25519 ignores a key's lowest three bits)
    let mut e = number(n ^ 0x5000_0000);
    let mut i = Handshake::xx(Role::Initiator, PROLOGUE, PC, e);
    e[9] ^= 0x40;
    let mut r = Handshake::xx(Role::Responder, PROLOGUE, X51V, e);
    while !i.done() {
        let (a, b) = if i.ours() {
            (&mut i, &mut r)
        } else {
            (&mut r, &mut i)
        };
        let mut m = [0; 256];
        let n = a.write(&[], &mut m).unwrap();
        b.read(&mut m[..n]).unwrap();
    }
    (i.finish().unwrap(), r.finish().unwrap())
}

fn number(n: u32) -> [u8; 32] {
    rp_crypto::Sha256::digest(&n.to_le_bytes())
}

#[test]
fn both_screens_show_the_same_six_digits() {
    let mut seen = std::collections::HashSet::new();
    for n in 0..40 {
        let (i, r) = met(n);
        let (pc, dev) = (
            Pc::new(&i, number(n)).unwrap(),
            Device::new(&r, number(n + 1000)).unwrap(),
        );
        let (ours, wait) = pc.promised(dev.promise());
        let (theirs, shown) = dev.answer(&ours);
        assert_eq!(wait.revealed(&theirs), Ok(shown));
        let t = shown.text();
        assert!(t[3] == b' ' && t.iter().filter(|c| c.is_ascii_digit()).count() == 6);
        seen.insert(t);
    }
    assert!(seen.len() > 38, "a code a pairing, not one for all");
    let (i, r) = met(1);
    assert!(Pc::new(&r, [0; 32]).is_err() && Device::new(&i, [0; 32]).is_err());
}

/// Somebody in the middle with a session to each end. Whatever they do,
/// the last number that decides a code reaches them after they are bound,
/// so they can't choose: the codes meet no oftener than by luck.
#[test]
fn in_the_middle_the_two_codes_differ() {
    let shown = |k: u32| -> (Code, Code) {
        let ((pc_end, _), (_, dev_end)) = (met(2 * k), met(2 * k + 1));
        // their best order: the X51v's code settled first, then the PC's
        let dev = Device::new(&dev_end, number(k)).unwrap();
        let _ = dev.promise();
        let (_, on_device) = dev.answer(&number(k + 7));
        let mine = number(k + 9);
        let promise = {
            // (what an honest X51v on the PC's session would promise)
            let (i, r) = met(2 * k);
            assert_eq!(i.hash(), pc_end.hash());
            Device::new(&r, mine).unwrap().promise()
        };
        let (_, wait) = Pc::new(&pc_end, number(k + 11)).unwrap().promised(promise);
        (wait.revealed(&mine).unwrap(), on_device)
    };
    for k in 0..60 {
        let (a, b) = shown(k);
        assert_ne!(a, b, "attempt {k}");
    }
    // having seen the PC's number they want another of their own: refused
    let (i, r) = met(5);
    let dev = Device::new(&r, number(1)).unwrap();
    let (_, wait) = Pc::new(&i, number(2)).unwrap().promised(dev.promise());
    assert_eq!(wait.revealed(&number(3)), Err(Bad));
    // a promise recorded from another session is no promise in this one
    let (_, old) = met(6);
    let stale = Device::new(&old, number(1)).unwrap().promise();
    let (_, wait) = Pc::new(&i, number(2)).unwrap().promised(stale);
    assert_eq!(wait.revealed(&number(1)), Err(Bad));
}

#[test]
fn three_pairings_then_a_minute() {
    let mut t = Tries::default();
    for now in [0, 5, 10] {
        assert!(t.begin(now));
    }
    assert!(!t.begin(11) && !t.begin(60_009));
    assert!(t.begin(60_010) && t.begin(60_011));
    t.allowed();
    assert!((0..3).all(|_| t.begin(60_012)) && !t.begin(60_013));
}

fn some_partners() -> Partners {
    let mut p = Partners::new();
    let may = Allowed::INSTALL.and(Allowed::TIME);
    assert!(
        p.allow(Partner::new([1; 32], "Desk PC", may, 100))
            .is_none()
    );
    assert!(
        p.allow(Partner::new([2; 32], "Laptop", Allowed::FILES, 50))
            .is_none()
    );
    p
}

#[test]
fn the_list_opens_only_as_this_x51v_sealed_it() {
    let (secret, mac) = ([9; 32], [2, 0, 0, 0, 0, 1]);
    let key = SealKey::new(&secret, &mac);
    let list = some_partners();
    let f = list.seal(&key);
    assert_eq!(Partners::open(&f, &key), Ok(list));
    for at in 0..FILE {
        let mut g = f;
        g[at] ^= 1;
        assert_eq!(Partners::open(&g, &key), Err(Refused), "byte {at}");
    }
    for n in [0, 1, FILE - 1] {
        assert_eq!(Partners::open(&f[..n], &key), Err(Refused));
    }
    // the card in another Axim (its secret along with it), or the key lost
    let moved = SealKey::new(&secret, &[2, 0, 0, 0, 0, 2]);
    assert_eq!(Partners::open(&f, &moved), Err(Refused));
    assert_eq!(
        Partners::open(&f, &SealKey::new(&[8; 32], &mac)),
        Err(Refused)
    );
    // an empty list is a list: "none", not "refused"
    let none = Partners::new().seal(&key);
    assert_eq!(Partners::open(&none, &key), Ok(Partners::new()));
}

#[test]
fn a_removed_pc_is_gone_and_a_full_list_drops_the_one_unseen_longest() {
    let mut p = some_partners();
    let desk = p.get(&[1; 32]).unwrap();
    assert!(desk.allowed.has(Allowed::TIME) && !desk.allowed.has(Allowed::INTERNET));
    p.get_mut(&[1; 32]).unwrap().allowed = Allowed::NOTHING;
    // paired again: the same entry
    assert!(
        p.allow(Partner::new([1; 32], "Desk", Allowed::SYNC, 101))
            .is_none()
    );
    assert_eq!(
        (p.iter().count(), p.get(&[1; 32]).unwrap().name()),
        (2, "Desk")
    );
    for k in 3..=MOST as u8 {
        assert!(
            p.allow(Partner::new([k; 32], "x", Allowed::NOTHING, 200))
                .is_none()
        );
    }
    let gone = p.allow(Partner::new([99; 32], "New", Allowed::NOTHING, 300));
    assert_eq!(gone.unwrap().name(), "Laptop");
    assert!(p.get(&[2; 32]).is_none() && p.iter().count() == MOST);
    assert!(p.remove(&[1; 32]) && !p.remove(&[1; 32]) && p.get(&[1; 32]).is_none());
    // a hostile name is cut on a character's edge and shows nothing odd
    let n = Partner::new(
        [0; 32],
        &format!("a\n\u{7}{}", "\u{e9}".repeat(40)),
        Allowed::NOTHING,
        0,
    );
    assert!(n.name().starts_with('a') && n.name().len() <= NAME);
    assert!(n.name().chars().skip(1).all(|c| c == '\u{e9}'));
}
