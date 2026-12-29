//! A card's radio, either kind, on a line of sixteen-byte FIFOs.

use super::radio::*;
use std::collections::VecDeque;

/// Two ends of a line: `a` the device's, `b` the card's.
#[derive(Default)]
struct Wire {
    to_card: VecDeque<u8>,
    to_us: VecDeque<u8>,
    set: (u32, bool),
    /// Every so many bytes to the device one is spoilt (0: none).
    spoil: u32,
    count: u32,
}

struct Ours<'a>(&'a mut Wire);
struct Cards<'a>(&'a mut Wire);

impl Line for Ours<'_> {
    fn read(&mut self) -> Option<u8> {
        self.0.to_us.pop_front()
    }
    fn fits(&mut self) -> bool {
        self.0.to_card.len() < 16
    }
    fn send(&mut self, b: u8) {
        self.0.to_card.push_back(b);
    }
    fn set(&mut self, baud: u32, even: bool) -> Option<()> {
        self.0.set = (baud, even);
        self.0.to_card.clear();
        self.0.to_us.clear();
        Some(())
    }
}

impl Line for Cards<'_> {
    fn read(&mut self) -> Option<u8> {
        self.0.to_card.pop_front()
    }
    fn fits(&mut self) -> bool {
        self.0.to_us.len() < 16
    }
    fn send(&mut self, b: u8) {
        self.0.count += 1;
        let bad = self.0.spoil > 0 && self.0.count.is_multiple_of(self.0.spoil);
        self.0.to_us.push_back(if bad { b ^ 0x10 } else { b });
    }
    fn set(&mut self, _: u32, _: bool) -> Option<()> {
        None
    }
}

/// Our own link standing in for the CSR chip: it speaks the same both ways
/// but for a command, which only we send; data goes either way.
fn chip() -> Radio {
    Radio::Csr(Bcsp::new(0))
}

fn data(k: u8) -> Vec<u8> {
    let mut p = vec![2, 1, 0x20, 200, 0];
    p.extend((0..200u8).map(|i| [0xC0, 0xDB, 0xDC, i ^ k][usize::from(i) % 4]));
    p
}

#[test]
fn a_csr_radio_is_found_and_data_crosses_both_ways_whole() {
    for spoil in [0, 977] {
        let mut w = Wire {
            spoil,
            ..Wire::default()
        };
        let (mut f, mut card) = (Finder::default(), chip());
        let mut now = u32::MAX - 500;
        loop {
            match f.run(now, &mut Ours(&mut w)) {
                Found::Yes(baud) => break assert_eq!(baud, 115_200),
                Found::No => panic!("not found"),
                Found::Looking => {}
            }
            // the chip hears nothing of the plain way's
            if w.set == (115_200, false) && now.wrapping_sub(u32::MAX - 500) > 760 {
                card.run(now, &mut Cards(&mut w));
            } else {
                w.to_card.clear();
            }
            now = now.wrapping_add(1);
        }
        let mut us = f.found();
        let (mut sent, mut got) = ([0u8; 2], [0u8; 2]);
        for _ in 0..60_000 {
            for (k, r) in [&mut us, &mut card].into_iter().enumerate() {
                if sent[k] < 40 && r.up() && r.send(&data(sent[k])) {
                    sent[k] += 1;
                }
                if let Some(p) = r.packet() {
                    assert_eq!(p, data(got[k]), "in order, none twice");
                    got[k] += 1;
                    r.taken();
                }
            }
            us.run(now, &mut Ours(&mut w));
            card.run(now, &mut Cards(&mut w));
            now = now.wrapping_add(1);
        }
        assert_eq!((sent, got), ([40; 2], [40; 2]), "spoil {spoil}");
        assert!(!us.lost() && !card.lost());
    }
}

#[test]
fn a_plain_radio_is_found_at_its_own_speed() {
    let mut w = Wire::default();
    let mut f = Finder::default();
    let mut heard = Vec::new();
    let mut found = Found::Looking;
    for now in 0..10_000 {
        found = f.run(now, &mut Ours(&mut w));
        if found != Found::Looking {
            break;
        }
        if w.set.0 == 57_600 {
            heard.extend(w.to_card.drain(..));
            if heard.ends_with(&[1, 0x03, 0x0C, 0]) {
                heard.clear();
                // a notice of its own first, then the answer
                w.to_us.extend([4, 0xFF, 1, 9]);
                w.to_us.extend([4, 0x0E, 4, 1, 0x03, 0x0C, 0]);
            }
        } else {
            w.to_card.clear();
        }
    }
    assert_eq!(found, Found::Yes(57_600));
    let mut r = f.found();
    assert!(r.send(&data(1)));
    assert!(!r.send(&data(2)), "one at a time");
    let mut out = Vec::new();
    for now in 0..100 {
        r.run(now, &mut Ours(&mut w));
        out.extend(w.to_card.drain(..));
    }
    assert_eq!(out, data(1));
}

#[test]
fn a_card_with_no_radio_ends_the_search_and_noise_harms_nothing() {
    let mut w = Wire::default();
    let mut f = Finder::default();
    let mut seed = 7u32;
    for now in 0.. {
        assert!(now < 10_000, "ends");
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        w.to_us.push_back((seed >> 24) as u8);
        w.to_card.clear();
        match f.run(now, &mut Ours(&mut w)) {
            Found::Looking => {}
            Found::Yes(b) => panic!("found in noise at {b}"),
            Found::No => break,
        }
    }
}

#[test]
fn a_radio_that_goes_quiet_or_starts_again_is_lost() {
    for again in [false, true] {
        let mut w = Wire::default();
        let (mut us, mut card) = (Radio::Csr(Bcsp::new(0)), chip());
        for now in 0..2_000 {
            us.run(now, &mut Ours(&mut w));
            card.run(now, &mut Cards(&mut w));
        }
        assert!(us.up());
        assert!(us.send(&[1, 0x03, 0x0C, 0]));
        if again {
            card = Radio::Csr(Bcsp::new(2_000));
        }
        let mut now = 2_000;
        while !us.lost() {
            assert!(now < 9_000, "said within seconds");
            us.run(now, &mut Ours(&mut w));
            if again {
                card.run(now, &mut Cards(&mut w));
            } else {
                w.to_card.clear();
            }
            now += 1;
        }
        assert!(!us.send(&[1, 0x03, 0x0C, 0]));
    }
}
