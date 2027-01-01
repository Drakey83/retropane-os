//! The music player (R787a, R779 M1), its own crate: what the shell's
//! image did in its loop and the PC could test only in part. Its modules
//! were the shell's library's (`rp_today` still names them, re-exported,
//! so no caller changed):
//!
//! - [`music`]: the decoders' front (MP3, FLAC, ALAC, AAC, Vorbis, Opus),
//!   the resampler, the meters, the equalizer;
//! - [`queue`]: what plays next (order, shuffle, repeat, edits);
//! - [`songcache`]: the song read ahead into RAM (R779 M1b);
//! - [`cardfiles`], [`cardread`]: the card's music, its tags, covers and
//!   lists, and the card's one scratch;
//! - [`film`]: the film being played, its clock and its place on the panel;
//! - [`films`]: the films on the cards, and what is kept of each (R1111);
//! - [`filmwords`]: what Videos asks and is told;
//! - [`stream`]: the internet radio's station (R763);
//! - [`tune`]: the OS's own sound as it starts and as it stops (R860);
//! - [`live`]: the organizer kept the same as the PC's (R826);
//! - [`untaken`]: a song the headset won't take, noticed (R856);
//! - [`engine`]: the player's state and its commands, the OS behind
//!   [`engine::Os`].
//!
//! The image keeps the device's part: the speaker's ring and the sound
//! thread, the headset's stream, storage's worker (docs/design/
//! multitasking.md).
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]
// The card files' code built for size where its generics land, as
// rp-fat's (R208, ADR-0005 rule 8).
#![feature(optimize_attribute)]

pub mod bell;
pub mod cardfiles;
pub mod cardread;
pub mod coverart;
pub mod dock;
pub mod engine;
pub mod film;
pub mod filmfile;
pub mod films;
pub mod filmwords;
pub mod gamesigns;
pub mod hub;
pub mod largepic;
pub mod live;
pub mod logo;
pub mod music;
pub mod near;
pub mod pace;
pub mod plain;
pub mod programs;
pub mod queue;
pub mod radiodir;
pub mod radionew;
pub mod radiorom;
pub mod reel;
pub mod sent;
pub mod slide;
pub mod songcache;
pub mod speaker;
pub mod speed;
pub mod stream;
pub mod tune;
pub mod untaken;
pub mod upload;

pub use rp_hublink::{ABLE_SCREEN, screen};
