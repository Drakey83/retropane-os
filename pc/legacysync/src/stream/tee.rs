//! R898: the sound LegacySync streams to the X51v, kept for the X51v's
//! screen recordings. The X51v records that a stream played (its `MUSIC`
//! event with no path), not the sound; the video takes the sound from
//! here, by the wall time.
//!
//! Each stream kept is two files in `%LOCALAPPDATA%\RetroPane\LegacySync\
//! stream-kept`: `<local ms>.aac`, its ADTS frames as sent, and
//! `<local ms>.idx`, a (local ms, byte offset) pair for each batch of
//! frames. Local wall time, as the recording's name is. Kept three days.

use std::io::Write;
use std::path::PathBuf;

/// How long a kept stream stays (ms).
const KEEP_MS: u64 = 3 * 24 * 3_600_000;

/// This PC's wall time now, local, in ms from 1970.
#[must_use]
pub fn local_ms() -> u64 {
    let utc = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    let east = crate::window::shell::east((utc / 60_000) as u32);
    utc.saturating_add_signed(i64::from(east) * 60_000)
}

fn dir() -> Option<PathBuf> {
    let d = PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
        .join("RetroPane")
        .join("LegacySync")
        .join("stream-kept");
    std::fs::create_dir_all(&d).ok()?;
    Some(d)
}

/// The streams kept: (start, its .aac, its .idx), oldest first.
fn kept() -> Vec<(u64, PathBuf, PathBuf)> {
    let Some(d) = dir() else { return Vec::new() };
    let mut out: Vec<_> = std::fs::read_dir(&d)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let n = e.file_name().into_string().ok()?;
            let t = n.strip_suffix(".aac")?.parse::<u64>().ok()?;
            Some((t, d.join(&n), d.join(format!("{t}.idx"))))
        })
        .collect();
    out.sort();
    out
}

/// One stream being kept.
pub struct Tee {
    aac: std::fs::File,
    idx: std::fs::File,
    at: u64,
}

impl Tee {
    /// A new kept stream, now; streams past [`KEEP_MS`] dropped.
    #[must_use]
    pub fn new() -> Option<Self> {
        let now = local_ms();
        for (t, a, i) in kept() {
            if now.saturating_sub(t) > KEEP_MS {
                let _ = std::fs::remove_file(a);
                let _ = std::fs::remove_file(i);
            }
        }
        let d = dir()?;
        let aac = std::fs::File::create(d.join(format!("{now}.aac"))).ok()?;
        let idx = std::fs::File::create(d.join(format!("{now}.idx"))).ok()?;
        Some(Self { aac, idx, at: 0 })
    }

    /// `frames` (whole ADTS frames) sent now.
    pub fn put(&mut self, frames: &[Vec<u8>]) {
        if frames.is_empty() {
            return;
        }
        let mut pair = [0u8; 16];
        pair[..8].copy_from_slice(&local_ms().to_le_bytes());
        pair[8..].copy_from_slice(&self.at.to_le_bytes());
        let _ = self.idx.write_all(&pair);
        for f in frames {
            if self.aac.write_all(f).is_ok() {
                self.at += f.len() as u64;
            }
        }
    }
}

/// The kept sound's ADTS frames for a recording's span that starts at
/// local wall time `from` (ms) by the X51v's clock, in a stream the X51v
/// began at `begin` by it. `late` is how far this PC's clock is ahead of
/// the X51v's (ms), found at a recording's first stream and held for its
/// others. `ms`: how much of it is wanted (a little more is given).
#[must_use]
pub fn from(begin: u64, from: u64, ms: u64, late: &mut Option<i64>) -> Option<Vec<u8>> {
    let kept = kept();
    let list: Vec<(u64, Vec<Batch>)> = kept
        .iter()
        .map(|(t, _, idx)| (*t, batches(&std::fs::read(idx).unwrap_or_default())))
        .collect();
    let mut out = Vec::new();
    let places = places(&list, begin, from, late);
    let until = from.saturating_add_signed(late.unwrap_or(0)) + ms + SAME_MS;
    for (k, at) in places {
        let aac = std::fs::read(&kept[k].1).ok()?;
        let (t0, b) = &list[k];
        if *t0 > until {
            break;
        }
        let to = b.iter().find(|(t, _)| *t > until).map(|(_, to)| *to);
        let to = to.map_or(aac.len(), |to| (to as usize).min(aac.len()));
        out.extend_from_slice(aac.get(usize::try_from(at).ok()?..to)?);
    }
    (!out.is_empty()).then_some(out)
}

/// How far apart (ms) the X51v's clock and this PC's may be.
const NEAR_MS: u64 = 60_000;

/// How long (ms) after one kept stream's last frames another may begin and
/// still be the same playing (LegacySync opens a new one when the source or
/// the quality changes).
const SAME_MS: u64 = 3_000;

/// A batch of frames: when it was sent, and its place in the file.
type Batch = (u64, u64);

fn batches(idx: &[u8]) -> Vec<Batch> {
    let n = |b: &[u8]| b.try_into().map_or(0, u64::from_le_bytes);
    idx.as_chunks::<16>()
        .0
        .iter()
        .map(|p| (n(&p[..8]), n(&p[8..])))
        .collect()
}

/// Where the sound of [`from`]'s span lies in the streams kept (`list`:
/// each its start and batches, oldest first): (which, from which byte),
/// in the order heard.
///
/// R911 took the kept stream begun nearest each span. Kit 12's recording
/// (R1076) showed what that missed: the clocks were 28 s apart, a kept
/// stream with nothing in it was the nearest, and one playing lay in two
/// files. So: empty ones don't count; the clocks' difference is measured
/// once, where a playing begins, and used for every span; a playing goes
/// on through its files.
fn places(
    list: &[(u64, Vec<Batch>)],
    begin: u64,
    from: u64,
    late: &mut Option<i64>,
) -> Vec<(usize, u64)> {
    let mut last: Option<u64> = None;
    // (which, its start, whether it goes on from the one before)
    let mut full = Vec::new();
    for (k, (t, b)) in list.iter().enumerate() {
        let Some(end) = b.last() else { continue };
        full.push((k, *t, last.is_some_and(|l| t.saturating_sub(l) <= SAME_MS)));
        last = Some(end.0);
    }
    if late.is_none() {
        *late = full
            .iter()
            .filter(|(_, t, on)| !on && t.abs_diff(begin) <= NEAR_MS)
            .min_by_key(|(_, t, _)| t.abs_diff(begin))
            .map(|(_, t, _)| *t as i64 - begin as i64);
    }
    let from = from.saturating_add_signed(late.unwrap_or(0));
    let mut out: Vec<(usize, u64)> = Vec::new();
    for (k, _, on) in full {
        if !out.is_empty() {
            if !on {
                break;
            }
            out.push((k, 0));
        } else if let Some((t, at)) = list[k].1.iter().find(|(t, _)| *t >= from) {
            if t - from > SAME_MS {
                break;
            }
            out.push((k, *at));
        }
    }
    out
}

/// A recording's start in local wall ms, from its name (`Screen Recording
/// 2026-12-19 155919`).
#[must_use]
pub fn started(name: &str) -> Option<u64> {
    use rp_pim::date;
    let s = name.rsplit_once("Screen Recording ")?.1;
    let n = |a: usize, b: usize| s.get(a..b)?.parse::<u32>().ok();
    let (y, mo, d) = (n(0, 4)?, n(5, 7)?, n(8, 10)?);
    let (h, mi, se) = (n(11, 13)?, n(13, 15)?, n(15, 17)?);
    let day = date::days_from(date::Date {
        year: i32::try_from(y).ok()?,
        month: u8::try_from(mo).ok()?,
        day: u8::try_from(d).ok()?,
    });
    let s = i64::from(day) * 86_400 + i64::from(h * 3600 + mi * 60 + se);
    u64::try_from(s).ok().map(|s| s * 1000)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_recordings_name_gives_its_start_and_an_index_its_place() {
        assert_eq!(
            super::started("Screen Recording 1970-01-02 000001"),
            Some(86_401_000)
        );
        assert_eq!(super::started("Screen Recording 1"), None);
        let mut idx = Vec::new();
        for v in [100u64, 0, 200, 400] {
            idx.extend_from_slice(&v.to_le_bytes());
        }
        assert_eq!(super::batches(&idx), [(100, 0), (200, 400)]);
    }

    /// R1076, kit 12's recording as it was (ms into it): Spotify asked for
    /// at 87.7 s by the X51v, kept from 115.4 s by this PC, an empty stream
    /// kept just before it, and its sound going on in a second file.
    #[test]
    fn a_streams_sound_is_found_across_clocks_empty_files_and_a_second_file() {
        const T: u64 = 1_000_000_000;
        let run = |a: u64, b: u64| (a..b).step_by(20).map(|t| (T + t, t - a)).collect();
        let list = [
            (T - 821_000, run(0, 0)),
            (T + 115_390, vec![]),
            (T + 115_400, run(115_400, 128_200)),
            (T + 128_250, run(128_300, 157_300)),
            (T + 400_000, run(400_000, 401_000)),
        ];
        let mut late = None;
        let got = super::places(&list, T + 87_700, T + 87_700, &mut late);
        assert_eq!((got, late), (vec![(2, 0), (3, 0)], Some(27_700)));
        // the next song, 37.5 s on: in the second file, by the same clock
        let got = super::places(&list, T + 89_200, T + 125_200, &mut late);
        assert_eq!(got, [(3, 24_600)]);
        // nothing kept near it: nothing, not another stream's sound
        assert!(super::places(&list, T + 250_000, T + 250_000, &mut None).is_empty());
    }
}
