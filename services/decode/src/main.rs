//! The music decoders as their own program (os-slim F5,
//! docs/research/os-slim-2026-12-21.md): a PE user image the player loads
//! when a song starts and lets go when the queue ends. Its opening makes
//! every decoder and their 128 KB work block in its own `.bss` and hands
//! the shell its call area; each call decodes the bytes the shell copied
//! into the area, its answer left there as words for the shell to check
//! and the samples for it to copy back (`rp_decode_call::put`, `take`).
//! On the PC this is an empty program: the player calls the same library
//! in place.

#![cfg_attr(target_os = "none", no_std, no_main)]
#![forbid(unsafe_code)]

#[cfg(target_os = "none")]
mod program {
    use rp_decode_call::{Opening, Program};
    use rp_hal_user::app::AppSlot;

    /// The decoders and the call area, made in place by the opening (never
    /// on the stack: the work block alone is 128 KB). The stack its calls
    /// run on is the shell's to give: the pages after the program's own.
    static PROGRAM: AppSlot<Program> = AppSlot::new();

    /// The shell's opening: the decoders made and the program's address
    /// handed back, unless the shell was built with other shapes.
    fn open(o: &mut Opening) {
        if !o.fits() {
            return;
        }
        if let Some(p) = PROGRAM.put_in(Program::make) {
            // (exposed: the shell reaches the area by this address)
            o.program = core::ptr::from_mut(p).expose_provenance() as u32;
        }
    }

    rp_hal_user::app_entry!(Opening, open, Program, Program::answer);
}

#[cfg(not(target_os = "none"))]
fn main() {}
