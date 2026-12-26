//! Films played whole on the X51v (ADR-0042), unattended: nothing here
//! needs an eye or an ear, every line is judged by a number.
//!
//! For each film packed in (`build.rs`; generated patterns only):
//!
//! - **every picture:** the film through the whole engine as fast as it
//!   goes, turned for the upright panel by the decoder, each picture's sum
//!   held against the one the PC worked out when the image was built;
//! - **played:** the video plane on the decoder's own frames, changed by
//!   the register load list, the mixer's sound (5 %) as the clock: how late
//!   each picture was, what the CPU spent on what, what was passed over;
//! - on the first film: **held up** (everything for 150 ms, then the
//!   pictures alone for 900 ms), **sought** in, and **upright and scaled**.
//!
//! `RP_FILM=widths` instead asks the display which widths it fetches right
//! (`widths.rs`).
//!
//! `RP_FILM=full` packs the films in; `RP_FILM=small` is the emulator's,
//! where the decoder's software twin draws (QEMU has no decoder).

#![cfg_attr(target_os = "none", no_std, no_main)]
#![forbid(unsafe_code)]

/// Printed once everything was reported.
pub const MARKER: &str = "RETROPANE-FILM-OK";

#[cfg(target_os = "none")]
mod image;

#[cfg(not(target_os = "none"))]
fn main() {}
