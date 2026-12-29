//! The port layer: what a game written in C calls for files, sound, input and the screen
//! ([half-life-readiness.md](../../../docs/design/half-life-readiness.md), lines 4 and 5): the files ([`files`]), the
//! clock ([`clock`]), sound ([`sound`]), input ([`input`]), the screen through the 2700G ([`gfx`]), a big program's
//! libraries ([`module`], ADR-0039), the names of the folders it has looked into ([`names`]), a program's progress for
//! a test runner's screen ([`progress`]) and what answers a C program's library calls over them ([`sys`]).
//!
//! Iterate, don't imitate (rule 0). Windows Mobile gives a C program
//! `CreateFile` over a kernel file cache; Linux and every console port give
//! it POSIX files, most often through SDL; both pay for a general cache in
//! RAM the X51v does not have to spare. Ours is a table of handles straight
//! over the card's own FAT or exFAT code (`rp_fat`'s node layer, proven on
//! the X51v's cards): a read goes to the card in the runs the card is
//! fastest at, the C library's own buffer is the only one, and a game's big
//! files are read once into place. A file written is kept whole in the
//! game's room and put on the card when it is closed, named only once every
//! byte is there (the node layer's rule: a power cut leaves the old file or
//! the new one, never half a save).

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

pub mod behind;
pub mod bench;
pub mod beside;
pub mod clock;
pub mod files;
// (the 2700G's frame words and their check: the old programs' runner, a
// layer below the ports, reads them too)
pub use rp_hal_cabi::gfx;
pub mod headset;
pub mod input;
pub mod left;
pub mod module;
pub mod names;
pub mod progress;
pub mod recent;
pub mod sound;
pub mod sys;
pub mod tape;

#[cfg(test)]
mod tests {
    /// R340's class guard: every read of the 3D core's status in the
    /// runner's 2700G code goes through its timed read (`status`), so no
    /// wait can take a word the bus time-out made up for an answer, and
    /// none waits on a chip that stopped answering.
    #[test]
    fn every_status_read_in_the_runner_is_timed() {
        for (name, text) in [
            ("gfx.rs", include_str!("../../runner/src/gfx.rs")),
            (
                "gfx/chain.rs",
                include_str!("../../runner/src/gfx/chain.rs"),
            ),
            (
                "gfx/probe4f.rs",
                include_str!("../../runner/src/gfx/probe4f.rs"),
            ),
        ] {
            let direct = text.matches("reg::STATUS)").count();
            let allowed = usize::from(name == "gfx.rs");
            assert_eq!(
                direct, allowed,
                "{name}: a status read outside the timed `status` (R340)"
            );
        }
    }
}
