use super::*;
use std::cell::RefCell;
use std::collections::BTreeMap;

const TABLE: u32 = 0x10_0000;
const OVER: u32 = 0x7000_0000;
/// Where the raising thread's registers were kept, below its stack.
const KEPT: u32 = 0x7000;
/// `stmdb sp!, {r4, r11, lr}`, every function's first here.
const PUSH: u32 = 0xE92D_4810;

type Block = dyn Fn(&Fake, u32, u32) -> u32;

struct Fake {
    ram: RefCell<BTreeMap<u32, u32>>,
    caught: RefCell<Vec<Caught>>,
    /// Every block and function run: where, given what, its frame.
    ran: RefCell<Vec<(u32, u32, u32)>>,
    does: Box<Block>,
}

impl Site for Fake {
    fn word(&self, at: u32) -> Option<u32> {
        self.ram.borrow().get(&at).copied()
    }
    fn put(&self, at: u32, v: u32) {
        self.ram.borrow_mut().insert(at, v);
    }
    fn block(&self, f: u32, a: u32, frame: u32) -> u32 {
        self.ran.borrow_mut().push((f, a, frame));
        (self.does)(self, f, a)
    }
    fn call(&self, f: u32, a: [u32; 4]) -> u32 {
        self.ran.borrow_mut().push((f, a[0], a[1]));
        0
    }
    fn table(&self, pc: u32) -> Option<(u32, u32)> {
        (0x1000..0x4000).contains(&pc).then_some((TABLE, 3))
    }
    fn over(&self) -> u32 {
        OVER
    }
    fn caught(&self, f: &mut dyn FnMut(&mut Vec<Caught>)) {
        f(&mut self.caught.borrow_mut());
    }
}

impl Fake {
    /// Three functions, at 0x1000, 0x2000 and 0x3000, 64 instructions each;
    /// the first called the second, which stands at 0x2020.
    fn new(does: impl Fn(&Self, u32, u32) -> u32 + 'static) -> Self {
        let s = Self {
            ram: RefCell::default(),
            caught: RefCell::default(),
            ran: RefCell::default(),
            does: Box::new(does),
        };
        for (k, at) in (0..).zip([0x1000, 0x2000, 0x3000]) {
            s.words(TABLE + 8 * k, &[at, 1 | 64 << 8 | 1 << 30 | 1 << 31]);
            s.words(at - 8, &[0x9000, 0x10_1000 + at]);
            s.words(at, &[PUSH]);
        }
        // the first's frame, entered at 0x8000 from nowhere, the second's
        s.words(0x8000 - 12, &[1, 2, 0x5000]);
        s.words(0x8000 - 24, &[0x44, 0x8000 - 12, 0x1010]);
        s.stands(0x2020, 0x8000 - 24, 0);
        s
    }

    fn words(&self, at: u32, w: &[u32]) {
        for (k, &v) in (0..).zip(w) {
            self.put(at + 4 * k, v);
        }
    }

    fn name(&self, at: u32, s: &[u8; 4]) {
        self.words(at, &[0, 0, u32::from_le_bytes(*s), 0]);
    }

    fn stands(&self, pc: u32, sp: u32, lr: u32) {
        let mut r = [0; 16];
        (r[SP], r[LR], r[PC]) = (sp, lr, pc);
        self.words(KEPT, &r);
    }

    fn data(of: u32) -> u32 {
        0x10_1000 + of
    }

    fn now(&self, k: u32) -> u32 {
        self.word(KEPT + 4 * k).unwrap()
    }
}

#[test]
fn a_try_catches_after_the_finally_between_ran() {
    let s = Fake::new(|s, f, a| match f {
        // the filter reads which error it is, and where
        0x1080 => {
            let record = s.word(a).unwrap();
            assert_eq!(s.word(record), Some(0xC000_0005));
            assert_eq!(s.word(record + 12), Some(0x2020));
            assert_eq!(s.word(record + 24), Some(0x66));
            1
        }
        _ => 0,
    });
    s.words(Fake::data(0x1000), &[2, 0x1008, 0x1014, 0x1070, 0]);
    s.words(Fake::data(0x1000) + 20, &[0x1004, 0x1040, 0x1080, 0x1050]);
    s.words(Fake::data(0x2000), &[1, 0x2010, 0x2030, 0x2090, 0]);
    assert!(raised(&s, KEPT, 0xC000_0005, 0, &[0, 0x66]));
    let ran = s.ran.borrow().clone();
    assert_eq!(
        ran,
        [
            (0x1080, KEPT + POINTERS, 0x8000),
            (0x2090, 1, 0x8000 - 12),
            (0x1070, 1, 0x8000),
        ]
    );
    assert_eq!((s.now(15), s.now(13)), (0x1050, 0x8000 - 12));
    assert_eq!((s.now(4), s.now(11)), (0x44, 0x8000 - 12));
    assert_eq!(s.now(0), 0xC000_0005);
}

#[test]
fn a_filter_may_mend_it_or_pass_it_by() {
    let s = Fake::new(|s, f, a| {
        let context = s.word(a + 4).unwrap();
        s.put(context + 4 + 4 * 15, 0x2024);
        if f == 0x1080 { u32::MAX } else { 0 }
    });
    s.words(Fake::data(0x2000), &[1, 0x2010, 0x2030, 0x2080, 0x2050]);
    s.words(Fake::data(0x1000), &[1, 0x1008, 0x1040, 0x1080, 0x1050]);
    assert!(raised(&s, KEPT, 0xC000_0005, 0, &[]));
    assert_eq!((s.now(15), s.now(13)), (0x2024, 0x8000 - 24));
    // nothing round it: nobody's
    s.words(Fake::data(0x1000), &[0]);
    s.stands(0x2020, 0x8000 - 24, 0);
    assert!(!raised(&s, KEPT, 0xC000_0005, 0, &[]));
}

/// The first function has a `catch` by `marks` of the type "BASE" at -16,
/// round a call to the second, which has an object to end.
fn cpp(marks: u32, does: impl Fn(&Fake, u32, u32) -> u32 + 'static) -> Fake {
    let s = Fake::new(does);
    // states: how many, each its next and its end; the try; where which is
    let one = Fake::data(0x1000);
    s.words(one, &[0x1993_0520, 2, 0xA000, 1, 0xA100, 2, 0xA200]);
    s.words(0xA000, &[!0, 0, !0, 0]);
    s.words(0xA100, &[0, 0, 1, 1, 0xA300]);
    s.words(0xA200, &[0x1000, 0, 0x1030, !0]);
    s.words(0xA300, &[marks, 0xB000, 16u32.wrapping_neg(), 0, 0x3000]);
    let two = Fake::data(0x2000);
    s.words(two, &[0x1993_0520, 1, 0xA400, 0, 0, 1, 0xA500]);
    s.words(0xA400, &[!0, 0x2090]);
    s.words(0xA500, &[0x2000, 0]);
    // the `catch` is a function of its own, of the first's tables
    s.words(0x3000 - 4, &[one]);
    // what is thrown: "MORE", whose part 8 on is a "BASE"
    s.name(0xB000, b"BASE");
    s.name(0xB100, b"MORE");
    s.name(0xB200, b"BASE");
    s.words(0xC000, &[0, 0x9900, 0, 0xC100]);
    s.words(0xC100, &[2, 0xC200, 0xC300]);
    s.words(0xC200, &[0, 0xB100, 0, !0, 0, 16, 0]);
    s.words(0xC300, &[0, 0xB200, 8, !0, 0, 8, 0x9800]);
    s
}

const THROW: [u32; 3] = [0x1993_0520, 0x7F00, 0xC000];

#[test]
fn a_catch_has_the_part_it_asked_for_and_goes_on() {
    for (marks, given) in [(8, Some(0x7F08)), (0, None)] {
        let s = cpp(marks, |_, f, _| if f == 0x3000 { 0x1034 } else { 0 });
        assert!(raised(&s, KEPT, THROWN, 1, &THROW));
        let mut want = vec![(0x2090, 0, 0x8000 - 12)];
        if given.is_none() {
            // by value: copied by its own function
            want.push((0x9800, 0x8000 - 16, 0x7F08));
        }
        want.extend([(0x3000, 0, 0x8000), (0x9900, 0x7F00, 0)]);
        assert_eq!(*s.ran.borrow(), want);
        assert_eq!(s.word(0x8000 - 16).filter(|_| marks == 8), given);
        assert_eq!((s.now(15), s.now(13)), (0x1034, 0x8000 - 12));
        assert!(s.caught.borrow().is_empty());
    }
}

#[test]
fn another_type_is_not_caught() {
    let s = cpp(8, |_, _, _| 0);
    s.name(0xB200, b"ELSE");
    assert!(!raised(&s, KEPT, THROWN, 1, &THROW));
    // (and nothing was ended for it)
    assert!(s.ran.borrow().is_empty());
}

#[test]
fn a_catch_that_throws_again_is_caught_further_up() {
    // the `catch` throws on (`throw;`), from its own place on the stack
    let s = cpp(8, |s, f, _| {
        if f == 0x3000 {
            let sp = KEPT - 0x100;
            s.words(sp, &[0x44, 0x8000, OVER]);
            let mut r = [0; 16];
            (r[SP], r[PC]) = (sp, 0x3010);
            s.words(KEPT - 0x200, &r);
            assert!(!raised(s, KEPT - 0x200, THROWN, 1, &[0x1993_0520, 0, 0]));
            // with a second try round the first, and any type, it is
            s.words(0xA200, &[0x1000, 0, 0x1030, !0, 0x3000, 1]);
            s.put(Fake::data(0x1000) + 20, 3);
            s.put(Fake::data(0x1000) + 12, 2);
            s.words(0xA100 + 20, &[0, 1, 1, 1, 0xA340]);
            s.words(0xA340, &[0x40, 0, 0, 0, 0x3040]);
            assert!(raised(s, KEPT - 0x200, THROWN, 1, &[0x1993_0520, 0, 0]));
            let now = |k: u32| s.word(KEPT - 0x200 + 4 * k).unwrap();
            // on from the function itself, not from the `catch`
            assert_eq!((now(15), now(13)), (0x1038, 0x8000 - 12));
            assert_eq!(s.ran.borrow().last(), Some(&(0x9900, 0x7F00, 0)));
        }
        if f == 0x3040 { 0x1038 } else { 0x1034 }
    });
    assert!(raised(&s, KEPT, THROWN, 1, &THROW));
}
