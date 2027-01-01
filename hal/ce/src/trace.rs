//! What a program asked for just before it ended, for the emulator's log
//! only ([`TRACING`]): the last calls of each thread, with what they were
//! given and what they answered. A program that gives up says so here, and
//! whichever function told it to is named; nothing is to be guessed.
//!
//! Rule 0. The usual way is a debugger, or a log line a call, which is slow
//! and drowns the run's own. Here each import points at a small door that
//! notes the call in a ring and goes on; the ring is written once, at the
//! end, and twice as it goes, for a program that never ends. Not on the X51v: there no door is made, and none of this is linked.

use core::cell::UnsafeCell;

use rp_hal_user::{LOG_MOST, log};

use crate::threads::{PLACES, Shared, place};

/// Whether doors are made: in a build for the emulator, by hand, and in one
/// for the X51v of a game that stops there alone (`RP_CE_TELL`, never a
/// kit's).
pub const TRACING: bool = MODEL || option_env!("RP_CE_TELL").is_some();
const MODEL: bool = option_env!("RP_CE_MODEL").is_some();

/// The calls kept.
const KEPT: usize = 128;
/// How deep a thread's calls may lie in one another (a window function
/// calls on) and still have their answers noted.
const DEEP: usize = 24;

#[derive(Clone, Copy)]
struct Call {
    name: &'static [u8],
    given: [u32; 4],
    /// The words its first argument is, for one that asks by a name.
    text: [u8; 64],
    from: u32,
    answer: Option<u32>,
    times: u32,
    place: u8,
}

const NO_CALL: Call = Call {
    name: b"",
    given: [0; 4],
    text: [0; 64],
    from: 0,
    answer: None,
    times: 0,
    place: 0,
};

struct Ring {
    calls: [Call; KEPT],
    /// Those ever begun.
    n: usize,
    /// Each thread's calls not answered yet: where they go back to, the
    /// stack then, and which call.
    open: [([(u32, u32, usize); DEEP], usize); PLACES],
}

static RING: Shared<Ring> = Shared::new(Ring {
    calls: [NO_CALL; KEPT],
    n: 0,
    open: [([(0, 0, 0); DEEP], 0); PLACES],
});

/// What a door is made of; it lies wherever its owner leaves it, for good.
#[repr(C)]
pub struct Door {
    code: [u32; 3],
    traced: u32,
    real: u32,
    back: u32,
    name: &'static [u8],
}

/// A door to the function at `real`. `back`: its answer is noted too (not
/// for one that comes back twice, or never).
#[must_use]
pub fn door(real: u32, name: &'static [u8], back: bool) -> Door {
    Door {
        code: [
            0xE92D_500F, // push {r0-r3, r12, lr}
            0xE28F_E000, // add lr, pc, #0: the word `traced`
            0xE59E_F000, // ldr pc, [lr]
        ],
        traced: rp_ce_traced as *const () as usize as u32,
        real,
        back: back.into(),
        name,
    }
}

core::arch::global_asm!(
    r#"
    .section .text.rp_ce_traced, "ax"
    .arm
    .balign 4
    .global rp_ce_traced
    .type   rp_ce_traced, %function
rp_ce_traced:                   @ lr: the door's fourth word
    mov     r0, lr
    mov     r1, sp
    str     r4, [sp, #-4]!
    mov     r4, sp
    bic     sp, sp, #7
    bl      rp_ce_trace_in
    mov     sp, r4
    ldr     r4, [sp], #4
    str     r0, [sp, #16]
    pop     {{r0-r3, r12, lr}}
    bx      r12
    .global rp_ce_traced_back
    .type   rp_ce_traced_back, %function
rp_ce_traced_back:
    push    {{r0-r3}}
    mov     r1, sp
    str     r4, [sp, #-4]!
    mov     r4, sp
    bic     sp, sp, #7
    bl      rp_ce_trace_out
    mov     sp, r4
    ldr     r4, [sp], #4
    mov     r12, r0
    pop     {{r0-r3}}
    bx      r12
    "#
);

unsafe extern "C" {
    fn rp_ce_traced();
    fn rp_ce_traced_back();
}

/// The words at the first argument (the second, for a key's or a
/// function's) of a call that asks by a name; the program's own string, which
/// the call itself is about to read.
fn words(name: &[u8], first: u32, second: u32) -> [u8; 64] {
    const WIDE: [&[u8]; 9] = [
        b"CreateFile",
        b"FindFirst",
        b"LoadLib",
        b"_wfopen",
        b"GetFileAttr",
        b"CreateDir",
        b"DeleteFile",
        b"GetModuleHandle",
        b"OutputDebug",
    ];
    let mut to = [0; 64];
    let is = |n: &&[u8]| name.starts_with(n);
    let second_too: [&[u8]; 3] = [b"RegOpen", b"GetProcAddressW", b"MessageBox"];
    let (at, wide) = if WIDE.iter().any(|n| is(&n)) {
        (first, 2)
    } else if second_too.iter().any(|n| is(&n)) {
        (second, 2)
    } else if name == b"fopen" {
        (first, 1)
    } else {
        return to;
    };
    // (a number for a name, none, or what no program can read: the call
    // itself is to answer that, not its record)
    // (nor a handle: `CreateFileMappingW` is given a file's, not its name)
    if at >> 16 == 0 || at >= 0x8000_0000 || at >> 24 == HANDLES {
        return to;
    }
    for (i, t) in to[..63].iter_mut().enumerate() {
        // SAFETY: as documented, a string of the program's, which ends.
        let c = unsafe { ((at as usize + i * wide) as *const u8).read() };
        if c == 0 {
            break;
        }
        *t = if (0x20..0x7F).contains(&c) { c } else { b'?' };
    }
    to
}

/// The top byte of every file's handle, where no program's memory is.
const HANDLES: u32 = 0x41;

/// A door is gone through: the real function's address.
///
/// # Safety
/// `door` is one's fourth word, `saved` the six registers it pushed.
#[unsafe(no_mangle)]
unsafe extern "C" fn rp_ce_trace_in(door: *const u32, saved: *mut [u32; 6]) -> u32 {
    // SAFETY: the caller's; a door is whole and never changes.
    let door = unsafe {
        &*door
            .byte_sub(core::mem::offset_of!(Door, traced))
            .cast::<Door>()
    };
    // SAFETY: the caller's; nothing else has the stack below the call.
    let saved = unsafe { &mut *saved };
    so_far();
    // (the whole heap walked a call: on the X51v the game would crawl)
    if MODEL {
        heap_whole(door.name, saved[5]);
    }
    let me = place();
    let sp = core::ptr::from_mut(saved) as usize as u32 + 24;
    let text = words(door.name, saved[0], saved[1]);
    let (given, from) = ([saved[0], saved[1], saved[2], saved[3]], saved[5]);
    RING.with(|r| {
        let last = r.n.checked_sub(1).map(|k| &mut r.calls[k % KEPT]);
        let k = match last {
            // (one asked over and over from one place is one line)
            Some(c)
                if c.from == from
                    && c.place == me as u8
                    && c.name == door.name
                    && c.text == text =>
            {
                c.times += 1;
                c.given = given;
                r.n - 1
            }
            _ => {
                r.calls[r.n % KEPT] = Call {
                    name: door.name,
                    given,
                    text,
                    from,
                    answer: None,
                    times: 1,
                    place: me as u8,
                };
                r.n += 1;
                r.n - 1
            }
        };
        let (open, n) = &mut r.open[me];
        if door.back != 0 && *n < DEEP {
            open[*n] = (from, sp, k);
            *n += 1;
            saved[5] = rp_ce_traced_back as *const () as usize as u32;
        }
    });
    door.real
}

/// A noted call comes back: where to.
///
/// # Safety
/// `saved` is the four registers `rp_ce_traced_back` pushed.
#[unsafe(no_mangle)]
unsafe extern "C" fn rp_ce_trace_out(_: u32, saved: *const [u32; 4]) -> u32 {
    let sp = saved as usize as u32 + 16;
    // SAFETY: the caller's.
    let answer = unsafe { (*saved)[0] };
    let me = place();
    RING.with(|r| {
        let (open, n) = &mut r.open[me];
        // (a jump out of a window function left some behind)
        while *n > 1 && open[*n - 1].1 < sp {
            *n -= 1;
        }
        *n = n.saturating_sub(1);
        let (to, _, k) = open[*n];
        if r.n - k <= KEPT {
            r.calls[k % KEPT].answer = Some(answer);
        }
        to
    })
}

/// Says so once if the program wrote past a block of its heap: which block,
/// and before which call it was seen.
fn heap_whole(name: &[u8], from: u32) {
    static SAID: Shared<(bool, u32)> = Shared::new((false, 0));
    // (the same call over and over isn't walked for each time)
    if SAID.with(|s| s.0 || core::mem::replace(&mut s.1, from) == from) {
        return;
    }
    let Some((at, len)) = crate::calls::spoiled() else {
        return;
    };
    SAID.with(|s| s.0 = true);
    log(b"ce: the heap: written past the block at ");
    log(&hex(at));
    log(b" of bytes ");
    log(&hex(len));
    log(b", seen before ");
    log(name);
    log(b" from ");
    log(&hex(from));
    log(b"\n");
    // (its last words, and what lies behind)
    let end = at + len;
    for k in 0..16 {
        // SAFETY: the heap's own words, which stay mapped.
        let v = unsafe { ((end - 32 + 4 * k) as usize as *const u32).read_volatile() };
        log(&hex(v));
        log(if k == 7 { b" | " } else { b" " });
    }
    log(b"\n");
}

/// The ring into the log 25 and 50 seconds after the first call.
fn so_far() {
    const AFTER: u64 = 25 * crate::HZ as u64;
    static NEXT: Shared<(u32, u64, u32)> = Shared::new((0, 0, 0));
    let due = NEXT.with(|(calls, at, told)| {
        *calls = calls.wrapping_add(1);
        if *calls % 32 != 1 || *told == 2 {
            return false;
        }
        let now = crate::ticks();
        if *at == 0 {
            *at = now + AFTER;
        }
        let due = now >= *at;
        if due {
            *at = now + AFTER;
            *told += 1;
        }
        due
    });
    if due {
        written(None);
    }
}

/// The ring into the log, oldest first; then the end's `code`.
pub fn told(code: u32) {
    written(Some(code));
}

fn written(code: Option<u32>) {
    static LINE: Shared<UnsafeCell<[u8; LOG_MOST as usize]>> =
        Shared::new(UnsafeCell::new([0; LOG_MOST as usize]));
    LINE.with(|line| {
        let line = line.get_mut();
        let n = RING.with(|r| r.n);
        for k in n.saturating_sub(KEPT)..n {
            let c = RING.with(|r| r.calls[k % KEPT]);
            let mut at = 0;
            let mut put = |b: &[u8]| {
                for &b in b {
                    if at + 1 < line.len() {
                        line[at] = b;
                        at += 1;
                    }
                }
            };
            put(b"ce: call: t");
            put(&[b'0' + c.place]);
            put(b" ");
            put(&hex(c.from));
            put(b" ");
            put(c.name);
            for g in c.given {
                put(b" ");
                put(&hex(g));
            }
            if c.text[0] != 0 {
                put(b" \"");
                put(c.text.split(|&b| b == 0).next().unwrap_or(b""));
                put(b"\"");
            }
            match c.answer {
                Some(a) => {
                    put(b" = ");
                    put(&hex(a));
                }
                None => put(b" (no answer yet)"),
            }
            if c.times > 1 {
                put(b" times ");
                put(&hex(c.times));
            }
            put(b"\n");
            log(&line[..at]);
        }
        let Some(code) = code else {
            log(b"ce: call: so far; it goes on\n");
            return;
        };
        line[..14].copy_from_slice(b"ce: ends with ");
        line[14..22].copy_from_slice(&hex(code));
        line[22] = b'\n';
        log(&line[..23]);
    });
}

/// Where our own code was called from, for a fault of ours: the words on this
/// thread's stack that point into it, the nearest first. Which functions
/// they are the build's own file says.
#[inline(never)]
pub fn stack_said() {
    const OURS: core::ops::Range<u32> = 0x7800_0000..0x7810_0000;
    let near = 0u32;
    let from = core::ptr::from_ref(&near) as usize as u32;
    let mut line = [b' '; 9];
    log(b"ce: from");
    let mut left = 40;
    // (a stack's last page is whole: no further than its end)
    for at in (from..(from | 0x3FFF) & !3).step_by(4) {
        // SAFETY: this thread's own stack, above where it stands.
        let v = unsafe { (at as usize as *const u32).read_volatile() };
        if OURS.contains(&v) && left > 0 {
            left -= 1;
            line[1..].copy_from_slice(&hex(v));
            log(&line);
        }
    }
    log(b"\n");
}

fn hex(n: u32) -> [u8; 8] {
    core::array::from_fn(|i| b"0123456789abcdef"[(n >> (28 - 4 * i)) as usize & 15])
}
