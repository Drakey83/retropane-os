//! What drew a picture that is kept on the card and shown after an update
//! (R1230: the ring's cards, `rp_today::facecard`).
//!
//! Iterate, don't imitate (rule 0): Android keys its kept snapshots and
//! icons by a version code someone raises, and shows the old picture when
//! nobody did. This stamp is a sum of the sources that draw (every app, the
//! shell, the renderers, the fonts), made by this crate's build script: any
//! change to them is another stamp, nothing to remember, and the same
//! sources have the same one on any PC. One constant in the image, no time
//! at the start.
#![no_std]
#![forbid(unsafe_code)]

include!(concat!(env!("OUT_DIR"), "/stamp.rs"));
