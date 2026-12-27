use super::model::{Gadget, Mood, Sim};
use super::*;
use std::vec::Vec;

type Host = Uhc<Sim, Sim>;

fn up(sim: &Sim) -> Host {
    let mut h = Uhc::new(sim.clone(), sim.clone(), 2);
    assert!(h.start(&mut |_| {}));
    h
}

fn reset(sim: &Sim, h: &mut Host) {
    h.reset_port();
    let mut n = 0;
    while h.resetting() {
        sim.frame();
        n += 1;
        assert!(n < 100);
    }
    assert!((50..60).contains(&n), "{n} ms of reset");
}

fn target(address: u8) -> Target {
    Target {
        address,
        low_speed: true,
        packet: 8,
    }
}

fn run(sim: &Sim, h: &mut Host, to: Target, setup: [u8; 8], send: &[u8]) -> Result<Vec<u8>, Fault> {
    assert!(h.control(to, setup, send, 0, 100));
    assert!(!h.control(to, setup, send, 0, 100), "one at a time");
    for ms in 0..200 {
        sim.frame();
        if let Some(r) = h.control_done(ms) {
            return r.map(|n| {
                let mut v = std::vec![0; n];
                h.data(0, &mut v);
                v
            });
        }
    }
    panic!("a transfer that never ends");
}

const GET_DEVICE: [u8; 8] = [0x80, 6, 0, 1, 0, 0, 18, 0];

/// A keyboard at address 1, configured, with its endpoint open.
fn keyboard(sim: &Sim, h: &mut Host) -> (usize, u8) {
    let id = sim.plug(Gadget::keyboard(), None);
    reset(sim, h);
    run(sim, h, target(0), [0, 5, 1, 0, 0, 0, 0, 0], &[]).unwrap();
    run(sim, h, target(1), [0, 9, 1, 0, 0, 0, 0, 0], &[]).unwrap();
    (id, h.open(KEYS).unwrap())
}

const KEYS: Endpoint = Endpoint {
    address: 1,
    number: 1,
    low_speed: true,
    packet: 8,
    interval_ms: 10,
};

#[test]
fn control_transfers_carry_data_both_ways() {
    let sim = Sim::new();
    let mut h = up(&sim);
    let id = sim.plug(Gadget::keyboard(), None);
    assert!(h.port().connected && h.port().low_speed && h.port().changed);
    h.clear_changes();
    assert!(!h.port().changed);
    reset(&sim, &mut h);
    let d = run(&sim, &mut h, target(0), GET_DEVICE, &[]).unwrap();
    assert_eq!(d, sim.with(id, |g| g.device.clone()));
    // a short answer: only what came
    let c = run(&sim, &mut h, target(0), [0x80, 6, 0, 2, 0, 0, 255, 0], &[]).unwrap();
    assert_eq!(c, sim.with(id, |g| g.config.clone()));
    // out, more than a packet and more than a cache line
    let long: Vec<u8> = (0..45).collect();
    run(&sim, &mut h, target(0), [0x21, 9, 0, 2, 0, 0, 45, 0], &long).unwrap();
    assert_eq!(sim.with(id, |g| g.sent.clone()), [long]);
}

#[test]
fn a_refusal_silence_and_a_stuck_device_each_say_so() {
    let sim = Sim::new();
    let mut h = up(&sim);
    let id = sim.plug(Gadget::keyboard(), None);
    reset(&sim, &mut h);
    let odd = [0x80, 0x33, 0, 0, 0, 0, 4, 0];
    assert_eq!(run(&sim, &mut h, target(0), odd, &[]), Err(Fault::Stall));
    // the next one works: a refused control transfer leaves nothing behind
    assert!(run(&sim, &mut h, target(0), GET_DEVICE, &[]).is_ok());
    assert_eq!(
        run(&sim, &mut h, target(5), GET_DEVICE, &[]),
        Err(Fault::NoAnswer)
    );
    sim.with(id, |g| g.mood.stuck = true);
    assert_eq!(
        run(&sim, &mut h, target(0), GET_DEVICE, &[]),
        Err(Fault::Timeout)
    );
    sim.with(id, |g| g.mood = Mood::default());
    assert!(run(&sim, &mut h, target(0), GET_DEVICE, &[]).is_ok());
}

#[test]
fn unplugged_at_every_transaction_of_a_transfer() {
    for n in 0..12 {
        let sim = Sim::new();
        let mut h = up(&sim);
        let id = sim.plug(Gadget::keyboard(), None);
        reset(&sim, &mut h);
        sim.with(id, |g| g.mood.leaves_after = Some(n));
        let r = run(&sim, &mut h, target(0), GET_DEVICE, &[]);
        // SETUP, three packets, status: five in all
        assert_eq!(r.is_ok(), n >= 5, "gone after {n}: {r:?}");
        assert!(r.is_ok() || r == Err(Fault::NoAnswer));
    }
}

#[test]
fn reports_come_in_order_past_many_batches() {
    let sim = Sim::new();
    let mut h = up(&sim);
    let (id, pipe) = keyboard(&sim, &mut h);
    let said: Vec<Vec<u8>> = (0..100u8)
        .map(|i| (0..1 + i % 8).map(|k| i.wrapping_add(k)).collect())
        .collect();
    sim.with(id, |g| {
        g.says = said.iter().map(|s| (1, s.clone())).collect()
    });
    let mut got = Vec::new();
    let mut b = [0; PACKET];
    for ms in 0..1200 {
        sim.frame();
        // a loop that looks in only now and then
        if ms % 13 == 0 {
            h.poll();
            while let Some(r) = h.take(pipe, &mut b) {
                got.push(b[..r.unwrap()].to_vec());
            }
        }
    }
    assert_eq!(got, said);
}

#[test]
fn an_idle_keyboard_costs_one_question_every_8_ms() {
    let sim = Sim::new();
    let mut h = up(&sim);
    let (_, pipe) = keyboard(&sim, &mut h);
    for _ in 0..8 {
        sim.frame();
        h.poll();
    }
    let before = sim.transactions();
    for _ in 0..800 {
        sim.frame();
        assert_eq!(h.take(pipe, &mut [0; PACKET]), None);
    }
    assert_eq!(sim.transactions() - before, 100);
}

#[test]
fn a_damaged_answer_is_asked_again_and_a_halt_is_told_once() {
    let sim = Sim::new();
    let mut h = up(&sim);
    let (id, pipe) = keyboard(&sim, &mut h);
    let mut b = [0; PACKET];
    let mut wait = |h: &mut Host| {
        for _ in 0..60 {
            sim.frame();
            h.poll();
            if let Some(r) = h.take(pipe, &mut b) {
                return Some(r.map(|_| b[0]));
            }
        }
        None
    };
    // two bad answers: the controller's own retries
    sim.with(id, |g| {
        g.mood.garbled = 2;
        g.says.push_back((1, std::vec![7]));
    });
    assert_eq!(wait(&mut h), Some(Ok(7)));
    // three: halted, told, and nothing lost once it is asked again
    sim.with(id, |g| {
        g.mood.garbled = 3;
        g.says.push_back((1, std::vec![8]));
    });
    assert_eq!(wait(&mut h), Some(Err(Fault::Garbled)));
    assert_eq!(wait(&mut h), None);
    h.restart(pipe, false);
    assert_eq!(wait(&mut h), Some(Ok(8)));
    // a refusal wants its halt cleared, which starts at DATA0 again
    sim.with(id, |g| {
        g.mood.stall_once = true;
        g.says.push_back((1, std::vec![9]));
    });
    assert_eq!(wait(&mut h), Some(Err(Fault::Stall)));
    run(&sim, &mut h, target(1), [2, 1, 0, 0, 0x81, 0, 0, 0], &[]).unwrap();
    h.restart(pipe, true);
    assert_eq!(wait(&mut h), Some(Ok(9)));
    sim.unplug(None);
    assert_eq!(wait(&mut h), Some(Err(Fault::NoAnswer)));
}

#[test]
fn a_head_the_controller_wrote_back_is_written_again() {
    let sim = Sim::new();
    let mut h = up(&sim);
    let (id, pipe) = keyboard(&sim, &mut h);
    sim.clobber_next();
    assert!(run(&sim, &mut h, target(1), GET_DEVICE, &[]).is_ok());
    sim.with(id, |g| {
        g.says = (0..30).map(|i| (1, std::vec![i])).collect()
    });
    let mut got = Vec::new();
    let mut b = [0; PACKET];
    for ms in 0..400 {
        sim.frame();
        h.poll();
        if ms % 50 == 20 {
            sim.clobber_next();
        }
        while let Some(r) = h.take(pipe, &mut b) {
            r.unwrap();
            got.push(b[0]);
        }
    }
    assert_eq!(got, (0..30).collect::<Vec<u8>>());
}

#[test]
fn pipes_come_and_go_under_traffic() {
    let sim = Sim::new();
    let mut h = up(&sim);
    let (id, pipe) = keyboard(&sim, &mut h);
    let mut seen = Vec::new();
    let mut b = [0; PACKET];
    let mut other = None;
    let mut seed = 1u32;
    let mut said = 0u8;
    for _ in 0..6000 {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        match seed >> 16 & 63 {
            0 => {
                let ep = Endpoint {
                    number: 2,
                    interval_ms: 1 << (seed >> 24 & 7),
                    ..KEYS
                };
                if other.is_none() {
                    other = h.open(ep);
                }
            }
            1 => {
                if let Some(p) = other.take() {
                    h.close(p);
                }
            }
            2..=5 => {
                sim.with(id, |g| g.says.push_back((1, std::vec![said])));
                said = said.wrapping_add(1);
            }
            _ => {}
        }
        sim.frame();
        h.poll();
        while let Some(r) = h.take(pipe, &mut b) {
            r.unwrap();
            seen.push(b[0]);
        }
    }
    assert!(seen.len() > 200);
    assert!(seen.windows(2).all(|w| w[1] == w[0].wrapping_add(1)));
}

#[test]
fn only_so_many_pipes_and_only_sane_ones() {
    let sim = Sim::new();
    let mut h = up(&sim);
    assert_eq!(h.open(Endpoint { packet: 0, ..KEYS }), None);
    assert_eq!(h.open(Endpoint { packet: 65, ..KEYS }), None);
    assert_eq!(h.open(Endpoint { number: 0, ..KEYS }), None);
    for i in 0..PIPES as u8 {
        assert_eq!(h.open(KEYS), Some(i));
    }
    assert_eq!(h.open(KEYS), None);
    h.close(3);
    assert_eq!(h.open(KEYS), Some(3));
    h.close(200);
    assert_eq!(h.take(200, &mut [0; PACKET]), None);
}

#[test]
fn stopped_it_is_in_reset_and_a_bus_error_shows() {
    let sim = Sim::new();
    let mut h = up(&sim);
    assert!(h.healthy());
    h.set_interrupts(true);
    assert_ne!(sim.peek(ohci::INT_ENABLE) & ohci::MIE, 0);
    keyboard(&sim, &mut h);
    assert_ne!(sim.peek(ohci::INT_STATUS) & ohci::WDH, 0);
    h.ack();
    assert_eq!(sim.peek(ohci::INT_STATUS), 0);
    sim.fail();
    assert!(!h.healthy());
    h.stop(&mut |_| {});
    assert_ne!(sim.peek(reg::UHCHR) & reg::FHR, 0);
    assert_eq!(sim.peek(reg::CONTROL), 0);
    assert!(h.start(&mut |_| {}) && h.healthy());
    reset(&sim, &mut h);
    assert!(run(&sim, &mut h, target(0), GET_DEVICE, &[]).is_ok());
}

#[test]
fn a_reset_line_that_never_lets_go_is_reported() {
    struct Dead;
    impl RegisterBus for Dead {
        fn read32(&mut self, _: usize) -> u32 {
            0xFFFF_FFFF
        }
        fn write32(&mut self, _: usize, _: u32) {}
    }
    let mut waited = 0;
    assert!(!Uhc::new(Dead, Sim::new(), 2).start(&mut |us| waited += us));
    assert!(waited < 20_000, "{waited} us");
}
