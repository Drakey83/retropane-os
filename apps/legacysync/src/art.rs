//! The app's pictures, baked on the PC from the picked picture by its own
//! painters (xtask's `sync_mockups::art`): the X51v, the PC lit and dark,
//! the lit way, the icons.
//!
//! Iterate, don't imitate (rule 0): an app's bitmaps are commonly kept as
//! files and read as the page opens (the icon packs are 360 KB, read whole
//! for six icons). Ours are 16-bit color with 8-bit edges, what the screen
//! can show, packed in the program: one read with it, each unpacked straight
//! into its slot with no buffer between, and only what the page shows.

use rp_app::{Cmd, Ctx, Frame, Pic};

static ART: &[u8] = include_bytes!("../data/art.bin");

/// The pieces, in the file's order: width, height. The PC is in two halves,
/// so each fits a slot another app's covers have (no RAM of its own).
pub const PIECES: [(u16, u16); 13] = [
    (84, 140),
    // the PC lit, then dark
    (74, 124),
    (74, 124),
    (74, 124),
    (74, 124),
    // the lit way, with what goes along it
    (168, 28),
    // Calendar, Contacts, Tasks, Notes
    (48, 48),
    (48, 48),
    (48, 48),
    (48, 48),
    // Spotify's and the recordings'
    (32, 32),
    (32, 32),
    // the PC at a row's size
    (32, 30),
];
/// The X51v.
pub const AXIM: usize = 0;
const PC: [usize; 2] = [3, 1];
/// The lit way.
pub const WAY: usize = 5;
/// The four apps' icons, then the two services'.
pub const ICONS: usize = 6;

/// A pixel's bytes in the file, unpacked: its edge, its color.
pub const EACH: usize = 3;

/// The pictures unpacked so far.
pub struct Art([Option<Pic>; PIECES.len()]);

impl Art {
    /// None yet.
    #[must_use]
    pub const fn new() -> Self {
        Self([None; PIECES.len()])
    }

    /// Piece `k` with its corner at (`x`, `y`): unpacked the first time.
    pub fn draw(&mut self, f: &mut Frame, cx: &Ctx, k: usize, x: u16, y: u16) {
        let Some(pics) = cx.pics else { return };
        if self.0[k].is_none_or(|p| !pics.is_live(p)) {
            let (w, h) = PIECES[k];
            self.0[k] = pics.alloc(w, h);
            if let Some(p) = self.0[k] {
                pics.write(p, |px| {
                    let _ = unpack(k, px);
                });
            }
        }
        if let Some(pic) = self.0[k] {
            f.push(Cmd::Pic {
                x,
                y: y as i16,
                pic,
            });
        }
    }

    /// The PC, lit or dark; the other one's slots given back.
    pub fn pc(&mut self, f: &mut Frame, cx: &Ctx, lit: bool, x: u16, y: u16) {
        for k in 0..2 {
            let other = &mut self.0[PC[usize::from(!lit)] + k];
            if let (Some(pics), Some(p)) = (cx.pics, other.take()) {
                pics.free(p);
            }
            let half = PIECES[1].0 * k as u16;
            self.draw(f, cx, PC[usize::from(lit)] + k, x + half, y);
        }
    }
}

impl Default for Art {
    fn default() -> Self {
        Self::new()
    }
}

/// Piece `k` into `px`: its packed bytes at the end of the slot's own room,
/// then spread to words from the front (a word is written only where its
/// three bytes have been read).
pub fn unpack(k: usize, px: &mut [u32]) -> Option<()> {
    let (w, h) = PIECES[k];
    let n = usize::from(w) * usize::from(h);
    let end = |k: usize| -> Option<usize> {
        let b = ART.get(k * 4..k * 4 + 4)?;
        Some(u32::from_le_bytes(b.try_into().ok()?) as usize)
    };
    let src = ART.get(end(k)?..end(k + 1)?)?;
    let px = px.get_mut(..n)?;
    let b = rp_hal_mem::words_as_bytes_mut(px);
    if rp_lz4::decompress(src, &mut b[n..]) != Ok(n * EACH) {
        b.fill(0);
        return None;
    }
    for i in 0..n {
        let at = n + i * EACH;
        let (a, c) = (b[at], u16::from_le_bytes([b[at + 1], b[at + 2]]));
        b[i * 4..i * 4 + 4].copy_from_slice(&word(a, c).to_le_bytes());
    }
    Some(())
}

/// Edge `a` and 16-bit color `c` as a picture's word.
#[must_use]
pub const fn word(a: u8, c: u16) -> u32 {
    let (r, g, b) = (c as u32 >> 11, c as u32 >> 5 & 63, c as u32 & 31);
    (a as u32) << 24 | (r << 3 | r >> 2) << 16 | (g << 2 | g >> 4) << 8 | (b << 3 | b >> 2)
}
