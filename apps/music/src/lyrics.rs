//! R1062: a song's synced lyrics, read from the `.lrc` file beside it on
//! the card (a community ask the owner brought, 2026-12-24: "could support
//! .Lrc lyric files for synced lyrics?", MP3s and `.lrc` files side by side
//! as LCG Jukebox reads them on the Axim today).
//!
//! The LRC form: each line one or more `[mm:ss.xx]` time tags then its
//! words (`[mm:ss]`, `[mm:ss:xx]` and three-digit fractions taken too), the
//! file's `[offset:+/-ms]` applied, other `[tag:...]` lines (artist, album,
//! who made it) passed by. Kept small and fixed: the words once, each
//! line's time and place in them, sorted by time; the line sung found by a
//! binary search on the song's clock.

/// The words kept at most (a song's `.lrc` is 1 to 3 KB with its tags).
pub const TEXT: usize = 4096;
/// The timed lines kept at most.
pub const LINES: usize = 128;

/// A song's timed lines.
pub struct Lyrics {
    /// The card song these are for (`None`: none read).
    pub of: Option<u8>,
    n: u16,
    at: [u32; LINES],
    start: [u16; LINES],
    len: [u8; LINES],
    used: u16,
    text: [u8; TEXT],
    /// The line last shown (its slide into place starts when it changes).
    pub shown: Option<usize>,
    /// When the line shown came, in the app's ms.
    pub moved: u32,
}

impl Lyrics {
    /// None read.
    pub const EMPTY: Self = Self {
        of: None,
        n: 0,
        at: [0; LINES],
        start: [0; LINES],
        len: [0; LINES],
        used: 0,
        text: [0; TEXT],
        shown: None,
        moved: 0,
    };

    /// Song `of`'s `.lrc` (empty: it has none) read into lines.
    pub fn take(&mut self, of: u8, body: &[u8]) {
        (self.of, self.n, self.used, self.shown) = (Some(of), 0, 0, None);
        let mut offset = 0i32;
        for line in body.split(|&c| c == b'\n') {
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            // (a byte-order mark before the first tag)
            let line = line.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(line);
            let mut rest = line.trim_ascii_start();
            let mut times = [0u32; 8];
            let mut k = 0;
            while let Some(after) = rest.strip_prefix(b"[") {
                let Some(close) = after.iter().position(|&c| c == b']') else {
                    break;
                };
                let tag = &after[..close];
                if let Some(t) = time_of(tag) {
                    if k < times.len() {
                        times[k] = t;
                        k += 1;
                    }
                } else if let Some(v) = tag.strip_prefix(b"offset:") {
                    offset = signed(v.trim_ascii()).unwrap_or(0);
                }
                rest = &after[close + 1..];
            }
            if k == 0 {
                continue;
            }
            let words = rest.trim_ascii();
            let words = &words[..words.len().min(u8::MAX as usize)];
            let at = usize::from(self.used);
            if at + words.len() > TEXT {
                break;
            }
            self.text[at..at + words.len()].copy_from_slice(words);
            self.used += words.len() as u16;
            for &t in &times[..k] {
                let i = usize::from(self.n);
                if i == LINES {
                    break;
                }
                (self.at[i], self.start[i], self.len[i]) = (t, at as u16, words.len() as u8);
                self.n += 1;
            }
        }
        // later lines first in some files (a chorus's times on one line):
        // sorted by time, an insertion sort over at most 128
        let n = usize::from(self.n);
        for i in 1..n {
            let mut j = i;
            while j > 0 && self.at[j - 1] > self.at[j] {
                self.at.swap(j - 1, j);
                self.start.swap(j - 1, j);
                self.len.swap(j - 1, j);
                j -= 1;
            }
        }
        // `[offset:+500]`: the words half a second sooner
        for t in &mut self.at[..n] {
            *t = t.saturating_add_signed(-offset);
        }
    }

    /// Nothing read: the next song's asked.
    pub fn clear(&mut self) {
        (self.of, self.n, self.used) = (None, 0, 0);
    }

    /// How many timed lines.
    #[must_use]
    pub const fn count(&self) -> usize {
        self.n as usize
    }

    /// Line `i`'s words (empty: a break in the singing).
    #[must_use]
    pub fn line(&self, i: usize) -> &[u8] {
        if i >= self.count() {
            return &[];
        }
        let s = usize::from(self.start[i]);
        &self.text[s..s + usize::from(self.len[i])]
    }

    /// Line `i`'s time, in ms from the song's start.
    #[must_use]
    pub fn time(&self, i: usize) -> u32 {
        self.at[..self.count()].get(i).copied().unwrap_or(u32::MAX)
    }

    /// The line sung at `ms`: the last whose time has come (`None` before
    /// the first).
    #[must_use]
    pub fn at(&self, ms: u32) -> Option<usize> {
        let n = self.at[..self.count()].partition_point(|&t| t <= ms);
        n.checked_sub(1)
    }
}

/// `mm:ss`, `mm:ss.xx`, `mm:ss.xxx` or `mm:ss:xx` in ms.
fn time_of(tag: &[u8]) -> Option<u32> {
    let colon = tag.iter().position(|&c| c == b':')?;
    let mins = digits(&tag[..colon])?;
    let rest = &tag[colon + 1..];
    let cut = rest.iter().position(|&c| c == b'.' || c == b':');
    let (secs, frac) = match cut {
        Some(c) => (digits(&rest[..c])?, Some(&rest[c + 1..])),
        None => (digits(rest)?, None),
    };
    if secs >= 60 {
        return None;
    }
    let ms = match frac {
        None => 0,
        Some(f) if f.is_empty() || f.len() > 3 => return None,
        Some(f) => digits(f)? * [100, 10, 1][f.len() - 1],
    };
    Some(mins.checked_mul(60_000)? + secs * 1000 + ms)
}

/// A whole number of ASCII digits (one to seven).
fn digits(b: &[u8]) -> Option<u32> {
    if b.is_empty() || b.len() > 7 || !b.iter().all(u8::is_ascii_digit) {
        return None;
    }
    Some(b.iter().fold(0, |v, &c| v * 10 + u32::from(c - b'0')))
}

/// `+500`, `-250` or `500`.
fn signed(b: &[u8]) -> Option<i32> {
    match b.split_first()? {
        (b'-', d) => digits(d).map(|v| -(v as i32)),
        (b'+', d) => digits(d).map(|v| v as i32),
        _ => digits(b).map(|v| v as i32),
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::boxed::Box;

    fn read(body: &[u8]) -> Box<Lyrics> {
        let mut l = Box::new(Lyrics::EMPTY);
        l.take(3, body);
        l
    }

    #[test]
    fn lines_are_timed_sorted_and_found_by_the_songs_clock() {
        let l = read(
            b"\xEF\xBB\xBF[ar:Bowie]\r\n[ti:Space Oddity]\r\n\
              [00:12.50]Ground control to Major Tom\r\n\
              [00:17.00][01:40.25]Take your protein pills\r\n\
              [00:20]\r\n\
              [00:22:30]and put your helmet on\r\n\
              no time, passed by\r\n",
        );
        assert_eq!(l.of, Some(3));
        assert_eq!(l.count(), 5);
        assert_eq!(l.time(0), 12_500);
        assert_eq!(l.line(0), b"Ground control to Major Tom");
        assert_eq!(
            (l.time(1), l.line(1)),
            (17_000, &b"Take your protein pills"[..])
        );
        assert_eq!((l.time(2), l.line(2)), (20_000, &b""[..]), "a break");
        assert_eq!(l.time(3), 22_300, "[mm:ss:xx]");
        assert_eq!(
            (l.time(4), l.line(4)),
            (100_250, &b"Take your protein pills"[..])
        );
        assert_eq!(l.at(0), None, "before the first line");
        assert_eq!(l.at(12_499), None);
        assert_eq!(l.at(12_500), Some(0));
        assert_eq!(l.at(19_999), Some(1));
        assert_eq!(l.at(30_000), Some(3));
        assert_eq!(l.at(999_999), Some(4));
    }

    #[test]
    fn the_files_offset_moves_every_line() {
        let l = read(b"[offset:+500]\n[00:10.00]a\n[00:20.000]b\n");
        assert_eq!((l.time(0), l.time(1)), (9_500, 19_500));
        let l = read(b"[offset:-250]\n[00:10.00]a\n");
        assert_eq!(l.time(0), 10_250);
    }

    #[test]
    fn a_file_without_times_or_too_long_is_kept_safe() {
        let l = read(b"just words\n[ar:x]\n[99:99.99]bad seconds\n");
        assert_eq!(l.count(), 0);
        assert_eq!(l.at(5_000), None);
        assert_eq!(l.line(0), b"");
        let mut big = std::vec::Vec::new();
        for i in 0..400u32 {
            big.extend_from_slice(
                std::format!("[{:02}:{:02}.00]line {i} of a long song\n", i / 60, i % 60)
                    .as_bytes(),
            );
        }
        let l = read(&big);
        assert!(l.count() > 0 && l.count() <= LINES, "{}", l.count());
        let mut l = l;
        l.clear();
        assert_eq!((l.of, l.count()), (None, 0));
    }
}
