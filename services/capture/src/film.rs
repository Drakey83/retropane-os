//! What a recording is told of the film in the Videos app
//! ([`event::FILM`], R1243): when it changed, never while it only plays on.

use crate::event;

/// A place in time this far (ms) from where the film would have played on
/// to is a jump (a seek, a wait), said again.
const JUMP: u32 = 100;
/// A film that stands or creeps is said again this often at most (ms), and
/// so is one dragged along its bar while it is held.
const OFTEN: u32 = 500;
const DRAGGED: u32 = 100;

/// The film as it is on the glass and in the ear.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Film<'a> {
    /// Its time runs (else it is held, whatever holds it).
    pub runs: bool,
    /// It has the full screen, its picture turned.
    pub full: bool,
    /// The full screen's bar is in, or on its way in.
    pub bar: bool,
    /// Its file is on the CF card, not the SD Card.
    pub cf: bool,
    /// Its whole place on the panel: left, top, width, height (none wide:
    /// heard, not seen).
    pub at: [u16; 4],
    /// Its place in time, ms.
    pub ms: u32,
    /// Its file's size, bytes.
    pub size: u32,
    /// Its file's path on its card.
    pub path: &'a [u8],
}

/// What was said last.
#[derive(Clone, Copy, Debug)]
struct Said {
    state: u8,
    flags: u8,
    at: [u16; 4],
    file: (u32, u32),
    ms: u32,
    t: u64,
}

/// What the recording was told last (nothing yet: [`Told::NONE`], as each
/// recording begins).
#[derive(Clone, Copy, Debug)]
pub struct Told(Option<Said>);

impl Told {
    /// Nothing.
    pub const NONE: Self = Self(None);

    /// The event's head if `film` (`None`: none is open) is news at `t` ms;
    /// the film's path follows it.
    pub fn news(&mut self, t: u64, film: Option<&Film<'_>>) -> Option<[u8; event::FILM_HEAD]> {
        let mut head = [0; event::FILM_HEAD];
        let Some(f) = film else {
            return self.0.take().map(|_| head);
        };
        let key = f.path.iter().fold(0x811C_9DC5_u32, |h, &b| {
            (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
        });
        let said = Said {
            state: if f.runs { 1 } else { 2 },
            flags: (u8::from(f.full) * 3)
                | (u8::from(f.full && f.bar) << 2)
                | (u8::from(f.cf) << 3),
            at: f.at,
            file: (f.size, key),
            ms: f.ms,
            t,
        };
        if self.0.is_some_and(|was| {
            let same = (was.state, was.flags, was.at, was.file)
                == (said.state, said.flags, said.at, said.file);
            let gone = t.saturating_sub(was.t) as u32;
            same && if f.runs {
                let off = f.ms.abs_diff(was.ms.wrapping_add(gone));
                // (further off than the time gone by: no wait, a seek)
                off <= JUMP || gone < OFTEN && off <= gone.saturating_add(JUMP)
            } else {
                f.ms == was.ms || gone < DRAGGED
            }
        }) {
            return None;
        }
        self.0 = Some(said);
        head[0] = said.state;
        head[1] = said.flags;
        for (to, v) in head[2..10].as_chunks_mut::<2>().0.iter_mut().zip(f.at) {
            *to = v.to_le_bytes();
        }
        head[10..14].copy_from_slice(&f.ms.to_le_bytes());
        head[14..].copy_from_slice(&f.size.to_le_bytes());
        Some(head)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: Film<'_> = Film {
        runs: true,
        full: false,
        bar: false,
        cf: false,
        at: [2, 112, 476, 270],
        ms: 5_000,
        size: 0x0102_0304,
        path: b"/Films/a.avi",
    };

    #[test]
    fn the_head_is_laid_out_as_the_pc_reads_it() {
        let f = Film {
            full: true,
            bar: true,
            cf: true,
            ..PAGE
        };
        let mut told = Told::NONE;
        let head = told.news(0, Some(&f)).unwrap();
        assert_eq!(
            head,
            [
                1, 15, 2, 0, 112, 0, 0xDC, 1, 14, 1, 0x88, 0x13, 0, 0, 4, 3, 2, 1
            ]
        );
    }

    #[test]
    fn a_film_that_plays_on_is_said_once() {
        let mut told = Told::NONE;
        assert!(told.news(1_000, Some(&PAGE)).is_some());
        for k in 1..400 {
            // (a picture early or late is no news, nor is the bar on the page)
            let f = Film {
                ms: 5_000 + k * 33 + k % 60,
                bar: k > 200,
                ..PAGE
            };
            assert_eq!(told.news(1_000 + u64::from(k) * 33, Some(&f)), None, "{k}");
        }
    }

    #[test]
    fn each_change_is_said_once() {
        let mut told = Told::NONE;
        let mut t = 0;
        let mut says = |f: Option<Film<'_>>| {
            t += 150;
            let head = told.news(t, f.as_ref());
            assert_eq!(told.news(t, f.as_ref()), None, "said twice");
            head.map(|h| (h[0], h[1]))
        };
        let held = Film {
            runs: false,
            ..PAGE
        };
        let full = Film { full: true, ..PAGE };
        assert_eq!(says(None), None, "no film, nothing to say");
        assert_eq!(says(Some(held)), Some((2, 0)), "opened");
        assert_eq!(says(Some(PAGE)), Some((1, 0)), "plays");
        assert_eq!(says(Some(held)), Some((2, 0)), "paused");
        let there = Film { ms: 9_000, ..held };
        assert_eq!(says(Some(there)), Some((2, 0)), "sought while paused");
        assert_eq!(says(Some(PAGE)), Some((1, 0)), "plays again");
        let there = Film { ms: 1_000, ..PAGE };
        assert_eq!(says(Some(there)), Some((1, 0)), "sought while it plays");
        assert_eq!(says(Some(PAGE)), Some((1, 0)), "and back");
        assert_eq!(says(Some(Film { bar: true, ..full })), Some((1, 7)), "full");
        assert_eq!(says(Some(full)), Some((1, 3)), "its bar out");
        assert_eq!(says(Some(PAGE)), Some((1, 0)), "the page again");
        let away = Film { at: [0; 4], ..PAGE };
        assert_eq!(says(Some(away)), Some((1, 0)), "minimized");
        let next = Film {
            path: b"/Films/b.avi",
            ..away
        };
        assert_eq!(says(Some(next)), Some((1, 0)), "another film");
        assert_eq!(says(None), Some((0, 0)), "closed");
    }

    #[test]
    fn a_film_that_waits_is_said_twice_a_second_at_most() {
        let mut told = Told::NONE;
        let says = (0..10_000)
            .step_by(16)
            .filter(|&t| told.news(t, Some(&PAGE)).is_some())
            .count();
        assert!((15..=21).contains(&says), "{says} in 10 s of standing");
    }

    #[test]
    fn a_drag_is_said_ten_times_a_second_at_most_and_its_end_is() {
        let mut told = Told::NONE;
        let at = |ms| Film {
            runs: false,
            ms,
            ..PAGE
        };
        let says = (0..1_000)
            .step_by(16)
            .filter(|&t| told.news(t, Some(&at(t as u32 * 7))).is_some())
            .count();
        assert!((8..=10).contains(&says), "{says} in 1 s of a drag");
        let end = told.news(1_100, Some(&at(6_999))).unwrap();
        assert_eq!(end[10..14], 6_999_u32.to_le_bytes());
    }

    #[test]
    fn a_recording_begun_with_a_film_open_begins_with_it() {
        let mut told = Told::NONE;
        assert!(told.news(0, Some(&PAGE)).is_some());
        told = Told::NONE;
        assert!(told.news(1, Some(&PAGE)).is_some());
    }
}
