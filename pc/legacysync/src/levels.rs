//! R939: the card's songs played at Spotify's loudness. Spotify levels
//! its stream to about -14 LUFS; the owner's songs are each as mastered
//! (measured 2026-12-21: -6.7 to -16.9 LUFS, none with ReplayGain tags),
//! so one was louder than Spotify and the next quieter. Each song is
//! measured here, on the PC, through the X51v's own decoders (the very
//! samples it plays, 44.1 kHz after any resampling), by ITU-R BS.1770's
//! gated loudness and a 4x oversampled true peak, and its gain to -14
//! LUFS written to one list beside the songs (`Music/.levels.txt`). The
//! songs themselves are never rewritten; the X51v reads the list for a
//! song without tags (`rp_player::cardfiles::listed_gain`) and caps the
//! gain under the song's peak.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// Spotify's own level ("Normal"), the one both now play at.
pub const TARGET_LUFS: f64 = -14.0;
/// The list's name in the card's `Music` (its dot keeps the PC's copy of
/// `Music` free of it).
pub const FILE: &str = ".levels.txt";
/// The rate the X51v's player gives every song at.
const RATE: f64 = 44_100.0;

/// A song's loudness.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Level {
    /// Integrated loudness (LUFS).
    pub lufs: f64,
    /// True peak (full scale 1.0; above 1.0 between samples).
    pub peak: f64,
}

impl Level {
    /// Its line in the list: name, gain to [`TARGET_LUFS`] in hundredths
    /// of a dB, peak in thousandths of full scale, the file's size (a
    /// changed file is measured again).
    #[must_use]
    pub fn line(&self, name: &str, size: u64) -> String {
        let gain = ((TARGET_LUFS - self.lufs) * 100.0)
            .round()
            .clamp(-2400.0, 1200.0);
        let peak = (self.peak * 1000.0).ceil().clamp(1.0, 65535.0);
        format!("{name}\t{gain}\t{peak}\t{size}\n")
    }
}

/// One biquad (direct form I).
#[derive(Clone, Copy, Default)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    x: [f64; 2],
    y: [f64; 2],
}

impl Biquad {
    fn run(&mut self, v: f64) -> f64 {
        let y = self.b[0] * v + self.b[1] * self.x[0] + self.b[2] * self.x[1]
            - self.a[0] * self.y[0]
            - self.a[1] * self.y[1];
        self.x = [v, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

/// BS.1770's K-weighting at [`RATE`]: its shelf and its high-pass, from
/// their analog prototypes (so any rate is exact, not the standard's
/// 48 kHz table).
fn k_weighting() -> [Biquad; 2] {
    let (f0, g, q) = (
        1_681.974_450_955_533,
        3.999_843_853_973_347,
        0.707_175_236_955_419_6,
    );
    let k = (std::f64::consts::PI * f0 / RATE).tan();
    let vh = 10f64.powf(g / 20.0);
    let vb = vh.powf(0.499_666_774_154_541_6);
    let a0 = 1.0 + k / q + k * k;
    let shelf = Biquad {
        b: [
            (vh + vb * k / q + k * k) / a0,
            2.0 * (k * k - vh) / a0,
            (vh - vb * k / q + k * k) / a0,
        ],
        a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
        ..Biquad::default()
    };
    let (f0, q) = (38.135_470_876_024_44, 0.500_327_037_323_877_3);
    let k = (std::f64::consts::PI * f0 / RATE).tan();
    let a0 = 1.0 + k / q + k * k;
    let high = Biquad {
        b: [1.0, -2.0, 1.0],
        a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
        ..Biquad::default()
    };
    [shelf, high]
}

/// Taps of each of the 4 phases of the true-peak interpolator.
const TP_TAPS: usize = 12;

/// The true-peak interpolator's 3 in-between phases (a Blackman-windowed
/// sinc at the original band's edge), as BS.1770-4 Annex 2 asks.
fn tp_phases() -> [[f64; TP_TAPS]; 3] {
    let mut p = [[0.0; TP_TAPS]; 3];
    let n = (TP_TAPS * 4) as f64;
    for (ph, row) in p.iter_mut().enumerate() {
        for (i, t) in row.iter_mut().enumerate() {
            // position of this tap in the 4x filter, centred
            let m = (i * 4 + ph + 1) as f64;
            let x = (m - n / 2.0) / 4.0;
            let sinc = if x == 0.0 {
                1.0
            } else {
                (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x)
            };
            let w = 0.42 - 0.5 * (2.0 * std::f64::consts::PI * m / n).cos()
                + 0.08 * (4.0 * std::f64::consts::PI * m / n).cos();
            *t = sinc * w;
        }
    }
    p
}

/// The loudness and peak of stereo samples given a piece at a time.
pub struct Meter {
    k: [[Biquad; 2]; 2],
    /// Each 100 ms piece's summed mean square (both channels).
    pieces: Vec<f64>,
    sum: f64,
    n: usize,
    hist: [[f64; TP_TAPS]; 2],
    phases: [[f64; TP_TAPS]; 3],
    peak: f64,
}

impl Default for Meter {
    fn default() -> Self {
        Self::new()
    }
}

impl Meter {
    /// A new one.
    #[must_use]
    pub fn new() -> Self {
        let k = k_weighting();
        Self {
            k: [k, k],
            pieces: Vec::new(),
            sum: 0.0,
            n: 0,
            hist: [[0.0; TP_TAPS]; 2],
            phases: tp_phases(),
            peak: 0.0,
        }
    }

    /// Stereo samples (left, right) measured.
    pub fn feed(&mut self, pcm: &[i16]) {
        const PIECE: usize = (RATE / 10.0) as usize;
        for pair in pcm.as_chunks::<2>().0 {
            for (c, &s) in pair.iter().enumerate() {
                let v = f64::from(s) / 32_768.0;
                let x = self.k[c][0].run(v);
                let w = self.k[c][1].run(x);
                self.sum += w * w;
                let h = &mut self.hist[c];
                h.copy_within(1.., 0);
                h[TP_TAPS - 1] = v;
                self.peak = self.peak.max(v.abs());
                for ph in &self.phases {
                    let x: f64 = ph.iter().zip(h.iter()).map(|(a, b)| a * b).sum();
                    self.peak = self.peak.max(x.abs());
                }
            }
            self.n += 1;
            if self.n == PIECE {
                self.pieces.push(self.sum / PIECE as f64);
                (self.sum, self.n) = (0.0, 0);
            }
        }
    }

    /// The measure: `None` for a song too short (under 400 ms) or silent.
    #[must_use]
    pub fn level(&self) -> Option<Level> {
        let loud = |ms: f64| -0.691 + 10.0 * ms.log10();
        // 400 ms blocks, a 100 ms step (75% overlap)
        let blocks: Vec<f64> = self
            .pieces
            .windows(4)
            .map(|w| w.iter().sum::<f64>() / 4.0)
            .collect();
        let over = |gate: f64| -> Option<f64> {
            let v: Vec<f64> = blocks
                .iter()
                .copied()
                .filter(|&b| b > 0.0 && loud(b) > gate)
                .collect();
            (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
        };
        let first = over(-70.0)?;
        let lufs = loud(over(loud(first) - 10.0)?);
        Some(Level {
            lufs,
            peak: self.peak,
        })
    }
}

/// The level of the song at `path`, decoded by the X51v's player.
///
/// # Errors
/// The file couldn't be read.
pub fn measure(path: &Path) -> std::io::Result<Option<Level>> {
    let mut f = std::fs::File::open(path)?;
    let size = f.metadata()?.len();
    let mut room = Box::<rp_player::music::Player>::new_uninit();
    let p = rp_player::music::Player::make(&mut room);
    p.open(size);
    let mut m = Meter::new();
    let mut buf = [0i16; 4096];
    // (a file the decoder can't make sense of stops when nothing moves)
    let mut idle = 0;
    while !p.ended() && idle < 64 {
        let mut moved = false;
        if let Some((at, room)) = p.wants() {
            f.seek(SeekFrom::Start(at))?;
            let n = f.read(room)?;
            p.got(n);
            moved = n > 0;
        }
        let n = p.take(&mut buf);
        m.feed(&buf[..n * 2]);
        idle = if moved || n > 0 { 0 } else { idle + 1 };
    }
    Ok(m.level())
}

/// Whether `name` is a song the X51v plays.
fn is_song(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    [
        ".mp3", ".flac", ".wav", ".m4a", ".aac", ".ogg", ".oga", ".opus",
    ]
    .iter()
    .any(|e| l.ends_with(e))
}

/// The card's `music` folder's list made current: each song in it or in
/// a folder of it (as deep as the X51v looks) that is new or changed
/// measured, the rest kept from the list as it was; songs gone dropped.
/// `said` is told how far it is. How many were measured.
///
/// # Errors
/// The folder couldn't be read or the list written.
pub fn refresh(music: &Path, said: &mut dyn FnMut(usize, usize)) -> Result<usize, String> {
    let e = |e: std::io::Error| format!("{}: {e}", music.display());
    let list = music.join(FILE);
    let was = std::fs::read_to_string(&list).unwrap_or_default();
    let mut songs = Vec::new();
    let look = |dir: &Path,
                deeper: bool,
                songs: &mut Vec<(String, std::path::PathBuf, u64)>|
     -> Result<Vec<std::path::PathBuf>, String> {
        let mut dirs = Vec::new();
        for f in std::fs::read_dir(dir).map_err(e)? {
            let f = f.map_err(e)?;
            let Ok(name) = f.file_name().into_string() else {
                continue;
            };
            let kind = f.file_type().map_err(e)?;
            if kind.is_dir() && deeper && !name.starts_with('.') {
                dirs.push(f.path());
            } else if kind.is_file() && is_song(&name) {
                songs.push((name, f.path(), f.metadata().map_err(e)?.len()));
            }
        }
        Ok(dirs)
    };
    for d in look(music, true, &mut songs)? {
        look(&d, false, &mut songs)?;
    }
    songs.sort_by_key(|s| s.0.to_lowercase());
    let mut out = String::new();
    let mut measured = 0;
    let all = songs.len();
    for (i, (name, path, size)) in songs.into_iter().enumerate() {
        said(i, all);
        let kept = was.lines().find(|l| {
            let mut c = l.split('\t');
            c.next() == Some(name.as_str()) && c.nth(2) == Some(size.to_string().as_str())
        });
        if let Some(l) = kept {
            out += l;
            out.push('\n');
        } else if let Ok(Some(level)) = measure(&path) {
            out += &level.line(&name, size);
            measured += 1;
        }
    }
    said(all, all);
    if out != was {
        std::fs::write(&list, out).map_err(|e| format!("{}: {e}", list.display()))?;
    }
    Ok(measured)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sine of `hz` at `amp` (full scale 1.0), `secs` long, both sides.
    fn sine(hz: f64, amp: f64, secs: f64) -> Vec<i16> {
        let n = (RATE * secs) as usize;
        (0..n)
            .flat_map(|i| {
                let v = (amp * 32_767.0 * (2.0 * std::f64::consts::PI * hz * i as f64 / RATE).sin())
                    as i16;
                [v, v]
            })
            .collect()
    }

    /// BS.1770's own check: a 997 Hz sine at -20 dBFS in both channels
    /// reads -20 LUFS (within 0.1); twice as loud reads 6 LU more.
    #[test]
    fn a_997_hz_sine_at_minus_20_reads_minus_20_lufs() {
        let mut m = Meter::new();
        m.feed(&sine(997.0, 0.1, 5.0));
        let l = m.level().unwrap();
        assert!((l.lufs + 20.0).abs() < 0.1, "{}", l.lufs);
        assert!((l.peak - 0.1).abs() < 0.002, "{}", l.peak);
        let mut m = Meter::new();
        m.feed(&sine(997.0, 0.2, 5.0));
        assert!((m.level().unwrap().lufs + 14.0).abs() < 0.1);
    }

    /// The gate: a song's silent half doesn't make it read quieter (only
    /// the three blocks across the sine's end count, 0.13 LU, as the
    /// standard has it: 47 whole blocks and 3/4, 1/2, 1/4 ones).
    #[test]
    fn silence_is_gated_out() {
        let mut s = sine(997.0, 0.1, 5.0);
        s.extend(std::iter::repeat_n(0, s.len()));
        let mut m = Meter::new();
        m.feed(&s);
        assert!((m.level().unwrap().lufs + 20.0).abs() < 0.2);
        let mut m = Meter::new();
        m.feed(&[0; 44_100]);
        assert!(m.level().is_none(), "silence has no loudness");
    }

    /// A true peak between samples: a sine at a quarter of the rate,
    /// sampled 45 degrees off its crest, reads near its real height (0.9),
    /// where its samples reach only 0.64.
    #[test]
    fn the_peak_between_samples_is_found() {
        let s: Vec<i16> = (0..44_100)
            .flat_map(|i| {
                let v = (0.9
                    * 32_767.0
                    * (std::f64::consts::FRAC_PI_2 * i as f64 + std::f64::consts::FRAC_PI_4).sin())
                    as i16;
                [v, v]
            })
            .collect();
        let mut m = Meter::new();
        m.feed(&s);
        let l = m.level().unwrap();
        assert!(l.peak > 0.85, "{}", l.peak);
    }

    /// The list: -20 LUFS is +6 dB to Spotify's -14, peak rounded up.
    #[test]
    fn a_line_says_the_gain_to_spotify_s_level() {
        let l = Level {
            lufs: -20.0,
            peak: 0.1234,
        };
        assert_eq!(l.line("a.mp3", 42), "a.mp3\t600\t124\t42\n");
        let line = l.line("A.mp3", 1);
        let g = rp_player::cardfiles::level_line(line.trim_end().as_bytes(), b"a.mp3").unwrap();
        assert_eq!((g.track, g.track_peak), (600, 124));
    }

    /// A real song through the X51v's decoder, measured, listed once, kept
    /// when unchanged; a song gone leaves the list.
    #[test]
    fn the_card_s_songs_are_measured_once_and_listed() {
        let dir = std::env::temp_dir().join(format!("rp-levels-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Album")).unwrap();
        let song = include_bytes!("../../../lib/mp3/data/bench-128k.mp3");
        std::fs::write(dir.join("Album").join("Song.mp3"), song).unwrap();
        std::fs::write(dir.join("notes.txt"), b"not a song").unwrap();
        let mut n = 0;
        assert_eq!(refresh(&dir, &mut |_, _| n += 1).unwrap(), 1);
        let list = std::fs::read_to_string(dir.join(FILE)).unwrap();
        let c: Vec<&str> = list.trim_end().split('\t').collect();
        assert_eq!(
            (c[0], c[3]),
            ("Song.mp3", song.len().to_string().as_str()),
            "{list}"
        );
        // ffmpeg's EBU R128 reads this song -8.0 LUFS, true peak -1.6
        // dBFS (0.832): -6 dB to -14, the same within a tenth
        let (gain, peak): (i32, i32) = (c[1].parse().unwrap(), c[2].parse().unwrap());
        assert!((-610..=-590).contains(&gain), "{list}");
        assert!((820..=845).contains(&peak), "{list}");
        assert_eq!(refresh(&dir, &mut |_, _| {}).unwrap(), 0, "kept");
        std::fs::remove_file(dir.join("Album").join("Song.mp3")).unwrap();
        refresh(&dir, &mut |_, _| {}).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join(FILE)).unwrap(), "");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
