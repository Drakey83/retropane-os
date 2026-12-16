//! What a connection takes of the heap: the X51v gives TLS one fixed piece
//! of RAM (shell/today's ostls.rs), so the most ever held is held here to
//! a number below it, a server that sends what it likes included.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Duration;

use rp_tls::client::{Bufs, Client, OUT, RECORD, ROOTS, config};

struct Counting;
static NOW: AtomicUsize = AtomicUsize::new(0);
static MOST: AtomicUsize = AtomicUsize::new(0);
/// The largest alignment asked for.
static ALIGN: AtomicUsize = AtomicUsize::new(0);

// SAFETY: every call is the system allocator's own, counted.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        ALIGN.fetch_max(l.align(), Relaxed);
        MOST.fetch_max(NOW.fetch_add(l.size() + 8, Relaxed) + l.size() + 8, Relaxed);
        // SAFETY: the caller's own promise.
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        NOW.fetch_sub(l.size() + 8, Relaxed);
        // SAFETY: the caller's own promise.
        unsafe { System.dealloc(p, l) }
    }
}

#[global_allocator]
static A: Counting = Counting;

/// The X51v's piece (shell/today's ostls.rs `HEAP`) past the connection's
/// own arrays, less a quarter for what first fit leaves between blocks.
const ROOM: usize = (104 * 1024 - 2 * RECORD - OUT) * 3 / 4;

#[derive(Debug)]
struct Fixed;
impl rustls::crypto::SecureRandom for Fixed {
    fn fill(&self, b: &mut [u8]) -> Result<(), rustls::crypto::GetRandomFailed> {
        b.fill(7);
        Ok(())
    }
}
impl rustls::time_provider::TimeProvider for Fixed {
    fn current_time(&self) -> Option<rustls::pki_types::UnixTime> {
        Some(rustls::pki_types::UnixTime::since_unix_epoch(
            Duration::from_secs(1_765_800_000),
        ))
    }
}

#[test]
fn whatever_a_server_sends_the_heap_held_stays_in_its_piece() {
    let mut b = Box::new(Bufs::new());
    let base = NOW.load(Relaxed);
    ALIGN.store(0, Relaxed);
    let c = config(&Fixed, Arc::new(Fixed), &ROOTS).unwrap();
    let held = NOW.load(Relaxed) - base;
    let mut seed = 0x1234_5678u32;
    let mut rnd = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    let mut worst = 0;
    for round in 0..400 {
        MOST.store(NOW.load(Relaxed), Relaxed);
        let mut t = Client::new(c.clone(), "hub.example.ts.net", &mut b).unwrap();
        let n = t.to_send().len();
        t.sent(n);
        // records of every kind and length, their first bytes a handshake's
        for _ in 0..40 {
            let len = (rnd() as usize % 16_640).max(4);
            let kind = [20, 21, 22, 22, 22, 23][rnd() as usize % 6];
            let mut rec = vec![kind, 3, 3, (len >> 8) as u8, len as u8];
            let body: Vec<u8> = (0..len).map(|_| rnd() as u8).collect();
            rec.extend_from_slice(&body);
            if round % 2 == 0 {
                let m = rnd() as usize % 60_000;
                rec[5..9].copy_from_slice(&[2, (m >> 16) as u8, (m >> 8) as u8, m as u8]);
            }
            let mut at = 0;
            let mut over = false;
            while at < rec.len() && !over {
                let room = t.room();
                let k = room.len().min(rec.len() - at).min(1_460);
                room[..k].copy_from_slice(&rec[at..at + k]);
                at += k;
                over = k == 0 || t.received(k).is_err();
            }
            if over {
                break;
            }
        }
        drop(t);
        worst = worst.max(MOST.load(Relaxed) - base);
    }
    println!(
        "the settings {held} B, the most {worst} B, aligned to {}",
        ALIGN.load(Relaxed)
    );
    assert!(worst < ROOM, "{worst} B held of {ROOM}");
}
