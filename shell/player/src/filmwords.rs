//! What Videos asks of the shell and what it is told (R1111,
//! docs/design/videos-rule0.md): the words of `CARDFILM`, the list of
//! `CARDFILMS`, the bar's piece of `CARDFILMBAR`, and what the owner wants
//! of the film ([`Wants`]), apart from the film itself, so all of it runs
//! on the PC.
//!
//! Rule 0: a player's window and its engine usually talk by a dozen calls
//! and as many events (DirectShow's graph under Windows Media Player), and
//! each side keeps its own idea of the state. Here every word is answered
//! with the whole state in one line, so the app can't be out of step, and
//! what is wanted is the newest of its kind, never a queue.

use core::fmt::Write;

use rp_video::call::Why;

use crate::films::{Films, Known};

/// A word of the app to its player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Word {
    /// The film picked on the ring, or the one last seen, held up.
    Last,
    /// Film `n`, to play.
    Open(u8),
    /// The full screen.
    Full(bool),
    /// Its bar.
    Bar(bool),
    /// How many of the film's lowest rows on the page are free.
    Room(u16),
    /// To this place (ms).
    Seek(u32),
    /// Played, or held up.
    Go(bool),
    /// What follows a film's end while the app is minimized: nothing (0),
    /// the next film (1), the same one again (2), as its settings say.
    After(u8),
    /// Nothing: how it stands.
    State,
}

fn number(w: &[u8]) -> Option<u32> {
    core::str::from_utf8(w).ok()?.parse().ok()
}

/// Two numbers, a space between.
fn pair(words: &[u8]) -> Option<(u32, u32)> {
    let at = words.iter().position(|&c| c == b' ')?;
    Some((number(&words[..at])?, number(&words[at + 1..])?))
}

impl Word {
    /// As the app wrote it.
    #[must_use]
    pub fn read(words: &[u8]) -> Option<Self> {
        let (verb, arg) = words
            .iter()
            .position(|&c| c == b' ')
            .map_or((words, &[][..]), |k| (&words[..k], &words[k + 1..]));
        let n = number(arg);
        Some(match verb {
            b"last" => Self::Last,
            b"open" => Self::Open(n?.try_into().ok()?),
            b"full" => Self::Full(n? != 0),
            b"bar" => Self::Bar(n? != 0),
            b"room" => Self::Room(n?.try_into().ok()?),
            b"seek" => Self::Seek(n?),
            b"go" => Self::Go(n? != 0),
            b"after" => Self::After(n?.try_into().ok()?),
            b"state" => Self::State,
            _ => return None,
        })
    }
}

/// Why a film can't be played, in words that fit a row.
pub fn why(w: Why, out: &mut dyn Write) {
    let _ = match w {
        Why::Kind => out.write_str("Not an AVI or MP4 film"),
        Why::Read => out.write_str("The card can't be read"),
        Why::Broken => out.write_str("The file is damaged"),
        Why::NoVideo => out.write_str("It has no picture, only sound"),
        Why::Coding(name) => {
            // (the chip draws MPEG-4 and older; a newer kind has steps it
            // hasn't, and the CPU alone is far too slow for them)
            let (known, newer) = match &name.map(|c| c.to_ascii_lowercase()) {
                b"avc1" | b"h264" | b"x264" | b"avc3" => ("H.264", true),
                b"hev1" | b"hvc1" | b"hevc" => ("HEVC", true),
                b"av01" => ("AV1", true),
                b"vp80" | b"vp90" | b"vp09" => ("VP9", true),
                b"wmv1" | b"wmv2" | b"wmv3" | b"wvc1" => ("Windows Media", false),
                b"mpg1" | b"mpg2" | b"mpeg" => ("MPEG-2", false),
                b"mjpg" => ("Motion JPEG", false),
                b"cvid" => ("Cinepak", false),
                b"h263" | b"s263" => ("H.263", false),
                _ => ("", false),
            };
            if newer {
                write!(out, "{known} is too new for the Axim's chip")
            } else if !known.is_empty() {
                write!(out, "{known} films aren't played yet")
            } else if name.iter().all(|c| c.is_ascii_alphanumeric()) {
                let [a, b, c, d] = name.map(char::from);
                write!(out, "Made with {a}{b}{c}{d}, not played yet")
            } else {
                out.write_str("Its kind isn't played yet")
            }
        }
        Why::Interlaced => out.write_str("Interlaced films aren't played yet"),
        Why::Advanced => out.write_str("Made with settings not played yet"),
        Why::Size => out.write_str("Its picture is too large"),
        Why::Unit => out.write_str("The video chip stopped"),
    };
}

/// A film's name as text in a line of the answer.
fn name_in(out: &mut rp_app::Bytes<'_>, name: &[u8]) {
    for part in name.utf8_chunks() {
        for c in part.valid().chars() {
            let _ = out.write_char(if c.is_control() || c == '|' { '?' } else { c });
        }
        if !part.invalid().is_empty() {
            let _ = out.write_char('?');
        }
    }
}

/// The films from row `from` on, as many as fit `out` whole; `looking`:
/// more may come. How long the answer is.
#[must_use]
#[optimize(size)]
pub fn list(films: &Films, from: usize, looking: bool, out: &mut [u8]) -> usize {
    let mut n = {
        let mut w = rp_app::Bytes::new(out);
        let _ = write!(w, "{} {} {}", films.len(), u8::from(looking), films.version);
        w.len()
    };
    for k in (from..films.len()).filter_map(|r| films.row(r)) {
        let mut line = [0; 400];
        let mut w = rp_app::Bytes::new(&mut line);
        let has = if films.has_picture(k) { '+' } else { '-' };
        let _ = write!(w, "\n{k}|{has}|");
        let _ = match films.known(k) {
            Known::NotYet => w.write_str("?"),
            Known::No(x) => {
                let _ = w.write_str("!");
                why(x, &mut w);
                Ok(())
            }
            Known::Plays(a) => write!(
                w,
                "{}|{}|{}|{}",
                a.length / 1000,
                a.size.0,
                a.size.1,
                (1_000_000 + a.each / 2) / a.each.max(1)
            ),
        };
        let _ = w.write_str("|");
        name_in(&mut w, films.name(k));
        let m = w.len();
        let Some(to) = out.get_mut(n..n + m) else {
            break;
        };
        to.copy_from_slice(&line[..m]);
        n += m;
    }
    n
}

/// The ring's list of films: `row|name`, a line each, by the rows
/// [`rp_app::system::Place::Film`] speaks of.
#[must_use]
#[optimize(size)]
pub fn ring_list(films: &Films, out: &mut [u8]) -> usize {
    let mut n = 0;
    for (row, k) in (0..films.len()).filter_map(|r| Some((r, films.row(r)?))) {
        let mut line = [0; 260];
        let mut w = rp_app::Bytes::new(&mut line);
        let _ = write!(w, "{row}|");
        name_in(&mut w, films.name(k));
        let _ = w.write_str("\n");
        let m = w.len();
        let Some(to) = out.get_mut(n..n + m) else {
            break;
        };
        to.copy_from_slice(&line[..m]);
        n += m;
    }
    n
}

/// The full screen's bar as the display takes it: its place's columns and
/// the panel's rows it covers ([`rp_app_videos`]'s `FULL_AT` and size).
pub const BAR: (u16, u16, u16, u16) = (388, 12, 84, 616);

/// The columns of the bar a `CARDFILMBAR` brings.
#[must_use]
pub fn bar_part(words: &[u8]) -> Option<(u16, u16)> {
    let (a, b) = pair(words)?;
    (a < b && b <= u32::from(BAR.2)).then_some((a as u16, b as u16))
}

/// How the film stands, for the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stands {
    /// None is up.
    None,
    /// On its way to its place.
    Opening,
    /// It plays.
    Playing,
    /// Held up.
    Held,
    /// At its end.
    Over,
}

/// What the owner wants of the film.
#[derive(Clone, Copy, Debug)]
pub struct Wants {
    /// The film up, being opened, or that can't be played.
    film: Option<u8>,
    /// To be opened, and whether to play.
    open: Option<bool>,
    /// Why it can't be played.
    failed: Option<Why>,
    /// Why none can be now, in words.
    refused: Option<&'static str>,
    /// Why the full screen last asked for isn't up: the film plays on.
    pub narrow: Option<&'static str>,
    /// The last one is wanted, once the films are found.
    last: bool,
    /// The film last up, this session.
    seen: Option<u8>,
    /// The full screen, its bar, the page's free rows.
    pub full: bool,
    /// Its bar.
    pub bar: bool,
    /// The film's free rows on the page.
    pub room: u16,
    /// What follows an end nobody sees ([`Word::After`]).
    pub after: u8,
}

/// The film's rows on the page.
pub const PAGE_ROWS: u16 = 270;

impl Wants {
    /// Nothing.
    pub const NONE: Self = Self {
        film: None,
        open: None,
        failed: None,
        refused: None,
        narrow: None,
        last: false,
        seen: None,
        full: false,
        bar: false,
        room: PAGE_ROWS,
        after: 0,
    };

    /// Film `n` to be opened.
    pub const fn open(&mut self, n: u8, playing: bool) {
        self.film = Some(n);
        self.seen = Some(n);
        (self.open, self.failed, self.refused, self.last) = (Some(playing), None, None, false);
        self.narrow = None;
    }

    /// The last film wanted ([`Word::Last`]); [`Self::settle`] says which.
    /// The app's first word: it says after it what its settings change.
    pub const fn last(&mut self) {
        self.after = 0;
        if self.film.is_none() {
            self.last = true;
        }
    }

    /// Which film the last one is, once the cards are walked and what is
    /// kept of them is known: the one last up, else one left part way
    /// through, else the first that may play.
    pub fn settle(&mut self, films: &Films) {
        if !self.last || films.walks().is_some() || films.forgetful() {
            return;
        }
        self.last = false;
        let rows = || (0..films.len()).filter_map(|r| films.row(r));
        let begun = |&n: &usize| matches!(films.known(n), Known::Plays(a) if a.place > 0);
        let may = |&n: &usize| !matches!(films.known(n), Known::No(_));
        let n = self
            .seen
            .map(usize::from)
            .filter(|n| *n < films.len())
            .or_else(|| rows().find(begun))
            .or_else(|| rows().find(may));
        if let Some(n) = n.and_then(|n| u8::try_from(n).ok()) {
            self.open(n, false);
        }
    }

    /// The film to open now, and whether to play: taken.
    pub const fn take_open(&mut self) -> Option<(u8, bool)> {
        match (self.film, self.open.take()) {
            (Some(n), Some(p)) => Some((n, p)),
            _ => None,
        }
    }

    /// Whether one waits to be opened.
    #[must_use]
    pub const fn opens(&self) -> bool {
        self.open.is_some()
    }

    /// Played or held up while it still waits to be opened. Whether it did.
    pub const fn go_later(&mut self, on: bool) -> bool {
        if self.open.is_some() {
            self.open = Some(on);
            return true;
        }
        false
    }

    /// The film can't be played.
    pub const fn failed(&mut self, why: Why) {
        (self.failed, self.open) = (Some(why), None);
    }

    /// None can be played now, whatever the film: why.
    pub const fn refused(&mut self, why: &'static str) {
        (self.refused, self.open) = (Some(why), None);
    }

    /// The film up.
    #[must_use]
    pub const fn film(&self) -> Option<u8> {
        self.film
    }

    /// The app is gone: nothing is wanted; the film is remembered.
    pub const fn leave(&mut self) {
        let seen = self.seen;
        *self = Self::NONE;
        self.seen = seen;
    }

    /// The answer to every word: `phase n ms length full version`, and why
    /// it failed on a second line.
    #[must_use]
    #[optimize(size)]
    pub fn say(
        &self,
        stands: Stands,
        (at, length): (i64, i64),
        version: u32,
        out: &mut [u8],
    ) -> usize {
        let mut w = rp_app::Bytes::new(out);
        let phase = match (self.film, self.failed, self.open) {
            (None, ..) => '-',
            (_, Some(_), _) => 'x',
            _ if self.refused.is_some() => 'x',
            (_, _, Some(_)) => 'o',
            _ => match stands {
                Stands::None => '-',
                Stands::Opening => 'o',
                Stands::Playing => 'p',
                Stands::Held => 'h',
                Stands::Over => 'e',
            },
        };
        let ms = |us: i64| (us / 1000).clamp(0, i64::from(u32::MAX));
        let _ = write!(
            w,
            "{phase} {} {} {} {} {version}",
            self.film.unwrap_or(0),
            ms(at),
            ms(length),
            u8::from(self.full),
        );
        if let Some(x) = self.failed {
            let _ = w.write_str("\n");
            why(x, &mut w);
        } else if let Some(x) = self.refused.or(self.narrow) {
            let _ = write!(w, "\n{x}");
        }
        w.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::films::About;

    #[test]
    fn every_word_the_app_says_is_read() {
        for (w, is) in [
            ("last", Word::Last),
            ("open 7", Word::Open(7)),
            ("full 1", Word::Full(true)),
            ("bar 0", Word::Bar(false)),
            ("room 120", Word::Room(120)),
            ("seek 292000", Word::Seek(292_000)),
            ("go 1", Word::Go(true)),
            ("after 2", Word::After(2)),
            ("state", Word::State),
        ] {
            assert_eq!(Word::read(w.as_bytes()), Some(is));
        }
        for w in ["", "open", "open 256", "seek x", "close"] {
            assert_eq!(Word::read(w.as_bytes()), None, "{w}");
        }
        assert_eq!(bar_part(b"0 84"), Some((0, 84)));
        assert_eq!(bar_part(b"3 9"), Some((3, 9)));
        assert_eq!(bar_part(b"9 9"), None);
        assert_eq!(bar_part(b"0 85"), None);
    }

    /// The reasons fit a row of the page (48 bytes) and are words.
    #[test]
    fn every_reason_is_a_short_sentence() {
        for w in [
            Why::Kind,
            Why::Read,
            Why::Broken,
            Why::NoVideo,
            Why::Coding(*b"H264"),
            Why::Coding(*b"abcd"),
            Why::Coding([0, 1, 2, 3]),
            Why::Interlaced,
            Why::Advanced,
            Why::Size,
            Why::Unit,
        ] {
            let mut s = std::string::String::new();
            why(w, &mut s);
            assert!((10..=48).contains(&s.len()) && !s.contains('|'), "{s}");
        }
    }

    #[test]
    fn the_last_film_waits_for_the_cards_and_is_the_one_begun() {
        let f = crate::films::tests::three_films();
        let mut w = Wants::NONE;
        let mut out = [0; 200];
        w.last();
        f.search(0);
        w.settle(f);
        assert!(!w.opens(), "a card still to be walked");
        let n = w.say(Stands::None, (0, 0), 4, &mut out);
        assert_eq!(&out[..n], b"- 0 0 0 0 4");
        let f = crate::films::tests::three_films();
        let about = About {
            size: (640, 480),
            each: 40_000,
            length: 90_000,
            place: 0,
        };
        let [a, b, c] = [0, 1, 2].map(|r| f.row(r).unwrap());
        f.know(a, Known::No(Why::Kind));
        f.know(b, Known::Plays(about));
        f.know(
            c,
            Known::Plays(About {
                place: 5_000,
                ..about
            }),
        );
        w.settle(f);
        assert_eq!(w.take_open(), Some((c as u8, false)), "the one begun");
        assert_eq!(w.take_open(), None);
        w.leave();
        // Opened again: the one last up, though another was begun.
        w.open(b as u8, true);
        assert!(w.go_later(false));
        w.leave();
        w.last();
        w.settle(f);
        assert_eq!(w.take_open(), Some((b as u8, false)));
        // None begun: the first that may play, not the first.
        let mut w = Wants::NONE;
        f.know(c, Known::Plays(about));
        w.last();
        w.settle(f);
        assert_eq!(w.take_open(), Some((b as u8, false)));
        w.failed(Why::Size);
        let n = w.say(Stands::None, (0, 0), 9, &mut out);
        assert_eq!(
            std::str::from_utf8(&out[..n]).unwrap(),
            std::format!("x {b} 0 0 0 9\nIts picture is too large")
        );
    }

    #[test]
    fn the_list_says_each_film_once_across_its_parts() {
        let f = crate::films::tests::three_films();
        let n = f.row(1).unwrap();
        f.know(
            n,
            Known::Plays(About {
                size: (640, 272),
                each: 41_708,
                length: 760_000,
                place: 0,
            }),
        );
        f.know(f.row(2).unwrap(), Known::No(Why::Coding(*b"H264")));
        let mut out = [0; 4096];
        let all = list(f, 0, false, &mut out);
        let text = std::string::String::from_utf8(out[..all].to_vec()).unwrap();
        let lines: std::vec::Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], std::format!("3 0 {}", f.version));
        assert!(lines[1].contains("|-|?|"), "{}", lines[1]);
        assert!(lines[2].contains("|-|760|640|272|24|"), "{}", lines[2]);
        assert!(lines[3].contains("|-|!H.264 is too new for the Axim's chip|"));
        // Room for the head and two films: the third comes with the next.
        let short = lines[..3].iter().map(|l| l.len() + 1).sum::<usize>() + 4;
        let n = list(f, 0, false, &mut out[..short]);
        assert_eq!(
            std::str::from_utf8(&out[..n]).unwrap(),
            lines[..3].join("\n")
        );
        let n = list(f, 2, true, &mut out);
        let rest = std::str::from_utf8(&out[..n]).unwrap();
        assert!(rest.starts_with("3 1 ") && rest.ends_with(lines[3]));
        let n = ring_list(f, &mut out);
        let ring = std::str::from_utf8(&out[..n]).unwrap();
        assert_eq!(ring.lines().count(), 3);
        assert!(ring.starts_with("0|") && ring.contains("\n2|"));
    }
}
