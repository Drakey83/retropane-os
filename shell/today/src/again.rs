//! Pictures brought a second time (finding 37): everything the OS makes or
//! loads is kept, so a question whose picture was brought before, its
//! source unchanged, is a fault to be found. Here is what the run log says
//! of each, on the line the question has anyway.
//!
//! Iterate, don't imitate (rule 0): a cache is as a rule judged by its hit
//! rate, a number that says something is wrong and never what (ours looked
//! fine while one icon pack was read three times). Here each repeat has its
//! name, how long ago it was brought and why it is not there any more, for
//! 8 bytes a question and no line of its own.

/// Questions known at once: a run's pictures (kit 22.1's longest had 300,
/// most asked soon after one another).
const PLACES: usize = 256;

#[derive(Clone, Copy)]
struct Seen {
    /// The question's hash; 0: none.
    key: u32,
    /// When it was last answered from below RAM, in 4 s steps.
    at: u16,
    /// Programs opened by then.
    opened: u8,
    times: u8,
}

/// Why a picture was brought again.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Why {
    /// A pack: its answer in RAM gave way to others.
    PushedOut,
    /// A program was opened since: the picture's slot went to it, or the
    /// one that asked was loaded anew.
    Opened,
    /// Nothing was opened: whoever asked let go of it by itself.
    LetGo,
}

impl Why {
    /// For the log.
    #[must_use]
    pub const fn words(self) -> &'static str {
        match self {
            Self::PushedOut => "pushed out of RAM",
            Self::Opened => "a program was opened since",
            Self::LetGo => "let go with no program opened",
        }
    }
}

/// A picture brought again.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Repeat {
    /// Times it was brought, this one with them.
    pub times: u8,
    /// Seconds since the last, to 4.
    pub after: u32,
    /// Why.
    pub why: Why,
}

/// What was brought in this run.
pub struct Again {
    seen: [Seen; PLACES],
    opened: u8,
}

impl Again {
    /// Nothing yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            seen: [Seen {
                key: 0,
                at: 0,
                opened: 0,
                times: 0,
            }; PLACES],
            opened: 0,
        }
    }

    /// A program was opened.
    pub fn opened(&mut self) {
        self.opened = self.opened.wrapping_add(1);
    }

    /// The card's files changed: a picture may be another one now. (Packs
    /// are no app's to write.)
    pub fn written(&mut self) {
        for s in &mut self.seen {
            s.key = if s.key & 1 == 1 { s.key } else { 0 };
        }
    }

    /// Question `what words` was answered from below RAM at `now` ms:
    /// whether it was before.
    pub fn brought(&mut self, what: &[u8], words: &[u8], now: u64) -> Option<Repeat> {
        let pack = what == b"CARDPACK";
        if !(pack
            || matches!(
                what,
                b"CARDART"
                    | b"CARDCOVER"
                    | b"CARDFILMPIC"
                    | b"CARDGAMEPIC"
                    | b"CARDGAMESCENE"
                    | b"CARDGAMEICON"
            ))
        {
            return None;
        }
        let hash = what.iter().chain(b" ").chain(words);
        let hash = hash.fold(0x811c_9dc5u32, |h, &b| {
            (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
        });
        // (the lowest bit says a pack; never 0)
        let key = hash & !3 | 2 | u32::from(pack);
        let at = (now / 4_000) as u16;
        // Its place, or the one brought longest ago of four.
        let home = (hash >> 8) as usize;
        let near = (0..4).map(|k| (home + k) % PLACES);
        let place = near.clone().find(|&k| self.seen[k].key == key);
        let was = place.map(|k| self.seen[k]);
        let k = place.unwrap_or_else(|| {
            near.max_by_key(|&k| match self.seen[k] {
                Seen { key: 0, .. } => u32::MAX,
                s => u32::from(at.wrapping_sub(s.at)),
            })
            .unwrap_or(0)
        });
        let times = was.map_or(0, |s| s.times).saturating_add(1);
        self.seen[k] = Seen {
            key,
            at,
            opened: self.opened,
            times,
        };
        was.map(|s| Repeat {
            times,
            after: u32::from(at.wrapping_sub(s.at)) * 4,
            why: match (pack, s.opened == self.opened) {
                (true, _) => Why::PushedOut,
                (_, true) => Why::LetGo,
                _ => Why::Opened,
            },
        })
    }
}

impl Default for Again {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_brought_again_is_named_with_its_reason() {
        let mut a = Again::new();
        assert_eq!(a.brought(b"CARDPACK", b"DKI48", 1_000), None);
        assert_eq!(a.brought(b"CARDFILMPIC", b"3", 2_000), None);
        assert_eq!(a.brought(b"CARDFILMPIC", b"4", 2_000), None);
        // the songs' list is no picture
        assert_eq!(a.brought(b"CARDFILES", b"mus", 2_000), None);
        assert_eq!(a.brought(b"CARDFILES", b"mus", 3_000), None);
        let r = a.brought(b"CARDFILMPIC", b"3", 42_000).unwrap();
        assert_eq!((r.times, r.after, r.why), (2, 40, Why::LetGo));
        a.opened();
        let r = a.brought(b"CARDFILMPIC", b"3", 82_000).unwrap();
        assert_eq!((r.times, r.why), (3, Why::Opened));
        // a file written: a picture may be another; a pack never is
        a.written();
        assert_eq!(a.brought(b"CARDFILMPIC", b"3", 90_000), None);
        let r = a.brought(b"CARDPACK", b"DKI48", 90_000).unwrap();
        assert_eq!((r.times, r.after, r.why), (2, 88, Why::PushedOut));
    }

    /// A run's worth: none is ever called a repeat that isn't, and most
    /// that are, are known.
    #[test]
    fn a_whole_run_s_pictures_are_told_apart() {
        extern crate std;
        let mut a = Again::new();
        for n in 0..200u32 {
            let words = std::format!("{n} 0 25088");
            assert_eq!(a.brought(b"CARDGAMEPIC", words.as_bytes(), 5_000), None);
        }
        let known = (0..200u32).filter(|n| {
            let words = std::format!("{n} 0 25088");
            let r = a.brought(b"CARDGAMEPIC", words.as_bytes(), 9_000);
            r.is_some()
        });
        assert!(known.count() > 150);
    }
}
