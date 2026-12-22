use super::*;

const N: usize = 256;
/// The shell's pages in the tests: the first 64 frames.
const SHELL: usize = 64;

struct Mem(Vec<[u8; PAGE]>);

impl Pages for Mem {
    fn page(&mut self, f: usize) -> &mut [u8; PAGE] {
        &mut self.0[f]
    }
}

/// A machine: every frame the allocator's, the shell's first `SHELL` held
/// (as the kernel holds them while the shell runs).
fn machine() -> (Box<Frames<N>>, Mem) {
    let mut frames = Box::new(Frames::<N>::new());
    assert!(frames.add_range(0, N).is_ok());
    for p in 0..SHELL {
        assert!(frames.take(p));
    }
    (frames, Mem(vec![[0; PAGE]; N]))
}

/// Shell pages of every kind: zeros, text (packs), noise (doesn't), a page
/// that is zeros but its last byte.
fn fill(mem: &mut Mem) {
    let mut x = 0x1234_5678u32;
    for (p, page) in mem.0[..SHELL].iter_mut().enumerate() {
        match p % 4 {
            0 => {}
            1 => {
                for (k, b) in page.iter_mut().enumerate() {
                    *b = b"the shell's settings and pictures "[k % 34];
                }
            }
            2 => {
                for b in page.iter_mut() {
                    x ^= x << 13;
                    x ^= x >> 17;
                    x ^= x << 5;
                    *b = x as u8;
                }
            }
            _ => page[PAGE - 1] = 0xA5,
        }
    }
}

fn parts<'a>(
    frames: &'a mut Frames<N>,
    mem: &'a mut Mem,
    store: &'a mut ZPool,
    work: &'a mut Work,
) -> Parts<'a, N, Mem> {
    Parts {
        frames,
        mem,
        store,
        work,
    }
}

#[test]
fn a_frozen_shell_comes_back_byte_for_byte_and_every_frame_with_it() {
    let (mut frames, mut mem) = machine();
    fill(&mut mem);
    let before: Vec<_> = mem.0[..SHELL].to_vec();
    let free0 = frames.free_frames();
    let (mut store, mut work) = (ZPool::new(), Box::new(Work::new()));
    let mut table = vec![0u32; SHELL];
    let f = freeze(
        0,
        &mut table,
        &|_| false,
        &mut parts(&mut frames, &mut mem, &mut store, &mut work),
    )
    .unwrap();
    assert_eq!((f.pages, f.zero, f.whole), (SHELL, SHELL / 4, SHELL / 4));
    // The text pages pack into a few store frames, the noise is whole.
    assert!(f.store_frames > 0 && f.store_frames < SHELL / 8, "{f:?}");
    // The shell's pages are the game's now, less what the frozen ones cost.
    assert_eq!(frames.free_frames(), free0 + SHELL - f.frames());
    // The game writes over every one of them.
    for (p, page) in mem.0[..SHELL].iter_mut().enumerate() {
        assert!(frames.is_free(p));
        page.fill(0xEE);
    }
    thaw(
        0,
        &table,
        &|_| false,
        &mut parts(&mut frames, &mut mem, &mut store, &mut work),
    )
    .unwrap();
    assert!(
        mem.0[..SHELL] == before[..],
        "the shell's bytes as they were"
    );
    assert_eq!(frames.free_frames(), free0, "every frame back");
    assert_eq!(store.stats(), (0, 0, 0), "the store empty");
    for p in 0..SHELL {
        assert!(!frames.is_free(p), "page {p} held again");
    }
    // And again: a second game from the same state.
    let f2 = freeze(
        0,
        &mut table,
        &|_| false,
        &mut parts(&mut frames, &mut mem, &mut store, &mut work),
    )
    .unwrap();
    assert_eq!(f2.pages, SHELL);
    thaw(
        0,
        &table,
        &|_| false,
        &mut parts(&mut frames, &mut mem, &mut store, &mut work),
    )
    .unwrap();
    assert!(mem.0[..SHELL] == before[..]);
}

#[test]
fn zeros_cost_nothing() {
    let (mut frames, mut mem) = machine();
    let free0 = frames.free_frames();
    let (mut store, mut work) = (ZPool::new(), Box::new(Work::new()));
    let mut table = vec![7u32; SHELL];
    let f = freeze(
        0,
        &mut table,
        &|_| false,
        &mut parts(&mut frames, &mut mem, &mut store, &mut work),
    )
    .unwrap();
    assert_eq!((f.zero, f.frames()), (SHELL, 0));
    assert!(table.iter().all(|&e| e == ZERO));
    assert_eq!(frames.free_frames(), free0 + SHELL);
}

#[test]
fn out_of_memory_leaves_the_shell_as_it_was() {
    let (mut frames, mut mem) = machine();
    fill(&mut mem);
    // Only 4 frames free: the noise pages alone need 16.
    for f in SHELL..N - 4 {
        assert!(frames.take(f));
    }
    let free0 = frames.free_frames();
    let before: Vec<_> = mem.0[..SHELL].to_vec();
    let (mut store, mut work) = (ZPool::new(), Box::new(Work::new()));
    let mut table = vec![0u32; SHELL];
    let r = freeze(
        0,
        &mut table,
        &|_| false,
        &mut parts(&mut frames, &mut mem, &mut store, &mut work),
    );
    assert_eq!(r, Err(Error::NoMemory));
    assert_eq!(frames.free_frames(), free0, "nothing leaked");
    assert_eq!(store.stats(), (0, 0, 0));
    assert!(mem.0[..SHELL] == before[..]);
    for p in 0..SHELL {
        assert!(!frames.is_free(p), "page {p} still the shell's");
    }
}

#[test]
fn a_page_still_held_refuses_the_thaw_with_nothing_changed() {
    let (mut frames, mut mem) = machine();
    fill(&mut mem);
    let before: Vec<_> = mem.0[..SHELL].to_vec();
    let (mut store, mut work) = (ZPool::new(), Box::new(Work::new()));
    let mut table = vec![0u32; SHELL];
    freeze(
        0,
        &mut table,
        &|_| false,
        &mut parts(&mut frames, &mut mem, &mut store, &mut work),
    )
    .unwrap();
    // A kernel allocation kept the 40th page past the game's end.
    assert!(frames.take(40));
    let free0 = frames.free_frames();
    let stats = store.stats();
    let r = thaw(
        0,
        &table,
        &|_| false,
        &mut parts(&mut frames, &mut mem, &mut store, &mut work),
    );
    assert_eq!(r, Err(Error::Held(40)));
    assert_eq!(
        (frames.free_frames(), store.stats()),
        (free0, stats),
        "nothing changed"
    );
    // Freed, the thaw goes through.
    FrameAlloc::free(&mut *frames, 40);
    thaw(
        0,
        &table,
        &|_| false,
        &mut parts(&mut frames, &mut mem, &mut store, &mut work),
    )
    .unwrap();
    assert!(mem.0[..SHELL] == before[..]);
}

#[test]
fn a_damaged_page_is_named_and_zeroed_the_rest_come_back() {
    let (mut frames, mut mem) = machine();
    fill(&mut mem);
    let before: Vec<_> = mem.0[..SHELL].to_vec();
    let (mut store, mut work) = (ZPool::new(), Box::new(Work::new()));
    let mut table = vec![0u32; SHELL];
    freeze(
        0,
        &mut table,
        &|_| false,
        &mut parts(&mut frames, &mut mem, &mut store, &mut work),
    )
    .unwrap();
    // Page 5 (text) is compressed: its stored bytes overwritten.
    let e = table[5];
    assert!(e != ZERO && e & WHOLE == 0);
    // Its own bytes only (the store's header and the other objects kept):
    // every token's lengths at their largest, which run past the page.
    let f = (e >> 16) as usize;
    let base = mem.0[f].as_ptr() as usize;
    let (at, len) = {
        let s = store.get(&mut mem, Handle::from_raw(e));
        (s.as_ptr() as usize - base, s.len())
    };
    mem.0[f][at..at + len].fill(0xFF);
    let r = thaw(
        0,
        &table,
        &|_| false,
        &mut parts(&mut frames, &mut mem, &mut store, &mut work),
    );
    assert_eq!(r, Err(Error::Damaged(5)));
    assert!(mem.0[5].iter().all(|&b| b == 0));
    for p in (0..SHELL).filter(|&p| p != 5) {
        assert!(mem.0[p] == before[p], "page {p}");
    }
}

#[test]
fn pages_lent_back_are_passed_over_both_ways() {
    // os-slim R3: pages 4..8 of the shell's RAM were lent back to the
    // kernel (free frames, not the shell's): the freeze neither stores nor
    // frees them, the thaw neither takes nor fills them.
    let (mut frames, mut mem) = machine();
    fill(&mut mem);
    let lent = |p: usize| (4..8).contains(&p);
    for (p, page) in mem.0.iter_mut().enumerate().take(8).skip(4) {
        assert!(frames.free(p).is_ok());
        page.fill(0x55);
    }
    let before: Vec<_> = mem.0[..SHELL].to_vec();
    let free0 = frames.free_frames();
    let (mut store, mut work) = (ZPool::new(), Box::new(Work::new()));
    let mut table = vec![0u32; SHELL];
    let f = freeze(
        0,
        &mut table,
        &lent,
        &mut parts(&mut frames, &mut mem, &mut store, &mut work),
    )
    .unwrap();
    assert!(table[4..8].iter().all(|&e| e == ZERO));
    assert_eq!(frames.free_frames(), free0 + SHELL - 4 - f.frames());
    thaw(
        0,
        &table,
        &lent,
        &mut parts(&mut frames, &mut mem, &mut store, &mut work),
    )
    .unwrap();
    for p in (0..SHELL).filter(|p| !lent(*p)) {
        assert!(mem.0[p] == before[p], "page {p} as it was");
        assert!(!frames.is_free(p), "page {p} held again");
    }
    for p in 4..8 {
        assert!(frames.is_free(p), "page {p} left free, not taken");
    }
    assert_eq!(frames.free_frames(), free0);
    assert_eq!(store.stats(), (0, 0, 0), "the store empty");
}
