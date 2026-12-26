//! TLS as its own program (os-slim F6, docs/research/os-slim-2026-12-21.md):
//! a PE user image the shell loads when a station first asks for
//! `https://` and lets go after a minute with none. Its opening makes its
//! mail; each call is one pass of the connection asked for
//! (`rp_tls::call::Program::pass`), each touch of the relay a request the
//! shell's TLS worker answers. Its heap is its own `.bss`, so a hostile
//! server can take no more than it, and none of the OS's. On the PC this
//! is an empty program: the tests drive the same library in place.

#![cfg_attr(target_os = "none", no_std, no_main)]
#![forbid(unsafe_code)]

#[cfg(target_os = "none")]
mod program {
    extern crate alloc;
    // its unaligned helpers linked in (nothing named from it)
    use rp_hal_mem as _;

    use alloc::sync::Arc;
    use core::cell::RefCell;

    use rp_crypto::drbg::Generator;
    use rp_hal_user::app::{AppArena, AppCell, AppSlot, ask};
    use rp_tls::call::{AskedTime, Mail, OPENING_WORDS, Program, mail};

    /// The heap: 104 KB, the most a hostile server makes a connection hold
    /// measured under it (lib/tls tests/heap.rs), the client's settings
    /// with it.
    #[global_allocator]
    static ARENA: AppArena<{ 104 * 1024 / 8 }> = AppArena::new();
    static MAIL: AppSlot<RefCell<Mail>> = AppSlot::new();
    static PROGRAM: AppCell<Option<Program>> = AppCell::new(None);
    /// The connection's generator, from the seed the station drew for it.
    static RNG: AppCell<Option<Generator>> = AppCell::new(None);

    #[derive(Debug)]
    struct Random;

    impl rp_tls::SecureRandom for Random {
        fn fill(&self, b: &mut [u8]) -> Result<(), rp_tls::GetRandomFailed> {
            RNG.with(|g| g.as_mut().map(|g| g.fill(b)))
                .flatten()
                .ok_or(rp_tls::GetRandomFailed)
        }
    }

    static RANDOM: Random = Random;

    fn seeded(s: [u8; 32]) {
        let _ = RNG.with(|g| *g = Some(Generator::new(s)));
    }

    fn asked(op: u32, a: u32, b: u32, c: u32) -> u32 {
        ask(op, a, b, c)
    }

    /// The shell's opening: the mail made and its address handed back,
    /// unless the shell was built with another mail.
    fn open(o: &mut [u32; OPENING_WORDS]) {
        if o[0] != mail::LEN as u32 {
            return;
        }
        let Some(m) = MAIL.put_with(|| RefCell::new([0; mail::LEN])) else {
            return;
        };
        let m: &'static RefCell<Mail> = m;
        let time = Arc::new(AskedTime(asked));
        let p = Program::new(m, asked, &RANDOM, time, &rp_tls::client::ROOTS, seeded);
        if PROGRAM.with(|s| *s = Some(p)).is_some() {
            // (exposed: the shell reaches the mail by this address)
            o[2] = m.as_ptr().expose_provenance() as u32;
        }
    }

    /// One pass (the record is the opening's, unused here).
    fn pass(_: &mut [u32; OPENING_WORDS]) {
        let _ = PROGRAM.with(|p| p.as_mut().map(|p| p.pass(|| ARENA.held().1)));
    }

    rp_hal_user::app_entry!([u32; OPENING_WORDS], open, [u32; OPENING_WORDS], pass);
}

#[cfg(not(target_os = "none"))]
fn main() {}
