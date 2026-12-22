//! The hub's streams to the X51v (docs/design/legacysync-hub.md): Spotify's
//! sound from Soloist (step H3) as AAC frames, each timed for the X51v's
//! receive path (`rp-bt`'s `sink::Receiver`).

pub mod aac;
pub mod home;
pub mod link;
pub mod loopback;
pub mod near;
pub mod outputs;
pub mod process;
pub use crate::random;
pub mod serve;
pub mod tee;
