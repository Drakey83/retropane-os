//! A still picture read whole: GIF (its first frame), baseline JPEG and PNG,
//! as Windows CE's `imgdecmp.dll` reads them for a program.
//!
//! Iterate, don't imitate (rule 0). Windows CE has a library of its own for
//! each kind, chosen by the file's name, and hands back a device's bitmap a
//! band at a time; libpng and libjpeg are 200 KB and more. Ours is a few KB
//! for all three, chooses by the picture's first bytes, and gives one plain
//! picture, so what it is drawn on is its caller's affair alone.
//!
//! **Security.** Pictures are untrusted: every length is checked, a picture
//! is at most [`MOST`] pixels, one cut short keeps what came before the cut,
//! and nothing here panics or loops on any input (fuzzed in the tests).

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

mod gif;
mod jpeg;
mod png;

use alloc::vec::Vec;

/// The most pixels a picture has (a 2048 x 1024 one's).
pub const MOST: usize = 2 << 20;

/// A picture: its pixels from the top row down, alpha, red, green and blue
/// from the high byte down.
#[derive(Debug, PartialEq, Eq)]
pub struct Still {
    /// Across.
    pub w: usize,
    /// Down.
    pub h: usize,
    /// `w * h` of them.
    pub px: Vec<u32>,
}

impl Still {
    /// One all clear; `None` for no pixels, too many, or no memory.
    fn blank(w: usize, h: usize) -> Option<Self> {
        let n = w.checked_mul(h).filter(|n| (1..=MOST).contains(n))?;
        let mut px = Vec::new();
        px.try_reserve_exact(n).ok()?;
        px.resize(n, 0);
        Some(Self { w, h, px })
    }
}

/// The picture in `file`, whichever kind it is; `None` for any other, or a
/// broken one.
#[must_use]
pub fn read(file: &[u8]) -> Option<Still> {
    match file {
        [0x89, b'P', b'N', b'G', ..] => png::read(file),
        [b'G', b'I', b'F', ..] => gif::read(file),
        [0xFF, 0xD8, ..] => jpeg::read(file),
        _ => None,
    }
}

fn be16(b: &[u8], at: usize) -> Option<usize> {
    Some(usize::from(*b.get(at)?) << 8 | usize::from(*b.get(at + 1)?))
}

const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    0xFF00_0000 | (r as u32) << 16 | (g as u32) << 8 | b as u32
}

#[cfg(test)]
mod tests;
