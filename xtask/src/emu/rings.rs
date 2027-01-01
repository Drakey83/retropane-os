//! What a run was heard to play: its loudest sample and the alarm's rings,
//! apart from the clock's own script, which LegacySync's server keeps to
//! Windows.

use std::path::Path;

/// The loudest sample in the last `secs` seconds the sound chip was given
/// so far (`wav`: 16-bit stereo at 48 kHz at most, still being written).
pub(super) fn loudest(wav: &Path, secs: usize) -> Result<u16, String> {
    let b = std::fs::read(wav).map_err(|e| format!("{}: {e}", wav.display()))?;
    let b = b.get(44..).unwrap_or(&[]);
    let whole = &b[..b.len() & !3];
    let from = whole.len().saturating_sub(secs * 48_000 * 4);
    Ok(whole[from..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|s| i16::from_le_bytes(*s).unsigned_abs())
        .max()
        .unwrap_or(0))
}

/// A ring of the alarm's own tone, at any volume (the start-up's sound is
/// tone 7).
pub(super) const RANG: &str = "sound: tone 1 at ";

/// The alarm's rings start soft and none is softer than the one before (R411;
/// this waited for the old fixed 70% and called an alarm that rang on time
/// silent, 2026-12-28).
pub(super) fn grows(log: &str) -> Result<(), String> {
    let at: Vec<u32> = log
        .split(RANG)
        .skip(1)
        .filter_map(|l| l.split('%').next()?.parse().ok())
        .collect();
    if at.len() > 1 && at[0] < 50 && at.is_sorted() && at.last() > at.first() {
        return Ok(());
    }
    Err(format!(
        "the alarm's rings are not soft, then louder: {at:?}"
    ))
}

#[cfg(test)]
mod rising_tests {
    use super::{RANG, grows};

    #[test]
    fn an_alarm_starts_soft_and_only_gets_louder() {
        let log = |at: &[u32]| -> String {
            at.iter()
                .map(|p| format!("{RANG}{p}% played from 5 ms\n"))
                .collect()
        };
        assert!(grows(&log(&[20, 26, 33, 100, 100])).is_ok());
        assert!(grows(&log(&[70, 70, 70])).is_err());
        assert!(grows(&log(&[20, 40, 33])).is_err());
        assert!(grows(&log(&[20])).is_err() && grows("").is_err());
    }
}
