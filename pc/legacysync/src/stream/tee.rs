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

/// The kept stream's ADTS frames from local wall time `from` (ms), if a
/// kept stream was playing then: from the first batch sent at or after it.
#[must_use]
pub fn from(from: u64) -> Option<Vec<u8>> {
    // R911 (recording 204114: its Spotify span at 20:43:07 by the X51v's
    // clock, the stream kept from 20:43:27 by the PC's, so nothing was
    // found and the video had no Spotify sound): the X51v's clock and the
    // PC's differ by seconds, so a span takes the stream that began
    // nearest it, within a minute; one begun after it is played from its
    // start, the span's start being the stream's
    let (t0, aac, idx) = kept()
        .into_iter()
        .filter(|(t, _, _)| t.abs_diff(from) <= NEAR_MS || *t <= from)
        .min_by_key(|(t, _, _)| t.abs_diff(from))?;
    let idx = std::fs::read(idx).ok()?;
    let at = at_time(&idx, from.max(t0))?;
    let aac = std::fs::read(aac).ok()?;
    aac.get(usize::try_from(at).ok()?..).map(<[u8]>::to_vec)
}

/// How far apart (ms) a recording's stream span and a kept stream's start
/// may be and still be the same stream (the X51v's clock against the PC's).
const NEAR_MS: u64 = 60_000;

/// The byte offset of the first batch in `idx` sent at or after `from`.
fn at_time(idx: &[u8], from: u64) -> Option<u64> {
    idx.as_chunks::<16>().0.iter().find_map(|p| {
        let t = u64::from_le_bytes(p[..8].try_into().ok()?);
        (t >= from).then(|| u64::from_le_bytes(p[8..].try_into().unwrap_or_default()))
    })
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
        for (t, at) in [(100u64, 0u64), (200, 400), (300, 900)] {
            idx.extend_from_slice(&t.to_le_bytes());
            idx.extend_from_slice(&at.to_le_bytes());
        }
        assert_eq!(super::at_time(&idx, 150), Some(400));
        assert_eq!(super::at_time(&idx, 300), Some(900));
        assert_eq!(super::at_time(&idx, 301), None);
    }
}
