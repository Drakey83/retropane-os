extern crate std;

use super::*;
use std::vec::Vec;

mod vectors;

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

const V4: Ip = [192, 168, 1, 42];
const V6: Ip6 = [0x20, 1, 0x0D, 0xB8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x42];
const V6B: Ip6 = [0xFE, 0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x42];

fn axim(now: u64) -> Responder {
    let mut r = Responder::new("Axim", 0, now).unwrap();
    r.set_addresses(Some(V4), &[V6, V6B], now);
    r
}

fn poll_all(r: &mut Responder, now: u64) -> Vec<Vec<u8>> {
    let mut v = Vec::new();
    let mut out = [0u8; 512];
    while let Some(n) = r.poll(now, &mut out) {
        v.push(out[..n].to_vec());
        assert!(v.len() < 8);
    }
    v
}

/// Claims the name: three probes, two announcements.
fn claimed() -> Responder {
    let mut r = axim(0);
    for t in [0, 250, 500, 750, 1750] {
        let _ = poll_all(&mut r, t);
    }
    assert_eq!(r.phase(), Phase::Ready);
    r
}

#[test]
fn the_claim_is_three_probes_then_two_announcements_byte_for_byte() {
    let mut r = axim(0);
    let first = poll_all(&mut r, 0);
    assert_eq!(first, [unhex(vectors::PROBE)]);
    assert!(poll_all(&mut r, 249).is_empty());
    let second = poll_all(&mut r, 250);
    assert_eq!(second.len(), 1);
    assert_eq!(second[0][26..28], [0, 1], "no QU after the first");
    assert_eq!(poll_all(&mut r, 500).len(), 1);
    assert_eq!(r.phase(), Phase::Probe);
    let ann = poll_all(&mut r, 750);
    assert_eq!(ann, [unhex(vectors::ANNOUNCE)]);
    assert_eq!(r.phase(), Phase::Announce);
    assert_eq!(poll_all(&mut r, 1750).len(), 1);
    assert_eq!(r.phase(), Phase::Ready);
    assert!(poll_all(&mut r, 100_000).is_empty());
    // a responder with no address yet waits
    let mut bare = Responder::new("axim", 0, 0).unwrap();
    assert!(poll_all(&mut bare, 0).is_empty());
}

#[test]
fn a_query_and_its_answer_read_back() {
    let mut out = [0u8; 512];
    let n = query("printer.local.", &[1, 28], true, &mut out).unwrap();
    assert_eq!(out[..n].to_vec(), unhex(vectors::QUERY));
    // our announcement, read by another station's querier, any case
    let ann = unhex(vectors::ANNOUNCE);
    let (mut v4, mut v6) = ([[0u8; 4]; 2], [[0u8; 16]; 2]);
    assert_eq!(
        addresses(&ann, "AXIM.local", &mut v4, &mut v6),
        Some((1, 2, 120))
    );
    assert_eq!((v4[0], v6[0], v6[1]), (V4, V6, V6B));
    assert_eq!(
        addresses(&ann, "other.local", &mut v4, &mut v6),
        Some((0, 0, 0))
    );
    // a query isn't an answer
    assert_eq!(
        addresses(&unhex(vectors::QUERY), "printer.local", &mut v4, &mut v6),
        None
    );
    assert_eq!(query("a..local", &[1], false, &mut out), None);
}

#[test]
fn a_query_for_our_name_is_answered_once_claimed() {
    let mut out = [0u8; 512];
    let mut q = [0u8; 128];
    let n = query("axim.LOCAL", &[1], false, &mut q).unwrap();
    // while probing: no answer
    let mut r = axim(0);
    assert_eq!(r.on_message(&q[..n], PORT, 0, &mut out), None);
    let mut r = claimed();
    let reply = r.on_message(&q[..n], PORT, 2000, &mut out).unwrap();
    assert!(!reply.unicast);
    let (mut v4, mut v6) = ([[0u8; 4]; 2], [[0u8; 16]; 2]);
    assert_eq!(
        addresses(&out[..reply.len], "axim.local", &mut v4, &mut v6),
        Some((1, 0, 120))
    );
    // ANY asked by QU: every address, to the asker
    let n = query("axim.local", &[255], true, &mut q).unwrap();
    let reply = r.on_message(&q[..n], PORT, 2000, &mut out).unwrap();
    assert!(reply.unicast);
    assert_eq!(
        addresses(&out[..reply.len], "axim.local", &mut v4, &mut v6),
        Some((1, 2, 120))
    );
    // another name: nothing
    let n = query("printer.local", &[1, 28], false, &mut q).unwrap();
    assert_eq!(r.on_message(&q[..n], PORT, 2000, &mut out), None);
}

#[test]
fn known_answers_are_suppressed() {
    let mut r = claimed();
    let mut out = [0u8; 512];
    // a query for A carrying our A record as a known answer, fresh: nothing
    let mut q = unhex("000000000001000100000000");
    q.extend_from_slice(b"\x04axim\x05local\x00\x00\x01\x00\x01");
    q.extend_from_slice(&[0xC0, 12, 0, 1, 0, 1, 0, 0, 0, 100, 0, 4]);
    q.extend_from_slice(&V4);
    assert_eq!(r.on_message(&q, PORT, 2000, &mut out), None);
    // the same, under half its life: answered
    q[12 + 16 + 9] = 59;
    assert!(r.on_message(&q, PORT, 2000, &mut out).is_some());
}

#[test]
fn a_family_we_lack_is_answered_by_nsec() {
    let mut r = Responder::new("Axim", 0, 0).unwrap();
    r.set_addresses(Some(V4), &[], 0);
    for t in [0, 250, 500, 750, 1750] {
        let _ = poll_all(&mut r, t);
    }
    let mut out = [0u8; 512];
    let mut q = [0u8; 128];
    let n = query("axim.local", &[28], false, &mut q).unwrap();
    let reply = r.on_message(&q[..n], PORT, 2000, &mut out).unwrap();
    assert_eq!(out[..reply.len].to_vec(), unhex(vectors::NSEC_ONLY_V4));
    // asked for both: the A answers, the NSEC is additional
    let n = query("axim.local", &[1, 28], false, &mut q).unwrap();
    let reply = r.on_message(&q[..n], PORT, 2000, &mut out).unwrap();
    assert_eq!(out[6..12], [0, 1, 0, 0, 0, 1]);
    assert!(reply.len > 12);
}

#[test]
fn a_legacy_resolver_gets_its_id_and_question_back_short_lived() {
    let r = &mut claimed();
    let mut q = [0u8; 128];
    let n = query("axim.local", &[1], false, &mut q).unwrap();
    q[..2].copy_from_slice(&[0xAB, 0xCD]);
    let mut out = [0u8; 512];
    let reply = r.on_message(&q[..n], 50_123, 2000, &mut out).unwrap();
    assert!(reply.unicast);
    let m = &out[..reply.len];
    assert_eq!(m[..2], [0xAB, 0xCD]);
    assert_eq!(m[4..8], [0, 1, 0, 1], "the question echoed, one answer");
    assert_eq!(m[12..n], q[12..n]);
    // the answer: pointer to the question, A, class 1 (no flush), TTL 10
    assert_eq!(m[n..n + 10], [0xC0, 12, 0, 1, 0, 1, 0, 0, 0, 10]);
    assert_eq!(m[n + 12..n + 16], V4);
}

#[test]
fn a_conflicting_answer_while_probing_renames_and_a_burst_slows_it() {
    let mut r = axim(0);
    let _ = poll_all(&mut r, 0);
    let mut other = Responder::new("axim", 0, 0).unwrap();
    other.set_addresses(Some([192, 168, 1, 7]), &[], 0);
    let mut m = [0u8; 512];
    let mut out = [0u8; 512];
    // a goodbye (TTL 0) for our name is no claim
    let n = other.goodbye(&mut m).unwrap();
    assert_eq!(r.on_message(&m[..n], PORT, 10, &mut out), None);
    assert_eq!(r.label(), "Axim");
    // its announcement with another address: renamed, probing again
    let n = other.response(&mut m, (true, true), TTL_HOST).unwrap();
    assert_eq!(r.on_message(&m[..n], PORT, 20, &mut out), None);
    assert_eq!((r.label(), r.phase()), ("Axim-2", Phase::Probe));
    // our own announcement heard back: no conflict
    let mut me = claimed();
    let n = me.response(&mut m, (true, true), TTL_HOST).unwrap();
    assert_eq!(me.on_message(&m[..n], PORT, 2000, &mut out), None);
    assert_eq!((me.label(), me.phase()), ("Axim", Phase::Ready));
    // sixteen conflicts within 10 s, each for the name then held: the
    // next probe waits 5 s
    let mut r = axim(0);
    for k in 0..16u64 {
        let mut o = Responder::new(r.label(), 0, 0).unwrap();
        o.set_addresses(Some([10, 0, 0, 9]), &[], 0);
        let n = o.response(&mut m, (true, true), TTL_HOST).unwrap();
        let _ = r.on_message(&m[..n], PORT, 100 + k, &mut out);
    }
    assert_eq!(r.label(), "Axim-17");
    assert!(poll_all(&mut r, 115 + 4999).is_empty());
    assert_eq!(poll_all(&mut r, 115 + 5000).len(), 1);
}

#[test]
fn a_conflict_once_claimed_probes_again() {
    let mut r = claimed();
    let mut o = Responder::new("axim", 0, 0).unwrap();
    o.set_addresses(Some([10, 0, 0, 9]), &[], 0);
    let mut m = [0u8; 512];
    let n = o.response(&mut m, (true, true), 120).unwrap();
    let mut out = [0u8; 512];
    assert_eq!(r.on_message(&m[..n], PORT, 5000, &mut out), None);
    assert_eq!((r.phase(), r.label()), (Phase::Probe, "Axim"));
    // the second claim meets the same answer: renamed
    let _ = poll_all(&mut r, 5000);
    let _ = r.on_message(&m[..n], PORT, 5010, &mut out);
    assert_eq!(r.label(), "Axim-2");
}

#[test]
fn simultaneous_probes_are_settled_by_the_tie_break() {
    let mut lo = Responder::new("axim", 0, 0).unwrap();
    lo.set_addresses(Some([10, 0, 0, 1]), &[], 0);
    let mut hi = Responder::new("axim", 0, 0).unwrap();
    hi.set_addresses(Some([10, 0, 0, 2]), &[], 0);
    let (mut pl, mut ph) = ([0u8; 256], [0u8; 256]);
    let nl = lo.poll(0, &mut pl).unwrap();
    let nh = hi.poll(0, &mut ph).unwrap();
    let mut out = [0u8; 256];
    // the lower one defers a second; the higher one carries on
    assert_eq!(lo.on_message(&ph[..nh], PORT, 10, &mut out), None);
    assert_eq!(hi.on_message(&pl[..nl], PORT, 10, &mut out), None);
    assert!(poll_all(&mut lo, 260).is_empty());
    assert_eq!(poll_all(&mut hi, 260).len(), 1);
    assert_eq!(poll_all(&mut lo, 1010).len(), 1);
    // identical records: no one loses
    let mut twin = Responder::new("axim", 0, 0).unwrap();
    twin.set_addresses(Some([10, 0, 0, 2]), &[], 0);
    let _ = twin.poll(0, &mut out);
    assert_eq!(twin.on_message(&ph[..nh], PORT, 10, &mut out), None);
    assert_eq!(poll_all(&mut twin, 250).len(), 1);
}

#[test]
fn hostile_messages_are_refused_without_harm() {
    let mut r = claimed();
    let mut out = [0u8; 512];
    // a pointer loop, a forward pointer, a name past 255, a truncated
    // record, a nonzero opcode
    let mut loopy = unhex("000000000001000000000000");
    loopy.extend_from_slice(&[0xC0, 12, 0, 1, 0, 1]);
    assert_eq!(r.on_message(&loopy, PORT, 0, &mut out), None);
    let mut fwd = unhex("000000000001000000000000");
    fwd.extend_from_slice(&[0xC0, 20, 0, 1, 0, 1, 0, 0, 0]);
    assert_eq!(r.on_message(&fwd, PORT, 0, &mut out), None);
    let mut long = unhex("000000000001000000000000");
    for _ in 0..5 {
        long.push(63);
        long.extend_from_slice(&[b'a'; 63]);
    }
    long.extend_from_slice(&[0, 0, 1, 0, 1]);
    assert_eq!(r.on_message(&long, PORT, 0, &mut out), None);
    let ann = unhex(vectors::ANNOUNCE);
    for cut in 0..ann.len() {
        let (mut v4, mut v6) = ([[0u8; 4]; 2], [[0u8; 16]; 2]);
        let _ = addresses(&ann[..cut], "axim.local", &mut v4, &mut v6);
        let _ = r.on_message(&ann[..cut], PORT, 0, &mut out);
    }
    assert_eq!(
        r.label(),
        "Axim",
        "our own announcement, cut anywhere, is no conflict"
    );
    let mut op = unhex(vectors::QUERY);
    op[2] = 0x28;
    assert_eq!(r.on_message(&op, PORT, 0, &mut out), None);
    // bad labels
    assert!(Responder::new("", 0, 0).is_none());
    assert!(Responder::new("a.b", 0, 0).is_none());
    assert!(Responder::new(&"x".repeat(64), 0, 0).is_none());
    // a 63-byte name renamed stays within 63
    let long = "x".repeat(63);
    let mut r = Responder::new(&long, 0, 0).unwrap();
    r.rename(0);
    assert_eq!(r.label().len(), 63);
    assert!(r.label().ends_with("-2"));
}

#[test]
fn an_address_change_is_announced_again_and_goodbye_says_zero() {
    let mut r = claimed();
    r.set_addresses(Some([192, 168, 1, 43]), &[V6], 5000);
    assert_eq!(r.phase(), Phase::Announce);
    let ann = poll_all(&mut r, 5000);
    let (mut v4, mut v6) = ([[0u8; 4]; 2], [[0u8; 16]; 2]);
    assert_eq!(
        addresses(&ann[0], "axim.local", &mut v4, &mut v6),
        Some((1, 1, 120))
    );
    assert_eq!(v4[0], [192, 168, 1, 43]);
    // the same addresses again: nothing new
    let _ = poll_all(&mut r, 6000);
    r.set_addresses(Some([192, 168, 1, 43]), &[V6], 7000);
    assert!(poll_all(&mut r, 7000).is_empty());
    let mut out = [0u8; 512];
    let n = r.goodbye(&mut out).unwrap();
    assert_eq!(
        addresses(&out[..n], "axim.local", &mut v4, &mut v6),
        Some((1, 1, 0))
    );
}
