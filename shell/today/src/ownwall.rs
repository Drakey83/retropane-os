//! The user's own wallpaper (O3b, board P's last tile, "Your own picture,
//! from SD or CF"): a JPEG on the card made the screen's planes once and
//! kept as the card file `WPOWN` (`<stem>A.PAK`, the shell's other packs'
//! naming), which every later start reads as it is.
//!
//! Iterate, don't imitate (rule 0): Windows Mobile's Today kept the path
//! to the JPEG and decoded and stretched it at every Today redraw (a 2 MB
//! photo took seconds on a 2005 Axim, and a distorted picture when its
//! shape wasn't the screen's); Android re-decodes the gallery picture at
//! each boot. Ours decodes once, straight to the screen's size
//! (`rp_pim::jpeg`'s scaled IDCT: a 12-megapixel photo is read at an
//! eighth of its size, never whole), cuts the middle 3:4 so nothing is
//! stretched, turns it upright from its Exif orientation, box-filters it
//! as the blocks come, and keeps the exact 4:2:0 planes the 2700G is
//! given: a start costs one card read, no decode. The kept copy is
//! written whole by rp-fat's crash-safe put, so a pulled card leaves the
//! last wallpaper, never half of one.

use rp_fat::AnyVolume;
use rp_hal_api::BlockDevice;
use rp_pim::jpeg::{Decoder, Error, Progress};

use crate::{H, W, WALLPAPER_BYTES};

/// The kept copy's card stem.
pub const STEM: [u8; 5] = *b"WPOWN";
/// The words [`make`] adds the picture into.
pub const ACC_WORDS: usize = W * H;
/// The words [`place`] carves [`Work`] from in the RAM pool: the sums and
/// the decoder (with room for its alignment). The decoder is made in
/// place, never on the stack: its tables are past the stack rule's 4 KB a
/// frame.
pub const WORK_WORDS: usize = ACC_WORDS + core::mem::size_of::<Decoder>().div_ceil(4) + 2;
/// A fresh decoder at the wallpaper's size, copied from read-only data.
const FRESH: Decoder = Decoder::sized(W as u16, H as u16);

/// What [`make`] works in: the picture's sums ([`ACC_WORDS`]) and its
/// decoder, both kept in the RAM pool.
pub struct Work<'a> {
    /// The picture's sums ([`ACC_WORDS`]).
    pub acc: &'a mut [u32],
    /// The decoder, reset to a fresh one at each making.
    pub dec: &'a mut Decoder,
}

/// [`Work`] made in `words` (at least [`WORK_WORDS`]); `None` when they
/// are too few. The image lends it the kept pictures' room for one
/// making (os-slim R2, R954): it holds nothing between makings.
pub fn place(words: &mut [u32]) -> Option<Work<'_>> {
    let (acc, rest) = words.split_at_mut(ACC_WORDS.min(words.len()));
    let (at, _) = rp_hal_mem::uninit_in::<Decoder>(rp_hal_mem::words_as_bytes_mut(rest))?;
    Some(Work {
        acc,
        dec: at.write(FRESH),
    })
}
/// The most pieces a file is read in (a 64 MB file at 256 KB a piece):
/// a decoder that stops moving ends the read, never the loop.
const PIECES: usize = 256;

/// The card's picture `n` (of the `pic` list, `crate::cardfiles`) made
/// the wallpaper into `wall` and kept on the card; `buf` takes a piece of
/// the file at a time (its first must hold every header: 64 KB or more),
/// `work` is [`place`]'s, `scratch` rp-fat's (4 KiB). On an error `wall`
/// is untouched and nothing is written.
///
/// # Errors
/// In words: no such file, not a JPEG this reads, damaged, or the card's.
// The card by `&mut D`, mounted as `&mut D`: the image's other card code
// mounts `&mut SdCard`, so one copy of rp-fat serves both (taken by value,
// a `&mut SdCard` became `&mut &mut SdCard` and compiled rp-fat a second
// time, 20 KB of the image).
#[optimize(size)]
pub fn make<D: BlockDevice>(
    card: &mut D,
    start: u32,
    n: u16,
    buf: &mut [u8],
    work: &mut Work<'_>,
    wall: &mut [u8],
    scratch: &mut [u8],
) -> Result<(), &'static str> {
    let (acc, d) = (&mut *work.acc, &mut *work.dec);
    *d = FRESH;
    let acc = acc.get_mut(..d.words()).ok_or("no room")?;
    if wall.len() != WALLPAPER_BYTES {
        return Err("no room");
    }
    acc.fill(0);
    let mut offset = 0u64;
    let mut done = false;
    for _ in 0..PIECES {
        let got = crate::cardfiles::read(&mut *card, start, b"pic", usize::from(n), offset, buf)?;
        let size = u64::from(u32::from_le_bytes(
            buf.get(..4)
                .and_then(|b| b.try_into().ok())
                .ok_or("damaged")?,
        ));
        let data = buf.get(4..got).ok_or("damaged")?;
        let last = offset + data.len() as u64 >= size;
        match d.feed(data, last, acc) {
            Ok(Progress::Done) => {
                done = true;
                break;
            }
            Ok(Progress::More(k)) => {
                if k == 0 && last {
                    return Err("damaged");
                }
                offset += k as u64;
            }
            Err(Error::Kind) => return Err("a kind of JPEG not read"),
            Err(Error::NotJpeg) => return Err("not a JPEG"),
            Err(Error::Headers | Error::Damaged) => return Err("damaged"),
        }
    }
    if !done {
        return Err("damaged");
    }
    planes(d, acc, wall);
    let mut vol = AnyVolume::mount(&mut *card, start).map_err(|_| "the card not readable")?;
    let name = [
        STEM[0], STEM[1], STEM[2], STEM[3], STEM[4], b'A', b'.', b'P', b'A', b'K',
    ];
    let name = core::str::from_utf8(&name).map_err(|_| "no name")?;
    vol.put(name, wall, scratch)
        .map_err(|_| "the card not writable")?;
    Ok(())
}

/// RGB to the screen's YCbCr (BT.601, video range: the inverse of the
/// scanout's `yuv_to_rgb`).
fn ycc(r: i32, g: i32, b: i32) -> (u8, u8, u8) {
    let c = |v: i32| v.clamp(0, 255) as u8;
    (
        c(16 + ((66 * r + 129 * g + 25 * b + 128) >> 8)),
        c(128 + ((-38 * r - 74 * g + 112 * b + 128) >> 8)),
        c(128 + ((112 * r - 94 * g - 18 * b + 128) >> 8)),
    )
}

/// The decoded picture as the screen's 4:2:0 planes: a luma per pixel,
/// the chroma of each 2 x 2's mean colour.
#[optimize(size)]
pub fn planes(d: &Decoder, acc: &[u32], wall: &mut [u8]) {
    let (luma, chroma) = wall.split_at_mut(W * H);
    let (u, v) = chroma.split_at_mut(W * H / 4);
    let d = d.pixels();
    for cy in 0..H / 2 {
        for cx in 0..W / 2 {
            let mut sum = [0i32; 3];
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (x, y) = (cx * 2 + dx, cy * 2 + dy);
                let (r, g, b) = d.rgb(acc, x, y);
                let (r, g, b) = (i32::from(r), i32::from(g), i32::from(b));
                luma[y * W + x] = ycc(r, g, b).0;
                sum[0] += r;
                sum[1] += g;
                sum[2] += b;
            }
            let (_, cb, cr) = ycc((sum[0] + 2) / 4, (sum[1] + 2) / 4, (sum[2] + 2) / 4);
            u[cy * (W / 2) + cx] = cb;
            v[cy * (W / 2) + cx] = cr;
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use rp_hal_api::BlockError;
    use std::vec;
    use std::vec::Vec;

    struct Card(Vec<u8>);

    impl BlockDevice for Card {
        fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
            let o = lba as usize * 512;
            let src = self.0.get(o..o + buf.len()).ok_or(BlockError::OutOfRange)?;
            buf.copy_from_slice(src);
            Ok(())
        }
        fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), BlockError> {
            let o = lba as usize * 512;
            let dst = self
                .0
                .get_mut(o..o + buf.len())
                .ok_or(BlockError::OutOfRange)?;
            dst.copy_from_slice(buf);
            Ok(())
        }
    }

    fn card(files: &[rp_fat::format::Entry<'_>]) -> (Card, u32) {
        let img = rp_fat::format::build(&rp_fat::format::Image {
            total_sectors: 32 * 1024 * 1024 / 512,
            sectors_per_cluster: 8,
            files,
            blocked_clusters: &[],
            ballast: 0,
        });
        let start = u32::from_le_bytes([img[454], img[455], img[456], img[457]]);
        (Card(img), start)
    }

    #[test]
    fn a_photo_on_the_card_becomes_the_kept_wallpaper_upright() {
        let photo = include_bytes!("../../pim/src/jpeg_fixtures/wallrot.jpg");
        let (mut c, start) = card(&[
            rp_fat::format::Entry {
                name: "notes.txt",
                data: b"not a picture",
            },
            rp_fat::format::Entry {
                name: "IMG_0001.JPG",
                data: photo,
            },
        ]);
        let mut buf = vec![0u8; 256 * 1024];
        let mut acc = vec![0u32; ACC_WORDS];
        let mut dec = Box::new(Decoder::new());
        let mut work = Work {
            acc: &mut acc,
            dec: &mut dec,
        };
        let mut wall = vec![0u8; WALLPAPER_BYTES];
        let mut scratch = vec![0u8; 4096];
        make(
            &mut c,
            start,
            0,
            &mut buf,
            &mut work,
            &mut wall,
            &mut scratch,
        )
        .unwrap();
        // The scene's top left is red, upright (the file is stored on its
        // side, Exif 6): red's luma and chroma there.
        let (y, cb, cr) = (
            wall[20 * W + 20],
            wall[W * H + 10 * (W / 2) + 10],
            wall[W * H + W * H / 4 + 10 * (W / 2) + 10],
        );
        let (ry, rcb, rcr) = ycc(220, 20, 20);
        assert!(
            y.abs_diff(ry) < 12 && cb.abs_diff(rcb) < 12 && cr.abs_diff(rcr) < 12,
            "{y} {cb} {cr}"
        );
        // Kept: read back as the shell reads it at start.
        let mut vol = AnyVolume::mount(&mut c, start).unwrap();
        let mut back = Vec::new();
        let mut s2 = vec![0u8; 64 * 1024];
        vol.read_range("WPOWNA.PAK", 0, u64::MAX, &mut s2, &mut |b| {
            back.extend_from_slice(b)
        })
        .unwrap();
        assert_eq!(back, wall);
        // The other file untouched.
        assert!(vol.extent("notes.txt").is_ok());
    }

    #[test]
    fn a_damaged_or_missing_picture_writes_nothing() {
        let photo = include_bytes!("../../pim/src/jpeg_fixtures/wall.jpg");
        let (mut c, start) = card(&[rp_fat::format::Entry {
            name: "cut.jpg",
            data: &photo[..photo.len() / 3],
        }]);
        let mut buf = vec![0u8; 256 * 1024];
        let mut acc = vec![0u32; ACC_WORDS];
        let mut dec = Box::new(Decoder::new());
        let mut work = Work {
            acc: &mut acc,
            dec: &mut dec,
        };
        let mut wall = vec![7u8; WALLPAPER_BYTES];
        let mut scratch = vec![0u8; 4096];
        // Cut short: the decoder pads it (a grey rest), never a stuck loop.
        let _ = make(
            &mut c,
            start,
            0,
            &mut buf,
            &mut work,
            &mut wall,
            &mut scratch,
        );
        let mut wall2 = vec![7u8; WALLPAPER_BYTES];
        assert_eq!(
            make(
                &mut c,
                start,
                5,
                &mut buf,
                &mut work,
                &mut wall2,
                &mut scratch
            ),
            Err("no such file")
        );
        assert!(wall2.iter().all(|&b| b == 7), "untouched");
        let junk = [0x55u8; 3000];
        let (mut c, start) = card(&[rp_fat::format::Entry {
            name: "junk.jpg",
            data: &junk,
        }]);
        assert_eq!(
            make(
                &mut c,
                start,
                0,
                &mut buf,
                &mut work,
                &mut wall2,
                &mut scratch
            ),
            Err("not a JPEG")
        );
        let mut vol = AnyVolume::mount(&mut c, start).unwrap();
        assert!(vol.extent("WPOWNA.PAK").is_err(), "nothing written");
    }
}
