//! The app's 24-pixel icons, baked on the PC from the drawn set
//! (`tools/mockups/icon_drafts*.js` through `files_art.py`), the pictures of
//! the layout the owner picked.
//!
//! Iterate, don't imitate (rule 0): file managers read an icon a kind from a
//! theme's folder as the list scrolls. Ours are 16-bit color with 8-bit
//! edges, packed in the program, and each is unpacked straight into its slot
//! the first time a row shows it.

use rp_app::{Cmd, Ctx, Frame, Pic};

static ART: &[u8] = include_bytes!("../data/art.bin");

/// An icon's side.
pub const SIDE: u16 = 24;
/// The icons, in the file's order, as `files_art.py` names them.
pub const PIECES: [&str; 21] = [
    "My Device",
    "SD card (Juanje)",
    "CF card (Juanje)",
    "USB / PC",
    "Folder",
    "Folder, open",
    "Documents folder",
    "Pictures folder",
    "Music",
    "Video folder",
    "Games folder",
    "Text file",
    "Document file",
    "Spreadsheet file",
    "PDF file",
    "Picture file",
    "Music file",
    "Video file",
    "Archive (zip)",
    "Program file",
    "Search",
];
/// The Axim; the cards and the PC follow.
pub const AXIM: usize = 0;
pub const FOLDER: usize = 4;
pub const OPEN_FOLDER: usize = 5;
pub const DOCUMENTS_FOLDER: usize = 6;
pub const PICTURES_FOLDER: usize = 7;
pub const MUSIC_FOLDER: usize = 8;
pub const VIDEO_FOLDER: usize = 9;
pub const GAMES_FOLDER: usize = 10;
pub const TEXT_FILE: usize = 11;
pub const DOCUMENT_FILE: usize = 12;
pub const SHEET_FILE: usize = 13;
pub const PDF_FILE: usize = 14;
pub const PICTURE_FILE: usize = 15;
pub const MUSIC_FILE: usize = 16;
pub const VIDEO_FILE: usize = 17;
pub const ARCHIVE: usize = 18;
pub const PROGRAM_FILE: usize = 19;
pub const SEARCH: usize = 20;

/// A pixel's bytes in the file, unpacked: its edge, its color.
pub const EACH: usize = 3;

/// The icons unpacked so far.
pub struct Art([Option<Pic>; PIECES.len()]);

impl Art {
    /// None yet.
    #[must_use]
    pub const fn new() -> Self {
        Self([None; PIECES.len()])
    }

    /// Icon `k` with its corner at (`x`, `y`): unpacked the first time.
    pub fn draw(&mut self, f: &mut Frame, cx: &Ctx, k: usize, x: u16, y: i32) {
        let Some(pics) = cx.pics else { return };
        if self.0[k].is_none_or(|p| !pics.is_live(p)) {
            self.0[k] = pics.alloc(SIDE, SIDE);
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
}

impl Default for Art {
    fn default() -> Self {
        Self::new()
    }
}

/// Icon `k` into `px`: its packed bytes at the end of the slot's own room,
/// then spread to words from the front (a word is written only where its
/// three bytes have been read).
pub fn unpack(k: usize, px: &mut [u32]) -> Option<()> {
    let n = usize::from(SIDE) * usize::from(SIDE);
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
