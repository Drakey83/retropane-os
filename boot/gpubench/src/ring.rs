//! Run CR1's scene: the ring itself is `rp-ring` (shared with the shell,
//! so the code the X51v timed is the code that ships); here the views CR1
//! checks and times and the model's band hashes.

#[cfg(test)]
use rp_mbx3d_render::{Draw, SUB, Texture};
pub use rp_ring::*;

/// The views CR1 checks and times: (name, camera, spin).
#[must_use]
pub fn views() -> [(&'static str, Cam, f32); 5] {
    [
        ("level, at rest", level(0.55), 0.0),
        ("level, mid-swipe", level(0.28), 0.32),
        ("overview", overview(), 0.0),
        ("overview, half a page turned", overview(), 0.5),
        (
            "the swoop into page 7",
            swoop(&overview(), &level(0.0), 0.55),
            7.0,
        ),
    ]
}

/// The picture's band hashes (16 rows each), RGB565 words.
pub const BAND_ROWS: u32 = 16;
pub const BANDS: usize = (H / BAND_ROWS) as usize;
pub const BAND_WORDS: u32 = W * BAND_ROWS * 2 / 4;

/// Each view's band hashes, point sampled then bilinear, as the model of
/// the 3D core renders them (the host test holds this table to the model;
/// regenerate it from the test's message).
pub const MODEL: [[u32; BANDS]; 10] = include!("ring_model.in");

#[cfg(test)]
#[path = "ring_tests.rs"]
mod tests;
