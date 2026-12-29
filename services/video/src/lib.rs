//! Video playback (ADR-0025): a film's file read ahead ([`clip`]), its
//! pictures parsed by the CPU and drawn by the 2700G's decoder
//! ([`draw`]).
//!
//! Pure: the file, the decoder's registers and the clock come from the
//! caller, so the whole of it runs in the host tests with the decoder's
//! software twin (`rp_drv_mved::twin`). [`play`] is the engine
//! (ADR-0042); [`ahead`] its reading and [`sound`] its samples.

#![cfg_attr(target_os = "none", no_std)]
#![forbid(unsafe_code)]
#![cfg_attr(target_os = "none", feature(optimize_attribute))]

pub mod ahead;
mod apart;
pub mod call;
pub mod clip;
pub mod draw;
pub mod feed;
pub mod parse;
pub mod play;
pub mod sound;

#[cfg(test)]
mod tests;
