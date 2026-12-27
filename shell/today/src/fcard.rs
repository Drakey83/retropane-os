//! The forecast kept on the card (R155; the format in
//! [`rp_weather::fcard`]): read whole at start (one ranged read: a few KB),
//! written after each answer that parsed by rp-fat's copy-then-swap (the
//! old one whole until the new one is linked). Generic over the card so
//! the host tests run them on a card image. FAT and exFAT alike.

use rp_fat::{AnyVolume, Error};
use rp_hal_api::BlockDevice;
use rp_weather::fcard::{HEAD, MAX, PATH};

/// The largest kept file: its header and the largest body kept.
pub const FILE_MAX: usize = HEAD + MAX;

/// The kept file into `out` ([`FILE_MAX`] bytes at least): its length, or
/// the reason in words. Its contents are checked by the shell
/// (`Shell::forecast_from_card`) as hostile input.
///
/// # Errors
/// No volume, no file, unreadable, or longer than [`FILE_MAX`].
#[inline(never)]
#[optimize(size)]
pub fn read<D: BlockDevice>(card: D, start: u32, out: &mut [u8]) -> Result<usize, &'static str> {
    let mut vol = AnyVolume::mount(card, start).map_err(|_| "the card not readable")?;
    let out = out.get_mut(..FILE_MAX).ok_or("no room")?;
    crate::cardread::with(|scratch| {
        let (mut at, mut over) = (0usize, false);
        let (size, _) = vol
            .read_range(PATH, 0, FILE_MAX as u64, scratch, &mut |c| {
                match out.get_mut(at..at + c.len()) {
                    Some(o) => o.copy_from_slice(c),
                    None => over = true,
                }
                at += c.len();
            })
            .map_err(|e| match e {
                Error::NotFound => "none kept",
                _ => "not readable",
            })?;
        if over || size > FILE_MAX as u64 {
            return Err("too long");
        }
        Ok(at)
    })
}

/// Writes `file` (the header, then the provider's answer) as the kept
/// forecast.
///
/// # Errors
/// The card's or the volume's.
#[inline(never)]
#[optimize(size)]
pub fn write<D: BlockDevice>(
    card: D,
    start: u32,
    file: &[u8],
    scratch: &mut [u8],
) -> Result<(), Error> {
    if file.len() > FILE_MAX {
        return Err(Error::NoRoom);
    }
    AnyVolume::mount(card, start)?.put(PATH, file, scratch)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kept::tests::{card, exfat_card, other_size};

    #[test]
    fn a_kept_forecast_round_trips_on_fat_and_exfat_and_others_stay() {
        for (mut c, start) in [card(), exfat_card()] {
            let before = other_size(&mut c, start);
            let mut out = vec![0u8; FILE_MAX];
            assert_eq!(read(&mut c, start, &mut out), Err("none kept"));
            let a: std::vec::Vec<u8> = (0..4000u32).map(|i| i as u8).collect();
            write(&mut c, start, &a, &mut [0u8; 4096]).unwrap();
            assert_eq!(read(&mut c, start, &mut out), Ok(a.len()));
            assert_eq!(&out[..a.len()], &a[..]);
            // A shorter one replaces it whole (no tail of the old left).
            write(&mut c, start, b"short", &mut [0u8; 4096]).unwrap();
            assert_eq!(read(&mut c, start, &mut out), Ok(5));
            assert_eq!(&out[..5], b"short");
            // The largest kept, and one byte past it refused.
            let big = vec![7u8; FILE_MAX];
            write(&mut c, start, &big, &mut [0u8; 4096]).unwrap();
            assert_eq!(read(&mut c, start, &mut out), Ok(FILE_MAX));
            assert!(write(&mut c, start, &vec![7u8; FILE_MAX + 1], &mut [0u8; 4096]).is_err());
            assert_eq!(
                other_size(&mut c, start),
                before,
                "the shared card's other file"
            );
            // Too small a buffer is said, never overrun.
            assert_eq!(read(&mut c, start, &mut [0u8; 100]), Err("no room"));
        }
    }

    #[test]
    fn a_file_put_there_too_long_is_refused() {
        // Not ours (a hostile or mistaken file under the name): too long.
        let (mut c, start) = card();
        {
            let mut v = AnyVolume::mount(&mut c, start).unwrap();
            v.put(PATH, &vec![1u8; FILE_MAX + 1], &mut [0u8; 4096])
                .unwrap();
        }
        let mut out = vec![0u8; FILE_MAX];
        assert_eq!(read(&mut c, start, &mut out), Err("too long"));
    }
}
