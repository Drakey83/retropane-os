//! The full-screen Music app (R763; R787c step 6: its own crate, its own
//! type): Now Playing with the turning record, the library's tabs, the
//! queue, playlists and stations, over the OS's one player. The program
//! beside this library (`main.rs`) makes [`MusicApp`] in its `.bss`.
//!
//! Iterate, don't imitate (rule 0): Windows Mobile's Media Player was one
//! program and its Today plug-in a second copy of the player's state;
//! Android's and iOS's players are an app and a widget over one media
//! session. Ours: this crate is the app and the card pipeline both hosts
//! use ([`media`]); the ring's Music page (`rp-app-home`) draws its deck
//! from the same code over the same player, so the widget and the app
//! never drift, while each program carries only its own half (until
//! 2026-12-14 one crate built twice with features folding the other half
//! away, and the ring could still host the app in place: a path the device
//! never ran, alive only in the previews).

#![no_std]
// R1014: the radio's cold pages built small (ADR-0005)
#![feature(optimize_attribute)]
#![forbid(unsafe_code)]

use rp_app::kit::{self, FOCUS, KeyState, TEXT};
use rp_app::scroll::Answer;
use rp_app::system::{Place, System};
use rp_app::{Argb, Cmd, Ctx, Event, Frame, Key, NetAsk, Pic, Rect, Reply, Text, W};
#[allow(clippy::wildcard_imports)]
use shared::*;

#[doc(hidden)]
pub mod cloud;
mod cloud_view;
mod dial_art;
#[doc(hidden)]
pub mod flow;
#[doc(hidden)]
pub mod library;
/// R1062: a song's synced lyrics (`.lrc`).
pub mod lyrics;
#[doc(hidden)]
pub mod media;
#[doc(hidden)]
pub mod music_app;
#[doc(hidden)]
pub mod music_events;
mod music_program;
/// The PC's library, a page at a time (K12).
pub mod pclib;
#[doc(hidden)]
pub mod shared;
#[doc(hidden)]
pub mod songs;
mod tiles;
pub mod tuner;
mod tuner_view;

pub use music_app::{Tab, Target};
pub use music_program::{MusicApp, Spot};

/// The Music app made in `slot` (the program's own memory), on Now Playing.
pub fn make_in(slot: &mut core::mem::MaybeUninit<MusicApp>, system: System) -> &mut MusicApp {
    MusicApp::make_in(slot, system)
}

#[cfg(test)]
mod tests;
