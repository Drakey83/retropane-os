//! The forecast kept on the card (R155; the format in
//! [`rp_weather::fcard`]): read whole at start (one ranged read: a few KB),
//! written after each answer that parsed by rp-fat's copy-then-swap (the
//! old one whole until the new one is linked). Generic over the card so
//! the host tests run them on a card image. FAT and exFAT alike.

use crate::claimed::{self, Claim, Of};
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

/// A forecast's place on the card part way written, and its sectors done
/// ([`write_step`]); `None` before the first step.
pub type Run = Option<(Claim, u32)>;

/// Sectors a step writes.
const STEP: u32 = 8;

/// [`write`], a step a call: its place claimed (R1162: its own from then
/// on, whatever else is put on the card between two steps), its bytes (`scratch` holds a
/// step's, 4 KB), then linked; true once done. The old file is whole until
/// then. In one piece it took 112 to 128 ms on the X51v, a moving sky
/// standing still with it. A card with no free run long enough, or one a
/// game had meanwhile (its claims swept), has it written as [`write`] does.
///
/// The card itself is lent, not a type that may already be a loan: a loan of
/// a loan is a type of its own, and all of rp-fat was made again for it
/// (17,296 B of the image, kit 22's merge).
///
/// # Errors
/// The card's or the volume's; `run` is given up.
#[inline(never)]
#[optimize(size)]
pub fn write_step<D: BlockDevice>(
    card: &mut D,
    start: u32,
    file: &[u8],
    run: &mut Run,
    scratch: &mut [u8],
) -> Result<bool, Error> {
    if file.is_empty() || file.len() > FILE_MAX {
        return Err(Error::NoRoom);
    }
    let mut vol = AnyVolume::mount(&mut *card, start)?;
    let done = match run.take() {
        None => claimed::claim(&mut vol, Of::Forecast, PATH, file.len(), scratch).map(|s| {
            *run = Some((s, 0));
            false
        }),
        Some((s, at)) if at < s.sectors() => {
            let from = at as usize * 512;
            let n = STEP.min(s.sectors() - at);
            let bytes = &file[from.min(file.len())..(from + n as usize * 512).min(file.len())];
            let out = scratch.get_mut(..n as usize * 512).ok_or(Error::NoRoom)?;
            out.fill(0);
            out[..bytes.len()].copy_from_slice(bytes);
            claimed::piece(&mut vol, &s, at, out).map(|()| {
                *run = Some((s, at + n));
                false
            })
        }
        Some((s, _)) => claimed::link(&mut vol, s, PATH, scratch).map(|()| true),
    };
    match done {
        Err(Error::Fragmented | Error::NotFound) => {
            write(card, start, file, scratch).map(|()| true)
        }
        d => d,
    }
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

    /// R1162's fault, for the forecast: a file put on the card between
    /// every two steps, and both whole after; and a game in the middle
    /// (its claims swept) only has it written in one piece.
    #[test]
    fn what_is_put_on_the_card_between_two_steps_stays_whole() {
        let _t = crate::claimed::tests::turn();
        for (mut c, start) in [card(), exfat_card()] {
            for swept in [false, true] {
                let new: std::vec::Vec<u8> = (0..FILE_MAX).map(|i| (i * 11) as u8).collect();
                let (mut run, mut k) = (None, 0u8);
                let mut sc = [0u8; 4096];
                while !write_step(&mut c, start, &new, &mut run, &mut sc).unwrap() {
                    let mut v = AnyVolume::mount(&mut c, start).unwrap();
                    v.put(&std::format!("BETWEEN{k}.BIN"), &[k; 9_000], &mut sc)
                        .unwrap();
                    if swept && k == 1 {
                        assert_eq!(claimed::sweep(&mut v), 1);
                    }
                    k += 1;
                }
                assert!(k > 1);
                let mut out = vec![0u8; FILE_MAX];
                assert_eq!(read(&mut c, start, &mut out), Ok(FILE_MAX));
                assert!(out == new, "the forecast whole");
                for i in 0..k {
                    let (mut n, mut ok) = (0, true);
                    let mut each = |b: &[u8]| {
                        n += b.len();
                        ok &= b.iter().all(|&x| x == i);
                    };
                    AnyVolume::mount(&mut c, start)
                        .unwrap()
                        .read_range(
                            &std::format!("BETWEEN{i}.BIN"),
                            0,
                            u64::MAX,
                            &mut [0u8; 512],
                            &mut each,
                        )
                        .unwrap();
                    assert!(ok && n == 9_000, "file {i} whole");
                }
                let mut v = AnyVolume::mount(&mut c, start).unwrap();
                assert!(v.extent(Of::Forecast.name()).is_err(), "nothing held");
            }
        }
    }

    #[test]
    fn a_forecast_written_a_step_a_pass_is_the_old_one_until_the_last() {
        let _t = crate::claimed::tests::turn();
        for (mut c, start) in [card(), exfat_card()] {
            let before = other_size(&mut c, start);
            let mut out = vec![0u8; FILE_MAX];
            let mut old = std::vec::Vec::new();
            for n in [3821usize, 512, FILE_MAX, 4097] {
                let new: std::vec::Vec<u8> = (0..n).map(|i| (i * 7 + n) as u8).collect();
                let (mut run, mut steps) = (None, 0);
                while !write_step(&mut c, start, &new, &mut run, &mut [0u8; 4096]).unwrap() {
                    steps += 1;
                    assert!(steps < 40);
                    match read(&mut c, start, &mut out) {
                        Ok(k) => assert_eq!(&out[..k], &old[..], "the old one whole"),
                        Err(e) => assert!(old.is_empty() && e == "none kept"),
                    }
                }
                assert_eq!(steps, 1 + n.div_ceil(4096), "{n}");
                assert!(run.is_none());
                assert_eq!(read(&mut c, start, &mut out), Ok(n));
                assert_eq!(&out[..n], &new[..]);
                old = new;
            }
            assert_eq!(other_size(&mut c, start), before);
            assert!(write_step(&mut c, start, &[], &mut None, &mut [0u8; 4096]).is_err());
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
