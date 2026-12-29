use super::*;
use std::collections::VecDeque;

/// One end's port on a line that takes time: 128 bytes out (the adapter's
/// or a drain's worth), each arriving `late` ms after it left.
struct Port {
    baud: u32,
    out: VecDeque<u8>,
    /// Fractions of a byte the line has carried.
    owed: u32,
    way: VecDeque<(u32, u8)>,
    /// The fastest the port has.
    most: u32,
}

impl Line for Port {
    fn read(&mut self) -> Option<u8> {
        unreachable!("read by the pair")
    }
    fn fits(&mut self) -> bool {
        self.out.len() < 128
    }
    fn send(&mut self, b: u8) {
        self.out.push_back(b);
    }
    fn drained(&mut self) -> bool {
        self.out.is_empty()
    }
    fn has(&self, baud: u32) -> bool {
        baud <= self.most
    }
    fn speed(&mut self, baud: u32) {
        assert!(self.has(baud));
        self.baud = baud;
    }
}

/// An end's port with what the other's line brought it.
struct End<'a>(&'a mut Port, &'a mut VecDeque<u8>);

impl Line for End<'_> {
    fn read(&mut self) -> Option<u8> {
        self.1.pop_front()
    }
    fn fits(&mut self) -> bool {
        self.0.fits()
    }
    fn send(&mut self, b: u8) {
        self.0.send(b);
    }
    fn drained(&mut self) -> bool {
        self.0.drained()
    }
    fn has(&self, baud: u32) -> bool {
        self.0.has(baud)
    }
    fn speed(&mut self, baud: u32) {
        // what is in the FIFO at a change is lost
        self.1.clear();
        self.0.speed(baud);
    }
}

struct Pair {
    ends: [Link; 2],
    ports: [Port; 2],
    here: [VecDeque<u8>; 2],
    now: u32,
    late: u32,
    /// Above this the wire itself spoils every byte.
    wire: u32,
    spoil: u32,
    seed: u32,
    cut: bool,
}

impl Pair {
    fn new(most: [u32; 2], wire: u32, spoil: u32) -> Self {
        let port = |most| Port {
            baud: 0,
            out: VecDeque::new(),
            owed: 0,
            way: VecDeque::new(),
            most,
        };
        Self {
            ends: [Link::new(true), Link::new(false)],
            ports: most.map(port),
            here: [VecDeque::new(), VecDeque::new()],
            now: u32::MAX - 3_000,
            late: 8,
            wire,
            spoil,
            seed: 1,
            cut: false,
        }
    }

    fn dice(&mut self) -> u32 {
        self.seed = self
            .seed
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223);
        self.seed >> 8
    }

    fn ms(&mut self) {
        self.now = self.now.wrapping_add(1);
        for k in 0..2 {
            let far = 1 - k;
            let p = &mut self.ports[k];
            p.owed += p.baud / 10;
            let (baud, n) = (p.baud, p.owed / 1000);
            p.owed %= 1000;
            for _ in 0..n {
                let Some(b) = self.ports[k].out.pop_front() else {
                    break;
                };
                let spoilt = self.spoil > 0 && self.dice().is_multiple_of(self.spoil);
                let wrong = baud > self.wire || baud != self.ports[far].baud || spoilt;
                let b = if wrong { b ^ self.dice() as u8 } else { b };
                if !self.cut {
                    self.ports[k]
                        .way
                        .push_back((self.now.wrapping_add(self.late), b));
                }
            }
            while let Some(&(at, b)) = self.ports[k].way.front() {
                if self.now.wrapping_sub(at) > u32::MAX / 2 {
                    break;
                }
                self.ports[k].way.pop_front();
                self.here[far].push_back(b);
            }
            let mut e = End(&mut self.ports[k], &mut self.here[k]);
            self.ends[k].run(self.now, &mut e);
        }
    }

    /// `n` bytes each way, checked: the milliseconds it took.
    fn both_ways(&mut self, n: u32, most_ms: u32) -> u32 {
        let byte = |k: usize, i: u32| [0xC0, 0xDB, 0x20, (i ^ i >> 8) as u8][(i as usize + k) % 4];
        let (mut sent, mut got) = ([0u32; 2], [0u32; 2]);
        for t in 1..=most_ms {
            self.ms();
            for k in 0..2 {
                while sent[k] < n && self.ends[k].write(&[byte(k, sent[k])]) == 1 {
                    sent[k] += 1;
                }
                let mut b = [0; 300];
                let m = self.ends[k].read(&mut b);
                for &b in &b[..m] {
                    assert_eq!(b, byte(1 - k, got[k]), "whole and in order");
                    got[k] += 1;
                }
            }
            if got == [n; 2] {
                return t;
            }
        }
        panic!("{sent:?} sent, {got:?} got, at {}", self.ends[0].baud());
    }
}

fn run(p: &mut Pair, ms: u32) {
    for _ in 0..ms {
        p.ms();
    }
}

#[test]
fn two_ends_meet_and_climb_to_the_fastest_the_line_has() {
    for (most, wire, want) in [
        ([921_600; 2], 921_600, 921_600),
        // the PC's port has no more; the cable has no more
        ([921_600, 115_200], 921_600, 115_200),
        ([921_600; 2], 230_400, 230_400),
        ([921_600, 460_800], 921_600, 460_800),
    ] {
        let mut p = Pair::new(most, wire, 0);
        run(&mut p, 12_000);
        let at = [p.ends[0].baud(), p.ends[1].baud()];
        assert_eq!(at, [want; 2], "{most:?} {wire}");
        assert!(p.ends[0].up() && p.ends[1].up());
        let ms = p.both_ways(40_000, 60_000);
        let most = u64::from(want) / 10;
        let made = 40_000_000 / u64::from(ms);
        println!("{want}: {made} bytes/s each way of {most}");
        // half the test's bytes are ones that take two on the line
        assert!(made * 100 > most * 60, "{made} of {most}");
    }
}

#[test]
fn a_bad_line_loses_and_doubles_nothing() {
    for spoil in [5_000, 1_000] {
        let mut p = Pair::new([115_200; 2], 115_200, spoil);
        let ms = p.both_ways(30_000, 120_000);
        println!("one in {spoil}: {ms} ms, {} again", p.ends[0].again());
    }
}

#[test]
fn a_cable_pulled_is_noticed_and_one_put_back_begins_again() {
    let mut p = Pair::new([921_600; 2], 921_600, 0);
    p.both_ways(9_000, 20_000);
    p.ends[0].write(b"half said");
    p.cut = true;
    run(&mut p, GONE_MS + 100);
    assert!(!p.ends[0].up() && !p.ends[1].up());
    assert_eq!(p.ends[0].write(b"x"), 0, "nobody there");
    p.cut = false;
    p.both_ways(9_000, 20_000);
}

#[test]
fn an_end_started_again_alone_is_met_again() {
    for k in 0..2 {
        let mut p = Pair::new([921_600; 2], 921_600, 0);
        p.both_ways(9_000, 20_000);
        run(&mut p, 5_000);
        p.ends[k] = Link::new(k == 0);
        run(&mut p, 2 * GONE_MS);
        // what the other had begun is thrown away by both
        let mut b = [0; 4096];
        for e in &mut p.ends {
            while e.read(&mut b) > 0 {}
        }
        p.both_ways(9_000, 20_000);
    }
}

#[test]
fn noise_with_nobody_there_brings_nothing_up() {
    let mut p = Pair::new([115_200; 2], 115_200, 0);
    for _ in 0..200_000 {
        let b = p.dice() as u8;
        p.here[0].push_back(b);
        if p.dice().is_multiple_of(16) {
            p.here[0].push_back(EDGE);
        }
        p.now = p.now.wrapping_add(1);
        p.ports[0].out.clear();
        let mut e = End(&mut p.ports[0], &mut p.here[0]);
        p.ends[0].run(p.now, &mut e);
        assert!(!p.ends[0].up());
    }
}
